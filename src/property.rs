// The original Rust portions of this file are available under the BSD 3-Clause
// license in the repository's LICENSE file. The algorithms below are adapted
// from WebKit; the complete notices and license terms that apply to those
// portions are reproduced below, and the BSD 3-Clause license does not
// override them for adapted portions.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/JSObject.cpp
//     validateAndApplyPropertyDescriptor       lines 4152-4250
//     JSObject::getOwnPropertyNames             lines 2826-2835
//     JSObject::getOwnIndexedPropertyNames      lines 2837-2902
//     JSObject::getOwnNonIndexPropertyNames     lines 2904-2917
//     property definition error literals        lines 68-83
//
//   Source/JavaScriptCore/runtime/PropertyDescriptor.cpp
//     writable, enumerable, configurable, isDataDescriptor,
//     isGenericDescriptor, isAccessorDescriptor, equalTo,
//     attributesEqual and attributesOverridingCurrent
//
//   Source/JavaScriptCore/runtime/PropertyDescriptor.h
//     PropertyDescriptor value, accessor and presence storage
//
//   Source/JavaScriptCore/runtime/DefinePropertyAttributes.h
//     tri-state absent/present attribute encoding
//
//   Source/JavaScriptCore/runtime/Identifier.h
//     isIndex and parseIndex                    lines 39-90
//
//   Source/JavaScriptCore/runtime/PropertyName.h
//     parseIndex(PropertyName)                 lines 121-129
//
//   Source/JavaScriptCore/runtime/Structure.cpp
//     Structure::getPropertyNamesFromStructure lines 1361-1400
//
//   Source/JavaScriptCore/runtime/ObjectConstructor.cpp
//     toPropertyDescriptor                     lines 674-801
//
//   Source/JavaScriptCore/runtime/ArrayConventions.h
//     MAX_ARRAY_INDEX                          line 73
//
//   Source/JavaScriptCore/COPYING.LIB
//     The complete GNU Library General Public License, version 2, which the
//     notices below reference.
//
// The notices below are reproduced from the adapted files. The LGPL-covered
// portions remain under the GNU Library General Public License or the GNU
// Lesser General Public License, version 2 or later, as stated in each
// notice. The BSD-2-Clause-covered portions remain under the license
// reproduced with them.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/JSObject.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2007 Eric Seidel (eric@webkit.org)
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/PropertyDescriptor.cpp
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2009-2023 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/PropertyDescriptor.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2009 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/DefinePropertyAttributes.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2016-2019 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/Identifier.h
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 2003-2019 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/PropertyName.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2012 Apple Inc. All rights reserved.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/Structure.cpp
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2008-2025 Apple Inc. All rights reserved.
 * Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ObjectConstructor.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2008-2022 Apple Inc. All rights reserved.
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
 *  You should have received a copy of the GNU Lesser General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to the
 *  Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston,
 *  MA  02110-1301  USA
 *
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayConventions.h
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2019 Apple Inc. All rights reserved.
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
 *  You should have received a copy of the GNU Lesser General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to the
 *  Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston,
 *  MA  02110-1301  USA
 *
 */

//! Ordinary-object property descriptors, own property key ordering and
//! canonical array index parsing.
//!
//! The descriptor model stores either a data descriptor, an accessor
//! descriptor or a generic descriptor. Every attribute is tri-state: `None`
//! means the field was absent from the descriptor, while `Some(false)` means
//! it was present and false. Data values and accessor functions are generic
//! `V` values so the caller decides how JavaScript values are represented.
//! Equality checks take a SameValue callback for data values and a separate
//! identity callback for accessor functions, mirroring the distinction
//! JavaScriptCore makes between `sameValue` and `JSValue` strict equality.
//!
//! Property keys are UTF-16 code-unit strings or opaque symbol identities.
//! JavaScript strings can hold lone surrogates, so keys use `Vec<u16>` rather
//! than `String`. Own key ordering follows `[[OwnPropertyKeys]]`: canonical
//! array indices in ascending numeric order, then the remaining strings in
//! insertion order, then symbols in insertion order.

use core::fmt;

/// The largest integer that is a canonical array index.
///
/// `0xFFFF_FFFF` is not an array index; it is the value reserved for
/// `Array.prototype.length`'s upper bound and is stored as a string key.
pub const MAX_ARRAY_INDEX: u32 = 0xFFFF_FFFE;

/// An opaque symbol identity.
///
/// Symbols compare by identity, so a caller that stores symbols elsewhere can
/// use a stable identifier as its key representation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SymbolId(u64);

impl SymbolId {
    /// Creates a symbol identity from a caller-chosen stable number.
    pub const fn new(identity: u64) -> Self {
        Self(identity)
    }

    /// Returns the caller-chosen stable number.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The identity of a symbol that is itself a heap cell, derived from the
    /// cell's slot and generation. A cell is never reused under the same
    /// generation, so the identity is unique for the life of the heap. `None`
    /// when the slot index does not fit.
    pub const fn for_cell(index: u32, generation: u32) -> Option<Self> {
        if index >= 1 << 31 {
            return None;
        }
        Some(Self(CELL_SYMBOL | (index as u64) << 32 | generation as u64))
    }

    /// The slot and generation of the cell this symbol lives in, or `None`
    /// for an identity chosen with [`Self::new`].
    pub const fn cell(self) -> Option<(u32, u32)> {
        if self.0 & CELL_SYMBOL == 0 {
            return None;
        }
        Some((((self.0 & !CELL_SYMBOL) >> 32) as u32, self.0 as u32))
    }
}

/// Marks identities made by [`SymbolId::for_cell`]; [`SymbolId::new`] callers
/// must keep it clear.
const CELL_SYMBOL: u64 = 1 << 63;

/// A JavaScript property key: a UTF-16 string or a symbol.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum PropertyKey {
    /// A string key, stored as UTF-16 code units.
    String(Vec<u16>),
    /// A symbol key, compared by identity.
    Symbol(SymbolId),
}

impl PropertyKey {
    /// Creates a string key from UTF-16 code units.
    pub fn string(units: impl Into<Vec<u16>>) -> Self {
        Self::String(units.into())
    }

    /// Creates a symbol key.
    pub const fn symbol(identity: SymbolId) -> Self {
        Self::Symbol(identity)
    }

    /// Returns the UTF-16 code units when this is a string key.
    pub fn as_string(&self) -> Option<&[u16]> {
        match self {
            Self::String(units) => Some(units),
            Self::Symbol(_) => None,
        }
    }

    /// Returns the symbol identity when this is a symbol key.
    pub const fn as_symbol(&self) -> Option<SymbolId> {
        match self {
            Self::String(_) => None,
            Self::Symbol(identity) => Some(*identity),
        }
    }

    /// Returns the canonical array index named by this key, if any. A symbol
    /// is never an array index.
    pub fn array_index(&self) -> Option<u32> {
        self.as_string().and_then(parse_array_index)
    }
}

impl From<&str> for PropertyKey {
    fn from(value: &str) -> Self {
        Self::String(value.encode_utf16().collect())
    }
}

impl From<String> for PropertyKey {
    fn from(value: String) -> Self {
        Self::from(value.as_str())
    }
}

impl From<Vec<u16>> for PropertyKey {
    fn from(value: Vec<u16>) -> Self {
        Self::String(value)
    }
}

/// Parses a canonical array index, mirroring `JSC::parseIndex`.
///
/// The key must consist only of ASCII decimal digits, must not have a leading
/// zero unless it is exactly `"0"`, and must be at most [`MAX_ARRAY_INDEX`].
/// Symbols are not strings and are therefore never array indices; callers
/// holding a [`PropertyKey`] use [`PropertyKey::as_string`] first.
pub fn parse_array_index(units: &[u16]) -> Option<u32> {
    let (&first, rest) = units.split_first()?;
    let mut value = ascii_digit(first)?;

    // "0" is an array index, but "00" and "042" are ordinary string keys.
    if value == 0 && !rest.is_empty() {
        return None;
    }

    for &unit in rest {
        value = value.checked_mul(10)?.checked_add(ascii_digit(unit)?)?;
    }

    (value <= MAX_ARRAY_INDEX).then_some(value)
}

