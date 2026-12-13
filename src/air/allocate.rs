// Composes the adaptations in color.rs, spill.rs, and spill_plan.rs.
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Checked register allocation for one Air procedure.
//!
//! Each bank is colored, then its spills receive frame slots, then each
//! spilled use or def is given a fill or a spill. Locked slots, including a
//! callee-save area the caller reserved, are placed once before either bank's
//! spills. GP is placed first. FP slots treat those GP slots and the locked
//! area as obstacles, so the banks do not share addresses with each other or
//! with a locked slot. This does not scan the callee-save set: a palette may
//! still use rsp or rbp as an ordinary color. A precolored temporary must
//! keep its register. A scratch mention must keep one too: a scratch is not
//! stored, and this planner does not split a live range to free a register
//! for it. Nothing is rewritten and no code is emitted.

use super::spill::assign_spills_avoiding;
use super::verify_allocation;
use super::{
    Bank, Code, ColorError, ColorOptions, Coloring, Frame, LockedSlot, PinnedSlot, Role,
    SpillError, SpillOptions, SpillPlan, SpillPlanError, SpillSlot, Storage, Temperature, Tmp,
    color, plan_spill_fills, spill_slot_size,
};
use std::collections::BTreeMap;

/// Registers, fixed colors, and spill widths for one bank.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BankBudget {
    /// First entry is tried first.
    pub palette: Vec<u32>,
    /// Physical registers and other temporaries whose color is fixed.
    pub precolored: BTreeMap<Tmp, u32>,
    /// Byte width of each temporary that might spill. Colored temporaries
    /// may be listed; only spills are turned into slots.
    pub widths: BTreeMap<Tmp, u32>,
}

/// Budgets for both banks and regions already reserved on the frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocateOptions {
    pub gp: BankBudget,
    pub fp: BankBudget,
    pub pinned: Vec<PinnedSlot>,
    /// Unassigned locked regions, placed before spill slots. The last entry
    /// is placed first. Pass the callee-save area here when it should sit
    /// above spills. Empty leaves spill placement unchanged.
    pub locked: Vec<LockedSlot>,
    pub minimum_temperature: Temperature,
    pub storage: Storage,
}

/// Coloring, frame, and spill/fill schedule for one bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankAllocation {
    pub coloring: Coloring,
    pub frame: Frame,
    pub spills: SpillPlan,
}

/// Allocation of a whole [`Code`]. `frame_size` covers both banks and the
/// caller's pinned regions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    pub gp: BankAllocation,
    pub fp: BankAllocation,
    pub frame_size: u32,
}

/// Why allocation stopped. A spill of an ordinary temporary is not an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllocateError {
    Color(ColorError),
    Spill(SpillError),
    Schedule(SpillPlanError),
    MissingWidth {
        tmp: Tmp,
    },
    /// A fixed temporary was spilled or painted a different register.
    Precolored {
        tmp: Tmp,
        register: u32,
    },
    /// A scratch mention belongs to a temporary that has no register.
    ScratchSpilled {
        tmp: Tmp,
    },
    /// A spill slot meets another bank's slot or a pinned region.
    SlotOverlap {
        bank: Bank,
        tmp: Tmp,
    },
    /// [`verify_allocation`] rejected the plan it just built.
    Fault(super::AllocationFault),
}

impl std::fmt::Display for AllocateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Color(error) => write!(f, "{error}"),
            Self::Spill(error) => write!(f, "{error}"),
            Self::Schedule(error) => write!(f, "{error}"),
            Self::MissingWidth { tmp } => write!(f, "spilled {tmp} has no spill width"),
            Self::Precolored { tmp, register } => {
                write!(f, "precolored {tmp} must keep register {register}")
            }
            Self::ScratchSpilled { tmp } => write!(f, "scratch {tmp} needs a register"),
            Self::SlotOverlap { tmp, .. } => {
                write!(
                    f,
                    "spill slot for {tmp} overlaps another bank, a pinned region, or a locked slot"
                )
            }
            Self::Fault(fault) => write!(f, "{fault}"),
        }
    }
}

impl std::error::Error for AllocateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Color(error) => Some(error),
            Self::Spill(error) => Some(error),
            Self::Schedule(error) => Some(error),
            Self::Fault(fault) => Some(fault),
            _ => None,
        }
    }
}

/// Allocate both banks of `code`.
///
/// The result matches [`color`], locked-slot placement, [`super::assign_spills`],
/// and [`plan_spill_fills`] in that order. Locked slots are placed once,
/// against the caller's pinned regions, before either bank's spills. FP sees
/// the GP slots as extra pins and stays off the locked area. The plan then
/// has to pass [`verify_allocation`]. Calling this twice on the same input
/// returns the same plan.
///
/// ```
/// use std::collections::BTreeMap;
/// use jsc_rs::air::{
///     AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, Tmp, allocate,
///     verify_allocation,
/// };
/// let tmp = Tmp::gp(1);
/// let code = Code::new([Block::new(
///     [
///         Inst::mentions([Mention::new(tmp, Role::Def)]),
///         Inst::mentions([Mention::new(tmp, Role::Use)]),
///     ],
///     [],
/// )]);
/// let mut widths = BTreeMap::new();
/// widths.insert(tmp, 8);
/// let options = AllocateOptions {
///     gp: BankBudget {
///         palette: vec![3],
///         widths,
///         ..BankBudget::default()
///     },
///     ..AllocateOptions::default()
/// };
/// let plan = allocate(&code, &options)?;
/// verify_allocation(&code, &options, &plan).expect("allocated plan");
/// assert_eq!(plan.gp.coloring.register(tmp), Some(3));
/// assert!(plan.gp.spills.fixups.is_empty());
/// # Ok::<(), jsc_rs::air::AllocateError>(())
/// ```
#[must_use = "allocation errors are returned, not logged"]
pub fn allocate(code: &Code, options: &AllocateOptions) -> Result<Allocation, AllocateError> {
    let gp = allocate_bank(
        code,
        Bank::Gp,
        &options.gp,
        &options.pinned,
        &options.locked,
        &[],
        options,
    )?;
    let mut pinned = options.pinned.clone();
    pinned.extend(gp.frame.slots.values().map(pin_from_slot));
    let fp = allocate_bank(
        code,
        Bank::Fp,
        &options.fp,
        &pinned,
        &[],
        &gp.frame.locked,
        options,
    )?;
    check_disjoint(&gp.frame, &fp.frame, &options.pinned)?;
    let allocation = Allocation {
        frame_size: gp.frame.frame_size.max(fp.frame.frame_size),
        gp,
        fp,
    };
    verify_allocation(code, options, &allocation).map_err(AllocateError::Fault)?;
    Ok(allocation)
}

