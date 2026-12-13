// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp
//   Source/JavaScriptCore/bytecode/ArrayProfile.h
//   Source/JavaScriptCore/jit/JITInlineCacheGenerator.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Typed array memory specialization of Baseline `op_get_by_val` and `op_put_by_val` sites.
//!
//! Each site that has met a typed array keeps a [`TypedSiteCache`]: the view kinds it has
//! answered (element type, shared or not, fixed or resizable buffer), whether its guard holds
//! now, and counters. The guards themselves are checked by the access on every execution (see
//! `interpreter::object::typed::baseline`), so a detach, a shrink or a grow is seen on the access
//! after it, and the cache only has to say what happened: a [`Recorded::invalidated`] when a site
//! that was answering stops being able to, and a site that has met more kinds than
//! [`MAX_KINDS`] goes megamorphic and stops specializing, as a polymorphic inline cache does.
//!
//! A miss is never an error: the interpreter runs the same instruction and answers it, so a
//! program's output, exceptions and instruction count do not depend on what this module did.

use crate::interpreter::typed_access::{Typed, TypedMiss, ViewKind};

/// The view kinds one site answers before it gives up.
pub(super) const MAX_KINDS: usize = 4;

/// What one execution of a typed site did to its cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Recorded {
    /// The access was answered.
    pub hit: bool,
    /// The site was answering and its guard no longer holds, or it gave up specializing.
    pub invalidated: bool,
    /// The site met more kinds than it holds and will not be tried again.
    pub went_megamorphic: bool,
}

#[derive(Debug, Default)]
pub(super) struct TypedSiteCache {
    kinds: Vec<ViewKind>,
    megamorphic: bool,
    answering: bool,
    last_miss: Option<TypedMiss>,
}

impl TypedSiteCache {
    /// Whether the site has stopped specializing.
    pub(super) const fn is_megamorphic(&self) -> bool {
        self.megamorphic
    }

    /// The view kinds the site answers.
    #[cfg(test)]
    pub(super) fn kinds(&self) -> &[ViewKind] {
        &self.kinds
    }

    /// Why the site last missed.
    #[cfg(test)]
    pub(super) const fn last_miss(&self) -> Option<TypedMiss> {
        self.last_miss
    }

    /// Records the answer to one execution.
    pub(super) fn record<T>(&mut self, answer: &Typed<T>) -> Recorded {
        match answer {
            Typed::Hit(_, kind) => {
                self.answering = true;
                if self.kinds.contains(kind) {
                    return Recorded {
                        hit: true,
                        ..Recorded::default()
                    };
                }
                if self.kinds.len() < MAX_KINDS {
                    self.kinds.push(*kind);
                    return Recorded {
                        hit: true,
                        ..Recorded::default()
                    };
                }
                // One more kind than the site holds. This access was answered, and the site
                // drops the guards it recorded for good.
                self.kinds.clear();
                self.megamorphic = true;
                Recorded {
                    hit: true,
                    invalidated: true,
                    went_megamorphic: true,
                }
            }
            Typed::Miss(reason) => {
                self.last_miss = Some(*reason);
                Recorded {
                    invalidated: std::mem::take(&mut self.answering),
                    ..Recorded::default()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffers::ElementType;

    fn kind(element: ElementType) -> ViewKind {
        ViewKind {
            element,
            shared: false,
            resizable: false,
        }
    }

    fn hit(element: ElementType) -> Typed<()> {
        Typed::Hit((), kind(element))
    }

    #[test]
    fn a_site_that_stops_answering_is_invalidated_once_per_transition() {
        let mut cache = TypedSiteCache::default();
        // A miss before any hit invalidates nothing.
        let first = cache.record(&Typed::<()>::Miss(TypedMiss::Key));
        assert!(!first.hit && !first.invalidated);
        assert!(cache.record(&hit(ElementType::Uint8)).hit);
        assert!(cache.record(&hit(ElementType::Uint8)).hit);
        let detached = cache.record(&Typed::<()>::Miss(TypedMiss::Detached));
        assert!(!detached.hit && detached.invalidated);
        assert_eq!(cache.last_miss(), Some(TypedMiss::Detached));
        // Further misses are not new invalidations, and a hit arms the site again.
        assert!(
            !cache
                .record(&Typed::<()>::Miss(TypedMiss::OutOfBounds))
                .invalidated
        );
        assert!(cache.record(&hit(ElementType::Uint8)).hit);
        assert!(
            cache
                .record(&Typed::<()>::Miss(TypedMiss::NotView))
                .invalidated
        );
        assert_eq!(cache.kinds(), [kind(ElementType::Uint8)]);
        assert!(!cache.is_megamorphic());
    }

    #[test]
    fn a_site_holds_four_kinds_and_the_fifth_makes_it_megamorphic() {
        let mut cache = TypedSiteCache::default();
        for element in [
            ElementType::Int8,
            ElementType::Uint8,
            ElementType::Int16,
            ElementType::Float64,
        ] {
            let recorded = cache.record(&hit(element));
            assert!(recorded.hit && !recorded.invalidated);
        }
        assert_eq!(cache.kinds().len(), MAX_KINDS);
        // A kind it holds does not count against it, whatever the order.
        assert!(!cache.record(&hit(ElementType::Int8)).invalidated);
        let fifth = cache.record(&hit(ElementType::Float32));
        assert!(fifth.hit && fifth.invalidated && fifth.went_megamorphic);
        assert!(cache.is_megamorphic());
        assert!(cache.kinds().is_empty());
        // Shared and resizable buffers are kinds of their own.
        let mut other = TypedSiteCache::default();
        other.record(&hit(ElementType::Int32));
        other.record(&Typed::Hit(
            (),
            ViewKind {
                shared: true,
                ..kind(ElementType::Int32)
            },
        ));
        assert_eq!(other.kinds().len(), 2);
    }
}
