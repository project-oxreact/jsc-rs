// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the array search and callback iteration algorithms from
// WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     argumentClampedIndexFromStartOrEnd
//     arrayProtoFuncIncludes
//     arrayProtoFuncIndexOf
//     arrayProtoFuncLastIndexOf
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
//     reduce
//     every
//     forEach
//     filter
//     map
//     some
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The LGPL-covered portions remain under the GNU Lesser General Public
// License, version 2 or later, as stated in the notice below. The BSD-2-
// Clause-covered portions remain under the license reproduced with them. The
// BSD 3-Clause license above applies to the original jsc-rs work in this file;
// it does not replace or override the WebKit license terms.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/builtins/ArrayPrototype.js
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2014-2017 Apple Inc. All rights reserved.
 * Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Search and callback iteration over sparse arrays.
//!
//! The methods here operate on [`Array`] with generic element values and
//! caller-supplied equality and callback functions. Length is captured once,
//! as `Array.prototype` methods require, while element presence is checked
//! again before every visit. A callback that fills a later hole is therefore
//! observed, a callback that deletes a later element hides it, and an element
//! appended past the captured length is not visited. Values read after a
//! mutation come from the current array.
//!
//! Holes stay distinct from present `undefined` storage. `index_of` and
//! `last_index_of` skip holes. `includes` follows `Get`, so a hole behaves as
//! `undefined`; the caller supplies the value to use for `undefined` and a
//! SameValueZero predicate. `forEach`, `map`, `filter`, `some`, `every` and
//! `reduce` skip holes in ascending index order.
//!
//! A callback returns `Result`; the first `Err` stops visitation and is
//! reported as [`Error::Callback`] without undoing earlier mutations.
//! Mutations made before an abrupt completion remain, matching
//! JavaScriptCore's generic slow paths. `reduce` without an initial value on
//! an array with no present elements reports [`Error::EmptyReduce`], the
//! `TypeError` case. `reduce_with` supports an accumulator type that differs
//! from the element type and always supplies an initial value.
//!
//! The implementation only uses the safe public storage API of [`Array`].
//! Dense arrays are visited linearly. Sparse arrays are visited by present
//! elements rather than by every missing index; finding a later present
//! element scans the sparse map, so callbacks that observe many present
//! elements separated by holes can cost quadratic time. Prototype chains,
//! proxies, accessors and inherited `length` are out of scope.

use core::fmt;

use crate::array::{Array, Error as ArrayError};

/// An error raised by an array method.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error<E> {
    /// The array storage rejected a mutation.
    Array(ArrayError),
    /// A callback completed abruptly with this value.
    Callback(E),
    /// `reduce` had neither an initial value nor a present element.
    EmptyReduce,
}

impl<E> From<ArrayError> for Error<E> {
    fn from(error: ArrayError) -> Self {
        Self::Array(error)
    }
}

impl<E> Error<E> {
    /// The ECMAScript error type associated with this condition.
    ///
    /// A callback error keeps the generic name `Error` because its payload is
    /// a caller-defined abrupt completion, not necessarily a JavaScript value.
    pub fn js_name(&self) -> &'static str {
        match self {
            Self::Array(error) => error.js_name(),
            Self::Callback(_) => "Error",
            Self::EmptyReduce => "TypeError",
        }
    }
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Array(error) => error.fmt(formatter),
            Self::Callback(error) => error.fmt(formatter),
            Self::EmptyReduce => formatter.write_str("reduce of empty array with no initial value"),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for Error<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Array(error) => Some(error),
            Self::Callback(error) => Some(error),
            Self::EmptyReduce => None,
        }
    }
}

/// Implements `Array.prototype.includes`.
///
/// `from_index` is clamped like `ToIntegerOrInfinity` followed by the
/// start-relative clamp: a negative value counts from the end and is clamped
/// to zero, while a positive value is clamped to the captured length. A hole
/// is compared as `undefined`, so pass the caller's `undefined` value and a
/// SameValueZero predicate. A missing result corresponds to JavaScript `-1`.
pub fn includes<T>(
    array: &Array<T>,
    search: &T,
    from_index: i64,
    undefined: &T,
    same_value_zero: impl Fn(&T, &T) -> bool,
) -> bool {
    let length = array.length();
    if length == 0 {
        return false;
    }
    let start = clamped_index(from_index, length);
    if start == length {
        return false;
    }

    // Present indices are ascending. Until the first hole, compare each
    // present value in order. At the first hole compare `undefined`; when that
    // does not match, no later hole can match either, because all holes have
    // the same value. Without a hole the trailing range is dense.
    let mut expected = start;
    let mut holes_match = None;
    for (index, value) in array.iter() {
        if index < start || index >= length {
            continue;
        }
        if holes_match.is_none() && index > expected {
            let matches = same_value_zero(search, undefined);
            holes_match = Some(matches);
            if matches {
                return true;
            }
        }
        if same_value_zero(search, value) {
            return true;
        }
        if holes_match.is_none() {
            expected = index + 1;
        }
    }
    holes_match.is_none() && expected < length && same_value_zero(search, undefined)
}

