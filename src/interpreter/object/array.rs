// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the array search, slice and concat algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     argumentClampedIndexFromStartOrEnd
//     arrayProtoFuncIncludes
//     arrayProtoFuncIndexOf
//     arrayProtoFuncLastIndexOf
//     arrayProtoFuncSlice
//     arrayProtoFuncConcat
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
//     at
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The ArrayPrototype.cpp portions remain under the GNU Lesser General Public
// License, version 2 or later. The BSD 3-Clause license above applies to the
// original jsc-rs work in this file; it does not replace or override the
// WebKit license terms.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
 *  Copyright (C) 2003 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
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
// Source/JavaScriptCore/builtins/ArrayPrototype.js
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2014-2017 Apple Inc. All rights reserved.
 * Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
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

//! Operations over heap-backed arrays. Elements reference cells via handles.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

mod comparator;
pub(in crate::interpreter::object) use comparator::{ArraySort, SortChoice};
mod copying;
mod flat;
mod from;
mod mutators;
mod reversing;
mod sort;
pub(in crate::interpreter::object) use sort::utf16_key;

// Bound visits across the entire nested join, including holes.
const MAX_JOIN_ELEMENTS: u32 = 1 << 20;
// Batch short fragments to avoid repeated copies. Keep large repeated
// separators shared, including results of earlier joins.
#[derive(Default)]
struct JoinBuffer {
    prefix: Option<R>,
    flat: Vec<u16>,
}

impl JoinBuffer {
    fn flush(&mut self) -> Result<(), Error> {
        if !self.flat.is_empty() {
            let chunk = R::String(std::mem::take(&mut self.flat).into());
            self.extend(&chunk)?;
        }
        Ok(())
    }

    fn extend(&mut self, value: &R) -> Result<(), Error> {
        self.prefix = Some(match self.prefix.take() {
            None => value.clone(),
            Some(prefix) => prefix.concat(value)?,
        });
        Ok(())
    }

    fn push(&mut self, value: &R) -> Result<(), Error> {
        if let R::String(units) = value
            && self.flat.len() + units.len() <= crate::interpreter::MAX_FLAT_STRING_LENGTH
        {
            self.flat.extend_from_slice(units);
            return Ok(());
        }
        self.flush()?;
        self.extend(value)
    }

    fn finish(mut self) -> Result<R, Error> {
        self.flush()?;
        Ok(self.prefix.unwrap_or_else(|| R::text("")))
    }
}

fn index_key(index: u32) -> PropertyKey {
    PropertyKey::from(index.to_string())
}

fn length_key() -> PropertyKey {
    PropertyKey::from("length")
}

fn argument(args: &[R], index: usize) -> &R {
    const UNDEFINED: R = R::Scalar(Word::UNDEFINED);
    args.get(index).unwrap_or(&UNDEFINED)
}

fn is_undefined(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined)
}

fn to_integer(value: &R) -> f64 {
    let number = value.to_number();
    if number.is_nan() { 0.0 } else { number.trunc() }
}

fn relative_index(number: f64, length: u32) -> u32 {
    let number = if number.is_nan() { 0.0 } else { number.trunc() };
    if number.is_infinite() {
        return if number.is_sign_positive() { length } else { 0 };
    }
    let length_number = f64::from(length);
    if number < 0.0 {
        (length_number + number).max(0.0) as u32
    } else {
        number.min(length_number) as u32
    }
}

fn clamped_start(value: Option<&R>, length: u32) -> u32 {
    match value {
        None => 0,
        Some(value) if is_undefined(value) => 0,
        Some(value) => relative_index(value.to_number(), length),
    }
}

fn clamped_end(value: Option<&R>, length: u32) -> u32 {
    match value {
        None => length,
        Some(value) if is_undefined(value) => length,
        Some(value) => relative_index(value.to_number(), length),
    }
}

