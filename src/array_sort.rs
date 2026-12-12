// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the stable array sorting behavior from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     sortCompact
//     sortStableSort
//     sortCommit
//     sortImpl
//     arrayProtoFuncSort
//     arrayProtoFuncToSorted
//     arrayProtoFuncToReversed
//
//   Source/JavaScriptCore/runtime/StableSort.h
//     coerceComparatorResultToBoolean
//     stable ordering contract
//
//   Source/WTF/wtf/text/StringView.cpp
//     codePointCompare
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted ArrayPrototype.cpp algorithms are covered by the following
// notice and are used under the GNU Lesser General Public License, version 2
// or later. The BSD 3-Clause license above applies to the original jsc-rs
// work in this file; it does not replace or override the WebKit license terms.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
// Copyright (C) 2003 Peter Kelly (pmk@post.com)
// Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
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
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
// USA
//
// The stable-sort and string-comparison portions are covered by the following
// notices:
//
// Copyright (C) 2024-2026 Apple Inc. All rights reserved.
// Copyright (C) 2018-2026 the V8 project authors. All rights reserved.
// Copyright (C) 2014-2019 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Part of the upstream stable-sort implementation, e.g. galloping merge, is
// derived from Python's TimSort:
//
// Copyright (c) 2001-2018 Python Software Foundation; All Rights Reserved
//
// https://github.com/python/cpython/blob/master/Objects/listobject.c
//
// This Rust module implements a bottom-up stable merge sort rather than
// copying the galloping TimSort implementation.

//! Stable sparse-array sorting and the copying array methods.
//!
//! [`sort_by`] and [`sort`] port `Array.prototype.sort`: present `undefined`
//! elements move to the end in their original relative order, holes follow
//! them, and the non-undefined elements are stably sorted. The comparator
//! receives `(left, right, array)` and may read, mutate or re-enter the array;
//! as in JavaScriptCore, sorting uses a snapshot taken before the first
//! comparison and commits the result afterwards. An abrupt completion leaves
//! the snapshot's sort unfinished and therefore commits nothing, while any
//! mutations the callback already made remain.
//!
//! [`to_sorted_by`], [`to_sorted`] and [`to_reversed`] build a new dense array.
//! Following `Array.prototype.toSorted` and `toReversed`, holes become present
//! `undefined` values in the result, so the result has no holes.
//!
//! A comparator result is interpreted like `coerceComparatorResultToBoolean`:
//! a negative signed number means "left before right", zero or a positive
//! number means "not before", booleans use JavaScriptCore's inverted boolean
//! rule, and [`core::cmp::Ordering`] uses `Less`. The merge sort is stable and
//! does not panic when a comparator is inconsistent; inconsistent comparators
//! simply produce an unspecified but deterministic order.
//!
//! The default comparison converts every non-undefined element with the
//! supplied `to_utf16` callback exactly once, in compaction order, and then
//! compares UTF-16 code units lexicographically. Undefined elements and holes
//! are never converted. `sort` and `toSorted` do no observable work when the
//! captured length is less than two.
//!
//! `sort` and `sort_by` traverse only present elements while snapshotting and
//! deleting the tail. `toSorted`, `to_sorted_by` and `to_reversed` allocate one
//! element per captured index because their JavaScript results are dense.

use core::cmp::Ordering;
use core::convert::Infallible;
use core::fmt;

use crate::array::{Array, Error as ArrayError};

/// A comparator result interpreted like `Array.prototype.sort`.
pub trait ComparatorResult {
    /// Whether this result places the left element before the right element.
    fn precedes(self) -> bool;
}

