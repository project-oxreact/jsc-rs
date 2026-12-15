// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Spread errors adapted from WebKit
// Source/JavaScriptCore/builtins/IteratorHelpers.js (performIteration).
// See ../WEBKIT-LICENSES.
//! Intrinsic iteration over the VM's own heap and immutable UTF-16 strings.
//! Bytecode handles observable method lookup and close. A cached intrinsic
//! next on a matching iterator can advance the original heap cursor directly.
//! Host-only consumers must reject methods they cannot invoke.

use super::{
    CollectionFunction, CollectionKind, Error, IteratorMethod, ObjectRef, PropertyKey, R, Realm,
    WellKnown, Word,
};
use crate::handles::Value;
use crate::property::Property;
use std::rc::Rc;

/// What `Symbol.iterator` resolves to for one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IteratorMethodState {
    /// The built-in function for the source's kind.
    Intrinsic,
    /// No property in the receiver or its prototype chain.
    Absent,
    /// `undefined` or `null`: the source has no iterator method.
    Nullish,
    /// Something else that is not a function.
    NotCallable,
    /// A function, or an accessor, that the intrinsic loop cannot run.
    Custom,
}

/// The built-in `Symbol.iterator` functions a source may resolve to.
pub(super) type Expected = (CollectionKind, CollectionFunction);
pub(super) const ARRAY_VALUES: Expected = (
    CollectionKind::Map,
    CollectionFunction::Array(IteratorMethod::Values),
);
pub(super) const IDENTITY: Expected = (CollectionKind::Map, CollectionFunction::Identity);
pub(super) const STRING_ITERATOR: Expected =
    (CollectionKind::Map, CollectionFunction::StringIterator);

// Limit retained keys across nested loops and recursive activations.
const MAX_SNAPSHOT_BYTES: usize = 32 << 20;

pub(super) struct Snapshot {
    keys: Vec<PropertyKey>,
    /// Leading virtual index keys of a typed array, yielded without storing
    /// their names in `keys`.
    typed_indices: u32,
    pub(super) bytes: usize,
}

impl Realm {
    /// Whether `start` may be iterated by the intrinsic loop for `expected`.
    /// `absent_ok` admits a source that has no stored iterator method at all.
    /// A method that is not a function is `false` (not iterable) unless
    /// `not_callable` names the message of the `TypeError` to throw instead.
    /// A function the loop cannot run is unsupported.
    pub(super) fn iterates_intrinsically(
        self: &Rc<Self>,
        start: Value,
        expected: Expected,
        absent_ok: bool,
        not_callable: Option<&'static str>,
    ) -> Result<bool, Error> {
        match self.resolve_iterator(start, expected)? {
            IteratorMethodState::Intrinsic => Ok(true),
            IteratorMethodState::Absent => Ok(absent_ok),
            IteratorMethodState::Nullish => Ok(false),
            IteratorMethodState::NotCallable => match not_callable {
                None => Ok(false),
                Some(message) => {
                    self.refuse("TypeError", message);
                    Err(Error::Property)
                }
            },
            IteratorMethodState::Custom => Err(Error::Unsupported {
                offset: 0,
                opcode: "op_iterator_open",
            }),
        }
    }

