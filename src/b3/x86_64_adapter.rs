// SPDX-License-Identifier: BSD-3-Clause
// Original Rust adapter connecting allocated B3 Air instruction selection
// (`CompiledAir`) to the checked x86-64 Air lowering (`crate::air::x86_64`),
// without modifying the common Air allocator, x86 encoder, or VM.

//! Clean B3-to-x86-64 Air lowering adapter, bounded model parity checker, and
//! compact differential diagnostics.
//!
//! Bridges whole integer [`Procedure`] graphs compiled through B3 optimization,
//! [`super::select_b3_to_air`], and [`super::AirSelection::compile_allocated`]
//! into [`crate::air::AllocatedInst`], [`crate::air::lower_procedure`],
//! [`crate::air::encode_gpr`], and [`crate::air::Machine`].
//!
//! Supported whole-integer subset:
//! - Scalar `Int32` and `Int64` constants, `ArgumentReg`, `FramePointer`,
//!   moves, `Trunc`, `ZExt32`, `Neg`, `Add`, `Sub`, integer `Compare`
//!   (`Equal`, `NotEqual`, signed/unsigned `<, <=, >, >=`), `Select`,
//!   `Jump`, fused/unfused `Branch` (`NonZero`, integer `Compare`, register or
//!   scratch-backed `BitTest`), `Phi`/`Upsilon` moves (colored or spilled),
//!   `Return`, stack spills/reloads, and Linux x86-64 System V callee-save
//!   prologue/epilogue preservation.
//!
//! Anything outside the public `air::x86_64` GPR lowering surface
//! (floating-point ops or bank, `Mul`/`Div`/bitwise/shifts, heap
//! `Load`/`Store`/`Fence`, checked slow exits since `SlowExit` is not publicly
//! re-exported from `crate::air`, tuples, patchpoints/calls, `Oops`, reserved
//! `rsp`/`rbp` registers, or missing 2-address scratch registers) is refused
//! explicitly via [`X86LowerError`]. No executable memory is mapped or executed.

use std::collections::HashSet;

use crate::air::{
    AllocatedInst, Allocation, Bank, Condition, EncodedGpr, FramePlan, Gpr, GprError, GprInst,
    GprWidth, InstSpill, LINUX_X64_CALLEE_SAVES, Label, Machine, ModelError, Place, ProcedureError,
    ShuffleLoc, SpillMoves, Tmp, encode_gpr, gpr_from_index, lower_procedure, resolve_tmp,
};

use super::air_select::{
    AirCompileError, AirCondition, AirIntWidth, AirOp, AirOperand, AirScalarType, CompiledAir,
    eval_air_selection, select_b3_to_air,
};
use super::eval::{EvalOutcome, EvalTermination, EvalValue, eval_procedure};
use super::optimize::{PipelineConfig, optimize_procedure};
use super::procedure::Procedure;
use super::value::{BudgetTracker, Opcode, ValueError, WorkBudget};

/// Reserved x86-64 stack pointer (`rsp`) register index.
const RSP_INDEX: u32 = 4;
/// Reserved x86-64 frame pointer (`rbp`) register index.
const RBP_INDEX: u32 = 5;

/// Bounded work and emission counters collected during B3-to-x86-64 lowering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct X86AdapterCounters {
    pub work_steps: u64,
    pub work_limit: u64,
    pub blocks_lowered: usize,
    pub air_ops_lowered: usize,
    pub allocated_insts: usize,
    pub gpr_insts: usize,
    pub spill_fills_emitted: usize,
    pub spill_stores_emitted: usize,
    pub callee_save_moves: usize,
    pub phi_moves: usize,
    pub branches: usize,
    pub slow_exits: usize,
    pub encoded_bytes: usize,
}

/// Complete lowered and encoded x86-64 artifact for a whole integer B3
/// procedure, without executable memory mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X86LoweredProcedure {
    pub compiled: CompiledAir,
    pub return_type: Option<AirScalarType>,
    pub framed: bool,
    pub frame: FramePlan,
    pub allocated_insts: Vec<AllocatedInst>,
    pub gpr_insts: Vec<GprInst>,
    pub encoded: EncodedGpr,
    pub counters: X86AdapterCounters,
}

/// Explicit decline or lowering failure from the B3-to-x86-64 adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum X86LowerError {
    EmptyProcedure,
    UnsupportedBank(Bank),
    UnsupportedType(AirScalarType),
    UnsupportedOp {
        block: u32,
        inst: u32,
        detail: &'static str,
    },
    UnsupportedCondition {
        block: u32,
        inst: u32,
        detail: &'static str,
    },
    UnsupportedSpillWidth(u32),
    ReservedRegister(u32),
    MissingOperandReg {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    NoScratchForTwoAddress {
        block: u32,
        inst: u32,
        detail: &'static str,
    },
    SpillScratchClobbersLiveReg {
        block: u32,
        inst: u32,
        register: u32,
    },
    UnexpectedTerminalSpill {
        block: u32,
        inst: u32,
    },
    UnresolvedSpillSlot(Tmp),
    FrameOffsetOutOfRange(i64),
    Procedure(ProcedureError),
    Gpr(GprError),
    Compile(AirCompileError),
    B3(ValueError),
}

impl std::fmt::Display for X86LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyProcedure => write!(f, "cannot lower an empty compiled Air procedure"),
            Self::UnsupportedBank(bank) => {
                write!(f, "{bank:?} bank is outside the x86-64 integer adapter")
            }
            Self::UnsupportedType(ty) => {
                write!(
                    f,
                    "scalar type {ty:?} is outside the x86-64 integer adapter"
                )
            }
            Self::UnsupportedOp {
                block,
                inst,
                detail,
            } => write!(f, "block {block} inst {inst}: {detail}"),
            Self::UnsupportedCondition {
                block,
                inst,
                detail,
            } => write!(f, "block {block} inst {inst}: {detail}"),
            Self::UnsupportedSpillWidth(width) => {
                write!(f, "spill transfer width {width} is not 4 or 8 bytes")
            }
            Self::ReservedRegister(reg) => {
                write!(f, "reserved stack/frame register r{reg} is not allocatable")
            }
            Self::MissingOperandReg { block, inst, tmp } => {
                write!(
                    f,
                    "block {block} inst {inst}: missing physical register for {tmp}"
                )
            }
            Self::NoScratchForTwoAddress {
                block,
                inst,
                detail,
            } => write!(f, "block {block} inst {inst}: {detail}"),
            Self::SpillScratchClobbersLiveReg {
                block,
                inst,
                register,
            } => write!(
                f,
                "block {block} inst {inst}: spill scratch r{register} clobbers a live colored register"
            ),
            Self::UnexpectedTerminalSpill { block, inst } => {
                write!(
                    f,
                    "block {block} inst {inst}: terminal instruction unexpectedly defines a spill"
                )
            }
            Self::UnresolvedSpillSlot(tmp) => {
                write!(f, "spill slot for {tmp} did not resolve to a stack place")
            }
            Self::FrameOffsetOutOfRange(offset) => {
                write!(f, "frame displacement {offset} does not fit signed 32-bit")
            }
            Self::Procedure(err) => write!(f, "x86-64 procedure lowering error: {err}"),
            Self::Gpr(err) => write!(f, "x86-64 GPR encoding error: {err}"),
            Self::Compile(err) => write!(f, "Air compilation error: {err}"),
            Self::B3(err) => write!(f, "B3 error: {err}"),
        }
    }
}

