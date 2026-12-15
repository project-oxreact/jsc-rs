// SPDX-License-Identifier: BSD-3-Clause
//! The interpreter realm and its roots stay on the evaluating thread. Edges
//! in the published graph are group tokens, so even cycles drop iteratively.

use super::{
    Entry, Failure, OpaqueJSContext, RuntimeValue, Value, ValueBits, Values, fresh_id,
    register_immediate,
};
use crate::{handles, interpreter::ObjectRef, property::PropertyKey};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

mod coerce;
pub(in crate::embedding) use coerce::SYMBOL_TO_STRING;
mod compare;
pub(in crate::embedding) mod constructor;
mod date;
mod error;
pub(in crate::embedding) mod function;
mod json;
pub(super) mod live;
mod mutation;
pub(in crate::embedding) mod private;
mod prototypes;
mod regexp;
mod script_function;
mod script_proxy;
pub(in crate::embedding) mod typed;
use mutation::Slot;
pub(super) use prototypes::Prototypes;
use prototypes::{Chain, Field};

const MAX_OBJECTS: usize = 4096;
pub(in crate::embedding) const MAX_PROPERTIES: usize = 16_384;
pub(in crate::embedding) const MAX_UNITS: usize = 1 << 20;

// A retained VM cell has a stable brand, but its payload can change.
// Only graphs detached from their original VM carry a copy of the slot.
#[derive(Clone, Copy, Debug)]
pub(in crate::embedding) enum InternalSlot<T> {
    Live,
    Detached(T),
}

/// Keep the order supplied by own_keys or the JSON parser. Hash iteration
/// cannot reproduce the creation order of non-index keys.
#[derive(Clone, Debug, Default)]
pub(in crate::embedding) struct Properties {
    prototype: Option<usize>,
    global: bool,
    live_owner: Option<usize>,
    script_function: bool,
    /// A script's `Proxy`, whose every operation belongs to its traps.
    script_proxy: bool,
    function: Option<function::Function>,
    constructor: Option<constructor::Constructor>,
    intrinsic: Option<prototypes::Intrinsic>,
    date: Option<InternalSlot<crate::date_utc::UtcDate>>,
    error_kind: Option<usize>,
    regexp: Option<InternalSlot<Arc<regexp::Pattern>>>,
    typed: Option<typed::Typed>,
    frozen: bool,
    legacy_proto: bool,
    ordered: Vec<Arc<[u16]>>,
    lookup: HashMap<Arc<[u16]>, Slot>,
    // Symbols are never included in string enumeration or JSON.
    symbols: HashMap<usize, Slot>,
    private: Option<Box<private::PrivateProperties>>,
    units: usize,
    // Count links in both directions to budget a whole connected graph.
    links: HashMap<usize, usize>,
}

#[derive(Clone, Copy)]
enum Key<'a> {
    Name(&'a [u16]),
    Symbol(usize),
}

impl<'a> Key<'a> {
    fn name(self) -> Option<&'a [u16]> {
        match self {
            Self::Name(name) => Some(name),
            Self::Symbol(_) => None,
        }
    }

    fn slot(self, props: &Properties) -> Option<Slot> {
        match self {
            Self::Name(name) => props.lookup.get(name),
            Self::Symbol(id) => props.symbols.get(&id),
        }
        .copied()
    }
}

#[derive(Clone, Debug)]
pub(in crate::embedding) enum Object {
    Data {
        id: usize,
        array: bool,
        properties: Box<Properties>,
    },
    Boxed(Value),
}

/// No references to objects or property values escape with the key list.
/// String wrappers have one virtual index per UTF-16 unit, even for a pair
/// of surrogates. Store just the count until a particular name is requested.
pub(in crate::embedding) enum PropertyNames {
    Keys(Vec<Arc<[u16]>>),
    Indices(usize),
}

impl PropertyNames {
    pub(in crate::embedding) fn len(&self) -> usize {
        match self {
            Self::Keys(keys) => keys.len(),
            Self::Indices(length) => *length,
        }
    }

    pub(in crate::embedding) fn get(&self, index: usize) -> Option<std::borrow::Cow<'_, [u16]>> {
        use std::borrow::Cow;
        match self {
            Self::Keys(keys) => Some(Cow::Borrowed(keys.get(index)?)),
            Self::Indices(length) if index < *length => {
                Some(Cow::Owned(index.to_string().encode_utf16().collect()))
            }
            Self::Indices(_) => None,
        }
    }
}

fn value(values: &Values, id: usize) -> Result<&Value, Failure> {
    if id == 0 {
        return Ok(&Value::Null);
    }
    Ok(&values.get(&id).ok_or(Failure::Unsupported)?.value)
}

impl Object {
    pub(in crate::embedding) fn unbox(&self) -> Result<&Value, Failure> {
        match self {
            Self::Boxed(value) => Ok(value),
            Self::Data { .. } => Err(Failure::Unsupported),
        }
    }
}

// Never put this builder in a context. ObjectRef contains an Rc and a
// protected heap handle, both released before the C call returns.
struct Snapshot<'a> {
    // Only persistent evaluations have a worker registry. Independent
    // scripts and C builders continue to publish detached data.
    live: Option<(usize, &'a HashMap<handles::Value, usize>)>,
    bindings: Vec<(usize, RuntimeValue)>,
    prototypes: Prototypes,
    ids: HashMap<handles::Value, usize>,
    pending: Vec<(usize, ObjectRef, Option<ObjectRef>, bool)>,
    entries: HashMap<usize, Value>,
    objects: usize,
    properties: usize,
    units: usize,
}