    /// Resolves `start[Symbol.iterator]` through the prototype chain without
    /// running an accessor, and compares it with `expected`.
    pub(super) fn resolve_iterator(
        self: &Rc<Self>,
        start: Value,
        expected: Expected,
    ) -> Result<IteratorMethodState, Error> {
        let key = self
            .well_known_key(WellKnown::Iterator)
            .map_err(|_| Error::Heap)?;
        let mut current = Some(start);
        while let Some(id) = current {
            match self
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    let found = self.collection_functions.borrow().get(&value).copied();
                    if found == Some(expected) {
                        return Ok(IteratorMethodState::Intrinsic);
                    }
                    return Ok(match self.load(value)? {
                        R::Object(o) if o.is_callback() => IteratorMethodState::Custom,
                        R::Scalar(word) if word.is_undefined_or_null() => {
                            IteratorMethodState::Nullish
                        }
                        _ => IteratorMethodState::NotCallable,
                    });
                }
                Some(Property::Accessor { .. }) => return Ok(IteratorMethodState::Custom),
                None => {
                    current = self.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
                }
            }
        }
        Ok(IteratorMethodState::Absent)
    }

    /// Whether the shared array iterator still has its intrinsic `next`, which
    /// typed array values iterators inherit.
    pub(super) fn typed_iterator_protocol_is_fast(self: &Rc<Self>) -> Result<bool, Error> {
        let prototype = self.prototypes()?.array_iterator;
        let Some(Property::Data { value, .. }) = self
            .space
            .get_own_property(prototype, &"next".into())
            .map_err(|_| Error::Heap)?
        else {
            return Ok(false);
        };
        Ok(matches!(
            self.collection_functions.borrow().get(&value).copied(),
            Some((_, CollectionFunction::ArrayNext))
        ))
    }

    /// Whether `%StringIteratorPrototype%.next` is still the intrinsic string
    /// iterator `next`.
    pub(super) fn string_iterator_protocol_is_fast(self: &Rc<Self>) -> Result<bool, Error> {
        let prototype = self.prototypes()?.string_iterator;
        let Some(Property::Data { value, .. }) = self
            .space
            .get_own_property(prototype, &"next".into())
            .map_err(|_| Error::Heap)?
        else {
            return Ok(false);
        };
        Ok(matches!(
            self.collection_functions.borrow().get(&value).copied(),
            Some((_, CollectionFunction::StringNext))
        ))
    }
}

fn not_iterable_message(items: &R) -> &'static str {
    match items {
        R::Scalar(word) if word.is_boolean() => {
            if word.as_bool() == Some(true) {
                "true is not iterable"
            } else {
                "false is not iterable"
            }
        }
        R::Scalar(word) if word.as_number().is_some() => "number is not iterable",
        R::BigInt(_) | R::Symbol(_) => "value is not iterable",
        _ => "{} is not iterable",
    }
}

