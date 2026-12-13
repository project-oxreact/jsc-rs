// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h} and
// jit/FPRInfo.h, with the scalar-double word helpers adapted from the macOS
// ARM64 Baseline backend. Complete upstream notices are retained in
// `src/wasm_arm64/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Pure AArch64 scalar-double words for the bounded Wasm conversion subset.
//!
//! This module only encodes instructions and frame slot accesses. It models
//! `d0..d7` as the allocatable caller-saved registers and `d30`/`d31` as
//! scratch, matching the bounded frame contract in [`super::frame`]. It never
//! allocates executable memory or runs code.

use super::encoder::{AArch64Encoder, DataSize, EncodeError, Gpr, MemOp, Shift};
use super::frame::{FrameLayout, SCRATCH0};

/// An AArch64 scalar floating-point register (`d0..d31`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fpr(u8);

impl Fpr {
    pub const D0: Self = Self(0);
    pub const D1: Self = Self(1);
    pub const D2: Self = Self(2);
    pub const D3: Self = Self(3);
    pub const D4: Self = Self(4);
    pub const D5: Self = Self(5);
    pub const D6: Self = Self(6);
    pub const D7: Self = Self(7);
    pub const D30: Self = Self(30);
    pub const D31: Self = Self(31);

    /// Construct a double register from `0..=31`.
    #[must_use]
    pub const fn new(code: u8) -> Option<Self> {
        if code < 32 { Some(Self(code)) } else { None }
    }

    /// The 5-bit register number used in an instruction word.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

const FP_DOUBLE: u32 = 1 << 22;

/// `fmov dD, dS`.
#[must_use]
pub fn fmov_reg_word(dst: Fpr, src: Fpr) -> u32 {
    0x1e20_4000 | FP_DOUBLE | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov dD, xS`.
#[must_use]
pub fn fmov_from_gpr_word(dst: Fpr, src: Gpr) -> u32 {
    0x9e20_0000 | FP_DOUBLE | (7 << 16) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov xD, dS`.
#[must_use]
pub fn fmov_to_gpr_word(dst: Gpr, src: Fpr) -> u32 {
    0x9e20_0000 | FP_DOUBLE | (6 << 16) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

fn fp1_word(opcode: u32, dst: Fpr, src: Fpr) -> u32 {
    0x1e20_4000 | FP_DOUBLE | (opcode << 15) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `frintz dD, dS` (round toward zero).
#[must_use]
pub fn frintz_word(dst: Fpr, src: Fpr) -> u32 {
    fp1_word(11, dst, src)
}

fn fp_int_conv_word(sf64: bool, opcode: u32, rn: u32, rd: u32) -> u32 {
    let sf = if sf64 { 1u32 << 31 } else { 0 };
    0x1e20_0000 | sf | FP_DOUBLE | (opcode << 16) | (rn << 5) | rd
}

/// `scvtf dD, wS`.
#[must_use]
pub fn scvtf_w_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(false, 0x02, u32::from(src.code()), u32::from(dst.code()))
}

/// `scvtf dD, xS`.
#[must_use]
pub fn scvtf_x_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(true, 0x02, u32::from(src.code()), u32::from(dst.code()))
}

/// `ucvtf dD, wS`.
#[must_use]
pub fn ucvtf_w_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(false, 0x03, u32::from(src.code()), u32::from(dst.code()))
}

/// `ucvtf dD, xS`.
#[must_use]
pub fn ucvtf_x_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(true, 0x03, u32::from(src.code()), u32::from(dst.code()))
}

/// `fcvtzs wD, dS` (round toward zero, saturating).
#[must_use]
pub fn fcvtzs_w_word(dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(false, 0x18, u32::from(src.code()), u32::from(dst.code()))
}

/// `fcvtzs xD, dS` (round toward zero, saturating).
#[must_use]
pub fn fcvtzs_x_word(dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(true, 0x18, u32::from(src.code()), u32::from(dst.code()))
}

/// `fcvtzu wD, dS` (round toward zero, saturating).
#[must_use]
pub fn fcvtzu_w_word(dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(false, 0x19, u32::from(src.code()), u32::from(dst.code()))
}

/// `fcvtzu xD, dS` (round toward zero, saturating).
#[must_use]
pub fn fcvtzu_x_word(dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(true, 0x19, u32::from(src.code()), u32::from(dst.code()))
}

fn fcmp_word_with(opcode2: u32, lhs: Fpr, rhs: Fpr) -> u32 {
    0x1e20_2000 | FP_DOUBLE | (u32::from(rhs.code()) << 16) | (u32::from(lhs.code()) << 5) | opcode2
}

/// `fcmp dN, dM`.
#[must_use]
pub fn fcmp_word(lhs: Fpr, rhs: Fpr) -> u32 {
    fcmp_word_with(0x00, lhs, rhs)
}

/// `fcmp dN, #0.0`.
#[must_use]
pub fn fcmp_zero_word(lhs: Fpr) -> u32 {
    fcmp_word_with(0x08, lhs, Fpr::D0)
}

/// Encoded `str d`/`ldr d` with an unsigned scaled immediate.
pub fn fp_load_store_unsigned_word(
    op: MemOp,
    rt: Fpr,
    rn: Gpr,
    offset_bytes: i64,
) -> Result<u32, EncodeError> {
    let width = 8i64;
    if offset_bytes < 0 || offset_bytes % width != 0 {
        return Err(EncodeError::MemOffsetMisaligned {
            offset: offset_bytes,
            size: 8,
        });
    }
    let scaled = offset_bytes / width;
    if scaled > i64::from(0xfff) {
        return Err(EncodeError::MemOffsetOutOfRange(offset_bytes));
    }
    Ok(0x3900_0000
        | (3 << 30)
        | (1 << 26)
        | (op.bits() << 22)
        | ((scaled as u32) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rt.code()))
}

fn emit_fp_access(
    enc: &mut AArch64Encoder,
    op: MemOp,
    reg: Fpr,
    base: Gpr,
    offset: u32,
) -> Result<(), EncodeError> {
    if offset.is_multiple_of(8) && offset / 8 <= 0xfff {
        let word = fp_load_store_unsigned_word(op, reg, base, i64::from(offset))?;
        enc.emit_instruction_word(word);
        return Ok(());
    }
    enc.materialize_u32(offset, SCRATCH0);
    enc.add_reg(DataSize::X, SCRATCH0, base, SCRATCH0, Shift::Lsl, 0)?;
    let word = fp_load_store_unsigned_word(op, reg, SCRATCH0, 0)?;
    enc.emit_instruction_word(word);
    Ok(())
}

/// Stores an `f64` in an operand or join slot.
pub fn store_fp_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Fpr,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    emit_fp_access(enc, MemOp::Store, value, Gpr::FP, offset)
}

/// Loads an `f64` from an operand or join slot.
pub fn load_fp_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Fpr,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    emit_fp_access(enc, MemOp::Load, value, Gpr::FP, offset)
}
