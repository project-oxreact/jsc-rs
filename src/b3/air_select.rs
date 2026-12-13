// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3LowerToAir.cpp (Copyright (C) 2015-2026 Apple Inc.;
//                                              Copyright (C) 2014-2026 the V8 project authors)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Verified pure B3-to-Air selection boundary covering scalar integer (`Int32`,
//! `Int64`), floating-point (`Float`, `Double`, IEEE-754 ops, conversions,
//! cross-bank casts, `EqualOrUnordered`), memory (`Load`, `Store`, `Fence`),
//! checked arithmetic and side exits (`Check`, `CheckAdd`/`CheckSub`/
//! `CheckMul`) with live-value stackmaps, split tuples (`BottomTuple`,
//! `Extract`, tuple `Phi`/`Upsilon`) and opaque `Patchpoint` nodes, and control
//! (`Jump`, `Branch`, `Return`, `Oops`, scalar `Phi`/`Upsilon`).
//!
//! Consumes ONLY public [`crate::air`] interfaces (`Code`, `Block`, `Inst`,
//! `Mention`, `Role`, `Tmp`, `Bank`, `Options`, `AllocateOptions`, `BankBudget`,
//! `analyze`, `allocate`) without mutating Air internals or emitting machine
//! bytes. Every selected [`AirSelection`] is immediately verified by
//! `air::analyze` and explicitly refuses unsupported opcodes/types via
//! [`ValueError::UnsupportedOpcode`] / [`ValueError::BadType`].

use std::collections::{BTreeMap, HashMap};

use crate::air::{
    self, AllocateError, AllocateOptions, Allocation, Bank, BankBudget, Block as AirBlock,
    CCallArg, CCallArguments, CCallError, CCallLowering, CCallee, CReturn, CValue,
    CallingConvention, Code as AirCode, Inst as AirInst, Liveness as AirLiveness, MAX_BLOCKS,
    MAX_INSTS, MAX_TMP_INDEX, Mention, Options as AirOptions, Role, ShuffleLoc, ShuffleScratch,
    Tmp,
};

use super::common::{
    chill_div, chill_mod, count_leading_zeros_i32, count_leading_zeros_i64,
    count_trailing_zeros_i32, count_trailing_zeros_i64, popcount_i32, popcount_i64, rotate_left,
    rotate_right,
};
use super::eval::{
    EvalOutcome, EvalTermination, EvalValue, MAX_EVAL_MEMORY_BYTES, PatchpointEvent, TrapKind,
};
use super::float_common::{f_max, f_min, purify_nan, purify_nan_f32};
use super::lowering::{LowerBlockId, LoweringPlan};
use super::procedure::Procedure;
use super::value::{
    BlockId, GPR_COUNT, HandleId, HeapRange, MemoryMeta, Opcode, ProcedureId, Type, ValueError,
    ValueId, WorkBudget,
};

/// Symbolic frame pointer matching [`super::eval`].
const SYMBOLIC_FRAME_POINTER: i64 = 0x1000_0000;

/// Number of reserved precolored FP register indices (`xmm0..xmm15`).
const FPR_COUNT: u32 = 16;

/// Integer operand/result width in Air selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirIntWidth {
    W32,
    W64,
}

impl AirIntWidth {
    pub const fn bytes(self) -> u32 {
        match self {
            AirIntWidth::W32 => 4,
            AirIntWidth::W64 => 8,
        }
    }

    pub const fn scalar_type(self) -> AirScalarType {
        match self {
            AirIntWidth::W32 => AirScalarType::Int32,
            AirIntWidth::W64 => AirScalarType::Int64,
        }
    }
}

/// Portable scalar register type (GP or FP bank + width) in Air selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirScalarType {
    Int32,
    Int64,
    Float,
    Double,
}

impl AirScalarType {
    pub const fn bank(self) -> Bank {
        match self {
            AirScalarType::Int32 | AirScalarType::Int64 => Bank::Gp,
            AirScalarType::Float | AirScalarType::Double => Bank::Fp,
        }
    }

    pub const fn bytes(self) -> u32 {
        match self {
            AirScalarType::Int32 | AirScalarType::Float => 4,
            AirScalarType::Int64 | AirScalarType::Double => 8,
        }
    }

    pub const fn is_int(self) -> bool {
        matches!(self, AirScalarType::Int32 | AirScalarType::Int64)
    }

    pub const fn is_float(self) -> bool {
        matches!(self, AirScalarType::Float | AirScalarType::Double)
    }

    pub const fn def_role(self) -> Role {
        match self {
            AirScalarType::Int32 => Role::ZDef,
            AirScalarType::Int64 | AirScalarType::Float | AirScalarType::Double => Role::Def,
        }
    }

    pub const fn from_b3(opcode: Opcode, ty: Type) -> Result<AirScalarType, ValueError> {
        match ty {
            Type::Int32 => Ok(AirScalarType::Int32),
            Type::Int64 => Ok(AirScalarType::Int64),
            Type::Float => Ok(AirScalarType::Float),
            Type::Double => Ok(AirScalarType::Double),
            Type::Tuple(_) => Err(ValueError::UnsupportedOpcode {
                opcode,
                detail: "tuple type is not yet supported in this Air selection stage",
            }),
            Type::Void => Err(ValueError::BadType {
                opcode,
                detail: "expected scalar numeric type in Air selection",
            }),
        }
    }
}

/// Checked base + signed 32-bit displacement memory address in Air selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AirAddress {
    pub base: Tmp,
    pub offset: i32,
}

/// One tuple value split into a temporary per element, matching the pinned
/// `B3LowerToAir::tmpsForTuple` contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirTupleValue {
    pub b3_value: ValueId,
    pub tmps: Vec<Tmp>,
    pub tys: Vec<AirScalarType>,
}

/// One opaque B3 `Patchpoint` selected as an Air patch operation with its
/// live arguments, split results, scratch counts, and exit stackmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirPatchpointValue {
    pub b3_value: ValueId,
    pub tag: u32,
    pub args: Vec<Tmp>,
    pub arg_tys: Vec<AirScalarType>,
    pub result: Option<u32>,
    /// Whether the split result group came from a tuple type. A scalar
    /// patchpoint result is the raw accumulator; a tuple applies the
    /// per-element mixing from the reference evaluator.
    pub result_is_tuple: bool,
    pub must_execute: bool,
    pub num_gp_scratch_registers: u8,
    pub num_fp_scratch_registers: u8,
    pub stackmap: u32,
}

/// One B3 `Patchpoint` to select as a scalar Linux x86-64 System V ABI call.
///
/// `arguments` names the C type of each patchpoint child in order. The
/// selected child temporaries become the call sources. `result` must match
/// the patchpoint scalar type, or a two-element tuple for [`CReturn::Pair`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirAbiCallSpec {
    pub patchpoint: ValueId,
    pub callee: CCallee,
    pub arguments: Vec<CValue>,
    pub result: CReturn,
}

/// One selected ABI call: its lowering, split result patchpoint and the Air
/// instructions already inserted into the selected block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirAbiCall {
    pub b3_value: ValueId,
    pub patchpoint: u32,
    pub lowering: CCallLowering,
}

/// One live B3 value recorded at a checked exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AirStackmapEntry {
    pub b3_value: ValueId,
    pub tmp: Tmp,
    pub ty: AirScalarType,
}

/// Live-value state at one checked exit or patchpoint, derived from the
/// verified Air liveness boundary at that instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirStackmap {
    pub block: BlockId,
    pub air_block: u32,
    pub inst_index: u32,
    pub entries: Vec<AirStackmapEntry>,
}

/// Physical destination of one stackmap value after register allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirStackmapLocation {
    Register { register: u32 },
    Spill { offset_from_fp: i64, byte_size: u32 },
    Unassigned,
}

/// One live stackmap value placed by an [`Allocation`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocatedStackmapEntry {
    pub b3_value: ValueId,
    pub tmp: Tmp,
    pub ty: AirScalarType,
    pub location: AirStackmapLocation,
}

/// A checked-exit stackmap with each live value resolved to a register or a
/// frame slot by a completed [`Allocation`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocatedStackmap {
    pub block: BlockId,
    pub air_block: u32,
    pub inst_index: u32,
    pub entries: Vec<AllocatedStackmapEntry>,
}

/// Selected Air operation, 1-to-1 with each [`AirInst`] in [`AirSelection::code`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirOp {
    Nop,
    MoveImm32 {
        dst: Tmp,
        value: i32,
    },
    MoveImm64 {
        dst: Tmp,
        value: i64,
    },
    MoveImmF32 {
        dst: Tmp,
        bits: u32,
    },
    MoveImmF64 {
        dst: Tmp,
        bits: u64,
    },
    CopyReg {
        src: Tmp,
        dst: Tmp,
    },
    LoadFramePointer {
        dst: Tmp,
    },
    Move {
        ty: AirScalarType,
        src: Tmp,
        dst: Tmp,
    },
    Depend {
        width: AirIntWidth,
        phantom: Tmp,
        dst: Tmp,
    },
    PhiRead {
        ty: AirScalarType,
        shadow: Tmp,
        dst: Tmp,
    },
    UpsilonMove {
        ty: AirScalarType,
        src: Tmp,
        shadow: Tmp,
    },
    Unary {
        op: Opcode,
        src_ty: AirScalarType,
        dst_ty: AirScalarType,
        src: Tmp,
        dst: Tmp,
    },
    Binary {
        op: Opcode,
        chill: bool,
        ty: AirScalarType,
        lhs: Tmp,
        rhs: Tmp,
        dst: Tmp,
    },
    Compare {
        op: Opcode,
        operand_ty: AirScalarType,
        lhs: Tmp,
        rhs: Tmp,
        dst: Tmp,
    },
    /// `Check`: side-exit when the integer predicate is non-zero.
    Check {
        predicate: Tmp,
        width: AirIntWidth,
        stackmap: u32,
    },
    /// `CheckAdd`/`CheckSub`/`CheckMul`: compute the result and side-exit on
    /// signed overflow.
    CheckedBinary {
        op: Opcode,
        ty: AirScalarType,
        lhs: Tmp,
        rhs: Tmp,
        dst: Tmp,
        stackmap: u32,
    },
    /// `BottomTuple`: define every component of a split tuple as zero.
    BottomTuple {
        tuple: u32,
    },
    /// `Extract`: copy one split tuple component into the scalar result.
    Extract {
        ty: AirScalarType,
        src: Tmp,
        dst: Tmp,
    },
    /// `Phi` of a tuple: copy every component from the shadow group.
    TuplePhiRead {
        shadow: u32,
        tuple: u32,
    },
    /// `Upsilon` of a tuple: copy every component into the shadow group.
    TupleUpsilon {
        tuple: u32,
        shadow: u32,
    },
    /// Opaque `Patchpoint` with live arguments, split results and a stackmap.
    Patchpoint {
        patchpoint: u32,
    },
    /// One argument, preserve or result move of a selected ABI call.
    AbiMove {
        call: u32,
    },
    /// The patch of a selected ABI call. Evaluates the deterministic
    /// patchpoint result used by the reference B3 evaluator.
    CCall {
        call: u32,
    },
    Select {
        ty: AirScalarType,
        cond: Tmp,
        if_true: Tmp,
        if_false: Tmp,
        dst: Tmp,
    },
    Load {
        addr: AirAddress,
        meta: MemoryMeta,
        dst: Tmp,
    },
    Store {
        value: Tmp,
        addr: AirAddress,
        meta: MemoryMeta,
    },
    Fence {
        read: HeapRange,
        write: HeapRange,
    },
    Jump {
        target: u32,
    },
    Branch {
        cond: Tmp,
        cond_width: AirIntWidth,
        taken: u32,
        not_taken: u32,
    },
    Return {
        value: Option<(Tmp, AirScalarType)>,
    },
    Oops,
}

