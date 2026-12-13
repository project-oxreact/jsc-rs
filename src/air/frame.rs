// Adapted from WebKit Source/JavaScriptCore/b3/air/AirLowerStackArgs.cpp
// (reserve a conservative call-argument area, add it to the frame, then
// turn stack and callArg operands into frame-pointer addresses),
// b3/air/AirCode.h (the area is rounded up to the stack alignment and the
// final frame keeps the caller header aligned), b3/B3Bank.h (CallArg does
// not name a bank, so the reservation is the FP conservative width), and
// b3/air/AirArg.h (an x86-64 address displacement is an i32, and that form
// is valid for every width).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Final stack frame for one allocated procedure.
//!
//! The local frame already holds spill slots, locked slots, pins, and
//! callee saves. This adds the outgoing call-argument area below that
//! frame and resolves every one of those regions, plus each requested
//! access, to a frame-pointer displacement. On x86-64 that displacement
//! is always the chosen form when it fits in 32 bits. A sum that does
//! not fit, a call argument that walks out of the reserved area, and a
//! partial zero-def of a wider spill are rejected. A narrow zero-def is
//! not repaired with a high-half store. ARM64 materialization of a large
//! displacement and lowering `Lea` to an add are unsupported. Call-argument
//! offsets are supplied by the caller. Nothing is emitted.

use super::{
    Allocation, Bank, CALLER_FRAME_AND_PC_BYTES, CalleeSavePlan, Frame, PinnedSlot,
    STACK_ALIGNMENT_BYTES, SpillSlot, Tmp, alignment_for_size,
};
use std::collections::BTreeSet;

/// Bytes reserved past each `callArg` offset.
///
/// Air does not record which bank a call argument uses, so the reservation
/// is the conservative FP width: 16 bytes when the procedure uses SIMD,
/// otherwise 8.
///
/// ```
/// use jsc_rs::air::conservative_call_arg_bytes;
/// assert_eq!(conservative_call_arg_bytes(false), 8);
/// assert_eq!(conservative_call_arg_bytes(true), 16);
/// ```
#[must_use]
pub const fn conservative_call_arg_bytes(uses_simd: bool) -> u32 {
    if uses_simd { 16 } else { 8 }
}

/// One stack operand to resolve after the frame is final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackAccess {
    /// A field of a spill slot. `displacement` is added to the slot's
    /// offset from the frame pointer, matching `Arg::stack`.
    Spill {
        tmp: Tmp,
        displacement: i32,
        width: u32,
        extended: bool,
        /// A narrow zero-def of a wider spill. Air inserts a second store
        /// for the high half. This phase does not, and rejects that case.
        zero_def: bool,
    },
    /// A field of a locked slot. `index` is the slot's place in that bank's
    /// locked list.
    Locked {
        bank: Bank,
        index: u32,
        displacement: i32,
        width: u32,
        extended: bool,
    },
    /// A field of one callee-saved register's slot.
    Callee {
        register: u32,
        displacement: i32,
        width: u32,
        extended: bool,
    },
    /// An outgoing argument at `offset` bytes from the stack pointer,
    /// matching `Arg::callArg`. The offset is never negative.
    CallArg {
        offset: u32,
        width: u32,
        extended: bool,
    },
}

impl StackAccess {
    #[must_use]
    pub const fn call_arg(offset: u32, width: u32) -> Self {
        Self::CallArg {
            offset,
            width,
            extended: false,
        }
    }

    #[must_use]
    pub const fn spill(tmp: Tmp, displacement: i32, width: u32) -> Self {
        Self::Spill {
            tmp,
            displacement,
            width,
            extended: false,
            zero_def: false,
        }
    }
}

/// Which register the resolved displacement is added to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressBase {
    /// `rbp + offset`. This is the x86-64 form for every width.
    FramePointer,
    /// A stackmap or patchpoint. Still `rbp + offset`. The offset is not
    /// rewritten into a stack-pointer address.
    ExtendedFramePointer,
}

/// A resolved stack address. Both displacements are recorded. x86-64
/// selects the frame-pointer form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackAddress {
    pub base: AddressBase,
    pub offset_from_fp: i32,
    pub offset_from_sp: i32,
}

