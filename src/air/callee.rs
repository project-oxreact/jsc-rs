// Adapted from WebKit Source/JavaScriptCore/b3/air/AirHandleCalleeSaves.cpp
// (used registers filtered to the callee-save set, then one locked slot),
// jit/RegisterAtOffsetList.cpp (frame-pointer packing, low address first),
// b3/air/AirCode.cpp (shift offsets by the slot's size plus its offset, save
// once in the prologue and restore before each return),
// jit/RegisterSet.cpp and assembler/X86_64Registers.h (Linux x86-64 SysV:
// rbx and r12–r15; rsp and rbp are the stack registers; no XMM is saved),
// b3/air/AirStackAllocation.cpp (first-fit the locked slot below the frame
// pointer) and AirStackSlot.h (alignment from the byte size), and
// jit/AssemblyHelpers.cpp (stores and loads walk that list in order).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Linux x86-64 callee-save plan for one allocated procedure.
//!
//! A colored temporary, a clobber, a spill scratch, or a shuffle step can
//! use rbx or r12–r15. Those registers are saved once at entry and restored
//! before every block that has no successor. Each register gets an 8-byte
//! slot. The slots are packed in register-index order from the low address,
//! then the whole area is moved so it stays disjoint from spill slots and
//! pinned regions. rsp, rbp, and a register outside the x86-64 file are
//! rejected.
//!
//! When the allocation already holds a locked slot of this area's size and
//! alignment, the saves are packed into the last such slot. Allocate places
//! that slot before spill slots, so the callee area stays above them.
//! Without a matching slot, the area is first-fit below the spills and pins
//! already on the frame. There is no shrink wrapping, no floating-point
//! callee save, and no code is emitted.

use super::{
    Allocation, Bank, Code, LockedSlot, MAX_BLOCKS, MAX_INSTS, PinnedSlot,
    STACK_ADJUSTMENT_FOR_ALIGNMENT, STACK_ALIGNMENT_BYTES, ShuffleLoc, SpillRewrite, Tmp,
    alignment_for_size,
};
use std::collections::BTreeSet;

/// GPRs the SysV ABI preserves, excluding rsp and rbp.
/// Indices follow the x86-64 register file: rbx, r12, r13, r14, r15.
pub const LINUX_X64_CALLEE_SAVES: [u32; 5] = [3, 12, 13, 14, 15];

const GP_REGISTER_COUNT: u32 = 16;
const FP_REGISTER_COUNT: u32 = 16;
const STACK_POINTER: u32 = 4;
const FRAME_POINTER: u32 = 5;
const CALLEE_BYTES: u32 = 8;
const CALLEE_ALIGNMENT: u32 = 8;

/// Unassigned locked slot for `count` callee-saved registers.
///
/// `None` when `count` is zero or the byte size overflows. Alignment follows
/// `StackSlot::alignment`: 8 bytes for one register, 16 above that.
///
/// ```
/// use jsc_rs::air::callee_save_area;
/// let area = callee_save_area(2).unwrap();
/// assert_eq!(area.byte_size, 16);
/// assert_eq!(area.alignment, 16);
/// assert!(callee_save_area(0).is_none());
/// ```
#[must_use]
pub const fn callee_save_area(count: u32) -> Option<LockedSlot> {
    if count == 0 {
        return None;
    }
    let Some(byte_size) = count.checked_mul(CALLEE_BYTES) else {
        return None;
    };
    Some(LockedSlot {
        byte_size,
        alignment: alignment_for_size(byte_size),
    })
}

/// One callee-saved register and the address where it is stored.
///
/// The range is `[offset_from_fp, offset_from_fp + byte_size)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalleeSave {
    pub register: u32,
    pub offset_from_fp: i64,
    pub byte_size: u32,
}

/// The restore inserted before one return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalleeRestore {
    pub block: u32,
    pub loads: Vec<CalleeSave>,
}

