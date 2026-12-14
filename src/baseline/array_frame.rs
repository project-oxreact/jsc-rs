// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Owned numeric copies of hot dense arrays, laid out for native code to read and write.
//!
//! Native code cannot read a heap object and is never given the address of one. At an entry of
//! a block that reads or writes array elements, the arrays that registers hold are copied into
//! the words of the entry's scratch frame when they are plain data worth having: an ordinary
//! array of at most [`MAX_ELEMENTS`] numbers with no hole, accessor, string, object or other
//! value. Native code then answers `array[index]` and `array.length` from those words, replaces
//! elements in them, appends within the room they have and shortens them, and sends everything
//! else to the property handoff it would have used anyway. When native code leaves, whatever it
//! changed is put back in the array before anything else can look at it.
//!
//! The words follow the constants in the scratch frame:
//!
//! ```text
//! locals | arguments | constants | descriptor | data of every admitted array
//! ```
//!
//! The descriptor is the counters, [`SLOTS`] handle slots and [`SLOTS`] records. A handle slot
//! names a register by its handle word (see `FrameScratch::handle_of`) and says where the record
//! of the array in it is. A record holds the length, the byte offset of the first element from
//! the first constant, the room for elements, what a store may do and the range of elements
//! stored to. Two registers that hold the same array have two slots and one record, so a store
//! through either is seen through both. Native code holds the constants base and the number of
//! constants is known when it is compiled, so it finds the descriptor at a fixed distance from
//! that base. Nothing in it is an address, and no field of `NativeFrameContext` is used or added.
//!
//! Why an access to an admitted array is exact. An index below `length` of such an array holds
//! its own data element, so what an ordinary read returns does not depend on the prototype
//! chain, the shape or the attributes of the element. A store replaces such an element only when
//! every element is writable, so it is the store the interpreter would make. A store at `length`
//! appends only when the array is extensible, its `length` is writable and no prototype holds an
//! indexed property or is exotic, which is what the interpreter's own store would find, and only
//! within the room reserved after the elements. A shorter `length` is stored only when every
//! element can be deleted. Between the copy and the write-back nothing but native code runs: it
//! never calls, runs a getter or collects garbage, and every call and every property handoff
//! leaves it. The write-back puts the stored numbers in the array through the heap, in index
//! order, before the entry's registers are given back, so every exit leaves the array as the
//! interpreter would have. The copy never carries a value that needs the heap.
//!
//! A copy costs time in proportion to the array, so it is made only when it pays: after an entry
//! whose native accesses were few compared with the words copied, copying stops for a growing
//! number of entries.

use super::VirtualRegister;
use super::function::{EntryKind, ExecError};
use super::runtime::FrameScratch;
use crate::interpreter::{ObjectRef, RuntimeValue, Snapshot, WriteBack};
use std::cell::Cell;

/// Registers an entry can admit, and arrays it can copy.
pub(super) const SLOTS: usize = 8;
/// Counters, in the order of the words at the start of the descriptor.
pub(super) const GET_HITS: usize = 0;
pub(super) const LENGTH_HITS: usize = 1;
pub(super) const STORE_HITS: usize = 2;
pub(super) const APPEND_HITS: usize = 3;
pub(super) const SHRINK_HITS: usize = 4;
pub(super) const PUSH_HITS: usize = 5;
pub(super) const POP_HITS: usize = 6;
pub(super) const METHOD_HITS: usize = 7;
/// Index in the descriptor of the first handle slot, and words of a slot: the handle word and
/// the byte offset of its record from the first constant.
pub(super) const SLOT_BASE: usize = 8;
pub(super) const SLOT_WORDS: usize = 2;
/// Index in the descriptor of the first record, and words of a record.
pub(super) const RECORD_BASE: usize = SLOT_BASE + SLOTS * SLOT_WORDS;
pub(super) const RECORD_WORDS: usize = 8;
/// What a record holds, as word indexes in it.
pub(super) const R_LENGTH: usize = 0;
pub(super) const R_OFFSET: usize = 1;
pub(super) const R_CAPACITY: usize = 2;
pub(super) const R_FLAGS: usize = 3;
/// The range of element indexes stored to, `[lo, hi)`; empty when `lo >= hi`.
pub(super) const R_DIRTY_LO: usize = 4;
pub(super) const R_DIRTY_HI: usize = 5;
/// The least length the array had since the copy.
pub(super) const R_MIN_LENGTH: usize = 6;
/// Flags of a record.
pub(super) const FLAG_WRITABLE: u64 = 1;
pub(super) const FLAG_SHRINKABLE: u64 = 2;
/// A call of `push` (or `pop`) on the array finds the original function and is one the host
/// handles exactly: the same answer the compiled method check gets.
pub(super) const FLAG_PUSH: u64 = 4;
pub(super) const FLAG_POP: u64 = 8;
/// Words of the descriptor.
pub(super) const WORDS: usize = RECORD_BASE + SLOTS * RECORD_WORDS;
/// Most elements copied for all arrays of one entry.
pub(super) const MAX_ELEMENTS: u32 = 4096;
/// Room after the elements of an array that can be appended to: its length, at least this much.
const APPEND_ROOM: u32 = 32;
/// Arrays this short are always worth copying.
const SMALL: usize = 16;
/// The longest the copies pause for, and the longest after entries that copied nothing.
const MAX_BACKOFF: u32 = 1024;
const MAX_REFUSED_BACKOFF: u32 = 32;
/// Consecutive non-resume all-refused entries tolerated after a block has admitted a paying array,
/// so interleaved typed arrays or non-arrays do not knock dense array admissions into backoff.
const REFUSED_AFTER: u32 = 4;
/// Consecutive `PropertyResume` all-refused entries tolerated after a block has admitted a paying
/// array. Exceeds a single leaf call's property accesses while ensuring a hot loop whose array
/// becomes holey or gains an accessor still backs off promptly.
const RESUME_REFUSED_AFTER: u32 = 16;

