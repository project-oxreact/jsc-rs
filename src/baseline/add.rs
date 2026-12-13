// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITAddGenerator.h,JITAddGenerator.cpp,
//     JITSubGenerator.h,JITSubGenerator.cpp,JITMathIC.h,JITMathICInlineResult.h,
//     JIT.h,JITInlines.h,JITOperations.cpp}
// See WEBKIT-LICENSES for complete original notices and terms.

use super::profile::{BinaryArithProfile, ObservedType, OperandTypes, SnippetOperand};
use super::{
    BytecodeIndex, FIRST_ARGUMENT_REGISTER, INVALID_VIRTUAL_REGISTER, OP_ADD, OP_SUB,
    VirtualRegister, is_valid_js_scalar, runtime_as_int32,
};
use crate::bytecode::{DecodeError, Instruction, Opcode, Value, Width, decode_at, instructions};
use crate::compiler::{BlockView, Script};
use crate::interpreter::RuntimeValue;
use crate::values::{Kind, ValueBits};
use std::fmt;

/// Code-block metadata supplied to Baseline JIT lowering
/// (`jit/JITArithmetic.cpp`, `jit/JITInlines.h`).
#[derive(Debug, Clone, Copy)]
pub struct LoweringContext<'a> {
    /// Constant pool indexed by `VirtualRegister::Constant(index)`.
    pub constants: &'a [RuntimeValue],
    /// Optional local frame size bound (`num_callee_locals`). When present,
    /// every local virtual register must satisfy `index < num_locals`.
    pub num_locals: Option<u32>,
    /// Optional argument-frame size bound (including the 5-slot CallFrame
    /// header). When present, every argument register must satisfy
    /// `offset < num_arguments`.
    pub num_arguments: Option<u32>,
    /// Optional binary arithmetic profile table indexed by `op_add`'s
    /// `profileIndex`. When `None`, `JITAddGenerator` defaults to speculating
    /// Int32 on both operands.
    pub profiles: Option<&'a [BinaryArithProfile]>,
    /// Mirrors `JIT::shouldEmitProfiling()`.
    pub emit_profiling: bool,
}

impl<'a> LoweringContext<'a> {
    /// Create a lowering context backed by `constants` with no frame-size or
    /// profile-table restrictions.
    #[must_use]
    pub const fn new(constants: &'a [RuntimeValue]) -> Self {
        Self {
            constants,
            num_locals: None,
            num_arguments: None,
            profiles: None,
            emit_profiling: true,
        }
    }

    /// Create a validated lowering context for one compiled [`BlockView`],
    /// enforcing its constant pool, local count and parameter register bounds.
    pub fn try_for_block(block: BlockView<'a>) -> Result<Self, LoweringError> {
        const MAX_LOCALS: usize = 1usize << 31;
        let locals = block.locals();
        let parameters = block.parameters();
        let num_locals = u32::try_from(locals)
            .ok()
            .filter(|_| locals <= MAX_LOCALS)
            .ok_or(LoweringError::InvalidFrameBounds { locals, parameters })?;
        let arg_limit = (FIRST_ARGUMENT_REGISTER as usize)
            .checked_add(parameters)
            .filter(|&limit| limit <= INVALID_VIRTUAL_REGISTER as usize)
            .and_then(|limit| u32::try_from(limit).ok())
            .ok_or(LoweringError::InvalidFrameBounds { locals, parameters })?;
        Ok(Self {
            constants: block.constants(),
            num_locals: Some(num_locals),
            num_arguments: Some(arg_limit),
            profiles: None,
            emit_profiling: true,
        })
    }

    /// Create a lowering context for a compiled [`Script`]'s entry stream.
    #[must_use]
    pub fn for_script(script: &'a Script) -> Self {
        Self::try_for_block(script.entry_block())
            .expect("compiled script entry block satisfies JSC frame bounds")
    }

    #[must_use]
    pub const fn with_num_locals(mut self, num_locals: u32) -> Self {
        self.num_locals = Some(num_locals);
        self
    }

    #[must_use]
    pub const fn with_num_arguments(mut self, num_arguments: u32) -> Self {
        self.num_arguments = Some(num_arguments);
        self
    }

    #[must_use]
    pub const fn with_profiles(mut self, profiles: &'a [BinaryArithProfile]) -> Self {
        self.profiles = Some(profiles);
        self
    }

    #[must_use]
    pub const fn with_emit_profiling(mut self, emit_profiling: bool) -> Self {
        self.emit_profiling = emit_profiling;
        self
    }
}

/// Errors returned while decoding or validating `op_add` for Baseline lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoweringError {
    Decode(DecodeError),
    NotOpAdd {
        offset: usize,
        opcode: &'static Opcode,
    },
    NotOpSub {
        offset: usize,
        opcode: &'static Opcode,
    },
    SchemaMismatch {
        offset: usize,
        opcode: &'static Opcode,
    },
    InvalidDestination {
        offset: usize,
        register: i32,
    },
    InvalidRegister {
        offset: usize,
        register: i32,
    },
    RegisterOutOfRange {
        offset: usize,
        register: VirtualRegister,
        limit: u32,
    },
    ConstantOutOfRange {
        offset: usize,
        index: u32,
        len: usize,
    },
    InvalidConstant {
        offset: usize,
        index: u32,
    },
    ProfileOutOfRange {
        offset: usize,
        profile_index: u32,
        len: usize,
    },
    InvalidProfileBits {
        profile_index: u32,
        bits: u16,
    },
    ProfileOffsetMismatch {
        offset: usize,
        profile_index: u32,
        recorded_offset: usize,
    },
    FunctionOutOfRange {
        index: usize,
        len: usize,
    },
    InvalidFrameBounds {
        locals: usize,
        parameters: usize,
    },
    InvalidOperandTypes {
        offset: usize,
        raw: u32,
    },
}

