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

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::air::{
    self, AllocateError, AllocateOptions, Allocation, Bank, BankBudget, Block as AirBlock,
    CCallArg, CCallArguments, CCallError, CCallLowering, CCallee, CReturn, CValue, CalleeError,
    CalleeSavePlan, CallingConvention, Code as AirCode, FrameError, FramePlan, Inst as AirInst,
    InstSpill, Liveness as AirLiveness, MAX_BLOCKS, MAX_INSTS, MAX_TMP_INDEX, Mention,
    Options as AirOptions, RewriteError, Role, ShuffleLoc, ShuffleScratch, SpillRewrite,
    StackAccess, StackAddress, Tmp,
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
use super::optimize::{PipelineConfig, optimize_procedure};
use super::procedure::Procedure;
use super::value::{
    BlockId, GPR_COUNT, HandleId, HeapRange, MemoryMeta, Opcode, Origin, ProcedureId, Type,
    ValueError, ValueId, WorkBudget,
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

/// Checked base + signed 32-bit displacement or scaled-index memory address in
/// Air selection, matching x86-64 `Arg::addr` / `Arg::index` (`scale` in
/// `{1, 2, 4, 8}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirAddress {
    Base {
        base: Tmp,
        offset: i32,
    },
    Index {
        base: Tmp,
        index: Tmp,
        scale: u8,
        offset: i32,
    },
}

impl AirAddress {
    pub const fn base(self) -> Tmp {
        match self {
            AirAddress::Base { base, .. } | AirAddress::Index { base, .. } => base,
        }
    }

    pub const fn offset(self) -> i32 {
        match self {
            AirAddress::Base { offset, .. } | AirAddress::Index { offset, .. } => offset,
        }
    }

    pub const fn is_indexed(self) -> bool {
        matches!(self, AirAddress::Index { .. })
    }

    fn push_uses(self, mentions: &mut Vec<Mention>) {
        match self {
            AirAddress::Base { base, .. } => push_unique_use(mentions, base),
            AirAddress::Index { base, index, .. } => {
                push_unique_use(mentions, base);
                push_unique_use(mentions, index);
            }
        }
    }
}

/// Operand of a selected Air instruction: either a register temporary or a
/// folded signed 32-bit integer immediate (x86-64 `Arg::isValidImmForm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirOperand {
    Tmp(Tmp),
    Imm32(i32),
    Imm64(i64),
}

impl AirOperand {
    pub const fn as_tmp(self) -> Option<Tmp> {
        match self {
            AirOperand::Tmp(tmp) => Some(tmp),
            AirOperand::Imm32(_) | AirOperand::Imm64(_) => None,
        }
    }

    pub const fn is_imm(self) -> bool {
        !matches!(self, AirOperand::Tmp(_))
    }

    pub fn imm_for_int(ty: AirScalarType, value: i64) -> Option<Self> {
        match ty {
            AirScalarType::Int32 => Some(AirOperand::Imm32(value as i32)),
            AirScalarType::Int64 if i32::try_from(value).is_ok() => Some(AirOperand::Imm64(value)),
            _ => None,
        }
    }

    fn push_use(self, mentions: &mut Vec<Mention>) {
        if let AirOperand::Tmp(tmp) = self {
            push_unique_use(mentions, tmp);
        }
    }
}

/// Fused condition evaluated directly by `Branch`, `Check`, or `Select`
/// without materializing an intermediate boolean temporary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirCondition {
    /// Test an integer temporary for non-zero (`!invert`) or zero (`invert`).
    NonZero {
        value: Tmp,
        width: AirIntWidth,
        invert: bool,
    },
    /// Fused comparison (`lhs <op> rhs`), including folded integer immediates
    /// and floating-point `EqualOrUnordered`.
    Compare {
        op: Opcode,
        operand_ty: AirScalarType,
        lhs: Tmp,
        rhs: AirOperand,
    },
    /// Fused bitwise test (`(lhs & rhs) != 0` when `!invert`, `== 0` when `invert`).
    BitTest {
        width: AirIntWidth,
        lhs: Tmp,
        rhs: AirOperand,
        invert: bool,
    },
}

impl AirCondition {
    fn push_uses(self, mentions: &mut Vec<Mention>) {
        match self {
            AirCondition::NonZero { value, .. } => push_unique_use(mentions, value),
            AirCondition::Compare { lhs, rhs, .. } | AirCondition::BitTest { lhs, rhs, .. } => {
                push_unique_use(mentions, lhs);
                rhs.push_use(mentions);
            }
        }
    }

    pub const fn is_fused(self) -> bool {
        match self {
            AirCondition::NonZero { invert, .. } => invert,
            AirCondition::Compare { .. } | AirCondition::BitTest { .. } => true,
        }
    }
}

/// Configuration controlling JIT instruction-selection optimizations during
/// B3-to-Air lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirSelectOptions {
    /// Drop `Nop`, copy-propagate `Identity`, and omit dead/fully-folded pure
    /// instructions via reverse-order demand-driven lowering.
    pub remove_redundant_ops: bool,
    /// Fold signed 32-bit integer immediates into binary ops, shifts, compares,
    /// checked arithmetic, selects, upsilons, stores, and ABI call arguments.
    pub fold_immediates: bool,
    /// Fold `Add`/`Sub` constant displacements and scaled `Add`/`Shl` indices
    /// into [`AirAddress::Base`] / [`AirAddress::Index`].
    pub fold_addressing: bool,
    /// Fuse single-use comparisons and bit-tests into `Branch`, `Check`, and
    /// `Select`.
    pub fuse_branches_and_selects: bool,
    /// Rematerialize pure constants across loops and ABI calls to shorten live
    /// ranges and reduce register spills.
    pub sink_constants: bool,
}

impl AirSelectOptions {
    /// Full JIT instruction-selection optimizations (default).
    pub const fn optimized() -> Self {
        Self {
            remove_redundant_ops: true,
            fold_immediates: true,
            fold_addressing: true,
            fuse_branches_and_selects: true,
            sink_constants: true,
        }
    }

    /// Unoptimized 1-to-1 selection baseline for differential comparison and
    /// instruction/spill reduction measurements.
    pub const fn baseline() -> Self {
        Self {
            remove_redundant_ops: false,
            fold_immediates: false,
            fold_addressing: false,
            fuse_branches_and_selects: false,
            sink_constants: false,
        }
    }
}

impl Default for AirSelectOptions {
    fn default() -> Self {
        Self::optimized()
    }
}

/// Deterministic compilation metrics captured during B3-to-Air selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AirSelectionStats {
    pub b3_ops: usize,
    pub air_insts: usize,
    pub gp_tmps: usize,
    pub fp_tmps: usize,
    pub removed_nops: usize,
    pub propagated_identities: usize,
    pub skipped_folded_ops: usize,
    pub folded_immediates: usize,
    pub folded_addresses: usize,
    pub fused_branches: usize,
    pub fused_checks: usize,
    pub fused_selects: usize,
    pub sunk_constants: usize,
}

/// One tuple value split into a temporary per element, matching the pinned
/// `B3LowerToAir::tmpsForTuple` contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirTupleValue {
    pub b3_value: ValueId,
    pub tmps: Vec<Tmp>,
    pub tys: Vec<AirScalarType>,
}

/// Maximum scratch registers per bank accepted on an opaque `Patchpoint`.
const MAX_PATCHPOINT_SCRATCHES: u8 = 8;

/// One opaque B3 `Patchpoint` selected as an Air patch operation with its
/// live arguments, split results, scratch temporaries, and exit stackmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirPatchpointValue {
    pub b3_value: ValueId,
    pub tag: u32,
    pub args: Vec<AirOperand>,
    pub arg_tys: Vec<AirScalarType>,
    pub result: Option<u32>,
    /// Whether the split result group came from a tuple type. A scalar
    /// patchpoint result is the raw accumulator; a tuple applies the
    /// per-element mixing from the reference evaluator.
    pub result_is_tuple: bool,
    pub must_execute: bool,
    pub num_gp_scratch_registers: u8,
    pub num_fp_scratch_registers: u8,
    pub gp_scratches: Vec<Tmp>,
    pub fp_scratches: Vec<Tmp>,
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
    pub b3_value: ValueId,
    pub origin: Origin,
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
    pub b3_value: ValueId,
    pub origin: Origin,
    pub air_block: u32,
    pub inst_index: u32,
    pub entries: Vec<AllocatedStackmapEntry>,
}

/// Frame-resolved physical destination of a live value at a checked exit or
/// patchpoint after spill rewrite and final frame layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompiledStackmapLocation {
    Register {
        register: u32,
        width_bytes: u32,
    },
    Spill {
        address: StackAddress,
        byte_size: u32,
    },
}

/// One frame-resolved live value in a [`CompiledStackmap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledStackmapEntry {
    pub b3_value: ValueId,
    pub tmp: Tmp,
    pub ty: AirScalarType,
    pub location: CompiledStackmapLocation,
}

/// Checked-exit or patchpoint stackmap resolved through allocation, spill
/// rewrite, frame layout, and post-allocation move compaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledStackmap {
    pub block: BlockId,
    pub b3_value: ValueId,
    pub origin: Origin,
    pub air_block: u32,
    pub selected_inst_index: u32,
    pub compacted_inst_index: u32,
    pub entries: Vec<CompiledStackmapEntry>,
}

/// One compacted post-allocation instruction pairing its original selected index
/// with its [`AirOp`] and concrete spill-rewrite operand registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledAirBlock {
    pub air_index: u32,
    pub b3_block: BlockId,
    pub ops: Vec<AirOp>,
    pub b3_values: Vec<ValueId>,
    pub selected_indices: Vec<u32>,
}

/// One ABI call connected to its compacted instruction index, stackmap, and
/// frame-resolved outgoing stack argument addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledAbiCall {
    pub b3_value: ValueId,
    pub patchpoint: u32,
    pub stackmap: u32,
    pub air_block: u32,
    pub compacted_inst_index: u32,
    pub call_arg_addresses: Vec<StackAddress>,
}

/// Reproducible end-to-end compilation counts for measuring instruction,
/// move, spill, and frame reductions across selection and allocation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompiledAirMetrics {
    pub b3_ops: usize,
    pub selected_insts: usize,
    pub compacted_insts: usize,
    pub eliminated_self_moves: usize,
    pub air_loads: usize,
    pub air_stores: usize,
    pub gp_tmps: usize,
    pub fp_tmps: usize,
    pub gp_spills: usize,
    pub fp_spills: usize,
    pub spill_fill_transfers: usize,
    pub callee_saved_regs: usize,
    pub local_frame_size: u32,
    pub call_arg_area: u32,
    pub frame_size: u32,
    pub stackmap_count: usize,
    pub abi_call_count: usize,
}

/// Error returned by end-to-end B3-to-Air compilation through allocation,
/// spill rewriting, callee-save planning, and frame layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AirCompileError {
    B3(ValueError),
    Allocate(AllocateError),
    Rewrite(RewriteError),
    CalleeSave(CalleeError),
    Frame(FrameError),
    UnassignedStackmapValue {
        stackmap: u32,
        b3_value: ValueId,
        tmp: Tmp,
    },
}

impl std::fmt::Display for AirCompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::B3(e) => write!(f, "B3 error: {e}"),
            Self::Allocate(e) => write!(f, "Air allocation error: {e}"),
            Self::Rewrite(e) => write!(f, "Air spill rewrite error: {e}"),
            Self::CalleeSave(e) => write!(f, "Air callee-save error: {e}"),
            Self::Frame(e) => write!(f, "Air frame layout error: {e}"),
            Self::UnassignedStackmapValue {
                stackmap,
                b3_value,
                tmp,
            } => write!(
                f,
                "stackmap {stackmap} live value {b3_value:?} ({tmp}) was neither colored nor spilled"
            ),
        }
    }
}

impl std::error::Error for AirCompileError {}

impl From<ValueError> for AirCompileError {
    fn from(error: ValueError) -> Self {
        Self::B3(error)
    }
}

impl From<AllocateError> for AirCompileError {
    fn from(error: AllocateError) -> Self {
        Self::Allocate(error)
    }
}

impl From<RewriteError> for AirCompileError {
    fn from(error: RewriteError) -> Self {
        Self::Rewrite(error)
    }
}

impl From<CalleeError> for AirCompileError {
    fn from(error: CalleeError) -> Self {
        Self::CalleeSave(error)
    }
}

impl From<FrameError> for AirCompileError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

/// Per-instruction colored physical register liveness across both GP and FP
/// banks (`0..16` bitmasks), preserving exact pre-instruction (`live_in`) and
/// post-instruction (`live_out`) masks for target-backend scratch discipline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompiledInstLiveness {
    pub gp_live_in: u16,
    pub gp_live_out: u16,
    pub gp_def_colored: u16,
    pub fp_live_in: u16,
    pub fp_live_out: u16,
    pub fp_def_colored: u16,
}

/// One fixed-offset heap access slot recorded by [`CompiledAir::analyze_heap_accesses`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledHeapSlot {
    pub offset: i32,
    pub width_bytes: u32,
    pub ty: AirScalarType,
    pub is_store: bool,
    pub range: HeapRange,
    /// Scaled index of an `AirAddress::Index` access, or `None` for a fixed
    /// `base + offset` access.
    pub index: Option<Tmp>,
    /// Scale for `index` (1, 2, 4, or 8).
    pub scale: u8,
}

/// Effect and addressing summary over all heap `Load`/`Store`/`Fence` ops in a
/// [`CompiledAir`] artifact, used by target backends to validate bounded
/// fixed-offset memory lowering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompiledHeapSummary {
    pub loads: usize,
    pub stores: usize,
    pub fences: usize,
    pub indexed: usize,
    pub has_indexed: bool,
    pub has_trapping: bool,
    pub has_fenced_access: bool,
    pub has_unaligned_or_negative_offset: bool,
    pub has_mixed_width_overlap: bool,
    pub has_unsupported_type: bool,
    pub min_offset: Option<i32>,
    pub max_end_offset: Option<u32>,
    pub slots: Vec<CompiledHeapSlot>,
}

impl CompiledHeapSummary {
    /// Whether every heap access is a fixed-offset, naturally aligned,
    /// non-fenced, non-trapping scalar access (`Int32`/`Int64`/`Double`) with
    /// no mixed-width overlap and within `bound_bytes`.
    pub fn is_valid_bounded_fixed_offset(&self, bound_bytes: u32) -> bool {
        if self.fences > 0
            || self.has_indexed
            || self.has_trapping
            || self.has_fenced_access
            || self.has_unaligned_or_negative_offset
            || self.has_mixed_width_overlap
            || self.has_unsupported_type
        {
            return false;
        }
        self.max_end_offset.is_none_or(|end| end <= bound_bytes)
    }

