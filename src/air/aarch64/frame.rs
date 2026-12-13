// SPDX-License-Identifier: BSD-3-Clause
//! AAPCS64 frame layout for one Air procedure.
//!
//! The prologue saves `fp`/`lr`, sets `fp`, and reserves one 16-byte aligned
//! local area. Callee-saved registers are stored in a small area at the
//! bottom of that local area, so every spill slot keeps its place above
//! them. The epilogue reloads the saves, releases the area, restores
//! `fp`/`lr` and returns. A spill offset is relative to `fp` (negative), as
//! [`super::super::Frame`] reports it; [`FramePlan::spill_offset`] turns it
//! into the positive `sp` displacement the encodings use.

use super::super::Bank;
use super::encoding::{
    RET, add_imm, add_sp_from, ldp, ldp_double, ldp_fp_lr_postindex, ldr_double, ldr_gpr, mov_imm,
    mov_sp_from, stp, stp_double, stp_fp_lr_preindex, str_double, str_gpr, sub_imm, sub_sp_from,
};
use super::registers::{FP, SCRATCH0, SP, is_callee_saved_fp, is_callee_saved_gpr};

/// Largest local area this planner accepts.
pub const MAX_FRAME_BYTES: u32 = 1 << 20;
/// Largest `sub`/`add sp, sp, #imm12` displacement that is a multiple of 16.
pub const MAX_IMMEDIATE_FRAME_BYTES: u32 = 0xff0;

/// Why a frame could not be laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The spill area is not a multiple of the 16-byte stack alignment.
    Alignment(u32),
    /// The local area exceeds [`MAX_FRAME_BYTES`].
    TooLarge(u32),
    /// A requested general save is not a callee-saved register.
    SaveRegister(u32),
    /// A requested vector save is not a callee-saved register.
    SaveFpRegister(u32),
    /// A callee-saved register was requested twice.
    DuplicateSave(u32),
    /// A spill offset does not fall inside the spill area.
    SpillOffset(i64),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Alignment(bytes) => write!(f, "frame size {bytes} is not 16-byte aligned"),
            Self::TooLarge(bytes) => write!(f, "frame size {bytes} exceeds the bound"),
            Self::SaveRegister(register) => {
                write!(f, "x{register} is not a callee-saved register")
            }
            Self::SaveFpRegister(register) => {
                write!(f, "d{register} is not a callee-saved register")
            }
            Self::DuplicateSave(register) => write!(f, "register {register} is saved twice"),
            Self::SpillOffset(offset) => write!(f, "spill offset {offset} is outside the frame"),
        }
    }
}

impl std::error::Error for FrameError {}

/// One callee-saved register and where the frame stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveSlot {
    pub bank: Bank,
    pub register: u32,
    pub offset_from_sp: i64,
}

/// Checked prologue, epilogue and addresses for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePlan {
    /// Total local area, including the callee-save area.
    pub frame_size: u32,
    /// The area the allocator asked for, below the saves.
    pub spill_area: u32,
    /// The aligned outgoing call-argument area at the bottom of the frame.
    pub call_area: u32,
    /// The aligned reserved parallel-move scratch area above the call area.
    pub scratch_area: u32,
    /// The aligned callee-save area above the scratch area.
    pub save_area: u32,
    pub saves: Vec<SaveSlot>,
    pub prologue: Vec<u32>,
    pub epilogue: Vec<u32>,
}

impl FramePlan {
    /// Translate a spill slot offset from `fp` into an `sp` displacement.
    pub fn spill_offset(&self, offset_from_fp: i64, byte_size: u32) -> Result<i64, FrameError> {
        if offset_from_fp > 0 {
            return Err(FrameError::SpillOffset(offset_from_fp));
        }
        let start = i64::from(self.frame_size) + offset_from_fp;
        let end = start + i64::from(byte_size);
        let floor =
            i64::from(self.call_area) + i64::from(self.scratch_area) + i64::from(self.save_area);
        if start < floor || end > i64::from(self.frame_size) {
            return Err(FrameError::SpillOffset(offset_from_fp));
        }
        Ok(start)
    }
}

fn round_up(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}

/// Lay out a frame with general-register callee saves only.
pub fn plan_frame(spill_area: u32, saves: &[u32]) -> Result<FramePlan, FrameError> {
    plan_frame_full(spill_area, saves, &[])
}

/// Lay out the frame for `spill_area` bytes of spills and the given saves.
///
/// Saves are emitted in the order given, two per `stp` within a bank. The
/// result is deterministic and never wraps: every size is checked.
pub fn plan_frame_full(
    spill_area: u32,
    gp_saves: &[u32],
    fp_saves: &[u32],
) -> Result<FramePlan, FrameError> {
    plan_frame_with_call_area(spill_area, gp_saves, fp_saves, 0)
}

/// Lay out the frame with an outgoing call-argument area below the saves.
pub fn plan_frame_with_call_area(
    spill_area: u32,
    gp_saves: &[u32],
    fp_saves: &[u32],
    call_area: u32,
) -> Result<FramePlan, FrameError> {
    plan_frame_with_areas(spill_area, gp_saves, fp_saves, call_area, 0)
}

