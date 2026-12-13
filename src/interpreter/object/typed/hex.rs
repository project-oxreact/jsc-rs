// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the argument checks and order of operations of the
// Uint8Array hex methods from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewConstructor.cpp
//     uint8ArrayConstructorFromHex
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototype.cpp
//     uint8ArrayPrototypeSetFromHex
//     uint8ArrayPrototypeToHex
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those files are covered by the following notice:
//
/*
 * Copyright (C) 2024 Devin Rousso <webkit@devinrousso.com>. All rights reserved.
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
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

//! `Uint8Array.fromHex`, `Uint8Array.prototype.setFromHex` and
//! `Uint8Array.prototype.toHex` as script calls.
//!
//! The byte-level codecs are in [`crate::buffers::hex`]. This file checks the
//! arguments the way JavaScriptCore does, in its order: the receiver must be
//! a `Uint8Array` whose buffer is not detached, the string argument must be a
//! primitive string of even length, and only then does decoding start. Every
//! failure throws the pinned error, so no path panics or allocates without a
//! bound: the result array reserves through the realm's buffer budget, and
//! the `{read, written}` result of `setFromHex` is a fresh plain object.
//!
//! Conversions here run no user code. A string argument longer than the host
//! flattening limit is a limit, not a decode, as everywhere else.

use super::*;
use crate::buffers::{ArrayBuffer, ElementType, HexError, TypedArray};
use crate::interpreter::HOST_STRING_LIMIT;

/// A `Uint8Array`-only prototype method with a native implementation here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HexMethod {
    /// `Uint8Array.prototype.setFromHex(string)`.
    SetFromHex,
    /// `Uint8Array.prototype.toHex()`.
    ToHex,
}

impl HexMethod {
    /// The name the pinned error messages quote.
    const fn context(self) -> &'static str {
        match self {
            Self::SetFromHex => "Uint8Array.prototype.setFromHex",
            Self::ToHex => "Uint8Array.prototype.toHex",
        }
    }
}

/// The primitive string argument of a hex call, or the pinned `TypeError`.
fn string_argument<'v>(
    value: &'v R,
    context: &str,
    runtime: &Runtime<'_>,
    site: Site<'_>,
) -> Result<&'v R, Error> {
    if value.is_string_like() {
        Ok(value)
    } else {
        Err(runtime.throw_type_error(&HexError::RequiresString.message(context), site))
    }
}

impl Runtime<'_> {
    /// `Uint8Array.fromHex(string)`: a fresh `Uint8Array` of
    /// `string.length / 2` zeroed bytes, decoded in place.
    ///
    /// The string check and the even-length check run before any allocation,
    /// as in the pinned constructor; the array's storage reserves through the
    /// realm's buffer budget like any other buffer.
    pub(crate) fn uint8_from_hex(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        const CONTEXT: &str = "Uint8Array.fromHex";
        let argument = string_argument(args.first().unwrap_or(&UNDEFINED), CONTEXT, self, site)?;
        let length = argument.string_len().expect("string-like");
        if length % 2 != 0 {
            return Err(self.throw_error(
                "SyntaxError",
                &HexError::OddLength.message(CONTEXT),
                site,
            ));
        }
        let units = argument.try_string_units(HOST_STRING_LIMIT)?;
        let count = units.len() / 2;
        let reserved = self.allocate(count as u64, site)?;
        let buffer = ArrayBuffer::new(reserved);
        let view =
            TypedArray::new(&buffer, ElementType::Uint8, 0, Some(reserved)).map_err(|error| {
                self.realm().unreserve(reserved);
                self.buffer_error(error, site)
            })?;
        if let Err(error) = view.set_from_hex(&units) {
            self.realm().unreserve(reserved);
            // The pinned constructor's invalid-character message names the
            // prototype method, not `Uint8Array.fromHex`.
            let context = match error {
                HexError::InvalidCharacter => "Uint8Array.prototype.fromHex",
                _ => CONTEXT,
            };
            return Err(self.throw_error(error.name(), &error.message(context), site));
        }
        let object = self.realm().new_buffer_object(buffer, reserved)?;
        self.realm().new_view_object(&object, view)
    }

    /// `Uint8Array.prototype.setFromHex(string)` and `toHex()` on a `Uint8Array`
    /// `receiver`; `args` follow the receiver.
    pub(crate) fn uint8_hex_method(
        &self,
        method: HexMethod,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        let context = method.context();
        match method {
            HexMethod::ToHex => {
                let encoded = view
                    .to_hex()
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(R::String(encoded.into()))
            }
            HexMethod::SetFromHex => {
                // The pinned order: the out-of-bounds check, then the string
                // check, then the even-length check, then decoding.
                if view.is_out_of_bounds() {
                    return Err(
                        self.throw_type_error(&HexError::OutOfBounds.message(context), site)
                    );
                }
                let argument =
                    string_argument(args.first().unwrap_or(&UNDEFINED), context, self, site)?;
                let length = argument.string_len().expect("string-like");
                if length % 2 != 0 {
                    return Err(self.throw_error(
                        "SyntaxError",
                        &HexError::OddLength.message(context),
                        site,
                    ));
                }
                let units = argument.try_string_units(HOST_STRING_LIMIT)?;
                let (read, written) = view.set_from_hex(&units).map_err(|error| {
                    self.throw_error(error.name(), &error.message(context), site)
                })?;
                let result = self.realm().create(None)?;
                let R::Object(object) = &result else {
                    return Err(Error::Heap);
                };
                object.put("read".into(), number(read), true, false)?;
                object.put("written".into(), number(written), true, false)?;
                Ok(result)
            }
        }
    }
}
