// SPDX-License-Identifier: BSD-3-Clause
// Adapted call emission from WebKit Source/JavaScriptCore/bytecompiler/
// BytecodeGenerator.cpp. See compiler/WEBKIT-LICENSES for the original terms.
//! Compile scripts to the pinned JSC instruction format.
//!
//! Each expression evaluates into a constant or a fresh local. In particular,
//! a load of a mutable binding must survive side effects in the right operand.
//! Non-escaping declarations, immediately invoked functions and const-bound
//! literals use static links to live lexical parents. Outer variables stay in
//! their defining registers. Reads and writes in a potentially uninitialized
//! scope check the binding at runtime, including calls through a lexical name.
//! Only simple sloppy calls map parameters to arguments. Defaults, rest
//! and destructuring use a separate parameter scope. Ordinary functions
//! with these forms have an independent arguments object.
//! Parameter, binding and assignment patterns share iterator stepping
//! and object rest copies, including enumerable symbol keys.
//! Arrows inherit the surrounding binding. Escaping function expressions
//! retain lexical frames. Block functions are instantiated on entry. Sloppy
//! aliases are copied at the declaration. Captured loop locals retain earlier
//! iterations under the stack budget. Mapped arguments expose the original
//! callee. Sloppy functions that observe this convert the raw receiver
//! once in the callee's realm, before parameter defaults or suspension.
//! String wrappers also charge the execution budget per UTF-16 index.
//! Direct eval uses the caller's lexical addresses. Indirect eval and
//! Function use the realm's script scope. Eval and Function source is limited to
//! 16,384 UTF-16 units, including the Function wrapper. Compiled code is
//! local to one execution and shares its call stack and instruction budget.
//! The standalone shell exposes `createGlobalObject()`. Up to 32 globals,
//! including the entry global, remain rooted for one execution. Creating a
//! global costs 256 budget units. Globals share the heap, symbol registry,
//! VM limits and job queue. A foreign eval uses its defining global and
//! creates a fresh lexical scope. Sloppy var and function declarations
//! persist as global properties. Closures retain eval lexical bindings.
//! The embedding entry point excludes the shell helper.
//!
//! Cross-realm calls support script functions, eval, Function and the
//! represented intrinsic constructors. Some builtins only have direct
//! bytecode forms. Dynamically borrowed virtual methods and
//! host callbacks used as Promise handlers have limited support.
//! Only [compile_with_loader] exposes a host-supplied `load` capability.
//! It reads at most 128 resources, 256 KiB of UTF-8 each, 2 MiB total,
//! with at most 16 simultaneously active script loads. Each load charges
//! the original budget for the request, source, compilation and execution.
//! Ordinary object literal methods allocate script functions with the
//! enclosing lexical environment. Member calls retain the receiver and
//! selected method across argument evaluation. Optional chains branch before
//! computed keys or arguments and retain the receiver for grouped calls.
//! Known intrinsic names fall back to host dispatch when no script property
//! shadows them.
//! Literal getters and setters use ordinary call frames. Computed method
//! and accessor keys support primitive values including symbols.
//! Script construction snapshots the callee before arguments, then uses
//! the current prototype for the receiver. Reflect.construct reads the
//! array-like argument list before looking up the new target's prototype.
//! Ordinary functions and classes can construct. Arrows and concise methods cannot.
//! Class declarations and expressions support strict constructors, methods
//! and accessors. Derived constructors forward new.target and initialize this
//! on a successful super call. Field keys are evaluated during definition.
//! Static fields and blocks run in source order. Super operations use the
//! defining home object. Native bases are limited to Array, Promise,
//! Number, Boolean and String. Private
//! methods and accessors share a class brand, data fields have individual slots.
//! Promise executors and microtasks run on the same VM with a shared
//! instruction budget. Async calls start synchronously. Await suspends the
//! lexical frame and resumes it at the yield site from a promise reaction.
//! For-await-of awaits the results of async iterator methods. For
//! synchronous sources a private async frame also awaits each value,
//! including the value returned by a synchronous close hook.
//! The script checkpoint drains the FIFO on return or uncaught throw.
//! Promise combinators use synchronous iterator callbacks, retaining input
//! order for results and rejection reasons. Promise chains honor species.
//! Only ordinary instanceof is supported, without custom Symbol.hasInstance.
//! Blocks target the Rust interpreter, without native VM metadata.
//!
//! [Script::execute_value] and [Script::execute_value_with_output] expose
//! string and object completions. [Script::execute] and [Script::execute_with_output]
//! retain the scalar interface. Short concatenations stay flat and larger
//! results use a persistent rope bounded by JavaScriptCore's JSString::MaxLength.
//! For-in snapshots enumerable string keys and rechecks each before use.
//! Generator calls bind parameters eagerly and park until next. Resumes
//! share the VM stack and budget, including delegated iterator calls.
//! For-of, array patterns and spread support synchronous generators and
//! generator-valued Symbol.iterator methods alongside intrinsic arrays,
//! arguments, strings, numeric typed arrays, Map, Set and their iterators.
//! Spread in array literals, script calls and construction is bounded to
//! 2^20 output slots. Other custom iterators and spread into
//! statically dispatched host calls and constructors are unsupported.
//! Object rest copies enumerable own string keys, with work charged to the
//! instruction and key snapshot budgets.
//! Date is described in the `date` module: UTC always, local time with `system-icu`.
//! ArrayBuffer, the numeric typed arrays and DataView are heap objects over shared, bounded
//! storage; see `interpreter::object::typed` for what they support.

mod arguments;
mod layout;
mod link_cache;
pub use link_cache::ScriptBindings;
mod lazy;
pub(crate) use builtins::MAX_UNITS as MAX_STRING_UNITS;
pub use layout::{BlockLayout, ExpressionRange, HandlerLayout, LinkedSite, SourceRegion};
pub use layout::{LinkError, SourcePoint, TierMap, TierSite};
pub(crate) use lazy::DeferredFunctions;
pub use lazy::{FunctionKey, ReparsableScript};
mod array_at;
mod array_concat;
mod array_copy_by;
mod array_copy_within;
mod array_fill;
mod array_flat;
mod array_from;
mod array_includes;
mod array_index_of;
mod array_iteration;
mod array_join;
mod array_last_index_of;
mod array_locale;
mod array_predicate;
mod array_push_pop;
mod array_reverse;
mod array_shift_unshift;
mod array_slice;
mod array_sort_access;
mod array_splice;
mod array_static;
mod bigint_as_n;
mod bigint_to_string;
mod bind;
mod bindings;
mod block_functions;
mod builtins;
pub(crate) use builtins::WasmModuleStep;
mod classes;
mod conversion;
mod date;
mod pending;
pub(crate) use pending::ModuleSession;
mod destructuring;
mod direct;
mod dynamic_names;
mod enumeration;
mod errors;
mod eval;
mod eval_bindings;
mod finally;
mod from_entries;
mod generator;
mod group_by;
mod hot_blocks;
mod intl;
mod intrinsics;
mod iterator_helpers;
mod set_superset;
pub(crate) mod temporal;
mod typed;
pub use hot_blocks::{BaselineCandidate, DfgCandidate, LoopLivenessError};
mod atomics;
mod import_options;
mod json_builtins;
mod map_upsert;
pub(crate) mod math_builtins;
mod methods;
mod modules;
mod object_assign;
mod object_builtins;
mod object_define_property;
mod object_enumerable;
mod object_spread;
mod private;
mod properties;
mod proxy;
mod regex_compile;
mod regex_flags_getter;
mod regex_literal;
mod regex_protocol;
mod regex_test;
mod regex_to_string;
mod replace;
mod resources;
mod shared;
mod shell;
mod spread;
mod string_at;
mod string_raw;
mod sum_precise;
mod switch;
mod templates;
mod uri;
mod wasm_builtins;
use bindings::{Binding, Entry, Scope};
pub(crate) use builtins::ArrayNextStep;
use builtins::{Builtin, Host};
use classes::InferredName;

use crate::bytecode::{
    FIRST_CONSTANT_REGISTER, OPCODES,
    Value::{self, Int, Register, Unsigned},
};
use crate::emitter::{Bytecode, EmitError, Emitter, Label};
pub use crate::interpreter::RuntimeValue;
use crate::interpreter::{
    self, Block, CallKind, Callee, FIRST_ARGUMENT, FunctionKind, GroupByKind,
};
use crate::parser::{
    self, AssignOp, BinaryOp, DeclKind, Declaration, ExprId, ExprKind, ForInit, Program, StmtId,
    StmtKind, UnaryOp, UpdateOp,
};
use crate::values::ValueBits as Word;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-local identity for one compiled [`Script`]. Reports use it with a
/// function index so IDs stay stable for the life of the script.
static NEXT_TIER_SCRIPT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub enum Error {
    Parse(parser::ParseError),
    Unsupported {
        offset: usize,
        feature: &'static str,
    },
    Binding {
        offset: usize,
        name: String,
    },
    Limit,
    Emit(EmitError),
}

impl From<EmitError> for Error {
    fn from(e: EmitError) -> Self {
        Self::Emit(e)
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Opt-in shell resource provider. The caller is the entry source URL or
/// the identifier returned for the defining file (including through eval).
/// Implementations must bound I/O before reading, and authorize each request.
/// None means unavailable. The engine itself never opens a path.
pub trait ScriptLoader {
    fn load(
        &self,
        caller: &str,
        request: &str,
        caller_relative: bool,
        byte_limit: usize,
    ) -> Option<(String, String)>;
}

/// Completion and interpreter property-cache evidence for one run.
#[derive(Debug)]
pub struct PropertyCacheRun {
    /// The normal completion or execution error.
    pub result: std::result::Result<RuntimeValue, interpreter::Error>,
    /// Cached and slow-path counters.
    pub stats: interpreter::PropertyCacheStats,
    /// Retained site events when tracing was requested.
    pub events: Vec<interpreter::PropertyCacheEvent>,
}

/// The completion value of a run with typed host functions and the counters of
/// its calls to them.
#[derive(Debug, Clone, PartialEq)]
pub struct HostRun {
    pub value: RuntimeValue,
    pub stats: crate::domjit::DirectStats,
}

pub struct Script {
    #[cfg(feature = "baseline-jit")]
    chain_inputs: HashMap<usize, ChainInput>,
    loader: Option<std::rc::Rc<dyn ScriptLoader>>,
    main: Block<Builtin>,
    functions: Vec<Block<Builtin>>,
    // Builtins quote the text of the call that failed in their messages.
    source: Arc<[u16]>,
    source_url: String,
    tier_id: u64,
}

/// Read-only view of one compiled bytecode block (entry script or nested
/// function), exposing its bytecode, constant pool, frame bounds and
/// arithmetic profile table.
#[derive(Clone, Copy)]
pub struct BlockView<'a> {
    code: &'a Bytecode,
    constants: &'a [RuntimeValue],
    locals: usize,
    parameters: usize,
    arithmetic_profiles: &'a [interpreter::BinaryArithProfile],
    #[cfg(feature = "baseline-jit")]
    calls: Option<&'a HashMap<usize, (i32, Callee<Builtin>)>>,
}

impl std::fmt::Debug for BlockView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockView")
            .field("code", &self.code)
            .field("constants", &self.constants)
            .field("locals", &self.locals)
            .field("parameters", &self.parameters)
            .field("arithmetic_profiles", &self.arithmetic_profiles)
            .finish()
    }
}

#[cfg(feature = "baseline-jit")]
/// A call of a block that native code may answer itself on an array it holds a copy of, when
/// the array and its prototypes are such that the call would find the original method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayCall {
    /// The question whether `push` or `pop` is a function of script: the first argument is the
    /// name, the second the receiver.
    HasMethod,
    /// The step that appends its argument to the receiver, the first argument.
    Push,
    /// The step that removes the last element of the receiver, the first argument.
    Pop,
}

impl<'a> BlockView<'a> {
    /// Construct a read-only block view from explicit parts.
    #[must_use]
    pub const fn new(
        code: &'a Bytecode,
        constants: &'a [RuntimeValue],
        locals: usize,
        parameters: usize,
        arithmetic_profiles: &'a [interpreter::BinaryArithProfile],
    ) -> Self {
        Self {
            code,
            constants,
            locals,
            parameters,
            arithmetic_profiles,
            #[cfg(feature = "baseline-jit")]
            calls: None,
        }
    }

    fn from_block(block: &'a Block<Builtin>) -> Self {
        Self {
            code: &block.code,
            constants: &block.constants,
            locals: block.locals,
            parameters: block.parameters,
            arithmetic_profiles: &block.arithmetic_profiles,
            #[cfg(feature = "baseline-jit")]
            calls: Some(&block.calls),
        }
    }

    /// Whether the `op_call` at `pc` is the compiler's `Host::CheckMethod`
    /// callability guard.
    #[cfg(feature = "baseline-jit")]
    #[must_use]
    pub(crate) fn is_check_method_call(&self, pc: usize) -> bool {
        matches!(
            self.calls.and_then(|map| map.get(&pc)),
            Some((
                _,
                Callee::Host(Builtin {
                    host: Host::CheckMethod,
                    ..
                })
            ))
        )
    }

    /// Whether the `op_call` at `pc` is `Host::HasMethod { home: Some(Array), optional: false }`
    /// preceding a shared Array/String method call (`includes`, `indexOf`, etc.).
    #[cfg(feature = "baseline-jit")]
    #[must_use]
    pub(crate) fn is_shared_has_method_call(&self, pc: usize) -> bool {
        matches!(
            self.calls.and_then(|map| map.get(&pc)),
            Some((
                _,
                Callee::Host(Builtin {
                    host: Host::HasMethod {
                        home: Some(interpreter::PrototypeKind::Array),
                        optional: false,
                    } | Host::HasSearchMethod { optional: false },
                    ..
                })
            ))
        )
    }

    /// Whether the `op_call` at `pc` is `Host::TypedMethodNeedsScript(_)`
    /// guarding a TypedArray/String shared method (`includes`, `indexOf`, etc.).
    #[cfg(feature = "baseline-jit")]
    #[must_use]
    pub(crate) fn is_typed_method_needs_script_call(&self, pc: usize) -> bool {
        matches!(
            self.calls.and_then(|map| map.get(&pc)),
            Some((
                _,
                Callee::Host(Builtin {
                    host: Host::TypedMethodNeedsScript(_),
                    ..
                })
            ))
        )
    }

    /// Whether the `op_call` at `pc` dispatches a register callee (rather than
    /// a static host side-table entry).
    #[cfg(feature = "baseline-jit")]
    #[must_use]
    pub(crate) fn is_register_call(&self, pc: usize) -> bool {
        match self.calls.and_then(|map| map.get(&pc)) {
            None | Some((_, Callee::Register(_))) => true,
            Some(_) => false,
        }
    }
    #[cfg(feature = "baseline-jit")]
    /// What the call instruction at `offset` calls, when it is one of the array methods that
    /// native code can do itself. A view made by [`BlockView::new`] knows no calls.
    #[must_use]
    pub fn array_call(self, offset: usize) -> Option<ArrayCall> {
        let (_, Callee::Host(call)) = self.calls?.get(&offset)? else {
            return None;
        };
        if call.construct {
            return None;
        }
        match call.host {
            Host::ArrayMethod(builtins::ArrayMethod::Push) => Some(ArrayCall::Push),
            Host::ArrayMethod(builtins::ArrayMethod::Pop) => Some(ArrayCall::Pop),
            Host::HasMethod {
                home: Some(interpreter::PrototypeKind::Array),
                optional: false,
            } => Some(ArrayCall::HasMethod),
            _ => None,
        }
    }

    #[must_use]
    pub const fn bytecode(self) -> &'a Bytecode {
        self.code
    }

    #[must_use]
    pub const fn constants(self) -> &'a [RuntimeValue] {
        self.constants
    }

    #[must_use]
    pub const fn locals(self) -> usize {
        self.locals
    }

    #[must_use]
    pub const fn parameters(self) -> usize {
        self.parameters
    }

    #[must_use]
    pub const fn arithmetic_profiles(self) -> &'a [interpreter::BinaryArithProfile] {
        self.arithmetic_profiles
    }
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BaselineCallKind {
    MathHost(math_builtins::MathMethod),
    CheckMethod,
    DynamicRegister,
    Other,
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy)]
pub(crate) struct ChainInput {
    owner: Option<usize>,
    pub slot: usize,
    pub ready: Option<usize>,
}