/// Why an array a register holds was not admitted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refusals {
    /// Not an ordinary array: a proxy, an `arguments` object, a typed array or another object.
    pub not_array: usize,
    /// Longer than the copy limit.
    pub too_long: usize,
    /// A hole below `length`.
    pub hole: usize,
    /// An element that is not a number.
    pub not_number: usize,
    /// An element that is an accessor.
    pub accessor: usize,
}

impl Refusals {
    /// Every refusal.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.not_array + self.too_long + self.hole + self.not_number + self.accessor
    }
}

/// What native array accesses did, for the tier's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeArrayStats {
    /// Element reads generated code answered from a copy without leaving.
    pub gets: usize,
    /// `length` reads generated code answered from a copy without leaving.
    pub lengths: usize,
    /// Element stores that replaced a number in a copy, appends within a copy's room and
    /// assignments that shortened a copy, all without leaving.
    pub stores: usize,
    pub appends: usize,
    pub shrinks: usize,
    /// Calls of `push` and `pop` done in a copy, and method checks answered there.
    pub pushes: usize,
    pub pops: usize,
    pub method_checks: usize,
    /// Arrays copied into the frame of an entry.
    pub admitted: usize,
    /// Words of elements copied.
    pub words_copied: usize,
    /// Entries that did not copy because earlier copies did not pay.
    pub skipped: usize,
    /// Copies changed by native code and given back to their arrays, the elements written and
    /// the write-backs the heap refused. The last is always zero: nothing runs between the copy
    /// and the write-back.
    pub write_backs: usize,
    pub elements_written: usize,
    pub write_failures: usize,
    /// Why registers' arrays were not copied.
    pub refusals: Refusals,
}

impl NativeArrayStats {
    pub(crate) fn absorb(&mut self, other: Self) {
        self.gets += other.gets;
        self.lengths += other.lengths;
        self.stores += other.stores;
        self.appends += other.appends;
        self.shrinks += other.shrinks;
        self.pushes += other.pushes;
        self.pops += other.pops;
        self.method_checks += other.method_checks;
        self.admitted += other.admitted;
        self.words_copied += other.words_copied;
        self.skipped += other.skipped;
        self.write_backs += other.write_backs;
        self.elements_written += other.elements_written;
        self.write_failures += other.write_failures;
        self.refusals.not_array += other.refusals.not_array;
        self.refusals.too_long += other.refusals.too_long;
        self.refusals.hole += other.refusals.hole;
        self.refusals.not_number += other.refusals.not_number;
        self.refusals.accessor += other.refusals.accessor;
    }
}

/// Outcome of one admitted entry's array scan, used by [`Policy`] to decide backoff.
#[derive(Clone, Copy, Debug)]
enum PolicySample {
    Active { copied: usize, hits: u64 },
    AllRefused(EntryKind),
}

