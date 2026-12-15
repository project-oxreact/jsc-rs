// SPDX-License-Identifier: BSD-3-Clause
//! Bridge from bytecode registers to the tracing heap. Registers and
//! externally held results root objects. Heap edges are handles, so storing
//! an object inside itself does not introduce a reference-count cycle.

mod accessor;
pub(in crate::interpreter) use accessor::Replayed;
mod arguments;
pub(super) use arguments::CallArguments;
mod array;
mod array_constructor;
#[cfg(feature = "baseline-jit")]
mod array_native;
mod bound;
mod callback;
mod constructors;
mod direct;
pub(crate) use accessor::NULL_CALLBACK;
pub(crate) use direct::{Direct, HostSetup};
mod embedded;
pub(super) use callback::ClosureTrace;
mod collection_iterators;
mod collections;
mod computed_names;
mod dates;
mod define_property;
mod disposables;
mod function_source;
mod generator;
mod intl;
mod intrinsics;
pub(crate) use disposables::{StackMethod, StackOp};
mod iterator_helpers;
pub(crate) use iterator_helpers::{IteratorBuiltin, IteratorOp};
mod iteration;
pub(super) use generator::GeneratorState;
pub(crate) use intrinsics::{BuiltinFrame, Uint8Function, Uint8Step};
mod object_assign;
mod object_enumerable;
mod object_prototype;
mod object_spread;
mod private_fields;
mod promise;
mod string_iterator;
pub(super) use private_fields::PrivateAccess;
mod bigint_objects;
mod primitive_objects;
mod prototypes;
pub(super) mod proxy;
mod realms;
mod reflect;
mod regex;
mod regex_legacy;
mod regex_match_all;
mod regex_protocol;
mod regex_replace;
mod regex_subject;
pub(crate) use regex_protocol::RegexStep;
pub(crate) use regex_subject::Subject;
mod regexp_escape;
mod restricted;
mod script_lexicals;
mod set_algebra;
mod shell;
mod string_objects;
pub(crate) use string_objects::WRAPPER_UNITS;
mod string_split;
mod sum_precise;
mod symbol_objects;
mod symbols;
pub(super) mod templates;
mod temporal;
mod typed;
#[cfg(feature = "baseline-jit")]
pub(crate) use typed::baseline as typed_access;
mod wasm;
pub(crate) use wasm::wasm_module_shape;
pub(super) use wasm::{DeferredWasm, WasmStep, WasmWork};
mod weak_random;
use super::{Error, HOST_STRING_LIMIT, PrototypeKind, RuntimeValue as R, Word, date::DateSlots};
use crate::{
    handles::Value,
    objects::{CollectionKind, ObjError, ObjectSpace},
    property::{Property, PropertyKey},
    regexp::Flags,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fmt,
    rc::Rc,
    sync::Arc,
};
use wasm::gc_object;

mod agents;
pub(crate) use agents::{Agent, Method as AgentMethod};
mod builtins;
mod from_entries;
mod group_by;
mod json;
pub(crate) use array_constructor::ArrayBuiltin;
pub(crate) use builtins::{ObjectMethod, Runtime, Site};
pub(crate) use collection_iterators::{IteratorMethod, Receiver};
pub(crate) use collections::{CollectionConstructor, CollectionMethod};
mod weak_collections;
mod weak_refs;
pub(crate) use constructors::HostConstructor;
pub(crate) use group_by::GroupByKind;
pub(crate) use wasm::WasmFunction;
pub(crate) use weak_collections::WeakMethod;
pub(crate) use weak_refs::{WeakClass, WeakOp};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::interpreter) enum CollectionFunction {
    Method(CollectionMethod),
    Iterator(IteratorMethod),
    /// `Array.prototype.values`, `keys` and `entries`: they make an array
    /// iterator and belong to no collection, whatever kind they are filed under.
    Array(IteratorMethod),
    /// `%IteratorPrototype%[Symbol.iterator]`, which returns its receiver.
    Identity,
    /// `%ArrayIteratorPrototype%.next`.
    ArrayNext,
    IsArray,
    TypedValues,
    TypedMethod(TypedMethod),
    TypedGetter(&'static str),
    /// A getter of `DataView.prototype`: `buffer`, `byteLength` or `byteOffset`.
    DataViewGetter(&'static str),
    /// A `get` or `set` method of `DataView.prototype`: the element type, and whether it sets.
    DataViewMethod(crate::buffers::ElementType, bool),
    Size,
    BuiltinFrame(super::BuiltinFrame),
    /// `%RegExpStringIteratorPrototype%.next`.
    RegExpStringNext,
    /// `Symbol`, `Symbol.for` and `Symbol.keyFor` as function values.
    Symbol(SymbolMethod),
    /// `RegExp.escape` as a function value. The receiver and construction
    /// state are checked by the caller; the algorithm only reads the argument.
    RegExpEscape,
    /// `RegExp.prototype` flag, source and flags getters as first-class
    /// functions as well as real accessors.
    RegExpProtoFlag(Flags, &'static str),
    RegExpProtoSource,
    RegExpProtoFlags,
    /// Reuse the native accessor body when extracted from a descriptor.
    RegExpLegacyAccessor {
        callee: Value,
        setter: bool,
    },
    /// `toString`, `valueOf` and `[Symbol.toPrimitive]` of `Symbol.prototype`.
    SymbolPrototype(symbol_objects::SymbolPrototypeMethod),
    /// `Symbol.prototype.description` as an accessor getter.
    SymbolDescription,
    /// A member of `Number.prototype` or `Boolean.prototype`.
    PrimitivePrototype(primitive_objects::PrimitiveMethod),
    /// A function property of `Number`.
    NumberStatic(primitive_objects::NumberStatic),
    /// `BigInt.asIntN` and `BigInt.asUintN`.
    BigIntStatic(bigint_objects::BigIntStatic),
    StringNext,
    StringIterator,
    /// The `caller` and `arguments` accessors of `Function.prototype`.
    FunctionReflection {
        key: &'static str,
        setter: bool,
    },
    /// `%ThrowTypeError%`, the `callee` accessor of unmapped arguments.
    ThrowTypeError,
}
pub(crate) use json::JsonMethod;
pub(crate) use object_prototype::ObjectPrototypeMethod;
pub(crate) use primitive_objects::PrimitiveMethod;
pub(crate) use reflect::{ReflectMethod, call as reflect_call};
pub(crate) use regex_replace::ReplaceStep;
pub(crate) use symbols::{
    SymbolMethod, WellKnown, to_number_error as symbol_number_error,
    to_string_error as symbol_string_error,
};
pub(crate) use typed::{
    AtomicMethod, AtomicOp, BufferMethod, BufferOp, Creator, DataViewStep, HexMethod, SortMode,
    TypedMethod, TypedOp, TypedStep,
};

// NaN, infinity and delays beyond the clock range have no finite deadline.
pub(super) fn wait_deadline(ms: f64) -> Option<std::time::Instant> {
    std::time::Duration::try_from_secs_f64(ms / 1000.0)
        .ok()
        .and_then(|d| std::time::Instant::now().checked_add(d))
}

// The typed builtin hands this directly to the VM task queue. Only the
// ticket's wakeup state is shared; the promise stays on its creating VM.
pub(super) struct AsyncWait {
    pub promise: R,
    pub ticket: crate::buffers::WaitTicket,
    pub deadline: Option<std::time::Instant>,
}

#[derive(Default)]
pub(crate) struct Realm {
    pub(super) wait_signal: Arc<crate::buffers::WaitSignal>,
    pub(super) pending_wait: RefCell<Option<AsyncWait>>,
    /// What scripts have returned to the host operation now running.
    pub(in crate::interpreter) class_replay: RefCell<Vec<accessor::Replayed>>,
    pub(in crate::interpreter) agent: Agent,
    space: ObjectSpace,
    // A realm can move independently of every other embedded realm.
    accessor_callback: std::cell::OnceCell<crate::objects::Callback>,
    not_callable_callback: std::cell::OnceCell<crate::objects::Callback>,
    #[cfg(feature = "baseline-jit")]
    last_embedded: RefCell<std::rc::Weak<Root>>,
    #[cfg(feature = "baseline-jit")]
    pub(crate) baseline_roots: crate::baseline::weak::Registry,
    globals: realms::Globals,
    prototypes: Cell<Option<prototypes::Prototypes>>,
    arguments: RefCell<HashMap<Value, arguments::Kind>>,
    snapshot_bytes: std::cell::Cell<usize>,
    errors: RefCell<std::collections::HashSet<Value>>,
    // Only newly created VM errors are pending. Weak handles cannot root a
    // realm through itself or cause a rethrow to recapture a deleted stack.
    pending_traces: RefCell<Vec<(std::rc::Weak<Root>, usize)>>,
    // A string stored on an object gets a traced cell. Its immutable data
    // can also be shared directly by registers without a heap lookup.
    strings: RefCell<HashMap<Value, StoredString>>,
    // Only validated frozen raw objects carry this brand. The immutable
    // token shares storage with the own rawJSON property.
    raw_json: RefCell<HashMap<Value, Arc<[u16]>>>,
    bound_functions: RefCell<HashMap<Value, bound::Bound>>,
    finalizers: RefCell<weak_refs::Finalizers>,
    kept_objects: RefCell<std::collections::HashSet<Value>>,
    disposable_slots: RefCell<HashMap<Value, disposables::Slot>>,
    iterator_slots: RefCell<HashMap<Value, Rc<RefCell<iterator_helpers::Slot>>>>,
    string_cursors: RefCell<HashMap<Value, string_iterator::StringCursor>>,
    // BigInts are primitives but still need a traced cell when stored on an
    // object or in an array. Registers share the same immutable value.
    bigints: RefCell<HashMap<Value, Arc<crate::bigint::BigInt>>>,
    // Symbols are heap cells that carry a description, and the registry
    // behind `Symbol.for`.
    symbols: symbols::SymbolStore,
    well_known: Cell<Option<symbols::WellKnownCells>>,
    // The private key of the property that holds a symbol wrapper's symbol.
    wrapper_key: std::cell::OnceCell<PropertyKey>,
    // The error name and message of the property operation that just failed,
    // for the exception the interpreter throws in its place.
    refusal: Cell<Option<(&'static str, std::borrow::Cow<'static, str>)>>,
    // The time value of each Date object, in milliseconds or NaN.
    dates: DateSlots,
    // The parsed locale behind each branded Intl.Locale object.
    locales: intl::LocaleSlots,
    partial_dates: RefCell<HashMap<Value, crate::temporal::partial_date::PartialDate>>,
    // Branded Temporal slots (PlainDate, Instant, Duration, PlainTime, etc.).
    temporal_slots: temporal::TemporalSlots,
    // The last successful match's legacy RegExp static values.
    legacy_regexp: RefCell<regex_legacy::LegacyRegExpState>,
    weak_random: Cell<Option<weak_random::WeakRandom>>,
    // Compiled regular expressions belong to the realm and to the lifetime
    // of the regex object that produced them.
    regexes: regex::RegexStore,
    regex_match_all: regex_match_all::Store,
    // Host functions exposed as first-class script values.
    host_constructors: RefCell<HashMap<Value, constructors::HostConstructor>>,
    // Typed host functions the interpreter calls in place, by embedder id,
    // and the embedder's class tag of each object that has one.
    direct_hosts: RefCell<HashMap<u32, Rc<crate::domjit::ResolvedHost>>>,
    // The same resolutions of scalar functions, by the callee's cell, for
    // the instruction loop to find without the constructor table.
    typed_cells: RefCell<HashMap<Value, Rc<crate::domjit::ResolvedHost>>>,
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    direct_serial: Cell<u64>,
    direct_epoch: Cell<u64>,
    host_classes: RefCell<HashMap<Value, crate::domjit::ClassId>>,
    direct_stats: RefCell<crate::domjit::DirectStats>,
    collection_functions: RefCell<HashMap<Value, (CollectionKind, CollectionFunction)>>,
    generators: RefCell<HashMap<Value, GeneratorState>>,
    generator_methods: RefCell<HashMap<Value, super::ResumeMode>>,
    callbacks: RefCell<HashMap<Value, callback::Callback>>,
    // Closures from one block share its input even after their frames return.
    pub(in crate::interpreter) script_text: std::cell::OnceCell<Rc<[u16]>>,
    function_sources: RefCell<HashMap<usize, function_source::Source>>,
    // Weak keys and immutable string data only, never receiver roots.
    native_names: RefCell<HashMap<Value, StoredString>>,
    // The functions whose name came from a computed key: the name that was
    // set and the one the function was made with. `bind` reads the second
    // while the first is still the name, as the pinned engine does.
    computed_names: RefCell<HashMap<Value, (R, R)>>,
    // The ArrayBuffer and typed array behind each such object, and the bytes
    // the live buffers reserve.
    typed: typed::TypedStore,
    // The `Math.sumPrecise` accumulator behind each in-progress call. The
    // field is visible to the sibling `sum_precise` module only.
    pub(in crate::interpreter) sums: sum_precise::SumSlots,
    // The WebAssembly modules, instances and exported functions.
    wasm: wasm::WasmStore,
    #[cfg(feature = "baseline-jit")]
    cache_scratch: Cell<crate::objects::PropertyCacheScratch>,
    #[cfg(feature = "baseline-jit")]
    tier_session: RefCell<Option<Rc<crate::tier_profile::TierSession>>>,
    #[cfg(feature = "baseline-jit")]
    tier_profile_enabled: std::cell::Cell<bool>,
}

// Separate storage excludes object references and therefore realm cycles.
#[derive(Clone)]
enum StoredString {
    Flat(Arc<[u16]>),
    Rope(crate::rope::Rope),
}

struct Root {
    realm: Rc<Realm>,
    id: Value,
    snapshot: Option<Box<iteration::Snapshot>>,
    // Only private registers of JSON frames carry a traversal. Dropping the
    // frame releases its roots on both normal and exceptional exits.
    json: Option<Box<RefCell<json::Walk>>>,
    // Private to a replacement frame, including while a callback runs.
    replacement: Option<Box<RefCell<regex_replace::Job>>>,
}

impl Drop for Root {
    fn drop(&mut self) {
        if let Some(snapshot) = &self.snapshot {
            let bytes = &self.realm.snapshot_bytes;
            bytes.set(bytes.get() - snapshot.bytes);
        }
        let released = self.realm.space.vm().unprotect(self.id);
        debug_assert!(released.is_ok());
    }
}

#[derive(Clone)]
pub struct ObjectRef(Rc<Root>);

// A weak observation never keeps a closure or its realm alive. An
// independently rooted alias may conservatively miss the guard.
#[cfg(feature = "baseline-jit")]
pub(crate) struct InlineIdentity(std::rc::Weak<Root>);
#[cfg(feature = "baseline-jit")]
impl InlineIdentity {
    pub(crate) fn matches(&self, object: &ObjectRef) -> bool {
        self.0
            .upgrade()
            .is_some_and(|root| Rc::ptr_eq(&root, &object.0))
    }
}

#[cfg(feature = "baseline-jit")]
impl ObjectRef {
    pub(crate) fn inline_identity(&self, realm: &Rc<Realm>) -> Option<(usize, InlineIdentity)> {
        let info = self.callback_info()?;
        (Rc::ptr_eq(realm, &self.0.realm)
            && info.global == realm.current_global()
            && !info.class_member)
            .then(|| (info.index, InlineIdentity(Rc::downgrade(&self.0))))
    }
}

impl PartialEq for ObjectRef {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && Rc::ptr_eq(&self.0.realm, &other.0.realm)
    }
}
impl Eq for ObjectRef {}

impl fmt::Debug for ObjectRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Object").field(&self.0.id).finish()
    }
}

