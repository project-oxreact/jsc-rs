// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// The tests and original Rust portions of this file are available under the
// BSD 3-Clause license in the repository's LICENSE file. The rope structure
// is adapted from WebKit's rope representation; the applicable original
// notices and license terms are retained below, and adapted portions remain
// subject to those terms.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/JSString.h
//     JSString::MaxLength, JSRopeString, JSRopeString::RopeBuilder and the
//     three-fiber rope representation
//
//   Source/JavaScriptCore/runtime/JSString.cpp
//     JSRopeString::resolveRopeWithFunction, resolveRopeInternalNoSubstring
//     and resolveToBuffer
//
//   Source/WTF/wtf/text/StringImpl.h
//     StringImpl::MaxLength, isValidLength and createSubstringSharingImpl
//
// The notices below are reproduced from the adapted files. The LGPL-covered
// portions remain under the GNU Lesser General Public License, version 2 or
// later; the tests and original Rust portions remain under BSD-3-Clause.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/JSString.h
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2023 Apple Inc. All rights reserved.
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
// Source/JavaScriptCore/runtime/JSString.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2002 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2004-2021 Apple Inc. All rights reserved.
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
// Source/WTF/wtf/text/StringImpl.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2005-2024 Apple Inc. All rights reserved.
 * Copyright (C) 2009 Google Inc. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */

//! An immutable UTF-16 rope for the VM.
//!
//! The rope is a persistent balanced binary tree of bounded flat leaves. A
//! `Rope` clone increments one `Rc`; it does not copy characters or tree
//! nodes. Concatenation shares both operands, so a subtree can appear many
//! times without extra storage. Repeated doubling from one code unit
//! therefore represents `2^30` characters with only the nodes created by the
//! doublings, and a further doubling is rejected by [`Rope::try_concat`]
//! before any allocation because the result would exceed
//! [`MAX_STRING_LENGTH`].
//!
//! Leaves hold at most [`MAX_LEAF_LENGTH`] code units. Concatenation uses an
//! AVL join, so appending one code unit at a time keeps the tree height
//! logarithmic instead of producing a skewed chain. Indexing and slicing
//! descend that tree without flattening the whole string.
//!
//! [`Rope::flatten`] traverses iteratively and requires an explicit caller
//! limit; if the rope is longer than the limit it returns
//! [`RopeError::LimitExceeded`] without allocating the result. Dropping a
//! `Rope` is iterative as well, so a deliberately skewed tree cannot overflow
//! the call stack when it is destroyed.
//!
//! This module does not allocate JavaScript heap cells and does not perform
//! argument coercion. Callers supply UTF-16 code units and convert their own
//! indices and lengths.

use std::fmt;
use std::rc::Rc;

/// The maximum number of UTF-16 code units in a JavaScript string.
///
/// This is `JSString::MaxLength` and `String::MaxLength` in JavaScriptCore,
/// both `std::numeric_limits<int32_t>::max()`.
pub const MAX_STRING_LENGTH: usize = i32::MAX as usize;

/// Largest flat UTF-16 view allowed by StringImpl::isValidLength. The
/// unsigned byte count includes the header and the character storage.
/// A rope can have a greater logical length until a builtin needs a view.
pub(crate) const MAX_UTF16_VIEW_LENGTH: usize = {
    const HEADER: usize = 2 * size_of::<u32>() + 2 * size_of::<usize>();
    (u32::MAX as usize - HEADER) / size_of::<u16>()
};

/// The maximum number of UTF-16 code units stored in one flat leaf.
pub const MAX_LEAF_LENGTH: usize = 64;

/// A failure from a rope construction or traversal operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RopeError {
    /// The requested result would exceed [`MAX_STRING_LENGTH`].
    LengthOverflow,
    /// Flattening was asked for fewer code units than the rope contains.
    LimitExceeded,
    /// Storage for a leaf or flattened result could not be allocated.
    AllocationFailed,
}

impl fmt::Display for RopeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::LengthOverflow => "rope length exceeds the maximum string length",
            Self::LimitExceeded => "rope is longer than the flattening limit",
            Self::AllocationFailed => "rope storage could not be allocated",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for RopeError {}

