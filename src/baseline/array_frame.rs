// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Owned numeric copies of hot dense arrays, laid out for native code to read.
//!
//! Native code cannot read a heap object and is never given the address of one. At an entry of
//! a block that reads array elements, the arrays that registers hold are copied into the words
//! of the entry's scratch frame when they are plain data worth reading: an ordinary array of at
//! most [`MAX_ELEMENTS`] numbers with no hole, accessor, string, object or other value. Native
//! code then answers `array[index]` and `array.length` from those words, and sends everything
//! else to the property handoff it would have used anyway.
//!
//! The words follow the constants in the scratch frame:
//!
//! ```text
//! locals | arguments | constants | descriptor | data of every admitted array
//! ```
//!
//! The descriptor is [`SLOTS`] slots of [`SLOT_WORDS`] words and the counters. A slot names a
//! register by its handle word (see `FrameScratch::handle_of`) and gives the length of the array
//! in it and the offset of its first element from the first constant in bytes. Native code holds
//! the constants base and the number of constants is known when it is compiled, so it finds the
//! descriptor at a fixed distance from that base. Nothing in it is an address, and no field of
//! `NativeFrameContext` is used or added.
//!
//! Why a read of an admitted array is exact. An index below `length` of such an array holds its
//! own data element, so what an ordinary read returns does not depend on the prototype chain,
//! the shape or the attributes of the element. What it does depend on is that no element or
//! `length` changes between the copy and the read. The copy is made at the entry and native code
//! runs only until the next exit, and during that time nothing but native code runs: it never
//! calls, runs a getter or collects garbage. Every call and every property handoff leaves native
//! code, and the next entry copies again from the live array. The copy never carries a value
//! that needs the heap.
//!
//! A copy costs time in proportion to the array, so it is made only when it pays: after an entry
//! whose native reads were few compared with the words copied, copying stops for a growing
//! number of entries.

use super::VirtualRegister;
use super::function::ExecError;
use super::runtime::FrameScratch;
use crate::interpreter::{ObjectRef, RuntimeValue, Snapshot};
use std::cell::Cell;

/// Registers an entry can admit.
pub(super) const SLOTS: usize = 8;
/// Words of one slot: handle word, length, offset in bytes of the first element.
pub(super) const SLOT_WORDS: usize = 3;
/// Index in the descriptor of the counter of element reads answered natively.
pub(super) const GET_HITS: usize = SLOTS * SLOT_WORDS;
/// Index in the descriptor of the counter of `length` reads answered natively.
pub(super) const LENGTH_HITS: usize = GET_HITS + 1;
/// Words of the descriptor.
pub(super) const WORDS: usize = LENGTH_HITS + 1;
/// Most elements copied for all arrays of one entry.
pub(super) const MAX_ELEMENTS: u32 = 4096;
/// Arrays this short are always worth copying.
const SMALL: usize = 16;
/// The longest the copies pause for.
const MAX_BACKOFF: u32 = 1024;

/// The index, relative to the first constant, of word `field` of slot `slot` when the block
/// has `constants` constants.
pub(super) const fn word_index(constants: usize, slot: usize, field: usize) -> usize {
    constants + slot * SLOT_WORDS + field
}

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

/// What native array reads did, for the tier's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeArrayStats {
    /// Element reads generated code answered from a copy without leaving.
    pub gets: usize,
    /// `length` reads generated code answered from a copy without leaving.
    pub lengths: usize,
    /// Arrays copied into the frame of an entry.
    pub admitted: usize,
    /// Words of elements copied.
    pub words_copied: usize,
    /// Entries that did not copy because earlier copies did not pay.
    pub skipped: usize,
    /// Why registers' arrays were not copied.
    pub refusals: Refusals,
}

impl NativeArrayStats {
    pub(crate) fn absorb(&mut self, other: Self) {
        self.gets += other.gets;
        self.lengths += other.lengths;
        self.admitted += other.admitted;
        self.words_copied += other.words_copied;
        self.skipped += other.skipped;
        self.refusals.not_array += other.refusals.not_array;
        self.refusals.too_long += other.refusals.too_long;
        self.refusals.hole += other.refusals.hole;
        self.refusals.not_number += other.refusals.not_number;
        self.refusals.accessor += other.refusals.accessor;
    }
}

/// How many entries to leave uncopied, and for how long.
#[derive(Clone, Copy, Debug, Default)]
struct Policy {
    skip: u32,
    backoff: u32,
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

    /// Learn from an entry that copied `copied` words and answered `hits` reads natively.
    fn learn(&mut self, copied: usize, hits: u64) {
        let pays = copied <= SMALL || hits.saturating_mul(4) >= copied as u64;
        if pays {
            self.backoff = 0;
        } else {
            self.backoff = (self.backoff * 2 + 4).min(MAX_BACKOFF);
            self.skip = self.backoff;
        }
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
}

/// What one entry copied.
#[derive(Debug, Default)]
pub(super) struct Admission {
    /// Index in the frame words of the first descriptor word.
    descriptor: usize,
    /// Words of elements copied.
    copied: usize,
    /// Whether this entry was allowed to copy.
    admitted: bool,
}

impl ArrayPlan {
    /// Whether any site of the block reads arrays natively.
    pub(super) fn reads(&self) -> bool {
        !self.bases.is_empty()
    }