/// One selected Air basic block pairing its B3 origin block with typed [`AirOp`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedAirBlock {
    pub air_index: u32,
    pub b3_block: BlockId,
    pub ops: Vec<AirOp>,
    pub b3_values: Vec<ValueId>,
}

/// Verified pure B3-to-Air selection output across GP and FP banks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirSelection {
    proc_id: ProcedureId,
    cfg_epoch: u64,
    code: AirCode,
    liveness: AirLiveness,
    blocks: Vec<SelectedAirBlock>,
    b3_to_air_block: HashMap<BlockId, u32>,
    b3_to_tmp: HashMap<ValueId, Tmp>,
    b3_to_tuple_tmps: HashMap<ValueId, u32>,
    phi_to_shadow_tmp: HashMap<ValueId, Tmp>,
    phi_to_shadow_tuple: HashMap<ValueId, u32>,
    tuple_values: Vec<AirTupleValue>,
    patchpoints: Vec<AirPatchpointValue>,
    abi_calls: Vec<AirAbiCall>,
    stackmaps: Vec<AirStackmap>,
    precolored_gprs: BTreeMap<Tmp, u32>,
    precolored_fprs: BTreeMap<Tmp, u32>,
    gp_tmp_widths: BTreeMap<Tmp, u32>,
    fp_tmp_widths: BTreeMap<Tmp, u32>,
}

impl AirSelection {
    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
    }

    pub fn is_stale(&self, proc: &Procedure) -> bool {
        self.proc_id != proc.id() || self.cfg_epoch != proc.cfg_epoch()
    }

    pub fn require_fresh(&self, proc: &Procedure) -> Result<(), ValueError> {
        if self.is_stale(proc) {
            return Err(ValueError::StaleAnalysis {
                expected_epoch: self.cfg_epoch,
                actual_epoch: proc.cfg_epoch(),
            });
        }
        Ok(())
    }

    /// Public [`crate::air::Code`] ready for `air::analyze`, `air::build_interference`,
    /// `air::allocate`, and `air::verify_allocation`.
    pub fn code(&self) -> &AirCode {
        &self.code
    }

    /// Verified [`crate::air::Liveness`] computed by `air::analyze` during selection.
    pub fn liveness(&self) -> &AirLiveness {
        &self.liveness
    }

    pub fn blocks(&self) -> &[SelectedAirBlock] {
        &self.blocks
    }

    pub fn air_block_of(&self, b3_block: BlockId) -> Option<u32> {
        self.b3_to_air_block.get(&b3_block).copied()
    }

    pub fn tmp_of(&self, b3_value: ValueId) -> Option<Tmp> {
        self.b3_to_tmp.get(&b3_value).copied()
    }

    pub fn phi_shadow_tmp_of(&self, phi: ValueId) -> Option<Tmp> {
        self.phi_to_shadow_tmp.get(&phi).copied()
    }

    /// Split temporary group of a tuple-valued B3 value.
    pub fn tuple_group_of(&self, value: ValueId) -> Option<u32> {
        self.b3_to_tuple_tmps.get(&value).copied()
    }

    pub fn tuple_value(&self, group: u32) -> Option<&AirTupleValue> {
        self.tuple_values.get(group as usize)
    }

    /// Split component temporaries of a tuple-valued B3 value.
    pub fn tuple_tmps_of(&self, value: ValueId) -> Option<&[Tmp]> {
        let group = self.tuple_group_of(value)?;
        self.tuple_value(group).map(|tuple| tuple.tmps.as_slice())
    }

    pub fn tuple_values(&self) -> &[AirTupleValue] {
        &self.tuple_values
    }

    pub fn patchpoints(&self) -> &[AirPatchpointValue] {
        &self.patchpoints
    }

    pub fn abi_calls(&self) -> &[AirAbiCall] {
        &self.abi_calls
    }

    /// Live-value stackmaps recorded at checked exits, in selection order.
    pub fn stackmaps(&self) -> &[AirStackmap] {
        &self.stackmaps
    }

    pub fn stackmap(&self, index: u32) -> Option<&AirStackmap> {
        self.stackmaps.get(index as usize)
    }

    /// Resolve one stackmap through a completed [`Allocation`]. A live value
    /// is either in a physical register or in its bank's spill slot; an
    /// entry that is neither stays explicitly [`AirStackmapLocation::Unassigned`].
    pub fn stackmap_with_allocation(
        &self,
        allocation: &Allocation,
        index: u32,
    ) -> Option<AllocatedStackmap> {
        let stackmap = self.stackmap(index)?;
        let mut entries = Vec::with_capacity(stackmap.entries.len());
        for entry in &stackmap.entries {
            let bank = match entry.tmp.bank {
                Bank::Gp => &allocation.gp,
                Bank::Fp => &allocation.fp,
            };
            let location = if let Some(register) = bank.coloring.register(entry.tmp) {
                AirStackmapLocation::Register { register }
            } else if let Some(slot) = bank.frame.slot(entry.tmp) {
                AirStackmapLocation::Spill {
                    offset_from_fp: slot.offset_from_fp,
                    byte_size: slot.byte_size,
                }
            } else {
                AirStackmapLocation::Unassigned
            };
            entries.push(AllocatedStackmapEntry {
                b3_value: entry.b3_value,
                tmp: entry.tmp,
                ty: entry.ty,
                location,
            });
        }
        Some(AllocatedStackmap {
            block: stackmap.block,
            air_block: stackmap.air_block,
            inst_index: stackmap.inst_index,
            entries,
        })
    }

    pub fn precolored_gprs(&self) -> &BTreeMap<Tmp, u32> {
        &self.precolored_gprs
    }

    pub fn precolored_fprs(&self) -> &BTreeMap<Tmp, u32> {
        &self.precolored_fprs
    }

    /// GP temporary spill widths (alias retained for integer-only callers).
    pub fn tmp_widths(&self) -> &BTreeMap<Tmp, u32> {
        &self.gp_tmp_widths
    }

    pub fn gp_tmp_widths(&self) -> &BTreeMap<Tmp, u32> {
        &self.gp_tmp_widths
    }

    pub fn fp_tmp_widths(&self) -> &BTreeMap<Tmp, u32> {
        &self.fp_tmp_widths
    }

    /// Run public [`crate::air::allocate`] over GP temporaries (with empty FP palette).
    pub fn allocate_gp(&self, gp_palette: &[u32]) -> Result<Allocation, AllocateError> {
        self.allocate_banks(gp_palette, &[])
    }

    /// Run public [`crate::air::allocate`] (coloring, spill assignment,
    /// spill/fill planning, and independent [`crate::air::verify_allocation`])
    /// over both GP and FP banks simultaneously.
    pub fn allocate_banks(
        &self,
        gp_palette: &[u32],
        fp_palette: &[u32],
    ) -> Result<Allocation, AllocateError> {
        let opts = AllocateOptions {
            gp: BankBudget {
                palette: gp_palette.to_vec(),
                precolored: self.precolored_gprs.clone(),
                widths: self.gp_tmp_widths.clone(),
            },
            fp: BankBudget {
                palette: fp_palette.to_vec(),
                precolored: self.precolored_fprs.clone(),
                widths: self.fp_tmp_widths.clone(),
            },
            ..AllocateOptions::default()
        };
        air::allocate(&self.code, &opts)
    }
}

fn int_width_of(opcode: Opcode, ty: Type) -> Result<AirIntWidth, ValueError> {
    match ty {
        Type::Int32 => Ok(AirIntWidth::W32),
        Type::Int64 => Ok(AirIntWidth::W64),
        _ => Err(ValueError::BadType {
            opcode,
            detail: "expected Int32 or Int64 type in Air selection",
        }),
    }
}

fn push_unique_use(mentions: &mut Vec<Mention>, tmp: Tmp) {
    let m = Mention::new(tmp, Role::Use);
    if !mentions.contains(&m) {
        mentions.push(m);
    }
}

fn coalescable_copy(ty: AirScalarType, src: Tmp, dst: Tmp) -> AirInst {
    debug_assert_eq!(src.bank, dst.bank);
    match ty {
        AirScalarType::Int32 => AirInst::coalescable_zmove(src, dst),
        AirScalarType::Int64 | AirScalarType::Float | AirScalarType::Double => {
            AirInst::coalescable_move(src, dst)
        }
    }
}

fn scalar_type_of_tmp(
    tmp: Tmp,
    gp_widths: &BTreeMap<Tmp, u32>,
    fp_widths: &BTreeMap<Tmp, u32>,
) -> Option<AirScalarType> {
    match tmp.bank {
        Bank::Gp => match gp_widths.get(&tmp).copied()? {
            4 => Some(AirScalarType::Int32),
            8 => Some(AirScalarType::Int64),
            _ => None,
        },
        Bank::Fp => match fp_widths.get(&tmp).copied()? {
            4 => Some(AirScalarType::Float),
            8 => Some(AirScalarType::Double),
            _ => None,
        },
    }
}

fn note_call_physical_tmp(
    tmp: Tmp,
    precolored_gprs: &mut BTreeMap<Tmp, u32>,
    precolored_fprs: &mut BTreeMap<Tmp, u32>,
    gp_widths: &mut BTreeMap<Tmp, u32>,
    fp_widths: &mut BTreeMap<Tmp, u32>,
) {
    match tmp.bank {
        Bank::Gp if tmp.index < u32::from(GPR_COUNT) => {
            precolored_gprs.entry(tmp).or_insert(tmp.index);
            gp_widths.entry(tmp).or_insert(8);
        }
        Bank::Fp if tmp.index < FPR_COUNT => {
            precolored_fprs.entry(tmp).or_insert(tmp.index);
            fp_widths.entry(tmp).or_insert(8);
        }
        _ => {}
    }
}

fn note_callee_physical_tmps(
    callee: CCallee,
    precolored_gprs: &mut BTreeMap<Tmp, u32>,
    precolored_fprs: &mut BTreeMap<Tmp, u32>,
    gp_widths: &mut BTreeMap<Tmp, u32>,
    fp_widths: &mut BTreeMap<Tmp, u32>,
) {
    let mut note = |tmp: Tmp| {
        note_call_physical_tmp(tmp, precolored_gprs, precolored_fprs, gp_widths, fp_widths);
    };
    match callee {
        CCallee::Tmp { tmp, .. } => note(tmp),
        CCallee::Addr { base, .. } => note(base),
        CCallee::Index { base, index, .. } => {
            note(base);
            note(index);
        }
        CCallee::BigImm { .. } | CCallee::Imm | CCallee::Address => {}
    }
}

fn abi_value_matches(c_value: CValue, ty: Type) -> bool {
    matches!(
        (c_value, ty),
        (CValue::Int32, Type::Int32)
            | (CValue::Int64, Type::Int64)
            | (CValue::Float, Type::Float)
            | (CValue::Double, Type::Double)
    )
}