impl Realm {
    pub(super) fn with_agent(agent: Agent) -> Self {
        Self {
            agent,
            ..Self::default()
        }
    }

    /// Attach the active opt-in Baseline session to this realm.
    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn attach_tier_session(
        &self,
        session: Option<Rc<crate::tier_profile::TierSession>>,
    ) {
        self.tier_profile_enabled.set(
            session
                .as_ref()
                .is_some_and(|session| session.profile().enabled()),
        );
        *self.tier_session.borrow_mut() = session;
    }

    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn tier_requested(&self, index: Option<usize>) -> bool {
        self.tier_session
            .borrow()
            .as_ref()
            .is_some_and(|session| session.is_requested(index))
    }

    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn request_tier(
        &self,
        index: Option<usize>,
    ) -> Result<(), crate::tier_profile::RequestError> {
        let session = self.tier_session.borrow();
        let Some(session) = session.as_ref() else {
            return Err(crate::tier_profile::RequestError::UnsupportedTier);
        };
        session.request(index)
    }

    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn tier_profile(
        &self,
    ) -> Option<Rc<crate::tier_profile::TierProfile>> {
        if !self.tier_profile_enabled.get() {
            return None;
        }
        self.tier_session
            .borrow()
            .as_ref()
            .map(|session| session.profile())
            .filter(|profile| profile.enabled())
    }

    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn tier_diagnostic(&self, message: impl Into<String>) {
        if let Some(session) = self.tier_session.borrow().as_ref() {
            session.record_diagnostic(message);
        }
    }

    /// Names the exception for the `Error::Property` about to be returned.
    pub(super) fn refuse(
        &self,
        name: &'static str,
        message: impl Into<std::borrow::Cow<'static, str>>,
    ) {
        self.refusal.set(Some((name, message.into())));
    }

    /// The exception for an `Error::Property`: the refusal that was recorded,
    /// or the generic one.
    pub(super) fn property_error(self: &Rc<Self>) -> Result<R, Error> {
        let (name, message) = self
            .refusal
            .take()
            .unwrap_or(("TypeError", "Invalid property operation".into()));
        self.exception(name, R::text(&message))
    }

    fn collect(&self) -> Result<(), Error> {
        // A prototype graph is protected as a unit once construction ends.
        if self.globals.initializing.get() {
            return Ok(());
        }
        if self
            .space
            .vm()
            .collect_if_needed()
            .map_err(|_| Error::Heap)?
            .is_some()
        {
            self.prune();
        }
        Ok(())
    }

    /// The realm's collector, for a module outside `object.rs` that makes a
    /// fresh cell before storing into a side table (as `typed.rs` does).
    pub(super) fn collect_public(&self) -> Result<(), Error> {
        self.collect()
    }

    /// Drops the side-table entries of cells that a collection has freed.
    fn prune(&self) {
        self.prune_after_collection(None);
    }

    // None means full collection or a large Eden sweep. A complete death
    // list is valid only for the current collection, before slot reuse.
    fn prune_table<T>(
        &self,
        table: &RefCell<HashMap<Value, T>>,
        deaths: Option<&[crate::heap::Handle]>,
    ) {
        let mut table = table.borrow_mut();
        if let Some(deaths) = deaths
            && deaths.len() < table.capacity()
        {
            for &id in deaths {
                table.remove(&Value::Cell(id));
            }
        } else {
            let vm = self.space.vm();
            table.retain(|id, _| vm.is_live(*id).unwrap_or(true));
        }
    }

    fn prune_after_collection(&self, deaths: Option<&[crate::heap::Handle]>) {
        #[cfg(feature = "baseline-jit")]
        self.baseline_roots.process(|handle| {
            self.space
                .vm()
                .is_live(Value::Cell(handle))
                .unwrap_or(false)
        });
        // Wasm extern handles can go away when a live table changes.
        // The other weak indexes only lose keys when heap cells die.
        if deaths == Some(&[]) {
            self.wasm.retain_live(self);
            return;
        }
        self.finalizers
            .borrow_mut()
            .prune(&self.space, self.wait_signal.snapshot());
        self.prune_owners(deaths);
        let vm = self.space.vm();
        self.prune_table(&self.arguments, deaths);
        self.prune_table(&self.collection_functions, deaths);
        self.prune_table(&self.raw_json, deaths);
        self.prune_table(&self.native_names, deaths);
        self.prune_table(&self.computed_names, deaths);
        self.prune_table(&self.host_constructors, deaths);
        self.prune_table(&self.host_classes, deaths);
        self.prune_table(&self.typed_cells, deaths);
        self.prune_direct_hosts();
        self.sums.retain(|id| vm.is_live(id).unwrap_or(true));
        self.prune_table(&self.generators, deaths);
        self.prune_table(&self.generator_methods, deaths);
        self.prune_table(&self.callbacks, deaths);
        if let Some(deaths) = deaths {
            let mut errors = self.errors.borrow_mut();
            for &id in deaths {
                errors.remove(&Value::Cell(id));
            }
        } else {
            self.errors
                .borrow_mut()
                .retain(|id| vm.is_live(*id).unwrap_or(true));
        }
        self.prune_table(&self.bound_functions, deaths);
        self.prune_table(&self.disposable_slots, deaths);
        self.prune_table(&self.iterator_slots, deaths);
        self.prune_table(&self.string_cursors, deaths);
        self.prune_table(&self.strings, deaths);
        self.prune_table(&self.bigints, deaths);
        // Specialized stores have auxiliary indexes, reservations or
        // independent ownership rules. Keep their liveness checks.
        self.symbols.retain_live(&self.space);
        self.regexes.retain_live(&self.space);
        self.regex_match_all.retain_live(&self.space);
        self.dates.retain(|id| vm.is_live(id).unwrap_or(true));
        self.locales.retain(|id| vm.is_live(id).unwrap_or(true));
        self.partial_dates
            .borrow_mut()
            .retain(|id, _| vm.is_live(*id).unwrap_or(true));
        self.temporal_slots
            .retain(|id| vm.is_live(id).unwrap_or(true));
        self.typed.retain_live(&self.space);
        self.wasm.retain_live(self);
    }

