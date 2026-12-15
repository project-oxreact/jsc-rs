// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Builtin argument and result handling
// adapted from WebKit Source/JavaScriptCore/runtime/{StringPrototype,
// StringConstructor,JSGlobalObjectFunctions,NumberConstructor,ArrayPrototype}.cpp. Array
// method bodies live in interpreter/object/array.rs with their notices, and the
// StringConstructor.cpp notice is in src/interpreter/WEBKIT-LICENSES. See that
// file, this file's WEBKIT-LICENSES and the repository's COPYING.LIB.

//! Resolve intrinsic candidates for names and literal keys at compile time. The
//! hidden-receiver dispatch sends `this` as the first host argument. Names
//! shared by Array and String first branch on `is_array()` so the same call
//! site handles both heap arrays and primitive strings; other receivers fail
//! with Unsupported until the VM can throw a TypeError. String replacement
//! uses first-class functions with their own VM frames.

use super::{
    Compiler, ExprId, ExprKind, Program, RuntimeValue, Word,
    array_iteration::Iteration,
    date::{self, Date},
    json_builtins,
    math_builtins::{self, MathMethod},
    parser::Property,
    uri::{self, UriBuiltin},
};
use crate::objects::CollectionKind;
use crate::strings::HtmlMethod;
use crate::{
    buffers::ElementType,
    interpreter::{
        CollectionMethod, Error, GroupByKind, HexMethod, IteratorMethod, JsonMethod, ObjectMethod,
        ObjectPrototypeMethod, PrimitiveMethod, PrototypeKind, Receiver, ReflectMethod,
        RegExpSubject, Runtime, Site, SymbolMethod, TypedMethod, TypedStep, WellKnown,
        reflect_call,
    },
    number, number_format, numeric, string_normalize, strings,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Builtin {
    pub(super) host: Host,
    pub(super) offset: usize,
    /// The call expression's start and end in the source.
    pub(super) call: (usize, usize),
    /// Whether this call came from `new`.
    pub(super) construct: bool,
}

/// What the frame of an observable array iterator asks of the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ArrayNextStep {
    /// `[target, index, kind]`, or `undefined` once the iterator is exhausted.
    State,
    Advance,
    Close,
    Entry,
    Result,
}