/// Saves at entry, restores at each return, and the frame that covers them.
///
/// `slot_byte_size` is zero when nothing is saved. The locked slot then has
/// no address, and `slot_offset_from_fp` is zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalleeSavePlan {
    pub saves: Vec<CalleeSave>,
    pub restores: Vec<CalleeRestore>,
    pub slot_offset_from_fp: i64,
    pub slot_byte_size: u32,
    pub slot_alignment: u32,
    pub frame_size: u32,
}

/// Why a callee-save plan was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalleeError {
    BlockLimit {
        count: usize,
    },
    InstLimit {
        block: u32,
        count: usize,
    },
    /// The rewrite is not one entry per instruction of this code.
    Shape,
    /// A physical register is outside the Linux x86-64 file.
    Register {
        bank: Bank,
        register: u32,
    },
    /// rsp or rbp was used as an allocatable register.
    Stack {
        register: u32,
    },
    /// A mentioned temporary was neither colored nor spilled.
    Unresolved {
        tmp: Tmp,
    },
    /// A spill, a pin, or the callee area is not a covered aligned range.
    Frame,
}

impl std::fmt::Display for CalleeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BlockLimit { count } => {
                write!(f, "{count} blocks exceeds the limit of {MAX_BLOCKS}")
            }
            Self::InstLimit { block, count } => {
                write!(
                    f,
                    "block {block} has {count} instructions, limit is {MAX_INSTS}"
                )
            }
            Self::Shape => write!(f, "spill rewrite does not match the code"),
            Self::Register { bank, register } => {
                let name = match bank {
                    Bank::Gp => "gp",
                    Bank::Fp => "fp",
                };
                write!(
                    f,
                    "{name} register {register} is outside the Linux x86-64 file"
                )
            }
            Self::Stack { register } => {
                write!(f, "register {register} is rsp or rbp and cannot be saved")
            }
            Self::Unresolved { tmp } => write!(f, "{tmp} has no physical register"),
            Self::Frame => write!(
                f,
                "callee-save frame is not an aligned area disjoint from spills"
            ),
        }
    }
}

impl std::error::Error for CalleeError {}