fn last_index_from(value: &R, length: u32) -> Option<u32> {
    let number = to_integer(value);
    if number == f64::NEG_INFINITY {
        return None;
    }
    let length_number = f64::from(length);
    let index = if number < 0.0 {
        length_number + number
    } else {
        number
    };
    if index < 0.0 {
        None
    } else {
        Some(index.min(length_number - 1.0) as u32)
    }
}

fn strict_equal(left: &R, right: &R) -> bool {
    match (left, right) {
        (R::Scalar(left), R::Scalar(right)) => match (left.as_number(), right.as_number()) {
            (Some(left), Some(right)) => left == right,
            _ => left == right,
        },
        _ => left == right,
    }
}

fn same_value_zero(left: &R, right: &R) -> bool {
    match (left, right) {
        (R::Scalar(left), R::Scalar(right)) => match (left.as_number(), right.as_number()) {
            (Some(left), Some(right)) => left == right || (left.is_nan() && right.is_nan()),
            _ => left == right,
        },
        _ => strict_equal(left, right),
    }
}

impl ObjectRef {
    /// Without indexed hooks or an observable index conversion the existing
    /// array search can run to completion without suspending for script.
    pub(crate) fn plain_search(&self, from: Option<&R>) -> Result<bool, Error> {
        if !matches!(from, None | Some(R::Scalar(_))) || self.has_inherited_indexed_properties()? {
            return Ok(false);
        }
        self.0
            .realm
            .space
            .array_has_only_data(self.0.id)
            .map_err(|_| Error::Property)
    }

    /// A hole may reach an inherited getter or proxy. Restrict the fast path
    /// to ordinary prototype chains with no indexed properties.
    pub(crate) fn plain_arguments(&self) -> Result<bool, Error> {
        let roots = self.0.realm.prototypes()?;
        let space = &self.0.realm.space;
        let prototype = |id| space.get_prototype_of(id).map_err(|_| Error::Property);
        if prototype(self.0.id)? != Some(roots.array)
            || prototype(roots.array)? != Some(roots.object)
            || prototype(roots.object)?.is_some()
        {
            return Ok(false);
        }
        self.plain_search(None)
    }

    pub(crate) fn has_array_storage(&self) -> bool {
        self.0
            .realm
            .space
            .array_length(self.0.id)
            .ok()
            .flatten()
            .is_some()
    }

    pub(crate) fn array_length(&self) -> Result<u32, Error> {
        self.0
            .realm
            .space
            .array_length(self.0.id)
            .map_err(|_| Error::Property)?
            .ok_or(Error::Property)
    }

    /// The array length, visible to other `object` modules (the `sumPrecise`
    /// host path among them) without duplicating the `pub(super)` method.
    pub(crate) fn array_length_any(&self) -> Result<u32, Error> {
        self.array_length()
    }

    pub(crate) fn array_get(&self, index: u32) -> Result<R, Error> {
        let value = self
            .0
            .realm
            .space
            .get(self.0.id, &index_key(index), self.0.id)
            .map_err(|_| Error::Property)?;
        self.0.realm.load(value)
    }

    fn array_put(&self, index: u32, value: R) -> Result<(), Error> {
        self.put(index_key(index), value, false, true)
    }

    fn array_delete(&self, index: u32) -> Result<(), Error> {
        let deleted = self
            .0
            .realm
            .space
            .delete(self.0.id, &index_key(index))
            .map_err(|_| Error::Property)?;
        if deleted {
            Ok(())
        } else {
            // Array.prototype methods delete with DeletePropertyOrThrow.
            self.0
                .realm
                .refuse("TypeError", "Unable to delete property.");
            Err(Error::Property)
        }
    }