    /// Whether every heap access is a checked bounded scalar access that may
    /// use a scaled index. Fixed-offset accesses still need natural alignment;
    /// indexed accesses only need a non-negative in-range offset and a legal
    /// scale, because the runtime index is bounds-checked before the access.
    pub fn is_valid_bounded_indexed(&self, bound_bytes: u32) -> bool {
        if self.fences > 0
            || self.has_trapping
            || self.has_fenced_access
            || self.has_unaligned_or_negative_offset
            || self.has_unsupported_type
        {
            return false;
        }
        for slot in &self.slots {
            if slot.index.is_some() && !matches!(slot.scale, 1 | 2 | 4 | 8) {
                return false;
            }
        }
        self.max_end_offset.is_none_or(|end| end <= bound_bytes)
    }
}

/// Complete allocated, spill-rewritten, frame-laid-out, and move-compacted
/// Air compilation artifact ready for inspection or target lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledAir {
    pub selection: AirSelection,
    pub gp_palette: Vec<u32>,
    pub fp_palette: Vec<u32>,
    pub allocation: Allocation,
    pub rewrite: SpillRewrite,
    pub callee_saves: CalleeSavePlan,
    pub frame: FramePlan,
    pub blocks: Vec<CompiledAirBlock>,
    pub stackmaps: Vec<CompiledStackmap>,
    pub abi_calls: Vec<CompiledAbiCall>,
    pub metrics: CompiledAirMetrics,
}

impl CompiledAir {
    /// Whether this compiled artifact is stale relative to `proc`.
    pub fn is_stale(&self, proc: &Procedure) -> bool {
        self.selection.is_stale(proc)
    }

    /// Reject stale or foreign-procedure handles.
    pub fn require_fresh(&self, proc: &Procedure) -> Result<(), ValueError> {
        self.selection.require_fresh(proc)
    }

    /// Whether any FP temporary, FP spill, or precolored FP register is used.
    pub fn uses_fp_bank(&self) -> bool {
        self.metrics.fp_tmps > 0
            || self.metrics.fp_spills > 0
            || !self.selection.precolored_fprs().is_empty()
    }

    /// Cumulative instruction offsets into [`SpillRewrite::insts`] per Air block.
    pub fn block_flat_bases(&self) -> Vec<usize> {
        let mut bases = Vec::with_capacity(self.selection.code().blocks.len());
        let mut offset = 0usize;
        for block in &self.selection.code().blocks {
            bases.push(offset);
            offset += block.insts.len();
        }
        bases
    }

    /// Look up the [`InstSpill`] entry for `(air_block, selected_inst_index)`.
    pub fn inst_spill(&self, air_block: u32, selected_inst_index: u32) -> Option<&InstSpill> {
        let bi = air_block as usize;
        let block = self.selection.code().blocks.get(bi)?;
        let ii = selected_inst_index as usize;
        if ii >= block.insts.len() {
            return None;
        }
        let base: usize = self.selection.code().blocks[..bi]
            .iter()
            .map(|b| b.insts.len())
            .sum();
        self.rewrite.insts.get(base + ii)
    }

    /// Physical register holding `tmp` as an input operand during `inst_spill`.
    pub fn operand_use_reg(inst_spill: &InstSpill, tmp: Tmp) -> Option<u32> {
        inst_spill
            .operands
            .iter()
            .find(|op| op.tmp == tmp && op.role.is_any_use())
            .or_else(|| inst_spill.operands.iter().find(|op| op.tmp == tmp))
            .map(|op| op.register)
    }

    /// Physical register holding `tmp` as an output operand during `inst_spill`.
    pub fn operand_def_reg(inst_spill: &InstSpill, tmp: Tmp) -> Option<u32> {
        inst_spill
            .operands
            .iter()
            .find(|op| op.tmp == tmp && op.role.is_any_def())
            .or_else(|| inst_spill.operands.iter().find(|op| op.tmp == tmp))
            .map(|op| op.register)
    }

    /// Compute, for every `(air_block, selected_inst_index)`, the 16-bit mask of
    /// physical GP registers (0..16) that are live-out across or referenced by
    /// that instruction. Any bit clear in this mask is provably dead during the
    /// instruction and safe as a target-lowering scratch (subject to callee-save
    /// discipline).
    pub fn live_gp_reg_masks(&self) -> Vec<Vec<u16>> {
        let code = self.selection.code();
        let liveness = self.selection.liveness();
        let bases = self.block_flat_bases();
        let mut result = Vec::with_capacity(code.blocks.len());

        for (bi, block) in code.blocks.iter().enumerate() {
            let mut masks = vec![0u16; block.insts.len()];
            let mut live: HashSet<Tmp> = liveness
                .blocks
                .get(bi)
                .map(|lb| {
                    lb.live_out
                        .iter()
                        .copied()
                        .filter(|t| t.bank == Bank::Gp)
                        .collect()
                })
                .unwrap_or_default();

            for ii in (0..block.insts.len()).rev() {
                let mut mask = 0u16;
                for &tmp in &live {
                    if let Some(reg) = self.allocation.gp.coloring.register(tmp)
                        && reg < 16
                    {
                        mask |= 1u16 << reg;
                    }
                }
                if let Some(inst_spill) = self.rewrite.insts.get(bases[bi] + ii) {
                    for op in &inst_spill.operands {
                        if op.tmp.bank == Bank::Gp && op.register < 16 {
                            mask |= 1u16 << op.register;
                        }
                    }
                }
                masks[ii] = mask;

                // Step live set backward across instruction `ii`.
                let inst = &block.insts[ii];
                for m in &inst.mentions {
                    if m.tmp.bank == Bank::Gp && m.role.is_any_def() && !m.role.is_any_use() {
                        live.remove(&m.tmp);
                    }
                }
                for m in &inst.mentions {
                    if m.tmp.bank == Bank::Gp && m.role.is_any_use() {
                        live.insert(m.tmp);
                    }
                }
            }
            result.push(masks);
        }
        result
    }

    /// Compute, for every `(air_block, selected_inst_index)`, the 16-bit mask of
    /// physical FP registers (0..16) that are live-out across or referenced by
    /// that instruction.
    pub fn live_fp_reg_masks(&self) -> Vec<Vec<u16>> {
        let code = self.selection.code();
        let liveness = self.selection.liveness();
        let bases = self.block_flat_bases();
        let mut result = Vec::with_capacity(code.blocks.len());

        for (bi, block) in code.blocks.iter().enumerate() {
            let mut masks = vec![0u16; block.insts.len()];
            let mut live: HashSet<Tmp> = liveness
                .blocks
                .get(bi)
                .map(|lb| {
                    lb.live_out
                        .iter()
                        .copied()
                        .filter(|t| t.bank == Bank::Fp)
                        .collect()
                })
                .unwrap_or_default();

            for ii in (0..block.insts.len()).rev() {
                let mut mask = 0u16;
                for &tmp in &live {
                    if let Some(reg) = self.allocation.fp.coloring.register(tmp)
                        && reg < 16
                    {
                        mask |= 1u16 << reg;
                    }
                }
                if let Some(inst_spill) = self.rewrite.insts.get(bases[bi] + ii) {
                    for op in &inst_spill.operands {
                        if op.tmp.bank == Bank::Fp && op.register < 16 {
                            mask |= 1u16 << op.register;
                        }
                    }
                }
                masks[ii] = mask;

                let inst = &block.insts[ii];
                for m in &inst.mentions {
                    if m.tmp.bank == Bank::Fp && m.role.is_any_def() && !m.role.is_any_use() {
                        live.remove(&m.tmp);
                    }
                }
                for m in &inst.mentions {
                    if m.tmp.bank == Bank::Fp && m.role.is_any_use() {
                        live.insert(m.tmp);
                    }
                }
            }
            result.push(masks);
        }
        result
    }

    /// Compute exact per-instruction colored GP and FP register liveness
    /// (`live_in`, `live_out`, and colored `def` bitmasks) for every selected
    /// instruction across all blocks.
    pub fn per_inst_colored_liveness(&self) -> Vec<Vec<CompiledInstLiveness>> {
        let code = self.selection.code();
        let liveness = self.selection.liveness();
        let mut result = Vec::with_capacity(code.blocks.len());

        for (bi, block) in code.blocks.iter().enumerate() {
            let mut info = vec![CompiledInstLiveness::default(); block.insts.len()];
            let mut live_gp: HashSet<Tmp> = liveness
                .blocks
                .get(bi)
                .map(|lb| {
                    lb.live_out
                        .iter()
                        .copied()
                        .filter(|t| t.bank == Bank::Gp)
                        .collect()
                })
                .unwrap_or_default();
            let mut live_fp: HashSet<Tmp> = liveness
                .blocks
                .get(bi)
                .map(|lb| {
                    lb.live_out
                        .iter()
                        .copied()
                        .filter(|t| t.bank == Bank::Fp)
                        .collect()
                })
                .unwrap_or_default();

            for ii in (0..block.insts.len()).rev() {
                let mut gp_live_out = 0u16;
                for &tmp in &live_gp {
                    if let Some(reg) = self.allocation.gp.coloring.register(tmp)
                        && reg < 16
                    {
                        gp_live_out |= 1u16 << reg;
                    }
                }
                let mut fp_live_out = 0u16;
                for &tmp in &live_fp {
                    if let Some(reg) = self.allocation.fp.coloring.register(tmp)
                        && reg < 16
                    {
                        fp_live_out |= 1u16 << reg;
                    }
                }

                let inst = &block.insts[ii];
                let mut gp_def_colored = 0u16;
                let mut fp_def_colored = 0u16;
                for m in &inst.mentions {
                    if m.role.is_any_def() {
                        match m.tmp.bank {
                            Bank::Gp => {
                                if let Some(reg) = self.allocation.gp.coloring.register(m.tmp)
                                    && reg < 16
                                {
                                    gp_def_colored |= 1u16 << reg;
                                }
                                if !m.role.is_any_use() {
                                    live_gp.remove(&m.tmp);
                                }
                            }
                            Bank::Fp => {
                                if let Some(reg) = self.allocation.fp.coloring.register(m.tmp)
                                    && reg < 16
                                {
                                    fp_def_colored |= 1u16 << reg;
                                }
                                if !m.role.is_any_use() {
                                    live_fp.remove(&m.tmp);
                                }
                            }
                        }
                    }
                }
                for m in &inst.mentions {
                    if m.role.is_any_use() {
                        match m.tmp.bank {
                            Bank::Gp => {
                                live_gp.insert(m.tmp);
                            }
                            Bank::Fp => {
                                live_fp.insert(m.tmp);
                            }
                        }
                    }
                }

                let mut gp_live_in = 0u16;
                for &tmp in &live_gp {
                    if let Some(reg) = self.allocation.gp.coloring.register(tmp)
                        && reg < 16
                    {
                        gp_live_in |= 1u16 << reg;
                    }
                }
                let mut fp_live_in = 0u16;
                for &tmp in &live_fp {
                    if let Some(reg) = self.allocation.fp.coloring.register(tmp)
                        && reg < 16
                    {
                        fp_live_in |= 1u16 << reg;
                    }
                }

                info[ii] = CompiledInstLiveness {
                    gp_live_in,
                    gp_live_out,
                    gp_def_colored,
                    fp_live_in,
                    fp_live_out,
                    fp_def_colored,
                };
            }
            result.push(info);
        }
        result
    }

    /// Look up the compiled stackmap attached to `(air_block, compacted_inst_index)`.
    pub fn stackmap_for_op(
        &self,
        air_block: u32,
        compacted_inst_index: u32,
    ) -> Option<&CompiledStackmap> {
        self.stackmaps
            .iter()
            .find(|sm| sm.air_block == air_block && sm.compacted_inst_index == compacted_inst_index)
    }

    /// Look up the B3 [`ValueId`] corresponding to `(air_block, compacted_inst_index)`.
    pub fn b3_value_of(&self, air_block: u32, compacted_inst_index: u32) -> Option<ValueId> {
        let block = self.blocks.get(air_block as usize)?;
        block.b3_values.get(compacted_inst_index as usize).copied()
    }

