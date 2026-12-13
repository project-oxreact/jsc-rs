// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the default `Array.prototype.sort` compaction and commit
// order from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     sortCompact
//     sortImpl
//     sortCommit
//     arrayProtoFuncSort
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The stable sort itself is implemented in
// crate::array_sort, whose notices cover the upstream stable-sort and
// string-comparison work.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
 *  Copyright (C) 2003 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */

//! Bounded `Array.prototype.sort` with the default UTF-16 string order. A comparator that is
//! a function is run by the loop the compiler emits, with the steps in `comparator`.

use super::*;
use crate::array::Array;
use crate::array_sort;
use crate::interpreter::HOST_STRING_LIMIT;

// Bound the number of elements and cached comparison keys. A sparse array may
// still have a huge length: only present slots are visited.
pub(super) const MAX_SORT_ELEMENTS: usize = 1 << 20;
const MAX_SORT_KEY_UNITS: usize = 16 << 20;

impl R {
    /// The TypeError of `sort` (or `toSorted`) for a comparator that is neither a function nor
    /// `undefined`, which is thrown whatever the receiver is.
    pub(crate) fn check_sort_comparator(
        &self,
        comparator: Option<&R>,
        sorts_in_place: bool,
    ) -> Result<(), Error> {
        let undefined = R::Scalar(Word::UNDEFINED);
        self.object()?.check_comparator(
            comparator.unwrap_or(&undefined),
            if sorts_in_place { "sort" } else { "toSorted" },
        )
    }

    /// `Array.prototype.sort()` without a comparator.
    ///
    /// Present slots are read in index order, including inherited indexes and
    /// present `undefined` values. Holes are skipped. The snapshot is stably
    /// sorted by the UTF-16 code-unit strings of its non-undefined values, then
    /// written back with `Set` and the remaining own tail is deleted, so
    /// frozen, sealed or read-only receivers throw after any earlier writes.
    pub(crate) fn array_sort(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let comparator = argument(args, 0);
        array.check_comparator(comparator, "sort")?;
        let length = array.array_length()?;
        if length < 2 {
            return Ok(R::Object(array.clone()));
        }
        // The compiled loop takes every call it can, so this is the call that it did not
        // take. A comparator that is a function is script, which this path cannot run.
        if !is_undefined(comparator) {
            return Err(unsupported());
        }

        // An element that is an accessor runs script when it is read or written.
        if !array.sort_elements_are_data()? {
            return Err(unsupported());
        }

        let indices = array.sort_indices(length)?;
        let present = indices.len() as u32;

        let mut values = Vec::with_capacity(indices.len());
        for index in indices {
            values.push(array.array_get(index)?);
        }

        // Array.prototype.sort still converts a lone sortable value, even
        // though no comparison happens. A minimum snapshotted length of two
        // exercises array_sort's conversion path for that case.
        let snapshot_length = if values.len() == 1 { 2 } else { values.len() };
        let mut snapshot = Array::with_length(snapshot_length as u64).map_err(|_| Error::Heap)?;
        for (index, value) in values.into_iter().enumerate() {
            snapshot.set(index as u64, value).map_err(|_| Error::Heap)?;
        }

        let undefined = R::Scalar(Word::UNDEFINED);
        let mut key_units = 0usize;
        array_sort::sort::<R, _, Error>(&mut snapshot, is_undefined, &undefined, |value| {
            utf16_key(value, &mut key_units)
        })
        .map_err(sort_error)?;

        let mut sorted = Vec::with_capacity(present as usize);
        for index in 0..present {
            sorted.push(snapshot.get(u64::from(index)).cloned().ok_or(Error::Heap)?);
        }

        for (index, value) in sorted.into_iter().enumerate() {
            array.array_put(index as u32, value)?;
        }
        for index in array.array_indices()? {
            if index >= present {
                array.array_delete(index)?;
            }
        }
        Ok(R::Object(array.clone()))
    }
}

impl ObjectRef {
    /// The indexes below `length` that `sort` reads, in order: the present slots, inherited
    /// ones included. Holes are skipped. A sparse array may have a huge length, so only
    /// present slots are visited, and more than [`MAX_SORT_ELEMENTS`] of them are refused.
    pub(super) fn sort_indices(&self, length: u32) -> Result<Vec<u32>, Error> {
        let own_count = self
            .0
            .realm
            .space
            .array_present_count(self.0.id)
            .map_err(|_| Error::Property)?
            .unwrap_or(0);
        if own_count > MAX_SORT_ELEMENTS {
            return Err(Error::StringLimit);
        }
        // A dense array without indexed prototype properties needs no
        // deduplication, so use its own-index vector instead of a tree.
        let indices = if self.has_inherited_indexed_properties()? {
            self.array_indices_with_inherited_below(length)?
                .into_iter()
                .collect::<Vec<_>>()
        } else {
            self.array_indices()?
        };
        if indices.len() > MAX_SORT_ELEMENTS {
            return Err(Error::StringLimit);
        }
        Ok(indices)
    }

    /// The TypeError for a comparator that is neither a function nor `undefined`, which
    /// JavaScriptCore throws before it looks at the receiver. `method` is `sort` or
    /// `toSorted`.
    pub(super) fn check_comparator(&self, comparator: &R, method: &str) -> Result<(), Error> {
        if is_undefined(comparator) {
            return Ok(());
        }
        if let R::Object(object) = comparator
            && object.is_callable()?
        {
            return Ok(());
        }
        self.0.realm.refuse(
            "TypeError",
            if method == "sort" {
                "Array.prototype.sort requires the comparator argument to be a function or undefined"
            } else {
                "Array.prototype.toSorted requires the comparator argument to be a function or undefined"
            },
        );
        Err(Error::Property)
    }
}

pub(super) fn sort_error(error: array_sort::Error<Error>) -> Error {
    match error {
        array_sort::Error::Array(_) => Error::Heap,
        array_sort::Error::Callback(error) => error,
    }
}

/// Convert one primitive element to its default sort key, charging the shared UTF-16
/// budget. An object is refused.
pub(in crate::interpreter::object) fn utf16_key(
    value: &R,
    remaining: &mut usize,
) -> Result<Vec<u16>, Error> {
    // An object converts by script (`Symbol.toPrimitive`, `toString`, `valueOf`), which this
    // path cannot run. The compiled loop converts it and passes the string.
    if matches!(value, R::Object(_)) {
        return Err(unsupported());
    }
    let text = value
        .intrinsic_string()?
        .unwrap_or_else(|| value.to_js_string());
    let length = text.string_len().ok_or_else(unsupported)?;
    if length > MAX_SORT_KEY_UNITS.saturating_sub(*remaining) {
        return Err(Error::StringLimit);
    }
    let units = text.try_string_units(HOST_STRING_LIMIT)?.into_owned();
    *remaining += units.len();
    Ok(units)
}

fn unsupported() -> Error {
    Error::Unsupported {
        offset: 0,
        opcode: "op_call",
    }
}