/// Plan callee saves for a Linux x86-64 procedure.
///
/// `allocation` and `rewrite` are read and not rebuilt. A scratch or shuffle
/// register is saved even when no temporary was colored to it. Blocks with
/// no successors are the returns. A procedure that never returns still
/// records the saves. A locked slot whose size and alignment match the save
/// area is reused; the last match wins. Otherwise the area is placed below
/// the frame's existing slots.
///
/// ```
/// use jsc_rs::air::{
///     AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, Tmp, allocate,
///     plan_callee_saves, rewrite_spills,
/// };
/// let tmp = Tmp::gp(1);
/// let code = Code::new([Block::new(
///     [Inst::mentions([Mention::new(tmp, Role::Use)])],
///     [],
/// )]);
/// let options = AllocateOptions {
///     gp: BankBudget {
///         palette: vec![3],
///         ..BankBudget::default()
///     },
///     ..AllocateOptions::default()
/// };
/// let allocation = allocate(&code, &options).unwrap();
/// let rewrite = rewrite_spills(&code, &options, &allocation).unwrap();
/// let plan = plan_callee_saves(&code, &allocation, &rewrite).unwrap();
/// assert_eq!(plan.saves.len(), 1);
/// assert_eq!(plan.saves[0].register, 3);
/// assert_eq!(plan.saves[0].offset_from_fp, -8);
/// assert_eq!(plan.frame_size, 16);
/// assert_eq!(plan.restores.len(), 1);
/// ```
#[must_use = "callee-save errors are returned, not logged"]
pub fn plan_callee_saves(
    code: &Code,
    allocation: &Allocation,
    rewrite: &SpillRewrite,
) -> Result<CalleeSavePlan, CalleeError> {
    check_shape(code, rewrite)?;
    check_frames(allocation)?;
    let saves = collect_saves(code, allocation, rewrite)?;
    let returns = return_blocks(code);
    if saves.is_empty() {
        return Ok(CalleeSavePlan {
            saves: Vec::new(),
            restores: restores(&returns, &[]),
            slot_offset_from_fp: 0,
            slot_byte_size: 0,
            slot_alignment: 0,
            frame_size: allocation.frame_size,
        });
    }
    let packed = pack(&saves)?;
    let count = u32::try_from(saves.len()).map_err(|_| CalleeError::Frame)?;
    let area = callee_save_area(count).ok_or(CalleeError::Frame)?;
    let slot_byte_size = area.byte_size;
    let slot_alignment = area.alignment;
    let chosen = matching_locked(allocation, slot_byte_size, slot_alignment);
    let mut neighbors = obstacles(allocation);
    let slot_offset_from_fp = if let Some(slot) = chosen {
        if let Some(index) = neighbors
            .iter()
            .rposition(|&(offset, size)| offset == slot.offset_from_fp && size == slot.byte_size)
        {
            neighbors.remove(index);
        }
        slot.offset_from_fp
    } else {
        neighbors.sort_by(|left, right| right.0.cmp(&left.0).then(right.1.cmp(&left.1)));
        neighbors.dedup();
        place_slot(slot_byte_size, slot_alignment, &neighbors)?
    };
    let addend = i64::from(slot_byte_size)
        .checked_add(slot_offset_from_fp)
        .ok_or(CalleeError::Frame)?;
    let mut stored = Vec::with_capacity(packed.len());
    for (register, uncorrected) in packed {
        let offset_from_fp = uncorrected.checked_add(addend).ok_or(CalleeError::Frame)?;
        stored.push(CalleeSave {
            register,
            offset_from_fp,
            byte_size: CALLEE_BYTES,
        });
    }
    let frame_size = align_frame(extent_of(slot_offset_from_fp)?)?.max(allocation.frame_size);
    check_placed(
        &stored,
        slot_offset_from_fp,
        slot_byte_size,
        slot_alignment,
        &neighbors,
        frame_size,
    )?;
    Ok(CalleeSavePlan {
        restores: restores(&returns, &stored),
        saves: stored,
        slot_offset_from_fp,
        slot_byte_size,
        slot_alignment,
        frame_size,
    })
}

fn check_shape(code: &Code, rewrite: &SpillRewrite) -> Result<(), CalleeError> {
    if code.blocks.len() > MAX_BLOCKS {
        return Err(CalleeError::BlockLimit {
            count: code.blocks.len(),
        });
    }
    let mut cursor = 0usize;
    for (block_index, block) in code.blocks.iter().enumerate() {
        if block.insts.len() > MAX_INSTS {
            return Err(CalleeError::InstLimit {
                block: block_index as u32,
                count: block.insts.len(),
            });
        }
        for (inst_index, _) in block.insts.iter().enumerate() {
            let Some(lowered) = rewrite.insts.get(cursor) else {
                return Err(CalleeError::Shape);
            };
            if lowered.block != block_index as u32 || lowered.inst != inst_index as u32 {
                return Err(CalleeError::Shape);
            }
            cursor += 1;
        }
    }
    if rewrite.insts.len() != cursor {
        return Err(CalleeError::Shape);
    }
    Ok(())
}

