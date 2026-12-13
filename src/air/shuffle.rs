// Adapted from WebKit Source/JavaScriptCore/b3/air/AirEmitShuffle.cpp
// (shift and rotate decomposition, including stack-to-stack scratch),
// AirEmitShuffle.h (scratch rules and bank splitting), and AirCustom.cpp
// (one destination per shuffle).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Shuffle planner for one simultaneous set of register and stack copies.
//!
//! Each destination is written as if every source were read first. A chain
//! is emitted backwards, so a location is copied onward before it is
//! overwritten. A cycle parks one value in a scratch register and then runs
//! as a chain. The scratch is the first supplied register of that bank which
//! the shuffle does not mention, or, when none is supplied, the register
//! destination of a chain that runs after the use. A stack-to-stack copy
//! cannot move directly, so it loads into a scratch register and stores
//! back out. A cycle that still contains a stack-to-stack copy keeps a
//! second scratch register, because the first holds the parked value.
//! Immediates, addresses with a base or index, and architecture swap
//! instructions are not planned. Nothing is emitted.

use super::{Bank, MAX_TMP_INDEX, Tmp};
use std::collections::{BTreeMap, BTreeSet};

/// Copies accepted in one shuffle.
pub const MAX_SHUFFLE_COPIES: usize = 4_096;

/// Scratch candidates accepted for one bank.
pub const MAX_SCRATCHES: usize = 64;

/// A register or a stack slot in a shuffle.
///
/// A slot's index identifies that slot. It is not a frame offset, and two
/// indices are different locations even when their bytes would overlap.
/// The bank is the bank of the value stored there. GP and FP slots stay on
/// separate frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShuffleLoc {
    Reg(Tmp),
    Slot { bank: Bank, index: u32 },
}

impl ShuffleLoc {
    pub const fn reg(tmp: Tmp) -> Self {
        Self::Reg(tmp)
    }

    pub const fn slot(bank: Bank, index: u32) -> Self {
        Self::Slot { bank, index }
    }

    pub const fn bank(self) -> Bank {
        match self {
            Self::Reg(tmp) => tmp.bank,
            Self::Slot { bank, .. } => bank,
        }
    }

    const fn as_reg(self) -> Option<Tmp> {
        match self {
            Self::Reg(tmp) => Some(tmp),
            Self::Slot { .. } => None,
        }
    }

    const fn is_reg(self) -> bool {
        matches!(self, Self::Reg(_))
    }

    const fn is_slot(self) -> bool {
        matches!(self, Self::Slot { .. })
    }
}

impl std::fmt::Display for ShuffleLoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reg(tmp) => write!(f, "{tmp}"),
            Self::Slot { bank, index } => {
                let name = match bank {
                    Bank::Gp => "gp",
                    Bank::Fp => "fp",
                };
                write!(f, "{name}-slot{index}")
            }
        }
    }
}

/// One simultaneous copy. `width` is the move width in bytes: 4, 8, or 16.
/// A 16-byte copy is FP only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelCopy {
    pub src: ShuffleLoc,
    pub dst: ShuffleLoc,
    pub width: u32,
}

/// Scratch registers in priority order. The first register of that bank
/// which the shuffle does not mention carries stack-to-stack copies and
/// breaks cycles. The next free register is used when a cycle still has a
/// stack-to-stack copy. A register destination of a chain that runs later
/// fills a missing slot in this list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ShuffleScratch {
    pub gp: Vec<Tmp>,
    pub fp: Vec<Tmp>,
}

/// How one planned move relates to the shuffle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    /// A copy from the original shuffle, or one half of a stack-to-stack
    /// copy through a scratch register.
    Move,
    /// Park a cycle value in the scratch register.
    Save,
    /// Write the parked value into the cycle.
    Restore,
}

/// One move in the order it must run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShuffleStep {
    pub kind: StepKind,
    pub src: ShuffleLoc,
    pub dst: ShuffleLoc,
    pub width: u32,
}

/// Ordered moves that realize a simultaneous shuffle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShufflePlan {
    pub steps: Vec<ShuffleStep>,
}

