// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the members of Number.prototype and Boolean.prototype,
// their lengths, attributes and order, the properties of the Number and
// Boolean constructors, and the native error messages from WebKit:
//
//   Source/JavaScriptCore/runtime/NumberPrototype.cpp
//   Source/JavaScriptCore/runtime/BooleanPrototype.cpp
//   Source/JavaScriptCore/runtime/NumberConstructor.cpp
//   Source/JavaScriptCore/runtime/BooleanConstructor.cpp
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The BSD 3-Clause license above applies to the original
// jsc-rs work in this file; it does not replace or override the WebKit terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/NumberPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000,2003 Harri Porten (porten@kde.org)
 *  Copyright (C) 2007-2020 Apple Inc. All rights reserved.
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/BooleanPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2020 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/NumberConstructor.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000,2003 Harri Porten (porten@kde.org)
 *  Copyright (C) 2007-2019 Apple Inc. All rights reserved.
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/BooleanConstructor.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2023 Apple Inc. All rights reserved.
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

//! `Number` and `Boolean` as objects: the two constructor functions, their
//! prototypes, and the wrapper objects that `Object(1)`, `new Number(1)`,
//! `new Boolean(false)` and a sloppy function's `this` make.
//!
//! A wrapper is an ordinary extensible object whose prototype is
//! `Number.prototype` or `Boolean.prototype` and that holds its primitive in
//! the one engine-private property that also holds a symbol wrapper's symbol
//! (`symbol_objects.rs`). The property is immutable and no script can name or
//! list it. The prototypes are wrappers too, of `+0` and `false`, so
//! `Number.prototype.valueOf()` and `Boolean.prototype.toString()` work.
//!
//! The members are function values, called with the receiver of the call:
//! `thisNumberValue` takes a number or a wrapper of one, and anything else is a
//! `TypeError` with the native message. A wrapper converts to its primitive by
//! the ordinary rules (`ToPrimitive` reads `valueOf` and `toString`). Both of
//! those are the built-in functions unless a script replaced them, which needs
//! a script call from inside a conversion: a conversion then stops with an
//! explicit unsupported error instead of guessing. `Symbol.toPrimitive` is
//! refused the same way.

use super::{
    CollectionFunction, CollectionKind, Error, HostConstructor, ObjectRef, PropertyKey, R, Realm,
    Root, Runtime, Site,
};
use crate::handles::Value;
use crate::interpreter::{HOST_STRING_LIMIT, WellKnown, Word};
use crate::number_format::{self, NumberFormatError};
use crate::objects::ObjError;
use crate::property::{Descriptor, Property};
use crate::{number, numeric};
use std::rc::Rc;

const RADIX_ERROR: &str = "toString() radix argument must be between 2 and 36";
const FIXED_ERROR: &str = "toFixed() argument must be between 0 and 100";
const EXPONENTIAL_ERROR: &str = "toExponential() argument must be between 0 and 100";
const PRECISION_ERROR: &str = "toPrecision() argument must be between 1 and 100";
const TYPE_ERROR: &str = "Type error";

/// The function members of `Number.prototype` and `Boolean.prototype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimitiveMethod {
    NumberToString,
    NumberToLocaleString,
    NumberValueOf,
    NumberToFixed,
    NumberToExponential,
    NumberToPrecision,
    BooleanToString,
    BooleanValueOf,
    StringToString,
    StringValueOf,
    BigIntToString,
    BigIntToLocaleString,
    BigIntValueOf,
}

impl PrimitiveMethod {
    /// The kind of primitive whose prototype this is a member of.
    fn primitive(self) -> Primitive {
        match self {
            Self::BooleanToString | Self::BooleanValueOf => Primitive::Boolean,
            Self::StringToString | Self::StringValueOf => Primitive::String,
            Self::BigIntToString | Self::BigIntToLocaleString | Self::BigIntValueOf => {
                Primitive::BigInt
            }
            _ => Primitive::Number,
        }
    }