/// How many entries to leave uncopied, and for how long.
#[derive(Clone, Copy, Debug, Default)]
struct Policy {
    skip: u32,
    backoff: u32,
    /// Consecutive non-resume entries whose candidate arrays were all refused.
    refused_streak: u32,
    /// Consecutive `PropertyResume` entries whose candidate arrays were all refused.
    resume_refused_streak: u32,
    /// Whether this block has admitted at least one paying array copy.
    seen_paid: bool,
}

impl Policy {
    /// Whether this entry should copy.
    fn admits(&mut self) -> bool {
        if self.skip == 0 {
            return true;
        }
        self.skip -= 1;
        false
    }

    /// Learn from an entry that copied `copied` words and answered `hits` reads natively, or
    /// found every candidate refused. Once a block has admitted a paying array, a short run of
    /// refused entries (such as interleaved typed arrays) is tolerated before backing off, and
    /// mid-call property resumes use a separate bounded streak so one refused leaf call does not
    /// trigger backoff while a hot loop that turns holey/accessor still backs off cleanly.
    fn learn_sample(&mut self, sample: PolicySample) {
        match sample {
            PolicySample::Active { copied, hits } => {
                let pays = copied <= SMALL || hits.saturating_mul(4) >= copied as u64;
                if pays {
                    self.backoff = 0;
                    self.refused_streak = 0;
                    self.resume_refused_streak = 0;
                    if copied > 0 {
                        self.seen_paid = true;
                    }
                } else {
                    self.refused_streak = 0;
                    self.resume_refused_streak = 0;
                    self.backoff = (self.backoff * 2 + 4).min(MAX_BACKOFF);
                    self.skip = self.backoff;
                }
            }
            PolicySample::AllRefused(entry) => {
                if self.seen_paid {
                    if matches!(entry, EntryKind::PropertyResume(_)) {
                        self.resume_refused_streak = self.resume_refused_streak.saturating_add(1);
                        if self.resume_refused_streak < RESUME_REFUSED_AFTER {
                            return;
                        }
                    } else {
                        self.resume_refused_streak = 0;
                        self.refused_streak = self.refused_streak.saturating_add(1);
                        if self.refused_streak < REFUSED_AFTER {
                            return;
                        }
                    }
                }
                self.refused_streak = 0;
                self.resume_refused_streak = 0;
                // A scan that found nothing to copy costs little and the next array may be one
                // that can be, so it never pauses for as long as copies that were made and wasted.
                self.backoff = (self.backoff * 2 + 4).min(MAX_REFUSED_BACKOFF);
                self.skip = self.backoff;
            }
        }
    }

    #[cfg(test)]
    fn learn(&mut self, copied: usize, hits: u64, futile: bool) {
        let sample = if futile {
            PolicySample::AllRefused(EntryKind::FunctionEntry)
        } else {
            PolicySample::Active { copied, hits }
        };
        self.learn_sample(sample);
    }
}

/// What a block's array sites ask of an entry, and how well the copies have paid.
#[derive(Debug, Default)]
pub(super) struct ArrayPlan {
    /// The registers whose arrays native reads can name, in the order they are admitted.
    ///
    /// A site reads the word of its base register. That word is the handle of the register
    /// itself or, once native code has moved a register into the base, the handle of the source.
    /// The sources come first: a block that moves its parameters into locals and those into
    /// temporaries reads through the temporaries with the handles of the locals.
    bases: Vec<VirtualRegister>,
    policy: Cell<Policy>,
    pending: Cell<NativeArrayStats>,
    /// Which of `push` and `pop` the block calls natively, so that the copies of its arrays
    /// are checked for the original methods.
    methods: Cell<u8>,
    /// Whether any site in the block writes, appends, shrinks, pushes or pops an array copy.
    writes: bool,
}

/// An array an entry copied, and where its words are.
struct Copied<'a> {
    object: &'a ObjectRef,
    /// Index in the frame words of the first element, and the room after it in elements.
    at: usize,
    capacity: u32,
    length: u32,
}

/// What one entry copied.
#[derive(Default)]
pub(super) struct Admission<'a> {
    /// Index in the frame words of the first descriptor word.
    descriptor: usize,
    /// Words of elements copied, and words reserved in all, room included.
    copied: usize,
    reserved: usize,
    /// Whether this entry was allowed to copy.
    admitted: bool,
    /// Whether arrays were tried and every one was refused.
    futile: bool,
    records: [Option<Copied<'a>>; SLOTS],
}

impl ArrayPlan {
    /// Whether any site of the block reads or writes arrays natively.
    pub(super) fn reads(&self) -> bool {
        !self.bases.is_empty()
    }