#[derive(Clone, Copy)]
pub(super) enum Host {
    WebAssembly(super::wasm_builtins::WasmHost),
    ScriptBinding,
    CheckScriptBinding(bool),
    ReadGlobal {
        /// The name, in the calling block's constant pool.
        key: u32,
        check_lexical: bool,
        typeof_: bool,
    },
    ValidateLexical(bool),
    DefineLexical(bool),
    GlobalDeclaration {
        function: bool,
        annex: bool,
        /// A script made only of simple literal `var` initializers keeps its
        /// global property even when a script lexical binding has the name.
        allow_lexical_shadow: bool,
    },
    Print,
    CollectGarbage(crate::heap::CollectionScope),
    /// The shell-only `describe` diagnostic.
    Describe,
    IsRope,
    Is8BitString,
    HasCustomProperties,
    HeapSize,
    GetRandomSeed,
    SetRandomSeed,
    /// The shell-only `callerSourceOrigin` source report.
    CallerSourceOrigin,
    /// The shell-only `jscStack` stack description.
    JscStack,
    /// `optimizeNextInvocation(fn)` request for the live Baseline session.
    OptimizeNextInvocation,
    /// `noOSRExitFuzzing(fn)` request with no matching Baseline capability.
    NoOsrExitFuzzing,
    /// The shell-only `createHeapBigInt` conversion hook.
    CreateHeapBigInt,
    IsHeapBigInt,
    /// The shell-only `transferArrayBuffer` test hook.
    TransferArrayBuffer,
    /// The shell-only `$.globalObjectFor` method.
    DollarGlobalObjectFor,
    Agent(crate::interpreter::AgentMethod),
    /// Resolve the original global `eval` intrinsic for `$.evalScript`.
    DollarEvalFunction,
    /// Reject a null or undefined `$.evalScript` receiver before reading
    /// its `global` property.
    DollarEvalScriptReceiver,
    Shell(super::shell::Intrinsic),
    String,
    StringFromCharCode,
    StringFromCodePoint,
    RawAppend,
    RawFinish,
    Number,
    Boolean,
    BigInt,
    BigIntAsIntN,
    BigIntAsUintN,
    /// Steps used by the bytecode lowering of `BigInt.asIntN`/`asUintN`.
    ToIndex,
    BigIntDefaultString,
    ToBigInt,
    ParseInt,
    ParseFloat,
    IsNaN,
    IsFinite,
    Uri(UriBuiltin),
    NumberIsNaN,
    NumberIsFinite,
    NumberIsInteger,
    NumberIsSafeInteger,
    Math(MathMethod),
    MathRandom,
    /// The `Math.sumPrecise` marker, lowered to an iterator loop plus the
    /// prepare/add/compute host calls.
    SumPrecise,
    SumPrecisePrepare,
    SumPreciseAdd,
    SumPreciseCompute,
    Object(ObjectMethod),
    ObjectPrototype(ObjectPrototypeMethod),
    Reflect(ReflectMethod),
    ReflectSetNeedsNumber,
    /// Whether that value is converted for a typed array element.
    ReflectSetNeedsElement,
    /// Validate the target before observable key conversion.
    ReflectKeyTarget(ReflectMethod),
    ReflectConstruct,
    ReflectApply,
    PlainArguments,
    ArgumentCount,
    Array,
    CustomArrayConstructor,
    ArrayFromRest,
    /// `[receiver, rest]`: the host splice of a plain array, with the arguments of the call in
    /// the rest array.
    SpliceRest,
    /// `[receiver, rest]`: the host concatenation of a plain array, with the arguments of the
    /// call in the rest array.
    ConcatRest,
    BoundTarget,
    IsOrdinaryInstance,
    ClassInstanceHook,
    InstanceofNotCallable,
    InstanceofHookNotCallable,
    BindFunction,
    /// Notes that a function was named from a computed key, for `bind`.
    NoteComputedName,
    /// Whether `print` has to convert the value in the script: a typed array
    /// whose string form is a hook.
    PrintHook,
    /// The arguments of `print` that come before a converted one, which the
    /// host converts first: a symbol or a detached view throws before the hook runs.
    PrintPrefix,
    FunctionToString,
    IteratorOp(crate::interpreter::IteratorOp),
    WeakReference(crate::interpreter::WeakOp),
    StackOp(crate::interpreter::StackOp),
    IteratorCursorMode,
    ArrayCursorIndex,
    AdvanceBorrowedArray,
    ArrayFromIteratorError,
    GroupByIteratorError(GroupByKind),
    NotIterable,
    IteratorKeyHooks,
    ArrayFromLength,
    IteratorError(&'static str),
    ArraySpreadLimit,
    ArrayFromPrepare,
    ArrayFromLimit,
    ArrayFromTypedIndex,
    Prototype(PrototypeKind),
    ObjectValue,
    DerivedObject,
    DerivedString,
    CreateStringIterator,
    LiteralPrototype,
    FinishNamespace(bool),
    /// A step of the evaluation of an imported WebAssembly module.
    WasmModule(WasmModuleStep),
    NumberMethod(NumberMethod),
    Json(JsonMethod),
    RegexStep(crate::interpreter::RegexStep),
    Replace(crate::interpreter::ReplaceStep),
    StringMethod(StringMethod),
    /// The concise non-callable error for a custom protocol method.
    CheckSymbolMethod,
    /// The `@@split method is not callable` error.
    CheckSplitMethod,
    /// The `@@replace method is not callable` error.
    CheckReplaceMethod,
    /// Whether a value is a branded RegExp object.
    IsBuiltInRegExp,
    /// Whether a flags string contains `g`.
    HasGlobalFlag,
    IsArray,
    NeedsGenericSearch,
    /// Whether a direct `Array.prototype.fill` call must run through the
    /// generic bytecode loop because an indexed accessor or inherited index
    /// keeps the intrinsic fast path from calling script.
    ArrayIteration(Iteration),
    BorrowedSlice(super::array_slice::Step),
    FunctionString,
    ImportCheck(super::import_options::Check),
    HasMethod {
        home: Option<PrototypeKind>,
        optional: bool,
    },
    /// `HasMethod` of the search methods `indexOf`, `lastIndexOf` and `includes`, which lets an
    /// ordinary array whose property is the original function keep the inline search of the
    /// compiler, with the instruction count it always had.
    HasSearchMethod {
        optional: bool,
    },
    CheckMethod,
    CheckVirtualMethod,
    /// Coerce a borrowed string method receiver: reject nullish, unbox a
    /// string wrapper, and leave other values for ToString.
    StringMethodReceiver,
    /// Like StringMethodReceiver but with the pad methods' nullish message.
    PadReceiver(bool),
    /// The HTML methods name themselves in their nullish-receiver message.
    HtmlReceiver(HtmlMethod),
    /// `repeat` has its own nullish-receiver message.
    StringRepeatReceiver,
    /// ToNumber for an already-primitive search position.
    ToNumber,
    CheckConstructorMember,
    ClassHeritage,
    DynamicPrototype {
        asynchronous: bool,
        generator: bool,
    },
    CheckFunctionMethod,
    Forward(bool),
    ArrayMethod(ArrayMethod),
    /// `Array.prototype.push` called with a spread argument list that has no
    /// concrete function value to receive the variadic call.
    ArrayPushList,
    ArrayUnshiftList,
    /// `[array, start, count, rest]`: the copy of a plain array that `toSpliced` makes.
    ArrayToSplicedPlan,
    /// `[array, index, value]`: `with` of a plain array, or `undefined` when it is not one.
    ArrayWithFast,
    /// `[array, rest]`: `toSpliced` of a plain array, or `undefined` when it is not one.
    ArrayToSplicedFast,
    ArrayFlatFast,
    ArrayFlatAppend,
    /// `[array, arguments...]`: `toSpliced` of a plain array, or `undefined`.
    ArrayToSplicedArgs,
    /// `[array, callback]`: the length of a plain array that a `flatMap` may run over inline, or
    /// `undefined`.
    ArrayFlatMapPlain,
    /// Steps used by the bytecode lowering of `Array.prototype.toLocaleString`.
    ArrayLocaleLength,
    ArrayLocaleDefault,
    ArrayLocaleLookup,
    CheckLocaleStringMethod,
    /// Steps used by the bytecode lowering of `Array.prototype.join`.
    ArrayJoinLength,
    ArrayJoinString,
    /// Steps used by the bytecode lowering of `Array.prototype.at`'s
    /// explicit `.call`/`.apply` forms.
    ArrayAtReceiver,
    ArrayAtLength,
    ArrayAtIndex,
    /// Steps used by the bytecode lowering of `Array.prototype.includes`
    /// and `Array.prototype.indexOf`.
    ArrayIncludesReceiver,
    ArrayIncludesLength,
    ArrayIncludesFromIndex,
    /// Whether a direct typed-array `includes` must use the generic loop
    /// because its object `fromIndex` needs script conversion.
    TypedIncludesNeedsScript,
    /// The same decision for a direct typed-array `indexOf`.
    TypedIndexOfNeedsScript,
    /// Whether a direct typed-array method call resolves to the shared
    /// default method and needs the generic loop for an object offset.
    TypedMethodNeedsScript(TypedMethod),
    ArrayIndexOfReceiver,
    ArrayLastIndexFrom,
    SameValueZero,
    /// One element of an explicit `.apply` argument list.
    ApplyArgument,
    /// Nullish check for the borrowed concat receiver, with concat's message.
    ConcatReceiver,
    /// Whether an explicit `.apply` argument list has an element.
    ApplyArgumentPresent,
    /// A bounded search exceeded its element visits.
    ArraySearchLimit,
    /// Receiver and callback checks for generic predicate methods.
    ArrayPredicateReceiver(Iteration),
    PredicateCallbackCheck(Iteration),
    ToStringValue,
    ToStringSymbolCheck,
    IsUndefined,
    /// Convert a primitive argument to a purified f64 for `Number(...)`.
    NumberCoerce,
    /// Box a number using an observably read `newTarget.prototype`.
    BoxNumber,
    /// Box a boolean using an observably read `newTarget.prototype`.
    BoxBoolean,
    /// 2 for `String`, else 0: super constructors whose argument must still
    /// be pre-converted before the call.
    BoxingKind,
    ApplyFirstArgument,
    RegExpMethod(RegExpMethod),
    IsProxy,
    TypedKeyCount,
    ProxyIntegrity(ObjectMethod),
    RegExpConstructor,
    RegExpValue,
    /// Steps used by the bytecode lowering of `RegExp.prototype.test`.
    RegExpExecReceiver,
    NumberReceiver,
    /// A member of a WebAssembly prototype run with its first input as the
    /// receiver, for the steps of a frame.
    WasmReceiver(crate::interpreter::WasmFunction),
    RegExpTestReceiver,
    /// Whether a RegExp method argument's ToString must run script code.
    RegExpStringNeedsConversion,
    /// Normalize a RegExp method argument to a string.
    RegExpStringInput,
    /// Steps used by the bytecode lowering of `RegExp.prototype.test`.
    RegExpTestResult,
    RegExpTestDirect,
    RegExpTestBuiltin,
    RegExpTestSkipsExec,
    /// Whether every element of a fresh argument array is already a Number.
    AllNumbers,
    /// Steps used by the bytecode lowering of `RegExp.prototype.compile`.
    RegExpCompileReceiver,
    RegExpCompileFrom,
    RegExpCompileNew,
    /// Steps used by the bytecode lowering of `RegExp.prototype.toString`.
    InheritsRegExpPrototype,
    RegExpToStringReceiver,
    RegExpToStringJoin,
    /// Steps used by the bytecode lowering of `BigInt.prototype.toString`.
    IsPrimordialBigIntToString,
    BigIntToStringReceiver,
    BigIntReceiver,
    BigIntToString,
    /// Steps used by the bytecode lowering of the `RegExp.prototype.flags` getter.
    HasPrimordialFlagsGetter,
    IsPrimordialFlagsGetter,
    RegExpFlagsReceiver,
    RegExpFlagsJoin,
    IsCallable,
    PromiseValue,
    ShellFunction(bool),
    /// `Number` and `Boolean` read as values.
    NumberValue,
    BooleanValue,
    StringValue,
    BigIntValue,
    Date(Date),
    IntlIsString,
    IntlIsObject,
    IntlIsLocale,
    IntlSingleLocale,
    IntlToObject,
    IntlListLength,
    IntlCanonicalize,
    IntlIsStringOrObject,
    IntlCollator(&'static str),
    IntlService(crate::intl::Service, &'static str),
    IntlNumberCreate,
    IntlNumberMethod(&'static str),
    IntlDateTimeCreate(Option<crate::intl_date_time_format::DateDefaults>),
    IntlDateTimeMethod(&'static str),
    IntlNumberOption(crate::intl_number_format::OptionKey),
    IntlLocaleCreate,
    IntlLocaleGet(&'static str),
    Temporal(crate::compiler::temporal::TemporalOp),
    ArrayBuffer,
    IsView,
    BufferResize,
    /// `ArrayBuffer.prototype.transfer` and, when `fixed`, `transferToFixedLength`.
    BufferTransfer {
        fixed: bool,
    },
    TypedArray(ElementType),
    /// `new Map` and `new Set`.
    AllocateCollection(crate::interpreter::CollectionConstructor),
    CollectionAdder(crate::interpreter::CollectionConstructor),
    WeakMethod(CollectionKind, crate::interpreter::WeakMethod),
    CollectionSourceLimit,
    RequireMapEntry(crate::interpreter::CollectionConstructor),
    CollectionMethod(CollectionMethod),
    /// Steps of `Set.prototype.isSupersetOf`'s set-like path.
    SetInternalSize,
    SetInternalKeysIterator,
    SetInternalIteratorNext,
    SetSupersetReal,
    SetSubsetReal,
    SetUnionReal,
    SetIntersectionReal,
    SetDifferenceReal,
    SetSymmetricDifferenceReal,
    SetDisjointReal,
    SetLikeObject,
    SetLikeSize,
    SetHasValue,
    SetCloneReceiver,
    SetNewResult,
    SetAddValue,
    SetRemoveValue,
    AllocateError(usize),
    SuppressError,
    IsError,
    ErrorReceiver,
    ErrorString,
    AggregateSource,
    CollectionForEachCheck(CollectionKind),
    MapGetOrInsertComputedKey,
    /// The host steps of Object.groupBy and Map.groupBy.
    GroupByPrepare(GroupByKind),
    GroupByAdd(GroupByKind),
    ObjectFromEntriesPrepare,
    ObjectFromEntriesEntry,
    ObjectFromEntriesAdd,
    /// The own-key snapshot and per-key enumerable check for object spread,
    /// `Object.values`/`Object.entries` and `Object.assign`, plus the
    /// `Object.assign` target check and ordered write.
    ObjectSpreadKeys,
    ObjectEnumerableKeys(ObjectMethod),
    ObjectKeyAllowed,
    ClassListedKey,
    ListedKeysSource,
    ClassKeyOrder,
    ObjectAssignPrepare,
    ObjectAssignWrite,
    /// The ordered `ToPropertyDescriptor` steps and final definition for
    /// `Object.defineProperty` and `Reflect.defineProperty`.
    DefinePropertyTarget(bool),
    DefineDataFields(bool),
    DefinesPerKey,
    ArrayLengthDefinition,
    CheckArrayLength,
    DescriptorPrepare,
    DescriptorHasField,
    DescriptorCheckGetter,
    DescriptorCheckSetter,
    DefinePropertyFinish(bool),
    /// `Object.defineProperties` target and property-list validation, the
    /// per-descriptor record pass, and the deferred definition pass.
    DefinePropertiesTarget,
    DefinePropertiesPlan,
    DefinePropertiesKeyAllowed,
    DescriptorRecord,
    DefinePropertiesCommit,
    DefinePropertiesCommitAt,
    /// Proxy-aware for-in key collection and deduplication.
    ForInHasProxy,
    ForInAppendKeys,
    ForInUniqueKeys,
    /// `Object.create` prototype validation and object creation, followed by
    /// the shared `defineProperties` conversion when a property list is given.
    ObjectCreateTarget,
    /// `subarray`, which only the typed arrays have. The other typed array methods
    /// share the names of `Map.set`, `Array.fill`, `Array.copyWithin` and `slice`.
    TypedSubarray,
    /// The body of a `Uint8Array` base64 or hex function, receiver first.
    Uint8Call(crate::interpreter::Uint8Function),
    /// A step of the bytecode that reads a base64 options object.
    Uint8Option(
        crate::interpreter::Uint8Function,
        crate::interpreter::Uint8Step,
    ),
    /// A step of `%ArrayIteratorPrototype%.next` on a target that runs script.
    ArrayNext(ArrayNextStep),
    /// A step of the loop `forEach`, `map` and `filter` run on a typed array.
    TypedIteration(TypedStep),
    Typed(crate::interpreter::TypedOp),
    DataView,
    DataViewAccess {
        element: ElementType,
        set: bool,
    },
    /// `keys`, `values`, `entries` and `next` of maps, sets and their iterators.
    CollectionIterator(IteratorMethod),
    /// `Symbol(...)`, `Symbol.for` and `Symbol.keyFor`.
    Symbol(SymbolMethod),
    /// The `Object.prototype.toString` fallback for `Symbol.for`'s ToString,
    /// which is absent on a null-prototype or shadowed object.
    SymbolForDefault,
    /// Validate `Object.hasOwn`'s target before converting its key.
    ObjectHasOwnTarget,
    /// Refuse a prototype chain that never reaches null.
    PrototypeChainLimit,
    /// `Object.prototype.toString`'s builtin tag, inferred before the
    /// `Symbol.toStringTag` Get so `IsArray` runs first.
    ObjectPrototypeBuiltinTag,
    /// `Object.prototype.toString` with the already-read `Symbol.toStringTag`
    /// and the already-inferred builtin tag.
    ObjectPrototypeToString,
    /// `Symbol.iterator` and the other well-known symbols.
    WellKnownSymbol(WellKnown),
    /// `Symbol` read as a value.
    SymbolObject,
}

/// The host calls of the body of an imported WebAssembly module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WasmModuleStep {
    /// `(cell)`: what an importing module takes from a binding.
    Read,
    /// `(bytes, ...imports)`: the instance.
    Link,
    /// `(instance, name, cell)`: initializes an export binding.
    Bind,
    /// `(instance)`: runs its start function.
    Start,
}

impl Host {
    // A virtual builtin wins over a property farther up the chain, but
    // a concrete property on the builtin's own prototype replaces it.
    pub(super) fn method_home(self) -> Option<PrototypeKind> {
        use StringMethod::*;
        match self {
            Self::ObjectPrototype(_) | Self::StringMethod(ToString | ValueOf) => {
                Some(PrototypeKind::Object)
            }
            Self::ArrayMethod(_)
            | Self::ArrayIteration(_)
            | Self::StringMethod(At | Slice | Concat | IndexOf | LastIndexOf | Includes) => {
                Some(PrototypeKind::Array)
            }
            _ => None,
        }
    }

    /// Whether the compiler passes the evaluated receiver as a hidden first argument.
    pub(super) fn takes_receiver(self) -> bool {
        match self {
            Self::Forward(_)
            | Self::StringMethod(_)
            | Self::ArrayIteration(_)
            | Self::ArrayMethod(_)
            | Self::NumberMethod(_)
            | Self::CollectionMethod(_)
            | Self::CollectionIterator(_)
            | Self::RegExpMethod(_) => true,
            Self::ObjectPrototype(_) => true,
            Self::BufferResize
            | Self::BufferTransfer { .. }
            | Self::DataViewAccess { .. }
            | Self::TypedSubarray => true,
            Self::Date(date) => date.takes_receiver(),
            _ => false,
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum RegExpMethod {
    Test,
    Exec,
}

#[derive(Clone, Copy)]
pub(super) enum NumberMethod {
    Fixed,
    Precision,
    Exponential,
}

#[derive(Clone, Copy)]
pub(super) enum ArrayMethod {
    Push,
    Pop,
    Shift,
    Unshift,
    Join,
    Reverse,
    Fill,
    CopyWithin,
    Splice,
    Sort,
    ToReversed,
    ToSpliced,
    With,
    ToSorted,
    Flat,
    ToLocaleString,
}

#[derive(Clone, Copy)]
pub(super) enum StringMethod {
    ToString,
    ValueOf,
    At,
    CharAt,
    CharCodeAt,
    CodePointAt,
    Slice,
    Substr,
    Substring,
    IndexOf,
    LastIndexOf,
    Includes,
    StartsWith,
    EndsWith,
    Trim,
    TrimStart,
    TrimEnd,
    Repeat,
    PadStart,
    PadEnd,
    ToLowerCase,
    ToUpperCase,
    LocaleCase(bool),
    Normalize,
    IsWellFormed,
    ToWellFormed,
    Concat,
    Html(HtmlMethod),
}

impl StringMethod {
    /// The well-known symbol whose method a string method looks up on its
    /// first argument before it converts that argument to a string.
    const fn protocol(self) -> Option<WellKnown> {
        match self {
            Self::Includes | Self::StartsWith | Self::EndsWith => Some(WellKnown::Match),
            _ => None,
        }
    }

    /// An argument object with the method of the protocol (`Symbol.replace`
    /// and the others) would be called in place of the string algorithm, which
    /// needs a script call, so it is unsupported rather than ignored.
    fn refuse_protocol_argument(
        self,
        argument: Option<&RuntimeValue>,
        offset: usize,
    ) -> Result<(), Error> {
        let (Some(kind), Some(RuntimeValue::Object(object))) = (self.protocol(), argument) else {
            return Ok(());
        };
        if object.has_well_known(kind)? {
            return Err(Error::Unsupported {
                offset,
                opcode: match kind {
                    WellKnown::Match => "Symbol.match",
                    WellKnown::MatchAll => "Symbol.matchAll",
                    WellKnown::Search => "Symbol.search",
                    WellKnown::Replace => "Symbol.replace",
                    _ => "Symbol.split",
                },
            });
        }
        Ok(())
    }
}

impl Compiler<'_> {
    pub(super) fn builtin(&self, name: &str) -> Option<Host> {
        Some(match name {
            _ if self.shell
                && let Some(op) = super::shell::Intrinsic::named(name) =>
            {
                Host::Shell(op)
            }
            "print" if self.shell => Host::Print,
            "describe" if self.shell => Host::Describe,
            "isRope" if self.shell => Host::IsRope,
            "is8BitString" if self.shell => Host::Is8BitString,
            "hasCustomProperties" if self.shell => Host::HasCustomProperties,
            "gcHeapSize" if self.shell => Host::HeapSize,
            "getRandomSeed" if self.shell => Host::GetRandomSeed,
            "setRandomSeed" if self.shell => Host::SetRandomSeed,
            "callerSourceOrigin" if self.shell => Host::CallerSourceOrigin,
            "jscStack" if self.shell => Host::JscStack,
            "optimizeNextInvocation" if self.shell => Host::OptimizeNextInvocation,
            "noOSRExitFuzzing" if self.shell => Host::NoOsrExitFuzzing,
            "createHeapBigInt" if self.shell => Host::CreateHeapBigInt,
            "isHeapBigInt" if self.shell => Host::IsHeapBigInt,
            "transferArrayBuffer" if self.shell => Host::TransferArrayBuffer,
            "gc" | "fullGC" if self.shell => {
                Host::CollectGarbage(crate::heap::CollectionScope::Full)
            }
            "edenGC" if self.shell => Host::CollectGarbage(crate::heap::CollectionScope::Eden),
            "String" => Host::String,
            "Symbol" => Host::Symbol(SymbolMethod::Create),
            "Array" => Host::Array,
            "RegExp" => Host::RegExpConstructor,
            "ArrayBuffer" => Host::ArrayBuffer,
            "DataView" => Host::DataView,
            _ if let Some(element) = typed_array_element(name) => Host::TypedArray(element),
            "Number" => Host::Number,
            "Boolean" => Host::Boolean,
            "BigInt" => Host::BigInt,
            "parseInt" => Host::ParseInt,
            "parseFloat" => Host::ParseFloat,
            "isNaN" => Host::IsNaN,
            "isFinite" => Host::IsFinite,
            "encodeURI" => Host::Uri(UriBuiltin::Encode),
            "encodeURIComponent" => Host::Uri(UriBuiltin::EncodeComponent),
            "decodeURI" => Host::Uri(UriBuiltin::Decode),
            "decodeURIComponent" => Host::Uri(UriBuiltin::DecodeComponent),
            "escape" => Host::Uri(UriBuiltin::Escape),
            "unescape" => Host::Uri(UriBuiltin::Unescape),
            _ => return None,
        })
    }

    /// `Symbol.iterator` and the other well-known symbols, when `Symbol` is
    /// the unshadowed global.
    pub(super) fn well_known_symbol(
        &self,
        p: &Program,
        object: ExprId,
        property: &Property,
    ) -> Option<WellKnown> {
        let ExprKind::Identifier(name) = &p.expr(object).kind else {
            return None;
        };
        if name != "Symbol" || self.binding(name).is_some() || self.dynamic_name(name) {
            return None;
        }
        match property {
            Property::Named(key) => WellKnown::from_name(key),
            Property::Computed(id) => {
                let ExprKind::String(units) = &p.expr(*id).kind else {
                    return None;
                };
                WellKnown::from_name(&String::from_utf16(units).ok()?)
            }
            Property::Private(_) => None,
        }
    }

    /// Syntactic candidate for a borrowed method. The constructor may be
    /// replaced at runtime, so check its actual prototype before dispatch.
    pub(super) fn prototype_kind(
        &self,
        p: &Program,
        object: ExprId,
        property: &Property,
    ) -> Option<PrototypeKind> {
        let ExprKind::Identifier(name) = &p.expr(object).kind else {
            return None;
        };
        let is_prototype = match property {
            Property::Named(key) => key == "prototype",
            Property::Computed(id) => {
                let ExprKind::String(units) = &p.expr(*id).kind else {
                    return None;
                };
                String::from_utf16(units).ok()? == "prototype"
            }
            Property::Private(_) => false,
        };
        if !is_prototype || self.binding(name).is_some() {
            return None;
        }
        Some(match name.as_str() {
            "Array" => PrototypeKind::Array,
            "Object" => PrototypeKind::Object,
            "Number" => PrototypeKind::Number,
            "String" => PrototypeKind::String,
            "Boolean" => PrototypeKind::Boolean,
            "BigInt" => PrototypeKind::BigInt,
            "Map" => PrototypeKind::Map,
            "Set" => PrototypeKind::Set,
            "RegExp" => PrototypeKind::RegExp,
            _ => return None,
        })
    }

    /// The name a property reference spells out, if it is a name or a string literal.
    pub(super) fn spelled_key(p: &Program, property: &Property) -> Option<String> {
        match property {
            Property::Private(_) => None,
            Property::Named(name) => Some(name.clone()),
            Property::Computed(id) => {
                let ExprKind::String(units) = &p.expr(*id).kind else {
                    return None;
                };
                String::from_utf16(units).ok()
            }
        }
    }

    pub(super) fn method(&self, p: &Program, object: ExprId, property: &Property) -> Option<Host> {
        let literal = Self::spelled_key(p, property)?;
        let key = literal.as_str();
        // Only unshadowed globals have statically known constructor methods.
        if let ExprKind::Identifier(name) = &p.expr(object).kind
            && self.binding(name).is_none()
            && !self.dynamic_name(name)
        {
            match name.as_str() {
                "ArrayBuffer" if key == "isView" => return Some(Host::IsView),
                "Object" | "Reflect" => return None,
                "JSON" => return None,
                // A shell lets a script replace any property of Number, so the
                // call reads the property and calls what it finds.
                "Number" if self.shell => return None,
                // These convert every argument with ToNumber, which can run
                // script hooks. The generic builtin frame performs that
                // conversion in the VM; this host has no way to suspend.
                "String" => return None,
                "Number" => {
                    return Some(match key {
                        "parseInt" => Host::ParseInt,
                        "parseFloat" => Host::ParseFloat,
                        "isNaN" => Host::NumberIsNaN,
                        "isFinite" => Host::NumberIsFinite,
                        "isInteger" => Host::NumberIsInteger,
                        "isSafeInteger" => Host::NumberIsSafeInteger,
                        _ => return None,
                    });
                }
                "BigInt" => {
                    return Some(match key {
                        "asIntN" => Host::BigIntAsIntN,
                        "asUintN" => Host::BigIntAsUintN,
                        _ => return None,
                    });
                }
                // Other names are read from the namespace object, where
                // `Object.prototype`'s own methods are found as for any object.
                "WebAssembly" if let Some(host) = super::wasm_builtins::resolve(key) => {
                    return Some(Host::WebAssembly(host));
                }
                "Symbol" => return SymbolMethod::from_name(key).map(Host::Symbol),
                // The shell exposes a mutable Math object. Resolve the
                // actual method before evaluating arguments, even when
                // the program never creates another realm.
                "Math" if self.shell => return None,
                "Math" if key == "random" => return Some(Host::MathRandom),
                "Math" if key == "sumPrecise" => return Some(Host::SumPrecise),
                "Math" => {
                    return math_builtins::method(key).map(Host::Math);
                }
                _ => {}
            }
        }
        let host = Self::receiver_method(key);
        // `next` and `values` are concrete prototype methods in every realm;
        // `keys` and `entries` are concrete in every shell realm as well.
        if matches!(
            host,
            Some(Host::CollectionIterator(
                IteratorMethod::Next | IteratorMethod::Values
            ))
        ) || (self.shell && matches!(host, Some(Host::CollectionIterator(_))))
        {
            return None;
        }
        host
    }

    fn receiver_method(key: &str) -> Option<Host> {
        if matches!(key, "call" | "apply") {
            return Some(Host::Forward(key == "apply"));
        }
        // Date methods are concrete. Keep the missing-method diagnostic
        // for these names on unrelated receivers.
        if key == "toJSON" || Date::method(key).is_some() {
            return Some(Host::Date(Date::Missing));
        }
        match key {
            "toFixed" => return Some(Host::NumberMethod(NumberMethod::Fixed)),
            "toPrecision" => return Some(Host::NumberMethod(NumberMethod::Precision)),
            "toExponential" => return Some(Host::NumberMethod(NumberMethod::Exponential)),
            _ => {}
        }
        if let Some(method) = Iteration::named(key) {
            return Some(Host::ArrayIteration(method));
        }
        if key == "resize" {
            return Some(Host::BufferResize);
        }
        if key == "transfer" || key == "transferToFixedLength" {
            return Some(Host::BufferTransfer {
                fixed: key == "transferToFixedLength",
            });
        }
        if key == "subarray" {
            return Some(Host::TypedSubarray);
        }
        if let Some(method) = CollectionMethod::from_name(key) {
            return Some(Host::CollectionMethod(method));
        }
        if let Some(access) = data_view_access(key) {
            return Some(access);
        }
        if let Some(method) = IteratorMethod::from_name(key) {
            return Some(Host::CollectionIterator(method));
        }
        if key == "test" {
            return Some(Host::RegExpMethod(RegExpMethod::Test));
        }
        if key == "exec" {
            return Some(Host::RegExpMethod(RegExpMethod::Exec));
        }
        if let Some(method) = ObjectPrototypeMethod::from_name(key) {
            return Some(Host::ObjectPrototype(method));
        }
        Some(Host::StringMethod(match key {
            "toString" => StringMethod::ToString,
            "valueOf" => StringMethod::ValueOf,
            "push" => return Some(Host::ArrayMethod(ArrayMethod::Push)),
            "pop" => return Some(Host::ArrayMethod(ArrayMethod::Pop)),
            "shift" => return Some(Host::ArrayMethod(ArrayMethod::Shift)),
            "unshift" => return Some(Host::ArrayMethod(ArrayMethod::Unshift)),
            "join" => return Some(Host::ArrayMethod(ArrayMethod::Join)),
            "reverse" => return Some(Host::ArrayMethod(ArrayMethod::Reverse)),
            "fill" => return Some(Host::ArrayMethod(ArrayMethod::Fill)),
            "copyWithin" => return Some(Host::ArrayMethod(ArrayMethod::CopyWithin)),
            "splice" => return Some(Host::ArrayMethod(ArrayMethod::Splice)),
            "sort" => return Some(Host::ArrayMethod(ArrayMethod::Sort)),
            "toReversed" => return Some(Host::ArrayMethod(ArrayMethod::ToReversed)),
            "toSpliced" => return Some(Host::ArrayMethod(ArrayMethod::ToSpliced)),
            "with" => return Some(Host::ArrayMethod(ArrayMethod::With)),
            "toSorted" => return Some(Host::ArrayMethod(ArrayMethod::ToSorted)),
            "flat" => return Some(Host::ArrayMethod(ArrayMethod::Flat)),
            "toLocaleString" => {
                return Some(Host::ArrayMethod(ArrayMethod::ToLocaleString));
            }
            "at" => StringMethod::At,
            "slice" => StringMethod::Slice,
            "indexOf" => StringMethod::IndexOf,
            "lastIndexOf" => StringMethod::LastIndexOf,
            "includes" => StringMethod::Includes,
            "concat" => StringMethod::Concat,
            _ => return None,
        }))
    }
}

fn virtual_method(receiver: &RuntimeValue, key: &RuntimeValue) -> Option<Host> {
    use StringMethod::*;
    if receiver.as_scalar().is_some_and(Word::is_undefined_or_null) {
        return None;
    }
    let name = key.as_utf16().filter(|units| units.len() <= 32)?;
    let host = Compiler::receiver_method(&String::from_utf16_lossy(name))?;
    let object = match receiver {
        RuntimeValue::Object(o) => Some(o),
        _ => None,
    };
    let typed = object.is_some_and(|o| o.is_typed_array());
    let present = match host {
        Host::ObjectPrototype(_) | Host::StringMethod(ToString | ValueOf) => true,
        Host::Forward(_) => object.is_some_and(|o| o.is_callback()),
        Host::StringMethod(StringMethod::Concat) => receiver.is_array(),
        Host::StringMethod(
            StringMethod::At
            | StringMethod::Slice
            | StringMethod::IndexOf
            | StringMethod::LastIndexOf
            | StringMethod::Includes,
        ) => typed,
        Host::StringMethod(_) => {
            receiver.is_string_like() || object.is_some_and(|o| o.is_string_wrapper())
        }
        Host::ArrayMethod(method) => {
            // These methods of an array are functions to find, not virtual methods.
            (receiver.is_array()
                && !matches!(
                    method,
                    ArrayMethod::Sort
                        | ArrayMethod::ToSorted
                        | ArrayMethod::Reverse
                        | ArrayMethod::ToReversed
                        | ArrayMethod::Fill
                        | ArrayMethod::CopyWithin
                        | ArrayMethod::Splice
                        | ArrayMethod::With
                        | ArrayMethod::ToSpliced
                        | ArrayMethod::Flat
                ))
                || (typed
                    && matches!(
                        method,
                        ArrayMethod::Join
                            | ArrayMethod::Reverse
                            | ArrayMethod::Fill
                            | ArrayMethod::CopyWithin
                            | ArrayMethod::Sort
                            | ArrayMethod::ToReversed
                            | ArrayMethod::ToSorted
                            | ArrayMethod::With
                    ))
        }
        Host::ArrayIteration(method) => {
            // The iteration methods are functions of `Array.prototype` to find.
            typed && method != Iteration::FlatMap
        }
        Host::NumberMethod(_) => receiver.as_scalar().is_some_and(Word::is_number),
        Host::CollectionMethod(method) => method == CollectionMethod::Set && typed,
        Host::CollectionIterator(method) => {
            receiver.collection_kind().is_none()
                && !object.is_some_and(|o| o.has_real_prototypes())
                && matches!(method.receiver(receiver), Receiver::Valid)
        }
        Host::Date(_) => false,
        Host::RegExpMethod(_) => object.is_some_and(|o| o.is_regexp()),
        Host::BufferResize | Host::BufferTransfer { .. } => {
            object.is_some_and(|o| o.is_array_buffer())
        }
        Host::TypedSubarray => typed,
        // The shell's DataView.prototype holds the real methods; only a realm without
        // them has these as virtual ones.
        Host::DataViewAccess { .. } => {
            object.is_some_and(|o| o.is_data_view() && !o.has_real_data_view_members())
        }
        _ => false,
    };
    present.then_some(host)
}

pub(super) fn missing_intrinsic(receiver: &RuntimeValue, key: &RuntimeValue) -> bool {
    // A function object's missing methods are ordinary undefined properties.
    // Unlike typed arrays, it has no virtual members that need a script
    // function value as a stand-in. RegExp objects have a few named ones.
    if matches!(receiver,RuntimeValue::Object(o) if o.concrete_view_method(key)) {
        return false;
    }
    if receiver.date_value().is_some() && date::is_method_key(key) {
        return false;
    }
    // These are functions of `Uint8Array.prototype`; elsewhere they are absent.
    if ["setFromHex", "toHex", "setFromBase64", "toBase64"]
        .iter()
        .any(|name| is_key(key, name))
    {
        return false;
    }
    if let RuntimeValue::Object(object) = receiver
        && object.is_typed()
    {
        // With real prototypes, which every shell realm has, a name that is
        // not there is simply missing.
        return !object.has_typed_intrinsics();
    }
    if matches!(receiver, RuntimeValue::Object(o) if o.is_regexp()) && is_regexp_function_key(key) {
        return false;
    }
    // Callability alone does not imply Function.prototype is inherited.
    // In particular JSClass callbacks may have no call/apply property.
    matches!(virtual_method(receiver, key), Some(host) if !matches!(host, Host::Forward(_)))
}

fn is_key(key: &RuntimeValue, name: &str) -> bool {
    key.as_utf16()
        .is_some_and(|units| units.iter().copied().eq(name.encode_utf16()))
}

/// The `RegExp.prototype` methods that are functions despite also having a
/// call-site lowering.
fn is_regexp_function_key(key: &RuntimeValue) -> bool {
    is_key(key, "test") || is_key(key, "exec")
}

/// The typed array constructors. BigInt elements need BigInt values.
pub(super) fn typed_array_element(name: &str) -> Option<ElementType> {
    ElementType::ALL
        .into_iter()
        .find(|element| name.strip_suffix("Array") == Some(element.name()))
}

/// `DataView.prototype.get<Type>` and `set<Type>`. The BigInt ones need BigInt values.
fn data_view_access(key: &str) -> Option<Host> {
    let (set, name) = match key.strip_prefix("get") {
        Some(name) => (false, name),
        None => (true, key.strip_prefix("set")?),
    };
    let element = ElementType::ALL
        .into_iter()
        .find(|element| element.name() == name && *element != ElementType::Uint8Clamped)?;
    (!element.is_bigint()).then_some(Host::DataViewAccess { element, set })
}

/// The constructors a shell runs through their function objects, whose frames
/// convert the arguments and read `new.target.prototype` where the engine does.
pub(super) fn constructs_by_frame(name: &str) -> bool {
    matches!(name, "ArrayBuffer" | "DataView") || typed_array_element(name).is_some()
}

pub(super) fn is_buffer_constructor(name: &str) -> bool {
    matches!(name, "ArrayBuffer" | "DataView") || typed_array_element(name).is_some()
}

fn argument(args: &[RuntimeValue], index: usize) -> &RuntimeValue {
    const UNDEFINED: RuntimeValue = RuntimeValue::Scalar(Word::UNDEFINED);
    args.get(index).unwrap_or(&UNDEFINED)
}

fn text(value: &RuntimeValue) -> Arc<[u16]> {
    let RuntimeValue::String(units) = value.to_js_string() else {
        unreachable!("ToString produces a string")
    };
    units
}

fn string_error(
    runtime: &Runtime<'_>,
    site: Site<'_>,
    error: strings::StringError,
    range_message: &str,
) -> Error {
    match error {
        strings::StringError::RangeError => runtime.throw_range_error(range_message, site),
        strings::StringError::OutputTooLarge | strings::StringError::AllocationFailed => {
            Error::StringLimit
        }
    }
}

// Append already converted segments without repeatedly copying the prefix.
// Both limits apply before allocating a new rope node.
fn append_raw(prefix: &RuntimeValue, part: &RuntimeValue) -> Result<RuntimeValue, Error> {
    if part.is_symbol() {
        return Err(crate::interpreter::symbol_string_error());
    }
    let text = part.to_js_string();
    let length = text.string_len().ok_or(Error::Heap)?;
    if length > crate::interpreter::HOST_STRING_LIMIT
        || prefix.string_len().ok_or(Error::Heap)? > MAX_UNITS - length
    {
        return Err(Error::StringLimit);
    }
    if length == 0 {
        return Ok(prefix.clone());
    }
    let rope = prefix
        .clone()
        .into_rope()?
        .try_concat(&text.into_rope()?)
        .map_err(|_| Error::StringLimit)?;
    Ok(RuntimeValue::Rope(rope))
}

fn number_format_error(
    error: number_format::NumberFormatError,
    runtime: &Runtime<'_>,
    site: Site<'_>,
    range_message: &str,
) -> Error {
    match error {
        number_format::NumberFormatError::Range => runtime.throw_range_error(range_message, site),
        number_format::NumberFormatError::Unsupported => {
            Error::NumberFormat(number_format::NumberFormatError::Unsupported)
        }
    }
}

/// The call is named when there is a source text to name it from; the C API's
/// calls have none.
fn not_a_constructor(runtime: &Runtime<'_>, site: Site<'_>) -> Error {
    let text = call_text(site);
    let message = match text.is_empty() {
        true => "function is not a constructor".to_owned(),
        false => format!("function is not a constructor (evaluating '{text}')"),
    };
    runtime.throw_type_error(&message, site)
}

fn call_text(site: Site<'_>) -> String {
    String::from_utf16_lossy(site.text)
}

fn number_receiver_error(value: &RuntimeValue, runtime: &Runtime<'_>, site: Site<'_>) -> Error {
    let callee = site.callee_text();
    if value.as_scalar().is_some_and(Word::is_null) {
        return runtime.throw_type_error(
            &format!("null is not an object (evaluating '{callee}')"),
            site,
        );
    }
    if value.as_scalar().is_some_and(Word::is_undefined) {
        return runtime.throw_type_error(
            &format!("undefined is not an object (evaluating '{callee}')"),
            site,
        );
    }
    let call = call_text(site);
    runtime.throw_type_error(
        &format!("{callee} is not a function. (In '{call}', '{callee}' is undefined)"),
        site,
    )
}

fn regex_receiver_error(runtime: &Runtime<'_>, site: Site<'_>) -> Error {
    let callee = site.callee_text();
    let call = call_text(site);
    runtime.throw_type_error(
        &format!("{callee} is not a function. (In '{call}', '{callee}' is undefined)"),
        site,
    )
}

fn regexp_input(value: &RuntimeValue, offset: usize) -> Result<RegExpSubject, Error> {
    let text = value.intrinsic_string()?.ok_or(Error::Unsupported {
        offset,
        opcode: "op_call",
    })?;
    RegExpSubject::new(&text)
}

impl Builtin {
    pub(super) fn frame_name(self) -> Option<&'static str> {
        Some(match self.host {
            Host::Symbol(SymbolMethod::Create) => "Symbol",
            Host::TypedArray(kind) if self.construct => kind.constructor_name(),
            Host::BigInt => "BigInt",
            _ => return None,
        })
    }

    pub(super) fn call(
        self,
        args: &[RuntimeValue],
        print: &mut impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
        runtime: Runtime<'_>,
        source: &[u16],
        zone: &mut date::Zone,
    ) -> Result<RuntimeValue, Error> {
        // Array code reports a Date it cannot stringify without knowing the call.
        self.dispatch(args, print, runtime, source, zone)
            .map_err(|error| match error {
                Error::Unsupported {
                    opcode: "op_call", ..
                } => Error::Unsupported {
                    offset: self.offset,
                    opcode: "op_call",
                },
                error => error,
            })
    }

    fn dispatch(
        self,
        args: &[RuntimeValue],
        print: &mut impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
        runtime: Runtime<'_>,
        source: &[u16],
        zone: &mut date::Zone,
    ) -> Result<RuntimeValue, Error> {
        let first = argument(args, 0);
        let site = Site {
            offset: self.offset,
            text: source.get(self.call.0..self.call.1).unwrap_or_default(),
        };
        if let Host::Date(date) = self.host
            && !date.takes_receiver()
        {
            return date.call(self.offset, args, &runtime, site, zone);
        }
        if matches!(self.host, Host::String | Host::Number)
            && matches!(first, RuntimeValue::Object(o) if o.is_proxy())
        {
            return Err(Error::Unsupported {
                offset: self.offset,
                opcode: "Proxy operation",
            });
        }
        if let RuntimeValue::Object(proxy) = first
            && proxy.is_proxy()
        {
            match self.host {
                Host::ObjectSpreadKeys => return proxy.proxy_snapshot(false),
                Host::ObjectEnumerableKeys(_) => return proxy.proxy_snapshot(true),
                Host::ObjectKeyAllowed => return proxy.proxy_enumerable(args, site),
                _ => {}
            }
        }
        // Observe the original tags, before any string or object conversion.
        if let Host::Shell(op) = self.host {
            return Ok(op.call(args));
        }
        if let Host::RegexStep(step) = self.host {
            return runtime.regex_protocol_step(step, args, site);
        }
        if let Host::Replace(step) = self.host {
            // Replacement bypasses the generic rope flattener. Preserve
            // its catchable failure when resolving a physically impossible
            // UTF-16 view, without flattening inputs passed to user hooks.
            return runtime.replace_step(step, args, site).map_err(|error| {
                if matches!(error, Error::StringLimit)
                    && args.iter().any(|arg| {
                        matches!(arg, RuntimeValue::Rope(rope) if rope.len() > crate::rope::MAX_UTF16_VIEW_LENGTH)
                    })
                {
                    runtime.throw_range_error("Out of memory", site)
                } else {
                    error
                }
            });
        }
        if let Host::Agent(method) = self.host {
            return runtime.agent(method, args, site);
        }
        if let Host::Typed(op) = self.host {
            return runtime.typed_op(op, args, site);
        }
        if let Host::FunctionString = self.host {
            // Implicit ToString throws for Symbol. Avoid flattening ropes
            // before the dynamic source size and budget checks.
            if matches!(first, RuntimeValue::Object(_)) {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "Function intrinsic object conversion",
                });
            }
            return first.intrinsic_string()?.ok_or(Error::Heap);
        }
        if let Host::BorrowedSlice(step) = self.host {
            return step.run(args, &runtime, site);
        }
        if let Host::NumberCoerce = self.host {
            return runtime.number_value(first);
        }
        if let Host::BoxNumber = self.host {
            let word = first.as_scalar().ok_or(Error::Heap)?;
            return runtime.box_derived_scalar(word, argument(args, 1), argument(args, 2), false);
        }
        if let Host::BoxBoolean = self.host {
            let word = Word::from_bool(first.truthy());
            return runtime.box_derived_scalar(word, argument(args, 1), argument(args, 2), true);
        }
        if let Host::ClassHeritage = self.host {
            return runtime.class_heritage(first, argument(args, 1), argument(args, 2), site);
        }
        if let Host::CheckConstructorMember = self.host {
            return runtime.check_constructor_member(first, argument(args, 1), site);
        }
        if let Host::CheckFunctionMethod = self.host {
            if matches!(first, RuntimeValue::Object(obj) if obj.is_callback()) {
                return Ok(Word::UNDEFINED.into());
            }
            return Err(number_receiver_error(first, &runtime, site));
        }
        if let Host::ArrayLocaleLookup = self.host {
            let lookup = runtime.array_locale_lookup(argument(args, 1), first, site)?;
            return Ok(Word::from_bool(lookup).into());
        }
        if let Some((home, optional, single)) = match self.host {
            Host::HasMethod { home, optional } => Some((home, optional, false)),
            Host::HasSearchMethod { optional } => {
                Some((Some(PrototypeKind::Array), optional, true))
            }
            _ => None,
        } {
            let receiver = argument(args, 1);
            let concrete = if single
                && let RuntimeValue::Object(array) = receiver
                && array.has_array_storage()
                && runtime.array_search_stays_host(array, first)?
            {
                false
            } else if is_regexp_function_key(first)
                && !receiver.as_scalar().is_some_and(Word::is_undefined_or_null)
            {
                // These are real functions, so the property is read. Only an
                // untouched `test` of a RegExp runs inline.
                !matches!(receiver, RuntimeValue::Object(o)
                    if o.is_regexp()
                        && is_key(first, "test")
                        && runtime.pristine_regexp_test(o)?)
            } else {
                runtime.has_method(receiver, first, home, site)?
            };
            // An optional call must distinguish an absent property from a
            // virtual method, e.g. ({}).map?.() versus [].map?.(fn).
            let lookup = concrete
                || (receiver.date_value().is_some() && date::is_method_key(first))
                || matches!(receiver,RuntimeValue::Object(o) if o.concrete_view_method(first))
                || ((optional && !matches!(receiver, RuntimeValue::Object(o) if o.is_proxy())
                    || receiver.collection_kind().is_some())
                    && virtual_method(receiver, first).is_none());
            return Ok(Word::from_bool(lookup).into());
        }
        if let Host::CheckVirtualMethod = self.host {
            let key = argument(args, 1);
            // `pop` and `shift` are functions of `Array.prototype`; a spread call reads the
            // function and calls it like any other, and a missing one fails there.
            if !matches!(first,RuntimeValue::Object(o) if o.concrete_view_method(key))
                && let Some(host) = virtual_method(first, key)
                && !matches!(
                    host,
                    Host::ArrayMethod(ArrayMethod::Pop | ArrayMethod::Shift)
                )
                && !runtime.has_method(first, key, host.method_home(), site)?
            {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "op_call",
                });
            }
            return Ok(Word::UNDEFINED.into());
        }
        if let Host::ToNumber = self.host {
            return Ok(Word::from_number_purified(first.try_to_number()?).into());
        }
        if let Host::StringRepeatReceiver = self.host {
            if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                return Err(runtime.throw_type_error(
                    "String.prototype.repeat requires that |this| not be null or undefined",
                    site,
                ));
            }
            if let RuntimeValue::Object(object) = first
                && object.is_string_wrapper()
            {
                match object.boxed_primitive() {
                    Ok(Some(text)) => return Ok(text),
                    Ok(None) | Err(Error::Unsupported { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
            return Ok(first.clone());
        }
        if let Host::ConcatReceiver = self.host {
            if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                return Err(runtime.throw_type_error(
                    "String.prototype.concat requires that |this| not be null or undefined",
                    site,
                ));
            }
            if let RuntimeValue::Object(object) = first
                && object.is_string_wrapper()
            {
                match object.boxed_primitive() {
                    Ok(Some(text)) => return Ok(text),
                    Ok(None) | Err(Error::Unsupported { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
            return Ok(first.clone());
        }
        if let Host::PadReceiver(pad_start) = self.host {
            if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                let name = if pad_start { "padStart" } else { "padEnd" };
                return Err(runtime.throw_type_error(
                    &format!(
                        "String.prototype.{name} requires that |this| not be null or undefined"
                    ),
                    site,
                ));
            }
            if let RuntimeValue::Object(object) = first
                && object.is_string_wrapper()
            {
                match object.boxed_primitive() {
                    Ok(Some(text)) => return Ok(text),
                    Ok(None) | Err(Error::Unsupported { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
            return Ok(first.clone());
        }
        if let Host::HtmlReceiver(method) = self.host {
            if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                let message = format!(
                    "String.prototype.{} requires that |this| not be null or undefined",
                    method.name()
                );
                return Err(runtime.throw_type_error(&message, site));
            }
            return Ok(first.clone());
        }
        if let Host::StringMethodReceiver = self.host {
            if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                return Err(runtime.throw_type_error("Type error", site));
            }
            if let RuntimeValue::Object(object) = first
                && object.is_string_wrapper()
            {
                match object.boxed_primitive() {
                    Ok(Some(text)) => return Ok(text),
                    Ok(None) | Err(Error::Unsupported { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
            return Ok(first.clone());
        }
        if let Host::CheckMethod = self.host {
            if matches!(first, RuntimeValue::Object(o) if o.is_callback()) {
                return Ok(Word::UNDEFINED.into());
            }
            // Computed names may select a native method for which the VM
            // has no script function object. Never call undefined in its place.
            if first.as_scalar().is_some_and(Word::is_undefined)
                && let [_, receiver, key] = args
                && missing_intrinsic(receiver, key)
            {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "op_call",
                });
            }
            return Err(runtime.not_callable(site, first));
        }
        if let Host::ArrayIteration(method) = self.host {
            if !first.is_array() {
                if let RuntimeValue::Object(view) = first
                    && view.is_typed_array()
                {
                    // The typed array methods of this name have a loop of their own.
                    return match method {
                        Iteration::FlatMap => Err(Error::Unsupported {
                            offset: self.offset,
                            opcode: "op_call",
                        }),
                        _ => runtime.typed_callback_prepare(
                            view,
                            method.name(),
                            argument(args, 1),
                            site,
                        ),
                    };
                }
                if matches!(first,RuntimeValue::Object(o) if o.collection_kind().is_some()) {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                // An `ArrayBuffer` or `DataView` has none of these methods.
                return Err(number_receiver_error(first, &runtime, site));
            }
            if !matches!(argument(args,1),RuntimeValue::Object(o) if o.is_callback()) {
                return Err(runtime.throw_type_error(
                    &format!(
                        "Array.prototype.{} callback must be a function",
                        method.name()
                    ),
                    site,
                ));
            }
            let RuntimeValue::Object(receiver) = first else {
                unreachable!()
            };
            return receiver.get(&"length".encode_utf16().collect::<Vec<_>>());
        }
        if matches!(self.host, Host::StringMethod(StringMethod::Repeat))
            && let Some(length) = first.string_len()
        {
            let count = to_integer_or_infinity(argument(args, 1).try_to_number()?);
            if count < 0.0 || !count.is_finite() {
                return Err(runtime.throw_range_error(
                    "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity", site));
            }
            if first.is_rope()
                || count * length as f64 > crate::interpreter::MAX_FLAT_STRING_LENGTH as f64
            {
                return first.repeat_string(count);
            }
        }
        // Handle rope receivers and rope fillers for padStart/padEnd before
        // eager flattening so large ropes keep OOM vs StringLimit ordering
        // and slice only the needed filler prefix.
        if let Host::StringMethod(method @ (StringMethod::PadStart | StringMethod::PadEnd)) =
            self.host
            && let Some(length) = first.string_len()
            && (first.is_rope() || args.get(2).is_some_and(RuntimeValue::is_rope))
        {
            let max_length = to_length(argument(args, 1).try_to_number()?);
            if max_length <= length as f64 {
                return Ok(first.clone());
            }
            let fill = match args.get(2) {
                None => RuntimeValue::text(" "),
                Some(v) if v.as_scalar() == Some(Word::UNDEFINED) => RuntimeValue::text(" "),
                Some(v) => v.clone(),
            };
            let fill_len = fill.string_len().unwrap_or(0);
            if fill_len == 0 {
                return Ok(first.clone());
            }
            if max_length > i32::MAX as f64 {
                return Err(runtime.throw_range_error("Out of memory", site));
            }
            if max_length > MAX_UNITS as f64 {
                return Err(Error::StringLimit);
            }
            let target = max_length as usize;
            let fill_needed = target - length;
            let fill_rope = fill.into_rope()?;
            let filler = if fill_len >= fill_needed {
                fill_rope.slice(0, fill_needed).ok_or(Error::StringLimit)?
            } else {
                let repeats = fill_needed / fill_len;
                let rem = fill_needed % fill_len;
                let repeated = RuntimeValue::Rope(fill_rope.clone())
                    .repeat_string(repeats as f64)?
                    .into_rope()?;
                if rem == 0 {
                    repeated
                } else {
                    let tail = fill_rope.slice(0, rem).ok_or(Error::StringLimit)?;
                    repeated.try_concat(&tail).map_err(|_| Error::StringLimit)?
                }
            };
            let base = first.clone().into_rope()?;
            let combined = if matches!(method, StringMethod::PadStart) {
                filler.try_concat(&base)
            } else {
                base.try_concat(&filler)
            }
            .map_err(|_| Error::StringLimit)?;
            if target <= crate::interpreter::MAX_FLAT_STRING_LENGTH {
                let units = combined.flatten(target).map_err(|_| Error::StringLimit)?;
                return Ok(RuntimeValue::String(units.into()));
            }
            return Ok(RuntimeValue::Rope(combined));
        }
        // Slice ropes directly in O(log n) without flattening giant inputs.
        if let Host::StringMethod(
            method @ (StringMethod::Slice | StringMethod::Substring | StringMethod::Substr),
        ) = self.host
            && let RuntimeValue::Rope(rope) = first
        {
            let start = argument(args, 1).try_to_number()?;
            let second = args
                .get(2)
                .filter(|v| v.as_scalar() != Some(Word::UNDEFINED))
                .map(RuntimeValue::try_to_number)
                .transpose()?;
            let (from, to) = match method {
                StringMethod::Slice => strings::slice_range(rope.len(), start, second),
                StringMethod::Substring => strings::substring_range(rope.len(), start, second),
                StringMethod::Substr => strings::substr_range(rope.len(), start, second),
                _ => unreachable!(),
            };
            let sliced = rope.slice(from, to).unwrap_or_default();
            if sliced.len() <= crate::interpreter::MAX_FLAT_STRING_LENGTH {
                let units = sliced
                    .flatten(sliced.len())
                    .map_err(|_| Error::StringLimit)?;
                return Ok(RuntimeValue::String(units.into()));
            }
            return Ok(RuntimeValue::Rope(sliced));
        }
        // Code-unit and code-point access on ropes in O(log n) without flattening.
        if let Host::StringMethod(
            method @ (StringMethod::At
            | StringMethod::CharAt
            | StringMethod::CharCodeAt
            | StringMethod::CodePointAt),
        ) = self.host
            && let RuntimeValue::Rope(rope) = first
        {
            let index = to_integer_or_infinity(argument(args, 1).try_to_number()?);
            let len = rope.len() as f64;
            return Ok(match method {
                StringMethod::At => {
                    let pos = if index < 0.0 { len + index } else { index };
                    if pos >= 0.0 && pos < len {
                        RuntimeValue::String([rope.get(pos as usize).expect("in range")].into())
                    } else {
                        Word::UNDEFINED.into()
                    }
                }
                StringMethod::CharAt => {
                    if index >= 0.0 && index < len {
                        RuntimeValue::String([rope.get(index as usize).expect("in range")].into())
                    } else {
                        RuntimeValue::text("")
                    }
                }
                StringMethod::CharCodeAt => {
                    let code = if index >= 0.0 && index < len {
                        f64::from(rope.get(index as usize).expect("in range"))
                    } else {
                        f64::NAN
                    };
                    Word::from_number_purified(code).into()
                }
                StringMethod::CodePointAt => {
                    if index >= 0.0 && index < len {
                        let pos = index as usize;
                        let unit = rope.get(pos).expect("in range");
                        let cp = if (0xD800..=0xDBFF).contains(&unit)
                            && let Some(trail) = rope.get(pos + 1)
                            && (0xDC00..=0xDFFF).contains(&trail)
                        {
                            0x10000
                                + ((u32::from(unit) - 0xD800) << 10)
                                + (u32::from(trail) - 0xDC00)
                        } else {
                            u32::from(unit)
                        };
                        Word::from_u32(cp).into()
                    } else {
                        Word::UNDEFINED.into()
                    }
                }
                _ => unreachable!(),
            });
        }
        // Prefix/suffix and O(1) empty/impossible-length searches on ropes
        // without flattening giant haystacks.
        if let Host::StringMethod(
            method @ (StringMethod::StartsWith
            | StringMethod::EndsWith
            | StringMethod::IndexOf
            | StringMethod::LastIndexOf
            | StringMethod::Includes),
        ) = self.host
            && let Some(haystack_len) = first.string_len()
            && (first.is_rope() || args.get(1).is_some_and(RuntimeValue::is_rope))
        {
            let search = argument(args, 1);
            let search_len = search.string_len();
            let position = args
                .get(2)
                .filter(|v| v.as_scalar() != Some(Word::UNDEFINED))
                .map(RuntimeValue::try_to_number)
                .transpose()?;
            let clamp = |value: f64, limit: usize| -> usize {
                if value <= 0.0 {
                    0
                } else if value >= limit as f64 {
                    limit
                } else {
                    value as usize
                }
            };
            if let Some(search_len) = search_len {
                match method {
                    StringMethod::StartsWith => {
                        let start =
                            clamp(position.map_or(0.0, to_integer_or_infinity), haystack_len);
                        if haystack_len - start < search_len {
                            return Ok(Word::from_bool(false).into());
                        }
                        if search_len == 0 {
                            return Ok(Word::from_bool(true).into());
                        }
                        let slice = first
                            .clone()
                            .into_rope()?
                            .slice(start, start + search_len)
                            .ok_or(Error::StringLimit)?;
                        let matched = RuntimeValue::Rope(slice)
                            .eq_strings_bounded(search, crate::interpreter::HOST_STRING_LIMIT)?;
                        return Ok(Word::from_bool(matched).into());
                    }
                    StringMethod::EndsWith => {
                        let end = position.map_or(haystack_len, |v| {
                            clamp(to_integer_or_infinity(v), haystack_len)
                        });
                        if end < search_len {
                            return Ok(Word::from_bool(false).into());
                        }
                        if search_len == 0 {
                            return Ok(Word::from_bool(true).into());
                        }
                        let slice = first
                            .clone()
                            .into_rope()?
                            .slice(end - search_len, end)
                            .ok_or(Error::StringLimit)?;
                        let matched = RuntimeValue::Rope(slice)
                            .eq_strings_bounded(search, crate::interpreter::HOST_STRING_LIMIT)?;
                        return Ok(Word::from_bool(matched).into());
                    }
                    StringMethod::IndexOf => {
                        let start =
                            clamp(position.map_or(0.0, to_integer_or_infinity), haystack_len);
                        if search_len == 0 {
                            return Ok(Word::from_number_purified(start as f64).into());
                        }
                        if haystack_len - start < search_len {
                            return Ok(Word::from_number_purified(-1.0).into());
                        }
                    }
                    StringMethod::LastIndexOf => {
                        if haystack_len < search_len {
                            return Ok(Word::from_number_purified(-1.0).into());
                        }
                        if search_len == 0 {
                            let pos = position.map_or(f64::NAN, |v| {
                                if v.is_nan() {
                                    f64::NAN
                                } else {
                                    v.trunc() + 0.0
                                }
                            });
                            let found = if pos < 0.0 {
                                0
                            } else if pos.is_nan() || pos > haystack_len as f64 {
                                haystack_len
                            } else {
                                pos as usize
                            };
                            return Ok(Word::from_number_purified(found as f64).into());
                        }
                    }
                    StringMethod::Includes => {
                        let start =
                            clamp(position.map_or(0.0, to_integer_or_infinity), haystack_len);
                        if search_len == 0 {
                            return Ok(Word::from_bool(true).into());
                        }
                        if haystack_len - start < search_len {
                            return Ok(Word::from_bool(false).into());
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        // Bounded rope-aware trimming without flattening large rope bodies.
        if let Host::StringMethod(
            method @ (StringMethod::Trim | StringMethod::TrimStart | StringMethod::TrimEnd),
        ) = self.host
            && let RuntimeValue::Rope(rope) = first
        {
            let mut start = 0usize;
            let mut end = rope.len();
            let mut scanned = 0usize;
            if matches!(method, StringMethod::Trim | StringMethod::TrimStart) {
                while start < end {
                    if scanned >= crate::interpreter::HOST_STRING_LIMIT {
                        return Err(Error::StringLimit);
                    }
                    scanned += 1;
                    if !strings::is_ecmascript_whitespace(rope.get(start).expect("in range")) {
                        break;
                    }
                    start += 1;
                }
            }
            if matches!(method, StringMethod::Trim | StringMethod::TrimEnd) {
                while end > start {
                    if scanned >= crate::interpreter::HOST_STRING_LIMIT {
                        return Err(Error::StringLimit);
                    }
                    scanned += 1;
                    if !strings::is_ecmascript_whitespace(rope.get(end - 1).expect("in range")) {
                        break;
                    }
                    end -= 1;
                }
            }
            let trimmed = rope.slice(start, end).unwrap_or_default();
            if trimmed.len() <= crate::interpreter::MAX_FLAT_STRING_LENGTH {
                let units = trimmed
                    .flatten(trimmed.len())
                    .map_err(|_| Error::StringLimit)?;
                return Ok(RuntimeValue::String(units.into()));
            }
            return Ok(RuntimeValue::Rope(trimmed));
        }
        // The search value is compared by identity or code unit, without
        // flattening it. A fromIndex argument still needs numeric coercion.
        let array_search = matches!(
            self.host,
            Host::StringMethod(
                StringMethod::Includes | StringMethod::IndexOf | StringMethod::LastIndexOf
            )
        ) && matches!(args.get(2), None | Some(RuntimeValue::Scalar(_)))
            && first.is_array();
        // Host methods use slices. Never pass a rope into a conversion
        // that assumes flat string storage. Print has its own bounded sink.
        let mut flat;
        let args = if !array_search
            && !matches!(
                self.host,
                Host::Print
                    | Host::Describe
                    | Host::IsRope
                    | Host::Is8BitString
                    | Host::HasCustomProperties
                    | Host::HeapSize
                    | Host::GetRandomSeed
                    | Host::SetRandomSeed
                    | Host::CallerSourceOrigin
                    | Host::JscStack
                    | Host::CreateHeapBigInt
                    | Host::IsHeapBigInt
                    | Host::CollectGarbage(_)
                    | Host::MathRandom
                    | Host::SumPrecise
                    // `Symbol(rope)` keeps the rope as the description, and
                    // `Symbol.for` and `Symbol.keyFor` bound their own reads.
                    | Host::Symbol(_)
                    | Host::NoteComputedName
                    | Host::PrintHook
                    | Host::PrintPrefix
                    | Host::SumPrecisePrepare
                    | Host::SumPreciseAdd
                    | Host::SumPreciseCompute
                    | Host::Json(_)
                    | Host::ArrayMethod(ArrayMethod::Join)
                    | Host::ArrayLocaleLength
                    | Host::ArrayLocaleDefault
                    | Host::CheckLocaleStringMethod
                    | Host::ArrayJoinLength
                    | Host::ArrayJoinString
                    | Host::ArrayAtReceiver
                    | Host::ArrayAtLength
                    | Host::ArrayAtIndex
                    | Host::ArrayIncludesReceiver
                    | Host::ArrayIncludesLength
                    | Host::ArrayIncludesFromIndex
                    | Host::TypedIncludesNeedsScript
                    | Host::TypedIndexOfNeedsScript
                    | Host::TypedMethodNeedsScript(_)
                    | Host::ArrayIndexOfReceiver
                    | Host::ArrayLastIndexFrom
                    | Host::SameValueZero
                    | Host::Object(ObjectMethod::Is)
                    | Host::ApplyArgument
                    | Host::ApplyArgumentPresent
                    | Host::ArraySearchLimit
                    | Host::NeedsGenericSearch
                    | Host::ArrayPredicateReceiver(_)
                    | Host::PredicateCallbackCheck(_)
                    | Host::StringMethodReceiver
                    | Host::PadReceiver(_)
                    | Host::HtmlReceiver(_)
                    | Host::ConcatReceiver
                    | Host::DerivedString
                    // `test` and `exec` read a long rope through its leaves.
                    | Host::RegExpTestReceiver
                    | Host::RegExpTestDirect
                    | Host::RegExpExecReceiver
                    | Host::RegExpStringNeedsConversion
                    | Host::RegExpStringInput
                    | Host::RegExpTestSkipsExec
                    | Host::RegExpTestResult
                    | Host::RegExpTestBuiltin
                    | Host::RegExpMethod(_)
                    | Host::CreateStringIterator
                    | Host::StringRepeatReceiver
                    | Host::ToNumber
                    | Host::WeakMethod(..)
                    | Host::WeakReference(_)
                    | Host::StackOp(_)
                    | Host::SuppressError
                    | Host::ErrorString
                    | Host::RawAppend
                    | Host::RawFinish
                    | Host::ToStringValue
                    | Host::ToStringSymbolCheck
                    | Host::IsUndefined
                    | Host::BoxNumber
                    | Host::BoxBoolean
                    | Host::BoxingKind
                    | Host::ApplyFirstArgument
                    | Host::BigInt
                    | Host::BigIntAsIntN
                    | Host::BigIntAsUintN
                    | Host::ToIndex
                    | Host::BigIntDefaultString
                    | Host::ToBigInt
                    | Host::IntlIsString
                    | Host::IntlIsObject
                    | Host::IntlIsLocale
                    | Host::IntlSingleLocale
                    | Host::IntlToObject
                    | Host::IntlListLength
                    | Host::IntlCanonicalize
                    | Host::IntlIsStringOrObject
                    | Host::IntlCollator(_)
                    | Host::IntlService(..)
                    | Host::IntlNumberCreate
                    | Host::IntlNumberMethod(_)
                    | Host::IntlDateTimeCreate(_)
                    | Host::IntlDateTimeMethod(_)
                    | Host::IntlNumberOption(_)
                    | Host::IntlLocaleCreate
                    | Host::IntlLocaleGet(_)
                    | Host::Temporal(_)
            )
            && args.iter().any(RuntimeValue::is_rope)
        {
            flat = Vec::with_capacity(args.len());
            let mut remaining = crate::interpreter::HOST_STRING_LIMIT;
            for arg in args {
                if let RuntimeValue::Rope(rope) = arg {
                    if rope.len() > crate::rope::MAX_UTF16_VIEW_LENGTH {
                        return Err(runtime.throw_range_error("Out of memory", site));
                    }
                    let units = rope.flatten(remaining).map_err(|_| Error::StringLimit)?;
                    remaining -= units.len();
                    flat.push(RuntimeValue::String(units.into()));
                } else {
                    flat.push(arg.clone());
                }
            }
            &flat[..]
        } else {
            args
        };
        let first = argument(args, 0);
        // The names of these methods belong to other receivers too: the typed arrays
        // are told apart here, by what the receiver is.
        if let Some(method) = typed_method(self.host)
            && let RuntimeValue::Object(view) = first
            && view.is_typed_array()
        {
            // A property the script gave the view is the callee instead.
            if view.defines_method(method.name())? {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "op_call",
                });
            }
            return runtime.typed_array_method(method, view, &args[1..], site);
        }
        // A string method of a String object works on the string it holds.
        let boxed_receiver;
        let args = match first {
            RuntimeValue::Object(object)
                if matches!(self.host, Host::StringMethod(_)) && object.is_string_wrapper() =>
            {
                let mut copy = args.to_vec();
                if let Some(text) = object.boxed_primitive()? {
                    copy[0] = text;
                }
                boxed_receiver = copy;
                &boxed_receiver[..]
            }
            _ => args,
        };
        if let Host::ArrayNext(step) = self.host {
            return runtime.array_next_step(step, args);
        }
        if let Host::Uint8Option(function, step) = self.host {
            return runtime.uint8_option_step(function, step, args, site);
        }
        if let Host::Uint8Call(function) = self.host {
            use crate::interpreter::Uint8Function as F;
            let rest = &args[1..];
            let view = match function {
                F::FromBase64 => return runtime.uint8_from_base64(rest, site),
                F::FromHex => return runtime.uint8_from_hex(rest, site),
                _ => match first {
                    RuntimeValue::Object(view) if view.is_uint8_array() => view,
                    _ => {
                        let message = format!(
                            "Uint8Array.prototype.{} requires that |this| be a Uint8Array",
                            function.name()
                        );
                        return Err(runtime.throw_type_error(&message, site));
                    }
                },
            };
            return match function {
                F::ToHex => runtime.uint8_hex_method(HexMethod::ToHex, view, rest, site),
                F::SetFromHex => runtime.uint8_hex_method(HexMethod::SetFromHex, view, rest, site),
                F::ToBase64 => runtime.uint8_to_base64(view, rest, site),
                _ => runtime.uint8_set_from_base64(view, rest, site),
            };
        }
        if let Some(error) = symbol_conversion_error(self.host, args) {
            return Err(error);
        }
        if matches!(self.host, Host::Print) {
            // A custom string conversion can ignore the backing buffer entirely.
            // The host sink cannot invoke it, even when the view is detached.
            RuntimeValue::reject_typed_print_hooks(args)?;
        }
        if converts_to_long_text(self.host, args) {
            return Err(Error::StringLimit);
        }
        if let Some(error) = out_of_bounds_view_conversion(self.host, args) {
            return Err(error);
        }
        if converts_dates_to_strings(self.host, args) {
            return Err(Error::Unsupported {
                offset: self.offset,
                opcode: "op_call",
            });
        }
        // A WebAssembly.Global argument converts to the value its valueOf returns.
        let unwrapped = unwrap_globals(self.host, args)?;
        let args = unwrapped.as_deref().unwrap_or(args);
        let first = argument(args, 0);
        // Unlike the globals, Number predicates never coerce the argument.
        let number_value = || first.as_scalar().and_then(Word::as_number);
        let result = match self.host {
            Host::Shell(_) => unreachable!("shell intrinsics handled before coercion"),
            Host::CollectGarbage(scope) => {
                Word::from_number_purified(runtime.collect_garbage(scope)? as f64)
            }
            Host::TransferArrayBuffer => {
                if self.construct {
                    return Err(not_a_constructor(&runtime, site));
                }
                return runtime.shell_transfer_array_buffer(args, site);
            }
            Host::DollarGlobalObjectFor => {
                if self.construct {
                    return Err(not_a_constructor(&runtime, site));
                }
                let Some(first) = args.first() else {
                    return Err(runtime.throw_error("Error", "Not enough arguments", site));
                };
                return runtime.global_object_for(first);
            }
            Host::DollarEvalFunction => {
                return runtime.eval_script_function_for_global(first, site);
            }
            Host::DollarEvalScriptReceiver => {
                let name = match first.as_scalar() {
                    Some(word) if word.is_null() => Some("null"),
                    Some(word) if word.is_undefined() => Some("undefined"),
                    _ => None,
                };
                if let Some(name) = name {
                    return Err(runtime.throw_type_error(
                        &format!("{name} is not an object (evaluating '{}')", call_text(site)),
                        site,
                    ));
                }
                return Ok(first.clone());
            }
            Host::Describe => {
                if self.construct {
                    return Err(not_a_constructor(&runtime, site));
                }
                return runtime.describe(args, site);
            }
            Host::IsRope => {
                return Ok(Word::from_bool(runtime.is_rope(args.first())).into());
            }
            Host::Is8BitString => {
                return Ok(Word::from_bool(runtime.is_8bit_string(args.first())).into());
            }
            Host::HasCustomProperties => {
                return Ok(Word::from_bool(runtime.has_custom_properties(args.first())?).into());
            }
            Host::HeapSize => {
                return Ok(Word::from_number_purified(runtime.heap_size()? as f64).into());
            }
            Host::GetRandomSeed => {
                return Ok(Word::from_number_purified(f64::from(runtime.get_random_seed())).into());
            }
            Host::SetRandomSeed => return runtime.set_random_seed_from_args(args),
            Host::CallerSourceOrigin => return Ok(Word::NULL.into()),
            Host::JscStack => return Ok(Word::UNDEFINED.into()),
            Host::OptimizeNextInvocation => {
                return runtime.optimize_next_invocation(args.first());
            }
            Host::NoOsrExitFuzzing => return runtime.no_osr_exit_fuzzing(args.first()),
            Host::CreateHeapBigInt => {
                let undefined: RuntimeValue = Word::UNDEFINED.into();
                let value = args.first().unwrap_or(&undefined);
                return Ok(crate::interpreter::bigint::make(
                    crate::interpreter::bigint::to_bigint(value)?,
                ));
            }
            Host::IsHeapBigInt => {
                return Ok(
                    Word::from_bool(matches!(args.first(), Some(RuntimeValue::BigInt(_)))).into(),
                );
            }
            Host::Print => {
                print(&date::printable(self.offset, args, zone)?)?;
                Word::UNDEFINED
            }
            Host::Date(date) => {
                // A Date method on anything else is not a function there.
                if date.takes_receiver() && first.date_value().is_none() {
                    return Err(number_receiver_error(first, &runtime, site));
                }
                return date.call(self.offset, args, &runtime, site, zone);
            }
            Host::String if self.construct => {
                return runtime.construct_string(args, true, self.offset, None);
            }
            Host::String if matches!(first, RuntimeValue::Object(_)) => {
                return Ok(first
                    .intrinsic_string()?
                    .unwrap_or_else(|| first.to_js_string()));
            }
            Host::String => {
                // `String(symbol)` is the one conversion that accepts a
                // symbol, and it fails where `Symbol::toString` does.
                if let Some(RuntimeValue::Symbol(symbol)) = args.first() {
                    return symbol
                        .symbol_text()
                        .map_err(|_| runtime.throw_range_error("Out of memory", site));
                }
                return Ok(args
                    .first()
                    .map_or_else(|| RuntimeValue::text(""), RuntimeValue::to_js_string));
            }
            Host::StringFromCharCode => {
                let values = args
                    .iter()
                    .map(RuntimeValue::try_to_number)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let units = strings::from_char_code(&values).map_err(|error| {
                    string_error(
                        &runtime,
                        site,
                        error,
                        "Arguments contain a value that is out of range of code points",
                    )
                })?;
                if units.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                return Ok(RuntimeValue::String(units.into()));
            }
            Host::StringFromCodePoint => {
                let values = args
                    .iter()
                    .map(RuntimeValue::try_to_number)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let units = strings::from_code_point(&values).map_err(|error| {
                    string_error(
                        &runtime,
                        site,
                        error,
                        "Arguments contain a value that is out of range of code points",
                    )
                })?;
                if units.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                return Ok(RuntimeValue::String(units.into()));
            }
            Host::RawAppend => return append_raw(first, argument(args, 1)),
            Host::RawFinish => {
                return Ok(RuntimeValue::String(
                    first.try_string_units(MAX_UNITS)?.into_owned().into(),
                ));
            }
            Host::Number => return runtime.construct_number(args, self.construct, None),
            Host::Boolean => return runtime.construct_boolean(args, self.construct, None),
            Host::BigInt => {
                if self.construct {
                    return Err(not_a_constructor(&runtime, site));
                }
                let value = crate::interpreter::bigint::convert(argument(args, 0))?;
                return Ok(crate::interpreter::bigint::make(value));
            }
            Host::ToIndex => {
                let bits = crate::interpreter::bigint::to_index(first)?;
                return Ok(Word::from_number_purified(bits as f64).into());
            }
            Host::BigIntDefaultString => {
                return runtime.bigint_default_string(first, site);
            }
            Host::ToBigInt => {
                let value = crate::interpreter::bigint::to_bigint(first)?;
                return Ok(crate::interpreter::bigint::make(value));
            }
            Host::BigIntAsIntN | Host::BigIntAsUintN => {
                let bits = crate::interpreter::bigint::to_index(argument(args, 0))?;
                let value = crate::interpreter::bigint::to_bigint(argument(args, 1))?;
                let signed = matches!(self.host, Host::BigIntAsIntN);
                return Ok(crate::interpreter::bigint::make(
                    crate::interpreter::bigint::as_int_n(bits, &value, signed)?,
                ));
            }
            Host::Uri(builtin) => return uri::call(builtin, args, &runtime, site),
            Host::MathRandom => Word::from_number_purified(runtime.random()),
            Host::Math(math) => {
                if math.consumed_args(args).iter().any(RuntimeValue::is_bigint) {
                    return Err(Error::BigIntType(
                        crate::interpreter::bigint::TO_NUMBER_MESSAGE,
                    ));
                }
                math_builtins::apply(math, args)
            }
            Host::Array => return runtime.construct_array(args, self.offset),
            Host::ArrayCursorIndex => return runtime.array_cursor_index(first),
            Host::AdvanceBorrowedArray => {
                return runtime.advance_borrowed_array(first, argument(args, 1), argument(args, 2));
            }
            Host::BoundTarget => return runtime.bound_target(first),
            Host::IsOrdinaryInstance => Word::from_bool(runtime.ordinary_instance_method(first)),
            Host::ClassInstanceHook => return Ok(runtime.class_instance_hook(first)),
            Host::InstanceofNotCallable => return Err(runtime.instance_not_callable(site)),
            Host::InstanceofHookNotCallable => {
                return Err(runtime.instance_hook_not_callable(site));
            }
            Host::FunctionToString => return runtime.function_to_string(first, site),
            Host::BindFunction => return runtime.bind_function(args),
            Host::NoteComputedName => {
                runtime.note_computed_name(args)?;
                Word::UNDEFINED
            }
            Host::PrintHook => Word::from_bool(first.is_print_hook()?),
            Host::PrintPrefix => {
                // Formatting is what throws for a symbol, as the print will.
                for value in date::printable(self.offset, args, zone)?.iter() {
                    value.try_display(crate::interpreter::HOST_STRING_LIMIT)?;
                }
                Word::UNDEFINED
            }
            Host::WeakReference(op) => return runtime.weak_reference(op, args, site),
            Host::StackOp(op) => return runtime.stack_op(op, args, site),
            Host::IteratorOp(op) => return runtime.iterator_op(op, args, site),
            Host::IteratorCursorMode => {
                return runtime.iterator_cursor_mode(first, argument(args, 1));
            }
            Host::ImportCheck(step) => return step.run(first, &runtime, site),
            Host::IteratorError(message) => return Err(runtime.throw_type_error(message, site)),
            Host::ArraySpreadLimit => {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "array spread materialization limit",
                });
            }
            Host::ArrayFromRest => {
                return runtime.array_from_rest(
                    first,
                    argument(args, 1),
                    argument(args, 2),
                    self.offset,
                );
            }
            Host::SpliceRest => return first.array_splice_rest(argument(args, 1)),
            Host::ConcatRest => return first.array_concat_rest(argument(args, 1)),
            Host::CustomArrayConstructor => {
                Word::from_bool(runtime.array_factory_constructor(first)?)
            }
            Host::ArrayFromTypedIndex => {
                let RuntimeValue::Object(target) = first else {
                    return Err(Error::Heap);
                };
                let Some(length) = target.typed_array_length() else {
                    return Ok(Word::FALSE.into());
                };
                let index = argument(args, 1)
                    .as_scalar()
                    .and_then(Word::get_u32)
                    .ok_or(Error::Heap)?;
                if u64::from(index) >= length {
                    return Err(runtime.throw_type_error(&format!("Attempting to store out-of-bounds property on a typed array at index: {index}"),site));
                }
                Word::TRUE
            }
            Host::ArrayFromIteratorError => return Err(runtime.array_from_iterator_error(site)),
            Host::ArrayFromPrepare => {
                return runtime.array_from_prepare(first, argument(args, 1), site);
            }
            Host::ArrayFromLength => return runtime.array_from_length(first),
            Host::ArrayFromLimit => {
                return runtime.array_from_limit(first, argument(args, 1), argument(args, 2));
            }
            Host::Prototype(kind) => return runtime.prototype_object(kind),
            Host::ObjectPrototype(method) => {
                return runtime.object_prototype_method(method, args, site);
            }
            Host::ObjectValue => return runtime.construct_object(args.first(), self.offset),
            Host::IntlIsString => Word::from_bool(runtime.intl_is_string(first)),
            Host::IntlIsObject => Word::from_bool(runtime.intl_is_object(first)),
            Host::IntlIsLocale => Word::from_bool(runtime.intl_is_locale(first)),
            Host::IntlSingleLocale => {
                return Ok(match runtime.intl_single_locale(first)? {
                    Some(text) => RuntimeValue::text(&text),
                    None => Word::UNDEFINED.into(),
                });
            }
            Host::IntlToObject => return runtime.intl_to_object(first, site),
            Host::IntlListLength => return runtime.intl_list_length(first, site),
            Host::IntlCanonicalize => return runtime.intl_canonicalize(first, site),
            Host::IntlIsStringOrObject => Word::from_bool(runtime.intl_is_string_or_object(first)),
            Host::IntlCollator(name) => return runtime.intl_collator_method(name, args, site),
            Host::IntlService(service, name) => {
                return runtime.intl_service(service, name, args, site);
            }
            Host::IntlNumberCreate => return runtime.intl_number_create(args, site),
            Host::IntlNumberOption(name) => return runtime.intl_number_option(name, args, site),
            Host::IntlNumberMethod(name) => return runtime.intl_number_method(name, args, site),
            Host::IntlDateTimeCreate(defaults) => {
                return runtime.intl_datetime_create(args, defaults, site);
            }
            Host::IntlDateTimeMethod(name) => {
                return runtime.intl_datetime_method(name, args, site);
            }
            Host::IntlLocaleCreate => return runtime.intl_locale_create(args, site),
            Host::IntlLocaleGet(name) => return runtime.intl_locale_get(name, first, site),
            Host::Temporal(op) => return runtime.temporal_op(op, args, site),
            Host::DerivedObject => return runtime.derived_object(first, argument(args, 1)),
            Host::DerivedString => {
                return runtime.derived_string(
                    first,
                    argument(args, 1),
                    argument(args, 2),
                    self.offset,
                );
            }
            Host::CreateStringIterator => return runtime.string_iterator(first, site),
            Host::FinishNamespace(deferred) => return runtime.finish_namespace(first, deferred),
            Host::WasmModule(step) => return runtime.wasm_module_step(step, args, site),
            Host::ScriptBinding => return runtime.script_binding(first),
            Host::CheckScriptBinding(write) => {
                return runtime.check_script_binding(first, argument(args, 1), write, site);
            }
            // The interpreter reads the name from the caller's constants.
            Host::ReadGlobal { .. } => return Err(Error::Heap),
            Host::ValidateLexical(conflict) => {
                return runtime.validate_lexical(first, conflict, site);
            }
            Host::DefineLexical(mutable) => {
                return runtime.define_lexical(first, args.get(1), mutable);
            }
            Host::GlobalDeclaration {
                function,
                annex,
                allow_lexical_shadow,
            } => {
                return runtime.global_declaration(
                    first,
                    function,
                    annex,
                    allow_lexical_shadow,
                    site,
                );
            }
            Host::DynamicPrototype {
                asynchronous,
                generator,
            } => {
                return runtime.dynamic_prototype(
                    first,
                    argument(args, 1),
                    argument(args, 2),
                    asynchronous,
                    generator,
                );
            }
            Host::LiteralPrototype => {
                let proto = argument(args, 1);
                if matches!(proto, RuntimeValue::Object(_))
                    || proto.as_scalar().is_some_and(Word::is_null)
                {
                    return runtime.object_method(ObjectMethod::SetPrototypeOf, args, site);
                }
                return Ok(first.clone());
            }
            Host::Object(method) => {
                return runtime.object_method(method, args, site);
            }
            Host::Reflect(method) => return reflect_call(method, args, &runtime, site),
            Host::ReflectSetNeedsNumber => return runtime.reflect_set_needs_number(args),
            Host::ReflectSetNeedsElement => return runtime.reflect_set_needs_element(args),
            Host::ReflectKeyTarget(method) => {
                return runtime.reflect_key_target(method, first, site);
            }
            Host::ReflectApply => return runtime.reflect_apply_target(args, self.construct, site),
            Host::ReflectConstruct => {
                return runtime.reflect_construct_target(args, self.construct, site);
            }
            Host::PlainArguments => Word::from_bool(matches!(first,
                RuntimeValue::Object(obj) if obj.has_array_storage() && obj.plain_arguments()?
            )),
            Host::ArgumentCount => {
                return Ok(Word::from_u32(runtime.argument_count(first, site)?).into());
            }
            Host::Json(method) => {
                let call = source.get(self.call.0..self.call.1).unwrap_or_default();
                return json_builtins::call(method, args, runtime, self.offset, call);
            }
            Host::ParseInt => {
                let input = text(first);
                let radix = numeric::to_int32(argument(args, 1).try_to_number()?);
                Word::from_number_purified(number::parse_int(&input, radix))
            }
            Host::ParseFloat => {
                // Numeric inputs round-trip through ToString except that -0
                // becomes "0". Avoid formatting and parsing them again.
                let n =
                    number_value().map_or_else(|| number::parse_float(&text(first)), |n| n + 0.0);
                Word::from_number_purified(n)
            }
            Host::IsNaN => {
                let number = first.try_to_number()?;
                Word::from_bool(number.is_nan())
            }
            Host::IsFinite => {
                let number = first.try_to_number()?;
                Word::from_bool(number.is_finite())
            }
            Host::NumberIsNaN => Word::from_bool(number_value().is_some_and(f64::is_nan)),
            Host::NumberIsFinite => Word::from_bool(number_value().is_some_and(f64::is_finite)),
            Host::NumberIsInteger => {
                Word::from_bool(number_value().is_some_and(numeric::is_integer))
            }
            Host::NumberIsSafeInteger => {
                Word::from_bool(number_value().is_some_and(numeric::is_safe_integer))
            }
            Host::CheckSymbolMethod => return runtime.check_symbol_method(first, site),
            Host::CheckSplitMethod => return runtime.check_split_method(first, site),
            Host::CheckReplaceMethod => return runtime.check_replace_method(first, site),
            Host::IsBuiltInRegExp => {
                return Ok(Word::from_bool(first.is_regexp()).into());
            }
            Host::HasGlobalFlag => return runtime.has_global_flag(first),
            Host::ArrayIteration(_)
            | Host::HasMethod { .. }
            | Host::ArrayLocaleLookup
            | Host::HasSearchMethod { .. }
            | Host::CheckMethod
            | Host::RegexStep(_)
            | Host::Replace(_)
            | Host::Agent(_)
            | Host::FunctionString
            | Host::BorrowedSlice(_)
            | Host::ClassHeritage
            | Host::NumberCoerce
            | Host::BoxNumber
            | Host::BoxBoolean
            | Host::CheckVirtualMethod
            | Host::StringMethodReceiver
            | Host::PadReceiver(_)
            | Host::HtmlReceiver(_)
            | Host::ConcatReceiver
            | Host::StringRepeatReceiver
            | Host::ToNumber
            | Host::CheckConstructorMember
            | Host::Forward(_)
            | Host::CheckFunctionMethod => unreachable!(),
            Host::Typed(_) => unreachable!(),
            Host::TypedIteration(step) => {
                return runtime.typed_callback_step(step, args, site);
            }
            Host::NeedsGenericSearch => {
                let generic = match first {
                    RuntimeValue::Object(obj) if obj.is_proxy() => obj.proxy_is_array()?,
                    RuntimeValue::Object(obj) if obj.is_array()? => {
                        !obj.plain_search(args.get(2))?
                    }
                    _ => false,
                };
                Word::from_bool(generic)
            }
            Host::IsArray => {
                if let RuntimeValue::Object(obj) = first
                    && obj.is_proxy()
                {
                    return Ok(Word::from_bool(obj.proxy_is_array_with_revoked(
                        "Array.isArray cannot be called on a Proxy that has been revoked",
                    )?)
                    .into());
                }
                Word::from_bool(first.is_array())
            }
            Host::ArrayPushList => {
                if !first.is_array() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return first.array_push_list(argument(args, 1));
            }
            Host::ArrayWithFast => {
                return first.array_with_fast(argument(args, 1), argument(args, 2));
            }
            Host::ArrayToSplicedFast => {
                return first.array_to_spliced_fast(argument(args, 1));
            }
            Host::ArrayToSplicedArgs => {
                return first.array_to_spliced_fast_args(&args[1..]);
            }
            Host::ArrayFlatMapPlain => {
                // The length of a plain array of the realm with the default species, when the
                // callback can be called; anything else is `undefined`, and the function runs.
                if let RuntimeValue::Object(array) = first
                    && array.has_array_storage()
                    && !array.is_proxy()
                    && matches!(argument(args, 1), RuntimeValue::Object(f) if f.is_callback())
                    && array.plain_search_array()?
                    && runtime.plain_array_copy(array)?
                {
                    return Ok(Word::from_number_purified(f64::from(array.array_length()?)).into());
                }
                Word::UNDEFINED
            }
            Host::ArrayFlatAppend => {
                return first.array_flat_append(argument(args, 1), argument(args, 2));
            }
            Host::ArrayFlatFast => {
                if let RuntimeValue::Object(array) = first
                    && array.has_array_storage()
                    && !array.is_proxy()
                    && runtime.plain_array_copy(array)?
                {
                    return first.array_flat_fast(argument(args, 1));
                }
                Word::UNDEFINED
            }
            Host::ArrayToSplicedPlan => {
                if !first.is_array() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return first.array_to_spliced_plan(
                    argument(args, 1),
                    argument(args, 2),
                    argument(args, 3),
                );
            }
            Host::ArrayUnshiftList => {
                if !first.is_array() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return first.array_unshift_list(argument(args, 1));
            }
            Host::ArrayMethod(method) => {
                if !first.is_array() {
                    // The loop of `sort` and `toSorted` takes every object that is not an
                    // array, so this is a comparator that it cannot call: the TypeError that
                    // comes before the receiver is looked at.
                    if let ArrayMethod::Sort | ArrayMethod::ToSorted = method {
                        first.check_sort_comparator(
                            args.get(1),
                            matches!(method, ArrayMethod::Sort),
                        )?;
                    }
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return match method {
                    ArrayMethod::Push => first.array_push(&args[1..]),
                    ArrayMethod::Pop => first.array_pop(),
                    ArrayMethod::Shift => first.array_shift(),
                    ArrayMethod::Unshift => first.array_unshift(&args[1..]),
                    ArrayMethod::Join => first.array_join(&args[1..]),
                    ArrayMethod::Reverse => first.array_reverse(),
                    ArrayMethod::Fill => first.array_fill(&args[1..]),
                    ArrayMethod::CopyWithin => first.array_copy_within(&args[1..]),
                    ArrayMethod::Splice => first.array_splice(&args[1..]),
                    ArrayMethod::Sort => first.array_sort(&args[1..]),
                    ArrayMethod::ToReversed => first.array_to_reversed(&args[1..]),
                    ArrayMethod::ToSpliced => first.array_to_spliced(&args[1..]),
                    ArrayMethod::With => first.array_with(&args[1..]),
                    ArrayMethod::ToSorted => first.array_to_sorted(&args[1..]),
                    ArrayMethod::Flat => first.array_flat(&args[1..]),
                    ArrayMethod::ToLocaleString => Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    }),
                };
            }
            Host::ArrayLocaleLength => {
                // A typed array was validated by its own method, which reads the length once.
                if let RuntimeValue::Object(view) = first
                    && let Some(length) = view.typed_array_length()
                {
                    if length > u64::from(MAX_LOCALE_ELEMENTS) {
                        return Err(Error::StringLimit);
                    }
                    return Ok(Word::from_u32(length as u32).into());
                }
                if !first.is_array() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                let RuntimeValue::Object(object) = first else {
                    unreachable!("array check above");
                };
                let length = object.array_length()?;
                if length > MAX_LOCALE_ELEMENTS {
                    return Err(Error::StringLimit);
                }
                Word::from_u32(length)
            }
            Host::ArrayLocaleDefault => {
                if first.is_array() {
                    return first.array_join(&[]);
                }
                if let RuntimeValue::Symbol(symbol) = first {
                    return symbol
                        .symbol_text()
                        .map_err(|_| runtime.throw_range_error("Out of memory", site));
                }
                let text = runtime.regexp_string(first, site)?;
                let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                return Ok(RuntimeValue::String(units.into_owned().into()));
            }
            Host::CheckLocaleStringMethod => {
                let callable = match first {
                    RuntimeValue::Object(object) => object.is_callable()?,
                    _ => false,
                };
                if !callable {
                    return Err(runtime.throw_type_error("toLocaleString is not callable", site));
                }
                Word::UNDEFINED
            }
            Host::ArrayJoinLength => {
                let length = to_length(first.try_to_number()?);
                if length > f64::from(MAX_JOIN_ELEMENTS) {
                    return Err(Error::StringLimit);
                }
                Word::from_u32(length as u32)
            }
            Host::ArrayAtReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        "Array.prototype.at requires that |this| not be null or undefined",
                        site,
                    ));
                }
                return Ok(first.clone());
            }
            Host::ArrayAtLength => {
                let length = to_length(first.try_to_number()?);
                Word::from_number_purified(length)
            }
            Host::ArrayAtIndex => {
                let index = to_integer_or_infinity(argument(args, 0).try_to_number()?);
                let length = argument(args, 1).try_to_number()?;
                let relative = if index < 0.0 { length + index } else { index };
                Word::from_number_purified(relative)
            }
            Host::ArrayIncludesReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        "Array.prototype.includes requires that |this| not be null or undefined",
                        site,
                    ));
                }
                return Ok(first.clone());
            }
            Host::ArrayIndexOfReceiver => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    let text = String::from_utf16_lossy(site.text);
                    return Err(runtime.throw_type_error(
                        &format!("{first} is not an object (evaluating '{text}')"),
                        site,
                    ));
                }
                // indexOf tests presence with HasProperty, which needs an
                // object. ToObject boxes a primitive; BigInt has no wrapper
                // object here, but its prototype chain is enough for a fresh
                // wrapper with no own properties.
                if matches!(first, RuntimeValue::BigInt(_)) {
                    return runtime.prototype_object(PrototypeKind::BigInt);
                }
                return runtime.construct_object(Some(first), self.offset);
            }
            Host::ArrayIncludesLength => {
                let length = to_length(first.try_to_number()?);
                Word::from_number_purified(length)
            }
            Host::ArrayIncludesFromIndex => {
                let index = to_integer_or_infinity(argument(args, 0).try_to_number()?);
                let length = argument(args, 1).try_to_number()?;
                let start = if index < 0.0 {
                    (length + index).max(0.0)
                } else {
                    index.min(length)
                };
                Word::from_number_purified(start)
            }
            Host::TypedIncludesNeedsScript | Host::TypedIndexOfNeedsScript => {
                let needs = matches!(
                    first,
                    RuntimeValue::Object(object)
                        if object.is_typed_array() && object.typed_array_is_valid()
                ) && matches!(argument(args, 2), RuntimeValue::Object(_));
                Word::from_bool(needs)
            }
            Host::TypedMethodNeedsScript(method) => {
                let needs = matches!(
                    first,
                    RuntimeValue::Object(object)
                        if object.is_typed_array() && object.typed_array_is_valid()
                ) && matches!(
                    argument(args, 1),
                    RuntimeValue::Object(function) if function.is_default_typed_method(method)
                ) && matches!(argument(args, 2), RuntimeValue::Object(_));
                Word::from_bool(needs)
            }
            Host::ArrayLastIndexFrom => {
                let length = argument(args, 1).try_to_number()?;
                let present = argument(args, 2)
                    .as_scalar()
                    .and_then(Word::as_bool)
                    .unwrap_or(false);
                if !present {
                    return Ok(Word::from_number_purified(length - 1.0).into());
                }
                let index = to_integer_or_infinity(argument(args, 0).try_to_number()?);
                let last = length - 1.0;
                let start = if index >= 0.0 {
                    index.min(last)
                } else {
                    length + index
                };
                Word::from_number_purified(start)
            }
            Host::SameValueZero => {
                Word::from_bool(same_value_zero(argument(args, 0), argument(args, 1))?)
            }
            Host::ApplyArgument => {
                let list = argument(args, 0);
                let index = argument(args, 1).try_to_number()?;
                let RuntimeValue::Object(object) = list else {
                    if list.as_scalar().is_some_and(Word::is_undefined_or_null) {
                        return Ok(Word::UNDEFINED.into());
                    }
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                };
                if !object.has_array_storage() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                let length = object.array_length()?;
                if index < 0.0 || index >= f64::from(length) {
                    return Ok(Word::UNDEFINED.into());
                }
                return object.array_get(index as u32);
            }
            Host::ApplyArgumentPresent => {
                let list = argument(args, 0);
                let index = argument(args, 1).try_to_number()?;
                let RuntimeValue::Object(object) = list else {
                    if list.as_scalar().is_some_and(Word::is_undefined_or_null) {
                        return Ok(Word::from_bool(false).into());
                    }
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                };
                if !object.has_array_storage() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                let length = object.array_length()?;
                Word::from_bool(index >= 0.0 && index < f64::from(length))
            }
            Host::ArraySearchLimit => return Err(Error::StringLimit),
            Host::ArrayPredicateReceiver(method) => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(runtime.throw_type_error(
                        &format!(
                            "Array.prototype.{} requires that |this| not be null or undefined",
                            method.name()
                        ),
                        site,
                    ));
                }
                if matches!(first, RuntimeValue::BigInt(_)) {
                    return runtime.prototype_object(PrototypeKind::BigInt);
                }
                return runtime.construct_object(Some(first), self.offset);
            }
            Host::PredicateCallbackCheck(method) => {
                if !matches!(first, RuntimeValue::Object(object) if object.is_callback()) {
                    return Err(runtime.throw_type_error(
                        &format!(
                            "Array.prototype.{} callback must be a function",
                            method.name()
                        ),
                        site,
                    ));
                }
                Word::UNDEFINED
            }
            Host::ToStringSymbolCheck => {
                if matches!(first, RuntimeValue::Symbol(_)) {
                    return Err(crate::interpreter::symbol_string_error());
                }
                if let RuntimeValue::Object(object) = first
                    && object.is_symbol_wrapper()
                    && object.wrapper_primitive()?.is_some()
                {
                    return Err(crate::interpreter::symbol_string_error());
                }
                Word::UNDEFINED
            }
            Host::ToStringValue | Host::ArrayJoinString => {
                if matches!(self.host, Host::ArrayJoinString)
                    && first
                        .string_len()
                        .is_some_and(|n| n > crate::rope::MAX_UTF16_VIEW_LENGTH)
                {
                    return Err(runtime.throw_range_error("Out of memory", site));
                }
                if first.is_string_like() {
                    return Ok(first.clone());
                }
                if let Some(time) = first.date_value() {
                    return date::to_string_or_value_of(false, time, self.offset, zone);
                }
                // Reading the tag of a proxy would run its traps.
                if matches!(first, RuntimeValue::Object(object) if object.is_proxy()) {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "Proxy operation",
                    });
                }
                let text = runtime.regexp_string(first, site)?;
                let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                return Ok(RuntimeValue::String(units.into_owned().into()));
            }
            Host::IsUndefined => Word::from_bool(first.as_scalar().is_some_and(Word::is_undefined)),
            Host::BoxingKind => Word::from_i32(match first {
                RuntimeValue::Object(o) if o.is_string_constructor() => 2,
                _ => 0,
            }),
            Host::ApplyFirstArgument => {
                let RuntimeValue::Object(object) = first else {
                    if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                        return Ok(Word::UNDEFINED.into());
                    }
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                };
                if !object.has_array_storage() {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                if object.array_length()? == 0 {
                    return Ok(Word::UNDEFINED.into());
                }
                return object.array_get(0);
            }
            Host::NumberMethod(method) => {
                let Some(value) = first.as_scalar().and_then(Word::as_number) else {
                    return Err(number_receiver_error(first, &runtime, site));
                };
                return method.call(value, &args[1..], &runtime, site);
            }
            Host::RegExpMethod(method) => {
                if !first.is_regexp() {
                    return Err(regex_receiver_error(&runtime, site));
                }
                let input = regexp_input(argument(args, 1), self.offset)?;
                return match method {
                    RegExpMethod::Test => first.regex_test(&input, self.offset),
                    RegExpMethod::Exec => first.regex_exec(&input, self.offset),
                };
            }
            Host::ProxyIntegrity(method) => return runtime.proxy_integrity(method, args, site),
            Host::TypedKeyCount => (match first {
                RuntimeValue::Object(o) => o.typed_array_length(),
                _ => None,
            })
            .map_or(Word::UNDEFINED, |n| Word::from_number_purified(n as f64)),
            Host::IsProxy => {
                // With a name, a proxy on the prototype chain counts too.
                Word::from_bool(match first {
                    RuntimeValue::Object(o) => {
                        o.is_proxy()
                            || match args.get(1) {
                                Some(name) => o.name_reaches_proxy(name)?,
                                None => false,
                            }
                    }
                    _ => false,
                })
            }
            Host::NumberReceiver => {
                return runtime.primitive_method(PrimitiveMethod::NumberValueOf, first, &[], site);
            }
            Host::WasmReceiver(function) => {
                return runtime.wasm_function(function, first, &args[1..], false, None, site);
            }
            Host::RegExpExecReceiver => {
                if !first.is_regexp() {
                    return Err(runtime.throw_type_error(
                        "Builtin RegExp exec can only be called on a RegExp object",
                        site,
                    ));
                }
                return Ok(first.clone());
            }
            Host::RegExpTestReceiver => {
                if !matches!(first, RuntimeValue::Object(_)) {
                    return Err(runtime.throw_type_error(
                        "RegExp.prototype.test requires that |this| be an Object",
                        site,
                    ));
                }
                Word::UNDEFINED
            }
            Host::RegExpStringNeedsConversion => {
                let needs = match &first {
                    RuntimeValue::Object(object) if object.is_typed() => {
                        object.has_to_primitive()? || object.defines_method("toString")?
                    }
                    RuntimeValue::Object(object) => match first.intrinsic_string() {
                        // A script Symbol.toPrimitive is observable.
                        Err(Error::Unsupported {
                            opcode: "Symbol.toPrimitive",
                            ..
                        }) => true,
                        Err(error) => return Err(error),
                        Ok(Some(_)) => false,
                        Ok(None) => object.has_conversion_hook()?,
                    },
                    _ => false,
                };
                return Ok(Word::from_bool(needs).into());
            }
            Host::RegExpStringInput => {
                let text = runtime.regexp_string(first, site)?;
                // A longer rope stays one; the matcher reads its leaves.
                return Ok(RegExpSubject::new(&text)?.value());
            }
            Host::RegExpTestResult => {
                if first.as_scalar().is_some_and(Word::is_null) {
                    Word::FALSE
                } else if matches!(first, RuntimeValue::Object(_)) {
                    Word::TRUE
                } else {
                    return Err(runtime.throw_type_error(
                        "The result of RegExp exec must be null or an object",
                        site,
                    ));
                }
            }
            Host::AllNumbers => Word::from_bool(match first {
                RuntimeValue::Object(list) => {
                    let mut numbers = true;
                    for index in 0..list.array_length()? {
                        let value = list.array_get(index)?;
                        if !value.as_scalar().is_some_and(Word::is_number) {
                            numbers = false;
                            break;
                        }
                    }
                    numbers
                }
                _ => false,
            }),
            Host::RegExpTestSkipsExec => Word::from_bool(match (first, argument(args, 1)) {
                (RuntimeValue::Object(exec), RuntimeValue::Object(regexp)) => {
                    regexp.exec_is_unobservable(exec)?
                }
                _ => false,
            }),
            Host::RegExpTestDirect => {
                if let RuntimeValue::Object(object) = first
                    && let Some(matched) = object.try_direct_test(argument(args, 1), self.offset)?
                {
                    return Ok(matched);
                }
                return Ok(Word::UNDEFINED.into());
            }
            Host::RegExpTestBuiltin => {
                let RuntimeValue::Object(object) = first else {
                    return Err(runtime.throw_type_error(
                        "Builtin RegExp exec can only be called on a RegExp object",
                        site,
                    ));
                };
                if !object.is_regexp() {
                    return Err(runtime.throw_type_error(
                        "Builtin RegExp exec can only be called on a RegExp object",
                        site,
                    ));
                }
                let input @ (RuntimeValue::String(_) | RuntimeValue::Rope(_)) = argument(args, 1)
                else {
                    return Err(runtime.throw_type_error(
                        "Builtin RegExp exec can only be called on a RegExp object",
                        site,
                    ));
                };
                let input = RegExpSubject::new(input)?;
                return RuntimeValue::Object(object.clone()).regex_test(&input, self.offset);
            }
            Host::RegExpCompileReceiver => {
                let refusal = match first {
                    RuntimeValue::Object(object) => object.regex_compile_refusal()?,
                    _ => Some("Type error"),
                };
                return match refusal {
                    Some(message) => Err(runtime.throw_type_error(message, site)),
                    None => Ok(Word::UNDEFINED.into()),
                };
            }
            Host::RegExpCompileFrom => {
                let RuntimeValue::Object(object) = first else {
                    return Err(regex_receiver_error(&runtime, site));
                };
                if !argument(args, 2)
                    .as_scalar()
                    .is_some_and(Word::is_undefined)
                {
                    return Err(runtime.throw_type_error(
                        "Cannot supply flags when constructing one RegExp from another.",
                        site,
                    ));
                }
                let RuntimeValue::Object(pattern) = argument(args, 1) else {
                    return Err(regex_receiver_error(&runtime, site));
                };
                return object.regex_compile_from(pattern, self.offset);
            }
            Host::RegExpCompileNew => {
                let RuntimeValue::Object(object) = first else {
                    return Err(regex_receiver_error(&runtime, site));
                };
                let source = runtime.regexp_string(argument(args, 1), site)?;
                let source = source.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                let flags = runtime.regexp_string(argument(args, 2), site)?;
                let flags = flags.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                return object.regex_compile_new(&source, &flags, self.offset);
            }
            Host::IsPrimordialBigIntToString => {
                let is = runtime.is_primordial_bigint_to_string(first)?;
                return Ok(Word::from_bool(is).into());
            }
            Host::BigIntReceiver => {
                return runtime.bigint_method(PrimitiveMethod::BigIntValueOf, first, &[], site);
            }
            Host::BigIntToStringReceiver => {
                return runtime.check_bigint_receiver(first, site);
            }
            Host::BigIntToString => {
                let receiver = argument(args, 0);
                let radix = argument(args, 1);
                return runtime.bigint_method(
                    PrimitiveMethod::BigIntToString,
                    receiver,
                    std::slice::from_ref(radix),
                    site,
                );
            }
            Host::HasPrimordialFlagsGetter => {
                let has = match first {
                    RuntimeValue::Object(object) => object.has_primordial_flags_getter()?,
                    _ => false,
                };
                return Ok(Word::from_bool(has).into());
            }
            Host::IsPrimordialFlagsGetter => {
                let is = match first {
                    RuntimeValue::Object(object) => object.is_primordial_flags_getter()?,
                    _ => false,
                };
                return Ok(Word::from_bool(is).into());
            }
            Host::RegExpFlagsReceiver => {
                if matches!(first, RuntimeValue::Object(_)) {
                    return Ok(Word::UNDEFINED.into());
                }
                return Err(runtime.throw_type_error(
                    "The RegExp.prototype.flags getter can only be called on an object",
                    site,
                ));
            }
            Host::RegExpFlagsJoin => {
                let mut flags = crate::regexp::Flags::EMPTY;
                for (index, flag) in [
                    crate::regexp::Flags::HAS_INDICES,
                    crate::regexp::Flags::GLOBAL,
                    crate::regexp::Flags::IGNORE_CASE,
                    crate::regexp::Flags::MULTILINE,
                    crate::regexp::Flags::DOT_ALL,
                    crate::regexp::Flags::UNICODE,
                    crate::regexp::Flags::UNICODE_SETS,
                    crate::regexp::Flags::STICKY,
                ]
                .into_iter()
                .enumerate()
                {
                    if argument(args, index).truthy() {
                        flags = flags.union(flag);
                    }
                }
                let text = crate::regexp::flags_string(flags);
                return Ok(RuntimeValue::text(text.as_str()));
            }
            Host::InheritsRegExpPrototype => {
                let inherits = match first {
                    RuntimeValue::Object(object) => object.inherits_regexp_prototype()?,
                    _ => false,
                };
                return Ok(Word::from_bool(inherits).into());
            }
            Host::RegExpToStringReceiver => {
                if matches!(first, RuntimeValue::Object(_)) {
                    return Ok(Word::UNDEFINED.into());
                }
                return Err(runtime.throw_type_error("Type error", site));
            }
            Host::RegExpToStringJoin => {
                let source =
                    argument(args, 0).try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                let flags =
                    argument(args, 1).try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                let length = source
                    .len()
                    .checked_add(flags.len())
                    .and_then(|length| length.checked_add(2))
                    .ok_or(Error::StringLimit)?;
                if length > crate::interpreter::HOST_STRING_LIMIT {
                    return Err(Error::StringLimit);
                }
                let mut units = Vec::new();
                units
                    .try_reserve_exact(length)
                    .map_err(|_| Error::StringLimit)?;
                units.push(u16::from(b'/'));
                units.extend_from_slice(&source);
                units.push(u16::from(b'/'));
                units.extend_from_slice(&flags);
                return Ok(RuntimeValue::String(units.into()));
            }
            Host::IsCallable => {
                let callable = match first {
                    RuntimeValue::Object(object) => object.is_callable()?,
                    _ => false,
                };
                Word::from_bool(callable)
            }
            Host::RegExpConstructor => {
                return runtime.construct_regex(args, self.construct, site);
            }
            Host::RegExpValue => return runtime.regexp_constructor(),
            Host::PromiseValue => return runtime.promise_constructor(),
            Host::ShellFunction(print) => return runtime.shell_function(print),
            Host::NumberValue => return runtime.number_object(),
            Host::BooleanValue => return runtime.boolean_object(),
            Host::StringValue => return runtime.string_object(),
            Host::BigIntValue => return runtime.bigint_object(),
            Host::ArrayBuffer => {
                return runtime.construct_array_buffer(args, self.construct, site);
            }
            Host::TypedArray(element) => {
                return runtime.construct_typed_array(element, args, self.construct, site);
            }
            Host::DataView => {
                return runtime.construct_data_view(args, self.construct, site);
            }
            Host::DataViewAccess { element, set } => {
                // Only a DataView has the methods; elsewhere they are not functions.
                let RuntimeValue::Object(view) = first else {
                    return Err(number_receiver_error(first, &runtime, site));
                };
                // A property of the script's own with this name is the callee instead,
                // and the host call cannot stand in for it.
                let name = format!("{}{}", if set { "set" } else { "get" }, element.name());
                if view.defines_method(&name)? {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                if !view.is_data_view() {
                    return Err(number_receiver_error(first, &runtime, site));
                }
                return runtime.data_view_access(element, set, view, &args[1..], site);
            }
            Host::TypedSubarray => {
                // Only a typed array has the method; elsewhere it is not a function.
                if let RuntimeValue::Object(object) = first
                    && object.defines_method("subarray")?
                {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                return Err(number_receiver_error(first, &runtime, site));
            }
            Host::ArrayNext(_) | Host::Uint8Call(_) | Host::Uint8Option(..) => {
                unreachable!("handled before the argument checks")
            }
            Host::BufferResize => {
                // Only an ArrayBuffer has the method; elsewhere it is not a function.
                let RuntimeValue::Object(buffer) = first else {
                    return Err(number_receiver_error(first, &runtime, site));
                };
                if !buffer.is_array_buffer() {
                    return Err(number_receiver_error(first, &runtime, site));
                }
                return runtime.resize_array_buffer(buffer, &args[1..], site);
            }
            Host::BufferTransfer { fixed } => {
                // Only an ArrayBuffer has the method; elsewhere it is not a function.
                let RuntimeValue::Object(buffer) = first else {
                    return Err(number_receiver_error(first, &runtime, site));
                };
                if !buffer.is_array_buffer() {
                    return Err(number_receiver_error(first, &runtime, site));
                }
                return runtime.transfer_array_buffer(buffer, &args[1..], fixed, site);
            }
            Host::IsView => Word::from_bool(
                matches!(first, RuntimeValue::Object(object) if object.is_typed_view()),
            ),
            Host::CollectionAdder(kind) => {
                return runtime.collection_adder(kind, first, site);
            }
            Host::CollectionSourceLimit => {
                return runtime.collection_source_limit(first, argument(args, 1), site);
            }
            Host::WeakMethod(kind, method) => return runtime.weak_method(kind, method, args, site),
            Host::RequireMapEntry(ctor) => {
                if !matches!(first, RuntimeValue::Object(_)) {
                    let message = match ctor {
                        crate::interpreter::CollectionConstructor::Weak(_) => {
                            "WeakMap requires that an entry be an Object."
                        }
                        _ => "Type error",
                    };
                    return Err(runtime.throw_type_error(message, site));
                }
                return Ok(first.clone());
            }
            Host::AllocateError(kind) => {
                return runtime.allocate_error(kind, first, argument(args, 1));
            }
            Host::ErrorReceiver => {
                if !matches!(first, RuntimeValue::Object(_)) {
                    return Err(runtime.throw_type_error("Type error", site));
                }
                return Ok(first.clone());
            }
            Host::SuppressError => {
                return runtime.suppress_error(first, argument(args, 1), site.offset);
            }
            Host::ErrorString => return runtime.error_string(first, argument(args, 1)),
            Host::IsError => {
                Word::from_bool(matches!(first, RuntimeValue::Object(o) if o.is_error()))
            }
            Host::AggregateSource => {
                if first.as_scalar().is_some_and(Word::is_undefined_or_null) {
                    let text = String::from_utf16_lossy(site.text);
                    return Err(runtime.throw_type_error(
                        &format!("{first} is not an object (evaluating '{text}')"),
                        site,
                    ));
                }
                Word::UNDEFINED
            }
            Host::AllocateCollection(kind) => {
                return runtime.allocate_collection(kind, first, argument(args, 1));
            }
            Host::CollectionForEachCheck(kind) => {
                let name = if kind == CollectionKind::Map {
                    "Map"
                } else {
                    "Set"
                };
                if first.collection_kind() != Some(kind) {
                    return Err(runtime.throw_type_error(
                        &format!("{name} operation called on non-{name} object"),
                        site,
                    ));
                }
                if !matches!(argument(args,1),RuntimeValue::Object(o) if o.is_callback()) {
                    return Err(runtime.throw_type_error(
                        &format!("{name}.prototype.forEach callback must be a function"),
                        site,
                    ));
                }
                return Ok(Word::UNDEFINED.into());
            }
            Host::MapGetOrInsertComputedKey => {
                let receiver = argument(args, 0);
                if receiver.collection_kind() != Some(CollectionKind::Map) {
                    // JavaScriptCore's getMap reports the receivers that are
                    // not cells as a failed object conversion, quoting the
                    // call, and the cells that are not Maps (objects,
                    // strings, symbols and BigInts) as a non-Map receiver.
                    if matches!(receiver, RuntimeValue::Scalar(_)) {
                        let text = String::from_utf16_lossy(site.text);
                        return Err(runtime.throw_type_error(
                            &format!("{receiver} is not an object (evaluating '{text}')"),
                            site,
                        ));
                    }
                    return Err(
                        runtime.throw_type_error("Map operation called on non-Map object", site)
                    );
                }
                if !matches!(argument(args, 2), RuntimeValue::Object(o) if o.is_callback()) {
                    return Err(runtime.throw_type_error(
                        "Map.prototype.getOrInsertComputed requires the callback argument to be callable.",
                        site,
                    ));
                }
                let key = argument(args, 1);
                return Ok(match key {
                    RuntimeValue::Scalar(word) if word.as_number() == Some(0.0) => {
                        Word::from_number_purified(0.0).into()
                    }
                    _ => key.clone(),
                });
            }
            Host::SumPrecise => {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "op_call",
                });
            }
            Host::GroupByIteratorError(kind) => {
                return Err(runtime.group_by_iterator_error(kind, site));
            }
            Host::NotIterable => {
                return Err(runtime.not_iterable(first, site));
            }
            Host::IteratorKeyHooks => Word::from_bool(runtime.iterator_key_hooks(first)?),
            Host::GroupByPrepare(kind) => {
                return runtime.group_by_prepare(kind, argument(args, 0), argument(args, 1), site);
            }
            Host::SumPrecisePrepare => {
                return runtime.sum_precise_prepare(argument(args, 0), site);
            }
            Host::SumPreciseAdd => {
                return runtime
                    .sum_precise_add(argument(args, 0), argument(args, 1), site)
                    .map(|()| Word::UNDEFINED.into());
            }
            Host::SumPreciseCompute => {
                return runtime.sum_precise_compute(argument(args, 0), site);
            }
            Host::GroupByAdd(kind) => {
                return runtime
                    .group_by_add(
                        kind,
                        argument(args, 0),
                        argument(args, 1),
                        argument(args, 2),
                        site,
                    )
                    .map(|()| Word::UNDEFINED.into());
            }
            Host::ObjectFromEntriesPrepare => {
                return runtime.object_from_entries_prepare(argument(args, 0), site);
            }
            Host::ObjectFromEntriesEntry => {
                return runtime.object_from_entries_entry(argument(args, 0), site);
            }
            Host::ObjectFromEntriesAdd => {
                return runtime
                    .object_from_entries_add(
                        argument(args, 0),
                        argument(args, 1),
                        argument(args, 2),
                        site,
                    )
                    .map(|()| Word::UNDEFINED.into());
            }
            Host::ObjectSpreadKeys => {
                return runtime.object_spread_keys(argument(args, 0), site);
            }
            Host::ObjectEnumerableKeys(method) => {
                return runtime.object_enumerable_keys(method, argument(args, 0), site);
            }
            Host::ObjectKeyAllowed => {
                return runtime.object_key_allowed(argument(args, 0), argument(args, 1), site);
            }
            Host::ClassListedKey => {
                return runtime.class_listed_key(
                    argument(args, 0),
                    argument(args, 1),
                    argument(args, 2),
                );
            }
            Host::ListedKeysSource => return runtime.listed_keys_source(argument(args, 0)),
            Host::ClassKeyOrder => {
                return runtime.class_key_order(argument(args, 0), argument(args, 1));
            }
            Host::ObjectAssignPrepare => {
                return runtime.object_assign_prepare(argument(args, 0), site);
            }
            Host::ObjectAssignWrite => {
                return runtime
                    .object_assign_write(
                        argument(args, 0),
                        argument(args, 1),
                        argument(args, 2),
                        site,
                    )
                    .map(|()| Word::UNDEFINED.into());
            }
            Host::DefinePropertyTarget(reflect) => {
                return runtime.define_property_target(
                    argument(args, 0),
                    argument(args, 1),
                    reflect,
                    site,
                );
            }
            // A deferred module namespace evaluates at its first definition, so
            // it takes the per-key path too.
            Host::DefinesPerKey => Word::from_bool(
                first.is_array()
                    || matches!(first, RuntimeValue::Object(o) if o.is_module_namespace()),
            ),
            Host::ArrayLengthDefinition => {
                let length = first.is_array() && argument(args, 1) == &RuntimeValue::text("length");
                Word::from_bool(length)
            }
            Host::CheckArrayLength => {
                let n = crate::numeric::to_uint32(first.try_to_number()?);
                if f64::from(n) != argument(args, 1).try_to_number()? {
                    return Err(runtime.throw_range_error("Invalid array length", site));
                }
                Word::from_u32(n)
            }
            Host::DefineDataFields(reflect) => {
                return runtime.define_data_fields(args, reflect, site);
            }
            Host::DescriptorPrepare => {
                return runtime.descriptor_prepare(argument(args, 0), site);
            }
            Host::DescriptorHasField => {
                return runtime.descriptor_has_field(argument(args, 0), argument(args, 1), site);
            }
            Host::DescriptorCheckGetter => {
                return runtime.descriptor_check_getter(argument(args, 0), site);
            }
            Host::DescriptorCheckSetter => {
                return runtime.descriptor_check_setter(argument(args, 0), site);
            }
            Host::DefinePropertyFinish(reflect) => {
                return runtime.define_property_finish(args, reflect, site);
            }
            Host::DefinePropertiesTarget => {
                return runtime.define_properties_target(
                    argument(args, 0),
                    argument(args, 1),
                    site,
                );
            }
            Host::DefinePropertiesPlan => {
                return runtime.define_properties_plan(argument(args, 0), site);
            }
            Host::DefinePropertiesKeyAllowed => {
                return runtime.define_properties_key_allowed(
                    argument(args, 0),
                    argument(args, 1),
                    argument(args, 2),
                    site,
                );
            }
            Host::DescriptorRecord => {
                return runtime.descriptor_record(args, site);
            }
            Host::DefinePropertiesCommit => {
                return runtime
                    .define_properties_commit(
                        argument(args, 0),
                        argument(args, 1),
                        argument(args, 2),
                        site,
                    )
                    .map(|()| Word::UNDEFINED.into());
            }
            Host::DefinePropertiesCommitAt => {
                return runtime.define_properties_commit_at(
                    argument(args, 0),
                    argument(args, 1),
                    argument(args, 2),
                    site,
                );
            }
            Host::ForInHasProxy => return runtime.for_in_has_proxy(argument(args, 0)),
            Host::ForInAppendKeys => {
                return runtime.for_in_append_keys(
                    argument(args, 0),
                    argument(args, 1),
                    argument(args, 2),
                    site,
                );
            }
            Host::ForInUniqueKeys => return runtime.for_in_unique_keys(argument(args, 0)),
            Host::ObjectCreateTarget => {
                return runtime.object_create_target(argument(args, 0), argument(args, 1), site);
            }
            Host::SetInternalSize => return runtime.set_internal_size(first, site),
            Host::SetInternalKeysIterator => {
                return runtime.set_internal_keys_iterator(first, site);
            }
            Host::SetInternalIteratorNext => {
                return runtime.set_internal_iterator_next(first, site);
            }
            Host::SetSupersetReal => {
                return runtime.set_superset_real(first, argument(args, 1), site);
            }
            Host::SetDisjointReal => {
                return runtime.set_disjoint_real(first, argument(args, 1), site);
            }
            Host::SetSubsetReal => {
                return runtime.set_subset_real(first, argument(args, 1), site);
            }
            Host::SetUnionReal => {
                return runtime.set_union_real(first, argument(args, 1), site);
            }
            Host::SetIntersectionReal => {
                return runtime.set_intersection_real(first, argument(args, 1), site);
            }
            Host::SetDifferenceReal => {
                return runtime.set_difference_real(first, argument(args, 1), site);
            }
            Host::SetSymmetricDifferenceReal => {
                return runtime.set_symmetric_difference_real(first, argument(args, 1), site);
            }
            Host::SetLikeObject => return runtime.set_like_object(first, site),
            Host::SetLikeSize => return runtime.set_like_size(first, site),
            Host::SetHasValue => {
                return runtime.set_has_value(first, argument(args, 1), site);
            }
            Host::SetCloneReceiver => return runtime.set_clone_receiver(first, site),
            Host::SetNewResult => return runtime.set_new_result(),
            Host::SetAddValue => {
                return runtime.set_add_value(first, argument(args, 1), site);
            }
            Host::SetRemoveValue => {
                return runtime.set_remove_value(first, argument(args, 1), site);
            }
            Host::CollectionMethod(method) => {
                // A method of the other collection, or of anything else, is
                // not a function there.
                if !first
                    .collection_kind()
                    .is_some_and(|kind| method.applies_to(kind))
                {
                    return Err(number_receiver_error(first, &runtime, site));
                }
                return runtime.collection_method(method, args, site);
            }
            Host::WebAssembly(host) => {
                return super::wasm_builtins::call(host, args, self.construct, &runtime, site);
            }
            Host::WellKnownSymbol(kind) => return runtime.well_known_symbol(kind),
            Host::SymbolObject => return runtime.symbol_object(),
            Host::SymbolForDefault => return runtime.symbol_for_default(first, site),
            Host::ObjectHasOwnTarget => return runtime.object_has_own_target(first, site),
            Host::PrototypeChainLimit => {
                return Err(Error::Unsupported {
                    offset: self.offset,
                    opcode: "prototype chain limit",
                });
            }
            Host::ObjectPrototypeBuiltinTag => {
                return runtime.object_prototype_builtin_tag(first);
            }
            Host::ObjectPrototypeToString => {
                return runtime.object_prototype_to_string(
                    first,
                    argument(args, 1),
                    argument(args, 2),
                    site,
                );
            }
            Host::Symbol(method) => {
                if self.construct {
                    return Err(not_a_constructor(&runtime, site));
                }
                return runtime.symbol_method(method, args, site);
            }
            Host::CollectionIterator(method) => {
                return match method.receiver(first) {
                    Receiver::Valid => runtime.iterator_method(method, args),
                    Receiver::Missing => Err(number_receiver_error(first, &runtime, site)),
                };
            }
            Host::StringMethod(method) => {
                // A symbol reaches here only when `Symbol.prototype` no longer
                // has its own `toString` or `valueOf`: the call is then
                // `Object.prototype`'s, on a boxed receiver, which has no
                // function value to call.
                if let RuntimeValue::Symbol(_) = first {
                    return match method {
                        StringMethod::ToString | StringMethod::ValueOf => Err(Error::Unsupported {
                            offset: self.offset,
                            opcode: "op_call",
                        }),
                        _ => Err(number_receiver_error(first, &runtime, site)),
                    };
                }
                if first.is_string_like() {
                    method.refuse_protocol_argument(args.get(1), self.offset)?;
                }
                if let (Some(time), StringMethod::ToString | StringMethod::ValueOf) =
                    (first.date_value(), method)
                {
                    return date::to_string_or_value_of(
                        matches!(method, StringMethod::ValueOf),
                        time,
                        self.offset,
                        zone,
                    );
                }
                // A WebAssembly.Global's valueOf is its value.
                if let (RuntimeValue::Object(global), StringMethod::ValueOf) = (first, method)
                    && let Some(value) = global.wasm_value_of()?
                {
                    return Ok(value);
                }
                if matches!(method, StringMethod::ToString)
                    && matches!(first, RuntimeValue::Object(_))
                {
                    // `toString` itself never runs `Symbol.toPrimitive`.
                    let text = match first.intrinsic_string() {
                        Err(Error::Unsupported {
                            opcode: "Symbol.toPrimitive",
                            ..
                        }) => None,
                        other => other?,
                    };
                    if let Some(text) = text {
                        return Ok(text);
                    }
                }
                // `Object.prototype.toString` of a plain object: `[object Tag]`,
                // the tag being its `Symbol.toStringTag` string.
                if matches!(method, StringMethod::ToString)
                    && let RuntimeValue::Object(object) = first
                    && !object.is_callback()
                    && !object.is_array()?
                    && !object.is_typed()
                {
                    return Ok(first.to_js_string());
                }
                // `BigInt.prototype` owns `toString` and `valueOf`, so a BigInt
                // only reaches the Object.prototype versions of them after a
                // script deleted its own.
                if matches!(first, RuntimeValue::BigInt(_)) {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                }
                if let RuntimeValue::Object(object) = first
                    && object.is_typed()
                {
                    // The typed array prototypes share these two with Object.prototype.
                    return match method {
                        StringMethod::ToString => Ok(first.to_js_string()),
                        StringMethod::ValueOf => Ok(first.clone()),
                        _ => Err(Error::Unsupported {
                            offset: self.offset,
                            opcode: "op_call",
                        }),
                    };
                }
                if first.is_array() {
                    return match method {
                        StringMethod::ToString => first.array_join(&[]),
                        StringMethod::ValueOf => Ok(first.clone()),
                        StringMethod::At => first.array_at(&args[1..]),
                        StringMethod::Slice => first.array_slice(&args[1..]),
                        StringMethod::IndexOf => first.array_index_of(&args[1..]),
                        StringMethod::LastIndexOf => first.array_last_index_of(&args[1..]),
                        StringMethod::Includes => first.array_includes(&args[1..]),
                        StringMethod::Concat => first.array_concat(&args[1..]),
                        _ => Err(Error::Unsupported {
                            offset: self.offset,
                            opcode: "op_call",
                        }),
                    };
                }
                if let RuntimeValue::Scalar(word) = first {
                    if let Some(value) = word.as_number() {
                        return match method {
                            StringMethod::ToString => {
                                let radix = to_string_radix(args.get(1), &runtime, site)?;
                                let text = number_format::to_string_radix(value, radix).map_err(
                                    |error| {
                                        number_format_error(
                                            error,
                                            &runtime,
                                            site,
                                            "toString() radix argument must be between 2 and 36",
                                        )
                                    },
                                )?;
                                Ok(string(text))
                            }
                            StringMethod::ValueOf => Ok(first.clone()),
                            _ => Err(Error::Unsupported {
                                offset: self.offset,
                                opcode: "op_call",
                            }),
                        };
                    }
                    if let Some(value) = word.as_bool() {
                        return match method {
                            StringMethod::ToString => {
                                Ok(RuntimeValue::text(if value { "true" } else { "false" }))
                            }
                            StringMethod::ValueOf => Ok(first.clone()),
                            _ => Err(Error::Unsupported {
                                offset: self.offset,
                                opcode: "op_call",
                            }),
                        };
                    }
                }
                let RuntimeValue::String(receiver) = first else {
                    return Err(Error::Unsupported {
                        offset: self.offset,
                        opcode: "op_call",
                    });
                };
                return method.call(receiver, &args[1..], &runtime, site);
            }
        };
        Ok(result.into())
    }
}

