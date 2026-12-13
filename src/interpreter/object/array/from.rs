// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the `Array.from` array-like and string iteration algorithm
// from WebKit:
//
//   Source/JavaScriptCore/builtins/ArrayConstructor.js
//     from
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portion remains under the BSD 2-Clause license below. The BSD
// 3-Clause license above applies to the original jsc-rs work in this file; it
// does not replace or override the WebKit license terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/builtins/ArrayConstructor.js
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2015, 2016 Apple Inc. All rights reserved.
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

//! Bounded `Array.from` for strings, collections, iterators, arrays, numeric
//! typed arrays and plain array-like objects. The compiler emits the mapping
//! loop. Species constructors and custom iterators are outside this path.

use super::collection_iterators::ARRAY_FROM_ITERATOR;
use super::iteration::{ARRAY_VALUES, at_site};
use super::*;
use crate::interpreter::HOST_STRING_LIMIT;
use std::rc::Rc;

// The result is a dense array, so cap its length with the other bulk array
// operations. Longer inputs are rejected before allocating or reading any
// indexed property.
const MAX_FROM_ELEMENTS: u32 = 1 << 20;

impl Realm {
    /// `Array.from(items)`, without a map function.
    ///
    /// Strings yield one element per Unicode code point, preserving surrogate
    /// pairs. `Map` and `Set`, their iterators, array iterators and numeric
    /// typed arrays are drained through the intrinsic iterators. Arrays and
    /// other array-like objects are read with their own `length` and indexed
    /// `Get`, so holes and inherited values behave like the intrinsic array
    /// iteration path. The returned array is ordinary and fresh; species
    /// constructors are not consulted.
    pub(crate) fn array_from(self: &Rc<Self>, args: &[R], site: Site<'_>) -> Result<R, Error> {
        if !is_undefined(argument(args, 1)) {
            return Err(unsupported(site));
        }

        let items = argument(args, 0);
        if matches!(items, R::Scalar(word) if word.is_undefined_or_null()) {
            return Err(type_error(
                self,
                "Array.from requires an array-like object - not null or undefined",
                site.offset,
            ));
        }

        match items {
            R::String(_) | R::Rope(_) => self.array_from_string(items),
            R::Object(object) => {
                if let Some(items) = self
                    .drain_collection(object)
                    .map_err(|error| at_site(error, site))?
                {
                    return self.array_from_items(items);
                }
                if object.is_array()? {
                    // A missing method reads the array as an array-like by
                    // index. A replacement function is unsupported.
                    self.iterates_intrinsically(
                        object.identity(),
                        ARRAY_VALUES,
                        false,
                        Some(ARRAY_FROM_ITERATOR),
                    )
                    .map_err(|error| at_site(error, site))?;
                }
                let length = if object.is_array()? {
                    object.array_length()?
                } else {
                    array_like_length(object)?
                };
                self.array_from_indices(object, length)
            }
            // A number, boolean or BigInt has no own indexed properties or length.
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => self.create_dense_array(0),
            // Compiler-only regexp metadata is not a script-visible value.
            R::RegExp { .. } => Err(unsupported(site)),
        }
    }

