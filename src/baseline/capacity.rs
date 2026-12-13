// SPDX-License-Identifier: BSD-3-Clause
//! Single-threaded ownership of published code and metadata. The pool
//! never manages executable memory itself. Each tier supplies its sealed
//! payload and charges. A watchpoint can revoke entry from a collector
//! without borrowing the pool or dropping the payload. The last owner
//! releases the charge *after* destroying the payload.

mod cache;
mod calls;
pub use cache::Cache;
pub use calls::CallDependency;

use std::cell::Cell;
use std::rc::{Rc, Weak};

/// Limits apply to resident versions, including retired but pinned code.
/// The entry ceiling also bounds metadata scans and temporary victim lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub entries: usize,
    pub executable_bytes: usize,
    pub metadata_bytes: usize,
}

pub const MAX_ENTRIES: usize = 1024;

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: 256,
            executable_bytes: 16 << 20,
            metadata_bytes: 16 << 20,
        }
    }
}

/// The mapped footprint includes page padding. Metadata is the charge
/// supplied by the producer, including any reserved future growth.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Charge {
    pub executable_bytes: usize,
    pub metadata_bytes: usize,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Usage {
    pub entries: usize,
    pub executable_bytes: usize,
    pub metadata_bytes: usize,
    pub pins: usize,
}

/// High-water values are independent maxima for each field.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    pub resident: Usage,
    pub peak: Usage,
    pub refusals: u64,
    pub evictions: u64,
}

impl Usage {
    fn fits(&self, charge: Charge, limits: Limits) -> bool {
        self.entries < limits.entries
            && charge.executable_bytes <= limits.executable_bytes - self.executable_bytes
            && charge.metadata_bytes <= limits.metadata_bytes - self.metadata_bytes
    }

    fn release(&mut self, charge: Charge) {
        self.entries -= 1;
        self.executable_bytes -= charge.executable_bytes;
        self.metadata_bytes -= charge.metadata_bytes;
    }
}

#[derive(Default)]
struct Ledger(Cell<Stats>);

impl Ledger {
    fn update(&self, edit: impl FnOnce(&mut Stats)) {
        let mut s = self.0.get();
        edit(&mut s);
        let u = s.resident;
        s.peak.entries = s.peak.entries.max(u.entries);
        s.peak.executable_bytes = s.peak.executable_bytes.max(u.executable_bytes);
        s.peak.metadata_bytes = s.peak.metadata_bytes.max(u.metadata_bytes);
        s.peak.pins = s.peak.pins.max(u.pins);
        self.0.set(s);
    }
}

struct Ticket {
    ledger: Rc<Ledger>,
    charge: Charge,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.ledger.update(|s| s.resident.release(self.charge));
    }
}

struct Signal {
    version: u64,
    valid: Cell<bool>,
}

/// A weak signal for one publication. A stale event cannot affect a new
/// publication under the same block ID. No pointer or ID lookup is needed.
#[derive(Clone)]
pub struct Watchpoint(Weak<Signal>);

impl Watchpoint {
    /// Version numbers are local to one pool. Compare identity across pools.
    #[must_use]
    pub fn version(&self) -> Option<u64> {
        self.0.upgrade().map(|signal| signal.version)
    }

    #[must_use]
    pub fn same_publication(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }

    /// True only for the first revocation of a live publication.
    pub fn invalidate(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|signal| signal.valid.replace(false))
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.0.upgrade().is_some_and(|signal| signal.valid.get())
    }
}

struct Code<T> {
    payload: T,
    signal: Rc<Signal>,
    // Rust drops fields in declaration order. Never return space while
    // an executable mapping owned by the payload is being torn down.
    ticket: Ticket,
}

/// A live frame owns one lease. It may transfer this lease to a suspended
/// continuation. Cancellation, exception exits and normal returns all
/// release the pin through Drop.
pub struct Lease<T>(Rc<Code<T>>);

impl<T> Lease<T> {
    #[must_use]
    pub fn version(&self) -> u64 {
        self.0.signal.version
    }

    #[must_use]
    pub fn watchpoint(&self) -> Watchpoint {
        Watchpoint(Rc::downgrade(&self.0.signal))
    }

    /// Revalidate before every new entry. Already borrowed code stays
    /// alive even if a watchpoint fires during that entry.
    #[must_use]
    pub fn enter(&self) -> Option<&T> {
        self.0.signal.valid.get().then_some(&self.0.payload)
    }
}

impl<T> Drop for Lease<T> {
    fn drop(&mut self) {
        self.0.ticket.ledger.update(|s| s.resident.pins -= 1);
    }
}

/// A single published owner. Dropping it disables new entries immediately
/// and allows existing leases to drain without any caller coordination.
pub struct Publication<T>(Rc<Code<T>>);

impl<T> Publication<T> {
    #[must_use]
    pub fn pin(&self) -> Option<Lease<T>> {
        if !self.0.signal.valid.get() {
            return None;
        }
        self.0.ticket.ledger.update(|s| s.resident.pins += 1);
        Some(Lease(self.0.clone()))
    }

    #[must_use]
    pub fn owns(&self, lease: &Lease<T>) -> bool {
        Rc::ptr_eq(&self.0, &lease.0)
    }

    #[must_use]
    pub fn is_pinned(&self) -> bool {
        Rc::strong_count(&self.0) > 1
    }

    #[must_use]
    pub fn charge(&self) -> Charge {
        self.0.ticket.charge
    }

    #[must_use]
    pub fn get(&self) -> Option<&T> {
        self.0.signal.valid.get().then_some(&self.0.payload)
    }
}

impl<T> Drop for Publication<T> {
    fn drop(&mut self) {
        self.0.signal.valid.set(false);
    }
}

/// Accounting domain shared by all versions published by one owner.
/// Versions never wrap. Watchpoints use identity even across domains.
pub struct Pool {
    limits: Limits,
    ledger: Rc<Ledger>,
    next: u64,
}

impl Pool {
    #[must_use]
    pub fn new(mut limits: Limits) -> Self {
        limits.entries = limits.entries.min(MAX_ENTRIES);
        Self {
            limits,
            ledger: Rc::default(),
            next: 1,
        }
    }

    #[must_use]
    pub fn stats(&self) -> Stats {
        self.ledger.0.get()
    }

    #[must_use]
    pub fn fits(&self, charge: Charge) -> bool {
        self.next != 0 && self.stats().resident.fits(charge, self.limits)
    }

    /// The caller retains ownership on failure.
    pub fn publish<T>(&mut self, payload: T, charge: Charge) -> Result<Publication<T>, T> {
        if !self.fits(charge) {
            self.ledger
                .update(|s| s.refusals = s.refusals.saturating_add(1));
            return Err(payload);
        }
        let version = self.next;
        self.next = self.next.checked_add(1).unwrap_or_default();
        self.ledger.update(|s| {
            s.resident.entries += 1;
            s.resident.executable_bytes += charge.executable_bytes;
            s.resident.metadata_bytes += charge.metadata_bytes;
        });
        Ok(Publication(Rc::new(Code {
            payload,
            signal: Rc::new(Signal {
                version,
                valid: Cell::new(true),
            }),
            ticket: Ticket {
                ledger: self.ledger.clone(),
                charge,
            },
        })))
    }
}

#[cfg(test)]
mod tests;
