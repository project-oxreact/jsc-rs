// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from the typed array fast paths of WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp (`emitIntTypedArrayGetByVal`,
//     `emitFloatTypedArrayGetByVal` and the put counterparts)
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! The host side of typed array access in generated code.
//!
//! A block that reads or writes typed array elements gets a [`TypedPlan`] when it is compiled.
//! At every native entry [`TypedPlan::enter`] looks at the frame, finds the views in it that may
//! be windowed (see `interpreter::object::typed::window`) and builds the table generated code
//! reads: one descriptor per cell word that is such a view, and an image of the range of each
//! fixed buffer that those views' windows cover. A window is the part of a view generated code is
//! likely to touch: all of a small view, and for a large one a span of elements around where the
//! last native run was working, which grows each time an access misses it. The base of an
//! access is usually a temporary the block copied from an argument
//! a moment before, so descriptors are found by the cell word itself, not by a register:
//! generated code scans the few descriptors for the word it holds. It touches an element only
//! after it has found one, checked that the key is an Int32 below the view's length, and that
//! the element type is one it converts exactly. An index outside the window, though inside the
//! view, leaves for the host like any other miss: the window is a copy of part of the buffer, and
//! the buffer itself is always right. Everything else leaves for the host at that instruction, as
//! it did before windows existed.
//!
//! Generated code records, per descriptor, the index it last tried and the range of elements it
//! stored. [`Windows::leave`] runs after every exit, the budget exit and a slow exit included, and
//! gives each image the bytes of that range, and no others, before anything can look at the
//! buffer; the last index placed the next entry's window.
//!
//! Copying costs, so a plan watches what its windows earn: a block whose entries do few typed
//! accesses (because it leaves at every call, say) stops getting windows for a while, backing off
//! longer each time it is still not worth it.

use super::function::EntryKind;
use crate::buffers::{BlockShape, ElementType};
use crate::interpreter::RuntimeValue;
use crate::interpreter::typed_access::{
    BufferImage, MAX_SPARSE_BYTES, Typed, ViewMember, WindowView, view_member_load, window_view,
};
use std::cell::{Cell, RefCell};

/// Words before the first descriptor: loads, stores and member reads generated code counted,
/// and the number of descriptors.
pub(super) const HEADER_WORDS: usize = 4;
pub(super) const COUNTER_LOADS: i32 = 0;
pub(super) const COUNTER_STORES: i32 = 8;
pub(super) const COUNTER_MEMBERS: i32 = 16;
pub(super) const DESCRIPTOR_COUNT: i32 = 24;

/// Words of one descriptor, and what each holds.
const DESCRIPTOR_WORDS: usize = 15;
/// The cell word of the view.
pub(super) const D_CELL: i32 = 0;
/// The address of the element at `D_FIRST`.
pub(super) const D_DATA: i32 = 8;
/// The first element index the window covers, and how many elements it covers.
pub(super) const D_FIRST: i32 = 16;
pub(super) const D_COUNT: i32 = 24;
pub(super) const D_KIND: i32 = 32;
/// The length, byte length and byte offset of the whole view.
pub(super) const D_LENGTH: i32 = 40;
pub(super) const D_BYTE_LENGTH: i32 = 48;
pub(super) const D_BYTE_OFFSET: i32 = 56;
pub(super) const D_MEMBERS: i32 = 64;
/// The range of window-relative element indices stored to, `[lo, hi)`; empty when `lo >= hi`.
pub(super) const D_DIRTY_LO: i32 = 72;
pub(super) const D_DIRTY_HI: i32 = 80;
/// The last index (not window-relative) an access tried, or [`NO_HINT`].
pub(super) const D_HINT: i32 = 88;
/// How many accesses passed the window check, which is the work the window did.
pub(super) const D_USES: i32 = 96;
/// Zero for a window of consecutive elements. Otherwise the window holds one element of every
/// this many, from `D_FIRST` on: element `D_FIRST + q * D_PITCH` is slot `q`, and an index that
/// is between two of them is outside the window.
pub(super) const D_PITCH: i32 = 104;
/// The index the access before the last one tried, or [`NO_HINT`]: the last two say how far a
/// loop steps, which is how the next entry knows to ask for a window of every so many.
pub(super) const D_PREV: i32 = 112;

/// The byte offset of the first descriptor and the bytes between descriptors.
pub(super) const FIRST_DESCRIPTOR: i32 = (HEADER_WORDS * 8) as i32;
pub(super) const DESCRIPTOR_STRIDE: i32 = (DESCRIPTOR_WORDS * 8) as i32;

const NO_HINT: u64 = u64::MAX;

/// The most descriptors one entry has, the most buffers, the most bytes one buffer's image
/// holds and the most all images hold.
const MAX_DESCRIPTORS: usize = 8;
const MAX_IMAGES: usize = 6;
const MAX_IMAGE_BYTES: usize = 1 << 15;
const MAX_TOTAL_BYTES: usize = 1 << 16;
/// The bytes of a view a window covers before an access has missed it, and the most it grows to.
const START_SPAN_BYTES: u32 = 1 << 10;
const MAX_SPAN_BYTES: u32 = 1 << 15;
/// Window starts are multiples of this many elements, so a window begins on a cache line.
const ALIGN_ELEMENTS: usize = 64;

/// The farthest apart two accesses of a stride may be, in elements, for a window of runs: the
/// division generated code makes is 32 bits wide, and a stride this far has too few runs in any
/// view a window could cover to pay for one.
const MAX_PITCH: u64 = 1 << 20;
/// The fewest runs a window of runs has. Fewer answer too few accesses for the handoff that
/// ends them, and the host does those loads itself.
const MIN_RUNS: usize = 16;
/// What the tier's measured costs are, in nanoseconds: an entry (building the windows, running
/// generated code until it leaves and giving the images back), a byte of a dense copy, one run
/// of a gather (a copy of its own and the loop around it), and the division a window of runs
/// makes at each access. They only choose between windows, which cannot change what code
/// computes, and `bytes_copied` and the window counters show what a choice cost.
///
/// The copy and the run were timed as `Vec` copies (a dense 1 to 32 KiB copy at 0.017 ns a byte,
/// 8 to 16 bytes gathered from 56 to 64 bytes apart at 1.8 ns a run). The division is a 32-bit
/// `div`: 0.75 ns when divisions overlap and 4.3 ns when each waits for the last, and the
/// accesses of different iterations overlap, so it is priced between them. The entry is the
/// cost of a fill and a leave, the host answering an access that misses being about a
/// microsecond by itself.
const COST_ENTRY_NS: f64 = 4000.0;
const COST_COPY_BYTE_NS: f64 = 0.017;
const COST_RUN_NS: f64 = 1.8;
const COST_DIVISION_NS: f64 = 2.0;
/// A window of runs must be this much cheaper per access than the dense one to be chosen, so
/// that an estimate off by a little keeps the window that has the simpler guard.
const RUNS_MARGIN: f64 = 1.25;
/// What one run of a gather costs, in bytes of a dense copy, for the judge that weighs the bytes
/// a window read against the accesses it answered.
const RUN_COST_BYTES: u64 = 104;

/// Entries in a row that find no view before the plan stops looking for a while.
const EMPTY_AFTER: u32 = 4;
/// Consecutive `PropertyResume` empty entries tolerated once a block has windowed a view.
/// Exceeds a single leaf call's property resumes while ensuring a hot loop whose buffer detaches
/// mid-loop still backs off instead of scanning the frame indefinitely.
const RESUME_EMPTY_AFTER: u32 = 16;
/// Entries watched before the plan judges what its windows earn, and before one view's window
/// is judged on what it earned for that view alone.
const JUDGE_AFTER: u32 = 16;
const JUDGE_VIEW_AFTER: u32 = 8;
/// The longest a plan goes without windows before it tries again.
const MAX_BACKOFF: u32 = 4096;

/// Whether a window of `runs` runs, each `pitch` elements of `size` bytes after the one before,
/// answers an access for less than a dense window of `dense` elements does, at the sizes the two
/// windows come to: what an entry costs, and what the copy costs, shared among the accesses the
/// window answers, and for the runs the division at each access. A window whose bytes the last
/// entry kept costs no copy. The windows are priced each as they would be filled: it is the
/// plan's `uses >= entries + bytes / 1024` judge that mutes a window that does not pay in fact.
fn runs_pay(
    pitch: usize,
    size: usize,
    dense: usize,
    runs: usize,
    dense_kept: bool,
    runs_kept: bool,
) -> bool {
    if runs < MIN_RUNS || pitch < 2 {
        return false;
    }
    let dense_copy = if dense_kept {
        0.0
    } else {
        (dense * size) as f64 * COST_COPY_BYTE_NS
    };
    let dense_uses = (dense / pitch).max(1) as f64;
    let dense_cost = (COST_ENTRY_NS + dense_copy) / dense_uses;
    let runs_copy = if runs_kept {
        0.0
    } else {
        runs as f64 * (COST_RUN_NS + size as f64 * COST_COPY_BYTE_NS)
    };
    let runs_cost = (COST_ENTRY_NS + runs_copy) / runs as f64 + COST_DIVISION_NS;
    runs_cost * RUNS_MARGIN < dense_cost
}

