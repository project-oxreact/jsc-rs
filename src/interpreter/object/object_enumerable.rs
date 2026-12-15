// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The null check, the own string-key snapshot and the order of the per-key
// existence and enumerability checks below are adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ObjectConstructor.cpp
//     objectConstructorEntries
//     objectConstructorValues
//
// That file is covered by the BSD 2-Clause license below. The BSD 3-Clause
// license above applies to the original jsc-rs work in this file; it does not
// replace or override the WebKit license terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ObjectConstructor.cpp
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2009 Apple Inc. All rights reserved.
 * Copyright (C) 2016 Oleksandr Skachkov (gskachkov@gmail.com).
 * Copyright (C) 2015 Jordan Harband. All rights reserved.
 * Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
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

//! `Object.values` and `Object.entries`: the own string-key snapshot they loop
//! over. Symbols are excluded at snapshot time, while non-enumerable keys stay
//! in it so the per-key check can decide after earlier getters have run. The
//! value reads and result writes are emitted as ordinary bytecode by
//! `compiler/object_enumerable.rs`, which is what lets a script getter resume
//! in its own VM frame on the shared instruction budget. A live proxy supplies
//! the string keys of its `ownKeys` trap, rechecks each with
//! `getOwnPropertyDescriptor`, and reads values through `get`; a revoked proxy
//! throws from the next trap. Symbols are dropped before the per-key loop.
//!
//! # Limits
//!
//! The subject is not boxed into a wrapper object. A string contributes its
//! indexed code units, a number, boolean, bigint or symbol contributes nothing,
//! and a typed array contributes its virtual elements followed by any ordinary
//! own string properties. A `RegExp` metadata value is not a script value.

use super::*;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// Validate the subject and snapshot its own string keys in property order.
    /// Non-enumerable keys are included for the per-key recheck; symbols are
    /// not, since `EnumerableOwnProperties` only visits strings.
    pub(crate) fn object_enumerable_keys(
        &self,
        method: ObjectMethod,
        source: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if let R::Scalar(word) = source
            && word.is_undefined_or_null()
        {
            let message = match method {
                ObjectMethod::Values => {
                    "Object.values requires that input parameter not be null or undefined"
                }
                ObjectMethod::Entries => {
                    "Object.entries requires that input parameter not be null or undefined"
                }
                _ => unreachable!("only Object.values and Object.entries snapshot keys"),
            };
            return Err(self.throw_type_error(message, site));
        }
        let mut keys = Vec::new();
        match source {
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => {}
            R::String(text) => {
                for index in 0..text.len() {
                    keys.push(R::text(&index.to_string()));
                }
            }
            R::Rope(_) => {
                let units = source.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                for index in 0..units.len() {
                    keys.push(R::text(&index.to_string()));
                }
            }
            R::Object(object) => {
                // A typed array's indexed elements are virtual own properties.
                if method != ObjectMethod::Keys
                    && let Some(length) = object.typed_array_length()
                {
                    for index in 0..length {
                        keys.push(R::text(&index.to_string()));
                    }
                }
                let realm = self.realm();
                for key in realm.space.own_keys(object.0.id).map_err(|_| Error::Heap)? {
                    if let PropertyKey::String(units) = key {
                        keys.push(R::String(units.into()));
                    }
                }
            }
            R::RegExp { .. } => return Err(unsupported(site)),
        }
        self.array(keys)
    }
}

