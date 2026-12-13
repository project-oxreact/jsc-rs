// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The validation order, entry checks and direct own-property insertion below
// are adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/builtins/ObjectConstructor.js
//     fromEntries
//
// That file is covered by the BSD 2-Clause license below. The BSD 3-Clause
// license above applies to the original jsc-rs work in this file; it does not
// replace or override the WebKit license terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/builtins/ObjectConstructor.js
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2016 Oleksandr Skachkov (gskachkov@gmail.com).
 * Copyright (C) 2015 Jordan Harband. All rights reserved.
 * Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
 * Copyright (C) 2023 Devin Rousso <webkit@devinrousso.com>.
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

//! `Object.fromEntries`: validate the source, check that every yielded entry
//! is an object, read its `"0"` and `"1"` properties and define an own data
//! property on a fresh ordinary object. The loop is emitted as bytecode by
//! `compiler/from_entries.rs`, so source mutations and getter exceptions use
//! the enclosing VM frame.
//!
//! # Limits
//!
//! The compiler reads entries and runs explicit property-key hooks.
//! Intrinsic key conversion retains the limits documented in group_by.rs.

use super::*;

fn not_iterable_message(items: &R) -> &'static str {
    match items {
        R::Scalar(word) if word.is_boolean() => {
            if word.as_bool() == Some(true) {
                "true is not iterable"
            } else {
                "false is not iterable"
            }
        }
        R::Scalar(word) if word.as_number().is_some() => "number is not iterable",
        R::BigInt(_) | R::Symbol(_) => "value is not iterable",
        _ => "{} is not iterable",
    }
}

impl Runtime<'_> {
    pub(crate) fn from_entries_iterator_error(&self, items: &R, site: Site<'_>) -> Error {
        self.throw_type_error(not_iterable_message(items), site)
    }

    /// Validate the source and make the fresh ordinary result object.
    pub(crate) fn object_from_entries_prepare(
        &self,
        items: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if let R::Scalar(word) = items {
            if word.is_undefined() {
                return Err(self.throw_type_error("undefined is not an object", site));
            }
            if word.is_null() {
                return Err(self.throw_type_error("null is not an object", site));
            }
        }
        self.realm().create(None)
    }

    /// Reject a yielded entry that is not an object.
    pub(crate) fn object_from_entries_entry(&self, entry: &R, site: Site<'_>) -> Result<R, Error> {
        if !matches!(entry, R::Object(_)) {
            return Err(self.throw_type_error(
                "Object.fromEntries requires the first iterable parameter yields objects",
                site,
            ));
        }
        Ok(entry.clone())
    }

    /// Define `value` at `key` as an own writable, enumerable, configurable data
    /// property, bypassing inherited accessors such as `__proto__`.
    pub(crate) fn object_from_entries_add(
        &self,
        target: &R,
        key: &R,
        value: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let R::Object(target) = target else {
            return Err(Error::Property);
        };
        let key = self.to_property_key(key, site)?;
        target.put(key, value.clone(), true, true)
    }
}