impl std::error::Error for X86LowerError {}

impl From<ProcedureError> for X86LowerError {
    fn from(error: ProcedureError) -> Self {
        Self::Procedure(error)
    }
}

impl From<GprError> for X86LowerError {
    fn from(error: GprError) -> Self {
        Self::Gpr(error)
    }
}

impl From<AirCompileError> for X86LowerError {
    fn from(error: AirCompileError) -> Self {
        Self::Compile(error)
    }
}

impl From<ValueError> for X86LowerError {
    fn from(error: ValueError) -> Self {
        Self::B3(error)
    }
}

/// Typed integer value returned in `rax` by the bounded x86-64 [`Machine`] model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X86IntValue {
    I32(i32),
    I64(i64),
}

impl X86IntValue {
    fn matches_eval(self, eval: &EvalValue) -> bool {
        match (self, eval) {
            (Self::I32(a), EvalValue::I32(b)) => a == *b,
            (Self::I64(a), EvalValue::I64(b)) => a == *b,
            _ => false,
        }
    }
}

/// Result of executing a lowered x86-64 procedure on the bounded architectural
/// [`Machine`] model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X86ModelOutcome {
    Returned {
        value: Option<X86IntValue>,
        rax_raw: u64,
        rsp: u64,
        rbp: u64,
    },
    SlowExit,
}

/// Failure when running or checking a procedure on the bounded x86-64 [`Machine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum X86ModelError {
    Model(ModelError),
    DidNotReturn,
    StackPointerNotRestored {
        expected: u64,
        actual: u64,
    },
    FramePointerNotRestored {
        expected: u64,
        actual: u64,
    },
    CalleeSavedClobbered {
        reg: Gpr,
        expected: u64,
        actual: u64,
    },
    Int32UpperBitsDirty {
        rax_raw: u64,
    },
    UnsupportedReturnType(AirScalarType),
}

impl std::fmt::Display for X86ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Model(err) => write!(f, "x86-64 model execution error: {err}"),
            Self::DidNotReturn => write!(f, "x86-64 model fell off the end without returning"),
            Self::StackPointerNotRestored { expected, actual } => {
                write!(
                    f,
                    "rsp mismatch on return: expected {expected:#x}, got {actual:#x}"
                )
            }
            Self::FramePointerNotRestored { expected, actual } => {
                write!(
                    f,
                    "rbp mismatch on return: expected {expected:#x}, got {actual:#x}"
                )
            }
            Self::CalleeSavedClobbered {
                reg,
                expected,
                actual,
            } => write!(
                f,
                "callee-saved register {reg:?} clobbered: expected {expected:#x}, got {actual:#x}"
            ),
            Self::Int32UpperBitsDirty { rax_raw } => {
                write!(
                    f,
                    "Int32 return left non-zero upper 32 bits in rax: {rax_raw:#018x}"
                )
            }
            Self::UnsupportedReturnType(ty) => {
                write!(f, "cannot decode non-integer return type {ty:?} from rax")
            }
        }
    }
}

impl std::error::Error for X86ModelError {}

/// Compact summary returned when every probe passes B3 == Air == x86-64 model parity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X86ParityReport {
    pub probes_checked: usize,
    pub normal_returns: usize,
    pub slow_exits: usize,
    pub counters: X86AdapterCounters,
    pub frame_size: u32,
    pub encoded_bytes: usize,
}

/// Compact differential diagnostic emitted on any divergence between B3
/// reference evaluation, selected Air evaluation, and x86-64 model execution.
#[derive(Clone, Debug)]
pub struct X86ParityMismatch {
    pub probe_index: usize,
    pub args: Vec<i64>,
    pub stage: &'static str,
    pub detail: String,
    pub b3_outcome: Option<Box<EvalOutcome>>,
    pub air_outcome: Option<Box<EvalOutcome>>,
    pub x86_outcome: Option<Result<X86ModelOutcome, X86ModelError>>,
    pub encoded_bytes: usize,
    pub gpr_insts: usize,
}

impl std::fmt::Display for X86ParityMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "parity mismatch at probe #{} args={:?} stage={}: {} (gpr_insts={}, bytes={}, b3={:?}, air={:?}, x86={:?})",
            self.probe_index,
            self.args,
            self.stage,
            self.detail,
            self.gpr_insts,
            self.encoded_bytes,
            self.b3_outcome.as_ref().map(|o| &o.termination),
            self.air_outcome.as_ref().map(|o| &o.termination),
            self.x86_outcome,
        )
    }
}

impl std::error::Error for X86ParityMismatch {}

const fn gpr_width_of_int(width: AirIntWidth) -> GprWidth {
    match width {
        AirIntWidth::W32 => GprWidth::W32,
        AirIntWidth::W64 => GprWidth::W64,
    }
}

fn gpr_width_of_scalar(ty: AirScalarType) -> Result<GprWidth, X86LowerError> {
    match ty {
        AirScalarType::Int32 => Ok(GprWidth::W32),
        AirScalarType::Int64 => Ok(GprWidth::W64),
        AirScalarType::Float | AirScalarType::Double => Err(X86LowerError::UnsupportedType(ty)),
    }
}

fn int_cmp_condition(op: Opcode) -> Option<Condition> {
    match op {
        Opcode::Equal => Some(Condition::Equal),
        Opcode::NotEqual => Some(Condition::NotEqual),
        Opcode::LessThan => Some(Condition::Less),
        Opcode::GreaterThan => Some(Condition::Greater),
        Opcode::LessEqual => Some(Condition::LessOrEqual),
        Opcode::GreaterEqual => Some(Condition::GreaterOrEqual),
        Opcode::Below => Some(Condition::Below),
        Opcode::Above => Some(Condition::Above),
        Opcode::BelowEqual => Some(Condition::BelowOrEqual),
        Opcode::AboveEqual => Some(Condition::AboveOrEqual),
        _ => None,
    }
}

fn invert_condition(cond: Condition) -> Option<Condition> {
    match cond {
        Condition::Below => Some(Condition::AboveOrEqual),
        Condition::AboveOrEqual => Some(Condition::Below),
        Condition::Equal => Some(Condition::NotEqual),
        Condition::NotEqual => Some(Condition::Equal),
        Condition::BelowOrEqual => Some(Condition::Above),
        Condition::Above => Some(Condition::BelowOrEqual),
        Condition::Signed => Some(Condition::NotSigned),
        Condition::NotSigned => Some(Condition::Signed),
        Condition::Parity => Some(Condition::NotParity),
        Condition::NotParity => Some(Condition::Parity),
        Condition::Less => Some(Condition::GreaterOrEqual),
        Condition::GreaterOrEqual => Some(Condition::Less),
        Condition::LessOrEqual => Some(Condition::Greater),
        Condition::Greater => Some(Condition::LessOrEqual),
        Condition::Overflow => None,
    }
}

