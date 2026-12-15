// SPDX-License-Identifier: BSD-3-Clause
//! A Rust-owned ordinary object model on top of [`crate::handles::Vm`].
//!
//! [`ObjectSpace`] owns a [`Vm`] whose cells are [`Object`]s and implements the
//! ECMAScript ordinary-object internal methods over them: `[[GetPrototypeOf]]`,
//! `[[SetPrototypeOf]]` with cycle rejection, `[[IsExtensible]]`,
//! `[[PreventExtensions]]`, `[[GetOwnProperty]]`, `[[DefineOwnProperty]]`,
//! `[[HasProperty]]`, `[[Get]]`, `[[Set]]`, `[[Delete]]` and
//! `[[OwnPropertyKeys]]`, plus `for-in` style enumeration. Objects reference
//! each other only through [`Value`] handles, never pointers.
//!
//! Descriptor rules (`ValidateAndApplyPropertyDescriptor`, key ordering) come
//! from [`crate::property`], which carries the WebKit notices for the code it
//! adapts. This module's own code is new and follows the specification and the
//! concepts of `Source/JavaScriptCore/runtime/JSObject.cpp` in the pinned
//! WebKit revision (6468bf53e0a3a1fb364fc0bd894b35dbc50af01b)
//! (`JSObject::putInlineSlow`, `setPrototypeWithCycleCheck`, `deleteProperty`,
//! `preventExtensions`, `defineOwnProperty`, `getPropertyNames`). No WebKit text is
//! copied, so only the repository BSD-3-Clause license applies here.
//!
//! # Arrays
//!
//! [`ObjectSpace::new_array`] makes an array exotic object. Its indexed
//! elements and `length` are stored in a [`crate::array::Array`], so sparse
//! arrays with huge lengths stay cheap, and every internal method treats array
//! indices and `length` as JavaScript arrays do: defining an index at or past
//! the length extends it, shrinking `length` deletes from the top and stops at
//! the first non-configurable element (leaving the length just above it),
//! a non-writable `length` blocks new indices, and `[[OwnPropertyKeys]]` lists
//! indices ascending, then `length`, then other keys. Elements may be accessors.
//! The sparse storage is traced like any other property, so values and accessor
//! functions held only by an array stay alive.
//!
//! # Integrity levels, assignment and enumeration
//!
//! [`ObjectSpace::freeze`], [`ObjectSpace::seal`], [`ObjectSpace::is_frozen`] and
//! [`ObjectSpace::is_sealed`] implement `Object.freeze`, `Object.seal` and the
//! matching tests as `SetIntegrityLevel` and `TestIntegrityLevel` over the
//! object's own keys, so arrays freeze their elements and `length` and accessor
//! properties only lose configurability. [`ObjectSpace::assign`] is
//! `Object.assign`; [`ObjectSpace::enumerable_own_keys`],
//! [`ObjectSpace::enumerable_own_values`] and
//! [`ObjectSpace::enumerable_own_entries`] are `EnumerableOwnProperties`, which
//! re-checks each property just before reading it, so getters may delete or
//! hide the keys that follow. See the `integrity` module for details.
//!
//! # Maps and sets
//!
//! [`ObjectSpace::new_collection`] makes a `Map` or `Set` cell whose entries are
//! stored in an ordered hash table keyed with SameValueZero (see the
//! `collection` module). The entries hold [`Value`]s only and the tracer visits
//! each of them, so a collection keeps exactly what it contains alive and a
//! collection that reaches itself is reclaimed like any other cycle. Strings are
//! cells created by the caller, so the caller derives each [`CollectionKey`]
//! from the string's content. [`ObjectSpace::new_collection_iterator`] makes the
//! iterator `keys`, `values` and `entries` return: a live cursor over the table
//! that traces its collection until it is exhausted.
//!
//! # Callbacks and re-entry
//!
//! Accessors are function objects holding a Rust [`Callback`]. Every internal
//! method copies what it needs out of the heap before calling one, so no heap
//! borrow is held while user code runs and a callback may freely read, write,
//! delete, change prototypes or collect garbage. The values a call needs
//! (callee, `this`, arguments, captures) are rooted for its duration. Anything
//! a method returns is unrooted, as in [`crate::handles`].
//!
//! A callback reports a JavaScript exception with [`ObjectSpace::throw`]; the
//! exception stays pending (and rooted) in the VM until the caller handles it
//! with [`Vm::catch`]. [`ObjectSpace::call`] returns early while one is pending.
//! Callback nesting is limited by [`ObjectSpace::max_call_depth`] and fails with
//! [`ObjError::StackOverflow`] instead of exhausting the Rust stack.
//!
//! # Limits
//!
//! Proxy cells carry traced edges for the interpreter and reject ordinary internal methods.
//! No other exotic objects (typed arrays, arguments), no strings or symbols as
//! values, no realm, no property inline caches, no immutable-prototype
//! objects, and no `__proto__` accessor. Symbol keys are bare [`SymbolId`]s.

mod array_exotic;
#[cfg(feature = "baseline-jit")]
pub(crate) mod array_native;
mod collection;
mod finalization;
mod integrity;
mod private_fields;
pub(crate) mod promise;
mod proxy;
pub(crate) use proxy::{GET_OWN_PROPERTY, OWN_KEYS, Slots};
mod storage;
mod weak;

use crate::array::{ElementAttributes, Error as ArrayError};
use crate::handles::{Thrown, Vm, VmError};
use crate::heap::{Handle, Trace, Tracer};
use crate::inline_cache::{
    ChainSnapshot, Decision, Holder, MonoReceiverHit, PropertyInlineCache, PrototypeGuard,
    ShapeGuard, SlowReason,
};
use crate::property::{DefineError, Descriptor, DescriptorError, Property, PropertyKey, SymbolId};
use crate::shapes::PropertyOffset;
use crate::shapes::{PrototypeId, ShapeGraph, ShapeId};
pub(crate) use array_exotic::{Elements, Slot};
use collection::Collection;
pub use collection::{
    CollectionKey, CollectionKind, IterationKind, IterationStep, MAX_COLLECTION_ENTRIES,
};
use core::fmt;
pub use integrity::IntegrityLevel;
pub(crate) use private_fields::ClassFunction;
use private_fields::PrivateFields;
use std::cell::{Cell as StdCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use storage::PropertyMap;

pub use crate::handles::Value;

/// Result of a guarded Baseline array element read on [`ObjectSpace`].
#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ArrayReadOutcome {
    Hit(Value),
    Hole,
    NotArray,
    Invalidated,
}

/// Pre-flight classification for a guarded array element write on [`ObjectSpace`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArrayWritePlan {
    OverwriteWritable,
    AppendOrFill,
    Miss,
    NotArray,
    Invalidated,
}

/// Why an assignment was refused, in terms of JavaScriptCore's `TypeError`
/// messages for a strict-mode or `Object.assign` write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetRefusal {
    /// "Attempted to assign to readonly property."
    ReadOnly,
    /// "Attempting to define property on object that is not extensible."
    NotExtensible,
    /// "Array length is not writable"
    ArrayLengthNotWritable,
    /// "Unable to delete property." A truncation stopped at a non-configurable element.
    UnableToDelete,
    /// A C class refused a write of a static function which no one has read.
    /// Strict code is not told.
    Silent,
}

/// Default for [`ObjectSpace::max_call_depth`].
pub const DEFAULT_MAX_CALL_DEPTH: usize = 64;

/// Why an object operation failed. A rejected operation that the specification
/// reports as `false` (for example a failed `[[Set]]`) is `Ok(false)`, not an error,
/// except for descriptor definition, whose rejection reason is [`ObjError::Define`].
#[derive(Debug, PartialEq, Eq)]
pub enum ObjError {
    /// The VM refused: stale handle, wrong VM, busy and so on.
    Vm(VmError),
    /// `ValidateAndApplyPropertyDescriptor` rejected the definition.
    Define(DefineError),
    /// A getter or setter in a descriptor was neither undefined nor callable.
    Descriptor(DescriptorError),
    /// An object was required and a scalar was given.
    NotAnObject,
    /// Proxy internal methods need interpreter dispatch.
    UnsupportedProxy,
    /// A writable data property requires descriptor dispatch on a proxy receiver.
    ProxyReceiver,
    /// An exported lexical, of this name, is still in its temporal dead zone.
    UninitializedExport(String),
    /// A callable was required.
    NotCallable,
    /// A script accessor must run on its interpreter's activation stack.
    ScriptAccessor {
        callee: Value,
        receiver: Value,
        argument: Option<Value>,
    },
    /// An array exotic rejection from [`crate::array`]: a `RangeError` for an
    /// invalid length ([`ArrayError::js_name`]), otherwise a refused definition.
    Array(ArrayError),
    /// A `length` value was an object, whose `ToNumber` would run user code
    /// that this model has no `valueOf` or `toString` protocol for.
    ObjectToNumber,
    /// A `TypeError` with JavaScriptCore's message, from an algorithm in
    /// [`ObjectSpace`] that throws on its own (`Object.assign`, `ToObject` of
    /// `null` or `undefined`).
    TypeError(&'static str),
    /// A `ReferenceError` with JavaScriptCore's message, from a static
    /// function which a C class declares without a callback.
    ReferenceError(&'static str),
    /// An exception is pending in the VM; recover it with [`Vm::catch`].
    Thrown(Thrown),
    /// Callbacks nested deeper than [`ObjectSpace::max_call_depth`].
    StackOverflow,
    /// An indexed exotic object could not answer: its storage is gone, or it has more
    /// elements than one enumeration may list.
    IndexedLimit,
}

impl fmt::Display for ObjError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vm(error) => error.fmt(f),
            Self::Define(error) => error.fmt(f),
            Self::Array(error) => error.fmt(f),
            Self::ObjectToNumber => f.write_str("an object cannot be converted to a number"),
            Self::Descriptor(error) => error.fmt(f),
            Self::UninitializedExport(name) => {
                write!(f, "Cannot access '{name}' before initialization.")
            }
            Self::ProxyReceiver => f.write_str("proxy receiver requires VM dispatch"),
            Self::UnsupportedProxy => f.write_str("unsupported Proxy operation"),
            Self::NotAnObject => f.write_str("an object is required"),
            Self::NotCallable => f.write_str("a function is required"),
            Self::ScriptAccessor { .. } => f.write_str("script accessor requires a VM frame"),
            Self::TypeError(message) | Self::ReferenceError(message) => f.write_str(message),
            Self::Thrown(_) => f.write_str("an exception is pending"),
            Self::StackOverflow => f.write_str("callbacks are nested too deeply"),
            Self::IndexedLimit => f.write_str("an indexed exotic object cannot be listed"),
        }
    }
}