const fn ascii_digit(unit: u16) -> Option<u32> {
    match unit {
        0x30..=0x39 => Some((unit - 0x30) as u32),
        _ => None,
    }
}

/// Reorders distinct own keys into `[[OwnPropertyKeys]]` order.
///
/// Canonical array indices are placed first in ascending numeric order,
/// followed by the other string keys in their original insertion order, then
/// by symbol keys in their original insertion order. The caller supplies the
/// object's distinct own keys; duplicate keys are not collapsed.
pub fn order_own_keys(keys: &mut Vec<PropertyKey>) {
    let mut indexed = Vec::new();
    let mut strings = Vec::new();
    let mut symbols = Vec::new();

    for key in keys.drain(..) {
        match &key {
            PropertyKey::String(units) => match parse_array_index(units) {
                Some(index) => indexed.push((index, key)),
                None => strings.push(key),
            },
            PropertyKey::Symbol(_) => symbols.push(key),
        }
    }

    indexed.sort_by_key(|(index, _)| *index);
    keys.extend(indexed.into_iter().map(|(_, key)| key));
    keys.extend(strings);
    keys.extend(symbols);
}

/// A descriptor attribute that may be absent or present with a boolean value.
pub type TriState = Option<bool>;

/// A property descriptor, mirroring JavaScriptCore's `PropertyDescriptor`.
///
/// `Data` and `Accessor` descriptors require at least one of their
/// distinguishing fields to be present. The [`Descriptor::data`] and
/// [`Descriptor::accessor`] constructors normalize an all-absent descriptor to
/// [`Descriptor::Generic`], matching `IsDataDescriptor`/`IsAccessorDescriptor`.
#[derive(Clone, Debug, PartialEq)]
pub enum Descriptor<V> {
    /// A descriptor that only carries `[[Enumerable]]`/`[[Configurable]]`.
    Generic {
        /// The `enumerable` field, or `None` when absent.
        enumerable: TriState,
        /// The `configurable` field, or `None` when absent.
        configurable: TriState,
    },
    /// A data property descriptor.
    Data {
        /// The `value` field, or `None` when absent.
        value: Option<V>,
        /// The `writable` field, or `None` when absent.
        writable: TriState,
        /// The `enumerable` field, or `None` when absent.
        enumerable: TriState,
        /// The `configurable` field, or `None` when absent.
        configurable: TriState,
    },
    /// An accessor property descriptor.
    Accessor {
        /// The `get` field, or `None` when absent. `Some` may hold undefined.
        get: Option<V>,
        /// The `set` field, or `None` when absent. `Some` may hold undefined.
        set: Option<V>,
        /// The `enumerable` field, or `None` when absent.
        enumerable: TriState,
        /// The `configurable` field, or `None` when absent.
        configurable: TriState,
    },
}

impl<V> Descriptor<V> {
    /// Creates a descriptor with every field absent.
    pub const fn empty() -> Self {
        Self::Generic {
            enumerable: None,
            configurable: None,
        }
    }

    /// Creates a generic descriptor.
    pub const fn generic(enumerable: TriState, configurable: TriState) -> Self {
        Self::Generic {
            enumerable,
            configurable,
        }
    }

    /// Creates a data descriptor, normalizing an all-absent data shape to a
    /// generic descriptor.
    pub fn data(
        value: Option<V>,
        writable: TriState,
        enumerable: TriState,
        configurable: TriState,
    ) -> Self {
        if value.is_none() && writable.is_none() {
            Self::generic(enumerable, configurable)
        } else {
            Self::Data {
                value,
                writable,
                enumerable,
                configurable,
            }
        }
    }

    /// Creates an accessor descriptor, normalizing an all-absent accessor
    /// shape to a generic descriptor.
    pub fn accessor(
        get: Option<V>,
        set: Option<V>,
        enumerable: TriState,
        configurable: TriState,
    ) -> Self {
        if get.is_none() && set.is_none() {
            Self::generic(enumerable, configurable)
        } else {
            Self::Accessor {
                get,
                set,
                enumerable,
                configurable,
            }
        }
    }

    /// Returns whether every field is absent.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Generic {
                enumerable,
                configurable,
            } => enumerable.is_none() && configurable.is_none(),
            Self::Data {
                value,
                writable,
                enumerable,
                configurable,
            } => {
                value.is_none()
                    && writable.is_none()
                    && enumerable.is_none()
                    && configurable.is_none()
            }
            Self::Accessor {
                get,
                set,
                enumerable,
                configurable,
            } => get.is_none() && set.is_none() && enumerable.is_none() && configurable.is_none(),
        }
    }

    /// Returns whether this is a generic descriptor, mirroring
    /// `PropertyDescriptor::isGenericDescriptor`.
    pub fn is_generic(&self) -> bool {
        !self.is_data() && !self.is_accessor()
    }

    /// Returns whether this is a data descriptor, mirroring
    /// `PropertyDescriptor::isDataDescriptor`.
    pub fn is_data(&self) -> bool {
        match self {
            Self::Data {
                value, writable, ..
            } => value.is_some() || writable.is_some(),
            Self::Generic { .. } | Self::Accessor { .. } => false,
        }
    }

    /// Returns whether this is an accessor descriptor, mirroring
    /// `PropertyDescriptor::isAccessorDescriptor`.
    pub fn is_accessor(&self) -> bool {
        match self {
            Self::Accessor { get, set, .. } => get.is_some() || set.is_some(),
            Self::Generic { .. } | Self::Data { .. } => false,
        }
    }

    /// Returns the present data value.
    pub const fn value(&self) -> Option<&V> {
        match self {
            Self::Data { value, .. } => value.as_ref(),
            Self::Generic { .. } | Self::Accessor { .. } => None,
        }
    }

    /// Returns the present getter.
    pub const fn getter(&self) -> Option<&V> {
        match self {
            Self::Accessor { get, .. } => get.as_ref(),
            Self::Generic { .. } | Self::Data { .. } => None,
        }
    }

    /// Returns the present setter.
    pub const fn setter(&self) -> Option<&V> {
        match self {
            Self::Accessor { set, .. } => set.as_ref(),
            Self::Generic { .. } | Self::Data { .. } => None,
        }
    }

    /// Returns the `writable` field, or `None` when it is absent.
    pub const fn writable_state(&self) -> TriState {
        match self {
            Self::Data { writable, .. } => *writable,
            Self::Generic { .. } | Self::Accessor { .. } => None,
        }
    }

    /// Returns the `enumerable` field, or `None` when it is absent.
    pub const fn enumerable_state(&self) -> TriState {
        match self {
            Self::Generic { enumerable, .. }
            | Self::Data { enumerable, .. }
            | Self::Accessor { enumerable, .. } => *enumerable,
        }
    }

    /// Returns the `configurable` field, or `None` when it is absent.
    pub const fn configurable_state(&self) -> TriState {
        match self {
            Self::Generic { configurable, .. }
            | Self::Data { configurable, .. }
            | Self::Accessor { configurable, .. } => *configurable,
        }
    }

    /// Returns whether `writable` is present.
    pub const fn writable_present(&self) -> bool {
        self.writable_state().is_some()
    }

    /// Returns whether `enumerable` is present.
    pub const fn enumerable_present(&self) -> bool {
        self.enumerable_state().is_some()
    }

    /// Returns whether `configurable` is present.
    pub const fn configurable_present(&self) -> bool {
        self.configurable_state().is_some()
    }

    /// Returns the effective `writable` value. An absent field has the
    /// JavaScriptCore default attribute value, which is `false`.
    pub fn writable(&self) -> bool {
        self.writable_state() == Some(true)
    }

    /// Returns the effective `enumerable` value. An absent field has the
    /// JavaScriptCore default attribute value, which is `false`.
    pub fn enumerable(&self) -> bool {
        self.enumerable_state() == Some(true)
    }

    /// Returns the effective `configurable` value. An absent field has the
    /// JavaScriptCore default attribute value, which is `false`.
    pub fn configurable(&self) -> bool {
        self.configurable_state() == Some(true)
    }
}