/// The code generated code switches on for an element type, or `None` for one it leaves to the
/// host.
pub(super) const fn kind_code(element: ElementType) -> Option<u64> {
    Some(match element {
        ElementType::Float64 => 1,
        ElementType::Int32 => 2,
        ElementType::Uint8 => 3,
        ElementType::Uint8Clamped => 4,
        ElementType::Int16 => 5,
        ElementType::Uint16 => 6,
        ElementType::Int8 => 7,
        ElementType::Uint32 => 8,
        ElementType::Float32 => 9,
        ElementType::Float16 => 10,
        ElementType::BigInt64 | ElementType::BigUint64 => return None,
    })
}

/// The bit of `D_MEMBERS` that says a view's member may be read in generated code.
pub(super) const fn member_bit(member: ViewMember) -> u64 {
    match member {
        ViewMember::Length => 1,
        ViewMember::ByteLength => 2,
        ViewMember::ByteOffset => 4,
    }
}

/// What windows did, for the tier's counters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NativeTypedStats {
    /// Element loads, stores and member reads generated code did without leaving.
    pub loads: usize,
    pub stores: usize,
    pub members: usize,
    /// Entries that got windows, entries that did not because the plan was backing off, and
    /// the times a plan judged its windows not worth their copies.
    pub fills: usize,
    pub skips: usize,
    pub unprofitable: usize,
    /// Images a buffer would not take back. Always zero: nothing runs between the copy and the
    /// write.
    pub write_failures: usize,
    /// Buffers copied into images and the bytes copied, and the images given back to their
    /// buffers and the bytes written. The traffic windows cost.
    pub images: usize,
    pub bytes_copied: usize,
    pub write_backs: usize,
    pub bytes_written: usize,
    /// Descriptors built, and views left without one because a cap would have been passed.
    pub descriptors: usize,
    pub left_out: usize,
    /// Windows that an access missed and that were moved or grown for the next entry.
    pub window_moves: usize,
    /// View windows left out of an entry because the view's last windows did not pay.
    pub muted: usize,
    /// Images that began as the bytes the last entry left, because their buffer's epoch said
    /// nothing had written it since, and the bytes of them that were not read again. Only the
    /// part of an image beyond what was kept is counted in `bytes_copied`.
    pub images_reused: usize,
    pub bytes_reused: usize,
    /// Windows of every so many elements instead of consecutive ones, the images they were
    /// read into by one gather each, and the times such a window gave way to a dense one because
    /// another window of its buffer reached its bytes.
    pub runs_windows: usize,
    pub runs_images: usize,
    pub runs_demoted: usize,
    /// Runs read by gather, and runs of images that began as the bytes the last entry kept, which
    /// no gather read. `bytes_copied` counts the bytes of the gathered ones; the cost of the
    /// gathers beyond those bytes is a fixed amount for each run.
    pub runs_gathered: usize,
    pub runs_kept: usize,
}

impl NativeTypedStats {
    pub(crate) fn absorb(&mut self, other: Self) {
        self.loads += other.loads;
        self.stores += other.stores;
        self.members += other.members;
        self.fills += other.fills;
        self.skips += other.skips;
        self.unprofitable += other.unprofitable;
        self.write_failures += other.write_failures;
        self.images += other.images;
        self.bytes_copied += other.bytes_copied;
        self.runs_windows += other.runs_windows;
        self.runs_images += other.runs_images;
        self.runs_demoted += other.runs_demoted;
        self.runs_gathered += other.runs_gathered;
        self.runs_kept += other.runs_kept;
        self.write_backs += other.write_backs;
        self.bytes_written += other.bytes_written;
        self.descriptors += other.descriptors;
        self.left_out += other.left_out;
        self.window_moves += other.window_moves;
        self.muted += other.muted;
        self.images_reused += other.images_reused;
        self.bytes_reused += other.bytes_reused;
    }
}

/// The members among `wanted` of the view in `base` whose lookup finds the realm's own accessor
/// now. The walk is made once per entry: nothing a script could change runs while generated code
/// does.
fn readable_members(base: &RuntimeValue, wanted: u64) -> u64 {
    [
        ViewMember::Length,
        ViewMember::ByteLength,
        ViewMember::ByteOffset,
    ]
    .into_iter()
    .filter(|&member| {
        wanted & member_bit(member) != 0 && matches!(view_member_load(base, member), Typed::Hit(..))
    })
    .fold(0, |bits, member| bits | member_bit(member))
}

/// Where the next window of one stream of accesses is placed and how big: the last index the
/// stream tried, which way it has been moving, and how far it reaches. A stream is what one cell
/// word of the frame is used for, so a loop that reads `a[i]` and `a[7 * i]` has two, each with
/// a window of its own. All of it is a guess, which can only cost speed: a window never changes
/// what code computes.
#[derive(Debug, Default)]
struct Stream {
    /// The last index native code tried through the word the last time it ran, and whether there
    /// was one.
    center: Cell<u64>,
    placed: Cell<bool>,
    span_bytes: Cell<u32>,
    /// -1, 0 or 1: whether the last index moved down, stayed or moved up between the last two
    /// entries. A window is placed mostly ahead of a sweep, so one fill serves the longest run.
    direction: Cell<i8>,
    /// How far apart the last two accesses of an entry were, and the distance two entries in a
    /// row saw, which is taken to be the stride of the loop: zero until two agree, and again
    /// once an entry sees the accesses adjacent, the same or too far apart.
    gap_seen: Cell<u32>,
    pitch: Cell<u32>,
    /// When the stream last placed a window, by the plan's clock, which says which of a view's
    /// words is the one the loop is using now.
    stamp: Cell<u64>,
}

/// Whether the windows of the view at one position of the frame pay: what they have cost and
/// done since they were last judged, as entries, accesses they answered and bytes they covered,
/// and, after they did not pay, how long the view is left out and how long the next stretch is.
#[derive(Debug, Default)]
struct ViewState {
    entries: Cell<u32>,
    uses: Cell<u64>,
    bytes: Cell<u64>,
    skip: Cell<u32>,
    backoff: Cell<u32>,
}

/// What a block's typed sites ask of windows, and how well they have paid.
#[derive(Debug, Default)]
pub(super) struct TypedPlan {
    /// Whether any site of the block has a typed fast path.
    sites: bool,
    /// The members those sites read.
    members: u64,
    streams: [Stream; MAX_DESCRIPTORS],
    views: [ViewState; MAX_DESCRIPTORS],
    /// The bytes the last entry's images held when it left, each with the epoch its buffer had
    /// then and no handle on the buffer, so that the next entry can start from them when the
    /// buffer says it has not changed. At most what the images of one entry held.
    retained: RefCell<Vec<Retained>>,
    health: Health,
    pending: Cell<NativeTypedStats>,
    clock: Cell<u64>,
}

#[derive(Debug, Default)]
struct Health {
    entries: Cell<u32>,
    accesses: Cell<u64>,
    bytes: Cell<u64>,
    skip: Cell<u32>,
    backoff: Cell<u32>,
    /// Entries in a row that found no view to window.
    empty: Cell<u32>,
    /// Consecutive `PropertyResume` entries that found no view once `seen_view` is set.
    resume_empty: Cell<u32>,
    /// Whether this block has built at least one typed window.
    seen_view: Cell<bool>,
}

/// The bytes of an image after its entry, as the buffer then held them, and the epoch the
/// buffer had. Nothing else: a number that no other buffer or state of this one will ever have is
/// all it takes to know the bytes still describe the buffer, and holding the buffer, or an address
/// of it, would keep it alive or name a different one.
#[derive(Debug)]
struct Retained {
    epoch: u64,
    start: usize,
    bytes: Vec<u8>,
    /// The runs the bytes are of, for the image of a strided window, which is kept only to be
    /// used again for the same runs.
    runs: Option<BlockShape>,
}

/// The elements a strided window holds: one of every `pitch`, `shape.blocks` of them, the first
/// at the index the window starts at. The shape is the same in bytes, which is what a buffer
/// gathers by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Runs {
    pitch: usize,
    shape: BlockShape,
}

impl Runs {
    /// The bytes from the first run to the end of the last, which no other window of the same
    /// buffer may overlap.
    fn bounds(&self) -> Option<std::ops::Range<usize>> {
        let shape = self.shape;
        let end = (shape.blocks - 1)
            .checked_mul(shape.pitch)?
            .checked_add(shape.start)?
            .checked_add(shape.width)?;
        Some(shape.start..end)
    }
}

/// A view found in the frame and the part of it a window covers.
struct Candidate {
    word: u64,
    /// The position of the word in the frame, which names its stream, and of the view it names,
    /// which names its verdict.
    pos: usize,
    ordinal: usize,
    view: WindowView,
    members: u64,
    /// The elements `first..first + count`, and the bytes of the buffer they occupy. For a
    /// window of runs, the first index, the number of runs, and the bytes from the first to the
    /// end of the last, which lie between the runs as well.
    first: usize,
    count: usize,
    bytes: std::ops::Range<usize>,
    /// The window of consecutive elements this one would be if it had no runs.
    dense: (usize, usize, std::ops::Range<usize>),
    runs: Option<Runs>,
}

