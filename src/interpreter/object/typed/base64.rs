// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the argument checks and order of operations of
// `Uint8Array.prototype.toBase64`, `setFromBase64` and `Uint8Array.fromBase64` from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototype.cpp
//     uint8ArrayPrototypeToBase64 and uint8ArrayPrototypeSetFromBase64
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewConstructor.cpp
//     uint8ArrayConstructorFromBase64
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

//! Base64 encoding and decoding on JavaScript `Uint8Array` values.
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
//! Calls from script read an options object in bytecode, so its getters run.
//! A host call without that frame refuses a getter as `Unsupported`.

use super::*;
use crate::buffers::{
    ArrayBuffer, Base64DecodeOptions, Base64EncodeOptions, ElementType, LastChunkHandling,
    TypedArray,
};
use crate::interpreter::{HOST_STRING_LIMIT, Uint8Function, Uint8Step};
use crate::objects::ObjError;

/// The pinned context of every `toBase64` error message.
const CONTEXT: &str = "Uint8Array.prototype.toBase64";

/// The pinned context of every `fromBase64` error message.
const FROM_CONTEXT: &str = "Uint8Array.fromBase64";

/// The pinned detached-or-out-of-bounds message, shared with the other view
/// methods.
const OUT_OF_BOUNDS: &str =
    "Underlying ArrayBuffer has been detached from the view or out-of-bounds";