/// Which region a resolved address names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Spill(Tmp),
    Locked { bank: Bank, index: u32 },
    Pin { bank: Bank, index: u32 },
    Callee(u32),
}

/// One slot on the final frame, at displacement zero of that slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedRegion {
    pub kind: RegionKind,
    pub address: StackAddress,
    pub byte_size: u32,
}

/// Local frame, outgoing area, and the addresses of every slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePlan {
    /// Spill, lock, pin, and callee-save frame before outgoing arguments.
    pub local_frame_size: u32,
    /// Outgoing area. A multiple of the stack alignment, or zero when
    /// there is no call argument.
    pub call_arg_area: u32,
    /// `local_frame_size + call_arg_area`. Adding the caller header leaves
    /// the stack pointer aligned.
    pub frame_size: u32,
    pub uses_simd: bool,
    pub regions: Vec<PlacedRegion>,
    /// One address per input access, in that order.
    pub accesses: Vec<StackAddress>,
}

/// Why the final frame was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// `frame_size + CallerFrameAndPC` is not a multiple of the stack alignment.
    Align { frame_size: u32 },
    /// A bank's frame is larger than the allocation frame, or the bank tag
    /// does not match the side it was stored on.
    Bank { bank: Bank },
    /// A spill, pin, or locked slot is not a negative aligned range inside
    /// its frame.
    Slot,
    /// The callee-save area does not contain its registers.
    Callee,
    /// Two regions that cannot share an address overlap. Same-bank spills
    /// may share, and a pin that copies a spill is that spill.
    Alias,
    /// The access width is not 1, 2, 4, 8, or 16 bytes.
    Width { width: u32 },
    /// The access does not lie inside its slot or the outgoing area.
    OutOfSlot,
    /// A sum does not fit in the frame size or in a 32-bit displacement.
    Overflow,
    /// A zero-def writes fewer bytes than its spill slot.
    PartialZeroDef {
        tmp: Tmp,
        slot_size: u32,
        width: u32,
    },
    /// A zero-def was requested for something other than a spill.
    ZeroDef,
    /// The access names a slot this frame does not have.
    Missing,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Align { frame_size } => {
                write!(
                    f,
                    "frame size {frame_size} is not a multiple of the stack alignment"
                )
            }
            Self::Bank { bank } => {
                let name = match bank {
                    Bank::Gp => "gp",
                    Bank::Fp => "fp",
                };
                write!(f, "{name} frame does not match the allocation frame")
            }
            Self::Slot => write!(f, "stack slot is not an aligned range inside the frame"),
            Self::Callee => write!(f, "callee-save slot does not contain its registers"),
            Self::Alias => write!(f, "stack regions that must stay apart overlap"),
            Self::Width { width } => {
                write!(f, "stack access width {width} is not 1, 2, 4, 8, or 16")
            }
            Self::OutOfSlot => write!(f, "stack access is outside its slot"),
            Self::Overflow => write!(f, "stack address or frame size overflowed"),
            Self::PartialZeroDef {
                tmp,
                slot_size,
                width,
            } => write!(
                f,
                "zero-def of {tmp} writes {width} bytes of a {slot_size}-byte spill"
            ),
            Self::ZeroDef => write!(f, "partial zero-def is only defined for a spill"),
            Self::Missing => write!(f, "stack access names a slot that is not on the frame"),
        }
    }
}

impl std::error::Error for FrameError {}

#[derive(Clone, Copy)]
struct RawRegion {
    kind: RegionKind,
    offset: i64,
    byte_size: u32,
}

