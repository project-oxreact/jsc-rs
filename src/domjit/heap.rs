// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/{DOMJITHeapRange.h,DOMJITHeapRange.cpp,
//     DOMJITAbstractHeap.h,DOMJITAbstractHeap.cpp}, Source/WTF/wtf/MathExtras.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! Abstract heap ranges and the tree that assigns them.

use std::fmt;

/// Half-open span `[begin, end)` of abstract-heap numbers (`DOMJIT::HeapRange`).
///
/// An empty range (`begin == end`) names no heap. [`HeapRange::none`] is the
/// canonical empty range and the default.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct HeapRange {
    begin: u16,
    end: u16,
}

/// A range whose end precedes its beginning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RangeError {
    pub begin: u16,
    pub end: u16,
}

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "heap range ends ({}) before it begins ({})",
            self.end, self.begin
        )
    }
}

impl std::error::Error for RangeError {}

impl Default for HeapRange {
    fn default() -> Self {
        Self::none()
    }
}

impl HeapRange {
    /// The empty range: `UINT16_MAX` at both ends.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            begin: u16::MAX,
            end: u16::MAX,
        }
    }

    /// Everything: `[0, UINT16_MAX)`.
    #[must_use]
    pub const fn top() -> Self {
        Self {
            begin: 0,
            end: u16::MAX,
        }
    }

    /// A range from `begin` up to but not including `end`.
    ///
    /// # Errors
    /// `end < begin` is the invariant the original asserts.
    pub const fn new(begin: u16, end: u16) -> Result<Self, RangeError> {
        if begin > end {
            return Err(RangeError { begin, end });
        }
        Ok(Self { begin, end })
    }

    /// The value of the packed representation, `begin` in the low half.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.begin as u32 | (self.end as u32) << 16
    }

    /// Rebuild a range from [`HeapRange::raw`].
    #[must_use]
    pub const fn from_raw(value: u32) -> Self {
        Self {
            begin: value as u16,
            end: (value >> 16) as u16,
        }
    }

    #[must_use]
    pub const fn begin(self) -> u16 {
        self.begin
    }

    #[must_use]
    pub const fn end(self) -> u16 {
        self.end
    }

    /// Whether the range names no heap (`!range` in the original).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.begin == self.end
    }

    /// Whether this is everything ([`HeapRange::top`]).
    #[must_use]
    pub const fn is_top(self) -> bool {
        self.begin == 0 && self.end == u16::MAX
    }

    /// Contained in `other` and not equal to it. Empty ranges are never
    /// subtypes.
    #[must_use]
    pub const fn is_strict_subtype_of(self, other: Self) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        if self.begin == other.begin && self.end == other.end {
            return false;
        }
        other.begin <= self.begin && self.end <= other.end
    }

    /// Equal to or contained in `other`.
    #[must_use]
    pub const fn is_subtype_of(self, other: Self) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        if self.begin == other.begin && self.end == other.end {
            return true;
        }
        self.is_strict_subtype_of(other)
    }

    /// Whether the ranges share a heap. Empty ranges interfere with nothing.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        self.end > other.begin && other.end > self.begin
    }
}

impl fmt::Display for HeapRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}-{:#x}", self.begin, self.end)
    }
}

/// A node of an [`AbstractHeapTree`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct HeapId(u32);

/// Why a heap tree could not be built or numbered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeapTreeError {
    /// The node is not part of this tree.
    UnknownHeap,
    /// More heaps than fit below `UINT16_MAX`.
    TooManyHeaps,
    /// A tree deeper than [`AbstractHeapTree::MAX_DEPTH`].
    TooDeep,
    /// [`AbstractHeapTree::compute`] only starts from a root.
    NotARoot,
}

impl fmt::Display for HeapTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownHeap => "heap is not in this tree",
            Self::TooManyHeaps => "abstract heaps exceed the 16-bit range",
            Self::TooDeep => "abstract heap tree is too deep",
            Self::NotARoot => "numbering starts at a root heap",
        })
    }
}

impl std::error::Error for HeapTreeError {}

struct Node {
    name: String,
    parent: Option<HeapId>,
    children: Vec<HeapId>,
    range: Option<HeapRange>,
}

/// The abstract heaps of one embedder (`DOMJIT::AbstractHeap`), as an arena.
///
/// Add roots and children, then [`AbstractHeapTree::compute`] each root. A
/// leaf takes one number and a parent spans its children, so a child's range
/// is a strict subtype of its parent's.
#[derive(Default)]
pub struct AbstractHeapTree {
    nodes: Vec<Node>,
}

impl AbstractHeapTree {
    /// Deepest nesting `compute` follows.
    pub const MAX_DEPTH: usize = 64;

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A heap with no parent.
    pub fn add_root(&mut self, name: &str) -> Result<HeapId, HeapTreeError> {
        if self.nodes.len() >= usize::from(u16::MAX) {
            return Err(HeapTreeError::TooManyHeaps);
        }
        self.nodes.push(Node {
            name: name.to_owned(),
            parent: None,
            children: Vec::new(),
            range: None,
        });
        Ok(HeapId((self.nodes.len() - 1) as u32))
    }