    fn root(self: &Rc<Self>, id: Value) -> Result<ObjectRef, Error> {
        self.root_with_snapshot(id, None)
    }

    fn root_with_snapshot(
        self: &Rc<Self>,
        id: Value,
        snapshot: Option<Box<iteration::Snapshot>>,
    ) -> Result<ObjectRef, Error> {
        self.space.vm().protect(id).map_err(|_| Error::Heap)?;
        self.register_object_global(id);
        if let Some(keys) = &snapshot {
            self.snapshot_bytes
                .set(self.snapshot_bytes.get() + keys.bytes);
        }
        Ok(ObjectRef(Rc::new(Root {
            realm: self.clone(),
            id,
            snapshot,
            json: None,
            replacement: None,
        })))
    }

    pub(super) fn create(self: &Rc<Self>, length: Option<u32>) -> Result<R, Error> {
        self.collect()?;
        let roots = self.prototypes()?;
        let id = match length {
            None => self
                .space
                .new_object_protected_with_shape(roots.object, roots.object_root_shape),
            Some(len) => {
                self.space
                    .new_array_protected_with_shape(roots.array, roots.array_root_shape, len)
            }
        }
        .map_err(|_| Error::Heap)?;
        self.register_object_global(id);
        Ok(R::Object(ObjectRef(Rc::new(Root {
            realm: self.clone(),
            id,
            snapshot: None,
            json: None,
            replacement: None,
        }))))
    }

    pub(super) fn create_dense_array(self: &Rc<Self>, length: u32) -> Result<R, Error> {
        self.collect()?;
        let id = self
            .space
            .new_array_dense(Some(self.prototypes()?.array), length)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    fn load(self: &Rc<Self>, id: Value) -> Result<R, Error> {
        if let Value::Scalar(word) = id {
            return Ok(word.into());
        }
        if let Some(text) = self.strings.borrow().get(&id) {
            return Ok(match text {
                StoredString::Flat(text) => R::String(text.clone()),
                StoredString::Rope(rope) => R::Rope(rope.clone()),
            });
        }
        if let Some(value) = self.bigints.borrow().get(&id) {
            return Ok(R::BigInt(value.clone()));
        }
        if self.symbol_id(id).is_some() {
            return self.root(id).map(R::Symbol);
        }
        self.root(id).map(R::Object)
    }

    /// Whether a receiver value is a primitive. Strings, symbols and BigInts
    /// also occupy heap cells, so the value's kind, not its handle, decides.
    pub(crate) fn value_is_primitive_receiver(value: &R) -> bool {
        !matches!(value, R::Object(_) | R::RegExp { .. })
    }

    /// The same test for a receiver already stored as a [`Value`].
    pub(crate) fn stored_value_is_primitive_receiver(&self, value: Value) -> bool {
        match value {
            Value::Scalar(_) => true,
            Value::Cell(_) => {
                self.strings.borrow().contains_key(&value)
                    || self.bigints.borrow().contains_key(&value)
                    || self.symbol_id(value).is_some()
            }
        }
    }

    /// A string cell created while the realm prototypes are being built.
    /// `init_prototypes` reports `ObjError`, before the general store path.
    pub(super) fn prototype_string(self: &Rc<Self>, text: &str) -> Result<Value, ObjError> {
        let id = self.space.new_object(None)?;
        self.strings.borrow_mut().insert(
            id,
            StoredString::Flat(text.encode_utf16().collect::<Vec<_>>().into()),
        );
        Ok(id)
    }

    fn store(self: &Rc<Self>, value: R) -> Result<Value, Error> {
        self.store_with(value, true)
    }

    /// Like [`Self::store`], but collects only when `collect` is set. A caller
    /// that stores several strings before rooting any of them collects once
    /// first and passes `false` after, so a collection cannot free the
    /// earlier cells.
    fn store_with(self: &Rc<Self>, value: R, collect: bool) -> Result<Value, Error> {
        if let R::Scalar(word) = &value {
            return Ok(Value::Scalar(*word));
        }
        if let R::Object(o) | R::Symbol(o) = &value {
            if Rc::ptr_eq(self, &o.0.realm) {
                return Ok(o.0.id);
            }
            return Err(Error::Heap);
        }
        if matches!(&value, R::RegExp { .. }) {
            return Err(Error::Heap);
        }
        if collect {
            self.collect()?;
        }
        let id = self.space.new_object(None).map_err(|_| Error::Heap)?;
        match value {
            R::String(text) => {
                self.strings
                    .borrow_mut()
                    .insert(id, StoredString::Flat(text));
            }
            R::Rope(rope) => {
                self.strings
                    .borrow_mut()
                    .insert(id, StoredString::Rope(rope));
            }
            R::BigInt(value) => {
                self.bigints.borrow_mut().insert(id, value);
            }
            R::Scalar(_) | R::Object(_) | R::Symbol(_) | R::RegExp { .. } => unreachable!(),
        }
        Ok(id)
    }
}

pub(crate) struct DataProperty {
    pub value: R,
    pub writable: bool,
    pub enumerable: bool,
    pub configurable: bool,
}

impl ObjectRef {
    /// Identity within this result's realm, shared by independently rooted aliases.
    pub(crate) fn identity(&self) -> Value {
        self.0.id
    }

    /// Direct parent, identity of a snapshot-supported intrinsic, and frozen state.
    /// Snapshots support non-extensible objects only when fully frozen.
    pub(crate) fn prototype_info(
        &self,
    ) -> Result<(Option<Self>, Option<PrototypeKind>, bool), Error> {
        let Root { realm, id, .. } = &*self.0;
        if self.is_proxy() {
            return Err(proxy::unsupported());
        }
        let parent = realm.space.get_prototype_of(*id).map_err(|_| Error::Heap)?;
        let intrinsic = realm.prototypes.get().and_then(|p| {
            if *id == p.object {
                Some(PrototypeKind::Object)
            } else if *id == p.array {
                Some(PrototypeKind::Array)
            } else if *id == p.typed_iterator_prototype {
                Some(PrototypeKind::TypedArray)
            } else if *id == p.date {
                Some(PrototypeKind::Date)
            } else if *id == p.regexp {
                Some(PrototypeKind::RegExp)
            } else {
                p.errors
                    .iter()
                    .position(|item| item == id)
                    .map(PrototypeKind::Error)
            }
        });
        let frozen = !realm.space.is_extensible(*id).map_err(|_| Error::Heap)?;
        if frozen && !realm.space.is_frozen(*id).map_err(|_| Error::Heap)? {
            return Err(Error::Property);
        }
        Ok((
            parent.map(|p| realm.root(p)).transpose()?,
            intrinsic,
            frozen,
        ))
    }

    pub(crate) fn is_array(&self) -> Result<bool, Error> {
        if self.is_proxy() {
            return Ok(false);
        }
        let Root { realm, id, .. } = &*self.0;
        realm
            .space
            .array_length(*id)
            .map(|length| length.is_some())
            .map_err(|_| Error::Heap)
    }

    pub(crate) fn own_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        let Root { realm, id, .. } = &*self.0;
        if self.is_proxy() {
            return Err(proxy::unsupported());
        }
        realm.space.own_keys(*id).map_err(|_| Error::Heap)
    }

    /// Read an enumerated data property without invoking a getter.
    pub(crate) fn own_data(&self, key: &PropertyKey) -> Result<R, Error> {
        Ok(self.own_data_property(key)?.value)
    }

    pub(crate) fn own_data_property(&self, key: &PropertyKey) -> Result<DataProperty, Error> {
        let Root { realm, id, .. } = &*self.0;
        let Some(crate::property::Property::Data {
            value,
            writable,
            enumerable,
            configurable,
        }) = realm
            .space
            .get_own_property(*id, key)
            .map_err(|_| Error::Heap)?
        else {
            return Err(Error::Property);
        };
        Ok(DataProperty {
            value: realm.load(value)?,
            writable,
            enumerable,
            configurable,
        })
    }

    /// The time value of a Date object, or None for any other object.
    pub fn date_value(&self) -> Option<f64> {
        self.0.realm.dates.get(self.0.id)
    }

    /// Make this object a Date with the given time value, or store a new one.
    pub(crate) fn set_date_value(&self, time: f64) {
        self.0.realm.dates.set(self.0.id, time);
    }

    /// A present own data element of an array, read without forming its key.
    /// `None` leaves holes, accessors, other objects and other keys to the
    /// ordinary algorithm, before anything observable happens.
    pub(super) fn own_element(&self, key: Word) -> Result<Option<R>, Error> {
        let Some(index) = array_slot(key) else {
            return Ok(None);
        };
        let Root { realm, id, .. } = &*self.0;
        match realm
            .space
            .cached_array_element(*id, index)
            .map_err(|_| Error::Heap)?
        {
            Some(Property::Data { value, .. }) => realm.load(value).map(Some),
            _ => Ok(None),
        }
    }

    /// Overwrites a present writable own element of an array. `false` leaves
    /// the whole store to the ordinary algorithm.
    pub(in crate::interpreter) fn get_own_element(&self, key: Word) -> Result<Option<R>, Error> {
        let Some(index) = array_slot(key) else {
            return Ok(None);
        };
        let Root { realm, id, .. } = &*self.0;
        let Some(Property::Data { value, .. }) = realm
            .space
            .cached_array_element(*id, index)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        realm.load(value).map(Some)
    }

    pub(in crate::interpreter) fn set_own_element(
        &self,
        key: Word,
        value: &R,
    ) -> Result<bool, Error> {
        let Some(index) = array_slot(key) else {
            return Ok(false);
        };
        let Root { realm, id, .. } = &*self.0;
        if !matches!(
            realm
                .space
                .cached_array_element(*id, index)
                .map_err(|_| Error::Heap)?,
            Some(Property::Data { writable: true, .. })
        ) {
            return Ok(false);
        }
        let cell = realm.store(value.clone())?;
        realm
            .space
            .cached_array_element_put(*id, index, cell)
            .map_err(|_| Error::Heap)
    }

    /// Read a string-keyed property of a result, preserving object identity.
    pub fn get(&self, key: &[u16]) -> Result<R, Error> {
        self.get_named(PropertyKey::string(key))
    }

