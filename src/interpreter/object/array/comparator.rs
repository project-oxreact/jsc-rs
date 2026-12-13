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

//! `sort` and `toSorted` of an array, with a comparator that is a function or by default.
//!
//! The comparator, and the `toString` of an element that is an object, is script code, so
//! the compiler emits the loop that calls it (`Compiler::typed_sort`, shared with the typed
//! arrays) and the steps in `typed::sorting` are what that loop asks of the heap. What is
//! specific to arrays is here, in the order of JavaScriptCore's `sortImpl`:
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
//! Without a comparator the elements are first converted to strings, in order and one at
//! a time, as `sortImpl` does before it sorts: the conversion of an element that is an
//! object is script (`Symbol.toPrimitive`, `toString`, `valueOf`) and the compiled loop
//! runs it, while the conversion of a primitive is made here. The keys are compared by
//! UTF-16 code units, the order that the radix sort of the original produces, and ties keep
//! the order of the snapshot. A conversion that throws leaves the array as it was.
//!
//! Elements that are accessors, own or inherited, an object that is not an array, and a
//! proxy run script when read or written, which the host cannot do. Such a sort is made by
//! two loops of bytecode (`compiler::array_sort_access`) around the same machinery: the
//! first reads `length`, then each index with `HasProperty` and `Get`, and gives what it
//! reads to [`ArraySort::push`]; the second writes the sorted values back with `Set`, then
//! the `undefined` ones, then deletes what is left below the captured length, throwing as
//! `sortCommit` does. `toSorted` reads every index with `Get` into a new array that the
//! ordinary sort then orders.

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

/// Who reads and writes the elements of a sort.
pub(in crate::interpreter::object) enum SortChoice {
    /// The method itself runs: nothing is observable.
    Method,
    /// The host reads the elements of the plan.
    Host(SortPlan),
    /// The elements run script when read or written: bytecode does both.
    Generic,
}

/// The sort of an array in progress, apart from the snapshot, which is in the hidden array
/// the sort's object points to: its element 0 is the receiver and the sorted elements follow.
pub(in crate::interpreter::object) struct ArraySort {
    order: Order,
    undefined_count: u32,
    /// The elements that are not `undefined`, which the snapshot holds.
    kept: u32,
    /// The length when the sort began, which bounds what the commit deletes.
    length: u64,
    copies: bool,
    /// Whether the elements are read and written by bytecode, not by the host.
    generic: bool,
}

/// How the snapshot is put in order.
enum Order {
    /// A sort whose elements are still being read, by a comparator unless `true`.
    Collecting(bool),
    /// By a comparator that is a function: the sort asks for each comparison.
    Comparator(Sort),
    /// By the strings of the elements.
    Keys(Keys),
}

/// The strings of the elements, which are the default sort's keys. They are made in order,
/// one per position of the snapshot; the position after the last one made is the next to
/// convert.
struct Keys {
    keys: Vec<Vec<u16>>,
    count: u32,
    /// The code units the keys hold, which the caller bounds.
    units: usize,
    sorted: Vec<u32>,
}

impl ObjectRef {
    /// Whether `Array.prototype` is on the prototype chain, which makes `sort` and `toSorted`
    /// the methods the object calls. A proxy without a `get` trap is followed to its target.
    pub(crate) fn inherits_array_prototype(&self) -> Result<bool, Error> {
        let mut object = self.clone();
        while object.is_proxy() {
            let Some(target) = object.untrapped("get")? else {
                return Ok(false);
            };
            object = target;
        }
        let realm = &object.0.realm;
        let space = &realm.space;
        let mut link = Some(object.0.id);
        while let Some(current) = link {
            if realm
                .globals
                .roots
                .borrow()
                .iter()
                .any(|roots| roots.array == current)
            {
                return Ok(true);
            }
            link = space
                .get_prototype_of(current)
                .map_err(|_| Error::Property)?;
        }
        Ok(false)
    }