    /// Whether this prototype member belongs to `Number`, `Boolean`, or `BigInt`
    /// and should use a first-class `vm_function`.
    pub(super) fn is_numeric(self) -> bool {
        matches!(
            self.primitive(),
            Primitive::Number | Primitive::Boolean | Primitive::BigInt
        )
    }
}

/// The function properties of `Number` that are not constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumberStatic {
    IsNaN,
    IsFinite,
    IsInteger,
    IsSafeInteger,
    ParseInt,
    ParseFloat,
}

/// The kinds of primitive a wrapper can hold, besides a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Primitive {
    Number,
    Boolean,
    String,
    BigInt,
}

/// What a wrapper's conversion hooks are, for the conversions that cannot run
/// a script function.
fn hook_refusal(opcode: &'static str) -> Error {
    Error::Unsupported { offset: 0, opcode }
}

impl Realm {
    /// The object that `new.target` names as the prototype of what a native
    /// constructor makes (`GetPrototypeFromConstructor`): its `prototype`
    /// property when that is an object, otherwise the foreign intrinsic.
    /// Reading an accessor would run script, which a native constructor
    /// cannot do, so it is refused.
    pub(super) fn derived_prototype(
        self: &Rc<Self>,
        new_target: Option<&R>,
        default: fn(super::prototypes::Prototypes) -> Value,
    ) -> Result<Option<ObjectRef>, Error> {
        let Some(target @ R::Object(_)) = new_target else {
            return Ok(None);
        };
        match self.read_property(target, &R::text("prototype")) {
            Ok(R::Object(prototype)) => Ok(Some(prototype)),
            Ok(_) => self
                .root(default(self.constructor_roots(target)?))
                .map(Some),
            Err(Error::Accessor(_)) => Err(hook_refusal("constructor prototype accessor")),
            Err(error) => Err(error),
        }
    }

