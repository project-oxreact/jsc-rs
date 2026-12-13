// Adapted from WebKit Source/JavaScriptCore/b3/air/AirStackAllocation.cpp
// (first-fit offsets below the frame pointer; locked slots before other
// slots), AirAllocateStackByGraphColoring.cpp (the callee-save area is a
// locked slot placed before spill coloring), AirStackSlot.h and
// AirStackSlotKind.h (a locked region and size-derived alignment),
// AirAllocateRegistersByGreedy.cpp (spill-slot width), and
// Source/JavaScriptCore/runtime/StackAlignment.h (16-byte frame alignment).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Spill-slot assignment and stack-frame layout for one colored bank.
//!
//! Locked slots are placed first, closest to the frame pointer when nothing
//! else occupies that space. Each spilled temporary then gets one slot. The
//! slot's low address is the least negative offset that stays clear of pinned
//! slots, locked slots, and spilled temporaries whose live ranges overlap.
//! A locked slot is live for the whole procedure, so no spill shares its
//! addresses. Ranges that do not overlap may occupy the same addresses. The
//! frame is then rounded up to the stack alignment. Nothing is rewritten and
//! no code is emitted.

use super::{
    Bank, Code, Coloring, InterferenceError, Options, Storage, Temperature, Tmp, build_interference,
};
use std::collections::BTreeMap;

/// Bytes of stack alignment. `stackAlignmentBytes()` in Air.
pub const STACK_ALIGNMENT_BYTES: u32 = 16;

/// Two pointer words, the 64-bit `CallerFrameAndPC` Air adds when rounding a
/// frame. This is the value in the pinned sources, not a measurement of this
/// process.
pub const CALLER_FRAME_AND_PC_BYTES: u32 = 16;

/// Bytes subtracted so the frame pointer stays aligned after the caller
/// header. Zero when that header is already a multiple of the alignment.
pub const STACK_ADJUSTMENT_FOR_ALIGNMENT: u32 =
    stack_adjustment(CALLER_FRAME_AND_PC_BYTES, STACK_ALIGNMENT_BYTES);

/// Pinned regions accepted beside one bank's spill slots.
pub const MAX_PINNED_SLOTS: usize = 64;

const fn stack_adjustment(header: u32, alignment: u32) -> u32 {
    let excess = header % alignment;
    if excess == 0 { 0 } else { alignment - excess }
}

/// Byte size and alignment of one spill slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpillSpec {
    pub byte_size: u32,
    pub alignment: u32,
}

/// A region that already has an offset. Spill slots may not overlap it.
/// `offset_from_fp` is negative: the slot occupies
/// `[offset_from_fp, offset_from_fp + byte_size)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinnedSlot {
    pub byte_size: u32,
    pub alignment: u32,
    pub offset_from_fp: i64,
}

/// A locked stack slot that does not have an offset yet.
///
/// Air treats offset zero as unassigned. The allocator first-fits these
/// before spill slots. The last entry is placed first, matching the
/// escaped-slot worklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockedSlot {
    pub byte_size: u32,
    pub alignment: u32,
}

/// Sizes for the spills in one [`super::Coloring`], plus regions already
/// placed on the frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpillOptions {
    pub specs: BTreeMap<Tmp, SpillSpec>,
    pub pinned: Vec<PinnedSlot>,
    /// Unassigned locked regions. Placed before any spill of this bank.
    pub locked: Vec<LockedSlot>,
    pub minimum_temperature: Temperature,
    pub storage: Storage,
}

impl Default for SpillOptions {
    fn default() -> Self {
        Self {
            specs: BTreeMap::new(),
            pinned: Vec::new(),
            locked: Vec::new(),
            minimum_temperature: Temperature::Cold,
            storage: Storage::Auto,
        }
    }
}