/// Implements `Array.prototype.indexOf`.
///
/// Holes are skipped. `from_index` follows the same start-relative clamp as
/// [`includes`]. `None` corresponds to JavaScript `-1`.
pub fn index_of<T>(
    array: &Array<T>,
    search: &T,
    from_index: i64,
    strict_equal: impl Fn(&T, &T) -> bool,
) -> Option<u32> {
    let length = array.length();
    if length == 0 {
        return None;
    }
    let start = clamped_index(from_index, length);
    if start == length {
        return None;
    }
    array
        .iter()
        .find(|&(index, value)| index >= start && index < length && strict_equal(search, value))
        .map(|(index, _)| index)
}

/// Implements `Array.prototype.lastIndexOf`.
///
/// Holes are skipped and indices are examined from the end downwards.
/// `from_index` of `None` models the omitted argument. A negative value counts
/// from the end; a value below `-length` yields `None`. `None` corresponds to
/// JavaScript `-1`.
pub fn last_index_of<T>(
    array: &Array<T>,
    search: &T,
    from_index: Option<i64>,
    strict_equal: impl Fn(&T, &T) -> bool,
) -> Option<u32> {
    let length = array.length();
    if length == 0 {
        return None;
    }
    let length_i = i64::from(length);
    let from = match from_index {
        None => length - 1,
        Some(index) => {
            let index = if index < 0 {
                length_i.saturating_add(index)
            } else {
                index
            };
            if index < 0 {
                return None;
            }
            index.min(length_i - 1) as u32
        }
    };

    let mut candidates = array
        .iter()
        .filter(|&(index, _)| index <= from)
        .collect::<Vec<_>>();
    candidates.reverse();
    candidates
        .into_iter()
        .find(|&(_, value)| strict_equal(search, value))
        .map(|(index, _)| index)
}

/// Implements `Array.prototype.forEach`.
///
/// The callback receives `(element, index, array)`. Length is captured before
/// the first call and presence is rechecked before every visit, so mutations
/// made by the callback are observable in the order JavaScriptCore observes
/// them.
pub fn for_each<T, F, E>(array: &mut Array<T>, mut callback: F) -> Result<(), Error<E>>
where
    T: Clone,
    F: FnMut(T, u32, &mut Array<T>) -> Result<(), E>,
{
    let length = array.length();
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        callback(value, index, array).map_err(Error::Callback)?;
        cursor = index + 1;
    }
    Ok(())
}

/// Implements `Array.prototype.map`.
///
/// The result has the captured length and holes at every index that was a
/// hole when visited, so sparse input stays sparse. A mapped value is written
/// at the same index it was read from.
pub fn map<T, U, F, E>(array: &mut Array<T>, mut callback: F) -> Result<Array<U>, Error<E>>
where
    T: Clone,
    F: FnMut(T, u32, &mut Array<T>) -> Result<U, E>,
{
    let length = array.length();
    let mut result = Array::with_length(u64::from(length))?;
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        let mapped = callback(value, index, array).map_err(Error::Callback)?;
        result.set(u64::from(index), mapped)?;
        cursor = index + 1;
    }
    Ok(result)
}

/// Implements `Array.prototype.filter`.
///
/// The result is dense and holds accepted elements in visitation order. Holes
/// are skipped. The callback receives `(element, index, array)`.
pub fn filter<T, F, E>(array: &mut Array<T>, mut callback: F) -> Result<Array<T>, Error<E>>
where
    T: Clone,
    F: FnMut(T, u32, &mut Array<T>) -> Result<bool, E>,
{
    let length = array.length();
    let mut result = Array::new();
    let mut next = 0u32;
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        if callback(value.clone(), index, array).map_err(Error::Callback)? {
            result.set(u64::from(next), value)?;
            next += 1;
        }
        cursor = index + 1;
    }
    Ok(result)
}

/// Implements `Array.prototype.some`.
///
/// Returns as soon as the callback returns `true`; later elements are not
/// visited.
pub fn some<T, F, E>(array: &mut Array<T>, mut callback: F) -> Result<bool, Error<E>>
where
    T: Clone,
    F: FnMut(T, u32, &mut Array<T>) -> Result<bool, E>,
{
    let length = array.length();
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        if callback(value, index, array).map_err(Error::Callback)? {
            return Ok(true);
        }
        cursor = index + 1;
    }
    Ok(false)
}

/// Implements `Array.prototype.every`.
///
/// Returns as soon as the callback returns `false`; later elements are not
/// visited.
pub fn every<T, F, E>(array: &mut Array<T>, mut callback: F) -> Result<bool, Error<E>>
where
    T: Clone,
    F: FnMut(T, u32, &mut Array<T>) -> Result<bool, E>,
{
    let length = array.length();
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        if !callback(value, index, array).map_err(Error::Callback)? {
            return Ok(false);
        }
        cursor = index + 1;
    }
    Ok(true)
}