    /// Note a register a read site takes its array from.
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
    pub(super) fn enter(
        &self,
        scratch: &mut FrameScratch,
        locals: &[RuntimeValue],
        arguments: &[RuntimeValue],
    ) -> Result<Admission, ExecError> {
        let descriptor = scratch.words.len();
        scratch.words.resize(descriptor + WORDS, 0);
        let mut admission = Admission {
            descriptor,
            ..Admission::default()
        };
        let mut policy = self.policy.get();
        if !policy.admits() {
            self.policy.set(policy);
            self.note(|stats| stats.skipped += 1);
            return Ok(admission);
        }
        self.policy.set(policy);
        admission.admitted = true;
        let first_constant = locals.len() + arguments.len();
        let mut seen: [Option<(&ObjectRef, Taken)>; SLOTS] = [None; SLOTS];
        let mut seen_count = 0;
        let mut slots = 0;
        let mut refused = Refusals::default();
        let mut admitted = 0;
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
            let known = seen[..seen_count]
                .iter()
                .flatten()
                .find(|(other, _)| *other == object)
                .map(|(_, taken)| *taken);
            let taken = match known {
                Some(taken) => taken,
                None => {
                    let start = scratch.words.len();
                    let room = MAX_ELEMENTS.saturating_sub(admission.copied as u32);
                    let taken = match object.baseline_numeric_snapshot(room, &mut scratch.words) {
                        Ok(Snapshot::Taken { length, .. }) => {
                            admission.copied += length as usize;
                            admitted += 1;
                            Some((length, (start - first_constant) as u64 * 8))
                        }
                        Ok(Snapshot::NotArray) => {
                            refused.not_array += 1;
                            None
                        }
                        Ok(Snapshot::TooLong) => {
                            refused.too_long += 1;
                            None
                        }
                        Ok(Snapshot::Hole) => {
                            refused.hole += 1;
                            None
                        }
                        Ok(Snapshot::NotNumber) => {
                            refused.not_number += 1;
                            None
                        }
                        Ok(Snapshot::Accessor) => {
                            refused.accessor += 1;
                            None
                        }
                        Err(_) => None,
                    };
                    if seen_count < SLOTS {
                        seen[seen_count] = Some((object, taken));
                        seen_count += 1;
                    }
                    taken
                }
            };
            let Some((length, offset)) = taken else {
                continue;
            };
            let slot = descriptor + slots * SLOT_WORDS;
            scratch.words[slot] = handle;
            scratch.words[slot + 1] = u64::from(length);
            scratch.words[slot + 2] = offset;
            slots += 1;
        }
        self.note(|stats| {
            stats.admitted += admitted;
            stats.words_copied += admission.copied;
            stats.refusals.not_array += refused.not_array;
            stats.refusals.too_long += refused.too_long;
            stats.refusals.hole += refused.hole;
            stats.refusals.not_number += refused.not_number;
            stats.refusals.accessor += refused.accessor;
        });
        Ok(admission)
    }

    /// Run after native code left: count what it answered and learn whether the copies paid.
    pub(super) fn leave(&self, scratch: &FrameScratch, admission: &Admission) {
        let gets = scratch.words[admission.descriptor + GET_HITS];
        let lengths = scratch.words[admission.descriptor + LENGTH_HITS];
        self.note(|stats| {
            stats.gets += gets as usize;
            stats.lengths += lengths as usize;
        });
        if admission.admitted {
            let mut policy = self.policy.get();
            policy.learn(admission.copied, gets + lengths);
            self.policy.set(policy);
        }
    }
}

/// The length and byte offset of the copy of an array, or none if it was refused.
type Taken = Option<(u32, u64)>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::baseline::VirtualRegister::{Argument, Local};

    #[test]
    fn copies_that_pay_are_made_every_entry_and_those_that_do_not_back_off() {
        let mut policy = Policy::default();
        policy.learn(SMALL, 0);
        assert!(policy.admits());
        policy.learn(1000, 0);
        let first = policy.skip;
        assert!(first > 0);
        for _ in 0..first {
            assert!(!policy.admits());
        }
        assert!(policy.admits());
        policy.learn(1000, 0);
        assert!(policy.skip > first);
        policy.skip = 0;
        policy.learn(1000, 250);
        assert_eq!(policy.backoff, 0);
        assert!(policy.admits());
    }

    #[test]
    fn the_pause_never_grows_past_its_limit() {
        let mut policy = Policy::default();
        for _ in 0..40 {
            policy.learn(4096, 0);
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
}
