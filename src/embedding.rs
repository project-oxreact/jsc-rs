// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase, JSContextRef,
// JSValueRef and APICast.h. See embedding/NOTICE for paths and original terms.

//! Linux x86-64 context and evaluation API with persistent script realms.
//!
//! Scripts can return or throw primitives, plain objects, arrays, Errors, Dates,
//! regular expressions, fixed ArrayBuffers and supported typed arrays.
//! The context snapshots string-keyed data properties and their attributes,
//! array lengths and direct prototype links, preserving aliases and data cycles.
//! Each context has its own Error prototype and native error subtypes with
//! non-enumerable name and message defaults. Snapshots verify the prototype
//! chain and data descriptors before reusing these objects. The callable
//! constructor links are checked for identity and omitted from the snapshot.
//! Each graph is limited to 4,096 objects, 16,384 properties and 1,048,576
//! UTF-16 units across keys and string values. Each stored BigInt magnitude
//! counts four units per 64-bit limb, including through a primitive wrapper.
//! Exceeding a limit fails evaluation without publishing a partial graph.
//!
//! Plain objects and arrays created by C, evaluation or JSON support mutable
//! own data properties. Creation flags control writes, enumeration and deletion.
//! A write must fit the limits above across all connected data objects, even
//! through children and custom prototypes. Shared intrinsic prototypes
//! do not merge independent graph budgets. Explicit data references to those
//! objects count as ordinary edges.
//!
//! Reads follow live prototype links. Missing keys yield undefined. Writes
//! respect inherited read-only properties. Deletion only affects own keys.
//! The shared prototypes provide identity, data storage, array length
//! and the legacy __proto__ accessor. Built-in methods, arbitrary accessors,
//! general object coercion and toJSON callbacks are outside this subset.
//! Primitive wrappers expose read-only string length and indices and cannot
//! participate in prototype chains. Frozen data objects retain their state.
//! Snapshots reject partially restricted objects and changes to the shared
//! interpreter prototypes. Context edits are visible to subsequent C calls.
//! Ordinary script objects use worker-owned handles for string-keyed property
//! reads, writes, deletes, membership checks, enumeration and JSON.
//! Specialized objects may still use their initial snapshot. Protect
//! handles that must outlive an explicit collection with JSValueProtect.
//!
//! Each context owns one realm for its whole life, built by its first
//! JSEvaluateScript on a dedicated evaluator thread (at most 256 across the
//! process). Later evaluations in the context see earlier var, function,
//! let, const and class declarations and global writes, as a native context
//! does, and a failed or thrown script leaves what it already bound. Distinct
//! contexts are isolated, including in one group. Callers on any thread are
//! serialized. Promise jobs drain before each evaluation returns. The
//! instruction budget applies to one evaluation and is renewed for the next.
//! The realm has the ECMAScript globals and none of the shell's. Its lifetime
//! allows 8,192 function declarations and 4 MiB of dynamic code across all of
//! its evaluations, and each source is limited to 1,048,576 UTF-16 units. A
//! limit fails that evaluation alone. Evaluation from inside the evaluator
//! thread is refused instead of waiting. Host callbacks execute on the
//! requesting thread while the evaluator is available for nested requests.
//! Nested calls share the outer instruction budget.
//!
//! JSObjectMakeFunctionWithCallback copies the name and stores a C function
//! pointer for the lifetime of its group. JSObjectIsFunction checks the
//! object's own callable state. JSObjectCallAsFunction invokes the callback
//! in the creating context and defaults this to the caller's global. It
//! copies up to 16,384 argument handles and allows 64 nested callbacks per
//! thread. Callbacks may re-enter the API and may run concurrently. They
//! receive a private exception slot even if the caller ignores exceptions.
//! A throw takes precedence over the return. A C null result means undefined.
//! An absent implementation creates a callable object but dispatch fails.
//! Function.prototype and its toString method have per-context identity.
//! The latter uses the original callable name across the group. Other
//! function methods remain limited. Script functions can be called from C
//! in their original context. JS can invoke an installed callback, including
//! one that evaluates scripts or returns or throws a supported live value.
//!
//! JSObjectMakeFunction compiles a live function in the context's realm. Its
//! text and name match native JSC for C callers. A script's toString omits
//! the name when the body spells it or uses eval, to avoid binding it there.
//! Scripts see a JSObjectMakeConstructor object as a function that only
//! `new` accepts. JSObjectCallAsConstructor also
//! constructs script functions and classes, and
//! JSValueIsInstanceOfConstructor covers both kinds. JSValueToStringCopy of a
//! script function runs in its realm.
//!
//! JSClassCreate takes every field of a version-zero definition. Class chains
//! and static tables are limited to 4,096 entries. A class with property
//! callbacks or static values is seen by scripts through a proxy. Its
//! differences from the reference are reproduced by
//! tests/parity2_03/class_gaps.c. JSValueIsObjectOfClass checks the instance's retained
//! class chain within its group, independently of JavaScript prototype edits.
//! Automatic prototypes have a distinct internal class. Property callbacks and
//! C enumeration run from derived to base without holding a group lock.
//! Custom global classes are unsupported.
//!
//! JSObjectMake stores the caller's opaque data pointer for class instances.
//! JSObjectGetPrivate and JSObjectSetPrivate access this slot without a
//! context. The group retires the slot on final release. The caller owns
//! the data and synchronizes its use and lifetime, including across threads.
//! The engine never dereferences or frees the pointer. Automatic prototypes
//! start with a non-null internal token that callers must treat as opaque.
//!
//! Instances and automatic prototypes also have independent private
//! properties. Keys are copied as UTF-16, and values must
//! belong to the receiver's group. C null clears a slot. JavaScript null
//! and undefined are stored values. Private edges count toward graph limits
//! but do not affect public lookup, inheritance, enumeration or JSON.
//! Default objects reject private writes and deletes and return C null on
//! reads. They ignore the initial data argument to JSObjectMake.
//!
//! The four JSObject property operations ending in ForKey accept primitive
//! keys and their C-created wrappers. Strings keep their exact UTF-16 units.
//! Symbols created by JSValueMakeSymbol keep their identity even when boxed.
//! Symbol slots share the graph limits and prototype rules of string slots
//! and are omitted from property name lists and JSON. Script snapshots still
//! reject symbols and symbol keys.
//!
//! Key conversion uses the string hint and the built-in Date, RegExp and
//! typed storage conversions described below. General object and array keys,
//! custom coercion and opaque exception markers as keys are unsupported.
//! Conversion failure reports an opaque exception through the optional slot
//! before accessing the property. Has and Delete return false on failure,
//! Get returns C null and Set leaves the receiver unchanged.
//!
//! BigInts are immutable group-owned values with the runtime's 1,048,576-bit
//! magnitude limit. String construction accepts up to 8 Mi UTF-16 units.
//! Integer conversions use the low bits directly, while JSValueToNumber
//! rounds to binary64. Implicit numeric conversion and JSON serialization
//! of a BigInt fail, including when the BigInt is boxed.
//!
//! JSValueCompare tests loose equality first, then orders unequal operands
//! with the number hint. Two strings compare by UTF-16 code unit. The numeric
//! comparison APIs instead apply ToNumeric to the left operand, preserving
//! BigInts and comparing against the exact C integer or double. Unordered
//! results leave the exception slot untouched. A failed conversion returns
//! the same Undefined relation and reports an opaque exception. Identity
//! comparisons can succeed without conversion. General object and array
//! coercion, user code and coercion of exception markers are unsupported.
//!
//! Dates retain their millisecond time value independently of own properties.
//! JSObjectMakeDate accepts up to 16,383 group values. It handles primitive,
//! boxed primitive and Date arguments without invoking user code. The C API
//! uses a fixed UTC zone by default and the host zone with `system-icu`.
//! Local operations inside scripts still require `system-icu`. Date conversion
//! and JSON recognize built-in behavior without exporting callable methods.
//! A Date with the standard toJSON method produces an ISO string or null.
//!
//! JSObjectMakeError converts a supplied, non-undefined message using the
//! supported string conversions. Symbol messages throw a TypeError. Options
//! can supply an own or inherited cause, including undefined. Both fields
//! are writable, configurable and non-enumerable. As for other constructors,
//! all supplied handles must belong to the group and the count must be
//! below 16,384. Stack and source metadata are outside this subset.
//!
//! JSObjectMakeRegExp accepts up to 16,383 group values and validates the
//! pattern and flags with the integrated matcher, limiting group nesting to
//! 128. RegExp snapshots retain the UTF-16 pattern for cloning, escaped source,
//! canonical flags and non-enumerable lastIndex. Clones start at zero. Both
//! raw and escaped text count toward the graph limit when they differ.
//! Only scripts execute matches. C clients can inspect and update these
//! snapshots without retaining the interpreter realm or its matcher.
//! User-defined conversions and modified built-in getters are unsupported.
//!
//! JSObjectMakeTypedArray supports the eleven element kinds in JSValueRef.h.
//! Whole-buffer views discard any trailing partial element. Explicit offsets
//! must be aligned and the requested element count must fit. Script snapshots
//! copy each fixed buffer once, preserving the identity and offsets of views.
//! Storage is limited to 16 MiB per buffer and 128 MiB per context group,
//! rounded up to eight bytes with at least one word per allocation. A group
//! retains at most 4,096 buffers and views combined. Indexed elements use this
//! byte budget. Enumeration and JSON expansion retain their own limits.
//!
//! Both byte-pointer accessors return a temporary pointer to the buffer base.
//! Add the view byte offset before accessing its elements. Reacquire the
//! pointer after every JSC call. Keep the context and object live and exclude
//! concurrent calls, release and raw access. Never free or resize the storage.
//! Empty buffers have no accessible bytes. There are no typed prototypes
//! or callable methods. String conversion joins at most 65,536 elements.
//!
//! The two WithBytesNoCopy constructors borrow mutable storage. Views alias
//! the exact caller range, including the original base pointer. Keep it
//! initialized and live and synchronize access across all aliases. Without
//! a callback the caller owns storage through group teardown and completion
//! of in-flight calls. Otherwise the last backing release invokes the
//! deallocator once with both original pointers, outside embedding locks.
//! A throwing constructor invokes it before returning. Invalid contexts
//! and the None and ArrayBuffer element tags transfer no ownership.
//! A null base with zero bytes represents a detached ArrayBuffer. Creating
//! a view over it throws TypeError. Null with nonzero length is rejected.
//!
//! Snapshots reject functions, maps, sets, resizable buffers, Float16 views and DataViews,
//! including nested instances, because copying data properties alone
//! would discard their internal state.
//! Sparse arrays charge stored keys and length only. Serialization looks up
//! inherited array elements and limits array and Date prototype probes to
//! 1,048,576 per call. JSON parsing accepts up to 8 Mi UTF-16 units and
//! 16,385 values including duplicates, subject to graph limits.
//! Serialization visits at most 65,536 expanded properties or array slots
//! and emits at most 8 MiB of UTF-8 before conversion to JSStringRef. Both
//! directions allow 512 levels of nesting.
//! Debugger metadata remains unsupported. Syntax checking
//! uses the Rust parser's grammar, which is broader than the compiler's.
//!
//! JSScriptRefPrivate.h scripts own their validated UTF-16 source.
//! The immortal ASCII entry point also copies its input. Keep the buffer
//! immutable and permanent for compatibility with native JSC. Each creation
//! or retain owns one script reference. Keep the creating group live through
//! the final script release. Scripts do not retain the group.
//!
//! Creation parses without running or compiling. Parse failures can return an
//! owned JSStringRef and a line relative to the clamped one-based start line.
//! Common syntax diagnostics follow the pinned build. Other errors use the
//! subset parser's messages. Source URLs and runtime locations are unsupported.
//! Evaluation recompiles the source in the supplied context’s persistent
//! realm. It requires the original group. C null, JS null and undefined
//! select the global object. Other primitive receivers are boxed.
//! A valid parse can still fail at compilation.
//!
//! Contexts in one group exchange value handles, including protected values,
//! mutable graphs and their prototype identities. Each global context has
//! distinct default prototypes. Sharing values does not share script bindings.
//! JSContextGetGlobalObject returns a stable token for the realm global.
//! String-keyed assignments of supported values are visible to scripts in
//! that context. Each context has its own global, including in a shared group.
//!
//! JSObjectGetGlobalContext borrows an object's creating context, including
//! when the object is accessed through a peer. Keep the object and group
//! alive while borrowing. JSGlobalContextRetain acquires independent ownership.
//! Since the group stores published objects until teardown, it also stores
//! their originating realms. A realm alone never keeps a group alive.
//!
//! A null group creates a private group, as does JSGlobalContextCreate.
//! Each create or retain owns one reference. Both JSContextGetGroup and
//! JSContextGetGlobalContext return borrowed handles. Keep a context live
//! while using it and synchronize multi-call operations across threads.
//!
//! Each global context owns its optional UTF-16 name. JSGlobalContextSetName
//! borrows its input and distinguishes an empty string from a null string,
//! which clears the name. JSGlobalContextCopyName returns an owned copy or
//! null when unnamed. Remote inspection is disabled in the pinned Linux
//! build. Both inspectability getters return false and both setters do nothing.
//!
//! A group lives while explicitly retained or while any member context
//! lives. The group tracks allocated cells and immediate words until its
//! final release. Protections are counted group-wide. There is no tracing
//! collector or deferred run loop. Never exchange cells between groups.
//! Identical immediate words issued in two groups are indistinguishable.
//! Use handles from this library only. Group, context and value tokens are
//! never dereferenced. Unknown tokens fail lookup. A null JSValueRef as
//! input means JavaScript null, as in APICast.h.
//! JSStringRef inputs are borrowed for the call. JSValueToStringCopy
//! returns a separately owned JSStringRef.
//! JSObjectCopyPropertyNames snapshots enumerable string keys in property
//! order at each level, starting at the receiver and suppressing duplicates.
//! Name counts and total key lengths must fit the graph limits. The array
//! owns one reference to each name and survives mutation and context release.
//! Retain a borrowed name with JSStringRetain to keep it
//! after the last JSPropertyNameArrayRelease.
//! An uncaught throw returns a null pointer and writes the thrown value to
//! the optional exception slot. For other failures, the context supplies
//! opaque exception markers with object type and no properties.
//! Successful calls leave the caller's exception slot untouched except for
//! JSValueCreateJSONString, which clears it as in the native API.

