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

pub(super) mod active;
use super::array_frame::{ArrayPlan, NativeArrayStats};
use super::is_valid_js_scalar;
use super::numeric::math::{self, ConstPowExp, CpuFeatures, MathIntrinsic};
use super::platform::{
    CTX_ARGS_PTR_OFFSET, CTX_BUDGET_OFFSET, CTX_CONSTANTS_PTR_OFFSET, CTX_EXIT_KIND_OFFSET,
    CTX_EXIT_PC_OFFSET, CTX_EXIT_REASON_OFFSET, CTX_GLOBAL_SCOPE_MASK_OFFSET,
    CTX_GLOBAL_THIS_OFFSET, CTX_INLINED_CALLS_OFFSET, CTX_LOCALS_PTR_OFFSET, CTX_MATH_HITS_OFFSET,
    CTX_MATH_LOOKUP_HITS_OFFSET, CTX_MATH_METHODS_PTR_OFFSET, CTX_MATH_OBJ_OFFSET,
    CTX_MATH_SCOPE_FALLBACKS_OFFSET, CTX_MATH_SCOPE_HITS_OFFSET, CTX_PROPERTY_BASES_PTR_OFFSET,
    CTX_PROPERTY_HITS_OFFSET, CTX_PROPERTY_LOG_CURSOR_OFFSET, CTX_PROPERTY_LOG_END_OFFSET,
    CTX_PROPERTY_VALUES_PTR_OFFSET, EXIT_KIND_BUDGET_EXCEEDED, EXIT_KIND_CALL_HANDOFF,
    EXIT_KIND_PROPERTY_HANDOFF, EXIT_KIND_RETURN, EXIT_KIND_SCOPE_HANDOFF, EXIT_KIND_SLOW_EXIT,
    ExecutableBuffer, MAX_CODE_BYTES, NativeFrameContext, PlatformError, VerifiedCode,
};
use super::profile::BinaryArithProfile;
use super::property_fast::{FastPropertySite, MAX_FAST_PROPERTY_SITES, MAX_FAST_STORE_LOG};
use super::runtime::{CELL_CALLABLE_BIT, CELL_OBJECT_BIT, FrameScratch, Incoming};
use super::string_emit::{
    StringCompareKind, const_string_length_key, const_string_method_slot,
    emit_check_method_fast_path, emit_shared_has_method_fast_path, emit_string_add_fast_path,
    emit_string_call_fast_path, emit_string_compare_branch, emit_string_compare_value,
    emit_string_index_fast_path, emit_string_length_fast_path, emit_string_method_load_fast_path,
    emit_typed_needs_script_fast_path, native_index_key,
};
use super::string_fast_path::{
    ActivationStringTables, PRISTINE_STRING_METHOD_COUNT, StringHandoffSite, StringMethodSlot,
};
use super::typed_window::{NativeTypedStats, TypedPlan};
use super::x86_64::{
    BranchSite, Condition, EncodeError, Gpr, LinkError, NUMBER_TAG, X86_64Encoder, Xmm,
    encode_arith,
};
use super::{
    DirectSlowReason, FIRST_ARGUMENT_REGISTER, FastOperandLoads, LoweringContext, LoweringError,
    SlowPathEntry, VirtualRegister, lower_op_add_instruction, lower_op_sub_instruction,
};
use crate::bytecode::{DecodeError, Instruction, Opcode, Value, instructions, validate_branches};
use crate::compiler::{ArrayCall, BaselineCandidate, BlockView, LoopLivenessError, Script};
use crate::interpreter::{Realm, RuntimeValue};
use crate::property::PropertyKey;
use crate::tiering::Event;
use crate::values::{
    NOT_CELL_MASK, UNDEFINED_TAG, VALUE_FALSE, VALUE_NULL, VALUE_TRUE, VALUE_UNDEFINED, ValueBits,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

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
    ThrowStaticError = 6,
    NonScalarPredicate = 7,
    Throw = 8,
    VmHelper = 9,
}

impl SlowExitReason {
    const fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::LhsNotInt32),
            2 => Some(Self::RhsNotInt32),
            3 => Some(Self::Int32Overflow),
            4 => Some(Self::NonInt32OrBooleanCondition),
            5 => Some(Self::DirectSlowCall),
            6 => Some(Self::ThrowStaticError),
            7 => Some(Self::NonScalarPredicate),
            8 => Some(Self::Throw),
            9 => Some(Self::VmHelper),
            _ => None,
        }
    }
}

/// Captured lexical scope or aliased arguments opcode kind recorded at a Baseline scope-handoff site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeAccessKind {
    GetFromScope,
    PutToScope,
    GetFromArguments,
    PutToArguments,
}

/// What a verified ancestor slot must hold before a hoisted scope read is valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeProvenance {
    /// The slot holds the current realm's exact `globalThis` object.
    GlobalThis,
    /// The slot holds a compiler readiness flag equal to `true` (non-TDZ).
    ReadyFlag,
}

/// Static operand metadata for a compiled captured-scope or aliased-arguments access site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct ScopeSite {
    pub kind: ScopeAccessKind,
    pub hops: u32,
    pub slot_index: u32,
    pub local_vreg: VirtualRegister,
    pub resume_pc: usize,
}

/// Call or construct opcode kind recorded at a Baseline call-handoff site (`jit/JITCall.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallSiteKind {
    Call,
    Construct,
    CallVarargs,
    ConstructVarargs,
}

/// Static operand metadata for a compiled `op_call`/`op_construct`/varargs site (`jit/JITCall.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct CallSite {
    pub kind: CallSiteKind,
    pub dst_local: u32,
    pub callee: VirtualRegister,
    pub callee_raw_reg: i32,
    pub arg_count_including_this: u32,
    pub this_local: u32,
    pub receiver_raw_reg: i32,
    pub args_raw_reg: i32,
    pub resume_pc: usize,
}

/// Property access opcode kind recorded at a Baseline property-handoff site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyAccessKind {
    GetById,
    PutById,
    GetByVal,
    PutByVal,
    PutByValDirect,
    InByVal,
    ToPropertyKey,
    StringMaterialization,
}

/// Static operand metadata for a compiled property access site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PropertySite {
    pub kind: PropertyAccessKind,
    pub dst_local: Option<u32>,
    pub base: VirtualRegister,
    pub key_const_index: Option<u32>,
    pub key_vreg: Option<VirtualRegister>,
    pub value_vreg: Option<VirtualRegister>,
    pub direct: bool,
    pub strict: bool,
    pub resume_pc: usize,
    pub fast_index: Option<u32>,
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
    /// Supported `op_call` handoff at exact bytecode offset `pc`, with compiled
    /// continuation ready at `resume_pc` once the VM call returns normally.
    /// Frame locals (including receiver and arguments) and `remaining_budget`
    /// reflect the exact pre-`op_call` state.
    CallHandoff {
        pc: usize,
        resume_pc: usize,
        remaining_budget: usize,
    },
    /// Supported property read/write handoff at exact bytecode offset `pc`, with
    /// compiled continuation ready at `resume_pc` once the access completes normally.
    /// Frame locals and `remaining_budget` reflect the exact pre-instruction state.
    PropertyHandoff {
        pc: usize,
        resume_pc: usize,
        kind: PropertyAccessKind,
        remaining_budget: usize,
    },
    /// Supported captured-scope or aliased-arguments handoff at exact bytecode offset `pc`,
    /// with compiled continuation ready at `resume_pc` once the access completes normally.
    /// Frame locals and `remaining_budget` reflect the exact pre-instruction state.
    ScopeHandoff {
        pc: usize,
        resume_pc: usize,
        kind: ScopeAccessKind,
        remaining_budget: usize,
    },
    /// Execution budget reached zero immediately before bytecode offset `pc`.
    BudgetExceeded { pc: usize },
}

/// Errors returned while marshaling or invoking a compiled Baseline block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    /// A fixed backing store changed while running a sealed native block.
    TypedWriteBack,
    /// A committed native call cannot be replayed at its root.
    ChainTransfer,
    /// An array that native code stored into would not take the numbers back.
    ArrayWriteBack,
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
    MissingCallResumeEntry(usize),
    MissingPropertyResumeEntry(usize),
    MissingScopeResumeEntry(usize),
    MissingSlowResumeEntry(usize),
    CorruptNativeExit {
        exit_kind: u64,
        exit_reason: u64,
    },
    NonScalarTableOverflow,
    /// A native scalar store's validated own-slot plan no longer matched.
    StorePlanStale,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Platform(err) => err.fmt(f),
            Self::ChainTransfer => f.write_str("invalid native call transfer"),
            Self::TypedWriteBack => f.write_str("typed array write-back failed"),
            Self::ArrayWriteBack => f.write_str("array write-back failed"),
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
            Self::MissingCallResumeEntry(offset) => {
                write!(
                    f,
                    "compiled block has no call continuation entry at bytecode offset {offset}"
                )
            }
            Self::MissingPropertyResumeEntry(offset) => {
                write!(
                    f,
                    "compiled block has no property continuation entry at bytecode offset {offset}"
                )
            }
            Self::MissingScopeResumeEntry(offset) => {
                write!(
                    f,
                    "compiled block has no scope continuation entry at bytecode offset {offset}"
                )
            }
            Self::MissingSlowResumeEntry(offset) => {
                write!(
                    f,
                    "compiled block has no slow-exit continuation entry at bytecode offset {offset}"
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
            Self::StorePlanStale => f.write_str("native scalar store plan is stale"),
        }
    }
}

impl std::error::Error for ExecError {}

/// Checked Baseline transition site category recorded during validated block compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaselineSiteKind {
    FunctionEntry,
    OsrLoop,
    CallHandoff,
    PropertyHandoff(PropertyAccessKind),
    ScopeHandoff(ScopeAccessKind),
    SlowResume,
}

/// A validated compiler-produced bytecode block compiled to strict-W^X Linux
/// x86-64 machine code.
pub struct CompiledBaselineBlock {
    function_index: Option<usize>,
    locals: usize,
    parameters: usize,
    has_exception_handlers: bool,
    constants: Vec<RuntimeValue>,
    inlined_callees: Vec<usize>,
    max_inlined_frame_words: usize,
    primary_osr_offset: Option<usize>,
    osr_entries: BTreeMap<usize, usize>,
    call_sites: BTreeMap<usize, CallSite>,
    call_resume_entries: BTreeMap<usize, usize>,
    property_resume_entries: BTreeMap<usize, usize>,
    property_sites: BTreeMap<usize, PropertySite>,
    pub(super) string_sites: BTreeMap<usize, StringHandoffSite>,
    fast_property_sites: Vec<FastPropertySite>,
    fast_property_slot_count: usize,
    fast_base_locals: Vec<u32>,
    fast_base_args: Vec<u32>,
    scope_resume_entries: BTreeMap<usize, usize>,
    scope_sites: BTreeMap<usize, ScopeSite>,
    slow_resume_targets: BTreeMap<usize, usize>,
    slow_resume_entries: BTreeMap<usize, usize>,
    code_bytes: Vec<u8>,
    buffer: ExecutableBuffer,
    /// The arrays the typed sites of this block index, and how well their windows pay.
    typed: TypedPlan,
    /// Whether this block uses native string descriptor tables (`length`, indexing, comparisons, methods).
    needs_string_tables: bool,
    /// Whether this block requires pre-allocated single-unit ASCII/UTF-16 cells.
    needs_ascii_cells: bool,
    /// Whether this block loads pristine `String.prototype` method handles.
    needs_string_methods: bool,
    /// The arrays the sites of this block read natively, and how well their copies pay.
    arrays: ArrayPlan,
    uses_global_this_fact: bool,
    math_lookup_mask: u32,
    math_global_scope_slots: Vec<(u32, usize, ScopeProvenance)>,
}

