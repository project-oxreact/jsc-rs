// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITAddGenerator.h,JITAddGenerator.cpp,
//     JITSubGenerator.h,JITSubGenerator.cpp,JITMathIC.h,JITMathICInlineResult.h,
//     SnippetOperand.h,JIT.h,JITInlines.h,JITOperations.cpp}
//   Source/JavaScriptCore/bytecode/{ArithProfile.h,VirtualRegister.h}
//   Source/JavaScriptCore/parser/ResultType.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! First Baseline JIT lowering boundary over decoded JavaScriptCore bytecode.
//!
//! This module lowers decoded `op_add` and `op_sub` instructions from the
//! pinned JS bytecode stream (`Width::Narrow`, `Width::Wide16`, `Width::Wide32`)
//! into an explicit, inspectable [`BinaryArithPlan`] (aliased as [`AddPlan`]
//! and [`SubPlan`]) that records:
//!
//! - exact decoded bytecode offsets, widths, virtual registers, constant-pool
//!   specialization, profile indices and validated `OperandTypes`;
//! - Int32 operand guards, scratch selection and checked 32-bit add/sub steps
//!   modeled on `jit/JITArithmetic.cpp`, `jit/JITAddGenerator.{h,cpp}`,
//!   `jit/JITSubGenerator.{h,cpp}` and `jit/JITMathIC.h`;
//! - slow-case jump sites, elided-constant reload obligations, runtime helper
//!   selection (`operationValueAdd*` / `operationValueSub*`), exception-check
//!   requirements and post-instruction continuation offsets (`fastPathResumePoint`).
//!
//! This is a pure compilation and fast-path decision boundary. It allocates no
//! executable memory and does not alter default interpreter execution. Evaluating
//! a lowered plan executes only the guarded Int32 fast path and returns complete
//! [`FallbackMetadata`] whenever an operand is not a boxed Int32 (including
//! `-0.0`, other doubles, strings, booleans, `null`, `undefined`, objects,
//! symbols and `BigInt`) or when signed 32-bit addition or subtraction overflows.
//! The [`x86_64`] submodule lowers these plans into safe Linux x86-64 byte
//! buffers and slow-exit branch fixups without allocating executable memory.
//! The [`aarch64`] submodule begins the macOS ARM64 backend with checked
//! add/sub, `ret` and branch-fixup encoders, also emitting only data buffers.
//!
//! ```
//! use jsc_rs::baseline::{AddStepOutcome, lower_script};
//! use jsc_rs::compiler::compile;
//! use jsc_rs::interpreter::RuntimeValue;
//! use jsc_rs::values::ValueBits;
//!
//! let source: Vec<u16> = "let a = 19; a + 23;".encode_utf16().collect();
//! let script = compile(&source).unwrap();
//! let plans = lower_script(&script).unwrap();
//! assert_eq!(plans.len(), 1);
//! let outcome = plans[0]
//!     .evaluate(
//!         &RuntimeValue::Scalar(ValueBits::from_i32(19)),
//!         &RuntimeValue::Scalar(ValueBits::from_i32(23)),
//!     )
//!     .unwrap();
//! let AddStepOutcome::FastPath(result) = outcome else {
//!     panic!("expected Int32 fast path");
//! };
//! assert_eq!(result.value, ValueBits::from_i32(42));
//! ```

use crate::bytecode::{FIRST_CONSTANT_REGISTER, OPCODES};
use crate::compiler::Script;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

