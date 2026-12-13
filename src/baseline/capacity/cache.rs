// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic cold-code selection for single-threaded tiers. Inspect
//! without heating. Only actual entry pins update recency. A failed
//! admission leaves existing code and dependencies untouched.

use super::*;
use std::collections::BTreeMap;

struct Entry<T> {
    publication: Publication<T>,
    last_use: u64,
}

pub struct Cache<K, T> {
    entries: BTreeMap<K, Entry<T>>,
    pool: Pool,
    tick: u64,
}

impl<K: Ord + Copy, T> Cache<K, T> {
    #[must_use]
    pub fn new(limits: Limits) -> Self {
        Self {
            entries: BTreeMap::new(),
            pool: Pool::new(limits),
            tick: 0,
        }
    }

    #[must_use]
    pub fn stats(&self) -> Stats {
        self.pool.stats()
    }

    #[must_use]
    pub fn limits(&self) -> Limits {
        self.pool.limits
    }

    #[must_use]
    pub fn get(&self, key: &K) -> Option<&T> {
        self.entries.get(key)?.publication.get()
    }

    /// Revoked entries still occupy their slots until the owner removes
    /// them. A miss must never silently replace a pending continuation.
    #[must_use]
    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    #[must_use]
    pub fn watchpoint(&self, key: &K) -> Option<Watchpoint> {
        let code = &self.entries.get(key)?.publication;
        Some(Watchpoint(Rc::downgrade(&code.0.signal)))
    }

    #[must_use]
    pub fn accepts(&self, key: &K, lease: &Lease<T>) -> bool {
        lease.enter().is_some()
            && self
                .entries
                .get(key)
                .is_some_and(|entry| entry.publication.owns(lease))
    }

    /// Optional metadata such as negative compilation results can occupy
    /// available space without displacing executable code.
    #[must_use]
    pub fn fits_without_eviction(&self, charge: Charge) -> bool {
        self.pool.fits(charge)
    }

    // A producer may rule out admission before creating a temporary
    // sealed candidate. No victims are removed by this check.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn can_admit(&self, charge: Charge) -> bool {
        if self.victims(charge).is_some() {
            return true;
        }
        self.pool
            .ledger
            .update(|s| s.refusals = s.refusals.saturating_add(1));
        false
    }

    pub fn pin(&mut self, key: &K) -> Option<Lease<T>> {
        let entry = self.entries.get_mut(key)?;
        let lease = entry.publication.pin()?;
        self.tick = self.tick.saturating_add(1);
        entry.last_use = self.tick;
        Some(lease)
    }

    /// Snapshot for cleanup at a tier boundary with exclusive cache access.
    /// Never use this list across another admission or callback.
    #[must_use]
    pub fn revoked_keys(&self) -> Vec<K> {
        self.entries
            .iter()
            .filter_map(|(&id, e)| e.publication.get().is_none().then_some(id))
            .collect()
    }

    pub fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }

    /// Plan the whole eviction set first. Resident bytes include detached
    /// versions that still have leases. Never subtract such bytes here.
    fn victims(&self, charge: Charge) -> Option<Vec<K>> {
        let limits = self.pool.limits;
        let mut usage = self.stats().resident;
        if self.pool.next == 0 || !Usage::default().fits(charge, limits) {
            return None;
        }
        if usage.fits(charge, limits) {
            return Some(Vec::new());
        }
        let mut cold: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| !e.publication.is_pinned())
            .map(|(&key, e)| (e.publication.get().is_some(), e.last_use, key))
            .collect();
        cold.sort_unstable();
        let mut victims = Vec::new();
        for (_, _, key) in cold {
            usage.release(self.entries[&key].publication.charge());
            victims.push(key);
            if usage.fits(charge, limits) {
                return Some(victims);
            }
        }
        None
    }

    /// Returns evicted keys for tier-specific side-table cleanup. Duplicate
    /// keys require explicit removal, including invalidated versions.
    pub fn admit(&mut self, key: K, payload: T, charge: Charge) -> Result<Vec<K>, T> {
        let Some(victims) = (!self.entries.contains_key(&key))
            .then(|| self.victims(charge))
            .flatten()
        else {
            self.pool
                .ledger
                .update(|s| s.refusals = s.refusals.saturating_add(1));
            return Err(payload);
        };
        for victim in &victims {
            self.remove(victim);
        }
        self.pool
            .ledger
            .update(|s| s.evictions = s.evictions.saturating_add(victims.len() as u64));
        let publication = self.pool.publish(payload, charge)?;
        self.tick = self.tick.saturating_add(1);
        self.entries.insert(
            key,
            Entry {
                publication,
                last_use: self.tick,
            },
        );
        Ok(victims)
    }
}