impl core::error::Error for ObjError {}

impl ObjError {
    /// Whether this is a refused definition, which `Reflect.defineProperty`
    /// reports as `false`, as opposed to an error that throws.
    #[must_use]
    pub fn is_rejection(&self) -> bool {
        match self {
            Self::Define(_) => true,
            Self::Array(error) => error.js_name() == "TypeError",
            _ => false,
        }
    }
}

impl From<VmError> for ObjError {
    fn from(error: VmError) -> Self {
        Self::Vm(error)
    }
}

impl From<DefineError> for ObjError {
    fn from(error: DefineError) -> Self {
        Self::Define(error)
    }
}

impl From<ArrayError> for ObjError {
    fn from(error: ArrayError) -> Self {
        Self::Array(error)
    }
}

/// The arguments of a native function call.
pub struct Call<'a> {
    /// The function being called.
    pub callee: Value,
    /// The `this` value; any value, including a scalar.
    pub this: Value,
    /// The arguments.
    pub args: &'a [Value],
    /// The values the function was created with. They are kept alive with it.
    pub captures: &'a [Value],
}

/// A native function body. It must not capture [`Value`]s that need to stay
/// alive: pass those as captures to [`ObjectSpace::new_function`] instead.
pub type Callback = Rc<dyn Fn(&ObjectSpace, &Call<'_>) -> Result<Value, ObjError>>;

#[derive(Clone)]
struct Function {
    callback: Callback,
    captures: Vec<Value>,
}

#[derive(Clone, Copy, PartialEq)]
enum FunctionName {
    Unset,
    Pending,
    Reified,
}

/// Reports the values an object keeps alive that its properties do not
/// hold: an embedder whose object stands for data kept elsewhere (the entries
/// of a WebAssembly table, which the executor stores as numbers) gives the
/// collector those values through this, so they live exactly as long as the
/// object does, and cycles through them are collected like any other. It runs
/// while the collector is marking, so it must only read.
pub type EdgeSource = Rc<dyn Fn(&mut dyn FnMut(Value))>;

/// The elements of indexed exotic objects (typed arrays), which live outside the object
/// space but take part in its prototype chain walks: `[[Get]]`, `[[HasProperty]]`, `[[Set]]`,
/// `[[GetOwnProperty]]` and `for-in` ask this about every cell marked with
/// [`ObjectSpace::mark_indexed`] before they look at its ordinary properties.
pub trait IndexedElements {
    /// How `object` answers a canonical numeric `key`. `None` if the key is not one, so the
    /// ordinary property rules apply. `Some(None)` if no element has that key, which ends the
    /// walk: such a key is never looked up on a prototype. `Some(Some(value))` for the element.
    fn element(&self, object: Value, key: &PropertyKey) -> Result<Option<Option<Value>>, ObjError>;

    /// Store `value` in the element `key` names. The caller has found that it exists.
    fn store(&self, object: Value, key: &PropertyKey, value: Value) -> Result<(), ObjError>;

    /// The keys of the elements, in ascending order, or [`ObjError::IndexedLimit`] if there
    /// are more than `limit`.
    fn indices(&self, object: Value, limit: usize) -> Result<Vec<PropertyKey>, ObjError>;
}

/// The most elements of one prototype that a `for-in` loop lists.
pub const MAX_INDEXED_KEYS: usize = 1 << 16;

/// Whether `key` could be a canonical numeric string, which is cheap to rule out.
pub(crate) fn may_be_numeric(key: &PropertyKey) -> bool {
    key.as_string()
        .and_then(|units| units.first())
        .is_some_and(|&unit| matches!(unit, 0x30..=0x39 | 0x2D | 0x49 | 0x4E))
}

/// The payload of every cell in an [`ObjectSpace`]: an ordinary object that may
/// also be callable. Obtain and inspect objects through [`ObjectSpace`].
pub struct Object {
    proto: Option<Handle>,
    shape: ShapeId,
    extensible: bool,
    // Set when a non-array object ever defines an own canonical array index.
    // Guarded array fast paths consult this flag when walking prototypes.
    has_indexed_props: bool,
    // The VM installs a placeholder for an anonymous class's name. A
    // computed key can replace it only until script observes that slot.
    function_name: StdCell<FunctionName>,
    module_namespace: bool,
    // The cell is an indexed exotic object whose elements an [`IndexedElements`] answers for.
    indexed: bool,
    props: PropertyMap,
    // Private names never enter the property map. Allocate storage only
    // on receivers that actually acquire a private field.
    private_fields: Option<Box<PrivateFields>>,
    proxy: Option<Box<proxy::State>>,
    pub(crate) promise: Option<Box<promise::Slot>>,
    function: Option<Function>,
    /// Present for array exotic objects: indexed elements and `length`.
    array: Option<Elements>,
    /// Present for `Map` and `Set` objects: their entries.
    collection: Option<Box<Collection>>,
    /// Values the object keeps alive besides its properties, if the embedder
    /// gave it a source.
    edge_source: Option<EdgeSource>,
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Object")
            .field("proto", &self.proto)
            .field("extensible", &self.extensible)
            .field("callable", &self.function.is_some())
            .field("array", &self.array.is_some())
            .field("collection", &self.collection.as_ref().map(|c| c.kind()))
            .finish_non_exhaustive()
    }
}

impl Object {
    pub(crate) fn visit_symbol_keys(&self, mut visit: impl FnMut(SymbolId)) {
        for (key, _) in self.props.iter() {
            if let Some(symbol) = key.as_symbol() {
                visit(symbol);
            }
        }
    }

    fn observe_key(&self, key: &PropertyKey) {
        if self.function_name.get() == FunctionName::Pending
            && key
                .as_string()
                .is_some_and(|s| s.iter().copied().eq("name".encode_utf16()))
        {
            self.function_name.set(FunctionName::Reified);
        }
    }

    /// Strong edges used both by the tracing heap and when determining
    /// which suspended lexical environments remain reachable from scripts.
    pub(crate) fn visit_values(&self, visit: &mut impl FnMut(Value)) {
        if let Some(proto) = self.proto {
            visit(Value::Cell(proto));
        }
        if let Some(slot) = &self.promise {
            slot.visit(visit);
        }
        if let Some(fields) = &self.private_fields {
            fields.visit_values(visit);
        }
        if let Some(state) = &self.proxy {
            state.trace(visit);
        }
        for (_, property) in self.props.iter() {
            match property {
                Property::Data { value, .. } => visit(*value),
                Property::Accessor { get, set, .. } => {
                    visit(*get);
                    visit(*set);
                }
            }
        }
        if let Some(elements) = &self.array {
            for (_, slot) in elements.iter() {
                match slot {
                    Slot::Data(value) => visit(*value),
                    Slot::Accessor { get, set } => {
                        visit(*get);
                        visit(*set);
                    }
                }
            }
        }
        if let Some(function) = &self.function {
            for capture in &function.captures {
                visit(*capture);
            }
        }
        if let Some(collection) = &self.collection {
            collection.visit_values(visit);
        }
        if let Some(source) = &self.edge_source {
            source(&mut |value| visit(value));
        }
    }
}

impl Trace for Object {
    // Edge sources may change what they visit, but do not own any of the
    // storage charged below. All capacity changes pass through Vm::write.
    const TRACKED_COST: bool = true;

    // Prototype and shape transitions, property/accessor and symbol keys,
    // indexed/bulk writes, baseline cache hits, private slots, proxy slots,
    // promise queues, iterator cursors and weak registrations all mutate
    // through Vm::write. Captures are fixed at allocation. Reifying a name
    // through Cell only changes a flag. Map storage is shared with readers
    // but only the collection owner writes it (see collection.rs).
    //
    // Capability executors can publish resolver values through a shared
    // Cell. EdgeSource may read external mutable slots (Wasm, disposables,
    // iterator helpers). Those owners need a fresh scan on *every* Eden.
    fn can_skip_eden(&self) -> bool {
        self.edge_source.is_none()
            && !matches!(
                self.promise.as_deref(),
                Some(promise::Slot::Function(
                    promise::Function::CapabilityExecutor(_)
                ))
            )
    }

    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        self.visit_values(&mut |value| value.trace(tracer));
        // A symbol key keeps the symbol's cell, and so its description, alive
        // for as long as the object has the property.
        self.visit_symbol_keys(|symbol| {
            if let Some((index, generation)) = symbol.cell() {
                tracer.visit_slot(index, generation);
            }
        });
        self.visit_ephemerons(|key, value| tracer.ephemeron(key, value));
    }

    fn needs_prune(&self) -> bool {
        self.collection.is_some()
    }

    fn prune(&mut self, live: &crate::heap::Liveness<'_>) {
        match self.collection.as_deref_mut() {
            Some(Collection::Registry(registry)) => registry.prune(live),
            Some(Collection::Weak(table)) => table.entries.retain(|key, _| live.is_live(*key)),
            Some(Collection::WeakRef(slot)) if slot.is_some_and(|h| !live.is_live(h)) => {
                *slot = None;
                live.record_weak_ref_cleared();
            }
            _ => {}
        }
    }

    fn cost(&self) -> usize {
        // Charge owned slot storage, including spare capacity. Inline
        // array headers are already in Object. Shared primitive storage,
        // opaque callbacks and external VM side tables are excluded.
        size_of::<Self>()
            + self.props.estimated_size()
            + self
                .array
                .as_ref()
                .map_or(0, |a| a.estimated_size() - size_of::<Elements>())
            + self
                .function
                .as_ref()
                .map_or(0, |f| f.captures.capacity() * size_of::<Value>())
            + self
                .private_fields
                .as_deref()
                .map_or(0, PrivateFields::estimated_size)
            + self.proxy.as_ref().map_or(0, |_| size_of::<proxy::State>())
            + self
                .promise
                .as_deref()
                .map_or(0, promise::Slot::estimated_size)
            + self.collection.as_ref().map_or(0, |c| c.estimated_size())
    }
}