fn tick(
    tracker: &mut BudgetTracker,
    counters: &mut X86AdapterCounters,
) -> Result<(), X86LowerError> {
    counters.work_steps += 1;
    tracker.tick()?;
    Ok(())
}

fn gpr_checked(index: u32) -> Result<Gpr, X86LowerError> {
    if index == RSP_INDEX || index == RBP_INDEX {
        return Err(X86LowerError::ReservedRegister(index));
    }
    Ok(gpr_from_index(index)?)
}

fn use_gpr(inst_spill: &InstSpill, tmp: Tmp, block: u32, inst: u32) -> Result<Gpr, X86LowerError> {
    if tmp.bank != Bank::Gp {
        return Err(X86LowerError::UnsupportedBank(tmp.bank));
    }
    let reg = CompiledAir::operand_use_reg(inst_spill, tmp)
        .ok_or(X86LowerError::MissingOperandReg { block, inst, tmp })?;
    gpr_checked(reg)
}

fn def_gpr(inst_spill: &InstSpill, tmp: Tmp, block: u32, inst: u32) -> Result<Gpr, X86LowerError> {
    if tmp.bank != Bank::Gp {
        return Err(X86LowerError::UnsupportedBank(tmp.bank));
    }
    let reg = CompiledAir::operand_def_reg(inst_spill, tmp)
        .ok_or(X86LowerError::MissingOperandReg { block, inst, tmp })?;
    gpr_checked(reg)
}

fn operand_place(
    inst_spill: &InstSpill,
    operand: AirOperand,
    block: u32,
    inst: u32,
) -> Result<Place, X86LowerError> {
    match operand {
        AirOperand::Tmp(tmp) => Ok(Place::Reg(use_gpr(inst_spill, tmp, block, inst)?)),
        AirOperand::Imm32(v) => Ok(Place::Imm(i64::from(v))),
        AirOperand::Imm64(v) => Ok(Place::Imm(v)),
    }
}

fn pick_scratch(allowed_scratch_mask: u16, live_mask: u16, extra_busy: &[Gpr]) -> Option<Gpr> {
    let mut busy = live_mask;
    for &g in extra_busy {
        busy |= 1u16 << g.code();
    }
    let free = allowed_scratch_mask & !busy;
    if free == 0 {
        return None;
    }
    let reg_idx = free.trailing_zeros();
    gpr_from_index(reg_idx).ok()
}

#[derive(Clone, Copy, Debug, Default)]
struct InstColoredLiveness {
    live_in: u16,
    live_out: u16,
    def_colored: u16,
}

/// Compute exact colored GP register liveness before and after every selected
/// instruction, without dropping defs from the preceding instruction boundary.
fn compute_colored_live_masks(compiled: &CompiledAir) -> Vec<Vec<InstColoredLiveness>> {
    let code = compiled.selection.code();
    let liveness = compiled.selection.liveness();
    let mut result = Vec::with_capacity(code.blocks.len());

    for (bi, block) in code.blocks.iter().enumerate() {
        let mut info = vec![InstColoredLiveness::default(); block.insts.len()];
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
            let mut live_out = 0u16;
            for &tmp in &live {
                if let Some(reg) = compiled.allocation.gp.coloring.register(tmp)
                    && reg < 16
                {
                    live_out |= 1u16 << reg;
                }
            }

            let inst = &block.insts[ii];
            let mut def_colored = 0u16;
            for m in &inst.mentions {
                if m.tmp.bank == Bank::Gp && m.role.is_any_def() {
                    if let Some(reg) = compiled.allocation.gp.coloring.register(m.tmp)
                        && reg < 16
                    {
                        def_colored |= 1u16 << reg;
                    }
                    if !m.role.is_any_use() {
                        live.remove(&m.tmp);
                    }
                }
            }
            for m in &inst.mentions {
                if m.tmp.bank == Bank::Gp && m.role.is_any_use() {
                    live.insert(m.tmp);
                }
            }

            let mut live_in = 0u16;
            for &tmp in &live {
                if let Some(reg) = compiled.allocation.gp.coloring.register(tmp)
                    && reg < 16
                {
                    live_in |= 1u16 << reg;
                }
            }

            info[ii] = InstColoredLiveness {
                live_in,
                live_out,
                def_colored,
            };
        }
        result.push(info);
    }
    result
}

