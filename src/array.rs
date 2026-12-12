// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the sparse array storage, length handling and element
// mutation algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayConventions.h
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//   Source/JavaScriptCore/runtime/ArrayPrototype.h
//   Source/JavaScriptCore/runtime/ArrayPrototypeInlines.h
//   Source/JavaScriptCore/runtime/JSArray.cpp
//   Source/JavaScriptCore/runtime/JSArray.h
//   Source/JavaScriptCore/runtime/JSArrayInlines.h
//   Source/JavaScriptCore/runtime/JSObject.cpp
//   Source/JavaScriptCore/runtime/SparseArrayValueMap.h
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted files are covered by the following notice and are used under
// the GNU Lesser General Public License, version 2 or later. The BSD 3-Clause
// license above applies to the original jsc-rs work in this file; it does not
// replace or override the WebKit license terms.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2003-2019 Apple Inc. All rights reserved.
// Copyright (C) 2003-2021 Apple Inc. All rights reserved.
// Copyright (C) 2003-2023 Apple Inc. All rights reserved.
// Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
// Copyright (C) 2003 Peter Kelly (pmk@post.com)
// Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
// Copyright (C) 2007-2019 Apple Inc. All rights reserved.
// Copyright (C) 2016-2022 Apple Inc. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! Sparse JavaScript array storage and element mutation.
//!
//! [`Array`] keeps a dense prefix in a `Vec` and distant present elements in a
//! [`BTreeMap`], so a hole is absence and is distinct from a present
//! `undefined` value. Lengths up to [`MAX_ARRAY_LENGTH`] and indices up to
//! [`MAX_ARRAY_INDEX`] follow the ECMAScript array-index rules. Operations
//! touch only stored elements, so sparse arrays with multi-billion lengths stay
//! cheap while dense arrays use direct indexing and linear traversal.
//!
//! The module implements the storage-facing parts of `JSArray` and
//! `Array.prototype`: `push`, `pop`, `shift`, `unshift`, `reverse`, `slice`
//! and `splice`, plus length truncation and the non-configurable,
//! non-enumerable length descriptor rules. Each element also carries its
//! writable, enumerable and configurable attributes, so a non-configurable
//! element makes deletion fail and a non-writable element makes a write fail.
//! Mutating methods follow JavaScriptCore's slow paths: when a write, deletion
//! or length update fails they keep the mutations performed so far, in the
//! same order, and then report the error. This includes removing `pop` and
//! `shift` elements before a non-writable length is rejected and partially
//! truncating an array that contains a non-configurable index. Properties
//! inherited from `Array.prototype`, proxies and accessors are out of scope.
//! Indices at or above [`MAX_ARRAY_LENGTH`] are rejected instead of becoming
//! ordinary string-named properties, and growth past [`MAX_ARRAY_LENGTH`] is
//! rejected before appending.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};

/// The largest valid array length, `2^32 - 1`.
pub const MAX_ARRAY_LENGTH: u32 = u32::MAX;

/// The largest valid array index, `2^32 - 2`.
pub const MAX_ARRAY_INDEX: u32 = MAX_ARRAY_LENGTH - 1;

/// Errors produced by array storage operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A length was negative, fractional, or greater than [`MAX_ARRAY_LENGTH`].
    InvalidLength,
    /// An operation would grow the array past [`MAX_ARRAY_LENGTH`].
    LengthExceeded,
    /// A value is not a valid array index.
    InvalidIndex,
    /// The `length` property is not writable.
    LengthNotWritable,
    /// The `length` property is not configurable.
    LengthNotConfigurable,
    /// The `length` property is not enumerable.
    LengthNotEnumerable,
    /// A present element is not configurable, so it cannot be deleted.
    ElementNotConfigurable,
    /// A present element is not writable, so its value cannot be changed.
    ElementNotWritable,
    /// A present element's enumerable attribute cannot be changed.
    ElementNotEnumerable,
}

impl Error {
    /// The ECMAScript error type raised for this condition.
    pub fn js_name(self) -> &'static str {
        match self {
            Self::InvalidLength | Self::LengthExceeded | Self::InvalidIndex => "RangeError",
            Self::LengthNotWritable
            | Self::LengthNotConfigurable
            | Self::LengthNotEnumerable
            | Self::ElementNotConfigurable
            | Self::ElementNotWritable
            | Self::ElementNotEnumerable => "TypeError",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLength => "invalid array length",
            Self::LengthExceeded => "length exceeded the maximum array length",
            Self::InvalidIndex => "invalid array index",
            Self::LengthNotWritable => "array length is not writable",
            Self::LengthNotConfigurable => "array length is not configurable",
            Self::LengthNotEnumerable => "array length is not enumerable",
            Self::ElementNotConfigurable => "element is not configurable",
            Self::ElementNotWritable => "element is not writable",
            Self::ElementNotEnumerable => "element is not enumerable",
        })
    }
}

impl std::error::Error for Error {}

/// The writable, enumerable and configurable attributes of an element.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElementAttributes {
    /// Whether the element's value accepts writes.
    pub writable: bool,
    /// Whether the element is visible to enumeration.
    pub enumerable: bool,
    /// Whether the element can be deleted or redefined freely.
    pub configurable: bool,
}

impl ElementAttributes {
    /// Creates attributes with all flags set, the default for a new element.
    pub const fn all() -> Self {
        Self {
            writable: true,
            enumerable: true,
            configurable: true,
        }
    }
}

impl Default for ElementAttributes {
    fn default() -> Self {
        Self::all()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Element<T> {
    value: T,
    attributes: ElementAttributes,
}

impl<T> Element<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            attributes: ElementAttributes::all(),
        }
    }
}

/// Dense storage keeps a direct array prefix and falls back to a sparse map for
/// distant indices. Sparse keys are always at or beyond `dense.len()`.
#[derive(Clone, Debug)]
struct ElementStore<T> {
    dense: Vec<Option<Element<T>>>,
    sparse: BTreeMap<u32, Element<T>>,
}

impl<T> Default for ElementStore<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: PartialEq> PartialEq for ElementStore<T> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<T: Eq> Eq for ElementStore<T> {}

impl<T> ElementStore<T> {
    const fn new() -> Self {
        Self {
            dense: Vec::new(),
            sparse: BTreeMap::new(),
        }
    }

    fn with_dense_length(length: usize) -> Self {
        let mut dense = Vec::with_capacity(length);
        dense.resize_with(length, || None);
        Self {
            dense,
            sparse: BTreeMap::new(),
        }
    }

    fn get(&self, index: u32) -> Option<&Element<T>> {
        if let Some(slot) = self.dense.get(index as usize) {
            slot.as_ref()
        } else {
            self.sparse.get(&index)
        }
    }

    fn get_mut(&mut self, index: u32) -> Option<&mut Element<T>> {
        if let Some(slot) = self.dense.get_mut(index as usize) {
            slot.as_mut()
        } else {
            self.sparse.get_mut(&index)
        }
    }

    fn contains_key(&self, index: u32) -> bool {
        self.get(index).is_some()
    }

    fn insert(&mut self, index: u32, element: Element<T>) {
        if let Some(slot) = self.dense.get_mut(index as usize) {
            *slot = Some(element);
            return;
        }
        // Grow the dense prefix only when the new index is close enough that
        // the intervening holes cannot dominate memory.
        const DENSE_GAP: usize = 1024;
        let next = index as usize + 1;
        if next <= self.dense.len().saturating_add(DENSE_GAP) {
            self.grow_dense(next);
            self.dense[index as usize] = Some(element);
        } else {
            self.sparse.insert(index, element);
        }
    }

    fn grow_dense(&mut self, length: usize) {
        let old_length = self.dense.len();
        if length <= old_length {
            return;
        }
        self.dense.resize_with(length, || None);
        if !self.sparse.is_empty() {
            let start = u32::try_from(old_length).unwrap_or(u32::MAX);
            let end = u32::try_from(length).unwrap_or(u32::MAX);
            let moved: Vec<u32> = self
                .sparse
                .range(start..end)
                .map(|(&index, _)| index)
                .collect();
            for index in moved {
                if let Some(element) = self.sparse.remove(&index) {
                    self.dense[index as usize] = Some(element);
                }
            }
        }
    }

    fn remove(&mut self, index: u32) -> Option<Element<T>> {
        if let Some(slot) = self.dense.get_mut(index as usize) {
            slot.take()
        } else {
            self.sparse.remove(&index)
        }
    }