    fn array_set_length(&self, length: u32) -> Result<(), Error> {
        // JavaScriptCore's setLength reports a frozen or read-only array
        // length as ReadonlyPropertyWriteError, and a truncation stopped by a
        // non-configurable element as UnableToDeletePropertyError.
        match self.put(length_key(), Word::from_u32(length).into(), false, true) {
            Ok(()) => Ok(()),
            Err(Error::Property) => {
                let writable = self
                    .0
                    .realm
                    .space
                    .get_own_property(self.0.id, &length_key())
                    .ok()
                    .flatten()
                    .is_some_and(|property| property.writable() == Some(true));
                let message = if writable {
                    "Unable to delete property."
                } else {
                    "Attempted to assign to readonly property."
                };
                self.0.realm.refuse("TypeError", message);
                Err(Error::Property)
            }
            Err(error) => Err(error),
        }
    }

    fn array_indices(&self) -> Result<Vec<u32>, Error> {
        Ok(self
            .0
            .realm
            .space
            .array_own_indices(self.0.id)
            .map_err(|_| Error::Property)?
            .unwrap_or_default())
    }

    /// Whether storing at an index at or beyond the length of this array, or reading and
    /// deleting its last element, can run no script and meets no other exotic behaviour: the
    /// prototypes are ordinary objects without an indexed property, the array is extensible
    /// and its length can change. The host `push` and `pop` are exact for such an array.
    pub(crate) fn plain_push_pop(&self, push: bool) -> Result<bool, Error> {
        Ok(self.plain_push_pop_shape(push)? && self.has_ordinary_prototypes()?)
    }

    /// The part of [`Self::plain_push_pop`] that looks at the array itself and not at its
    /// prototypes: it is extensible and has room in its length, its length can change and the
    /// last element is not an accessor.
    pub(super) fn plain_push_pop_shape(&self, push: bool) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let space = &realm.space;
        let fail = |_| Error::Property;
        if !self.has_array_storage() {
            return Ok(false);
        }
        if push {
            if !space.is_extensible(self.0.id).map_err(fail)? {
                return Ok(false);
            }
            // Close to the largest length, the elements go past the largest index and the
            // length is refused by the generic algorithm. A call has at most `MAX_ARGUMENTS`
            // arguments, so the host `push` never meets that.
            let headroom = u32::try_from(crate::interpreter::MAX_ARGUMENTS).unwrap_or(u32::MAX);
            if self.array_length()?.checked_add(headroom).is_none() {
                return Ok(false);
            }
        }
        let writable = space
            .get_own_property(self.0.id, &length_key())
            .map_err(fail)?
            .is_some_and(|property| property.writable() == Some(true));
        if !writable {
            return Ok(false);
        }
        if !push {
            // The last element must be a data property: a getter has script to run.
            let length = self.array_length()?;
            if length > 0
                && space
                    .get_own_property(self.0.id, &index_key(length - 1))
                    .map_err(fail)?
                    .is_some_and(|property| property.value().is_none())
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether `shift` or `unshift` of this array, with the host method, can run no script and
    /// meets no other exotic behaviour: an extensible array whose elements are all data
    /// properties with the default attributes, whose length can change, whose prototypes are
    /// ordinary objects without an indexed property, and, for `unshift`, which has room, by the most
    /// arguments a call can have, for the length that it makes.
    pub(crate) fn plain_shift_unshift(&self, unshift: bool) -> Result<bool, Error> {
        let space = &self.0.realm.space;
        let fail = |_| Error::Property;
        if !self.has_array_storage() || !space.is_extensible(self.0.id).map_err(fail)? {
            return Ok(false);
        }
        let headroom = u32::try_from(crate::interpreter::MAX_ARGUMENTS).unwrap_or(u32::MAX);
        if unshift && self.array_length()?.checked_add(headroom).is_none() {
            return Ok(false);
        }
        let writable = space
            .get_own_property(self.0.id, &length_key())
            .map_err(fail)?
            .is_some_and(|property| property.writable() == Some(true));
        if !writable || !space.array_has_default_data(self.0.id).map_err(fail)? {
            return Ok(false);
        }
        self.has_ordinary_prototypes()
    }

    /// Whether a search of this array with the host method can run no script: array storage with
    /// only data elements, and prototypes that are ordinary objects without an indexed property.
    pub(crate) fn plain_search_array(&self) -> Result<bool, Error> {
        let space = &self.0.realm.space;
        Ok(self.has_array_storage()
            && space
                .array_has_only_data(self.0.id)
                .map_err(|_| Error::Property)?
            && self.has_ordinary_prototypes()?)
    }

    /// Every prototype is an ordinary object or an array, with no indexed property of its own.
    pub(super) fn has_ordinary_prototypes(&self) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let space = &realm.space;
        let fail = |_| Error::Property;
        let mut current = space.get_prototype_of(self.0.id).map_err(fail)?;
        while let Some(id) = current {
            let R::Object(prototype) = realm.load(id)? else {
                return Ok(false);
            };
            if !(prototype.ordinary_for_proxy() || prototype.has_array_storage()) {
                return Ok(false);
            }
            if let Some(indices) = space.array_own_indices(id).map_err(fail)? {
                if !indices.is_empty() {
                    return Ok(false);
                }
            } else if space
                .own_keys(id)
                .map_err(fail)?
                .iter()
                .any(|key| key.array_index().is_some())
            {
                return Ok(false);
            }
            current = space.get_prototype_of(id).map_err(fail)?;
        }
        Ok(true)
    }

