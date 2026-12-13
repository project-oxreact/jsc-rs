// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITEffect.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

use super::HeapRange;

/// What a host function reads, writes and defines (`DOMJIT::Effect`).
///
/// The default claims everything, which is the conservative answer for a
/// function nobody described.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Effect {
    pub reads: HeapRange,
    pub writes: HeapRange,
    pub def: HeapRange,
}

impl Default for Effect {
    fn default() -> Self {
        Self {
            reads: HeapRange::top(),
            writes: HeapRange::top(),
            def: HeapRange::top(),
        }
    }
}

impl Effect {
    /// Writes `write_range` and reads nothing.
    #[must_use]
    pub const fn for_write(write_range: HeapRange) -> Self {
        Self {
            reads: HeapRange::none(),
            writes: write_range,
            def: HeapRange::top(),
        }
    }

    /// Reads `read_range` and writes nothing.
    #[must_use]
    pub const fn for_read(read_range: HeapRange) -> Self {
        Self {
            reads: read_range,
            writes: HeapRange::none(),
            def: HeapRange::top(),
        }
    }

    #[must_use]
    pub const fn for_read_write(read_range: HeapRange, write_range: HeapRange) -> Self {
        Self {
            reads: read_range,
            writes: write_range,
            def: HeapRange::top(),
        }
    }

    /// No reads, no writes and a result that depends on nothing.
    #[must_use]
    pub const fn for_pure() -> Self {
        Self {
            reads: HeapRange::none(),
            writes: HeapRange::none(),
            def: HeapRange::none(),
        }
    }

    /// The result is a function of `def`, which is also all that is read.
    #[must_use]
    pub const fn for_def(def: HeapRange) -> Self {
        Self {
            reads: def,
            writes: HeapRange::none(),
            def,
        }
    }

    #[must_use]
    pub const fn for_def_read_write(
        def: HeapRange,
        read_range: HeapRange,
        write_range: HeapRange,
    ) -> Self {
        Self {
            reads: read_range,
            writes: write_range,
            def,
        }
    }

    /// Whether a call must be kept: it writes something.
    #[must_use]
    pub const fn must_generate(&self) -> bool {
        !self.writes.is_empty()
    }

    /// Whether the function claims the whole heap in either direction, which
    /// means nothing is known about it.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        self.reads.is_top() || self.writes.is_top()
    }

    /// Whether two calls cannot be swapped: one writes what the other reads
    /// or writes.
    #[must_use]
    pub const fn interferes_with(&self, other: &Self) -> bool {
        self.writes.overlaps(other.reads)
            || self.writes.overlaps(other.writes)
            || other.writes.overlaps(self.reads)
    }
}
