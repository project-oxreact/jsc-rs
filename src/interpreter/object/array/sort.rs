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

//! Bounded `Array.prototype.sort` with the default UTF-16 string order.

use super::*;
use crate::array::Array;
use crate::array_sort;
use crate::interpreter::HOST_STRING_LIMIT;

// Bound the number of elements and cached comparison keys. A sparse array may
// still have a huge length: only present slots are visited.
const MAX_SORT_ELEMENTS: usize = 1 << 20;
const MAX_SORT_KEY_UNITS: usize = 16 << 20;

impl R {
    /// `Array.prototype.sort()` without a comparator.
    ///
    /// Present slots are read in index order, including inherited indexes and
    /// present `undefined` values. Holes are skipped. The snapshot is stably
    /// sorted by the UTF-16 code-unit strings of its non-undefined values, then
    /// written back with `Set` and the remaining own tail is deleted, so
    /// frozen, sealed or read-only receivers throw after any earlier writes.
    pub(crate) fn array_sort(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        if !is_undefined(argument(args, 0)) {
            return Err(unsupported());
        }
        let length = array.array_length()?;
        if length < 2 {
            return Ok(R::Object(array.clone()));
        }

        let own_count = array
            .0
            .realm
            .space
            .array_present_count(array.0.id)
            .map_err(|_| Error::Property)?
            .unwrap_or(0);
        if own_count > MAX_SORT_ELEMENTS {
            return Err(Error::StringLimit);
        }
        // A dense array without indexed prototype properties needs no
        // deduplication, so use its own-index vector instead of a tree.
        let indices = if array.has_inherited_indexed_properties()? {
            array
                .array_indices_with_inherited_below(length)?
                .into_iter()
                .collect::<Vec<_>>()
        } else {
            array.array_indices()?
        };
        if indices.len() > MAX_SORT_ELEMENTS {
            return Err(Error::StringLimit);
        }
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

pub(super) fn sort_error(error: array_sort::Error<Error>) -> Error {
    match error {
        array_sort::Error::Array(_) => Error::Heap,
        array_sort::Error::Callback(error) => error,
    }
}

/// Convert one non-undefined element to its default sort key, charging the
/// shared UTF-16 budget. Dates need a time zone and are rejected.
pub(super) fn utf16_key(value: &R, remaining: &mut usize) -> Result<Vec<u16>, Error> {
    if let R::Object(object) = value
        && object.date_value().is_some()
    {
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