impl From<DecodeError> for LoweringError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl fmt::Display for LoweringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Decode(error) => error.fmt(f),
            Self::NotOpAdd { offset, opcode } => {
                write!(f, "expected op_add at byte {offset}, found {}", opcode.name)
            }
            Self::NotOpSub { offset, opcode } => {
                write!(f, "expected op_sub at byte {offset}, found {}", opcode.name)
            }
            Self::SchemaMismatch { offset, opcode } => {
                write!(
                    f,
                    "unexpected operand layout for {} at byte {offset}",
                    opcode.name
                )
            }
            Self::InvalidDestination { offset, register } => {
                write!(
                    f,
                    "op_add at byte {offset} writes non-local register {register}"
                )
            }
            Self::InvalidRegister { offset, register } => {
                write!(
                    f,
                    "op_add at byte {offset} references invalid virtual register {register}"
                )
            }
            Self::RegisterOutOfRange {
                offset,
                register,
                limit,
            } => write!(
                f,
                "op_add at byte {offset} register {register:?} exceeds frame bound {limit}"
            ),
            Self::ConstantOutOfRange { offset, index, len } => write!(
                f,
                "op_add at byte {offset} constant k{index} out of bounds for pool of length {len}"
            ),
            Self::InvalidConstant { offset, index } => {
                write!(
                    f,
                    "op_add at byte {offset} constant k{index} is not a valid JS value"
                )
            }
            Self::ProfileOutOfRange {
                offset,
                profile_index,
                len,
            } => write!(
                f,
                "op_add at byte {offset} profile index {profile_index} out of bounds for {len} profiles"
            ),
            Self::InvalidProfileBits {
                profile_index,
                bits,
            } => write!(
                f,
                "arithmetic profile slot {profile_index} contains invalid bits {bits:#06x}"
            ),
            Self::ProfileOffsetMismatch {
                offset,
                profile_index,
                recorded_offset,
            } => write!(
                f,
                "op_add at byte {offset} references profile slot {profile_index} recorded for byte {recorded_offset}"
            ),
            Self::FunctionOutOfRange { index, len } => write!(
                f,
                "function index {index} out of bounds for script with {len} functions"
            ),
            Self::InvalidFrameBounds { locals, parameters } => write!(
                f,
                "block frame bounds (locals={locals}, parameters={parameters}) exceed JSC virtual register limits"
            ),
            Self::InvalidOperandTypes { offset, raw } => {
                write!(
                    f,
                    "op_add at byte {offset} has invalid OperandTypes encoding {raw:#x}"
                )
            }
        }
    }
}

impl std::error::Error for LoweringError {}

/// Mirrors `JSC::JITMathICInlineResult` (`jit/JITMathICInlineResult.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathIcInlineResult {
    GeneratedFastPath,
    GenerateFullSnippet,
    DontGenerate,
}

/// Which operand side of `op_add` is referenced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperandSide {
    Lhs,
    Rhs,
}

/// Which virtual registers the Baseline fast path loads before entering the
/// inline arithmetic snippet (`JITArithmetic.cpp:1018-1023`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastOperandLoads {
    Both,
    /// `lhs` is a positive Int32 constant; fast path skips loading `lhs` and
    /// slow path reloads it before calling the runtime helper.
    OnlyRhs {
        elided_lhs_const: i32,
    },
    /// `rhs` is a positive Int32 constant; fast path skips loading `rhs` and
    /// slow path reloads it before calling the runtime helper.
    OnlyLhs {
        elided_rhs_const: i32,
    },
}

/// Operand source fed into `CheckedAddInt32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddInput {
    Operand(OperandSide),
    ConstInt32(i32),
}

/// Classification of a slow-case jump emitted by the Int32 fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowCaseKind {
    LhsNotInt32,
    RhsNotInt32,
    Int32Overflow,
}

/// One slow-case entry linking a fast-path branch to `emitSlow_op_add`
/// (`jit/JIT.h`, `jit/JITInlines.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlowCaseSite {
    pub index: usize,
    pub origin: BytecodeIndex,
    pub kind: SlowCaseKind,
    pub resume_offset: usize,
}

/// Binary arithmetic opcode lowered by this Baseline module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryArithOp {
    Add,
    Sub,
}

impl BinaryArithOp {
    #[must_use]
    pub const fn opcode_id(self) -> u8 {
        match self {
            Self::Add => OP_ADD,
            Self::Sub => OP_SUB,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Add => "op_add",
            Self::Sub => "op_sub",
        }
    }
}

/// Ordered step in the lowered Int32 fast path for `op_add` or `op_sub`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastPathStep {
    LoadOperand {
        side: OperandSide,
        register: VirtualRegister,
    },
    GuardInt32 {
        side: OperandSide,
        register: VirtualRegister,
        slow_case_index: usize,
    },
    CheckedAddInt32 {
        lhs: AddInput,
        rhs: AddInput,
        /// `true` when `dst` aliases a live operand register so overflow cannot
        /// clobber slow-path inputs (`JITAddGenerator.cpp:70-76`).
        uses_scratch: bool,
        slow_case_index: usize,
    },
    CheckedSubInt32 {
        lhs: AddInput,
        rhs: AddInput,
        /// `JITSubGenerator` always computes `lhs - rhs` into `m_scratchGPR`
        /// before boxing into `m_result` (`JITSubGenerator.cpp:62-67, 84-89`).
        uses_scratch: bool,
        slow_case_index: usize,
    },
    BoxAndStoreInt32 {
        dst: VirtualRegister,
    },
}

/// Lowered Int32 fast path for one `op_add` or `op_sub` instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Int32AddFastPath {
    pub steps: Vec<FastPathStep>,
    pub slow_cases: Vec<SlowCaseSite>,
    pub store_dst: VirtualRegister,
    pub continue_at: usize,
}

/// Opcode-neutral alias for [`Int32AddFastPath`].
pub type Int32BinaryFastPath = Int32AddFastPath;

/// Why lowering emitted a direct slow call instead of an Int32 inline fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectSlowReason {
    /// Static `OperandTypes` proves at least one operand cannot be a number.
    StaticNonNumberOperand,
    /// `BinaryArithProfile` observed only non-numbers on both sides.
    ObservedNonNumberProfile,
    /// `BinaryArithProfile` observed only doubles on both sides; double fast
    /// paths are deferred past this Int32-only lowering step.
    DeferredDoubleProfile,
}

/// How execution reaches the slow-path helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowPathEntry {
    FromSlowCases,
    DirectSlowCall(DirectSlowReason),
}

/// Constant reload emitted at slow-path entry when the fast path elided a
/// positive Int32 constant load (`JITArithmetic.cpp:1126-1129`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperandReload {
    pub side: OperandSide,
    pub register: VirtualRegister,
    pub constant_int32: i32,
}

/// Runtime slow-path helper chosen by `JIT::emit_op_add` / `emitSlow_op_add`
/// and `JIT::emit_op_sub` / `emitSlow_op_sub`
/// (`JITArithmetic.cpp:931,939,1039-1042,1137-1143,1238,1246`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowPathOperation {
    ValueAdd,
    ValueAddProfiled,
    ValueAddOptimize,
    ValueAddProfiledOptimize,
    ValueSub,
    ValueSubProfiled,
    ValueSubOptimize,
    ValueSubProfiledOptimize,
}