use crate::compiler::RuntimeValue;
#[cfg(test)]
use crate::interpreter;
#[cfg(test)]
use crate::parser;
use crate::values::{Kind, ValueBits};
use crate::{compiler, number, number_format};
use std::sync::Arc;

mod bigint;
mod context;
mod evaluator;
mod script;
use context::Object;

#[allow(unsafe_code)]
mod ffi;
pub use ffi::*;

#[cfg(test)]
mod tests;

// Match the standalone Rust shell's per-script instruction budget.
const INSTRUCTION_BUDGET: usize = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Syntax,
    Unsupported,
    Binding,
    Execution,
    /// Calls nested past the stack, with nothing to catch the RangeError.
    Overflow,
    /// A script or callback supplied its own exception value.
    Thrown(usize),
}

/// Defer allocating a thrown object until the client requests it.
#[derive(Debug, PartialEq)]
enum Construction {
    Object(usize),
    ThrowTypeError(&'static str),
}

impl From<usize> for Construction {
    fn from(id: usize) -> Self {
        Self::Object(id)
    }
}

/// JSValueRef.h type discriminants.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JSType {
    Undefined = 0,
    Null = 1,
    Boolean = 2,
    Number = 3,
    String = 4,
    Object = 5,
    Symbol = 6,
    BigInt = 7,
}

