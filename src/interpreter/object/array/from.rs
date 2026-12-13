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

//! Validation and allocation limits for the bytecode in compiler/array_from.rs.

use super::collection_iterators::ARRAY_FROM_ITERATOR;
use super::*;

const MAX_FROM_ELEMENTS: u32 = 1 << 20;

impl Runtime<'_> {
    pub(crate) fn array_from_iterator_error(&self, site: Site<'_>) -> Error {
        self.throw_type_error(ARRAY_FROM_ITERATOR, site)
    }

    pub(crate) fn array_from_prepare(
        &self,
        items: &R,
        map_fn: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !is_undefined(map_fn) && !matches!(map_fn,R::Object(f) if f.is_callable()?) {
            return Err(self.throw_type_error(
                "Array.from requires that the second argument, when provided, be a function",
                site,
            ));
        }
        if items.as_scalar().is_some_and(Word::is_undefined_or_null) {
            return Err(self.throw_type_error(
                "Array.from requires an array-like object - not null or undefined",
                site,
            ));
        }
        Ok(Word::UNDEFINED.into())
    }

    pub(crate) fn array_from_length(&self, length: &R) -> Result<R, Error> {
        let length = length.try_to_number()?.trunc().max(0.);
        if length > f64::from(MAX_FROM_ELEMENTS) {
            return Err(Error::StringLimit);
        }
        Ok(Word::from_u32(length as u32).into())
    }

    // Check the actual intrinsic cursor, never the original source. A
    // replacement iterator over a sparse array may yield just one value.
    pub(crate) fn array_from_limit(&self, iterator: &R, mode: &R, index: &R) -> Result<R, Error> {
        let count = index
            .as_scalar()
            .and_then(Word::get_u32)
            .ok_or(Error::Property)?;
        if count >= MAX_FROM_ELEMENTS {
            return Err(Error::StringLimit);
        }
        if mode.as_scalar().is_some_and(Word::is_boolean)
            && let R::Object(it) = iterator
            && let Some((_, Some(id), next)) = self
                .realm()
                .space
                .array_iterator_state(it.identity())
                .map_err(|_| Error::Heap)?
        {
            let target = self.realm().load(id)?;
            let object = target.object()?;
            let length = if let Some(view) = object.typed_array_view() {
                view.length() as u64
            } else {
                u64::from(object.array_length()?)
            };
            if length.saturating_sub(u64::from(next)) + u64::from(count) + 1
                > u64::from(MAX_FROM_ELEMENTS)
            {
                return Err(Error::StringLimit);
            }
        }
        Ok(Word::UNDEFINED.into())
    }
}