    fn iter(&self) -> impl Iterator<Item = (u32, &Element<T>)> {
        self.dense
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| slot.as_ref().map(|element| (index as u32, element)))
            .chain(self.sparse.iter().map(|(&index, element)| (index, element)))
    }

    fn keys(&self) -> impl Iterator<Item = u32> {
        self.iter().map(|(index, _)| index)
    }

    fn range(&self, range: std::ops::Range<u32>) -> impl Iterator<Item = (u32, &Element<T>)> {
        let dense_start = (range.start as usize).min(self.dense.len());
        let dense_end = (range.end as usize).min(self.dense.len());
        self.dense[dense_start..dense_end]
            .iter()
            .enumerate()
            .filter_map(move |(offset, slot)| {
                slot.as_ref()
                    .map(|element| ((dense_start + offset) as u32, element))
            })
            .chain(
                self.sparse
                    .range(range)
                    .map(|(&index, element)| (index, element)),
            )
    }

    fn truncate(&mut self, length: u32) {
        self.dense.truncate(length as usize);
        self.dense.shrink_to_fit();
        let keys: Vec<u32> = self
            .sparse
            .range(length..)
            .map(|(&index, _)| index)
            .collect();
        for index in keys {
            self.sparse.remove(&index);
        }
    }

    fn estimated_size(&self) -> usize {
        const TREE_NODE_OVERHEAD: usize = 3 * std::mem::size_of::<usize>();
        self.dense.capacity() * std::mem::size_of::<Option<Element<T>>>()
            + self.sparse.len()
                * (std::mem::size_of::<u32>()
                    + std::mem::size_of::<Element<T>>()
                    + TREE_NODE_OVERHEAD)
    }
}

/// A sparse JavaScript array with element storage but no prototype chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Array<T> {
    length: u32,
    length_writable: bool,
    elements: ElementStore<T>,
}

impl<T> Default for Array<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Array<T> {
    /// Creates an empty array with a writable length.
    pub const fn new() -> Self {
        Self {
            length: 0,
            length_writable: true,
            elements: ElementStore::new(),
        }
    }

    /// Creates an array of `length` holes with a writable length.
    pub fn with_length(length: u64) -> Result<Self, Error> {
        Ok(Self {
            length: check_length(length)?,
            length_writable: true,
            elements: ElementStore::new(),
        })
    }

    /// Creates an array of `length` holes whose dense prefix is allocated
    /// immediately. Callers use this for results they expect to fill densely.
    pub fn with_length_dense(length: u64) -> Result<Self, Error> {
        let length = check_length(length)?;
        Ok(Self {
            length,
            length_writable: true,
            elements: ElementStore::with_dense_length(length as usize),
        })
    }

    /// Returns the array length.
    pub const fn length(&self) -> u32 {
        self.length
    }

    /// Approximate heap bytes owned by the element storage. The object model
    /// charges this to the tracing heap so dense result arrays trigger GC.
    pub(crate) fn estimated_size(&self) -> usize {
        std::mem::size_of::<Self>() + self.elements.estimated_size()
    }

    /// Returns whether the length property accepts writes.
    pub const fn is_length_writable(&self) -> bool {
        self.length_writable
    }

    /// Returns whether `index` is a present element rather than a hole.
    pub fn has(&self, index: u64) -> bool {
        valid_index(index).is_some_and(|index| self.elements.contains_key(index))
    }

    /// Returns the element at `index`, or `None` for a hole or invalid index.
    pub fn get(&self, index: u64) -> Option<&T> {
        valid_index(index).and_then(|index| self.elements.get(index).map(|element| &element.value))
    }

    /// Returns the attributes of the element at `index`, or `None` for a hole.
    pub fn attributes(&self, index: u64) -> Option<ElementAttributes> {
        valid_index(index)
            .and_then(|index| self.elements.get(index).map(|element| element.attributes))
    }

