// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the argument checks and order of operations of
// `Uint8Array.prototype.toBase64` from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototype.cpp
//     uint8ArrayPrototypeToBase64
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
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

//! `Uint8Array.prototype.toBase64(options)` as a script call.
//!
//! The byte-level encoder is in [`crate::buffers::base64`]. This file reads
//! the options the way JavaScriptCore does, in its order: the receiver must be
//! a `Uint8Array`, an options argument other than `undefined` must be an object,
//! `alphabet` must be the primitive string `"base64"` or `"base64url"`, and
//! `omitPadding` is read by truthiness. Only after all of that does the
//! detached-or-out-of-bounds check run, exactly as in the pinned source. Every
//! failure throws the pinned `TypeError` message, and the result string's
//! length is bounded by the pinned encoder input maximum, so no path panics
//! or allocates without a bound.
//!
//! Conversions here run no user code: a getter, a `valueOf` on `omitPadding`
//! or a non-primitive `alphabet` that would need script is refused as
//! `Unsupported`, as everywhere else in this engine.

use super::*;
use crate::buffers::Base64EncodeOptions;
use crate::objects::ObjError;

/// The pinned context of every `toBase64` error message.
const CONTEXT: &str = "Uint8Array.prototype.toBase64";

/// The pinned detached-or-out-of-bounds message, shared with the other view
/// methods.
const OUT_OF_BOUNDS: &str =
    "Underlying ArrayBuffer has been detached from the view or out-of-bounds";

impl Runtime<'_> {
    /// `Uint8Array.prototype.toBase64(options)` on a `Uint8Array` `receiver`;
    /// `args` follow the receiver.
    pub(crate) fn uint8_to_base64(
        &self,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        let options = self.base64_options(args.first().unwrap_or(&UNDEFINED), site)?;
        // The pinned order: the options are read before the buffer check.
        if view.is_out_of_bounds() {
            return Err(self.throw_type_error(OUT_OF_BOUNDS, site));
        }
        let encoded = view
            .to_base64(options)
            .map_err(|error| self.buffer_error(error, site))?;
        Ok(R::String(encoded.into()))
    }

    /// Reads the `alphabet` and `omitPadding` of a `toBase64` options argument,
    /// in the pinned order and with the pinned errors.
    fn base64_options(&self, value: &R, site: Site<'_>) -> Result<Base64EncodeOptions, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(Base64EncodeOptions::default());
        }
        let R::Object(object) = value else {
            return Err(self.throw_type_error(
                &format!("{CONTEXT} requires that options be an object"),
                site,
            ));
        };
        let mut options = Base64EncodeOptions::default();
        let alphabet = self.intrinsic_option(object, "alphabet", site)?;
        if !alphabet.as_scalar().is_some_and(Word::is_undefined) {
            let Some(units) = alphabet.as_utf16() else {
                return Err(self.throw_type_error(
                    &format!("{CONTEXT} requires that alphabet be \"base64\" or \"base64url\""),
                    site,
                ));
            };
            if units == "base64url".encode_utf16().collect::<Vec<_>>() {
                options.url = true;
            } else if units != "base64".encode_utf16().collect::<Vec<_>>() {
                return Err(self.throw_type_error(
                    &format!("{CONTEXT} requires that alphabet be \"base64\" or \"base64url\""),
                    site,
                ));
            }
        }
        let omit_padding = self.intrinsic_option(object, "omitPadding", site)?;
        // ToBoolean of the value. An object whose conversion would run user
        // code is refused instead of reading a wrong truth value.
        if let R::Object(inner) = &omit_padding
            && inner.has_conversion_hook()?
        {
            return Err(self.unsupported(site));
        }
        if omit_padding.truthy() {
            options.omit_padding = true;
        }
        Ok(options)
    }

    /// `[[Get]]` of an options property that refuses a getter (which would
    /// run script) as `Unsupported`, as everywhere else: the pinned source
    /// reads the property through ordinary lookup, and a getter's body is
    /// script this engine cannot run from a host call.
    fn intrinsic_option(&self, object: &ObjectRef, name: &str, site: Site<'_>) -> Result<R, Error> {
        let key = PropertyKey::from(name);
        let id = object.0.id;
        let realm = self.realm.clone();
        let value = realm.space.get(id, &key, id).map_err(|error| match error {
            ObjError::ScriptAccessor { .. } => self.unsupported(site),
            _ => Error::Heap,
        })?;
        realm.load(value)
    }
}
