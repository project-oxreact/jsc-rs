// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the Object.prototype method algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/ObjectPrototype.cpp
//     objectProtoFuncHasOwnProperty
//     objectProtoFuncIsPrototypeOf
//     objectProtoFuncPropertyIsEnumerable
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The BSD 3-Clause license above applies to the original
// jsc-rs work in this file; it does not replace or override the WebKit terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ObjectPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2008-2021 Apple Inc. All rights reserved.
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

//! Direct `Object.prototype.hasOwnProperty`, `isPrototypeOf` and
//! `propertyIsEnumerable` calls.
//!
//! Method lookup still uses compile-time names, but a call first walks the
//! receiver's actual prototype chain. A script-defined property with the method
//! name is honoured as a shadow (and rejected when it cannot be called), while
//! the intrinsic is available only when the chain reaches the realm's real
//! Object.prototype. Primitive receivers use their real String, Number or
//! Boolean prototype, whose virtual string properties keep the array-index and
//! non-enumerable-length rules.

use super::*;
use crate::interpreter::{Error, HOST_STRING_LIMIT, RuntimeValue as R, Word};
use crate::property::PropertyKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectPrototypeMethod {
    HasOwnProperty,
    IsPrototypeOf,
    PropertyIsEnumerable,
}

impl ObjectPrototypeMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "hasOwnProperty" => Self::HasOwnProperty,
            "isPrototypeOf" => Self::IsPrototypeOf,
            "propertyIsEnumerable" => Self::PropertyIsEnumerable,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::HasOwnProperty => "hasOwnProperty",
            Self::IsPrototypeOf => "isPrototypeOf",
            Self::PropertyIsEnumerable => "propertyIsEnumerable",
        }
    }
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

