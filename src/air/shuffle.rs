// Adapted from WebKit Source/JavaScriptCore/b3/air/AirEmitShuffle.cpp
// (shift and rotate decomposition), AirEmitShuffle.h (scratch rules and
// bank splitting), and AirCustom.cpp (one destination per shuffle).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Register shuffle planner for one simultaneous set of copies.
//!
//! Each destination is written as if every source were read first. A chain
//! is emitted backwards, so a register is copied onward before it is
//! overwritten. A cycle parks one value in a scratch register and then runs
//! as a chain. The scratch is the first supplied register of that bank which
//! the shuffle does not mention, or, when none is supplied, the destination
//! of a chain that runs after the cycle. GP and FP are planned separately.
//! Memory operands, immediates, and architecture swap instructions are not
//! planned. Nothing is emitted.

use super::{Bank, MAX_TMP_INDEX, Tmp};
use std::collections::{BTreeMap, BTreeSet};

/// Copies accepted in one shuffle.
pub const MAX_SHUFFLE_COPIES: usize = 4_096;

/// Scratch candidates accepted for one bank.
pub const MAX_SCRATCHES: usize = 64;

/// One simultaneous copy. `width` is the move width in bytes: 4, 8, or 16.
/// A 16-byte copy is FP only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelCopy {
    pub src: Tmp,
    pub dst: Tmp,
    pub width: u32,
}

/// Scratch registers in priority order. The first register of the copy's
/// bank that is neither a source nor a destination is used to break cycles.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ShuffleScratch {
    pub gp: Vec<Tmp>,
    pub fp: Vec<Tmp>,
}

/// How one planned move relates to the shuffle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    /// A copy from the original shuffle.
    Move,
    /// Park a cycle value in the scratch register.
    Save,
    /// Write the parked value into the cycle.
    Restore,
}

/// One register move in the order it must run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShuffleStep {
    pub kind: StepKind,
    pub src: Tmp,
    pub dst: Tmp,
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
        tmp: Tmp,
    },
    BankMismatch {
        src: Tmp,
        dst: Tmp,
    },
    Width {
        tmp: Tmp,
        bytes: u32,
    },
    TmpIndex {
        tmp: Tmp,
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
    /// A cycle remains and neither bank offered a usable scratch.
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
            Self::DuplicateDestination { tmp } => {
                write!(f, "{tmp} is the destination of more than one copy")
            }
            Self::BankMismatch { src, dst } => {
                write!(f, "copy {src} to {dst} crosses register banks")
            }
            Self::Width { tmp, bytes } => {
                write!(
                    f,
                    "copy into {tmp} has width {bytes}, which this shuffle cannot move"
                )
            }
            Self::TmpIndex { tmp } => write!(f, "{tmp} exceeds the temporary index limit"),
            Self::ScratchBank { tmp } => write!(f, "scratch {tmp} is in the wrong bank list"),
            Self::ScratchIndex { tmp } => {
                write!(f, "scratch {tmp} exceeds the temporary index limit")
            }
            Self::DuplicateScratch { tmp } => write!(f, "scratch {tmp} is listed twice"),
            Self::NeedScratch { bank } => {
                write!(f, "a {bank:?} cycle needs a scratch register")
            }
        }
    }
}

impl std::error::Error for ShuffleError {}

#[derive(Clone, Copy)]
struct Pair {
    src: Tmp,
    dst: Tmp,
    width: u32,
}

struct Rotate {
    cycle: Vec<Pair>,
    fringe: Vec<Pair>,
}