    /// Summarize all heap `Load`, `Store`, and `Fence` operations across the
    /// compiled procedure for bounded fixed-offset memory validation.
    pub fn analyze_heap_accesses(&self) -> CompiledHeapSummary {
        let mut summary = CompiledHeapSummary::default();
        for block in &self.blocks {
            for &op in &block.ops {
                match op {
                    AirOp::Fence { .. } => {
                        summary.fences += 1;
                    }
                    AirOp::Load { addr, meta, .. } | AirOp::Store { addr, meta, .. } => {
                        let is_store = matches!(op, AirOp::Store { .. });
                        if is_store {
                            summary.stores += 1;
                        } else {
                            summary.loads += 1;
                        }
                        if meta.traps {
                            summary.has_trapping = true;
                        }
                        if meta.has_fence() {
                            summary.has_fenced_access = true;
                        }
                        let ty = match meta.access_type {
                            Type::Int32 => AirScalarType::Int32,
                            Type::Int64 => AirScalarType::Int64,
                            Type::Double => AirScalarType::Double,
                            _ => {
                                summary.has_unsupported_type = true;
                                continue;
                            }
                        };
                        let width_bytes = ty.bytes();
                        match addr {
                            AirAddress::Index {
                                base: _,
                                index,
                                scale,
                                offset,
                            } => {
                                summary.indexed += 1;
                                summary.has_indexed = true;
                                if offset < 0 || !matches!(scale, 1 | 2 | 4 | 8) {
                                    summary.has_unaligned_or_negative_offset = true;
                                } else if let Some(end) = (offset as u32).checked_add(width_bytes) {
                                    summary.min_offset = Some(
                                        summary.min_offset.map_or(offset, |prev| prev.min(offset)),
                                    );
                                    summary.max_end_offset = Some(
                                        summary.max_end_offset.map_or(end, |prev| prev.max(end)),
                                    );
                                    summary.slots.push(CompiledHeapSlot {
                                        offset,
                                        width_bytes,
                                        ty,
                                        is_store,
                                        range: meta.range,
                                        index: Some(index),
                                        scale,
                                    });
                                } else {
                                    summary.has_unaligned_or_negative_offset = true;
                                }
                            }
                            AirAddress::Base { offset, .. } => {
                                if offset < 0 || !(offset as u32).is_multiple_of(width_bytes) {
                                    summary.has_unaligned_or_negative_offset = true;
                                } else if let Some(end) = (offset as u32).checked_add(width_bytes) {
                                    summary.min_offset = Some(
                                        summary.min_offset.map_or(offset, |prev| prev.min(offset)),
                                    );
                                    summary.max_end_offset = Some(
                                        summary.max_end_offset.map_or(end, |prev| prev.max(end)),
                                    );
                                    let start_i64 = i64::from(offset);
                                    let end_i64 = start_i64 + i64::from(width_bytes);
                                    for prev in &summary.slots {
                                        if prev.index.is_some() {
                                            continue;
                                        }
                                        let p_start = i64::from(prev.offset);
                                        let p_end = p_start + i64::from(prev.width_bytes);
                                        let overlaps = start_i64 < p_end && p_start < end_i64;
                                        if overlaps
                                            && (prev.offset != offset
                                                || prev.width_bytes != width_bytes)
                                        {
                                            summary.has_mixed_width_overlap = true;
                                        }
                                    }
                                    summary.slots.push(CompiledHeapSlot {
                                        offset,
                                        width_bytes,
                                        ty,
                                        is_store,
                                        range: meta.range,
                                        index: None,
                                        scale: 1,
                                    });
                                } else {
                                    summary.has_unaligned_or_negative_offset = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        summary
    }

    /// Inspect all `Return` operations across blocks and return the uniform
    /// scalar return type (`None` for void or no returns). Returns `Err` if
    /// returns disagree on value presence or type.
    pub fn return_scalar_type(&self) -> Result<Option<AirScalarType>, ValueError> {
        let mut found: Option<Option<AirScalarType>> = None;
        for block in &self.blocks {
            for &op in &block.ops {
                if let AirOp::Return { value } = op {
                    let ty = value.map(|(_, t)| t);
                    if let Some(prev) = found {
                        if prev != ty {
                            return Err(ValueError::BadType {
                                opcode: Opcode::Return,
                                detail: "inconsistent return types across blocks",
                            });
                        }
                    } else {
                        found = Some(ty);
                    }
                }
            }
        }
        Ok(found.flatten())
    }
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
        src: AirOperand,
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
        rhs: AirOperand,
        dst: Tmp,
    },
    Compare {
        op: Opcode,
        operand_ty: AirScalarType,
        lhs: Tmp,
        rhs: AirOperand,
        dst: Tmp,
    },
    /// `Check`: side-exit when `condition` evaluates to true.
    Check {
        condition: AirCondition,
        stackmap: u32,
    },
    /// Unconditional side-exit folded from `Check(const != 0)`.
    CheckAlwaysExit {
        stackmap: u32,
    },
    /// `CheckAdd`/`CheckSub`/`CheckMul`: compute the result and side-exit on
    /// signed overflow.
    CheckedBinary {
        op: Opcode,
        ty: AirScalarType,
        lhs: Tmp,
        rhs: AirOperand,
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
    /// One coalescable component copy of a tuple `Phi` from its shadow group.
    TuplePhiRead {
        ty: AirScalarType,
        shadow: Tmp,
        dst: Tmp,
    },
    /// One coalescable component copy of a tuple `Upsilon` into its shadow group.
    TupleUpsilon {
        ty: AirScalarType,
        src: Tmp,
        shadow: Tmp,
    },
    /// Opaque `Patchpoint` with live arguments, split results and a stackmap.
    Patchpoint {
        patchpoint: u32,
    },
    /// One argument, preserve or result move of a selected ABI call.
    AbiMove {
        call: u32,
        /// Index into [`AirAbiCall::lowering`]'s ordered `insts()` stream.
        move_index: u32,
    },
    /// The patch of a selected ABI call. Evaluates the deterministic
    /// patchpoint result used by the reference B3 evaluator.
    CCall {
        call: u32,
    },
    Select {
        ty: AirScalarType,
        condition: AirCondition,
        if_true: AirOperand,
        if_false: AirOperand,
        dst: Tmp,
    },
    Load {
        addr: AirAddress,
        meta: MemoryMeta,
        dst: Tmp,
    },
    Store {
        value: AirOperand,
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
        condition: AirCondition,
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
    stats: AirSelectionStats,
}

impl AirSelection {
    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    pub fn stats(&self) -> AirSelectionStats {
        self.stats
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
            b3_value: stackmap.b3_value,
            origin: stackmap.origin,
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
        let opts = self.allocate_options(gp_palette, fp_palette);
        air::allocate(&self.code, &opts)
    }

    fn allocate_options(&self, gp_palette: &[u32], fp_palette: &[u32]) -> AllocateOptions {
        AllocateOptions {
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
        }
    }

    fn width_of_tmp(&self, tmp: Tmp) -> Option<u32> {
        match tmp.bank {
            Bank::Gp => self.gp_tmp_widths.get(&tmp).copied(),
            Bank::Fp => self.fp_tmp_widths.get(&tmp).copied(),
        }
    }

    /// Run the complete portable Air backend pipeline on this selection:
    /// `air::allocate` -> `air::rewrite_spills` -> `air::plan_callee_saves` ->
    /// `air::layout_frame` (including outgoing ABI call arguments, spill
    /// transfer widths, and extended-FP stackmap spill slots), followed by
    /// post-allocation coalesced self-move compaction with remapped stackmaps.
    pub fn compile_allocated(
        &self,
        gp_palette: &[u32],
        fp_palette: &[u32],
    ) -> Result<CompiledAir, AirCompileError> {
        let alloc_opts = self.allocate_options(gp_palette, fp_palette);
        let allocation = air::allocate(&self.code, &alloc_opts)?;
        let rewrite = air::rewrite_spills(&self.code, &alloc_opts, &allocation)?;
        let callee_saves = air::plan_callee_saves(&self.code, &allocation, &rewrite)?;

        // Collect all frame accesses: outgoing ABI call args, spill/fill
        // transfers (preserving ZDef and operand width), and extended-FP
        // stackmap spill slots.
        let mut accesses: Vec<StackAccess> = Vec::new();
        let mut call_access_ranges: Vec<(usize, usize)> = Vec::with_capacity(self.abi_calls.len());
        for call in &self.abi_calls {
            let start = accesses.len();
            let call_args = air::call_arg_accesses(&call.lowering.plan);
            accesses.extend(call_args);
            call_access_ranges.push((start, accesses.len() - start));
        }

        let mut spill_fill_transfers = 0usize;
        for inst_spill in &rewrite.insts {
            for transfer in inst_spill
                .fills
                .transfers
                .iter()
                .chain(&inst_spill.spills.transfers)
            {
                spill_fill_transfers += 1;
                accesses.push(StackAccess::Spill {
                    tmp: transfer.tmp,
                    displacement: 0,
                    width: transfer.byte_size,
                    extended: false,
                    zero_def: transfer.role == Role::ZDef,
                });
            }
        }

        let mut stackmap_spill_access_idx: Vec<Vec<Option<usize>>> =
            Vec::with_capacity(self.stackmaps.len());
        for (sm_idx, sm) in self.stackmaps.iter().enumerate() {
            let mut per_entry = Vec::with_capacity(sm.entries.len());
            for entry in &sm.entries {
                let bank = match entry.tmp.bank {
                    Bank::Gp => &allocation.gp,
                    Bank::Fp => &allocation.fp,
                };
                if bank.coloring.register(entry.tmp).is_some() {
                    per_entry.push(None);
                } else if let Some(slot) = bank.frame.slot(entry.tmp) {
                    let idx = accesses.len();
                    accesses.push(StackAccess::Spill {
                        tmp: entry.tmp,
                        displacement: 0,
                        width: slot.byte_size,
                        extended: true,
                        zero_def: false,
                    });
                    per_entry.push(Some(idx));
                } else {
                    return Err(AirCompileError::UnassignedStackmapValue {
                        stackmap: sm_idx as u32,
                        b3_value: entry.b3_value,
                        tmp: entry.tmp,
                    });
                }
            }
            stackmap_spill_access_idx.push(per_entry);
        }

        let frame = air::layout_frame(&allocation, &callee_saves, &accesses, false)?;

        // Compact out redundant coalesced self-moves (`rX -> rX`) that have no
        // attached spill/fill transfers and identical bank/width, while
        // preserving exact remapped instruction indices for stackmaps and calls.
        let mut compacted_blocks: Vec<CompiledAirBlock> = Vec::with_capacity(self.blocks.len());
        let mut old_to_new: Vec<Vec<Option<u32>>> = Vec::with_capacity(self.blocks.len());
        let mut flat_idx = 0usize;
        let mut eliminated_self_moves = 0usize;
        let mut compacted_insts = 0usize;
        let mut air_loads = 0usize;
        let mut air_stores = 0usize;
        let mut abi_call_locations: Vec<(u32, u32)> = vec![(0, 0); self.abi_calls.len()];

        for (bi, block) in self.blocks.iter().enumerate() {
            let mut ops = Vec::with_capacity(block.ops.len());
            let mut b3_values = Vec::with_capacity(block.b3_values.len());
            let mut selected_indices = Vec::with_capacity(block.ops.len());
            let mut map = Vec::with_capacity(block.ops.len());

            for (ii, (&op, &vid)) in block.ops.iter().zip(&block.b3_values).enumerate() {
                let inst_spill = &rewrite.insts[flat_idx];
                let air_inst = &self.code.blocks[bi].insts[ii];
                flat_idx += 1;

                let is_move_op = matches!(
                    op,
                    AirOp::Move { .. }
                        | AirOp::CopyReg { .. }
                        | AirOp::PhiRead { .. }
                        | AirOp::UpsilonMove {
                            src: AirOperand::Tmp(_),
                            ..
                        }
                        | AirOp::Extract { .. }
                        | AirOp::TuplePhiRead { .. }
                        | AirOp::TupleUpsilon { .. }
                        | AirOp::AbiMove { .. }
                );
                let is_redundant_self_move = is_move_op
                    && air_inst.coalescable_move
                    && inst_spill.fills.transfers.is_empty()
                    && inst_spill.spills.transfers.is_empty()
                    && inst_spill.operands.len() == 2
                    && inst_spill.operands[0].register == inst_spill.operands[1].register
                    && inst_spill.operands[0].tmp.bank == inst_spill.operands[1].tmp.bank
                    && !inst_spill.operands[0].spilled
                    && !inst_spill.operands[1].spilled
                    && self.width_of_tmp(inst_spill.operands[0].tmp)
                        == self.width_of_tmp(inst_spill.operands[1].tmp);

                if is_redundant_self_move {
                    eliminated_self_moves += 1;
                    map.push(None);
                    continue;
                }

                let new_idx = ops.len() as u32;
                match op {
                    AirOp::CCall { call } => {
                        abi_call_locations[call as usize] = (block.air_index, new_idx);
                    }
                    AirOp::Load { .. } => air_loads += 1,
                    AirOp::Store { .. } => air_stores += 1,
                    _ => {}
                }
                ops.push(op);
                b3_values.push(vid);
                selected_indices.push(ii as u32);
                map.push(Some(new_idx));
                compacted_insts += 1;
            }

            compacted_blocks.push(CompiledAirBlock {
                air_index: block.air_index,
                b3_block: block.b3_block,
                ops,
                b3_values,
                selected_indices,
            });
            old_to_new.push(map);
        }

        let mut compiled_stackmaps = Vec::with_capacity(self.stackmaps.len());
        for (sm_idx, sm) in self.stackmaps.iter().enumerate() {
            let compacted_inst_index = old_to_new[sm.air_block as usize][sm.inst_index as usize]
                .expect("checked exit / patchpoint / call is never eliminated");
            let mut entries = Vec::with_capacity(sm.entries.len());
            for (ei, entry) in sm.entries.iter().enumerate() {
                let bank = match entry.tmp.bank {
                    Bank::Gp => &allocation.gp,
                    Bank::Fp => &allocation.fp,
                };
                let location = if let Some(register) = bank.coloring.register(entry.tmp) {
                    CompiledStackmapLocation::Register {
                        register,
                        width_bytes: entry.ty.bytes(),
                    }
                } else {
                    let slot = bank.frame.slot(entry.tmp).expect("verified spill slot");
                    let access_idx =
                        stackmap_spill_access_idx[sm_idx][ei].expect("recorded spill access");
                    CompiledStackmapLocation::Spill {
                        address: frame.accesses[access_idx],
                        byte_size: slot.byte_size,
                    }
                };
                entries.push(CompiledStackmapEntry {
                    b3_value: entry.b3_value,
                    tmp: entry.tmp,
                    ty: entry.ty,
                    location,
                });
            }
            compiled_stackmaps.push(CompiledStackmap {
                block: sm.block,
                b3_value: sm.b3_value,
                origin: sm.origin,
                air_block: sm.air_block,
                selected_inst_index: sm.inst_index,
                compacted_inst_index,
                entries,
            });
        }

        let mut compiled_abi_calls = Vec::with_capacity(self.abi_calls.len());
        for (ci, call) in self.abi_calls.iter().enumerate() {
            let (start, len) = call_access_ranges[ci];
            let call_arg_addresses = frame.accesses[start..start + len].to_vec();
            let (air_block, compacted_inst_index) = abi_call_locations[ci];
            let stackmap = self.patchpoints[call.patchpoint as usize].stackmap;
            compiled_abi_calls.push(CompiledAbiCall {
                b3_value: call.b3_value,
                patchpoint: call.patchpoint,
                stackmap,
                air_block,
                compacted_inst_index,
                call_arg_addresses,
            });
        }

        let metrics = CompiledAirMetrics {
            b3_ops: self.stats.b3_ops,
            selected_insts: self.stats.air_insts,
            compacted_insts,
            eliminated_self_moves,
            air_loads,
            air_stores,
            gp_tmps: self.stats.gp_tmps,
            fp_tmps: self.stats.fp_tmps,
            gp_spills: allocation.gp.coloring.spills.len(),
            fp_spills: allocation.fp.coloring.spills.len(),
            spill_fill_transfers,
            callee_saved_regs: callee_saves.saves.len(),
            local_frame_size: frame.local_frame_size,
            call_arg_area: frame.call_arg_area,
            frame_size: frame.frame_size,
            stackmap_count: compiled_stackmaps.len(),
            abi_call_count: compiled_abi_calls.len(),
        };

        Ok(CompiledAir {
            selection: self.clone(),
            gp_palette: gp_palette.to_vec(),
            fp_palette: fp_palette.to_vec(),
            allocation,
            rewrite,
            callee_saves,
            frame,
            blocks: compacted_blocks,
            stackmaps: compiled_stackmaps,
            abi_calls: compiled_abi_calls,
            metrics,
        })
    }
}

/// End-to-end compilation helper: optimize a B3 [`Procedure`], select to Air
/// with `select_opts`, allocate registers, rewrite spills, plan callee saves,
/// lay out the final frame, and compact coalesced self-moves.
pub fn compile_optimized_b3_to_air(
    proc: &mut Procedure,
    pipeline: PipelineConfig,
    budget: WorkBudget,
    select_opts: AirSelectOptions,
    gp_palette: &[u32],
    fp_palette: &[u32],
) -> Result<CompiledAir, AirCompileError> {
    let _ = optimize_procedure(proc, pipeline)?;
    let sel = select_b3_to_air_with_options(proc, budget, &[], select_opts)?;
    sel.compile_allocated(gp_palette, fp_palette)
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
    proc: &Procedure,
    liveness: &AirLiveness,
    block: &SelectedAirBlock,
    inst_index: usize,
    tmp_to_b3: &HashMap<Tmp, ValueId>,
    gp_widths: &BTreeMap<Tmp, u32>,
    fp_widths: &BTreeMap<Tmp, u32>,
) -> AirStackmap {
    let b3_value = block.b3_values[inst_index];
    let origin = proc
        .get_value(b3_value)
        .map_or(Origin::NONE, |v| v.origin());
    let live = &liveness.blocks[block.air_index as usize].boundaries[inst_index].live;
    let mut entries = Vec::new();
    for &tmp in live {
        let Some(&entry_b3_value) = tmp_to_b3.get(&tmp) else {
            continue;
        };
        let Some(ty) = scalar_type_of_tmp(tmp, gp_widths, fp_widths) else {
            continue;
        };
        entries.push(AirStackmapEntry {
            b3_value: entry_b3_value,
            tmp,
            ty,
        });
    }
    entries.sort_by_key(|entry| (entry.tmp.bank, entry.tmp.index, entry.b3_value.index()));
    AirStackmap {
        block: block.b3_block,
        b3_value,
        origin,
        air_block: block.air_index,
        inst_index: inst_index as u32,
        entries,
    }
}

const MAX_ADDR_FOLD_USES: usize = 10;
const MAX_ADDR_OFFSET_DEPTH: usize = 4;
const MAX_IDENTITY_CHAIN: usize = 64;

fn resolve_identity(proc: &Procedure, mut id: ValueId, enabled: bool) -> ValueId {
    if !enabled {
        return id;
    }
    for _ in 0..MAX_IDENTITY_CHAIN {
        let Some(val) = proc.get_value(id) else {
            break;
        };
        if val.opcode() == Opcode::Identity && val.num_children() == 1 {
            let next = val.child(0);
            if next == id {
                break;
            }
            id = next;
        } else {
            break;
        }
    }
    id
}

fn swap_compare_opcode(op: Opcode) -> Option<Opcode> {
    match op {
        Opcode::Equal => Some(Opcode::Equal),
        Opcode::NotEqual => Some(Opcode::NotEqual),
        Opcode::LessThan => Some(Opcode::GreaterThan),
        Opcode::GreaterThan => Some(Opcode::LessThan),
        Opcode::LessEqual => Some(Opcode::GreaterEqual),
        Opcode::GreaterEqual => Some(Opcode::LessEqual),
        Opcode::Below => Some(Opcode::Above),
        Opcode::Above => Some(Opcode::Below),
        Opcode::BelowEqual => Some(Opcode::AboveEqual),
        Opcode::AboveEqual => Some(Opcode::BelowEqual),
        Opcode::EqualOrUnordered => Some(Opcode::EqualOrUnordered),
        _ => None,
    }
}

fn is_pure_skippable_scalar(opcode: Opcode, is_chill: bool, ty: Type) -> bool {
    match opcode {
        Opcode::Const32
        | Opcode::Const64
        | Opcode::ConstFloat
        | Opcode::ConstDouble
        | Opcode::ArgumentReg
        | Opcode::FramePointer
        | Opcode::Identity
        | Opcode::Opaque
        | Opcode::Add
        | Opcode::Sub
        | Opcode::Mul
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
        | Opcode::Select
        | Opcode::Extract => true,
        Opcode::Div | Opcode::Mod => is_chill || matches!(ty, Type::Float | Type::Double),
        _ => false,
    }
}

struct SelectionCtx {
    opts: AirSelectOptions,
    next_gp: u32,
    next_fp: u32,
    gp_tmp_widths: BTreeMap<Tmp, u32>,
    fp_tmp_widths: BTreeMap<Tmp, u32>,
    b3_to_tmp: HashMap<ValueId, Tmp>,
    b3_to_tuple_tmps: HashMap<ValueId, u32>,
    phi_to_shadow_tmp: HashMap<ValueId, Tmp>,
    phi_to_shadow_tuple: HashMap<ValueId, u32>,
    tuple_values: Vec<AirTupleValue>,
    patchpoints: Vec<AirPatchpointValue>,
    abi_calls: Vec<AirAbiCall>,
    patchpoint_result_group: HashMap<ValueId, u32>,
    precolored_gprs: BTreeMap<Tmp, u32>,
    precolored_fprs: BTreeMap<Tmp, u32>,
    value_block_idx: HashMap<ValueId, usize>,
    value_op_idx: HashMap<ValueId, usize>,
    value_loop_depth: HashMap<ValueId, usize>,
    use_counts: HashMap<ValueId, usize>,
    demanded_scalars: HashSet<ValueId>,
    demanded_tuples: HashSet<ValueId>,
    remat_tmp_to_b3: HashMap<Tmp, ValueId>,
    pending_remats: Vec<(AirInst, AirOp, ValueId, Tmp)>,
    any_abi_call: bool,
    cur_block_idx: usize,
    cur_loop_depth: usize,
    cur_last_call_idx: Option<usize>,
    stats: AirSelectionStats,
}

impl SelectionCtx {
    fn new(opts: AirSelectOptions) -> Self {
        Self {
            opts,
            next_gp: u32::from(GPR_COUNT),
            next_fp: FPR_COUNT,
            gp_tmp_widths: BTreeMap::new(),
            fp_tmp_widths: BTreeMap::new(),
            b3_to_tmp: HashMap::new(),
            b3_to_tuple_tmps: HashMap::new(),
            phi_to_shadow_tmp: HashMap::new(),
            phi_to_shadow_tuple: HashMap::new(),
            tuple_values: Vec::new(),
            patchpoints: Vec::new(),
            abi_calls: Vec::new(),
            patchpoint_result_group: HashMap::new(),
            precolored_gprs: BTreeMap::new(),
            precolored_fprs: BTreeMap::new(),
            value_block_idx: HashMap::new(),
            value_op_idx: HashMap::new(),
            value_loop_depth: HashMap::new(),
            use_counts: HashMap::new(),
            demanded_scalars: HashSet::new(),
            demanded_tuples: HashSet::new(),
            remat_tmp_to_b3: HashMap::new(),
            pending_remats: Vec::new(),
            any_abi_call: false,
            cur_block_idx: 0,
            cur_loop_depth: 0,
            cur_last_call_idx: None,
            stats: AirSelectionStats::default(),
        }
    }

    fn alloc_tmp(&mut self, ty: AirScalarType) -> Result<Tmp, ValueError> {
        match ty.bank() {
            Bank::Gp => {
                if self.next_gp > MAX_TMP_INDEX {
                    return Err(ValueError::BudgetExceeded {
                        pass: "select_b3_to_air_tmps",
                        limit: MAX_TMP_INDEX as usize,
                    });
                }
                let tmp = Tmp::gp(self.next_gp);
                self.next_gp += 1;
                self.gp_tmp_widths.insert(tmp, ty.bytes());
                Ok(tmp)
            }
            Bank::Fp => {
                if self.next_fp > MAX_TMP_INDEX {
                    return Err(ValueError::BudgetExceeded {
                        pass: "select_b3_to_air_tmps",
                        limit: MAX_TMP_INDEX as usize,
                    });
                }
                let tmp = Tmp::fp(self.next_fp);
                self.next_fp += 1;
                self.fp_tmp_widths.insert(tmp, ty.bytes());
                Ok(tmp)
            }
        }
    }

    fn alloc_tuple_group(
        &mut self,
        proc: &Procedure,
        b3_id: ValueId,
        ty: Type,
        opcode: Opcode,
    ) -> Result<u32, ValueError> {
        let element_types: Vec<Type> = if ty.is_tuple() {
            proc.tuple_for_type(ty)
                .ok_or(ValueError::BadType {
                    opcode,
                    detail: "tuple type is not registered in this procedure",
                })?
                .to_vec()
        } else {
            vec![ty]
        };
        let mut tmps = Vec::with_capacity(element_types.len());
        let mut tys = Vec::with_capacity(element_types.len());
        for element_ty in element_types {
            let st = AirScalarType::from_b3(opcode, element_ty)?;
            tmps.push(self.alloc_tmp(st)?);
            tys.push(st);
        }
        let group = self.tuple_values.len() as u32;
        self.tuple_values.push(AirTupleValue {
            b3_value: b3_id,
            tmps,
            tys,
        });
        Ok(group)
    }

    fn ensure_def_scalar_tmp(
        &mut self,
        proc: &Procedure,
        id: ValueId,
        opcode: Opcode,
    ) -> Result<(Tmp, AirScalarType), ValueError> {
        let val = proc.get_value(id).ok_or(ValueError::OutOfRange {
            id: HandleId::Value(id),
        })?;
        let st = AirScalarType::from_b3(opcode, val.ty())?;
        self.demanded_scalars.insert(id);
        if let Some(&tmp) = self.b3_to_tmp.get(&id) {
            return Ok((tmp, st));
        }
        let tmp = self.alloc_tmp(st)?;
        self.b3_to_tmp.insert(id, tmp);
        Ok((tmp, st))
    }

    fn should_rematerialize_const(&self, proc: &Procedure, id: ValueId) -> bool {
        if !self.opts.sink_constants {
            return false;
        }
        let Some(val) = proc.get_value(id) else {
            return false;
        };
        if !matches!(
            val.opcode(),
            Opcode::Const32 | Opcode::Const64 | Opcode::ConstFloat | Opcode::ConstDouble
        ) {
            return false;
        }
        let Some(&def_block) = self.value_block_idx.get(&id) else {
            return false;
        };
        let def_op = self.value_op_idx.get(&id).copied().unwrap_or(0);
        let def_depth = self.value_loop_depth.get(&id).copied().unwrap_or(0);
        let uses = self.use_counts.get(&id).copied().unwrap_or(0);

        if def_block == self.cur_block_idx {
            return self
                .cur_last_call_idx
                .is_some_and(|call_idx| def_op < call_idx);
        }
        if self.any_abi_call {
            return true;
        }
        uses == 1 && def_depth >= self.cur_loop_depth
    }

    fn ensure_scalar_tmp(
        &mut self,
        proc: &Procedure,
        raw_id: ValueId,
        opcode: Opcode,
    ) -> Result<(Tmp, AirScalarType), ValueError> {
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        let val = proc.get_value(id).ok_or(ValueError::OutOfRange {
            id: HandleId::Value(id),
        })?;
        let st = AirScalarType::from_b3(opcode, val.ty())?;
        if self.should_rematerialize_const(proc, id) {
            if let Some(&(_, _, _, existing)) =
                self.pending_remats.iter().find(|(_, _, vid, _)| *vid == id)
            {
                return Ok((existing, st));
            }
            let tmp = self.alloc_tmp(st)?;
            let (inst, op) = match val.opcode() {
                Opcode::Const32 => (
                    AirInst::mentions([Mention::new(tmp, Role::ZDef)]),
                    AirOp::MoveImm32 {
                        dst: tmp,
                        value: val.as_const32().unwrap_or(0),
                    },
                ),
                Opcode::Const64 => (
                    AirInst::mentions([Mention::new(tmp, Role::Def)]),
                    AirOp::MoveImm64 {
                        dst: tmp,
                        value: val.as_const64().unwrap_or(0),
                    },
                ),
                Opcode::ConstFloat => (
                    AirInst::mentions([Mention::new(tmp, Role::Def)]),
                    AirOp::MoveImmF32 {
                        dst: tmp,
                        bits: val.as_const_float().unwrap_or(0.0).to_bits(),
                    },
                ),
                Opcode::ConstDouble => (
                    AirInst::mentions([Mention::new(tmp, Role::Def)]),
                    AirOp::MoveImmF64 {
                        dst: tmp,
                        bits: val.as_const_double().unwrap_or(0.0).to_bits(),
                    },
                ),
                _ => unreachable!("checked constant opcode"),
            };
            self.remat_tmp_to_b3.insert(tmp, id);
            self.pending_remats.push((inst, op, id, tmp));
            self.stats.sunk_constants += 1;
            return Ok((tmp, st));
        }
        self.demanded_scalars.insert(id);
        if let Some(&tmp) = self.b3_to_tmp.get(&id) {
            return Ok((tmp, st));
        }
        let tmp = self.alloc_tmp(st)?;
        self.b3_to_tmp.insert(id, tmp);
        Ok((tmp, st))
    }

    fn ensure_tuple_group(
        &mut self,
        proc: &Procedure,
        raw_id: ValueId,
        opcode: Opcode,
    ) -> Result<u32, ValueError> {
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        self.demanded_tuples.insert(id);
        if let Some(&group) = self.b3_to_tuple_tmps.get(&id) {
            return Ok(group);
        }
        let val = proc.get_value(id).ok_or(ValueError::OutOfRange {
            id: HandleId::Value(id),
        })?;
        if !val.ty().is_tuple() {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected tuple value in Air selection",
            });
        }
        let group = self.alloc_tuple_group(proc, id, val.ty(), opcode)?;
        self.b3_to_tuple_tmps.insert(id, group);
        Ok(group)
    }

    fn try_int_imm(
        &self,
        proc: &Procedure,
        raw_id: ValueId,
        ty: AirScalarType,
    ) -> Option<AirOperand> {
        if !self.opts.fold_immediates {
            return None;
        }
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        let val = proc.get_value(id)?;
        match (ty, val.opcode()) {
            (AirScalarType::Int32, Opcode::Const32) => val.as_const32().map(AirOperand::Imm32),
            (AirScalarType::Int64, Opcode::Const64) => {
                let v = val.as_const64()?;
                AirOperand::imm_for_int(AirScalarType::Int64, v)
            }
            _ => None,
        }
    }

    fn try_shift_imm(
        &self,
        proc: &Procedure,
        raw_id: ValueId,
        ty: AirScalarType,
    ) -> Option<AirOperand> {
        if !self.opts.fold_immediates {
            return None;
        }
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        let val = proc.get_value(id)?;
        if val.opcode() != Opcode::Const32 {
            return None;
        }
        let raw = val.as_const32()? as u32;
        let masked = match ty {
            AirScalarType::Int32 => raw & 31,
            AirScalarType::Int64 => raw & 63,
            _ => return None,
        };
        Some(AirOperand::Imm32(masked as i32))
    }

    fn select_operand_or_imm(
        &mut self,
        proc: &Procedure,
        raw_id: ValueId,
        ty: AirScalarType,
        opcode: Opcode,
    ) -> Result<AirOperand, ValueError> {
        if let Some(imm) = self.try_int_imm(proc, raw_id, ty) {
            self.stats.folded_immediates += 1;
            return Ok(imm);
        }
        let (tmp, _) = self.ensure_scalar_tmp(proc, raw_id, opcode)?;
        Ok(AirOperand::Tmp(tmp))
    }

    fn scale_for_shl(&self, proc: &Procedure, raw_id: ValueId) -> Option<(ValueId, u8)> {
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        let val = proc.get_value(id)?;
        if val.opcode() != Opcode::Shl || val.ty() != Type::Int64 || val.num_children() != 2 {
            return None;
        }
        let amt_id = resolve_identity(proc, val.child(1), self.opts.remove_redundant_ops);
        let amt_val = proc.get_value(amt_id)?;
        if amt_val.opcode() != Opcode::Const32 {
            return None;
        }
        let shift = (amt_val.as_const32()? as u32) & 63;
        if shift > 3 {
            return None;
        }
        let scale = 1u8 << shift;
        let index_id = resolve_identity(proc, val.child(0), self.opts.remove_redundant_ops);
        if proc.get_value(index_id)?.ty() != Type::Int64 {
            return None;
        }
        Some((index_id, scale))
    }

    fn select_address(
        &mut self,
        proc: &Procedure,
        raw_addr: ValueId,
        base_offset: i32,
        use_loop_depth: usize,
        opcode: Opcode,
    ) -> Result<AirAddress, ValueError> {
        if !self.opts.fold_addressing {
            let (base, _) = self.ensure_scalar_tmp(proc, raw_addr, opcode)?;
            return Ok(AirAddress::Base {
                base,
                offset: base_offset,
            });
        }

        let mut cur = resolve_identity(proc, raw_addr, self.opts.remove_redundant_ops);
        let mut offset = i64::from(base_offset);
        let mut folded = false;

        // Iteratively peel signed 32-bit constant displacements from Add/Sub chains.
        for _ in 0..MAX_ADDR_OFFSET_DEPTH {
            let Some(val) = proc.get_value(cur) else {
                break;
            };
            if val.ty() != Type::Int64 || val.num_children() != 2 {
                break;
            }
            let uses = self.use_counts.get(&cur).copied().unwrap_or(0);
            if uses > MAX_ADDR_FOLD_USES || self.demanded_scalars.contains(&cur) {
                break;
            }
            let left = resolve_identity(proc, val.child(0), self.opts.remove_redundant_ops);
            let right = resolve_identity(proc, val.child(1), self.opts.remove_redundant_ops);
            let next_step = match val.opcode() {
                Opcode::Add => {
                    if let Some(k) = proc.get_value(right).and_then(|v| v.as_const64()) {
                        offset
                            .checked_add(k)
                            .filter(|&sum| i32::try_from(sum).is_ok())
                            .map(|sum| (left, sum))
                    } else if let Some(k) = proc.get_value(left).and_then(|v| v.as_const64()) {
                        offset
                            .checked_add(k)
                            .filter(|&sum| i32::try_from(sum).is_ok())
                            .map(|sum| (right, sum))
                    } else {
                        None
                    }
                }
                Opcode::Sub => {
                    if let Some(k) = proc.get_value(right).and_then(|v| v.as_const64()) {
                        offset
                            .checked_sub(k)
                            .filter(|&sum| i32::try_from(sum).is_ok())
                            .map(|sum| (left, sum))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((next_cur, next_off)) = next_step {
                cur = next_cur;
                offset = next_off;
                folded = true;
            } else {
                break;
            }
        }

        let final_offset = offset as i32;

        // Try matching scaled indexed addressing (`base + index * scale + offset`).
        // Avoid unfolding an address hoisted out of a loop into a deeper loop body.
        let cur_uses = self.use_counts.get(&cur).copied().unwrap_or(0);
        let cur_depth = self.value_loop_depth.get(&cur).copied().unwrap_or(0);
        if cur_uses <= MAX_ADDR_FOLD_USES
            && !self.demanded_scalars.contains(&cur)
            && cur_depth >= use_loop_depth
            && let Some(val) = proc.get_value(cur)
        {
            match val.opcode() {
                Opcode::Add if val.ty() == Type::Int64 && val.num_children() == 2 => {
                    let left = resolve_identity(proc, val.child(0), self.opts.remove_redundant_ops);
                    let right =
                        resolve_identity(proc, val.child(1), self.opts.remove_redundant_ops);
                    let right_shl_ok = self.scale_for_shl(proc, right).filter(|_| {
                        self.use_counts.get(&right).copied().unwrap_or(0) <= MAX_ADDR_FOLD_USES
                            && !self.demanded_scalars.contains(&right)
                            && self.value_loop_depth.get(&right).copied().unwrap_or(0)
                                >= use_loop_depth
                    });
                    if let Some((index_id, scale)) = right_shl_ok {
                        let (base, _) = self.ensure_scalar_tmp(proc, left, opcode)?;
                        let (index, _) = self.ensure_scalar_tmp(proc, index_id, opcode)?;
                        self.stats.folded_addresses += 1;
                        return Ok(AirAddress::Index {
                            base,
                            index,
                            scale,
                            offset: final_offset,
                        });
                    }
                    let left_shl_ok = self.scale_for_shl(proc, left).filter(|_| {
                        self.use_counts.get(&left).copied().unwrap_or(0) <= MAX_ADDR_FOLD_USES
                            && !self.demanded_scalars.contains(&left)
                            && self.value_loop_depth.get(&left).copied().unwrap_or(0)
                                >= use_loop_depth
                    });
                    if let Some((index_id, scale)) = left_shl_ok {
                        let (base, _) = self.ensure_scalar_tmp(proc, right, opcode)?;
                        let (index, _) = self.ensure_scalar_tmp(proc, index_id, opcode)?;
                        self.stats.folded_addresses += 1;
                        return Ok(AirAddress::Index {
                            base,
                            index,
                            scale,
                            offset: final_offset,
                        });
                    }
                    if proc.get_value(left).is_some_and(|v| v.ty() == Type::Int64)
                        && proc.get_value(right).is_some_and(|v| v.ty() == Type::Int64)
                    {
                        let (base, _) = self.ensure_scalar_tmp(proc, left, opcode)?;
                        let (index, _) = self.ensure_scalar_tmp(proc, right, opcode)?;
                        self.stats.folded_addresses += 1;
                        return Ok(AirAddress::Index {
                            base,
                            index,
                            scale: 1,
                            offset: final_offset,
                        });
                    }
                }
                Opcode::Shl if val.ty() == Type::Int64 && val.num_children() == 2 => {
                    if let Some((index_id, 2)) = self.scale_for_shl(proc, cur) {
                        let (idx, _) = self.ensure_scalar_tmp(proc, index_id, opcode)?;
                        self.stats.folded_addresses += 1;
                        return Ok(AirAddress::Index {
                            base: idx,
                            index: idx,
                            scale: 1,
                            offset: final_offset,
                        });
                    }
                }
                _ => {}
            }
        }

        if folded {
            self.stats.folded_addresses += 1;
        }
        let (base, _) = self.ensure_scalar_tmp(proc, cur, opcode)?;
        Ok(AirAddress::Base {
            base,
            offset: final_offset,
        })
    }

    fn try_const_int_value(&self, proc: &Procedure, raw_id: ValueId) -> Option<i64> {
        let id = resolve_identity(proc, raw_id, self.opts.remove_redundant_ops);
        let val = proc.get_value(id)?;
        match val.opcode() {
            Opcode::Const32 => val.as_const32().map(i64::from),
            Opcode::Const64 => val.as_const64(),
            _ => None,
        }
    }

    fn can_fuse_condition(&self, id: ValueId, use_loop_depth: usize) -> bool {
        !self.demanded_scalars.contains(&id)
            && self.use_counts.get(&id).copied().unwrap_or(0) == 1
            && self.value_loop_depth.get(&id).copied().unwrap_or(0) >= use_loop_depth
    }

    fn select_bit_test(
        &mut self,
        proc: &Procedure,
        bitand_id: ValueId,
        invert: bool,
        opcode: Opcode,
    ) -> Result<Option<AirCondition>, ValueError> {
        let Some(val) = proc.get_value(bitand_id) else {
            return Ok(None);
        };
        if val.opcode() != Opcode::BitAnd || val.num_children() != 2 {
            return Ok(None);
        }
        let Ok(ty) = AirScalarType::from_b3(opcode, val.ty()) else {
            return Ok(None);
        };
        let width = match ty {
            AirScalarType::Int32 => AirIntWidth::W32,
            AirScalarType::Int64 => AirIntWidth::W64,
            _ => return Ok(None),
        };
        let lhs_id = val.child(0);
        let rhs_id = val.child(1);
        let (lhs, rhs) = if let Some(imm) = self.try_int_imm(proc, rhs_id, ty) {
            self.stats.folded_immediates += 1;
            let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
            (l, imm)
        } else if let Some(imm) = self.try_int_imm(proc, lhs_id, ty) {
            self.stats.folded_immediates += 1;
            let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
            (r, imm)
        } else {
            let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
            let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
            (l, AirOperand::Tmp(r))
        };
        Ok(Some(AirCondition::BitTest {
            width,
            lhs,
            rhs,
            invert,
        }))
    }

    fn select_condition(
        &mut self,
        proc: &Procedure,
        raw_cond: ValueId,
        use_loop_depth: usize,
        opcode: Opcode,
    ) -> Result<(AirCondition, bool), ValueError> {
        let cond_id = resolve_identity(proc, raw_cond, self.opts.remove_redundant_ops);
        if self.opts.fuse_branches_and_selects
            && self.can_fuse_condition(cond_id, use_loop_depth)
            && let Some(cval) = proc.get_value(cond_id)
        {
            match cval.opcode() {
                Opcode::BitAnd => {
                    if let Some(bt) = self.select_bit_test(proc, cond_id, false, opcode)? {
                        return Ok((bt, true));
                    }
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
                    let cmp_opcode = cval.opcode();
                    let lhs_id = cval.child(0);
                    let rhs_id = cval.child(1);
                    let operand_ty = AirScalarType::from_b3(opcode, proc.value(lhs_id).ty())?;

                    // Special case: `Equal(x, 0)` / `NotEqual(x, 0)` -> `NonZero` or `BitTest`.
                    if operand_ty.is_int() && matches!(cmp_opcode, Opcode::Equal | Opcode::NotEqual)
                    {
                        let invert = cmp_opcode == Opcode::Equal;
                        let width = match operand_ty {
                            AirScalarType::Int32 => AirIntWidth::W32,
                            AirScalarType::Int64 => AirIntWidth::W64,
                            _ => unreachable!(),
                        };
                        let tested_id = if self.try_const_int_value(proc, rhs_id) == Some(0) {
                            Some(resolve_identity(
                                proc,
                                lhs_id,
                                self.opts.remove_redundant_ops,
                            ))
                        } else if self.try_const_int_value(proc, lhs_id) == Some(0) {
                            Some(resolve_identity(
                                proc,
                                rhs_id,
                                self.opts.remove_redundant_ops,
                            ))
                        } else {
                            None
                        };
                        if let Some(tid) = tested_id {
                            if self.can_fuse_condition(tid, use_loop_depth)
                                && let Some(bt) = self.select_bit_test(proc, tid, invert, opcode)?
                            {
                                return Ok((bt, true));
                            }
                            let (value, _) = self.ensure_scalar_tmp(proc, tid, opcode)?;
                            return Ok((
                                AirCondition::NonZero {
                                    value,
                                    width,
                                    invert,
                                },
                                true,
                            ));
                        }
                    }

                    // General fused comparison (with immediate folding & operand swapping).
                    let (cmp_op, lhs, rhs) = if operand_ty.is_int() {
                        if let Some(imm) = self.try_int_imm(proc, rhs_id, operand_ty) {
                            self.stats.folded_immediates += 1;
                            let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            (cmp_opcode, l, imm)
                        } else if let Some(imm) = self.try_int_imm(proc, lhs_id, operand_ty) {
                            if let Some(swapped) = swap_compare_opcode(cmp_opcode) {
                                self.stats.folded_immediates += 1;
                                let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (swapped, r, imm)
                            } else {
                                let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (cmp_opcode, l, AirOperand::Tmp(r))
                            }
                        } else {
                            let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                            (cmp_opcode, l, AirOperand::Tmp(r))
                        }
                    } else {
                        let (l, _) = self.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                        let (r, _) = self.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                        (cmp_opcode, l, AirOperand::Tmp(r))
                    };
                    return Ok((
                        AirCondition::Compare {
                            op: cmp_op,
                            operand_ty,
                            lhs,
                            rhs,
                        },
                        true,
                    ));
                }
                _ => {}
            }
        }

        let (value, cond_st) = self.ensure_scalar_tmp(proc, cond_id, opcode)?;
        let width = match cond_st {
            AirScalarType::Int32 => AirIntWidth::W32,
            AirScalarType::Int64 => AirIntWidth::W64,
            _ => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "condition must be Int32 or Int64",
                });
            }
        };
        Ok((
            AirCondition::NonZero {
                value,
                width,
                invert: false,
            },
            false,
        ))
    }
}

/// Select a validated B3 [`Procedure`] into a verified [`AirSelection`],
/// bounded by `budget`, using [`AirSelectOptions::optimized()`].
pub fn select_b3_to_air(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    select_b3_to_air_with_options(proc, budget, &[], AirSelectOptions::optimized())
}

/// Select a validated B3 [`Procedure`] and lower the listed `Patchpoint`
/// values as Linux x86-64 System V scalar ABI calls using
/// [`AirSelectOptions::optimized()`].
pub fn select_b3_to_air_with_abi_calls(
    proc: &mut Procedure,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
) -> Result<AirSelection, ValueError> {
    select_b3_to_air_with_options(proc, budget, calls, AirSelectOptions::optimized())
}

/// Select a validated B3 [`Procedure`] with explicit ABI call specs and
/// [`AirSelectOptions`].
pub fn select_b3_to_air_with_options(
    proc: &mut Procedure,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
    opts: AirSelectOptions,
) -> Result<AirSelection, ValueError> {
    let plan = LoweringPlan::build(proc)?;
    select_lowering_plan_to_air_with_options(proc, &plan, budget, calls, opts)
}

/// Select a frozen [`LoweringPlan`] into a verified [`AirSelection`], checking
/// freshness against `proc` and enforcing `budget`.
pub fn select_lowering_plan_to_air(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    select_lowering_plan_to_air_with_options(proc, plan, budget, &[], AirSelectOptions::optimized())
}

/// Select a frozen [`LoweringPlan`] and lower the listed `Patchpoint` values
/// as scalar ABI calls before verifying the resulting Air code.
pub fn select_lowering_plan_to_air_with_abi_calls(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
) -> Result<AirSelection, ValueError> {
    select_lowering_plan_to_air_with_options(
        proc,
        plan,
        budget,
        calls,
        AirSelectOptions::optimized(),
    )
}

/// Select a frozen [`LoweringPlan`] with explicit ABI call specs and
/// [`AirSelectOptions`] before verifying the resulting Air code.
pub fn select_lowering_plan_to_air_with_options(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
    calls: &[AirAbiCallSpec],
    opts: AirSelectOptions,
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

    let mut ctx = SelectionCtx::new(opts);
    let mut b3_to_air_block: HashMap<BlockId, u32> = HashMap::with_capacity(lower_blocks.len());
    let mut identity_ops: Vec<(ValueId, ValueId)> = Vec::new();

    // Pass 1: validate supported opcodes, compute loop depths & use counts, and
    // pre-allocate Phi / Patchpoint groups so backedge Upsilons and tuple
    // consumers can reference them during reverse-RPO selection.
    for (block_idx, lb) in lower_blocks.iter().enumerate() {
        b3_to_air_block.insert(lb.b3_id, lb.lower_id.0);
        if lb.ops.len() > MAX_INSTS {
            return Err(ValueError::BudgetExceeded {
                pass: "select_b3_to_air_insts",
                limit: MAX_INSTS,
            });
        }
        ctx.stats.b3_ops += lb.ops.len();
        for (op_idx, op) in lb.ops.iter().enumerate() {
            tracker.tick()?;
            let opcode = op.kind.opcode();
            if abi_specs.contains_key(&op.b3_id) {
                ctx.any_abi_call = true;
            }
            ctx.value_block_idx.insert(op.b3_id, block_idx);
            ctx.value_op_idx.insert(op.b3_id, op_idx);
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

            ctx.value_loop_depth.insert(op.b3_id, lb.loop_depth);
            let b3_val = proc.value(op.b3_id);
            if opcode == Opcode::Identity && b3_val.num_children() == 1 {
                let target = resolve_identity(proc, b3_val.child(0), opts.remove_redundant_ops);
                identity_ops.push((op.b3_id, target));
            } else {
                for ci in 0..b3_val.num_children() {
                    let cid = resolve_identity(proc, b3_val.child(ci), opts.remove_redundant_ops);
                    *ctx.use_counts.entry(cid).or_insert(0) += 1;
                }
            }

            // Validate non-Void non-Tuple scalar types eagerly so BadType errors
            // remain deterministic even when dead ops are later elided.
            if op.ty != Type::Void && !op.ty.is_tuple() {
                let _ = AirScalarType::from_b3(opcode, op.ty)?;
            } else if op.ty.is_tuple() {
                let elements = proc.tuple_for_type(op.ty).ok_or(ValueError::BadType {
                    opcode,
                    detail: "tuple type is not registered in this procedure",
                })?;
                for &et in elements {
                    let _ = AirScalarType::from_b3(opcode, et)?;
                }
            }
        }
    }

    // Pre-allocate Patchpoint results and live Phi/shadow pairs. In baseline mode,
    // also pre-allocate all scalar/tuple temporaries in deterministic forward order.
    for lb in lower_blocks {
        for op in &lb.ops {
            let opcode = op.kind.opcode();
            if opcode == Opcode::Patchpoint {
                if op.ty != Type::Void {
                    let group = ctx.alloc_tuple_group(proc, op.b3_id, op.ty, opcode)?;
                    ctx.patchpoint_result_group.insert(op.b3_id, group);
                    if op.ty.is_tuple() {
                        ctx.b3_to_tuple_tmps.insert(op.b3_id, group);
                        ctx.demanded_tuples.insert(op.b3_id);
                    } else {
                        let tmp = ctx.tuple_values[group as usize].tmps[0];
                        ctx.b3_to_tmp.insert(op.b3_id, tmp);
                        ctx.demanded_scalars.insert(op.b3_id);
                    }
                }
            } else if opcode == Opcode::Phi {
                let phi_used = !opts.remove_redundant_ops
                    || ctx.use_counts.get(&op.b3_id).copied().unwrap_or(0) > 0;
                if phi_used {
                    if op.ty.is_tuple() {
                        let group = ctx.alloc_tuple_group(proc, op.b3_id, op.ty, opcode)?;
                        let shadow = ctx.alloc_tuple_group(proc, op.b3_id, op.ty, opcode)?;
                        ctx.b3_to_tuple_tmps.insert(op.b3_id, group);
                        ctx.phi_to_shadow_tuple.insert(op.b3_id, shadow);
                        ctx.demanded_tuples.insert(op.b3_id);
                    } else {
                        let st = AirScalarType::from_b3(opcode, op.ty)?;
                        let dst = ctx.alloc_tmp(st)?;
                        let shadow = ctx.alloc_tmp(st)?;
                        ctx.b3_to_tmp.insert(op.b3_id, dst);
                        ctx.phi_to_shadow_tmp.insert(op.b3_id, shadow);
                        ctx.demanded_scalars.insert(op.b3_id);
                    }
                }
            } else if !opts.remove_redundant_ops {
                if op.ty.is_tuple() {
                    let _ = ctx.ensure_tuple_group(proc, op.b3_id, opcode)?;
                } else if op.ty != Type::Void {
                    let _ = ctx.ensure_def_scalar_tmp(proc, op.b3_id, opcode)?;
                }
            }
        }
    }

    let mut air_blocks: Vec<Option<AirBlock>> = vec![None; lower_blocks.len()];
    let mut selected_blocks: Vec<Option<SelectedAirBlock>> = vec![None; lower_blocks.len()];
    let map_lower_block = |id: LowerBlockId| -> u32 { id.0 };

    // Pass 2: select in reverse RPO and reverse instruction order so every SSA
    // consumer is visited before its dominating definition, enabling exact
    // single-pass folding and dead-op elimination across blocks and loops.
    for block_idx in (0..lower_blocks.len()).rev() {
        let lb = &lower_blocks[block_idx];
        let mut rev_insts = Vec::with_capacity(lb.ops.len());
        let mut rev_ops = Vec::with_capacity(lb.ops.len());
        let mut rev_b3_values = Vec::with_capacity(lb.ops.len());
        let mut folded_jump_target: Option<u32> = None;

        // Precompute the index of the most recent ABI call strictly before each
        // op in this block so cross-call same-block constant rematerialization is O(1).
        let mut last_call_before = vec![None; lb.ops.len()];
        let mut running_call: Option<usize> = None;
        for (idx, op) in lb.ops.iter().enumerate() {
            last_call_before[idx] = running_call;
            if abi_specs.contains_key(&op.b3_id) {
                running_call = Some(idx);
            }
        }
        ctx.cur_block_idx = block_idx;
        ctx.cur_loop_depth = lb.loop_depth;

        for (op_idx, lo) in lb.ops.iter().enumerate().rev() {
            tracker.tick()?;
            ctx.cur_last_call_idx = last_call_before[op_idx];
            ctx.pending_remats.clear();
            let opcode = lo.kind.opcode();
            let b3_val = proc.value(lo.b3_id);

            if opts.remove_redundant_ops {
                match opcode {
                    Opcode::Nop => {
                        ctx.stats.removed_nops += 1;
                        continue;
                    }
                    Opcode::Identity => {
                        ctx.stats.propagated_identities += 1;
                        continue;
                    }
                    Opcode::Phi if ctx.use_counts.get(&lo.b3_id).copied().unwrap_or(0) == 0 => {
                        ctx.stats.skipped_folded_ops += 1;
                        continue;
                    }
                    Opcode::Upsilon => {
                        if let Some(phi_id) = b3_val.as_upsilon_phi()
                            && ctx.use_counts.get(&phi_id).copied().unwrap_or(0) == 0
                        {
                            ctx.stats.skipped_folded_ops += 1;
                            continue;
                        }
                    }
                    Opcode::BottomTuple if !ctx.demanded_tuples.contains(&lo.b3_id) => {
                        ctx.stats.skipped_folded_ops += 1;
                        continue;
                    }
                    _ if is_pure_skippable_scalar(opcode, lo.kind.is_chill(), lo.ty)
                        && !ctx.demanded_scalars.contains(&lo.b3_id) =>
                    {
                        ctx.stats.skipped_folded_ops += 1;
                        continue;
                    }
                    _ => {}
                }
            }

            if let Some(spec) = abi_specs.get(&lo.b3_id).copied() {
                let mut call_args = Vec::with_capacity(spec.arguments.len());
                let mut arg_ops = Vec::with_capacity(spec.arguments.len());
                let mut arg_tys = Vec::with_capacity(spec.arguments.len());
                let mut gp_arg_count = 0usize;
                for (index, &c_value) in spec.arguments.iter().enumerate() {
                    let child_id = b3_val.child(index);
                    let st = c_value_scalar_type(c_value).ok_or(ValueError::BadType {
                        opcode,
                        detail: "ABI call argument has no scalar Air type",
                    })?;
                    let is_gp_arg = matches!(c_value, CValue::Int32 | CValue::Int64);
                    let can_fold_imm = opts.fold_immediates
                        && match c_value {
                            CValue::Int32 => gp_arg_count < 6,
                            CValue::Int64 => true,
                            _ => false,
                        };
                    if let Some(imm_op) = can_fold_imm
                        .then(|| ctx.try_int_imm(proc, child_id, st))
                        .flatten()
                    {
                        let imm_i64 = match imm_op {
                            AirOperand::Imm32(v) => i64::from(v),
                            AirOperand::Imm64(v) => v,
                            AirOperand::Tmp(_) => unreachable!(),
                        };
                        ctx.stats.folded_immediates += 1;
                        arg_ops.push(imm_op);
                        arg_tys.push(st);
                        call_args.push(CCallArg::imm(c_value, imm_i64));
                    } else {
                        let (tmp, _) = ctx.ensure_scalar_tmp(proc, child_id, opcode)?;
                        arg_ops.push(AirOperand::Tmp(tmp));
                        arg_tys.push(st);
                        call_args.push(CCallArg::loc(c_value, ShuffleLoc::reg(tmp)));
                    }
                    if is_gp_arg {
                        gp_arg_count += 1;
                    }
                }

                let result_group = ctx.patchpoint_result_group.get(&lo.b3_id).copied();
                let mut destinations = Vec::new();
                match spec.result {
                    CReturn::Value(CValue::Void) => {}
                    CReturn::Value(_) => {
                        let group = result_group.ok_or(ValueError::BadType {
                            opcode,
                            detail: "ABI call result is missing its patchpoint result group",
                        })?;
                        destinations
                            .push(ShuffleLoc::reg(ctx.tuple_values[group as usize].tmps[0]));
                    }
                    CReturn::Pair(_, _) => {
                        let group = result_group.ok_or(ValueError::BadType {
                            opcode,
                            detail: "ABI call pair result is missing its result group",
                        })?;
                        let tmps = &ctx.tuple_values[group as usize].tmps;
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
                    &mut ctx.precolored_gprs,
                    &mut ctx.precolored_fprs,
                    &mut ctx.gp_tmp_widths,
                    &mut ctx.fp_tmp_widths,
                );
                let call_inst = lowering.call.inst().map_err(abi_error)?;
                for mention in &call_inst.mentions {
                    note_call_physical_tmp(
                        mention.tmp,
                        &mut ctx.precolored_gprs,
                        &mut ctx.precolored_fprs,
                        &mut ctx.gp_tmp_widths,
                        &mut ctx.fp_tmp_widths,
                    );
                }
                for &tmp in call_inst
                    .early_clobbers
                    .iter()
                    .chain(&call_inst.late_clobbers)
                {
                    note_call_physical_tmp(
                        tmp,
                        &mut ctx.precolored_gprs,
                        &mut ctx.precolored_fprs,
                        &mut ctx.gp_tmp_widths,
                        &mut ctx.fp_tmp_widths,
                    );
                }
                let argument_moves = match &lowering.arguments {
                    CCallArguments::Split { stack, registers } => stack.len() + registers.len(),
                    CCallArguments::Simultaneous { copies, immediates } => {
                        immediates.len() + copies.steps.len()
                    }
                };
                let pp_meta = b3_val
                    .as_patchpoint()
                    .ok_or(ValueError::BadPayload { opcode })?;
                let patchpoint = ctx.patchpoints.len() as u32;
                ctx.patchpoints.push(AirPatchpointValue {
                    b3_value: lo.b3_id,
                    tag: pp_meta.tag,
                    args: arg_ops,
                    arg_tys,
                    result: result_group,
                    result_is_tuple: lo.ty.is_tuple(),
                    must_execute: b3_val.must_execute(),
                    num_gp_scratch_registers: pp_meta.num_gp_scratch_registers,
                    num_fp_scratch_registers: pp_meta.num_fp_scratch_registers,
                    gp_scratches: Vec::new(),
                    fp_scratches: Vec::new(),
                    stackmap: u32::MAX,
                });
                let call = ctx.abi_calls.len() as u32;
                let call_index = lowering.preserve.len() + argument_moves;
                ctx.abi_calls.push(AirAbiCall {
                    b3_value: lo.b3_id,
                    patchpoint,
                    lowering,
                });
                for (index, inst) in generated.into_iter().enumerate().rev() {
                    tracker.tick()?;
                    rev_insts.push(inst);
                    rev_ops.push(if index == call_index {
                        AirOp::CCall { call }
                    } else {
                        AirOp::AbiMove {
                            call,
                            move_index: index as u32,
                        }
                    });
                    rev_b3_values.push(lo.b3_id);
                }
                for (remat_inst, remat_op, remat_vid, _) in ctx.pending_remats.drain(..).rev() {
                    rev_insts.push(remat_inst);
                    rev_ops.push(remat_op);
                    rev_b3_values.push(remat_vid);
                }
                continue;
            }

            let (air_inst, air_op) = match opcode {
                Opcode::Nop => (AirInst::pad(), AirOp::Nop),
                Opcode::Const32 => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let value = b3_val.as_const32().unwrap_or(0);
                    (
                        AirInst::mentions([Mention::new(dst, Role::ZDef)]),
                        AirOp::MoveImm32 { dst, value },
                    )
                }
                Opcode::Const64 => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let value = b3_val.as_const64().unwrap_or(0);
                    (
                        AirInst::mentions([Mention::new(dst, Role::Def)]),
                        AirOp::MoveImm64 { dst, value },
                    )
                }
                Opcode::ConstFloat => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let bits = b3_val.as_const_float().unwrap_or(0.0).to_bits();
                    (
                        AirInst::mentions([Mention::new(dst, Role::Def)]),
                        AirOp::MoveImmF32 { dst, bits },
                    )
                }
                Opcode::ConstDouble => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let bits = b3_val.as_const_double().unwrap_or(0.0).to_bits();
                    (
                        AirInst::mentions([Mention::new(dst, Role::Def)]),
                        AirOp::MoveImmF64 { dst, bits },
                    )
                }
                Opcode::ArgumentReg => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let reg = b3_val
                        .as_argument_reg()
                        .ok_or(ValueError::BadPayload { opcode })?;
                    if reg.index() >= GPR_COUNT {
                        return Err(ValueError::BadPayload { opcode });
                    }
                    let r_idx = u32::from(reg.index());
                    let src = Tmp::gp(r_idx);
                    ctx.precolored_gprs.insert(src, r_idx);
                    ctx.gp_tmp_widths.insert(src, 8);
                    (
                        AirInst::coalescable_move(src, dst),
                        AirOp::CopyReg { src, dst },
                    )
                }
                Opcode::FramePointer => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    (
                        AirInst::mentions([Mention::new(dst, Role::Def)]),
                        AirOp::LoadFramePointer { dst },
                    )
                }
                Opcode::Identity | Opcode::Opaque => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let (src, ty) = ctx.ensure_scalar_tmp(proc, b3_val.child(0), opcode)?;
                    (coalescable_copy(ty, src, dst), AirOp::Move { ty, src, dst })
                }
                Opcode::Depend => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let width = int_width_of(opcode, lo.ty)?;
                    let (phantom, _) = ctx.ensure_scalar_tmp(proc, b3_val.child(0), opcode)?;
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
                    let tuple = ctx.ensure_tuple_group(proc, lo.b3_id, opcode)?;
                    let group = &ctx.tuple_values[tuple as usize];
                    let mut mentions = Vec::with_capacity(group.tmps.len());
                    for (&dst, &ty) in group.tmps.iter().zip(&group.tys) {
                        mentions.push(Mention::new(dst, ty.def_role()));
                    }
                    (AirInst::mentions(mentions), AirOp::BottomTuple { tuple })
                }
                Opcode::Extract => {
                    let (dst, ty) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let tuple = ctx.ensure_tuple_group(proc, b3_val.child(0), opcode)?;
                    let index = b3_val
                        .as_extract_index()
                        .ok_or(ValueError::BadPayload { opcode })?;
                    let src = *ctx.tuple_values[tuple as usize]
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
                    if meta.num_gp_scratch_registers > MAX_PATCHPOINT_SCRATCHES
                        || meta.num_fp_scratch_registers > MAX_PATCHPOINT_SCRATCHES
                    {
                        return Err(ValueError::BudgetExceeded {
                            pass: "select_b3_to_air_patchpoint_scratches",
                            limit: usize::from(MAX_PATCHPOINT_SCRATCHES),
                        });
                    }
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
                        let (tmp, st) = ctx.ensure_scalar_tmp(proc, child_id, opcode)?;
                        args.push(AirOperand::Tmp(tmp));
                        arg_tys.push(st);
                    }
                    let mut gp_scratches =
                        Vec::with_capacity(usize::from(meta.num_gp_scratch_registers));
                    for _ in 0..meta.num_gp_scratch_registers {
                        gp_scratches.push(ctx.alloc_tmp(AirScalarType::Int64)?);
                    }
                    let mut fp_scratches =
                        Vec::with_capacity(usize::from(meta.num_fp_scratch_registers));
                    for _ in 0..meta.num_fp_scratch_registers {
                        fp_scratches.push(ctx.alloc_tmp(AirScalarType::Double)?);
                    }
                    let result = ctx.patchpoint_result_group.get(&lo.b3_id).copied();
                    let mut mentions = Vec::with_capacity(
                        args.len() + gp_scratches.len() + fp_scratches.len() + 2,
                    );
                    for &arg in &args {
                        arg.push_use(&mut mentions);
                    }
                    for &scratch in gp_scratches.iter().chain(&fp_scratches) {
                        mentions.push(Mention::new(scratch, Role::Scratch));
                    }
                    if let Some(group) = result {
                        let results = &ctx.tuple_values[group as usize];
                        for (&dst, &ty) in results.tmps.iter().zip(&results.tys) {
                            mentions.push(Mention::new(dst, ty.def_role()));
                        }
                    }
                    let patchpoint = ctx.patchpoints.len() as u32;
                    ctx.patchpoints.push(AirPatchpointValue {
                        b3_value: lo.b3_id,
                        tag: meta.tag,
                        args,
                        arg_tys,
                        result,
                        result_is_tuple: lo.ty.is_tuple(),
                        must_execute: b3_val.must_execute(),
                        num_gp_scratch_registers: meta.num_gp_scratch_registers,
                        num_fp_scratch_registers: meta.num_fp_scratch_registers,
                        gp_scratches,
                        fp_scratches,
                        stackmap: u32::MAX,
                    });
                    (
                        AirInst::mentions(mentions),
                        AirOp::Patchpoint { patchpoint },
                    )
                }
                Opcode::Phi => {
                    if lo.ty.is_tuple() {
                        let tuple = ctx.b3_to_tuple_tmps[&lo.b3_id];
                        let shadow = ctx.phi_to_shadow_tuple[&lo.b3_id];
                        let dst_tmps = ctx.tuple_values[tuple as usize].tmps.clone();
                        let shadow_tmps = ctx.tuple_values[shadow as usize].tmps.clone();
                        let tys = ctx.tuple_values[shadow as usize].tys.clone();
                        for index in (0..dst_tmps.len()).rev() {
                            tracker.tick()?;
                            let ty = tys[index];
                            let src = shadow_tmps[index];
                            let dst = dst_tmps[index];
                            rev_insts.push(coalescable_copy(ty, src, dst));
                            rev_ops.push(AirOp::TuplePhiRead {
                                ty,
                                shadow: src,
                                dst,
                            });
                            rev_b3_values.push(lo.b3_id);
                        }
                        continue;
                    } else {
                        let dst = ctx.b3_to_tmp[&lo.b3_id];
                        let shadow = ctx.phi_to_shadow_tmp[&lo.b3_id];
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
                        let tuple = ctx.ensure_tuple_group(proc, child_id, opcode)?;
                        let shadow = ctx.phi_to_shadow_tuple.get(&phi_id).copied().ok_or(
                            ValueError::OutOfRange {
                                id: HandleId::Value(phi_id),
                            },
                        )?;
                        let src_tmps = ctx.tuple_values[tuple as usize].tmps.clone();
                        let shadow_tmps = ctx.tuple_values[shadow as usize].tmps.clone();
                        let tys = ctx.tuple_values[tuple as usize].tys.clone();
                        for index in (0..src_tmps.len()).rev() {
                            tracker.tick()?;
                            let ty = tys[index];
                            let src = src_tmps[index];
                            let dst = shadow_tmps[index];
                            rev_insts.push(coalescable_copy(ty, src, dst));
                            rev_ops.push(AirOp::TupleUpsilon {
                                ty,
                                src,
                                shadow: dst,
                            });
                            rev_b3_values.push(lo.b3_id);
                        }
                        continue;
                    } else {
                        let ty = AirScalarType::from_b3(opcode, proc.value(child_id).ty())?;
                        let shadow = ctx.phi_to_shadow_tmp.get(&phi_id).copied().ok_or(
                            ValueError::OutOfRange {
                                id: HandleId::Value(phi_id),
                            },
                        )?;
                        if let Some(imm) = ctx.try_int_imm(proc, child_id, ty) {
                            ctx.stats.folded_immediates += 1;
                            (
                                AirInst::mentions([Mention::new(shadow, ty.def_role())]),
                                AirOp::UpsilonMove {
                                    ty,
                                    src: imm,
                                    shadow,
                                },
                            )
                        } else {
                            let (src, _) = ctx.ensure_scalar_tmp(proc, child_id, opcode)?;
                            (
                                coalescable_copy(ty, src, shadow),
                                AirOp::UpsilonMove {
                                    ty,
                                    src: AirOperand::Tmp(src),
                                    shadow,
                                },
                            )
                        }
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
                    let (dst, ty) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let lhs_id = b3_val.child(0);
                    let rhs_id = b3_val.child(1);
                    let (lhs, rhs) = match opcode {
                        Opcode::Add
                        | Opcode::Mul
                        | Opcode::BitAnd
                        | Opcode::BitOr
                        | Opcode::BitXor
                            if ty.is_int() =>
                        {
                            if let Some(imm) = ctx.try_int_imm(proc, rhs_id, ty) {
                                ctx.stats.folded_immediates += 1;
                                let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                (l, imm)
                            } else if let Some(imm) = ctx.try_int_imm(proc, lhs_id, ty) {
                                ctx.stats.folded_immediates += 1;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (r, imm)
                            } else {
                                let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (l, AirOperand::Tmp(r))
                            }
                        }
                        Opcode::Sub if ty.is_int() => {
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            let r = ctx.select_operand_or_imm(proc, rhs_id, ty, opcode)?;
                            (l, r)
                        }
                        Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotL | Opcode::RotR => {
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            if let Some(imm) = ctx.try_shift_imm(proc, rhs_id, ty) {
                                ctx.stats.folded_immediates += 1;
                                (l, imm)
                            } else {
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (l, AirOperand::Tmp(r))
                            }
                        }
                        _ => {
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                            (l, AirOperand::Tmp(r))
                        }
                    };
                    let mut mentions = Vec::with_capacity(3);
                    push_unique_use(&mut mentions, lhs);
                    rhs.push_use(&mut mentions);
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
                    let (dst, dst_ty) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let (src, src_ty) = ctx.ensure_scalar_tmp(proc, b3_val.child(0), opcode)?;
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
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let lhs_id = b3_val.child(0);
                    let rhs_id = b3_val.child(1);
                    let operand_ty = AirScalarType::from_b3(opcode, proc.value(lhs_id).ty())?;
                    let (cmp_op, lhs, rhs) = if operand_ty.is_int() {
                        if let Some(imm) = ctx.try_int_imm(proc, rhs_id, operand_ty) {
                            ctx.stats.folded_immediates += 1;
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            (opcode, l, imm)
                        } else if let Some(imm) = ctx.try_int_imm(proc, lhs_id, operand_ty) {
                            if let Some(swapped) = swap_compare_opcode(opcode) {
                                ctx.stats.folded_immediates += 1;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (swapped, r, imm)
                            } else {
                                let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (opcode, l, AirOperand::Tmp(r))
                            }
                        } else {
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                            (opcode, l, AirOperand::Tmp(r))
                        }
                    } else {
                        let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                        let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                        (opcode, l, AirOperand::Tmp(r))
                    };
                    let mut mentions = Vec::with_capacity(3);
                    push_unique_use(&mut mentions, lhs);
                    rhs.push_use(&mut mentions);
                    mentions.push(Mention::new(dst, Role::ZDef));
                    (
                        AirInst::mentions(mentions),
                        AirOp::Compare {
                            op: cmp_op,
                            operand_ty,
                            lhs,
                            rhs,
                            dst,
                        },
                    )
                }
                Opcode::Check => {
                    let cond_id = b3_val.child(0);
                    if opts.fuse_branches_and_selects
                        && let Some(c) = ctx.try_const_int_value(proc, cond_id)
                    {
                        ctx.stats.fused_checks += 1;
                        if c == 0 {
                            continue;
                        }
                        (
                            AirInst::pad(),
                            AirOp::CheckAlwaysExit { stackmap: u32::MAX },
                        )
                    } else {
                        let (condition, fused) =
                            ctx.select_condition(proc, cond_id, lb.loop_depth, opcode)?;
                        if fused {
                            ctx.stats.fused_checks += 1;
                        }
                        let mut mentions = Vec::with_capacity(2);
                        condition.push_uses(&mut mentions);
                        (
                            AirInst::mentions(mentions),
                            AirOp::Check {
                                condition,
                                stackmap: u32::MAX,
                            },
                        )
                    }
                }
                Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
                    let (dst, ty) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let lhs_id = b3_val.child(0);
                    let rhs_id = b3_val.child(1);
                    let (lhs, rhs) = match opcode {
                        Opcode::CheckAdd | Opcode::CheckMul => {
                            if let Some(imm) = ctx.try_int_imm(proc, rhs_id, ty) {
                                ctx.stats.folded_immediates += 1;
                                let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                (l, imm)
                            } else if let Some(imm) = ctx.try_int_imm(proc, lhs_id, ty) {
                                ctx.stats.folded_immediates += 1;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (r, imm)
                            } else {
                                let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                                let (r, _) = ctx.ensure_scalar_tmp(proc, rhs_id, opcode)?;
                                (l, AirOperand::Tmp(r))
                            }
                        }
                        Opcode::CheckSub => {
                            let (l, _) = ctx.ensure_scalar_tmp(proc, lhs_id, opcode)?;
                            let r = ctx.select_operand_or_imm(proc, rhs_id, ty, opcode)?;
                            (l, r)
                        }
                        _ => unreachable!(),
                    };
                    let mut mentions = Vec::with_capacity(3);
                    push_unique_use(&mut mentions, lhs);
                    rhs.push_use(&mut mentions);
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
                    let (dst, ty) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let cond_id = b3_val.child(0);
                    let true_id = b3_val.child(1);
                    let false_id = b3_val.child(2);
                    let same_arm = opts.fuse_branches_and_selects
                        && resolve_identity(proc, true_id, opts.remove_redundant_ops)
                            == resolve_identity(proc, false_id, opts.remove_redundant_ops);
                    let const_arm = if opts.fuse_branches_and_selects {
                        ctx.try_const_int_value(proc, cond_id)
                            .map(|c| if c != 0 { true_id } else { false_id })
                    } else {
                        None
                    };
                    if let Some(chosen_id) = if same_arm { Some(true_id) } else { const_arm } {
                        ctx.stats.fused_selects += 1;
                        match ctx.select_operand_or_imm(proc, chosen_id, ty, opcode)? {
                            AirOperand::Tmp(src) => {
                                (coalescable_copy(ty, src, dst), AirOp::Move { ty, src, dst })
                            }
                            AirOperand::Imm32(value) => (
                                AirInst::mentions([Mention::new(dst, Role::ZDef)]),
                                AirOp::MoveImm32 { dst, value },
                            ),
                            AirOperand::Imm64(value) => (
                                AirInst::mentions([Mention::new(dst, Role::Def)]),
                                AirOp::MoveImm64 { dst, value },
                            ),
                        }
                    } else {
                        let (condition, fused) =
                            ctx.select_condition(proc, cond_id, lb.loop_depth, opcode)?;
                        if fused {
                            ctx.stats.fused_selects += 1;
                        }
                        let if_true = ctx.select_operand_or_imm(proc, true_id, ty, opcode)?;
                        let if_false = ctx.select_operand_or_imm(proc, false_id, ty, opcode)?;
                        let mut mentions = Vec::with_capacity(5);
                        condition.push_uses(&mut mentions);
                        if_true.push_use(&mut mentions);
                        if_false.push_use(&mut mentions);
                        mentions.push(Mention::new(dst, ty.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Select {
                                ty,
                                condition,
                                if_true,
                                if_false,
                                dst,
                            },
                        )
                    }
                }
                Opcode::Load => {
                    let (dst, _) = ctx.ensure_def_scalar_tmp(proc, lo.b3_id, opcode)?;
                    let meta = b3_val
                        .as_memory()
                        .ok_or(ValueError::BadPayload { opcode })?;
                    let dst_ty = AirScalarType::from_b3(opcode, meta.access_type)?;
                    let addr = ctx.select_address(
                        proc,
                        b3_val.child(0),
                        meta.offset,
                        lb.loop_depth,
                        opcode,
                    )?;
                    let mut mentions = Vec::with_capacity(3);
                    addr.push_uses(&mut mentions);
                    mentions.push(Mention::new(dst, dst_ty.def_role()));
                    (AirInst::mentions(mentions), AirOp::Load { addr, meta, dst })
                }
                Opcode::Store => {
                    let meta = b3_val
                        .as_memory()
                        .ok_or(ValueError::BadPayload { opcode })?;
                    let val_ty = AirScalarType::from_b3(opcode, meta.access_type)?;
                    let value = ctx.select_operand_or_imm(proc, b3_val.child(0), val_ty, opcode)?;
                    let addr = ctx.select_address(
                        proc,
                        b3_val.child(1),
                        meta.offset,
                        lb.loop_depth,
                        opcode,
                    )?;
                    let mut mentions = Vec::with_capacity(3);
                    value.push_use(&mut mentions);
                    addr.push_uses(&mut mentions);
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
                    let cond_id = b3_val.child(0);
                    let taken = map_lower_block(lb.successors[0]);
                    let not_taken = map_lower_block(lb.successors[1]);
                    if opts.fuse_branches_and_selects && taken == not_taken {
                        ctx.stats.fused_branches += 1;
                        folded_jump_target = Some(taken);
                        (AirInst::pad(), AirOp::Jump { target: taken })
                    } else if opts.fuse_branches_and_selects
                        && let Some(c) = ctx.try_const_int_value(proc, cond_id)
                    {
                        let target = if c != 0 { taken } else { not_taken };
                        ctx.stats.fused_branches += 1;
                        folded_jump_target = Some(target);
                        (AirInst::pad(), AirOp::Jump { target })
                    } else {
                        let (condition, fused) =
                            ctx.select_condition(proc, cond_id, lb.loop_depth, opcode)?;
                        if fused {
                            ctx.stats.fused_branches += 1;
                        }
                        let mut mentions = Vec::with_capacity(2);
                        condition.push_uses(&mut mentions);
                        (
                            AirInst::mentions(mentions),
                            AirOp::Branch {
                                condition,
                                taken,
                                not_taken,
                            },
                        )
                    }
                }
                Opcode::Return => {
                    if b3_val.num_children() == 1 {
                        let (ret_tmp, ret_ty) =
                            ctx.ensure_scalar_tmp(proc, b3_val.child(0), opcode)?;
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

            rev_insts.push(air_inst);
            rev_ops.push(air_op);
            rev_b3_values.push(lo.b3_id);
            for (remat_inst, remat_op, remat_vid, _) in ctx.pending_remats.drain(..).rev() {
                rev_insts.push(remat_inst);
                rev_ops.push(remat_op);
                rev_b3_values.push(remat_vid);
            }
        }

        rev_insts.reverse();
        rev_ops.reverse();
        rev_b3_values.reverse();

        if rev_insts.len() > MAX_INSTS {
            return Err(ValueError::BudgetExceeded {
                pass: "select_b3_to_air_insts",
                limit: MAX_INSTS,
            });
        }
        ctx.stats.air_insts += rev_insts.len();

        // Air liveness rejects duplicate successor indices on a single block.
        let air_succs: Vec<u32> = if let Some(target) = folded_jump_target {
            vec![target]
        } else {
            let mut succs = Vec::with_capacity(lb.successors.len());
            for &s in &lb.successors {
                let idx = map_lower_block(s);
                if !succs.contains(&idx) {
                    succs.push(idx);
                }
            }
            succs
        };

        air_blocks[block_idx] = Some(AirBlock::new(rev_insts, air_succs));
        selected_blocks[block_idx] = Some(SelectedAirBlock {
            air_index: lb.lower_id.0,
            b3_block: lb.b3_id,
            ops: rev_ops,
            b3_values: rev_b3_values,
        });
    }

    let air_blocks: Vec<AirBlock> = air_blocks
        .into_iter()
        .map(|b| b.expect("every lowered block populated"))
        .collect();
    let mut selected_blocks: Vec<SelectedAirBlock> = selected_blocks
        .into_iter()
        .map(|b| b.expect("every selected block populated"))
        .collect();

    let code = AirCode::new(air_blocks);
    let liveness =
        air::analyze(&code, AirOptions::default()).map_err(|_| ValueError::Validation {
            block: None,
            value: None,
            detail: "selected Air code failed air::analyze verification",
        })?;

    let mut tmp_to_b3: HashMap<Tmp, ValueId> = HashMap::with_capacity(ctx.b3_to_tmp.len());
    for (&value, &tmp) in &ctx.b3_to_tmp {
        tmp_to_b3.entry(tmp).or_insert(value);
    }
    for (&phi, &shadow) in &ctx.phi_to_shadow_tmp {
        tmp_to_b3.entry(shadow).or_insert(phi);
    }
    for tuple in &ctx.tuple_values {
        for &tmp in &tuple.tmps {
            tmp_to_b3.entry(tmp).or_insert(tuple.b3_value);
        }
    }
    for (&tmp, &value) in &ctx.remat_tmp_to_b3 {
        tmp_to_b3.entry(tmp).or_insert(value);
    }

    // Preserve `tmp_of(identity_value)` lookups for copy-propagated Identity ops.
    if opts.remove_redundant_ops {
        for (id_val, target) in identity_ops {
            if let Some(&tmp) = ctx.b3_to_tmp.get(&target) {
                ctx.b3_to_tmp.entry(id_val).or_insert(tmp);
            }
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
                        | AirOp::CheckAlwaysExit { .. }
                        | AirOp::CheckedBinary { .. }
                        | AirOp::Patchpoint { .. }
                        | AirOp::CCall { .. }
                )
                .then_some(index)
            })
            .collect();
        for inst_index in pending {
            let stackmap = checked_exit_stackmap(
                proc,
                &liveness,
                block,
                inst_index,
                &tmp_to_b3,
                &ctx.gp_tmp_widths,
                &ctx.fp_tmp_widths,
            );
            let index = stackmaps.len() as u32;
            stackmaps.push(stackmap);
            match &mut block.ops[inst_index] {
                AirOp::Check { stackmap: slot, .. }
                | AirOp::CheckAlwaysExit { stackmap: slot }
                | AirOp::CheckedBinary { stackmap: slot, .. } => *slot = index,
                AirOp::Patchpoint { patchpoint } => {
                    ctx.patchpoints[*patchpoint as usize].stackmap = index;
                }
                AirOp::CCall { call } => {
                    let patchpoint = ctx.abi_calls[*call as usize].patchpoint;
                    ctx.patchpoints[patchpoint as usize].stackmap = index;
                }
                _ => unreachable!("only checked exits reserve a stackmap"),
            }
        }
    }

