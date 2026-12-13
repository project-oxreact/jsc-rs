// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! A bounded polymorphic cache of resolved host functions for one call site.
//!
//! A call site remembers up to [`WAYS`] callees. An entry is valid for the
//! callee's identity, one realm and one realm epoch together, and a different
//! realm or epoch never matches, so an entry cannot outlive a replaced
//! function, a collection that could have freed its cell, or the realm it was
//! made in. It shares the realm's [`ResolvedHost`] (no cell, no
//! realm), so a hit clones nothing, and a callee that is not a host function is remembered as a
//! negative entry so that the site skips the lookup that proved it.
//!
//! The cache is a plain value. Its counters are what a release build keeps.

use super::ResolvedHost;
use std::rc::Rc;

/// Callees a site remembers. A fifth callee replaces the oldest entry.
pub const WAYS: usize = 4;

/// What one cache, or a sum of caches, has done.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct DispatchStats {
    /// Lookups answered by an entry.
    pub hits: u64,
    /// Lookups with no matching entry.
    pub misses: u64,
    /// Entries added.
    pub fills: u64,
    /// Entries replaced because all ways held current entries.
    pub evictions: u64,
    /// Entries dropped because their realm or epoch no longer matched.
    pub flushes: u64,
    /// Most ways in use at once.
    pub peak_ways: u8,
}

impl DispatchStats {
    /// Add `other`'s counters to these.
    pub fn absorb(&mut self, other: &Self) {
        self.hits += other.hits;
        self.misses += other.misses;
        self.fills += other.fills;
        self.evictions += other.evictions;
        self.flushes += other.flushes;
        self.peak_ways = self.peak_ways.max(other.peak_ways);
    }
}

#[derive(Debug)]
struct Entry<K> {
    realm: u64,
    epoch: u64,
    key: K,
    /// `None` remembers a callee that is not a host function.
    host: Option<Rc<ResolvedHost>>,
}

/// The ways of one call site. `K` is the callee's identity.
#[derive(Debug)]
pub struct DispatchCache<K> {
    ways: [Option<Entry<K>>; WAYS],
    next_victim: usize,
    stats: DispatchStats,
}

impl<K> Default for DispatchCache<K> {
    fn default() -> Self {
        Self {
            ways: std::array::from_fn(|_| None),
            next_victim: 0,
            stats: DispatchStats::default(),
        }
    }
}

impl<K: Copy + Eq> DispatchCache<K> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entry for `key` made in this realm and epoch. The outer `Option`
    /// is whether the cache knows the callee; the inner is whether it is a host
    /// function.
    pub fn lookup(&mut self, realm: u64, epoch: u64, key: &K) -> Option<Option<&Rc<ResolvedHost>>> {
        let found = self
            .ways
            .iter()
            .flatten()
            .find(|entry| entry.realm == realm && entry.epoch == epoch && entry.key == *key);
        match found {
            Some(entry) => {
                self.stats.hits += 1;
                Some(entry.host.as_ref())
            }
            None => {
                self.stats.misses += 1;
                None
            }
        }
    }

    /// Remember what `key` resolved to. Entries of another realm or epoch go
    /// first; with none to drop, the oldest way is replaced.
    pub fn fill(&mut self, realm: u64, epoch: u64, key: K, host: Option<Rc<ResolvedHost>>) {
        for way in &mut self.ways {
            if way
                .as_ref()
                .is_some_and(|entry| entry.realm != realm || entry.epoch != epoch)
            {
                *way = None;
                self.stats.flushes += 1;
            }
        }
        let slot = match self.ways.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                self.stats.evictions += 1;
                let victim = self.next_victim;
                self.next_victim = (victim + 1) % WAYS;
                victim
            }
        };
        self.ways[slot] = Some(Entry {
            realm,
            epoch,
            key,
            host,
        });
        self.stats.fills += 1;
        let used = self.ways.iter().flatten().count() as u8;
        self.stats.peak_ways = self.stats.peak_ways.max(used);
    }

    /// Ways in use.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ways.iter().flatten().count()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub const fn stats(&self) -> &DispatchStats {
        &self.stats
    }

    /// Drop every entry.
    pub fn clear(&mut self) {
        let dropped = self.len() as u64;
        self.ways = std::array::from_fn(|_| None);
        self.stats.flushes += dropped;
    }
}
