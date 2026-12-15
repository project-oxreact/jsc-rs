// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Frame layout and call/return behavior
// adapted from WebKit Source/JavaScriptCore/interpreter/CallFrame.h and
// llint/LowLevelInterpreter{,64}.asm. See WEBKIT-LICENSES and COPYING.LIB.

mod error_trace;
mod generator;
#[cfg(feature = "baseline-jit")]
#[path = "../ftl/activation.rs"]
mod inline_activation;
mod microtasks;
mod pending;
mod reflection;
use super::object::{Direct, GeneratorState, HostSetup};
pub(crate) use pending::Session;

use super::object::Replayed;
use super::object::{
    ArrayBuiltin, BuiltinFrame, CallArguments, ClosureTrace, DeferredWasm, HostConstructor, Realm,
    WasmStep, WasmWork,
};
use super::{
    CallKind, Error, Exit, FieldSite, Frame, Runtime, RuntimeValue, Site, TypedMethod, Word,
};
use crate::emitter::Bytecode;
use crate::modules::ModulePlan;
use crate::objects::Value;
use crate::property::PropertyKey;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Whether this call is the default typed `set` storing an array-like object
/// into a typed-array receiver. Such a call needs the VM frame so length and
/// element Gets stay observable; typed-array sources keep the native path.
fn typed_set_array_like(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::Set)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && args.first().is_some_and(
            |source| matches!(source, RuntimeValue::Object(object) if !object.is_typed_array()),
        )
}

/// Whether this call is the default typed `set` copying a typed-array source
/// with an object offset. The offset conversion must run before target/source
/// validation, so the call uses a VM frame; primitive offsets keep the native
/// typed-source path.
fn typed_set_typed_offset(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::Set)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && args.first().is_some_and(
            |source| matches!(source, RuntimeValue::Object(object) if object.is_typed_array()),
        )
        && matches!(args.get(1), Some(RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `fill` with an object value or
/// offset, whose conversions must run in the VM. Primitive-only fill keeps
/// the native fast path, and generic Array.fill is a different method.
fn typed_fill_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::Fill)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && args
            .iter()
            .take(3)
            .any(|argument| matches!(argument, RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `copyWithin` with an object offset,
/// whose conversions must run in the VM. Primitive-only calls keep the native
/// fast path, and generic Array.copyWithin is a different method.
fn typed_copy_within_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::CopyWithin)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && args
            .iter()
            .take(3)
            .any(|argument| matches!(argument, RuntimeValue::Object(_)))
}

/// The frame of a `DataView.prototype.get<Type>` or `set<Type>` call whose index or value is
/// an object, which converts in the VM. A receiver that is no DataView throws first, in the
/// host, and primitive arguments keep the native path.
fn data_view_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> Option<BuiltinFrame> {
    let (_, super::object::CollectionFunction::DataViewMethod(element, set)) = method else {
        return None;
    };
    let is_object = |index: usize| matches!(args.get(index), Some(RuntimeValue::Object(_)));
    (matches!(receiver, RuntimeValue::Object(target) if target.is_data_view())
        && (is_object(0) || (set && is_object(1))))
    .then_some(BuiltinFrame::DataViewAccess(element, set))
}

/// Whether this call is the default array iterator `next` on a target whose
/// reads run script.
fn array_next_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
) -> bool {
    matches!(method, (_, super::object::CollectionFunction::ArrayNext))
        && matches!(receiver, RuntimeValue::Object(target)
            if target.is_array_iterator() && target.array_next_runs_script())
}

/// Whether this call is the default typed `at` with an object index, whose
/// conversion must run in the VM. Primitive indices keep the native fast path.
fn typed_at_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::At)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && matches!(args.first(), Some(RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `includes` with an object fromIndex,
/// whose conversion must run in the VM. Primitive offsets keep the native path.
fn typed_includes_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::Includes)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && matches!(args.get(1), Some(RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `indexOf` with an object fromIndex,
/// whose conversion must run in the VM. Primitive offsets keep the native path.
fn typed_index_of_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::IndexOf)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && matches!(args.get(1), Some(RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `lastIndexOf` with an object
/// fromIndex, whose conversion must run in the VM. Missing and explicit
/// undefined offsets keep the native path.
fn typed_last_index_of_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::LastIndexOf)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && matches!(args.get(1), Some(RuntimeValue::Object(_)))
}

/// Whether this call is the default typed `with` with an object index or
/// replacement, whose conversion must run in the VM. A primitive-only call
/// keeps the native path.
fn typed_with_observable(
    method: (
        crate::objects::CollectionKind,
        super::object::CollectionFunction,
    ),
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> bool {
    matches!(
        method,
        (
            _,
            super::object::CollectionFunction::TypedMethod(TypedMethod::With)
        )
    ) && matches!(receiver, RuntimeValue::Object(target) if target.is_typed_array())
        && (matches!(args.first(), Some(RuntimeValue::Object(_)))
            || matches!(args.get(1), Some(RuntimeValue::Object(_))))
}

mod dynamic;
mod imports;
mod jsonp;
mod persistent;
#[cfg(feature = "baseline-jit")]
mod retained;
pub(crate) use dynamic::MAX_SOURCE as MAX_DYNAMIC_SOURCE;
pub(crate) use dynamic::{DynamicCode, DynamicGoal, DynamicSource, EvalCompiler};
#[cfg(test)]
pub(crate) use persistent::MAX_REQUEST_SOURCE;
pub(crate) use persistent::{Outcome as PersistentOutcome, Persistent, SourceOrigin, Step};

// Keep the defining file with the executable, not with an active caller.
// Eval inherits the file for resolution without acquiring a file stack label.
#[derive(Clone, Default)]
struct Origin {
    file: Option<Rc<str>>,
    label: bool,
    entry: bool,
    script: bool,
    builtin: Option<BuiltinFrame>,
    // An embedder's program which stacks leave out below what it calls.
    jsonp: bool,
    // Added to reported lines, for an embedder's starting line number.
    line_offset: u32,
}
type OwnedBlock<B> = Rc<(Block<B>, Rc<[u16]>, Origin)>;

// A suspended eval frame owns its bytecode and source. Cloning the handle
// keeps both stable while calls push, pop or reclaim frames.
#[derive(Clone)]
enum Code<'a, B> {
    Script(&'a Block<B>),
    Owned(Rc<Block<B>>),
    Eval(OwnedBlock<B>),
}

impl<B> Code<'_, B> {
    fn file(&self, pc: usize) -> Option<Rc<str>> {
        if let Some(source) = self.module_source(pc) {
            return Some(source.id.clone());
        }
        match self {
            Self::Script(_) | Self::Owned(_) => None,
            Self::Eval(unit) => unit.2.file.clone(),
        }
    }
    fn loaded_entry(&self) -> bool {
        matches!(self, Self::Eval(unit) if unit.2.entry)
    }
    fn expression_text<'s>(&'s self, pc: usize, script: &'s [u16]) -> &'s [u16] {
        self.expression_spans
            .get(&pc)
            .and_then(|&(start, end)| self.source(script).get(start..end))
            .unwrap_or_default()
    }
    fn source<'s>(&'s self, script: &'s [u16]) -> &'s [u16] {
        match self {
            Self::Script(_) | Self::Owned(_) => script,
            Self::Eval(unit) => &unit.1,
        }
    }
}

impl<B> std::ops::Deref for Code<'_, B> {
    type Target = Block<B>;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Script(block) => block,
            Self::Owned(block) => block,
            Self::Eval(unit) => &unit.0,
        }
    }
}

// In JSVALUE64 five header registers precede 'this'. Keep the layout for
// argument addressing, but store control state separately from scalar words.
pub(crate) const FIRST_ARGUMENT: usize = 6;
// The interpreter keeps control state out of line, leaving a header
// word free to retain new.target independently of the fresh receiver.
pub(crate) const NEW_TARGET: usize = 2;
pub(crate) const CALLEE: usize = 3;
const MAX_CALLS: usize = 256;
const MAX_STACK_WORDS: usize = 1 << 20;

#[derive(Clone, Copy)]
pub(crate) enum Callee<B> {
    Template(usize),
    RunStringGlobal,
    ModuleJson,
    CheckSourceSyntax(crate::parser::ParseGoal),
    Import { rejected: bool, deferred: bool },
    CaptureStack { explicit: bool },
    Array(ArrayBuiltin),
    Host(B),
    Function(usize),
    Register(i32),
}

/// Ranges are half-open bytecode offsets in a single block. An inner
/// handler precedes its enclosing handler in the table.
pub(crate) struct Handler {
    pub range: std::ops::Range<usize>,
    /// Locals allocated inside the protected statement. Hoisted vars and
    /// enclosing loops have already been allocated before this range.
    pub temporaries: std::ops::Range<usize>,
    pub target: usize,
    pub binding: i32,
}

// Construction and call permissions belong to the code, independently of
// changes to the function's public properties.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) enum FunctionKind {
    #[default]
    Callable,
    Accessor {
        length: u32,
        class_member: bool,
    },
    Ordinary,
    Generator {
        is_async: bool,
        name: Option<String>,
        length: u32,
        class_member: bool,
    },
    Async {
        name: Option<String>,
        length: u32,
        class_member: bool,
    },
    ClassConstructor(Option<String>),
    ClassMethod,
    FieldInitializer(FieldSite),
}

// JSC includes only the lexical name in constructor errors. Inference
// and user changes to the name property have no effect on diagnostics.
fn class_suffix(name: Option<&str>) -> String {
    name.map(|name| format!(" {name}")).unwrap_or_default()
}

impl FunctionKind {
    pub(super) fn is_async_generator(&self) -> bool {
        matches!(self, Self::Generator { is_async: true, .. })
    }

    pub(crate) fn is_class_member(&self) -> bool {
        matches!(
            self,
            Self::ClassConstructor(_)
                | Self::ClassMethod
                | Self::Generator {
                    class_member: true,
                    ..
                }
                | Self::Async {
                    class_member: true,
                    ..
                }
                | Self::Accessor {
                    class_member: true,
                    ..
                }
        )
    }

    pub(super) fn constructible(&self) -> bool {
        matches!(self, Self::Ordinary | Self::ClassConstructor(_))
    }
}

/// Source positions refer to the original UTF-16 input. Parameter count
/// excludes the first default and everything after it, including a rest.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FunctionInfo {
    /// Sloppy simple parameters expose the invoked function via arguments.callee.
    pub needs_callee: bool,
    pub name: Option<String>,
    pub length: u32,
    pub span: std::ops::Range<usize>,
}

/// One immutable slice of a graph's combined UTF-16 source. All closures
/// and callbacks for a module share its line index.
pub(crate) struct ModuleSource {
    pub id: Rc<str>,
    pub range: std::ops::Range<usize>,
    pub lines: std::cell::OnceCell<Vec<usize>>,
}

impl<B> Block<B> {
    pub(crate) fn module_source(&self, pc: usize) -> Option<&ModuleSource> {
        let index = self
            .module_sources
            .partition_point(|&(start, _)| start <= pc);
        self.module_sources[..index]
            .last()
            .map(|(_, source)| source.as_ref())
    }
}

