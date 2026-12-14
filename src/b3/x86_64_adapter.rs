// SPDX-License-Identifier: BSD-3-Clause
// Original Rust adapter connecting allocated B3 Air instruction selection
// (`CompiledAir`) to the expanded checked x86-64 Air lowering, independent
// decoder, and bounded architectural model (`crate::air::x86_64`), without
// modifying the common Air allocator, x86 encoder, or VM.

//! B3-to-x86-64 Air lowering bridge, independent decode/model parity verifier,
//! slow-exit/origin map tracker, and compact differential diagnostics.
//!
//! Bridges whole mixed-bank (`Int32`/`Int64`/`Double`) B3 [`Procedure`] graphs
//! compiled through B3 optimization, [`super::select_b3_to_air`], and
//! [`super::AirSelection::compile_allocated`] into [`crate::air::AllocatedInst`],
//! [`crate::air::lower_procedure`], [`crate::air::GprInst`],
//! [`crate::air::encode_gpr`], [`crate::air::decode_program`], and
//! [`crate::air::Machine`].
//!
//! Supported subset:
//! - Scalar `Int32` and `Int64` constants, `ArgumentReg`, `FramePointer`,
//!   moves, `Trunc`, `ZExt32`, `Neg`, `Add`, `Sub`, `Mul`, `BitAnd`, `BitOr`,
//!   `BitXor`, immediate and variable `Shl`/`SShr`/`ZShr`, trapping and chilled
//!   `Div`/`Mod`/`UDiv`/`UMod`, integer `Compare`, `Select`, `Jump`, fused and
//!   unfused `Branch` (`NonZero`, integer/double `Compare`, `BitTest`), colored
//!   and spilled `Phi`/`Upsilon` moves, checked exits (`Check`,
//!   `CheckAlwaysExit`, `CheckAdd`/`CheckSub`/`CheckMul`) with preserved
//!   [`X86SlowExitRecord`] + [`Origin`] + stackmap mappings.
//! - Scalar `Double` constants, `BitwiseCast` (`Int64 <-> Double`), `Add`,
//!   `Sub`, `Mul`, `Div`, all 7 IEEE-754 comparisons (`Equal`, `NotEqual`,
//!   `LessThan`, `GreaterThan`, `LessEqual`, `GreaterEqual`,
//!   `EqualOrUnordered`) with exact NaN/signed-zero `ucomisd` flag handling,
//!   `Select`, `Phi`/`Upsilon`, `Return` in `xmm0`, and mixed-bank GP+FP stack
//!   spills and reloads.
//! - Opt-in checked bounded fixed-offset heap `Load`/`Store` (`Int32`, `Int64`,
//!   `Double`) validated against [`CompiledHeapSummary`] and guarded at runtime
//!   with unsigned bounds checks into `SlowExit::Host("b3_heap_oob")`.
//!
//! Anything outside the checked x86-64 scalar subset (`Float` f32, sub-word or
//! indexed/fenced/unbounded heap ops, tuples, patchpoints/calls, `Oops`,
//! reserved `rsp`/`rbp` registers, or unresolvable scratch conflicts) is
//! declined explicitly via [`X86LowerError`]. No executable memory is mapped or
//! executed.

use crate::air::{
    AllocatedInst, Allocation, Bank, CCallArguments, CCallLowering, CCallMove, CCallOperand,
    CCallResults, CCallee, CPlace, CallTarget, Condition, DecodeError, DivideKind, EncodedGpr,
    FpOperand, FramePlan, Gpr, GprError, GprInst, GprOperand, GprWidth, InstSpill,
    LINUX_X64_CALLEE_SAVES, Label, MODEL_MEMORY_WINDOW, Machine, ModelError, Place, ProcedureError,
    SCALAR_CALLER_SAVES_FP, SCALAR_CALLER_SAVES_GP, ShiftCount, ShiftKind, ShuffleLoc, SlowExit,
    SpillMoves, StackAddress, Tmp, Xmm, decode_program, encode_gpr, frame_enter, frame_leave,
    gpr_from_index, lower_procedure, resolve_tmp, xmm_from_index,
};

use super::air_select::{
    AirAbiCallSpec, AirAddress, AirCompileError, AirCondition, AirIntWidth, AirOp, AirOperand,
    AirScalarType, CompiledAbiCall, CompiledAir, CompiledHeapSummary, CompiledInstLiveness,
    eval_air_selection, eval_air_selection_with_memory, select_b3_to_air,
    select_b3_to_air_with_abi_calls,
};
use super::eval::{
    EvalOutcome, EvalTermination, EvalValue, eval_procedure, eval_procedure_with_memory,
};
use super::optimize::{PipelineConfig, lower_switches_to_branches_with_budget, optimize_procedure};
use super::procedure::Procedure;
use super::value::{BudgetTracker, Opcode, Origin, Type, ValueError, ValueId, WorkBudget};

/// Reserved x86-64 stack pointer (`rsp`) register index.
const RSP_INDEX: u32 = 4;
/// Reserved x86-64 frame pointer (`rbp`) register index.
const RBP_INDEX: u32 = 5;

/// Bounded fixed-offset heap memory configuration for checked `Load`/`Store`
/// lowering. Heap addresses occupy `[0, bound_bytes)` (disjoint from the
/// negative stack frame window `[-MODEL_MEMORY_WINDOW, 0)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86HeapConfig {
    pub bound_bytes: u32,
}

impl X86HeapConfig {
    pub const fn new(bound_bytes: u32) -> Self {
        Self { bound_bytes }
    }
}

/// Configuration for the B3-to-x86-64 adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86AdapterOptions {
    /// Optional checked bounded fixed-offset heap configuration. When `None`,
    /// heap `Load`/`Store` instructions are explicitly declined.
    pub heap: Option<X86HeapConfig>,
    /// Whether to independently decode the emitted x86-64 byte stream via
    /// [`crate::air::decode_program`] during lowering to verify byte-contract
    /// round-trip validity.
    pub verify_decode: bool,
}

impl Default for X86AdapterOptions {
    fn default() -> Self {
        Self {
            heap: None,
            verify_decode: true,
        }
    }
}

/// Bounded work and emission counters collected during B3-to-x86-64 lowering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct X86AdapterCounters {
    pub work_steps: u64,
    pub work_limit: u64,
    pub blocks_lowered: usize,
    pub air_ops_lowered: usize,
    pub allocated_insts: usize,
    pub gpr_insts: usize,
    pub decoded_insts: usize,
    pub spill_fills_emitted: usize,
    pub spill_stores_emitted: usize,
    pub fp_spill_fills_emitted: usize,
    pub fp_spill_stores_emitted: usize,
    pub callee_save_moves: usize,
    pub phi_moves: usize,
    pub branches: usize,
    pub slow_exits: usize,
    pub heap_loads_lowered: usize,
    pub heap_stores_lowered: usize,
    pub abi_calls_lowered: usize,
    pub abi_moves_lowered: usize,
    pub encoded_bytes: usize,
}

/// Preserved slow-exit metadata mapping one encoded [`crate::air::SlowBranch`]
/// back to its originating B3 [`ValueId`], [`Origin`], and optional
/// [`super::CompiledStackmap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86SlowExitRecord {
    pub slow_index: usize,
    pub reason: SlowExit,
    pub air_block: u32,
    pub b3_value: ValueId,
    pub origin: Origin,
    pub stackmap_index: Option<u32>,
    pub branch_offset: usize,
    pub disp32_offset: usize,
    pub next_ip_offset: usize,
}

/// One checked scalar ABI call lowered through the allocated Air frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X86CallSite {
    /// Index into [`CompiledAir::abi_calls`] and the selected Air call table.
    pub call: u32,
    /// Index of the emitted `call` in [`X86LoweredProcedure::gpr_insts`].
    pub inst_index: usize,
    pub b3_value: ValueId,
    pub origin: Origin,
    pub stackmap_index: u32,
    pub tag: u32,
    /// Placed scalar arguments in source order.
    pub arguments: Vec<CPlace>,
    /// Placed scalar results in ABI result order.
    pub results: Vec<CPlace>,
    /// Frame-resolved outgoing stack argument addresses, in stack-slot order.
    pub call_arg_addresses: Vec<StackAddress>,
}

/// Complete lowered and encoded x86-64 artifact for a whole B3 procedure,
/// without executable memory mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X86LoweredProcedure {
    pub compiled: CompiledAir,
    pub return_type: Option<AirScalarType>,
    pub framed: bool,
    pub frame: FramePlan,
    pub heap_config: Option<X86HeapConfig>,
    pub heap_summary: CompiledHeapSummary,
    pub allocated_insts: Vec<AllocatedInst>,
    pub gpr_insts: Vec<GprInst>,
    pub encoded: EncodedGpr,
    pub slow_exit_map: Vec<X86SlowExitRecord>,
    pub call_sites: Vec<X86CallSite>,
    pub counters: X86AdapterCounters,
}

impl X86LoweredProcedure {
    /// Independently decode the emitted machine bytes back into a [`GprInst`]
    /// list using [`crate::air::decode_program`]. When unlinked slow exits are
    /// present, links a temporary copy to a trailing `ret` sentinel so every
    /// byte and branch target is decoded without mutating `self.encoded`.
    pub fn decode_emitted_bytes(&self) -> Result<Vec<GprInst>, DecodeError> {
        if self.encoded.slow_exits.is_empty() {
            return decode_program(&self.encoded.bytes);
        }
        let mut linked = self.encoded.clone();
        let sentinel_offset = linked.bytes.len();
        linked.bytes.push(0xc3); // ret sentinel for unlinked slow exits
        linked
            .link_slow_exits(sentinel_offset)
            .map_err(|_| DecodeError::BranchTarget(sentinel_offset))?;
        decode_program(&linked.bytes)
    }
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
    UnsupportedHeapAccess(&'static str),
    UnsupportedCall(&'static str),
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
        bank: Bank,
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
    Decode(DecodeError),
    Compile(AirCompileError),
    B3(ValueError),
}

impl std::fmt::Display for X86LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyProcedure => write!(f, "cannot lower an empty compiled Air procedure"),
            Self::UnsupportedBank(bank) => {
                write!(f, "{bank:?} bank is not configured for x86-64 lowering")
            }
            Self::UnsupportedType(ty) => {
                write!(f, "scalar type {ty:?} is outside the x86-64 scalar adapter")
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
            Self::UnsupportedHeapAccess(detail) => {
                write!(f, "heap memory access declined: {detail}")
            }
            Self::UnsupportedCall(detail) => write!(f, "ABI call declined: {detail}"),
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
                bank,
                register,
            } => write!(
                f,
                "block {block} inst {inst}: {bank:?} spill scratch r{register} clobbers a live colored register"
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
            Self::Decode(err) => write!(f, "x86-64 byte decode verification error: {err}"),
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

impl From<DecodeError> for X86LowerError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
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

/// Typed scalar value returned in `rax` (integer) or `xmm0` (`Double` bit
/// pattern) by the bounded x86-64 [`Machine`] model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X86IntValue {
    I32(i32),
    I64(i64),
    F64(u64),
}

impl X86IntValue {
    fn matches_eval(self, eval: &EvalValue) -> bool {
        match (self, eval) {
            (Self::I32(a), EvalValue::I32(b)) => a == *b,
            (Self::I64(a), EvalValue::I64(b)) => a == *b,
            (Self::F64(a), EvalValue::F64(b)) => {
                a == b.to_bits() || (f64::from_bits(a).is_nan() && b.is_nan())
            }
            _ => false,
        }
    }
}

/// Result of executing a lowered x86-64 procedure on the bounded architectural
/// [`Machine`] model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum X86ModelOutcome {
    Returned {
        value: Option<X86IntValue>,
        rax_raw: u64,
        xmm0_raw: u64,
        rsp: u64,
        rbp: u64,
        final_memory: Vec<u8>,
    },
    SlowExit,
}

/// Failure when running or checking a procedure on the bounded x86-64 [`Machine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum X86ModelError {
    Model(ModelError),
    Decode(DecodeError),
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
            Self::Decode(err) => write!(f, "x86-64 byte decode error: {err}"),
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
                write!(f, "cannot decode return type {ty:?} from x86-64 model")
            }
        }
    }
}

impl std::error::Error for X86ModelError {}

/// Compact summary returned when every probe passes B3 == Air == x86-64 lowered
/// == independently decoded x86-64 machine parity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct X86ParityReport {
    pub probes_checked: usize,
    pub normal_returns: usize,
    pub slow_exits: usize,
    pub decoded_checks: usize,
    pub counters: X86AdapterCounters,
    pub frame_size: u32,
    pub encoded_bytes: usize,
}

/// Compact differential diagnostic emitted on any divergence between B3
/// reference evaluation, selected Air evaluation, lowered x86-64 execution,
/// and decoded x86-64 byte execution.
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

#[derive(Clone, Copy, Debug)]
enum LowerStep {
    Alloc(AllocatedInst),
    Raw(GprInst),
}

struct PendingSlowStub {
    label: Label,
    reason: SlowExit,
    air_block: u32,
    b3_value: ValueId,
    origin: Origin,
    stackmap_index: Option<u32>,
}

/// Emit checked bounds for one scaled heap address before the actual access.
///
/// The checks are, in order: the unsigned index is at most
/// `(bound - offset - width) / scale`; `index * scale` does not overflow;
/// `index * scale + base` does not wrap; and that sum is at most
/// `bound - offset - width`. All failures branch to cold `SlowExit` stubs with
/// distinct reasons, so an index OOB, an arithmetic wrap, and an ordinary
/// base+index OOB stay distinguishable in the trap map.
#[allow(clippy::too_many_arguments)]
fn emit_indexed_heap_bounds(
    r_base: Gpr,
    r_index: Gpr,
    scale: u8,
    offset: i32,
    width_bytes: u32,
    bound_bytes: u32,
    allowed_gp_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    b3_value: ValueId,
    origin: Origin,
    next_internal_label: &mut u32,
    slow_stubs: &mut Vec<PendingSlowStub>,
    counters: &mut X86AdapterCounters,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let max_base = bound_bytes
        .checked_sub((offset as u32).saturating_add(width_bytes))
        .ok_or(X86LowerError::UnsupportedHeapAccess(
            "indexed heap offset exceeds bound_bytes",
        ))?;
    let max_index = max_base / u32::from(scale);

    let index_oob = Label(*next_internal_label);
    let overflow = Label(*next_internal_label + 1);
    let base_oob = Label(*next_internal_label + 2);
    *next_internal_label += 3;

    out.push(LowerStep::Alloc(AllocatedInst::Cmp {
        width: GprWidth::W64,
        left: Place::Reg(r_index),
        right: Place::Imm(i64::from(max_index)),
    }));
    out.push(LowerStep::Alloc(AllocatedInst::Branch {
        condition: Condition::Above,
        target: index_oob,
    }));

    let (scratch, borrowed) = pick_or_borrow_gp(allowed_gp_mask, live_mask, &[r_base, r_index])
        .ok_or(X86LowerError::NoScratchForTwoAddress {
            block,
            inst,
            detail: "no scratch register for indexed heap bounds",
        })?;
    if borrowed {
        out.push(LowerStep::Raw(GprInst::Push(scratch)));
    }
    out.push(LowerStep::Alloc(AllocatedInst::Move {
        width: GprWidth::W64,
        dst: Place::Reg(scratch),
        src: Place::Reg(r_index),
    }));
    if scale != 1 {
        out.push(LowerStep::Alloc(AllocatedInst::Mul {
            width: GprWidth::W64,
            dst: Place::Reg(scratch),
            src: Place::Imm(i64::from(scale)),
        }));
    }
    out.push(LowerStep::Alloc(AllocatedInst::Add {
        width: GprWidth::W64,
        dst: Place::Reg(scratch),
        src: Place::Reg(r_base),
    }));
    out.push(LowerStep::Alloc(AllocatedInst::Branch {
        condition: Condition::Below,
        target: overflow,
    }));
    out.push(LowerStep::Alloc(AllocatedInst::Cmp {
        width: GprWidth::W64,
        left: Place::Reg(scratch),
        right: Place::Imm(i64::from(max_base)),
    }));
    out.push(LowerStep::Alloc(AllocatedInst::Branch {
        condition: Condition::Above,
        target: base_oob,
    }));
    if borrowed {
        out.push(LowerStep::Raw(GprInst::Pop(scratch)));
    }

    for (label, reason) in [
        (index_oob, SlowExit::Host("b3_heap_index_oob")),
        (overflow, SlowExit::Host("b3_heap_index_overflow")),
        (base_oob, SlowExit::Host("b3_heap_oob")),
    ] {
        slow_stubs.push(PendingSlowStub {
            label,
            reason,
            air_block: block,
            b3_value,
            origin,
            stackmap_index: None,
        });
    }
    counters.branches += 3;
    Ok(())
}