impl Runtime<'_> {
    pub(crate) fn object_prototype_method(
        &self,
        method: ObjectPrototypeMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let receiver = args.first().unwrap_or(&UNDEFINED);
        if is_nullish(receiver) {
            return Err(self.nullish_receiver(receiver, site));
        }

        let start = self.method_start(receiver, site)?;
        if let Some(value) = self.shadowed_method(start, method.name(), receiver, site)? {
            if self
                .realm
                .space
                .is_callable(value)
                .map_err(|error| self.fail(error, site))?
            {
                // A script-defined callable would need the general callback path.
                return Err(unsupported(site));
            }
            let value = self.realm.load(value).map_err(|_| Error::Heap)?;
            return Err(self.not_callable(site, Some(&value)));
        }

        match method {
            ObjectPrototypeMethod::HasOwnProperty => self.has_own_property(receiver, args, site),
            ObjectPrototypeMethod::IsPrototypeOf => self.is_prototype_of(receiver, args, site),
            ObjectPrototypeMethod::PropertyIsEnumerable => {
                self.property_is_enumerable(receiver, args, site)
            }
        }
    }

    /// Where ordinary method lookup starts for this receiver.
    fn method_start(&self, receiver: &R, site: Site<'_>) -> Result<Value, Error> {
        match receiver {
            R::Object(object) => Ok(object.0.id),
            R::String(_) | R::Rope(_) | R::Scalar(_) | R::BigInt(_) => self
                .realm
                .primitive_prototype(receiver)
                .map_err(|_| unsupported(site)),
            R::RegExp { .. } => Err(unsupported(site)),
        }
    }

    /// Walk the real prototype chain. `Some` is a script-defined shadow of the
    /// method name; `None` means the intrinsic on Object.prototype was reached.
    fn shadowed_method(
        &self,
        start: Value,
        name: &str,
        receiver: &R,
        site: Site<'_>,
    ) -> Result<Option<Value>, Error> {
        let realm = self.realm;
        let space = &realm.space;
        let object_prototype = realm.prototypes()?.object;
        let key = PropertyKey::from(name);
        let receiver_id = match receiver {
            R::Object(object) => object.0.id,
            _ => start,
        };
        let mut cursor = Some(start);
        while let Some(step) = cursor {
            if space
                .get_own_property(step, &key)
                .map_err(|error| self.fail(error, site))?
                .is_some()
            {
                return space
                    .get(step, &key, receiver_id)
                    .map(Some)
                    .map_err(|error| self.fail(error, site));
            }
            if step == object_prototype {
                return Ok(None);
            }
            cursor = space
                .get_prototype_of(step)
                .map_err(|error| self.fail(error, site))?;
        }
        Err(self.not_callable(site, None))
    }

    fn has_own_property(&self, receiver: &R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let key = self.property_key(argument(args, 1), site)?;
        let found = match receiver {
            R::Object(object) => self
                .realm
                .space
                .has_own_property(object.0.id, &key)
                .map_err(|error| self.fail(error, site))?,
            R::String(_) | R::Rope(_) => {
                let units = receiver.try_string_units(HOST_STRING_LIMIT)?;
                string_own_property(&key, &units)
            }
            R::Scalar(_) | R::BigInt(_) => false,
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        Ok(Word::from_bool(found).into())
    }

    fn property_is_enumerable(&self, receiver: &R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let key = self.property_key(argument(args, 1), site)?;
        let enumerable = match receiver {
            R::Object(object) => self
                .realm
                .space
                .get_own_property(object.0.id, &key)
                .map_err(|error| self.fail(error, site))?
                .is_some_and(|property| property.enumerable()),
            R::String(_) | R::Rope(_) => {
                let units = receiver.try_string_units(HOST_STRING_LIMIT)?;
                key.array_index()
                    .is_some_and(|index| (index as usize) < units.len())
            }
            R::Scalar(_) | R::BigInt(_) => false,
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        Ok(Word::from_bool(enumerable).into())
    }

    fn is_prototype_of(&self, receiver: &R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let R::Object(receiver) = receiver else {
            return Ok(Word::FALSE.into());
        };
        let R::Object(value) = argument(args, 1) else {
            return Ok(Word::FALSE.into());
        };
        let space = &self.realm.space;
        let mut current = space
            .get_prototype_of(value.0.id)
            .map_err(|error| self.fail(error, site))?;
        while let Some(prototype) = current {
            if prototype == receiver.0.id {
                return Ok(Word::TRUE.into());
            }
            current = space
                .get_prototype_of(prototype)
                .map_err(|error| self.fail(error, site))?;
        }
        Ok(Word::FALSE.into())
    }

    fn property_key(&self, value: &R, site: Site<'_>) -> Result<PropertyKey, Error> {
        value.key().map_err(|_| unsupported(site))
    }

    fn nullish_receiver(&self, receiver: &R, site: Site<'_>) -> Error {
        let callee = callee_text(site);
        self.throw_type_error(
            &format!("{receiver} is not an object (evaluating '{callee}')"),
            site,
        )
    }

    fn not_callable(&self, site: Site<'_>, value: Option<&R>) -> Error {
        let callee = callee_text(site);
        let call = String::from_utf16_lossy(site.text);
        self.throw_type_error(
            &format!(
                "{callee} is not a function. (In '{call}', '{callee}' is {})",
                value_text(value)
            ),
            site,
        )
    }
}

fn is_nullish(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined_or_null)
}

fn argument(args: &[R], index: usize) -> &R {
    args.get(index).unwrap_or(&UNDEFINED)
}

fn string_own_property(key: &PropertyKey, units: &[u16]) -> bool {
    key == &PropertyKey::from("length")
        || key
            .array_index()
            .is_some_and(|index| (index as usize) < units.len())
}

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

fn value_text(value: Option<&R>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(R::String(units)) => format!("\"{}\"", String::from_utf16_lossy(units)),
        Some(R::Rope(rope)) => match rope.flatten(HOST_STRING_LIMIT) {
            Ok(units) => format!("\"{}\"", String::from_utf16_lossy(&units)),
            Err(_) => "an instance of String".to_owned(),
        },
        Some(R::Object(_)) | Some(R::RegExp { .. }) => "an instance of Object".to_owned(),
        Some(value @ R::Scalar(_)) | Some(value @ R::BigInt(_)) => value.to_string(),
    }
}

/// The callee text before the final top-level argument list, matching the
/// wording JavaScriptCore uses in "is not a function" errors.
fn callee_text(site: Site<'_>) -> String {
    let text = String::from_utf16_lossy(site.text);
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    let mut opened = None;
    for (index, ch) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' => quote = Some(ch),
            '(' | '[' | '{' => {
                if depth == 0 && ch == '(' {
                    opened = Some(index);
                }
                depth += 1;
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    opened
        .map_or(&text[..], |index| &text[..index])
        .trim()
        .to_owned()
}
