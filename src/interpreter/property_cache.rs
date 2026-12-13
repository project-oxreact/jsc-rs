// SPDX-License-Identifier: BSD-3-Clause
//! Per-site property inline caches for interpreter `get_by_id`/`put_by_id`.
//!
//! The cache session is created for one script run, so its guards never cross
//! a realm, a collection or a relink. A site is identified by its function and
//! bytecode offset; the session owns the [`PropertyInlineCache`] and the
//! statistics that prove whether a guarded hit or a slow fallback was used.
//! Entries contain only shape, token and prototype identities: no raw
//! pointers, handles or dead holders are retained.

use super::Error;
use crate::inline_cache::{AccessKind, Holder, PropertyInlineCache, SlowReason};
use crate::interpreter::RuntimeValue as R;
use crate::interpreter::object::{CachedGet, CachedIn, CachedPut, Realm};
use crate::property::PropertyKey;
use crate::values::ValueBits as Word;
use std::collections::HashMap;
use std::rc::Rc;

/// The most events retained for one traced run.
pub const MAX_TRACE_EVENTS: usize = 4096;

/// The most sites one run retains. Compiled bytecode is finite, but keeping a
/// bound makes a pathological generated script degrade to the slow path
/// instead of retaining unbounded site storage.
const MAX_SITES: usize = 4096;

const SLOW_REASONS: [SlowReason; 6] = [
    SlowReason::Accessor,
    SlowReason::ReadOnly,
    SlowReason::StoreOnPrototype,
    SlowReason::StoreNewProperty,
    SlowReason::Megamorphic,
    SlowReason::StaleSnapshot,
];

fn slow_index(reason: SlowReason) -> usize {
    SLOW_REASONS
        .iter()
        .position(|&candidate| candidate == reason)
        .expect("every SlowReason is listed")
}

/// One dynamic property site: a function (`None` for the script entry) and
/// the bytecode offset.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PropertySite {
    function: Option<usize>,
    pc: usize,
}

impl PropertySite {
    /// Creates a site key.
    pub const fn new(function: Option<usize>, pc: usize) -> Self {
        Self { function, pc }
    }

    /// The function index, or `None` for the script entry.
    pub const fn function(self) -> Option<usize> {
        self.function
    }

    /// The bytecode offset.
    pub const fn pc(self) -> usize {
        self.pc
    }
}

/// The observable result of one cache lookup.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PropertyCacheOutcome {
    /// A guard validated and the caller used the cached slot.
    Hit(Holder),
    /// A guard validated a complete absence.
    Absent,
    /// The caller ran the ordinary algorithm for this reason.
    Miss(SlowReason),
}

/// One traced cache lookup.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PropertyCacheEvent {
    /// The site that performed the lookup.
    pub site: PropertySite,
    /// The access kind.
    pub kind: AccessKind,
    /// The lookup outcome.
    pub outcome: PropertyCacheOutcome,
}

/// Counters for one run's interpreter property caches.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PropertyCacheStats {
    /// Accesses that reached the cache session.
    pub lookups: usize,
    /// Guarded data-property or absence hits.
    pub hits: usize,
    /// Guarded absences.
    pub absences: usize,
    /// Slow fallbacks.
    pub misses: usize,
    /// Lookups whose recorded guards were dropped or became megamorphic.
    pub invalidations: usize,
    /// Receivers the cache does not model at all.
    pub ineligible: usize,
    slow: [usize; 6],
}

impl PropertyCacheStats {
    /// The number of slow fallbacks for `reason`.
    pub fn slow(&self, reason: SlowReason) -> usize {
        self.slow[slow_index(reason)]
    }

    fn record_slow(&mut self, reason: SlowReason) {
        self.slow[slow_index(reason)] += 1;
    }
}

/// One learned site.
struct SiteCache {
    key: PropertyKey,
    kind: AccessKind,
    cache: PropertyInlineCache,
}

