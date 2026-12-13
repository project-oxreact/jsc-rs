// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h} and
// jit/FPRInfo.h, with the scalar-double word helpers adapted from the macOS
// ARM64 Baseline backend. Complete upstream notices are retained in
// `src/wasm_arm64/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Pure AArch64 scalar f32/f64 words for the bounded Wasm numeric subset.
//!
//! This module only encodes instructions and frame slot accesses. It models
//! `d0..d7` as the allocatable caller-saved registers and `d29`/`d30`/`d31` as
//! scratch, matching the bounded frame contract in [`super::frame`]. It never
//! allocates executable memory or runs code. The encoding tests compare these
//! words with output from the Apple assembler and `otool`.

use super::encoder::{AArch64Encoder, DataSize, EncodeError, Gpr, MemOp, MemSize, Shift};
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
    pub const D29: Self = Self(29);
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

fn is_double(size: MemSize) -> bool {
    size == MemSize::X
}

fn fp_size_bit(size: MemSize) -> u32 {
    if is_double(size) { FP_DOUBLE } else { 0 }
}

/// `fmov dD, dS` / `fmov sD, sS`.
#[must_use]
pub fn fmov_reg_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    0x1e20_4000 | fp_size_bit(size) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov dD, xS` / `fmov sD, wS`.
#[must_use]
pub fn fmov_from_gpr_word(size: MemSize, dst: Fpr, src: Gpr) -> u32 {
    let base = if is_double(size) {
        0x9e67_0000
    } else {
        0x1e27_0000
    };
    base | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov xD, dS` / `fmov wD, sS`.
#[must_use]
pub fn fmov_to_gpr_word(size: MemSize, dst: Gpr, src: Fpr) -> u32 {
    let base = if is_double(size) {
        0x9e66_0000
    } else {
        0x1e26_0000
    };
    base | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

fn fp2_word(base: u32, size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    base | fp_size_bit(size)
        | (u32::from(rhs.code()) << 16)
        | (u32::from(lhs.code()) << 5)
        | u32::from(dst.code())
}

/// `fadd dD, dN, dM` / `fadd sD, sN, sM`.
#[must_use]
pub fn fadd_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_2800, size, dst, lhs, rhs)
}

/// `fsub`.
#[must_use]
pub fn fsub_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_3800, size, dst, lhs, rhs)
}

/// `fmul`.
#[must_use]
pub fn fmul_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_0800, size, dst, lhs, rhs)
}

/// `fdiv`.
#[must_use]
pub fn fdiv_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_1800, size, dst, lhs, rhs)
}

/// `fmax`.
#[must_use]
pub fn fmax_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_4800, size, dst, lhs, rhs)
}

/// `fmin`.
#[must_use]
pub fn fmin_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_5800, size, dst, lhs, rhs)
}

/// `fmaxnm`.
#[must_use]
pub fn fmaxnm_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_6800, size, dst, lhs, rhs)
}

/// `fminnm`.
#[must_use]
pub fn fminnm_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0x1e20_7800, size, dst, lhs, rhs)
}