    /// A new wrapper object for the number or boolean `word`, whose
    /// prototype is `derived` when `new.target` is a subclass.
    pub(super) fn box_scalar(
        self: &Rc<Self>,
        word: Word,
        derived: Option<&ObjectRef>,
    ) -> Result<R, Error> {
        self.collect()?;
        let roots = self.prototypes()?;
        let prototype = match derived {
            Some(prototype) => prototype.identity(),
            None if word.is_boolean() => roots.boolean,
            None => roots.number,
        };
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.space
            .define_own_property(
                id,
                &self.wrapper_key(),
                &Descriptor::data(
                    Some(Value::Scalar(word)),
                    Some(false),
                    Some(false),
                    Some(false),
                ),
            )
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// The number or boolean inside the wrapper `id`, if `id` is one.
    pub(super) fn boxed_scalar(&self, id: Value) -> Option<Word> {
        let key = self.wrapper_key.get()?;
        match self.space.get_own_property(id, key).ok()?? {
            Property::Data {
                value: Value::Scalar(word),
                ..
            } if word.is_number() || word.is_boolean() => Some(word),
            _ => None,
        }
    }

    /// Defines `Number`, `Boolean` and their prototypes' members.
    pub(super) fn init_primitive_objects(
        self: &Rc<Self>,
        object: Value,
        global: Value,
        number: (Value, Value),
        boolean: (Value, Value),
    ) -> Result<(), ObjError> {
        let space = &self.space;
        space.make_cacheable_dictionary(number.1)?;
        let hidden = Descriptor::data(
            Some(Value::number(0.0)),
            Some(false),
            Some(false),
            Some(false),
        );
        space.define_own_property(number.0, &self.wrapper_key(), &hidden)?;
        let hidden = Descriptor::data(Some(Value::FALSE), Some(false), Some(false), Some(false));
        space.define_own_property(boolean.0, &self.wrapper_key(), &hidden)?;
        // Each member in the native order of its prototype.
        for (prototype, members) in [
            (
                number.0,
                &[
                    ("toLocaleString", PrimitiveMethod::NumberToLocaleString, 0),
                    ("valueOf", PrimitiveMethod::NumberValueOf, 0),
                    ("toFixed", PrimitiveMethod::NumberToFixed, 1),
                    ("toExponential", PrimitiveMethod::NumberToExponential, 1),
                    ("toPrecision", PrimitiveMethod::NumberToPrecision, 1),
                    ("toString", PrimitiveMethod::NumberToString, 1),
                ][..],
            ),
            (
                boolean.0,
                &[
                    ("toString", PrimitiveMethod::BooleanToString, 0),
                    ("valueOf", PrimitiveMethod::BooleanValueOf, 0),
                ][..],
            ),
        ] {
            for &(name, method, length) in members {
                let function = if method.is_numeric() {
                    self.numeric_function_value(
                        object,
                        name,
                        length,
                        CollectionFunction::PrimitivePrototype(method),
                    )?
                } else {
                    self.function_value(
                        object,
                        name,
                        length,
                        CollectionFunction::PrimitivePrototype(method),
                    )?
                };
                space.define_own_property(
                    prototype,
                    &name.into(),
                    &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        let statics = |function: NumberStatic| match function {
            NumberStatic::IsFinite => ("isFinite", 1),
            NumberStatic::IsInteger => ("isInteger", 1),
            NumberStatic::IsNaN => ("isNaN", 1),
            NumberStatic::IsSafeInteger => ("isSafeInteger", 1),
            NumberStatic::ParseFloat => ("parseFloat", 1),
            NumberStatic::ParseInt => ("parseInt", 2),
        };
        let define_static = |function: NumberStatic| -> Result<(), ObjError> {
            let (name, length) = statics(function);
            let value = self.numeric_function_value(
                object,
                name,
                length,
                CollectionFunction::NumberStatic(function),
            )?;
            space.define_own_property(
                number.1,
                &name.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
        };
        for (constructor, prototype, name, kind) in [
            (number.1, number.0, "Number", HostConstructor::Number),
            (boolean.1, boolean.0, "Boolean", HostConstructor::Boolean),
        ] {
            space.set_prototype_of(constructor, Some(object))?;
            self.host_constructors
                .borrow_mut()
                .insert(constructor, kind);
            let text = self.prototype_string(name)?;
            // The native order of the own properties of each constructor.
            let define = |owner, key: &str, value, writable, configurable| {
                space.define_own_property(
                    owner,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
                )
            };
            define(constructor, "length", Value::number(1.0), false, true)?;
            define(constructor, "name", text, false, true)?;
            if kind == HostConstructor::Number {
                for function in [
                    NumberStatic::IsFinite,
                    NumberStatic::IsInteger,
                    NumberStatic::IsNaN,
                    NumberStatic::IsSafeInteger,
                ] {
                    define_static(function)?;
                }
            }
            define(constructor, "prototype", prototype, false, false)?;
            define(prototype, "constructor", constructor, true, true)?;
            define(global, name, constructor, true, true)?;
        }
        for (name, value) in [
            ("EPSILON", f64::EPSILON),
            ("MAX_VALUE", f64::MAX),
            ("MIN_VALUE", 5e-324),
            ("MAX_SAFE_INTEGER", 9_007_199_254_740_991.0),
            ("MIN_SAFE_INTEGER", -9_007_199_254_740_991.0),
            ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
            ("POSITIVE_INFINITY", f64::INFINITY),
            ("NaN", f64::NAN),
        ] {
            space.define_own_property(
                number.1,
                &name.into(),
                &Descriptor::data(
                    Some(Value::number(value)),
                    Some(false),
                    Some(false),
                    Some(false),
                ),
            )?;
        }
        define_static(NumberStatic::ParseInt)?;
        define_static(NumberStatic::ParseFloat)?;
        Ok(())
    }

    /// A function value backed by `vm_function` so it also works as a property
    /// hook, Proxy trap, or Proxy target.
    pub(super) fn numeric_function_value(
        self: &Rc<Self>,
        object: Value,
        name: &str,
        length: u32,
        function: CollectionFunction,
    ) -> Result<Value, ObjError> {
        let id = self.vm_function(object)?;
        self.register_builtin(id, name, length, CollectionKind::Map, function)
    }

    /// A function value with a name and a length, run by `function`.
    pub(super) fn function_value(
        self: &Rc<Self>,
        object: Value,
        name: &str,
        length: u32,
        function: CollectionFunction,
    ) -> Result<Value, ObjError> {
        let id = self.space.new_object(Some(object))?;
        self.register_builtin(id, name, length, CollectionKind::Map, function)
    }

    pub(super) fn register_builtin(
        self: &Rc<Self>,
        id: Value,
        name: &str,
        length: u32,
        kind: CollectionKind,
        function: CollectionFunction,
    ) -> Result<Value, ObjError> {
        let space = &self.space;
        self.collection_functions
            .borrow_mut()
            .insert(id, (kind, function));
        let text = self.prototype_string(name)?;
        for (key, value) in [("length", Value::number(f64::from(length))), ("name", text)] {
            space.define_own_property(
                id,
                &key.into(),
                &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
            )?;
        }
        Ok(id)
    }

    /// Whether the function `value` is the built-in `method`.
    pub(super) fn is_primitive_method(&self, value: Value, method: PrimitiveMethod) -> bool {
        matches!(
            self.collection_functions.borrow().get(&value),
            Some((_, CollectionFunction::PrimitivePrototype(found))) if *found == method
        )
    }
}

impl ObjectRef {
    /// Whether this is a wrapper of a number, a boolean or a symbol.
    pub(crate) fn is_primitive_wrapper(&self) -> bool {
        let Root { realm, id, .. } = &*self.0;
        realm.is_boxed(*id) || realm.wrapped_cell(*id).is_some()
    }

    /// Whether this is a wrapper of a string.
    pub(crate) fn is_string_wrapper(&self) -> bool {
        let Root { realm, id, .. } = &*self.0;
        realm.boxed_text(*id).is_some()
    }

    /// The kind and value of the number, boolean or string this wrapper holds.
    pub(super) fn boxed_value(&self) -> Option<(Primitive, R)> {
        let Root { realm, id, .. } = &*self.0;
        if let Some(word) = realm.boxed_scalar(*id) {
            let kind = if word.is_boolean() {
                Primitive::Boolean
            } else {
                Primitive::Number
            };
            return Some((kind, R::Scalar(word)));
        }
        if let Some(value) = realm.boxed_bigint(*id) {
            return Some((Primitive::BigInt, value));
        }
        realm.boxed_text(*id).map(|text| (Primitive::String, text))
    }

    /// `ToPrimitive` of a number or boolean wrapper: the value it holds.
    /// `None` for any other object. The conversion reads `valueOf` and
    /// `toString`, then `Symbol.toPrimitive`: it is refused when a script
    /// replaced any of them, since the replacement cannot be called here.
    pub(crate) fn boxed_primitive(&self) -> Result<Option<R>, Error> {
        let Some((kind, primitive)) = self.boxed_value() else {
            return Ok(None);
        };
        let Root { realm, id, .. } = &*self.0;
        let (value_of, to_string) = match kind {
            Primitive::Number => (
                PrimitiveMethod::NumberValueOf,
                PrimitiveMethod::NumberToString,
            ),
            Primitive::Boolean => (
                PrimitiveMethod::BooleanValueOf,
                PrimitiveMethod::BooleanToString,
            ),
            Primitive::String => (
                PrimitiveMethod::StringValueOf,
                PrimitiveMethod::StringToString,
            ),
            Primitive::BigInt => (
                PrimitiveMethod::BigIntValueOf,
                PrimitiveMethod::BigIntToString,
            ),
        };
        let space = &realm.space;
        let to_primitive = realm
            .well_known_key(WellKnown::ToPrimitive)
            .map_err(|_| Error::Heap)?;
        for (key, method) in [
            (PropertyKey::from("valueOf"), Some(value_of)),
            (PropertyKey::from("toString"), Some(to_string)),
            (to_primitive, None),
        ] {
            let mut cursor = Some(*id);
            let mut intact = method.is_none();
            while let Some(step) = cursor {
                match space
                    .get_own_property(step, &key)
                    .map_err(|_| Error::Heap)?
                {
                    Some(Property::Data { value, .. }) => {
                        intact =
                            method.is_some_and(|method| realm.is_primitive_method(value, method));
                        break;
                    }
                    Some(Property::Accessor { .. }) => {
                        intact = false;
                        break;
                    }
                    None => cursor = space.get_prototype_of(step).map_err(|_| Error::Heap)?,
                }
            }
            if !intact {
                return Err(hook_refusal("Symbol.toPrimitive"));
            }
        }
        Ok(Some(primitive))
    }

    /// The primitive of a `WebAssembly.Global` or of a number or boolean
    /// wrapper, which is what the default and number hints reach first.
    pub(crate) fn ordinary_primitive(&self) -> Result<Option<R>, Error> {
        match self.wasm_primitive()? {
            Some(primitive) => Ok(Some(primitive)),
            None => self.boxed_primitive(),
        }
    }
}

impl R {
    /// The number or boolean of a primitive or of a wrapper, for
    /// `thisNumberValue` and `thisBooleanValue`.
    fn this_scalar(&self, kind: Primitive) -> Option<Word> {
        let word = match self {
            R::Scalar(word) => *word,
            R::Object(object) => match object.boxed_value()?.1 {
                R::Scalar(word) => word,
                _ => return None,
            },
            _ => return None,
        };
        match kind {
            Primitive::Number => word.is_number().then_some(word),
            Primitive::Boolean => word.is_boolean().then_some(word),
            Primitive::String | Primitive::BigInt => None,
        }
    }

    /// The string of a primitive or of a wrapper, for `thisStringValue`.
    fn this_text(&self) -> Option<R> {
        match self {
            R::String(_) | R::Rope(_) => Some(self.clone()),
            R::Object(object) => match object.boxed_value()? {
                (Primitive::String, text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The default `en-US` text of a number: digits grouped by thousands and at
/// most three fraction digits, rounded half up on the shortest decimal.
fn locale_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}\u{221e}");
    }
    // The shortest digits that read back as the number, and the position of
    // the decimal point among them.
    let text = format!("{:e}", value.abs());
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let digits: Vec<u8> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|d| d - b'0')
        .collect();
    let point = exponent.parse::<i32>().unwrap_or(0) + 1;
    let (mut whole, mut fraction): (Vec<u8>, Vec<u8>) = if point <= 0 {
        let zeros = point.unsigned_abs() as usize;
        (
            vec![0],
            std::iter::repeat_n(0, zeros).chain(digits).collect(),
        )
    } else if point as usize >= digits.len() {
        let zeros = point as usize - digits.len();
        (
            digits
                .into_iter()
                .chain(std::iter::repeat_n(0, zeros))
                .collect(),
            Vec::new(),
        )
    } else {
        let tail = digits[point as usize..].to_vec();
        (digits[..point as usize].to_vec(), tail)
    };
    if fraction.len() > 3 {
        let up = fraction[3] >= 5;
        fraction.truncate(3);
        if up {
            // Carry through the fraction and then the whole part.
            let mut carry = true;
            for digit in fraction.iter_mut().rev().chain(whole.iter_mut().rev()) {
                if !carry {
                    break;
                }
                *digit += 1;
                carry = *digit == 10;
                if carry {
                    *digit = 0;
                }
            }
            if carry {
                whole.insert(0, 1);
            }
        }
    }
    while fraction.last() == Some(&0) {
        fraction.pop();
    }
    let mut out = String::from(sign);
    for (index, digit) in whole.iter().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(char::from(b'0' + digit));
    }
    if !fraction.is_empty() {
        out.push('.');
        out.extend(fraction.iter().map(|digit| char::from(b'0' + digit)));
    }
    out
}

/// `jsTypeStringForValue`: what `typeof` says of the receiver.
fn type_string(value: &R) -> &'static str {
    match value {
        R::Scalar(word) if word.is_undefined() => "undefined",
        R::Scalar(word) if word.is_null() => "object",
        R::Scalar(word) if word.is_boolean() => "boolean",
        R::Scalar(_) => "number",
        R::String(_) | R::Rope(_) => "string",
        R::BigInt(_) => "bigint",
        R::Symbol(_) => "symbol",
        R::Object(object) if object.is_callback() => "function",
        R::Object(_) | R::RegExp { .. } => "object",
    }
}

fn to_integer(value: &R) -> f64 {
    let number = value.to_number();
    if number.is_nan() { 0.0 } else { number.trunc() }
}

impl Runtime<'_> {
    /// A member of `Number.prototype` or `Boolean.prototype`.
    pub(crate) fn primitive_method(
        &self,
        method: PrimitiveMethod,
        receiver: &R,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        if method.primitive() == Primitive::BigInt {
            return self.bigint_method(method, receiver, args, site);
        }
        if method.primitive() == Primitive::String {
            return receiver
                .this_text()
                .ok_or_else(|| self.throw_type_error(TYPE_ERROR, site));
        }
        if method.primitive() == Primitive::Number {
            let Some(word) = receiver.this_scalar(Primitive::Number) else {
                let message = format!(
                    "thisNumberValue called on incompatible {}",
                    type_string(receiver)
                );
                return Err(self.throw_type_error(&message, site));
            };
            let value = word.as_number().unwrap_or(f64::NAN);
            return self.number_method(method, value, args, site);
        }
        let Some(word) = receiver.this_scalar(Primitive::Boolean) else {
            return Err(self.throw_type_error(TYPE_ERROR, site));
        };
        Ok(match method {
            PrimitiveMethod::BooleanToString => R::text(if word.as_bool() == Some(true) {
                "true"
            } else {
                "false"
            }),
            _ => R::Scalar(word),
        })
    }

    /// The Number members, applied to the number `value`.
    pub(crate) fn number_method(
        &self,
        method: PrimitiveMethod,
        value: f64,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let string = |text: String| R::String(text.encode_utf16().collect::<Vec<_>>().into());
        let fail = |error: NumberFormatError, message: &str| match error {
            NumberFormatError::Range => self.throw_range_error(message, site),
            NumberFormatError::Unsupported => Error::NumberFormat(NumberFormatError::Unsupported),
        };
        let argument = args.first();
        match method {
            PrimitiveMethod::NumberValueOf => Ok(Word::from_number_purified(value).into()),
            PrimitiveMethod::NumberToString => {
                let radix = match argument {
                    None => 10.0,
                    Some(argument) if argument.as_scalar().is_some_and(Word::is_undefined) => 10.0,
                    Some(argument) => to_integer(argument),
                };
                if !(2.0..=36.0).contains(&radix) {
                    return Err(self.throw_range_error(RADIX_ERROR, site));
                }
                number_format::to_string_radix(value, radix as i32)
                    .map(string)
                    .map_err(|error| fail(error, RADIX_ERROR))
            }
            PrimitiveMethod::NumberToLocaleString => {
                // Only the default locale and options have data here; arguments
                // beyond `(locales, options)` are ignored by the specification.
                if args
                    .iter()
                    .take(2)
                    .any(|argument| argument.as_scalar() != Some(Word::UNDEFINED))
                {
                    return Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "op_call",
                    });
                }
                Ok(string(locale_text(value)))
            }
            PrimitiveMethod::NumberToFixed => {
                let digits = argument.map_or(0.0, to_integer);
                if !(0.0..=100.0).contains(&digits) {
                    return Err(self.throw_range_error(FIXED_ERROR, site));
                }
                number_format::to_fixed(value, digits as usize)
                    .map(string)
                    .map_err(|error| fail(error, FIXED_ERROR))
            }
            PrimitiveMethod::NumberToExponential => {
                let digits = match argument {
                    None => None,
                    Some(argument) if argument.as_scalar() == Some(Word::UNDEFINED) => None,
                    Some(argument) => Some(to_integer(argument)),
                };
                if let Some(digits) = digits {
                    if !value.is_finite() {
                        return Ok(string(number_format::to_string(value)));
                    }
                    if !(0.0..=100.0).contains(&digits) {
                        return Err(self.throw_range_error(EXPONENTIAL_ERROR, site));
                    }
                    number_format::to_exponential(value, Some(digits as usize))
                        .map(string)
                        .map_err(|error| fail(error, EXPONENTIAL_ERROR))
                } else {
                    number_format::to_exponential(value, None)
                        .map(string)
                        .map_err(|error| fail(error, EXPONENTIAL_ERROR))
                }
            }
            PrimitiveMethod::NumberToPrecision => {
                let Some(argument) = argument else {
                    return Ok(string(number_format::to_string(value)));
                };
                if argument.as_scalar() == Some(Word::UNDEFINED) || !value.is_finite() {
                    return Ok(string(number_format::to_string(value)));
                }
                let precision = to_integer(argument);
                if !(1.0..=100.0).contains(&precision) {
                    return Err(self.throw_range_error(PRECISION_ERROR, site));
                }
                number_format::to_precision(value, Some(precision as usize))
                    .map(string)
                    .map_err(|error| fail(error, PRECISION_ERROR))
            }
            PrimitiveMethod::BooleanToString
            | PrimitiveMethod::BooleanValueOf
            | PrimitiveMethod::StringToString
            | PrimitiveMethod::StringValueOf
            | PrimitiveMethod::BigIntToString
            | PrimitiveMethod::BigIntToLocaleString
            | PrimitiveMethod::BigIntValueOf => {
                unreachable!("not a Number member")
            }
        }
    }

    /// A function property of `Number`: the predicates never convert their
    /// argument, and the two parsers convert it to a string.
    pub(crate) fn number_static(&self, method: NumberStatic, args: &[R]) -> Result<R, Error> {
        let first = args
            .first()
            .cloned()
            .unwrap_or_else(|| Word::UNDEFINED.into());
        let number = first.as_scalar().and_then(Word::as_number);
        Ok(match method {
            NumberStatic::IsNaN => Word::from_bool(number.is_some_and(f64::is_nan)).into(),
            NumberStatic::IsFinite => Word::from_bool(number.is_some_and(f64::is_finite)).into(),
            NumberStatic::IsInteger => {
                Word::from_bool(number.is_some_and(numeric::is_integer)).into()
            }
            NumberStatic::IsSafeInteger => {
                Word::from_bool(number.is_some_and(numeric::is_safe_integer)).into()
            }
            NumberStatic::ParseInt => {
                let units = self.string_argument(&first)?;
                let radix = match args.get(1) {
                    Some(radix) => numeric::to_int32(radix.try_to_number()?),
                    None => 0,
                };
                Word::from_number_purified(number::parse_int(&units, radix)).into()
            }
            NumberStatic::ParseFloat => {
                let parsed = match number {
                    Some(number) => number + 0.0,
                    None => number::parse_float(&self.string_argument(&first)?),
                };
                Word::from_number_purified(parsed).into()
            }
        })
    }

    /// `ToString` of an argument of a parser.
    fn string_argument(&self, value: &R) -> Result<Vec<u16>, Error> {
        let text = match value.intrinsic_string()? {
            Some(text) => text,
            None => value.to_js_string(),
        };
        Ok(text.try_string_units(HOST_STRING_LIMIT)?.into_owned())
    }

    /// Convert an already-primitive value to a purified `f64` for `Number(value)`:
    /// BigInt converts via `BigInt::to_f64`, Symbol throws `TypeError`.
    pub(crate) fn number_value(&self, value: &R) -> Result<R, Error> {
        let number = match value {
            R::BigInt(value) => crate::interpreter::bigint::to_f64(value),
            value => value.try_to_number()?,
        };
        Ok(Word::from_number_purified(number).into())
    }

    /// Box a number or boolean using an already-evaluated `newTarget.prototype`
    /// (from an observable VM `Get`), falling back to `GetFunctionRealm(newTarget)`'s
    /// intrinsic prototype when `prototype` is not an Object.
    pub(crate) fn box_derived_scalar(
        &self,
        word: Word,
        new_target: &R,
        prototype: &R,
        boolean: bool,
    ) -> Result<R, Error> {
        let derived = match prototype {
            R::Object(object) => object.clone(),
            _ => {
                let roots = self.realm().constructor_roots(new_target)?;
                self.realm()
                    .root(if boolean { roots.boolean } else { roots.number })?
            }
        };
        self.realm().box_scalar(word, Some(&derived))
    }

    /// `Number(value)` and `new Number(value)`.
    pub(crate) fn construct_number(
        &self,
        args: &[R],
        construct: bool,
        new_target: Option<&R>,
    ) -> Result<R, Error> {
        let number = match args.first() {
            None => 0.0,
            Some(R::BigInt(value)) => crate::interpreter::bigint::to_f64(value),
            Some(value) => value.try_to_number()?,
        };
        let word = Word::from_number_purified(number);
        if construct {
            let derived = self.realm().derived_prototype(new_target, |p| p.number)?;
            self.realm().box_scalar(word, derived.as_ref())
        } else {
            Ok(word.into())
        }
    }

    /// `Boolean(value)` and `new Boolean(value)`.
    pub(crate) fn construct_boolean(
        &self,
        args: &[R],
        construct: bool,
        new_target: Option<&R>,
    ) -> Result<R, Error> {
        let word = Word::from_bool(args.first().is_some_and(R::truthy));
        if construct {
            let derived = self.realm().derived_prototype(new_target, |p| p.boolean)?;
            self.realm().box_scalar(word, derived.as_ref())
        } else {
            Ok(word.into())
        }
    }

    /// `ToObject` of a number or boolean.
    pub(crate) fn box_primitive(&self, word: Word) -> Result<R, Error> {
        self.realm().box_scalar(word, None)
    }

    /// The `Number` function object.
    pub(crate) fn number_object(&self) -> Result<R, Error> {
        self.realm().number_constructor_value()
    }

    /// The `Boolean` function object.
    pub(crate) fn boolean_object(&self) -> Result<R, Error> {
        self.realm().boolean_constructor_value()
    }
}

#[cfg(test)]
mod tests {
    use crate::compiler::compile;

