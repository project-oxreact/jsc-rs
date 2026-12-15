// The original Rust portions of this file are available under the BSD 3-Clause
// license in the repository's LICENSE file. The cache-decision model below is
// adapted from WebKit; the complete notices and license terms that apply to
// those portions are reproduced below, and the BSD 3-Clause license does not
// override them for adapted portions.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The older StructureStubInfo split is absent at this revision; its stub-info
// and case-dispatch role is represented by PropertyInlineCache.h and
// InlineCacheHandler.h in the pinned sources.
//
// Complete notices for the adapted paths:
//
//   Source/JavaScriptCore/bytecode/PropertyInlineCache.h
//     Copyright (C) 2008-2026 Apple Inc. All rights reserved.
//     access kinds, cache types, polymorphic case lists, megamorphic state and
//     the reset-to-slow-path invalidation model
//   Source/JavaScriptCore/bytecode/PropertyInlineCache.cpp
//     Copyright (C) 2008-2024 Apple Inc. All rights reserved.
//     reset and invalidation policy, summary classification
//   Source/JavaScriptCore/bytecode/InlineCacheHandler.h
//     Copyright (C) 2014-2022, 2026 Apple Inc. All rights reserved.
//     CacheType and the handler/case dispatch roles
//   Source/JavaScriptCore/bytecode/PropertyInlineCacheSummary.h
//     Copyright (C) 2018 Apple Inc. All rights reserved.
//     simple, megamorphic and slow-path summary categories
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

//! Side-effect-free property inline-cache decisions over shape snapshots.
//!
//! JavaScriptCore's property inline caches compare the receiver's structure
//! against a recorded structure and, for inherited properties, compare the
//! prototype chain against recorded structures and watchpoints. This module
//! implements the safe decision part of that model and deliberately stops
//! before any generated code, native hook or value load.
//!
//! A [`PropertyInlineCache`] records one property key and one [`AccessKind`].
//! A decision is made from a [`ChainSnapshot`], which contains the receiver's
//! [`ShapeGuard`] and the complete prototype chain as [`PrototypeGuard`]s.
//! Each guard stores a [`ShapeId`] and its [`LayoutToken`], so a snapshot is
//! accepted only when the graph still reports the same token for every
//! shape and the recorded prototype identities still link the chain.
//!
//! The cache learns two kinds of fast outcomes: a data property at a known
//! holder and offset, and a guarded absence (a negative lookup). The caller
//! remains responsible for loading or storing the value at the returned
//! offset. Accessors, read-only stores, stores that change the receiver's
//! shape and megamorphic sites are reported as [`SlowReason`] values and are
//! never installed as cases, so deciding an access can never invoke user
//! code or perform a property mutation.
//!
//! Snapshot construction is a caller contract: the receiver's shape and each
//! prototype's shape must be the shapes currently associated with those
//! objects. The cache validates tokens, prototype links and complete chains,
//! but [`ShapeGraph`] does not map a [`PrototypeId`] back to a shape, so it
//! cannot prove that a supplied prototype shape belongs to the named
//! prototype object.
//!
//! The graph models ordinary named properties. Proxies, interceptors and
//! exotic index handling are outside this decision layer and must use the
//! caller's slow path.

use crate::property::PropertyKey;
use crate::shapes::{
    Attributes, GraphId, LayoutToken, PropertyOffset, PrototypeId, ShapeGraph, ShapeId,
};
use std::sync::Arc;

/// The number of polymorphic cases a cache records by default.
pub const DEFAULT_POLYMORPHIC_CAPACITY: usize = 4;

/// The operation a cache is deciding.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AccessKind {
    /// A property read (`GetById`).
    Get,
    /// A property presence check for the `in` operator (`InById`).
    In,
    /// A property write (`PutById`).
    Put,
}

/// A receiver or prototype shape together with the layout token observed for
/// it. A guard is valid only while the same graph still reports both values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ShapeGuard {
    graph: GraphId,
    shape: ShapeId,
    token: LayoutToken,
}

impl ShapeGuard {
    /// Creates a guard from an already captured graph, shape and token.
    pub const fn new(graph: GraphId, shape: ShapeId, token: LayoutToken) -> Self {
        Self {
            graph,
            shape,
            token,
        }
    }

    /// Captures the current guard for `shape`, or `None` if the graph does
    /// not know it.
    pub fn snapshot(graph: &ShapeGraph, shape: ShapeId) -> Option<Self> {
        graph
            .token(shape)
            .ok()
            .map(|token| Self::new(graph.id(), shape, token))
    }

    /// Returns the identity of the graph that captured this guard.
    pub const fn graph(self) -> GraphId {
        self.graph
    }

    /// Returns the guarded shape.
    pub const fn shape(self) -> ShapeId {
        self.shape
    }

    /// Returns the guarded layout token.
    pub const fn token(self) -> LayoutToken {
        self.token
    }

    /// Whether `graph` is the same graph and still reports this guard's shape
    /// and token.
    pub fn is_valid(self, graph: &ShapeGraph) -> bool {
        self.graph == graph.id() && graph.token(self.shape) == Ok(self.token)
    }
}

/// One prototype-chain level: the prototype object's identity and its shape
/// guard.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PrototypeGuard {
    prototype: PrototypeId,
    guard: ShapeGuard,
}

impl PrototypeGuard {
    /// Creates a prototype guard from a prototype identity and shape guard.
    pub const fn new(prototype: PrototypeId, guard: ShapeGuard) -> Self {
        Self { prototype, guard }
    }

    /// Captures the current guard for a prototype object, or `None` if the
    /// graph does not know its shape.
    pub fn snapshot(graph: &ShapeGraph, prototype: PrototypeId, shape: ShapeId) -> Option<Self> {
        ShapeGuard::snapshot(graph, shape).map(|guard| Self::new(prototype, guard))
    }

    /// Returns the prototype object's identity.
    pub const fn prototype(self) -> PrototypeId {
        self.prototype
    }

    /// Returns the prototype object's shape guard.
    pub const fn guard(self) -> ShapeGuard {
        self.guard
    }

    /// Whether the graph still reports this prototype's shape and token.
    pub fn is_valid(self, graph: &ShapeGraph) -> bool {
        self.guard.is_valid(graph)
    }
}

/// The receiver and complete prototype chain observed for one lookup.
///
/// The prototypes are ordered from the receiver's immediate prototype to the
/// object whose own prototype is `null`. An empty slice is complete only when
/// the receiver itself has a `null` prototype.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChainSnapshot<'a> {
    /// The receiver's shape guard.
    pub receiver: ShapeGuard,
    /// The prototype chain, nearest prototype first.
    pub prototypes: &'a [PrototypeGuard],
}

