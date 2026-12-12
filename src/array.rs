// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the sparse array storage, length handling and element
// mutation algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayConventions.h
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//   Source/JavaScriptCore/runtime/ArrayPrototype.h
//   Source/JavaScriptCore/runtime/JSArray.cpp
//   Source/JavaScriptCore/runtime/JSArray.h
//   Source/JavaScriptCore/runtime/JSArrayInlines.h
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted files are covered by the following notice and are used under
// the GNU Lesser General Public License, version 2 or later. The BSD 3-Clause
// license above applies to the original jsc-rs work in this file; it does not
// replace or override the WebKit license terms.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2003-2019 Apple Inc. All rights reserved.
// Copyright (C) 2003-2021 Apple Inc. All rights reserved.
// Copyright (C) 2003-2023 Apple Inc. All rights reserved.
// Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
// Copyright (C) 2003 Peter Kelly (pmk@post.com)
// Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
// Copyright (C) 2007-2019 Apple Inc. All rights reserved.
// Copyright (C) 2016-2022 Apple Inc. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! Sparse JavaScript array storage and element mutation.
//!
//! [`Array`] stores only present elements in a [`BTreeMap`], so a hole is
//! absence and is distinct from a present `undefined` value. Lengths up to
//! [`MAX_ARRAY_LENGTH`] and indices up to [`MAX_ARRAY_INDEX`] follow the
//! ECMAScript array-index rules. Operations touch only stored elements, so
//! sparse arrays with multi-billion lengths stay cheap.
//!
//! The module implements the storage-facing parts of `JSArray` and
//! `Array.prototype`: `push`, `pop`, `shift`, `unshift`, `reverse`, `slice`
//! and `splice`, plus length truncation and the non-configurable,
//! non-enumerable length descriptor rules. Properties inherited from
//! `Array.prototype`, proxies, accessors and non-configurable elements are out
//! of scope. Indices at or above [`MAX_ARRAY_LENGTH`] are rejected instead of
//! becoming ordinary string-named properties. Growth past
//! [`MAX_ARRAY_LENGTH`] is rejected before appending. Mutating methods reject
//! a non-writable length before changing anything; JavaScriptCore's slow paths
//! can instead leave partial changes behind before throwing.

use core::fmt;
use std::collections::BTreeMap;

/// The largest valid array length, `2^32 - 1`.
pub const MAX_ARRAY_LENGTH: u32 = u32::MAX;

/// The largest valid array index, `2^32 - 2`.
pub const MAX_ARRAY_INDEX: u32 = MAX_ARRAY_LENGTH - 1;

/// Errors produced by array storage operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A length was negative, fractional, or greater than [`MAX_ARRAY_LENGTH`].
    InvalidLength,
    /// An operation would grow the array past [`MAX_ARRAY_LENGTH`].
    LengthExceeded,
    /// A value is not a valid array index.
    InvalidIndex,
    /// The `length` property is not writable.
    LengthNotWritable,
    /// The `length` property is not configurable.
    LengthNotConfigurable,
    /// The `length` property is not enumerable.
    LengthNotEnumerable,
}

impl Error {
    /// The ECMAScript error type raised for this condition.
    pub fn js_name(self) -> &'static str {
        match self {
            Self::InvalidLength | Self::LengthExceeded => "RangeError",
            Self::InvalidIndex => "RangeError",
            Self::LengthNotWritable | Self::LengthNotConfigurable | Self::LengthNotEnumerable => {
                "TypeError"
            }
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLength => "invalid array length",
            Self::LengthExceeded => "length exceeded the maximum array length",
            Self::InvalidIndex => "invalid array index",
            Self::LengthNotWritable => "array length is not writable",
            Self::LengthNotConfigurable => "array length is not configurable",
            Self::LengthNotEnumerable => "array length is not enumerable",
        })
    }
}

impl std::error::Error for Error {}

/// A sparse JavaScript array with element storage but no prototype chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Array<T> {
    length: u32,
    length_writable: bool,
    elements: BTreeMap<u32, T>,
}

impl<T> Default for Array<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Array<T> {
    /// Creates an empty array with a writable length.
    pub const fn new() -> Self {
        Self {
            length: 0,
            length_writable: true,
            elements: BTreeMap::new(),
        }
    }

