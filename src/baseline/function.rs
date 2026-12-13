// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JIT.h,JITInlines.h,JITArithmetic.cpp,JITAddGenerator.cpp,
//     JITSubGenerator.cpp,JITMulGenerator.cpp,JITDivGenerator.cpp,JITNegGenerator.cpp,
//     JITBitBinaryOpGenerator.h,JITBitAndGenerator.cpp,JITBitOrGenerator.cpp,
//     JITBitXorGenerator.cpp,JITLeftShiftGenerator.cpp,JITRightShiftGenerator.cpp,
//     AssemblyHelpers.h,GPRInfo.h}
//   Source/JavaScriptCore/assembler/{X86Assembler.h,MacroAssemblerX86_64.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Linux x86-64 Baseline compiler and strict-W^X native executor for validated
//! compiler-produced numeric bytecode blocks.

use super::platform::{
    CTX_ARGS_PTR_OFFSET, CTX_BUDGET_OFFSET, CTX_CONSTANTS_PTR_OFFSET, CTX_EXIT_KIND_OFFSET,
    CTX_EXIT_PC_OFFSET, CTX_EXIT_REASON_OFFSET, CTX_LOCALS_PTR_OFFSET, EXIT_KIND_BUDGET_EXCEEDED,
    EXIT_KIND_RETURN, EXIT_KIND_SLOW_EXIT, ExecutableBuffer, MAX_CODE_BYTES, NativeFrameContext,
    PlatformError, VerifiedCode,
};
use super::profile::BinaryArithProfile;
use super::x86_64::{
    BranchSite, Condition, EncodeError, Gpr, LinkError, NUMBER_TAG, X86_64Encoder, Xmm,
    encode_arith,
};
use super::{
    DirectSlowReason, FIRST_ARGUMENT_REGISTER, FastOperandLoads, LoweringContext, LoweringError,
    SlowPathEntry, VirtualRegister, is_valid_js_scalar, lower_op_add_instruction,
    lower_op_sub_instruction,
};
use crate::bytecode::{DecodeError, Instruction, Opcode, Value, instructions, validate_branches};
use crate::compiler::{BaselineCandidate, BlockView, LoopLivenessError, Script};
use crate::interpreter::RuntimeValue;
use crate::tiering::Event;
use crate::values::{
    NOT_CELL_MASK, UNDEFINED_TAG, VALUE_FALSE, VALUE_NULL, VALUE_TRUE, VALUE_UNDEFINED, ValueBits,
};
use std::collections::HashMap;
use std::fmt;

/// Why native Baseline compilation declined a bytecode block (falling back to the interpreter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalReason {
    FunctionOutOfRange {
        index: usize,
        len: usize,
    },
    HasExceptionHandlers,
    HasEvalSites,
    UnsupportedFunctionKind(&'static str),
    EmptyBytecode,
    Decode(DecodeError),
    UnsupportedOpcode {
        offset: usize,
        opcode: &'static Opcode,
    },
    InvalidRegister {
        offset: usize,
        register: i32,
    },
    RegisterOutOfRange {
        offset: usize,
        register: VirtualRegister,
    },
    FrameOffsetOverflow,
    InvalidBranchTarget {
        offset: usize,
    },
    InvalidProfile {
        offset: usize,
        profile_index: u32,
    },
    Lowering(LoweringError),
    Encode(EncodeError),
    Link(LinkError),
    LoopLiveness(LoopLivenessError),
    MissingOsrTarget(usize),
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FunctionOutOfRange { index, len } => {
                write!(f, "function index {index} out of range (len {len})")
            }
            Self::HasExceptionHandlers => {
                f.write_str("block contains exception handlers unsupported by Baseline")
            }
            Self::HasEvalSites => {
                f.write_str("block contains direct eval sites unsupported by Baseline")
            }
            Self::UnsupportedFunctionKind(kind) => {
                write!(f, "function kind '{kind}' is unsupported by Baseline")
            }
            Self::EmptyBytecode => f.write_str("block bytecode stream is empty"),
            Self::Decode(err) => err.fmt(f),
            Self::UnsupportedOpcode { offset, opcode } => {
                write!(
                    f,
                    "unsupported Baseline opcode {} at byte {offset}",
                    opcode.name
                )
            }
            Self::InvalidRegister { offset, register } => {
                write!(f, "invalid virtual register {register} at byte {offset}")
            }
            Self::RegisterOutOfRange { offset, register } => {
                write!(f, "register {register:?} out of bounds at byte {offset}")
            }
            Self::FrameOffsetOverflow => {
                f.write_str("frame slot offset exceeds 32-bit x86-64 disp")
            }
            Self::InvalidBranchTarget { offset } => {
                write!(f, "invalid branch target at byte {offset}")
            }
            Self::InvalidProfile {
                offset,
                profile_index,
            } => write!(
                f,
                "invalid arithmetic profile slot {profile_index} at byte {offset}"
            ),
            Self::Lowering(err) => err.fmt(f),
            Self::Encode(err) => err.fmt(f),
            Self::Link(err) => err.fmt(f),
            Self::LoopLiveness(err) => write!(f, "loop liveness refused OSR entry: {err:?}"),
            Self::MissingOsrTarget(offset) => {
                write!(f, "OSR loop_hint offset {offset} not found in block")
            }
        }
    }
}

impl std::error::Error for RefusalReason {}

/// Error returned when compiling or mapping a Baseline block fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    Refused(RefusalReason),
    Platform(PlatformError),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => write!(f, "baseline compilation refused: {reason}"),
            Self::Platform(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for CompileError {}

/// Exact reason native execution exited early for interpreter fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum SlowExitReason {
    LhsNotInt32 = 1,
    RhsNotInt32 = 2,
    Int32Overflow = 3,
    NonInt32OrBooleanCondition = 4,
    DirectSlowCall = 5,
}

impl SlowExitReason {
    const fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::LhsNotInt32),
            2 => Some(Self::RhsNotInt32),
            3 => Some(Self::Int32Overflow),
            4 => Some(Self::NonInt32OrBooleanCondition),
            5 => Some(Self::DirectSlowCall),
            _ => None,
        }
    }
}

/// Outcome of invoking a compiled Baseline block natively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeExecution {
    /// Block executed `op_ret` natively.
    Return {
        value: RuntimeValue,
        remaining_budget: usize,
    },
    /// Guard, overflow, or direct-slow exit at exact bytecode offset `pc`.
    /// Frame locals and `remaining_budget` reflect the exact pre-instruction state.
    SlowExit {
        pc: usize,
        reason: SlowExitReason,
        remaining_budget: usize,
    },
    /// Execution budget reached zero immediately before bytecode offset `pc`.
    BudgetExceeded { pc: usize },
}

/// Errors returned while marshaling or invoking a compiled Baseline block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    Platform(PlatformError),
    FrameSizeMismatch {
        expected_locals: usize,
        actual_locals: usize,
    },
    ArgumentsTooShort {
        required: usize,
        actual: usize,
    },
    InvalidScalarBits(u64),
    MissingOsrEntry(usize),
    CorruptNativeExit {
        exit_kind: u64,
        exit_reason: u64,
    },
    NonScalarTableOverflow,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Platform(err) => err.fmt(f),
            Self::FrameSizeMismatch {
                expected_locals,
                actual_locals,
            } => write!(
                f,
                "locals slice length {actual_locals} does not match compiled block ({expected_locals})"
            ),
            Self::ArgumentsTooShort { required, actual } => {
                write!(
                    f,
                    "arguments slice length {actual} is smaller than {required}"
                )
            }
            Self::InvalidScalarBits(bits) => {
                write!(f, "invalid JSValue scalar bits {bits:#018x}")
            }
            Self::MissingOsrEntry(offset) => {
                write!(
                    f,
                    "compiled block has no OSR entry at bytecode offset {offset}"
                )
            }
            Self::CorruptNativeExit {
                exit_kind,
                exit_reason,
            } => write!(
                f,
                "unexpected native exit state (kind={exit_kind}, reason={exit_reason})"
            ),
            Self::NonScalarTableOverflow => {
                f.write_str("non-scalar handle table exceeded synthetic cell capacity")
            }
        }
    }
}

impl std::error::Error for ExecError {}

/// A validated compiler-produced bytecode block compiled to strict-W^X Linux
/// x86-64 machine code.
pub struct CompiledBaselineBlock {
    function_index: Option<usize>,
    locals: usize,
    parameters: usize,
    constants: Vec<RuntimeValue>,
    osr_entry: Option<(usize, usize)>,
    code_bytes: Vec<u8>,
    buffer: ExecutableBuffer,
}

impl fmt::Debug for CompiledBaselineBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledBaselineBlock")
            .field("function_index", &self.function_index)
            .field("locals", &self.locals)
            .field("parameters", &self.parameters)
            .field("osr_entry", &self.osr_entry)
            .field("code_len", &self.code_bytes.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    FunctionEntry,
    OsrLoop(usize),
}

impl CompiledBaselineBlock {
    /// `None` for the top-level script block, or `Some(index)` for a nested function.
    #[must_use]
    pub const fn function_index(&self) -> Option<usize> {
        self.function_index
    }

    /// Number of local virtual register slots required by this block.
    #[must_use]
    pub const fn locals(&self) -> usize {
        self.locals
    }

