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
use std::cell::Cell;

/// Words before the first descriptor: loads, stores and member reads generated code counted,
/// and the number of descriptors.
pub(super) const HEADER_WORDS: usize = 4;
pub(super) const COUNTER_LOADS: i32 = 0;
pub(super) const COUNTER_STORES: i32 = 8;
pub(super) const COUNTER_MEMBERS: i32 = 16;
pub(super) const DESCRIPTOR_COUNT: i32 = 24;

/// Words of one descriptor, and what each holds.
const DESCRIPTOR_WORDS: usize = 12;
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

/// The byte offset of the first descriptor and the bytes between descriptors.
pub(super) const FIRST_DESCRIPTOR: i32 = (HEADER_WORDS * 8) as i32;
pub(super) const DESCRIPTOR_STRIDE: i32 = (DESCRIPTOR_WORDS * 8) as i32;

const NO_HINT: u64 = u64::MAX;

/// The most descriptors one entry has, the most buffers, the most bytes one buffer's image
/// holds and the most all images hold.
const MAX_DESCRIPTORS: usize = 8;
const MAX_IMAGES: usize = 4;
const MAX_IMAGE_BYTES: usize = 1 << 15;
const MAX_TOTAL_BYTES: usize = 1 << 16;
/// The bytes of a view a window covers before an access has missed it, and the most it grows to.
const START_SPAN_BYTES: u32 = 1 << 10;
const MAX_SPAN_BYTES: u32 = 1 << 15;
/// Window starts are multiples of this many elements, so a window begins on a cache line.
const ALIGN_ELEMENTS: usize = 64;

/// Entries in a row that find no view before the plan stops looking for a while.
const EMPTY_AFTER: u32 = 4;
/// Entries watched before the plan judges what its windows earn.
const JUDGE_AFTER: u32 = 16;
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

/// Where the next window of the view at one position of the frame is placed, and how big.
#[derive(Debug, Default)]
struct Hint {
    center: Cell<u64>,
    span_bytes: Cell<u32>,
}

