// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Spread errors adapted from WebKit
// Source/JavaScriptCore/builtins/IteratorHelpers.js (performIteration).
// See ../WEBKIT-LICENSES.
//! Intrinsic iteration over the VM's own heap and immutable UTF-16 strings.
//! No user callbacks, Symbol.iterator lookup or iterator close hooks.

use super::{CollectionKind, Error, ObjectRef, PropertyKey, R, Realm, Word};
use std::rc::Rc;

// Limit retained keys across nested loops and recursive activations.
const MAX_SNAPSHOT_BYTES: usize = 32 << 20;

pub(super) struct Snapshot {
    keys: Vec<PropertyKey>,
    pub(super) bytes: usize,
}

impl ObjectRef {
    pub(super) fn inherits_array_iterator(&self) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let array = realm.prototypes()?.array;
        let mut current = Some(self.0.id);
        while let Some(id) = current {
            if id == array {
                return Ok(true);
            }
            current = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }

    fn iteration_length(&self) -> Result<u32, Error> {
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
        // Element names of a typed array are not own properties of its cell.
        if object.is_typed() {
            return Err(Error::Unsupported {
                offset,
                opcode: "op_get_property_enumerator",
            });
        }
        let keys = self
            .space
            .for_in_keys(object.0.id)
            .map_err(|_| Error::Heap)?;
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
            Some(Box::new(Snapshot { keys, bytes })),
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
        match source {
            R::String(_) | R::Rope(_) => return Ok(source.clone()),
            // Arguments has its own iterator even when the prototype is null.
            R::Object(object) if object.is_arguments() => return Ok(source.clone()),
            R::Object(object) if object.is_typed_array() => {
                return match self.open_collection_iteration(source) {
                    Ok(Some(iterator)) => Ok(iterator),
                    Ok(None) => Err(unsupported()),
                    Err(Error::Property) => Err(Error::Thrown {
                        offset,
                        value: self.property_error()?,
                    }),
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
                        return Ok(source.clone());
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
                        return self.open_collection_iteration(source)?.ok_or(Error::Heap);
                    }
                    if id == roots.array_iterator {
                        if !object.is_array_iterator() {
                            break;
                        }
                        if object.has("next".into())? {
                            return Err(unsupported());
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
                            == Some((kind, super::CollectionFunction::Iterator(super::IteratorMethod::Next))))
                        {
                            return Err(unsupported());
                        }
                        return Ok(source.clone());
                    }
                    current = self.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
                }
            }
            _ => {}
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
                while let Some(key) = snapshot.keys.get(index as usize) {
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
                if iterator.is_collection_iterator() || iterator.is_array_iterator() =>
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