    /// [`Self::get`] for a caller that already holds the key.
    pub(super) fn get_named(&self, property: PropertyKey) -> Result<R, Error> {
        let Some(key) = property.as_string() else {
            return self.get_symbol(&property);
        };
        if ["name", "length"]
            .iter()
            .any(|name| key.iter().copied().eq(name.encode_utf16()))
            && self.is_callback()
            && !self.is_bound()
            && !self.callback_info().is_some_and(|info| info.class_member)
            && self.host_constructor().is_none()
            // Function literals in fields have explicit name and length
            // descriptors.
            && !self.has(property.clone())?
        {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "function property",
            });
        }
        if let Some(value) = self.typed_get(key)? {
            return Ok(value);
        }
        if let Some(value) = self.wasm_get(key)? {
            return Ok(value);
        }
        if let Some(proxy) = self.prototype_proxy_before(&property)? {
            return proxy.proxy_get_with_receiver(property, R::Object(self.clone()));
        }
        let Root { realm, id, .. } = &*self.0;
        let value = realm
            .space
            .get(*id, &property, *id)
            .map_err(|error| match error {
                ObjError::UnsupportedProxy => proxy::unsupported(),
                ObjError::ScriptAccessor { .. } => realm.accessor_call(error, false),
                ObjError::UninitializedExport(_) => {
                    realm.refuse("ReferenceError", error.to_string());
                    Error::Property
                }
                ObjError::ReferenceError(message) => {
                    realm.refuse("ReferenceError", message);
                    Error::Property
                }
                // A getter on a prototype rejected its receiver.
                ObjError::TypeError(message) => {
                    realm.refuse("TypeError", message);
                    Error::Property
                }
                ObjError::NotCallable => Error::Unsupported {
                    offset: 0,
                    opcode: "arguments.callee",
                },
                _ => Error::Heap,
            })?;
        if value == Value::UNDEFINED {
            self.check_buffer_prototype(key)?;
        }
        realm.load(value)
    }

    /// The proxy on the prototype chain of this ordinary object that answers
    /// `[[HasProperty]]`, so the caller can run it with a resumable trap.
    pub(in crate::interpreter) fn has_proxy(
        &self,
        key: &PropertyKey,
    ) -> Result<Option<ObjectRef>, Error> {
        if self.typed_has(key).or_else(|| self.wasm_has(key)).is_some() {
            return Ok(None);
        }
        self.prototype_proxy_before(key)
    }

    pub(crate) fn name_reaches_proxy(&self, name: &R) -> Result<bool, Error> {
        match name.as_utf16() {
            Some(units) => Ok(self.has_proxy(&PropertyKey::string(units))?.is_some()),
            None => Ok(false),
        }
    }

    pub(super) fn prototype_proxy_before(
        &self,
        key: &PropertyKey,
    ) -> Result<Option<ObjectRef>, Error> {
        let realm = &self.0.realm;
        if !realm.space.has_proxies() || self.is_proxy() {
            return Ok(None);
        }
        let mut cursor = Some(self.0.id);
        while let Some(step) = cursor {
            if step != self.0.id
                && let R::Object(prototype) = realm.load(step)?
                && prototype.is_proxy()
            {
                return Ok(Some(prototype));
            }
            // An uninitialized namespace export is present. Leave its
            // ReferenceError to the actual read with the original receiver.
            match realm.space.get_own_property(step, key) {
                Ok(Some(_)) | Err(ObjError::UninitializedExport(_)) => return Ok(None),
                Ok(None) => {}
                Err(_) => return Err(Error::Heap),
            }
            cursor = realm
                .space
                .get_prototype_of(step)
                .map_err(|_| Error::Heap)?;
        }
        Ok(None)
    }

    /// Reads a symbol-keyed property of an object, through its prototypes.
    pub(super) fn get_symbol(&self, key: &PropertyKey) -> Result<R, Error> {
        if let Some(proxy) = self.prototype_proxy_before(key)? {
            return proxy.proxy_get_with_receiver(key.clone(), R::Object(self.clone()));
        }
        let Root { realm, id, .. } = &*self.0;
        let value = realm
            .space
            .get(*id, key, *id)
            .map_err(|error| match error {
                ObjError::UnsupportedProxy => proxy::unsupported(),
                ObjError::ScriptAccessor { .. } => realm.accessor_call(error, false),
                _ => Error::Heap,
            })?;
        realm.load(value)
    }

    /// Fast `CreateDataProperty` (`op_put_by_val_direct`) for a canonical array
    /// index scalar on an ordinary `Array` (e.g. array literal initialization).
    pub(in crate::interpreter) fn put_direct_element(
        &self,
        key: Word,
        value: &R,
    ) -> Result<bool, Error> {
        let Some(index) = key
            .as_i32()
            .and_then(|n| u32::try_from(n).ok())
            .or_else(|| {
                let n = key.as_number()?;
                if n >= 0.0 && n <= f64::from(crate::property::MAX_ARRAY_INDEX) && n.fract() == 0.0
                {
                    Some(n as u32)
                } else {
                    None
                }
            })
        else {
            return Ok(false);
        };
        if self.is_proxy() || self.is_typed() || self.is_wasm() {
            return Ok(false);
        }
        let Root { realm, id, .. } = &*self.0;
        let cell = realm.store(value.clone())?;
        realm
            .space
            .define_own_array_element(*id, index, cell)
            .map_err(|_| Error::Heap)
    }

    /// A failed strict-mode write, sloppy writes being silent. `direct` is
    /// CreateDataProperty, which has no sloppy form.
    pub(in crate::interpreter) fn put_direct_units(
        &self,
        units: &[u16],
        value: R,
    ) -> Result<bool, Error> {
        if self.is_proxy() {
            return Ok(false);
        }
        thread_local! {
            static DIRECT_KEY: RefCell<PropertyKey> =
                const { RefCell::new(PropertyKey::String(Vec::new())) };
        }
        let Root { realm, id, .. } = &*self.0;
        let cell = realm.store(value)?;
        let descriptor =
            crate::property::Descriptor::data(Some(cell), Some(true), Some(true), Some(true));
        let outcome = DIRECT_KEY.with(|scratch| {
            if let Ok(mut key) = scratch.try_borrow_mut() {
                if let PropertyKey::String(buf) = &mut *key {
                    buf.clear();
                    buf.extend_from_slice(units);
                }
                realm.space.define_own_property(*id, &key, &descriptor)
            } else {
                let key = PropertyKey::string(units);
                realm.space.define_own_property(*id, &key, &descriptor)
            }
        });
        match outcome {
            Ok(()) => Ok(true),
            Err(ObjError::Define(error)) => {
                realm.refuse("TypeError", error.message());
                Err(Error::Property)
            }
            Err(ObjError::Array(crate::array::Error::LengthNotWritable)) => {
                realm.refuse(
                    "TypeError",
                    "Attempting to define numeric property on array with non-writable length property.",
                );
                Err(Error::Property)
            }
            Err(ObjError::TypeError(_)) => Err(Error::Property),
            Err(_) => Err(Error::Heap),
        }
    }

    pub(super) fn put(
        &self,
        key: PropertyKey,
        value: R,
        direct: bool,
        strict: bool,
    ) -> Result<(), Error> {
        if self.is_proxy() {
            if direct {
                return self.proxy_create_data_property(key, value);
            }
            return self.proxy_set(key, value, strict);
        }
        if !direct && self.typed_put(&key, &value, strict)? {
            return Ok(());
        }
        let Root { realm, id, .. } = &*self.0;
        let cell = realm.store(value)?;
        if direct {
            // `CreateDataPropertyOrThrow` reports why the definition was refused, as the
            // pinned engine does ("not extensible", "unconfigurable property").
            let descriptor =
                crate::property::Descriptor::data(Some(cell), Some(true), Some(true), Some(true));
            return match realm.space.define_own_property(*id, &key, &descriptor) {
                Ok(()) => Ok(()),
                Err(ObjError::Define(error)) => {
                    realm.refuse("TypeError", error.message());
                    Err(Error::Property)
                }
                // An element beyond the length of an array whose length cannot change.
                Err(ObjError::Array(crate::array::Error::LengthNotWritable)) => {
                    realm.refuse(
                        "TypeError",
                        "Attempting to define numeric property on array with non-writable length property.",
                    );
                    Err(Error::Property)
                }
                Err(_) => Err(Error::Property),
            };
        }
        self.set(key, cell, *id, strict)
    }

    pub(super) fn put_with_receiver(
        &self,
        key: PropertyKey,
        value: R,
        receiver: R,
        strict: bool,
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let cell = realm.store(value)?;
        let receiver = realm.store_with(receiver, false)?;
        self.set(key, cell, receiver, strict)
    }

    fn set(
        &self,
        key: PropertyKey,
        cell: Value,
        receiver: Value,
        strict: bool,
    ) -> Result<(), Error> {
        self.refuse_gc_object(gc_object::SET)?;
        let Root { realm, id, .. } = &*self.0;
        if receiver == *id
            && self
                .set_past_string_characters(&key, cell, strict)?
                .is_some()
        {
            return Ok(());
        }
        // An inherited proxy can intercept the store and a Wasm GC object
        // must reject it. A namespace refuses the store itself, and asking
        // a deferred one for the property would evaluate its module.
        if (realm.space.has_proxies() || realm.wasm.may_have_gc_objects())
            && !self.is_typed()
            && !realm
                .space
                .is_module_namespace(*id)
                .map_err(|_| Error::Heap)?
            && realm
                .space
                .get_own_property(*id, &key)
                .map_err(|_| Error::Heap)?
                .is_none()
            && let R::Object(receiver_object) = realm.load(receiver)?
        {
            let mut cursor = realm.space.get_prototype_of(*id).map_err(|_| Error::Heap)?;
            while let Some(step) = cursor {
                let R::Object(prototype) = realm.load(step)? else {
                    break;
                };
                if prototype.is_proxy() {
                    return prototype.proxy_set_with_receiver(
                        key.clone(),
                        realm.load(cell)?,
                        R::Object(receiver_object),
                        strict,
                    );
                }
                prototype.refuse_gc_object(gc_object::SET)?;
                if realm
                    .space
                    .get_own_property(step, &key)
                    .map_err(|_| Error::Heap)?
                    .is_some()
                {
                    break;
                }
                cursor = realm
                    .space
                    .get_prototype_of(step)
                    .map_err(|_| Error::Heap)?;
            }
        }
        let primitive_receiver = realm.stored_value_is_primitive_receiver(receiver);
        let result = if strict {
            realm
                .space
                .assign_or_throw_with_receiver(*id, &key, cell, receiver, primitive_receiver)
        } else {
            realm
                .space
                .set_with_receiver(*id, &key, cell, receiver, primitive_receiver)
                .map(|_| ())
        };
        match result {
            Ok(()) => Ok(()),
            Err(ObjError::ProxyReceiver) => realm
                .root(receiver)?
                .receiver_write(*id, key, realm.load(cell)?, strict)
                .map(drop),
            Err(error @ ObjError::ScriptAccessor { .. }) => Err(realm.accessor_call(error, false)),
            // An invalid array length throws in both modes.
            Err(ObjError::Array(error)) if error.js_name() == "RangeError" => {
                realm.refuse("RangeError", "Invalid array length");
                Err(Error::Property)
            }
            Err(ObjError::NotCallable) => Err(Error::Unsupported {
                offset: 0,
                opcode: "arguments.callee",
            }),
            Err(ObjError::TypeError(message)) => {
                realm.refuse("TypeError", message);
                Err(Error::Property)
            }
            Err(_) => Err(Error::Property),
        }
    }

    /// Whether conversion could run script. The ordinary Object.prototype
    /// conversion methods are safe on host paths that cannot enter script.
    pub(crate) fn has_conversion_hook(&self) -> Result<bool, Error> {
        Ok(self.has_custom_to_string()?
            || self.has_custom_value_of()?
            || self.has_to_primitive()?)
    }

    /// Whether this object, or a prototype, has a `Symbol.toPrimitive` member.
    pub(crate) fn has_to_primitive(&self) -> Result<bool, Error> {
        self.has_well_known(WellKnown::ToPrimitive)
    }

    /// Whether this object, or a prototype, has a member keyed by the
    /// well-known symbol `kind`.
    pub(crate) fn has_well_known(&self, kind: WellKnown) -> Result<bool, Error> {
        self.has(self.0.realm.well_known_key(kind).map_err(|_| Error::Heap)?)
    }

    pub(crate) fn has(&self, key: PropertyKey) -> Result<bool, Error> {
        if self.is_proxy() {
            return Err(proxy::unsupported());
        }
        if let Some(found) = self.typed_has(&key).or_else(|| self.wasm_has(&key)) {
            return Ok(found);
        }
        self.0
            .realm
            .space
            .has_property(self.0.id, &key)
            .map_err(|_| Error::Heap)
    }

    pub(super) fn delete(&self, key: PropertyKey) -> Result<bool, Error> {
        if self.is_proxy() {
            return Err(proxy::unsupported());
        }
        self.refuse_gc_object(gc_object::DELETE)?;
        self.before_argument_delete(&key)?;
        if let Some(removed) = self.typed_delete(&key) {
            return Ok(removed);
        }
        self.0
            .realm
            .space
            .delete(self.0.id, &key)
            .map_err(|_| Error::Heap)
    }
}