impl<'a> ChainSnapshot<'a> {
    /// Creates a chain snapshot from a receiver guard and prototype guards.
    pub fn new(receiver: ShapeGuard, prototypes: &'a [PrototypeGuard]) -> Self {
        Self {
            receiver,
            prototypes,
        }
    }

    /// Whether every guard is still current and the guards still describe a
    /// complete prototype chain ending in a `null` prototype.
    pub fn is_valid(&self, graph: &ShapeGraph) -> bool {
        chain_is_consistent(graph, self.receiver, self.prototypes)
    }
}

/// The object that owns a resolved property.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Holder {
    /// The receiver owns the property.
    Receiver,
    /// The prototype at this zero-based chain index owns the property.
    Prototype {
        /// Zero-based index into the prototype slice.
        index: usize,
    },
}

/// Why an access must use the slow path.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SlowReason {
    /// The property is an accessor, so a getter or setter call is required.
    Accessor,
    /// A data property is not writable, so the store cannot replace it.
    ReadOnly,
    /// A write found inherited data and would create an own property.
    StoreOnPrototype,
    /// A write found no property and would add an own property.
    StoreNewProperty,
    /// The cache reached its polymorphic capacity.
    Megamorphic,
    /// The supplied snapshot is stale or does not describe a complete chain.
    StaleSnapshot,
}

/// A cache decision. No variant loads or stores a value.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Decision {
    /// Resolve at `holder` without a call; read or write the slot at `offset`.
    /// For [`AccessKind::In`], the offset is informational because presence is
    /// the result.
    Hit {
        /// The object that owns the resolved property.
        holder: Holder,
        /// The property offset within the holder's layout.
        offset: PropertyOffset,
    },
    /// The guarded chain was scanned and does not contain the property.
    Absent,
    /// The access needs the runtime's slow path for this reason.
    Slow(SlowReason),
}

/// The read-only result of validating one recorded cache site.
///
/// This is the interface a Baseline or DFG owner can use before publishing a
/// guarded fast path. [`PropertyInlineCache::guard`] never learns, drops or
/// replaces a case, so a speculative check cannot change what the interpreter
/// later sees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardResult {
    /// A matching case is still valid.
    Hit {
        /// The object that owns the resolved property.
        holder: Holder,
        /// The property offset within the holder's layout.
        offset: PropertyOffset,
    },
    /// A matching guarded absence is still valid.
    Absent,
    /// A recorded case no longer matches, or the supplied chain is stale or
    /// incomplete.
    Stale,
    /// The site exhausted its polymorphic cases and must use the slow path.
    Megamorphic,
    /// No case matches and the site has not become megamorphic.
    Unlearned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CachedOutcome {
    Hit {
        holder: Holder,
        offset: PropertyOffset,
    },
    Absent,
}

impl CachedOutcome {
    const fn decision(self) -> Decision {
        match self {
            Self::Hit { holder, offset } => Decision::Hit { holder, offset },
            Self::Absent => Decision::Absent,
        }
    }

    const fn guard_result(self) -> GuardResult {
        match self {
            Self::Hit { holder, offset } => GuardResult::Hit { holder, offset },
            Self::Absent => GuardResult::Absent,
        }
    }
}

/// One revalidated own-data receiver slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MonoReceiverHit {
    pub(crate) guard: ShapeGuard,
    pub(crate) offset: PropertyOffset,
}

#[derive(Clone, Debug)]
struct AccessCase {
    receiver: ShapeGuard,
    prototypes: Vec<PrototypeGuard>,
    outcome: CachedOutcome,
    /// Own data shadows every prototype, including a proxy in the chain. Such
    /// a case validates only the receiver shape and stores no chain guards.
    receiver_only: bool,
}

impl AccessCase {
    fn matches(&self, chain: &ChainSnapshot<'_>) -> bool {
        self.receiver == chain.receiver && self.prototypes.as_slice() == chain.prototypes
    }

    fn is_fresh(&self, graph: &ShapeGraph) -> bool {
        if self.receiver_only {
            return self.receiver.is_valid(graph);
        }
        chain_is_consistent(graph, self.receiver, &self.prototypes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Classified {
    Cacheable(CachedOutcome),
    Slow(SlowReason),
}

/// A single-site property inline cache that only makes decisions.
///
/// The cache stores at most [`PropertyInlineCache::capacity`] guarded cases.
/// A miss first asks the graph for the current lookup result, then either
/// installs a case or declines to cache the access. Once capacity is
/// exhausted the site becomes megamorphic and returns
/// [`SlowReason::Megamorphic`] until [`PropertyInlineCache::invalidate`]
/// resets it.
#[derive(Clone, Debug)]
pub struct PropertyInlineCache {
    kind: AccessKind,
    /// Shared so that a caller can name the key while it updates the cache.
    key: Arc<PropertyKey>,
    capacity: usize,
    cases: Vec<AccessCase>,
    megamorphic: bool,
    invalidated: bool,
    /// Native or guarded own-slot hits served without a chain walk.
    fast_hits: u64,
}

impl PropertyInlineCache {
    /// Creates a cache with [`DEFAULT_POLYMORPHIC_CAPACITY`] cases.
    pub fn new(kind: AccessKind, key: impl Into<PropertyKey>) -> Self {
        Self::with_capacity(kind, key, DEFAULT_POLYMORPHIC_CAPACITY)
    }

    /// Creates a cache with a caller-chosen capacity. A capacity of zero is
    /// treated as one so that the first cacheable access can be learned.
    pub fn with_capacity(kind: AccessKind, key: impl Into<PropertyKey>, capacity: usize) -> Self {
        Self {
            kind,
            key: Arc::new(key.into()),
            capacity: capacity.max(1),
            cases: Vec::new(),
            megamorphic: false,
            invalidated: false,
            fast_hits: 0,
        }
    }

    /// Returns the operation this cache decides.
    pub const fn kind(&self) -> AccessKind {
        self.kind
    }

    /// Returns the cached property key.
    pub fn key(&self) -> &PropertyKey {
        &self.key
    }

    /// The key without a borrow of the cache or a copy of its units.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn shared_key(&self) -> Arc<PropertyKey> {
        Arc::clone(&self.key)
    }

    /// Returns the maximum number of recorded cases.
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the number of recorded cases.
    pub fn case_count(&self) -> usize {
        self.cases.len()
    }

    /// Returns whether the cache has reached its polymorphic capacity.
    pub const fn is_megamorphic(&self) -> bool {
        self.megamorphic
    }

    /// Drops every case and leaves the cache ready to learn again.
    ///
    /// This models a watchpoint firing: stale guards must not be reused, but
    /// a later decision may record fresh cases from current snapshots.
    pub fn invalidate(&mut self) {
        self.invalidated |= !self.cases.is_empty() || self.megamorphic;
        self.cases.clear();
        self.megamorphic = false;
    }

    /// Returns and clears whether this cache dropped a stale case, overflowed
    /// into megamorphic mode or was explicitly invalidated since the last
    /// check.
    pub fn take_invalidated(&mut self) -> bool {
        std::mem::take(&mut self.invalidated)
    }

    /// Returns the number of own-slot hits served without a chain walk.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn fast_hits(&self) -> u64 {
        self.fast_hits
    }

    /// Records one guarded own-slot hit.
    pub(crate) fn record_fast_hit(&mut self) {
        self.fast_hits = self.fast_hits.saturating_add(1);
    }

    /// Whether any non-invalidated recorded case answers via a prototype chain
    /// hit or guarded absence.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn has_prototype_or_absent_case(&self) -> bool {
        if self.megamorphic || self.invalidated {
            return false;
        }
        self.cases.iter().any(|case| {
            matches!(
                case.outcome,
                CachedOutcome::Hit {
                    holder: Holder::Prototype { .. },
                    ..
                } | CachedOutcome::Absent
            )
        })
    }

