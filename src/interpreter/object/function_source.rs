// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Function source behavior adapted
// from WebKit Source/JavaScriptCore/runtime/FunctionPrototype.cpp.
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2022 Apple Inc. All rights reserved.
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
// Function dispatch also follows WebKit runtime/JSFunction.cpp.
/*
 *  Copyright (C) 1999-2002 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2023 Apple Inc. All rights reserved.
 *  Copyright (C) 2007 Cameron Zwarich (cwzwarich@uwaterloo.ca)
 *  Copyright (C) 2007 Maks Orlovich
 *  Copyright (C) 2015 Canon Inc. All rights reserved.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Library General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Library General Public License for more details.
 *
 *  You should have received a copy of the GNU Library General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to
 *  the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 *  Boston, MA 02110-1301, USA.
 *
 */

use super::*;

pub(super) struct Source {
    pub(super) text: Rc<[u16]>,
    pub(super) span: std::ops::Range<usize>,
}

impl Realm {
    pub(super) fn capture_native_name(&self, id: Value) -> Result<(), Error> {
        if let Some(name) = self
            .space
            .get_own_property(id, &"name".into())
            .map_err(|_| Error::Heap)?
            .and_then(|p| p.value().copied())
            && let Some(text) = self.strings.borrow().get(&name)
        {
            self.native_names.borrow_mut().insert(id, text.clone());
        }
        Ok(())
    }
}

impl Runtime<'_> {
    // The intrinsic checks its receiver without looking up name, prototype,
    // or conversion hooks. In particular a callable proxy must not run traps.
    pub(crate) fn function_to_string(&self, receiver: &R, site: Site<'_>) -> Result<R, Error> {
        if let R::Object(function) = receiver
            && function.is_callable()?
        {
            return function.function_text().ok_or(Error::Unsupported {
                offset: site.offset,
                opcode: "Function.prototype.toString",
            });
        }
        Err(self.throw_type_error("Type error", site))
    }
}

impl ObjectRef {
    // A context can represent the intrinsic after evaluation, but not a
    // script-modified function object. Check descriptors without invoking
    // script. No ObjectRef or execution state escapes into the C heap.
    pub(crate) fn pristine_function_to_string(&self) -> bool {
        if self.host_constructor() != Some(HostConstructor::Builtin(BuiltinFrame::FunctionToString))
        {
            return false;
        }
        let realm = &self.0.realm;
        let Some(roots) = realm.prototypes.get() else {
            return false;
        };
        let id = self.identity();
        let original = |key: &str, expected: R| {
            self.own_data_property(&key.into()).is_ok_and(|p| {
                !p.writable && !p.enumerable && p.configurable && p.value == expected
            })
        };
        realm.space.get_prototype_of(id).ok() == Some(Some(roots.function_prototype))
            && realm.space.is_extensible(id).unwrap_or(false)
            && self
                .own_keys()
                .is_ok_and(|keys| keys == [PropertyKey::from("length"), PropertyKey::from("name")])
            && original("length", Word::from_u32(0).into())
            && original("name", R::text("toString"))
    }

    // Host-only conversions cannot enter script. Prove that the visible
    // method is the intrinsic before taking this shortcut. A shadowing
    // accessor must never run here, and a deleted method must stay deleted.
    pub(in crate::interpreter) fn intrinsic_function_string(&self) -> Result<Option<R>, Error> {
        if self.is_proxy() || self.has_to_primitive()? {
            return Ok(None);
        }
        let realm = &self.0.realm;
        let key = PropertyKey::from("toString");
        let mut cursor = Some(self.identity());
        while let Some(id) = cursor {
            match realm
                .space
                .get_own_property(id, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    if realm.host_constructors.borrow().get(&value)
                        == Some(&HostConstructor::Builtin(BuiltinFrame::ObjectToString))
                    {
                        break;
                    }
                    if let R::Object(method) = realm.load(value)?
                        && method.host_constructor()
                            == Some(HostConstructor::Builtin(BuiltinFrame::FunctionToString))
                    {
                        return Ok(self.function_text());
                    }
                    return Ok(None);
                }
                Some(Property::Accessor { .. }) => return Ok(None),
                None => cursor = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?,
            }
        }
        let runtime = Runtime::new(realm);
        if !runtime.inherits_object_prototype(self)? {
            return Ok(None);
        }
        Ok(Some(match self.string_tag()? {
            Some(tag) => R::text("[object ").concat(&tag)?.concat(&R::text("]"))?,
            None => R::text("[object Function]"),
        }))
    }

    fn script_function_text(&self) -> Option<R> {
        let index = self.callback_info()?.index;
        let sources = self.0.realm.function_sources.borrow();
        let source = sources.get(&index)?;
        let units = source.text.get(source.span.clone())?;
        (units.len() <= crate::interpreter::HOST_STRING_LIMIT).then(|| R::String(units.into()))
    }

    /// Never consult mutable properties, follow a proxy target, or expose
    /// the source of the function wrapped by a bound function.
    fn function_text(&self) -> Option<R> {
        if self.callback_info().is_some() {
            return self.script_function_text();
        }
        if self.is_wasm_function() {
            return self.wasm_display().map(|s| R::text(&s));
        }
        if let Some(target) = self.embedding_class_target() {
            return target.function_text();
        }
        // A C constructor object is not a function and has no source.
        if self.is_uncallable_embedded() {
            return None;
        }
        let label = if self.proxy_callable(false) {
            R::text("ProxyObject")
        } else if let Some((_, CollectionFunction::FunctionReflection { key, .. })) =
            self.collection_function()
        {
            // The native accessors print the property name alone.
            R::text(key)
        } else if let Some((_, CollectionFunction::RegExpLegacyAccessor { .. })) =
            self.collection_function()
            && let Some(StoredString::Flat(name)) =
                self.0.realm.native_names.borrow().get(&self.identity())
        {
            // So do the legacy `RegExp` ones, whose names begin `get ` or `set `.
            R::String(name.iter().copied().skip(4).collect::<Vec<_>>().into())
        } else if let Some(name) = self.0.realm.native_names.borrow().get(&self.identity()) {
            match name {
                StoredString::Flat(s) => R::String(s.clone()),
                StoredString::Rope(s) => R::Rope(s.clone()),
            }
        } else if self.is_revoker() || self.promise_function().is_some() {
            // Resolver functions are allocated after global initialization.
            R::text("")
        } else {
            return None;
        };
        R::text("function ")
            .concat(&label)
            .ok()?
            .concat(&R::text("() {\n    [native code]\n}"))
            .ok()
    }
}
