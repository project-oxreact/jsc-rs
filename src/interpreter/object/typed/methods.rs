// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the argument handling and order of operations of the
// TypedArray prototype methods from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototypeFunctions.h
//     argumentClampedIndexFromStartOrEnd
//     genericTypedArrayViewProtoFuncSet
//     genericTypedArrayViewProtoFuncCopyWithin
//     genericTypedArrayViewProtoFuncFill
//     genericTypedArrayViewProtoFuncSlice
//     genericTypedArrayViewProtoFuncSubarray
//     genericTypedArrayViewProtoFuncIncludes
//     genericTypedArrayViewProtoFuncIndexOf
//     genericTypedArrayViewProtoFuncLastIndexOf
//     genericTypedArrayViewProtoFuncReverse
//     genericTypedArrayViewProtoFuncToReversed
//     genericTypedArrayViewProtoFuncSort
//     genericTypedArrayViewProtoFuncToSorted
//     genericTypedArrayViewProtoFuncSortImpl
//     genericTypedArrayViewProtoFuncWith
//     validateIntegerIndex
//
//   Source/JavaScriptCore/builtins/TypedArrayPrototype.js
//     at
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewInlines.h
//     setFromArrayLike
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those files are covered by the following notice:
//
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2013-2023 Apple Inc. All rights reserved.
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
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

//! The prototype methods `set`, `fill`, `copyWithin`, `slice`, `subarray`, `at`, `includes`,
//! `indexOf`, `lastIndexOf`, `reverse`, `toReversed`, `with`, `sort` and `toSorted` of the typed
//! arrays. `sort` and `toSorted` run the default order here. A comparator that is a function
//! is called by a loop that the compiler emits (see `sorting`), so this method never sees one
//! unless the call bypassed that loop, and then it is `Unsupported`. A comparator that is
//! neither a function nor `undefined` is the TypeError it is natively.
//!
//! The byte-level algorithms are in [`crate::typed_methods`]. This file converts the
//! script's arguments the way JavaScriptCore does, in its order, and turns the results
//! into heap objects: `slice` reserves and allocates a buffer of its own, and `subarray`
//! shares the receiver's buffer and its hidden edge. `toReversed` and `with` copy the way `slice`
//! does and so reserve a buffer of their own, of the receiver's type and never resizable.
//!
//! The BigInt views take and give BigInts. A value they store goes through `ToBigInt` and
//! wraps to 64 bits, a Number is a TypeError, and a search for anything but a BigInt finds
//! nothing. The numeric views do the same with Numbers: a search finds an element only when
//! the Number is exactly its value, so `1.5` is in no integer view and a string, a boolean or
//! a BigInt is in none.
//!
//! Conversions here run no user code. An argument that needs it (an object with its own
//! `valueOf` or `toString`) is `Unsupported`, as everywhere else in this engine.

use super::*;
use crate::buffers::{TypedArray, Value as ElementValue};

/// A `%TypedArray%.prototype` method with a native implementation here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TypedMethod {
    Set,
    Fill,
    CopyWithin,
    Slice,
    Subarray,
    At,
    Includes,
    IndexOf,
    LastIndexOf,
    Reverse,
    ToReversed,
    With,
    Sort,
    ToSorted,
}

impl TypedMethod {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Fill => "fill",
            Self::CopyWithin => "copyWithin",
            Self::Slice => "slice",
            Self::Subarray => "subarray",
            Self::At => "at",
            Self::Includes => "includes",
            Self::IndexOf => "indexOf",
            Self::LastIndexOf => "lastIndexOf",
            Self::Reverse => "reverse",
            Self::ToReversed => "toReversed",
            Self::With => "with",
            Self::Sort => "sort",
            Self::ToSorted => "toSorted",
        }
    }
}

/// `ToIntegerOrInfinity` of a value that needs no user code.
fn integer_or_infinity(value: &R) -> Result<f64, Error> {
    let number = element_number(value)?;
    Ok(if number.is_nan() { 0.0 } else { number.trunc() })
}