    /// Whether every element `sort` could read or write is a data property: the array's own,
    /// and those of its prototypes.
    pub(super) fn sort_elements_are_data(&self) -> Result<bool, Error> {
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
            // A proxy answers `has` and `get` with script.
            if space.proxy_slots(id).is_ok_and(|slots| slots.is_some()) {
                return Ok(false);
            }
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

    /// How `sort` (or `toSorted` when `copies`) goes about this array, `fresh` when it is the
    /// copy of `toSorted`: the host reads the
    /// elements it has, the bytecode reads them because they would run script, or the
    /// method itself runs because there is nothing observable to do.
    pub(in crate::interpreter::object) fn array_sort_choice(
        &self,
        copies: bool,
        fresh: bool,
    ) -> Result<SortChoice, Error> {
        let length = self.array_length()?;
        // `sort` does not look at fewer than two elements, but `toSorted` reads each one.
        if length < 2 && (!copies || length == 0) {
            return Ok(SortChoice::Method);
        }
        // A copy that `toSorted` made holds every element as its own data property, so what
        // its prototypes hold is never read or written.
        if !fresh && !self.sort_elements_are_data()? {
            return Ok(SortChoice::Generic);
        }
        if length < 2 {
            return Ok(SortChoice::Method);
        }
        let indices = if copies {
            if length as usize > MAX_SORT_ELEMENTS {
                return Err(Error::StringLimit);
            }
            None
        } else {
            Some(self.sort_indices(length)?)
        };
        Ok(SortChoice::Host(SortPlan { length, indices }))
    }

    /// Reads the elements of `plan` into a new hidden array, as `sortCompact` does, and
    /// starts the sort of the ones that are not `undefined`. The hidden array is answered
    /// with the sort, or `None` when the sort cannot be had.
    pub(in crate::interpreter::object) fn array_sort_start(
        &self,
        plan: SortPlan,
        copies: bool,
        by_keys: bool,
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
        let order = if by_keys {
            let mut keys = Vec::new();
            keys.try_reserve_exact(kept as usize)
                .map_err(|_| Error::StringLimit)?;
            Order::Keys(Keys {
                keys,
                count: kept,
                units: 0,
                sorted: Vec::new(),
            })
        } else {
            let Some(sort) = Sort::new(kept as usize) else {
                return Ok(None);
            };
            Order::Comparator(sort)
        };
        Ok(Some((
            ArraySort {
                order,
                undefined_count,
                kept,
                length: u64::from(plan.length),
                copies,
                generic: false,
            },
            holder,
        )))
    }
}

impl ArraySort {
    /// The bytes the sort holds, for the caller to reserve: with a comparator, the positions
    /// and their working set and the elements in the hidden array; by strings, the elements,
    /// a vector for each string and a position. The strings themselves are reserved as they
    /// are made.
    pub(in crate::interpreter::object) fn reserved_bytes(
        plan: &SortPlan,
        by_keys: bool,
    ) -> Option<u64> {
        (plan.count() as u64).checked_mul(if by_keys { 48 } else { 16 })
    }

    /// A sort whose elements the bytecode reads and writes, of `length` indexes, in order by
    /// the strings of the elements when `by_keys`. The hidden array it works with is given
    /// to [`ArraySort::push`].
    pub(in crate::interpreter::object) fn collecting(by_keys: bool, length: u64) -> Self {
        Self {
            order: Order::Collecting(by_keys),
            undefined_count: 0,
            kept: 0,
            length,
            copies: false,
            generic: true,
        }
    }

    /// The hidden array of a sort whose elements are read by bytecode, which starts with the
    /// receiver and takes the elements after it.
    pub(in crate::interpreter::object) fn holder(
        realm: &Rc<Realm>,
        receiver: &ObjectRef,
    ) -> Result<ObjectRef, Error> {
        let R::Object(holder) = realm.create_dense_array(1)? else {
            return Err(Error::Heap);
        };
        put_data(&holder, 0, R::Object(receiver.clone()))?;
        Ok(holder)
    }

    /// The bytes the next element of a sort being read holds in the sort.
    pub(in crate::interpreter::object) fn element_bytes(&self) -> usize {
        if matches!(self.order, Order::Collecting(true) | Order::Keys(_)) {
            48
        } else {
            16
        }
    }

    /// Takes the next element the bytecode read, as `sortCompact` does: an `undefined` is
    /// counted and the others are kept, in `holder`, after the receiver. Answers `false`
    /// when there are more elements than a sort holds.
    pub(in crate::interpreter::object) fn push(
        &mut self,
        holder: &ObjectRef,
        value: R,
    ) -> Result<bool, Error> {
        if is_undefined(&value) {
            self.undefined_count = self.undefined_count.checked_add(1).ok_or(Error::Heap)?;
            return Ok(true);
        }
        if self.kept as usize >= MAX_SORT_ELEMENTS {
            return Ok(false);
        }
        self.kept += 1;
        put_data(holder, self.kept, value)?;
        Ok(true)
    }

    /// Ends the reading: the elements are in order of the comparator or by their strings
    /// from here on. Answers `false` when the sort cannot be had.
    pub(in crate::interpreter::object) fn ready(&mut self) -> Result<bool, Error> {
        let Order::Collecting(by_keys) = self.order else {
            return Ok(false);
        };
        self.order = if by_keys {
            let mut keys = Vec::new();
            keys.try_reserve_exact(self.kept as usize)
                .map_err(|_| Error::StringLimit)?;
            Order::Keys(Keys {
                keys,
                count: self.kept,
                units: 0,
                sorted: Vec::new(),
            })
        } else {
            let Some(sort) = Sort::new(self.kept as usize) else {
                return Ok(false);
            };
            Order::Comparator(sort)
        };
        Ok(true)
    }

