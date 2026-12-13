// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the Array change-by-copy methods from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     arrayProtoFuncToReversed
//     arrayProtoFuncToSorted
//     arrayProtoFuncToSpliced
//     arrayProtoFuncWith
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The stable default sort lives in crate::array_sort and
// the shared UTF-16 key conversion is in object/array/sort.rs.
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

//! Bounded change-by-copy array methods.
//!
//! Each result is a fresh dense array: holes and inherited indexed values are
//! read with `Get`, so every result index is present, including `undefined`.
//! Result length is capped because these methods allocate one slot per index;
//! `toSpliced` still accepts a much longer source when the result itself fits.

use super::sort::{sort_error, utf16_key};
use super::*;
use crate::array::Array;
use crate::array_sort;

// Dense results allocate one slot per index in the realm heap.
const MAX_COPY_ELEMENTS: u32 = 1 << 20;

impl R {
    /// `Array.prototype.toReversed`: a dense copy read from the end.
    pub(crate) fn array_to_reversed(&self, _args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        check_length(length)?;
        let result = new_result(array, length)?;
        for index in 0..length {
            let value = array.array_get(length - 1 - index)?;
            put_data(&result, index, value)?;
        }
        Ok(R::Object(result))
    }

    /// `Array.prototype.with`: a dense copy with one index replaced.
    pub(crate) fn array_with(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let relative = to_integer(argument(args, 0));
        if relative >= f64::from(length) || relative < -f64::from(length) {
            array
                .0
                .realm
                .refuse("RangeError", "Array index out of range");
            return Err(Error::Property);
        }
        let actual = if relative >= 0.0 {
            relative as u32
        } else {
            (f64::from(length) + relative) as u32
        };
        check_length(length)?;
        let replacement = args.get(1).cloned().unwrap_or(R::Scalar(Word::UNDEFINED));
        let result = new_result(array, length)?;
        for index in 0..length {
            let value = if index == actual {
                replacement.clone()
            } else {
                array.array_get(index)?
            };
            put_data(&result, index, value)?;
        }
        Ok(R::Object(result))
    }

    /// `Array.prototype.toSpliced`: a dense copy with a range removed and
    /// replacement items inserted.
    pub(crate) fn array_to_spliced(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let actual_start = clamped_start(args.first(), length);

        let (insert_count, delete_count) = if args.is_empty() {
            (0, 0)
        } else if args.len() == 1 {
            (0, length - actual_start)
        } else {
            let insert_count = u32::try_from(args.len() - 2).map_err(|_| Error::StringLimit)?;
            let requested = to_integer(&args[1]);
            let remaining = length - actual_start;
            let delete_count = if requested <= 0.0 {
                0
            } else if requested >= f64::from(remaining) {
                remaining
            } else {
                requested as u32
            };
            (insert_count, delete_count)
        };

        let new_length = u64::from(length) - u64::from(delete_count) + u64::from(insert_count);
        if new_length > u64::from(u32::MAX) {
            return Err(Error::StringLimit);
        }
        let new_length = new_length as u32;
        check_length(new_length)?;
        let result = new_result(array, new_length)?;

        let after_start = actual_start + delete_count;
        let after_destination = actual_start + insert_count;
        let after_count = length - after_start;
        for index in 0..actual_start {
            put_data(&result, index, array.array_get(index)?)?;
        }
        for (offset, item) in args.iter().skip(2).enumerate() {
            put_data(&result, actual_start + offset as u32, item.clone())?;
        }
        for offset in 0..after_count {
            put_data(
                &result,
                after_destination + offset,
                array.array_get(after_start + offset)?,
            )?;
        }
        Ok(R::Object(result))
    }

    /// `with` of a plain array and a number index inside it, which nothing can observe, or
    /// `undefined` when the call needs the whole algorithm. `self` is the receiver.
    pub(crate) fn array_with_fast(&self, index: &R, value: &R) -> Result<R, Error> {
        let none = R::Scalar(Word::UNDEFINED);
        let R::Object(array) = self else {
            return Ok(none);
        };
        if index.as_scalar().and_then(Word::as_number).is_none() {
            return Ok(none);
        }
        if array.is_proxy() || !array.is_array()? || !array.plain_search(None)? {
            return Ok(none);
        }
        let length = f64::from(array.array_length()?);
        let relative = to_integer(index);
        if relative >= length || relative < -length {
            return Ok(none);
        }
        if length > f64::from(MAX_COPY_ELEMENTS) {
            return Ok(none);
        }
        self.array_with(&[index.clone(), value.clone()])
    }