/// Reconstruct [`CCallLowering::insts`] as one slot per selected Air
/// `AbiMove`/`CCall` instruction. `None` is the call itself.
fn build_call_sites(
    compiled: &CompiledAir,
    gpr_insts: &[GprInst],
) -> Result<Vec<X86CallSite>, X86LowerError> {
    if compiled.abi_calls.is_empty() {
        return Ok(Vec::new());
    }
    let mut call_positions = gpr_insts
        .iter()
        .enumerate()
        .filter_map(|(index, inst)| matches!(inst, GprInst::Call(_)).then_some(index));
    let mut sites = Vec::with_capacity(compiled.abi_calls.len());
    for (call_index, compiled_call) in compiled.abi_calls.iter().enumerate() {
        let inst_index = call_positions.next().ok_or(X86LowerError::UnsupportedCall(
            "compiled ABI call emitted no machine call instruction",
        ))?;
        let call = compiled.selection.abi_calls().get(call_index).ok_or(
            X86LowerError::UnsupportedCall(
                "selected ABI call table is shorter than the compiled table",
            ),
        )?;
        let patchpoint = compiled
            .selection
            .patchpoints()
            .get(compiled_call.patchpoint as usize)
            .ok_or(X86LowerError::UnsupportedCall(
                "compiled ABI call names a missing patchpoint",
            ))?;
        let stackmap = compiled
            .stackmaps
            .get(compiled_call.stackmap as usize)
            .ok_or(X86LowerError::UnsupportedCall(
                "compiled ABI call names a missing stackmap",
            ))?;
        sites.push(X86CallSite {
            call: call_index as u32,
            inst_index,
            b3_value: compiled_call.b3_value,
            origin: stackmap.origin,
            stackmap_index: compiled_call.stackmap,
            tag: patchpoint.tag,
            arguments: call.lowering.plan.args.clone(),
            results: call.lowering.plan.results.clone(),
            call_arg_addresses: compiled_call.call_arg_addresses.clone(),
        });
    }
    if call_positions.next().is_some() {
        return Err(X86LowerError::UnsupportedCall(
            "machine call instruction has no compiled ABI call record",
        ));
    }
    Ok(sites)
}

fn abi_call_move_slots(lowering: &CCallLowering) -> Vec<Option<CCallMove>> {
    let mut slots = Vec::new();
    for mov in &lowering.preserve {
        slots.push(Some(*mov));
    }
    match &lowering.arguments {
        CCallArguments::Split { stack, registers } => {
            for mov in stack.iter().chain(registers) {
                slots.push(Some(*mov));
            }
        }
        CCallArguments::Simultaneous { copies, immediates } => {
            for mov in immediates {
                slots.push(Some(*mov));
            }
            for step in &copies.steps {
                slots.push(Some(CCallMove::Copy(*step)));
            }
        }
    }
    slots.push(None);
    match &lowering.results {
        CCallResults::Sequential(steps) => {
            for step in steps {
                slots.push(Some(CCallMove::Copy(*step)));
            }
        }
        CCallResults::Simultaneous(plan) => {
            for step in &plan.steps {
                slots.push(Some(CCallMove::Copy(*step)));
            }
        }
    }
    slots
}

fn call_arg_slot(compiled_call: &CompiledAbiCall, index: u32) -> Result<(i32, u32), X86LowerError> {
    let address = compiled_call.call_arg_addresses.get(index as usize).ok_or(
        X86LowerError::UnsupportedCall("outgoing stack argument slot is missing"),
    )?;
    Ok((address.offset_from_fp, 8))
}

/// Lower one selected ABI call argument, preserve, or result move.
#[allow(clippy::too_many_arguments)]
fn emit_abi_move(
    mov: CCallMove,
    compiled_call: &CompiledAbiCall,
    inst_spill: &InstSpill,
    allowed_gp_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let move_place = |loc: ShuffleLoc,
                      width: u32,
                      is_dst: bool,
                      inst_spill: &InstSpill|
     -> Result<Place, X86LowerError> {
        match loc {
            ShuffleLoc::Reg(tmp) => match tmp.bank {
                Bank::Gp => {
                    let reg = if is_dst {
                        def_gpr(inst_spill, tmp, block, inst)?
                    } else {
                        use_gpr(inst_spill, tmp, block, inst)?
                    };
                    Ok(Place::Reg(reg))
                }
                Bank::Fp => {
                    if width != 8 {
                        return Err(X86LowerError::UnsupportedCall(
                            "only scalar Double FP call moves are supported",
                        ));
                    }
                    let reg = if is_dst {
                        def_xmm(inst_spill, tmp, block, inst)?
                    } else {
                        use_xmm(inst_spill, tmp, block, inst)?
                    };
                    Ok(Place::Xmm(reg))
                }
            },
            ShuffleLoc::Slot { bank, index } => {
                if bank == Bank::Fp && width != 8 {
                    return Err(X86LowerError::UnsupportedCall(
                        "only scalar Double FP stack call slots are supported",
                    ));
                }
                let (disp, byte_size) = call_arg_slot(compiled_call, index)?;
                Ok(Place::Stack { disp, byte_size })
            }
        }
    };

    match mov {
        CCallMove::Copy(step) => {
            let src = move_place(step.src, step.width, false, inst_spill)?;
            let dst = move_place(step.dst, step.width, true, inst_spill)?;
            match (dst, src) {
                (Place::Xmm(_), _) | (_, Place::Xmm(_)) => {
                    out.push(LowerStep::Alloc(AllocatedInst::FpMove { dst, src }));
                }
                _ => out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width: if step.width == 4 {
                        GprWidth::W32
                    } else {
                        GprWidth::W64
                    },
                    dst,
                    src,
                })),
            }
        }
        CCallMove::Immediate {
            value,
            dst,
            width,
            form,
        } => {
            if form.materialize(value, width).is_none() {
                return Err(X86LowerError::UnsupportedCall(
                    "call argument immediate does not fit its selected ABI form",
                ));
            }
            let dst = move_place(dst, width, true, inst_spill)?;
            let gpr_width = if width == 4 {
                GprWidth::W32
            } else {
                GprWidth::W64
            };
            match dst {
                Place::Reg(reg) => out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width: gpr_width,
                    dst: Place::Reg(reg),
                    src: Place::Imm(value),
                })),
                Place::Stack { disp, byte_size } => {
                    let (sc, borrowed) = pick_or_borrow_gp(allowed_gp_mask, live_mask, &[]).ok_or(
                        X86LowerError::NoScratchForTwoAddress {
                            block,
                            inst,
                            detail: "no scratch for an immediate outgoing stack argument",
                        },
                    )?;
                    if borrowed {
                        out.push(LowerStep::Raw(GprInst::Push(sc)));
                    }
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: gpr_width,
                        dst: Place::Reg(sc),
                        src: Place::Imm(value),
                    }));
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: gpr_width,
                        dst: Place::Stack { disp, byte_size },
                        src: Place::Reg(sc),
                    }));
                    if borrowed {
                        out.push(LowerStep::Raw(GprInst::Pop(sc)));
                    }
                }
                Place::Xmm(_) | Place::Imm(_) => {
                    return Err(X86LowerError::UnsupportedCall(
                        "immediate call move must target a GP register or stack slot",
                    ));
                }
            }
        }
    }
    Ok(())
}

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