/// An integer argument as the signed index `crate::typed_methods` takes. The
/// infinities saturate, which clamps the same way.
fn index_argument(value: &R) -> Result<i64, Error> {
    Ok(integer_or_infinity(value)? as i64)
}

/// A value to store in `view`: a Number converted for a numeric view, a BigInt wrapped to
/// 64 bits for a BigInt view.
fn element_value_of(view: &TypedArray, value: &R) -> Result<ElementValue, Error> {
    if view.element_type().is_bigint() {
        element_bigint(view.element_type(), value)
    } else {
        element_number(value).map(ElementValue::Number)
    }
}

/// What a search compares the elements of a view with.
#[derive(Clone, Copy)]
enum Target {
    /// A BigInt the element type can hold.
    Element(ElementValue),
    /// A Number, which is equal to an element of a numeric view that has its value.
    Number(f64),
}

impl Target {
    /// What a search for `value` can find in `view`. Nothing is strictly equal to an element
    /// but a value of its own kind: a BigInt in a BigInt view, a Number in a numeric view. A
    /// value the element type cannot hold, such as 1.5 for an integer view or a BigInt
    /// past 64 bits, matches nothing, and neither does a string, a boolean or `undefined`.
    fn of(view: &TypedArray, value: &R) -> Option<Self> {
        if let R::BigInt(big) = value {
            return match view.element_type() {
                ElementType::BigInt64 => big.to_i64().map(ElementValue::BigInt64),
                ElementType::BigUint64 => big.to_u64().map(ElementValue::BigUint64),
                _ => None,
            }
            .map(Self::Element);
        }
        if view.element_type().is_bigint() {
            return None;
        }
        value.as_scalar()?.as_number().map(Self::Number)
    }

    /// Whether the element at `index` is the target. `includes` uses SameValueZero, which
    /// finds a NaN; `indexOf` and `lastIndexOf` use strict equality, which does not. A signed
    /// zero is equal to either zero in both.
    fn is_at(self, view: &TypedArray, index: usize, same_value_zero: bool) -> bool {
        match (self, view.get(index as u64)) {
            (Self::Element(target), Some(element)) => element == target,
            (Self::Number(target), Some(ElementValue::Number(element))) => {
                element == target || (same_value_zero && element.is_nan() && target.is_nan())
            }
            _ => false,
        }
    }
}

/// An omitted-or-undefined `end` argument is `None`.
fn end_argument(value: Option<&R>) -> Result<Option<i64>, Error> {
    match value {
        Some(value) if !value.as_scalar().is_some_and(Word::is_undefined) => {
            index_argument(value).map(Some)
        }
        _ => Ok(None),
    }
}

/// `argumentClampedIndexFromStartOrEnd` for an index already made an integer.
fn clamp(index: i64, length: usize) -> usize {
    if index < 0 {
        usize::try_from(i128::from(index) + length as i128).unwrap_or(0)
    } else {
        usize::try_from(index).unwrap_or(usize::MAX).min(length)
    }
}

