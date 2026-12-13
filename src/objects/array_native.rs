// SPDX-License-Identifier: BSD-3-Clause
//! Owned copies of the numbers in a dense array, for the opt-in Baseline tier.
//!
//! A Baseline entry copies the elements of the plain numeric arrays its native code reads into
//! words it owns, and gives them back when the code leaves. The two functions here are the
//! heap's side of that: one copies the numbers out, one puts changed numbers back. Both go
//! through [`Vm::read`] and [`Vm::write`] like every other access to a cell, so nothing here
//! holds on to the array and no address of it leaves the heap.

use super::{ElementAttributes, ObjError, ObjectSpace, Slot, Value};
use crate::values::ValueBits;
use std::ops::Range;

/// What a copy of the elements of an array into owned words found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Snapshot {
    /// Every element below `length` is a number and the words were appended.
    Taken {
        length: u32,
        /// Every element is a writable data element, so a store replaces it.
        writable: bool,
        /// Every element is writable, enumerable and configurable and `length` is writable, so
        /// the array can be truncated to any length it has.
        shrinkable: bool,
        /// The array is extensible, its `length` is writable and no prototype can see or
        /// intercept a new index, so a store at `length` appends.
        appendable: bool,
    },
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
        is_exotic_proto: impl FnMut(Value) -> bool,
    ) -> Result<Snapshot, ObjError> {
        self.object(object)?;
        let start = out.len();
        let mut extensible = false;
        let mut length_writable = false;
        let mut proto = None;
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
            let mut default_attributes = true;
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
                let attributes = elements.attributes(u64::from(index));
                writable &= attributes.is_some_and(|attributes| attributes.writable);
                default_attributes &= attributes == Some(ElementAttributes::all());
                expected += 1;
            }
            if expected != length {
                return Snapshot::Hole;
            }
            extensible = o.extensible;
            length_writable = elements.is_length_writable();
            proto = o.proto;
            Snapshot::Taken {
                length,
                writable,
                shrinkable: default_attributes && length_writable,
                appendable: false,
            }
        })?;
        match outcome {
            Snapshot::Taken {
                length,
                writable,
                shrinkable,
                ..
            } => {
                // A new index can be seen by a prototype that holds an indexed property or is
                // exotic, so the chain is walked once for the entry; nothing runs during it.
                let appendable = extensible
                    && length_writable
                    && self.prototype_chain_index_clean(proto, is_exotic_proto)?;
                Ok(Snapshot::Taken {
                    length,
                    writable,
                    shrinkable,
                    appendable,
                })
            }
            other => {
                out.truncate(start);
                Ok(other)
            }
        }
    }

    /// Give the numbers native code stored back to the array they were copied from.
    ///
    /// Returns `false` without changing anything it has not already changed when the array is
    /// not as it was copied, which cannot happen while nothing else runs between the copy and
    /// this call; the caller counts it and fails the entry.
    pub(crate) fn array_write_back(
        &self,
        object: Value,
        back: &WriteBack<'_>,
    ) -> Result<bool, ObjError> {
        self.object(object)?;
        Ok(self.vm.write(object, |o| {
            let Some(elements) = o.array.as_mut() else {
                return false;
            };
            if elements.length() != back.original || back.words.len() < back.length as usize {
                return false;
            }
            // Elements at or above the least length reached were dropped, and the ones that
            // were put back below `length` were all stored, so they are in the dirty range.
            if back.minimum < back.original && elements.set_length(u64::from(back.minimum)).is_err()
            {
                return false;
            }
            let end = back.dirty.end.min(back.length);
            for index in back.dirty.start..end {
                let word = back.words[index as usize];
                let value = Slot::Data(Value::Scalar(ValueBits::from_raw(word)));
                let attributes = elements
                    .attributes(u64::from(index))
                    .unwrap_or_else(ElementAttributes::all);
                if index > elements.length()
                    || elements
                        .store_element(u64::from(index), value, attributes)
                        .is_err()
                {
                    return false;
                }
            }
            elements.length() == back.length
        })?)
    }
}

/// The numbers native code left in the copy of an array and what became of its length.
pub(crate) struct WriteBack<'a> {
    /// The copy, one word per element up to `length`.
    pub words: &'a [u64],
    /// The length the array had when it was copied, the least length it had while native code
    /// ran and the length it has now.
    pub original: u32,
    pub minimum: u32,
    pub length: u32,
    /// The element indexes stored to.
    pub dirty: Range<u32>,
}