fn xmm_checked(index: u32) -> Result<Xmm, X86LowerError> {
    Ok(xmm_from_index(index)?)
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

fn use_xmm(inst_spill: &InstSpill, tmp: Tmp, block: u32, inst: u32) -> Result<Xmm, X86LowerError> {
    if tmp.bank != Bank::Fp {
        return Err(X86LowerError::UnsupportedBank(tmp.bank));
    }
    let reg = CompiledAir::operand_use_reg(inst_spill, tmp)
        .ok_or(X86LowerError::MissingOperandReg { block, inst, tmp })?;
    xmm_checked(reg)
}

fn def_xmm(inst_spill: &InstSpill, tmp: Tmp, block: u32, inst: u32) -> Result<Xmm, X86LowerError> {
    if tmp.bank != Bank::Fp {
        return Err(X86LowerError::UnsupportedBank(tmp.bank));
    }
    let reg = CompiledAir::operand_def_reg(inst_spill, tmp)
        .ok_or(X86LowerError::MissingOperandReg { block, inst, tmp })?;
    xmm_checked(reg)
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

fn pick_gp_scratch(allowed_mask: u16, live_mask: u16, extra_busy: &[Gpr]) -> Option<Gpr> {
    let mut busy = live_mask;
    for &g in extra_busy {
        busy |= 1u16 << g.code();
    }
    let free = allowed_mask & !busy;
    if free == 0 {
        return None;
    }
    gpr_from_index(free.trailing_zeros()).ok()
}

fn pick_fp_scratch(allowed_mask: u16, live_mask: u16, extra_busy: &[Xmm]) -> Option<Xmm> {
    let mut busy = live_mask;
    for &x in extra_busy {
        busy |= 1u16 << x.code();
    }
    let free = allowed_mask & !busy;
    if free == 0 {
        return None;
    }
    xmm_from_index(free.trailing_zeros()).ok()
}

/// Pick any GP register (never `rsp`/`rbp` or `exclude`). Prefers a dead
/// register from `allowed_gp_scratch_mask` (returned with `needs_save = false`);
/// otherwise borrows a register from `allowed_gp_scratch_mask` (or `R11`/`Rax`)
/// with `needs_save = true` so callers preserve it via `Push`/`Pop`.
fn pick_or_borrow_gp(
    allowed_gp_scratch_mask: u16,
    live_mask: u16,
    exclude: &[Gpr],
) -> Option<(Gpr, bool)> {
    if let Some(dead) = pick_gp_scratch(allowed_gp_scratch_mask, live_mask, exclude) {
        return Some((dead, false));
    }
    let mut ex_mask = (1u16 << RSP_INDEX) | (1u16 << RBP_INDEX);
    for &g in exclude {
        ex_mask |= 1u16 << g.code();
    }
    // Prefer borrowing from allowed palette first, then caller-saved GPRs.
    let cand = allowed_gp_scratch_mask & !ex_mask;
    if cand != 0 {
        return gpr_from_index(cand.trailing_zeros())
            .ok()
            .map(|g| (g, true));
    }
    const CALLER_SAVED_MASK: u16 = (1 << 0)
        | (1 << 1)
        | (1 << 2)
        | (1 << 6)
        | (1 << 7)
        | (1 << 8)
        | (1 << 9)
        | (1 << 10)
        | (1 << 11);
    let fallback = CALLER_SAVED_MASK & !ex_mask;
    if fallback != 0 {
        return gpr_from_index(fallback.trailing_zeros())
            .ok()
            .map(|g| (g, true));
    }
    None
}

/// Verify that no `Fill` scratch clobbers a colored register live-in to this
/// instruction and no `Spill` scratch clobbers a colored register live-out
/// (excluding this instruction's own colored defs) across BOTH GP and FP banks.
/// Redirects colliding scratches to a provably dead palette register when
/// available, or declines explicitly.
fn sanitize_inst_spill(
    inst_spill: &InstSpill,
    colored_live: CompiledInstLiveness,
    allowed_gp_mask: u16,
    allowed_fp_mask: u16,
    block: u32,
    inst: u32,
) -> Result<Option<InstSpill>, X86LowerError> {
    let gp_fill_forb = colored_live.gp_live_in;
    let gp_spill_forb = colored_live.gp_live_out & !colored_live.gp_def_colored;
    let fp_fill_forb = colored_live.fp_live_in;
    let fp_spill_forb = colored_live.fp_live_out & !colored_live.fp_def_colored;

    let fill_forb = |bank: Bank| match bank {
        Bank::Gp => gp_fill_forb,
        Bank::Fp => fp_fill_forb,
    };
    let spill_forb = |bank: Bank| match bank {
        Bank::Gp => gp_spill_forb,
        Bank::Fp => fp_spill_forb,
    };
    let allowed = |bank: Bank| match bank {
        Bank::Gp => allowed_gp_mask,
        Bank::Fp => allowed_fp_mask,
    };

    let has_fill_hazard = inst_spill
        .fills
        .transfers
        .iter()
        .any(|tr| tr.scratch < 16 && (fill_forb(tr.tmp.bank) & (1u16 << tr.scratch)) != 0);
    let has_spill_hazard = inst_spill
        .spills
        .transfers
        .iter()
        .any(|tr| tr.scratch < 16 && (spill_forb(tr.tmp.bank) & (1u16 << tr.scratch)) != 0);

    if !has_fill_hazard && !has_spill_hazard {
        return Ok(None);
    }

    let mut sanitized = inst_spill.clone();
    let mut gp_fill_busy = gp_fill_forb;
    let mut fp_fill_busy = fp_fill_forb;
    let mut gp_spill_busy = gp_spill_forb;
    let mut fp_spill_busy = fp_spill_forb;

    for op in &sanitized.operands {
        if op.register >= 16 {
            continue;
        }
        let bit = 1u16 << op.register;
        match op.tmp.bank {
            Bank::Gp => {
                if op.role.is_any_use() {
                    gp_fill_busy |= bit;
                }
                if op.role.is_any_def() {
                    gp_spill_busy |= bit;
                }
            }
            Bank::Fp => {
                if op.role.is_any_use() {
                    fp_fill_busy |= bit;
                }
                if op.role.is_any_def() {
                    fp_spill_busy |= bit;
                }
            }
        }
    }

    for tr in &mut sanitized.fills.transfers {
        let bank = tr.tmp.bank;
        if tr.scratch >= 16 || (fill_forb(bank) & (1u16 << tr.scratch)) == 0 {
            continue;
        }
        let is_tied = sanitized
            .spills
            .transfers
            .iter()
            .any(|s| s.tmp == tr.tmp && s.scratch == tr.scratch);
        let busy = match bank {
            Bank::Gp => {
                if is_tied {
                    gp_fill_busy | gp_spill_busy
                } else {
                    gp_fill_busy
                }
            }
            Bank::Fp => {
                if is_tied {
                    fp_fill_busy | fp_spill_busy
                } else {
                    fp_fill_busy
                }
            }
        };
        let free = allowed(bank) & !busy;
        if free == 0 {
            return Err(X86LowerError::SpillScratchClobbersLiveReg {
                block,
                inst,
                bank,
                register: tr.scratch,
            });
        }
        let alt = free.trailing_zeros();
        let old = tr.scratch;
        tr.scratch = alt;
        let bit = 1u16 << alt;
        match bank {
            Bank::Gp => {
                gp_fill_busy |= bit;
                if is_tied {
                    gp_spill_busy |= bit;
                }
            }
            Bank::Fp => {
                fp_fill_busy |= bit;
                if is_tied {
                    fp_spill_busy |= bit;
                }
            }
        }

        let old_reg_tmp = Tmp { bank, index: old };
        let alt_reg_tmp = Tmp { bank, index: alt };
        for step in &mut sanitized.fills.shuffle.steps {
            if step.src
                == (ShuffleLoc::Slot {
                    bank,
                    index: tr.slot_index,
                })
                && step.dst == ShuffleLoc::Reg(old_reg_tmp)
            {
                step.dst = ShuffleLoc::Reg(alt_reg_tmp);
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
                        bank,
                        index: tr.slot_index,
                    })
                    && step.src == ShuffleLoc::Reg(old_reg_tmp)
                {
                    step.src = ShuffleLoc::Reg(alt_reg_tmp);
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
        let bank = tr.tmp.bank;
        if tr.scratch >= 16 || (spill_forb(bank) & (1u16 << tr.scratch)) == 0 {
            continue;
        }
        let busy = match bank {
            Bank::Gp => gp_spill_busy,
            Bank::Fp => fp_spill_busy,
        };
        let free = allowed(bank) & !busy;
        if free == 0 {
            return Err(X86LowerError::SpillScratchClobbersLiveReg {
                block,
                inst,
                bank,
                register: tr.scratch,
            });
        }
        let alt = free.trailing_zeros();
        let old = tr.scratch;
        tr.scratch = alt;
        match bank {
            Bank::Gp => gp_spill_busy |= 1u16 << alt,
            Bank::Fp => fp_spill_busy |= 1u16 << alt,
        }

        let old_reg_tmp = Tmp { bank, index: old };
        let alt_reg_tmp = Tmp { bank, index: alt };
        for step in &mut sanitized.spills.shuffle.steps {
            if step.dst
                == (ShuffleLoc::Slot {
                    bank,
                    index: tr.slot_index,
                })
                && step.src == ShuffleLoc::Reg(old_reg_tmp)
            {
                step.src = ShuffleLoc::Reg(alt_reg_tmp);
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
    out: &mut Vec<LowerStep>,
    tracker: &mut BudgetTracker,
    counters: &mut X86AdapterCounters,
    is_fill: bool,
) -> Result<(), X86LowerError> {
    for step in &moves.shuffle.steps {
        tick(tracker, counters)?;
        let bank = step.src.bank();
        if step.dst.bank() != bank {
            return Err(X86LowerError::UnsupportedBank(step.dst.bank()));
        }
        match bank {
            Bank::Gp => {
                let width = match step.width {
                    4 => GprWidth::W32,
                    8 => GprWidth::W64,
                    other => return Err(X86LowerError::UnsupportedSpillWidth(other)),
                };
                let resolve_gp = |loc: ShuffleLoc| -> Result<Place, X86LowerError> {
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
                let src = resolve_gp(step.src)?;
                let dst = resolve_gp(step.dst)?;
                out.push(LowerStep::Alloc(AllocatedInst::Move { width, dst, src }));
                if is_fill {
                    counters.spill_fills_emitted += 1;
                } else {
                    counters.spill_stores_emitted += 1;
                }
            }
            Bank::Fp => {
                if step.width != 8 {
                    return Err(X86LowerError::UnsupportedSpillWidth(step.width));
                }
                let resolve_fp = |loc: ShuffleLoc| -> Result<Place, X86LowerError> {
                    match loc {
                        ShuffleLoc::Reg(tmp) => Ok(Place::Xmm(xmm_checked(tmp.index)?)),
                        ShuffleLoc::Slot {
                            bank: Bank::Fp,
                            index,
                        } => {
                            let tmp = Tmp::fp(index);
                            let place = resolve_tmp(tmp, allocation)?;
                            match place {
                                Place::Stack { .. } => Ok(place),
                                _ => Err(X86LowerError::UnresolvedSpillSlot(tmp)),
                            }
                        }
                        ShuffleLoc::Slot { bank, .. } => Err(X86LowerError::UnsupportedBank(bank)),
                    }
                };
                let src = resolve_fp(step.src)?;
                let dst = resolve_fp(step.dst)?;
                out.push(LowerStep::Alloc(AllocatedInst::FpMove { dst, src }));
                if is_fill {
                    counters.fp_spill_fills_emitted += 1;
                } else {
                    counters.fp_spill_stores_emitted += 1;
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_two_address_int_binop(
    op: Opcode,
    width: GprWidth,
    r_dst: Gpr,
    r_lhs: Gpr,
    rhs: Place,
    allowed_scratch_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let commutative = matches!(
        op,
        Opcode::Add
            | Opcode::CheckAdd
            | Opcode::Mul
            | Opcode::CheckMul
            | Opcode::BitAnd
            | Opcode::BitOr
            | Opcode::BitXor
    );
    let make_op = |dst: Gpr, src: Place| -> AllocatedInst {
        match op {
            Opcode::Add | Opcode::CheckAdd => AllocatedInst::Add {
                width,
                dst: Place::Reg(dst),
                src,
            },
            Opcode::Sub | Opcode::CheckSub => AllocatedInst::Sub {
                width,
                dst: Place::Reg(dst),
                src,
            },
            Opcode::Mul | Opcode::CheckMul => AllocatedInst::Mul {
                width,
                dst: Place::Reg(dst),
                src,
            },
            Opcode::BitAnd => AllocatedInst::And {
                width,
                dst: Place::Reg(dst),
                src,
            },
            Opcode::BitOr => AllocatedInst::Or {
                width,
                dst: Place::Reg(dst),
                src,
            },
            Opcode::BitXor => AllocatedInst::Xor {
                width,
                dst: Place::Reg(dst),
                src,
            },
            _ => unreachable!("validated binary int op"),
        }
    };

    if r_dst == r_lhs {
        out.push(LowerStep::Alloc(make_op(r_dst, rhs)));
        return Ok(());
    }
    if rhs != Place::Reg(r_dst) {
        out.push(LowerStep::Alloc(AllocatedInst::Move {
            width,
            dst: Place::Reg(r_dst),
            src: Place::Reg(r_lhs),
        }));
        out.push(LowerStep::Alloc(make_op(r_dst, rhs)));
        return Ok(());
    }
    // r_dst != r_lhs AND rhs == Place::Reg(r_dst).
    if commutative {
        out.push(LowerStep::Alloc(make_op(r_dst, Place::Reg(r_lhs))));
        return Ok(());
    }
    // Non-commutative Sub where dst aliases rhs: compute r_scratch = r_lhs - r_dst; r_dst = r_scratch.
    let scratch = pick_gp_scratch(allowed_scratch_mask, live_mask, &[r_dst, r_lhs]).ok_or(
        X86LowerError::NoScratchForTwoAddress {
            block,
            inst,
            detail: "no free scratch register to lower non-commutative 2-address Sub",
        },
    )?;
    out.push(LowerStep::Alloc(AllocatedInst::Move {
        width,
        dst: Place::Reg(scratch),
        src: Place::Reg(r_lhs),
    }));
    out.push(LowerStep::Alloc(make_op(scratch, Place::Reg(r_dst))));
    out.push(LowerStep::Alloc(AllocatedInst::Move {
        width,
        dst: Place::Reg(r_dst),
        src: Place::Reg(scratch),
    }));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_two_address_fp_binop(
    op: Opcode,
    x_dst: Xmm,
    x_lhs: Xmm,
    x_rhs: Xmm,
    allowed_fp_mask: u16,
    fp_live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let commutative = matches!(op, Opcode::Add | Opcode::Mul);
    let make_op = |dst: Xmm, src: Xmm| -> AllocatedInst {
        match op {
            Opcode::Add => AllocatedInst::FpAdd {
                dst: Place::Xmm(dst),
                src: Place::Xmm(src),
            },
            Opcode::Sub => AllocatedInst::FpSub {
                dst: Place::Xmm(dst),
                src: Place::Xmm(src),
            },
            Opcode::Mul => AllocatedInst::FpMul {
                dst: Place::Xmm(dst),
                src: Place::Xmm(src),
            },
            Opcode::Div => AllocatedInst::FpDiv {
                dst: Place::Xmm(dst),
                src: Place::Xmm(src),
            },
            _ => unreachable!("validated FP binary op"),
        }
    };

    if x_dst == x_lhs {
        out.push(LowerStep::Alloc(make_op(x_dst, x_rhs)));
        return Ok(());
    }
    if x_dst != x_rhs {
        out.push(LowerStep::Alloc(AllocatedInst::FpMove {
            dst: Place::Xmm(x_dst),
            src: Place::Xmm(x_lhs),
        }));
        out.push(LowerStep::Alloc(make_op(x_dst, x_rhs)));
        return Ok(());
    }
    if commutative {
        out.push(LowerStep::Alloc(make_op(x_dst, x_lhs)));
        return Ok(());
    }
    if let Some(scratch) = pick_fp_scratch(allowed_fp_mask, fp_live_mask, &[x_dst, x_lhs]) {
        out.push(LowerStep::Alloc(AllocatedInst::FpMove {
            dst: Place::Xmm(scratch),
            src: Place::Xmm(x_lhs),
        }));
        out.push(LowerStep::Alloc(make_op(scratch, x_dst)));
        out.push(LowerStep::Alloc(AllocatedInst::FpMove {
            dst: Place::Xmm(x_dst),
            src: Place::Xmm(scratch),
        }));
        return Ok(());
    }
    // Under full XMM saturation, temporarily save a third XMM register on the
    // stack (`sub $8, %rsp; movsd %borrow, (%rsp); ...; movsd (%rsp), %borrow; add $8, %rsp`).
    let borrow = pick_fp_scratch(allowed_fp_mask, 0, &[x_dst, x_lhs]).ok_or(
        X86LowerError::NoScratchForTwoAddress {
            block,
            inst,
            detail: "no free XMM scratch register to lower non-commutative 2-address FP op",
        },
    )?;
    out.push(LowerStep::Raw(GprInst::Sub {
        width: GprWidth::W64,
        dst: Gpr::Rsp,
        src: GprOperand::Imm(8),
    }));
    out.push(LowerStep::Raw(GprInst::FpStore {
        src: borrow,
        base: Gpr::Rsp,
        disp: 0,
    }));
    out.push(LowerStep::Alloc(AllocatedInst::FpMove {
        dst: Place::Xmm(borrow),
        src: Place::Xmm(x_lhs),
    }));
    out.push(LowerStep::Alloc(make_op(borrow, x_dst)));
    out.push(LowerStep::Alloc(AllocatedInst::FpMove {
        dst: Place::Xmm(x_dst),
        src: Place::Xmm(borrow),
    }));
    out.push(LowerStep::Raw(GprInst::FpMove {
        dst: borrow,
        src: FpOperand::Memory {
            base: Gpr::Rsp,
            disp: 0,
        },
    }));
    out.push(LowerStep::Raw(GprInst::Add {
        width: GprWidth::W64,
        dst: Gpr::Rsp,
        src: GprOperand::Imm(8),
    }));
    Ok(())
}

/// Emit a shift (`Shl`/`SShr`/`ZShr`) with either an immediate count or a
/// dynamic count via `cl` (`Gpr::Rcx`), safely preserving `rcx` if live-out
/// and handling arbitrary register aliasing.
#[allow(clippy::too_many_arguments)]
fn emit_shift(
    op: Opcode,
    width: GprWidth,
    r_lhs: Gpr,
    rhs: AirOperand,
    r_dst: Gpr,
    inst_spill: &InstSpill,
    allowed_gp_mask: u16,
    live_mask: u16,
    gp_live_out: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let kind = match op {
        Opcode::Shl => ShiftKind::Left,
        Opcode::ZShr => ShiftKind::RightLogical,
        Opcode::SShr => ShiftKind::RightArithmetic,
        _ => unreachable!("validated shift op"),
    };
    let count_mask: u8 = match width {
        GprWidth::W32 => 31,
        GprWidth::W64 => 63,
        _ => unreachable!(),
    };
    match rhs {
        AirOperand::Imm32(v) => {
            if r_dst != r_lhs {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(r_dst),
                    src: Place::Reg(r_lhs),
                }));
            }
            out.push(LowerStep::Alloc(AllocatedInst::Shift {
                width,
                kind,
                count: ShiftCount::Imm((v as u8) & count_mask),
                dst: Place::Reg(r_dst),
            }));
            Ok(())
        }
        AirOperand::Imm64(v) => {
            if r_dst != r_lhs {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(r_dst),
                    src: Place::Reg(r_lhs),
                }));
            }
            out.push(LowerStep::Alloc(AllocatedInst::Shift {
                width,
                kind,
                count: ShiftCount::Imm((v as u8) & count_mask),
                dst: Place::Reg(r_dst),
            }));
            Ok(())
        }
        AirOperand::Tmp(cnt_tmp) => {
            let r_cnt = use_gpr(inst_spill, cnt_tmp, block, inst)?;
            let rcx_live_out = (gp_live_out & (1u16 << Gpr::Rcx.code())) != 0 && r_dst != Gpr::Rcx;

            // Choose the register to shift (must not be Rcx when count moves into Rcx).
            let (val_reg, save_val_reg) = if r_dst != Gpr::Rcx {
                (r_dst, false)
            } else {
                pick_or_borrow_gp(allowed_gp_mask, live_mask, &[Gpr::Rcx]).ok_or(
                    X86LowerError::NoScratchForTwoAddress {
                        block,
                        inst,
                        detail: "no free scratch register for variable shift with dst == rcx",
                    },
                )?
            };

            let mut pushed: Vec<Gpr> = Vec::new();
            if rcx_live_out {
                out.push(LowerStep::Raw(GprInst::Push(Gpr::Rcx)));
                pushed.push(Gpr::Rcx);
            }
            if save_val_reg {
                out.push(LowerStep::Raw(GprInst::Push(val_reg)));
                pushed.push(val_reg);
            }

            // Parallel 2-register copy: (val_reg <- r_lhs, Rcx <- r_cnt).
            if r_cnt == val_reg && r_lhs == Gpr::Rcx {
                out.push(LowerStep::Raw(GprInst::Push(Gpr::Rcx)));
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width: GprWidth::W64,
                    dst: Place::Reg(Gpr::Rcx),
                    src: Place::Reg(val_reg),
                }));
                out.push(LowerStep::Raw(GprInst::Pop(val_reg)));
            } else if r_cnt == val_reg {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width: GprWidth::W64,
                    dst: Place::Reg(Gpr::Rcx),
                    src: Place::Reg(r_cnt),
                }));
                if val_reg != r_lhs {
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width,
                        dst: Place::Reg(val_reg),
                        src: Place::Reg(r_lhs),
                    }));
                }
            } else {
                if val_reg != r_lhs {
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width,
                        dst: Place::Reg(val_reg),
                        src: Place::Reg(r_lhs),
                    }));
                }
                if r_cnt != Gpr::Rcx {
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(Gpr::Rcx),
                        src: Place::Reg(r_cnt),
                    }));
                }
            }

            out.push(LowerStep::Alloc(AllocatedInst::Shift {
                width,
                kind,
                count: ShiftCount::Cl,
                dst: Place::Reg(val_reg),
            }));

            if val_reg != r_dst {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(r_dst),
                    src: Place::Reg(val_reg),
                }));
            }
            for &reg in pushed.iter().rev() {
                out.push(LowerStep::Raw(GprInst::Pop(reg)));
            }
            Ok(())
        }
    }
}

/// Emit checked or chilled signed/unsigned integer division or remainder using
/// [`AllocatedInst::Divide`], preserving any live `rax`/`rdx` or borrowed
/// divisor/scratch registers around the instruction.
#[allow(clippy::too_many_arguments)]
fn emit_divide_or_mod(
    op: Opcode,
    chill: bool,
    width: GprWidth,
    r_lhs: Gpr,
    rhs: AirOperand,
    r_dst: Gpr,
    inst_spill: &InstSpill,
    allowed_gp_mask: u16,
    live_mask: u16,
    gp_live_out: u16,
    block: u32,
    inst: u32,
    b3_value: ValueId,
    origin: Origin,
    next_internal_label: &mut u32,
    slow_stubs: &mut Vec<PendingSlowStub>,
    counters: &mut X86AdapterCounters,
    out: &mut Vec<LowerStep>,
) -> Result<(), X86LowerError> {
    let kind = match op {
        Opcode::Div | Opcode::Mod => DivideKind::Signed,
        Opcode::UDiv | Opcode::UMod => DivideKind::Unsigned,
        _ => unreachable!("validated divide/mod op"),
    };
    let is_mod = matches!(op, Opcode::Mod | Opcode::UMod);
    let rhs_place = operand_place(inst_spill, rhs, block, inst)?;

    // Divisor register must not be Rax or Rdx.
    let (div_reg, borrow_div) = match rhs_place {
        Place::Reg(r) if r != Gpr::Rax && r != Gpr::Rdx => (r, false),
        _ => pick_or_borrow_gp(allowed_gp_mask, live_mask, &[Gpr::Rax, Gpr::Rdx, r_lhs]).ok_or(
            X86LowerError::NoScratchForTwoAddress {
                block,
                inst,
                detail: "no register available for Divide divisor",
            },
        )?,
    };

    // Signed 64-bit Divide requires a scratch distinct from Rax, Rdx, and divisor.
    let (scratch_reg, borrow_scratch) = if kind == DivideKind::Signed && width == GprWidth::W64 {
        let (sc, borrowed) =
            pick_or_borrow_gp(allowed_gp_mask, live_mask, &[Gpr::Rax, Gpr::Rdx, div_reg]).ok_or(
                X86LowerError::NoScratchForTwoAddress {
                    block,
                    inst,
                    detail: "no scratch register available for 64-bit signed Divide",
                },
            )?;
        (Some(sc), borrowed)
    } else {
        (None, false)
    };

    // Save any live-out registers that Divide (or borrowed temps) will clobber,
    // except `r_dst` itself.
    let mut pushed: Vec<Gpr> = Vec::new();
    let mut maybe_push = |reg: Gpr, force_if_live: bool, out: &mut Vec<LowerStep>| {
        if reg == r_dst || pushed.contains(&reg) {
            return;
        }
        let is_live_out = (gp_live_out & (1u16 << reg.code())) != 0;
        if is_live_out || force_if_live {
            out.push(LowerStep::Raw(GprInst::Push(reg)));
            pushed.push(reg);
        }
    };
    maybe_push(Gpr::Rax, false, out);
    maybe_push(Gpr::Rdx, false, out);
    if borrow_div {
        maybe_push(div_reg, false, out);
    }
    if let Some(sc) = scratch_reg
        && borrow_scratch
    {
        maybe_push(sc, false, out);
    }

    // Populate (Rax <- r_lhs, div_reg <- rhs_place) without clobbering.
    match rhs_place {
        Place::Reg(r_rhs) if r_rhs == Gpr::Rax && r_lhs == div_reg => {
            out.push(LowerStep::Raw(GprInst::Push(Gpr::Rax)));
            out.push(LowerStep::Alloc(AllocatedInst::Move {
                width,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Reg(div_reg),
            }));
            out.push(LowerStep::Raw(GprInst::Pop(div_reg)));
        }
        Place::Reg(Gpr::Rax) => {
            out.push(LowerStep::Alloc(AllocatedInst::Move {
                width,
                dst: Place::Reg(div_reg),
                src: Place::Reg(Gpr::Rax),
            }));
            if r_lhs != Gpr::Rax {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(Gpr::Rax),
                    src: Place::Reg(r_lhs),
                }));
            }
        }
        Place::Reg(r_rhs) => {
            if r_lhs != Gpr::Rax {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(Gpr::Rax),
                    src: Place::Reg(r_lhs),
                }));
            }
            if div_reg != r_rhs {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(div_reg),
                    src: Place::Reg(r_rhs),
                }));
            }
        }
        Place::Imm(imm) => {
            if r_lhs != Gpr::Rax {
                out.push(LowerStep::Alloc(AllocatedInst::Move {
                    width,
                    dst: Place::Reg(Gpr::Rax),
                    src: Place::Reg(r_lhs),
                }));
            }
            out.push(LowerStep::Alloc(AllocatedInst::Move {
                width,
                dst: Place::Reg(div_reg),
                src: Place::Imm(imm),
            }));
        }
        Place::Stack { .. } | Place::Xmm(_) => unreachable!("operand_place only returns Reg/Imm"),
    }

    let result_reg = if is_mod { Gpr::Rdx } else { Gpr::Rax };
    let slow_lbl = Label(*next_internal_label);
    *next_internal_label += 1;

    out.push(LowerStep::Alloc(AllocatedInst::Divide {
        width,
        kind,
        divisor: Place::Reg(div_reg),
        scratch: scratch_reg.map(Place::Reg),
        slow: slow_lbl,
    }));

    if chill {
        let done_lbl = Label(*next_internal_label);
        *next_internal_label += 1;
        out.push(LowerStep::Alloc(AllocatedInst::Jump { target: done_lbl }));
        out.push(LowerStep::Alloc(AllocatedInst::Label(slow_lbl)));
        if is_mod {
            // chill_mod(x, 0) == 0 and chill_mod(INT_MIN, -1) == 0.
            out.push(LowerStep::Alloc(AllocatedInst::Move {
                width,
                dst: Place::Reg(result_reg),
                src: Place::Imm(0),
            }));
        } else {
            // chill_div(x, 0) == 0; chill_div(INT_MIN, -1) == INT_MIN (still in Rax!).
            out.push(LowerStep::Alloc(AllocatedInst::Test {
                width,
                left: Place::Reg(div_reg),
                right: Place::Reg(div_reg),
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::NotEqual,
                target: done_lbl,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Move {
                width,
                dst: Place::Reg(Gpr::Rax),
                src: Place::Imm(0),
            }));
            counters.branches += 1;
        }
        out.push(LowerStep::Alloc(AllocatedInst::Label(done_lbl)));
        counters.branches += 1;
    } else {
        slow_stubs.push(PendingSlowStub {
            label: slow_lbl,
            reason: SlowExit::Host("b3_int_div_trap"),
            air_block: block,
            b3_value,
            origin,
            stackmap_index: None,
        });
    }

    if r_dst != result_reg || width == GprWidth::W32 {
        out.push(LowerStep::Alloc(AllocatedInst::Move {
            width,
            dst: Place::Reg(r_dst),
            src: Place::Reg(result_reg),
        }));
    }
    for &reg in pushed.iter().rev() {
        out.push(LowerStep::Raw(GprInst::Pop(reg)));
    }
    Ok(())
}