/// The typed array method a call may be, whatever receiver it turns out to have.
fn typed_method(host: Host) -> Option<TypedMethod> {
    Some(match host {
        Host::CollectionMethod(CollectionMethod::Set) => TypedMethod::Set,
        Host::ArrayMethod(ArrayMethod::Fill) => TypedMethod::Fill,
        Host::ArrayMethod(ArrayMethod::CopyWithin) => TypedMethod::CopyWithin,
        Host::StringMethod(StringMethod::Slice) => TypedMethod::Slice,
        Host::StringMethod(StringMethod::At) => TypedMethod::At,
        Host::StringMethod(StringMethod::Includes) => TypedMethod::Includes,
        Host::StringMethod(StringMethod::IndexOf) => TypedMethod::IndexOf,
        Host::StringMethod(StringMethod::LastIndexOf) => TypedMethod::LastIndexOf,
        Host::ArrayMethod(ArrayMethod::Reverse) => TypedMethod::Reverse,
        Host::ArrayMethod(ArrayMethod::ToReversed) => TypedMethod::ToReversed,
        Host::ArrayMethod(ArrayMethod::With) => TypedMethod::With,
        Host::ArrayMethod(ArrayMethod::Sort) => TypedMethod::Sort,
        Host::ArrayMethod(ArrayMethod::ToSorted) => TypedMethod::ToSorted,
        Host::TypedSubarray => TypedMethod::Subarray,
        _ => return None,
    })
}