/// Why spill slots could not be assigned. A spill itself is not an error;
/// an impossible size or alignment is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpillError {
    Interference(InterferenceError),
    SpillLimit {
        count: usize,
    },
    SpillBank {
        tmp: Tmp,
    },
    SpillIndex {
        tmp: Tmp,
    },
    SpecLimit {
        count: usize,
    },
    MissingSpec {
        tmp: Tmp,
    },
    UnexpectedSpec {
        tmp: Tmp,
    },
    SpecBank {
        tmp: Tmp,
    },
    SpecIndex {
        tmp: Tmp,
    },
    EmptySize {
        tmp: Tmp,
    },
    Alignment {
        tmp: Tmp,
        alignment: u32,
    },
    Extent {
        tmp: Tmp,
    },
    PinnedLimit {
        count: usize,
    },
    PinnedSize {
        index: usize,
    },
    PinnedAlignment {
        index: usize,
        alignment: u32,
    },
    PinnedOffset {
        index: usize,
    },
    PinnedExtent {
        index: usize,
    },
    LockedLimit {
        count: usize,
    },
    LockedSize {
        index: usize,
    },
    LockedAlignment {
        index: usize,
        alignment: u32,
    },
    LockedExtent {
        index: usize,
    },
    FrameLimit {
        extent: u64,
    },
    /// `spill_slot_size` was given a width Air does not spill.
    Width {
        bytes: u32,
    },
}

impl std::fmt::Display for SpillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Interference(error) => write!(f, "{error}"),
            Self::SpillLimit { count } => write!(
                f,
                "{count} spilled temporaries exceeds the limit of {}",
                super::MAX_GRAPH_VERTICES
            ),
            Self::SpillBank { tmp } => {
                write!(f, "spilled {tmp} is not in the colored bank")
            }
            Self::SpillIndex { tmp } => {
                write!(f, "spilled {tmp} exceeds the temporary index limit")
            }
            Self::SpecLimit { count } => write!(
                f,
                "{count} spill specs exceeds the limit of {}",
                super::MAX_GRAPH_VERTICES
            ),
            Self::MissingSpec { tmp } => write!(f, "spilled {tmp} has no size"),
            Self::UnexpectedSpec { tmp } => {
                write!(f, "{tmp} is not a spill of this bank")
            }
            Self::SpecBank { tmp } => write!(f, "spill spec {tmp} is not in the colored bank"),
            Self::SpecIndex { tmp } => {
                write!(f, "spill spec {tmp} exceeds the temporary index limit")
            }
            Self::EmptySize { tmp } => write!(f, "spill slot for {tmp} has size 0"),
            Self::Alignment { tmp, alignment } => write!(
                f,
                "spill slot for {tmp} has alignment {alignment}, which is not a power of two"
            ),
            Self::Extent { tmp } => {
                write!(
                    f,
                    "spill slot for {tmp} does not fit below the frame pointer"
                )
            }
            Self::PinnedLimit { count } => {
                write!(
                    f,
                    "{count} pinned slots exceeds the limit of {MAX_PINNED_SLOTS}"
                )
            }
            Self::PinnedSize { index } => write!(f, "pinned slot {index} has size 0"),
            Self::PinnedAlignment { index, alignment } => write!(
                f,
                "pinned slot {index} has alignment {alignment}, which is not a power of two"
            ),
            Self::PinnedOffset { index } => {
                write!(
                    f,
                    "pinned slot {index} is not strictly below the frame pointer"
                )
            }
            Self::PinnedExtent { index } => {
                write!(
                    f,
                    "pinned slot {index} extends past the frame pointer or overflows"
                )
            }
            Self::LockedLimit { count } => {
                write!(
                    f,
                    "{count} locked slots exceeds the limit of {MAX_PINNED_SLOTS}"
                )
            }
            Self::LockedSize { index } => write!(f, "locked slot {index} has size 0"),
            Self::LockedAlignment { index, alignment } => write!(
                f,
                "locked slot {index} has alignment {alignment}, which is not a power of two"
            ),
            Self::LockedExtent { index } => {
                write!(
                    f,
                    "locked slot {index} does not fit below the frame pointer"
                )
            }
            Self::FrameLimit { extent } => {
                write!(f, "stack frame of {extent} bytes does not fit in 32 bits")
            }
            Self::Width { bytes } => {
                write!(f, "spill width {bytes} is outside 1..=16 bytes")
            }
        }
    }
}

impl std::error::Error for SpillError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Interference(error) => Some(error),
            _ => None,
        }
    }
}

/// One assigned spill slot. The range is
/// `[offset_from_fp, offset_from_fp + byte_size)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpillSlot {
    pub byte_size: u32,
    pub alignment: u32,
    pub offset_from_fp: i64,
}

/// Frame for one bank. `frame_size` includes stack alignment and the caller
/// header adjustment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub bank: Bank,
    pub slots: BTreeMap<Tmp, SpillSlot>,
    pub pinned: Vec<PinnedSlot>,
    /// Locked slots in input order, after first-fit. Each range is
    /// `[offset_from_fp, offset_from_fp + byte_size)`.
    pub locked: Vec<PinnedSlot>,
    pub frame_size: u32,
}

