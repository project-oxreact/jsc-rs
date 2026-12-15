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

use super::primitive_objects::Primitive;
use super::*;
use crate::interpreter::{Error, HOST_STRING_LIMIT, PrototypeKind, RuntimeValue as R, Word};
use crate::property::{Descriptor, Property, PropertyKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectPrototypeMethod {
    HasOwnProperty,
    IsPrototypeOf,
    PropertyIsEnumerable,
    DefineGetter,
    DefineSetter,
    LookupGetter,
    LookupSetter,
    /// Whether a lookup must run traps, and so loop in the frame.
    LookupNeedsTraps,
    /// The accessor half of a descriptor object, for that loop.
    DescriptorGetter,
    DescriptorSetter,
}

impl ObjectPrototypeMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "hasOwnProperty" => Self::HasOwnProperty,
            "isPrototypeOf" => Self::IsPrototypeOf,
            "propertyIsEnumerable" => Self::PropertyIsEnumerable,
            "__defineGetter__" => Self::DefineGetter,
            "__defineSetter__" => Self::DefineSetter,
            "__lookupGetter__" => Self::LookupGetter,
            "__lookupSetter__" => Self::LookupSetter,
            _ => return None,
        })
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

        if let R::Object(proxy) = receiver
            && proxy.is_proxy()
        {
            return match method {
                ObjectPrototypeMethod::HasOwnProperty => proxy.proxy_has_own(args, site),
                // The reference reads the descriptor, which runs a script's
                // getter at a class's name. A class proxy does not ask for
                // the value otherwise.
                ObjectPrototypeMethod::PropertyIsEnumerable => {
                    let key = self.property_key(argument(args, 1), site)?;
                    let source = proxy.embedding_listed_source()?;
                    let holder = source.embedding_class_target().unwrap_or(source);
                    if self.realm.class_current(holder.identity(), &key)?.is_some() {
                        return Ok(Word::FALSE.into());
                    }
                    proxy.proxy_enumerable(args, site)
                }
                ObjectPrototypeMethod::DefineGetter => {
                    self.define_accessor(receiver, args, site, false)
                }
                ObjectPrototypeMethod::DefineSetter => {
                    self.define_accessor(receiver, args, site, true)
                }
                ObjectPrototypeMethod::LookupNeedsTraps => {
                    let key = self.property_key(argument(args, 1), site)?;
                    Ok(Word::from_bool(!self.class_static_name(proxy.0.id, &key)?).into())
                }
                // A class's static function is not an accessor, whatever a
                // script has put there, and asking runs no script.
                ObjectPrototypeMethod::LookupGetter | ObjectPrototypeMethod::LookupSetter => {
                    let key = self.property_key(argument(args, 1), site)?;
                    if self.class_static_name(proxy.0.id, &key)? {
                        Ok(Word::UNDEFINED.into())
                    } else {
                        Err(unsupported(site))
                    }
                }
                ObjectPrototypeMethod::IsPrototypeOf
                | ObjectPrototypeMethod::DescriptorGetter
                | ObjectPrototypeMethod::DescriptorSetter => Err(unsupported(site)),
            };
        }
        match method {
            ObjectPrototypeMethod::HasOwnProperty => self.has_own_property(receiver, args, site),
            ObjectPrototypeMethod::IsPrototypeOf => self.is_prototype_of(receiver, args, site),
            ObjectPrototypeMethod::PropertyIsEnumerable => {
                self.property_is_enumerable(receiver, args, site)
            }
            ObjectPrototypeMethod::DefineGetter => {
                self.define_accessor(receiver, args, site, false)
            }
            ObjectPrototypeMethod::DefineSetter => self.define_accessor(receiver, args, site, true),
            ObjectPrototypeMethod::LookupGetter => {
                self.lookup_accessor(receiver, args, site, false)
            }
            ObjectPrototypeMethod::LookupSetter => self.lookup_accessor(receiver, args, site, true),
            ObjectPrototypeMethod::LookupNeedsTraps => {
                let needs = match receiver {
                    R::Object(object) if self.realm.space.has_proxies() => {
                        let key = self.property_key(argument(args, 1), site)?;
                        match object.prototype_proxy_before(&key)? {
                            Some(proxy) => !self.class_static_name(proxy.0.id, &key)?,
                            None => false,
                        }
                    }
                    _ => false,
                };
                Ok(Word::from_bool(needs).into())
            }
            ObjectPrototypeMethod::DescriptorGetter => self.descriptor_half(receiver, "get"),
            ObjectPrototypeMethod::DescriptorSetter => self.descriptor_half(receiver, "set"),
        }
    }

    /// `Object.prototype.toString` with the builtin tag already inferred and
    /// the `Symbol.toStringTag` value already read through the ordinary `Get`.
    /// The caller reads the tag after inferring the builtin tag, so an
    /// `IsArray` refusal precedes any tag trap.
    pub(crate) fn object_prototype_to_string(
        &self,
        receiver: &R,
        tag: &R,
        builtin: &R,
        _site: Site<'_>,
    ) -> Result<R, Error> {
        if let R::Scalar(word) = receiver {
            if word.is_undefined() {
                return Ok(R::text("[object Undefined]"));
            }
            if word.is_null() {
                return Ok(R::text("[object Null]"));
            }
        }
        if tag.is_string_like() {
            let tag = tag.intrinsic_string()?.ok_or(Error::Heap)?;
            return R::text("[object ").concat(&tag)?.concat(&R::text("]"));
        }
        let tag = builtin.intrinsic_string()?.ok_or(Error::Heap)?;
        R::text("[object ").concat(&tag)?.concat(&R::text("]"))
    }

    /// Infer the builtin tag before `Symbol.toStringTag` is read. A proxy is
    /// an Array exactly when the spec `IsArray` walk finds one, is a Function
    /// exactly when its target is callable, and has none of the other builtin
    /// slots the target may have.
    pub(crate) fn object_prototype_builtin_tag(&self, receiver: &R) -> Result<R, Error> {
        Ok(R::text(&Self::builtin_tag(receiver)?))
    }

    fn builtin_tag(receiver: &R) -> Result<String, Error> {
        Ok(match receiver {
            R::String(_) | R::Rope(_) => "String".to_owned(),
            // BigInt has no builtin tag: its name comes from @@toStringTag.
            R::BigInt(_) => "Object".to_owned(),
            R::Scalar(word) if word.is_boolean() => "Boolean".to_owned(),
            R::Scalar(_) => "Number".to_owned(),
            R::Symbol(_) => "Object".to_owned(),
            R::RegExp { .. } => "RegExp".to_owned(),
            R::Object(object) => {
                if object.is_proxy() {
                    if object.proxy_is_array_with_revoked(
                        "Object.prototype.toString cannot be called on a Proxy that has been revoked",
                    )? {
                        "Array".to_owned()
                    } else if object.proxy_callable(false) {
                        "Function".to_owned()
                    } else {
                        "Object".to_owned()
                    }
                } else if object.is_callback() {
                    "Function".to_owned()
                } else if object.is_array()? {
                    "Array".to_owned()
                } else if object.is_arguments() {
                    "Arguments".to_owned()
                } else if object.date_value().is_some() {
                    "Date".to_owned()
                } else if object.is_regexp() {
                    "RegExp".to_owned()
                } else if object.has_typed_intrinsics() {
                    // The tag of a buffer or a view comes from the @@toStringTag of its
                    // prototype chain, so a replaced prototype loses it.
                    "Object".to_owned()
                } else if object.is_shared_buffer() {
                    "SharedArrayBuffer".to_owned()
                } else if object.is_array_buffer() {
                    "ArrayBuffer".to_owned()
                } else if object.is_data_view() {
                    "DataView".to_owned()
                } else if let Some(view) = object.typed_array_view() {
                    format!("{}Array", view.element_type().name())
                } else if let Some((primitive, _)) = object.boxed_value() {
                    match primitive {
                        Primitive::Number => "Number".to_owned(),
                        Primitive::Boolean => "Boolean".to_owned(),
                        Primitive::String => "String".to_owned(),
                        Primitive::BigInt => "Object".to_owned(),
                    }
                } else if object.is_error() {
                    "Error".to_owned()
                } else {
                    "Object".to_owned()
                }
            }
        })
    }

    /// Where ordinary method lookup starts for this receiver.
    fn method_start(&self, receiver: &R, site: Site<'_>) -> Result<Value, Error> {
        match receiver {
            R::Object(object) => Ok(object.0.id),
            R::String(_) | R::Rope(_) | R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => self
                .realm
                .primitive_prototype(receiver)
                .map_err(|_| unsupported(site)),
            R::RegExp { .. } => Err(unsupported(site)),
        }
    }

    /// In shell realms the element method is a real property. Only bypass
    /// its call for strings with both intrinsic data properties intact.
    pub(crate) fn array_locale_lookup(
        &self,
        receiver: &R,
        key: &R,
        site: Site<'_>,
    ) -> Result<bool, Error> {
        let realm = &self.realm;
        if !receiver.is_string_like() {
            return Ok(true);
        }
        let string = self.method_start(receiver, site)?;
        let object = realm.prototypes()?.object;
        let space = &realm.space;
        if space.get_prototype_of(string).map_err(|_| Error::Heap)? != Some(object)
            || space
                .get_own_property(string, &key.key()?)
                .map_err(|_| Error::Heap)?
                .is_some()
        {
            return Ok(true);
        }
        let Some(Property::Data { value: locale, .. }) = space
            .get_own_property(object, &key.key()?)
            .map_err(|_| Error::Heap)?
        else {
            return Ok(true);
        };
        let Some(Property::Data { value: text, .. }) = space
            .get_own_property(string, &"toString".into())
            .map_err(|_| Error::Heap)?
        else {
            return Ok(true);
        };
        Ok(realm.host_constructors.borrow().get(&locale)
            != Some(&HostConstructor::Builtin(
                BuiltinFrame::ObjectToLocaleString,
            ))
            || !realm.is_primitive_method(text, primitive_objects::PrimitiveMethod::StringToString))
    }

    /// Check for a concrete property before dispatching a virtual intrinsic.
    /// Stop at the intrinsic's prototype. If it is unreachable, use
    /// ordinary lookup so a missing method fails after argument evaluation.
    pub(crate) fn has_method(
        &self,
        receiver: &R,
        key: &R,
        home: Option<PrototypeKind>,
        site: Site<'_>,
    ) -> Result<bool, Error> {
        // A proxy that the lookup would reach on the prototype chain sees the
        // read, so no stand-in may skip it.
        let mut owned_key: Option<PropertyKey> = None;
        if let R::Object(object) = receiver
            && self.realm.space.has_proxies()
            && !object.is_proxy()
        {
            let k = owned_key.insert(key.key()?);
            if object.prototype_proxy_before(k)?.is_some() {
                return Ok(true);
            }
        }
        // Fast zero-allocation ASCII matcher for flat UTF-16 string keys
        // (the common case for compiled property/method names).
        let flat_units: Option<&[u16]> = match key {
            R::String(units) => Some(units.as_ref()),
            _ => None,
        };
        let mut key_is = |name: &str| -> Result<bool, Error> {
            if let Some(units) = flat_units {
                return Ok(units.len() == name.len()
                    && units
                        .iter()
                        .zip(name.bytes())
                        .all(|(&u, b)| u == u16::from(b)));
            }
            let k = match &owned_key {
                Some(k) => k,
                None => owned_key.insert(key.key()?),
            };
            Ok(k.as_string().is_some_and(|units| {
                units.len() == name.len()
                    && units
                        .iter()
                        .zip(name.bytes())
                        .all(|(&u, b)| u == u16::from(b))
            }))
        };
        // `sort`, `toSorted`, `reverse`, `toReversed`, `fill` and `copyWithin` are functions of
        // `Array.prototype` like any other: a call finds
        // them by [[Get]] on the receiver, so an override, a deletion and a proxy trap are
        // all seen by the call and never by a stand-in for the original. On `null` that read
        // is the `TypeError` of the engine.
        if home == Some(PrototypeKind::Array) {
            for name in [
                "sort",
                "toSorted",
                "reverse",
                "toReversed",
                "fill",
                "copyWithin",
                "forEach",
                "find",
                "findIndex",
                "findLast",
                "findLastIndex",
                "some",
                "every",
                "reduce",
                "reduceRight",
                "map",
                "filter",
                "splice",
            ] {
                if key_is(name)? {
                    return Ok(true);
                }
            }
        }
        // `push`, `pop`, `shift` and `unshift` of an array stay a host step while the property that
        // the call finds is the original function and the array is an ordinary one; a function that
        // is anything else is called. Nothing else has a virtual one: a proxy, an object that is
        // not an array and a primitive read the property like any other, and an absent one is the
        // `TypeError` of the call.
        if home == Some(PrototypeKind::Array) {
            let mut builtin = None;
            for (candidate, kind) in [
                ("push", ArrayBuiltin::Push),
                ("pop", ArrayBuiltin::Pop),
                ("shift", ArrayBuiltin::Shift),
                ("unshift", ArrayBuiltin::Unshift),
            ] {
                if key_is(candidate)? {
                    builtin = Some(kind);
                    break;
                }
            }
            if let Some(builtin) = builtin {
                return match receiver {
                    R::Object(array) if array.has_array_storage() => {
                        self.array_mutator_uses_function(array, builtin)
                    }
                    _ => Ok(true),
                };
            }
        }
        // A typed array and a string have no `flat` or `flatMap`: the property is read, and an
        // absent one is the `TypeError` of the call.
        if home == Some(PrototypeKind::Array)
            && (key_is("flat")? || key_is("flatMap")?)
            && (receiver.is_string_like() || matches!(receiver, R::Object(o) if o.is_typed()))
        {
            return Ok(true);
        }
        // `indexOf`, `lastIndexOf`, `includes`, `with` and `toSpliced` are functions of the realm too. Strings and the
        // views and collections that have methods of their own keep their lookups; an array, an
        // ordinary object and a number read the property like any other call, and an absent one
        // is the `TypeError` of the call.
        if home == Some(PrototypeKind::Array)
            && (key_is("indexOf")?
                || key_is("lastIndexOf")?
                || key_is("includes")?
                || key_is("with")?
                || key_is("toSpliced")?
                || key_is("flat")?
                || key_is("flatMap")?)
            && match receiver {
                R::Object(object) => {
                    object.has_array_storage()
                        || (!object.is_typed()
                            && !object.is_proxy()
                            // A `String` object keeps the methods of strings.
                            && !object.is_string_wrapper()
                            && receiver.collection_kind().is_none()
                            && receiver.date_value().is_none())
                }
                R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => true,
                _ => false,
            }
        {
            return Ok(true);
        }
        // `entries`, `keys` and `values` of an array are functions of `Array.prototype` that a call
        // finds by [[Get]]: one that was deleted is the `TypeError` of the call, and no iterator.
        if home.is_none()
            && receiver.is_array()
            && (key_is("entries")? || key_is("keys")? || key_is("values")?)
        {
            return Ok(true);
        }
        // `slice` and `concat` are shared with strings (and `slice` with typed views), whose virtual
        // method stays: only an
        // array finds the function of `Array.prototype` without looking, and a call on `null`
        // reads the property and fails as any other.
        if home == Some(PrototypeKind::Array)
            && (receiver.is_array() || is_nullish(receiver))
            && (key_is("slice")? || key_is("concat")?)
        {
            return Ok(true);
        }
        if is_nullish(receiver) {
            // Let the ordinary property read throw at the member expression
            // before any arguments run, even for a virtual method name.
            return Ok(true);
        }
        // Every realm has real Object.prototype queries and valueOf. Shell realms have real
        // string conversions too. Deleting the last one must leave a missing method,
        // even on primitive receivers.
        if home == Some(PrototypeKind::Object) {
            let conversions: &[&str] = if self.realm.globals.shell.get() {
                &["toString", "toLocaleString"]
            } else {
                &[]
            };
            for name in [
                "valueOf",
                "hasOwnProperty",
                "isPrototypeOf",
                "propertyIsEnumerable",
                "__defineGetter__",
                "__defineSetter__",
                "__lookupGetter__",
                "__lookupSetter__",
            ]
            .iter()
            .chain(conversions)
            {
                if key_is(name)? {
                    return Ok(true);
                }
            }
        }
        // A proxy has no virtual join. Even a callable proxy without
        // a get trap must use Get and fall back to its own builtin tag.
        if home == Some(PrototypeKind::Array)
            && matches!(receiver, R::Object(proxy) if proxy.is_proxy())
            && key_is("join")?
        {
            return Ok(true);
        }
        // A trap requires an ordinary Get. With no trap we may inspect
        // the target's descriptors, but the receiver remains the proxy:
        // it cannot use an ordinary object's default conversion shortcut.
        let mut forwarded = None;
        let mut remaining = proxy::MAX_PROXY_CHAIN;
        while let R::Object(proxy) = forwarded.as_ref().unwrap_or(receiver)
            && proxy.is_proxy()
        {
            remaining = remaining.checked_sub(1).ok_or(Error::StackOverflow)?;
            if (proxy.proxy_callable(false)
                || home == Some(PrototypeKind::Object)
                || (home == Some(PrototypeKind::Array)
                    && (proxy.proxy_is_array()? || proxy.inherits_array_prototype()?)))
                && let Some(target) = proxy.untrapped("get")?
            {
                forwarded = Some(R::Object(target));
            } else {
                return Ok(true);
            }
        }
        let receiver = forwarded.as_ref().unwrap_or(receiver);
        let start = self.method_start(receiver, site)?;
        let space = &self.realm.space;
        let key = key.key()?;
        // Below a proxy only its traps know the property: read it.
        let mut step = Some(start);
        while let Some(id) = step {
            if space.proxy_slots(id).is_ok_and(|slots| slots.is_some()) {
                return Ok(true);
            }
            step = space
                .get_prototype_of(id)
                .map_err(|error| self.fail(error, site))?;
        }
        // A bound function inherits real call/apply methods. When that
        // prototype is replaced a missing method must stay missing.
        // A C class instance inherits them only from its class's chain.
        if matches!(receiver,R::Object(o) if o.is_bound() || o.class_hook().is_some())
            && (key == PropertyKey::from("call") || key == PropertyKey::from("apply"))
        {
            return Ok(true);
        }
        let root = match home {
            Some(PrototypeKind::Object) => self.realm.prototypes()?.object,
            Some(PrototypeKind::Array) if receiver.is_array() => self.realm.prototypes()?.array,
            _ => {
                // Real String.prototype methods shared by name with Array/TypedArray
                // must never fall back to a virtual string method when deleted.
                if [
                    "at",
                    "concat",
                    "slice",
                    "indexOf",
                    "lastIndexOf",
                    "includes",
                ]
                .iter()
                .any(|name| key == PropertyKey::from(*name))
                    && (receiver.is_string_like()
                        || matches!(receiver, R::Object(o) if o.is_string_wrapper()))
                {
                    return Ok(true);
                }
                let found = space
                    .has_property(start, &key)
                    .map_err(|error| self.fail(error, site))?;
                // A deleted iterator method must not dispatch to an
                // unrelated virtual Array method with the same name.
                return Ok(found
                    || (home == Some(PrototypeKind::Array)
                        && matches!(receiver, R::Object(_))
                        && self.realm.inherits_iterator(start)?));
            }
        };
        let mut cursor = Some(start);
        while let Some(step) = cursor {
            if space
                .get_own_property(step, &key)
                .map_err(|error| self.fail(error, site))?
                .is_some()
            {
                // Array.prototype.toString is virtual. Ordinary objects
                // must call the actual function so @@toStringTag getters
                // run in a VM frame and can throw or reenter the engine.
                return Ok(true);
            }
            // Virtual methods also exist on the corresponding prototype
            // from another global, after checking its concrete overrides.
            if step == root
                || self
                    .realm
                    .globals
                    .roots
                    .borrow()
                    .iter()
                    .any(|roots| match home {
                        Some(PrototypeKind::Object) => step == roots.object,
                        Some(PrototypeKind::Array) => step == roots.array,
                        _ => false,
                    })
            {
                // Every method of `Array.prototype` is a function of the realm. One that is no
                // longer there is absent: the lookup goes on, and an absent one is the
                // `TypeError` of the call.
                return Ok(home == Some(PrototypeKind::Array));
            }
            cursor = space
                .get_prototype_of(step)
                .map_err(|error| self.fail(error, site))?;
        }
        Ok(true)
    }

    /// Whether `regexp.test` still reads this realm's own function from its
    /// `RegExp.prototype`, so the call can run inline. Nothing is invoked.
    pub(crate) fn pristine_regexp_test(&self, regexp: &ObjectRef) -> Result<bool, Error> {
        let home = self.realm.prototypes()?.regexp;
        let key = PropertyKey::from("test");
        let mut cursor = Some(regexp.identity());
        while let Some(id) = cursor {
            if id == home {
                return Ok(self.realm.root(id)?.pristine_regexp_method(&key));
            }
            // A proxy or an override on the way takes the ordinary call.
            if !matches!(self.realm.space.get_own_property(id, &key), Ok(None)) {
                break;
            }
            cursor = self
                .realm
                .space
                .get_prototype_of(id)
                .map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }

    fn has_own_property(&self, receiver: &R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let key = self.property_key(argument(args, 1), site)?;
        let found = match receiver {
            R::Object(object) => match object.typed_own_element(&key) {
                Some(element) => element,
                None => self
                    .realm
                    .space
                    .has_own_property(object.0.id, &key)
                    .map_err(|error| self.fail(error, site))?,
            },
            R::String(_) | R::Rope(_) => {
                let units = receiver.try_string_units(HOST_STRING_LIMIT)?;
                string_own_property(&key, &units)
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => false,
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        Ok(Word::from_bool(found).into())
    }

    /// Whether `id`, or the class object behind it, holds a static function
    /// of a C class at `key`. A proxy without the traps which would answer
    /// is its target's.
    fn class_static_name(&self, id: Value, key: &PropertyKey) -> Result<bool, Error> {
        let space = &self.realm.space;
        let id = if space.proxy_slots(id).map_err(|_| Error::Heap)?.is_some() {
            self.realm.root(id)?.embedding_listed_source()?.identity()
        } else {
            id
        };
        let id = match space.proxy_slots(id).map_err(|_| Error::Heap)? {
            Some(slots)
                if space
                    .get_own_property(slots.handler, &"\0class".into())
                    .map_err(|_| Error::Heap)?
                    .is_some() =>
            {
                slots.target
            }
            _ => id,
        };
        Ok(space
            .class_function(id, key)
            .map_err(|_| Error::Heap)?
            .is_some())
    }

    fn property_is_enumerable(&self, receiver: &R, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let key = self.property_key(argument(args, 1), site)?;
        let enumerable = match receiver {
            R::Object(object) => match object.typed_own_element(&key) {
                Some(element) => element,
                None => {
                    let own = self
                        .realm
                        .space
                        .get_own_property(object.0.id, &key)
                        .map_err(|error| self.fail(error, site))?;
                    // The descriptor is read, so a script's getter at a
                    // class's name runs here.
                    self.realm.class_current(object.0.id, &key)?;
                    own.is_some_and(|property| property.enumerable())
                }
            },
            R::String(_) | R::Rope(_) => {
                let units = receiver.try_string_units(HOST_STRING_LIMIT)?;
                key.array_index()
                    .is_some_and(|index| (index as usize) < units.len())
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => false,
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        Ok(Word::from_bool(enumerable).into())
    }

    /// The `get` or `set` of a fresh descriptor object. A data descriptor has
    /// neither, and an inherited one does not count.
    fn descriptor_half(&self, descriptor: &R, half: &str) -> Result<R, Error> {
        let R::Object(object) = descriptor else {
            return Err(Error::Property);
        };
        match self
            .realm
            .space
            .get_own_property(object.0.id, &PropertyKey::from(half))
            .map_err(|_| Error::Heap)?
        {
            Some(Property::Data { value, .. }) => self.realm.load(value).map_err(|_| Error::Heap),
            _ => Ok(UNDEFINED),
        }
    }

    /// `__defineGetter__` and `__defineSetter__`. The frame has already
    /// converted the receiver, checked the function before the key and run
    /// ToPropertyKey with hooks; this step defines the one accessor half with
    /// native enumerable/configurable flags. A proxy runs `defineProperty`.
    fn define_accessor(
        &self,
        receiver: &R,
        args: &[R],
        site: Site<'_>,
        setter: bool,
    ) -> Result<R, Error> {
        let function = argument(args, 2);
        if !matches!(function, R::Object(f) if f.is_callable()?) {
            let message = if setter {
                "invalid setter usage"
            } else {
                "invalid getter usage"
            };
            return Err(self.throw_type_error(message, site));
        }
        let R::Object(function) = function else {
            unreachable!("a callable getter or setter is an object")
        };
        let key = self.property_key(argument(args, 1), site)?;
        let object = match receiver {
            R::Object(object) => object,
            // A definition on a temporary wrapper is unobservable. A String
            // wrapper has properties of its own that could refuse it.
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => return Ok(UNDEFINED),
            _ => return Err(unsupported(site)),
        };
        let descriptor = if setter {
            Descriptor::accessor(None, Some(function.identity()), Some(true), Some(true))
        } else {
            Descriptor::accessor(Some(function.identity()), None, Some(true), Some(true))
        };
        let forwarded;
        let destination = if object.is_proxy() {
            forwarded = object.proxy_definition_target(key.clone(), &descriptor, false)?;
            &forwarded
        } else {
            object
        };
        super::define_property::define_one(self, destination.0.id, &key, &descriptor, site, false)?;
        Ok(UNDEFINED)
    }

    /// The first property `key` in the receiver's prototype chain decides the
    /// answer: an accessor yields its getter or setter, a data property yields
    /// `undefined`. Primitive receivers start at their real wrapper prototype;
    /// a string's own `length` and characters are data properties.
    fn lookup_accessor(
        &self,
        receiver: &R,
        args: &[R],
        site: Site<'_>,
        setter: bool,
    ) -> Result<R, Error> {
        let key = self.property_key(argument(args, 1), site)?;
        let undefined = R::Scalar(Word::UNDEFINED);
        let start = match receiver {
            R::Object(object) => {
                if object.is_proxy() {
                    return Err(unsupported(site));
                }
                if object.typed_own_element(&key) == Some(true) {
                    return Ok(undefined);
                }
                Some(object.0.id)
            }
            R::String(_) | R::Rope(_) => {
                let units = receiver.try_string_units(HOST_STRING_LIMIT)?;
                if key == PropertyKey::from("length")
                    || key
                        .array_index()
                        .is_some_and(|index| (index as usize) < units.len())
                {
                    return Ok(undefined);
                }
                Some(self.realm.prototypes()?.string)
            }
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => {
                Some(self.realm.primitive_prototype(receiver)?)
            }
            R::RegExp { .. } => return Err(unsupported(site)),
        };
        let space = &self.realm.space;
        let mut current = start;
        while let Some(id) = current {
            if self.class_static_name(id, &key)? {
                return Ok(undefined);
            }
            // A primitive's chain is not walked in the frame.
            if space.proxy_slots(id).map_err(|_| Error::Heap)?.is_some() {
                return Err(unsupported(site));
            }
            if let Some(property) = space
                .get_own_property(id, &key)
                .map_err(|error| self.fail(error, site))?
            {
                return match property {
                    Property::Accessor { get, set, .. } => {
                        let value = if setter { set } else { get };
                        self.realm.load(value).map_err(|_| Error::Heap)
                    }
                    Property::Data { .. } => Ok(undefined),
                };
            }
            current = space
                .get_prototype_of(id)
                .map_err(|error| self.fail(error, site))?;
        }
        Ok(undefined)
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
        let callee = site.callee_text();
        self.throw_type_error(
            &format!("{receiver} is not an object (evaluating '{callee}')"),
            site,
        )
    }

    pub(crate) fn not_callable(&self, site: Site<'_>, value: &R) -> Error {
        self.throw_type_error(&call_error_message(site, value), site)
    }
}

impl ObjectRef {
    // The ordinary intrinsic is safe for existing native conversion
    // paths. Inspect the descriptor, never invoke a getter speculatively.
    pub(super) fn has_custom_to_string(&self) -> Result<bool, Error> {
        self.has_custom_conversion("toString")
    }

    pub(crate) fn has_custom_value_of(&self) -> Result<bool, Error> {
        self.has_custom_conversion("valueOf")
    }

    fn has_custom_conversion(&self, name: &str) -> Result<bool, Error> {
        if self.is_proxy() {
            return Err(proxy::unsupported());
        }
        let realm = &self.0.realm;
        let mut cursor = Some(self.identity());
        let key = PropertyKey::from(name);
        while let Some(id) = cursor {
            // An inherited proxy can intercept Get even if the target
            // would have resolved to the intrinsic.
            if realm
                .space
                .proxy_slots(id)
                .map_err(|_| Error::Heap)?
                .is_some()
            {
                return Ok(true);
            }
            if let Some(property) = realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)?
            {
                return Ok(!realm.default_object_conversion(id, name, &property));
            }
            cursor = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }
}

impl Realm {
    pub(super) fn default_object_conversion(
        &self,
        id: Value,
        name: &str,
        property: &Property<Value>,
    ) -> bool {
        let frame = match name {
            "toString" => BuiltinFrame::ObjectToString,
            "valueOf" => BuiltinFrame::ObjectValueOf,
            _ => return false,
        };
        property.value().is_some_and(|value| {
            self.host_constructors.borrow().get(value) == Some(&HostConstructor::Builtin(frame))
                && self.globals.roots.borrow().iter().any(|p| p.object == id)
        })
    }

    pub(in crate::interpreter) fn call_error(
        self: &Rc<Self>,
        value: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        // A tagged call's expression span ends at its closing backtick.
        // There is no argument list to strip. Keep the exact UTF-16 source
        // in the diagnostic, including any unpaired surrogates.
        if site.text.last() == Some(&u16::from(b'`')) {
            let mut message = Vec::new();
            if let R::String(text) = value {
                message.push(u16::from(b'"'));
                message.extend_from_slice(text);
                message.push(u16::from(b'"'));
            } else {
                message.extend(value.diagnostic_text().encode_utf16());
            }
            message.extend(" is not a function (near '...".encode_utf16());
            message.extend_from_slice(site.text);
            message.extend("...')".encode_utf16());
            return self.exception("TypeError", R::String(message.into()));
        }
        self.exception("TypeError", R::text(&call_error_message(site, value)))
    }
}

// Calls synthesized by builtins (such as the cached next method of an
// iterator) have no callee expression. Formatting must never invoke user code.
fn call_error_message(site: Site<'_>, value: &R) -> String {
    if site.text.is_empty() {
        let description = value.diagnostic_text();
        return format!("{description} is not a function");
    }
    let callee = site.callee_text();
    let call = String::from_utf16_lossy(site.text);
    let description = match value {
        R::Symbol(_) => "a Symbol".to_owned(),
        R::Object(_) | R::RegExp { .. } => format!("an instance of {}", value.diagnostic_text()),
        _ => value.diagnostic_text(),
    };
    format!("{callee} is not a function. (In '{call}', '{callee}' is {description})")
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

impl R {
    /// Diagnostics inspect only internal brands and ordinary data descriptors.
    /// Neither a proxy trap nor a conversion hook may replace the original error.
    pub(super) fn diagnostic_text(&self) -> String {
        match self {
            R::String(units) => format!("\"{}\"", String::from_utf16_lossy(units)),
            R::Rope(rope) => match rope.flatten(HOST_STRING_LIMIT) {
                Ok(units) => format!("\"{}\"", String::from_utf16_lossy(&units)),
                Err(_) => "an instance of String".to_owned(),
            },
            R::Object(o) if o.is_proxy() => match o.embedding_class_target() {
                Some(target) => R::Object(target).diagnostic_text(),
                None => "ProxyObject".into(),
            },
            // `JSObjectMakeConstructor` objects are named by their class.
            R::Object(o) if o.is_uncallable_embedded() && o.string_tag_data().is_none() => {
                "CallbackConstructor".into()
            }
            R::Object(o) if o.is_callback() => "function".into(),
            R::Object(o) if o.is_symbol_wrapper() => "Symbol".into(),
            R::Object(o) if o.is_promise() => "Promise".into(),
            R::Object(o) => {
                let tag = Runtime::builtin_tag(self).unwrap_or_else(|_| "Object".into());
                if matches!(tag.as_str(), "Object" | "Error") {
                    let realm = &o.0.realm;
                    if let Ok(Some(proto)) = realm.space.get_prototype_of(o.0.id)
                        && let Ok(proto) = realm.root(proto)
                        && !proto.is_proxy()
                        && let Ok(constructor) = proto.own_data_property(&"constructor".into())
                        && let R::Object(function) = constructor.value
                        && function.is_callback()
                        && !function.is_proxy()
                        && let Ok(name) = function.own_data_property(&"name".into())
                        && let R::String(name) = name.value
                        && !name.is_empty()
                        && name.len() <= HOST_STRING_LIMIT
                        && String::from_utf16_lossy(&name) != "Object"
                    {
                        return String::from_utf16_lossy(&name);
                    }
                    // As JSObject::calculatedClassName, a plain object is then
                    // named by its `@@toStringTag` data property.
                    if tag == "Object"
                        && let Some(name) = o.string_tag_data()
                    {
                        return name;
                    }
                }
                tag
            }
            R::RegExp { .. } => "RegExp".into(),
            R::Scalar(_) | R::BigInt(_) | R::Symbol(_) => self.to_string(),
        }
    }
}

impl Site<'_> {
    /// The callee text before the final top-level argument list, matching the
    /// wording JavaScriptCore uses in "is not a function" errors.
    pub(crate) fn callee_text(self) -> String {
        let text = String::from_utf16_lossy(self.text);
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
        let callee = opened.map_or(&text[..], |index| &text[..index]);
        callee.strip_suffix("?.").unwrap_or(callee).to_owned()
    }
}

impl ObjectRef {
    /// The first `@@toStringTag` on the prototype chain, read as data only.
    fn string_tag_data(&self) -> Option<String> {
        let realm = &self.0.realm;
        let key = realm.well_known_key(symbols::WellKnown::ToStringTag).ok()?;
        let mut object = self.0.id;
        for _ in 0..HOST_PROTOTYPE_WALK_LIMIT {
            if realm.space.proxy_slots(object).ok()?.is_some() {
                return None;
            }
            if let Some(property) = realm.space.get_own_property(object, &key).ok()? {
                let crate::property::Property::Data { value, .. } = property else {
                    return None;
                };
                let R::String(name) = realm.load(value).ok()? else {
                    return None;
                };
                return (name.len() <= HOST_STRING_LIMIT).then(|| String::from_utf16_lossy(&name));
            }
            object = realm.space.get_prototype_of(object).ok()??;
        }
        None
    }
}

/// Longest prototype chain a diagnostic follows.
const HOST_PROTOTYPE_WALK_LIMIT: usize = 64;