impl super::Runtime<'_> {
    pub(crate) fn not_iterable(&self, items: &R, site: super::Site<'_>) -> Error {
        self.throw_type_error(not_iterable_message(items), site)
    }

    /// Whether `for-in` must use the proxy-aware slow path. A proxy stops the
    /// walk before its own `getPrototypeOf` trap can run, so the ordinary
    /// chain check adds no observable operation.
    pub(crate) fn for_in_has_proxy(&self, source: &R) -> Result<R, Error> {
        let R::Object(object) = source else {
            return Ok(Word::FALSE.into());
        };
        let realm = &object.0.realm;
        let mut current = object.0.id;
        loop {
            // A namespace takes the same path: listing a deferred one
            // evaluates its module, which only `Reflect.ownKeys` can do.
            if realm
                .space
                .proxy_slots(current)
                .map_err(|_| Error::Heap)?
                .is_some()
                || realm
                    .space
                    .is_module_namespace(current)
                    .map_err(|_| Error::Heap)?
            {
                return Ok(Word::TRUE.into());
            }
            let Some(prototype) = realm
                .space
                .get_prototype_of(current)
                .map_err(|_| Error::Heap)?
            else {
                return Ok(Word::FALSE.into());
            };
            current = prototype;
        }
    }

    /// Append the string keys of one `Reflect.ownKeys` snapshot to the raw
    /// for-in key list. A proxy contributes every own string key, matching its
    /// `getOwnPropertyNames` snapshot; an ordinary object contributes only
    /// enumerable keys, as its structure can decide without a trap.
    pub(crate) fn for_in_append_keys(
        &self,
        raw: &R,
        own: &R,
        object: &R,
        site: super::Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(raw) = raw else {
            return Err(Error::Heap);
        };
        let R::Object(own) = own else {
            return Err(Error::Heap);
        };
        let R::Object(object) = object else {
            return Err(Error::Heap);
        };
        let space = &self.realm.space;
        let count = space
            .array_length(own.0.id)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Heap)?;
        let proxy = object.is_proxy();
        for index in 0..count {
            let value = own.array_get(index)?;
            if !value.is_string_like() {
                continue;
            }
            if !proxy {
                let key = value.key()?;
                // An uninitialized namespace export throws here.
                let enumerable = space
                    .get_own_property(object.0.id, &key)
                    .map_err(|error| super::define_property::fail(self, error, site))?
                    .is_some_and(|property| property.enumerable());
                if !enumerable {
                    continue;
                }
            }
            R::Object(raw.clone()).array_push(std::slice::from_ref(&value))?;
        }
        Ok(R::Object(raw.clone()))
    }

    /// Keep the first occurrence of every string key in `raw`, in order.
    pub(crate) fn for_in_unique_keys(&self, raw: &R) -> Result<R, Error> {
        let R::Object(raw) = raw else {
            return Err(Error::Heap);
        };
        let space = &self.realm.space;
        let count = space
            .array_length(raw.0.id)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Heap)?;
        let mut seen = std::collections::HashSet::new();
        let mut keys = Vec::new();
        for index in 0..count {
            let value = raw.array_get(index)?;
            let Some(text) = value.intrinsic_string()? else {
                continue;
            };
            let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
            if seen.insert(units.to_vec()) {
                keys.push(text);
            }
        }
        self.array(keys)
    }

    // A missing mode means call the cached next method. A boolean mode
    // steps the real heap cursor directly, wrapping an indexed read in an
    // entry pair only after any suspended getter has returned.
    pub(crate) fn iterator_cursor_mode(&self, iterator: &R, next: &R) -> Result<R, Error> {
        use crate::objects::IterationKind;
        let absent = Word::UNDEFINED.into();
        let (R::Object(it), R::Object(f)) = (iterator, next) else {
            return Ok(absent);
        };
        let space = &self.realm.space;
        let entries = match f.collection_function() {
            Some((_, CollectionFunction::ArrayNext)) => {
                let Some((mode, target, _)) = space
                    .array_iterator_state(it.identity())
                    .map_err(|_| Error::Heap)?
                else {
                    return Ok(absent);
                };
                let Some(id) = target else {
                    return Ok(Word::FALSE.into());
                };
                let source = self.realm.load(id)?;
                if !source.object()?.is_array()? {
                    if !source.object()?.is_typed_array() {
                        // Generic array-likes must suspend for length and
                        // index getters, including proxy traps.
                        return Ok(source);
                    }
                    false
                } else {
                    mode == IterationKind::Entries
                }
            }
            Some((kind, CollectionFunction::Iterator(IteratorMethod::Next))) => {
                let cursor = space
                    .collection_iterator(it.identity())
                    .map_err(|_| Error::Heap)?;
                if !matches!(cursor,Some((actual,_)) if actual==kind) {
                    return Ok(absent);
                }
                false
            }
            Some((_, CollectionFunction::StringNext)) if it.is_string_iterator() => false,
            _ => return Ok(absent),
        };
        Ok(Word::from_bool(entries).into())
    }

    pub(crate) fn array_cursor_index(&self, iterator: &R) -> Result<R, Error> {
        let (_, target, index) = self
            .realm
            .space
            .array_iterator_state(iterator.object()?.identity())
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Property)?;
        Ok(if target.is_some() {
            Word::from_u32(index)
        } else {
            Word::UNDEFINED
        }
        .into())
    }

    // The index was captured before the length getter. A nested next may
    // already have exhausted the iterator, so never reinstall its target.
    pub(crate) fn advance_borrowed_array(
        &self,
        iterator: &R,
        index: &R,
        length: &R,
    ) -> Result<R, Error> {
        use crate::objects::IterationKind;
        let id = iterator.object()?.identity();
        let space = &self.realm.space;
        let (mode, target, _) = space
            .array_iterator_state(id)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Property)?;
        let index = index.cursor()?;
        let length = length.try_to_number()?.trunc().max(0.);
        if length > f64::from(u32::MAX)
            && let Some(target) = target
            && self.realm.load(target)?.object()?.is_arguments()
        {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "arguments iterator length",
            });
        }
        if f64::from(index) >= length {
            space
                .array_iterator_update(id, index, None)
                .map_err(|_| Error::Heap)?;
            return Ok(Word::UNDEFINED.into());
        }
        let next = index.checked_add(1).ok_or(Error::StringLimit)?;
        space
            .array_iterator_update(id, next, target)
            .map_err(|_| Error::Heap)?;
        // Undefined means exhausted. Zero selects the index alone.
        // Boolean modes select a value or an index/value pair.
        Ok(match mode {
            IterationKind::Keys => Word::from_i32(0),
            IterationKind::Values => Word::FALSE,
            IterationKind::Entries => Word::TRUE,
        }
        .into())
    }
}