impl fmt::Debug for CompiledBaselineBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledBaselineBlock")
            .field("function_index", &self.function_index)
            .field("locals", &self.locals)
            .field("parameters", &self.parameters)
            .field("primary_osr_offset", &self.primary_osr_offset)
            .field("osr_entry_count", &self.osr_entries.len())
            .field("call_resume_count", &self.call_resume_entries.len())
            .field("property_resume_count", &self.property_resume_entries.len())
            .field("scope_resume_count", &self.scope_resume_entries.len())
            .field("slow_resume_count", &self.slow_resume_entries.len())
            .field("code_len", &self.code_bytes.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    FunctionEntry,
    OsrLoop(usize),
    CallResume(usize),
    PropertyResume(usize),
    ScopeResume(usize),
    SlowResume(usize),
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

    /// Whether this compiled block contains `try`/`catch`/`finally` exception handlers.
    #[must_use]
    pub const fn has_exception_handlers(&self) -> bool {
        self.has_exception_handlers
    }

    /// Sorted deduplicated function indices of pure scalar leaf callees inlined into this block.
    #[must_use]
    pub fn inlined_callees(&self) -> &[usize] {
        &self.inlined_callees
    }

    pub(crate) const fn max_inlined_frame_words(&self) -> usize {
        self.max_inlined_frame_words
    }

    /// Whether this block requires active-realm pristine `String.prototype` method handles.
    #[must_use]
    pub(crate) const fn needs_string_methods(&self) -> bool {
        self.needs_string_methods
    }

    /// Bytecode offset of the primary compiled OSR `op_loop_hint` entry, if present.
    #[must_use]
    pub const fn osr_bytecode_offset(&self) -> Option<usize> {
        self.primary_osr_offset
    }

    /// Sorted bytecode offsets of all compiled OSR `op_loop_hint` entries in this block.
    #[must_use]
    pub fn osr_bytecode_offsets(&self) -> Vec<usize> {
        self.osr_entries.keys().copied().collect()
    }

    /// Whether `offset` is a compiled OSR `op_loop_hint` entry in this block.
    #[must_use]
    pub fn has_osr_offset(&self, offset: usize) -> bool {
        self.osr_entries.contains_key(&offset)
    }

    /// Sorted bytecode offsets of compiled post-`op_call` continuation entries.
    #[must_use]
    pub fn call_resume_offsets(&self) -> Vec<usize> {
        self.call_resume_entries.keys().copied().collect()
    }

    /// Whether `resume_pc` is a compiled post-`op_call` continuation entry in this block.
    #[must_use]
    pub fn has_call_resume_offset(&self, resume_pc: usize) -> bool {
        self.call_resume_entries.contains_key(&resume_pc)
    }

    /// Sorted bytecode offsets of compiled `op_call` sites in this block.
    #[must_use]
    pub fn call_site_offsets(&self) -> Vec<usize> {
        self.call_sites.keys().copied().collect()
    }

    #[allow(dead_code)]
    pub(crate) fn call_site(&self, pc: usize) -> Option<&CallSite> {
        self.call_sites.get(&pc)
    }

    /// Call/construct opcode kind recorded at bytecode offset `pc`, if any.
    #[must_use]
    pub fn call_site_kind(&self, pc: usize) -> Option<CallSiteKind> {
        self.call_sites.get(&pc).map(|site| site.kind)
    }

    /// Sorted bytecode offsets of compiled post-property continuation entries.
    #[must_use]
    pub fn property_resume_offsets(&self) -> Vec<usize> {
        self.property_resume_entries.keys().copied().collect()
    }

    /// Whether `resume_pc` is a compiled post-property continuation entry in this block.
    #[must_use]
    pub fn has_property_resume_offset(&self, resume_pc: usize) -> bool {
        self.property_resume_entries.contains_key(&resume_pc)
    }

    #[allow(dead_code)]
    pub(crate) fn property_site(&self, pc: usize) -> Option<&PropertySite> {
        self.property_sites.get(&pc)
    }

    pub(crate) fn fast_property_sites(&self) -> &[FastPropertySite] {
        &self.fast_property_sites
    }

    pub(crate) fn fast_property_slot_count(&self) -> usize {
        self.fast_property_slot_count
    }

    pub(crate) fn fast_base_locals(&self) -> &[u32] {
        &self.fast_base_locals
    }

    pub(crate) fn fast_base_args(&self) -> &[u32] {
        &self.fast_base_args
    }

    /// Sorted bytecode offsets of compiled post-scope continuation entries.
    #[must_use]
    pub fn scope_resume_offsets(&self) -> Vec<usize> {
        self.scope_resume_entries.keys().copied().collect()
    }

    /// Whether `resume_pc` is a compiled post-scope continuation entry in this block.
    #[must_use]
    pub fn has_scope_resume_offset(&self, resume_pc: usize) -> bool {
        self.scope_resume_entries.contains_key(&resume_pc)
    }

    #[allow(dead_code)]
    pub(crate) fn scope_site(&self, pc: usize) -> Option<&ScopeSite> {
        self.scope_sites.get(&pc)
    }

    /// Sorted bytecode offsets of compiled post-slow-exit continuation entries.
    #[must_use]
    pub fn slow_resume_offsets(&self) -> Vec<usize> {
        self.slow_resume_entries.keys().copied().collect()
    }

    /// Target bytecode continuation offset after a linear slow-exit at `slow_pc`, if eligible.
    #[must_use]
    pub fn slow_resume_offset(&self, slow_pc: usize) -> Option<usize> {
        self.slow_resume_targets.get(&slow_pc).copied()
    }

    /// Whether `resume_pc` is a compiled post-slow-exit continuation entry in this block.
    #[must_use]
    pub fn has_slow_resume_offset(&self, resume_pc: usize) -> bool {
        self.slow_resume_entries.contains_key(&resume_pc)
    }

    /// Inspect the checked Baseline transition eligibility recorded at bytecode offset `pc`.
    #[must_use]
    pub fn site_kind(&self, pc: usize) -> Option<BaselineSiteKind> {
        if let Some(site) = self.property_sites.get(&pc) {
            return Some(BaselineSiteKind::PropertyHandoff(site.kind));
        }
        if let Some(site) = self.scope_sites.get(&pc) {
            return Some(BaselineSiteKind::ScopeHandoff(site.kind));
        }
        if self.call_sites.contains_key(&pc) {
            return Some(BaselineSiteKind::CallHandoff);
        }
        if self.osr_entries.contains_key(&pc) {
            return Some(BaselineSiteKind::OsrLoop);
        }
        if self.slow_resume_entries.contains_key(&pc) {
            return Some(BaselineSiteKind::SlowResume);
        }
        (pc == 0).then_some(BaselineSiteKind::FunctionEntry)
    }

    /// Verify that a caller-supplied frame layout matches this compiled block's
    /// local slot count and minimum JSVALUE64 argument register window.
    pub fn verify_frame_layout(&self, locals_len: usize, args_len: usize) -> Result<(), ExecError> {
        if locals_len != self.locals {
            return Err(ExecError::FrameSizeMismatch {
                expected_locals: self.locals,
                actual_locals: locals_len,
            });
        }
        let required_args = (FIRST_ARGUMENT_REGISTER as usize) + self.parameters;
        if args_len < required_args {
            return Err(ExecError::ArgumentsTooShort {
                required: required_args,
                actual: args_len,
            });
        }
        Ok(())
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

    /// Re-enter a compiled post-`op_call` continuation at `resume_pc` with the materialized
    /// local frame (including the call's return value in its destination local).
    pub fn execute_call_resume_with_locals(
        &self,
        resume_pc: usize,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(EntryKind::CallResume(resume_pc), locals, &arg_slots, budget)
    }

    /// Re-enter a compiled post-property continuation at `resume_pc` with the materialized
    /// local frame (including any loaded property value in its destination local).
    pub fn execute_property_resume_with_locals(
        &self,
        resume_pc: usize,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(
            EntryKind::PropertyResume(resume_pc),
            locals,
            &arg_slots,
            budget,
        )
    }

    /// Re-enter a compiled post-scope continuation at `resume_pc` with the materialized
    /// local frame (including any loaded captured binding in its destination local).
    pub fn execute_scope_resume_with_locals(
        &self,
        resume_pc: usize,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(
            EntryKind::ScopeResume(resume_pc),
            locals,
            &arg_slots,
            budget,
        )
    }

    /// Re-enter a compiled post-slow-exit continuation at `resume_pc` with the materialized
    /// local frame after the interpreter executed the single slow-exited instruction.
    pub fn execute_slow_resume_with_locals(
        &self,
        resume_pc: usize,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        let arg_slots = build_argument_frame(self.parameters, args);
        self.execute_activation_frame(EntryKind::SlowResume(resume_pc), locals, &arg_slots, budget)
    }

    /// What native array reads did in this block since the last call.
    pub(crate) fn take_array_stats(&self) -> NativeArrayStats {
        self.arrays.take_stats()
    }

    /// What typed array windows did in this block since the last call.
    pub(crate) fn take_typed_stats(&self) -> NativeTypedStats {
        self.typed.take_stats()
    }

    /// Ancestor `(hops, slot_index, provenance)` triples whose `op_get_from_scope`
    /// reads feed `"Math"` lookups or the compiler readiness checks that guard
    /// them, and may be verified at native entry.
    #[must_use]
    pub(crate) fn math_global_scope_slots(&self) -> &[(u32, usize, ScopeProvenance)] {
        &self.math_global_scope_slots
    }

    pub(crate) fn execute_activation_frame(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
    ) -> Result<NativeExecution, ExecError> {
        self.execute_with_scratch(
            entry,
            locals,
            arguments,
            budget,
            &mut FrameScratch::default(),
            None,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_with_scratch(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
        scratch: &mut FrameScratch,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Result<NativeExecution, ExecError> {
        self.execute_incoming(
            entry,
            locals,
            Incoming::Direct(arguments),
            budget,
            scratch,
            realm,
            global_scope_mask,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_incoming(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: Incoming<'_>,
        budget: usize,
        scratch: &mut FrameScratch,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
        window: Option<&mut active::Window<'_>>,
    ) -> Result<NativeExecution, ExecError> {
        self.execute_incoming_with_methods(
            entry,
            locals,
            arguments,
            budget,
            scratch,
            realm,
            global_scope_mask,
            window,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_incoming_with_methods(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: Incoming<'_>,
        budget: usize,
        scratch: &mut FrameScratch,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
        window: Option<&mut active::Window<'_>>,
        pristine_methods: Option<&[Option<RuntimeValue>; PRISTINE_STRING_METHOD_COUNT]>,
    ) -> Result<NativeExecution, ExecError> {
        // A sealed thunk cannot reenter the VM. Release all cell handles
        // before the caller processes any handoff, including a failed one.
        let mut words = std::mem::take(scratch);
        let result = self.run_marshaled(
            entry,
            locals,
            arguments,
            budget,
            &mut words,
            realm,
            global_scope_mask,
            window,
            pristine_methods,
        );
        words.recycle();
        *scratch = words;
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn run_marshaled(
        &self,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        incoming: Incoming<'_>,
        budget: usize,
        scratch: &mut FrameScratch,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
        window: Option<&mut active::Window<'_>>,
        pristine_methods: Option<&[Option<RuntimeValue>; PRISTINE_STRING_METHOD_COUNT]>,
    ) -> Result<NativeExecution, ExecError> {
        let arguments = incoming.values();
        self.verify_frame_layout(locals.len(), arguments.len())?;
        let native_entry =
            match entry {
                EntryKind::FunctionEntry => 0usize,
                EntryKind::OsrLoop(bc_offset) => *self
                    .osr_entries
                    .get(&bc_offset)
                    .ok_or(ExecError::MissingOsrEntry(bc_offset))?,
                EntryKind::CallResume(resume_pc) => *self
                    .call_resume_entries
                    .get(&resume_pc)
                    .ok_or(ExecError::MissingCallResumeEntry(resume_pc))?,
                EntryKind::PropertyResume(resume_pc) => *self
                    .property_resume_entries
                    .get(&resume_pc)
                    .ok_or(ExecError::MissingPropertyResumeEntry(resume_pc))?,
                EntryKind::ScopeResume(resume_pc) => *self
                    .scope_resume_entries
                    .get(&resume_pc)
                    .ok_or(ExecError::MissingScopeResumeEntry(resume_pc))?,
                EntryKind::SlowResume(resume_pc) => *self
                    .slow_resume_entries
                    .get(&resume_pc)
                    .ok_or(ExecError::MissingSlowResumeEntry(resume_pc))?,
            };

        // Finish growing the allocation before deriving any bank pointer.
        scratch.marshal(locals, arguments, &self.constants)?;

        // Snapshot verified entry-time `"Math"` facts for this single non-collecting
        // native run. Because sealed native code cannot invoke JS callbacks, getters,
        // or mutations, plain data properties resolved here stay valid until any VM
        // exit or resume. The words are shared with the marshaled frame so the same
        // object is never described twice.
        let mut global_this_id = None;
        let mut math_obj_id = None;
        let mut global_this_word = 0_u64;
        let mut math_obj_word = 0_u64;
        let mut math_method_words = [0_u64; MathIntrinsic::MAX_TAG];
        if let Some(realm) = realm
            && (self.uses_global_this_fact || self.math_lookup_mask != 0)
            && let Ok(global_val) = realm.global_this()
            && let RuntimeValue::Object(ref global_obj) = global_val
            && !global_obj.is_proxy()
        {
            global_this_id = Some(global_obj.identity());
            global_this_word = scratch.push_synthetic(global_val.clone()).unwrap_or(0);
            if let Ok(Some(math_val)) = realm.try_plain_data_property(&global_val, "Math")
                && let RuntimeValue::Object(ref math_obj) = math_val
                && !math_obj.is_proxy()
            {
                math_obj_id = Some(math_obj.identity());
                math_obj_word = scratch.push_synthetic(math_val.clone()).unwrap_or(0);
                if self.math_lookup_mask != 0 {
                    for intrinsic in MathIntrinsic::ALL {
                        let tag = intrinsic.tag();
                        if (self.math_lookup_mask & (1_u32 << tag)) == 0 {
                            continue;
                        }
                        let name = intrinsic.name();
                        if let Ok(Some(fn_val)) = realm.try_plain_data_property(&math_val, name)
                            && fn_val.math_builtin_name() == Some(name)
                        {
                            math_method_words[usize::from(tag)] =
                                scratch.push_synthetic(fn_val).unwrap_or(0);
                        }
                    }
                }
            }
        }
        let fact_word = |value: &RuntimeValue| -> Option<u64> {
            if let RuntimeValue::Object(obj) = value {
                let id = obj.identity();
                if global_this_id == Some(id) {
                    return Some(global_this_word);
                }
                if math_obj_id == Some(id) {
                    return Some(math_obj_word);
                }
            }
            None
        };
        let local_count = locals.len();
        let arg_count = arguments.len();
        for (i, value) in locals.iter().enumerate() {
            if let Some(word) = fact_word(value) {
                scratch.words[i] = word;
            }
        }
        for (i, value) in arguments.iter().enumerate() {
            if let Some(word) = fact_word(value) {
                scratch.words[local_count + i] = word;
            }
        }
        for (i, value) in self.constants.iter().enumerate() {
            if let Some(word) = fact_word(value) {
                scratch.words[local_count + arg_count + i] = word;
            }
        }

        let arguments = incoming.recover(locals, scratch);
        let publications = std::mem::take(&mut scratch.publications);
        let locals_len = locals.len();
        let args_len = arguments.len();
        let slots = self.fast_property_slot_count;
        scratch.property_bases.clear();
        scratch.property_bases.resize(slots, 0);
        // A bytecode move can reload a local from a different register
        // holding the same receiver. Canonicalize live aliases when a
        // receiver is published. Preserve the original slot map for
        // writeback, and leave per-position array handles untouched.
        if publications.iter().any(Option::is_some) {
            let mut seen = Vec::new();
            for (i, value) in locals.iter().chain(arguments).take(128).enumerate() {
                let RuntimeValue::Object(obj) = value else {
                    continue;
                };
                if obj.has_array_storage() {
                    continue;
                }
                if let Some((_, word)) = seen.iter().find(|(prior, _)| *prior == obj) {
                    scratch.words[i] = *word;
                } else {
                    seen.push((obj, scratch.words[i]));
                }
            }
        }
        scratch.property_values.clear();
        scratch.property_values.resize(slots, 0);
        scratch.property_store_plans.clear();
        scratch.property_store_plans.resize(slots, None);
        for publication in publications.iter().flatten() {
            let word = match publication.base {
                VirtualRegister::Local(index) => scratch.words.get(index as usize).copied(),
                VirtualRegister::Argument(offset) => {
                    scratch.words.get(locals_len + offset as usize).copied()
                }
                VirtualRegister::Constant(index) => scratch
                    .words
                    .get(locals_len + args_len + index as usize)
                    .copied(),
            };
            let Some(word) = word else {
                continue;
            };
            scratch.property_bases[publication.index] = word;
            if let Some(store) = &publication.store {
                scratch.property_store_plans[publication.index] = Some(store.clone());
            } else {
                scratch.property_values[publication.index] =
                    scratch.publish(publication.value.clone())?;
            }
        }
        scratch.property_log.clear();
        let has_stores = publications
            .iter()
            .flatten()
            .any(|publication| publication.store.is_some());
        if has_stores {
            // The native log writes into these initialized slots; the length
            // stays bounded and no raw-pointer slice is constructed in Rust.
            scratch.property_log.resize(MAX_FAST_STORE_LOG * 2, 0);
        }
        let log_start = scratch.property_log.as_mut_ptr();
        let log_end = if has_stores {
            log_start.wrapping_add(MAX_FAST_STORE_LOG * 2)
        } else {
            log_start
        };
        let mut window = window;
        if let Some(active) = window.as_mut() {
            active.bind(locals, arguments, &scratch.words);
        }
        let string_tables = if self.needs_string_tables
            || (!self.string_sites.is_empty() && !scratch.non_scalars.is_empty())
        {
            Some(
                ActivationStringTables::build_from_scratch(
                    scratch,
                    locals,
                    arguments,
                    &self.constants,
                    self.needs_ascii_cells,
                    pristine_methods,
                )
                .ok_or(ExecError::NonScalarTableOverflow)?,
            )
        } else {
            None
        };
        // The copies of the arrays native reads take follow the constants, so the words native
        // code finds there are at a distance it knows from the constants base.
        let admission = if self.arrays.reads() {
            Some(self.arrays.enter(scratch, locals, arguments))
        } else {
            None
        };
        let (local_words, rest) = scratch.words.split_at_mut(locals.len());
        let (arg_words, rest) = rest.split_at(arguments.len());
        let const_words = &rest[..self.constants.len()];

        let mut ctx = NativeFrameContext {
            locals_ptr: local_words.as_mut_ptr(),
            locals_len: local_words.len(),
            args_ptr: arg_words.as_ptr(),
            args_len: arg_words.len(),
            constants_ptr: const_words.as_ptr(),
            constants_len: const_words.len(),
            property_bases_ptr: scratch.property_bases.as_ptr(),
            property_values_ptr: scratch.property_values.as_ptr(),
            property_hits: 0,
            property_log_cursor: log_start,
            property_log_end: log_end,
            remaining_budget: budget as u64,
            exit_kind: u64::MAX,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
            inlined_calls: 0,
            cells_ptr: string_tables
                .as_ref()
                .map_or(std::ptr::null(), |t| t.cell_descriptors.as_ptr()),
            cells_len: string_tables
                .as_ref()
                .map_or(0, |t| t.cell_descriptors.len()),
            cell_data_ptr: string_tables
                .as_ref()
                .map_or(std::ptr::null(), |t| t.cell_data.as_ptr()),
            rope_nodes_ptr: string_tables
                .as_ref()
                .map_or(std::ptr::null(), ActivationStringTables::rope_nodes_ptr),
            utf16_cache_ptr: string_tables
                .as_ref()
                .map_or(std::ptr::null(), ActivationStringTables::utf16_cache_ptr),
            ascii_base: string_tables.as_ref().map_or(0, |t| t.ascii_base),
            empty_string_word: string_tables.as_ref().map_or(0, |t| t.empty_string_word),
            string_methods_ptr: string_tables
                .as_ref()
                .map_or(std::ptr::null(), ActivationStringTables::string_methods_ptr),
            global_this_word,
            math_obj_word,
            math_methods_ptr: math_method_words.as_ptr(),
            global_scope_mask,
            math_intrinsic_hits: 0,
            math_lookup_hits: 0,
            math_scope_hits: 0,
            math_scope_fallbacks: 0,
        };
        // Typed array windows live exactly as long as the native run and are given back to
        // their buffers before anything else can look at them, on every exit.
        let mut windows = self.typed.enter(locals, local_words, arguments, arg_words);
        if let Some(windows) = windows.as_mut() {
            ctx.typed_ptr = windows.table();
        }

        // A resumed caller can still use its array descriptors and typed
        // windows. Keep both alive until the final return from the chain.
        let called = self
            .buffer
            .call(native_entry, &mut ctx)
            .map_err(ExecError::Platform)
            .and_then(|raw| match window {
                Some(active) => active.run(self, &mut ctx, local_words, arg_words, raw),
                None => Ok(raw),
            });
        if let Some(windows) = windows {
            windows.leave(&self.typed)?;
        }
        // Whatever native code stored in a copy goes back to its array before anything else
        // can look at the array, on every exit.
        if let Some(admission) = &admission {
            self.arrays.leave(scratch, admission)?;
        }
        scratch.inlined = ctx.inlined_calls as usize;
        scratch.math_intrinsic_hits = ctx.math_intrinsic_hits;
        scratch.math_lookup_hits = ctx.math_lookup_hits;
        scratch.math_scope_hits = ctx.math_scope_hits;
        scratch.math_scope_fallbacks = ctx.math_scope_fallbacks;
        let raw_return = called?;
        scratch.native_hits = ctx.property_hits;
        let log_len = (ctx.property_log_cursor as usize).saturating_sub(log_start as usize)
            / (2 * std::mem::size_of::<u64>());
        if log_len > 0 {
            let Some(realm) = realm else {
                return Err(ExecError::StorePlanStale);
            };
            let mut replayed = 0u64;
            for entry in scratch.property_log.as_chunks::<2>().0.iter().take(log_len) {
                let site_index = entry[0] as usize;
                let value_word = entry[1];
                let Some(Some(plan)) = scratch.property_store_plans.get(site_index) else {
                    return Err(ExecError::StorePlanStale);
                };
                let bits = ValueBits::from_raw(value_word);
                if !is_valid_js_scalar(bits) {
                    return Err(ExecError::InvalidScalarBits(value_word));
                }
                let value = RuntimeValue::Scalar(bits);
                let wrote = realm
                    .own_receiver_put(&plan.base, plan.hit, value)
                    .map_err(|_| ExecError::StorePlanStale)?;
                if !wrote {
                    return Err(ExecError::StorePlanStale);
                }
                replayed += 1;
            }
            scratch.store_replays = replayed;
        }

        let returned = scratch.materialize(
            locals,
            arguments,
            &self.constants,
            (ctx.exit_kind == EXIT_KIND_RETURN).then_some(raw_return),
        )?;

        let remaining_budget = usize::try_from(ctx.remaining_budget).unwrap_or(0);
        let exit_pc = usize::try_from(ctx.exit_pc).unwrap_or(usize::MAX);
        match ctx.exit_kind {
            EXIT_KIND_RETURN => {
                let value = returned.expect("materialized return");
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
            EXIT_KIND_CALL_HANDOFF => {
                let resume_pc = usize::try_from(ctx.exit_reason).unwrap_or(usize::MAX);
                if !self.call_resume_entries.contains_key(&resume_pc) {
                    return Err(ExecError::CorruptNativeExit {
                        exit_kind: ctx.exit_kind,
                        exit_reason: ctx.exit_reason,
                    });
                }
                Ok(NativeExecution::CallHandoff {
                    pc: exit_pc,
                    resume_pc,
                    remaining_budget,
                })
            }
            EXIT_KIND_PROPERTY_HANDOFF => {
                let resume_pc = usize::try_from(ctx.exit_reason).unwrap_or(usize::MAX);
                let (expected, kind) = match (
                    self.property_sites.get(&exit_pc),
                    self.string_sites.get(&exit_pc),
                ) {
                    (Some(site), _) => (site.resume_pc, site.kind),
                    (
                        _,
                        Some(
                            StringHandoffSite::Call { resume_pc, .. }
                            | StringHandoffSite::ConcatAdd { resume_pc, .. },
                        ),
                    ) => (*resume_pc, PropertyAccessKind::StringMaterialization),
                    _ => {
                        return Err(ExecError::CorruptNativeExit {
                            exit_kind: ctx.exit_kind,
                            exit_reason: ctx.exit_reason,
                        });
                    }
                };
                if expected != resume_pc || !self.property_resume_entries.contains_key(&resume_pc) {
                    return Err(ExecError::CorruptNativeExit {
                        exit_kind: ctx.exit_kind,
                        exit_reason: ctx.exit_reason,
                    });
                }
                Ok(NativeExecution::PropertyHandoff {
                    pc: exit_pc,
                    resume_pc,
                    kind,
                    remaining_budget,
                })
            }
            EXIT_KIND_SCOPE_HANDOFF => {
                let resume_pc = usize::try_from(ctx.exit_reason).unwrap_or(usize::MAX);
                let Some(site) = self.scope_sites.get(&exit_pc) else {
                    return Err(ExecError::CorruptNativeExit {
                        exit_kind: ctx.exit_kind,
                        exit_reason: ctx.exit_reason,
                    });
                };
                if site.resume_pc != resume_pc
                    || !self.scope_resume_entries.contains_key(&resume_pc)
                {
                    return Err(ExecError::CorruptNativeExit {
                        exit_kind: ctx.exit_kind,
                        exit_reason: ctx.exit_reason,
                    });
                }
                Ok(NativeExecution::ScopeHandoff {
                    pc: exit_pc,
                    resume_pc,
                    kind: site.kind,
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

/// Compile a validated [`Script`]'s top-level entry block to strict-W^X x86-64 machine code.
pub fn compile_script_entry(script: &Script) -> Result<CompiledBaselineBlock, CompileError> {
    compile_script_entry_with_features(script, CpuFeatures::detect())
}

/// Compile a validated [`Script`]'s top-level entry block with explicit [`CpuFeatures`].
pub fn compile_script_entry_with_features(
    script: &Script,
    features: CpuFeatures,
) -> Result<CompiledBaselineBlock, CompileError> {
    if script.block_has_eval_sites(None) {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = script.block_unsupported_kind(None) {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    compile_validated_block(
        Some(script),
        false,
        None,
        script.entry_block(),
        None,
        script.block_has_handlers(None),
        features,
    )
}

/// Compile one nested function block of a validated [`Script`] to strict-W^X x86-64 machine code.
pub fn compile_script_function(
    script: &Script,
    function_index: usize,
) -> Result<CompiledBaselineBlock, CompileError> {
    compile_script_function_with_features(script, function_index, CpuFeatures::detect())
}

/// Compile one nested function block of a validated [`Script`] with explicit [`CpuFeatures`].
pub fn compile_script_function_with_features(
    script: &Script,
    function_index: usize,
    features: CpuFeatures,
) -> Result<CompiledBaselineBlock, CompileError> {
    let Some(block) = script.function_block(function_index) else {
        return Err(CompileError::Refused(RefusalReason::FunctionOutOfRange {
            index: function_index,
            len: script.function_count(),
        }));
    };
    if script.block_has_eval_sites(Some(function_index)) {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = script.block_unsupported_kind(Some(function_index)) {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    compile_validated_block(
        Some(script),
        false,
        Some(function_index),
        block,
        None,
        script.block_has_handlers(Some(function_index)),
        features,
    )
}

/// Compile a hot block discovered by [`Script::baseline_candidates`].
///
/// When the candidate's opportunity is [`Event::Loop`], this validates
/// [`BaselineCandidate::loop_live_in`] and emits OSR loop entry stubs targeting
/// every `op_loop_hint` in addition to the standard function entry point at offset `0`.
pub fn compile_baseline_candidate(
    candidate: BaselineCandidate<'_>,
) -> Result<CompiledBaselineBlock, CompileError> {
    compile_baseline_candidate_in(None, candidate, CpuFeatures::detect())
}

pub(super) fn compile_baseline_candidate_in(
    script: Option<&Script>,
    candidate: BaselineCandidate<'_>,
    features: CpuFeatures,
) -> Result<CompiledBaselineBlock, CompileError> {
    if candidate.has_eval_sites() {
        return Err(CompileError::Refused(RefusalReason::HasEvalSites));
    }
    if let Some(kind) = candidate.unsupported_kind() {
        return Err(CompileError::Refused(
            RefusalReason::UnsupportedFunctionKind(kind),
        ));
    }
    let has_handlers = candidate.has_handlers();
    let osr_target = match candidate.opportunity().event {
        Event::Loop => {
            match candidate.loop_live_in() {
                Ok(_) => {}
                // Baseline preserves the entire local frame across OSR without dead-local
                // pruning, and every throwing instruction exits to the VM at exact pre-op PC
                // where `unwind` handles `block.handlers`. Blocks whose loop liveness only
                // declines exception handlers or Baseline-handoff opcodes remain valid OSR
                // candidates once `compile_validated_block` verifies every opcode and confirms
                // `opportunity.offset` is a real `op_loop_hint`.
                Err(LoopLivenessError::ExceptionHandlers) => {}
                Err(LoopLivenessError::Analysis(crate::liveness::Error::Unsupported {
                    opcode,
                    ..
                })) if matches!(
                    opcode.name,
                    "op_call"
                        | "op_construct"
                        | "op_call_varargs"
                        | "op_construct_varargs"
                        | "op_new_object"
                        | "op_to_string"
                        | "op_new_array_with_size"
                        | "op_new_func"
                        | "op_new_func_exp"
                        | "op_iterator_open"
                        | "op_iterator_next"
                        | "op_create_rest"
                        | "op_create_lexical_environment"
                        | "op_get_by_val"
                        | "op_put_by_val"
                        | "op_put_by_val_direct"
                        | "op_in_by_val"
                        | "op_to_property_key"
                        | "op_is_object"
                        | "op_is_callable"
                        | "op_is_number"
                        | "op_is_boolean"
                        | "op_to_this"
                        | "op_get_from_scope"
                        | "op_put_to_scope"
                        | "op_get_from_arguments"
                        | "op_put_to_arguments"
                        | "op_throw_static_error"
                        | "op_throw"
                ) => {}
                Err(err) => return Err(CompileError::Refused(RefusalReason::LoopLiveness(err))),
            }
            Some(candidate.opportunity().offset)
        }
        Event::Entry | Event::Return => None,
    };
    compile_validated_block(
        script,
        true,
        candidate.function_index(),
        candidate.block(),
        osr_target,
        has_handlers,
        features,
    )
}

pub(super) struct PendingJump {
    pub site: BranchSite,
    pub target_bc: usize,
}

pub(super) struct PendingSlow {
    pub site: BranchSite,
    pub pc: usize,
    pub reason: SlowExitReason,
}

pub(super) struct PendingCall {
    pub site: BranchSite,
    pub pc: usize,
    pub resume_pc: usize,
}

pub(super) struct PendingProperty {
    pub site: BranchSite,
    pub pc: usize,
    pub resume_pc: usize,
}

struct PendingScope {
    site: BranchSite,
    pc: usize,
    resume_pc: usize,
}

pub(super) struct PendingBudget {
    pub site: BranchSite,
    pub pc: usize,
}

/// A computed member copies the converted key into the temporary for
/// the nullish-base join. Keep integer keys unboxed only when every read
/// of that temporary is an indexed access. Object rest, for example,
/// compares excluded keys to actual strings.
fn index_key_copies(bytes: &[u8]) -> Result<BTreeSet<usize>, CompileError> {
    let mut other_reads = BTreeSet::new();
    let mut index_reads = BTreeSet::new();
    let mut copies = Vec::new();
    let mut conversion = None;
    for item in instructions(bytes) {
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        let name = inst.opcode().name;
        if let Some((pc, key)) = conversion.take()
            && name == "op_mov"
            && inst.register(1) == Some(key)
            && let Some(dst) = inst.register(0)
            && dst < 0
        {
            copies.push((pc, key, dst));
            continue;
        }
        if name == "op_to_property_key" {
            conversion = inst.register(0).map(|dst| (inst.offset(), dst));
        }
        for (i, operand) in inst.operands().enumerate() {
            let Value::Register(raw) = operand.value else {
                continue;
            };
            match (name, i) {
                ("op_to_property_key" | "op_mov", 0) => {}
                ("op_get_by_val", 2) | ("op_put_by_val", 1) => {
                    index_reads.insert(raw);
                }
                _ => {
                    other_reads.insert(raw);
                }
            }
        }
    }
    Ok(copies
        .into_iter()
        .filter_map(|(pc, key, dst)| {
            (index_reads.contains(&dst)
                && !other_reads.contains(&key)
                && !other_reads.contains(&dst))
            .then_some(pc)
        })
        .collect())
}

fn compile_validated_block(
    script: Option<&Script>,
    allow_inlining: bool,
    function_index: Option<usize>,
    block: BlockView<'_>,
    osr_bc_target: Option<usize>,
    has_exception_handlers: bool,
    features: CpuFeatures,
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

    // A native scalar store must not race a fast read of the same key in the
    // same non-reentrant block. Collect every constant read key first.
    let mut fast_read_keys: Vec<PropertyKey> = Vec::new();
    for item in instructions(bytes) {
        let Ok(inst) = item else { break };
        let key_index = match inst.opcode().name {
            "op_get_by_id" => match inst.operands().nth(2).map(|op| op.value) {
                Some(Value::Unsigned(index)) => Some(index),
                _ => None,
            },
            "op_get_by_val" => expect_source(inst, 2, locals, arg_limit, block.constants().len())
                .ok()
                .and_then(VirtualRegister::constant_index),
            _ => None,
        };
        if let Some(index) = key_index
            && let Some(key) = block
                .constants()
                .get(index as usize)
                .and_then(RuntimeValue::as_utf16)
        {
            let key = PropertyKey::string(key.to_vec());
            if !fast_read_keys.contains(&key) {
                fast_read_keys.push(key);
            }
        }
    }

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
    let mut loop_hint_pcs: BTreeSet<usize> = BTreeSet::new();
    let mut pending_jumps: Vec<PendingJump> = Vec::new();
    let mut pending_slows: Vec<PendingSlow> = Vec::new();
    let mut linear_slow_candidates: BTreeMap<usize, usize> = BTreeMap::new();
    let mut pending_calls: Vec<PendingCall> = Vec::new();
    let mut call_sites: BTreeMap<usize, CallSite> = BTreeMap::new();
    let mut pending_properties: Vec<PendingProperty> = Vec::new();
    let mut string_sites = BTreeMap::new();
    let mut property_sites: BTreeMap<usize, PropertySite> = BTreeMap::new();
    let mut fast_property_sites: Vec<FastPropertySite> = Vec::new();
    let mut pending_scopes: Vec<PendingScope> = Vec::new();
    let mut scope_sites: BTreeMap<usize, ScopeSite> = BTreeMap::new();
    let mut needs_string_tables = false;
    let mut needs_ascii_cells = false;
    let mut needs_string_methods = false;
    let mut pending_budgets: Vec<PendingBudget> = Vec::new();
    let mut pending_returns: Vec<BranchSite> = Vec::new();
    let mut uses_global_this_fact = false;
    let mut math_lookup_mask: u32 = 0;
    let mut known_math_local: HashMap<u32, MathIntrinsic> = HashMap::new();
    let mut known_const_local: HashMap<u32, ValueBits> = HashMap::new();
    let (math_global_scope_slots, math_scope_get_pcs) =
        collect_math_global_scope_sites(bytes, block.constants(), locals, arg_limit)?;
    let branch_targets =
        collect_branch_targets(bytes, |at| bytecode.out_of_line.get(&at).copied())?;
    let mut typed_plan = TypedPlan::default();
    let mut array_plan = ArrayPlan::default();
    let mut register_moves: Vec<(VirtualRegister, VirtualRegister)> = Vec::new();
    // The register moves just before the instruction, which a call's argument window is made of.
    let mut move_run: Vec<(VirtualRegister, VirtualRegister)> = Vec::new();

    // Pre-plan eligible pure scalar leaf inline sites so every entry/exit stub uses one
    // consistent 16-byte-aligned scratch frame for inlined callee locals.
    let mut inline_plans: HashMap<usize, InlineCalleePlan> = HashMap::new();
    let mut inlined_callees_set: BTreeSet<usize> = BTreeSet::new();
    let mut max_inlined_frame_words = 0usize;
    let mut max_inline_slots = 0usize;
    // Direct compiler clients do not own the tier's callee leases or its
    // frame limits. Keep their call handoffs even with Math metadata.
    if allow_inlining && let Some(script) = script {
        for item in instructions(bytes) {
            let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
            if inst.opcode().name != "op_call" {
                continue;
            }
            let pc = inst.offset();
            let Some(Value::Register(callee_raw_reg)) = inst.operands().nth(1).map(|op| op.value)
            else {
                continue;
            };
            let Some(Value::Unsigned(count)) = inst.operands().nth(2).map(|op| op.value) else {
                continue;
            };
            let Some(Value::Unsigned(argv_offset)) = inst.operands().nth(3).map(|op| op.value)
            else {
                continue;
            };
            let count_usize = count as usize;
            let Some(end) = (argv_offset as usize).checked_sub(FIRST_ARGUMENT_REGISTER as usize)
            else {
                continue;
            };
            if count_usize == 0 || end >= locals || count_usize - 1 > end {
                continue;
            }
            if let Some(plan) = plan_inline_callee(
                script,
                function_index,
                pc,
                callee_raw_reg,
                count_usize - 1,
                end,
            ) {
                let slots_needed = plan.locals + usize::from(plan.has_branches);
                max_inline_slots = max_inline_slots.max(slots_needed);
                max_inlined_frame_words = max_inlined_frame_words.max(plan.required_frame_words);
                inlined_callees_set.insert(plan.callee_index);
                inline_plans.insert(pc, plan);
            }
        }
    }
    let inlined_callees: Vec<usize> = inlined_callees_set.into_iter().collect();
    // Six callee-saved pushes + return address leave `rsp` 8 mod 16; reserve a byte count
    // congruent to 8 mod 16 covering all `max_inline_slots` qwords so `rsp` stays 16-byte aligned.
    let raw_inline_bytes = max_inline_slots * 8;
    let stack_frame_bytes = i32::try_from(if raw_inline_bytes.is_multiple_of(16) {
        raw_inline_bytes + 8
    } else {
        raw_inline_bytes
    })
    .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;

    // Entry 0: standard System V AMD64 prologue.
    emit_prologue(&mut enc, stack_frame_bytes);

    let mut index_keys = None;
    let mut typeof_constants = None;
    for item in instructions(bytes) {
        if enc.len() > MAX_CODE_BYTES {
            return Err(CompileError::Platform(PlatformError::CodeTooLarge {
                size: enc.len(),
                limit: MAX_CODE_BYTES,
            }));
        }
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        let pc = inst.offset();

        // Constant and Math-alias facts only hold on straight-line paths. A branch
        // target is a merge point between this stream and another predecessor, so
        // drop both maps before compiling it. Operand 0 is the destination for every
        // supported writer, so conservatively invalidate that local before each
        // instruction and let the arms below re-record a folded result.
        if branch_targets.contains(&pc) {
            known_const_local.clear();
            known_math_local.clear();
        }
        if let Some(raw) = inst.register(0)
            && let Some(VirtualRegister::Local(index)) = VirtualRegister::from_offset(raw)
        {
            known_const_local.remove(&index);
            known_math_local.remove(&index);
        }
        u32::try_from(pc).map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
        bc_to_native.insert(pc, enc.len());

        let slow_before = pending_slows.len();
        let opcode = inst.opcode();
        let preceding_moves = if opcode.name == "op_mov" {
            Vec::new()
        } else {
            std::mem::take(&mut move_run)
        };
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
                // Baseline eligibility enforces `last_capture.is_none()` on entry, OSR, and
                // every call continuation (`stack.rs`), making environment re-entry a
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
                known_const_local.clear();
                known_math_local.clear();
                loop_hint_pcs.insert(pc);
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
            }
            "op_mov" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                known_math_local.remove(&dst);
                match known_number(src, block.constants(), &known_const_local) {
                    Some(bits) => {
                        known_const_local.insert(dst, bits);
                    }
                    None => {
                        known_const_local.remove(&dst);
                    }
                }
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                enc.decq_r(Gpr::R13);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
                register_moves.push((VirtualRegister::Local(dst), src));
                move_run.push((VirtualRegister::Local(dst), src));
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

                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                match plan.slow_path.entry {
                    SlowPathEntry::DirectSlowCall(
                        DirectSlowReason::StaticNonNumberOperand
                        | DirectSlowReason::ObservedNonNumberProfile,
                    ) => {
                        if opcode.name == "op_add" {
                            string_sites.insert(
                                pc,
                                StringHandoffSite::ConcatAdd {
                                    dst_local,
                                    lhs: plan.lhs,
                                    rhs: plan.rhs,
                                    resume_pc,
                                },
                            );
                            emit_string_add_fast_path(
                                &mut enc,
                                plan.lhs,
                                plan.rhs,
                                dst_local,
                                pc,
                                resume_pc,
                                SlowExitReason::DirectSlowCall,
                                &mut pending_slows,
                                &mut pending_properties,
                            )?;
                        } else {
                            let jmp = enc.jmp_rel32();
                            pending_slows.push(PendingSlow {
                                site: jmp,
                                pc,
                                reason: SlowExitReason::DirectSlowCall,
                            });
                        }
                    }
                    SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile) => {
                        if opcode.name == "op_add" {
                            string_sites.insert(
                                pc,
                                StringHandoffSite::ConcatAdd {
                                    dst_local,
                                    lhs: plan.lhs,
                                    rhs: plan.rhs,
                                    resume_pc,
                                },
                            );
                            emit_double_add_with_string_fallback(
                                &mut enc,
                                plan.lhs,
                                plan.rhs,
                                dst_local,
                                pc,
                                resume_pc,
                                block.constants(),
                                &mut pending_slows,
                                &mut pending_properties,
                            )?;
                        } else {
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
                    }
                    SlowPathEntry::FromSlowCases => {
                        if const_double_only(plan.lhs, block.constants())
                            || const_double_only(plan.rhs, block.constants())
                        {
                            if opcode.name == "op_add" {
                                string_sites.insert(
                                    pc,
                                    StringHandoffSite::ConcatAdd {
                                        dst_local,
                                        lhs: plan.lhs,
                                        rhs: plan.rhs,
                                        resume_pc,
                                    },
                                );
                                emit_double_add_with_string_fallback(
                                    &mut enc,
                                    plan.lhs,
                                    plan.rhs,
                                    dst_local,
                                    pc,
                                    resume_pc,
                                    block.constants(),
                                    &mut pending_slows,
                                    &mut pending_properties,
                                )?;
                            } else {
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
                            if opcode.name == "op_add" {
                                string_sites.insert(
                                    pc,
                                    StringHandoffSite::ConcatAdd {
                                        dst_local,
                                        lhs: plan.lhs,
                                        rhs: plan.rhs,
                                        resume_pc,
                                    },
                                );
                                emit_double_add_with_string_fallback(
                                    &mut enc,
                                    plan.lhs,
                                    plan.rhs,
                                    dst_local,
                                    pc,
                                    resume_pc,
                                    block.constants(),
                                    &mut pending_slows,
                                    &mut pending_properties,
                                )?;
                            } else {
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

                            let after = enc.len();
                            enc.patch_rel32(done, after)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                    }
                }
                record_binary_constant(
                    opcode.name,
                    dst_local,
                    plan.lhs,
                    plan.rhs,
                    block.constants(),
                    &mut known_const_local,
                );
            }
            "op_mul" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                validate_binary_profile(inst, pc, sites)?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                // Weight the primary path by interpreter feedback when neither
                // operand is a compile-time number. A double-only profile skips
                // the Int32 tag checks; a non-number profile exits immediately.
                if lhs_const.is_none()
                    && rhs_const.is_none()
                    && !const_double_only(lhs, block.constants())
                    && !const_double_only(rhs, block.constants())
                    && let Some(hint) = arithmetic_profile_hint(inst, sites)
                {
                    match hint {
                        ProfileHint::Double => {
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
                        }
                        ProfileHint::NonNumber => {
                            let site = enc.jmp_rel32();
                            pending_slows.push(PendingSlow {
                                site,
                                pc,
                                reason: SlowExitReason::DirectSlowCall,
                            });
                        }
                    }
                    continue;
                }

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
                record_binary_constant(
                    opcode.name,
                    dst,
                    lhs,
                    rhs,
                    block.constants(),
                    &mut known_const_local,
                );
            }
            "op_div" => {
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                validate_binary_profile(inst, pc, sites)?;

                let lhs_const = const_int32(lhs, block.constants());
                let rhs_const = const_int32(rhs, block.constants());
                emit_budget_check(&mut enc, pc, &mut pending_budgets);

                // Profile-weighted primary path, skipped whenever a compile-time
                // number already selects a stronger specialization.
                if lhs_const.is_none()
                    && rhs_const.is_none()
                    && !const_double_only(lhs, block.constants())
                    && !const_double_only(rhs, block.constants())
                    && let Some(hint) = arithmetic_profile_hint(inst, sites)
                {
                    match hint {
                        ProfileHint::Double => {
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
                        }
                        ProfileHint::NonNumber => {
                            let site = enc.jmp_rel32();
                            pending_slows.push(PendingSlow {
                                site,
                                pc,
                                reason: SlowExitReason::DirectSlowCall,
                            });
                        }
                    }
                    continue;
                }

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
                record_binary_constant(
                    opcode.name,
                    dst,
                    lhs,
                    rhs,
                    block.constants(),
                    &mut known_const_local,
                );
            }
            "op_pow" => {
                // `**` lowers to `op_pow` (`BinaryOp::Pow`). The interpreter converts both
                // operands with `ToNumeric` and then calls `numeric::pow`
                // (`runtime/MathCommon.cpp:operationMathPow`), which uses repeated squaring
                // for non-negative integer exponents up to 1000 and a square-root special
                // case for exponents of magnitude 0.5. Reproduce those exact orders here
                // and hand every other shape back to the interpreter at this pc.
                let dst = expect_local(inst, 0, locals)?;
                let lhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_pow_op(
                    &mut enc,
                    lhs,
                    rhs,
                    dst,
                    pc,
                    block.constants(),
                    &mut pending_slows,
                )?;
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
                        let mut fallbacks = Vec::new();
                        math::emit_to_int32_fast(
                            &mut enc,
                            Gpr::Rsi,
                            Gpr::Rax,
                            Gpr::Rcx,
                            Xmm::Xmm0,
                            Gpr::R14,
                            &mut fallbacks,
                        )
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        for site in fallbacks {
                            pending_slows.push(PendingSlow { site, pc, reason });
                        }
                        enc.decq_r(Gpr::R13);
                        match (opcode.name, c) {
                            ("op_bitand", -1) | ("op_bitor" | "op_bitxor", 0) => {
                                enc.movl_rr(Gpr::Rax, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            ("op_bitand", imm) => {
                                enc.andl_ir(imm, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            ("op_bitor", imm) => {
                                enc.orl_ir(imm, Gpr::Rax);
                                enc.orq_rr(Gpr::R14, Gpr::Rax);
                            }
                            ("op_bitxor", imm) => {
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
                record_unary_constant(
                    opcode.name,
                    dst,
                    src,
                    block.constants(),
                    &mut known_const_local,
                );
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
                        let mut fallbacks = Vec::new();
                        math::emit_to_int32_fast(
                            &mut enc,
                            Gpr::Rsi,
                            Gpr::Rax,
                            Gpr::Rcx,
                            Xmm::Xmm0,
                            Gpr::R14,
                            &mut fallbacks,
                        )
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        for site in fallbacks {
                            pending_slows.push(PendingSlow {
                                site,
                                pc,
                                reason: SlowExitReason::LhsNotInt32,
                            });
                        }
                        enc.decq_r(Gpr::R13);
                        let shift = ((rc as u32) & 0x1f) as u8;
                        if shift == 0 {
                            enc.movl_rr(Gpr::Rax, Gpr::Rax);
                            enc.orq_rr(Gpr::R14, Gpr::Rax);
                        } else {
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
                record_unary_constant(
                    opcode.name,
                    dst,
                    src,
                    block.constants(),
                    &mut known_const_local,
                );
            }
            "op_inc" | "op_dec" => {
                let slot = expect_local(inst, 0, locals)?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, VirtualRegister::Local(slot), Gpr::Rsi)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if opcode.name == "op_inc" {
                    enc.addl_ir(1, Gpr::Rax);
                } else {
                    enc.subl_ir(1, Gpr::Rax);
                }
                let overflow = enc.jo_rel32();
                enc.box_int32(Gpr::Rax, Gpr::Rax, Gpr::R14);
                let done_int = enc.jmp_rel32();

                // Inline SSE2 promotion for Int32 overflow (`i32::MAX++`, `i32::MIN--`) and
                // boxed IEEE-754 double operands; non-numbers slow-exit before budget/store.
                let double_path = enc.len();
                enc.patch_rel32(not_int, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(overflow, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                let not_num = enc
                    .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                pending_slows.push(PendingSlow {
                    site: not_num,
                    pc,
                    reason: SlowExitReason::LhsNotInt32,
                });
                enc.movq_i64r(1.0f64.to_bits(), Gpr::Rcx);
                enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
                if opcode.name == "op_inc" {
                    enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0);
                } else {
                    enc.subsd_rr(Xmm::Xmm1, Xmm::Xmm0);
                }
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

                let store_label = enc.len();
                enc.patch_rel32(done_int, store_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, slot)?;
            }
            "op_not" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;

                // Fast paths for booleans, null/undefined (falsy -> true), Int32, and boxed Double.
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                let not_num = enc.branch_if_not_number(Gpr::Rsi, Gpr::R14);
                pending_slows.push(PendingSlow {
                    site: not_num,
                    pc,
                    reason: SlowExitReason::NonInt32OrBooleanCondition,
                });
                let is_double = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();
                let is_false_2 = enc.jmp_rel32();

                // Boxed IEEE-754 double truthiness: +0.0, -0.0, and NaN are falsy; all other
                // finite and infinite doubles are truthy.
                let double_path = enc.len();
                enc.patch_rel32(is_double, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.unbox_double(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14);
                enc.xorpd_rr(Xmm::Xmm1, Xmm::Xmm1);
                enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
                let is_nan = enc.jp_rel32();
                let is_true_3 = enc.jne_rel32();

                // Falsy operand -> result is VALUE_TRUE (fallthrough from double == ±0.0).
                let falsy_label = enc.len();
                enc.patch_rel32(is_false_1, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_false_2, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nullish, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nan, falsy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_i32r(VALUE_TRUE as i32, Gpr::Rax);
                let done = enc.jmp_rel32();

                // Truthy operand -> result is VALUE_FALSE.
                let truthy_label = enc.len();
                enc.patch_rel32(is_true_1, truthy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_2, truthy_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_3, truthy_label)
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
            "op_is_object" | "op_is_callable" => {
                // Every marshaled JS scalar (`Number`, `Boolean`, `null`, `undefined`) has
                // `(word & NOT_CELL_MASK) != 0` and is never an object or callable.
                // Synthetic non-scalar cells slow-exit before budget/store so the VM inspects
                // the actual heap value (`Object`, `RegExp`, `String`, `Symbol`, `BigInt`).
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;
                enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
                enc.testq_rr(Gpr::Rcx, Gpr::Rsi);
                let is_cell = enc.je_rel32();
                pending_slows.push(PendingSlow {
                    site: is_cell,
                    pc,
                    reason: SlowExitReason::NonScalarPredicate,
                });
                enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_is_number" => {
                // `Word::is_number` holds iff `(word & NUMBER_TAG) != 0`; synthetic non-scalar
                // cells keep their top 16 bits clear so this check is exact for all values.
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rsi)?;
                enc.testq_rr(Gpr::R14, Gpr::Rsi);
                enc.setcc_r(Condition::NotEqual, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_is_boolean" => {
                // `VALUE_FALSE = 6` and `VALUE_TRUE = 7` are the only words with
                // `(word & !1) == VALUE_FALSE`.
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                enc.andq_ir(!1i32, Gpr::Rax);
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.setcc_r(Condition::Equal, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_typeof" => {
                // `RuntimeValue::type_name` maps every scalar tag to a fixed string:
                // undefined, boolean, null (as "object") and every other scalar (Int32 and
                // Double) to "number". Each result string is a block constant whenever the
                // block compares `typeof` against that literal, so load that exact constant
                // instead of allocating. Non-scalar cells and tags without a matching pool
                // constant keep the VM result through a single-instruction handoff.
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                // Keep compile work linear in the block size even with many typeof sites.
                let [undefined_const, boolean_const, object_const, number_const] =
                    *typeof_constants.get_or_insert_with(|| {
                        ["undefined", "boolean", "object", "number"]
                            .map(|name| typeof_constant_index(block.constants(), name))
                    });

                enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rax);
                let undefined_branch = enc.je_rel32();
                enc.movq_rr(Gpr::Rax, Gpr::Rcx);
                enc.andq_ir(!1i32, Gpr::Rcx);
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rcx);
                let boolean_branch = enc.je_rel32();
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let object_branch = enc.je_rel32();
                enc.testq_rr(Gpr::R14, Gpr::Rax);
                let number_branch = enc.jne_rel32();

                // String, object, BigInt, symbol and function cells stay with the VM.
                let cell_site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site: cell_site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });

                let mut store_sites = Vec::new();
                for (branch, index) in [
                    (undefined_branch, undefined_const),
                    (boolean_branch, boolean_const),
                    (object_branch, object_const),
                    (number_branch, number_const),
                ] {
                    let handler = enc.len();
                    enc.patch_rel32(branch, handler)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    if let Some(index) = index {
                        emit_load_vreg(&mut enc, VirtualRegister::Constant(index), Gpr::Rax)?;
                        store_sites.push(enc.jmp_rel32());
                    } else {
                        let site = enc.jmp_rel32();
                        pending_slows.push(PendingSlow {
                            site,
                            pc,
                            reason: SlowExitReason::VmHelper,
                        });
                    }
                }

                let store_label = enc.len();
                for site in store_sites {
                    enc.patch_rel32(site, store_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                enc.decq_r(Gpr::R13);
                emit_store_local(&mut enc, Gpr::Rax, dst)?;
            }
            "op_to_this" => {
                let _receiver = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let Some(mode) = inst.operands().nth(1).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                if mode == 0 {
                    // Strict mode `op_to_this` leaves `this` untouched and only accounts budget.
                    enc.decq_r(Gpr::R13);
                } else {
                    // Sloppy mode boxes primitive/nullish receivers in the interpreter.
                    let site = enc.jmp_rel32();
                    pending_slows.push(PendingSlow {
                        site,
                        pc,
                        reason: SlowExitReason::DirectSlowCall,
                    });
                }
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
                let lhs_u32 = const_int32(lhs, block.constants()).filter(|&v| v >= 0);
                let rhs_u32 = const_int32(rhs, block.constants()).filter(|&v| v >= 0);
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                match (lhs_u32, rhs_u32) {
                    (Some(lc), Some(rc)) => {
                        let res = if opcode.name == "op_below" {
                            (lc as u32) < (rc as u32)
                        } else {
                            (lc as u32) <= (rc as u32)
                        };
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
                        enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                        let neg = enc.js_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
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
                        enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                        let neg = enc.js_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        enc.cmpl_ir(lc, Gpr::Rdx);
                        enc.setcc_r(swap_condition(cond), Gpr::Rax);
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
                    }
                }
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
                let double_cond = comparison_double_condition(opcode.name);
                let is_strict = matches!(opcode.name, "op_stricteq" | "op_nstricteq");
                let is_loose_eq = matches!(opcode.name, "op_eq" | "op_neq");
                let lhs_misc = const_misc_immediate(lhs, block.constants());
                let rhs_misc = const_misc_immediate(rhs, block.constants());
                let lhs_num = const_number(lhs, block.constants());
                let rhs_num = const_number(rhs, block.constants());
                let lhs_int = const_int32(lhs, block.constants());
                let rhs_int = const_int32(rhs, block.constants());
                let has_const_double = const_double_only(lhs, block.constants())
                    || const_double_only(rhs, block.constants());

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
                } else if let (Some(lc), Some(rc)) = (lhs_num, rhs_num) {
                    let res = eval_double_cond(double_cond, lc, rc);
                    enc.movl_i32r(if res { 1 } else { 0 }, Gpr::Rax);
                } else if is_strict {
                    // Variable strict equality: fast path for either operand a misc immediate
                    // (`null`, `undefined`, `true`, `false` -> `word <= VALUE_UNDEFINED`), both
                    // Int32, or mixed Int32/Double via SSE2 `ucomisd`. Non-number cells slow-exit.
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    // Identical marshalled cell handles are the same JavaScript value, so
                    // strict equality holds without inspecting the cell (strings, symbols,
                    // BigInts and objects all keep identity here). Non-cell words fall
                    // through: equal doubles still need the NaN and -0 rules.
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                    let distinct_words = enc.jne_rel32();
                    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
                    enc.testq_rr(Gpr::Rcx, Gpr::Rsi);
                    let distinct_not_cell = enc.jne_rel32();
                    enc.cmpq_ir(16, Gpr::Rsi);
                    let distinct_small = enc.jb_rel32();
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(cond, Gpr::Rax);
                    let same_cell_word_done = enc.jmp_rel32();
                    let distinct = enc.len();
                    for site in [distinct_words, distinct_not_cell, distinct_small] {
                        enc.patch_rel32(site, distinct)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                    let lhs_is_misc = enc.jbe_rel32();
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                    let rhs_is_misc = enc.jbe_rel32();

                    let done_fast = if has_const_double {
                        emit_double_compare_value(
                            &mut enc,
                            double_cond,
                            lhs,
                            rhs,
                            pc,
                            block.constants(),
                            &mut pending_slows,
                        )?;
                        vec![enc.jmp_rel32()]
                    } else {
                        let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                        enc.setcc_r(cond, Gpr::Rax);
                        let done_int = enc.jmp_rel32();

                        let double_path = enc.len();
                        enc.patch_rel32(lhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.patch_rel32(rhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        needs_string_tables = true;
                        let mut not_strings = Vec::new();
                        emit_string_compare_value(
                            &mut enc,
                            StringCompareKind::from_opcode_name(opcode.name),
                            lhs,
                            rhs,
                            &mut not_strings,
                        )?;
                        let done_str = enc.jmp_rel32();
                        let double_fallback = enc.len();
                        for site in not_strings {
                            enc.patch_rel32(site, double_fallback)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        emit_double_compare_value(
                            &mut enc,
                            double_cond,
                            lhs,
                            rhs,
                            pc,
                            block.constants(),
                            &mut pending_slows,
                        )?;
                        let done_double = enc.jmp_rel32();
                        vec![done_int, done_str, done_double]
                    };

                    let misc_cmp = enc.len();
                    enc.patch_rel32(lhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_is_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(cond, Gpr::Rax);

                    let done_cmp = enc.len();
                    enc.patch_rel32(same_cell_word_done, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    for site in done_fast {
                        enc.patch_rel32(site, done_cmp)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                } else if has_const_double {
                    emit_double_compare_value(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                    )?;
                } else if lhs_int.is_some() || rhs_int.is_some() {
                    let not_int = match (lhs_int, rhs_int) {
                        (None, Some(rc)) => {
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            let site = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                            enc.cmpl_ir(rc, Gpr::Rsi);
                            enc.setcc_r(cond, Gpr::Rax);
                            site
                        }
                        (Some(lc), None) => {
                            emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                            let site = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                            enc.cmpl_ir(lc, Gpr::Rdx);
                            enc.setcc_r(swap_condition(cond), Gpr::Rax);
                            site
                        }
                        (Some(_), Some(_)) | (None, None) => unreachable!(),
                    };
                    let done_int = enc.jmp_rel32();

                    let double_path = enc.len();
                    enc.patch_rel32(not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_double_compare_value(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                    )?;

                    let done_cmp = enc.len();
                    enc.patch_rel32(done_int, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                } else {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(cond, Gpr::Rax);
                    let done_int = enc.jmp_rel32();

                    let double_path = enc.len();
                    enc.patch_rel32(lhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    needs_string_tables = true;
                    let mut not_strings = Vec::new();
                    emit_string_compare_value(
                        &mut enc,
                        StringCompareKind::from_opcode_name(opcode.name),
                        lhs,
                        rhs,
                        &mut not_strings,
                    )?;
                    let done_str = enc.jmp_rel32();
                    let double_fallback = enc.len();
                    for site in not_strings {
                        enc.patch_rel32(site, double_fallback)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_double_compare_value(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                    )?;

                    let done_cmp = enc.len();
                    enc.patch_rel32(done_int, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(done_str, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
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
                // boxed Int32, and boxed IEEE-754 Double.
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                let not_num = enc.branch_if_not_number(Gpr::Rsi, Gpr::R14);
                let is_double = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();
                let is_false_2 = enc.jmp_rel32();

                // Non-number cell path: `RuntimeValue::Object` cells are always truthy
                // (e.g. `globalThis` / `Math` checks in shell mode), while strings,
                // BigInts, and symbols keep the existing slow exit.
                let not_num_label = enc.len();
                enc.patch_rel32(not_num, not_num_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
                enc.testq_rr(Gpr::Rcx, Gpr::Rsi);
                pending_slows.push(PendingSlow {
                    site: enc.jne_rel32(),
                    pc,
                    reason: SlowExitReason::NonInt32OrBooleanCondition,
                });
                enc.movq_i64r(CELL_OBJECT_BIT, Gpr::Rcx);
                enc.testq_rr(Gpr::Rcx, Gpr::Rsi);
                let is_true_obj = enc.jne_rel32();
                pending_slows.push(PendingSlow {
                    site: enc.jmp_rel32(),
                    pc,
                    reason: SlowExitReason::NonInt32OrBooleanCondition,
                });

                let double_path = enc.len();
                enc.patch_rel32(is_double, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.unbox_double(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14);
                enc.xorpd_rr(Xmm::Xmm1, Xmm::Xmm1);
                enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
                let is_nan = enc.jp_rel32();
                let is_true_3 = enc.jne_rel32();

                let false_label = enc.len();
                enc.patch_rel32(is_false_1, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_false_2, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nullish, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_nan, false_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                let skip_true = if jump_on_true {
                    Some(enc.jmp_rel32())
                } else {
                    let taken = enc.jmp_rel32();
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                    None
                };

                let true_label = enc.len();
                enc.patch_rel32(is_true_1, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_2, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_obj, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.patch_rel32(is_true_3, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.decq_r(Gpr::R13);
                if jump_on_true {
                    let taken = enc.jmp_rel32();
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                    if let Some(skip) = skip_true {
                        let after = enc.len();
                        enc.patch_rel32(skip, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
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
                let lhs_u32 = const_int32(lhs, block.constants()).filter(|&v| v >= 0);
                let rhs_u32 = const_int32(rhs, block.constants()).filter(|&v| v >= 0);

                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                match (lhs_u32, rhs_u32) {
                    (Some(lc), Some(rc)) => {
                        let taken = if opcode.name == "op_jbelow" {
                            (lc as u32) < (rc as u32)
                        } else {
                            (lc as u32) <= (rc as u32)
                        };
                        enc.decq_r(Gpr::R13);
                        if taken {
                            let site = enc.jmp_rel32();
                            pending_jumps.push(PendingJump { site, target_bc });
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
                        enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                        let neg = enc.js_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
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
                        enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                        let neg = enc.js_rel32();
                        pending_slows.push(PendingSlow {
                            site: neg,
                            pc,
                            reason: SlowExitReason::Int32Overflow,
                        });
                        enc.decq_r(Gpr::R13);
                        enc.cmpl_ir(lc, Gpr::Rdx);
                        let taken = enc.jcc_rel32_cond(swap_condition(cond));
                        pending_jumps.push(PendingJump {
                            site: taken,
                            target_bc,
                        });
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
                }
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                let lhs = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let rhs = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let target_bc = resolve_target(inst, lookup)?;
                let cond = fused_jump_condition(opcode.name);
                let double_cond = fused_jump_double_condition(opcode.name);
                let is_strict = matches!(opcode.name, "op_jstricteq" | "op_jnstricteq");
                let is_loose_eq = matches!(opcode.name, "op_jeq" | "op_jneq");
                let lhs_misc = const_misc_immediate(lhs, block.constants());
                let rhs_misc = const_misc_immediate(rhs, block.constants());
                let lhs_num = const_number(lhs, block.constants());
                let rhs_num = const_number(rhs, block.constants());
                let lhs_int = const_int32(lhs, block.constants());
                let rhs_int = const_int32(rhs, block.constants());
                let has_const_double = const_double_only(lhs, block.constants())
                    || const_double_only(rhs, block.constants());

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
                } else if let (Some(lc), Some(rc)) = (lhs_num, rhs_num) {
                    enc.decq_r(Gpr::R13);
                    if eval_double_cond(double_cond, lc, rc) {
                        let taken = enc.jmp_rel32();
                        pending_jumps.push(PendingJump {
                            site: taken,
                            target_bc,
                        });
                    }
                } else if is_strict {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                    let lhs_is_misc = enc.jbe_rel32();
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                    let rhs_is_misc = enc.jbe_rel32();

                    let fallthroughs = if has_const_double {
                        emit_double_compare_branch(
                            &mut enc,
                            double_cond,
                            lhs,
                            rhs,
                            target_bc,
                            pc,
                            block.constants(),
                            &mut pending_slows,
                            &mut pending_jumps,
                        )?;
                        vec![enc.jmp_rel32()]
                    } else {
                        let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        enc.decq_r(Gpr::R13);
                        enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                        let taken_int = enc.jcc_rel32_cond(cond);
                        pending_jumps.push(PendingJump {
                            site: taken_int,
                            target_bc,
                        });
                        let fallthrough_int = enc.jmp_rel32();

                        let double_path = enc.len();
                        enc.patch_rel32(lhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.patch_rel32(rhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        needs_string_tables = true;
                        let mut not_strings = Vec::new();
                        emit_string_compare_branch(
                            &mut enc,
                            StringCompareKind::from_opcode_name(opcode.name),
                            lhs,
                            rhs,
                            target_bc,
                            &mut pending_jumps,
                            &mut not_strings,
                        )?;
                        let fallthrough_str = enc.jmp_rel32();
                        let double_fallback = enc.len();
                        for site in not_strings {
                            enc.patch_rel32(site, double_fallback)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }
                        emit_double_compare_branch(
                            &mut enc,
                            double_cond,
                            lhs,
                            rhs,
                            target_bc,
                            pc,
                            block.constants(),
                            &mut pending_slows,
                            &mut pending_jumps,
                        )?;
                        let fallthrough_double = enc.jmp_rel32();
                        vec![fallthrough_int, fallthrough_str, fallthrough_double]
                    };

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
                    for site in fallthroughs {
                        enc.patch_rel32(site, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                } else if has_const_double {
                    emit_double_compare_branch(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        target_bc,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                        &mut pending_jumps,
                    )?;
                } else if lhs_int.is_some() || rhs_int.is_some() {
                    let not_int = match (lhs_int, rhs_int) {
                        (None, Some(rc)) => {
                            emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                            let site = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                            enc.decq_r(Gpr::R13);
                            enc.cmpl_ir(rc, Gpr::Rsi);
                            let taken = enc.jcc_rel32_cond(cond);
                            pending_jumps.push(PendingJump {
                                site: taken,
                                target_bc,
                            });
                            site
                        }
                        (Some(lc), None) => {
                            emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                            let site = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                            enc.decq_r(Gpr::R13);
                            enc.cmpl_ir(lc, Gpr::Rdx);
                            let taken = enc.jcc_rel32_cond(swap_condition(cond));
                            pending_jumps.push(PendingJump {
                                site: taken,
                                target_bc,
                            });
                            site
                        }
                        (Some(_), Some(_)) | (None, None) => unreachable!(),
                    };
                    let fallthrough = enc.jmp_rel32();

                    let double_path = enc.len();
                    enc.patch_rel32(not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_double_compare_branch(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        target_bc,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                        &mut pending_jumps,
                    )?;

                    let after = enc.len();
                    enc.patch_rel32(fallthrough, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                } else {
                    emit_load_vreg(&mut enc, lhs, Gpr::Rsi)?;
                    emit_load_vreg(&mut enc, rhs, Gpr::Rdx)?;
                    let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    enc.decq_r(Gpr::R13);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    let taken = enc.jcc_rel32_cond(cond);
                    pending_jumps.push(PendingJump {
                        site: taken,
                        target_bc,
                    });
                    let fallthrough = enc.jmp_rel32();

                    let double_path = enc.len();
                    enc.patch_rel32(lhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    needs_string_tables = true;
                    let mut not_strings = Vec::new();
                    emit_string_compare_branch(
                        &mut enc,
                        StringCompareKind::from_opcode_name(opcode.name),
                        lhs,
                        rhs,
                        target_bc,
                        &mut pending_jumps,
                        &mut not_strings,
                    )?;
                    let fallthrough_str = enc.jmp_rel32();
                    let double_fallback = enc.len();
                    for site in not_strings {
                        enc.patch_rel32(site, double_fallback)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_double_compare_branch(
                        &mut enc,
                        double_cond,
                        lhs,
                        rhs,
                        target_bc,
                        pc,
                        block.constants(),
                        &mut pending_slows,
                        &mut pending_jumps,
                    )?;

                    let after = enc.len();
                    enc.patch_rel32(fallthrough, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(fallthrough_str, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_to_property_key" => {
                let dst = expect_local(inst, 0, locals)?;
                let src = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let keys = match &index_keys {
                    Some(keys) => keys,
                    None => index_keys.insert(index_key_copies(bytes)?),
                };
                let site = if !keys.contains(&pc) {
                    enc.jmp_rel32()
                } else {
                    emit_load_vreg(&mut enc, src, Gpr::Rax)?;
                    let site = enc.branch_if_not_int32(Gpr::Rax, Gpr::R14);
                    enc.decq_r(Gpr::R13);
                    emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    site
                };
                property_sites.insert(
                    pc,
                    PropertySite {
                        kind: PropertyAccessKind::ToPropertyKey,
                        dst_local: Some(dst),
                        base: src,
                        key_const_index: None,
                        key_vreg: None,
                        value_vreg: None,
                        direct: false,
                        strict: false,
                        resume_pc,
                        fast_index: None,
                    },
                );
                pending_properties.push(PendingProperty {
                    site,
                    pc,
                    resume_pc,
                });
            }
            "op_get_by_id" => {
                let dst = expect_local(inst, 0, locals)?;
                let base = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let Some(Value::Unsigned(prop_idx)) = inst.operands().nth(2).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                if (prop_idx as usize) >= block.constants().len() {
                    return Err(CompileError::Refused(RefusalReason::RegisterOutOfRange {
                        offset: pc,
                        register: VirtualRegister::Constant(prop_idx),
                    }));
                }
                let resume_pc = pc + inst.size();
                let fast_index = fast_get_site(
                    &mut fast_property_sites,
                    block.constants(),
                    pc,
                    base,
                    dst,
                    prop_idx,
                );
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                known_math_local.remove(&dst);
                let hoisted = emit_hoisted_math_property_get(
                    &mut enc,
                    block.constants(),
                    Some(prop_idx),
                    base,
                    dst,
                    &mut uses_global_this_fact,
                    &mut math_lookup_mask,
                    &mut known_math_local,
                )?;
                let site = if let Some(index) = fast_index {
                    emit_fast_property_get(&mut enc, &fast_property_sites[index as usize])?
                } else {
                    enc.jmp_rel32()
                };
                property_sites.insert(
                    pc,
                    PropertySite {
                        kind: PropertyAccessKind::GetById,
                        dst_local: Some(dst),
                        base,
                        key_const_index: Some(prop_idx),
                        key_vreg: None,
                        value_vreg: None,
                        direct: false,
                        strict: false,
                        resume_pc,
                        fast_index,
                    },
                );
                pending_properties.push(PendingProperty {
                    site,
                    pc,
                    resume_pc,
                });
                if let Some(done) = hoisted {
                    let after = enc.len();
                    enc.patch_rel32(done, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_put_by_id" => {
                let base = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let Some(Value::Unsigned(prop_idx)) = inst.operands().nth(1).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                if (prop_idx as usize) >= block.constants().len() {
                    return Err(CompileError::Refused(RefusalReason::RegisterOutOfRange {
                        offset: pc,
                        register: VirtualRegister::Constant(prop_idx),
                    }));
                }
                let value = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let Some(Value::PutByIdFlags { direct, strict }) =
                    inst.operands().nth(3).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let resume_pc = pc + inst.size();
                let fast_index = if direct {
                    None
                } else {
                    fast_store_site(
                        &mut fast_property_sites,
                        &fast_read_keys,
                        block.constants(),
                        pc,
                        base,
                        value,
                        prop_idx,
                    )
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                // `array.length = n` that shortens an array copied into the frame is done in
                // the copy. Every other store, and the direct form, is the host's.
                let array = if !direct
                    && !matches!(base, VirtualRegister::Constant(_))
                    && block
                        .constants()
                        .get(prop_idx as usize)
                        .and_then(RuntimeValue::as_utf16)
                        .is_some_and(|units| units.iter().copied().eq("length".encode_utf16()))
                {
                    Some(super::array_native::emit_length_store(
                        &mut enc,
                        block.constants().len(),
                        base,
                        value,
                    )?)
                } else {
                    None
                };
                let handoff_at = enc.len();
                let sites = if let Some(index) = fast_index {
                    emit_fast_property_store(&mut enc, &fast_property_sites[index as usize])?
                } else {
                    vec![enc.jmp_rel32()]
                };
                if let Some(array) = array {
                    let after = enc.len();
                    super::array_native::link_branches(&mut enc, array, handoff_at, after)?;
                    array_plan.use_base(base);
                }
                property_sites.insert(
                    pc,
                    PropertySite {
                        kind: PropertyAccessKind::PutById,
                        dst_local: None,
                        base,
                        key_const_index: Some(prop_idx),
                        key_vreg: None,
                        value_vreg: Some(value),
                        direct,
                        strict,
                        resume_pc,
                        fast_index,
                    },
                );
                for site in sites {
                    pending_properties.push(PendingProperty {
                        site,
                        pc,
                        resume_pc,
                    });
                }
            }
            "op_get_by_val" | "op_in_by_val" => {
                let dst = expect_local(inst, 0, locals)?;
                let base = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let key = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let resume_pc = pc + inst.size();
                let fast_index = if opcode.name == "op_get_by_val" {
                    key.constant_index().and_then(|key_index| {
                        fast_get_site(
                            &mut fast_property_sites,
                            block.constants(),
                            pc,
                            base,
                            dst,
                            key_index,
                        )
                    })
                } else {
                    None
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                known_math_local.remove(&dst);
                let hoisted = if opcode.name == "op_get_by_val" {
                    emit_hoisted_math_property_get(
                        &mut enc,
                        block.constants(),
                        key.constant_index(),
                        base,
                        dst,
                        &mut uses_global_this_fact,
                        &mut math_lookup_mask,
                        &mut known_math_local,
                    )?
                } else {
                    emit_hoisted_math_in_global(
                        &mut enc,
                        block.constants(),
                        key.constant_index(),
                        base,
                        dst,
                        &mut uses_global_this_fact,
                    )?
                };
                // The typed array fast path, if the instruction has one: each of its guards
                // leaves for the host at this instruction, and passing them all falls through
                // to the next instruction having charged this one.
                // An element or the `length` of an array copied into the frame is answered
                // before the typed array path is tried. The membership operation shares this
                // handler but must return a Boolean, so it is never answered here.
                let array = if opcode.name == "op_get_by_val"
                    && !matches!(base, VirtualRegister::Constant(_))
                {
                    let named = match key {
                        VirtualRegister::Constant(index) => block
                            .constants()
                            .get(index as usize)
                            .and_then(RuntimeValue::as_utf16)
                            .map(|units| units.iter().copied().eq("length".encode_utf16())),
                        _ => None,
                    };
                    let constants = block.constants().len();
                    match named {
                        Some(true) => Some(super::array_native::emit_length_read(
                            &mut enc, constants, dst, base,
                        )?),
                        Some(false) => None,
                        None => Some(super::array_native::emit_element_read(
                            &mut enc, constants, dst, base, key,
                        )?),
                    }
                } else {
                    None
                };
                let typed_at = enc.len();
                let mut sites = if opcode.name == "op_in_by_val" {
                    Vec::new()
                } else {
                    super::typed_code::emit_get_site(
                        &mut enc,
                        &mut typed_plan,
                        block.constants(),
                        base,
                        key,
                        dst,
                    )?
                };
                let is_get = opcode.name == "op_get_by_val";
                let string_handled = if is_get && const_string_length_key(key, block.constants()) {
                    needs_string_tables = true;
                    let typed_done = (!sites.is_empty()).then(|| enc.jmp_rel32());
                    let string_entry = enc.len();
                    for site in sites.drain(..) {
                        enc.patch_rel32(site, string_entry)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_string_length_fast_path(
                        &mut enc,
                        base,
                        dst,
                        pc,
                        resume_pc,
                        &mut pending_properties,
                    )?;
                    if let Some(done) = typed_done {
                        let after = enc.len();
                        enc.patch_rel32(done, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    true
                } else if is_get
                    && let Some(slot) = const_string_method_slot(key, block.constants())
                {
                    needs_string_tables = true;
                    needs_string_methods = true;
                    if matches!(
                        slot,
                        StringMethodSlot::CharAt
                            | StringMethodSlot::Substring
                            | StringMethodSlot::Substr
                    ) {
                        needs_ascii_cells = true;
                    }
                    let typed_done = (!sites.is_empty()).then(|| enc.jmp_rel32());
                    let string_entry = enc.len();
                    for site in sites.drain(..) {
                        enc.patch_rel32(site, string_entry)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_string_method_load_fast_path(
                        &mut enc,
                        base,
                        dst,
                        slot,
                        pc,
                        resume_pc,
                        &mut pending_properties,
                    )?;
                    if let Some(done) = typed_done {
                        let after = enc.len();
                        enc.patch_rel32(done, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    true
                } else if is_get && let Some(index_key) = native_index_key(key, block.constants()) {
                    needs_string_tables = true;
                    needs_ascii_cells = true;
                    let typed_done = (!sites.is_empty()).then(|| enc.jmp_rel32());
                    let string_entry = enc.len();
                    for site in sites.drain(..) {
                        enc.patch_rel32(site, string_entry)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_string_index_fast_path(
                        &mut enc,
                        base,
                        dst,
                        index_key,
                        pc,
                        resume_pc,
                        &mut pending_properties,
                    )?;
                    if let Some(done) = typed_done {
                        let after = enc.len();
                        enc.patch_rel32(done, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    true
                } else {
                    false
                };
                if !string_handled && sites.is_empty() {
                    sites.push(if let Some(index) = fast_index {
                        emit_fast_property_get(&mut enc, &fast_property_sites[index as usize])?
                    } else {
                        enc.jmp_rel32()
                    });
                }
                if let Some(array) = array {
                    let after = enc.len();
                    super::array_native::link_branches(&mut enc, array, typed_at, after)?;
                    array_plan.use_base(base);
                }
                property_sites.insert(
                    pc,
                    PropertySite {
                        kind: if opcode.name == "op_in_by_val" {
                            PropertyAccessKind::InByVal
                        } else {
                            PropertyAccessKind::GetByVal
                        },
                        dst_local: Some(dst),
                        base,
                        key_const_index: key.constant_index(),
                        key_vreg: Some(key),
                        value_vreg: None,
                        direct: false,
                        strict: false,
                        resume_pc,
                        fast_index,
                    },
                );
                for site in sites {
                    pending_properties.push(PendingProperty {
                        site,
                        pc,
                        resume_pc,
                    });
                }
                if let Some(done) = hoisted {
                    let after = enc.len();
                    enc.patch_rel32(done, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_put_by_val" | "op_put_by_val_direct" => {
                let base = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let key = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let value = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let Some(ecma_raw) = inst.operands().nth(3).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let direct = opcode.name == "op_put_by_val_direct";
                let strict = ecma_raw == 0;
                let resume_pc = pc + inst.size();
                let fast_index = if direct {
                    None
                } else {
                    key.constant_index().and_then(|key_index| {
                        fast_store_site(
                            &mut fast_property_sites,
                            &fast_read_keys,
                            block.constants(),
                            pc,
                            base,
                            value,
                            key_index,
                        )
                    })
                };
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                // An element store into an array copied into the frame is done in the copy
                // before the typed array path is tried. A direct store defines, and is the host's.
                let named = match key {
                    VirtualRegister::Constant(index) => block
                        .constants()
                        .get(index as usize)
                        .and_then(RuntimeValue::as_utf16)
                        .map(|units| units.iter().copied().eq("length".encode_utf16())),
                    _ => None,
                };
                let array = if direct || matches!(base, VirtualRegister::Constant(_)) {
                    None
                } else {
                    let constants = block.constants().len();
                    match named {
                        Some(true) => Some(super::array_native::emit_length_store(
                            &mut enc, constants, base, value,
                        )?),
                        Some(false) => None,
                        None => Some(super::array_native::emit_element_store(
                            &mut enc, constants, base, key, value,
                        )?),
                    }
                };
                let typed_at = enc.len();
                // Only the ordinary store has a typed fast path; a direct store defines.
                let mut sites = if direct {
                    Vec::new()
                } else {
                    super::typed_code::emit_put_site(
                        &mut enc,
                        &mut typed_plan,
                        block.constants(),
                        base,
                        key,
                        value,
                    )?
                };
                if sites.is_empty() {
                    if let Some(index) = fast_index {
                        sites.extend(emit_fast_property_store(
                            &mut enc,
                            &fast_property_sites[index as usize],
                        )?);
                    } else {
                        sites.push(enc.jmp_rel32());
                    }
                }
                if let Some(array) = array {
                    let after = enc.len();
                    super::array_native::link_branches(&mut enc, array, typed_at, after)?;
                    array_plan.use_base(base);
                }
                property_sites.insert(
                    pc,
                    PropertySite {
                        kind: if direct {
                            PropertyAccessKind::PutByValDirect
                        } else {
                            PropertyAccessKind::PutByVal
                        },
                        dst_local: None,
                        base,
                        key_const_index: key.constant_index(),
                        key_vreg: Some(key),
                        value_vreg: Some(value),
                        direct,
                        strict,
                        resume_pc,
                        fast_index,
                    },
                );
                for site in sites {
                    pending_properties.push(PendingProperty {
                        site,
                        pc,
                        resume_pc,
                    });
                }
            }
            "op_get_from_scope" => {
                let dst = expect_local(inst, 0, locals)?;
                let Some(hops) = inst.operands().nth(4).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let Some(slot_index) = inst.operands().nth(5).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                if hops == 0 || i32::try_from(slot_index).is_err() {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                known_math_local.remove(&dst);
                known_const_local.remove(&dst);
                let hoisted_done = if let Some(&(bit, kind)) = math_scope_get_pcs.get(&pc) {
                    let link = |e| CompileError::Refused(RefusalReason::Link(e));
                    enc.movq_mr(CTX_GLOBAL_SCOPE_MASK_OFFSET, Gpr::R15, Gpr::Rax);
                    enc.movq_i64r(1_u64 << bit, Gpr::Rcx);
                    enc.testq_rr(Gpr::Rcx, Gpr::Rax);
                    let miss1 = enc.je_rel32();
                    let miss2 = match kind {
                        ScopeProvenance::GlobalThis => {
                            uses_global_this_fact = true;
                            enc.movq_mr(CTX_GLOBAL_THIS_OFFSET, Gpr::R15, Gpr::Rax);
                            enc.testq_rr(Gpr::Rax, Gpr::Rax);
                            Some(enc.je_rel32())
                        }
                        ScopeProvenance::ReadyFlag => {
                            enc.movq_i64r(VALUE_TRUE, Gpr::Rax);
                            None
                        }
                    };
                    emit_inc_ctx_counter(&mut enc, CTX_MATH_SCOPE_HITS_OFFSET, Gpr::Rcx);
                    emit_inc_ctx_counter(&mut enc, CTX_MATH_LOOKUP_HITS_OFFSET, Gpr::Rcx);
                    enc.decq_r(Gpr::R13);
                    emit_store_local(&mut enc, Gpr::Rax, dst)?;
                    let done = enc.jmp_rel32();
                    let miss_label = enc.len();
                    enc.patch_rel32(miss1, miss_label).map_err(link)?;
                    if let Some(miss2) = miss2 {
                        enc.patch_rel32(miss2, miss_label).map_err(link)?;
                    }
                    // Count guarded-provenance fallbacks on the cold handoff path so the
                    // hot hit path keeps its single counter pair.
                    emit_inc_ctx_counter(&mut enc, CTX_MATH_SCOPE_FALLBACKS_OFFSET, Gpr::Rcx);
                    Some(done)
                } else {
                    None
                };
                let site = enc.jmp_rel32();
                scope_sites.insert(
                    pc,
                    ScopeSite {
                        kind: ScopeAccessKind::GetFromScope,
                        hops,
                        slot_index,
                        local_vreg: VirtualRegister::Local(dst),
                        resume_pc,
                    },
                );
                pending_scopes.push(PendingScope {
                    site,
                    pc,
                    resume_pc,
                });
                if let Some(done) = hoisted_done {
                    let after = enc.len();
                    enc.patch_rel32(done, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_put_to_scope" => {
                let src = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let Some(hops) = inst.operands().nth(4).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let Some(slot_index) = inst.operands().nth(5).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                if hops == 0 || i32::try_from(slot_index).is_err() {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                scope_sites.insert(
                    pc,
                    ScopeSite {
                        kind: ScopeAccessKind::PutToScope,
                        hops,
                        slot_index,
                        local_vreg: src,
                        resume_pc,
                    },
                );
                pending_scopes.push(PendingScope {
                    site,
                    pc,
                    resume_pc,
                });
            }
            "op_get_from_arguments" => {
                let dst = expect_local(inst, 0, locals)?;
                let _args_obj = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let Some(slot_index) = inst.operands().nth(2).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                scope_sites.insert(
                    pc,
                    ScopeSite {
                        kind: ScopeAccessKind::GetFromArguments,
                        hops: 0,
                        slot_index,
                        local_vreg: VirtualRegister::Local(dst),
                        resume_pc,
                    },
                );
                pending_scopes.push(PendingScope {
                    site,
                    pc,
                    resume_pc,
                });
            }
            "op_put_to_arguments" => {
                let _args_obj = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let Some(slot_index) = inst.operands().nth(1).map(|op| op.raw) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                let src = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                scope_sites.insert(
                    pc,
                    ScopeSite {
                        kind: ScopeAccessKind::PutToArguments,
                        hops: 0,
                        slot_index,
                        local_vreg: src,
                        resume_pc,
                    },
                );
                pending_scopes.push(PendingScope {
                    site,
                    pc,
                    resume_pc,
                });
            }
            "op_throw_static_error" => {
                // Directly related TDZ / const-assignment / uninitialized-this throw site:
                // unconditionally slow-exit at exact `pc` without decrementing budget so the
                // interpreter enforces budget == 0 and raises the exact exception.
                let _msg = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let Some(kind) = inst.operands().nth(1).map(|op| op.raw as usize) else {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                };
                if kind >= crate::interpreter::ERROR_NAMES.len() {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::ThrowStaticError,
                });
            }
            "op_throw" => {
                // Unconditionally exit at exact `pc` without decrementing budget so the
                // interpreter enforces `budget == 0` and unwinds through `block.handlers`.
                let _value = expect_source(inst, 0, locals, arg_limit, block.constants().len())?;
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::Throw,
                });
            }
            "op_new_object" => {
                let _dst = expect_local(inst, 0, locals)?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_to_string" | "op_new_array_with_size" => {
                let _dst = expect_local(inst, 0, locals)?;
                let _len = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_new_func" | "op_new_func_exp" => {
                let _dst = expect_local(inst, 0, locals)?;
                let _scope = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                if inst.operands().nth(2).is_none() {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_iterator_open" => {
                let _iterator = expect_local(inst, 0, locals)?;
                let _next = expect_local(inst, 1, locals)?;
                let _symbol_iter =
                    expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let _iterable = expect_source(inst, 3, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_iterator_next" => {
                let _done = expect_local(inst, 0, locals)?;
                let _value = expect_local(inst, 1, locals)?;
                let _iterable = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let _next = expect_local(inst, 3, locals)?;
                let _iterator = expect_source(inst, 4, locals, arg_limit, block.constants().len())?;
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_create_rest" => {
                let _dst = expect_local(inst, 0, locals)?;
                if inst.operands().nth(1).is_none() {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                pending_slows.push(PendingSlow {
                    site,
                    pc,
                    reason: SlowExitReason::VmHelper,
                });
            }
            "op_call" | "op_construct" => {
                // Validate destination, callee, and reversed argument window bounds matching
                // `interpreter.rs`, then hand off to the VM call/construct dispatcher at exact
                // `pc` with materialized locals and pre-call budget; re-enter at `resume_pc`.
                let kind = if opcode.name == "op_construct" {
                    CallSiteKind::Construct
                } else {
                    CallSiteKind::Call
                };
                let dst = expect_local(inst, 0, locals)?;
                let callee = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let Some(Value::Register(callee_raw_reg)) =
                    inst.operands().nth(1).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let Some(Value::Unsigned(count)) = inst.operands().nth(2).map(|op| op.value) else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let Some(Value::Unsigned(argv_offset)) = inst.operands().nth(3).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let count_usize = count as usize;
                let end = (argv_offset as usize)
                    .checked_sub(FIRST_ARGUMENT_REGISTER as usize)
                    .ok_or(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: argv_offset as i32,
                    }))?;
                if count_usize == 0 || end >= locals || count_usize - 1 > end {
                    return Err(CompileError::Refused(RefusalReason::RegisterOutOfRange {
                        offset: pc,
                        register: VirtualRegister::Local(end as u32),
                    }));
                }
                let resume_pc = pc + inst.size();
                let argc = count_usize - 1;
                let pow_const_exp = (argc == 2)
                    .then(|| {
                        known_const_local
                            .get(&((end - 2) as u32))
                            .copied()
                            .and_then(ConstPowExp::from_bits)
                    })
                    .flatten();
                call_sites.insert(
                    pc,
                    CallSite {
                        kind,
                        dst_local: dst,
                        callee,
                        callee_raw_reg,
                        arg_count_including_this: count,
                        this_local: end as u32,
                        receiver_raw_reg: 0,
                        args_raw_reg: 0,
                        resume_pc,
                    },
                );
                if kind == CallSiteKind::Call
                    && let Some(plan) = inline_plans.get(&pc)
                    && let Some(script) = script
                    && let Some(callee_view) = script.function_block(plan.callee_index)
                {
                    emit_budget_check(&mut enc, pc, &mut pending_budgets);
                    emit_inlined_scalar_leaf(
                        &mut enc,
                        plan,
                        callee_view,
                        dst,
                        pc,
                        resume_pc,
                        &mut pending_calls,
                    )?;
                } else {
                    let call_kind = if kind == CallSiteKind::Call {
                        script
                            .map(|script| script.baseline_call_kind(function_index, pc))
                            .unwrap_or(crate::compiler::BaselineCallKind::Other)
                    } else {
                        crate::compiler::BaselineCallKind::Other
                    };
                    match call_kind {
                        crate::compiler::BaselineCallKind::MathHost(method) => {
                            let intrinsic =
                                MathIntrinsic::from_method(method).filter(|intrinsic| {
                                    intrinsic.is_emittable(features)
                                        && intrinsic.supports_arity(argc)
                                });
                            if let Some(intrinsic) = intrinsic {
                                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                                let mut fallbacks = Vec::new();
                                emit_inline_math_intrinsic(
                                    &mut enc,
                                    intrinsic,
                                    end,
                                    argc,
                                    pow_const_exp,
                                    &mut fallbacks,
                                )?;
                                emit_inc_ctx_counter(&mut enc, CTX_MATH_HITS_OFFSET, Gpr::Rcx);
                                enc.decq_r(Gpr::R13);
                                emit_store_local(&mut enc, Gpr::Rax, dst)?;
                                let done = enc.jmp_rel32();
                                if !fallbacks.is_empty() {
                                    let handoff_label = enc.len();
                                    for site in fallbacks {
                                        enc.patch_rel32(site, handoff_label).map_err(|e| {
                                            CompileError::Refused(RefusalReason::Link(e))
                                        })?;
                                    }
                                    let call_site = enc.jmp_rel32();

                                    pending_calls.push(PendingCall {
                                        site: call_site,
                                        pc,
                                        resume_pc,
                                    });
                                }
                                let after_call = enc.len();
                                enc.patch_rel32(done, after_call)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                                if let Some(bits) = fold_math_call_constant(
                                    intrinsic,
                                    argc,
                                    end,
                                    block.constants(),
                                    &known_const_local,
                                ) {
                                    known_const_local.insert(dst, bits);
                                } else {
                                    known_const_local.remove(&dst);
                                }
                                continue;
                            }
                        }
                        crate::compiler::BaselineCallKind::CheckMethod if argc >= 1 => {
                            let link = |e| CompileError::Refused(RefusalReason::Link(e));
                            emit_budget_check(&mut enc, pc, &mut pending_budgets);
                            let target_vreg = VirtualRegister::Local((end - 1) as u32);
                            emit_load_vreg(&mut enc, target_vreg, Gpr::Rax)?;
                            enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
                            enc.testq_rr(Gpr::Rcx, Gpr::Rax);
                            let not_cell = enc.jne_rel32();
                            enc.movq_i64r(CELL_CALLABLE_BIT, Gpr::Rcx);
                            enc.testq_rr(Gpr::Rcx, Gpr::Rax);
                            let not_callable = enc.je_rel32();
                            enc.movq_i64r(VALUE_UNDEFINED, Gpr::Rax);
                            enc.decq_r(Gpr::R13);
                            emit_store_local(&mut enc, Gpr::Rax, dst)?;
                            let done = enc.jmp_rel32();
                            let handoff_label = enc.len();
                            enc.patch_rel32(not_cell, handoff_label).map_err(link)?;
                            enc.patch_rel32(not_callable, handoff_label).map_err(link)?;
                            let call_site = enc.jmp_rel32();

                            pending_calls.push(PendingCall {
                                site: call_site,
                                pc,
                                resume_pc,
                            });
                            let after_call = enc.len();
                            enc.patch_rel32(done, after_call).map_err(link)?;
                            continue;
                        }
                        crate::compiler::BaselineCallKind::DynamicRegister
                            if argc <= math::MAX_VARIADIC_ARGS =>
                        {
                            let mut candidates: Vec<MathIntrinsic> = MathIntrinsic::ALL
                                .into_iter()
                                .filter(|intrinsic| {
                                    intrinsic.is_emittable(features)
                                        && intrinsic.supports_arity(argc)
                                })
                                .collect();
                            if let VirtualRegister::Local(local_idx) = callee
                                && let Some(&hint) = known_math_local.get(&local_idx)
                                && let Some(pos) = candidates.iter().position(|&c| c == hint)
                            {
                                candidates.swap(0, pos);
                            }
                            if !candidates.is_empty() {
                                let link = |e| CompileError::Refused(RefusalReason::Link(e));
                                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                                let mut fallbacks = Vec::new();
                                let mut done_jumps = Vec::new();
                                // Real builtin identity guard: reject scalars and all non-Math
                                // cells (user functions, replacements, proxies, bound/borrowed
                                // calls) in 4 instructions before touching any arguments.
                                emit_load_vreg(&mut enc, callee, Gpr::Rax)?;
                                enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
                                enc.testq_rr(Gpr::Rcx, Gpr::Rax);
                                fallbacks.push(enc.jne_rel32());
                                enc.shrq_i8r(32, Gpr::Rax);
                                enc.andl_ir(0xff, Gpr::Rax);
                                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                                fallbacks.push(enc.je_rel32());
                                enc.movl_rr(Gpr::Rax, Gpr::R8);

                                for intrinsic in candidates {
                                    enc.cmpl_ir(i32::from(intrinsic.tag()), Gpr::R8);
                                    let next_tag = enc.jne_rel32();
                                    emit_inline_math_intrinsic(
                                        &mut enc,
                                        intrinsic,
                                        end,
                                        argc,
                                        pow_const_exp,
                                        &mut fallbacks,
                                    )?;
                                    done_jumps.push(enc.jmp_rel32());
                                    let next_label = enc.len();
                                    enc.patch_rel32(next_tag, next_label).map_err(link)?;
                                }

                                // Identity miss or argument/CPU guard miss: hand off cleanly at
                                // exact pre-call state and budget; re-enter at `resume_pc`.
                                let handoff_label = enc.len();
                                for site in fallbacks {
                                    enc.patch_rel32(site, handoff_label).map_err(link)?;
                                }
                                // A register site can alternate between Math and String builtins.
                                // Both fast paths check fuel, but only the committed one charges it.
                                let string_done = if block.is_register_call(pc) && count_usize <= 3
                                {
                                    needs_string_tables = true;
                                    let receiver_local = end as u32;
                                    let arg0_local = (count_usize >= 2).then_some((end - 1) as u32);
                                    let arg1_local = (count_usize >= 3).then_some((end - 2) as u32);
                                    string_sites.insert(
                                        pc,
                                        StringHandoffSite::Call {
                                            dst_local: dst,
                                            callee,
                                            receiver_local,
                                            arg0_local,
                                            arg1_local,
                                            resume_pc,
                                        },
                                    );
                                    emit_string_call_fast_path(
                                        &mut enc,
                                        dst,
                                        callee,
                                        receiver_local,
                                        arg0_local,
                                        arg1_local,
                                        pc,
                                        resume_pc,
                                        &mut pending_budgets,
                                        &mut pending_calls,
                                        &mut pending_properties,
                                    )?;
                                    Some(enc.jmp_rel32())
                                } else {
                                    let call_site = enc.jmp_rel32();

                                    pending_calls.push(PendingCall {
                                        site: call_site,
                                        pc,
                                        resume_pc,
                                    });
                                    None
                                };
                                let store_label = enc.len();
                                for site in done_jumps {
                                    enc.patch_rel32(site, store_label).map_err(link)?;
                                }
                                emit_inc_ctx_counter(&mut enc, CTX_MATH_HITS_OFFSET, Gpr::Rcx);
                                enc.decq_r(Gpr::R13);
                                emit_store_local(&mut enc, Gpr::Rax, dst)?;
                                if let Some(site) = string_done {
                                    enc.patch_rel32(site, enc.len()).map_err(link)?;
                                }
                                if let VirtualRegister::Local(local_idx) = callee
                                    && let Some(intrinsic) =
                                        known_math_local.get(&local_idx).copied()
                                    && let Some(bits) = fold_math_call_constant(
                                        intrinsic,
                                        argc,
                                        end,
                                        block.constants(),
                                        &known_const_local,
                                    )
                                {
                                    known_const_local.insert(dst, bits);
                                } else {
                                    known_const_local.remove(&dst);
                                }
                                continue;
                            }
                        }
                        _ => {}
                    }
                    // The string and array paths share the HasMethod host call.
                    // Select the copied array only for a proved push/pop key.
                    let method =
                        if block.array_call(pc) == Some(ArrayCall::HasMethod) && count_usize == 3 {
                            let moved = |to: VirtualRegister| {
                                preceding_moves
                                    .iter()
                                    .rev()
                                    .find(|(dst, _)| *dst == to)
                                    .map(|&(_, src)| src)
                            };
                            let named = end
                                .checked_sub(1)
                                .map(|idx| VirtualRegister::Local(idx as u32))
                                .and_then(moved)
                                .and_then(|src| src.constant_index())
                                .and_then(|index| block.constants().get(index as usize))
                                .and_then(RuntimeValue::as_utf16);
                            named.and_then(|units| {
                                if units.iter().copied().eq("push".encode_utf16()) {
                                    Some(true)
                                } else if units.iter().copied().eq("pop".encode_utf16()) {
                                    Some(false)
                                } else {
                                    None
                                }
                            })
                        } else {
                            None
                        };
                    if kind == CallSiteKind::Call
                        && block.is_check_method_call(pc)
                        && count_usize >= 2
                    {
                        needs_string_tables = true;
                        let fn_arg_local = (end - 1) as u32;
                        emit_check_method_fast_path(
                            &mut enc,
                            dst,
                            fn_arg_local,
                            pc,
                            resume_pc,
                            &mut pending_budgets,
                            &mut pending_calls,
                        )?;
                    } else if kind == CallSiteKind::Call
                        && method.is_none()
                        && block.is_shared_has_method_call(pc)
                        && count_usize >= 3
                    {
                        needs_string_tables = true;
                        let key_local = (end - 1) as u32;
                        let receiver_local = (end - 2) as u32;
                        emit_shared_has_method_fast_path(
                            &mut enc,
                            dst,
                            key_local,
                            receiver_local,
                            pc,
                            resume_pc,
                            &mut pending_budgets,
                            &mut pending_calls,
                        )?;
                    } else if kind == CallSiteKind::Call
                        && block.is_typed_method_needs_script_call(pc)
                        && count_usize >= 2
                    {
                        needs_string_tables = true;
                        let receiver_local = (end - 1) as u32;
                        emit_typed_needs_script_fast_path(
                            &mut enc,
                            dst,
                            receiver_local,
                            pc,
                            resume_pc,
                            &mut pending_budgets,
                            &mut pending_calls,
                        )?;
                    } else if kind == CallSiteKind::Call
                        && block.is_register_call(pc)
                        && (1..=3).contains(&count_usize)
                    {
                        needs_string_tables = true;
                        let receiver_local = end as u32;
                        let arg0_local = (count_usize >= 2).then_some((end - 1) as u32);
                        let arg1_local = (count_usize >= 3).then_some((end - 2) as u32);
                        string_sites.insert(
                            pc,
                            StringHandoffSite::Call {
                                dst_local: dst,
                                callee,
                                receiver_local,
                                arg0_local,
                                arg1_local,
                                resume_pc,
                            },
                        );
                        emit_string_call_fast_path(
                            &mut enc,
                            dst,
                            callee,
                            receiver_local,
                            arg0_local,
                            arg1_local,
                            pc,
                            resume_pc,
                            &mut pending_budgets,
                            &mut pending_calls,
                            &mut pending_properties,
                        )?;
                    } else {
                        emit_budget_check(&mut enc, pc, &mut pending_budgets);
                        // `push` and `pop` of an array held in the frame, and the question whether they
                        // are functions of script, are answered in the copy when it was found to have the
                        // original methods. The window holds the arguments from `end - 1` down. Anything
                        // else leaves before anything is written and takes the call handoff below.
                        let array = if kind == CallSiteKind::Call {
                            let constants = block.constants().len();
                            let window = |back: usize| {
                                end.checked_sub(back)
                                    .map(|index| VirtualRegister::Local(index as u32))
                            };
                            match (block.array_call(pc), count_usize) {
                                (Some(ArrayCall::HasMethod), 3) => match (method, window(2)) {
                                    (Some(push), Some(receiver)) => Some((
                                        super::array_native::emit_method_check(
                                            &mut enc, constants, dst, receiver, push,
                                        )?,
                                        receiver,
                                        push,
                                    )),
                                    _ => None,
                                },
                                (Some(ArrayCall::Push), 3) => match (window(1), window(2)) {
                                    (Some(receiver), Some(value)) => Some((
                                        super::array_native::emit_push(
                                            &mut enc, constants, dst, receiver, value,
                                        )?,
                                        receiver,
                                        true,
                                    )),
                                    _ => None,
                                },
                                (Some(ArrayCall::Pop), 2) => match window(1) {
                                    Some(receiver) => Some((
                                        super::array_native::emit_pop(
                                            &mut enc, constants, dst, receiver,
                                        )?,
                                        receiver,
                                        false,
                                    )),
                                    None => None,
                                },
                                _ => None,
                            }
                        } else {
                            None
                        };
                        let handoff_at = enc.len();
                        let site = enc.jmp_rel32();
                        if let Some((branches, receiver, push)) = array {
                            let after = enc.len();
                            super::array_native::link_branches(
                                &mut enc, branches, handoff_at, after,
                            )?;
                            array_plan.use_base(receiver);
                            array_plan.use_method(push);
                        }
                        pending_calls.push(PendingCall {
                            site,
                            pc,
                            resume_pc,
                        });
                    }
                }
            }
            "op_call_varargs" | "op_construct_varargs" => {
                // Validate destination, callee, receiver/new.target, arguments list, and
                // `firstVarArg == 0` matching `interpreter.rs`, then hand off at exact `pc`
                // after all argument/spread evaluation has completed; re-enter at `resume_pc`.
                let kind = if opcode.name == "op_construct_varargs" {
                    CallSiteKind::ConstructVarargs
                } else {
                    CallSiteKind::CallVarargs
                };
                let dst = expect_local(inst, 0, locals)?;
                let callee = expect_source(inst, 1, locals, arg_limit, block.constants().len())?;
                let _receiver = expect_source(inst, 2, locals, arg_limit, block.constants().len())?;
                let _arguments =
                    expect_source(inst, 3, locals, arg_limit, block.constants().len())?;
                let _first_free =
                    expect_source(inst, 4, locals, arg_limit, block.constants().len())?;
                if inst.operands().nth(5).is_none_or(|op| op.raw != 0) {
                    return Err(CompileError::Refused(RefusalReason::UnsupportedOpcode {
                        offset: pc,
                        opcode,
                    }));
                }
                let Some(Value::Register(callee_raw_reg)) =
                    inst.operands().nth(1).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let Some(Value::Register(receiver_raw_reg)) =
                    inst.operands().nth(2).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let Some(Value::Register(args_raw_reg)) = inst.operands().nth(3).map(|op| op.value)
                else {
                    return Err(CompileError::Refused(RefusalReason::InvalidRegister {
                        offset: pc,
                        register: 0,
                    }));
                };
                let resume_pc = pc + inst.size();
                emit_budget_check(&mut enc, pc, &mut pending_budgets);
                let site = enc.jmp_rel32();
                call_sites.insert(
                    pc,
                    CallSite {
                        kind,
                        dst_local: dst,
                        callee,
                        callee_raw_reg,
                        arg_count_including_this: 0,
                        this_local: 0,
                        receiver_raw_reg,
                        args_raw_reg,
                        resume_pc,
                    },
                );
                pending_calls.push(PendingCall {
                    site,
                    pc,
                    resume_pc,
                });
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
        if pending_slows.len() > slow_before && is_linear_slow_resumable_opcode(opcode.name) {
            linear_slow_candidates.insert(pc, pc + inst.size());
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

    // Multi-loop OSR entry stubs: emit a validated prologue+jump stub for every `op_loop_hint`
    // in the block, and enforce that any explicitly requested `osr_bc_target` exists.
    let mut valid_entries = vec![0usize];
    if let Some(bc_target) = osr_bc_target
        && !loop_hint_pcs.contains(&bc_target)
    {
        return Err(CompileError::Refused(RefusalReason::MissingOsrTarget(
            bc_target,
        )));
    }
    let mut osr_entries: BTreeMap<usize, usize> = BTreeMap::new();
    for &bc_target in &loop_hint_pcs {
        let &native_target = bc_to_native.get(&bc_target).ok_or(CompileError::Refused(
            RefusalReason::MissingOsrTarget(bc_target),
        ))?;
        let osr_native_entry = enc.len();
        emit_prologue(&mut enc, stack_frame_bytes);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(osr_native_entry);
        osr_entries.insert(bc_target, osr_native_entry);
    }
    let primary_osr_offset = osr_bc_target.or_else(|| osr_entries.keys().next().copied());

    // Post-`op_call` continuation entry stubs: each unique `resume_pc` runs the standard
    // prologue and jumps directly to the native code at `bc_to_native[resume_pc]`.
    let mut call_resume_entries: BTreeMap<usize, usize> = BTreeMap::new();
    for pending in &pending_calls {
        if call_resume_entries.contains_key(&pending.resume_pc) {
            continue;
        }
        let &native_target = bc_to_native
            .get(&pending.resume_pc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: pending.resume_pc,
            }))?;
        let resume_native_entry = enc.len();
        emit_prologue(&mut enc, stack_frame_bytes);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(resume_native_entry);
        call_resume_entries.insert(pending.resume_pc, resume_native_entry);
    }

    // Post-property continuation entry stubs: each unique `resume_pc` runs the standard
    // prologue and jumps directly to `bc_to_native[resume_pc]`.
    let mut property_resume_entries: BTreeMap<usize, usize> = BTreeMap::new();
    for pending in &pending_properties {
        if property_resume_entries.contains_key(&pending.resume_pc) {
            continue;
        }
        let &native_target = bc_to_native
            .get(&pending.resume_pc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: pending.resume_pc,
            }))?;
        let resume_native_entry = enc.len();
        emit_prologue(&mut enc, stack_frame_bytes);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(resume_native_entry);
        property_resume_entries.insert(pending.resume_pc, resume_native_entry);
    }

    // Post-scope continuation entry stubs: each unique `resume_pc` runs the standard
    // prologue and jumps directly to the native code at `bc_to_native[resume_pc]`.
    let mut scope_resume_entries: BTreeMap<usize, usize> = BTreeMap::new();
    for pending in &pending_scopes {
        if scope_resume_entries.contains_key(&pending.resume_pc) {
            continue;
        }
        let &native_target = bc_to_native
            .get(&pending.resume_pc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: pending.resume_pc,
            }))?;
        let resume_native_entry = enc.len();
        emit_prologue(&mut enc, stack_frame_bytes);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(resume_native_entry);
        scope_resume_entries.insert(pending.resume_pc, resume_native_entry);
    }

    // Post-slow-exit continuation entry stubs for linear slow-exit sites: each unique
    // `resume_pc` re-enters compiled code at `pc + inst.size()` without replaying `pc`.
    let mut slow_resume_targets: BTreeMap<usize, usize> = BTreeMap::new();
    let mut slow_resume_entries: BTreeMap<usize, usize> = BTreeMap::new();
    for (slow_pc, resume_pc) in linear_slow_candidates {
        let Some(&native_target) = bc_to_native.get(&resume_pc) else {
            continue;
        };
        slow_resume_targets.insert(slow_pc, resume_pc);
        if slow_resume_entries.contains_key(&resume_pc) {
            continue;
        }
        let resume_native_entry = enc.len();
        emit_prologue(&mut enc, stack_frame_bytes);
        let jmp = enc.jmp_rel32();
        enc.patch_rel32(jmp, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        valid_entries.push(resume_native_entry);
        slow_resume_entries.insert(resume_pc, resume_native_entry);
    }

    // Shared return epilogue: `rax` already holds the boxed JSVALUE64 return word.
    let return_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(EXIT_KIND_RETURN as i32, CTX_EXIT_KIND_OFFSET, Gpr::R15);
    emit_epilogue(&mut enc, stack_frame_bytes);

    // Shared slow-exit epilogue: `rax` = pc, `rdx` = reason code.
    let slow_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(EXIT_KIND_SLOW_EXIT as i32, CTX_EXIT_KIND_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rdx, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc, stack_frame_bytes);

    // Shared call-handoff epilogue: `rax` = call pc, `rdx` = continuation resume pc.
    let call_handoff_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(
        EXIT_KIND_CALL_HANDOFF as i32,
        CTX_EXIT_KIND_OFFSET,
        Gpr::R15,
    );
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rdx, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc, stack_frame_bytes);

    // Shared property-handoff epilogue: `rax` = property pc, `rdx` = continuation resume pc.
    let property_handoff_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(
        EXIT_KIND_PROPERTY_HANDOFF as i32,
        CTX_EXIT_KIND_OFFSET,
        Gpr::R15,
    );
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rdx, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc, stack_frame_bytes);

    // Shared scope-handoff epilogue: `rax` = scope pc, `rdx` = continuation resume pc.
    let scope_handoff_epilogue = enc.len();
    enc.movq_rm(Gpr::R13, CTX_BUDGET_OFFSET, Gpr::R15);
    enc.movq_i32m(
        EXIT_KIND_SCOPE_HANDOFF as i32,
        CTX_EXIT_KIND_OFFSET,
        Gpr::R15,
    );
    enc.movq_rm(Gpr::Rax, CTX_EXIT_PC_OFFSET, Gpr::R15);
    enc.movq_rm(Gpr::Rdx, CTX_EXIT_REASON_OFFSET, Gpr::R15);
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    emit_epilogue(&mut enc, stack_frame_bytes);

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
    emit_epilogue(&mut enc, stack_frame_bytes);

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

    // Deduplicated per-(pc, resume_pc) call-handoff trampolines.
    let mut call_trampolines: HashMap<(usize, usize), usize> = HashMap::new();
    for pending in pending_calls {
        let key = (pending.pc, pending.resume_pc);
        let target = if let Some(&offset) = call_trampolines.get(&key) {
            offset
        } else {
            let pc_i32 = i32::try_from(pending.pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let resume_i32 = i32::try_from(pending.resume_pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let offset = enc.len();
            enc.movl_i32r(pc_i32, Gpr::Rax);
            enc.movl_i32r(resume_i32, Gpr::Rdx);
            let jmp = enc.jmp_rel32();
            enc.patch_rel32(jmp, call_handoff_epilogue)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            call_trampolines.insert(key, offset);
            offset
        };
        enc.patch_rel32(pending.site, target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    // Deduplicated per-(pc, resume_pc) property-handoff trampolines.
    let mut property_trampolines: HashMap<(usize, usize), usize> = HashMap::new();
    for pending in pending_properties {
        let key = (pending.pc, pending.resume_pc);
        let target = if let Some(&offset) = property_trampolines.get(&key) {
            offset
        } else {
            let pc_i32 = i32::try_from(pending.pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let resume_i32 = i32::try_from(pending.resume_pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let offset = enc.len();
            enc.movl_i32r(pc_i32, Gpr::Rax);
            enc.movl_i32r(resume_i32, Gpr::Rdx);
            let jmp = enc.jmp_rel32();
            enc.patch_rel32(jmp, property_handoff_epilogue)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            property_trampolines.insert(key, offset);
            offset
        };
        enc.patch_rel32(pending.site, target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    // Deduplicated per-(pc, resume_pc) scope-handoff trampolines.
    let mut scope_trampolines: HashMap<(usize, usize), usize> = HashMap::new();
    for pending in pending_scopes {
        let key = (pending.pc, pending.resume_pc);
        let target = if let Some(&offset) = scope_trampolines.get(&key) {
            offset
        } else {
            let pc_i32 = i32::try_from(pending.pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let resume_i32 = i32::try_from(pending.resume_pc)
                .map_err(|_| CompileError::Refused(RefusalReason::FrameOffsetOverflow))?;
            let offset = enc.len();
            enc.movl_i32r(pc_i32, Gpr::Rax);
            enc.movl_i32r(resume_i32, Gpr::Rdx);
            let jmp = enc.jmp_rel32();
            enc.patch_rel32(jmp, scope_handoff_epilogue)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
            scope_trampolines.insert(key, offset);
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
    array_plan.close(&register_moves);

    let constants = block.constants().to_vec();
    let fast_property_slot_count = fast_property_sites
        .iter()
        .map(|site| site.index + 1)
        .max()
        .unwrap_or(0);
    let mut fast_base_locals: Vec<u32> = fast_property_sites
        .iter()
        .filter_map(|site| match site.base {
            VirtualRegister::Local(index) => Some(index),
            _ => None,
        })
        .collect();
    fast_base_locals.sort_unstable();
    fast_base_locals.dedup();
    let mut fast_base_args: Vec<u32> = fast_property_sites
        .iter()
        .filter_map(|site| match site.base {
            VirtualRegister::Argument(offset) => Some(offset),
            _ => None,
        })
        .collect();
    fast_base_args.sort_unstable();
    fast_base_args.dedup();
    Ok(CompiledBaselineBlock {
        function_index,
        locals,
        parameters,
        has_exception_handlers,
        constants,
        inlined_callees,
        max_inlined_frame_words,
        primary_osr_offset,
        osr_entries,
        call_sites,
        call_resume_entries,
        property_resume_entries,
        property_sites,
        string_sites,
        fast_property_sites,
        fast_property_slot_count,
        fast_base_locals,
        fast_base_args,
        scope_resume_entries,
        scope_sites,
        slow_resume_targets,
        slow_resume_entries,
        uses_global_this_fact,
        math_lookup_mask,
        math_global_scope_slots,
        code_bytes: snapshot,
        buffer,
        typed: typed_plan,
        needs_string_tables,
        needs_ascii_cells,
        needs_string_methods,
        arrays: array_plan,
    })
}

fn is_linear_slow_resumable_opcode(name: &str) -> bool {
    matches!(
        name,
        "op_add"
            | "op_sub"
            | "op_mul"
            | "op_pow"
            | "op_div"
            | "op_mod"
            | "op_bitand"
            | "op_bitor"
            | "op_bitxor"
            | "op_bitnot"
            | "op_negate"
            | "op_lshift"
            | "op_rshift"
            | "op_urshift"
            | "op_unsigned"
            | "op_to_numeric"
            | "op_to_number"
            | "op_inc"
            | "op_dec"
            | "op_not"
            | "op_is_object"
            | "op_is_callable"
            | "op_typeof"
            | "op_to_this"
            | "op_below"
            | "op_beloweq"
            | "op_less"
            | "op_lesseq"
            | "op_greater"
            | "op_greatereq"
            | "op_eq"
            | "op_neq"
            | "op_stricteq"
            | "op_nstricteq"
            | "op_new_object"
            | "op_to_string"
            | "op_new_array_with_size"
            | "op_new_func"
            | "op_new_func_exp"
            | "op_iterator_open"
            | "op_iterator_next"
            | "op_create_rest"
    )
}

const MAX_INLINE_LOCALS: usize = 16;
const MAX_INLINE_PARAMS: usize = 8;
const MAX_INLINE_INSTRUCTIONS: usize = 32;

struct InlineCalleePlan {
    callee_index: usize,
    locals: usize,
    scalar_constants: Vec<u64>,
    arg_count: usize,
    caller_this_local: usize,
    has_branches: bool,
    max_budget_cost: u32,
    required_frame_words: usize,
}

fn plan_inline_callee(
    script: &Script,
    caller_function_index: Option<usize>,
    call_pc: usize,
    callee_raw_reg: i32,
    arg_count: usize,
    caller_this_local: usize,
) -> Option<InlineCalleePlan> {
    let (target_reg, Some(callee_index)) =
        script.block_call_target(caller_function_index, call_pc)?
    else {
        return None;
    };
    if target_reg != callee_raw_reg || caller_function_index == Some(callee_index) {
        return None;
    }
    if !script.is_direct_chain_callee(callee_index)
        || script.block_has_handlers(Some(callee_index))
        || script.block_has_eval_sites(Some(callee_index))
    {
        return None;
    }
    let callee_view = script.function_block(callee_index)?;
    let callee_locals = callee_view.locals();
    let callee_params = callee_view.parameters();
    if callee_locals > MAX_INLINE_LOCALS || callee_params > MAX_INLINE_PARAMS {
        return None;
    }
    let bytecode = callee_view.bytecode();
    let bytes = &bytecode.bytes;
    let lookup = |offset: usize| bytecode.out_of_line.get(&offset).copied();
    if bytes.is_empty() || validate_branches(bytes, lookup).is_err() {
        return None;
    }
    let scalar_constants: Vec<u64> = callee_view
        .constants()
        .iter()
        .map(|value| match value {
            RuntimeValue::Scalar(word) if super::is_valid_js_scalar(*word) => Some(word.raw()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;

    let first_arg = FIRST_ARGUMENT_REGISTER as usize;
    let arg_limit = first_arg + callee_params;
    let const_len = scalar_constants.len();
    let check_src = |inst: Instruction<'_>, idx: usize| -> Option<VirtualRegister> {
        let raw = inst.register(idx)?;
        let vreg = VirtualRegister::from_offset(raw)?;
        match vreg {
            VirtualRegister::Local(slot) if (slot as usize) < callee_locals => Some(vreg),
            VirtualRegister::Argument(slot)
                if (slot as usize) >= first_arg && (slot as usize) < arg_limit =>
            {
                Some(vreg)
            }
            VirtualRegister::Constant(slot) if (slot as usize) < const_len => Some(vreg),
            _ => None,
        }
    };
    let check_local = |inst: Instruction<'_>, idx: usize| -> Option<u32> {
        let raw = inst.register(idx)?;
        match VirtualRegister::from_offset(raw)? {
            VirtualRegister::Local(slot) if (slot as usize) < callee_locals => Some(slot),
            _ => None,
        }
    };

    let mut inst_count = 0usize;
    let mut straight_line_count: Option<usize> = None;
    let mut has_branches = false;
    let mut has_ret = false;
    let mut last_terminates = false;
    let mut valid_pcs = BTreeSet::new();
    let mut forward_targets = Vec::new();
    for item in instructions(bytes) {
        let inst = item.ok()?;
        inst_count += 1;
        if inst_count > MAX_INLINE_INSTRUCTIONS {
            return None;
        }
        let pc = inst.offset();
        valid_pcs.insert(pc);
        let name = inst.opcode().name;
        last_terminates = false;
        match name {
            "op_enter" | "op_nop" => {}
            "op_mov" | "op_bitnot" | "op_unsigned" | "op_negate" | "op_not" => {
                check_local(inst, 0)?;
                check_src(inst, 1)?;
            }
            "op_inc" | "op_dec" => {
                check_local(inst, 0)?;
            }
            "op_add" | "op_sub" | "op_mul" | "op_bitand" | "op_bitor" | "op_bitxor"
            | "op_lshift" | "op_rshift" | "op_urshift" | "op_eq" | "op_neq" | "op_stricteq"
            | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater" | "op_greatereq" => {
                check_local(inst, 0)?;
                check_src(inst, 1)?;
                check_src(inst, 2)?;
            }
            "op_jmp" => {
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                last_terminates = true;
                forward_targets.push(target);
            }
            "op_jtrue" | "op_jfalse" => {
                check_src(inst, 0)?;
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                forward_targets.push(target);
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                check_src(inst, 0)?;
                check_src(inst, 1)?;
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                forward_targets.push(target);
            }
            "op_ret" => {
                check_src(inst, 0)?;
                if !has_branches && straight_line_count.is_none() {
                    straight_line_count = Some(inst_count);
                }
                has_ret = true;
                last_terminates = true;
            }
            _ => return None,
        }
    }
    if !has_ret || !last_terminates {
        return None;
    }
    if forward_targets.iter().any(|t| !valid_pcs.contains(t)) {
        return None;
    }
    let executed_insts = if has_branches {
        inst_count
    } else {
        straight_line_count?
    };
    let max_budget_cost = u32::try_from(1 + executed_insts).ok()?;
    let required_frame_words = callee_locals + first_arg + callee_params.max(arg_count);
    Some(InlineCalleePlan {
        callee_index,
        locals: callee_locals,
        scalar_constants,
        arg_count,
        caller_this_local,
        has_branches,
        max_budget_cost,
        required_frame_words,
    })
}

fn emit_inline_load_vreg(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    vreg: VirtualRegister,
    dst: Gpr,
) -> Result<(), CompileError> {
    match vreg {
        VirtualRegister::Local(index) => {
            enc.movq_mr(slot_disp(index as usize)?, Gpr::Rsp, dst);
        }
        VirtualRegister::Argument(offset) => {
            let param_idx = (offset as usize) - (FIRST_ARGUMENT_REGISTER as usize);
            if param_idx < plan.arg_count {
                let caller_slot = plan.caller_this_local - 1 - param_idx;
                enc.movq_mr(slot_disp(caller_slot)?, Gpr::Rbx, dst);
            } else {
                enc.movl_i32r(VALUE_UNDEFINED as i32, dst);
            }
        }
        VirtualRegister::Constant(index) => {
            let raw = plan.scalar_constants[index as usize];
            if raw <= u32::MAX as u64 {
                enc.movl_i32r(raw as i32, dst);
            } else {
                enc.movq_i64r(raw, dst);
            }
        }
    }
    Ok(())
}

fn emit_inline_store_local(
    enc: &mut X86_64Encoder,
    src: Gpr,
    local_index: u32,
) -> Result<(), CompileError> {
    enc.movq_rm(src, slot_disp(local_index as usize)?, Gpr::Rsp);
    Ok(())
}

fn emit_inlined_scalar_leaf(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    callee_view: BlockView<'_>,
    caller_dst: u32,
    caller_pc: usize,
    resume_pc: usize,
    pending_calls: &mut Vec<PendingCall>,
) -> Result<(), CompileError> {
    enc.cmpq_ir(plan.max_budget_cost as i32, Gpr::R13);
    let tight_budget = enc.jb_rel32();
    pending_calls.push(PendingCall {
        site: tight_budget,
        pc: caller_pc,
        resume_pc,
    });

    let saved_budget_disp = slot_disp(plan.locals)?;
    if plan.has_branches {
        enc.movq_rm(Gpr::R13, saved_budget_disp, Gpr::Rsp);
        enc.decq_r(Gpr::R13);
    }

    let bytecode = callee_view.bytecode();
    let bytes = &bytecode.bytes;
    let lookup = |offset: usize| bytecode.out_of_line.get(&offset).copied();
    let mut inline_bc_to_native: HashMap<usize, usize> = HashMap::new();
    let mut inline_jumps: Vec<(BranchSite, usize)> = Vec::new();
    let mut inline_rets: Vec<BranchSite> = Vec::new();
    let mut bailouts: Vec<BranchSite> = Vec::new();

    let decode_src = |inst: Instruction<'_>, idx: usize| -> VirtualRegister {
        VirtualRegister::from_offset(inst.register(idx).expect("validated inline reg"))
            .expect("validated inline vreg")
    };
    let decode_local = |inst: Instruction<'_>, idx: usize| -> u32 {
        match decode_src(inst, idx) {
            VirtualRegister::Local(slot) => slot,
            _ => unreachable!("validated inline local"),
        }
    };

    for item in instructions(bytes) {
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        inline_bc_to_native.insert(inst.offset(), enc.len());
        let name = inst.opcode().name;
        match name {
            "op_enter" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                if plan.locals > 0 {
                    enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::Rax);
                    for slot in 0..plan.locals {
                        enc.movq_rm(Gpr::Rax, slot_disp(slot)?, Gpr::Rsp);
                    }
                }
            }
            "op_nop" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
            }
            "op_mov" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let src = decode_src(inst, 1);
                emit_inline_load_vreg(enc, plan, src, Gpr::Rax)?;
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_add" | "op_sub" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let lhs = decode_src(inst, 1);
                let rhs = decode_src(inst, 2);
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rdx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if name == "op_add" {
                    enc.addl_rr(Gpr::Rdx, Gpr::Rax);
                } else {
                    enc.subl_rr(Gpr::Rdx, Gpr::Rax);
                }
                bailouts.push(enc.jo_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_mul" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let lhs = decode_src(inst, 1);
                let rhs = decode_src(inst, 2);
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rdx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.imull_rr(Gpr::Rdx, Gpr::Rax);
                bailouts.push(enc.jo_rel32());
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                let non_zero = enc.jne_rel32();
                enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                enc.orl_rr(Gpr::Rdx, Gpr::Rcx);
                bailouts.push(enc.js_rel32());
                let ok_pos = enc.len();
                enc.patch_rel32(non_zero, ok_pos)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_bitand" | "op_bitor" | "op_bitxor" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let lhs = decode_src(inst, 1);
                let rhs = decode_src(inst, 2);
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rdx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                match name {
                    "op_bitand" => enc.andl_rr(Gpr::Rdx, Gpr::Rax),
                    "op_bitor" => enc.orl_rr(Gpr::Rdx, Gpr::Rax),
                    "op_bitxor" => enc.xorl_rr(Gpr::Rdx, Gpr::Rax),
                    _ => unreachable!(),
                }
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_bitnot" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let src = decode_src(inst, 1);
                emit_inline_load_vreg(enc, plan, src, Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.notl_r(Gpr::Rax);
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_lshift" | "op_rshift" | "op_urshift" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let lhs = decode_src(inst, 1);
                let rhs = decode_src(inst, 2);
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rcx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rcx, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                match name {
                    "op_lshift" => enc.shll_cl_r(Gpr::Rax),
                    "op_rshift" => enc.sarl_cl_r(Gpr::Rax),
                    "op_urshift" => {
                        enc.shrl_cl_r(Gpr::Rax);
                        enc.testl_rr(Gpr::Rax, Gpr::Rax);
                        bailouts.push(enc.js_rel32());
                    }
                    _ => unreachable!(),
                }
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_unsigned" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let src = decode_src(inst, 1);
                emit_inline_load_vreg(enc, plan, src, Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                bailouts.push(enc.js_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_negate" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let src = decode_src(inst, 1);
                emit_inline_load_vreg(enc, plan, src, Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                bailouts.push(enc.je_rel32());
                enc.negl_r(Gpr::Rax);
                bailouts.push(enc.jo_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_inc" | "op_dec" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let slot = decode_local(inst, 0);
                emit_inline_load_vreg(enc, plan, VirtualRegister::Local(slot), Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if name == "op_inc" {
                    enc.addl_ir(1, Gpr::Rax);
                } else {
                    enc.subl_ir(1, Gpr::Rax);
                }
                bailouts.push(enc.jo_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_local(enc, Gpr::Rax, slot)?;
            }
            "op_not" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let src = decode_src(inst, 1);
                emit_inline_load_vreg(enc, plan, src, Gpr::Rsi)?;
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rsi);
                let is_false_2 = enc.je_rel32();
                enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                let is_false_3 = enc.je_rel32();
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_false_4 = enc.je_rel32();
                let true_label = enc.len();
                enc.patch_rel32(is_true_1, true_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);
                let done_not = enc.jmp_rel32();
                let false_label = enc.len();
                for br in [is_false_1, is_false_2, is_false_3, is_false_4] {
                    enc.patch_rel32(br, false_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                enc.movl_i32r(VALUE_TRUE as i32, Gpr::Rax);
                let end_not = enc.len();
                enc.patch_rel32(done_not, end_not)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_eq" | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq"
            | "op_greater" | "op_greatereq" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let dst = decode_local(inst, 0);
                let lhs = decode_src(inst, 1);
                let rhs = decode_src(inst, 2);
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rdx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                let inv_cond = match name {
                    "op_eq" | "op_stricteq" => Condition::NotEqual,
                    "op_neq" | "op_nstricteq" => Condition::Equal,
                    "op_less" => Condition::GreaterOrEqual,
                    "op_lesseq" => Condition::Greater,
                    "op_greater" => Condition::LessOrEqual,
                    "op_greatereq" => Condition::Less,
                    _ => unreachable!(),
                };
                enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);
                let skip = enc.jcc_rel32_cond(inv_cond);
                enc.movl_i32r(VALUE_TRUE as i32, Gpr::Rax);
                let after = enc.len();
                enc.patch_rel32(skip, after)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                emit_inline_store_local(enc, Gpr::Rax, dst)?;
            }
            "op_jmp" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let target_bc = resolve_target(inst, lookup)?;
                inline_jumps.push((enc.jmp_rel32(), target_bc));
            }
            "op_jtrue" | "op_jfalse" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let cond = decode_src(inst, 0);
                let target_bc = resolve_target(inst, lookup)?;
                let jump_on_true = name == "op_jtrue";
                emit_inline_load_vreg(enc, plan, cond, Gpr::Rsi)?;
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rsi);
                let is_false_2 = enc.je_rel32();
                enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                let is_false_3 = enc.je_rel32();
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_false_4 = enc.je_rel32();
                if jump_on_true {
                    let take = enc.len();
                    enc.patch_rel32(is_true_1, take)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    inline_jumps.push((enc.jmp_rel32(), target_bc));
                    let fall = enc.len();
                    for br in [is_false_1, is_false_2, is_false_3, is_false_4] {
                        enc.patch_rel32(br, fall)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                } else {
                    let fall = enc.jmp_rel32();
                    let take = enc.len();
                    for br in [is_false_1, is_false_2, is_false_3, is_false_4] {
                        enc.patch_rel32(br, take)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    inline_jumps.push((enc.jmp_rel32(), target_bc));
                    let after = enc.len();
                    for br in [is_true_1, fall] {
                        enc.patch_rel32(br, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                }
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                }
                let lhs = decode_src(inst, 0);
                let rhs = decode_src(inst, 1);
                let target_bc = resolve_target(inst, lookup)?;
                emit_inline_load_vreg(enc, plan, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, rhs, Gpr::Rdx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                let cond = match name {
                    "op_jless" | "op_jngreatereq" => Condition::Less,
                    "op_jlesseq" | "op_jngreater" => Condition::LessOrEqual,
                    "op_jgreater" | "op_jnlesseq" => Condition::Greater,
                    "op_jgreatereq" | "op_jnless" => Condition::GreaterOrEqual,
                    "op_jeq" | "op_jstricteq" => Condition::Equal,
                    "op_jneq" | "op_jnstricteq" => Condition::NotEqual,
                    _ => unreachable!(),
                };
                inline_jumps.push((enc.jcc_rel32_cond(cond), target_bc));
            }
            "op_ret" => {
                let ret_src = decode_src(inst, 0);
                emit_inline_load_vreg(enc, plan, ret_src, Gpr::Rax)?;
                if plan.has_branches {
                    enc.decq_r(Gpr::R13);
                } else {
                    enc.subq_ir(plan.max_budget_cost as i32, Gpr::R13);
                }
                enc.movq_mr(CTX_INLINED_CALLS_OFFSET, Gpr::R15, Gpr::Rcx);
                enc.addq_ir(1, Gpr::Rcx);
                enc.movq_rm(Gpr::Rcx, CTX_INLINED_CALLS_OFFSET, Gpr::R15);
                emit_store_local(enc, Gpr::Rax, caller_dst)?;
                inline_rets.push(enc.jmp_rel32());
                if !plan.has_branches {
                    break;
                }
            }
            _ => unreachable!("validated inline opcode {name}"),
        }
    }

    for (site, target_bc) in inline_jumps {
        let &native_target = inline_bc_to_native
            .get(&target_bc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: target_bc,
            }))?;
        enc.patch_rel32(site, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    if plan.has_branches && !bailouts.is_empty() {
        let bailout_pos = enc.len();
        for site in bailouts {
            enc.patch_rel32(site, bailout_pos)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        enc.movq_mr(saved_budget_disp, Gpr::Rsp, Gpr::R13);
        let fallback_jmp = enc.jmp_rel32();
        pending_calls.push(PendingCall {
            site: fallback_jmp,
            pc: caller_pc,
            resume_pc,
        });
    } else {
        for site in bailouts {
            pending_calls.push(PendingCall {
                site,
                pc: caller_pc,
                resume_pc,
            });
        }
    }

    let done_pos = enc.len();
    for ret_jmp in inline_rets {
        enc.patch_rel32(ret_jmp, done_pos)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

/// Distinct ancestor slots whose verified `globalThis` or readiness value can be
/// hoisted for guarded `"Math"` lookups, with per-site bit and kind assignments.
type MathGlobalScopeSites = (
    Vec<(u32, usize, ScopeProvenance)>,
    HashMap<usize, (u32, ScopeProvenance)>,
);

#[derive(Clone, Copy)]
struct ScopeRead {
    pc: usize,
    dst: u32,
    hops: u32,
    slot: usize,
}

/// Pre-scan the block to identify `op_get_from_scope` sites whose destination local is
/// immediately consumed by a `"Math"` membership or property read, plus the
/// readability-flag checks that guard sibling captured bindings in the same ancestor
/// frame. Slots written by `op_put_to_scope` in this block are excluded.
fn collect_math_global_scope_sites(
    bytes: &[u8],
    constants: &[RuntimeValue],
    locals: usize,
    arg_limit: usize,
) -> Result<MathGlobalScopeSites, CompileError> {
    let mut written: HashSet<(u32, usize)> = HashSet::new();
    let mut math_candidates: Vec<ScopeRead> = Vec::new();
    let mut ready_candidates: Vec<ScopeRead> = Vec::new();
    let mut prev_scope: Option<ScopeRead> = None;

    for item in instructions(bytes) {
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        let pc = inst.offset();
        let name = inst.opcode().name;

        if let Some(previous) = prev_scope.take() {
            let scope_dst = previous.dst;
            let feeds_math = match name {
                "op_in_by_val" | "op_get_by_val" => {
                    let base = expect_source(inst, 1, locals, arg_limit, constants.len()).ok();
                    let key = expect_source(inst, 2, locals, arg_limit, constants.len()).ok();
                    base == Some(VirtualRegister::Local(scope_dst))
                        && key
                            .and_then(VirtualRegister::constant_index)
                            .and_then(|idx| ascii_const_key(constants, idx))
                            .as_deref()
                            == Some("Math")
                }
                "op_get_by_id" => {
                    let base = expect_source(inst, 1, locals, arg_limit, constants.len()).ok();
                    let key_idx = match inst.operands().nth(2).map(|op| op.value) {
                        Some(Value::Unsigned(idx)) => Some(idx),
                        _ => None,
                    };
                    base == Some(VirtualRegister::Local(scope_dst))
                        && key_idx
                            .and_then(|idx| ascii_const_key(constants, idx))
                            .as_deref()
                            == Some("Math")
                }
                _ => false,
            };
            if feeds_math {
                math_candidates.push(previous);
            } else if name == "op_jtrue"
                && inst.register(0).and_then(VirtualRegister::from_offset)
                    == Some(VirtualRegister::Local(scope_dst))
            {
                // `op_get_from_scope ready; op_jtrue ready` is the compiler's
                // temporal-dead-zone check for a captured binding.
                ready_candidates.push(previous);
            }
        }

        match name {
            "op_put_to_scope" => {
                if let (Some(hops), Some(slot)) = (
                    inst.operands().nth(4).map(|op| op.raw),
                    inst.operands().nth(5).map(|op| op.raw),
                ) {
                    written.insert((hops, slot as usize));
                }
            }
            "op_get_from_scope" => {
                if let (Ok(dst), Some(hops), Some(slot)) = (
                    expect_local(inst, 0, locals),
                    inst.operands().nth(4).map(|op| op.raw),
                    inst.operands().nth(5).map(|op| op.raw),
                ) && hops > 0
                    && i32::try_from(slot).is_ok()
                {
                    prev_scope = Some(ScopeRead {
                        pc,
                        dst,
                        hops,
                        slot: slot as usize,
                    });
                }
            }
            _ => {}
        }
    }

    let math_hops: HashSet<u32> = math_candidates.iter().map(|read| read.hops).collect();
    let mut slots: Vec<(u32, usize, ScopeProvenance)> = Vec::new();
    let mut pc_to_site: HashMap<usize, (u32, ScopeProvenance)> = HashMap::new();
    for (candidates, kind) in [
        (&math_candidates, ScopeProvenance::GlobalThis),
        (&ready_candidates, ScopeProvenance::ReadyFlag),
    ] {
        for read in candidates {
            // Readiness checks are only useful for the ancestor frame that also
            // supplies a hoisted `"Math"` base.
            if kind == ScopeProvenance::ReadyFlag && !math_hops.contains(&read.hops) {
                continue;
            }
            if written.contains(&(read.hops, read.slot)) {
                continue;
            }
            let bit = if let Some(pos) = slots.iter().position(|&(hops, slot, site_kind)| {
                hops == read.hops && slot == read.slot && site_kind == kind
            }) {
                pos as u32
            } else if slots.len() < 64 {
                let pos = slots.len() as u32;
                slots.push((read.hops, read.slot, kind));
                pos
            } else {
                continue;
            };
            pc_to_site.insert(read.pc, (bit, kind));
        }
    }
    Ok((slots, pc_to_site))
}

/// Collect every bytecode offset that is the destination of a branch. Constant
/// and alias facts may not cross a merge point, so the compiler drops them here.
fn collect_branch_targets(
    bytes: &[u8],
    mut lookup: impl FnMut(usize) -> Option<i32>,
) -> Result<HashSet<usize>, CompileError> {
    let mut targets = HashSet::new();
    for item in instructions(bytes) {
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        if let Some(target) = inst
            .branch_target(&mut lookup)
            .map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?
        {
            targets.insert(target);
        }
    }
    Ok(targets)
}

fn emit_inc_ctx_counter(enc: &mut X86_64Encoder, offset: i32, scratch: Gpr) {
    enc.movq_mr(offset, Gpr::R15, scratch);
    enc.addq_ir(1, scratch);
    enc.movq_rm(scratch, offset, Gpr::R15);
}

fn ascii_const_key(constants: &[RuntimeValue], index: u32) -> Option<String> {
    let units = constants.get(index as usize)?.as_utf16()?;
    if units.len() > 16 || !units.iter().all(|&u| u < 128) {
        return None;
    }
    Some(units.iter().map(|&u| u as u8 as char).collect())
}

fn emit_hoisted_math_in_global(
    enc: &mut X86_64Encoder,
    constants: &[RuntimeValue],
    key_const_index: Option<u32>,
    base: VirtualRegister,
    dst: u32,
    uses_global_this_fact: &mut bool,
) -> Result<Option<BranchSite>, CompileError> {
    let Some(key_idx) = key_const_index else {
        return Ok(None);
    };
    let Some(key_name) = ascii_const_key(constants, key_idx) else {
        return Ok(None);
    };
    if key_name != "Math" {
        return Ok(None);
    }
    let link = |e| CompileError::Refused(RefusalReason::Link(e));
    *uses_global_this_fact = true;
    emit_load_vreg(enc, base, Gpr::Rsi)?;
    enc.movq_mr(CTX_GLOBAL_THIS_OFFSET, Gpr::R15, Gpr::Rax);
    enc.testq_rr(Gpr::Rax, Gpr::Rax);
    let miss1 = enc.je_rel32();
    enc.cmpq_rr(Gpr::Rax, Gpr::Rsi);
    let miss2 = enc.jne_rel32();
    enc.movq_mr(CTX_MATH_OBJ_OFFSET, Gpr::R15, Gpr::Rax);
    enc.testq_rr(Gpr::Rax, Gpr::Rax);
    let miss3 = enc.je_rel32();
    emit_inc_ctx_counter(enc, CTX_MATH_LOOKUP_HITS_OFFSET, Gpr::Rcx);
    enc.movq_i64r(VALUE_TRUE, Gpr::Rax);
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::Rax, dst)?;
    let done = enc.jmp_rel32();
    let handoff = enc.len();
    enc.patch_rel32(miss1, handoff).map_err(link)?;
    enc.patch_rel32(miss2, handoff).map_err(link)?;
    enc.patch_rel32(miss3, handoff).map_err(link)?;
    Ok(Some(done))
}

#[allow(clippy::too_many_arguments)]
fn emit_hoisted_math_property_get(
    enc: &mut X86_64Encoder,
    constants: &[RuntimeValue],
    key_const_index: Option<u32>,
    base: VirtualRegister,
    dst: u32,
    uses_global_this_fact: &mut bool,
    math_lookup_mask: &mut u32,
    known_math_local: &mut HashMap<u32, MathIntrinsic>,
) -> Result<Option<BranchSite>, CompileError> {
    let Some(key_idx) = key_const_index else {
        return Ok(None);
    };
    let Some(key_name) = ascii_const_key(constants, key_idx) else {
        return Ok(None);
    };
    let link = |e| CompileError::Refused(RefusalReason::Link(e));
    if key_name == "Math" {
        *uses_global_this_fact = true;
        emit_load_vreg(enc, base, Gpr::Rsi)?;
        enc.movq_mr(CTX_GLOBAL_THIS_OFFSET, Gpr::R15, Gpr::Rax);
        enc.testq_rr(Gpr::Rax, Gpr::Rax);
        let miss1 = enc.je_rel32();
        enc.cmpq_rr(Gpr::Rax, Gpr::Rsi);
        let miss2 = enc.jne_rel32();
        enc.movq_mr(CTX_MATH_OBJ_OFFSET, Gpr::R15, Gpr::Rax);
        enc.testq_rr(Gpr::Rax, Gpr::Rax);
        let miss3 = enc.je_rel32();
        emit_inc_ctx_counter(enc, CTX_MATH_LOOKUP_HITS_OFFSET, Gpr::Rcx);
        enc.decq_r(Gpr::R13);
        emit_store_local(enc, Gpr::Rax, dst)?;
        let done = enc.jmp_rel32();
        let handoff = enc.len();
        enc.patch_rel32(miss1, handoff).map_err(link)?;
        enc.patch_rel32(miss2, handoff).map_err(link)?;
        enc.patch_rel32(miss3, handoff).map_err(link)?;
        return Ok(Some(done));
    }
    if let Some(intrinsic) = MathIntrinsic::from_name(&key_name) {
        *uses_global_this_fact = true;
        *math_lookup_mask |= 1_u32 << intrinsic.tag();
        known_math_local.insert(dst, intrinsic);
        emit_load_vreg(enc, base, Gpr::Rsi)?;
        enc.movq_mr(CTX_MATH_OBJ_OFFSET, Gpr::R15, Gpr::Rax);
        enc.testq_rr(Gpr::Rax, Gpr::Rax);
        let miss1 = enc.je_rel32();
        enc.cmpq_rr(Gpr::Rax, Gpr::Rsi);
        let miss2 = enc.jne_rel32();
        enc.movq_mr(CTX_MATH_METHODS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
        enc.movq_mr(i32::from(intrinsic.tag()) * 8, Gpr::Rcx, Gpr::Rax);
        enc.testq_rr(Gpr::Rax, Gpr::Rax);
        let miss3 = enc.je_rel32();
        emit_inc_ctx_counter(enc, CTX_MATH_LOOKUP_HITS_OFFSET, Gpr::Rcx);
        enc.decq_r(Gpr::R13);
        emit_store_local(enc, Gpr::Rax, dst)?;
        let done = enc.jmp_rel32();
        let handoff = enc.len();
        enc.patch_rel32(miss1, handoff).map_err(link)?;
        enc.patch_rel32(miss2, handoff).map_err(link)?;
        enc.patch_rel32(miss3, handoff).map_err(link)?;
        return Ok(Some(done));
    }
    Ok(None)
}

fn emit_prologue(enc: &mut X86_64Encoder, stack_frame_bytes: i32) {
    enc.push_r(Gpr::Rbx);
    enc.push_r(Gpr::Rbp);
    enc.push_r(Gpr::R12);
    enc.push_r(Gpr::R13);
    enc.push_r(Gpr::R14);
    enc.push_r(Gpr::R15);
    enc.subq_ir(stack_frame_bytes, Gpr::Rsp);
    enc.movq_rr(Gpr::Rdi, Gpr::R15);
    enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Gpr::R15, Gpr::Rbx);
    enc.movq_mr(CTX_ARGS_PTR_OFFSET, Gpr::R15, Gpr::Rbp);
    enc.movq_mr(CTX_CONSTANTS_PTR_OFFSET, Gpr::R15, Gpr::R12);
    enc.movq_mr(CTX_BUDGET_OFFSET, Gpr::R15, Gpr::R13);
    enc.movq_i64r(NUMBER_TAG, Gpr::R14);
}

fn emit_epilogue(enc: &mut X86_64Encoder, stack_frame_bytes: i32) {
    enc.addq_ir(stack_frame_bytes, Gpr::Rsp);
    enc.pop_r(Gpr::R15);
    enc.pop_r(Gpr::R14);
    enc.pop_r(Gpr::R13);
    enc.pop_r(Gpr::R12);
    enc.pop_r(Gpr::Rbp);
    enc.pop_r(Gpr::Rbx);
    enc.ret();
}

pub(super) fn emit_budget_check(
    enc: &mut X86_64Encoder,
    pc: usize,
    pending: &mut Vec<PendingBudget>,
) {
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

fn fast_store_site(
    fast_sites: &mut Vec<FastPropertySite>,
    read_keys: &[PropertyKey],
    constants: &[RuntimeValue],
    pc: usize,
    base: VirtualRegister,
    value: VirtualRegister,
    key_index: u32,
) -> Option<u32> {
    if fast_sites.len() >= MAX_FAST_PROPERTY_SITES
        || !matches!(
            base,
            VirtualRegister::Local(_) | VirtualRegister::Argument(_)
        )
    {
        return None;
    }
    let key = constants.get(key_index as usize)?.as_utf16()?;
    let key = PropertyKey::string(key.to_vec());
    if read_keys.iter().any(|read| read == &key) {
        return None;
    }
    let index = fast_sites.len();
    fast_sites.push(FastPropertySite {
        index,
        pc,
        base,
        dst_local: 0,
        key,
        store: Some(super::property_fast::FastStoreSite { value }),
    });
    Some(index as u32)
}

fn emit_fast_property_store(
    enc: &mut X86_64Encoder,
    site: &FastPropertySite,
) -> Result<Vec<BranchSite>, CompileError> {
    let Some(store) = &site.store else {
        return Ok(vec![enc.jmp_rel32()]);
    };
    emit_load_vreg(enc, site.base, Gpr::Rsi)?;
    enc.movq_mr(CTX_PROPERTY_BASES_PTR_OFFSET, Gpr::R15, Gpr::Rax);
    let disp = slot_disp(site.index)?;
    enc.movq_mr(disp, Gpr::Rax, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rsi);
    let base_fallback = enc.jne_rel32();
    emit_load_vreg(enc, store.value, Gpr::Rax)?;
    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rdx);
    enc.testq_rr(Gpr::Rdx, Gpr::Rax);
    let cell_fallback = enc.je_rel32();
    enc.movq_mr(CTX_PROPERTY_LOG_CURSOR_OFFSET, Gpr::R15, Gpr::Rdx);
    enc.movq_mr(CTX_PROPERTY_LOG_END_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rdx);
    let full_fallback = enc.jae_rel32();
    enc.decq_r(Gpr::R13);
    enc.movq_i64r(site.index as u64, Gpr::R8);
    enc.movq_rm(Gpr::R8, 0, Gpr::Rdx);
    enc.movq_rm(Gpr::Rax, 8, Gpr::Rdx);
    enc.addq_ir(16, Gpr::Rdx);
    enc.movq_rm(Gpr::Rdx, CTX_PROPERTY_LOG_CURSOR_OFFSET, Gpr::R15);
    Ok(vec![base_fallback, cell_fallback, full_fallback])
}

fn fast_get_site(
    fast_sites: &mut Vec<FastPropertySite>,
    constants: &[RuntimeValue],
    pc: usize,
    base: VirtualRegister,
    dst_local: u32,
    key_index: u32,
) -> Option<u32> {
    if fast_sites.len() >= MAX_FAST_PROPERTY_SITES
        || !matches!(
            base,
            VirtualRegister::Local(_) | VirtualRegister::Argument(_)
        )
    {
        return None;
    }
    let key = constants.get(key_index as usize)?.as_utf16()?;
    let key = PropertyKey::string(key.to_vec());
    if let Some(existing) = fast_sites
        .iter()
        .find(|site| site.base == base && site.key == key && site.store.is_none())
    {
        let index = existing.index as u32;
        fast_sites.push(FastPropertySite {
            index: index as usize,
            pc,
            base,
            dst_local,
            key,
            store: None,
        });
        return Some((fast_sites.len() - 1) as u32);
    }
    let index = fast_sites.len();
    fast_sites.push(FastPropertySite {
        index,
        pc,
        base,
        dst_local,
        key,
        store: None,
    });
    Some(index as u32)
}

fn emit_fast_property_get(
    enc: &mut X86_64Encoder,
    site: &FastPropertySite,
) -> Result<BranchSite, CompileError> {
    emit_load_vreg(enc, site.base, Gpr::Rsi)?;
    enc.movq_mr(CTX_PROPERTY_BASES_PTR_OFFSET, Gpr::R15, Gpr::Rax);
    let disp = slot_disp(site.index)?;
    enc.movq_mr(disp, Gpr::Rax, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rsi);
    let fallback = enc.jne_rel32();
    enc.decq_r(Gpr::R13);
    enc.movq_mr(CTX_PROPERTY_VALUES_PTR_OFFSET, Gpr::R15, Gpr::Rax);
    enc.movq_mr(disp, Gpr::Rax, Gpr::Rax);
    emit_store_local(enc, Gpr::Rax, site.dst_local)?;
    enc.incq_m(CTX_PROPERTY_HITS_OFFSET, Gpr::R15);
    Ok(fallback)
}

pub(super) fn emit_load_vreg(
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

pub(super) fn emit_store_local(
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
    let vreg = match raw {
        2 | 3 => VirtualRegister::Argument(raw as u32),
        _ => VirtualRegister::from_offset(raw).ok_or(CompileError::Refused(
            RefusalReason::InvalidRegister {
                offset: pc,
                register: raw,
            },
        ))?,
    };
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoubleCompareCondition {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    NotLess,
    NotLessOrEqual,
    NotGreater,
    NotGreaterOrEqual,
    Equal,
    NotEqual,
}

fn emit_inline_math_intrinsic(
    enc: &mut X86_64Encoder,
    intrinsic: MathIntrinsic,
    end: usize,
    argc: usize,
    pow_const_exp: Option<(ConstPowExp, u64)>,
    fallbacks: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    let link = |e| CompileError::Refused(RefusalReason::Link(e));
    let arg_reg = |index: usize| VirtualRegister::Local((end - 1 - index) as u32);
    match intrinsic {
        MathIntrinsic::Sqrt | MathIntrinsic::Fround => {
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            fallbacks.push(
                enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(link)?,
            );
            math::emit_unary_float(
                enc,
                intrinsic,
                Xmm::Xmm0,
                Xmm::Xmm1,
                Xmm::Xmm2,
                Xmm::Xmm3,
                Gpr::Rcx,
            )
            .map_err(link)?;
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                .map_err(link)?;
        }
        MathIntrinsic::Floor
        | MathIntrinsic::Ceil
        | MathIntrinsic::Trunc
        | MathIntrinsic::Round => {
            // An Int32 value is already integral and signed-zero free, so these
            // unary intrinsics return the same tagged word without touching SSE.
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
            enc.movq_rr(Gpr::Rsi, Gpr::Rax);
            let done = enc.jmp_rel32();
            let float_path = enc.len();
            enc.patch_rel32(not_int, float_path).map_err(link)?;
            fallbacks.push(
                enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(link)?,
            );
            math::emit_unary_float(
                enc,
                intrinsic,
                Xmm::Xmm0,
                Xmm::Xmm1,
                Xmm::Xmm2,
                Xmm::Xmm3,
                Gpr::Rcx,
            )
            .map_err(link)?;
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                .map_err(link)?;
            let after = enc.len();
            enc.patch_rel32(done, after).map_err(link)?;
        }
        MathIntrinsic::Abs => {
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
            enc.movl_rr(Gpr::Rsi, Gpr::Rax);
            enc.testl_rr(Gpr::Rax, Gpr::Rax);
            let positive = enc.jns_rel32();
            enc.negl_r(Gpr::Rax);
            let overflow = enc.jo_rel32();
            let int_done = enc.len();
            enc.patch_rel32(positive, int_done).map_err(link)?;
            enc.orq_rr(Gpr::R14, Gpr::Rax);
            let done = enc.jmp_rel32();
            let float_path = enc.len();
            enc.patch_rel32(not_int, float_path).map_err(link)?;
            enc.patch_rel32(overflow, float_path).map_err(link)?;
            fallbacks.push(
                enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(link)?,
            );
            math::emit_unary_float(
                enc,
                intrinsic,
                Xmm::Xmm0,
                Xmm::Xmm1,
                Xmm::Xmm2,
                Xmm::Xmm3,
                Gpr::Rcx,
            )
            .map_err(link)?;
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                .map_err(link)?;
            let after = enc.len();
            enc.patch_rel32(done, after).map_err(link)?;
        }
        MathIntrinsic::Sign => {
            // Int32 sign is exactly (-1, 0, 1) and never -0.0.
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
            enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
            enc.setcc_r(Condition::Greater, Gpr::Rax);
            enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
            enc.setcc_r(Condition::Less, Gpr::Rcx);
            enc.movzbl_rr(Gpr::Rcx, Gpr::Rcx);
            enc.subl_rr(Gpr::Rcx, Gpr::Rax);
            enc.orq_rr(Gpr::R14, Gpr::Rax);
            let done = enc.jmp_rel32();
            let float_path = enc.len();
            enc.patch_rel32(not_int, float_path).map_err(link)?;
            fallbacks.push(
                enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(link)?,
            );
            math::emit_unary_float(
                enc,
                intrinsic,
                Xmm::Xmm0,
                Xmm::Xmm1,
                Xmm::Xmm2,
                Xmm::Xmm3,
                Gpr::Rcx,
            )
            .map_err(link)?;
            enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                .map_err(link)?;
            let after = enc.len();
            enc.patch_rel32(done, after).map_err(link)?;
        }
        MathIntrinsic::Clz32 => {
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            math::emit_clz32(
                enc,
                Gpr::Rsi,
                Gpr::Rax,
                Gpr::Rcx,
                Xmm::Xmm0,
                Gpr::R14,
                fallbacks,
            )
            .map_err(link)?;
        }
        MathIntrinsic::Imul => {
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            emit_load_vreg(enc, arg_reg(1), Gpr::Rdi)?;
            math::emit_imul(
                enc,
                Gpr::Rsi,
                Gpr::Rdi,
                Gpr::Rax,
                Gpr::Rdx,
                Gpr::Rcx,
                Xmm::Xmm0,
                Gpr::R14,
                fallbacks,
            )
            .map_err(link)?;
        }
        MathIntrinsic::Min | MathIntrinsic::Max => {
            let is_min = intrinsic == MathIntrinsic::Min;
            match argc {
                0 => math::emit_min_max_zero_args(enc, is_min, Gpr::Rax),
                1 => {
                    emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                    fallbacks.push(
                        enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                            .map_err(link)?,
                    );
                    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                        .map_err(link)?;
                }
                2 => {
                    emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                    emit_load_vreg(enc, arg_reg(1), Gpr::Rdx)?;
                    math::emit_min_max_2_fast(
                        enc,
                        is_min,
                        Gpr::Rsi,
                        Gpr::Rdx,
                        Gpr::Rax,
                        Gpr::Rcx,
                        Gpr::R14,
                        fallbacks,
                    )
                    .map_err(link)?;
                }
                _ => {
                    emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                    fallbacks.push(
                        enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                            .map_err(link)?,
                    );
                    for index in 1..argc {
                        emit_load_vreg(enc, arg_reg(index), Gpr::Rsi)?;
                        fallbacks.push(
                            enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm1, Gpr::R14)
                                .map_err(link)?,
                        );
                        math::emit_min_max_step(enc, is_min, Xmm::Xmm0, Xmm::Xmm1, Gpr::Rcx)
                            .map_err(link)?;
                    }
                    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                        .map_err(link)?;
                }
            }
        }
        MathIntrinsic::Pow => {
            emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
            emit_load_vreg(enc, arg_reg(1), Gpr::Rdi)?;
            if let Some((kind, expected_bits)) = pow_const_exp {
                math::emit_pow_const(
                    enc,
                    kind,
                    expected_bits,
                    Gpr::Rsi,
                    Gpr::Rdi,
                    Gpr::Rax,
                    Gpr::Rcx,
                    Gpr::R14,
                    fallbacks,
                )
                .map_err(link)?;
            } else {
                math::emit_pow(
                    enc,
                    Gpr::Rsi,
                    Gpr::Rdi,
                    Gpr::Rax,
                    Gpr::Rdx,
                    Gpr::Rcx,
                    Gpr::R14,
                    fallbacks,
                )
                .map_err(link)?;
            }
        }
        MathIntrinsic::Hypot => match argc {
            0 => math::emit_hypot_0(enc, Gpr::Rax, Gpr::R14),
            1 => {
                emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                math::emit_hypot_1(enc, Gpr::Rsi, Gpr::Rax, Gpr::Rcx, Gpr::R14, fallbacks)
                    .map_err(link)?;
            }
            2 => {
                emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                emit_load_vreg(enc, arg_reg(1), Gpr::Rdi)?;
                math::emit_hypot_2(
                    enc,
                    Gpr::Rsi,
                    Gpr::Rdi,
                    Gpr::Rax,
                    Gpr::Rdx,
                    Gpr::Rcx,
                    Gpr::R14,
                    fallbacks,
                )
                .map_err(link)?;
            }
            3 => {
                emit_load_vreg(enc, arg_reg(0), Gpr::Rsi)?;
                emit_load_vreg(enc, arg_reg(1), Gpr::Rdi)?;
                emit_load_vreg(enc, arg_reg(2), Gpr::Rdx)?;
                math::emit_hypot_3(
                    enc,
                    Gpr::Rsi,
                    Gpr::Rdi,
                    Gpr::Rdx,
                    Gpr::Rax,
                    Gpr::Rcx,
                    Gpr::R14,
                    fallbacks,
                )
                .map_err(link)?;
            }
            _ => unreachable!("hypot supports_arity enforces argc <= 3"),
        },
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_load_number_to_xmm(
    enc: &mut X86_64Encoder,
    vreg: VirtualRegister,
    gpr: Gpr,
    xmm: Xmm,
    pc: usize,
    reason: SlowExitReason,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
) -> Result<(), CompileError> {
    if let Some(c) = const_number(vreg, constants) {
        enc.movq_i64r(c.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, xmm);
    } else {
        emit_load_vreg(enc, vreg, gpr)?;
        let not_num = enc
            .extract_number_to_xmm(gpr, Gpr::Rcx, xmm, Gpr::R14)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        pending_slows.push(PendingSlow {
            site: not_num,
            pc,
            reason,
        });
    }
    Ok(())
}

/// Lower `op_pow` for the guarded numeric fast path.
///
/// Mirrors `numeric::pow` (`runtime/MathCommon.cpp:operationMathPow`) exactly: constant
/// numeric operands fold at compile time, non-negative integer exponents up to 1000 use
/// repeated squaring in JSC's evaluation order, and exponents of magnitude `0.5` use the
/// square-root special case. Anything else (non-number operands, fractional/negative/huge
/// exponents, `NaN`, infinities) exits to the interpreter at the same pc, which charges the
/// same single instruction and resumes natively after the operation.
fn emit_pow_op(
    enc: &mut X86_64Encoder,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    dst: u32,
    pc: usize,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
) -> Result<(), CompileError> {
    let link = |e: LinkError| CompileError::Refused(RefusalReason::Link(e));
    let lhs_const = const_number(lhs, constants);
    let rhs_const = const_number(rhs, constants);

    // Both operands are compile-time numbers: fold with the interpreter's own routine.
    if let (Some(base), Some(exponent)) = (lhs_const, rhs_const) {
        let value = ValueBits::from_number_purified(crate::numeric::pow(base, exponent));
        enc.decq_r(Gpr::R13);
        enc.movq_i64r(value.raw(), Gpr::Rax);
        emit_store_local(enc, Gpr::Rax, dst)?;
        return Ok(());
    }

    let Some(exponent) = rhs_const else {
        // Dynamic exponent. Accept the two sqrt shapes and exact Int32 exponents in 0..=1000;
        // every other shape falls out to the interpreter at this pc. `NaN` must be tested
        // before each equality compare because unordered compares also set ZF.
        emit_load_number_to_xmm(
            enc,
            lhs,
            Gpr::Rsi,
            Xmm::Xmm0,
            pc,
            SlowExitReason::LhsNotInt32,
            constants,
            pending_slows,
        )?;
        emit_load_number_to_xmm(
            enc,
            rhs,
            Gpr::Rdx,
            Xmm::Xmm1,
            pc,
            SlowExitReason::RhsNotInt32,
            constants,
            pending_slows,
        )?;

        let mut unordered = Vec::new();
        enc.movq_i64r(0.5f64.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm3);
        enc.ucomisd_rr(Xmm::Xmm3, Xmm::Xmm1);
        unordered.push(enc.jp_rel32());
        let positive_half = enc.je_rel32();
        enc.movq_i64r((-0.5f64).to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm3);
        enc.ucomisd_rr(Xmm::Xmm3, Xmm::Xmm1);
        unordered.push(enc.jp_rel32());
        let negative_half = enc.je_rel32();

        let integer_path = enc.len();
        for site in unordered {
            enc.patch_rel32(site, integer_path).map_err(link)?;
        }
        enc.cvttsd2si_rr(Xmm::Xmm1, Gpr::Rax);
        enc.cvtsi2sd_rr(Gpr::Rax, Xmm::Xmm3);
        enc.ucomisd_rr(Xmm::Xmm3, Xmm::Xmm1);
        let fractional = enc.jne_rel32();
        enc.testl_rr(Gpr::Rax, Gpr::Rax);
        let negative = enc.js_rel32();
        enc.cmpl_ir(1000, Gpr::Rax);
        let oversized = enc.ja_rel32();

        enc.movq_i64r(1.0f64.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm2);
        let loop_top = enc.len();
        enc.testl_rr(Gpr::Rax, Gpr::Rax);
        let done = enc.je_rel32();
        enc.movl_i32r(1, Gpr::Rcx);
        enc.testl_rr(Gpr::Rcx, Gpr::Rax);
        let skip_multiply = enc.je_rel32();
        enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm2);
        let multiply_done = enc.len();
        enc.patch_rel32(skip_multiply, multiply_done)
            .map_err(link)?;
        enc.mulsd_rr(Xmm::Xmm0, Xmm::Xmm0);
        enc.shrl_i8r(1, Gpr::Rax);
        let back_edge = enc.jmp_rel32();
        enc.patch_rel32(back_edge, loop_top).map_err(link)?;
        let loop_done = enc.len();
        enc.patch_rel32(done, loop_done).map_err(link)?;
        enc.movq_xmm_gpr(Xmm::Xmm2, Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
        for site in [fractional, negative, oversized] {
            pending_slows.push(PendingSlow {
                site,
                pc,
                reason: SlowExitReason::VmHelper,
            });
        }
        emit_pow_box_store(enc, dst)?;
        let after_integer = enc.jmp_rel32();

        let positive_half_path = enc.len();
        enc.patch_rel32(positive_half, positive_half_path)
            .map_err(link)?;
        emit_pow_half_body(enc, false, dst)?;
        let after_positive_half = enc.jmp_rel32();

        let negative_half_path = enc.len();
        enc.patch_rel32(negative_half, negative_half_path)
            .map_err(link)?;
        emit_pow_half_body(enc, true, dst)?;

        let end = enc.len();
        enc.patch_rel32(after_integer, end).map_err(link)?;
        enc.patch_rel32(after_positive_half, end).map_err(link)?;
        return Ok(());
    };

    if is_integer_pow_exponent(exponent) {
        // Constant non-negative integer exponent: unroll repeated squaring exactly as
        // `numeric::pow` orders it (multiply the result for set bits, square the factor
        // only while higher bits remain).
        emit_load_number_to_xmm(
            enc,
            lhs,
            Gpr::Rsi,
            Xmm::Xmm2,
            pc,
            SlowExitReason::LhsNotInt32,
            constants,
            pending_slows,
        )?;
        enc.movq_i64r(1.0f64.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
        let mut remaining = exponent as u32;
        while remaining != 0 {
            if remaining & 1 == 1 {
                enc.mulsd_rr(Xmm::Xmm2, Xmm::Xmm0);
            }
            remaining >>= 1;
            if remaining != 0 {
                enc.mulsd_rr(Xmm::Xmm2, Xmm::Xmm2);
            }
        }
        enc.decq_r(Gpr::R13);
        enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
            .map_err(link)?;
        emit_store_local(enc, Gpr::Rax, dst)?;
        return Ok(());
    }

    if exponent.abs() == 0.5 {
        emit_load_number_to_xmm(
            enc,
            lhs,
            Gpr::Rsi,
            Xmm::Xmm0,
            pc,
            SlowExitReason::LhsNotInt32,
            constants,
            pending_slows,
        )?;
        emit_pow_half_body(enc, exponent.is_sign_negative(), dst)?;
        return Ok(());
    }

    // Fractional, negative, oversized, NaN or infinite constant exponent: delegate this
    // single operation to the interpreter. It is not a failed speculation, so it does not
    // count towards auto-jettison.
    let site = enc.jmp_rel32();
    pending_slows.push(PendingSlow {
        site,
        pc,
        reason: SlowExitReason::VmHelper,
    });
    Ok(())
}

/// Charge the instruction and write the canonical numeric result held in `Xmm0`.
fn emit_pow_box_store(enc: &mut X86_64Encoder, dst: u32) -> Result<(), CompileError> {
    enc.decq_r(Gpr::R13);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    emit_store_local(enc, Gpr::Rax, dst)
}

/// Emit `numeric::pow(base, ±0.5)` with the base already in `Xmm0`.
///
/// `numeric::pow` uses `base.abs()` for zero and infinite bases, `base.sqrt()` otherwise,
/// then reciprocates for a negative exponent. Unordered compares must not be mistaken for
/// equality, so every compare first routes parity to the square-root path.
fn emit_pow_half_body(
    enc: &mut X86_64Encoder,
    negative: bool,
    dst: u32,
) -> Result<(), CompileError> {
    let link = |e: LinkError| CompileError::Refused(RefusalReason::Link(e));
    let mut ordered = Vec::new();
    enc.movq_i64r(0.0f64.to_bits(), Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
    enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
    ordered.push(enc.jp_rel32());
    let zero = enc.je_rel32();
    enc.movq_i64r(f64::INFINITY.to_bits(), Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
    enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
    ordered.push(enc.jp_rel32());
    let positive_infinity = enc.je_rel32();
    enc.movq_i64r(f64::NEG_INFINITY.to_bits(), Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
    enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
    ordered.push(enc.jp_rel32());
    let negative_infinity = enc.je_rel32();

    let sqrt_path = enc.len();
    for site in ordered {
        enc.patch_rel32(site, sqrt_path).map_err(link)?;
    }
    enc.sqrtsd_rr(Xmm::Xmm0, Xmm::Xmm0);
    let after_sqrt = enc.jmp_rel32();

    let zero_path = enc.len();
    enc.patch_rel32(zero, zero_path).map_err(link)?;
    enc.movq_i64r(0.0f64.to_bits(), Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
    let after_zero = enc.jmp_rel32();

    let infinity_path = enc.len();
    enc.patch_rel32(positive_infinity, infinity_path)
        .map_err(link)?;
    enc.patch_rel32(negative_infinity, infinity_path)
        .map_err(link)?;
    enc.movq_i64r(f64::INFINITY.to_bits(), Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);

    let reciprocal_path = enc.len();
    enc.patch_rel32(after_sqrt, reciprocal_path).map_err(link)?;
    enc.patch_rel32(after_zero, reciprocal_path).map_err(link)?;
    if negative {
        enc.movq_i64r(1.0f64.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
        enc.divsd_rr(Xmm::Xmm0, Xmm::Xmm1);
        enc.movq_xmm_gpr(Xmm::Xmm1, Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
    }
    emit_pow_box_store(enc, dst)
}

/// `numeric::pow` uses repeated squaring for `(0.0..=1000.0).contains(&exponent)` integers.
fn is_integer_pow_exponent(exponent: f64) -> bool {
    exponent.fract() == 0.0 && (0.0..=1000.0).contains(&exponent)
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
    emit_load_number_to_xmm(
        enc,
        lhs,
        Gpr::Rsi,
        Xmm::Xmm0,
        pc,
        SlowExitReason::LhsNotInt32,
        constants,
        pending_slows,
    )?;
    emit_load_number_to_xmm(
        enc,
        rhs,
        Gpr::Rdx,
        Xmm::Xmm1,
        pc,
        SlowExitReason::RhsNotInt32,
        constants,
        pending_slows,
    )?;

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

/// Double addition for `op_add` that routes a non-number `lhs` into the guarded
/// primitive-string concatenation fast path (`"" + s` native, non-empty
/// `StringHandoff`, non-string `rhs` or overflow -> `SlowExit(LhsNotInt32)`).
#[allow(clippy::too_many_arguments)]
fn emit_double_add_with_string_fallback(
    enc: &mut X86_64Encoder,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    dst: u32,
    pc: usize,
    resume_pc: usize,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
    pending_properties: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    let lhs_not_num = if let Some(c) = const_number(lhs, constants) {
        enc.movq_i64r(c.to_bits(), Gpr::Rcx);
        enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm0);
        None
    } else {
        emit_load_vreg(enc, lhs, Gpr::Rsi)?;
        Some(
            enc.extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?,
        )
    };
    emit_load_number_to_xmm(
        enc,
        rhs,
        Gpr::Rdx,
        Xmm::Xmm1,
        pc,
        SlowExitReason::RhsNotInt32,
        constants,
        pending_slows,
    )?;
    enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::Rax, dst)?;

    if let Some(to_str) = lhs_not_num {
        let done = enc.jmp_rel32();
        let str_entry = enc.len();
        enc.patch_rel32(to_str, str_entry)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        emit_string_add_fast_path(
            enc,
            lhs,
            rhs,
            dst,
            pc,
            resume_pc,
            SlowExitReason::LhsNotInt32,
            pending_slows,
            pending_properties,
        )?;
        let after = enc.len();
        enc.patch_rel32(done, after)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_double_compare_value(
    enc: &mut X86_64Encoder,
    cond: DoubleCompareCondition,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    pc: usize,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
) -> Result<(), CompileError> {
    emit_load_number_to_xmm(
        enc,
        lhs,
        Gpr::Rsi,
        Xmm::Xmm0,
        pc,
        SlowExitReason::LhsNotInt32,
        constants,
        pending_slows,
    )?;
    emit_load_number_to_xmm(
        enc,
        rhs,
        Gpr::Rdx,
        Xmm::Xmm1,
        pc,
        SlowExitReason::RhsNotInt32,
        constants,
        pending_slows,
    )?;

    match cond {
        DoubleCompareCondition::Less => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::Above, Gpr::Rax);
        }
        DoubleCompareCondition::LessOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::AboveOrEqual, Gpr::Rax);
        }
        DoubleCompareCondition::Greater => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::Above, Gpr::Rax);
        }
        DoubleCompareCondition::GreaterOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::AboveOrEqual, Gpr::Rax);
        }
        DoubleCompareCondition::NotLess => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::BelowOrEqual, Gpr::Rax);
        }
        DoubleCompareCondition::NotLessOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::Below, Gpr::Rax);
        }
        DoubleCompareCondition::NotGreater => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::BelowOrEqual, Gpr::Rax);
        }
        DoubleCompareCondition::NotGreaterOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::Below, Gpr::Rax);
        }
        DoubleCompareCondition::Equal => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::Equal, Gpr::Rax);
            enc.setcc_r(Condition::NotParity, Gpr::Rcx);
            enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
            enc.movzbl_rr(Gpr::Rcx, Gpr::Rcx);
            enc.andl_rr(Gpr::Rcx, Gpr::Rax);
        }
        DoubleCompareCondition::NotEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::NotEqual, Gpr::Rax);
            enc.setcc_r(Condition::Parity, Gpr::Rcx);
            enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
            enc.movzbl_rr(Gpr::Rcx, Gpr::Rcx);
            enc.orl_rr(Gpr::Rcx, Gpr::Rax);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_double_compare_branch(
    enc: &mut X86_64Encoder,
    cond: DoubleCompareCondition,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    target_bc: usize,
    pc: usize,
    constants: &[RuntimeValue],
    pending_slows: &mut Vec<PendingSlow>,
    pending_jumps: &mut Vec<PendingJump>,
) -> Result<(), CompileError> {
    emit_load_number_to_xmm(
        enc,
        lhs,
        Gpr::Rsi,
        Xmm::Xmm0,
        pc,
        SlowExitReason::LhsNotInt32,
        constants,
        pending_slows,
    )?;
    emit_load_number_to_xmm(
        enc,
        rhs,
        Gpr::Rdx,
        Xmm::Xmm1,
        pc,
        SlowExitReason::RhsNotInt32,
        constants,
        pending_slows,
    )?;

    // Both operands are verified Numbers; charge instruction budget before setting flags.
    enc.decq_r(Gpr::R13);

    match cond {
        DoubleCompareCondition::Less => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            let taken = enc.ja_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::LessOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            let taken = enc.jae_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::Greater => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let taken = enc.ja_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::GreaterOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let taken = enc.jae_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::NotLess => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            let taken = enc.jbe_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::NotLessOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            let taken = enc.jb_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::NotGreater => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let taken = enc.jbe_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::NotGreaterOrEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let taken = enc.jb_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
        }
        DoubleCompareCondition::Equal => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let unordered = enc.jp_rel32();
            let taken = enc.je_rel32();
            pending_jumps.push(PendingJump {
                site: taken,
                target_bc,
            });
            let not_taken = enc.len();
            enc.patch_rel32(unordered, not_taken)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        DoubleCompareCondition::NotEqual => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let unordered = enc.jp_rel32();
            let neq = enc.jne_rel32();
            pending_jumps.push(PendingJump {
                site: unordered,
                target_bc,
            });
            pending_jumps.push(PendingJump {
                site: neq,
                target_bc,
            });
        }
    }
    Ok(())
}

/// A numeric constant known either from the pool or from straight-line propagation.
fn known_number(
    vreg: VirtualRegister,
    constants: &[RuntimeValue],
    known: &HashMap<u32, ValueBits>,
) -> Option<ValueBits> {
    match vreg {
        VirtualRegister::Constant(index) => constants
            .get(index as usize)
            .and_then(RuntimeValue::as_scalar)
            .filter(|bits| bits.is_number()),
        VirtualRegister::Local(index) => known.get(&index).copied(),
        VirtualRegister::Argument(_) => None,
    }
}

/// Record (or clear) the destination of a guarded scalar binary op after its
/// native path has been emitted. The emitted code is unchanged; only later
/// constant-exponent and lookup decisions observe the folded value.
fn record_binary_constant(
    op: &str,
    dst: u32,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    constants: &[RuntimeValue],
    known: &mut HashMap<u32, ValueBits>,
) {
    let folded = known_number(lhs, constants, known)
        .zip(known_number(rhs, constants, known))
        .and_then(|(lhs, rhs)| {
            let lhs = lhs.as_number()?;
            let rhs = rhs.as_number()?;
            let value = match op {
                "op_add" => lhs + rhs,
                "op_sub" => lhs - rhs,
                "op_mul" => lhs * rhs,
                "op_div" => lhs / rhs,
                _ => return None,
            };
            Some(ValueBits::from_number_purified(value))
        });
    match folded {
        Some(bits) => {
            known.insert(dst, bits);
        }
        None => {
            known.remove(&dst);
        }
    }
}

/// Record (or clear) the destination of a guarded scalar unary op. Identity
/// conversion and increment/decrement results are exact for every known number.
fn record_unary_constant(
    op: &str,
    dst: u32,
    src: VirtualRegister,
    constants: &[RuntimeValue],
    known: &mut HashMap<u32, ValueBits>,
) {
    let folded = known_number(src, constants, known).and_then(|bits| match op {
        "op_to_number" | "op_to_numeric" => Some(bits),
        "op_negate" => Some(ValueBits::from_number_purified(-bits.as_number()?)),
        "op_inc" => Some(ValueBits::from_number_purified(bits.as_number()? + 1.0)),
        "op_dec" => Some(ValueBits::from_number_purified(bits.as_number()? - 1.0)),
        _ => None,
    });
    match folded {
        Some(bits) => {
            known.insert(dst, bits);
        }
        None => {
            known.remove(&dst);
        }
    }
}

/// Fold a Math call whose arguments are all compile-time numeric constants.
/// The result is only a downstream hint (constant exponents re-check the
/// runtime word), so an inexact reference cannot change observable behavior.
fn fold_math_call_constant(
    intrinsic: MathIntrinsic,
    argc: usize,
    end: usize,
    constants: &[RuntimeValue],
    known: &HashMap<u32, ValueBits>,
) -> Option<ValueBits> {
    let mut values = Vec::with_capacity(argc);
    for index in 0..argc {
        let reg = VirtualRegister::Local((end - 1 - index) as u32);
        values.push(known_number(reg, constants, known)?.as_number()?);
    }
    Some(ValueBits::from_number_purified(
        intrinsic.apply_slice(&values),
    ))
}

fn const_int32(vreg: VirtualRegister, constants: &[RuntimeValue]) -> Option<i32> {
    let index = vreg.constant_index()?;
    constants
        .get(index as usize)
        .and_then(RuntimeValue::as_scalar)
        .and_then(ValueBits::as_i32)
}

/// Locate a flat string constant equal to `name` for native `typeof` results.
fn typeof_constant_index(constants: &[RuntimeValue], name: &str) -> Option<u32> {
    let expected: Vec<u16> = name.encode_utf16().collect();
    constants.iter().enumerate().find_map(|(index, value)| {
        // `try_string_units` stringifies scalars too, so `VALUE_UNDEFINED` would otherwise
        // match "undefined". Only an actual string constant can hold a `typeof` result.
        if !value.is_string_like() {
            return None;
        }
        let units = value.try_string_units(64).ok()?;
        if units.as_ref() != expected.as_slice() {
            return None;
        }
        u32::try_from(index).ok()
    })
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
        Condition::Below => Condition::Above,
        Condition::BelowOrEqual => Condition::AboveOrEqual,
        Condition::Above => Condition::Below,
        Condition::AboveOrEqual => Condition::BelowOrEqual,
        other => other,
    }
}

fn eval_double_cond(cond: DoubleCompareCondition, lhs: f64, rhs: f64) -> bool {
    match cond {
        DoubleCompareCondition::Less => lhs < rhs,
        DoubleCompareCondition::LessOrEqual => lhs <= rhs,
        DoubleCompareCondition::Greater => lhs > rhs,
        DoubleCompareCondition::GreaterOrEqual => lhs >= rhs,
        DoubleCompareCondition::NotLess => lhs >= rhs || lhs.is_nan() || rhs.is_nan(),
        DoubleCompareCondition::NotLessOrEqual => lhs > rhs || lhs.is_nan() || rhs.is_nan(),
        DoubleCompareCondition::NotGreater => lhs <= rhs || lhs.is_nan() || rhs.is_nan(),
        DoubleCompareCondition::NotGreaterOrEqual => lhs < rhs || lhs.is_nan() || rhs.is_nan(),
        DoubleCompareCondition::Equal => lhs == rhs,
        DoubleCompareCondition::NotEqual => lhs != rhs,
    }
}

/// A profile-derived primary path for an arithmetic opcode. Profiles only guide
/// which fast path is emitted first; any guard miss still hands the exact
/// pre-instruction state to the interpreter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileHint {
    /// Both operands were observed only as non-Int32 doubles.
    Double,
    /// Both operands were observed only as non-numbers.
    NonNumber,
}

fn arithmetic_profile_hint(
    inst: Instruction<'_>,
    sites: &[crate::interpreter::BinaryArithProfile],
) -> Option<ProfileHint> {
    let Some(Value::Unsigned(index)) = inst.operands().nth(3).map(|op| op.value) else {
        return None;
    };
    let site = sites.get(index as usize)?;
    let profile = BinaryArithProfile::from_bits(site.bits())?;
    let (lhs, rhs) = (profile.lhs_observed_type(), profile.rhs_observed_type());
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    if lhs.is_only_number() && rhs.is_only_number() {
        Some(ProfileHint::Double)
    } else if lhs.is_only_non_number() && rhs.is_only_non_number() {
        Some(ProfileHint::NonNumber)
    } else {
        None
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

fn comparison_double_condition(name: &str) -> DoubleCompareCondition {
    match name {
        "op_less" => DoubleCompareCondition::Less,
        "op_lesseq" => DoubleCompareCondition::LessOrEqual,
        "op_greater" => DoubleCompareCondition::Greater,
        "op_greatereq" => DoubleCompareCondition::GreaterOrEqual,
        "op_eq" | "op_stricteq" => DoubleCompareCondition::Equal,
        "op_neq" | "op_nstricteq" => DoubleCompareCondition::NotEqual,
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

fn fused_jump_double_condition(name: &str) -> DoubleCompareCondition {
    match name {
        "op_jless" => DoubleCompareCondition::Less,
        "op_jlesseq" => DoubleCompareCondition::LessOrEqual,
        "op_jgreater" => DoubleCompareCondition::Greater,
        "op_jgreatereq" => DoubleCompareCondition::GreaterOrEqual,
        "op_jnless" => DoubleCompareCondition::NotLess,
        "op_jnlesseq" => DoubleCompareCondition::NotLessOrEqual,
        "op_jngreater" => DoubleCompareCondition::NotGreater,
        "op_jngreatereq" => DoubleCompareCondition::NotGreaterOrEqual,
        "op_jeq" | "op_jstricteq" => DoubleCompareCondition::Equal,
        "op_jneq" | "op_jnstricteq" => DoubleCompareCondition::NotEqual,
        _ => unreachable!(),
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use crate::bytecode::FIRST_CONSTANT_REGISTER;
    use crate::emitter::{Emitter, opcode_id};

    fn compile_fused_branch_block(
        op_name: &str,
        lhs_reg: i32,
        rhs_reg: i32,
        constants: &[RuntimeValue],
        parameters: usize,
    ) -> (CompiledBaselineBlock, usize) {
        let mut emitter = Emitter::new();
        let taken = emitter.new_label();
        emitter.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
        let branch_pc = emitter.position();
        emitter
            .branch(
                opcode_id(op_name).unwrap(),
                &[Value::Register(lhs_reg), Value::Register(rhs_reg)],
                taken,
            )
            .unwrap();
        // Constant index 0 = 0 (not taken), constant index 1 = 1 (taken).
        emitter
            .emit(
                opcode_id("op_ret").unwrap(),
                &[Value::Register(FIRST_CONSTANT_REGISTER)],
            )
            .unwrap();
        emitter.bind(taken).unwrap();
        emitter
            .emit(
                opcode_id("op_ret").unwrap(),
                &[Value::Register(FIRST_CONSTANT_REGISTER + 1)],
            )
            .unwrap();
        let code = emitter.finish().unwrap();
        let view = BlockView::new(&code, constants, 1, parameters, &[]);
        let compiled = compile_validated_block(
            None,
            false,
            Some(0),
            view,
            None,
            false,
            CpuFeatures::detect(),
        )
        .unwrap();
        (compiled, branch_pc)
    }

    #[test]
    fn scratch_reuses_capacity_without_holding_cells_after_an_exit() {
        let scalar = RuntimeValue::Scalar(ValueBits::from_i32(1));
        let constants = [scalar.clone(), scalar.clone()];
        let (block, _) = compile_fused_branch_block(
            "op_jless",
            FIRST_ARGUMENT_REGISTER,
            FIRST_ARGUMENT_REGISTER + 1,
            &constants,
            2,
        );
        let mut scratch = FrameScratch::default();
        let mut locals = [RuntimeValue::text("local")];
        let mut args = build_argument_frame(2, &[RuntimeValue::text("arg"), scalar.clone()]);
        let mut capacity = None;
        for budget in [20, 0, 9] {
            block
                .execute_with_scratch(
                    EntryKind::FunctionEntry,
                    &mut locals,
                    &args,
                    budget,
                    &mut scratch,
                    None,
                    0,
                )
                .unwrap();
            assert!(scratch.non_scalars.is_empty() && scratch.words.is_empty());
            let current = (scratch.words.capacity(), scratch.non_scalars.capacity());
            assert!(current.0 > 0 && current.1 > 0);
            assert_eq!(*capacity.get_or_insert(current), current);
        }
        *args.last_mut().unwrap() = RuntimeValue::Scalar(ValueBits::from_raw(16));
        assert!(matches!(
            block.execute_with_scratch(
                EntryKind::FunctionEntry,
                &mut locals,
                &args,
                9,
                &mut scratch,
                None,
                0
            ),
            Err(ExecError::InvalidScalarBits(16))
        ));
        assert!(scratch.non_scalars.is_empty() && scratch.words.is_empty());
        scratch.words.reserve(65536);
        scratch.recycle();
        assert_eq!(scratch.words.capacity(), 0);
    }

    #[test]
    fn fused_numeric_branches_match_ieee754_across_all_twelve_opcodes_and_operands() {
        let num = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
        let values = [
            f64::NEG_INFINITY,
            -2_147_483_649.0,
            f64::from(i32::MIN),
            -1.5,
            -1.0,
            -0.0,
            0.0,
            1.0,
            1.5,
            f64::from(i32::MAX),
            2_147_483_648.0,
            f64::INFINITY,
            f64::NAN,
        ];
        // Constants: [0, 1, Int32(0), Double(1.5), Double(-0.0), Double(NaN), Undefined]
        let constants = [
            num(0.0),
            num(1.0),
            RuntimeValue::Scalar(ValueBits::from_i32(0)),
            num(1.5),
            num(-0.0),
            RuntimeValue::Scalar(ValueBits::nan()),
            RuntimeValue::Scalar(ValueBits::UNDEFINED),
        ];
        let arg0 = FIRST_ARGUMENT_REGISTER;
        let arg1 = FIRST_ARGUMENT_REGISTER + 1;
        let c_int0 = FIRST_CONSTANT_REGISTER + 2;
        let c_dbl15 = FIRST_CONSTANT_REGISTER + 3;
        let c_neg0 = FIRST_CONSTANT_REGISTER + 4;
        let c_nan = FIRST_CONSTANT_REGISTER + 5;
        let c_undef = FIRST_CONSTANT_REGISTER + 6;

        let opcodes = [
            "op_jless",
            "op_jlesseq",
            "op_jgreater",
            "op_jgreatereq",
            "op_jnless",
            "op_jnlesseq",
            "op_jngreater",
            "op_jngreatereq",
            "op_jeq",
            "op_jneq",
            "op_jstricteq",
            "op_jnstricteq",
        ];

        for op in opcodes {
            let cond = fused_jump_double_condition(op);

            // 1. Variable-variable full 13x13 matrix + exact budget check.
            let (vv, branch_pc) = compile_fused_branch_block(op, arg0, arg1, &constants, 2);
            for a in values {
                for b in values {
                    let expected = i32::from(eval_double_cond(cond, a, b));
                    let NativeExecution::Return {
                        value,
                        remaining_budget,
                    } = vv.execute_entry(&[num(a), num(b)], 10).unwrap()
                    else {
                        panic!("unexpected exit for {op} ({a}, {b})");
                    };
                    assert_eq!(
                        value,
                        RuntimeValue::Scalar(ValueBits::from_i32(expected)),
                        "{op} var-var failed for ({a}, {b})"
                    );
                    // op_enter + branch + op_ret = 3 instructions.
                    assert_eq!(remaining_budget, 7, "{op} budget mismatch for ({a}, {b})");
                }
            }

            // Budget exhaustion right before the fused branch (budget = 1 -> op_enter runs,
            // branch hits BudgetExceeded at exact branch_pc).
            assert_eq!(
                vv.execute_entry(&[num(1.5), num(f64::NAN)], 1).unwrap(),
                NativeExecution::BudgetExceeded { pc: branch_pc }
            );

            // Non-number slow exit must preserve exact branch_pc and untouched budget (9).
            let str_cell = RuntimeValue::String(std::sync::Arc::from(
                "1.5".encode_utf16().collect::<Vec<u16>>(),
            ));
            let NativeExecution::SlowExit {
                pc,
                reason,
                remaining_budget,
            } = vv.execute_entry(&[num(1.5), str_cell], 10).unwrap()
            else {
                panic!("expected slow exit for {op} with string rhs");
            };
            assert_eq!(pc, branch_pc);
            assert_eq!(reason, SlowExitReason::RhsNotInt32);
            assert_eq!(remaining_budget, 9);

            // 2. Variable vs constant Int32(0) and constant Int32(0) vs variable.
            let (v_ci, _) = compile_fused_branch_block(op, arg0, c_int0, &constants, 1);
            let (ci_v, _) = compile_fused_branch_block(op, c_int0, arg0, &constants, 1);
            // 3. Variable vs constant Double(1.5) and constant Double(1.5) vs variable.
            let (v_cd, _) = compile_fused_branch_block(op, arg0, c_dbl15, &constants, 1);
            let (cd_v, _) = compile_fused_branch_block(op, c_dbl15, arg0, &constants, 1);
            // 4. Variable vs constant NaN.
            let (v_nan, _) = compile_fused_branch_block(op, arg0, c_nan, &constants, 1);

            for a in values {
                for (compiled, lhs, rhs, label) in [
                    (&v_ci, a, 0.0, "var-cint"),
                    (&ci_v, 0.0, a, "cint-var"),
                    (&v_cd, a, 1.5, "var-cdbl"),
                    (&cd_v, 1.5, a, "cdbl-var"),
                    (&v_nan, a, f64::NAN, "var-cnan"),
                ] {
                    let expected = i32::from(eval_double_cond(cond, lhs, rhs));
                    let NativeExecution::Return {
                        value,
                        remaining_budget,
                    } = compiled.execute_entry(&[num(a)], 10).unwrap()
                    else {
                        panic!("unexpected exit for {op} {label} with {a}");
                    };
                    assert_eq!(
                        value,
                        RuntimeValue::Scalar(ValueBits::from_i32(expected)),
                        "{op} {label} failed for ({lhs}, {rhs})"
                    );
                    assert_eq!(remaining_budget, 7);
                }
            }

            // 5. Constant-folded numeric pairs: (-0.0, 0) and (NaN, NaN).
            let (cf_zero, _) = compile_fused_branch_block(op, c_neg0, c_int0, &constants, 0);
            let NativeExecution::Return {
                value,
                remaining_budget,
            } = cf_zero.execute_entry(&[], 10).unwrap()
            else {
                panic!("unexpected exit for {op} const-fold -0.0 vs 0");
            };
            assert_eq!(
                value,
                RuntimeValue::Scalar(ValueBits::from_i32(i32::from(eval_double_cond(
                    cond, -0.0, 0.0
                ))))
            );
            assert_eq!(remaining_budget, 7);

            let (cf_nan, _) = compile_fused_branch_block(op, c_nan, c_nan, &constants, 0);
            let NativeExecution::Return { value, .. } = cf_nan.execute_entry(&[], 10).unwrap()
            else {
                panic!("unexpected exit for {op} const-fold NaN vs NaN");
            };
            assert_eq!(
                value,
                RuntimeValue::Scalar(ValueBits::from_i32(i32::from(eval_double_cond(
                    cond,
                    f64::NAN,
                    f64::NAN
                ))))
            );

            // 6. Strict equality with misc immediates vs doubles runs natively with zero slow exits.
            if matches!(op, "op_jstricteq" | "op_jnstricteq") {
                let expected_neq = i32::from(op == "op_jnstricteq");
                let (cd_u, _) = compile_fused_branch_block(op, arg0, c_dbl15, &constants, 1);
                let NativeExecution::Return { value, .. } = cd_u
                    .execute_entry(&[RuntimeValue::Scalar(ValueBits::UNDEFINED)], 10)
                    .unwrap()
                else {
                    panic!("expected native return for {op} undefined vs 1.5");
                };
                assert_eq!(
                    value,
                    RuntimeValue::Scalar(ValueBits::from_i32(expected_neq))
                );

                let (u_var, _) = compile_fused_branch_block(op, c_undef, arg0, &constants, 1);
                let NativeExecution::Return { value, .. } =
                    u_var.execute_entry(&[num(f64::NAN)], 10).unwrap()
                else {
                    panic!("expected native return for {op} undefined vs NaN");
                };
                assert_eq!(
                    value,
                    RuntimeValue::Scalar(ValueBits::from_i32(expected_neq))
                );
            }
        }
    }

    #[test]
    fn op_get_by_id_and_op_put_by_id_handoff_and_continuation_execute_natively() {
        let key_x = RuntimeValue::String(std::sync::Arc::from(
            "x".encode_utf16().collect::<Vec<u16>>(),
        ));
        let constants = [key_x, RuntimeValue::Scalar(ValueBits::from_i32(10))];
        let mut emitter = Emitter::new();
        emitter.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
        let get_pc = emitter.position();
        // loc0 = arg0.x (op_get_by_id dst=-1, base=arg0, prop=0, profile=0, meta=0)
        emitter
            .emit(
                opcode_id("op_get_by_id").unwrap(),
                &[
                    Value::Register(-1),
                    Value::Register(FIRST_ARGUMENT_REGISTER),
                    Value::Unsigned(0),
                    Value::Unsigned(0),
                ],
            )
            .unwrap();
        let after_get = emitter.position();
        // loc1 = loc0 + 10
        emitter
            .emit(
                opcode_id("op_add").unwrap(),
                &[
                    Value::Register(-2),
                    Value::Register(-1),
                    Value::Register(FIRST_CONSTANT_REGISTER + 1),
                    Value::Unsigned(0),
                    Value::OperandTypes {
                        first: 0x7e,
                        second: 0x7e,
                    },
                ],
            )
            .unwrap();
        let put_pc = emitter.position();
        // arg0.x = loc1 (strict op_put_by_id base=arg0, prop=0, val=-2, flags={direct:false,strict:true})
        emitter
            .emit(
                opcode_id("op_put_by_id").unwrap(),
                &[
                    Value::Register(FIRST_ARGUMENT_REGISTER),
                    Value::Unsigned(0),
                    Value::Register(-2),
                    Value::PutByIdFlags {
                        direct: false,
                        strict: true,
                    },
                ],
            )
            .unwrap();
        let after_put = emitter.position();
        emitter
            .emit(opcode_id("op_ret").unwrap(), &[Value::Register(-2)])
            .unwrap();

        let code = emitter.finish().unwrap();
        let view = BlockView::new(&code, &constants, 2, 1, &[]);
        let compiled = compile_validated_block(
            None,
            false,
            Some(0),
            view,
            None,
            false,
            CpuFeatures::detect(),
        )
        .unwrap();
        assert_eq!(
            compiled.property_resume_offsets(),
            vec![after_get, after_put]
        );
        assert!(compiled.has_property_resume_offset(after_get));
        assert!(compiled.has_property_resume_offset(after_put));
        assert_eq!(
            compiled.property_site(get_pc).unwrap().kind,
            PropertyAccessKind::GetById
        );
        assert_eq!(
            compiled.property_site(put_pc).unwrap().kind,
            PropertyAccessKind::PutById
        );
        assert!(compiled.property_site(put_pc).unwrap().strict);
        assert!(!compiled.property_site(put_pc).unwrap().direct);

        let args = [RuntimeValue::Scalar(ValueBits::from_i32(0))];
        let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); 2];

        // Exact pre-get budget check (budget=1 runs op_enter, stops before op_get_by_id).
        assert_eq!(
            compiled.execute_entry(&args, 1).unwrap(),
            NativeExecution::BudgetExceeded { pc: get_pc }
        );

        let NativeExecution::PropertyHandoff {
            pc,
            resume_pc,
            kind,
            remaining_budget: b1,
        } = compiled
            .execute_entry_with_locals(&mut locals, &args, 20)
            .unwrap()
        else {
            panic!("expected GetById PropertyHandoff");
        };
        assert_eq!(
            (pc, resume_pc, kind, b1),
            (get_pc, after_get, PropertyAccessKind::GetById, 19)
        );

        // Invalid continuation offsets are rejected cleanly.
        assert_eq!(
            compiled
                .execute_property_resume_with_locals(0, &mut locals, &args, 20)
                .unwrap_err(),
            ExecError::MissingPropertyResumeEntry(0)
        );
        assert_eq!(
            compiled
                .execute_property_resume_with_locals(get_pc, &mut locals, &args, 20)
                .unwrap_err(),
            ExecError::MissingPropertyResumeEntry(get_pc)
        );

        // Simulate VM returning 32 into loc0 and charging 1 instruction for op_get_by_id.
        locals[0] = RuntimeValue::Scalar(ValueBits::from_i32(32));
        let NativeExecution::PropertyHandoff {
            pc,
            resume_pc,
            kind,
            remaining_budget: b2,
        } = compiled
            .execute_property_resume_with_locals(after_get, &mut locals, &args, b1 - 1)
            .unwrap()
        else {
            panic!("expected PutById PropertyHandoff");
        };
        assert_eq!(
            (pc, resume_pc, kind),
            (put_pc, after_put, PropertyAccessKind::PutById)
        );
        assert_eq!(b2, b1 - 2); // charged 1 for op_get_by_id + 1 for op_add
        assert_eq!(locals[1], RuntimeValue::Scalar(ValueBits::from_i32(42)));

        // Simulate VM charging 1 instruction for op_put_by_id and resuming continuation -> op_ret 42.
        let NativeExecution::Return {
            value,
            remaining_budget: b3,
        } = compiled
            .execute_property_resume_with_locals(after_put, &mut locals, &args, b2 - 1)
            .unwrap()
        else {
            panic!("expected Return after PutById continuation");
        };
        assert_eq!(value, RuntimeValue::Scalar(ValueBits::from_i32(42)));
        assert_eq!(b3, b2 - 2); // charged 1 for op_put_by_id + 1 for op_ret
    }

    #[test]
    fn loop_predicates_and_to_this_preserve_semantics_slow_exits_and_budgets() {
        let arg0 = FIRST_ARGUMENT_REGISTER;
        let scalars = [
            RuntimeValue::Scalar(ValueBits::from_i32(0)),
            RuntimeValue::Scalar(ValueBits::from_i32(-7)),
            RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
            RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
            RuntimeValue::Scalar(ValueBits::nan()),
            RuntimeValue::Scalar(ValueBits::from_bool(false)),
            RuntimeValue::Scalar(ValueBits::from_bool(true)),
            RuntimeValue::Scalar(ValueBits::NULL),
            RuntimeValue::Scalar(ValueBits::UNDEFINED),
        ];
        let str_cell = RuntimeValue::String(std::sync::Arc::from(
            "abc".encode_utf16().collect::<Vec<u16>>(),
        ));

        for op in [
            "op_is_object",
            "op_is_callable",
            "op_is_number",
            "op_is_boolean",
        ] {
            let mut emitter = Emitter::new();
            emitter.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
            let pred_pc = emitter.position();
            emitter
                .emit(
                    opcode_id(op).unwrap(),
                    &[Value::Register(-1), Value::Register(arg0)],
                )
                .unwrap();
            emitter
                .emit(opcode_id("op_ret").unwrap(), &[Value::Register(-1)])
                .unwrap();
            let code = emitter.finish().unwrap();
            let view = BlockView::new(&code, &[], 1, 1, &[]);
            let compiled = compile_validated_block(
                None,
                false,
                Some(0),
                view,
                None,
                false,
                CpuFeatures::detect(),
            )
            .unwrap();

            assert_eq!(
                compiled
                    .execute_entry(std::slice::from_ref(&scalars[0]), 1)
                    .unwrap(),
                NativeExecution::BudgetExceeded { pc: pred_pc }
            );

            for val in &scalars {
                let expected = match op {
                    "op_is_object" | "op_is_callable" => false,
                    "op_is_number" => val.as_scalar().is_some_and(ValueBits::is_number),
                    "op_is_boolean" => val.as_scalar().is_some_and(ValueBits::is_boolean),
                    _ => unreachable!(),
                };
                let NativeExecution::Return {
                    value,
                    remaining_budget,
                } = compiled
                    .execute_entry(std::slice::from_ref(val), 10)
                    .unwrap()
                else {
                    panic!("expected native return for {op} on {val:?}");
                };
                assert_eq!(
                    value,
                    RuntimeValue::Scalar(ValueBits::from_bool(expected)),
                    "{op} mismatch on {val:?}"
                );
                assert_eq!(remaining_budget, 7);
            }

            let res = compiled
                .execute_entry(std::slice::from_ref(&str_cell), 10)
                .unwrap();
            match op {
                "op_is_object" | "op_is_callable" => {
                    assert_eq!(
                        res,
                        NativeExecution::SlowExit {
                            pc: pred_pc,
                            reason: SlowExitReason::NonScalarPredicate,
                            remaining_budget: 9,
                        }
                    );
                }
                "op_is_number" | "op_is_boolean" => {
                    assert_eq!(
                        res,
                        NativeExecution::Return {
                            value: RuntimeValue::Scalar(ValueBits::from_bool(false)),
                            remaining_budget: 7,
                        }
                    );
                }
                _ => unreachable!(),
            }
        }

        // Strict `op_to_this` (mode = 0) charges 1 instruction and returns `arg0`.
        let mut strict_em = Emitter::new();
        strict_em.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
        let strict_pc = strict_em.position();
        strict_em
            .emit(
                opcode_id("op_to_this").unwrap(),
                &[
                    Value::Register(arg0),
                    Value::Unsigned(0),
                    Value::Unsigned(0),
                ],
            )
            .unwrap();
        strict_em
            .emit(opcode_id("op_ret").unwrap(), &[Value::Register(arg0)])
            .unwrap();
        let strict_code = strict_em.finish().unwrap();
        let strict_compiled = compile_validated_block(
            None,
            false,
            Some(0),
            BlockView::new(&strict_code, &[], 1, 1, &[]),
            None,
            false,
            CpuFeatures::detect(),
        )
        .unwrap();
        assert_eq!(
            strict_compiled
                .execute_entry(&[RuntimeValue::Scalar(ValueBits::from_i32(42))], 1)
                .unwrap(),
            NativeExecution::BudgetExceeded { pc: strict_pc }
        );
        assert_eq!(
            strict_compiled
                .execute_entry(&[RuntimeValue::Scalar(ValueBits::from_i32(42))], 10)
                .unwrap(),
            NativeExecution::Return {
                value: RuntimeValue::Scalar(ValueBits::from_i32(42)),
                remaining_budget: 7,
            }
        );

        // Sloppy `op_to_this` (mode = 1) slow-exits at exact PC without decrementing budget.
        let mut sloppy_em = Emitter::new();
        sloppy_em.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
        let sloppy_pc = sloppy_em.position();
        sloppy_em
            .emit(
                opcode_id("op_to_this").unwrap(),
                &[
                    Value::Register(arg0),
                    Value::Unsigned(1),
                    Value::Unsigned(0),
                ],
            )
            .unwrap();
        sloppy_em
            .emit(opcode_id("op_ret").unwrap(), &[Value::Register(arg0)])
            .unwrap();
        let sloppy_code = sloppy_em.finish().unwrap();
        let sloppy_compiled = compile_validated_block(
            None,
            false,
            Some(0),
            BlockView::new(&sloppy_code, &[], 1, 1, &[]),
            None,
            false,
            CpuFeatures::detect(),
        )
        .unwrap();
        assert_eq!(
            sloppy_compiled
                .execute_entry(&[RuntimeValue::Scalar(ValueBits::UNDEFINED)], 10)
                .unwrap(),
            NativeExecution::SlowExit {
                pc: sloppy_pc,
                reason: SlowExitReason::DirectSlowCall,
                remaining_budget: 9,
            }
        );
    }

    #[test]
    fn unsigned_below_and_jbelow_constant_specializations_and_guards() {
        let constants = [
            RuntimeValue::Scalar(ValueBits::from_i32(0)),
            RuntimeValue::Scalar(ValueBits::from_i32(1)),
            RuntimeValue::Scalar(ValueBits::from_i32(5)),
            RuntimeValue::Scalar(ValueBits::from_i32(10)),
        ];
        let arg0 = FIRST_ARGUMENT_REGISTER;
        let arg1 = FIRST_ARGUMENT_REGISTER + 1;
        let c5 = FIRST_CONSTANT_REGISTER + 2;
        let c10 = FIRST_CONSTANT_REGISTER + 3;

        for (op, is_eq) in [("op_below", false), ("op_beloweq", true)] {
            for (lhs_reg, rhs_reg, params, pairs) in [
                (
                    arg0,
                    arg1,
                    2,
                    vec![(0, 5, true), (5, 5, is_eq), (6, 5, false)],
                ),
                (
                    arg0,
                    c5,
                    1,
                    vec![(0, 5, true), (5, 5, is_eq), (6, 5, false)],
                ),
                (
                    c5,
                    arg0,
                    1,
                    vec![(5, 0, false), (5, 5, is_eq), (5, 6, true)],
                ),
                (c5, c10, 0, vec![(5, 10, true)]),
                (c10, c5, 0, vec![(10, 5, false)]),
            ] {
                let mut em = Emitter::new();
                em.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
                let cmp_pc = em.position();
                em.emit(
                    opcode_id(op).unwrap(),
                    &[
                        Value::Register(-1),
                        Value::Register(lhs_reg),
                        Value::Register(rhs_reg),
                    ],
                )
                .unwrap();
                em.emit(opcode_id("op_ret").unwrap(), &[Value::Register(-1)])
                    .unwrap();
                let code = em.finish().unwrap();
                let compiled = compile_validated_block(
                    None,
                    false,
                    Some(0),
                    BlockView::new(&code, &constants, 1, params, &[]),
                    None,
                    false,
                    CpuFeatures::detect(),
                )
                .unwrap();

                for (a, b, expected) in pairs {
                    let args: Vec<RuntimeValue> = match params {
                        0 => vec![],
                        1 if lhs_reg == arg0 => vec![RuntimeValue::Scalar(ValueBits::from_i32(a))],
                        1 => vec![RuntimeValue::Scalar(ValueBits::from_i32(b))],
                        _ => vec![
                            RuntimeValue::Scalar(ValueBits::from_i32(a)),
                            RuntimeValue::Scalar(ValueBits::from_i32(b)),
                        ],
                    };
                    assert_eq!(
                        compiled.execute_entry(&args, 10).unwrap(),
                        NativeExecution::Return {
                            value: RuntimeValue::Scalar(ValueBits::from_bool(expected)),
                            remaining_budget: 7,
                        },
                        "{op} ({a}, {b}) failed"
                    );
                }

                if params == 1 {
                    let neg = RuntimeValue::Scalar(ValueBits::from_i32(-1));
                    assert_eq!(
                        compiled.execute_entry(&[neg], 10).unwrap(),
                        NativeExecution::SlowExit {
                            pc: cmp_pc,
                            reason: SlowExitReason::Int32Overflow,
                            remaining_budget: 9,
                        }
                    );
                    let dbl = RuntimeValue::Scalar(ValueBits::from_number_purified(2.5));
                    let expected_reason = if lhs_reg == arg0 {
                        SlowExitReason::LhsNotInt32
                    } else {
                        SlowExitReason::RhsNotInt32
                    };
                    assert_eq!(
                        compiled.execute_entry(&[dbl], 10).unwrap(),
                        NativeExecution::SlowExit {
                            pc: cmp_pc,
                            reason: expected_reason,
                            remaining_budget: 9,
                        }
                    );
                }
            }
        }

        for (op, is_eq) in [("op_jbelow", false), ("op_jbeloweq", true)] {
            for (lhs_reg, rhs_reg, params, pairs) in [
                (
                    arg0,
                    c5,
                    1,
                    vec![(0, 5, 1), (5, 5, i32::from(is_eq)), (9, 5, 0)],
                ),
                (
                    c5,
                    arg0,
                    1,
                    vec![(5, 0, 0), (5, 5, i32::from(is_eq)), (5, 9, 1)],
                ),
                (c5, c10, 0, vec![(5, 10, 1)]),
                (c10, c5, 0, vec![(10, 5, 0)]),
            ] {
                let (compiled, branch_pc) =
                    compile_fused_branch_block(op, lhs_reg, rhs_reg, &constants, params);
                for (a, b, expected) in pairs {
                    let args: Vec<RuntimeValue> = match params {
                        0 => vec![],
                        1 if lhs_reg == arg0 => vec![RuntimeValue::Scalar(ValueBits::from_i32(a))],
                        _ => vec![RuntimeValue::Scalar(ValueBits::from_i32(b))],
                    };
                    assert_eq!(
                        compiled.execute_entry(&args, 10).unwrap(),
                        NativeExecution::Return {
                            value: RuntimeValue::Scalar(ValueBits::from_i32(expected)),
                            remaining_budget: 7,
                        },
                        "{op} ({a}, {b}) failed"
                    );
                }
                if params == 1 {
                    assert_eq!(
                        compiled
                            .execute_entry(&[RuntimeValue::Scalar(ValueBits::from_i32(-3))], 10)
                            .unwrap(),
                        NativeExecution::SlowExit {
                            pc: branch_pc,
                            reason: SlowExitReason::Int32Overflow,
                            remaining_budget: 9,
                        }
                    );
                }
            }
        }
    }

    fn compile_intrinsic_fn(source: &str, index: usize) -> CompiledBaselineBlock {
        let units: Vec<u16> = source.encode_utf16().collect();
        let script =
            crate::compiler::compile_with_shell(&units, false).expect("compile non-shell script");
        compile_script_function(&script, index).expect("compile intrinsic function")
    }

    #[test]
    fn inlined_unary_math_matches_reference_bits_and_never_hands_off() {
        let source = "
            function msqrt(x) { return Math.sqrt(x); }
            function mabs(x) { return Math.abs(x); }
            function mfround(x) { return Math.fround(x); }
        ";
        let scalar = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
        type Case = (&'static str, usize, fn(f64) -> f64);
        let cases: [Case; 3] = [
            ("msqrt", 0, |x| x.sqrt()),
            ("mabs", 1, |x| x.abs()),
            ("mfround", 2, |x| f64::from(x as f32)),
        ];
        let values = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -0.5,
            3.125,
            1e300,
            -1e300,
            f64::from_bits(1),
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from(i32::MAX),
            f64::from(i32::MIN),
        ];
        for (name, index, expected) in cases {
            let compiled = compile_intrinsic_fn(source, index);
            for &x in &values {
                let outcome = compiled.execute_entry(&[scalar(x)], 10_000).unwrap();
                let NativeExecution::Return { value, .. } = outcome else {
                    panic!("{name}({x}) did not execute natively: {outcome:?}");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(expected(x)).raw(),
                    "{name}({x})"
                );
            }
        }
    }

    #[test]
    fn math_intrinsic_loop_is_native_and_matches_interpreter_budgets() {
        let source = "
            function f(x) { return Math.sqrt(x); }
            let acc = 0;
            for (var i = 0; i < 40; i++) { acc = acc + f(i); }
            acc;
        ";
        let units: Vec<u16> = source.encode_utf16().collect();
        let tier_script = crate::compiler::compile_with_shell(&units, false).unwrap();
        let interp_script = crate::compiler::compile_with_shell(&units, false).unwrap();
        let mut tier = crate::baseline::BaselineTier::new(&tier_script);
        let actual = tier.execute_value(500_000).unwrap();
        let expected = interp_script.execute_value(500_000).unwrap();
        assert_eq!(actual, expected);
        let stats = tier.stats();
        assert!(stats.compiled_blocks >= 1, "{stats:?}");
        assert!(stats.native_entries >= 1, "{stats:?}");
        assert_eq!(stats.slow_exits, 0, "unexpected slow exit: {stats:?}");

        let mut low = 0usize;
        let mut high = 20_000usize;
        while low < high {
            let mid = low + (high - low) / 2;
            if interp_script.execute_value(mid).is_ok() {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        let minimum = low;
        for budget in minimum.saturating_sub(40)..=minimum + 40 {
            let interp = crate::compiler::compile_with_shell(&units, false)
                .unwrap()
                .execute_value(budget);
            let jit_script = crate::compiler::compile_with_shell(&units, false).unwrap();
            let jit = crate::baseline::BaselineTier::new(&jit_script).execute_value(budget);
            assert_eq!(jit, interp, "budget mismatch at {budget} (min {minimum})");
        }
    }

    #[test]
    fn inlined_unary_binary_and_variadic_math_match_reference_bits() {
        let source = "
            function msqrt(x) { return Math.sqrt(x); }
            function mabs(x) { return Math.abs(x); }
            function mfround(x) { return Math.fround(x); }
            function mfloor(x) { return Math.floor(x); }
            function mceil(x) { return Math.ceil(x); }
            function mtrunc(x) { return Math.trunc(x); }
            function mround(x) { return Math.round(x); }
            function msign(x) { return Math.sign(x); }
            function mclz32(x) { return Math.clz32(x); }
            function mimul(a, b) { return Math.imul(a, b); }
            function mmin0() { return Math.min(); }
            function mmax0() { return Math.max(); }
            function mmin1(a) { return Math.min(a); }
            function mmax1(a) { return Math.max(a); }
            function mmin2(a, b) { return Math.min(a, b); }
            function mmax2(a, b) { return Math.max(a, b); }
            function mmin4(a, b, c, d) { return Math.min(a, b, c, d); }
            function mmax4(a, b, c, d) { return Math.max(a, b, c, d); }
            function mpow(a, b) { return Math.pow(a, b); }
        ";
        let units: Vec<u16> = source.encode_utf16().collect();
        let script = crate::compiler::compile_with_shell(&units, false).unwrap();
        let scalar = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
        let values = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -0.5,
            0.5_f64.next_down(),
            (-0.5_f64).next_down(),
            -1.5,
            3.125,
            -3.9,
            4_294_967_296.0 + 5.0,
            -4_294_967_297.875,
            f64::from_bits(1),
            1e300,
            -1e300,
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from(i32::MAX),
            f64::from(i32::MIN),
        ];

        type UnaryCase = (&'static str, usize, fn(f64) -> f64, bool);
        let unary_cases: [UnaryCase; 8] = [
            ("msqrt", 0, |x| x.sqrt(), false),
            ("mabs", 1, |x| x.abs(), false),
            ("mfround", 2, |x| f64::from(x as f32), false),
            ("mfloor", 3, |x| x.floor(), true),
            ("mceil", 4, |x| x.ceil(), true),
            ("mtrunc", 5, |x| x.trunc(), true),
            ("mround", 6, crate::numeric::round, true),
            ("msign", 7, crate::numeric::sign, false),
        ];
        let detected = CpuFeatures::detect();
        for (name, index, expected, needs_sse41) in unary_cases {
            let compiled = compile_script_function(&script, index).unwrap();
            for &x in &values {
                let outcome = compiled.execute_entry(&[scalar(x)], 10_000).unwrap();
                if needs_sse41 && !detected.sse4_1 {
                    assert!(matches!(outcome, NativeExecution::CallHandoff { .. }));
                    continue;
                }
                let NativeExecution::Return { value, .. } = outcome else {
                    panic!("{name}({x}) did not execute natively: {outcome:?}");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(expected(x)).raw(),
                    "{name}({x})"
                );
            }
        }

        // Clz32: native for finite |x| < 2^63, clean CallHandoff for NaN/Inf/huge.
        let clz = compile_script_function(&script, 8).unwrap();
        for &x in &values {
            let outcome = clz.execute_entry(&[scalar(x)], 10_000).unwrap();
            if x.is_finite() && x.abs() < (1_u64 << 63) as f64 {
                let NativeExecution::Return { value, .. } = outcome else {
                    panic!("clz32({x}) did not execute natively: {outcome:?}");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(
                        crate::numeric::to_uint32(x).leading_zeros() as f64
                    )
                    .raw(),
                    "clz32({x})"
                );
            } else {
                assert!(
                    matches!(outcome, NativeExecution::CallHandoff { .. }),
                    "clz32({x}) should hand off: {outcome:?}"
                );
            }
        }

        // Imul: native for Int32 and finite doubles |x| < 2^63; handoff for NaN/Inf/huge.
        let imul = compile_script_function(&script, 9).unwrap();
        let imul_vals = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            7.9,
            -3.7,
            f64::from(i32::MAX),
            f64::from(i32::MIN),
            0xffff_ffff_u32 as f64,
            -4_294_967_297.875,
        ];
        for &a in &imul_vals {
            for &b in &imul_vals {
                let outcome = imul.execute_entry(&[scalar(a), scalar(b)], 10_000).unwrap();
                let NativeExecution::Return { value, .. } = outcome else {
                    panic!("imul({a}, {b}) did not execute natively: {outcome:?}");
                };
                let expected =
                    crate::numeric::to_int32(a).wrapping_mul(crate::numeric::to_int32(b)) as f64;
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(expected).raw(),
                    "imul({a}, {b})"
                );
            }
        }
        assert!(matches!(
            imul.execute_entry(&[scalar(f64::NAN), scalar(5.0)], 10_000),
            Ok(NativeExecution::CallHandoff { .. })
        ));

        // Min / Max: 0, 1, 2, and 4 args across signed zero, NaN, Infinity, Int32, Double.
        let min0 = compile_script_function(&script, 10).unwrap();
        let max0 = compile_script_function(&script, 11).unwrap();
        assert_eq!(
            match min0.execute_entry(&[], 10_000).unwrap() {
                NativeExecution::Return { value, .. } => value.as_scalar().unwrap().raw(),
                other => panic!("min0: {other:?}"),
            },
            ValueBits::from_number_purified(f64::INFINITY).raw()
        );
        assert_eq!(
            match max0.execute_entry(&[], 10_000).unwrap() {
                NativeExecution::Return { value, .. } => value.as_scalar().unwrap().raw(),
                other => panic!("max0: {other:?}"),
            },
            ValueBits::from_number_purified(f64::NEG_INFINITY).raw()
        );
        let min1 = compile_script_function(&script, 12).unwrap();
        let max1 = compile_script_function(&script, 13).unwrap();
        for &x in &[-0.0, 0.0, f64::NAN, f64::INFINITY, -5.0, 42.0] {
            for (label, blk) in [("min1", &min1), ("max1", &max1)] {
                let NativeExecution::Return { value, .. } =
                    blk.execute_entry(&[scalar(x)], 10_000).unwrap()
                else {
                    panic!("{label}({x}) did not execute natively");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(x).raw(),
                    "{label}({x})"
                );
            }
        }
        let min2 = compile_script_function(&script, 14).unwrap();
        let max2 = compile_script_function(&script, 15).unwrap();
        let mm_vals = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            42.0,
            -42.0,
            f64::from(i32::MIN),
            f64::from(i32::MAX),
            1.5,
            -1.5,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        for &a in &mm_vals {
            for &b in &mm_vals {
                let NativeExecution::Return { value: vmin, .. } =
                    min2.execute_entry(&[scalar(a), scalar(b)], 10_000).unwrap()
                else {
                    panic!("min2({a}, {b}) did not execute natively");
                };
                assert_eq!(
                    vmin.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(crate::numeric::min(a, b)).raw(),
                    "min2({a}, {b})"
                );
                let NativeExecution::Return { value: vmax, .. } =
                    max2.execute_entry(&[scalar(a), scalar(b)], 10_000).unwrap()
                else {
                    panic!("max2({a}, {b}) did not execute natively");
                };
                assert_eq!(
                    vmax.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(crate::numeric::max(a, b)).raw(),
                    "max2({a}, {b})"
                );
            }
        }
        let min4 = compile_script_function(&script, 16).unwrap();
        let max4 = compile_script_function(&script, 17).unwrap();
        for quad in [
            [1.0, 2.0, 3.0, 4.0],
            [0.0, -0.0, 0.0, 5.0],
            [-0.0, 0.0, -0.0, -5.0],
            [1.0, f64::NAN, 3.0, -10.0],
            [f64::INFINITY, 5.0, f64::NEG_INFINITY, 0.0],
        ] {
            let args: Vec<_> = quad.iter().map(|&v| scalar(v)).collect();
            let NativeExecution::Return { value: vmin, .. } =
                min4.execute_entry(&args, 10_000).unwrap()
            else {
                panic!("min4({quad:?}) did not execute natively");
            };
            let exp_min = quad
                .iter()
                .copied()
                .fold(f64::INFINITY, crate::numeric::min);
            assert_eq!(
                vmin.as_scalar().unwrap().raw(),
                ValueBits::from_number_purified(exp_min).raw(),
                "min4({quad:?})"
            );
            let NativeExecution::Return { value: vmax, .. } =
                max4.execute_entry(&args, 10_000).unwrap()
            else {
                panic!("max4({quad:?}) did not execute natively");
            };
            let exp_max = quad
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, crate::numeric::max);
            assert_eq!(
                vmax.as_scalar().unwrap().raw(),
                ValueBits::from_number_purified(exp_max).raw(),
                "max4({quad:?})"
            );
        }

        // Pow: native for Int32 exponents in 0..=1000 and double -0.0, +0.5, -0.5.
        // Negative integer exponents (including -1) hand off so libm pow rounding matches
        // pinned JSC bit-for-bit (e.g. `Math.pow(0.5_f64.next_down(), -1)`).
        let pow = compile_script_function(&script, 18).unwrap();
        let pow_bases = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            2.0,
            -2.0,
            0.5_f64.next_down(),
            1.1,
            -0.5,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        let pow_exps = [0.0, -0.0, 0.5, -0.5, 1.0, 2.0, 3.0, 10.0, 37.0, 1000.0];
        for &base in &pow_bases {
            for &exp in &pow_exps {
                let NativeExecution::Return { value, .. } = pow
                    .execute_entry(&[scalar(base), scalar(exp)], 10_000)
                    .unwrap()
                else {
                    panic!("pow({base}, {exp}) did not execute natively");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(crate::numeric::pow(base, exp)).raw(),
                    "pow({base}, {exp})"
                );
            }
        }
        // Non-specialized exponents cleanly hand off.
        for exp in [-1.0, 2.5, -2.0, 1001.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(
                    pow.execute_entry(&[scalar(2.0), scalar(exp)], 10_000),
                    Ok(NativeExecution::CallHandoff { .. })
                ),
                "pow(2.0, {exp}) should hand off"
            );
        }

        // Unsupported CPU fallback: SSE2-only forces floor/ceil/trunc/round to hand off
        // while abs/sqrt/fround/sign/clz32/imul/min/max/pow remain native.
        let floor_sse2 =
            compile_script_function_with_features(&script, 3, CpuFeatures::baseline_sse2_only())
                .unwrap();
        assert!(matches!(
            floor_sse2.execute_entry(&[scalar(3.7)], 10_000),
            Ok(NativeExecution::CallHandoff { .. })
        ));
        let round_sse2 =
            compile_script_function_with_features(&script, 6, CpuFeatures::baseline_sse2_only())
                .unwrap();
        assert!(matches!(
            round_sse2.execute_entry(&[scalar(3.7)], 10_000),
            Ok(NativeExecution::CallHandoff { .. })
        ));
        let imul_sse2 =
            compile_script_function_with_features(&script, 9, CpuFeatures::baseline_sse2_only())
                .unwrap();
        assert!(matches!(
            imul_sse2.execute_entry(&[scalar(6.0), scalar(7.0)], 10_000),
            Ok(NativeExecution::Return { value, .. }) if value == scalar(42.0)
        ));
    }

    #[test]
    fn user_defined_and_non_emittable_calls_keep_the_generic_handoff() {
        let units: Vec<u16> = "
            function leaf(x) { return x + 1; }
            function caller(x) { return leaf(x); }
            function sinCall(x) { return Math.sin(x); }
        "
        .encode_utf16()
        .collect();
        let script = crate::compiler::compile_with_shell(&units, false).unwrap();
        let caller = compile_script_function(&script, 1).expect("compile caller");
        let outcome = caller.execute_entry(
            &[RuntimeValue::Scalar(ValueBits::from_number_purified(4.0))],
            10_000,
        );
        assert!(
            matches!(outcome, Ok(NativeExecution::CallHandoff { .. })),
            "user call must keep the shared call chain: {outcome:?}"
        );
        let sin_call = compile_script_function(&script, 2).expect("compile sinCall");
        assert!(
            matches!(
                sin_call.execute_entry(
                    &[RuntimeValue::Scalar(ValueBits::from_number_purified(1.0))],
                    10_000
                ),
                Ok(NativeExecution::CallHandoff { .. })
            ),
            "libm transcendental Math.sin stays on the generic handoff"
        );
    }

    #[test]
    fn propagated_scalar_constants_fold_to_exact_engine_bits() {
        let num = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
        let constants = [
            num(2.0),
            num(0.5),
            RuntimeValue::Scalar(ValueBits::from_i32(3)),
            num(0.0),
        ];
        let two = VirtualRegister::Constant(0);
        let half = VirtualRegister::Constant(1);
        let three = VirtualRegister::Constant(2);
        let zero = VirtualRegister::Constant(3);
        let mut known = HashMap::new();
        known.insert(0, ValueBits::from_i32(7));

        // Int32 + Int32 stays Int32; Int32 + double promotes exactly.
        record_binary_constant("op_add", 1, three, three, &constants, &mut known);
        assert_eq!(known.get(&1).copied().and_then(ValueBits::as_i32), Some(6));
        record_binary_constant("op_add", 2, three, half, &constants, &mut known);
        assert_eq!(
            known.get(&2).copied().and_then(ValueBits::as_number),
            Some(3.5)
        );

        // A propagated local participates in a later fold.
        record_binary_constant(
            "op_mul",
            3,
            VirtualRegister::Local(0),
            two,
            &constants,
            &mut known,
        );
        assert_eq!(known.get(&3).copied().and_then(ValueBits::as_i32), Some(14));

        // Division by zero yields IEEE Infinity with a double representation.
        record_binary_constant("op_div", 4, two, zero, &constants, &mut known);
        assert_eq!(
            known.get(&4).copied().and_then(ValueBits::as_number),
            Some(f64::INFINITY)
        );

        // Unary identity keeps the exact Int32 word; negation canonicalizes -0.0.
        let mut unary = HashMap::new();
        record_unary_constant("op_to_number", 0, three, &constants, &mut unary);
        assert_eq!(unary.get(&0).copied().and_then(ValueBits::as_i32), Some(3));
        record_unary_constant("op_negate", 1, zero, &constants, &mut unary);
        let neg_zero = unary.get(&1).copied().expect("folded negation");
        assert!(neg_zero.is_double());
        assert!(
            neg_zero
                .as_number()
                .is_some_and(|v| v == 0.0 && v.is_sign_negative())
        );

        // Unknown operands clear a stale destination instead of keeping it.
        unary.insert(2, ValueBits::from_i32(9));
        record_unary_constant(
            "op_negate",
            2,
            VirtualRegister::Argument(0),
            &constants,
            &mut unary,
        );
        assert!(!unary.contains_key(&2));
    }
}