/// Per-run storage and evidence for interpreter property caches.
pub(crate) struct PropertyCacheSession {
    enabled: bool,
    trace: bool,
    stats: PropertyCacheStats,
    events: Vec<PropertyCacheEvent>,
    sites: HashMap<PropertySite, SiteCache>,
}

impl PropertyCacheSession {
    /// Creates a session. `trace` retains at most [`MAX_TRACE_EVENTS`] events.
    pub(crate) fn new(enabled: bool, trace: bool) -> Self {
        Self {
            enabled,
            trace,
            stats: PropertyCacheStats::default(),
            events: Vec::new(),
            sites: HashMap::new(),
        }
    }

    /// The counters observed so far.
    pub(crate) fn stats(&self) -> &PropertyCacheStats {
        &self.stats
    }

    /// The retained trace events.
    pub(crate) fn events(&self) -> &[PropertyCacheEvent] {
        &self.events
    }

    /// Tries one guarded read. `None` means the interpreter must run the
    /// ordinary property algorithm; no hook has run in either case.
    pub(crate) fn get(
        &mut self,
        realm: &Rc<Realm>,
        site: PropertySite,
        base: &R,
        key: &PropertyKey,
    ) -> Result<Option<R>, Error> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(cache) = self.site(site, AccessKind::Get, key) else {
            self.stats.ineligible += 1;
            return Ok(None);
        };
        let (outcome, invalidated) = realm.cached_get(base, key, &mut cache.cache)?;
        if invalidated {
            self.stats.invalidations += 1;
        }
        match outcome {
            CachedGet::Value { holder, value } => {
                self.stats.lookups += 1;
                self.stats.hits += 1;
                self.record(site, AccessKind::Get, PropertyCacheOutcome::Hit(holder));
                Ok(Some(value))
            }
            CachedGet::Absent => {
                self.stats.lookups += 1;
                self.stats.absences += 1;
                self.record(site, AccessKind::Get, PropertyCacheOutcome::Absent);
                Ok(Some(R::Scalar(Word::UNDEFINED)))
            }
            CachedGet::Slow(reason) => {
                self.stats.lookups += 1;
                self.stats.misses += 1;
                self.stats.record_slow(reason);
                self.record(site, AccessKind::Get, PropertyCacheOutcome::Miss(reason));
                Ok(None)
            }
            CachedGet::Ineligible => {
                self.stats.ineligible += 1;
                Ok(None)
            }
        }
    }

    /// Tries one guarded `in` presence check. `Some` is the final boolean;
    /// `None` means the caller must run the ordinary algorithm.
    pub(crate) fn contains(
        &mut self,
        realm: &Rc<Realm>,
        site: PropertySite,
        base: &R,
        key: &PropertyKey,
    ) -> Result<Option<bool>, Error> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(cache) = self.site(site, AccessKind::In, key) else {
            self.stats.ineligible += 1;
            return Ok(None);
        };
        let (outcome, invalidated) = realm.cached_in(base, key, &mut cache.cache)?;
        if invalidated {
            self.stats.invalidations += 1;
        }
        match outcome {
            CachedIn::Present(holder) => {
                self.stats.lookups += 1;
                self.stats.hits += 1;
                self.record(site, AccessKind::In, PropertyCacheOutcome::Hit(holder));
                Ok(Some(true))
            }
            CachedIn::Absent => {
                self.stats.lookups += 1;
                self.stats.absences += 1;
                self.record(site, AccessKind::In, PropertyCacheOutcome::Absent);
                Ok(Some(false))
            }
            CachedIn::Slow(reason) => {
                self.stats.lookups += 1;
                self.stats.misses += 1;
                self.stats.record_slow(reason);
                self.record(site, AccessKind::In, PropertyCacheOutcome::Miss(reason));
                Ok(None)
            }
            CachedIn::Ineligible => {
                self.stats.ineligible += 1;
                Ok(None)
            }
        }
    }

    /// Tries one guarded own data-property write. `true` means the write is
    /// complete; `false` means the caller must run the ordinary algorithm.
    pub(crate) fn put(
        &mut self,
        realm: &Rc<Realm>,
        site: PropertySite,
        base: &R,
        key: &PropertyKey,
        value: R,
    ) -> Result<bool, Error> {
        if !self.enabled {
            return Ok(false);
        }
        let Some(cache) = self.site(site, AccessKind::Put, key) else {
            self.stats.ineligible += 1;
            return Ok(false);
        };
        let (outcome, invalidated) = realm.cached_put(base, key, value, &mut cache.cache)?;
        if invalidated {
            self.stats.invalidations += 1;
        }
        match outcome {
            CachedPut::Wrote => {
                self.stats.lookups += 1;
                self.stats.hits += 1;
                self.record(
                    site,
                    AccessKind::Put,
                    PropertyCacheOutcome::Hit(Holder::Receiver),
                );
                Ok(true)
            }
            CachedPut::Slow(reason) => {
                self.stats.lookups += 1;
                self.stats.misses += 1;
                self.stats.record_slow(reason);
                self.record(site, AccessKind::Put, PropertyCacheOutcome::Miss(reason));
                Ok(false)
            }
            CachedPut::Ineligible => {
                self.stats.ineligible += 1;
                Ok(false)
            }
        }
    }

    fn site(
        &mut self,
        site: PropertySite,
        kind: AccessKind,
        key: &PropertyKey,
    ) -> Option<&mut SiteCache> {
        if !self.sites.contains_key(&site) && self.sites.len() >= MAX_SITES {
            return None;
        }
        let entry = self.sites.entry(site).or_insert_with(|| SiteCache {
            key: key.clone(),
            kind,
            cache: PropertyInlineCache::new(kind, key.clone()),
        });
        if entry.kind != kind || entry.key != *key {
            entry.key = key.clone();
            entry.kind = kind;
            entry.cache = PropertyInlineCache::new(kind, key.clone());
        }
        Some(entry)
    }

    fn record(&mut self, site: PropertySite, kind: AccessKind, outcome: PropertyCacheOutcome) {
        if self.trace && self.events.len() < MAX_TRACE_EVENTS {
            self.events.push(PropertyCacheEvent {
                site,
                kind,
                outcome,
            });
        }
    }
}

