// SPDX-License-Identifier: BSD-3-Clause
//! A small, safe, non-moving tracing heap for JS-like cells.
//!
//! This is an initial building block, not a replacement for JavaScriptCore's
//! heap. It models a handful of JSC concepts with new code; no WebKit source
//! text is copied or translated, so only the repository BSD-3-Clause license
//! applies. The concepts and where they live in the pinned WebKit revision
//! (6468bf53e0a3a1fb364fc0bd894b35dbc50af01b), under
//! `Source/JavaScriptCore/heap/`:
//!
//! * `Heap.cpp` (`collectIfNecessaryOrDefer`, the end-of-cycle sizing code):
//!   collection is requested at safepoints when bytes allocated this cycle
//!   exceed an allowance derived from the size after the last full collection.
//! * `SlotVisitor.cpp`: marking drains an explicit worklist, never the native
//!   stack.
//! * `WeakSet.h`, `WeakImpl.h`, `WeakBlock.cpp`: weak handles are not roots.
//!   After marking, a live handle whose target is unmarked becomes dead and
//!   stays dead until its owner releases it.
//! * `Strong.h`, `HandleSet.h` and the kit's "Concrete boundaries" table:
//!   strong roots are explicit registrations, and every handle carries a slot
//!   and generation so stale ones are rejected, never reused.
//! * The weak-map marking constraint in `Heap.cpp` (`createCoreConstraints`):
//!   an ephemeron value is marked only once its key is. Here that is solved
//!   with a waiting list released when a key is processed, which reaches the
//!   same fixpoint without rescanning.
//!
//! # Model
//!
//! * Cells hold a payload `T: Trace` and never move. [`Handle`] is
//!   `(heap id, slot, generation)`. Freeing a slot bumps its generation; a slot
//!   whose generation would wrap is retired for good instead of reused.
//! * Explicit roots are registered with [`Heap::add_root`].
//! * [`Heap::collect`] is stop-the-world mark and sweep over the whole heap.
//!   [`Heap::collect_eden`] additionally retains every survivor of the previous
//!   collection. Old owners with a complete write barrier are scanned only
//!   after mutation. The default is conservative. The Rust heap is single
//!   threaded, with no concurrent mutator and no JS execution in the GC.
//! * Payloads report edges from [`Trace::trace`]. Weak map style edges are
//!   reported with [`Tracer::ephemeron`]; the payload prunes dead entries in
//!   [`Trace::prune`], which runs after marking and before sweeping.
//! * [`Heap::alloc`] never collects. Call [`Heap::collect_if_needed`] at points
//!   where every live handle is reachable from a root.
//! * Nothing here knows about `JSValue`, the VM or native clients.

mod sweep;
use sweep::Sweeper;
pub use sweep::{SweepReport, SweepStats};

use core::fmt;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT_HEAP_ID: AtomicU32 = AtomicU32::new(1);

/// Why a heap operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapError {
    /// The cell was collected, or its slot was reused or retired.
    StaleHandle,
    /// The handle, root or weak id belongs to another heap.
    WrongHeap,
    /// The root was already released.
    StaleRoot,
    /// The weak handle was already released.
    StaleWeak,
    /// The heap has no slot indices left.
    Exhausted,
}

impl fmt::Display for HeapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::StaleHandle => "handle names a cell that no longer exists",
            Self::WrongHeap => "handle belongs to a different heap",
            Self::StaleRoot => "root was already released",
            Self::StaleWeak => "weak handle was already released",
            Self::Exhausted => "heap has no free slot indices",
        })
    }
}

impl core::error::Error for HeapError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    heap: u32,
    index: u32,
    generation: u32,
}

/// A stable reference to a cell. Copyable, and never dangling: a handle to a
/// collected cell is detected by its generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle(Key);

impl Handle {
    /// The slot index. Not unique over time; compare whole handles.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0.index
    }

    /// The slot generation, never zero.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.0.generation
    }
}

/// A registered strong root. Dropping it does not release anything; call
/// [`Heap::remove_root`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RootId(Key);

/// A registered weak handle. Call [`Heap::release_weak`] when done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WeakId(Key);

/// What a payload must provide to live in the heap.
pub trait Trace: Sized {
    /// Reports every outgoing edge. Strong edges go through [`Tracer::visit`];
    /// weak-map style (key, value) pairs through [`Tracer::ephemeron`].
    fn trace(&self, tracer: &mut Tracer<'_, Self>);

    /// Opt in per payload only when a clean old cell cannot acquire any
    /// new edges (including ephemerons and weak slots) without get_mut or
    /// write_barrier, and pruning again is unnecessary until such a write.
    /// The default covers untracked mutation through shared references.
    fn can_skip_eden(&self) -> bool {
        false
    }

    /// Returns `false` when [`Self::prune`] is guaranteed to be a no-op for
    /// this payload, allowing the collector to skip both pruning and post-prune
    /// cost remeasurement on survivors. Defaults to `true` for safety.
    fn needs_prune(&self) -> bool {
        true
    }

    /// Called once per scanned survivor after marking and before sweeping, so the
    /// payload can drop edges to cells that are about to be freed. Must not
    /// make a dead cell reachable (it can only read liveness).
    fn prune(&mut self, _live: &Liveness<'_>) {}

    /// Opt in only if cost changes exclusively through mutable access
    /// (including prune). Otherwise queries and safepoints remeasure every
    /// cell to include interior mutations. Cost must be a pure observation.
    const TRACKED_COST: bool = false;

    /// Current bytes charged to this payload, including owned storage.
    fn cost(&self) -> usize {
        size_of::<Self>()
    }
}

/// The set of cells eligible for reclamation at a safepoint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CollectionScope {
    /// Only cells allocated since the most recent collection.
    Eden,
    /// All cells, regardless of age.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Age {
    Young,
    Clean,
    Remembered,
    Conservative,
    // Logically dead. A pending slot is inaccessible and cannot be reused
    // until the sweeper has taken its payload and advanced its generation.
    Pending,
}

struct Cell<T> {
    age: Age,
    roots: usize,
    value: T,
    cost: usize,
}

struct Entry<V> {
    generation: u32,
    value: Option<V>,
}

/// Slot storage with generations. Generation 0 is never issued.
struct Slab<V> {
    entries: Vec<Entry<V>>,
    free: Vec<u32>,
    len: usize,
}

impl<V> Slab<V> {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }

    fn insert(&mut self, value: V) -> Result<(u32, u32), HeapError> {
        let slot = if let Some(index) = self.free.pop() {
            let entry = &mut self.entries[index as usize];
            entry.value = Some(value);
            (index, entry.generation)
        } else {
            let index = u32::try_from(self.entries.len()).map_err(|_| HeapError::Exhausted)?;
            self.entries.push(Entry {
                generation: 1,
                value: Some(value),
            });
            (index, 1)
        };
        self.len += 1;
        Ok(slot)
    }

    fn get(&self, index: u32, generation: u32) -> Option<&V> {
        let entry = self.entries.get(index as usize)?;
        if entry.generation == generation {
            entry.value.as_ref()
        } else {
            None
        }
    }