    fn run(source: &str) -> String {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .execute_value(5_000_000)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .to_string()
    }

    #[test]
    fn wrappers_are_collected_when_dropped() {
        // A bounded loop of short-lived wrappers must not keep the heap growing.
        let source = "var keep = 0; for (var i = 0; i < 2000; i++) { var w = new Number(i); keep += w.valueOf() % 2; \
            var b = Object(i % 2 === 0); keep += b ? 1 : 0; } keep";
        assert_eq!(run(source), "3000");
    }

    #[test]
    fn the_prototypes_are_wrappers_of_zero_and_false() {
        assert_eq!(
            run(
                "[Number.prototype.valueOf(), Boolean.prototype.valueOf(), Number.prototype.toString(), Boolean.prototype.toString()].join()"
            ),
            "0,false,0,false"
        );
    }

    #[test]
    fn a_frozen_wrapper_still_unboxes() {
        assert_eq!(
            run(
                "var w = Object.freeze(new Number(4)); [w + 1, Object.isFrozen(w), w.valueOf()].join()"
            ),
            "5,true,4"
        );
    }

    #[test]
    fn ordinary_primitive_ignores_plain_objects() {
        assert_eq!(
            run("({}) + [] + (new Number(1) + new Boolean(true))"),
            "[object Object]2"
        );
    }
}
