// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic cell-count slices for a single-threaded Rust heap.
//! Marking, weak processing and logical death are synchronous. Dead payloads
//! remain inaccessible in their original slots until the FIFO reaches them.
//! No tracing or JavaScript runs here. A single Rust destructor is indivisible.

use super::*;
use std::collections::VecDeque;

/// Physical work performed by one slice. This is distinct from the logical
/// deaths reported by Collection, which also determine liveness immediately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub cells: usize,
    pub bytes: usize,
    pub reusable: usize,
    pub remaining: usize,
}

/// Physical slot counts and cumulative work since heap construction.
/// Byte totals use the last cost observed before logical death.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepStats {
    pub slots: usize,
    pub free: usize,
    pub pending: usize,
    pub pending_bytes: usize,
    pub peak_pending: usize,
    pub slices: usize,
    pub swept: usize,
    /// Nonempty one-cell steps initiated by allocation.
    pub assists: usize,
    /// Successful allocations into previously occupied slots, eager or deferred.
    pub reused: usize,
    pub peak_pending_bytes: usize,
}

#[derive(Default)]
pub(super) struct Sweeper {
    pub(super) queue: VecDeque<u32>,
    // Keep Heap::len const even on toolchains without const VecDeque::len.
    pub(super) pending: usize,
    pub(super) pending_bytes: u128,
    pub(super) assists: usize,
    pub(super) reused: usize,
    peak_bytes: u128,
    peak: usize,
    slices: usize,
    swept: usize,
}

impl Sweeper {
    pub(super) fn enqueue<T>(&mut self, index: u32, cell: &mut Cell<T>) -> u128 {
        debug_assert_ne!(cell.age, Age::Pending);
        debug_assert_eq!(cell.roots, 0);
        cell.age = Age::Pending;
        self.queue.push_back(index);
        self.pending += 1;
        self.peak = self.peak.max(self.queue.len());
        self.pending_bytes += cell.cost as u128;
        self.peak_bytes = self.peak_bytes.max(self.pending_bytes);
        cell.cost as u128
    }
}

impl<T: Trace> Heap<T> {
    /// Finish tracing and weak processing at a safepoint, leaving payload
    /// destruction for sweep_step. Repeated calls append new deaths in
    /// collection order. Pending handles are stale even before the first step.
    pub fn begin_collection(&mut self, scope: CollectionScope) -> Collection {
        self.collect_recording(scope, &mut None, true)
    }

    /// Destroy at most limit dead payloads, with no scan of live/free slots.
    /// A zero limit is an observation only. This bounds cell work, not time
    /// spent in an individual payload destructor.
    pub fn sweep_step(&mut self, limit: usize) -> SweepReport {
        let mut report = SweepReport::default();
        let count = limit.min(self.sweep.queue.len());
        if count != 0 {
            self.sweep.slices = self.sweep.slices.saturating_add(1);
        }
        for _ in 0..count {
            let index = self.sweep.queue.pop_front().unwrap();
            let cell = self.cells.take(index).expect("occupied sweep slot");
            debug_assert_eq!(cell.age, Age::Pending);
            self.sweep.pending -= 1;
            self.sweep.pending_bytes -= cell.cost as u128;
            self.sweep.swept = self.sweep.swept.saturating_add(1);
            report.cells += 1;
            report.bytes = report.bytes.saturating_add(cell.cost);
            report.reusable += usize::from(self.cells.free.last() == Some(&index));
            // Commit all bookkeeping before Drop, even if it unwinds.
            drop(cell);
        }
        report.remaining = self.sweep.queue.len();
        report
    }

    /// Drain the queue synchronously, for explicit collections and teardown.
    pub fn finish_sweep(&mut self) -> SweepReport {
        self.sweep_step(usize::MAX)
    }

    #[must_use]
    pub fn sweep_stats(&self) -> SweepStats {
        SweepStats {
            slots: self.cells.entries.len(),
            free: self.cells.free.len(),
            pending: self.sweep.queue.len(),
            pending_bytes: bytes(self.sweep.pending_bytes),
            peak_pending: self.sweep.peak,
            slices: self.sweep.slices,
            swept: self.sweep.swept,
            assists: self.sweep.assists,
            reused: self.sweep.reused,
            peak_pending_bytes: bytes(self.sweep.peak_bytes),
        }
    }
}

impl<T: Trace> Drop for Heap<T> {
    fn drop(&mut self) {
        self.finish_sweep();
        self.record_telemetry_on_drop();
    }
}