/// The TypeError for a call that converts a symbol argument to a number or a
/// string. A symbol converts only through `String(symbol)` and `toString`.
/// The arguments of a builtin that converts them to numbers, with each
/// `WebAssembly.Global` replaced by its value, so a BigInt reaches the checks
/// a BigInt gets. Builtins that convert a number in a way that has no
/// BigInt form here refuse an `i64` global instead of reading it as NaN.
fn unwrap_globals(host: Host, args: &[RuntimeValue]) -> Result<Option<Vec<RuntimeValue>>, Error> {
    let numeric = matches!(
        host,
        Host::Number | Host::IsNaN | Host::IsFinite | Host::Math(_)
    );
    let converts = matches!(
        host,
        Host::StringFromCharCode
            | Host::StringFromCodePoint
            | Host::ParseInt
            | Host::ParseFloat
            | Host::BigIntAsIntN
            | Host::BigIntAsUintN
            | Host::Date(_)
            | Host::NumberMethod(_)
            | Host::StringMethod(_)
            | Host::TypedSubarray
            | Host::Uri(_)
    );
    if !numeric && !converts {
        return Ok(None);
    }
    let skip = usize::from(host.takes_receiver());
    // A string method converts its arguments only on a string. An array
    // searches for the argument itself.
    let text_receiver = !matches!(host, Host::StringMethod(_))
        || args.first().is_some_and(RuntimeValue::is_string_like);
    let check_args = match host {
        Host::Math(math) => math.consumed_args(args),
        _ => args,
    };
    let mut changed = None;
    for (index, value) in check_args.iter().enumerate() {
        let RuntimeValue::Object(object) = value else {
            continue;
        };
        // A call that converts nothing leaves a global whose methods the
        // script replaced alone: only a conversion would have to call them.
        if !numeric
            && !text_receiver
            && object.is_wasm_global()
            && !object.wasm_global_intact(true)?
        {
            continue;
        }
        let (primitive, boxed) = match object.wasm_primitive()? {
            Some(primitive) => (primitive, false),
            None => match object.boxed_primitive()? {
                Some(primitive) => (primitive, true),
                None => continue,
            },
        };
        if numeric || (boxed && index >= skip && text_receiver) {
            changed.get_or_insert_with(|| args.to_vec())[index] = primitive;
        } else if index >= skip && primitive.is_bigint() {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "op_call",
            });
        }
    }
    Ok(changed)
}