/// Implements the same-type form of `Array.prototype.reduce`.
///
/// With `initial` absent, the first present element becomes the accumulator
/// and holes before it are skipped. With no initial value and no present
/// element, returns [`Error::EmptyReduce`]. The callback receives
/// `(accumulator, element, index, array)`.
pub fn reduce<T, F, E>(
    array: &mut Array<T>,
    initial: Option<T>,
    mut callback: F,
) -> Result<T, Error<E>>
where
    T: Clone,
    F: FnMut(T, T, u32, &mut Array<T>) -> Result<T, E>,
{
    let length = array.length();
    let mut cursor = 0;
    let mut accumulator = match initial {
        Some(value) => value,
        None => loop {
            let Some(index) = next_present(array, cursor, length) else {
                return Err(Error::EmptyReduce);
            };
            let Some(value) = array.get(u64::from(index)).cloned() else {
                cursor = index + 1;
                continue;
            };
            cursor = index + 1;
            break value;
        },
    };

    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        accumulator = callback(accumulator, value, index, array).map_err(Error::Callback)?;
        cursor = index + 1;
    }
    Ok(accumulator)
}

/// Reduces with a caller-supplied initial accumulator whose type may differ
/// from the element type.
///
/// This covers the initial-value form of `Array.prototype.reduce` when the
/// accumulator is not an element value. The callback receives
/// `(accumulator, element, index, array)`.
pub fn reduce_with<T, A, F, E>(
    array: &mut Array<T>,
    initial: A,
    mut callback: F,
) -> Result<A, Error<E>>
where
    T: Clone,
    F: FnMut(A, T, u32, &mut Array<T>) -> Result<A, E>,
{
    let length = array.length();
    let mut accumulator = initial;
    let mut cursor = 0;
    while let Some(index) = next_present(array, cursor, length) {
        let Some(value) = array.get(u64::from(index)).cloned() else {
            cursor = index + 1;
            continue;
        };
        accumulator = callback(accumulator, value, index, array).map_err(Error::Callback)?;
        cursor = index + 1;
    }
    Ok(accumulator)
}

fn clamped_index(index: i64, length: u32) -> u32 {
    let length = i64::from(length);
    if index < 0 {
        length.saturating_add(index).max(0) as u32
    } else {
        index.min(length) as u32
    }
}