/// Immutable after emission. Each block owns its call sites and constants.
pub(crate) struct Block<B> {
    pub deferred: Option<(Rc<crate::compiler::DeferredFunctions<B>>, usize)>,
    pub strict: bool,
    pub module_sources: Vec<(usize, Rc<ModuleSource>)>,
    pub module_plan: Option<Box<crate::modules::ModulePlan<B>>>,
    pub code: Bytecode,
    pub level: u32,
    pub constants: Vec<RuntimeValue>,
    pub templates: Vec<super::TemplateSite>,
    pub locals: usize,
    pub captured: Vec<usize>,
    pub dead_temporaries: Vec<(usize, std::ops::Range<usize>)>,
    pub parameters: usize,
    pub kind: FunctionKind,
    pub function_info: Option<FunctionInfo>,
    /// Local shared by the derived constructor and arrows that can call super.
    pub derived_this: Option<i32>,
    /// A collecting builtin can read its object's then method in bytecode
    /// so proxy traps run before the activation releases its registers.
    pub async_result_then: Option<i32>,
    pub handlers: Vec<Handler>,
    pub environments: Vec<Vec<i32>>,
    pub calls: HashMap<usize, (i32, Callee<B>)>,
    /// Property key register for member call sites, checked only on a non-callable
    /// `undefined` error to preserve `missing_intrinsic` unsupported diagnostics.
    pub method_keys: HashMap<usize, i32>,
    pub eval_sites: HashMap<usize, EvalCompiler<B>>,
    pub global_eval: Option<EvalCompiler<B>>,
    pub shell_eval: Option<EvalCompiler<B>>,
    pub ranges: Vec<crate::compiler::ExpressionRange>,
    /// Source span of each throwing expression, keyed by its instruction offset.
    /// Exceptions from the operator quote the expression like JavaScriptCore.
    pub expression_spans: HashMap<usize, (usize, usize)>,
    /// Changes of UTF-16 source position in bytecode order.
    pub locations: Vec<(usize, usize)>,
    pub native_frames: Vec<(std::ops::Range<usize>, &'static str)>,
    /// Iterator opens using spread diagnostics, in bytecode order.
    pub spread_sites: Vec<usize>,
    pub warm_up: crate::tiering::WarmUp,
    pub arithmetic_profiles: Vec<super::BinaryArithProfile>,
}

// A callback points at a particular iteration of its lexical parent.
// Registers outside a repeated scope stay shared across all versions.
#[derive(Clone, Copy)]
pub(super) struct Link {
    pub(super) frame: usize,
    pub(super) version: usize,
}

enum Destination {
    Wasm,
    Register(i32),
    Discard,
    /// A fused compare and branch: the frame's truth value decides whether to
    /// jump, and `resume` is where it falls through.
    Branch {
        target: usize,
        when: bool,
    },
    /// The value also replaces another register.
    Both {
        dst: i32,
        also: i32,
    },
    ReflectSet(i32),
    ConstructorPrototype,
    /// The value answers the host operation which runs again.
    Replay,
}

/// A host call which paused while scripts produced values it needs.
#[derive(Default)]
struct Replay {
    offset: usize,
    values: Vec<Replayed>,
    waiting: Option<(Value, PropertyKey)>,
    ready: bool,
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum BaselineResumeKind {
    Call,
    Property,
    Scope,
    Slow,
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy)]
struct BaselinePendingResume {
    handoff_pc: usize,
    resume_pc: usize,
    kind: BaselineResumeKind,
}

/// `native_call` of a frame which waits on an embedder's function. The callee
/// is the first root of the matching `suspended_hosts` entry.
const EMBEDDED_CALL: &str = "\0embedded";

struct Activation<'a, B> {
    // Only the activation retains the caller's expression for diagnostics.
    // The cached builtin code is independent of any script or eval source.
    builtin_origin: Option<(Code<'a, B>, usize)>,
    block: Code<'a, B>,
    block_id: Option<Option<usize>>,
    #[cfg(feature = "baseline-jit")]
    activation_id: u64,
    #[cfg(feature = "baseline-jit")]
    native_entry_attempted: bool,
    #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
    osr_attempted: Vec<(usize, super::OsrTier)>,
    #[cfg(feature = "baseline-jit")]
    baseline_resume: Option<BaselinePendingResume>,
    // A return PC alone cannot identify a compiled version after jettison.
    #[cfg(feature = "baseline-jit")]
    baseline_lease: Option<crate::baseline::FrameLease>,
    #[cfg(feature = "dfg-tier")]
    dfg_entry_attempted: bool,
    global: usize,
    // Direct calls can omit the callee object until reflection needs it.
    direct_callee: Option<usize>,
    direct_forwarder: bool,
    // Stack index of the lexical parent, which can differ from the caller.
    parent: Option<Link>,
    last_capture: Option<usize>,
    version: usize,
    saved: BTreeMap<(i32, usize), RuntimeValue>,
    declarations: Vec<(usize, RuntimeValue)>,
    registers: Vec<RuntimeValue>,
    arguments: CallArguments,
    pc: usize,
    call_site: usize,
    // Host calls have no separate script activation. Clear this marker
    // as soon as the caller resumes, even if a handler changes its PC.
    native_call: Option<&'static str>,
    field_site: Option<FieldSite>,
    constructing: bool,
    trap: Option<Box<super::object::proxy::Trap>>,
    job_callback: bool,
    wasm: Option<WasmWork>,
    deferred_body: Option<Vec<usize>>,
    // The first frame of a persistent embedding request. Its return or an
    // uncaught throw completes that request instead of resuming a caller,
    // which for a nested request is a suspended host call.
    request: bool,
    direct_forward_return: bool,
    // A running generator roots its iterator. While suspended the link
    // points the other way, from the iterator to this activation.
    generator: Option<RuntimeValue>,
    suspension: Option<generator::Suspension>,
    async_promise: Option<RuntimeValue>,
    // When suspended, this is the destination in this frame for op_ret.
    dst: Destination,
    replay: Option<Box<Replay>>,
}

impl<'a, B> Activation<'a, B> {
    // Forwarding builtins can call another builtin (e.g. Reflect.apply
    // invoking Reflect.construct). Keep the original expression across
    // those frames, but still unwind at the active bytecode offset.
    fn call_origin(&self, offset: usize) -> (Code<'a, B>, usize)
    where
        B: Copy,
    {
        self.builtin_origin
            .clone()
            .unwrap_or_else(|| (self.block.clone(), offset))
    }

    fn caller_file(&self, offset: usize) -> Option<Rc<str>>
    where
        B: Copy,
    {
        let (code, pc) = self.call_origin(offset);
        code.file(pc)
    }

    fn call_text<'s>(&'s self, offset: usize, script: &'s [u16]) -> &'s [u16] {
        let (code, pc) = match &self.builtin_origin {
            Some((code, pc)) => (code, *pc),
            None => (&self.block, offset),
        };
        code.expression_text(pc, script)
    }

    fn new(
        block: Code<'a, B>,
        args: &[RuntimeValue],
        available: usize,
        parent: Option<Link>,
    ) -> Result<Self, Error> {
        let mut empty = Vec::new();
        Self::new_pooled(&mut empty, block, args, available, parent)
    }

    fn new_pooled(
        pool: &mut Vec<Vec<RuntimeValue>>,
        block: Code<'a, B>,
        args: &[RuntimeValue],
        available: usize,
        parent: Option<Link>,
    ) -> Result<Self, Error> {
        let size = block
            .locals
            .checked_add(FIRST_ARGUMENT)
            .and_then(|n| n.checked_add(block.parameters.max(args.len())))
            .filter(|&n| n <= available)
            .ok_or(Error::StackOverflow)?;
        let mut registers = pool.pop().unwrap_or_default();
        registers.clear();
        registers.resize(size, RuntimeValue::Scalar(Word::UNDEFINED));
        let formals = &mut registers[block.locals + FIRST_ARGUMENT..];
        // Retain surplus actuals and pad missing formals independently of
        // the observable argument count. Both consume the stack budget.
        formals[..args.len()].clone_from_slice(args);
        Ok(Self {
            block_id: None,
            #[cfg(feature = "baseline-jit")]
            activation_id: 0,
            #[cfg(feature = "baseline-jit")]
            native_entry_attempted: false,
            #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
            osr_attempted: Vec::new(),
            #[cfg(feature = "baseline-jit")]
            baseline_resume: None,
            #[cfg(feature = "baseline-jit")]
            baseline_lease: None,
            #[cfg(feature = "dfg-tier")]
            dfg_entry_attempted: false,
            global: 0,
            builtin_origin: None,
            direct_callee: None,
            direct_forwarder: false,
            parent,
            last_capture: None,
            version: 0,
            saved: BTreeMap::new(),
            declarations: Vec::new(),
            registers,
            arguments: CallArguments::new(args.len(), block.parameters),
            block,
            pc: 0,
            call_site: 0,
            native_call: None,
            field_site: None,
            constructing: false,
            trap: None,
            job_callback: false,
            wasm: None,
            deferred_body: None,
            request: false,
            direct_forward_return: false,
            generator: None,
            suspension: None,
            async_promise: None,
            dst: Destination::Discard,
            replay: None,
        })
    }

    // Preserve only bindings whose previous lifetime could be visible
    // through a callback. Entries are keyed by the last version in that
    // lifetime. Nested scopes can advance independently of outer slots.
    fn reenter(
        &mut self,
        slots: &[i32],
        available: &mut usize,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(), Error> {
        let Some(capture) = self.last_capture else {
            return Ok(());
        };
        if slots.is_empty() {
            return Ok(());
        }
        *budget = budget
            .checked_sub(slots.len())
            .ok_or(Error::BudgetExceeded(offset))?;
        for &reg in slots {
            if self
                .saved
                .range((reg, capture)..=(reg, usize::MAX))
                .next()
                .is_none()
            {
                *available = available.checked_sub(1).ok_or(Error::StackOverflow)?;
                let value = self.frame().0.read(reg)?;
                self.saved.insert((reg, self.version), value);
            }
        }
        self.version = self.version.checked_add(1).ok_or(Error::StackOverflow)?;
        Ok(())
    }

    fn receive(&mut self, value: RuntimeValue, realm: &std::rc::Rc<Realm>) -> Result<(), Error> {
        match self.dst {
            Destination::Wasm => {
                // The private drive frame returns its single input. Script
                // bytecode still cannot write argument registers.
                self.registers[self.block.locals + FIRST_ARGUMENT] = value;
                Ok(())
            }
            Destination::Register(dst) => self.frame().0.write(dst, value),
            Destination::ReflectSet(dst) => self.frame().0.write(dst, Word::TRUE.into()),
            Destination::Replay => {
                if let Some(replay) = &mut self.replay
                    && let Some((holder, key)) = replay.waiting.take()
                {
                    replay.values.push((holder, key, value));
                    replay.ready = true;
                }
                self.dst = Destination::Discard;
                Ok(())
            }
            Destination::ConstructorPrototype => {
                self.registers[self.block.locals + FIRST_ARGUMENT - 1] = realm
                    .receiver_from_prototype(
                        value,
                        &self.registers[self.block.locals + NEW_TARGET],
                    )?;
                self.dst = Destination::Discard;
                Ok(())
            }
            Destination::Both { dst, also } => {
                self.frame().0.write(also, value.clone())?;
                self.frame().0.write(dst, value)
            }
            Destination::Branch { target, when } => {
                if value.truthy() == when {
                    self.pc = target;
                }
                self.dst = Destination::Discard;
                Ok(())
            }
            Destination::Discard => Ok(()),
        }
    }

    fn clear_uncaptured(&mut self, range: std::ops::Range<usize>) {
        let mut start = range.start;
        let slots = &self.block.captured;
        for &index in &slots[slots.partition_point(|&i| i < start)..] {
            if index >= range.end {
                break;
            }
            self.registers[start..index].fill(Word::UNDEFINED.into());
            start = index + 1;
        }
        self.registers[start..range.end].fill(Word::UNDEFINED.into());
    }

    fn words(&self) -> usize {
        self.registers.len() + self.saved.len()
    }

    fn captured_slot(&mut self, version: usize, reg: i32) -> Result<&mut RuntimeValue, Error> {
        if let Some((_, value)) = self
            .saved
            .range_mut((reg, version)..=(reg, usize::MAX))
            .next()
        {
            return Ok(value);
        }
        self.registers[..self.block.locals]
            .get_mut((!reg) as usize)
            .ok_or(Error::BadRegister(reg))
    }

    fn frame(&mut self) -> (Frame<'_, RuntimeValue>, &mut CallArguments) {
        let (locals, arguments) = self.registers.split_at_mut(self.block.locals);
        (
            Frame {
                locals,
                arguments,
                constants: &self.block.constants,
                jumps: &self.block.code.out_of_line,
            },
            &mut self.arguments,
        )
    }

    #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
    fn frame_with_osr(
        &mut self,
    ) -> (
        Frame<'_, RuntimeValue>,
        &mut CallArguments,
        &[(usize, super::OsrTier)],
    ) {
        let (locals, arguments) = self.registers.split_at_mut(self.block.locals);
        (
            Frame {
                locals,
                arguments,
                constants: &self.block.constants,
                jumps: &self.block.code.out_of_line,
            },
            &mut self.arguments,
            &self.osr_attempted,
        )
    }

    #[cfg(feature = "baseline-jit")]
    fn baseline_eligible(&self) -> Option<Option<usize>> {
        if !matches!(self.block, Code::Script(_)) {
            return None;
        }
        if !self.block.eval_sites.is_empty()
            || self.block.module_plan.is_some()
            || matches!(
                self.block.kind,
                FunctionKind::Async { .. }
                    | FunctionKind::Generator { .. }
                    | FunctionKind::ClassConstructor(_)
                    | FunctionKind::FieldInitializer(_)
            )
        {
            return None;
        }
        if self.last_capture.is_some()
            || !self.saved.is_empty()
            || !self.declarations.is_empty()
            || (self.constructing && self.block.derived_this.is_some())
            || self.trap.is_some()
            || self.async_promise.is_some()
            || self.field_site.is_some()
        {
            return None;
        }
        self.block_id
    }

    #[cfg(feature = "dfg-tier")]
    fn dfg_eligible(&self) -> Option<Option<usize>> {
        if !matches!(self.block, Code::Script(_)) {
            return None;
        }
        if !self.block.handlers.is_empty()
            || !self.block.eval_sites.is_empty()
            || self.block.module_plan.is_some()
            || matches!(
                self.block.kind,
                FunctionKind::Async { .. }
                    | FunctionKind::Generator { .. }
                    | FunctionKind::ClassConstructor(_)
                    | FunctionKind::FieldInitializer(_)
            )
        {
            return None;
        }
        if self.last_capture.is_some()
            || !self.saved.is_empty()
            || !self.declarations.is_empty()
            || self.constructing
            || self.trap.is_some()
            || self.async_promise.is_some()
            || self.field_site.is_some()
        {
            return None;
        }
        self.block_id
    }
}

// The call stack and the lexical chain need different lifetimes. A frame
// referenced by a reachable function object keeps its slot after return.
// Retained frames are charged to the same register budget as active ones.
// Owning them here keeps cycles through the function object out of Rc.
struct Stack<'a, B> {
    load_depth: usize,
    charged_reparse: bool,
    property_cache: super::PropertyCacheSession,
    traces: error_trace::Sources<'a>,
    budget: usize,
    builtins: HashMap<BuiltinFrame, Code<'a, B>>,
    frames: Vec<Option<Activation<'a, B>>>,
    live: Vec<usize>,
    free: Vec<usize>,
    // Bounded register-buffer pool reused across repeated non-capturing calls.
    free_registers: Vec<Vec<RuntimeValue>>,
    #[cfg(feature = "baseline-jit")]
    next_activation_id: u64,
    #[cfg(feature = "baseline-jit")]
    retained: Option<Box<retained::Cache<B>>>,
    #[cfg(feature = "baseline-jit")]
    abrupt_events: Vec<(Option<usize>, usize, bool)>,
    retired_words: usize,
    tasks: microtasks::Tasks,
    completion: Option<Result<RuntimeValue, Error>>,
    // The RangeError of an overflow nothing caught, for an embedder to report.
    overflow: Option<RuntimeValue>,
    // A call to an embedder's function. The loop stops with it set and
    // continues after `resume_host` delivers the answer.
    yielded: Option<HostCall>,
    // Requests that started while another was suspended in a host call.
    nested: usize,
}

/// A call from script to a function the embedder implements. Nothing else
/// runs until the embedder answers, and the answer returns through the
/// frame that made the call.
#[derive(Debug)]
#[allow(dead_code)] // The embedding layer reads these; tests do now.
pub(crate) struct HostCall {
    pub(crate) id: u32,
    pub(crate) function: RuntimeValue,
    pub(crate) receiver: RuntimeValue,
    pub(crate) args: Vec<RuntimeValue>,
    pub(crate) construct: bool,
}

impl<'a, B: Copy> Stack<'a, B> {
    // Ordinary calls and property accessors share the same depth limit,
    // register budget, reclamation and catchable stack overflow.
    fn activate(
        &mut self,
        callee: Code<'a, B>,
        args: &[RuntimeValue],
        parent: Link,
        pending_call: Option<&super::AccessorCall>,
        realm: &std::rc::Rc<Realm>,
        available: &mut usize,
    ) -> Result<Option<Activation<'a, B>>, Error> {
        let child = if self.live.len() > MAX_CALLS {
            Err(Error::StackOverflow)
        } else {
            match Activation::new_pooled(
                &mut self.free_registers,
                callee.clone(),
                args,
                *available,
                Some(parent),
            ) {
                Err(Error::StackOverflow) => {
                    self.reclaim(realm, available, pending_call)?;
                    Activation::new_pooled(
                        &mut self.free_registers,
                        callee,
                        args,
                        *available,
                        Some(parent),
                    )
                }
                result => result,
            }
        };
        match child {
            Ok(mut child) => {
                child.global = realm.current_global();
                // Property descriptors can install an async function as a
                // getter or setter. Use the same completion path as calls.
                if matches!(child.block.kind, FunctionKind::Async { .. }) {
                    child.async_promise = Some(realm.new_promise()?);
                    child.job_callback = true;
                    self.tasks.script_result();
                }
                *available -= child.registers.len();
                Ok(Some(child))
            }
            Err(Error::StackOverflow) => {
                let value = realm.exception(
                    "RangeError",
                    RuntimeValue::text("Maximum call stack size exceeded."),
                )?;
                let offset = self.last_mut().unwrap().call_site;
                if let Some(value) = unwind(self, available, offset, value)? {
                    self.overflow = Some(value);
                    return Err(Error::StackOverflow);
                }
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Run a pending accessor through the dispatcher a script call uses.
    fn forward_accessor(
        &mut self,
        call: super::AccessorCall,
        realm: &std::rc::Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error>
    where
        B: ScriptHost,
    {
        let construct = call.proxy.as_ref().is_some_and(|t| t.forwards_construct());
        let mut args = vec![call.receiver.clone()];
        if let Some(trap) = &call.proxy {
            args.extend(trap.arguments());
        } else {
            args.extend(call.argument.clone());
        }
        let code = builtin_code(&mut self.builtins, BuiltinFrame::ForwardBound { construct })?;
        let parent = self.ancestor(0).ok_or(Error::Heap)?;
        if let Some(mut child) =
            self.activate(code, &args, parent, Some(&call), realm, available)?
        {
            let caller = self.last_mut().ok_or(Error::Heap)?;
            child.builtin_origin = Some(caller.call_origin(caller.call_site));
            child.trap = call.proxy;
            child.registers[child.block.locals + FIRST_ARGUMENT - 1] =
                RuntimeValue::Object(call.function);
            self.push(child);
        }
        Ok(())
    }

    fn accessor(
        &mut self,
        mut call: super::AccessorCall,
        functions: &[Code<'a, B>],
        realm: &std::rc::Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error>
    where
        B: ScriptHost,
    {
        // A callable proxy used as an accessor runs its apply trap before the
        // target. The pending accessor destination carries the result.
        while call.function.is_proxy() {
            let offset = self.last_mut().ok_or(Error::Heap)?.call_site;
            let args: Vec<_> = match &call.proxy {
                Some(trap) => trap.arguments(),
                None => call.argument.iter().cloned().collect(),
            };
            match call
                .function
                .proxy_call(false, &call.receiver, &args, &mut self.budget, offset)
            {
                Ok(target) => call.function = target,
                Err(Error::Accessor(next)) => {
                    let reflect = call.reflect;
                    call = match call.proxy.take() {
                        Some(waiting) => *waiting.queue(next, reflect),
                        None => *next,
                    };
                    continue;
                }
                Err(Error::Property) => {
                    let value = realm.property_error()?;
                    self.raise(available, offset, value)?;
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        // Bound functions and dynamic constructors need the full register-call
        // dispatcher. Keep the pending trap on this forwarding frame so
        // validation runs after the actual target has returned.
        if call.function.needs_call_forwarding() {
            return self.forward_accessor(call, realm, available);
        }
        // Proxy lookup may run script before selecting a native trap or
        // forwarding to the original target. Keep that continuation rooted
        // through activation, then validate trap results on normal return.
        if let Some(owner) = realm.intrinsic_global(&call.function) {
            realm.enter_global(owner);
            let args = call.proxy.as_ref().map(|trap| trap.arguments());
            let args = args.as_deref().unwrap_or(call.argument.as_slice());
            let construct = call.proxy.as_ref().is_some_and(|t| t.forwards_construct());
            let frame =
                if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_set_array_like(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedSetArrayLike)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_set_typed_offset(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedSetTypedOffset)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_fill_observable(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedFillObservable)
                } else if call.function.collection_function().is_some_and(|method| {
                    typed_copy_within_observable(method, &call.receiver, args)
                }) {
                    Some(BuiltinFrame::TypedCopyWithinObservable)
                } else if let Some(frame) = call
                    .function
                    .collection_function()
                    .and_then(|method| data_view_observable(method, &call.receiver, args))
                {
                    Some(frame)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_at_observable(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedAtObservable)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| array_next_observable(method, &call.receiver))
                {
                    Some(BuiltinFrame::ArrayNextObservable)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_includes_observable(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedIncludesObservable)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_index_of_observable(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedIndexOfObservable)
                } else if call.function.collection_function().is_some_and(|method| {
                    typed_last_index_of_observable(method, &call.receiver, args)
                }) {
                    Some(BuiltinFrame::TypedLastIndexOfObservable)
                } else if call
                    .function
                    .collection_function()
                    .is_some_and(|method| typed_with_observable(method, &call.receiver, args))
                {
                    Some(BuiltinFrame::TypedWithObservable)
                } else {
                    match call.function.host_constructor() {
                        Some(HostConstructor::Collection(kind)) if construct => {
                            Some(BuiltinFrame::Collection(kind))
                        }
                        Some(HostConstructor::Object) => Some(
                            BuiltinFrame::for_call(
                                &call.function,
                                args,
                                construct.then_some(&call.receiver),
                            )
                            .unwrap_or(BuiltinFrame::ObjectValue),
                        ),
                        Some(
                            HostConstructor::Builtin(_)
                            | HostConstructor::Number
                            | HostConstructor::Boolean
                            | HostConstructor::BigInt
                            | HostConstructor::Error(_)
                            | HostConstructor::WeakReference(_)
                            | HostConstructor::Disposable(_)
                            | HostConstructor::IntlLocale
                            | HostConstructor::IntlService(_)
                            | HostConstructor::IntlNumberFormat
                            | HostConstructor::IntlDateTimeFormat
                            | HostConstructor::IntlCollator
                            | HostConstructor::TemporalPartial(_)
                            | HostConstructor::TemporalPlainDate
                            | HostConstructor::TemporalInstant
                            | HostConstructor::Temporal(_)
                            | HostConstructor::Wasm(_),
                        )
                        | None => BuiltinFrame::for_call(
                            &call.function,
                            args,
                            construct.then_some(&call.receiver),
                        ),
                        _ => None,
                    }
                };
            if let Some(method) = frame {
                let code = builtin_code(&mut self.builtins, method)?;
                let parent = self.ancestor(0).ok_or(Error::Heap)?;
                if let Some(mut child) =
                    self.activate(code, args, parent, Some(&call), realm, available)?
                {
                    let caller = self.last_mut().ok_or(Error::Heap)?;
                    child.builtin_origin = Some(caller.call_origin(caller.call_site));
                    child.registers[child.block.locals + FIRST_ARGUMENT - 1] = call.receiver;
                    child.registers[child.block.locals + CALLEE] =
                        RuntimeValue::Object(call.function);
                    if !construct {
                        child.trap = call.proxy;
                    }
                    self.push(child);
                }
                return Ok(());
            }
            let offset = self.last_mut().ok_or(Error::Heap)?.call_site;
            let site = Site { offset, text: &[] };
            let runtime = Runtime::new(realm);
            let result = match call.function.host_constructor() {
                Some(HostConstructor::Number) => {
                    runtime.construct_number(args, construct, construct.then_some(&call.receiver))
                }
                Some(HostConstructor::Boolean) => {
                    runtime.construct_boolean(args, construct, construct.then_some(&call.receiver))
                }
                Some(HostConstructor::BigInt) if !construct => runtime.construct_bigint(args, site),
                Some(HostConstructor::Builtin(BuiltinFrame::Math(name))) if !construct => {
                    Ok(runtime.call_math_scalar(name, args))
                }
                Some(HostConstructor::BigInt) => Err(Error::Thrown {
                    offset,
                    value: realm.not_constructor(
                        &RuntimeValue::Object(call.function),
                        site.text,
                        false,
                    )?,
                }),
                Some(HostConstructor::WeakReference(kind)) => {
                    Err(runtime.weak_call_error(kind, site))
                }
                Some(HostConstructor::Disposable(asynchronous)) => {
                    Err(runtime.stack_call_error(asynchronous, site))
                }
                Some(HostConstructor::Collection(kind)) => {
                    Err(runtime.collection_call_error(kind, site))
                }
                // The getter of a WebAssembly prototype, with the object the
                // property was read from as its receiver.
                Some(HostConstructor::Wasm(function)) => {
                    runtime.wasm_function(function, &call.receiver, args, false, None, site)
                }
                // Any other built-in, such as `Function.prototype`, takes
                // the same path as a call written in script.
                _ if call.function.collection_function().is_none() => {
                    return self.forward_accessor(call, realm, available);
                }
                _ => runtime.call_collection_function(
                    call.function.collection_function().ok_or(Error::Heap)?,
                    &call.receiver,
                    args,
                    site,
                    || self.reflected_caller(&call.receiver, realm),
                ),
            };
            return match result {
                Ok(value) => self.last_mut().ok_or(Error::Heap)?.receive(value, realm),
                Err(error) => match realm.builtin_exception(error) {
                    Ok(value) => self.raise(available, offset, value),
                    Err(error) => Err(error),
                },
            };
        }
        // A built-in no global owns, as an embedding context's may be, has
        // no script body either.
        let Some(info) = call.function.callback_info() else {
            return self.forward_accessor(call, realm, available);
        };
        realm.enter_global(self.frame(info.parent.frame).global);
        let callee = functions.get(info.index).ok_or(Error::Heap)?;
        let construct = call.proxy.as_ref().is_some_and(|t| t.forwards_construct());
        if !construct && let FunctionKind::ClassConstructor(name) = &callee.kind {
            let message = format!(
                "Cannot call a class constructor{} without |new|",
                class_suffix(name.as_deref())
            );
            let value = realm.exception("TypeError", RuntimeValue::text(&message))?;
            let offset = self.last_mut().unwrap().call_site;
            return self.raise(available, offset, value);
        }
        let args = call.proxy.as_ref().map(|trap| trap.arguments());
        if let Some(mut child) = self.activate(
            callee.clone(),
            args.as_deref().unwrap_or(call.argument.as_slice()),
            info.parent,
            Some(&call),
            realm,
            available,
        )? {
            // Proxy traps and dynamic eval blocks remain excluded; ordinary script
            // property accessors can promote when not executing a proxy trap.
            if call.proxy.is_none() && matches!(callee, Code::Script(_)) {
                child.block_id = Some(Some(info.index));
            }
            child.registers[callee.locals + CALLEE] = RuntimeValue::Object(call.function);
            if construct {
                return self.construct(child, call.receiver, functions, realm, available);
            }
            child.trap = call.proxy;
            child.registers[callee.locals + FIRST_ARGUMENT - 1] = call.receiver;
            self.push(child);
        }
        Ok(())
    }

    fn construct(
        &mut self,
        mut child: Activation<'a, B>,
        new_target: RuntimeValue,
        functions: &[Code<'a, B>],
        realm: &std::rc::Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error>
    where
        B: ScriptHost,
    {
        let callee = &child.block;
        child.constructing = true;
        child.registers[callee.locals + NEW_TARGET] = new_target.clone();
        // Derived constructors forward new.target through super. Only a
        // base constructor reads the prototype and allocates the receiver.
        let this = if callee.derived_this.is_some() {
            Word::UNDEFINED.into()
        } else {
            match realm.construct_receiver(&new_target) {
                Ok(this) => this,
                Err(Error::Accessor(call)) => {
                    // Prototype lookup precedes every constructor catch range.
                    child.call_site = usize::MAX;
                    child.dst = Destination::ConstructorPrototype;
                    self.push(child);
                    return self.accessor(*call, functions, realm, available);
                }
                Err(Error::Property) => {
                    *available += child.registers.len();
                    let value = realm.property_error()?;
                    let offset = self.last_mut().unwrap().call_site;
                    return self.raise(available, offset, value);
                }
                Err(error) => return Err(error),
            }
        };
        child.registers[callee.locals + FIRST_ARGUMENT - 1] = this;
        self.push(child);
        Ok(())
    }

    fn push(&mut self, mut child: Activation<'a, B>) {
        #[cfg(feature = "baseline-jit")]
        {
            child.activation_id = self.next_activation_id;
            self.next_activation_id = self.next_activation_id.wrapping_add(1);
        }
        #[cfg(not(feature = "baseline-jit"))]
        let _ = &mut child;
        self.load_depth += usize::from(child.block.loaded_entry());
        let id = if let Some(id) = self.free.pop() {
            self.frames[id] = Some(child);
            id
        } else {
            self.frames.push(Some(child));
            self.frames.len() - 1
        };
        self.live.push(id);
    }

    fn pop(&mut self, available: &mut usize) {
        let id = self.live.pop().unwrap();
        let slot = &mut self.frames[id];
        let frame = slot.as_mut().unwrap();
        self.load_depth -= usize::from(frame.block.loaded_entry());
        frame.trap = None;
        #[cfg(feature = "baseline-jit")]
        {
            frame.baseline_lease = None;
            frame.baseline_resume = None;
        }
        if let Some(RuntimeValue::Object(iterator)) = frame.generator.take() {
            iterator.set_generator_state(GeneratorState::Completed);
        }
        // Indirect eval can arrive through a bound job after the main
        // activation has returned. Its compiled scope still uses frame 0.
        if (id == 0 && frame.block.global_eval.is_some())
            || frame.last_capture.is_some()
            || frame.suspension.is_some()
        {
            // Static links can only read captured locals. In particular an
            // unrelated escaping closure must not keep the actual arguments
            // or the callee's temporary copies of them alive.
            if frame.suspension.is_none() {
                frame.clear_uncaptured(0..frame.registers.len());
            }
            frame.job_callback = false;
            self.retired_words = self.retired_words.saturating_add(frame.words());
        } else {
            let mut dropped = slot.take().unwrap();
            *available += dropped.words();
            // Clear immediately so no RuntimeValue roots are ever retained in the pool.
            if dropped.registers.capacity() <= 128 && self.free_registers.len() < 32 {
                dropped.registers.clear();
                self.free_registers.push(dropped.registers);
            }
            self.free.push(id);
        }
    }

    // Running code may reach a dormant activation through a closure stored
    // in an object, a mapped argument, or another closure. Traverse both
    // graphs to a fixed point before recycling any frame indices. The VM
    // heap can then collect the cells whose last register roots went away.
    fn reclaim(
        &mut self,
        realm: &Realm,
        available: &mut usize,
        pending_call: Option<&super::AccessorCall>,
    ) -> Result<(), Error> {
        self.reclaim_with(
            realm,
            available,
            pending_call,
            ClosureTrace::between_collections(realm)?,
        )
    }

    fn reclaim_with(
        &mut self,
        realm: &Realm,
        available: &mut usize,
        pending_call: Option<&super::AccessorCall>,
        mut objects: ClosureTrace<'_>,
    ) -> Result<(), Error> {
        let mut marked = vec![false; self.frames.len()];
        let mut pending = self.live.clone();
        if self.frames[0]
            .as_ref()
            .is_some_and(|frame| frame.block.global_eval.is_some())
        {
            pending.push(0);
        }
        if let Some(Ok(value) | Err(Error::Thrown { value, .. })) = &self.completion {
            objects.register(value);
        }
        if let Some(call) = &self.yielded {
            objects.register(&call.function);
            objects.register(&call.receiver);
            for arg in &call.args {
                objects.register(arg);
            }
        }
        self.tasks.trace(&mut objects, &mut pending);
        objects.follow(&mut pending)?;
        // A handler getter may have just returned a closure. The caller
        // has no register for it while we allocate the next activation.
        if let Some(call) = pending_call {
            objects.register(&RuntimeValue::Object(call.function.clone()));
            objects.register(&call.receiver);
            if let Some(value) = &call.argument {
                objects.register(value);
            }
            if let Some(trap) = &call.proxy {
                trap.trace(&mut objects);
            }
            objects.follow(&mut pending)?;
        }
        while let Some(id) = pending.pop() {
            if marked[id] {
                continue;
            }
            marked[id] = true;
            let frame = self.frames[id].as_ref().ok_or(Error::Heap)?;
            pending.extend(frame.parent.map(|link| link.frame));
            if let Some(trap) = &frame.trap {
                trap.trace(&mut objects);
            }
            if let Some(work) = &frame.wasm {
                work.trace(&mut objects);
            }
            if let Some(generator) = &frame.generator {
                objects.register(generator);
            }
            if let Some(promise) = &frame.async_promise {
                objects.register(promise);
            }
            for value in frame.saved.values() {
                objects.register(value);
            }
            for value in &frame.registers {
                objects.register(value);
            }
            for (_, value) in &frame.declarations {
                objects.register(value);
            }
            frame
                .arguments
                .visit_detached(|value| objects.register(value));
            objects.follow(&mut pending)?;
        }
        realm.sweep_generators(&marked);
        for (id, slot) in self.frames.iter_mut().enumerate() {
            if !marked[id]
                && let Some(frame) = slot.take()
            {
                *available += frame.words();
                self.free.push(id);
            }
        }
        self.retired_words = 0;
        Ok(())
    }

    // A script exception ends evaluation, but the host still performs
    // the microtask checkpoint before releasing the realm.
    fn raise(
        &mut self,
        available: &mut usize,
        offset: usize,
        value: RuntimeValue,
    ) -> Result<(), Error> {
        let observe = crate::observability::is_exceptions_enabled().then(|| {
            if let Some(frame) = self.last_mut() {
                frame.call_site = offset;
            }
            let location = self.active_location(offset);
            let depth = self.live.len();
            let description = value
                .try_display(crate::interpreter::HOST_STRING_LIMIT)
                .unwrap_or_else(|_| "<exception>".to_owned());
            (location, depth, description)
        });
        let uncaught = unwind(self, available, offset, value)?;
        if let Some((location, depth, description)) = observe {
            crate::observability::emit(crate::observability::Event::Exception {
                caught: uncaught.is_none(),
                depth,
                description,
                location,
            });
        }
        if let Some(value) = uncaught {
            self.completion = Some(Err(Error::Thrown { offset, value }));
        }
        Ok(())
    }

    fn frame(&mut self, id: usize) -> &mut Activation<'a, B> {
        self.frames[id].as_mut().unwrap()
    }

    fn last_mut(&mut self) -> Option<&mut Activation<'a, B>> {
        let id = *self.live.last()?;
        Some(self.frame(id))
    }

    fn enter_wasm(
        &mut self,
        work: WasmWork,
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error>
    where
        B: ScriptHost,
    {
        let code = builtin_code(&mut self.builtins, BuiltinFrame::WasmDrive)?;
        let parent = self.ancestor(0).ok_or(Error::Heap)?;
        if let Some(mut child) = self.activate(code, &[], parent, None, realm, available)? {
            let caller = self.last_mut().ok_or(Error::Heap)?;
            child.builtin_origin = Some(caller.call_origin(caller.call_site));
            child.global = work.global();
            // A promising call returns its promise as an async function does.
            if let Some(promise) = work.promise() {
                child.async_promise = Some(promise);
                child.job_callback = true;
                self.tasks.script_result();
            }
            child.wasm = Some(work);
            self.push(child);
        }
        Ok(())
    }

    /// Deliver the embedder's answer to the call that stopped the loop. A
    /// value returns through the calling frame; a throw unwinds from the
    /// call instruction, where a handler may catch it.
    fn resume_host(
        &mut self,
        answer: Result<RuntimeValue, RuntimeValue>,
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let value = match &answer {
            Ok(value) | Err(value) => value,
        };
        if matches!(
            value,
            RuntimeValue::Object(object) | RuntimeValue::Symbol(object) if !object.belongs_to(realm)
        ) {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "foreign resume value",
            });
        }
        match answer {
            Ok(value) => {
                self.tasks.pop_host_roots();
                let caller = self.last_mut().ok_or(Error::Heap)?;
                realm.enter_global(caller.global);
                caller.receive(value, realm)
            }
            Err(value) => {
                let caller = self.last_mut().ok_or(Error::Heap)?;
                let offset = caller.call_site;
                realm.enter_global(caller.global);
                // A stack captured for this throw still lists the callee.
                let raised = self.raise(available, offset, value);
                self.tasks.pop_host_roots();
                raised
            }
        }
    }

    fn enter_builtin(
        &mut self,
        method: BuiltinFrame,
        receiver: RuntimeValue,
        function: Option<RuntimeValue>,
        args: &[RuntimeValue],
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error>
    where
        B: ScriptHost,
    {
        let code = builtin_code(&mut self.builtins, method)?;
        let parent = self.ancestor(0).ok_or(Error::Heap)?;
        if let Some(mut child) = self.activate(code, args, parent, None, realm, available)? {
            let caller = self.last_mut().ok_or(Error::Heap)?;
            // Direct apply/construct calls expose their script caller while
            // reading array-like arguments. A borrowed or bound invocation
            // goes through a separate builtin or a different callee cell.
            if matches!(
                method,
                BuiltinFrame::FunctionApply | BuiltinFrame::ReflectConstruct { .. }
            ) && !matches!(&caller.block, Code::Eval(code) if code.2.builtin.is_some())
                && let Some(&(_, Callee::Register(reg))) = caller.block.calls.get(&caller.call_site)
            {
                child.direct_forwarder = Some(caller.frame().0.read(reg)?) == function;
            }
            child.builtin_origin = Some(caller.call_origin(caller.call_site));
            child.registers[child.block.locals + FIRST_ARGUMENT - 1] = receiver;
            if let Some(function) = function {
                child.registers[child.block.locals + CALLEE] = function;
            }
            self.push(child);
        }
        Ok(())
    }

    // Direct calls need a callee object for an iterator prototype or
    // sloppy arguments.callee. Declarations retain one identity per scope.
    fn callback(
        &mut self,
        realm: &Rc<Realm>,
        index: usize,
        parent: Link,
        code: &Code<'a, B>,
        declaration: bool,
    ) -> Result<RuntimeValue, Error> {
        Ok(
            if declaration
                && let Some((_, value)) = self
                    .frame(parent.frame)
                    .declarations
                    .iter()
                    .find(|(key, _)| *key == index)
            {
                value.clone()
            } else {
                let value = realm.callback(
                    index,
                    parent,
                    &code.kind,
                    code.strict,
                    code.function_info.as_ref(),
                    || match code {
                        Code::Script(_) | Code::Owned(_) => realm
                            .script_text
                            .get_or_init(|| Rc::from(self.traces.script.as_ref()))
                            .clone(),
                        Code::Eval(unit) => unit.1.clone(),
                    },
                )?;
                self.capture(parent);
                if declaration {
                    self.frame(parent.frame)
                        .declarations
                        .push((index, value.clone()));
                }
                value
            },
        )
    }

    fn capture(&mut self, id: Link) {
        let mut next = Some(id);
        while let Some(owner) = next {
            let frame = self.frame(owner.frame);
            if frame.last_capture.is_some_and(|v| v >= owner.version) {
                break;
            }
            frame.last_capture = Some(owner.version);
            next = frame.parent;
        }
    }

    fn ancestor(&self, hops: u32) -> Option<Link> {
        let frame = *self.live.last()?;
        let mut link = Link {
            frame,
            version: self.frames.get(frame)?.as_ref()?.version,
        };
        for _ in 0..hops {
            link = self.frames.get(link.frame)?.as_ref()?.parent?;
        }
        Some(link)
    }
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScopeIdentity {
    pub frame: usize,
    pub activation_id: u64,
    pub version: usize,
}

#[cfg(feature = "baseline-jit")]
pub(crate) trait ScopeAccess {
    fn current_parent(&self) -> Option<ScopeIdentity>;
    fn resolve_direct_owner(&self, hops: u32, slot_index: usize) -> Option<ScopeIdentity>;
    fn is_direct_owner_valid(&self, owner: ScopeIdentity, slot_index: usize) -> bool;
    fn direct_get_scope(
        &mut self,
        owner: ScopeIdentity,
        slot_index: usize,
        dst_local: usize,
    ) -> bool;
    fn direct_put_scope(
        &mut self,
        owner: ScopeIdentity,
        slot_index: usize,
        value: RuntimeValue,
    ) -> bool;
    fn read_active_vreg(&self, vreg: crate::baseline::VirtualRegister) -> Option<RuntimeValue>;
}

#[cfg(feature = "baseline-jit")]
impl<B: Copy> ScopeAccess for Stack<'_, B> {
    fn current_parent(&self) -> Option<ScopeIdentity> {
        let active_id = *self.live.last()?;
        let parent = self.frames.get(active_id)?.as_ref()?.parent?;
        let parent_frame = self.frames.get(parent.frame)?.as_ref()?;
        Some(ScopeIdentity {
            frame: parent.frame,
            activation_id: parent_frame.activation_id,
            version: parent.version,
        })
    }

    fn resolve_direct_owner(&self, hops: u32, slot_index: usize) -> Option<ScopeIdentity> {
        if hops == 0 {
            return None;
        }
        let active_id = *self.live.last()?;
        let link = self.ancestor(hops)?;
        if link.frame == active_id {
            return None;
        }
        let owner = self.frames.get(link.frame)?.as_ref()?;
        if !owner.saved.is_empty()
            || owner.version != link.version
            || slot_index >= owner.block.locals
        {
            return None;
        }
        Some(ScopeIdentity {
            frame: link.frame,
            activation_id: owner.activation_id,
            version: link.version,
        })
    }

    fn is_direct_owner_valid(&self, owner: ScopeIdentity, slot_index: usize) -> bool {
        let Some(&active_id) = self.live.last() else {
            return false;
        };
        if owner.frame == active_id {
            return false;
        }
        let Some(Some(frame)) = self.frames.get(owner.frame) else {
            return false;
        };
        frame.activation_id == owner.activation_id
            && frame.saved.is_empty()
            && frame.version == owner.version
            && slot_index < frame.block.locals
    }

    fn direct_get_scope(
        &mut self,
        owner: ScopeIdentity,
        slot_index: usize,
        dst_local: usize,
    ) -> bool {
        if !self.is_direct_owner_valid(owner, slot_index) {
            return false;
        }
        let Some(&active_id) = self.live.last() else {
            return false;
        };
        let value = match self.frames.get(owner.frame).and_then(Option::as_ref) {
            Some(frame) => match frame.registers[..frame.block.locals].get(slot_index) {
                Some(v) => v.clone(),
                None => return false,
            },
            None => return false,
        };
        let Some(Some(active)) = self.frames.get_mut(active_id) else {
            return false;
        };
        let Some(slot) = active.registers[..active.block.locals].get_mut(dst_local) else {
            return false;
        };
        *slot = value;
        true
    }

    fn direct_put_scope(
        &mut self,
        owner: ScopeIdentity,
        slot_index: usize,
        value: RuntimeValue,
    ) -> bool {
        if !self.is_direct_owner_valid(owner, slot_index) {
            return false;
        }
        let Some(Some(frame)) = self.frames.get_mut(owner.frame) else {
            return false;
        };
        let Some(slot) = frame.registers[..frame.block.locals].get_mut(slot_index) else {
            return false;
        };
        *slot = value;
        true
    }

    fn read_active_vreg(&self, vreg: crate::baseline::VirtualRegister) -> Option<RuntimeValue> {
        let active_id = *self.live.last()?;
        let active = self.frames.get(active_id)?.as_ref()?;
        match vreg {
            crate::baseline::VirtualRegister::Local(index) => active.registers
                [..active.block.locals]
                .get(index as usize)
                .cloned(),
            crate::baseline::VirtualRegister::Argument(offset) => active.registers
                [active.block.locals..]
                .get(offset as usize)
                .cloned(),
            crate::baseline::VirtualRegister::Constant(index) => {
                active.block.constants.get(index as usize).cloned()
            }
        }
    }
}

/// Observed synchronous callee classification at a Baseline call/construct site.
#[cfg(feature = "baseline-jit")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObservedCallCallee {
    /// Static `Callee::Function(callee_index)` targeting an ordinary synchronous script block.
    DirectScript { callee_index: usize },
    /// Dynamic `Callee::Register` holding a live script closure with exact GC `identity`.
    ClosureScript {
        callee_index: usize,
        identity: crate::handles::Value,
    },
    /// Construct site targeting an ordinary synchronous JS constructor with guarded
    /// `new.target` and prototype identity (`runtime/FunctionRareData.h`).
    ConstructScript {
        callee_index: usize,
        callee_identity: crate::handles::Value,
        new_target_identity: crate::handles::Value,
        prototype_identity: crate::handles::Value,
    },
    /// Bound call (`Function.prototype.bind`, single or chained) whose unwrapped target
    /// is an ordinary synchronous script function.
    BoundScript {
        callee_index: usize,
        bound_identity: crate::handles::Value,
    },
    /// Bound construct (`new boundCtor(...)` or `Reflect.construct(boundCtor, ...)`)
    /// targeting an ordinary synchronous JS constructor with guarded `new.target` and prototype.
    BoundConstructScript {
        callee_index: usize,
        bound_identity: crate::handles::Value,
        new_target_identity: crate::handles::Value,
        prototype_identity: crate::handles::Value,
    },
    /// Bound callee that cannot take the fast path (non-constructible bound arrow,
    /// bound Proxy/native/generator/async, deep chain, argument overflow, or tight budget).
    BoundUnsupported,
    /// Construct site whose `new.target.prototype` cannot be guarded (getter, proxy, deleted).
    ConstructPrototypeInvalidated,
    /// Varargs site whose arguments list cannot take the dense guarded fast path (holey,
    /// getter, array-like, proxy, non-object, overflow, or insufficient budget).
    VarargsSlowPath,
    /// Excluded callee (generator, async, class constructor, field initializer, bound,
    /// proxy, builtin/host/wasm/collection/promise, non-callable, dynamic eval, or `needs_callee`).
    Unsupported,
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CallSiteInfo {
    pub kind: crate::baseline::CallSiteKind,
    pub dst_local: u32,
    pub callee_raw_reg: i32,
    pub arg_count_including_this: u32,
    pub this_local: u32,
    pub receiver_raw_reg: i32,
    pub args_raw_reg: i32,
    pub resume_pc: usize,
}

#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChainLimits {
    pub max_depth: usize,
    pub available_words: usize,
    pub root_parent: Option<(usize, usize)>,
}

#[cfg(feature = "baseline-jit")]
pub(crate) struct MaterializedChainFrame {
    pub lease: Option<crate::baseline::FrameLease>,
    pub callee_index: usize,
    pub locals: Vec<RuntimeValue>,
    pub arguments: Vec<RuntimeValue>,
    pub arg_count: usize,
    pub parent_frame: usize,
    pub parent_version: usize,
    pub pending_call: Option<(usize, usize, u32)>,
}

#[cfg(feature = "baseline-jit")]
pub(crate) enum ChainExecution {
    Direct(crate::baseline::NativeExecution),
    Transfer {
        root_call_pc: usize,
        root_resume_pc: usize,
        root_dst_local: u32,
        frames: Vec<MaterializedChainFrame>,
        leaf_exit: crate::baseline::NativeExecution,
    },
}

#[cfg(feature = "baseline-jit")]
impl<B: Copy> Stack<'_, B> {
    /// Side-effect-free entry-time check for narrowly guarded global `Math` scope
    /// lookups and the readiness flags that guard them. Sets bit `i` only when
    /// ancestor `(hops, slot_index)` is live and holds either the current realm's
    /// exact `globalThis` object or the compiler's `true` readiness flag.
    fn verify_global_scope_mask(
        &self,
        slots: &[(u32, usize, crate::baseline::ScopeProvenance)],
        realm: &Rc<Realm>,
    ) -> u64 {
        if slots.is_empty() {
            return 0;
        }
        let Ok(RuntimeValue::Object(global_obj)) = realm.global_this() else {
            return 0;
        };
        if global_obj.is_proxy() {
            return 0;
        }
        let global_id = global_obj.identity();
        let mut mask = 0_u64;
        for (bit, &(hops, slot_index, kind)) in slots.iter().take(64).enumerate() {
            let Some(owner) = self.resolve_direct_owner(hops, slot_index) else {
                continue;
            };
            let Some(owner_frame) = self.frames.get(owner.frame).and_then(Option::as_ref) else {
                continue;
            };
            let Some(value) = owner_frame.registers.get(slot_index) else {
                continue;
            };
            let verified = match kind {
                crate::baseline::ScopeProvenance::GlobalThis => {
                    matches!(value, RuntimeValue::Object(obj)
                        if !obj.is_proxy() && obj.identity() == global_id)
                }
                crate::baseline::ScopeProvenance::ReadyFlag => value
                    .as_scalar()
                    .is_some_and(|bits| bits.raw() == crate::values::VALUE_TRUE),
            };
            if verified {
                mask |= 1_u64 << bit;
            }
        }
        mask
    }
}

#[cfg(feature = "baseline-jit")]
pub(crate) trait BaselineHook {
    fn try_inline(
        &mut self,
        _input: crate::ftl::inline_cache::Request<'_>,
    ) -> Option<crate::ftl::inline_cache::Action> {
        None
    }
    fn math_global_scope_slots(
        &self,
        block_id: Option<usize>,
    ) -> &[(u32, usize, crate::baseline::ScopeProvenance)] {
        let _ = block_id;
        &[]
    }

    // Only Baseline has a return continuation. An FTL exit stays in the VM.
    fn bind_script_call(
        &mut self,
        _caller: Option<usize>,
        _resume: usize,
        _index: usize,
        _pending: &mut crate::baseline::FrameLease,
    ) {
    }

    fn observe_ineligible(&mut self, _block_id: Option<usize>) {}

    /// Typed host functions to define as globals before the script runs.
    fn host_functions(&self) -> Vec<crate::domjit::HostFunction> {
        Vec::new()
    }

    fn numeric_kernels(&self) -> Vec<crate::domjit::NumericKernel> {
        Vec::new()
    }

    /// What the run's calls to those functions came to.
    fn record_direct_stats(&mut self, _stats: crate::domjit::DirectStats) {}

    /// The call sites' dispatch state, if the tier settles typed host calls.
    fn host_calls(&mut self) -> Option<&mut crate::baseline::HostCalls> {
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn try_execute_chained(
        &mut self,
        block_id: Option<usize>,
        entry: crate::baseline::EntryKind,
        frame: crate::baseline::NativeFrame<'_>,
        budget: usize,
        limits: ChainLimits,
        realm: Option<&std::rc::Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Option<Result<ChainExecution, crate::baseline::ExecError>>;

    fn call_site_info(&self, block_id: Option<usize>, pc: usize) -> Option<CallSiteInfo>;

    fn try_call_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        observed: ObservedCallCallee,
    ) -> bool;

    /// The control and optional profile shared with the active realm.
    fn tier_session(&self) -> Option<std::rc::Rc<crate::tier_profile::TierSession>> {
        None
    }

    fn try_property_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
        realm: &std::rc::Rc<Realm>,
    ) -> Result<bool, Error>;

    fn try_scope_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        scope: &mut dyn ScopeAccess,
    ) -> bool;

    fn slow_resume_offset(&self, block_id: Option<usize>, slow_pc: usize) -> Option<usize>;

    fn on_abrupt_completion(&mut self, block_id: Option<usize>, site: usize, caught: bool);

    fn needs_string_methods(&mut self, _block_id: Option<usize>) -> bool {
        false
    }

    fn set_pristine_string_methods(&mut self, _methods: [Option<RuntimeValue>; 10]) {}
}

/// Generate the immutable implementation on first use in a script. This
/// keeps host methods out of the user's function table and tiering counters.
/// A pinned-shell source origin is a file URL, or null when no URL is
/// recorded. A recorded path without a scheme gets a `file:` prefix; shell
/// fixtures pass absolute paths, so their URLs keep the path's own slash.
fn source_origin_value(url: &str) -> RuntimeValue {
    if url.is_empty() {
        return RuntimeValue::Scalar(Word::NULL);
    }
    if url.starts_with("file://") {
        return RuntimeValue::text(url);
    }
    RuntimeValue::text(&file_url(url))
}

fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    if !path.starts_with('/') {
        url.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'/'
            | b':'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'['
            | b']' => url.push(char::from(byte)),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

pub(crate) trait ScriptHost: Copy {
    fn collection_scope(self) -> Option<crate::heap::CollectionScope>;
    fn native_frame(self) -> Option<&'static str>;
    /// Whether this is the shell's `print`, whose arguments may need a frame to convert.
    fn prints(self) -> bool;
    /// Whether this call reports the source URL of its caller.
    fn caller_source_origin(self) -> bool;
    /// Fused global identifier lookup `(key, check_lexical, typeof_)`, where
    /// `key` indexes the calling block's constant pool.
    fn read_global(self) -> Option<(u32, bool, bool)> {
        None
    }
    /// Whether an `undefined` member call on `receiver[key]` refers to an
    /// unmaterialized intrinsic method rather than a missing property.
    fn missing_intrinsic(_receiver: &RuntimeValue, _key: &RuntimeValue) -> bool {
        false
    }
    fn deferred_observation(
        self,
        table: &crate::modules::DeferredMap,
        args: &[RuntimeValue],
    ) -> Option<usize>;
    /// Whether this call describes the active stack.
    fn jsc_stack(self) -> bool;
    fn at_call_site(self, call: (usize, usize)) -> Self;
    fn compile_builtin(method: BuiltinFrame) -> Result<Block<Self>, Error>;
}

fn builtin_code<'a, B: ScriptHost>(
    cache: &mut HashMap<BuiltinFrame, Code<'a, B>>,
    method: BuiltinFrame,
) -> Result<Code<'a, B>, Error> {
    let code = match cache.entry(method) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => entry.insert(Code::Eval(Rc::new((
            B::compile_builtin(method)?,
            Rc::from([]),
            Origin {
                builtin: Some(method),
                ..Origin::default()
            },
        )))),
    };
    Ok(code.clone())
}

// JavaScript recursion never recurses through Rust. Bound both the number
// of calls and their aggregate register storage, including the script.
/// Run with a caller-owned interpreter property-cache session. The caller can
/// inspect [`super::PropertyCacheStats`] and trace events after completion or
/// an error.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_script_with_property_cache<B: ScriptHost>(
    main: &Block<B>,
    functions: &[Block<B>],
    budget: usize,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    agent: super::Agent,
    property_cache: &mut super::PropertyCacheSession,
) -> Result<RuntimeValue, Error> {
    execute_script_inner(
        main,
        functions,
        budget,
        script_source,
        print,
        host,
        agent,
        property_cache,
        HostSetup::default(),
        #[cfg(feature = "baseline-jit")]
        None,
        #[cfg(feature = "dfg-tier")]
        None,
    )
}

#[cfg(feature = "baseline-jit")]
#[allow(clippy::too_many_arguments)]
fn try_baseline_call_fast_path<'a, B: ScriptHost>(
    stack: &mut Stack<'a, B>,
    caller_id: usize,
    block_id: Option<usize>,
    pc: usize,
    resume_pc: usize,
    remaining_budget: usize,
    functions: &[Code<'a, B>],
    script_function_count: usize,
    realm: &std::rc::Rc<Realm>,
    available: &mut usize,
    baseline: Option<&mut (dyn BaselineHook + '_)>,
) -> Result<bool, Error> {
    let fallback = |stack: &mut Stack<'a, B>| -> Result<bool, Error> {
        let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
        stack.budget = remaining_budget;
        active.pc = pc;
        active.baseline_resume = Some(BaselinePendingResume {
            handoff_pc: pc,
            resume_pc,
            kind: BaselineResumeKind::Call,
        });
        Ok(false)
    };

    if remaining_budget == 0 {
        return fallback(stack);
    }
    let Some(hook) = baseline else {
        return fallback(stack);
    };
    let Some(site) = hook.call_site_info(block_id, pc) else {
        return fallback(stack);
    };
    if site.resume_pc != resume_pc {
        return fallback(stack);
    }
    let is_construct = matches!(
        site.kind,
        crate::baseline::CallSiteKind::Construct | crate::baseline::CallSiteKind::ConstructVarargs
    );
    let is_varargs = matches!(
        site.kind,
        crate::baseline::CallSiteKind::CallVarargs
            | crate::baseline::CallSiteKind::ConstructVarargs
    );
    let CallSiteInfo {
        dst_local,
        callee_raw_reg,
        arg_count_including_this: count,
        this_local,
        receiver_raw_reg,
        args_raw_reg,
        ..
    } = site;

    let caller_block = stack.frames[caller_id]
        .as_ref()
        .ok_or(Error::Heap)?
        .block
        .clone();
    let Some(&(reg, target)) = caller_block.calls.get(&pc) else {
        return fallback(stack);
    };
    if reg != callee_raw_reg || (is_construct && !matches!(target, Callee::Register(_))) {
        return fallback(stack);
    }

    let end = this_local as usize;
    let count = count as usize;
    if !is_varargs && (count == 0 || end >= caller_block.locals || count - 1 > end) {
        return fallback(stack);
    }

    // For varargs/spread sites, extract the dense argument list before consulting the
    // callee IC so holey arrays, element getters, array-likes, or tight budgets take
    // the VM path cleanly without invalidating a healthy callee link or re-evaluating
    // any prior spread/argument expressions.
    let (varargs_receiver, varargs_list) = if is_varargs {
        let (recv_val, list_val) = {
            let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
            let recv_val = active.frame().0.read(receiver_raw_reg)?;
            let list_val = active.frame().0.read(args_raw_reg)?;
            (recv_val, list_val)
        };
        let Some(extracted) = realm.try_guarded_varargs_arguments(&list_val, remaining_budget)?
        else {
            let _ = hook.try_call_fast_path(block_id, pc, ObservedCallCallee::VarargsSlowPath);
            return fallback(stack);
        };
        (Some(recv_val), Some(extracted))
    } else {
        (None, None)
    };

    let is_ordinary_sync_script = |callee: &Code<'a, B>| -> bool {
        matches!(callee, Code::Script(_))
            && callee.module_plan.is_none()
            && !matches!(
                callee.kind,
                FunctionKind::Async { .. }
                    | FunctionKind::Generator { .. }
                    | FunctionKind::ClassConstructor(_)
                    | FunctionKind::FieldInitializer(_)
            )
    };

