// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Set operation order and diagnostics
// adapted from WebKit Source/JavaScriptCore/runtime/SetPrototype.cpp.
/*
 * Copyright (C) 2013-2019 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
//! `Set.prototype` algebra methods: `union`, `intersection`, `difference`,
//! `symmetricDifference`, `isSubsetOf`, `isSupersetOf` and `isDisjointFrom`.
//!
//! The storage path handles realm Sets and Maps. For other objects,
//! `isSupersetOf` and `isDisjointFrom` use VM frames to observe set-like
//! properties and iterate keys. Other methods can still refuse generic
//! set-like arguments.
//!
//! Results are new `Set`s subject to [`MAX_COLLECTION_ENTRIES`]; an operation
//! whose result would exceed that limit throws the collection `RangeError`.

use super::*;
use crate::objects::{CollectionKind, IterationKind, IterationStep};

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    fn algebra_keys(&self, object: &ObjectRef) -> Result<Vec<R>, Error> {
        let realm = self.realm();
        realm
            .space
            .collection_entries(object.0.id)
            .map_err(|_| Error::Heap)?
            .into_iter()
            .map(|(key, _)| realm.load(key))
            .collect()
    }

    fn algebra_has(&self, object: &ObjectRef, key: &R, site: Site<'_>) -> Result<bool, Error> {
        let realm = self.realm();
        let key = realm.collection_key(key, site)?;
        realm
            .space
            .collection_has(object.0.id, &key)
            .map_err(|_| Error::Heap)
    }

    fn algebra_add(&self, target: &ObjectRef, key: &R, site: Site<'_>) -> Result<(), Error> {
        if self.realm().collection_put(target, key, None, site)? {
            Ok(())
        } else {
            Err(self.throw_range_error("Out of memory", site))
        }
    }

    fn algebra_size(&self, object: &ObjectRef) -> Result<usize, Error> {
        self.realm()
            .space
            .collection_size(object.0.id)
            .map_err(|_| Error::Heap)
    }

    fn algebra_result(&self) -> Result<ObjectRef, Error> {
        let result = self.realm().create_collection(CollectionKind::Set)?;
        let R::Object(result) = result else {
            return Err(Error::Heap);
        };
        Ok(result)
    }

    /// The receiver's internal `[[SetData]]` size for `isSupersetOf`.
    pub(crate) fn set_internal_size(&self, receiver: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = receiver else {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        };
        if object.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        Ok(Word::from_number_purified(self.algebra_size(object)? as f64).into())
    }

    /// A live internal keys iterator over the receiver Set, for the size
    /// branch that calls `other.has` while the receiver may be mutated.
    pub(crate) fn set_internal_keys_iterator(
        &self,
        receiver: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = receiver else {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        };
        if object.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        let realm = self.realm();
        realm.collect()?;
        let proto = realm.prototypes()?.set_iterator;
        let id = realm
            .space
            .new_collection_iterator(Some(proto), object.0.id, IterationKind::Keys)
            .map_err(|_| Error::Heap)?;
        realm.load(id)
    }

    /// Advance an internal Set keys iterator without consulting its `next`
    /// property. Returns `[done, value]`.
    pub(crate) fn set_internal_iterator_next(
        &self,
        iterator: &R,
        _site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = iterator else {
            return Err(Error::Heap);
        };
        let (done, value) = match self
            .realm()
            .space
            .collection_iterator_next(object.0.id)
            .map_err(|_| Error::Heap)?
        {
            IterationStep::Done => (Word::TRUE, UNDEFINED),
            IterationStep::Item { key, .. } => (Word::FALSE, self.realm().load(key)?),
        };
        self.array(vec![done.into(), value])
    }

    /// The real-Set/Map fast path, or `undefined` when the argument needs the
    /// generic set-like protocol.
    pub(crate) fn set_superset_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::IsSupersetOf,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    /// The real-Set/Map fast path for `symmetricDifference`, or `undefined`
    /// when the argument needs the generic set-like protocol.
    pub(crate) fn set_symmetric_difference_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::SymmetricDifference,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    /// The real-Set/Map fast path for `difference`, or `undefined` when the
    /// argument needs the generic set-like protocol.
    pub(crate) fn set_difference_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::Difference,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    pub(crate) fn set_remove_value(&self, target: &R, key: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(result) = target else {
            return Err(Error::Property);
        };
        let key = self.realm().collection_key(key, site)?;
        self.realm()
            .space
            .collection_delete(result.0.id, &key)
            .map_err(|_| Error::Heap)?;
        Ok(UNDEFINED)
    }

    /// The real-Set/Map fast path for `intersection`, or `undefined` when the
    /// argument needs the generic set-like protocol.
    pub(crate) fn set_intersection_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::Intersection,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    pub(crate) fn set_new_result(&self) -> Result<R, Error> {
        Ok(R::Object(self.algebra_result()?))
    }

    /// The real-Set/Map fast path for `union`, or `undefined` when the
    /// argument needs the generic set-like protocol.
    pub(crate) fn set_union_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::Union,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    /// Copy the receiver after the argument's `keys().next` has been read.
    pub(crate) fn set_clone_receiver(&self, receiver: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = receiver else {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        };
        if object.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        let result = self.algebra_result()?;
        for key in self.algebra_keys(object)? {
            self.algebra_add(&result, &key, site)?;
        }
        Ok(R::Object(result))
    }

    pub(crate) fn set_add_value(&self, target: &R, key: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(result) = target else {
            return Err(Error::Property);
        };
        self.algebra_add(result, key, site)?;
        Ok(UNDEFINED)
    }

    /// The real-Set/Map fast path for `isSubsetOf`, or `undefined` when the
    /// argument needs the generic set-like protocol.
    pub(crate) fn set_subset_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::IsSubsetOf,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    /// The real-Set/Map fast path for `isDisjointFrom`, or `undefined` when
    /// the argument needs the generic set-like protocol.
    pub(crate) fn set_disjoint_real(
        &self,
        receiver: &R,
        other: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if receiver.collection_kind() != Some(CollectionKind::Set) {
            return Err(self.throw_type_error("Set operation called on non-Set object", site));
        }
        if !matches!(
            other.collection_kind(),
            Some(CollectionKind::Set | CollectionKind::Map)
        ) || !self.set_superset_storage_safe(other)?
        {
            return Ok(UNDEFINED);
        }
        self.set_algebra(
            CollectionMethod::IsDisjointFrom,
            &[receiver.clone(), other.clone()],
            site,
        )
    }

    /// The storage fast path is valid only while the collection still has its
    /// intrinsic prototype and pristine methods. A Set fast path ignores an own
    /// `size` override, as the native watchpoint does, but any own `has`/`keys`
    /// or modified prototype methods fall back to the observable path. A Map
    /// checks all three properties, including `size`.
    fn set_superset_storage_safe(&self, other: &R) -> Result<bool, Error> {
        let Some(kind @ (CollectionKind::Set | CollectionKind::Map)) = other.collection_kind()
        else {
            return Ok(false);
        };
        let R::Object(object) = other else {
            return Ok(false);
        };
        let realm = self.realm();
        let space = &realm.space;
        let roots = realm.prototypes()?;
        let root = match kind {
            CollectionKind::Set => roots.set,
            CollectionKind::Map => roots.map,
        };
        if kind == CollectionKind::Set
            && space
                .get_prototype_of(object.0.id)
                .map_err(|_| Error::Heap)?
                != Some(root)
        {
            return Ok(false);
        }
        let checks: &[(&str, CollectionFunction)] = if kind == CollectionKind::Set {
            &[
                ("has", CollectionFunction::Method(CollectionMethod::Has)),
                ("keys", CollectionFunction::Iterator(IteratorMethod::Values)),
            ]
        } else {
            &[
                ("size", CollectionFunction::Size),
                ("has", CollectionFunction::Method(CollectionMethod::Has)),
                ("keys", CollectionFunction::Iterator(IteratorMethod::Keys)),
            ]
        };
        for (name, expected) in checks {
            let key = PropertyKey::from(*name);
            if space
                .get_own_property(object.0.id, &key)
                .map_err(|_| Error::Heap)?
                .is_some()
            {
                return Ok(false);
            }
            let mut current = if kind == CollectionKind::Set {
                Some(root)
            } else {
                space
                    .get_prototype_of(object.0.id)
                    .map_err(|_| Error::Heap)?
            };
            let mut found = false;
            while let Some(id) = current {
                if let Some(property) = space.get_own_property(id, &key).map_err(|_| Error::Heap)? {
                    if id != root {
                        return Ok(false);
                    }
                    found = match property {
                        Property::Accessor { get, .. } if *expected == CollectionFunction::Size => {
                            self.collection_marker(get, kind, *expected)
                        }
                        Property::Data { value, .. } => {
                            self.collection_marker(value, kind, *expected)
                        }
                        _ => false,
                    };
                    break;
                }
                if id == root {
                    break;
                }
                current = space.get_prototype_of(id).map_err(|_| Error::Heap)?;
            }
            if !found {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn collection_marker(
        &self,
        value: Value,
        kind: CollectionKind,
        expected: CollectionFunction,
    ) -> bool {
        matches!(
            self.realm().collection_functions.borrow().get(&value),
            Some((found, function)) if *found == kind && *function == expected
        )
    }

    pub(crate) fn set_like_object(&self, other: &R, site: Site<'_>) -> Result<R, Error> {
        if matches!(other, R::Object(_)) {
            Ok(UNDEFINED)
        } else {
            Err(self.throw_type_error("Set operation expects first argument to be an object", site))
        }
    }

    pub(crate) fn set_like_size(&self, size: &R, site: Site<'_>) -> Result<R, Error> {
        let number = size.try_to_number()?;
        if number.is_nan() {
            return Err(self.throw_type_error(
                "Set operation expects first argument to have non-NaN 'size' property",
                site,
            ));
        }
        let integer = number.trunc();
        if integer < 0.0 {
            return Err(self.throw_range_error(
                "Set operation expects first argument to have non-negative 'size' property",
                site,
            ));
        }
        let capped = if integer.is_infinite() {
            f64::from(u32::MAX)
        } else {
            integer.min(f64::from(u32::MAX))
        };
        Ok(Word::from_number_purified(capped).into())
    }

    pub(crate) fn set_has_value(&self, receiver: &R, key: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = receiver else {
            return Err(Error::Property);
        };
        Ok(Word::from_bool(self.algebra_has(object, key, site)?).into())
    }

    /// A `Set.prototype` algebra call. The caller has already checked that the
    /// receiver is a `Set` and that `method` applies to it.
    pub(super) fn set_algebra(
        &self,
        method: CollectionMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(receiver) = &args[0] else {
            return Err(Error::Property);
        };
        let other = args.get(1).unwrap_or(&UNDEFINED);
        let R::Object(other) = other else {
            return Err(
                self.throw_type_error("Set operation expects first argument to be an object", site)
            );
        };
        let Some(CollectionKind::Set | CollectionKind::Map) = other.collection_kind() else {
            return Err(unsupported(site));
        };

        match method {
            CollectionMethod::Union => {
                let result = self.algebra_result()?;
                for key in self.algebra_keys(receiver)? {
                    self.algebra_add(&result, &key, site)?;
                }
                for key in self.algebra_keys(other)? {
                    self.algebra_add(&result, &key, site)?;
                }
                Ok(R::Object(result))
            }
            CollectionMethod::Intersection => {
                let this_size = self.algebra_size(receiver)?;
                let other_size = self.algebra_size(other)?;
                let (iterate, check) = if this_size <= other_size {
                    (receiver, other)
                } else {
                    (other, receiver)
                };
                let result = self.algebra_result()?;
                for key in self.algebra_keys(iterate)? {
                    if self.algebra_has(check, &key, site)? {
                        self.algebra_add(&result, &key, site)?;
                    }
                }
                Ok(R::Object(result))
            }
            CollectionMethod::Difference => {
                let result = self.algebra_result()?;
                for key in self.algebra_keys(receiver)? {
                    if !self.algebra_has(other, &key, site)? {
                        self.algebra_add(&result, &key, site)?;
                    }
                }
                Ok(R::Object(result))
            }
            CollectionMethod::SymmetricDifference => {
                let result = self.algebra_result()?;
                for key in self.algebra_keys(receiver)? {
                    if !self.algebra_has(other, &key, site)? {
                        self.algebra_add(&result, &key, site)?;
                    }
                }
                for key in self.algebra_keys(other)? {
                    if !self.algebra_has(receiver, &key, site)? {
                        self.algebra_add(&result, &key, site)?;
                    }
                }
                Ok(R::Object(result))
            }
            CollectionMethod::IsSubsetOf => {
                if self.algebra_size(receiver)? > self.algebra_size(other)? {
                    return Ok(R::Scalar(Word::from_bool(false)));
                }
                for key in self.algebra_keys(receiver)? {
                    if !self.algebra_has(other, &key, site)? {
                        return Ok(R::Scalar(Word::from_bool(false)));
                    }
                }
                Ok(R::Scalar(Word::from_bool(true)))
            }
            CollectionMethod::IsSupersetOf => {
                if self.algebra_size(receiver)? < self.algebra_size(other)? {
                    return Ok(R::Scalar(Word::from_bool(false)));
                }
                for key in self.algebra_keys(other)? {
                    if !self.algebra_has(receiver, &key, site)? {
                        return Ok(R::Scalar(Word::from_bool(false)));
                    }
                }
                Ok(R::Scalar(Word::from_bool(true)))
            }
            CollectionMethod::IsDisjointFrom => {
                let this_size = self.algebra_size(receiver)?;
                let other_size = self.algebra_size(other)?;
                let (iterate, check) = if this_size <= other_size {
                    (receiver, other)
                } else {
                    (other, receiver)
                };
                for key in self.algebra_keys(iterate)? {
                    if self.algebra_has(check, &key, site)? {
                        return Ok(R::Scalar(Word::from_bool(false)));
                    }
                }
                Ok(R::Scalar(Word::from_bool(true)))
            }
            _ => unreachable!("not a set algebra method"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::{CollectionKey, MAX_COLLECTION_ENTRIES};

    fn site() -> Site<'static> {
        Site {
            offset: 0,
            text: &[],
        }
    }

    #[test]
    fn union_reports_oversized_results() {
        let realm = Rc::new(Realm::default());
        let left = realm.create_collection(CollectionKind::Set).unwrap();
        let right = realm.create_collection(CollectionKind::Set).unwrap();
        let R::Object(left_object) = &left else {
            panic!("set is an object")
        };
        let R::Object(right_object) = &right else {
            panic!("set is an object")
        };
        for index in 0..MAX_COLLECTION_ENTRIES {
            let key = CollectionKey::number(index as f64);
            let value = Value::number(index as f64);
            assert!(
                realm
                    .space
                    .collection_set(left_object.0.id, key, value, value)
                    .unwrap()
            );
        }
        let key = CollectionKey::number(MAX_COLLECTION_ENTRIES as f64);
        let value = Value::number(MAX_COLLECTION_ENTRIES as f64);
        assert!(
            realm
                .space
                .collection_set(right_object.0.id, key, value, value)
                .unwrap()
        );
        let runtime = Runtime::new(&realm);
        let args = [left, right];
        assert!(matches!(
            runtime.set_algebra(CollectionMethod::Union, &args, site()),
            Err(Error::Thrown { .. })
        ));
    }
}
