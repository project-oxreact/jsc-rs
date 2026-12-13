// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The validation order, key conversion and group insertion below are adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/builtins/ObjectConstructor.js
//     groupBy
//   Source/JavaScriptCore/builtins/MapConstructor.js
//     groupBy
//
// Both files are covered by the BSD 2-Clause license below. The BSD 3-Clause
// license above applies to the original jsc-rs work in this file; it does not
// replace or override the WebKit license terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/builtins/ObjectConstructor.js and
// Source/JavaScriptCore/builtins/MapConstructor.js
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

//! `Object.groupBy` and `Map.groupBy`: validation, null-prototype object
//! creation, key conversion and appending to each group's array. The callback
//! loop itself is emitted as bytecode by `compiler/group_by.rs`, so a script
//! callback runs in the enclosing VM frame and its exceptions unwind normally.
//!
//! # Limits
//!
//! The compiler invokes script conversion hooks for object groups.
//! Map grouping keeps the key itself. Unsupported intrinsic conversions
//! are rejected explicitly.

use super::*;
use crate::objects::CollectionKind;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

fn is_nullish(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined_or_null)
}

impl Runtime<'_> {
    /// `ToPropertyKey` for an own data-property key. String-hint conversion
    /// tries `toString` before `valueOf`, so an ordinary object with only
    /// `valueOf` still becomes the intrinsic `"[object Object]"`. A user
    /// `toString` or `valueOf` would need a script call, which this host path
    /// cannot make.
    pub(super) fn to_property_key(&self, value: &R, site: Site<'_>) -> Result<PropertyKey, Error> {
        let R::Object(object) = value else {
            if matches!(value, R::RegExp { .. }) {
                return Err(unsupported(site));
            }
            return value.in_key().map_err(|_| unsupported(site));
        };
        if object.date_value().is_some() || object.has_custom_to_string()? {
            return Err(unsupported(site));
        }
        if let Some(text) = value.intrinsic_string()? {
            let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
            return Ok(PropertyKey::string(units.into_owned()));
        }
        // Objects whose string form is not the intrinsic object tag need the
        // property or builtin machinery this host path cannot enter.
        if value.is_array()
            || object.is_callback()
            || object.is_arguments()
            || object.is_typed()
            || object.collection_kind().is_some()
        {
            return Err(unsupported(site));
        }
        if self.inherits_object_prototype(object)? {
            return Ok(PropertyKey::from(value.to_string()));
        }
        // With no `toString` in the chain, `ToPrimitive` would try `valueOf`.
        // Calling it needs script code; with neither method it has no default.
        if object.has("valueOf".into())? {
            return Err(unsupported(site));
        }
        Err(self.throw_type_error("No default value", site))
    }

    pub(in crate::interpreter) fn inherits_object_prototype(
        &self,
        object: &ObjectRef,
    ) -> Result<bool, Error> {
        let object_prototype = self.realm().prototypes()?.object;
        let mut current = Some(object.0.id);
        while let Some(id) = current {
            // The ordinary conversion fallback belongs to the value's
            // prototype chain, which can originate in a different global.
            if id == object_prototype
                || self
                    .realm()
                    .globals
                    .roots
                    .borrow()
                    .iter()
                    .any(|p| p.object == id)
            {
                return Ok(true);
            }
            current = self
                .realm()
                .space
                .get_prototype_of(id)
                .map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }
}

/// Which group container a `groupBy` call creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupByKind {
    Object,
    Map,
}

impl GroupByKind {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Map => "Map",
        }
    }
}

impl Runtime<'_> {
    /// Whether `ToPropertyKey` needs the bytecode conversion instead of the
    /// host's intrinsic string form.
    ///
    /// A proxy or a script conversion hook is observable. Arrays need the VM
    /// for a custom `join`, arguments objects have no intrinsic text, and a
    /// `Symbol.toStringTag` member may be an accessor that only the VM can
    /// read. A null or undefined data `Symbol.toPrimitive` is absent to
    /// `ToPrimitive`, so the ordinary host conversion still applies.
    pub(crate) fn iterator_key_hooks(&self, key: &R) -> Result<bool, Error> {
        let R::Object(object) = key else {
            return Ok(false);
        };
        if object.is_proxy() {
            return Ok(true);
        }
        if !matches!(
            object.primitive_hook()?,
            super::symbol_objects::PrimitiveHook::Absent
        ) {
            return Ok(true);
        }
        Ok(object.has_custom_to_string()?
            || (!self.inherits_object_prototype(object)? && object.has("valueOf".into())?)
            || object.is_array()?
            || object.is_arguments()
            || object.has_well_known(WellKnown::ToStringTag)?)
    }

    pub(crate) fn group_by_iterator_error(&self, kind: GroupByKind, site: Site<'_>) -> Error {
        self.throw_type_error(&format!("{}.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function",kind.name()),site)
    }

    /// Validate the arguments before bytecode looks up the iterator.
    pub(crate) fn group_by_prepare(
        &self,
        kind: GroupByKind,
        items: &R,
        callback: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let name = kind.name();
        if is_nullish(items) {
            return Err(self.throw_type_error(
                &format!(
                    "{name}.groupBy requires that the first argument not be null or undefined"
                ),
                site,
            ));
        }
        if !matches!(callback, R::Object(object) if object.is_callback()) {
            return Err(self.throw_type_error(
                &format!("{name}.groupBy requires that the second argument must be a function"),
                site,
            ));
        }
        match kind {
            GroupByKind::Object => {
                let realm = self.realm();
                realm.collect()?;
                let id = realm.space.new_object(None).map_err(|_| Error::Heap)?;
                Ok(R::Object(realm.root(id)?))
            }
            GroupByKind::Map => self.realm().create_collection(CollectionKind::Map),
        }
    }

    /// Append `item` to the group identified by the callback result `key`.
    pub(crate) fn group_by_add(
        &self,
        kind: GroupByKind,
        target: &R,
        key: &R,
        item: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let R::Object(target) = target else {
            return Err(Error::Property);
        };
        let realm = self.realm();
        let group = match kind {
            GroupByKind::Object => {
                let key = self.to_property_key(key, site)?;
                let group = target.get_symbol(&key)?;
                if matches!(group, R::Scalar(word) if word.is_undefined()) {
                    let group = realm.create_dense_array(0)?;
                    target.put(key, group.clone(), true, true)?;
                    group
                } else {
                    group
                }
            }
            GroupByKind::Map => {
                let collection_key = realm.collection_key(key, site)?;
                let current = realm
                    .space
                    .collection_get(target.0.id, &collection_key)
                    .map_err(|_| Error::Heap)?;
                match current {
                    Some(value) => realm.load(value)?,
                    None => {
                        let group = realm.create_dense_array(0)?;
                        if !realm.collection_put(target, key, Some(&group), site)? {
                            return Err(self.throw_range_error("Out of memory", site));
                        }
                        group
                    }
                }
            }
        };
        let R::Object(group) = group else {
            return Err(Error::Property);
        };
        // `putByValDirect` appends at the current length without consulting a
        // prototype setter.
        let length = group.array_length()?;
        group.put(
            PropertyKey::from(length.to_string()),
            item.clone(),
            true,
            true,
        )
    }
}