/// Complete slow-path and continuation plan for an `op_add` or `op_sub` site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlowPathPlan {
    pub entry: SlowPathEntry,
    pub origin: BytecodeIndex,
    pub reload: Option<OperandReload>,
    pub operation: SlowPathOperation,
    pub profile_index: u32,
    pub should_repatch: bool,
    pub can_throw: bool,
    pub store_dst: VirtualRegister,
    pub resume_offset: usize,
}

/// Complete Baseline JIT lowering plan for one decoded `op_add` or `op_sub`
/// instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryArithPlan {
    pub op: BinaryArithOp,
    pub offset: usize,
    pub width: Width,
    pub size: usize,
    pub bytecode_index: BytecodeIndex,
    pub resume_offset: usize,
    pub dst: VirtualRegister,
    pub lhs: VirtualRegister,
    pub rhs: VirtualRegister,
    pub profile_index: u32,
    pub operand_types: OperandTypes,
    pub profile_snapshot: Option<BinaryArithProfile>,
    pub emit_profiling: bool,
    pub lhs_operand: SnippetOperand,
    pub rhs_operand: SnippetOperand,
    pub fast_loads: FastOperandLoads,
    pub math_ic_result: MathIcInlineResult,
    pub fast_path: Option<Int32AddFastPath>,
    pub slow_path: SlowPathPlan,
}

/// Lowered Baseline plan for `op_add`.
pub type AddPlan = BinaryArithPlan;

/// Lowered Baseline plan for `op_sub`.
pub type SubPlan = BinaryArithPlan;

/// Classification of an operand rejected by an Int32 guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonInt32Kind {
    /// `-0.0` (boxed as a double in JSVALUE64, never Int32).
    NegativeZero,
    /// Any other double (fractions, out-of-Int32-range integers, NaN, +/-Inf).
    Double,
    String,
    Boolean,
    Null,
    Undefined,
    BigInt,
    Symbol,
    Object,
}

/// Exact reason an `op_add` execution could not complete on the Int32 fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    DirectSlowCall(DirectSlowReason),
    LhsNotInt32(NonInt32Kind),
    RhsNotInt32(NonInt32Kind),
    Int32Overflow { lhs: i32, rhs: i32 },
}

/// Boxed Int32 result produced by the fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastPathResult {
    pub value: ValueBits,
    pub dst: VirtualRegister,
    pub next_offset: usize,
}

/// Continuation and profiling metadata returned when `op_add` falls back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackMetadata {
    pub origin: BytecodeIndex,
    pub reason: FallbackReason,
    pub slow_case: Option<SlowCaseSite>,
    pub reload: Option<OperandReload>,
    pub operation: SlowPathOperation,
    pub profile_index: u32,
    pub should_repatch: bool,
    pub store_dst: VirtualRegister,
    pub resume_offset: usize,
    pub can_throw: bool,
    pub observed_operand_profile: Option<BinaryArithProfile>,
}

/// Result of evaluating a lowered [`BinaryArithPlan`] against runtime inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddStepOutcome {
    FastPath(FastPathResult),
    Fallback(FallbackMetadata),
}

/// Opcode-neutral alias for [`AddStepOutcome`].
pub type BinaryStepOutcome = AddStepOutcome;

/// Outcome alias for evaluating a [`SubPlan`].
pub type SubStepOutcome = AddStepOutcome;

/// Errors raised when evaluating an [`AddPlan`] against invalid runtime inputs
/// or an inconsistent frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalError {
    BadRegister(VirtualRegister),
    InvalidScalarBits(u64),
    InvalidRuntimeValue,
    ConstantMismatch { side: OperandSide, expected: i32 },
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::BadRegister(reg) => write!(f, "register {reg:?} is out of bounds for the frame"),
            Self::InvalidScalarBits(bits) => {
                write!(f, "invalid JSValue scalar bit pattern {bits:#018x}")
            }
            Self::InvalidRuntimeValue => {
                write!(f, "compiler-only value cannot appear as an op_add operand")
            }
            Self::ConstantMismatch { side, expected } => write!(
                f,
                "{side:?} operand contradicts lowered constant Int32 {expected}"
            ),
        }
    }
}

impl std::error::Error for EvalError {}

/// Lower the `op_add` instruction at byte `offset` in `stream`.
pub fn lower_op_add_at(
    stream: &[u8],
    offset: usize,
    ctx: &LoweringContext<'_>,
) -> Result<AddPlan, LoweringError> {
    let inst = decode_at(stream, offset)?;
    lower_op_add_instruction(inst, ctx)
}

/// Lower the `op_sub` instruction at byte `offset` in `stream`.
pub fn lower_op_sub_at(
    stream: &[u8],
    offset: usize,
    ctx: &LoweringContext<'_>,
) -> Result<SubPlan, LoweringError> {
    let inst = decode_at(stream, offset)?;
    lower_op_sub_instruction(inst, ctx)
}

#[derive(Clone, Copy)]
enum Selection {
    AddOnly,
    SubOnly,
    AddAndSub,
}

impl Selection {
    fn match_opcode(self, opcode_id: u8) -> Option<BinaryArithOp> {
        match (self, opcode_id) {
            (Self::AddOnly | Self::AddAndSub, OP_ADD) => Some(BinaryArithOp::Add),
            (Self::SubOnly | Self::AddAndSub, OP_SUB) => Some(BinaryArithOp::Sub),
            _ => None,
        }
    }
}

fn lower_stream_selected(
    stream: &[u8],
    ctx: &LoweringContext<'_>,
    selection: Selection,
) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    let mut plans = Vec::new();
    for item in instructions(stream) {
        let inst = item?;
        if let Some(op) = selection.match_opcode(inst.opcode().id) {
            plans.push(lower_binary_instruction(inst, op, ctx)?);
        }
    }
    Ok(plans)
}

