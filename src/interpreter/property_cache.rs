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
use crate::property::{PropertyKey, SymbolId};
use crate::values::ValueBits as Word;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

/// The most events retained for one traced run.
pub const MAX_TRACE_EVENTS: usize = 4096;

/// The most sites one run retains. Compiled bytecode is finite, but keeping a
/// bound makes a pathological generated script degrade to the slow path
/// instead of retaining unbounded site storage.
const MAX_SITES: usize = 4096;

/// The most distinct keys one site may learn before it becomes megamorphic.
const MAX_KEYS_PER_SITE: usize = 4;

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

/// Sites are two small integers the compiler chose, so every access need not
/// pay for a keyed hash. [`MAX_SITES`] bounds what a collision can cost.
#[derive(Default)]
struct SiteHasher(u64);

impl Hasher for SiteHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_usize(usize::from(byte));
        }
    }

    fn write_usize(&mut self, value: usize) {
        self.0 = (self.0.rotate_left(26) ^ value as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type Sites = HashMap<PropertySite, SiteCache, BuildHasherDefault<SiteHasher>>;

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
    /// Hits served by the monomorphic own-slot fast path.
    pub fast_hits: usize,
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

/// A lookup key. String and symbol keys borrow the running value and never
/// allocate on a cache hit; `Owned` carries an already-converted constant key.
pub(crate) enum KeyRef<'a> {
    String(&'a [u16]),
    Symbol(SymbolId),
    Owned(PropertyKey),
}

impl KeyRef<'_> {
    fn matches(&self, key: &PropertyKey) -> bool {
        match (self, key) {
            (Self::String(units), PropertyKey::String(stored)) => *units == stored.as_slice(),
            (Self::Symbol(identity), PropertyKey::Symbol(stored)) => identity == stored,
            (Self::Owned(owned), stored) => owned == stored,
            _ => false,
        }
    }

    fn to_owned(&self) -> PropertyKey {
        match self {
            Self::String(units) => PropertyKey::string(*units),
            Self::Symbol(identity) => PropertyKey::symbol(*identity),
            Self::Owned(key) => key.clone(),
        }
    }
}

/// One site keeps a small bounded set of keys; a new key beyond the bound
/// makes the whole site megamorphic and drops its cases.
struct SiteEntry {
    key: PropertyKey,
    cache: PropertyInlineCache,
}

struct SiteCache {
    kind: AccessKind,
    entries: Vec<SiteEntry>,
    megamorphic: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum Prepared {
    Existing(usize),
    Learned(usize),
    Megamorphic { newly: bool },
}

impl SiteCache {
    fn new(kind: AccessKind) -> Self {
        Self {
            kind,
            entries: Vec::new(),
            megamorphic: false,
        }
    }

    fn prepare(&mut self, key: &KeyRef<'_>) -> Prepared {
        if self.megamorphic {
            return Prepared::Megamorphic { newly: false };
        }
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| key.matches(&entry.key))
        {
            return Prepared::Existing(index);
        }
        if self.entries.len() >= MAX_KEYS_PER_SITE {
            self.entries.clear();
            self.megamorphic = true;
            return Prepared::Megamorphic { newly: true };
        }
        let owned = key.to_owned();
        self.entries.push(SiteEntry {
            cache: PropertyInlineCache::new(self.kind, owned.clone()),
            key: owned,
        });
        Prepared::Learned(self.entries.len() - 1)
    }
}

/// Per-run storage and evidence for interpreter property caches.
pub(crate) struct PropertyCacheSession {
    enabled: bool,
    trace: bool,
    stats: PropertyCacheStats,
    events: Vec<PropertyCacheEvent>,
    sites: Sites,
    scratch: crate::objects::PropertyCacheScratch,
}

impl PropertyCacheSession {
    /// Creates a session. `trace` retains at most [`MAX_TRACE_EVENTS`] events.
    pub(crate) fn new(enabled: bool, trace: bool) -> Self {
        Self {
            enabled,
            trace,
            stats: PropertyCacheStats::default(),
            events: Vec::new(),
            sites: Sites::default(),
            scratch: crate::objects::PropertyCacheScratch::default(),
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
        key: &KeyRef<'_>,
    ) -> Result<Option<R>, Error> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(entry) = Self::site_entry(&mut self.sites, site, AccessKind::Get) else {
            self.stats.ineligible += 1;
            return Ok(None);
        };
        if entry.kind != AccessKind::Get {
            *entry = SiteCache::new(AccessKind::Get);
        }
        let prepared = entry.prepare(key);
        match prepared {
            Prepared::Megamorphic { newly } => {
                self.record_site_megamorphic(site, AccessKind::Get, newly);
                Ok(None)
            }
            Prepared::Existing(index) | Prepared::Learned(index) => {
                let SiteEntry { key, cache } = &mut entry.entries[index];
                let fast_before = cache.fast_hits();
                let (outcome, invalidated) =
                    realm.cached_get(base, key, cache, &mut self.scratch)?;
                self.stats.fast_hits += cache.fast_hits().saturating_sub(fast_before) as usize;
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
        }
    }

    /// Tries one guarded `in` presence check. `Some` is the final boolean;
    /// `None` means the caller must run the ordinary algorithm.
    pub(crate) fn contains(
        &mut self,
        realm: &Rc<Realm>,
        site: PropertySite,
        base: &R,
        key: &KeyRef<'_>,
    ) -> Result<Option<bool>, Error> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(entry) = Self::site_entry(&mut self.sites, site, AccessKind::In) else {
            self.stats.ineligible += 1;
            return Ok(None);
        };
        if entry.kind != AccessKind::In {
            *entry = SiteCache::new(AccessKind::In);
        }
        let prepared = entry.prepare(key);
        match prepared {
            Prepared::Megamorphic { newly } => {
                self.record_site_megamorphic(site, AccessKind::In, newly);
                Ok(None)
            }
            Prepared::Existing(index) | Prepared::Learned(index) => {
                let SiteEntry { key, cache } = &mut entry.entries[index];
                let fast_before = cache.fast_hits();
                let (outcome, invalidated) =
                    realm.cached_in(base, key, cache, &mut self.scratch)?;
                self.stats.fast_hits += cache.fast_hits().saturating_sub(fast_before) as usize;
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
        }
    }

    /// Tries one guarded own data-property write. `true` means the write is
    /// complete; `false` means the caller must run the ordinary algorithm.
    pub(crate) fn put(
        &mut self,
        realm: &Rc<Realm>,
        site: PropertySite,
        base: &R,
        key: &KeyRef<'_>,
        value: R,
    ) -> Result<bool, Error> {
        if !self.enabled {
            return Ok(false);
        }
        let Some(entry) = Self::site_entry(&mut self.sites, site, AccessKind::Put) else {
            self.stats.ineligible += 1;
            return Ok(false);
        };
        if entry.kind != AccessKind::Put {
            *entry = SiteCache::new(AccessKind::Put);
        }
        let prepared = entry.prepare(key);
        match prepared {
            Prepared::Megamorphic { newly } => {
                self.record_site_megamorphic(site, AccessKind::Put, newly);
                Ok(false)
            }
            Prepared::Existing(index) | Prepared::Learned(index) => {
                let SiteEntry { key, cache } = &mut entry.entries[index];
                let fast_before = cache.fast_hits();
                let (outcome, invalidated) =
                    realm.cached_put(base, key, value, cache, &mut self.scratch)?;
                self.stats.fast_hits += cache.fast_hits().saturating_sub(fast_before) as usize;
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
        }
    }

    /// The site's cache, borrowing only the site table so that a caller keeps
    /// it while using the rest of the session.
    fn site_entry(
        sites: &mut Sites,
        site: PropertySite,
        kind: AccessKind,
    ) -> Option<&mut SiteCache> {
        let full = sites.len() >= MAX_SITES;
        match sites.entry(site) {
            Entry::Occupied(entry) => Some(entry.into_mut()),
            Entry::Vacant(_) if full => None,
            Entry::Vacant(entry) => Some(entry.insert(SiteCache::new(kind))),
        }
    }

    fn record_site_megamorphic(&mut self, site: PropertySite, kind: AccessKind, newly: bool) {
        if newly {
            self.stats.invalidations += 1;
        }
        self.stats.lookups += 1;
        self.stats.misses += 1;
        self.stats.record_slow(SlowReason::Megamorphic);
        self.record(
            site,
            kind,
            PropertyCacheOutcome::Miss(SlowReason::Megamorphic),
        );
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

/// A computed string or symbol value that needs no conversion hook.
pub(crate) fn value_key(value: &R) -> Option<KeyRef<'_>> {
    match value {
        R::String(units) => Some(KeyRef::String(units)),
        R::Symbol(symbol) => symbol.symbol_id().ok().map(KeyRef::Symbol),
        _ => None,
    }
}

/// A compile-time constant key: strings and symbols stay borrowed, while
/// number, boolean, null, undefined and BigInt constants use their
/// side-effect-free string form. Objects, regexp metadata and symbol wrappers
/// stay on the ordinary conversion path because they may run hooks.
pub(crate) fn constant_key_ref(value: &R) -> Option<KeyRef<'_>> {
    if let Some(key) = value_key(value) {
        return Some(key);
    }
    match value {
        R::String(_) | R::Rope(_) => value.as_utf16().map(KeyRef::String),
        R::Scalar(_) | R::BigInt(_) => value
            .to_js_string()
            .as_utf16()
            .map(|units| KeyRef::Owned(PropertyKey::string(units))),
        R::Symbol(_) | R::Object(_) | R::RegExp { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_storage_is_bounded() {
        let mut session = PropertyCacheSession::new(true, false);
        for index in 0..MAX_SITES {
            let site = PropertySite::new(Some(index), 0);
            assert!(
                PropertyCacheSession::site_entry(&mut session.sites, site, AccessKind::Get)
                    .is_some(),
                "site {index} must fit"
            );
        }
        let overflow = PropertySite::new(Some(MAX_SITES), 0);
        assert!(
            PropertyCacheSession::site_entry(&mut session.sites, overflow, AccessKind::Get)
                .is_none(),
            "a new site beyond the bound must fall back"
        );
        let existing = PropertySite::new(Some(0), 0);
        assert!(
            PropertyCacheSession::site_entry(&mut session.sites, existing, AccessKind::Get)
                .is_some(),
            "an existing site stays usable at the bound"
        );
    }

    #[test]
    fn existing_keys_do_not_learn_again_and_churn_is_bounded() {
        let units = [b'x' as u16];
        let key = KeyRef::String(&units);
        let mut site = SiteCache::new(AccessKind::Get);
        assert!(matches!(site.prepare(&key), Prepared::Learned(0)));
        for _ in 0..1000 {
            assert!(matches!(site.prepare(&key), Prepared::Existing(0)));
        }
        assert_eq!(site.entries.len(), 1);

        let other = [b'y' as u16, b'z' as u16];
        for name in [&[b'a' as u16][..], &[b'b' as u16][..], &[b'c' as u16][..]] {
            assert!(matches!(
                site.prepare(&KeyRef::String(name)),
                Prepared::Learned(_) | Prepared::Existing(_)
            ));
        }
        assert_eq!(
            site.prepare(&KeyRef::String(&other)),
            Prepared::Megamorphic { newly: true }
        );
        assert!(site.entries.is_empty());
        assert_eq!(site.prepare(&key), Prepared::Megamorphic { newly: false });
        assert_eq!(
            KeyRef::String(&[b'x' as u16]).to_owned(),
            PropertyKey::from("x")
        );
    }
}