/// Lay out the frame with outgoing call and parallel-move scratch areas.
pub fn plan_frame_with_areas(
    spill_area: u32,
    gp_saves: &[u32],
    fp_saves: &[u32],
    call_area: u32,
    scratch_area: u32,
) -> Result<FramePlan, FrameError> {
    if !spill_area.is_multiple_of(16)
        || !call_area.is_multiple_of(16)
        || !scratch_area.is_multiple_of(16)
    {
        return Err(FrameError::Alignment(
            spill_area.max(call_area).max(scratch_area),
        ));
    }
    let mut seen = Vec::with_capacity(gp_saves.len() + fp_saves.len());
    for &register in gp_saves {
        if !is_callee_saved_gpr(register) {
            return Err(FrameError::SaveRegister(register));
        }
        if seen.contains(&(Bank::Gp, register)) {
            return Err(FrameError::DuplicateSave(register));
        }
        seen.push((Bank::Gp, register));
    }
    for &register in fp_saves {
        if !is_callee_saved_fp(register) {
            return Err(FrameError::SaveFpRegister(register));
        }
        if seen.contains(&(Bank::Fp, register)) {
            return Err(FrameError::DuplicateSave(register));
        }
        seen.push((Bank::Fp, register));
    }
    let count = (gp_saves.len() + fp_saves.len()) as u32;
    let save_area = round_up(count * 8, 16);
    let frame_size = call_area
        .checked_add(scratch_area)
        .and_then(|size| size.checked_add(spill_area))
        .and_then(|size| size.checked_add(save_area))
        .ok_or(FrameError::TooLarge(u32::MAX))?;
    if frame_size > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(frame_size));
    }

    let mut prologue = Vec::with_capacity(8 + gp_saves.len() + fp_saves.len());
    prologue.push(stp_fp_lr_preindex().map_err(|_| FrameError::TooLarge(frame_size))?);
    prologue.push(mov_sp_from(FP as u8).map_err(|_| FrameError::TooLarge(frame_size))?);
    push_adjust(&mut prologue, frame_size, false)?;

    let mut slots = Vec::with_capacity(count as usize);
    let mut offset = i64::from(call_area) + i64::from(scratch_area);
    for (bank, saves) in [(Bank::Gp, gp_saves), (Bank::Fp, fp_saves)] {
        for pair in saves.chunks(2) {
            match bank {
                Bank::Gp if pair.len() == 2 => prologue.push(
                    stp(pair[0] as u8, pair[1] as u8, SP as u8, offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Gp => prologue.push(
                    str_gpr(pair[0] as u8, SP as u8, offset, 8)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Fp if pair.len() == 2 => prologue.push(
                    stp_double(pair[0] as u8, pair[1] as u8, SP as u8, offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Fp => prologue.push(
                    str_double(pair[0] as u8, SP as u8, offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
            }
            for (within, &register) in pair.iter().enumerate() {
                slots.push(SaveSlot {
                    bank,
                    register,
                    offset_from_sp: offset + (within as i64) * 8,
                });
            }
            offset += (pair.len() as i64) * 8;
        }
    }

    let mut epilogue = Vec::with_capacity(prologue.len());
    for (bank, saves) in [(Bank::Gp, gp_saves), (Bank::Fp, fp_saves)] {
        for pair in saves.chunks(2).rev() {
            let pair_offset = slots
                .iter()
                .find(|slot| slot.bank == bank && slot.register == pair[0])
                .map_or(0, |slot| slot.offset_from_sp);
            match bank {
                Bank::Gp if pair.len() == 2 => epilogue.push(
                    ldp(pair[0] as u8, pair[1] as u8, SP as u8, pair_offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Gp => epilogue.push(
                    ldr_gpr(pair[0] as u8, SP as u8, pair_offset, 8)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Fp if pair.len() == 2 => epilogue.push(
                    ldp_double(pair[0] as u8, pair[1] as u8, SP as u8, pair_offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
                Bank::Fp => epilogue.push(
                    ldr_double(pair[0] as u8, SP as u8, pair_offset)
                        .map_err(|_| FrameError::TooLarge(frame_size))?,
                ),
            }
        }
    }
    push_adjust(&mut epilogue, frame_size, true)?;
    epilogue.push(ldp_fp_lr_postindex().map_err(|_| FrameError::TooLarge(frame_size))?);
    epilogue.push(RET);

    Ok(FramePlan {
        frame_size,
        spill_area,
        call_area,
        scratch_area,
        save_area,
        saves: slots,
        prologue,
        epilogue,
    })
}

fn push_adjust(words: &mut Vec<u32>, frame_size: u32, add: bool) -> Result<(), FrameError> {
    if frame_size == 0 {
        return Ok(());
    }
    if frame_size <= MAX_IMMEDIATE_FRAME_BYTES {
        let word = if add {
            add_imm(SP as u8, SP as u8, i64::from(frame_size), 8)
        } else {
            sub_imm(SP as u8, SP as u8, i64::from(frame_size), 8)
        };
        words.push(word.map_err(|_| FrameError::TooLarge(frame_size))?);
    } else {
        let value = i64::from(frame_size);
        let materialized =
            mov_imm(SCRATCH0 as u8, value, 8).map_err(|_| FrameError::TooLarge(frame_size))?;
        words.extend(materialized);
        let word = if add {
            add_sp_from(SCRATCH0 as u8)
        } else {
            sub_sp_from(SCRATCH0 as u8)
        };
        words.push(word.map_err(|_| FrameError::TooLarge(frame_size))?);
    }
    Ok(())
}
