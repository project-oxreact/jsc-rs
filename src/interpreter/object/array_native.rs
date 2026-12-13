// SPDX-License-Identifier: BSD-3-Clause
//! Copies of the numbers in ordinary arrays, for native code of the opt-in Baseline tier.

use super::ObjectRef;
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
}
