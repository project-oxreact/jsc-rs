// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the own properties of a String object (the length and the
// indexed characters, with their attributes), the members of String.prototype
// that this file defines and their order, the properties of the String
// constructor, and the native error message from WebKit:
//
//   Source/JavaScriptCore/runtime/StringObject.cpp
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//   Source/JavaScriptCore/runtime/StringConstructor.cpp
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted portions remain under the GNU Lesser General Public License,
// version 2 or later. The BSD 3-Clause license above applies to the original
// jsc-rs work in this file; it does not replace or override the WebKit terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/StringObject.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2019 Apple Inc. All rights reserved.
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
// Source/JavaScriptCore/runtime/StringPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *  Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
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
// Source/JavaScriptCore/runtime/StringConstructor.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2019 Apple Inc. All rights reserved.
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

//! `String` as an object: the constructor function, `String.prototype` as a
//! wrapper of the empty string, and the wrapper objects that `Object("ab")`,
//! `new String("ab")` and a sloppy function's `this` make.
//!
//! A wrapper holds its string in the engine-private property that also holds
//! a symbol, number or boolean wrapper's primitive (`symbol_objects.rs`,
//! `primitive_objects.rs`). A string object also has own properties of its
//! own: a `length` and one character per UTF-16 code unit, all read-only and
//! not configurable, the characters enumerable and the length not. Those are
//! stored as ordinary properties when the wrapper is made, so descriptors,
//! enumeration, `in`, `delete`, `defineProperty` and `Object.freeze` follow
//! from the object model, and an index past the end is an ordinary property
//! that sorts among the others. A string longer than [`WRAPPER_UNITS`] code
//! units has no wrapper here, and making one is an explicit unsupported
//! error, so that no script can make the heap grow by the length of a string.
//!
//! `valueOf` and `toString` are function members of `String.prototype` that
//! take a string or a wrapper (`thisStringValue`) and otherwise throw the
//! native `TypeError`. The other members stay the compiler's intrinsics, which
//! read the string out of a wrapper receiver.

use super::primitive_objects::PrimitiveMethod;
use super::{CollectionFunction, Error, HostConstructor, PropertyKey, R, Realm, Runtime};
use crate::handles::Value;
use crate::objects::ObjError;
use crate::property::{Descriptor, Property};
use std::rc::Rc;

/// The longest string a wrapper is made for, in UTF-16 code units.
pub(crate) const WRAPPER_UNITS: usize = 1 << 14;

fn read_only(value: Value, enumerable: bool) -> Descriptor<Value> {
    Descriptor::data(Some(value), Some(false), Some(enumerable), Some(false))
}

impl Realm {
    /// A new wrapper object for the string `text`.
    pub(super) fn box_text(
        self: &Rc<Self>,
        text: &R,
        offset: usize,
        derived: Option<&super::ObjectRef>,
    ) -> Result<R, Error> {
        if text.string_len().is_some_and(|len| len > WRAPPER_UNITS) {
            return Err(Error::Unsupported {
                offset,
                opcode: "string wrapper",
            });
        }
        let units = text.try_string_units(WRAPPER_UNITS)?.into_owned();
        self.collect()?;
        let prototype = match derived {
            Some(prototype) => prototype.identity(),
            None => self.prototypes()?.string,
        };
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.fill_string_object(id, &units)?;
        Ok(R::Object(self.root(id)?))
    }

    /// Gives the object `id` the hidden string, the length and the characters
    /// of `units`. Nothing is collected in between.
    fn fill_string_object(self: &Rc<Self>, id: Value, units: &[u16]) -> Result<(), Error> {
        let space = &self.space;
        let whole = self.store_with(R::String(units.into()), false)?;
        let define = |key: &PropertyKey, descriptor: Descriptor<Value>| {
            space
                .define_own_property(id, key, &descriptor)
                .map_err(|_| Error::Heap)
        };
        define(&self.wrapper_key(), read_only(whole, false))?;
        define(
            &"length".into(),
            read_only(Value::number(units.len() as f64), false),
        )?;
        for (index, unit) in units.iter().enumerate() {
            let character = self.store_with(R::String(vec![*unit].into()), false)?;
            define(
                &PropertyKey::from(index.to_string()),
                read_only(character, true),
            )?;
        }
        Ok(())
    }

    /// The string inside the wrapper `id`, if `id` is one.
    pub(super) fn boxed_text(self: &Rc<Self>, id: Value) -> Option<R> {
        let key = self.wrapper_key.get()?;
        match self.space.get_own_property(id, key).ok()?? {
            Property::Data { value, .. } if self.strings.borrow().contains_key(&value) => {
                self.load(value).ok()
            }
            _ => None,
        }
    }