fn next_present<T>(array: &Array<T>, start: u32, length: u32) -> Option<u32> {
    if start >= length {
        return None;
    }
    if array.has(u64::from(start)) {
        return Some(start);
    }
    array
        .iter()
        .find(|&(index, _)| index >= start && index < length)
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    enum Value {
        Undefined,
        Number(f64),
        Text(&'static str),
    }

    fn number(value: f64) -> Value {
        Value::Number(value)
    }

    fn undefined() -> Value {
        Value::Undefined
    }

    fn strict_equal(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Number(left), Value::Number(right)) => left == right,
            _ => left == right,
        }
    }

    fn same_value_zero(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Number(left), Value::Number(right)) => {
                left == right || (left.is_nan() && right.is_nan())
            }
            _ => left == right,
        }
    }

    fn build(length: u32, entries: &[(u32, Value)]) -> Array<Value> {
        let mut array = Array::with_length(u64::from(length)).unwrap();
        for (index, value) in entries {
            array.set(u64::from(*index), value.clone()).unwrap();
        }
        array
    }

    fn encode(value: &Value) -> String {
        match value {
            Value::Undefined => "U".to_owned(),
            Value::Number(value) => {
                if value.is_nan() {
                    "NaN".to_owned()
                } else {
                    value.to_string()
                }
            }
            Value::Text(text) => (*text).to_owned(),
        }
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

    fn index_text(index: Option<u32>) -> String {
        index.map_or_else(|| "-1".to_owned(), |index| index.to_string())
    }

    fn abrupt_name(error: &Error<&'static str>) -> &'static str {
        match error {
            Error::Callback(name) => name,
            Error::Array(error) => error.js_name(),
            Error::EmptyReduce => "TypeError",
        }
    }

    #[test]
    fn includes_visits_holes_as_undefined_and_clamps_from_index() {
        let array = build(4, &[(1, Value::Undefined), (3, number(4.0))]);
        assert!(includes(
            &array,
            &Value::Undefined,
            0,
            &undefined(),
            same_value_zero
        ));
        assert!(includes(
            &array,
            &Value::Undefined,
            2,
            &undefined(),
            same_value_zero
        ));
        assert!(includes(
            &array,
            &number(4.0),
            0,
            &undefined(),
            same_value_zero
        ));
        assert!(includes(
            &array,
            &number(4.0),
            -1,
            &undefined(),
            same_value_zero
        ));
        assert!(!includes(
            &array,
            &number(4.0),
            4,
            &undefined(),
            same_value_zero
        ));
        assert!(!includes(
            &array,
            &number(1.0),
            0,
            &undefined(),
            same_value_zero
        ));

        let nan_array = build(2, &[(1, number(f64::NAN))]);
        assert!(includes(
            &nan_array,
            &number(f64::NAN),
            0,
            &undefined(),
            same_value_zero
        ));
        assert!(!includes(
            &nan_array,
            &number(f64::NAN),
            0,
            &undefined(),
            strict_equal
        ));
    }

    #[test]
    fn index_of_skips_holes_and_handles_from_index() {
        let array = build(
            5,
            &[(1, number(2.0)), (3, number(2.0)), (4, Value::Undefined)],
        );
        assert_eq!(index_of(&array, &number(2.0), 0, strict_equal), Some(1));
        assert_eq!(index_of(&array, &number(2.0), 2, strict_equal), Some(3));
        assert_eq!(index_of(&array, &number(2.0), -2, strict_equal), Some(3));
        assert_eq!(
            index_of(&array, &Value::Undefined, 0, strict_equal),
            Some(4)
        );
        assert_eq!(index_of(&array, &number(9.0), 0, strict_equal), None);
        assert_eq!(index_of(&array, &number(2.0), 5, strict_equal), None);
        assert_eq!(index_of(&array, &number(2.0), -20, strict_equal), Some(1));

        let nan_array = build(1, &[(0, number(f64::NAN))]);
        assert_eq!(
            index_of(&nan_array, &number(f64::NAN), 0, strict_equal),
            None
        );

        let text_array = build(2, &[(0, Value::Text("first")), (1, Value::Text("last"))]);
        assert_eq!(
            index_of(&text_array, &Value::Text("first"), 0, strict_equal),
            Some(0)
        );
        assert_eq!(
            last_index_of(&text_array, &Value::Text("first"), None, strict_equal),
            Some(0)
        );
    }

    #[test]
    fn last_index_of_skips_holes_and_handles_from_index() {
        let array = build(
            5,
            &[(1, number(2.0)), (3, number(2.0)), (4, Value::Undefined)],
        );
        assert_eq!(
            last_index_of(&array, &number(2.0), None, strict_equal),
            Some(3)
        );
        assert_eq!(
            last_index_of(&array, &number(2.0), Some(2), strict_equal),
            Some(1)
        );
        assert_eq!(
            last_index_of(&array, &number(2.0), Some(-2), strict_equal),
            Some(3)
        );
        assert_eq!(
            last_index_of(&array, &Value::Undefined, None, strict_equal),
            Some(4)
        );
        assert_eq!(
            last_index_of(&array, &number(2.0), Some(-20), strict_equal),
            None
        );
        assert_eq!(
            last_index_of(&array, &number(2.0), Some(99), strict_equal),
            Some(3)
        );
        assert_eq!(
            last_index_of(&array, &number(9.0), None, strict_equal),
            None
        );
    }

    #[test]
    fn for_each_visits_present_elements_in_order_and_observes_mutation() {
        let mut array = build(5, &[(0, number(1.0)), (2, number(3.0))]);
        let mut seen = Vec::new();
        for_each::<Value, _, &'static str>(&mut array, |value, index, array| {
            seen.push((index, value));
            if index == 0 {
                array.set(1, number(9.0)).unwrap();
                array.set(2, number(30.0)).unwrap();
                assert!(!array.delete(3));
                array.set(5, number(50.0)).unwrap();
            }
            if index == 2 {
                array.set(4, number(40.0)).unwrap();
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(
            seen,
            vec![
                (0, number(1.0)),
                (1, number(9.0)),
                (2, number(30.0)),
                (4, number(40.0)),
            ]
        );
        assert_eq!(dump(&array), "len=6|1|9|30|H|40|50");
    }

    #[test]
    fn for_each_stops_on_abrupt_completion() {
        let mut array = build(5, &[(0, number(1.0)), (2, number(3.0)), (4, number(5.0))]);
        let mut seen = Vec::new();
        let result = for_each::<Value, _, &'static str>(&mut array, |_value, index, _array| {
            seen.push(index);
            if index == 2 {
                return Err("stop");
            }
            Ok(())
        });
        assert_eq!(result, Err(Error::Callback("stop")));
        assert_eq!(seen, vec![0, 2]);
        assert_eq!(dump(&array), "len=5|1|H|3|H|5");
    }

    #[test]
    fn map_preserves_holes_and_the_captured_length() {
        let mut array = build(4, &[(0, number(1.0)), (2, number(3.0))]);
        let result = map::<Value, Value, _, &'static str>(&mut array, |value, index, array| {
            if index == 0 {
                array.set(1, number(5.0)).unwrap();
            }
            match value {
                Value::Number(value) => Ok(number(value * 2.0)),
                _ => Ok(Value::Undefined),
            }
        })
        .unwrap();
        assert_eq!(dump(&result), "len=4|2|10|6|H");
        assert_eq!(dump(&array), "len=4|1|5|3|H");
    }

    #[test]
    fn map_keeps_the_captured_length_when_the_source_grows() {
        let mut array = build(2, &[(0, number(1.0))]);
        let result = map::<Value, Value, _, &'static str>(&mut array, |value, index, array| {
            if index == 0 {
                array.set(2, number(9.0)).unwrap();
            }
            Ok(value)
        })
        .unwrap();
        assert_eq!(dump(&result), "len=2|1|H");
        assert_eq!(dump(&array), "len=3|1|H|9");
    }

    #[test]
    fn map_stops_on_abrupt_completion() {
        let mut array = build(4, &[(0, number(1.0)), (1, number(2.0)), (2, number(3.0))]);
        let mut seen = Vec::new();
        let result = map::<Value, Value, _, &'static str>(&mut array, |value, index, _array| {
            seen.push(index);
            if index == 1 {
                return Err("map");
            }
            Ok(value)
        });
        assert_eq!(result, Err(Error::Callback("map")));
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn filter_compacts_present_values_in_order() {
        let mut array = build(
            5,
            &[
                (0, number(1.0)),
                (1, number(2.0)),
                (3, number(4.0)),
                (4, number(5.0)),
            ],
        );
        let result =
            filter::<Value, _, &'static str>(&mut array, |value, _index, _array| match value {
                Value::Number(value) => Ok(value % 2.0 == 0.0),
                _ => Ok(false),
            })
            .unwrap();
        assert_eq!(dump(&result), "len=2|2|4");
    }

    #[test]
    fn filter_stops_on_abrupt_completion() {
        let mut array = build(4, &[(0, number(1.0)), (2, number(3.0))]);
        let mut seen = Vec::new();
        let result = filter::<Value, _, &'static str>(&mut array, |_value, index, _array| {
            seen.push(index);
            if index == 2 {
                return Err("filter");
            }
            Ok(true)
        });
        assert_eq!(result, Err(Error::Callback("filter")));
        assert_eq!(seen, vec![0, 2]);
    }

    #[test]
    fn some_and_every_short_circuit_in_index_order() {
        let mut array = build(4, &[(0, number(1.0)), (2, number(3.0)), (3, number(4.0))]);
        let mut log = Vec::new();
        let found = some::<Value, _, &'static str>(&mut array, |value, index, _array| {
            log.push(index);
            Ok(value == number(3.0))
        })
        .unwrap();
        assert!(found);
        assert_eq!(log, vec![0, 2]);

        log.clear();
        let all = every::<Value, _, &'static str>(&mut array, |value, index, _array| {
            log.push(index);
            Ok(value != number(4.0))
        })
        .unwrap();
        assert!(!all);
        assert_eq!(log, vec![0, 2, 3]);
    }

    #[test]
    fn some_and_every_stop_on_abrupt_completion() {
        let mut array = build(3, &[(0, number(1.0)), (2, number(3.0))]);
        let mut log = Vec::new();
        let result = some::<Value, _, &'static str>(&mut array, |_value, index, _array| {
            log.push(index);
            if index == 0 { Err("some") } else { Ok(false) }
        });
        assert_eq!(result, Err(Error::Callback("some")));
        assert_eq!(log, vec![0]);

        log.clear();
        let result = every::<Value, _, &'static str>(&mut array, |_value, index, _array| {
            log.push(index);
            if index == 0 { Err("every") } else { Ok(true) }
        });
        assert_eq!(result, Err(Error::Callback("every")));
        assert_eq!(log, vec![0]);
    }

    #[test]
    fn reduce_skips_holes_and_supports_initial_values() {
        let mut array = build(5, &[(1, number(2.0)), (3, number(4.0))]);
        let sum = reduce::<Value, _, &'static str>(
            &mut array,
            Some(number(10.0)),
            |accumulator, value, index, _array| match (accumulator, value) {
                (Value::Number(accumulator), Value::Number(value)) => {
                    Ok(number(accumulator + value + f64::from(index)))
                }
                _ => Ok(Value::Undefined),
            },
        )
        .unwrap();
        assert_eq!(sum, number(20.0));

        let sum = reduce::<Value, _, &'static str>(&mut array, None, |accumulator, value, _, _| {
            match (accumulator, value) {
                (Value::Number(accumulator), Value::Number(value)) => {
                    Ok(number(accumulator + value))
                }
                _ => Ok(Value::Undefined),
            }
        })
        .unwrap();
        assert_eq!(sum, number(6.0));
    }

    #[test]
    fn reduce_observes_mutations_between_visits() {
        let mut array = build(4, &[(0, number(1.0)), (1, number(2.0)), (2, number(3.0))]);
        let mut seen = Vec::new();
        let sum = reduce::<Value, _, &'static str>(
            &mut array,
            Some(number(0.0)),
            |accumulator, value, index, array| {
                if index == 0 {
                    assert!(array.delete(1));
                    array.set(3, number(4.0)).unwrap();
                }
                seen.push(index);
                match (accumulator, value) {
                    (Value::Number(accumulator), Value::Number(value)) => {
                        Ok(number(accumulator + value))
                    }
                    _ => Ok(Value::Undefined),
                }
            },
        )
        .unwrap();
        assert_eq!(seen, vec![0, 2, 3]);
        assert_eq!(sum, number(8.0));
    }

    #[test]
    fn reduce_without_a_present_element_reports_the_empty_case() {
        let mut array = Array::<Value>::with_length(3).unwrap();
        let result: Error<&'static str> =
            reduce(&mut array, None, |accumulator, _value, _index, _array| {
                Ok(accumulator)
            })
            .unwrap_err();
        assert_eq!(result, Error::EmptyReduce);
        assert_eq!(result.js_name(), "TypeError");
    }

    #[test]
    fn reduce_with_accepts_a_different_accumulator_type() {
        let mut array = build(3, &[(0, number(1.0)), (2, number(3.0))]);
        let text = reduce_with::<Value, String, _, &'static str>(
            &mut array,
            String::new(),
            |mut accumulator, value, _index, _array| {
                if let Value::Number(value) = value {
                    accumulator.push_str(&value.to_string());
                }
                Ok(accumulator)
            },
        )
        .unwrap();
        assert_eq!(text, "13");
    }

    #[test]
    fn reduce_stops_on_abrupt_completion() {
        let mut array = build(3, &[(0, number(1.0)), (1, number(2.0))]);
        let mut seen = Vec::new();
        let result = reduce::<Value, _, &'static str>(
            &mut array,
            Some(number(0.0)),
            |accumulator, value, index, _array| {
                seen.push(index);
                if index == 1 {
                    return Err("reduce");
                }
                match (accumulator, value) {
                    (Value::Number(accumulator), Value::Number(value)) => {
                        Ok(number(accumulator + value))
                    }
                    _ => Ok(Value::Undefined),
                }
            },
        );
        assert_eq!(result, Err(Error::Callback("reduce")));
        assert_eq!(seen, vec![0, 1]);
    }

    fn run_native(script: &str) -> String {
        let jsc =
            std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point at the pinned jsc shell");
        let output = std::process::Command::new(jsc)
            .arg("-e")
            .arg(script)
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("jsc output is utf8")
    }

    #[test]
    #[ignore = "set NATIVE_JSC to the pinned jsc shell to run the differential test"]
    fn differential_array_methods_against_native_jsc() {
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
run("includes", () => {
    const array = build(4, [[1, undefined], [3, 4]]);
    return [array.includes(undefined), array.includes(undefined, 2), array.includes(4),
        array.includes(4, -1), array.includes(4, 4)].join(",");
});
run("indexof", () => {
    const array = build(5, [[1, 2], [3, 2], [4, undefined]]);
    return [array.indexOf(2), array.indexOf(2, 2), array.indexOf(2, -2),
        array.indexOf(undefined), array.indexOf(9)].join(",");
});
run("lastindexof", () => {
    const array = build(5, [[1, 2], [3, 2], [4, undefined]]);
    return [array.lastIndexOf(2), array.lastIndexOf(2, 2), array.lastIndexOf(2, -2),
        array.lastIndexOf(undefined), array.lastIndexOf(2, -20),
        array.lastIndexOf(2, 99), array.lastIndexOf(9)].join(",");
});
run("foreach", () => {
    const array = build(5, [[0, 10], [2, 20], [4, 40]]);
    const log = [];
    array.forEach((value, index) => log.push(index + ":" + enc(value)));
    return log.join(",");
});
run("foreachmutation", () => {
    const array = build(5, [[0, 1], [2, 3]]);
    const seen = [];
    array.forEach((value, index) => {
        seen.push(index + ":" + enc(value));
        if (index === 0) {
            array[1] = 9;
            array[2] = 30;
            delete array[3];
            array[5] = 50;
        }
        if (index === 2)
            array[4] = 40;
    });
    return seen.join(",") + " " + dump(array);
});
run("map", () => {
    const array = build(4, [[0, 1], [2, 3]]);
    const result = array.map((value, index) => {
        if (index === 0)
            array[1] = 5;
        return value * 2;
    });
    return dump(result) + " " + dump(array);
});
run("filter", () => {
    const array = build(5, [[0, 1], [1, 2], [3, 4], [4, 5]]);
    return dump(array.filter((value) => value % 2 === 0));
});
run("someevery", () => {
    const array = build(4, [[0, 1], [2, 3], [3, 4]]);
    const log = [];
    const some = array.some((value, index) => { log.push(String(index)); return value === 3; });
    const every = array.every((value, index) => { log.push("e" + index); return value < 4; });
    return [some, every, log.join(",")].join(" ");
});
run("reduce", () => {
    const array = build(5, [[1, 2], [3, 4]]);
    const withInitial = array.reduce((accumulator, value, index) => accumulator + value + index, 10);
    const withoutInitial = array.reduce((accumulator, value) => accumulator + value);
    let empty;
    try { new Array(3).reduce((left, right) => left + right); }
    catch (error) { empty = error.name; }
    return [withInitial, withoutInitial, empty].join(" ");
});
run("abrupt", () => {
    const array = build(5, [[0, 1], [2, 3], [4, 5]]);
    const seen = [];
    let error;
    try {
        array.forEach((value, index) => {
            seen.push(index);
            if (index === 2)
                throw new RangeError("stop");
        });
    } catch (caught) { error = caught.name; }
    return seen.join(",") + " " + error + " " + dump(array);
});
run("mapabrupt", () => {
    const array = build(4, [[0, 1], [1, 2], [2, 3]]);
    const seen = [];
    let error;
    try {
        array.map((value, index) => {
            seen.push(index);
            if (index === 1)
                throw new TypeError("stop");
            return value;
        });
    } catch (caught) { error = caught.name; }
    return seen.join(",") + " " + error;
});
run("reduceabrupt", () => {
    const array = build(4, [[0, 1], [1, 2], [2, 3]]);
    const seen = [];
    let error;
    try {
        array.reduce((accumulator, value, index) => {
            seen.push(index);
            if (index === 1)
                throw new RangeError("stop");
            return accumulator + value;
        }, 0);
    } catch (caught) { error = caught.name; }
    return seen.join(",") + " " + error;
});
"#;

        let native = run_native(script);
        let mut ours = Vec::new();

        let includes_array = build(4, &[(1, Value::Undefined), (3, number(4.0))]);
        let includes_values = [
            includes(
                &includes_array,
                &Value::Undefined,
                0,
                &undefined(),
                same_value_zero,
            ),
            includes(
                &includes_array,
                &Value::Undefined,
                2,
                &undefined(),
                same_value_zero,
            ),
            includes(
                &includes_array,
                &number(4.0),
                0,
                &undefined(),
                same_value_zero,
            ),
            includes(
                &includes_array,
                &number(4.0),
                -1,
                &undefined(),
                same_value_zero,
            ),
            includes(
                &includes_array,
                &number(4.0),
                4,
                &undefined(),
                same_value_zero,
            ),
        ];
        ours.push(format!(
            "includes {}",
            includes_values
                .iter()
                .map(bool::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));

        let index_array = build(
            5,
            &[(1, number(2.0)), (3, number(2.0)), (4, Value::Undefined)],
        );
        ours.push(format!(
            "indexof {},{},{},{},{}",
            index_text(index_of(&index_array, &number(2.0), 0, strict_equal)),
            index_text(index_of(&index_array, &number(2.0), 2, strict_equal)),
            index_text(index_of(&index_array, &number(2.0), -2, strict_equal)),
            index_text(index_of(&index_array, &Value::Undefined, 0, strict_equal)),
            index_text(index_of(&index_array, &number(9.0), 0, strict_equal)),
        ));
        ours.push(format!(
            "lastindexof {},{},{},{},{},{},{}",
            index_text(last_index_of(
                &index_array,
                &number(2.0),
                None,
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &number(2.0),
                Some(2),
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &number(2.0),
                Some(-2),
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &Value::Undefined,
                None,
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &number(2.0),
                Some(-20),
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &number(2.0),
                Some(99),
                strict_equal
            )),
            index_text(last_index_of(
                &index_array,
                &number(9.0),
                None,
                strict_equal
            )),
        ));

        let mut foreach_array = build(
            5,
            &[(0, number(10.0)), (2, number(20.0)), (4, number(40.0))],
        );
        let mut foreach_log = Vec::new();
        for_each::<Value, _, &'static str>(&mut foreach_array, |value, index, _array| {
            foreach_log.push(format!("{index}:{}", encode(&value)));
            Ok(())
        })
        .unwrap();
        ours.push(format!("foreach {}", foreach_log.join(",")));

        let mut mutation_array = build(5, &[(0, number(1.0)), (2, number(3.0))]);
        let mut mutation_log = Vec::new();
        for_each::<Value, _, &'static str>(&mut mutation_array, |value, index, array| {
            mutation_log.push(format!("{index}:{}", encode(&value)));
            if index == 0 {
                array.set(1, number(9.0)).unwrap();
                array.set(2, number(30.0)).unwrap();
                assert!(!array.delete(3));
                array.set(5, number(50.0)).unwrap();
            }
            if index == 2 {
                array.set(4, number(40.0)).unwrap();
            }
            Ok(())
        })
        .unwrap();
        ours.push(format!(
            "foreachmutation {} {}",
            mutation_log.join(","),
            dump(&mutation_array)
        ));

        let mut map_array = build(4, &[(0, number(1.0)), (2, number(3.0))]);
        let map_result =
            map::<Value, Value, _, &'static str>(&mut map_array, |value, index, array| {
                if index == 0 {
                    array.set(1, number(5.0)).unwrap();
                }
                match value {
                    Value::Number(value) => Ok(number(value * 2.0)),
                    _ => Ok(Value::Undefined),
                }
            })
            .unwrap();
        ours.push(format!("map {} {}", dump(&map_result), dump(&map_array)));

        let mut filter_array = build(
            5,
            &[
                (0, number(1.0)),
                (1, number(2.0)),
                (3, number(4.0)),
                (4, number(5.0)),
            ],
        );
        let filter_result = filter::<Value, _, &'static str>(
            &mut filter_array,
            |value, _index, _array| match value {
                Value::Number(value) => Ok(value % 2.0 == 0.0),
                _ => Ok(false),
            },
        )
        .unwrap();
        ours.push(format!("filter {}", dump(&filter_result)));

        let mut some_every_array =
            build(4, &[(0, number(1.0)), (2, number(3.0)), (3, number(4.0))]);
        let mut some_every_log = Vec::new();
        let some_result =
            some::<Value, _, &'static str>(&mut some_every_array, |value, index, _array| {
                some_every_log.push(index.to_string());
                Ok(value == number(3.0))
            })
            .unwrap();
        let every_result =
            every::<Value, _, &'static str>(&mut some_every_array, |value, index, _array| {
                some_every_log.push(format!("e{index}"));
                Ok(value != number(4.0))
            })
            .unwrap();
        ours.push(format!(
            "someevery {} {} {}",
            some_result,
            every_result,
            some_every_log.join(",")
        ));

        let mut reduce_array = build(5, &[(1, number(2.0)), (3, number(4.0))]);
        let with_initial = reduce::<Value, _, &'static str>(
            &mut reduce_array,
            Some(number(10.0)),
            |accumulator, value, index, _array| match (accumulator, value) {
                (Value::Number(accumulator), Value::Number(value)) => {
                    Ok(number(accumulator + value + f64::from(index)))
                }
                _ => Ok(Value::Undefined),
            },
        )
        .unwrap();
        let without_initial = reduce::<Value, _, &'static str>(
            &mut reduce_array,
            None,
            |accumulator, value, _, _| match (accumulator, value) {
                (Value::Number(accumulator), Value::Number(value)) => {
                    Ok(number(accumulator + value))
                }
                _ => Ok(Value::Undefined),
            },
        )
        .unwrap();
        let mut empty = Array::<Value>::with_length(3).unwrap();
        let empty: Error<&'static str> =
            reduce(&mut empty, None, |accumulator, _value, _index, _array| {
                Ok(accumulator)
            })
            .unwrap_err();
        ours.push(format!(
            "reduce {} {} {}",
            encode(&with_initial),
            encode(&without_initial),
            empty.js_name()
        ));

        let mut abrupt_array = build(5, &[(0, number(1.0)), (2, number(3.0)), (4, number(5.0))]);
        let mut abrupt_log = Vec::new();
        let abrupt =
            for_each::<Value, _, &'static str>(&mut abrupt_array, |_value, index, _array| {
                abrupt_log.push(index.to_string());
                if index == 2 {
                    return Err("RangeError");
                }
                Ok(())
            })
            .unwrap_err();
        ours.push(format!(
            "abrupt {} {} {}",
            abrupt_log.join(","),
            abrupt_name(&abrupt),
            dump(&abrupt_array)
        ));

        let mut map_abrupt_array =
            build(4, &[(0, number(1.0)), (1, number(2.0)), (2, number(3.0))]);
        let mut map_abrupt_log = Vec::new();
        let map_abrupt =
            map::<Value, Value, _, &'static str>(&mut map_abrupt_array, |value, index, _array| {
                map_abrupt_log.push(index.to_string());
                if index == 1 {
                    return Err("TypeError");
                }
                Ok(value)
            })
            .unwrap_err();
        ours.push(format!(
            "mapabrupt {} {}",
            map_abrupt_log.join(","),
            abrupt_name(&map_abrupt)
        ));

        let mut reduce_abrupt_array =
            build(4, &[(0, number(1.0)), (1, number(2.0)), (2, number(3.0))]);
        let mut reduce_abrupt_log = Vec::new();
        let reduce_abrupt = reduce::<Value, _, &'static str>(
            &mut reduce_abrupt_array,
            Some(number(0.0)),
            |accumulator, value, index, _array| {
                reduce_abrupt_log.push(index.to_string());
                if index == 1 {
                    return Err("RangeError");
                }
                match (accumulator, value) {
                    (Value::Number(accumulator), Value::Number(value)) => {
                        Ok(number(accumulator + value))
                    }
                    _ => Ok(Value::Undefined),
                }
            },
        )
        .unwrap_err();
        ours.push(format!(
            "reduceabrupt {} {}",
            reduce_abrupt_log.join(","),
            abrupt_name(&reduce_abrupt)
        ));

        assert_eq!(ours.join("\n"), native.trim_end());
    }
}