pub mod aarch64;
mod add;
#[cfg(feature = "baseline-jit")]
mod array_frame;
#[cfg(feature = "baseline-jit")]
mod array_native;
pub mod capacity;
pub mod deopt;
#[cfg(feature = "baseline-jit")]
#[path = "ftl/x86.rs"]
pub(crate) mod ftl_x86;
#[cfg(feature = "baseline-jit")]
mod function;
#[cfg(feature = "baseline-jit")]
mod host_call;
#[cfg(feature = "baseline-jit")]
pub use host_call::CallCache;
#[cfg(feature = "baseline-jit")]
pub(crate) use host_call::{CallFast, HostCalls};
#[cfg(feature = "baseline-jit")]
mod inline;
#[cfg(feature = "baseline-jit")]
mod numeric;
#[cfg(feature = "baseline-jit")]
mod platform;
mod profile;
#[cfg(feature = "baseline-jit")]
mod property_fast;
#[cfg(feature = "baseline-jit")]
mod retained;
#[cfg(feature = "baseline-jit")]
pub(crate) use retained::{RetainedExecutor, compile_retained_general};
#[cfg(feature = "baseline-jit")]
mod runtime;
pub mod safepoint;
#[cfg(feature = "baseline-jit")]
mod string_emit;
#[cfg(feature = "baseline-jit")]
mod string_fast_path;
#[cfg(feature = "baseline-jit")]
pub(crate) use runtime::{FrameLease, NativeFrame};
#[cfg(feature = "baseline-jit")]
mod typed_code;
#[cfg(feature = "baseline-jit")]
mod typed_memory;
#[cfg(feature = "baseline-jit")]
mod typed_window;
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[path = "wasm_compiler/x86.rs"]
pub(crate) mod wasm_native;
#[cfg(feature = "baseline-jit")]
pub(crate) mod weak;
pub mod x86_64;

pub use add::{
    AddInput, AddPlan, AddStepOutcome, BinaryArithOp, BinaryArithPlan, BinaryStepOutcome,
    DirectSlowReason, EvalError, FallbackMetadata, FallbackReason, FastOperandLoads,
    FastPathResult, FastPathStep, Int32AddFastPath, Int32BinaryFastPath, LoweringContext,
    LoweringError, MathIcInlineResult, NonInt32Kind, OperandReload, OperandSide, SlowCaseKind,
    SlowCaseSite, SlowPathEntry, SlowPathOperation, SlowPathPlan, SubPlan, SubStepOutcome,
    lower_block_adds, lower_block_arith, lower_block_subs, lower_function_adds,
    lower_function_arith, lower_function_subs, lower_op_add_at, lower_op_add_instruction,
    lower_op_sub_at, lower_op_sub_instruction, lower_script_adds, lower_script_arith,
    lower_script_function_adds, lower_script_function_arith, lower_script_function_subs,
    lower_script_subs, lower_stream_adds, lower_stream_arith, lower_stream_subs,
};
#[cfg(feature = "baseline-jit")]
pub use array_frame::{NativeArrayStats, Refusals};
#[cfg(feature = "baseline-jit")]
pub use function::{
    BaselineSiteKind, CallSiteKind, CompileError, CompiledBaselineBlock, ExecError,
    NativeExecution, PropertyAccessKind, RefusalReason, ScopeAccessKind, ScopeProvenance,
    SlowExitReason, compile_baseline_candidate, compile_script_entry,
    compile_script_entry_with_features, compile_script_function,
    compile_script_function_with_features,
};
#[cfg(feature = "baseline-jit")]
pub(crate) use function::{EntryKind, compile_retained_scalar};
#[cfg(feature = "baseline-jit")]
pub use numeric::math::CpuFeatures;
#[cfg(feature = "baseline-jit")]
pub use platform::PlatformError;
pub use profile::{
    BinaryArithProfile, ObservedResults, ObservedType, OperandTypes, ResultType, SnippetOperand,
};
#[cfg(feature = "baseline-jit")]
pub use runtime::{
    BaselineRunResult, BaselineStats, BaselineTier, BlockTransitionCounters, CallSiteFeedback,
    CallSiteState, JettisonReason, PropertySiteFeedback, PropertySiteState, RootStats,
    execute_script_with_baseline, execute_script_with_baseline_and_output,
};
#[cfg(feature = "baseline-jit")]
pub use typed_window::NativeTypedStats;

/// Pinned JS opcode ID for `op_add` (`Bytecodes.h` / `src/bytecode/schema.rs`).
pub const OP_ADD: u8 = 161;

/// Pinned JS opcode ID for `op_sub` (`Bytecodes.h` / `src/bytecode/schema.rs`).
pub const OP_SUB: u8 = 164;

/// Sentinel invalid register offset (`VirtualRegister::invalidVirtualRegister`).
pub const INVALID_VIRTUAL_REGISTER: i32 = 0x3fff_ffff;

/// First non-header argument slot (`CallFrameSlot::thisArgument` on JSVALUE64).
pub const THIS_ARGUMENT_REGISTER: i32 = 5;