    /// Whether `id` is a wrapper of a number, a boolean, a string or a BigInt.
    pub(super) fn is_boxed(self: &Rc<Self>, id: Value) -> bool {
        self.boxed_scalar(id).is_some()
            || self.boxed_text(id).is_some()
            || self.boxed_bigint(id).is_some()
    }

    /// Makes `String.prototype` a wrapper of the empty string and defines
    /// `String`, in the native order of the own properties.
    pub(super) fn init_string_objects(
        self: &Rc<Self>,
        object: Value,
        global: Value,
        (prototype, constructor): (Value, Value),
    ) -> Result<(), ObjError> {
        let space = &self.space;
        let empty = self.prototype_string("")?;
        space.define_own_property(prototype, &self.wrapper_key(), &read_only(empty, false))?;
        space.define_own_property(
            prototype,
            &"length".into(),
            &read_only(Value::number(0.0), false),
        )?;
        for (name, method) in [
            ("toString", PrimitiveMethod::StringToString),
            ("valueOf", PrimitiveMethod::StringValueOf),
        ] {
            let function = self.function_value(
                object,
                name,
                0,
                CollectionFunction::PrimitivePrototype(method),
            )?;
            space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
        }
        space.set_prototype_of(constructor, Some(object))?;
        self.host_constructors
            .borrow_mut()
            .insert(constructor, HostConstructor::String);
        let name = self.prototype_string("String")?;
        for (owner, key, value, writable, configurable) in [
            (constructor, "length", Value::number(1.0), false, true),
            (constructor, "name", name, false, true),
            (constructor, "prototype", prototype, false, false),
            (prototype, "constructor", constructor, true, true),
            (global, "String", constructor, true, true),
        ] {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
            )?;
        }
        Ok(())
    }
}

impl super::ObjectRef {
    /// `object[index] = value` where a string object is in the prototype
    /// chain of an object that lacks the index. JavaScriptCore keeps a string
    /// object's characters virtual, so the chain walk of an indexed store does
    /// not see them: the store creates an own property of the receiver, where
    /// an ordinary read-only prototype property would reject it. A property
    /// that an object of the chain declares still intercepts, and a read-only
    /// one rejects. `None` means the ordinary store applies, otherwise the
    /// result of the store.
    pub(super) fn set_past_string_characters(
        &self,
        key: &PropertyKey,
        cell: Value,
        strict: bool,
    ) -> Result<Option<bool>, Error> {
        if key.array_index().is_none() {
            return Ok(None);
        }
        let super::Root { realm, id, .. } = &*self.0;
        let space = &realm.space;
        let heap = |_| Error::Heap;
        if space.get_own_property(*id, key).map_err(heap)?.is_some() {
            return Ok(None);
        }
        // The objects of the chain, and whether one is a string object that
        // has the character.
        let index = key.array_index().unwrap_or(0) as usize;
        let mut chain = Vec::new();
        let mut cursor = space.get_prototype_of(*id).map_err(heap)?;
        while let Some(step) = cursor {
            if chain.len() > 4096 {
                return Ok(None);
            }
            // A proxy in the chain must run its own [[Set]]/[[GetPrototypeOf]]
            // path instead of this string-index shortcut.
            if realm
                .space
                .proxy_slots(step)
                .map_err(|_| Error::Heap)?
                .is_some()
            {
                return Ok(None);
            }
            chain.push(realm.root(step)?);
            cursor = space.get_prototype_of(step).map_err(heap)?;
        }
        let characters = |object: &super::ObjectRef| {
            object
                .wrapped_text()
                .and_then(|text| text.string_len())
                .is_some_and(|length| index < length)
        };
        if !chain.iter().any(characters) {
            return Ok(None);
        }
        let reject = |realm: &Rc<Realm>| {
            if strict {
                realm.refuse("TypeError", "Attempted to assign to readonly property.");
                Err(Error::Property)
            } else {
                Ok(Some(false))
            }
        };
        for object in &chain {
            if object.is_proxy() || object.is_typed() || object.is_arguments() || object.is_wasm() {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "string index store",
                });
            }
            if characters(object) {
                continue;
            }
            match space.get_own_property(object.0.id, key).map_err(heap)? {
                Some(Property::Data {
                    writable: false, ..
                }) => return reject(realm),
                Some(Property::Accessor { .. }) => {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "string index store",
                    });
                }
                Some(Property::Data { .. }) => break,
                None => {}
            }
        }
        if !space.is_extensible(*id).map_err(heap)? {
            return reject(realm);
        }
        match space.define_own_property(
            *id,
            key,
            &Descriptor::data(Some(cell), Some(true), Some(true), Some(true)),
        ) {
            Ok(()) => Ok(Some(true)),
            Err(_) => Err(Error::Property),
        }
    }

    /// The string this wrapper holds, without reading any conversion hook.
    pub(crate) fn wrapped_text(&self) -> Option<R> {
        let super::Root { realm, id, .. } = &*self.0;
        realm.boxed_text(*id)
    }
}