fn lower_block_selected(
    block: BlockView<'_>,
    selection: Selection,
) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    let ctx = LoweringContext::try_for_block(block)?;
    let sites = block.arithmetic_profiles();
    let bytes = &block.bytecode().bytes;

    let plans = if sites.iter().all(|site| site.bits() == 0) {
        lower_stream_selected(bytes, &ctx, selection)?
    } else {
        let mut profiles = Vec::with_capacity(sites.len());
        for (index, site) in sites.iter().enumerate() {
            let bits = site.bits();
            let profile =
                BinaryArithProfile::from_bits(bits).ok_or(LoweringError::InvalidProfileBits {
                    profile_index: u32::try_from(index).unwrap_or(u32::MAX),
                    bits,
                })?;
            profiles.push(profile);
        }
        lower_stream_selected(bytes, &ctx.with_profiles(&profiles), selection)?
    };

    for plan in &plans {
        let site =
            sites
                .get(plan.profile_index as usize)
                .ok_or(LoweringError::ProfileOutOfRange {
                    offset: plan.offset,
                    profile_index: plan.profile_index,
                    len: sites.len(),
                })?;
        if site.offset() != plan.offset {
            return Err(LoweringError::ProfileOffsetMismatch {
                offset: plan.offset,
                profile_index: plan.profile_index,
                recorded_offset: site.offset(),
            });
        }
    }
    Ok(plans)
}

fn lower_function_selected(
    script: &Script,
    function_index: usize,
    selection: Selection,
) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    let block = script
        .function_block(function_index)
        .ok_or(LoweringError::FunctionOutOfRange {
            index: function_index,
            len: script.function_count(),
        })?;
    lower_block_selected(block, selection)
}

/// Walk `stream` from byte 0, verifying instruction framing and lowering every
/// `op_add` instruction in stream order.
pub fn lower_stream_adds(
    stream: &[u8],
    ctx: &LoweringContext<'_>,
) -> Result<Vec<AddPlan>, LoweringError> {
    lower_stream_selected(stream, ctx, Selection::AddOnly)
}

/// Walk `stream` from byte 0, verifying instruction framing and lowering every
/// `op_sub` instruction in stream order.
pub fn lower_stream_subs(
    stream: &[u8],
    ctx: &LoweringContext<'_>,
) -> Result<Vec<SubPlan>, LoweringError> {
    lower_stream_selected(stream, ctx, Selection::SubOnly)
}

/// Walk `stream` from byte 0, verifying instruction framing and lowering every
/// supported binary arithmetic instruction (`op_add`, `op_sub`) in stream order.
pub fn lower_stream_arith(
    stream: &[u8],
    ctx: &LoweringContext<'_>,
) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    lower_stream_selected(stream, ctx, Selection::AddAndSub)
}

/// Lower every `op_add` instruction in one compiled [`BlockView`].
///
/// Cold blocks (where every arithmetic profile slot is still zero) keep
/// unprofiled Int32 speculation while still verifying each `op_add`'s
/// `profileIndex` and bytecode offset against the block's profile table.
/// Warm blocks snapshot every profile slot by index, including skipped
/// instructions, so `profileIndex` still names the same entry when lowering.
pub fn lower_block_adds(block: BlockView<'_>) -> Result<Vec<AddPlan>, LoweringError> {
    lower_block_selected(block, Selection::AddOnly)
}

/// Lower every `op_sub` instruction in one compiled [`BlockView`], reusing the
/// same cold/warm profile snapshot and validation rules as [`lower_block_adds`].
pub fn lower_block_subs(block: BlockView<'_>) -> Result<Vec<SubPlan>, LoweringError> {
    lower_block_selected(block, Selection::SubOnly)
}

/// Lower every `op_add` and `op_sub` instruction in one compiled [`BlockView`]
/// in bytecode order.
pub fn lower_block_arith(block: BlockView<'_>) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    lower_block_selected(block, Selection::AddAndSub)
}

/// Lower every `op_add` instruction in a compiled [`Script`]'s entry bytecode.
pub fn lower_script_adds(script: &Script) -> Result<Vec<AddPlan>, LoweringError> {
    lower_block_adds(script.entry_block())
}

/// Lower every `op_sub` instruction in a compiled [`Script`]'s entry bytecode.
pub fn lower_script_subs(script: &Script) -> Result<Vec<SubPlan>, LoweringError> {
    lower_block_subs(script.entry_block())
}

/// Lower every `op_add` and `op_sub` instruction in a compiled [`Script`]'s
/// entry bytecode in stream order.
pub fn lower_script_arith(script: &Script) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    lower_block_arith(script.entry_block())
}

/// Lower every `op_add` instruction in one compiled nested function block of
/// `script`, identified by its function index.
pub fn lower_function_adds(
    script: &Script,
    function_index: usize,
) -> Result<Vec<AddPlan>, LoweringError> {
    lower_function_selected(script, function_index, Selection::AddOnly)
}

/// Lower every `op_sub` instruction in one compiled nested function block of
/// `script`, identified by its function index.
pub fn lower_function_subs(
    script: &Script,
    function_index: usize,
) -> Result<Vec<SubPlan>, LoweringError> {
    lower_function_selected(script, function_index, Selection::SubOnly)
}

/// Lower every `op_add` and `op_sub` instruction in one compiled nested
/// function block of `script`, identified by its function index.
pub fn lower_function_arith(
    script: &Script,
    function_index: usize,
) -> Result<Vec<BinaryArithPlan>, LoweringError> {
    lower_function_selected(script, function_index, Selection::AddAndSub)
}

/// Lower every `op_add` instruction in every compiled nested function block of
/// `script`, in function index order.
pub fn lower_script_function_adds(script: &Script) -> Result<Vec<Vec<AddPlan>>, LoweringError> {
    script.function_blocks().map(lower_block_adds).collect()
}

/// Lower every `op_sub` instruction in every compiled nested function block of
/// `script`, in function index order.
pub fn lower_script_function_subs(script: &Script) -> Result<Vec<Vec<SubPlan>>, LoweringError> {
    script.function_blocks().map(lower_block_subs).collect()
}

/// Lower every `op_add` and `op_sub` instruction in every compiled nested
/// function block of `script`, in function index order.
pub fn lower_script_function_arith(
    script: &Script,
) -> Result<Vec<Vec<BinaryArithPlan>>, LoweringError> {
    script.function_blocks().map(lower_block_arith).collect()
}

/// Lower one already-decoded `op_add` instruction (`jit/JITArithmetic.cpp`).
pub fn lower_op_add_instruction(
    inst: Instruction<'_>,
    ctx: &LoweringContext<'_>,
) -> Result<AddPlan, LoweringError> {
    let opcode = inst.opcode();
    if opcode.id != OP_ADD {
        return Err(LoweringError::NotOpAdd {
            offset: inst.offset(),
            opcode,
        });
    }
    lower_binary_instruction(inst, BinaryArithOp::Add, ctx)
}