/// Add the outgoing argument area and resolve stack addresses.
///
/// `accesses` are the stack and `callArg` operands. Call arguments grow
/// the area by `offset + conservative_call_arg_bytes`, rounded up to the
/// stack alignment; the largest request wins. Slot offsets are not moved.
/// An `extended` access stays frame-pointer relative. Calling this twice
/// on the same input returns the same plan.
///
/// ```
/// use jsc_rs::air::{
///     AllocateOptions, Block, Code, StackAccess, allocate, layout_frame, plan_callee_saves,
///     rewrite_spills,
/// };
/// let code = Code::new([Block::new([], [])]);
/// let options = AllocateOptions::default();
/// let allocation = allocate(&code, &options).unwrap();
/// let rewrite = rewrite_spills(&code, &options, &allocation).unwrap();
/// let callee = plan_callee_saves(&code, &allocation, &rewrite).unwrap();
/// let plan = layout_frame(&allocation, &callee, &[StackAccess::call_arg(0, 8)], false)?;
/// assert_eq!(plan.local_frame_size, 0);
/// assert_eq!(plan.call_arg_area, 16);
/// assert_eq!(plan.frame_size, 16);
/// assert_eq!(plan.accesses[0].offset_from_fp, -16);
/// assert_eq!(plan.accesses[0].offset_from_sp, 0);
/// # Ok::<(), jsc_rs::air::FrameError>(())
/// ```
#[must_use = "frame layout errors are returned, not logged"]
pub fn layout_frame(
    allocation: &Allocation,
    callee: &CalleeSavePlan,
    accesses: &[StackAccess],
    uses_simd: bool,
) -> Result<FramePlan, FrameError> {
    let local_frame_size = local_frame(allocation, callee)?;
    let regions = collect_regions(allocation)?;
    check_disjoint(&regions)?;
    check_callee(callee, &regions)?;
    for access in accesses {
        check_width(access_width(access))?;
        if access_zero_def(access) && !matches!(access, StackAccess::Spill { .. }) {
            return Err(FrameError::ZeroDef);
        }
    }
    let call_arg_area = call_arg_area(accesses, uses_simd)?;
    for access in accesses {
        if let StackAccess::CallArg { offset, width, .. } = access {
            let end = offset.checked_add(*width).ok_or(FrameError::Overflow)?;
            if end > call_arg_area {
                return Err(FrameError::OutOfSlot);
            }
        }
    }
    let frame_size = local_frame_size
        .checked_add(call_arg_area)
        .ok_or(FrameError::Overflow)?;
    require_aligned(frame_size)?;

    let mut placed = Vec::with_capacity(regions.len() + callee.saves.len());
    for region in &regions {
        placed.push(PlacedRegion {
            kind: region.kind,
            address: resolve_address(region.offset, frame_size, false)?,
            byte_size: region.byte_size,
        });
    }
    for save in &callee.saves {
        placed.push(PlacedRegion {
            kind: RegionKind::Callee(save.register),
            address: resolve_address(save.offset_from_fp, frame_size, false)?,
            byte_size: save.byte_size,
        });
    }
    let mut resolved = Vec::with_capacity(accesses.len());
    for access in accesses {
        resolved.push(resolve_access(allocation, callee, access, frame_size)?);
    }
    Ok(FramePlan {
        local_frame_size,
        call_arg_area,
        frame_size,
        uses_simd,
        regions: placed,
        accesses: resolved,
    })
}

fn local_frame(allocation: &Allocation, callee: &CalleeSavePlan) -> Result<u32, FrameError> {
    require_aligned(allocation.frame_size)?;
    require_aligned(allocation.gp.frame.frame_size)?;
    require_aligned(allocation.fp.frame.frame_size)?;
    require_aligned(callee.frame_size)?;
    if allocation.gp.frame.bank != Bank::Gp {
        return Err(FrameError::Bank { bank: Bank::Gp });
    }
    if allocation.fp.frame.bank != Bank::Fp {
        return Err(FrameError::Bank { bank: Bank::Fp });
    }
    if allocation.gp.frame.frame_size > allocation.frame_size {
        return Err(FrameError::Bank { bank: Bank::Gp });
    }
    if allocation.fp.frame.frame_size > allocation.frame_size {
        return Err(FrameError::Bank { bank: Bank::Fp });
    }
    Ok(allocation.frame_size.max(callee.frame_size))
}

fn require_aligned(frame_size: u32) -> Result<(), FrameError> {
    if !frame_size.is_multiple_of(STACK_ALIGNMENT_BYTES) {
        return Err(FrameError::Align { frame_size });
    }
    let total = u64::from(frame_size) + u64::from(CALLER_FRAME_AND_PC_BYTES);
    if !total.is_multiple_of(u64::from(STACK_ALIGNMENT_BYTES)) {
        return Err(FrameError::Align { frame_size });
    }
    Ok(())
}