impl Snapshot<'_> {
    fn new(prototypes: Prototypes) -> Self {
        Self {
            prototypes,
            live: None,
            bindings: Vec::new(),
            ids: HashMap::new(),
            pending: Vec::new(),
            entries: HashMap::new(),
            objects: 0,
            properties: 0,
            units: 0,
        }
    }

    fn object(&mut self, object: ObjectRef) -> Result<usize, Failure> {
        if object.pristine_function_to_string() {
            return Ok(self.prototypes.function_to_string);
        }
        let key = object.identity();
        if let Some(id) = self.ids.get(&key).or_else(|| self.live?.1.get(&key)) {
            return Ok(*id);
        }
        let callable =
            self.live.is_some() && object.is_callable().map_err(|_| Failure::Execution)?;
        // A snapshot of data properties would lose these internal slots. In a
        // live realm they stay with the object, which C then only refers to.
        let internal = object.is_callback()
            || object.is_wasm()
            || (self.live.is_none() && object.is_data_view())
            || object.collection_kind().is_some()
            || object.is_collection_iterator()
            || object.is_array_iterator()
            || object.is_regexp_string_iterator()
            || object.is_primitive_wrapper();
        if let Some((owner, _)) = self.live
            && (callable
                || internal
                || object.is_promise()
                || object.embedding_buffer_intrinsic()
                // A proxy has no prototype a snapshot could record.
                || object.prototype_info().is_err())
        {
            let id = self.object_id()?;
            self.ids.insert(key, id);
            let script_proxy = object.is_proxy();
            self.bindings.push((id, RuntimeValue::Object(object)));
            let properties = Properties {
                prototype: Some(if callable {
                    self.prototypes.function
                } else {
                    self.prototypes.object
                }),
                live_owner: Some(owner),
                script_function: callable,
                script_proxy,
                ..Properties::default()
            };
            self.entries.insert(
                id,
                Value::Object(Arc::new(Object::Data {
                    id,
                    array: false,
                    properties: Box::new(properties),
                })),
            );
            return Ok(id);
        }
        if internal {
            return Err(Failure::Unsupported);
        }
        let (parent, intrinsic, frozen) =
            object.prototype_info().map_err(|_| Failure::Unsupported)?;
        if let Some(kind) = intrinsic {
            // Live intrinsic identities survive user edits. Bind them only
            // on first exposure, without retaining unused prototype roots.
            use crate::interpreter::PrototypeKind;
            let token = match (self.live, kind) {
                (Some(_), PrototypeKind::Date) => Some(self.prototypes.date),
                (Some(_), PrototypeKind::RegExp) => Some(self.prototypes.regexp),
                (Some(_), PrototypeKind::Error(index)) => {
                    Some(self.prototypes.error_prototype(index))
                }
                _ => None,
            };
            let id = if let Some(token) = token {
                self.bindings.push((token, RuntimeValue::Object(object)));
                token
            } else {
                self.intrinsic(&object, kind, parent, frozen)?
            };
            self.ids.insert(key, id);
            return Ok(id);
        }
        let id = self.object_id()?;
        // Assign identity before visiting any children, including self.
        self.ids.insert(key, id);
        // A realm enforces its own objects' integrity. Only a detached copy
        // has to record it.
        self.pending
            .push((id, object, parent, frozen && self.live.is_none()));
        Ok(id)
    }

    fn object_id(&mut self) -> Result<usize, Failure> {
        if self.objects >= MAX_OBJECTS {
            return Err(Failure::Execution);
        }
        self.objects += 1;
        fresh_id().ok_or(Failure::Execution)
    }

    fn insert(
        &mut self,
        properties: &mut Properties,
        key: Vec<u16>,
        slot: Slot,
    ) -> Result<(), Failure> {
        if self.properties >= MAX_PROPERTIES {
            return Err(Failure::Execution);
        }
        self.properties += 1;
        self.charge(key.len())?;
        let key: Arc<[u16]> = key.into();
        properties.units += key.len() + mutation::payload_units(self.entries.get(&slot.id));
        properties.lookup.insert(key.clone(), slot);
        properties.ordered.push(key);
        Ok(())
    }

    fn charge(&mut self, units: usize) -> Result<(), Failure> {
        if units > MAX_UNITS - self.units {
            return Err(Failure::Execution);
        }
        self.units += units;
        Ok(())
    }

    fn value(&mut self, value: RuntimeValue) -> Result<usize, Failure> {
        let (id, value) = match value {
            RuntimeValue::Object(child) => return self.object(child),
            RuntimeValue::Rope(r) => {
                self.charge(r.len())?;
                let units = r
                    .flatten(crate::interpreter::HOST_STRING_LIMIT)
                    .map_err(|_| Failure::Execution)?;
                (
                    fresh_id().ok_or(Failure::Execution)?,
                    Value::String(units.into()),
                )
            }
            RuntimeValue::String(text) => {
                self.charge(text.len())?;
                (fresh_id().ok_or(Failure::Execution)?, Value::String(text))
            }
            RuntimeValue::Scalar(word) => (
                word.raw() as usize,
                Value::scalar(word).ok_or(Failure::Unsupported)?,
            ),
            RuntimeValue::BigInt(n) => {
                let value = Value::BigInt(n);
                self.charge(mutation::payload_units(Some(&value)))?;
                (fresh_id().ok_or(Failure::Execution)?, value)
            }
            RuntimeValue::Symbol(symbol) if self.live.is_some() => {
                let key = symbol.identity();
                if let Some(id) = self.ids.get(&key).or_else(|| self.live?.1.get(&key)) {
                    return Ok(*id);
                }
                let id = fresh_id().ok_or(Failure::Execution)?;
                let text = symbol
                    .symbol_description()
                    .map_err(|_| Failure::Execution)?;
                self.ids.insert(key, id);
                self.bindings.push((id, RuntimeValue::Symbol(symbol)));
                (id, Value::Symbol(Arc::new(text.as_deref().map(Into::into))))
            }
            RuntimeValue::Symbol(_) | RuntimeValue::RegExp { .. } => {
                return Err(Failure::Unsupported);
            }
        };
        self.entries.insert(id, value);
        Ok(id)
    }

    fn visit(&mut self) -> Result<(), Failure> {
        while let Some((id, object, parent, frozen)) = self.pending.pop() {
            let array = object.is_array().map_err(|_| Failure::Execution)?;
            // Plain objects have a single source of truth. Export children
            // lazily so a temporary parent cannot permanently publish its
            // strings and other payloads. The detached array writer still
            // needs length metadata for its index accounting.
            let mut keys = if self.live.is_some() {
                if array {
                    vec![PropertyKey::string(mutation::LENGTH)]
                } else {
                    Vec::new()
                }
            } else {
                object.own_keys().map_err(|_| Failure::Execution)?
            };
            let typed = self.snapshot_typed(&object, &mut keys)?;
            if keys.len() > MAX_PROPERTIES - self.properties {
                return Err(Failure::Execution);
            }
            if parent.as_ref().is_some_and(ObjectRef::is_typed) {
                return Err(Failure::Unsupported);
            }
            let prototype = parent.map(|p| self.object(p)).transpose()?;
            let mut properties =
                self.prototypes
                    .snapshot_properties(prototype, object.date_value(), frozen);
            properties.typed = typed;
            if let Some((owner, _)) = self.live {
                properties.live_owner = Some(owner);
                if properties.date.is_some() {
                    properties.date = Some(InternalSlot::Live);
                }
                if object.is_error() {
                    properties.error_kind =
                        Some(self.prototypes.error_index(prototype).unwrap_or(0));
                }
                self.bindings
                    .push((id, RuntimeValue::Object(object.clone())));
            }
            if let Some((source, flags)) = object.regex_parts() {
                self.attach_regexp(&mut properties, source.into(), flags)?;
            }
            for key in keys {
                // The interpreter materializes the prototype accessors on
                // every instance. Reconstruct them from the private slots.
                if properties.regexp.is_some()
                    && let PropertyKey::String(name) = &key
                    && regexp::is_accessor(name)
                {
                    continue;
                }
                let property = object
                    .own_data_property(&key)
                    .map_err(|_| Failure::Unsupported)?;
                let PropertyKey::String(units) = key else {
                    return Err(Failure::Unsupported);
                };
                let token = self.value(property.value)?;
                let slot = Slot::data(
                    token,
                    property.writable,
                    property.enumerable,
                    property.configurable,
                );
                self.insert(&mut properties, units, slot)?;
            }
            let data = Object::Data {
                id,
                array,
                properties: Box::new(properties),
            };
            self.entries.insert(id, Value::Object(Arc::new(data)));
        }
        Ok(())
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn property_names(&self, id: usize) -> Option<PropertyNames> {
        if let Some(owner) = self.live_owner(id) {
            let names = self.live_names(owner, id).ok()?;
            // An instance behind a proxy also lists what its class reports.
            if self.proxy_target(id).is_none() {
                return Some(names);
            }
            let PropertyNames::Keys(own) = names else {
                return Some(names);
            };
            let listing = crate::embedding::ffi::Listing::Enumerable;
            let mut keys = crate::embedding::ffi::class_names(self, id, listing)?;
            let seen: HashSet<_> = keys.iter().cloned().collect();
            keys.extend(own.into_iter().filter(|key| !seen.contains(key)));
            return Some(PropertyNames::Keys(keys));
        }
        // Get the class callbacks under the lock, then release it before
        // entering C. Callbacks can install ordinary keys and reenter us.
        let mut callbacks = Vec::new();
        {
            let values = self.values.lock().ok()?;
            if matches!(&values.get(&id)?.value, Value::Object(o) if matches!(o.as_ref(), Object::Data { .. }))
            {
                for level in Chain::new(&values, Some(id)) {
                    let (receiver, _, props) = level.ok()?;
                    if let Some(private) = &props.private {
                        for callback in private.enumerators() {
                            if callbacks.len() >= MAX_PROPERTIES {
                                return None;
                            }
                            callbacks.push((receiver, callback));
                        }
                    }
                }
            }
        }
        let mut extra = crate::embedding::ffi::enumerate(self.id, callbacks)?;
        // Hold one view of the whole chain while collecting the snapshot.
        let values = self.values.lock().ok()?;
        let object = match &values.get(&id)?.value {
            Value::Object(object) => object,
            Value::Exception(_) => return Some(PropertyNames::Keys(Vec::new())),
            _ => return None,
        };
        match object.as_ref() {
            Object::Data { properties, .. } => {
                let mut keys = Vec::new();
                let mut seen = HashSet::new();
                let mut units = 0;
                if let Some(typed::Typed::View(view)) = properties.typed {
                    let view = view.resolve(&values)?;
                    if view.length > MAX_PROPERTIES {
                        return None;
                    }
                    for index in 0..view.length {
                        let key: Arc<[u16]> = index.to_string().encode_utf16().collect();
                        units += key.len();
                        keys.push(key);
                    }
                }
                for level in Chain::new(&values, Some(id)) {
                    let (receiver, array, props) = level.ok()?;
                    let fixed = props.private.as_ref().map(|p| p.static_names());
                    for key in extra
                        .remove(&receiver)
                        .unwrap_or_default()
                        .into_iter()
                        .chain(fixed.unwrap_or_default())
                    {
                        if seen.insert(key.clone()) {
                            units += key.len();
                            if keys.len() >= MAX_PROPERTIES || units > MAX_UNITS {
                                return None;
                            }
                            keys.push(key);
                        }
                    }
                    for key in &props.ordered {
                        // JSObjectCopyPropertyNames skips non-enumerable keys
                        // before de-duplicating, unlike for-in.
                        if properties
                            .typed
                            .as_ref()
                            .is_some_and(|t| t.key(key).is_some())
                            || (array && key.as_ref() == mutation::LENGTH)
                            || !props.lookup.get(key)?.enumerable()
                            || !seen.insert(key.clone())
                        {
                            continue;
                        }
                        units += key.len();
                        if keys.len() >= MAX_PROPERTIES || units > MAX_UNITS {
                            return None;
                        }
                        keys.push(key.clone());
                    }
                }
                Some(PropertyNames::Keys(keys))
            }
            Object::Boxed(Value::String(text)) => Some(PropertyNames::Indices(text.len())),
            Object::Boxed(_) => Some(PropertyNames::Keys(Vec::new())),
        }
    }

    pub(super) fn snapshot(&self, object: ObjectRef) -> Result<usize, Failure> {
        let mut graph = Snapshot::new(self.prototypes);
        let root = graph.object(object)?;
        graph.visit()?;
        self.publish(graph, root)
    }

    fn publish(&self, graph: Snapshot<'_>, root: usize) -> Result<usize, Failure> {
        // Publish all nodes together, preserving existing immediate handles.
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        values
            .try_reserve(graph.entries.len())
            .map_err(|_| Failure::Execution)?;
        let mut edges = Vec::new();
        let mut budget = typed::Budget::default();
        for (&id, value) in &graph.entries {
            if let Value::Object(object) = value
                && let Object::Data { properties, .. } = object.as_ref()
            {
                if let Some(parent) = self.prototypes.custom(properties.prototype) {
                    edges.push((id, parent));
                }
                if let Some(typed) = &properties.typed {
                    budget.add(typed)?;
                    if let typed::Typed::View(view) = typed {
                        edges.push((id, view.buffer));
                    }
                }
                edges.extend(properties.lookup.values().map(|slot| (id, slot.id)));
            }
        }
        // Explicit prototype references and new views over existing buffers
        // can join an existing graph. Check its cost before publishing.
        let shared: Vec<_> = edges
            .iter()
            .map(|&(_, target)| target)
            .filter(|&target| values.contains_key(&target) && !graph.entries.contains_key(&target))
            .collect();
        if !shared.is_empty() {
            mutation::Cost {
                objects: graph.objects,
                properties: graph.properties,
                units: graph.units,
            }
            .check(&values, shared, None)?;
        }
        // Check the budget before registration and charge only once both
        // checks succeed. A late publication can race group retirement.
        let (buffer_bytes, typed_objects) = budget.totals(&values)?;
        // Edges can cross contexts (for example a view over another
        // context's buffer). Only newly published cells acquire this owner.
        // An intrinsic returned by itself has no new graph entries.
        if graph.objects != 0 || self.prototypes.shared(root) {
            self.register_objects(
                graph
                    .entries
                    .iter()
                    .filter_map(|(&id, value)| matches!(value, Value::Object(_)).then_some(id)),
            )
            .ok_or(Failure::Execution)?;
        }
        values.buffer_bytes = buffer_bytes;
        values.typed_objects = typed_objects;
        for (id, value) in graph.entries {
            values.entry(id).or_insert(Entry {
                value,
                protections: 0,
            });
        }
        for (id, target) in edges {
            mutation::link(&mut values, id, target, true);
        }
        Ok(root)
    }

    pub(in crate::embedding) fn to_object(&self, id: usize) -> Result<usize, Failure> {
        match self.decode(id).ok_or(Failure::Unsupported)? {
            Value::Null => Err(self.type_error("null is not an object")),
            Value::Undefined => Err(self.type_error("undefined is not an object")),
            Value::Object(_) | Value::Exception(_) => Ok(id),
            // Keep long C strings lazy. Materializing one VM property per
            // code unit would breach the engine's wrapper budget.
            Value::String(text) if text.len() > crate::interpreter::WRAPPER_UNITS => self
                .allocate(Value::Object(Arc::new(Object::Boxed(Value::String(text)))))
                .ok_or(Failure::Execution),
            _ => self.box_live(id),
        }
    }

    // ToPropertyKey may invoke a live getter or a conversion method.
    // Acquire the group lock only after those calls have completed.
    fn with_key<T>(
        &self,
        id: usize,
        action: impl FnOnce(&mut Values, Key<'_>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let input = self.string_input(id)?;
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let primitive = match &input {
            Value::Object(object) => object.unbox()?,
            other => other,
        };
        if let Value::Symbol(identity) = primitive {
            // A boxed symbol and its primitive use the same canonical token.
            let symbol = if matches!(value(&values, id)?, Value::Symbol(_)) {
                id
            } else {
                values
                    .iter()
                    .find_map(|(&id, e)| match &e.value {
                        Value::Symbol(s) if Arc::ptr_eq(s, identity) => Some(id),
                        _ => None,
                    })
                    .ok_or(Failure::Unsupported)?
            };
            return action(&mut values, Key::Symbol(symbol));
        }
        action(&mut values, Key::Name(&primitive.text()?))
    }

    pub(in crate::embedding) fn has_for_key(&self, id: usize, key: usize) -> Result<bool, Failure> {
        if let Some(realm) = self.live_owner(id) {
            let key = self.with_key(key, |_, key| Ok(live::OwnedKey::from(key)))?;
            return self.live_has(realm, id, key);
        }
        self.with_key(key, |values, key| {
            Ok(Self::property(values, id, key)?.is_some())
        })
    }

    pub(in crate::embedding) fn get_for_key(
        &self,
        id: usize,
        key: usize,
    ) -> Result<usize, Failure> {
        if let Some(realm) = self.live_owner(id) {
            let key = self.with_key(key, |_, key| Ok(live::OwnedKey::from(key)))?;
            return self.live_get(realm, id, key);
        }
        let missing = self.with_key(key, |values, key| {
            Ok(key
                .name()
                .is_some_and(|name| Self::null_function(values, id, name)))
        })?;
        if missing {
            return Err(Failure::Thrown(self.null_function_error()?));
        }
        let property = self.with_key(key, |values, key| Self::property(values, id, key))?;
        self.property_value(property)
    }

    /// Whether `name` is here a static function which its class declares
    /// without a callback. Reading it throws, which takes a script frame.
    fn null_function(values: &Values, id: usize, name: &[u16]) -> bool {
        let mut current = Some(id);
        for _ in 0..MAX_OBJECTS {
            let Some((_, props)) = current.and_then(|id| mutation::data(values.get(&id))) else {
                break;
            };
            if let Some(slot) = props.lookup.get(name) {
                // A value written here replaced it.
                return slot.id == ValueBits::UNDEFINED.raw() as usize
                    && props.private.as_ref().is_some_and(|private| {
                        private.functions.iter().any(|(function, flags)| {
                            **function == *name && flags & mutation::NULL_CALLBACK != 0
                        })
                    });
            }
            current = props.prototype;
        }
        false
    }

    // A presence check must distinguish holes from stored undefined and
    // must not allocate a value for each character of a boxed string.
    fn property(values: &Values, id: usize, key: Key<'_>) -> Result<Option<Property>, Failure> {
        let object = match &values.get(&id).ok_or(Failure::Unsupported)?.value {
            Value::Object(object) => object,
            Value::Exception(_) => return Ok(None),
            _ => return Err(Failure::Unsupported),
        };
        if let Object::Data { properties, .. } = object.as_ref()
            && let Key::Name(name) = key
            && let Some(field) = properties
                .typed
                .as_ref()
                .and_then(|t| t.key_in(values, name))
        {
            return Ok(match field {
                typed::Key::Metadata(p) => Some(p),
                typed::Key::Index(v, Some(i)) => Some(Property::Element(v.read(values, i)?)),
                typed::Key::Index(_, None) => None,
            });
        }
        Ok(match object.as_ref() {
            Object::Data { properties, .. } => {
                match Chain::new(values, Some(id)).lookup_key(key)? {
                    Some(Field::Data(slot)) if slot.is_regexp_getter() => {
                        let name = key.name().ok_or(Failure::Execution)?;
                        Some(regexp::read(values, id, properties, name, slot.id)?)
                    }
                    Some(Field::Data(slot)) => Some(Property::Handle(slot.id)),
                    Some(Field::LegacyPrototype) => Some(
                        properties
                            .prototype
                            .map_or(Property::Null, Property::Handle),
                    ),
                    None => None,
                }
            }
            Object::Boxed(Value::String(text)) => {
                if key.name() == Some(mutation::LENGTH) {
                    Some(Property::Length(text.len()))
                } else {
                    key.name()
                        .and_then(crate::property::parse_array_index)
                        .and_then(|i| text.get(i as usize))
                        .copied()
                        .map(Property::Unit)
                }
            }
            Object::Boxed(_) => None,
        })
    }

    pub(in crate::embedding) fn has_property(&self, id: usize, key: &[u16]) -> bool {
        if let Some(realm) = self.live_owner(id) {
            return self
                .live_has(realm, id, live::OwnedKey::Name(key.to_vec()))
                .unwrap_or(false);
        }
        self.values
            .lock()
            .is_ok_and(|values| matches!(Self::property(&values, id, Key::Name(key)), Ok(Some(_))))
    }

    pub(in crate::embedding) fn get_property(
        &self,
        id: usize,
        key: &[u16],
    ) -> Result<usize, Failure> {
        if let Some(realm) = self.live_owner(id) {
            return self.live_get(realm, id, live::OwnedKey::Name(key.to_vec()));
        }
        let property = {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            if Self::null_function(&values, id, key) {
                drop(values);
                return Err(Failure::Thrown(self.null_function_error()?));
            }
            Self::property(&values, id, Key::Name(key))?
        };
        self.property_value(property)
    }

    fn property_value(&self, property: Option<Property>) -> Result<usize, Failure> {
        match property {
            Some(Property::UnsupportedGetter) => return Err(Failure::Unsupported),
            Some(Property::Element(v)) => self.element_handle(v),
            Some(Property::Boolean(b)) => self.immediate(ValueBits::from_bool(b)),
            Some(Property::Null) => self.immediate(ValueBits::NULL),
            Some(Property::Handle(token)) => Some(token),
            Some(Property::Unit(unit)) => self.allocate(Value::String(Arc::from([unit]))),
            Some(Property::Length(n)) => self.immediate(ValueBits::from_number_purified(n as f64)),
            None => self.immediate(ValueBits::UNDEFINED),
        }
        .ok_or(Failure::Execution)
    }
}

enum Property {
    Element(crate::buffers::Value),
    UnsupportedGetter,
    Boolean(bool),
    Null,
    Handle(usize),
    Unit(u16),
    Length(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{Completion, INSTRUCTION_BUDGET, evaluate};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn result(program: &str) -> RuntimeValue {
        let Completion::Normal(value) = evaluate(&units(program), INSTRUCTION_BUDGET).unwrap()
        else {
            panic!("unexpected throw");
        };
        value
    }

    #[test]
    fn error_snapshots_share_only_the_actual_intrinsic_prototypes() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let snapshot = |script: &str| ctx.store_result(result(script)).unwrap();
        let base = snapshot("Error.prototype");
        let object = snapshot("Object.prototype");
        let mut seen = HashSet::new();
        for name in crate::interpreter::ERROR_NAMES {
            let prototype = snapshot(&format!("{name}.prototype"));
            assert!(seen.insert(prototype));
            assert_eq!(
                ctx.prototype(prototype),
                Some(if name == "Error" { object } else { base })
            );
            let instance = snapshot(&format!("new {name}()"));
            assert_eq!(ctx.prototype(instance), Some(prototype));
            for (key, text) in [("name", name), ("message", "")] {
                let inherited = ctx.get_property(instance, &units(key)).unwrap();
                assert_eq!(ctx.get_property(prototype, &units(key)), Ok(inherited));
                assert_eq!(
                    ctx.decode(inherited).unwrap().text().unwrap().as_ref(),
                    units(text)
                );
            }
            assert_eq!(ctx.stringify_json(prototype, 0), Ok(Some("{}".into())));
        }
        let fake = snapshot("({name:'TypeError',message:''})");
        assert!(!seen.contains(&fake));
        assert_eq!(ctx.prototype(fake), Some(object));
        let child = snapshot("Object.create(TypeError.prototype)");
        let proto = snapshot("TypeError.prototype");
        assert_eq!(ctx.prototype(child), Some(proto));
        let shadow = snapshot("let e=new TypeError('bad'); e.name='own'; e.code=7; e");
        assert_eq!(
            ctx.stringify_json(shadow, 0),
            Ok(Some(r#"{"name":"own","code":7}"#.into()))
        );
        assert_eq!(ctx.delete_property(shadow, &units("name")), Ok(true));
        assert_eq!(
            ctx.get_property(shadow, &units("name")),
            ctx.get_property(proto, &units("name"))
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn wasm_compile_errors_share_a_namespaced_prototype() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let base = ctx.store_result(result("Error.prototype")).unwrap();
        let script = units("new WebAssembly.Module(new Uint8Array(3))");
        let snapshot = || {
            let Completion::Thrown(exception) = evaluate(&script, INSTRUCTION_BUDGET).unwrap()
            else {
                panic!("expected a WebAssembly compile error");
            };
            ctx.store_result(exception).unwrap()
        };
        let error = snapshot();
        let proto = ctx.prototype(error).unwrap();
        assert_eq!(ctx.prototype(snapshot()), Some(proto));
        assert_eq!(ctx.prototype(proto), Some(base));
        let name = ctx.get_property(error, &units("name")).unwrap();
        assert_eq!(
            ctx.decode(name).unwrap().text().unwrap().as_ref(),
            units("CompileError")
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn thrown_aggregate_preserves_converted_message_and_cause_identity() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let script = "let x={};throw new AggregateError([x],{toString(){return 'bad'}},{get cause(){return x}})";
        let Completion::Thrown(value) = evaluate(&units(script), INSTRUCTION_BUDGET).unwrap()
        else {
            panic!("expected exception")
        };
        let error = ctx.store_result(value).unwrap();
        let proto = ctx
            .store_result(result("AggregateError.prototype"))
            .unwrap();
        assert_eq!(ctx.prototype(error), Some(proto));
        let message = ctx.get_property(error, &units("message")).unwrap();
        assert_eq!(
            ctx.decode(message).unwrap().text().unwrap().as_ref(),
            units("bad")
        );
        let list = ctx.get_property(error, &units("errors")).unwrap();
        assert_eq!(
            ctx.get_property(list, &units("0")),
            ctx.get_property(error, &units("cause"))
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn thrown_errors_keep_aliases_and_inherit_from_their_own_context() {
        let id = OpaqueJSContext::create().unwrap();
        let sibling =
            OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let other = OpaqueJSContext::lookup(sibling).unwrap();
        let script = "let c={}, e=new TypeError('bad',{cause:c}); e.alias=c; c.error=e; throw e";
        let Completion::Thrown(value) = evaluate(&units(script), INSTRUCTION_BUDGET).unwrap()
        else {
            panic!("expected a thrown error");
        };
        let error = ctx.store_result(value).unwrap();
        let proto = ctx.prototype(error).unwrap();
        let base = ctx.prototype(proto).unwrap();
        let cause = ctx.get_property(error, &units("cause")).unwrap();
        assert_eq!(ctx.get_property(error, &units("alias")), Ok(cause));
        assert_eq!(ctx.get_property(cause, &units("error")), Ok(error));
        assert_eq!(ctx.delete_property(error, &units("alias")), Ok(true));
        assert_eq!(ctx.stringify_json(error, 0), Ok(Some("{}".into())));
        let name = units("name");
        let message = units("message");
        let original = ctx.get_property(error, &name).unwrap();
        let bad = ctx.get_property(error, &message).unwrap();
        ctx.set_property(proto, &name, bad, 0).unwrap();
        assert_eq!(ctx.get_property(error, &name), Ok(bad));
        assert_eq!(ctx.delete_property(error, &message), Ok(true));
        assert_eq!(
            ctx.get_property(error, &message),
            ctx.get_property(proto, &message)
        );
        let next = ctx.store_result(result("new TypeError()")).unwrap();
        assert_eq!(ctx.get_property(next, &name), Ok(bad));
        let local = other.store_result(result("new TypeError()")).unwrap();
        let local_proto = other.prototype(local).unwrap();
        assert_ne!(local_proto, proto);
        assert_ne!(other.prototype(local_proto), Some(base));
        let local_name = other.get_property(local, &name).unwrap();
        assert_ne!(original, local_name);
        assert_eq!(
            other.decode(local_name).unwrap().text().unwrap().as_ref(),
            units("TypeError")
        );
        let foreign = OpaqueJSContext::create().unwrap();
        let isolated = OpaqueJSContext::lookup(foreign).unwrap();
        for handle in [error, cause, proto, base, original] {
            assert!(isolated.decode(handle).is_none());
        }
        OpaqueJSContext::release(foreign);
        drop(ctx);
        OpaqueJSContext::release(id);
        assert_eq!(other.prototype(error), Some(proto));
        assert_eq!(other.get_property(error, &name), Ok(bad));
        assert_eq!(other.delete_property(proto, &name), Ok(true));
        assert_eq!(
            other.get_property(error, &name),
            other.get_property(base, &name)
        );
        assert_eq!(other.get_property(local, &name), Ok(local_name));
        OpaqueJSContext::release(sibling);
    }

    #[test]
    fn modified_error_prototypes_and_callable_edges_fail_atomically() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let error = ctx.store_result(result("new TypeError()")).unwrap();
        let name = ctx.get_property(error, &units("name")).unwrap();
        let count = ctx.values.lock().unwrap().len();
        for script in [
            "delete Error.prototype.toString; new Error()",
            "Error.prototype.toString=function(){}; new TypeError()",
            "Object.defineProperty(Error.prototype,'toString',{enumerable:true}); new Error()",
            "TypeError.prototype.name='other'; new TypeError()",
            "Error.prototype.message='changed'; new TypeError()",
            "TypeError.prototype.constructor=RangeError; TypeError.prototype",
            "delete TypeError.prototype.constructor; TypeError.prototype",
            "TypeError.prototype.extra=1; ({e:new TypeError()})",
            "Object.freeze(TypeError.prototype); new TypeError()",
            "Object.setPrototypeOf(TypeError.prototype,Object.prototype); new TypeError()",
            "Object.defineProperty(TypeError.prototype,'name',{enumerable:true}); new TypeError()",
            "Object.defineProperty(Error.prototype,'message',{writable:false}); TypeError.prototype",
            "new TypeError('bad',{cause:TypeError})",
        ] {
            assert_eq!(
                ctx.store_result(result(script)),
                Err(Failure::Unsupported),
                "{script}"
            );
            assert_eq!(ctx.values.lock().unwrap().len(), count);
            assert_eq!(ctx.get_property(error, &units("name")), Ok(name));
        }
        OpaqueJSContext::release(id);
    }

    #[test]
    fn frozen_regexp_keeps_a_cyclic_last_index_across_threads() {
        let id = OpaqueJSContext::create().unwrap();
        let re = std::thread::spawn(move || {
            let ctx = OpaqueJSContext::lookup(id).unwrap();
            ctx.store_result(result("let r=/a/ig; r.lastIndex=r; Object.freeze(r); r"))
                .unwrap()
        })
        .join()
        .unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let key = units("lastIndex");
        ctx.set_property(re, &key, 0, 0).unwrap();
        assert_eq!(ctx.get_property(re, &key), Ok(re));
        assert_eq!(ctx.delete_property(re, &key), Ok(false));
        assert_eq!(ctx.stringify_json(re, 0), Ok(Some("{}".into())));
        let copy = ctx.make_regexp(&[re]).unwrap();
        assert_ne!(re, copy);
        assert_eq!(
            ctx.to_number(ctx.get_property(copy, &key).unwrap()),
            Ok(0.0)
        );
        assert_eq!(
            ctx.string_input(copy).unwrap().text().unwrap().as_ref(),
            units("/a/gi")
        );
        ctx.set_property(copy, &key, re, 0).unwrap();
        assert_eq!(ctx.get_property(copy, &key), Ok(re));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn regexp_snapshots_reject_replaced_exec() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        for source in [
            "RegExp.prototype.exec = function() {}; /a/",
            "delete RegExp.prototype.exec; /a/",
            "Object.defineProperty(RegExp.prototype, 'exec', {writable: false}); /a/",
        ] {
            assert_eq!(
                ctx.store_result(result(source)),
                Err(Failure::Unsupported),
                "{source}"
            );
        }
        OpaqueJSContext::release(id);
    }

    #[test]
    fn regexp_brand_cannot_be_copied_by_data_keys_or_inheritance() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let plain = ctx
            .store_result(result("({source:'a',flags:'g',lastIndex:2})"))
            .unwrap();
        assert_eq!(
            ctx.stringify_json(plain, 0),
            Ok(Some(r#"{"source":"a","flags":"g","lastIndex":2}"#.into()))
        );
        let re = ctx.make_regexp(&[]).unwrap();
        ctx.set_prototype(plain, re).unwrap();
        assert!(ctx.has_property(plain, &units("global")));
        assert_eq!(
            ctx.get_property(plain, &units("global")),
            Err(Failure::Unsupported)
        );
        assert_eq!(ctx.make_regexp(&[plain]), Err(Failure::Unsupported));
        assert_eq!(ctx.delete_property(plain, &units("lastIndex")), Ok(true));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn bigint_payloads_are_budgeted_before_publishing_and_on_writes() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let shift = crate::bigint::MAX_BIT_LENGTH - 1;
        let big = ctx
            .store_result(result(&format!("1n << {shift}n")))
            .unwrap();
        assert_eq!(ctx.to_number(big), Ok(f64::INFINITY));
        assert_eq!(ctx.to_uint64(big), Ok(0));
        // A wrapper stays in its realm, so a graph holds only a reference to it.
        let boxed = ctx.to_object(big).unwrap();
        assert!(ctx.make_object(Some(&[boxed; 16])).is_ok());
        let count = ctx.values.lock().unwrap().len();
        // Sixteen maximum-width values alone fill the entire graph budget.
        // The array also needs space for its indices and length.
        let script = format!("let n=1n<<{shift}n; let a=[]; for(let i=0;i<16;i++) a[i]=n; a");
        assert_eq!(ctx.store_result(result(&script)), Err(Failure::Execution));
        assert_eq!(ctx.make_object(Some(&[big; 16])), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let array = ctx.make_object(Some(&[big; 15])).unwrap();
        let key = units("15");
        assert_eq!(
            ctx.set_property(array, &key, big, 0),
            Err(Failure::Execution)
        );
        assert!(!ctx.has_property(array, &key));
        assert_eq!(ctx.delete_property(array, &units("0")), Ok(true));
        ctx.set_property(array, &key, big, 0).unwrap();
        let stored = ctx.get_property(array, &key).unwrap();
        assert!(matches!(ctx.decode(stored), Some(Value::BigInt(_))));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn json_rejects_bigints_only_when_visited() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let obj = ctx.store_result(result("({nested:[0n]})")).unwrap();
        let array = ctx.get_property(obj, &units("nested")).unwrap();
        let zero = ctx.get_property(array, &units("0")).unwrap();
        let boxed = ctx.to_object(zero).unwrap();
        assert!(!ctx.decode(zero).unwrap().truthy());
        assert!(ctx.decode(boxed).unwrap().truthy());
        for token in [zero, array, obj] {
            assert_eq!(ctx.stringify_json(token, 0), Err(Failure::Unsupported));
        }
        // The wrapper is the script's own object: its realm throws the TypeError.
        assert!(matches!(
            ctx.stringify_json(boxed, 0),
            Err(Failure::Thrown(_))
        ));
        assert_eq!(ctx.delete_property(array, &units("0")), Ok(true));
        ctx.set_property(obj, &units("hidden"), zero, 1 << 2)
            .unwrap();
        assert_eq!(
            ctx.stringify_json(obj, 0),
            Ok(Some(r#"{"nested":[null]}"#.into()))
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn graph_limits_fail_without_publishing_partial_values() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let existing = ctx.store_result(result("({x:1})")).unwrap();
        let count = ctx.values.lock().unwrap().len();
        for script in [
            format!("let a={{}}; for(let i=0;i<{MAX_OBJECTS};++i) a={{next:a}}; a"),
            // The array length is an additional own property.
            format!("let a=[]; for(let i=0;i<{MAX_PROPERTIES};++i) a[i]=i; a"),
            // The key also counts toward the UTF-16 limit.
            format!("let s='x'; while(s.length<{MAX_UNITS}) s+=s; ({{s}})"),
        ] {
            assert_eq!(
                ctx.store_result(result(&script)),
                Err(Failure::Execution),
                "{script}"
            );
            assert_eq!(ctx.values.lock().unwrap().len(), count);
            assert!(ctx.has_property(existing, &units("x")));
        }
        OpaqueJSContext::release(id);
    }

    #[test]
    fn cyclic_graph_survives_evaluator_thread_and_drops_with_context() {
        let id = OpaqueJSContext::create().unwrap();
        let root = std::thread::spawn(move || {
            let ctx = OpaqueJSContext::lookup(id).unwrap();
            ctx.store_result(result("let x={}; let a=[x,,x]; x.a=a; a"))
                .unwrap()
        })
        .join()
        .unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        assert_eq!(ctx.protect(root, true), Some(1));
        let child = ctx.get_property(root, &units("0")).unwrap();
        assert_eq!(ctx.get_property(root, &units("2")), Ok(child));
        assert_eq!(ctx.get_property(child, &units("a")), Ok(root));
        assert!(!ctx.has_property(root, &units("1")));
        let hole = ctx.get_property(root, &units("1")).unwrap();
        assert!(matches!(ctx.decode(hole), Some(Value::Undefined)));
        let weak = match ctx.decode(root).unwrap() {
            Value::Object(object) => Arc::downgrade(&object),
            _ => panic!("expected array"),
        };
        assert_eq!(ctx.protect(root, false), Some(0));
        let other_id = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::lookup(other_id).unwrap();
        for invalid in [root, child, usize::MAX, 0] {
            assert!(!other.has_property(invalid, &units("0")));
            assert_eq!(
                other.get_property(invalid, &units("0")),
                Err(Failure::Unsupported)
            );
        }
        for invalid in [root, child, usize::MAX] {
            assert_eq!(other.to_object(invalid), Err(Failure::Unsupported));
        }
        // Token 0 is undefined, which the reference refuses with a TypeError.
        assert!(matches!(other.to_object(0), Err(Failure::Thrown(_))));
        drop(ctx);
        OpaqueJSContext::release(id);
        assert!(weak.upgrade().is_none());
        OpaqueJSContext::release(other_id);
    }

    #[test]
    fn invalid_inputs_and_failed_merges_never_publish_handles() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let count = ctx.values.lock().unwrap().len();
        let unissued_null = ValueBits::NULL.raw() as usize;
        assert_eq!(
            ctx.make_object(Some(&[0, unissued_null])),
            Err(Failure::Unsupported)
        );
        assert_eq!(ctx.values.lock().unwrap().len(), count);

        let nodes = (0..MAX_OBJECTS)
            .map(|_| ctx.make_object(None).unwrap())
            .collect::<Vec<_>>();
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.make_object(Some(&nodes)), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let array = ctx.make_object(Some(&nodes[1..])).unwrap();
        assert_eq!(
            ctx.set_property(nodes[1], &units("new"), nodes[0], 0),
            Err(Failure::Execution)
        );
        assert!(!ctx.has_property(nodes[1], &units("new")));
        // Replacing the last reference to one node makes room for another.
        ctx.set_property(array, &units("1"), nodes[0], 0).unwrap();
        assert_eq!(ctx.get_property(array, &units("1")), Ok(nodes[0]));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn prototype_edges_share_graph_limits_and_detach_only_once() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let child = ctx
            .store_result(result("let p={}; ({__proto__:p,p})"))
            .unwrap();
        let parent = ctx.get_property(child, &units("p")).unwrap();
        let next = ctx.make_object(None).unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS - 2].into()))
            .unwrap();
        for obj in [parent, next] {
            ctx.set_property(obj, &units("s"), text, 0).unwrap();
        }
        // Replacing one of two edges still leaves the old component connected.
        assert_eq!(ctx.set_prototype(child, next), Err(Failure::Execution));
        assert_eq!(ctx.prototype(child), Some(parent));
        assert!(ctx.delete_property(child, &units("p")).unwrap());
        assert_eq!(
            ctx.set_property(child, &units("xx"), 0, 0),
            Err(Failure::Execution)
        );
        ctx.set_prototype(child, next).unwrap();
        assert_eq!(ctx.prototype(child), Some(next));
        ctx.set_property(parent, &units("z"), 0, 0).unwrap();
        ctx.set_property(child, &units("y"), 0, 0).unwrap();
        assert_eq!(
            ctx.set_property(next, &units("z"), 0, 0),
            Err(Failure::Execution)
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn explicit_intrinsic_references_and_unsupported_chains_are_atomic() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let root = ctx
            .store_result(result("Object.getPrototypeOf({})"))
            .unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS - 1].into()))
            .unwrap();
        ctx.set_property(root, &units("s"), text, 0).unwrap();
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(
            ctx.store_result(result("({p:Object.getPrototypeOf({})})")),
            Err(Failure::Execution)
        );
        for script in [
            "Object.create(Object.preventExtensions({x:1}))",
            "Object.create(Object.seal({x:1}))",
            "let p=Object.getPrototypeOf({}); p.x=1; ({})",
            "delete Array.prototype.values; []",
            "delete Array.prototype.at; []",
            "Array.prototype.at = function () {}; []",
            "Object.prototype.constructor = function () {}; ({})",
            "Object.defineProperty(Object.prototype, '__proto__', {get(){return 1}}); ({})",
            "delete Object.prototype.__defineGetter__; ({})",
            "Object.prototype.__defineSetter__ = function () {}; ({})",
            "Object.defineProperty(Object.prototype, '__defineGetter__', {value:1}); ({})",
            "delete Object.prototype.__lookupGetter__; ({})",
            "Object.prototype.__lookupSetter__ = function () {}; ({})",
            "Object.defineProperty(Object.prototype, '__lookupGetter__', {value:1}); ({})",
            "delete Array.prototype[Symbol.iterator]; []",
            "Object.defineProperty(Array.prototype,'keys',{enumerable:true}); []",
            "let u=Array.prototype[Symbol.unscopables]; delete u.at; u.fake=true; []",
            "Object.freeze(Array.prototype[Symbol.unscopables]); []",
            "let p=Object.getPrototypeOf([]); p.length=1; []",
        ] {
            assert_eq!(
                ctx.store_result(result(script)),
                Err(Failure::Unsupported),
                "{script}"
            );
        }
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let independent = ctx.store_result(result("({x:1})")).unwrap();
        assert_eq!(ctx.get_property(independent, &units("s")), Ok(text));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn sibling_relink_preserves_explicit_edges_to_the_original_prototype() {
        let id = OpaqueJSContext::create().unwrap();
        let group = OpaqueJSContext::group(id).unwrap();
        let sibling = OpaqueJSContext::create_in_group(group).unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let child = ctx.make_object(None).unwrap();
        let root = ctx.prototype(child).unwrap();
        ctx.set_property(child, &units("p"), root, 0).unwrap();
        drop(ctx);
        OpaqueJSContext::release(id);

        let other = OpaqueJSContext::lookup(sibling).unwrap();
        let second = other.make_object(None).unwrap();
        let other_root = other.prototype(second).unwrap();
        assert_ne!(root, other_root);
        assert_eq!(
            other.set_prototype(root, other_root),
            Err(Failure::Unsupported)
        );
        other.set_prototype(child, other_root).unwrap();
        let text = other
            .allocate(Value::String(vec![0; MAX_UNITS - 1].into()))
            .unwrap();
        // The explicit "p" edge still charges both objects to this graph.
        assert_eq!(
            other.set_property(root, &units("s"), text, 0),
            Err(Failure::Execution)
        );
        assert!(other.delete_property(child, &units("p")).unwrap());
        other.set_property(root, &units("s"), text, 0).unwrap();
        other.set_prototype(child, root).unwrap();
        other.set_property(child, &units("x"), 0, 0).unwrap();
        assert_eq!(other.get_property(child, &units("s")), Ok(text));
        OpaqueJSContext::release(sibling);
    }

    #[test]
    fn competing_relinks_cannot_form_a_cycle() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let a = ctx.make_object(None).unwrap();
        let b = ctx.make_object(Some(&[])).unwrap();
        let first = ctx.prototype(a);
        let second = ctx.prototype(b);
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let left = scope.spawn(|| {
                gate.wait();
                ctx.set_prototype(a, b)
            });
            gate.wait();
            let right = ctx.set_prototype(b, a);
            match (left.join().unwrap(), right) {
                (Ok(()), Err(Failure::Execution)) => {
                    assert_eq!((ctx.prototype(a), ctx.prototype(b)), (Some(b), second));
                }
                (Err(Failure::Execution), Ok(())) => {
                    assert_eq!((ctx.prototype(a), ctx.prototype(b)), (first, Some(a)));
                }
                other => panic!("expected exactly one new link, got {other:?}"),
            }
        });
        assert!(!ctx.has_property(a, &units("missing")));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn inherited_array_values_obey_cycle_and_expansion_limits() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let array = ctx
            .store_result(result("let a=[,]; let p={0:a}; Object.setPrototypeOf(a,p)"))
            .unwrap();
        assert_eq!(ctx.get_property(array, &units("0")), Ok(array));
        assert_eq!(ctx.stringify_json(array, 0), Err(Failure::Execution));
        let sparse = ctx.store_result(result(
            "let p=null; for (let i=0;i<32;i++) p=Object.create(p); let a=[]; a.length=65536; Object.setPrototypeOf(a,p)"
        )).unwrap();
        assert_eq!(ctx.stringify_json(sparse, 0), Err(Failure::Execution));
        ctx.set_prototype(sparse, 0).unwrap();
        assert!(ctx.stringify_json(sparse, 0).unwrap().is_some());
        OpaqueJSContext::release(id);
    }

    #[test]
    fn symbol_slots_count_toward_graph_limits_and_release_their_edges() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let key = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
        let boxed = ctx.to_object(key).unwrap();
        let root = ctx.make_object(None).unwrap();
        let child = ctx.make_object(None).unwrap();
        let full = ctx
            .allocate(Value::String(vec![0; MAX_UNITS].into()))
            .unwrap();
        ctx.set_for_key(root, key, child, 0).unwrap();
        ctx.set_for_key(child, key, full, 0).unwrap();
        assert_eq!(ctx.get_for_key(root, boxed), Ok(child));
        assert_eq!(
            ctx.set_property(root, &units("a"), 0, 0),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.delete_for_key(root, boxed), Ok(true));
        ctx.set_property(root, &units("a"), 0, 0).unwrap();
        assert_eq!(
            ctx.set_for_key(root, key, child, 0),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.has_for_key(root, key), Ok(false));
        ctx.set_for_key(child, key, root, 0).unwrap();
        assert_eq!(ctx.get_for_key(child, key), Ok(root));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn symbol_identity_does_not_trigger_array_or_prototype_special_cases() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let array = ctx.make_object(Some(&[])).unwrap();
        let parent = ctx.prototype(array).unwrap();
        let length = ctx.get_property(array, mutation::LENGTH).unwrap();
        for name in ["length", "0", "__proto__"] {
            let key = ctx
                .allocate(Value::Symbol(Arc::new(Some(units(name).into()))))
                .unwrap();
            ctx.set_for_key(array, key, array, 0).unwrap();
            assert_eq!(ctx.get_for_key(array, key), Ok(array));
        }
        assert_eq!(ctx.prototype(array), Some(parent));
        assert_eq!(ctx.get_property(array, mutation::LENGTH), Ok(length));
        assert_eq!(ctx.property_names(array).unwrap().len(), 0);
        assert_eq!(ctx.stringify_json(array, 0).unwrap().unwrap(), "[]");
        OpaqueJSContext::release(id);
    }

    #[test]
    fn sparse_growth_respects_property_capacity_and_deletion_frees_it() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let one = ctx.immediate(ValueBits::from_i32(1)).unwrap();
        let array = ctx
            .make_object(Some(&vec![one; MAX_PROPERTIES - 1]))
            .unwrap();
        let length = || {
            let token = ctx.get_property(array, &units("length")).unwrap();
            ctx.decode(token).unwrap().number().unwrap()
        };
        let key = units("4294967294");
        assert_eq!(
            ctx.set_property(array, &key, one, 0),
            Err(Failure::Execution)
        );
        assert!(!ctx.has_property(array, &key));
        assert_eq!(length(), (MAX_PROPERTIES - 1) as f64);
        assert!(ctx.delete_property(array, &units("0")).unwrap());
        let symbol = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
        ctx.set_for_key(array, symbol, one, 0).unwrap();
        assert_eq!(
            ctx.set_property(array, &key, one, 0),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.delete_for_key(array, symbol), Ok(true));
        ctx.set_property(array, &key, one, 0).unwrap();
        assert_eq!(length(), f64::from(u32::MAX));
        ctx.set_property(array, &units("length"), 0, 0).unwrap();
        assert_eq!(length(), 0.0);
        assert_eq!(ctx.stringify_json(array, 0).unwrap().unwrap(), "[]");
        OpaqueJSContext::release(id);
    }

    #[test]
    fn alias_and_cycle_links_share_the_utf16_budget() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let root = ctx.store_result(result("let x={}; ({a:x,b:x})")).unwrap();
        let child = ctx.get_property(root, &units("a")).unwrap();
        let text = ctx
            .allocate(Value::String(vec![0; MAX_UNITS - 3].into()))
            .unwrap();
        ctx.set_property(child, &units("s"), text, 0).unwrap();
        assert_eq!(
            ctx.set_property(child, &units("c"), root, 0),
            Err(Failure::Execution)
        );
        assert!(ctx.delete_property(root, &units("a")).unwrap());
        ctx.set_property(child, &units("c"), root, 0).unwrap();
        assert_eq!(ctx.stringify_json(root, 0), Err(Failure::Execution));
        assert!(ctx.delete_property(child, &units("c")).unwrap());
        assert_eq!(
            ctx.set_property(root, &units("aa"), 0, 0),
            Err(Failure::Execution)
        );
        assert!(ctx.delete_property(root, &units("b")).unwrap());
        ctx.set_property(root, &units("aa"), 0, 0).unwrap();
        assert_eq!(
            ctx.stringify_json(root, 0).unwrap().unwrap(),
            r#"{"aa":null}"#
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn concurrent_json_observes_consistent_aliases_and_stable_identity() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let obj = ctx.parse_json(&units(r#"{"x":0}"#)).unwrap();
        let old = ctx.decode(obj).unwrap();
        let pair = ctx.make_object(Some(&[obj, obj])).unwrap();
        let writer = ctx.clone();
        let thread = std::thread::spawn(move || {
            for i in 1..=300 {
                let v = writer.immediate(ValueBits::from_i32(i)).unwrap();
                writer.set_property(obj, &units("x"), v, 0).unwrap();
            }
        });
        for _ in 0..300 {
            let text = ctx.stringify_json(pair, 0).unwrap().unwrap();
            let pair = crate::json::parse_utf8(&text).unwrap();
            let items = pair.as_array().unwrap();
            assert_eq!(items[0], items[1]);
        }
        thread.join().unwrap();
        assert!(old.strict_equal(&ctx.decode(obj).unwrap()));
        assert_eq!(ctx.stringify_json(obj, 0).unwrap().unwrap(), r#"{"x":300}"#);
        OpaqueJSContext::release(id);
    }
}
