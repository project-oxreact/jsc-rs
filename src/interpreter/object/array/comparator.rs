// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the order of operations of `Array.prototype.sort` and
// `toSorted` with a comparator from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     sortCompact
//     sortCommit
//     sortImpl
//     arrayProtoFuncSort
//     arrayProtoFuncToSorted
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The BSD 3-Clause license above applies to the original
// jsc-rs work in this file; it does not replace or override the WebKit license
// terms. The stable sort itself is in crate::comparator_sort, whose notices
// cover the upstream stable-sort work.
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

//! `sort` and `toSorted` of an array with a comparator that is a function.
//!
//! The comparator is script code, so the compiler emits the loop that calls it
//! (`Compiler::typed_sort`, shared with the typed arrays) and the steps in
//! `typed::sorting` are what that loop asks of the heap. What is specific to arrays is
//! here, in the order of JavaScriptCore's `sortImpl`:
//!
//! * `sortCompact`: the elements are read once, before the first call. `sort` reads the
//!   present slots below the length, inherited ones included, and skips holes. `toSorted`
//!   reads every index, so a hole is an `undefined`. Elements that are `undefined` are
//!   counted and not sorted; they go after the others.
//! * The sort ([`crate::comparator_sort`]) works on positions in that snapshot, which is
//!   kept in a hidden array so that the collector sees it. The comparator may change the
//!   array as it likes; the sort does not look at it again until the end.
//! * `sortCommit`: for `sort`, the sorted values are put at `0..`, then the `undefined`
//!   ones, and the own slots that remain below the length captured at the start are deleted.
//!   A put that fails (a frozen or read-only array) throws after the puts before it, as
//!   natively. For `toSorted` the result is a new dense array.
//!
//! Elements that are accessors, own or inherited, run script when read or written, which
//! this path cannot do, so a sort that would meet one is refused.

use super::copying::{new_result, put_data};
use super::sort::MAX_SORT_ELEMENTS;
use super::*;
use crate::comparator_sort::Sort;

/// What `sortCompact` will read, before anything is reserved for it.
pub(in crate::interpreter::object) struct SortPlan {
    length: u32,
    /// The indexes to read for `sort`, and `None` for `toSorted`, which reads them all.
    indices: Option<Vec<u32>>,
}

impl SortPlan {
    /// The number of elements the snapshot may hold.
    pub(in crate::interpreter::object) fn count(&self) -> usize {
        self.indices.as_ref().map_or(self.length as usize, Vec::len)
    }
}

/// The sort of an array in progress, apart from the snapshot, which is in the hidden array
/// the sort's object points to: its element 0 is the receiver and the sorted elements follow.
pub(in crate::interpreter::object) struct ArraySort {
    sort: Sort,
    undefined_count: u32,
    /// The length when the sort began, which bounds what the commit deletes.
    length: u32,
    copies: bool,
}

