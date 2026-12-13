// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{AssemblyHelpers.h,RegisterAtOffsetList.h}
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h
//   Source/JavaScriptCore/runtime/StackAlignment.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Checked macOS ARM64 frame layouts, prologues, epilogues and call boundaries.
//!
//! This ARM64-specific module builds the stack discipline used by the integer
//! and double lowerers. It validates frame size and alignment, saved callee-saved
//! registers, spill/outgoing areas and call boundaries before emitting any word.
//! Prologues and epilogues follow pinned `AssemblyHelpers::emitFunctionPrologue`
//! and `emitFunctionEpilogue` for ARM64:
//!
//! - non-leaf: `stp x29, x30, [sp, #-16]!`; `mov x29, sp`; `sub sp, sp, #frame`;
//!   save callee-saved registers; body; restore; `add sp, sp, #frame`;
//!   `mov sp, x29`; `ldp x29, x30, [sp], #16`.
//! - leaf: `sub sp, sp, #frame`; save callee-saved registers; body; restore;
//!   `add sp, sp, #frame`.
//!
//! Stack alignment is 16 bytes (`runtime/StackAlignment.h`). Saved GPRs must be
//! `x19..x28` and saved FPRs `d8..d15`; duplicates, caller-saved/argument
//! registers and `sp`/`zr` are rejected. Nothing here allocates executable
//! memory, publishes code or runs native code.

use std::collections::BTreeSet;
use std::fmt;

use super::double::{Fpr, fp_load_store_unsigned_word};
use super::integer::{Aapcs64, AbiRegClass};
use super::{
    AArch64Encoder, AddOp, DataSize, EncodeError, Gpr, MemOp, MemSize, add_sub_imm_word,
    load_store_unsigned_word,
};

/// Required stack alignment in bytes (`runtime/StackAlignment.h`).
pub const STACK_ALIGNMENT: u32 = 16;

/// Bytes reserved by the `fp`/`lr` pair in a non-leaf prologue.
pub const FP_LR_SAVE_BYTES: u32 = 16;

/// Largest single `add sp, sp, #imm` / `sub sp, sp, #imm` adjustment.
pub const MAX_STACK_ADJUST: u32 = 0xfff << 12;

/// Largest unsigned scaled offset addressable by a single `str`/`ldr`.
const MAX_UNSIGNED_OFFSET: u32 = 0xfff * 8;

/// Whether a frame contains calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameKind {
    /// No calls: no `fp`/`lr` save and no outgoing argument area.
    Leaf,
    /// Contains calls: saves `fp`/`lr` and may reserve outgoing arguments.
    NonLeaf,
}

/// A checked frame layout with byte offsets from the post-prologue `sp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameLayout {
    pub kind: FrameKind,
    pub saved_gprs: Vec<Gpr>,
    pub saved_fprs: Vec<Fpr>,
    pub outgoing_bytes: u32,
    pub spill_bytes: u32,
    /// Aligned body size subtracted from `sp`.
    pub frame_size: u32,
    pub outgoing_offset: u32,
    pub saved_gpr_offset: u32,
    pub saved_fpr_offset: u32,
    pub spill_offset: u32,
}