/// Comparison results from JSValueRef.h. Undefined includes unordered pairs
/// and failures reported through the optional exception slot.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JSRelationCondition {
    Undefined = 0,
    Equal = 1,
    GreaterThan = 2,
    LessThan = 3,
}

#[derive(Clone, Debug)]
enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    BigInt(Arc<crate::bigint::BigInt>),
    String(Arc<[u16]>),
    Symbol(Arc<Option<Box<[u16]>>>),
    Object(Arc<Object>),
    // A sibling context may have a distinct marker for the same failure.
    Exception(usize),
}

impl Value {
    fn scalar(word: ValueBits) -> Option<Self> {
        if !word.is_well_formed() {
            return None;
        }
        match word.kind() {
            Kind::Undefined => Some(Self::Undefined),
            Kind::Null => Some(Self::Null),
            Kind::True | Kind::False => Some(Self::Boolean(word.is_true())),
            Kind::Int32 | Kind::Double => word.as_number().map(Self::Number),
            _ => None,
        }
    }

    fn ty(&self) -> JSType {
        match self {
            Self::Undefined => JSType::Undefined,
            Self::Null => JSType::Null,
            Self::Boolean(_) => JSType::Boolean,
            Self::Number(_) => JSType::Number,
            Self::BigInt(_) => JSType::BigInt,
            Self::String(_) => JSType::String,
            Self::Symbol(_) => JSType::Symbol,
            Self::Object(_) | Self::Exception(_) => JSType::Object,
        }
    }

