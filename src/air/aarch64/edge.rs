// SPDX-License-Identifier: BSD-3-Clause
//! Parallel moves on one Air block edge.
//!
//! An edge move copies a value from a predecessor temporary to a successor
//! temporary as if all sources were read before any destination was written.
//! The shared shuffle planner supplies the ordering and breaks a cycle with
//! a scratch register. This module only resolves the allocated locations:
//! a colored temporary is a physical register, and a spilled temporary is a
//! frame slot. The planner sees the same slot indices as the spill rewrite,
//! so a shared slot is one location.
//!
//! The scratch candidates are the allocatable palette registers that are
//! not live at the edge. A planner may still use a chain destination when
//! the list is exhausted; the caller collects every register that appears in
//! the resulting steps for callee-save planning.

use std::collections::{BTreeMap, BTreeSet};

use super::registers::{is_allocatable_fp, is_allocatable_gpr};
use crate::air::{
    AllocateOptions, Allocation, Bank, ParallelCopy, ShuffleError, ShuffleLoc, ShuffleScratch,
    ShuffleStep, Tmp, plan_shuffle,
};

/// One copy from a predecessor temporary to a successor temporary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeMove {
    pub src: Tmp,
    pub dst: Tmp,
    pub width: u32,
}

impl EdgeMove {
    #[must_use]
    pub const fn new(src: Tmp, dst: Tmp, width: u32) -> Self {
        Self { src, dst, width }
    }
}

/// Ordered edge moves and the frame slots their indices refer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgePlan {
    pub steps: Vec<ShuffleStep>,
    /// `(bank, slot index)` to `(offset from fp, byte size)`.
    pub slots: BTreeMap<(Bank, u32), (i64, u32)>,
}

impl EdgePlan {
    /// Physical registers the steps read or write, in step order.
    pub fn registers(&self) -> impl Iterator<Item = Tmp> + '_ {
        self.steps
            .iter()
            .flat_map(|step| [step.src, step.dst])
            .filter_map(|location| match location {
                ShuffleLoc::Reg(tmp) => Some(tmp),
                ShuffleLoc::Slot { .. } => None,
            })
    }
}

/// Why an edge shuffle could not be planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EdgeError {
    /// A copy crosses the two banks.
    Bank { src: Tmp, dst: Tmp },
    /// A width is not a general 4/8 or a double 8.
    Width { width: u32 },
    /// A temporary is neither colored nor spilled.
    MissingLocation(Tmp),
    /// The spill slot is smaller than the copy.
    SlotWidth { tmp: Tmp, width: u32 },
    /// The shared planner refused the copy set.
    Shuffle(ShuffleError),
}

impl std::fmt::Display for EdgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bank { src, dst } => write!(f, "edge copy {src} to {dst} crosses banks"),
            Self::Width { width } => write!(f, "edge copy width {width} is not supported"),
            Self::MissingLocation(tmp) => write!(f, "{tmp} has no register or spill slot"),
            Self::SlotWidth { tmp, width } => {
                write!(f, "spill slot for {tmp} is smaller than {width} bytes")
            }
            Self::Shuffle(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for EdgeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Shuffle(error) => Some(error),
            _ => None,
        }
    }
}

fn locate(
    tmp: Tmp,
    allocation: &Allocation,
    slots: &mut BTreeMap<(Bank, u32), (i64, u32)>,
) -> Result<ShuffleLoc, EdgeError> {
    let bank = tmp.bank;
    let bank_allocation = match bank {
        Bank::Gp => &allocation.gp,
        Bank::Fp => &allocation.fp,
    };
    if let Some(register) = bank_allocation.coloring.register(tmp) {
        return Ok(ShuffleLoc::Reg(Tmp {
            bank,
            index: register,
        }));
    }
    if let Some(slot) = bank_allocation.frame.slot(tmp) {
        slots.insert((bank, tmp.index), (slot.offset_from_fp, slot.byte_size));
        return Ok(ShuffleLoc::Slot {
            bank,
            index: tmp.index,
        });
    }
    Err(EdgeError::MissingLocation(tmp))
}

fn check_width(
    location: ShuffleLoc,
    width: u32,
    slots: &BTreeMap<(Bank, u32), (i64, u32)>,
) -> Result<(), EdgeError> {
    if !matches!((location.bank(), width), (Bank::Gp, 4 | 8) | (Bank::Fp, 8)) {
        return Err(EdgeError::Width { width });
    }
    if let ShuffleLoc::Slot { bank, index } = location
        && let Some(&(_, byte_size)) = slots.get(&(bank, index))
        && byte_size < width
    {
        return Err(EdgeError::SlotWidth {
            tmp: Tmp { bank, index },
            width,
        });
    }
    Ok(())
}

/// Resolve and order one edge's parallel copies.
pub fn plan_edge_moves(
    moves: &[EdgeMove],
    allocation: &Allocation,
    options: &AllocateOptions,
    live_out: &BTreeSet<Tmp>,
) -> Result<EdgePlan, EdgeError> {
    let mut slots = BTreeMap::new();
    let mut copies = Vec::with_capacity(moves.len());
    for edge in moves {
        if edge.src.bank != edge.dst.bank {
            return Err(EdgeError::Bank {
                src: edge.src,
                dst: edge.dst,
            });
        }
        let src = locate(edge.src, allocation, &mut slots)?;
        let dst = locate(edge.dst, allocation, &mut slots)?;
        check_width(src, edge.width, &slots)?;
        check_width(dst, edge.width, &slots)?;
        copies.push(ParallelCopy {
            src,
            dst,
            width: edge.width,
        });
    }

    let mut busy = BTreeSet::new();
    for &tmp in live_out {
        let bank_allocation = match tmp.bank {
            Bank::Gp => &allocation.gp,
            Bank::Fp => &allocation.fp,
        };
        if let Some(register) = bank_allocation.coloring.register(tmp) {
            busy.insert((tmp.bank, register));
        }
    }
    let gp = options
        .gp
        .palette
        .iter()
        .copied()
        .filter(|register| is_allocatable_gpr(*register) && !busy.contains(&(Bank::Gp, *register)))
        .map(Tmp::gp)
        .collect();
    let fp = options
        .fp
        .palette
        .iter()
        .copied()
        .filter(|register| is_allocatable_fp(*register) && !busy.contains(&(Bank::Fp, *register)))
        .map(Tmp::fp)
        .collect();
    let shuffle = plan_shuffle(&copies, &ShuffleScratch { gp, fp }).map_err(EdgeError::Shuffle)?;
    Ok(EdgePlan {
        steps: shuffle.steps,
        slots,
    })
}