impl FrameLayout {
    /// Validate and lay out a frame.
    ///
    /// Areas are ordered `outgoing`, saved GPRs, saved FPRs, spills, then padded
    /// to 16 bytes. Leaf frames reject a non-zero outgoing area.
    pub fn new(
        kind: FrameKind,
        saved_gprs: &[Gpr],
        saved_fprs: &[Fpr],
        outgoing_bytes: u32,
        spill_bytes: u32,
    ) -> Result<Self, FrameError> {
        if !outgoing_bytes.is_multiple_of(STACK_ALIGNMENT) {
            return Err(FrameError::MisalignedOutgoing(outgoing_bytes));
        }
        if kind == FrameKind::Leaf && outgoing_bytes != 0 {
            return Err(FrameError::LeafWithOutgoing(outgoing_bytes));
        }
        if !spill_bytes.is_multiple_of(8) {
            return Err(FrameError::MisalignedSpill(spill_bytes));
        }

        let mut gpr_seen = BTreeSet::new();
        for &reg in saved_gprs {
            if !(19..=28).contains(&reg.code()) {
                return Err(FrameError::InvalidSavedGpr(reg));
            }
            if !gpr_seen.insert(reg.code()) {
                return Err(FrameError::DuplicateSavedGpr(reg.code()));
            }
        }
        let mut fpr_seen = BTreeSet::new();
        for &reg in saved_fprs {
            if !reg.is_callee_saved() {
                return Err(FrameError::InvalidSavedFpr(reg));
            }
            if !fpr_seen.insert(reg.code()) {
                return Err(FrameError::DuplicateSavedFpr(reg.code()));
            }
        }

        let outgoing_offset = 0u32;
        let saved_gpr_offset = outgoing_bytes;
        let saved_fpr_offset = saved_gpr_offset
            .checked_add(8u32.saturating_mul(saved_gprs.len() as u32))
            .ok_or(FrameError::Overflow)?;
        let spill_offset = saved_fpr_offset
            .checked_add(8u32.saturating_mul(saved_fprs.len() as u32))
            .ok_or(FrameError::Overflow)?;
        let raw = spill_offset
            .checked_add(spill_bytes)
            .ok_or(FrameError::Overflow)?;
        if raw > MAX_STACK_ADJUST {
            return Err(FrameError::FrameTooLarge(raw));
        }
        let frame_size = raw
            .checked_add(STACK_ALIGNMENT - 1)
            .map(|value| value & !(STACK_ALIGNMENT - 1))
            .ok_or(FrameError::Overflow)?;
        if frame_size > MAX_STACK_ADJUST {
            return Err(FrameError::FrameTooLarge(frame_size));
        }

        // Single str/ldr use a 12-bit scaled offset; saved areas must fit it.
        if saved_fpr_offset.saturating_add(8u32.saturating_mul(saved_fprs.len() as u32))
            > MAX_UNSIGNED_OFFSET
        {
            return Err(FrameError::FrameTooLarge(frame_size));
        }

        Ok(Self {
            kind,
            saved_gprs: saved_gprs.to_vec(),
            saved_fprs: saved_fprs.to_vec(),
            outgoing_bytes,
            spill_bytes,
            frame_size,
            outgoing_offset,
            saved_gpr_offset,
            saved_fpr_offset,
            spill_offset,
        })
    }

    /// Absolute offset from `sp` for a lowerer spill slot.
    #[must_use]
    pub fn spill_address(&self, slot_offset: u32) -> Option<u32> {
        if !slot_offset.is_multiple_of(8) || slot_offset.saturating_add(8) > self.spill_bytes {
            return None;
        }
        self.spill_offset.checked_add(slot_offset)
    }

    /// Bytes below the entry `sp` used by the whole frame.
    #[must_use]
    pub const fn total_stack_bytes(&self) -> u32 {
        match self.kind {
            FrameKind::Leaf => self.frame_size,
            FrameKind::NonLeaf => self.frame_size.saturating_add(FP_LR_SAVE_BYTES),
        }
    }

    /// Whether the post-prologue `sp` is 16-byte aligned.
    #[must_use]
    pub const fn is_aligned(&self) -> bool {
        self.frame_size.is_multiple_of(STACK_ALIGNMENT)
    }
}

