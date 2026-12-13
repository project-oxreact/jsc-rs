// SPDX-License-Identifier: BSD-3-Clause
//! Copies of the numbers in ordinary arrays, for native code of the opt-in Baseline tier.

use super::ObjectRef;
use crate::objects::array_native::Snapshot;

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
        self.0
            .realm
            .space
            .array_numeric_snapshot(self.0.id, limit, out)
            .map_err(|_| super::Error::Heap)
    }
}