    /// Every recorded own-data receiver case, in learning order.
    ///
    /// A caller that already holds one receiver can revalidate each hit
    /// against that receiver's live shape and use the one that matches. The
    /// cases are bounded by the cache capacity and megamorphic or invalidated
    /// caches yield nothing.
    pub(crate) fn own_receiver_hits(&self) -> impl Iterator<Item = MonoReceiverHit> + '_ {
        self.cases.iter().filter_map(move |case| {
            if self.megamorphic || self.invalidated {
                return None;
            }
            match case.outcome {
                CachedOutcome::Hit {
                    holder: Holder::Receiver,
                    offset,
                } => Some(MonoReceiverHit {
                    guard: case.receiver,
                    offset,
                }),
                _ => None,
            }
        })
    }

    /// Decides the access described by `chain`.
    ///
    /// The decision is pure with respect to JavaScript values. It may learn,
    /// replace or drop cache cases, but it never invokes a getter/setter and
    /// never loads or stores a property value.
    pub fn decide(&mut self, graph: &ShapeGraph, chain: &ChainSnapshot<'_>) -> Decision {
        if let Some(outcome) = self.matching_receiver_only(graph, chain.receiver) {
            return outcome.decision();
        }
        if !chain_is_consistent(graph, chain.receiver, chain.prototypes) {
            return Decision::Slow(SlowReason::StaleSnapshot);
        }

        if let Some(outcome) = self.matching_outcome(chain) {
            return outcome.decision();
        }

        if self.megamorphic {
            return Decision::Slow(SlowReason::Megamorphic);
        }

        let before = self.cases.len();
        self.cases.retain(|case| case.is_fresh(graph));
        if self.cases.len() != before {
            self.invalidated = true;
        }

        match classify(self.kind, lookup(graph, &self.key, chain)) {
            Classified::Cacheable(outcome) => self.install(chain, outcome),
            Classified::Slow(reason) => Decision::Slow(reason),
        }
    }

    fn matching_outcome(&self, chain: &ChainSnapshot<'_>) -> Option<CachedOutcome> {
        self.cases
            .iter()
            .find(|case| !case.receiver_only && case.matches(chain))
            .map(|case| case.outcome)
    }

    fn matching_receiver_only(
        &self,
        graph: &ShapeGraph,
        receiver: ShapeGuard,
    ) -> Option<CachedOutcome> {
        self.cases
            .iter()
            .find(|case| {
                case.receiver_only && case.receiver == receiver && case.receiver.is_valid(graph)
            })
            .map(|case| case.outcome)
    }

    /// Validates `chain` against the recorded cases without changing them.
    ///
    /// A stale or incomplete snapshot reports [`GuardResult::Stale`]; a
    /// recorded case is returned only while its guards still match the graph.
    pub fn guard(&self, graph: &ShapeGraph, chain: &ChainSnapshot<'_>) -> GuardResult {
        if let Some(outcome) = self.matching_receiver_only(graph, chain.receiver) {
            return outcome.guard_result();
        }
        if !chain_is_consistent(graph, chain.receiver, chain.prototypes) {
            return GuardResult::Stale;
        }
        if let Some(outcome) = self.matching_outcome(chain) {
            return outcome.guard_result();
        }
        if self.megamorphic {
            GuardResult::Megamorphic
        } else {
            GuardResult::Unlearned
        }
    }

    /// Records an own data receiver case without walking its prototype chain.
    /// Own data shadows every prototype, including a proxy, so only the
    /// receiver shape guard is needed. When the bounded case list is full,
    /// this returns `None` so the caller can run the ordinary polymorphic
    /// decision and report megamorphic.
    pub(crate) fn record_own_receiver(
        &mut self,
        graph: &ShapeGraph,
        shape: ShapeId,
        offset: PropertyOffset,
    ) -> Option<Decision> {
        let receiver = ShapeGuard::snapshot(graph, shape)?;
        let before = self.cases.len();
        self.cases.retain(|case| case.is_fresh(graph));
        if self.cases.len() != before {
            self.invalidated = true;
        }
        let outcome = CachedOutcome::Hit {
            holder: Holder::Receiver,
            offset,
        };
        if self
            .cases
            .iter()
            .any(|case| !case.receiver_only && case.receiver == receiver && case.outcome == outcome)
        {
            return Some(Decision::Hit {
                holder: Holder::Receiver,
                offset,
            });
        }
        if !self.megamorphic
            && self.cases.len() < self.capacity
            && !self.cases.iter().any(|case| {
                case.receiver_only && case.receiver == receiver && case.outcome == outcome
            })
        {
            self.cases.push(AccessCase {
                receiver,
                prototypes: Vec::new(),
                outcome,
                receiver_only: true,
            });
        } else if self.megamorphic || self.cases.len() >= self.capacity {
            // The bounded case list is exhausted. Preserve the ordinary
            // polymorphic degradation and let the full decide path report it.
            return None;
        }
        Some(Decision::Hit {
            holder: Holder::Receiver,
            offset,
        })
    }

    fn install(&mut self, chain: &ChainSnapshot<'_>, outcome: CachedOutcome) -> Decision {
        if self.cases.len() >= self.capacity {
            self.cases.clear();
            self.megamorphic = true;
            self.invalidated = true;
            return Decision::Slow(SlowReason::Megamorphic);
        }

        self.cases.push(AccessCase {
            receiver: chain.receiver,
            prototypes: chain.prototypes.to_vec(),
            outcome,
            receiver_only: false,
        });
        outcome.decision()
    }
}

