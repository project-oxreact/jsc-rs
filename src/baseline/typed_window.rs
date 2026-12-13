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
//! reads: one descriptor per cell word that is such a view, and an image of each fixed buffer
//! they lie in. The base of an access is usually a temporary the block copied from an argument
//! a moment before, so descriptors are found by the cell word itself, not by a register:
//! generated code scans the few descriptors for the word it holds. It touches an element only
//! after it has found one, checked that the key is an Int32 below the view's length, and that
//! the element type is one it converts exactly. Everything else leaves for the host at that
//! instruction, as it did before windows existed.
//!
//! [`Windows::leave`] runs after every exit, the budget exit and a slow exit included, and gives
//! each image a native store touched back to its buffer before anything can look at the buffer.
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
const DESCRIPTOR_WORDS: usize = 8;
pub(super) const D_CELL: i32 = 0;
pub(super) const D_DATA: i32 = 8;
pub(super) const D_LENGTH: i32 = 16;
pub(super) const D_KIND: i32 = 24;
pub(super) const D_BYTE_LENGTH: i32 = 32;
pub(super) const D_BYTE_OFFSET: i32 = 40;
pub(super) const D_MEMBERS: i32 = 48;
pub(super) const D_DIRTY: i32 = 56;

/// The byte offset of the first descriptor and the bytes between descriptors.
pub(super) const FIRST_DESCRIPTOR: i32 = (HEADER_WORDS * 8) as i32;
pub(super) const DESCRIPTOR_STRIDE: i32 = (DESCRIPTOR_WORDS * 8) as i32;

/// The most descriptors, buffers and bytes of them one entry has.
const MAX_DESCRIPTORS: usize = 8;
const MAX_IMAGES: usize = 4;
const MAX_TOTAL_BYTES: usize = 1 << 16;

/// Entries watched before the plan judges what its windows earn.
const JUDGE_AFTER: u32 = 16;
/// Entries in a row that find no view before the plan stops looking for a while.
const EMPTY_AFTER: u32 = 4;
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
        ElementType::Float16 | ElementType::BigInt64 | ElementType::BigUint64 => return None,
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

/// What a block's typed sites ask of windows, and how well they have paid.
#[derive(Debug, Default)]
pub(super) struct TypedPlan {
    /// Whether any site of the block has a typed fast path.
    sites: bool,
    /// The members those sites read.
    members: u64,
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

        let mut images: Vec<BufferImage> = Vec::new();
        let mut total = 0usize;
        let mut owners: Vec<Option<usize>> = Vec::with_capacity(views.len());
        for (_, view, _) in &views {
            let found = images.iter().position(|image| image.is_of(&view.buffer));
            let index = match found {
                Some(index) => Some(index),
                None if images.len() < MAX_IMAGES => {
                    let size = view.buffer.byte_length();
                    match BufferImage::read(&view.buffer) {
                        Some(image) if total + size <= MAX_TOTAL_BYTES => {
                            total += size;
                            images.push(image);
                            Some(images.len() - 1)
                        }
                        _ => None,
                    }
                }
                None => None,
            };
            owners.push(index);
        }

        // Descriptors only for views whose image exists and holds the whole view; the rest
        // are simply not in the table, and an access to one leaves for the host.
        let mut table = vec![0u64; HEADER_WORDS + views.len() * DESCRIPTOR_WORDS];
        let mut described = 0usize;
        let mut dirty_owner: Vec<usize> = Vec::new();
        for ((word, view, members), owner) in views.iter().zip(&owners) {
            let (Some(image), Some(kind)) = (*owner, kind_code(view.element)) else {
                continue;
            };
            let Some(extent) = view.byte_length().checked_add(view.byte_offset) else {
                continue;
            };
            if extent > images[image].len() {
                continue;
            }
            let address = images[image].bytes_mut().as_mut_ptr() as usize;
            let Some(address) = address.checked_add(view.byte_offset) else {
                continue;
            };
            let base = HEADER_WORDS + described * DESCRIPTOR_WORDS;
            table[base] = *word;
            table[base + 1] = address as u64;
            table[base + 2] = view.length as u64;
            table[base + 3] = kind;
            table[base + 4] = view.byte_length() as u64;
            table[base + 5] = view.byte_offset as u64;
            table[base + 6] = *members;
            dirty_owner.push(image);
            described += 1;
        }
        if described == 0 {
            self.found_nothing();
            return None;
        }
        self.health.empty.set(0);
        table[3] = described as u64;
        self.note(|stats| {
            stats.fills += 1;
            stats.images += images.len();
            stats.bytes_copied += total;
        });
        Some(Windows {
            table,
            images,
            owners: dirty_owner,
            image_bytes: total as u64,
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
}

/// The table and images of one native entry.
#[derive(Debug)]
pub(super) struct Windows {
    table: Vec<u64>,
    images: Vec<BufferImage>,
    /// The image each descriptor lies in.
    owners: Vec<usize>,
    image_bytes: u64,
}

impl Windows {
    /// The table generated code is given. Valid until `leave`.
    pub(super) fn table(&mut self) -> *mut u64 {
        self.table.as_mut_ptr()
    }

    /// Gives every image a native store touched back to its buffer.
    pub(super) fn leave(mut self, plan: &TypedPlan) -> Result<(), super::ExecError> {
        let counts = (
            self.table[0] as usize,
            self.table[1] as usize,
            self.table[2] as usize,
        );
        let mut dirty = vec![false; self.images.len()];
        for (slot, image) in self.owners.iter().enumerate() {
            if self.table[HEADER_WORDS + slot * DESCRIPTOR_WORDS + 7] != 0 {
                dirty[*image] = true;
            }
        }
        for (image, touched) in self.images.iter_mut().zip(dirty) {
            if !touched {
                continue;
            }
            let bytes = image.len();
            if image.write_back() {
                plan.note(|stats| {
                    stats.write_backs += 1;
                    stats.bytes_written += bytes;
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
