// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
/*
 * Copyright (C) 2011-2021 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
//! Execution of pinned JavaScriptCore bytecode. Arithmetic follows
//! runtime/CommonSlowPaths.cpp, as does rest array creation (slow_path_create_rest).
//! A shared object space backs property operations
//! across calls. The activation stack handles returns and thrown values.

mod arithmetic_profile;
pub use arithmetic_profile::BinaryArithProfile;
pub(crate) mod bigint;
mod date;
mod object;
#[cfg(feature = "baseline-jit")]
pub(crate) use object::Direct;
pub(crate) use object::HostSetup;
pub(crate) use object::NULL_CALLBACK;
pub(crate) use object::Subject as RegExpSubject;
pub(crate) use object::wasm_module_shape;
pub(crate) mod string_fast_path;
#[cfg(feature = "baseline-jit")]
pub(crate) use object::InlineIdentity;
pub use object::ObjectRef;
#[cfg(feature = "baseline-jit")]
pub(crate) use object::Realm;
pub(crate) use object::WRAPPER_UNITS;
pub(crate) use object::templates::TemplateSite;
#[cfg(feature = "baseline-jit")]
pub(crate) use object::typed_access;
pub(crate) use object::{
    AGGREGATE_ERROR, Agent, AgentMethod, ArrayBuiltin, AtomicMethod, AtomicOp, BufferMethod,
    BufferOp, BuiltinFrame, CollectionConstructor, CollectionMethod, Creator, DataViewStep,
    ERROR_KIND_COUNT, ERROR_NAMES, GroupByKind, HexMethod, IteratorBuiltin, IteratorMethod,
    IteratorOp, JsonMethod, ObjectMethod, ObjectPrototypeMethod, PrimitiveMethod, Receiver,
    ReflectMethod, RegexStep, ReplaceStep, Runtime, SUPPRESSED_ERROR, Site, SortMode, StackMethod,
    StackOp, SymbolMethod, TypedMethod, TypedOp, TypedStep, Uint8Function, Uint8Step, WasmFunction,
    WeakMethod, WeakOp, WellKnown, error_kinds, is_error_global, reflect_call, symbol_number_error,
    symbol_string_error,
};
use std::rc::Rc;
pub use string_fast_path::{
    StringFastPathCounters, reset_string_fast_path_counters, string_fast_path_counters,
};
mod stack;
#[cfg(feature = "baseline-jit")]
pub(crate) use crate::objects::array_native::{Snapshot, WriteBack};
#[cfg(test)]
pub(crate) use stack::HostCall;
#[cfg(test)]
pub(crate) use stack::MAX_REQUEST_SOURCE;
pub(crate) use stack::execute_script_with_host_functions;
#[cfg(feature = "baseline-jit")]
pub(crate) use stack::{
    BaselineHook, CallSiteInfo, ChainExecution, ChainLimits, MaterializedChainFrame,
    ObservedCallCallee, ScopeAccess, ScopeIdentity, TierHooks, execute_script_with_baseline,
};
pub(crate) use stack::{
    Block, CALLEE, Callee, DynamicCode, DynamicGoal, DynamicSource, EvalCompiler, FIRST_ARGUMENT,
    FunctionInfo, FunctionKind, Handler, MAX_DYNAMIC_SOURCE, ModuleSource, NEW_TARGET, ScriptHost,
    Session, execute_script_with_property_cache,
};
#[cfg(feature = "dfg-tier")]
pub(crate) use stack::{DfgHook, execute_script_with_dfg};
pub(crate) use stack::{Persistent, PersistentOutcome, SourceOrigin, Step as PersistentStep};
mod value;
pub use value::{HOST_STRING_LIMIT, MAX_FLAT_STRING_LENGTH, RuntimeValue};
mod property_cache;
pub(crate) use property_cache::PropertyCacheSession;
pub use property_cache::{
    MAX_TRACE_EVENTS, PropertyCacheEvent, PropertyCacheOutcome, PropertyCacheStats, PropertySite,
};

use crate::bytecode::{self, DecodeError, FIRST_CONSTANT_REGISTER};
use crate::number_format::NumberFormatError;
use crate::numeric::{to_int32, to_uint32};
use crate::values::ValueBits as Word;

// runtime/DefinePropertyAttributes.h (notice in property.rs). Each flag
// uses two bits: false = 0, true = 1, absent = 2. Public fields specify
// enumerable explicitly, including when redefining an existing property.
const HAS_VALUE: u32 = 1 << 6;
const NO_ENUMERABLE: u32 = 2 << 2;
pub(crate) const PROTOTYPE_ATTRIBUTES: u32 = HAS_VALUE | NO_ENUMERABLE | 2;
pub(crate) const FUNCTION_INFO_ATTRIBUTES: u32 = HAS_VALUE | NO_ENUMERABLE | 1;
pub(crate) const METHOD_ATTRIBUTES: u32 = FUNCTION_INFO_ATTRIBUTES | (1 << 4);
pub(crate) const FIELD_ATTRIBUTES: u32 = HAS_VALUE | (1 << 4) | (1 << 2) | 1;
pub(crate) const GLOBAL_VAR_ATTRIBUTES: u32 = HAS_VALUE | (1 << 4) | (1 << 2) | 2;

// runtime/PrivateFieldPutKind.h at the pinned revision.
pub(crate) const PRIVATE_SET: u32 = 1;
pub(crate) const PRIVATE_DEFINE: u32 = 2;

// PropertyAttribute::Accessor and DontEnum in runtime/PropertySlot.h.
pub(crate) const ACCESSOR_ATTRIBUTE: u32 = 1 << 4;
pub(crate) const CLASS_ACCESSOR_ATTRIBUTES: u32 = ACCESSOR_ATTRIBUTE | (1 << 2);

pub(crate) const UNINITIALIZED_THIS: &str = "'super()' must be called in derived constructor before accessing |this| or returning non-object.";

// Pinned JavaScriptCore interpreter/Interpreter.h maxArguments.
pub(crate) const MAX_ARGUMENTS: usize = 1 << 20;

/// Prototype roots exposed through their unshadowed global constructors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrototypeKind {
    Date,
    Array,
    TypedArray,
    Object,
    Number,
    String,
    Boolean,
    BigInt,
    Map,
    Set,
    RegExp,
    Error(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessorCall {
    function: ObjectRef,
    receiver: RuntimeValue,
    argument: Option<RuntimeValue>,
    reflect: bool,
    proxy: Option<Box<object::proxy::Trap>>,
    /// The class name whose value a host operation asked for. The
    /// operation runs again with what the call returns.
    replay: Option<(crate::objects::Value, crate::property::PropertyKey)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Internal suspension at a property access, consumed by the VM.
    Accessor(Box<AccessorCall>),
    Decode(DecodeError),
    BadRegister(i32),
    InvalidValue(u64),
    Unsupported {
        offset: usize,
        opcode: &'static str,
    },
    BudgetExceeded(usize),
    /// An agent failed outside the main realm. Only diagnostic text crosses
    /// the thread boundary, never a JS value or catchable main-realm throw.
    AgentException(String),
    StackOverflow,
    Heap,
    Property,
    Thrown {
        offset: usize,
        value: RuntimeValue,
    },
    /// The script called the shell's `quit`. The run ended at that call and
    /// nothing after it ran: no job, timer or `finally` block. The host decides
    /// what to do with it; the library never exits the process.
    Quit,
    /// A string reached a scalar-only result or output boundary.
    NonScalar,
    /// Concatenation would exceed JavaScriptCore's JSString::MaxLength.
    StringOverflow,
    /// A host operation would need to flatten or store a string beyond its
    /// allocation limit.
    StringLimit,
    /// A number prototype formatting method rejected its value or argument.
    NumberFormat(NumberFormatError),
    /// A BigInt was supplied where an operation requires a Number or another
    /// BigInt. The message becomes a catchable TypeError.
    BigIntType(&'static str),
    /// A BigInt arithmetic operation failed with a RangeError.
    BigIntRange(&'static str),
    /// BigInt string conversion failed with a SyntaxError.
    BigIntSyntax(&'static str),
    /// A symbol was converted to a string or a number. The message becomes a
    /// catchable TypeError.
    SymbolType(&'static str),
    MissingReturn,
}

impl From<DecodeError> for Error {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl From<NumberFormatError> for Error {
    fn from(error: NumberFormatError) -> Self {
        Self::NumberFormat(error)
    }
}

/// Registers -1, -2, ... refer to consecutive locals. Nonnegative register
/// offsets index the caller-provided frame verbatim, including its header.
/// Constants are read-only. Out-of-line offsets are relative to the opcode.
pub struct Frame<'a, T = Word> {
    pub locals: &'a mut [T],
    pub arguments: &'a [T],
    pub constants: &'a [T],
    pub jumps: &'a std::collections::BTreeMap<usize, i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallKind {
    Call,
    Construct,
    SuperConstruct,
}

impl CallKind {
    pub(crate) fn opcode(self) -> &'static str {
        match self {
            Self::Call => "op_call",
            Self::Construct => "op_construct",
            Self::SuperConstruct => "op_super_construct",
        }
    }
}

// Generator yield point zero is the initial suspension. Real yields use
// the index of a resume-mode local allocated after the operand local.
pub(crate) const ASYNC_GENERATOR_AWAIT: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ResumeMode {
    Next,
    Return,
    Throw,
}

enum Exit {
    Deferred {
        offset: usize,
        body: usize,
    },
    /// An operand that is an object needs its conversion hooks, which only a
    /// frame of script calls can run. The frame gets the operands and gives
    /// the value of the whole operation. A fused compare and branch has no
    /// register: it names where to go when the frame gives that truth value,
    /// and otherwise falls through to `resume`.
    Conversion {
        frame: BuiltinFrame,
        offset: usize,
        resume: usize,
        dst: i32,
        branch: Option<(usize, bool)>,
        /// A register that also receives the value: the operand of an update,
        /// which goes on from the number its conversion gave.
        also: Option<i32>,
        operands: Vec<RuntimeValue>,
    },
    InstanceCheck {
        offset: usize,
        resume: usize,
        dst: i32,
        constructor: RuntimeValue,
        value: RuntimeValue,
    },
    Await {
        point: u32,
        offset: usize,
        resume: usize,
        dst: i32,
        value: RuntimeValue,
    },
    Accessor {
        offset: usize,
        resume: usize,
        dst: Option<i32>,
        call: Box<AccessorCall>,
    },
    /// A typed element store whose object value needs observable conversion.
    TypedElementPut {
        offset: usize,
        resume: usize,
        base: RuntimeValue,
        key: RuntimeValue,
        value: RuntimeValue,
        strict: bool,
    },
    Environment {
        offset: usize,
        resume: usize,
        table: usize,
    },
    NewCallback {
        declaration: bool,
        offset: usize,
        resume: usize,
        dst: i32,
        index: usize,
    },
    Return(RuntimeValue),
    Scope {
        offset: usize,
        resume: usize,
        hops: u32,
        slot: i32,
        local: i32,
        store: bool,
    },
    Call {
        offset: usize,
        resume: usize,
        dst: i32,
        callee: i32,
        kind: CallKind,
        receiver: RuntimeValue,
        args: Vec<RuntimeValue>,
    },
    #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
    LoopOsr {
        offset: usize,
        resume: usize,
    },
    #[cfg(feature = "baseline-jit")]
    BaselineResume {
        resume: usize,
    },
    Debug {
        offset: usize,
        resume: usize,
        hook: u8,
    },
}

pub(crate) fn number(value: Word) -> f64 {
    if value.is_null() {
        0.0
    } else if let Some(flag) = value.as_bool() {
        u8::from(flag) as f64
    } else {
        value.as_number().unwrap_or(f64::NAN)
    }
}

fn truthy(value: Word) -> bool {
    let n = number(value);
    n != 0.0 && !n.is_nan()
}

fn equal(a: Word, b: Word, strict: bool) -> bool {
    if a.is_undefined_or_null() || b.is_undefined_or_null() {
        return a == b || (!strict && a.is_undefined_or_null() && b.is_undefined_or_null());
    }
    (!strict || a.is_boolean() == b.is_boolean()) && number(a) == number(b)
}

fn compare(op: &str, a: Word, b: Word) -> Option<bool> {
    let (x, y) = (number(a), number(b));
    Some(match op {
        "eq" => equal(a, b, false),
        "neq" => !equal(a, b, false),
        "stricteq" => equal(a, b, true),
        "nstricteq" => !equal(a, b, true),
        "less" => x < y,
        "lesseq" => x <= y,
        "greater" => x > y,
        "greatereq" => x >= y,
        "nless" => x >= y || x.is_nan() || y.is_nan(),
        "nlesseq" => x > y || x.is_nan() || y.is_nan(),
        "ngreater" => x <= y || x.is_nan() || y.is_nan(),
        "ngreatereq" => x < y || x.is_nan() || y.is_nan(),
        "below" => a.get_u32()? < b.get_u32()?,
        "beloweq" => a.get_u32()? <= b.get_u32()?,
        _ => return None,
    })
}

fn binary(op: &str, a: Word, b: Word) -> Option<Word> {
    if let Some(result) = compare(op, a, b) {
        return Some(Word::from_bool(result));
    }
    let (x, y) = (number(a), number(b));
    let value = match op {
        "add" => x + y,
        "sub" => x - y,
        "mul" => x * y,
        "pow" => crate::numeric::pow(x, y),
        "div" => x / y,
        "mod" => x % y,
        "bitand" => (to_int32(x) & to_int32(y)) as f64,
        "bitor" => (to_int32(x) | to_int32(y)) as f64,
        "bitxor" => (to_int32(x) ^ to_int32(y)) as f64,
        "lshift" => to_int32(x).wrapping_shl(to_uint32(y)) as f64,
        "rshift" => to_int32(x).wrapping_shr(to_uint32(y)) as f64,
        // JSC follows this operation with op_unsigned when the result
        // needs to be exposed as a positive number.
        "urshift" => to_uint32(x).wrapping_shr(to_uint32(y)) as i32 as f64,
        _ => return None,
    };
    Some(Word::from_number_purified(value))
}

// JavaScriptCore's invalidParameterInSourceAppender quotes the source
// expression and, when "in" is unambiguous, names the right-hand operand.
// See runtime/ExceptionHelpers.cpp at the pinned revision.
fn in_positions(text: &[u16]) -> (Option<usize>, Option<usize>) {
    let mut first = None;
    let mut last = None;
    for (index, pair) in text.windows(2).enumerate() {
        if pair == [u16::from(b'i'), u16::from(b'n')] {
            first.get_or_insert(index);
            last = Some(index);
        }
    }
    (first, last)
}

fn error_description(value: &RuntimeValue) -> Result<Vec<u16>, Error> {
    let mut out = Vec::new();
    if value.is_string_like() {
        out.push(u16::from(b'"'));
        out.extend_from_slice(&value.try_string_units(HOST_STRING_LIMIT)?);
        out.push(u16::from(b'"'));
    } else {
        out.extend(value.to_string().encode_utf16());
    }
    Ok(out)
}

// `deprecatedIsSpaceOrNewline`, as used by the pinned source appender.
fn is_in_whitespace(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0D
            | 0x20
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

fn trim_in_whitespace(mut text: &[u16]) -> &[u16] {
    while text.first().is_some_and(|unit| is_in_whitespace(*unit)) {
        text = &text[1..];
    }
    while text.last().is_some_and(|unit| is_in_whitespace(*unit)) {
        text = &text[..text.len() - 1];
    }
    text
}

fn in_error_message(
    value: &RuntimeValue,
    source: &[u16],
    span: Option<(usize, usize)>,
) -> Result<Vec<u16>, Error> {
    let Some(text) = span.and_then(|(start, end)| source.get(start..end)) else {
        let mut message = error_description(value)?;
        message.extend(" is not an Object.".encode_utf16());
        return Ok(message);
    };
    let mut message = Vec::new();
    match in_positions(text) {
        (Some(first), Some(last)) if first == last => {
            let right = trim_in_whitespace(&text[last + 2..]);
            if right.is_empty() {
                message.extend(error_description(value)?);
            } else {
                message.extend_from_slice(right);
            }
        }
        _ => message.extend(error_description(value)?),
    }
    message.extend(" is not an Object. (evaluating '".encode_utf16());
    message.extend_from_slice(text);
    message.extend("')".encode_utf16());
    Ok(message)
}

fn bigint_thrown(realm: &Rc<object::Realm>, offset: usize, error: Error) -> Result<Error, Error> {
    let (name, message) = match error {
        Error::BigIntType(message) | Error::SymbolType(message) => ("TypeError", message),
        Error::BigIntRange(message) => ("RangeError", message),
        Error::BigIntSyntax(message) => ("SyntaxError", message),
        error => return Ok(error),
    };
    Ok(Error::Thrown {
        offset,
        value: realm.exception(name, RuntimeValue::text(message))?,
    })
}

/// JSC attributes field initializer failures to the invoking class or
/// constructor. A derived constructor can have several super call sites.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldSite {
    Base(Option<usize>),
    Derived(usize, usize),
    Static(usize),
}

// A Baseline refusal must not consume the DFG opportunity at the same loop.
#[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum OsrTier {
    #[cfg(feature = "baseline-jit")]
    Baseline,
    #[cfg(feature = "dfg-tier")]
    Dfg,
}

/// Source text and per-block metadata for diagnostics and profiling.
#[derive(Clone, Copy)]
struct SourceText<'a> {
    deferred: Option<&'a crate::modules::DeferredMap>,
    text: &'a [u16],
    field_site: Option<FieldSite>,
    spread_sites: &'a [usize],
    warm_up: Option<&'a crate::tiering::WarmUp>,
    /// False in the common no-tier/no-sampler path, so dispatch skips all
    /// warm-up and OSR hint bookkeeping for ordinary interpretation.
    tiering_active: bool,
    arithmetic_profiles: &'a [BinaryArithProfile],
    expression_spans: Option<&'a std::collections::HashMap<usize, (usize, usize)>>,
    /// `Some(function)` enables per-site property caches; `None` is used by
    /// raw frames, eval and builtin blocks that have no stable script index.
    block_id: Option<Option<usize>>,
    #[cfg(feature = "baseline-jit")]
    enable_loop_osr: bool,
    #[cfg(feature = "baseline-jit")]
    force_loop_osr: bool,
    #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
    osr_attempted: &'a [(usize, OsrTier)],
    #[cfg(feature = "dfg-tier")]
    enable_dfg_loop_osr: bool,
    #[cfg(feature = "baseline-jit")]
    stop_at: Option<usize>,
    #[cfg(feature = "baseline-jit")]
    profile: Option<&'a crate::tier_profile::TierProfile>,
}

impl Frame<'_> {
    /// Execute a single scalar function. Validate all branch destinations
    /// before mutating the frame. An execution error can leave partial writes.
    pub fn execute(&mut self, stream: &[u8], mut budget: usize) -> Result<Word, Error> {
        bytecode::validate_branches(stream, |at| self.jumps.get(&at).copied())?;
        match self.resume(
            stream,
            0,
            &mut budget,
            &Rc::default(),
            &mut object::CallArguments::default(),
            SourceText {
                deferred: None,
                text: &[],
                field_site: None,
                expression_spans: None,
                spread_sites: &[],
                warm_up: None,
                tiering_active: false,
                arithmetic_profiles: &[],
                block_id: None,
                #[cfg(feature = "baseline-jit")]
                enable_loop_osr: false,
                #[cfg(feature = "baseline-jit")]
                force_loop_osr: false,
                #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
                osr_attempted: &[],
                #[cfg(feature = "dfg-tier")]
                enable_dfg_loop_osr: false,
                #[cfg(feature = "baseline-jit")]
                stop_at: None,
                #[cfg(feature = "baseline-jit")]
                profile: None,
            },
            None,
        )? {
            Exit::Return(value) => value.try_into(),
            Exit::InstanceCheck { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_instanceof",
            }),
            Exit::Conversion { offset, frame, .. } => Err(Error::Unsupported {
                offset,
                opcode: match frame {
                    BuiltinFrame::Addition => "op_add",
                    BuiltinFrame::Equal => "op_eq",
                    BuiltinFrame::NotEqual => "op_neq",
                    BuiltinFrame::Less => "op_less",
                    BuiltinFrame::LessEq => "op_lesseq",
                    BuiltinFrame::Greater => "op_greater",
                    BuiltinFrame::GreaterEq => "op_greatereq",
                    BuiltinFrame::Subtract => "op_sub",
                    BuiltinFrame::Multiply => "op_mul",
                    BuiltinFrame::Divide => "op_div",
                    BuiltinFrame::Remainder => "op_mod",
                    BuiltinFrame::Exponent => "op_pow",
                    BuiltinFrame::ToNumber => "op_mul",
                    BuiltinFrame::BitAnd => "op_bitand",
                    BuiltinFrame::BitOr => "op_bitor",
                    BuiltinFrame::BitXor => "op_bitxor",
                    BuiltinFrame::ShiftLeft => "op_lshift",
                    BuiltinFrame::ShiftRight => "op_rshift",
                    BuiltinFrame::UnsignedShiftRight => "op_urshift",
                    BuiltinFrame::BitNot => "op_bitnot",
                    BuiltinFrame::Negate => "op_negate",
                    BuiltinFrame::ToNumeric | BuiltinFrame::ToNumericForUpdate(_) => {
                        "op_to_numeric"
                    }
                    _ => "op_to_string",
                },
            }),
            Exit::Await { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_yield",
            }),
            Exit::Scope { offset, store, .. } => Err(Error::Unsupported {
                offset,
                opcode: if store {
                    "op_put_to_scope"
                } else {
                    "op_get_from_scope"
                },
            }),
            Exit::Environment { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_create_lexical_environment",
            }),
            Exit::NewCallback { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_new_func_exp",
            }),
            Exit::Deferred { .. } => Err(Error::Heap),
            Exit::Accessor { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "accessor",
            }),
            Exit::TypedElementPut { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_put_by_val",
            }),
            Exit::Call { offset, kind, .. } => Err(Error::Unsupported {
                offset,
                opcode: kind.opcode(),
            }),
            #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
            Exit::LoopOsr { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_loop_hint",
            }),
            #[cfg(feature = "baseline-jit")]
            Exit::BaselineResume { resume } => Err(Error::Unsupported {
                offset: resume,
                opcode: "baseline_resume",
            }),
            Exit::Debug { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_debug",
            }),
        }
    }
}

// Scalar-only raw frames and compiled scripts share the same dispatch loop.
// Store conversions enforce the scalar API boundary on every raw-frame write.
impl<T> Frame<'_, T>
where
    T: Clone + Into<RuntimeValue> + From<Word> + TryFrom<RuntimeValue>,
{
    fn read(&self, reg: i32) -> Result<RuntimeValue, Error> {
        let value = match reg {
            ..0 => self.locals.get((!reg) as usize),
            FIRST_CONSTANT_REGISTER.. => {
                self.constants.get((reg - FIRST_CONSTANT_REGISTER) as usize)
            }
            _ => self.arguments.get(reg as usize),
        }
        .cloned()
        .ok_or(Error::BadRegister(reg))?
        .into();
        if let RuntimeValue::Scalar(word) = value
            && !(word.is_well_formed()
                && (word.is_number() || word.is_boolean() || word.is_undefined_or_null()))
        {
            return Err(Error::InvalidValue(word.raw()));
        }
        Ok(value)
    }

    fn write(&mut self, reg: i32, value: RuntimeValue) -> Result<(), Error> {
        if reg >= 0 {
            return Err(Error::BadRegister(reg));
        }
        *self
            .locals
            .get_mut((!reg) as usize)
            .ok_or(Error::BadRegister(reg))? = T::try_from(value).map_err(|_| Error::NonScalar)?;
        Ok(())
    }

    // Runs the stream, throwing the TypeError of a symbol conversion from the
    // instruction that attempted it, where a handler can catch it.
    #[allow(clippy::too_many_arguments)]
    fn resume(
        &mut self,
        stream: &[u8],
        pc: usize,
        budget: &mut usize,
        realm: &Rc<object::Realm>,
        arguments: &mut object::CallArguments,
        source: SourceText<'_>,
        cache: Option<&mut PropertyCacheSession>,
    ) -> Result<Exit, Error> {
        let mut at = pc;
        match self.resume_at(stream, pc, budget, realm, arguments, source, cache, &mut at) {
            Err(Error::SymbolType(message)) => Err(Error::Thrown {
                offset: at,
                value: realm.exception("TypeError", RuntimeValue::text(message))?,
            }),
            result => result,
        }
    }

    // Compiler-owned streams were validated once by Emitter::finish. `at` is
    // the offset of the instruction being run.
    #[allow(clippy::too_many_arguments)]
    fn resume_at(
        &mut self,
        stream: &[u8],
        mut pc: usize,
        budget: &mut usize,
        realm: &Rc<object::Realm>,
        arguments: &mut object::CallArguments,
        source: SourceText<'_>,
        mut cache: Option<&mut PropertyCacheSession>,
        at: &mut usize,
    ) -> Result<Exit, Error> {
        let jumps = self.jumps;
        let lookup = |at| jumps.get(&at).copied();
        loop {
            #[cfg(feature = "baseline-jit")]
            if source.stop_at == Some(pc) {
                return Ok(Exit::BaselineResume { resume: pc });
            }
            if *budget == 0 {
                return Err(Error::BudgetExceeded(pc));
            }
            realm.agent.poll(pc)?;
            *budget -= 1;
            if pc == stream.len() {
                return Err(Error::MissingReturn);
            }
            let inst = bytecode::decode_at(stream, pc)?;
            #[cfg(feature = "baseline-jit")]
            if let (Some(profile), Some(index)) = (source.profile, source.block_id) {
                profile.record_interpreted(index);
            }

            *at = pc;
            let opcode = inst.opcode().name;
            let unsupported = Error::Unsupported { offset: pc, opcode };
            let op = opcode
                .strip_prefix("op_")
                .ok_or_else(|| unsupported.clone())?;
            let reg = |i| inst.register(i).ok_or_else(|| unsupported.clone());
            let read = |i| self.read(reg(i)?);
            pc = inst.next_offset();
            match op {
                "debug" => {
                    if crate::observability::is_debugger_enabled() {
                        let hook = inst.operands().next().map_or(3, |o| o.raw as u8);
                        return Ok(Exit::Debug {
                            offset: inst.offset(),
                            resume: pc,
                            hook,
                        });
                    }
                }
                "throw_static_error" => {
                    let kind = inst
                        .operands()
                        .nth(1)
                        .ok_or_else(|| unsupported.clone())?
                        .raw as usize;
                    let name = ERROR_NAMES.get(kind).ok_or_else(|| unsupported.clone())?;
                    return Err(Error::Thrown {
                        offset: inst.offset(),
                        value: realm.exception(name, read(0)?)?,
                    });
                }
                "throw" => {
                    return Err(Error::Thrown {
                        offset: inst.offset(),
                        value: read(0)?,
                    });
                }
                "create_lexical_environment" => {
                    let table = read(2)?
                        .as_scalar()
                        .and_then(Word::get_u32)
                        .ok_or(unsupported)?;
                    return Ok(Exit::Environment {
                        offset: inst.offset(),
                        resume: pc,
                        table: table as usize,
                    });
                }
                "new_func_exp"
                | "new_func"
                | "new_async_func"
                | "new_async_func_exp"
                | "new_generator_func"
                | "new_async_generator_func"
                | "new_async_generator_func_exp"
                | "new_generator_func_exp" => {
                    return Ok(Exit::NewCallback {
                        declaration: matches!(
                            op,
                            "new_func"
                                | "new_async_func"
                                | "new_generator_func"
                                | "new_async_generator_func"
                        ),
                        offset: inst.offset(),
                        resume: pc,
                        dst: reg(0)?,
                        index: inst.operands().nth(2).ok_or(unsupported)?.raw as usize,
                    });
                }
                "yield" => {
                    return Ok(Exit::Await {
                        point: inst
                            .operands()
                            .next()
                            .ok_or_else(|| unsupported.clone())?
                            .raw,
                        offset: inst.offset(),
                        resume: pc,
                        dst: reg(1)?,
                        value: read(1)?,
                    });
                }
                "ret" => {
                    let result = read(0)?;
                    if let Some(counter) = source.warm_up {
                        counter.observe(crate::tiering::Event::Return, inst.offset());
                    }
                    return Ok(Exit::Return(result));
                }
                "get_from_scope" | "put_to_scope" => {
                    // The compiler resolves a captured binding to a static
                    // link distance and a local index in the defining frame.
                    let store = op == "put_to_scope";
                    let mut fields = inst.operands().skip(4);
                    let hops = fields.next().ok_or_else(|| unsupported.clone())?.raw;
                    let index = fields.next().ok_or_else(|| unsupported.clone())?.raw;
                    return Ok(Exit::Scope {
                        offset: inst.offset(),
                        resume: pc,
                        hops,
                        slot: !i32::try_from(index).map_err(|_| unsupported.clone())?,
                        local: reg(if store { 2 } else { 0 })?,
                        store,
                    });
                }
                "to_this" => {
                    if inst.operands().nth(1).is_some_and(|mode| mode.raw != 0) {
                        let receiver = read(0)?;
                        if !matches!(receiver, RuntimeValue::Object(_)) {
                            let boxed = Runtime::new(realm).sloppy_receiver(
                                &receiver,
                                inst.offset(),
                                budget,
                            )?;
                            self.write(reg(0)?, boxed)?;
                        }
                    }
                }
                "call_varargs" | "construct_varargs" | "super_construct_varargs" => {
                    if inst.operands().nth(5).is_none_or(|start| start.raw != 0) {
                        return Err(unsupported);
                    }
                    let offset = inst.offset();
                    let args =
                        realm
                            .apply_arguments(read(3)?, offset, budget)
                            .map_err(|error| {
                                bigint_thrown(realm, offset, error).unwrap_or_else(|e| e)
                            })?;
                    return Ok(Exit::Call {
                        offset,
                        resume: pc,
                        dst: reg(0)?,
                        callee: reg(1)?,
                        kind: match op {
                            "construct_varargs" => CallKind::Construct,
                            "super_construct_varargs" => CallKind::SuperConstruct,
                            _ => CallKind::Call,
                        },
                        receiver: read(2)?,
                        args,
                    });
                }
                "call" | "construct" | "super_construct" | "call_direct_eval" => {
                    let dst = reg(0)?;
                    let callee = reg(1)?;
                    let count = inst.operands().nth(2).unwrap().raw as usize;
                    let offset = inst.operands().nth(3).unwrap().raw as usize;
                    // CallFrame::headerSizeInRegisters is five on JSVALUE64.
                    // The first slot is this. Arguments grow toward register 0.
                    let end = offset
                        .checked_sub(FIRST_ARGUMENT)
                        .ok_or_else(|| unsupported.clone())?;
                    if count == 0 || end >= self.locals.len() || count - 1 > end {
                        return Err(unsupported);
                    }
                    // A scalar typed host function settles here, from the
                    // registers, with no argument vector and no exit.
                    if op == "call"
                        && count <= crate::domjit::MAX_ARGUMENTS + 1
                        && realm.has_scalar_hosts()
                    {
                        let mut words = [Word::UNDEFINED; crate::domjit::MAX_ARGUMENTS];
                        let mut scalars = true;
                        for (word, slot) in words.iter_mut().zip((end - (count - 1)..end).rev()) {
                            match self.read(!(slot as i32))? {
                                RuntimeValue::Scalar(scalar) => *word = scalar,
                                _ => {
                                    scalars = false;
                                    break;
                                }
                            }
                        }
                        if scalars
                            && let Some(settled) =
                                realm.inline_scalar(&self.read(callee)?, &words[..count - 1])?
                        {
                            match settled {
                                object::Direct::Value(value) => {
                                    self.write(dst, value)?;
                                    continue;
                                }
                                object::Direct::Thrown(value) => {
                                    return Err(Error::Thrown {
                                        offset: inst.offset(),
                                        value,
                                    });
                                }
                                object::Direct::Generic => {}
                            }
                        }
                    }
                    let mut args = Vec::with_capacity(count - 1);
                    for slot in (end - (count - 1)..end).rev() {
                        args.push(self.read(!(slot as i32))?);
                    }
                    return Ok(Exit::Call {
                        offset: inst.offset(),
                        resume: pc,
                        dst,
                        callee,
                        kind: match op {
                            "construct" => CallKind::Construct,
                            "super_construct" => CallKind::SuperConstruct,
                            _ => CallKind::Call,
                        },
                        receiver: self.read(!(end as i32))?,
                        args,
                    });
                }
                "create_rest" => {
                    let skip = inst
                        .operands()
                        .nth(1)
                        .ok_or_else(|| unsupported.clone())?
                        .raw as usize;
                    let count = arguments.actual.saturating_sub(skip);
                    *budget = budget
                        .checked_sub(count)
                        .ok_or(Error::BudgetExceeded(inst.offset()))?;
                    let values = self
                        .arguments
                        .get(FIRST_ARGUMENT..)
                        .and_then(|args| args.get(..arguments.actual))
                        .ok_or_else(|| unsupported.clone())?;
                    let length = u32::try_from(count).map_err(|_| Error::StackOverflow)?;
                    let rest = realm.create_dense_array(length)?;
                    let array = rest.object()?;
                    for (index, value) in values.iter().skip(skip).enumerate() {
                        // Define own data properties, bypassing prototype setters.
                        array.put(index.to_string().into(), value.clone().into(), true, true)?;
                    }
                    self.write(reg(0)?, rest)?;
                }
                "create_direct_arguments" | "create_cloned_arguments" => {
                    *budget = budget
                        .checked_sub(arguments.actual)
                        .ok_or(Error::BudgetExceeded(inst.offset()))?;
                    let actuals = self
                        .arguments
                        .get(FIRST_ARGUMENT..)
                        .and_then(|args| args.get(..arguments.actual))
                        .ok_or_else(|| unsupported.clone())?;
                    let object = arguments.create(
                        realm,
                        actuals.iter().cloned().map(Into::into),
                        if op == "create_direct_arguments" {
                            Some(self.read(CALLEE as i32)?)
                        } else {
                            None
                        },
                    )?;
                    self.write(reg(0)?, object)?;
                }
                "get_from_arguments" => {
                    let index = inst
                        .operands()
                        .nth(2)
                        .ok_or_else(|| unsupported.clone())?
                        .raw;
                    let value = read(1)?.object()?.load_argument(index)?;
                    self.write(reg(0)?, value)?;
                }
                "put_to_arguments" => {
                    let index = inst
                        .operands()
                        .nth(1)
                        .ok_or_else(|| unsupported.clone())?
                        .raw;
                    read(0)?.object()?.store_argument(index, read(2)?)?;
                }
                "strcat" => {
                    let base = reg(1)?;
                    let count = inst.operands().nth(2).unwrap().raw as usize;
                    // The engine caps live frame registers at 2^20; reject a
                    // count that could not name a register array at all.
                    if count == 0 || count > (1 << 20) {
                        return Err(unsupported);
                    }
                    let mut result = self
                        .read(base)?
                        .intrinsic_string()?
                        .ok_or_else(|| unsupported.clone())?;
                    for index in 1..count {
                        let offset = i32::try_from(index).map_err(|_| unsupported.clone())?;
                        let register = base
                            .checked_sub(offset)
                            .ok_or_else(|| unsupported.clone())?;
                        let next = self
                            .read(register)?
                            .intrinsic_string()?
                            .ok_or_else(|| unsupported.clone())?;
                        result = result.concat(&next)?;
                    }
                    self.write(reg(0)?, result)?;
                }
                "get_property_enumerator" => {
                    let state = realm.enumerator(&read(1)?, budget, inst.offset())?;
                    self.write(reg(0)?, state)?;
                }
                "enumerator_next" => {
                    let (index, key) =
                        read(3)?.next_key(&read(4)?, read(2)?.cursor()?, budget, inst.offset())?;
                    self.write(reg(2)?, Word::from_u32(index).into())?;
                    self.write(reg(0)?, key)?;
                }
                "enumerator_has_own_property" => {
                    let own = read(1)?.has_own_key(&read(3)?.key()?)?;
                    self.write(reg(0)?, Word::from_bool(own).into())?;
                }
                "iterator_open" => {
                    let spread = source.spread_sites.binary_search(&inst.offset()).is_ok();
                    let method = read(2)?;
                    let state = if method.as_scalar().is_some_and(Word::is_undefined) {
                        // The async cursor path and nullish inputs have no
                        // resolved method. Preserve their original errors.
                        realm.open_iteration(&read(3)?, inst.offset(), spread)?
                    } else {
                        realm.open_resolved_iterator(&read(3)?, &method)?
                    };
                    self.write(reg(0)?, state)?;
                    self.write(reg(1)?, Word::from_u32(0).into())?;
                }
                "iterator_next" => {
                    let state = read(4)?;
                    // ArrayIteratorNext advances before Get. Keep the original
                    // index across suspension, even if the getter uses an alias
                    // of this iterator to take another step.
                    if let RuntimeValue::Object(iterator) = &state
                        && iterator.is_array_iterator()
                        && let Some((target, index, _)) = iterator.array_iteration_read()?
                    {
                        self.write(reg(0)?, Word::FALSE.into())?;
                        self.write(reg(3)?, Word::from_u32(index).into())?;
                        let value = if matches!(target, RuntimeValue::Object(_)) {
                            match target.get(&Word::from_u32(index).into()) {
                                Err(Error::Accessor(call)) => {
                                    return Ok(Exit::Accessor {
                                        offset: inst.offset(),
                                        resume: pc,
                                        dst: Some(reg(1)?),
                                        call,
                                    });
                                }
                                other => other?,
                            }
                        } else {
                            target
                        };
                        self.write(reg(1)?, value)?;
                        continue;
                    }
                    let step = state
                        .next_value(read(3)?.cursor()?, inst.offset())
                        .map_err(|error| {
                            bigint_thrown(realm, inst.offset(), error).unwrap_or_else(|e| e)
                        })?;
                    self.write(reg(0)?, Word::from_bool(step.is_none()).into())?;
                    if let Some((index, item)) = step {
                        self.write(reg(3)?, Word::from_u32(index).into())?;
                        self.write(reg(1)?, item)?;
                    }
                }
                "new_reg_exp" => {
                    let RuntimeValue::RegExp { source, flags } = read(1)? else {
                        return Err(unsupported);
                    };
                    self.write(reg(0)?, realm.create_regex(&source, flags, inst.offset())?)?;
                }
                "put_getter_by_val" | "put_setter_by_val" => {
                    let enumerable = match inst.operands().nth(2).unwrap().raw {
                        ACCESSOR_ATTRIBUTE => true,
                        CLASS_ACCESSOR_ATTRIBUTES => false,
                        _ => return Err(unsupported),
                    };
                    realm.define_accessor(
                        read(0)?,
                        read(1)?,
                        read(3)?,
                        op == "put_setter_by_val",
                        enumerable,
                        inst.offset(),
                    )?;
                }
                "define_data_property" | "set_function_name" => {
                    let (key, value, attributes) = if op == "set_function_name" {
                        let name = object::Realm::function_name_for_key(&read(1)?)?;
                        (RuntimeValue::text("name"), name, FUNCTION_INFO_ATTRIBUTES)
                    } else {
                        let attributes = read(3)?
                            .as_scalar()
                            .and_then(Word::get_u32)
                            .ok_or_else(|| unsupported.clone())?;
                        (read(1)?, read(2)?, attributes)
                    };
                    if let Err(error) =
                        realm.define_data(&read(0)?, key, value, attributes, inst.offset())
                    {
                        return match error {
                            Error::Accessor(call) => Ok(Exit::Accessor {
                                offset: inst.offset(),
                                resume: pc,
                                dst: None,
                                call,
                            }),
                            error => Err(error),
                        };
                    }
                }
                "new_object" => self.write(reg(0)?, realm.create(None)?)?,
                "new_array_with_size" => {
                    let n = match read(1)?.try_to_number() {
                        Ok(n) => n,
                        Err(error) => {
                            return Err(bigint_thrown(realm, inst.offset(), error)?);
                        }
                    };
                    if n != (n as u32) as f64 {
                        return Err(Error::Property);
                    }
                    self.write(reg(0)?, realm.create(Some(n as u32))?)?;
                }
                "instanceof" => {
                    let offset = inst.offset();
                    let text = source
                        .expression_spans
                        .and_then(|spans| spans.get(&offset))
                        .and_then(|&(start, end)| source.text.get(start..end))
                        .unwrap_or_default();
                    let constructor = read(2)?;
                    let instance_frame = match constructor.object() {
                        Ok(object) if object.is_bound() || object.proxy_callable(false) => true,
                        // A C class instance answers through its get trap.
                        Ok(object) if object.embedding_class_target().is_some() => true,
                        Ok(object) if !object.is_proxy() => {
                            realm.has_custom_instance_hook(object)?
                        }
                        _ => false,
                    };
                    let value = read(1)?;
                    if !instance_frame
                        && let Some(result) =
                            realm.instance_of(&value, &constructor, offset, text, budget)?
                    {
                        self.write(reg(0)?, Word::from_bool(result).into())?;
                    } else {
                        return Ok(Exit::InstanceCheck {
                            offset,
                            resume: pc,
                            dst: reg(0)?,
                            constructor,
                            value,
                        });
                    }
                }
                "set_private_brand" | "check_private_brand" => {
                    use object::PrivateAccess;
                    let access = if op == "set_private_brand" {
                        PrivateAccess::InstallBrand
                    } else {
                        PrivateAccess::CheckBrand
                    };
                    realm.private_access(read(0)?, read(1)?, access, inst.offset(), source)?;
                }
                "get_private_name" | "has_private_name" | "put_private_name"
                | "has_private_brand" => {
                    use object::PrivateAccess;
                    let offset = inst.offset();
                    if op == "put_private_name" {
                        let access = match inst.operands().nth(3).map(|x| x.raw) {
                            Some(PRIVATE_SET) => PrivateAccess::Set(read(2)?),
                            Some(PRIVATE_DEFINE) => PrivateAccess::Define(read(2)?),
                            _ => return Err(unsupported),
                        };
                        realm.private_access(read(0)?, read(1)?, access, offset, source)?;
                    } else {
                        let access = if matches!(op, "has_private_name" | "has_private_brand") {
                            PrivateAccess::Has
                        } else {
                            PrivateAccess::Get
                        };
                        let value =
                            realm.private_access(read(1)?, read(2)?, access, offset, source)?;
                        self.write(reg(0)?, value)?;
                    }
                }
                "get_by_id"
                | "put_by_id"
                | "get_by_val"
                | "get_by_val_with_this"
                | "put_by_val_with_this"
                | "put_by_val_direct"
                | "put_by_val"
                | "del_by_val"
                | "in_by_val" => {
                    if let Some(table) = source.deferred
                        && matches!(
                            op,
                            "get_by_val" | "in_by_val" | "get_by_val_with_this" | "del_by_val"
                        )
                        // `get_by_val_with_this` has `this` before the key.
                        && let Some(body) = table.pending(
                            &read(1)?,
                            Some(&read(if op == "get_by_val_with_this" { 3 } else { 2 })?),
                        )
                    {
                        return Ok(Exit::Deferred {
                            offset: inst.offset(),
                            body,
                        });
                    }
                    if let Some(function) = source.block_id {
                        let site = PropertySite::new(function, inst.offset());
                        let get = matches!(op, "get_by_id" | "get_by_val");
                        let put = matches!(op, "put_by_id" | "put_by_val");
                        let contains = op == "in_by_val";
                        if get || put || contains {
                            let key_operand = if put { 1 } else { 2 };
                            let by_id = op.ends_with("_by_id");
                            let key_value: Option<RuntimeValue> = if by_id {
                                match inst.operands().nth(key_operand).map(|x| x.value) {
                                    Some(crate::bytecode::Value::Unsigned(index)) => {
                                        self.constants.get(index as usize).cloned().map(Into::into)
                                    }
                                    _ => None,
                                }
                            } else {
                                Some(read(key_operand)?)
                            };
                            if let Some(key_value) = key_value {
                                let key = if by_id {
                                    property_cache::constant_key_ref(&key_value)
                                } else {
                                    let key_reg = inst
                                        .register(key_operand)
                                        .ok_or_else(|| unsupported.clone())?;
                                    if key_reg >= FIRST_CONSTANT_REGISTER {
                                        property_cache::constant_key_ref(&key_value)
                                    } else {
                                        property_cache::value_key(&key_value)
                                    }
                                };
                                if let Some(key) = key {
                                    if get {
                                        if let Some(cache) = cache.as_deref_mut()
                                            && let Some(value) =
                                                cache.get(realm, site, &read(1)?, &key)?
                                        {
                                            self.write(reg(0)?, value)?;
                                            continue;
                                        }
                                    } else if put {
                                        if let Some(cache) = cache.as_deref_mut() {
                                            let base = read(0)?;
                                            let value = read(2)?;
                                            if cache.put(realm, site, &base, &key, value.clone())? {
                                                continue;
                                            }
                                        }
                                    } else if contains
                                        && let Some(cache) = cache.as_deref_mut()
                                        && let Some(present) =
                                            cache.contains(realm, site, &read(1)?, &key)?
                                    {
                                        self.write(reg(0)?, Word::from_bool(present).into())?;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    let mut typed_put = None;
                    let property_result = (|| -> Result<Option<RuntimeValue>, Error> {
                        let strict = || inst.operands().nth(3).is_some_and(|x| x.raw == 0);
                        let const_key = |operand_idx: usize| -> Result<RuntimeValue, Error> {
                            let Some(crate::bytecode::Value::Unsigned(index)) =
                                inst.operands().nth(operand_idx).map(|x| x.value)
                            else {
                                return Err(unsupported.clone());
                            };
                            let val: RuntimeValue = self
                                .constants
                                .get(index as usize)
                                .cloned()
                                .ok_or(Error::BadRegister(FIRST_CONSTANT_REGISTER + index as i32))?
                                .into();
                            Ok(val)
                        };
                        match op {
                            "in_by_val" => {
                                let base = read(1)?;
                                let RuntimeValue::Object(object) = &base else {
                                    let span = source
                                        .expression_spans
                                        .and_then(|spans| spans.get(&inst.offset()))
                                        .copied();
                                    let message = in_error_message(&base, source.text, span)?;
                                    let value = realm.exception(
                                        "TypeError",
                                        RuntimeValue::String(message.into()),
                                    )?;
                                    return Err(Error::Thrown {
                                        offset: inst.offset(),
                                        value,
                                    });
                                };
                                let key = read(2)?.in_key().map_err(|error| match error {
                                    Error::Unsupported { .. } => Error::Unsupported {
                                        offset: inst.offset(),
                                        opcode: "op_in_by_val",
                                    },
                                    error => error,
                                })?;
                                if object.is_proxy() {
                                    return object.proxy_query(key, false, false, false).map(Some);
                                }
                                if let Some(proxy) = object.has_proxy(&key)? {
                                    return proxy.proxy_query(key, false, false, false).map(Some);
                                }
                                Ok(Some(Word::from_bool(object.has(key)?).into()))
                            }
                            "get_by_val_with_this" => realm
                                .super_property(&read(1)?, read(2)?, &read(3)?)
                                .map(Some),
                            "get_by_id" => {
                                let key = const_key(2)?;
                                realm.read_property(&read(1)?, &key).map(Some)
                            }
                            "get_by_val" => {
                                let base = read(1)?;
                                let key = read(2)?;
                                if let RuntimeValue::Object(object) = &base
                                    && let RuntimeValue::Scalar(word) = &key
                                    && let Some(value) = object.get_own_element(*word)?
                                {
                                    Ok(Some(value))
                                } else {
                                    realm.read_property(&base, &key).map(Some)
                                }
                            }
                            "put_by_val_with_this" => {
                                let strict = inst.operands().nth(4).unwrap().raw == 0;
                                read(0)?.object()?.put_with_receiver(
                                    read(2)?.key()?,
                                    read(3)?,
                                    read(1)?,
                                    strict,
                                )?;
                                Ok(None)
                            }
                            "put_by_id" | "put_by_val_direct" | "put_by_val" => {
                                let base = read(0)?;
                                if base.as_scalar().is_some_and(Word::is_undefined_or_null) {
                                    return Err(Error::Property);
                                }
                                let (key_val, direct, is_strict) = if op == "put_by_id" {
                                    let Some(crate::bytecode::Value::PutByIdFlags {
                                        direct,
                                        strict: is_strict,
                                    }) = inst.operands().nth(3).map(|x| x.value)
                                    else {
                                        return Err(unsupported.clone());
                                    };
                                    (const_key(1)?, direct, is_strict)
                                } else {
                                    (read(1)?, op == "put_by_val_direct", strict())
                                };
                                if !direct
                                    && let RuntimeValue::Object(object) = &base
                                    && let RuntimeValue::Scalar(word) = &key_val
                                    && object.set_own_element(*word, &read(2)?)?
                                {
                                    return Ok(None);
                                }
                                if direct
                                    && let RuntimeValue::Object(object) = &base
                                    && let RuntimeValue::Scalar(word) = &key_val
                                    && object.put_direct_element(*word, &read(2)?)?
                                {
                                    return Ok(None);
                                }
                                if direct
                                    && let RuntimeValue::Object(object) = &base
                                    && let RuntimeValue::String(units) = &key_val
                                    && object.put_direct_units(units, read(2)?)?
                                {
                                    return Ok(None);
                                }
                                let key = key_val.key()?;
                                let value = read(2)?;
                                if !direct
                                    && let RuntimeValue::Object(object) = &base
                                    && object.typed_element_needs_conversion(&key, &value)
                                {
                                    // The key is already converted. The frame
                                    // converts the object value and repeats the
                                    // store with the caller's strictness.
                                    typed_put = Some((
                                        base,
                                        RuntimeValue::String(
                                            key.as_string().ok_or(Error::Property)?.into(),
                                        ),
                                        value,
                                        is_strict,
                                    ));
                                    return Ok(None);
                                }
                                if let RuntimeValue::Object(object) = base {
                                    object.put(key, value, direct, is_strict)?;
                                } else if !direct {
                                    realm.put_primitive(&base, &key, value, is_strict)?;
                                } else if is_strict {
                                    return Err(Error::Property);
                                }
                                Ok(None)
                            }
                            _ => {
                                let base = read(1)?;
                                // The base rejects the reference before the
                                // key conversion hooks run.
                                if base.as_scalar().is_some_and(Word::is_undefined_or_null) {
                                    return Err(Error::Property);
                                }
                                let key = read(2)?.key()?;
                                let removed = if let RuntimeValue::Object(object) = &base
                                    && object.is_proxy()
                                {
                                    object
                                        .proxy_query(key, true, strict(), false)?
                                        .as_scalar()
                                        .and_then(Word::as_bool)
                                        .ok_or(Error::Heap)?
                                } else {
                                    base.delete_key(key)?
                                };
                                if !removed && strict() {
                                    realm.refuse("TypeError", "Unable to delete property.");
                                    return Err(Error::Property);
                                }
                                Ok(Some(Word::from_bool(removed).into()))
                            }
                        }
                    })();
                    if let Some((base, key, value, strict)) = typed_put {
                        return Ok(Exit::TypedElementPut {
                            offset: inst.offset(),
                            resume: pc,
                            base,
                            key,
                            value,
                            strict,
                        });
                    }
                    match property_result {
                        Err(Error::Accessor(call)) => {
                            return Ok(Exit::Accessor {
                                offset: inst.offset(),
                                resume: pc,
                                dst: if call.argument.is_some() {
                                    None
                                } else {
                                    Some(reg(0)?)
                                },
                                call,
                            });
                        }
                        Ok(Some(result)) => self.write(reg(0)?, result)?,
                        Ok(None) => {}
                        Err(Error::Property) => {
                            let offset = inst.offset();
                            let value = if matches!(
                                op,
                                "get_by_id"
                                    | "put_by_id"
                                    | "get_by_val"
                                    | "put_by_val"
                                    | "del_by_val"
                            ) && let base =
                                read(usize::from(!matches!(op, "put_by_id" | "put_by_val")))?
                                && base.as_scalar().is_some_and(Word::is_undefined_or_null)
                                && let Some(text) = source
                                    .expression_spans
                                    .and_then(|spans| spans.get(&offset))
                                    .and_then(|&(start, end)| source.text.get(start..end))
                            {
                                let text = String::from_utf16_lossy(text);
                                realm.exception(
                                    "TypeError",
                                    RuntimeValue::text(&format!(
                                        "{base} is not an object (evaluating '{text}')"
                                    )),
                                )?
                            } else {
                                realm.property_error()?
                            };
                            return Err(Error::Thrown { offset, value });
                        }
                        Err(Error::Unsupported { opcode, .. }) => {
                            return Err(Error::Unsupported {
                                offset: inst.offset(),
                                opcode,
                            });
                        }
                        Err(error) => return Err(error),
                    }
                }
                "nop" => {}
                "enter" => {
                    if source.tiering_active {
                        #[cfg(feature = "baseline-jit")]
                        if let Some(profile) = source.profile
                            && source.block_id.is_some()
                        {
                            profile.record_entry_visit(source.block_id.flatten());
                        }
                    }
                    if let Some(counter) = source.warm_up {
                        counter.observe(crate::tiering::Event::Entry, inst.offset());
                    }
                    self.locals.fill(T::from(Word::UNDEFINED));
                }
                "loop_hint" => {
                    // This compiler-generated profiling hint falls through.
                    // The loop branch still spends a step, so even an empty
                    // loop consumes budget. Raw streams pay for every opcode.
                    *budget += 1;
                    if source.tiering_active {
                        #[cfg(feature = "baseline-jit")]
                        if let Some(profile) = source.profile
                            && source.block_id.is_some()
                        {
                            profile.record_loop_hint_visit(source.block_id.flatten());
                        }
                    }
                    if let Some(counter) = source.warm_up {
                        counter.observe(crate::tiering::Event::Loop, inst.offset());
                        if source.tiering_active {
                            #[cfg(feature = "baseline-jit")]
                            let baseline_osr_ready = source.enable_loop_osr
                                && (source.force_loop_osr || counter.opportunity().is_some())
                                && !source
                                    .osr_attempted
                                    .contains(&(inst.offset(), OsrTier::Baseline));
                            #[cfg(all(feature = "dfg-tier", not(feature = "baseline-jit")))]
                            let baseline_osr_ready = false;
                            #[cfg(feature = "dfg-tier")]
                            let dfg_osr_ready = source.enable_dfg_loop_osr
                                && counter.upper_opportunity().is_some()
                                && !source
                                    .osr_attempted
                                    .contains(&(inst.offset(), OsrTier::Dfg));
                            #[cfg(all(feature = "baseline-jit", not(feature = "dfg-tier")))]
                            let dfg_osr_ready = false;
                            #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
                            if baseline_osr_ready || dfg_osr_ready {
                                return Ok(Exit::LoopOsr {
                                    offset: inst.offset(),
                                    resume: pc,
                                });
                            }
                        }
                    }
                }
                "inc" | "dec" => {
                    // A wrapper increments the number or BigInt it holds.
                    let value = read(0)?.wasm_operand()?;
                    // Any other object converts in place, and the step then
                    // runs on the primitive. The operand keeps the object if
                    // the conversion or the step fails.
                    if value.is_object_like() {
                        return Ok(Exit::Conversion {
                            frame: BuiltinFrame::ToNumericForUpdate(op == "inc"),
                            offset: inst.offset(),
                            resume: inst.offset(),
                            dst: reg(0)?,
                            branch: None,
                            also: None,
                            operands: vec![value],
                        });
                    }
                    let result = match &value {
                        RuntimeValue::BigInt(number) => {
                            match bigint::increment(number, op == "inc") {
                                Ok(value) => value,
                                Err(error) => {
                                    return Err(bigint_thrown(realm, inst.offset(), error)?);
                                }
                            }
                        }
                        _ => {
                            let n = match value.try_to_number() {
                                Ok(n) => n,
                                Err(error) => {
                                    return Err(bigint_thrown(realm, inst.offset(), error)?);
                                }
                            };
                            Word::from_number_purified(if op == "inc" { n + 1.0 } else { n - 1.0 })
                                .into()
                        }
                    };
                    self.write(reg(0)?, result)?;
                }
                _ if op.starts_with('j') => {
                    let take = match op {
                        "jmp" => true,
                        "jtrue" => read(0)?.truthy(),
                        "jfalse" => !read(0)?.truthy(),
                        "jeq_null" | "jundefined_or_null" => {
                            read(0)?.as_scalar().is_some_and(Word::is_undefined_or_null)
                        }
                        "jneq_null" | "jnundefined_or_null" => {
                            !read(0)?.as_scalar().is_some_and(Word::is_undefined_or_null)
                        }
                        _ => {
                            let (a, b) = (read(0)?, read(1)?);
                            // An object converts through its hooks, in a frame
                            // that gives the truth of the comparison. The
                            // negated jumps take the branch on false, which
                            // is also what a NaN gives.
                            let frame = match op {
                                "jeq" | "jneq" if a.equality_converts(&b) => {
                                    Some((BuiltinFrame::Equal, op == "jeq"))
                                }
                                "jless" | "jnless" => Some((BuiltinFrame::Less, op == "jless")),
                                "jlesseq" | "jnlesseq" => {
                                    Some((BuiltinFrame::LessEq, op == "jlesseq"))
                                }
                                "jgreater" | "jngreater" => {
                                    Some((BuiltinFrame::Greater, op == "jgreater"))
                                }
                                "jgreatereq" | "jngreatereq" => {
                                    Some((BuiltinFrame::GreaterEq, op == "jgreatereq"))
                                }
                                _ => None,
                            };
                            if let Some((frame, when)) = frame
                                && (frame == BuiltinFrame::Equal
                                    || a.is_object_like()
                                    || b.is_object_like())
                            {
                                let target = inst.branch_target(lookup)?.ok_or(unsupported)?;
                                return Ok(Exit::Conversion {
                                    frame,
                                    offset: inst.offset(),
                                    resume: pc,
                                    dst: 0,
                                    branch: Some((target, when)),
                                    also: None,
                                    operands: vec![a, b],
                                });
                            }
                            a.compare(&op[1..], &b)?
                                .ok_or_else(|| unsupported.clone())?
                        }
                    };
                    if take {
                        pc = inst.branch_target(lookup)?.ok_or(unsupported)?;
                    }
                }
                _ => {
                    let dst = reg(0)?;
                    let a = read(1)?;
                    // These convert their operand to a number or a BigInt first.
                    // An object operand of `~`, `-` or an update goes to a frame
                    // instead, which also reads a WebAssembly global as the
                    // value it holds.
                    let a = if matches!(op, "to_number" | "unsigned") {
                        a.wasm_operand()?
                    } else {
                        a
                    };
                    let value = match op {
                        "mov" => a,
                        "typeof" => a.type_name(),
                        "is_object" => Word::from_bool(matches!(
                            a,
                            RuntimeValue::Object(_) | RuntimeValue::RegExp { .. }
                        ))
                        .into(),
                        "is_callable" => Word::from_bool(matches!(
                            a, RuntimeValue::Object(ref object) if object.is_callback()
                        ))
                        .into(),
                        "get_prototype_of" => realm.parent(&a)?,
                        // A symbol key keeps its identity. Other primitives
                        // become strings. Object coercion can run user code.
                        "to_property_key" if matches!(a, RuntimeValue::Symbol(_)) => a,
                        "to_property_key"
                            if a.is_string_like() || a.as_scalar().is_some() || a.is_bigint() =>
                        {
                            a.to_js_string()
                        }
                        "to_property_key" => return Err(unsupported),
                        "to_string" if let Some(text) = realm.plain_date_string(&a)? => text,
                        "to_string" if a.is_object_like() => {
                            return Ok(Exit::Conversion {
                                frame: BuiltinFrame::Substitution,
                                offset: inst.offset(),
                                resume: pc,
                                dst,
                                branch: None,
                                also: None,
                                operands: vec![a],
                            });
                        }
                        "to_string" => a.intrinsic_string()?.ok_or_else(|| unsupported.clone())?,
                        "negate" | "to_numeric" if a.is_object_like() => {
                            let (frame, also) = if op == "negate" {
                                (BuiltinFrame::Negate, None)
                            } else {
                                // An update whose operand is its own result
                                // register steps it right after this.
                                let operand = reg(1)?;
                                let next = bytecode::decode_at(stream, pc)?;
                                let name = next.opcode().name;
                                let steps = matches!(name, "op_inc" | "op_dec")
                                    && next.register(0) == Some(operand);
                                let frame = if steps {
                                    BuiltinFrame::ToNumericForUpdate(name == "op_inc")
                                } else {
                                    BuiltinFrame::ToNumeric
                                };
                                (frame, Some(operand))
                            };
                            return Ok(Exit::Conversion {
                                frame,
                                offset: inst.offset(),
                                resume: pc,
                                dst,
                                branch: None,
                                also,
                                operands: vec![a],
                            });
                        }
                        "negate" => match &a {
                            RuntimeValue::BigInt(number) => bigint::negate(number),
                            _ => Word::from_number_purified(-a.try_to_number()?).into(),
                        },
                        "not" => Word::from_bool(!a.truthy()).into(),
                        "bitnot" if a.is_object_like() => {
                            return Ok(Exit::Conversion {
                                frame: BuiltinFrame::BitNot,
                                offset: inst.offset(),
                                resume: pc,
                                dst,
                                branch: None,
                                also: None,
                                operands: vec![a],
                            });
                        }
                        "bitnot" => match &a {
                            RuntimeValue::BigInt(number) => match bigint::bitnot(number) {
                                Ok(value) => value,
                                Err(error) => {
                                    return Err(bigint_thrown(realm, inst.offset(), error)?);
                                }
                            },
                            _ => Word::from_i32(!to_int32(a.try_to_number()?)).into(),
                        },
                        "to_number" => match &a {
                            RuntimeValue::BigInt(_) => {
                                return Err(bigint_thrown(
                                    realm,
                                    inst.offset(),
                                    bigint::to_number_error(),
                                )?);
                            }
                            _ => Word::from_number_purified(a.try_to_number()?).into(),
                        },
                        // ToNumeric keeps BigInt values; Number conversion is
                        // only for the other primitives.
                        "to_numeric" if a.is_bigint() => a,
                        "to_numeric" => Word::from_number_purified(a.try_to_number()?).into(),
                        "unsigned" => match &a {
                            RuntimeValue::BigInt(_) => {
                                return Err(bigint_thrown(
                                    realm,
                                    inst.offset(),
                                    bigint::to_number_error(),
                                )?);
                            }
                            _ => Word::from_u32(to_uint32(a.try_to_number()?)).into(),
                        },
                        "eq_null" | "is_undefined_or_null" => {
                            Word::from_bool(a.as_scalar().is_some_and(Word::is_undefined_or_null))
                                .into()
                        }
                        "neq_null" => {
                            Word::from_bool(!a.as_scalar().is_some_and(Word::is_undefined_or_null))
                                .into()
                        }
                        "is_boolean" => {
                            Word::from_bool(a.as_scalar().is_some_and(Word::is_boolean)).into()
                        }
                        "is_number" => {
                            Word::from_bool(a.as_scalar().is_some_and(Word::is_number)).into()
                        }
                        _ => {
                            let b = read(2)?;
                            // Raw frames have no linked profile table. Observe operands
                            // before coercion even when the operation subsequently throws.
                            let profile = if !source.arithmetic_profiles.is_empty()
                                && inst
                                    .opcode()
                                    .operands
                                    .get(3)
                                    .is_some_and(|slot| slot.name == "profileIndex")
                            {
                                let index = inst
                                    .operands()
                                    .nth(3)
                                    .ok_or_else(|| unsupported.clone())?
                                    .raw;
                                let slot = source
                                    .arithmetic_profiles
                                    .get(index as usize)
                                    .ok_or_else(|| unsupported.clone())?;
                                slot.operands(&a, &b);
                                Some(slot)
                            } else {
                                None
                            };
                            // An object converts through its hooks, in a frame.
                            let converting = match op {
                                "less" => Some(BuiltinFrame::Less),
                                "lesseq" => Some(BuiltinFrame::LessEq),
                                "greater" => Some(BuiltinFrame::Greater),
                                "greatereq" => Some(BuiltinFrame::GreaterEq),
                                "sub" => Some(BuiltinFrame::Subtract),
                                "mul" => Some(BuiltinFrame::Multiply),
                                "div" => Some(BuiltinFrame::Divide),
                                "mod" => Some(BuiltinFrame::Remainder),
                                "pow" => Some(BuiltinFrame::Exponent),
                                "bitand" => Some(BuiltinFrame::BitAnd),
                                "bitor" => Some(BuiltinFrame::BitOr),
                                "bitxor" => Some(BuiltinFrame::BitXor),
                                "lshift" => Some(BuiltinFrame::ShiftLeft),
                                "rshift" => Some(BuiltinFrame::ShiftRight),
                                "urshift" => Some(BuiltinFrame::UnsignedShiftRight),
                                _ => None,
                            };
                            // The parser of the pinned engine turns a
                            // multiplication by the literal 1 into a unary
                            // plus, which converts one operand to a number.
                            let by_one = |i| {
                                reg(i).is_ok_and(|r| r >= FIRST_CONSTANT_REGISTER)
                                    && read(i).is_ok_and(|v| {
                                        v.as_scalar().and_then(Word::as_number) == Some(1.0)
                                    })
                            };
                            if let Some(frame) = converting
                                && (a.is_object_like() || b.is_object_like())
                            {
                                let (frame, operands) = match (frame, by_one(1), by_one(2)) {
                                    (BuiltinFrame::Multiply, _, true) => {
                                        (BuiltinFrame::ToNumber, vec![a])
                                    }
                                    (BuiltinFrame::Multiply, true, _) => {
                                        (BuiltinFrame::ToNumber, vec![b])
                                    }
                                    _ => (frame, vec![a, b]),
                                };
                                return Ok(Exit::Conversion {
                                    frame,
                                    offset: inst.offset(),
                                    resume: pc,
                                    dst,
                                    branch: None,
                                    also: None,
                                    operands,
                                });
                            }
                            if op == "add" && (a.is_object_like() || b.is_object_like()) {
                                return Ok(Exit::Conversion {
                                    frame: BuiltinFrame::Addition,
                                    offset: inst.offset(),
                                    resume: pc,
                                    dst,
                                    branch: None,
                                    also: None,
                                    operands: vec![a, b],
                                });
                            }
                            if matches!(op, "eq" | "neq") && a.equality_converts(&b) {
                                return Ok(Exit::Conversion {
                                    frame: if op == "eq" {
                                        BuiltinFrame::Equal
                                    } else {
                                        BuiltinFrame::NotEqual
                                    },
                                    offset: inst.offset(),
                                    resume: pc,
                                    dst,
                                    branch: None,
                                    also: None,
                                    operands: vec![a, b],
                                });
                            }
                            match a.binary(op, &b) {
                                Ok(Some(value)) => {
                                    if let Some(profile) = profile {
                                        profile.result(&a, &b, &value);
                                    }
                                    value
                                }
                                Ok(None) => return Err(unsupported),
                                Err(Error::StringOverflow) => {
                                    let value = realm.exception(
                                        "RangeError",
                                        RuntimeValue::text("Out of memory"),
                                    )?;
                                    return Err(Error::Thrown {
                                        offset: inst.offset(),
                                        value,
                                    });
                                }
                                Err(error) => {
                                    // The unary plus names the conversion.
                                    let error = if op == "mul"
                                        && matches!(error, Error::BigIntType(_))
                                        && (by_one(1) || by_one(2))
                                    {
                                        bigint::to_number_error()
                                    } else {
                                        error
                                    };
                                    return Err(bigint_thrown(realm, inst.offset(), error)?);
                                }
                            }
                        }
                    };
                    self.write(dst, value)?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(code: &[u8], constants: &[Word]) -> Result<Word, Error> {
        Frame {
            locals: &mut [Word::EMPTY; 2],
            arguments: &[],
            constants,
            jumps: &Default::default(),
        }
        .execute(code, 100)
    }
    #[test]
    fn count_and_branch() {
        // r0 = 0; do { r0++ } while (r0 < 10); return r0
        let stream = [135, 147, 255, 16, 183, 255, 0, 84, 255, 17, 253, 107, 255];
        assert_eq!(
            run(&stream, &[Word::from_i32(0), Word::from_i32(10)]),
            Ok(Word::from_i32(10))
        );
    }
    #[test]
    fn arithmetic_and_coercion() {
        let sum = [161, 255, 16, 17, 0, 0, 107, 255];
        assert_eq!(run(&sum, &[Word::TRUE, Word::NULL]), Ok(Word::from_i32(1)));
        assert_eq!(
            run(&sum, &[Word::from_i32(i32::MAX), Word::TRUE])
                .unwrap()
                .as_number(),
            Some(2147483648.)
        );
        let shift = [160, 255, 16, 17, 194, 254, 255, 0, 107, 254];
        assert_eq!(
            run(&shift, &[Word::from_i32(-1), Word::from_i32(32)])
                .unwrap()
                .get_u32(),
            Some(u32::MAX)
        );
        assert_eq!(
            run(&[185, 255, 16, 0, 0, 107, 255], &[Word::NULL])
                .unwrap()
                .as_number()
                .unwrap()
                .to_bits(),
            (-0.0f64).to_bits()
        );
    }
    #[test]
    fn reject_invalid_frames_and_loops() {
        assert_eq!(
            run(&[107, 16], &[]),
            Err(Error::BadRegister(FIRST_CONSTANT_REGISTER))
        );
        assert!(matches!(
            run(&[107, 16], &[Word::EMPTY]),
            Err(Error::InvalidValue(_))
        ));
        assert!(matches!(
            run(&[72, 1, 107, 255], &[]),
            Err(Error::Decode(_))
        ));
        assert_eq!(run(&[130, 72, 255], &[]), Err(Error::BudgetExceeded(0)));
    }
}