impl Frame {
    pub fn slot(&self, tmp: Tmp) -> Option<&SpillSlot> {
        self.slots.get(&tmp)
    }
}

/// Air `StackSlot::alignment`: 1, 2, 4, or 8 bytes, and 16 bytes above that.
#[must_use]
pub const fn alignment_for_size(byte_size: u32) -> u32 {
    if byte_size <= 1 {
        1
    } else if byte_size <= 2 {
        2
    } else if byte_size <= 4 {
        4
    } else if byte_size <= 8 {
        8
    } else {
        16
    }
}

/// Air's minimum spill slot for a value of `width_bytes`. Widths of 1..=4
/// bytes use a 4-byte slot, 5..=8 an 8-byte slot, and 9..=16 a 16-byte slot.
#[must_use = "spill width errors are returned, not logged"]
pub fn spill_slot_size(width_bytes: u32) -> Result<SpillSpec, SpillError> {
    let byte_size = if width_bytes == 0 || width_bytes > 16 {
        return Err(SpillError::Width { bytes: width_bytes });
    } else if width_bytes <= 4 {
        4
    } else if width_bytes <= 8 {
        8
    } else {
        16
    };
    Ok(SpillSpec {
        byte_size,
        alignment: byte_size,
    })
}

/// Assign spill slots for `coloring.bank` and report the aligned frame.
///
/// Locked slots are first-fit before any spill, against pinned regions only.
/// The last locked slot is placed first. Spills are then placed in
/// temporary-index order. A coalescable move's source and destination do not
/// overlap, so they may share an address. Pinned regions and locked slots are
/// obstacles for every spill. There is no dead-store elimination and no
/// instruction rewrite.
///
/// ```
/// use jsc_rs::air::{
///     Block, Code, ColorOptions, Inst, Mention, Role, SpillOptions, SpillSpec, Tmp, assign_spills,
///     color,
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
/// specs.insert(tmp, SpillSpec { byte_size: 8, alignment: 8 });
/// let frame = assign_spills(
///     &code,
///     &colored,
///     &SpillOptions {
///         specs,
///         ..SpillOptions::default()
///     },
/// )?;
/// assert_eq!(frame.slot(tmp).unwrap().offset_from_fp, -8);
/// assert_eq!(frame.frame_size, 16);
/// # Ok::<(), jsc_rs::air::SpillError>(())
/// ```
#[must_use = "spill assignment errors are returned, not logged"]
pub fn assign_spills(
    code: &Code,
    coloring: &Coloring,
    options: &SpillOptions,
) -> Result<Frame, SpillError> {
    assign_spills_avoiding(code, coloring, options, &[])
}

/// Assign spills, also staying clear of `avoid`.
///
/// `avoid` holds locked slots already placed for another bank. They are
/// obstacles and they contribute to the frame, but they are not stored on
/// this frame. The caller keeps the originals.
pub(super) fn assign_spills_avoiding(
    code: &Code,
    coloring: &Coloring,
    options: &SpillOptions,
    avoid: &[PinnedSlot],
) -> Result<Frame, SpillError> {
    validate(coloring, options)?;
    let locked = place_locked(&options.pinned, &options.locked)?;
    let mut slots = BTreeMap::new();
    if !coloring.spills.is_empty() {
        let interference = build_interference(
            code,
            Options {
                bank: Some(coloring.bank),
                minimum_temperature: options.minimum_temperature,
                storage: options.storage,
            },
        )
        .map_err(SpillError::Interference)?;
        let graph = match coloring.bank {
            Bank::Gp => &interference.gp,
            Bank::Fp => &interference.fp,
        };
        let mut placed: Vec<(Tmp, SpillSlot)> = Vec::new();
        for &tmp in &coloring.spills {
            let Some(spec) = options.specs.get(&tmp).copied() else {
                return Err(SpillError::MissingSpec { tmp });
            };
            let mut neighbors = Vec::new();
            for pin in &options.pinned {
                neighbors.push((pin.offset_from_fp, pin.byte_size));
            }
            for slot in &locked {
                neighbors.push((slot.offset_from_fp, slot.byte_size));
            }
            for slot in avoid {
                neighbors.push((slot.offset_from_fp, slot.byte_size));
            }
            for &(other, slot) in &placed {
                if graph.contains(tmp, other) {
                    neighbors.push((slot.offset_from_fp, slot.byte_size));
                }
            }
            // Closer to the frame pointer first. Visiting a lower slot first
            // can hide an overlap with a slot above it.
            neighbors.sort_by(|left, right| right.0.cmp(&left.0).then(right.1.cmp(&left.1)));
            let offset_from_fp = first_fit(tmp, spec, &neighbors)?;
            let slot = SpillSlot {
                byte_size: spec.byte_size,
                alignment: spec.alignment,
                offset_from_fp,
            };
            placed.push((tmp, slot));
            slots.insert(tmp, slot);
        }
    }
    let mut extent = 0u64;
    for (&tmp, slot) in &slots {
        let slot_extent = distance(slot.offset_from_fp).ok_or(SpillError::Extent { tmp })?;
        extent = extent.max(slot_extent);
    }
    for (index, pin) in options.pinned.iter().enumerate() {
        let pin_extent = distance(pin.offset_from_fp).ok_or(SpillError::PinnedExtent { index })?;
        extent = extent.max(pin_extent);
    }
    for (index, slot) in locked.iter().enumerate() {
        let slot_extent =
            distance(slot.offset_from_fp).ok_or(SpillError::LockedExtent { index })?;
        extent = extent.max(slot_extent);
    }
    for (index, slot) in avoid.iter().enumerate() {
        let slot_extent =
            distance(slot.offset_from_fp).ok_or(SpillError::PinnedExtent { index })?;
        extent = extent.max(slot_extent);
    }
    Ok(Frame {
        bank: coloring.bank,
        slots,
        pinned: options.pinned.clone(),
        locked,
        frame_size: frame_size(extent)?,
    })
}