/// Branching shape produced by emitting a condition (`Test`, `Cmp`, or `ucomisd`).
#[derive(Clone, Copy, Debug)]
enum CondBranchShape {
    /// Jump to `taken` iff `condition` holds.
    Single(Condition),
    /// Double `Equal` (`ZF=1 && PF=0`): if `Parity` jump `not_taken`; if `Equal` jump `taken`.
    DoubleOrderedEqual,
    /// Double `NotEqual` (`ZF=0 || PF=1`): if `Parity` jump `taken`; if `NotEqual` jump `taken`.
    DoubleUnorderedNotEqual,
}

#[allow(clippy::too_many_arguments)]
fn emit_condition(
    condition: AirCondition,
    inst_spill: &InstSpill,
    allowed_gp_mask: u16,
    live_mask: u16,
    block: u32,
    inst: u32,
    out: &mut Vec<LowerStep>,
) -> Result<CondBranchShape, X86LowerError> {
    match condition {
        AirCondition::NonZero {
            value,
            width,
            invert,
        } => {
            let r = use_gpr(inst_spill, value, block, inst)?;
            out.push(LowerStep::Alloc(AllocatedInst::Test {
                width: gpr_width_of_int(width),
                left: Place::Reg(r),
                right: Place::Reg(r),
            }));
            Ok(CondBranchShape::Single(if invert {
                Condition::Equal
            } else {
                Condition::NotEqual
            }))
        }
        AirCondition::Compare {
            op,
            operand_ty: AirScalarType::Double,
            lhs,
            rhs,
        } => {
            let x_lhs = use_xmm(inst_spill, lhs, block, inst)?;
            let rhs_tmp = rhs.as_tmp().ok_or(X86LowerError::UnsupportedCondition {
                block,
                inst,
                detail: "double compare requires XMM register rhs",
            })?;
            let x_rhs = use_xmm(inst_spill, rhs_tmp, block, inst)?;
            match op {
                Opcode::GreaterThan => {
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_lhs),
                        right: Place::Xmm(x_rhs),
                    }));
                    Ok(CondBranchShape::Single(Condition::Above))
                }
                Opcode::GreaterEqual => {
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_lhs),
                        right: Place::Xmm(x_rhs),
                    }));
                    Ok(CondBranchShape::Single(Condition::AboveOrEqual))
                }
                Opcode::LessThan => {
                    // Swap operands: left < right (false on NaN) <=> right > left (Above).
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_rhs),
                        right: Place::Xmm(x_lhs),
                    }));
                    Ok(CondBranchShape::Single(Condition::Above))
                }
                Opcode::LessEqual => {
                    // Swap operands: left <= right (false on NaN) <=> right >= left (AboveOrEqual).
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_rhs),
                        right: Place::Xmm(x_lhs),
                    }));
                    Ok(CondBranchShape::Single(Condition::AboveOrEqual))
                }
                Opcode::EqualOrUnordered => {
                    // ucomisd sets ZF=1 for both equal and unordered (NaN).
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_lhs),
                        right: Place::Xmm(x_rhs),
                    }));
                    Ok(CondBranchShape::Single(Condition::Equal))
                }
                Opcode::Equal => {
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_lhs),
                        right: Place::Xmm(x_rhs),
                    }));
                    Ok(CondBranchShape::DoubleOrderedEqual)
                }
                Opcode::NotEqual => {
                    out.push(LowerStep::Alloc(AllocatedInst::FpCompare {
                        left: Place::Xmm(x_lhs),
                        right: Place::Xmm(x_rhs),
                    }));
                    Ok(CondBranchShape::DoubleUnorderedNotEqual)
                }
                _ => Err(X86LowerError::UnsupportedCondition {
                    block,
                    inst,
                    detail: "double comparison opcode is outside x86-64 scalar adapter",
                }),
            }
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
                    detail: "Float (f32) compare condition is outside x86-64 scalar adapter",
                });
            }
            let cond = int_cmp_condition(op).ok_or(X86LowerError::UnsupportedCondition {
                block,
                inst,
                detail: "comparison opcode is outside x86-64 scalar adapter",
            })?;
            let width = gpr_width_of_scalar(operand_ty)?;
            let r_lhs = use_gpr(inst_spill, lhs, block, inst)?;
            let rhs_place = operand_place(inst_spill, rhs, block, inst)?;
            out.push(LowerStep::Alloc(AllocatedInst::Cmp {
                width,
                left: Place::Reg(r_lhs),
                right: rhs_place,
            }));
            Ok(CondBranchShape::Single(cond))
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
                    let scratch = pick_gp_scratch(allowed_gp_mask, live_mask, &[r_lhs]).ok_or(
                        X86LowerError::UnsupportedCondition {
                            block,
                            inst,
                            detail: "no free scratch register to materialize immediate BitTest mask",
                        },
                    )?;
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: gpr_w,
                        dst: Place::Reg(scratch),
                        src: Place::Imm(i64::from(v)),
                    }));
                    scratch
                }
                AirOperand::Imm64(v) => {
                    let scratch = pick_gp_scratch(allowed_gp_mask, live_mask, &[r_lhs]).ok_or(
                        X86LowerError::UnsupportedCondition {
                            block,
                            inst,
                            detail: "no free scratch register to materialize immediate BitTest mask",
                        },
                    )?;
                    out.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: gpr_w,
                        dst: Place::Reg(scratch),
                        src: Place::Imm(v),
                    }));
                    scratch
                }
            };
            out.push(LowerStep::Alloc(AllocatedInst::Test {
                width: gpr_w,
                left: Place::Reg(r_lhs),
                right: Place::Reg(r_rhs),
            }));
            Ok(CondBranchShape::Single(if invert {
                Condition::Equal
            } else {
                Condition::NotEqual
            }))
        }
    }
}

fn emit_cond_branch_to_labels(
    shape: CondBranchShape,
    taken: Label,
    not_taken: Label,
    next_block_label: Option<Label>,
    counters: &mut X86AdapterCounters,
    out: &mut Vec<LowerStep>,
) {
    match shape {
        CondBranchShape::Single(cond) => {
            if next_block_label == Some(not_taken) {
                out.push(LowerStep::Alloc(AllocatedInst::Branch {
                    condition: cond,
                    target: taken,
                }));
                counters.branches += 1;
            } else if next_block_label == Some(taken)
                && let Some(inv) = invert_condition(cond)
            {
                out.push(LowerStep::Alloc(AllocatedInst::Branch {
                    condition: inv,
                    target: not_taken,
                }));
                counters.branches += 1;
            } else {
                out.push(LowerStep::Alloc(AllocatedInst::Branch {
                    condition: cond,
                    target: taken,
                }));
                out.push(LowerStep::Alloc(AllocatedInst::Jump { target: not_taken }));
                counters.branches += 2;
            }
        }
        CondBranchShape::DoubleOrderedEqual => {
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Parity,
                target: not_taken,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Equal,
                target: taken,
            }));
            counters.branches += 2;
            if next_block_label != Some(not_taken) {
                out.push(LowerStep::Alloc(AllocatedInst::Jump { target: not_taken }));
                counters.branches += 1;
            }
        }
        CondBranchShape::DoubleUnorderedNotEqual => {
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Parity,
                target: taken,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::NotEqual,
                target: taken,
            }));
            counters.branches += 2;
            if next_block_label != Some(not_taken) {
                out.push(LowerStep::Alloc(AllocatedInst::Jump { target: not_taken }));
                counters.branches += 1;
            }
        }
    }
}

fn emit_cond_branch_taken_only(
    shape: CondBranchShape,
    taken: Label,
    next_internal_label: &mut u32,
    counters: &mut X86AdapterCounters,
    out: &mut Vec<LowerStep>,
) {
    match shape {
        CondBranchShape::Single(cond) => {
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: cond,
                target: taken,
            }));
            counters.branches += 1;
        }
        CondBranchShape::DoubleOrderedEqual => {
            let skip = Label(*next_internal_label);
            *next_internal_label += 1;
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Parity,
                target: skip,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Equal,
                target: taken,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Label(skip)));
            counters.branches += 2;
        }
        CondBranchShape::DoubleUnorderedNotEqual => {
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::Parity,
                target: taken,
            }));
            out.push(LowerStep::Alloc(AllocatedInst::Branch {
                condition: Condition::NotEqual,
                target: taken,
            }));
            counters.branches += 2;
        }
    }
}

fn lower_steps_to_gpr(
    steps: &[LowerStep],
    frame: Option<&FramePlan>,
) -> Result<(Vec<AllocatedInst>, Vec<GprInst>), X86LowerError> {
    let mut allocated_insts = Vec::with_capacity(steps.len());
    let mut gpr_insts = Vec::with_capacity(steps.len() + 4);
    let framed = frame.is_some();

    let all_alloc = steps.iter().all(|s| matches!(s, LowerStep::Alloc(_)));
    if all_alloc {
        for step in steps {
            let LowerStep::Alloc(inst) = *step else {
                unreachable!()
            };
            allocated_insts.push(inst);
        }
        gpr_insts = lower_procedure(&allocated_insts, frame)?;
        return Ok((allocated_insts, gpr_insts));
    }

    if let Some(plan) = frame {
        gpr_insts.push(frame_enter(plan.frame_size)?);
    }
    let mut batch: Vec<AllocatedInst> = Vec::new();
    let flush_batch = |batch: &mut Vec<AllocatedInst>,
                       gpr_insts: &mut Vec<GprInst>|
     -> Result<(), X86LowerError> {
        if batch.is_empty() {
            return Ok(());
        }
        // Lower each AllocatedInst through public `lower_procedure` without
        // emitting extra prologues; handle `Return` frame-leave explicitly.
        for inst in batch.drain(..) {
            if matches!(inst, AllocatedInst::Return) {
                if framed {
                    gpr_insts.push(frame_leave());
                }
                gpr_insts.push(GprInst::Ret);
            } else {
                let lowered = lower_procedure(&[inst], None)?;
                gpr_insts.extend(lowered);
            }
        }
        Ok(())
    };

    for &step in steps {
        match step {
            LowerStep::Alloc(inst) => {
                allocated_insts.push(inst);
                batch.push(inst);
            }
            LowerStep::Raw(gpr) => {
                flush_batch(&mut batch, &mut gpr_insts)?;
                gpr_insts.push(gpr);
            }
        }
    }
    flush_batch(&mut batch, &mut gpr_insts)?;
    Ok((allocated_insts, gpr_insts))
}