/// ECMAScript SameValue over [`Value`]s: numbers compare by value with `NaN`
/// equal to itself and `+0` different from `-0`; cells compare by identity.
#[must_use]
pub fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Cell(x), Value::Cell(y)) => x == y,
        (Value::Scalar(x), Value::Scalar(y)) => match (x.as_number(), y.as_number()) {
            (Some(x), Some(y)) => (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
            _ => x == y,
        },
        _ => false,
    }
}

/// A VM of ordinary objects.
pub struct ObjectSpace {
    vm: Vm<Object>,
    shapes: RefCell<ShapeGraph>,
    next_symbol: StdCell<u64>,
    has_proxies: StdCell<bool>,
    has_namespaces: StdCell<bool>,
    has_indexed: StdCell<bool>,
    elements: RefCell<Option<Rc<dyn IndexedElements>>>,
    live_bindings: RefCell<Option<Rc<LiveBindings>>>,
    max_call_depth: usize,
}

/// The property of a module binding cell that says its value is read through
/// the hook of [`ObjectSpace::set_live_bindings`]: the mutable global of an
/// imported WebAssembly module, which a namespace shows as its current value.
pub(crate) const LIVE_BINDING: &str = "live";

/// Answers the current value behind the value a live binding cell holds.
type LiveBindings = dyn Fn(Value) -> Option<Value>;

const fn prototype_id(handle: Handle) -> PrototypeId {
    PrototypeId::new(((handle.generation() as u64) << 32) | (handle.index() as u64))
}

impl Default for ObjectSpace {
    fn default() -> Self {
        Self::new()
    }
}

impl Object {
    /// Whether the slot a guarded case names is this object's whole answer.
    /// The shape and its token pin the key to the offset. A proxy traps every
    /// access and a module namespace reads a binding, whatever their shape.
    fn admits(&self, hit: MonoReceiverHit, shapes: &ShapeGraph) -> bool {
        self.shape == hit.guard.shape()
            && self.proxy.is_none()
            && !self.module_namespace
            && hit.guard.is_valid(shapes)
    }
}

/// Reusable vectors for one interpreter cache session. Clearing and refilling
/// them does not allocate once the longest seen chain fits.
#[derive(Default)]
pub(crate) struct PropertyCacheScratch {
    #[cfg(feature = "baseline-jit")]
    dependencies: Option<Rc<crate::baseline::weak::Dependencies>>,
    handles: Vec<Handle>,
    shapes: Vec<crate::shapes::ShapeId>,
    guards: Vec<PrototypeGuard>,
}

#[cfg(feature = "baseline-jit")]
impl PropertyCacheScratch {
    /// Who records the prototypes of the next decision. `None` afterwards, so
    /// a retained scratch keeps no dependency list alive.
    pub(crate) fn set_dependencies(
        &mut self,
        roots: Option<Rc<crate::baseline::weak::Dependencies>>,
    ) {
        self.dependencies = roots;
    }
}