impl Script {
    /// Only a single-lifetime owner can keep an observation valid
    /// across a VM transfer. In particular exclude per-iteration frames.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn chain_input(&self, index: usize) -> Option<ChainInput> {
        let input = *self.chain_inputs.get(&index)?;
        let owner = match input.owner {
            None => &self.main,
            Some(i) => self.functions.get(i)?,
        };
        let child = self.functions.get(index)?;
        if owner.level + 1 != child.level
            || !owner.environments.is_empty()
            || !owner.eval_sites.is_empty()
            || owner.module_plan.is_some()
            || unsupported_baseline_kind(&owner.kind).is_some()
            || child.function_info.as_ref()?.needs_callee
            || !child.eval_sites.is_empty()
            || !self.is_chainable_closure_callee(index)
        {
            return None;
        }
        Some(input)
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn has_direct_calls(&self, index: usize, limit: usize) -> bool {
        self.functions.get(index).is_some_and(|b| {
            b.calls.len() <= limit
                && b.calls
                    .values()
                    .any(|(_, c)| matches!(c, interpreter::Callee::Function(_)))
        })
    }
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn inline_register(&self, index: usize) -> Option<(usize, i32)> {
        let calls = &self.functions.get(index)?.calls;
        let (&pc, &(operand, interpreter::Callee::Register(reg))) = calls.iter().next()? else {
            return None;
        };
        (calls.len() == 1 && operand == reg).then_some((pc, reg))
    }
    // Read the same immutable call-site decision as the interpreter.
    // A register containing a function is never a direct-call proof.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn inline_target(&self, caller: usize, pc: usize, operand: i32) -> Option<usize> {
        let &(reg, interpreter::Callee::Function(index)) =
            self.functions.get(caller)?.calls.get(&pc)?
        else {
            return None;
        };
        (reg == operand).then_some(index)
    }
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn inline_body(&self, index: usize) -> bool {
        self.functions.get(index).is_some_and(|b| {
            matches!(
                b.kind,
                interpreter::FunctionKind::Ordinary | interpreter::FunctionKind::Callable
            ) && b.deferred.is_none()
                && b.module_plan.is_none()
                && b.captured.is_empty()
                && b.function_info
                    .as_ref()
                    .is_none_or(|info| !info.needs_callee)
        })
    }

    /// Set the script label used by error stack frames. This describes
    /// already compiled source and never opens the named file.
    pub fn set_source_url(&mut self, url: &str) {
        self.source_url = url.to_owned();
    }

    /// Process-local identity for this compiled script, stable for its lifetime.
    pub const fn tier_id(&self) -> u64 {
        self.tier_id
    }

    /// The declared name of a tier function, or `global code` for the entry.
    pub fn tier_function_name(&self, index: Option<usize>) -> Option<&str> {
        match index {
            None => Some("global code"),
            Some(index) => self
                .functions
                .get(index)?
                .function_info
                .as_ref()?
                .name
                .as_deref(),
        }
    }

    /// Read-only view of the script's top-level entry block.
    pub fn entry_block(&self) -> BlockView<'_> {
        BlockView::from_block(&self.main)
    }

    /// Number of compiled nested function blocks in this script.
    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Read-only view of one compiled nested function block by function index.
    pub fn function_block(&self, index: usize) -> Option<BlockView<'_>> {
        self.functions.get(index).map(BlockView::from_block)
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn block_has_handlers(&self, function_index: Option<usize>) -> bool {
        match function_index {
            None => !self.main.handlers.is_empty(),
            Some(index) => self
                .functions
                .get(index)
                .is_some_and(|block| !block.handlers.is_empty()),
        }
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn block_has_eval_sites(&self, function_index: Option<usize>) -> bool {
        match function_index {
            None => !self.main.eval_sites.is_empty(),
            Some(index) => self
                .functions
                .get(index)
                .is_some_and(|block| !block.eval_sites.is_empty()),
        }
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn block_unsupported_kind(
        &self,
        function_index: Option<usize>,
    ) -> Option<&'static str> {
        let block = match function_index {
            None => &self.main,
            Some(index) => self.functions.get(index)?,
        };
        unsupported_baseline_kind(&block.kind)
    }

    /// Inspect the call-table entry at `pc` for a static or register call site.
    /// Returns `(callee_raw_reg, Some(callee_index))` for `Callee::Function`,
    /// `(callee_raw_reg, None)` for `Callee::Register`, and `None` for host/array calls.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn block_call_target(
        &self,
        function_index: Option<usize>,
        pc: usize,
    ) -> Option<(i32, Option<usize>)> {
        let block = match function_index {
            None => &self.main,
            Some(index) => self.functions.get(index)?,
        };
        match block.calls.get(&pc)? {
            (reg, Callee::Function(callee_index)) => Some((*reg, Some(*callee_index))),
            (reg, Callee::Register(_)) => Some((*reg, None)),
            _ => None,
        }
    }

    /// Whether `function_index` is an ordinary synchronous top-level (`level == 1`)
    /// script callee eligible for direct guarded native call chaining without allocating
    /// a `CALLEE` identity object.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn is_direct_chain_callee(&self, function_index: usize) -> bool {
        let Some(block) = self.functions.get(function_index) else {
            return false;
        };
        block.level == 1
            && block.module_plan.is_none()
            && unsupported_baseline_kind(&block.kind).is_none()
            && !block
                .function_info
                .as_ref()
                .is_some_and(|info| info.needs_callee)
    }

    /// Whether `function_index` is an ordinary synchronous script closure target
    /// eligible for guarded native call chaining when invoked through a live closure
    /// object whose lexical parent matches the active chain's root parent.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn is_chainable_closure_callee(&self, function_index: usize) -> bool {
        let Some(block) = self.functions.get(function_index) else {
            return false;
        };
        block.module_plan.is_none() && unsupported_baseline_kind(&block.kind).is_none()
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn chain_captures(&self, index: usize) -> &[usize] {
        &self.functions[index].captured
    }

    /// Read-only classification of an `op_call` site for Baseline numeric
    /// specialization. Generic JS-to-JS calls and non-Math host calls stay
    /// untouched on the shared call handoff.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn baseline_call_kind(
        &self,
        function_index: Option<usize>,
        offset: usize,
    ) -> BaselineCallKind {
        let block = match function_index {
            None => &self.main,
            Some(index) => match self.functions.get(index) {
                Some(block) => block,
                None => return BaselineCallKind::Other,
            },
        };
        match block.calls.get(&offset) {
            Some((_, Callee::Host(builtin))) => match builtin.host {
                Host::Math(method) => BaselineCallKind::MathHost(method),
                Host::CheckMethod => BaselineCallKind::CheckMethod,
                _ => BaselineCallKind::Other,
            },
            Some((_, Callee::Register(_))) | None => BaselineCallKind::DynamicRegister,
            Some(_) => BaselineCallKind::Other,
        }
    }

    /// Read-only views of all compiled nested function blocks in function index order.
    pub fn function_blocks(&self) -> impl ExactSizeIterator<Item = BlockView<'_>> + '_ {
        self.functions.iter().map(BlockView::from_block)
    }

    /// The script entry block's Baseline counter, shared across executions.
    pub fn warm_up(&self) -> &crate::tiering::WarmUp {
        &self.main.warm_up
    }

    /// Per-function Baseline counters in function index order.
    pub fn function_warm_up(&self) -> impl Iterator<Item = &crate::tiering::WarmUp> {
        self.functions.iter().map(|block| &block.warm_up)
    }

    /// The script entry stream. Each declared function has its own stream.
    pub fn bytecode(&self) -> &Bytecode {
        &self.main.code
    }
    /// Accumulated arithmetic observations for the entry block, in profileIndex order.
    pub fn arithmetic_profiles(&self) -> &[interpreter::BinaryArithProfile] {
        &self.main.arithmetic_profiles
    }

    /// Function bytecode and its own profile table in function index order.
    /// Each table is shared by every invocation of that function in this script.
    pub fn function_arithmetic_profiles(
        &self,
    ) -> impl Iterator<Item = (&Bytecode, &[interpreter::BinaryArithProfile])> {
        self.functions
            .iter()
            .map(|block| (&block.code, block.arithmetic_profiles.as_slice()))
    }

    /// The script entry constant pool, indexed by `reg - FIRST_CONSTANT_REGISTER`.
    pub fn constants(&self) -> &[RuntimeValue] {
        &self.main.constants
    }

    /// The number of local virtual registers reserved for the script entry frame.
    pub fn locals(&self) -> usize {
        self.main.locals
    }

    /// Scalar compatibility API. String completions return Error::NonScalar.
    pub fn execute(&self, budget: usize) -> std::result::Result<Word, interpreter::Error> {
        self.execute_value(budget)?.try_into()
    }

    /// Scalar compatibility API. Reject a string argument before invoking the
    /// callback. Use [Self::execute_value_with_output] to receive strings.
    pub fn execute_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[Word]),
    ) -> std::result::Result<Word, interpreter::Error> {
        self.run(budget, |args| {
            let words = args
                .iter()
                .map(|a| a.as_scalar().ok_or(interpreter::Error::NonScalar))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            print(&words);
            Ok(())
        })?
        .try_into()
    }

    /// Run with an owned primitive completion, including UTF-16 strings.
    pub fn execute_value(
        &self,
        budget: usize,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output(budget, |_| {})
    }

    /// The budget counts instructions across all activations, actuals copied
    /// into arguments objects and rest arrays, and for-in keys copied or
    /// skipped after deletion. Dynamic compilation charges source units,
    /// scope metadata and emitted bytecode. Execution allows 256 nested calls, 2^20 live
    /// registers and 32 MiB of live key snapshots.
    /// Clone callback values to retain them after the call.
    pub fn execute_value_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Like [`Self::execute_value_with_output`], but the callback can reject
    /// an argument before execution continues.
    pub fn execute_value_with_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run(budget, print)
    }

    fn run(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        {
            crate::auto_tier::AutoTier::new(self).execute_value_with_output_result(budget, print)
        }
        #[cfg(not(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64")))]
        self.execute_interpreted_with_output_result(budget, print)
    }

    /// Interpret the script without JavaScript tier promotion or a print sink.
    pub fn execute_interpreted_value(
        &self,
        budget: usize,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.execute_interpreted_with_output_result(budget, |_| Ok(()))
    }

    /// Run JavaScript bytecode without tier promotion. Wasm has its own tier policy.
    pub fn execute_interpreted_with_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run_with_agent(budget, print, interpreter::Agent::default())
    }

    /// Run with typed host functions defined as globals, and report what the
    /// calls to them came to.
    ///
    /// A call whose receiver and arguments satisfy the function's signature
    /// runs its entry point in place. A call that does not runs the function's
    /// checked entry point, or throws a TypeError without one. Functions with
    /// unknown effects always throw: nothing here can answer for them.
    /// Each function is a global named for it, writable and configurable but
    /// not enumerable.
    pub fn execute_with_host_functions(
        &self,
        budget: usize,
        functions: &[crate::domjit::HostFunction],
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<HostRun, interpreter::Error> {
        self.execute_with_kernels(budget, functions, &[], print)
    }

    /// Install scalar kernels alongside typed hosts. Read them from globalThis.
    /// Guard nonnumeric inputs in script to retain JavaScript coercion or
    /// fallback behavior. An unguarded signature mismatch throws TypeError.
    pub fn execute_with_kernels(
        &self,
        budget: usize,
        functions: &[crate::domjit::HostFunction],
        kernels: &[crate::domjit::NumericKernel],
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<HostRun, interpreter::Error> {
        let mut zone = date::Zone::default();
        let mut stats = crate::domjit::DirectStats::default();
        let value = interpreter::execute_script_with_host_functions(
            &self.main,
            &self.functions,
            budget,
            (&self.source, &self.source_url, self.loader.as_deref()),
            Builtin {
                host: Host::Print,
                offset: 0,
                call: (0, 0),
                construct: false,
            },
            |builtin, args, runtime, source| {
                builtin.call(args, &mut print, runtime, source, &mut zone)
            },
            interpreter::HostSetup {
                functions,
                kernels,
                stats: Some(&mut stats),
            },
        )?;
        Ok(HostRun { value, stats })
    }

    pub(crate) fn run_with_agent(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
        agent: interpreter::Agent,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        let mut cache = interpreter::PropertyCacheSession::new(true, false);
        self.run_with_agent_and_cache(budget, print, agent, &mut cache)
    }

    fn run_with_agent_and_cache(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
        agent: interpreter::Agent,
        cache: &mut interpreter::PropertyCacheSession,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        // The local time zone is opened by the first call that needs it.
        let mut zone = date::Zone::default();
        interpreter::execute_script_with_property_cache(
            &self.main,
            &self.functions,
            budget,
            (&self.source, &self.source_url, self.loader.as_deref()),
            Builtin {
                host: Host::Print,
                offset: 0,
                call: (0, 0),
                construct: false,
            },
            |builtin, args, runtime, source| {
                builtin.call(args, &mut print, runtime, source, &mut zone)
            },
            agent,
            cache,
        )
    }

    /// Run with interpreter property caches either enabled or disabled and
    /// return the completion, counters and (optionally) the retained events.
    pub fn execute_value_with_property_cache(
        &self,
        budget: usize,
        enabled: bool,
        trace: bool,
    ) -> PropertyCacheRun {
        self.execute_value_with_property_cache_output(budget, enabled, trace, |_| Ok(()))
    }

    /// [`Self::execute_value_with_property_cache`] with a `print` callback.
    pub fn execute_value_with_property_cache_output(
        &self,
        budget: usize,
        enabled: bool,
        trace: bool,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> PropertyCacheRun {
        let mut cache = interpreter::PropertyCacheSession::new(enabled, trace);
        let result = self.run_with_agent_and_cache(
            budget,
            |args| {
                print(args)?;
                Ok(())
            },
            interpreter::Agent::default(),
            &mut cache,
        );
        PropertyCacheRun {
            result,
            stats: cache.stats().clone(),
            events: cache.events().to_vec(),
        }
    }

    #[cfg(feature = "dfg-tier")]
    pub(crate) fn run_with_dfg(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
        dfg: &mut dyn interpreter::DfgHook,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        let mut zone = date::Zone::default();
        interpreter::execute_script_with_dfg(
            &self.main,
            &self.functions,
            budget,
            (&self.source, &self.source_url, self.loader.as_deref()),
            Builtin {
                host: Host::Print,
                offset: 0,
                call: (0, 0),
                construct: false,
            },
            |builtin, args, runtime, source| {
                builtin.call(args, &mut print, runtime, source, &mut zone)
            },
            Some(dfg),
        )
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn run_with_baseline(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
        baseline: &mut dyn interpreter::BaselineHook,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run_with_tiers(
            budget,
            print,
            interpreter::TierHooks {
                baseline,
                #[cfg(feature = "dfg-tier")]
                dfg: None,
            },
        )
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn run_with_tiers(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
        hooks: interpreter::TierHooks<'_>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        let mut zone = date::Zone::default();
        interpreter::execute_script_with_baseline(
            &self.main,
            &self.functions,
            budget,
            (&self.source, &self.source_url, self.loader.as_deref()),
            Builtin {
                host: Host::Print,
                offset: 0,
                call: (0, 0),
                construct: false,
            },
            |builtin, args, runtime, source| {
                builtin.call(args, &mut print, runtime, source, &mut zone)
            },
            hooks,
        )
    }
}

/// Function kinds the optimizing tier cannot enter from its own SSA graph.
pub(crate) fn dfg_unsupported_kind(kind: &interpreter::FunctionKind) -> Option<&'static str> {
    match kind {
        interpreter::FunctionKind::Async { .. } => Some("async"),
        interpreter::FunctionKind::Generator { is_async: true, .. } => Some("async generator"),
        interpreter::FunctionKind::Generator { .. } => Some("generator"),
        interpreter::FunctionKind::ClassConstructor(_) => Some("class constructor"),
        interpreter::FunctionKind::FieldInitializer(_) => Some("field initializer"),
        interpreter::FunctionKind::Callable
        | interpreter::FunctionKind::Ordinary
        | interpreter::FunctionKind::Accessor { .. }
        | interpreter::FunctionKind::ClassMethod => None,
    }
}

#[cfg(feature = "baseline-jit")]
pub(crate) fn unsupported_baseline_kind(kind: &interpreter::FunctionKind) -> Option<&'static str> {
    match kind {
        interpreter::FunctionKind::Async { .. } => Some("async"),
        interpreter::FunctionKind::Generator { is_async: true, .. } => Some("async generator"),
        interpreter::FunctionKind::Generator { .. } => Some("generator"),
        interpreter::FunctionKind::ClassConstructor(_) => Some("class constructor"),
        interpreter::FunctionKind::FieldInitializer(_) => Some("field initializer"),
        interpreter::FunctionKind::Callable
        | interpreter::FunctionKind::Ordinary
        | interpreter::FunctionKind::Accessor { .. }
        | interpreter::FunctionKind::ClassMethod => None,
    }
}

enum Control {
    Labelled { stop: Label, offset: usize },
    Loop { stop: Label, step: Label },
    Switch { stop: Label, scope: usize },
}

struct Compiler<'a> {
    block_names: &'a block_functions::BlockNames<'a>,
    // Names local to a body whose parameter initializers are being emitted.
    // These are consulted only after lexical and global resolution fails.
    hidden_body_names: Option<&'a std::collections::HashSet<&'a str>>,
    argument_references: &'a arguments::References,
    shell: bool,
    strict: bool,
    // The first scope owned by this activation. Earlier scopes belong to
    // outer blocks or to a private function-expression name.
    base: usize,
    level: u32,
    #[cfg(feature = "baseline-jit")]
    chain_owner: Option<usize>,
    functions: &'a mut FunctionTable,
    out: Emitter,
    constants: Vec<RuntimeValue>,
    locals: i32,
    dead_temporaries: Vec<(usize, std::ops::Range<usize>)>,
    calls: HashMap<usize, (i32, Callee<Builtin>)>,
    method_keys: HashMap<usize, i32>,
    eval_sites: HashMap<usize, interpreter::EvalCompiler<Builtin>>,
    global_eval: Option<interpreter::EvalCompiler<Builtin>>,
    // Entry-frame registers for the global object and declaration guard.
    global_guards: HashMap<String, (i32, i32)>,
    eval: bool,
    loaded: bool,
    module_body: bool,
    scopes: &'a mut Vec<Scope>,
    environments: Vec<Vec<i32>>,
    pending_environments: Vec<(usize, usize)>,
    annex: HashMap<parser::FunctionId, block_functions::Destination>,
    controls: Vec<Control>,
    optional_target: Option<Label>,
    finalizers: Vec<finally::Finally>,
    resources: Vec<resources::Resource>,
    handlers: Vec<interpreter::Handler>,
    completion: i32,
    derived_this: Option<i32>,
    // Also inherited by arrows that may invoke super() for this constructor.
    instance_fields: Option<usize>,
    field_initializer: bool,
    eval_context: parser::Context,
    in_static_block: bool,
    async_generator: bool,
    // The function accesses no property, so the optimizing tier may accept it.
    optimizing_shape: bool,
    // No closure, class or direct eval can write this function's locals, so a
    // local's register changes only where the function's own code says so.
    unshared_locals: bool,
    // Source spans for exceptions from calls, constructors, in and instanceof.
    ranges: Vec<ExpressionRange>,
    expression_spans: HashMap<usize, (usize, usize)>,
    locations: Vec<(usize, usize)>,
    // Non-overlapping bytecode regions implementing native calls inline.
    native_frames: Vec<(std::ops::Range<usize>, &'static str)>,
    templates: Vec<interpreter::TemplateSite>,
    spread_sites: Vec<usize>,
    arithmetic_profiles: Vec<interpreter::BinaryArithProfile>,
}

fn number_constant(name: &str) -> Option<f64> {
    Some(match name {
        "EPSILON" => f64::EPSILON,
        "MAX_SAFE_INTEGER" => 9_007_199_254_740_991.0,
        "MIN_SAFE_INTEGER" => -9_007_199_254_740_991.0,
        "MAX_VALUE" => f64::MAX,
        "MIN_VALUE" => f64::from_bits(1),
        "POSITIVE_INFINITY" => f64::INFINITY,
        "NEGATIVE_INFINITY" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        _ => return None,
    })
}

fn opcode(name: &str) -> u8 {
    OPCODES
        .iter()
        .find(|op| op.name == name)
        .expect("opcode is part of the pinned schema")
        .id
}

/// Compile with the standalone shell's print and optimization controls.
pub fn compile(source: &[u16]) -> Result<Script> {
    compile_with_shell(source, true)
}

/// Compile an ordinary script with an explicit, in-memory dynamic import map.
/// Relative requests use the virtual caller ID, independent of the source
/// URL used for diagnostics. Each execution creates a fresh module registry.
/// This enables the same shell globals as [compile], without file access.
pub fn compile_with_modules<K, V>(
    source: &[u16],
    caller: &str,
    sources: &HashMap<K, V>,
) -> std::result::Result<Script, crate::modules::Error>
where
    K: Eq + std::hash::Hash + std::borrow::Borrow<str>,
    V: AsRef<str>,
{
    compile_script_modules(source, caller, sources, true)
}

pub(crate) fn compile_script_modules<K, V>(
    source: &[u16],
    caller: &str,
    sources: &HashMap<K, V>,
    shell: bool,
) -> std::result::Result<Script, crate::modules::Error>
where
    K: Eq + std::hash::Hash + std::borrow::Borrow<str>,
    V: AsRef<str>,
{
    use crate::modules;
    let id = modules::resolve(None, caller)?;
    let sources = modules::own_sources(sources)?;
    let tree = parser::parse(source).map_err(|error| modules::Error::Parse {
        module: id.clone(),
        error,
    })?;
    let mut script =
        compile_entry(&tree, source, shell, None, Some((&id, sources))).map_err(|error| {
            modules::Error::Compile {
                module: id.clone(),
                error,
            }
        })?;
    script.set_source_url(&id);
    Ok(script)
}

pub mod application;

/// A global environment that outlives its evaluations: each script sees the
/// bindings, global writes and lexical declarations of the ones before it.
/// It has no shell globals and one realm, owned by whoever holds the session.
pub(crate) struct Persistent {
    inner: interpreter::Persistent<Builtin>,
    pub(crate) handles: PersistentHandles,
    zone: date::Zone,
}

#[cfg(test)]
pub(crate) use interpreter::HostCall;
pub(crate) use interpreter::{PersistentOutcome, PersistentStep, SourceOrigin};

#[cfg(test)]
mod checkpoint_tests;
#[cfg(test)]
mod direct_tests;
#[cfg(test)]
mod host_call_tests;
#[cfg(test)]
mod persistent_tests;

/// The embedding worker owns the only strong VM references behind opaque
/// tokens. Heap identities include the heap, slot and generation.
#[derive(Default)]
pub(crate) struct PersistentHandles {
    pub(crate) ids: std::collections::HashMap<crate::handles::Value, usize>,
    pub(crate) roots: std::collections::HashMap<usize, std::rc::Rc<RuntimeValue>>,
    pub(crate) hosts: std::collections::HashMap<u32, usize>,
    pub(crate) next_host: u32,
}

impl Persistent {
    pub(crate) fn global_this(&self) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.inner.global_this()
    }

    #[cfg(not(feature = "system-icu"))]
    pub(crate) fn with_date_formatter(mut self, formatter: fn(f64) -> Option<String>) -> Self {
        self.zone.formatter = Some(formatter);
        self
    }

    pub(crate) fn set_request_origin(&mut self, origin: SourceOrigin) {
        self.inner.set_request_origin(origin);
    }

    pub(crate) fn root_handle(&mut self, token: usize, value: RuntimeValue) {
        let value = std::rc::Rc::new(value);
        self.inner.track_handle(&value);
        self.handles.roots.insert(token, value);
    }

    pub(crate) fn new() -> Option<Self> {
        let mut root = compile_with_shell(&[], false).ok()?.main;
        root.global_eval = Some(eval::session_compiler(false));
        let inner = interpreter::Persistent::new(
            root,
            eval::session_compiler(false),
            interpreter::Agent::default(),
        )
        .ok()?;
        Some(Self {
            inner,
            handles: PersistentHandles::default(),
            zone: date::Zone::default(),
        })
    }

    /// Opt into explicit checkpoints between complete requests. Changing
    /// the policy does not itself execute any JavaScript.
    #[allow(dead_code)]
    pub(crate) fn set_manual_microtasks(
        &mut self,
        enabled: bool,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.set_manual_microtasks(enabled)
    }

    /// Start a bounded checkpoint. Answer Host steps through resume as
    /// usual. Done(Value(undefined)) completes the slice. Check the FIFO
    /// before starting another task, since the job cap may have stopped it.
    #[allow(dead_code)]
    pub(crate) fn microtask_checkpoint(
        &mut self,
        max_jobs: usize,
        budget: usize,
    ) -> std::result::Result<PersistentStep, interpreter::Error> {
        self.inner
            .microtask_checkpoint(max_jobs, budget, shell_print(), host_call(&mut self.zone))
    }

    /// Enqueue a same-realm callback in promise order, including from
    /// a suspended host call. Noncallables return a JS TypeError.
    #[allow(dead_code)]
    pub(crate) fn enqueue_microtask(
        &mut self,
        callback: RuntimeValue,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.enqueue_microtask(callback)
    }

    /// Opt into promise notifications. Drain events regularly, since
    /// they root their values. Disabling drops all pending observations.
    #[allow(dead_code)]
    pub(crate) fn set_rejection_tracking(
        &mut self,
        enabled: bool,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.set_rejection_tracking(enabled)
    }

    /// Tracker Reject/Handle reflect immediate state changes. Only
    /// Unhandled means a rejection survived a completed checkpoint.
    #[allow(dead_code)]
    pub(crate) fn take_rejection_events(&mut self) -> Vec<crate::modules::RejectionEvent> {
        self.inner.take_rejection_events()
    }

    /// The object of the last uncaught stack overflow, if one was made.
    pub(crate) fn take_overflow(&mut self) -> Option<RuntimeValue> {
        self.inner.take_overflow()
    }

    /// Full VM collection, including any additional handles held by the
    /// host. The VM traces queued jobs and suspended frames itself.
    #[allow(dead_code)]
    pub(crate) fn collect(
        &mut self,
        roots: &[RuntimeValue],
    ) -> std::result::Result<usize, interpreter::Error> {
        self.inner.collect(roots)
    }

    /// Queued jobs only, excluding any currently suspended invocation.
    #[allow(dead_code)]
    pub(crate) fn pending_microtasks(&self) -> usize {
        self.inner.pending_microtasks()
    }

    /// Jobs admitted by the current or most recent checkpoint.
    #[allow(dead_code)]
    pub(crate) fn checkpoint_jobs(&self) -> usize {
        self.inner.checkpoint_jobs()
    }

    /// Shared instruction allowance left in the current or last request.
    #[allow(dead_code)]
    pub(crate) fn remaining_instructions(&self) -> usize {
        self.inner.remaining_instructions()
    }

    /// Start one script, with its own instruction budget when it is the
    /// top-level request. It ends, or stops at a call of an embedder function.
    pub(crate) fn begin(
        &mut self,
        source: &[u16],
        budget: usize,
    ) -> std::result::Result<PersistentStep, interpreter::Error> {
        let zone = &mut self.zone;
        self.inner
            .begin(source, None, budget, shell_print(), host_call(zone))
    }

    pub(crate) fn begin_with_receiver(
        &mut self,
        source: &[u16],
        receiver: RuntimeValue,
        budget: usize,
    ) -> std::result::Result<PersistentStep, interpreter::Error> {
        self.inner.begin(
            source,
            Some((eval::session_compiler(true), receiver)),
            budget,
            shell_print(),
            host_call(&mut self.zone),
        )
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    /// Start a call of a function as a request, as `begin` does.
    pub(crate) fn call(
        &mut self,
        function: RuntimeValue,
        receiver: RuntimeValue,
        args: &[RuntimeValue],
        budget: usize,
    ) -> std::result::Result<PersistentStep, interpreter::Error> {
        let zone = &mut self.zone;
        self.inner.call(
            function,
            receiver,
            args,
            budget,
            shell_print(),
            host_call(zone),
        )
    }

    /// Answer the innermost host call that is still waiting.
    pub(crate) fn resume(
        &mut self,
        answer: std::result::Result<RuntimeValue, RuntimeValue>,
    ) -> std::result::Result<PersistentStep, interpreter::Error> {
        let zone = &mut self.zone;
        self.inner.resume(answer, shell_print(), host_call(zone))
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn embedded_function(
        &self,
        id: u32,
        name: &[u16],
        length: f64,
        constructor: bool,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.inner.embedded_function(id, name, length, constructor)
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn typed_function(
        &self,
        id: u32,
        host: &crate::domjit::HostFunction,
        embedder_answers: bool,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.inner.typed_function(id, host, embedder_answers)
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn set_host_class(
        &self,
        object: &RuntimeValue,
        class: crate::domjit::ClassId,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.set_host_class(object, class)
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn direct_stats(&self) -> crate::domjit::DirectStats {
        self.inner.direct_stats()
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn define_global_builtin(
        &self,
        name: &[u16],
        value: &RuntimeValue,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.define_global_builtin(name, value)
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn define_global(
        &self,
        name: &[u16],
        value: &RuntimeValue,
    ) -> std::result::Result<(), interpreter::Error> {
        self.inner.define_global(name, value)
    }

    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    /// Whether a host call waits, so that a new request runs inside it.
    pub(crate) fn is_suspended(&self) -> bool {
        self.inner.is_suspended()
    }

    #[cfg(test)]
    /// Run one top-level script to its end. A call of an embedder function
    /// is refused with a TypeError the script can catch.
    pub(crate) fn evaluate(
        &mut self,
        source: &[u16],
        budget: usize,
    ) -> std::result::Result<PersistentOutcome, interpreter::Error> {
        let mut step = self.begin(source, budget)?;
        loop {
            match step {
                PersistentStep::Done(outcome) => return Ok(outcome),
                PersistentStep::Host(_) => {
                    step = self.resume(Err(RuntimeValue::text("host function unavailable")))?;
                }
            }
        }
    }
}

fn shell_print() -> Builtin {
    Builtin {
        host: Host::Print,
        offset: 0,
        call: (0, 0),
        construct: false,
    }
}

fn host_call(
    zone: &mut date::Zone,
) -> impl FnMut(
    Builtin,
    &[RuntimeValue],
    interpreter::Runtime<'_>,
    &[u16],
) -> std::result::Result<RuntimeValue, interpreter::Error>
+ '_ {
    move |builtin, args, runtime, source| {
        builtin.call(
            args,
            &mut |_: &[RuntimeValue]| Err(interpreter::Error::Heap),
            runtime,
            source,
            zone,
        )
    }
}

pub(crate) fn compile_with_shell(source: &[u16], shell: bool) -> Result<Script> {
    let tree = parser::parse(source).map_err(Error::Parse)?;
    compile_parsed(&tree, source, shell)
}

// Reusable embedding scripts share their immutable syntax and source.
// Each compilation owns its thread-local constants and execution state.
/// Compile a standalone shell script with an explicit source capability.
/// Set its entry identifier with [Script::set_source_url] before execution.
pub fn compile_with_loader(
    source: &[u16],
    loader: std::rc::Rc<dyn ScriptLoader>,
) -> Result<Script> {
    let tree = parser::parse(source).map_err(Error::Parse)?;
    compile_entry(&tree, source, true, Some(loader), None)
}

pub(crate) fn compile_parsed(
    tree: &Program,
    source: impl Into<Arc<[u16]>>,
    shell: bool,
) -> Result<Script> {
    compile_entry(tree, source, shell, None, None)
}

fn compile_entry(
    tree: &Program,
    source: impl Into<Arc<[u16]>>,
    shell: bool,
    loader: Option<std::rc::Rc<dyn ScriptLoader>>,
    imports: Option<(&str, crate::modules::Sources)>,
) -> Result<Script> {
    let mut scopes = Vec::new();
    let mut functions = FunctionTable::default();
    let mut uses_arguments = arguments::references(tree);
    // Imported modules may read global bindings even if the entry does not.
    uses_arguments.dynamic |= imports.is_some();
    let mut block_names = block_functions::block_names(tree);
    if loader.is_some() {
        // A sloppy assignment can create a global even in a file that never
        // calls load. Plan object lookup for those names alone. The usual
        // scope walk still stops at a shadowing local or parameter.
        let declared = arguments::body_names(tree, &tree.body, None);
        for expr in &tree.expressions {
            if let ExprKind::Assignment { target, .. } = expr.kind
                && let ExprKind::Identifier(name) = &tree.expr(target).kind
                && !declared.contains(name.as_str())
            {
                block_names.mutable_names.insert(name);
            }
        }
    }
    let mut script = Compiler::new(
        &mut scopes,
        &mut functions,
        shell,
        &uses_arguments,
        &block_names,
    );
    // A host loader is a capability, not evidence that this script uses it.
    // Preserve the dynamic environment when the global object can escape,
    // including via sloppy receivers or code compiled after entry.
    script.functions.loadable = loader.is_some()
        && (uses_arguments.dynamic
            || script.observes_globals(tree, &tree.body)
            || tree.expressions.iter().any(|expr| match &expr.kind {
                ExprKind::This => true,
                ExprKind::Identifier(name) => matches!(name.as_str(), "load" | "$" | "$262"),
                _ => false,
            }));
    script.strict = tree.strict;
    script.emit("op_enter", &[])?;
    if let Some((id, _)) = &imports {
        script.import_referrer(id)?;
    }
    script.prepare_body(tree, &tree.body, None, 0)?;
    // Snapshot addresses before initializers elide TDZ checks. The loader
    // contains no values, registry or promises from a previous execution.
    let plan = imports.map(|(_, sources)| {
        let mut globals = script.scopes[0].clone();
        globals.remove("import.referrer");
        Box::new(crate::modules::ModulePlan::Script(
            crate::modules::Graph::loader(sources, Some(globals), shell),
        ))
    });
    script.emit_body(tree, &tree.body, 0)?;
    let mut main = script.finish(0, FunctionKind::Callable)?;
    main.module_plan = plan;
    Ok(Script {
        loader,
        main,
        #[cfg(feature = "baseline-jit")]
        chain_inputs: std::mem::take(&mut functions.chain_inputs),
        functions: functions.finish(),
        source: source.into(),
        source_url: "[Command Line]".into(),
        tier_id: NEXT_TIER_SCRIPT_ID.fetch_add(1, Ordering::Relaxed),
    })
}

// Callback indices are absolute in one execution. A dynamic compilation
// reserves a suffix without copying or rebasing any already running code.
#[derive(Default)]
struct FunctionTable {
    #[cfg(feature = "baseline-jit")]
    chain_inputs: HashMap<usize, ChainInput>,
    // Nested compilation visits the child before finishing its enclosing
    // block. Record the owner's referenced locals, including hidden slots.
    captures: HashMap<u32, std::collections::BTreeSet<usize>>,
    loadable: bool,
    dynamic_globals: bool,
    base: Option<usize>,
    blocks: Vec<Option<Block<Builtin>>>,
    scope_cost: usize,
}

impl FunctionTable {
    fn finish(self) -> Vec<Block<Builtin>> {
        self.blocks
            .into_iter()
            .map(|b| b.expect("compiled function"))
            .collect()
    }
}

impl std::ops::Index<usize> for FunctionTable {
    type Output = Option<Block<Builtin>>;
    fn index(&self, index: usize) -> &Self::Output {
        &self.blocks[index - self.base.unwrap_or_default()]
    }
}

impl std::ops::IndexMut<usize> for FunctionTable {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.blocks[index - self.base.unwrap_or_default()]
    }
}

impl<'a> Compiler<'a> {
    fn is_script(&self) -> bool {
        self.base == 0 || self.eval
    }

    fn new(
        scopes: &'a mut Vec<Scope>,
        functions: &'a mut FunctionTable,
        shell: bool,
        argument_references: &'a arguments::References,
        block_names: &'a block_functions::BlockNames<'a>,
    ) -> Self {
        let base = scopes.len();
        scopes.push(Scope::new());
        Self {
            shell,
            hidden_body_names: None,
            argument_references,
            block_names,
            strict: false,
            base,
            level: 0,
            #[cfg(feature = "baseline-jit")]
            chain_owner: None,
            scopes,
            functions,
            out: Emitter::new(),
            constants: vec![],
            locals: 1,
            dead_temporaries: Vec::new(),
            calls: HashMap::new(),
            method_keys: HashMap::new(),
            eval_sites: HashMap::new(),
            global_eval: None,
            global_guards: HashMap::new(),
            eval: false,
            loaded: false,
            module_body: false,
            environments: vec![],
            pending_environments: vec![],
            annex: HashMap::new(),
            controls: vec![],
            optional_target: None,
            finalizers: vec![],
            resources: vec![],
            handlers: vec![],
            completion: -1,
            derived_this: None,
            instance_fields: None,
            field_initializer: false,
            eval_context: parser::Context::Script,
            in_static_block: false,
            async_generator: false,
            optimizing_shape: true,
            unshared_locals: false,
            ranges: Vec::new(),
            expression_spans: HashMap::new(),
            locations: Vec::new(),
            native_frames: Vec::new(),
            templates: Vec::new(),
            spread_sites: Vec::new(),
            arithmetic_profiles: Vec::new(),
        }
    }

    /// Whether `id` can be evaluated without mutating any local variable in
    /// the current frame, so an already-evaluated local register remains valid.
    pub(super) fn pure_for_locals(&self, p: &Program, id: ExprId) -> bool {
        match &p.expr(id).kind {
            ExprKind::Number(_)
            | ExprKind::BigInt { .. }
            | ExprKind::String(_)
            | ExprKind::Bool(_)
            | ExprKind::Null => true,
            ExprKind::Identifier(name) => {
                !self.dynamic_name(name)
                    && matches!(
                        self.binding(name),
                        Some(Binding::Local { slot, .. }) if self.direct_local_reg(slot).is_some()
                    )
            }
            _ => false,
        }
    }

    /// If `id` is a same-frame local identifier that can be read directly
    /// without snapshotting, perform any TDZ check and return its register.
    /// Non-recursive so it adds zero stack depth to recursive expression walks.
    pub(super) fn try_direct_local(&mut self, p: &Program, id: ExprId) -> Result<Option<i32>> {
        if let ExprKind::Identifier(name) = &p.expr(id).kind
            && !self.dynamic_name(name)
            && matches!(
                self.binding(name),
                Some(Binding::Local { slot, .. }) if self.direct_local_reg(slot).is_some()
            )
        {
            let previous = self.mark_location(p.expr(id).divot);
            let resolved = self.resolve(name);
            self.mark_location(previous);
            if let Some(Binding::Local { slot, .. }) = resolved?
                && let Some(reg) = self.direct_local_reg(slot)
            {
                return Ok(Some(reg));
            }
        }
        Ok(None)
    }

    fn try_direct_binary_left(
        &mut self,
        p: &Program,
        op: BinaryOp,
        left: ExprId,
        right: ExprId,
    ) -> Result<Option<i32>> {
        if !matches!(
            op,
            BinaryOp::Instanceof
                | BinaryOp::In
                | BinaryOp::Comma
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::Nullish
        ) && self.pure_for_locals(p, right)
        {
            return self.try_direct_local(p, left);
        }
        Ok(None)
    }

    pub(super) fn eval_arguments(
        &mut self,
        p: &Program,
        arguments: &[ExprId],
        inputs: &mut Vec<i32>,
        depth: u16,
    ) -> Result<()> {
        // Find the pure suffix once. Rescanning it for each argument makes
        // compiling large calls quadratic. The last impure argument itself
        // also has no later side effects.
        let last_impure = arguments
            .iter()
            .rposition(|&arg| !self.pure_for_locals(p, arg))
            .unwrap_or(0);
        for (index, &arg) in arguments.iter().enumerate() {
            let direct = index >= last_impure;
            let reg = if direct && let Some(reg) = self.try_direct_local(p, arg)? {
                reg
            } else {
                self.expr(p, arg, depth)?
            };
            inputs.push(reg);
        }
        Ok(())
    }

    /// Evaluate `test` and branch to `target` when its boolean value equals
    /// `jump_if_true`, fusing comparisons, unary `!`, and short-circuit
    /// `&&`/`||` onto existing conditional branch opcodes.
    fn branch_if(
        &mut self,
        p: &Program,
        test: ExprId,
        jump_if_true: bool,
        target: Label,
        depth: u16,
    ) -> Result<()> {
        #[cfg(test)]
        let fuse = FUSED_BRANCHES.get();
        #[cfg(not(test))]
        let fuse = true;
        // FTL (including inlining and loop OSR) consumes comparisons and
        // boolean jumps separately. Preserve that form for numeric and
        // boolean expressions that can reach the optimizing tier. Calls,
        // property loads and non-numeric literals already preclude it.
        let scalar = |id| {
            matches!(
                p.expr(id).kind,
                ExprKind::Identifier(_)
                    | ExprKind::Number(_)
                    | ExprKind::Bool(_)
                    | ExprKind::Binary { .. }
                    | ExprKind::Unary { .. }
            )
        };
        let keep_separate = !self.is_script()
            && self.optimizing_shape
            && matches!(
                p.expr(test).kind,
                ExprKind::Binary {
                    op: BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
                        | BinaryOp::Eq | BinaryOp::Ne | BinaryOp::StrictEq | BinaryOp::StrictNe,
                    left,
                    right,
                } if scalar(left) && scalar(right)
            );
        if !fuse || keep_separate || depth > 96 {
            let check = match self.try_direct_local(p, test)? {
                Some(reg) => reg,
                None => self.expr(p, test, depth)?,
            };
            let op = if jump_if_true {
                "op_jtrue"
            } else {
                "op_jfalse"
            };
            self.out.branch(opcode(op), &[Register(check)], target)?;
            return Ok(());
        }
        let next = depth + 1;
        match &p.expr(test).kind {
            ExprKind::Unary {
                op: UnaryOp::Not,
                argument,
            } => self.branch_if(p, *argument, !jump_if_true, target, next),
            ExprKind::Binary {
                op: BinaryOp::And,
                left,
                right,
            } => {
                if !jump_if_true {
                    self.branch_if(p, *left, false, target, next)?;
                    self.branch_if(p, *right, false, target, next)
                } else {
                    let skip = self.out.new_label();
                    self.branch_if(p, *left, false, skip, next)?;
                    self.branch_if(p, *right, true, target, next)?;
                    self.out.bind(skip)?;
                    Ok(())
                }
            }
            ExprKind::Binary {
                op: BinaryOp::Or,
                left,
                right,
            } => {
                if jump_if_true {
                    self.branch_if(p, *left, true, target, next)?;
                    self.branch_if(p, *right, true, target, next)
                } else {
                    let skip = self.out.new_label();
                    self.branch_if(p, *left, true, skip, next)?;
                    self.branch_if(p, *right, false, target, next)?;
                    self.out.bind(skip)?;
                    Ok(())
                }
            }
            ExprKind::Binary { op, left, right } => {
                let name = match (op, jump_if_true) {
                    (BinaryOp::Lt, true) => "op_jless",
                    (BinaryOp::Lt, false) => "op_jnless",
                    (BinaryOp::Le, true) => "op_jlesseq",
                    (BinaryOp::Le, false) => "op_jnlesseq",
                    (BinaryOp::Gt, true) => "op_jgreater",
                    (BinaryOp::Gt, false) => "op_jngreater",
                    (BinaryOp::Ge, true) => "op_jgreatereq",
                    (BinaryOp::Ge, false) => "op_jngreatereq",
                    (BinaryOp::Eq, true) => "op_jeq",
                    (BinaryOp::Eq, false) => "op_jneq",
                    (BinaryOp::Ne, true) => "op_jneq",
                    (BinaryOp::Ne, false) => "op_jeq",
                    (BinaryOp::StrictEq, true) => "op_jstricteq",
                    (BinaryOp::StrictEq, false) => "op_jnstricteq",
                    (BinaryOp::StrictNe, true) => "op_jnstricteq",
                    (BinaryOp::StrictNe, false) => "op_jstricteq",
                    _ => {
                        let check = self.expr(p, test, depth)?;
                        let op = if jump_if_true {
                            "op_jtrue"
                        } else {
                            "op_jfalse"
                        };
                        self.out.branch(opcode(op), &[Register(check)], target)?;
                        return Ok(());
                    }
                };
                let previous = self.mark_location(p.expr(test).divot);
                let l = if self.pure_for_locals(p, *right)
                    && let Some(reg) = self.try_direct_local(p, *left)?
                {
                    reg
                } else {
                    self.expr(p, *left, next)?
                };
                let r = match self.try_direct_local(p, *right)? {
                    Some(reg) => reg,
                    None => self.expr(p, *right, next)?,
                };
                let res = self
                    .out
                    .branch(opcode(name), &[Register(l), Register(r)], target);
                self.mark_location(previous);
                res?;
                Ok(())
            }
            _ => {
                let check = match self.try_direct_local(p, test)? {
                    Some(reg) => reg,
                    None => self.expr(p, test, depth)?,
                };
                let op = if jump_if_true {
                    "op_jtrue"
                } else {
                    "op_jfalse"
                };
                self.out.branch(opcode(op), &[Register(check)], target)?;
                Ok(())
            }
        }
    }

    fn finish(mut self, parameters: usize, kind: FunctionKind) -> Result<Block<Builtin>> {
        debug_assert_eq!(self.scopes.len(), self.base + 1);
        self.leave_scope();
        let code = self.out.finish()?;
        Ok(Block {
            level: self.level,
            module_plan: None,
            module_sources: Vec::new(),
            deferred: None,
            strict: self.strict,
            warm_up: crate::tiering::WarmUp::for_bytecode(&code.bytes),
            code,
            constants: self.constants,
            locals: self.locals as usize,
            captured: self
                .functions
                .captures
                .remove(&self.level)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            dead_temporaries: self.dead_temporaries,
            parameters,
            kind,
            function_info: None,
            derived_this: self.derived_this,
            async_result_then: None,
            calls: self.calls,
            method_keys: self.method_keys,
            eval_sites: self.eval_sites,
            global_eval: self.global_eval,
            shell_eval: (self.shell && self.base == 0).then(eval::shell_compiler),
            handlers: self.handlers,
            ranges: self.ranges,
            expression_spans: self.expression_spans,
            locations: self.locations,
            native_frames: self.native_frames,
            templates: self.templates,
            spread_sites: self.spread_sites,
            arithmetic_profiles: self.arithmetic_profiles,
            environments: self.environments,
        })
    }

    fn body(
        &mut self,
        p: &Program,
        body: &[StmtId],
        owner: Option<parser::FunctionId>,
        depth: u16,
    ) -> Result<()> {
        self.prepare_body(p, body, owner, depth)?;
        self.emit_body(p, body, depth)
    }

    fn prepare_body(
        &mut self,
        p: &Program,
        body: &[StmtId],
        owner: Option<parser::FunctionId>,
        depth: u16,
    ) -> Result<()> {
        if self.base == 0 {
            self.functions.dynamic_globals = self.functions.loadable
                || self.argument_references.dynamic
                || self.observes_globals(p, body);
        }
        if self.loaded {
            self.prepare_script_environment(p, body)?;
        } else {
            self.prepare_vars(p, body, owner)?;
            self.reserve_lexicals(p, body)?;
        }
        let mut aliases = self.reserve_hoists(p, owner)?;
        self.mutable_functions(p, body, &mut aliases)?;
        self.compile_declarations(p, body, &aliases, depth)?;
        if self.base == 0
            && (self.functions.dynamic_globals || dynamic_names::may_use_dynamic_constructor(p))
        {
            // Capture script lexical addresses before any initializer can
            // run. Global code may be invoked on either side of the TDZ.
            if !self.scopes[0].contains_key(eval_bindings::VAR_OBJECT) {
                self.enter_var_object()?;
            }
            self.global_eval = Some(self.eval_compiler(false)?);
        }
        Ok(())
    }

    fn emit_body(&mut self, p: &Program, body: &[StmtId], depth: u16) -> Result<()> {
        // A function has no statement completion value. Its string directives
        // have already been handled by the parser and need no runtime value.
        let mut prologue = !self.is_script();
        for &stmt in body {
            if prologue
                && let StmtKind::Expression(id) = p.stmt(stmt).kind
                && matches!(p.expr(id).kind, ExprKind::String(_))
            {
                continue;
            }
            prologue = false;
            self.statement(p, stmt, depth)?;
        }
        self.dispose_to(0)?;
        let result = if !self.is_script() {
            self.constant(Word::UNDEFINED)?
        } else {
            self.completion
        };
        self.emit("op_ret", &[Register(result)])
    }

    // The body and its default expressions must agree about which nested
    // declarations hoist into this function. Never descend into a child.
    fn var_bindings<'p>(p: &'p Program, body: &[StmtId]) -> Vec<(&'p str, usize, Option<ExprId>)> {
        fn collect<'p>(
            pattern: &'p parser::PatternDeclaration,
            vars: &mut Vec<(&'p str, usize, Option<ExprId>)>,
        ) {
            if pattern.kind == DeclKind::Var {
                for element in &pattern.bindings {
                    let mut names = Vec::new();
                    element.names(&mut names);
                    vars.extend(
                        names
                            .into_iter()
                            .map(|(name, span)| (name, span.start.offset, element.init)),
                    );
                }
            }
        }
        let mut vars = Vec::new();
        let mut pending = body.to_vec();
        while let Some(id) = pending.pop() {
            let decl = match &p.stmt(id).kind {
                StmtKind::Declaration(decl) => decl,
                StmtKind::PatternDeclaration(pattern) => {
                    collect(pattern, &mut vars);
                    continue;
                }
                StmtKind::Try {
                    body,
                    handler,
                    finalizer,
                } => {
                    pending.push(*body);
                    if let Some((_, block)) = handler {
                        pending.push(*block);
                    }
                    pending.extend(finalizer);
                    continue;
                }
                StmtKind::Switch { cases, .. } => {
                    for case in cases {
                        pending.extend(&case.body);
                    }
                    continue;
                }
                StmtKind::Block(items) => {
                    pending.extend(items);
                    continue;
                }
                StmtKind::If {
                    consequent,
                    alternate,
                    ..
                } => {
                    pending.push(*consequent);
                    pending.extend(alternate);
                    continue;
                }
                StmtKind::With { body, .. }
                | StmtKind::While { body, .. }
                | StmtKind::DoWhile { body, .. } => {
                    pending.push(*body);
                    continue;
                }
                StmtKind::ForIn { left, body, .. }
                | StmtKind::ForOf { left, body, .. }
                | StmtKind::ForAwaitOf { left, body, .. }
                | StmtKind::For {
                    init: Some(left),
                    body,
                    ..
                } => {
                    pending.push(*body);
                    match left {
                        ForInit::Declaration(decl) => decl,
                        ForInit::PatternDeclaration(pattern) => {
                            collect(pattern, &mut vars);
                            continue;
                        }
                        ForInit::Expression(_) => continue,
                    }
                }
                StmtKind::For {
                    init: None, body, ..
                } => {
                    pending.push(*body);
                    continue;
                }
                _ => continue,
            };
            if decl.kind == DeclKind::Var {
                vars.extend(
                    decl.bindings
                        .iter()
                        .map(|b| (b.name.as_str(), b.span.start.offset, b.init)),
                );
            }
        }
        vars
    }

    fn hoist_vars(&mut self, p: &Program, body: &[StmtId]) -> Result<()> {
        let scope = self.scopes.len() - 1;
        for (name, offset, init) in Self::var_bindings(p, body) {
            // A script var declaration reuses the existing global property.
            if self.base == 0 && !self.eval && !self.module_body && self.mutable_intrinsic(name) {
                continue;
            }
            if matches!(
                self.scopes[scope].get(name).map(|entry| entry.binding),
                Some(Binding::Local { .. })
            ) {
                continue;
            }
            if self.scopes[scope].contains_key(name)
                || (self.base == 0
                    && ((init.is_none()
                        && (self.builtin(name).is_some() || matches!(name, "Math" | "Date")))
                        || matches!(name, "undefined" | "NaN" | "Infinity")))
            {
                return Err(Error::Binding {
                    offset,
                    name: name.into(),
                });
            }
            let entry = if scope != self.base
                && let Some(parameter) = self.scopes[self.base].get(name).copied()
            {
                self.body_var(parameter)?
            } else {
                Entry::local(self.level, self.local()?, true)
            };
            self.scopes[scope].insert(name.into(), entry);
        }
        Ok(())
    }

    fn local(&mut self) -> Result<i32> {
        self.locals = self.locals.checked_add(1).ok_or(Error::Limit)?;
        Ok(-self.locals)
    }

    fn constant(&mut self, value: impl Into<RuntimeValue>) -> Result<i32> {
        let id = FIRST_CONSTANT_REGISTER
            .checked_add(i32::try_from(self.constants.len()).map_err(|_| Error::Limit)?)
            .ok_or(Error::Limit)?;
        self.constants.push(value.into());
        Ok(id)
    }

    fn emit(&mut self, op: &str, args: &[Value]) -> Result<()> {
        self.out.emit(opcode(op), args)?;
        Ok(())
    }

    fn mov(&mut self, dst: i32, src: i32) -> Result<()> {
        self.emit("op_mov", &[Register(dst), Register(src)])
    }

    fn await_into(&mut self, dst: i32, src: i32) -> Result<()> {
        self.mov(dst, src)?;
        self.emit_await(dst)
    }

    fn snapshot(&mut self, src: i32) -> Result<i32> {
        let dst = self.local()?;
        self.mov(dst, src)?;
        Ok(dst)
    }

    fn binary(&mut self, op: BinaryOp, l: i32, r: i32, offset: usize) -> Result<i32> {
        self.binary_into(None, op, l, r, offset)
    }

    fn binary_into(
        &mut self,
        dst: Option<i32>,
        op: BinaryOp,
        l: i32,
        r: i32,
        offset: usize,
    ) -> Result<i32> {
        use BinaryOp::*;
        let name = match op {
            Add => "op_add",
            Sub => "op_sub",
            Mul => "op_mul",
            Pow => "op_pow",
            Div => "op_div",
            Rem => "op_mod",
            BitOr => "op_bitor",
            BitXor => "op_bitxor",
            BitAnd => "op_bitand",
            Shl => "op_lshift",
            Shr => "op_rshift",
            UShr => "op_urshift",
            Eq => "op_eq",
            Ne => "op_neq",
            StrictEq => "op_stricteq",
            StrictNe => "op_nstricteq",
            Lt => "op_less",
            Le => "op_lesseq",
            Gt => "op_greater",
            Ge => "op_greatereq",
            _ => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "binary operator",
                });
            }
        };
        let dst = match dst {
            Some(dst) => dst,
            None => self.local()?,
        };
        let id = opcode(name);
        let slots = OPCODES[id as usize].operands;
        let profiled = slots.get(3).is_some_and(|slot| slot.name == "profileIndex");
        let index = u32::try_from(self.arithmetic_profiles.len()).map_err(|_| Error::Limit)?;
        let args = [
            Register(dst),
            Register(l),
            Register(r),
            Unsigned(index),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ];
        let site = self.out.emit(id, &args[..slots.len()])?;
        if profiled {
            self.arithmetic_profiles
                .push(interpreter::BinaryArithProfile::new(site.offset()));
        }
        if op == UShr {
            self.emit("op_unsigned", &[Register(dst), Register(dst), Unsigned(0)])?
        }
        Ok(dst)
    }

    // op_to_this updates its operand in place. Capture a private slot so
    // defaults, direct eval and arrows all see the very same object.
    fn sloppy_receiver(&mut self, raw: i32) -> Result<i32> {
        let receiver = self.snapshot(raw)?;
        self.emit(
            "op_to_this",
            &[Register(receiver), Unsigned(1), Unsigned(0)],
        )?;
        Ok(receiver)
    }

    fn global_object(&mut self) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        self.sloppy_receiver(undefined)
    }

    fn identifier(&mut self, name: &str, offset: usize) -> Result<i32> {
        if self.dynamic_name(name) {
            if let Some(value) = self.read_single_global(name, false)? {
                return Ok(value);
            }
            let object = self.resolve_object(name)?;
            return self.read_object_name(name, offset, object, false);
        }
        self.static_identifier(name, offset)
    }

    fn static_identifier(&mut self, name: &str, offset: usize) -> Result<i32> {
        match self.resolve(name)? {
            Some(Binding::Local { slot, .. }) => return self.load(slot),
            Some(Binding::Function(index)) => return self.function_value(index, true),
            Some(Binding::Arguments) => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "arguments object",
                });
            }
            None => {}
        }
        match name {
            "globalThis" | "this" => self.global_object(),
            "undefined" => self.constant(Word::UNDEFINED),
            "Promise" => self.emit_call(
                Callee::Host(Host::PromiseValue),
                &[],
                (offset, offset),
                false,
            ),
            "drainMicrotasks" | "print" if self.shell => self.emit_call(
                Callee::Host(Host::ShellFunction(name == "print")),
                &[],
                (offset, offset),
                false,
            ),
            "Symbol" => self.emit_call(
                Callee::Host(Host::SymbolObject),
                &[],
                (offset, offset),
                false,
            ),
            // Value exposed by the pinned release shell with its default options.
            "testLoopCount" if self.shell => self.constant(Word::from_i32(10_000)),
            "NaN" => self.constant(Word::nan()),
            "Infinity" => self.constant(Word::from_number_purified(f64::INFINITY)),
            _ if matches!(
                name,
                "Proxy"
                    | "JSON"
                    | "Intl"
                    | "Temporal"
                    | "encodeURI"
                    | "encodeURIComponent"
                    | "decodeURI"
                    | "decodeURIComponent"
                    | "escape"
                    | "unescape"
            ) || self.shell
                && (matches!(
                    name,
                    "createGlobalObject"
                        | "WebAssemblyMemoryMode"
                        | "wasmTestLoopCount"
                        | "runString"
                        | "checkModuleSyntax"
                        | "checkScriptSyntax"
                        | "setTimeout"
                        | "quit"
                        | "Math"
                        | "WebAssembly"
                        | "parseInt"
                        | "parseFloat"
                        | "isNaN"
                        | "isFinite"
                ) || builtins::is_buffer_constructor(name)) =>
            {
                let global = self.global_object()?;
                let key = self.constant(RuntimeValue::text(name))?;
                self.get_member((global, key))
            }
            "Number" => self.emit_call(
                Callee::Host(Host::NumberValue),
                &[],
                (offset, offset),
                false,
            ),
            "Boolean" => self.emit_call(
                Callee::Host(Host::BooleanValue),
                &[],
                (offset, offset),
                false,
            ),
            "String" => self.emit_call(
                Callee::Host(Host::StringValue),
                &[],
                (offset, offset),
                false,
            ),
            "BigInt" => self.emit_call(
                Callee::Host(Host::BigIntValue),
                &[],
                (offset, offset),
                false,
            ),
            "RegExp" => self.emit_call(
                Callee::Host(Host::RegExpValue),
                &[],
                (offset, offset),
                false,
            ),
            // `$vm` is a pinned shell control that this shell does not
            // install. Referencing it is a runtime ReferenceError, not a
            // compile-time binding refusal.
            "$vm" if self.shell => self.missing_in_default(name),
            _ if self.is_hidden_name(name) && self.builtin(name).is_none() => {
                self.missing_in_default(name)
            }
            _ if self.plain_free_name(name) => match self.read_single_global(name, false)? {
                Some(value) => Ok(value),
                None => Err(Error::Binding {
                    offset,
                    name: name.to_owned(),
                }),
            },
            _ => Err(Error::Binding {
                offset,
                name: name.to_owned(),
            }),
        }
    }

    fn static_constant(
        &mut self,
        p: &Program,
        object: ExprId,
        property: &crate::parser::Property,
    ) -> Result<Option<i32>> {
        let ExprKind::Identifier(name) = &p.expr(object).kind else {
            return Ok(None);
        };
        if self.binding(name).is_some() || self.dynamic_name(name) {
            return Ok(None);
        }
        let literal;
        let key = match property {
            crate::parser::Property::Named(name) => name.as_str(),
            crate::parser::Property::Computed(id) => {
                let ExprKind::String(units) = &p.expr(*id).kind else {
                    return Ok(None);
                };
                literal = match String::from_utf16(units) {
                    Ok(value) => value,
                    Err(_) => return Ok(None),
                };
                &literal
            }
            crate::parser::Property::Private(_) => return Ok(None),
        };
        let value = match name.as_str() {
            "Math" if !self.shell => math_builtins::constant(key),
            "Number" => number_constant(key),
            _ => return Ok(None),
        };
        let Some(value) = value else {
            return Ok(None);
        };
        self.constant(Word::from_number_purified(value)).map(Some)
    }

    // Each instruction inherits the innermost operation being compiled.
    // Coalesce empty ranges (e.g. constants) and adjacent equal locations.
    fn mark_location(&mut self, position: usize) -> usize {
        let pc = self.out.position();
        let previous = self.locations.last().map_or(0, |&(_, pos)| pos);
        if self.locations.last().is_some_and(|&(start, _)| start == pc) {
            self.locations.pop();
        }
        if self
            .locations
            .last()
            .is_none_or(|&(_, pos)| pos != position)
        {
            self.locations.push((pc, position));
        }
        previous
    }

    fn expr(&mut self, p: &Program, id: ExprId, depth: u16) -> Result<i32> {
        self.expr_with_name(p, id, depth, InferredName::None)
    }

    // Named evaluation applies to the initializer itself, never to a
    // class nested inside a conditional, comma expression or call.
    fn expr_with_name(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
        inferred_name: InferredName<'_>,
    ) -> Result<i32> {
        let start = self.out.position();
        let divot = p.expr(id).divot;
        let previous = self.mark_location(divot);
        let result = self.expression_body(p, id, depth, inferred_name)?;
        self.mark_location(previous);
        self.expression_range(p, id, start)?;
        Ok(result)
    }

    /// Record the source range of the code `id` emitted from `start`.
    fn expression_range(&mut self, p: &Program, id: ExprId, start: usize) -> Result<()> {
        let end = self.out.position();
        if start < end {
            let (left, right) = p.operation_span(id);
            let unit = |n: usize| u32::try_from(n).map_err(|_| Error::Limit);
            self.ranges.push(ExpressionRange {
                bytecode: unit(start)?..unit(end)?,
                source: unit(left)?..unit(right)?,
                divot: unit(p.expr(id).divot)?,
            });
        }
        Ok(())
    }

    /// Whether this code may use jumps that compare: a script, or a function
    /// the optimizing tier cannot accept, which takes them apart.
    fn fuses(&self) -> bool {
        self.is_script() || !self.optimizing_shape
    }

    /// The operands of a chain of one logical operator, left to right.
    fn operands(p: &Program, id: ExprId, operator: BinaryOp) -> Vec<ExprId> {
        let mut found = Vec::new();
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            match p.expr(id).kind {
                ExprKind::Binary { op, left, right } if op == operator => {
                    pending.extend([right, left]);
                }
                _ => found.push(id),
            }
        }
        found
    }

    /// Whether every operand but the last is a comparison, so that the chain's
    /// value is a known boolean whenever it leaves early.
    fn jumping_chain(p: &Program, id: ExprId, operator: BinaryOp) -> bool {
        let operands = Self::operands(p, id, operator);
        operands.split_last().is_some_and(|(_, early)| {
            early.len() > 1
                && early.iter().all(|&id| {
                    matches!(
                        p.expr(id).kind,
                        ExprKind::Binary {
                            op: BinaryOp::Eq
                                | BinaryOp::Ne
                                | BinaryOp::StrictEq
                                | BinaryOp::StrictNe,
                            ..
                        }
                    )
                })
        })
    }

    // The result starts as the value an early exit leaves, each comparison
    // jumps past the rest, and only the last operand writes it.
    fn logical_chain(
        &mut self,
        p: &Program,
        id: ExprId,
        operator: BinaryOp,
        depth: u16,
    ) -> Result<i32> {
        let operands = Self::operands(p, id, operator);
        let Some((&last, early)) = operands.split_last() else {
            return Err(Error::Limit);
        };
        let or = operator == BinaryOp::Or;
        let preset = self.constant(Word::from_bool(or))?;
        let dst = self.snapshot(preset)?;
        let end = self.out.new_label();
        for &operand in early {
            self.branch_if(p, operand, or, end, depth)?;
        }
        self.expr_into(p, last, dst, depth)?;
        self.out.bind(end)?;
        Ok(dst)
    }

    /// A left-associative chain is as deep as it is long, so walk its left
    /// spine in a loop rather than counting each operator against the depth.
    fn binary_chain(&mut self, p: &Program, id: ExprId, left: ExprId, next: u16) -> Result<i32> {
        let mut inner = Vec::new();
        let mut leaf = left;
        while let ExprKind::Binary { left, .. } = &p.expr(leaf).kind {
            inner.push(leaf);
            leaf = *left;
        }
        let start = self.out.position();
        // Each inner operator locates its code as if it were compiled alone.
        let previous: Vec<_> = inner
            .iter()
            .map(|&node| self.mark_location(p.expr(node).divot))
            .collect();
        // A direct read is safe only with respect to the innermost
        // operator and its right operand, not the outermost expression.
        let first = inner.last().copied().unwrap_or(id);
        let ExprKind::Binary { op, right, .. } = &p.expr(first).kind else {
            return Err(Error::Limit);
        };
        let mut value = match self.try_direct_binary_left(p, *op, leaf, *right)? {
            Some(reg) => reg,
            None => self.expr(p, leaf, next)?,
        };
        for (&node, previous) in inner.iter().zip(previous).rev() {
            value = self.binary_operator(p, node, value, next)?;
            self.mark_location(previous);
            self.expression_range(p, node, start)?;
        }
        self.binary_operator(p, id, value, next)
    }

    /// The operator of one binary node, whose left operand is in `left`.
    fn binary_operator(&mut self, p: &Program, id: ExprId, left: i32, next: u16) -> Result<i32> {
        let e = p.expr(id);
        let offset = e.span.start.offset;
        let ExprKind::Binary {
            op,
            left: left_expr,
            right,
        } = &e.kind
        else {
            return Err(Error::Limit);
        };
        let left_expr = *left_expr;
        if *op == BinaryOp::Instanceof {
            let constructor = self.constructor_operand(p, *right, next)?;
            let dst = self.local()?;
            let scratch = self.local()?;
            self.expression_spans
                .insert(self.out.position(), (offset, e.span.end.offset));
            self.emit(
                "op_instanceof",
                &[
                    Register(dst),
                    Register(left),
                    Register(constructor),
                    Register(scratch),
                    Unsigned(0),
                    Unsigned(0),
                ],
            )?;
            return Ok(dst);
        }
        if *op == BinaryOp::In {
            let base = self.expr(p, *right, next)?;
            let dst = self.local()?;
            let primitive_key = matches!(
                p.expr(left_expr).kind,
                ExprKind::Number(_)
                    | ExprKind::BigInt { .. }
                    | ExprKind::String(_)
                    | ExprKind::Template { .. }
                    | ExprKind::Bool(_)
                    | ExprKind::Null
            );
            if primitive_key {
                self.expression_spans.insert(
                    self.out.position(),
                    (e.span.start.offset, e.span.end.offset),
                );
                self.emit(
                    "op_in_by_val",
                    &[Register(dst), Register(base), Register(left)],
                )?;
                return Ok(dst);
            }
            // JSC checks the right-hand object before converting the
            // left key. Keep the original opcode on the non-object
            // branch so its expression-specific error survives.
            let object = self.conversion_test("op_is_object", base)?;
            let convert = self.out.new_label();
            let done = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(object)], convert)?;
            self.expression_spans.insert(
                self.out.position(),
                (e.span.start.offset, e.span.end.offset),
            );
            self.emit(
                "op_in_by_val",
                &[Register(dst), Register(base), Register(left)],
            )?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(convert)?;
            let key = self.property_key_with_hooks(left, (offset, e.span.end.offset))?;
            self.expression_spans.insert(
                self.out.position(),
                (e.span.start.offset, e.span.end.offset),
            );
            self.emit(
                "op_in_by_val",
                &[Register(dst), Register(base), Register(key)],
            )?;
            self.out.bind(done)?;
            return Ok(dst);
        }
        if *op == BinaryOp::Comma {
            return self.expr(p, *right, next);
        }
        let branch = match op {
            BinaryOp::And => "op_jfalse",
            BinaryOp::Or => "op_jtrue",
            BinaryOp::Nullish => "op_jnundefined_or_null",
            _ => {
                let r = match self.try_direct_local(p, *right)? {
                    Some(reg) => reg,
                    None => self.expr(p, *right, next)?,
                };
                return self.binary(*op, left, r, offset);
            }
        };
        // A comparison or a logical operator has a result register that
        // nothing else reads, so a chain of them needs only that one.
        let dst = if left < 0 && self.owns_result(p, left_expr) {
            left
        } else {
            self.snapshot(left)?
        };
        let end = self.out.new_label();
        self.out.branch(opcode(branch), &[Register(dst)], end)?;
        self.expr_into(p, *right, dst, next)?;
        self.out.bind(end)?;
        Ok(dst)
    }

    // Whether the register that evaluating `id` returned is a fresh one. A
    // name that resolves at run time is read into a register of its own.
    fn owns_result(&self, p: &Program, id: ExprId) -> bool {
        if let ExprKind::Identifier(name) = &p.expr(id).kind {
            return name != "arguments" && self.dynamic_name(name);
        }
        matches!(
            p.expr(id).kind,
            ExprKind::Binary {
                op: BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::StrictEq
                    | BinaryOp::StrictNe
                    | BinaryOp::And
                    | BinaryOp::Or
                    | BinaryOp::Nullish,
                ..
            }
        )
    }

    // Evaluate `id` into `dst`, which nothing reads until it is written. A
    // comparison of two names or literals writes it directly.
    fn expr_into(&mut self, p: &Program, id: ExprId, dst: i32, depth: u16) -> Result<()> {
        let simple = |id| {
            matches!(
                p.expr(id).kind,
                ExprKind::Identifier(_) | ExprKind::Number(_) | ExprKind::String(_)
            )
        };
        if let ExprKind::Binary { op, left, right } = p.expr(id).kind
            && matches!(
                op,
                BinaryOp::Eq | BinaryOp::Ne | BinaryOp::StrictEq | BinaryOp::StrictNe
            )
            && simple(left)
            && simple(right)
        {
            let start = self.out.position();
            let previous = self.mark_location(p.expr(id).divot);
            let l = match self.try_direct_binary_left(p, op, left, right)? {
                Some(reg) => reg,
                None => self.expr(p, left, depth)?,
            };
            let r = match self.try_direct_local(p, right)? {
                Some(reg) => reg,
                None => self.expr(p, right, depth)?,
            };
            self.binary_into(Some(dst), op, l, r, p.expr(id).span.start.offset)?;
            self.mark_location(previous);
            return self.expression_range(p, id, start);
        }
        let value = self.expr(p, id, depth)?;
        self.mov(dst, value)
    }

    fn expression_body(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
        inferred_name: InferredName<'_>,
    ) -> Result<i32> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let next = depth + 1;
        let e = p.expr(id);
        let offset = e.span.start.offset;
        match &e.kind {
            ExprKind::String(units) => self.constant(RuntimeValue::String(units.as_slice().into())),
            ExprKind::RegExp { pattern, flags } => self.regex_literal(pattern, *flags, e.span),
            ExprKind::Template {
                chunks,
                substitutions,
            } => self.template(p, chunks, substitutions, next, offset),
            ExprKind::TaggedTemplate { tag, template } => {
                self.tagged_template(p, *tag, *template, next, p.operation_span(id))
            }
            ExprKind::Object(_) | ExprKind::ObjectLiteral(_) | ExprKind::Array(_) => {
                self.literal(p, e, next)
            }
            ExprKind::Member {
                object, property, ..
            } => {
                if matches!(p.expr(*object).kind, ExprKind::Super) {
                    let (_, value, _) = self.super_member(p, property, offset, next)?;
                    return Ok(value);
                }
                if let Some(kind) = self.prototype_kind(p, *object, property)
                    && matches!(&p.expr(*object).kind, ExprKind::Identifier(name) if !self.dynamic_name(name))
                    && !matches!(
                        kind,
                        interpreter::PrototypeKind::Array
                            | interpreter::PrototypeKind::Object
                            | interpreter::PrototypeKind::Map
                            | interpreter::PrototypeKind::Set
                    )
                {
                    return self.emit_call(
                        Callee::Host(Host::Prototype(kind)),
                        &[],
                        (offset, e.span.end.offset),
                        false,
                    );
                }
                if let Some(kind) = self.well_known_symbol(p, *object, property) {
                    return self.emit_call(
                        Callee::Host(Host::WellKnownSymbol(kind)),
                        &[],
                        (offset, e.span.end.offset),
                        false,
                    );
                }
                if let Some(value) = self.static_constant(p, *object, property)? {
                    return Ok(value);
                }
                let pair = self.member_read(p, id, next)?;
                if Self::spelled_key(p, property).as_deref() == Some("flags") {
                    return self.regexp_flags_member(pair, (offset, e.span.end.offset));
                }
                self.read_member(p, id, pair)
            }
            ExprKind::PrivateIn { name, object } => {
                let base = self.expr(p, *object, next)?;
                let key = self.identifier(name, offset)?;
                self.has_private(name, base, key)
            }
            ExprKind::OptionalChain(inner) => self.optional_chain(p, *inner, next, false),
            ExprKind::Unary {
                op: UnaryOp::Delete,
                argument,
            } => match p.expr(*argument).kind {
                ExprKind::OptionalChain(inner) => self.optional_chain(p, inner, next, true),
                ExprKind::Member { .. } => {
                    self.delete_member(p, *argument, next, p.operation_span(id))
                }
                ExprKind::Identifier(ref name) if !self.strict && self.dynamic_name(name) => {
                    self.delete_object_name(name)
                }
                ExprKind::Identifier(ref name) if !self.strict => self.constant(Word::from_bool(
                    self.binding(name).is_none() && !self.host_global(name),
                )),
                // Any other operand is no reference: it is evaluated, and the
                // deletion succeeds.
                _ => {
                    self.expr(p, *argument, next)?;
                    self.constant(Word::TRUE)
                }
            },
            ExprKind::Number(n) => self.constant(Word::from_number_purified(*n)),
            ExprKind::BigInt { digits, radix } => {
                let value = crate::bigint::BigInt::from_str_radix(digits, u32::from(*radix))
                    .map_err(|_| Error::Unsupported {
                        offset,
                        feature: "BigInt literal",
                    })?;
                self.constant(RuntimeValue::BigInt(Arc::new(value)))
            }
            ExprKind::Bool(b) => self.constant(Word::from_bool(*b)),
            ExprKind::Null => self.constant(Word::NULL),
            ExprKind::Identifier(name) => self.identifier(name, offset),
            ExprKind::Yield { value, delegate } => {
                let src = match value {
                    Some(id) => self.expr(p, *id, next)?,
                    None => self.constant(Word::UNDEFINED)?,
                };
                if *delegate {
                    self.delegate_yield(src, (offset, p.expr(id).span.end.offset))
                } else {
                    self.yield_expression(src)
                }
            }
            ExprKind::Unary { op, argument } => {
                // A bare unresolvable name is special to typeof. Never bypass
                // lexical initialization checks or evaluate an operand twice.
                if *op == UnaryOp::Typeof
                    && let ExprKind::Identifier(name) = &p.expr(*argument).kind
                {
                    if self.dynamic_name(name) {
                        let value = match self.read_single_global(name, true)? {
                            Some(value) => value,
                            None => {
                                let object = self.resolve_object(name)?;
                                self.read_object_name(name, offset, object, true)?
                            }
                        };
                        let dst = self.local()?;
                        self.emit("op_typeof", &[Register(dst), Register(value)])?;
                        return Ok(dst);
                    }
                    let known = match self.binding(name) {
                        Some(Binding::Function(_)) => {
                            self.resolve(name)?;
                            Some("function")
                        }
                        Some(_) => None,
                        None if self.builtin(name).is_some() => Some("function"),
                        None => match name.as_str() {
                            "Math" | "globalThis" | "WebAssembly" | "JSON" | "Intl"
                            | "Temporal" => Some("object"),
                            "Date" | "Promise" => Some("function"),
                            "WebAssemblyMemoryMode"
                            | "drainMicrotasks"
                            | "createGlobalObject"
                            | "runString"
                            | "checkModuleSyntax"
                            | "checkScriptSyntax"
                            | "setTimeout"
                            | "quit"
                                if self.shell =>
                            {
                                Some("function")
                            }
                            "testLoopCount" | "wasmTestLoopCount" if self.shell => Some("number"),
                            "noInline"
                            | "noDFG"
                            | "noFTL"
                            | "neverInlineFunction"
                            | "noOSRExitFuzzing"
                            | "optimizeNextInvocation"
                                if self.shell =>
                            {
                                Some("function")
                            }
                            "NaN" | "Infinity" => Some("number"),
                            _ => Some("undefined"),
                        },
                    };
                    if let Some(kind) = known {
                        return self.constant(RuntimeValue::text(kind));
                    }
                }
                let src = if *op != UnaryOp::Await
                    && let Some(reg) = self.try_direct_local(p, *argument)?
                {
                    reg
                } else {
                    self.expr(p, *argument, next)?
                };
                let dst = self.local()?;
                let args = [Register(dst), Register(src), Unsigned(0), Unsigned(0x7e)];
                match op {
                    UnaryOp::Await => {
                        // A fresh local keeps the operand intact across suspension
                        // and receives the fulfillment value on resumption.
                        self.await_into(dst, src)?;
                    }
                    UnaryOp::Typeof => self.emit("op_typeof", &args[..2])?,
                    UnaryOp::Plus => {
                        // ToNumber of an object runs its conversion hooks as
                        // ordinary calls before the number is taken.
                        let call = (offset, p.expr(id).span.end.offset);
                        let primitive = self.primitive(src, call, conversion::Hint::Number)?;
                        self.emit(
                            "op_to_number",
                            &[Register(dst), Register(primitive), Unsigned(0)],
                        )?
                    }
                    UnaryOp::Minus => self.emit("op_negate", &args)?,
                    UnaryOp::Not => self.emit("op_not", &args[..2])?,
                    UnaryOp::BitNot => self.emit("op_bitnot", &args[..3])?,
                    UnaryOp::Void => return self.constant(Word::UNDEFINED),
                    _ => {
                        return Err(Error::Unsupported {
                            offset,
                            feature: "unary operator",
                        });
                    }
                }
                Ok(dst)
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                ..
            } if self.fuses() && Self::jumping_chain(p, id, *op) => {
                self.logical_chain(p, id, *op, next)
            }
            ExprKind::Binary { left, .. } => self.binary_chain(p, id, *left, next),
            ExprKind::Conditional {
                test,
                consequent,
                alternate,
            } => {
                let no = self.out.new_label();
                let end = self.out.new_label();
                self.branch_if(p, *test, false, no, next)?;
                let yes = self.expr(p, *consequent, next)?;
                let dst = self.snapshot(yes)?;
                self.out.branch(opcode("op_jmp"), &[], end)?;
                self.out.bind(no)?;
                let alt = self.expr(p, *alternate, next)?;
                self.mov(dst, alt)?;
                self.out.bind(end)?;
                Ok(dst)
            }
            ExprKind::Assignment { op, target, value } => {
                self.assignment(p, *op, *target, *value, next)
            }
            ExprKind::Construct { callee, arguments }
                if matches!(&p.expr(*callee).kind,
                    ExprKind::Member { object, property, .. }
                        if matches!(self.method(p, *object, property), Some(Host::WebAssembly(_))) && !spread::contains(p, arguments)) =>
            {
                self.call(p, id, next)
            }
            // Preserve construction mode for RegExp identity and specialize only
            // direct construction of unshadowed globals.
            ExprKind::Construct { callee, arguments }
                if matches!(&p.expr(*callee).kind, ExprKind::Identifier(name)
                    if (matches!(name.as_str(), "RegExp" | "BigInt" | "Symbol"
                        | "Number" | "Boolean" | "String")
                        || builtins::is_buffer_constructor(name) && !(self.shell && builtins::constructs_by_frame(name)))
                        && !(spread::contains(p, arguments) && matches!(name.as_str(), "Number" | "Boolean" | "BigInt"))
                        && self.binding(name).is_none() && !self.dynamic_name(name)) =>
            {
                self.call(p, id, next)
            }
            ExprKind::Call { .. } => self.call(p, id, next),
            ExprKind::Update {
                op,
                argument,
                prefix,
            } => self.update(p, *op, *argument, *prefix, next),
            ExprKind::Construct { callee, arguments } => {
                let call = p.operation_span(id);
                if let ExprKind::Identifier(name) = &p.expr(*callee).kind
                    && self.binding(name).is_none()
                    && !self.is_hidden_name(name)
                    && !self.plain_free_name(name)
                    && !(self.shell && builtins::constructs_by_frame(name))
                    && !self.dynamic_name(name)
                    && !matches!(
                        name.as_str(),
                        "undefined"
                            | "NaN"
                            | "Infinity"
                            | "globalThis"
                            | "createGlobalObject"
                            | "runString"
                            | "checkModuleSyntax"
                            | "checkScriptSyntax"
                            | "setTimeout"
                            | "quit"
                            | "Promise"
                            | "Array"
                            | "Proxy"
                            | "Number"
                            | "Boolean"
                            | "BigInt"
                            | "parseInt"
                            | "parseFloat"
                            | "isNaN"
                            | "isFinite"
                    )
                {
                    // Keep unsupported built-in constructors explicit.
                    return Err(Error::Unsupported {
                        offset,
                        feature: "constructor",
                    });
                }
                // The same captured function supplies the callee and new.target.
                // Its current prototype is consulted only after expansion.
                let target = self.constructor_operand(p, *callee, next)?;
                if spread::contains(p, arguments) {
                    let list = self.spread_arguments(p, arguments, next)?;
                    return self.emit_varargs(
                        Callee::Register(target),
                        target,
                        list,
                        call,
                        CallKind::Construct,
                    );
                }
                let mut args = Vec::with_capacity(arguments.len());
                for &arg in arguments {
                    args.push(self.expr(p, arg, next)?);
                }
                self.emit_call_with_receiver(
                    Callee::Register(target),
                    &args,
                    call,
                    true,
                    Some(target),
                )
            }
            ExprKind::Class(class) => self.class_definition(p, class, offset, next, inferred_name),
            ExprKind::Super => Err(Error::Unsupported {
                offset,
                feature: "super",
            }),
            ExprKind::Spread(_) => Err(Error::Unsupported {
                offset,
                feature: "spread outside an array literal or script call",
            }),
            ExprKind::This => self.identifier("this", offset),
            ExprKind::NewTarget => self.identifier("new.target", offset),
            ExprKind::ImportMeta => self.static_identifier("import.meta", offset),
            ExprKind::DynamicImport(specifier) => self.dynamic_import(
                p,
                *specifier,
                p.import_options.get(&id),
                next,
                (offset, e.span.end.offset),
            ),
            ExprKind::Function(id) | ExprKind::Arrow { function: id, .. } => {
                self.function_expression(p, *id, next, inferred_name)
            }
        }
    }

    // A function or arrow expression, with the name its destination gives it.
    // Kept out of `expression_body`, whose frame every nested expression pays.
    #[inline(never)]
    fn function_expression(
        &mut self,
        p: &Program,
        id: parser::FunctionId,
        depth: u16,
        inferred_name: InferredName<'_>,
    ) -> Result<i32> {
        let index = self.direct_function(p, id, None, depth)?;
        // Top-level module declarations are observable through imports,
        // including anonymous default expressions and arrow functions.
        if self.module_body
            && let InferredName::Binding(binding) = inferred_name
        {
            let name = p.function(id).name.as_deref().unwrap_or(binding);
            let key = self.constant(RuntimeValue::text(name))?;
            return self.named_function(p, Some(id), index, key);
        }
        let value = self.function_value(index, false)?;
        let function = p.function(id);
        // An explicit name survives grouping. Only an anonymous
        // definition can take the identifier of its destination.
        let key = if let Some(name) = &function.name {
            if function.is_async || function.is_generator {
                return Ok(value);
            }
            self.constant(RuntimeValue::text(name))?
        } else {
            match inferred_name {
                InferredName::Binding(name) => self.constant(RuntimeValue::text(name))?,
                InferredName::Property(key) => key,
                InferredName::Computed(key) => {
                    self.name_computed(value, key)?;
                    return Ok(value);
                }
                InferredName::None => return Ok(value),
            }
        };
        self.emit("op_set_function_name", &[Register(value), Register(key)])?;
        Ok(value)
    }

    fn template(
        &mut self,
        p: &Program,
        chunks: &[parser::TemplateChunk],
        substitutions: &[ExprId],
        depth: u16,
        offset: usize,
    ) -> Result<i32> {
        if substitutions.is_empty() {
            let text = chunks[0].cooked.as_deref().ok_or(Error::Unsupported {
                offset,
                feature: "tagged template escape",
            })?;
            return self.constant(RuntimeValue::String(text.into()));
        }

        // Reserve the op_strcat operand block first. op_strcat reads src,
        // src - 1, ... in allocation order, so every segment must stay
        // contiguous even when an expression allocates its own temporaries.
        let count = substitutions.len()
            + chunks
                .iter()
                .filter(|chunk| chunk.cooked.as_deref().is_some_and(|text| !text.is_empty()))
                .count();
        let mut slots = Vec::with_capacity(count);
        for _ in 0..count {
            slots.push(self.local()?);
        }

        let mut slot = slots.iter();
        for (index, chunk) in chunks.iter().enumerate() {
            let text = chunk.cooked.as_deref().ok_or(Error::Unsupported {
                offset,
                feature: "tagged template escape",
            })?;
            if !text.is_empty() {
                let dst = *slot.next().expect("template string slot");
                let src = self.constant(RuntimeValue::String(text.into()))?;
                self.mov(dst, src)?;
            }
            if let Some(&substitution) = substitutions.get(index) {
                let dst = *slot.next().expect("template substitution slot");
                let src = self.expr(p, substitution, depth)?;
                self.emit("op_to_string", &[Register(dst), Register(src)])?;
            }
        }
        debug_assert!(slot.next().is_none());

        let first = slots[0];
        if count == 1 {
            return Ok(first);
        }
        let count = i32::try_from(count).map_err(|_| Error::Limit)?;
        self.emit("op_strcat", &[Register(first), Register(first), Int(count)])?;
        Ok(first)
    }

    // Mandatory try/catch/finally blocks can enter here directly. Keep the
    // recursive statement dispatcher off the stack for their braces.
    fn block(&mut self, p: &Program, id: StmtId, depth: u16) -> Result<()> {
        let StmtKind::Block(body) = &p.stmt(id).kind else {
            unreachable!("expected block statement")
        };
        let start = self.locals;
        self.enter_block(p, body, depth)?;
        let end = self.locals;
        self.scoped_statements(p, body, depth)?;
        self.leave_scope();
        // Block-local bindings expire at the closing brace. Escaped
        // closures still read the slots in the block's capture table.
        if start < end {
            self.dead_temporaries
                .push((self.out.position(), start as usize..end as usize));
        }
        Ok(())
    }

    // Bindings are reserved before their statements. Expression scratch
    // locals cannot be read after the statement, except through captures.
    // Keep the boundary off the instruction stream and preserve call budgets.
    fn end_temporaries(&mut self, start: i32) {
        if self.locals > start {
            self.dead_temporaries
                .push((self.out.position(), start as usize..self.locals as usize));
        }
    }

    fn statement(&mut self, p: &Program, id: StmtId, depth: u16) -> Result<()> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let next = depth + 1;
        let stmt = p.stmt(id);
        let offset = stmt.span.start.offset;
        self.mark_location(offset);
        let exit = p.labelled_statements.contains(&id).then(|| {
            let stop = self.out.new_label();
            self.controls.push(Control::Labelled { stop, offset });
            stop
        });
        let start = self.locals;
        match &stmt.kind {
            StmtKind::Empty => {}
            // Without an attached observability observer op_debug is a no-op.
            StmtKind::Debugger => {
                self.emit("op_debug", &[Unsigned(3), Register(0)])?;
            }
            StmtKind::PatternDeclaration(pattern) => self.pattern_declaration(p, pattern, next)?,
            StmtKind::Class(class) => self.class_declaration(p, class, offset, next)?,
            StmtKind::ForIn { left, right, body } => {
                self.enumeration(p, left, *right, *body, enumeration::Kind::Keys, next)?;
            }
            StmtKind::ForOf { left, right, body } => {
                self.enumeration(p, left, *right, *body, enumeration::Kind::Values, next)?;
            }
            StmtKind::ForAwaitOf { left, right, body } => {
                self.enumeration(p, left, *right, *body, enumeration::Kind::Async, next)?;
            }
            StmtKind::Throw(value) => {
                let reg = self.expr(p, *value, next)?;
                self.emit("op_throw", &[Register(reg)])?;
            }
            StmtKind::Try {
                body,
                handler,
                finalizer,
            } => {
                self.try_statement(p, *body, handler.as_ref(), *finalizer, next)?;
            }
            StmtKind::Expression(e) => {
                if self.is_script() {
                    let value = self.expr(p, *e, next)?;
                    self.mov(self.completion, value)?;
                } else {
                    self.effect(p, *e, next)?;
                }
                self.end_temporaries(start);
            }
            StmtKind::Declaration(decl) => {
                self.declaration(p, decl, next)?;
                if !decl.kind.is_resource() {
                    self.end_temporaries(start);
                }
            }
            StmtKind::LabelledBreak(label) => {
                let (index, target) = self
                    .controls
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(index, control)| match control {
                        Control::Labelled { stop, offset } if label == offset => {
                            Some((index, *stop))
                        }
                        _ => None,
                    })
                    .ok_or(Error::Unsupported {
                        offset,
                        feature: "unbound statement label",
                    })?;
                self.transfer(finally::Transfer::Jump { index, target })?;
            }
            StmtKind::Block(_) => self.block(p, id, next)?,
            StmtKind::With { object, body } => self.with_statement(p, *object, *body, next)?,
            StmtKind::If {
                test,
                consequent,
                alternate,
            } => {
                let no = self.out.new_label();
                if self.is_script() {
                    let undefined = self.constant(Word::UNDEFINED)?;
                    self.mov(self.completion, undefined)?;
                }
                self.branch_if(p, *test, false, no, next)?;
                self.statement(p, *consequent, next)?;
                if let Some(other) = alternate {
                    let end = self.out.new_label();
                    self.out.branch(opcode("op_jmp"), &[], end)?;
                    self.out.bind(no)?;
                    self.statement(p, *other, next)?;
                    self.out.bind(end)?;
                } else {
                    self.out.bind(no)?;
                }
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.switch(p, *discriminant, cases, next)?;
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::LoopJump { .. } => {
                let (is_break, mut skip) = match stmt.kind {
                    StmtKind::LoopJump { is_break, skip } => (is_break, Some(skip)),
                    _ => (matches!(stmt.kind, StmtKind::Break), None),
                };
                let (index, target) = self
                    .controls
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(index, control)| {
                        let label = match control {
                            Control::Loop { stop, step } => {
                                if let Some(remaining) = skip.as_mut()
                                    && *remaining > 0
                                {
                                    *remaining -= 1;
                                    return None;
                                }
                                if is_break { *stop } else { *step }
                            }
                            Control::Switch { stop, .. } if is_break && skip.is_none() => *stop,
                            Control::Switch { .. } | Control::Labelled { .. } => return None,
                        };
                        Some((index, label))
                    })
                    .ok_or(Error::Unsupported {
                        offset,
                        feature: "jump outside loop or switch",
                    })?;
                self.transfer(finally::Transfer::Jump { index, target })?;
            }
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::For { body, .. } => {
                self.scopes.push(HashMap::new());
                let header = match &stmt.kind {
                    StmtKind::For {
                        init: Some(left), ..
                    } => Self::lexical_header(left),
                    _ => None,
                };
                if header.is_some() && !self.controls.is_empty() {
                    self.fresh_environment()?;
                }
                let resources = self.resources.len();
                let (test, update) = match &stmt.kind {
                    StmtKind::DoWhile { .. } => (None, None),
                    StmtKind::While { test, .. } => (Some(*test), None),
                    StmtKind::For {
                        init, test, update, ..
                    } => {
                        match init {
                            Some(ForInit::Expression(e)) => {
                                self.expr(p, *e, next)?;
                            }
                            Some(ForInit::PatternDeclaration(pattern)) => {
                                self.reserve(p, &destructuring::declarations(pattern))?;
                                self.pattern_declaration(p, pattern, next)?;
                            }
                            Some(ForInit::Declaration(d)) => {
                                self.reserve(p, d)?;
                                self.declaration(p, d, next)?;
                            }
                            None => {}
                        }
                        (*test, *update)
                    }
                    _ => unreachable!(),
                };
                if self.is_script() {
                    let undefined = self.constant(Word::UNDEFINED)?;
                    self.mov(self.completion, undefined)?;
                }
                let start = self.out.new_label();
                let step = self.out.new_label();
                let stop = self.out.new_label();
                if header == Some(DeclKind::Let) {
                    self.fresh_environment()?;
                }
                // A class expression in the test or update also needs a
                // fresh environment on each evaluation.
                self.controls.push(Control::Loop { stop, step });
                self.out.bind(start)?;
                if let Some(test) = test {
                    self.branch_if(p, test, false, stop, next)?;
                }
                self.emit("op_loop_hint", &[])?;
                self.statement(p, *body, next)?;
                self.out.bind(step)?;
                if header == Some(DeclKind::Let) {
                    self.fresh_environment()?;
                }
                if let Some(update) = update {
                    self.effect(p, update, next)?;
                }
                if let StmtKind::DoWhile { test, .. } = stmt.kind {
                    self.branch_if(p, test, true, start, next)?;
                } else {
                    self.out.branch(opcode("op_jmp"), &[], start)?;
                }
                self.controls.pop();
                self.out.bind(stop)?;
                self.dispose_to(resources)?;
                self.leave_scope();
            }
            StmtKind::Return(value) => {
                let reg = match value {
                    Some(e) if self.async_generator => {
                        // Await before crossing any enclosing finally, so a rejection
                        // enters the same handlers as an explicit throw here.
                        let value = self.expr(p, *e, next)?;
                        let result = self.snapshot(value)?;
                        self.emit_await(result)?;
                        result
                    }
                    Some(e) if self.finalizers.is_empty() => match self.try_direct_local(p, *e)? {
                        Some(reg) => reg,
                        None => self.expr(p, *e, next)?,
                    },
                    Some(e) => self.expr(p, *e, next)?,
                    None => self.constant(Word::UNDEFINED)?,
                };
                self.transfer(finally::Transfer::Return(reg))?;
            }
            StmtKind::Function(id) => self.publish_function(p, *id)?,
        }
        if let Some(stop) = exit {
            self.controls.pop();
            self.out.bind(stop)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod functions;

#[cfg(test)]
thread_local! {
    static FUSED_BRANCHES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(test)]
mod tests {
    use super::*;
    fn compile_str(text: &str) -> Result<Script> {
        compile(&text.encode_utf16().collect::<Vec<_>>())
    }
    fn eval(text: &str) -> Word {
        compile_str(text).unwrap().execute(10000).unwrap()
    }

    #[test]
    fn order_and_coercions() {
        for (source, expected) in [
            ("let x=4; x + (x=3)", 7.),
            ("let x=1; x++ + ++x", 4.),
            ("let x=1; false && (x=2); x", 1.),
            ("let x=1; true || (x=2); x", 1.),
            ("let x=null; x ?? 3", 3.),
            ("null == undefined ? 2 * (1 + 3) : 0", 8.),
            ("-1 >>> 0", 4294967295.),
            ("~false", -1.),
        ] {
            assert_eq!(eval(source).as_number(), Some(expected), "{source}")
        }
        assert_eq!(eval("false === 0"), Word::FALSE);
    }

    #[test]
    fn loop_control_and_budget() {
        assert_eq!(
            eval("let s=0;for(let i=0;i<20;i++){if(i===3)continue;if(i===6)break;s+=i} s").as_i32(),
            Some(12)
        );
        assert_eq!(eval("var i=5;while(i>0){i--} i").as_i32(), Some(0));
        assert!(matches!(
            compile_str("while(true){}").unwrap().execute(64),
            Err(interpreter::Error::BudgetExceeded(_))
        ));
    }

    #[test]
    fn ordered_host_calls() {
        let code =
            compile_str("let n=1; print(n++,n++,Math.max(3,4),Math.imul(-2,6));Math.round(-0.3)")
                .unwrap();
        let mut collected = Vec::new();
        let end = code
            .execute_with_output(1_000, |args| {
                collected.extend(args.iter().map(|x| x.as_i32()))
            })
            .unwrap();
        assert_eq!(collected, [Some(1), Some(2), Some(4), Some(-12)]);
        assert_eq!(end.as_number().unwrap().to_bits(), (-0.0f64).to_bits());
    }

    fn eval_value(text: &str) -> RuntimeValue {
        compile_str(text).unwrap().execute_value(10_000).unwrap()
    }

    fn template_units(text: &str) -> Vec<u16> {
        match eval_value(text) {
            RuntimeValue::String(units) => units.to_vec(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn template_literals_preserve_utf16_and_order() {
        for (source, expected) in [
            ("``", ""),
            ("`abc`", "abc"),
            ("`a${1}b`", "a1b"),
            ("`${1}${2}${3}`", "123"),
            (
                "`${true}${null}${undefined}${1.5}${-0}${NaN}${Infinity}`",
                "truenullundefined1.50NaNInfinity",
            ),
            ("let x=0; `${x++}${x++}${x}`", "012"),
            ("`a${`b${1}c`}d`", "ab1cd"),
            ("`a${''}b${''}c`", "abc"),
        ] {
            assert_eq!(template_units(source), utf16(expected), "{source}");
        }

        assert_eq!(
            template_units("`\\u{1F600}${'\\uD83D'}\\uDE00`"),
            vec![0xD83D, 0xDE00, 0xD83D, 0xDE00]
        );
    }

    #[test]
    fn templates_convert_objects_and_arrays_and_pass_tag_arguments() {
        assert_eq!(
            template_units("function tag(x){return x[0]} tag`x`"),
            utf16("x")
        );
        for (source, expected) in [
            ("`${{}}`", "[object Object]"),
            ("`${[]}`", ""),
            ("`${[1,2]}`", "1,2"),
            ("let a=[]; a.join=0; `${a}`", "[object Array]"),
        ] {
            assert_eq!(
                compile_str(source).unwrap().execute_value(10_000).unwrap(),
                RuntimeValue::text(expected)
            );
        }
    }

    fn printed(source: &str, fused: bool) -> (Vec<String>, Vec<&'static str>) {
        FUSED_BRANCHES.set(fused);
        let code = compile_str(source);
        FUSED_BRANCHES.set(true);
        let code = code.unwrap();
        let jumps = crate::bytecode::instructions(&code.bytecode().bytes)
            .map(|op| op.unwrap().opcode().name)
            .filter(|name| name.starts_with("op_j"))
            .collect();
        let mut lines = Vec::new();
        code.execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(|arg| format!("{arg:?}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
        (lines, jumps)
    }

    #[test]
    fn fused_compare_and_branch_convert_objects_in_frames() {
        // Each `if` takes one fused jump with the flag, and the same script
        // prints the same lines as the compare and test pair it replaces.
        let source = "
            var log = [];
            function hook(name, value) { return function () { log.push(name); return value; }; }
            var one = { valueOf: hook('one', 1) }, two = { valueOf: hook('two', 2) };
            var text = { toString: hook('text', 'b') }, nan = { valueOf: hook('nan', NaN) };
            function t(f) { log = []; var r = f(); print(r, log.join()); }
            t(function () { if (one < two) return 'lt'; return 'ge'; });
            t(function () { if (one <= two) return 'le'; return 'gt'; });
            t(function () { if (one > two) return 'gt'; return 'le'; });
            t(function () { if (one >= two) return 'ge'; return 'lt'; });
            t(function () { if (one < nan) return 'lt'; return 'nan'; });
            t(function () { if (one >= nan) return 'ge'; return 'nan'; });
            t(function () { if (text > 'a') return 'gt'; return 'le'; });
            t(function () { if (1 == one) return 'eq'; return 'ne'; });
            t(function () { if (one != 1) return 'ne'; return 'eq'; });
            t(function () { if (one == null) return 'eq'; return 'ne'; });
            t(function () { if (one == one) return 'same'; return 'diff'; });
            t(function () { if (2n > one) return 'gt'; return 'le'; });
            t(function () {
                try { if (Symbol() < one) return 'lt'; return 'ge'; } catch (e) { return e.name; }
            });
            t(function () {
                try { if ({ valueOf: function () { throw new RangeError('hook'); } } <= 1) return 'le'; return 'gt'; }
                catch (e) { return e.name; }
            });
            var n = 0;
            for (var i = 0; i < 50; i++) { if (one < two) n++; if (two >= one) n++; if (one != two) n++;
                if (one <= two) n++; if (two > one) n++; if (one == two) n++; }
            print(n);
        ";
        let (plain, none) = printed(source, false);
        let (fused, jumps) = printed(source, true);
        assert_eq!(fused, plain);
        assert!(!plain.is_empty());
        assert!(
            none.iter().all(|name| !name.contains("less")
                && !name.contains("greater")
                && !name.ends_with("eq")),
            "{none:?}"
        );
        for name in [
            "op_jnless",
            "op_jnlesseq",
            "op_jngreater",
            "op_jngreatereq",
            "op_jneq",
            "op_jeq",
        ] {
            assert!(jumps.contains(&name), "{name} {jumps:?}");
        }
    }

    #[test]
    fn general_execution_optimizations_preserve_semantics_and_ordering() {
        let source = r#"
            var log = [];
            // 1. Global Proxy prototype fallback & typeof ordering.
            var origProto = Object.getPrototypeOf(globalThis);
            var proxyProto = new Proxy(Object.create(origProto), {
                has(t, k) {
                    if (k === "proxiedGlobal" || k === "missingProxyGlobal") log.push("has:" + String(k));
                    if (k === "proxiedGlobal") return true;
                    return Reflect.has(t, k);
                },
                get(t, k, r) {
                    if (k === "proxiedGlobal") { log.push("get:" + String(k)); return 77; }
                    return Reflect.get(t, k, r);
                }
            });
            var mid = Object.create(proxyProto);
            Object.setPrototypeOf(globalThis, mid);
            function readGlobal() { return proxiedGlobal; }
            function typeofMissing() { return typeof missingProxyGlobal; }
            var rg = readGlobal();
            var tm = typeofMissing();
            Object.setPrototypeOf(globalThis, origProto);
            if (rg !== 77 || tm !== "undefined") throw new Error("global proxy mismatch");
            if (log.join(",") !== "has:proxiedGlobal,get:proxiedGlobal,has:missingProxyGlobal") {
                throw new Error("global proxy log: " + log.join(","));
            }

            // 2. Global accessor getter & undefined/NaN/Infinity local/with shadowing.
            Object.defineProperty(globalThis, "getterGlobal", {
                get() { log.push("getter"); return 99; },
                configurable: true
            });
            function readGetter() { return getterGlobal; }
            if (readGetter() !== 99 || log[log.length - 1] !== "getter") throw new Error("getter failed");
            delete globalThis.getterGlobal;
            function shadowBuiltins() {
                var a = undefined, b = NaN, c = Infinity;
                var d = (function(undefined) { return undefined; })(42);
                var e;
                with ({ undefined: 11, NaN: 22, Infinity: 33 }) { e = undefined + NaN + Infinity; }
                return a === void 0 && Number.isNaN(b) && c === 1 / 0 && d === 42 && e === 66;
            }
            if (!shadowBuiltins()) throw new Error("shadowBuiltins failed");

            // 3. Computed member key ordering: null[obj] rejects base before ToPrimitive(key),
            //    and obj[k] snapshots base before k.toString() mutates obj.
            var keyLog = [];
            try {
                var n = null;
                void n[{ toString() { keyLog.push("bad"); return "x"; } }];
                throw new Error("expected TypeError");
            } catch (err) {
                if (!(err instanceof TypeError) || keyLog.length !== 0) throw new Error("null[obj] order");
            }
            function mutateBaseInKey() {
                var o = { a: 10 };
                var k = { toString() { o = { a: 99 }; return "a"; } };
                return o[k];
            }
            if (mutateBaseInKey() !== 10) throw new Error("base snapshot violated");

            // 4. Function.prototype.call unwrap: chaining, indirect eval, Proxy target.
            function sum(x, y) { return this.v + x + y; }
            if (Function.prototype.call.call(sum, { v: 10 }, 2, 3) !== 15) throw new Error("call chain");
            var evalOuter = "global";
            function checkIndirectEval() {
                var evalOuter = "local";
                return eval.call(null, "evalOuter");
            }
            if (checkIndirectEval() !== "global") throw new Error("indirect eval via call");
            var proxyFn = new Proxy(function(a) { return a + 1; }, {
                apply(t, thisArg, args) { return t.apply(thisArg, args) * 10; }
            });
            if (Function.prototype.call.call(proxyFn, null, 4) !== 50) throw new Error("proxy call");

            // 5. Direct builtin fallback for Object.values getter, hasOwnProperty object key, Math.max object arg.
            var gvLog = [];
            var withGetter = { a: 1, get b() { gvLog.push("b"); return 2; } };
            if (Object.values(withGetter).join(",") !== "1,2" || gvLog.join(",") !== "b") {
                throw new Error("Object.values getter");
            }
            var hopKey = { toString() { gvLog.push("hop"); return "a"; } };
            if (!Object.prototype.hasOwnProperty.call(withGetter, hopKey) || gvLog.join(",") !== "b,hop") {
                throw new Error("hasOwnProperty key");
            }
            if (Math.max(1, { valueOf() { gvLog.push("max"); return 5; } }) !== 5 || gvLog.join(",") !== "b,hop,max") {
                throw new Error("Math.max valueOf");
            }

            // 6. script_method non-callable error ordering after argument evaluation.
            var argRan = false;
            try {
                ({ m: 123 }).m(argRan = true);
                throw new Error("expected TypeError");
            } catch (err) {
                if (!(err instanceof TypeError) || !argRan) throw new Error("method error order");
            }

            // 7. try_direct_local mutation safety & finally return preservation & fused branch completion.
            function directSafety(x) {
                var a = x + (x = 3);
                var b = (function(p, q) { return p * 10 + q; })(x, x = 5);
                var c = (function(v) { try { return v; } finally { v = 99; } })(7);
                return a === 7 && b === 35 && c === 7;
            }
            if (!directSafety(4)) throw new Error("directSafety failed");
            if (eval("1; if (false) 2;") !== undefined || eval("1; if (true) { 2; }") !== 2) {
                throw new Error("if completion value");
            }
            true
        "#;
        let script = compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), true).unwrap();
        assert_eq!(script.execute(200_000).unwrap().as_bool(), Some(true));

        // 8. Budget accounting is preserved across Function.prototype.call unwrapping.
        let loop_call = "function f() { return f.call(); } f();";
        let script =
            compile_with_shell(&loop_call.encode_utf16().collect::<Vec<_>>(), true).unwrap();
        assert!(matches!(
            script.execute(1_000),
            Err(interpreter::Error::BudgetExceeded(_) | interpreter::Error::StackOverflow)
        ));
    }

    #[test]
    fn template_uses_a_contiguous_strcat_register_block() {
        let code = compile_str("let x=1,y=2; `a${x}b${y}c`").unwrap();
        let ops = crate::bytecode::instructions(&code.bytecode().bytes)
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();

        let conversions: Vec<i32> = ops
            .iter()
            .filter(|op| op.opcode().name == "op_to_string")
            .map(|op| match op.operands().next().unwrap().value {
                Value::Register(register) => register,
                other => panic!("unexpected op_to_string operand: {other:?}"),
            })
            .collect();

        let strcat = ops
            .iter()
            .find(|op| op.opcode().name == "op_strcat")
            .expect("template concatenation");
        let mut operands = strcat.operands();
        let Value::Register(dst) = operands.next().unwrap().value else {
            panic!("op_strcat destination is not a register")
        };
        let Value::Register(src) = operands.next().unwrap().value else {
            panic!("op_strcat source is not a register")
        };
        let Value::Int(count) = operands.next().unwrap().value else {
            panic!("op_strcat count is not an int")
        };

        assert_eq!(dst, src);
        assert_eq!(count, 5);
        assert_eq!(conversions, [src - 1, src - 3]);
        for index in 0..count {
            assert!(src - index < 0, "op_strcat operand is not a local");
        }
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_template_literals() {
        let cases: &[(&str, &str)] = &[
            ("", r"``"),
            ("", r"`abc`"),
            ("", r"`a${1}b`"),
            ("", r"`${1}${2}${3}`"),
            (
                "",
                r"`${true}${null}${undefined}${1.5}${-0}${NaN}${Infinity}`",
            ),
            ("let x=0;", r"`${x++}${x++}${x}`"),
            ("", r"`a${`b${1}c`}d`"),
            ("", r"`\u{1F600}${'\uD83D'}\uDE00`"),
            ("", r"`${'x'}\uD800`"),
        ];

        let mut native = String::from(
            "function hex(s) {\n\
             let out = '';\n\
             for (let i = 0; i < s.length; ++i) {\n\
                 let unit = s.charCodeAt(i).toString(16);\n\
                 while (unit.length < 4) unit = '0' + unit;\n\
                 out += unit;\n\
             }\n\
             return out || '-';\n\
             }\n",
        );
        let mut source = String::new();
        for (prefix, expression) in cases {
            native.push_str(&format!("{{ {prefix} print(hex({expression})); }}\n"));
            source.push_str(&format!("{{ {prefix} print({expression}); }}\n"));
        }

        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", &native])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );

        let mut actual = String::new();
        compile_str(&source)
            .unwrap()
            .execute_value_with_output(1_000_000, |args| {
                let units = args
                    .first()
                    .and_then(RuntimeValue::as_utf16)
                    .expect("string");
                actual.push_str(&hex_units(units));
                actual.push('\n');
            })
            .unwrap();
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    fn hex_units(units: &[u16]) -> String {
        if units.is_empty() {
            return "-".to_owned();
        }
        units.iter().map(|unit| format!("{unit:04x}")).collect()
    }

    #[test]
    fn static_failures() {
        assert!(compile_str("let x = ;").is_err());
        assert!(compile_str("const f=()=>1; f=2").is_err());
        // A name nothing declares is looked up when the script runs.
        assert!(compile_str("unknown + 1").is_ok());
        assert!(compile_str("({get a(v){}})").is_err());
    }
}