    /// `toSpliced` of a plain array whose start and count are numbers or left out, which nothing
    /// can observe, or `undefined` when the call needs the whole algorithm. `rest` holds the
    /// arguments.
    pub(crate) fn array_to_spliced_fast(&self, rest: &R) -> Result<R, Error> {
        let none = R::Scalar(Word::UNDEFINED);
        let (R::Object(array), R::Object(rest)) = (self, rest) else {
            return Ok(none);
        };
        if array.is_proxy() || !array.is_array()? || !array.plain_search(None)? {
            return Ok(none);
        }
        let passed = rest.array_length()?;
        let mut args = Vec::new();
        for index in 0..passed {
            args.push(rest.array_get(index)?);
        }
        self.array_to_spliced_fast_args(&args)
    }

    /// The same, with the arguments in a slice.
    pub(crate) fn array_to_spliced_fast_args(&self, args: &[R]) -> Result<R, Error> {
        let none = R::Scalar(Word::UNDEFINED);
        let R::Object(array) = self else {
            return Ok(none);
        };
        if array.is_proxy() || !array.is_array()? || !array.plain_search(None)? {
            return Ok(none);
        }
        if args.iter().take(2).any(|value| {
            !value
                .as_scalar()
                .is_some_and(|word| word.is_number() || word.is_undefined())
        }) {
            return Ok(none);
        }
        let length = array.array_length()?;
        if u64::from(length) + args.len() as u64 > u64::from(MAX_COPY_ELEMENTS) {
            return Ok(none);
        }
        self.array_to_spliced(args)
    }

    /// `toSpliced` of a plain array whose start and count the frame has converted, with the items
    /// in the array `rest` after its first two elements.
    pub(crate) fn array_to_spliced_plan(&self, start: &R, count: &R, rest: &R) -> Result<R, Error> {
        let rest = rest.object()?;
        let mut args = vec![start.clone(), count.clone()];
        for index in 2..rest.array_length()? {
            args.push(rest.array_get(index)?);
        }
        self.array_to_spliced(&args)
    }

    /// `Array.prototype.toSorted` with the default UTF-16 comparison.
    pub(crate) fn array_to_sorted(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let comparator = argument(args, 0);
        array.check_comparator(comparator, "toSorted")?;
        let length = array.array_length()?;
        // A function reaches here only when the compiled loop did not take the call.
        if !is_undefined(comparator) && length >= 2 {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "op_call",
            });
        }
        // An element that is an accessor runs script when it is read.
        if length >= 2 && !array.sort_elements_are_data()? {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "op_call",
            });
        }
        check_length(length)?;

        let mut snapshot = Array::with_length_dense(u64::from(length)).map_err(|_| Error::Heap)?;
        for index in 0..length {
            snapshot
                .set(u64::from(index), array.array_get(index)?)
                .map_err(|_| Error::Heap)?;
        }
        let undefined = R::Scalar(Word::UNDEFINED);
        let mut key_units = 0usize;
        array_sort::sort::<R, _, Error>(&mut snapshot, is_undefined, &undefined, |value| {
            utf16_key(value, &mut key_units)
        })
        .map_err(sort_error)?;

        let result = new_result(array, length)?;
        for index in 0..length {
            let value = snapshot.get(u64::from(index)).cloned().ok_or(Error::Heap)?;
            put_data(&result, index, value)?;
        }
        Ok(R::Object(result))
    }
}

fn check_length(length: u32) -> Result<(), Error> {
    if length > MAX_COPY_ELEMENTS {
        return Err(Error::StringLimit);
    }
    Ok(())
}

pub(super) fn new_result(array: &ObjectRef, length: u32) -> Result<ObjectRef, Error> {
    let R::Object(result) = array.0.realm.create_dense_array(length)? else {
        unreachable!("array creation yields an object")
    };
    Ok(result)
}

/// Define an own data property on a fresh result. `CreateDataProperty` avoids
/// inherited setters, as the copying methods require.
pub(super) fn put_data(result: &ObjectRef, index: u32, value: R) -> Result<(), Error> {
    let realm = &result.0.realm;
    let cell = realm.store(value)?;
    match realm
        .space
        .create_data_property(result.0.id, &index_key(index), cell)
    {
        Ok(true) => Ok(()),
        _ => Err(Error::Heap),
    }
}