    /// Classify and validate the callback form of `Array.from`.
    ///
    /// Return the fixed length for array-like inputs and undefined for
    /// iterables. Opening the iterator must follow callback validation.
    pub(crate) fn array_from_prepare(
        self: &Rc<Self>,
        items: &R,
        map_fn: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let generator = matches!(items,R::Object(object) if object.generator_iterable()?);
        if !(matches!(map_fn, R::Object(object) if object.is_callback())
            || generator && map_fn.as_scalar().is_some_and(Word::is_undefined))
        {
            return Err(type_error(
                self,
                "Array.from requires that the second argument, when provided, be a function",
                site.offset,
            ));
        }
        if matches!(items, R::Scalar(word) if word.is_undefined_or_null()) {
            return Err(type_error(
                self,
                "Array.from requires an array-like object - not null or undefined",
                site.offset,
            ));
        }

        let length = match items {
            _ if generator => Word::UNDEFINED,
            R::String(_) | R::Rope(_) => Word::UNDEFINED,
            R::Object(object) if object.is_typed_array() => Word::UNDEFINED,
            R::Object(object) if object.is_callback() => {
                return Err(unsupported(site));
            }
            R::Object(object)
                if object.collection_kind().is_some()
                    || object.is_collection_iterator()
                    || object.is_array_iterator()
                    || object.is_regexp_string_iterator()
                    || object.is_arguments()
                    || object.inherits_array_iterator()? =>
            {
                Word::UNDEFINED
            }
            R::Object(object) => Word::from_u32(array_like_length(object)?),
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => Word::from_i32(0),
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        Ok(length.into())
    }

    /// A mapping callback can extend its own source indefinitely. Bound the
    /// dense output even when the source has no length property.
    pub(crate) fn array_from_limit(&self, items: &R, index: &R) -> Result<R, Error> {
        if index
            .as_scalar()
            .and_then(Word::get_u32)
            .ok_or(Error::Property)?
            >= MAX_FROM_ELEMENTS
            || matches!(items, R::Object(object) if object.is_array()? && object.array_length()? > MAX_FROM_ELEMENTS)
        {
            return Err(Error::StringLimit);
        }
        Ok(Word::UNDEFINED.into())
    }

    fn array_from_string(self: &Rc<Self>, items: &R) -> Result<R, Error> {
        let units = items.try_string_units(HOST_STRING_LIMIT)?;
        let mut count = 0u32;
        let mut index = 0;
        while index < units.len() {
            index += code_point_len(&units, index);
            count += 1;
            if count > MAX_FROM_ELEMENTS {
                return Err(Error::StringLimit);
            }
        }

        let result = self.create_dense_array(count)?;
        let R::Object(result) = result else {
            unreachable!("array creation yields an object")
        };
        let mut index = 0;
        let mut offset = 0u32;
        while index < units.len() {
            let len = code_point_len(&units, index);
            result.array_put(offset, R::String(units[index..index + len].to_vec().into()))?;
            index += len;
            offset += 1;
        }
        Ok(R::Object(result))
    }

    fn array_from_items(self: &Rc<Self>, items: Vec<R>) -> Result<R, Error> {
        let length = u32::try_from(items.len()).map_err(|_| Error::StringLimit)?;
        let result = self.create_dense_array(length)?;
        let R::Object(object) = &result else {
            unreachable!("array creation yields an object")
        };
        for (index, item) in items.into_iter().enumerate() {
            object.array_put(index as u32, item)?;
        }
        Ok(result)
    }

    fn array_from_indices(self: &Rc<Self>, source: &ObjectRef, length: u32) -> Result<R, Error> {
        if length > MAX_FROM_ELEMENTS {
            return Err(Error::StringLimit);
        }
        let result = self.create_dense_array(length)?;
        let R::Object(result) = result else {
            unreachable!("array creation yields an object")
        };
        for index in 0..length {
            let value = source.array_get(index)?;
            result.array_put(index, value)?;
        }
        Ok(R::Object(result))
    }
}

fn code_point_len(units: &[u16], index: usize) -> usize {
    let unit = units[index];
    if (0xd800..=0xdbff).contains(&unit)
        && units
            .get(index + 1)
            .is_some_and(|low| (0xdc00..=0xdfff).contains(low))
    {
        2
    } else {
        1
    }
}

fn array_like_length(object: &ObjectRef) -> Result<u32, Error> {
    let key = "length".encode_utf16().collect::<Vec<_>>();
    let number = object.get(&key)?.try_to_number()?;
    // ToLength: NaN and negative values are zero, fractions truncate.
    let number = if number.is_nan() {
        0.0
    } else {
        number.trunc() + 0.0
    };
    if number <= 0.0 {
        return Ok(0);
    }
    if number > f64::from(MAX_FROM_ELEMENTS) {
        return Err(Error::StringLimit);
    }
    Ok(number as u32)
}

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

fn type_error(realm: &Rc<Realm>, message: &str, offset: usize) -> Error {
    match realm.exception("TypeError", R::text(message)) {
        Ok(value) => Error::Thrown { offset, value },
        Err(error) => error,
    }
}