/// Lower an already-allocated [`CompiledAir`] whole scalar procedure to
/// checked x86-64 instructions, frame layout, slow-exit/origin maps, and
/// verified [`EncodedGpr`] bytes with explicit options and [`WorkBudget`].
pub fn lower_compiled_air_to_x86_64_with_options(
    compiled: &CompiledAir,
    proc_for_origins: Option<&Procedure>,
    options: X86AdapterOptions,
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
    for &reg in &compiled.gp_palette {
        let _ = gpr_checked(reg)?;
    }
    for &reg in compiled.selection.precolored_gprs().values() {
        let _ = gpr_checked(reg)?;
    }
    for &reg in &compiled.fp_palette {
        let _ = xmm_checked(reg)?;
    }
    for &reg in compiled.selection.precolored_fprs().values() {
        let _ = xmm_checked(reg)?;
    }
    if compiled.uses_fp_bank() && compiled.fp_palette.is_empty() {
        return Err(X86LowerError::UnsupportedBank(Bank::Fp));
    }

    let return_type = compiled.return_scalar_type()?;
    if matches!(return_type, Some(AirScalarType::Float)) {
        return Err(X86LowerError::UnsupportedType(AirScalarType::Float));
    }

    // Validate heap accesses upfront against effect summary and bounded config.
    let heap_summary = compiled.analyze_heap_accesses();
    if heap_summary.loads > 0 || heap_summary.stores > 0 || heap_summary.fences > 0 {
        let Some(heap_cfg) = options.heap else {
            return Err(X86LowerError::UnsupportedOp {
                block: 0,
                inst: 0,
                detail: "heap Load/Store/Fence requires explicit X86HeapConfig",
            });
        };
        if i64::from(heap_cfg.bound_bytes) > MODEL_MEMORY_WINDOW {
            return Err(X86LowerError::UnsupportedHeapAccess(
                "bound_bytes exceeds MODEL_MEMORY_WINDOW",
            ));
        }
        let valid = if heap_summary.has_indexed {
            heap_summary.is_valid_bounded_indexed(heap_cfg.bound_bytes)
        } else {
            heap_summary.is_valid_bounded_fixed_offset(heap_cfg.bound_bytes)
        };
        if !valid {
            return Err(X86LowerError::UnsupportedHeapAccess(
                "heap accesses must be non-fenced, non-trapping Int32/Int64/Double with valid fixed offsets or legal scales within bound_bytes",
            ));
        }
    }

    let uses_frame_pointer = compiled.blocks.iter().any(|b| {
        b.ops
            .iter()
            .any(|op| matches!(op, AirOp::LoadFramePointer { .. }))
    });
    let framed = compiled.frame.frame_size > 0
        || !compiled.callee_saves.saves.is_empty()
        || uses_frame_pointer;

    let mut saved_mask = 0u16;
    for save in &compiled.callee_saves.saves {
        let g = gpr_checked(save.register)?;
        saved_mask |= 1u16 << g.code();
    }
    let mut allowed_gp_mask = 0u16;
    for &reg in &compiled.gp_palette {
        if reg < 16 && reg != RSP_INDEX && reg != RBP_INDEX {
            let is_callee_saved = LINUX_X64_CALLEE_SAVES.contains(&reg);
            if !is_callee_saved || (saved_mask & (1u16 << reg)) != 0 {
                allowed_gp_mask |= 1u16 << reg;
            }
        }
    }
    let mut allowed_fp_mask = 0u16;
    for &reg in &compiled.fp_palette {
        if reg < 16 {
            allowed_fp_mask |= 1u16 << reg;
        }
    }

    let live_gp_masks = compiled.live_gp_reg_masks();
    let live_fp_masks = compiled.live_fp_reg_masks();
    let colored_liveness = compiled.per_inst_colored_liveness();
    let flat_bases = compiled.block_flat_bases();

    let mut steps: Vec<LowerStep> =
        Vec::with_capacity(compiled.metrics.compacted_insts.saturating_mul(2) + 8);
    let mut next_internal_label: u32 = compiled
        .blocks
        .iter()
        .map(|b| b.air_index.saturating_add(1))
        .max()
        .unwrap_or(0);
    let mut slow_stubs: Vec<PendingSlowStub> = Vec::new();
    let mut inline_slow_records: Vec<(u32, ValueId, Origin, Option<u32>, SlowExit)> = Vec::new();

    // Emit callee-save stores once in the entry prologue BEFORE block 0's label.
    for save in &compiled.callee_saves.saves {
        tick(&mut tracker, &mut counters)?;
        let reg = gpr_checked(save.register)?;
        let disp = i32::try_from(save.offset_from_fp)
            .map_err(|_| X86LowerError::FrameOffsetOutOfRange(save.offset_from_fp))?;
        steps.push(LowerStep::Alloc(AllocatedInst::Move {
            width: GprWidth::W64,
            dst: Place::Stack {
                disp,
                byte_size: save.byte_size,
            },
            src: Place::Reg(reg),
        }));
        counters.callee_save_moves += 1;
    }

    let origin_for = |air_block: u32, op_idx: u32, b3_val: ValueId, stackmap_idx: Option<u32>| {
        if let Some(sm_i) = stackmap_idx
            && let Some(sm) = compiled.stackmaps.get(sm_i as usize)
        {
            return sm.origin;
        }
        if let Some(sm) = compiled.stackmap_for_op(air_block, op_idx) {
            return sm.origin;
        }
        proc_for_origins
            .and_then(|p| p.get_value(b3_val))
            .map_or(Origin::NONE, |v| v.origin())
    };

    for (bi, block) in compiled.blocks.iter().enumerate() {
        tick(&mut tracker, &mut counters)?;
        counters.blocks_lowered += 1;
        steps.push(LowerStep::Alloc(AllocatedInst::Label(Label(
            block.air_index,
        ))));
        let next_block_index = compiled.blocks.get(bi + 1).map(|b| b.air_index);

        for (op_pos, ((&op, &sel_idx), &b3_val)) in block
            .ops
            .iter()
            .zip(&block.selected_indices)
            .zip(&block.b3_values)
            .enumerate()
        {
            tick(&mut tracker, &mut counters)?;
            counters.air_ops_lowered += 1;
            let op_idx = op_pos as u32;
            let flat_idx = flat_bases[block.air_index as usize] + sel_idx as usize;
            let raw_spill = &compiled.rewrite.insts[flat_idx];
            let colored_live = colored_liveness[block.air_index as usize][sel_idx as usize];
            let sanitized_spill = sanitize_inst_spill(
                raw_spill,
                colored_live,
                allowed_gp_mask,
                allowed_fp_mask,
                block.air_index,
                op_idx,
            )?;
            let inst_spill = sanitized_spill.as_ref().unwrap_or(raw_spill);

            let mut gp_live_mask = live_gp_masks[block.air_index as usize][sel_idx as usize];
            let mut fp_live_mask = live_fp_masks[block.air_index as usize][sel_idx as usize];
            for tr in inst_spill
                .fills
                .transfers
                .iter()
                .chain(&inst_spill.spills.transfers)
            {
                if tr.scratch < 16 {
                    match tr.tmp.bank {
                        Bank::Gp => gp_live_mask |= 1u16 << tr.scratch,
                        Bank::Fp => fp_live_mask |= 1u16 << tr.scratch,
                    }
                }
            }

            // Emit GP and FP spill fills before the instruction.
            emit_spill_moves(
                &inst_spill.fills,
                &compiled.allocation,
                &mut steps,
                &mut tracker,
                &mut counters,
                true,
            )?;

            let mut is_terminal = false;
            match op {
                AirOp::Nop => {}
                AirOp::MoveImm32 { dst, value } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: GprWidth::W32,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(i64::from(value)),
                    }));
                }
                AirOp::MoveImm64 { dst, value } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(r_dst),
                        src: Place::Imm(value),
                    }));
                }
                AirOp::MoveImmF64 { dst, bits } => {
                    let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                    let (gp_tmp, borrowed) = pick_or_borrow_gp(allowed_gp_mask, gp_live_mask, &[])
                        .ok_or(X86LowerError::NoScratchForTwoAddress {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "no GP scratch available to materialize Double constant",
                        })?;
                    if borrowed {
                        steps.push(LowerStep::Raw(GprInst::Push(gp_tmp)));
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(gp_tmp),
                        src: Place::Imm(bits as i64),
                    }));
                    steps.push(LowerStep::Raw(GprInst::Push(gp_tmp)));
                    steps.push(LowerStep::Raw(GprInst::FpMove {
                        dst: x_dst,
                        src: FpOperand::Memory {
                            base: Gpr::Rsp,
                            disp: 0,
                        },
                    }));
                    steps.push(LowerStep::Raw(GprInst::Pop(gp_tmp)));
                    if borrowed {
                        steps.push(LowerStep::Raw(GprInst::Pop(gp_tmp)));
                    }
                }
                AirOp::CopyReg { src, dst } => {
                    let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width: GprWidth::W64,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        }));
                    }
                }
                AirOp::LoadFramePointer { dst } => {
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                        width: GprWidth::W64,
                        dst: Place::Reg(r_dst),
                        src: Place::Reg(Gpr::Rbp),
                    }));
                }
                AirOp::Move {
                    ty: AirScalarType::Double,
                    src,
                    dst,
                } => {
                    let x_src = use_xmm(inst_spill, src, block.air_index, op_idx)?;
                    let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                    if x_dst != x_src {
                        steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                            dst: Place::Xmm(x_dst),
                            src: Place::Xmm(x_src),
                        }));
                    }
                }
                AirOp::Move { ty, src, dst } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src || width == GprWidth::W32 {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        }));
                    }
                }
                AirOp::PhiRead {
                    ty: AirScalarType::Double,
                    shadow,
                    dst,
                } => {
                    let x_src = use_xmm(inst_spill, shadow, block.air_index, op_idx)?;
                    let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                    if x_dst != x_src {
                        steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                            dst: Place::Xmm(x_dst),
                            src: Place::Xmm(x_src),
                        }));
                        counters.phi_moves += 1;
                    }
                }
                AirOp::PhiRead { ty, shadow, dst } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_src = use_gpr(inst_spill, shadow, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    if r_dst != r_src || width == GprWidth::W32 {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        }));
                        counters.phi_moves += 1;
                    }
                }
                AirOp::UpsilonMove {
                    ty: AirScalarType::Double,
                    src,
                    shadow,
                } => {
                    let src_tmp = src.as_tmp().ok_or(X86LowerError::UnsupportedOp {
                        block: block.air_index,
                        inst: op_idx,
                        detail: "Double UpsilonMove requires XMM temporary source",
                    })?;
                    let x_src = use_xmm(inst_spill, src_tmp, block.air_index, op_idx)?;
                    let x_dst = def_xmm(inst_spill, shadow, block.air_index, op_idx)?;
                    if x_dst != x_src {
                        steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                            dst: Place::Xmm(x_dst),
                            src: Place::Xmm(x_src),
                        }));
                        counters.phi_moves += 1;
                    }
                }
                AirOp::UpsilonMove { ty, src, shadow } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let src_place = operand_place(inst_spill, src, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, shadow, block.air_index, op_idx)?;
                    if src_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: src_place,
                        }));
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
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width: GprWidth::W32,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        }));
                    }
                    (Opcode::Neg, t1, t2) if t1.is_int() && t1 == t2 => {
                        let width = gpr_width_of_scalar(t1)?;
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        if r_dst != r_src {
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width,
                                dst: Place::Reg(r_dst),
                                src: Place::Reg(r_src),
                            }));
                        }
                        steps.push(LowerStep::Alloc(AllocatedInst::Neg {
                            width,
                            dst: Place::Reg(r_dst),
                        }));
                    }
                    (Opcode::SExt8, AirScalarType::Int32, AirScalarType::Int32)
                    | (Opcode::SExt16, AirScalarType::Int32, AirScalarType::Int32) => {
                        let shift = if unary_op == Opcode::SExt8 { 24 } else { 16 };
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        if r_dst != r_src {
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Reg(r_src),
                            }));
                        }
                        steps.push(LowerStep::Alloc(AllocatedInst::Shift {
                            width: GprWidth::W32,
                            kind: ShiftKind::Left,
                            count: ShiftCount::Imm(shift),
                            dst: Place::Reg(r_dst),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Shift {
                            width: GprWidth::W32,
                            kind: ShiftKind::RightArithmetic,
                            count: ShiftCount::Imm(shift),
                            dst: Place::Reg(r_dst),
                        }));
                    }
                    (Opcode::SExt8To64, AirScalarType::Int32, AirScalarType::Int64)
                    | (Opcode::SExt16To64, AirScalarType::Int32, AirScalarType::Int64)
                    | (Opcode::SExt32, AirScalarType::Int32, AirScalarType::Int64) => {
                        let shift = match unary_op {
                            Opcode::SExt8To64 => 56,
                            Opcode::SExt16To64 => 48,
                            _ => 32,
                        };
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width: GprWidth::W32,
                            dst: Place::Reg(r_dst),
                            src: Place::Reg(r_src),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Shift {
                            width: GprWidth::W64,
                            kind: ShiftKind::Left,
                            count: ShiftCount::Imm(shift),
                            dst: Place::Reg(r_dst),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Shift {
                            width: GprWidth::W64,
                            kind: ShiftKind::RightArithmetic,
                            count: ShiftCount::Imm(shift),
                            dst: Place::Reg(r_dst),
                        }));
                    }
                    (Opcode::Neg, AirScalarType::Double, AirScalarType::Double)
                    | (Opcode::Abs, AirScalarType::Double, AirScalarType::Double) => {
                        let x_src = use_xmm(inst_spill, src, block.air_index, op_idx)?;
                        let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                        // Preserve both scratch GPRs across the bit-exact IEEE-754 sign operation.
                        steps.push(LowerStep::Raw(GprInst::Push(Gpr::Rax)));
                        steps.push(LowerStep::Raw(GprInst::Push(Gpr::Rcx)));
                        steps.push(LowerStep::Raw(GprInst::Push(Gpr::Rax)));
                        steps.push(LowerStep::Raw(GprInst::FpStore {
                            src: x_src,
                            base: Gpr::Rsp,
                            disp: 0,
                        }));
                        steps.push(LowerStep::Raw(GprInst::Pop(Gpr::Rax)));
                        if unary_op == Opcode::Neg {
                            steps.push(LowerStep::Raw(GprInst::Move {
                                width: GprWidth::W64,
                                dst: Gpr::Rcx,
                                src: GprOperand::Imm(i64::MIN),
                            }));
                            steps.push(LowerStep::Raw(GprInst::Xor {
                                width: GprWidth::W64,
                                dst: Gpr::Rax,
                                src: GprOperand::Reg(Gpr::Rcx),
                            }));
                        } else {
                            steps.push(LowerStep::Raw(GprInst::Move {
                                width: GprWidth::W64,
                                dst: Gpr::Rcx,
                                src: GprOperand::Imm(i64::MAX),
                            }));
                            steps.push(LowerStep::Raw(GprInst::And {
                                width: GprWidth::W64,
                                dst: Gpr::Rax,
                                src: GprOperand::Reg(Gpr::Rcx),
                            }));
                        }
                        steps.push(LowerStep::Raw(GprInst::Push(Gpr::Rax)));
                        steps.push(LowerStep::Raw(GprInst::FpMove {
                            dst: x_dst,
                            src: FpOperand::Memory {
                                base: Gpr::Rsp,
                                disp: 0,
                            },
                        }));
                        steps.push(LowerStep::Raw(GprInst::Pop(Gpr::Rax)));
                        steps.push(LowerStep::Raw(GprInst::Pop(Gpr::Rcx)));
                        steps.push(LowerStep::Raw(GprInst::Pop(Gpr::Rax)));
                    }
                    (Opcode::BitwiseCast, AirScalarType::Int64, AirScalarType::Double) => {
                        let r_src = use_gpr(inst_spill, src, block.air_index, op_idx)?;
                        let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                        steps.push(LowerStep::Raw(GprInst::Push(r_src)));
                        steps.push(LowerStep::Raw(GprInst::FpMove {
                            dst: x_dst,
                            src: FpOperand::Memory {
                                base: Gpr::Rsp,
                                disp: 0,
                            },
                        }));
                        steps.push(LowerStep::Raw(GprInst::Pop(r_src)));
                    }
                    (Opcode::BitwiseCast, AirScalarType::Double, AirScalarType::Int64) => {
                        let x_src = use_xmm(inst_spill, src, block.air_index, op_idx)?;
                        let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                        steps.push(LowerStep::Raw(GprInst::Push(r_dst)));
                        steps.push(LowerStep::Raw(GprInst::FpStore {
                            src: x_src,
                            base: Gpr::Rsp,
                            disp: 0,
                        }));
                        steps.push(LowerStep::Raw(GprInst::Pop(r_dst)));
                    }
                    _ => {
                        return Err(X86LowerError::UnsupportedOp {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "unary opcode/type is outside x86-64 scalar adapter",
                        });
                    }
                },
                AirOp::Binary {
                    op:
                        bin_op @ (Opcode::Add
                        | Opcode::Sub
                        | Opcode::Mul
                        | Opcode::BitAnd
                        | Opcode::BitOr
                        | Opcode::BitXor),
                    ty,
                    lhs,
                    rhs,
                    dst,
                    ..
                } if ty.is_int() => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let rhs_place = operand_place(inst_spill, rhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    emit_two_address_int_binop(
                        bin_op,
                        width,
                        r_dst,
                        r_lhs,
                        rhs_place,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                }
                AirOp::Binary {
                    op: sh_op @ (Opcode::Shl | Opcode::SShr | Opcode::ZShr),
                    ty,
                    lhs,
                    rhs,
                    dst,
                    ..
                } if ty.is_int() => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    emit_shift(
                        sh_op,
                        width,
                        r_lhs,
                        rhs,
                        r_dst,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        colored_live.gp_live_out,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                }
                AirOp::Binary {
                    op: div_op @ (Opcode::Div | Opcode::Mod | Opcode::UDiv | Opcode::UMod),
                    chill,
                    ty,
                    lhs,
                    rhs,
                    dst,
                } if ty.is_int() => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    let origin = origin_for(block.air_index, op_idx, b3_val, None);
                    emit_divide_or_mod(
                        div_op,
                        chill,
                        width,
                        r_lhs,
                        rhs,
                        r_dst,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        colored_live.gp_live_out,
                        block.air_index,
                        op_idx,
                        b3_val,
                        origin,
                        &mut next_internal_label,
                        &mut slow_stubs,
                        &mut counters,
                        &mut steps,
                    )?;
                }
                AirOp::Binary {
                    op: fp_op @ (Opcode::Add | Opcode::Sub | Opcode::Mul | Opcode::Div),
                    ty: AirScalarType::Double,
                    lhs,
                    rhs,
                    dst,
                    ..
                } => {
                    let x_lhs = use_xmm(inst_spill, lhs, block.air_index, op_idx)?;
                    let rhs_tmp = rhs.as_tmp().ok_or(X86LowerError::UnsupportedOp {
                        block: block.air_index,
                        inst: op_idx,
                        detail: "Double binary op requires XMM temporary rhs",
                    })?;
                    let x_rhs = use_xmm(inst_spill, rhs_tmp, block.air_index, op_idx)?;
                    let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                    emit_two_address_fp_binop(
                        fp_op,
                        x_dst,
                        x_lhs,
                        x_rhs,
                        allowed_fp_mask,
                        fp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                }
                AirOp::Compare {
                    op: cmp_op,
                    operand_ty,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let shape = emit_condition(
                        AirCondition::Compare {
                            op: cmp_op,
                            operand_ty,
                            lhs,
                            rhs,
                        },
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    let done = Label(next_internal_label);
                    next_internal_label += 1;
                    match shape {
                        CondBranchShape::Single(cond) => {
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(1),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                                condition: cond,
                                target: done,
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(0),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Label(done)));
                            counters.branches += 1;
                        }
                        CondBranchShape::DoubleOrderedEqual => {
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(0),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                                condition: Condition::Parity,
                                target: done,
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                                condition: Condition::NotEqual,
                                target: done,
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(1),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Label(done)));
                            counters.branches += 2;
                        }
                        CondBranchShape::DoubleUnorderedNotEqual => {
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(1),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                                condition: Condition::Parity,
                                target: done,
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                                condition: Condition::NotEqual,
                                target: done,
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W32,
                                dst: Place::Reg(r_dst),
                                src: Place::Imm(0),
                            }));
                            steps.push(LowerStep::Alloc(AllocatedInst::Label(done)));
                            counters.branches += 2;
                        }
                    }
                }
                AirOp::Select {
                    ty: AirScalarType::Double,
                    condition,
                    if_true,
                    if_false,
                    dst,
                } => {
                    let shape = emit_condition(
                        condition,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    let x_true = use_xmm(
                        inst_spill,
                        if_true.as_tmp().ok_or(X86LowerError::UnsupportedOp {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "Double Select requires XMM if_true",
                        })?,
                        block.air_index,
                        op_idx,
                    )?;
                    let x_false = use_xmm(
                        inst_spill,
                        if_false.as_tmp().ok_or(X86LowerError::UnsupportedOp {
                            block: block.air_index,
                            inst: op_idx,
                            detail: "Double Select requires XMM if_false",
                        })?,
                        block.air_index,
                        op_idx,
                    )?;
                    let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                    let true_lbl = Label(next_internal_label);
                    let done_lbl = Label(next_internal_label + 1);
                    next_internal_label += 2;
                    emit_cond_branch_taken_only(
                        shape,
                        true_lbl,
                        &mut next_internal_label,
                        &mut counters,
                        &mut steps,
                    );
                    if x_false != x_dst {
                        steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                            dst: Place::Xmm(x_dst),
                            src: Place::Xmm(x_false),
                        }));
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Jump { target: done_lbl }));
                    steps.push(LowerStep::Alloc(AllocatedInst::Label(true_lbl)));
                    if x_true != x_dst {
                        steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                            dst: Place::Xmm(x_dst),
                            src: Place::Xmm(x_true),
                        }));
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Label(done_lbl)));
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
                    let shape = emit_condition(
                        condition,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    let true_place = operand_place(inst_spill, if_true, block.air_index, op_idx)?;
                    let false_place = operand_place(inst_spill, if_false, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    let true_lbl = Label(next_internal_label);
                    let done_lbl = Label(next_internal_label + 1);
                    next_internal_label += 2;
                    emit_cond_branch_taken_only(
                        shape,
                        true_lbl,
                        &mut next_internal_label,
                        &mut counters,
                        &mut steps,
                    );
                    if false_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: false_place,
                        }));
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Jump { target: done_lbl }));
                    steps.push(LowerStep::Alloc(AllocatedInst::Label(true_lbl)));
                    if true_place != Place::Reg(r_dst) || width == GprWidth::W32 {
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width,
                            dst: Place::Reg(r_dst),
                            src: true_place,
                        }));
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Label(done_lbl)));
                    counters.branches += 1;
                }
                AirOp::Check {
                    condition,
                    stackmap,
                } => {
                    let shape = emit_condition(
                        condition,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    let slow_lbl = Label(next_internal_label);
                    next_internal_label += 1;
                    emit_cond_branch_taken_only(
                        shape,
                        slow_lbl,
                        &mut next_internal_label,
                        &mut counters,
                        &mut steps,
                    );
                    let origin = origin_for(block.air_index, op_idx, b3_val, Some(stackmap));
                    slow_stubs.push(PendingSlowStub {
                        label: slow_lbl,
                        reason: SlowExit::Host("b3_check"),
                        air_block: block.air_index,
                        b3_value: b3_val,
                        origin,
                        stackmap_index: Some(stackmap),
                    });
                }
                AirOp::CheckAlwaysExit { stackmap } => {
                    let reason = SlowExit::Host("b3_check_always_exit");
                    let origin = origin_for(block.air_index, op_idx, b3_val, Some(stackmap));
                    steps.push(LowerStep::Alloc(AllocatedInst::SlowExit(reason)));
                    inline_slow_records.push((
                        block.air_index,
                        b3_val,
                        origin,
                        Some(stackmap),
                        reason,
                    ));
                    counters.slow_exits += 1;
                }
                AirOp::AbiMove { call, move_index } => {
                    let call_info = compiled.selection.abi_calls().get(call as usize).ok_or(
                        X86LowerError::UnsupportedCall("selected Air call index is out of range"),
                    )?;
                    let slots = abi_call_move_slots(&call_info.lowering);
                    let Some(Some(mov)) = slots.get(move_index as usize) else {
                        return Err(X86LowerError::UnsupportedCall(
                            "ABI move index does not name a selected call move",
                        ));
                    };
                    let compiled_call = compiled.abi_calls.get(call as usize).ok_or(
                        X86LowerError::UnsupportedCall("compiled ABI call index is out of range"),
                    )?;
                    emit_abi_move(
                        *mov,
                        compiled_call,
                        inst_spill,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    counters.abi_moves_lowered += 1;
                }
                AirOp::CCall { call } => {
                    let call_info = compiled.selection.abi_calls().get(call as usize).ok_or(
                        X86LowerError::UnsupportedCall("selected Air call index is out of range"),
                    )?;
                    let compiled_call = compiled.abi_calls.get(call as usize).ok_or(
                        X86LowerError::UnsupportedCall("compiled ABI call index is out of range"),
                    )?;
                    let callee = call_info
                        .lowering
                        .call
                        .operands
                        .iter()
                        .find_map(|op| match op {
                            CCallOperand::Callee(callee) => Some(*callee),
                            _ => None,
                        })
                        .ok_or(X86LowerError::UnsupportedCall(
                            "selected ABI call has no callee operand",
                        ))?;
                    let stackmap = compiled_call.stackmap;
                    let origin = origin_for(block.air_index, op_idx, b3_val, Some(stackmap));
                    let (target, checked_reg) = match callee {
                        CCallee::Tmp { tmp, width: 8 } => {
                            let reg = use_gpr(inst_spill, tmp, block.air_index, op_idx)?;
                            (CallTarget::Reg(reg), Some(reg))
                        }
                        CCallee::Tmp { .. } => {
                            return Err(X86LowerError::UnsupportedCall(
                                "callee temporary must be a 64-bit GP register",
                            ));
                        }
                        CCallee::Addr { base, offset } => {
                            let base = use_gpr(inst_spill, base, block.air_index, op_idx)?;
                            let disp = i32::try_from(offset).map_err(|_| {
                                X86LowerError::UnsupportedCall(
                                    "callee address displacement exceeds i32",
                                )
                            })?;
                            (CallTarget::Addr { base, disp }, None)
                        }
                        CCallee::Index {
                            base,
                            index,
                            scale,
                            offset,
                        } => {
                            let base = use_gpr(inst_spill, base, block.air_index, op_idx)?;
                            let index = use_gpr(inst_spill, index, block.air_index, op_idx)?;
                            if !matches!(scale, 1 | 2 | 4 | 8) {
                                return Err(X86LowerError::UnsupportedCall(
                                    "callee index scale must be 1, 2, 4, or 8",
                                ));
                            }
                            let disp = i32::try_from(offset).map_err(|_| {
                                X86LowerError::UnsupportedCall(
                                    "callee index displacement exceeds i32",
                                )
                            })?;
                            (
                                CallTarget::Index {
                                    base,
                                    index,
                                    scale,
                                    disp,
                                },
                                None,
                            )
                        }
                        CCallee::BigImm { value } => {
                            // Any palette register that is dead at the call is a
                            // valid target scratch; a callee-saved choice is
                            // already preserved by the prologue.
                            let scratch = pick_gp_scratch(allowed_gp_mask, gp_live_mask, &[])
                                .ok_or(X86LowerError::UnsupportedCall(
                                    "no dead scratch register for an absolute host target",
                                ))?;
                            steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                width: GprWidth::W64,
                                dst: Place::Reg(scratch),
                                src: Place::Imm(value),
                            }));
                            // A nonzero absolute host target is statically
                            // non-null. Only a zero BigImm needs the cold check.
                            (CallTarget::Reg(scratch), (value == 0).then_some(scratch))
                        }
                        CCallee::Imm | CCallee::Address => {
                            return Err(X86LowerError::UnsupportedCall(
                                "callee immediate and base-less address forms are not lowerable",
                            ));
                        }
                    };
                    if let Some(reg) = checked_reg {
                        let cold = Label(next_internal_label);
                        next_internal_label += 1;
                        steps.push(LowerStep::Alloc(AllocatedInst::Cmp {
                            width: GprWidth::W64,
                            left: Place::Reg(reg),
                            right: Place::Imm(0),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                            condition: Condition::Equal,
                            target: cold,
                        }));
                        slow_stubs.push(PendingSlowStub {
                            label: cold,
                            reason: SlowExit::Host("b3_call_null"),
                            air_block: block.air_index,
                            b3_value: b3_val,
                            origin,
                            stackmap_index: Some(stackmap),
                        });
                        counters.branches += 1;
                    }
                    steps.push(LowerStep::Raw(GprInst::Call(target)));
                    counters.abi_calls_lowered += 1;
                }
                AirOp::CheckedBinary {
                    op: chk_op @ (Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul),
                    ty,
                    lhs,
                    rhs,
                    dst,
                    stackmap,
                } => {
                    let width = gpr_width_of_scalar(ty)?;
                    let r_lhs = use_gpr(inst_spill, lhs, block.air_index, op_idx)?;
                    let rhs_place = operand_place(inst_spill, rhs, block.air_index, op_idx)?;
                    let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                    emit_two_address_int_binop(
                        chk_op,
                        width,
                        r_dst,
                        r_lhs,
                        rhs_place,
                        allowed_gp_mask,
                        gp_live_mask,
                        block.air_index,
                        op_idx,
                        &mut steps,
                    )?;
                    let slow_lbl = Label(next_internal_label);
                    next_internal_label += 1;
                    let reason = match width {
                        GprWidth::W32 => SlowExit::Int32Overflow,
                        GprWidth::W64 => SlowExit::Host("int64_overflow"),
                        _ => unreachable!(),
                    };
                    steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                        condition: Condition::Overflow,
                        target: slow_lbl,
                    }));
                    let origin = origin_for(block.air_index, op_idx, b3_val, Some(stackmap));
                    slow_stubs.push(PendingSlowStub {
                        label: slow_lbl,
                        reason,
                        air_block: block.air_index,
                        b3_value: b3_val,
                        origin,
                        stackmap_index: Some(stackmap),
                    });
                    counters.branches += 1;
                }
                AirOp::Load { addr, meta, dst } => {
                    let heap_cfg = options.heap.expect("validated upfront");
                    let (base, index, scale, offset) = match addr {
                        AirAddress::Base { base, offset } => (base, None, 1u8, offset),
                        AirAddress::Index {
                            base,
                            index,
                            scale,
                            offset,
                        } => (base, Some(index), scale, offset),
                    };
                    let r_base = use_gpr(inst_spill, base, block.air_index, op_idx)?;
                    let width_bytes = match meta.access_type {
                        Type::Int32 => 4u32,
                        Type::Int64 | Type::Double => 8u32,
                        _ => {
                            return Err(X86LowerError::UnsupportedHeapAccess(
                                "unsupported heap Load type",
                            ));
                        }
                    };
                    if meta.access_type == Type::Double && index.is_some() {
                        return Err(X86LowerError::UnsupportedHeapAccess(
                            "indexed Double heap Load has no scalar SIB encoding",
                        ));
                    }
                    let origin = origin_for(block.air_index, op_idx, b3_val, None);
                    let r_index = if let Some(index) = index {
                        let r_index = use_gpr(inst_spill, index, block.air_index, op_idx)?;
                        emit_indexed_heap_bounds(
                            r_base,
                            r_index,
                            scale,
                            offset,
                            width_bytes,
                            heap_cfg.bound_bytes,
                            allowed_gp_mask,
                            gp_live_mask,
                            block.air_index,
                            op_idx,
                            b3_val,
                            origin,
                            &mut next_internal_label,
                            &mut slow_stubs,
                            &mut counters,
                            &mut steps,
                        )?;
                        Some(r_index)
                    } else {
                        let max_base = heap_cfg
                            .bound_bytes
                            .checked_sub((offset as u32).saturating_add(width_bytes))
                            .ok_or(X86LowerError::UnsupportedHeapAccess(
                                "heap Load offset exceeds bound_bytes",
                            ))?;
                        let oob_lbl = Label(next_internal_label);
                        next_internal_label += 1;
                        steps.push(LowerStep::Alloc(AllocatedInst::Cmp {
                            width: GprWidth::W64,
                            left: Place::Reg(r_base),
                            right: Place::Imm(i64::from(max_base)),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                            condition: Condition::Above,
                            target: oob_lbl,
                        }));
                        slow_stubs.push(PendingSlowStub {
                            label: oob_lbl,
                            reason: SlowExit::Host("b3_heap_oob"),
                            air_block: block.air_index,
                            b3_value: b3_val,
                            origin,
                            stackmap_index: None,
                        });
                        counters.branches += 1;
                        None
                    };
                    match meta.access_type {
                        Type::Int32 => {
                            let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                            if let Some(r_index) = r_index {
                                steps.push(LowerStep::Raw(GprInst::LoadIndexed {
                                    width: GprWidth::W32,
                                    dst: r_dst,
                                    base: r_base,
                                    index: r_index,
                                    scale,
                                    disp: offset,
                                }));
                            } else {
                                steps.push(LowerStep::Raw(GprInst::Load {
                                    width: GprWidth::W32,
                                    dst: r_dst,
                                    base: r_base,
                                    disp: offset,
                                }));
                            }
                        }
                        Type::Int64 => {
                            let r_dst = def_gpr(inst_spill, dst, block.air_index, op_idx)?;
                            if let Some(r_index) = r_index {
                                steps.push(LowerStep::Raw(GprInst::LoadIndexed {
                                    width: GprWidth::W64,
                                    dst: r_dst,
                                    base: r_base,
                                    index: r_index,
                                    scale,
                                    disp: offset,
                                }));
                            } else {
                                steps.push(LowerStep::Raw(GprInst::Load {
                                    width: GprWidth::W64,
                                    dst: r_dst,
                                    base: r_base,
                                    disp: offset,
                                }));
                            }
                        }
                        Type::Double => {
                            let x_dst = def_xmm(inst_spill, dst, block.air_index, op_idx)?;
                            steps.push(LowerStep::Raw(GprInst::FpMove {
                                dst: x_dst,
                                src: FpOperand::Memory {
                                    base: r_base,
                                    disp: offset,
                                },
                            }));
                        }
                        _ => unreachable!(),
                    }
                    counters.heap_loads_lowered += 1;
                }
                AirOp::Store { value, addr, meta } => {
                    let heap_cfg = options.heap.expect("validated upfront");
                    let (base, index, scale, offset) = match addr {
                        AirAddress::Base { base, offset } => (base, None, 1u8, offset),
                        AirAddress::Index {
                            base,
                            index,
                            scale,
                            offset,
                        } => (base, Some(index), scale, offset),
                    };
                    let r_base = use_gpr(inst_spill, base, block.air_index, op_idx)?;
                    let width_bytes = match meta.access_type {
                        Type::Int32 => 4u32,
                        Type::Int64 | Type::Double => 8u32,
                        _ => {
                            return Err(X86LowerError::UnsupportedHeapAccess(
                                "unsupported heap Store type",
                            ));
                        }
                    };
                    if meta.access_type == Type::Double && index.is_some() {
                        return Err(X86LowerError::UnsupportedHeapAccess(
                            "indexed Double heap Store has no scalar SIB encoding",
                        ));
                    }
                    let origin = origin_for(block.air_index, op_idx, b3_val, None);
                    let r_index = if let Some(index) = index {
                        let r_index = use_gpr(inst_spill, index, block.air_index, op_idx)?;
                        emit_indexed_heap_bounds(
                            r_base,
                            r_index,
                            scale,
                            offset,
                            width_bytes,
                            heap_cfg.bound_bytes,
                            allowed_gp_mask,
                            gp_live_mask,
                            block.air_index,
                            op_idx,
                            b3_val,
                            origin,
                            &mut next_internal_label,
                            &mut slow_stubs,
                            &mut counters,
                            &mut steps,
                        )?;
                        Some(r_index)
                    } else {
                        let max_base = heap_cfg
                            .bound_bytes
                            .checked_sub((offset as u32).saturating_add(width_bytes))
                            .ok_or(X86LowerError::UnsupportedHeapAccess(
                                "heap Store offset exceeds bound_bytes",
                            ))?;
                        let oob_lbl = Label(next_internal_label);
                        next_internal_label += 1;
                        steps.push(LowerStep::Alloc(AllocatedInst::Cmp {
                            width: GprWidth::W64,
                            left: Place::Reg(r_base),
                            right: Place::Imm(i64::from(max_base)),
                        }));
                        steps.push(LowerStep::Alloc(AllocatedInst::Branch {
                            condition: Condition::Above,
                            target: oob_lbl,
                        }));
                        slow_stubs.push(PendingSlowStub {
                            label: oob_lbl,
                            reason: SlowExit::Host("b3_heap_oob"),
                            air_block: block.air_index,
                            b3_value: b3_val,
                            origin,
                            stackmap_index: None,
                        });
                        counters.branches += 1;
                        None
                    };
                    match meta.access_type {
                        Type::Int32 | Type::Int64 => {
                            let width = if meta.access_type == Type::Int32 {
                                GprWidth::W32
                            } else {
                                GprWidth::W64
                            };
                            match value {
                                AirOperand::Tmp(src_tmp) => {
                                    let r_src =
                                        use_gpr(inst_spill, src_tmp, block.air_index, op_idx)?;
                                    if let Some(r_index) = r_index {
                                        steps.push(LowerStep::Raw(GprInst::StoreIndexed {
                                            width,
                                            src: r_src,
                                            base: r_base,
                                            index: r_index,
                                            scale,
                                            disp: offset,
                                        }));
                                    } else {
                                        steps.push(LowerStep::Raw(GprInst::Store {
                                            width,
                                            src: r_src,
                                            base: r_base,
                                            disp: offset,
                                        }));
                                    }
                                }
                                AirOperand::Imm32(v) => {
                                    let busy = [r_base, r_index.unwrap_or(r_base)];
                                    let (sc, borrowed) =
                                        pick_or_borrow_gp(allowed_gp_mask, gp_live_mask, &busy)
                                            .ok_or(X86LowerError::NoScratchForTwoAddress {
                                                block: block.air_index,
                                                inst: op_idx,
                                                detail: "no scratch for immediate heap Store",
                                            })?;
                                    if borrowed {
                                        steps.push(LowerStep::Raw(GprInst::Push(sc)));
                                    }
                                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                        width,
                                        dst: Place::Reg(sc),
                                        src: Place::Imm(i64::from(v)),
                                    }));
                                    if let Some(r_index) = r_index {
                                        steps.push(LowerStep::Raw(GprInst::StoreIndexed {
                                            width,
                                            src: sc,
                                            base: r_base,
                                            index: r_index,
                                            scale,
                                            disp: offset,
                                        }));
                                    } else {
                                        steps.push(LowerStep::Raw(GprInst::Store {
                                            width,
                                            src: sc,
                                            base: r_base,
                                            disp: offset,
                                        }));
                                    }
                                    if borrowed {
                                        steps.push(LowerStep::Raw(GprInst::Pop(sc)));
                                    }
                                }
                                AirOperand::Imm64(v) => {
                                    let busy = [r_base, r_index.unwrap_or(r_base)];
                                    let (sc, borrowed) =
                                        pick_or_borrow_gp(allowed_gp_mask, gp_live_mask, &busy)
                                            .ok_or(X86LowerError::NoScratchForTwoAddress {
                                                block: block.air_index,
                                                inst: op_idx,
                                                detail: "no scratch for immediate heap Store",
                                            })?;
                                    if borrowed {
                                        steps.push(LowerStep::Raw(GprInst::Push(sc)));
                                    }
                                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                        width,
                                        dst: Place::Reg(sc),
                                        src: Place::Imm(v),
                                    }));
                                    if let Some(r_index) = r_index {
                                        steps.push(LowerStep::Raw(GprInst::StoreIndexed {
                                            width,
                                            src: sc,
                                            base: r_base,
                                            index: r_index,
                                            scale,
                                            disp: offset,
                                        }));
                                    } else {
                                        steps.push(LowerStep::Raw(GprInst::Store {
                                            width,
                                            src: sc,
                                            base: r_base,
                                            disp: offset,
                                        }));
                                    }
                                    if borrowed {
                                        steps.push(LowerStep::Raw(GprInst::Pop(sc)));
                                    }
                                }
                            }
                        }
                        Type::Double => {
                            let src_tmp = value.as_tmp().ok_or(X86LowerError::UnsupportedOp {
                                block: block.air_index,
                                inst: op_idx,
                                detail: "Double heap Store requires XMM temporary source",
                            })?;
                            let x_src = use_xmm(inst_spill, src_tmp, block.air_index, op_idx)?;
                            steps.push(LowerStep::Raw(GprInst::FpStore {
                                src: x_src,
                                base: r_base,
                                disp: offset,
                            }));
                        }
                        _ => unreachable!(),
                    }
                    counters.heap_stores_lowered += 1;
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
                        steps.push(LowerStep::Alloc(AllocatedInst::Jump {
                            target: Label(target),
                        }));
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
                            steps.push(LowerStep::Alloc(AllocatedInst::Jump {
                                target: Label(taken),
                            }));
                            counters.branches += 1;
                        }
                    } else {
                        let shape = emit_condition(
                            condition,
                            inst_spill,
                            allowed_gp_mask,
                            gp_live_mask,
                            block.air_index,
                            op_idx,
                            &mut steps,
                        )?;
                        emit_cond_branch_to_labels(
                            shape,
                            Label(taken),
                            Label(not_taken),
                            next_block_index.map(Label),
                            &mut counters,
                            &mut steps,
                        );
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
                        match ty {
                            AirScalarType::Double => {
                                let x_val = use_xmm(inst_spill, tmp, block.air_index, op_idx)?;
                                if x_val != Xmm::Xmm0 {
                                    steps.push(LowerStep::Alloc(AllocatedInst::FpMove {
                                        dst: Place::Xmm(Xmm::Xmm0),
                                        src: Place::Xmm(x_val),
                                    }));
                                }
                            }
                            AirScalarType::Int32 | AirScalarType::Int64 => {
                                let width = gpr_width_of_scalar(ty)?;
                                let r_val = use_gpr(inst_spill, tmp, block.air_index, op_idx)?;
                                if r_val != Gpr::Rax || width == GprWidth::W32 {
                                    steps.push(LowerStep::Alloc(AllocatedInst::Move {
                                        width,
                                        dst: Place::Reg(Gpr::Rax),
                                        src: Place::Reg(r_val),
                                    }));
                                }
                            }
                            AirScalarType::Float => {
                                return Err(X86LowerError::UnsupportedType(ty));
                            }
                        }
                    }
                    for save in &compiled.callee_saves.saves {
                        tick(&mut tracker, &mut counters)?;
                        let reg = gpr_checked(save.register)?;
                        let disp = i32::try_from(save.offset_from_fp).map_err(|_| {
                            X86LowerError::FrameOffsetOutOfRange(save.offset_from_fp)
                        })?;
                        steps.push(LowerStep::Alloc(AllocatedInst::Move {
                            width: GprWidth::W64,
                            dst: Place::Reg(reg),
                            src: Place::Stack {
                                disp,
                                byte_size: save.byte_size,
                            },
                        }));
                        counters.callee_save_moves += 1;
                    }
                    steps.push(LowerStep::Alloc(AllocatedInst::Return));
                }
                _ => {
                    return Err(X86LowerError::UnsupportedOp {
                        block: block.air_index,
                        inst: op_idx,
                        detail: "Air operation is outside the x86-64 scalar adapter subset",
                    });
                }
            }

            if !is_terminal {
                emit_spill_moves(
                    &inst_spill.spills,
                    &compiled.allocation,
                    &mut steps,
                    &mut tracker,
                    &mut counters,
                    false,
                )?;
            }
        }
    }

    // Emit out-of-line slow-exit stubs in exact order so `encoded.slow_exits`
    // pairs 1-to-1 with `slow_exit_map`.
    let mut slow_meta: Vec<(u32, ValueId, Origin, Option<u32>, SlowExit)> = inline_slow_records;
    for stub in slow_stubs {
        tick(&mut tracker, &mut counters)?;
        steps.push(LowerStep::Alloc(AllocatedInst::Label(stub.label)));
        steps.push(LowerStep::Alloc(AllocatedInst::SlowExit(stub.reason)));
        slow_meta.push((
            stub.air_block,
            stub.b3_value,
            stub.origin,
            stub.stackmap_index,
            stub.reason,
        ));
        counters.slow_exits += 1;
    }

    let frame_arg = framed.then_some(&compiled.frame);
    let (allocated_insts, gpr_insts) = lower_steps_to_gpr(&steps, frame_arg)?;
    let call_sites = build_call_sites(compiled, &gpr_insts)?;
    let encoded = encode_gpr(&gpr_insts)?;

    let mut slow_exit_map = Vec::with_capacity(encoded.slow_exits.len());
    for (idx, (branch, (air_block, b3_value, origin, stackmap_index, _))) in
        encoded.slow_exits.iter().zip(slow_meta).enumerate()
    {
        slow_exit_map.push(X86SlowExitRecord {
            slow_index: idx,
            reason: branch.reason,
            air_block,
            b3_value,
            origin,
            stackmap_index,
            branch_offset: branch.branch_offset,
            disp32_offset: branch.disp32_offset,
            next_ip_offset: branch.next_ip_offset,
        });
    }

    counters.allocated_insts = allocated_insts.len();
    counters.gpr_insts = gpr_insts.len();
    counters.encoded_bytes = encoded.bytes.len();

    let mut lowered = X86LoweredProcedure {
        compiled: compiled.clone(),
        return_type,
        framed,
        frame: compiled.frame.clone(),
        heap_config: options.heap,
        heap_summary,
        allocated_insts,
        gpr_insts,
        encoded,
        slow_exit_map,
        call_sites,
        counters,
    };

    if options.verify_decode {
        let decoded = lowered.decode_emitted_bytes()?;
        lowered.counters.decoded_insts = decoded.len();
    }

    Ok(lowered)
}