fn validate_abi_call_spec(proc: &Procedure, spec: &AirAbiCallSpec) -> Result<(), ValueError> {
    let value = proc
        .get_value(spec.patchpoint)
        .ok_or(ValueError::OutOfRange {
            id: HandleId::Value(spec.patchpoint),
        })?;
    if value.opcode() != Opcode::Patchpoint {
        return Err(ValueError::BadType {
            opcode: value.opcode(),
            detail: "ABI call spec must name a Patchpoint value",
        });
    }
    if value.num_children() != spec.arguments.len() {
        return Err(ValueError::BadChildCount {
            opcode: Opcode::Patchpoint,
            num_args: spec.arguments.len(),
        });
    }
    for (index, &c_value) in spec.arguments.iter().enumerate() {
        if !abi_value_matches(c_value, proc.value(value.child(index)).ty()) {
            return Err(ValueError::BadType {
                opcode: Opcode::Patchpoint,
                detail: "ABI call argument type does not match the patchpoint child",
            });
        }
    }
    let matches_result = match spec.result {
        CReturn::Value(CValue::Void) => value.ty() == Type::Void,
        CReturn::Value(c_value) => abi_value_matches(c_value, value.ty()),
        CReturn::Pair(first, second) => {
            let Some(elements) = proc.tuple_for_type(value.ty()) else {
                return Err(ValueError::BadType {
                    opcode: Opcode::Patchpoint,
                    detail: "pair ABI result requires a registered Tuple type",
                });
            };
            elements.len() == 2
                && abi_value_matches(first, elements[0])
                && abi_value_matches(second, elements[1])
        }
    };
    if !matches_result {
        return Err(ValueError::BadType {
            opcode: Opcode::Patchpoint,
            detail: "ABI call result type does not match the patchpoint type",
        });
    }
    Ok(())
}

fn abi_error(_error: CCallError) -> ValueError {
    ValueError::Validation {
        block: None,
        value: None,
        detail: "selected ABI call was rejected by air::lower_c_call",
    }
}

fn c_value_scalar_type(c_value: CValue) -> Option<AirScalarType> {
    match c_value {
        CValue::Int32 => Some(AirScalarType::Int32),
        CValue::Int64 => Some(AirScalarType::Int64),
        CValue::Float => Some(AirScalarType::Float),
        CValue::Double => Some(AirScalarType::Double),
        CValue::Void | CValue::V128 | CValue::Tuple => None,
    }
}

fn checked_exit_stackmap(
    liveness: &AirLiveness,
    block: &SelectedAirBlock,
    inst_index: usize,
    tmp_to_b3: &HashMap<Tmp, ValueId>,
    gp_widths: &BTreeMap<Tmp, u32>,
    fp_widths: &BTreeMap<Tmp, u32>,
) -> AirStackmap {
    let live = &liveness.blocks[block.air_index as usize].boundaries[inst_index].live;
    let mut entries = Vec::new();
    for &tmp in live {
        let Some(&b3_value) = tmp_to_b3.get(&tmp) else {
            continue;
        };
        let Some(ty) = scalar_type_of_tmp(tmp, gp_widths, fp_widths) else {
            continue;
        };
        entries.push(AirStackmapEntry { b3_value, tmp, ty });
    }
    entries.sort_by_key(|entry| (entry.tmp.bank, entry.tmp.index, entry.b3_value.index()));
    AirStackmap {
        block: block.b3_block,
        air_block: block.air_index,
        inst_index: inst_index as u32,
        entries,
    }
}

/// Select a validated B3 [`Procedure`] into a verified [`AirSelection`],
/// bounded by `budget`.
///
/// Supports scalar integer (`Int32`/`Int64`), floating-point (`Float`/`Double`),
/// memory (`Load`/`Store`/`Fence`), checked arithmetic (`Check`,
/// `CheckAdd`/`CheckSub`/`CheckMul`) with live-value stackmaps, split tuples
/// (`BottomTuple`, `Extract`, tuple `Phi`/`Upsilon`), opaque `Patchpoint`
/// nodes, and control (`Jump`/`Branch`/`Return`/`Oops`, scalar
/// `Phi`/`Upsilon`). Explicitly refuses unsupported opcodes (`Get`/`Set`,
/// `Switch`/`EntrySwitch`) and tuple-valued patchpoint arguments.
pub fn select_b3_to_air(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    select_b3_to_air_with_abi_calls(proc, budget, &[])
}

/// Select a validated B3 [`Procedure`] and lower the listed `Patchpoint`
/// values as Linux x86-64 System V scalar ABI calls.
pub fn select_b3_to_air_with_abi_calls(
    proc: &mut Procedure,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
) -> Result<AirSelection, ValueError> {
    let plan = LoweringPlan::build(proc)?;
    select_lowering_plan_to_air_with_abi_calls(proc, &plan, budget, calls)
}

/// Select a frozen [`LoweringPlan`] into a verified [`AirSelection`], checking
/// freshness against `proc` and enforcing `budget`.
pub fn select_lowering_plan_to_air(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    select_lowering_plan_to_air_with_abi_calls(proc, plan, budget, &[])
}