/// Validates that every guard matches the graph and that the guards describe
/// a complete prototype chain ending in a `null` prototype.
fn chain_is_consistent(
    graph: &ShapeGraph,
    receiver: ShapeGuard,
    prototypes: &[PrototypeGuard],
) -> bool {
    if !receiver.is_valid(graph) {
        return false;
    }

    let mut previous = receiver.shape;
    for prototype in prototypes {
        if !prototype.guard.is_valid(graph) {
            return false;
        }
        if graph.prototype(previous) != Ok(Some(prototype.prototype)) {
            return false;
        }
        previous = prototype.guard.shape;
    }

    graph.prototype(previous) == Ok(None)
}

/// Finds the first holder of `key` in receiver-then-prototype order.
fn lookup(
    graph: &ShapeGraph,
    key: &PropertyKey,
    chain: &ChainSnapshot<'_>,
) -> Option<(Holder, PropertyOffset, Attributes)> {
    if let Some((offset, attributes)) = graph.property(chain.receiver.shape, key) {
        return Some((Holder::Receiver, offset, attributes));
    }

    for (index, prototype) in chain.prototypes.iter().enumerate() {
        if let Some((offset, attributes)) = graph.property(prototype.guard.shape, key) {
            return Some((Holder::Prototype { index }, offset, attributes));
        }
    }

    None
}