    /// Note that the block calls `push` or `pop` natively.
    pub(super) fn use_method(&mut self, push: bool) {
        self.writes = true;
        self.methods
            .set(self.methods.get() | if push { 1 } else { 2 });
    }

    /// Note that the block mutates an array copy (store, append, or length shrink).
    pub(super) fn mark_writes(&mut self) {
        self.writes = true;
    }

    /// Note a register a site takes its array from.
    pub(super) fn use_base(&mut self, register: VirtualRegister) {
        if !matches!(register, VirtualRegister::Constant(_)) && !self.bases.contains(&register) {
            self.bases.push(register);
        }
    }

    /// Add the registers moved into the bases, and those moved into those, and put the farthest
    /// sources first. `moves` lists `(destination, source)` of every register move.
    pub(super) fn close(&mut self, moves: &[(VirtualRegister, VirtualRegister)]) {
        let mut next = 0;
        while next < self.bases.len() {
            let register = self.bases[next];
            next += 1;
            for &(_, source) in moves.iter().filter(|(to, _)| *to == register) {
                self.use_base(source);
            }
        }
        self.bases.reverse();
    }

    /// What the plan did since the last call.
    pub(super) fn take_stats(&self) -> NativeArrayStats {
        self.pending.take()
    }

    fn note(&self, change: impl FnOnce(&mut NativeArrayStats)) {
        let mut stats = self.pending.get();
        change(&mut stats);
        self.pending.set(stats);
    }