    fn has_inherited_indexed_properties(&self) -> Result<bool, Error> {
        let space = &self.0.realm.space;
        let mut current = space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Property)?;
        while let Some(id) = current {
            // A proxy on the chain can answer for any index.
            if space
                .proxy_slots(id)
                .map_err(|_| Error::Property)?
                .is_some()
            {
                return Ok(true);
            }
            if let Some(indices) = space.array_own_indices(id).map_err(|_| Error::Property)? {
                if !indices.is_empty() {
                    return Ok(true);
                }
            } else {
                let keys = space.own_keys(id).map_err(|_| Error::Property)?;
                if keys.iter().any(|key| key.array_index().is_some()) {
                    return Ok(true);
                }
            }
            current = space.get_prototype_of(id).map_err(|_| Error::Property)?;
        }
        Ok(false)
    }

    fn array_indices_with_inherited(&self) -> Result<BTreeSet<u32>, Error> {
        let mut indices = self.array_indices()?.into_iter().collect::<BTreeSet<_>>();
        let space = &self.0.realm.space;
        let mut current = space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Property)?;
        while let Some(id) = current {
            if let Some(inherited) = space.array_own_indices(id).map_err(|_| Error::Property)? {
                indices.extend(inherited);
            } else {
                let keys = space.own_keys(id).map_err(|_| Error::Property)?;
                indices.extend(keys.into_iter().filter_map(|key| key.array_index()));
            }
            current = space.get_prototype_of(id).map_err(|_| Error::Property)?;
        }
        Ok(indices)
    }

    fn array_indices_with_inherited_below(&self, length: u32) -> Result<BTreeSet<u32>, Error> {
        Ok(self
            .array_indices_with_inherited()?
            .into_iter()
            .filter(|&index| index < length)
            .collect())
    }

    /// Whether an element of this array, or of an array inside it, is a typed array whose
    /// string form is a hook, which a join of the array has to run. The walk is bounded as a
    /// join is, so an array that a join refuses fails here in the same way.
    pub(crate) fn array_has_print_hook(&self) -> Result<bool, Error> {
        self.array_has_print_hook_within(&mut HashSet::new(), &mut { MAX_JOIN_ELEMENTS })
    }

    fn array_has_print_hook_within(
        &self,
        visited: &mut HashSet<Value>,
        remaining: &mut u32,
    ) -> Result<bool, Error> {
        // A cycle or a nesting too deep is an error of the join itself.
        if visited.len() >= 64 || !visited.insert(self.0.id) {
            return Ok(false);
        }
        let length = self.array_length()?;
        *remaining = remaining.checked_sub(length).ok_or(Error::StringLimit)?;
        let mut found = false;
        for index in 0..length {
            match self.array_get(index)? {
                R::Object(object) if object.has_array_storage() => {
                    found = object.array_has_print_hook_within(visited, remaining)?;
                }
                value => found = value.is_print_hook()?,
            }
            if found {
                break;
            }
        }
        visited.remove(&self.0.id);
        Ok(found)
    }

    fn array_join_with(
        &self,
        separator: &R,
        visited: &mut HashSet<Value>,
        remaining: &mut u32,
    ) -> Result<R, Error> {
        if visited.len() >= 64 {
            return Err(Error::StackOverflow);
        }
        if !visited.insert(self.0.id) {
            return Err(Error::StackOverflow);
        }
        let length = self.array_length()?;
        *remaining = remaining.checked_sub(length).ok_or(Error::StringLimit)?;
        let comma = R::text(",");
        let mut output = JoinBuffer::default();
        for index in 0..length {
            if index != 0 {
                output.push(separator)?;
            }
            let value = self.array_get(index)?;
            let text = match &value {
                R::Object(object) if object.has_array_storage() => {
                    object.array_join_with(&comma, visited, remaining)?
                }
                // A Date's string form needs a time zone, which a join does not have.
                // The host call replaces this offset with its own.
                R::Object(object) if object.date_value().is_some() => {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "op_call",
                    });
                }
                R::Object(object) if object.typed_text_too_long() => {
                    return Err(Error::StringLimit);
                }
                R::Object(object) if let Some(error) = object.out_of_bounds_view_error() => {
                    return Err(error);
                }
                R::Symbol(_) => return Err(super::symbol_string_error()),
                R::Object(object) if object.wrapper_primitive()?.is_some() => {
                    return Err(super::symbol_string_error());
                }
                R::Object(object) if let Some(primitive) = object.boxed_primitive()? => {
                    primitive.to_js_string()
                }
                // A conversion method written in script cannot run from inside
                // a native join; the bytecode join runs those of the top level.
                R::Object(object)
                    if !object.is_typed()
                        && !object.is_wasm()
                        && object.has_conversion_hook()? =>
                {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "Symbol.toPrimitive",
                    });
                }
                _ if value.as_scalar().is_some_and(Word::is_undefined_or_null) => R::text(""),
                _ => value.to_js_string(),
            };
            output.push(&text)?;
        }
        visited.remove(&self.0.id);
        output.finish()
    }
}