    fn get_mut(&mut self, index: u32, generation: u32) -> Option<&mut V> {
        let entry = self.entries.get_mut(index as usize)?;
        if entry.generation == generation {
            entry.value.as_mut()
        } else {
            None
        }
    }

    fn remove(&mut self, index: u32, generation: u32) -> Option<V> {
        self.get(index, generation)?;
        self.take(index)
    }

    // Empties a slot known to be occupied. A slot at the last generation is retired.
    fn take(&mut self, index: u32) -> Option<V> {
        let entry = &mut self.entries[index as usize];
        let value = entry.value.take()?;
        self.len -= 1;
        if let Some(next) = entry.generation.checked_add(1) {
            entry.generation = next;
            self.free.push(index);
        }
        Some(value)
    }

    fn iter(&self) -> impl Iterator<Item = (u32, u32, &V)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((i as u32, e.generation, e.value.as_ref()?)))
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = (u32, u32, &mut V)> {
        self.entries
            .iter_mut()
            .enumerate()
            .filter_map(|(i, e)| Some((i as u32, e.generation, e.value.as_mut()?)))
    }

    fn retired(&self) -> usize {
        self.entries.len() - self.len - self.free.len()
    }

    fn is_consistent(&self) -> bool {
        let occupied = self.entries.iter().filter(|e| e.value.is_some()).count();
        let mut seen = vec![false; self.entries.len()];
        let free_ok = self.free.iter().all(|&i| {
            let i = i as usize;
            let fresh = i < seen.len() && !seen[i] && self.entries[i].value.is_none();
            if fresh {
                seen[i] = true;
            }
            fresh
        });
        occupied == self.len
            && free_ok
            && self.len + self.free.len() <= self.entries.len()
            && self.entries.iter().all(|e| e.generation != 0)
    }
}

/// Read-only view of what survived marking, given to [`Trace::prune`].
pub struct Liveness<'a> {
    heap: u32,
    marks: &'a [u32],
    weak_refs_cleared: std::cell::Cell<usize>,
}

impl Liveness<'_> {
    /// Whether `handle` names a cell that survives this collection.
    #[must_use]
    pub fn is_live(&self, handle: Handle) -> bool {
        let key = handle.0;
        key.heap == self.heap && self.marks.get(key.index as usize) == Some(&key.generation)
    }

    /// Records that a surviving payload cleared one object-layer weak reference
    /// during [`Trace::prune`]. Tracked separately from [`Heap::new_weak`]
    /// handles so payload weak references are neither dropped nor duplicated.
    pub fn record_weak_ref_cleared(&self) {
        self.weak_refs_cleared
            .set(self.weak_refs_cleared.get().saturating_add(1));
    }
}

/// The marking interface given to [`Trace::trace`].
pub struct Tracer<'a, T> {
    heap: u32,
    cells: &'a Slab<Cell<T>>,
    // marks[i] is the generation of the marked cell in slot i, or 0 when unmarked.
    marks: &'a mut [u32],
    work: &'a mut Vec<u32>,
    waiting: &'a mut HashMap<u32, Vec<Handle>>,
    stale_edges: usize,
    ephemeron_marks: usize,
}

impl<T> Tracer<'_, T> {
    fn is_valid(&mut self, handle: Handle) -> bool {
        let key = handle.0;
        let valid = key.heap == self.heap
            && self
                .cells
                .get(key.index, key.generation)
                .is_some_and(|c| c.age != Age::Pending);
        if !valid {
            self.stale_edges += 1;
        }
        valid
    }

    // Marks a validated handle. Returns whether it was newly marked.
    fn mark(&mut self, handle: Handle) -> bool {
        let slot = &mut self.marks[handle.0.index as usize];
        if *slot != 0 {
            return false;
        }
        *slot = handle.0.generation;
        self.work.push(handle.0.index);
        true
    }

    fn is_marked(&self, handle: Handle) -> bool {
        self.marks[handle.0.index as usize] == handle.0.generation
    }

    /// Reports a strong edge to the cell in slot `index` with `generation` in
    /// this heap, for a payload that stores a cell's slot rather than a
    /// [`Handle`].
    pub fn visit_slot(&mut self, index: u32, generation: u32) {
        self.visit(Handle(Key {
            heap: self.heap,
            index,
            generation,
        }));
    }

    /// Reports a strong edge. Edges to collected or foreign cells are ignored
    /// and counted in [`Collection::stale_edges`].
    pub fn visit(&mut self, handle: Handle) {
        if self.is_valid(handle) {
            self.mark(handle);
        }
    }

    /// Reports an ephemeron: `value` is kept alive only while `key` is alive by
    /// some other path. The key is not kept alive by this call.
    pub fn ephemeron(&mut self, key: Handle, value: Handle) {
        let key_ok = self.is_valid(key);
        let value_ok = self.is_valid(value);
        if !key_ok || !value_ok {
            return;
        }
        if self.is_marked(key) {
            self.ephemeron_marks += usize::from(self.mark(value));
        } else {
            self.waiting.entry(key.0.index).or_default().push(value);
        }
    }
}

/// Tuning for the allocation budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// The allowance never falls below this many bytes per cycle.
    pub min_bytes_per_cycle: usize,
    /// After a full collection the allowance is this percentage of the surviving
    /// bytes, so 100 lets the heap double before the next request.
    pub growth_percent: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            min_bytes_per_cycle: 1 << 20,
            growth_percent: 100,
        }
    }
}

/// What one collection did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    /// Root seeds submitted for marking. Eden submits each rooted young
    /// cell once. Full uses the independent root registration table.
    pub root_seeds: usize,
    /// Live weak registrations tested for clearing.
    pub weak_checks: usize,
    /// Payload trace calls (includes old owners rescanned in Eden).
    pub traced_cells: usize,
    /// Distinct old owners dirtied since the previous collection and
    /// rescanned during this Eden. A full trace ignores the remembered set.
    pub remembered_scans: usize,
    /// Old owners that required conservative scanning during this Eden.
    pub conservative_scans: usize,
    /// Young survivors promoted during this collection.
    pub promoted_cells: usize,
    /// New payloads and observed positive cost deltas since the previous
    /// collection, including growth during weak processing.
    pub allocated_bytes: usize,
    /// Cost decreases on existing payloads, separate from sweeping.
    pub released_bytes: usize,
    /// Cells declared dead this cycle, even when destruction is deferred.
    pub freed_cells: usize,
    /// Payload bytes declared dead this cycle.
    pub freed_bytes: usize,
    /// Cells that survived.
    pub live_cells: usize,
    /// Bytes that survived.
    pub live_bytes: usize,
    /// Weak handles that went dead.
    pub weaks_cleared: usize,
    /// Object-layer weak references cleared during [`Trace::prune`].
    pub weak_refs_cleared: usize,
    /// Cells first marked by an ephemeron whose key was marked.
    pub ephemeron_marks: usize,
    /// Edges that named a collected or foreign cell. Nonzero means a payload kept
    /// a handle it should have pruned.
    pub stale_edges: usize,
}

