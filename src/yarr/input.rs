// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file.

//! The subject a search reads: one UTF-16 slice, or the leaves of a rope read
//! in place.
//!
//! A segmented subject copies no code units. A match, a surrogate pair or a
//! look-behind may cross any number of leaves, because every read goes through
//! the absolute position.

use std::cell::Cell;
use std::ops::Index;

/// The most code units a segmented subject may have.
pub const MAX_SEGMENTED_LENGTH: usize = 1 << 24;
/// The most leaves a segmented subject may have.
pub const MAX_SEGMENTS: usize = 1 << 19;

/// A rope's leaves with their positions.
pub struct Segments<'a> {
    starts: Vec<usize>,
    parts: Vec<&'a [u16]>,
    length: usize,
    /// The leaf of the previous read. Matching reads neighbouring positions.
    recent: Cell<usize>,
}

impl<'a> Segments<'a> {
    /// `None` when the leaves exceed [`MAX_SEGMENTED_LENGTH`] units or
    /// [`MAX_SEGMENTS`] leaves.
    pub fn new(leaves: impl Iterator<Item = &'a [u16]>) -> Option<Self> {
        let mut starts = Vec::new();
        let mut parts = Vec::new();
        let mut length = 0usize;
        for leaf in leaves.filter(|leaf| !leaf.is_empty()) {
            starts.push(length);
            parts.push(leaf);
            length = length.checked_add(leaf.len())?;
            if length > MAX_SEGMENTED_LENGTH || parts.len() > MAX_SEGMENTS {
                return None;
            }
        }
        Some(Self {
            starts,
            parts,
            length,
            recent: Cell::new(0),
        })
    }

    /// The index of the leaf holding `position`, which is below `length`.
    fn part_of(&self, position: usize) -> usize {
        let recent = self.recent.get();
        if position.wrapping_sub(self.starts[recent]) < self.parts[recent].len() {
            return recent;
        }
        let part = self.starts.partition_point(|&start| start <= position) - 1;
        self.recent.set(part);
        part
    }
}

/// A borrowed search subject.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    Flat(&'a [u16]),
    Segmented(&'a Segments<'a>),
}

impl<'a> Input<'a> {
    #[must_use]
    pub fn len(self) -> usize {
        match self {
            Self::Flat(units) => units.len(),
            Self::Segmented(segments) => segments.length,
        }
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    #[inline]
    #[must_use]
    pub fn get(self, position: usize) -> Option<&'a u16> {
        match self {
            Self::Flat(units) => units.get(position),
            Self::Segmented(segments) => {
                if position >= segments.length {
                    return None;
                }
                let part = segments.part_of(position);
                segments.parts[part].get(position - segments.starts[part])
            }
        }
    }

    /// The first position in `from..to` whose unit satisfies `wanted`. `to`
    /// must not exceed the length.
    pub(super) fn find(
        self,
        from: usize,
        to: usize,
        wanted: impl Fn(u16) -> bool,
    ) -> Option<usize> {
        match self {
            Self::Flat(units) => units[from..to]
                .iter()
                .position(|&unit| wanted(unit))
                .map(|offset| from + offset),
            Self::Segmented(segments) => {
                let mut position = from;
                while position < to {
                    let part = segments.part_of(position);
                    let start = segments.starts[part];
                    let leaf = segments.parts[part];
                    let end = leaf.len().min(to - start);
                    if let Some(offset) = leaf[position - start..end]
                        .iter()
                        .position(|&unit| wanted(unit))
                    {
                        return Some(position + offset);
                    }
                    position = start + end;
                }
                None
            }
        }
    }
}

impl Index<usize> for Input<'_> {
    type Output = u16;

    #[inline]
    fn index(&self, position: usize) -> &u16 {
        self.get(position).expect("position within the subject")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmented_reads_and_searches_match_the_flat_subject() {
        let flat: Vec<u16> = (0..200).collect();
        let leaves = [
            &flat[..1],
            &flat[1..1],
            &flat[1..70],
            &flat[70..71],
            &flat[71..],
        ];
        let segments = Segments::new(leaves.into_iter()).unwrap();
        let input = Input::Segmented(&segments);
        assert_eq!(input.len(), flat.len());
        for position in (0..200).chain((0..200).rev()).chain([0, 199, 70, 1]) {
            assert_eq!(input[position], flat[position]);
        }
        assert_eq!(input.get(200), None);
        for from in [0, 1, 69, 70, 71, 199, 200] {
            for wanted in [0u16, 70, 150, 199, 300] {
                for to in [from, 71, 200] {
                    let to = to.max(from);
                    assert_eq!(
                        input.find(from, to, |unit| unit == wanted),
                        Input::Flat(&flat).find(from, to, |unit| unit == wanted),
                        "{from}..{to} {wanted}"
                    );
                }
            }
        }
    }
}