/// Lower an already-allocated [`CompiledAir`] procedure with default options
/// and an explicit [`WorkBudget`].
pub fn lower_compiled_air_to_x86_64_with_budget(
    compiled: &CompiledAir,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    lower_compiled_air_to_x86_64_with_options(compiled, None, X86AdapterOptions::default(), budget)
}

/// Lower an already-allocated [`CompiledAir`] procedure with [`WorkBudget::DEFAULT`].
pub fn lower_compiled_air_to_x86_64(
    compiled: &CompiledAir,
) -> Result<X86LoweredProcedure, X86LowerError> {
    lower_compiled_air_to_x86_64_with_budget(compiled, WorkBudget::DEFAULT)
}

/// Convenience end-to-end whole-procedure integer pipeline (empty FP palette).
pub fn compile_b3_to_x86_64(
    proc: &mut Procedure,
    gp_palette: &[u32],
    opt_config: Option<PipelineConfig>,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    compile_b3_to_x86_64_mixed(
        proc,
        gp_palette,
        &[],
        opt_config,
        X86AdapterOptions::default(),
        budget,
    )
}

/// Full end-to-end mixed-bank (GP + FP) and optional checked-heap B3-to-x86-64
/// pipeline: optional B3 optimization -> B3-to-Air selection -> mixed-bank
/// allocation/spill-rewrite/callee-save/frame-layout -> checked x86-64
/// lowering, encoding, and independent decode verification.
pub fn compile_b3_to_x86_64_mixed(
    proc: &mut Procedure,
    gp_palette: &[u32],
    fp_palette: &[u32],
    opt_config: Option<PipelineConfig>,
    options: X86AdapterOptions,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    if let Some(cfg) = opt_config {
        let _ = optimize_procedure(proc, cfg)?;
    } else {
        let _ = lower_switches_to_branches_with_budget(proc, budget)?;
    }
    let selection = select_b3_to_air(proc, budget)?;
    let compiled = selection.compile_allocated(gp_palette, fp_palette)?;
    lower_compiled_air_to_x86_64_with_options(&compiled, Some(proc), options, budget)
}

