// The original Rust portions of this file are available under the BSD 3-Clause
// license in the repository's LICENSE file. The structure-transition model
// below is adapted from WebKit; the complete notices and license terms that
// apply to those portions are reproduced below, and the BSD 3-Clause license
// does not override them for adapted portions.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Complete notices for the adapted paths:
//
//   Source/JavaScriptCore/runtime/Structure.h
//     Copyright (C) 2008-2025 Apple Inc. All rights reserved.
//     transition length limits, DictionaryKind, transition counts and
//     stored prototype identity
//   Source/JavaScriptCore/runtime/Structure.cpp
//     Copyright (C) 2008-2025 Apple Inc. All rights reserved.
//     Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
//     addNewPropertyTransition, removeNewPropertyTransition,
//     attributeChangeTransition, changePrototypeTransition,
//     toDictionaryTransition and transition cache lookup
//   Source/JavaScriptCore/runtime/StructureInlines.h
//     Copyright (C) 2013-2021 Apple Inc. All rights reserved.
//     add, remove and attributeChange mutation and offset allocation
//   Source/JavaScriptCore/runtime/StructureTransitionTable.h
//     Copyright (C) 2008-2022 Apple Inc. All rights reserved.
//     TransitionKind and the (key, attributes, kind) transition key
//
// The four files above share this complete license text:
/*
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

//! Immutable structure-transition graphs for ordinary named properties.
//! Dictionary nodes mutate in place and advance their token; non-dictionary
//! changes materialize and cache a new node. Values stay in the object.

use crate::property::{DefineError, Descriptor, PropertyKey};
use std::collections::HashMap;

pub const INVALID_OFFSET: PropertyOffset = -1;
pub type PropertyOffset = i32;
pub const MAX_TRANSITION_LENGTH: u32 = 128;
pub const MAX_TRANSITION_LENGTH_FOR_REMOVE: u32 = 4096;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ShapeId(u32);
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LayoutToken(u64);
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PrototypeId(u64);
/// Identity of one [`ShapeGraph`]. Shape and prototype IDs are local to a
/// graph, so a guard must also match the graph it was captured from.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GraphId(u64);

impl GraphId {
    const fn new(identity: u64) -> Self {
        Self(identity)
    }
}

fn next_graph_id() -> GraphId {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GraphId::new(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

impl PrototypeId {
    pub const fn new(identity: u64) -> Self {
        Self(identity)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Attributes(u8);

#[rustfmt::skip]
impl Attributes {
    pub const NONE: Self = Self(0);
    pub const READ_ONLY: Self = Self(1);
    pub const DONT_ENUM: Self = Self(2);
    pub const DONT_DELETE: Self = Self(4);
    pub const ACCESSOR: Self = Self(8);

    pub const fn set(self, flag: Self, enabled: bool) -> Self {
        if enabled {
            Self(self.0 | flag.0)
        } else {
            Self(self.0 & !flag.0)
        }
    }
    pub const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }
    pub const fn is_accessor(self) -> bool {
        self.contains(Self::ACCESSOR)
    }
    pub const fn is_writable(self) -> bool {
        !self.is_accessor() && !self.contains(Self::READ_ONLY)
    }
    pub const fn is_enumerable(self) -> bool {
        !self.contains(Self::DONT_ENUM)
    }
    pub const fn is_configurable(self) -> bool {
        !self.contains(Self::DONT_DELETE)
    }

    pub fn for_new<V>(descriptor: &Descriptor<V>) -> Self {
        let mut attributes = if descriptor.is_accessor() {
            Self::ACCESSOR
        } else if descriptor.writable() {
            Self::NONE
        } else {
            Self::READ_ONLY
        };
        attributes = attributes.set(Self::DONT_ENUM, !descriptor.enumerable());
        attributes.set(Self::DONT_DELETE, !descriptor.configurable())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transition {
    pub shape: ShapeId,
    pub token: LayoutToken,
    pub offset: PropertyOffset,
    pub invalidated: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DictionaryKind {
    None,
    Cacheable,
    Uncacheable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeError {
    UnknownShape,
    DuplicateProperty,
    MissingProperty,
    NonConfigurable,
    Define(DefineError),
}

#[derive(Clone)]
struct Entry {
    key: PropertyKey,
    offset: PropertyOffset,
    attributes: Attributes,
}

#[derive(Clone)]
struct Node {
    token: LayoutToken,
    prototype: Option<PrototypeId>,
    entries: Vec<Entry>,
    // Transition chains stay short. Dictionary shapes can grow without bound,
    // so use an index for lookup while retaining insertion order in entries.
    positions: HashMap<PropertyKey, usize>,
    deleted_offsets: Vec<PropertyOffset>,
    dictionary: DictionaryKind,
    /// The addition this shape last took from the transition cache, compared
    /// without copying or hashing the key. Only a shape that is not a
    /// dictionary records one, and its cached transitions never change.
    last_add: Option<(PropertyKey, Attributes, ShapeId, PropertyOffset)>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Change {
    Add,
    Remove,
    Attributes,
    Prototype,
}

type CacheKey = (
    ShapeId,
    Change,
    Option<PropertyKey>,
    Attributes,
    Option<PrototypeId>,
);

pub struct ShapeGraph {
    id: GraphId,
    nodes: Vec<Node>,
    cache: HashMap<CacheKey, (ShapeId, PropertyOffset)>,
    roots: HashMap<Option<PrototypeId>, ShapeId>,
    max_transition_length: u32,
    max_transition_length_for_remove: u32,
    next_token: u64,
}

#[allow(clippy::new_without_default)]
impl ShapeGraph {
    pub fn new() -> Self {
        Self::with_limits(MAX_TRANSITION_LENGTH, MAX_TRANSITION_LENGTH_FOR_REMOVE)
    }

    pub fn with_limits(max_transition_length: u32, max_transition_length_for_remove: u32) -> Self {
        Self {
            id: next_graph_id(),
            nodes: Vec::new(),
            cache: HashMap::new(),
            roots: HashMap::new(),
            max_transition_length,
            max_transition_length_for_remove,
            next_token: 0,
        }
    }

    /// Identity of this graph. Guards from another graph are stale even when
    /// their local shape and token numbers coincide.
    pub const fn id(&self) -> GraphId {
        self.id
    }

    pub fn root(&mut self, prototype: Option<PrototypeId>) -> ShapeId {
        if let Some(&shape) = self.roots.get(&prototype) {
            return shape;
        }
        let token = self.fresh_token();
        let shape = self.push(Node {
            token,
            prototype,
            entries: Vec::new(),
            positions: HashMap::new(),
            deleted_offsets: Vec::new(),
            dictionary: DictionaryKind::None,
            last_add: None,
        });
        self.roots.insert(prototype, shape);
        shape
    }

    pub fn token(&self, shape: ShapeId) -> Result<LayoutToken, ShapeError> {
        Ok(self.node(shape)?.token)
    }

    pub fn property(
        &self,
        shape: ShapeId,
        key: &PropertyKey,
    ) -> Option<(PropertyOffset, Attributes)> {
        let node = self.nodes.get(shape.0 as usize)?;
        let entry = &node.entries[node.find(key)?];
        Some((entry.offset, entry.attributes))
    }

    pub fn keys(&self, shape: ShapeId) -> impl Iterator<Item = &PropertyKey> {
        self.nodes
            .get(shape.0 as usize)
            .into_iter()
            .flat_map(|node| node.entries.iter().map(|entry| &entry.key))
    }

    pub fn prototype(&self, shape: ShapeId) -> Result<Option<PrototypeId>, ShapeError> {
        Ok(self.node(shape)?.prototype)
    }

    pub fn dictionary_kind(&self, shape: ShapeId) -> Result<DictionaryKind, ShapeError> {
        Ok(self.node(shape)?.dictionary)
    }

    pub fn remove_property(
        &mut self,
        shape: ShapeId,
        key: &PropertyKey,
    ) -> Result<Transition, ShapeError> {
        self.edit(shape, key, Change::Remove, Attributes::NONE)
    }

    pub fn change_attributes(
        &mut self,
        shape: ShapeId,
        key: &PropertyKey,
        attributes: Attributes,
    ) -> Result<Transition, ShapeError> {
        self.edit(shape, key, Change::Attributes, attributes)
    }

    pub fn change_prototype(
        &mut self,
        shape: ShapeId,
        prototype: Option<PrototypeId>,
    ) -> Result<Transition, ShapeError> {
        let current = self.node(shape)?.prototype;
        if current == prototype {
            return Ok(self.transition(shape, INVALID_OFFSET, false));
        }
        let cacheable = self.node(shape)?.dictionary == DictionaryKind::None;
        let cache_key = (shape, Change::Prototype, None, Attributes::NONE, prototype);
        if cacheable && let Some(&(new_shape, _)) = self.cache.get(&cache_key) {
            return Ok(self.transition(new_shape, INVALID_OFFSET, false));
        }
        let new_shape = self.derive(shape, |node| node.prototype = prototype)?;
        if cacheable {
            self.cache.insert(cache_key, (new_shape, INVALID_OFFSET));
        }
        Ok(self.transition(new_shape, INVALID_OFFSET, false))
    }

    pub fn define_property<V>(
        &mut self,
        shape: ShapeId,
        key: PropertyKey,
        descriptor: &Descriptor<V>,
    ) -> Result<Transition, ShapeError> {
        let current = self.property(shape, &key);
        let attributes = match current {
            None => Attributes::for_new(descriptor),
            Some((_, attributes)) => {
                attributes_after(attributes, descriptor).map_err(ShapeError::Define)?
            }
        };
        match current {
            None => self.add_property(shape, key, attributes),
            Some((offset, current)) if current == attributes => {
                Ok(self.transition(shape, offset, false))
            }
            Some(_) => self.change_attributes(shape, &key, attributes),
        }
    }

    pub fn make_cacheable_dictionary(&mut self, shape: ShapeId) -> Result<ShapeId, ShapeError> {
        if self.node(shape)?.dictionary != DictionaryKind::None {
            return Ok(shape);
        }
        self.become_dictionary(shape, DictionaryKind::Cacheable)
    }

    pub fn add_property(
        &mut self,
        shape: ShapeId,
        key: PropertyKey,
        attributes: Attributes,
    ) -> Result<Transition, ShapeError> {
        self.add_property_ref(shape, &key, attributes)
    }

    pub(crate) fn add_property_ref(
        &mut self,
        shape: ShapeId,
        key: &PropertyKey,
        attributes: Attributes,
    ) -> Result<Transition, ShapeError> {
        let node = self.node(shape)?;
        if node.find(key).is_some() {
            return Err(ShapeError::DuplicateProperty);
        }
        if let Some((last, kind, new_shape, offset)) = &node.last_add
            && *kind == attributes
            && last == key
        {
            return Ok(self.transition(*new_shape, *offset, false));
        }
        let dictionary = node.dictionary;
        if dictionary != DictionaryKind::None {
            let offset = self.add_in_place(shape, key.clone(), attributes)?;
            return Ok(self.transition(shape, offset, true));
        }
        let depth = node.entries.len() as u32;
        let owned = key.clone();
        let cache_key = (shape, Change::Add, Some(owned), attributes, None);
        if let Some(&(new_shape, offset)) = self.cache.get(&cache_key) {
            // The key copied for the lookup becomes the memo.
            self.nodes[shape.0 as usize].last_add =
                cache_key.2.map(|key| (key, attributes, new_shape, offset));
            return Ok(self.transition(new_shape, offset, false));
        }
        if depth > self.max_transition_length {
            let dictionary = self.become_dictionary(shape, DictionaryKind::Cacheable)?;
            let offset = self.add_in_place(dictionary, key.clone(), attributes)?;
            return Ok(self.transition(dictionary, offset, true));
        }
        let offset = self.next_offset(shape);
        let new_shape = self.derive(shape, |node| {
            node.entries.push(Entry {
                key: key.clone(),
                offset,
                attributes,
            });
        })?;
        self.cache.insert(cache_key, (new_shape, offset));
        Ok(self.transition(new_shape, offset, false))
    }

    fn edit(
        &mut self,
        shape: ShapeId,
        key: &PropertyKey,
        change: Change,
        attributes: Attributes,
    ) -> Result<Transition, ShapeError> {
        let (dictionary, index, offset, current) = {
            let node = self.node(shape)?;
            let index = node.find(key).ok_or(ShapeError::MissingProperty)?;
            (
                node.dictionary,
                index,
                node.entries[index].offset,
                node.entries[index].attributes,
            )
        };
        if change == Change::Remove && current.contains(Attributes::DONT_DELETE) {
            return Err(ShapeError::NonConfigurable);
        }
        if change == Change::Attributes && current == attributes {
            return Ok(self.transition(shape, offset, false));
        }
        let cacheable = dictionary == DictionaryKind::None;
        let cache_key = (shape, change, Some(key.clone()), attributes, None);
        if cacheable && let Some(&(new_shape, new_offset)) = self.cache.get(&cache_key) {
            return Ok(self.transition(new_shape, new_offset, false));
        }
        let in_place = dictionary == DictionaryKind::Uncacheable
            || self.node(shape)?.entries.len() as u32 > self.max_transition_length_for_remove;
        if in_place {
            let target = if dictionary == DictionaryKind::Uncacheable {
                shape
            } else {
                self.become_dictionary(shape, DictionaryKind::Uncacheable)?
            };
            let index = self
                .node(target)?
                .find(key)
                .ok_or(ShapeError::MissingProperty)?;
            match change {
                Change::Remove => self.remove_in_place(target, index),
                Change::Attributes => self.set_attributes_in_place(target, index, attributes),
                _ => unreachable!(),
            }
            return Ok(self.transition(target, offset, true));
        }
        let new_shape = self.derive(shape, |node| match change {
            Change::Remove => {
                node.remove(index);
            }
            Change::Attributes => node.entries[index].attributes = attributes,
            _ => unreachable!(),
        })?;
        if cacheable {
            self.cache.insert(cache_key, (new_shape, offset));
        }
        Ok(self.transition(new_shape, offset, false))
    }

    fn node(&self, shape: ShapeId) -> Result<&Node, ShapeError> {
        self.nodes
            .get(shape.0 as usize)
            .ok_or(ShapeError::UnknownShape)
    }

    fn push(&mut self, node: Node) -> ShapeId {
        let shape = ShapeId(self.nodes.len() as u32);
        self.nodes.push(node);
        shape
    }

    fn fresh_token(&mut self) -> LayoutToken {
        self.next_token += 1;
        LayoutToken(self.next_token)
    }

    fn transition(&self, shape: ShapeId, offset: PropertyOffset, invalidated: bool) -> Transition {
        Transition {
            shape,
            token: self.nodes[shape.0 as usize].token,
            offset,
            invalidated,
        }
    }

    fn derive(
        &mut self,
        parent: ShapeId,
        change: impl FnOnce(&mut Node),
    ) -> Result<ShapeId, ShapeError> {
        let mut node = self.node(parent)?.clone();
        node.token = self.fresh_token();
        node.last_add = None;
        change(&mut node);
        let shape = self.push(node);
        let token = self.fresh_token();
        self.nodes[parent.0 as usize].token = token;
        Ok(shape)
    }

    fn become_dictionary(
        &mut self,
        shape: ShapeId,
        kind: DictionaryKind,
    ) -> Result<ShapeId, ShapeError> {
        self.derive(shape, |node| {
            if node.dictionary == DictionaryKind::None {
                node.positions = node
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, entry)| (entry.key.clone(), i))
                    .collect();
            }
            node.dictionary = kind;
        })
    }

    fn next_offset(&mut self, shape: ShapeId) -> PropertyOffset {
        let node = &mut self.nodes[shape.0 as usize];
        node.deleted_offsets
            .pop()
            .unwrap_or(node.entries.len() as PropertyOffset)
    }

    fn add_in_place(
        &mut self,
        shape: ShapeId,
        key: PropertyKey,
        attributes: Attributes,
    ) -> Result<PropertyOffset, ShapeError> {
        let offset = self.next_offset(shape);
        let token = self.fresh_token();
        let node = &mut self.nodes[shape.0 as usize];
        debug_assert_ne!(node.dictionary, DictionaryKind::None);
        node.positions.insert(key.clone(), node.entries.len());
        node.entries.push(Entry {
            key,
            offset,
            attributes,
        });
        node.token = token;
        Ok(offset)
    }

    fn remove_in_place(&mut self, shape: ShapeId, index: usize) {
        let token = self.fresh_token();
        let node = &mut self.nodes[shape.0 as usize];
        node.remove(index);
        node.token = token;
    }

    fn set_attributes_in_place(&mut self, shape: ShapeId, index: usize, attributes: Attributes) {
        let token = self.fresh_token();
        let node = &mut self.nodes[shape.0 as usize];
        node.entries[index].attributes = attributes;
        node.token = token;
    }
}

impl Node {
    fn find(&self, key: &PropertyKey) -> Option<usize> {
        if self.dictionary == DictionaryKind::None {
            self.entries.iter().position(|entry| entry.key == *key)
        } else {
            self.positions.get(key).copied()
        }
    }

    fn remove(&mut self, index: usize) {
        let entry = self.entries.remove(index);
        self.deleted_offsets.push(entry.offset);
        if self.dictionary != DictionaryKind::None {
            self.positions.remove(&entry.key);
            for (position, moved) in self.entries.iter().enumerate().skip(index) {
                *self
                    .positions
                    .get_mut(&moved.key)
                    .expect("indexed dictionary entry") = position;
            }
        }
    }
}

fn attributes_after<V>(
    current: Attributes,
    descriptor: &Descriptor<V>,
) -> Result<Attributes, DefineError> {
    let accessor = descriptor.is_accessor();
    let data = descriptor.is_data();
    if !current.is_configurable() {
        if descriptor.configurable_state() == Some(true) {
            return Err(DefineError::ChangeConfigurable);
        }
        if let Some(enumerable) = descriptor.enumerable_state()
            && enumerable != current.is_enumerable()
        {
            return Err(DefineError::ChangeEnumerable);
        }
        if (accessor || data) && accessor != current.is_accessor() {
            return Err(DefineError::ChangeAccessMechanism);
        }
        if !current.is_accessor()
            && !current.is_writable()
            && descriptor.writable_state() == Some(true)
        {
            return Err(DefineError::ChangeWritable);
        }
    }
    let mut target = current;
    if accessor {
        target = target.set(Attributes::ACCESSOR, true);
        target = target.set(Attributes::READ_ONLY, false);
    } else if data {
        target = target.set(Attributes::ACCESSOR, false);
        let writable = match descriptor.writable_state() {
            Some(writable) => writable,
            None if current.is_accessor() => false,
            None => current.is_writable(),
        };
        target = target.set(Attributes::READ_ONLY, !writable);
    }
    if let Some(enumerable) = descriptor.enumerable_state() {
        target = target.set(Attributes::DONT_ENUM, !enumerable);
    }
    if let Some(configurable) = descriptor.configurable_state() {
        target = target.set(Attributes::DONT_DELETE, !configurable);
    }
    Ok(target)
}

#[cfg(test)]
mod memo_tests;

#[cfg(test)]
#[rustfmt::skip]
mod tests {
    use super::*;

    fn key(name: &str) -> PropertyKey { PropertyKey::from(name) }
    fn data(writable: bool, enumerable: bool, configurable: bool) -> Attributes {
        Attributes::NONE.set(Attributes::READ_ONLY, !writable)
            .set(Attributes::DONT_ENUM, !enumerable).set(Attributes::DONT_DELETE, !configurable)
    }
    fn add(g: &mut ShapeGraph, s: ShapeId, name: &str, a: Attributes) -> Transition {
        g.add_property(s, key(name), a).unwrap()
    }
    fn encode(g: &ShapeGraph, shape: ShapeId) -> String {
        g.keys(shape).map(|key| {
            let a = g.property(shape, key).unwrap().1;
            format!("{}:{}{}{}{}", key.as_string().unwrap().iter().map(|u| format!("{u:04x}")).collect::<String>(),
                if a.is_enumerable() { "e" } else { "E" }, if a.is_configurable() { "c" } else { "C" },
                if a.is_accessor() { "a" } else { "d" }, if a.is_writable() { "w" } else { "W" })
        }).collect::<Vec<_>>().join(",")
    }

    #[test]
    fn dictionary_positions_follow_deletion_and_offset_reuse() {
        for removal_limit in [0, 32] {
            let mut g = ShapeGraph::with_limits(1, removal_limit);
            let mut shape = g.root(None);
            for name in ["a", "b", "c", "d"] {
                shape = add(&mut g, shape, name, Attributes::NONE).shape;
            }
            let deleted = g.remove_property(shape, &key("b")).unwrap();
            assert_eq!(g.property(deleted.shape, &key("b")), None);
            let e = add(&mut g, deleted.shape, "e", Attributes::NONE);
            assert_eq!(e.offset, deleted.offset);
            let attrs = data(false, true, true);
            let changed = g.change_attributes(e.shape, &key("d"), attrs).unwrap();
            assert_eq!(g.property(changed.shape, &key("d")), Some((3, attrs)));
            assert_eq!(g.property(changed.shape, &key("c")), Some((2, Attributes::NONE)));
            assert_eq!(g.keys(changed.shape).cloned().collect::<Vec<_>>(), ["a","c","d","e"].map(key));
            assert_eq!(g.add_property(changed.shape, key("e"), attrs), Err(ShapeError::DuplicateProperty));
        }
    }

    #[test]
    fn offsets_cache_tokens_and_failures() {
        let mut g = ShapeGraph::new();
        let r = g.root(None);
        let a = add(&mut g, r, "a", data(true, true, true));
        let b = add(&mut g, a.shape, "b", data(true, true, true));
        let c = add(&mut g, b.shape, "c", data(true, true, true));
        assert_eq!((a.offset, b.offset, c.offset), (0, 1, 2));
        let removed = g.remove_property(c.shape, &key("b")).unwrap();
        assert_eq!(removed.offset, 1);
        assert_eq!(g.property(removed.shape, &key("a")).unwrap().0, 0);
        assert_eq!(g.property(removed.shape, &key("c")).unwrap().0, 2);
        let d = add(&mut g, removed.shape, "d", data(true, true, true));
        assert_eq!(d.offset, 1);
        assert_eq!(g.keys(d.shape).cloned().collect::<Vec<_>>(), vec![key("a"), key("c"), key("d")]);
        let token = g.token(r).unwrap();
        let first = add(&mut g, r, "x", Attributes::NONE);
        let after = g.token(r).unwrap();
        assert_ne!(token, after);
        assert_eq!(g.add_property(r, key("x"), Attributes::NONE).unwrap(), first);
        assert_ne!(g.token(first.shape), Ok(after));
        assert_eq!(g.remove_property(r, &key("missing")), Err(ShapeError::MissingProperty));
        assert_eq!(g.token(r), Ok(after));
        assert_eq!(g.add_property(first.shape, key("x"), Attributes::NONE), Err(ShapeError::DuplicateProperty));
        assert_eq!(g.dictionary_kind(ShapeId(99)), Err(ShapeError::UnknownShape));
        assert_eq!(g.define_property(first.shape, key("x"), &Descriptor::data(Some(1), Some(true), Some(true), Some(true))).unwrap().token, g.token(first.shape).unwrap());
    }

    #[test]
    fn descriptors_prototype_and_dictionary_fallback() {
        let mut g = ShapeGraph::new();
        let r = g.root(None);
        let a = g.define_property(r, key("a"), &Descriptor::data(Some(1), Some(true), Some(true), Some(true))).unwrap();
        assert_eq!(g.property(a.shape, &key("a")).unwrap().1, Attributes::NONE);
        let ro = g.define_property(a.shape, key("a"), &Descriptor::data(Some(2), Some(false), None, None)).unwrap();
        assert_eq!((ro.offset, g.property(ro.shape, &key("a")).unwrap().1), (a.offset, Attributes::READ_ONLY));
        let acc = g.define_property(r, key("g"), &Descriptor::accessor(Some(1), None, Some(true), Some(true))).unwrap();
        assert!(g.property(acc.shape, &key("g")).unwrap().1.is_accessor());
        let locked = g.define_property(r, key("b"), &Descriptor::data(Some(1), Some(true), Some(false), Some(false))).unwrap();
        assert_eq!(g.define_property(locked.shape, key("b"), &Descriptor::accessor(Some(1), None, None, None)), Err(ShapeError::Define(DefineError::ChangeAccessMechanism)));
        assert_eq!(g.define_property(locked.shape, key("b"), &Descriptor::<i32>::generic(Some(true), None)), Err(ShapeError::Define(DefineError::ChangeEnumerable)));
        assert_eq!(g.remove_property(locked.shape, &key("b")), Err(ShapeError::NonConfigurable));
        let readonly = g.define_property(r, key("c"), &Descriptor::data(Some(1), Some(false), Some(false), Some(false))).unwrap();
        assert_eq!(g.define_property(readonly.shape, key("c"), &Descriptor::<i32>::data(None, Some(true), None, None)), Err(ShapeError::Define(DefineError::ChangeWritable)));

        let one = PrototypeId::new(1);
        let two = PrototypeId::new(2);
        assert_ne!(g.root(Some(one)), g.root(Some(two)));
        let r1 = g.root(Some(one));
        let p = add(&mut g, r1, "p", Attributes::NONE);
        let null = g.change_prototype(p.shape, None).unwrap();
        assert_eq!((g.prototype(null.shape), g.property(null.shape, &key("p")).unwrap().0), (Ok(None), p.offset));
        assert_eq!(g.change_prototype(p.shape, None).unwrap(), null);
        let second = g.change_prototype(p.shape, Some(two)).unwrap();
        assert_ne!(null.shape, second.shape);
        assert_eq!(second.offset, INVALID_OFFSET);

        let mut d = ShapeGraph::with_limits(1, 1);
        let r = d.root(None);
        let a = add(&mut d, r, "a", Attributes::NONE);
        let b = add(&mut d, a.shape, "b", Attributes::NONE);
        let c = add(&mut d, b.shape, "c", Attributes::NONE);
        assert_eq!(d.dictionary_kind(c.shape), Ok(DictionaryKind::Cacheable));
        assert!(c.invalidated);
        let token = d.token(c.shape).unwrap();
        let e = add(&mut d, c.shape, "d", Attributes::NONE);
        assert_eq!(e.shape, c.shape);
        assert_ne!(d.token(c.shape), Ok(token));
        assert!(e.invalidated);
        let removed = d.remove_property(c.shape, &key("a")).unwrap();
        assert_ne!(removed.shape, c.shape);
        assert_eq!(d.dictionary_kind(removed.shape), Ok(DictionaryKind::Uncacheable));
        assert_eq!(d.property(removed.shape, &key("a")), None);
        let token = d.token(removed.shape).unwrap();
        let changed = d.change_attributes(removed.shape, &key("b"), Attributes::READ_ONLY).unwrap();
        assert_eq!(changed.shape, removed.shape);
        assert_ne!(d.token(removed.shape), Ok(token));
        assert_eq!(d.property(removed.shape, &key("b")).unwrap().1, Attributes::READ_ONLY);
    }

    fn define(g: &mut ShapeGraph, s: &mut ShapeId, statuses: &mut Vec<&'static str>, name: &str, d: Descriptor<i32>) {
        let result = g.define_property(*s, key(name), &d);
        statuses.push(if result.is_ok() { "ok" } else { "err" });
        if let Ok(t) = result { *s = t.shape; }
    }

    #[test]
    #[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
    fn differential_descriptor_and_deletion_sequence() {
        let mut g = ShapeGraph::new();
        let mut s = g.root(None);
        let mut statuses = Vec::new();
        define(&mut g, &mut s, &mut statuses, "a", Descriptor::data(Some(1), Some(true), Some(true), Some(true)));
        define(&mut g, &mut s, &mut statuses, "b", Descriptor::data(Some(1), Some(false), Some(false), Some(false)));
        define(&mut g, &mut s, &mut statuses, "01", Descriptor::data(Some(1), Some(true), Some(true), Some(true)));
        define(&mut g, &mut s, &mut statuses, "b", Descriptor::generic(Some(true), None));
        s = g.remove_property(s, &key("a")).unwrap().shape; statuses.push("ok");
        statuses.push(if g.remove_property(s, &key("b")).is_ok() { "ok" } else { "err" });
        let script = r#""use strict";
function enc(u){let s="";for(let i=0;i<u.length;i++){let h=u[i].charCodeAt(0).toString(16);while(h.length<4)h="0"+h;s+=h}return s}
function shape(o){return Reflect.ownKeys(o).map(k=>{let d=Object.getOwnPropertyDescriptor(o,k);return enc(k)+":"+(d.enumerable?"e":"E")+(d.configurable?"c":"C")+("value"in d?"d":"a")+("value"in d&&d.writable?"w":"W")}).join(",")}
function step(f){try{f();return"ok"}catch(e){return"err"}}
let o={}, st=[], define=(n,d)=>st.push(step(()=>Object.defineProperty(o,n,d)));
define("a",{value:1,writable:true,enumerable:true,configurable:true});
define("b",{value:1,writable:false,enumerable:false,configurable:false});
define("01",{value:1,writable:true,enumerable:true,configurable:true});
define("b",{enumerable:true});
st.push(step(()=>{if(!Reflect.deleteProperty(o,"a"))throw 0}));
st.push(step(()=>{if(!Reflect.deleteProperty(o,"b"))throw 0}));
print(st.join(","));print(shape(o));
"#;
        let output = std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC")).args(["-e",script]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let mut lines = stdout.lines();
        assert_eq!(statuses, lines.next().unwrap().split(',').collect::<Vec<_>>());
        assert_eq!(encode(&g, s), lines.next().unwrap());
    }
}