/// Select a frozen [`LoweringPlan`] and lower the listed `Patchpoint` values
/// as scalar ABI calls before verifying the resulting Air code.
pub fn select_lowering_plan_to_air_with_abi_calls(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
) -> Result<AirSelection, ValueError> {
    plan.require_fresh(proc)?;
    let mut abi_specs: HashMap<ValueId, &AirAbiCallSpec> = HashMap::with_capacity(calls.len());
    for spec in calls {
        validate_abi_call_spec(proc, spec)?;
        if abi_specs.insert(spec.patchpoint, spec).is_some() {
            return Err(ValueError::Validation {
                block: None,
                value: Some(spec.patchpoint),
                detail: "duplicate ABI call specification for one Patchpoint",
            });
        }
    }
    let mut tracker = budget.tracker("select_b3_to_air");

    let lower_blocks = plan.blocks();
    if lower_blocks.len() > MAX_BLOCKS {
        return Err(ValueError::BudgetExceeded {
            pass: "select_b3_to_air_blocks",
            limit: MAX_BLOCKS,
        });
    }

    // Reserve indices 0..16 in both GP and FP banks for precolored physical registers.
    let mut next_gp: u32 = u32::from(GPR_COUNT);
    let mut next_fp: u32 = FPR_COUNT;
    let mut gp_tmp_widths: BTreeMap<Tmp, u32> = BTreeMap::new();
    let mut fp_tmp_widths: BTreeMap<Tmp, u32> = BTreeMap::new();

    let mut alloc_tmp = |ty: AirScalarType,
                         gp_w: &mut BTreeMap<Tmp, u32>,
                         fp_w: &mut BTreeMap<Tmp, u32>|
     -> Result<Tmp, ValueError> {
        let t = match ty.bank() {
            Bank::Gp => {
                if next_gp > MAX_TMP_INDEX {
                    return Err(ValueError::BudgetExceeded {
                        pass: "select_b3_to_air_tmps",
                        limit: MAX_TMP_INDEX as usize,
                    });
                }
                let tmp = Tmp::gp(next_gp);
                next_gp += 1;
                gp_w.insert(tmp, ty.bytes());
                tmp
            }
            Bank::Fp => {
                if next_fp > MAX_TMP_INDEX {
                    return Err(ValueError::BudgetExceeded {
                        pass: "select_b3_to_air_tmps",
                        limit: MAX_TMP_INDEX as usize,
                    });
                }
                let tmp = Tmp::fp(next_fp);
                next_fp += 1;
                fp_w.insert(tmp, ty.bytes());
                tmp
            }
        };
        Ok(t)
    };

    let mut b3_to_air_block: HashMap<BlockId, u32> = HashMap::with_capacity(lower_blocks.len());
    for lb in lower_blocks {
        b3_to_air_block.insert(lb.b3_id, lb.lower_id.0);
    }

    let mut b3_to_tmp: HashMap<ValueId, Tmp> = HashMap::new();
    let mut b3_to_tuple_tmps: HashMap<ValueId, u32> = HashMap::new();
    let mut phi_to_shadow_tmp: HashMap<ValueId, Tmp> = HashMap::new();
    let mut phi_to_shadow_tuple: HashMap<ValueId, u32> = HashMap::new();
    let mut tuple_values: Vec<AirTupleValue> = Vec::new();
    let mut patchpoints: Vec<AirPatchpointValue> = Vec::new();
    let mut abi_calls: Vec<AirAbiCall> = Vec::new();
    let mut patchpoint_result_group: HashMap<ValueId, u32> = HashMap::new();
    let mut precolored_gprs: BTreeMap<Tmp, u32> = BTreeMap::new();
    let mut precolored_fprs: BTreeMap<Tmp, u32> = BTreeMap::new();

    // Pre-assign virtual Tmps in the appropriate GP/FP bank for every scalar B3 value.
    for lb in lower_blocks {
        if lb.ops.len() > MAX_INSTS {
            return Err(ValueError::BudgetExceeded {
                pass: "select_b3_to_air_insts",
                limit: MAX_INSTS,
            });
        }
        for op in &lb.ops {
            tracker.tick()?;
            let opcode = op.kind.opcode();
            match opcode {
                Opcode::Const32
                | Opcode::Const64
                | Opcode::ConstFloat
                | Opcode::ConstDouble
                | Opcode::ArgumentReg
                | Opcode::FramePointer
                | Opcode::Nop
                | Opcode::Identity
                | Opcode::Opaque
                | Opcode::Depend
                | Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Mod
                | Opcode::UDiv
                | Opcode::UMod
                | Opcode::MulHigh
                | Opcode::UMulHigh
                | Opcode::FMin
                | Opcode::FMax
                | Opcode::BitAnd
                | Opcode::BitOr
                | Opcode::BitXor
                | Opcode::Shl
                | Opcode::SShr
                | Opcode::ZShr
                | Opcode::RotL
                | Opcode::RotR
                | Opcode::Clz
                | Opcode::Ctz
                | Opcode::Popcount
                | Opcode::Neg
                | Opcode::Abs
                | Opcode::Sqrt
                | Opcode::Ceil
                | Opcode::Floor
                | Opcode::FTrunc
                | Opcode::PurifyNaN
                | Opcode::FloatToDouble
                | Opcode::DoubleToFloat
                | Opcode::IToD
                | Opcode::IToF
                | Opcode::BitwiseCast
                | Opcode::SExt8
                | Opcode::SExt16
                | Opcode::SExt8To64
                | Opcode::SExt16To64
                | Opcode::SExt32
                | Opcode::ZExt32
                | Opcode::Trunc
                | Opcode::Equal
                | Opcode::NotEqual
                | Opcode::LessThan
                | Opcode::GreaterThan
                | Opcode::LessEqual
                | Opcode::GreaterEqual
                | Opcode::Above
                | Opcode::Below
                | Opcode::AboveEqual
                | Opcode::BelowEqual
                | Opcode::EqualOrUnordered
                | Opcode::Check
                | Opcode::CheckAdd
                | Opcode::CheckSub
                | Opcode::CheckMul
                | Opcode::BottomTuple
                | Opcode::Extract
                | Opcode::Patchpoint
                | Opcode::Select
                | Opcode::Load
                | Opcode::Store
                | Opcode::Fence
                | Opcode::Phi
                | Opcode::Upsilon
                | Opcode::Jump
                | Opcode::Branch
                | Opcode::Return
                | Opcode::Oops => {}
                _ => {
                    return Err(ValueError::UnsupportedOpcode {
                        opcode,
                        detail: "opcode is outside the supported B3-to-Air selection subset",
                    });
                }
            }

            if opcode == Opcode::Patchpoint {
                if op.ty != Type::Void {
                    let is_tuple = op.ty.is_tuple();
                    let element_types: Vec<Type> = if is_tuple {
                        proc.tuple_for_type(op.ty)
                            .ok_or(ValueError::BadType {
                                opcode,
                                detail: "Patchpoint references an unregistered Tuple type",
                            })?
                            .to_vec()
                    } else {
                        vec![op.ty]
                    };
                    let mut tmps = Vec::with_capacity(element_types.len());
                    let mut tys = Vec::with_capacity(element_types.len());
                    for element_ty in element_types {
                        let st = AirScalarType::from_b3(opcode, element_ty)?;
                        tmps.push(alloc_tmp(st, &mut gp_tmp_widths, &mut fp_tmp_widths)?);
                        tys.push(st);
                    }
                    let group = tuple_values.len() as u32;
                    tuple_values.push(AirTupleValue {
                        b3_value: op.b3_id,
                        tmps: tmps.clone(),
                        tys,
                    });
                    patchpoint_result_group.insert(op.b3_id, group);
                    if is_tuple {
                        b3_to_tuple_tmps.insert(op.b3_id, group);
                    } else {
                        b3_to_tmp.insert(op.b3_id, tmps[0]);
                    }
                }
            } else if op.ty.is_tuple() {
                let element_types = proc
                    .tuple_for_type(op.ty)
                    .ok_or(ValueError::BadType {
                        opcode,
                        detail: "tuple type is not registered in this procedure",
                    })?
                    .to_vec();
                let mut tmps = Vec::with_capacity(element_types.len());
                let mut tys = Vec::with_capacity(element_types.len());
                for element_ty in &element_types {
                    let st = AirScalarType::from_b3(opcode, *element_ty)?;
                    tmps.push(alloc_tmp(st, &mut gp_tmp_widths, &mut fp_tmp_widths)?);
                    tys.push(st);
                }
                let group = tuple_values.len() as u32;
                tuple_values.push(AirTupleValue {
                    b3_value: op.b3_id,
                    tmps,
                    tys: tys.clone(),
                });
                b3_to_tuple_tmps.insert(op.b3_id, group);
                if opcode == Opcode::Phi {
                    let mut shadow_tmps = Vec::with_capacity(element_types.len());
                    for element_ty in &element_types {
                        let st = AirScalarType::from_b3(opcode, *element_ty)?;
                        shadow_tmps.push(alloc_tmp(st, &mut gp_tmp_widths, &mut fp_tmp_widths)?);
                    }
                    let shadow = tuple_values.len() as u32;
                    tuple_values.push(AirTupleValue {
                        b3_value: op.b3_id,
                        tmps: shadow_tmps,
                        tys,
                    });
                    phi_to_shadow_tuple.insert(op.b3_id, shadow);
                }
            } else if op.ty != Type::Void {
                let st = AirScalarType::from_b3(opcode, op.ty)?;
                let dst = alloc_tmp(st, &mut gp_tmp_widths, &mut fp_tmp_widths)?;
                b3_to_tmp.insert(op.b3_id, dst);
                if opcode == Opcode::Phi {
                    let shadow = alloc_tmp(st, &mut gp_tmp_widths, &mut fp_tmp_widths)?;
                    phi_to_shadow_tmp.insert(op.b3_id, shadow);
                }
            }
        }
    }

    let mut air_blocks = Vec::with_capacity(lower_blocks.len());
    let mut selected_blocks = Vec::with_capacity(lower_blocks.len());
    let map_lower_block = |id: LowerBlockId| -> u32 { id.0 };

    for lb in lower_blocks {
        let mut insts = Vec::with_capacity(lb.ops.len());
        let mut ops = Vec::with_capacity(lb.ops.len());
        let mut b3_values = Vec::with_capacity(lb.ops.len());

        for lo in &lb.ops {
            tracker.tick()?;
            let opcode = lo.kind.opcode();
            let b3_val = proc.value(lo.b3_id);
            if let Some(spec) = abi_specs.get(&lo.b3_id).copied() {
                let mut call_args = Vec::with_capacity(spec.arguments.len());
                let mut arg_tmps = Vec::with_capacity(spec.arguments.len());
                let mut arg_tys = Vec::with_capacity(spec.arguments.len());
                for (index, &c_value) in spec.arguments.iter().enumerate() {
                    let child_id = b3_val.child(index);
                    let tmp = b3_to_tmp
                        .get(&child_id)
                        .copied()
                        .ok_or(ValueError::OutOfRange {
                            id: HandleId::Value(child_id),
                        })?;
                    arg_tmps.push(tmp);
                    arg_tys.push(c_value_scalar_type(c_value).ok_or(ValueError::BadType {
                        opcode,
                        detail: "ABI call argument has no scalar Air type",
                    })?);
                    call_args.push(CCallArg::loc(c_value, ShuffleLoc::reg(tmp)));
                }

                let result_group = patchpoint_result_group.get(&lo.b3_id).copied();
                let mut destinations = Vec::new();
                match spec.result {
                    CReturn::Value(CValue::Void) => {}
                    CReturn::Value(_) => {
                        let group = result_group.ok_or(ValueError::BadType {
                            opcode,
                            detail: "ABI call result is missing its patchpoint result group",
                        })?;
                        destinations.push(ShuffleLoc::reg(tuple_values[group as usize].tmps[0]));
                    }
                    CReturn::Pair(_, _) => {
                        let group = result_group.ok_or(ValueError::BadType {
                            opcode,
                            detail: "ABI call pair result is missing its result group",
                        })?;
                        let tmps = &tuple_values[group as usize].tmps;
                        if tmps.len() != 2 {
                            return Err(ValueError::BadType {
                                opcode,
                                detail: "ABI call pair result requires exactly two tuple elements",
                            });
                        }
                        destinations.push(ShuffleLoc::reg(tmps[0]));
                        destinations.push(ShuffleLoc::reg(tmps[1]));
                    }
                }

                let lowering = air::lower_c_call(
                    CallingConvention::LinuxX64SysV,
                    spec.callee,
                    &call_args,
                    spec.result,
                    &destinations,
                    &ShuffleScratch::default(),
                )
                .map_err(abi_error)?;
                let generated = lowering.insts().map_err(abi_error)?;
                note_callee_physical_tmps(
                    spec.callee,
                    &mut precolored_gprs,
                    &mut precolored_fprs,
                    &mut gp_tmp_widths,
                    &mut fp_tmp_widths,
                );
                let call_inst = lowering.call.inst().map_err(abi_error)?;
                for mention in &call_inst.mentions {
                    note_call_physical_tmp(
                        mention.tmp,
                        &mut precolored_gprs,
                        &mut precolored_fprs,
                        &mut gp_tmp_widths,
                        &mut fp_tmp_widths,
                    );
                }
                for &tmp in call_inst
                    .early_clobbers
                    .iter()
                    .chain(&call_inst.late_clobbers)
                {
                    note_call_physical_tmp(
                        tmp,
                        &mut precolored_gprs,
                        &mut precolored_fprs,
                        &mut gp_tmp_widths,
                        &mut fp_tmp_widths,
                    );
                }
                let argument_moves = match &lowering.arguments {
                    CCallArguments::Split { stack, registers } => stack.len() + registers.len(),
                    CCallArguments::Simultaneous { copies, immediates } => {
                        immediates.len() + copies.steps.len()
                    }
                };
                let patchpoint = patchpoints.len() as u32;
                patchpoints.push(AirPatchpointValue {
                    b3_value: lo.b3_id,
                    tag: b3_val
                        .as_patchpoint()
                        .ok_or(ValueError::BadPayload { opcode })?
                        .tag,
                    args: arg_tmps,
                    arg_tys,
                    result: result_group,
                    result_is_tuple: lo.ty.is_tuple(),
                    must_execute: b3_val.must_execute(),
                    num_gp_scratch_registers: b3_val
                        .as_patchpoint()
                        .ok_or(ValueError::BadPayload { opcode })?
                        .num_gp_scratch_registers,
                    num_fp_scratch_registers: b3_val
                        .as_patchpoint()
                        .ok_or(ValueError::BadPayload { opcode })?
                        .num_fp_scratch_registers,
                    stackmap: u32::MAX,
                });
                let call = abi_calls.len() as u32;
                let call_index = lowering.preserve.len() + argument_moves;
                abi_calls.push(AirAbiCall {
                    b3_value: lo.b3_id,
                    patchpoint,
                    lowering,
                });
                for (index, inst) in generated.into_iter().enumerate() {
                    tracker.tick()?;
                    insts.push(inst);
                    ops.push(if index == call_index {
                        AirOp::CCall { call }
                    } else {
                        AirOp::AbiMove { call }
                    });
                    b3_values.push(lo.b3_id);
                }
                continue;
            }
            let child_tmp = |ci: usize| -> Result<(Tmp, AirScalarType), ValueError> {
                let cid = b3_val.child(ci);
                let c_ty = proc.value(cid).ty();
                let st = AirScalarType::from_b3(opcode, c_ty)?;
                let t = b3_to_tmp.get(&cid).copied().ok_or(ValueError::OutOfRange {
                    id: HandleId::Value(cid),
                })?;
                Ok((t, st))
            };

            let (air_inst, air_op) =
                match opcode {
                    Opcode::Nop => (AirInst::pad(), AirOp::Nop),
                    Opcode::Const32 => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let value = b3_val.as_const32().unwrap_or(0);
                        (
                            AirInst::mentions([Mention::new(dst, Role::ZDef)]),
                            AirOp::MoveImm32 { dst, value },
                        )
                    }
                    Opcode::Const64 => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let value = b3_val.as_const64().unwrap_or(0);
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::MoveImm64 { dst, value },
                        )
                    }
                    Opcode::ConstFloat => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let bits = b3_val.as_const_float().unwrap_or(0.0).to_bits();
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::MoveImmF32 { dst, bits },
                        )
                    }
                    Opcode::ConstDouble => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let bits = b3_val.as_const_double().unwrap_or(0.0).to_bits();
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::MoveImmF64 { dst, bits },
                        )
                    }
                    Opcode::ArgumentReg => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let reg = b3_val
                            .as_argument_reg()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let r_idx = u32::from(reg.index());
                        let src = Tmp::gp(r_idx);
                        precolored_gprs.insert(src, r_idx);
                        gp_tmp_widths.insert(src, 8);
                        (
                            AirInst::coalescable_move(src, dst),
                            AirOp::CopyReg { src, dst },
                        )
                    }
                    Opcode::FramePointer => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::LoadFramePointer { dst },
                        )
                    }
                    Opcode::Identity | Opcode::Opaque => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let (src, ty) = child_tmp(0)?;
                        (coalescable_copy(ty, src, dst), AirOp::Move { ty, src, dst })
                    }
                    Opcode::Depend => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let width = int_width_of(opcode, lo.ty)?;
                        let (phantom, _) = child_tmp(0)?;
                        (
                            AirInst::mentions([
                                Mention::new(phantom, Role::Use),
                                Mention::new(dst, width.scalar_type().def_role()),
                            ]),
                            AirOp::Depend {
                                width,
                                phantom,
                                dst,
                            },
                        )
                    }
                    Opcode::BottomTuple => {
                        let tuple = b3_to_tuple_tmps[&lo.b3_id];
                        let group = &tuple_values[tuple as usize];
                        let mut mentions = Vec::with_capacity(group.tmps.len());
                        for (&dst, &ty) in group.tmps.iter().zip(&group.tys) {
                            mentions.push(Mention::new(dst, ty.def_role()));
                        }
                        (AirInst::mentions(mentions), AirOp::BottomTuple { tuple })
                    }
                    Opcode::Extract => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let ty = AirScalarType::from_b3(opcode, lo.ty)?;
                        let child_id = b3_val.child(0);
                        let tuple = b3_to_tuple_tmps.get(&child_id).copied().ok_or(
                            ValueError::OutOfRange {
                                id: HandleId::Value(child_id),
                            },
                        )?;
                        let index = b3_val
                            .as_extract_index()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let src = *tuple_values[tuple as usize]
                            .tmps
                            .get(index as usize)
                            .ok_or(ValueError::Validation {
                                block: Some(lb.b3_id),
                                value: Some(lo.b3_id),
                                detail: "Extract index is out of bounds for the split tuple",
                            })?;
                        (
                            coalescable_copy(ty, src, dst),
                            AirOp::Extract { ty, src, dst },
                        )
                    }
                    Opcode::Patchpoint => {
                        let meta = b3_val
                            .as_patchpoint()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let mut args = Vec::with_capacity(b3_val.num_children());
                        let mut arg_tys = Vec::with_capacity(b3_val.num_children());
                        for index in 0..b3_val.num_children() {
                            let child_id = b3_val.child(index);
                            let child_ty = proc.value(child_id).ty();
                            if child_ty.is_tuple() {
                                return Err(ValueError::UnsupportedOpcode {
                                    opcode,
                                    detail: "tuple Patchpoint arguments are not yet supported",
                                });
                            }
                            let st = AirScalarType::from_b3(opcode, child_ty)?;
                            let tmp = b3_to_tmp.get(&child_id).copied().ok_or(
                                ValueError::OutOfRange {
                                    id: HandleId::Value(child_id),
                                },
                            )?;
                            args.push(tmp);
                            arg_tys.push(st);
                        }
                        let result = patchpoint_result_group.get(&lo.b3_id).copied();
                        let mut mentions = Vec::with_capacity(args.len() + 1);
                        for &arg in &args {
                            push_unique_use(&mut mentions, arg);
                        }
                        if let Some(group) = result {
                            let results = &tuple_values[group as usize];
                            for (&dst, &ty) in results.tmps.iter().zip(&results.tys) {
                                mentions.push(Mention::new(dst, ty.def_role()));
                            }
                        }
                        let patchpoint = patchpoints.len() as u32;
                        patchpoints.push(AirPatchpointValue {
                            b3_value: lo.b3_id,
                            tag: meta.tag,
                            args,
                            arg_tys,
                            result,
                            result_is_tuple: lo.ty.is_tuple(),
                            must_execute: b3_val.must_execute(),
                            num_gp_scratch_registers: meta.num_gp_scratch_registers,
                            num_fp_scratch_registers: meta.num_fp_scratch_registers,
                            stackmap: u32::MAX,
                        });
                        (
                            AirInst::mentions(mentions),
                            AirOp::Patchpoint { patchpoint },
                        )
                    }
                    Opcode::Phi => {
                        if lo.ty.is_tuple() {
                            let tuple = b3_to_tuple_tmps[&lo.b3_id];
                            let shadow = phi_to_shadow_tuple[&lo.b3_id];
                            let dst_group = &tuple_values[tuple as usize];
                            let shadow_group = &tuple_values[shadow as usize];
                            let mut mentions = Vec::with_capacity(dst_group.tmps.len() * 2);
                            for (index, (&src, &ty)) in
                                shadow_group.tmps.iter().zip(&shadow_group.tys).enumerate()
                            {
                                push_unique_use(&mut mentions, src);
                                mentions.push(Mention::new(dst_group.tmps[index], ty.def_role()));
                            }
                            (
                                AirInst::mentions(mentions),
                                AirOp::TuplePhiRead { shadow, tuple },
                            )
                        } else {
                            let dst = b3_to_tmp[&lo.b3_id];
                            let shadow = phi_to_shadow_tmp[&lo.b3_id];
                            let ty = AirScalarType::from_b3(opcode, lo.ty)?;
                            (
                                coalescable_copy(ty, shadow, dst),
                                AirOp::PhiRead { ty, shadow, dst },
                            )
                        }
                    }
                    Opcode::Upsilon => {
                        let phi_id = b3_val.as_upsilon_phi().ok_or(ValueError::Validation {
                            block: Some(lb.b3_id),
                            value: Some(lo.b3_id),
                            detail: "Upsilon missing target Phi during Air selection",
                        })?;
                        let child_id = b3_val.child(0);
                        if proc.value(child_id).ty().is_tuple() {
                            let tuple = b3_to_tuple_tmps.get(&child_id).copied().ok_or(
                                ValueError::OutOfRange {
                                    id: HandleId::Value(child_id),
                                },
                            )?;
                            let shadow = phi_to_shadow_tuple.get(&phi_id).copied().ok_or(
                                ValueError::OutOfRange {
                                    id: HandleId::Value(phi_id),
                                },
                            )?;
                            let src_group = &tuple_values[tuple as usize];
                            let shadow_group = &tuple_values[shadow as usize];
                            let mut mentions = Vec::with_capacity(src_group.tmps.len() * 2);
                            for (index, (&src, &ty)) in
                                src_group.tmps.iter().zip(&src_group.tys).enumerate()
                            {
                                push_unique_use(&mut mentions, src);
                                mentions
                                    .push(Mention::new(shadow_group.tmps[index], ty.def_role()));
                            }
                            (
                                AirInst::mentions(mentions),
                                AirOp::TupleUpsilon { tuple, shadow },
                            )
                        } else {
                            let (src, ty) = child_tmp(0)?;
                            let shadow = phi_to_shadow_tmp.get(&phi_id).copied().ok_or(
                                ValueError::OutOfRange {
                                    id: HandleId::Value(phi_id),
                                },
                            )?;
                            (
                                coalescable_copy(ty, src, shadow),
                                AirOp::UpsilonMove { ty, src, shadow },
                            )
                        }
                    }
                    Opcode::Add
                    | Opcode::Sub
                    | Opcode::Mul
                    | Opcode::Div
                    | Opcode::Mod
                    | Opcode::UDiv
                    | Opcode::UMod
                    | Opcode::MulHigh
                    | Opcode::UMulHigh
                    | Opcode::FMin
                    | Opcode::FMax
                    | Opcode::BitAnd
                    | Opcode::BitOr
                    | Opcode::BitXor
                    | Opcode::Shl
                    | Opcode::SShr
                    | Opcode::ZShr
                    | Opcode::RotL
                    | Opcode::RotR => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let ty = AirScalarType::from_b3(opcode, lo.ty)?;
                        let (lhs, _) = child_tmp(0)?;
                        let (rhs, _) = child_tmp(1)?;
                        let mut mentions = Vec::with_capacity(3);
                        push_unique_use(&mut mentions, lhs);
                        push_unique_use(&mut mentions, rhs);
                        mentions.push(Mention::new(dst, ty.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Binary {
                                op: opcode,
                                chill: lo.kind.is_chill(),
                                ty,
                                lhs,
                                rhs,
                                dst,
                            },
                        )
                    }
                    Opcode::Neg
                    | Opcode::Abs
                    | Opcode::Sqrt
                    | Opcode::Ceil
                    | Opcode::Floor
                    | Opcode::FTrunc
                    | Opcode::PurifyNaN
                    | Opcode::FloatToDouble
                    | Opcode::DoubleToFloat
                    | Opcode::IToD
                    | Opcode::IToF
                    | Opcode::BitwiseCast
                    | Opcode::Clz
                    | Opcode::Ctz
                    | Opcode::Popcount
                    | Opcode::SExt8
                    | Opcode::SExt16
                    | Opcode::SExt8To64
                    | Opcode::SExt16To64
                    | Opcode::SExt32
                    | Opcode::ZExt32
                    | Opcode::Trunc => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let dst_ty = AirScalarType::from_b3(opcode, lo.ty)?;
                        let (src, src_ty) = child_tmp(0)?;
                        (
                            AirInst::mentions([
                                Mention::new(src, Role::Use),
                                Mention::new(dst, dst_ty.def_role()),
                            ]),
                            AirOp::Unary {
                                op: opcode,
                                src_ty,
                                dst_ty,
                                src,
                                dst,
                            },
                        )
                    }
                    Opcode::Equal
                    | Opcode::NotEqual
                    | Opcode::LessThan
                    | Opcode::GreaterThan
                    | Opcode::LessEqual
                    | Opcode::GreaterEqual
                    | Opcode::Above
                    | Opcode::Below
                    | Opcode::AboveEqual
                    | Opcode::BelowEqual
                    | Opcode::EqualOrUnordered => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let (lhs, operand_ty) = child_tmp(0)?;
                        let (rhs, _) = child_tmp(1)?;
                        let mut mentions = Vec::with_capacity(3);
                        push_unique_use(&mut mentions, lhs);
                        push_unique_use(&mut mentions, rhs);
                        mentions.push(Mention::new(dst, Role::ZDef));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Compare {
                                op: opcode,
                                operand_ty,
                                lhs,
                                rhs,
                                dst,
                            },
                        )
                    }
                    Opcode::Check => {
                        let (predicate, predicate_ty) = child_tmp(0)?;
                        let width = match predicate_ty {
                            AirScalarType::Int32 => AirIntWidth::W32,
                            AirScalarType::Int64 => AirIntWidth::W64,
                            _ => {
                                return Err(ValueError::BadType {
                                    opcode,
                                    detail: "Check predicate must be Int32 or Int64",
                                });
                            }
                        };
                        (
                            AirInst::mentions([Mention::new(predicate, Role::Use)]),
                            AirOp::Check {
                                predicate,
                                width,
                                stackmap: u32::MAX,
                            },
                        )
                    }
                    Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let ty = AirScalarType::from_b3(opcode, lo.ty)?;
                        let (lhs, _) = child_tmp(0)?;
                        let (rhs, _) = child_tmp(1)?;
                        let mut mentions = Vec::with_capacity(3);
                        push_unique_use(&mut mentions, lhs);
                        push_unique_use(&mut mentions, rhs);
                        mentions.push(Mention::new(dst, ty.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::CheckedBinary {
                                op: opcode,
                                ty,
                                lhs,
                                rhs,
                                dst,
                                stackmap: u32::MAX,
                            },
                        )
                    }
                    Opcode::Select => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let ty = AirScalarType::from_b3(opcode, lo.ty)?;
                        let (cond, _) = child_tmp(0)?;
                        let (if_true, _) = child_tmp(1)?;
                        let (if_false, _) = child_tmp(2)?;
                        let mut mentions = Vec::with_capacity(4);
                        push_unique_use(&mut mentions, cond);
                        push_unique_use(&mut mentions, if_true);
                        push_unique_use(&mut mentions, if_false);
                        mentions.push(Mention::new(dst, ty.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Select {
                                ty,
                                cond,
                                if_true,
                                if_false,
                                dst,
                            },
                        )
                    }
                    Opcode::Load => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let meta = b3_val
                            .as_memory()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let dst_ty = AirScalarType::from_b3(opcode, meta.access_type)?;
                        let (base, _) = child_tmp(0)?;
                        let addr = AirAddress {
                            base,
                            offset: meta.offset,
                        };
                        (
                            AirInst::mentions([
                                Mention::new(base, Role::Use),
                                Mention::new(dst, dst_ty.def_role()),
                            ]),
                            AirOp::Load { addr, meta, dst },
                        )
                    }
                    Opcode::Store => {
                        let meta = b3_val
                            .as_memory()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let (value, _) = child_tmp(0)?;
                        let (base, _) = child_tmp(1)?;
                        let addr = AirAddress {
                            base,
                            offset: meta.offset,
                        };
                        let mut mentions = Vec::with_capacity(2);
                        push_unique_use(&mut mentions, value);
                        push_unique_use(&mut mentions, base);
                        (
                            AirInst::mentions(mentions),
                            AirOp::Store { value, addr, meta },
                        )
                    }
                    Opcode::Fence => {
                        let (read, write) =
                            b3_val.as_fence().ok_or(ValueError::BadPayload { opcode })?;
                        (AirInst::pad(), AirOp::Fence { read, write })
                    }
                    Opcode::Jump => {
                        let target = map_lower_block(lb.successors[0]);
                        (AirInst::pad(), AirOp::Jump { target })
                    }
                    Opcode::Branch => {
                        let (cond, cond_st) = child_tmp(0)?;
                        let cond_width = match cond_st {
                            AirScalarType::Int32 => AirIntWidth::W32,
                            AirScalarType::Int64 => AirIntWidth::W64,
                            _ => {
                                return Err(ValueError::BadType {
                                    opcode,
                                    detail: "Branch condition must be Int32 or Int64",
                                });
                            }
                        };
                        let taken = map_lower_block(lb.successors[0]);
                        let not_taken = map_lower_block(lb.successors[1]);
                        (
                            AirInst::mentions([Mention::new(cond, Role::Use)]),
                            AirOp::Branch {
                                cond,
                                cond_width,
                                taken,
                                not_taken,
                            },
                        )
                    }
                    Opcode::Return => {
                        if b3_val.num_children() == 1 {
                            let (ret_tmp, ret_ty) = child_tmp(0)?;
                            (
                                AirInst::mentions([Mention::new(ret_tmp, Role::Use)]),
                                AirOp::Return {
                                    value: Some((ret_tmp, ret_ty)),
                                },
                            )
                        } else {
                            (AirInst::pad(), AirOp::Return { value: None })
                        }
                    }
                    Opcode::Oops => (AirInst::pad(), AirOp::Oops),
                    _ => unreachable!("unsupported opcodes already rejected above"),
                };

            insts.push(air_inst);
            ops.push(air_op);
            b3_values.push(lo.b3_id);
        }

        // Air liveness rejects duplicate successor indices on a single block.
        let mut air_succs: Vec<u32> = Vec::with_capacity(lb.successors.len());
        for &s in &lb.successors {
            let idx = map_lower_block(s);
            if !air_succs.contains(&idx) {
                air_succs.push(idx);
            }
        }

        air_blocks.push(AirBlock::new(insts, air_succs));
        selected_blocks.push(SelectedAirBlock {
            air_index: lb.lower_id.0,
            b3_block: lb.b3_id,
            ops,
            b3_values,
        });
    }

    let code = AirCode::new(air_blocks);
    let liveness =
        air::analyze(&code, AirOptions::default()).map_err(|_| ValueError::Validation {
            block: None,
            value: None,
            detail: "selected Air code failed air::analyze verification",
        })?;

    let mut tmp_to_b3: HashMap<Tmp, ValueId> = HashMap::with_capacity(b3_to_tmp.len());
    for (&value, &tmp) in &b3_to_tmp {
        tmp_to_b3.entry(tmp).or_insert(value);
    }
    for (&phi, &shadow) in &phi_to_shadow_tmp {
        tmp_to_b3.entry(shadow).or_insert(phi);
    }
    for tuple in &tuple_values {
        for &tmp in &tuple.tmps {
            tmp_to_b3.entry(tmp).or_insert(tuple.b3_value);
        }
    }

    let mut stackmaps: Vec<AirStackmap> = Vec::new();
    for block in &mut selected_blocks {
        let pending: Vec<usize> = block
            .ops
            .iter()
            .enumerate()
            .filter_map(|(index, op)| {
                matches!(
                    op,
                    AirOp::Check { .. }
                        | AirOp::CheckedBinary { .. }
                        | AirOp::Patchpoint { .. }
                        | AirOp::CCall { .. }
                )
                .then_some(index)
            })
            .collect();
        for inst_index in pending {
            let stackmap = checked_exit_stackmap(
                &liveness,
                block,
                inst_index,
                &tmp_to_b3,
                &gp_tmp_widths,
                &fp_tmp_widths,
            );
            let index = stackmaps.len() as u32;
            stackmaps.push(stackmap);
            match &mut block.ops[inst_index] {
                AirOp::Check { stackmap: slot, .. }
                | AirOp::CheckedBinary { stackmap: slot, .. } => *slot = index,
                AirOp::Patchpoint { patchpoint } => {
                    patchpoints[*patchpoint as usize].stackmap = index;
                }
                AirOp::CCall { call } => {
                    let patchpoint = abi_calls[*call as usize].patchpoint;
                    patchpoints[patchpoint as usize].stackmap = index;
                }
                _ => unreachable!("only checked exits reserve a stackmap"),
            }
        }
    }

    Ok(AirSelection {
        proc_id: proc.id(),
        cfg_epoch: proc.cfg_epoch(),
        code,
        liveness,
        blocks: selected_blocks,
        b3_to_air_block,
        b3_to_tmp,
        b3_to_tuple_tmps,
        phi_to_shadow_tmp,
        phi_to_shadow_tuple,
        tuple_values,
        patchpoints,
        abi_calls,
        stackmaps,
        precolored_gprs,
        precolored_fprs,
        gp_tmp_widths,
        fp_tmp_widths,
    })
}

