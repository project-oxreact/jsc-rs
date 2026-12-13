// Adapted from WebKit Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.cpp
// (`intervalForSpill` and the load-before-use / store-after-def schedule in
// `emitSpillCodeAndEnqueueNewTmps`).
// See air/WEBKIT-LICENSES for the original notice and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Spill and fill schedule for one bank's spilled temporaries.
//!
//! A spilled use is loaded from its slot before the instruction. A spilled
//! def is stored to its slot after the instruction. The fresh temporary lives
//! only on the role's early or late point, except when that move has to cross
//! the instruction: an early def stays live until the store, and a late use is
//! live from the load. `Scratch` is not moved to or from memory. Nothing is
//! rewritten and no code is emitted.

use super::{
    Bank, Code, Error, Frame, MAX_GRAPH_VERTICES, MAX_TMP_INDEX, Role, SpillSlot, Timing, Tmp,
};
use crate::air::liveness;

/// A fill loads the slot. A spill stores it.
///
/// Fills correspond to `SpillMoveFrom`, inserted before the instruction.
/// Spills correspond to `SpillMoveTo`, inserted after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixKind {
    Fill,
    Spill,
}

/// One planned move between a spilled temporary and its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fixup {
    pub kind: FixKind,
    pub tmp: Tmp,
    pub block: u32,
    pub inst: u32,
    /// Index of the mention that produced this move. A use and a def from the
    /// same mention share it.
    pub mention: u32,
    pub role: Role,
    /// Points of this instruction where the fresh temporary is live.
    pub timing: Timing,
    /// Byte size of the slot. A narrow `ZDef` still moves the whole slot.
    pub byte_size: u32,
    pub offset_from_fp: i64,
}

/// Ordered spill and fill moves for [`Frame::bank`].
///
/// Within one instruction every fill precedes every spill. The spill after
/// instruction `i` therefore precedes the fill before instruction `i + 1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpillPlan {
    pub bank: Bank,
    pub fixups: Vec<Fixup>,
}

/// Why a spill/fill schedule could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpillPlanError {
    Code(Error),
    SlotLimit { count: usize },
    SlotBank { tmp: Tmp },
    SlotIndex { tmp: Tmp },
    SlotSize { tmp: Tmp },
    SlotAlignment { tmp: Tmp, alignment: u32 },
    SlotOffset { tmp: Tmp },
    SlotExtent { tmp: Tmp },
}

impl std::fmt::Display for SpillPlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Code(error) => write!(f, "{error}"),
            Self::SlotLimit { count } => write!(
                f,
                "{count} spill slots exceeds the limit of {MAX_GRAPH_VERTICES}"
            ),
            Self::SlotBank { tmp } => write!(f, "spill slot {tmp} is not in the planned bank"),
            Self::SlotIndex { tmp } => {
                write!(f, "spill slot {tmp} exceeds the temporary index limit")
            }
            Self::SlotSize { tmp } => write!(f, "spill slot for {tmp} has size 0"),
            Self::SlotAlignment { tmp, alignment } => write!(
                f,
                "spill slot for {tmp} has alignment {alignment}, which is not a power of two"
            ),
            Self::SlotOffset { tmp } => {
                write!(
                    f,
                    "spill slot for {tmp} is not strictly below the frame pointer"
                )
            }
            Self::SlotExtent { tmp } => {
                write!(
                    f,
                    "spill slot for {tmp} extends past the frame pointer or overflows"
                )
            }
        }
    }
}

impl std::error::Error for SpillPlanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Code(error) => Some(error),
            _ => None,
        }
    }
}

/// Points occupied by the fresh temporary that stands in for one spilled role.
///
/// This is `intervalForSpill`. An early def is stored after the instruction,
/// so its temporary covers the late point as well. A late use is loaded before
/// the instruction, so its temporary covers the early point as well. `Scratch`
/// covers both points and is not turned into a memory move.
#[must_use]
pub const fn interval_for_spill(role: Role) -> Timing {
    match role.timing() {
        Timing::OnlyEarly => {
            if role.is_any_def() {
                Timing::EarlyAndLate
            } else {
                Timing::OnlyEarly
            }
        }
        Timing::OnlyLate => {
            if role.is_any_use() {
                Timing::EarlyAndLate
            } else {
                Timing::OnlyLate
            }
        }
        Timing::EarlyAndLate => Timing::EarlyAndLate,
    }
}