/// Plan a simultaneous register shuffle.
///
/// Copies whose source and destination are the same register are dropped.
/// The resulting sequence reads every source before overwriting it, aside
/// from the scratch register, which is dead after the shuffle.
///
/// ```
/// use jsc_rs::air::{
///     ParallelCopy, ShuffleScratch, StepKind, Tmp, plan_shuffle,
/// };
/// let a = Tmp::gp(0);
/// let b = Tmp::gp(1);
/// let scratch = Tmp::gp(2);
/// let plan = plan_shuffle(
///     &[
///         ParallelCopy { src: a, dst: b, width: 8 },
///         ParallelCopy { src: b, dst: a, width: 8 },
///     ],
///     &ShuffleScratch { gp: vec![scratch], ..ShuffleScratch::default() },
/// )?;
/// assert_eq!(plan.steps[0].kind, StepKind::Save);
/// assert_eq!(plan.steps[0].dst, scratch);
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
        match copy.src.bank {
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
        check_index(copy.src)?;
        check_index(copy.dst)?;
        if copy.src.bank != copy.dst.bank {
            return Err(ShuffleError::BankMismatch {
                src: copy.src,
                dst: copy.dst,
            });
        }
        check_width(copy.dst, copy.width)?;
        if !destinations.insert(copy.dst) {
            return Err(ShuffleError::DuplicateDestination { tmp: copy.dst });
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

fn check_index(tmp: Tmp) -> Result<(), ShuffleError> {
    if tmp.index > MAX_TMP_INDEX {
        Err(ShuffleError::TmpIndex { tmp })
    } else {
        Ok(())
    }
}

fn check_width(dst: Tmp, bytes: u32) -> Result<(), ShuffleError> {
    let allowed = match bytes {
        4 | 8 => true,
        16 => dst.bank == Bank::Fp,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(ShuffleError::Width { tmp: dst, bytes })
    }
}

fn plan_bank(
    bank: Bank,
    copies: &[ParallelCopy],
    scratches: &[Tmp],
) -> Result<Vec<ShuffleStep>, ShuffleError> {
    let mut groups: BTreeMap<Tmp, Vec<Pair>> = BTreeMap::new();
    let mut mentioned = BTreeSet::new();
    for copy in copies {
        if copy.src == copy.dst {
            continue;
        }
        mentioned.insert(copy.src);
        mentioned.insert(copy.dst);
        groups.entry(copy.src).or_default().push(Pair {
            src: copy.src,
            dst: copy.dst,
            width: copy.width,
        });
    }

    let mut shifts: BTreeMap<Tmp, Vec<Pair>> = BTreeMap::new();
    let mut rotates = Vec::new();
    let starts: Vec<Tmp> = groups.keys().copied().collect();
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

    let mut scratch = scratches
        .iter()
        .copied()
        .find(|tmp| !mentioned.contains(tmp));
    if scratch.is_none() {
        scratch = shifts
            .values()
            .find_map(|shift| shift.last().map(|pair| pair.dst));
    }
    if !rotates.is_empty() && scratch.is_none() {
        return Err(ShuffleError::NeedScratch { bank });
    }

    let mut packs = Vec::new();
    for shift in shifts.into_values() {
        let mut pack = Vec::new();
        emit_shift(&shift, &mut pack);
        packs.push(pack);
    }
    for rotate in &rotates {
        let mut pack = Vec::new();
        emit_shift(&rotate.fringe, &mut pack);
        let scratch = scratch.ok_or(ShuffleError::NeedScratch { bank })?;
        emit_cycle(rotate, scratch, &mut pack)?;
        packs.push(pack);
    }

    let mut steps = Vec::new();
    for pack in packs.into_iter().rev() {
        steps.extend(pack);
    }
    Ok(steps)
}

fn split_rotate(pairs: Vec<Pair>, original: Tmp) -> Rotate {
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

    let mut by_dst: BTreeMap<Tmp, Pair> =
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

fn emit_shift(shift: &[Pair], steps: &mut Vec<ShuffleStep>) {
    for pair in shift.iter().rev() {
        steps.push(ShuffleStep {
            kind: StepKind::Move,
            src: pair.src,
            dst: pair.dst,
            width: pair.width,
        });
    }
}

fn emit_cycle(
    rotate: &Rotate,
    scratch: Tmp,
    steps: &mut Vec<ShuffleStep>,
) -> Result<(), ShuffleError> {
    let Some(first) = rotate.cycle.first() else {
        return Err(ShuffleError::NeedScratch { bank: scratch.bank });
    };
    let Some(last) = rotate.cycle.last() else {
        return Err(ShuffleError::NeedScratch { bank: scratch.bank });
    };
    steps.push(ShuffleStep {
        kind: StepKind::Save,
        src: last.dst,
        dst: scratch,
        width: first.width,
    });
    for pair in rotate.cycle.iter().skip(1).rev() {
        steps.push(ShuffleStep {
            kind: StepKind::Move,
            src: pair.src,
            dst: pair.dst,
            width: pair.width,
        });
    }
    steps.push(ShuffleStep {
        kind: StepKind::Restore,
        src: scratch,
        dst: first.dst,
        width: first.width,
    });
    Ok(())
}