/// Verify that no `Fill` scratch clobbers a colored register live-in to this
/// instruction and no `Spill` scratch clobbers a colored register live-out
/// (excluding this instruction's own colored defs). If a scratch collides with
/// a live register (e.g., an adjacent def boundary), redirect it to a provably
/// dead palette register when one is available, or decline explicitly.
fn sanitize_inst_spill(
    inst_spill: &InstSpill,
    colored_live: InstColoredLiveness,
    allowed_scratch_mask: u16,
    block: u32,
    inst: u32,
) -> Result<Option<InstSpill>, X86LowerError> {
    let fill_forbidden = colored_live.live_in;
    let spill_forbidden = colored_live.live_out & !colored_live.def_colored;

    let has_fill_hazard = inst_spill.fills.transfers.iter().any(|tr| {
        tr.tmp.bank == Bank::Gp && tr.scratch < 16 && (fill_forbidden & (1u16 << tr.scratch)) != 0
    });
    let has_spill_hazard = inst_spill.spills.transfers.iter().any(|tr| {
        tr.tmp.bank == Bank::Gp && tr.scratch < 16 && (spill_forbidden & (1u16 << tr.scratch)) != 0
    });

    if !has_fill_hazard && !has_spill_hazard {
        return Ok(None);
    }

    let mut sanitized = inst_spill.clone();
    let mut fill_busy = colored_live.live_in;
    for op in &sanitized.operands {
        if op.tmp.bank == Bank::Gp && op.role.is_any_use() && op.register < 16 {
            fill_busy |= 1u16 << op.register;
        }
    }
    let mut spill_busy = spill_forbidden;
    for op in &sanitized.operands {
        if op.tmp.bank == Bank::Gp && op.role.is_any_def() && op.register < 16 {
            spill_busy |= 1u16 << op.register;
        }
    }

    for tr in &mut sanitized.fills.transfers {
        if tr.tmp.bank != Bank::Gp || tr.scratch >= 16 {
            continue;
        }
        if (fill_forbidden & (1u16 << tr.scratch)) == 0 {
            continue;
        }
        let is_tied = sanitized
            .spills
            .transfers
            .iter()
            .any(|s| s.tmp == tr.tmp && s.scratch == tr.scratch);
        let busy = if is_tied {
            fill_busy | spill_busy
        } else {
            fill_busy
        };
        let free = allowed_scratch_mask & !busy;
        if free == 0 {
            return Err(X86LowerError::SpillScratchClobbersLiveReg {
                block,
                inst,
                register: tr.scratch,
            });
        }
        let alt = free.trailing_zeros();
        let old = tr.scratch;
        tr.scratch = alt;
        fill_busy |= 1u16 << alt;
        if is_tied {
            spill_busy |= 1u16 << alt;
        }

        for step in &mut sanitized.fills.shuffle.steps {
            if step.src
                == (ShuffleLoc::Slot {
                    bank: Bank::Gp,
                    index: tr.slot_index,
                })
                && step.dst == ShuffleLoc::Reg(Tmp::gp(old))
            {
                step.dst = ShuffleLoc::Reg(Tmp::gp(alt));
            }
        }
        if is_tied {
            for s in &mut sanitized.spills.transfers {
                if s.tmp == tr.tmp && s.scratch == old {
                    s.scratch = alt;
                }
            }
            for step in &mut sanitized.spills.shuffle.steps {
                if step.dst
                    == (ShuffleLoc::Slot {
                        bank: Bank::Gp,
                        index: tr.slot_index,
                    })
                    && step.src == ShuffleLoc::Reg(Tmp::gp(old))
                {
                    step.src = ShuffleLoc::Reg(Tmp::gp(alt));
                }
            }
        }
        for op in &mut sanitized.operands {
            if op.spilled && op.tmp == tr.tmp && op.register == old {
                op.register = alt;
            }
        }
    }

    for tr in &mut sanitized.spills.transfers {
        if tr.tmp.bank != Bank::Gp || tr.scratch >= 16 {
            continue;
        }
        if (spill_forbidden & (1u16 << tr.scratch)) == 0 {
            continue;
        }
        let free = allowed_scratch_mask & !spill_busy;
        if free == 0 {
            return Err(X86LowerError::SpillScratchClobbersLiveReg {
                block,
                inst,
                register: tr.scratch,
            });
        }
        let alt = free.trailing_zeros();
        let old = tr.scratch;
        tr.scratch = alt;
        spill_busy |= 1u16 << alt;

        for step in &mut sanitized.spills.shuffle.steps {
            if step.dst
                == (ShuffleLoc::Slot {
                    bank: Bank::Gp,
                    index: tr.slot_index,
                })
                && step.src == ShuffleLoc::Reg(Tmp::gp(old))
            {
                step.src = ShuffleLoc::Reg(Tmp::gp(alt));
            }
        }
        for op in &mut sanitized.operands {
            if op.spilled && op.tmp == tr.tmp && op.register == old {
                op.register = alt;
            }
        }
    }

    Ok(Some(sanitized))
}