    /// Iterates over present elements in ascending index order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.elements
            .iter()
            .map(|(index, element)| (index, &element.value))
    }

    /// Writes `value` at `index`, extending the length when needed.
    pub fn set(&mut self, index: u64, value: T) -> Result<(), Error> {
        let index = valid_index(index).ok_or(Error::InvalidIndex)?;
        self.put_element(index, value)
    }

    /// Removes the element at `index` and reports whether it was present.
    ///
    /// A non-configurable element cannot be removed and is reported as absent.
    pub fn delete(&mut self, index: u64) -> bool {
        let Some(index) = valid_index(index) else {
            return false;
        };
        match self.elements.get(index) {
            Some(element) if !element.attributes.configurable => false,
            Some(_) => {
                self.elements.remove(index);
                true
            }
            None => false,
        }
    }

    /// Defines an own element and its descriptor attributes.
    ///
    /// This models `Object.defineProperty` on an array index. Redefining a
    /// non-configurable element keeps its configurable and enumerable flags
    /// and cannot revive a non-writable value.
    pub fn define_element(
        &mut self,
        index: u64,
        value: T,
        attributes: ElementAttributes,
    ) -> Result<(), Error> {
        let index = valid_index(index).ok_or(Error::InvalidIndex)?;
        if index >= self.length && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if let Some(element) = self.elements.get_mut(index) {
            let current = element.attributes;
            if !current.configurable {
                if attributes.configurable {
                    return Err(Error::ElementNotConfigurable);
                }
                if attributes.enumerable != current.enumerable {
                    return Err(Error::ElementNotEnumerable);
                }
                if !current.writable {
                    // The value cannot be compared without an equality bound,
                    // so every redefine is rejected rather than accepting an
                    // unchanged value.
                    return Err(Error::ElementNotWritable);
                }
            }
            element.value = value;
            element.attributes = attributes;
            return Ok(());
        }
        self.elements.insert(index, Element { value, attributes });
        if index >= self.length {
            self.length = index + 1;
        }
        Ok(())
    }

    /// Stores an element whose new attributes the caller has already validated
    /// with the ordinary `ValidateAndApplyPropertyDescriptor` rules, replacing
    /// any element at `index`.
    ///
    /// Unlike [`Array::define_element`] this does not re-judge changes to a
    /// non-configurable element, which the caller has already allowed (for
    /// example redefining a non-writable element with its own value). It still
    /// refuses to create an element at or beyond a non-writable length, and it
    /// extends the length to `index + 1` for a new highest element.
    pub fn store_element(
        &mut self,
        index: u64,
        value: T,
        attributes: ElementAttributes,
    ) -> Result<(), Error> {
        let index = valid_index(index).ok_or(Error::InvalidIndex)?;
        if index >= self.length && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.elements.insert(index, Element { value, attributes });
        if index >= self.length {
            self.length = index + 1;
        }
        Ok(())
    }

    /// Sets the length, deleting elements at or above a shorter length.
    pub fn set_length(&mut self, length: u64) -> Result<(), Error> {
        self.resize(check_length(length)?)
    }

    /// Implements the non-configurable, non-enumerable `length` descriptor.
    ///
    /// `value` truncates or extends the array, `writable` can only go from
    /// `true` to `false`, and requests to make the property configurable or
    /// enumerable are rejected.
    pub fn define_length(
        &mut self,
        value: Option<u64>,
        writable: Option<bool>,
        enumerable: Option<bool>,
        configurable: Option<bool>,
    ) -> Result<(), Error> {
        let value = value.map(check_length).transpose()?;
        if configurable == Some(true) {
            return Err(Error::LengthNotConfigurable);
        }
        if enumerable == Some(true) {
            return Err(Error::LengthNotEnumerable);
        }
        if writable == Some(true) && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if let Some(value) = value {
            if !self.length_writable && value != self.length {
                return Err(Error::LengthNotWritable);
            }
            if value != self.length {
                // A truncation that stops at a non-configurable element still
                // applies the requested writability (ArraySetLength step 17.b
                // and JSArray::defineOwnProperty), then reports the failure.
                if let Err(error) = self.resize(value) {
                    if let Some(writable) = writable {
                        self.length_writable = writable;
                    }
                    return Err(error);
                }
            }
        }
        if let Some(writable) = writable {
            self.length_writable = writable;
        }
        Ok(())
    }

    /// Makes the length non-writable. It cannot become writable again.
    pub fn set_length_writable(&mut self, writable: bool) -> Result<(), Error> {
        self.define_length(None, Some(writable), None, None)
    }

    /// The length property is non-configurable, so it can never be deleted.
    pub fn delete_length(&mut self) -> Result<(), Error> {
        Err(Error::LengthNotConfigurable)
    }

    /// Appends one element and returns the new length.
    pub fn push(&mut self, value: T) -> Result<u32, Error> {
        self.push_many(vec![value])
    }

    /// Appends elements in order and returns the new length.
    pub fn push_many(&mut self, values: Vec<T>) -> Result<u32, Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        let count = values.len();
        let new_length = u64::from(self.length) + count as u64;
        if new_length > u64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }
        let start = self.length;
        for (offset, value) in values.into_iter().enumerate() {
            self.elements
                .insert(start + offset as u32, Element::new(value));
        }
        self.length = new_length as u32;
        Ok(self.length)
    }

    /// Removes and returns the last element, or `None` for an empty array.
    ///
    /// With a non-writable length the element (or trailing hole) is deleted
    /// first and the length update then fails, leaving the length unchanged.
    pub fn pop(&mut self) -> Result<Option<T>, Error> {
        if self.length == 0 {
            return if self.length_writable {
                Ok(None)
            } else {
                Err(Error::LengthNotWritable)
            };
        }

        let index = self.length - 1;
        let value = match self.elements.get(index) {
            Some(element) if element.attributes.configurable => {
                self.elements.remove(index).map(|element| element.value)
            }
            Some(_) => return Err(Error::ElementNotConfigurable),
            None => None,
        };
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.length = index;
        Ok(value)
    }

    /// Removes and returns the first element, moving the remaining elements.
    pub fn shift(&mut self) -> Result<Option<T>, Error>
    where
        T: Clone,
    {
        let length = self.length;
        if length == 0 {
            return if self.length_writable {
                Ok(None)
            } else {
                Err(Error::LengthNotWritable)
            };
        }

        let result = self.elements.get(0).map(|element| element.value.clone());
        self.shift_range(0, 1, 0, length)?;
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.length = length - 1;
        Ok(result)
    }

    /// Inserts one element at the front and returns the new length.
    pub fn unshift(&mut self, value: T) -> Result<u32, Error>
    where
        T: Clone,
    {
        self.unshift_many(vec![value])
    }

    /// Inserts elements at the front in order and returns the new length.
    pub fn unshift_many(&mut self, values: Vec<T>) -> Result<u32, Error>
    where
        T: Clone,
    {
        let count = values.len() as u64;
        let new_length = u64::from(self.length) + count;
        if new_length > u64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }
        if count == 0 {
            // JavaScriptCore still assigns the unchanged length, which fails
            // when the length property is not writable.
            return if self.length_writable {
                Ok(self.length)
            } else {
                Err(Error::LengthNotWritable)
            };
        }

        let count = count as u32;
        self.unshift_range(0, 0, count, self.length)?;
        for (offset, value) in values.into_iter().enumerate() {
            self.put_element(offset as u32, value)?;
        }
        self.length = new_length as u32;
        Ok(self.length)
    }

    /// Reverses the element order in place, preserving holes and attributes.
    pub fn reverse(&mut self) -> Result<(), Error>
    where
        T: Clone,
    {
        let length = self.length;
        if length <= 1 {
            return Ok(());
        }

        let middle = length / 2;
        let mut pairs = BTreeSet::new();
        for index in self.elements.keys() {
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
            let lower_exists = self.elements.contains_key(lower);
            let lower_value = self
                .elements
                .get(lower)
                .map(|element| element.value.clone());
            let upper_exists = self.elements.contains_key(upper);
            let upper_value = self
                .elements
                .get(upper)
                .map(|element| element.value.clone());

            if !lower_exists && !upper_exists {
                continue;
            }
            if upper_exists {
                self.put_element(lower, upper_value.expect("checked present"))?;
            } else {
                self.delete_element(lower)?;
            }
            if lower_exists {
                self.put_element(upper, lower_value.expect("checked present"))?;
            } else {
                self.delete_element(upper)?;
            }
        }
        Ok(())
    }

    /// Copies a range into a new array, preserving holes.
    ///
    /// Negative bounds count from the end, and a missing end means the array
    /// length. A start past the end produces an empty array.
    pub fn slice(&self, start: i64, end: Option<i64>) -> Self
    where
        T: Clone,
    {
        let length = i64::from(self.length);
        let begin = relative_index(start, length);
        let end = end.map_or(length, |end| relative_index(end, length));
        let end = end.max(begin);
        let count = end - begin;

        let mut result = Self {
            length: count as u32,
            length_writable: true,
            elements: ElementStore::new(),
        };
        for (index, element) in self.elements.range(begin as u32..end as u32) {
            result
                .elements
                .insert(index - begin as u32, Element::new(element.value.clone()));
        }
        result
    }

    /// Removes, replaces and inserts elements and returns the removed array.
    ///
    /// `delete_count` of `None` removes through the end. Negative start counts
    /// from the end, and an out-of-range delete count is clamped. Failures
    /// during shifting, insertion or the final length update keep the earlier
    /// element mutations, matching JavaScriptCore's slow paths.
    pub fn splice<I>(
        &mut self,
        start: i64,
        delete_count: Option<i64>,
        items: I,
    ) -> Result<Self, Error>
    where
        I: IntoIterator<Item = T>,
        T: Clone,
    {
        let length = self.length;
        let length_i = i64::from(length);
        let begin = relative_index(start, length_i);
        let delete_count = delete_count.map_or(length_i - begin, |count| {
            if count < 0 {
                0
            } else {
                count.min(length_i - begin)
            }
        });
        let items = items.into_iter().collect::<Vec<_>>();
        let item_count = items.len() as i64;
        let new_length = length_i - delete_count + item_count;
        if new_length > i64::from(MAX_ARRAY_LENGTH) {
            return Err(Error::LengthExceeded);
        }

        let begin = begin as u32;
        let delete_count = delete_count as u32;
        let item_count = items.len() as u32;

        let mut removed = Self {
            length: delete_count,
            length_writable: true,
            elements: ElementStore::new(),
        };
        for (index, element) in self.elements.range(begin..begin + delete_count) {
            removed
                .elements
                .insert(index - begin, Element::new(element.value.clone()));
        }

        if item_count < delete_count {
            self.shift_range(begin, delete_count, item_count, length)?;
        } else if item_count > delete_count {
            self.unshift_range(begin, delete_count, item_count, length)?;
        }
        for (offset, value) in items.into_iter().enumerate() {
            self.put_element(begin + offset as u32, value)?;
        }
        // The final length assignment happens after every element mutation and
        // still fails on a non-writable length, even when the value is equal.
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.length = new_length as u32;
        Ok(removed)
    }

    fn resize(&mut self, length: u32) -> Result<(), Error> {
        if !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        if length < self.length {
            // Sparse truncation walks the present indices from the highest
            // down. The first non-configurable index stops the walk at
            // index + 1, so higher configurable indices stay deleted.
            let keys = self
                .elements
                .range(length..self.length)
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            for index in keys.into_iter().rev() {
                let configurable = self
                    .elements
                    .get(index)
                    .is_some_and(|element| element.attributes.configurable);
                if !configurable {
                    self.length = index + 1;
                    self.elements.truncate(index + 1);
                    return Err(Error::ElementNotConfigurable);
                }
                self.elements.remove(index);
            }
            self.elements.truncate(length);
        }
        self.length = length;
        Ok(())
    }

    fn put_element(&mut self, index: u32, value: T) -> Result<(), Error> {
        if let Some(element) = self.elements.get_mut(index) {
            if !element.attributes.writable {
                return Err(Error::ElementNotWritable);
            }
            element.value = value;
            return Ok(());
        }
        if index >= self.length && !self.length_writable {
            return Err(Error::LengthNotWritable);
        }
        self.elements.insert(index, Element::new(value));
        if index >= self.length {
            self.length = index + 1;
        }
        Ok(())
    }

    fn delete_element(&mut self, index: u32) -> Result<(), Error> {
        match self.elements.get(index) {
            Some(element) if !element.attributes.configurable => Err(Error::ElementNotConfigurable),
            Some(_) => {
                self.elements.remove(index);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Performs the shared `shift` helper used by `shift` and shrinking
    /// `splice` calls. The caller owns the final length update.
    fn shift_range(
        &mut self,
        header: u32,
        current_count: u32,
        result_count: u32,
        length: u32,
    ) -> Result<(), Error>
    where
        T: Clone,
    {
        debug_assert!(current_count > result_count);
        let count = current_count - result_count;
        let dest_start = header + result_count;
        let dest_end = length - count;
        let source_start = header + current_count;

        // Only destinations that are present, or that receive a present
        // source, need an operation. This keeps sparse arrays proportional to
        // the number of stored elements instead of the array length.
        let mut destinations = BTreeSet::new();
        for (index, _) in self.elements.range(dest_start..dest_end) {
            destinations.insert(index);
        }
        for (source, _) in self.elements.range(source_start..length) {
            destinations.insert(source - count);
        }

        for destination in destinations {
            let source = destination + count;
            match self
                .elements
                .get(source)
                .map(|element| element.value.clone())
            {
                Some(value) => self.put_element(destination, value)?,
                None => self.delete_element(destination)?,
            }
        }

        // Delete the vacated tail from the highest index downwards.
        let tail = self
            .elements
            .range((length - count)..length)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        for index in tail.into_iter().rev() {
            self.delete_element(index)?;
        }
        Ok(())
    }

    /// Performs the shared `unshift` helper used by `unshift` and growing
    /// `splice` calls. The caller owns the final length update.
    fn unshift_range(
        &mut self,
        header: u32,
        current_count: u32,
        result_count: u32,
        length: u32,
    ) -> Result<(), Error>
    where
        T: Clone,
    {
        debug_assert!(result_count > current_count);
        let count = result_count - current_count;
        let dest_start = header + result_count;
        let source_start = header + current_count;

        let mut destinations = BTreeSet::new();
        if dest_start < length {
            for (index, _) in self.elements.range(dest_start..length) {
                destinations.insert(index);
            }
        }
        for (source, _) in self.elements.range(source_start..length) {
            destinations.insert(source + count);
        }

        // JavaScriptCore walks the destinations from the highest down.
        for destination in destinations.into_iter().rev() {
            let source = destination - count;
            match self
                .elements
                .get(source)
                .map(|element| element.value.clone())
            {
                Some(value) => self.put_element(destination, value)?,
                None => self.delete_element(destination)?,
            }
        }
        Ok(())
    }
}

fn check_length(length: u64) -> Result<u32, Error> {
    if length > u64::from(MAX_ARRAY_LENGTH) {
        Err(Error::InvalidLength)
    } else {
        Ok(length as u32)
    }
}

fn valid_index(index: u64) -> Option<u32> {
    let index = u32::try_from(index).ok()?;
    (index <= MAX_ARRAY_INDEX).then_some(index)
}

fn relative_index(index: i64, length: i64) -> i64 {
    if index < 0 {
        length.saturating_add(index).max(0)
    } else {
        index.min(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum Value {
        Undefined,
        Number(i32),
    }

    fn number(value: i32) -> Value {
        Value::Number(value)
    }

    fn build(values: Vec<Option<Value>>) -> Array<Value> {
        let mut array = Array::with_length(values.len() as u64).unwrap();
        for (index, value) in values.into_iter().enumerate() {
            if let Some(value) = value {
                array.set(index as u64, value).unwrap();
            }
        }
        array
    }

    fn encode(value: &Value) -> String {
        match value {
            Value::Undefined => "U".to_owned(),
            Value::Number(value) => value.to_string(),
        }
    }

    fn encode_optional(value: Option<Value>) -> String {
        value.as_ref().map_or_else(|| "U".to_owned(), encode)
    }

    fn dump(array: &Array<Value>) -> String {
        let mut output = format!("len={}", array.length());
        for index in 0..array.length() {
            output.push('|');
            match array.get(u64::from(index)) {
                Some(value) => output.push_str(&encode(value)),
                None => output.push('H'),
            }
        }
        output
    }

    fn flag(value: bool, on: char, off: char) -> char {
        if value { on } else { off }
    }

    fn dump_attributes(array: &Array<Value>) -> String {
        let mut output = format!("len={}[", array.length());
        for index in 0..array.length() {
            output.push_str(&format!("{index}:"));
            match (
                array.get(u64::from(index)),
                array.attributes(u64::from(index)),
            ) {
                (Some(value), Some(attributes)) => output.push_str(&format!(
                    "{}{}{}{}",
                    encode(value),
                    flag(attributes.writable, 'w', 'W'),
                    flag(attributes.enumerable, 'e', 'E'),
                    flag(attributes.configurable, 'c', 'C')
                )),
                _ => output.push('H'),
            }
            output.push(',');
        }
        output.push(']');
        output
    }

    fn make_non_configurable(array: &mut Array<Value>, index: u64) {
        match array.get(index).cloned() {
            Some(value) => array
                .define_element(
                    index,
                    value,
                    ElementAttributes {
                        writable: true,
                        enumerable: true,
                        configurable: false,
                    },
                )
                .unwrap(),
            None => array
                .define_element(
                    index,
                    Value::Undefined,
                    ElementAttributes {
                        writable: false,
                        enumerable: false,
                        configurable: false,
                    },
                )
                .unwrap(),
        }
    }

    fn make_non_writable(array: &mut Array<Value>, index: u64) {
        match array.get(index).cloned() {
            Some(value) => {
                let attributes = array.attributes(index).unwrap();
                if !attributes.writable {
                    return;
                }
                array
                    .define_element(
                        index,
                        value,
                        ElementAttributes {
                            writable: false,
                            enumerable: attributes.enumerable,
                            configurable: attributes.configurable,
                        },
                    )
                    .unwrap();
            }
            None => array
                .define_element(
                    index,
                    Value::Undefined,
                    ElementAttributes {
                        writable: false,
                        enumerable: false,
                        configurable: false,
                    },
                )
                .unwrap(),
        }
    }

    #[test]
    fn holes_are_distinct_from_undefined() {
        let mut array = Array::with_length(4).unwrap();
        array.set(1, Value::Undefined).unwrap();
        array.set(3, number(7)).unwrap();

        assert_eq!(dump(&array), "len=4|H|U|H|7");
        assert!(array.has(1));
        assert_eq!(array.get(1), Some(&Value::Undefined));
        assert!(!array.has(0));
        assert!(!array.has(2));
        assert_eq!(array.get(0), None);
    }

    #[test]
    fn dense_storage_preserves_indices_attributes_and_holes() {
        let mut array = Array::with_length_dense(5).unwrap();
        assert_eq!(dump(&array), "len=5|H|H|H|H|H");
        array
            .store_element(1, number(7), ElementAttributes::all())
            .unwrap();
        array
            .store_element(
                4,
                number(9),
                ElementAttributes {
                    writable: false,
                    enumerable: true,
                    configurable: true,
                },
            )
            .unwrap();
        assert_eq!(dump(&array), "len=5|H|7|H|H|9");
        assert!(!array.has(0));
        assert_eq!(array.get(1), Some(&number(7)));
        assert!(!array.attributes(4).unwrap().writable);
        assert_eq!(
            array.iter().map(|(index, _)| index).collect::<Vec<_>>(),
            vec![1, 4]
        );
    }

    #[test]
    fn distant_indices_fall_back_to_sparse_storage() {
        let mut array = Array::new();
        array.set(1_000_000, number(7)).unwrap();
        assert_eq!(array.length(), 1_000_001);
        assert!(array.estimated_size() < 2_048);
        assert_eq!(array.get(1_000_000), Some(&number(7)));
        assert!(!array.has(999_999));

        array.set(0, number(1)).unwrap();
        assert_eq!(
            array.iter().map(|(index, _)| index).collect::<Vec<_>>(),
            vec![0, 1_000_000]
        );
        assert_eq!(dump(&array), {
            let mut expected = String::from("len=1000001|1");
            expected.push_str(&"|H".repeat(999_999));
            expected.push_str("|7");
            expected
        });
    }

    #[test]
    fn truncating_reclaims_the_dense_prefix() {
        let mut array = Array::with_length_dense(10_000).unwrap();
        for index in 0..10_000 {
            array
                .store_element(index, number(index as i32), ElementAttributes::all())
                .unwrap();
        }
        let before = array.estimated_size();
        array.set_length(10).unwrap();
        let after = array.estimated_size();
        assert_eq!(array.length(), 10);
        assert!(after * 100 < before);
        assert_eq!(array.iter().count(), 10);
    }

    #[test]
    fn push_and_pop_match_native_arrays() {
        let mut array = build(vec![Some(number(1)), None, Some(number(3))]);
        assert_eq!(array.push_many(vec![number(4), number(5)]), Ok(5));
        assert_eq!(dump(&array), "len=5|1|H|3|4|5");
        assert_eq!(array.pop(), Ok(Some(number(5))));
        assert_eq!(dump(&array), "len=4|1|H|3|4");

        let mut holes = build(vec![Some(number(1)), None, Some(number(3))]);
        holes.push(number(4)).unwrap();
        assert_eq!(holes.pop(), Ok(Some(number(4))));
        assert_eq!(holes.pop(), Ok(Some(number(3))));
        assert_eq!(holes.pop(), Ok(None));
        assert_eq!(holes.pop(), Ok(Some(number(1))));
        assert_eq!(holes.pop(), Ok(None));
        assert_eq!(holes.pop(), Ok(None));
    }

    #[test]
    fn shift_and_unshift_preserve_holes() {
        let mut array = build(vec![Some(number(1)), None, Some(number(3))]);
        assert_eq!(array.shift(), Ok(Some(number(1))));
        assert_eq!(dump(&array), "len=2|H|3");
        assert_eq!(array.unshift(number(9)), Ok(3));
        assert_eq!(dump(&array), "len=3|9|H|3");
        assert_eq!(array.unshift_many(vec![number(7), number(8)]), Ok(5));
        assert_eq!(dump(&array), "len=5|7|8|9|H|3");

        let mut hole_first = build(vec![None, Some(number(2)), Some(number(3))]);
        assert_eq!(hole_first.shift(), Ok(None));
        assert_eq!(dump(&hole_first), "len=2|2|3");
    }

    #[test]
    fn reverse_swaps_present_elements_and_holes() {
        let mut array = build(vec![
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
            None,
            Some(number(6)),
        ]);
        array.reverse().unwrap();
        assert_eq!(dump(&array), "len=6|6|H|4|3|H|1");
    }

    #[test]
    fn slice_handles_relative_bounds_and_holes() {
        let array = build(vec![
            Some(number(0)),
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
        ]);
        assert_eq!(dump(&array.slice(1, Some(4))), "len=3|1|H|3");
        assert_eq!(dump(&array.slice(-2, None)), "len=2|3|4");
        assert_eq!(dump(&array.slice(-10, Some(2))), "len=2|0|1");
        assert_eq!(dump(&array.slice(3, Some(1))), "len=0");
        assert_eq!(dump(&array), "len=5|0|1|H|3|4");
    }

    #[test]
    fn splice_replaces_removes_and_inserts() {
        let mut array = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
        ]);
        let removed = array
            .splice(1, Some(2), vec![number(9), number(8), number(7)])
            .unwrap();
        assert_eq!(dump(&removed), "len=2|1|2");
        assert_eq!(dump(&array), "len=6|0|9|8|7|3|4");

        let mut holes = build(vec![Some(number(1)), None, Some(number(3)), None]);
        let removed = holes.splice(1, Some(2), vec![number(9)]).unwrap();
        assert_eq!(dump(&removed), "len=2|H|3");
        assert_eq!(dump(&holes), "len=3|1|9|H");

        let mut tail = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        assert_eq!(dump(&tail.splice(-2, Some(1), vec![]).unwrap()), "len=1|2");
        assert_eq!(dump(&tail), "len=3|0|1|3");

        let mut truncate = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        assert_eq!(
            dump(&truncate.splice(2, None, vec![]).unwrap()),
            "len=2|2|3"
        );
        assert_eq!(dump(&truncate), "len=2|0|1");

        let mut append = build(vec![Some(number(0)), Some(number(1))]);
        assert_eq!(
            dump(&append.splice(9, Some(2), vec![number(7)]).unwrap()),
            "len=0"
        );
        assert_eq!(dump(&append), "len=3|0|1|7");
    }

    #[test]
    fn length_truncation_and_index_limits() {
        let mut array = Array::with_length(5).unwrap();
        array.set(4, number(9)).unwrap();
        array.set(1, number(2)).unwrap();
        array.set_length(2).unwrap();
        assert_eq!(dump(&array), "len=2|H|2");
        assert!(!array.has(4));
        array.set_length(4).unwrap();
        assert_eq!(dump(&array), "len=4|H|2|H|H");

        let mut huge = Array::new();
        huge.set(u64::from(MAX_ARRAY_INDEX), number(1)).unwrap();
        assert_eq!(huge.length(), MAX_ARRAY_LENGTH);
        assert_eq!(huge.get(u64::from(MAX_ARRAY_INDEX)), Some(&number(1)));

        let mut bounded = Array::new();
        assert_eq!(
            bounded.set(u64::from(MAX_ARRAY_INDEX) + 1, number(1)),
            Err(Error::InvalidIndex)
        );
        assert_eq!(bounded.length(), 0);
        assert_eq!(
            bounded.set_length(u64::from(MAX_ARRAY_LENGTH) + 1),
            Err(Error::InvalidLength)
        );
        assert_eq!(bounded.set_length(u64::from(MAX_ARRAY_LENGTH)), Ok(()));
        assert_eq!(bounded.length(), MAX_ARRAY_LENGTH);
    }

    #[test]
    fn growth_past_maximum_length_is_rejected() {
        let mut full = Array::new();
        full.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        assert_eq!(full.push(number(1)), Err(Error::LengthExceeded));
        assert_eq!(full.length(), MAX_ARRAY_LENGTH);
        assert!(!full.has(u64::from(MAX_ARRAY_LENGTH)));

        let mut nearly_full = Array::new();
        nearly_full
            .set_length(u64::from(MAX_ARRAY_LENGTH) - 1)
            .unwrap();
        assert_eq!(nearly_full.push(number(1)), Ok(MAX_ARRAY_LENGTH));
        assert_eq!(
            nearly_full.get(u64::from(MAX_ARRAY_INDEX)),
            Some(&number(1))
        );

        let mut unshift_full = Array::new();
        unshift_full
            .set_length(u64::from(MAX_ARRAY_LENGTH))
            .unwrap();
        assert_eq!(unshift_full.unshift(number(1)), Err(Error::LengthExceeded));

        let mut splice_full = Array::new();
        splice_full.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        assert_eq!(
            splice_full.splice(0, Some(0), vec![number(1)]),
            Err(Error::LengthExceeded)
        );
    }

    #[test]
    fn non_writable_length_keeps_partial_element_mutations() {
        let mut pop = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        pop.set_length_writable(false).unwrap();
        assert_eq!(pop.pop(), Err(Error::LengthNotWritable));
        assert_eq!(dump(&pop), "len=3|1|2|H");
        assert_eq!(pop.length(), 3);

        let mut shift = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        shift.set_length_writable(false).unwrap();
        assert_eq!(shift.shift(), Err(Error::LengthNotWritable));
        assert_eq!(dump(&shift), "len=3|2|3|H");

        let mut splice = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        splice.set_length_writable(false).unwrap();
        assert_eq!(
            splice.splice(0, Some(1), vec![]),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(dump(&splice), "len=3|2|3|H");

        let mut replace = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        replace.set_length_writable(false).unwrap();
        assert_eq!(
            replace.splice(0, Some(1), vec![number(9)]),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(dump(&replace), "len=3|9|2|3");

        let mut unshift = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        unshift.set_length_writable(false).unwrap();
        assert_eq!(unshift.unshift(number(9)), Err(Error::LengthNotWritable));
        assert_eq!(dump(&unshift), "len=3|1|2|3");

        let mut reverse = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        reverse.set_length_writable(false).unwrap();
        assert_eq!(reverse.reverse(), Ok(()));
        assert_eq!(dump(&reverse), "len=3|3|2|1");

        let mut length = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        length.set_length_writable(false).unwrap();
        assert_eq!(length.set_length(1), Err(Error::LengthNotWritable));
        assert_eq!(dump(&length), "len=3|1|2|3");

        assert_eq!(
            length.set(1, number(9)),
            Ok(()),
            "existing indices stay writable"
        );
        assert_eq!(length.set(3, number(4)), Err(Error::LengthNotWritable));
        assert_eq!(dump(&length), "len=3|1|9|3");
    }

    #[test]
    fn non_configurable_elements_block_deletion() {
        let mut pop = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        make_non_configurable(&mut pop, 2);
        assert_eq!(pop.pop(), Err(Error::ElementNotConfigurable));
        assert_eq!(dump(&pop), "len=3|1|2|3");
        assert!(!pop.attributes(2).unwrap().configurable);

        let mut shift = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        make_non_configurable(&mut shift, 2);
        assert_eq!(shift.shift(), Err(Error::ElementNotConfigurable));
        assert_eq!(dump(&shift), "len=3|2|3|3");

        let mut reverse = build(vec![Some(number(1)), None, None, None]);
        make_non_configurable(&mut reverse, 0);
        assert_eq!(reverse.reverse(), Err(Error::ElementNotConfigurable));
        assert_eq!(dump(&reverse), "len=4|1|H|H|H");
    }

    #[test]
    fn length_truncation_stops_at_non_configurable_element() {
        let mut array = build(vec![
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
            Some(number(5)),
        ]);
        make_non_configurable(&mut array, 3);
        assert_eq!(array.set_length(1), Err(Error::ElementNotConfigurable));
        assert_eq!(dump(&array), "len=4|1|2|3|4");
        assert!(!array.has(4));

        let mut blocked = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        make_non_configurable(&mut blocked, 1);
        assert_eq!(blocked.set_length(1), Err(Error::ElementNotConfigurable));
        assert_eq!(dump(&blocked), "len=2|1|2");

        let mut below = build(vec![
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
            Some(number(5)),
        ]);
        make_non_configurable(&mut below, 1);
        assert_eq!(below.set_length(2), Ok(()));
        assert_eq!(dump(&below), "len=2|1|2");
    }

    #[test]
    fn failed_truncation_still_applies_requested_writability() {
        // jsc: defineProperty(a, 'length', { value: 0, writable: false }) on an
        // array whose index 1 is non-configurable fails with length 2, and the
        // length is non-writable afterwards.
        let mut array = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        make_non_configurable(&mut array, 1);
        assert_eq!(
            array.define_length(Some(0), Some(false), None, None),
            Err(Error::ElementNotConfigurable)
        );
        assert_eq!(dump(&array), "len=2|1|2");
        assert!(!array.is_length_writable());

        let mut keep = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        make_non_configurable(&mut keep, 1);
        assert_eq!(
            keep.define_length(Some(0), None, None, None),
            Err(Error::ElementNotConfigurable)
        );
        assert!(keep.is_length_writable());
    }

    #[test]
    fn store_element_keeps_validated_attributes_and_extends_length() {
        let mut array = build(vec![Some(number(1))]);
        let frozen = ElementAttributes {
            writable: false,
            enumerable: false,
            configurable: false,
        };
        array.store_element(3, number(9), frozen).unwrap();
        assert_eq!(array.length(), 4);
        assert_eq!(array.attributes(3), Some(frozen));
        // Unlike define_element, an already-validated redefinition is stored.
        array.store_element(3, number(9), frozen).unwrap();
        assert_eq!(array.get(3), Some(&number(9)));
        array.store_element(0, number(2), frozen).unwrap();
        assert_eq!(array.length(), 4);
        array.set_length_writable(false).unwrap();
        assert_eq!(
            array.store_element(4, number(1), frozen),
            Err(Error::LengthNotWritable)
        );
        array.store_element(3, number(9), frozen).unwrap();
        assert_eq!(
            array.store_element(u64::from(u32::MAX), number(1), frozen),
            Err(Error::InvalidIndex)
        );
    }

    #[test]
    fn length_descriptor_is_non_configurable_and_non_enumerable() {
        let mut array = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        assert_eq!(
            array.define_length(None, None, None, Some(true)),
            Err(Error::LengthNotConfigurable)
        );
        assert_eq!(
            array.define_length(None, None, Some(true), None),
            Err(Error::LengthNotEnumerable)
        );
        assert_eq!(array.delete_length(), Err(Error::LengthNotConfigurable));

        array
            .define_length(Some(2), Some(false), None, None)
            .unwrap();
        assert_eq!(array.length(), 2);
        assert!(!array.is_length_writable());
        assert!(!array.has(2));
        assert_eq!(
            array.define_length(None, Some(true), None, None),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(
            array.define_length(Some(1), None, None, None),
            Err(Error::LengthNotWritable)
        );
        assert_eq!(
            array.define_length(Some(2), Some(false), None, None),
            Ok(())
        );
    }

    #[test]
    fn sparse_mutations_touch_only_present_elements() {
        let mut array = Array::with_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        array.set(10, number(1)).unwrap();
        array.set(u64::from(MAX_ARRAY_INDEX), number(2)).unwrap();

        assert_eq!(array.shift(), Ok(None));
        assert_eq!(array.length(), MAX_ARRAY_LENGTH - 1);
        assert_eq!(array.get(9), Some(&number(1)));
        assert_eq!(array.get(u64::from(MAX_ARRAY_INDEX) - 1), Some(&number(2)));

        assert_eq!(array.unshift(number(3)), Ok(MAX_ARRAY_LENGTH));
        assert_eq!(array.get(0), Some(&number(3)));
        assert_eq!(array.get(10), Some(&number(1)));
        assert_eq!(array.get(u64::from(MAX_ARRAY_INDEX)), Some(&number(2)));

        let removed = array.splice(0, Some(2), vec![number(4)]).unwrap();
        assert_eq!(removed.length(), 2);
        assert_eq!(removed.get(0), Some(&number(3)));
        assert_eq!(removed.get(1), None);
        assert_eq!(
            dump(&array.slice(0, Some(12))),
            "len=12|4|H|H|H|H|H|H|H|H|1|H|H"
        );

        array.reverse().unwrap();
        assert_eq!(array.get(u64::from(MAX_ARRAY_LENGTH) - 2), Some(&number(4)));
        assert_eq!(
            array.get(u64::from(MAX_ARRAY_LENGTH) - 11),
            Some(&number(1))
        );
    }

    #[test]
    #[ignore = "set NATIVE_JSC to the pinned jsc shell to run the differential test"]
    fn differential_operations_against_native_jsc() {
        let script = r#"
"use strict";
function enc(value) { return value === undefined ? "U" : String(value); }
function dump(array) {
    let text = "len=" + array.length;
    for (let index = 0; index < array.length; index++) {
        text += "|";
        text += (index in array) ? enc(array[index]) : "H";
    }
    return text;
}
function build(length, entries) {
    const array = new Array(length);
    for (const [index, value] of entries)
        array[index] = value;
    return array;
}
function run(name, body) {
    try { print(name + " " + body()); }
    catch (error) { print(name + " ERR:" + error.name); }
}
run("push", () => { const a = [1, 2, 3]; a.push(4, 5); return dump(a); });
run("pushholes", () => { const a = build(3, [[0, 1], [2, 3]]); a.push(4); return dump(a); });
run("pop", () => { const a = build(3, [[0, 1], [2, 3]]); a.push(4); const v = a.pop(); return dump(a) + " v=" + enc(v); });
run("pophole", () => { const a = build(3, [[0, 1], [2, 3]]); a.pop(); const v = a.pop(); return enc(v) + " " + dump(a); });
run("shift", () => { const a = build(3, [[0, 1], [2, 3]]); const v = a.shift(); return dump(a) + " v=" + enc(v); });
run("shifthole", () => { const a = build(3, [[1, 2], [2, 3]]); const v = a.shift(); return dump(a) + " v=" + enc(v); });
run("unshift", () => { const a = build(3, [[0, 1], [2, 3]]); a.unshift(7, 8); return dump(a); });
run("reverse", () => { const a = build(6, [[0, 1], [2, 3], [3, 4], [5, 6]]); a.reverse(); return dump(a); });
run("slice", () => { const a = build(5, [[0, 0], [1, 1], [3, 3], [4, 4]]); return dump(a.slice(1, 4)) + " " + dump(a.slice(-2)) + " " + dump(a.slice(-10, 2)) + " " + dump(a.slice(3, 1)); });
run("splice", () => { const a = [0, 1, 2, 3, 4]; const r = a.splice(1, 2, 9, 8, 7); return dump(r) + " / " + dump(a); });
run("spliceholes", () => { const a = build(4, [[0, 1], [2, 3]]); const r = a.splice(1, 2, 9); return dump(r) + " / " + dump(a); });
run("spliceTail", () => { const a = [0, 1, 2, 3]; const r = a.splice(-2, 1); return dump(r) + " / " + dump(a); });
run("spliceEnd", () => { const a = [0, 1, 2, 3]; const r = a.splice(2); return dump(r) + " / " + dump(a); });
run("spliceAppend", () => { const a = [0, 1]; const r = a.splice(9, 2, 7); return dump(r) + " / " + dump(a); });
run("truncate", () => { const a = build(5, [[1, 2], [4, 9]]); a.length = 2; return dump(a); });
run("extend", () => { const a = [1]; a.length = 4; return dump(a); });
run("pushmax", () => { const a = []; a.length = 4294967295; a.push(1); return dump(a); });
run("unshiftmax", () => { const a = []; a.length = 4294967295; a.unshift(1); return dump(a); });
run("splicemax", () => { const a = []; a.length = 4294967295; a.splice(0, 0, 1); return dump(a); });
run("lengthmax", () => { const a = []; a.length = 4294967296; return dump(a); });
run("nowritable", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.push(4); return dump(a); });
run("nowritablepop", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.pop(); return dump(a); });
run("nowritableshift", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.shift(); return dump(a); });
run("nowritablesplice", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.splice(0, 1); return dump(a); });
run("nowritablelength", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); a.length = 1; return dump(a); });
"#;

        let native = run_native(script);
        let mut ours = Vec::new();

        let mut push = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        push.push_many(vec![number(4), number(5)]).unwrap();
        ours.push(format!("push {}", dump(&push)));

        let mut push_holes = build(vec![Some(number(1)), None, Some(number(3))]);
        push_holes.push(number(4)).unwrap();
        ours.push(format!("pushholes {}", dump(&push_holes)));

        let mut pop = build(vec![Some(number(1)), None, Some(number(3))]);
        pop.push(number(4)).unwrap();
        let value = pop.pop().unwrap();
        ours.push(format!("pop {} v={}", dump(&pop), encode_optional(value)));

        let mut pop_hole = build(vec![Some(number(1)), None, Some(number(3))]);
        pop_hole.pop().unwrap();
        let value = pop_hole.pop().unwrap();
        ours.push(format!(
            "pophole {} {}",
            encode_optional(value),
            dump(&pop_hole)
        ));

        let mut shift = build(vec![Some(number(1)), None, Some(number(3))]);
        let value = shift.shift().unwrap();
        ours.push(format!(
            "shift {} v={}",
            dump(&shift),
            encode_optional(value)
        ));

        let mut shift_hole = build(vec![None, Some(number(2)), Some(number(3))]);
        let value = shift_hole.shift().unwrap();
        ours.push(format!(
            "shifthole {} v={}",
            dump(&shift_hole),
            encode_optional(value)
        ));

        let mut unshift = build(vec![Some(number(1)), None, Some(number(3))]);
        unshift.unshift_many(vec![number(7), number(8)]).unwrap();
        ours.push(format!("unshift {}", dump(&unshift)));

        let mut reverse = build(vec![
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
            None,
            Some(number(6)),
        ]);
        reverse.reverse().unwrap();
        ours.push(format!("reverse {}", dump(&reverse)));

        let slice = build(vec![
            Some(number(0)),
            Some(number(1)),
            None,
            Some(number(3)),
            Some(number(4)),
        ]);
        ours.push(format!(
            "slice {} {} {} {}",
            dump(&slice.slice(1, Some(4))),
            dump(&slice.slice(-2, None)),
            dump(&slice.slice(-10, Some(2))),
            dump(&slice.slice(3, Some(1)))
        ));

        let mut splice = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
            Some(number(4)),
        ]);
        let removed = splice
            .splice(1, Some(2), vec![number(9), number(8), number(7)])
            .unwrap();
        ours.push(format!("splice {} / {}", dump(&removed), dump(&splice)));

        let mut splice_holes = build(vec![Some(number(1)), None, Some(number(3)), None]);
        let removed = splice_holes.splice(1, Some(2), vec![number(9)]).unwrap();
        ours.push(format!(
            "spliceholes {} / {}",
            dump(&removed),
            dump(&splice_holes)
        ));

        let mut splice_tail = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        let removed = splice_tail.splice(-2, Some(1), vec![]).unwrap();
        ours.push(format!(
            "spliceTail {} / {}",
            dump(&removed),
            dump(&splice_tail)
        ));

        let mut splice_end = build(vec![
            Some(number(0)),
            Some(number(1)),
            Some(number(2)),
            Some(number(3)),
        ]);
        let removed = splice_end.splice(2, None, vec![]).unwrap();
        ours.push(format!(
            "spliceEnd {} / {}",
            dump(&removed),
            dump(&splice_end)
        ));

        let mut splice_append = build(vec![Some(number(0)), Some(number(1))]);
        let removed = splice_append.splice(9, Some(2), vec![number(7)]).unwrap();
        ours.push(format!(
            "spliceAppend {} / {}",
            dump(&removed),
            dump(&splice_append)
        ));

        let mut truncate = build(vec![None, Some(number(2)), None, None, Some(number(9))]);
        truncate.set_length(2).unwrap();
        ours.push(format!("truncate {}", dump(&truncate)));

        let mut extend = build(vec![Some(number(1))]);
        extend.set_length(4).unwrap();
        ours.push(format!("extend {}", dump(&extend)));

        let mut push_max = Array::new();
        push_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "pushmax ERR:{}",
            push_max.push(number(1)).unwrap_err().js_name()
        ));

        let mut unshift_max = Array::new();
        unshift_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "unshiftmax ERR:{}",
            unshift_max.unshift(number(1)).unwrap_err().js_name()
        ));

        let mut splice_max = Array::new();
        splice_max.set_length(u64::from(MAX_ARRAY_LENGTH)).unwrap();
        ours.push(format!(
            "splicemax ERR:{}",
            splice_max
                .splice(0, Some(0), vec![number(1)])
                .unwrap_err()
                .js_name()
        ));

        let mut length_max: Array<Value> = Array::new();
        let error = length_max
            .set_length(u64::from(MAX_ARRAY_LENGTH) + 1)
            .unwrap_err();
        ours.push(format!("lengthmax ERR:{}", error.js_name()));

        let mut nowritable = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritable ERR:{}",
            nowritable.push(number(4)).unwrap_err().js_name()
        ));

        let mut nowritable_pop = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_pop.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablepop ERR:{}",
            nowritable_pop.pop().unwrap_err().js_name()
        ));

        let mut nowritable_shift = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_shift.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritableshift ERR:{}",
            nowritable_shift.shift().unwrap_err().js_name()
        ));

        let mut nowritable_splice = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_splice.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablesplice ERR:{}",
            nowritable_splice
                .splice(0, Some(1), vec![])
                .unwrap_err()
                .js_name()
        ));

        let mut nowritable_length = build(vec![Some(number(1)), Some(number(2)), Some(number(3))]);
        nowritable_length.set_length_writable(false).unwrap();
        ours.push(format!(
            "nowritablelength ERR:{}",
            nowritable_length.set_length(1).unwrap_err().js_name()
        ));

        assert_eq!(ours.join("\n"), native.trim_end());
    }

    fn run_native(script: &str) -> String {
        let jsc =
            std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point at the pinned jsc shell");
        let output = std::process::Command::new(jsc)
            .arg("-e")
            .arg(script)
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("jsc output is utf8")
    }

    #[derive(Clone, Copy)]
    enum Op {
        Pop,
        Shift,
        Unshift(&'static [i32]),
        Splice(i64, Option<i64>, &'static [i32]),
        Reverse,
        SetLength(u64),
        DefineLength(u64),
        Set(u32, i32),
    }

    struct Scenario {
        name: &'static str,
        length: u32,
        entries: &'static [(u32, i32)],
        nonconfig: &'static [u32],
        nonwritable: &'static [u32],
        readonly: bool,
        op: Op,
    }

    fn js_items(items: &[i32]) -> String {
        items
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn js_operation(op: Op) -> String {
        match op {
            Op::Pop => "g.pop();".to_owned(),
            Op::Shift => "g.shift();".to_owned(),
            Op::Unshift(items) => format!("g.unshift({});", js_items(items)),
            Op::Splice(start, Some(delete_count), []) => {
                format!("g.splice({start}, {delete_count});")
            }
            Op::Splice(start, Some(delete_count), items) => {
                format!("g.splice({start}, {delete_count}, {});", js_items(items))
            }
            Op::Splice(start, None, items) => {
                assert!(items.is_empty(), "splice-through-end takes no items");
                format!("g.splice({start});")
            }
            Op::Reverse => "g.reverse();".to_owned(),
            Op::SetLength(length) => format!("g.length = {length};"),
            Op::DefineLength(length) => {
                format!("Object.defineProperty(g, \"length\", {{ value: {length} }});")
            }
            Op::Set(index, value) => format!("g[{index}] = {value};"),
        }
    }

    fn native_scenarios_script(scenarios: &[Scenario]) -> String {
        let mut script = String::from(
            r#""use strict";
function attrs(d) { return (d.writable ? "w" : "W") + (d.enumerable ? "e" : "E") + (d.configurable ? "c" : "C"); }
function dump(a) {
    let text = "len=" + a.length + "[";
    for (let index = 0; index < a.length; index++) {
        text += index + ":";
        const d = Object.getOwnPropertyDescriptor(a, String(index));
        text += d ? (d.value === undefined ? "U" : String(d.value)) + attrs(d) : "H";
        text += ",";
    }
    return text + "]";
}
function attempt(name, body) {
    try { body(); print(name + " OK :: " + dump(g)); }
    catch (error) { print(name + " ERR:" + error.name + " :: " + dump(g)); }
}
function build(length, entries) {
    const array = new Array(length);
    for (const [index, value] of entries)
        array[index] = value;
    return array;
}
var g;
"#,
        );
        for scenario in scenarios {
            script.push_str(&format!("g = build({}, [", scenario.length));
            for (position, &(index, value)) in scenario.entries.iter().enumerate() {
                if position != 0 {
                    script.push(',');
                }
                script.push_str(&format!("[{index}, {value}]"));
            }
            script.push_str("]);\n");
            for &index in scenario.nonconfig {
                script.push_str(&format!(
                    "Object.defineProperty(g, \"{index}\", {{ configurable: false }});\n"
                ));
            }
            for &index in scenario.nonwritable {
                script.push_str(&format!(
                    "Object.defineProperty(g, \"{index}\", {{ writable: false }});\n"
                ));
            }
            if scenario.readonly {
                script.push_str("Object.defineProperty(g, \"length\", { writable: false });\n");
            }
            script.push_str(&format!(
                "attempt(\"{}\", () => {{ {} }});\n",
                scenario.name,
                js_operation(scenario.op)
            ));
        }
        script
    }

    fn run_scenario(scenario: &Scenario) -> String {
        let mut array = Array::with_length(u64::from(scenario.length)).unwrap();
        for &(index, value) in scenario.entries {
            array.set(u64::from(index), number(value)).unwrap();
        }
        for &index in scenario.nonconfig {
            make_non_configurable(&mut array, u64::from(index));
        }
        for &index in scenario.nonwritable {
            make_non_writable(&mut array, u64::from(index));
        }
        if scenario.readonly {
            array.set_length_writable(false).unwrap();
        }

        let result = match scenario.op {
            Op::Pop => array.pop().map(|_| ()),
            Op::Shift => array.shift().map(|_| ()),
            Op::Unshift(items) => array
                .unshift_many(items.iter().copied().map(number).collect::<Vec<_>>())
                .map(|_| ()),
            Op::Splice(start, delete_count, items) => array
                .splice(
                    start,
                    delete_count,
                    items.iter().copied().map(number).collect::<Vec<_>>(),
                )
                .map(|_| ()),
            Op::Reverse => array.reverse(),
            Op::SetLength(length) => array.set_length(length),
            Op::DefineLength(length) => array.define_length(Some(length), None, None, None),
            Op::Set(index, value) => array.set(u64::from(index), number(value)),
        };

        match result {
            Ok(()) => format!("{} OK :: {}", scenario.name, dump_attributes(&array)),
            Err(error) => format!(
                "{} ERR:{} :: {}",
                scenario.name,
                error.js_name(),
                dump_attributes(&array)
            ),
        }
    }

    fn assert_scenarios_against_native(scenarios: &[Scenario]) {
        let native = run_native(&native_scenarios_script(scenarios));
        let ours = scenarios
            .iter()
            .map(run_scenario)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(ours, native.trim_end());
    }

    const NON_WRITABLE_LENGTH_SCENARIOS: &[Scenario] = &[
        Scenario {
            name: "pop",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Pop,
        },
        Scenario {
            name: "pop_hole",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Pop,
        },
        Scenario {
            name: "pop_empty",
            length: 0,
            entries: &[],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Pop,
        },
        Scenario {
            name: "shift",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Shift,
        },
        Scenario {
            name: "shift_holes",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Shift,
        },
        Scenario {
            name: "shift_empty",
            length: 0,
            entries: &[],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Shift,
        },
        Scenario {
            name: "unshift",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Unshift(&[9]),
        },
        Scenario {
            name: "unshift_empty_args",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Unshift(&[]),
        },
        Scenario {
            name: "splice_del",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Splice(0, Some(1), &[]),
        },
        Scenario {
            name: "splice_ins",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Splice(0, Some(0), &[9]),
        },
        Scenario {
            name: "splice_repl",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Splice(0, Some(1), &[9]),
        },
        Scenario {
            name: "splice_append",
            length: 2,
            entries: &[(0, 1), (1, 2)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Splice(2, Some(0), &[9]),
        },
        Scenario {
            name: "splice_noop",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Splice(1, Some(0), &[]),
        },
        Scenario {
            name: "reverse",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Reverse,
        },
        Scenario {
            name: "length",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::SetLength(1),
        },
        Scenario {
            name: "define_length",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::DefineLength(1),
        },
        Scenario {
            name: "define_length_same",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::DefineLength(3),
        },
        Scenario {
            name: "assign_length_same",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::SetLength(3),
        },
        Scenario {
            name: "set_existing",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Set(1, 99),
        },
        Scenario {
            name: "set_extend",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[],
            readonly: true,
            op: Op::Set(3, 99),
        },
    ];

    const NON_CONFIGURABLE_ELEMENT_SCENARIOS: &[Scenario] = &[
        Scenario {
            name: "pop_last",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Pop,
        },
        Scenario {
            name: "pop_hole",
            length: 4,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Pop,
        },
        Scenario {
            name: "shift0",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[0],
            nonwritable: &[],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "shift1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "shift2",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "shift_hole",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[4],
            nonwritable: &[],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "splice_shrink",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(0, Some(1), &[]),
        },
        Scenario {
            name: "splice_del1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(1, Some(1), &[]),
        },
        Scenario {
            name: "splice_del2",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(2, Some(1), &[]),
        },
        Scenario {
            name: "splice_count2_nc3",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[3],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(0, Some(2), &[]),
        },
        Scenario {
            name: "splice_count2_nc4",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[4],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(0, Some(2), &[]),
        },
        Scenario {
            name: "splice_count2_nc2",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(0, Some(2), &[]),
        },
        Scenario {
            name: "splice_grow",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Splice(0, Some(0), &[9]),
        },
        Scenario {
            name: "unshift_hole1",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Unshift(&[9]),
        },
        Scenario {
            name: "unshift_hole4",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[4],
            nonwritable: &[],
            readonly: false,
            op: Op::Unshift(&[9]),
        },
        Scenario {
            name: "unshift1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Unshift(&[9]),
        },
        Scenario {
            name: "reverse_holes0",
            length: 4,
            entries: &[(0, 1)],
            nonconfig: &[0],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_holes3",
            length: 4,
            entries: &[(0, 1)],
            nonconfig: &[3],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_holes1",
            length: 4,
            entries: &[(0, 1)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_holes2",
            length: 4,
            entries: &[(0, 1)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_nc0",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[0],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_nc1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "reverse_nc2",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "nw_shift0",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[0],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "nw_shift1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[1],
            readonly: false,
            op: Op::Shift,
        },
        Scenario {
            name: "nw_reverse1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[1],
            readonly: false,
            op: Op::Reverse,
        },
        Scenario {
            name: "nw_splice1",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[1],
            readonly: false,
            op: Op::Splice(0, Some(1), &[9]),
        },
        Scenario {
            name: "nc_set",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::Set(1, 99),
        },
        Scenario {
            name: "nw_set",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[],
            nonwritable: &[1],
            readonly: false,
            op: Op::Set(1, 99),
        },
        Scenario {
            name: "trunc_highest",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::SetLength(1),
        },
        Scenario {
            name: "trunc_mid",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[3],
            nonwritable: &[],
            readonly: false,
            op: Op::SetLength(1),
        },
        Scenario {
            name: "trunc_low",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::SetLength(2),
        },
        Scenario {
            name: "trunc_two",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[1, 3],
            nonwritable: &[],
            readonly: false,
            op: Op::SetLength(2),
        },
        Scenario {
            name: "trunc_below",
            length: 5,
            entries: &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
            nonconfig: &[1],
            nonwritable: &[],
            readonly: false,
            op: Op::SetLength(1),
        },
        Scenario {
            name: "define_trunc_nc",
            length: 3,
            entries: &[(0, 1), (1, 2), (2, 3)],
            nonconfig: &[2],
            nonwritable: &[],
            readonly: false,
            op: Op::DefineLength(1),
        },
    ];

    #[test]
    #[ignore = "set NATIVE_JSC to the pinned jsc shell to run the differential test"]
    fn differential_non_writable_length_against_native_jsc() {
        assert_scenarios_against_native(NON_WRITABLE_LENGTH_SCENARIOS);
    }

    #[test]
    #[ignore = "set NATIVE_JSC to the pinned jsc shell to run the differential test"]
    fn differential_non_configurable_elements_against_native_jsc() {
        assert_scenarios_against_native(NON_CONFIGURABLE_ELEMENT_SCENARIOS);
    }
}