impl R {
    pub(super) fn object(&self) -> Result<&ObjectRef, Error> {
        if let R::Object(o) = self {
            Ok(o)
        } else {
            Err(Error::Property)
        }
    }

    pub(super) fn key(&self) -> Result<PropertyKey, Error> {
        match self {
            R::Object(o) if o.is_proxy() => Err(proxy::unsupported()),
            R::Object(o) if let Some(symbol) = o.wrapper_primitive()? => {
                symbol.symbol_id().map(PropertyKey::symbol)
            }
            R::Object(o) if let Some(primitive) = o.symbol_wrapper_ordinary(true)? => {
                primitive.key()
            }
            R::Object(o) if let Some(primitive) = o.boxed_primitive()? => primitive.key(),
            R::Object(o) if o.typed_text_too_long() => Err(Error::StringLimit),
            R::Object(o) if let Some(error) = o.out_of_bounds_view_error() => Err(error),
            R::Object(o)
                if o.date_value().is_none()
                    && o.0
                        .realm
                        .space
                        .array_length(o.0.id)
                        .map_err(|_| Error::Heap)?
                        .is_none() =>
            {
                Ok(PropertyKey::from(self.to_string()))
            }
            // An array or Date key needs ToString, which is not available.
            R::Object(_) => Err(Error::Property),
            R::String(s) => Ok(PropertyKey::string(s.as_ref())),
            R::Rope(_) => {
                let units = self.try_string_units(HOST_STRING_LIMIT)?;
                Ok(PropertyKey::string(&*units))
            }
            R::Scalar(word) if let Some(key) = index_key_of(*word) => Ok(key),
            R::Scalar(_) | R::BigInt(_) => Ok(PropertyKey::from(self.to_string())),
            R::Symbol(symbol) => symbol.symbol_id().map(PropertyKey::symbol),
            R::RegExp { .. } => Err(Error::Property),
        }
    }

    /// `ToPropertyKey` for the `in` operator.
    ///
    /// Unlike [`Self::key`], arrays and regular expressions contribute their
    /// intrinsic string forms. Objects whose conversion needs a user call are
    /// reported as unsupported rather than silently using a default string.
    pub(super) fn in_key(&self) -> Result<PropertyKey, Error> {
        match self {
            R::String(s) => Ok(PropertyKey::string(s.as_ref())),
            R::Rope(_) => {
                let units = self.try_string_units(HOST_STRING_LIMIT)?;
                Ok(PropertyKey::string(units.into_owned()))
            }
            R::Scalar(word) if let Some(key) = index_key_of(*word) => Ok(key),
            R::Scalar(_) | R::BigInt(_) => Ok(PropertyKey::from(self.to_string())),
            R::Symbol(symbol) => symbol.symbol_id().map(PropertyKey::symbol),
            R::Object(object) if let Some(symbol) = object.wrapper_primitive()? => {
                symbol.symbol_id().map(PropertyKey::symbol)
            }
            R::Object(object) if let Some(primitive) = object.boxed_primitive()? => {
                primitive.in_key()
            }
            R::Object(object) => {
                if object.date_value().is_some() || object.has_conversion_hook()? {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "op_in_by_val",
                    });
                }
                if let Some(text) = self.intrinsic_string()? {
                    let units = text.try_string_units(HOST_STRING_LIMIT)?;
                    return Ok(PropertyKey::string(units.into_owned()));
                }
                // An array left over after the intrinsic path has a custom
                // `join`; calling it needs the general call machinery.
                if self.is_array() {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "op_in_by_val",
                    });
                }
                Ok(PropertyKey::from(self.to_string()))
            }
            R::RegExp { .. } => Err(Error::Unsupported {
                offset: 0,
                opcode: "op_in_by_val",
            }),
        }
    }

    pub(super) fn get(&self, property: &R) -> Result<R, Error> {
        if let (R::Object(object), R::Scalar(word)) = (self, property)
            && let Some(value) = object.own_element(*word)?
        {
            return Ok(value);
        }
        let key = property.key()?;
        // A symbol reads every member from `Symbol.prototype`, with itself as
        // the receiver of a getter.
        if let R::Symbol(symbol) = self {
            return symbol.0.realm.read_primitive(self, &key);
        }
        // Another primitive reads a symbol-keyed member from its prototype,
        // which only the symbol itself can name the realm of.
        if let (R::Symbol(symbol), PropertyKey::Symbol(_)) = (property, &key)
            && !matches!(self, R::Object(_))
            && !self.as_scalar().is_some_and(Word::is_undefined_or_null)
            && !matches!(self, R::RegExp { .. })
        {
            return symbol.0.realm.read_primitive(self, &key);
        }
        match self {
            R::Object(o) => o.get_named(key),
            R::Symbol(_) => unreachable!("a symbol is read through Symbol.prototype"),
            R::String(s) if key == PropertyKey::from("length") => {
                Ok(Word::from_u32(s.len() as u32).into())
            }
            R::Rope(r) if key == PropertyKey::from("length") => {
                Ok(Word::from_u32(r.len() as u32).into())
            }
            R::String(s) => Ok(key
                .array_index()
                .and_then(|n| s.get(n as usize))
                .map(|unit| R::String(Arc::from([*unit])))
                .unwrap_or_else(|| Word::UNDEFINED.into())),
            R::Scalar(w) if !w.is_undefined_or_null() => Ok(Word::UNDEFINED.into()),
            R::BigInt(_) => Ok(Word::UNDEFINED.into()),
            R::Rope(r) => Ok(key
                .array_index()
                .and_then(|n| r.get(n as usize))
                .map(|unit| R::String(Arc::from([unit])))
                .unwrap_or_else(|| Word::UNDEFINED.into())),
            _ => Err(Error::Property),
        }
    }

    pub(super) fn delete_key(&self, key: PropertyKey) -> Result<bool, Error> {
        match self {
            R::Object(o) => o.delete(key),
            R::String(s) => Ok(key != PropertyKey::from("length")
                && key.array_index().is_none_or(|n| n as usize >= s.len())),
            R::Rope(r) => Ok(key != PropertyKey::from("length")
                && key.array_index().is_none_or(|n| n as usize >= r.len())),
            R::Scalar(w) if w.is_undefined_or_null() => Err(Error::Property),
            _ => Ok(true),
        }
    }
}

/// The array index a number names, when it names one.
fn array_slot(key: Word) -> Option<u32> {
    super::string_fast_path::scalar_array_index(key)
        .and_then(|index| u32::try_from(index).ok())
        .filter(|&index| index < u32::MAX)
}

/// The key of a number that is a `u32`: its decimal digits.
fn index_key_of(key: Word) -> Option<PropertyKey> {
    let mut rest = u32::try_from(super::string_fast_path::scalar_array_index(key)?).ok()?;
    let mut digits = [0u16; 10];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = u16::from(b'0') + (rest % 10) as u16;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    Some(PropertyKey::string(&digits[start..]))
}

// Ordinals follow Source/JavaScriptCore/runtime/ErrorType.h at the pin.
// See WEBKIT-LICENSES for the original notice. AggregateError and
// SuppressedError have different constructor signatures.
pub(crate) const ERROR_NAMES: [&str; 7] = [
    "Error",
    "EvalError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "TypeError",
    "URIError",
];
// WebAssembly exceptions inherit from Error but their constructors are
// namespaced. Keep their names out of the compiler's global bindings.
const WASM_ERRORS: [&str; 4] = ["CompileError", "LinkError", "RuntimeError", "SuspendError"];
pub(crate) const AGGREGATE_ERROR: usize = ERROR_NAMES.len() + WASM_ERRORS.len();
pub(crate) const SUPPRESSED_ERROR: usize = AGGREGATE_ERROR + 1;
pub(crate) const ERROR_KIND_COUNT: usize = SUPPRESSED_ERROR + 1;

pub(crate) fn is_error_global(name: &str) -> bool {
    ERROR_NAMES.contains(&name) || matches!(name, "AggregateError" | "SuppressedError")
}

pub(crate) fn error_kinds() -> impl Iterator<Item = &'static str> {
    ERROR_NAMES
        .into_iter()
        .chain(WASM_ERRORS)
        .chain(["AggregateError", "SuppressedError"])
}

impl Realm {
    // Read only an own numeric data property. A stack capture must never
    // enter a user getter while walking active frames.
    pub(in crate::interpreter) fn trace_limit(self: &Rc<Self>) -> Result<usize, Error> {
        let constructor = self.prototypes()?.error_constructors[0];
        let limit = self
            .space
            .get_own_property(constructor, &"stackTraceLimit".into())
            .map_err(|_| Error::Heap)?;
        Ok(match limit.and_then(|d| d.value().copied()) {
            Some(Value::Scalar(n)) => n.as_number().unwrap_or_default() as usize,
            _ => 0,
        })
    }