/// Power-of-two nanosecond pause histogram with zero heap allocation.
///
/// Bucket `0` covers `[0, 128)` ns, bucket `k` (`1..=30`) covers
/// `[2^(k + 6), 2^(k + 7))` ns, and bucket `31` covers `>= 2^37` ns (~137 s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PauseHistogram {
    /// Total recorded pauses.
    pub count: u64,
    /// Cumulative pause duration in nanoseconds.
    pub total_ns: u64,
    /// Shortest recorded pause in nanoseconds (0 if `count == 0`).
    pub min_ns: u64,
    /// Longest recorded pause in nanoseconds (0 if `count == 0`).
    pub max_ns: u64,
    /// Log2 bucket counts.
    pub buckets: [u64; Self::BUCKETS],
}

impl Default for PauseHistogram {
    fn default() -> Self {
        Self {
            count: 0,
            total_ns: 0,
            min_ns: 0,
            max_ns: 0,
            buckets: [0; Self::BUCKETS],
        }
    }
}

impl PauseHistogram {
    /// Number of logarithmic nanosecond buckets.
    pub const BUCKETS: usize = 32;

    /// Inclusive lower bound and exclusive upper bound (or `u64::MAX` for the
    /// final overflow bucket) of bucket `index`, in nanoseconds.
    #[must_use]
    pub const fn bucket_bounds_ns(index: usize) -> (u64, u64) {
        if index == 0 {
            (0, 128)
        } else if index + 1 >= Self::BUCKETS {
            (1u64 << (Self::BUCKETS + 5), u64::MAX)
        } else {
            (1u64 << (index + 6), 1u64 << (index + 7))
        }
    }

    #[must_use]
    const fn bucket_index(duration_ns: u64) -> usize {
        if duration_ns < 128 {
            return 0;
        }
        let bit = 63 - duration_ns.leading_zeros() as usize;
        let index = bit.saturating_sub(6);
        if index >= Self::BUCKETS {
            Self::BUCKETS - 1
        } else {
            index
        }
    }

    /// Records one pause sample in nanoseconds.
    pub fn record(&mut self, duration_ns: u64) {
        if self.count == 0 {
            self.min_ns = duration_ns;
            self.max_ns = duration_ns;
        } else {
            self.min_ns = self.min_ns.min(duration_ns);
            self.max_ns = self.max_ns.max(duration_ns);
        }
        self.count = self.count.saturating_add(1);
        self.total_ns = self.total_ns.saturating_add(duration_ns);
        let bucket = Self::bucket_index(duration_ns);
        self.buckets[bucket] = self.buckets[bucket].saturating_add(1);
    }

    /// Merges another pause histogram into `self`.
    pub fn merge(&mut self, other: &Self) {
        if other.count == 0 {
            return;
        }
        if self.count == 0 {
            *self = *other;
            return;
        }
        self.min_ns = self.min_ns.min(other.min_ns);
        self.max_ns = self.max_ns.max(other.max_ns);
        self.count = self.count.saturating_add(other.count);
        self.total_ns = self.total_ns.saturating_add(other.total_ns);
        for (dst, &src) in self.buckets.iter_mut().zip(other.buckets.iter()) {
            *dst = dst.saturating_add(src);
        }
    }

    /// Arithmetic mean pause in nanoseconds, or 0 if no pauses were recorded.
    #[must_use]
    pub const fn mean_ns(&self) -> u64 {
        match self.total_ns.checked_div(self.count) {
            Some(mean) => mean,
            None => 0,
        }
    }

    /// Conservative upper bound in nanoseconds for `percentile` in `[0.0, 100.0]`,
    /// clamped to [`Self::max_ns`]. Returns `0` when empty.
    #[must_use]
    pub fn percentile_upper_ns(&self, percentile: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let p = percentile.clamp(0.0, 100.0);
        let target = ((self.count as f64) * (p / 100.0)).ceil().max(1.0) as u64;
        let mut seen = 0u64;
        for (index, &bucket_count) in self.buckets.iter().enumerate() {
            seen = seen.saturating_add(bucket_count);
            if seen >= target {
                let (_, upper) = Self::bucket_bounds_ns(index);
                return upper.min(self.max_ns);
            }
        }
        self.max_ns
    }
}

/// Cumulative managed live-count and reclamation telemetry for a [`Heap`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    /// Current live cells (excluding logically dead pending-sweep slots).
    pub live_cells: usize,
    /// Current bytes charged to live cells.
    pub live_bytes: usize,
    /// Peak live cells observed after any allocation.
    pub peak_live_cells: usize,
    /// Peak live bytes observed after any allocation or collection.
    pub peak_live_bytes: usize,
    /// Live cells allocated since the previous collection.
    pub young_cells: usize,
    /// Live cells promoted to the old generation.
    pub old_cells: usize,
    /// Registered strong roots.
    pub root_count: usize,
    /// Registered weak handles, live or dead.
    pub weak_count: usize,
    /// Total cells allocated over the heap's lifetime.
    pub total_allocated_cells: u64,
    /// Cumulative bytes allocated (initial allocations plus positive cost growth).
    pub total_allocated_bytes: u64,
    /// Completed Eden collections.
    pub eden_collections: u64,
    /// Completed full collections.
    pub full_collections: u64,
    /// Total cells declared dead across all collections.
    pub total_freed_cells: u64,
    /// Total bytes declared dead across all collections.
    pub total_freed_bytes: u64,
    /// Total young survivors promoted across all collections.
    pub total_promoted_cells: u64,
    /// Total weak handles cleared across all collections.
    pub total_weaks_cleared: u64,
    /// Total object-layer weak references cleared during [`Trace::prune`].
    pub total_weak_refs_cleared: u64,
    /// Total ephemeron value marks across all collections.
    pub total_ephemeron_marks: u64,
    /// Total stale edges encountered during tracing.
    pub total_stale_edges: u64,
    /// Duration of the most recent collection pause in nanoseconds.
    pub last_pause_ns: u64,
    /// Combined pause histogram across all collections.
    pub pauses: PauseHistogram,
    /// Pause histogram for Eden collections.
    pub eden_pauses: PauseHistogram,
    /// Pause histogram for full collections.
    pub full_pauses: PauseHistogram,
    /// Summary of the most recent collection, if any.
    pub last_collection: Option<Collection>,
}

impl Telemetry {
    /// Total completed collections (Eden plus full).
    #[must_use]
    pub const fn total_collections(&self) -> u64 {
        self.eden_collections.saturating_add(self.full_collections)
    }