impl ObjectRef {
    /// Whether every element `sort` could read or write is a data property: the array's own,
    /// and those of its prototypes.
    fn sort_elements_are_data(&self) -> Result<bool, Error> {
        let space = &self.0.realm.space;
        if !space
            .array_has_only_data(self.0.id)
            .map_err(|_| Error::Property)?
        {
            return Ok(false);
        }
        let mut current = space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Property)?;
        while let Some(id) = current {
            if let Some(indices) = space.array_own_indices(id).map_err(|_| Error::Property)? {
                if !indices.is_empty()
                    && !space.array_has_only_data(id).map_err(|_| Error::Property)?
                {
                    return Ok(false);
                }
            } else {
                for key in space.own_keys(id).map_err(|_| Error::Property)? {
                    if key.array_index().is_none() {
                        continue;
                    }
                    let property = space
                        .get_own_property(id, &key)
                        .map_err(|_| Error::Property)?;
                    if property.is_some_and(|property| property.value().is_none()) {
                        return Ok(false);
                    }
                }
            }
            current = space.get_prototype_of(id).map_err(|_| Error::Property)?;
        }
        Ok(true)
    }

    /// The elements `sort` (or `toSorted` when `copies`) would read, or `None` when the
    /// method itself must run: fewer than two elements, which do nothing observable, or
    /// elements that would run script.
    pub(in crate::interpreter::object) fn array_sort_plan(
        &self,
        copies: bool,
    ) -> Result<Option<SortPlan>, Error> {
        let length = self.array_length()?;
        if length < 2 || !self.sort_elements_are_data()? {
            return Ok(None);
        }
        let indices = if copies {
            if length as usize > MAX_SORT_ELEMENTS {
                return Err(Error::StringLimit);
            }
            None
        } else {
            Some(self.sort_indices(length)?)
        };
        Ok(Some(SortPlan { length, indices }))
    }

    /// Reads the elements of `plan` into a new hidden array, as `sortCompact` does, and
    /// starts the sort of the ones that are not `undefined`. The hidden array is answered
    /// with the sort, or `None` when the sort cannot be had.
    pub(in crate::interpreter::object) fn array_sort_start(
        &self,
        plan: SortPlan,
        copies: bool,
    ) -> Result<Option<(ArraySort, ObjectRef)>, Error> {
        let count = u32::try_from(plan.count()).map_err(|_| Error::StringLimit)?;
        let R::Object(holder) = self
            .0
            .realm
            .create_dense_array(count.checked_add(1).ok_or(Error::StringLimit)?)?
        else {
            return Err(Error::Heap);
        };
        put_data(&holder, 0, R::Object(self.clone()))?;
        let mut kept = 0u32;
        let mut undefined_count = 0u32;
        let mut read = |index: u32| -> Result<(), Error> {
            let value = self.array_get(index)?;
            if is_undefined(&value) {
                undefined_count += 1;
            } else {
                kept += 1;
                put_data(&holder, kept, value)?;
            }
            Ok(())
        };
        match &plan.indices {
            Some(indices) => {
                for &index in indices {
                    read(index)?;
                }
            }
            None => {
                for index in 0..plan.length {
                    read(index)?;
                }
            }
        }
        let Some(sort) = Sort::new(kept as usize) else {
            return Ok(None);
        };
        Ok(Some((
            ArraySort {
                sort,
                undefined_count,
                length: plan.length,
                copies,
            },
            holder,
        )))
    }
}

impl ArraySort {
    /// The bytes the sort holds, for the caller to reserve: the positions and their working
    /// set, and the elements in the hidden array.
    pub(in crate::interpreter::object) fn reserved_bytes(plan: &SortPlan) -> Option<u64> {
        (plan.count() as u64).checked_mul(16)
    }

    pub(in crate::interpreter::object) fn sort_mut(&mut self) -> &mut Sort {
        &mut self.sort
    }

    pub(in crate::interpreter::object) fn sort(&self) -> &Sort {
        &self.sort
    }

    /// The element at `position` of the snapshot, which `holder` keeps after the receiver.
    pub(in crate::interpreter::object) fn element(
        holder: &ObjectRef,
        position: u32,
    ) -> Result<R, Error> {
        holder.array_get(position.checked_add(1).ok_or(Error::Heap)?)
    }

    /// `sortCommit`: puts the sorted elements into the receiver, or builds the result of
    /// `toSorted`, and answers it.
    pub(in crate::interpreter::object) fn commit(&self, holder: &ObjectRef) -> Result<R, Error> {
        let R::Object(receiver) = holder.array_get(0)? else {
            return Err(Error::Heap);
        };
        let sorted = self.sort.sorted();
        let undefined = R::Scalar(Word::UNDEFINED);
        if self.copies {
            let result = new_result(&receiver, self.length)?;
            let mut at = 0u32;
            for &position in sorted {
                put_data(&result, at, Self::element(holder, position)?)?;
                at += 1;
            }
            for _ in 0..self.undefined_count {
                put_data(&result, at, undefined.clone())?;
                at += 1;
            }
            return Ok(R::Object(result));
        }
        for (index, &position) in sorted.iter().enumerate() {
            receiver.array_put(index as u32, Self::element(holder, position)?)?;
        }
        let undefined_end = sorted.len() as u32 + self.undefined_count;
        for index in sorted.len() as u32..undefined_end {
            receiver.array_put(index, undefined.clone())?;
        }
        for index in receiver.array_indices()? {
            if (undefined_end..self.length).contains(&index) {
                receiver.array_delete(index)?;
            }
        }
        Ok(R::Object(receiver))
    }
}