/// Plan fills and spills for every mention of a temporary in `frame`.
///
/// Mentions of the other bank, colored temporaries, and `Scratch` produce no
/// move. Extra clobbers are register kills, not values to store. A coalescable
/// copy whose ends share a slot is still planned as a fill and a spill. There
/// is no rematerialization, no in-place stack operand, and no dead-store
/// removal.
///
/// ```
/// use jsc_rs::air::{
///     Block, Code, ColorOptions, FixKind, Inst, Mention, Role, SpillOptions, SpillSpec, Timing,
///     Tmp, assign_spills, color, plan_spill_fills,
/// };
/// let tmp = Tmp::gp(1);
/// let code = Code::new([Block::new(
///     [
///         Inst::mentions([Mention::new(tmp, Role::Def)]),
///         Inst::mentions([Mention::new(tmp, Role::Use)]),
///     ],
///     [],
/// )]);
/// let colored = color(&code, &ColorOptions::default()).unwrap();
/// let mut specs = std::collections::BTreeMap::new();
/// specs.insert(
///     tmp,
///     SpillSpec {
///         byte_size: 8,
///         alignment: 8,
///     },
/// );
/// let frame = assign_spills(
///     &code,
///     &colored,
///     &SpillOptions {
///         specs,
///         ..SpillOptions::default()
///     },
/// )
/// .unwrap();
/// let plan = plan_spill_fills(&code, &frame)?;
/// assert_eq!(plan.fixups[0].kind, FixKind::Spill);
/// assert_eq!(plan.fixups[0].timing, Timing::OnlyLate);
/// assert_eq!(plan.fixups[0].byte_size, 8);
/// assert_eq!(plan.fixups[1].kind, FixKind::Fill);
/// assert_eq!(plan.fixups[1].timing, Timing::OnlyEarly);
/// # Ok::<(), jsc_rs::air::SpillPlanError>(())
/// ```
#[must_use = "spill plan errors are returned, not logged"]
pub fn plan_spill_fills(code: &Code, frame: &Frame) -> Result<SpillPlan, SpillPlanError> {
    validate_frame(frame)?;
    liveness::validate(code).map_err(SpillPlanError::Code)?;
    let mut fixups = Vec::new();
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let inst_id = inst_index as u32;
            let mut fills = Vec::new();
            let mut spills = Vec::new();
            for (mention_index, mention) in inst.mentions.iter().enumerate() {
                if mention.role == Role::Scratch {
                    continue;
                }
                let Some(slot) = slot_for(frame, mention.tmp) else {
                    continue;
                };
                let fixup = |kind| Fixup {
                    kind,
                    tmp: mention.tmp,
                    block: block_id,
                    inst: inst_id,
                    mention: mention_index as u32,
                    role: mention.role,
                    timing: interval_for_spill(mention.role),
                    byte_size: slot.byte_size,
                    offset_from_fp: slot.offset_from_fp,
                };
                if mention.role.is_any_use() {
                    fills.push(fixup(FixKind::Fill));
                }
                if mention.role.is_any_def() {
                    spills.push(fixup(FixKind::Spill));
                }
            }
            fixups.extend(fills);
            fixups.extend(spills);
        }
    }
    Ok(SpillPlan {
        bank: frame.bank,
        fixups,
    })
}

fn slot_for(frame: &Frame, tmp: Tmp) -> Option<&SpillSlot> {
    if tmp.bank != frame.bank {
        return None;
    }
    frame.slots.get(&tmp)
}

fn validate_frame(frame: &Frame) -> Result<(), SpillPlanError> {
    if frame.slots.len() > MAX_GRAPH_VERTICES {
        return Err(SpillPlanError::SlotLimit {
            count: frame.slots.len(),
        });
    }
    for (&tmp, slot) in &frame.slots {
        if tmp.bank != frame.bank {
            return Err(SpillPlanError::SlotBank { tmp });
        }
        if tmp.index > MAX_TMP_INDEX {
            return Err(SpillPlanError::SlotIndex { tmp });
        }
        if slot.byte_size == 0 {
            return Err(SpillPlanError::SlotSize { tmp });
        }
        if slot.alignment == 0 || !slot.alignment.is_power_of_two() {
            return Err(SpillPlanError::SlotAlignment {
                tmp,
                alignment: slot.alignment,
            });
        }
        if slot.offset_from_fp >= 0 {
            return Err(SpillPlanError::SlotOffset { tmp });
        }
        let end = slot
            .offset_from_fp
            .checked_add(i64::from(slot.byte_size))
            .ok_or(SpillPlanError::SlotExtent { tmp })?;
        if end > 0 {
            return Err(SpillPlanError::SlotExtent { tmp });
        }
    }
    Ok(())
}