fn check_memory_range(base: i64, offset: i32, size: usize, mem_len: usize) -> Result<usize, i64> {
    match base.checked_add(i64::from(offset)) {
        Some(a) if a >= 0 => {
            let start = a as usize;
            if start.checked_add(size).is_some_and(|end| end <= mem_len) {
                Ok(start)
            } else {
                Err(a)
            }
        }
        _ => Err(base.wrapping_add(i64::from(offset))),
    }
}

fn eval_selected_patchpoint(
    sel: &AirSelection,
    patchpoint: u32,
    regs: &mut HashMap<Tmp, u64>,
    events: &mut Vec<PatchpointEvent>,
) -> Result<(), ValueError> {
    let info = &sel.patchpoints[patchpoint as usize];
    let mut args = Vec::with_capacity(info.args.len());
    let mut acc = u64::from(info.tag).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for (&arg, &ty) in info.args.iter().zip(&info.arg_tys) {
        let bits = regs.get(&arg).copied().ok_or(ValueError::Validation {
            block: None,
            value: Some(info.b3_value),
            detail: "Air evaluator read uninitialized Tmp in patchpoint",
        })?;
        let value = match ty {
            AirScalarType::Int32 => EvalValue::I32(bits as i32),
            AirScalarType::Int64 => EvalValue::I64(bits as i64),
            AirScalarType::Float => EvalValue::F32(f32::from_bits(bits as u32)),
            AirScalarType::Double => EvalValue::F64(f64::from_bits(bits)),
        };
        acc = acc.wrapping_mul(31).wrapping_add(bits);
        args.push(value);
    }
    if info.must_execute {
        events.push(PatchpointEvent {
            tag: info.tag,
            args,
        });
    }
    if let Some(group) = info.result {
        let results = &sel.tuple_values[group as usize];
        if info.result_is_tuple {
            for (index, &ty) in results.tys.iter().enumerate() {
                let element = acc
                    .wrapping_add(index as u64)
                    .wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let bits = match ty {
                    AirScalarType::Int32 => u64::from((element as i32) as u32),
                    AirScalarType::Int64 => element,
                    AirScalarType::Float => u64::from(((element as i32) as f32).to_bits()),
                    AirScalarType::Double => ((element as i64) as f64).to_bits(),
                };
                regs.insert(results.tmps[index], bits);
            }
        } else {
            let ty = results.tys[0];
            let bits = match ty {
                AirScalarType::Int32 => u64::from((acc as i32) as u32),
                AirScalarType::Int64 => acc,
                AirScalarType::Float => u64::from(((acc as i32) as f32).to_bits()),
                AirScalarType::Double => ((acc as i64) as f64).to_bits(),
            };
            regs.insert(results.tmps[0], bits);
        }
    }
    Ok(())
}