    let base_budget_cost = if let Some(args) = &varargs_list {
        1 + args.len()
    } else {
        1
    };
    let call_arg_count = if let Some(args) = &varargs_list {
        args.len()
    } else {
        count - 1
    };

    let (observed, resolved) = match target {
        Callee::Function(index) if !is_construct => {
            if let Some(callee) = (index < script_function_count)
                .then(|| functions.get(index))
                .flatten()
                && is_ordinary_sync_script(callee)
                && !callee
                    .function_info
                    .as_ref()
                    .is_some_and(|i| i.needs_callee)
                && let Some(parent) = callee
                    .level
                    .checked_sub(1)
                    .and_then(|level| caller_block.level.checked_sub(level))
                    .and_then(|hops| stack.ancestor(hops))
                && stack
                    .frames
                    .get(parent.frame)
                    .and_then(|f| f.as_ref())
                    .is_some_and(|f| f.version == parent.version)
            {
                (
                    ObservedCallCallee::DirectScript {
                        callee_index: index,
                    },
                    Some((index, parent, None, None, None)),
                )
            } else {
                (ObservedCallCallee::Unsupported, None)
            }
        }
        Callee::Register(callee_reg) => {
            let (callee_val, initial_receiver) = {
                let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
                let recv = if is_varargs {
                    varargs_receiver.clone()
                } else {
                    Some(active.registers[end].clone())
                };
                let callee_val = active.frame().0.read(callee_reg)?;
                (callee_val, recv)
            };
            // A typed host function whose guard holds runs here, in place,
            // and the compiled block resumes after the call.
            if !is_construct
                && !is_varargs
                && let RuntimeValue::Object(obj) = &callee_val
                && let Some(id) = obj.embedded_id()
                && let Some(host_calls) = hook.host_calls()
            {
                let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
                let locals = &active.registers[..caller_block.locals];
                host_calls.start(locals[end].clone());
                let mut fits = true;
                for slot in (end - (count - 1)..end).rev() {
                    fits &= host_calls.push(locals[slot].clone());
                }
                if !fits {
                    host_calls.abandon(block_id, pc);
                    return fallback(stack);
                }
                match host_calls.settle(block_id, pc, Some(id), realm)? {
                    crate::baseline::CallFast::Done(value) => {
                        let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
                        active.registers[dst_local as usize] = value;
                        active.pc = resume_pc;
                        active.baseline_resume = Some(BaselinePendingResume {
                            handoff_pc: pc,
                            resume_pc,
                            kind: BaselineResumeKind::Call,
                        });
                        stack.budget = remaining_budget - 1;
                        return Ok(true);
                    }
                    crate::baseline::CallFast::Thrown(value) => {
                        stack.budget = remaining_budget - 1;
                        stack.raise(available, pc, value)?;
                        return Ok(true);
                    }
                    crate::baseline::CallFast::Declined => return fallback(stack),
                }
            }
            if let RuntimeValue::Object(obj) = &callee_val
                && obj.is_bound()
            {
                let Some(init_recv) = initial_receiver else {
                    return fallback(stack);
                };
                let available_for_bound = remaining_budget.saturating_sub(base_budget_cost);
                if let Some(bound_resolved) = realm.inspect_bound_chain(
                    obj,
                    &init_recv,
                    is_construct,
                    call_arg_count,
                    available_for_bound,
                )? && let RuntimeValue::Object(target_obj) = &bound_resolved.target
                    && !target_obj.is_bound()
                    && !target_obj.is_proxy()
                    && target_obj.promise_function().is_none()
                    && target_obj.host_constructor().is_none()
                    && !target_obj.is_wasm_function()
                    && target_obj.generator_method().is_none()
                    && !target_obj.is_revoker()
                    && target_obj.collection_function().is_none()
                    && let Some(info) = target_obj.callback_info()
                    && info.index < script_function_count
                    && let Some(callee) = functions.get(info.index)
                    && is_ordinary_sync_script(callee)
                    && (!is_construct
                        || (info.constructible
                            && callee.derived_this.is_none()
                            && matches!(callee.kind, FunctionKind::Ordinary)))
                    && stack
                        .frames
                        .get(info.parent.frame)
                        .and_then(|f| f.as_ref())
                        .is_some_and(|f| f.version == info.parent.version)
                {
                    let bound_id = obj.identity();
                    if is_construct {
                        if let RuntimeValue::Object(nt_obj) = &bound_resolved.receiver
                            && let Some(proto_root) =
                                realm.inspect_construct_prototype(&bound_resolved.receiver)?
                        {
                            let nt_id = nt_obj.identity();
                            let proto_id = proto_root.identity();
                            let target_val = bound_resolved.target;
                            let bound_data = (
                                bound_resolved.receiver,
                                bound_resolved.prefix_args,
                                bound_resolved.extra_budget,
                            );
                            (
                                ObservedCallCallee::BoundConstructScript {
                                    callee_index: info.index,
                                    bound_identity: bound_id,
                                    new_target_identity: nt_id,
                                    prototype_identity: proto_id,
                                },
                                Some((
                                    info.index,
                                    info.parent,
                                    Some(target_val),
                                    Some(proto_root),
                                    Some(bound_data),
                                )),
                            )
                        } else {
                            (ObservedCallCallee::ConstructPrototypeInvalidated, None)
                        }
                    } else {
                        let target_val = bound_resolved.target;
                        let bound_data = (
                            bound_resolved.receiver,
                            bound_resolved.prefix_args,
                            bound_resolved.extra_budget,
                        );
                        (
                            ObservedCallCallee::BoundScript {
                                callee_index: info.index,
                                bound_identity: bound_id,
                            },
                            Some((
                                info.index,
                                info.parent,
                                Some(target_val),
                                None,
                                Some(bound_data),
                            )),
                        )
                    }
                } else {
                    (ObservedCallCallee::BoundUnsupported, None)
                }
            } else if let RuntimeValue::Object(obj) = &callee_val
                && !obj.is_proxy()
                && obj.promise_function().is_none()
                && obj.host_constructor().is_none()
                && !obj.is_wasm_function()
                && obj.generator_method().is_none()
                && !obj.is_revoker()
                && obj.collection_function().is_none()
                && let Some(info) = obj.callback_info()
                && info.index < script_function_count
                && let Some(callee) = functions.get(info.index)
                && is_ordinary_sync_script(callee)
                && (!is_construct
                    || (info.constructible
                        && callee.derived_this.is_none()
                        && matches!(callee.kind, FunctionKind::Ordinary)))
                && stack
                    .frames
                    .get(info.parent.frame)
                    .and_then(|f| f.as_ref())
                    .is_some_and(|f| f.version == info.parent.version)
            {
                let identity = obj.identity();
                if is_construct {
                    let Some(nt_val) = initial_receiver else {
                        return fallback(stack);
                    };
                    if let RuntimeValue::Object(nt_obj) = &nt_val
                        && let Some(proto_root) = realm.inspect_construct_prototype(&nt_val)?
                    {
                        (
                            ObservedCallCallee::ConstructScript {
                                callee_index: info.index,
                                callee_identity: identity,
                                new_target_identity: nt_obj.identity(),
                                prototype_identity: proto_root.identity(),
                            },
                            Some((
                                info.index,
                                info.parent,
                                Some(callee_val),
                                Some(proto_root),
                                None,
                            )),
                        )
                    } else {
                        (ObservedCallCallee::ConstructPrototypeInvalidated, None)
                    }
                } else {
                    (
                        ObservedCallCallee::ClosureScript {
                            callee_index: info.index,
                            identity,
                        },
                        Some((info.index, info.parent, Some(callee_val), None, None)),
                    )
                }
            } else {
                (ObservedCallCallee::Unsupported, None)
            }
        }
        _ => (ObservedCallCallee::Unsupported, None),
    };