/// The fields read from a property description object before validation.
///
/// This is the input to `ToPropertyDescriptor`. The caller fetches the six
/// properties in the order JavaScriptCore does and records which ones were
/// present; `None` means the property was absent and `Some(undefined_value)`
/// means it was present with the value `undefined`.
#[derive(Clone, Debug, PartialEq)]
pub struct DescriptorFields<V> {
    /// The `value` field, or `None` when absent.
    pub value: Option<V>,
    /// The `writable` field, or `None` when absent.
    pub writable: TriState,
    /// The `enumerable` field, or `None` when absent.
    pub enumerable: TriState,
    /// The `configurable` field, or `None` when absent.
    pub configurable: TriState,
    /// The `get` field, or `None` when absent.
    pub get: Option<V>,
    /// The `set` field, or `None` when absent.
    pub set: Option<V>,
}

impl<V> DescriptorFields<V> {
    /// Validates the fields and converts them to a normalized descriptor.
    ///
    /// `is_undefined` and `is_callable` classify values the same way
    /// `ToPropertyDescriptor` checks `IsCallable` and `undefined`. A getter or
    /// setter that is present must be undefined or callable, and an accessor
    /// descriptor cannot also carry `value` or `writable`.
    pub fn validate(
        self,
        is_undefined: impl Fn(&V) -> bool,
        is_callable: impl Fn(&V) -> bool,
    ) -> Result<Descriptor<V>, DescriptorError> {
        if let Some(getter) = &self.get
            && !is_undefined(getter)
            && !is_callable(getter)
        {
            return Err(DescriptorError::GetterNotCallable);
        }

        if let Some(setter) = &self.set
            && !is_undefined(setter)
            && !is_callable(setter)
        {
            return Err(DescriptorError::SetterNotCallable);
        }

        let Self {
            value,
            writable,
            enumerable,
            configurable,
            get,
            set,
        } = self;

        if get.is_some() || set.is_some() {
            if value.is_some() {
                return Err(DescriptorError::ValueOnAccessor);
            }
            if writable.is_some() {
                return Err(DescriptorError::WritableOnAccessor);
            }
            Ok(Descriptor::accessor(get, set, enumerable, configurable))
        } else {
            Ok(Descriptor::data(value, writable, enumerable, configurable))
        }
    }
}

/// Converts a property description value to a descriptor.
///
/// `None` models a description that is not an object, matching the
/// `Property description must be an object.` check at the start of
/// `ToPropertyDescriptor`.
pub fn to_property_descriptor<V>(
    fields: Option<DescriptorFields<V>>,
    is_undefined: impl Fn(&V) -> bool,
    is_callable: impl Fn(&V) -> bool,
) -> Result<Descriptor<V>, DescriptorError> {
    fields
        .ok_or(DescriptorError::NotAnObject)?
        .validate(is_undefined, is_callable)
}

/// An error from [`to_property_descriptor`] or [`DescriptorFields::validate`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DescriptorError {
    /// The property description was not an object.
    NotAnObject,
    /// A present getter was neither undefined nor callable.
    GetterNotCallable,
    /// A present setter was neither undefined nor callable.
    SetterNotCallable,
    /// `value` was present together with `get` or `set`.
    ValueOnAccessor,
    /// `writable` was present together with `get` or `set`.
    WritableOnAccessor,
}

impl DescriptorError {
    /// Returns the message JavaScriptCore attaches to this error.
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotAnObject => "Property description must be an object.",
            Self::GetterNotCallable => "Getter must be a function.",
            Self::SetterNotCallable => "Setter must be a function.",
            Self::ValueOnAccessor => {
                "Invalid property.  'value' present on property with getter or setter."
            }
            Self::WritableOnAccessor => {
                "Invalid property.  'writable' present on property with getter or setter."
            }
        }
    }
}

impl fmt::Display for DescriptorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for DescriptorError {}

/// An existing own property of an ordinary object.
#[derive(Clone, Debug, PartialEq)]
pub enum Property<V> {
    /// A data property. Every attribute is present.
    Data {
        /// The property value.
        value: V,
        /// The `[[Writable]]` attribute.
        writable: bool,
        /// The `[[Enumerable]]` attribute.
        enumerable: bool,
        /// The `[[Configurable]]` attribute.
        configurable: bool,
    },
    /// An accessor property. Every field is present, including an undefined
    /// getter or setter.
    Accessor {
        /// The `[[Get]]` value.
        get: V,
        /// The `[[Set]]` value.
        set: V,
        /// The `[[Enumerable]]` attribute.
        enumerable: bool,
        /// The `[[Configurable]]` attribute.
        configurable: bool,
    },
}

impl<V> Property<V> {
    /// Creates a data property.
    pub const fn data(value: V, writable: bool, enumerable: bool, configurable: bool) -> Self {
        Self::Data {
            value,
            writable,
            enumerable,
            configurable,
        }
    }

    /// Creates an accessor property.
    pub const fn accessor(get: V, set: V, enumerable: bool, configurable: bool) -> Self {
        Self::Accessor {
            get,
            set,
            enumerable,
            configurable,
        }
    }

    /// Returns whether this is a data property.
    pub const fn is_data(&self) -> bool {
        matches!(self, Self::Data { .. })
    }

    /// Returns whether this is an accessor property.
    pub const fn is_accessor(&self) -> bool {
        matches!(self, Self::Accessor { .. })
    }

    /// Returns the data value.
    pub const fn value(&self) -> Option<&V> {
        match self {
            Self::Data { value, .. } => Some(value),
            Self::Accessor { .. } => None,
        }
    }

    /// Returns the getter.
    pub const fn getter(&self) -> Option<&V> {
        match self {
            Self::Accessor { get, .. } => Some(get),
            Self::Data { .. } => None,
        }
    }

    /// Returns the setter.
    pub const fn setter(&self) -> Option<&V> {
        match self {
            Self::Accessor { set, .. } => Some(set),
            Self::Data { .. } => None,
        }
    }

    /// Returns the `[[Writable]]` attribute, or `None` for an accessor.
    pub const fn writable(&self) -> Option<bool> {
        match self {
            Self::Data { writable, .. } => Some(*writable),
            Self::Accessor { .. } => None,
        }
    }

    /// Returns the `[[Enumerable]]` attribute.
    pub const fn enumerable(&self) -> bool {
        match self {
            Self::Data { enumerable, .. } | Self::Accessor { enumerable, .. } => *enumerable,
        }
    }

    /// Returns the `[[Configurable]]` attribute.
    pub const fn configurable(&self) -> bool {
        match self {
            Self::Data { configurable, .. } | Self::Accessor { configurable, .. } => *configurable,
        }
    }
}

/// An error from [`validate_and_apply`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefineError {
    /// A property was defined on a non-extensible object.
    NotExtensible,
    /// `configurable` changed on an unconfigurable property.
    ChangeConfigurable,
    /// `enumerable` changed on an unconfigurable property.
    ChangeEnumerable,
    /// A data property and an accessor property were exchanged on an
    /// unconfigurable property.
    ChangeAccessMechanism,
    /// `writable` changed from false to true on an unconfigurable,
    /// non-writable property.
    ChangeWritable,
    /// A different value was assigned to a non-writable, non-configurable
    /// property.
    ChangeReadonlyValue,
    /// A different getter was assigned to an unconfigurable accessor.
    ChangeGetter,
    /// A different setter was assigned to an unconfigurable accessor.
    ChangeSetter,
}