/// Bounded pure reference evaluator over [`AirSelection`] with empty memory.
pub fn eval_air_selection(
    sel: &AirSelection,
    args: &[i64],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    eval_air_selection_with_memory(sel, args, &[], step_budget)
}

/// Bounded pure reference evaluator over [`AirSelection`] with a linear byte
/// memory buffer for differential cross-checking against
/// [`super::eval::eval_procedure_with_memory`].
pub fn eval_air_selection_with_memory(
    sel: &AirSelection,
    args: &[i64],
    initial_memory: &[u8],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    if initial_memory.len() > MAX_EVAL_MEMORY_BYTES {
        return Err(ValueError::BudgetExceeded {
            pass: "eval_memory",
            limit: MAX_EVAL_MEMORY_BYTES,
        });
    }
    let mut memory = initial_memory.to_vec();
    let mut patchpoint_events: Vec<PatchpointEvent> = Vec::new();
    if sel.blocks.is_empty() {
        return Ok(EvalOutcome {
            termination: EvalTermination::Returned(None),
            patchpoints: patchpoint_events,
            fences: Vec::new(),
            final_memory: memory,
            steps: 0,
        });
    }

    let mut regs: HashMap<Tmp, u64> = HashMap::new();
    for (i, &arg_val) in args.iter().enumerate() {
        if i < usize::from(GPR_COUNT) {
            regs.insert(Tmp::gp(i as u32), arg_val as u64);
        }
    }
    for &pre_tmp in sel.precolored_gprs.keys() {
        regs.entry(pre_tmp).or_insert(0);
    }

    let mut fences: Vec<(HeapRange, HeapRange)> = Vec::new();
    let mut cur_block: u32 = 0;
    let mut steps = 0usize;

    loop {
        let block = &sel.blocks[cur_block as usize];
        for (&op, &b3_val) in block.ops.iter().zip(&block.b3_values) {
            if steps >= step_budget {
                return Ok(EvalOutcome {
                    termination: EvalTermination::StepBudgetExceeded { steps },
                    patchpoints: patchpoint_events,
                    fences,
                    final_memory: memory,
                    steps,
                });
            }
            steps += 1;

            let read = |t: Tmp, regs: &HashMap<Tmp, u64>| -> Result<u64, ValueError> {
                regs.get(&t).copied().ok_or(ValueError::Validation {
                    block: Some(block.b3_block),
                    value: Some(b3_val),
                    detail: "Air evaluator read uninitialized Tmp",
                })
            };

            match op {
                AirOp::Nop => {}
                AirOp::MoveImm32 { dst, value } => {
                    regs.insert(dst, u64::from(value as u32));
                }
                AirOp::MoveImm64 { dst, value } => {
                    regs.insert(dst, value as u64);
                }
                AirOp::MoveImmF32 { dst, bits } => {
                    regs.insert(dst, u64::from(bits));
                }
                AirOp::MoveImmF64 { dst, bits } => {
                    regs.insert(dst, bits);
                }
                AirOp::CopyReg { src, dst } => {
                    let v = read(src, &regs)?;
                    regs.insert(dst, v);
                }
                AirOp::LoadFramePointer { dst } => {
                    regs.insert(dst, SYMBOLIC_FRAME_POINTER as u64);
                }
                AirOp::Move { ty, src, dst }
                | AirOp::PhiRead {
                    ty,
                    shadow: src,
                    dst,
                }
                | AirOp::UpsilonMove {
                    ty,
                    src,
                    shadow: dst,
                } => {
                    let v = read(src, &regs)?;
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(v as u32),
                        AirScalarType::Int64 | AirScalarType::Double => v,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::Depend { phantom, dst, .. } => {
                    let _ = read(phantom, &regs)?;
                    regs.insert(dst, 0);
                }
                AirOp::Unary {
                    op,
                    src_ty,
                    dst_ty,
                    src,
                    dst,
                } => {
                    let a = read(src, &regs)?;
                    let res: u64 = match (op, src_ty, dst_ty) {
                        (Opcode::Neg, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from((a as i32).wrapping_neg() as u32)
                        }
                        (Opcode::Neg, AirScalarType::Int64, AirScalarType::Int64) => {
                            (a as i64).wrapping_neg() as u64
                        }
                        (Opcode::Neg, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from((-f32::from_bits(a as u32)).to_bits())
                        }
                        (Opcode::Neg, AirScalarType::Double, AirScalarType::Double) => {
                            (-f64::from_bits(a)).to_bits()
                        }
                        (Opcode::Abs, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(f32::from_bits(a as u32).abs().to_bits())
                        }
                        (Opcode::Abs, AirScalarType::Double, AirScalarType::Double) => {
                            f64::from_bits(a).abs().to_bits()
                        }
                        (Opcode::Sqrt, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(f32::from_bits(a as u32).sqrt().to_bits())
                        }
                        (Opcode::Sqrt, AirScalarType::Double, AirScalarType::Double) => {
                            f64::from_bits(a).sqrt().to_bits()
                        }
                        (Opcode::Ceil, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(f32::from_bits(a as u32).ceil().to_bits())
                        }
                        (Opcode::Ceil, AirScalarType::Double, AirScalarType::Double) => {
                            f64::from_bits(a).ceil().to_bits()
                        }
                        (Opcode::Floor, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(f32::from_bits(a as u32).floor().to_bits())
                        }
                        (Opcode::Floor, AirScalarType::Double, AirScalarType::Double) => {
                            f64::from_bits(a).floor().to_bits()
                        }
                        (Opcode::FTrunc, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(f32::from_bits(a as u32).trunc().to_bits())
                        }
                        (Opcode::FTrunc, AirScalarType::Double, AirScalarType::Double) => {
                            f64::from_bits(a).trunc().to_bits()
                        }
                        (Opcode::PurifyNaN, AirScalarType::Float, AirScalarType::Float) => {
                            u64::from(purify_nan_f32(f32::from_bits(a as u32)).to_bits())
                        }
                        (Opcode::PurifyNaN, AirScalarType::Double, AirScalarType::Double) => {
                            purify_nan(f64::from_bits(a)).to_bits()
                        }
                        (Opcode::FloatToDouble, AirScalarType::Float, AirScalarType::Double) => {
                            f64::from(f32::from_bits(a as u32)).to_bits()
                        }
                        (Opcode::DoubleToFloat, AirScalarType::Double, AirScalarType::Float) => {
                            u64::from((f64::from_bits(a) as f32).to_bits())
                        }
                        (Opcode::IToD, AirScalarType::Int32, AirScalarType::Double) => {
                            f64::from(a as i32).to_bits()
                        }
                        (Opcode::IToD, AirScalarType::Int64, AirScalarType::Double) => {
                            (a as i64 as f64).to_bits()
                        }
                        (Opcode::IToF, AirScalarType::Int32, AirScalarType::Float) => {
                            u64::from((a as i32 as f32).to_bits())
                        }
                        (Opcode::IToF, AirScalarType::Int64, AirScalarType::Float) => {
                            u64::from((a as i64 as f32).to_bits())
                        }
                        (Opcode::BitwiseCast, AirScalarType::Int32, AirScalarType::Float)
                        | (Opcode::BitwiseCast, AirScalarType::Float, AirScalarType::Int32) => {
                            u64::from(a as u32)
                        }
                        (Opcode::BitwiseCast, AirScalarType::Int64, AirScalarType::Double)
                        | (Opcode::BitwiseCast, AirScalarType::Double, AirScalarType::Int64) => a,
                        (Opcode::Clz, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from(count_leading_zeros_i32(a as i32) as u32)
                        }
                        (Opcode::Clz, AirScalarType::Int64, AirScalarType::Int64) => {
                            count_leading_zeros_i64(a as i64) as u64
                        }
                        (Opcode::Ctz, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from(count_trailing_zeros_i32(a as i32) as u32)
                        }
                        (Opcode::Ctz, AirScalarType::Int64, AirScalarType::Int64) => {
                            count_trailing_zeros_i64(a as i64) as u64
                        }
                        (Opcode::Popcount, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from(popcount_i32(a as i32) as u32)
                        }
                        (Opcode::Popcount, AirScalarType::Int64, AirScalarType::Int64) => {
                            popcount_i64(a as i64) as u64
                        }
                        (Opcode::SExt8, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from((a as i8 as i32) as u32)
                        }
                        (Opcode::SExt16, AirScalarType::Int32, AirScalarType::Int32) => {
                            u64::from((a as i16 as i32) as u32)
                        }
                        (Opcode::SExt8To64, AirScalarType::Int32, AirScalarType::Int64) => {
                            (a as i8 as i64) as u64
                        }
                        (Opcode::SExt16To64, AirScalarType::Int32, AirScalarType::Int64) => {
                            (a as i16 as i64) as u64
                        }
                        (Opcode::SExt32, AirScalarType::Int32, AirScalarType::Int64) => {
                            i64::from(a as i32) as u64
                        }
                        (Opcode::ZExt32, AirScalarType::Int32, AirScalarType::Int64) => {
                            u64::from(a as u32)
                        }
                        (Opcode::Trunc, AirScalarType::Int64, AirScalarType::Int32) => {
                            u64::from(a as u32)
                        }
                        _ => {
                            return Err(ValueError::UnsupportedOpcode {
                                opcode: op,
                                detail: "unsupported unary op in Air evaluator",
                            });
                        }
                    };
                    regs.insert(dst, res);
                }
                AirOp::Binary {
                    op,
                    chill,
                    ty,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read(rhs, &regs)?;
                    let res: u64 = match ty {
                        AirScalarType::Int32 => {
                            let a = lv as i32;
                            let b = rv as i32;
                            let r: i32 = match op {
                                Opcode::Add => a.wrapping_add(b),
                                Opcode::Sub => a.wrapping_sub(b),
                                Opcode::Mul => a.wrapping_mul(b),
                                Opcode::MulHigh => ((i64::from(a) * i64::from(b)) >> 32) as i32,
                                Opcode::UMulHigh => {
                                    ((u64::from(a as u32) * u64::from(b as u32)) >> 32) as i32
                                }
                                Opcode::Div => {
                                    if chill {
                                        chill_div(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else if a == i32::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else {
                                        a / b
                                    }
                                }
                                Opcode::Mod => {
                                    if chill {
                                        chill_mod(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else if a == i32::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else {
                                        a % b
                                    }
                                }
                                Opcode::UDiv => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    }
                                    ((a as u32) / (b as u32)) as i32
                                }
                                Opcode::UMod => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    }
                                    ((a as u32) % (b as u32)) as i32
                                }
                                Opcode::BitAnd => a & b,
                                Opcode::BitOr => a | b,
                                Opcode::BitXor => a ^ b,
                                Opcode::Shl => a.wrapping_shl((b as u32) & 31),
                                Opcode::SShr => a.wrapping_shr((b as u32) & 31),
                                Opcode::ZShr => (a as u32).wrapping_shr((b as u32) & 31) as i32,
                                Opcode::RotL => rotate_left(a, b),
                                Opcode::RotR => rotate_right(a, b),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported Int32 binary op in Air evaluator",
                                    });
                                }
                            };
                            u64::from(r as u32)
                        }
                        AirScalarType::Int64 => {
                            let a = lv as i64;
                            let b = rv as i64;
                            let r: i64 = match op {
                                Opcode::Add => a.wrapping_add(b),
                                Opcode::Sub => a.wrapping_sub(b),
                                Opcode::Mul => a.wrapping_mul(b),
                                Opcode::MulHigh => ((i128::from(a) * i128::from(b)) >> 64) as i64,
                                Opcode::UMulHigh => {
                                    ((u128::from(a as u64) * u128::from(b as u64)) >> 64) as i64
                                }
                                Opcode::Div => {
                                    if chill {
                                        chill_div(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else if a == i64::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else {
                                        a / b
                                    }
                                }
                                Opcode::Mod => {
                                    if chill {
                                        chill_mod(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else if a == i64::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    } else {
                                        a % b
                                    }
                                }
                                Opcode::UDiv => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    }
                                    ((a as u64) / (b as u64)) as i64
                                }
                                Opcode::UMod => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: patchpoint_events,
                                            fences,
                                            final_memory: memory,
                                            steps,
                                        });
                                    }
                                    ((a as u64) % (b as u64)) as i64
                                }
                                Opcode::BitAnd => a & b,
                                Opcode::BitOr => a | b,
                                Opcode::BitXor => a ^ b,
                                Opcode::Shl => a.wrapping_shl((rv as u32) & 63),
                                Opcode::SShr => a.wrapping_shr((rv as u32) & 63),
                                Opcode::ZShr => (a as u64).wrapping_shr((rv as u32) & 63) as i64,
                                Opcode::RotL => rotate_left(a, rv as i32),
                                Opcode::RotR => rotate_right(a, rv as i32),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported Int64 binary op in Air evaluator",
                                    });
                                }
                            };
                            r as u64
                        }
                        AirScalarType::Float => {
                            let a = f32::from_bits(lv as u32);
                            let b = f32::from_bits(rv as u32);
                            let r: f32 = match op {
                                Opcode::Add => a + b,
                                Opcode::Sub => a - b,
                                Opcode::Mul => a * b,
                                Opcode::Div => a / b,
                                Opcode::Mod => a % b,
                                Opcode::FMin => f_min(a, b),
                                Opcode::FMax => f_max(a, b),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported Float binary op in Air evaluator",
                                    });
                                }
                            };
                            u64::from(r.to_bits())
                        }
                        AirScalarType::Double => {
                            let a = f64::from_bits(lv);
                            let b = f64::from_bits(rv);
                            let r: f64 = match op {
                                Opcode::Add => a + b,
                                Opcode::Sub => a - b,
                                Opcode::Mul => a * b,
                                Opcode::Div => a / b,
                                Opcode::Mod => a % b,
                                Opcode::FMin => f_min(a, b),
                                Opcode::FMax => f_max(a, b),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported Double binary op in Air evaluator",
                                    });
                                }
                            };
                            r.to_bits()
                        }
                    };
                    regs.insert(dst, res);
                }
                AirOp::Compare {
                    op,
                    operand_ty,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read(rhs, &regs)?;
                    let flag = match operand_ty {
                        AirScalarType::Int32 => {
                            let (a, b) = (lv as i32, rv as i32);
                            let (ua, ub) = (lv as u32, rv as u32);
                            match op {
                                Opcode::Equal => a == b,
                                Opcode::NotEqual => a != b,
                                Opcode::LessThan => a < b,
                                Opcode::GreaterThan => a > b,
                                Opcode::LessEqual => a <= b,
                                Opcode::GreaterEqual => a >= b,
                                Opcode::Above => ua > ub,
                                Opcode::Below => ua < ub,
                                Opcode::AboveEqual => ua >= ub,
                                Opcode::BelowEqual => ua <= ub,
                                _ => false,
                            }
                        }
                        AirScalarType::Int64 => {
                            let (a, b) = (lv as i64, rv as i64);
                            let (ua, ub) = (lv, rv);
                            match op {
                                Opcode::Equal => a == b,
                                Opcode::NotEqual => a != b,
                                Opcode::LessThan => a < b,
                                Opcode::GreaterThan => a > b,
                                Opcode::LessEqual => a <= b,
                                Opcode::GreaterEqual => a >= b,
                                Opcode::Above => ua > ub,
                                Opcode::Below => ua < ub,
                                Opcode::AboveEqual => ua >= ub,
                                Opcode::BelowEqual => ua <= ub,
                                _ => false,
                            }
                        }
                        AirScalarType::Float => {
                            let a = f32::from_bits(lv as u32);
                            let b = f32::from_bits(rv as u32);
                            match op {
                                Opcode::EqualOrUnordered => a == b || a.is_nan() || b.is_nan(),
                                _ => false,
                            }
                        }
                        AirScalarType::Double => {
                            let a = f64::from_bits(lv);
                            let b = f64::from_bits(rv);
                            match op {
                                Opcode::EqualOrUnordered => a == b || a.is_nan() || b.is_nan(),
                                _ => false,
                            }
                        }
                    };
                    regs.insert(dst, u64::from(u32::from(flag)));
                }
                AirOp::Check {
                    predicate, width, ..
                } => {
                    let value = read(predicate, &regs)?;
                    let exits = match width {
                        AirIntWidth::W32 => (value as u32) != 0,
                        AirIntWidth::W64 => value != 0,
                    };
                    if exits {
                        return Ok(EvalOutcome {
                            termination: EvalTermination::SideExit {
                                value: b3_val,
                                kind: TrapKind::CheckFailed,
                            },
                            patchpoints: patchpoint_events,
                            fences,
                            final_memory: memory,
                            steps,
                        });
                    }
                }
                AirOp::CheckedBinary {
                    op,
                    ty,
                    lhs,
                    rhs,
                    dst,
                    ..
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read(rhs, &regs)?;
                    let (result, kind) = match ty {
                        AirScalarType::Int32 => {
                            let (a, b) = (lv as i32, rv as i32);
                            match op {
                                Opcode::CheckAdd => (
                                    a.checked_add(b).map(|v| u64::from(v as u32)),
                                    TrapKind::CheckAddOverflow,
                                ),
                                Opcode::CheckSub => (
                                    a.checked_sub(b).map(|v| u64::from(v as u32)),
                                    TrapKind::CheckSubOverflow,
                                ),
                                Opcode::CheckMul => (
                                    a.checked_mul(b).map(|v| u64::from(v as u32)),
                                    TrapKind::CheckMulOverflow,
                                ),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported checked Int32 op in Air evaluator",
                                    });
                                }
                            }
                        }
                        AirScalarType::Int64 => {
                            let (a, b) = (lv as i64, rv as i64);
                            match op {
                                Opcode::CheckAdd => (
                                    a.checked_add(b).map(|v| v as u64),
                                    TrapKind::CheckAddOverflow,
                                ),
                                Opcode::CheckSub => (
                                    a.checked_sub(b).map(|v| v as u64),
                                    TrapKind::CheckSubOverflow,
                                ),
                                Opcode::CheckMul => (
                                    a.checked_mul(b).map(|v| v as u64),
                                    TrapKind::CheckMulOverflow,
                                ),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported checked Int64 op in Air evaluator",
                                    });
                                }
                            }
                        }
                        AirScalarType::Float | AirScalarType::Double => {
                            return Err(ValueError::BadType {
                                opcode: op,
                                detail: "checked arithmetic requires an integer type",
                            });
                        }
                    };
                    match result {
                        Some(value) => {
                            regs.insert(dst, value);
                        }
                        None => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::SideExit {
                                    value: b3_val,
                                    kind,
                                },
                                patchpoints: patchpoint_events,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    }
                }
                AirOp::BottomTuple { tuple } => {
                    for &dst in &sel.tuple_values[tuple as usize].tmps {
                        regs.insert(dst, 0);
                    }
                }
                AirOp::Extract { ty, src, dst } => {
                    let value = read(src, &regs)?;
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(value as u32),
                        AirScalarType::Int64 | AirScalarType::Double => value,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::TuplePhiRead { shadow, tuple } => {
                    let source = &sel.tuple_values[shadow as usize];
                    let destination = &sel.tuple_values[tuple as usize];
                    for (index, &ty) in source.tys.iter().enumerate() {
                        let value = read(source.tmps[index], &regs)?;
                        let masked = match ty {
                            AirScalarType::Int32 | AirScalarType::Float => u64::from(value as u32),
                            AirScalarType::Int64 | AirScalarType::Double => value,
                        };
                        regs.insert(destination.tmps[index], masked);
                    }
                }
                AirOp::TupleUpsilon { tuple, shadow } => {
                    let source = &sel.tuple_values[tuple as usize];
                    let destination = &sel.tuple_values[shadow as usize];
                    for (index, &ty) in source.tys.iter().enumerate() {
                        let value = read(source.tmps[index], &regs)?;
                        let masked = match ty {
                            AirScalarType::Int32 | AirScalarType::Float => u64::from(value as u32),
                            AirScalarType::Int64 | AirScalarType::Double => value,
                        };
                        regs.insert(destination.tmps[index], masked);
                    }
                }
                AirOp::Patchpoint { patchpoint } => {
                    eval_selected_patchpoint(sel, patchpoint, &mut regs, &mut patchpoint_events)?;
                }
                AirOp::AbiMove { .. } => {}
                AirOp::CCall { call } => {
                    let patchpoint = sel.abi_calls[call as usize].patchpoint;
                    eval_selected_patchpoint(sel, patchpoint, &mut regs, &mut patchpoint_events)?;
                }
                AirOp::Select {
                    ty,
                    cond,
                    if_true,
                    if_false,
                    dst,
                } => {
                    let c = (read(cond, &regs)? as u32) != 0;
                    let chosen = if c {
                        read(if_true, &regs)?
                    } else {
                        read(if_false, &regs)?
                    };
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(chosen as u32),
                        AirScalarType::Int64 | AirScalarType::Double => chosen,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::Load { addr, meta, dst } => {
                    let base = read(addr.base, &regs)? as i64;
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, addr.offset, size, memory.len()) {
                        Ok(s) => s,
                        Err(address) => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::Trapped {
                                    value: b3_val,
                                    kind: TrapKind::MemoryOutOfBounds { address, size },
                                },
                                patchpoints: patchpoint_events,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    };
                    if meta.has_fence() {
                        fences.push((meta.range, meta.fence_range));
                    }
                    let slice = &memory[start..start + size];
                    let raw = match meta.access_type {
                        Type::Int32 | Type::Float => {
                            u64::from(u32::from_le_bytes(slice.try_into().expect("4 bytes")))
                        }
                        Type::Int64 | Type::Double => {
                            u64::from_le_bytes(slice.try_into().expect("8 bytes"))
                        }
                        Type::Void | Type::Tuple(_) => unreachable!("validated scalar Load"),
                    };
                    regs.insert(dst, raw);
                }
                AirOp::Store { value, addr, meta } => {
                    let base = read(addr.base, &regs)? as i64;
                    let v = read(value, &regs)?;
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, addr.offset, size, memory.len()) {
                        Ok(s) => s,
                        Err(address) => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::Trapped {
                                    value: b3_val,
                                    kind: TrapKind::MemoryOutOfBounds { address, size },
                                },
                                patchpoints: patchpoint_events,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    };
                    if meta.has_fence() {
                        fences.push((meta.fence_range, meta.range));
                    }
                    match meta.access_type {
                        Type::Int32 | Type::Float => {
                            memory[start..start + 4].copy_from_slice(&(v as u32).to_le_bytes());
                        }
                        Type::Int64 | Type::Double => {
                            memory[start..start + 8].copy_from_slice(&v.to_le_bytes());
                        }
                        Type::Void | Type::Tuple(_) => unreachable!("validated scalar Store"),
                    }
                }
                AirOp::Fence { read, write } => {
                    fences.push((read, write));
                }
                AirOp::Jump { target } => {
                    cur_block = target;
                    break;
                }
                AirOp::Branch {
                    cond,
                    cond_width,
                    taken,
                    not_taken,
                } => {
                    let v = read(cond, &regs)?;
                    let is_true = match cond_width {
                        AirIntWidth::W32 => (v as u32) != 0,
                        AirIntWidth::W64 => v != 0,
                    };
                    cur_block = if is_true { taken } else { not_taken };
                    break;
                }
                AirOp::Return { value } => {
                    let ret = match value {
                        Some((t, AirScalarType::Int32)) => {
                            Some(EvalValue::I32(read(t, &regs)? as i32))
                        }
                        Some((t, AirScalarType::Int64)) => {
                            Some(EvalValue::I64(read(t, &regs)? as i64))
                        }
                        Some((t, AirScalarType::Float)) => {
                            Some(EvalValue::F32(f32::from_bits(read(t, &regs)? as u32)))
                        }
                        Some((t, AirScalarType::Double)) => {
                            Some(EvalValue::F64(f64::from_bits(read(t, &regs)?)))
                        }
                        None => None,
                    };
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Returned(ret),
                        patchpoints: patchpoint_events,
                        fences,
                        final_memory: memory,
                        steps,
                    });
                }
                AirOp::Oops => {
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Oops {
                            block: block.b3_block,
                        },
                        patchpoints: patchpoint_events,
                        fences,
                        final_memory: memory,
                        steps,
                    });
                }
            }
        }
    }
}