    pub(super) fn exception(self: &Rc<Self>, name: &'static str, message: R) -> Result<R, Error> {
        let kind = error_kinds().position(|n| n == name).unwrap_or(0);
        let message = match message {
            R::Object(_) => return Err(Error::Property),
            R::Scalar(w) if w.is_undefined() => None,
            other => Some(other.to_js_string()),
        };
        // As natively, no WebAssembly handler catches the engine's stack
        // overflow and out of memory errors.
        let fatal = name == "RangeError"
            && message.as_ref().is_some_and(|text| {
                let text = text.to_string();
                text == "Maximum call stack size exceeded." || text.starts_with("Out of memory")
            });
        let value = self.error_object(kind, message, None)?;
        if fatal {
            self.wasm.bypass_handlers(value.object()?.identity());
        }
        Ok(value)
    }

    /// Creates an Error instance with the shared prototype for `kind`.
    pub(super) fn error_object(
        self: &Rc<Self>,
        kind: usize,
        message: Option<R>,
        cause: Option<R>,
    ) -> Result<R, Error> {
        let prototype = *self.prototypes()?.errors.get(kind).ok_or(Error::Property)?;
        let value = self.new_error(prototype)?;
        let object = value.object()?;
        for (key, item) in [("message", message), ("cause", cause)] {
            let Some(item) = item else { continue };
            let cell = self.store(item)?;
            let descriptor =
                crate::property::Descriptor::data(Some(cell), Some(true), Some(false), Some(true));
            self.space
                .define_own_property(object.0.id, &key.into(), &descriptor)
                .map_err(|_| Error::Property)?;
        }
        if self.traces_errors() {
            let limit = self.trace_limit()?;
            if limit != 0 {
                self.pending_traces
                    .borrow_mut()
                    .push((Rc::downgrade(&object.0), limit));
            }
        }
        Ok(value)
    }

    pub(super) fn pending_trace(&self) -> Option<(R, usize)> {
        while let Some((weak, limit)) = self.pending_traces.borrow_mut().pop() {
            if let Some(root) = weak.upgrade() {
                return Some((R::Object(ObjectRef(root)), limit));
            }
        }
        None
    }

    fn new_error(self: &Rc<Self>, prototype: Value) -> Result<R, Error> {
        let value = self.create_with_prototype(prototype)?;
        self.errors.borrow_mut().insert(value.object()?.identity());
        Ok(value)
    }

    pub(super) fn create_with_prototype(self: &Rc<Self>, prototype: Value) -> Result<R, Error> {
        self.collect()?;
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }
}

impl ObjectRef {
    pub(crate) fn is_error(&self) -> bool {
        self.0.realm.errors.borrow().contains(&self.0.id)
    }

    // A snapshot may omit callable members only from a pristine prototype
    // in its own realm. A foreign intrinsic with the same name is distinct.
    pub(crate) fn pristine_error_member(&self, key: &str, index: usize, value: &R) -> bool {
        let Some(roots) = self.0.realm.prototypes.get() else {
            return false;
        };
        let expected = match key {
            "toString" if index == 0 => roots.error_to_string,
            "constructor" => roots.error_constructors[index],
            _ => return false,
        };
        matches!(value, R::Object(o) if o.identity() == expected)
    }

    // Keep the tag as a JS string. Formatting it as Rust text here would
    // replace lone surrogates before comparisons or concatenation.
    fn string_tag(&self) -> Result<Option<R>, Error> {
        let realm = &self.0.realm;
        let key = realm
            .well_known_key(WellKnown::ToStringTag)
            .map_err(|_| Error::Heap)?;
        let mut current = Some(self.0.id);
        while let Some(id) = current {
            match realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    let value = realm.load(value)?;
                    return Ok(value.string_len().is_some().then_some(value));
                }
                Some(Property::Accessor { .. }) => {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "Symbol.toStringTag getter",
                    });
                }
                None => current = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?,
            }
        }
        Ok(None)
    }

    /// Called only after ruling out conversion hooks and specialized string methods.
    pub(super) fn tagged_object_string(&self) -> Result<Option<R>, Error> {
        if self.is_callback() || self.date_value().is_some() || self.is_array()? {
            return Ok(None);
        }
        let Some(tag) = self.string_tag()? else {
            return Ok(None);
        };
        if !Runtime::new(&self.0.realm).inherits_object_prototype(self)? {
            return Ok(None);
        }
        Ok(Some(
            R::text("[object ").concat(&tag)?.concat(&R::text("]"))?,
        ))
    }

    pub(super) fn display(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(text) = self.typed_join().or_else(|| self.wasm_display()) {
            return f.write_str(&text);
        }
        if let Ok(Some(tag)) = self.string_tag() {
            return write!(f, "[object {tag}]");
        }
        if self.date_value().is_some() {
            // Local time needs a zone, which formatting has no access to.
            return f.write_str("[object Date]");
        }
        if self.is_arguments() {
            return f.write_str("[object Arguments]");
        }
        if !self.0.realm.errors.borrow().contains(&self.0.id) {
            return f.write_str("[object Object]");
        }
        let field =
            |key: &str, default: &str| match self.get(&key.encode_utf16().collect::<Vec<_>>()) {
                Ok(R::Object(_)) => "[object Object]".to_owned(),
                Ok(R::Scalar(w)) if w.is_undefined() => default.to_owned(),
                Ok(x) => x.to_string(),
                Err(_) => default.to_owned(),
            };
        let name = field("name", "Error");
        let message = field("message", "");
        if name.is_empty() {
            f.write_str(&message)
        } else if message.is_empty() {
            f.write_str(&name)
        } else {
            write!(f, "{name}: {message}")
        }
    }
}

/// The guarded result of one cached property read.
pub(crate) enum CachedGet {
    /// The value of a plain data property.
    Value {
        holder: crate::inline_cache::Holder,
        value: R,
    },
    /// Every guarded prototype was searched and the property is absent.
    Absent,
    /// The site must use the ordinary property algorithm.
    Slow(crate::inline_cache::SlowReason),
    /// The receiver is not an ordinary object this cache models.
    Ineligible,
}

/// The guarded result of one cached own data property write.
pub(crate) enum CachedPut {
    /// The write replaced an existing own writable data property.
    Wrote,
    /// The site must use the ordinary property algorithm.
    Slow(crate::inline_cache::SlowReason),
    /// The receiver is not an ordinary object this cache models.
    Ineligible,
}

/// The guarded result of one cached presence check.
pub(crate) enum CachedIn {
    /// A data or accessor property exists at this holder.
    Present(crate::inline_cache::Holder),
    /// Every guarded prototype was searched and the property is absent.
    Absent,
    /// The site must use the ordinary `in` algorithm.
    Slow(crate::inline_cache::SlowReason),
    /// The receiver is not an ordinary object this cache models.
    Ineligible,
}

impl Realm {
    /// The receivers this shape cache can decide without running script: an
    /// ordinary object whose named properties live in its structure. Proxies,
    /// typed views, callbacks, arguments, wrappers and Wasm objects have
    /// separate internal slots.
    fn ordinary_for_cache(base: &R) -> Option<&ObjectRef> {
        let R::Object(object) = base else {
            return None;
        };
        if object.is_proxy()
            || object.is_bound()
            || object.is_callback()
            || object.is_arguments()
            || object.is_primitive_wrapper()
            || object.typed_slot().is_some()
            || object.is_wasm()
        {
            return None;
        }
        Some(object)
    }