/// End-to-end mixed-bank compilation that selects listed B3 `Patchpoint`
/// values as scalar Linux x86-64 System V ABI calls before allocation and
/// checked lowering.
#[allow(clippy::too_many_arguments)]
pub fn compile_b3_to_x86_64_with_abi_calls(
    proc: &mut Procedure,
    gp_palette: &[u32],
    fp_palette: &[u32],
    opt_config: Option<PipelineConfig>,
    calls: &[AirAbiCallSpec],
    options: X86AdapterOptions,
    budget: WorkBudget,
) -> Result<X86LoweredProcedure, X86LowerError> {
    if let Some(cfg) = opt_config {
        let _ = optimize_procedure(proc, cfg)?;
    } else {
        let _ = lower_switches_to_branches_with_budget(proc, budget)?;
    }
    let selection = select_b3_to_air_with_abi_calls(proc, budget, calls)?;
    let compiled = selection.compile_allocated(gp_palette, fp_palette)?;
    lower_compiled_air_to_x86_64_with_options(&compiled, Some(proc), options, budget)
}

fn seed_machine_heap(
    machine: &mut Machine,
    lowered: &X86LoweredProcedure,
    init_memory: &[u8],
) -> std::collections::BTreeMap<i64, u64> {
    let mut seeded = std::collections::BTreeMap::new();
    if init_memory.is_empty() || lowered.heap_summary.slots.is_empty() {
        return seeded;
    }
    let limit = init_memory.len().min(MODEL_MEMORY_WINDOW as usize);
    for addr in 0..limit {
        let mut buf = [0u8; 8];
        let avail = (init_memory.len() - addr).min(8);
        buf[..avail].copy_from_slice(&init_memory[addr..addr + avail]);
        let word = u64::from_le_bytes(buf);
        machine.memory.insert(addr as i64, word);
        seeded.insert(addr as i64, word);
    }
    seeded
}

fn infer_store_width(
    addr: i64,
    lowered: &X86LoweredProcedure,
    args: &[i64],
    mem_len: usize,
) -> Option<usize> {
    let store_slots: Vec<_> = lowered
        .heap_summary
        .slots
        .iter()
        .filter(|s| s.is_store)
        .collect();
    if store_slots.is_empty() {
        return None;
    }
    let first_w = store_slots[0].width_bytes;
    if store_slots.iter().all(|s| s.width_bytes == first_w) {
        return Some(first_w as usize);
    }
    let mut bases: Vec<i64> = Vec::new();
    for &arg in args {
        if arg >= 0 && (arg as usize) < mem_len && !bases.contains(&arg) {
            bases.push(arg);
        }
    }
    if !bases.contains(&0) {
        bases.push(0);
    }
    for &base in &bases {
        for slot in &store_slots {
            if base.saturating_add(i64::from(slot.offset)) == addr {
                return Some(slot.width_bytes as usize);
            }
        }
    }
    // Fallback for computed bases: prefer 8-byte width when 8-byte aligned.
    if addr % 8 == 0 && store_slots.iter().any(|s| s.width_bytes == 8) {
        Some(8)
    } else {
        Some(first_w as usize)
    }
}

fn reconstruct_final_memory(
    machine: &Machine,
    seeded: &std::collections::BTreeMap<i64, u64>,
    lowered: &X86LoweredProcedure,
    args: &[i64],
    init_memory: &[u8],
) -> Vec<u8> {
    let mut out = init_memory.to_vec();
    if out.is_empty() || lowered.heap_summary.slots.is_empty() {
        return out;
    }
    for (&addr, &word) in &machine.memory {
        if addr < 0 || seeded.get(&addr).copied() == Some(word) {
            continue;
        }
        let Some(width) = infer_store_width(addr, lowered, args, out.len()) else {
            continue;
        };
        let start = addr as usize;
        if start.saturating_add(width) > out.len() {
            continue;
        }
        match width {
            4 => out[start..start + 4].copy_from_slice(&(word as u32).to_le_bytes()),
            8 => out[start..start + 8].copy_from_slice(&word.to_le_bytes()),
            _ => {}
        }
    }
    out
}

fn model_gpr(index: u32) -> Result<Gpr, X86ModelError> {
    gpr_from_index(index)
        .map_err(|_| X86ModelError::Model(ModelError::Unsupported("an invalid host-call GPR")))
}

fn model_xmm(index: u32) -> Result<Xmm, X86ModelError> {
    xmm_from_index(index)
        .map_err(|_| X86ModelError::Model(ModelError::Unsupported("an invalid host-call XMM")))
}

/// Emit the model-only body of one deterministic host callee. The body reads
/// the ABI argument locations, computes the same tag/argument mixing as the B3
/// reference patchpoint, writes the ABI result locations, and clobbers scalar
/// caller-saved registers. It is never encoded or executed as generated code.
fn emit_host_stub(
    out: &mut Vec<GprInst>,
    site: &X86CallSite,
    after: Label,
) -> Result<(), X86ModelError> {
    const MIX: u64 = 0x9e37_79b9_7f4a_7c15;
    // r10 = acc, r11 = argument/element temp, r9 = tuple element constant.
    out.push(GprInst::Move {
        width: GprWidth::W64,
        dst: Gpr::R10,
        src: GprOperand::Imm((u64::from(site.tag).wrapping_mul(MIX)) as i64),
    });
    for place in &site.arguments {
        match *place {
            CPlace::Reg { tmp, width: _ } => match tmp.bank {
                Bank::Gp => out.push(GprInst::Move {
                    width: GprWidth::W64,
                    dst: Gpr::R11,
                    src: GprOperand::Reg(model_gpr(tmp.index)?),
                }),
                Bank::Fp => {
                    out.push(GprInst::FpStore {
                        src: model_xmm(tmp.index)?,
                        base: Gpr::Rsp,
                        disp: -8,
                    });
                    out.push(GprInst::Load {
                        width: GprWidth::W64,
                        dst: Gpr::R11,
                        base: Gpr::Rsp,
                        disp: -8,
                    });
                }
            },
            CPlace::Stack { slot, .. } => {
                let address =
                    site.call_arg_addresses
                        .get(slot as usize)
                        .ok_or(X86ModelError::Model(ModelError::Unsupported(
                            "an outgoing call stack slot",
                        )))?;
                out.push(GprInst::Load {
                    width: GprWidth::W64,
                    dst: Gpr::R11,
                    base: Gpr::Rbp,
                    disp: address.offset_from_fp,
                });
            }
        }
        let width = match *place {
            CPlace::Reg { width, .. } | CPlace::Stack { width, .. } => width,
        };
        if width == 4 {
            out.push(GprInst::Move {
                width: GprWidth::W32,
                dst: Gpr::R11,
                src: GprOperand::Reg(Gpr::R11),
            });
        }
        out.push(GprInst::Mul {
            width: GprWidth::W64,
            dst: Gpr::R10,
            src: GprOperand::Imm(31),
        });
        out.push(GprInst::Add {
            width: GprWidth::W64,
            dst: Gpr::R10,
            src: GprOperand::Reg(Gpr::R11),
        });
    }

    // All argument registers have been consumed; r9 is now free for the
    // tuple element mixing constant.
    out.push(GprInst::Move {
        width: GprWidth::W64,
        dst: Gpr::R9,
        src: GprOperand::Imm(MIX as i64),
    });
    let tuple = site.results.len() > 1;
    let mut result_gp = [false; 16];
    let mut result_fp = [false; 16];
    for (element, place) in site.results.iter().enumerate() {
        let source = if tuple {
            out.push(GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::R11,
                src: GprOperand::Reg(Gpr::R10),
            });
            if element != 0 {
                out.push(GprInst::Add {
                    width: GprWidth::W64,
                    dst: Gpr::R11,
                    src: GprOperand::Imm(element as i64),
                });
            }
            out.push(GprInst::Mul {
                width: GprWidth::W64,
                dst: Gpr::R11,
                src: GprOperand::Reg(Gpr::R9),
            });
            Gpr::R11
        } else {
            Gpr::R10
        };
        match *place {
            CPlace::Reg { tmp, width } => match tmp.bank {
                Bank::Gp => {
                    let dst = model_gpr(tmp.index)?;
                    out.push(GprInst::Move {
                        width: if width == 4 {
                            GprWidth::W32
                        } else {
                            GprWidth::W64
                        },
                        dst,
                        src: GprOperand::Reg(source),
                    });
                    result_gp[tmp.index as usize] = true;
                }
                Bank::Fp => {
                    let dst = model_xmm(tmp.index)?;
                    out.push(GprInst::Store {
                        width: GprWidth::W64,
                        src: source,
                        base: Gpr::Rsp,
                        disp: -8,
                    });
                    out.push(GprInst::FpMove {
                        dst,
                        src: FpOperand::Memory {
                            base: Gpr::Rsp,
                            disp: -8,
                        },
                    });
                    result_fp[tmp.index as usize] = true;
                }
            },
            CPlace::Stack { .. } => {
                return Err(X86ModelError::Model(ModelError::Unsupported(
                    "a stack ABI result",
                )));
            }
        }
    }

    for &reg in &SCALAR_CALLER_SAVES_GP {
        if !result_gp[reg as usize] {
            out.push(GprInst::Move {
                width: GprWidth::W64,
                dst: model_gpr(reg)?,
                src: GprOperand::Imm((0xCAFE_C10B_BE00_0000u64 | u64::from(reg)) as i64),
            });
        }
    }
    let clobber_fp: Vec<u32> = SCALAR_CALLER_SAVES_FP
        .iter()
        .copied()
        .filter(|&reg| !result_fp[reg as usize])
        .collect();
    if !clobber_fp.is_empty() {
        out.push(GprInst::Move {
            width: GprWidth::W64,
            dst: Gpr::R11,
            src: GprOperand::Imm(0x7ff8_0000_dead_0000u64 as i64),
        });
        out.push(GprInst::Store {
            width: GprWidth::W64,
            src: Gpr::R11,
            base: Gpr::Rsp,
            disp: -8,
        });
        for reg in clobber_fp {
            out.push(GprInst::FpMove {
                dst: model_xmm(reg)?,
                src: FpOperand::Memory {
                    base: Gpr::Rsp,
                    disp: -8,
                },
            });
        }
    }
    out.push(GprInst::Jump { target: after });
    Ok(())
}