/// Lower one already-decoded `op_sub` instruction
/// (`jit/JITArithmetic.cpp`, `jit/JITSubGenerator.{h,cpp}`).
pub fn lower_op_sub_instruction(
    inst: Instruction<'_>,
    ctx: &LoweringContext<'_>,
) -> Result<SubPlan, LoweringError> {
    let opcode = inst.opcode();
    if opcode.id != OP_SUB {
        return Err(LoweringError::NotOpSub {
            offset: inst.offset(),
            opcode,
        });
    }
    lower_binary_instruction(inst, BinaryArithOp::Sub, ctx)
}

fn lower_binary_instruction(
    inst: Instruction<'_>,
    op: BinaryArithOp,
    ctx: &LoweringContext<'_>,
) -> Result<BinaryArithPlan, LoweringError> {
    let opcode = inst.opcode();
    let offset = inst.offset();
    debug_assert_eq!(opcode.id, op.opcode_id());

    let mismatch = || LoweringError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(raw_dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(raw_lhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(raw_rhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Unsigned(profile_index) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let types_op = operands.next().ok_or_else(mismatch)?;
    let Value::OperandTypes { first, second } = types_op.value else {
        return Err(mismatch());
    };
    if operands.next().is_some() {
        return Err(mismatch());
    }

    if inst.width() == Width::Wide32 && (types_op.raw >> 16) != 0 {
        return Err(LoweringError::InvalidOperandTypes {
            offset,
            raw: types_op.raw,
        });
    }
    let operand_types =
        OperandTypes::from_raw_pair(first, second).ok_or(LoweringError::InvalidOperandTypes {
            offset,
            raw: types_op.raw,
        })?;

    let dst = validate_destination(offset, raw_dst, ctx)?;
    let lhs = validate_source(offset, raw_lhs, ctx)?;
    let rhs = validate_source(offset, raw_rhs, ctx)?;

    let profile_snapshot = match ctx.profiles {
        Some(profiles) => {
            let profile =
                *profiles
                    .get(profile_index as usize)
                    .ok_or(LoweringError::ProfileOutOfRange {
                        offset,
                        profile_index,
                        len: profiles.len(),
                    })?;
            Some(profile)
        }
        None => None,
    };
    let emit_profiling = profile_snapshot.is_some() && ctx.emit_profiling;

    // Mirror JITArithmetic.cpp:1004-1012: at most one operand is specialized as
    // ConstInt32 (lhs takes precedence when both operands are constant Int32s).
    let mut lhs_operand = SnippetOperand::new(operand_types.first);
    let mut rhs_operand = SnippetOperand::new(operand_types.second);
    if let Some(constant) = constant_int32(lhs, ctx.constants) {
        lhs_operand.set_const_int32(constant);
    } else if let Some(constant) = constant_int32(rhs, ctx.constants) {
        rhs_operand.set_const_int32(constant);
    }

    // Mirror JITAddGenerator::generateInline (JITAddGenerator.cpp:36-83),
    // JITSubGenerator::generateInline (JITSubGenerator.cpp:36-72) and
    // JITMathIC::generateInline (JITMathIC.h:70-125) for BaselineJIT.
    let (lhs_obs, rhs_obs) = match profile_snapshot {
        Some(profile) => (profile.lhs_observed_type(), profile.rhs_observed_type()),
        None => (ObservedType::INT32, ObservedType::INT32),
    };

    let (math_ic_result, direct_slow_reason, should_repatch) = match op {
        BinaryArithOp::Add => {
            if lhs_obs.is_only_non_number() && rhs_obs.is_only_non_number() {
                (
                    MathIcInlineResult::DontGenerate,
                    Some(DirectSlowReason::ObservedNonNumberProfile),
                    false,
                )
            } else if lhs_obs.is_only_number()
                && rhs_obs.is_only_number()
                && !lhs_operand.is_const_int32()
                && !rhs_operand.is_const_int32()
            {
                (
                    MathIcInlineResult::GeneratedFastPath,
                    Some(DirectSlowReason::DeferredDoubleProfile),
                    false,
                )
            } else if (lhs_obs.is_only_int32() || lhs_operand.is_const_int32())
                && (rhs_obs.is_only_int32() || rhs_operand.is_const_int32())
            {
                (MathIcInlineResult::GeneratedFastPath, None, true)
            } else if !lhs_operand.might_be_number() || !rhs_operand.might_be_number() {
                // JITAddGenerator::generateFastPath returns false -> !generatedInlineCode.
                (
                    MathIcInlineResult::GenerateFullSnippet,
                    Some(DirectSlowReason::StaticNonNumberOperand),
                    false,
                )
            } else {
                (MathIcInlineResult::GenerateFullSnippet, None, false)
            }
        }
        BinaryArithOp::Sub => {
            // JITSubGenerator::generateInline (JITSubGenerator.cpp:46-71):
            // - Does not check !isConst() for double specialization or || isConstInt32() for Int32.
            // - JITSubGenerator::generateFastPath always emits the Int32-guarded fast path
            //   (never returns false on !mightBeNumber() since subtraction coerces to number).
            if lhs_obs.is_only_non_number() && rhs_obs.is_only_non_number() {
                (
                    MathIcInlineResult::DontGenerate,
                    Some(DirectSlowReason::ObservedNonNumberProfile),
                    false,
                )
            } else if lhs_obs.is_only_number() && rhs_obs.is_only_number() {
                (
                    MathIcInlineResult::GeneratedFastPath,
                    Some(DirectSlowReason::DeferredDoubleProfile),
                    false,
                )
            } else if lhs_obs.is_only_int32() && rhs_obs.is_only_int32() {
                (MathIcInlineResult::GeneratedFastPath, None, true)
            } else {
                (MathIcInlineResult::GenerateFullSnippet, None, false)
            }
        }
    };

    let bytecode_index = BytecodeIndex::new(offset);
    let resume_offset = inst.next_offset();

    let (fast_loads, fast_path, slow_path) = if let Some(reason) = direct_slow_reason {
        // Mirror JITArithmetic.cpp:1032-1042: direct slow call loads both
        // operands inline and does not emit slow-case jumps or repatching.
        let operation = select_direct_slow_op(op, emit_profiling);
        (
            FastOperandLoads::Both,
            None,
            SlowPathPlan {
                entry: SlowPathEntry::DirectSlowCall(reason),
                origin: bytecode_index,
                reload: None,
                operation,
                profile_index,
                should_repatch: false,
                can_throw: true,
                store_dst: dst,
                resume_offset,
            },
        )
    } else {
        // Mirror JITArithmetic.cpp:1018-1023 & 1126-1129:
        // - JITAddGenerator elides loading a positive Int32 constant and reloads it on slow entry.
        // - JITSubGenerator::is{Left,Right}OperandValidConstant both return false, so op_sub
        //   always loads and guards both operands with no slow-path reload.
        let (fast_loads, reload) = match op {
            BinaryArithOp::Add if lhs_operand.is_positive_const_int32() => {
                let constant_int32 = lhs_operand.as_const_int32().expect("positive const");
                (
                    FastOperandLoads::OnlyRhs {
                        elided_lhs_const: constant_int32,
                    },
                    Some(OperandReload {
                        side: OperandSide::Lhs,
                        register: lhs,
                        constant_int32,
                    }),
                )
            }
            BinaryArithOp::Add if rhs_operand.is_positive_const_int32() => {
                let constant_int32 = rhs_operand.as_const_int32().expect("positive const");
                (
                    FastOperandLoads::OnlyLhs {
                        elided_rhs_const: constant_int32,
                    },
                    Some(OperandReload {
                        side: OperandSide::Rhs,
                        register: rhs,
                        constant_int32,
                    }),
                )
            }
            BinaryArithOp::Add | BinaryArithOp::Sub => (FastOperandLoads::Both, None),
        };

        let mut steps = Vec::with_capacity(6);
        let mut slow_cases = Vec::with_capacity(3);

        if !matches!(fast_loads, FastOperandLoads::OnlyRhs { .. }) {
            steps.push(FastPathStep::LoadOperand {
                side: OperandSide::Lhs,
                register: lhs,
            });
        }
        if !matches!(fast_loads, FastOperandLoads::OnlyLhs { .. }) {
            steps.push(FastPathStep::LoadOperand {
                side: OperandSide::Rhs,
                register: rhs,
            });
        }

        let guard_lhs = op == BinaryArithOp::Sub || !lhs_operand.is_const_int32();
        let guard_rhs = op == BinaryArithOp::Sub || !rhs_operand.is_const_int32();

        if guard_lhs {
            let index = slow_cases.len();
            slow_cases.push(SlowCaseSite {
                index,
                origin: bytecode_index,
                kind: SlowCaseKind::LhsNotInt32,
                resume_offset,
            });
            steps.push(FastPathStep::GuardInt32 {
                side: OperandSide::Lhs,
                register: lhs,
                slow_case_index: index,
            });
        }
        if guard_rhs {
            let index = slow_cases.len();
            slow_cases.push(SlowCaseSite {
                index,
                origin: bytecode_index,
                kind: SlowCaseKind::RhsNotInt32,
                resume_offset,
            });
            steps.push(FastPathStep::GuardInt32 {
                side: OperandSide::Rhs,
                register: rhs,
                slow_case_index: index,
            });
        }

        let overflow_index = slow_cases.len();
        slow_cases.push(SlowCaseSite {
            index: overflow_index,
            origin: bytecode_index,
            kind: SlowCaseKind::Int32Overflow,
            resume_offset,
        });

        match op {
            BinaryArithOp::Add => {
                let lhs_input = lhs_operand
                    .as_const_int32()
                    .map_or(AddInput::Operand(OperandSide::Lhs), AddInput::ConstInt32);
                let rhs_input = rhs_operand
                    .as_const_int32()
                    .map_or(AddInput::Operand(OperandSide::Rhs), AddInput::ConstInt32);
                let uses_scratch =
                    match (lhs_operand.is_const_int32(), rhs_operand.is_const_int32()) {
                        (true, false) => dst == rhs,
                        (false, true) => dst == lhs,
                        (false, false) => dst == lhs || dst == rhs,
                        (true, true) => {
                            unreachable!("at most one operand is specialized as ConstInt32")
                        }
                    };
                steps.push(FastPathStep::CheckedAddInt32 {
                    lhs: lhs_input,
                    rhs: rhs_input,
                    uses_scratch,
                    slow_case_index: overflow_index,
                });
            }
            BinaryArithOp::Sub => {
                // JITSubGenerator.cpp:62-67, 84-89: always subtracts register
                // operands into m_scratchGPR so slow cases observe original inputs.
                steps.push(FastPathStep::CheckedSubInt32 {
                    lhs: AddInput::Operand(OperandSide::Lhs),
                    rhs: AddInput::Operand(OperandSide::Rhs),
                    uses_scratch: true,
                    slow_case_index: overflow_index,
                });
            }
        }
        steps.push(FastPathStep::BoxAndStoreInt32 { dst });

        // Mirror JITArithmetic.cpp:1137-1143.
        let operation = select_slow_case_op(op, emit_profiling, should_repatch);

        (
            fast_loads,
            Some(Int32AddFastPath {
                steps,
                slow_cases,
                store_dst: dst,
                continue_at: resume_offset,
            }),
            SlowPathPlan {
                entry: SlowPathEntry::FromSlowCases,
                origin: bytecode_index,
                reload,
                operation,
                profile_index,
                should_repatch,
                can_throw: true,
                store_dst: dst,
                resume_offset,
            },
        )
    };

    Ok(BinaryArithPlan {
        op,
        offset,
        width: inst.width(),
        size: inst.size(),
        bytecode_index,
        resume_offset,
        dst,
        lhs,
        rhs,
        profile_index,
        operand_types,
        profile_snapshot,
        emit_profiling,
        lhs_operand,
        rhs_operand,
        fast_loads,
        math_ic_result,
        fast_path,
        slow_path,
    })
}

fn select_direct_slow_op(op: BinaryArithOp, emit_profiling: bool) -> SlowPathOperation {
    match (op, emit_profiling) {
        (BinaryArithOp::Add, true) => SlowPathOperation::ValueAddProfiled,
        (BinaryArithOp::Add, false) => SlowPathOperation::ValueAdd,
        (BinaryArithOp::Sub, true) => SlowPathOperation::ValueSubProfiled,
        (BinaryArithOp::Sub, false) => SlowPathOperation::ValueSub,
    }
}

fn select_slow_case_op(
    op: BinaryArithOp,
    emit_profiling: bool,
    should_repatch: bool,
) -> SlowPathOperation {
    match (op, emit_profiling, should_repatch) {
        (BinaryArithOp::Add, true, true) => SlowPathOperation::ValueAddProfiledOptimize,
        (BinaryArithOp::Add, true, false) => SlowPathOperation::ValueAddProfiled,
        (BinaryArithOp::Add, false, _) => SlowPathOperation::ValueAddOptimize,
        (BinaryArithOp::Sub, true, true) => SlowPathOperation::ValueSubProfiledOptimize,
        (BinaryArithOp::Sub, true, false) => SlowPathOperation::ValueSubProfiled,
        (BinaryArithOp::Sub, false, _) => SlowPathOperation::ValueSubOptimize,
    }
}

fn resolve_int32_input(input: AddInput, lhs_int: Option<i32>, rhs_int: Option<i32>) -> i32 {
    match input {
        AddInput::ConstInt32(value) => value,
        AddInput::Operand(OperandSide::Lhs) => lhs_int.expect("lhs guarded before checked op"),
        AddInput::Operand(OperandSide::Rhs) => rhs_int.expect("rhs guarded before checked op"),
    }
}

impl BinaryArithPlan {
    /// Evaluate this lowered `op_add` or `op_sub` plan against explicit runtime
    /// operands.
    ///
    /// Executes only the guarded Int32 fast path. Returns [`AddStepOutcome::Fallback`]
    /// with full continuation, reload and profile metadata whenever an operand
    /// is non-Int32 (including `-0.0` and strings), on Int32 overflow, or when
    /// lowering selected a direct slow call.
    pub fn evaluate(
        &self,
        lhs: &RuntimeValue,
        rhs: &RuntimeValue,
    ) -> Result<AddStepOutcome, EvalError> {
        validate_runtime_value(lhs)?;
        validate_runtime_value(rhs)?;

        if let Some(expected) = self.lhs_operand.as_const_int32()
            && runtime_as_int32(lhs) != Some(expected)
        {
            return Err(EvalError::ConstantMismatch {
                side: OperandSide::Lhs,
                expected,
            });
        }
        if let Some(expected) = self.rhs_operand.as_const_int32()
            && runtime_as_int32(rhs) != Some(expected)
        {
            return Err(EvalError::ConstantMismatch {
                side: OperandSide::Rhs,
                expected,
            });
        }

        let Some(fast) = &self.fast_path else {
            let SlowPathEntry::DirectSlowCall(reason) = self.slow_path.entry else {
                unreachable!("missing fast path always corresponds to DirectSlowCall");
            };
            return Ok(AddStepOutcome::Fallback(self.fallback_metadata(
                FallbackReason::DirectSlowCall(reason),
                None,
                lhs,
                rhs,
            )));
        };

        let mut lhs_int = if self.op == BinaryArithOp::Add {
            self.lhs_operand.as_const_int32()
        } else {
            None
        };
        let mut rhs_int = if self.op == BinaryArithOp::Add {
            self.rhs_operand.as_const_int32()
        } else {
            None
        };

        for step in &fast.steps {
            match *step {
                FastPathStep::LoadOperand { .. } => {}
                FastPathStep::GuardInt32 {
                    side,
                    slow_case_index,
                    ..
                } => {
                    let value = match side {
                        OperandSide::Lhs => lhs,
                        OperandSide::Rhs => rhs,
                    };
                    match runtime_as_int32(value) {
                        Some(int) => match side {
                            OperandSide::Lhs => lhs_int = Some(int),
                            OperandSide::Rhs => rhs_int = Some(int),
                        },
                        None => {
                            let kind = classify_non_int32(value);
                            let reason = match side {
                                OperandSide::Lhs => FallbackReason::LhsNotInt32(kind),
                                OperandSide::Rhs => FallbackReason::RhsNotInt32(kind),
                            };
                            return Ok(AddStepOutcome::Fallback(self.fallback_metadata(
                                reason,
                                Some(fast.slow_cases[slow_case_index]),
                                lhs,
                                rhs,
                            )));
                        }
                    }
                }
                FastPathStep::CheckedAddInt32 {
                    lhs: lhs_in,
                    rhs: rhs_in,
                    slow_case_index,
                    ..
                }
                | FastPathStep::CheckedSubInt32 {
                    lhs: lhs_in,
                    rhs: rhs_in,
                    slow_case_index,
                    ..
                } => {
                    let left = resolve_int32_input(lhs_in, lhs_int, rhs_int);
                    let right = resolve_int32_input(rhs_in, lhs_int, rhs_int);
                    let checked = match step {
                        FastPathStep::CheckedAddInt32 { .. } => left.checked_add(right),
                        FastPathStep::CheckedSubInt32 { .. } => left.checked_sub(right),
                        _ => unreachable!(),
                    };
                    match checked {
                        Some(value) => {
                            return Ok(AddStepOutcome::FastPath(FastPathResult {
                                value: ValueBits::from_i32(value),
                                dst: self.dst,
                                next_offset: self.resume_offset,
                            }));
                        }
                        None => {
                            return Ok(AddStepOutcome::Fallback(self.fallback_metadata(
                                FallbackReason::Int32Overflow {
                                    lhs: left,
                                    rhs: right,
                                },
                                Some(fast.slow_cases[slow_case_index]),
                                lhs,
                                rhs,
                            )));
                        }
                    }
                }
                FastPathStep::BoxAndStoreInt32 { .. } => {}
            }
        }

        unreachable!("Int32BinaryFastPath always terminates in a checked Int32 op")
    }

    /// Evaluate this plan against a mutable runtime frame.
    ///
    /// Writes `dst` only when the Int32 fast path succeeds; on fallback `dst`
    /// is left untouched so slow-path reloads observe original inputs even when
    /// `dst` aliases `lhs` or `rhs`.
    pub fn execute_frame(
        &self,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) -> Result<AddStepOutcome, EvalError> {
        let dst_index = self
            .dst
            .local_index()
            .ok_or(EvalError::BadRegister(self.dst))? as usize;
        if dst_index >= locals.len() {
            return Err(EvalError::BadRegister(self.dst));
        }
        let lhs = read_frame_value(self.lhs, locals, arguments, constants)?;
        let rhs = read_frame_value(self.rhs, locals, arguments, constants)?;
        let outcome = self.evaluate(lhs, rhs)?;
        if let AddStepOutcome::FastPath(result) = &outcome {
            locals[dst_index] = RuntimeValue::Scalar(result.value);
        }
        Ok(outcome)
    }

    /// Evaluate this plan against a scalar [`ValueBits`] frame, matching
    /// `interpreter::Frame`'s layout.
    pub fn execute_scalar_frame(
        &self,
        locals: &mut [ValueBits],
        arguments: &[ValueBits],
        constants: &[ValueBits],
    ) -> Result<AddStepOutcome, EvalError> {
        let dst_index = self
            .dst
            .local_index()
            .ok_or(EvalError::BadRegister(self.dst))? as usize;
        if dst_index >= locals.len() {
            return Err(EvalError::BadRegister(self.dst));
        }
        let lhs = RuntimeValue::Scalar(read_scalar_frame_value(
            self.lhs, locals, arguments, constants,
        )?);
        let rhs = RuntimeValue::Scalar(read_scalar_frame_value(
            self.rhs, locals, arguments, constants,
        )?);
        let outcome = self.evaluate(&lhs, &rhs)?;
        if let AddStepOutcome::FastPath(result) = &outcome {
            locals[dst_index] = result.value;
        }
        Ok(outcome)
    }

    fn fallback_metadata(
        &self,
        reason: FallbackReason,
        slow_case: Option<SlowCaseSite>,
        lhs: &RuntimeValue,
        rhs: &RuntimeValue,
    ) -> FallbackMetadata {
        let observed_operand_profile = self.profile_snapshot.map(|mut profile| {
            profile.observe_lhs_and_rhs(lhs, rhs);
            profile
        });
        FallbackMetadata {
            origin: self.slow_path.origin,
            reason,
            slow_case,
            reload: self.slow_path.reload,
            operation: self.slow_path.operation,
            profile_index: self.slow_path.profile_index,
            should_repatch: self.slow_path.should_repatch,
            store_dst: self.slow_path.store_dst,
            resume_offset: self.slow_path.resume_offset,
            can_throw: self.slow_path.can_throw,
            observed_operand_profile,
        }
    }
}

fn validate_destination(
    offset: usize,
    raw: i32,
    ctx: &LoweringContext<'_>,
) -> Result<VirtualRegister, LoweringError> {
    let Some(reg @ VirtualRegister::Local(local)) = VirtualRegister::from_offset(raw) else {
        return Err(LoweringError::InvalidDestination {
            offset,
            register: raw,
        });
    };
    if let Some(limit) = ctx.num_locals
        && local >= limit
    {
        return Err(LoweringError::RegisterOutOfRange {
            offset,
            register: reg,
            limit,
        });
    }
    Ok(reg)
}

fn validate_source(
    offset: usize,
    raw: i32,
    ctx: &LoweringContext<'_>,
) -> Result<VirtualRegister, LoweringError> {
    let reg = VirtualRegister::from_offset(raw).ok_or(LoweringError::InvalidRegister {
        offset,
        register: raw,
    })?;
    match reg {
        VirtualRegister::Local(local) => {
            if let Some(limit) = ctx.num_locals
                && local >= limit
            {
                return Err(LoweringError::RegisterOutOfRange {
                    offset,
                    register: reg,
                    limit,
                });
            }
        }
        VirtualRegister::Argument(arg) => {
            if let Some(limit) = ctx.num_arguments
                && arg >= limit
            {
                return Err(LoweringError::RegisterOutOfRange {
                    offset,
                    register: reg,
                    limit,
                });
            }
        }
        VirtualRegister::Constant(index) => {
            let value =
                ctx.constants
                    .get(index as usize)
                    .ok_or(LoweringError::ConstantOutOfRange {
                        offset,
                        index,
                        len: ctx.constants.len(),
                    })?;
            if validate_runtime_value(value).is_err() {
                return Err(LoweringError::InvalidConstant { offset, index });
            }
        }
    }
    Ok(reg)
}

fn constant_int32(reg: VirtualRegister, constants: &[RuntimeValue]) -> Option<i32> {
    let index = reg.constant_index()?;
    runtime_as_int32(constants.get(index as usize)?)
}

fn validate_runtime_value(value: &RuntimeValue) -> Result<(), EvalError> {
    match value {
        RuntimeValue::Scalar(word) if !is_valid_js_scalar(*word) => {
            Err(EvalError::InvalidScalarBits(word.raw()))
        }
        RuntimeValue::RegExp { .. } => Err(EvalError::InvalidRuntimeValue),
        _ => Ok(()),
    }
}

fn classify_non_int32(value: &RuntimeValue) -> NonInt32Kind {
    match value {
        RuntimeValue::Scalar(word) => match word.kind() {
            Kind::Double => {
                let d = word.as_double().expect("Double kind has double value");
                if d == 0.0 && d.is_sign_negative() {
                    NonInt32Kind::NegativeZero
                } else {
                    NonInt32Kind::Double
                }
            }
            Kind::True | Kind::False => NonInt32Kind::Boolean,
            Kind::Null => NonInt32Kind::Null,
            Kind::Undefined => NonInt32Kind::Undefined,
            Kind::Int32
            | Kind::Empty
            | Kind::Deleted
            | Kind::NativeCallee
            | Kind::Cell
            | Kind::Unassigned => unreachable!("validated non-Int32 scalar"),
        },
        RuntimeValue::String(_) | RuntimeValue::Rope(_) => NonInt32Kind::String,
        RuntimeValue::BigInt(_) => NonInt32Kind::BigInt,
        RuntimeValue::Symbol(_) => NonInt32Kind::Symbol,
        RuntimeValue::Object(_) => NonInt32Kind::Object,
        RuntimeValue::RegExp { .. } => unreachable!("validated runtime value"),
    }
}

fn read_frame_value<'a>(
    reg: VirtualRegister,
    locals: &'a [RuntimeValue],
    arguments: &'a [RuntimeValue],
    constants: &'a [RuntimeValue],
) -> Result<&'a RuntimeValue, EvalError> {
    match reg {
        VirtualRegister::Local(index) => locals.get(index as usize),
        VirtualRegister::Argument(offset) => arguments.get(offset as usize),
        VirtualRegister::Constant(index) => constants.get(index as usize),
    }
    .ok_or(EvalError::BadRegister(reg))
}

fn read_scalar_frame_value(
    reg: VirtualRegister,
    locals: &[ValueBits],
    arguments: &[ValueBits],
    constants: &[ValueBits],
) -> Result<ValueBits, EvalError> {
    match reg {
        VirtualRegister::Local(index) => locals.get(index as usize),
        VirtualRegister::Argument(offset) => arguments.get(offset as usize),
        VirtualRegister::Constant(index) => constants.get(index as usize),
    }
    .copied()
    .ok_or(EvalError::BadRegister(reg))
}
