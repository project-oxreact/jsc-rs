// Adapted from WebKit Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.cpp
// (`validateAssignments`: temporaries that are live together must not share a
// register) and AirStackAllocation.cpp (overlapping spills stay disjoint, and
// ranges that do not overlap may alias).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Independent check of an [`Allocation`](super::Allocation).
//!
//! This does not rerun coloring or slot assignment. It builds interference
//! once for both banks, then checks that plan: interfering temporaries do not
//! share a register, precolored registers are unchanged, every temporary stays
//! in its bank, every live temporary is colored or spilled, spill slots match
//! the caller's widths and the mention schedule, and interfering spills do not
//! alias. Spills that do not interfere may share an address. Locked slots are
//! aligned, stay off spills and pins, and the frame covers them. A scratch
//! mention must keep a register. Nothing is rewritten and no code is emitted.

use super::{
    AllocateOptions, Allocation, Bank, BankAllocation, BankBudget, FixKind, Fixup, Frame,
    InterferenceError, MAX_GRAPH_VERTICES, MAX_PALETTE, MAX_PINNED_SLOTS, MAX_PRECOLORED,
    MAX_TMP_INDEX, Options, PinnedSlot, Role, STACK_ADJUSTMENT_FOR_ALIGNMENT,
    STACK_ALIGNMENT_BYTES, SpillSlot, Tmp, build_interference, interval_for_spill, spill_slot_size,
};
use std::collections::BTreeSet;

/// Why a plan is not a valid allocation of its procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllocationFault {
    Interference(InterferenceError),
    /// Two interfering temporaries of one bank were given the same register.
    ColorConflict {
        left: Tmp,
        right: Tmp,
        register: u32,
    },
    /// A fixed temporary is missing, spilled, or painted a different register.
    Precolored {
        tmp: Tmp,
        register: u32,
    },
    /// A bank record, temporary, or register is outside that bank's class.
    Class {
        bank: Bank,
        tmp: Option<Tmp>,
    },
    /// A spill has no slot, a slot has no spill, or a fill or spill does not
    /// match the mention that should have produced it.
    Spill {
        tmp: Tmp,
    },
    /// A spill meets an interfering spill, the other bank, or a pinned region.
    Alias {
        bank: Bank,
        tmp: Tmp,
    },
    /// A live temporary has neither a register nor a spill.
    Missing {
        tmp: Tmp,
    },
    /// A scratch mention was spilled or has no register.
    Scratch {
        tmp: Tmp,
    },
    /// `Some` is the bank whose own frame is short. `None` is the combined size.
    Frame {
        bank: Option<Bank>,
    },
}

impl std::fmt::Display for AllocationFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Interference(error) => write!(f, "{error}"),
            Self::ColorConflict {
                left,
                right,
                register,
            } => write!(
                f,
                "{left} and {right} interfere and both use register {register}"
            ),
            Self::Precolored { tmp, register } => {
                write!(f, "precolored {tmp} must keep register {register}")
            }
            Self::Class {
                bank,
                tmp: Some(tmp),
            } => {
                write!(f, "{tmp} is not consistent with the {bank:?} allocation")
            }
            Self::Class { bank, tmp: None } => write!(f, "{bank:?} allocation is inconsistent"),
            Self::Spill { tmp } => {
                write!(f, "spill of {tmp} does not match its slot or its mentions")
            }
            Self::Alias { tmp, .. } => write!(
                f,
                "spill slot for {tmp} aliases another live range, a pinned region, or a locked slot"
            ),
            Self::Missing { tmp } => write!(f, "{tmp} has no register and no spill"),
            Self::Scratch { tmp } => write!(f, "scratch {tmp} needs a register"),
            Self::Frame { bank: Some(bank) } => {
                write!(f, "{bank:?} frame size does not cover its slots")
            }
            Self::Frame { bank: None } => {
                write!(f, "allocation frame size does not cover both banks")
            }
        }
    }
}

impl std::error::Error for AllocationFault {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Interference(error) => Some(error),
            _ => None,
        }
    }
}

