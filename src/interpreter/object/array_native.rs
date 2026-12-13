// SPDX-License-Identifier: BSD-3-Clause
//! Copies of the numbers in ordinary arrays, for native code of the opt-in Baseline tier.

use super::{Error, ObjectRef, PropertyKey};
use crate::objects::array_native::{Snapshot, WriteBack};

impl ObjectRef {
    /// Append the elements of this object to `out` when it is an ordinary array of numbers at
    /// most `limit` long; see [`crate::objects::ObjectSpace::array_numeric_snapshot`]. A proxy,
    /// an `arguments` object, a typed array, a bound function, a wrapper of a primitive and every
    /// other exotic object is [`Snapshot::NotArray`], as it is for the cached array paths.
    pub(crate) fn baseline_numeric_snapshot(
        &self,
        limit: u32,
        out: &mut Vec<u64>,
    ) -> Result<Snapshot, super::Error> {
        if self.is_proxy()
            || self.is_bound()
            || self.is_callback()
            || self.is_arguments()
            || self.is_primitive_wrapper()
            || self.typed_slot().is_some()
            || self.is_wasm()
        {
            return Ok(Snapshot::NotArray);
        }
        let realm = &self.0.realm;
        realm
            .space
            .array_numeric_snapshot(self.0.id, limit, out, |cell| {
                realm.is_exotic_indexed_cell(cell)
            })
            .map_err(|_| super::Error::Heap)
    }

    /// Give the numbers native code stored in the copy of this array back to it; see
    /// [`crate::objects::ObjectSpace::array_write_back`].
    pub(crate) fn baseline_write_back(&self, back: &WriteBack<'_>) -> Result<bool, super::Error> {
        self.0
            .realm
            .space
            .array_write_back(self.0.id, back)
            .map_err(|_| super::Error::Heap)
    }

    /// Whether calls of `push` and `pop` on this array find the original functions of its realm
    /// and the array is one that the host step handles exactly, so that the call can do nothing
    /// a copy of the array cannot do: the answers, in that order, for the two that are `wanted`.
    /// This is the question the compiled call asks with its method check. A method that is the
    /// original function of another realm is not taken for one here, so a `true` is always a
    /// `true` of the check, and the other way round for the realm's own functions.
    pub(crate) fn baseline_plain_mutators(&self, wanted: [bool; 2]) -> Result<[bool; 2], Error> {
        thread_local! {
            static KEYS: [PropertyKey; 2] = [PropertyKey::from("push"), PropertyKey::from("pop")];
        }
        let realm = &self.0.realm;
        let (push, pop) = realm.array_mutator_originals()?;
        let originals = [push, pop];
        let mut original = [false; 2];
        for which in (0..2).filter(|&which| wanted[which]) {
            let mut cursor = Some(self.0.id);
            while let Some(step) = cursor {
                let found = KEYS.with(|keys| realm.space.get_own_property(step, &keys[which]));
                if let Some(property) = found.map_err(|_| Error::Property)? {
                    original[which] = property.value() == Some(&originals[which]);
                    break;
                }
                cursor = realm
                    .space
                    .get_prototype_of(step)
                    .map_err(|_| Error::Property)?;
            }
        }
        let mut plain = [false; 2];
        let mut ordinary = None;
        for which in (0..2).filter(|&which| original[which]) {
            if self.plain_push_pop_shape(which == 0)? {
                if ordinary.is_none() {
                    ordinary = Some(self.has_ordinary_prototypes()?);
                }
                plain[which] = ordinary == Some(true);
            }
        }
        Ok(plain)
    }
}