fn allocate_bank(
    code: &Code,
    bank: Bank,
    budget: &BankBudget,
    pinned: &[PinnedSlot],
    locked: &[LockedSlot],
    avoid: &[PinnedSlot],
    options: &AllocateOptions,
) -> Result<BankAllocation, AllocateError> {
    let coloring = color(
        code,
        &ColorOptions {
            bank,
            palette: budget.palette.clone(),
            precolored: budget.precolored.clone(),
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .map_err(AllocateError::Color)?;
    check_constraints(code, &coloring, &budget.precolored)?;
    let mut specs = BTreeMap::new();
    for &tmp in &coloring.spills {
        let Some(&width) = budget.widths.get(&tmp) else {
            return Err(AllocateError::MissingWidth { tmp });
        };
        specs.insert(tmp, spill_slot_size(width).map_err(AllocateError::Spill)?);
    }
    let frame = assign_spills_avoiding(
        code,
        &coloring,
        &SpillOptions {
            specs,
            pinned: pinned.to_vec(),
            locked: locked.to_vec(),
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
        avoid,
    )
    .map_err(AllocateError::Spill)?;
    let spills = plan_spill_fills(code, &frame).map_err(AllocateError::Schedule)?;
    Ok(BankAllocation {
        coloring,
        frame,
        spills,
    })
}

fn check_constraints(
    code: &Code,
    coloring: &Coloring,
    precolored: &BTreeMap<Tmp, u32>,
) -> Result<(), AllocateError> {
    for (&tmp, &register) in precolored {
        if coloring.register(tmp) != Some(register) || coloring.spilled(tmp) {
            return Err(AllocateError::Precolored { tmp, register });
        }
    }
    for block in &code.blocks {
        for inst in &block.insts {
            for mention in &inst.mentions {
                if mention.role != Role::Scratch || mention.tmp.bank != coloring.bank {
                    continue;
                }
                if coloring.spilled(mention.tmp) || coloring.register(mention.tmp).is_none() {
                    return Err(AllocateError::ScratchSpilled { tmp: mention.tmp });
                }
            }
        }
    }
    Ok(())
}

fn check_disjoint(gp: &Frame, fp: &Frame, pinned: &[PinnedSlot]) -> Result<(), AllocateError> {
    for (&tmp, slot) in &gp.slots {
        if overlaps_any(slot, pinned) || overlaps_locked(slot, gp) || overlaps_locked(slot, fp) {
            return Err(AllocateError::SlotOverlap {
                bank: Bank::Gp,
                tmp,
            });
        }
    }
    for (&tmp, slot) in &fp.slots {
        let hits_gp = gp.slots.values().any(|other| ranges_overlap(slot, other));
        if hits_gp
            || overlaps_any(slot, pinned)
            || overlaps_locked(slot, gp)
            || overlaps_locked(slot, fp)
        {
            return Err(AllocateError::SlotOverlap {
                bank: Bank::Fp,
                tmp,
            });
        }
    }
    Ok(())
}

fn pin_from_slot(slot: &SpillSlot) -> PinnedSlot {
    PinnedSlot {
        byte_size: slot.byte_size,
        alignment: slot.alignment,
        offset_from_fp: slot.offset_from_fp,
    }
}

fn overlaps_locked(slot: &SpillSlot, frame: &Frame) -> bool {
    frame.locked.iter().any(|pin| {
        ranges_overlap(
            slot,
            &SpillSlot {
                byte_size: pin.byte_size,
                alignment: pin.alignment,
                offset_from_fp: pin.offset_from_fp,
            },
        )
    })
}

fn overlaps_any(slot: &SpillSlot, pinned: &[PinnedSlot]) -> bool {
    pinned.iter().any(|pin| {
        ranges_overlap(
            slot,
            &SpillSlot {
                byte_size: pin.byte_size,
                alignment: pin.alignment,
                offset_from_fp: pin.offset_from_fp,
            },
        )
    })
}

fn ranges_overlap(left: &SpillSlot, right: &SpillSlot) -> bool {
    let Some(left_end) = left.offset_from_fp.checked_add(i64::from(left.byte_size)) else {
        return true;
    };
    let Some(right_end) = right.offset_from_fp.checked_add(i64::from(right.byte_size)) else {
        return true;
    };
    left_end > right.offset_from_fp && right_end > left.offset_from_fp
}