/// `allocateAndGetEscapedStackSlotsWithoutChangingFrameSize`: pins that
/// already have offsets are obstacles. Unassigned locked slots are taken
/// from the end of the list, first-fit, and inserted back in offset order.
fn place_locked(
    pinned: &[PinnedSlot],
    locked: &[LockedSlot],
) -> Result<Vec<PinnedSlot>, SpillError> {
    if locked.len() > MAX_PINNED_SLOTS {
        return Err(SpillError::LockedLimit {
            count: locked.len(),
        });
    }
    for (index, slot) in locked.iter().enumerate() {
        if slot.byte_size == 0 {
            return Err(SpillError::LockedSize { index });
        }
        if slot.alignment == 0 || !slot.alignment.is_power_of_two() {
            return Err(SpillError::LockedAlignment {
                index,
                alignment: slot.alignment,
            });
        }
    }
    let mut assigned = pinned.to_vec();
    assigned.sort_by(|left, right| {
        right
            .offset_from_fp
            .cmp(&left.offset_from_fp)
            .then(right.byte_size.cmp(&left.byte_size))
    });
    let mut placed = Vec::with_capacity(locked.len());
    placed.resize(
        locked.len(),
        PinnedSlot {
            byte_size: 1,
            alignment: 1,
            offset_from_fp: -1,
        },
    );
    for index in (0..locked.len()).rev() {
        let slot = locked[index];
        let neighbors: Vec<(i64, u32)> = assigned
            .iter()
            .map(|pin| (pin.offset_from_fp, pin.byte_size))
            .collect();
        let offset_from_fp = push_fit(slot.byte_size, slot.alignment, &neighbors)
            .ok_or(SpillError::LockedExtent { index })?;
        let stored = PinnedSlot {
            byte_size: slot.byte_size,
            alignment: slot.alignment,
            offset_from_fp,
        };
        let insert_at = assigned
            .iter()
            .position(|other| other.offset_from_fp < offset_from_fp)
            .unwrap_or(assigned.len());
        assigned.insert(insert_at, stored);
        placed[index] = stored;
    }
    Ok(placed)
}