    /// The count of the indexes `sortCommit` writes, which are the sorted elements and then
    /// the `undefined` ones, and the length it deletes up to.
    pub(in crate::interpreter::object) fn counts(&self) -> (u64, u64) {
        (
            self.sorted().len() as u64 + u64::from(self.undefined_count),
            self.length,
        )
    }

    /// The value `sortCommit` writes at `index`.
    pub(in crate::interpreter::object) fn output(
        &self,
        holder: &ObjectRef,
        index: u64,
    ) -> Result<R, Error> {
        match usize::try_from(index)
            .ok()
            .and_then(|index| self.sorted().get(index))
        {
            Some(&position) => Self::element(holder, position),
            None => Ok(R::Scalar(Word::UNDEFINED)),
        }
    }

    /// A new array of `length` elements for `toSorted` to define the elements it reads in.
    pub(in crate::interpreter::object) fn new_array(
        receiver: &ObjectRef,
        length: u64,
    ) -> Result<ObjectRef, Error> {
        if length > MAX_SORT_ELEMENTS as u64 {
            return Err(Error::StringLimit);
        }
        new_result(receiver, length as u32)
    }

    /// Defines an element of the array `new_array` made.
    pub(in crate::interpreter::object) fn define(
        array: &ObjectRef,
        index: u32,
        value: R,
    ) -> Result<(), Error> {
        put_data(array, index, value)
    }

    /// Whether the elements are put in order by their strings, not by a comparator.
    pub(in crate::interpreter::object) fn is_keyed(&self) -> bool {
        matches!(self.order, Order::Keys(_))
    }

    /// Whether the elements are read and written by bytecode.
    pub(in crate::interpreter::object) fn is_generic(&self) -> bool {
        self.generic
    }

    /// The sort of a comparator that is a function.
    pub(in crate::interpreter::object) fn sort_mut(&mut self) -> Option<&mut Sort> {
        match &mut self.order {
            Order::Comparator(sort) => Some(sort),
            Order::Keys(_) | Order::Collecting(_) => None,
        }
    }

    /// The sort of a comparator that is a function.
    pub(in crate::interpreter::object) fn sort(&self) -> Option<&Sort> {
        match &self.order {
            Order::Comparator(sort) => Some(sort),
            Order::Keys(_) | Order::Collecting(_) => None,
        }
    }

    /// The position of the next element to convert to a string, or `None` when every
    /// element has its key.
    pub(in crate::interpreter::object) fn next_key_position(&self) -> Option<u32> {
        match &self.order {
            Order::Keys(keys) => {
                let position = u32::try_from(keys.keys.len()).ok()?;
                (position < keys.count).then_some(position)
            }
            Order::Comparator(_) | Order::Collecting(_) => None,
        }
    }

    /// The code units the keys hold.
    pub(in crate::interpreter::object) fn key_units(&self) -> usize {
        match &self.order {
            Order::Keys(keys) => keys.units,
            Order::Comparator(_) | Order::Collecting(_) => 0,
        }
    }

    /// Records the key of the next position.
    pub(in crate::interpreter::object) fn push_key(&mut self, key: Vec<u16>) {
        if let Order::Keys(keys) = &mut self.order {
            keys.units += key.len();
            keys.keys.push(key);
        }
    }

    /// Puts the positions in the order of their keys, once every position has one. The
    /// sort is stable and the order of the keys total, so the result is the one the radix
    /// sort of the original gives.
    pub(in crate::interpreter::object) fn sort_keys(&mut self) {
        if let Order::Keys(keys) = &mut self.order {
            debug_assert_eq!(keys.keys.len(), keys.count as usize);
            let mut sorted: Vec<u32> = (0..keys.count).collect();
            sorted
                .sort_by(|&left, &right| keys.keys[left as usize].cmp(&keys.keys[right as usize]));
            keys.sorted = sorted;
            keys.keys = Vec::new();
        }
    }

    /// The positions of the snapshot in their sorted order.
    fn sorted(&self) -> &[u32] {
        match &self.order {
            Order::Comparator(sort) => sort.sorted(),
            Order::Keys(keys) => &keys.sorted,
            Order::Collecting(_) => &[],
        }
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
        let sorted = self.sorted();
        let undefined = R::Scalar(Word::UNDEFINED);
        if self.copies {
            let result = new_result(
                &receiver,
                u32::try_from(self.length).map_err(|_| Error::Heap)?,
            )?;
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
            if (u64::from(undefined_end)..self.length).contains(&u64::from(index)) {
                receiver.array_delete(index)?;
            }
        }
        Ok(R::Object(receiver))
    }
}