    if !hook.try_call_fast_path(block_id, pc, observed) {
        return fallback(stack);
    }
    let Some((callee_index, parent, callee_val, construct_proto, bound_override)) = resolved else {
        return fallback(stack);
    };

    let (mut receiver, mut args, mut budget_cost) = if is_varargs {
        let Some(receiver) = varargs_receiver else {
            return fallback(stack);
        };
        let Some(args) = varargs_list else {
            return fallback(stack);
        };
        let cost = 1 + args.len();
        let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
        active.pc = resume_pc;
        active.call_site = pc;
        active.dst = Destination::Register(!(dst_local as i32));
        active.baseline_resume = Some(BaselinePendingResume {
            handoff_pc: pc,
            resume_pc,
            kind: BaselineResumeKind::Call,
        });
        (receiver, args, cost)
    } else {
        let active = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
        let locals = &active.registers[..caller_block.locals];
        let receiver = locals[end].clone();
        let mut args = Vec::with_capacity(count - 1);
        for slot in (end - (count - 1)..end).rev() {
            args.push(locals[slot].clone());
        }
        active.pc = resume_pc;
        active.call_site = pc;
        active.dst = Destination::Register(!(dst_local as i32));
        active.baseline_resume = Some(BaselinePendingResume {
            handoff_pc: pc,
            resume_pc,
            kind: BaselineResumeKind::Call,
        });
        (receiver, args, 1)
    };
    if let Some((bound_receiver, mut prefix_args, extra_budget)) = bound_override {
        receiver = bound_receiver;
        prefix_args.extend(args);
        args = prefix_args;
        budget_cost += extra_budget;
    }
    stack.budget = remaining_budget - budget_cost;
    let callee = functions[callee_index].clone();
    realm.enter_global(stack.frame(parent.frame).global);
    if let Some(mut child) =
        stack.activate(callee.clone(), &args, parent, None, realm, available)?
    {
        child.block_id = Some(Some(callee_index));
        if let Some(lease) = stack.frames[caller_id]
            .as_mut()
            .and_then(|f| f.baseline_lease.as_mut())
        {
            hook.bind_script_call(block_id, resume_pc, callee_index, lease);
        }
        if let Some(identity) = callee_val {
            child.registers[callee.locals + CALLEE] = identity;
        } else {
            child.direct_callee = Some(callee_index);
        }
        if let Some(proto_root) = construct_proto {
            child.constructing = true;
            child.registers[callee.locals + NEW_TARGET] = receiver;
            let this = match realm.allocate_construct_receiver(&proto_root) {
                Ok(this) => this,
                Err(error) => {
                    *available += child.registers.len();
                    return Err(error);
                }
            };
            child.registers[callee.locals + FIRST_ARGUMENT - 1] = this;
        } else {
            child.registers[callee.locals + FIRST_ARGUMENT - 1] = receiver;
        }
        stack.push(child);
    }
    Ok(true)
}

#[cfg(feature = "dfg-tier")]
pub(crate) trait DfgHook {
    fn try_execute(
        &mut self,
        function_index: Option<usize>,
        entry: crate::dfg::DfgEntry,
        locals: &mut [RuntimeValue],
        arguments: &mut [RuntimeValue],
        budget: usize,
    ) -> Option<crate::dfg::DfgExecution>;
}

#[cfg(feature = "dfg-tier")]
pub(crate) fn execute_script_with_dfg<B: ScriptHost>(
    main: &Block<B>,
    functions: &[Block<B>],
    budget: usize,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    dfg: Option<&mut dyn DfgHook>,
) -> Result<RuntimeValue, Error> {
    let mut property_cache = super::PropertyCacheSession::new(true, false);
    execute_script_inner(
        main,
        functions,
        budget,
        script_source,
        print,
        host,
        super::Agent::default(),
        &mut property_cache,
        HostSetup::default(),
        #[cfg(feature = "baseline-jit")]
        None,
        dfg,
    )
}

/// Run with typed host functions defined as globals.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_script_with_host_functions<B: ScriptHost>(
    main: &Block<B>,
    functions: &[Block<B>],
    budget: usize,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    setup: HostSetup<'_>,
) -> Result<RuntimeValue, Error> {
    let mut property_cache = super::PropertyCacheSession::new(true, false);
    execute_script_inner(
        main,
        functions,
        budget,
        script_source,
        print,
        host,
        super::Agent::default(),
        &mut property_cache,
        setup,
        #[cfg(feature = "baseline-jit")]
        None,
        #[cfg(feature = "dfg-tier")]
        None,
    )
}

#[cfg(feature = "baseline-jit")]
mod chain;
#[cfg(feature = "baseline-jit")]
use chain::materialize_native_chain;

#[cfg(feature = "baseline-jit")]
pub(crate) struct TierHooks<'a> {
    pub baseline: &'a mut dyn BaselineHook,
    #[cfg(feature = "dfg-tier")]
    pub dfg: Option<&'a mut dyn DfgHook>,
}

#[cfg(feature = "baseline-jit")]
pub(crate) fn execute_script_with_baseline<B: ScriptHost>(
    main: &Block<B>,
    functions: &[Block<B>],
    budget: usize,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    hooks: TierHooks<'_>,
) -> Result<RuntimeValue, Error> {
    let mut property_cache = super::PropertyCacheSession::new(true, false);
    let host_functions = hooks.baseline.host_functions();
    let mut direct = crate::domjit::DirectStats::default();
    let kernels = hooks.baseline.numeric_kernels();
    let setup = HostSetup {
        kernels: &kernels,
        functions: &host_functions,
        stats: Some(&mut direct),
    };
    let result = execute_script_inner(
        main,
        functions,
        budget,
        script_source,
        print,
        host,
        super::Agent::default(),
        &mut property_cache,
        setup,
        Some(&mut *hooks.baseline),
        #[cfg(feature = "dfg-tier")]
        hooks.dfg,
    );
    hooks.baseline.record_direct_stats(direct);
    result
}

#[allow(clippy::too_many_arguments)]
fn execute_script_inner<B: ScriptHost>(
    main: &Block<B>,
    functions: &[Block<B>],
    budget: usize,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    agent: super::Agent,
    property_cache: &mut super::PropertyCacheSession,
    setup: HostSetup<'_>,
    #[cfg(feature = "baseline-jit")] baseline: Option<&mut dyn BaselineHook>,
    #[cfg(feature = "dfg-tier")] dfg: Option<&mut dyn DfgHook>,
) -> Result<RuntimeValue, Error> {
    let (script_source, source_url, loader) = script_source;
    let realm = std::rc::Rc::new(Realm::with_agent(agent));
    let agents = realm.agent.guard();
    realm.enable_shell(main.shell_eval.is_some(), loader.is_some());
    realm.install_typed_functions(setup.functions, setup.kernels)?;
    #[cfg(feature = "baseline-jit")]
    if let Some(hook) = baseline.as_deref() {
        realm.attach_tier_session(hook.tier_session());
    }
    let mut machine = Machine::new(
        Code::Script(main),
        functions.iter().map(Code::Script).collect(),
        budget,
        error_trace::Sources::new(
            script_source,
            source_url,
            main.shell_eval.is_some(),
            realm.clone(),
        ),
    )?;
    // Suspended machines own their state. Borrow the caller's cache only
    // for this one-shot drive and return its counters even on a VM error.
    std::mem::swap(property_cache, &mut machine.stack.property_cache);
    let outcome = drive_in_place(
        &mut machine,
        main,
        realm.clone(),
        (script_source, source_url, loader),
        print,
        host,
        None,
        #[cfg(feature = "baseline-jit")]
        baseline,
        #[cfg(feature = "dfg-tier")]
        dfg,
    );
    std::mem::swap(property_cache, &mut machine.stack.property_cache);
    if let Some(out) = setup.stats {
        *out = realm.direct_stats();
    }
    outcome?;
    let result = machine.stack.completion.take().ok_or(Error::Heap)??;
    // A module that ends by throwing ends its agents with it, as a script
    // does: the guard cancels them as it drops, nothing waits for them.
    let rejected = matches!(main.module_plan.as_deref(), Some(ModulePlan::Graph { .. }))
        && matches!(
            &result,
            RuntimeValue::Object(promise)
                if matches!(promise.module_evaluation(), Ok(crate::modules::Evaluation::Rejected(_)))
        );
    if !rejected {
        agents.finish()?;
    }
    if matches!(
        main.module_plan.as_deref(),
        Some(ModulePlan::Graph {
            synchronous: true,
            ..
        })
    ) {
        return imports::synchronous_result(result);
    }
    Ok(result)
}

// Own everything that can change between VM checkpoints. The one-shot
// entry borrows its static code. A session owns that code as well.
struct Machine<'a, B> {
    stack: Stack<'a, B>,
    functions: Vec<Code<'a, B>>,
    dynamic: dynamic::Dynamic<B>,
    templates: super::object::templates::Cache,
    available: usize,
    script_function_count: usize,
}

impl<'a, B: ScriptHost> Machine<'a, B> {
    fn new(
        main: Code<'a, B>,
        functions: Vec<Code<'a, B>>,
        budget: usize,
        traces: error_trace::Sources<'a>,
    ) -> Result<Self, Error> {
        let is_script = matches!(main.module_plan.as_deref(), Some(ModulePlan::Script(_)));
        let mut entry = Activation::new(main, &[], MAX_STACK_WORDS, None)?;
        entry.block_id = Some(None);
        let available = MAX_STACK_WORDS - entry.registers.len();
        let mut stack = Stack {
            load_depth: 0,
            charged_reparse: false,
            property_cache: super::PropertyCacheSession::new(false, false),
            traces,
            budget,
            builtins: HashMap::new(),
            frames: vec![Some(entry)],
            live: vec![0],
            free: Vec::new(),
            free_registers: Vec::new(),
            #[cfg(feature = "baseline-jit")]
            next_activation_id: 1,
            #[cfg(feature = "baseline-jit")]
            retained: None,
            #[cfg(feature = "baseline-jit")]
            abrupt_events: Vec::new(),
            retired_words: 0,
            tasks: microtasks::Tasks::default(),
            completion: None,
            overflow: None,
            yielded: None,
            nested: 0,
        };
        if is_script {
            stack.tasks.modules = Some(Box::default());
        }
        Ok(Self {
            stack,
            available,
            dynamic: dynamic::Dynamic::new(),
            templates: Default::default(),
            script_function_count: functions.len(),
            functions,
        })
    }
}

#[cfg_attr(feature = "baseline-jit", allow(clippy::too_many_arguments))]
fn drive<'a, B: ScriptHost>(
    mut machine: Machine<'a, B>,
    main: &Block<B>,
    realm: Rc<Realm>,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    quota: Option<&mut usize>,
    #[cfg(feature = "baseline-jit")] baseline: Option<&mut dyn BaselineHook>,
) -> Result<(Machine<'a, B>, bool), Error> {
    let idle = drive_in_place(
        &mut machine,
        main,
        realm,
        script_source,
        print,
        host,
        quota,
        #[cfg(feature = "baseline-jit")]
        baseline,
        #[cfg(feature = "dfg-tier")]
        None,
    )?;
    Ok((machine, idle))
}