impl Runtime<'_> {
    /// `String(value)` and `new String(value)`.
    pub(crate) fn construct_string(
        &self,
        args: &[R],
        construct: bool,
        offset: usize,
        new_target: Option<&R>,
    ) -> Result<R, Error> {
        let text = match args.first() {
            None => R::text(""),
            Some(R::Symbol(_)) if construct => {
                return Err(crate::interpreter::symbol_string_error());
            }
            Some(R::Symbol(symbol)) => symbol.symbol_text()?,
            Some(value @ R::Object(object)) => {
                // The compiler converts an argument that is written at the
                // call, hooks and all. An object that arrives here came through
                // a call the compiler cannot see, such as `[x].map(String)`,
                // and its script methods cannot run from inside this one.
                match value.intrinsic_string()? {
                    Some(text) => text,
                    None if object.has_custom_to_string()?
                        || object.has_to_primitive()?
                        || (value.is_array() && object.has("join".into())?) =>
                    {
                        return Err(Error::Unsupported {
                            offset,
                            opcode: "Symbol.toPrimitive",
                        });
                    }
                    None => value.to_js_string(),
                }
            }
            Some(value) => value.to_js_string(),
        };
        if construct {
            let derived = self.realm().derived_prototype(new_target, |p| p.string)?;
            self.realm().box_text(&text, offset, derived.as_ref())
        } else {
            Ok(text)
        }
    }

    /// `new String(value)` / derived `super(value)` / `Reflect.construct`
    /// after `text` has been converted and `newTarget.prototype` has been read
    /// observably in a VM frame.
    pub(crate) fn derived_string(
        &self,
        text: &R,
        target: &R,
        prototype: &R,
        offset: usize,
    ) -> Result<R, Error> {
        let derived = match prototype {
            R::Object(object) if object.is_proxy() => return Err(super::proxy::unsupported()),
            R::Object(object) => object.clone(),
            _ => self
                .realm()
                .root(self.realm().constructor_roots(target)?.string)?,
        };
        self.realm().box_text(text, offset, Some(&derived))
    }

    /// `ToObject` of a string.
    pub(crate) fn box_string(&self, text: &R, offset: usize) -> Result<R, Error> {
        self.realm().box_text(text, offset, None)
    }

    /// The `String` function object.
    pub(crate) fn string_object(&self) -> Result<R, Error> {
        self.realm().string_constructor_value()
    }
}

#[cfg(test)]
mod tests {
    use crate::compiler::compile;

    fn run(source: &str) -> String {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .execute_value(50_000_000)
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
            .to_string()
    }

    #[test]
    fn wrappers_of_strings_are_collected_when_dropped() {
        // Each wrapper holds a string cell per character. A bounded loop of
        // short-lived ones must not keep the heap growing.
        let source = "var total = 0; for (var i = 0; i < 300; i++) { \
            var w = new String('abcdefghij'.repeat(10)); total += w.length + w[99].length; } total";
        assert_eq!(run(source), "30300");
    }

    #[test]
    fn the_empty_string_has_a_length_and_no_characters() {
        assert_eq!(
            run(
                "var w = new String(''); [w.length, Object.keys(w).length, Object.getOwnPropertyNames(w).join(), w[0], Object.isFrozen(Object.preventExtensions(w))].join('|')"
            ),
            "0|0|length||true"
        );
    }

    #[test]
    fn a_character_past_the_end_is_an_ordinary_property() {
        assert_eq!(
            run(
                "var w = new String('ab'); w[2] = 'c'; w[7] = 'q'; [w[2], w[7], w.length, Object.keys(w).join()].join('|')"
            ),
            "c|q|2|0,1,2,7"
        );
    }

    #[test]
    fn a_character_cannot_be_deleted_or_redefined() {
        assert_eq!(
            run(
                "var w = new String('ab'); [delete w[0], delete w.length, Reflect.defineProperty(w, 0, {value: 'q'}), Reflect.defineProperty(w, 0, {value: 'a'})].join()"
            ),
            "false,false,false,true"
        );
    }
}