fn check_frames(allocation: &Allocation) -> Result<(), CalleeError> {
    if allocation.gp.coloring.bank != Bank::Gp
        || allocation.fp.coloring.bank != Bank::Fp
        || allocation.gp.frame.bank != Bank::Gp
        || allocation.fp.frame.bank != Bank::Fp
    {
        return Err(CalleeError::Shape);
    }
    if !allocation.frame_size.is_multiple_of(STACK_ALIGNMENT_BYTES) {
        return Err(CalleeError::Frame);
    }
    for frame in [&allocation.gp.frame, &allocation.fp.frame] {
        if frame.frame_size > allocation.frame_size
            || !frame.frame_size.is_multiple_of(STACK_ALIGNMENT_BYTES)
        {
            return Err(CalleeError::Frame);
        }
        for (&tmp, slot) in &frame.slots {
            if tmp.bank != frame.bank {
                return Err(CalleeError::Shape);
            }
            check_region(slot.offset_from_fp, slot.byte_size, slot.alignment)?;
            if extent_of(slot.offset_from_fp)? > u64::from(frame.frame_size) {
                return Err(CalleeError::Frame);
            }
        }
        for pin in &frame.pinned {
            check_region(pin.offset_from_fp, pin.byte_size, pin.alignment)?;
            if extent_of(pin.offset_from_fp)? > u64::from(frame.frame_size) {
                return Err(CalleeError::Frame);
            }
        }
        for slot in &frame.locked {
            check_region(slot.offset_from_fp, slot.byte_size, slot.alignment)?;
            if extent_of(slot.offset_from_fp)? > u64::from(frame.frame_size) {
                return Err(CalleeError::Frame);
            }
        }
    }
    Ok(())
}

fn check_region(offset: i64, byte_size: u32, alignment: u32) -> Result<(), CalleeError> {
    if byte_size == 0 || alignment == 0 || !alignment.is_power_of_two() || offset >= 0 {
        return Err(CalleeError::Frame);
    }
    let end = offset
        .checked_add(i64::from(byte_size))
        .ok_or(CalleeError::Frame)?;
    if end > 0 || offset.rem_euclid(i64::from(alignment)) != 0 {
        return Err(CalleeError::Frame);
    }
    Ok(())
}

fn collect_saves(
    code: &Code,
    allocation: &Allocation,
    rewrite: &SpillRewrite,
) -> Result<Vec<u32>, CalleeError> {
    let mut saves = BTreeSet::new();
    for block in &code.blocks {
        for inst in &block.insts {
            for mention in &inst.mentions {
                note_tmp(allocation, mention.tmp, &mut saves)?;
            }
            for &tmp in inst.early_clobbers.iter().chain(&inst.late_clobbers) {
                note_tmp(allocation, tmp, &mut saves)?;
            }
        }
    }
    for lowered in &rewrite.insts {
        for transfer in lowered
            .fills
            .transfers
            .iter()
            .chain(&lowered.spills.transfers)
        {
            note_register(transfer.tmp.bank, transfer.scratch, &mut saves)?;
        }
        for step in lowered
            .fills
            .shuffle
            .steps
            .iter()
            .chain(&lowered.spills.shuffle.steps)
        {
            note_loc(step.src, &mut saves)?;
            note_loc(step.dst, &mut saves)?;
        }
    }
    Ok(saves.into_iter().collect())
}

fn note_tmp(
    allocation: &Allocation,
    tmp: Tmp,
    saves: &mut BTreeSet<u32>,
) -> Result<(), CalleeError> {
    let coloring = match tmp.bank {
        Bank::Gp => &allocation.gp.coloring,
        Bank::Fp => &allocation.fp.coloring,
    };
    if coloring.bank != tmp.bank {
        return Err(CalleeError::Shape);
    }
    if coloring.spilled(tmp) {
        return Ok(());
    }
    let Some(register) = coloring.register(tmp) else {
        return Err(CalleeError::Unresolved { tmp });
    };
    note_register(tmp.bank, register, saves)
}

fn note_loc(loc: ShuffleLoc, saves: &mut BTreeSet<u32>) -> Result<(), CalleeError> {
    match loc {
        ShuffleLoc::Reg(tmp) => note_register(tmp.bank, tmp.index, saves),
        ShuffleLoc::Slot { .. } => Ok(()),
    }
}