/// Why a shuffle could not be planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShuffleError {
    CopyLimit {
        count: usize,
    },
    ScratchLimit {
        bank: Bank,
        count: usize,
    },
    DuplicateDestination {
        loc: ShuffleLoc,
    },
    BankMismatch {
        src: ShuffleLoc,
        dst: ShuffleLoc,
    },
    Width {
        dst: ShuffleLoc,
        bytes: u32,
    },
    TmpIndex {
        tmp: Tmp,
    },
    SlotIndex {
        loc: ShuffleLoc,
    },
    ScratchBank {
        tmp: Tmp,
    },
    ScratchIndex {
        tmp: Tmp,
    },
    DuplicateScratch {
        tmp: Tmp,
    },
    /// A cycle or a stack-to-stack copy has no usable scratch register.
    NeedScratch {
        bank: Bank,
    },
}

impl std::fmt::Display for ShuffleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CopyLimit { count } => {
                write!(
                    f,
                    "{count} copies exceeds the limit of {MAX_SHUFFLE_COPIES}"
                )
            }
            Self::ScratchLimit { bank, count } => write!(
                f,
                "{count} {bank:?} scratches exceeds the limit of {MAX_SCRATCHES}"
            ),
            Self::DuplicateDestination { loc } => {
                write!(f, "{loc} is the destination of more than one copy")
            }
            Self::BankMismatch { src, dst } => {
                write!(f, "copy {src} to {dst} crosses register banks")
            }
            Self::Width { dst, bytes } => {
                write!(
                    f,
                    "copy into {dst} has width {bytes}, which this shuffle cannot move"
                )
            }
            Self::TmpIndex { tmp } => write!(f, "{tmp} exceeds the temporary index limit"),
            Self::SlotIndex { loc } => write!(f, "{loc} exceeds the stack slot index limit"),
            Self::ScratchBank { tmp } => write!(f, "scratch {tmp} is in the wrong bank list"),
            Self::ScratchIndex { tmp } => {
                write!(f, "scratch {tmp} exceeds the temporary index limit")
            }
            Self::DuplicateScratch { tmp } => write!(f, "scratch {tmp} is listed twice"),
            Self::NeedScratch { bank } => {
                write!(f, "a {bank:?} shuffle needs a scratch register")
            }
        }
    }
}

impl std::error::Error for ShuffleError {}

#[derive(Clone, Copy)]
struct Pair {
    src: ShuffleLoc,
    dst: ShuffleLoc,
    width: u32,
}

impl Pair {
    fn is_stack_to_stack(&self) -> bool {
        self.src.is_slot() && self.dst.is_slot()
    }
}

struct Rotate {
    cycle: Vec<Pair>,
    fringe: Vec<Pair>,
}

/// Plan a simultaneous shuffle of registers and stack slots.
///
/// Copies whose source and destination are the same location are dropped.
/// The resulting sequence reads every source before overwriting it, aside
/// from the scratch registers, which may be clobbered.
///
/// ```
/// use jsc_rs::air::{
///     ParallelCopy, ShuffleLoc, ShuffleScratch, StepKind, Tmp, plan_shuffle,
/// };
/// let a = ShuffleLoc::reg(Tmp::gp(0));
/// let b = ShuffleLoc::reg(Tmp::gp(1));
/// let scratch = Tmp::gp(2);
/// let plan = plan_shuffle(
///     &[
///         ParallelCopy { src: a, dst: b, width: 8 },
///         ParallelCopy { src: b, dst: a, width: 8 },
///     ],
///     &ShuffleScratch { gp: vec![scratch], ..ShuffleScratch::default() },
/// )?;
/// assert_eq!(plan.steps[0].kind, StepKind::Save);
/// assert_eq!(plan.steps[0].dst, ShuffleLoc::reg(scratch));
/// assert_eq!(plan.steps[2].kind, StepKind::Restore);
/// # Ok::<(), jsc_rs::air::ShuffleError>(())
/// ```
#[must_use = "shuffle errors are returned, not logged"]
pub fn plan_shuffle(
    copies: &[ParallelCopy],
    scratch: &ShuffleScratch,
) -> Result<ShufflePlan, ShuffleError> {
    validate(copies, scratch)?;
    let mut gp = Vec::new();
    let mut fp = Vec::new();
    for copy in copies {
        match copy.src.bank() {
            Bank::Gp => gp.push(*copy),
            Bank::Fp => fp.push(*copy),
        }
    }
    let mut steps = plan_bank(Bank::Gp, &gp, &scratch.gp)?;
    steps.extend(plan_bank(Bank::Fp, &fp, &scratch.fp)?);
    Ok(ShufflePlan { steps })
}