    /// Number of formal parameters declared by this block.
    #[must_use]
    pub const fn parameters(&self) -> usize {
        self.parameters
    }

    /// Bytecode offset of the compiled OSR `op_loop_hint` entry, if present.
    #[must_use]
    pub const fn osr_bytecode_offset(&self) -> Option<usize> {
        match self.osr_entry {
            Some((bc_offset, _)) => Some(bc_offset),
            None => None,
        }
    }

    /// Immutable snapshot of the linked x86-64 machine-code bytes (for inspection/tests).
    #[must_use]
    pub fn code_bytes(&self) -> &[u8] {
        &self.code_bytes
    }

    /// Live `[start, end)` virtual address range of the strict-W^X RX mapping.
    #[must_use]
    pub fn mapping_range(&self) -> (usize, usize) {
        self.buffer.mapping_range()
    }

    /// Length of the mapped machine code in bytes.
    #[must_use]
    pub fn mapped_code_len(&self) -> usize {
        self.buffer.code_len()
    }

    /// Execute from bytecode offset `0` with a fresh local frame and explicit formal arguments.
    pub fn execute_entry(
        &self,
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); self.locals];
        self.execute_entry_with_locals(&mut locals, args, budget)
    }

    /// Execute from bytecode offset `0`, exposing the post-execution local frame so
    /// callers can inspect or hand off exact state on [`NativeExecution::SlowExit`].
    pub fn execute_entry_with_locals(
        &self,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(EntryKind::FunctionEntry, locals, &arg_slots, budget)
    }

    /// Execute from a compiled OSR `op_loop_hint` entry point with pre-populated locals.
    pub fn execute_osr_with_locals(
        &self,
        loop_offset: usize,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(EntryKind::OsrLoop(loop_offset), locals, &arg_slots, budget)
    }

    pub(crate) fn execute_activation_frame(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        if locals.len() != self.locals {
            return Err(ExecError::FrameSizeMismatch {
                expected_locals: self.locals,
                actual_locals: locals.len(),
            });
        }
        let required_args = (FIRST_ARGUMENT_REGISTER as usize) + self.parameters;
        if arguments.len() < required_args {
            return Err(ExecError::ArgumentsTooShort {
                required: required_args,
                actual: arguments.len(),
            });
        }
        let native_entry = match entry {
            EntryKind::FunctionEntry => 0usize,
            EntryKind::OsrLoop(bc_offset) => match self.osr_entry {
                Some((expected, native)) if expected == bc_offset => native,
                _ => return Err(ExecError::MissingOsrEntry(bc_offset)),
            },
        };

        // Keep all non-scalar RuntimeValues (Objects, Strings, Ropes, BigInts, Symbols)
        // alive in a side table on the Rust stack and represent them inside native code
        // as synthetic JSVALUE64 cell words `(idx + 2) << 3`, which are strictly disjoint
        // from all valid scalars and automatically rejected by Int32/boolean guards.
        let mut non_scalars = Vec::new();
        let mut local_words = Vec::with_capacity(locals.len());
        for value in locals.iter() {
            local_words.push(marshal_value(value, &mut non_scalars)?);
        }
        let mut arg_words = Vec::with_capacity(arguments.len());
        for value in arguments.iter() {
            arg_words.push(marshal_value(value, &mut non_scalars)?);
        }
        let mut const_words = Vec::with_capacity(self.constants.len());
        for value in &self.constants {
            const_words.push(marshal_value(value, &mut non_scalars)?);
        }

        let mut ctx = NativeFrameContext {
            locals_ptr: local_words.as_mut_ptr(),
            locals_len: local_words.len(),
            args_ptr: arg_words.as_ptr(),
            args_len: arg_words.len(),
            constants_ptr: const_words.as_ptr(),
            constants_len: const_words.len(),
            remaining_budget: budget as u64,
            exit_kind: u64::MAX,
            exit_pc: 0,
            exit_reason: 0,
        };

        let raw_return = self
            .buffer
            .call(native_entry, &mut ctx)
            .map_err(ExecError::Platform)?;

        for (slot, word) in locals.iter_mut().zip(local_words) {
            *slot = unmarshal_value(word, &non_scalars)?;
        }

        let remaining_budget = usize::try_from(ctx.remaining_budget).unwrap_or(0);
        let exit_pc = usize::try_from(ctx.exit_pc).unwrap_or(usize::MAX);
        match ctx.exit_kind {
            EXIT_KIND_RETURN => {
                let value = unmarshal_value(raw_return, &non_scalars)?;
                Ok(NativeExecution::Return {
                    value,
                    remaining_budget,
                })
            }
            EXIT_KIND_SLOW_EXIT => {
                let reason = SlowExitReason::from_code(ctx.exit_reason).ok_or(
                    ExecError::CorruptNativeExit {
                        exit_kind: ctx.exit_kind,
                        exit_reason: ctx.exit_reason,
                    },
                )?;
                Ok(NativeExecution::SlowExit {
                    pc: exit_pc,
                    reason,
                    remaining_budget,
                })
            }
            EXIT_KIND_BUDGET_EXCEEDED => Ok(NativeExecution::BudgetExceeded { pc: exit_pc }),
            other => Err(ExecError::CorruptNativeExit {
                exit_kind: other,
                exit_reason: ctx.exit_reason,
            }),
        }
    }
}

fn build_argument_frame(parameters: usize, args: &[RuntimeValue]) -> Vec<RuntimeValue> {
    let first = FIRST_ARGUMENT_REGISTER as usize;
    let total = first + parameters.max(args.len());
    let mut frame = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); total];
    frame[first..first + args.len()].clone_from_slice(args);
    frame
}

fn marshal_value(
    value: &RuntimeValue,
    non_scalars: &mut Vec<RuntimeValue>,
) -> Result<u64, ExecError> {
    match value {
        RuntimeValue::Scalar(word) => {
            if !is_valid_js_scalar(*word) {
                return Err(ExecError::InvalidScalarBits(word.raw()));
            }
            Ok(word.raw())
        }
        other => {
            let handle_idx = non_scalars
                .len()
                .checked_add(2)
                .ok_or(ExecError::NonScalarTableOverflow)?;
            let bits = (handle_idx as u64)
                .checked_shl(3)
                .filter(|&w| (w & NOT_CELL_MASK) == 0 && w >= 16)
                .ok_or(ExecError::NonScalarTableOverflow)?;
            non_scalars.push(other.clone());
            Ok(bits)
        }
    }
}

fn unmarshal_value(word: u64, non_scalars: &[RuntimeValue]) -> Result<RuntimeValue, ExecError> {
    if word >= 16 && (word & NOT_CELL_MASK) == 0 && (word & 0x7) == 0 {
        let index = ((word >> 3) as usize).wrapping_sub(2);
        return non_scalars
            .get(index)
            .cloned()
            .ok_or(ExecError::InvalidScalarBits(word));
    }
    let bits = ValueBits::from_raw(word);
    if !is_valid_js_scalar(bits) {
        return Err(ExecError::InvalidScalarBits(word));
    }
    Ok(RuntimeValue::Scalar(bits))
}