    /// Combines telemetry snapshots from multiple heaps into an aggregate summary.
    pub fn merge(&mut self, other: &Self) {
        self.live_cells = self.live_cells.saturating_add(other.live_cells);
        self.live_bytes = self.live_bytes.saturating_add(other.live_bytes);
        self.peak_live_cells = self.peak_live_cells.saturating_add(other.peak_live_cells);
        self.peak_live_bytes = self.peak_live_bytes.saturating_add(other.peak_live_bytes);
        self.young_cells = self.young_cells.saturating_add(other.young_cells);
        self.old_cells = self.old_cells.saturating_add(other.old_cells);
        self.root_count = self.root_count.saturating_add(other.root_count);
        self.weak_count = self.weak_count.saturating_add(other.weak_count);
        self.total_allocated_cells = self
            .total_allocated_cells
            .saturating_add(other.total_allocated_cells);
        self.total_allocated_bytes = self
            .total_allocated_bytes
            .saturating_add(other.total_allocated_bytes);
        self.eden_collections = self.eden_collections.saturating_add(other.eden_collections);
        self.full_collections = self.full_collections.saturating_add(other.full_collections);
        self.total_freed_cells = self
            .total_freed_cells
            .saturating_add(other.total_freed_cells);
        self.total_freed_bytes = self
            .total_freed_bytes
            .saturating_add(other.total_freed_bytes);
        self.total_promoted_cells = self
            .total_promoted_cells
            .saturating_add(other.total_promoted_cells);
        self.total_weaks_cleared = self
            .total_weaks_cleared
            .saturating_add(other.total_weaks_cleared);
        self.total_weak_refs_cleared = self
            .total_weak_refs_cleared
            .saturating_add(other.total_weak_refs_cleared);
        self.total_ephemeron_marks = self
            .total_ephemeron_marks
            .saturating_add(other.total_ephemeron_marks);
        self.total_stale_edges = self
            .total_stale_edges
            .saturating_add(other.total_stale_edges);
        if other.total_collections() > 0 {
            self.last_pause_ns = other.last_pause_ns;
            self.last_collection = other.last_collection;
        }
        self.pauses.merge(&other.pauses);
        self.eden_pauses.merge(&other.eden_pauses);
        self.full_pauses.merge(&other.full_pauses);
    }
}

thread_local! {
    static TELEMETRY_CAPTURE_ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TELEMETRY_CAPTURE_SINK: std::cell::RefCell<Option<Telemetry>> = const { std::cell::RefCell::new(None) };
}

fn record_dropped_heap_telemetry(telemetry: Telemetry) {
    let _ = TELEMETRY_CAPTURE_SINK.try_with(|sink| {
        if let Ok(mut slot) = sink.try_borrow_mut() {
            match slot.as_mut() {
                Some(existing) => existing.merge(&telemetry),
                None => *slot = Some(telemetry),
            }
        }
    });
}

/// Opt-in thread-local scope that captures [`Telemetry`] from [`Heap`]
/// instances dropped while the scope is active.
///
/// Disabled execution paths only check a thread-local flag on heap drop, adding
/// no per-allocation or per-collection overhead.
pub struct TelemetryScope {
    prev_enabled: bool,
    prev_sink: Option<Telemetry>,
    finished: bool,
    _local: core::marker::PhantomData<std::rc::Rc<()>>,
}

impl TelemetryScope {
    /// Begins capturing telemetry from heaps dropped on the current thread.
    #[must_use]
    pub fn enter() -> Self {
        let prev_enabled = TELEMETRY_CAPTURE_ENABLED.with(|flag| flag.replace(true));
        let prev_sink = TELEMETRY_CAPTURE_SINK
            .with(|sink| sink.try_borrow_mut().ok().and_then(|mut slot| slot.take()));
        Self {
            prev_enabled,
            prev_sink,
            finished: false,
            _local: core::marker::PhantomData,
        }
    }

    /// Ends capture, restores any enclosing scope, and returns the aggregated
    /// telemetry captured from heaps dropped within this scope.
    #[must_use]
    pub fn finish(mut self) -> Option<Telemetry> {
        self.finished = true;
        TELEMETRY_CAPTURE_ENABLED.with(|flag| flag.set(self.prev_enabled));
        TELEMETRY_CAPTURE_SINK.with(|sink| {
            sink.try_borrow_mut()
                .ok()
                .and_then(|mut slot| std::mem::replace(&mut *slot, self.prev_sink.take()))
        })
    }
}

impl Drop for TelemetryScope {
    fn drop(&mut self) {
        if !self.finished {
            let _ = TELEMETRY_CAPTURE_ENABLED.try_with(|flag| flag.set(self.prev_enabled));
            let _ = TELEMETRY_CAPTURE_SINK.try_with(|sink| {
                if let Ok(mut slot) = sink.try_borrow_mut() {
                    *slot = self.prev_sink.take();
                }
            });
        }
    }
}

#[derive(Default, Clone, Copy)]
struct HeapMetrics {
    peak_live_cells: usize,
    peak_live_bytes: usize,
    total_allocated_cells: u64,
    total_allocated_bytes: u64,
    eden_collections: u64,
    full_collections: u64,
    total_freed_cells: u64,
    total_freed_bytes: u64,
    total_promoted_cells: u64,
    total_weaks_cleared: u64,
    total_weak_refs_cleared: u64,
    total_ephemeron_marks: u64,
    total_stale_edges: u64,
    last_pause_ns: u64,
    pauses: PauseHistogram,
    eden_pauses: PauseHistogram,
    full_pauses: PauseHistogram,
    last_collection: Option<Collection>,
}

fn bytes(total: u128) -> usize {
    total.try_into().unwrap_or(usize::MAX)
}

#[derive(Default, Clone, Copy)]
struct Costs {
    allocated: usize,
    released: usize,
    since_full: usize,
}

impl Costs {
    fn update(&mut self, live: &mut u128, old: usize, new: usize) {
        *live = *live - old as u128 + new as u128;
        let growth = new.saturating_sub(old);
        self.since_full = self.since_full.saturating_add(growth);
        self.allocated = self.allocated.saturating_add(growth);
        self.released = self.released.saturating_add(old.saturating_sub(new));
    }

    fn refresh<T: Trace>(&mut self, live: &mut u128, cell: &mut Cell<T>) {
        let new = cell.value.cost();
        self.update(live, cell.cost, new);
        cell.cost = new;
    }
}

enum WeakState {
    Live(Handle),
    Dead,
}

/// The heap. See the module documentation for the model and its limits.
pub struct Heap<T: Trace> {
    id: u32,
    config: Config,
    cells: Slab<Cell<T>>,
    sweep: Sweeper,
    slot_limit: usize,
    // Between collections the marks are exactly the old generation.
    // Eden only adds marks. Full clears the marks and starts from roots.
    marks: Vec<u32>,
    // Reusable mark stack across collections to avoid per-GC reallocation.
    work: Vec<u32>,
    // Slots cannot be recycled until sweep. Each non-clean slot is on
    // exactly one list, rebuilt on promotion or a full trace.
    young: Vec<u32>,
    remembered: Vec<u32>,
    conservative: Vec<u32>,
    roots: Slab<Handle>,
    weaks: Slab<WeakState>,
    // Weak handles never retarget. Remove released slots before reuse.
    young_weaks: std::collections::BTreeSet<u32>,
    // u32 slots times usize per slot fits in u128, even when the public
    // byte counts saturate. Removing a large cell must undo saturation.
    live_bytes: u128,
    pending_cost: Option<u32>,
    costs: Costs,
    /// Live bytes reported at the most recent collection. Zero before the
    /// first one, matching `VM::heap.size()` in the pinned shell.
    reported_bytes: usize,
    allowance: usize,
    collections: u64,
    metrics: HeapMetrics,
}