impl R {
    pub(crate) fn is_array(&self) -> bool {
        matches!(self, R::Object(object) if object.has_array_storage())
    }

    pub(crate) fn array_push(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let count = u32::try_from(args.len()).map_err(|_| Error::Property)?;
        let new_length = length.checked_add(count).ok_or(Error::Property)?;
        for (offset, value) in args.iter().enumerate() {
            let index = length + offset as u32;
            array.array_put(index, value.clone())?;
        }
        array.array_set_length(new_length)?;
        Ok(Word::from_u32(new_length).into())
    }

    /// `Array.prototype.push` with arguments already materialized by the
    /// spread lowering into a dense list array.
    pub(crate) fn array_push_list(&self, items: &R) -> Result<R, Error> {
        let items = items.object()?;
        let count = items.array_length()?;
        let array = self.object()?;
        let length = array.array_length()?;
        let new_length = length.checked_add(count).ok_or(Error::Property)?;
        for index in 0..count {
            let value = items.array_get(index)?;
            array.array_put(length + index, value)?;
        }
        array.array_set_length(new_length)?;
        Ok(Word::from_u32(new_length).into())
    }

    pub(crate) fn array_pop(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            array.array_set_length(0)?;
            return Ok(Word::UNDEFINED.into());
        }
        let index = length - 1;
        let value = array.array_get(index)?;
        array.array_delete(index)?;
        array.array_set_length(index)?;
        Ok(value)
    }

    pub(crate) fn array_shift(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            array.array_set_length(0)?;
            return Ok(Word::UNDEFINED.into());
        }

        let first = array.array_get(0)?;
        let own = array.array_indices()?.into_iter().collect::<BTreeSet<_>>();
        let present = if array.has_inherited_indexed_properties()? {
            array.array_indices_with_inherited_below(length)?
        } else {
            own.clone()
        };
        let mut sources = BTreeMap::new();
        for &index in &present {
            if index >= 1 {
                sources.insert(index, array.array_get(index)?);
            }
        }
        let mut destinations = BTreeSet::new();
        for &index in &own {
            if index + 1 < length {
                destinations.insert(index);
            }
        }
        for &index in sources.keys() {
            destinations.insert(index - 1);
        }
        for destination in destinations {
            if let Some(value) = sources.get(&(destination + 1)) {
                array.array_put(destination, value.clone())?;
            } else if own.contains(&destination) {
                array.array_delete(destination)?;
            }
        }
        if present.contains(&(length - 1)) {
            array.array_delete(length - 1)?;
        }
        array.array_set_length(length - 1)?;
        Ok(first)
    }

    pub(crate) fn array_unshift(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let count = u32::try_from(args.len()).map_err(|_| Error::Property)?;
        let new_length = length.checked_add(count).ok_or(Error::Property)?;
        if count != 0 {
            let own = array.array_indices()?.into_iter().collect::<BTreeSet<_>>();
            let present = if array.has_inherited_indexed_properties()? {
                array.array_indices_with_inherited_below(length)?
            } else {
                own.clone()
            };
            let mut sources = BTreeMap::new();
            for &index in &present {
                sources.insert(index, array.array_get(index)?);
            }
            let mut destinations = BTreeSet::new();
            for &index in &own {
                if index >= count {
                    destinations.insert(index);
                }
            }
            for &index in sources.keys() {
                destinations.insert(index + count);
            }
            for destination in destinations {
                let source = destination - count;
                if let Some(value) = sources.get(&source) {
                    array.array_put(destination, value.clone())?;
                } else if own.contains(&destination) {
                    array.array_delete(destination)?;
                }
            }
            for (index, value) in args.iter().enumerate() {
                array.array_put(index as u32, value.clone())?;
            }
        }
        array.array_set_length(new_length)?;
        Ok(Word::from_u32(new_length).into())
    }

    /// `Array.prototype.unshift` with the arguments in a dense list array, as the rest array of
    /// the function frame.
    pub(crate) fn array_unshift_list(&self, items: &R) -> Result<R, Error> {
        let items = items.object()?;
        let values = (0..items.array_length()?)
            .map(|index| items.array_get(index))
            .collect::<Result<Vec<_>, _>>()?;
        self.array_unshift(&values)
    }

    pub(crate) fn array_reverse(&self) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length > 1 {
            let middle = length / 2;
            let present = if array.has_inherited_indexed_properties()? {
                array.array_indices_with_inherited_below(length)?
            } else {
                array.array_indices()?.into_iter().collect::<BTreeSet<_>>()
            };
            let mut pairs = BTreeSet::new();
            for &index in &present {
                let lower = if index < middle {
                    index
                } else {
                    length - 1 - index
                };
                if lower < middle {
                    pairs.insert(lower);
                }
            }
            for lower in pairs {
                let upper = length - 1 - lower;
                let lower_exists = present.contains(&lower);
                let upper_exists = present.contains(&upper);
                if !lower_exists && !upper_exists {
                    continue;
                }
                let lower_value = lower_exists.then(|| array.array_get(lower)).transpose()?;
                let upper_value = upper_exists.then(|| array.array_get(upper)).transpose()?;
                match (lower_value, upper_value) {
                    (Some(lower_value), Some(upper_value)) => {
                        array.array_put(lower, upper_value)?;
                        array.array_put(upper, lower_value)?;
                    }
                    (None, Some(upper_value)) => {
                        array.array_put(lower, upper_value)?;
                        array.array_delete(upper)?;
                    }
                    (Some(lower_value), None) => {
                        array.array_delete(lower)?;
                        array.array_put(upper, lower_value)?;
                    }
                    (None, None) => {}
                }
            }
        }
        Ok(R::Object(array.clone()))
    }

    pub(crate) fn array_join(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let separator = match args.first() {
            None => R::text(","),
            Some(R::Scalar(word)) if word.is_undefined() => R::text(","),
            Some(value) if value.is_array() => value.array_join(&[])?,
            Some(R::Symbol(_)) => return Err(super::symbol_string_error()),
            Some(R::Object(object)) if object.wrapper_primitive()?.is_some() => {
                return Err(super::symbol_string_error());
            }
            Some(R::Object(object)) if let Some(primitive) = object.boxed_primitive()? => {
                primitive.to_js_string()
            }
            Some(value) => value.to_js_string(),
        };
        let mut visited = HashSet::new();
        let mut remaining = MAX_JOIN_ELEMENTS;
        array.array_join_with(&separator, &mut visited, &mut remaining)
    }

    pub(crate) fn array_includes(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            return Ok(Word::from_bool(false).into());
        }
        let start = clamped_start(args.get(1), length);
        if start >= length {
            return Ok(Word::from_bool(false).into());
        }
        let search = argument(args, 0);
        let indices: Vec<u32> = if array.has_inherited_indexed_properties()? {
            array
                .array_indices_with_inherited()?
                .into_iter()
                .filter(|&index| index >= start && index < length)
                .collect()
        } else {
            array
                .array_indices()?
                .into_iter()
                .filter(|&index| index >= start && index < length)
                .collect()
        };
        if is_undefined(search) && indices.len() < (length - start) as usize {
            return Ok(Word::from_bool(true).into());
        }
        for index in indices {
            if same_value_zero(search, &array.array_get(index)?) {
                return Ok(Word::from_bool(true).into());
            }
        }
        Ok(Word::from_bool(false).into())
    }

    pub(crate) fn array_index_of(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let start = clamped_start(args.get(1), length);
        if start >= length {
            return Ok(Word::from_i32(-1).into());
        }
        let search = argument(args, 0);
        let indices: Vec<u32> = if array.has_inherited_indexed_properties()? {
            array
                .array_indices_with_inherited_below(length)?
                .into_iter()
                .filter(|&index| index >= start)
                .collect()
        } else {
            array
                .array_indices()?
                .into_iter()
                .filter(|&index| index >= start)
                .collect()
        };
        for index in indices {
            if strict_equal(search, &array.array_get(index)?) {
                return Ok(Word::from_number_purified(f64::from(index)).into());
            }
        }
        Ok(Word::from_i32(-1).into())
    }

    pub(crate) fn array_last_index_of(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        if length == 0 {
            return Ok(Word::from_i32(-1).into());
        }
        let from = match args.get(1) {
            None => length - 1,
            Some(value) => match last_index_from(value, length) {
                Some(index) => index,
                None => return Ok(Word::from_i32(-1).into()),
            },
        };
        let search = argument(args, 0);
        let indices: Vec<u32> = if array.has_inherited_indexed_properties()? {
            array
                .array_indices_with_inherited()?
                .into_iter()
                .filter(|&index| index <= from)
                .collect()
        } else {
            array
                .array_indices()?
                .into_iter()
                .filter(|&index| index <= from)
                .collect()
        };
        for index in indices.into_iter().rev() {
            if strict_equal(search, &array.array_get(index)?) {
                return Ok(Word::from_number_purified(f64::from(index)).into());
            }
        }
        Ok(Word::from_i32(-1).into())
    }

    pub(crate) fn array_slice(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let begin = clamped_start(args.first(), length);
        let end = clamped_end(args.get(1), length).max(begin);
        let count = end - begin;
        let R::Object(result) = array.0.realm.create(Some(count))? else {
            unreachable!("array creation yields an object")
        };
        if array.has_inherited_indexed_properties()? {
            for index in array.array_indices_with_inherited()? {
                if index >= begin && index < end {
                    let value = array.array_get(index)?;
                    result.array_put(index - begin, value)?;
                }
            }
        } else {
            for index in array
                .array_indices()?
                .into_iter()
                .filter(|&index| index >= begin && index < end)
            {
                let value = array.array_get(index)?;
                result.array_put(index - begin, value)?;
            }
        }
        Ok(R::Object(result))
    }

    pub(crate) fn array_at(&self, args: &[R]) -> Result<R, Error> {
        let array = self.object()?;
        let length = array.array_length()?;
        let number = to_integer(argument(args, 0));
        let index = if number < 0.0 {
            f64::from(length) + number
        } else {
            number
        };
        if index < 0.0 || index >= f64::from(length) {
            return Ok(Word::UNDEFINED.into());
        }
        array.array_get(index as u32)
    }

    /// `array_concat` with the arguments of the call in the array `rest`.
    pub(crate) fn array_concat_rest(&self, rest: &R) -> Result<R, Error> {
        let rest = rest.object()?;
        let values = (0..rest.array_length()?)
            .map(|index| rest.array_get(index))
            .collect::<Result<Vec<_>, _>>()?;
        self.array_concat(&values)
    }

    pub(crate) fn array_concat(&self, args: &[R]) -> Result<R, Error> {
        const DENSE_CONCAT_LIMIT: u32 = 1 << 20;
        let array = self.object()?;

        // The compiler guards this storage path against species,
        // spreadability overrides and observable indexed reads.
        // Compute the result length before allocating so the result can use a
        // dense prefix and charge it to the heap budget immediately.
        let mut total = 0u32;
        let mut present = 0usize;
        for item in std::iter::once(self).chain(args.iter()) {
            match item {
                R::Object(object) if object.is_array()? => {
                    let length = object.array_length()?;
                    total = total.checked_add(length).ok_or(Error::Property)?;
                    let count = if object.has_inherited_indexed_properties()? {
                        object.array_indices_with_inherited_below(length)?.len()
                    } else {
                        object
                            .0
                            .realm
                            .space
                            .array_present_count(object.0.id)
                            .map_err(|_| Error::Property)?
                            .unwrap_or(0)
                    };
                    present = present.saturating_add(count);
                }
                _ => {
                    total = total.checked_add(1).ok_or(Error::Property)?;
                    present = present.saturating_add(1);
                }
            }
        }

        // Only reserve a dense prefix when the result is actually populated.
        // A long sparse concat must stay cheap.
        let use_dense = total <= DENSE_CONCAT_LIMIT && present.saturating_mul(2) >= total as usize;
        let result = if use_dense {
            array.0.realm.create_dense_array(total)?
        } else {
            array.0.realm.create(Some(total))?
        };
        let R::Object(result) = result else {
            unreachable!("array creation yields an object")
        };

        let mut offset = 0u32;
        for item in std::iter::once(self).chain(args.iter()) {
            match item {
                R::Object(object) if object.is_array()? => {
                    let length = object.array_length()?;
                    let inherited = object.has_inherited_indexed_properties()?;
                    if inherited {
                        for index in object.array_indices_with_inherited_below(length)? {
                            let value = object.array_get(index)?;
                            result.array_put(offset + index, value)?;
                        }
                    } else if !array
                        .0
                        .realm
                        .space
                        .array_append_data_to(object.0.id, result.0.id, offset)
                        .map_err(|_| Error::Property)?
                    {
                        for index in object.array_indices()? {
                            let value = object.array_get(index)?;
                            result.array_put(offset + index, value)?;
                        }
                    }
                    offset = offset.checked_add(length).ok_or(Error::Property)?;
                }
                _ => {
                    result.array_put(offset, item.clone())?;
                    offset = offset.checked_add(1).ok_or(Error::Property)?;
                }
            }
        }
        result.array_set_length(total)?;
        Ok(R::Object(result))
    }
}