fn note_register(bank: Bank, register: u32, saves: &mut BTreeSet<u32>) -> Result<(), CalleeError> {
    let limit = match bank {
        Bank::Gp => GP_REGISTER_COUNT,
        Bank::Fp => FP_REGISTER_COUNT,
    };
    if register >= limit {
        return Err(CalleeError::Register { bank, register });
    }
    if bank == Bank::Gp && (register == STACK_POINTER || register == FRAME_POINTER) {
        return Err(CalleeError::Stack { register });
    }
    if bank == Bank::Gp && LINUX_X64_CALLEE_SAVES.contains(&register) {
        saves.insert(register);
    }
    Ok(())
}

fn return_blocks(code: &Code) -> Vec<u32> {
    code.blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.successors.is_empty())
        .map(|(index, _)| index as u32)
        .collect()
}

fn restores(blocks: &[u32], loads: &[CalleeSave]) -> Vec<CalleeRestore> {
    blocks
        .iter()
        .map(|&block| CalleeRestore {
            block,
            loads: loads.to_vec(),
        })
        .collect()
}

/// FramePointerBased `RegisterAtOffsetList`: start at `-byte_size` and give
/// each Width64 register the next 8-byte address, walking indices upward.
fn pack(registers: &[u32]) -> Result<Vec<(u32, i64)>, CalleeError> {
    let count = i64::try_from(registers.len()).map_err(|_| CalleeError::Frame)?;
    let byte_size = count
        .checked_mul(i64::from(CALLEE_BYTES))
        .ok_or(CalleeError::Frame)?;
    let start = byte_size.checked_neg().ok_or(CalleeError::Frame)?;
    let mut offset = start;
    let mut packed = Vec::with_capacity(registers.len());
    for &register in registers {
        offset = round_up_i64(offset, i64::from(CALLEE_ALIGNMENT))?;
        packed.push((register, offset));
        offset = offset
            .checked_add(i64::from(CALLEE_BYTES))
            .ok_or(CalleeError::Frame)?;
    }
    if offset.checked_sub(start) != Some(byte_size) {
        return Err(CalleeError::Frame);
    }
    Ok(packed)
}

fn obstacles(allocation: &Allocation) -> Vec<(i64, u32)> {
    let mut regions = Vec::new();
    for frame in [&allocation.gp.frame, &allocation.fp.frame] {
        for slot in frame.slots.values() {
            regions.push((slot.offset_from_fp, slot.byte_size));
        }
        for pin in &frame.pinned {
            regions.push((pin.offset_from_fp, pin.byte_size));
        }
        for slot in &frame.locked {
            regions.push((slot.offset_from_fp, slot.byte_size));
        }
    }
    regions
}

/// Last locked slot whose size and alignment are the callee-save area.
fn matching_locked(allocation: &Allocation, byte_size: u32, alignment: u32) -> Option<PinnedSlot> {
    allocation
        .gp
        .frame
        .locked
        .iter()
        .chain(allocation.fp.frame.locked.iter())
        .rfind(|slot| slot.byte_size == byte_size && slot.alignment == alignment)
        .copied()
}

fn place_slot(
    byte_size: u32,
    alignment: u32,
    neighbors: &[(i64, u32)],
) -> Result<i64, CalleeError> {
    let mut offset = align_slot(
        i64::from(byte_size)
            .checked_neg()
            .ok_or(CalleeError::Frame)?,
        alignment,
    )?;
    for &(other_offset, other_size) in neighbors {
        if ranges_overlap(offset, byte_size, other_offset, other_size)? {
            let pushed = other_offset
                .checked_sub(i64::from(byte_size))
                .ok_or(CalleeError::Frame)?;
            offset = align_slot(pushed, alignment)?;
        }
    }
    if offset >= 0 {
        return Err(CalleeError::Frame);
    }
    Ok(offset)
}

fn align_slot(offset: i64, alignment: u32) -> Result<i64, CalleeError> {
    if offset >= 0 || alignment == 0 || !alignment.is_power_of_two() {
        return Err(CalleeError::Frame);
    }
    let span = extent_of(offset)?;
    let alignment = u64::from(alignment);
    let rounded = span.checked_add(alignment - 1).ok_or(CalleeError::Frame)? & !(alignment - 1);
    let placed = i64::try_from(rounded)
        .ok()
        .and_then(i64::checked_neg)
        .ok_or(CalleeError::Frame)?;
    if placed >= 0 {
        return Err(CalleeError::Frame);
    }
    Ok(placed)
}

