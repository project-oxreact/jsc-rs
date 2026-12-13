// SPDX-License-Identifier: BSD-3-Clause
//! Owned copies of the numbers in a dense array, for the opt-in Baseline tier.
//!
//! A Baseline entry copies the elements of the plain numeric arrays its native code reads into
//! words it owns, and gives them back when the code leaves. The two functions here are the
//! heap's side of that: one copies the numbers out, one puts changed numbers back. Both go
//! through [`Vm::read`] and [`Vm::write`] like every other access to a cell, so nothing here
//! holds on to the array and no address of it leaves the heap.

use super::{ObjError, ObjectSpace, Slot, Value};

/// What a copy of the elements of an array into owned words found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Snapshot {
    /// Every element below `length` is a number and the words were appended. `writable` says
    /// that every one of them is a data element a store replaces.
    Taken { length: u32, writable: bool },
    /// The object is not an array exotic object.
    NotArray,
    /// The array is longer than the caller allows.
    TooLong,
    /// An index below `length` holds nothing.
    Hole,
    /// An element is not a number: a string, an object, a boolean, `undefined` or `null`.
    NotNumber,
    /// An element is an accessor, whose getter is script.
    Accessor,
}

impl ObjectSpace {
    /// Append the raw words of the elements of `object` to `out` when it is a dense array of
    /// numbers at most `limit` long: no hole, no accessor and no value that is not a number.
    /// On any other outcome `out` is left as it was.
    ///
    /// A read of an index below `length` of such an array is its own data element whatever the
    /// prototypes hold, so the words answer reads of those indexes for as long as the array is
    /// not changed. The words are scalars: no cell, string or address is copied.
    pub(crate) fn array_numeric_snapshot(
        &self,
        object: Value,
        limit: u32,
        out: &mut Vec<u64>,
    ) -> Result<Snapshot, ObjError> {
        self.object(object)?;
        let start = out.len();
        let outcome = self.vm.read(object, |o| {
            if o.proxy.is_some() || o.module_namespace {
                return Snapshot::NotArray;
            }
            let Some(elements) = o.array.as_ref() else {
                return Snapshot::NotArray;
            };
            let length = elements.length();
            if length > limit {
                return Snapshot::TooLong;
            }
            out.reserve(length as usize);
            let mut expected = 0u32;
            let mut writable = true;
            for (index, slot) in elements.iter() {
                if index != expected {
                    return Snapshot::Hole;
                }
                match slot {
                    Slot::Data(Value::Scalar(word))
                        if word.is_number() && word.is_well_formed() =>
                    {
                        out.push(word.raw());
                    }
                    Slot::Data(_) => return Snapshot::NotNumber,
                    Slot::Accessor { .. } => return Snapshot::Accessor,
                }
                writable &= elements
                    .attributes(u64::from(index))
                    .is_some_and(|attributes| attributes.writable);
                expected += 1;
            }
            if expected == length {
                Snapshot::Taken { length, writable }
            } else {
                Snapshot::Hole
            }
        })?;
        if !matches!(outcome, Snapshot::Taken { .. }) {
            out.truncate(start);
        }
        Ok(outcome)
    }
}