impl DefineError {
    /// Returns the message JavaScriptCore attaches to this error.
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotExtensible => {
                "Attempting to define property on object that is not extensible."
            }
            Self::ChangeConfigurable => {
                "Attempting to change configurable attribute of unconfigurable property."
            }
            Self::ChangeEnumerable => {
                "Attempting to change enumerable attribute of unconfigurable property."
            }
            Self::ChangeAccessMechanism => {
                "Attempting to change access mechanism for an unconfigurable property."
            }
            Self::ChangeWritable => {
                "Attempting to change writable attribute of unconfigurable property."
            }
            Self::ChangeReadonlyValue => "Attempting to change value of a readonly property.",
            Self::ChangeGetter => "Attempting to change the getter of an unconfigurable property.",
            Self::ChangeSetter => "Attempting to change the setter of an unconfigurable property.",
        }
    }
}

impl fmt::Display for DefineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for DefineError {}

/// Validates a descriptor against an existing property and applies it.
///
/// This is the ordinary-object `ValidateAndApplyPropertyDescriptor` algorithm.
/// `current` is `None` when the object has no own property with the key being
/// defined. On success the returned [`Property`] is the resulting own
/// property, which the caller stores back into its object. On failure the
/// property is unchanged and the returned error carries JavaScriptCore's
/// rejection message.
///
/// `undefined` supplies the value JavaScriptCore uses when a newly created or
/// converted data property has no value, and when an accessor field has no
/// getter or setter. `same_value` implements ECMAScript SameValue for data
/// values. `same_accessor` must implement the identity comparison JavaScriptCore
/// uses for getter and setter functions; it is distinct from SameValue because
/// `+0` and `-0` are different accessor identities only if the caller's value
/// model says so, while JavaScriptCore compares accessor functions by identity.
pub fn validate_and_apply<V: Clone>(
    current: Option<&Property<V>>,
    is_extensible: bool,
    descriptor: &Descriptor<V>,
    undefined: &V,
    same_value: impl Fn(&V, &V) -> bool,
    same_accessor: impl Fn(&V, &V) -> bool,
) -> Result<Property<V>, DefineError> {
    let Some(current) = current else {
        if !is_extensible {
            return Err(DefineError::NotExtensible);
        }

        let enumerable = descriptor.enumerable_state().unwrap_or(false);
        let configurable = descriptor.configurable_state().unwrap_or(false);

        if descriptor.is_accessor() {
            return Ok(Property::accessor(
                descriptor
                    .getter()
                    .cloned()
                    .unwrap_or_else(|| undefined.clone()),
                descriptor
                    .setter()
                    .cloned()
                    .unwrap_or_else(|| undefined.clone()),
                enumerable,
                configurable,
            ));
        }

        return Ok(Property::data(
            descriptor
                .value()
                .cloned()
                .unwrap_or_else(|| undefined.clone()),
            descriptor.writable_state().unwrap_or(false),
            enumerable,
            configurable,
        ));
    };

    if descriptor.is_empty() {
        return Ok(current.clone());
    }

    if descriptor_equals_property(descriptor, current, &same_value, &same_accessor) {
        return Ok(current.clone());
    }

    if !current.configurable() {
        if descriptor.configurable() {
            return Err(DefineError::ChangeConfigurable);
        }

        if descriptor.enumerable_present() && descriptor.enumerable() != current.enumerable() {
            return Err(DefineError::ChangeEnumerable);
        }
    }

    if descriptor.is_generic() {
        // A generic descriptor can change only [[Enumerable]] and
        // [[Configurable]], so no further validation is required.
    } else if current.is_data() != descriptor.is_data() {
        // Changing between a data property and an accessor property.
        if !current.configurable() {
            return Err(DefineError::ChangeAccessMechanism);
        }
    } else if descriptor.is_data() {
        let Property::Data {
            value: current_value,
            writable: current_writable,
            ..
        } = current
        else {
            unreachable!("is_data implies a data property")
        };

        if !current.configurable() && !*current_writable {
            if descriptor.writable() {
                return Err(DefineError::ChangeWritable);
            }

            if let Some(value) = descriptor.value()
                && !same_value(value, current_value)
            {
                return Err(DefineError::ChangeReadonlyValue);
            }

            return Ok(current.clone());
        }
    } else {
        let Property::Accessor {
            get: current_get,
            set: current_set,
            ..
        } = current
        else {
            unreachable!("is_accessor implies an accessor property")
        };

        if !current.configurable() {
            if let Some(set) = descriptor.setter()
                && !same_accessor(set, current_set)
            {
                return Err(DefineError::ChangeSetter);
            }

            if let Some(get) = descriptor.getter()
                && !same_accessor(get, current_get)
            {
                return Err(DefineError::ChangeGetter);
            }

            return Ok(current.clone());
        }
    }

    let enumerable = descriptor
        .enumerable_state()
        .unwrap_or_else(|| current.enumerable());
    let configurable = descriptor
        .configurable_state()
        .unwrap_or_else(|| current.configurable());

    let result_is_accessor =
        descriptor.is_accessor() || (current.is_accessor() && !descriptor.is_data());

    if result_is_accessor {
        let get = descriptor
            .getter()
            .cloned()
            .or_else(|| current.getter().cloned())
            .unwrap_or_else(|| undefined.clone());
        let set = descriptor
            .setter()
            .cloned()
            .or_else(|| current.setter().cloned())
            .unwrap_or_else(|| undefined.clone());
        Ok(Property::accessor(get, set, enumerable, configurable))
    } else {
        let value = descriptor
            .value()
            .cloned()
            .or_else(|| current.value().cloned())
            .unwrap_or_else(|| undefined.clone());
        let writable = descriptor
            .writable_state()
            .unwrap_or_else(|| current.writable().unwrap_or(false));
        Ok(Property::data(value, writable, enumerable, configurable))
    }
}