    #[cfg(test)]
    pub(super) fn add_root_for_tests(mut self) -> HeapId {
        // An id from a larger tree, which this tree does not have.
        for _ in 0..100 {
            self.add_root("x").unwrap();
        }
        HeapId(99)
    }

    /// A heap below `parent`. Children keep the order they are added in.
    pub fn add_child(&mut self, parent: HeapId, name: &str) -> Result<HeapId, HeapTreeError> {
        self.node(parent)?;
        let child = self.add_root(name)?;
        self.nodes[child.0 as usize].parent = Some(parent);
        self.nodes[parent.0 as usize].children.push(child);
        // The ranges below `parent` are stale until it is computed again.
        self.invalidate(parent);
        Ok(child)
    }

    fn node(&self, id: HeapId) -> Result<&Node, HeapTreeError> {
        self.nodes
            .get(id.0 as usize)
            .ok_or(HeapTreeError::UnknownHeap)
    }

    fn invalidate(&mut self, mut id: HeapId) {
        loop {
            self.nodes[id.0 as usize].range = None;
            match self.nodes[id.0 as usize].parent {
                Some(parent) => id = parent,
                None => break,
            }
        }
    }

    /// Whether `id` has no parent.
    pub fn is_root(&self, id: HeapId) -> Result<bool, HeapTreeError> {
        Ok(self.node(id)?.parent.is_none())
    }

    /// Whether `id` has been numbered.
    pub fn is_computed(&self, id: HeapId) -> Result<bool, HeapTreeError> {
        Ok(self.node(id)?.range.is_some())
    }

    /// The range of a numbered heap.
    pub fn range(&self, id: HeapId) -> Result<Option<HeapRange>, HeapTreeError> {
        Ok(self.node(id)?.range)
    }

    /// Number the subtree of root `id` from `begin`, as `AbstractHeap::compute`.
    /// Returns the range of the root.
    pub fn compute(&mut self, id: HeapId, begin: u16) -> Result<HeapRange, HeapTreeError> {
        if !self.is_root(id)? {
            return Err(HeapTreeError::NotARoot);
        }
        let (range, _) = self.compute_at(id, u32::from(begin), 0)?;
        Ok(range)
    }

    fn compute_at(
        &mut self,
        id: HeapId,
        begin: u32,
        depth: usize,
    ) -> Result<(HeapRange, u32), HeapTreeError> {
        if depth > Self::MAX_DEPTH {
            return Err(HeapTreeError::TooDeep);
        }
        let limit = u32::from(u16::MAX);
        let children = self.nodes[id.0 as usize].children.clone();
        let mut current = begin;
        let end = if children.is_empty() {
            // A leaf takes one number.
            current + 1
        } else {
            for child in children {
                let (_, end) = self.compute_at(child, current, depth + 1)?;
                current = end;
            }
            current
        };
        // `UINT16_MAX` is the empty range's marker, so the last number is below it.
        if begin >= limit || end > limit {
            return Err(HeapTreeError::TooManyHeaps);
        }
        let range =
            HeapRange::new(begin as u16, end as u16).map_err(|_| HeapTreeError::TooManyHeaps)?;
        self.nodes[id.0 as usize].range = Some(range);
        Ok((range, end))
    }

    /// `name<range>` and the ancestors, `AbstractHeap::dump`.
    pub fn dump(&self, id: HeapId) -> Result<String, HeapTreeError> {
        let mut text = self.shallow_dump(id)?;
        if let Some(parent) = self.node(id)?.parent {
            text.push_str("->");
            text.push_str(&self.dump(parent)?);
        }
        Ok(text)
    }

    /// `name<range>`, `AbstractHeap::shallowDump`.
    pub fn shallow_dump(&self, id: HeapId) -> Result<String, HeapTreeError> {
        let node = self.node(id)?;
        let range = node
            .range
            .map_or_else(|| "none".to_owned(), |r| r.to_string());
        Ok(format!("{}<{range}>", node.name))
    }

    /// The subtree, one heap per line, four spaces per level.
    pub fn deep_dump(&self, id: HeapId) -> Result<String, HeapTreeError> {
        let mut out = String::new();
        self.deep_dump_into(id, 0, &mut out)?;
        Ok(out)
    }

    fn deep_dump_into(
        &self,
        id: HeapId,
        indent: usize,
        out: &mut String,
    ) -> Result<(), HeapTreeError> {
        if indent > Self::MAX_DEPTH {
            return Err(HeapTreeError::TooDeep);
        }
        let node = self.node(id)?;
        out.push_str(&"    ".repeat(indent));
        out.push_str(&self.shallow_dump(id)?);
        if node.children.is_empty() {
            out.push('\n');
            return Ok(());
        }
        out.push_str(":\n");
        for &child in &node.children {
            self.deep_dump_into(child, indent + 1, out)?;
        }
        Ok(())
    }
}