fn emit_spill_moves(
    moves: &SpillMoves,
    allocation: &Allocation,
    out: &mut Vec<AllocatedInst>,
    tracker: &mut BudgetTracker,
    counters: &mut X86AdapterCounters,
    is_fill: bool,
) -> Result<(), X86LowerError> {
    for step in &moves.shuffle.steps {
        tick(tracker, counters)?;
        if step.src.bank() != Bank::Gp {
            return Err(X86LowerError::UnsupportedBank(step.src.bank()));
        }
        if step.dst.bank() != Bank::Gp {
            return Err(X86LowerError::UnsupportedBank(step.dst.bank()));
        }
        let width = match step.width {
            4 => GprWidth::W32,
            8 => GprWidth::W64,
            other => return Err(X86LowerError::UnsupportedSpillWidth(other)),
        };
        let resolve_loc = |loc: ShuffleLoc| -> Result<Place, X86LowerError> {
            match loc {
                ShuffleLoc::Reg(tmp) => Ok(Place::Reg(gpr_checked(tmp.index)?)),
                ShuffleLoc::Slot {
                    bank: Bank::Gp,
                    index,
                } => {
                    let tmp = Tmp::gp(index);
                    let place = resolve_tmp(tmp, allocation)?;
                    match place {
                        Place::Stack { .. } => Ok(place),
                        _ => Err(X86LowerError::UnresolvedSpillSlot(tmp)),
                    }
                }
                ShuffleLoc::Slot { bank, .. } => Err(X86LowerError::UnsupportedBank(bank)),
            }
        };
        let src = resolve_loc(step.src)?;
        let dst = resolve_loc(step.dst)?;
        out.push(AllocatedInst::Move { width, dst, src });
        if is_fill {
            counters.spill_fills_emitted += 1;
        } else {
            counters.spill_stores_emitted += 1;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_two_address_add_sub(
    is_add: bool,
    width: GprWidth,
    r_dst: Gpr,
    r_lhs: Gpr,
    rhs: Place,
    allowed_scratch_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<AllocatedInst>,
) -> Result<(), X86LowerError> {
    let make_op = |dst: Gpr, src: Place| {
        if is_add {
            AllocatedInst::Add {
                width,
                dst: Place::Reg(dst),
                src,
            }
        } else {
            AllocatedInst::Sub {
                width,
                dst: Place::Reg(dst),
                src,
            }
        }
    };

    if r_dst == r_lhs {
        out.push(make_op(r_dst, rhs));
        return Ok(());
    }
    if rhs != Place::Reg(r_dst) {
        out.push(AllocatedInst::Move {
            width,
            dst: Place::Reg(r_dst),
            src: Place::Reg(r_lhs),
        });
        out.push(make_op(r_dst, rhs));
        return Ok(());
    }
    // r_dst != r_lhs AND rhs == Place::Reg(r_dst).
    if is_add {
        // Add is commutative: r_dst = r_dst + r_lhs.
        out.push(AllocatedInst::Add {
            width,
            dst: Place::Reg(r_dst),
            src: Place::Reg(r_lhs),
        });
        return Ok(());
    }
    // Non-commutative Sub where dst aliases rhs: compute r_scratch = r_lhs - r_dst; r_dst = r_scratch.
    let scratch = pick_scratch(allowed_scratch_mask, live_mask, &[r_dst, r_lhs]).ok_or(
        X86LowerError::NoScratchForTwoAddress {
            block,
            inst,
            detail: "no free scratch register to lower non-commutative 2-address Sub",
        },
    )?;
    out.push(AllocatedInst::Move {
        width,
        dst: Place::Reg(scratch),
        src: Place::Reg(r_lhs),
    });
    out.push(AllocatedInst::Sub {
        width,
        dst: Place::Reg(scratch),
        src: Place::Reg(r_dst),
    });
    out.push(AllocatedInst::Move {
        width,
        dst: Place::Reg(r_dst),
        src: Place::Reg(scratch),
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_condition(
    condition: AirCondition,
    inst_spill: &InstSpill,
    allowed_scratch_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<AllocatedInst>,
) -> Result<Condition, X86LowerError> {
    match condition {
        AirCondition::NonZero {
            value,
            width,
            invert,
        } => {
            let r = use_gpr(inst_spill, value, block, inst)?;
            out.push(AllocatedInst::Test {
                width: gpr_width_of_int(width),
                left: Place::Reg(r),
                right: Place::Reg(r),
            });
            Ok(if invert {
                Condition::Equal
            } else {
                Condition::NotEqual
            })
        }
        AirCondition::Compare {
            op,
            operand_ty,
            lhs,
            rhs,
        } => {
            if !operand_ty.is_int() {
                return Err(X86LowerError::UnsupportedCondition {
                    block,
                    inst,
                    detail: "floating-point compare condition is outside x86-64 integer adapter",
                });
            }
            let cond = int_cmp_condition(op).ok_or(X86LowerError::UnsupportedCondition {
                block,
                inst,
                detail: "comparison opcode is outside x86-64 integer adapter",
            })?;
            let width = gpr_width_of_scalar(operand_ty)?;
            let r_lhs = use_gpr(inst_spill, lhs, block, inst)?;
            let rhs_place = operand_place(inst_spill, rhs, block, inst)?;
            out.push(AllocatedInst::Cmp {
                width,
                left: Place::Reg(r_lhs),
                right: rhs_place,
            });
            Ok(cond)
        }
        AirCondition::BitTest {
            width,
            lhs,
            rhs,
            invert,
        } => {
            let gpr_w = gpr_width_of_int(width);
            let r_lhs = use_gpr(inst_spill, lhs, block, inst)?;
            let r_rhs = match rhs {
                AirOperand::Tmp(tmp) => use_gpr(inst_spill, tmp, block, inst)?,
                AirOperand::Imm32(v) => {
                    let scratch = pick_scratch(allowed_scratch_mask, live_mask, &[r_lhs]).ok_or(
                        X86LowerError::UnsupportedCondition {
                            block,
                            inst,
                            detail: "no free scratch register to materialize immediate BitTest mask",
                        },
                    )?;
                    out.push(AllocatedInst::Move {
                        width: gpr_w,
                        dst: Place::Reg(scratch),
                        src: Place::Imm(i64::from(v)),
                    });
                    scratch
                }
                AirOperand::Imm64(v) => {
                    let scratch = pick_scratch(allowed_scratch_mask, live_mask, &[r_lhs]).ok_or(
                        X86LowerError::UnsupportedCondition {
                            block,
                            inst,
                            detail: "no free scratch register to materialize immediate BitTest mask",
                        },
                    )?;
                    out.push(AllocatedInst::Move {
                        width: gpr_w,
                        dst: Place::Reg(scratch),
                        src: Place::Imm(v),
                    });
                    scratch
                }
            };
            out.push(AllocatedInst::Test {
                width: gpr_w,
                left: Place::Reg(r_lhs),
                right: Place::Reg(r_rhs),
            });
            Ok(if invert {
                Condition::Equal
            } else {
                Condition::NotEqual
            })
        }
    }
}

/// Lower an already-allocated [`CompiledAir`] whole integer procedure to
/// checked x86-64 [`AllocatedInst`], [`GprInst`], frame layout, and verified
/// [`EncodedGpr`] machine bytes with an explicit [`WorkBudget`].
pub fn lower_compiled_air_to_x86_64_with_budget(
    compiled: &CompiledAir,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    let mut tracker = budget.tracker("b3_x86_64_adapter");
    let mut counters = X86AdapterCounters {
        work_limit: budget.max_steps as u64,
        ..X86AdapterCounters::default()
    };

    if compiled.blocks.is_empty() {
        return Err(X86LowerError::EmptyProcedure);
    }
    if compiled.uses_fp_bank() {
        return Err(X86LowerError::UnsupportedBank(Bank::Fp));
    }
    for &reg in &compiled.gp_palette {
        let _ = gpr_checked(reg)?;
    }
    for &reg in compiled.selection.precolored_gprs().values() {
        let _ = gpr_checked(reg)?;
    }

    let return_type = compiled.return_scalar_type()?;
    if let Some(ty) = return_type
        && !ty.is_int()
    {
        return Err(X86LowerError::UnsupportedType(ty));
    }

    let uses_frame_pointer = compiled.blocks.iter().any(|b| {
        b.ops
            .iter()
            .any(|op| matches!(op, AirOp::LoadFramePointer { .. }))
    });
    let framed = compiled.frame.frame_size > 0
        || !compiled.callee_saves.saves.is_empty()
        || uses_frame_pointer;

    // Physical registers legal as transient internal scratches: must be in the
    // allocated GP palette, never rsp/rbp, and either caller-saved or already
    // preserved by `callee_saves`.
    let mut saved_mask = 0u16;
    for save in &compiled.callee_saves.saves {
        let g = gpr_checked(save.register)?;
        saved_mask |= 1u16 << g.code();
    }
    let mut allowed_scratch_mask = 0u16;
    for &reg in &compiled.gp_palette {
        if reg < 16 && reg != RSP_INDEX && reg != RBP_INDEX {
            let is_callee_saved = LINUX_X64_CALLEE_SAVES.contains(&reg);
            if !is_callee_saved || (saved_mask & (1u16 << reg)) != 0 {
                allowed_scratch_mask |= 1u16 << reg;
            }
        }
    }

    let live_masks = compiled.live_gp_reg_masks();
    let colored_live_masks = compute_colored_live_masks(compiled);
    let flat_bases = compiled.block_flat_bases();

    let mut allocated_insts: Vec<AllocatedInst> =
        Vec::with_capacity(compiled.metrics.compacted_insts.saturating_mul(2) + 8);
    let mut next_internal_label: u32 = compiled
        .blocks
        .iter()
        .map(|b| b.air_index.saturating_add(1))
        .max()
        .unwrap_or(0);

    // Emit callee-save stores once in the entry prologue BEFORE block 0's label
    // so a block-0 loop header can never overwrite saved caller values.
    for save in &compiled.callee_saves.saves {
        tick(&mut tracker, &mut counters)?;
        let reg = gpr_checked(save.register)?;
        let disp = i32::try_from(save.offset_from_fp)
            .map_err(|_| X86LowerError::FrameOffsetOutOfRange(save.offset_from_fp))?;
        allocated_insts.push(AllocatedInst::Move {
            width: GprWidth::W64,
            dst: Place::Stack {
                disp,
                byte_size: save.byte_size,
            },
            src: Place::Reg(reg),
        });
        counters.callee_save_moves += 1;
    }

    for (bi, block) in compiled.blocks.iter().enumerate() {
        tick(&mut tracker, &mut counters)?;
        counters.blocks_lowered += 1;
        allocated_insts.push(AllocatedInst::Label(Label(block.air_index)));
        let next_block_index = compiled.blocks.get(bi + 1).map(|b| b.air_index);

        for (op_pos, (&op, &sel_idx)) in block.ops.iter().zip(&block.selected_indices).enumerate() {
            tick(&mut tracker, &mut counters)?;
            counters.air_ops_lowered += 1;
            let op_idx = op_pos as u32;
            let flat_idx = flat_bases[block.air_index as usize] + sel_idx as usize;
            let raw_spill = &compiled.rewrite.insts[flat_idx];
            let colored_live = colored_live_masks[block.air_index as usize][sel_idx as usize];
            let sanitized_spill = sanitize_inst_spill(
                raw_spill,
                colored_live,
                allowed_scratch_mask,
                block.air_index,
                op_idx,
            )?;
            let inst_spill = sanitized_spill.as_ref().unwrap_or(raw_spill);

            let mut live_mask = live_masks[block.air_index as usize][sel_idx as usize];
            for tr in inst_spill
                .fills
                .transfers
                .iter()
                .chain(&inst_spill.spills.transfers)
            {
                if tr.tmp.bank == Bank::Gp && tr.scratch < 16 {
                    live_mask |= 1u16 << tr.scratch;
                }
            }

            // Emit spill fills before the instruction.
            emit_spill_moves(
                &inst_spill.fills,
                &compiled.allocation,
                &mut allocated_insts,
                &mut tracker,
                &mut counters,
                true,
            )?;

            let mut is_terminal = false;
            match op {
                AirOp::Nop => {}
                AirOp::MoveImm32 { dst, value } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    allocated_insts.push(AllocatedInst::Move {
                        width: GprWidth::W32,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(i64::from(value)),
                    });
                }
                AirOp::MoveImm64 { dst, value } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    allocated_insts.push(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(value),
                    });
                }
                AirOp::CopyReg { src, dst } => {
                    let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src {
                        allocated_insts.push(AllocatedInst::Move {
                            width: GprWidth::W64,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        });
                    }
                }
                AirOp::LoadFramePointer { dst } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    allocated_insts.push(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(r_dst),
                        src: Place::Reg(Gpr::Rbp),
                    });
                }
                AirOp::Move { ty, src, dst } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src || width == GprWidth::W32 {
                        allocated_insts.push(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        });
                    }
                }
                AirOp::PhiRead { ty, shadow, dst } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_src = use_gpr(inst_spill, shadow, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src || width == GprWidth::W32 {
                        allocated_insts.push(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        });
                        counters.phi_moves += 1;
                    }
                }
                AirOp::UpsilonMove { ty, src, shadow } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let src_place = operand_place(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, shadow, block.air_index, op_idx)?;
                    if src_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        allocated_insts.push(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: src_place,
                        });
                        counters.phi_moves += 1;
                    }
                }
                AirOp::Unary {
                    op: unary_op,
                    src_ty,
                    dst_ty,
                    src,
                    dst,
                } => match (unary_op, src_ty, dst_ty) {
                    (Opcode::Trunc, AirScalarType::Int64, AirScalarType::Int32)
                    | (Opcode::ZExt32, AirScalarType::Int32, AirScalarType::Int64) => {
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        allocated_insts.push(AllocatedInst::Move {
                            width: GprWidth::W32,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        });
                    }
                    (Opcode::Neg, t1, t2) if t1.is_int() && t1 == t2 => {
                        let width = gpr_width_of_scalar(t1)?;
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        if r_dst != r_src {
                            allocated_insts.push(AllocatedInst::Move {
                                width,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(0),
                            });
                            allocated_insts.push(AllocatedInst::Sub {
                                width,
                                dst: Place::Reg(r_dst),
                                src: Place::Reg(r_src),
                            });
                        } else {
                            let scratch = pick_scratch(allowed_scratch_mask, live_mask, &[r_dst])
                                .ok_or(X86LowerError::NoScratchForTwoAddress {
                                block: block.air_index,
                                inst: op_idx,
                                detail: "no free scratch register to lower in-place Neg",
                            })?;
                            allocated_insts.push(AllocatedInst::Move {
                                width,
                                dst: Place::Reg(scratch),
                                src: Place::Imm(0),
                            });
                            allocated_insts.push(AllocatedInst::Sub {
                                width,
                                dst: Place::Reg(scratch),
                                src: Place::Reg(r_src),
                            });
                            allocated_insts.push(AllocatedInst::Move {
                                width,
                                dst: Place::Reg(r_dst),
                                src: Place::Reg(scratch),
                            });
                        }
                    }
                    _ => {
                        return Err(X86LowerError::UnsupportedOp {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "unary opcode/type is outside x86-64 integer adapter",
                        });
                    }
                },
                AirOp::Binary {
                    op: bin_op @ (Opcode::Add | Opcode::Sub),
                    ty,
                    lhs,
                    rhs,
                    dst,
                    ..
                } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let rhs_place = operand_place(inst_spill, rhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    emit_two_address_add_sub(
                        bin_op == Opcode::Add,
                        width,
                        r_dst,
                        r_lhs,
                        rhs_place,
                        allowed_scratch_mask,
                        live_mask,
                        block.air_index,
                        op_idx,
                        &mut allocated_insts,
                    )?;
                }
                AirOp::Compare {
                    op: cmp_op,
                    operand_ty,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let width = gpr_width_of_scalar(operand_ty)?;
                    let cond =
                        int_cmp_condition(cmp_op).ok_or(X86LowerError::UnsupportedCondition {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "comparison opcode is outside x86-64 integer adapter",
                        })?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let rhs_place = operand_place(inst_spill, rhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    let done = Label(next_internal_label);
                    next_internal_label += 1;
                    // Cmp reads inputs before Move overwrites dst; Move leaves flags intact.
                    allocated_insts.push(AllocatedInst::Cmp {
                        width,
                        left: Place::Reg(r_lhs),
                        right: rhs_place,
                    });
                    allocated_insts.push(AllocatedInst::Move {
                        width: GprWidth::W32,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(1),
                    });
                    allocated_insts.push(AllocatedInst::Branch {
                        condition: cond,
                        target: done,
                    });
                    allocated_insts.push(AllocatedInst::Move {
                        width: GprWidth::W32,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(0),
                    });
                    allocated_insts.push(AllocatedInst::Label(done));
                    counters.branches += 1;
                }
                AirOp::Select {
                    ty,
                    condition,
                    if_true,
                    if_false,
                    dst,
                } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let taken_cond = emit_condition(
                        condition,
                        inst_spill,
                        allowed_scratch_mask,
                        live_mask,
                        block.air_index,
                        op_idx,
                        &mut allocated_insts,
                    )?;
                    let true_place = operand_place(inst_spill, if_true, block.air_index, op_idx)?;
                    let false_place = operand_place(inst_spill, if_false, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    let true_lbl = Label(next_internal_label);
                    let done_lbl = Label(next_internal_label + 1);
                    next_internal_label += 2;
                    allocated_insts.push(AllocatedInst::Branch {
                        condition: taken_cond,
                        target: true_lbl,
                    });
                    if false_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        allocated_insts.push(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: false_place,
                        });
                    }
                    allocated_insts.push(AllocatedInst::Jump { target: done_lbl });
                    allocated_insts.push(AllocatedInst::Label(true_lbl));
                    if true_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        allocated_insts.push(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: true_place,
                        });
                    }
                    allocated_insts.push(AllocatedInst::Label(done_lbl));
                    counters.branches += 2;
                }
                AirOp::Check { .. }
                | AirOp::CheckAlwaysExit { .. }
                | AirOp::CheckedBinary { .. } => {
                    return Err(X86LowerError::UnsupportedOp {
                        block: block.air_index,
                        inst: op_idx,
                        detail: "checked exits require SlowExit which is not exported by public crate::air",
                    });
                }
                AirOp::Jump { target } => {
                    is_terminal = true;
                    if !inst_spill.spills.transfers.is_empty() {
                        return Err(X86LowerError::UnexpectedTerminalSpill {
                            block: block.air_index,
                            inst: op_idx,
                        });
                    }
                    if next_block_index != Some(target) {
                        allocated_insts.push(AllocatedInst::Jump {
                            target: Label(target),
                        });
                        counters.branches += 1;
                    }
                }
                AirOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } => {
                    is_terminal = true;
                    if !inst_spill.spills.transfers.is_empty() {
                        return Err(X86LowerError::UnexpectedTerminalSpill {
                            block: block.air_index,
                            inst: op_idx,
                        });
                    }
                    if taken == not_taken {
                        if next_block_index != Some(taken) {
                            allocated_insts.push(AllocatedInst::Jump {
                                target: Label(taken),
                            });
                            counters.branches += 1;
                        }
                    } else {
                        let taken_cond = emit_condition(
                            condition,
                            inst_spill,
                            allowed_scratch_mask,
                            live_mask,
                            block.air_index,
                            op_idx,
                            &mut allocated_insts,
                        )?;
                        if next_block_index == Some(not_taken) {
                            allocated_insts.push(AllocatedInst::Branch {
                                condition: taken_cond,
                                target: Label(taken),
                            });
                            counters.branches += 1;
                        } else if next_block_index == Some(taken)
                            && let Some(inv) = invert_condition(taken_cond)
                        {
                            allocated_insts.push(AllocatedInst::Branch {
                                condition: inv,
                                target: Label(not_taken),
                            });
                            counters.branches += 1;
                        } else {
                            allocated_insts.push(AllocatedInst::Branch {
                                condition: taken_cond,
                                target: Label(taken),
                            });
                            allocated_insts.push(AllocatedInst::Jump {
                                target: Label(not_taken),
                            });
                            counters.branches += 2;
                        }
                    }
                }
                AirOp::Return { value } => {
                    is_terminal = true;
                    if !inst_spill.spills.transfers.is_empty() {
                        return Err(X86LowerError::UnexpectedTerminalSpill {
                            block: block.air_index,
                            inst: op_idx,
                        });
                    }
                    if let Some((tmp, ty)) = value {
                        let width = gpr_width_of_scalar(ty)?;
                        let r_val = use_gpr(inst_spill, tmp, block.air_index, op_idx)?;
                        if r_val != Gpr::Rax || width == GprWidth::W32 {
                            allocated_insts.push(AllocatedInst::Move {
                                width,
                                dst: Place::Reg(Gpr::Rax),
                                src: Place::Reg(r_val),
                            });
                        }
                    }
                    // Restore callee-saved registers AFTER moving return value
                    // into caller-saved Rax, then emit Return (FrameLeave + Ret).
                    for save in &compiled.callee_saves.saves {
                        tick(&mut tracker, &mut counters)?;
                        let reg = gpr_checked(save.register)?;
                        let disp = i32::try_from(save.offset_from_fp).map_err(|_| {
                            X86LowerError::FrameOffsetOutOfRange(save.offset_from_fp)
                        })?;
                        allocated_insts.push(AllocatedInst::Move {
                            width: GprWidth::W64,
                            dst: Place::Reg(reg),
                            src: Place::Stack {
                                disp,
                                byte_size: save.byte_size,
                            },
                        });
                        counters.callee_save_moves += 1;
                    }
                    allocated_insts.push(AllocatedInst::Return);
                }
                _ => {
                    return Err(X86LowerError::UnsupportedOp {
                        block: block.air_index,
                        inst: op_idx,
                        detail: "Air operation is outside the x86-64 integer GPR subset",
                    });
                }
            }

            if !is_terminal {
                emit_spill_moves(
                    &inst_spill.spills,
                    &compiled.allocation,
                    &mut allocated_insts,
                    &mut tracker,
                    &mut counters,
                    false,
                )?;
            }
        }
    }

    let frame_arg = framed.then_some(&compiled.frame);
    let gpr_insts = lower_procedure(&allocated_insts, frame_arg)?;
    let encoded = encode_gpr(&gpr_insts)?;

    counters.allocated_insts = allocated_insts.len();
    counters.gpr_insts = gpr_insts.len();
    counters.encoded_bytes = encoded.bytes.len();

    Ok(X86LoweredProcedure {
        compiled: compiled.clone(),
        return_type,
        framed,
        frame: compiled.frame.clone(),
        allocated_insts,
        gpr_insts,
        encoded,
        counters,
    })
}