/// An immutable UTF-16 rope.
///
/// Cloning is constant time and shares the whole tree.
#[derive(Clone)]
pub struct Rope {
    root: Option<Rc<Node>>,
    length: usize,
    /// The one code unit every position holds, for a non-empty rope that
    /// repeats a single unit. It is kept through concatenation and slicing,
    /// so it costs nothing to ask. See [`Rope::repeated_unit`].
    repeated: Option<u16>,
}

enum Node {
    Leaf(Box<[u16]>),
    Concat {
        left: Rc<Node>,
        right: Rc<Node>,
        length: usize,
        height: u32,
    },
}

impl Rope {
    /// Creates an empty rope.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            root: None,
            length: 0,
            repeated: None,
        }
    }

    /// Creates a rope from UTF-16 code units.
    ///
    /// The units are copied into bounded leaves and combined into a balanced
    /// tree. Returns [`RopeError::LengthOverflow`] before allocating when the
    /// input exceeds [`MAX_STRING_LENGTH`].
    pub fn from_units(units: &[u16]) -> Result<Self, RopeError> {
        if units.len() > MAX_STRING_LENGTH {
            return Err(RopeError::LengthOverflow);
        }
        if units.is_empty() {
            return Ok(Self::empty());
        }

        let leaves: Vec<Rc<Node>> = units
            .chunks(MAX_LEAF_LENGTH)
            .map(|chunk| Rc::new(Node::Leaf(chunk.to_vec().into_boxed_slice())))
            .collect();
        let root = build_balanced(&leaves);
        let repeated = units
            .first()
            .copied()
            .filter(|first| units.iter().all(|unit| unit == first));
        Ok(Self {
            root: Some(root),
            length: units.len(),
            repeated,
        })
    }

    /// Creates a rope from a Rust string.
    pub fn from_text(text: &str) -> Result<Self, RopeError> {
        let length = text.encode_utf16().count();
        if length > MAX_STRING_LENGTH {
            return Err(RopeError::LengthOverflow);
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        Self::from_units(&units)
    }

    /// Returns the length in UTF-16 code units.
    #[must_use]
    pub fn len(&self) -> usize {
        self.length
    }

    /// Returns whether the rope is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// The code unit that fills the whole rope, when it is non-empty and
    /// every position holds the same one, as in `"?".repeat(n)`.
    ///
    /// This is a constant-time property that concatenation and slicing keep.
    /// A `Some` is always right, but a uniform rope that was put together from
    /// pieces that are not themselves marked can answer `None`.
    #[must_use]
    pub fn repeated_unit(&self) -> Option<u16> {
        self.repeated
    }

    /// Returns whether both ropes share the same root node.
    ///
    /// This is an O(1) identity check, useful before comparing code units.
    #[must_use]
    pub fn shares_storage(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (Some(left), Some(right)) => Rc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }

    /// Returns the code unit at `index`, or `None` when out of range.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<u16> {
        if index >= self.length {
            return None;
        }
        let mut node = self.root.as_deref()?;
        let mut index = index;
        loop {
            match node {
                Node::Leaf(units) => return units.get(index).copied(),
                Node::Concat { left, right, .. } => {
                    let left_length = node_length(left);
                    if index < left_length {
                        node = left;
                    } else {
                        index -= left_length;
                        node = right;
                    }
                }
            }
        }
    }

    /// Returns the half-open range `start..end`, or `None` when the range is
    /// not inside the rope.
    ///
    /// An empty in-range range returns an empty rope. A full range returns a
    /// clone that shares the root.
    #[must_use]
    pub fn slice(&self, start: usize, end: usize) -> Option<Self> {
        if start > end || end > self.length {
            return None;
        }
        if start == end {
            return Some(Self::empty());
        }
        let root = self.root.as_ref()?;
        let sliced = slice_node(root, start, end)?;
        Some(Self {
            root: Some(sliced),
            length: end - start,
            repeated: self.repeated,
        })
    }

    /// Concatenates two ropes, checking the JavaScriptCore length limit
    /// before creating or allocating any node.
    ///
    /// Empty operands return a compact clone of the other operand.
    pub fn try_concat(&self, other: &Self) -> Result<Self, RopeError> {
        let length = self
            .length
            .checked_add(other.length)
            .ok_or(RopeError::LengthOverflow)?;
        if length > MAX_STRING_LENGTH {
            return Err(RopeError::LengthOverflow);
        }
        if self.is_empty() {
            return Ok(other.clone());
        }
        if other.is_empty() {
            return Ok(self.clone());
        }

        let left = Rc::clone(self.root.as_ref().expect("non-empty rope has a root"));
        let right = Rc::clone(other.root.as_ref().expect("non-empty rope has a root"));
        let repeated = self.repeated.filter(|unit| other.repeated == Some(*unit));
        Ok(Self {
            root: Some(concat_nodes(left, right)),
            length,
            repeated,
        })
    }

    /// Flattens the rope into code units, failing when it is longer than
    /// `limit`.
    ///
    /// Traversal uses an explicit stack rather than recursion. The caller's
    /// limit is checked before the output vector is allocated.
    pub fn flatten(&self, limit: usize) -> Result<Vec<u16>, RopeError> {
        if self.length > limit {
            return Err(RopeError::LimitExceeded);
        }
        let mut output = Vec::new();
        output
            .try_reserve(self.length)
            .map_err(|_| RopeError::AllocationFailed)?;
        let Some(root) = self.root.as_deref() else {
            return Ok(output);
        };

        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match node {
                Node::Leaf(units) => output.extend_from_slice(units),
                Node::Concat { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
            }
        }
        Ok(output)
    }
}

