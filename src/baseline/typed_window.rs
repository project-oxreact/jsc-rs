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

use crate::buffers::ElementType;
use crate::interpreter::RuntimeValue;
use crate::interpreter::typed_access::{
    BufferImage, Typed, ViewMember, WindowView, view_member_load, window_view,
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
const DESCRIPTOR_WORDS: usize = 13;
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

/// Entries in a row that find no view before the plan stops looking for a while.
const EMPTY_AFTER: u32 = 4;
/// Entries watched before the plan judges what its windows earn, and before one view's window
/// is judged on what it earned for that view alone.
const JUDGE_AFTER: u32 = 16;
const JUDGE_VIEW_AFTER: u32 = 8;
/// The longest a plan goes without windows before it tries again.
const MAX_BACKOFF: u32 = 4096;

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
    /// The elements `first..first + count`, and the bytes of the buffer they occupy.
    first: usize,
    count: usize,
    bytes: std::ops::Range<usize>,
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
        let mut kept: Vec<(crate::buffers::ArrayBuffer, std::ops::Range<usize>)> = Vec::new();
        let mut changed = true;
        let mut rest: Vec<_> = self.ranges.clone();
        // Merging can make a range meet one it did not meet before, so go on until none moves.
        while changed {
            changed = false;
            kept.clear();
            for (known, range) in rest.drain(..) {
                if known.is_same_buffer(buffer)
                    && range.start <= merged.end
                    && merged.start <= range.end
                {
                    merged = merged.start.min(range.start)..merged.end.max(range.end);
                    changed = true;
                } else {
                    kept.push((known, range));
                }
            }
            rest = std::mem::take(&mut kept);
        }
        rest.push((buffer.clone(), merged.clone()));
        let total: usize = rest.iter().map(|(_, range)| range.len()).sum();
        if merged.len() > MAX_IMAGE_BYTES || total > MAX_TOTAL_BYTES || rest.len() > MAX_IMAGES {
            return false;
        }
        self.ranges = rest;
        true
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
            self.found_nothing();
            return None;
        }

        // The window of each view, and the one image per buffer that holds them all.
        let mut hulls = Hulls { ranges: Vec::new() };
        let mut admitted: Vec<Candidate> = Vec::new();
        let mut left_out = 0usize;
        let mut muted = 0usize;
        // The same view is often in the frame under several cell words, a local, an argument and
        // the temporaries a computed access copies it to. What is learned about a view, where its
        // window goes, whether its windows pay, is learned once for all of them.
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
            if hulls.admit(&view.buffer, &bytes) {
                admitted.push(Candidate {
                    word,
                    pos: at,
                    ordinal,
                    view,
                    members,
                    first,
                    count,
                    bytes,
                });
            } else {
                left_out += 1;
            }
        }
        // An image starts from the bytes the last entry kept for the buffer when the buffer's
        // epoch is the one they were kept at and they meet the range wanted, so that only the
        // part beyond them is read. Otherwise the range is read whole.
        let mut images: Vec<Option<BufferImage>> = Vec::with_capacity(hulls.ranges.len());
        let mut entered: Vec<Option<u64>> = Vec::with_capacity(hulls.ranges.len());
        let mut read_bytes: Vec<usize> = Vec::with_capacity(hulls.ranges.len());
        let (mut reused, mut bytes_reused) = (0usize, 0usize);
        for (buffer, range) in &hulls.ranges {
            let epoch = buffer.mutation_epoch();
            entered.push(epoch);
            let kept = epoch
                .and_then(|epoch| pool.iter().position(|kept| kept.epoch == epoch))
                .map(|at| pool.swap_remove(at));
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

        let mut table = vec![0u64; HEADER_WORDS + admitted.len() * DESCRIPTOR_WORDS];
        let mut described = Vec::with_capacity(admitted.len());
        for candidate in admitted {
            let Some(image_index) = hulls.image_of(&candidate.view.buffer, &candidate.bytes) else {
                left_out += 1;
                continue;
            };
            let (Some(kind), Some(image)) = (
                kind_code(candidate.view.element),
                images[image_index].as_mut(),
            ) else {
                left_out += 1;
                continue;
            };
            let offset = candidate.bytes.start - image.start();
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
            described.push(Described {
                pos: candidate.pos,
                ordinal: candidate.ordinal,
                image: image_index,
                offset,
                size: view.element.size(),
                first: candidate.first,
                count: candidate.count,
                length: view.length,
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

    /// Places the next window of the stream at `pos` from the last index its accesses tried and
    /// the window they tried it in: where it was working, which way it is moving, and a larger
    /// span when it was working outside the window.
    fn place(&self, pos: usize, tried: u64, window: &Described) {
        let state = &self.streams[pos];
        if tried == NO_HINT || tried >= window.length as u64 {
            return;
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
        let inside = (window.first as u64..(window.first + window.count) as u64).contains(&tried);
        if !inside {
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
            plan.place(window.pos, self.table[base + 11], window);
            let cost = if self.read_bytes[window.image] > 0 {
                (window.count * window.size) as u64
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
                let (start, bytes) = image.into_bytes();
                kept.push(Retained {
                    epoch,
                    start,
                    bytes,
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
        self.place(ordinal, tried, window);
        let cost = if copied {
            (window.count * window.size) as u64
        } else {
            0
        };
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
}