impl ObjectRef {
    pub(super) fn iteration_length(&self) -> Result<u32, Error> {
        if let Some(length) = self
            .0
            .realm
            .space
            .array_length(self.0.id)
            .map_err(|_| Error::Heap)?
        {
            return Ok(length);
        }
        // Array iterators are generic. An ordinary receiver can shadow the
        // inherited length, which is read afresh at each step.
        let n = self
            .get(&"length".encode_utf16().collect::<Vec<_>>())?
            .try_to_number()?;
        if n > u32::MAX as f64 {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "op_iterator_next",
            });
        }
        Ok(n as u32)
    }

    fn enumerable(&self, key: &PropertyKey) -> Result<bool, Error> {
        if let Some(units) = key.as_string()
            && let Some(enumerable) = self.typed_index_enumerable(units)
        {
            return Ok(enumerable);
        }
        let space = &self.0.realm.space;
        let mut current = Some(self.0.id);
        while let Some(id) = current {
            if let Some(property) = space.get_own_property(id, key).map_err(|_| Error::Heap)? {
                return Ok(property.enumerable());
            }
            current = space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }
}

impl Realm {
    // An enumerator is a register-owned heap root with immutable key data.
    // The source stays rooted separately. Never snapshot property values.
    pub(in crate::interpreter) fn enumerator(
        self: &Rc<Self>,
        source: &R,
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        let R::Object(object) = source else {
            // Strings use virtual index keys. All other primitives, including
            // null and undefined, have no enumerable keys in this VM.
            return Ok(Word::UNDEFINED.into());
        };
        // Proxy-aware key collection runs in the compiler's slow for-in path.
        // This snapshot is reached only for ordinary sources.
        let typed_indices = match object.typed_array_length() {
            Some(length) => u32::try_from(length).unwrap_or(u32::MAX),
            None => 0,
        };
        let mut keys = self
            .space
            .for_in_keys(object.0.id)
            .map_err(|_| Error::Heap)?;
        if object.is_typed_array() {
            // A canonical numeric name on a typed array is either one of the
            // leading virtual indices or not a property at all.
            keys.retain(|key| {
                key.as_string()
                    .is_none_or(|units| super::typed::canonical_numeric(units).is_none())
            });
        }
        let mut bytes = keys.capacity() * size_of::<PropertyKey>();
        for key in &keys {
            bytes = bytes.saturating_add(size_of_val(key.as_string().ok_or(Error::Property)?));
        }
        if bytes > MAX_SNAPSHOT_BYTES - self.snapshot_bytes.get() {
            return Err(Error::Heap);
        }
        // Even a loop that breaks immediately pays for the snapshot. Charge
        // by storage, independent of an array's potentially sparse length.
        *budget = budget
            .checked_sub(bytes.div_ceil(64))
            .ok_or(Error::BudgetExceeded(offset))?;
        self.collect()?;
        let id = self.space.new_object(None).map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root_with_snapshot(
            id,
            Some(Box::new(Snapshot {
                keys,
                typed_indices,
                bytes,
            })),
        )?))
    }

    /// The state register of a loop over `source`: a collection iterator, an
    /// array iterator or a typed-array iterator (or the iterator itself),
    /// otherwise the source.
    pub(in crate::interpreter) fn open_iteration(
        self: &Rc<Self>,
        source: &R,
        offset: usize,
        spread: bool,
    ) -> Result<R, Error> {
        let unsupported = || Error::Unsupported {
            offset,
            opcode: "op_iterator_open",
        };
        // What the source's `Symbol.iterator` resolves to decides the outcome:
        // `Ok(true)` runs the intrinsic loop, `Ok(false)` is not iterable.
        let gate = |start: Value, expected: Expected, absent_ok: bool| -> Result<bool, Error> {
            match self.iterates_intrinsically(start, expected, absent_ok, None) {
                Err(Error::Unsupported {
                    opcode: "op_iterator_open",
                    ..
                }) => Err(unsupported()),
                other => other,
            }
        };
        match source {
            R::String(_) | R::Rope(_) => {
                let string = self.prototypes()?.string;
                if gate(string, STRING_ITERATOR, false)? {
                    if !self.string_iterator_protocol_is_fast()? {
                        return Err(unsupported());
                    }
                    return Ok(source.clone());
                }
            }
            // A String object iterates the string it holds, unless the
            // iterator method, %StringIteratorPrototype%.next, or its own
            // ToString conversion was replaced.
            R::Object(object) if object.is_string_wrapper() => {
                if gate(object.identity(), STRING_ITERATOR, false)? {
                    if !self.string_iterator_protocol_is_fast()? {
                        return Err(unsupported());
                    }
                    return match object.boxed_primitive() {
                        Ok(Some(text)) => Ok(text),
                        Ok(None) | Err(Error::Unsupported { .. }) => Err(unsupported()),
                        Err(error) => Err(error),
                    };
                }
            }
            // Arguments has its own iterator even when the prototype is null.
            R::Object(object) if object.is_arguments() => {
                if gate(object.identity(), ARRAY_VALUES, true)? {
                    return Ok(source.clone());
                }
            }
            R::Object(object) if object.is_typed_array() => {
                return match self.open_collection_iteration(source, None) {
                    Ok(Some(iterator)) => Ok(iterator),
                    Ok(None) => Err(Error::Thrown {
                        offset,
                        value: self.exception(
                            "TypeError",
                            R::text(if spread {
                                "Spread syntax requires ...iterable[Symbol.iterator] to be a function"
                            } else {
                                "{} is not iterable"
                            }),
                        )?,
                    }),
                    Err(Error::Property) => Err(Error::Thrown {
                        offset,
                        value: self.property_error()?,
                    }),
                    Err(Error::Unsupported {
                        opcode: "op_iterator_open",
                        ..
                    }) => Err(unsupported()),
                    Err(error) => Err(error),
                };
            }
            R::Object(object) if object.is_typed() => {}
            R::Object(object) => {
                // Changing the prototype can remove a collection's iterator.
                // Resolve the first intrinsic iterator before using cell data.
                let roots = self.prototypes()?;
                let mut current = Some(object.identity());
                while let Some(id) = current {
                    if id == roots.array {
                        if object.is_collection_iterator() || object.is_array_iterator() {
                            return Err(unsupported());
                        }
                        if gate(object.identity(), ARRAY_VALUES, false)? {
                            return Ok(source.clone());
                        }
                        break;
                    }
                    if id == roots.map || id == roots.set {
                        let kind = if id == roots.map {
                            CollectionKind::Map
                        } else {
                            CollectionKind::Set
                        };
                        if object.collection_kind() != Some(kind) {
                            break;
                        }
                        return match self.open_collection_iteration(source, None) {
                            Ok(Some(iterator)) => Ok(iterator),
                            Ok(None) => break,
                            Err(Error::Unsupported {
                                opcode: "op_iterator_open",
                                ..
                            }) => Err(unsupported()),
                            Err(error) => Err(error),
                        };
                    }
                    if id == roots.array_iterator {
                        if !object.is_array_iterator() {
                            break;
                        }
                        let next = object.get(&"next".encode_utf16().collect::<Vec<_>>())?;
                        if !matches!(next, R::Object(ref function) if function.collection_function()
                            == Some((CollectionKind::Map, CollectionFunction::ArrayNext)))
                        {
                            return Err(unsupported());
                        }
                        if !gate(object.identity(), IDENTITY, false)? {
                            break;
                        }
                        return Ok(source.clone());
                    }
                    if id == roots.string_iterator {
                        if !object.is_string_iterator() {
                            break;
                        }
                        let next = object.get(&"next".encode_utf16().collect::<Vec<_>>())?;
                        if !matches!(next, R::Object(ref function) if function.collection_function()
                            == Some((CollectionKind::Map, CollectionFunction::StringNext)))
                        {
                            return Err(unsupported());
                        }
                        if !gate(object.identity(), IDENTITY, false)? {
                            break;
                        }
                        return Ok(source.clone());
                    }
                    if id == roots.regexp_string_iterator {
                        if !object.is_regexp_string_iterator() {
                            break;
                        }
                        let next = object.get(&"next".encode_utf16().collect::<Vec<_>>())?;
                        if !matches!(next, R::Object(ref function) if function.collection_function()
                            == Some((CollectionKind::Map, CollectionFunction::RegExpStringNext)))
                        {
                            return Err(unsupported());
                        }
                        if !gate(object.identity(), IDENTITY, false)? {
                            break;
                        }
                        return Ok(source.clone());
                    }
                    if id == roots.map_iterator || id == roots.set_iterator {
                        let kind = if id == roots.map_iterator {
                            CollectionKind::Map
                        } else {
                            CollectionKind::Set
                        };
                        let info = self
                            .space
                            .collection_iterator(object.identity())
                            .map_err(|_| Error::Heap)?;
                        if !matches!(info, Some((flavor, _)) if flavor == kind) {
                            break;
                        }
                        // The intrinsic next method is a real prototype property.
                        // Only a replacement would need a separate script call.
                        let next = object.get(&"next".encode_utf16().collect::<Vec<_>>())?;
                        if !matches!(next, R::Object(ref function) if function.collection_function()
                            == Some((kind, CollectionFunction::Iterator(IteratorMethod::Next))))
                        {
                            return Err(unsupported());
                        }
                        if !gate(object.identity(), IDENTITY, false)? {
                            break;
                        }
                        return Ok(source.clone());
                    }
                    current = self.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
                }
            }
            _ => {}
        }
        // A plain object with an iterator method of its own needs a script call.
        if let R::Object(object) = source
            && !object.is_typed()
            && self.resolve_iterator(object.identity(), IDENTITY)? == IteratorMethodState::Custom
        {
            return Err(unsupported());
        }
        let message = if !spread && matches!(source, R::Object(obj) if obj.is_typed()) {
            "{} is not iterable"
        } else if !spread {
            "Value is not iterable"
        } else if source.as_scalar().is_some_and(Word::is_undefined_or_null) {
            "Spread syntax requires ...iterable not be null or undefined"
        } else {
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function"
        };
        Err(Error::Thrown {
            offset,
            value: self.exception("TypeError", R::text(message))?,
        })
    }
}