impl ObjectSpace {
    /// An empty space with [`DEFAULT_MAX_CALL_DEPTH`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_max_call_depth(DEFAULT_MAX_CALL_DEPTH)
    }

    /// An empty space whose nested callbacks are limited to `depth`.
    #[must_use]
    pub fn with_max_call_depth(depth: usize) -> Self {
        Self {
            vm: Vm::new(),
            shapes: RefCell::new(ShapeGraph::new()),
            next_symbol: StdCell::new(0),
            has_proxies: StdCell::new(false),
            has_namespaces: StdCell::new(false),
            has_indexed: StdCell::new(false),
            elements: RefCell::new(None),
            live_bindings: RefCell::new(None),
            max_call_depth: depth,
        }
    }

    /// The underlying VM: use it for scopes, [`crate::handles::Strong`],
    /// [`crate::handles::Weak`], protect counts and explicit collection.
    #[must_use]
    pub const fn vm(&self) -> &Vm<Object> {
        &self.vm
    }

    /// The nesting limit for callbacks.
    #[must_use]
    pub const fn max_call_depth(&self) -> usize {
        self.max_call_depth
    }

    /// A fresh symbol identity for use as a property key.
    pub fn new_symbol(&self) -> SymbolId {
        let id = self.next_symbol.get();
        self.next_symbol.set(id + 1);
        SymbolId::new(id)
    }

    /// Records a pending exception and returns the error that unwinds with it.
    pub fn throw(&self, value: Value) -> ObjError {
        match self.vm.throw(value) {
            Ok(thrown) => ObjError::Thrown(thrown),
            Err(error) => ObjError::Vm(error),
        }
    }

    fn object(&self, value: Value) -> Result<Handle, ObjError> {
        let handle = value.handle().ok_or(ObjError::NotAnObject)?;
        if self.proxy_slots(value)?.is_some() {
            return Err(ObjError::UnsupportedProxy);
        }
        Ok(handle)
    }

    /// Allocates an ordinary object whose prototype is `proto` (`None` for null).
    /// The result is unrooted.
    pub fn new_object(&self, proto: Option<Value>) -> Result<Value, ObjError> {
        self.alloc(proto, None, None)
    }

    /// Converts an object's shape to a cacheable dictionary in place so adding
    /// many properties to a singleton prototype or global avoids O(N^2)
    /// intermediate transition shapes while preserving inline-cache guards.
    pub(crate) fn make_cacheable_dictionary(&self, object: Value) -> Result<(), ObjError> {
        self.vm.write(object, |o| {
            let mut shapes = self.shapes.borrow_mut();
            if let Ok(dict) = shapes.make_cacheable_dictionary(o.shape) {
                o.shape = dict;
            }
        })?;
        Ok(())
    }

    /// Returns the root [`ShapeId`] for a live prototype value.
    pub(crate) fn root_shape(&self, proto: Option<Value>) -> Result<ShapeId, ObjError> {
        let handle = proto
            .map(|value| value.handle().ok_or(ObjError::NotAnObject))
            .transpose()?;
        Ok(self.shapes.borrow_mut().root(handle.map(prototype_id)))
    }

    /// Allocates a protected ordinary object using a pre-resolved live prototype
    /// and its cached root [`ShapeId`] in a single VM borrow.
    pub(crate) fn new_object_protected_with_shape(
        &self,
        proto: Value,
        shape: ShapeId,
    ) -> Result<Value, ObjError> {
        let handle = proto.handle().ok_or(ObjError::NotAnObject)?;
        Ok(self.vm.alloc_protected(Object {
            proto: Some(handle),
            shape,
            extensible: true,
            has_indexed_props: false,
            function_name: StdCell::new(FunctionName::Unset),
            module_namespace: false,
            indexed: false,
            props: PropertyMap::default(),
            private_fields: None,
            proxy: None,
            promise: None,
            function: None,
            array: None,
            collection: None,
            edge_source: None,
        })?)
    }

    /// Allocates a protected array exotic object using a pre-resolved live
    /// prototype and its cached root [`ShapeId`] in a single VM borrow.
    pub(crate) fn new_array_protected_with_shape(
        &self,
        proto: Value,
        shape: ShapeId,
        length: u32,
    ) -> Result<Value, ObjError> {
        let handle = proto.handle().ok_or(ObjError::NotAnObject)?;
        let elements = Elements::with_length(u64::from(length))?;
        Ok(self.vm.alloc_protected(Object {
            proto: Some(handle),
            shape,
            extensible: true,
            has_indexed_props: false,
            function_name: StdCell::new(FunctionName::Unset),
            module_namespace: false,
            indexed: false,
            props: PropertyMap::default(),
            private_fields: None,
            proxy: None,
            promise: None,
            function: None,
            array: Some(elements),
            collection: None,
            edge_source: None,
        })?)
    }

    /// Allocates an array exotic object of `length` holes whose prototype is
    /// `proto` (normally `Array.prototype`, which the caller owns). Its own
    /// `length` is writable, non-enumerable and non-configurable.
    pub fn new_array(&self, proto: Option<Value>, length: u32) -> Result<Value, ObjError> {
        self.alloc(proto, None, Some(Elements::with_length(u64::from(length))?))
    }

    /// Allocates a dense array exotic object of `length` holes. The dense
    /// prefix is allocated up front so a result that is about to be filled
    /// charges its storage to the tracing heap immediately.
    pub fn new_array_dense(&self, proto: Option<Value>, length: u32) -> Result<Value, ObjError> {
        self.alloc(
            proto,
            None,
            Some(Elements::with_length_dense(u64::from(length))?),
        )
    }

    pub(crate) fn array_own_indices(&self, object: Value) -> Result<Option<Vec<u32>>, ObjError> {
        Ok(self.vm.read(object, |object| {
            object
                .array
                .as_ref()
                .map(|array| array.iter().map(|(index, _)| index).collect())
        })?)
    }

    pub(crate) fn array_has_only_data(&self, object: Value) -> Result<bool, ObjError> {
        Ok(self.vm.read(object, |object| {
            object.array.as_ref().is_some_and(|elements| {
                elements
                    .iter()
                    .all(|(_, slot)| matches!(slot, Slot::Data(_)))
            })
        })?)
    }

    /// Whether every element is a data property with the default attributes: writable,
    /// enumerable and configurable, so that a store or a deletion of any of them succeeds.
    pub(crate) fn array_has_default_data(&self, object: Value) -> Result<bool, ObjError> {
        Ok(self.vm.read(object, |object| {
            object.array.as_ref().is_some_and(|elements| {
                elements.iter().all(|(index, slot)| {
                    matches!(slot, Slot::Data(_))
                        && elements.attributes(u64::from(index))
                            == Some(crate::array::ElementAttributes::all())
                })
            })
        })?)
    }

    pub(crate) fn array_present_count(&self, object: Value) -> Result<Option<usize>, ObjError> {
        Ok(self.vm.read(object, |object| {
            object.array.as_ref().map(|array| array.iter().count())
        })?)
    }

    /// Appends a source array's data elements at `offset` in `target` as
    /// default writable/enumerable/configurable properties.
    ///
    /// Returns `false` when the source is not an array or contains accessor
    /// elements; the caller then uses the ordinary getter-aware path. Holes in
    /// the source stay holes in the target.
    pub(crate) fn array_append_data_to(
        &self,
        source: Value,
        target: Value,
        offset: u32,
    ) -> Result<bool, ObjError> {
        let Some(source_elements) = self.vm.read(source, |object| object.array.clone())? else {
            return Ok(false);
        };
        if source_elements
            .iter()
            .any(|(_, slot)| !matches!(slot, Slot::Data(_)))
        {
            return Ok(false);
        }
        self.vm.write(target, |object| -> Result<(), ObjError> {
            let target_elements = object.array.as_mut().ok_or(ObjError::NotAnObject)?;
            let offset = u64::from(offset);
            for (index, slot) in source_elements.iter() {
                if let Slot::Data(value) = slot {
                    target_elements.store_element(
                        offset + u64::from(index),
                        Slot::Data(*value),
                        ElementAttributes::all(),
                    )?;
                }
            }
            Ok(())
        })??;
        Ok(true)
    }

    /// The length of an array exotic object, or `None` for any other object.
    pub fn array_length(&self, object: Value) -> Result<Option<u32>, ObjError> {
        self.object(object)?;
        Ok(self
            .vm
            .read(object, |o| o.array.as_ref().map(Elements::length))?)
    }

    /// Allocates a callable object. `captures` are traced with the function.
    pub fn new_function(
        &self,
        callback: Callback,
        captures: Vec<Value>,
    ) -> Result<Value, ObjError> {
        self.alloc(None, Some(Function { callback, captures }), None)
    }

    /// Allocates a callable object directly with its prototype, avoiding a
    /// follow-up `set_prototype_of` shape transition.
    pub(crate) fn new_function_with_proto(
        &self,
        proto: Option<Value>,
        callback: Callback,
        captures: Vec<Value>,
    ) -> Result<Value, ObjError> {
        self.alloc(proto, Some(Function { callback, captures }), None)
    }

    fn alloc(
        &self,
        proto: Option<Value>,
        function: Option<Function>,
        array: Option<Elements>,
    ) -> Result<Value, ObjError> {
        // A proxy is a valid prototype; ordinary code that walks the chain
        // still dispatches its internal methods through the interpreter.
        let proto = proto
            .map(|value| {
                let handle = value.handle().ok_or(ObjError::NotAnObject)?;
                self.require_live(value)?;
                Ok::<Handle, ObjError>(handle)
            })
            .transpose()?;
        if let Some(function) = &function {
            for capture in &function.captures {
                self.require_live(*capture)?;
            }
        }
        let shape = self.shapes.borrow_mut().root(proto.map(prototype_id));
        Ok(self.vm.alloc(Object {
            proto,
            shape,
            extensible: true,
            has_indexed_props: false,
            function_name: StdCell::new(FunctionName::Unset),
            module_namespace: false,
            indexed: false,
            props: PropertyMap::default(),
            private_fields: None,
            proxy: None,
            promise: None,
            function,
            array,
            collection: None,
            edge_source: None,
        })?)
    }

    fn require_live(&self, value: Value) -> Result<(), ObjError> {
        if self.vm.is_live(value)? {
            Ok(())
        } else {
            Err(ObjError::Vm(VmError::Stale))
        }
    }

    /// Whether `value` is a live function object.
    pub fn is_callable(&self, value: Value) -> Result<bool, ObjError> {
        match value {
            Value::Scalar(_) => Ok(false),
            Value::Cell(_) => Ok(self.vm.read(value, |o| o.function.is_some())?),
        }
    }

    // Runs `f` one callback level deeper. Returns early while an exception is
    // pending, and fails instead of nesting past the limit.
    fn nested<R>(&self, f: impl FnOnce() -> Result<R, ObjError>) -> Result<R, ObjError> {
        if self.vm.depth() >= self.max_call_depth {
            return Err(ObjError::StackOverflow);
        }
        let mut outcome = None;
        match self.vm.call(|_| {
            outcome = Some(f());
            Ok(())
        }) {
            Ok(()) => outcome.unwrap_or(Err(ObjError::StackOverflow)),
            Err(thrown) => Err(ObjError::Thrown(thrown)),
        }
    }

    /// Calls a function object. The callee, `this`, arguments and captures are
    /// rooted while the callback runs, and no heap borrow is held.
    pub fn call(&self, callee: Value, this: Value, args: &[Value]) -> Result<Value, ObjError> {
        self.nested(|| {
            if !callee.is_cell() {
                return Err(ObjError::NotCallable);
            }
            self.require_live(callee)?;
            let Some(function) = self.vm.read(callee, |o| o.function.clone())? else {
                return Err(ObjError::NotCallable);
            };
            let scope = self.vm.scope()?;
            for value in [callee, this].iter().chain(args).chain(&function.captures) {
                scope.root(*value)?;
            }
            (function.callback)(
                self,
                &Call {
                    callee,
                    this,
                    args,
                    captures: &function.captures,
                },
            )
        })
    }

    /// Runs an accessor callback. A script function is a live cell without a
    /// native body here, so hand it back to the interpreter, which owns the
    /// callback table, as the accessor placeholder does.
    pub(crate) fn call_accessor(
        &self,
        callee: Value,
        receiver: Value,
        args: &[Value],
    ) -> Result<Value, ObjError> {
        // A native body runs here, including one that refuses the access. A
        // built-in the interpreter dispatches itself only holds a place with
        // a body which answers `NotCallable`, so hand that back too.
        if self.is_callable(callee)? {
            match self.call(callee, receiver, args) {
                Err(ObjError::NotCallable) => {}
                result => return result,
            }
        }
        // A live cell without a native body is a script callback.
        if callee.is_cell() {
            return Err(ObjError::ScriptAccessor {
                callee,
                receiver,
                argument: args.first().copied(),
            });
        }
        Err(ObjError::NotCallable)
    }

    fn own(&self, object: Handle, key: &PropertyKey) -> Result<Option<Property<Value>>, ObjError> {
        let (namespace, mut own) = self.vm.read(Value::Cell(object), |o| {
            o.observe_key(key);
            (o.module_namespace, o.get_own(key))
        })?;
        // The ordinary property map traces the private cells. Expose only
        // the current value, never the cell, even to descriptor consumers.
        if namespace
            && key.as_string().is_some()
            && let Some(Property::Data { value, .. }) = &mut own
        {
            let (binding, live) = self.vm.read(*value, |cell| {
                (
                    cell.get_own(&"value".into()),
                    cell.get_own(&LIVE_BINDING.into()).is_some(),
                )
            })?;
            let Some(Property::Data { value: binding, .. }) = binding else {
                let name = key
                    .as_string()
                    .map(String::from_utf16_lossy)
                    .unwrap_or_default();
                return Err(ObjError::UninitializedExport(name));
            };
            let hook = self.live_bindings.borrow().clone().filter(|_| live);
            *value = hook.and_then(|hook| hook(binding)).unwrap_or(binding);
        }
        Ok(own)
    }

    /// Makes `elements` answer for the cells marked with [`ObjectSpace::mark_indexed`].
    pub fn install_indexed_elements(&self, elements: Rc<dyn IndexedElements>) {
        *self.elements.borrow_mut() = Some(elements);
    }

    /// Whether elements have been installed, which a caller installing them once can ask.
    #[must_use]
    pub fn has_indexed_elements(&self) -> bool {
        self.elements.borrow().is_some()
    }

    /// How a namespace reads a binding marked with [`LIVE_BINDING`].
    pub(crate) fn set_live_bindings(&self, read: Box<LiveBindings>) {
        *self.live_bindings.borrow_mut() = Some(Rc::from(read));
    }

    /// Marks `object` as an indexed exotic object.
    pub fn mark_indexed(&self, object: Value) -> Result<(), ObjError> {
        self.object(object)?;
        self.vm.write(object, |o| o.indexed = true)?;
        self.has_indexed.set(true);
        Ok(())
    }

    fn is_indexed(&self, object: Handle) -> Result<bool, ObjError> {
        Ok(self.has_indexed.get() && self.vm.read(Value::Cell(object), |o| o.indexed)?)
    }

    /// The elements, if `object` is an indexed exotic object and `key` may name one.
    fn indexed_for(
        &self,
        object: Handle,
        key: &PropertyKey,
    ) -> Result<Option<Rc<dyn IndexedElements>>, ObjError> {
        if !may_be_numeric(key) || !self.is_indexed(object)? {
            return Ok(None);
        }
        Ok(self.elements.borrow().clone())
    }

    /// The own property of one step of a prototype chain walk, and whether the walk ends
    /// there: an indexed exotic object answers a canonical numeric key itself, element or not.
    fn own_step(
        &self,
        object: Handle,
        key: &PropertyKey,
    ) -> Result<(Option<Property<Value>>, bool), ObjError> {
        if let Some(elements) = self.indexed_for(object, key)?
            && let Some(answer) = elements.element(Value::Cell(object), key)?
        {
            let element = answer.map(|value| Property::Data {
                value,
                writable: true,
                enumerable: true,
                configurable: true,
            });
            return Ok((element, true));
        }
        Ok((self.own(object, key)?, false))
    }

    pub(crate) fn finish_module_namespace(&self, object: Value) -> Result<(), ObjError> {
        self.has_namespaces.set(true);
        self.vm.write(object, |o| {
            o.extensible = false;
            o.module_namespace = true;
        })?;
        Ok(())
    }

    pub(crate) fn is_module_namespace(&self, object: Value) -> Result<bool, ObjError> {
        Ok(self.has_namespaces.get() && self.vm.read(object, |o| o.module_namespace)?)
    }

    fn proto_of(&self, object: Handle) -> Result<Option<Handle>, ObjError> {
        Ok(self.vm.read(Value::Cell(object), |o| o.proto)?)
    }

    /// `[[GetPrototypeOf]]`: the prototype, or `None` for null.
    pub fn get_prototype_of(&self, object: Value) -> Result<Option<Value>, ObjError> {
        let handle = self.object(object)?;
        Ok(self.proto_of(handle)?.map(Value::Cell))
    }

    /// `[[SetPrototypeOf]]`. Returns `false` if the object is not extensible and
    /// the prototype would change, or if the change would make a prototype cycle.
    pub fn set_prototype_of(&self, object: Value, proto: Option<Value>) -> Result<bool, ObjError> {
        let handle = self.object(object)?;
        // A proxy is a valid prototype. Its cell has no prototype of its own,
        // so the cycle walk ends there, as the specification's does.
        let proto = proto
            .map(|value| match value.handle() {
                Some(cell) if self.proxy_slots(value)?.is_some() => Ok(cell),
                _ => self.object(value),
            })
            .transpose()?;
        if let Some(proto) = proto {
            self.require_live(Value::Cell(proto))?;
        }
        let (current, extensible) = self.vm.read(object, |o| (o.proto, o.extensible))?;
        if current == proto {
            return Ok(true);
        }
        if !extensible {
            return Ok(false);
        }
        // Reject a cycle: walk up from the new prototype looking for `object`.
        let mut cursor = proto;
        while let Some(step) = cursor {
            if step == handle {
                return Ok(false);
            }
            cursor = self.proto_of(step)?;
        }
        self.vm.write(object, |o| {
            let mut shapes = self.shapes.borrow_mut();
            if let Ok(transition) = shapes.change_prototype(o.shape, proto.map(prototype_id)) {
                o.shape = transition.shape;
            }
            o.proto = proto;
        })?;
        Ok(true)
    }

    /// `[[IsExtensible]]`.
    pub fn is_extensible(&self, object: Value) -> Result<bool, ObjError> {
        self.object(object)?;
        Ok(self.vm.read(object, |o| o.extensible)?)
    }

    /// `[[PreventExtensions]]`. Always succeeds for ordinary objects.
    pub fn prevent_extensions(&self, object: Value) -> Result<bool, ObjError> {
        self.object(object)?;
        self.vm.write(object, |o| o.extensible = false)?;
        Ok(true)
    }

    /// Makes `object` keep alive what `source` reports, for as long as it
    /// lives (see [`EdgeSource`]). Replaces an earlier source.
    pub fn set_edge_source(&self, object: Value, source: EdgeSource) -> Result<(), ObjError> {
        self.object(object)?;
        self.vm.write(object, |o| o.edge_source = Some(source))?;
        Ok(())
    }

    /// Give a lazily installed property its observable insertion order
    /// without losing the descriptor or exposing a delete and redefine.
    pub(crate) fn materialize_key(&self, object: Value, key: &PropertyKey) -> Result<(), ObjError> {
        self.vm.write(object, |o| o.props.materialize(key))?;
        Ok(())
    }

    /// `[[GetOwnProperty]]`.
    pub fn get_own_property(
        &self,
        object: Value,
        key: &PropertyKey,
    ) -> Result<Option<Property<Value>>, ObjError> {
        let handle = self.object(object)?;
        let mut found = self.own_step(handle, key)?.0;
        // A C class describes its static functions as not enumerable.
        if let Some(Property::Data { enumerable, .. } | Property::Accessor { enumerable, .. }) =
            &mut found
            && *enumerable
            && self.vm.read(object, |o| o.class_function(key).is_some())?
        {
            *enumerable = false;
        }
        Ok(found)
    }

    /// Whether `Object.keys` and `for-in` list the own property at `key`.
    pub(crate) fn lists_own_property(
        &self,
        object: Value,
        key: &PropertyKey,
    ) -> Result<bool, ObjError> {
        if self.vm.read(object, |o| o.class_function(key).is_some())? {
            return Ok(self.vm.read(object, |o| o.lists(key))?);
        }
        Ok(self
            .get_own_property(object, key)?
            .is_some_and(|property| property.enumerable()))
    }

    // JSFunction::setFunctionName preserves a name reified by an earlier
    // read, definition, deletion or key enumeration during class evaluation.
    pub(crate) fn set_function_name(&self, object: Value, value: Value) -> Result<(), ObjError> {
        self.object(object)?;
        self.require_live(value)?;
        self.vm.write(object, |o| {
            let state = match o.function_name.get() {
                FunctionName::Unset => FunctionName::Pending,
                FunctionName::Pending => FunctionName::Reified,
                FunctionName::Reified => return Ok(()),
            };
            let descriptor = Descriptor::data(Some(value), Some(false), Some(false), Some(true));
            let mut shapes = self.shapes.borrow_mut();
            o.define_own(&"name".into(), &descriptor, &mut shapes)?;
            o.function_name.set(state);
            Ok(())
        })?
    }

    /// `[[DefineOwnProperty]]`. A rejected definition is [`ObjError::Define`]
    /// carrying JavaScriptCore's reason; `Reflect.defineProperty` would report
    /// `false` for it.
    pub fn define_own_property(
        &self,
        object: Value,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
    ) -> Result<(), ObjError> {
        self.object(object)?;
        for value in [descriptor.value(), descriptor.getter(), descriptor.setter()]
            .into_iter()
            .flatten()
        {
            self.require_live(*value)?;
        }
        let callable_or_undefined = |value: Option<&Value>| match value {
            Some(&value) if value != Value::UNDEFINED => self.is_callable(value),
            _ => Ok(true),
        };
        if !callable_or_undefined(descriptor.getter())? {
            return Err(ObjError::Descriptor(DescriptorError::GetterNotCallable));
        }
        if !callable_or_undefined(descriptor.setter())? {
            return Err(ObjError::Descriptor(DescriptorError::SetterNotCallable));
        }
        self.define_own_property_checked(object, key, descriptor, false)
    }

    /// `[[DefineOwnProperty]]` for a descriptor whose accessor halves the
    /// caller has already validated. The interpreter's `ToPropertyDescriptor`
    /// accepts script callbacks, which live in the interpreter's callback table
    /// rather than this object model's native function slot, so repeating
    /// [`ObjectSpace::is_callable`] here would reject them. Descriptor rules,
    /// liveness and exotic behaviour are still enforced.
    pub(crate) fn define_own_property_validated(
        &self,
        object: Value,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
    ) -> Result<(), ObjError> {
        self.apply_descriptor(object, key, descriptor, false)
    }

    /// The `[[Set]]` half of a definition: it changes the property the object
    /// holds, whatever a C class says about a static function of that name.
    pub(crate) fn write_own_property(
        &self,
        object: Value,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
    ) -> Result<(), ObjError> {
        self.object(object)?;
        if let Some(&value) = descriptor.value() {
            self.require_live(value)?;
        }
        self.apply_descriptor(object, key, descriptor, true)
    }

    fn apply_descriptor(
        &self,
        object: Value,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
        write: bool,
    ) -> Result<(), ObjError> {
        self.object(object)?;
        for value in [descriptor.value(), descriptor.getter(), descriptor.setter()]
            .into_iter()
            .flatten()
        {
            self.require_live(*value)?;
        }
        self.define_own_property_checked(object, key, descriptor, write)
    }

    fn define_own_property_checked(
        &self,
        object: Value,
        key: &PropertyKey,
        descriptor: &Descriptor<Value>,
        write: bool,
    ) -> Result<(), ObjError> {
        if key.as_string().is_some() && self.is_module_namespace(object)? {
            let Some(Property::Data { value, .. }) = self.get_own_property(object, key)? else {
                return Err(ObjError::Define(DefineError::NotExtensible));
            };
            let rejection = if descriptor.is_accessor() {
                DefineError::ChangeAccessMechanism
            } else if descriptor.configurable() {
                DefineError::ChangeConfigurable
            } else if descriptor.enumerable_present() && !descriptor.enumerable() {
                DefineError::ChangeEnumerable
            } else if descriptor.writable_present() && !descriptor.writable() {
                DefineError::ChangeWritable
            } else if descriptor.value().is_some_and(|v| !same_value(v, &value)) {
                DefineError::ChangeReadonlyValue
            } else {
                return Ok(());
            };
            return Err(ObjError::Define(rejection));
        }
        self.vm.write(object, |o| {
            o.observe_key(key);
            let mut shapes = self.shapes.borrow_mut();
            if write {
                o.define_own(key, descriptor, &mut shapes)
            } else {
                o.define_named(key, descriptor, &mut shapes)
            }
        })?
    }

    /// `CreateDataProperty`: defines a writable, enumerable, configurable data
    /// property. Returns `false` if the definition was rejected.
    pub fn create_data_property(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
    ) -> Result<bool, ObjError> {
        let descriptor = Descriptor::data(Some(value), Some(true), Some(true), Some(true));
        match self.define_own_property(object, key, &descriptor) {
            Ok(()) => Ok(true),
            Err(error) if error.is_rejection() => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// `HasOwnProperty`.
    pub fn has_own_property(&self, object: Value, key: &PropertyKey) -> Result<bool, ObjError> {
        Ok(self.get_own_property(object, key)?.is_some())
    }

    /// `[[HasProperty]]`: searches the prototype chain.
    pub fn has_property(&self, object: Value, key: &PropertyKey) -> Result<bool, ObjError> {
        let mut cursor = Some(self.object(object)?);
        while let Some(step) = cursor {
            if self.indexed_for(step, key)?.is_some() {
                let (found, terminal) = self.own_step(step, key)?;
                if found.is_some() {
                    return Ok(true);
                }
                if terminal {
                    return Ok(false);
                }
            }
            // HasProperty only checks existence, even for an uninitialized export.
            if self.vm.read(Value::Cell(step), |o| {
                o.observe_key(key);
                o.get_own(key).is_some()
            })? {
                return Ok(true);
            }
            cursor = self.proto_of(step)?;
        }
        Ok(false)
    }

    /// `[[Get]]` with an explicit receiver, which becomes `this` for a getter.
    pub fn get(
        &self,
        object: Value,
        key: &PropertyKey,
        receiver: Value,
    ) -> Result<Value, ObjError> {
        let mut cursor = Some(self.object(object)?);
        while let Some(step) = cursor {
            let (found, terminal) = self.own_step(step, key)?;
            match found {
                Some(Property::Data { value, .. }) => return Ok(value),
                Some(Property::Accessor { get, .. }) => {
                    let holder = Value::Cell(step);
                    return if get == Value::UNDEFINED {
                        Ok(Value::UNDEFINED)
                    } else if self.class_getter(holder, key)? == Some(get) {
                        self.call_accessor(get, self.class_view(holder)?, &[])
                    } else {
                        self.call_accessor(get, receiver, &[])
                    };
                }
                None if terminal => return Ok(Value::UNDEFINED),
                None => cursor = self.proto_of(step)?,
            }
        }
        Ok(Value::UNDEFINED)
    }

    /// `[[Set]]` (`OrdinarySet`) with an explicit receiver. Returns `false` when
    /// the assignment is refused: a read-only or setter-less property found
    /// first, a receiver that is not an object, or a receiver that cannot take
    /// the new property.
    pub fn set(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
    ) -> Result<bool, ObjError> {
        self.set_with_receiver(object, key, value, receiver, false)
    }

    /// `[[Set]]` where a string, symbol or BigInt receiver stays primitive
    /// even though the heap stores it in a cell.
    pub fn set_with_receiver(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
        primitive_receiver: bool,
    ) -> Result<bool, ObjError> {
        Ok(self
            .set_detailed(object, key, value, receiver, primitive_receiver)?
            .is_ok())
    }

    /// `[[Set]]` that says why a refused assignment was refused, using the
    /// distinctions JavaScriptCore's error messages make.
    fn set_detailed(
        &self,
        object: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
        primitive_receiver: bool,
    ) -> Result<Result<(), SetRefusal>, ObjError> {
        let mut cursor = Some(self.object(object)?);
        let mut found = None;
        let mut found_on = None;
        while let Some(step) = cursor {
            if self.is_module_namespace(Value::Cell(step))? {
                return Ok(Err(SetRefusal::ReadOnly));
            }
            let (own, terminal) = self.own_step(step, key)?;
            found = own;
            if terminal {
                // An element is a writable data property; no element ends the walk, and the
                // assignment, with nothing to store, succeeds.
                if found.is_none() {
                    return Ok(Ok(()));
                }
                if receiver == Value::Cell(step) && !primitive_receiver {
                    if let Some(elements) = self.indexed_for(step, key)? {
                        elements.store(receiver, key, value)?;
                    }
                    return Ok(Ok(()));
                }
            }
            if let Some(Property::Accessor { get, .. }) = found
                && let Some(read_only) = self.unread_class_function(Value::Cell(step), key, get)?
            {
                // Its own object refuses a write of a read-only one, and takes
                // any other. An heir sees no property here.
                // Only its class's handler stands for an object behind a proxy.
                let holder = match self.proxy_slots(receiver)? {
                    Some(slots)
                        if slots.target == Value::Cell(step)
                            && self.class_hook(slots.target)?.is_some() =>
                    {
                        slots.target
                    }
                    _ => receiver,
                };
                if holder == Value::Cell(step) && !primitive_receiver {
                    // A class handler writes behind its own proxy. Leave that
                    // to the proxy receiver, which answers its trap.
                    if receiver != holder && self.class_hook(holder)?.is_some() {
                        let descriptor = Property::Data {
                            value,
                            writable: true,
                            enumerable: true,
                            configurable: true,
                        };
                        found = Some(descriptor);
                        break;
                    }
                    if read_only {
                        return Ok(Err(SetRefusal::Silent));
                    }
                    let all = Some(true);
                    let own = Descriptor::data(Some(value), all, all, all);
                    self.write_own_property(holder, key, &own)?;
                    return Ok(Ok(()));
                }
                found = None;
            }
            if found.is_some() {
                found_on = Some(step);
                break;
            }
            cursor = self.proto_of(step)?;
        }
        let refused = |refusal| Ok(Err(refusal));
        match found {
            Some(Property::Accessor { set, .. }) => {
                if set == Value::UNDEFINED {
                    return refused(SetRefusal::ReadOnly);
                }
                self.call_accessor(set, receiver, &[value])?;
                Ok(Ok(()))
            }
            Some(Property::Data {
                writable: false, ..
            }) => {
                let on_array = match found_on {
                    Some(step) => self.is_array_length(step, key)?,
                    None => false,
                };
                refused(if on_array {
                    SetRefusal::ArrayLengthNotWritable
                } else {
                    SetRefusal::ReadOnly
                })
            }
            Some(Property::Data { .. }) | None => {
                if primitive_receiver {
                    return refused(SetRefusal::ReadOnly);
                }
                let proxied = self.proxy_slots(receiver)?.is_some();
                let receiver = self.data_receiver(receiver)?;
                let Some(target) = receiver.handle() else {
                    return refused(SetRefusal::ReadOnly);
                };
                // Through a proxy a C class's static function is read-only.
                if proxied && self.class_function(receiver, key)?.is_some() {
                    return refused(SetRefusal::ReadOnly);
                }
                // A typed array receiver defines an element, or nothing if it has none.
                if let Some(elements) = self.indexed_for(target, key)?
                    && let Some(answer) = elements.element(receiver, key)?
                {
                    return match answer {
                        Some(_) => {
                            elements.store(receiver, key, value)?;
                            Ok(Ok(()))
                        }
                        None => refused(SetRefusal::ReadOnly),
                    };
                }
                let mut held = self.own(target, key)?;
                // A static function no one has read is not there yet.
                let mut unread = false;
                if let Some(Property::Accessor { get, .. }) = held
                    && self
                        .unread_class_function(Value::Cell(target), key, get)?
                        .is_some()
                {
                    held = None;
                    unread = true;
                }
                match held {
                    Some(Property::Accessor { .. }) => refused(SetRefusal::ReadOnly),
                    Some(Property::Data {
                        writable: false, ..
                    }) => refused(if self.is_array_length(target, key)? {
                        SetRefusal::ArrayLengthNotWritable
                    } else {
                        SetRefusal::ReadOnly
                    }),
                    existing => {
                        let descriptor = if existing.is_some() && !unread {
                            Descriptor::data(Some(value), None, None, None)
                        } else {
                            Descriptor::data(Some(value), Some(true), Some(true), Some(true))
                        };
                        match self.write_own_property(receiver, key, &descriptor) {
                            Ok(()) => Ok(Ok(())),
                            Err(error) if error.is_rejection() => {
                                refused(self.refusal_for(target, key, &error)?)
                            }
                            Err(other) => Err(other),
                        }
                    }
                }
            }
        }
    }

    /// Whether `get` stands in for a static function at `key` which has not
    /// been read, and if so whether that function is read-only.
    pub(crate) fn unread_class_function(
        &self,
        object: Value,
        key: &PropertyKey,
        get: Value,
    ) -> Result<Option<bool>, ObjError> {
        Ok(self.vm.read(object, |o| {
            o.class_function(key)
                .filter(|f| f.unread.is_some_and(|[getter, _]| getter == get))
                .map(|f| f.read_only)
        })?)
    }

    fn is_array_length(&self, object: Handle, key: &PropertyKey) -> Result<bool, ObjError> {
        Ok(self
            .vm
            .read(Value::Cell(object), |o| o.is_array_length(key))?)
    }

    /// Classifies a refused definition made on behalf of an assignment.
    fn refusal_for(
        &self,
        receiver: Handle,
        key: &PropertyKey,
        error: &ObjError,
    ) -> Result<SetRefusal, ObjError> {
        Ok(match error {
            ObjError::Array(ArrayError::ElementNotConfigurable) => SetRefusal::UnableToDelete,
            // An array element is refused as read-only; only named properties get
            // the not-extensible message.
            ObjError::Define(DefineError::NotExtensible)
                if key.array_index().is_none_or(|_| {
                    !self
                        .vm
                        .read(Value::Cell(receiver), |o| o.array.is_some())
                        .unwrap_or(false)
                }) =>
            {
                SetRefusal::NotExtensible
            }
            _ => SetRefusal::ReadOnly,
        })
    }

    /// `[[Delete]]`: `true` if the property is gone afterwards, `false` if it is
    /// non-configurable.
    pub fn delete(&self, object: Value, key: &PropertyKey) -> Result<bool, ObjError> {
        self.object(object)?;
        Ok(self.vm.write(object, |o| {
            o.observe_key(key);
            let mut shapes = self.shapes.borrow_mut();
            o.delete_own(key, &mut shapes)
        })?)
    }

    /// Consult `cache` using the live [`ShapeGraph`] and full ordinary prototype chain
    /// of `receiver`. Never mutates properties or invokes JS callbacks.
    /// Returns `(decision, holder_handle, invalidated)`.
    pub(crate) fn property_cache_decide(
        &self,
        receiver: Value,
        key: &PropertyKey,
        cache: &mut PropertyInlineCache,
        scratch: &mut PropertyCacheScratch,
    ) -> Result<(Decision, Option<Handle>, bool), ObjError> {
        let Some(receiver_handle) = receiver.handle() else {
            return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
        };
        let is_array_exotic_key = key.array_index().is_some() || array_exotic::is_length(key);
        let (receiver_shape, mut cursor, ordinary) = self.vm.read(receiver, |o| {
            let ordinary = o.proxy.is_none()
                && !o.module_namespace
                && !(o.indexed && may_be_numeric(key))
                && o.function_name.get() != FunctionName::Pending
                && !(o.array.is_some() && is_array_exotic_key);
            (o.shape, o.proto, ordinary)
        })?;
        if !ordinary {
            return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
        }

        // Own data shadows every prototype, including a proxy. Resolve a get
        // from the receiver shape alone so a proxy prototype cannot turn a
        // plain own load into a stale-chain miss. Writes and `in` are not
        // resolved this way yet, so under a proxy prototype they stay slow.
        let own = (cache.kind() == crate::inline_cache::AccessKind::Get)
            .then(|| {
                let shapes = self.shapes.borrow();
                shapes.property(receiver_shape, key)
            })
            .flatten();
        if let Some((offset, attributes)) = own {
            if attributes.is_accessor() {
                return Ok((Decision::Slow(SlowReason::Accessor), None, false));
            }
            let decision = {
                let shapes = self.shapes.borrow();
                cache.record_own_receiver(&shapes, receiver_shape, offset)
            };
            if let Some(decision) = decision {
                let invalidated = cache.take_invalidated();
                return Ok((decision, Some(receiver_handle), invalidated));
            }
            // The bounded case list is full; fall through to the ordinary
            // polymorphic decision so it can report megamorphic.
        }

        scratch.handles.clear();
        scratch.shapes.clear();
        scratch.guards.clear();
        while let Some(step) = cursor {
            #[cfg(feature = "baseline-jit")]
            if scratch.dependencies.is_some()
                && scratch.handles.len() >= crate::baseline::weak::MAX_PROTOTYPES
            {
                return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
            }
            let (shape, next_proto, step_ordinary) = self.vm.read(Value::Cell(step), |o| {
                let ok = o.proxy.is_none()
                    && !o.module_namespace
                    && !(o.indexed && may_be_numeric(key))
                    && o.function_name.get() != FunctionName::Pending
                    && !(o.array.is_some() && is_array_exotic_key);
                (o.shape, o.proto, ok)
            })?;
            if !step_ordinary {
                return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
            }
            scratch.handles.push(step);
            scratch.shapes.push(shape);
            cursor = next_proto;
        }

        let shapes = self.shapes.borrow();
        let Some(receiver_guard) = ShapeGuard::snapshot(&shapes, receiver_shape) else {
            return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
        };
        for (&handle, &shape) in scratch.handles.iter().zip(&scratch.shapes) {
            let Some(guard) = PrototypeGuard::snapshot(&shapes, prototype_id(handle), shape) else {
                return Ok((Decision::Slow(SlowReason::StaleSnapshot), None, false));
            };
            scratch.guards.push(guard);
        }

        let chain = ChainSnapshot::new(receiver_guard, &scratch.guards);
        let decision = cache.decide(&shapes, &chain);
        #[cfg(feature = "baseline-jit")]
        if let Some(roots) = &scratch.dependencies
            && cache.case_count() != 0
            && !matches!(decision, Decision::Slow(_))
        {
            roots.record(&scratch.handles);
        }
        let invalidated = cache.take_invalidated()
            || matches!(decision, Decision::Slow(SlowReason::StaleSnapshot));
        let holder = match decision {
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            } => Some(receiver_handle),
            Decision::Hit {
                holder: Holder::Prototype { index },
                ..
            } => scratch.handles.get(index).copied(),
            Decision::Absent | Decision::Slow(_) => None,
        };
        Ok((decision, holder, invalidated))
    }

    /// A present own array element for an indexed cache. `None` means a hole,
    /// an out-of-range index or a non-array, so the ordinary algorithm runs.
    /// A proxy is a non-array here: it has no element storage of its own.
    pub(crate) fn cached_array_element(
        &self,
        object: Value,
        index: u32,
    ) -> Result<Option<Property<Value>>, ObjError> {
        Ok(self.vm.read(object, |o| o.cached_element(index))?)
    }

    /// Writes a present own writable data array element. Returns `false` when
    /// the element became an accessor, lost writability or disappeared.
    pub(crate) fn cached_array_element_put(
        &self,
        object: Value,
        index: u32,
        value: Value,
    ) -> Result<bool, ObjError> {
        self.require_live(value)?;
        Ok(self
            .vm
            .write(object, |o| o.cached_element_put(index, value))?)
    }

    /// Revalidates and reads one guarded own data slot.
    pub(crate) fn monomorphic_receiver_get(
        &self,
        object: Value,
        hit: MonoReceiverHit,
    ) -> Result<Option<Value>, ObjError> {
        let Ok(index) = usize::try_from(hit.offset) else {
            return Ok(None);
        };
        self.object(object)?;
        let shapes = self.shapes.borrow();
        Ok(self.vm.read(object, |o| {
            if !o.admits(hit, &shapes) {
                return None;
            }
            match o.props.get_by_offset(index) {
                Some(Property::Data { value, .. }) => Some(*value),
                _ => None,
            }
        })?)
    }

    /// Revalidates and writes one guarded own data slot.
    pub(crate) fn monomorphic_receiver_put(
        &self,
        object: Value,
        hit: MonoReceiverHit,
        value: Value,
    ) -> Result<bool, ObjError> {
        let Ok(index) = usize::try_from(hit.offset) else {
            return Ok(false);
        };
        self.require_live(value)?;
        let shapes = self.shapes.borrow();
        Ok(self.vm.write(object, |o| {
            if !o.admits(hit, &shapes) {
                return false;
            }
            o.props.write_data_by_offset(index, value)
        })?)
    }

    /// Revalidates one guarded own slot and reports whether it is an own
    /// writable data property. Accessors and read-only data are not provable.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn monomorphic_receiver_writable(
        &self,
        object: Value,
        hit: MonoReceiverHit,
    ) -> Result<Option<bool>, ObjError> {
        let Ok(index) = usize::try_from(hit.offset) else {
            return Ok(None);
        };
        self.object(object)?;
        let shapes = self.shapes.borrow();
        Ok(self.vm.read(object, |o| {
            if !o.admits(hit, &shapes) {
                return None;
            }
            Some(matches!(
                o.props.get_by_offset(index),
                Some(Property::Data { writable: true, .. })
            ))
        })?)
    }

    /// Revalidates one guarded own slot for a presence check.
    pub(crate) fn monomorphic_receiver_present(
        &self,
        object: Value,
        hit: MonoReceiverHit,
    ) -> Result<Option<bool>, ObjError> {
        let Ok(index) = usize::try_from(hit.offset) else {
            return Ok(None);
        };
        self.object(object)?;
        let shapes = self.shapes.borrow();
        Ok(self.vm.read(object, |o| {
            if !o.admits(hit, &shapes) {
                return None;
            }
            Some(o.props.get_by_offset(index).is_some())
        })?)
    }

    /// Safe cached read of an ordinary data property slot at `offset` via `Vm::read`.
    pub(crate) fn read_cached_data_property(
        &self,
        holder: Handle,
        offset: PropertyOffset,
    ) -> Result<Option<Value>, ObjError> {
        let Ok(index) = usize::try_from(offset) else {
            return Ok(None);
        };
        Ok(self.vm.read(Value::Cell(holder), |o| {
            match o.props.get_by_offset(index) {
                Some(Property::Data { value, .. }) => Some(*value),
                _ => None,
            }
        })?)
    }

    /// Side-effect-free lookup of a plain data property along an ordinary,
    /// non-proxy prototype chain. Returns `Ok(None)` if any object on the chain
    /// is a proxy/exotic, if the property is an accessor, or if it is absent.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn read_plain_data_property(
        &self,
        receiver: Value,
        key: &PropertyKey,
    ) -> Result<Option<Value>, ObjError> {
        let Some(mut cur) = receiver.handle() else {
            return Ok(None);
        };
        let is_array_exotic_key = key.array_index().is_some() || array_exotic::is_length(key);
        for _ in 0..64 {
            enum Step {
                Found(Value),
                Next(Option<Handle>),
                Bail,
            }
            let step = self.vm.read(Value::Cell(cur), |o| {
                if o.proxy.is_some()
                    || o.module_namespace
                    || o.function_name.get() == FunctionName::Pending
                    || (o.array.is_some() && is_array_exotic_key)
                {
                    return Step::Bail;
                }
                match o.props.get(key) {
                    Some(Property::Data { value, .. }) => Step::Found(*value),
                    Some(Property::Accessor { .. }) => Step::Bail,
                    None => Step::Next(o.proto),
                }
            })?;
            match step {
                Step::Found(val) => return Ok(Some(val)),
                Step::Next(Some(next)) => cur = next,
                Step::Next(None) | Step::Bail => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Safe cached write of an existing own writable data property at `offset` via `Vm::write`.
    pub(crate) fn write_cached_data_property(
        &self,
        receiver: Handle,
        offset: PropertyOffset,
        value: Value,
    ) -> Result<bool, ObjError> {
        let Ok(index) = usize::try_from(offset) else {
            return Ok(false);
        };
        self.require_live(value)?;
        Ok(self.vm.write(Value::Cell(receiver), |o| {
            o.props.write_data_by_offset(index, value)
        })?)
    }

    /// Safe cached read of an ordinary `Array` exotic object's own `length` via `Vm::read`.
    ///
    /// Returns `Some(Value::number(length))` for an ordinary array exotic object, or `None`
    /// for non-arrays, proxies, and module namespaces.
    pub(crate) fn read_cached_array_length(
        &self,
        receiver: Value,
    ) -> Result<Option<Value>, ObjError> {
        Ok(self.vm.read(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return None;
            }
            o.array
                .as_ref()
                .map(|elements| Value::number(f64::from(elements.length())))
        })?)
    }

    /// Walk `start`'s prototype chain and return `true` iff every prototype is provably free
    /// of own indexed properties, array elements, proxies, module namespaces, and exotic
    /// realm objects reported by `is_exotic_proto`.
    pub(crate) fn is_array_length_writable(&self, receiver: Value) -> Result<bool, ObjError> {
        Ok(self.vm.read(receiver, |o| {
            o.array
                .as_ref()
                .is_some_and(|elements| elements.is_length_writable())
        })?)
    }

    pub(crate) fn prototype_chain_is_index_clean(
        &self,
        receiver: Value,
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<bool, ObjError> {
        let proto = self.vm.read(receiver, |o| o.proto)?;
        self.prototype_chain_index_clean(proto, is_exotic_proto)
    }

    fn prototype_chain_index_clean(
        &self,
        mut cursor: Option<Handle>,
        mut is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<bool, ObjError> {
        while let Some(step) = cursor {
            let cell = Value::Cell(step);
            if is_exotic_proto(cell) {
                return Ok(false);
            }
            let (clean, next) = self.vm.read(cell, |p| {
                let clean = p.proxy.is_none()
                    && !p.module_namespace
                    && !p.has_indexed_props
                    && p.array
                        .as_ref()
                        .is_none_or(|elements| elements.iter().next().is_none());
                (clean, p.proto)
            })?;
            if !clean {
                return Ok(false);
            }
            cursor = next;
        }
        Ok(true)
    }

    /// Safe guarded read of an ordinary `Array` element at canonical array `index` via `Vm::read`.
    ///
    /// Own data elements always shadow the prototype chain and return [`ArrayReadOutcome::Hit`].
    /// Holes consult the prototype chain cleanliness flag to distinguish plain holes from
    /// prototype-intercepted reads; accessors and non-arrays fall back to the VM interpreter.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_read_array_element(
        &self,
        receiver: Value,
        index: u32,
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<ArrayReadOutcome, ObjError> {
        enum Probe {
            NotArray,
            Hit(Value),
            Accessor,
            Absent(Option<Handle>),
        }
        let probe = self.vm.read(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return Probe::NotArray;
            }
            let Some(elements) = &o.array else {
                return Probe::NotArray;
            };
            match elements.get(u64::from(index)) {
                Some(Slot::Data(value)) => Probe::Hit(*value),
                Some(Slot::Accessor { .. }) => Probe::Accessor,
                None => Probe::Absent(o.proto),
            }
        })?;
        match probe {
            Probe::NotArray => Ok(ArrayReadOutcome::NotArray),
            Probe::Hit(value) => Ok(ArrayReadOutcome::Hit(value)),
            Probe::Accessor => Ok(ArrayReadOutcome::Invalidated),
            Probe::Absent(proto) => {
                if self.prototype_chain_index_clean(proto, is_exotic_proto)? {
                    Ok(ArrayReadOutcome::Hole)
                } else {
                    Ok(ArrayReadOutcome::Invalidated)
                }
            }
        }
    }

    /// Pre-flight check for a guarded write `arr[index] = value` before allocating/storing
    /// `value` into the heap. Never mutates state.
    pub(crate) fn plan_fast_array_write(
        &self,
        receiver: Value,
        index: u32,
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<ArrayWritePlan, ObjError> {
        enum Probe {
            NotArray,
            OverwriteWritable,
            Invalidated,
            SparseMiss,
            CheckProto(Option<Handle>),
        }
        let probe = self.vm.read(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return Probe::NotArray;
            }
            let Some(elements) = &o.array else {
                return Probe::NotArray;
            };
            let idx = u64::from(index);
            match elements.get(idx) {
                Some(Slot::Data(_)) => {
                    if elements.attributes(idx).is_some_and(|a| a.writable) {
                        Probe::OverwriteWritable
                    } else {
                        Probe::Invalidated
                    }
                }
                Some(Slot::Accessor { .. }) => Probe::Invalidated,
                None => {
                    let len = u64::from(elements.length());
                    if !o.extensible {
                        return Probe::Invalidated;
                    }
                    if idx > len {
                        return Probe::SparseMiss;
                    }
                    if idx == len && !elements.is_length_writable() {
                        return Probe::Invalidated;
                    }
                    Probe::CheckProto(o.proto)
                }
            }
        })?;
        match probe {
            Probe::NotArray => Ok(ArrayWritePlan::NotArray),
            Probe::OverwriteWritable => Ok(ArrayWritePlan::OverwriteWritable),
            Probe::Invalidated => Ok(ArrayWritePlan::Invalidated),
            Probe::SparseMiss => Ok(ArrayWritePlan::Miss),
            Probe::CheckProto(proto) => {
                if self.prototype_chain_index_clean(proto, is_exotic_proto)? {
                    Ok(ArrayWritePlan::AppendOrFill)
                } else {
                    Ok(ArrayWritePlan::Invalidated)
                }
            }
        }
    }

    /// Combined check + dense append for single-argument `Array.prototype.push(value)`.
    /// Returns `Ok(Some(new_length))` on fast path, `Ok(None)` when the caller
    /// must run the generic array push algorithm.
    pub(crate) fn try_fast_array_push_one(
        &self,
        receiver: Value,
        value: Value,
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<Option<u32>, ObjError> {
        self.require_live(value)?;
        let (ok, proto) = self.vm.read(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace || !o.extensible {
                return (false, None);
            }
            let Some(elements) = &o.array else {
                return (false, None);
            };
            let len = elements.length();
            if len > crate::property::MAX_ARRAY_INDEX || !elements.is_length_writable() {
                return (false, None);
            }
            (true, o.proto)
        })?;
        if !ok || !self.prototype_chain_index_clean(proto, is_exotic_proto)? {
            return Ok(None);
        }
        Ok(self.vm.write(receiver, |o| {
            let elements = o.array.as_mut()?;
            let len = elements.length();
            elements
                .store_element(u64::from(len), Slot::Data(value), ElementAttributes::all())
                .ok()?;
            Some(len + 1)
        })?)
    }

    /// Fast combined check for `HasMethod` on `Array.prototype.push` when the
    /// receiver is an ordinary extensible array inheriting `expected_proto`'s
    /// original `push` function (`expected_fn`) with an index-clean prototype chain.
    /// Returns `Ok(Some(true))` if the call stays on the fast host `ArrayMethod::Push`
    /// path, `Ok(None)` to fall back to the general walk.
    pub(crate) fn is_plain_array_push_fast(
        &self,
        receiver: Value,
        push_key: &PropertyKey,
        expected_proto: Value,
        expected_fn: Value,
        headroom: u32,
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<bool, ObjError> {
        let Some(expected_handle) = expected_proto.handle() else {
            return Ok(false);
        };
        let ok = self.vm.read(receiver, |o| {
            if o.proxy.is_some()
                || o.module_namespace
                || !o.extensible
                || o.proto != Some(expected_handle)
            {
                return false;
            }
            let Some(elements) = &o.array else {
                return false;
            };
            elements.is_length_writable()
                && elements.length().checked_add(headroom).is_some()
                && o.get_own(push_key).is_none()
        })?;
        if !ok {
            return Ok(false);
        }
        let proto_has_original = self.vm.read(expected_proto, |p| {
            matches!(
                p.get_own(push_key),
                Some(Property::Data { value, .. }) if value == expected_fn
            )
        })?;
        if !proto_has_original {
            return Ok(false);
        }
        self.prototype_chain_index_clean(Some(expected_handle), is_exotic_proto)
    }

    /// Commit a guarded array element write planned by [`Self::plan_fast_array_write`]
    /// through `Vm::write` (preserving all GC write barriers and element attributes).
    pub(crate) fn commit_fast_array_write(
        &self,
        receiver: Value,
        index: u32,
        value: Value,
    ) -> Result<bool, ObjError> {
        self.require_live(value)?;
        Ok(self.vm.write(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return false;
            }
            let Some(elements) = &mut o.array else {
                return false;
            };
            let idx = u64::from(index);
            match elements.get(idx) {
                Some(Slot::Data(_)) => {
                    let Some(attrs) = elements.attributes(idx).filter(|a| a.writable) else {
                        return false;
                    };
                    elements
                        .store_element(idx, Slot::Data(value), attrs)
                        .is_ok()
                }
                Some(Slot::Accessor { .. }) => false,
                None => {
                    let len = u64::from(elements.length());
                    if !o.extensible || idx > len || (idx == len && !elements.is_length_writable())
                    {
                        return false;
                    }
                    elements
                        .store_element(idx, Slot::Data(value), ElementAttributes::all())
                        .is_ok()
                }
            }
        })?)
    }

    /// Fast `CreateDataProperty` (`op_put_by_val_direct`) for a canonical array
    /// index on an ordinary `Array` without formatting a UTF-16 `PropertyKey`.
    pub(crate) fn define_own_array_element(
        &self,
        receiver: Value,
        index: u32,
        value: Value,
    ) -> Result<bool, ObjError> {
        if index > crate::property::MAX_ARRAY_INDEX {
            return Ok(false);
        }
        self.require_live(value)?;
        Ok(self.vm.write(receiver, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return false;
            }
            let Some(elements) = &mut o.array else {
                return false;
            };
            let idx = u64::from(index);
            match elements.get(idx) {
                None => {
                    let len = u64::from(elements.length());
                    if !o.extensible || (idx >= len && !elements.is_length_writable()) {
                        return false;
                    }
                    elements
                        .store_element(idx, Slot::Data(value), ElementAttributes::all())
                        .is_ok()
                }
                Some(_) => {
                    if !elements.attributes(idx).is_some_and(|a| a.configurable) {
                        return false;
                    }
                    elements
                        .store_element(idx, Slot::Data(value), ElementAttributes::all())
                        .is_ok()
                }
            }
        })?)
    }

    /// `[[OwnPropertyKeys]]`: integer indices ascending, then strings, then
    /// symbols, each in insertion order; non-enumerable keys included.
    pub fn own_keys(&self, object: Value) -> Result<Vec<PropertyKey>, ObjError> {
        self.object(object)?;
        Ok(self.vm.read(object, |o| {
            o.function_name.set(FunctionName::Reified);
            o.class_names_first(o.own_keys())
        })?)
    }

    /// [`own_keys`](Self::own_keys) in the order in which the enumerable ones
    /// are listed.
    pub(crate) fn listed_order(&self, object: Value) -> Result<Vec<PropertyKey>, ObjError> {
        self.object(object)?;
        Ok(self.vm.read(object, |o| {
            o.function_name.set(FunctionName::Reified);
            o.listed_keys()
        })?)
    }

    /// [`own_keys`](Self::own_keys) in the order the object holds them.
    pub(crate) fn held_keys(&self, object: Value) -> Result<Vec<PropertyKey>, ObjError> {
        self.object(object)?;
        Ok(self.vm.read(object, |o| o.own_keys())?)
    }

    /// The enumerable own string keys, as `Object.keys` lists them.
    pub fn keys(&self, object: Value) -> Result<Vec<PropertyKey>, ObjError> {
        let handle = self.object(object)?;
        Ok(self
            .own_string_keys(handle)?
            .into_iter()
            .filter_map(|(key, enumerable)| enumerable.then_some(key))
            .collect())
    }

    fn own_string_keys(&self, object: Handle) -> Result<Vec<(PropertyKey, bool)>, ObjError> {
        Ok(self.vm.read(Value::Cell(object), |o| {
            o.function_name.set(FunctionName::Reified);
            o.listed_keys()
                .into_iter()
                .filter(|key| key.as_string().is_some())
                .map(|key| {
                    let enumerable = o.lists(&key);
                    (key, enumerable)
                })
                .collect()
        })?)
    }

    /// The keys a `for-in` loop visits: enumerable string keys of the object and
    /// then of each prototype, skipping any key already seen on a closer object,
    /// even if that closer property is non-enumerable.
    pub fn for_in_keys(&self, object: Value) -> Result<Vec<PropertyKey>, ObjError> {
        let mut cursor = Some(self.object(object)?);
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        let mut receiver = true;
        while let Some(step) = cursor {
            // The elements of the object itself are listed lazily by whoever owns them, so a
            // huge one is never materialized; only those of a prototype are listed here.
            if !std::mem::take(&mut receiver)
                && self.is_indexed(step)?
                && let Some(elements) = self.elements.borrow().clone()
            {
                for key in elements.indices(Value::Cell(step), MAX_INDEXED_KEYS)? {
                    if seen.insert(key.clone()) {
                        result.push(key);
                    }
                }
            }
            for (key, enumerable) in self.own_string_keys(step)? {
                if seen.insert(key.clone()) && enumerable {
                    result.push(key);
                }
            }
            cursor = self.proto_of(step)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod array_differential;
#[cfg(test)]
mod array_tests;
#[cfg(test)]
mod collection_tests;
#[cfg(test)]
mod eden;
#[cfg(test)]
mod integrity_differential;
#[cfg(test)]
mod integrity_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod differential;