fn collect_regions(allocation: &Allocation) -> Result<Vec<RawRegion>, FrameError> {
    let mut regions = Vec::new();
    push_bank(&allocation.gp.frame, Bank::Gp, &mut regions)?;
    push_bank(&allocation.fp.frame, Bank::Fp, &mut regions)?;
    Ok(regions)
}

fn push_bank(frame: &Frame, bank: Bank, regions: &mut Vec<RawRegion>) -> Result<(), FrameError> {
    for (&tmp, slot) in &frame.slots {
        if tmp.bank != bank {
            return Err(FrameError::Slot);
        }
        regions.push(checked_slot(frame, RegionKind::Spill(tmp), slot)?);
    }
    for (index, slot) in frame.locked.iter().enumerate() {
        let index = u32::try_from(index).map_err(|_| FrameError::Overflow)?;
        regions.push(checked_pin(
            frame,
            RegionKind::Locked { bank, index },
            slot,
        )?);
    }
    for (index, slot) in frame.pinned.iter().enumerate() {
        let index = u32::try_from(index).map_err(|_| FrameError::Overflow)?;
        regions.push(checked_pin(frame, RegionKind::Pin { bank, index }, slot)?);
    }
    Ok(())
}

fn checked_slot(
    frame: &Frame,
    kind: RegionKind,
    slot: &SpillSlot,
) -> Result<RawRegion, FrameError> {
    check_region(
        slot.offset_from_fp,
        slot.byte_size,
        slot.alignment,
        frame.frame_size,
    )?;
    Ok(RawRegion {
        kind,
        offset: slot.offset_from_fp,
        byte_size: slot.byte_size,
    })
}

fn checked_pin(
    frame: &Frame,
    kind: RegionKind,
    slot: &PinnedSlot,
) -> Result<RawRegion, FrameError> {
    check_region(
        slot.offset_from_fp,
        slot.byte_size,
        slot.alignment,
        frame.frame_size,
    )?;
    Ok(RawRegion {
        kind,
        offset: slot.offset_from_fp,
        byte_size: slot.byte_size,
    })
}

fn check_region(
    offset: i64,
    byte_size: u32,
    alignment: u32,
    frame_size: u32,
) -> Result<(), FrameError> {
    if byte_size == 0 || alignment == 0 || !alignment.is_power_of_two() || offset >= 0 {
        return Err(FrameError::Slot);
    }
    if offset.rem_euclid(i64::from(alignment)) != 0 {
        return Err(FrameError::Slot);
    }
    let end = offset
        .checked_add(i64::from(byte_size))
        .ok_or(FrameError::Overflow)?;
    if end > 0 {
        return Err(FrameError::Slot);
    }
    let extent = offset.checked_neg().ok_or(FrameError::Overflow)?;
    let extent = u64::try_from(extent).map_err(|_| FrameError::Overflow)?;
    if extent > u64::from(frame_size) {
        return Err(FrameError::Slot);
    }
    Ok(())
}

fn check_disjoint(regions: &[RawRegion]) -> Result<(), FrameError> {
    for (index, region) in regions.iter().enumerate() {
        for other in &regions[index + 1..] {
            if !overlaps(
                region.offset,
                region.byte_size,
                other.offset,
                other.byte_size,
            )? {
                continue;
            }
            if overlap_allowed(region, other) {
                continue;
            }
            return Err(FrameError::Alias);
        }
    }
    Ok(())
}

/// Same-bank spills may share an address. Pins may overlap each other.
/// The FP frame stores each GP spill again as a pin of the same range.
fn overlap_allowed(left: &RawRegion, right: &RawRegion) -> bool {
    match (left.kind, right.kind) {
        (RegionKind::Spill(left_tmp), RegionKind::Spill(right_tmp)) => {
            left_tmp.bank == right_tmp.bank
        }
        (RegionKind::Pin { .. }, RegionKind::Pin { .. }) => true,
        (RegionKind::Spill(_), RegionKind::Pin { .. })
        | (RegionKind::Pin { .. }, RegionKind::Spill(_)) => same_range(left, right),
        _ => false,
    }
}