impl Runtime<'_> {
    /// The object whose keys `Object.keys(source)` lists.
    pub(crate) fn listed_keys_source(&self, source: &R) -> Result<R, Error> {
        match source.object() {
            Ok(object) => Ok(R::Object(object.embedding_keys_source()?)),
            Err(_) => Ok(source.clone()),
        }
    }

    /// A C class instance lists its class's names first. A static function
    /// which the class hides and a write has made ordinary takes its place
    /// among the object's own properties.
    pub(crate) fn class_key_order(&self, source: &R, keys: &R) -> Result<R, Error> {
        let Ok(object) = source.object() else {
            return Ok(keys.clone());
        };
        let target = object
            .embedding_class_target()
            .unwrap_or_else(|| object.clone());
        let realm = self.realm();
        let space = &realm.space;
        if target.is_proxy()
            || !space
                .has_class_functions(target.0.id)
                .map_err(|_| Error::Heap)?
        {
            return Ok(keys.clone());
        }
        let own = space.held_keys(target.0.id).map_err(|_| Error::Heap)?;
        let mut moved = Vec::new();
        for key in &own {
            if space
                .hidden_class_function(target.0.id, key)
                .map_err(|_| Error::Heap)?
                == Some(true)
            {
                moved.push(key.clone());
            }
        }
        if moved.is_empty() {
            return Ok(keys.clone());
        }
        let mut list = Vec::new();
        let array = keys.object()?;
        for index in 0..array.array_length()? {
            list.push(array.array_get(index)?.key()?);
        }
        moved.retain(|key| list.contains(key));
        list.retain(|key| !moved.contains(key));
        for key in moved {
            let after = own.iter().skip_while(|k| **k != key).skip(1);
            let mut at = list.len();
            for next in after {
                let ordinary = space
                    .hidden_class_function(target.0.id, next)
                    .map_err(|_| Error::Heap)?
                    .is_none();
                if ordinary && let Some(found) = list.iter().position(|k| k == next) {
                    at = found;
                    break;
                }
            }
            list.insert(at, key);
        }
        let list = list
            .into_iter()
            .map(|key| target.key_value(key))
            .collect::<Result<_, _>>()?;
        self.array(list)
    }

    /// What `Object.keys` and `for-in` do with `key` of a C class instance,
    /// without asking for its descriptor, which says that a class property is
    /// not enumerable and calls the class's callbacks: true reports it (an
    /// enumerable ordinary property, or a name only the class lists), undefined
    /// leaves it out. False asks for the descriptor as usual.
    pub(crate) fn class_listed_key(&self, source: &R, key: &R, forwarded: &R) -> Result<R, Error> {
        let Ok(object) = source.object() else {
            return Ok(Word::FALSE.into());
        };
        let key = key.key()?;
        let space = &self.realm().space;
        let walked = if forwarded.as_scalar().and_then(Word::as_bool) == Some(true) {
            object.embedding_for_in_source()?
        } else {
            None
        };
        let through_proxy = walked.is_some();
        let object = &walked.unwrap_or_else(|| object.clone());
        let proxied = object.embedding_class_target();
        let target = proxied.as_ref().unwrap_or(object);
        // A static function is listed, though its descriptor says otherwise.
        if space
            .class_function(target.0.id, &key)
            .map_err(|_| Error::Heap)?
            .is_some()
        {
            let listed = through_proxy
                || space
                    .lists_own_property(target.0.id, &key)
                    .map_err(|_| Error::Heap)?;
            // Undefined leaves it out without reading the function.
            return Ok(if listed { Word::TRUE } else { Word::UNDEFINED }.into());
        }
        if proxied.is_none() {
            return Ok(Word::FALSE.into());
        }
        // Whatever a definition stored there, the class lists the name.
        if space
            .class_listed(target.0.id, &key)
            .map_err(|_| Error::Heap)?
            || through_proxy
                && (space
                    .class_unlisted(target.0.id, &key)
                    .map_err(|_| Error::Heap)?
                    || space
                        .class_claimed(target.0.id, &key)
                        .map_err(|_| Error::Heap)?)
        {
            return Ok(Word::TRUE.into());
        }
        let own = space
            .get_own_property(target.0.id, &key)
            .map_err(|error| super::proxy::forwarded(self.realm(), error))?;
        Ok(match own {
            // Its descriptor would call the class, which a listing does not.
            Some(property) if !property.enumerable() => Word::UNDEFINED,
            Some(_) => Word::TRUE,
            None if space
                .class_unlisted(target.0.id, &key)
                .map_err(|_| Error::Heap)? =>
            {
                Word::UNDEFINED
            }
            None => Word::TRUE,
        }
        .into())
    }
}