/// What a block's typed sites ask of windows, and how well they have paid.
#[derive(Debug, Default)]
pub(super) struct TypedPlan {
    /// Whether any site of the block has a typed fast path.
    sites: bool,
    /// The members those sites read.
    members: u64,
    hints: [Hint; MAX_DESCRIPTORS],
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

/// A view found in the frame and the part of it a window covers.
struct Candidate {
    word: u64,
    ordinal: usize,
    view: WindowView,
    members: u64,
    /// The elements `first..first + count`, and the bytes of the buffer they occupy.
    first: usize,
    count: usize,
    bytes: std::ops::Range<usize>,
}

/// The buffers the candidates lie in and the hull of the bytes each needs.
struct Hulls {
    buffers: Vec<(crate::buffers::ArrayBuffer, std::ops::Range<usize>)>,
}

impl Hulls {
    /// Admits `bytes` of `buffer`, or says it would pass a cap. Returns the buffer's position.
    fn admit(
        &mut self,
        buffer: &crate::buffers::ArrayBuffer,
        bytes: &std::ops::Range<usize>,
    ) -> Option<usize> {
        let found = self
            .buffers
            .iter()
            .position(|(known, _)| known.is_same_buffer(buffer));
        let total: usize = self.buffers.iter().map(|(_, range)| range.len()).sum();
        let (index, grown) = match found {
            Some(index) => {
                let old = &self.buffers[index].1;
                (index, old.start.min(bytes.start)..old.end.max(bytes.end))
            }
            None if self.buffers.len() < MAX_IMAGES => (self.buffers.len(), bytes.clone()),
            None => return None,
        };
        let others = total - self.buffers.get(index).map_or(0, |(_, r)| r.len());
        if grown.len() > MAX_IMAGE_BYTES || others + grown.len() > MAX_TOTAL_BYTES {
            return None;
        }
        if index == self.buffers.len() {
            self.buffers.push((buffer.clone(), grown));
        } else {
            self.buffers[index].1 = grown;
        }
        Some(index)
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

    /// The elements of a view of `length` elements of `size` bytes that its window covers, given
    /// the hint of its position in the frame.
    fn window_of(&self, ordinal: usize, length: usize, size: usize) -> (usize, usize) {
        let hint = &self.hints[ordinal];
        let span = match hint.span_bytes.get() {
            0 => START_SPAN_BYTES,
            span => span,
        } as usize;
        let elements = (span / size).max(ALIGN_ELEMENTS);
        if length <= elements {
            return (0, length);
        }
        let center = usize::try_from(hint.center.get())
            .unwrap_or(0)
            .min(length - 1);
        let mut first = center.saturating_sub(elements / 2) & !(ALIGN_ELEMENTS - 1);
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
        let mut hulls = Hulls {
            buffers: Vec::new(),
        };
        let mut admitted: Vec<(Candidate, usize)> = Vec::new();
        let mut left_out = 0usize;
        for (ordinal, (word, view, members)) in views.into_iter().enumerate() {
            let size = view.element.size();
            let (first, count) = self.window_of(ordinal, view.length, size);
            let start = view.byte_offset + first * size;
            let bytes = start..start + count * size;
            match hulls.admit(&view.buffer, &bytes) {
                Some(image) => admitted.push((
                    Candidate {
                        word,
                        ordinal,
                        view,
                        members,
                        first,
                        count,
                        bytes,
                    },
                    image,
                )),
                None => left_out += 1,
            }
        }
        let mut images: Vec<Option<BufferImage>> = hulls
            .buffers
            .iter()
            .map(|(buffer, range)| BufferImage::read(buffer, range.start, range.len()))
            .collect();

        let mut table = vec![0u64; HEADER_WORDS + admitted.len() * DESCRIPTOR_WORDS];
        let mut described = Vec::with_capacity(admitted.len());
        for (candidate, image_index) in admitted {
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
            described.push(Described {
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
            self.note(|stats| stats.left_out += left_out);
            self.found_nothing();
            return None;
        }
        self.health.empty.set(0);
        table[3] = described.len() as u64;
        let image_bytes: usize = images.iter().flatten().map(BufferImage::len).sum();
        self.note(|stats| {
            stats.fills += 1;
            stats.images += images.iter().flatten().count();
            stats.bytes_copied += image_bytes;
            stats.descriptors += described.len();
            stats.left_out += left_out;
        });
        Some(Windows {
            table,
            images,
            described,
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
        // A window pays when the accesses it answers cost more than copying its bytes twice.
        let entries = u64::from(health.entries.get());
        let wanted = entries * 4 + health.bytes.get() / 1024;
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

    /// Places the window of the view at `ordinal` for the next entry, given the last index an
    /// access tried and the window it tried it in: where it was working, and a larger span when
    /// it was working outside the window.
    fn learn(&self, ordinal: usize, tried: u64, window: &Described) {
        if tried == NO_HINT || tried >= window.length as u64 {
            return;
        }
        let hint = &self.hints[ordinal];
        hint.center.set(tried);
        let inside = (window.first as u64..(window.first + window.count) as u64).contains(&tried);
        if !inside {
            let span = hint.span_bytes.get().max(START_SPAN_BYTES);
            hint.span_bytes.set((span * 2).min(MAX_SPAN_BYTES));
            self.note(|stats| stats.window_moves += 1);
        }
    }
}

/// What a built descriptor needs to be read back after the run.
#[derive(Debug)]
struct Described {
    /// The position of the view in the frame, which names its hint.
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
            plan.learn(window.ordinal, self.table[base + 11], window);
        }
        for (image, range) in self.images.iter_mut().zip(dirty) {
            let (Some(image), Some((from, to))) = (image.as_mut(), range) else {
                continue;
            };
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
        plan.account(&self, counts);
        Ok(())
    }
}