/// First formal parameter slot after `this` (`CallFrameSlot::firstArgument`).
pub const FIRST_ARGUMENT_REGISTER: i32 = 6;

const _: () = {
    assert!(OPCODES[OP_ADD as usize].id == OP_ADD);
    assert!(OPCODES[OP_ADD as usize].checkpoints == 1);
    assert!(OPCODES[OP_ADD as usize].operands.len() == 5);
    assert!(OPCODES[OP_SUB as usize].id == OP_SUB);
    assert!(OPCODES[OP_SUB as usize].checkpoints == 1);
    assert!(OPCODES[OP_SUB as usize].operands.len() == 5);
};

/// Bytecode instruction position and checkpoint (`bytecode/BytecodeIndex.h`).
///
/// `op_add` has a single checkpoint, so its checkpoint is always `0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BytecodeIndex {
    pub offset: usize,
    pub checkpoint: u8,
}

impl BytecodeIndex {
    #[must_use]
    pub const fn new(offset: usize) -> Self {
        Self {
            offset,
            checkpoint: 0,
        }
    }
}

/// Decoded JSC virtual register (`bytecode/VirtualRegister.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VirtualRegister {
    /// Local register `-1 - index` (`loc0` is `-1`).
    Local(u32),
    /// Argument register at raw offset `offset >= THIS_ARGUMENT_REGISTER`.
    /// On JSVALUE64, `5` is `this` and `6 + i` is formal argument `i`.
    Argument(u32),
    /// Constant-pool slot at `FIRST_CONSTANT_REGISTER + index`.
    Constant(u32),
}

impl VirtualRegister {
    /// Classify a decoded JSC virtual register offset.
    ///
    /// Rejects `INVALID_VIRTUAL_REGISTER` (`0x3fffffff`) and CallFrame header
    /// slots `0..THIS_ARGUMENT_REGISTER`.
    #[must_use]
    pub const fn from_offset(offset: i32) -> Option<Self> {
        if offset < 0 {
            Some(Self::Local((!offset) as u32))
        } else if offset >= FIRST_CONSTANT_REGISTER {
            Some(Self::Constant((offset - FIRST_CONSTANT_REGISTER) as u32))
        } else if offset >= THIS_ARGUMENT_REGISTER && offset != INVALID_VIRTUAL_REGISTER {
            Some(Self::Argument(offset as u32))
        } else {
            None
        }
    }

    /// Raw JSC virtual register offset.
    #[must_use]
    pub const fn offset(self) -> i32 {
        match self {
            Self::Local(index) => !(index as i32),
            Self::Argument(offset) => offset as i32,
            Self::Constant(index) => FIRST_CONSTANT_REGISTER + index as i32,
        }
    }

    #[must_use]
    pub const fn is_local(self) -> bool {
        matches!(self, Self::Local(_))
    }

    #[must_use]
    pub const fn is_constant(self) -> bool {
        matches!(self, Self::Constant(_))
    }

    #[must_use]
    pub const fn local_index(self) -> Option<u32> {
        match self {
            Self::Local(index) => Some(index),
            Self::Argument(_) | Self::Constant(_) => None,
        }
    }

    #[must_use]
    pub const fn constant_index(self) -> Option<u32> {
        match self {
            Self::Constant(index) => Some(index),
            Self::Local(_) | Self::Argument(_) => None,
        }
    }
}

/// Whether `word` is a well-formed JS scalar immediate (matching
/// `interpreter.rs`'s scalar frame read invariant).
pub(crate) const fn is_valid_js_scalar(word: ValueBits) -> bool {
    word.is_well_formed() && (word.is_number() || word.is_boolean() || word.is_undefined_or_null())
}

/// Convenience helper to lower every `op_add` in a compiled [`Script`]'s entry
/// stream using its real constant pool and local frame count.
pub fn lower_script(script: &Script) -> Result<Vec<AddPlan>, LoweringError> {
    lower_script_adds(script)
}

/// Extract a boxed `i32` from a runtime value when and only when it is a
/// well-formed JSValue Int32 (never `-0.0`, other doubles or non-numbers).
pub(crate) fn runtime_as_int32(value: &RuntimeValue) -> Option<i32> {
    match value {
        RuntimeValue::Scalar(word) if word.is_well_formed() => word.as_i32(),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