    fn number(&self) -> Result<f64, Failure> {
        Ok(match self {
            Self::Undefined | Self::Exception(_) => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(b) => f64::from(*b),
            Self::Number(n) => *n,
            Self::String(text) => number::to_number(text),
            Self::Object(object) => object.unbox()?.number()?,
            Self::BigInt(_) | Self::Symbol(_) => return Err(Failure::Unsupported),
        })
    }

    fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(b) => *b,
            Self::BigInt(n) => !n.is_zero(),
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(text) => !text.is_empty(),
            Self::Symbol(_) | Self::Object(_) | Self::Exception(_) => true,
        }
    }

    fn text(&self) -> Result<std::borrow::Cow<'_, [u16]>, Failure> {
        let text = match self {
            Self::Undefined => "undefined",
            Self::Null => "null",
            Self::Boolean(true) => "true",
            Self::Boolean(false) => "false",
            Self::Number(n) => &number_format::to_string(*n),
            Self::BigInt(n) => &n.to_string(),
            Self::String(text) => return Ok(std::borrow::Cow::Borrowed(text)),
            Self::Object(object) => return object.unbox()?.text(),
            Self::Symbol(_) | Self::Exception(_) => return Err(Failure::Unsupported),
        };
        Ok(std::borrow::Cow::Owned(text.encode_utf16().collect()))
    }

    fn strict_equal(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::BigInt(a), Self::BigInt(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Symbol(a), Self::Symbol(b)) => Arc::ptr_eq(a, b),
            (Self::Object(a), Self::Object(b)) => match (a.as_ref(), b.as_ref()) {
                // An overlapping reader can still hold an earlier property snapshot.
                (Object::Data { id: x, .. }, Object::Data { id: y, .. }) => x == y,
                _ => Arc::ptr_eq(a, b),
            },
            (Self::Exception(a), Self::Exception(b)) => a == b,
            _ => false,
        }
    }

    fn equal(&self, other: &Self) -> Result<bool, Failure> {
        use Value::*;
        if self.ty() == other.ty() {
            return Ok(self.strict_equal(other));
        }
        match (self, other) {
            (Null, Undefined) | (Undefined, Null) => Ok(true),
            (Null | Undefined, _) | (_, Null | Undefined) => Ok(false),
            (Object(o), primitive) | (primitive, Object(o)) => o.unbox()?.equal(primitive),
            // General ToPrimitive for objects is outside this API subset.
            (Exception(_), _) | (_, Exception(_)) => Err(Failure::Unsupported),
            (Symbol(_), _) | (_, Symbol(_)) => Ok(false),
            (BigInt(n), v) | (v, BigInt(n)) => bigint::equal(n, v),
            _ => Ok(self.number()? == other.number()?),
        }
    }
}