/// Lower an already-allocated [`CompiledAir`] procedure with [`WorkBudget::DEFAULT`].
pub fn lower_compiled_air_to_x86_64(
    compiled: &CompiledAir,
) -> Result<X86LoweredProcedure, X86LowerError> {
    lower_compiled_air_to_x86_64_with_budget(compiled, WorkBudget::DEFAULT)
}

/// Convenience end-to-end whole-procedure pipeline: optional B3 optimization ->
/// B3-to-Air selection -> allocation/spill-rewrite/callee-save/frame-layout ->
/// checked x86-64 lowering and byte encoding.
pub fn compile_b3_to_x86_64(
    proc: &mut Procedure,
    gp_palette: &[u32],
    opt_config: Option<PipelineConfig>,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    if let Some(cfg) = opt_config {
        let _ = optimize_procedure(proc, cfg)?;
    }
    let selection = select_b3_to_air(proc, budget)?;
    let compiled = selection.compile_allocated(gp_palette, &[])?;
    lower_compiled_air_to_x86_64_with_budget(&compiled, budget)
}

/// Execute a lowered x86-64 procedure on the bounded architectural [`Machine`]
/// model with `args` mapped to GPR indices `0..args.len()` (skipping reserved
/// `rsp=4` and `rbp=5`), verifying `rsp`, `rbp`, and all Linux x86-64
/// callee-saved register preservation on return.
pub fn run_x86_64_model(
    lowered: &X86LoweredProcedure,
    args: &[i64],
) -> Result<X86ModelOutcome, X86ModelError> {
    let mut machine = Machine::default();
    let initial_rsp = machine.register(Gpr::Rsp);
    let initial_rbp = machine.register(Gpr::Rbp);

    // Seed deterministic canary patterns into callee-saved registers not supplied
    // as arguments so accidental clobbers are caught immediately.
    let mut expected_callee_saves: Vec<(Gpr, u64)> = Vec::new();
    for (idx, &val) in args.iter().enumerate() {
        if idx < 16 && idx != RSP_INDEX as usize && idx != RBP_INDEX as usize {
            machine.regs[idx] = val as u64;
        }
    }
    for (ci, &cs_idx) in LINUX_X64_CALLEE_SAVES.iter().enumerate() {
        let idx = cs_idx as usize;
        if idx >= args.len() {
            machine.regs[idx] = 0xCAFE_0000_0000_0000u64 | (ci as u64 + 1);
        }
        let gpr = Gpr::ALL[idx];
        expected_callee_saves.push((gpr, machine.register(gpr)));
    }

    match machine.execute(&lowered.gpr_insts) {
        Ok(()) => {}
        Err(ModelError::Unsupported("a slow exit")) => return Ok(X86ModelOutcome::SlowExit),
        Err(err) => return Err(X86ModelError::Model(err)),
    }

    if !machine.returned {
        return Err(X86ModelError::DidNotReturn);
    }
    let final_rsp = machine.register(Gpr::Rsp);
    if final_rsp != initial_rsp {
        return Err(X86ModelError::StackPointerNotRestored {
            expected: initial_rsp,
            actual: final_rsp,
        });
    }
    let final_rbp = machine.register(Gpr::Rbp);
    if final_rbp != initial_rbp {
        return Err(X86ModelError::FramePointerNotRestored {
            expected: initial_rbp,
            actual: final_rbp,
        });
    }
    for (gpr, expected) in expected_callee_saves {
        let actual = machine.register(gpr);
        if actual != expected {
            return Err(X86ModelError::CalleeSavedClobbered {
                reg: gpr,
                expected,
                actual,
            });
        }
    }

    let rax_raw = machine.register(Gpr::Rax);
    let value = match lowered.return_type {
        None => None,
        Some(AirScalarType::Int32) => {
            if (rax_raw >> 32) != 0 {
                return Err(X86ModelError::Int32UpperBitsDirty { rax_raw });
            }
            Some(X86IntValue::I32(rax_raw as u32 as i32))
        }
        Some(AirScalarType::Int64) => Some(X86IntValue::I64(rax_raw as i64)),
        Some(other) => return Err(X86ModelError::UnsupportedReturnType(other)),
    };

    Ok(X86ModelOutcome::Returned {
        value,
        rax_raw,
        rsp: final_rsp,
        rbp: final_rbp,
    })
}