/// Implements `PropertyDescriptor::equalTo` for a descriptor and a current
/// property.
fn descriptor_equals_property<V>(
    descriptor: &Descriptor<V>,
    current: &Property<V>,
    same_value: &impl Fn(&V, &V) -> bool,
    same_accessor: &impl Fn(&V, &V) -> bool,
) -> bool {
    match (descriptor, current) {
        (
            Descriptor::Data {
                value: Some(value),
                writable,
                enumerable,
                configurable,
            },
            Property::Data {
                value: current_value,
                writable: current_writable,
                enumerable: current_enumerable,
                configurable: current_configurable,
            },
        ) => {
            same_value(value, current_value)
                && writable.is_none_or(|writable| writable == *current_writable)
                && enumerable.is_none_or(|enumerable| enumerable == *current_enumerable)
                && configurable.is_none_or(|configurable| configurable == *current_configurable)
        }
        (
            Descriptor::Accessor {
                get: Some(get),
                set: Some(set),
                enumerable,
                configurable,
            },
            Property::Accessor {
                get: current_get,
                set: current_set,
                enumerable: current_enumerable,
                configurable: current_configurable,
            },
        ) => {
            same_accessor(get, current_get)
                && same_accessor(set, current_set)
                && enumerable.is_none_or(|enumerable| enumerable == *current_enumerable)
                && configurable.is_none_or(|configurable| configurable == *current_configurable)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Vec<u16> {
        value.encode_utf16().collect()
    }

    #[test]
    fn parses_only_canonical_array_indices() {
        assert_eq!(parse_array_index(&text("0")), Some(0));
        assert_eq!(parse_array_index(&text("1")), Some(1));
        assert_eq!(parse_array_index(&text("42")), Some(42));
        assert_eq!(
            parse_array_index(&text("4294967294")),
            Some(MAX_ARRAY_INDEX)
        );
        assert_eq!(parse_array_index(&text("4294967295")), None);
        assert_eq!(parse_array_index(&text("4294967296")), None);
        assert_eq!(parse_array_index(&text("99999999999999999999")), None);
        assert_eq!(parse_array_index(&text("")), None);
        assert_eq!(parse_array_index(&text("00")), None);
        assert_eq!(parse_array_index(&text("01")), None);
        assert_eq!(parse_array_index(&text("042")), None);
        assert_eq!(parse_array_index(&text("-0")), None);
        assert_eq!(parse_array_index(&text("-1")), None);
        assert_eq!(parse_array_index(&text("+1")), None);
        assert_eq!(parse_array_index(&text(" 1")), None);
        assert_eq!(parse_array_index(&text("1 ")), None);
        assert_eq!(parse_array_index(&text("1.0")), None);
        assert_eq!(parse_array_index(&text("1e2")), None);
        assert_eq!(parse_array_index(&text("0x10")), None);
        assert_eq!(parse_array_index(&text("NaN")), None);
        assert_eq!(parse_array_index(&text("Infinity")), None);
        assert_eq!(parse_array_index(&text("²")), None);
        assert_eq!(parse_array_index(&[0xD800]), None);
        assert_eq!(
            PropertyKey::from("7")
                .as_string()
                .and_then(parse_array_index),
            Some(7)
        );
        assert_eq!(PropertyKey::symbol(SymbolId::new(1)).as_string(), None);
    }

    #[test]
    fn error_messages_match_javascript_core() {
        assert_eq!(
            DescriptorError::NotAnObject.message(),
            "Property description must be an object."
        );
        assert_eq!(
            DescriptorError::GetterNotCallable.message(),
            "Getter must be a function."
        );
        assert_eq!(
            DescriptorError::SetterNotCallable.message(),
            "Setter must be a function."
        );
        assert_eq!(
            DescriptorError::ValueOnAccessor.message(),
            "Invalid property.  'value' present on property with getter or setter."
        );
        assert_eq!(
            DescriptorError::WritableOnAccessor.message(),
            "Invalid property.  'writable' present on property with getter or setter."
        );
        assert_eq!(
            DefineError::NotExtensible.message(),
            "Attempting to define property on object that is not extensible."
        );
        assert_eq!(
            DefineError::ChangeConfigurable.message(),
            "Attempting to change configurable attribute of unconfigurable property."
        );
        assert_eq!(
            DefineError::ChangeEnumerable.message(),
            "Attempting to change enumerable attribute of unconfigurable property."
        );
        assert_eq!(
            DefineError::ChangeAccessMechanism.message(),
            "Attempting to change access mechanism for an unconfigurable property."
        );
        assert_eq!(
            DefineError::ChangeWritable.message(),
            "Attempting to change writable attribute of unconfigurable property."
        );
        assert_eq!(
            DefineError::ChangeReadonlyValue.message(),
            "Attempting to change value of a readonly property."
        );
        assert_eq!(
            DefineError::ChangeGetter.message(),
            "Attempting to change the getter of an unconfigurable property."
        );
        assert_eq!(
            DefineError::ChangeSetter.message(),
            "Attempting to change the setter of an unconfigurable property."
        );
    }

    #[test]
    fn orders_indices_strings_then_symbols() {
        let mut keys = vec![
            PropertyKey::from("b"),
            PropertyKey::from("10"),
            PropertyKey::from("2"),
            PropertyKey::symbol(SymbolId::new(0)),
            PropertyKey::from("01"),
            PropertyKey::from("0"),
            PropertyKey::from("a"),
            PropertyKey::symbol(SymbolId::new(1)),
            PropertyKey::from("4294967295"),
            PropertyKey::from("4294967294"),
            PropertyKey::from(""),
        ];

        order_own_keys(&mut keys);

        assert_eq!(
            keys,
            vec![
                PropertyKey::from("0"),
                PropertyKey::from("2"),
                PropertyKey::from("10"),
                PropertyKey::from("4294967294"),
                PropertyKey::from("b"),
                PropertyKey::from("01"),
                PropertyKey::from("a"),
                PropertyKey::from("4294967295"),
                PropertyKey::from(""),
                PropertyKey::symbol(SymbolId::new(0)),
                PropertyKey::symbol(SymbolId::new(1)),
            ]
        );
    }

    #[test]
    fn orders_lone_surrogate_strings_without_reencoding() {
        let mut keys = vec![
            PropertyKey::String(vec![0xD800]),
            PropertyKey::from("1"),
            PropertyKey::String(vec![0xDC00, 0x0061]),
            PropertyKey::from("0"),
        ];

        order_own_keys(&mut keys);

        assert_eq!(
            keys,
            vec![
                PropertyKey::from("0"),
                PropertyKey::from("1"),
                PropertyKey::String(vec![0xD800]),
                PropertyKey::String(vec![0xDC00, 0x0061]),
            ]
        );
    }

    #[test]
    fn validates_property_descriptions() {
        assert_eq!(
            to_property_descriptor::<u8>(None, |_| false, |_| false),
            Err(DescriptorError::NotAnObject)
        );

        let fields = DescriptorFields {
            value: None,
            writable: None,
            enumerable: Some(true),
            configurable: None,
            get: Some(1),
            set: None,
        };
        assert_eq!(
            fields.validate(|_| false, |_| false),
            Err(DescriptorError::GetterNotCallable)
        );

        let fields = DescriptorFields {
            value: None,
            writable: None,
            enumerable: None,
            configurable: None,
            get: None,
            set: Some(1),
        };
        assert_eq!(
            fields.validate(|_| false, |_| false),
            Err(DescriptorError::SetterNotCallable)
        );

        let fields = DescriptorFields {
            value: Some(1),
            writable: None,
            enumerable: None,
            configurable: None,
            get: Some(0),
            set: None,
        };
        assert_eq!(
            fields.validate(|value| *value == 0, |value| *value == 0),
            Err(DescriptorError::ValueOnAccessor)
        );

        let fields = DescriptorFields {
            value: None,
            writable: Some(true),
            enumerable: None,
            configurable: None,
            get: Some(0),
            set: None,
        };
        assert_eq!(
            fields.validate(|value| *value == 0, |value| *value == 0),
            Err(DescriptorError::WritableOnAccessor)
        );

        let fields = DescriptorFields {
            value: None,
            writable: None,
            enumerable: Some(false),
            configurable: Some(true),
            get: Some(0),
            set: None,
        };
        assert_eq!(
            fields.validate(|value| *value == 0, |value| *value == 0),
            Ok(Descriptor::Accessor {
                get: Some(0),
                set: None,
                enumerable: Some(false),
                configurable: Some(true),
            })
        );

        let fields = DescriptorFields::<u8> {
            value: None,
            writable: None,
            enumerable: Some(false),
            configurable: Some(true),
            get: None,
            set: None,
        };
        assert_eq!(
            fields.validate(|_| false, |_| false),
            Ok(Descriptor::generic(Some(false), Some(true)))
        );

        let fields = DescriptorFields {
            value: Some(9),
            writable: Some(false),
            enumerable: None,
            configurable: None,
            get: None,
            set: None,
        };
        assert_eq!(
            fields.validate(|_| false, |_| false),
            Ok(Descriptor::data(Some(9), Some(false), None, None))
        );
    }

    fn same_value(left: &u8, right: &u8) -> bool {
        left == right
    }

    fn same_accessor(left: &u8, right: &u8) -> bool {
        left == right
    }

    #[test]
    fn creates_new_properties_with_defaults() {
        assert_eq!(
            validate_and_apply::<u8>(
                None,
                true,
                &Descriptor::data(Some(3), Some(true), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::data(3, true, false, false))
        );

        assert_eq!(
            validate_and_apply::<u8>(
                None,
                true,
                &Descriptor::empty(),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::data(0, false, false, false))
        );

        assert_eq!(
            validate_and_apply::<u8>(
                None,
                true,
                &Descriptor::accessor(Some(1), None, Some(true), None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::accessor(1, 0, true, false))
        );

        assert_eq!(
            validate_and_apply::<u8>(
                None,
                false,
                &Descriptor::data(Some(3), None, None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::NotExtensible)
        );
    }

    #[test]
    fn enforces_unconfigurable_and_readonly_invariants() {
        let frozen = Property::data(1, false, false, false);

        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::generic(None, Some(true)),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeConfigurable)
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::generic(Some(true), None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeEnumerable)
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::data(None, Some(true), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeWritable)
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::data(Some(2), None, None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeReadonlyValue)
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::data(Some(1), None, None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(frozen.clone())
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::data(None, Some(false), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(frozen.clone())
        );
        assert_eq!(
            validate_and_apply(
                Some(&frozen),
                true,
                &Descriptor::accessor(Some(2), Some(3), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeAccessMechanism)
        );
    }

    #[test]
    fn applies_generic_and_kind_changes() {
        let data = Property::data(1, true, true, true);
        assert_eq!(
            validate_and_apply(
                Some(&data),
                true,
                &Descriptor::generic(Some(false), Some(false)),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::data(1, true, false, false))
        );

        assert_eq!(
            validate_and_apply(
                Some(&data),
                true,
                &Descriptor::accessor(Some(7), None, None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::accessor(7, 0, true, true))
        );

        let accessor = Property::accessor(1, 2, true, true);
        assert_eq!(
            validate_and_apply(
                Some(&accessor),
                true,
                &Descriptor::data(Some(5), None, None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::data(5, false, true, true))
        );

        assert_eq!(
            validate_and_apply(
                Some(&accessor),
                true,
                &Descriptor::data(None, Some(true), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(Property::data(0, true, true, true))
        );
    }

    #[test]
    fn accessor_identity_and_same_value_are_distinct() {
        let accessor = Property::accessor(1, 2, false, false);

        assert_eq!(
            validate_and_apply(
                Some(&accessor),
                true,
                &Descriptor::accessor(Some(1), Some(3), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeSetter)
        );
        assert_eq!(
            validate_and_apply(
                Some(&accessor),
                true,
                &Descriptor::accessor(Some(3), Some(2), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Err(DefineError::ChangeGetter)
        );
        assert_eq!(
            validate_and_apply(
                Some(&accessor),
                true,
                &Descriptor::accessor(Some(1), Some(2), None, None),
                &0,
                same_value,
                same_accessor,
            ),
            Ok(accessor.clone())
        );
    }

    fn hex(units: &[u16]) -> String {
        units.iter().map(|unit| format!("{unit:04x}")).collect()
    }

    fn js_string(units: &[u16]) -> String {
        let mut literal = String::from("\"");
        for &unit in units {
            match unit {
                0x22 => literal.push_str("\\\""),
                0x5C => literal.push_str("\\\\"),
                0x0A => literal.push_str("\\n"),
                0x0D => literal.push_str("\\r"),
                0x09 => literal.push_str("\\t"),
                0x20..=0x7E => literal.push(char::from(unit as u8)),
                _ => literal.push_str(&format!("\\u{unit:04X}")),
            }
        }
        literal.push('"');
        literal
    }

    fn js_string_str(value: &str) -> String {
        js_string(&value.encode_utf16().collect::<Vec<_>>())
    }

    fn encode_key(key: &PropertyKey) -> String {
        match key {
            PropertyKey::String(units) => format!("k:{}", hex(units)),
            PropertyKey::Symbol(identity) => format!("y:{}", identity.get()),
        }
    }

    fn native_jsc() -> std::path::PathBuf {
        let path = std::env::var_os("NATIVE_JSC")
            .map(std::path::PathBuf::from)
            .expect("set NATIVE_JSC to the native jsc shell");
        assert!(
            path.is_file(),
            "NATIVE_JSC does not point to a file: {}",
            path.display()
        );
        path
    }

    fn run_javascript(name: &str, script: &str) {
        let path =
            std::env::temp_dir().join(format!("jsc-rs-property-{}-{name}.js", std::process::id()));
        std::fs::write(&path, script).expect("write jsc script");

        let output = std::process::Command::new(native_jsc())
            .arg(&path)
            .output()
            .expect("run native jsc");
        let _ = std::fs::remove_file(&path);

        assert!(
            output.status.success(),
            "jsc differential test {name} failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    fn ordering_preamble() -> String {
        String::from(
            r#""use strict";
let failures = 0;
function encodeString(value) {
    let result = "";
    for (let index = 0; index < value.length; index++) {
        let unit = value.charCodeAt(index).toString(16);
        while (unit.length < 4)
            unit = "0" + unit;
        result += unit;
    }
    return result;
}
function check(label, actual, expected) {
    if (actual !== expected) {
        failures++;
        print("FAIL " + label + " got=" + actual + " expected=" + expected);
    }
}
const symbols = [];
for (let index = 0; index < 4; index++)
    symbols.push(Symbol("s" + index));
const symbolIds = new Map(symbols.map((symbol, index) => [symbol, index]));
"#,
        )
    }

    #[test]
    #[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
    fn differential_own_key_ordering() {
        let cases = vec![
            vec![],
            vec![
                PropertyKey::from("10"),
                PropertyKey::from("2"),
                PropertyKey::from("1"),
                PropertyKey::from("0"),
            ],
            vec![
                PropertyKey::from("b"),
                PropertyKey::from("a"),
                PropertyKey::from("c"),
            ],
            vec![
                PropertyKey::from("b"),
                PropertyKey::from("2"),
                PropertyKey::from("a"),
                PropertyKey::from("0"),
                PropertyKey::from("01"),
                PropertyKey::from("4294967295"),
                PropertyKey::from("4294967294"),
                PropertyKey::from("-0"),
                PropertyKey::from("1.5"),
            ],
            vec![
                PropertyKey::from("b"),
                PropertyKey::symbol(SymbolId::new(0)),
                PropertyKey::from("1"),
                PropertyKey::symbol(SymbolId::new(1)),
                PropertyKey::from("a"),
                PropertyKey::from("0"),
                PropertyKey::symbol(SymbolId::new(2)),
            ],
            vec![
                PropertyKey::from(""),
                PropertyKey::from("\u{0000}"),
                PropertyKey::from("a\u{0000}b"),
                PropertyKey::String(vec![0xD800]),
                PropertyKey::String(vec![0xDC00]),
                PropertyKey::String(vec![0x0061, 0xD800]),
                PropertyKey::String(vec![0xD83D, 0xDE00]),
            ],
            vec![
                PropertyKey::from("4294967294"),
                PropertyKey::from("4294967295"),
                PropertyKey::from("4294967293"),
                PropertyKey::from("000"),
                PropertyKey::from("0"),
                PropertyKey::from("00"),
                PropertyKey::from("01"),
                PropertyKey::from("1"),
                PropertyKey::from("4294967296"),
            ],
            vec![
                PropertyKey::from("0.0"),
                PropertyKey::from("1e0"),
                PropertyKey::from("+1"),
                PropertyKey::from(" 1"),
                PropertyKey::from("1 "),
                PropertyKey::from("0x1"),
                PropertyKey::from("NaN"),
                PropertyKey::from("Infinity"),
                PropertyKey::from("-Infinity"),
                PropertyKey::from("-0"),
                PropertyKey::from("-1"),
            ],
            vec![
                PropertyKey::symbol(SymbolId::new(0)),
                PropertyKey::symbol(SymbolId::new(1)),
            ],
            vec![
                PropertyKey::from("z"),
                PropertyKey::from("9"),
                PropertyKey::symbol(SymbolId::new(2)),
                PropertyKey::from("4"),
                PropertyKey::from("04"),
                PropertyKey::from("y"),
                PropertyKey::symbol(SymbolId::new(0)),
                PropertyKey::from("19"),
                PropertyKey::from("4294967294"),
                PropertyKey::from("-"),
                PropertyKey::symbol(SymbolId::new(3)),
            ],
        ];

        let mut script = ordering_preamble();
        for (case_index, case) in cases.iter().enumerate() {
            let mut ordered = case.clone();
            order_own_keys(&mut ordered);
            let expected = ordered.iter().map(encode_key).collect::<Vec<_>>().join(",");
            let label = format!("order {case_index}");

            script.push_str("{\n    const object = {};\n");
            for key in case {
                let expression = match key {
                    PropertyKey::String(units) => js_string(units),
                    PropertyKey::Symbol(identity) => format!("symbols[{}]", identity.get()),
                };
                script.push_str(&format!(
                    "    Object.defineProperty(object, {expression}, {{value: 1, enumerable: true, configurable: true}});\n"
                ));
            }
            script.push_str(&format!(
                "    check({}, Reflect.ownKeys(object).map(key => typeof key === \"symbol\" ? \"y:\" + symbolIds.get(key) : \"k:\" + encodeString(key)).join(\",\"), {});\n}}\n",
                js_string_str(&label),
                js_string_str(&expected),
            ));
        }

        script.push_str(
            "\nif (failures)\n    throw new Error(failures + \" differential mismatches\");\n",
        );
        run_javascript("own-key-ordering", &script);
    }

    #[derive(Clone, Debug, PartialEq)]
    enum Value {
        Undefined,
        Number(f64),
        Text(Vec<u16>),
        Function(u32),
    }

    fn is_undefined(value: &Value) -> bool {
        matches!(value, Value::Undefined)
    }

    fn is_callable(value: &Value) -> bool {
        matches!(value, Value::Function(_))
    }

    fn same_ecmascript_value(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Undefined, Value::Undefined) => true,
            (Value::Number(left), Value::Number(right)) => {
                if left.is_nan() && right.is_nan() {
                    true
                } else if *left == 0.0 && *right == 0.0 {
                    left.is_sign_negative() == right.is_sign_negative()
                } else {
                    left == right
                }
            }
            (Value::Text(left), Value::Text(right)) => left == right,
            (Value::Function(left), Value::Function(right)) => left == right,
            _ => false,
        }
    }

    fn same_ecmascript_accessor(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Undefined, Value::Undefined) => true,
            (Value::Function(left), Value::Function(right)) => left == right,
            _ => false,
        }
    }

    fn encode_value(value: &Value) -> String {
        match value {
            Value::Undefined => "u".to_owned(),
            Value::Number(number) if number.is_nan() => "n:NaN".to_owned(),
            Value::Number(number) if *number == 0.0 && number.is_sign_negative() => {
                "n:-0".to_owned()
            }
            Value::Number(number) => format!("n:{number}"),
            Value::Text(units) => format!("s:{}", hex(units)),
            Value::Function(identity) => format!("f:{identity}"),
        }
    }

    fn encode_property(property: &Property<Value>) -> String {
        match property {
            Property::Data {
                value,
                writable,
                enumerable,
                configurable,
            } => format!(
                "e{}c{}d:{}:w{}",
                u8::from(*enumerable),
                u8::from(*configurable),
                encode_value(value),
                u8::from(*writable),
            ),
            Property::Accessor {
                get,
                set,
                enumerable,
                configurable,
            } => format!(
                "e{}c{}a:{}:{}",
                u8::from(*enumerable),
                u8::from(*configurable),
                encode_value(get),
                encode_value(set),
            ),
        }
    }

    #[derive(Clone)]
    enum Change {
        Fields(DescriptorFields<Value>),
        NotObject(&'static str),
    }

    impl Change {
        fn expression(&self) -> String {
            match self {
                Self::Fields(fields) => fields_expression(fields),
                Self::NotObject(expression) => (*expression).to_owned(),
            }
        }
    }

    fn change_generic(enumerable: Option<bool>, configurable: Option<bool>) -> Change {
        Change::Fields(DescriptorFields {
            value: None,
            writable: None,
            enumerable,
            configurable,
            get: None,
            set: None,
        })
    }

    fn change_data(
        value: Option<Value>,
        writable: Option<bool>,
        enumerable: Option<bool>,
        configurable: Option<bool>,
    ) -> Change {
        Change::Fields(DescriptorFields {
            value,
            writable,
            enumerable,
            configurable,
            get: None,
            set: None,
        })
    }

    fn change_accessor(
        get: Option<Value>,
        set: Option<Value>,
        enumerable: Option<bool>,
        configurable: Option<bool>,
    ) -> Change {
        Change::Fields(DescriptorFields {
            value: None,
            writable: None,
            enumerable,
            configurable,
            get,
            set,
        })
    }

    fn value_expression(value: &Value) -> String {
        match value {
            Value::Undefined => "undefined".to_owned(),
            Value::Number(number) if number.is_nan() => "NaN".to_owned(),
            Value::Number(number) if *number == 0.0 && number.is_sign_negative() => "-0".to_owned(),
            Value::Number(number) => format!("{number}"),
            Value::Text(units) => js_string(units),
            Value::Function(identity) => format!("g{identity}"),
        }
    }

    fn fields_expression(fields: &DescriptorFields<Value>) -> String {
        let mut parts = Vec::new();
        if let Some(value) = &fields.value {
            parts.push(format!("value: {}", value_expression(value)));
        }
        if let Some(writable) = fields.writable {
            parts.push(format!("writable: {writable}"));
        }
        if let Some(enumerable) = fields.enumerable {
            parts.push(format!("enumerable: {enumerable}"));
        }
        if let Some(configurable) = fields.configurable {
            parts.push(format!("configurable: {configurable}"));
        }
        if let Some(get) = &fields.get {
            parts.push(format!("get: {}", value_expression(get)));
        }
        if let Some(set) = &fields.set {
            parts.push(format!("set: {}", value_expression(set)));
        }
        format!("{{ {} }}", parts.join(", "))
    }

    fn changes() -> Vec<Change> {
        vec![
            change_generic(None, None),
            change_generic(Some(false), None),
            change_generic(Some(true), None),
            change_generic(None, Some(false)),
            change_generic(None, Some(true)),
            change_generic(Some(true), Some(true)),
            change_data(Some(Value::Number(1.0)), None, None, None),
            change_data(Some(Value::Number(2.0)), None, None, None),
            change_data(Some(Value::Number(f64::NAN)), None, None, None),
            change_data(Some(Value::Number(-0.0)), None, None, None),
            change_data(Some(Value::Number(0.0)), None, None, None),
            change_data(
                Some(Value::Text("abc".encode_utf16().collect())),
                None,
                None,
                None,
            ),
            change_data(Some(Value::Undefined), None, None, None),
            change_data(None, Some(false), None, None),
            change_data(None, Some(true), None, None),
            change_data(Some(Value::Number(1.0)), Some(true), None, None),
            change_data(
                Some(Value::Number(1.0)),
                Some(false),
                Some(false),
                Some(false),
            ),
            change_data(Some(Value::Number(2.0)), Some(true), Some(true), Some(true)),
            change_accessor(Some(Value::Function(0)), None, None, None),
            change_accessor(Some(Value::Function(1)), None, None, None),
            change_accessor(None, Some(Value::Function(1)), None, None),
            change_accessor(None, Some(Value::Function(2)), None, None),
            change_accessor(
                Some(Value::Function(0)),
                Some(Value::Function(1)),
                None,
                None,
            ),
            change_accessor(
                Some(Value::Function(1)),
                Some(Value::Function(1)),
                None,
                None,
            ),
            change_accessor(
                Some(Value::Function(0)),
                Some(Value::Function(2)),
                None,
                None,
            ),
            change_accessor(Some(Value::Undefined), None, None, None),
            change_accessor(None, Some(Value::Undefined), None, None),
            change_accessor(Some(Value::Undefined), Some(Value::Undefined), None, None),
            change_accessor(Some(Value::Function(2)), None, Some(true), None),
            change_accessor(None, Some(Value::Function(0)), None, Some(false)),
            change_accessor(
                Some(Value::Function(0)),
                Some(Value::Function(1)),
                Some(false),
                Some(false),
            ),
            Change::Fields(DescriptorFields {
                value: Some(Value::Number(1.0)),
                writable: None,
                enumerable: None,
                configurable: None,
                get: Some(Value::Function(0)),
                set: None,
            }),
            Change::Fields(DescriptorFields {
                value: None,
                writable: Some(true),
                enumerable: None,
                configurable: None,
                get: Some(Value::Function(0)),
                set: None,
            }),
            change_accessor(Some(Value::Number(1.0)), None, None, None),
            change_accessor(None, Some(Value::Number(1.0)), None, None),
            Change::NotObject("null"),
            Change::NotObject("1"),
            Change::NotObject("\"x\""),
            Change::NotObject("undefined"),
        ]
    }

    fn initial_cases() -> Vec<(&'static str, Property<Value>, &'static str)> {
        vec![
            (
                "data-rwx",
                Property::data(Value::Number(1.0), true, true, true),
                "{ value: 1, writable: true, enumerable: true, configurable: true }",
            ),
            (
                "data-rw",
                Property::data(Value::Number(1.0), false, true, true),
                "{ value: 1, writable: false, enumerable: true, configurable: true }",
            ),
            (
                "data-ro",
                Property::data(Value::Number(1.0), true, false, false),
                "{ value: 1, writable: true, enumerable: false, configurable: false }",
            ),
            (
                "data-frozen",
                Property::data(Value::Number(1.0), false, false, false),
                "{ value: 1, writable: false, enumerable: false, configurable: false }",
            ),
            (
                "data-nan",
                Property::data(Value::Number(f64::NAN), false, false, false),
                "{ value: NaN, writable: false, enumerable: false, configurable: false }",
            ),
            (
                "data-minus-zero",
                Property::data(Value::Number(-0.0), false, false, false),
                "{ value: -0, writable: false, enumerable: false, configurable: false }",
            ),
            (
                "data-string",
                Property::data(
                    Value::Text("abc".encode_utf16().collect()),
                    false,
                    false,
                    false,
                ),
                "{ value: \"abc\", writable: false, enumerable: false, configurable: false }",
            ),
            (
                "data-undefined",
                Property::data(Value::Undefined, false, false, false),
                "{ value: undefined, writable: false, enumerable: false, configurable: false }",
            ),
            (
                "accessor-rw",
                Property::accessor(Value::Function(0), Value::Function(1), true, true),
                "{ get: g0, set: g1, enumerable: true, configurable: true }",
            ),
            (
                "accessor-frozen",
                Property::accessor(Value::Function(0), Value::Function(1), false, false),
                "{ get: g0, set: g1, enumerable: false, configurable: false }",
            ),
            (
                "accessor-undefined",
                Property::accessor(Value::Undefined, Value::Undefined, false, true),
                "{ get: undefined, set: undefined, enumerable: false, configurable: true }",
            ),
            (
                "accessor-half",
                Property::accessor(Value::Function(0), Value::Undefined, true, false),
                "{ get: g0, set: undefined, enumerable: true, configurable: false }",
            ),
        ]
    }

    fn expected_after(
        initial: Option<&Property<Value>>,
        extensible: bool,
        change: &Change,
    ) -> String {
        let descriptor = match change {
            Change::NotObject(_) => {
                return format!("err {}", DescriptorError::NotAnObject.message());
            }
            Change::Fields(fields) => {
                match to_property_descriptor(Some(fields.clone()), is_undefined, is_callable) {
                    Ok(descriptor) => descriptor,
                    Err(error) => return format!("err {}", error.message()),
                }
            }
        };

        match validate_and_apply(
            initial,
            extensible,
            &descriptor,
            &Value::Undefined,
            same_ecmascript_value,
            same_ecmascript_accessor,
        ) {
            Ok(property) => format!("ok {}", encode_property(&property)),
            Err(error) => format!("err {}", error.message()),
        }
    }

    fn redefinition_preamble() -> String {
        String::from(
            r#""use strict";
let failures = 0;
function g0() {}
function g1() {}
function g2() {}
const functionIds = new Map([[g0, 0], [g1, 1], [g2, 2]]);
function encodeString(value) {
    let result = "";
    for (let index = 0; index < value.length; index++) {
        let unit = value.charCodeAt(index).toString(16);
        while (unit.length < 4)
            unit = "0" + unit;
        result += unit;
    }
    return result;
}
function encodeValue(value) {
    if (value === undefined)
        return "u";
    if (typeof value === "number") {
        if (Number.isNaN(value))
            return "n:NaN";
        if (Object.is(value, -0))
            return "n:-0";
        return "n:" + String(value);
    }
    if (typeof value === "string")
        return "s:" + encodeString(value);
    if (typeof value === "function")
        return "f:" + functionIds.get(value);
    throw new Error("unsupported value");
}
function encodeDescriptor(descriptor) {
    let result = (descriptor.enumerable ? "e1" : "e0") + (descriptor.configurable ? "c1" : "c0");
    if (Object.prototype.hasOwnProperty.call(descriptor, "value"))
        return result + "d:" + encodeValue(descriptor.value) + ":w" + (descriptor.writable ? "1" : "0");
    return result + "a:" + encodeValue(descriptor.get) + ":" + encodeValue(descriptor.set);
}
function check(label, actual, expected) {
    if (actual !== expected) {
        failures++;
        print("FAIL " + label + " got=" + actual + " expected=" + expected);
    }
}
function runCase(label, initial, change, expected) {
    let object = {};
    Object.defineProperty(object, "p", initial);
    let actual;
    try {
        Object.defineProperty(object, "p", change);
        actual = "ok " + encodeDescriptor(Object.getOwnPropertyDescriptor(object, "p"));
    } catch (error) {
        actual = "err " + error.message;
    }
    check(label, actual, expected);
}
function runNewCase(label, change, extensible, expected) {
    let object = {};
    if (!extensible)
        Object.preventExtensions(object);
    let actual;
    try {
        Object.defineProperty(object, "p", change);
        let descriptor = Object.getOwnPropertyDescriptor(object, "p");
        actual = "ok " + (descriptor ? encodeDescriptor(descriptor) : "absent");
    } catch (error) {
        actual = "err " + error.message;
    }
    check(label, actual, expected);
}
"#,
        )
    }

    #[test]
    #[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
    fn differential_descriptor_redefinition() {
        let initial_cases = initial_cases();
        let changes = changes();
        let mut script = redefinition_preamble();

        for (initial_name, initial, initial_expression) in &initial_cases {
            for (change_index, change) in changes.iter().enumerate() {
                let label = format!("redefine {initial_name} {change_index}");
                let expected = expected_after(Some(initial), true, change);
                script.push_str(&format!(
                    "runCase({}, {}, {}, {});\n",
                    js_string_str(&label),
                    initial_expression,
                    change.expression(),
                    js_string_str(&expected),
                ));
            }
        }

        for (change_index, change) in changes.iter().enumerate() {
            for (extensible, suffix) in [(true, "extensible"), (false, "nonextensible")] {
                let label = format!("new {suffix} {change_index}");
                let expected = expected_after(None, extensible, change);
                script.push_str(&format!(
                    "runNewCase({}, {}, {}, {});\n",
                    js_string_str(&label),
                    change.expression(),
                    extensible,
                    js_string_str(&expected),
                ));
            }
        }

        script.push_str(
            "\nif (failures)\n    throw new Error(failures + \" differential mismatches\");\n",
        );
        run_javascript("descriptor-redefinition", &script);
    }
}