impl Candidate {
    /// Gives up the runs for the window of consecutive elements.
    fn densify(&mut self) {
        let (first, count, bytes) = self.dense.clone();
        self.first = first;
        self.count = count;
        self.bytes = bytes;
        self.runs = None;
    }
}

/// The ranges of bytes of buffers that are to be imaged. Ranges of one buffer that overlap or
/// touch are one range; those that do not stay apart, each its own image, so two streams working
/// in different parts of a buffer are each given what they work on and not what lies between.
struct Hulls {
    ranges: Vec<(crate::buffers::ArrayBuffer, std::ops::Range<usize>)>,
}

impl Hulls {
    /// Admits `bytes` of `buffer`, merged with whatever of the buffer it meets, or says it would
    /// pass a cap, and then changes nothing.
    fn admit(
        &mut self,
        buffer: &crate::buffers::ArrayBuffer,
        bytes: &std::ops::Range<usize>,
    ) -> bool {
        let mut merged = bytes.clone();
        // The ranges the new one absorbs, by position (there are never more than a few). Merging
        // can make it meet a range it did not meet before, so go on until none more is absorbed.
        let mut absorbed = 0u32;
        loop {
            let mut grew = false;
            for (at, (known, range)) in self.ranges.iter().enumerate() {
                if absorbed & (1 << at) == 0
                    && known.is_same_buffer(buffer)
                    && range.start <= merged.end
                    && merged.start <= range.end
                {
                    merged = merged.start.min(range.start)..merged.end.max(range.end);
                    absorbed |= 1 << at;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let others: usize = self
            .ranges
            .iter()
            .enumerate()
            .filter(|(at, _)| absorbed & (1 << at) == 0)
            .map(|(_, (_, range))| range.len())
            .sum();
        let kept = self.ranges.len() - absorbed.count_ones() as usize;
        if merged.len() > MAX_IMAGE_BYTES
            || others + merged.len() > MAX_TOTAL_BYTES
            || kept + 1 > MAX_IMAGES
        {
            return false;
        }
        if absorbed != 0 {
            let mut at = 0u32;
            self.ranges.retain(|_| {
                at += 1;
                absorbed & (1 << (at - 1)) == 0
            });
        }
        self.ranges.push((buffer.clone(), merged));
        true
    }

    /// The bytes all the ranges hold.
    fn total(&self) -> usize {
        self.ranges.iter().map(|(_, range)| range.len()).sum()
    }

    /// The position of the range that holds `bytes` of `buffer`.
    fn image_of(
        &self,
        buffer: &crate::buffers::ArrayBuffer,
        bytes: &std::ops::Range<usize>,
    ) -> Option<usize> {
        self.ranges.iter().position(|(known, range)| {
            known.is_same_buffer(buffer) && range.start <= bytes.start && bytes.end <= range.end
        })
    }
}

impl TypedPlan {
    /// Records that a site reads `member` (or an element, for `None`).
    pub(super) fn use_site(&mut self, member: Option<ViewMember>) {
        self.sites = true;
        self.members |= member.map_or(0, member_bit);
    }

    /// What windows did since the last call.
    pub(super) fn take_stats(&self) -> NativeTypedStats {
        self.pending.take()
    }

    fn note(&self, change: impl FnOnce(&mut NativeTypedStats)) {
        let mut stats = self.pending.get();
        change(&mut stats);
        self.pending.set(stats);
    }

    /// The window of runs for the stream at `pos`, when it has a stride and a window of every
    /// that many elements would answer its accesses for less than the dense window does:
    /// the elements of the view that the stream's last accesses, its direction and its span
    /// place, one of every `pitch`, as many as fit the view and the cap on a gather.
    ///
    /// Nothing here is checked by generated code except by its guards: whatever the stream does
    /// next, an index that is not on the runs leaves for the host.
    fn runs_of(&self, pos: usize, candidate: &Candidate, pool: &[Retained]) -> Option<Runs> {
        let state = &self.streams[pos];
        let pitch = state.pitch.get() as usize;
        let view = &candidate.view;
        if pitch < 2 || !state.placed.get() || view.length == 0 {
            return None;
        }
        let size = view.element.size();
        let center = usize::try_from(state.center.get())
            .ok()?
            .min(view.length - 1);
        let behind_of = |wanted: usize, direction: i8| match direction {
            1 => wanted / 16,
            -1 => wanted - 1 - wanted / 16,
            _ => wanted / 2,
        };
        let span = match state.span_bytes.get() {
            0 => START_SPAN_BYTES,
            span => span,
        } as usize;
        let wanted = (span / size)
            .max(ALIGN_ELEMENTS)
            .min(MAX_SPARSE_BYTES / size);
        // Runs behind the last index and ahead of it, as a dense window places its elements.
        let behind = behind_of(wanted, state.direction.get());
        let epoch = view.buffer.mutation_epoch()?;
        let direction = state.direction.get();
        // The runs the last entry kept, while the stream is still on them with room ahead: the
        // same runs are the same bytes, which the buffer has not changed since if its epoch is
        // the one they were kept at, so nothing is read for them. A window placed afresh from
        // each entry's last index would never be the same one twice.
        let sticky = pool
            .iter()
            .filter(|kept| kept.epoch == epoch)
            .filter_map(|kept| kept.runs)
            .find(|shape| {
                let Some(in_view) = shape.start.checked_sub(view.byte_offset) else {
                    return false;
                };
                if shape.pitch != pitch * size || shape.width != size || in_view % size != 0 {
                    return false;
                }
                let first = in_view / size;
                let Some(from) = center.checked_sub(first) else {
                    return false;
                };
                let run = from / pitch;
                let room = if direction < 0 {
                    run + 1
                } else {
                    shape.blocks.saturating_sub(run)
                };
                from % pitch == 0
                    && run < shape.blocks
                    && room >= MIN_RUNS
                    && first + (shape.blocks - 1) * pitch < view.length
            });
        let runs = match sticky {
            Some(shape) => Runs { pitch, shape },
            None => {
                let first = (center / pitch)
                    .saturating_sub(behind)
                    .checked_mul(pitch)?
                    .checked_add(center % pitch)?;
                let blocks = wanted.min((view.length - 1 - first) / pitch + 1);
                Runs {
                    pitch,
                    shape: BlockShape {
                        start: view.byte_offset.checked_add(first.checked_mul(size)?)?,
                        pitch: pitch.checked_mul(size)?,
                        width: size,
                        blocks,
                    },
                }
            }
        };
        let shape = runs.shape;
        runs.bounds()?;
        // What a window is worth is judged at the size each would grow to, not the size it starts
        // at, since both grow when accesses miss them.
        let dense_kept = pool.iter().any(|kept| {
            kept.epoch == epoch
                && kept.runs.is_none()
                && kept.start <= candidate.dense.2.start
                && candidate.dense.2.end <= kept.start + kept.bytes.len()
        });
        let runs_kept = pool
            .iter()
            .any(|kept| kept.epoch == epoch && kept.runs == Some(shape));
        runs_pay(
            pitch,
            size,
            (MAX_IMAGE_BYTES / size).min(view.length),
            (MAX_SPARSE_BYTES / size).min(view.length / pitch),
            dense_kept,
            runs_kept,
        )
        .then_some(runs)
    }

    /// The elements of a view of `length` elements of `size` bytes that the window of the stream
    /// at `pos` in the frame covers, given what the plan has learned about the stream.
    fn window_of(&self, pos: usize, length: usize, size: usize) -> (usize, usize) {
        let state = &self.streams[pos];
        let span = match state.span_bytes.get() {
            0 => START_SPAN_BYTES,
            span => span,
        } as usize;
        let elements = (span / size).max(ALIGN_ELEMENTS);
        if length <= elements {
            return (0, length);
        }
        let center = usize::try_from(state.center.get())
            .unwrap_or(0)
            .min(length - 1);
        // An eighth of the window behind the last index when the accesses move up, an eighth
        // ahead of it when they move down, and half either side when they do neither.
        let behind = match state.direction.get() {
            1 => elements / 8,
            -1 => elements - elements / 8,
            _ => elements / 2,
        };
        let mut first = center.saturating_sub(behind) & !(ALIGN_ELEMENTS - 1);
        if first + elements > length {
            first = length - elements;
        }
        (first, elements.min(length - first))
    }

    /// Builds the windows for one native entry, from the frame the host is about to marshal.
    /// `None` when the plan has nothing to window or is backing off, and generated code then
    /// leaves at every typed site, as it always did.
    pub(super) fn enter(
        &self,
        locals: &[RuntimeValue],
        local_words: &[u64],
        arguments: &[RuntimeValue],
        argument_words: &[u64],
        entry: EntryKind,
    ) -> Option<Windows> {
        if !self.sites {
            return None;
        }
        // Whatever the last entry kept is for this entry or for none: a plan that skips entries
        // would otherwise hold the bytes for a long time, for no use.
        let mut pool = self.retained.take();
        let skip = self.health.skip.get();
        if skip > 0 {
            self.health.skip.set(skip - 1);
            self.note(|stats| stats.skips += 1);
            return None;
        }

        // Every cell word of the frame that is a view generated code may touch.
        let mut views: Vec<(u64, WindowView, u64)> = Vec::new();
        let frame = locals
            .iter()
            .zip(local_words)
            .chain(arguments.iter().zip(argument_words));
        for (value, &word) in frame {
            if views.len() == MAX_DESCRIPTORS {
                break;
            }
            if !matches!(value, RuntimeValue::Object(_))
                || views.iter().any(|(known, _, _)| *known == word)
            {
                continue;
            }
            if let Some(view) = window_view(value) {
                views.push((word, view, readable_members(value, self.members)));
            }
        }
        if views.is_empty() {
            if self.health.seen_view.get() && matches!(entry, EntryKind::PropertyResume(_)) {
                let next = self.health.resume_empty.get().saturating_add(1);
                if next < RESUME_EMPTY_AFTER {
                    self.health.resume_empty.set(next);
                    return None;
                }
                self.health.resume_empty.set(0);
                self.health.empty.set(EMPTY_AFTER);
            } else {
                self.health.resume_empty.set(0);
            }
            self.found_nothing();
            return None;
        }

        // The window of each view's words, and the images that hold them.
        let mut hulls = Hulls { ranges: Vec::new() };
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut left_out = 0usize;
        let mut muted = 0usize;
        // The same view is often in the frame under several cell words, a local, an argument and
        // the temporaries a computed access copies it to. What is learned about a view, whether
        // its windows pay, is learned once for all of them.
        let mut ordinals: Vec<usize> = Vec::with_capacity(views.len());
        let mut distinct = 0usize;
        for (at, (_, view, _)) in views.iter().enumerate() {
            let same = views[..at].iter().position(|(_, other, _)| {
                other.element == view.element
                    && other.byte_offset == view.byte_offset
                    && other.length == view.length
                    && other.buffer.is_same_buffer(&view.buffer)
            });
            ordinals.push(match same {
                Some(earlier) => ordinals[earlier],
                None => {
                    distinct += 1;
                    distinct - 1
                }
            });
        }
        // A view that is muted is left out once an entry, however many words it has.
        let mut turn: Vec<Option<bool>> = vec![None; distinct];
        for (at, (word, view, members)) in views.into_iter().enumerate() {
            let ordinal = ordinals[at];
            let state = &self.views[ordinal];
            let left_out_now = *turn[ordinal].get_or_insert_with(|| {
                let skip = state.skip.get();
                if skip > 0 {
                    state.skip.set(skip - 1);
                }
                skip > 0
            });
            if left_out_now {
                muted += 1;
                continue;
            }
            let size = view.element.size();
            let (first, count) = self.window_of(at, view.length, size);
            let start = view.byte_offset + first * size;
            let bytes = start..start + count * size;
            let candidate = Candidate {
                word,
                pos: at,
                ordinal,
                view,
                members,
                first,
                count,
                dense: (first, count, bytes.clone()),
                bytes,
                runs: None,
            };
            candidates.push(candidate);
        }

        // Most loops have no stride, and then none of what follows is done.
        let strided_loop = candidates.iter().any(|candidate| {
            let stream = &self.streams[candidate.pos];
            stream.placed.get() && stream.pitch.get() >= 2
        });

        // The runs of a view are decided once, from the word of it the loop used last, and given
        // to every word of the view: they are then one window, one image and one set of bytes,
        // however many words name it.
        let mut led: Vec<Option<Option<Runs>>> = if strided_loop {
            vec![None; distinct]
        } else {
            Vec::new()
        };
        for at in 0..candidates.len() {
            if !strided_loop {
                break;
            }
            let ordinal = candidates[at].ordinal;
            if led[ordinal].is_none() {
                let lead = candidates
                    .iter()
                    .filter(|other| other.ordinal == ordinal)
                    .filter(|other| {
                        let stream = &self.streams[other.pos];
                        stream.placed.get() && stream.pitch.get() >= 2
                    })
                    .max_by_key(|other| self.streams[other.pos].stamp.get());
                led[ordinal] = Some(lead.and_then(|lead| self.runs_of(lead.pos, lead, &pool)));
            }
            let Some(Some(runs)) = led[ordinal] else {
                continue;
            };
            let candidate = &mut candidates[at];
            if let Some(bounds) = runs.bounds() {
                let size = candidate.view.element.size();
                candidate.first = (runs.shape.start - candidate.view.byte_offset) / size;
                candidate.count = runs.shape.blocks;
                candidate.bytes = bounds;
                candidate.runs = Some(runs);
            }
        }

        // A window of runs stands only where no other window of its buffer reaches: two copies of
        // one byte are each right until one of them is stored to. Where one does reach, the
        // window of runs gives way to a dense window, which merges with what it meets, unless
        // what it meets is a word nothing has used yet, which then gives way instead.
        let mut dropped = if strided_loop {
            vec![false; candidates.len()]
        } else {
            Vec::new()
        };
        let mut demoted = 0usize;
        loop {
            if !strided_loop {
                break;
            }
            let mut changed = false;
            for i in 0..candidates.len() {
                if dropped[i] || candidates[i].runs.is_none() {
                    continue;
                }
                let conflicts: Vec<usize> = (0..candidates.len())
                    .filter(|&j| {
                        j != i
                            && !dropped[j]
                            && candidates[j]
                                .view
                                .buffer
                                .is_same_buffer(&candidates[i].view.buffer)
                            && candidates[i].bytes.start < candidates[j].bytes.end
                            && candidates[j].bytes.start < candidates[i].bytes.end
                            && candidates[i].runs != candidates[j].runs
                    })
                    .collect();
                if conflicts.is_empty() {
                    continue;
                }
                changed = true;
                let idle = conflicts.iter().all(|&j| {
                    candidates[j].runs.is_none() && !self.streams[candidates[j].pos].placed.get()
                });
                if idle {
                    for j in conflicts {
                        dropped[j] = true;
                        left_out += 1;
                    }
                } else {
                    candidates[i].densify();
                    demoted += 1;
                }
            }
            if !changed {
                break;
            }
        }

        let mut admitted: Vec<Candidate> = Vec::with_capacity(candidates.len());
        let mut strided: Vec<Candidate> = Vec::new();
        for (at, candidate) in candidates.into_iter().enumerate() {
            if dropped.get(at).copied().unwrap_or(false) {
                continue;
            }
            if candidate.runs.is_some() {
                strided.push(candidate);
            } else if hulls.admit(&candidate.view.buffer, &candidate.bytes) {
                admitted.push(candidate);
            } else {
                left_out += 1;
            }
        }
        // The images of runs, one for each shape of a buffer, in the room the ranges left.
        let mut sparse: Vec<(crate::buffers::ArrayBuffer, BlockShape)> = Vec::new();
        for candidate in strided {
            let Some(runs) = candidate.runs else {
                continue;
            };
            let known = sparse.iter().any(|(buffer, shape)| {
                buffer.is_same_buffer(&candidate.view.buffer) && *shape == runs.shape
            });
            if !known {
                let staged: usize = sparse
                    .iter()
                    .map(|(_, shape)| shape.blocks * shape.width)
                    .sum();
                if hulls.ranges.len() + sparse.len() >= MAX_IMAGES
                    || hulls.total() + staged + runs.shape.blocks * runs.shape.width
                        > MAX_TOTAL_BYTES
                {
                    left_out += 1;
                    continue;
                }
                sparse.push((candidate.view.buffer.clone(), runs.shape));
            }
            admitted.push(candidate);
        }

        // An image starts from the bytes the last entry kept for the buffer when the buffer's
        // epoch is the one they were kept at and they meet the range wanted, so that only the
        // part beyond them is read. Otherwise the range is read whole. An image of runs is kept
        // only whole, for the same runs.
        let wanted = hulls.ranges.len() + sparse.len();
        let mut images: Vec<Option<BufferImage>> = Vec::with_capacity(wanted);
        let mut entered: Vec<Option<u64>> = Vec::with_capacity(wanted);
        let mut read_bytes: Vec<usize> = Vec::with_capacity(wanted);
        let (mut reused, mut bytes_reused) = (0usize, 0usize);
        let (mut runs_gathered, mut runs_kept) = (0usize, 0usize);
        for (buffer, range) in &hulls.ranges {
            let epoch = buffer.mutation_epoch();
            entered.push(epoch);
            // Of the bytes kept at this epoch, those that overlap the range most.
            let best = epoch.and_then(|epoch| {
                pool.iter()
                    .enumerate()
                    .filter(|(_, kept)| kept.epoch == epoch && kept.runs.is_none())
                    .map(|(at, kept)| {
                        let end = kept.start + kept.bytes.len();
                        let overlap = range
                            .end
                            .min(end)
                            .saturating_sub(range.start.max(kept.start));
                        (overlap, at)
                    })
                    .filter(|(overlap, _)| *overlap > 0)
                    .max()
                    .map(|(_, at)| at)
            });
            let kept = best.map(|at| pool.swap_remove(at));
            let started = kept.and_then(|kept| {
                let kept_end = kept.start + kept.bytes.len();
                // The bytes kept that lie in the range wanted: all of the range when the kept
                // bytes cover it, which then are the image as they are, and otherwise only the
                // overlap, with the rest read. No overlap is nothing kept.
                let (from, to) = (range.start.max(kept.start), range.end.min(kept_end));
                if from >= to {
                    return None;
                }
                let covers = kept.start <= range.start && range.end <= kept_end;
                let mut image = BufferImage::adopt(buffer, kept.start, kept.bytes)?;
                if covers {
                    let had = image.len();
                    return Some((image, 0, had));
                }
                image.trim(from, to).then_some(())?;
                let read = image.widen(range.start, range.end)?;
                Some((image, read, to - from))
            });
            match started {
                Some((image, read, had)) => {
                    reused += 1;
                    bytes_reused += had;
                    read_bytes.push(read);
                    images.push(Some(image));
                }
                None => {
                    read_bytes.push(range.len());
                    images.push(BufferImage::read(buffer, range.start, range.len()));
                }
            }
        }
        for (buffer, shape) in &sparse {
            let epoch = buffer.mutation_epoch();
            entered.push(epoch);
            let kept = epoch
                .and_then(|epoch| {
                    pool.iter()
                        .position(|kept| kept.epoch == epoch && kept.runs == Some(*shape))
                })
                .map(|at| pool.swap_remove(at));
            match kept.and_then(|kept| BufferImage::adopt_runs(buffer, *shape, kept.bytes)) {
                Some(image) => {
                    reused += 1;
                    bytes_reused += image.len();
                    runs_kept += shape.blocks;
                    read_bytes.push(0);
                    images.push(Some(image));
                }
                None => {
                    let image = BufferImage::read_runs(buffer, *shape);
                    if image.is_some() {
                        runs_gathered += shape.blocks;
                    }
                    read_bytes.push(shape.blocks * shape.width);
                    images.push(image);
                }
            }
        }

        let mut table = vec![0u64; HEADER_WORDS + admitted.len() * DESCRIPTOR_WORDS];
        let mut described = Vec::with_capacity(admitted.len());
        for candidate in admitted {
            let (image_index, offset, pitch) = match candidate.runs {
                None => {
                    let Some(image_index) =
                        hulls.image_of(&candidate.view.buffer, &candidate.bytes)
                    else {
                        left_out += 1;
                        continue;
                    };
                    let Some(image) = images[image_index].as_ref() else {
                        left_out += 1;
                        continue;
                    };
                    (image_index, candidate.bytes.start - image.start(), 0)
                }
                Some(runs) => {
                    let Some(at) = sparse.iter().position(|(buffer, shape)| {
                        buffer.is_same_buffer(&candidate.view.buffer) && *shape == runs.shape
                    }) else {
                        left_out += 1;
                        continue;
                    };
                    (hulls.ranges.len() + at, 0, runs.pitch)
                }
            };
            let (Some(kind), Some(image)) = (
                kind_code(candidate.view.element),
                images[image_index].as_mut(),
            ) else {
                left_out += 1;
                continue;
            };
            let Some(address) = (image.bytes_mut().as_mut_ptr() as usize).checked_add(offset)
            else {
                left_out += 1;
                continue;
            };
            let base = HEADER_WORDS + described.len() * DESCRIPTOR_WORDS;
            let view = &candidate.view;
            table[base] = candidate.word;
            table[base + 1] = address as u64;
            table[base + 2] = candidate.first as u64;
            table[base + 3] = candidate.count as u64;
            table[base + 4] = kind;
            table[base + 5] = view.length as u64;
            table[base + 6] = view.byte_length() as u64;
            table[base + 7] = view.byte_offset as u64;
            table[base + 8] = candidate.members;
            table[base + 9] = u64::MAX;
            table[base + 10] = 0;
            table[base + 11] = NO_HINT;
            table[base + 12] = 0;
            table[base + 13] = pitch as u64;
            table[base + 14] = NO_HINT;
            described.push(Described {
                pos: candidate.pos,
                ordinal: candidate.ordinal,
                image: image_index,
                offset,
                size: view.element.size(),
                first: candidate.first,
                count: candidate.count,
                length: view.length,
                pitch,
            });
        }
        if described.is_empty() {
            self.note(|stats| {
                stats.left_out += left_out;
                stats.muted += muted;
            });
            self.found_nothing();
            return None;
        }
        self.health.empty.set(0);
        self.health.resume_empty.set(0);
        self.health.seen_view.set(true);
        table[3] = described.len() as u64;
        let image_bytes: usize = images
            .iter()
            .zip(&read_bytes)
            .filter_map(|(image, read)| image.as_ref().map(|_| *read))
            .sum();
        self.note(|stats| {
            stats.fills += 1;
            stats.images += images.iter().flatten().count();
            stats.images_reused += reused;
            stats.bytes_reused += bytes_reused;
            stats.bytes_copied += image_bytes;
            stats.descriptors += described.len();
            stats.left_out += left_out;
            stats.muted += muted;
            stats.runs_windows += described.iter().filter(|window| window.pitch != 0).count();
            stats.runs_images += sparse.len();
            stats.runs_demoted += demoted;
            stats.runs_gathered += runs_gathered;
            stats.runs_kept += runs_kept;
        });
        Some(Windows {
            table,
            images,
            described,
            entered,
            read_bytes,
            image_bytes: image_bytes as u64,
        })
    }

    /// An entry whose frame held no view to window. A block whose typed sites only ever see
    /// ordinary arrays, strings or objects would otherwise look through its frame at every
    /// entry for nothing, so after a few such entries in a row it stops looking for a while.
    fn found_nothing(&self) {
        let health = &self.health;
        health.empty.set(health.empty.get() + 1);
        if health.empty.get() >= EMPTY_AFTER {
            health.empty.set(0);
            let next = (health.backoff.get().max(16) * 2).min(MAX_BACKOFF);
            health.backoff.set(next);
            health.skip.set(next);
            self.note(|stats| stats.unprofitable += 1);
        }
    }

    /// Takes the counts of one finished entry and judges the plan's windows.
    fn account(&self, windows: &Windows, counts: (usize, usize, usize)) {
        let accesses = (counts.0 + counts.1 + counts.2) as u64;
        self.note(|stats| {
            stats.loads += counts.0;
            stats.stores += counts.1;
            stats.members += counts.2;
        });
        let health = &self.health;
        health.entries.set(health.entries.get() + 1);
        health.accesses.set(health.accesses.get() + accesses);
        health.bytes.set(health.bytes.get() + windows.image_bytes);
        if health.entries.get() < JUDGE_AFTER {
            return;
        }
        // A window pays when the accesses it answers are at least one an entry, which is what an
        // entry costs to set up, and a kilobyte of them for each kilobyte it copied.
        let entries = u64::from(health.entries.get());
        let wanted = entries + health.bytes.get() / 1024;
        let paid = health.accesses.get() >= wanted;
        health.entries.set(0);
        health.accesses.set(0);
        health.bytes.set(0);
        if paid {
            health.backoff.set(0);
        } else {
            let next = (health.backoff.get().max(16) * 2).min(MAX_BACKOFF);
            health.backoff.set(next);
            health.skip.set(next);
            self.note(|stats| stats.unprofitable += 1);
        }
    }

    /// Places the next window of the stream at `pos` from the last two indices its accesses
    /// tried and the window they tried them in: where it was working, which way it is moving,
    /// how far apart its accesses are, and a larger span when it was working outside the window.
    fn place(&self, pos: usize, tried: u64, before: u64, window: &Described) {
        let state = &self.streams[pos];
        if tried == NO_HINT || tried >= window.length as u64 {
            return;
        }
        // A stride is what two entries in a row saw between the last two accesses of each, when
        // each ended by an access that ran off its window, as a sweep does. An entry that ended
        // some other way, in the window, says nothing about how far a loop steps: two of them
        // can end with the same gap by chance in a loop that never leaves a small region.
        if before != NO_HINT && before < window.length as u64 && !window.holds(tried) {
            // The same index twice, as a read and then a write of one element, says nothing of
            // the stride. Neighbours, or accesses too far apart to have runs, say there is none.
            match tried.abs_diff(before) {
                0 => {}
                gap @ 2..=MAX_PITCH => {
                    let gap = gap as u32;
                    if state.gap_seen.get() == gap {
                        state.pitch.set(gap);
                    }
                    state.gap_seen.set(gap);
                }
                _ => {
                    state.gap_seen.set(0);
                    state.pitch.set(0);
                }
            }
        }
        if state.placed.get() {
            let direction = match tried.cmp(&state.center.get()) {
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => state.direction.get(),
            };
            state.direction.set(direction);
        }
        state.placed.set(true);
        state.center.set(tried);
        self.clock.set(self.clock.get() + 1);
        state.stamp.set(self.clock.get());
        if !window.holds(tried) {
            let span = state.span_bytes.get().max(START_SPAN_BYTES);
            state.span_bytes.set((span * 2).min(MAX_SPAN_BYTES));
            self.note(|stats| stats.window_moves += 1);
        }
    }

    /// Judges the windows of the view at `ordinal` after an entry: the accesses they answered,
    /// and the bytes read to make them. A view whose windows do not pay is not windowed for a
    /// while, which is how it was before windows existed, and a longer while each time it fails
    /// again.
    fn judge(&self, ordinal: usize, uses: u64, cost_bytes: u64) {
        let state = &self.views[ordinal];
        state.entries.set(state.entries.get() + 1);
        state.uses.set(state.uses.get() + uses);
        state.bytes.set(state.bytes.get() + cost_bytes);
        if state.entries.get() < JUDGE_VIEW_AFTER {
            return;
        }
        let entries = u64::from(state.entries.get());
        let paid = state.uses.get() >= entries + state.bytes.get() / 1024;
        state.entries.set(0);
        state.uses.set(0);
        state.bytes.set(0);
        if paid {
            state.backoff.set(0);
        } else {
            let next = (state.backoff.get().max(16) * 2).min(MAX_BACKOFF);
            state.backoff.set(next);
            state.skip.set(next);
            self.note(|stats| stats.unprofitable += 1);
        }
    }
}

/// What a built descriptor needs to be read back after the run.
#[derive(Debug)]
struct Described {
    /// The position of the word in the frame, which names its stream, and of its view, which
    /// names the view's verdict.
    pos: usize,
    ordinal: usize,
    /// The image the window lies in, the offset of its first element in that image, the
    /// element size and the window and view bounds in elements.
    image: usize,
    offset: usize,
    size: usize,
    first: usize,
    count: usize,
    length: usize,
    /// How far apart the elements of a strided window are, or zero for a dense one.
    pitch: usize,
}

impl Described {
    /// Whether `index` is one an access of the window would have answered.
    fn holds(&self, index: u64) -> bool {
        let Some(from_first) = index.checked_sub(self.first as u64) else {
            return false;
        };
        if self.pitch == 0 {
            return from_first < self.count as u64;
        }
        from_first % self.pitch as u64 == 0 && from_first / (self.pitch as u64) < self.count as u64
    }

    /// What the window cost to read, in the bytes of a dense copy that cost as much.
    fn cost(&self) -> u64 {
        let slots = self.count as u64;
        if self.pitch == 0 {
            slots * self.size as u64
        } else {
            slots * (self.size as u64 + RUN_COST_BYTES)
        }
    }
}

/// The table and images of one native entry.
#[derive(Debug)]
pub(super) struct Windows {
    table: Vec<u64>,
    /// One per buffer of the hulls; `None` for a buffer that would not give up its bytes, whose
    /// views then have no descriptor.
    images: Vec<Option<BufferImage>>,
    described: Vec<Described>,
    /// The epoch each image's buffer had before the image was read, and the bytes read for it.
    entered: Vec<Option<u64>>,
    read_bytes: Vec<usize>,
    image_bytes: u64,
}

impl Windows {
    /// The table generated code is given. Valid until `leave`.
    pub(super) fn table(&mut self) -> *mut u64 {
        self.table.as_mut_ptr()
    }

    /// Write each buffer's dirty range once, then use the observed access
    /// offsets to position windows for the next entry.
    pub(super) fn leave(mut self, plan: &TypedPlan) -> Result<(), super::ExecError> {
        let counts = (
            self.table[0] as usize,
            self.table[1] as usize,
            self.table[2] as usize,
        );
        // The bytes of each image that were stored to, as the hull of the dirty ranges.
        let mut dirty: Vec<Option<(usize, usize)>> = vec![None; self.images.len()];
        for (slot, window) in self.described.iter().enumerate() {
            let base = HEADER_WORDS + slot * DESCRIPTOR_WORDS;
            let (lo, hi) = (self.table[base + 9], self.table[base + 10]);
            if lo < hi {
                // Generated code only stores below the count; clamp anyway, so a bug of its
                // own can never write outside the window it was given.
                let hi = usize::try_from(hi).unwrap_or(usize::MAX).min(window.count);
                let lo = usize::try_from(lo).unwrap_or(usize::MAX).min(hi);
                let range = (
                    window.offset + lo * window.size,
                    window.offset + hi * window.size,
                );
                let slot = &mut dirty[window.image];
                *slot = Some(match *slot {
                    Some((from, to)) => (from.min(range.0), to.max(range.1)),
                    None => range,
                });
            }
        }
        // Each stream places its next window from what its own word tried, and each view is
        // judged once, on the accesses of all the words it was described under and the bytes
        // read for all their windows.
        let mut judged: [Option<(u64, u64)>; MAX_DESCRIPTORS] = [None; MAX_DESCRIPTORS];
        for (slot, window) in self.described.iter().enumerate() {
            let base = HEADER_WORDS + slot * DESCRIPTOR_WORDS;
            plan.place(
                window.pos,
                self.table[base + 11],
                self.table[base + 14],
                window,
            );
            let cost = if self.read_bytes[window.image] > 0 {
                window.cost()
            } else {
                0
            };
            let (uses, bytes) = judged[window.ordinal].unwrap_or((0, 0));
            judged[window.ordinal] = Some((uses + self.table[base + 12], bytes + cost));
        }
        for (ordinal, judged) in judged.iter().enumerate() {
            if let Some((uses, bytes)) = *judged {
                plan.judge(ordinal, uses, bytes);
            }
        }
        // Each image gives its stores back, and then, if nothing but this run has written its
        // buffer, keeps its bytes for the next entry under the epoch the buffer has now: after the
        // write-back the image is the buffer, and the epoch is the number that says so.
        let mut kept = Vec::new();
        let entered = std::mem::take(&mut self.entered);
        for ((image, range), entered) in std::mem::take(&mut self.images)
            .into_iter()
            .zip(dirty)
            .zip(entered)
        {
            let Some(mut image) = image else {
                continue;
            };
            let untouched = entered.is_some() && image.epoch() == entered;
            if let Some((from, to)) = range {
                if image.write_back(from, to) {
                    plan.note(|stats| {
                        stats.write_backs += 1;
                        stats.bytes_written += to - from;
                    });
                } else {
                    plan.note(|stats| stats.write_failures += 1);
                    return Err(super::ExecError::TypedWriteBack);
                }
            }
            if let (true, Some(epoch)) = (untouched, image.epoch()) {
                let runs = image.runs();
                let (start, bytes) = image.into_bytes();
                kept.push(Retained {
                    epoch,
                    start,
                    bytes,
                    runs,
                });
            }
        }
        *plan.retained.borrow_mut() = kept;
        plan.account(&self, counts);
        Ok(())
    }
}

#[cfg(test)]
impl TypedPlan {
    /// Places a stream and judges its view as one, for the tests of both.
    fn learn(&self, ordinal: usize, tried: u64, uses: u64, copied: bool, window: &Described) {
        self.place(ordinal, tried, NO_HINT, window);
        let cost = if copied { window.cost() } else { 0 };
        self.judge(ordinal, uses, cost);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(first: usize, count: usize, length: usize, size: usize) -> Described {
        Described {
            pos: 0,
            ordinal: 0,
            image: 0,
            offset: 0,
            size,
            first,
            count,
            length,
            pitch: 0,
        }
    }

    fn plan() -> TypedPlan {
        let mut plan = TypedPlan::default();
        plan.use_site(None);
        plan
    }

    #[test]
    fn a_window_is_all_of_a_small_view_and_a_span_of_a_large_one() {
        let plan = plan();
        assert_eq!(plan.window_of(0, 100, 8), (0, 100));
        // 1 KiB of doubles: 128 elements, around element 0 until something is learned.
        assert_eq!(plan.window_of(0, 16384, 8), (0, 128));
        assert_eq!(plan.window_of(0, 128, 8), (0, 128));
        assert_eq!(plan.window_of(0, 129, 8), (0, 128));
    }

    #[test]
    fn a_window_is_placed_ahead_of_a_sweep_and_behind_a_backward_one_and_stays_inside_the_view() {
        let plan = plan();
        let state = &plan.streams[0];
        state.placed.set(true);
        state.center.set(5000);
        state.span_bytes.set(8192);
        // 1,024 doubles, aligned to 64 elements.
        state.direction.set(0);
        let (first, count) = plan.window_of(0, 16384, 8);
        assert_eq!((first, count), (4480, 1024));
        assert!(first <= 5000 && 5000 < first + count);
        state.direction.set(1);
        let (first, count) = plan.window_of(0, 16384, 8);
        assert_eq!((first, count), (4864, 1024));
        assert!(5000 - first < count / 8 + 64 && first + count - 5000 > count * 3 / 4);
        state.direction.set(-1);
        let (first, count) = plan.window_of(0, 16384, 8);
        assert!(first + count - 5000 < count / 8 + 64 && 5000 - first > count * 3 / 4);
        // At either end of the view the window is moved to fit, not made smaller.
        state.center.set(16383);
        state.direction.set(1);
        assert_eq!(plan.window_of(0, 16384, 8), (15360, 1024));
        state.center.set(0);
        state.direction.set(-1);
        assert_eq!(plan.window_of(0, 16384, 8), (0, 1024));
        // A hint beyond the view is clamped to it.
        state.center.set(u64::MAX - 1);
        let (first, count) = plan.window_of(0, 16384, 8);
        assert!(first + count <= 16384 && count == 1024);
    }

    #[test]
    fn a_missed_window_grows_a_hit_one_does_not_and_the_direction_follows_the_last_two_runs() {
        let plan = plan();
        let window = described(0, 128, 16384, 8);
        plan.learn(0, 10, 100, true, &window);
        assert_eq!(plan.streams[0].span_bytes.get(), 0);
        assert_eq!(plan.streams[0].direction.get(), 0);
        plan.learn(0, 4000, 100, true, &window);
        assert_eq!(plan.streams[0].span_bytes.get(), 2048);
        assert_eq!(plan.streams[0].direction.get(), 1);
        plan.learn(0, 3900, 100, true, &window);
        assert_eq!(plan.streams[0].direction.get(), -1);
        plan.learn(0, 3900, 100, true, &window);
        assert_eq!(plan.streams[0].direction.get(), -1);
        // No index tried, or one beyond the view, teaches nothing about where.
        plan.learn(0, NO_HINT, 100, true, &window);
        plan.learn(0, 16384, 100, true, &window);
        assert_eq!(plan.streams[0].center.get(), 3900);
        // The span stops at the largest window.
        for _ in 0..10 {
            plan.learn(0, 9000, 100, true, &window);
        }
        assert_eq!(plan.streams[0].span_bytes.get(), MAX_SPAN_BYTES);
    }

    #[test]
    fn a_view_whose_windows_do_not_pay_is_left_out_for_longer_each_time_and_one_that_pays_is_not() {
        let plan = plan();
        let window = described(0, 128, 16384, 8);
        // One access an entry, 1 KiB a window: eight entries judge it, and it is muted, for it
        // earned less than the entries it was set up for and the kilobyte it cost.
        for entry in 0..JUDGE_VIEW_AFTER {
            assert_eq!(plan.views[0].skip.get(), 0, "entry {entry}");
            plan.learn(0, 3, 1, true, &window);
        }
        assert_eq!(plan.views[0].skip.get(), 32);
        assert_eq!(plan.take_stats().unprofitable, 1);
        // Muted for 32 entries; the next run that is judged and fails doubles the stretch.
        plan.views[0].skip.set(0);
        for _ in 0..JUDGE_VIEW_AFTER {
            plan.learn(0, 3, 1, true, &window);
        }
        assert_eq!(plan.views[0].skip.get(), 64);
        // A run that earns its bytes clears the back-off.
        plan.views[0].skip.set(0);
        for _ in 0..JUDGE_VIEW_AFTER {
            plan.learn(0, 3, 1000, true, &window);
        }
        assert_eq!(
            (plan.views[0].skip.get(), plan.views[0].backoff.get()),
            (0, 0)
        );
        // The stretch is capped.
        for _ in 0..20 {
            plan.views[0].skip.set(0);
            for _ in 0..JUDGE_VIEW_AFTER {
                plan.learn(0, 3, 0, true, &window);
            }
        }
        assert_eq!(plan.views[0].skip.get(), MAX_BACKOFF);
    }

    #[test]
    fn a_larger_window_must_earn_its_extra_bytes() {
        let plan = plan();
        // 32 KiB windows, 8 entries: 8 + 8 * 32 = 264 accesses are needed to pay.
        let window = described(0, 4096, 16384, 8);
        for _ in 0..JUDGE_VIEW_AFTER {
            plan.learn(0, 3, 32, true, &window);
        }
        assert_eq!(plan.views[0].skip.get(), 32, "256 accesses do not pay");
        plan.views[0].skip.set(0);
        for _ in 0..JUDGE_VIEW_AFTER {
            plan.learn(0, 3, 33, true, &window);
        }
        assert_eq!(plan.views[0].skip.get(), 0, "264 accesses do");
        // Windows that began from kept bytes cost nothing to copy, so one access an entry is
        // as much as they are set up for.
        plan.views[0].skip.set(0);
        for _ in 0..JUDGE_VIEW_AFTER {
            plan.learn(0, 3, 1, false, &window);
        }
        assert_eq!(
            plan.views[0].skip.get(),
            0,
            "eight accesses on eight free entries do"
        );
    }

    #[test]
    fn a_window_of_runs_is_chosen_only_where_the_dense_window_would_answer_far_fewer_accesses() {
        // Doubles, with what each window grows to: 32 KiB dense, 16 KiB of runs.
        let (dense, runs) = (4096, 2048);
        // A stride of a few elements wastes little of a dense window, which has no division to
        // make at each access.
        for pitch in [2, 3, 4] {
            assert!(!runs_pay(pitch, 8, dense, runs, false, false), "{pitch}");
        }
        // A stride a dense window is mostly waste for is runs.
        for pitch in [16, 33, 64, 256, 4096] {
            assert!(runs_pay(pitch, 8, dense, runs, false, false), "{pitch}");
        }
        // The cutover is a stride, not a size: once it is crossed it stays crossed.
        let first = (2..4096)
            .find(|&pitch| runs_pay(pitch, 8, dense, runs, false, false))
            .unwrap();
        assert!((4..=16).contains(&first), "{first}");
        assert!((first..4096).all(|pitch| runs_pay(pitch, 8, dense, runs, false, false)));
        // Bytes are smaller, so a dense copy of them costs less per element and the cutover is
        // a longer stride.
        let bytes = (2..4096)
            .find(|&pitch| runs_pay(pitch, 1, 1 << 15, 1 << 14, false, false))
            .unwrap();
        assert!(bytes > first, "{bytes} {first}");
    }

    #[test]
    fn what_the_last_entry_kept_moves_the_cutover_toward_the_window_it_kept() {
        let (dense, runs) = (4096, 2048);
        // Where the kept bytes are dense, the dense window costs no copy, so the stride that
        // makes runs worth it is longer, and the other way round.
        let plain = (2..4096)
            .find(|&pitch| runs_pay(pitch, 8, dense, runs, false, false))
            .unwrap();
        let dense_kept = (2..4096)
            .find(|&pitch| runs_pay(pitch, 8, dense, runs, true, false))
            .unwrap();
        let runs_kept = (2..4096)
            .find(|&pitch| runs_pay(pitch, 8, dense, runs, false, true))
            .unwrap();
        assert!(dense_kept >= plain, "{dense_kept} {plain}");
        assert!(runs_kept <= plain, "{runs_kept} {plain}");
        // What the model cannot be moved by: too few runs is the host's, and a stride of one
        // or none is not a stride.
        assert!(!runs_pay(2048, 8, dense, MIN_RUNS - 1, false, true));
        assert!(runs_pay(2048, 8, dense, MIN_RUNS, false, true));
        assert!(!runs_pay(1, 8, dense, runs, false, false));
        assert!(!runs_pay(0, 8, dense, runs, false, false));
    }

    #[test]
    fn a_window_of_runs_holds_the_lattice_and_nothing_between_or_outside_it() {
        let window = Described {
            first: 100,
            count: 20,
            pitch: 33,
            ..described(0, 0, 10_000, 8)
        };
        let held: Vec<u64> = (0..2000u64).filter(|&index| window.holds(index)).collect();
        let expected: Vec<u64> = (0..20u64).map(|run| 100 + run * 33).collect();
        assert_eq!(held, expected);
        assert!(!window.holds(u64::MAX));
        assert!(!window.holds(99));
        assert!(!window.holds(100 + 20 * 33));
        let dense = described(100, 20, 10_000, 8);
        assert!(
            (0..2000u64)
                .filter(|&index| dense.holds(index))
                .eq(100..120)
        );
        assert!(!dense.holds(u64::MAX));
        // A run costs more to read than a dense element, by the gather's overhead.
        assert!(window.cost() > dense.cost());
        assert_eq!(dense.cost(), 20 * 8);
    }

    #[test]
    fn a_stride_is_what_two_entries_in_a_row_saw_and_neighbours_or_a_far_jump_end_it() {
        let plan = plan();
        // A window far from where the entries end: each ended by a miss.
        let window = described(100_000, 128, 4_000_000, 8);
        let stream = &plan.streams[0];
        // Entries end at (tried, before): the same index twice says nothing, one gap alone is
        // not a stride, two of the same are.
        plan.place(0, 500, 500, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (0, 0));
        plan.place(0, 533, 500, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (33, 0));
        plan.place(0, 533, 533, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (33, 0));
        plan.place(0, 1000, 967, &window);
        assert_eq!(stream.pitch.get(), 33);
        // Going down is the same stride.
        plan.place(0, 900, 933, &window);
        assert_eq!(stream.pitch.get(), 33);
        // A different gap is not confirmed until it is seen twice, and the old one stands.
        plan.place(0, 900, 840, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (60, 33));
        plan.place(0, 900, 840, &window);
        assert_eq!(stream.pitch.get(), 60);
        // An entry that ended inside its window, whatever its last two accesses were, teaches
        // nothing: it neither confirms a stride nor ends one.
        let inside = described(0, 100_000, 4_000_000, 8);
        plan.place(0, 1200, 1140, &inside);
        plan.place(0, 1200, 1140, &inside);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (60, 60));
        plan.place(0, 1201, 1200, &inside);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (60, 60));
        // Neighbours end it, and so does a jump too far to have runs.
        plan.place(0, 901, 900, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (0, 0));
        plan.place(0, 5000, 4000, &window);
        plan.place(0, 6000, 5000, &window);
        assert_eq!(stream.pitch.get(), 1000);
        plan.place(0, 6000 + MAX_PITCH + 1, 6000, &window);
        assert_eq!((stream.gap_seen.get(), stream.pitch.get()), (0, 0));
    }

    fn strided_candidate(plan: &TypedPlan, length: usize, size: usize) -> Candidate {
        let buffer = crate::buffers::ArrayBuffer::new(length * size);
        let view = WindowView {
            buffer,
            element: ElementType::Float64,
            byte_offset: 0,
            length,
        };
        let (first, count) = plan.window_of(0, length, size);
        let bytes = first * size..(first + count) * size;
        Candidate {
            word: 8,
            pos: 0,
            ordinal: 0,
            view,
            members: 0,
            first,
            count,
            dense: (first, count, bytes.clone()),
            bytes,
            runs: None,
        }
    }

    fn strided_stream(plan: &TypedPlan, center: u64, pitch: u32, direction: i8) {
        let stream = &plan.streams[0];
        stream.placed.set(true);
        stream.center.set(center);
        stream.pitch.set(pitch);
        stream.direction.set(direction);
    }

    #[test]
    fn runs_are_placed_on_the_lattice_of_the_last_index_ahead_of_a_sweep_and_inside_the_view() {
        let plan = plan();
        let candidate = strided_candidate(&plan, 40_000, 8);
        strided_stream(&plan, 33 * 500 + 7, 33, 1);
        let runs = plan.runs_of(0, &candidate, &[]).expect("runs pay at 33");
        let first = runs.shape.start / 8;
        assert_eq!(first % 33, 7);
        assert_eq!(
            (runs.pitch, runs.shape.pitch, runs.shape.width),
            (33, 264, 8)
        );
        // Mostly ahead of a forward sweep, and the last index is one of the runs.
        assert!(first <= 33 * 500 + 7 && (33 * 500 + 7 - first).is_multiple_of(33));
        assert!((33 * 500 + 7 - first) / 33 <= runs.shape.blocks / 8);
        let last = first + (runs.shape.blocks - 1) * 33;
        assert!(last < 40_000);
        assert!(runs.bounds().unwrap().end <= 40_000 * 8);
        // Backward: mostly behind.
        strided_stream(&plan, 33 * 900 + 7, 33, -1);
        let back = plan.runs_of(0, &candidate, &[]).unwrap();
        let first = back.shape.start / 8;
        let at = (33 * 900 + 7 - first) / 33;
        assert!(at >= back.shape.blocks - 1 - back.shape.blocks / 8, "{at}");
        // Near the start of the view the runs begin at the lattice's first element.
        strided_stream(&plan, 40, 33, 0);
        let near = plan.runs_of(0, &candidate, &[]).unwrap();
        assert_eq!(near.shape.start / 8, 7);
    }

    #[test]
    fn a_stream_with_no_stride_a_short_view_or_a_stride_too_long_for_the_view_gets_no_runs() {
        let plan = plan();
        let candidate = strided_candidate(&plan, 40_000, 8);
        assert!(plan.runs_of(0, &candidate, &[]).is_none());
        strided_stream(&plan, 500, 0, 1);
        assert!(plan.runs_of(0, &candidate, &[]).is_none());
        strided_stream(&plan, 500, 1, 1);
        assert!(plan.runs_of(0, &candidate, &[]).is_none());
        // A stride below the cutover.
        strided_stream(&plan, 500, 3, 1);
        assert!(plan.runs_of(0, &candidate, &[]).is_none());
        // Fewer runs than the least in the view.
        strided_stream(&plan, 500, 3000, 1);
        assert!(plan.runs_of(0, &candidate, &[]).is_none());
        let short = strided_candidate(&plan, 200, 8);
        strided_stream(&plan, 50, 33, 1);
        assert!(plan.runs_of(0, &short, &[]).is_none());
        // A stream that was never placed has no last index.
        let fresh = TypedPlan::default();
        fresh.streams[0].pitch.set(64);
        assert!(fresh.runs_of(0, &candidate, &[]).is_none());
    }

    #[test]
    fn the_runs_the_last_entry_kept_are_kept_while_the_stream_is_on_them_and_have_room_ahead() {
        let plan = plan();
        let candidate = strided_candidate(&plan, 40_000, 8);
        let epoch = candidate.view.buffer.mutation_epoch().unwrap();
        strided_stream(&plan, 33 * 100, 33, 1);
        let shape = BlockShape {
            start: 33 * 90 * 8,
            pitch: 33 * 8,
            width: 8,
            blocks: 256,
        };
        let kept = |shape: BlockShape| {
            vec![Retained {
                epoch,
                start: shape.start,
                bytes: vec![0; shape.blocks * shape.width],
                runs: Some(shape),
            }]
        };
        // Still on the lattice, with room: the same runs, not ones placed afresh.
        let runs = plan.runs_of(0, &candidate, &kept(shape)).unwrap();
        assert_eq!(runs.shape, shape);
        // On a different lattice, past the end of the kept runs, or too near the end: placed
        // afresh.
        strided_stream(&plan, 33 * 100 + 1, 33, 1);
        assert_ne!(
            plan.runs_of(0, &candidate, &kept(shape)).unwrap().shape,
            shape
        );
        strided_stream(&plan, 33 * 400, 33, 1);
        assert_ne!(
            plan.runs_of(0, &candidate, &kept(shape)).unwrap().shape,
            shape
        );
        strided_stream(&plan, 33 * (90 + 250), 33, 1);
        assert_ne!(
            plan.runs_of(0, &candidate, &kept(shape)).unwrap().shape,
            shape
        );
        // Another stride's runs are not this one's, and nor are those of another buffer state.
        strided_stream(&plan, 33 * 100, 33, 1);
        let other = BlockShape {
            pitch: 40 * 8,
            ..shape
        };
        assert_ne!(
            plan.runs_of(0, &candidate, &kept(other)).unwrap().shape,
            other
        );
        let mut stale = kept(shape);
        stale[0].epoch = epoch.wrapping_add(1);
        assert_ne!(plan.runs_of(0, &candidate, &stale).unwrap().shape, shape);
        // Going down, the room that counts is behind.
        strided_stream(&plan, 33 * (90 + 100), 33, -1);
        assert_eq!(
            plan.runs_of(0, &candidate, &kept(shape)).unwrap().shape,
            shape
        );
        strided_stream(&plan, 33 * (90 + 5), 33, -1);
        assert_ne!(
            plan.runs_of(0, &candidate, &kept(shape)).unwrap().shape,
            shape
        );
    }

    #[test]
    fn ranges_of_a_buffer_merge_where_they_meet_and_stay_apart_where_they_do_not() {
        let buffer = crate::buffers::ArrayBuffer::new(1 << 16);
        let other = crate::buffers::ArrayBuffer::new(1 << 16);
        let mut hulls = Hulls { ranges: Vec::new() };
        assert!(hulls.admit(&buffer, &(0..100)));
        assert!(hulls.admit(&buffer, &(200..300)));
        assert!(hulls.admit(&other, &(50..150)));
        assert_eq!(hulls.ranges.len(), 3);
        // Touching or overlapping merges; one that bridges two merges all three.
        assert!(hulls.admit(&buffer, &(100..120)));
        assert_eq!(hulls.ranges.len(), 3);
        assert!(hulls.admit(&buffer, &(110..210)));
        assert_eq!(hulls.ranges.len(), 2);
        let merged = hulls
            .ranges
            .iter()
            .find(|(known, _)| known.is_same_buffer(&buffer))
            .unwrap();
        assert_eq!(merged.1, 0..300);
        let at = hulls.image_of(&buffer, &(10..290)).unwrap();
        assert!(hulls.ranges[at].0.is_same_buffer(&buffer));
        assert_eq!(hulls.image_of(&buffer, &(10..301)), None);
        let at = hulls.image_of(&other, &(60..70)).unwrap();
        assert!(hulls.ranges[at].0.is_same_buffer(&other));
        // A refusal changes nothing.
        let before: Vec<_> = hulls
            .ranges
            .iter()
            .map(|(_, range)| range.clone())
            .collect();
        assert!(!hulls.admit(&buffer, &(0..MAX_IMAGE_BYTES + 1)));
        let after: Vec<_> = hulls
            .ranges
            .iter()
            .map(|(_, range)| range.clone())
            .collect();
        assert_eq!(after, before);
        assert_eq!(hulls.total(), 300 + 100);
    }
}