    /// The receiver of a cached access of `key`, when its slots answer as the
    /// ordinary algorithm would. A proxy, typed or WebAssembly object answers
    /// outside its shape. Numeric keys, and the `name` and `length` of anything
    /// but an array, keep the full list of exclusions above: functions,
    /// arguments and primitive wrappers treat them specially. Probing those
    /// side tables costs far more than the guarded slot read, so other names
    /// skip it.
    fn cacheable<'a>(base: &'a R, key: &crate::property::PropertyKey) -> Option<&'a ObjectRef> {
        let R::Object(object) = base else {
            return None;
        };
        let special = crate::objects::may_be_numeric(key)
            || key.as_string().is_some_and(|units| {
                ["name", "length"]
                    .iter()
                    .any(|name| units.iter().copied().eq(name.encode_utf16()))
            }) && !object.has_array_storage();
        if special {
            return Self::ordinary_for_cache(base);
        }
        (!object.is_proxy() && object.typed_slot().is_none() && !object.is_wasm()).then_some(object)
    }

    /// Revalidates any recorded own-data receiver case against `base` and
    /// returns the slot value for the one case whose shape is current.
    ///
    /// At most one case can match one receiver shape, and the cases are
    /// bounded by the site's polymorphic capacity. The caller still performs
    /// the access itself, so this only reads ordinary data slots.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn own_receiver_snapshot(
        self: &Rc<Self>,
        base: &R,
        cache: &crate::inline_cache::PropertyInlineCache,
    ) -> Result<Option<R>, Error> {
        if Self::cacheable(base, cache.key()).is_none() {
            return Ok(None);
        }
        for hit in cache.own_receiver_hits() {
            if let Some(value) = self.monomorphic_get(base, hit)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    /// Revalidates a receiver and proves its slot is an own writable data
    /// property. Returns the hit to replay a store, never a value or pointer.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn own_receiver_store_plan(
        self: &Rc<Self>,
        base: &R,
        cache: &crate::inline_cache::PropertyInlineCache,
    ) -> Result<Option<crate::inline_cache::MonoReceiverHit>, Error> {
        if Self::cacheable(base, cache.key()).is_none() {
            return Ok(None);
        }
        let R::Object(object) = base else {
            return Ok(None);
        };
        for hit in cache.own_receiver_hits() {
            if let Some(true) = self
                .space
                .monomorphic_receiver_writable(object.identity(), hit)
                .map_err(|_| Error::Heap)?
            {
                return Ok(Some(hit));
            }
        }
        Ok(None)
    }

    /// Replays one scalar store through the validated own-slot path.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn own_receiver_put(
        self: &Rc<Self>,
        base: &R,
        hit: crate::inline_cache::MonoReceiverHit,
        value: R,
    ) -> Result<bool, Error> {
        Ok(self.monomorphic_put(base, hit, value)?.unwrap_or(false))
    }

    fn is_array_length_key(key: &crate::property::PropertyKey) -> bool {
        key.as_string().is_some_and(|units| {
            units.len() == 6 && units.iter().copied().eq("length".encode_utf16())
        })
    }

    fn monomorphic_get(
        self: &Rc<Self>,
        base: &R,
        hit: crate::inline_cache::MonoReceiverHit,
    ) -> Result<Option<R>, Error> {
        let R::Object(object) = base else {
            return Ok(None);
        };
        let Some(value) = self
            .space
            .monomorphic_receiver_get(object.identity(), hit)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        Ok(Some(self.load(value)?))
    }

    fn monomorphic_put(
        self: &Rc<Self>,
        base: &R,
        hit: crate::inline_cache::MonoReceiverHit,
        value: R,
    ) -> Result<Option<bool>, Error> {
        let R::Object(object) = base else {
            return Ok(None);
        };
        let cell = self.store(value)?;
        let wrote = self
            .space
            .monomorphic_receiver_put(object.identity(), hit, cell)
            .map_err(|_| Error::Heap)?;
        Ok(Some(wrote))
    }

    fn monomorphic_in(
        self: &Rc<Self>,
        base: &R,
        hit: crate::inline_cache::MonoReceiverHit,
    ) -> Result<Option<bool>, Error> {
        let R::Object(object) = base else {
            return Ok(None);
        };
        self.space
            .monomorphic_receiver_present(object.identity(), hit)
            .map_err(|_| Error::Heap)
    }

    /// Guarded ordinary-object property read via [`crate::inline_cache::PropertyInlineCache`]
    /// and [`crate::objects::ObjectSpace`]'s live [`crate::shapes::ShapeGraph`].
    ///
    /// This never invokes a getter or a proxy trap: receivers outside the
    /// ordinary data-property model are reported as [`CachedGet::Ineligible`]
    /// or a [`CachedGet::Slow`] reason before any effect.
    pub(crate) fn cached_get(
        self: &Rc<Self>,
        base: &R,
        key: &crate::property::PropertyKey,
        cache: &mut crate::inline_cache::PropertyInlineCache,
        scratch: &mut crate::objects::PropertyCacheScratch,
    ) -> Result<(CachedGet, bool), Error> {
        use crate::inline_cache::Decision;

        let Some(object) = Self::cacheable(base, key) else {
            return Ok((CachedGet::Ineligible, false));
        };
        if cache.key() == key {
            let mut fast = None;
            for hit in cache.own_receiver_hits() {
                if let Some(value) = self.monomorphic_get(base, hit)? {
                    fast = Some(value);
                    break;
                }
            }
            if let Some(value) = fast {
                cache.record_fast_hit();
                return Ok((
                    CachedGet::Value {
                        holder: crate::inline_cache::Holder::Receiver,
                        value,
                    },
                    false,
                ));
            }
        }
        if Self::is_array_length_key(key)
            && object.is_array()?
            && let Some(value) = self
                .space
                .read_cached_array_length(object.identity())
                .map_err(|_| Error::Heap)?
        {
            return Ok((
                CachedGet::Value {
                    holder: crate::inline_cache::Holder::Receiver,
                    value: self.load(value)?,
                },
                false,
            ));
        }
        if let Some(index) = key.array_index()
            && object.is_array()?
        {
            let outcome = match self
                .space
                .cached_array_element(object.0.id, index)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => CachedGet::Value {
                    holder: crate::inline_cache::Holder::Receiver,
                    value: self.load(value)?,
                },
                Some(Property::Accessor { .. }) => {
                    CachedGet::Slow(crate::inline_cache::SlowReason::Accessor)
                }
                None => CachedGet::Slow(crate::inline_cache::SlowReason::StaleSnapshot),
            };
            return Ok((outcome, false));
        }
        let (decision, holder, invalidated) = self
            .space
            .property_cache_decide(object.0.id, key, cache, scratch)
            .map_err(|_| Error::Heap)?;
        match decision {
            Decision::Hit {
                holder: found,
                offset,
            } => {
                let Some(holder) = holder else {
                    return Ok((
                        CachedGet::Slow(crate::inline_cache::SlowReason::StaleSnapshot),
                        invalidated,
                    ));
                };
                let Some(val) = self
                    .space
                    .read_cached_data_property(holder, offset)
                    .map_err(|_| Error::Heap)?
                else {
                    return Ok((
                        CachedGet::Slow(crate::inline_cache::SlowReason::StaleSnapshot),
                        invalidated,
                    ));
                };
                Ok((
                    CachedGet::Value {
                        holder: found,
                        value: self.load(val)?,
                    },
                    invalidated,
                ))
            }
            Decision::Absent => {
                if let Some(units) = key.as_string()
                    && object.check_buffer_prototype(units).is_err()
                {
                    return Ok((CachedGet::Ineligible, invalidated));
                }
                Ok((CachedGet::Absent, invalidated))
            }
            Decision::Slow(reason) => Ok((CachedGet::Slow(reason), invalidated)),
        }
    }

    /// Guarded ordinary-object presence check for the `in` operator. Accessors
    /// count as present but are never invoked, so this can use a cache case
    /// that a read must treat as slow.
    pub(crate) fn cached_in(
        self: &Rc<Self>,
        base: &R,
        key: &crate::property::PropertyKey,
        cache: &mut crate::inline_cache::PropertyInlineCache,
        scratch: &mut crate::objects::PropertyCacheScratch,
    ) -> Result<(CachedIn, bool), Error> {
        use crate::inline_cache::Decision;

        let Some(object) = Self::cacheable(base, key) else {
            return Ok((CachedIn::Ineligible, false));
        };
        if cache.key() == key {
            let mut present = false;
            for hit in cache.own_receiver_hits() {
                if let Some(true) = self.monomorphic_in(base, hit)? {
                    present = true;
                    break;
                }
            }
            if present {
                cache.record_fast_hit();
                return Ok((
                    CachedIn::Present(crate::inline_cache::Holder::Receiver),
                    false,
                ));
            }
        }
        if let Some(index) = key.array_index()
            && object.is_array()?
        {
            let outcome = match self
                .space
                .cached_array_element(object.0.id, index)
                .map_err(|_| Error::Heap)?
            {
                Some(_) => CachedIn::Present(crate::inline_cache::Holder::Receiver),
                None => CachedIn::Slow(crate::inline_cache::SlowReason::StaleSnapshot),
            };
            return Ok((outcome, false));
        }
        let (decision, _holder, invalidated) = self
            .space
            .property_cache_decide(object.0.id, key, cache, scratch)
            .map_err(|_| Error::Heap)?;
        let outcome = match decision {
            Decision::Hit { holder, .. } => CachedIn::Present(holder),
            Decision::Absent => CachedIn::Absent,
            Decision::Slow(reason) => CachedIn::Slow(reason),
        };
        Ok((outcome, invalidated))
    }

    /// Side-effect-free plain data property lookup for hoisted Baseline entry site
    /// facts. Returns `Ok(Some(value))` only when `base` is an ordinary non-proxy
    /// object and `name` resolves to an existing plain data property with no
    /// proxies or accessors along the prototype chain.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_plain_data_property(
        self: &Rc<Self>,
        base: &R,
        name: &str,
    ) -> Result<Option<R>, Error> {
        let R::Object(object) = base else {
            return Ok(None);
        };
        if object.is_proxy()
            || object.is_bound()
            || object.is_callback()
            || object.is_arguments()
            || object.is_primitive_wrapper()
            || object.typed_slot().is_some()
            || object.is_wasm()
        {
            return Ok(None);
        }
        let key = crate::property::PropertyKey::from(name);
        let Some(val) = self
            .space
            .read_plain_data_property(object.0.id, &key)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        Ok(Some(self.load(val)?))
    }

    /// Guarded ordinary-object own writable data property write via
    /// [`crate::inline_cache::PropertyInlineCache`] and `Vm::write`.
    ///
    /// Only an existing own writable data property is written. Setters,
    /// read-only properties, prototype stores and shape transitions are
    /// reported before any effect so the ordinary algorithm runs once.
    pub(crate) fn cached_put(
        self: &Rc<Self>,
        base: &R,
        key: &crate::property::PropertyKey,
        value: R,
        cache: &mut crate::inline_cache::PropertyInlineCache,
        scratch: &mut crate::objects::PropertyCacheScratch,
    ) -> Result<(CachedPut, bool), Error> {
        use crate::inline_cache::{Decision, Holder, SlowReason};

        let Some(object) = Self::cacheable(base, key) else {
            return Ok((CachedPut::Ineligible, false));
        };
        if cache.key() == key {
            let mut wrote = false;
            for hit in cache.own_receiver_hits() {
                if let Some(true) = self.monomorphic_put(base, hit, value.clone())? {
                    wrote = true;
                    break;
                }
            }
            if wrote {
                cache.record_fast_hit();
                return Ok((CachedPut::Wrote, false));
            }
        }
        if let Some(index) = key.array_index()
            && object.is_array()?
        {
            use crate::inline_cache::SlowReason;
            let outcome = match self
                .space
                .cached_array_element(object.0.id, index)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { writable: true, .. }) => {
                    if self
                        .space
                        .cached_array_element_put(object.0.id, index, self.store(value)?)
                        .map_err(|_| Error::Heap)?
                    {
                        CachedPut::Wrote
                    } else {
                        CachedPut::Slow(SlowReason::StaleSnapshot)
                    }
                }
                Some(Property::Data {
                    writable: false, ..
                }) => CachedPut::Slow(SlowReason::ReadOnly),
                Some(Property::Accessor { .. }) => CachedPut::Slow(SlowReason::Accessor),
                None => CachedPut::Slow(SlowReason::StoreNewProperty),
            };
            return Ok((outcome, false));
        }
        let (decision, holder, invalidated) = self
            .space
            .property_cache_decide(object.0.id, key, cache, scratch)
            .map_err(|_| Error::Heap)?;
        match decision {
            Decision::Hit {
                holder: Holder::Receiver,
                offset,
            } => {
                let Some(holder) = holder else {
                    return Ok((CachedPut::Slow(SlowReason::StaleSnapshot), invalidated));
                };
                let cell = self.store(value)?;
                let wrote = self
                    .space
                    .write_cached_data_property(holder, offset, cell)
                    .map_err(|_| Error::Heap)?;
                if wrote {
                    Ok((CachedPut::Wrote, invalidated))
                } else {
                    Ok((CachedPut::Slow(SlowReason::StaleSnapshot), invalidated))
                }
            }
            Decision::Hit {
                holder: Holder::Prototype { .. },
                ..
            } => Ok((CachedPut::Slow(SlowReason::StoreOnPrototype), invalidated)),
            Decision::Absent => Ok((CachedPut::Slow(SlowReason::StoreNewProperty), invalidated)),
            Decision::Slow(reason) => Ok((CachedPut::Slow(reason), invalidated)),
        }
    }

    /// Lends the realm's scratch vectors to one compiled-tier decision, which
    /// records its prototypes into `roots`.
    #[cfg(feature = "baseline-jit")]
    fn with_cache_scratch<T>(
        &self,
        roots: &Rc<crate::baseline::weak::Dependencies>,
        action: impl FnOnce(&mut crate::objects::PropertyCacheScratch) -> T,
    ) -> T {
        let mut scratch = self.cache_scratch.take();
        scratch.set_dependencies(Some(Rc::clone(roots)));
        let result = action(&mut scratch);
        scratch.set_dependencies(None);
        self.cache_scratch.set(scratch);
        result
    }

    /// Baseline wrapper: `(Some(value), invalidated)` on a hit or guarded
    /// absence, `(None, invalidated)` on the slow path.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_cached_get(
        self: &Rc<Self>,
        base: &R,
        cache: &mut crate::inline_cache::PropertyInlineCache,
        roots: &Rc<crate::baseline::weak::Dependencies>,
    ) -> Result<(Option<R>, bool), Error> {
        let key = cache.shared_key();
        let (outcome, invalidated) =
            self.with_cache_scratch(roots, |scratch| self.cached_get(base, &key, cache, scratch))?;
        Ok((
            match outcome {
                CachedGet::Value { value, .. } => Some(value),
                CachedGet::Absent => Some(R::Scalar(Word::UNDEFINED)),
                CachedGet::Slow(_) | CachedGet::Ineligible => None,
            },
            invalidated,
        ))
    }

    /// Baseline wrapper for [`Self::cached_put`].
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_cached_put(
        self: &Rc<Self>,
        base: &R,
        value: R,
        cache: &mut crate::inline_cache::PropertyInlineCache,
        roots: &Rc<crate::baseline::weak::Dependencies>,
    ) -> Result<(bool, bool), Error> {
        let key = cache.shared_key();
        let (outcome, invalidated) = self.with_cache_scratch(roots, |scratch| {
            self.cached_put(base, &key, value, cache, scratch)
        })?;
        Ok((matches!(outcome, CachedPut::Wrote), invalidated))
    }
}