fn fp1_word(base: u32, size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    base | fp_size_bit(size) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fabs`.
#[must_use]
pub fn fabs_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e20_c000, size, dst, src)
}

/// `fneg`.
#[must_use]
pub fn fneg_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e21_4000, size, dst, src)
}

/// `fsqrt`.
#[must_use]
pub fn fsqrt_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e21_c000, size, dst, src)
}

/// `frintn` (round to nearest, ties to even).
#[must_use]
pub fn frintn_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e24_4000, size, dst, src)
}

/// `frintp` (round toward +infinity).
#[must_use]
pub fn frintp_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e24_c000, size, dst, src)
}

/// `frintm` (round toward -infinity).
#[must_use]
pub fn frintm_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e25_4000, size, dst, src)
}

/// `frintz` (round toward zero).
#[must_use]
pub fn frintz_word(size: MemSize, dst: Fpr, src: Fpr) -> u32 {
    fp1_word(0x1e25_c000, size, dst, src)
}

fn fcmp_word_with(size: MemSize, opcode2: u32, lhs: Fpr, rhs: Fpr) -> u32 {
    0x1e20_2000
        | fp_size_bit(size)
        | (u32::from(rhs.code()) << 16)
        | (u32::from(lhs.code()) << 5)
        | opcode2
}

/// `fcmp dN, dM` / `fcmp sN, sM`.
#[must_use]
pub fn fcmp_word(size: MemSize, lhs: Fpr, rhs: Fpr) -> u32 {
    fcmp_word_with(size, 0x00, lhs, rhs)
}

/// `fcmp dN, #0.0` / `fcmp sN, #0.0`.
#[must_use]
pub fn fcmp_zero_word(size: MemSize, lhs: Fpr) -> u32 {
    fcmp_word_with(size, 0x08, lhs, Fpr::D0)
}

/// `fcsel dD, dN, dM, cond` / `fcsel sD, sN, sM, cond`.
#[must_use]
pub fn fcsel_word(size: MemSize, dst: Fpr, lhs: Fpr, rhs: Fpr, cond: u32) -> u32 {
    0x1e20_0c00
        | fp_size_bit(size)
        | (u32::from(rhs.code()) << 16)
        | ((cond & 0xf) << 12)
        | (u32::from(lhs.code()) << 5)
        | u32::from(dst.code())
}

/// `fcvt sD, dS`.
#[must_use]
pub fn fcvt_s_from_d_word(dst: Fpr, src: Fpr) -> u32 {
    0x1e62_4000 | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fcvt dD, sS`.
#[must_use]
pub fn fcvt_d_from_s_word(dst: Fpr, src: Fpr) -> u32 {
    0x1e22_c000 | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

fn fp_int_conv_word(sf64: bool, fp_double: bool, opcode: u32, rn: u32, rd: u32) -> u32 {
    let sf = if sf64 { 1u32 << 31 } else { 0 };
    let fp = if fp_double { FP_DOUBLE } else { 0 };
    0x1e20_0000 | sf | fp | (opcode << 16) | (rn << 5) | rd
}

/// `scvtf dD, wS` / `scvtf dD, xS` / `scvtf sD, wS` / `scvtf sD, xS`.
#[must_use]
pub fn scvtf_word(dest_double: bool, source64: bool, dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(
        source64,
        dest_double,
        0x02,
        u32::from(src.code()),
        u32::from(dst.code()),
    )
}

/// `ucvtf`.
#[must_use]
pub fn ucvtf_word(dest_double: bool, source64: bool, dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(
        source64,
        dest_double,
        0x03,
        u32::from(src.code()),
        u32::from(dst.code()),
    )
}

/// `fcvtzs wD, sS` / `wD, dS` / `xD, sS` / `xD, dS`.
#[must_use]
pub fn fcvtzs_word(dest64: bool, source_double: bool, dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(
        dest64,
        source_double,
        0x18,
        u32::from(src.code()),
        u32::from(dst.code()),
    )
}

/// `fcvtzu`.
#[must_use]
pub fn fcvtzu_word(dest64: bool, source_double: bool, dst: Gpr, src: Fpr) -> u32 {
    fp_int_conv_word(
        dest64,
        source_double,
        0x19,
        u32::from(src.code()),
        u32::from(dst.code()),
    )
}

/// Encoded `str`/`ldr` of an f32 (`size = W`) or f64 (`size = X`) with an
/// unsigned scaled immediate.
pub fn fp_load_store_unsigned_word(
    size: MemSize,
    op: MemOp,
    rt: Fpr,
    rn: Gpr,
    offset_bytes: i64,
) -> Result<u32, EncodeError> {
    if !matches!(size, MemSize::W | MemSize::X) {
        return Err(EncodeError::Unsupported("floating-point access size"));
    }
    let width = i64::from(size.bytes());
    if offset_bytes < 0 || offset_bytes % width != 0 {
        return Err(EncodeError::MemOffsetMisaligned {
            offset: offset_bytes,
            size: size.bytes(),
        });
    }
    let scaled = offset_bytes / width;
    if scaled > i64::from(0xfff) {
        return Err(EncodeError::MemOffsetOutOfRange(offset_bytes));
    }
    Ok(0x3900_0000
        | (size.bits() << 30)
        | (1 << 26)
        | (op.bits() << 22)
        | ((scaled as u32) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rt.code()))
}

fn emit_fp_access(
    enc: &mut AArch64Encoder,
    size: MemSize,
    op: MemOp,
    reg: Fpr,
    base: Gpr,
    offset: u32,
) -> Result<(), EncodeError> {
    let width = u32::from(size.bytes());
    if offset.is_multiple_of(width) && offset / width <= 0xfff {
        let word = fp_load_store_unsigned_word(size, op, reg, base, i64::from(offset))?;
        enc.emit_instruction_word(word);
        return Ok(());
    }
    enc.materialize_u32(offset, SCRATCH0);
    enc.add_reg(DataSize::X, SCRATCH0, base, SCRATCH0, Shift::Lsl, 0)?;
    let word = fp_load_store_unsigned_word(size, op, reg, SCRATCH0, 0)?;
    enc.emit_instruction_word(word);
    Ok(())
}

/// Stores an f32 or f64 in an operand or join slot.
pub fn store_fp_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Fpr,
    size: MemSize,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    emit_fp_access(enc, size, MemOp::Store, value, Gpr::FP, offset)
}

/// Loads an f32 or f64 from an operand or join slot.
pub fn load_fp_slot(
    enc: &mut AArch64Encoder,
    layout: &FrameLayout,
    offset: u32,
    value: Fpr,
    size: MemSize,
) -> Result<(), EncodeError> {
    debug_assert!(offset < layout.bytes);
    emit_fp_access(enc, size, MemOp::Load, value, Gpr::FP, offset)
}

/// Stores an f32 or f64 in the per-instance state region.
pub fn store_fp_state(
    enc: &mut AArch64Encoder,
    offset: u32,
    value: Fpr,
    size: MemSize,
) -> Result<(), EncodeError> {
    emit_fp_access(enc, size, MemOp::Store, value, super::frame::STATE, offset)
}

/// Loads an f32 or f64 from the per-instance state region.
pub fn load_fp_state(
    enc: &mut AArch64Encoder,
    offset: u32,
    value: Fpr,
    size: MemSize,
) -> Result<(), EncodeError> {
    emit_fp_access(enc, size, MemOp::Load, value, super::frame::STATE, offset)
}