fn symbol_conversion_error(host: Host, args: &[RuntimeValue]) -> Option<Error> {
    // A symbol wrapper converts as the symbol it holds.
    let mut converted = Vec::new();
    let args = if args
        .iter()
        .any(|arg| matches!(arg, RuntimeValue::Object(object) if object.is_symbol_wrapper()))
    {
        for arg in args {
            converted.push(match arg {
                RuntimeValue::Object(object) => match object.wrapper_primitive() {
                    Ok(Some(symbol)) => RuntimeValue::Symbol(symbol),
                    Ok(None) => arg.clone(),
                    Err(error) => return Some(error),
                },
                _ => arg.clone(),
            });
        }
        &converted[..]
    } else {
        args
    };
    let symbol = |index: usize| matches!(args.get(index), Some(RuntimeValue::Symbol(_)));
    let number = || Some(crate::interpreter::symbol_number_error());
    let string = || Some(crate::interpreter::symbol_string_error());
    // Arrays share these method names and convert nothing.
    let text_receiver = args.first().is_some_and(RuntimeValue::is_string_like);
    match host {
        Host::Number | Host::IsNaN | Host::IsFinite if symbol(0) => number(),
        Host::Math(math)
            if math
                .consumed_args(args)
                .iter()
                .any(|arg| matches!(arg, RuntimeValue::Symbol(_))) =>
        {
            number()
        }
        Host::StringFromCharCode | Host::StringFromCodePoint
            if args
                .iter()
                .any(|arg| matches!(arg, RuntimeValue::Symbol(_))) =>
        {
            number()
        }
        // The sumPrecise markers never reach this conversion: the lowered
        // loop passes each yielded value to SumPreciseAdd, which reports a
        // symbol as a non-number itself.
        Host::SumPrecise
        | Host::SumPrecisePrepare
        | Host::SumPreciseAdd
        | Host::SumPreciseCompute => None,
        Host::ParseInt | Host::ParseFloat | Host::Uri(_) if symbol(0) => string(),
        Host::ParseInt if symbol(1) => number(),
        // The receiver is a string; the first argument is what it searches or
        // measures with.
        Host::StringMethod(
            StringMethod::At
            | StringMethod::CharAt
            | StringMethod::CharCodeAt
            | StringMethod::CodePointAt
            | StringMethod::Slice
            | StringMethod::Substr
            | StringMethod::Substring
            | StringMethod::Repeat
            | StringMethod::PadStart
            | StringMethod::PadEnd,
        ) if text_receiver && symbol(1) => number(),
        Host::StringMethod(
            StringMethod::Normalize
            | StringMethod::IndexOf
            | StringMethod::LastIndexOf
            | StringMethod::Includes
            | StringMethod::StartsWith
            | StringMethod::EndsWith
            | StringMethod::Concat,
        ) if text_receiver && symbol(1) => string(),
        _ => None,
    }
}