impl Realm {
    pub(super) fn is_exotic_indexed_cell(self: &Rc<Self>, cell: Value) -> bool {
        // The two intrinsic prototypes are created as an ordinary object
        // and an array. Neither can acquire wrapper, typed-array, arguments
        // or Wasm internal slots. The caller still checks the live indexed
        // properties, array elements and next prototype on every walk.
        if let Some(roots) = self.prototypes.get()
            && (cell == roots.object || cell == roots.array)
        {
            return false;
        }
        self.is_boxed(cell)
            || self.wrapped_cell(cell).is_some()
            || self.typed.contains(cell)
            || self.arguments.borrow().contains_key(&cell)
            || self.wasm.contains(cell)
    }

    fn ordinary_array_object<'a>(&self, base: &'a R) -> Option<&'a ObjectRef> {
        let R::Object(object) = base else {
            return None;
        };
        if object.is_proxy()
            || object.is_bound()
            || object.is_callback()
            || object.is_arguments()
            || object.is_primitive_wrapper()
            || object.typed_slot().is_some()
            || object.is_wasm()
        {
            return None;
        }
        Some(object)
    }

    /// Guarded read of an ordinary `Array`'s own non-configurable `length`.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_cached_array_length(self: &Rc<Self>, base: &R) -> Result<Option<R>, Error> {
        let Some(object) = self.ordinary_array_object(base) else {
            return Ok(None);
        };
        let Some(val) = self
            .space
            .read_cached_array_length(object.0.id)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        Ok(Some(self.load(val)?))
    }

    /// Guarded read of an ordinary `Array` element at canonical array `index`.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_cached_array_get(
        self: &Rc<Self>,
        base: &R,
        index: u32,
    ) -> Result<crate::objects::ArrayReadOutcome, Error> {
        use crate::objects::ArrayReadOutcome;

        let Some(object) = self.ordinary_array_object(base) else {
            return Ok(ArrayReadOutcome::NotArray);
        };
        self.space
            .try_read_array_element(object.0.id, index, |cell| self.is_exotic_indexed_cell(cell))
            .map_err(|_| Error::Heap)
    }

    /// Materialize a [`crate::handles::Value`] returned by [`Self::try_cached_array_get`].
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn load_cached_value(self: &Rc<Self>, value: Value) -> Result<R, Error> {
        self.load(value)
    }

    /// Guarded write of an ordinary `Array` element at canonical array `index`.
    ///
    /// Overwrites existing writable own data elements or performs a dense fill/append
    /// (`index <= length`) when the receiver is extensible, `length` is writable on append,
    /// and the entire prototype chain is provably free of indexed properties and exotic objects.
    pub(crate) fn try_direct_array_push(
        self: &Rc<Self>,
        receiver: &R,
        args: &[R],
    ) -> Result<Option<u32>, Error> {
        use crate::objects::ArrayWritePlan;
        let Some(object) = self.ordinary_array_object(receiver) else {
            return Ok(None);
        };
        if let [single] = args {
            let cell = self.store(single.clone())?;
            return self
                .space
                .try_fast_array_push_one(object.0.id, cell, |id| self.is_exotic_indexed_cell(id))
                .map_err(|_| Error::Heap);
        }
        let Some(length) = self
            .space
            .array_length(object.0.id)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        let Ok(count) = u32::try_from(args.len()) else {
            return Ok(None);
        };
        let Some(new_length) = length.checked_add(count) else {
            return Ok(None);
        };
        if args.is_empty() {
            // Even a 0-arg push must verify `length` is writable.
            let plan = self
                .space
                .plan_fast_array_write(object.0.id, length, |cell| {
                    self.is_exotic_indexed_cell(cell)
                })
                .map_err(|_| Error::Heap)?;
            return Ok(matches!(
                plan,
                ArrayWritePlan::OverwriteWritable | ArrayWritePlan::AppendOrFill
            )
            .then_some(length));
        }
        if new_length - 1 > crate::property::MAX_ARRAY_INDEX {
            return Ok(None);
        }
        // Check that appending at `length` is a valid dense write (extensible,
        // writable length, clean prototype chain) before mutating anything so
        // partial effects can never leak on fallback.
        let plan = self
            .space
            .plan_fast_array_write(object.0.id, length, |cell| {
                self.is_exotic_indexed_cell(cell)
            })
            .map_err(|_| Error::Heap)?;
        if !matches!(
            plan,
            ArrayWritePlan::OverwriteWritable | ArrayWritePlan::AppendOrFill
        ) {
            return Ok(None);
        }
        for (offset, value) in args.iter().enumerate() {
            let cell = self.store(value.clone())?;
            let wrote = self
                .space
                .commit_fast_array_write(object.0.id, length + offset as u32, cell)
                .map_err(|_| Error::Heap)?;
            if !wrote {
                return Err(Error::Heap);
            }
        }
        Ok(Some(new_length))
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn try_cached_array_put(
        self: &Rc<Self>,
        base: &R,
        index: u32,
        value: R,
    ) -> Result<crate::objects::ArrayWritePlan, Error> {
        use crate::objects::ArrayWritePlan;

        let Some(object) = self.ordinary_array_object(base) else {
            return Ok(ArrayWritePlan::NotArray);
        };
        let plan = self
            .space
            .plan_fast_array_write(object.0.id, index, |cell| self.is_exotic_indexed_cell(cell))
            .map_err(|_| Error::Heap)?;
        match plan {
            ArrayWritePlan::OverwriteWritable | ArrayWritePlan::AppendOrFill => {
                let cell = self.store(value)?;
                let wrote = self
                    .space
                    .commit_fast_array_write(object.0.id, index, cell)
                    .map_err(|_| Error::Heap)?;
                if wrote {
                    Ok(plan)
                } else {
                    Ok(ArrayWritePlan::Invalidated)
                }
            }
            other => Ok(other),
        }
    }
}

#[cfg(test)]
mod date_tests {
    use super::*;

    // A Date's slot follows its cell: it survives while a reference or an edge keeps the
    // cell live, and a collection drops it once the cell is dead.
    #[test]
    fn date_slots_are_dropped_with_dead_cells() {
        let realm = Rc::new(Realm::default());
        let kept = realm.create(None).unwrap();
        kept.object().unwrap().set_date_value(42.0);
        let holder = realm.create(None).unwrap();
        {
            let inner = realm.create(None).unwrap();
            inner.object().unwrap().set_date_value(7.0);
            holder
                .object()
                .unwrap()
                .put(PropertyKey::from("d"), inner, true, false)
                .unwrap();
        }
        for i in 0..40_000 {
            let dead = realm.create(None).unwrap();
            dead.object().unwrap().set_date_value(f64::from(i));
        }
        let live = realm.dates.len();
        assert!(live < 40_000, "{live} slots after the churn");
        assert_eq!(kept.date_value(), Some(42.0));
        let inner = holder
            .object()
            .unwrap()
            .get(&"d".encode_utf16().collect::<Vec<_>>());
        assert_eq!(inner.unwrap().date_value(), Some(7.0));
    }
}

#[cfg(test)]
mod safepoints;
#[cfg(test)]
mod eden_tests {
    use super::*;
    use crate::heap::CollectionScope;

    #[test]
    fn minor_collections_prune_dead_metadata_without_discarding_survivors() {
        for count in [1, 129] {
            let realm = Rc::new(Realm::default());
            let runtime = Runtime::new(&realm);
            let kept = realm.create(None).unwrap();
            let id = kept.object().unwrap().identity();
            realm.errors.borrow_mut().insert(id);
            runtime.collect_garbage(CollectionScope::Full).unwrap();
            for _ in 0..count {
                let dead = realm.create(None).unwrap();
                let dead_id = dead.object().unwrap().identity();
                realm.errors.borrow_mut().insert(dead_id);
                realm.raw_json.borrow_mut().insert(dead_id, Arc::from([42]));
            }
            runtime.collect_garbage(CollectionScope::Eden).unwrap();
            assert!(realm.raw_json.borrow().is_empty());
            assert_eq!(realm.errors.borrow().len(), 1);
            assert!(realm.errors.borrow().contains(&id));
            drop(kept);
            runtime.collect_garbage(CollectionScope::Eden).unwrap();
            assert!(realm.errors.borrow().contains(&id));
            runtime.collect_garbage(CollectionScope::Full).unwrap();
            assert!(realm.errors.borrow().is_empty());
            realm.space.vm().verify().unwrap();
        }
    }
}

#[cfg(test)]
#[test]
fn embedded_realms_do_not_share_non_atomic_callbacks() {
    let a = Rc::new(Realm::default());
    let b = Rc::new(Realm::default());
    for r in [&a, &b] {
        r.global_this().unwrap();
    }
    for (left, right) in [
        (&a.accessor_callback, &b.accessor_callback),
        (&a.not_callable_callback, &b.not_callable_callback),
    ] {
        assert!(!Rc::ptr_eq(left.get().unwrap(), right.get().unwrap()));
    }
}