fn validate(copies: &[ParallelCopy], scratch: &ShuffleScratch) -> Result<(), ShuffleError> {
    if copies.len() > MAX_SHUFFLE_COPIES {
        return Err(ShuffleError::CopyLimit {
            count: copies.len(),
        });
    }
    let mut destinations = BTreeSet::new();
    for copy in copies {
        check_loc(copy.src)?;
        check_loc(copy.dst)?;
        if copy.src.bank() != copy.dst.bank() {
            return Err(ShuffleError::BankMismatch {
                src: copy.src,
                dst: copy.dst,
            });
        }
        check_width(copy.dst, copy.width)?;
        if !destinations.insert(copy.dst) {
            return Err(ShuffleError::DuplicateDestination { loc: copy.dst });
        }
    }
    check_scratch_list(Bank::Gp, &scratch.gp)?;
    check_scratch_list(Bank::Fp, &scratch.fp)?;
    Ok(())
}

fn check_scratch_list(bank: Bank, scratches: &[Tmp]) -> Result<(), ShuffleError> {
    if scratches.len() > MAX_SCRATCHES {
        return Err(ShuffleError::ScratchLimit {
            bank,
            count: scratches.len(),
        });
    }
    let mut seen = BTreeSet::new();
    for &tmp in scratches {
        if tmp.bank != bank {
            return Err(ShuffleError::ScratchBank { tmp });
        }
        if tmp.index > MAX_TMP_INDEX {
            return Err(ShuffleError::ScratchIndex { tmp });
        }
        if !seen.insert(tmp) {
            return Err(ShuffleError::DuplicateScratch { tmp });
        }
    }
    Ok(())
}

fn check_loc(loc: ShuffleLoc) -> Result<(), ShuffleError> {
    match loc {
        ShuffleLoc::Reg(tmp) => check_index(tmp),
        ShuffleLoc::Slot { index, .. } => {
            if index > MAX_TMP_INDEX {
                Err(ShuffleError::SlotIndex { loc })
            } else {
                Ok(())
            }
        }
    }
}

fn check_index(tmp: Tmp) -> Result<(), ShuffleError> {
    if tmp.index > MAX_TMP_INDEX {
        Err(ShuffleError::TmpIndex { tmp })
    } else {
        Ok(())
    }
}

fn check_width(dst: ShuffleLoc, bytes: u32) -> Result<(), ShuffleError> {
    let allowed = match bytes {
        4 | 8 => true,
        16 => dst.bank() == Bank::Fp,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(ShuffleError::Width { dst, bytes })
    }
}

fn plan_bank(
    bank: Bank,
    copies: &[ParallelCopy],
    scratches: &[Tmp],
) -> Result<Vec<ShuffleStep>, ShuffleError> {
    let (groups, mentioned) = group_copies(copies);
    let (shifts, rotates) = classify(groups);
    // Register-ending chains run after everything else, so their final
    // registers can be scratched by the moves that run first. Collect those
    // chains before the chains that end on the stack.
    let mut free = free_scratches(scratches, &mentioned);
    let mut packs = Vec::new();
    let mut stack_shifts = Vec::new();
    for shift in shifts.into_values() {
        if shift.last().is_some_and(|pair| pair.dst.is_reg()) {
            let scratch = scratch_if_needed(&shift, &free, bank)?;
            packs.push(emit_shift(&shift, scratch, bank)?);
            if let Some(dst) = shift.last().and_then(|pair| pair.dst.as_reg()) {
                donate(&mut free, dst);
            }
        } else {
            stack_shifts.push(shift);
        }
    }
    for shift in stack_shifts {
        let scratch = scratch_if_needed(&shift, &free, bank)?;
        packs.push(emit_shift(&shift, scratch, bank)?);
    }
    for rotate in &rotates {
        let mut pack = Vec::new();
        let scratch = scratch_if_needed(&rotate.fringe, &free, bank)?;
        emit_shift_into(&rotate.fringe, scratch, bank, &mut pack)?;
        emit_cycle(rotate, &free, bank, &mut pack)?;
        packs.push(pack);
    }

    let mut steps = Vec::new();
    for pack in packs.into_iter().rev() {
        steps.extend(pack);
    }
    Ok(steps)
}