/// Errors from frame layout and emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    MisalignedOutgoing(u32),
    MisalignedSpill(u32),
    LeafWithOutgoing(u32),
    InvalidSavedGpr(Gpr),
    InvalidSavedFpr(Fpr),
    DuplicateSavedGpr(u8),
    DuplicateSavedFpr(u8),
    FrameTooLarge(u32),
    Overflow,
    CallInLeaf,
    OutgoingMismatch { expected: u32, actual: u32 },
    InvalidArgumentRegister(Gpr),
    DuplicateArgument(Gpr),
    UnsavedCalleeSavedGpr(Gpr),
    UnsavedCalleeSavedFpr(Fpr),
    Encode(EncodeError),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MisalignedOutgoing(bytes) => {
                write!(f, "outgoing argument area {bytes} is not 16-byte aligned")
            }
            Self::MisalignedSpill(bytes) => {
                write!(f, "spill area {bytes} is not 8-byte aligned")
            }
            Self::LeafWithOutgoing(bytes) => {
                write!(f, "leaf frame may not reserve {bytes} outgoing bytes")
            }
            Self::InvalidSavedGpr(reg) => {
                write!(f, "saved GPR {reg} is not callee-saved x19..x28")
            }
            Self::InvalidSavedFpr(reg) => {
                write!(f, "saved FPR {reg} is not callee-saved d8..d15")
            }
            Self::DuplicateSavedGpr(code) => write!(f, "saved GPR x{code} appears twice"),
            Self::DuplicateSavedFpr(code) => write!(f, "saved FPR d{code} appears twice"),
            Self::FrameTooLarge(bytes) => write!(f, "frame of {bytes} bytes is too large"),
            Self::Overflow => write!(f, "frame size arithmetic overflowed"),
            Self::CallInLeaf => write!(f, "a leaf frame cannot contain a call boundary"),
            Self::OutgoingMismatch { expected, actual } => write!(
                f,
                "call boundary reserves {actual} outgoing bytes, layout reserves {expected}"
            ),
            Self::InvalidArgumentRegister(reg) => {
                write!(f, "argument register {reg} is not x0..x7")
            }
            Self::DuplicateArgument(reg) => write!(f, "argument register {reg} appears twice"),
            Self::UnsavedCalleeSavedGpr(reg) => {
                write!(f, "callee-saved {reg} is used but not saved")
            }
            Self::UnsavedCalleeSavedFpr(reg) => {
                write!(f, "callee-saved {reg} is used but not saved")
            }
            Self::Encode(error) => write!(f, "AArch64 frame encode error: {error}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<EncodeError> for FrameError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

fn pair_imm7(offset: i64) -> Result<u32, EncodeError> {
    if !offset.is_multiple_of(8) {
        return Err(EncodeError::MemOffsetMisaligned { offset, size: 8 });
    }
    let imm7 = offset / 8;
    if !(-64..=63).contains(&imm7) {
        return Err(EncodeError::MemOffsetOutOfRange(offset));
    }
    Ok((imm7 as u32) & 0x7f)
}

fn pair_word(
    size: u32,
    vector: bool,
    op: MemOp,
    base: u32,
    offset: i64,
    rn: Gpr,
    [rt, rt2]: [u32; 2],
) -> Result<u32, EncodeError> {
    let imm7 = pair_imm7(offset)?;
    let vector_bit = if vector { 1u32 << 26 } else { 0 };
    Ok(base
        | (size << 30)
        | vector_bit
        | (op.bits() << 22)
        | (imm7 << 15)
        | (rt2 << 10)
        | (u32::from(rn.code()) << 5)
        | rt)
}

/// `stp rt, rt2, [sp, #-16]!` style pre-index pair (`size = 64`).
pub fn stp_gpr_pre_word(rt: Gpr, rt2: Gpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        2,
        false,
        MemOp::Store,
        0x2980_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// `ldp rt, rt2, [sp], #16` style post-index pair (`size = 64`).
pub fn ldp_gpr_post_word(rt: Gpr, rt2: Gpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        2,
        false,
        MemOp::Load,
        0x2880_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// `stp rt, rt2, [rn, #offset]` (`size = 64`).
pub fn stp_gpr_offset_word(rt: Gpr, rt2: Gpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        2,
        false,
        MemOp::Store,
        0x2900_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// `ldp rt, rt2, [rn, #offset]` (`size = 64`).
pub fn ldp_gpr_offset_word(rt: Gpr, rt2: Gpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        2,
        false,
        MemOp::Load,
        0x2900_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// `stp dt, dt2, [rn, #offset]` (`size = 64`, `V = 1`).
pub fn stp_fpr_offset_word(rt: Fpr, rt2: Fpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        1,
        true,
        MemOp::Store,
        0x2900_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// `ldp dt, dt2, [rn, #offset]` (`size = 64`, `V = 1`).
pub fn ldp_fpr_offset_word(rt: Fpr, rt2: Fpr, rn: Gpr, offset: i64) -> Result<u32, EncodeError> {
    pair_word(
        1,
        true,
        MemOp::Load,
        0x2900_0000,
        offset,
        rn,
        [u32::from(rt.code()), u32::from(rt2.code())],
    )
}

/// Emit `sub sp, sp, #amount` or `add sp, sp, #amount`.
pub fn emit_stack_adjust(
    enc: &mut AArch64Encoder,
    amount: u32,
    add: bool,
) -> Result<u32, FrameError> {
    if amount == 0 {
        return Ok(0);
    }
    let (imm12, shift) = if amount <= 0xfff {
        (amount, 0)
    } else if amount.is_multiple_of(0x1000) && amount >> 12 <= 0xfff {
        (amount >> 12, 12)
    } else {
        return Err(FrameError::FrameTooLarge(amount));
    };
    let op = if add { AddOp::Add } else { AddOp::Sub };
    let word = add_sub_imm_word(DataSize::X, op, Gpr::SP, Gpr::SP, imm12, shift)?;
    enc.emit_instruction_word(word);
    Ok(1)
}

fn save_gprs(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    save: bool,
) -> Result<u32, FrameError> {
    let mut words = 0;
    let mut index = 0usize;
    while index < layout.saved_gprs.len() {
        let offset = i64::from(layout.saved_gpr_offset) + (index as i64) * 8;
        if index + 1 < layout.saved_gprs.len() && (0..=504).contains(&offset) {
            let word = if save {
                stp_gpr_offset_word(
                    layout.saved_gprs[index],
                    layout.saved_gprs[index + 1],
                    Gpr::SP,
                    offset,
                )?
            } else {
                ldp_gpr_offset_word(
                    layout.saved_gprs[index],
                    layout.saved_gprs[index + 1],
                    Gpr::SP,
                    offset,
                )?
            };
            enc.emit_instruction_word(word);
            index += 2;
        } else {
            let op = if save { MemOp::Store } else { MemOp::Load };
            let word = load_store_unsigned_word(
                MemSize::X,
                op,
                layout.saved_gprs[index],
                Gpr::SP,
                offset,
            )?;
            enc.emit_instruction_word(word);
            index += 1;
        }
        words += 1;
    }
    Ok(words)
}

fn save_fprs(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    save: bool,
) -> Result<u32, FrameError> {
    let mut words = 0;
    let mut index = 0usize;
    while index < layout.saved_fprs.len() {
        let offset = i64::from(layout.saved_fpr_offset) + (index as i64) * 8;
        if index + 1 < layout.saved_fprs.len() && (0..=504).contains(&offset) {
            let word = if save {
                stp_fpr_offset_word(
                    layout.saved_fprs[index],
                    layout.saved_fprs[index + 1],
                    Gpr::SP,
                    offset,
                )?
            } else {
                ldp_fpr_offset_word(
                    layout.saved_fprs[index],
                    layout.saved_fprs[index + 1],
                    Gpr::SP,
                    offset,
                )?
            };
            enc.emit_instruction_word(word);
            index += 2;
        } else {
            let op = if save { MemOp::Store } else { MemOp::Load };
            let word = fp_load_store_unsigned_word(op, layout.saved_fprs[index], Gpr::SP, offset)?;
            enc.emit_instruction_word(word);
            index += 1;
        }
        words += 1;
    }
    Ok(words)
}

/// Emit the prologue for `layout` and return the number of words emitted.
pub fn emit_prologue(enc: &mut AArch64Encoder, layout: &FrameLayout) -> Result<u32, FrameError> {
    let mut words = 0;
    if layout.kind == FrameKind::NonLeaf {
        enc.emit_instruction_word(stp_gpr_pre_word(
            Gpr::FP,
            Gpr::LR,
            Gpr::SP,
            -i64::from(FP_LR_SAVE_BYTES),
        )?);
        enc.mov_reg(DataSize::X, Gpr::FP, Gpr::SP);
        words += 2;
    }
    words += emit_stack_adjust(enc, layout.frame_size, false)?;
    words += save_gprs(enc, layout, true)?;
    words += save_fprs(enc, layout, true)?;
    Ok(words)
}

/// Emit the epilogue body (restore and unwind) without a trailing `ret`.
pub fn emit_epilogue(enc: &mut AArch64Encoder, layout: &FrameLayout) -> Result<u32, FrameError> {
    let mut words = 0;
    words += save_fprs(enc, layout, false)?;
    words += save_gprs(enc, layout, false)?;
    words += emit_stack_adjust(enc, layout.frame_size, true)?;
    if layout.kind == FrameKind::NonLeaf {
        enc.mov_reg(DataSize::X, Gpr::SP, Gpr::FP);
        enc.emit_instruction_word(ldp_gpr_post_word(
            Gpr::FP,
            Gpr::LR,
            Gpr::SP,
            i64::from(FP_LR_SAVE_BYTES),
        )?);
        words += 2;
    }
    Ok(words)
}

/// Emit `ret`.
pub fn emit_return(enc: &mut AArch64Encoder) -> u32 {
    enc.ret(Gpr::LR);
    1
}

/// Registers used across a call edge, for boundary validation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallBoundary {
    /// Argument registers `x0..x7` holding outgoing arguments.
    pub argument_regs: Vec<Gpr>,
    /// Callee-saved GPRs live across the call.
    pub callee_saved_gprs_used: Vec<Gpr>,
    /// Callee-saved FPRs live across the call.
    pub callee_saved_fprs_used: Vec<Fpr>,
    /// Bytes reserved for stack arguments (must match the layout).
    pub outgoing_bytes: u32,
}

/// Validate that a call boundary is consistent with `layout`.
pub fn validate_call_boundary(
    layout: &FrameLayout,
    boundary: &CallBoundary,
) -> Result<(), FrameError> {
    if layout.kind == FrameKind::Leaf {
        return Err(FrameError::CallInLeaf);
    }
    if boundary.outgoing_bytes != layout.outgoing_bytes {
        return Err(FrameError::OutgoingMismatch {
            expected: layout.outgoing_bytes,
            actual: boundary.outgoing_bytes,
        });
    }
    if !boundary.outgoing_bytes.is_multiple_of(STACK_ALIGNMENT) || !layout.is_aligned() {
        return Err(FrameError::MisalignedOutgoing(boundary.outgoing_bytes));
    }

    let mut arguments = BTreeSet::new();
    if boundary.argument_regs.len() > usize::from(Aapcs64::ARGUMENT_COUNT) {
        return Err(FrameError::InvalidArgumentRegister(Gpr::X8));
    }
    for &reg in &boundary.argument_regs {
        if Aapcs64::class(reg) != AbiRegClass::Argument {
            return Err(FrameError::InvalidArgumentRegister(reg));
        }
        if !arguments.insert(reg.code()) {
            return Err(FrameError::DuplicateArgument(reg));
        }
    }

    for &reg in &boundary.callee_saved_gprs_used {
        if !layout
            .saved_gprs
            .iter()
            .any(|saved| saved.code() == reg.code())
        {
            return Err(FrameError::UnsavedCalleeSavedGpr(reg));
        }
    }
    for &reg in &boundary.callee_saved_fprs_used {
        if !layout
            .saved_fprs
            .iter()
            .any(|saved| saved.code() == reg.code())
        {
            return Err(FrameError::UnsavedCalleeSavedFpr(reg));
        }
    }
    Ok(())
}