/// Rewrite each encoded `call` into a model-only jump to a deterministic host
/// stub, preserving every original label so arbitrary surrounding control flow
/// still executes. The original encoded bytes are never mutated or executed.
fn expand_host_calls(
    program: &[GprInst],
    lowered: &X86LoweredProcedure,
) -> Result<Vec<GprInst>, X86ModelError> {
    let mut next_label = program
        .iter()
        .filter_map(|inst| match inst {
            GprInst::Label(label) => Some(label.0),
            _ => None,
        })
        .max()
        .map_or(1, |label| label + 1);
    let mut out = Vec::with_capacity(program.len() + lowered.call_sites.len() * 32);
    let mut pending = Vec::with_capacity(lowered.call_sites.len());
    let mut site_index = 0usize;
    for &inst in program {
        if matches!(inst, GprInst::Call(_)) {
            let site = lowered
                .call_sites
                .get(site_index)
                .ok_or(X86ModelError::Model(ModelError::Unsupported(
                    "a call without host-call metadata",
                )))?;
            let stub = Label(next_label);
            let after = Label(next_label + 1);
            next_label += 2;
            out.push(GprInst::Jump { target: stub });
            out.push(GprInst::Label(after));
            pending.push((stub, after, site));
            site_index += 1;
        } else {
            out.push(inst);
        }
    }
    if site_index != lowered.call_sites.len() {
        return Err(X86ModelError::Model(ModelError::Unsupported(
            "host-call metadata without a matching call instruction",
        )));
    }
    for (stub, after, site) in pending {
        out.push(GprInst::Label(stub));
        emit_host_stub(&mut out, site, after)?;
    }
    Ok(out)
}

fn host_call_value(machine: &Machine, site: &X86CallSite) -> Result<u64, X86ModelError> {
    let mut acc = u64::from(site.tag).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for place in &site.arguments {
        let bits = match *place {
            CPlace::Reg { tmp, width } => match tmp.bank {
                Bank::Gp => {
                    let raw = machine.regs[tmp.index as usize];
                    if width == 4 { raw & 0xffff_ffff } else { raw }
                }
                Bank::Fp => machine.fregs[tmp.index as usize],
            },
            CPlace::Stack {
                bank,
                offset: _,
                slot,
                width,
            } => {
                let address =
                    site.call_arg_addresses
                        .get(slot as usize)
                        .ok_or(X86ModelError::Model(ModelError::Unsupported(
                            "an outgoing call stack slot",
                        )))?;
                let raw = machine
                    .memory
                    .get(&(machine.register(Gpr::Rbp) as i64 + i64::from(address.offset_from_fp)))
                    .copied()
                    .unwrap_or(0);
                match bank {
                    Bank::Gp => {
                        if width == 4 {
                            raw & 0xffff_ffff
                        } else {
                            raw
                        }
                    }
                    Bank::Fp => raw,
                }
            }
        };
        acc = acc.wrapping_mul(31).wrapping_add(bits);
    }
    Ok(acc)
}

fn apply_host_call(machine: &mut Machine, site: &X86CallSite) -> Result<(), X86ModelError> {
    let acc = host_call_value(machine, site)?;
    let tuple = site.results.len() > 1;
    let mut result_gp = [false; 16];
    let mut result_fp = [false; 16];
    for (element, place) in site.results.iter().enumerate() {
        let element_acc = if tuple {
            acc.wrapping_add(element as u64)
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        } else {
            acc
        };
        match *place {
            CPlace::Reg { tmp, width } => match tmp.bank {
                Bank::Gp => {
                    machine.regs[tmp.index as usize] = if width == 4 {
                        u64::from(element_acc as u32)
                    } else {
                        element_acc
                    };
                    result_gp[tmp.index as usize] = true;
                }
                Bank::Fp => {
                    machine.fregs[tmp.index as usize] = ((element_acc as i64) as f64).to_bits();
                    result_fp[tmp.index as usize] = true;
                }
            },
            CPlace::Stack { .. } => {
                return Err(X86ModelError::Model(ModelError::Unsupported(
                    "a stack ABI result",
                )));
            }
        }
    }
    for &reg in &SCALAR_CALLER_SAVES_GP {
        if !result_gp[reg as usize] {
            machine.regs[reg as usize] = 0xCAFE_C10B_BE00_0000u64 | u64::from(reg);
        }
    }
    for &reg in &SCALAR_CALLER_SAVES_FP {
        if !result_fp[reg as usize] {
            machine.fregs[reg as usize] = 0x7ff8_0000_dead_0000u64 | u64::from(reg);
        }
    }
    Ok(())
}

fn execute_call_segment(
    machine: &mut Machine,
    program: &[GprInst],
    start: usize,
    end: usize,
) -> Result<bool, X86ModelError> {
    let mut slice: Vec<GprInst> = program[start..end].to_vec();
    let labels: std::collections::BTreeMap<u32, usize> = program
        .iter()
        .enumerate()
        .filter_map(|(index, inst)| match inst {
            GprInst::Label(label) => Some((label.0, index)),
            _ => None,
        })
        .collect();
    let mut present: std::collections::BTreeSet<u32> = slice
        .iter()
        .filter_map(|inst| match inst {
            GprInst::Label(label) => Some(label.0),
            _ => None,
        })
        .collect();
    let mut appended: std::collections::BTreeMap<u32, ()> = std::collections::BTreeMap::new();
    let mut index = 0usize;
    while index < slice.len() {
        let target = match slice[index] {
            GprInst::Branch { target, .. } | GprInst::Jump { target } => Some(target),
            _ => None,
        };
        if let Some(target) = target
            && !present.contains(&target.0)
        {
            if let Some(&target_index) = labels.get(&target.0)
                && let Some(GprInst::SlowExit(reason)) = program.get(target_index + 1)
            {
                if appended.insert(target.0, ()).is_none() {
                    slice.push(GprInst::Label(target));
                    slice.push(GprInst::SlowExit(*reason));
                    present.insert(target.0);
                }
            } else {
                return Err(X86ModelError::Model(ModelError::Unsupported(
                    "control flow across a host call with an FP result",
                )));
            }
        }
        index += 1;
    }
    match machine.execute(&slice) {
        Ok(()) => Ok(false),
        Err(ModelError::Unsupported("a slow exit")) => Ok(true),
        Err(err) => Err(X86ModelError::Model(err)),
    }
}

fn execute_with_host_calls(
    program: &[GprInst],
    lowered: &X86LoweredProcedure,
    machine: &mut Machine,
) -> Result<bool, X86ModelError> {
    let call_positions: Vec<usize> = program
        .iter()
        .enumerate()
        .filter_map(|(index, inst)| matches!(inst, GprInst::Call(_)).then_some(index))
        .collect();
    if call_positions.len() != lowered.call_sites.len() {
        return Err(X86ModelError::Model(ModelError::Unsupported(
            "a call program whose call sites do not match the lowered metadata",
        )));
    }
    let mut start = 0usize;
    for (site_index, &call_pos) in call_positions.iter().enumerate() {
        if execute_call_segment(machine, program, start, call_pos)? {
            return Ok(true);
        }
        if machine.returned {
            return Ok(false);
        }
        apply_host_call(machine, &lowered.call_sites[site_index])?;
        start = call_pos + 1;
    }
    execute_call_segment(machine, program, start, program.len())
}

fn has_fp_result(site: &X86CallSite) -> bool {
    site.results
        .iter()
        .any(|place| matches!(place, CPlace::Reg { tmp, .. } if tmp.bank == Bank::Fp))
}

fn execute_program_on_model(
    program: &[GprInst],
    lowered: &X86LoweredProcedure,
    args: &[i64],
    init_memory: &[u8],
) -> Result<(X86ModelOutcome, Machine), X86ModelError> {
    let mut machine = Machine::default();
    let initial_rsp = machine.register(Gpr::Rsp);
    let initial_rbp = machine.register(Gpr::Rbp);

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
    let seeded = seed_machine_heap(&mut machine, lowered, init_memory);

    let needs_fp_conversion = lowered.call_sites.iter().any(has_fp_result);
    if needs_fp_conversion {
        // A Double ABI result is `(acc as i64) as f64`, which needs an
        // integer-to-double conversion the encoded GPR subset cannot express.
        // The segmenting host model has direct register access for it.
        if execute_with_host_calls(program, lowered, &mut machine)? {
            return Ok((X86ModelOutcome::SlowExit, machine));
        }
    } else {
        let expanded;
        let model_program = if lowered.call_sites.is_empty() {
            program
        } else {
            expanded = expand_host_calls(program, lowered)?;
            expanded.as_slice()
        };
        match machine.execute(model_program) {
            Ok(()) => {}
            Err(ModelError::Unsupported("a slow exit")) => {
                return Ok((X86ModelOutcome::SlowExit, machine));
            }
            Err(err) => return Err(X86ModelError::Model(err)),
        }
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
    let xmm0_raw = machine.xmm(Xmm::Xmm0);
    let value = match lowered.return_type {
        None => None,
        Some(AirScalarType::Int32) => {
            if (rax_raw >> 32) != 0 {
                return Err(X86ModelError::Int32UpperBitsDirty { rax_raw });
            }
            Some(X86IntValue::I32(rax_raw as u32 as i32))
        }
        Some(AirScalarType::Int64) => Some(X86IntValue::I64(rax_raw as i64)),
        Some(AirScalarType::Double) => Some(X86IntValue::F64(xmm0_raw)),
        Some(other) => return Err(X86ModelError::UnsupportedReturnType(other)),
    };
    let final_memory = reconstruct_final_memory(&machine, &seeded, lowered, args, init_memory);

    Ok((
        X86ModelOutcome::Returned {
            value,
            rax_raw,
            xmm0_raw,
            rsp: final_rsp,
            rbp: final_rbp,
            final_memory,
        },
        machine,
    ))
}

/// Execute a lowered x86-64 procedure on the bounded architectural [`Machine`]
/// model with empty heap memory.
pub fn run_x86_64_model(
    lowered: &X86LoweredProcedure,
    args: &[i64],
) -> Result<X86ModelOutcome, X86ModelError> {
    let (outcome, _) = execute_program_on_model(&lowered.gpr_insts, lowered, args, &[])?;
    Ok(outcome)
}

/// Execute a lowered x86-64 procedure on the bounded architectural [`Machine`]
/// model with seeded heap memory.
pub fn run_x86_64_model_with_memory(
    lowered: &X86LoweredProcedure,
    args: &[i64],
    init_memory: &[u8],
) -> Result<X86ModelOutcome, X86ModelError> {
    let (outcome, _) = execute_program_on_model(&lowered.gpr_insts, lowered, args, init_memory)?;
    Ok(outcome)
}

/// Differential parity verifier comparing B3 reference evaluation
/// (`eval_procedure`), selected Air evaluation (`eval_air_selection`), lowered
/// x86-64 [`Machine`] execution, and independently decoded byte execution
/// (`decode_program`) across bounded `probes`.
pub fn verify_x86_64_parity(
    proc: &Procedure,
    lowered: &X86LoweredProcedure,
    probes: &[&[i64]],
    max_b3_steps: usize,
) -> Result<X86ParityReport, Box<X86ParityMismatch>> {
    verify_x86_64_parity_with_memory(proc, lowered, probes, &[], max_b3_steps)
}

/// Differential parity verifier with seeded heap memory comparing B3 reference
/// (`eval_procedure_with_memory`), selected Air (`eval_air_selection_with_memory`),
/// lowered x86-64 `Machine`, and independently decoded x86-64 bytes across
/// bounded `probes`.
pub fn verify_x86_64_parity_with_memory(
    proc: &Procedure,
    lowered: &X86LoweredProcedure,
    probes: &[&[i64]],
    init_memory: &[u8],
    max_b3_steps: usize,
) -> Result<X86ParityReport, Box<X86ParityMismatch>> {
    let decoded_program = lowered.decode_emitted_bytes().map_err(|err| {
        Box::new(X86ParityMismatch {
            probe_index: 0,
            args: Vec::new(),
            stage: "decode_bytes",
            detail: format!("independent decode failed: {err}"),
            b3_outcome: None,
            air_outcome: None,
            x86_outcome: None,
            encoded_bytes: lowered.encoded.bytes.len(),
            gpr_insts: lowered.gpr_insts.len(),
        })
    })?;

    let mut normal_returns = 0usize;
    let mut slow_exits = 0usize;
    let mut decoded_checks = 0usize;

    for (probe_index, &args) in probes.iter().enumerate() {
        let b3_out = if init_memory.is_empty() && lowered.heap_config.is_none() {
            eval_procedure(proc, args, max_b3_steps)
        } else {
            eval_procedure_with_memory(proc, args, init_memory, max_b3_steps)
        }
        .map_err(|err| {
            Box::new(X86ParityMismatch {
                probe_index,
                args: args.to_vec(),
                stage: "b3_eval",
                detail: format!("B3 reference evaluation failed: {err}"),
                b3_outcome: None,
                air_outcome: None,
                x86_outcome: None,
                encoded_bytes: lowered.encoded.bytes.len(),
                gpr_insts: lowered.gpr_insts.len(),
            })
        })?;

        let air_out = if init_memory.is_empty() && lowered.heap_config.is_none() {
            eval_air_selection(&lowered.compiled.selection, args, max_b3_steps)
        } else {
            eval_air_selection_with_memory(
                &lowered.compiled.selection,
                args,
                init_memory,
                max_b3_steps,
            )
        }
        .map_err(|err| {
            Box::new(X86ParityMismatch {
                probe_index,
                args: args.to_vec(),
                stage: "air_eval",
                detail: format!("Air selection evaluation failed: {err}"),
                b3_outcome: Some(Box::new(b3_out.clone())),
                air_outcome: None,
                x86_outcome: None,
                encoded_bytes: lowered.encoded.bytes.len(),
                gpr_insts: lowered.gpr_insts.len(),
            })
        })?;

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

        let x86_exec = execute_program_on_model(&lowered.gpr_insts, lowered, args, init_memory);
        match (&b3_out.termination, &x86_exec) {
            (
                EvalTermination::Returned(expected),
                Ok((
                    X86ModelOutcome::Returned {
                        value,
                        final_memory,
                        ..
                    },
                    lowered_machine,
                )),
            ) => {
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
                        x86_outcome: Some(x86_exec.map(|(o, _)| o)),
                        encoded_bytes: lowered.encoded.bytes.len(),
                        gpr_insts: lowered.gpr_insts.len(),
                    }));
                }
                if !init_memory.is_empty() && final_memory != &b3_out.final_memory {
                    return Err(Box::new(X86ParityMismatch {
                        probe_index,
                        args: args.to_vec(),
                        stage: "b3_vs_x86_memory",
                        detail: "final heap memory diverged between B3 and x86-64 model"
                            .to_string(),
                        b3_outcome: Some(Box::new(b3_out)),
                        air_outcome: Some(Box::new(air_out)),
                        x86_outcome: Some(x86_exec.map(|(o, _)| o)),
                        encoded_bytes: lowered.encoded.bytes.len(),
                        gpr_insts: lowered.gpr_insts.len(),
                    }));
                }

                // Independently verify decoded machine bytes match lowered execution!
                let decoded_exec =
                    execute_program_on_model(&decoded_program, lowered, args, init_memory);
                match decoded_exec {
                    Ok((
                        X86ModelOutcome::Returned {
                            value: dec_val,
                            final_memory: dec_mem,
                            ..
                        },
                        dec_machine,
                    )) => {
                        let callee_saves_match = LINUX_X64_CALLEE_SAVES.iter().all(|&cs| {
                            let gpr = Gpr::ALL[cs as usize];
                            dec_machine.register(gpr) == lowered_machine.register(gpr)
                        });
                        if &dec_val != value
                            || &dec_mem != final_memory
                            || dec_machine.register(Gpr::Rax) != lowered_machine.register(Gpr::Rax)
                            || dec_machine.register(Gpr::Rsp) != lowered_machine.register(Gpr::Rsp)
                            || dec_machine.register(Gpr::Rbp) != lowered_machine.register(Gpr::Rbp)
                            || dec_machine.xmm(Xmm::Xmm0) != lowered_machine.xmm(Xmm::Xmm0)
                            || !callee_saves_match
                        {
                            return Err(Box::new(X86ParityMismatch {
                                probe_index,
                                args: args.to_vec(),
                                stage: "lowered_vs_decoded",
                                detail: format!(
                                    "decoded bytes diverged from lowered program: lowered={value:?} decoded={dec_val:?}"
                                ),
                                b3_outcome: Some(Box::new(b3_out)),
                                air_outcome: Some(Box::new(air_out)),
                                x86_outcome: Some(x86_exec.map(|(o, _)| o)),
                                encoded_bytes: lowered.encoded.bytes.len(),
                                gpr_insts: lowered.gpr_insts.len(),
                            }));
                        }
                        decoded_checks += 1;
                    }
                    other => {
                        return Err(Box::new(X86ParityMismatch {
                            probe_index,
                            args: args.to_vec(),
                            stage: "decoded_exec_error",
                            detail: format!("decoded byte execution failed: {other:?}"),
                            b3_outcome: Some(Box::new(b3_out)),
                            air_outcome: Some(Box::new(air_out)),
                            x86_outcome: Some(x86_exec.map(|(o, _)| o)),
                            encoded_bytes: lowered.encoded.bytes.len(),
                            gpr_insts: lowered.gpr_insts.len(),
                        }));
                    }
                }
                normal_returns += 1;
            }
            (
                EvalTermination::SideExit { .. } | EvalTermination::Trapped { .. },
                Ok((X86ModelOutcome::SlowExit, _)),
            ) => {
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
                    x86_outcome: Some(x86_exec.map(|(o, _)| o)),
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
        decoded_checks,
        counters: lowered.counters,
        frame_size: lowered.frame.frame_size,
        encoded_bytes: lowered.encoded.bytes.len(),
    })
}