impl ComparatorResult for i8 {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for i16 {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for i32 {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for i64 {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for i128 {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for isize {
    fn precedes(self) -> bool {
        self < 0
    }
}

impl ComparatorResult for f32 {
    fn precedes(self) -> bool {
        self < 0.0
    }
}

impl ComparatorResult for f64 {
    fn precedes(self) -> bool {
        self < 0.0
    }
}

impl ComparatorResult for Ordering {
    fn precedes(self) -> bool {
        self == Ordering::Less
    }
}

impl ComparatorResult for bool {
    fn precedes(self) -> bool {
        !self
    }
}

/// An error raised by a sorting or copying operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error<E = Infallible> {
    /// The array storage rejected a mutation.
    Array(ArrayError),
    /// The comparator or `to_utf16` conversion completed abruptly.
    Callback(E),
}

impl<E> From<ArrayError> for Error<E> {
    fn from(error: ArrayError) -> Self {
        Self::Array(error)
    }
}

impl<E> Error<E> {
    /// The ECMAScript error type associated with this condition.
    pub fn js_name(&self) -> &'static str {
        match self {
            Self::Array(error) => error.js_name(),
            Self::Callback(_) => "Error",
        }
    }
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Array(error) => error.fmt(formatter),
            Self::Callback(error) => error.fmt(formatter),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for Error<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Array(error) => Some(error),
            Self::Callback(error) => Some(error),
        }
    }
}

/// Stably sorts with a callback comparator.
///
/// `is_undefined` identifies present `undefined` elements and `undefined`
/// supplies the value written for them after the sorted elements. The
/// comparator receives the left and right snapshot values plus the array, so
/// it can observe or mutate the live array. It returns a signed result where a
/// negative value means the left value comes first.
pub fn sort_by<T, R, F, E>(
    array: &mut Array<T>,
    is_undefined: impl Fn(&T) -> bool,
    undefined: &T,
    mut comparator: F,
) -> Result<(), Error<E>>
where
    T: Clone,
    R: ComparatorResult,
    F: FnMut(&T, &T, &mut Array<T>) -> Result<R, E>,
{
    let length = array.length();
    if length < 2 {
        return Ok(());
    }
    let (values, undefined_count) = snapshot(array, is_undefined);
    let order = stable_order(values.len(), |left, right| {
        comparator(&values[left], &values[right], array)
            .map(|result| result.precedes())
            .map_err(Error::Callback)
    })?;
    let sorted = reorder(&values, &order);
    commit(array, length, sorted, undefined_count, undefined)?;
    Ok(())
}

/// Stably sorts with the default UTF-16 string comparison.
///
/// `to_utf16` converts each non-undefined element exactly once, in original
/// index order, before any comparisons. The resulting code units are compared
/// lexicographically. Present `undefined` values and holes are never passed to
/// the conversion.
pub fn sort<T, C, E>(
    array: &mut Array<T>,
    is_undefined: impl Fn(&T) -> bool,
    undefined: &T,
    mut to_utf16: C,
) -> Result<(), Error<E>>
where
    T: Clone,
    C: FnMut(&T) -> Result<Vec<u16>, E>,
{
    let length = array.length();
    if length < 2 {
        return Ok(());
    }
    let (values, undefined_count) = snapshot(array, is_undefined);
    let mut keys = Vec::with_capacity(values.len());
    for value in &values {
        keys.push(to_utf16(value).map_err(Error::Callback)?);
    }
    let order = stable_order(values.len(), |left, right| {
        Ok::<bool, Error<E>>(keys[left] < keys[right])
    })?;
    let sorted = reorder(&values, &order);
    commit(array, length, sorted, undefined_count, undefined)?;
    Ok(())
}

/// Returns a dense, stably sorted copy using a callback comparator.
///
/// Holes in the source become present `undefined` values in the result, as
/// required by `Array.prototype.toSorted`. The source is not modified.
pub fn to_sorted_by<T, R, F, E>(
    array: &Array<T>,
    is_undefined: impl Fn(&T) -> bool,
    undefined: &T,
    comparator: F,
) -> Result<Array<T>, Error<E>>
where
    T: Clone,
    R: ComparatorResult,
    F: FnMut(&T, &T, &mut Array<T>) -> Result<R, E>,
{
    let mut result = clone_dense(array, undefined)?;
    sort_by(&mut result, is_undefined, undefined, comparator)?;
    Ok(result)
}

/// Returns a dense copy stably sorted with the default UTF-16 comparison.
///
/// Holes in the source become present `undefined` values in the result, and
/// the source is not modified.
pub fn to_sorted<T, C, E>(
    array: &Array<T>,
    is_undefined: impl Fn(&T) -> bool,
    undefined: &T,
    to_utf16: C,
) -> Result<Array<T>, Error<E>>
where
    T: Clone,
    C: FnMut(&T) -> Result<Vec<u16>, E>,
{
    let mut result = clone_dense(array, undefined)?;
    sort(&mut result, is_undefined, undefined, to_utf16)?;
    Ok(result)
}

/// Returns a dense copy with elements in reverse index order.
///
/// Holes in the source become present `undefined` values in the result, as
/// required by `Array.prototype.toReversed`.
pub fn to_reversed<T: Clone>(array: &Array<T>, undefined: &T) -> Result<Array<T>, Error> {
    let length = array.length();
    let mut result = Array::with_length(u64::from(length))?;
    for index in 0..length {
        let source = length - 1 - index;
        let value = array
            .get(u64::from(source))
            .cloned()
            .unwrap_or_else(|| undefined.clone());
        result.set(u64::from(index), value)?;
    }
    Ok(result)
}

fn snapshot<T: Clone>(array: &Array<T>, is_undefined: impl Fn(&T) -> bool) -> (Vec<T>, usize) {
    let mut values = Vec::new();
    let mut undefined_count = 0;
    for (_, value) in array.iter() {
        if is_undefined(value) {
            undefined_count += 1;
        } else {
            values.push(value.clone());
        }
    }
    (values, undefined_count)
}

fn clone_dense<T: Clone>(source: &Array<T>, undefined: &T) -> Result<Array<T>, ArrayError> {
    let length = source.length();
    let mut result = Array::with_length(u64::from(length))?;
    for index in 0..length {
        let value = source
            .get(u64::from(index))
            .cloned()
            .unwrap_or_else(|| undefined.clone());
        result.set(u64::from(index), value)?;
    }
    Ok(result)
}

fn reorder<T: Clone>(values: &[T], order: &[usize]) -> Vec<T> {
    let mut sorted = Vec::with_capacity(order.len());
    for &index in order {
        sorted.push(values[index].clone());
    }
    sorted
}

/// Bottom-up stable merge sort over indices.
///
/// Taking the left run on ties makes the sort stable. The loop is iterative and
/// the merge never relies on the comparator forming a total order, so an
/// inconsistent comparator cannot trigger a panic inside a standard-library
/// sort implementation.
fn stable_order<E>(
    length: usize,
    mut before: impl FnMut(usize, usize) -> Result<bool, E>,
) -> Result<Vec<usize>, E> {
    let mut order = (0..length).collect::<Vec<_>>();
    if length < 2 {
        return Ok(order);
    }
    let mut scratch = vec![0usize; length];
    let mut width = 1usize;
    while width < length {
        let mut start = 0usize;
        while start < length {
            let middle = start.saturating_add(width).min(length);
            let end = start.saturating_add(width.saturating_mul(2)).min(length);
            let mut left = start;
            let mut right = middle;
            let mut output = start;
            while left < middle && right < end {
                if before(order[right], order[left])? {
                    scratch[output] = order[right];
                    right += 1;
                } else {
                    scratch[output] = order[left];
                    left += 1;
                }
                output += 1;
            }
            while left < middle {
                scratch[output] = order[left];
                left += 1;
                output += 1;
            }
            while right < end {
                scratch[output] = order[right];
                right += 1;
                output += 1;
            }
            start = end;
        }
        order.copy_from_slice(&scratch);
        width = width.saturating_mul(2);
    }
    Ok(order)
}

fn commit<T: Clone>(
    array: &mut Array<T>,
    length: u32,
    sorted: Vec<T>,
    undefined_count: usize,
    undefined: &T,
) -> Result<(), ArrayError> {
    let sorted_length = sorted.len();
    for (index, value) in sorted.into_iter().enumerate() {
        array.set(index as u64, value)?;
    }
    let undefined_end = sorted_length
        .checked_add(undefined_count)
        .ok_or(ArrayError::LengthExceeded)?;
    for index in sorted_length..undefined_end {
        array.set(index as u64, undefined.clone())?;
    }
    let tail = array
        .iter()
        .filter(|&(index, _)| index as usize >= undefined_end && index < length)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    for index in tail {
        let configurable = array
            .attributes(u64::from(index))
            .is_some_and(|attributes| attributes.configurable);
        if !configurable {
            return Err(ArrayError::ElementNotConfigurable);
        }
        array.delete(u64::from(index));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::array::ElementAttributes;

    #[derive(Clone, Debug, PartialEq)]
    enum Value {
        Undefined,
        Number(i32),
        Text(Vec<u16>),
    }

    fn number(value: i32) -> Value {
        Value::Number(value)
    }

    fn text(value: &str) -> Value {
        Value::Text(value.encode_utf16().collect())
    }

    fn undefined() -> Value {
        Value::Undefined
    }

    fn is_undefined(value: &Value) -> bool {
        matches!(value, Value::Undefined)
    }

    fn to_utf16(value: &Value) -> Result<Vec<u16>, &'static str> {
        match value {
            Value::Text(value) => Ok(value.clone()),
            Value::Number(value) => Ok(value.to_string().encode_utf16().collect()),
            Value::Undefined => Err("undefined must not be converted"),
        }
    }

    fn build(length: u32, entries: &[(u32, Value)]) -> Array<Value> {
        let mut array = Array::with_length(u64::from(length)).unwrap();
        for (index, value) in entries {
            array.set(u64::from(*index), value.clone()).unwrap();
        }
        array
    }

    fn dump(array: &Array<Value>) -> String {
        let mut output = format!("len={}", array.length());
        for index in 0..array.length() {
            output.push('|');
            match array.get(u64::from(index)) {
                None => output.push('H'),
                Some(Value::Undefined) => output.push('U'),
                Some(Value::Number(value)) => output.push_str(&value.to_string()),
                Some(Value::Text(value)) => {
                    for (position, unit) in value.iter().enumerate() {
                        if position != 0 {
                            output.push('.');
                        }
                        output.push_str(&format!("{unit:04x}"));
                    }
                }
            }
        }
        output
    }

    fn comparator(left: &Value, right: &Value) -> i32 {
        match (left, right) {
            (Value::Number(left), Value::Number(right)) => left - right,
            _ => 0,
        }
    }

    fn tens(left: &Value, right: &Value) -> i32 {
        match (left, right) {
            (Value::Number(left), Value::Number(right)) => left / 10 - right / 10,
            _ => 0,
        }
    }

    fn make_non_configurable(array: &mut Array<Value>, index: u64) {
        let value = array.get(index).cloned().unwrap_or(Value::Undefined);
        array
            .define_element(
                index,
                value,
                ElementAttributes {
                    writable: true,
                    enumerable: true,
                    configurable: false,
                },
            )
            .unwrap();
    }

    #[test]
    fn sort_is_stable_and_moves_undefined_and_holes_to_the_end() {
        let mut array = build(
            8,
            &[
                (0, number(21)),
                (1, number(10)),
                (2, undefined()),
                (4, number(11)),
                (5, number(12)),
                (7, number(22)),
            ],
        );
        sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |left, right, _array| Ok(tens(left, right)),
        )
        .unwrap();
        assert_eq!(dump(&array), "len=8|10|11|12|21|22|U|H|H");
    }