    /// Creates an array of `length` holes with a writable length.
    pub fn with_length(length: u64) -> Result<Self, Error> {
        Ok(Self {
            length: check_length(length)?,
            length_writable: true,
            elements: BTreeMap::new(),
        })
    }

    /// Returns the array length.
    pub const fn length(&self) -> u32 {
        self.length
    }

    /// Returns whether the length property accepts writes.
    pub const fn is_length_writable(&self) -> bool {
        self.length_writable
    }

    /// Returns whether `index` is a present element rather than a hole.
    pub fn has(&self, index: u64) -> bool {
        valid_index(index).is_some_and(|index| self.elements.contains_key(&index))
    }

    /// Returns the element at `index`, or `None` for a hole or invalid index.
    pub fn get(&self, index: u64) -> Option<&T> {
        valid_index(index).and_then(|index| self.elements.get(&index))
    }

    /// Iterates over present elements in ascending index order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.elements.iter().map(|(&index, value)| (index, value))
    }

    /// Writes `value` at `index`, extending the length when needed.
    pub fn set(&mut self, index: u64, value: T) -> Result<(), Error> {
        let index = valid_index(index).ok_or(Error::InvalidIndex)?;
        if index >= self.length && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.elements.insert(index, value);
        if index >= self.length {
            self.length = index + 1;
        }
        Ok(())
    }

    /// Removes the element at `index` and reports whether it was present.
    pub fn delete(&mut self, index: u64) -> bool {
        valid_index(index).is_some_and(|index| self.elements.remove(&index).is_some())
    }

    /// Sets the length, deleting elements at or above a shorter length.
    pub fn set_length(&mut self, length: u64) -> Result<(), Error> {
        self.resize(check_length(length)?)
    }

    /// Implements the non-configurable, non-enumerable `length` descriptor.
    ///
    /// `value` truncates or extends the array, `writable` can only go from
    /// `true` to `false`, and requests to make the property configurable or
    /// enumerable are rejected.
    pub fn define_length(
        &mut self,
        value: Option<u64>,
        writable: Option<bool>,
        enumerable: Option<bool>,
        configurable: Option<bool>,
    ) -> Result<(), Error> {
        let value = value.map(check_length).transpose()?;
        if configurable == Some(true) {
            return Err(Error::LengthNotConfigurable);
        }
        if enumerable == Some(true) {
            return Err(Error::LengthNotEnumerable);
        }
        if writable == Some(true) && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if let Some(value) = value {
            if !self.length_writable && value != self.length {
                return Err(Error::LengthNotWritable);
            }
            if value != self.length {
                self.resize(value)?;
            }
        }
        if let Some(writable) = writable {
            self.length_writable = writable;
        }
        Ok(())
    }

    /// Makes the length non-writable. It cannot become writable again.
    pub fn set_length_writable(&mut self, writable: bool) -> Result<(), Error> {
        self.define_length(None, Some(writable), None, None)
    }

    /// The length property is non-configurable, so it can never be deleted.
    pub fn delete_length(&mut self) -> Result<(), Error> {
        Err(Error::LengthNotConfigurable)
    }

    /// Appends one element and returns the new length.
    pub fn push(&mut self, value: T) -> Result<u32, Error> {
        self.push_many(vec![value])
    }

    /// Appends elements in order and returns the new length.
    pub fn push_many(&mut self, values: Vec<T>) -> Result<u32, Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        let count = values.len();
        let new_length = u64::from(self.length) + count as u64;
        if new_length > u64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }
        let start = self.length;
        for (offset, value) in values.into_iter().enumerate() {
            self.elements.insert(start + offset as u32, value);
        }
        self.length = new_length as u32;
        Ok(self.length)
    }

    /// Removes and returns the last element, or `None` for an empty array.
    pub fn pop(&mut self) -> Result<Option<T>, Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if self.length == 0 {
            return Ok(None);
        }
        self.length -= 1;
        Ok(self.elements.remove(&self.length))
    }

    /// Removes and returns the first element, moving the remaining elements.
    pub fn shift(&mut self) -> Result<Option<T>, Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if self.length == 0 {
            return Ok(None);
        }
        let result = self.elements.remove(&0);
        let elements = core::mem::take(&mut self.elements);
        self.elements = elements
            .into_iter()
            .map(|(index, value)| (index - 1, value))
            .collect();
        self.length -= 1;
        Ok(result)
    }

    /// Inserts one element at the front and returns the new length.
    pub fn unshift(&mut self, value: T) -> Result<u32, Error> {
        self.unshift_many(vec![value])
    }

    /// Inserts elements at the front in order and returns the new length.
    pub fn unshift_many(&mut self, values: Vec<T>) -> Result<u32, Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        let count = values.len() as u64;
        let new_length = u64::from(self.length) + count;
        if new_length > u64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }
        if count == 0 {
            return Ok(self.length);
        }
        let count = count as u32;
        let elements = core::mem::take(&mut self.elements);
        self.elements = elements
            .into_iter()
            .map(|(index, value)| (index + count, value))
            .collect();
        for (offset, value) in values.into_iter().enumerate() {
            self.elements.insert(offset as u32, value);
        }
        self.length = new_length as u32;
        Ok(self.length)
    }

    /// Reverses the element order in place, preserving holes.
    pub fn reverse(&mut self) {
        if self.length <= 1 {
            return;
        }
        let last = self.length - 1;
        let elements = core::mem::take(&mut self.elements);
        self.elements = elements
            .into_iter()
            .map(|(index, value)| (last - index, value))
            .collect();
    }

    /// Copies a range into a new array, preserving holes.
    ///
    /// Negative bounds count from the end, and a missing end means the array
    /// length. A start past the end produces an empty array.
    pub fn slice(&self, start: i64, end: Option<i64>) -> Self
    where
        T: Clone,
    {
        let length = i64::from(self.length);
        let begin = relative_index(start, length);
        let end = end.map_or(length, |end| relative_index(end, length));
        let end = end.max(begin);
        let count = end - begin;

        let mut result = Self {
            length: count as u32,
            length_writable: true,
            elements: BTreeMap::new(),
        };
        for (&index, value) in self.elements.range(begin as u32..end as u32) {
            result.elements.insert(index - begin as u32, value.clone());
        }
        result
    }

    /// Removes, replaces and inserts elements and returns the removed array.
    ///
    /// `delete_count` of `None` removes through the end. Negative start counts
    /// from the end, and an out-of-range delete count is clamped.
    pub fn splice<I>(
        &mut self,
        start: i64,
        delete_count: Option<i64>,
        items: I,
    ) -> Result<Self, Error>
    where
        I: IntoIterator<Item = T>,
        T: Clone,
    {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }

        let length = i64::from(self.length);
        let begin = relative_index(start, length);
        let delete_count = delete_count.map_or(length - begin, |count| {
            if count < 0 {
                0
            } else {
                count.min(length - begin)
            }
        });
        let items = items.into_iter().collect::<Vec<_>>();
        let item_count = items.len() as i64;
        let new_length = length - delete_count + item_count;
        if new_length > i64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }

        let begin = begin as u32;
        let remove_end = begin + delete_count as u32;
        let delta = item_count - delete_count;

        let mut removed = Self {
            length: delete_count as u32,
            length_writable: true,
            elements: BTreeMap::new(),
        };
        let elements = core::mem::take(&mut self.elements);
        for (index, value) in elements {
            if index < begin {
                self.elements.insert(index, value);
            } else if index < remove_end {
                removed.elements.insert(index - begin, value.clone());
            } else {
                self.elements
                    .insert((i64::from(index) + delta) as u32, value);
            }
        }
        for (offset, value) in items.into_iter().enumerate() {
            self.elements.insert(begin + offset as u32, value);
        }
        self.length = new_length as u32;
        Ok(removed)
    }

    fn resize(&mut self, length: u32) -> Result<(), Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if length < self.length {
            drop(self.elements.split_off(&length));
        }
        self.length = length;
        Ok(())
    }
}