/// A `get_by_id` or `put_by_id` constant that names a property without a
/// hook. Strings and symbols are already keys; number, boolean, null,
/// undefined and BigInt constants use their side-effect-free string form.
/// Objects, regexp metadata and symbol wrappers stay on the ordinary
/// conversion path because they may run `@@toPrimitive` or `toString`.
pub(crate) fn constant_key(value: &R) -> Option<PropertyKey> {
    match value {
        R::Symbol(symbol) => symbol.symbol_id().ok().map(PropertyKey::symbol),
        R::String(_) | R::Rope(_) => value.as_utf16().map(PropertyKey::string),
        R::Scalar(_) | R::BigInt(_) => value.to_js_string().as_utf16().map(PropertyKey::string),
        R::Object(_) | R::RegExp { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_storage_is_bounded() {
        let mut session = PropertyCacheSession::new(true, false);
        let key = PropertyKey::from("x");
        for index in 0..MAX_SITES {
            let site = PropertySite::new(Some(index), 0);
            assert!(
                session.site(site, AccessKind::Get, &key).is_some(),
                "site {index} must fit"
            );
        }
        let overflow = PropertySite::new(Some(MAX_SITES), 0);
        assert!(
            session.site(overflow, AccessKind::Get, &key).is_none(),
            "a new site beyond the bound must fall back"
        );
        let existing = PropertySite::new(Some(0), 0);
        assert!(
            session.site(existing, AccessKind::Get, &key).is_some(),
            "an existing site stays usable at the bound"
        );
    }
}