impl Default for Rope {
    fn default() -> Self {
        Self::empty()
    }
}

impl fmt::Debug for Rope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Rope")
            .field("len", &self.length)
            .finish()
    }
}

impl Drop for Rope {
    fn drop(&mut self) {
        let Some(root) = self.root.take() else {
            return;
        };

        // Dismantle only uniquely owned nodes. Shared subtrees stay alive and
        // are popped when their last owning parent is processed. This is
        // iterative so a skewed tree cannot overflow the call stack.
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match Rc::try_unwrap(node) {
                Ok(Node::Concat { left, right, .. }) => {
                    stack.push(left);
                    stack.push(right);
                }
                Ok(Node::Leaf(_)) => {}
                Err(shared) => drop(shared),
            }
        }
    }
}

fn node_length(node: &Rc<Node>) -> usize {
    match &**node {
        Node::Leaf(units) => units.len(),
        Node::Concat { length, .. } => *length,
    }
}

fn node_height(node: &Rc<Node>) -> u32 {
    match &**node {
        Node::Leaf(_) => 1,
        Node::Concat { height, .. } => *height,
    }
}

fn make_node(left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    let length = node_length(&left) + node_length(&right);
    debug_assert!(length <= MAX_STRING_LENGTH);
    let height = node_height(&left).max(node_height(&right)) + 1;
    Rc::new(Node::Concat {
        left,
        right,
        length,
        height,
    })
}

fn children(node: &Rc<Node>) -> (Rc<Node>, Rc<Node>) {
    match &**node {
        Node::Concat { left, right, .. } => (Rc::clone(left), Rc::clone(right)),
        Node::Leaf(_) => unreachable!("a leaf has no children"),
    }
}

/// Joins two AVL trees. The recursion depth is the height difference, which is
/// logarithmic for ropes produced by this module.
fn join(left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    let left_height = node_height(&left);
    let right_height = node_height(&right);

    if left_height > right_height + 1 {
        let (left_left, left_right) = children(&left);
        balance_node(left_left, join(left_right, right))
    } else if right_height > left_height + 1 {
        let (right_left, right_right) = children(&right);
        balance_node(join(left, right_left), right_right)
    } else {
        make_node(left, right)
    }
}

/// Rebalances a node whose children differ by at most two levels.
fn balance_node(left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    let left_height = node_height(&left);
    let right_height = node_height(&right);

    if left_height > right_height + 1 {
        let (left_left, left_right) = children(&left);
        if node_height(&left_left) >= node_height(&left_right) {
            make_node(left_left, make_node(left_right, right))
        } else {
            let (left_right_left, left_right_right) = children(&left_right);
            make_node(
                make_node(left_left, left_right_left),
                make_node(left_right_right, right),
            )
        }
    } else if right_height > left_height + 1 {
        let (right_left, right_right) = children(&right);
        if node_height(&right_right) >= node_height(&right_left) {
            make_node(make_node(left, right_left), right_right)
        } else {
            let (right_left_left, right_left_right) = children(&right_left);
            make_node(
                make_node(left, right_left_left),
                make_node(right_left_right, right_right),
            )
        }
    } else {
        make_node(left, right)
    }
}