    ctx.stats.gp_tmps = (ctx.next_gp - u32::from(GPR_COUNT)) as usize;
    ctx.stats.fp_tmps = (ctx.next_fp - FPR_COUNT) as usize;

    Ok(AirSelection {
        proc_id: proc.id(),
        cfg_epoch: proc.cfg_epoch(),
        code,
        liveness,
        blocks: selected_blocks,
        b3_to_air_block,
        b3_to_tmp: ctx.b3_to_tmp,
        b3_to_tuple_tmps: ctx.b3_to_tuple_tmps,
        phi_to_shadow_tmp: ctx.phi_to_shadow_tmp,
        phi_to_shadow_tuple: ctx.phi_to_shadow_tuple,
        tuple_values: ctx.tuple_values,
        patchpoints: ctx.patchpoints,
        abi_calls: ctx.abi_calls,
        stackmaps,
        precolored_gprs: ctx.precolored_gprs,
        precolored_fprs: ctx.precolored_fprs,
        gp_tmp_widths: ctx.gp_tmp_widths,
        fp_tmp_widths: ctx.fp_tmp_widths,
        stats: ctx.stats,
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

fn read_operand(
    op: AirOperand,
    regs: &HashMap<Tmp, u64>,
    block: Option<BlockId>,
    value: Option<ValueId>,
    detail: &'static str,
) -> Result<u64, ValueError> {
    match op {
        AirOperand::Tmp(tmp) => regs.get(&tmp).copied().ok_or(ValueError::Validation {
            block,
            value,
            detail,
        }),
        AirOperand::Imm32(v) => Ok(u64::from(v as u32)),
        AirOperand::Imm64(v) => Ok(v as u64),
    }
}

fn eval_address_base(
    addr: AirAddress,
    regs: &HashMap<Tmp, u64>,
    block: BlockId,
    value: ValueId,
) -> Result<i64, ValueError> {
    match addr {
        AirAddress::Base { base, .. } => Ok(read_operand(
            AirOperand::Tmp(base),
            regs,
            Some(block),
            Some(value),
            "Air evaluator read uninitialized base Tmp",
        )? as i64),
        AirAddress::Index {
            base, index, scale, ..
        } => {
            let b = read_operand(
                AirOperand::Tmp(base),
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized base Tmp",
            )? as i64;
            let idx = read_operand(
                AirOperand::Tmp(index),
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized index Tmp",
            )? as i64;
            Ok(b.wrapping_add(idx.wrapping_mul(i64::from(scale))))
        }
    }
}

fn eval_compare_bits(op: Opcode, operand_ty: AirScalarType, lv: u64, rv: u64) -> bool {
    match operand_ty {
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
                Opcode::Equal => a == b,
                Opcode::NotEqual => a != b,
                Opcode::LessThan => a < b,
                Opcode::GreaterThan => a > b,
                Opcode::LessEqual => a <= b,
                Opcode::GreaterEqual => a >= b,
                Opcode::EqualOrUnordered => a == b || a.is_nan() || b.is_nan(),
                _ => false,
            }
        }
        AirScalarType::Double => {
            let a = f64::from_bits(lv);
            let b = f64::from_bits(rv);
            match op {
                Opcode::Equal => a == b,
                Opcode::NotEqual => a != b,
                Opcode::LessThan => a < b,
                Opcode::GreaterThan => a > b,
                Opcode::LessEqual => a <= b,
                Opcode::GreaterEqual => a >= b,
                Opcode::EqualOrUnordered => a == b || a.is_nan() || b.is_nan(),
                _ => false,
            }
        }
    }
}

fn eval_condition(
    condition: AirCondition,
    regs: &HashMap<Tmp, u64>,
    block: BlockId,
    value: ValueId,
) -> Result<bool, ValueError> {
    match condition {
        AirCondition::NonZero {
            value: tmp,
            width,
            invert,
        } => {
            let v = read_operand(
                AirOperand::Tmp(tmp),
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized Tmp in condition",
            )?;
            let nonzero = match width {
                AirIntWidth::W32 => (v as u32) != 0,
                AirIntWidth::W64 => v != 0,
            };
            Ok(if invert { !nonzero } else { nonzero })
        }
        AirCondition::Compare {
            op,
            operand_ty,
            lhs,
            rhs,
        } => {
            let lv = read_operand(
                AirOperand::Tmp(lhs),
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized lhs Tmp in Compare condition",
            )?;
            let rv = read_operand(
                rhs,
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized rhs Tmp in Compare condition",
            )?;
            Ok(eval_compare_bits(op, operand_ty, lv, rv))
        }
        AirCondition::BitTest {
            width,
            lhs,
            rhs,
            invert,
        } => {
            let lv = read_operand(
                AirOperand::Tmp(lhs),
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized lhs Tmp in BitTest condition",
            )?;
            let rv = read_operand(
                rhs,
                regs,
                Some(block),
                Some(value),
                "Air evaluator read uninitialized rhs Tmp in BitTest condition",
            )?;
            let nonzero = match width {
                AirIntWidth::W32 => ((lv as u32) & (rv as u32)) != 0,
                AirIntWidth::W64 => (lv & rv) != 0,
            };
            Ok(if invert { !nonzero } else { nonzero })
        }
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
        let bits = read_operand(
            arg,
            regs,
            None,
            Some(info.b3_value),
            "Air evaluator read uninitialized Tmp in patchpoint",
        )?;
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
                } => {
                    let v = read(src, &regs)?;
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(v as u32),
                        AirScalarType::Int64 | AirScalarType::Double => v,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::UpsilonMove { ty, src, shadow } => {
                    let v = read_operand(
                        src,
                        &regs,
                        Some(block.b3_block),
                        Some(b3_val),
                        "Air evaluator read uninitialized Tmp in UpsilonMove",
                    )?;
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(v as u32),
                        AirScalarType::Int64 | AirScalarType::Double => v,
                    };
                    regs.insert(shadow, masked);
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
                    let rv = read_operand(
                        rhs,
                        &regs,
                        Some(block.b3_block),
                        Some(b3_val),
                        "Air evaluator read uninitialized Tmp in Binary",
                    )?;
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
                    let rv = read_operand(
                        rhs,
                        &regs,
                        Some(block.b3_block),
                        Some(b3_val),
                        "Air evaluator read uninitialized Tmp in Compare",
                    )?;
                    let flag = eval_compare_bits(op, operand_ty, lv, rv);
                    regs.insert(dst, u64::from(u32::from(flag)));
                }
                AirOp::Check { condition, .. } => {
                    if eval_condition(condition, &regs, block.b3_block, b3_val)? {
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
                AirOp::CheckAlwaysExit { .. } => {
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
                AirOp::CheckedBinary {
                    op,
                    ty,
                    lhs,
                    rhs,
                    dst,
                    ..
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read_operand(
                        rhs,
                        &regs,
                        Some(block.b3_block),
                        Some(b3_val),
                        "Air evaluator read uninitialized Tmp in CheckedBinary",
                    )?;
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
                AirOp::TuplePhiRead {
                    ty,
                    shadow: src,
                    dst,
                }
                | AirOp::TupleUpsilon {
                    ty,
                    src,
                    shadow: dst,
                } => {
                    let value = read(src, &regs)?;
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(value as u32),
                        AirScalarType::Int64 | AirScalarType::Double => value,
                    };
                    regs.insert(dst, masked);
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
                    condition,
                    if_true,
                    if_false,
                    dst,
                } => {
                    let c = eval_condition(condition, &regs, block.b3_block, b3_val)?;
                    let chosen = if c {
                        read_operand(
                            if_true,
                            &regs,
                            Some(block.b3_block),
                            Some(b3_val),
                            "Air evaluator read uninitialized Tmp in Select",
                        )?
                    } else {
                        read_operand(
                            if_false,
                            &regs,
                            Some(block.b3_block),
                            Some(b3_val),
                            "Air evaluator read uninitialized Tmp in Select",
                        )?
                    };
                    let masked = match ty {
                        AirScalarType::Int32 | AirScalarType::Float => u64::from(chosen as u32),
                        AirScalarType::Int64 | AirScalarType::Double => chosen,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::Load { addr, meta, dst } => {
                    let base = eval_address_base(addr, &regs, block.b3_block, b3_val)?;
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, addr.offset(), size, memory.len()) {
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
                    let base = eval_address_base(addr, &regs, block.b3_block, b3_val)?;
                    let v = read_operand(
                        value,
                        &regs,
                        Some(block.b3_block),
                        Some(b3_val),
                        "Air evaluator read uninitialized Tmp in Store",
                    )?;
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, addr.offset(), size, memory.len()) {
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
                    condition,
                    taken,
                    not_taken,
                } => {
                    let is_true = eval_condition(condition, &regs, block.b3_block, b3_val)?;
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