fn same_range(left: &RawRegion, right: &RawRegion) -> bool {
    left.offset == right.offset && left.byte_size == right.byte_size
}

fn check_callee(callee: &CalleeSavePlan, regions: &[RawRegion]) -> Result<(), FrameError> {
    if callee.slot_byte_size == 0 {
        if callee.slot_alignment != 0 || callee.slot_offset_from_fp != 0 || !callee.saves.is_empty()
        {
            return Err(FrameError::Callee);
        }
        return Ok(());
    }
    if callee.saves.is_empty() || callee.slot_alignment != alignment_for_size(callee.slot_byte_size)
    {
        return Err(FrameError::Callee);
    }
    check_region(
        callee.slot_offset_from_fp,
        callee.slot_byte_size,
        callee.slot_alignment,
        callee.frame_size,
    )
    .map_err(|err| match err {
        FrameError::Overflow => FrameError::Overflow,
        _ => FrameError::Callee,
    })?;
    let mut seen = BTreeSet::new();
    let slot_end = callee
        .slot_offset_from_fp
        .checked_add(i64::from(callee.slot_byte_size))
        .ok_or(FrameError::Overflow)?;
    for save in &callee.saves {
        if !seen.insert(save.register) || save.byte_size != 8 {
            return Err(FrameError::Callee);
        }
        check_region(save.offset_from_fp, save.byte_size, 8, callee.frame_size).map_err(|err| {
            match err {
                FrameError::Overflow => FrameError::Overflow,
                _ => FrameError::Callee,
            }
        })?;
        let save_end = save
            .offset_from_fp
            .checked_add(i64::from(save.byte_size))
            .ok_or(FrameError::Overflow)?;
        if save.offset_from_fp < callee.slot_offset_from_fp || save_end > slot_end {
            return Err(FrameError::Callee);
        }
    }
    for region in regions {
        if let RegionKind::Locked { .. } = region.kind
            && region.offset == callee.slot_offset_from_fp
            && region.byte_size == callee.slot_byte_size
        {
            continue;
        }
        if overlaps(
            callee.slot_offset_from_fp,
            callee.slot_byte_size,
            region.offset,
            region.byte_size,
        )? {
            return Err(FrameError::Alias);
        }
    }
    Ok(())
}

fn call_arg_area(accesses: &[StackAccess], uses_simd: bool) -> Result<u32, FrameError> {
    let conservative = conservative_call_arg_bytes(uses_simd);
    let mut area = 0u32;
    for access in accesses {
        let StackAccess::CallArg { offset, .. } = access else {
            continue;
        };
        let reach = offset
            .checked_add(conservative)
            .ok_or(FrameError::Overflow)?;
        area = area.max(round_up(reach, STACK_ALIGNMENT_BYTES)?);
    }
    Ok(area)
}

fn resolve_access(
    allocation: &Allocation,
    callee: &CalleeSavePlan,
    access: &StackAccess,
    frame_size: u32,
) -> Result<StackAddress, FrameError> {
    match *access {
        StackAccess::Spill {
            tmp,
            displacement,
            width,
            extended,
            zero_def,
        } => {
            let slot = find_spill(allocation, tmp).ok_or(FrameError::Missing)?;
            if zero_def && slot.byte_size > width {
                return Err(FrameError::PartialZeroDef {
                    tmp,
                    slot_size: slot.byte_size,
                    width,
                });
            }
            let start = slot
                .offset_from_fp
                .checked_add(i64::from(displacement))
                .ok_or(FrameError::Overflow)?;
            fits(start, width, slot.offset_from_fp, slot.byte_size)?;
            resolve_address(start, frame_size, extended)
        }
        StackAccess::Locked {
            bank,
            index,
            displacement,
            width,
            extended,
        } => {
            let slot = find_locked(allocation, bank, index)?;
            let start = slot
                .offset_from_fp
                .checked_add(i64::from(displacement))
                .ok_or(FrameError::Overflow)?;
            fits(start, width, slot.offset_from_fp, slot.byte_size)?;
            resolve_address(start, frame_size, extended)
        }
        StackAccess::Callee {
            register,
            displacement,
            width,
            extended,
        } => {
            let save = callee
                .saves
                .iter()
                .find(|save| save.register == register)
                .ok_or(FrameError::Missing)?;
            let start = save
                .offset_from_fp
                .checked_add(i64::from(displacement))
                .ok_or(FrameError::Overflow)?;
            fits(start, width, save.offset_from_fp, save.byte_size)?;
            resolve_address(start, frame_size, extended)
        }
        StackAccess::CallArg {
            offset, extended, ..
        } => {
            let start = i64::from(offset)
                .checked_sub(i64::from(frame_size))
                .ok_or(FrameError::Overflow)?;
            resolve_address(start, frame_size, extended)
        }
    }
}