impl Runtime<'_> {
    /// Runs `method` on the typed array `receiver`; `args` follow the receiver.
    pub(crate) fn typed_array_method(
        &self,
        method: TypedMethod,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        let arg = |index: usize| args.get(index).unwrap_or(&UNDEFINED);
        match method {
            TypedMethod::Set => {
                self.typed_set(&view, args, site)?;
                Ok(UNDEFINED)
            }
            TypedMethod::Fill => {
                self.validate_view(&view, site)?;
                let value = element_value_of(&view, arg(0))?;
                let start = index_argument(arg(1))?;
                let end = end_argument(args.get(2))?;
                view.fill(value, start, end)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(R::Object(receiver.clone()))
            }
            TypedMethod::CopyWithin => {
                self.validate_view(&view, site)?;
                let target = index_argument(arg(0))?;
                let start = index_argument(arg(1))?;
                let end = end_argument(args.get(2))?;
                view.copy_within(target, start, end)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(R::Object(receiver.clone()))
            }
            TypedMethod::Slice => {
                self.validate_view(&view, site)?;
                let start = index_argument(arg(0))?;
                let end = end_argument(args.get(1))?;
                self.typed_slice(&view, start, end, site)
            }
            TypedMethod::Subarray => {
                // Unlike the others, subarray validates nothing before its arguments.
                let start = index_argument(arg(0))?;
                let end = end_argument(args.get(1))?;
                let part = view
                    .subarray(start, end)
                    .map_err(|error| self.buffer_error(error, site))?;
                let R::Object(buffer) = self.realm().buffer_object_of(receiver.0.id)? else {
                    return Err(Error::Heap);
                };
                self.realm().new_view_object(&buffer, part)
            }
            TypedMethod::At => self.typed_at(&view, arg(0), site),
            TypedMethod::Includes | TypedMethod::IndexOf | TypedMethod::LastIndexOf => {
                self.typed_search(method, &view, args, site)
            }
            TypedMethod::Reverse => {
                self.validate_view(&view, site)?;
                view.reverse()
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(R::Object(receiver.clone()))
            }
            TypedMethod::ToReversed => {
                self.validate_view(&view, site)?;
                let (result, copy) = self.typed_copy(&view, site)?;
                copy.reverse()
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(result)
            }
            TypedMethod::With => self.typed_with(&view, arg(0), arg(1), site),
            TypedMethod::Sort | TypedMethod::ToSorted => {
                self.typed_sort(method, receiver, &view, arg(0), site)
            }
        }
    }

    /// `at`: the element at a relative index, or `undefined` past either end.
    fn typed_at(&self, view: &TypedArray, index: &R, site: Site<'_>) -> Result<R, Error> {
        self.validate_view(view, site)?;
        let length = view.length();
        let relative = integer_or_infinity(index)?;
        let absolute = if relative < 0.0 {
            relative + length as f64
        } else {
            relative
        };
        if absolute < 0.0 || absolute >= length as f64 {
            return Ok(UNDEFINED);
        }
        Ok(element_value(view, absolute as u64))
    }

    /// `includes`, `indexOf` and `lastIndexOf`: equality against the elements. An
    /// empty view answers before its `fromIndex` is converted, as JavaScriptCore does.
    fn typed_search(
        &self,
        method: TypedMethod,
        view: &TypedArray,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.validate_view(view, site)?;
        let length = view.length();
        let missing = match method {
            TypedMethod::Includes => Word::from_bool(false).into(),
            _ => Word::from_number_purified(-1.0).into(),
        };
        if length == 0 {
            return Ok(missing);
        }
        let from = match method {
            TypedMethod::LastIndexOf => match args.get(1) {
                Some(from) => {
                    let from = integer_or_infinity(from)?;
                    let from = if from < 0.0 {
                        from + length as f64
                    } else {
                        from
                    };
                    if from < 0.0 {
                        return Ok(missing);
                    }
                    (from.min((length - 1) as f64)) as usize
                }
                None => length - 1,
            },
            _ => clamp(index_argument(args.get(1).unwrap_or(&UNDEFINED))?, length),
        };
        let Some(target) = Target::of(view, args.first().unwrap_or(&UNDEFINED)) else {
            return Ok(missing);
        };
        let zero = method == TypedMethod::Includes;
        let found = if method == TypedMethod::LastIndexOf {
            (0..=from).rev().find(|&at| target.is_at(view, at, zero))
        } else {
            (from..length).find(|&at| target.is_at(view, at, zero))
        };
        Ok(match (method, found) {
            (TypedMethod::Includes, found) => Word::from_bool(found.is_some()).into(),
            (_, Some(at)) => number(at),
            (_, None) => missing,
        })
    }

    /// `validateTypedArray`: a view over a buffer that no longer holds it is refused.
    pub(super) fn validate_view(&self, view: &TypedArray, site: Site<'_>) -> Result<(), Error> {
        if view.is_out_of_bounds() {
            let error = buffers::TypeError::Detached;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        Ok(())
    }

    /// `sort` and `toSorted`. The comparator is checked before the view is, so a bad one
    /// wins over a detached view. Only the default order runs here: a function comparator
    /// would call user code from inside the sort, which the loop in `sorting` does instead.
    fn typed_sort(
        &self,
        method: TypedMethod,
        receiver: &ObjectRef,
        view: &TypedArray,
        comparator: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let callable = matches!(comparator, R::Object(object) if object.is_callback());
        if !callable && !matches!(comparator, R::Scalar(word) if *word == Word::UNDEFINED) {
            let message = format!(
                "TypedArray.prototype.{} requires the comparator argument to be a function or undefined",
                method.name()
            );
            return Err(self.throw_type_error(&message, site));
        }
        self.validate_view(view, site)?;
        if callable {
            return Err(self.unsupported(site));
        }
        if method == TypedMethod::Sort {
            view.sort()
                .map_err(|error| self.buffer_error(error, site))?;
            return Ok(R::Object(receiver.clone()));
        }
        let (result, copy) = self.typed_copy(view, site)?;
        copy.sort()
            .map_err(|error| self.buffer_error(error, site))?;
        Ok(result)
    }

    /// `with`: a copy of the view with one element replaced. Unlike its neighbours it
    /// validates the view by its length alone, converts the index and then the value, and only
    /// then checks that the index is an integer inside the view, so a bad value wins over an
    /// index that is out of range.
    fn typed_with(
        &self,
        view: &TypedArray,
        index: &R,
        value: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.validate_view(view, site)?;
        let length = view.length();
        let relative = integer_or_infinity(index)?;
        let actual = if relative < 0.0 {
            relative + length as f64
        } else {
            relative
        };
        let element = element_value_of(view, value)?;
        if !actual.is_finite() {
            let message = "index should be integer";
            return Err(self.throw_range_error(message, site));
        }
        if actual < 0.0 || actual >= length as f64 {
            return Err(self.throw_range_error("index is out of range", site));
        }
        let (result, copy) = self.typed_copy(view, site)?;
        copy.set(actual as u64, element)
            .map_err(|error| self.buffer_error(error, site))?;
        Ok(result)
    }

    /// The commit half of `with` once its index and replacement have been
    /// converted. `validateIntegerIndex` runs against the live length, then the
    /// result copies the original length and fills any shrunk tail as the
    /// native method does.
    pub(super) fn typed_with_commit(
        &self,
        view: &TypedArray,
        index: f64,
        value: &R,
        initial_length: usize,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !index.is_finite() {
            return Err(self.throw_range_error("index should be integer", site));
        }
        let live = view.length();
        if live == 0 || index < 0.0 || index >= live as f64 {
            return Err(self.throw_range_error("index is out of range", site));
        }
        if initial_length > live && view.element_type().is_bigint() {
            return Err(self.throw_type_error("Cannot convert undefined to BigInt", site));
        }
        let byte_count = initial_length
            .checked_mul(view.element_type().size())
            .ok_or_else(|| self.throw_range_error("Length out of range of buffer", site))?;
        let reserved = self.allocate(byte_count as u64, site)?;
        let copy = view.with_copy(initial_length).map_err(|error| {
            self.realm().unreserve(reserved);
            self.buffer_error(error, site)
        })?;
        let element = element_value_of(&copy, value).inspect_err(|_| {
            self.realm().unreserve(reserved);
        })?;
        let replace = index as usize;
        copy.set(replace as u64, element).map_err(|error| {
            self.realm().unreserve(reserved);
            self.buffer_error(error, site)
        })?;
        let buffer = self.realm().new_buffer_object(copy.buffer(), reserved)?;
        self.realm().new_view_object(&buffer, copy)
    }

    /// `slice` of the whole view: a copy over a buffer of its own, reserved like any other buffer.
    pub(super) fn typed_copy(
        &self,
        view: &TypedArray,
        site: Site<'_>,
    ) -> Result<(R, TypedArray), Error> {
        let result = self.typed_slice(view, 0, None, site)?;
        let R::Object(object) = &result else {
            return Err(Error::Heap);
        };
        let Some(Slot::View(copy)) = object.typed_slot() else {
            return Err(Error::Heap);
        };
        Ok((result, copy))
    }

    /// `slice`: a copy over a buffer of its own, reserved like any other buffer.
    fn typed_slice(
        &self,
        view: &TypedArray,
        start: i64,
        end: Option<i64>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let length = view.length();
        let begin = clamp(start, length);
        let stop = end.map_or(length, |end| clamp(end, length)).max(begin);
        let bytes = ((stop - begin) * view.element_type().size()) as u64;
        let reserved = self.allocate(bytes, site)?;
        let copy = view.slice(start, end).map_err(|error| {
            self.realm().unreserve(reserved);
            self.buffer_error(error, site)
        })?;
        let buffer = self.realm().new_buffer_object(copy.buffer(), reserved)?;
        self.realm().new_view_object(&buffer, copy)
    }

    /// `set(source, offset)`: the typed array and array-like forms.
    fn typed_set(&self, view: &TypedArray, args: &[R], site: Site<'_>) -> Result<(), Error> {
        if args.is_empty() {
            return Err(self.throw_type_error("Expected at least one argument", site));
        }
        let mut offset = 0.0;
        if let Some(argument) = args.get(1) {
            offset = integer_or_infinity(argument)?;
            if offset < 0.0 {
                let error = buffers::RangeError::OffsetNegative;
                return Err(self.throw_range_error(&error.to_string(), site));
            }
        }
        self.validate_view(view, site)?;
        let offset = offset as i64;
        match &args[0] {
            R::Object(source) => match source.typed_slot() {
                Some(Slot::View(from)) => {
                    self.validate_view(&from, site)?;
                    view.set_from_typed_array(&from, offset)
                        .map_err(|error| self.buffer_error(error, site))
                }
                _ => {
                    let length = list_length(source)?;
                    self.store_list(view, offset, length, site, |index| list_item(source, index))
                }
            },
            // Each character of the text is an item, which a BigInt view converts as a
            // string and the other views as a number.
            text if text.is_string_like() => {
                let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                let bigint = view.element_type().is_bigint();
                let character = |index: u64| -> Result<R, Error> {
                    let unit = units[index as usize];
                    Ok(if bigint {
                        R::String(vec![unit].into())
                    } else {
                        Word::from_number_purified(crate::number::to_number(&[unit])).into()
                    })
                };
                self.store_list(view, offset, units.len() as u64, site, character)
            }
            scalar
                if scalar
                    .as_scalar()
                    .is_some_and(|w| w.is_null() || w.is_undefined()) =>
            {
                let what = if scalar.as_scalar().is_some_and(Word::is_null) {
                    "null"
                } else {
                    "undefined"
                };
                let call = String::from_utf16_lossy(site.text);
                Err(self.throw_type_error(
                    &format!("{what} is not an object (evaluating '{call}')"),
                    site,
                ))
            }
            // A number, boolean or symbol has no length: nothing to store.
            _ => self.store_list(view, offset, 0, site, |_| Ok(UNDEFINED)),
        }
    }

    /// Stores `length` converted items at `offset`, after the range check.
    fn store_list(
        &self,
        view: &TypedArray,
        offset: i64,
        length: u64,
        site: Site<'_>,
        mut item: impl FnMut(u64) -> Result<R, Error>,
    ) -> Result<(), Error> {
        let fits = u64::try_from(offset)
            .ok()
            .and_then(|offset| offset.checked_add(length))
            .is_some_and(|end| end <= view.length() as u64);
        if !fits {
            let error = buffers::RangeError::SetOutOfBounds;
            return Err(self.throw_range_error(&error.to_string(), site));
        }
        for index in 0..length {
            let value = element_value_of(view, &item(index)?)?;
            // A conversion cannot shrink the buffer here, so the index stays valid.
            view.set(offset as u64 + index, value)
                .map_err(|error| self.buffer_error(error, site))?;
        }
        Ok(())
    }
}