fn ranges_overlap(
    left: i64,
    left_size: u32,
    right: i64,
    right_size: u32,
) -> Result<bool, CalleeError> {
    let left_end = left
        .checked_add(i64::from(left_size))
        .ok_or(CalleeError::Frame)?;
    let right_end = right
        .checked_add(i64::from(right_size))
        .ok_or(CalleeError::Frame)?;
    if left == left_end || right == right_end {
        return Ok(false);
    }
    Ok(left_end > right && right_end > left)
}

fn round_up_i64(value: i64, alignment: i64) -> Result<i64, CalleeError> {
    if alignment <= 0 || !u64::try_from(alignment).is_ok_and(|value| value.is_power_of_two()) {
        return Err(CalleeError::Frame);
    }
    let mask = alignment - 1;
    value
        .checked_add(mask)
        .map(|sum| sum & !mask)
        .ok_or(CalleeError::Frame)
}

fn extent_of(offset: i64) -> Result<u64, CalleeError> {
    let distance = offset.checked_neg().ok_or(CalleeError::Frame)?;
    u64::try_from(distance).map_err(|_| CalleeError::Frame)
}

fn align_frame(extent: u64) -> Result<u32, CalleeError> {
    let alignment = u64::from(STACK_ALIGNMENT_BYTES);
    let rounded = extent
        .checked_add(alignment - 1)
        .ok_or(CalleeError::Frame)?
        & !(alignment - 1);
    let total = rounded
        .checked_add(u64::from(STACK_ADJUSTMENT_FOR_ALIGNMENT))
        .ok_or(CalleeError::Frame)?;
    u32::try_from(total).map_err(|_| CalleeError::Frame)
}

fn check_placed(
    saves: &[CalleeSave],
    slot_offset: i64,
    slot_size: u32,
    alignment: u32,
    neighbors: &[(i64, u32)],
    frame_size: u32,
) -> Result<(), CalleeError> {
    check_region(slot_offset, slot_size, alignment)?;
    if extent_of(slot_offset)? > u64::from(frame_size)
        || !frame_size.is_multiple_of(STACK_ALIGNMENT_BYTES)
    {
        return Err(CalleeError::Frame);
    }
    for &(other, other_size) in neighbors {
        if ranges_overlap(slot_offset, slot_size, other, other_size)? {
            return Err(CalleeError::Frame);
        }
        if extent_of(other)? > u64::from(frame_size) {
            return Err(CalleeError::Frame);
        }
    }
    let slot_end = slot_offset
        .checked_add(i64::from(slot_size))
        .ok_or(CalleeError::Frame)?;
    let mut previous: Option<i64> = None;
    for save in saves {
        if save.byte_size != CALLEE_BYTES {
            return Err(CalleeError::Frame);
        }
        check_region(save.offset_from_fp, save.byte_size, CALLEE_ALIGNMENT)?;
        let end = save
            .offset_from_fp
            .checked_add(i64::from(save.byte_size))
            .ok_or(CalleeError::Frame)?;
        if save.offset_from_fp < slot_offset || end > slot_end {
            return Err(CalleeError::Frame);
        }
        if let Some(earlier) = previous {
            let earlier_end = earlier
                .checked_add(i64::from(CALLEE_BYTES))
                .ok_or(CalleeError::Frame)?;
            if save.offset_from_fp < earlier_end {
                return Err(CalleeError::Frame);
            }
        }
        for &(other, other_size) in neighbors {
            if ranges_overlap(save.offset_from_fp, save.byte_size, other, other_size)? {
                return Err(CalleeError::Frame);
            }
        }
        previous = Some(save.offset_from_fp);
    }
    Ok(())
}