fn validate(coloring: &Coloring, options: &SpillOptions) -> Result<(), SpillError> {
    if coloring.spills.len() > super::MAX_GRAPH_VERTICES {
        return Err(SpillError::SpillLimit {
            count: coloring.spills.len(),
        });
    }
    for &tmp in &coloring.spills {
        if tmp.bank != coloring.bank {
            return Err(SpillError::SpillBank { tmp });
        }
        if tmp.index > super::MAX_TMP_INDEX {
            return Err(SpillError::SpillIndex { tmp });
        }
    }
    if options.specs.len() > super::MAX_GRAPH_VERTICES {
        return Err(SpillError::SpecLimit {
            count: options.specs.len(),
        });
    }
    for (&tmp, spec) in &options.specs {
        if tmp.bank != coloring.bank {
            return Err(SpillError::SpecBank { tmp });
        }
        if tmp.index > super::MAX_TMP_INDEX {
            return Err(SpillError::SpecIndex { tmp });
        }
        check_size(tmp, spec.byte_size, spec.alignment)?;
        if !coloring.spills.contains(&tmp) {
            return Err(SpillError::UnexpectedSpec { tmp });
        }
    }
    for &tmp in &coloring.spills {
        if !options.specs.contains_key(&tmp) {
            return Err(SpillError::MissingSpec { tmp });
        }
    }
    if options.pinned.len() > MAX_PINNED_SLOTS {
        return Err(SpillError::PinnedLimit {
            count: options.pinned.len(),
        });
    }
    for (index, pin) in options.pinned.iter().enumerate() {
        if pin.byte_size == 0 {
            return Err(SpillError::PinnedSize { index });
        }
        if pin.alignment == 0 || !pin.alignment.is_power_of_two() {
            return Err(SpillError::PinnedAlignment {
                index,
                alignment: pin.alignment,
            });
        }
        if pin.offset_from_fp >= 0 {
            return Err(SpillError::PinnedOffset { index });
        }
        let end = pin
            .offset_from_fp
            .checked_add(i64::from(pin.byte_size))
            .ok_or(SpillError::PinnedExtent { index })?;
        if end > 0 {
            return Err(SpillError::PinnedExtent { index });
        }
        distance(pin.offset_from_fp).ok_or(SpillError::PinnedExtent { index })?;
    }
    Ok(())
}

fn check_size(tmp: Tmp, byte_size: u32, alignment: u32) -> Result<(), SpillError> {
    if byte_size == 0 {
        return Err(SpillError::EmptySize { tmp });
    }
    if alignment == 0 || !alignment.is_power_of_two() {
        return Err(SpillError::Alignment { tmp, alignment });
    }
    Ok(())
}

fn first_fit(tmp: Tmp, spec: SpillSpec, neighbors: &[(i64, u32)]) -> Result<i64, SpillError> {
    push_fit(spec.byte_size, spec.alignment, neighbors).ok_or(SpillError::Extent { tmp })
}

fn push_fit(byte_size: u32, alignment: u32, neighbors: &[(i64, u32)]) -> Option<i64> {
    let mut offset = align_offset(i64::from(byte_size).checked_neg()?, alignment)?;
    for &(other_offset, other_size) in neighbors {
        if ranges_overlap(offset, byte_size, other_offset, other_size)? {
            let pushed = other_offset.checked_sub(i64::from(byte_size))?;
            offset = align_offset(pushed, alignment)?;
        }
    }
    if offset >= 0 { None } else { Some(offset) }
}

/// `AirStackAllocation::assign` rounds the distance below the frame pointer
/// up to the alignment, then stores the negated distance.
fn align_offset(offset: i64, alignment: u32) -> Option<i64> {
    if offset >= 0 {
        return None;
    }
    let span = distance(offset)?;
    let rounded = round_up(span, alignment)?;
    let placed = i64::try_from(rounded).ok()?.checked_neg()?;
    if placed >= 0 { None } else { Some(placed) }
}

fn ranges_overlap(left: i64, left_size: u32, right: i64, right_size: u32) -> Option<bool> {
    let left_end = left.checked_add(i64::from(left_size))?;
    let right_end = right.checked_add(i64::from(right_size))?;
    if left == left_end || right == right_end {
        return Some(false);
    }
    Some(left_end > right && right_end > left)
}

fn distance(offset: i64) -> Option<u64> {
    u64::try_from(offset.checked_neg()?).ok()
}

fn round_up(value: u64, alignment: u32) -> Option<u64> {
    let alignment = u64::from(alignment);
    if alignment == 0 || !alignment.is_power_of_two() {
        return None;
    }
    let mask = alignment - 1;
    Some(value.checked_add(mask)? & !mask)
}

fn frame_size(extent: u64) -> Result<u32, SpillError> {
    let rounded =
        round_up(extent, STACK_ALIGNMENT_BYTES).ok_or(SpillError::FrameLimit { extent })?;
    let total = rounded
        .checked_add(u64::from(STACK_ADJUSTMENT_FOR_ALIGNMENT))
        .ok_or(SpillError::FrameLimit { extent })?;
    u32::try_from(total).map_err(|_| SpillError::FrameLimit { extent })
}