fn find_spill(allocation: &Allocation, tmp: Tmp) -> Option<&SpillSlot> {
    match tmp.bank {
        Bank::Gp => allocation.gp.frame.slots.get(&tmp),
        Bank::Fp => allocation.fp.frame.slots.get(&tmp),
    }
}

fn find_locked(allocation: &Allocation, bank: Bank, index: u32) -> Result<&PinnedSlot, FrameError> {
    let locked = match bank {
        Bank::Gp => &allocation.gp.frame.locked,
        Bank::Fp => &allocation.fp.frame.locked,
    };
    let index = usize::try_from(index).map_err(|_| FrameError::Overflow)?;
    locked.get(index).ok_or(FrameError::Missing)
}

fn fits(start: i64, width: u32, slot_offset: i64, slot_size: u32) -> Result<(), FrameError> {
    let end = start
        .checked_add(i64::from(width))
        .ok_or(FrameError::Overflow)?;
    let slot_end = slot_offset
        .checked_add(i64::from(slot_size))
        .ok_or(FrameError::Overflow)?;
    if start < slot_offset || end > slot_end {
        return Err(FrameError::OutOfSlot);
    }
    Ok(())
}

fn resolve_address(
    offset_from_fp: i64,
    frame_size: u32,
    extended: bool,
) -> Result<StackAddress, FrameError> {
    let offset_from_sp = offset_from_fp
        .checked_add(i64::from(frame_size))
        .ok_or(FrameError::Overflow)?;
    Ok(StackAddress {
        base: if extended {
            AddressBase::ExtendedFramePointer
        } else {
            AddressBase::FramePointer
        },
        offset_from_fp: i32::try_from(offset_from_fp).map_err(|_| FrameError::Overflow)?,
        offset_from_sp: i32::try_from(offset_from_sp).map_err(|_| FrameError::Overflow)?,
    })
}

fn access_width(access: &StackAccess) -> u32 {
    match *access {
        StackAccess::Spill { width, .. }
        | StackAccess::Locked { width, .. }
        | StackAccess::Callee { width, .. }
        | StackAccess::CallArg { width, .. } => width,
    }
}

fn access_zero_def(access: &StackAccess) -> bool {
    matches!(access, StackAccess::Spill { zero_def: true, .. })
}

fn check_width(width: u32) -> Result<(), FrameError> {
    if matches!(width, 1 | 2 | 4 | 8 | 16) {
        Ok(())
    } else {
        Err(FrameError::Width { width })
    }
}

fn round_up(value: u32, alignment: u32) -> Result<u32, FrameError> {
    let alignment = u64::from(alignment);
    let rounded = u64::from(value)
        .checked_add(alignment - 1)
        .ok_or(FrameError::Overflow)?
        & !(alignment - 1);
    u32::try_from(rounded).map_err(|_| FrameError::Overflow)
}

fn overlaps(left: i64, left_size: u32, right: i64, right_size: u32) -> Result<bool, FrameError> {
    if left_size == 0 || right_size == 0 {
        return Ok(false);
    }
    let left_end = left
        .checked_add(i64::from(left_size))
        .ok_or(FrameError::Overflow)?;
    let right_end = right
        .checked_add(i64::from(right_size))
        .ok_or(FrameError::Overflow)?;
    Ok(left_end > right && right_end > left)
}
