// SPDX-License-Identifier: BSD-3-Clause
//! Realm methods whose observable conversions run in interpreter frames.
//! The cache key contains no heap handles and is shared by every global.

use super::*;
use crate::property::Descriptor;
use crate::{compiler::temporal::PartialFrame, temporal::partial_date::PartialKind};
use primitive_objects::NumberStatic;
use prototypes::Prototypes;

/// The steps that read a base64 options object in bytecode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Uint8Step {
    Check,
    Alphabet,
    /// `lastChunkHandling`, or `omitPadding` for `toBase64`.
    Second,
    Pack,
}
/// The `Uint8Array` base64 and hex functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Uint8Function {
    FromBase64,
    FromHex,
    SetFromBase64,
    SetFromHex,
    ToBase64,
    ToHex,
}
impl Uint8Function {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::FromBase64 => "fromBase64",
            Self::FromHex => "fromHex",
            Self::SetFromBase64 => "setFromBase64",
            Self::SetFromHex => "setFromHex",
            Self::ToBase64 => "toBase64",
            Self::ToHex => "toHex",
        }
    }
    fn length(self) -> u32 {
        u32::from(!matches!(self, Self::ToBase64 | Self::ToHex))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BuiltinFrame {
    JsonParse,
    JsonStringify,
    RawJson,
    IsRawJson,
    Global(&'static str),
    /// `$.globalObjectFor(value)`.
    DollarGlobalObjectFor,
    Agent(AgentMethod),
    /// `$.evalScript(source)`: evaluate in `this.global`'s realm.
    DollarEvalScript,
    RunString,
    CheckSourceSyntax(crate::parser::ParseGoal),
    AsyncIteratorIdentity,
    AsyncDispose,
    AsyncFromSync(crate::interpreter::ResumeMode, bool),
    /// `a + b` where an operand is an object: both convert with the default
    /// hint, left to right, and the primitives are added.
    Addition,
    /// A template substitution that is an object: the string hint.
    Substitution,
    /// `DataView.prototype.get<Type>` and `set<Type>` with an object for the index or the
    /// value: the index, the value and the byte order convert in that order in this frame,
    /// before the view is checked.
    DataViewAccess(crate::buffers::ElementType, bool),
    /// The shell's `print` called through a function object with a typed
    /// array argument whose string form is a hook: every argument converts in
    /// order in this frame, and the converted strings are printed.
    Print(u8),
    /// `a == b` and `a != b` where one side is an object and the other is
    /// not null or undefined: the object converts with the default hint and
    /// the primitives compare.
    Equal,
    NotEqual,
    /// `a < b`, `a <= b`, `a > b` and `a >= b` where an operand is an object:
    /// both convert with the number hint, the left one first, and the
    /// primitives compare.
    Less,
    LessEq,
    Greater,
    GreaterEq,
    /// `a - b`, `a * b`, `a / b`, `a % b` and `a ** b` where an operand is an
    /// object: both convert with the number hint, the left one first, then
    /// each primitive becomes a number or a BigInt and the operation runs.
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Exponent,
    /// `&`, `|`, `^`, `<<`, `>>` and `>>>` where an operand is an object: the
    /// operands convert as for the arithmetic operators, then each becomes a
    /// BigInt or a 32-bit integer.
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    UnsignedShiftRight,
    /// `~a` where `a` is an object.
    BitNot,
    /// `-a` where `a` is an object.
    Negate,
    /// The number or BigInt an update reads from an object operand.
    ToNumeric,
    /// The same where the operand takes the primitive before `inc` (true) or
    /// `dec` runs on it: a BigInt that the step rejects throws here instead,
    /// and the operand keeps the object.
    ToNumericForUpdate(bool),
    /// `a * 1` and `1 * a` with an object `a`, which the pinned engine reads
    /// as a unary plus: the number hint, then a number.
    ToNumber,
    ObjectValue,
    NativeError {
        kind: usize,
        construct: bool,
    },
    IsError,
    ErrorToString,
    CaptureStackTrace,
    Bind,
    FunctionArguments,
    LoadArguments,
    ObjectToString,
    ObjectValueOf,
    ObjectToLocaleString,
    ObjectGetProto,
    GlobalRead(bool),
    ObjectSetProto,
    ObjectHasOwnProperty,
    ObjectPropertyIsEnumerable,
    ObjectIsPrototypeOf,
    RegExpToString,
    FunctionToString,
    FunctionCall,
    FunctionApply,
    ForwardBound {
        construct: bool,
    },
    InstanceOf {
        ordinary: bool,
    },
    DerivedObject,
    Object(ObjectMethod),
    ObjectGroupBy,
    ObjectFromEntries,
    Reflect(ReflectMethod),
    ReflectWithReceiver(ReflectMethod),
    ReflectConstruct {
        explicit_target: bool,
    },
    ReflectApply,
    Iterator(IteratorBuiltin),
    WeakReference(WeakOp),
    Disposable(bool, StackMethod),
    Array(ArrayBuiltin),
    DateConstruct(u8),
    DateCall,
    DateMethod(&'static str, u8),
    IntlGetCanonicalLocales,
    IntlCollatorConstruct(bool),
    IntlCollatorMethod(&'static str),
    IntlServiceConstruct(crate::intl::Service, bool),
    IntlServiceMethod(crate::intl::Service, &'static str),
    IntlNumberConstruct(bool),
    IntlNumberMethod(&'static str),
    IntlDateTimeConstruct(bool),
    IntlDateTimeMethod(&'static str),
    IntlLocaleConstruct,
    IntlLocaleCall,
    IntlLocaleMethod(&'static str),
    TemporalPartial(PartialKind, PartialFrame),
    TemporalPlainDateConstruct(u8),
    TemporalPlainDateCall,
    TemporalPlainDateFrom,
    TemporalPlainDateCompare,
    TemporalPlainDateMethod(&'static str),
    TemporalInstantConstruct,
    TemporalInstantCall,
    TemporalInstantFrom,
    TemporalInstantFromEpochMilliseconds,
    TemporalInstantFromEpochNanoseconds,
    TemporalInstantCompare,
    TemporalInstantMethod(&'static str),
    Temporal(crate::temporal::TemporalFrame),
    TypedConstruct,
    /// `new DataView(...)` through a function object, with the number of
    /// arguments the call made (at most three).
    DataViewConstruct(u8),
    TypedPrototype(&'static str, u8),
    /// `TypedArray.prototype.set` with an array-like source: observable length
    /// and element Gets, per-element conversion, and a fixed target length for
    /// the initial range check.
    TypedSetArrayLike,
    /// `TypedArray.prototype.set` with a typed-array source and an object
    /// offset, converted before target/source validation and range check.
    TypedSetTypedOffset,
    /// `TypedArray.prototype.fill` when the value or an offset is an object:
    /// value conversion happens before start/end, then the live length is
    /// re-read for a resizable target.
    TypedFillObservable,
    /// `TypedArray.prototype.copyWithin` with observable target/start/end
    /// conversions and a live-length overlap-safe copy.
    TypedCopyWithinObservable,
    /// `TypedArray.prototype.at` with an observable index: the index is
    /// relative to the length captured before its conversion.
    TypedAtObservable,
    ArrayNextObservable,
    /// `TypedArray.prototype.includes` with an object fromIndex, converted
    /// against the length captured before the conversion.
    TypedIncludesObservable,
    /// `TypedArray.prototype.indexOf` with an object fromIndex, converted
    /// against the original length; live length trimming and strict equality.
    TypedIndexOfObservable,
    /// `TypedArray.prototype.lastIndexOf` with an object fromIndex, searching
    /// backwards against the live length with strict equality.
    TypedLastIndexOfObservable,
    /// `TypedArray.prototype.with` with an object index or replacement. The
    /// original length is captured before conversion; the replacement copies
    /// that many elements, with defaults for a shrunk tail.
    TypedWithObservable,
    /// A typed element store whose object value needs observable conversion
    /// before the interpreter performs the actual `op_put_by_val`.
    TypedElementPut,
    TypedFrom,
    TypedOf,
    Collection(CollectionConstructor),
    WeakMethod(CollectionKind, WeakMethod),
    CollectionForEach(crate::objects::CollectionKind),
    SetUnion,
    SetIntersection,
    SetDifference,
    SetSymmetricDifference,
    SetIsSubsetOf,
    SetIsSupersetOf,
    SetIsDisjointFrom,
    MapGroupBy,
    MapGetOrInsertComputed,
    Math(&'static str),
    IsFinite,
    IsNaN,
    ParseInt,
    ParseFloat,
    SymbolCreate,
    SymbolFor,
    FromCharCode,
    FromCodePoint,
    RegExpSplit,
    StringSplit,
    RegExpStringNext,
    RegExpMatchAll,
    StringMatchAll,
    RegExpMatch,
    StringMatch,
    RegExpSearch,
    StringSearch,
    RegExpReplace,
    RegExpExec,
    RegExpCompile,
    RegExpTest,
    Uint8(Uint8Function),
    RegExpFlagsGetter,
    DerivedRegExp,
    /// `RegExp` with an object argument; `construct` is `new RegExp`.
    RegExp {
        construct: bool,
    },
    BigInt,
    BigIntAsN {
        signed: bool,
    },
    BigIntToString,
    NumericLocaleString {
        bigint: bool,
    },
    NumberToString,
    NumberToFixed,
    NumberToExponential,
    NumberToPrecision,
    Number {
        construct: bool,
        supplied: bool,
    },
    BooleanConstruct,
    String {
        construct: bool,
    },
    DerivedString {
        has_arg: bool,
    },
    StringAt,
    StringReplace(bool),
    StringCharAt,
    StringCharCodeAt,
    StringCodePointAt,
    StringConcat(u8),
    StringPadStart,
    StringPadEnd,
    StringHtml(crate::strings::HtmlMethod),
    StringRepeat,
    StringSlice,
    StringSubstring,
    StringSubstr,
    StringIndexOf,
    StringLastIndexOf,
    StringIncludes,
    StringStartsWith,
    StringEndsWith,
    StringTrim,
    StringTrimStart,
    StringTrimEnd,
    StringIsWellFormed,
    StringToWellFormed,
    StringToLowerCase,
    StringToUpperCase,
    StringLocaleCase(bool),
    StringLocaleCompare,
    StringNormalize,
    StringIterator,
    StringRaw,
    ObjectDefineGetter,
    ObjectDefineSetter,
    ObjectLookupGetter,
    ObjectLookupSetter,
    Atomic(super::AtomicMethod),
    Buffer(super::BufferMethod),
    /// `WebAssembly.Module.customSections` with a name that is an object,
    /// whose conversion runs after the module is checked.
    WasmCustomSections,
    /// The setter of `WebAssembly.Global.prototype.value` with a value that
    /// is an object, whose conversion runs after the receiver is checked.
    WasmGlobalSet,
    WasmDrive,
    WasmGet,
    WasmPrimitive,
    WasmString,
    WasmResults,
    WasmTagTypes,
}

impl BuiltinFrame {
    pub(crate) fn is_async(self) -> bool {
        matches!(
            self,
            Self::Disposable(true, StackMethod::Dispose)
                | Self::AsyncDispose
                | Self::AsyncFromSync(..)
                | Self::Array(ArrayBuiltin::FromAsync)
        )
    }

    pub(super) fn length(self) -> u32 {
        match self {
            Self::JsonStringify => 3,
            Self::RegExpSplit
            | Self::StringSplit
            | Self::JsonParse
            | Self::RegExpReplace
            | Self::StringReplace(_) => 2,
            Self::WeakReference(op) => op.length(),
            Self::Global(
                "gc"
                | "fullGC"
                | "edenGC"
                | "gcHeapSize"
                | "getRandomSeed"
                | "hasCustomProperties"
                | "callerSourceOrigin",
            ) => 0,
            Self::RegExpStringNext | Self::AsyncIteratorIdentity | Self::AsyncDispose => 0,
            Self::DateMethod(name, _) => dates::arity(name),
            Self::IntlGetCanonicalLocales | Self::IntlLocaleConstruct | Self::IntlLocaleCall => 1,
            Self::IntlCollatorMethod("compare") => 2,
            Self::IntlCollatorConstruct(_)
            | Self::IntlCollatorMethod("get compare" | "resolvedOptions") => 0,
            Self::IntlServiceConstruct(..) => 0,
            Self::IntlServiceMethod(service, name) => service.arity(name),
            Self::IntlNumberConstruct(_)
            | Self::IntlNumberMethod("get format" | "resolvedOptions")
            | Self::IntlDateTimeConstruct(_)
            | Self::IntlDateTimeMethod("get format" | "resolvedOptions") => 0,
            Self::IntlLocaleMethod(_) => 0,
            Self::TemporalPartial(_, frame) => frame.length(),
            Self::TemporalPlainDateConstruct(_) | Self::TemporalPlainDateCall => 3,
            Self::TemporalPlainDateFrom => 1,
            Self::TemporalPlainDateCompare => 2,
            Self::TemporalPlainDateMethod(name) => temporal::plain_date_method_arity(name),
            Self::TemporalInstantConstruct
            | Self::TemporalInstantCall
            | Self::TemporalInstantFrom
            | Self::TemporalInstantFromEpochMilliseconds
            | Self::TemporalInstantFromEpochNanoseconds => 1,
            Self::TemporalInstantCompare => 2,
            Self::TemporalInstantMethod(name) => temporal::instant_method_arity(name),
            Self::Temporal(frame) => frame.length(),
            Self::Atomic(method) => method.length(),
            Self::Agent(method) => method.length(),
            Self::Buffer(method) => method.length(),
            Self::Iterator(method) => method.length(),
            Self::WeakMethod(_, method) => method.length(),
            Self::Disposable(_, method) => method.length(),
            Self::Object(method) => method.length(),
            Self::BigIntAsN { .. }
            | Self::FunctionApply
            | Self::ObjectGroupBy
            | Self::ReflectConstruct { .. } => 2,
            Self::Reflect(method) | Self::ReflectWithReceiver(method) => method.length(),
            Self::ReflectApply | Self::TypedElementPut => 3,
            Self::TypedSetArrayLike | Self::TypedSetTypedOffset => 2,
            Self::DataViewAccess(_, set) => 1 + u32::from(set),
            Self::TypedFillObservable | Self::TypedCopyWithinObservable => 3,
            Self::TypedAtObservable => 1,
            Self::ArrayNextObservable => 0,
            Self::TypedIncludesObservable
            | Self::TypedIndexOfObservable
            | Self::TypedLastIndexOfObservable
            | Self::TypedWithObservable => 2,
            Self::TypedPrototype("slice" | "subarray" | "copyWithin" | "with", _)
            | Self::Array(
                ArrayBuiltin::CopyWithin
                | ArrayBuiltin::Slice
                | ArrayBuiltin::Splice
                | ArrayBuiltin::With
                | ArrayBuiltin::ToSpliced,
            ) => 2,
            Self::TypedPrototype(
                "reverse" | "toReversed" | "entries" | "keys" | "toString" | "toLocaleString",
                _,
            ) => 0,
            Self::Array(
                ArrayBuiltin::Reverse
                | ArrayBuiltin::ToReversed
                | ArrayBuiltin::Pop
                | ArrayBuiltin::Shift
                | ArrayBuiltin::Flat
                | ArrayBuiltin::ToLocaleString,
            )
            | Self::Array(ArrayBuiltin::ToString)
            | Self::StringTrim
            | Self::StringTrimStart
            | Self::StringTrimEnd
            | Self::StringIsWellFormed
            | Self::StringToWellFormed
            | Self::StringToLowerCase
            | Self::StringToUpperCase
            | Self::StringLocaleCase(_)
            | Self::StringNormalize
            | Self::StringIterator
            | Self::CaptureStackTrace
            | Self::RegExpToString
            | Self::ObjectToString
            | Self::ObjectValueOf
            | Self::ObjectToLocaleString
            | Self::ObjectGetProto
            | Self::GlobalRead(_)
            | Self::ObjectSetProto
            | Self::FunctionToString
            | Self::ErrorToString
            | Self::TypedOf
            | Self::Math("random") => 0,
            Self::StringHtml(method) => u32::from(method.attribute().is_some()),
            Self::ObjectDefineGetter
            | Self::ObjectDefineSetter
            | Self::StringSlice
            | Self::StringSubstring
            | Self::StringSubstr => 2,
            Self::ParseInt | Self::Math("atan2" | "hypot" | "imul" | "min" | "max" | "pow") => 2,
            Self::WasmCustomSections => 2,
            Self::RegExpCompile => 2,
            Self::Uint8(function) => function.length(),
            _ => 1,
        }
    }

    /// The most arguments a `print` frame converts.
    pub(crate) const MAX_PRINT_ARGUMENTS: usize = 32;

    /// The frame that prints `args` when one is a typed array with a hook of
    /// its own, and nothing when the host can print them as they are. More
    /// arguments than a frame converts are refused, never printed unconverted.
    pub(crate) fn print(args: &[R]) -> Result<Option<Self>, Error> {
        if !R::has_print_hook(args)? {
            return Ok(None);
        }
        if args.len() > Self::MAX_PRINT_ARGUMENTS {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "print conversion",
            });
        }
        Ok(Some(Self::Print(args.len() as u8)))
    }

    pub(in crate::interpreter) fn for_call(
        object: &ObjectRef,
        args: &[R],
        new_target: Option<&R>,
    ) -> Option<Self> {
        let construct = new_target.is_some();
        let input_object = matches!(args.first(), Some(R::Object(_)));
        match object.host_constructor() {
            Some(HostConstructor::Date) => {
                return Some(if construct {
                    Self::DateConstruct(args.len().min(7) as u8)
                } else {
                    Self::DateCall
                });
            }
            Some(HostConstructor::IntlCollator) => {
                return Some(Self::IntlCollatorConstruct(construct));
            }
            Some(HostConstructor::IntlService(service)) => {
                return Some(Self::IntlServiceConstruct(service, construct));
            }
            Some(HostConstructor::IntlNumberFormat) => {
                return Some(Self::IntlNumberConstruct(construct));
            }
            Some(HostConstructor::IntlDateTimeFormat) => {
                return Some(Self::IntlDateTimeConstruct(construct));
            }
            Some(HostConstructor::IntlLocale) => {
                return Some(if construct {
                    Self::IntlLocaleConstruct
                } else {
                    Self::IntlLocaleCall
                });
            }
            Some(HostConstructor::TemporalPartial(kind)) => {
                return Some(Self::TemporalPartial(kind, if construct { PartialFrame::Construct } else {PartialFrame::Call}));
            }
            Some(HostConstructor::TemporalPlainDate) => {
                return Some(if construct {
                    Self::TemporalPlainDateConstruct(args.len().min(4) as u8)
                } else {
                    Self::TemporalPlainDateCall
                });
            }
            Some(HostConstructor::TemporalInstant) => {
                return Some(if construct {
                    Self::TemporalInstantConstruct
                } else {
                    Self::TemporalInstantCall
                });
            }
            Some(HostConstructor::Temporal(ctor)) => {
                return Some(Self::Temporal(ctor.frame(construct, args.len())));
            }
            Some(HostConstructor::Builtin(Self::DateMethod(name, _))) if !construct => {
                return Some(Self::DateMethod(
                    name,
                    args.len().min(dates::arity(name) as usize) as u8,
                ));
            }
            Some(HostConstructor::WeakReference(kind)) if construct => {
                return Some(Self::WeakReference(WeakOp::Construct(kind)));
            }
            Some(HostConstructor::Disposable(asynchronous)) if construct => {
                return Some(Self::Disposable(asynchronous, StackMethod::Construct));
            }
            Some(HostConstructor::Error(kind)) => {
                return Some(Self::NativeError { kind, construct });
            }
            Some(HostConstructor::TypedArray(Some(_))) if construct => {
                return Some(Self::TypedConstruct);
            }
            Some(HostConstructor::DataView) if construct => {
                return Some(Self::DataViewConstruct(args.len().min(3) as u8));
            }
            // Ordinary Object calls and new Object(value) perform ToObject.
            // With a distinct new.target, even an object argument is ignored.
            Some(HostConstructor::Object) if matches!(new_target, Some(R::Object(target)) if target.identity() != object.identity()) =>
            {
                return Some(Self::DerivedObject);
            }
            Some(HostConstructor::Number)
                if construct
                    && (input_object
                        || matches!(new_target, Some(R::Object(target)) if target.identity() != object.identity())) =>
            {
                return Some(Self::Number {
                    construct: true,
                    supplied: !args.is_empty(),
                });
            }
            Some(HostConstructor::Number) if !construct && input_object => {
                return Some(Self::Number {
                    construct: false,
                    supplied: true,
                });
            }
            Some(HostConstructor::Boolean)
                if construct
                    && matches!(new_target, Some(R::Object(target)) if target.identity() != object.identity()) =>
            {
                return Some(Self::BooleanConstruct);
            }
            Some(HostConstructor::BigInt) if !construct && input_object => {
                return Some(Self::BigInt);
            }
            Some(HostConstructor::String)
                if construct
                    && matches!(new_target, Some(R::Object(target)) if target.identity() != object.identity()) =>
            {
                return Some(Self::DerivedString {
                    has_arg: !args.is_empty(),
                });
            }
            Some(HostConstructor::String) if input_object => {
                return Some(Self::String { construct });
            }
            Some(HostConstructor::SharedArrayBuffer) if construct => {
                return Some(Self::Buffer(super::BufferMethod::Construct { shared: true }));
            }
            // The length and the options convert in script, and a distinct new.target
            // chooses the prototype, so only those constructions leave the host path.
            Some(HostConstructor::ArrayBuffer)
                if construct
                    && (input_object
                        || matches!(args.get(1), Some(R::Object(_)))
                        || new_target.is_some_and(|target| {
                            matches!(target, R::Object(t) if t.identity() != object.identity())
                        })) =>
            {
                return Some(Self::Buffer(super::BufferMethod::Construct { shared: false }));
            }
            Some(HostConstructor::RegExp) if matches!(new_target, Some(R::Object(target)) if target.identity() != object.identity()) =>
            {
                return Some(Self::DerivedRegExp);
            }
            // An object argument has hooks to run; primitives stay with the host.
            Some(HostConstructor::RegExp) => {
                return (input_object || matches!(args.get(1), Some(R::Object(_))))
                    .then_some(Self::RegExp { construct });
            }
            Some(HostConstructor::Wasm(WasmFunction::ModuleCustomSections))
                if !construct && matches!(args.get(1), Some(R::Object(_))) =>
            {
                return Some(Self::WasmCustomSections);
            }
            Some(HostConstructor::Wasm(WasmFunction::GlobalSetValue))
                if !construct && input_object =>
            {
                return Some(Self::WasmGlobalSet);
            }
            _ if construct => return None,
            // A missing receiver defaults to the target. An explicit
            // undefined receiver (or new.target) is observable.
            Some(HostConstructor::Builtin(Self::Reflect(
                method @ (ReflectMethod::Get | ReflectMethod::Set),
            ))) if args.len() > method.length() as usize => {
                return Some(Self::ReflectWithReceiver(method));
            }
            Some(HostConstructor::Builtin(Self::ReflectConstruct { .. })) => {
                return Some(Self::ReflectConstruct {
                    explicit_target: args.len() >= 3,
                });
            }
            Some(HostConstructor::Builtin(Self::AsyncFromSync(mode, _))) => {
                return Some(Self::AsyncFromSync(mode, !args.is_empty()));
            }
            Some(HostConstructor::Builtin(Self::TypedPrototype(name, _))) => {
                return Some(Self::TypedPrototype(name, args.len().min(3) as u8));
            }
            Some(HostConstructor::Builtin(Self::StringConcat(_))) => {
                let arity = if args.len() <= 2 {
                    args.len() as u8
                } else {
                    u8::MAX
                };
                return Some(Self::StringConcat(arity));
            }
            Some(HostConstructor::Builtin(Self::Math(name)))
                if Self::math_scalar_fast_path(name, args) =>
            {
                return None;
            }
            Some(HostConstructor::Builtin(frame)) => return Some(frame),
            _ => {}
        }
        match object.collection_function()?.1 {
            CollectionFunction::BuiltinFrame(method) => Some(method),
            CollectionFunction::StringIterator if !construct => Some(Self::StringIterator),
            CollectionFunction::RegExpStringNext if !construct => Some(Self::RegExpStringNext),
            CollectionFunction::RegExpProtoFlags if !construct => Some(Self::RegExpFlagsGetter),
            CollectionFunction::Symbol(SymbolMethod::Create) => Some(Self::SymbolCreate),
            CollectionFunction::Symbol(SymbolMethod::For) => Some(Self::SymbolFor),
            // An extracted asN must run both conversions in order, just
            // like a statically resolved call. Primitive arguments need
            // no callbacks and can keep the direct native path.
            CollectionFunction::BigIntStatic(method)
                if !construct && (input_object || matches!(args.get(1), Some(R::Object(_)))) =>
            {
                Some(Self::BigIntAsN {
                    signed: method == bigint_objects::BigIntStatic::AsIntN,
                })
            }
            // Preserve the no-options shortcut. A supplied locale or
            // options object requires the full Intl conversion frame.
            CollectionFunction::PrimitivePrototype(
                method @ (PrimitiveMethod::NumberToLocaleString
                | PrimitiveMethod::BigIntToLocaleString),
            ) if !construct
                && args
                    .iter()
                    .take(2)
                    .any(|v| v.as_scalar() != Some(Word::UNDEFINED)) =>
            {
                Some(Self::NumericLocaleString {
                    bigint: method == PrimitiveMethod::BigIntToLocaleString,
                })
            }
            CollectionFunction::PrimitivePrototype(PrimitiveMethod::BigIntToString)
                if input_object && !construct =>
            {
                Some(Self::BigIntToString)
            }
            // The radix, digits or precision converts by ToIntegerOrInfinity,
            // which runs the hooks of an object and refuses a BigInt or symbol.
            CollectionFunction::PrimitivePrototype(
                method @ (PrimitiveMethod::NumberToString
                | PrimitiveMethod::NumberToFixed
                | PrimitiveMethod::NumberToExponential
                | PrimitiveMethod::NumberToPrecision),
            ) if matches!(
                args.first(),
                Some(R::Object(_) | R::BigInt(_) | R::Symbol(_))
            ) =>
            {
                Some(match method {
                    PrimitiveMethod::NumberToFixed => Self::NumberToFixed,
                    PrimitiveMethod::NumberToExponential => Self::NumberToExponential,
                    PrimitiveMethod::NumberToPrecision => Self::NumberToPrecision,
                    _ => Self::NumberToString,
                })
            }
            CollectionFunction::NumberStatic(NumberStatic::ParseInt) => Some(Self::ParseInt),
            CollectionFunction::NumberStatic(NumberStatic::ParseFloat) => Some(Self::ParseFloat),
            _ => None,
        }
    }

    /// Whether a `Math.<name>` call has only numeric scalar consumed arguments
    /// Whether every consumed argument of `Math.<name>` converts to a number
    /// without observable script hooks or errors (numeric/boolean/nullish
    /// scalars or bounded flat strings), so it can execute directly without
    /// pushing a `BuiltinFrame` or allocating a rest array.
    fn math_scalar_fast_path(name: &'static str, args: &[R]) -> bool {
        if name == "random" {
            return true;
        }
        if name == "sumPrecise" || args.len() > 16 {
            return false;
        }
        let Some(method) = crate::compiler::math_builtins::method(name) else {
            return false;
        };
        method.consumed_args(args).iter().all(|arg| match arg {
            R::Scalar(_) => true,
            R::String(units) => units.len() <= HOST_STRING_LIMIT,
            _ => false,
        })
    }
}

fn is_primitive_direct_key(value: &R) -> bool {
    !matches!(value, R::Object(_) | R::RegExp { .. })
}

impl Runtime<'_> {
    /// Executes a `Math.<name>` builtin directly when [`BuiltinFrame::for_call`]
    /// confirmed that every consumed argument is a side-effect-free scalar or
    /// bounded flat string.
    pub(in crate::interpreter) fn call_math_scalar(&self, name: &'static str, args: &[R]) -> R {
        if name == "random" {
            return Word::from_number_purified(self.random()).into();
        }
        let method = crate::compiler::math_builtins::method(name)
            .expect("math_scalar_fast_path verified known Math method");
        crate::compiler::math_builtins::apply(method, args).into()
    }

    /// An object whose own properties can be read with no script hook. A
    /// module namespace is not one: reading a deferred namespace evaluates
    /// its module, which only the builtin frame can do.
    fn is_plain_direct_object(&self, value: &R) -> bool {
        matches!(
            value,
            R::Object(o)
                if !o.is_proxy()
                    && !o.is_typed()
                    && !o.is_data_view()
                    && !o.is_wasm_cell()
                    && o.boxed_value().is_none()
                    && matches!(self.realm.space.is_module_namespace(o.identity()), Ok(false))
        )
    }

    fn own_enumerable_data_count(&self, object: &ObjectRef) -> Option<usize> {
        let space = &self.realm.space;
        let keys = space.own_keys(object.0.id).ok()?;
        let mut count = 0usize;
        for key in keys {
            if key.as_string().is_none() {
                continue;
            }
            match space.get_own_property(object.0.id, &key).ok()? {
                Some(crate::property::Property::Data {
                    enumerable: true, ..
                }) => count += 1,
                Some(crate::property::Property::Accessor {
                    enumerable: true, ..
                }) => return None,
                _ => {}
            }
        }
        Some(count)
    }

    /// Guarded direct execution for pure side-effect-free `Object`,
    /// `Object.prototype`, and `Reflect` builtins when arguments are ordinary
    /// non-Proxy objects and primitive keys (zero observable script hooks).
    /// Returns `Ok(None)` to fall back to the full VM `BuiltinFrame`.
    pub(in crate::interpreter) fn try_direct_builtin_call(
        &self,
        method: BuiltinFrame,
        receiver: &R,
        args: &[R],
        budget: &mut usize,
        site: Site<'_>,
    ) -> Result<Option<R>, Error> {
        match method {
            BuiltinFrame::ObjectHasOwnProperty | BuiltinFrame::ObjectPropertyIsEnumerable => {
                if !self.is_plain_direct_object(receiver)
                    || !args.first().is_none_or(is_primitive_direct_key)
                {
                    return Ok(None);
                }
                let key = args
                    .first()
                    .cloned()
                    .unwrap_or_else(|| Word::UNDEFINED.into());
                let op = if method == BuiltinFrame::ObjectHasOwnProperty {
                    super::ObjectPrototypeMethod::HasOwnProperty
                } else {
                    super::ObjectPrototypeMethod::PropertyIsEnumerable
                };
                self.object_prototype_method(op, &[receiver.clone(), key], site)
                    .map(Some)
            }
            BuiltinFrame::Object(ObjectMethod::Is) => {
                self.object_method(ObjectMethod::Is, args, site).map(Some)
            }
            BuiltinFrame::Object(
                op @ (ObjectMethod::GetPrototypeOf
                | ObjectMethod::IsExtensible
                | ObjectMethod::GetOwnPropertyNames
                | ObjectMethod::GetOwnPropertySymbols
                | ObjectMethod::Keys),
            ) => {
                if !args.first().is_some_and(|a| self.is_plain_direct_object(a)) {
                    return Ok(None);
                }
                self.object_method(op, args, site).map(Some)
            }
            BuiltinFrame::Object(
                op @ (ObjectMethod::GetOwnPropertyDescriptor | ObjectMethod::HasOwn),
            ) => {
                if !args.first().is_some_and(|a| self.is_plain_direct_object(a))
                    || !args.get(1).is_none_or(is_primitive_direct_key)
                {
                    return Ok(None);
                }
                self.object_method(op, args, site).map(Some)
            }
            BuiltinFrame::Object(op @ (ObjectMethod::Values | ObjectMethod::Entries)) => {
                let Some(R::Object(object)) = args.first() else {
                    return Ok(None);
                };
                if !self.is_plain_direct_object(&args[0]) {
                    return Ok(None);
                }
                let Some(count) = self.own_enumerable_data_count(object) else {
                    return Ok(None);
                };
                *budget = budget
                    .checked_sub(count)
                    .ok_or(Error::BudgetExceeded(site.offset))?;
                self.object_method(op, args, site).map(Some)
            }
            BuiltinFrame::Reflect(
                op @ (ReflectMethod::GetPrototypeOf
                | ReflectMethod::IsExtensible
                | ReflectMethod::OwnKeys),
            ) => {
                if !args.first().is_some_and(|a| self.is_plain_direct_object(a)) {
                    return Ok(None);
                }
                super::reflect::call(op, args, self, site).map(Some)
            }
            // Reflect.has can encounter a Proxy on an ordinary object's
            // prototype chain. Its trap must run in the resumable frame.
            BuiltinFrame::Reflect(op @ ReflectMethod::GetOwnPropertyDescriptor) => {
                if !args.first().is_some_and(|a| self.is_plain_direct_object(a))
                    || !args.get(1).is_none_or(is_primitive_direct_key)
                {
                    return Ok(None);
                }
                super::reflect::call(op, args, self, site).map(Some)
            }
            BuiltinFrame::Array(super::ArrayBuiltin::Push) => {
                if *budget < args.len() {
                    return Ok(None);
                }
                let Some(new_len) = self.realm.try_direct_array_push(receiver, args)? else {
                    return Ok(None);
                };
                *budget -= args.len();
                Ok(Some(Word::from_number_purified(f64::from(new_len)).into()))
            }
            BuiltinFrame::RegExpTest => {
                let R::Object(rx) = receiver else {
                    return Ok(None);
                };
                let undef = R::Scalar(Word::UNDEFINED);
                let input = args.first().unwrap_or(&undef);
                rx.try_direct_test(input, site.offset)
            }
            BuiltinFrame::JsonParse => {
                // Only bypass the frame when there is no reviver and the input
                // needs no observable ToString call.
                if args
                    .get(1)
                    .is_some_and(|v| !v.as_scalar().is_some_and(Word::is_undefined))
                {
                    return Ok(None);
                }
                let input = args.first();
                if !input.is_none_or(|v| matches!(v, R::String(_) | R::Scalar(_))) {
                    return Ok(None);
                }
                self.json_method(super::JsonMethod::Parse, args, site)
                    .map(Some)
            }
            BuiltinFrame::JsonStringify => {
                // Only bypass the frame when there is no replacer and space is
                // absent or a primitive needing no observable conversion.
                if args
                    .get(1)
                    .is_some_and(|v| !v.as_scalar().is_some_and(Word::is_undefined))
                {
                    return Ok(None);
                }
                let space = args.get(2);
                if !space.is_none_or(|v| matches!(v, R::Scalar(_) | R::String(_))) {
                    return Ok(None);
                }
                let undef = R::Scalar(Word::UNDEFINED);
                let val = args.first().unwrap_or(&undef).clone();
                let gap = space.cloned().unwrap_or(undef);
                let result = self.json_method(super::JsonMethod::Stringify, &[val, gap], site)?;
                // `Word::NULL` signals an observable hook/proxy/getter; fall
                // back to the resumable bytecode frame without replaying.
                if result.as_scalar().is_some_and(Word::is_null) {
                    Ok(None)
                } else {
                    Ok(Some(result))
                }
            }
            _ => Ok(None),
        }
    }
}

impl Realm {
    pub(super) fn install_object(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function_prototype: Value,
    ) -> Result<Value, ObjError> {
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let function = self.vm_function(function_prototype)?;
        self.space.make_cacheable_dictionary(function)?;
        self.host_constructors
            .borrow_mut()
            .insert(function, HostConstructor::Object);
        // JSC enumerates the statics before the function metadata.
        for key in [
            "getPrototypeOf",
            "setPrototypeOf",
            "getOwnPropertyDescriptor",
            "getOwnPropertyDescriptors",
            "getOwnPropertyNames",
            "getOwnPropertySymbols",
            "keys",
            "defineProperty",
            "defineProperties",
            "create",
            "seal",
            "freeze",
            "preventExtensions",
            "isSealed",
            "isFrozen",
            "isExtensible",
            "is",
            "assign",
            "values",
            "entries",
            "fromEntries",
            "hasOwn",
            "groupBy",
        ] {
            let frame = match key {
                "fromEntries" => BuiltinFrame::ObjectFromEntries,
                "groupBy" => BuiltinFrame::ObjectGroupBy,
                _ => {
                    BuiltinFrame::Object(ObjectMethod::from_name(key).ok_or(ObjError::NotCallable)?)
                }
            };
            let value =
                self.dynamic_intrinsic(function_prototype, key, HostConstructor::Builtin(frame))?;
            define(function, key, value, true)?;
        }
        for (key, value) in [
            ("length", Value::int32(1)),
            ("name", self.prototype_string("Object")?),
        ] {
            self.space.define_own_property(
                function,
                &key.into(),
                &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
            )?;
        }
        define(global, "Object", function, true)?;
        define(function, "prototype", object, false)?;
        define(object, "constructor", function, true)?;
        Ok(function)
    }

    pub(super) fn install_reflect(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
    ) -> Result<Value, ObjError> {
        let reflect = self.space.new_object(Some(object))?;
        self.space.make_cacheable_dictionary(reflect)?;
        let define = |owner, name: &str, value| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
        };
        for key in [
            "apply",
            "construct",
            "defineProperty",
            "deleteProperty",
            "get",
            "getOwnPropertyDescriptor",
            "getPrototypeOf",
            "has",
            "isExtensible",
            "ownKeys",
            "preventExtensions",
            "set",
            "setPrototypeOf",
        ] {
            let method = match key {
                "apply" => BuiltinFrame::ReflectApply,
                "construct" => BuiltinFrame::ReflectConstruct {
                    explicit_target: false,
                },
                _ => BuiltinFrame::Reflect(
                    ReflectMethod::from_name(key).ok_or(ObjError::NotCallable)?,
                ),
            };
            let value = self.dynamic_intrinsic(function, key, HostConstructor::Builtin(method))?;
            define(reflect, key, value)?;
        }
        self.define_tag(reflect, "Reflect")?;
        let reflect_keys = self.space.own_keys(reflect)?;
        self.globals
            .register_namespace(reflect, Some(reflect_keys.into_iter().collect()));
        define(global, "Reflect", reflect)?;
        Ok(reflect)
    }

    // Detached snapshots represent these as virtual methods. Both the
    // shell and the persistent C evaluator need actual callable properties.
    fn install_conversion_methods(self: &Rc<Self>, roots: &Prototypes) -> Result<(), ObjError> {
        for (owner, name, frame) in [
            (roots.object, "toString", BuiltinFrame::ObjectToString),
            (roots.object, "valueOf", BuiltinFrame::ObjectValueOf),
            (
                roots.object,
                "toLocaleString",
                BuiltinFrame::ObjectToLocaleString,
            ),
            (roots.regexp, "toString", BuiltinFrame::RegExpToString),
        ] {
            let value = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(frame),
            )?;
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )?;
            // The C evaluator installs these after a realm has recorded its
            // native names, and Function.prototype.toString prints from there.
            self.capture_native_name(value)
                .map_err(|_| ObjError::NotCallable)?;
        }
        Ok(())
    }

    pub(super) fn install_builtin_methods(
        self: &Rc<Self>,
        roots: &Prototypes,
    ) -> Result<(), ObjError> {
        let define = |owner, name: &str, value, mutable| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let method = |owner, name, frame| {
            let value = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(frame),
            )?;
            define(owner, name, value, true)
        };
        if self.globals.shell.get() {
            self.install_conversion_methods(roots)?;
        }
        method(
            roots.string_constructor,
            "fromCharCode",
            BuiltinFrame::FromCharCode,
        )?;
        method(
            roots.string_constructor,
            "fromCodePoint",
            BuiltinFrame::FromCodePoint,
        )?;
        method(roots.string, "replace", BuiltinFrame::StringReplace(false))?;
        method(
            roots.string,
            "replaceAll",
            BuiltinFrame::StringReplace(true),
        )?;
        method(roots.regexp, "compile", BuiltinFrame::RegExpCompile)?;
        method(roots.regexp, "exec", BuiltinFrame::RegExpExec)?;
        method(roots.regexp, "test", BuiltinFrame::RegExpTest)?;
        method(roots.string, "split", BuiltinFrame::StringSplit)?;
        method(roots.string, "matchAll", BuiltinFrame::StringMatchAll)?;
        method(roots.string, "match", BuiltinFrame::StringMatch)?;
        method(roots.string, "search", BuiltinFrame::StringSearch)?;
        let protocol = |key, name, frame| {
            let value = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(frame),
            )?;
            self.space.define_own_property(
                roots.regexp,
                &self.well_known_key(key)?,
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
        };
        protocol(
            WellKnown::Split,
            "[Symbol.split]",
            BuiltinFrame::RegExpSplit,
        )?;
        protocol(
            WellKnown::MatchAll,
            "[Symbol.matchAll]",
            BuiltinFrame::RegExpMatchAll,
        )?;
        protocol(
            WellKnown::Match,
            "[Symbol.match]",
            BuiltinFrame::RegExpMatch,
        )?;
        let replace = self.dynamic_intrinsic(
            roots.function_prototype,
            "[Symbol.replace]",
            HostConstructor::Builtin(BuiltinFrame::RegExpReplace),
        )?;
        self.space.define_own_property(
            roots.regexp,
            &self.well_known_key(WellKnown::Replace)?,
            &Descriptor::data(Some(replace), Some(true), Some(false), Some(true)),
        )?;
        protocol(
            WellKnown::Search,
            "[Symbol.search]",
            BuiltinFrame::RegExpSearch,
        )?;
        // Number.parseInt and Number.parseFloat are the very same functions
        // as the global properties, even if one is subsequently overwritten.
        for name in ["parseInt", "parseFloat"] {
            let number = roots.number_constructor;
            let value = self.space.get(number, &name.into(), number)?;
            define(roots.global, name, value, true)?;
        }
        method(roots.global, "isNaN", BuiltinFrame::IsNaN)?;
        method(roots.global, "isFinite", BuiltinFrame::IsFinite)?;
        let math = self.space.new_object(Some(roots.object))?;
        self.space.make_cacheable_dictionary(math)?;
        self.define_tag(math, "Math")?;
        for name in [
            "abs",
            "acos",
            "acosh",
            "asin",
            "asinh",
            "atan",
            "atan2",
            "atanh",
            "cbrt",
            "ceil",
            "clz32",
            "cos",
            "cosh",
            "exp",
            "expm1",
            "floor",
            "fround",
            "f16round",
            "hypot",
            "imul",
            "log",
            "log1p",
            "log2",
            "log10",
            "max",
            "min",
            "pow",
            "random",
            "round",
            "sign",
            "sin",
            "sinh",
            "sqrt",
            "sumPrecise",
            "tan",
            "tanh",
            "trunc",
        ] {
            method(math, name, BuiltinFrame::Math(name))?;
        }
        use std::f64::consts;
        for (name, value) in [
            ("E", consts::E),
            ("LN2", consts::LN_2),
            ("LN10", consts::LN_10),
            ("LOG2E", consts::LOG2_E),
            ("LOG10E", consts::LOG10_E),
            ("PI", consts::PI),
            ("SQRT1_2", consts::FRAC_1_SQRT_2),
            ("SQRT2", consts::SQRT_2),
        ] {
            define(math, name, Value::number(value), false)?;
        }
        let math_keys = self.space.own_keys(math)?;
        self.globals
            .register_namespace(math, Some(math_keys.into_iter().collect()));
        define(roots.global, "Math", math, true)?;
        Ok(())
    }
}

impl HostConstructor {
    pub(in crate::interpreter) fn native_frame(self) -> Option<&'static str> {
        Some(match self {
            Self::Load => "load",
            Self::Builtin(BuiltinFrame::RunString) => "runString",
            Self::Builtin(BuiltinFrame::CheckSourceSyntax(goal)) => goal.shell_name(),
            Self::Builtin(BuiltinFrame::JsonParse) => "parse",
            Self::Builtin(BuiltinFrame::JsonStringify) => "stringify",
            Self::Builtin(BuiltinFrame::RawJson) => "rawJSON",
            Self::Builtin(BuiltinFrame::IsRawJson) => "isRawJSON",
            Self::Eval => "eval",
            Self::EvalScript => "evalScript",
            Self::Function => "Function",
            Self::GeneratorFunction => "GeneratorFunction",
            Self::AsyncFunction => "AsyncFunction",
            Self::AsyncGeneratorFunction => "AsyncGeneratorFunction",
            Self::BigInt => "BigInt",
            Self::Builtin(BuiltinFrame::WeakMethod(_, method)) => method.name(),
            Self::SharedArrayBuffer => "SharedArrayBuffer",
            Self::TypedArray(Some(kind)) => kind.constructor_name(),
            Self::Builtin(BuiltinFrame::Atomic(method)) => method.name(),
            Self::Builtin(BuiltinFrame::Agent(method)) => method.name(),
            Self::Builtin(BuiltinFrame::Buffer(method)) => method.name(),
            Self::Builtin(BuiltinFrame::StringSplit) => "split",
            Self::Builtin(BuiltinFrame::RegExpSplit) => "[Symbol.split]",
            Self::Builtin(BuiltinFrame::StringMatchAll) => "matchAll",
            Self::Builtin(BuiltinFrame::RegExpMatchAll) => "[Symbol.matchAll]",
            Self::Builtin(BuiltinFrame::StringMatch) => "match",
            Self::Builtin(BuiltinFrame::RegExpMatch) => "[Symbol.match]",
            Self::Builtin(BuiltinFrame::StringSearch) => "search",
            Self::Builtin(BuiltinFrame::RegExpSearch) => "[Symbol.search]",
            Self::Builtin(BuiltinFrame::RegExpReplace) => "[Symbol.replace]",
            Self::Builtin(BuiltinFrame::StringReplace(false)) => "replace",
            Self::Builtin(BuiltinFrame::StringReplace(true)) => "replaceAll",
            Self::Builtin(BuiltinFrame::StringRaw) => "raw",
            Self::Builtin(BuiltinFrame::DerivedString { .. }) => "String",
            Self::Builtin(BuiltinFrame::StringAt) => "at",
            Self::Builtin(BuiltinFrame::StringCharAt) => "charAt",
            Self::Builtin(BuiltinFrame::StringCharCodeAt) => "charCodeAt",
            Self::Builtin(BuiltinFrame::StringCodePointAt) => "codePointAt",
            Self::Builtin(BuiltinFrame::StringConcat(_)) => "concat",
            Self::Builtin(BuiltinFrame::StringPadStart) => "padStart",
            Self::Builtin(BuiltinFrame::StringHtml(method)) => method.name(),
            Self::Builtin(BuiltinFrame::StringPadEnd) => "padEnd",
            Self::Builtin(BuiltinFrame::StringRepeat) => "repeat",
            Self::Builtin(BuiltinFrame::StringSlice) => "slice",
            Self::Builtin(BuiltinFrame::StringSubstring) => "substring",
            Self::Builtin(BuiltinFrame::StringSubstr) => "substr",
            Self::Builtin(BuiltinFrame::StringIndexOf) => "indexOf",
            Self::Builtin(BuiltinFrame::StringLastIndexOf) => "lastIndexOf",
            Self::Builtin(BuiltinFrame::StringIncludes) => "includes",
            Self::Builtin(BuiltinFrame::StringStartsWith) => "startsWith",
            Self::Builtin(BuiltinFrame::StringEndsWith) => "endsWith",
            Self::Builtin(BuiltinFrame::StringTrim) => "trim",
            Self::Builtin(BuiltinFrame::StringTrimStart) => "trimStart",
            Self::Builtin(BuiltinFrame::StringTrimEnd) => "trimEnd",
            Self::Builtin(BuiltinFrame::StringIsWellFormed) => "isWellFormed",
            Self::Builtin(BuiltinFrame::StringToWellFormed) => "toWellFormed",
            Self::Builtin(BuiltinFrame::StringToLowerCase) => "toLowerCase",
            Self::Builtin(BuiltinFrame::StringToUpperCase) => "toUpperCase",
            Self::Builtin(BuiltinFrame::StringLocaleCompare) => "localeCompare",
            Self::Builtin(BuiltinFrame::StringLocaleCase(false)) => "toLocaleLowerCase",
            Self::Builtin(BuiltinFrame::StringLocaleCase(true)) => "toLocaleUpperCase",
            Self::Builtin(BuiltinFrame::StringNormalize) => "normalize",
            Self::Builtin(BuiltinFrame::SymbolCreate) => "Symbol",
            Self::Builtin(BuiltinFrame::Object(method)) => method.name(),
            Self::Builtin(BuiltinFrame::ObjectGroupBy) => "groupBy",
            Self::Builtin(BuiltinFrame::ObjectFromEntries) => "fromEntries",
            Self::Builtin(BuiltinFrame::Math(name)) => name,
            Self::Builtin(BuiltinFrame::Global(
                name @ ("encodeURI" | "encodeURIComponent" | "decodeURI" | "decodeURIComponent"
                | "escape" | "unescape"),
            )) => name,
            _ => return None,
        })
    }

    // Callable intrinsics that a Proxy may use as its ordinary call target.
    // Every host constructor is a function value, even when calling it without
    // `new` throws, and the call forwards to the same VM dispatch.
    pub(super) fn proxy_callable_intrinsic(self) -> bool {
        self.is_object_intrinsic()
            || matches!(self, Self::Builtin(_) | Self::Embedded { .. })
            || self.proxy_constructable()
            || matches!(
                self,
                Self::BigInt
                    | Self::Wasm(_)
                    | Self::IsView
                    | Self::ProxyRevocable
                    | Self::Eval
                    | Self::EvalScript
                    | Self::Load
                    | Self::CreateGlobalObject
                    | Self::CreateRealm
            )
    }

    /// Whether `new` through a proxy can dispatch to this builtin.
    pub(super) fn proxy_constructable(self) -> bool {
        matches!(
            self,
            Self::Date
                | Self::IntlService(_)
                | Self::IntlNumberFormat
                | Self::IntlDateTimeFormat
                | Self::IntlCollator
                | Self::Array
                | Self::ArrayBuffer
                | Self::SharedArrayBuffer
                | Self::DataView
                | Self::TypedArray(_)
                | Self::Object
                | Self::Error(_)
                | Self::Collection(_)
                | Self::RegExp
                | Self::Proxy
                | Self::Number
                | Self::Boolean
                | Self::String
                | Self::Function
                | Self::GeneratorFunction
                | Self::AsyncFunction
                | Self::AsyncGeneratorFunction
                | Self::WeakReference(_)
                | Self::Disposable(_)
        ) || matches!(self, Self::Wasm(function) if function.is_constructor())
            || matches!(
                self,
                Self::Embedded {
                    constructor: true,
                    ..
                }
            )
    }

    // These functions can also be entered as property hooks or proxy traps.
    pub(super) fn is_object_intrinsic(self) -> bool {
        use BuiltinFrame::*;
        matches!(
            self,
            Self::Object
                | Self::Number
                | Self::Boolean
                | Self::BigInt
                | Self::Error(_)
                | Self::SharedArrayBuffer
                | Self::WeakReference(_)
                | Self::Disposable(_)
                | Self::IntlLocale
                | Self::IntlService(_)
                | Self::IntlNumberFormat
                | Self::IntlDateTimeFormat
                | Self::IntlCollator
                | Self::TemporalPartial(_)
                | Self::TemporalPlainDate
                | Self::TemporalInstant
                | Self::Temporal(_)
                | Self::Builtin(
                    JsonParse
                        | JsonStringify
                        | RawJson
                        | IsRawJson
                        | WeakMethod(..)
                        | Atomic(_)
                        | Agent(_)
                        | Buffer(_)
                        | WeakReference(_)
                        | Disposable(..)
                        | IsError
                        | CaptureStackTrace
                        | RegExpSplit
                        | StringSplit
                        | RegExpMatchAll
                        | StringMatchAll
                        | RegExpMatch
                        | StringMatch
                        | RegExpSearch
                        | StringSearch
                        | RegExpReplace
                        | StringReplace(_)
                        | StringRaw
                        | RegExpToString
                        | ObjectToString
                        | ObjectValueOf
                        | ObjectToLocaleString
                        | ObjectGetProto
                        | ObjectSetProto
                        | ObjectHasOwnProperty
                        | ObjectPropertyIsEnumerable
                        | ObjectIsPrototypeOf
                        | FunctionToString
                        | ErrorToString
                        | Object(_)
                        | ObjectDefineGetter
                        | ObjectDefineSetter
                        | ObjectFromEntries
                        | ObjectGroupBy
                        | ObjectLookupGetter
                        | ObjectLookupSetter
                        | Reflect(_)
                        | ReflectApply
                        | ReflectConstruct { .. }
                        | Math(_)
                        | IsFinite
                        | IsNaN
                        | ParseInt
                        | ParseFloat
                        | IntlGetCanonicalLocales
                        | IntlCollatorConstruct(_)
                        | IntlCollatorMethod(_)
                        | IntlServiceConstruct(..)
                        | IntlServiceMethod(..)
                        | IntlNumberConstruct(_)
                        | IntlNumberMethod(_)
                        | IntlDateTimeConstruct(_)
                        | IntlDateTimeMethod(_)
                        | IntlLocaleConstruct
                        | IntlLocaleCall
                        | IntlLocaleMethod(_)
                        | TemporalPartial(..)
                        | TemporalPlainDateConstruct(_)
                        | TemporalPlainDateCall
                        | TemporalPlainDateFrom
                        | TemporalPlainDateCompare
                        | TemporalPlainDateMethod(_)
                        | TemporalInstantConstruct
                        | TemporalInstantCall
                        | TemporalInstantFrom
                        | TemporalInstantFromEpochMilliseconds
                        | TemporalInstantFromEpochNanoseconds
                        | TemporalInstantCompare
                        | TemporalInstantMethod(_)
                        | Temporal(_)
                )
        ) || self.dynamic_function_prefix().is_some()
            || matches!(self, Self::Wasm(function) if function.is_accessor())
    }

    // Both bytecode calls and job callbacks arrive here after entering the
    // function's global and running any necessary conversion frame.
    pub(in crate::interpreter) fn invoke(
        self,
        runtime: Runtime<'_>,
        callee: &R,
        receiver: &R,
        args: &[R],
        kind: crate::interpreter::CallKind,
        site: Site<'_>,
    ) -> Result<R, Error> {
        use crate::interpreter::CallKind;
        let construct = kind != CallKind::Call;
        let new_target = construct.then_some(receiver);
        let offset = site.offset;
        match self {
            Self::SharedArrayBuffer => Err(runtime.throw_type_error(
                "calling ArrayBuffer constructor without new is invalid",
                site,
            )),
            Self::ArrayBuffer => runtime.construct_array_buffer(args, construct, site),
            Self::DataView => runtime.construct_data_view(args, construct, site),
            Self::TypedArray(Some(element)) => {
                runtime.construct_typed_array(element, args, construct, site)
            }
            Self::TypedArray(None) => {
                Err(runtime.throw_type_error("Cannot construct TypedArray directly", site))
            }
            Self::IsView if !construct => Ok(Word::from_bool(
                args.first()
                    .is_some_and(|arg| arg.object().is_ok_and(|o| o.is_typed_view())),
            )
            .into()),
            Self::Object => runtime.construct_object(args.first(), offset),
            Self::WeakReference(kind) => Err(runtime.weak_call_error(kind, site)),
            Self::Disposable(asynchronous) => Err(runtime.stack_call_error(asynchronous, site)),
            Self::Iterator => Err(runtime
                .throw_type_error("calling Iterator constructor without new is invalid", site)),
            Self::Collection(kind) => Err(runtime.collection_call_error(kind, site)),
            Self::Proxy => runtime.construct_proxy(args, construct, site),
            Self::ProxyRevocable if construct => {
                Err(runtime.throw_type_error("Proxy.revocable is not a constructor", site))
            }
            Self::ProxyRevocable => runtime.revocable_proxy(args, site),
            Self::FunctionPrototype if !construct => Ok(Word::UNDEFINED.into()),
            Self::RegExp => runtime.construct_regex(args, construct, site),
            Self::Array => runtime.array_construct(args, offset, new_target),
            Self::Number => runtime.construct_number(args, construct, new_target),
            Self::Boolean => runtime.construct_boolean(args, construct, new_target),
            Self::String => runtime.construct_string(args, construct, offset, new_target),
            Self::BigInt if !construct => runtime.construct_bigint(args, site),
            Self::Wasm(function) => {
                // A subclass or `Reflect.construct` with another target makes
                // the cell with the prototype that target names.
                let target = new_target.filter(|target| {
                    target.object().ok().map(ObjectRef::identity)
                        != callee.object().ok().map(ObjectRef::identity)
                });
                let undefined = R::Scalar(Word::UNDEFINED);
                let this = if construct { &undefined } else { receiver };
                if function == WasmFunction::Promised {
                    // The callee keeps what it calls.
                    return runtime.wasm_promise_function(function, callee, args, construct, site);
                }
                runtime.wasm_function(function, this, args, construct, target, site)
            }
            Self::IntlLocale if !construct => Err(runtime
                .throw_type_error("Intl.Locale constructor can't be called without new", site)),
            Self::TemporalPlainDate if !construct => Err(runtime
                .throw_type_error("calling PlainDate constructor without new is invalid", site)),
            Self::TemporalInstant if !construct => Err(runtime
                .throw_type_error("calling Instant constructor without new is invalid", site)),
            Self::Temporal(ctor) if !construct => {
                Err(runtime.throw_type_error(ctor.call_error(), site))
            }
            Self::Date
            | Self::IntlLocale
            | Self::IntlService(_)
            | Self::IntlNumberFormat
            | Self::IntlCollator
            | Self::TemporalPartial(_)
            | Self::TemporalPlainDate
            | Self::IntlDateTimeFormat
            | Self::TemporalInstant
            | Self::Temporal(_)
            | Self::Function
            | Self::GeneratorFunction
            | Self::AsyncFunction
            | Self::AsyncGeneratorFunction
            | Self::Error(_) => Err(runtime.unsupported(site)),
            Self::Builtin(BuiltinFrame::Math(name)) if !construct => {
                Ok(runtime.call_math_scalar(name, args))
            }
            Self::Load
            | Self::CreateGlobalObject
            | Self::CreateRealm
            | Self::Eval
            | Self::EvalScript
            | Self::Builtin(_)
                if !construct =>
            {
                Err(runtime.unsupported(site))
            }
            // The call op yields these before it reaches `invoke`.
            Self::Embedded { .. } => Err(Error::Heap),
            Self::BigInt
            | Self::CreateGlobalObject
            | Self::CreateRealm
            | Self::Builtin(_)
            | Self::IsView
            | Self::Eval
            | Self::EvalScript
            | Self::Load
            | Self::FunctionPrototype => Err(Error::Thrown {
                offset,
                value: runtime.realm().not_constructor(
                    callee,
                    site.text,
                    kind == CallKind::SuperConstruct,
                )?,
            }),
        }
    }
}

impl ObjectRef {
    /// Descriptor kind tag (`3..=11`) when this object is one of the pristine
    /// `String.prototype` builtins specialized by Baseline JIT, or `None`.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn baseline_string_builtin_kind(&self) -> Option<u64> {
        match self.host_constructor()? {
            HostConstructor::Builtin(BuiltinFrame::StringCharCodeAt) => Some(3),
            HostConstructor::Builtin(BuiltinFrame::StringCharAt) => Some(4),
            HostConstructor::Builtin(BuiltinFrame::StringCodePointAt) => Some(5),
            HostConstructor::Builtin(BuiltinFrame::StringStartsWith) => Some(6),
            HostConstructor::Builtin(BuiltinFrame::StringEndsWith) => Some(7),
            HostConstructor::Builtin(BuiltinFrame::StringIncludes) => Some(8),
            HostConstructor::Builtin(BuiltinFrame::StringIndexOf) => Some(9),
            HostConstructor::Builtin(BuiltinFrame::StringSubstring) => Some(10),
            HostConstructor::Builtin(BuiltinFrame::StringSubstr) => Some(11),
            HostConstructor::Builtin(BuiltinFrame::StringConcat(_)) => Some(12),
            _ => None,
        }
    }
}

impl Realm {
    // Materialize deferred conversion failures while the callee's global
    // is still selected. Already thrown script values keep their identity.
    pub(in crate::interpreter) fn builtin_exception(
        self: &Rc<Self>,
        error: Error,
    ) -> Result<R, Error> {
        match error {
            Error::Thrown { value, .. } => Ok(value),
            Error::Property => self.property_error(),
            Error::BigIntType(message) | Error::SymbolType(message) => {
                self.exception("TypeError", R::text(message))
            }
            Error::BigIntRange(message) => self.exception("RangeError", R::text(message)),
            Error::BigIntSyntax(message) => self.exception("SyntaxError", R::text(message)),
            Error::StringOverflow => self.exception("RangeError", R::text("Out of memory")),
            other => Err(other),
        }
    }
}

impl ObjectRef {
    pub(crate) fn install_embedding_conversions(&self) -> Result<(), Error> {
        let realm = &self.0.realm;
        realm
            .install_conversion_methods(&realm.prototypes()?)
            .map_err(|_| Error::Heap)
    }
}