/// The error of a call that converts a typed array whose buffer was detached or shrunk below it:
/// the view has no string form and no number form, so the conversion throws.
fn out_of_bounds_view_conversion(host: Host, args: &[RuntimeValue]) -> Option<Error> {
    if !stringifies_arguments(host)
        && !matches!(
            host,
            Host::Number | Host::IsNaN | Host::IsFinite | Host::Math(_)
        )
    {
        return None;
    }
    // The string methods the arrays share compare or ignore their arguments.
    if matches!(host, Host::StringMethod(_)) && args.first().is_some_and(RuntimeValue::is_array) {
        return None;
    }
    let args = match host {
        Host::Math(math) => math.consumed_args(args),
        _ => args,
    };
    args.iter().find_map(|arg| match arg {
        RuntimeValue::Object(object) => object.out_of_bounds_view_error(),
        _ => None,
    })
}

/// Whether the call would stringify a typed array too long to join.
fn converts_to_long_text(host: Host, args: &[RuntimeValue]) -> bool {
    stringifies_arguments(host)
        && args
            .iter()
            .any(|arg| matches!(arg, RuntimeValue::Object(o) if o.typed_text_too_long()))
}

/// Whether the call converts its arguments, and its receiver, to strings.
fn stringifies_arguments(host: Host) -> bool {
    matches!(
        host,
        Host::Print
            | Host::PrintPrefix
            | Host::String
            | Host::ParseInt
            | Host::ParseFloat
            | Host::Uri(_)
            | Host::StringMethod(
                StringMethod::ToString
                    | StringMethod::At
                    | StringMethod::CharAt
                    | StringMethod::CharCodeAt
                    | StringMethod::CodePointAt
                    | StringMethod::Slice
                    | StringMethod::Substr
                    | StringMethod::Substring
                    | StringMethod::IndexOf
                    | StringMethod::LastIndexOf
                    | StringMethod::Includes
                    | StringMethod::StartsWith
                    | StringMethod::EndsWith
                    | StringMethod::Trim
                    | StringMethod::TrimStart
                    | StringMethod::TrimEnd
                    | StringMethod::Repeat
                    | StringMethod::PadStart
                    | StringMethod::PadEnd
                    | StringMethod::ToLowerCase
                    | StringMethod::ToUpperCase
                    | StringMethod::LocaleCase(_)
                    | StringMethod::Normalize
                    | StringMethod::IsWellFormed
                    | StringMethod::ToWellFormed
                    | StringMethod::Concat
                    | StringMethod::Html(_)
            )
            | Host::ArrayMethod(ArrayMethod::Join)
    )
}