/// Compile a validated [`Script`]'s top-level entry block to strict-W^X x86-64 machine code.
pub fn compile_script_entry(script: &Script) -> Result<CompiledBaselineBlock, CompileError> {
    if script.block_has_handlers(None) {
        return Err(CompileError::Refused(RefusalReason::HasExceptionHandlers));
    }
    if script.block_has_eval_sites(None) {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = script.block_unsupported_kind(None) {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    compile_validated_block(None, script.entry_block(), None)
}

/// Compile one nested function block of a validated [`Script`] to strict-W^X x86-64 machine code.
pub fn compile_script_function(
    script: &Script,
    function_index: usize,
) -> Result<CompiledBaselineBlock, CompileError> {
    let Some(block) = script.function_block(function_index) else {
        return Err(CompileError::Refused(RefusalReason::FunctionOutOfRange {
            index: function_index,
            len: script.function_count(),
        }));
    };
    if script.block_has_handlers(Some(function_index)) {
        return Err(CompileError::Refused(RefusalReason::HasExceptionHandlers));
    }
    if script.block_has_eval_sites(Some(function_index)) {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = script.block_unsupported_kind(Some(function_index)) {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    compile_validated_block(Some(function_index), block, None)
}

/// Compile a hot block discovered by [`Script::baseline_candidates`].
///
/// When the candidate's opportunity is [`Event::Loop`], this validates
/// [`BaselineCandidate::loop_live_in`] and emits an OSR loop entry stub targeting
/// `opportunity.offset` in addition to the standard function entry point at offset `0`.
pub fn compile_baseline_candidate(
    candidate: BaselineCandidate<'_>,
) -> Result<CompiledBaselineBlock, CompileError> {
    if candidate.has_handlers() {
        return Err(CompileError::Refused(RefusalReason::HasExceptionHandlers));
    }
    if candidate.has_eval_sites() {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = candidate.unsupported_kind() {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    let osr_target = match candidate.opportunity().event {
        Event::Loop => {
            candidate
                .loop_live_in()
                .map_err(|err| CompileError::Refused(RefusalReason::LoopLiveness(err)))?;
            Some(candidate.opportunity().offset)
        }
        Event::Entry | Event::Return => None,
    };
    compile_validated_block(candidate.function_index(), candidate.block(), osr_target)
}

struct PendingJump {
    site: BranchSite,
    target_bc: usize,
}

struct PendingSlow {
    site: BranchSite,
    pc: usize,
    reason: SlowExitReason,
}

struct PendingBudget {
    site: BranchSite,
    pc: usize,
}

fn compile_validated_block(
    function_index: Option<usize>,
    block: BlockView<'_>,
    osr_bc_target: Option<usize>,
) -> Result<CompiledBaselineBlock, CompileError> {
    let bytecode = block.bytecode();
    let bytes = &bytecode.bytes;
    if bytes.is_empty() {
        return Err(CompileError::Refused(RefusalReason::EmptyBytecode));
    }
    if i32::try_from(bytes.len()).is_err() {
        return Err(CompileError::Platform(PlatformError::CodeTooLarge {
            size: bytes.len(),
            limit: MAX_CODE_BYTES,
        }));
    }

    let lookup = |at| bytecode.out_of_line.get(&at).copied();
    validate_branches(bytes, lookup)
        .map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;

    // Check 32-bit byte-offset bounds for locals, arguments, and constants.
    let locals = block.locals();
    let parameters = block.parameters();
    let arg_limit = (FIRST_ARGUMENT_REGISTER as usize)
        .checked_add(parameters)
        .ok_or(CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
    check_disp_bound(locals)?;
    check_disp_bound(arg_limit)?;
    check_disp_bound(block.constants().len())?;

    // Build lowering context and snapshot arithmetic profiles (same cold/warm rules as add.rs).
    let base_ctx = LoweringContext::try_for_block(block)
        .map_err(|e| CompileError::Refused(RefusalReason::Lowering(e)))?;
    let sites = block.arithmetic_profiles();
    let profile_storage: Option<Vec<BinaryArithProfile>> =
        if sites.iter().all(|site| site.bits() == 0) {
            None
        } else {
            let mut profiles = Vec::with_capacity(sites.len());
            for (index, site) in sites.iter().enumerate() {
                let bits = site.bits();
                let profile = BinaryArithProfile::from_bits(bits).ok_or_else(|| {
                    CompileError::Refused(RefusalReason::InvalidProfile {
                        offset: site.offset(),
                        profile_index: u32::try_from(index).unwrap_or(u32::MAX),
                    })
                })?;
                profiles.push(profile);
            }
            Some(profiles)
        };
    let arith_ctx = match profile_storage.as_deref() {
        Some(profiles) => base_ctx.with_profiles(profiles),
        None => base_ctx,
    };

    let mut enc = X86_64Encoder::with_capacity(bytes.len() * 8 + 128);
    let mut bc_to_native: HashMap<usize, usize> = HashMap::new();
    let mut pending_jumps: Vec<PendingJump> = Vec::new();
    let mut pending_slows: Vec<PendingSlow> = Vec::new();
    let mut pending_budgets: Vec<PendingBudget> = Vec::new();
    let mut pending_returns: Vec<BranchSite> = Vec::new();

    // Entry 0: standard System V AMD64 prologue.
    emit_prologue(&mut enc);

    for item in instructions(bytes) {
        if enc.len() > MAX_CODE_BYTES {
            return Err(CompileError::Platform(PlatformError::CodeTooLarge {
                size: enc.len(),
                limit: MAX_CODE_BYTES,
            }));
        }
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        let pc = inst.offset();
        u32::try_from(pc).map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
        bc_to_native.insert(pc, enc.len());

        let opcode = inst.opcode();
        match opcode.name {
            "op_enter" => {
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
                emit_init_locals_undefined(&mut enc, locals)?;
            }
            "op_nop" => {
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
            }
            "op_create_lexical_environment" => {
                // Leaf Baseline blocks contain no closures or calls, so `last_capture` is
                // guaranteed `None` (`stack.rs:178-180`), making environment re-entry a
                // budget-charging no-op once operand 2 is verified as a u32 table index.
                let table_reg = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let Some(const_idx) = table_reg.constant_index() else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let valid_table = block
                    .constants()
                    .get(const_idx as usize)
                    .and_then(RuntimeValue::as_scalar)
                    .and_then(ValueBits::get_u32)
                    .is_some();
                if !valid_table {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
            }
            "op_loop_hint" => {
                // Compiled blocks refund the loop_hint step (`interpreter.rs:1006`),
                // so check budget == 0 without decrementing.
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
            }
            "op_mov" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_add" | "op_sub" => {
                let double_op = if opcode.name == "op_add" {
                    DoubleBinaryOp::Add
                } else {
                    DoubleBinaryOp::Sub
                };
                let plan = if opcode.name == "op_add" {
                    lower_op_add_instruction(inst, &arith_ctx)
                } else {
                    lower_op_sub_instruction(inst, &arith_ctx)
                }
                .map_err(|e| CompileError::Refused(RefusalReason::Lowering(e)))?;

                // Validate profile table consistency when present.
                if let Some(site) = sites.get(plan.profile_index as usize) {
                    if site.offset() != pc {
                        return Err(CompileError::Refused(RefusalReason::InvalidProfile {
                            offset: pc,
                            profile_index: plan.profile_index,
                        }));
                    }
                } else if !sites.is_empty() {
                    return Err(CompileError::Refused(RefusalReason::InvalidProfile {
                        offset: pc,
                        profile_index: plan.profile_index,
                    }));
                }

                let dst_local = plan.dst.local_index().ok_or(CompileError::Refused(
                    RefusalReason::InvalidRegister {
                        offset: pc,
                        register: plan.dst.offset(),
                    },
                ))?;

                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                match plan.slow_path.entry {
                    SlowPathEntry::DirectSlowCall(
                        DirectSlowReason::StaticNonNumberOperand
                        | DirectSlowReason::ObservedNonNumberProfile,
                    ) => {
                        let jmp = enc.jmp_rel32();
                        pending_slows.push(PendingSlow {
                            site: jmp,
                            pc,
                            reason: SlowExitReason::DirectSlowCall,
                        });
                    }
                    SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile) => {
                        emit_double_binary_op(
                            &mut enc,
                            double_op,
                            plan.lhs,
                            plan.rhs,
                            dst_local,
                            pc,
                            block.constants(),
                            &mut pending_slows,
                        )?;
                    }
                    SlowPathEntry::FromSlowCases => {
                        if const_double_only(plan.lhs, block.constants())
                            || const_double_only(plan.rhs, block.constants())
                        {
                            emit_double_binary_op(
                                &mut enc,
                                double_op,
                                plan.lhs,
                                plan.rhs,
                                dst_local,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                        } else {
                            let encoded = encode_arith(&plan)
                                .map_err(|e| CompileError::Refused(RefusalReason::Encode(e)))?;
                            match plan.fast_loads {
                                FastOperandLoads::Both => {
                                    emit_load_vreg(&mut enc, plan.lhs, Gpr::Rsi)?;
                                    emit_load_vreg(&mut enc, plan.rhs, Gpr::Rdx)?;
                                }
                                FastOperandLoads::OnlyLhs { .. } => {
                                    emit_load_vreg(&mut enc, plan.lhs, Gpr::Rsi)?;
                                }
                                FastOperandLoads::OnlyRhs { .. } => {
                                    emit_load_vreg(&mut enc, plan.rhs, Gpr::Rdx)?;
                                }
                            }

                            // Reuse the verified x86-64 Int32 fast-path encoder byte-for-byte,
                            // routing Int32 tag misses and overflows into inline SSE2 promotion.
                            let base = enc.len();
                            enc.append_raw_verified_fast_path(encoded.bytes());
                            let to_double: Vec<BranchSite> = encoded
                                .slow_exits()
                                .iter()
                                .map(|fixup| BranchSite {
                                    branch: fixup.branch,
                                    branch_offset: base + fixup.branch_offset,
                                    disp32_offset: base + fixup.disp32_offset,
                                    next_ip_offset: base + fixup.next_ip_offset,
                                })
                                .collect();

                            enc.decq_r(Gpr::R13);
                            emit_store_local(&mut enc, Gpr::Rax, dst_local)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                double_op,
                                plan.lhs,
                                plan.rhs,
                                dst_local,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;

                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                    }
                }
            }
            "op_mul" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                validate_binary_profile(inst, pc, sites)?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                if const_double_only(lhs, block.constants())
                    || const_double_only(rhs, block.constants())
                {
                    emit_double_binary_op(
                        &mut enc,
                        DoubleBinaryOp::Mul,
                        lhs,
                        rhs,
                        dst,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                    )?;
                } else {
                    match (lhs_const, rhs_const) {
                        (Some(lc), Some(rc)) => {
                            let val = ValueBits::from_number_purified((lc as f64) * (rc as f64));
                            enc.decq_r(Gpr::R13);
                            enc.movq_i64r(val.raw(), Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                        }
                        (Some(c), None) | (None, Some(c)) => {
                            let var = if lhs_const.is_some() { rhs } else { lhs };
                            let mut to_double = Vec::new();
                            emit_load_vreg(&mut enc, var, Gpr::Rsi)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            match c {
                                0 => {
                                    enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                    to_double.push(enc.js_rel32());
                                    enc.decq_r(Gpr::R13);
                                    enc.movq_rr(Gpr::R14, Gpr::Rax);
                                }
                                1 => {
                                    enc.decq_r(Gpr::R13);
                                    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                                }
                                -1 => {
                                    enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                    to_double.push(enc.je_rel32());
                                    enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                                    enc.negl_r(Gpr::Rax);
                                    to_double.push(enc.jo_rel32());
                                    enc.decq_r(Gpr::R13);
                                    enc.orq_rr(Gpr::R14, Gpr::Rax);
                                }
                                pos if pos > 0 => {
                                    enc.imull_i32r(Gpr::Rsi, pos, Gpr::Rax);
                                    to_double.push(enc.jo_rel32());
                                    enc.decq_r(Gpr::R13);
                                    enc.orq_rr(Gpr::R14, Gpr::Rax);
                                }
                                neg => {
                                    enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                    to_double.push(enc.je_rel32());
                                    enc.imull_i32r(Gpr::Rsi, neg, Gpr::Rax);
                                    to_double.push(enc.jo_rel32());
                                    enc.decq_r(Gpr::R13);
                                    enc.orq_rr(Gpr::R14, Gpr::Rax);
                                }
                            }
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Mul,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        (None, None) => {
                            let mut to_double = Vec::new();
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            to_double.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                            enc.imull_rr(Gpr::Rdx, Gpr::Rax);
                            to_double.push(enc.jo_rel32());
                            // If product == 0 and either factor is negative, promote to `-0.0`.
                            enc.testl_rr(Gpr::Rax, Gpr::Rax);
                            let non_zero = enc.jne_rel32();
                            enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                            enc.orl_rr(Gpr::Rdx, Gpr::Rcx);
                            enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                            to_double.push(enc.js_rel32());
                            let mul_ok = enc.len();
                            enc.patch_rel32(non_zero, mul_ok)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            enc.decq_r(Gpr::R13);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Mul,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                    }
                }
            }
            "op_div" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                validate_binary_profile(inst, pc, sites)?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                if const_double_only(lhs, block.constants())
                    || const_double_only(rhs, block.constants())
                    || rhs_const == Some(0)
                {
                    emit_double_binary_op(
                        &mut enc,
                        DoubleBinaryOp::Div,
                        lhs,
                        rhs,
                        dst,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                    )?;
                } else {
                    match (lhs_const, rhs_const) {
                        (Some(lc), Some(rc)) => {
                            let val = ValueBits::from_number_purified((lc as f64) / (rc as f64));
                            enc.decq_r(Gpr::R13);
                            enc.movq_i64r(val.raw(), Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                        }
                        (None, Some(1)) => {
                            let mut to_double = Vec::new();
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            enc.decq_r(Gpr::R13);
                            enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Div,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        (None, Some(-1)) => {
                            let mut to_double = Vec::new();
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                            to_double.push(enc.je_rel32());
                            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                            enc.negl_r(Gpr::Rax);
                            to_double.push(enc.jo_rel32());
                            enc.decq_r(Gpr::R13);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Div,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        (None, Some(rc)) => {
                            let mut to_double = Vec::new();
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            // `rc != 0` and `rc != -1`, so `idivl` cannot trap with #DE.
                            enc.movl_i32r(rc, Gpr::Rcx);
                            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                            enc.cdq();
                            enc.idivl_r(Gpr::Rcx);
                            enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                            to_double.push(enc.jne_rel32());
                            if rc < 0 {
                                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                to_double.push(enc.je_rel32());
                            }
                            enc.decq_r(Gpr::R13);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Div,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        (lhs_opt, None) => {
                            let mut to_double = Vec::new();
                            if let Some(lc) = lhs_opt {
                                enc.movl_i32r(lc, Gpr::Rsi);
                            } else {
                                emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                                to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                            }
                            emit_load_vreg(&mut enc, rhs, Gpr::Rcx)?;
                            to_double.push(enc.branch_if_not_int32(Gpr::Rcx, Gpr::R14));
                            // Guard divisor == 0 and (i32::MIN, -1) before `idivl` to prevent #DE.
                            enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                            to_double.push(enc.je_rel32());
                            if lhs_opt.is_none() || lhs_opt == Some(i32::MIN) {
                                enc.cmpl_ir(-1, Gpr::Rcx);
                                let not_neg1 = enc.jne_rel32();
                                enc.cmpl_ir(i32::MIN, Gpr::Rsi);
                                to_double.push(enc.je_rel32());
                                let safe_div = enc.len();
                                enc.patch_rel32(not_neg1, safe_div)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                            enc.cdq();
                            enc.idivl_r(Gpr::Rcx);
                            enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                            to_double.push(enc.jne_rel32());
                            match lhs_opt {
                                Some(0) => {
                                    enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                                    to_double.push(enc.js_rel32());
                                }
                                Some(_) => {}
                                None => {
                                    enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                    let lhs_nz = enc.jne_rel32();
                                    enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                                    to_double.push(enc.js_rel32());
                                    let div_ok = enc.len();
                                    enc.patch_rel32(lhs_nz, div_ok).map_err(|e| {
                                        CompileError::Refused(RefusalReason::Link(e))
                                    })?;
                                }
                            }
                            enc.decq_r(Gpr::R13);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();

                            let double_path = enc.len();
                            for site in to_double {
                                enc.patch_rel32(site, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_double_binary_op(
                                &mut enc,
                                DoubleBinaryOp::Div,
                                lhs,
                                rhs,
                                dst,
                                pc,
                                block.constants(),
                                &mut pending_slows,
                            )?;
                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                    }
                }
            }
            "op_mod" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                match (lhs_const, rhs_const) {
                    (Some(lc), Some(rc)) => {
                        let valid_int =
                            rc != 0 && !(lc == i32::MIN && rc == -1) && !(lc < 0 && (lc % rc) == 0);
                        if valid_int {
                            enc.decq_r(Gpr::R13);
                            enc.movl_i32r(lc % rc, Gpr::Rax);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                        } else {
                            let slow = enc.jmp_rel32();
                            pending_slows.push(PendingSlow {
                                site: slow,
                                pc,
                                reason: SlowExitReason::Int32Overflow,
                            });
                        }
                    }
                    (None, Some(0)) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        let mod_zero = enc.jmp_rel32();
                        pending_slows.push(PendingSlow {
                            site: mod_zero,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                    }
                    (None, Some(1 | -1)) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        // `negative % ±1` is `-0.0`; `non-negative % ±1` is `+0`.
                        enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                        let neg = enc.js_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        enc.decq_r(Gpr::R13);
                        enc.movq_rr(Gpr::R14, Gpr::Rax);
                        emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    }
                    (None, Some(rc)) if rc > 1 && (rc & (rc - 1)) == 0 => {
                        // Power-of-two constant divisor (JITArithmetic.cpp::emitModByPowerOfTwoConstant):
                        // branchless bias avoids `idivl` while preserving truncated-toward-zero sign.
                        let mask = rc - 1;
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                        enc.sarl_i8r(31, Gpr::Rcx);
                        enc.andl_ir(mask, Gpr::Rcx);
                        enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                        enc.addl_rr(Gpr::Rcx, Gpr::Rax);
                        enc.andl_ir(mask, Gpr::Rax);
                        enc.subl_rr(Gpr::Rcx, Gpr::Rax);
                        // Negative dividend with zero remainder must slow-exit for `-0.0`.
                        enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                        let nonneg = enc.jns_rel32();
                        enc.testl_rr(Gpr::Rax, Gpr::Rax);
                        let neg_zero = enc.je_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg_zero,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        let mod_ok = enc.len();
                        enc.patch_rel32(nonneg, mod_ok)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.decq_r(Gpr::R13);
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                        emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    }
                    (None, Some(rc)) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        // `rc != 0` and `rc != -1`, so `idivl` cannot trap with #DE.
                        enc.movl_i32r(rc, Gpr::Rcx);
                        enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                        enc.cdq();
                        enc.idivl_r(Gpr::Rcx);
                        enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                        let nonneg = enc.jns_rel32();
                        enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                        let neg_zero = enc.je_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg_zero,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        let mod_ok = enc.len();
                        enc.patch_rel32(nonneg, mod_ok)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.decq_r(Gpr::R13);
                        enc.movl_rr(Gpr::Rdx, Gpr::Rax);
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                        emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    }
                    (lhs_opt, None) => {
                        if let Some(lc) = lhs_opt {
                            enc.movl_i32r(lc, Gpr::Rsi);
                        } else {
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                            pending_slows.push(PendingSlow {
                                site: lhs_bad,
                                pc,
                                reason: SlowExitReason::LhsNotInt32,
                            });
                        }
                        emit_load_vreg(&mut enc, rhs, Gpr::Rcx)?;
                        let rhs_bad = enc.branch_if_not_int32(Gpr::Rcx, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: rhs_bad,
                            pc,
                            reason: SlowExitReason::RhsNotInt32,
                        });
                        // Guard divisor == 0 and (i32::MIN, -1) before `idivl` to prevent #DE.
                        enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                        let mod_zero = enc.je_rel32();
                        pending_slows.push(PendingSlow {
                            site: mod_zero,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        if lhs_opt.is_none() || lhs_opt == Some(i32::MIN) {
                            enc.cmpl_ir(-1, Gpr::Rcx);
                            let not_neg1 = enc.jne_rel32();
                            enc.cmpl_ir(i32::MIN, Gpr::Rsi);
                            let min_ovf = enc.je_rel32();
                            pending_slows.push(PendingSlow {
                                site: min_ovf,
                                pc,
                                reason: SlowExitReason::Int32Overflow,
                            });
                            let safe_mod = enc.len();
                            enc.patch_rel32(not_neg1, safe_mod)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                        enc.cdq();
                        enc.idivl_r(Gpr::Rcx);
                        match lhs_opt {
                            Some(lc) if lc >= 0 => {}
                            Some(_) => {
                                enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                                let neg_zero = enc.je_rel32();
                                pending_slows.push(PendingSlow {
                                    site: neg_zero,
                                    pc,
                                    reason: SlowExitReason::Int32Overflow,
                                });
                            }
                            None => {
                                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                                let nonneg = enc.jns_rel32();
                                enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                                let neg_zero = enc.je_rel32();
                                pending_slows.push(PendingSlow {
                                    site: neg_zero,
                                    pc,
                                    reason: SlowExitReason::Int32Overflow,
                                });
                                let mod_ok = enc.len();
                                enc.patch_rel32(nonneg, mod_ok)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                        }
                        enc.decq_r(Gpr::R13);
                        enc.movl_rr(Gpr::Rdx, Gpr::Rax);
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                        emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    }
                }
            }
            "op_bitand" | "op_bitor" | "op_bitxor" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                validate_binary_profile(inst, pc, sites)?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                match (lhs_const, rhs_const) {
                    (Some(lc), Some(rc)) => {
                        let folded = match opcode.name {
                            "op_bitand" => lc & rc,
                            "op_bitor" => lc | rc,
                            "op_bitxor" => lc ^ rc,
                            _ => unreachable!(),
                        };
                        enc.decq_r(Gpr::R13);
                        enc.movl_i32r(folded, Gpr::Rax);
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                    }
                    (Some(c), None) | (None, Some(c)) => {
                        let (var, reason) = if lhs_const.is_some() {
                            (rhs, SlowExitReason::RhsNotInt32)
                        } else {
                            (lhs, SlowExitReason::LhsNotInt32)
                        };
                        emit_load_vreg(&mut enc, var, Gpr::Rsi)?;
                        let bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: bad,
                            pc,
                            reason,
                        });
                        enc.decq_r(Gpr::R13);
                        match (opcode.name, c) {
                            ("op_bitand", -1) | ("op_bitor" | "op_bitxor", 0) => {
                                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                            }
                            ("op_bitand", imm) => {
                                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                                enc.andl_ir(imm, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            ("op_bitor", imm) => {
                                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                                enc.orl_ir(imm, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            ("op_bitxor", imm) => {
                                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                                enc.xorl_ir(imm, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            _ => unreachable!(),
                        }
                    }
                    (None, None) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: rhs_bad,
                            pc,
                            reason: SlowExitReason::RhsNotInt32,
                        });
                        enc.decq_r(Gpr::R13);
                        enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                        match opcode.name {
                            "op_bitand" => enc.andl_rr(Gpr::Rdx, Gpr::Rax),
                            "op_bitor" => enc.orl_rr(Gpr::Rdx, Gpr::Rax),
                            "op_bitxor" => enc.xorl_rr(Gpr::Rdx, Gpr::Rax),
                            _ => unreachable!(),
                        }
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                    }
                }
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_bitnot" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rax, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_int,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.decq_r(Gpr::R13);
                enc.notl_r(Gpr::Rax);
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_negate" => {
                // Fast Int32 negation for non-zero, non-i32::MIN values, with inline SSE2 double
                // promotion for `0` (-0.0), `i32::MIN` (+2147483648.0), and boxed doubles
                // (purifying NaN and canonicalizing `-(-0.0) -> Int32(0)` and `-(2^31) -> i32::MIN`).
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;

                let mut to_double = Vec::new();
                to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                to_double.push(enc.je_rel32());
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.negl_r(Gpr::Rax);
                to_double.push(enc.jo_rel32());
                enc.decq_r(Gpr::R13);
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
                let done = enc.jmp_rel32();

                let double_path = enc.len();
                for site in to_double {
                    enc.patch_rel32(site, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                let not_num = enc
                    .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                pending_slows.push(PendingSlow {
                    site: not_num,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rax);
                enc.movq_i64r(1u64 << 63, Gpr::Rcx);
                enc.xorq_rr(Gpr::Rcx, Gpr::Rax);
                enc.movq_gpr_xmm(Gpr::Rax, Xmm::Xmm0);
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;

                let after = enc.len();
                enc.patch_rel32(done, after)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            }
            "op_lshift" | "op_rshift" | "op_urshift" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                if opcode.name != "op_urshift" {
                    validate_binary_profile(inst, pc, sites)?;
                }

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                match (lhs_const, rhs_const) {
                    (Some(lc), Some(rc)) => {
                        let shift = (rc as u32) & 0x1f;
                        let folded = match opcode.name {
                            "op_lshift" => lc.wrapping_shl(shift),
                            "op_rshift" => lc.wrapping_shr(shift),
                            "op_urshift" => (lc as u32).wrapping_shr(shift) as i32,
                            _ => unreachable!(),
                        };
                        enc.decq_r(Gpr::R13);
                        enc.movl_i32r(folded, Gpr::Rax);
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                    }
                    (None, Some(rc)) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        enc.decq_r(Gpr::R13);
                        let shift = ((rc as u32) & 0x1f) as u8;
                        if shift == 0 {
                            enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                        } else {
                            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                            match opcode.name {
                                "op_lshift" => enc.shll_i8r(shift, Gpr::Rax),
                                "op_rshift" => enc.sarl_i8r(shift, Gpr::Rax),
                                "op_urshift" => enc.shrl_i8r(shift, Gpr::Rax),
                                _ => unreachable!(),
                            }
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                        }
                    }
                    (Some(lc), None) => {
                        emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                        let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: rhs_bad,
                            pc,
                            reason: SlowExitReason::RhsNotInt32,
                        });
                        enc.decq_r(Gpr::R13);
                        enc.movl_i32r(lc, Gpr::Rax);
                        enc.movl_rr(Gpr::Rdx, Gpr::Rcx);
                        match opcode.name {
                            "op_lshift" => enc.shll_cl_r(Gpr::Rax),
                            "op_rshift" => enc.sarl_cl_r(Gpr::Rax),
                            "op_urshift" => enc.shrl_cl_r(Gpr::Rax),
                            _ => unreachable!(),
                        }
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                    }
                    (None, None) => {
                        emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                        emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                        let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: lhs_bad,
                            pc,
                            reason: SlowExitReason::LhsNotInt32,
                        });
                        let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        pending_slows.push(PendingSlow {
                            site: rhs_bad,
                            pc,
                            reason: SlowExitReason::RhsNotInt32,
                        });
                        enc.decq_r(Gpr::R13);
                        enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                        enc.movl_rr(Gpr::Rdx, Gpr::Rcx);
                        match opcode.name {
                            "op_lshift" => enc.shll_cl_r(Gpr::Rax),
                            "op_rshift" => enc.sarl_cl_r(Gpr::Rax),
                            "op_urshift" => enc.shrl_cl_r(Gpr::Rax),
                            _ => unreachable!(),
                        }
                        enc.orq_rr(Gpr::R14, Gpr::Rax);
                    }
                }
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_unsigned" => {
                // JSC emits `op_unsigned` after `op_urshift` to expose the unsigned 32-bit
                // value: non-negative Int32 passes through untouched, while negative Int32
                // (values in 2^31..2^32) slow-exits to box as an IEEE-754 double.
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rax, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_int,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                let neg_u32 = enc.js_rel32();
                pending_slows.push(PendingSlow {
                    site: neg_u32,
                    pc,
                    reason: SlowExitReason::Int32Overflow,
                });
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_to_numeric" | "op_to_number" => {
                // Any boxed Number (Int32 or IEEE-754 Double) is already numeric and passes
                // through untouched; non-numbers (strings, booleans, BigInt, objects) slow-exit.
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;
                let not_num = enc.branch_if_not_number(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_num,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rsi, dst)?;
            }
            "op_inc" | "op_dec" => {
                let slot = expect_local(inst, 0, locals)?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, VirtualRegister::Local(slot), Gpr::Rsi)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_int,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if opcode.name == "op_inc" {
                    enc.addl_ir(1, Gpr::Rax);
                } else {
                    enc.subl_ir(1, Gpr::Rax);
                }
                let overflow = enc.jo_rel32();
                pending_slows.push(PendingSlow {
                    site: overflow,
                    pc,
                    reason: SlowExitReason::Int32Overflow,
                });
                enc.box_int32(Gpr::Rax, Gpr::Rax, Gpr::R14);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, slot)?;
            }
            "op_not" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;

                // Fast paths for booleans, null/undefined (falsy -> true), and Int32.
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_int,
                    pc,
                    reason: SlowExitReason::NonInt32OrBooleanCondition,
                });
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();

                // Falsy operand -> result is VALUE_TRUE.
                let falsy_label = enc.len();
                enc.patch_rel32(is_false_1, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nullish, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_i32r(VALUE_TRUE as i32, Gpr::Rax);
                let done = enc.jmp_rel32();

                // Truthy operand -> result is VALUE_FALSE.
                let truthy_label = enc.len();
                enc.patch_rel32(is_true_1, truthy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_2, truthy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);

                let store_label = enc.len();
                enc.patch_rel32(done, store_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_eq_null" | "op_is_undefined_or_null" | "op_neq_null" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let cond = if opcode.name == "op_neq_null" {
                    Condition::NotEqual
                } else {
                    Condition::Equal
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                enc.setcc_r(cond, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_below" | "op_beloweq" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let cond = if opcode.name == "op_below" {
                    Condition::Below
                } else {
                    Condition::BelowOrEqual
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: lhs_bad,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: rhs_bad,
                    pc,
                    reason: SlowExitReason::RhsNotInt32,
                });
                // `Word::get_u32()` requires both Int32 values to be non-negative.
                enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                enc.orl_rr(Gpr::Rdx, Gpr::Rcx);
                enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                let neg = enc.js_rel32();
                pending_slows.push(PendingSlow {
                    site: neg,
                    pc,
                    reason: SlowExitReason::Int32Overflow,
                });
                enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                enc.setcc_r(cond, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_less" | "op_lesseq" | "op_greater" | "op_greatereq" | "op_eq" | "op_neq"
            | "op_stricteq" | "op_nstricteq" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let cond = comparison_condition(opcode.name);
                let is_strict = matches!(opcode.name, "op_stricteq" | "op_nstricteq");
                let is_loose_eq = matches!(opcode.name, "op_eq" | "op_neq");
                let lhs_misc = const_misc_immediate(lhs, block.constants());
                let rhs_misc = const_misc_immediate(rhs, block.constants());
                let lhs_int = const_int32(lhs, block.constants());
                let rhs_int = const_int32(rhs, block.constants());

                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                if is_strict && (lhs_misc.is_some() || rhs_misc.is_some()) {
                    let (var, imm) = match (lhs_misc, rhs_misc) {
                        (Some(imm), _) => (rhs, imm),
                        (None, Some(imm)) => (lhs, imm),
                        (None, None) => unreachable!(),
                    };
                    emit_load_vreg(&mut enc, var, Gpr::Rsi)?;
                    enc.cmpq_ir(imm as i32, Gpr::Rsi);
                    enc.setcc_r(cond, Gpr::Rax);
                } else if is_loose_eq
                    && (lhs_misc.is_some_and(is_nullish_bits)
                        || rhs_misc.is_some_and(is_nullish_bits))
                {
                    let var = if lhs_misc.is_some_and(is_nullish_bits) {
                        rhs
                    } else {
                        lhs
                    };
                    emit_load_vreg(&mut enc, var, Gpr::Rax)?;
                    enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                    enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                    enc.setcc_r(cond, Gpr::Rax);
                } else if !is_strict && (lhs_int.is_some() || rhs_int.is_some()) {
                    match (lhs_int, rhs_int) {
                        (Some(lc), Some(rc)) => {
                            let res = eval_int32_cond(cond, lc, rc);
                            enc.movl_i32r(if res { 1 } else { 0 }, Gpr::Rax);
                        }
                        (None, Some(rc)) => {
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                            pending_slows.push(PendingSlow {
                                site: lhs_bad,
                                pc,
                                reason: SlowExitReason::LhsNotInt32,
                            });
                            enc.cmpl_ir(rc, Gpr::Rsi);
                            enc.setcc_r(cond, Gpr::Rax);
                        }
                        (Some(lc), None) => {
                            emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                            let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                            pending_slows.push(PendingSlow {
                                site: rhs_bad,
                                pc,
                                reason: SlowExitReason::RhsNotInt32,
                            });
                            enc.cmpl_ir(lc, Gpr::Rdx);
                            enc.setcc_r(swap_condition(cond), Gpr::Rax);
                        }
                        (None, None) => unreachable!(),
                    }
                } else if is_strict {
                    // Variable strict equality: fast path for both Int32 OR either operand a misc
                    // immediate (`null`, `undefined`, `true`, `false` -> `word <= VALUE_UNDEFINED`).
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                    let lhs_is_misc = enc.jbe_rel32();
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                    let rhs_is_misc = enc.jbe_rel32();
                    let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: lhs_bad,
                        pc,
                        reason: SlowExitReason::LhsNotInt32,
                    });
                    let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: rhs_bad,
                        pc,
                        reason: SlowExitReason::RhsNotInt32,
                    });
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    let done_int = enc.jmp_rel32();

                    let misc_cmp = enc.len();
                    enc.patch_rel32(lhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);

                    let done_cmp = enc.len();
                    enc.patch_rel32(done_int, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.setcc_r(cond, Gpr::Rax);
                } else {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: lhs_bad,
                        pc,
                        reason: SlowExitReason::LhsNotInt32,
                    });
                    let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: rhs_bad,
                        pc,
                        reason: SlowExitReason::RhsNotInt32,
                    });
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(cond, Gpr::Rax);
                }
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_jmp" => {
                let target_bc = resolve_target(inst, lookup)?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
                let jmp = enc.jmp_rel32();
                pending_jumps.push(PendingJump {
                    site: jmp,
                    target_bc,
                });
            }
            "op_jeq_null" | "op_jundefined_or_null" | "op_jneq_null" | "op_jnundefined_or_null" => {
                let val_reg = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let target_bc = resolve_target(inst, lookup)?;
                let jump_on_nullish =
                    matches!(opcode.name, "op_jeq_null" | "op_jundefined_or_null");

                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, val_reg, Gpr::Rax)?;
                enc.decq_r(Gpr::R13);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let taken = if jump_on_nullish {
                    enc.je_rel32()
                } else {
                    enc.jne_rel32()
                };
                pending_jumps.push(PendingJump {
                    site: taken,
                    target_bc,
                });
            }
            "op_jtrue" | "op_jfalse" => {
                let cond_reg = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let target_bc = resolve_target(inst, lookup)?;
                let jump_on_true = opcode.name == "op_jtrue";

                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, cond_reg, Gpr::Rsi)?;

                // Fast path for booleans (VALUE_TRUE=7, VALUE_FALSE=6), null/undefined (falsy),
                // and boxed Int32.
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_int,
                    pc,
                    reason: SlowExitReason::NonInt32OrBooleanCondition,
                });
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();

                let false_label = enc.len();
                enc.patch_rel32(is_false_1, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nullish, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                let skip_true = if jump_on_true {
                    enc.jmp_rel32()
                } else {
                    let taken = enc.jmp_rel32();
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                    // Unreachable fallthrough marker; we'll still jump past true_label cleanly.
                    BranchSite {
                        branch: taken.branch,
                        branch_offset: taken.branch_offset,
                        disp32_offset: taken.disp32_offset,
                        next_ip_offset: taken.next_ip_offset,
                    }
                };

                let true_label = enc.len();
                enc.patch_rel32(is_true_1, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_2, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                if jump_on_true {
                    let taken = enc.jmp_rel32();
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                    let after = enc.len();
                    enc.patch_rel32(skip_true, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_jbelow" | "op_jbeloweq" => {
                let lhs = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let target_bc = resolve_target(inst, lookup)?;
                let cond = if opcode.name == "op_jbelow" {
                    Condition::Below
                } else {
                    Condition::BelowOrEqual
                };

                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: lhs_bad,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: rhs_bad,
                    pc,
                    reason: SlowExitReason::RhsNotInt32,
                });
                enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                enc.orl_rr(Gpr::Rdx, Gpr::Rcx);
                enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                let neg = enc.js_rel32();
                pending_slows.push(PendingSlow {
                    site: neg,
                    pc,
                    reason: SlowExitReason::Int32Overflow,
                });
                enc.decq_r(Gpr::R13);
                enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                let taken = enc.jcc_rel32_cond(cond);
                pending_jumps.push(PendingJump {
                    site: taken,
                    target_bc,
                });
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                let lhs = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let target_bc = resolve_target(inst, lookup)?;
                let cond = fused_jump_condition(opcode.name);
                let is_strict = matches!(opcode.name, "op_jstricteq" | "op_jnstricteq");
                let is_loose_eq = matches!(opcode.name, "op_jeq" | "op_jneq");
                let lhs_misc = const_misc_immediate(lhs, block.constants());
                let rhs_misc = const_misc_immediate(rhs, block.constants());
                let lhs_int = const_int32(lhs, block.constants());
                let rhs_int = const_int32(rhs, block.constants());

                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                if is_strict && (lhs_misc.is_some() || rhs_misc.is_some()) {
                    let (var, imm) = match (lhs_misc, rhs_misc) {
                        (Some(imm), _) => (rhs, imm),
                        (None, Some(imm)) => (lhs, imm),
                        (None, None) => unreachable!(),
                    };
                    emit_load_vreg(&mut enc, var, Gpr::Rsi)?;
                    enc.decq_r(Gpr::R13);
                    enc.cmpq_ir(imm as i32, Gpr::Rsi);
                    let taken = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                } else if is_loose_eq
                    && (lhs_misc.is_some_and(is_nullish_bits)
                        || rhs_misc.is_some_and(is_nullish_bits))
                {
                    let var = if lhs_misc.is_some_and(is_nullish_bits) {
                        rhs
                    } else {
                        lhs
                    };
                    emit_load_vreg(&mut enc, var, Gpr::Rax)?;
                    enc.decq_r(Gpr::R13);
                    enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                    enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                    let taken = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                } else if !is_strict && (lhs_int.is_some() || rhs_int.is_some()) {
                    match (lhs_int, rhs_int) {
                        (Some(lc), Some(rc)) => {
                            enc.decq_r(Gpr::R13);
                            if eval_int32_cond(cond, lc, rc) {
                                let taken = enc.jmp_rel32();
                                pending_jumps.push(PendingJump {
                                    site: taken,
                                    target_bc,
                                });
                            }
                        }
                        (None, Some(rc)) => {
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                            pending_slows.push(PendingSlow {
                                site: lhs_bad,
                                pc,
                                reason: SlowExitReason::LhsNotInt32,
                            });
                            enc.decq_r(Gpr::R13);
                            enc.cmpl_ir(rc, Gpr::Rsi);
                            let taken = enc.jcc_rel32_cond(cond);
                            pending_jumps.push(PendingJump {
                                site: taken,
                                target_bc,
                            });
                        }
                        (Some(lc), None) => {
                            emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                            let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                            pending_slows.push(PendingSlow {
                                site: rhs_bad,
                                pc,
                                reason: SlowExitReason::RhsNotInt32,
                            });
                            enc.decq_r(Gpr::R13);
                            enc.cmpl_ir(lc, Gpr::Rdx);
                            let taken = enc.jcc_rel32_cond(swap_condition(cond));
                            pending_jumps.push(PendingJump {
                                site: taken,
                                target_bc,
                            });
                        }
                        (None, None) => unreachable!(),
                    }
                } else if is_strict {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                    let lhs_is_misc = enc.jbe_rel32();
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                    let rhs_is_misc = enc.jbe_rel32();
                    let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: lhs_bad,
                        pc,
                        reason: SlowExitReason::LhsNotInt32,
                    });
                    let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: rhs_bad,
                        pc,
                        reason: SlowExitReason::RhsNotInt32,
                    });
                    enc.decq_r(Gpr::R13);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    let taken_int = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken_int,
                        target_bc,
                    });
                    let fallthrough = enc.jmp_rel32();

                    let misc_cmp = enc.len();
                    enc.patch_rel32(lhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.decq_r(Gpr::R13);
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                    let taken_misc = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken_misc,
                        target_bc,
                    });

                    let after = enc.len();
                    enc.patch_rel32(fallthrough, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                } else {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    let lhs_bad = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: lhs_bad,
                        pc,
                        reason: SlowExitReason::LhsNotInt32,
                    });
                    let rhs_bad = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    pending_slows.push(PendingSlow {
                        site: rhs_bad,
                        pc,
                        reason: SlowExitReason::RhsNotInt32,
                    });
                    enc.decq_r(Gpr::R13);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    let taken = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                }
            }
            "op_ret" => {
                let src = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                let jmp = enc.jmp_rel32();
                pending_returns.push(jmp);
            }
            _ => {
                return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                    offset: pc,
                    opcode,
                }));
            }
        }
    }

    // Defensive fallthrough guard if bytecode ended without op_ret: report slow exit at end.
    let fallthrough_pc = bytes.len();
    let jmp = enc.jmp_rel32();
    pending_slows.push(PendingSlow {
        site: jmp,
        pc: fallthrough_pc,
        reason: SlowExitReason::DirectSlowCall,
    });

    // Optional OSR loop entry stub: runs the identical prologue and jumps to `osr_bc_target`.
    let mut valid_entries = vec![0usize];
    let osr_entry = if let Some(bc_target) = osr_bc_target {
        let &native_target = bc_to_native.get(&bc_target).ok_or(CompileError::Refused(
            RefusalReason::MissingOsrTarget(bc_target),
        ))?;
        let osr_native_entry = enc.len();
        emit_prologue(&mut enc);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(osr_native_entry);
        Some((bc_target, osr_native_entry))
    } else {
        None
    };

    // Shared return epilogue: `rax` already holds the boxed JSVALUE64 return word.
    let return_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(EXIT_KIND_RETURN as i32, CTX_EXIT_KIND_OFFSET, Gpr::R15);
    emit_epilogue(&mut enc);

    // Shared slow-exit epilogue: `rax` = pc, `rdx` = reason code.
    let slow_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(EXIT_KIND_SLOW_EXIT as i32, CTX_EXIT_KIND_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rdx, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc);

    // Shared budget-exceeded epilogue: `rax` = pc.
    let budget_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(
        EXIT_KIND_BUDGET_EXCEEDED as i32,
        CTX_EXIT_KIND_OFFSET,
        Gpr::R15,
    );
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_i32m(0, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc);

    // Deduplicated per-(pc, reason) slow-exit trampolines.
    let mut slow_trampolines: HashMap<(usize, u64), usize> = HashMap::new();
    for pending in pending_slows {
        let key = (pending.pc, pending.reason as u64);
        let target = if let Some(&offset) = slow_trampolines.get(&key) {
            offset
        } else {
            let pc_i32 = i32::try_from(pending.pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let offset = enc.len();
            enc.movl_i32r(pc_i32, Gpr::Rax);
            enc.movl_i32r(pending.reason as i32, Gpr::Rdx);
            let jmp = enc.jmp_rel32();
            enc.patch_rel32(jmp, slow_epilogue)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            slow_trampolines.insert(key, offset);
            offset
        };
        enc.patch_rel32(pending.site, target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    // Deduplicated per-pc budget-exceeded trampolines.
    let mut budget_trampolines: HashMap<usize, usize> = HashMap::new();
    for pending in pending_budgets {
        let target = if let Some(&offset) = budget_trampolines.get(&pending.pc) {
            offset
        } else {
            let pc_i32 = i32::try_from(pending.pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let offset = enc.len();
            enc.movl_i32r(pc_i32, Gpr::Rax);
            let jmp = enc.jmp_rel32();
            enc.patch_rel32(jmp, budget_epilogue)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            budget_trampolines.insert(pending.pc, offset);
            offset
        };
        enc.patch_rel32(pending.site, target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    // Link all bytecode-to-bytecode jumps and return jumps.
    for pending in pending_jumps {
        let &native_target = bc_to_native
            .get(&pending.target_bc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: pending.target_bc,
            }))?;
        enc.patch_rel32(pending.site, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    for ret_jmp in pending_returns {
        enc.patch_rel32(ret_jmp, return_epilogue)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    let code_bytes = enc.into_bytes();
    if code_bytes.len() > MAX_CODE_BYTES {
        return Err(CompileError::Platform(PlatformError::CodeTooLarge {
            size: code_bytes.len(),
            limit: MAX_CODE_BYTES,
        }));
    }
    let verified = VerifiedCode::from_compiler(code_bytes, valid_entries);
    let buffer = ExecutableBuffer::map(&verified).map_err(CompileError::Platform)?;
    let snapshot = verified.bytes().to_vec();

    Ok(CompiledBaselineBlock {
        function_index,
        locals,
        parameters,
        constants: block.constants().to_vec(),
        osr_entry,
        code_bytes: snapshot,
        buffer,
    })
}

fn emit_prologue(enc: &mut X86_64Encoder) {
    enc.push_r(Gpr::Rbx);
    enc.push_r(Gpr::Rbp);
    enc.push_r(Gpr::R12);
    enc.push_r(Gpr::R13);
    enc.push_r(Gpr::R14);
    enc.push_r(Gpr::R15);
    enc.subq_ir(8, Gpr::Rsp);
    enc.movq_rr(Gpr::Rdi, Gpr::R15);
    enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Gpr::R15, Gpr::Rbx);
    enc.movq_mr(CTX_ARGS_PTR_OFFSET, Gpr::R15, Gpr::Rbp);
    enc.movq_mr(CTX_CONSTANTS_PTR_OFFSET, Gpr::R15, Gpr::R12);
    enc.movq_mr(CTX_BUDGET_OFFSET, Gpr::R15, Gpr::R13);
    enc.movq_i64r(NUMBER_TAG, Gpr::R14);
}

fn emit_epilogue(enc: &mut X86_64Encoder) {
    enc.addq_ir(8, Gpr::Rsp);
    enc.pop_r(Gpr::R15);
    enc.pop_r(Gpr::R14);
    enc.pop_r(Gpr::R13);
    enc.pop_r(Gpr::R12);
    enc.pop_r(Gpr::Rbp);
    enc.pop_r(Gpr::Rbx);
    enc.ret();
}

fn emit_budget_check(enc: &mut X86_64Encoder, pc: usize, pending: &mut Vec<PendingBudget>) {
    enc.testq_rr(Gpr::R13, Gpr::R13);
    let site = enc.je_rel32();
    pending.push(PendingBudget { site, pc });
}

fn emit_init_locals_undefined(enc: &mut X86_64Encoder, locals: usize) -> Result<(), CompileError> {
    if locals == 0 {
        return Ok(());
    }
    enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::Rax);
    if locals <= 16 {
        for slot in 0..locals {
            let disp = slot_disp(slot)?;
            enc.movq_rm(Gpr::Rax, disp, Gpr::Rbx);
        }
    } else {
        let count = i32::try_from(locals)
            .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
        enc.movl_i32r(count, Gpr::Rcx);
        enc.movq_rr(Gpr::Rbx, Gpr::Rdx);
        let loop_start = enc.len();
        enc.movq_rm(Gpr::Rax, 0, Gpr::Rdx);
        enc.addq_ir(8, Gpr::Rdx);
        enc.decq_r(Gpr::Rcx);
        let loop_back = enc.jne_rel32();
        enc.patch_rel32(loop_back, loop_start)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

fn emit_load_vreg(
    enc: &mut X86_64Encoder,
    vreg: VirtualRegister,
    dst: Gpr,
) -> Result<(), CompileError> {
    match vreg {
        VirtualRegister::Local(index) => {
            enc.movq_mr(slot_disp(index as usize)?, Gpr::Rbx, dst);
        }
        VirtualRegister::Argument(offset) => {
            enc.movq_mr(slot_disp(offset as usize)?, Gpr::Rbp, dst);
        }
        VirtualRegister::Constant(index) => {
            enc.movq_mr(slot_disp(index as usize)?, Gpr::R12, dst);
        }
    }
    Ok(())
}

fn emit_store_local(
    enc: &mut X86_64Encoder,
    src: Gpr,
    local_index: u32,
) -> Result<(), CompileError> {
    enc.movq_rm(src, slot_disp(local_index as usize)?, Gpr::Rbx);
    Ok(())
}

fn slot_disp(index: usize) -> Result<i32, CompileError> {
    index
        .checked_mul(8)
        .and_then(|bytes| i32::try_from(bytes).ok())
        .ok_or(CompileError::Refused(RefusalReason::FrameOffsetOverflow))
}

fn check_disp_bound(count: usize) -> Result<(), CompileError> {
    if count == 0 {
        return Ok(());
    }
    slot_disp(count - 1).map(|_| ())
}

fn expect_local(
    inst: Instruction<'_>,
    operand_index: usize,
    locals: usize,
) -> Result<u32, CompileError> {
    let pc = inst.offset();
    let raw = inst.register(operand_index).ok_or(CompileError::Refused(
        RefusalReason::InvalidRegister {
            offset: pc,
            register: 0,
        },
    ))?;
    let Some(VirtualRegister::Local(index)) = VirtualRegister::from_offset(raw) else {
        return Err(CompileError::Refused(RefusalReason::InvalidRegister {
            offset: pc,
            register: raw,
        }));
    };
    if (index as usize) >= locals {
        return Err(CompileError::Refused(RefusalReason::RegisterOutOfRange {
            offset: pc,
            register: VirtualRegister::Local(index),
        }));
    }
    Ok(index)
}

fn expect_source(
    inst: Instruction<'_>,
    operand_index: usize,
    locals: usize,
    arg_limit: usize,
    const_len: usize,
) -> Result<VirtualRegister, CompileError> {
    let pc = inst.offset();
    let raw = inst.register(operand_index).ok_or(CompileError::Refused(
        RefusalReason::InvalidRegister {
            offset: pc,
            register: 0,
        },
    ))?;
    let vreg = VirtualRegister::from_offset(raw).ok_or(CompileError::Refused(
        RefusalReason::InvalidRegister {
            offset: pc,
            register: raw,
        },
    ))?;
    let in_bounds = match vreg {
        VirtualRegister::Local(i) => (i as usize) < locals,
        VirtualRegister::Argument(o) => (o as usize) < arg_limit,
        VirtualRegister::Constant(i) => (i as usize) < const_len,
    };
    if !in_bounds {
        return Err(CompileError::Refused(RefusalReason::RegisterOutOfRange {
            offset: pc,
            register: vreg,
        }));
    }
    Ok(vreg)
}

fn resolve_target(
    inst: Instruction<'_>,
    lookup: impl Fn(usize) -> Option<i32>,
) -> Result<usize, CompileError> {
    let pc = inst.offset();
    inst.branch_target(lookup)
        .map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?
        .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
            offset: pc,
        }))
}

#[derive(Clone, Copy)]
enum DoubleBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[allow(clippy::too_many_arguments)]
fn emit_double_binary_op(
    enc: &mut X86_64Encoder,
    op: DoubleBinaryOp,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    dst: u32,
    pc: usize,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
) -> Result<(), CompileError> {
    if let Some(lc) = const_number(lhs, constants) {
        enc.movq_i64r(lc.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
    } else {
        emit_load_vreg(enc, lhs, Gpr::Rsi)?;
        let lhs_not_num = enc
            .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        pending_slows.push(PendingSlow {
            site: lhs_not_num,
            pc,
            reason: SlowExitReason::LhsNotInt32,
        });
    }

    if let Some(rc) = const_number(rhs, constants) {
        enc.movq_i64r(rc.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
    } else {
        emit_load_vreg(enc, rhs, Gpr::Rdx)?;
        let rhs_not_num = enc
            .extract_number_to_xmm(Gpr::Rdx, Gpr::Rcx, Xmm::Xmm1, Gpr::R14)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        pending_slows.push(PendingSlow {
            site: rhs_not_num,
            pc,
            reason: SlowExitReason::RhsNotInt32,
        });
    }

    match op {
        DoubleBinaryOp::Add => enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        DoubleBinaryOp::Sub => enc.subsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        DoubleBinaryOp::Mul => enc.mulsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        DoubleBinaryOp::Div => enc.divsd_rr(Xmm::Xmm1, Xmm::Xmm0),
    }

    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::Rax, dst)?;
    Ok(())
}

fn const_int32(vreg: VirtualRegister, constants: &[RuntimeValue]) -> Option<i32> {
    let index = vreg.constant_index()?;
    constants
        .get(index as usize)
        .and_then(RuntimeValue::as_scalar)
        .and_then(ValueBits::as_i32)
}

fn const_number(vreg: VirtualRegister, constants: &[RuntimeValue]) -> Option<f64> {
    let index = vreg.constant_index()?;
    constants
        .get(index as usize)
        .and_then(RuntimeValue::as_scalar)
        .and_then(ValueBits::as_number)
}

fn const_double_only(vreg: VirtualRegister, constants: &[RuntimeValue]) -> bool {
    let Some(index) = vreg.constant_index() else {
        return false;
    };
    constants
        .get(index as usize)
        .and_then(RuntimeValue::as_scalar)
        .is_some_and(ValueBits::is_double)
}

fn const_misc_immediate(vreg: VirtualRegister, constants: &[RuntimeValue]) -> Option<u64> {
    let index = vreg.constant_index()?;
    let raw = constants
        .get(index as usize)
        .and_then(RuntimeValue::as_scalar)?
        .raw();
    matches!(raw, VALUE_NULL | VALUE_FALSE | VALUE_TRUE | VALUE_UNDEFINED).then_some(raw)
}

fn is_nullish_bits(raw: u64) -> bool {
    matches!(raw, VALUE_NULL | VALUE_UNDEFINED)
}

fn swap_condition(cond: Condition) -> Condition {
    match cond {
        Condition::Less => Condition::Greater,
        Condition::LessOrEqual => Condition::GreaterOrEqual,
        Condition::Greater => Condition::Less,
        Condition::GreaterOrEqual => Condition::LessOrEqual,
        other => other,
    }
}

fn eval_int32_cond(cond: Condition, lhs: i32, rhs: i32) -> bool {
    match cond {
        Condition::Less => lhs < rhs,
        Condition::LessOrEqual => lhs <= rhs,
        Condition::Greater => lhs > rhs,
        Condition::GreaterOrEqual => lhs >= rhs,
        Condition::Equal => lhs == rhs,
        Condition::NotEqual => lhs != rhs,
        _ => unreachable!(),
    }
}

fn validate_binary_profile(
    inst: Instruction<'_>,
    pc: usize,
    sites: &[crate::interpreter::BinaryArithProfile],
) -> Result<(), CompileError> {
    let Some(Value::Unsigned(profile_index)) = inst.operands().nth(3).map(|op| op.value) else {
        return Err(CompileError::Refused(RefusalReason::InvalidProfile {
            offset: pc,
            profile_index: u32::MAX,
        }));
    };
    if let Some(site) = sites.get(profile_index as usize) {
        if site.offset() != pc {
            return Err(CompileError::Refused(RefusalReason::InvalidProfile {
                offset: pc,
                profile_index,
            }));
        }
    } else if !sites.is_empty() {
        return Err(CompileError::Refused(RefusalReason::InvalidProfile {
            offset: pc,
            profile_index,
        }));
    }
    Ok(())
}

fn comparison_condition(name: &str) -> Condition {
    match name {
        "op_less" => Condition::Less,
        "op_lesseq" => Condition::LessOrEqual,
        "op_greater" => Condition::Greater,
        "op_greatereq" => Condition::GreaterOrEqual,
        "op_eq" | "op_stricteq" => Condition::Equal,
        "op_neq" | "op_nstricteq" => Condition::NotEqual,
        _ => unreachable!(),
    }
}

fn fused_jump_condition(name: &str) -> Condition {
    match name {
        "op_jless" | "op_jngreatereq" => Condition::Less,
        "op_jlesseq" | "op_jngreater" => Condition::LessOrEqual,
        "op_jgreater" | "op_jnlesseq" => Condition::Greater,
        "op_jgreatereq" | "op_jnless" => Condition::GreaterOrEqual,
        "op_jeq" | "op_jstricteq" => Condition::Equal,
        "op_jneq" | "op_jnstricteq" => Condition::NotEqual,
        _ => unreachable!(),
    }
}