impl<T: Trace> Default for Heap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Trace> Heap<T> {
    /// An empty heap with the default [`Config`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(Config::default())
    }

    /// An empty heap with the given budget.
    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self::with_slot_limit(config, usize::MAX)
    }

    /// Limit the physical cell slots (including permanently retired slots).
    /// Root and weak handle tables are independent. This does not cap payload bytes.
    #[must_use]
    pub fn with_slot_limit(config: Config, slot_limit: usize) -> Self {
        Self {
            id: NEXT_HEAP_ID.fetch_add(1, Ordering::Relaxed),
            config,
            cells: Slab::new(),
            sweep: Sweeper::default(),
            slot_limit,
            marks: Vec::new(),
            work: Vec::new(),
            young: Vec::new(),
            remembered: Vec::new(),
            conservative: Vec::new(),
            roots: Slab::new(),
            weaks: Slab::new(),
            young_weaks: Default::default(),
            live_bytes: 0,
            pending_cost: None,
            costs: Costs::default(),
            reported_bytes: 0,
            allowance: config.min_bytes_per_cycle,
            collections: 0,
            metrics: HeapMetrics::default(),
        }
    }

    pub(crate) const fn id(&self) -> u32 {
        self.id
    }

    fn cell(&self, key: Key) -> Result<&Cell<T>, HeapError> {
        if key.heap != self.id {
            return Err(HeapError::WrongHeap);
        }
        self.cells
            .get(key.index, key.generation)
            .filter(|c| c.age != Age::Pending)
            .ok_or(HeapError::StaleHandle)
    }

    /// Never starts a trace. Before growing the slab, reclaim at most one
    /// already-dead cell. A final-generation slot is retired instead of
    /// reused. At the slot limit this may return Exhausted with more work
    /// pending, in which case the caller can step and retry.
    pub fn alloc(&mut self, value: T) -> Result<Handle, HeapError> {
        if self.cells.free.is_empty() && self.sweep.pending != 0 {
            self.sweep.assists = self.sweep.assists.saturating_add(1);
            self.sweep_step(1);
        }
        let reuse = !self.cells.free.is_empty();
        if !reuse && self.cells.entries.len() >= self.slot_limit {
            return Err(HeapError::Exhausted);
        }
        let cost = value.cost();
        let (index, generation) = self.cells.insert(Cell {
            value,
            cost,
            age: Age::Young,
            roots: 0,
        })?;
        if reuse {
            self.sweep.reused = self.sweep.reused.saturating_add(1);
        }
        self.young.push(index);
        if self.marks.len() < self.cells.entries.len() {
            self.marks.push(0);
        }
        self.costs.update(&mut self.live_bytes, 0, cost);
        self.metrics.total_allocated_cells = self.metrics.total_allocated_cells.saturating_add(1);
        self.metrics.peak_live_cells = self.metrics.peak_live_cells.max(self.len());
        self.metrics.peak_live_bytes = self.metrics.peak_live_bytes.max(bytes(self.live_bytes));
        Ok(Handle(Key {
            heap: self.id,
            index,
            generation,
        }))
    }

    /// The payload of a live cell.
    pub fn get(&self, handle: Handle) -> Result<&T, HeapError> {
        self.cell(handle.0).map(|cell| &cell.value)
    }

    /// Record a potential owner mutation before publishing new edges.
    /// A safepoint must not intervene between this barrier and the store.
    /// Repeated writes coalesce. A dirty cell is never a full-GC root.
    pub fn write_barrier(&mut self, owner: Handle) -> Result<(), HeapError> {
        if self.cell(owner.0)?.age == Age::Clean {
            let index = owner.index();
            self.remembered.push(index);
            self.cells.entries[index as usize]
                .value
                .as_mut()
                .unwrap()
                .age = Age::Remembered;
        }
        Ok(())
    }

    /// Conservatively remember the owner before lending mutable access.
    /// No collection can run during the borrow, even on an unwinding write.
    pub fn get_mut(&mut self, handle: Handle) -> Result<&mut T, HeapError> {
        self.write_barrier(handle)?;
        self.finish_write();
        let key = handle.0;
        self.pending_cost = Some(key.index);
        let cell = self.cells.get_mut(key.index, key.generation);
        cell.map(|c| &mut c.value).ok_or(HeapError::StaleHandle)
    }

    /// Runs `f` with mutable access to a live cell in a single lookup,
    /// recording the generational write barrier and settling cost updates.
    /// If `f` unwinds, `pending_cost` remains armed so the next operation
    /// reconciles the cell's cost identically to [`Self::get_mut`].
    pub(crate) fn write<R>(
        &mut self,
        handle: Handle,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, HeapError> {
        let key = handle.0;
        if key.heap != self.id {
            return Err(HeapError::WrongHeap);
        }
        if self.pending_cost.is_some() {
            self.finish_write();
        }
        let cell = self
            .cells
            .get_mut(key.index, key.generation)
            .filter(|c| c.age != Age::Pending)
            .ok_or(HeapError::StaleHandle)?;
        if cell.age == Age::Clean {
            self.remembered.push(key.index);
            cell.age = Age::Remembered;
        }
        self.pending_cost = Some(key.index);
        let result = f(&mut cell.value);
        let new_cost = cell.value.cost();
        let old_cost = cell.cost;
        cell.cost = new_cost;
        self.pending_cost = None;
        if new_cost != old_cost {
            self.costs.update(&mut self.live_bytes, old_cost, new_cost);
        }
        Ok(result)
    }

    // get_mut returns a plain &mut T. Only one such borrow can be
    // outstanding. Settle it before another write or any sweep, including
    // after an unwinding VM writer. Shared queries preview the same delta.
    pub(crate) fn finish_write(&mut self) {
        if let Some(index) = self.pending_cost.take()
            && let Some(entry) = self.cells.entries.get_mut(index as usize)
            && let Some(cell) = entry.value.as_mut()
        {
            self.costs.refresh(&mut self.live_bytes, cell);
        }
    }

    fn current_costs(&self) -> (u128, Costs) {
        let mut total = self.live_bytes;
        let mut costs = self.costs;
        let mut charge = |cell: &Cell<T>| costs.update(&mut total, cell.cost, cell.value.cost());
        if !T::TRACKED_COST {
            for (_, _, cell) in self.cells.iter() {
                if cell.age != Age::Pending {
                    charge(cell);
                }
            }
        } else if let Some(index) = self.pending_cost {
            charge(self.cells.entries[index as usize].value.as_ref().unwrap());
        }
        (total, costs)
    }

    /// Whether `handle` names a live cell of this heap.
    #[must_use]
    pub fn contains(&self, handle: Handle) -> bool {
        self.cell(handle.0).is_ok()
    }

    /// Registers a strong root for a live cell. Each call is a separate
    /// registration, released separately.
    pub fn add_root(&mut self, handle: Handle) -> Result<RootId, HeapError> {
        self.cell(handle.0)?;
        let (index, generation) = self.roots.insert(handle)?;
        self.cells.entries[handle.index() as usize]
            .value
            .as_mut()
            .unwrap()
            .roots += 1;
        Ok(RootId(Key {
            heap: self.id,
            index,
            generation,
        }))
    }

    /// The cell a root protects.
    pub fn root_target(&self, root: RootId) -> Result<Handle, HeapError> {
        if root.0.heap != self.id {
            return Err(HeapError::WrongHeap);
        }
        let target = self.roots.get(root.0.index, root.0.generation);
        target.copied().ok_or(HeapError::StaleRoot)
    }

    /// Releases a root. A second release, or one with a stale id, is an error.
    pub fn remove_root(&mut self, root: RootId) -> Result<(), HeapError> {
        let target = self.root_target(root)?;
        self.cells.entries[target.index() as usize]
            .value
            .as_mut()
            .unwrap()
            .roots -= 1;
        self.roots.remove(root.0.index, root.0.generation);
        Ok(())
    }

    /// Registers a weak handle. It does not keep the cell alive.
    pub fn new_weak(&mut self, handle: Handle) -> Result<WeakId, HeapError> {
        let young = self.cell(handle.0)?.age == Age::Young;
        let (index, generation) = self.weaks.insert(WeakState::Live(handle))?;
        if young {
            self.young_weaks.insert(index);
        }
        Ok(WeakId(Key {
            heap: self.id,
            index,
            generation,
        }))
    }

    /// The target of a weak handle, or `None` once a collection found it dead.
    pub fn weak_get(&self, weak: WeakId) -> Result<Option<Handle>, HeapError> {
        match self.weaks.get(weak.0.index, weak.0.generation) {
            _ if weak.0.heap != self.id => Err(HeapError::WrongHeap),
            Some(WeakState::Live(handle)) => Ok(Some(*handle)),
            Some(WeakState::Dead) => Ok(None),
            None => Err(HeapError::StaleWeak),
        }
    }

    /// Releases a weak handle, live or dead.
    pub fn release_weak(&mut self, weak: WeakId) -> Result<(), HeapError> {
        self.weak_get(weak)?;
        self.young_weaks.remove(&weak.0.index);
        self.weaks.remove(weak.0.index, weak.0.generation);
        Ok(())
    }

    /// Whether bytes allocated since the last full collection exceed the allowance.
    #[must_use]
    pub fn should_collect(&self) -> bool {
        self.allocated_since_collect() > self.allowance
    }

    /// Collects if the budget is exhausted. Call only at a safepoint.
    pub fn collect_if_needed(&mut self) -> Option<Collection> {
        self.should_collect().then(|| self.collect())
    }

    /// Runs a full stop-the-world collection.
    pub fn collect(&mut self) -> Collection {
        self.collect_scope(CollectionScope::Full)
    }

    /// Collects the young generation. Survivors of either kind of collection
    /// are promoted until the next full collection can reclaim them.
    pub fn collect_eden(&mut self) -> Collection {
        self.collect_scope(CollectionScope::Eden)
    }

    pub(crate) fn collect_scope(&mut self, scope: CollectionScope) -> Collection {
        self.finish_sweep();
        self.collect_recording(scope, &mut None, false)
    }

    /// A small exact death list lets the interpreter remove weak metadata
    /// by key. Larger batches fall back to the ordinary liveness scan.
    pub(crate) fn eden_deaths(&mut self) -> (Collection, Option<Vec<Handle>>) {
        self.finish_sweep();
        let mut deaths = Some(Vec::new());
        let report = self.collect_recording(CollectionScope::Eden, &mut deaths, false);
        (report, deaths)
    }

    fn collect_recording(
        &mut self,
        scope: CollectionScope,
        deaths: &mut Option<Vec<Handle>>,
        defer: bool,
    ) -> Collection {
        let started = std::time::Instant::now();
        let before = self.len();
        self.finish_write();
        if !T::TRACKED_COST {
            for (_, _, cell) in self.cells.iter_mut() {
                if cell.age != Age::Pending {
                    self.costs.refresh(&mut self.live_bytes, cell);
                }
            }
        }
        self.metrics.peak_live_cells = self.metrics.peak_live_cells.max(before);
        self.metrics.peak_live_bytes = self.metrics.peak_live_bytes.max(bytes(self.live_bytes));
        let mut report = Collection::default();
        let mut work = std::mem::take(&mut self.work);
        work.clear();
        match scope {
            CollectionScope::Full => self.marks.fill(0),
            CollectionScope::Eden => {
                // Already marked old owners need a trace even if no root
                // reaches them. A clean old root needs no work at all.
                work.extend_from_slice(&self.remembered);
                work.extend_from_slice(&self.conservative);
                report.remembered_scans = self.remembered.len();
                report.conservative_scans = self.conservative.len();
            }
        }
        let mut waiting = HashMap::new();
        let mut tracer = Tracer {
            heap: self.id,
            cells: &self.cells,
            marks: &mut self.marks,
            work: &mut work,
            waiting: &mut waiting,
            stale_edges: 0,
            ephemeron_marks: 0,
        };
        match scope {
            CollectionScope::Full => {
                report.root_seeds = self.roots.len;
                for (_, _, &root) in self.roots.iter() {
                    tracer.visit(root);
                }
            }
            CollectionScope::Eden => {
                for &index in &self.young {
                    let entry = &self.cells.entries[index as usize];
                    if entry.value.as_ref().is_some_and(|cell| cell.roots != 0) {
                        report.root_seeds += 1;
                        tracer.visit_slot(index, entry.generation);
                    }
                }
            }
        }
        let cells = tracer.cells;
        let mut invalid = std::collections::HashSet::new();
        while let Some(index) = tracer.work.pop() {
            // A key being processed releases the ephemeron values that waited on it.
            if !tracer.waiting.is_empty()
                && let Some(values) = tracer.waiting.remove(&index)
            {
                for value in values {
                    tracer.ephemeron_marks += usize::from(tracer.mark(value));
                }
            }
            if let Some(entry) = cells.entries.get(index as usize)
                && let Some(cell) = &entry.value
            {
                report.traced_cells += 1;
                let prior = tracer.stale_edges;
                cell.value.trace(&mut tracer);
                // Slot-only identities (e.g. symbol keys) may become
                // resolvable later. Never cache a failed validation.
                if prior != tracer.stale_edges {
                    invalid.insert(index);
                }
            }
        }
        let (stale_edges, ephemeron_marks) = (tracer.stale_edges, tracer.ephemeron_marks);
        self.work = work;

        // Weak processing, after marking has reached its fixpoint.
        let marks = &self.marks;
        let mut check = |weak: &mut WeakState| {
            if let WeakState::Live(target) = weak {
                report.weak_checks += 1;
                if marks[target.0.index as usize] != target.0.generation {
                    *weak = WeakState::Dead;
                    report.weaks_cleared += 1;
                }
            }
        };
        match scope {
            CollectionScope::Full => {
                for (_, _, weak) in self.weaks.iter_mut() {
                    check(weak);
                }
            }
            CollectionScope::Eden => {
                for &index in &self.young_weaks {
                    check(self.weaks.entries[index as usize].value.as_mut().unwrap());
                }
            }
        }
        self.young_weaks.clear();

        let live = Liveness {
            heap: self.id,
            marks: &self.marks,
            weak_refs_cleared: std::cell::Cell::new(0),
        };
        // Prune only after the ephemeron fixed point, before dropping any
        // payloads. A survivor that acquired a shared edge provider must
        // join the conservative list even if it was previously clean.
        let has_invalid = !invalid.is_empty();
        let mut freed = 0u128;
        let mut prune = |index: u32, cell: &mut Cell<T>| {
            if marks[index as usize] == 0 {
                return false;
            }
            report.promoted_cells += usize::from(cell.age == Age::Young);
            if cell.value.needs_prune() {
                cell.value.prune(&live);
                self.costs.refresh(&mut self.live_bytes, cell);
            }
            cell.age = if cell.value.can_skip_eden() && (!has_invalid || !invalid.contains(&index))
            {
                Age::Clean
            } else {
                Age::Conservative
            };
            cell.age == Age::Conservative
        };
        match scope {
            CollectionScope::Full => {
                self.conservative.clear();
                if defer {
                    for (index, _, cell) in self.cells.iter_mut() {
                        if cell.age == Age::Pending {
                            continue;
                        }
                        if marks[index as usize] == 0 {
                            freed += self.sweep.enqueue(index, cell);
                        } else if prune(index, cell) {
                            self.conservative.push(index);
                        }
                    }
                } else {
                    for (index, &mark) in marks.iter().enumerate() {
                        let dead = match self.cells.entries[index].value.as_mut() {
                            None => false,
                            Some(cell) if cell.age == Age::Pending => false,
                            Some(cell) if mark == 0 => {
                                freed += cell.cost as u128;
                                true
                            }
                            Some(cell) => {
                                if prune(index as u32, cell) {
                                    self.conservative.push(index as u32);
                                }
                                false
                            }
                        };
                        if dead {
                            self.cells.take(index as u32);
                        }
                    }
                }
            }
            CollectionScope::Eden => {
                self.conservative.retain(|&index| {
                    prune(
                        index,
                        self.cells.entries[index as usize].value.as_mut().unwrap(),
                    )
                });
                for &index in self.young.iter().chain(&self.remembered) {
                    let cell = self.cells.entries[index as usize].value.as_mut().unwrap();
                    if prune(index, cell) {
                        self.conservative.push(index);
                    }
                }
                for &index in &self.young {
                    if marks[index as usize] == 0 {
                        if let Some(batch) = deaths {
                            if batch.len() == 128 {
                                *deaths = None;
                            } else {
                                batch.push(Handle(Key {
                                    heap: self.id,
                                    index,
                                    generation: self.cells.entries[index as usize].generation,
                                }));
                            }
                        }
                        if defer {
                            let cell = self.cells.entries[index as usize].value.as_mut().unwrap();
                            freed += self.sweep.enqueue(index, cell);
                        } else {
                            freed += self.cells.take(index).unwrap().cost as u128;
                        }
                    }
                }
            }
        }
        let weak_refs_cleared = live.weak_refs_cleared.get();
        if defer {
            // Reserve during the stop-the-world phase, never while ticking
            // a slice. No other path publishes free cells while pending.
            self.cells.free.reserve(self.sweep.queue.len());
        }
        self.young.clear();
        self.remembered.clear();
        self.live_bytes -= freed;
        self.reported_bytes = self.live_bytes();
        let costs = std::mem::take(&mut self.costs);
        // Eden never postpones an automatic full collection.
        if scope == CollectionScope::Full {
            self.allowance = self.config.min_bytes_per_cycle.max(bytes(
                self.live_bytes
                    .saturating_mul(self.config.growth_percent as u128)
                    / 100,
            ));
        } else {
            self.costs.since_full = costs.since_full;
        }
        self.collections += 1;
        let summary = Collection {
            allocated_bytes: costs.allocated,
            released_bytes: costs.released,
            freed_cells: before - self.len(),
            freed_bytes: bytes(freed),
            live_cells: self.len(),
            live_bytes: bytes(self.live_bytes),
            weak_refs_cleared,
            ephemeron_marks,
            stale_edges,
            ..report
        };
        let pause_ns = started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        self.metrics.last_pause_ns = pause_ns;
        self.metrics.pauses.record(pause_ns);
        match scope {
            CollectionScope::Eden => {
                self.metrics.eden_collections = self.metrics.eden_collections.saturating_add(1);
                self.metrics.eden_pauses.record(pause_ns);
            }
            CollectionScope::Full => {
                self.metrics.full_collections = self.metrics.full_collections.saturating_add(1);
                self.metrics.full_pauses.record(pause_ns);
            }
        }
        self.metrics.total_allocated_bytes = self
            .metrics
            .total_allocated_bytes
            .saturating_add(costs.allocated as u64);
        self.metrics.peak_live_cells = self.metrics.peak_live_cells.max(summary.live_cells);
        self.metrics.peak_live_bytes = self.metrics.peak_live_bytes.max(summary.live_bytes);
        self.metrics.total_freed_cells = self
            .metrics
            .total_freed_cells
            .saturating_add(summary.freed_cells as u64);
        self.metrics.total_freed_bytes = self
            .metrics
            .total_freed_bytes
            .saturating_add(summary.freed_bytes as u64);
        self.metrics.total_promoted_cells = self
            .metrics
            .total_promoted_cells
            .saturating_add(summary.promoted_cells as u64);
        self.metrics.total_weaks_cleared = self
            .metrics
            .total_weaks_cleared
            .saturating_add(summary.weaks_cleared as u64);
        self.metrics.total_weak_refs_cleared = self
            .metrics
            .total_weak_refs_cleared
            .saturating_add(summary.weak_refs_cleared as u64);
        self.metrics.total_ephemeron_marks = self
            .metrics
            .total_ephemeron_marks
            .saturating_add(summary.ephemeron_marks as u64);
        self.metrics.total_stale_edges = self
            .metrics
            .total_stale_edges
            .saturating_add(summary.stale_edges as u64);
        self.metrics.last_collection = Some(summary);
        if crate::observability::is_gc_enabled() {
            crate::observability::emit(crate::observability::Event::Gc {
                scope,
                pause_ns,
                live_cells: summary.live_cells,
                live_bytes: summary.live_bytes,
                freed_cells: summary.freed_cells,
                freed_bytes: summary.freed_bytes,
                weaks_cleared: summary.weaks_cleared,
                weak_refs_cleared: summary.weak_refs_cleared,
                ephemeron_marks: summary.ephemeron_marks,
            });
        }
        summary
    }

    /// Number of live cells.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.cells.len - self.sweep.pending
    }

    /// Whether the heap has no live cells.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes charged to live cells.
    #[must_use]
    pub fn live_bytes(&self) -> usize {
        bytes(self.current_costs().0)
    }

    /// Bytes reported by `gcHeapSize()`: the live bytes seen by the most
    /// recent collection, or zero before the first one.
    #[must_use]
    pub const fn reported_bytes(&self) -> usize {
        self.reported_bytes
    }

    /// Bytes allocated since the last full collection.
    #[must_use]
    pub fn allocated_since_collect(&self) -> usize {
        self.current_costs().1.since_full
    }

    /// Bytes that may be allocated per cycle before [`Self::should_collect`] is true.
    #[must_use]
    pub const fn allowance(&self) -> usize {
        self.allowance
    }

    /// Completed collections.
    #[must_use]
    pub const fn collections(&self) -> u64 {
        self.collections
    }

    /// Registered strong roots.
    #[must_use]
    pub const fn root_count(&self) -> usize {
        self.roots.len
    }

    /// Registered weak handles, live or dead.
    #[must_use]
    pub const fn weak_count(&self) -> usize {
        self.weaks.len
    }

    /// Cell slots that exhausted their generations and will never be reused.
    #[must_use]
    pub fn retired_slots(&self) -> usize {
        self.cells.retired()
    }

    /// Snapshot of managed live counts and cumulative reclamation telemetry.
    #[must_use]
    pub fn telemetry(&self) -> Telemetry {
        let live_cells = self.len();
        let (live_total, current_costs) = self.current_costs();
        let live_bytes = bytes(live_total);
        let young_cells = self.young.len();
        Telemetry {
            live_cells,
            live_bytes,
            peak_live_cells: self.metrics.peak_live_cells.max(live_cells),
            peak_live_bytes: self.metrics.peak_live_bytes.max(live_bytes),
            young_cells,
            old_cells: live_cells.saturating_sub(young_cells),
            root_count: self.roots.len,
            weak_count: self.weaks.len,
            total_allocated_cells: self.metrics.total_allocated_cells,
            total_allocated_bytes: self
                .metrics
                .total_allocated_bytes
                .saturating_add(current_costs.allocated as u64),
            eden_collections: self.metrics.eden_collections,
            full_collections: self.metrics.full_collections,
            total_freed_cells: self.metrics.total_freed_cells,
            total_freed_bytes: self.metrics.total_freed_bytes,
            total_promoted_cells: self.metrics.total_promoted_cells,
            total_weaks_cleared: self.metrics.total_weaks_cleared,
            total_weak_refs_cleared: self.metrics.total_weak_refs_cleared,
            total_ephemeron_marks: self.metrics.total_ephemeron_marks,
            total_stale_edges: self.metrics.total_stale_edges,
            last_pause_ns: self.metrics.last_pause_ns,
            pauses: self.metrics.pauses,
            eden_pauses: self.metrics.eden_pauses,
            full_pauses: self.metrics.full_pauses,
            last_collection: self.metrics.last_collection,
        }
    }

    /// Checks the structural invariants that must hold between collections.
    pub fn verify(&self) -> Result<(), &'static str> {
        if self.sweep.pending != self.sweep.queue.len() {
            return Err("pending count mismatch");
        }
        if !self.cells.is_consistent() || !self.roots.is_consistent() || !self.weaks.is_consistent()
        {
            return Err("slab bookkeeping is inconsistent");
        }
        if self.marks.len() != self.cells.entries.len() {
            return Err("mark table size does not match the slab");
        }
        let mut ages = vec![Age::Clean; self.marks.len()];
        let mut pending_bytes = 0;
        for &index in &self.sweep.queue {
            let Some(cell) = self
                .cells
                .entries
                .get(index as usize)
                .and_then(|e| e.value.as_ref())
            else {
                return Err("sweep queue contains an empty slot");
            };
            if ages[index as usize] != Age::Clean || cell.roots != 0 {
                return Err("duplicate or rooted pending slot");
            }
            ages[index as usize] = Age::Pending;
            pending_bytes += cell.cost as u128;
        }
        if pending_bytes != self.sweep.pending_bytes {
            return Err("pending byte count does not match sweep queue");
        }
        for (list, age) in [
            (&self.young, Age::Young),
            (&self.remembered, Age::Remembered),
            (&self.conservative, Age::Conservative),
        ] {
            for &index in list {
                let Some(slot) = ages.get_mut(index as usize) else {
                    return Err("invalid generation list index");
                };
                if *slot != Age::Clean {
                    return Err("duplicate generation list entry");
                }
                *slot = age;
            }
        }
        for (index, entry) in self.cells.entries.iter().enumerate() {
            let expected = if let Some(cell) = &entry.value {
                if cell.age != ages[index] {
                    return Err("generation list missing owner");
                }
                if matches!(cell.age, Age::Young | Age::Pending) {
                    0
                } else {
                    entry.generation
                }
            } else {
                if ages[index] != Age::Clean {
                    return Err("dead cell on generation list");
                }
                0
            };
            if self.marks[index] != expected {
                return Err("mark does not match tenured generation");
            }
        }
        let bytes = self
            .cells
            .iter()
            .filter(|(_, _, c)| c.age != Age::Pending)
            .map(|(_, _, c)| c.cost as u128)
            .sum::<u128>();
        if bytes != self.live_bytes {
            return Err("live byte count does not match the cells");
        }
        let valid = |h: &Handle| self.contains(*h);
        if !self.roots.iter().all(|(_, _, h)| valid(h)) {
            return Err("a root names a dead cell");
        }
        let mut counts = vec![0usize; self.marks.len()];
        for (_, _, target) in self.roots.iter() {
            counts[target.index() as usize] += 1;
        }
        if self
            .cells
            .iter()
            .any(|(i, _, c)| c.roots != counts[i as usize])
        {
            return Err("root counts disagree with registrations");
        }
        let weak_ok = self.weaks.iter().all(|(_, _, w)| match w {
            WeakState::Live(h) => valid(h),
            WeakState::Dead => true,
        });
        if !weak_ok {
            return Err("a live weak handle names a dead cell");
        }
        let young_weaks = self.weaks.iter().filter_map(|(index, _, weak)| match weak {
            WeakState::Live(h) if ages[h.index() as usize] == Age::Young => Some(index),
            _ => None,
        });
        if !young_weaks.eq(self.young_weaks.iter().copied()) {
            return Err("young weak registration mismatch");
        }
        Ok(())
    }
}

impl<T: Trace> Heap<T> {
    fn record_telemetry_on_drop(&self) {
        if TELEMETRY_CAPTURE_ENABLED
            .try_with(std::cell::Cell::get)
            .unwrap_or(false)
        {
            record_dropped_heap_telemetry(self.telemetry());
        }
    }
}

#[cfg(test)]
mod tests;