impl R {
    pub(in crate::interpreter) fn has_own_key(&self, key: &PropertyKey) -> Result<bool, Error> {
        match self {
            R::Object(object) => object
                .0
                .realm
                .space
                .has_own_property(object.0.id, key)
                .map_err(|_| Error::Heap),
            R::String(_) | R::Rope(_) => Ok(key == &PropertyKey::from("length")
                || key
                    .array_index()
                    .is_some_and(|n| (n as usize) < self.string_len().unwrap())),
            _ => Ok(false),
        }
    }

    pub(in crate::interpreter) fn cursor(&self) -> Result<u32, Error> {
        self.as_scalar()
            .and_then(Word::get_u32)
            .ok_or(Error::Property)
    }

    // A deleted candidate still consumes one unit of the dispatch budget.
    pub(in crate::interpreter) fn next_key(
        &self,
        state: &R,
        mut index: u32,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(u32, R), Error> {
        match self {
            R::String(_) | R::Rope(_) if (index as usize) < self.string_len().unwrap() => {
                return Ok((
                    index.checked_add(1).ok_or(Error::StringLimit)?,
                    R::text(&index.to_string()),
                ));
            }
            R::Object(object) => {
                let snapshot = state.object()?.0.snapshot.as_ref().ok_or(Error::Property)?;
                let typed_indices = snapshot.typed_indices as usize;
                if typed_indices > 0 {
                    // Every index below the live view length is enumerable;
                    // the rest of the original snapshot cannot be. Jump over
                    // an invalid tail instead of walking a huge view.
                    let live = object
                        .typed_array_length()
                        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
                    let limit = typed_indices.min(live);
                    if (index as usize) < limit {
                        let name = index.to_string();
                        index += 1;
                        return Ok((index, R::text(&name)));
                    }
                    if (index as usize) < typed_indices {
                        index = snapshot.typed_indices;
                    }
                }
                while let Some(key) = snapshot.keys.get(index as usize - typed_indices) {
                    index += 1;
                    if object.enumerable(key)? {
                        let name = key.as_string().ok_or(Error::Property)?;
                        return Ok((index, R::String(name.into())));
                    }
                    *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
                }
            }
            _ => {}
        }
        Ok((index, Word::UNDEFINED.into()))
    }

    // None denotes exhaustion. A hole is a successful Get with undefined.
    pub(in crate::interpreter) fn next_value(
        &self,
        index: u32,
        offset: usize,
    ) -> Result<Option<(u32, R)>, Error> {
        match self {
            // The cursor register is not used: the iterator holds its place.
            R::Object(iterator)
                if iterator.is_collection_iterator()
                    || iterator.is_array_iterator()
                    || iterator.is_string_iterator()
                    || iterator.is_regexp_string_iterator() =>
            {
                Ok(iterator.iterator_step_at(offset)?.map(|item| (index, item)))
            }
            R::Object(array) => {
                let length = if array.is_arguments() {
                    array.arguments_length(offset)?
                } else {
                    array.iteration_length()?
                };
                if index >= length {
                    return Ok(None);
                }
                let value = self.get(&Word::from_u32(index).into())?;
                Ok(Some((index + 1, value)))
            }
            R::String(_) | R::Rope(_) => {
                let start = index as usize;
                let Some(unit) = self.code_unit_at(start) else {
                    return Ok(None);
                };
                if (0xd800..=0xdbff).contains(&unit)
                    && let Some(low @ 0xdc00..=0xdfff) = self.code_unit_at(start + 1)
                {
                    return Ok(Some((index + 2, R::String([unit, low].into()))));
                }
                Ok(Some((index + 1, R::String([unit].into()))))
            }
            _ => Err(Error::Property),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What `Symbol.iterator` resolves to decides whether the intrinsic loop may
    // run: the built-in function does, a replacement that is not a function or
    // a missing one does not, and a script function is refused.
    #[test]
    fn resolving_the_iterator_method_tells_intrinsic_from_replaced() {
        let realm = Rc::new(Realm::default());
        let roots = realm.prototypes().unwrap();
        let key = realm.well_known_key(WellKnown::Iterator).unwrap();
        let entries: Expected = (
            CollectionKind::Map,
            CollectionFunction::Iterator(IteratorMethod::Entries),
        );
        let state = |start: Value, expected: Expected| realm.resolve_iterator(start, expected);
        assert_eq!(
            state(roots.map, entries).unwrap(),
            IteratorMethodState::Intrinsic
        );
        // Another built-in function is not this kind's iterator.
        assert_eq!(
            state(roots.set, entries).unwrap(),
            IteratorMethodState::Custom
        );
        assert_eq!(
            state(roots.object, entries).unwrap(),
            IteratorMethodState::Absent
        );

        let object = realm.create(None).unwrap();
        let holder = object.object().unwrap();
        let inherit = |value: R| {
            holder
                .put(key.clone(), value, true, true)
                .map(|()| holder.identity())
        };
        assert_eq!(
            state(inherit(Word::from_i32(5).into()).unwrap(), entries).unwrap(),
            IteratorMethodState::NotCallable
        );
        assert_eq!(
            state(inherit(Word::UNDEFINED.into()).unwrap(), entries).unwrap(),
            IteratorMethodState::Nullish
        );
        let function = realm.symbol_object().unwrap();
        assert_eq!(
            state(inherit(function).unwrap(), entries).unwrap(),
            IteratorMethodState::Custom
        );
    }

    #[test]
    fn snapshots_charge_the_realm_until_the_last_register_releases_them() {
        let realm = Rc::new(Realm::default());
        let base = realm.create(None).unwrap();
        base.object()
            .unwrap()
            .put("k".into(), Word::TRUE.into(), true, true)
            .unwrap();
        assert_eq!(
            realm.enumerator(&base, &mut 0, 17),
            Err(Error::BudgetExceeded(17))
        );
        let mut budget = 100;
        let enumerator = realm.enumerator(&base, &mut budget, 0).unwrap();
        let bytes = realm.snapshot_bytes.get();
        assert!(bytes > 0);
        let copy = enumerator.clone();
        drop(enumerator);
        assert_eq!(realm.snapshot_bytes.get(), bytes);
        drop(copy);
        assert_eq!(realm.snapshot_bytes.get(), 0);

        // Simulate nested active snapshots without allocating 32 MiB.
        realm.snapshot_bytes.set(MAX_SNAPSHOT_BYTES);
        assert_eq!(realm.enumerator(&base, &mut budget, 0), Err(Error::Heap));
    }

    #[test]
    fn inherited_key_is_visited_once_and_deletion_rechecks_the_chain() {
        let realm = Rc::new(Realm::default());
        let parent = realm.create(None).unwrap();
        let proto = parent.object().unwrap();
        for key in ["shared", "inherited"] {
            proto
                .put(key.into(), Word::TRUE.into(), true, true)
                .unwrap();
        }
        let child = realm.create(None).unwrap();
        let obj = child.object().unwrap();
        realm
            .space
            .set_prototype_of(obj.0.id, Some(proto.0.id))
            .unwrap();
        obj.put("shared".into(), Word::FALSE.into(), true, true)
            .unwrap();
        let mut budget = 100;
        let state = realm.enumerator(&child, &mut budget, 0).unwrap();
        obj.delete("shared".into()).unwrap();
        assert_eq!(
            child.next_key(&state, 0, &mut budget, 0).unwrap(),
            (1, R::text("shared"))
        );
        proto.delete("inherited".into()).unwrap();
        assert_eq!(
            child.next_key(&state, 1, &mut 0, 5),
            Err(Error::BudgetExceeded(5))
        );
        assert_eq!(
            child.next_key(&state, 1, &mut budget, 0).unwrap(),
            (2, Word::UNDEFINED.into())
        );
    }
}