/// The one interpreter loop. It borrows the machine, so a caller that owns it
/// keeps the realm's frames and queues after an engine error and decides what
/// to do with them. `drive` is the same loop for callers that give it up.
// The loop body keeps the `&mut x` spelling it had when these were owned
// locals, so a change to one of its statements merges as it always did.
#[allow(clippy::needless_borrow)]
#[cfg_attr(
    any(feature = "baseline-jit", feature = "dfg-tier"),
    allow(clippy::too_many_arguments)
)]
fn drive_in_place<B: ScriptHost>(
    machine: &mut Machine<'_, B>,
    main: &Block<B>,
    realm: Rc<Realm>,
    script_source: (&[u16], &str, Option<&dyn crate::compiler::ScriptLoader>),
    print: B,
    mut host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    mut quota: Option<&mut usize>,
    #[cfg(feature = "baseline-jit")] mut baseline: Option<&mut dyn BaselineHook>,
    #[cfg(feature = "dfg-tier")] mut dfg: Option<&mut dyn DfgHook>,
) -> Result<bool, Error> {
    let (script_source, source_url, loader) = script_source;
    let Machine {
        stack,
        available,
        dynamic,
        templates,
        functions,
        script_function_count,
    } = machine;
    // The loop below takes `&mut` of each of these as it did of owned locals.
    let (mut stack, mut available, mut dynamic, templates, mut functions) =
        (stack, available, dynamic, templates, functions);
    let idle = 'vm: loop {
        #[cfg(feature = "baseline-jit")]
        if !stack.abrupt_events.is_empty() {
            // An interpreter-only run must also discard the previous unwind.
            for (block_id, site, caught) in stack.abrupt_events.drain(..) {
                if let Some(hook) = baseline.as_deref_mut() {
                    hook.on_abrupt_completion(block_id, site, caught);
                }
            }
        }
        // `quit` ends the run where it was called: no instruction, job or
        // timer runs after it, and dropping the stack cancels what was queued.
        if stack.tasks.quit {
            return Err(Error::Quit);
        }
        // An owned session can exhaust its lifetime queue allowance even
        // inside a synchronous producer. Such a machine is discarded by
        // Session, never exposed for resumption in the middle of a call.
        if stack.tasks.over_limit() {
            break false;
        }
        // A host call waits for its answer. A request that began inside one
        // ends with its own completion, whatever the suspended frames hold.
        if stack.yielded.is_some() {
            break false;
        }
        if stack.nested > 0 && stack.completion.is_some() {
            break true;
        }
        realm.agent.poll(0)?;
        // Promise jobs can create rejection reasons without unwinding.
        stack.capture_pending(None)?;
        if stack.retired_words >= MAX_STACK_WORDS / 16 {
            stack.reclaim(&realm, &mut available, None)?;
        }
        // A script that threw ended the shell's run: its timers never run,
        // though the jobs that are queued still drain.
        if matches!(stack.completion, Some(Err(_))) {
            stack.tasks.drop_timers();
        }
        if stack.tasks.busy() || stack.live.is_empty() {
            if stack.live.is_empty() && !stack.tasks.busy() {
                if stack.tasks.manual && quota.is_none() {
                    // A request returned to the embedder. It may attach
                    // handlers before requesting a real checkpoint.
                    break true;
                }
                stack.tasks.notify_at_checkpoint(&realm)?;
                if stack.tasks.manual && stack.tasks.pending_microtasks() == 0 {
                    // Tasks such as timers and deferred Wasm work belong
                    // to separate host turns, never to a microtask drain.
                    realm.clear_kept_objects()?;
                    break true;
                }
            }
            if stack.live.is_empty() && stack.tasks.idle() {
                realm.clear_kept_objects()?;
                if quota.is_none() {
                    if let Some(registry) = realm.next_registry()? {
                        stack.tasks.cleanup(&realm, registry)?;
                        continue;
                    }
                    break true;
                }
                if !realm.has_registry()? {
                    break true;
                }
                // The regular step selects the next registry only after
                // reserving a job. A zero quota must not consume a ticket.
            }
            // Never split an invocation, its exception unwinding, or the
            // synchronous part of a module batch across host checkpoints.
            if stack.live.is_empty()
                && !stack.tasks.busy()
                && let Some(left) = quota.as_deref_mut()
            {
                if *left == 0 {
                    break false;
                }
                if stack.tasks.manual && stack.budget == 0 {
                    return Err(Error::BudgetExceeded(0));
                }
                *left -= 1;
                stack.tasks.charge_job();
            }
            stack.budget = stack
                .budget
                .checked_sub(1)
                .ok_or(Error::BudgetExceeded(0))?;
            if stack.tasks.loading.is_some() {
                stack.load_import(main, &realm, &mut dynamic, &mut functions, &mut available)?;
                continue;
            }
            stack.step(&functions, script_source, &realm, &mut available, |args| {
                host(print, args, Runtime::new(&realm), script_source)
            })?;
            if let Some(value) = stack.tasks.uncaught.take() {
                stack.completion = Some(Err(Error::Thrown { offset: 0, value }));
                if stack.tasks.manual {
                    // Let the embedder report this exception and continue
                    // the same FIFO with the next checkpoint.
                    break false;
                }
                // A timer exception ends the shell run.
                stack.tasks.abandon();
            }
            continue;
        }
        let id = *stack.live.last().ok_or(Error::Heap)?;
        let active = stack.frames[id].as_mut().expect("script frame");
        // Resolve at first dispatch. Calls, property accessors and queued
        // callbacks can all create activations from the retained headers.
        if active.pc == 0
            && let Code::Script(header) = &active.block
            && let Some((family, index)) = &header.deferred
        {
            let linked = family.resolve(*index, &mut stack.budget, &mut stack.charged_reparse)?;
            active.block = Code::Script(linked);
        }
        realm.enter_global(active.global);
        active.native_call = None;
        let block = active.block.clone();
        let source = block.source(script_source);
        let field_site = active.field_site;
        let block_id = active.block_id;
        #[cfg(all(feature = "baseline-jit", feature = "dfg-tier"))]
        let tiering_active = baseline.is_some()
            || dfg.is_some()
            || stack
                .retained
                .as_ref()
                .is_some_and(|cache| cache.can_osr(active));
        #[cfg(all(feature = "baseline-jit", not(feature = "dfg-tier")))]
        let tiering_active = baseline.is_some()
            || stack
                .retained
                .as_ref()
                .is_some_and(|cache| cache.can_osr(active));
        #[cfg(all(feature = "dfg-tier", not(feature = "baseline-jit")))]
        let tiering_active = dfg.is_some();
        #[cfg(not(any(feature = "baseline-jit", feature = "dfg-tier")))]
        let tiering_active = false;
        #[cfg(feature = "baseline-jit")]
        let tier_profile = realm.tier_profile();

        #[cfg(feature = "baseline-jit")]
        let native_result = if let Some(cache) = &mut stack.retained {
            cache.enter(active, &mut stack.budget, &realm)
        } else {
            let active_global = active.global;
            let entry_kind = if let Some(pending) = active.baseline_resume {
                if active.pc == pending.resume_pc {
                    active.baseline_resume = None;
                    match pending.kind {
                        BaselineResumeKind::Call => {
                            Some(crate::baseline::EntryKind::CallResume(pending.resume_pc))
                        }
                        BaselineResumeKind::Property => Some(
                            crate::baseline::EntryKind::PropertyResume(pending.resume_pc),
                        ),
                        BaselineResumeKind::Scope => {
                            Some(crate::baseline::EntryKind::ScopeResume(pending.resume_pc))
                        }
                        BaselineResumeKind::Slow => {
                            Some(crate::baseline::EntryKind::SlowResume(pending.resume_pc))
                        }
                    }
                } else if active.pc == pending.handoff_pc {
                    // Pending handoff is about to run the single handed-off opcode in `frame.resume`.
                    None
                } else {
                    // Control moved elsewhere (e.g. unwind); discard stale continuation.
                    active.baseline_lease = None;
                    active.baseline_resume = None;
                    None
                }
            } else if active.pc == 0
                && !active.native_entry_attempted
                && (block.warm_up.opportunity().is_some()
                    || active
                        .baseline_eligible()
                        .is_some_and(|id| realm.tier_requested(id)))
            {
                active.native_entry_attempted = true;
                Some(crate::baseline::EntryKind::FunctionEntry)
            } else {
                None
            };
            let eligible_block_id = entry_kind.and_then(|_| active.baseline_eligible());
            let chain_limits = if eligible_block_id.is_some() {
                let root_parent = stack
                    .ancestor(block.level)
                    .filter(|link| {
                        stack
                            .frames
                            .get(link.frame)
                            .and_then(|f| f.as_ref())
                            .is_some_and(|f| f.version == link.version && f.global == active_global)
                    })
                    .map(|link| (link.frame, link.version));
                ChainLimits {
                    max_depth: (MAX_CALLS + 1).saturating_sub(stack.live.len()),
                    available_words: *available,
                    root_parent,
                }
            } else {
                ChainLimits {
                    max_depth: 0,
                    available_words: 0,
                    root_parent: None,
                }
            };
            let mut call_handoff = None;
            let mut scope_handoff = None;
            let mut chain_transfer = None;
            // The mask needs the live ancestors, so resolve it before the frame
            // is borrowed mutably. Only the root block can see these slots.
            let global_scope_mask = entry_kind
                .zip(eligible_block_id)
                .and_then(|(_, block_id)| {
                    baseline.as_deref().map(|hook| {
                        stack.verify_global_scope_mask(
                            hook.math_global_scope_slots(block_id),
                            &realm,
                        )
                    })
                })
                .unwrap_or(0);
            let active = stack.frames[id].as_mut().expect("script frame");
            let mut outcome = if let Some(entry_kind) = entry_kind
                && let Some(block_id) = eligible_block_id
                && let Some(hook) = baseline.as_deref_mut()
            {
                let (locals, arguments) = active.registers.split_at_mut(block.locals);
                if hook.needs_string_methods(block_id) {
                    hook.set_pristine_string_methods(realm.pristine_string_methods());
                }
                let execution = match inline_activation::execute(
                    hook,
                    block_id,
                    entry_kind,
                    crate::baseline::NativeFrame {
                        locals,
                        arguments,
                        captured: &block.captured,
                        pending: &mut active.baseline_lease,
                    },
                    &realm,
                    stack.budget,
                    chain_limits,
                    global_scope_mask,
                ) {
                    Ok(execution) => execution,
                    Err(exit) => {
                        stack.restore_inline(exit, functions, available)?;
                        continue;
                    }
                };
                match execution {
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::Return {
                            value,
                            remaining_budget,
                        },
                    ))) => {
                        stack.budget = remaining_budget;
                        Some(Ok(Exit::Return(value)))
                    }
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::CallHandoff {
                            pc,
                            resume_pc,
                            remaining_budget,
                        },
                    ))) => {
                        call_handoff = Some((block_id, pc, resume_pc, remaining_budget));
                        None
                    }
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::PropertyHandoff {
                            pc,
                            resume_pc,
                            remaining_budget,
                            ..
                        },
                    ))) => {
                        if remaining_budget > 0
                            && hook.try_property_fast_path(
                                block_id,
                                pc,
                                locals,
                                arguments,
                                &block.constants,
                                &realm,
                            )?
                        {
                            stack.budget = remaining_budget - 1;
                            active.baseline_resume = Some(BaselinePendingResume {
                                handoff_pc: pc,
                                resume_pc,
                                kind: BaselineResumeKind::Property,
                            });
                            Some(Ok(Exit::BaselineResume { resume: resume_pc }))
                        } else {
                            stack.budget = remaining_budget;
                            active.pc = pc;
                            active.baseline_resume = Some(BaselinePendingResume {
                                handoff_pc: pc,
                                resume_pc,
                                kind: BaselineResumeKind::Property,
                            });
                            None
                        }
                    }
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::ScopeHandoff {
                            pc,
                            resume_pc,
                            remaining_budget,
                            ..
                        },
                    ))) => {
                        scope_handoff = Some((block_id, pc, resume_pc, remaining_budget));
                        None
                    }
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::SlowExit {
                            pc,
                            remaining_budget,
                            ..
                        },
                    ))) => {
                        stack.budget = remaining_budget;
                        active.pc = pc;
                        active.baseline_resume =
                            hook.slow_resume_offset(block_id, pc).map(|resume_pc| {
                                BaselinePendingResume {
                                    handoff_pc: pc,
                                    resume_pc,
                                    kind: BaselineResumeKind::Slow,
                                }
                            });
                        None
                    }
                    Some(Ok(ChainExecution::Direct(
                        crate::baseline::NativeExecution::BudgetExceeded { pc },
                    ))) => Some(Err(Error::BudgetExceeded(pc))),
                    Some(Ok(ChainExecution::Transfer {
                        root_call_pc,
                        root_resume_pc,
                        root_dst_local,
                        frames,
                        leaf_exit,
                    })) => {
                        chain_transfer = Some((
                            root_call_pc,
                            root_resume_pc,
                            root_dst_local,
                            frames,
                            leaf_exit,
                        ));
                        None
                    }
                    // Replaying an entry after committing stores would duplicate effects.
                    Some(Err(
                        crate::baseline::ExecError::TypedWriteBack
                        | crate::baseline::ExecError::ChainTransfer,
                    )) => {
                        return Err(Error::Heap);
                    }
                    None | Some(Err(_)) => None,
                }
            } else {
                if matches!(entry_kind, Some(crate::baseline::EntryKind::FunctionEntry))
                    && matches!(active.block, Code::Script(_))
                    && let Some(id) = active.block_id
                    && let Some(hook) = baseline.as_deref_mut()
                {
                    hook.observe_ineligible(id);
                }
                if active.baseline_resume.is_none() {
                    active.baseline_lease = None;
                }
                None
            };
            if let Some((root_call_pc, root_resume_pc, root_dst_local, frames, leaf_exit)) =
                chain_transfer
            {
                materialize_native_chain(
                    &mut stack,
                    id,
                    root_call_pc,
                    root_resume_pc,
                    root_dst_local,
                    frames,
                    leaf_exit,
                    &functions,
                    *script_function_count,
                    &realm,
                    &mut available,
                    baseline.as_deref_mut(),
                )?;
                continue;
            }
            if let Some((block_id, pc, resume_pc, remaining_budget)) = call_handoff
                && try_baseline_call_fast_path(
                    &mut stack,
                    id,
                    block_id,
                    pc,
                    resume_pc,
                    remaining_budget,
                    &functions,
                    *script_function_count,
                    &realm,
                    &mut available,
                    baseline.as_deref_mut(),
                )?
            {
                continue;
            }
            if let Some((block_id, pc, resume_pc, remaining_budget)) = scope_handoff {
                let fast_hit = remaining_budget > 0
                    && baseline
                        .as_deref_mut()
                        .is_some_and(|hook| hook.try_scope_fast_path(block_id, pc, &mut *stack));
                let active = stack.frames[id].as_mut().expect("script frame");
                if fast_hit {
                    stack.budget = remaining_budget - 1;
                    active.baseline_resume = Some(BaselinePendingResume {
                        handoff_pc: pc,
                        resume_pc,
                        kind: BaselineResumeKind::Scope,
                    });
                    outcome = Some(Ok(Exit::BaselineResume { resume: resume_pc }));
                } else {
                    stack.budget = remaining_budget;
                    active.pc = pc;
                    active.baseline_resume = Some(BaselinePendingResume {
                        handoff_pc: pc,
                        resume_pc,
                        kind: BaselineResumeKind::Scope,
                    });
                }
            }
            outcome
        };

        let active = stack.frames[id].as_mut().expect("script frame");
        #[cfg(all(not(feature = "baseline-jit"), feature = "dfg-tier"))]
        let native_result: Option<Result<Exit, Error>> = None;
        #[cfg(feature = "dfg-tier")]
        let native_result = if native_result.is_some() {
            native_result
        } else if active.pc == 0
            && !active.dfg_entry_attempted
            && block
                .warm_up
                .upper_opportunity()
                .is_some_and(|opportunity| opportunity.event != crate::tiering::Event::Loop)
            && let Some(block_id) = active.dfg_eligible()
            && let Some(hook) = dfg.as_deref_mut()
        {
            active.dfg_entry_attempted = true;
            let (locals, arguments) = active.registers.split_at_mut(block.locals);
            match hook.try_execute(
                block_id,
                crate::dfg::DfgEntry::FunctionEntry,
                locals,
                arguments,
                stack.budget,
            ) {
                Some(crate::dfg::DfgExecution::Return {
                    value,
                    remaining_budget,
                }) => {
                    stack.budget = remaining_budget;
                    Some(Ok(Exit::Return(value)))
                }
                Some(crate::dfg::DfgExecution::Exit {
                    pc,
                    remaining_budget,
                    ..
                }) => {
                    stack.budget = remaining_budget;
                    active.pc = pc;
                    None
                }
                Some(crate::dfg::DfgExecution::Threw {
                    pc,
                    value,
                    remaining_budget,
                }) => {
                    stack.budget = remaining_budget;
                    active.pc = pc;
                    Some(Err(Error::Thrown { offset: pc, value }))
                }
                Some(crate::dfg::DfgExecution::BudgetExceeded { pc }) => {
                    Some(Err(Error::BudgetExceeded(pc)))
                }
                Some(crate::dfg::DfgExecution::Unsupported) | None => None,
            }
        } else {
            None
        };

        let pc = active.pc;
        #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
        let result = if let Some(native) = native_result {
            native
        } else {
            #[cfg(feature = "baseline-jit")]
            let stop_at = active.baseline_resume.and_then(|pending| {
                (pending.kind != BaselineResumeKind::Call && pending.handoff_pc == pc)
                    .then_some(pending.resume_pc)
            });
            #[cfg(feature = "baseline-jit")]
            let retained_osr = stop_at.is_none()
                && stack
                    .retained
                    .as_ref()
                    .is_some_and(|cache| cache.can_osr(active));
            #[cfg(feature = "baseline-jit")]
            let enable_loop_osr = retained_osr
                || (stop_at.is_none()
                    && baseline.is_some()
                    && active.baseline_eligible().is_some());
            #[cfg(all(feature = "dfg-tier", feature = "baseline-jit"))]
            let enable_dfg_loop_osr =
                stop_at.is_none() && dfg.is_some() && active.dfg_eligible().is_some();
            #[cfg(all(feature = "dfg-tier", not(feature = "baseline-jit")))]
            let enable_dfg_loop_osr = dfg.is_some() && active.dfg_eligible().is_some();
            let (mut frame, arguments, osr_attempted) = active.frame_with_osr();
            frame.resume(
                &block.code.bytes,
                pc,
                &mut stack.budget,
                &realm,
                arguments,
                super::SourceText {
                    deferred: stack
                        .tasks
                        .modules
                        .as_ref()
                        .map(|m| &m.deferred)
                        .filter(|t| !t.0.is_empty()),
                    text: source,
                    field_site,
                    expression_spans: Some(&block.expression_spans),
                    spread_sites: &block.spread_sites,
                    warm_up: Some(&block.warm_up),
                    tiering_active,
                    arithmetic_profiles: &block.arithmetic_profiles,
                    block_id,
                    #[cfg(feature = "baseline-jit")]
                    enable_loop_osr,
                    #[cfg(feature = "baseline-jit")]
                    force_loop_osr: retained_osr,
                    osr_attempted,
                    #[cfg(feature = "dfg-tier")]
                    enable_dfg_loop_osr,
                    #[cfg(feature = "baseline-jit")]
                    stop_at,
                    #[cfg(feature = "baseline-jit")]
                    profile: tier_profile.as_deref(),
                },
                Some(&mut stack.property_cache),
            )
        };

        #[cfg(not(any(feature = "baseline-jit", feature = "dfg-tier")))]
        let result = {
            let (mut frame, arguments) = active.frame();
            frame.resume(
                &block.code.bytes,
                pc,
                &mut stack.budget,
                &realm,
                arguments,
                super::SourceText {
                    deferred: stack
                        .tasks
                        .modules
                        .as_ref()
                        .map(|m| &m.deferred)
                        .filter(|t| !t.0.is_empty()),
                    text: source,
                    field_site,
                    expression_spans: Some(&block.expression_spans),
                    spread_sites: &block.spread_sites,
                    warm_up: Some(&block.warm_up),
                    tiering_active,
                    arithmetic_profiles: &block.arithmetic_profiles,
                    block_id,
                },
                Some(&mut stack.property_cache),
            )
        };
        if let Err(Error::Thrown { offset, value }) = result {
            stack.raise(&mut available, offset, value)?;
            continue;
        }
        let exit = result?;
        #[cfg(feature = "baseline-jit")]
        let exit = match exit {
            Exit::LoopOsr { offset, resume } => {
                if let Some(cache) = &mut stack.retained {
                    let active = stack.frames[id].as_mut().expect("script frame");
                    if let Some(outcome) =
                        cache.enter_osr(active, offset, &mut stack.budget, &realm)
                    {
                        match outcome {
                            Ok(next) => next,
                            Err(Error::Thrown { offset, value }) => {
                                stack.raise(&mut available, offset, value)?;
                                continue;
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        let active = stack.frames[id].as_mut().expect("script frame");
                        active.pc = resume;
                        continue;
                    }
                } else {
                    let (can_osr, active_global) = {
                        let active = stack.frames[id].as_ref().expect("script frame");
                        (
                            if !active
                                .osr_attempted
                                .contains(&(offset, super::OsrTier::Baseline))
                            {
                                active.baseline_eligible()
                            } else {
                                None
                            },
                            active.global,
                        )
                    };
                    if let Some(block_id) = can_osr
                        && baseline.is_some()
                    {
                        let root_parent = stack
                            .ancestor(block.level)
                            .filter(|link| {
                                stack
                                    .frames
                                    .get(link.frame)
                                    .and_then(|f| f.as_ref())
                                    .is_some_and(|f| {
                                        f.version == link.version && f.global == active_global
                                    })
                            })
                            .map(|link| (link.frame, link.version));
                        let chain_limits = ChainLimits {
                            max_depth: (MAX_CALLS + 1).saturating_sub(stack.live.len()),
                            available_words: *available,
                            root_parent,
                        };
                        let hook = baseline.as_deref_mut().expect("baseline hook");
                        let global_scope_mask = stack.verify_global_scope_mask(
                            hook.math_global_scope_slots(block_id),
                            &realm,
                        );
                        let active = stack.frames[id].as_mut().expect("script frame");
                        active
                            .osr_attempted
                            .push((offset, super::OsrTier::Baseline));
                        let (locals, arguments) = active.registers.split_at_mut(block.locals);
                        if hook.needs_string_methods(block_id) {
                            hook.set_pristine_string_methods(realm.pristine_string_methods());
                        }
                        let execution = match inline_activation::execute(
                            hook,
                            block_id,
                            crate::baseline::EntryKind::OsrLoop(offset),
                            crate::baseline::NativeFrame {
                                locals,
                                arguments,
                                captured: &block.captured,
                                pending: &mut active.baseline_lease,
                            },
                            &realm,
                            stack.budget,
                            chain_limits,
                            global_scope_mask,
                        ) {
                            Ok(execution) => execution,
                            Err(exit) => {
                                stack.restore_inline(exit, functions, available)?;
                                continue;
                            }
                        };
                        match execution {
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::Return {
                                    value,
                                    remaining_budget,
                                },
                            ))) => {
                                stack.budget = remaining_budget;
                                Exit::Return(value)
                            }
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::CallHandoff {
                                    pc,
                                    resume_pc,
                                    remaining_budget,
                                },
                            ))) => {
                                let _ = try_baseline_call_fast_path(
                                    &mut stack,
                                    id,
                                    block_id,
                                    pc,
                                    resume_pc,
                                    remaining_budget,
                                    &functions,
                                    *script_function_count,
                                    &realm,
                                    &mut available,
                                    Some(hook),
                                )?;
                                continue;
                            }
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::PropertyHandoff {
                                    pc,
                                    resume_pc,
                                    remaining_budget,
                                    ..
                                },
                            ))) => {
                                if remaining_budget > 0
                                    && hook.try_property_fast_path(
                                        block_id,
                                        pc,
                                        locals,
                                        arguments,
                                        &block.constants,
                                        &realm,
                                    )?
                                {
                                    stack.budget = remaining_budget - 1;
                                    active.pc = resume_pc;
                                    active.baseline_resume = Some(BaselinePendingResume {
                                        handoff_pc: pc,
                                        resume_pc,
                                        kind: BaselineResumeKind::Property,
                                    });
                                } else {
                                    stack.budget = remaining_budget;
                                    active.pc = pc;
                                    active.baseline_resume = Some(BaselinePendingResume {
                                        handoff_pc: pc,
                                        resume_pc,
                                        kind: BaselineResumeKind::Property,
                                    });
                                }
                                continue;
                            }
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::ScopeHandoff {
                                    pc,
                                    resume_pc,
                                    remaining_budget,
                                    ..
                                },
                            ))) => {
                                let fast_hit = remaining_budget > 0
                                    && hook.try_scope_fast_path(block_id, pc, &mut *stack);
                                let active = stack.frames[id].as_mut().expect("script frame");
                                if fast_hit {
                                    stack.budget = remaining_budget - 1;
                                    active.pc = resume_pc;
                                    active.baseline_resume = Some(BaselinePendingResume {
                                        handoff_pc: pc,
                                        resume_pc,
                                        kind: BaselineResumeKind::Scope,
                                    });
                                } else {
                                    stack.budget = remaining_budget;
                                    active.pc = pc;
                                    active.baseline_resume = Some(BaselinePendingResume {
                                        handoff_pc: pc,
                                        resume_pc,
                                        kind: BaselineResumeKind::Scope,
                                    });
                                }
                                continue;
                            }
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::SlowExit {
                                    pc,
                                    remaining_budget,
                                    ..
                                },
                            ))) => {
                                stack.budget = remaining_budget;
                                active.pc = pc;
                                active.baseline_resume =
                                    hook.slow_resume_offset(block_id, pc).map(|resume_pc| {
                                        BaselinePendingResume {
                                            handoff_pc: pc,
                                            resume_pc,
                                            kind: BaselineResumeKind::Slow,
                                        }
                                    });
                                continue;
                            }
                            Some(Ok(ChainExecution::Direct(
                                crate::baseline::NativeExecution::BudgetExceeded { pc },
                            ))) => {
                                return Err(Error::BudgetExceeded(pc));
                            }
                            Some(Err(
                                crate::baseline::ExecError::TypedWriteBack
                                | crate::baseline::ExecError::ChainTransfer,
                            )) => {
                                return Err(Error::Heap);
                            }
                            Some(Ok(ChainExecution::Transfer {
                                root_call_pc,
                                root_resume_pc,
                                root_dst_local,
                                frames,
                                leaf_exit,
                            })) => {
                                materialize_native_chain(
                                    &mut stack,
                                    id,
                                    root_call_pc,
                                    root_resume_pc,
                                    root_dst_local,
                                    frames,
                                    leaf_exit,
                                    &functions,
                                    *script_function_count,
                                    &realm,
                                    &mut available,
                                    Some(hook),
                                )?;
                                continue;
                            }
                            None | Some(Err(_)) => {
                                #[cfg(feature = "dfg-tier")]
                                {
                                    Exit::LoopOsr { offset, resume }
                                }
                                #[cfg(not(feature = "dfg-tier"))]
                                {
                                    active.pc = resume;
                                    continue;
                                }
                            }
                        }
                    } else {
                        #[cfg(feature = "dfg-tier")]
                        {
                            Exit::LoopOsr { offset, resume }
                        }
                        #[cfg(not(feature = "dfg-tier"))]
                        {
                            stack.frames[id].as_mut().expect("script frame").pc = resume;
                            continue;
                        }
                    }
                }
            }
            other => other,
        };
        #[cfg(feature = "dfg-tier")]
        let active = stack.frames[id].as_mut().expect("script frame");
        #[cfg(feature = "dfg-tier")]
        let exit = match exit {
            Exit::LoopOsr { offset, resume } => {
                if !active
                    .osr_attempted
                    .contains(&(offset, super::OsrTier::Dfg))
                    && block.warm_up.upper_opportunity().is_some()
                    && let Some(block_id) = active.dfg_eligible()
                    && let Some(hook) = dfg.as_deref_mut()
                {
                    active.osr_attempted.push((offset, super::OsrTier::Dfg));
                    let (locals, arguments) = active.registers.split_at_mut(block.locals);
                    match hook.try_execute(
                        block_id,
                        crate::dfg::DfgEntry::OsrLoop {
                            bytecode_offset: offset,
                        },
                        locals,
                        arguments,
                        stack.budget,
                    ) {
                        Some(crate::dfg::DfgExecution::Return {
                            value,
                            remaining_budget,
                        }) => {
                            stack.budget = remaining_budget;
                            Exit::Return(value)
                        }
                        Some(crate::dfg::DfgExecution::Exit {
                            pc,
                            remaining_budget,
                            ..
                        }) => {
                            stack.budget = remaining_budget;
                            active.pc = pc;
                            continue;
                        }
                        Some(crate::dfg::DfgExecution::Threw {
                            pc,
                            value,
                            remaining_budget,
                        }) => {
                            stack.budget = remaining_budget;
                            active.pc = pc;
                            stack.raise(&mut available, pc, value)?;
                            continue;
                        }
                        Some(crate::dfg::DfgExecution::BudgetExceeded { pc }) => {
                            return Err(Error::BudgetExceeded(pc));
                        }
                        Some(crate::dfg::DfgExecution::Unsupported) | None => {
                            active.pc = resume;
                            continue;
                        }
                    }
                } else {
                    let active = stack.frames[id].as_mut().expect("script frame");
                    active.pc = resume;
                    continue;
                }
            }
            other => other,
        };
        let active = stack.frames[id].as_mut().expect("script frame");
        let exit = match exit {
            Exit::Await {
                point,
                resume,
                dst,
                value,
                ..
            } if matches!(block.kind, FunctionKind::Generator { .. })
                && !(block.kind.is_async_generator() && point == super::ASYNC_GENERATOR_AWAIT) =>
            {
                active.pc = resume;
                let iterator = active.generator.clone();
                let result = active.suspend(&realm, id, point, dst, value)?;
                if block.kind.is_async_generator()
                    && let Some(iterator) = iterator
                {
                    stack.pop(&mut available);
                    stack.tasks.complete_request(&realm, iterator, Ok(result))?;
                    continue;
                }
                Exit::Return(result)
            }
            Exit::Return(value) if block.kind.is_async_generator() => {
                let iterator = active.generator.clone().ok_or(Error::Heap)?;
                stack.pop(&mut available);
                stack.tasks.complete_request(
                    &realm,
                    iterator,
                    Ok(realm.iterator_result(value, true)?),
                )?;
                continue;
            }
            Exit::Return(value) if active.generator.is_some() => {
                Exit::Return(realm.iterator_result(value, true)?)
            }
            exit => exit,
        };
        match exit {
            Exit::Deferred { offset, body } => {
                stack.evaluate_deferred(offset, body, &functions, &realm, &mut available)?;
            }
            Exit::Await {
                point: _,
                offset,
                resume,
                dst,
                value,
            } => {
                let promise = if let Some(iterator) = &active.generator {
                    // The queue stays busy while an await owns the frame.
                    iterator
                        .object()?
                        .set_generator_state(GeneratorState::Suspended(id));
                    Word::UNDEFINED.into()
                } else {
                    active.async_promise.clone().ok_or(Error::Unsupported {
                        offset,
                        opcode: "op_yield",
                    })?
                };
                active.pc = resume;
                active.call_site = offset;
                active.dst = Destination::Register(dst);
                // Drop only the dynamic call link. The reaction owns the frame
                // index and its registers stay charged until reclaimed.
                // Builtins entered directly as jobs have no lexical parent.
                let parent = active.parent;
                stack.retired_words += active.words();
                // Direct calls can bypass creation of a function object.
                // Suspension still turns the lexical link into a capture.
                if let Some(parent) = parent {
                    stack.capture(parent);
                }
                let id = stack.live.pop().ok_or(Error::Heap)?;
                stack.tasks.await_value(&realm, id, value, promise)?;
            }
            Exit::Accessor {
                offset,
                resume,
                dst,
                call,
            } => {
                active.pc = resume;
                active.call_site = offset;
                active.dst = dst.map_or(Destination::Discard, Destination::Register);
                stack.accessor(*call, &functions, &realm, &mut available)?;
            }
            Exit::TypedElementPut {
                offset,
                resume,
                base,
                key,
                value,
                strict,
            } => {
                active.pc = resume;
                active.call_site = offset;
                active.dst = Destination::Discard;
                stack.enter_builtin(
                    BuiltinFrame::TypedElementPut,
                    base,
                    None,
                    &[key, value, Word::from_bool(strict).into()],
                    &realm,
                    &mut available,
                )?;
            }
            Exit::Environment {
                offset,
                resume,
                table,
            } => {
                let slots = block.environments.get(table).ok_or(Error::Unsupported {
                    offset,
                    opcode: "op_create_lexical_environment",
                })?;
                active.reenter(slots, &mut available, &mut stack.budget, offset)?;
                active.pc = resume;
            }
            Exit::NewCallback {
                declaration,
                offset,
                resume,
                dst,
                index,
            } => {
                active.pc = resume;
                let parent = functions
                    .get(index)
                    .and_then(|child| child.level.checked_sub(1))
                    .and_then(|level| block.level.checked_sub(level))
                    .filter(|&hops| declaration || hops == 0)
                    .and_then(|hops| stack.ancestor(hops))
                    .ok_or(Error::Unsupported {
                        offset,
                        opcode: if declaration {
                            "op_new_func"
                        } else {
                            "op_new_func_exp"
                        },
                    })?;
                let callback =
                    stack.callback(&realm, index, parent, &functions[index], declaration)?;
                stack.last_mut().unwrap().frame().0.write(dst, callback)?;
            }
            Exit::Return(value) => {
                let mut trace_target = None;
                let value = if let Some(mut work) = active.wasm.take() {
                    let site = Site {
                        offset: 0,
                        text: active.call_text(0, script_source),
                    };
                    match work.advance(value, site) {
                        Ok(WasmStep::Trace(result, holder)) => {
                            trace_target = Some(holder);
                            result
                        }
                        Ok(WasmStep::Done(result)) => {
                            if let Some(task) = realm.wasm_take_deferred() {
                                stack.tasks.defer_wasm(task);
                            }
                            result
                        }
                        Ok(WasmStep::Await(value)) => {
                            let promise = active.async_promise.clone().ok_or(Error::Heap)?;
                            active.global = work.global();
                            active.pc = 0;
                            active.call_site = 0;
                            active.dst = Destination::Wasm;
                            active.wasm = Some(work);
                            // Only the reaction keeps the frame.
                            active.parent = None;
                            stack.retired_words += active.words();
                            let id = stack.live.pop().ok_or(Error::Heap)?;
                            stack.tasks.suspend_wasm(&realm, id, value, promise)?;
                            continue;
                        }
                        Ok(WasmStep::Run(frame, receiver, args)) => {
                            active.global = work.global();
                            active.pc = 0;
                            active.call_site = 0;
                            active.dst = Destination::Wasm;
                            active.wasm = Some(work);
                            stack.enter_builtin(
                                frame,
                                receiver,
                                None,
                                &args,
                                &realm,
                                &mut available,
                            )?;
                            continue;
                        }
                        Err(error) => {
                            let reason = realm.builtin_exception(error)?;
                            active.wasm = Some(work);
                            stack.raise(&mut available, 0, reason)?;
                            continue;
                        }
                    }
                } else {
                    value
                };
                if let Some(chain) = active.deferred_body.take() {
                    stack
                        .tasks
                        .modules
                        .as_mut()
                        .ok_or(Error::Heap)?
                        .finish_inline(&chain, None);
                }
                if let Some(ModulePlan::Graph { bodies, .. }) = block.module_plan.as_deref() {
                    let importing = stack.tasks.installing.take();
                    let (frame, _) = stack.frames[id].as_mut().ok_or(Error::Heap)?.frame();
                    if let Some((key, target)) = importing {
                        let graph = stack.tasks.modules.as_mut().ok_or(Error::Heap)?;
                        graph.install(bodies, &frame, &mut stack.budget)?;
                        if let Some(ordinary) = key.strip_prefix('d') {
                            graph.install_phase(ordinary, &mut stack.budget)?;
                        }
                        stack.pop(&mut available);
                        stack.tasks.request_module(&realm, key, target)?;
                    } else {
                        let mut graph = microtasks::Modules::new(&realm, value, bodies.len())?;
                        graph.install(bodies, &frame, &mut stack.budget)?;
                        stack.pop(&mut available);
                        stack.completion = Some(Ok(stack.tasks.start_modules(&realm, graph)?));
                    }
                    continue;
                }
                // Validate a derived return after all finally clauses. Errors
                // here belong to the caller's construct site, outside any
                // catch in the constructor that just completed.
                let result = if let Some(trap) = active.trap.take() {
                    // Checking the result may need a script's value, which
                    // the check then repeats with.
                    let retry = trap
                        .describes_class_names()
                        .then(|| (trap.clone(), value.clone()));
                    let replay = active.replay.take().filter(|replay| replay.ready);
                    if let Some(replay) = &replay {
                        realm.class_replay.borrow_mut().clone_from(&replay.values);
                    }
                    let finished = trap.finish(value, &mut stack.budget, pc);
                    realm.class_replay.borrow_mut().clear();
                    match finished {
                        Err(Error::Accessor(mut call)) if call.replay.is_some() => {
                            let (trap, value) = retry.ok_or(Error::Heap)?;
                            let mut replay = replay.unwrap_or_default();
                            replay.waiting = call.replay.take();
                            replay.ready = false;
                            // A frame which only returns the trap's result
                            // takes this frame's place until the check ends.
                            stack.pop(&mut available);
                            let depth = stack.live.len();
                            stack.enter_builtin(
                                BuiltinFrame::WasmDrive,
                                Word::UNDEFINED.into(),
                                None,
                                &[value],
                                &realm,
                                &mut available,
                            )?;
                            if stack.live.len() > depth {
                                let child = stack.last_mut().ok_or(Error::Heap)?;
                                child.trap = Some(trap);
                                child.replay = Some(replay);
                                child.dst = Destination::Replay;
                                stack.accessor(*call, &functions, &realm, &mut available)?;
                            }
                            continue;
                        }
                        // A descriptor lookup on a proxy receiver can lead
                        // to a second trap at the same assignment site.
                        Err(Error::Accessor(call)) => {
                            stack.pop(&mut available);
                            if call.proxy.is_none()
                                && call.argument.is_some()
                                && let Some(caller) = stack.last_mut()
                                && let Destination::Register(dst) = caller.dst
                            {
                                caller.dst = Destination::ReflectSet(dst);
                            }
                            stack.accessor(*call, &functions, &realm, &mut available)?;
                            continue;
                        }
                        Err(Error::Property) => Err(realm.property_error()?),
                        Err(Error::Thrown { value, .. }) => Err(value),
                        other => other?,
                    }
                } else if !active.constructing || matches!(value, RuntimeValue::Object(_)) {
                    Ok(value)
                } else if let Some(reg) = block.derived_this {
                    let receiver = active.frame().0.read(reg)?;
                    if !value.as_scalar().is_some_and(Word::is_undefined) {
                        let FunctionKind::ClassConstructor(name) = &block.kind else {
                            unreachable!()
                        };
                        let name = class_suffix(name.as_deref());
                        let message = format!(
                            "Cannot return a non-object type in the constructor of a derived class{name}."
                        );
                        Err(realm.exception("TypeError", RuntimeValue::text(&message))?)
                    } else if matches!(receiver, RuntimeValue::Object(_)) {
                        Ok(receiver)
                    } else {
                        Err(realm.exception(
                            "ReferenceError",
                            RuntimeValue::text(super::UNINITIALIZED_THIS),
                        )?)
                    }
                } else {
                    Ok(active.registers[block.locals + FIRST_ARGUMENT - 1].clone())
                };
                if active.request {
                    let return_charge = active.direct_forward_return;
                    stack.pop(&mut available);
                    if return_charge && result.is_ok() {
                        stack.budget = match stack.budget.checked_sub(1) {
                            Some(rem) => rem,
                            None => {
                                stack.budget = 0;
                                return Err(Error::BudgetExceeded(0));
                            }
                        };
                    }
                    stack.completion = Some(match result {
                        Ok(value) => Ok(value),
                        Err(value) => Err(Error::Thrown { offset: 0, value }),
                    });
                    continue;
                }
                if active.job_callback {
                    let promise = active.async_promise.take();
                    let then = block
                        .async_result_then
                        .map(|slot| active.frame().0.read(slot))
                        .transpose()?;
                    stack.pop(&mut available);
                    match (promise, result, then) {
                        (Some(target), Ok(object), Some(then)) if target != object => {
                            stack.tasks.finish_collection(target, object, then);
                        }
                        (promise, result, _) => stack.tasks.finish_callback(promise, result),
                    }
                    continue;
                }
                stack.pop(&mut available);
                if let Some(holder) = trace_target {
                    stack.capture_trace(&[holder], error_trace::Capture::Wasm, pc)?;
                }
                let value = match result {
                    Ok(value) => value,
                    Err(value) => {
                        let offset = stack
                            .last_mut()
                            .expect("construct or trap caller")
                            .call_site;
                        stack.raise(&mut available, offset, value)?;
                        continue;
                    }
                };
                let Some(caller) = stack.last_mut() else {
                    stack.completion = Some(Ok(value));
                    continue;
                };
                realm.enter_global(caller.global);
                // A `prototype` read for construction can refuse with a
                // revoked newTarget Proxy, which the caller can catch.
                let offset = caller.call_site;
                match caller.receive(value, &realm) {
                    Err(Error::Property) => {
                        let value = realm.property_error()?;
                        stack.raise(&mut available, offset, value)?;
                    }
                    received => received?,
                }
            }
            Exit::Scope {
                offset,
                resume,
                hops,
                slot,
                local,
                store,
            } => {
                active.pc = resume;
                let owner =
                    stack
                        .ancestor(hops)
                        .filter(|_| hops > 0)
                        .ok_or(Error::Unsupported {
                            offset,
                            opcode: if store {
                                "op_put_to_scope"
                            } else {
                                "op_get_from_scope"
                            },
                        })?;
                let current = *stack.live.last().unwrap();
                if store {
                    let value = stack.frame(current).frame().0.read(local)?;
                    *stack
                        .frame(owner.frame)
                        .captured_slot(owner.version, slot)? = value;
                } else {
                    let value = stack
                        .frame(owner.frame)
                        .captured_slot(owner.version, slot)?
                        .clone();
                    stack.frame(current).frame().0.write(local, value)?;
                }
            }
            Exit::Conversion {
                frame,
                offset,
                resume,
                dst,
                branch,
                also,
                operands,
            } => {
                active.pc = resume;
                active.dst = match (branch, also) {
                    (Some((target, when)), _) => Destination::Branch { target, when },
                    (None, Some(also)) => Destination::Both { dst, also },
                    (None, None) => Destination::Register(dst),
                };
                active.call_site = offset;
                stack.enter_builtin(
                    frame,
                    Word::UNDEFINED.into(),
                    None,
                    &operands,
                    &realm,
                    &mut available,
                )?;
            }
            Exit::InstanceCheck {
                offset,
                resume,
                dst,
                constructor,
                value,
            } => {
                active.pc = resume;
                active.dst = Destination::Register(dst);
                active.call_site = offset;
                stack.enter_builtin(
                    BuiltinFrame::InstanceOf { ordinary: false },
                    constructor,
                    None,
                    &[value],
                    &realm,
                    &mut available,
                )?;
            }
            Exit::Call {
                offset,
                resume,
                dst,
                callee,
                kind,
                receiver,
                args,
            } => {
                let construct = kind != CallKind::Call;
                let unsupported = Error::Unsupported {
                    offset,
                    opcode: kind.opcode(),
                };
                let Some(&(reg, target)) = block.calls.get(&offset) else {
                    return Err(unsupported);
                };
                if reg != callee || (construct && !matches!(target, Callee::Register(_))) {
                    return Err(unsupported);
                }
                if let Callee::Host(host) = target
                    && let Some(graph) = &stack.tasks.modules
                    && !graph.deferred.0.is_empty()
                    && let Some(body) = host.deferred_observation(&graph.deferred, &args)
                {
                    stack.evaluate_deferred(offset, body, &functions, &realm, &mut available)?;
                    continue;
                }
                let requested = match target {
                    Callee::Host(host) => host.collection_scope(),
                    _ => None,
                };
                // Buffer storage is running short: a collection cannot free
                // what only an unreachable closure scope holds.
                let due = requested.is_none()
                    && realm.scopes_due()
                    && stack.frames.len() > stack.live.len() + stack.free.len();
                if let Some(scope) = requested.or(due.then_some(crate::heap::CollectionScope::Full))
                {
                    // GC sees the heap's counted roots. Release expired
                    // scratch registers and unreachable lexical frames first.
                    for &live in &stack.live {
                        let frame = stack.frames[live].as_mut().ok_or(Error::Heap)?;
                        let code = frame.block.clone();
                        let pc = if live == id { offset } else { frame.call_site };
                        for (end, range) in &code.dead_temporaries {
                            if *end > pc {
                                break;
                            }
                            frame.clear_uncaptured(range.clone());
                        }
                    }
                    // Revisit even previously retained closures. Their
                    // last external edge may have been removed since GC.
                    if scope == crate::heap::CollectionScope::Full
                        && stack.frames.len() > stack.live.len() + stack.free.len()
                    {
                        stack.reclaim_with(
                            &realm,
                            &mut available,
                            None,
                            ClosureTrace::new(&realm),
                        )?;
                    }
                }
                if let Callee::Host(builtin) = target
                    && builtin.jsc_stack()
                {
                    {
                        let active = stack.frame(id);
                        active.pc = resume;
                        active.call_site = offset;
                    }
                    let trace = stack.format_jsc_stack(offset)?;
                    let result = host(
                        print,
                        &[RuntimeValue::text(&trace)],
                        Runtime::new(&realm),
                        source,
                    );
                    match result {
                        Ok(_) => stack
                            .frame(id)
                            .frame()
                            .0
                            .write(dst, Word::UNDEFINED.into())?,
                        Err(error) => {
                            let value = realm.builtin_exception(error)?;
                            stack.raise(&mut available, offset, value)?;
                        }
                    }
                    continue;
                }
                let active = stack.frames[id].as_mut().ok_or(Error::Heap)?;
                active.pc = resume;
                if let Callee::ModuleJson = target {
                    // A static graph can run repeatedly. Charge before
                    // materializing its JSON values on every execution.
                    let units = args
                        .first()
                        .and_then(RuntimeValue::string_len)
                        .ok_or(Error::Heap)?;
                    stack.budget = stack
                        .budget
                        .checked_sub(units)
                        .ok_or(Error::BudgetExceeded(offset))?;
                    let value = Runtime::new(&realm).json_method(
                        super::JsonMethod::Parse,
                        &args,
                        Site { offset, text: &[] },
                    )?;
                    active.frame().0.write(dst, value)?;
                    continue;
                }
                if let Callee::CheckSourceSyntax(goal) = target {
                    let input = args.first().ok_or(Error::Heap)?;
                    match dynamic::check_source_syntax(
                        goal,
                        input,
                        Runtime::new(&realm),
                        offset,
                        &mut stack.budget,
                    ) {
                        Ok(value) => active.frame().0.write(dst, value)?,
                        Err(Error::Thrown { value, .. }) => {
                            stack.raise(&mut available, offset, value)?
                        }
                        Err(error) => return Err(error),
                    }
                    continue;
                }
                if let Callee::RunStringGlobal = target {
                    // The converter has one formal. Surplus arguments remain
                    // rooted in its frame across conversion and collection.
                    let extra = &active.registers[block.locals + FIRST_ARGUMENT + 1..];
                    let global = realm.run_string_global(extra, &mut stack.budget, offset)?;
                    active.frame().0.write(dst, global)?;
                    continue;
                }
                if let Callee::Template(index) = target {
                    let site = block.templates.get(index).ok_or(Error::Heap)?;
                    let value = templates.get(&realm, site, &mut stack.budget, offset)?;
                    active.frame().0.write(dst, value)?;
                    continue;
                }
                if let Callee::CaptureStack { explicit } = target {
                    let kind = if explicit {
                        error_trace::Capture::Explicit
                    } else {
                        error_trace::Capture::Constructor
                    };
                    match stack.capture_trace(&args, kind, offset) {
                        Ok(()) => stack
                            .frame(id)
                            .frame()
                            .0
                            .write(dst, Word::UNDEFINED.into())?,
                        Err(error) => {
                            stack.raise(&mut available, offset, realm.builtin_exception(error)?)?
                        }
                    }
                    continue;
                }
                if let Callee::Import { rejected, deferred } = target {
                    let promise =
                        stack
                            .tasks
                            .import(&realm, args, rejected, deferred, &mut stack.budget)?;
                    stack.frame(id).frame().0.write(dst, promise)?;
                    continue;
                }
                let mut receiver = receiver;
                let mut args = args;
                let mut bound = false;
                // The proxy that was called, for the frames it lists.
                let mut called_proxy = None;
                let function = if let Callee::Register(reg) = target {
                    let mut function = active.frame().0.read(reg)?;
                    loop {
                        // Resolve a callable proxy before deciding how to dispatch
                        // its target. Host constructors and builtins need their own
                        // frame even when reached through traps.
                        if let RuntimeValue::Object(proxy) = &function
                            && proxy.proxy_callable(construct)
                        {
                            match proxy.proxy_call(
                                construct,
                                &receiver,
                                &args,
                                &mut stack.budget,
                                offset,
                            ) {
                                Ok(target) => {
                                    called_proxy.get_or_insert_with(|| function.clone());
                                    function = RuntimeValue::Object(target);
                                }
                                Err(Error::Accessor(call)) => {
                                    active.call_site = offset;
                                    active.dst = Destination::Register(dst);
                                    stack.accessor(*call, &functions, &realm, &mut available)?;
                                    continue 'vm;
                                }
                                Err(Error::Property) => {
                                    let value = realm.property_error()?;
                                    stack.raise(&mut available, offset, value)?;
                                    continue 'vm;
                                }
                                Err(error) => return Err(error),
                            }
                        }
                        let is_bound = function.object().is_ok_and(|o| o.is_bound());
                        bound |= is_bound;
                        if is_bound {
                            if construct && !function.object()?.bound_constructor() {
                                let value = realm.not_constructor(
                                    &function,
                                    block
                                        .expression_spans
                                        .get(&offset)
                                        .and_then(|&(a, b)| source.get(a..b))
                                        .unwrap_or_default(),
                                    kind == CallKind::SuperConstruct,
                                )?;
                                stack.raise(&mut available, offset, value)?;
                                continue 'vm;
                            }
                            let expanded = realm.expand_bound(
                                &mut function,
                                &mut receiver,
                                &mut args,
                                construct,
                                &mut stack.budget,
                                offset,
                            );
                            if matches!(expanded, Err(Error::StackOverflow)) {
                                let value = realm.exception(
                                    "RangeError",
                                    RuntimeValue::text("Maximum call stack size exceeded."),
                                )?;
                                stack.raise(&mut available, offset, value)?;
                                continue 'vm;
                            }
                            expanded?;
                        }
                        if let Ok(object) = function.object()
                            && let Some(owner) = realm.intrinsic_global(object)
                        {
                            realm.enter_global(owner);
                        }
                        if !construct
                            && function.object().ok().and_then(|o| o.host_constructor())
                                == Some(HostConstructor::Builtin(BuiltinFrame::FunctionCall))
                            && receiver
                                .object()
                                .is_ok_and(|o| !o.is_proxy() && o.is_callback())
                        {
                            stack.budget = stack
                                .budget
                                .checked_sub(1)
                                .ok_or(Error::BudgetExceeded(offset))?;
                            realm.enter_global(active.global);
                            function = receiver;
                            receiver = if args.is_empty() {
                                Word::UNDEFINED.into()
                            } else {
                                args.remove(0)
                            };
                            bound = true;
                            continue;
                        }
                        if let Some(method) =
                            function.object().ok().and_then(|o| o.promise_function())
                        {
                            if !construct {
                                match method {
                                    crate::objects::promise::Function::Resolve => {
                                        if let Some(result) =
                                            realm.try_fast_promise_resolve(&receiver, &args)?
                                        {
                                            realm.enter_global(active.global);
                                            active.dst = Destination::Register(dst);
                                            active.receive(result, &realm)?;
                                            continue 'vm;
                                        }
                                    }
                                    crate::objects::promise::Function::Reject => {
                                        if let Some(target) =
                                            realm.try_fast_promise_reject(&receiver, &args)?
                                        {
                                            if let Some(tracker) = &mut stack.tasks.tracker {
                                                tracker.reject(&target)?;
                                            }
                                            realm.enter_global(active.global);
                                            active.dst = Destination::Register(dst);
                                            active.receive(target, &realm)?;
                                            continue 'vm;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if matches!(method, crate::objects::promise::Function::Drain) {
                                active.native_call = Some("drainMicrotasks");
                            }
                            active.call_site = offset;
                            active.dst = Destination::Register(dst);
                            stack.tasks.start(function, receiver, args, construct);
                            continue 'vm;
                        }
                        break;
                    }
                    Some(function)
                } else {
                    None
                };
                let object = function.as_ref().and_then(|value| value.object().ok());
                let host_constructor = object.and_then(|o| o.host_constructor());
                active.native_call = match target {
                    Callee::Host(host) => host.native_frame(),
                    _ if construct
                        && matches!(
                            object.and_then(|o| o.collection_function()),
                            Some((
                                _,
                                super::object::CollectionFunction::Symbol(
                                    super::SymbolMethod::Create
                                )
                            ))
                        ) =>
                    {
                        Some("Symbol")
                    }
                    _ => host_constructor.and_then(HostConstructor::native_frame),
                };
                let builtin = if let Callee::Array(method) = target {
                    Some(BuiltinFrame::Array(method))
                } else if let Callee::Host(host) = target
                    && !construct
                    && host.prints()
                {
                    // A typed array with a hook for its string form converts in a
                    // frame of the script, which then prints the converted arguments.
                    BuiltinFrame::print(&args)?
                } else if construct && host_constructor == Some(HostConstructor::Iterator) {
                    Some(BuiltinFrame::Iterator(super::IteratorBuiltin::Construct))
                } else if construct
                    && let Some(HostConstructor::Collection(kind)) = host_constructor
                {
                    Some(BuiltinFrame::Collection(kind))
                } else if construct
                    && host_constructor == Some(HostConstructor::Array)
                    && receiver.object().is_ok_and(|o| o.is_proxy())
                {
                    Some(BuiltinFrame::Array(ArrayBuiltin::Construct))
                } else {
                    object.and_then(|o| {
                        BuiltinFrame::for_call(o, &args, construct.then_some(&receiver))
                    })
                };
                if let Some(method) = builtin {
                    if !construct
                        && let Some(result) = super::string_fast_path::try_string_method_call(
                            method, &receiver, &args,
                        )?
                    {
                        active.frame().0.write(dst, result)?;
                        continue;
                    }
                    if !construct {
                        let text = active.call_text(offset, script_source);
                        match Runtime::new(&realm).try_direct_builtin_call(
                            method,
                            &receiver,
                            &args,
                            &mut stack.budget,
                            Site { offset, text },
                        ) {
                            Ok(Some(result)) => {
                                active.frame().0.write(dst, result)?;
                                continue;
                            }
                            Ok(None) => {}
                            // A script has to run, which needs the frame.
                            Err(Error::Accessor(call)) if call.replay.is_some() => {}
                            Err(Error::Thrown { offset, value }) => {
                                stack.raise(&mut available, offset, value)?;
                                continue;
                            }
                            Err(error @ Error::BudgetExceeded(_)) => return Err(error),
                            Err(error) => {
                                stack.raise(
                                    &mut available,
                                    offset,
                                    realm.builtin_exception(error)?,
                                )?;
                                continue;
                            }
                        }
                    }
                    active.call_site = offset;
                    active.dst = Destination::Register(dst);
                    stack.enter_builtin(
                        method,
                        receiver,
                        function,
                        &args,
                        &realm,
                        &mut available,
                    )?;
                    continue;
                }
                // An embedder's function answers after the loop has stopped,
                // through this frame like the return of a script callee.
                if let Some(HostConstructor::Embedded {
                    id, constructor, ..
                }) = host_constructor
                {
                    if construct && !constructor {
                        let value = realm.not_constructor(
                            function.as_ref().ok_or(Error::Heap)?,
                            block
                                .expression_spans
                                .get(&offset)
                                .and_then(|&(a, b)| source.get(a..b))
                                .unwrap_or_default(),
                            kind == CallKind::SuperConstruct,
                        )?;
                        stack.raise(&mut available, offset, value)?;
                        continue;
                    }
                    // A C constructor object is not a function.
                    if !construct
                        && let Some(value) = function.as_ref()
                        && value.object().is_ok_and(|o| o.is_uncallable_embedded())
                    {
                        let text = block
                            .expression_spans
                            .get(&offset)
                            .and_then(|&(start, end)| source.get(start..end))
                            .unwrap_or_default();
                        let value =
                            realm.call_error(value, super::object::Site { offset, text })?;
                        stack.raise(&mut available, offset, value)?;
                        continue;
                    }
                    // A typed function whose guard holds runs here, in place.
                    if !construct {
                        match realm.direct_call(id, &receiver, &args)? {
                            Direct::Value(value) => {
                                active.frame().0.write(dst, value)?;
                                continue;
                            }
                            Direct::Thrown(value) => {
                                stack.raise(&mut available, offset, value)?;
                                continue;
                            }
                            Direct::Generic => {}
                        }
                    }
                    active.call_site = offset;
                    active.dst = Destination::Register(dst);
                    let function = function.ok_or(Error::Heap)?;
                    stack.tasks.push_host_roots(
                        called_proxy.take().unwrap_or_else(|| function.clone()),
                        receiver.clone(),
                        &args,
                    );
                    active.native_call = Some(EMBEDDED_CALL);
                    stack.yielded = Some(HostCall {
                        id,
                        function,
                        receiver,
                        args,
                        construct,
                    });
                    continue;
                }
                let request = match host_constructor {
                    Some(HostConstructor::Load) if !construct => {
                        if !args.first().is_some_and(RuntimeValue::is_string_like) {
                            active.call_site = offset;
                            active.dst = Destination::Register(dst);
                            stack.enter_builtin(
                                BuiltinFrame::LoadArguments,
                                receiver,
                                function,
                                &args,
                                &realm,
                                &mut available,
                            )?;
                            continue;
                        }
                        let caller = active.caller_file(offset);
                        let request = dynamic::Request {
                            loader: loader.ok_or(Error::Heap)?,
                            caller: caller.as_deref().unwrap_or(source_url),
                            args: &args,
                            depth: stack.load_depth,
                        };
                        match dynamic.read(request, Runtime::new(&realm), offset, &mut stack.budget)
                        {
                            Ok((file, text)) => Some((dynamic::Input::Load(file, text), None)),
                            Err(Error::Thrown { value, .. }) => {
                                stack.raise(&mut available, offset, value)?;
                                continue;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Some(HostConstructor::Eval) if !construct => {
                        let Some(input) = args.first().filter(|v| v.string_len().is_some()) else {
                            active.frame().0.write(
                                dst,
                                args.into_iter()
                                    .next()
                                    .unwrap_or_else(|| Word::UNDEFINED.into()),
                            )?;
                            continue;
                        };
                        let direct = if !bound && realm.current_global() == active.global {
                            block.eval_sites.get(&offset)
                        } else {
                            None
                        };
                        Some((dynamic::Input::Eval(input), direct))
                    }
                    Some(HostConstructor::EvalScript) if !construct => {
                        let Some(input) = args.first() else {
                            active.frame().0.write(dst, Word::UNDEFINED.into())?;
                            continue;
                        };
                        // runString uses the hidden script evaluator. Hide
                        // that forwarding call from the user-facing trace.
                        if active.registers[block.locals + CALLEE]
                            .object()
                            .ok()
                            .and_then(|o| o.host_constructor())
                            == Some(HostConstructor::Builtin(BuiltinFrame::RunString))
                        {
                            active.native_call = None;
                        }
                        Some((dynamic::Input::Script(input), None))
                    }
                    Some(kind) if let Some(prefix) = kind.dynamic_function_prefix() => {
                        if args
                            .iter()
                            .any(|arg| matches!(arg, RuntimeValue::Object(_)))
                        {
                            // Coerce the complete argument list in a shared builtin frame.
                            // Its receiver carries new.target, even across nested calls.
                            let target = if construct {
                                receiver
                            } else {
                                function.clone().ok_or(Error::Heap)?
                            };
                            active.call_site = offset;
                            active.dst = Destination::Register(dst);
                            stack.enter_builtin(
                                BuiltinFrame::FunctionArguments,
                                target,
                                function,
                                &args,
                                &realm,
                                &mut available,
                            )?;
                            continue;
                        }
                        // The builtin forwards strings to its own callee. The
                        // original caller already records this native frame.
                        if active.builtin_origin.is_some()
                            && function.as_ref() == Some(&active.registers[block.locals + CALLEE])
                        {
                            active.native_call = None;
                        }
                        Some((
                            dynamic::Input::Function {
                                args: &args,
                                prefix,
                            },
                            None,
                        ))
                    }
                    _ => None,
                };
                if let Some((input, direct)) = request {
                    // Script-goal evaluation shares the global lexical
                    // environment, never the caller's frame scopes.
                    let script = matches!(&input, dynamic::Input::Script(_));
                    let compiler = direct.or(if script {
                        main.shell_eval.as_ref()
                    } else if realm.current_global() == 0 {
                        main.global_eval.as_ref()
                    } else {
                        main.shell_eval.as_ref()
                    });
                    let code = match dynamic.compile(
                        compiler,
                        (input, active.caller_file(offset)),
                        &mut functions,
                        Runtime::new(&realm),
                        offset,
                        &mut stack.budget,
                    ) {
                        Ok(code) => code,
                        Err(Error::Thrown { value, .. }) => {
                            stack.raise(&mut available, offset, value)?;
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    active.call_site = offset;
                    active.dst = Destination::Register(dst);
                    // Builtin forwarding frames do not have a script lexical
                    // level. Indirect eval and dynamic functions always use
                    // the global environment, independent of call depth.
                    let parent = if direct.is_none() && main.global_eval.is_some() {
                        Link {
                            frame: 0,
                            version: stack.frame(0).version,
                        }
                    } else {
                        let hops = if direct.is_some() { 0 } else { block.level };
                        stack.ancestor(hops).ok_or(Error::Heap)?
                    };
                    if let Some(mut child) =
                        stack.activate(code, &[], parent, None, &realm, &mut available)?
                    {
                        if construct && function.as_ref() != Some(&receiver) {
                            child.registers[child.block.locals + NEW_TARGET] = receiver;
                        }
                        stack.push(child);
                    }
                    continue;
                }
                // Exported WebAssembly functions run here like builtins.
                let wasm = match target {
                    Callee::Register(_) if !construct => {
                        let value = function.as_ref().ok_or(Error::Heap)?;
                        value
                            .object()
                            .ok()
                            .filter(|object| object.is_wasm_function())
                            .cloned()
                    }
                    _ => None,
                };
                if let Some(function) = wasm {
                    active.call_site = offset;
                    active.dst = Destination::Register(dst);
                    let work = match WasmWork::new(&realm, &function, args) {
                        Ok(work) => work,
                        Err(Error::StackOverflow) => {
                            let value = realm.exception(
                                "RangeError",
                                RuntimeValue::text("Maximum call stack size exceeded."),
                            )?;
                            stack.raise(&mut available, offset, value)?;
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    stack.enter_wasm(work, &realm, &mut available)?;
                    continue;
                }
                // A host operation which paused for a script's value runs
                // again with what the script has returned so far.
                let replay = active
                    .replay
                    .take()
                    .filter(|replay| replay.ready && replay.offset == offset);
                if let Some(replay) = &replay {
                    realm.class_replay.borrow_mut().clone_from(&replay.values);
                }
                let hosted = match target {
                    Callee::Host(builtin) if builtin.caller_source_origin() => {
                        let origin = active.caller_file(offset);
                        let url = origin.as_deref().unwrap_or(source_url);
                        Some(Ok(source_origin_value(url)))
                    }
                    Callee::Host(builtin)
                        if let Some((key, check_lexical, typeof_)) = builtin.read_global() =>
                    {
                        let name = active
                            .block
                            .constants
                            .get(key as usize)
                            .cloned()
                            .ok_or(Error::Heap)?;
                        let text = active.call_text(offset, script_source);
                        match Runtime::new(&realm).try_read_global(
                            &name,
                            check_lexical,
                            typeof_,
                            Site { offset, text },
                        ) {
                            Ok(Some(value)) => Some(Ok(value)),
                            Ok(None) => {
                                active.call_site = offset;
                                active.dst = Destination::Register(dst);
                                stack.enter_builtin(
                                    BuiltinFrame::GlobalRead(typeof_),
                                    Word::UNDEFINED.into(),
                                    None,
                                    &[name],
                                    &realm,
                                    &mut available,
                                )?;
                                continue;
                            }
                            Err(error) => Some(Err(error)),
                        }
                    }
                    Callee::Host(builtin) => {
                        let (builtin, source) = if let Some((caller, pc)) = &active.builtin_origin
                            && let Some(span) = caller.expression_spans.get(pc)
                        {
                            (builtin.at_call_site(*span), caller.source(script_source))
                        } else {
                            (builtin, source)
                        };
                        Some(host(builtin, &args, Runtime::new(&realm), source))
                    }
                    Callee::Register(_) if host_constructor.is_some() => {
                        let text = active.call_text(offset, script_source);
                        let builtin = host_constructor.ok_or(Error::Heap)?;
                        Some(
                            if builtin == HostConstructor::CreateGlobalObject && !construct {
                                realm.create_global(&mut stack.budget, offset)
                            } else if builtin == HostConstructor::CreateRealm && !construct {
                                realm.create_realm(&mut stack.budget, offset)
                            } else {
                                builtin.invoke(
                                    Runtime::new(&realm),
                                    function.as_ref().ok_or(Error::Heap)?,
                                    &receiver,
                                    &args,
                                    kind,
                                    Site { offset, text },
                                )
                            },
                        )
                    }
                    _ => None,
                };
                // A call of `WebAssembly.compile` or `instantiate` leaves its
                // task for the event loop. Take it before anything else can
                // fail, so that a failure drops it.
                let deferred = match target {
                    Callee::Host(_) => realm.wasm_take_deferred(),
                    // The same call, made through the function object.
                    Callee::Register(_)
                        if matches!(host_constructor, Some(HostConstructor::Wasm(_))) =>
                    {
                        realm.wasm_take_deferred()
                    }
                    _ => None,
                };
                realm.class_replay.borrow_mut().clear();
                let wait = if matches!(target, Callee::Host(_)) {
                    realm.pending_wait.take()
                } else {
                    None
                };
                let work = realm.take_wasm_work();
                match (hosted, target) {
                    (Some(result), _) => {
                        match result {
                            Ok(value) => {
                                if let Some(work) = work {
                                    active.call_site = offset;
                                    active.dst = Destination::Register(dst);
                                    stack.enter_wasm(work, &realm, &mut available)?;
                                    continue;
                                }
                                active.frame().0.write(dst, value)?;
                                if let Some(wait) = wait {
                                    stack.tasks.defer_wait(wait, offset)?;
                                }
                                if let Some(task) = deferred {
                                    stack.tasks.defer_wasm(task);
                                }
                            }
                            Err(Error::Accessor(mut call)) if call.replay.is_some() => {
                                let mut replay = replay.unwrap_or_else(|| {
                                    Box::new(Replay {
                                        offset,
                                        values: Vec::new(),
                                        waiting: None,
                                        ready: false,
                                    })
                                });
                                replay.waiting = call.replay.take();
                                replay.ready = false;
                                active.replay = Some(replay);
                                active.pc = offset;
                                active.call_site = offset;
                                active.dst = Destination::Replay;
                                stack.accessor(*call, &functions, &realm, &mut available)?;
                            }
                            Err(Error::Accessor(call)) if call.reflect => {
                                active.call_site = offset;
                                active.dst = if call.argument.is_some() && call.proxy.is_none() {
                                    Destination::ReflectSet(dst)
                                } else {
                                    Destination::Register(dst)
                                };
                                stack.accessor(*call, &functions, &realm, &mut available)?;
                            }
                            Err(Error::Accessor(_)) => return Err(unsupported),
                            // A builtin's exception is thrown from its call
                            // instruction and may be caught by a handler.
                            Err(Error::Thrown { offset, value }) => {
                                stack.raise(&mut available, offset, value)?;
                            }
                            Err(Error::StackOverflow) => {
                                let value = realm.exception(
                                    "RangeError",
                                    RuntimeValue::text("Maximum call stack size exceeded."),
                                )?;
                                if unwind(&mut stack, &mut available, offset, value)?.is_some() {
                                    return Err(Error::StackOverflow);
                                }
                            }
                            Err(error) => stack.raise(
                                &mut available,
                                offset,
                                realm.builtin_exception(error)?,
                            )?,
                        }
                    }
                    (None, Callee::Function(_) | Callee::Register(_)) => {
                        active.dst = Destination::Register(dst);
                        active.call_site = offset;
                        let (index, parent, identity) = match target {
                            Callee::Function(index) => {
                                let callee =
                                    functions.get(index).ok_or_else(|| unsupported.clone())?;
                                let parent = callee
                                    .level
                                    .checked_sub(1)
                                    .and_then(|level| block.level.checked_sub(level))
                                    .and_then(|hops| stack.ancestor(hops))
                                    .ok_or_else(|| unsupported.clone())?;
                                let info = callee.function_info.as_ref();
                                let identity =
                                    if matches!(callee.kind, FunctionKind::Generator { .. })
                                        || info.is_some_and(|info| info.needs_callee)
                                    {
                                        Some(stack.callback(
                                            &realm,
                                            index,
                                            parent,
                                            callee,
                                            // Immediately invoked anonymous expressions are fresh.
                                            info.is_some_and(|info| info.name.is_some()),
                                        )?)
                                    } else {
                                        None
                                    };
                                (index, parent, identity)
                            }
                            Callee::Register(_) => {
                                let mut value = function.ok_or(Error::Heap)?;
                                if let RuntimeValue::Object(obj) = &value
                                    && obj.proxy_callable(construct)
                                {
                                    match obj.proxy_call(
                                        construct,
                                        &receiver,
                                        &args,
                                        &mut stack.budget,
                                        offset,
                                    ) {
                                        Ok(target) => value = RuntimeValue::Object(target),
                                        Err(Error::Accessor(call)) => {
                                            stack.accessor(
                                                *call,
                                                &functions,
                                                &realm,
                                                &mut available,
                                            )?;
                                            continue;
                                        }
                                        Err(Error::Property) => {
                                            let value = realm.property_error()?;
                                            stack.raise(&mut available, offset, value)?;
                                            continue;
                                        }
                                        Err(error) => return Err(error),
                                    }
                                }
                                if !construct
                                    && let RuntimeValue::Object(obj) = &value
                                    && let Some(method) = obj.generator_method()
                                {
                                    stack.resume_generator(
                                        method,
                                        receiver,
                                        args.first()
                                            .cloned()
                                            .unwrap_or_else(|| Word::UNDEFINED.into()),
                                        &realm,
                                        &mut available,
                                    )?;
                                    continue;
                                }
                                if !construct
                                    && let RuntimeValue::Object(obj) = &value
                                    && obj.is_revoker()
                                {
                                    obj.revoke()?;
                                    active.frame().0.write(dst, Word::UNDEFINED.into())?;
                                    continue;
                                }
                                if !construct
                                    && let Some(method) = value
                                        .object()
                                        .ok()
                                        .and_then(|obj| obj.collection_function())
                                {
                                    let typed_frame =
                                        if typed_set_array_like(method, &receiver, &args) {
                                            Some(BuiltinFrame::TypedSetArrayLike)
                                        } else if typed_set_typed_offset(method, &receiver, &args) {
                                            Some(BuiltinFrame::TypedSetTypedOffset)
                                        } else if typed_fill_observable(method, &receiver, &args) {
                                            Some(BuiltinFrame::TypedFillObservable)
                                        } else if typed_copy_within_observable(
                                            method, &receiver, &args,
                                        ) {
                                            Some(BuiltinFrame::TypedCopyWithinObservable)
                                        } else if let Some(frame) =
                                            data_view_observable(method, &receiver, &args)
                                        {
                                            Some(frame)
                                        } else if array_next_observable(method, &receiver) {
                                            Some(BuiltinFrame::ArrayNextObservable)
                                        } else if typed_at_observable(method, &receiver, &args) {
                                            Some(BuiltinFrame::TypedAtObservable)
                                        } else if typed_includes_observable(
                                            method, &receiver, &args,
                                        ) {
                                            Some(BuiltinFrame::TypedIncludesObservable)
                                        } else if typed_index_of_observable(
                                            method, &receiver, &args,
                                        ) {
                                            Some(BuiltinFrame::TypedIndexOfObservable)
                                        } else if typed_last_index_of_observable(
                                            method, &receiver, &args,
                                        ) {
                                            Some(BuiltinFrame::TypedLastIndexOfObservable)
                                        } else if typed_with_observable(method, &receiver, &args) {
                                            Some(BuiltinFrame::TypedWithObservable)
                                        } else {
                                            None
                                        };
                                    if let Some(frame) = typed_frame {
                                        active.pc = resume;
                                        active.call_site = offset;
                                        active.dst = Destination::Register(dst);
                                        stack.enter_builtin(
                                            frame,
                                            receiver,
                                            None,
                                            &args,
                                            &realm,
                                            &mut available,
                                        )?;
                                        continue;
                                    }
                                    let (origin, pc) = active.call_origin(offset);
                                    let text = origin.expression_text(pc, script_source);
                                    match Runtime::new(&realm).call_collection_function(
                                        method,
                                        &receiver,
                                        &args,
                                        Site { offset, text },
                                        || stack.reflected_caller(&receiver, &realm),
                                    ) {
                                        Ok(result) => {
                                            stack.frame(id).frame().0.write(dst, result)?
                                        }
                                        Err(error) => stack.raise(
                                            &mut available,
                                            offset,
                                            realm.builtin_exception(error)?,
                                        )?,
                                    }
                                    continue;
                                }
                                let Some(info) = value
                                    .object()
                                    .ok()
                                    .and_then(|obj| obj.callback_info())
                                    .filter(|info| !construct || info.constructible)
                                else {
                                    let value = if construct {
                                        realm.not_constructor(
                                            &value,
                                            active.call_text(offset, script_source),
                                            kind == CallKind::SuperConstruct,
                                        )?
                                    } else {
                                        if value.as_scalar().is_some_and(Word::is_undefined)
                                            && let Some(&key_reg) = block.method_keys.get(&offset)
                                            && let Ok(key_val) = active.frame().0.read(key_reg)
                                            && B::missing_intrinsic(&receiver, &key_val)
                                        {
                                            return Err(Error::Unsupported {
                                                offset,
                                                opcode: "op_call",
                                            });
                                        }
                                        // Iterator steps and other internal calls do
                                        // not have a source expression of their own.
                                        // The surrounding builtin is not the callee.
                                        let text = block
                                            .expression_spans
                                            .get(&offset)
                                            .and_then(|&(start, end)| source.get(start..end))
                                            .unwrap_or_default();
                                        realm.call_error(
                                            &value,
                                            super::object::Site { offset, text },
                                        )?
                                    };
                                    stack.raise(&mut available, offset, value)?;
                                    continue;
                                };
                                (info.index, info.parent, Some(value))
                            }
                            Callee::Array(_)
                            | Callee::CaptureStack { .. }
                            | Callee::ModuleJson
                            | Callee::CheckSourceSyntax(_)
                            | Callee::RunStringGlobal
                            | Callee::Template(_)
                            | Callee::Import { .. }
                            | Callee::Host(_) => {
                                unreachable!()
                            }
                        };
                        let callee = functions.get(index).ok_or(unsupported)?;
                        realm.enter_global(stack.frame(parent.frame).global);
                        // Reject even indirect calls before parameter initializers
                        // or any other user code in the constructor can execute.
                        if !construct && let FunctionKind::ClassConstructor(name) = &callee.kind {
                            let name = class_suffix(name.as_deref());
                            let message =
                                format!("Cannot call a class constructor{name} without |new|");
                            let value =
                                realm.exception("TypeError", RuntimeValue::text(&message))?;
                            stack.raise(&mut available, offset, value)?;
                            continue;
                        }
                        let Some(mut child) = stack.activate(
                            callee.clone(),
                            &args,
                            parent,
                            None,
                            &realm,
                            &mut available,
                        )?
                        else {
                            continue;
                        };
                        if index < *script_function_count && matches!(callee, Code::Script(_)) {
                            child.block_id = Some(Some(index));
                            #[cfg(feature = "baseline-jit")]
                            if !construct
                                && let Some(hook) = baseline.as_deref_mut()
                                && let Some(caller) = stack.frames[id].as_mut()
                                && let Some(lease) = caller.baseline_lease.as_mut()
                                && let Some(owner) = caller.block_id
                            {
                                hook.bind_script_call(owner, resume, index, lease);
                            }
                        } else if *script_function_count == 0 && matches!(callee, Code::Eval(_)) {
                            child.block_id = Some(Some(index));
                        }
                        if let FunctionKind::FieldInitializer(site) = callee.kind {
                            child.field_site = Some(match site {
                                FieldSite::Derived(..) => {
                                    let &(start, end) =
                                        block.expression_spans.get(&offset).ok_or(Error::Heap)?;
                                    FieldSite::Derived(start, end)
                                }
                                other => other,
                            });
                        }
                        if let Some(identity) = identity {
                            child.registers[callee.locals + CALLEE] = identity;
                            if construct {
                                stack.construct(
                                    child,
                                    receiver,
                                    &functions,
                                    &realm,
                                    &mut available,
                                )?;
                                continue;
                            }
                        } else {
                            child.direct_callee = Some(index);
                        }
                        child.registers[callee.locals + FIRST_ARGUMENT - 1] = receiver;
                        stack.push(child);
                    }
                    (
                        None,
                        Callee::Array(_)
                        | Callee::CaptureStack { .. }
                        | Callee::ModuleJson
                        | Callee::CheckSourceSyntax(_)
                        | Callee::RunStringGlobal
                        | Callee::Template(_)
                        | Callee::Import { .. }
                        | Callee::Host(_),
                    ) => {
                        return Err(unsupported);
                    }
                }
            }
            #[cfg(feature = "baseline-jit")]
            Exit::BaselineResume { resume } => {
                active.pc = resume;
                continue;
            }
            #[cfg(any(feature = "baseline-jit", feature = "dfg-tier"))]
            Exit::LoopOsr { .. } => unreachable!("LoopOsr handled before exit dispatch"),
            Exit::Debug {
                offset,
                resume,
                hook,
            } => {
                active.call_site = offset;
                active.pc = resume;
                if crate::observability::is_debugger_enabled() {
                    let location = stack.active_location(offset);
                    let depth = stack.live.len();
                    crate::observability::emit(crate::observability::Event::Debugger {
                        hook: crate::observability::DebugHook::from_raw(hook)
                            .unwrap_or(crate::observability::DebugHook::DidReachDebuggerStatement),
                        depth,
                        location,
                    });
                }
                continue;
            }
        }
    };
    Ok(idle)
}

// Returning Some means no handler claimed this exception. Always search the
// call instruction itself, since its return address may be outside the range.
fn unwind<B: Copy>(
    stack: &mut Stack<'_, B>,
    available: &mut usize,
    mut site: usize,
    value: RuntimeValue,
) -> Result<Option<RuntimeValue>, Error> {
    stack.capture_pending(Some(site))?;
    while let Some(frame) = stack.last_mut() {
        if let Some(WasmWork::Call(call)) = &mut frame.wasm
            && call.catch(&value)?
        {
            frame.pc = 0;
            frame.global = call.global();
            return Ok(None);
        }
        if let Some((realm, promise)) = frame.wasm.as_ref().and_then(WasmWork::rejection) {
            realm.settle(&promise, true, value)?;
            stack.pop(available);
            let caller = stack.last_mut().ok_or(Error::Heap)?;
            realm.enter_global(caller.global);
            caller.receive(promise, &realm)?;
            return Ok(None);
        }
        #[cfg(feature = "baseline-jit")]
        let baseline_block = frame.baseline_eligible();
        if let Some(handler) = frame
            .block
            .handlers
            .iter()
            .find(|h| h.range.contains(&site))
        {
            frame.pc = handler.target;
            #[cfg(feature = "baseline-jit")]
            {
                frame.baseline_resume = None;
                frame.baseline_lease = None;
            }
            // A throw bypasses loop exits. Drop abandoned key snapshots and
            // other temporary roots before entering the catch block. The
            // thrown value itself is held independently in this function.
            // A closure can still reference a lexical in the protected block.
            if frame.last_capture.is_none() {
                frame.registers[handler.temporaries.clone()].fill(Word::UNDEFINED.into());
            }
            let binding = handler.binding;
            frame.frame().0.write(binding, value)?;
            #[cfg(feature = "baseline-jit")]
            if let Some(block_id) = baseline_block {
                stack.abrupt_events.push((block_id, site, true));
            }
            return Ok(None);
        }
        if frame.block.kind.is_async_generator()
            && let Some(iterator) = frame.generator.clone()
        {
            stack.pop(available);
            #[cfg(feature = "baseline-jit")]
            if let Some(block_id) = baseline_block {
                stack.abrupt_events.push((block_id, site, false));
            }
            stack.tasks.reject_request(iterator, value);
            return Ok(None);
        }
        let request = frame.request;
        if let Some(chain) = frame.deferred_body.take() {
            stack
                .tasks
                .modules
                .as_mut()
                .ok_or(Error::Heap)?
                .finish_inline(&chain, Some(value.clone()));
        } else if frame.job_callback {
            let promise = frame.async_promise.take();
            stack.pop(available);
            #[cfg(feature = "baseline-jit")]
            if let Some(block_id) = baseline_block {
                stack.abrupt_events.push((block_id, site, false));
            }
            stack.tasks.finish_callback(promise, Err(value));
            return Ok(None);
        }
        stack.pop(available);
        #[cfg(feature = "baseline-jit")]
        if let Some(block_id) = baseline_block {
            stack.abrupt_events.push((block_id, site, false));
        }
        if request {
            return Ok(Some(value));
        }
        if let Some(caller) = stack.last_mut() {
            site = caller.call_site;
        }
    }
    Ok(Some(value))
}

#[cfg(test)]
mod suspended_host_root_tests {
    use crate::compiler::{Persistent, PersistentOutcome as Outcome, PersistentStep as Step};
    use crate::interpreter::{Error, RuntimeValue, Word};

    const BUDGET: usize = 200_000;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn install_host(session: &Persistent, id: u32, name: &str) {
        let f = session
            .embedded_function(id, &units(name), 1.0, false)
            .unwrap();
        session.define_global(&units(name), &f).unwrap();
    }

    #[test]
    fn suspended_host_call_keeps_applied_and_bound_closures_alive_through_gc_and_reclaims_after_resume()
     {
        let mut session = Persistent::new().unwrap();
        install_host(&session, 1, "host");

        let baseline = session.collect(&[]).unwrap();

        // Closure is expanded into HostCall.args via Function.prototype.apply;
        // nested script drops the source array before a full GC runs.
        let Step::Host(call) = session
            .begin(
                &units(
                    "var arr = [(function(x) { return () => ++x; })(40)]; \
                     var res = host.apply(null, arr); res()",
                ),
                BUDGET,
            )
            .unwrap()
        else {
            panic!("expected suspended host call");
        };
        assert_eq!(call.id, 1);
        assert_eq!(call.args.len(), 1);

        // Drop the array element in nested JS and force full GC while suspended.
        let Step::Done(Outcome::Value(_)) =
            session.begin(&units("arr.length = 0;"), BUDGET).unwrap()
        else {
            panic!("expected nested script completion");
        };
        session.collect(&[]).unwrap();

        // Invoke the closure received in call.args[0] during suspension.
        let Step::Done(Outcome::Value(first)) = session
            .call(call.args[0].clone(), Word::UNDEFINED.into(), &[], BUDGET)
            .unwrap()
        else {
            panic!("expected closure call to succeed while suspended");
        };
        assert_eq!(first.to_string(), "41");

        // Second GC while still suspended, then resume returning the closure to JS.
        session.collect(&[]).unwrap();
        let Step::Done(Outcome::Value(second)) = session.resume(Ok(call.args[0].clone())).unwrap()
        else {
            panic!("expected resumed script completion");
        };
        assert_eq!(second.to_string(), "42");
        drop(call);

        // Clear globals and confirm suspended-host roots were popped on resume.
        let Step::Done(Outcome::Value(_)) = session
            .begin(&units("arr = null; res = null;"), BUDGET)
            .unwrap()
        else {
            panic!("expected cleanup completion");
        };
        let after = session.collect(&[]).unwrap();
        assert!(
            after <= baseline + 4096,
            "expected reclaimed bytes ({after}) near baseline ({baseline})"
        );
    }

    #[test]
    fn nested_suspended_host_calls_thrown_closures_and_abort_clean_up_roots() {
        let mut session = Persistent::new().unwrap();
        install_host(&session, 1, "outerHost");
        install_host(&session, 2, "innerHost");

        let baseline = session.collect(&[]).unwrap();

        // Outer call suspends with a bound closure receiver and argument.
        let Step::Host(outer) = session
            .begin(
                &units(
                    "var b = outerHost.bind({ tag: 'recv' }, (function(s) { return () => s; })('outer')); \
                     var out = ''; \
                     try { b(); } catch (e) { out = e(); } \
                     out",
                ),
                BUDGET,
            )
            .unwrap()
        else {
            panic!("expected outer host call");
        };
        assert_eq!(outer.id, 1);

        // Clear the bound function global and trigger a nested host call + GC.
        let Step::Host(inner) = session
            .begin(
                &units(
                    "b = null; \
                     var a = [(function(s) { return () => s; })('inner')]; \
                     innerHost.apply(null, a)",
                ),
                BUDGET,
            )
            .unwrap()
        else {
            panic!("expected inner host call");
        };
        assert_eq!(inner.id, 2);

        let Step::Done(Outcome::Value(_)) = session.begin(&units("a.length = 0;"), BUDGET).unwrap()
        else {
            panic!();
        };
        session.collect(&[]).unwrap();

        // Both inner and outer closures must still have intact lexical frames.
        let Step::Done(Outcome::Value(inner_res)) = session
            .call(inner.args[0].clone(), Word::UNDEFINED.into(), &[], BUDGET)
            .unwrap()
        else {
            panic!();
        };
        assert_eq!(inner_res.to_string(), "inner");

        let Step::Done(Outcome::Value(outer_res)) = session
            .call(outer.args[0].clone(), Word::UNDEFINED.into(), &[], BUDGET)
            .unwrap()
        else {
            panic!();
        };
        assert_eq!(outer_res.to_string(), "outer");

        // Resume inner normally, then resume outer by throwing the outer closure to JS catch.
        let Step::Done(Outcome::Value(_)) = session.resume(Ok(Word::UNDEFINED.into())).unwrap()
        else {
            panic!();
        };
        session.collect(&[]).unwrap();
        let Step::Done(Outcome::Value(caught)) =
            session.resume(Err(outer.args[0].clone())).unwrap()
        else {
            panic!("expected outer catch to evaluate thrown closure");
        };
        assert_eq!(caught.to_string(), "outer");
        drop(inner);
        drop(outer);

        // Exercise budget abort during suspension so suspended_hosts is cleared cleanly.
        let Step::Host(aborted_call) = session
            .begin(
                &units("var tmp = [(function(x) { return () => x; })('abort')]; outerHost.apply(null, tmp)"),
                BUDGET,
            )
            .unwrap()
        else {
            panic!();
        };
        assert!(matches!(
            session.begin(&units("for (let i = 0; i < 100000; i++) {}"), 500),
            Err(Error::BudgetExceeded(_))
        ));
        assert!(matches!(
            session.resume(Ok(RuntimeValue::from(Word::UNDEFINED))),
            Err(Error::BudgetExceeded(_))
        ));
        drop(aborted_call);
        let Step::Done(Outcome::Value(_)) = session
            .begin(&units("a = null; tmp = null; out = '';"), BUDGET)
            .unwrap()
        else {
            panic!();
        };
        let after = session.collect(&[]).unwrap();
        assert!(
            after <= baseline + 4096,
            "expected reclaimed bytes ({after}) near baseline ({baseline})"
        );
    }

    #[test]
    fn resume_host_rejects_foreign_realm_values_and_throws_without_leaking_roots() {
        let mut session = Persistent::new().unwrap();
        let mut foreign = Persistent::new().unwrap();
        install_host(&session, 1, "hostFn");

        let Step::Done(Outcome::Value(foreign_obj)) =
            foreign.begin(&units("({ x: 1 })"), BUDGET).unwrap()
        else {
            panic!("expected foreign object");
        };

        let Step::Host(_call) = session.begin(&units("hostFn()"), BUDGET).unwrap() else {
            panic!("expected suspended host call");
        };
        assert!(matches!(
            session.resume(Ok(foreign_obj.clone())),
            Err(Error::Unsupported {
                opcode: "foreign resume value",
                ..
            })
        ));

        let Step::Host(_call2) = session.begin(&units("hostFn()"), BUDGET).unwrap() else {
            panic!("expected second suspended host call");
        };
        assert!(matches!(
            session.resume(Err(foreign_obj)),
            Err(Error::Unsupported {
                opcode: "foreign resume value",
                ..
            })
        ));
    }
}