    #[test]
    fn default_sort_uses_utf16_code_units_and_skips_undefined() {
        let mut array = build(
            8,
            &[
                (0, text("z")),
                (1, text("\u{e000}")),
                (3, text("a")),
                (5, text("\u{1f600}")),
                (6, undefined()),
            ],
        );
        sort::<Value, _, &'static str>(&mut array, is_undefined, &undefined(), to_utf16).unwrap();
        assert_eq!(dump(&array), "len=8|0061|007a|d83d.de00|e000|U|H|H|H");
    }

    #[test]
    fn default_sort_converts_numbers_with_to_string() {
        let mut array = build(
            4,
            &[
                (0, number(10)),
                (1, number(2)),
                (2, number(1)),
                (3, undefined()),
            ],
        );
        sort::<Value, _, &'static str>(&mut array, is_undefined, &undefined(), to_utf16).unwrap();
        assert_eq!(dump(&array), "len=4|1|10|2|U");
    }

    #[test]
    fn signed_zero_and_positive_results_do_not_move_an_element_forward() {
        let mut always_positive = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        sort_by::<Value, i32, _, &'static str>(
            &mut always_positive,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(1),
        )
        .unwrap();
        assert_eq!(dump(&always_positive), "len=3|3|1|2");

        let mut always_zero = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        sort_by::<Value, i32, _, &'static str>(
            &mut always_zero,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(0),
        )
        .unwrap();
        assert_eq!(dump(&always_zero), "len=3|3|1|2");

        let mut ordering = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        sort_by::<Value, Ordering, _, &'static str>(
            &mut ordering,
            is_undefined,
            &undefined(),
            |left, right, _array| match comparator(left, right) {
                value if value < 0 => Ok(Ordering::Less),
                value if value > 0 => Ok(Ordering::Greater),
                _ => Ok(Ordering::Equal),
            },
        )
        .unwrap();
        assert_eq!(dump(&ordering), "len=3|1|2|3");
    }

    #[test]
    fn inconsistent_comparators_do_not_panic() {
        let mut array = build(
            8,
            &[
                (0, number(8)),
                (1, number(1)),
                (2, number(7)),
                (3, number(2)),
                (4, number(6)),
                (5, number(3)),
                (6, number(5)),
                (7, number(4)),
            ],
        );
        sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(-1),
        )
        .unwrap();
        let mut values = (0..array.length())
            .map(|index| {
                array
                    .get(u64::from(index))
                    .and_then(|value| match value {
                        Value::Number(value) => Some(*value),
                        _ => None,
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>();
        values.sort_unstable();
        assert_eq!(values, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn comparator_can_mutate_the_live_array_but_snapshot_commit_wins() {
        let mut array = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut first = true;
        sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |left, right, array| {
                if first {
                    first = false;
                    array.set(0, number(99)).unwrap();
                    assert!(array.delete(2));
                    array.set(5, number(7)).unwrap();
                }
                Ok(comparator(left, right))
            },
        )
        .unwrap();
        assert_eq!(dump(&array), "len=6|1|2|3|H|H|7");
    }

    #[test]
    fn comparator_can_reenter_sort_before_the_outer_commit() {
        let mut array = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut entered = false;
        sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |left, right, array| {
                if !entered {
                    entered = true;
                    sort_by::<Value, i32, _, &'static str>(
                        array,
                        is_undefined,
                        &undefined(),
                        |left, right, _array| Ok(-comparator(left, right)),
                    )
                    .unwrap();
                }
                Ok(comparator(left, right))
            },
        )
        .unwrap();
        assert_eq!(dump(&array), "len=3|1|2|3");
    }

    #[test]
    fn comparator_exception_prevents_the_commit_but_keeps_callback_mutations() {
        let mut array = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut first = true;
        let result = sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |_left, _right, array| {
                if first {
                    first = false;
                    array.set(0, number(99)).unwrap();
                }
                Err("stop")
            },
        );
        assert_eq!(result, Err(Error::Callback("stop")));
        assert_eq!(dump(&array), "len=3|99|1|2");
    }

    #[test]
    fn conversion_exception_leaves_the_array_unchanged() {
        let mut array = build(4, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut calls = 0;
        let result =
            sort::<Value, _, &'static str>(&mut array, is_undefined, &undefined(), |value| {
                calls += 1;
                if calls == 2 {
                    Err("conversion")
                } else {
                    to_utf16(value)
                }
            });
        assert_eq!(result, Err(Error::Callback("conversion")));
        assert_eq!(dump(&array), "len=4|3|1|2|H");
    }

    #[test]
    fn to_sorted_returns_a_dense_copy_and_leaves_the_source_alone() {
        let source = build(
            6,
            &[
                (0, number(3)),
                (1, undefined()),
                (3, number(1)),
                (5, number(2)),
            ],
        );
        let sorted = to_sorted_by::<Value, i32, _, &'static str>(
            &source,
            is_undefined,
            &undefined(),
            |left, right, _array| Ok(comparator(left, right)),
        )
        .unwrap();
        assert_eq!(dump(&source), "len=6|3|U|H|1|H|2");
        assert_eq!(dump(&sorted), "len=6|1|2|3|U|U|U");
    }

    #[test]
    fn to_sorted_default_keeps_holes_undefined_and_dense() {
        let source = build(
            6,
            &[
                (0, text("z")),
                (1, undefined()),
                (3, text("a")),
                (5, text("\u{1f600}")),
            ],
        );
        let sorted =
            to_sorted::<Value, _, &'static str>(&source, is_undefined, &undefined(), to_utf16)
                .unwrap();
        assert_eq!(dump(&source), "len=6|007a|U|H|0061|H|d83d.de00");
        assert_eq!(dump(&sorted), "len=6|0061|007a|d83d.de00|U|U|U");
    }

    #[test]
    fn to_reversed_returns_a_dense_copy() {
        let source = build(5, &[(0, number(1)), (2, undefined()), (4, number(9))]);
        let reversed = to_reversed(&source, &undefined()).unwrap();
        assert_eq!(dump(&source), "len=5|1|H|U|H|9");
        assert_eq!(dump(&reversed), "len=5|9|U|U|U|1");
    }

    #[test]
    fn short_arrays_do_no_observable_work() {
        let mut empty = Array::<Value>::with_length(0).unwrap();
        sort::<Value, _, &'static str>(&mut empty, is_undefined, &undefined(), |_value| {
            Err("converted")
        })
        .unwrap();
        assert_eq!(dump(&empty), "len=0");

        let mut hole = Array::<Value>::with_length(1).unwrap();
        sort::<Value, _, &'static str>(&mut hole, is_undefined, &undefined(), |_value| {
            Err("converted")
        })
        .unwrap();
        assert_eq!(dump(&hole), "len=1|H");
        let sorted =
            to_sorted::<Value, _, &'static str>(&hole, is_undefined, &undefined(), |_value| {
                Err("converted")
            })
            .unwrap();
        assert_eq!(dump(&sorted), "len=1|U");
        let reversed = to_reversed(&hole, &undefined()).unwrap();
        assert_eq!(dump(&reversed), "len=1|U");
    }

    #[test]
    fn sort_all_holes_and_all_undefined_matches_native_layouts() {
        let mut holes = Array::<Value>::with_length(4).unwrap();
        sort_by::<Value, i32, _, &'static str>(
            &mut holes,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(0),
        )
        .unwrap();
        assert_eq!(dump(&holes), "len=4|H|H|H|H");

        let mut values = build(4, &[(0, undefined()), (2, undefined())]);
        sort_by::<Value, i32, _, &'static str>(
            &mut values,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(0),
        )
        .unwrap();
        assert_eq!(dump(&values), "len=4|U|U|H|H");
    }

    #[test]
    fn commit_failure_stops_at_a_non_configurable_tail_element() {
        let mut array = build(5, &[(0, number(1)), (1, number(2)), (4, number(9))]);
        make_non_configurable(&mut array, 4);
        let result = sort_by::<Value, i32, _, &'static str>(
            &mut array,
            is_undefined,
            &undefined(),
            |left, right, _array| Ok(comparator(left, right)),
        );
        assert_eq!(
            result,
            Err(Error::Array(ArrayError::ElementNotConfigurable))
        );
        assert_eq!(dump(&array), "len=5|1|2|9|H|9");
    }

    fn error_name(error: &Error<&'static str>) -> &'static str {
        match error {
            Error::Array(error) => error.js_name(),
            Error::Callback(name) => name,
        }
    }

    fn native_jsc() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("NATIVE_JSC") {
            return std::path::PathBuf::from(path);
        }
        if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
            return std::path::PathBuf::from(release).join("bin").join("jsc");
        }
        panic!("set NATIVE_JSC or WEBKIT_RELEASE to the pinned jsc shell");
    }

    #[test]
    #[ignore = "set NATIVE_JSC or WEBKIT_RELEASE to run against the pinned jsc shell"]
    fn differential_sort_methods_against_native_jsc() {
        let script = r#"
"use strict";
function present(array, index) { return index in array; }
function units(value) {
    let output = [];
    for (let index = 0; index < value.length; index++)
        output.push(value.charCodeAt(index).toString(16).padStart(4, "0"));
    return output.join(".");
}
function numText(array) {
    let text = "len=" + array.length;
    for (let index = 0; index < array.length; index++) {
        text += "|";
        text += present(array, index) ? (array[index] === undefined ? "U" : String(array[index])) : "H";
    }
    return text;
}
function strText(array) {
    let text = "len=" + array.length;
    for (let index = 0; index < array.length; index++) {
        text += "|";
        text += present(array, index) ? (array[index] === undefined ? "U" : units(array[index])) : "H";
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
run("sortdefault", () => {
    const array = build(8, [[0, "z"], [1, "\uE000"], [3, "a"], [5, "\u{1F600}"], [6, undefined]]);
    array.sort();
    return strText(array);
});
run("sortnumbers", () => {
    const array = [10, 2, 1, undefined];
    array.sort();
    return numText(array);
});
run("sortstable", () => {
    const array = build(8, [[0, 21], [1, 10], [2, undefined], [4, 11], [5, 12], [7, 22]]);
    array.sort((left, right) => ((left / 10) | 0) - ((right / 10) | 0));
    return numText(array);
});
run("sortmutation", () => {
    const array = build(3, [[0, 3], [1, 1], [2, 2]]);
    let first = true;
    array.sort((left, right) => {
        if (first) {
            first = false;
            array[0] = 99;
            delete array[2];
            array[5] = 7;
        }
        return left - right;
    });
    return numText(array);
});
run("sortexception", () => {
    const array = build(3, [[0, 3], [1, 1], [2, 2]]);
    let first = true, error;
    try {
        array.sort((left, right) => {
            if (first) {
                first = false;
                array[0] = 99;
            }
            throw new RangeError("stop");
        });
    } catch (caught) { error = caught.name; }
    return error + " " + numText(array);
});
run("tosorted", () => {
    const array = build(6, [[0, "z"], [1, undefined], [3, "a"], [5, "\u{1F600}"]]);
    const result = array.toSorted();
    return strText(array) + " / " + strText(result);
});
run("tosortedcmp", () => {
    const array = build(6, [[0, 3], [2, 1], [4, 2]]);
    const result = array.toSorted((left, right) => right - left);
    return numText(array) + " / " + numText(result);
});
run("tosortedexception", () => {
    const array = build(3, [[0, 3], [1, 1], [2, 2]]);
    let error;
    try {
        array.toSorted((left, right) => { throw new TypeError("stop"); });
    } catch (caught) { error = caught.name; }
    return error + " " + numText(array);
});
run("toreversed", () => {
    const array = build(5, [[0, 1], [2, undefined], [4, 9]]);
    const result = array.toReversed();
    return numText(array) + " / " + numText(result);
});
run("emptyholes", () => {
    const output = [];
    for (const length of [0, 1, 2]) {
        const array = new Array(length);
        output.push(numText(array.toSorted()));
        output.push(numText(array.toReversed()));
        array.sort();
        output.push(numText(array));
    }
    return output.join(";");
});
run("sortallholes", () => {
    const array = new Array(4);
    array.sort();
    return numText(array);
});
run("sortallundefined", () => {
    const array = build(4, [[0, undefined], [2, undefined]]);
    array.sort();
    return numText(array);
});
"#;

        let output = std::process::Command::new(native_jsc())
            .arg("-e")
            .arg(script)
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let native = String::from_utf8(output.stdout).expect("jsc output is utf8");

        let mut ours = Vec::new();

        let mut default_strings = build(
            8,
            &[
                (0, text("z")),
                (1, text("\u{e000}")),
                (3, text("a")),
                (5, text("\u{1f600}")),
                (6, undefined()),
            ],
        );
        sort::<Value, _, &'static str>(&mut default_strings, is_undefined, &undefined(), to_utf16)
            .unwrap();
        ours.push(format!("sortdefault {}", dump(&default_strings)));

        let mut default_numbers = build(
            4,
            &[
                (0, number(10)),
                (1, number(2)),
                (2, number(1)),
                (3, undefined()),
            ],
        );
        sort::<Value, _, &'static str>(&mut default_numbers, is_undefined, &undefined(), to_utf16)
            .unwrap();
        ours.push(format!("sortnumbers {}", dump(&default_numbers)));

        let mut stable = build(
            8,
            &[
                (0, number(21)),
                (1, number(10)),
                (2, undefined()),
                (4, number(11)),
                (5, number(12)),
                (7, number(22)),
            ],
        );
        sort_by::<Value, i32, _, &'static str>(
            &mut stable,
            is_undefined,
            &undefined(),
            |left, right, _array| Ok(tens(left, right)),
        )
        .unwrap();
        ours.push(format!("sortstable {}", dump(&stable)));

        let mut mutation = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut first = true;
        sort_by::<Value, i32, _, &'static str>(
            &mut mutation,
            is_undefined,
            &undefined(),
            |left, right, array| {
                if first {
                    first = false;
                    array.set(0, number(99)).unwrap();
                    assert!(array.delete(2));
                    array.set(5, number(7)).unwrap();
                }
                Ok(comparator(left, right))
            },
        )
        .unwrap();
        ours.push(format!("sortmutation {}", dump(&mutation)));

        let mut exception = build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let mut first = true;
        let error = sort_by::<Value, i32, _, &'static str>(
            &mut exception,
            is_undefined,
            &undefined(),
            |_left, _right, array| {
                if first {
                    first = false;
                    array.set(0, number(99)).unwrap();
                }
                Err("RangeError")
            },
        )
        .unwrap_err();
        ours.push(format!(
            "sortexception {} {}",
            error_name(&error),
            dump(&exception)
        ));

        let to_sorted_source = build(
            6,
            &[
                (0, text("z")),
                (1, undefined()),
                (3, text("a")),
                (5, text("\u{1f600}")),
            ],
        );
        let to_sorted_result = to_sorted::<Value, _, &'static str>(
            &to_sorted_source,
            is_undefined,
            &undefined(),
            to_utf16,
        )
        .unwrap();
        ours.push(format!(
            "tosorted {} / {}",
            dump(&to_sorted_source),
            dump(&to_sorted_result)
        ));

        let to_sorted_cmp_source = build(6, &[(0, number(3)), (2, number(1)), (4, number(2))]);
        let to_sorted_cmp_result = to_sorted_by::<Value, i32, _, &'static str>(
            &to_sorted_cmp_source,
            is_undefined,
            &undefined(),
            |left, right, _array| Ok(comparator(right, left)),
        )
        .unwrap();
        ours.push(format!(
            "tosortedcmp {} / {}",
            dump(&to_sorted_cmp_source),
            dump(&to_sorted_cmp_result)
        ));

        let to_sorted_exception_source =
            build(3, &[(0, number(3)), (1, number(1)), (2, number(2))]);
        let error = to_sorted_by::<Value, i32, _, &'static str>(
            &to_sorted_exception_source,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Err("TypeError"),
        )
        .unwrap_err();
        ours.push(format!(
            "tosortedexception {} {}",
            error_name(&error),
            dump(&to_sorted_exception_source)
        ));

        let to_reversed_source = build(5, &[(0, number(1)), (2, undefined()), (4, number(9))]);
        let to_reversed_result = to_reversed(&to_reversed_source, &undefined()).unwrap();
        ours.push(format!(
            "toreversed {} / {}",
            dump(&to_reversed_source),
            dump(&to_reversed_result)
        ));

        let mut empty_holes = Vec::new();
        for length in 0u32..=2 {
            let mut array = Array::<Value>::with_length(u64::from(length)).unwrap();
            let sorted =
                to_sorted::<Value, _, &'static str>(&array, is_undefined, &undefined(), to_utf16)
                    .unwrap();
            empty_holes.push(dump(&sorted));
            let reversed = to_reversed(&array, &undefined()).unwrap();
            empty_holes.push(dump(&reversed));
            sort_by::<Value, i32, _, &'static str>(
                &mut array,
                is_undefined,
                &undefined(),
                |_left, _right, _array| Ok(0),
            )
            .unwrap();
            empty_holes.push(dump(&array));
        }
        ours.push(format!("emptyholes {}", empty_holes.join(";")));

        let mut all_holes = Array::<Value>::with_length(4).unwrap();
        sort_by::<Value, i32, _, &'static str>(
            &mut all_holes,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(0),
        )
        .unwrap();
        ours.push(format!("sortallholes {}", dump(&all_holes)));

        let mut all_undefined = build(4, &[(0, undefined()), (2, undefined())]);
        sort_by::<Value, i32, _, &'static str>(
            &mut all_undefined,
            is_undefined,
            &undefined(),
            |_left, _right, _array| Ok(0),
        )
        .unwrap();
        ours.push(format!("sortallundefined {}", dump(&all_undefined)));

        assert_eq!(ours.join("\n"), native.trim_end());
    }
}