fn check_length(length: u64) -> Result<u32, Error> {
    if length > u64::from(MAX_ARRAY_LENGTH) {
        Err(Error::InvalidLength)
    } else {
        Ok(length as u32)
    }
}

fn valid_index(index: u64) -> Option<u32> {
    let index = u32::try_from(index).ok()?;
    (index <= MAX_ARRAY_INDEX).then_some(index)
}

fn relative_index(index: i64, length: i64) -> i64 {
    if index < 0 {
        length.saturating_add(index).max(0)
    } else {
        index.min(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum Value {
        Undefined,
        Number(i32),
    }

    fn number(value: i32) -> Value {
        Value::Number(value)
    }

    fn build(values: Vec<Option<Value>>) -> Array<Value> {
        let mut array = Array::with_length(values.len() as u64).unwrap();
        for (index, value) in values.into_iter().enumerate() {
            if let Some(value) = value {
                array.set(index as u64, value).unwrap();
            }
        }
        array
    }

    fn encode(value: &Value) -> String {
        match value {
            Value::Undefined => "U".to_owned(),
            Value::Number(value) => value.to_string(),
        }
    }

    fn encode_optional(value: Option<Value>) -> String {
        value.as_ref().map_or_else(|| "U".to_owned(), encode)
    }

    fn dump(array: &Array<Value>) -> String {
        let mut output = format!("len={}", array.length());
        for index in 0..array.length() {
            output.push('|');
            match array.get(u64::from(index)) {
                Some(value) => output.push_str(&encode(value)),
                None => output.push('H'),
            }
        }
        output
    }

    #[test]
    fn holes_are_distinct_from_undefined() {
        let mut array = Array::with_length(4).unwrap();
        array.set(1, Value::Undefined).unwrap();
        array.set(3, number(7)).unwrap();

        assert_eq!(dump(&array), "len=4|H|U|H|7");
        assert!(array.has(1));
        assert_eq!(array.get(1), Some(&Value::Undefined));
        assert!(!array.has(0));
        assert!(!array.has(2));
        assert_eq!(array.get(0), None);
    }

    #[test]
    fn push_and_pop_match_native_arrays() {
        let mut array = build(vec![Some(number(1)), None, Some(number(3))]);
        assert_eq!(array.push_many(vec![number(4), number(5)]), Ok(5));
        assert_eq!(dump(&array), "len=5|1|H|3|4|5");
        assert_eq!(array.pop(), Ok(Some(number(5))));
        assert_eq!(dump(&array), "len=4|1|H|3|4");

        let mut holes = build(vec![Some(number(1)), None, Some(number(3))]);
        holes.push(number(4)).unwrap();
        assert_eq!(holes.pop(), Ok(Some(number(4))));
        assert_eq!(holes.pop(), Ok(Some(number(3))));
        assert_eq!(holes.pop(), Ok(None));
        assert_eq!(holes.pop(), Ok(Some(number(1))));
        assert_eq!(holes.pop(), Ok(None));
        assert_eq!(holes.pop(), Ok(None));
    }

    #[test]
    fn shift_and_unshift_preserve_holes() {
        let mut array = build(vec![Some(number(1)), None, Some(number(3))]);
        assert_eq!(array.shift(), Ok(Some(number(1))));
        assert_eq!(dump(&array), "len=2|H|3");
        assert_eq!(array.unshift(number(9)), Ok(3));
        assert_eq!(dump(&array), "len=3|9|H|3");
        assert_eq!(array.unshift_many(vec![number(7), number(8)]), Ok(5));
        assert_eq!(dump(&array), "len=5|7|8|9|H|3");

        let mut hole_first = build(vec![None, Some(number(2)), Some(number(3))]);
        assert_eq!(hole_first.shift(), Ok(None));
        assert_eq!(dump(&hole_first), "len=2|2|3");
    }

    #[test]
    fn reverse_swaps_present_elements_and_holes() {
        let mut array = build(vec![
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
            None,
            Some(number(6)),
        ]);
        array.reverse();
        assert_eq!(dump(&array), "len=6|6|H|4|3|H|1");
    }

    #[test]
    fn slice_handles_relative_bounds_and_holes() {
        let array = build(vec![
            Some(number(0)),
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
        ]);
        assert_eq!(dump(&array.slice(1, Some(4))), "len=3|1|H|3");
        assert_eq!(dump(&array.slice(-2, None)), "len=2|3|4");
        assert_eq!(dump(&array.slice(-10, Some(2))), "len=2|0|1");
        assert_eq!(dump(&array.slice(3, Some(1))), "len=0");
        assert_eq!(dump(&array), "len=5|0|1|H|3|4");
    }

    #[test]
    fn splice_replaces_removes_and_inserts() {
        let mut array = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
        ]);
        let removed = array
            .splice(1, Some(2), vec![number(9), number(8), number(7)])
            .unwrap();
        assert_eq!(dump(&removed), "len=2|1|2");
        assert_eq!(dump(&array), "len=6|0|9|8|7|3|4");

        let mut holes = build(vec![Some(number(1)), None, Some(number(3)), None]);
        let removed = holes.splice(1, Some(2), vec![number(9)]).unwrap();
        assert_eq!(dump(&removed), "len=2|H|3");
        assert_eq!(dump(&holes), "len=3|1|9|H");

        let mut tail = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        assert_eq!(dump(&tail.splice(-2, Some(1), vec![]).unwrap()), "len=1|2");
        assert_eq!(dump(&tail), "len=3|0|1|3");

        let mut truncate = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        assert_eq!(
            dump(&truncate.splice(2, None, vec![]).unwrap()),
            "len=2|2|3"
        );
        assert_eq!(dump(&truncate), "len=2|0|1");

        let mut append = build(vec![Some(number(0)), Some(number(1))]);
        assert_eq!(
            dump(&append.splice(9, Some(2), vec![number(7)]).unwrap()),
            "len=0"
        );
        assert_eq!(dump(&append), "len=3|0|1|7");
    }

    #[test]
    fn length_truncation_and_index_limits() {
        let mut array = Array::with_length(5).unwrap();
        array.set(4, number(9)).unwrap();
        array.set(1, number(2)).unwrap();
        array.set_length(2).unwrap();
        assert_eq!(dump(&array), "len=2|H|2");
        assert!(!array.has(4));
        array.set_length(4).unwrap();
        assert_eq!(dump(&array), "len=4|H|2|H|H");

        let mut huge = Array::new();
        huge.set(u64::from(MAX_ARRAY_INDEX), number(1)).unwrap();
        assert_eq!(huge.length(), MAX_ARRAY_LENGTH);
        assert_eq!(huge.get(u64::from(MAX_ARRAY_INDEX)), Some(&number(1)));

        let mut bounded = Array::new();
        assert_eq!(
            bounded.set(u64::from(MAX_ARRAY_INDEX) + 1, number(1)),
            Err(Error::InvalidIndex)
        );
        assert_eq!(bounded.length(), 0);
        assert_eq!(
            bounded.set_length(u64::from(MAX_ARRAY_LENGTH) + 1),
            Err(Error::InvalidLength)
        );
        assert_eq!(bounded.set_length(u64::from(MAX_ARRAY_LENGTH)), Ok(()));
        assert_eq!(bounded.length(), MAX_ARRAY_LENGTH);
    }

    #[test]
    fn growth_past_maximum_length_is_rejected() {
        let mut full = Array::new();
        full.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        assert_eq!(full.push(number(1)), Err(Error::LengthExceeded));
        assert_eq!(full.length(), MAX_ARRAY_LENGTH);
        assert!(!full.has(u64::from(MAX_ARRAY_LENGTH)));

        let mut nearly_full = Array::new();
        nearly_full
            .set_length(u64::from(MAX_ARRAY_LENGTH) - 1)
            .unwrap();
        assert_eq!(nearly_full.push(number(1)), Ok(MAX_ARRAY_LENGTH));
        assert_eq!(
            nearly_full.get(u64::from(MAX_ARRAY_INDEX)),
            Some(&number(1))
        );

        let mut unshift_full = Array::new();
        unshift_full
            .set_length(u64::from(MAX_ARRAY_LENGTH))
            .unwrap();
        assert_eq!(unshift_full.unshift(number(1)), Err(Error::LengthExceeded));

        let mut splice_full = Array::new();
        splice_full.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        assert_eq!(
            splice_full.splice(0, Some(0), vec![number(1)]),
            Err(Error::LengthExceeded)
        );
    }

    #[test]
    fn non_writable_length_rejects_length_changes() {
        let mut array = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        array.set_length_writable(false).unwrap();

        assert_eq!(array.push(number(4)), Err(Error::LengthNotWritable));
        assert_eq!(array.pop(), Err(Error::LengthNotWritable));
        assert_eq!(array.shift(), Err(Error::LengthNotWritable));
        assert_eq!(array.unshift(number(0)), Err(Error::LengthNotWritable));
        assert_eq!(
            array.splice(0, Some(1), vec![number(9)]),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(array.set_length(1), Err(Error::LengthNotWritable));
        assert_eq!(array.set(3, number(4)), Err(Error::LengthNotWritable));
        assert_eq!(dump(&array), "len=3|1|2|3");

        array.set(1, number(9)).unwrap();
        assert!(array.delete(2));
        array.reverse();
        assert_eq!(dump(&array), "len=3|H|9|1");
        assert_eq!(dump(&array.slice(0, Some(2))), "len=2|H|9");
    }

    #[test]
    fn length_descriptor_is_non_configurable_and_non_enumerable() {
        let mut array = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        assert_eq!(
            array.define_length(None, None, None, Some(true)),
            Err(Error::LengthNotConfigurable)
        );
        assert_eq!(
            array.define_length(None, None, Some(true), None),
            Err(Error::LengthNotEnumerable)
        );
        assert_eq!(array.delete_length(), Err(Error::LengthNotConfigurable));

        array
            .define_length(Some(2), Some(false), None, None)
            .unwrap();
        assert_eq!(array.length(), 2);
        assert!(!array.is_length_writable());
        assert!(!array.has(2));
        assert_eq!(
            array.define_length(None, Some(true), None, None),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(
            array.define_length(Some(1), None, None, None),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(
            array.define_length(Some(2), Some(false), None, None),
            Ok(())
        );
    }

    #[test]
    fn sparse_mutations_touch_only_present_elements() {
        let mut array = Array::with_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        array.set(10, number(1)).unwrap();
        array.set(u64::from(MAX_ARRAY_INDEX), number(2)).unwrap();

        assert_eq!(array.shift(), Ok(None));
        assert_eq!(array.length(), MAX_ARRAY_LENGTH - 1);
        assert_eq!(array.get(9), Some(&number(1)));
        assert_eq!(array.get(u64::from(MAX_ARRAY_INDEX) - 1), Some(&number(2)));

        assert_eq!(array.unshift(number(3)), Ok(MAX_ARRAY_LENGTH));
        assert_eq!(array.get(0), Some(&number(3)));
        assert_eq!(array.get(10), Some(&number(1)));
        assert_eq!(array.get(u64::from(MAX_ARRAY_INDEX)), Some(&number(2)));

        let removed = array.splice(0, Some(2), vec![number(4)]).unwrap();
        assert_eq!(removed.length(), 2);
        assert_eq!(removed.get(0), Some(&number(3)));
        assert_eq!(removed.get(1), None);
        assert_eq!(
            dump(&array.slice(0, Some(12))),
            "len=12|4|H|H|H|H|H|H|H|H|1|H|H"
        );

        array.reverse();
        assert_eq!(array.get(u64::from(MAX_ARRAY_LENGTH) - 2), Some(&number(4)));
        assert_eq!(
            array.get(u64::from(MAX_ARRAY_LENGTH) - 11),
            Some(&number(1))
        );
    }

    #[test]
    #[ignore = "set NATIVE_JSC to the native jsc shell to run the differential test"]
    fn differential_operations_against_native_jsc() {
        let jsc = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point at the jsc binary");

        let script = r#"
"use strict";
function enc(value) { return value === undefined ? "U" : String(value); }
function dump(array) {
    let text = "len=" + array.length;
    for (let index = 0; index < array.length; index++) {
        text += "|";
        text += (index in array) ? enc(array[index]) : "H";
    }
    return text;
}
function build(length, entries) {
    const array = new Array(length);
    for (const [index, value] of entries)
        array[index] = value;
    return array;
}
function run(name, body) {
    try { print(name + " " + body()); }
    catch (error) { print(name + " ERR:" + error.name); }
}
run("push", () => { const a = [1, 2, 3]; a.push(4, 5); return dump(a); });
run("pushholes", () => { const a = build(3, [[0, 1], [2, 3]]); a.push(4); return dump(a); });
run("pop", () => { const a = build(3, [[0, 1], [2, 3]]); a.push(4); const v = a.pop(); return dump(a) + " v=" + enc(v); });
run("pophole", () => { const a = build(3, [[0, 1], [2, 3]]); a.pop(); const v = a.pop(); return enc(v) + " " + dump(a); });
run("shift", () => { const a = build(3, [[0, 1], [2, 3]]); const v = a.shift(); return dump(a) + " v=" + enc(v); });
run("shifthole", () => { const a = build(3, [[1, 2], [2, 3]]); const v = a.shift(); return dump(a) + " v=" + enc(v); });
run("unshift", () => { const a = build(3, [[0, 1], [2, 3]]); a.unshift(7, 8); return dump(a); });
run("reverse", () => { const a = build(6, [[0, 1], [2, 3], [3, 4], [5, 6]]); a.reverse(); return dump(a); });
run("slice", () => { const a = build(5, [[0, 0], [1, 1], [3, 3], [4, 4]]); return dump(a.slice(1, 4)) + " " + dump(a.slice(-2)) + " " + dump(a.slice(-10, 2)) + " " + dump(a.slice(3, 1)); });
run("splice", () => { const a = [0, 1, 2, 3, 4]; const r = a.splice(1, 2, 9, 8, 7); return dump(r) + " / " + dump(a); });
run("spliceholes", () => { const a = build(4, [[0, 1], [2, 3]]); const r = a.splice(1, 2, 9); return dump(r) + " / " + dump(a); });
run("spliceTail", () => { const a = [0, 1, 2, 3]; const r = a.splice(-2, 1); return dump(r) + " / " + dump(a); });
run("spliceEnd", () => { const a = [0, 1, 2, 3]; const r = a.splice(2); return dump(r) + " / " + dump(a); });
run("spliceAppend", () => { const a = [0, 1]; const r = a.splice(9, 2, 7); return dump(r) + " / " + dump(a); });
run("truncate", () => { const a = build(5, [[1, 2], [4, 9]]); a.length = 2; return dump(a); });
run("extend", () => { const a = [1]; a.length = 4; return dump(a); });
run("pushmax", () => { const a = []; a.length = 4294967295; a.push(1); return dump(a); });
run("unshiftmax", () => { const a = []; a.length = 4294967295; a.unshift(1); return dump(a); });
run("splicemax", () => { const a = []; a.length = 4294967295; a.splice(0, 0, 1); return dump(a); });
run("lengthmax", () => { const a = []; a.length = 4294967296; return dump(a); });
run("nowritable", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.push(4); return dump(a); });
run("nowritablepop", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.pop(); return dump(a); });
run("nowritableshift", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.shift(); return dump(a); });
run("nowritablesplice", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.splice(0, 1); return dump(a); });
run("nowritablelength", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.length = 1; return dump(a); });
"#;

        let output = std::process::Command::new(jsc)
            .arg("-e")
            .arg(script)
            .output()
            .expect("run jsc");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let native = String::from_utf8(output.stdout).expect("utf8");
        let mut ours = Vec::new();

        let mut push = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        push.push_many(vec![number(4), number(5)]).unwrap();
        ours.push(format!("push {}", dump(&push)));

        let mut push_holes = build(vec![Some(number(1)), None, Some(number(3))]);
        push_holes.push(number(4)).unwrap();
        ours.push(format!("pushholes {}", dump(&push_holes)));

        let mut pop = build(vec![Some(number(1)), None, Some(number(3))]);
        pop.push(number(4)).unwrap();
        let value = pop.pop().unwrap();
        ours.push(format!("pop {} v={}", dump(&pop), encode_optional(value)));

        let mut pop_hole = build(vec![Some(number(1)), None, Some(number(3))]);
        pop_hole.pop().unwrap();
        let value = pop_hole.pop().unwrap();
        ours.push(format!(
            "pophole {} {}",
            encode_optional(value),
            dump(&pop_hole)
        ));

        let mut shift = build(vec![Some(number(1)), None, Some(number(3))]);
        let value = shift.shift().unwrap();
        ours.push(format!(
            "shift {} v={}",
            dump(&shift),
            encode_optional(value)
        ));

        let mut shift_hole = build(vec![None, Some(number(2)), Some(number(3))]);
        let value = shift_hole.shift().unwrap();
        ours.push(format!(
            "shifthole {} v={}",
            dump(&shift_hole),
            encode_optional(value)
        ));

        let mut unshift = build(vec![Some(number(1)), None, Some(number(3))]);
        unshift.unshift_many(vec![number(7), number(8)]).unwrap();
        ours.push(format!("unshift {}", dump(&unshift)));

        let mut reverse = build(vec![
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
            None,
            Some(number(6)),
        ]);
        reverse.reverse();
        ours.push(format!("reverse {}", dump(&reverse)));

        let slice = build(vec![
            Some(number(0)),
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
        ]);
        ours.push(format!(
            "slice {} {} {} {}",
            dump(&slice.slice(1, Some(4))),
            dump(&slice.slice(-2, None)),
            dump(&slice.slice(-10, Some(2))),
            dump(&slice.slice(3, Some(1)))
        ));

        let mut splice = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
        ]);
        let removed = splice
            .splice(1, Some(2), vec![number(9), number(8), number(7)])
            .unwrap();
        ours.push(format!("splice {} / {}", dump(&removed), dump(&splice)));

        let mut splice_holes = build(vec![Some(number(1)), None, Some(number(3)), None]);
        let removed = splice_holes.splice(1, Some(2), vec![number(9)]).unwrap();
        ours.push(format!(
            "spliceholes {} / {}",
            dump(&removed),
            dump(&splice_holes)
        ));

        let mut splice_tail = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        let removed = splice_tail.splice(-2, Some(1), vec![]).unwrap();
        ours.push(format!(
            "spliceTail {} / {}",
            dump(&removed),
            dump(&splice_tail)
        ));

        let mut splice_end = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        let removed = splice_end.splice(2, None, vec![]).unwrap();
        ours.push(format!(
            "spliceEnd {} / {}",
            dump(&removed),
            dump(&splice_end)
        ));

        let mut splice_append = build(vec![Some(number(0)), Some(number(1))]);
        let removed = splice_append.splice(9, Some(2), vec![number(7)]).unwrap();
        ours.push(format!(
            "spliceAppend {} / {}",
            dump(&removed),
            dump(&splice_append)
        ));

        let mut truncate = build(vec![None, Some(number(2)), None, None, Some(number(9))]);
        truncate.set_length(2).unwrap();
        ours.push(format!("truncate {}", dump(&truncate)));

        let mut extend = build(vec![Some(number(1))]);
        extend.set_length(4).unwrap();
        ours.push(format!("extend {}", dump(&extend)));

        let mut push_max = Array::new();
        push_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "pushmax ERR:{}",
            push_max.push(number(1)).unwrap_err().js_name()
        ));

        let mut unshift_max = Array::new();
        unshift_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "unshiftmax ERR:{}",
            unshift_max.unshift(number(1)).unwrap_err().js_name()
        ));

        let mut splice_max = Array::new();
        splice_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "splicemax ERR:{}",
            splice_max
                .splice(0, Some(0), vec![number(1)])
                .unwrap_err()
                .js_name()
        ));

        let mut length_max: Array<Value> = Array::new();
        let error = length_max
            .set_length(u64::from(MAX_ARRAY_LENGTH) + 1)
            .unwrap_err();
        ours.push(format!("lengthmax ERR:{}", error.js_name()));

        let mut nowritable = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritable ERR:{}",
            nowritable.push(number(4)).unwrap_err().js_name()
        ));

        let mut nowritable_pop = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_pop.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablepop ERR:{}",
            nowritable_pop.pop().unwrap_err().js_name()
        ));

        let mut nowritable_shift = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_shift.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritableshift ERR:{}",
            nowritable_shift.shift().unwrap_err().js_name()
        ));

        let mut nowritable_splice = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_splice.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablesplice ERR:{}",
            nowritable_splice
                .splice(0, Some(1), vec![])
                .unwrap_err()
                .js_name()
        ));

        let mut nowritable_length = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_length.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablelength ERR:{}",
            nowritable_length.set_length(1).unwrap_err().js_name()
        ));

        assert_eq!(ours.join("\n"), native.trim_end());
    }
}