fn group_copies(copies: &[ParallelCopy]) -> (BTreeMap<ShuffleLoc, Vec<Pair>>, BTreeSet<Tmp>) {
    let mut groups: BTreeMap<ShuffleLoc, Vec<Pair>> = BTreeMap::new();
    let mut mentioned = BTreeSet::new();
    for copy in copies {
        if copy.src == copy.dst {
            continue;
        }
        if let Some(tmp) = copy.src.as_reg() {
            mentioned.insert(tmp);
        }
        if let Some(tmp) = copy.dst.as_reg() {
            mentioned.insert(tmp);
        }
        groups.entry(copy.src).or_default().push(Pair {
            src: copy.src,
            dst: copy.dst,
            width: copy.width,
        });
    }
    (groups, mentioned)
}

fn classify(
    mut groups: BTreeMap<ShuffleLoc, Vec<Pair>>,
) -> (BTreeMap<ShuffleLoc, Vec<Pair>>, Vec<Rotate>) {
    let mut shifts: BTreeMap<ShuffleLoc, Vec<Pair>> = BTreeMap::new();
    let mut rotates = Vec::new();
    let starts: Vec<ShuffleLoc> = groups.keys().copied().collect();
    for original in starts {
        if !groups.contains_key(&original) {
            continue;
        }
        let mut current = Vec::new();
        let mut stack = vec![original];
        let mut seen = BTreeSet::from([original]);
        while let Some(src) = stack.pop() {
            if let Some(pairs) = groups.remove(&src) {
                for pair in pairs {
                    if seen.insert(pair.dst) {
                        stack.push(pair.dst);
                    }
                    current.push(pair);
                }
            } else if let Some(tail) = shifts.remove(&src) {
                current.extend(tail);
            }
        }
        if current.is_empty() {
            continue;
        }
        if current.iter().any(|pair| pair.dst == original) {
            rotates.push(split_rotate(current, original));
        } else {
            shifts.insert(original, current);
        }
    }
    (shifts, rotates)
}

fn free_scratches(scratches: &[Tmp], mentioned: &BTreeSet<Tmp>) -> Vec<Tmp> {
    let mut free = Vec::new();
    for &tmp in scratches {
        if !mentioned.contains(&tmp) {
            free.push(tmp);
        }
    }
    free
}

fn donate(free: &mut Vec<Tmp>, dst: Tmp) {
    // Two registers cover a stack-to-stack cycle: one parks the loop value
    // and the other carries the stack copies inside it.
    if free.len() < 2 && !free.contains(&dst) {
        free.push(dst);
    }
}

fn scratch_if_needed(
    pairs: &[Pair],
    free: &[Tmp],
    bank: Bank,
) -> Result<Option<Tmp>, ShuffleError> {
    if !pairs.iter().any(Pair::is_stack_to_stack) {
        return Ok(None);
    }
    free.first()
        .copied()
        .map(Some)
        .ok_or(ShuffleError::NeedScratch { bank })
}