/// Differential parity verifier comparing B3 reference evaluation
/// (`eval_procedure`), selected Air evaluation (`eval_air_selection`), and the
/// lowered x86-64 [`Machine`] model across bounded `probes`, returning compact
/// diagnostics on any mismatch.
pub fn verify_x86_64_parity(
    proc: &Procedure,
    lowered: &X86LoweredProcedure,
    probes: &[&[i64]],
    max_b3_steps: usize,
) -> Result<X86ParityReport, Box<X86ParityMismatch>> {
    let mut normal_returns = 0usize;
    let mut slow_exits = 0usize;

    for (probe_index, &args) in probes.iter().enumerate() {
        let b3_out = match eval_procedure(proc, args, max_b3_steps) {
            Ok(out) => out,
            Err(err) => {
                return Err(Box::new(X86ParityMismatch {
                    probe_index,
                    args: args.to_vec(),
                    stage: "b3_eval",
                    detail: format!("B3 reference evaluation failed: {err}"),
                    b3_outcome: None,
                    air_outcome: None,
                    x86_outcome: None,
                    encoded_bytes: lowered.encoded.bytes.len(),
                    gpr_insts: lowered.gpr_insts.len(),
                }));
            }
        };

        let air_out = match eval_air_selection(&lowered.compiled.selection, args, max_b3_steps) {
            Ok(out) => out,
            Err(err) => {
                return Err(Box::new(X86ParityMismatch {
                    probe_index,
                    args: args.to_vec(),
                    stage: "air_eval",
                    detail: format!("Air selection evaluation failed: {err}"),
                    b3_outcome: Some(Box::new(b3_out)),
                    air_outcome: None,
                    x86_outcome: None,
                    encoded_bytes: lowered.encoded.bytes.len(),
                    gpr_insts: lowered.gpr_insts.len(),
                }));
            }
        };

        if !b3_out.semantically_eq(&air_out) {
            return Err(Box::new(X86ParityMismatch {
                probe_index,
                args: args.to_vec(),
                stage: "b3_vs_air",
                detail: "B3 reference and selected Air outcomes diverged".to_string(),
                b3_outcome: Some(Box::new(b3_out)),
                air_outcome: Some(Box::new(air_out)),
                x86_outcome: None,
                encoded_bytes: lowered.encoded.bytes.len(),
                gpr_insts: lowered.gpr_insts.len(),
            }));
        }

        let x86_res = run_x86_64_model(lowered, args);
        match (&b3_out.termination, &x86_res) {
            (EvalTermination::Returned(expected), Ok(X86ModelOutcome::Returned { value, .. })) => {
                let matched = match (expected, value) {
                    (None, None) => true,
                    (Some(e), Some(v)) => v.matches_eval(e),
                    _ => false,
                };
                if !matched {
                    return Err(Box::new(X86ParityMismatch {
                        probe_index,
                        args: args.to_vec(),
                        stage: "b3_vs_x86_return",
                        detail: format!(
                            "return value mismatch: B3={expected:?} vs x86_64={value:?}"
                        ),
                        b3_outcome: Some(Box::new(b3_out)),
                        air_outcome: Some(Box::new(air_out)),
                        x86_outcome: Some(x86_res),
                        encoded_bytes: lowered.encoded.bytes.len(),
                        gpr_insts: lowered.gpr_insts.len(),
                    }));
                }
                normal_returns += 1;
            }
            (EvalTermination::SideExit { .. }, Ok(X86ModelOutcome::SlowExit)) => {
                slow_exits += 1;
            }
            _ => {
                return Err(Box::new(X86ParityMismatch {
                    probe_index,
                    args: args.to_vec(),
                    stage: "b3_vs_x86_termination",
                    detail: "termination kind mismatch between B3 and x86-64 model".to_string(),
                    b3_outcome: Some(Box::new(b3_out)),
                    air_outcome: Some(Box::new(air_out)),
                    x86_outcome: Some(x86_res),
                    encoded_bytes: lowered.encoded.bytes.len(),
                    gpr_insts: lowered.gpr_insts.len(),
                }));
            }
        }
    }

    Ok(X86ParityReport {
        probes_checked: probes.len(),
        normal_returns,
        slow_exits,
        counters: lowered.counters,
        frame_size: lowered.frame.frame_size,
        encoded_bytes: lowered.encoded.bytes.len(),
    })
}