/// Whether the call would convert a Date argument with ToString, which needs a time zone.
/// Array and Date receivers compare or ignore their arguments and are not affected.
fn converts_dates_to_strings(host: Host, args: &[RuntimeValue]) -> bool {
    let receiver = args.first();
    let affected = match host {
        Host::String | Host::ParseInt | Host::ParseFloat | Host::ArrayMethod(ArrayMethod::Join) => {
            true
        }
        Host::StringMethod(_) => {
            receiver.is_some_and(|r| !r.is_array() && r.date_value().is_none())
        }
        _ => false,
    };
    affected && args.iter().any(|arg| arg.date_value().is_some())
}

fn string(text: String) -> RuntimeValue {
    RuntimeValue::String(text.encode_utf16().collect::<Vec<_>>().into())
}

fn to_integer(value: &RuntimeValue) -> f64 {
    let number = value.to_number();
    if number.is_nan() { 0.0 } else { number.trunc() }
}

fn to_string_radix(
    value: Option<&RuntimeValue>,
    runtime: &Runtime<'_>,
    site: Site<'_>,
) -> Result<i32, Error> {
    let Some(value) = value else {
        return Ok(10);
    };
    if value.as_scalar() == Some(Word::UNDEFINED) {
        return Ok(10);
    }
    let radix = to_integer(value);
    if (2.0..=36.0).contains(&radix) {
        Ok(radix as i32)
    } else {
        Err(runtime.throw_range_error("toString() radix argument must be between 2 and 36", site))
    }
}

impl NumberMethod {
    fn call(
        self,
        value: f64,
        args: &[RuntimeValue],
        runtime: &Runtime<'_>,
        site: Site<'_>,
    ) -> Result<RuntimeValue, Error> {
        runtime.number_method(
            match self {
                Self::Fixed => PrimitiveMethod::NumberToFixed,
                Self::Precision => PrimitiveMethod::NumberToPrecision,
                Self::Exponential => PrimitiveMethod::NumberToExponential,
            },
            value,
            args,
            site,
        )
    }
}

// Match the flat string limit on bytecode addition. Check during expansion,
// since substitutions such as $' can produce quadratic output.
pub(crate) const MAX_UNITS: usize = 1 << 24;

/// Match the array-join bound for `toLocaleString` element visits.
const MAX_LOCALE_ELEMENTS: u32 = 1 << 20;

/// Element visits for the generic `Array.prototype.join` lowering.
const MAX_JOIN_ELEMENTS: u32 = 1 << 20;

pub(super) fn to_integer_or_infinity(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.trunc() + 0.0
    }
}

pub(super) fn to_length(value: f64) -> f64 {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    let value = to_integer_or_infinity(value);
    if value <= 0.0 {
        0.0
    } else {
        value.min(MAX_SAFE_INTEGER)
    }
}

/// SameValueZero for the values the compiler can compare without user code.
/// Numbers compare by value, so `NaN` matches `NaN` and either zero matches
/// the other. Strings compare by bounded content, BigInts by value, and
/// objects and symbols by identity, which is also their strict equality.
fn same_value_zero(left: &RuntimeValue, right: &RuntimeValue) -> Result<bool, Error> {
    if left.is_string_like() && right.is_string_like() {
        return left.eq_strings_bounded(right, crate::interpreter::HOST_STRING_LIMIT);
    }
    Ok(match (left, right) {
        (RuntimeValue::Scalar(left), RuntimeValue::Scalar(right)) => {
            match (left.as_number(), right.as_number()) {
                (Some(left), Some(right)) => left == right || (left.is_nan() && right.is_nan()),
                _ => left == right,
            }
        }
        _ => left == right,
    })
}