    /// Append the descriptor and the copies to the words of a marshaled frame. The descriptor
    /// is always there when the block reads arrays, and empty when nothing was admitted.
    pub(super) fn enter<'a>(
        &self,
        scratch: &mut FrameScratch,
        locals: &'a [RuntimeValue],
        arguments: &'a [RuntimeValue],
    ) -> Admission<'a> {
        let descriptor = scratch.words.len();
        scratch.words.resize(descriptor + WORDS, 0);
        let mut admission = Admission {
            descriptor,
            ..Admission::default()
        };
        let mut policy = self.policy.get();
        let admits = policy.admits();
        self.policy.set(policy);
        if !admits {
            self.note(|stats| stats.skipped += 1);
            return admission;
        }
        admission.admitted = true;
        let first_constant = locals.len() + arguments.len();
        let mut records = 0;
        let mut slots = 0;
        let mut refused = Refusals::default();
        for register in &self.bases {
            if slots == SLOTS {
                break;
            }
            let (position, value) = match *register {
                VirtualRegister::Local(index) => (index as usize, locals.get(index as usize)),
                VirtualRegister::Argument(index) => {
                    (locals.len() + index as usize, arguments.get(index as usize))
                }
                VirtualRegister::Constant(_) => continue,
            };
            let Some(RuntimeValue::Object(object)) = value else {
                continue;
            };
            let Some(handle) = scratch.handle_of(position) else {
                continue;
            };
            let known = admission.records[..records].iter().position(|copied| {
                copied
                    .as_ref()
                    .is_some_and(|copied| copied.object == object)
            });
            let record = match known {
                Some(record) => record,
                None if records == SLOTS => continue,
                None => {
                    let start = scratch.words.len();
                    let room = MAX_ELEMENTS.saturating_sub(admission.reserved as u32);
                    match object.baseline_numeric_snapshot(room, &mut scratch.words) {
                        Ok(Snapshot::Taken {
                            length,
                            writable,
                            shrinkable,
                            appendable,
                        }) => {
                            let spare = if self.writes && appendable {
                                APPEND_ROOM.max(length).min(
                                    MAX_ELEMENTS.saturating_sub(admission.copied as u32 + length),
                                )
                            } else {
                                0
                            };
                            let capacity = length + spare;
                            if spare > 0 {
                                scratch.words.resize(start + capacity as usize, 0);
                            }
                            admission.copied += length as usize;
                            admission.reserved += capacity as usize;
                            let base = descriptor + RECORD_BASE + records * RECORD_WORDS;
                            let words = &mut scratch.words;
                            words[base + R_LENGTH] = u64::from(length);
                            words[base + R_OFFSET] = (start - first_constant) as u64 * 8;
                            words[base + R_CAPACITY] = u64::from(capacity);
                            let methods = self.methods.get();
                            let wanted = [methods & 1 != 0, methods & 2 != 0];
                            let plain = if wanted[0] || wanted[1] {
                                object.baseline_plain_mutators(wanted).unwrap_or([false; 2])
                            } else {
                                [false; 2]
                            };
                            words[base + R_FLAGS] = if writable { FLAG_WRITABLE } else { 0 }
                                | if shrinkable { FLAG_SHRINKABLE } else { 0 }
                                | if plain[0] { FLAG_PUSH } else { 0 }
                                | if plain[1] { FLAG_POP } else { 0 };
                            words[base + R_DIRTY_LO] = u64::MAX;
                            words[base + R_DIRTY_HI] = 0;
                            words[base + R_MIN_LENGTH] = u64::from(length);
                            admission.records[records] = Some(Copied {
                                object,
                                at: start,
                                capacity,
                                length,
                            });
                            records += 1;
                            records - 1
                        }
                        Ok(Snapshot::NotArray) => {
                            refused.not_array += 1;
                            continue;
                        }
                        Ok(Snapshot::TooLong) => {
                            refused.too_long += 1;
                            continue;
                        }
                        Ok(Snapshot::Hole) => {
                            refused.hole += 1;
                            continue;
                        }
                        Ok(Snapshot::NotNumber) => {
                            refused.not_number += 1;
                            continue;
                        }
                        Ok(Snapshot::Accessor) => {
                            refused.accessor += 1;
                            continue;
                        }
                        Err(_) => continue,
                    }
                }
            };
            let record_offset =
                (descriptor + RECORD_BASE + record * RECORD_WORDS - first_constant) as u64 * 8;
            let slot = descriptor + SLOT_BASE + slots * SLOT_WORDS;
            scratch.words[slot] = handle;
            scratch.words[slot + 1] = record_offset;
            slots += 1;
        }
        admission.futile = records == 0 && refused.total() > 0;
        self.note(|stats| {
            stats.admitted += records;
            stats.words_copied += admission.copied;
            stats.refusals.not_array += refused.not_array;
            stats.refusals.too_long += refused.too_long;
            stats.refusals.hole += refused.hole;
            stats.refusals.not_number += refused.not_number;
            stats.refusals.accessor += refused.accessor;
        });
        admission
    }

    /// Run after native code left, before anything can look at the arrays: give what native
    /// code stored back to the arrays, count what it answered and learn whether the copies paid.
    pub(super) fn leave(
        &self,
        scratch: &FrameScratch,
        admission: &Admission<'_>,
        entry: EntryKind,
    ) -> Result<(), ExecError> {
        let words = &scratch.words;
        let at = admission.descriptor;
        let counted = |index: usize| words[at + index] as usize;
        let (gets, lengths) = (counted(GET_HITS), counted(LENGTH_HITS));
        let (stores, appends, shrinks, pushes, pops, checks) = if self.writes {
            (
                counted(STORE_HITS),
                counted(APPEND_HITS),
                counted(SHRINK_HITS),
                counted(PUSH_HITS),
                counted(POP_HITS),
                counted(METHOD_HITS),
            )
        } else {
            (0, 0, 0, 0, 0, 0)
        };
        self.note(|stats| {
            stats.gets += gets;
            stats.lengths += lengths;
            stats.stores += stores;
            stats.appends += appends;
            stats.shrinks += shrinks;
            stats.pushes += pushes;
            stats.pops += pops;
            stats.method_checks += checks;
        });
        let mut outcome = Ok(());
        if self.writes && stores + appends + shrinks + pushes + pops > 0 {
            for (record, copied) in admission.records.iter().enumerate() {
                let Some(copied) = copied else { continue };
                let base = at + RECORD_BASE + record * RECORD_WORDS;
                let field = |index: usize| words[base + index];
                let length = field(R_LENGTH) as u32;
                let minimum = field(R_MIN_LENGTH) as u32;
                let (lo, hi) = (field(R_DIRTY_LO), field(R_DIRTY_HI));
                if lo >= hi && length == copied.length && minimum == copied.length {
                    continue;
                }
                let dirty = if lo >= hi { 0..0 } else { lo as u32..hi as u32 };
                let back = WriteBack {
                    words: &words[copied.at..copied.at + copied.capacity as usize],
                    original: copied.length,
                    minimum,
                    length,
                    dirty: dirty.clone(),
                };
                let written = dirty.end.min(length).saturating_sub(dirty.start);
                match copied.object.baseline_write_back(&back) {
                    Ok(true) => self.note(|stats| {
                        stats.write_backs += 1;
                        stats.elements_written += written as usize;
                    }),
                    _ => {
                        self.note(|stats| stats.write_failures += 1);
                        outcome = Err(ExecError::ArrayWriteBack);
                    }
                }
            }
        }
        if admission.admitted {
            let mut policy = self.policy.get();
            let sample = if admission.futile {
                PolicySample::AllRefused(entry)
            } else {
                PolicySample::Active {
                    copied: admission.copied,
                    hits: (gets + lengths + stores + appends + shrinks + pushes + pops + checks)
                        as u64,
                }
            };
            policy.learn_sample(sample);
            self.policy.set(policy);
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::baseline::VirtualRegister::{Argument, Local};

    #[test]
    fn copies_that_pay_are_made_every_entry_and_those_that_do_not_back_off() {
        let mut policy = Policy::default();
        policy.learn(SMALL, 0, false);
        assert!(policy.admits());
        policy.learn(1000, 0, false);
        let first = policy.skip;
        assert!(first > 0);
        for _ in 0..first {
            assert!(!policy.admits());
        }
        assert!(policy.admits());
        policy.learn(1000, 0, false);
        assert!(policy.skip > first);
        policy.skip = 0;
        policy.learn(1000, 250, false);
        assert_eq!(policy.backoff, 0);
        assert!(policy.admits());
    }

    #[test]
    fn entries_whose_arrays_were_all_refused_back_off_even_when_nothing_was_copied() {
        let mut policy = Policy::default();
        policy.learn(0, 0, true);
        assert!(policy.skip > 0);
        policy.skip = 0;
        policy.learn(0, 0, false);
        assert_eq!(policy.backoff, 0);
    }

    #[test]
    fn the_pause_never_grows_past_its_limit() {
        let mut policy = Policy::default();
        for _ in 0..40 {
            policy.learn(4096, 0, false);
        }
        assert_eq!(policy.skip, MAX_BACKOFF);
    }

    #[test]
    fn bases_are_their_move_sources_farthest_first_without_repeats() {
        let mut plan = ArrayPlan::default();
        plan.use_base(Local(3));
        plan.use_base(Local(3));
        plan.use_base(VirtualRegister::Constant(0));
        plan.close(&[
            (Local(1), Argument(0)),
            (Local(3), Local(1)),
            (Local(3), Local(1)),
        ]);
        assert_eq!(plan.bases, [Argument(0), Local(1), Local(3)]);
    }

    #[test]
    fn registers_that_are_never_moved_into_a_base_are_not_candidates() {
        let mut plan = ArrayPlan::default();
        plan.use_base(Local(2));
        plan.close(&[(Local(5), Argument(1)), (Local(2), Local(2))]);
        assert_eq!(plan.bases, [Local(2)]);
    }

    #[test]
    fn interleaved_refusals_after_a_paying_array_stay_active_until_sustained() {
        let mut policy = Policy::default();
        // A paying dense array arms polymorphism tolerance.
        policy.learn_sample(PolicySample::Active { copied: 4, hits: 4 });
        assert!(policy.admits());
        // Up to REFUSED_AFTER - 1 interleaved non-array calls do not skip the next dense array.
        for _ in 0..(REFUSED_AFTER - 1) {
            policy.learn_sample(PolicySample::AllRefused(EntryKind::FunctionEntry));
            assert!(policy.admits());
        }
        // Mid-call property resumes on a refused receiver do not amplify a short leaf call,
        // but sustained PropertyResume refusals (e.g. a hot loop whose array became holey) still
        // back off once RESUME_REFUSED_AFTER is reached.
        for _ in 0..(RESUME_REFUSED_AFTER - 1) {
            policy.learn_sample(PolicySample::AllRefused(EntryKind::PropertyResume(7)));
            assert!(policy.admits());
        }
        policy.learn_sample(PolicySample::AllRefused(EntryKind::PropertyResume(7)));
        assert!(policy.skip > 0);
        policy.skip = 0;
        // A paying dense array resets both streaks.
        policy.learn_sample(PolicySample::Active { copied: 4, hits: 4 });
        assert_eq!(policy.refused_streak, 0);
        assert_eq!(policy.resume_refused_streak, 0);
        // Sustained non-resume refusals (REFUSED_AFTER in a row) still back off cleanly.
        for _ in 0..REFUSED_AFTER {
            policy.learn_sample(PolicySample::AllRefused(EntryKind::FunctionEntry));
        }
        assert!(policy.skip > 0);
    }
}