fn split_rotate(pairs: Vec<Pair>, original: ShuffleLoc) -> Rotate {
    // A pure cycle is a single path back to its start. Anything else has
    // copies hanging off that path; those stay in discovery order so the
    // later backward pass still sees a chain.
    if let Some(last) = pairs.last()
        && last.dst == original
        && pairs
            .windows(2)
            .all(|adjacent| adjacent[0].dst == adjacent[1].src)
    {
        return Rotate {
            cycle: pairs,
            fringe: Vec::new(),
        };
    }

    let mut by_dst: BTreeMap<ShuffleLoc, Pair> =
        pairs.iter().copied().map(|pair| (pair.dst, pair)).collect();
    let mut cycle = Vec::new();
    let mut cursor = original;
    while let Some(pair) = by_dst.remove(&cursor) {
        cursor = pair.src;
        cycle.push(pair);
        if cursor == original {
            break;
        }
    }
    cycle.reverse();
    let fringe = pairs
        .into_iter()
        .filter(|pair| by_dst.contains_key(&pair.dst))
        .collect();
    Rotate { cycle, fringe }
}

fn emit_shift(
    shift: &[Pair],
    scratch: Option<Tmp>,
    bank: Bank,
) -> Result<Vec<ShuffleStep>, ShuffleError> {
    let mut steps = Vec::new();
    emit_shift_into(shift, scratch, bank, &mut steps)?;
    Ok(steps)
}

fn emit_shift_into(
    shift: &[Pair],
    scratch: Option<Tmp>,
    bank: Bank,
    steps: &mut Vec<ShuffleStep>,
) -> Result<(), ShuffleError> {
    for pair in shift.iter().rev() {
        emit_pair(pair, scratch, bank, steps)?;
    }
    Ok(())
}

fn emit_pair(
    pair: &Pair,
    scratch: Option<Tmp>,
    bank: Bank,
    steps: &mut Vec<ShuffleStep>,
) -> Result<(), ShuffleError> {
    if pair.is_stack_to_stack() {
        let scratch = scratch.ok_or(ShuffleError::NeedScratch { bank })?;
        let relay = ShuffleLoc::Reg(scratch);
        push_step(steps, StepKind::Move, pair.src, relay, pair.width);
        push_step(steps, StepKind::Move, relay, pair.dst, pair.width);
    } else {
        push_step(steps, StepKind::Move, pair.src, pair.dst, pair.width);
    }
    Ok(())
}

fn emit_cycle(
    rotate: &Rotate,
    free: &[Tmp],
    bank: Bank,
    steps: &mut Vec<ShuffleStep>,
) -> Result<(), ShuffleError> {
    let Some(first) = rotate.cycle.first() else {
        return Err(ShuffleError::NeedScratch { bank });
    };
    let Some(last) = rotate.cycle.last() else {
        return Err(ShuffleError::NeedScratch { bank });
    };
    let park = free
        .first()
        .copied()
        .ok_or(ShuffleError::NeedScratch { bank })?;
    let park_loc = ShuffleLoc::Reg(park);
    push_step(steps, StepKind::Save, last.dst, park_loc, first.width);
    let relay = relay_scratch(&rotate.cycle, free, park, bank)?;
    for pair in rotate.cycle.iter().skip(1).rev() {
        let scratch = if pair.is_stack_to_stack() {
            relay
        } else {
            None
        };
        emit_pair(pair, scratch, bank, steps)?;
    }
    push_step(steps, StepKind::Restore, park_loc, first.dst, first.width);
    Ok(())
}

fn relay_scratch(
    cycle: &[Pair],
    free: &[Tmp],
    park: Tmp,
    bank: Bank,
) -> Result<Option<Tmp>, ShuffleError> {
    if !cycle.iter().skip(1).any(Pair::is_stack_to_stack) {
        return Ok(None);
    }
    match free.iter().copied().find(|tmp| *tmp != park) {
        Some(tmp) => Ok(Some(tmp)),
        None => Err(ShuffleError::NeedScratch { bank }),
    }
}

fn push_step(
    steps: &mut Vec<ShuffleStep>,
    kind: StepKind,
    src: ShuffleLoc,
    dst: ShuffleLoc,
    width: u32,
) {
    steps.push(ShuffleStep {
        kind,
        src,
        dst,
        width,
    });
}