fn concat_nodes(left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    if let (Node::Leaf(left_units), Node::Leaf(right_units)) = (&*left, &*right)
        && left_units.len() + right_units.len() <= MAX_LEAF_LENGTH
    {
        let mut units = Vec::with_capacity(left_units.len() + right_units.len());
        units.extend_from_slice(left_units);
        units.extend_from_slice(right_units);
        return Rc::new(Node::Leaf(units.into_boxed_slice()));
    }
    join(left, right)
}

fn build_balanced(leaves: &[Rc<Node>]) -> Rc<Node> {
    debug_assert!(!leaves.is_empty());
    if leaves.len() == 1 {
        return Rc::clone(&leaves[0]);
    }
    let middle = leaves.len() / 2;
    let left = build_balanced(&leaves[..middle]);
    let right = build_balanced(&leaves[middle..]);
    join(left, right)
}

fn slice_node(node: &Rc<Node>, start: usize, end: usize) -> Option<Rc<Node>> {
    debug_assert!(start < end);
    let length = node_length(node);
    if start == 0 && end == length {
        return Some(Rc::clone(node));
    }

    match &**node {
        Node::Leaf(units) => Some(Rc::new(Node::Leaf(
            units[start..end].to_vec().into_boxed_slice(),
        ))),
        Node::Concat { left, right, .. } => {
            let left_length = node_length(left);
            if end <= left_length {
                slice_node(left, start, end)
            } else if start >= left_length {
                slice_node(right, start - left_length, end - left_length)
            } else {
                let left_part = slice_node(left, start, left_length)?;
                let right_part = slice_node(right, 0, end - left_length)?;
                Some(concat_nodes(left_part, right_part))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_LEAF_LENGTH, MAX_STRING_LENGTH, Node, Rope, RopeError, node_height};

    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn hex(value: &[u16]) -> String {
        if value.is_empty() {
            return "-".to_owned();
        }
        value.iter().map(|unit| format!("{unit:04x}")).collect()
    }

    fn flatten(rope: &Rope) -> Vec<u16> {
        rope.flatten(rope.len()).unwrap()
    }

    fn assert_leaves_bounded(rope: &Rope) {
        let Some(root) = rope.root.as_deref() else {
            return;
        };
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match node {
                Node::Leaf(units) => {
                    assert!(!units.is_empty());
                    assert!(units.len() <= MAX_LEAF_LENGTH);
                }
                Node::Concat { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
            }
        }
    }

    fn assert_balanced(node: &Node) -> (usize, u32) {
        match node {
            Node::Leaf(units) => (units.len(), 1),
            Node::Concat {
                left,
                right,
                length,
                height,
            } => {
                let (left_length, left_height) = assert_balanced(left);
                let (right_length, right_height) = assert_balanced(right);
                assert_eq!(*length, left_length + right_length);
                assert_eq!(*height, left_height.max(right_height) + 1);
                assert!(
                    left_height.abs_diff(right_height) <= 1,
                    "unbalanced children: {left_height} vs {right_height}"
                );
                (*length, *height)
            }
        }
    }

    fn assert_avl(rope: &Rope) {
        if let Some(root) = rope.root.as_deref() {
            let (length, _) = assert_balanced(root);
            assert_eq!(length, rope.len());
        }
    }

    #[test]
    fn a_rope_of_one_unit_says_which() {
        let unit = |units: &[u16]| Rope::from_units(units).unwrap();
        assert_eq!(unit(&[]).repeated_unit(), None);
        assert_eq!(unit(&[7]).repeated_unit(), Some(7));
        assert_eq!(unit(&[7; 200]).repeated_unit(), Some(7));
        assert_eq!(unit(&[7, 8]).repeated_unit(), None);

        // Doubling keeps it without visiting a unit.
        let mut doubled = unit(&[9]);
        for _ in 0..30 {
            doubled = doubled.try_concat(&doubled).unwrap();
        }
        assert_eq!(doubled.len(), 1 << 30);
        assert_eq!(doubled.repeated_unit(), Some(9));
        let slice = doubled.slice(3, 1 << 29).unwrap();
        assert_eq!(slice.repeated_unit(), Some(9));
        assert_eq!(
            doubled.try_concat(&unit(&[9])).unwrap().repeated_unit(),
            Some(9)
        );
        assert_eq!(
            Rope::empty().try_concat(&doubled).unwrap().repeated_unit(),
            Some(9)
        );

        // Another unit anywhere ends it, and an empty slice has none.
        assert_eq!(
            doubled.try_concat(&unit(&[10])).unwrap().repeated_unit(),
            None
        );
        assert_eq!(
            unit(&[10]).try_concat(&doubled).unwrap().repeated_unit(),
            None
        );
        assert_eq!(
            unit(&[1]).try_concat(&unit(&[2])).unwrap().repeated_unit(),
            None
        );
        assert_eq!(doubled.slice(5, 5).unwrap().repeated_unit(), None);
        assert_eq!(skewed_rope(5).repeated_unit(), None);
    }

    fn skewed_rope(depth: usize) -> Rope {
        let mut node = Rc::new(Node::Leaf(vec![b'a' as u16].into_boxed_slice()));
        let mut length = 1;
        for index in 0..depth {
            let right = Rc::new(Node::Leaf(
                vec![(b'a' + (index % 26) as u8) as u16].into_boxed_slice(),
            ));
            let height = node_height(&node) + 1;
            length += 1;
            node = Rc::new(Node::Concat {
                left: node,
                right,
                length,
                height,
            });
        }
        Rope {
            root: Some(node),
            length,
            repeated: None,
        }
    }

    #[test]
    fn random_concat_and_slice_match_a_flat_vector() {
        let mut state = 0x1234_5678_9ABC_DEF0_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        let mut rope = Rope::empty();
        let mut flat = Vec::new();
        for step in 0..1_000 {
            if flat.len() < 4_000 && next() % 3 != 0 {
                let length = (next() % 17) as usize;
                let mut chunk = Vec::with_capacity(length);
                for _ in 0..length {
                    let unit = match next() % 5 {
                        0 => (0xD800 + next() % 0x800) as u16,
                        1 => (next() % 0x80) as u16,
                        _ => next() as u16,
                    };
                    chunk.push(unit);
                }
                let other = Rope::from_units(&chunk).unwrap();
                rope = rope.try_concat(&other).unwrap();
                flat.extend_from_slice(&chunk);
            } else if !flat.is_empty() {
                let start = (next() as usize) % (flat.len() + 1);
                let end = start + (next() as usize) % (flat.len() - start + 1);
                rope = rope.slice(start, end).unwrap();
                flat = flat[start..end].to_vec();
            }

            if step % 10 == 0 {
                assert_eq!(rope.len(), flat.len());
                assert_eq!(flatten(&rope), flat);
                assert_avl(&rope);
                assert_leaves_bounded(&rope);
                if !flat.is_empty() {
                    let position = (next() as usize) % flat.len();
                    assert_eq!(rope.get(position), Some(flat[position]));
                }
                assert_eq!(rope.get(flat.len()), None);
            }
        }
    }

    #[test]
    fn empty_and_compact_clone() {
        let empty = Rope::empty();
        assert_eq!(empty.len(), 0);
        assert!(empty.is_empty());
        assert_eq!(empty.get(0), None);
        assert_eq!(empty.flatten(0), Ok(Vec::new()));
        assert_eq!(empty.slice(0, 0).map(|rope| rope.len()), Some(0));
        assert!(empty.slice(0, 1).is_none());

        let rope = Rope::from_text("abcdef").unwrap();
        let clone = rope.clone();
        assert!(Rc::ptr_eq(
            rope.root.as_ref().unwrap(),
            clone.root.as_ref().unwrap()
        ));
        assert!(Rc::strong_count(rope.root.as_ref().unwrap()) >= 2);
        assert_eq!(flatten(&clone), utf16("abcdef"));
    }

    #[test]
    fn indexing_flattening_and_bounded_leaves() {
        let units: Vec<u16> = (0..200).map(|index| (index + 0x100) as u16).collect();
        let rope = Rope::from_units(&units).unwrap();
        assert_eq!(rope.len(), units.len());
        for (index, expected) in units.iter().enumerate() {
            assert_eq!(rope.get(index), Some(*expected), "{index}");
        }
        assert_eq!(rope.get(units.len()), None);
        assert_eq!(flatten(&rope), units);
        assert_leaves_bounded(&rope);
        assert_avl(&rope);
    }

    #[test]
    fn slicing_shares_or_copies_only_the_needed_subtree() {
        let units: Vec<u16> = (0..300).map(|index| (index as u16) | 0x0100).collect();
        let rope = Rope::from_units(&units).unwrap();

        let full = rope.slice(0, rope.len()).unwrap();
        assert!(Rc::ptr_eq(
            rope.root.as_ref().unwrap(),
            full.root.as_ref().unwrap()
        ));

        for (start, end) in [(0, 0), (0, 1), (5, 70), (63, 65), (100, 250), (299, 300)] {
            let sliced = rope.slice(start, end).unwrap();
            assert_eq!(sliced.len(), end - start);
            assert_eq!(flatten(&sliced), units[start..end].to_vec());
            assert_leaves_bounded(&sliced);
            assert_avl(&sliced);
        }

        assert!(rope.slice(1, 0).is_none());
        assert!(rope.slice(0, rope.len() + 1).is_none());
    }

    #[test]
    fn concatenation_keeps_avl_shape_and_shares_subtrees() {
        let mut rope = Rope::empty();
        for index in 0..2_000 {
            let unit = Rope::from_units(&[(b'a' + (index % 26) as u8) as u16]).unwrap();
            rope = rope.try_concat(&unit).unwrap();
            assert_avl(&rope);
        }
        assert_eq!(rope.len(), 2_000);
        assert_leaves_bounded(&rope);

        let left = Rope::from_text("hello ").unwrap();
        let right = Rope::from_text("world").unwrap();
        let joined = left.try_concat(&right).unwrap();
        assert_eq!(flatten(&joined), utf16("hello world"));
        assert_eq!(joined.get(0), Some(u16::from(b'h')));
        assert_eq!(joined.get(10), Some(u16::from(b'd')));
        assert_eq!(joined.get(11), None);
        assert_avl(&joined);

        let empty = Rope::empty();
        let same = joined.try_concat(&empty).unwrap();
        assert!(Rc::ptr_eq(
            joined.root.as_ref().unwrap(),
            same.root.as_ref().unwrap()
        ));
    }

    #[test]
    fn shared_doubling_represents_two_to_the_thirtieth_without_bulk_allocation() {
        let mut rope = Rope::from_text("a").unwrap();
        for _ in 0..30 {
            rope = rope.try_concat(&rope).unwrap();
        }
        assert_eq!(rope.len(), 1 << 30);
        if let Node::Concat { left, right, .. } = rope.root.as_deref().unwrap() {
            assert!(
                Rc::ptr_eq(left, right),
                "the final doubling must reuse the same subtree"
            );
        } else {
            panic!("a doubled rope must be a concat");
        }
        assert_eq!(rope.get(0), Some(u16::from(b'a')));
        assert_eq!(rope.get((1 << 30) - 1), Some(u16::from(b'a')));
        assert_eq!(rope.get(1 << 30), None);

        let slice = rope.slice(123, 128).unwrap();
        assert_eq!(slice.len(), 5);
        assert_eq!(slice.flatten(5), Ok(utf16("aaaaa")));

        assert_eq!(
            rope.flatten(1_024),
            Err(RopeError::LimitExceeded),
            "a bounded flatten must reject without allocating the full result"
        );
        assert_eq!(
            rope.try_concat(&rope).err(),
            Some(RopeError::LengthOverflow),
            "2^31 exceeds JSString::MaxLength"
        );
        assert_eq!(MAX_STRING_LENGTH, i32::MAX as usize);
    }

    #[test]
    fn skewed_tree_drop_and_flatten_are_iterative() {
        let rope = skewed_rope(100_000);
        assert_eq!(rope.len(), 100_001);
        assert_eq!(rope.get(0), Some(u16::from(b'a')));
        assert!(rope.get(100_000).is_some());
        let flattened = rope.flatten(rope.len()).unwrap();
        assert_eq!(flattened.len(), rope.len());
        drop(rope);
    }

    #[test]
    fn flatten_limit_is_checked_before_output_allocation() {
        let rope = Rope::from_units(&vec![0x0041; 10_000]).unwrap();
        assert_eq!(rope.flatten(9_999), Err(RopeError::LimitExceeded));
        assert_eq!(rope.flatten(10_000), Ok(vec![0x0041; 10_000]));
    }

    fn small_strings() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("a"),
            utf16("ab"),
            utf16("abc"),
            utf16("hello"),
            utf16("0123456789"),
            utf16("abababa"),
            vec![0x0000],
            utf16("a\u{0000}b"),
            vec![0xD83D, 0xDE00],
            utf16("a\u{1F600}b"),
            vec![0xD800],
            vec![0xD800, 0x0061],
            vec![0x0061, 0xDC00],
            vec![0xD800, 0xD800, 0xDC00],
        ]
    }

    const NATIVE_TIMEOUT: Duration = Duration::from_secs(120);

    fn native() -> (PathBuf, PathBuf) {
        let jsc = PathBuf::from(
            std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell"),
        );
        let release = PathBuf::from(
            std::env::var_os("WEBKIT_RELEASE")
                .expect("WEBKIT_RELEASE must name the pinned WebKit release directory"),
        );
        assert!(
            jsc.is_file(),
            "NATIVE_JSC does not name a file: {}",
            jsc.display()
        );
        assert!(
            release.join("lib").is_dir(),
            "WEBKIT_RELEASE has no lib directory: {}",
            release.display()
        );
        (jsc, release)
    }

    fn run_native(script: &str, input: &str) -> String {
        let (jsc, release) = native();
        let mut child = Command::new(jsc)
            .env("LD_LIBRARY_PATH", release.join("lib"))
            .args(["-e", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the native shell");

        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let input = input.to_owned();
        let writer = std::thread::spawn(move || {
            // A write error means the shell died; the wait below reports it.
            let _ = stdin.write_all(input.as_bytes());
        });
        let stdout_reader = std::thread::spawn(move || {
            let mut output = String::new();
            stdout.read_to_string(&mut output).unwrap();
            output
        });
        let stderr_reader = std::thread::spawn(move || {
            let mut output = String::new();
            stderr.read_to_string(&mut output).unwrap();
            output
        });

        let deadline = Instant::now() + NATIVE_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                writer.join().unwrap();
                let stdout = stdout_reader.join().unwrap();
                let stderr = stderr_reader.join().unwrap();
                panic!(
                    "the native shell did not finish within {NATIVE_TIMEOUT:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        };

        writer.join().unwrap();
        let stdout = stdout_reader.join().unwrap();
        let stderr = stderr_reader.join().unwrap();
        assert!(
            status.success(),
            "the native shell failed: {status}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        stdout
    }

    fn escape(value: &[u16]) -> String {
        let mut escaped = String::with_capacity(value.len() * 6);
        for unit in value {
            escaped.push_str(&format!("\\u{unit:04x}"));
        }
        escaped
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn differential_small_strings_against_native_jsc() {
        const SCRIPT: &str = r#""use strict";
function decode(field) { return JSON.parse('"' + field + '"'); }
function encode(value) {
    if (!value.length)
        return "-";
    let result = "";
    for (let index = 0; index < value.length; index++) {
        let unit = value.charCodeAt(index).toString(16);
        while (unit.length < 4)
            unit = "0" + unit;
        result += unit;
    }
    return result;
}
const count = +readline();
for (let index = 0; index < count; index++) {
    const fields = readline().split("\t");
    const operation = fields[0];
    if (operation === "concat") {
        print("ok\t" + encode(decode(fields[1]) + decode(fields[2])));
    } else if (operation === "get") {
        const string = decode(fields[1]);
        const position = Number(fields[2]);
        print(position < string.length ? "ok\t" + encode(string[position]) : "u");
    } else if (operation === "slice") {
        const string = decode(fields[1]);
        print("ok\t" + encode(string.slice(Number(fields[2]), Number(fields[3]))));
    } else if (operation === "flatten") {
        print("ok\t" + encode(decode(fields[1])));
    } else {
        print("err\tUnknownOperation");
    }
}
"#;

        let strings = small_strings();
        let mut cases = Vec::new();
        for (index, string) in strings.iter().enumerate() {
            cases.push(format!("flatten\t{}", escape(string)));
            for position in 0..=string.len() {
                cases.push(format!("get\t{}\t{position}", escape(string)));
            }
            for (start, end) in [
                (0, 0),
                (0, 1),
                (1, string.len()),
                (0, string.len()),
                (string.len() / 2, string.len()),
            ] {
                if start <= end && end <= string.len() {
                    cases.push(format!("slice\t{}\t{start}\t{end}", escape(string)));
                }
            }
            let _ = index;
        }
        for left in &strings {
            for right in &strings {
                cases.push(format!("concat\t{}\t{}", escape(left), escape(right)));
            }
        }

        let mut input = format!("{}\n", cases.len());
        let mut expected = String::new();
        for case in &cases {
            input.push_str(case);
            input.push('\n');

            let fields: Vec<&str> = case.split('\t').collect();
            match fields[0] {
                "flatten" => {
                    let units = decode_escape(fields[1]);
                    let rope = Rope::from_units(&units).unwrap();
                    expected.push_str(&format!("ok\t{}\n", hex(&flatten(&rope))));
                }
                "get" => {
                    let units = decode_escape(fields[1]);
                    let position: usize = fields[2].parse().unwrap();
                    let rope = Rope::from_units(&units).unwrap();
                    match rope.get(position) {
                        Some(unit) => expected.push_str(&format!("ok\t{}\n", hex(&[unit]))),
                        None => expected.push_str("u\n"),
                    }
                }
                "slice" => {
                    let units = decode_escape(fields[1]);
                    let start: usize = fields[2].parse().unwrap();
                    let end: usize = fields[3].parse().unwrap();
                    let rope = Rope::from_units(&units).unwrap();
                    let sliced = rope.slice(start, end).unwrap();
                    expected.push_str(&format!("ok\t{}\n", hex(&flatten(&sliced))));
                }
                "concat" => {
                    let left = Rope::from_units(&decode_escape(fields[1])).unwrap();
                    let right = Rope::from_units(&decode_escape(fields[2])).unwrap();
                    let joined = left.try_concat(&right).unwrap();
                    expected.push_str(&format!("ok\t{}\n", hex(&flatten(&joined))));
                }
                _ => unreachable!(),
            }
        }

        let actual = run_native(SCRIPT, &input);
        assert_eq!(actual.lines().count(), cases.len());
        for (index, (line, expected)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(line, expected, "case {index}: {}", cases[index]);
        }
    }

    fn decode_escape(value: &str) -> Vec<u16> {
        let mut units = Vec::with_capacity(value.len() / 6);
        let mut index = 0;
        while index < value.len() {
            assert_eq!(&value[index..index + 2], "\\u");
            let unit = u16::from_str_radix(&value[index + 2..index + 6], 16).unwrap();
            units.push(unit);
            index += 6;
        }
        units
    }

    #[test]
    #[ignore = "benchmark; run explicitly with --ignored"]
    fn benchmark_moderate_appends() {
        const APPENDS: usize = 100_000;
        let unit = Rope::from_text("x").unwrap();
        let mut rope = Rope::empty();
        let start = Instant::now();
        for _ in 0..APPENDS {
            rope = rope.try_concat(&unit).unwrap();
        }
        let elapsed = start.elapsed();
        assert_eq!(rope.len(), APPENDS);
        assert_avl(&rope);
        let flattened = rope.flatten(rope.len()).unwrap();
        assert_eq!(flattened.len(), APPENDS);
        assert!(flattened.iter().all(|&unit| unit == b'x' as u16));
        eprintln!(
            "rope benchmark: {APPENDS} appends in {elapsed:?} ({:?} per append)",
            elapsed / APPENDS as u32
        );

        let repeated = Rope::from_units(&vec![b'a' as u16; 1 << 20]).unwrap();
        let repeated_start = Instant::now();
        let _clone = repeated.clone();
        let clone_elapsed = repeated_start.elapsed();
        eprintln!("rope benchmark: 2^20-unit clone in {clone_elapsed:?}");
        assert_eq!(_clone.len(), 1 << 20);
    }

    #[test]
    fn shared_rope_slice_returns_a_small_flat_leaf() {
        // The length is derived from a shared rope so this test never
        // allocates a string near the real limit.
        let mut rope = Rope::from_text("a").unwrap();
        for _ in 0..30 {
            rope = rope.try_concat(&rope).unwrap();
        }
        assert_eq!(rope.len(), 1 << 30);
        assert_eq!(
            rope.slice(0, 10).unwrap().flatten(10),
            Ok(vec![b'a' as u16; 10])
        );
    }
}