impl StringMethod {
    fn call(
        self,
        s: &Arc<[u16]>,
        args: &[RuntimeValue],
        runtime: &Runtime<'_>,
        site: Site<'_>,
    ) -> Result<RuntimeValue, Error> {
        let first = argument(args, 0);
        let index = || first.try_to_number();
        // Explicit undefined has the same default as omission. NaN can
        // select a different bound and must reach the UTF-16 algorithms.
        let position = || -> Result<Option<f64>, Error> {
            args.get(1)
                .filter(|v| v.as_scalar() != Some(Word::UNDEFINED))
                .map(RuntimeValue::try_to_number)
                .transpose()
        };
        let string = |units: Vec<u16>| RuntimeValue::String(units.into());
        let unit = |u: u16| RuntimeValue::String([u].into());
        let boolean = |b| RuntimeValue::Scalar(Word::from_bool(b));
        let number = |n| RuntimeValue::Scalar(Word::from_number_purified(n));
        let found = |i: Option<usize>| number(i.map_or(-1.0, |n| n as f64));
        Ok(match self {
            Self::ToString | Self::ValueOf => RuntimeValue::String(s.clone()),
            Self::At => strings::at(s, index()?).map_or(Word::UNDEFINED.into(), unit),
            Self::CharAt => {
                strings::char_at(s, index()?).map_or_else(|| RuntimeValue::text(""), unit)
            }
            Self::CharCodeAt => {
                number(strings::char_code_at(s, index()?).map_or(f64::NAN, f64::from))
            }
            Self::CodePointAt => strings::code_point_at(s, index()?)
                .map_or(Word::UNDEFINED.into(), |n| Word::from_u32(n).into()),
            Self::Slice => string(strings::slice(s, index()?, position()?)),
            Self::Substr => string(strings::substr(s, index()?, position()?)),
            Self::Substring => string(strings::substring(s, index()?, position()?)),
            Self::IndexOf => found(strings::index_of(s, &text(first), position()?)),
            Self::LastIndexOf => found(strings::last_index_of(s, &text(first), position()?)),
            Self::Includes => boolean(strings::includes(s, &text(first), position()?)),
            Self::StartsWith => boolean(strings::starts_with(s, &text(first), position()?)),
            Self::EndsWith => boolean(strings::ends_with(s, &text(first), position()?)),
            Self::Trim => string(strings::trim(s)),
            Self::TrimStart => string(strings::trim_start(s)),
            Self::TrimEnd => string(strings::trim_end(s)),
            Self::Html(method) => string(
                strings::create_html(method, s, &text(first), MAX_UNITS)
                    .ok_or(Error::StringLimit)?,
            ),
            Self::Repeat => {
                let count = to_integer_or_infinity(first.try_to_number()?);
                if count < 0.0 || !count.is_finite() {
                    return Err(runtime.throw_range_error(
                        "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
                        site,
                    ));
                }
                if !s.is_empty() && count * s.len() as f64 > MAX_UNITS as f64 {
                    return Err(Error::StringLimit);
                }
                string(strings::repeat(s, count).map_err(|error| {
                    string_error(
                        runtime,
                        site,
                        error,
                        "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
                    )
                })?)
            }
            Self::PadStart | Self::PadEnd => {
                let max_arg = first;
                let fill_arg = args.get(1);
                let max_length = to_length(max_arg.try_to_number()?);
                let fill = fill_arg
                    .filter(|value| value.as_scalar() != Some(Word::UNDEFINED))
                    .map(text);
                // An empty fill returns the string unchanged before any limit
                // check, exactly as the reference does.
                if max_length <= s.len() as f64
                    || fill.as_deref().is_some_and(|fill| fill.is_empty())
                {
                    return Ok(string(s.to_vec()));
                }
                if max_length > crate::rope::MAX_STRING_LENGTH as f64 {
                    return Err(runtime.throw_range_error("Out of memory", site));
                }
                if max_length > MAX_UNITS as f64 {
                    return RuntimeValue::String(s.clone()).padded_rope(
                        max_length as usize,
                        fill.unwrap_or_else(|| [u16::from(b' ')].into()),
                        matches!(self, Self::PadStart),
                    );
                }
                let padded = if matches!(self, Self::PadStart) {
                    strings::pad_start(s, max_length, fill.as_deref())
                } else {
                    strings::pad_end(s, max_length, fill.as_deref())
                };
                string(padded.map_err(|error| string_error(runtime, site, error, "Out of memory"))?)
            }
            Self::LocaleCase(upper) => {
                if s.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                let RuntimeValue::Object(locales) = first else {
                    return Err(Error::Heap);
                };
                let tag = if locales.array_length()? == 0 {
                    String::new()
                } else {
                    locales.array_get(0)?.try_display(MAX_UNITS)?
                };
                let language = tag.split('-').next().unwrap_or_default();
                let converted = if matches!(language, "az" | "el" | "lt" | "tr") {
                    #[cfg(feature = "system-icu")]
                    {
                        strings::locale_case::convert(s, language, upper, MAX_UNITS).ok_or(
                            Error::Unsupported {
                                offset: site.offset,
                                opcode: "ICU case conversion",
                            },
                        )?
                    }
                    #[cfg(not(feature = "system-icu"))]
                    return Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "locale case conversion needs system-icu",
                    });
                } else {
                    let result = if upper {
                        strings::to_upper_case(s)
                    } else {
                        strings::to_lower_case(s)
                    };
                    result.map_err(|error| string_error(runtime, site, error, "Out of memory"))?
                };
                if converted.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                string(converted)
            }
            Self::ToLowerCase => {
                if s.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                let result = strings::to_lower_case(s)
                    .map_err(|error| string_error(runtime, site, error, "Out of memory"))?;
                if result.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                string(result)
            }
            Self::ToUpperCase => {
                if s.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                let result = strings::to_upper_case(s)
                    .map_err(|error| string_error(runtime, site, error, "Out of memory"))?;
                if result.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                string(result)
            }
            Self::Normalize => {
                // `undefined` (or an omitted argument) defaults to NFC, as in
                // stringProtoFuncNormalize. Any other form argument is read as
                // a string first; an invalid one is a RangeError.
                let form = match first.as_scalar() {
                    Some(Word::UNDEFINED) => string_normalize::NormalizationForm::Nfc,
                    _ => {
                        let units = text(first).to_vec();
                        string_normalize::NormalizationForm::from_form_argument(&units).ok_or_else(
                            || {
                                runtime.throw_range_error(
                                    "argument does not match any normalization form",
                                    site,
                                )
                            },
                        )?
                    }
                };
                let result = string_normalize::normalize(s, form).map_err(|error| match error {
                    string_normalize::NormalizeError::Unsupported => Error::Unsupported {
                        offset: site.offset,
                        opcode: "op_call",
                    },
                    string_normalize::NormalizeError::TooLong
                    | string_normalize::NormalizeError::OutputTooLarge => {
                        runtime.throw_range_error("Out of memory", site)
                    }
                    string_normalize::NormalizeError::IcuUnavailable(_)
                    | string_normalize::NormalizeError::Icu(_) => {
                        runtime.throw_range_error("Out of memory", site)
                    }
                })?;
                if result.len() > MAX_UNITS {
                    return Err(Error::StringLimit);
                }
                string(result)
            }
            Self::IsWellFormed => boolean(strings::is_well_formed(s)),
            Self::ToWellFormed => string(strings::to_well_formed(s)),
            Self::Concat => {
                let mut result = Vec::new();
                let mut append = |units: &[u16]| -> Result<(), Error> {
                    if units.len() > MAX_UNITS - result.len() {
                        return Err(Error::StringLimit);
                    }
                    result
                        .try_reserve(units.len())
                        .map_err(|_| Error::StringLimit)?;
                    result.extend_from_slice(units);
                    Ok(())
                };
                append(s)?;
                for value in args {
                    let text = value
                        .intrinsic_string()?
                        .unwrap_or_else(|| value.to_js_string());
                    let RuntimeValue::String(units) = text else {
                        unreachable!("ToString produces a string")
                    };
                    append(&units)?;
                }
                string(result)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::compiler::compile_with_shell;

    #[test]
    fn builtin_calls_are_available_without_shell_globals() {
        let source =
            "let s=' 2a '; Number.isInteger(parseInt(s.trim(),16)) && typeof print === 'undefined'";
        let script = compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), false).unwrap();
        assert_eq!(script.execute(100).unwrap().as_bool(), Some(true));
    }

    #[test]
    fn direct_math_without_shell_ignores_unused_trailing_arguments() {
        let source = "Math.f16round(1.1, 1n, Symbol()) === 1.099609375 && \
            Math.fround(1.5, Symbol(), 1n) === 1.5 && \
            Math.clz32(1, 1n, Symbol()) === 31 && \
            Math.imul(6, 7, 1n, Symbol()) === 42";
        let script = compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), false).unwrap();
        assert_eq!(script.execute(1_000).unwrap().as_bool(), Some(true));
    }
}

#[cfg(test)]
mod array_tests {
    use crate::{compiler::compile, interpreter};

    fn run(source: &str) -> Vec<String> {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        lines
    }

    #[test]
    fn direct_array_methods_preserve_holes_and_argument_order() {
        let lines = run(r#"
            let a=[1,,3];
            print(Array.isArray(a), Array.isArray({}), Array.isArray(null), Array.isArray("x"));
            print(a.length, a.join("-"), a.join(""));
            print(a.push(4,5), a.length, a.join(","));
            print(a.pop(), a.length, a.join(","));
            print(a.shift(), a.length, a.join(","));
            print(a.unshift(9,8), a.length, a.join(","));
            print(a.reverse()===a, a.length, a.join(","));
            let b=[1,,,4]; b.reverse(); print(b.length, 1 in b, 2 in b, b.join(","));
            let n=0; print([n++,2].push(n++,n++), n);
            let nested=[[1,2],[3]]; print(nested.join("|"));
            "#);
        assert_eq!(
            lines,
            [
                "true false false false",
                "3 1--3 13",
                "5 5 1,,3,4,5",
                "5 4 1,,3,4",
                "1 3 ,3,4",
                "5 5 9,8,,3,4",
                "true 5 4,3,,8,9",
                "4 false false 4,,,1",
                "4 3",
                "1,2|3",
            ]
        );
    }

    #[test]
    fn sparse_structural_methods_do_not_walk_the_missing_prefix() {
        let lines = run(r#"
            let a=[];
            a.length=1000000000;
            a[999999999]=1;
            a.shift();
            print(a.length, a[999999998]);
            a.unshift(7);
            print(a.length, a[0], a[999999999]);
            a.reverse();
            print(a.length, a[0], a[999999999]);
            "#);
        assert_eq!(lines, ["999999999 1", "1000000000 7 1", "1000000000 1 7",]);
    }

    #[test]
    fn join_rejects_arrays_beyond_the_work_limit() {
        let script = compile(
            &"let a=[]; a.length=1048577; a.join();"
                .encode_utf16()
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(matches!(
            script.execute_value(10_000),
            Err(interpreter::Error::StringLimit)
        ));
    }

    const SEARCH_SCRIPT: &str = r#"
        let holes=[42,,,0];
        print(holes.indexOf(0), holes.indexOf(undefined), holes.includes(undefined), holes.lastIndexOf(undefined));
        let nan=[42.195, NaN, , 0];
        print(nan.indexOf(NaN), nan.includes(NaN), nan.indexOf(0));
        let zeros=[42.195,-0.0,0,-Infinity];
        print(zeros.indexOf(0), zeros.includes(-0), zeros.indexOf(Infinity), zeros.indexOf(-Infinity));
        let range=[0,1,2,3,4,5,6,7,8,9,10,11,12];
        print(range.indexOf(3,-10), range.indexOf(3,-2), range.indexOf(3,8), range.indexOf(3,-20));
        print(range.indexOf(1,Infinity), range.indexOf(1,-Infinity), range.indexOf(3,NaN));
        print([].indexOf(5), [].includes(5), [10,20,30,40].includes(20,5), [10,20,30,40].includes(40,3));
        let strings=['cocoa','cappuccino','matcha','rize','kilimanjaro'];
        print(strings.indexOf('cocoa',0), strings.indexOf('cocoa',-5), strings.indexOf('cocoa',-1));
        let rope='ab'+'cd'; let mixed=[rope,'hello',,''];
        print(mixed.indexOf('abcd'), mixed.includes('abcd'), mixed.lastIndexOf('hello'), mixed.slice(1,3).length, mixed.slice(1,3).join('|'));
        let holey=['ab'+'cd']; holey[3]='';
        print(holey.indexOf(''), holey.indexOf('abcd'), holey.indexOf(undefined));
        let rescan=['zz'+'zz','abcd','ab'+'cd'];
        print(rescan.indexOf('abcd'), rescan.includes('abcd'));
        let dup=['ab'+'cd','zz'+'zz','ab'+'cd'];
        print(dup.indexOf('abcd',1), dup.indexOf('abcd',-1), dup.indexOf('zzzz',2));
        let at=[10,,30];
        print(at.at(0), at.at(1), at.at(-1), at.at(-2), at.at(9), at.at(-9));
        let sl=[0,,2,3];
        print(sl.slice(1,3).length, sl.slice(1,3).join(','), sl.slice(-2).join(','), sl.slice(3,1).length);
        let shared={x:1}; let src=[1,,shared]; let other=[,4]; let cat=src.concat(other,5);
        print(cat.length, cat.join(','), cat[2]===shared, 1 in cat, 3 in cat);
        let copy=src.concat();
        print(copy.length, copy===src, copy[2]===shared);
        print([1,2,1,2].lastIndexOf(1), [1,2,1,2].lastIndexOf(1,1), [1,2,1,2].lastIndexOf(1,-2), [1,2,1,2].lastIndexOf(9));
        print([1,2,1].lastIndexOf(1, undefined));
        print('abc'.includes('b'), 'abc'.indexOf('b'), 'abc'.lastIndexOf('b'), 'abc'.slice(1), 'abc'.at(-1), 'abc'.concat('d'));
        let count=0;
        for (let i=0;i<20;i++) { if (mixed.indexOf('abcd')===0) count++; }
        print(count);
    "#;

    #[test]
    fn array_search_slice_at_and_concat_preserve_holes_and_aliasing() {
        assert_eq!(
            run(SEARCH_SCRIPT),
            [
                "3 -1 true -1",
                "-1 true 3",
                "1 true -1 3",
                "3 -1 -1 3",
                "-1 1 3",
                "-1 false false true",
                "0 0 -1",
                "0 true 1 2 hello|",
                "3 0 -1",
                "1 true",
                "2 2 -1",
                "10 undefined 30 undefined undefined undefined",
                "2 ,2 2,3 0",
                "6 1,,[object Object],,4,5 true false false",
                "3 false true",
                "2 0 2 -1",
                "0",
                "true 1 1 bc c abcd",
                "20",
            ]
        );
    }

    fn native_jsc() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("NATIVE_JSC") {
            return std::path::PathBuf::from(path);
        }
        if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
            return std::path::PathBuf::from(release).join("bin").join("jsc");
        }
        panic!("set NATIVE_JSC or WEBKIT_RELEASE to the pinned jsc shell");
    }

    #[test]
    #[ignore = "set NATIVE_JSC or WEBKIT_RELEASE to run against the pinned jsc shell"]
    fn differential_array_search_cases_against_native_jsc() {
        let native = std::process::Command::new(native_jsc())
            .args(["-e", SEARCH_SCRIPT])
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{native:?}"
        );
        let native = String::from_utf8(native.stdout).expect("jsc output is utf8");
        let ours = run(SEARCH_SCRIPT).join("\n") + "\n";
        assert_eq!(ours, native);
    }
}

#[cfg(test)]
mod number_tests {
    use crate::compiler::compile;
    use crate::interpreter::{self, RuntimeValue};

    fn thrown(result: Result<RuntimeValue, interpreter::Error>) -> (String, String) {
        let Err(interpreter::Error::Thrown {
            value: RuntimeValue::Object(error),
            ..
        }) = result
        else {
            panic!("expected a thrown object: {result:?}");
        };
        let field = |name: &str| {
            error
                .get(&name.encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string()
        };
        (field("name"), field("message"))
    }

    fn run(source: &str) -> Vec<String> {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        lines
    }

    #[test]
    fn number_and_boolean_prototype_methods() {
        let lines = run(r#"
            let n=255;
            print(n.toString(), n.toString(10), n.toString(16), n.toString(2), n.toString(36));
            print((-255).toString(16), (0).toString(2), (-0.0).toString(2));
            print((123.456).toFixed(2), (123.456).toExponential(2), (123.456).toExponential(),
                  (123.456).toPrecision(4), (123.456).toPrecision());
            print(n.valueOf(), (1.5).valueOf(), true.toString(), false.toString(),
                  true.valueOf(), false.valueOf());
            print("abc".toString(), "abc".valueOf());
            "#);
        assert_eq!(
            lines,
            [
                "255 255 ff 11111111 73",
                "-ff 0 0",
                "123.46 1.23e+2 1.23456e+2 123.5 123.456",
                "255 1.5 true false true false",
                "abc abc",
            ]
        );
    }

    #[test]
    fn zero_to_string_regression() {
        let lines = run(r#"
            function test2() { return 0..toString(2); }
            function test4() { return 0..toString(4); }
            function test8() { return 0..toString(8); }
            function test16() { return 0..toString(16); }
            function test32() { return 0..toString(32); }
            print(test2(), test4(), test8(), test16(), test32());
            "#);
        assert_eq!(lines, ["0 0 0 0 0"]);
    }

    #[test]
    fn number_to_string_with_radix_10_regression() {
        let lines = run(r#"
            function test() {
                let out='';
                for (let i=0; i<10; ++i) out += i.toString(10);
                return out;
            }
            let same=true;
            for (let i=0; i<10; ++i) if (i.toString(10) !== '' + i) same=false;
            print(test(), same);
            "#);
        assert_eq!(lines, ["0123456789 true"]);
    }

    #[test]
    fn explicit_numeric_method_errors() {
        for (source, name, message) in [
            (
                "let n=1; n.toString(1);",
                "RangeError",
                "toString() radix argument must be between 2 and 36",
            ),
            (
                "let n=1; n.toString(37);",
                "RangeError",
                "toString() radix argument must be between 2 and 36",
            ),
            (
                "let n=1; n.toFixed(-1);",
                "RangeError",
                "toFixed() argument must be between 0 and 100",
            ),
            (
                "let n=1; n.toFixed(101);",
                "RangeError",
                "toFixed() argument must be between 0 and 100",
            ),
            (
                "let n=1; n.toExponential(101);",
                "RangeError",
                "toExponential() argument must be between 0 and 100",
            ),
            (
                "let n=1; n.toPrecision(0);",
                "RangeError",
                "toPrecision() argument must be between 1 and 100",
            ),
            (
                "let n=1; n.toPrecision(101);",
                "RangeError",
                "toPrecision() argument must be between 1 and 100",
            ),
        ] {
            let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
            assert_eq!(
                thrown(script.execute_value(10_000)),
                (name.to_owned(), message.to_owned()),
                "{source}"
            );
        }
        for (source, name, message) in [
            (
                "let b=true; b.toFixed(2);",
                "TypeError",
                "b.toFixed is not a function. (In 'b.toFixed(2)', 'b.toFixed' is undefined)",
            ),
            (
                "let s='x'; s.toPrecision(2);",
                "TypeError",
                "s.toPrecision is not a function. (In 's.toPrecision(2)', 's.toPrecision' is undefined)",
            ),
        ] {
            let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
            assert_eq!(
                thrown(script.execute_value(10_000)),
                (name.to_owned(), message.to_owned()),
                "{source}"
            );
        }
    }

    fn native_jsc() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("NATIVE_JSC") {
            return std::path::PathBuf::from(path);
        }
        if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
            return std::path::PathBuf::from(release).join("bin").join("jsc");
        }
        panic!("set NATIVE_JSC or WEBKIT_RELEASE to the pinned jsc shell");
    }

    #[test]
    #[ignore = "set NATIVE_JSC or WEBKIT_RELEASE to run against the pinned jsc shell"]
    fn differential_numeric_methods_against_native_jsc() {
        let script = r#"
let n=255;
print(n.toString(), n.toString(10), n.toString(16), n.toString(2), n.toString(36));
print((-255).toString(16), (0).toString(2), (-0.0).toString(2));
print((123.456).toFixed(2), (123.456).toExponential(2), (123.456).toExponential(), (123.456).toPrecision(4), (123.456).toPrecision());
print(n.valueOf(), (1.5).valueOf(), true.toString(), false.toString(), true.valueOf(), false.valueOf());
print("abc".toString(), "abc".valueOf());
print(0..toString(2), 0..toString(4), 0..toString(8), 0..toString(16), 0..toString(32));
let out='';
for (let i=0; i<10; ++i) out += i.toString(10);
print(out);
for (let radix=2; radix<=36; ++radix) print((123456789).toString(radix), (-123456789).toString(radix));
"#;
        let native = std::process::Command::new(native_jsc())
            .args(["-e", script])
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{native:?}"
        );
        let native = String::from_utf8(native.stdout).expect("jsc output is utf8");
        let ours = run(script).join("\n") + "\n";
        assert_eq!(ours, native);
    }
}