/// Classifies a current lookup result for the cache's access kind.
fn classify(kind: AccessKind, lookup: Option<(Holder, PropertyOffset, Attributes)>) -> Classified {
    let Some((holder, offset, attributes)) = lookup else {
        return match kind {
            AccessKind::Get | AccessKind::In => Classified::Cacheable(CachedOutcome::Absent),
            AccessKind::Put => Classified::Slow(SlowReason::StoreNewProperty),
        };
    };

    if attributes.is_accessor() {
        return if kind == AccessKind::In {
            Classified::Cacheable(CachedOutcome::Hit { holder, offset })
        } else {
            Classified::Slow(SlowReason::Accessor)
        };
    }

    if kind == AccessKind::Put {
        if !attributes.is_writable() {
            return Classified::Slow(SlowReason::ReadOnly);
        }
        if holder != Holder::Receiver {
            return Classified::Slow(SlowReason::StoreOnPrototype);
        }
    }

    Classified::Cacheable(CachedOutcome::Hit { holder, offset })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> PropertyKey {
        PropertyKey::from(name)
    }

    fn writable() -> Attributes {
        Attributes::NONE
    }

    fn read_only() -> Attributes {
        Attributes::NONE.set(Attributes::READ_ONLY, true)
    }

    fn accessor() -> Attributes {
        Attributes::NONE.set(Attributes::ACCESSOR, true)
    }

    struct Fixture {
        graph: ShapeGraph,
        receiver_shape: ShapeId,
        prototype_shape: ShapeId,
        grand_shape: ShapeId,
        prototype_id: PrototypeId,
        grand_id: PrototypeId,
    }

    impl Fixture {
        fn new() -> Self {
            let mut graph = ShapeGraph::new();
            let grand_id = PrototypeId::new(1);
            let prototype_id = PrototypeId::new(2);

            let grand_root = graph.root(None);
            let grand_shape = graph
                .add_property(grand_root, key("g"), writable())
                .unwrap()
                .shape;

            let prototype_root = graph.root(Some(grand_id));
            let prototype_shape = graph
                .add_property(prototype_root, key("p"), writable())
                .unwrap()
                .shape;

            let receiver_root = graph.root(Some(prototype_id));
            let receiver_shape = graph
                .add_property(receiver_root, key("own"), writable())
                .unwrap()
                .shape;

            Self {
                graph,
                receiver_shape,
                prototype_shape,
                grand_shape,
                prototype_id,
                grand_id,
            }
        }

        fn receiver(&self) -> ShapeGuard {
            ShapeGuard::snapshot(&self.graph, self.receiver_shape).unwrap()
        }

        fn prototype(&self) -> PrototypeGuard {
            PrototypeGuard::snapshot(&self.graph, self.prototype_id, self.prototype_shape).unwrap()
        }

        fn grand(&self) -> PrototypeGuard {
            PrototypeGuard::snapshot(&self.graph, self.grand_id, self.grand_shape).unwrap()
        }

        fn prototypes(&self) -> Vec<PrototypeGuard> {
            let mut prototypes = vec![self.prototype()];
            if self.graph.prototype(self.prototype_shape) == Ok(Some(self.grand_id)) {
                prototypes.push(self.grand());
            }
            prototypes
        }

        fn probe(&self, cache: &mut PropertyInlineCache) -> Decision {
            let prototypes = self.prototypes();
            let chain = ChainSnapshot::new(self.receiver(), &prototypes);
            cache.decide(&self.graph, &chain)
        }

        fn offset(&self, shape: ShapeId, name: &str) -> PropertyOffset {
            self.graph.property(shape, &key(name)).unwrap().0
        }
    }

    #[test]
    fn property_inline_cache_remains_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PropertyInlineCache>();
    }

    #[test]
    fn caches_own_and_prototype_data_properties() {
        let fixture = Fixture::new();

        let mut own = PropertyInlineCache::new(AccessKind::Get, "own");
        let own_offset = fixture.offset(fixture.receiver_shape, "own");
        let expected = Decision::Hit {
            holder: Holder::Receiver,
            offset: own_offset,
        };
        assert_eq!(fixture.probe(&mut own), expected);
        assert_eq!(fixture.probe(&mut own), expected);
        assert_eq!(own.case_count(), 1);
        assert_eq!(own.kind(), AccessKind::Get);
        assert_eq!(own.key(), &key("own"));

        let mut inherited = PropertyInlineCache::new(AccessKind::Get, "p");
        let prototype_offset = fixture.offset(fixture.prototype_shape, "p");
        assert_eq!(
            fixture.probe(&mut inherited),
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                offset: prototype_offset,
            }
        );
        assert_eq!(inherited.case_count(), 1);

        let mut grand = PropertyInlineCache::new(AccessKind::Get, "g");
        let grand_offset = fixture.offset(fixture.grand_shape, "g");
        assert_eq!(
            fixture.probe(&mut grand),
            Decision::Hit {
                holder: Holder::Prototype { index: 1 },
                offset: grand_offset,
            }
        );

        let mut presence = PropertyInlineCache::new(AccessKind::In, "own");
        assert_eq!(
            fixture.probe(&mut presence),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: own_offset,
            }
        );
    }

    #[test]
    fn read_only_guard_reports_hits_and_absences_without_learning() {
        let fixture = Fixture::new();
        let prototypes = fixture.prototypes();
        let chain = ChainSnapshot::new(fixture.receiver(), &prototypes);
        let own_offset = fixture.offset(fixture.receiver_shape, "own");

        assert!(chain.is_valid(&fixture.graph));
        assert!(fixture.receiver().is_valid(&fixture.graph));

        let mut cache = PropertyInlineCache::new(AccessKind::Get, "own");
        assert_eq!(cache.guard(&fixture.graph, &chain), GuardResult::Unlearned);
        assert_eq!(cache.case_count(), 0);
        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: own_offset,
            }
        );
        assert_eq!(cache.case_count(), 1);
        assert_eq!(
            cache.guard(&fixture.graph, &chain),
            GuardResult::Hit {
                holder: Holder::Receiver,
                offset: own_offset,
            }
        );
        assert_eq!(cache.case_count(), 1);

        let mut absent = PropertyInlineCache::new(AccessKind::Get, "later");
        assert_eq!(absent.guard(&fixture.graph, &chain), GuardResult::Unlearned);
        assert_eq!(absent.case_count(), 0);
        assert_eq!(fixture.probe(&mut absent), Decision::Absent);
        assert_eq!(absent.guard(&fixture.graph, &chain), GuardResult::Absent);
        assert_eq!(absent.case_count(), 1);
    }

    #[test]
    fn read_only_guard_reports_stale_snapshots_and_megamorphic_sites() {
        let mut fixture = Fixture::new();
        let stale_prototypes = fixture.prototypes();
        let stale_chain = ChainSnapshot::new(fixture.receiver(), &stale_prototypes);
        let added = fixture
            .graph
            .add_property(fixture.receiver_shape, key("extra"), writable())
            .unwrap();
        fixture.receiver_shape = added.shape;

        let mut cache = PropertyInlineCache::new(AccessKind::Get, "own");
        assert_eq!(
            cache.guard(&fixture.graph, &stale_chain),
            GuardResult::Stale
        );
        assert_eq!(cache.case_count(), 0);
        assert!(!stale_chain.is_valid(&fixture.graph));
        assert!(!stale_chain.receiver.is_valid(&fixture.graph));
        assert!(
            stale_chain
                .prototypes
                .iter()
                .all(|prototype| prototype.is_valid(&fixture.graph))
        );

        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: fixture.offset(fixture.receiver_shape, "own"),
            }
        );

        let mut mega_graph = ShapeGraph::new();
        let mega_key = key("own");
        let mega_root = mega_graph.root(None);
        let mega_a = mega_graph
            .add_property(mega_root, mega_key.clone(), writable())
            .unwrap()
            .shape;
        let mega_b_root = mega_graph
            .add_property(mega_root, key("y"), writable())
            .unwrap()
            .shape;
        let mega_b = mega_graph
            .add_property(mega_b_root, mega_key, writable())
            .unwrap()
            .shape;
        let mega_a_guard = ShapeGuard::snapshot(&mega_graph, mega_a).unwrap();
        let mega_b_guard = ShapeGuard::snapshot(&mega_graph, mega_b).unwrap();
        let mega_a_chain = ChainSnapshot::new(mega_a_guard, &[]);
        let mega_b_chain = ChainSnapshot::new(mega_b_guard, &[]);
        let mut mega = PropertyInlineCache::with_capacity(AccessKind::Get, "own", 1);
        assert!(matches!(
            mega.decide(&mega_graph, &mega_a_chain),
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            }
        ));
        assert_eq!(
            mega.decide(&mega_graph, &mega_b_chain),
            Decision::Slow(SlowReason::Megamorphic)
        );
        assert!(mega.is_megamorphic());
        assert_eq!(
            mega.guard(&mega_graph, &mega_a_chain),
            GuardResult::Megamorphic
        );
        assert_eq!(mega.case_count(), 0);
    }

    #[test]
    fn stale_cases_and_megamorphic_overflow_report_invalidations() {
        let mut fixture = Fixture::new();
        let mut cache = PropertyInlineCache::new(AccessKind::Get, "own");
        assert!(matches!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            }
        ));
        assert!(!cache.take_invalidated());

        let added = fixture
            .graph
            .add_property(fixture.receiver_shape, key("extra"), writable())
            .unwrap();
        fixture.receiver_shape = added.shape;
        assert!(matches!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            }
        ));
        assert!(
            cache.take_invalidated(),
            "dropping a stale case must be observable"
        );
        assert!(!cache.take_invalidated());

        let mut graph = ShapeGraph::new();
        let x = key("own");
        let root = graph.root(None);
        let a = graph
            .add_property(root, x.clone(), writable())
            .unwrap()
            .shape;
        let b_root = graph
            .add_property(root, key("y"), writable())
            .unwrap()
            .shape;
        let b = graph.add_property(b_root, x, writable()).unwrap().shape;
        let a_chain = ChainSnapshot::new(ShapeGuard::snapshot(&graph, a).unwrap(), &[]);
        let b_chain = ChainSnapshot::new(ShapeGuard::snapshot(&graph, b).unwrap(), &[]);
        let mut mega = PropertyInlineCache::with_capacity(AccessKind::Get, "own", 1);
        assert!(matches!(
            mega.decide(&graph, &a_chain),
            Decision::Hit { .. }
        ));
        assert!(!mega.take_invalidated());
        assert_eq!(
            mega.decide(&graph, &b_chain),
            Decision::Slow(SlowReason::Megamorphic)
        );
        assert!(mega.take_invalidated());
        mega.invalidate();
        assert!(mega.take_invalidated());
        assert!(!mega.take_invalidated());
    }

    #[test]
    fn guards_are_scoped_to_their_shape_graph() {
        let a = Fixture::new();
        let b = Fixture::new();
        assert_ne!(a.graph.id(), b.graph.id());
        let guard = a.receiver();
        assert!(guard.is_valid(&a.graph));
        assert!(!guard.is_valid(&b.graph));

        let a_prototypes = a.prototypes();
        let a_chain = ChainSnapshot::new(guard, &a_prototypes);
        let b_prototypes = b.prototypes();
        let b_chain = ChainSnapshot::new(b.receiver(), &b_prototypes);
        assert!(a_chain.is_valid(&a.graph));
        assert!(!a_chain.is_valid(&b.graph));
        assert!(b_chain.is_valid(&b.graph));

        let mut cache = PropertyInlineCache::new(AccessKind::Get, "own");
        assert!(matches!(
            a.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            }
        ));
        assert_eq!(cache.case_count(), 1);
        assert_eq!(
            cache.guard(&b.graph, &a_chain),
            GuardResult::Stale,
            "a guard from another graph is never valid"
        );
        assert_eq!(
            cache.guard(&b.graph, &b_chain),
            GuardResult::Unlearned,
            "a case learned in another graph is not reused"
        );
        assert_eq!(cache.case_count(), 1);
    }

    #[test]
    fn symbol_keys_use_their_stable_identity() {
        let mut graph = ShapeGraph::new();
        let symbol = crate::property::SymbolId::new(77);
        let key = PropertyKey::symbol(symbol);
        let root = graph.root(None);
        let transition = graph.add_property(root, key.clone(), writable()).unwrap();
        let chain =
            ChainSnapshot::new(ShapeGuard::snapshot(&graph, transition.shape).unwrap(), &[]);
        let mut cache = PropertyInlineCache::new(AccessKind::Get, key.clone());
        assert_eq!(
            cache.decide(&graph, &chain),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: transition.offset,
            }
        );
        assert_eq!(cache.key(), &key);
        assert_eq!(
            PropertyInlineCache::new(AccessKind::Get, PropertyKey::symbol(symbol)).key(),
            &key
        );
    }

    #[test]
    fn negative_lookup_is_invalidated_by_prototype_mutation() {
        let mut fixture = Fixture::new();
        let mut cache = PropertyInlineCache::new(AccessKind::Get, "later");

        assert_eq!(fixture.probe(&mut cache), Decision::Absent);
        assert_eq!(fixture.probe(&mut cache), Decision::Absent);
        assert_eq!(cache.case_count(), 1);

        let added = fixture
            .graph
            .add_property(fixture.prototype_shape, key("later"), writable())
            .unwrap();
        fixture.prototype_shape = added.shape;
        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                offset: added.offset,
            }
        );
        assert_eq!(cache.case_count(), 1);

        let removed = fixture
            .graph
            .remove_property(fixture.prototype_shape, &key("later"))
            .unwrap();
        fixture.prototype_shape = removed.shape;
        assert_eq!(fixture.probe(&mut cache), Decision::Absent);
        assert_eq!(cache.case_count(), 1);

        let mut presence = PropertyInlineCache::new(AccessKind::In, "never");
        assert_eq!(fixture.probe(&mut presence), Decision::Absent);
        let added = fixture
            .graph
            .add_property(fixture.prototype_shape, key("never"), writable())
            .unwrap();
        fixture.prototype_shape = added.shape;
        assert_eq!(
            fixture.probe(&mut presence),
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                offset: added.offset,
            }
        );
    }

    #[test]
    fn receiver_layout_change_invalidates_case() {
        let mut fixture = Fixture::new();
        let mut cache = PropertyInlineCache::new(AccessKind::Get, "own");
        let own_offset = fixture.offset(fixture.receiver_shape, "own");
        let hit = Decision::Hit {
            holder: Holder::Receiver,
            offset: own_offset,
        };

        assert_eq!(fixture.probe(&mut cache), hit);
        assert_eq!(cache.case_count(), 1);

        let added = fixture
            .graph
            .add_property(fixture.receiver_shape, key("extra"), writable())
            .unwrap();
        fixture.receiver_shape = added.shape;
        assert_eq!(fixture.probe(&mut cache), hit);
        assert_eq!(cache.case_count(), 1);

        let removed = fixture
            .graph
            .remove_property(fixture.receiver_shape, &key("own"))
            .unwrap();
        fixture.receiver_shape = removed.shape;
        assert_eq!(fixture.probe(&mut cache), Decision::Absent);
        assert_eq!(cache.case_count(), 1);
    }

    #[test]
    fn prototype_identity_change_invalidates_chain_guard() {
        let mut fixture = Fixture::new();
        let mut cache = PropertyInlineCache::new(AccessKind::Get, "g");
        let grand_offset = fixture.offset(fixture.grand_shape, "g");

        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Prototype { index: 1 },
                offset: grand_offset,
            }
        );
        assert_eq!(cache.case_count(), 1);

        let detached = fixture
            .graph
            .change_prototype(fixture.prototype_shape, None)
            .unwrap();
        fixture.prototype_shape = detached.shape;
        assert_eq!(fixture.probe(&mut cache), Decision::Absent);
        assert_eq!(cache.case_count(), 1);

        let restored = fixture
            .graph
            .change_prototype(fixture.prototype_shape, Some(fixture.grand_id))
            .unwrap();
        fixture.prototype_shape = restored.shape;
        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Prototype { index: 1 },
                offset: grand_offset,
            }
        );
    }

    #[test]
    fn stale_or_incomplete_snapshots_take_slow_path() {
        let mut fixture = Fixture::new();
        let stale_receiver = fixture.receiver();
        let stale_prototypes = fixture.prototypes();

        let added = fixture
            .graph
            .add_property(fixture.prototype_shape, key("x"), writable())
            .unwrap();
        fixture.prototype_shape = added.shape;

        let mut cache = PropertyInlineCache::new(AccessKind::Get, "p");
        let stale_chain = ChainSnapshot::new(stale_receiver, &stale_prototypes);
        assert_eq!(
            cache.decide(&fixture.graph, &stale_chain),
            Decision::Slow(SlowReason::StaleSnapshot)
        );
        assert_eq!(cache.case_count(), 0);

        let wrong_prototype = [PrototypeGuard::new(
            PrototypeId::new(99),
            fixture.prototype().guard(),
        )];
        let wrong_chain = ChainSnapshot::new(fixture.receiver(), &wrong_prototype);
        assert_eq!(
            cache.decide(&fixture.graph, &wrong_chain),
            Decision::Slow(SlowReason::StaleSnapshot)
        );

        let truncated = ChainSnapshot::new(fixture.receiver(), &[]);
        assert_eq!(
            cache.decide(&fixture.graph, &truncated),
            Decision::Slow(SlowReason::StaleSnapshot)
        );

        let prototype_offset = fixture.offset(fixture.prototype_shape, "p");
        assert_eq!(
            fixture.probe(&mut cache),
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                offset: prototype_offset,
            }
        );
        assert_eq!(cache.case_count(), 1);
    }

    #[test]
    fn accessors_are_never_installed_and_always_slow() {
        let mut fixture = Fixture::new();
        let own_accessor = fixture
            .graph
            .add_property(fixture.receiver_shape, key("a"), accessor())
            .unwrap();
        fixture.receiver_shape = own_accessor.shape;

        let mut get = PropertyInlineCache::new(AccessKind::Get, "a");
        assert_eq!(
            fixture.probe(&mut get),
            Decision::Slow(SlowReason::Accessor)
        );
        assert_eq!(
            fixture.probe(&mut get),
            Decision::Slow(SlowReason::Accessor)
        );
        assert_eq!(get.case_count(), 0);
        assert!(!get.is_megamorphic());

        let mut put = PropertyInlineCache::new(AccessKind::Put, "a");
        assert_eq!(
            fixture.probe(&mut put),
            Decision::Slow(SlowReason::Accessor)
        );
        assert_eq!(put.case_count(), 0);

        let mut presence = PropertyInlineCache::new(AccessKind::In, "a");
        assert_eq!(
            fixture.probe(&mut presence),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: own_accessor.offset,
            }
        );

        let inherited_accessor = fixture
            .graph
            .add_property(fixture.prototype_shape, key("pa"), accessor())
            .unwrap();
        fixture.prototype_shape = inherited_accessor.shape;

        let mut get = PropertyInlineCache::new(AccessKind::Get, "pa");
        assert_eq!(
            fixture.probe(&mut get),
            Decision::Slow(SlowReason::Accessor)
        );
        assert_eq!(get.case_count(), 0);

        let mut presence = PropertyInlineCache::new(AccessKind::In, "pa");
        assert_eq!(
            fixture.probe(&mut presence),
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                offset: inherited_accessor.offset,
            }
        );
    }

    #[test]
    fn put_policy_keeps_shape_changing_stores_on_the_slow_path() {
        let mut fixture = Fixture::new();
        let own_read_only = fixture
            .graph
            .add_property(fixture.receiver_shape, key("ro"), read_only())
            .unwrap();
        fixture.receiver_shape = own_read_only.shape;
        let inherited_read_only = fixture
            .graph
            .add_property(fixture.prototype_shape, key("pro"), read_only())
            .unwrap();
        fixture.prototype_shape = inherited_read_only.shape;

        let mut own = PropertyInlineCache::new(AccessKind::Put, "own");
        assert_eq!(
            fixture.probe(&mut own),
            Decision::Hit {
                holder: Holder::Receiver,
                offset: fixture.offset(fixture.receiver_shape, "own"),
            }
        );

        let mut read_only_own = PropertyInlineCache::new(AccessKind::Put, "ro");
        assert_eq!(
            fixture.probe(&mut read_only_own),
            Decision::Slow(SlowReason::ReadOnly)
        );

        let mut prototype_store = PropertyInlineCache::new(AccessKind::Put, "p");
        assert_eq!(
            fixture.probe(&mut prototype_store),
            Decision::Slow(SlowReason::StoreOnPrototype)
        );

        let mut prototype_read_only = PropertyInlineCache::new(AccessKind::Put, "pro");
        assert_eq!(
            fixture.probe(&mut prototype_read_only),
            Decision::Slow(SlowReason::ReadOnly)
        );

        let mut new_property = PropertyInlineCache::new(AccessKind::Put, "missing");
        assert_eq!(
            fixture.probe(&mut new_property),
            Decision::Slow(SlowReason::StoreNewProperty)
        );

        let mut grand_store = PropertyInlineCache::new(AccessKind::Put, "g");
        assert_eq!(
            fixture.probe(&mut grand_store),
            Decision::Slow(SlowReason::StoreOnPrototype)
        );
    }

    #[test]
    fn polymorphic_capacity_becomes_megamorphic_and_invalidation_recovers() {
        let mut graph = ShapeGraph::new();
        let x = key("x");

        let a_root = graph.root(None);
        let a = graph
            .add_property(a_root, x.clone(), writable())
            .unwrap()
            .shape;

        let b_root = graph.root(None);
        let b_y = graph
            .add_property(b_root, key("y"), writable())
            .unwrap()
            .shape;
        let b = graph
            .add_property(b_y, x.clone(), writable())
            .unwrap()
            .shape;

        let c_root = graph.root(None);
        let c_z = graph
            .add_property(c_root, key("z"), writable())
            .unwrap()
            .shape;
        let c = graph
            .add_property(c_z, x.clone(), writable())
            .unwrap()
            .shape;

        let a_offset = graph.property(a, &x).unwrap().0;
        let b_offset = graph.property(b, &x).unwrap().0;

        let a_chain = ChainSnapshot::new(ShapeGuard::snapshot(&graph, a).unwrap(), &[]);
        let b_chain = ChainSnapshot::new(ShapeGuard::snapshot(&graph, b).unwrap(), &[]);
        let c_chain = ChainSnapshot::new(ShapeGuard::snapshot(&graph, c).unwrap(), &[]);

        let mut cache = PropertyInlineCache::with_capacity(AccessKind::Get, "x", 2);
        let a_hit = Decision::Hit {
            holder: Holder::Receiver,
            offset: a_offset,
        };
        let b_hit = Decision::Hit {
            holder: Holder::Receiver,
            offset: b_offset,
        };

        assert_eq!(cache.decide(&graph, &a_chain), a_hit);
        assert_eq!(cache.decide(&graph, &a_chain), a_hit);
        assert_eq!(cache.case_count(), 1);
        assert_eq!(cache.decide(&graph, &b_chain), b_hit);
        assert_eq!(cache.case_count(), 2);

        assert_eq!(
            cache.decide(&graph, &c_chain),
            Decision::Slow(SlowReason::Megamorphic)
        );
        assert_eq!(cache.case_count(), 0);
        assert!(cache.is_megamorphic());
        assert_eq!(
            cache.decide(&graph, &a_chain),
            Decision::Slow(SlowReason::Megamorphic)
        );

        cache.invalidate();
        assert!(!cache.is_megamorphic());
        assert_eq!(cache.case_count(), 0);
        assert_eq!(cache.decide(&graph, &a_chain), a_hit);
        assert_eq!(cache.case_count(), 1);
        assert_eq!(cache.capacity(), 2);
    }

    fn get_category(decision: Decision) -> &'static str {
        match decision {
            Decision::Hit {
                holder: Holder::Receiver,
                ..
            } => "own",
            Decision::Hit {
                holder: Holder::Prototype { index: 0 },
                ..
            } => "proto0",
            Decision::Hit {
                holder: Holder::Prototype { index: 1 },
                ..
            } => "proto1",
            Decision::Hit {
                holder: Holder::Prototype { index },
                ..
            } => panic!("unexpected prototype index {index}"),
            Decision::Absent => "absent",
            Decision::Slow(SlowReason::Accessor) => "getter",
            Decision::Slow(reason) => panic!("unexpected get slow path: {reason:?}"),
        }
    }

    fn in_category(decision: Decision) -> &'static str {
        match decision {
            Decision::Hit { .. } => "present",
            Decision::Absent => "absent",
            Decision::Slow(reason) => panic!("unexpected in slow path: {reason:?}"),
        }
    }

    #[test]
    #[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
    fn differential_property_lookup_classification() {
        let mut fixture = Fixture::new();
        let accessor_transition = fixture
            .graph
            .add_property(fixture.prototype_shape, key("a"), accessor())
            .unwrap();
        fixture.prototype_shape = accessor_transition.shape;

        let mut get_own = PropertyInlineCache::new(AccessKind::Get, "own");
        let mut get_p = PropertyInlineCache::new(AccessKind::Get, "p");
        let mut get_g = PropertyInlineCache::new(AccessKind::Get, "g");
        let mut get_missing = PropertyInlineCache::new(AccessKind::Get, "missing");
        let mut get_a = PropertyInlineCache::new(AccessKind::Get, "a");
        let mut get_ro = PropertyInlineCache::new(AccessKind::Get, "ro");
        let mut in_p = PropertyInlineCache::new(AccessKind::In, "p");
        let mut in_missing = PropertyInlineCache::new(AccessKind::In, "missing");
        let mut in_g = PropertyInlineCache::new(AccessKind::In, "g");
        let mut in_ro = PropertyInlineCache::new(AccessKind::In, "ro");

        let mut trace = vec![
            get_category(fixture.probe(&mut get_own)),
            get_category(fixture.probe(&mut get_p)),
            get_category(fixture.probe(&mut get_g)),
            get_category(fixture.probe(&mut get_missing)),
            in_category(fixture.probe(&mut in_p)),
            in_category(fixture.probe(&mut in_missing)),
            get_category(fixture.probe(&mut get_a)),
        ];

        let added = fixture
            .graph
            .add_property(fixture.prototype_shape, key("missing"), writable())
            .unwrap();
        fixture.prototype_shape = added.shape;
        trace.push(get_category(fixture.probe(&mut get_missing)));

        let removed = fixture
            .graph
            .remove_property(fixture.prototype_shape, &key("p"))
            .unwrap();
        fixture.prototype_shape = removed.shape;
        trace.push(get_category(fixture.probe(&mut get_p)));
        trace.push(in_category(fixture.probe(&mut in_p)));

        let detached = fixture
            .graph
            .change_prototype(fixture.prototype_shape, None)
            .unwrap();
        fixture.prototype_shape = detached.shape;
        trace.push(get_category(fixture.probe(&mut get_g)));
        trace.push(in_category(fixture.probe(&mut in_g)));

        let restored = fixture
            .graph
            .change_prototype(fixture.prototype_shape, Some(fixture.grand_id))
            .unwrap();
        fixture.prototype_shape = restored.shape;
        trace.push(get_category(fixture.probe(&mut get_g)));

        let ro = fixture
            .graph
            .add_property(fixture.prototype_shape, key("ro"), read_only())
            .unwrap();
        fixture.prototype_shape = ro.shape;
        trace.push(get_category(fixture.probe(&mut get_ro)));
        trace.push(in_category(fixture.probe(&mut in_ro)));

        let script = r#"
function lookup(receiver, key) {
    let object = receiver;
    let index = 0;
    while (object !== null) {
        const descriptor = Object.getOwnPropertyDescriptor(object, key);
        if (descriptor)
            return { index, descriptor };
        object = Object.getPrototypeOf(object);
        index++;
    }
    return null;
}
function getCategory(receiver, key) {
    const found = lookup(receiver, key);
    if (!found)
        return "absent";
    if ("get" in found.descriptor)
        return "getter";
    return found.index === 0 ? "own" : "proto" + (found.index - 1);
}
function inCategory(receiver, key) {
    return lookup(receiver, key) ? "present" : "absent";
}
function checkGet(receiver, key, expected, trace) {
    const value = receiver[key];
    if (value !== expected)
        throw new Error("get " + key + ": " + value + " != " + expected);
    trace.push(getCategory(receiver, key));
}
function checkIn(receiver, key, expected, trace) {
    const value = key in receiver;
    if (value !== expected)
        throw new Error("in " + key + ": " + value + " != " + expected);
    trace.push(inCategory(receiver, key));
}
let getterCalls = 0;
const G = { g: 3 };
const P = Object.create(G);
P.p = 2;
Object.defineProperty(P, "a", {
    get() { getterCalls++; return 5; },
    enumerable: true,
    configurable: true,
});
const R = Object.create(P);
R.own = 1;
const trace = [];
checkGet(R, "own", 1, trace);
checkGet(R, "p", 2, trace);
checkGet(R, "g", 3, trace);
checkGet(R, "missing", undefined, trace);
checkIn(R, "p", true, trace);
checkIn(R, "missing", false, trace);
checkGet(R, "a", 5, trace);
if (getterCalls !== 1)
    throw new Error("getter calls " + getterCalls);
P.missing = 4;
checkGet(R, "missing", 4, trace);
delete P.p;
checkGet(R, "p", undefined, trace);
checkIn(R, "p", false, trace);
Object.setPrototypeOf(P, null);
checkGet(R, "g", undefined, trace);
checkIn(R, "g", false, trace);
Object.setPrototypeOf(P, G);
checkGet(R, "g", 3, trace);
Object.defineProperty(P, "ro", {
    value: 9,
    writable: false,
    enumerable: true,
    configurable: true,
});
checkGet(R, "ro", 9, trace);
checkIn(R, "ro", true, trace);
print(trace.join(","));
"#;

        let path =
            std::env::temp_dir().join(format!("jsc-rs-inline-cache-{}.js", std::process::id()));
        std::fs::write(&path, script).unwrap();
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .arg(&path)
                .output()
                .unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.trim(), trace.join(","));
    }
}