/// Compile an ordinary script with an explicit virtual module map and no
/// shell globals. The returned script owns its sources. Execution drains the
/// same job queue as [crate::compiler::Script::execute_value] and returns
/// the script completion even if an import is still pending.
pub fn compile_with_modules<K, V>(
    source: &[u16],
    caller: &str,
    sources: &std::collections::HashMap<K, V>,
) -> Result<compiler::Script, crate::modules::Error>
where
    K: Eq + std::hash::Hash + std::borrow::Borrow<str>,
    V: AsRef<str>,
{
    compiler::compile_script_modules(source, caller, sources, false)
}

#[cfg(test)]
fn check_syntax(source: &[u16]) -> Result<(), Failure> {
    parser::parse(source)
        .map(|_| ())
        .map_err(|_| Failure::Syntax)
}

#[cfg(test)]
#[derive(Debug, PartialEq)]
enum Completion {
    Normal(RuntimeValue),
    Thrown(RuntimeValue),
}

/// One independent script in a fresh realm. Production evaluation runs in the
/// context's persistent session; unit tests use this to build snapshot inputs.
#[cfg(test)]
fn evaluate(source: &[u16], budget: usize) -> Result<Completion, Failure> {
    execute(compiler::compile_with_shell(source, false), budget)
}

#[cfg(test)]
fn execute(
    compiled: Result<compiler::Script, compiler::Error>,
    budget: usize,
) -> Result<Completion, Failure> {
    let script = compiled.map_err(|error| match error {
        compiler::Error::Parse(_) => Failure::Syntax,
        compiler::Error::Binding { .. } => Failure::Binding,
        compiler::Error::Unsupported { .. } => Failure::Unsupported,
        compiler::Error::Limit | compiler::Error::Emit(_) => Failure::Execution,
    })?;

    match script.execute_value(budget) {
        Ok(value) => Ok(Completion::Normal(value)),
        Err(interpreter::Error::Thrown { value, .. }) => Ok(Completion::Thrown(value)),
        Err(interpreter::Error::Unsupported { .. } | interpreter::Error::NonScalar) => {
            Err(Failure::Unsupported)
        }
        Err(_) => Err(Failure::Execution),
    }
}