/// The pinned `lastChunkHandling` message for `context`.
fn lch_message(context: &str) -> String {
    format!(
        "{context} requires that lastChunkHandling be \"loose\", \"strict\", or \"stop-before-partial\""
    )
}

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
        options.url = self.base64_alphabet(&alphabet, CONTEXT, site)?;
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

    /// `Uint8Array.fromBase64(string, options)`: a fresh `Uint8Array` of the
    /// decoded bytes.
    ///
    /// The pinned order: the string check, then the options object, its
    /// `alphabet`, and its `lastChunkHandling`, all before any decoding. The
    /// result's storage reserves through the realm's buffer budget like any
    /// other buffer.
    pub(crate) fn uint8_from_base64(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let argument = args.first().unwrap_or(&UNDEFINED);
        if !argument.is_string_like() {
            return Err(self.throw_type_error(&format!("{FROM_CONTEXT} requires a string"), site));
        }
        let options =
            self.base64_decode_options(args.get(1).unwrap_or(&UNDEFINED), FROM_CONTEXT, site)?;
        let units = argument.try_string_units(HOST_STRING_LIMIT)?;
        let decoded = crate::buffers::base64_decode(&units, options).map_err(|_| {
            self.throw_error(
                "SyntaxError",
                &format!("{FROM_CONTEXT} requires a valid base64 string"),
                site,
            )
        })?;
        let count = decoded.len();
        let reserved = self.allocate(count as u64, site)?;
        let buffer = ArrayBuffer::new(reserved);
        let view =
            TypedArray::new(&buffer, ElementType::Uint8, 0, Some(reserved)).map_err(|error| {
                self.realm().unreserve(reserved);
                self.buffer_error(error, site)
            })?;
        let mut decoded = decoded;
        if !view.write_view_bytes(0, &mut decoded) {
            self.realm().unreserve(reserved);
            return Err(self.unsupported(site));
        }
        let object = self.realm().new_buffer_object(buffer, reserved)?;
        self.realm().new_view_object(&object, view)
    }

    /// Reads the `alphabet` and `lastChunkHandling` of a base64-decoding
    /// options argument, in the pinned order and with the pinned errors.
    /// `context` is `Uint8Array.fromBase64` or
    /// `Uint8Array.prototype.setFromBase64`.
    fn base64_decode_options(
        &self,
        value: &R,
        context: &str,
        site: Site<'_>,
    ) -> Result<Base64DecodeOptions, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(Base64DecodeOptions::default());
        }
        let R::Object(object) = value else {
            return Err(self.throw_type_error(
                &format!("{context} requires that options be an object"),
                site,
            ));
        };
        let mut options = Base64DecodeOptions::default();
        let alphabet = self.intrinsic_option(object, "alphabet", site)?;
        options.url = self.base64_alphabet(&alphabet, context, site)?;
        let handling = self.intrinsic_option(object, "lastChunkHandling", site)?;
        if let Some(handling) = self.base64_chunk_handling(&handling, context, site)? {
            options.last_chunk_handling = handling;
        }
        Ok(options)
    }

    /// `Uint8Array.prototype.setFromBase64(string, options)` on a `Uint8Array`
    /// `receiver`; `args` follow the receiver.
    ///
    /// The pinned order: the receiver check, the string check, then the
    /// options object, its `alphabet`, and its `lastChunkHandling`, all before
    /// the detached-or-out-of-bounds check and any decoding. Decoding writes
    /// into the receiver's existing bytes, bounded by the current view length,
    /// and the result is a fresh `{read, written}` object.
    pub(crate) fn uint8_set_from_base64(
        &self,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        const CONTEXT: &str = "Uint8Array.prototype.setFromBase64";
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        let argument = args.first().unwrap_or(&UNDEFINED);
        if !argument.is_string_like() {
            return Err(self.throw_type_error(&format!("{CONTEXT} requires a string"), site));
        }
        let options =
            self.base64_decode_options(args.get(1).unwrap_or(&UNDEFINED), CONTEXT, site)?;
        // The out-of-bounds check runs after the options are read.
        if view.is_out_of_bounds() {
            return Err(self.throw_type_error(OUT_OF_BOUNDS, site));
        }
        let units = argument.try_string_units(HOST_STRING_LIMIT)?;
        let outcome = view
            .set_from_base64(&units, options)
            .map_err(|error| self.buffer_error(error, site))?;
        if outcome.should_throw {
            return Err(self.throw_error(
                "SyntaxError",
                &format!("{CONTEXT} requires a valid base64 string"),
                site,
            ));
        }
        let result = self.realm().create(None)?;
        let R::Object(object) = &result else {
            return Err(Error::Heap);
        };
        object.put("read".into(), number(outcome.read), true, false)?;
        object.put("written".into(), number(outcome.written), true, false)?;
        Ok(result)
    }

    /// Whether `alphabet` selects base64url, or the pinned `TypeError`.
    fn base64_alphabet(&self, value: &R, context: &str, site: Site<'_>) -> Result<bool, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(false);
        }
        match value.as_utf16().map(String::from_utf16_lossy).as_deref() {
            Some("base64") => Ok(false),
            Some("base64url") => Ok(true),
            _ => Err(self.throw_type_error(
                &format!("{context} requires that alphabet be \"base64\" or \"base64url\""),
                site,
            )),
        }
    }

    fn base64_chunk_handling(
        &self,
        value: &R,
        context: &str,
        site: Site<'_>,
    ) -> Result<Option<LastChunkHandling>, Error> {
        if value.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(None);
        }
        Ok(Some(
            match value.as_utf16().map(String::from_utf16_lossy).as_deref() {
                Some("strict") => LastChunkHandling::Strict,
                Some("stop-before-partial") => LastChunkHandling::StopBeforePartial,
                Some("loose") => LastChunkHandling::Loose,
                _ => return Err(self.throw_type_error(&lch_message(context), site)),
            },
        ))
    }

    /// The bytecode steps that read an options object, so that its getters
    /// run in the pinned order between the other checks. The values they
    /// return are packed into a plain record for the body to read.
    pub(crate) fn uint8_option_step(
        &self,
        function: Uint8Function,
        step: Uint8Step,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let encode = function == Uint8Function::ToBase64;
        let context = match function {
            Uint8Function::ToBase64 => CONTEXT,
            Uint8Function::FromBase64 => FROM_CONTEXT,
            _ => "Uint8Array.prototype.setFromBase64",
        };
        let argument = |index| args.get(index).unwrap_or(&UNDEFINED);
        match step {
            // The checks that precede the first `Get`; the answer is whether
            // there is an options object to read.
            Uint8Step::Check => {
                if function != Uint8Function::FromBase64
                    && !matches!(argument(0), R::Object(view) if view.is_uint8_array())
                {
                    let message = format!("{context} requires that |this| be a Uint8Array");
                    return Err(self.throw_type_error(&message, site));
                }
                if !encode && !argument(1).is_string_like() {
                    return Err(
                        self.throw_type_error(&format!("{context} requires a string"), site)
                    );
                }
                let options = argument(if encode { 1 } else { 2 });
                if options.as_scalar().is_some_and(Word::is_undefined) {
                    return Ok(Word::FALSE.into());
                }
                if !matches!(options, R::Object(_)) {
                    let message = format!("{context} requires that options be an object");
                    return Err(self.throw_type_error(&message, site));
                }
                Ok(Word::TRUE.into())
            }
            Uint8Step::Alphabet => {
                self.base64_alphabet(argument(0), context, site)?;
                Ok(argument(0).clone())
            }
            Uint8Step::Second if encode => Ok(Word::from_bool(argument(0).truthy()).into()),
            Uint8Step::Second => {
                self.base64_chunk_handling(argument(0), context, site)?;
                Ok(argument(0).clone())
            }
            Uint8Step::Pack => {
                let record = self.realm().create(None)?;
                let R::Object(object) = &record else {
                    return Err(Error::Heap);
                };
                let second = if encode {
                    "omitPadding"
                } else {
                    "lastChunkHandling"
                };
                object.put("alphabet".into(), argument(0).clone(), true, true)?;
                object.put(second.into(), argument(1).clone(), true, true)?;
                Ok(record)
            }
        }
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