/// Check `allocation` against `code` and `options`.
///
/// Register conflicts follow the greedy allocator's assignment check: two
/// temporaries that interfere cannot share a register. A coalescable move does
/// not interfere, so its ends may share. Stack aliasing follows spill
/// placement: interfering spills stay disjoint, and a spill stays off the
/// other bank, off pinned regions, and off locked slots. A locked slot is
/// aligned to its alignment, disjoint from pins and other locked slots, and
/// covered by the frame. Calling this twice returns the same fault.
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
/// let plan = allocate(&code, &options).unwrap();
/// verify_allocation(&code, &options, &plan).unwrap();
/// ```
#[must_use = "allocation faults are returned, not logged"]
pub fn verify_allocation(
    code: &super::Code,
    options: &AllocateOptions,
    allocation: &Allocation,
) -> Result<(), AllocationFault> {
    check_shape(Bank::Gp, &allocation.gp, &options.gp)?;
    check_shape(Bank::Fp, &allocation.fp, &options.fp)?;
    if options.pinned.len() > MAX_PINNED_SLOTS {
        return Err(AllocationFault::Frame { bank: None });
    }
    let interference = build_interference(
        code,
        Options {
            bank: None,
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .map_err(AllocationFault::Interference)?;
    check_graph(
        code,
        Bank::Gp,
        &allocation.gp,
        &options.gp,
        &interference.gp,
    )?;
    check_graph(
        code,
        Bank::Fp,
        &allocation.fp,
        &options.fp,
        &interference.fp,
    )?;
    check_locked(allocation, &options.pinned)?;
    check_cross_alias(allocation, &options.pinned)?;
    check_frames(allocation, &options.pinned)?;
    check_schedule(code, &allocation.gp)?;
    check_schedule(code, &allocation.fp)?;
    Ok(())
}

fn check_shape(
    bank: Bank,
    allocation: &BankAllocation,
    budget: &BankBudget,
) -> Result<(), AllocationFault> {
    if allocation.coloring.bank != bank
        || allocation.frame.bank != bank
        || allocation.spills.bank != bank
    {
        return Err(AllocationFault::Class { bank, tmp: None });
    }
    if budget.palette.len() > MAX_PALETTE
        || budget.precolored.len() > MAX_PRECOLORED
        || allocation.coloring.spills.len() > MAX_GRAPH_VERTICES
        || allocation.frame.slots.len() > MAX_GRAPH_VERTICES
        || allocation.coloring.assignment.len() > MAX_GRAPH_VERTICES + MAX_PRECOLORED
    {
        return Err(AllocationFault::Class { bank, tmp: None });
    }
    let mut allowed: BTreeSet<u32> = budget.palette.iter().copied().collect();
    for (&tmp, &register) in &budget.precolored {
        if tmp.bank != bank || tmp.index > MAX_TMP_INDEX {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
        allowed.insert(register);
    }
    for (&tmp, &register) in &allocation.coloring.assignment {
        if tmp.bank != bank || tmp.index > MAX_TMP_INDEX || register > MAX_TMP_INDEX {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
        if !budget.precolored.contains_key(&tmp) && !allowed.contains(&register) {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
    }
    for &tmp in &allocation.coloring.spills {
        if tmp.bank != bank || tmp.index > MAX_TMP_INDEX {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
        if allocation.coloring.assignment.contains_key(&tmp) {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
        if !allocation.frame.slots.contains_key(&tmp) {
            return Err(AllocationFault::Spill { tmp });
        }
    }
    for &tmp in allocation.frame.slots.keys() {
        if !allocation.coloring.spills.contains(&tmp) {
            return Err(AllocationFault::Spill { tmp });
        }
    }
    Ok(())
}

fn check_graph(
    code: &super::Code,
    bank: Bank,
    allocation: &BankAllocation,
    budget: &BankBudget,
    graph: &super::Graph,
) -> Result<(), AllocationFault> {
    if graph.bank() != bank || graph.vertices().len() > MAX_GRAPH_VERTICES {
        return Err(AllocationFault::Class { bank, tmp: None });
    }
    for (&tmp, &register) in &budget.precolored {
        if allocation.coloring.register(tmp) != Some(register) || allocation.coloring.spilled(tmp) {
            return Err(AllocationFault::Precolored { tmp, register });
        }
    }
    for &tmp in graph.vertices() {
        let colored = allocation.coloring.assignment.contains_key(&tmp);
        let spilled = allocation.coloring.spills.contains(&tmp);
        if !colored && !spilled {
            return Err(AllocationFault::Missing { tmp });
        }
    }
    for &tmp in allocation.coloring.assignment.keys() {
        if !graph.vertices().contains(&tmp) && !budget.precolored.contains_key(&tmp) {
            return Err(AllocationFault::Class {
                bank,
                tmp: Some(tmp),
            });
        }
    }
    for &tmp in &allocation.coloring.spills {
        if !graph.vertices().contains(&tmp) {
            return Err(AllocationFault::Spill { tmp });
        }
    }
    for (left, right) in graph.edges() {
        if let (Some(first), Some(second)) = (
            allocation.coloring.register(left),
            allocation.coloring.register(right),
        ) && first == second
        {
            return Err(AllocationFault::ColorConflict {
                left,
                right,
                register: first,
            });
        }
    }
    for block in &code.blocks {
        for inst in &block.insts {
            for mention in &inst.mentions {
                if mention.role != Role::Scratch || mention.tmp.bank != bank {
                    continue;
                }
                let tmp = mention.tmp;
                if allocation.coloring.spilled(tmp) || allocation.coloring.register(tmp).is_none() {
                    return Err(AllocationFault::Scratch { tmp });
                }
            }
        }
    }
    for (&tmp, slot) in &allocation.frame.slots {
        if !slot_matches(budget, tmp, slot) {
            return Err(AllocationFault::Spill { tmp });
        }
    }
    for (left, right) in graph.edges() {
        let Some(first) = allocation.frame.slots.get(&left) else {
            continue;
        };
        let Some(second) = allocation.frame.slots.get(&right) else {
            continue;
        };
        if ranges_overlap(
            first.offset_from_fp,
            first.byte_size,
            second.offset_from_fp,
            second.byte_size,
        ) {
            return Err(AllocationFault::Alias { bank, tmp: left });
        }
    }
    Ok(())
}

fn slot_matches(budget: &BankBudget, tmp: Tmp, slot: &SpillSlot) -> bool {
    let Some(&width) = budget.widths.get(&tmp) else {
        return false;
    };
    let Ok(spec) = spill_slot_size(width) else {
        return false;
    };
    if slot.byte_size != spec.byte_size || slot.alignment != spec.alignment || slot.byte_size == 0 {
        return false;
    }
    if slot.offset_from_fp >= 0 {
        return false;
    }
    match slot.offset_from_fp.checked_add(i64::from(slot.byte_size)) {
        Some(end) => end <= 0,
        None => false,
    }
}

fn check_locked(allocation: &Allocation, pinned: &[PinnedSlot]) -> Result<(), AllocationFault> {
    let banks = [&allocation.gp.frame.locked, &allocation.fp.frame.locked];
    for locked in banks {
        if locked.len() > MAX_PINNED_SLOTS {
            return Err(AllocationFault::Frame { bank: None });
        }
        for slot in locked {
            if !locked_region_ok(slot) {
                return Err(AllocationFault::Frame { bank: None });
            }
        }
    }
    let mut all: Vec<&PinnedSlot> = Vec::new();
    all.extend(allocation.gp.frame.locked.iter());
    all.extend(allocation.fp.frame.locked.iter());
    for (index, slot) in all.iter().enumerate() {
        for other in &all[index + 1..] {
            if ranges_overlap(
                slot.offset_from_fp,
                slot.byte_size,
                other.offset_from_fp,
                other.byte_size,
            ) {
                return Err(AllocationFault::Frame { bank: None });
            }
        }
        for pin in pinned {
            if ranges_overlap(
                slot.offset_from_fp,
                slot.byte_size,
                pin.offset_from_fp,
                pin.byte_size,
            ) {
                return Err(AllocationFault::Frame { bank: None });
            }
        }
    }
    for (bank, frame) in [
        (Bank::Gp, &allocation.gp.frame),
        (Bank::Fp, &allocation.fp.frame),
    ] {
        for (&tmp, slot) in &frame.slots {
            if all.iter().any(|locked| {
                ranges_overlap(
                    slot.offset_from_fp,
                    slot.byte_size,
                    locked.offset_from_fp,
                    locked.byte_size,
                )
            }) {
                return Err(AllocationFault::Alias { bank, tmp });
            }
        }
    }
    Ok(())
}

fn locked_region_ok(slot: &PinnedSlot) -> bool {
    if slot.byte_size == 0
        || slot.alignment == 0
        || !slot.alignment.is_power_of_two()
        || slot.offset_from_fp >= 0
    {
        return false;
    }
    let Some(end) = slot.offset_from_fp.checked_add(i64::from(slot.byte_size)) else {
        return false;
    };
    end <= 0 && slot.offset_from_fp.rem_euclid(i64::from(slot.alignment)) == 0
}

fn check_cross_alias(
    allocation: &Allocation,
    pinned: &[PinnedSlot],
) -> Result<(), AllocationFault> {
    for pin in pinned {
        if pin.byte_size == 0 || pin.offset_from_fp >= 0 || !pin.alignment.is_power_of_two() {
            return Err(AllocationFault::Frame { bank: None });
        }
    }
    for (&tmp, slot) in &allocation.gp.frame.slots {
        if overlaps_pins(slot, pinned) {
            return Err(AllocationFault::Alias {
                bank: Bank::Gp,
                tmp,
            });
        }
    }
    for (&tmp, slot) in &allocation.fp.frame.slots {
        let hits_gp = allocation.gp.frame.slots.values().any(|other| {
            ranges_overlap(
                slot.offset_from_fp,
                slot.byte_size,
                other.offset_from_fp,
                other.byte_size,
            )
        });
        if hits_gp || overlaps_pins(slot, pinned) {
            return Err(AllocationFault::Alias {
                bank: Bank::Fp,
                tmp,
            });
        }
    }
    Ok(())
}

fn overlaps_pins(slot: &SpillSlot, pinned: &[PinnedSlot]) -> bool {
    pinned.iter().any(|pin| {
        ranges_overlap(
            slot.offset_from_fp,
            slot.byte_size,
            pin.offset_from_fp,
            pin.byte_size,
        )
    })
}

fn ranges_overlap(left: i64, left_size: u32, right: i64, right_size: u32) -> bool {
    if left_size == 0 || right_size == 0 {
        return false;
    }
    let Some(left_end) = left.checked_add(i64::from(left_size)) else {
        return true;
    };
    let Some(right_end) = right.checked_add(i64::from(right_size)) else {
        return true;
    };
    left_end > right && right_end > left
}

fn check_frames(allocation: &Allocation, pinned: &[PinnedSlot]) -> Result<(), AllocationFault> {
    let gp = covered_size(
        &allocation.gp.frame,
        pinned,
        &[],
        &allocation.gp.frame.locked,
    )?;
    if allocation.gp.frame.frame_size != gp {
        return Err(AllocationFault::Frame {
            bank: Some(Bank::Gp),
        });
    }
    let extras: Vec<SpillSlot> = allocation.gp.frame.slots.values().copied().collect();
    let mut shared = allocation.gp.frame.locked.clone();
    shared.extend(allocation.fp.frame.locked.iter().copied());
    let fp = covered_size(&allocation.fp.frame, pinned, &extras, &shared)?;
    if allocation.fp.frame.frame_size != fp {
        return Err(AllocationFault::Frame {
            bank: Some(Bank::Fp),
        });
    }
    if allocation.frame_size != gp.max(fp) {
        return Err(AllocationFault::Frame { bank: None });
    }
    Ok(())
}

fn covered_size(
    frame: &Frame,
    pinned: &[PinnedSlot],
    extra: &[SpillSlot],
    locked: &[PinnedSlot],
) -> Result<u32, AllocationFault> {
    let mut extent = 0u64;
    for slot in frame.slots.values() {
        grow(&mut extent, slot.offset_from_fp)?;
    }
    for pin in pinned {
        grow(&mut extent, pin.offset_from_fp)?;
    }
    for slot in extra {
        grow(&mut extent, slot.offset_from_fp)?;
    }
    for slot in locked {
        grow(&mut extent, slot.offset_from_fp)?;
    }
    let alignment = u64::from(STACK_ALIGNMENT_BYTES);
    let mask = alignment - 1;
    let Some(rounded) = extent.checked_add(mask) else {
        return Err(AllocationFault::Frame {
            bank: Some(frame.bank),
        });
    };
    let rounded = rounded & !mask;
    let Some(total) = rounded.checked_add(u64::from(STACK_ADJUSTMENT_FOR_ALIGNMENT)) else {
        return Err(AllocationFault::Frame {
            bank: Some(frame.bank),
        });
    };
    u32::try_from(total).map_err(|_| AllocationFault::Frame {
        bank: Some(frame.bank),
    })
}

fn grow(extent: &mut u64, offset: i64) -> Result<(), AllocationFault> {
    if offset >= 0 {
        return Err(AllocationFault::Frame { bank: None });
    }
    let Some(distance) = offset.checked_neg() else {
        return Err(AllocationFault::Frame { bank: None });
    };
    let Ok(distance) = u64::try_from(distance) else {
        return Err(AllocationFault::Frame { bank: None });
    };
    *extent = (*extent).max(distance);
    Ok(())
}

fn check_schedule(code: &super::Code, allocation: &BankAllocation) -> Result<(), AllocationFault> {
    let scheduled = scheduled_fixups(code, &allocation.frame);
    let actual = &allocation.spills.fixups;
    if actual.len() > scheduled.len() {
        return Err(AllocationFault::Spill {
            tmp: actual[scheduled.len()].tmp,
        });
    }
    for (index, fixup) in scheduled.iter().enumerate() {
        if actual.get(index) != Some(fixup) {
            return Err(AllocationFault::Spill { tmp: fixup.tmp });
        }
    }
    Ok(())
}

/// Mention schedule for one bank. This is the spill/fill order, not a call
/// into the planner: fills of an instruction precede its spills, and `Scratch`
/// is not stored.
fn scheduled_fixups(code: &super::Code, frame: &Frame) -> Vec<Fixup> {
    let mut fixups = Vec::new();
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let inst_id = inst_index as u32;
            let mut fills = Vec::new();
            let mut spills = Vec::new();
            for (mention_index, mention) in inst.mentions.iter().enumerate() {
                if mention.role == Role::Scratch || mention.tmp.bank != frame.bank {
                    continue;
                }
                let Some(slot) = frame.slots.get(&mention.tmp) else {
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
    fixups
}
