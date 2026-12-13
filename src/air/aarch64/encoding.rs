// SPDX-License-Identifier: BSD-3-Clause
//! Checked AArch64 instruction words for the Air backend.
//!
//! Every builder returns an error instead of wrapping a field, and the assembler records
//! branch fixups and checks their range before it produces bytes. No instruction is executed
//! and no executable memory is allocated here. Encodings follow the Arm Architecture Reference
//! Manual; the expected words in the tests were produced by the local assembler. The pinned
//! JSC ARM64 assembler was consulted for the forms, not copied; see `air/WEBKIT-LICENSES`.

/// A checked encoding failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// A register number is outside the file for this instruction.
    Register(u8),
    /// An immediate does not fit its field.
    Immediate(i64),
    /// A byte offset does not fit the scaled form.
    Offset(i64),
    /// A branch target is out of range or misaligned.
    Branch(i64),
    /// A label was used before it was bound.
    Unbound(usize),
    /// A label was bound twice.
    Bound(usize),
    /// A width other than 4 or 8 bytes was requested for a general register.
    Width(u32),
    /// A shift is outside the 32- or 64-bit range.
    Shift(u32),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Register(register) => write!(f, "register {register} is outside the file"),
            Self::Immediate(value) => write!(f, "immediate {value} does not fit"),
            Self::Offset(value) => write!(f, "offset {value} does not fit"),
            Self::Branch(value) => write!(f, "branch distance {value} does not fit"),
            Self::Unbound(label) => write!(f, "label {label} was not bound"),
            Self::Bound(label) => write!(f, "label {label} was bound twice"),
            Self::Width(width) => write!(f, "width {width} is not 4 or 8"),
            Self::Shift(shift) => write!(f, "shift {shift} is outside the width"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// General-purpose register file size, excluding SP/XZR.
pub const GPR_COUNT: u8 = 31;
/// Vector register file size.
pub const VECTOR_COUNT: u8 = 32;

/// A condition code for `b.cond`, `csel` and friends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Eq = 0,
    Ne = 1,
    Cs = 2,
    Cc = 3,
    Mi = 4,
    Pl = 5,
    Vs = 6,
    Vc = 7,
    Hi = 8,
    Ls = 9,
    Ge = 10,
    Lt = 11,
    Gt = 12,
    Le = 13,
    Al = 14,
    Nv = 15,
}

impl Condition {
    const fn invert(self) -> Self {
        use Condition::*;
        match self {
            Eq => Ne,
            Ne => Eq,
            Cs => Cc,
            Cc => Cs,
            Mi => Pl,
            Pl => Mi,
            Vs => Vc,
            Vc => Vs,
            Hi => Ls,
            Ls => Hi,
            Ge => Lt,
            Lt => Ge,
            Gt => Le,
            Le => Gt,
            Al => Nv,
            Nv => Al,
        }
    }
}

fn gpr(register: u8) -> Result<u32, EncodeError> {
    if register < GPR_COUNT {
        Ok(u32::from(register))
    } else {
        Err(EncodeError::Register(register))
    }
}

fn gpr_or_sp(register: u8) -> Result<u32, EncodeError> {
    if register <= GPR_COUNT {
        Ok(u32::from(register))
    } else {
        Err(EncodeError::Register(register))
    }
}

fn vector(register: u8) -> Result<u32, EncodeError> {
    if register < VECTOR_COUNT {
        Ok(u32::from(register))
    } else {
        Err(EncodeError::Register(register))
    }
}

fn width64(width: u32) -> Result<bool, EncodeError> {
    match width {
        4 => Ok(false),
        8 => Ok(true),
        _ => Err(EncodeError::Width(width)),
    }
}

fn imm12(value: i64) -> Result<u32, EncodeError> {
    u32::try_from(value)
        .ok()
        .filter(|value| *value <= 0xfff)
        .ok_or(EncodeError::Immediate(value))
}

fn scaled_imm12(value: i64, scale: u32) -> Result<u32, EncodeError> {
    let units = value / i64::from(scale);
    if value % i64::from(scale) != 0 {
        return Err(EncodeError::Offset(value));
    }
    imm12(units).map_err(|_| EncodeError::Offset(value))
}

fn imm16(value: i64) -> Result<u32, EncodeError> {
    u32::try_from(value)
        .ok()
        .filter(|value| *value <= 0xffff)
        .ok_or(EncodeError::Immediate(value))
}

/// `add rd, rn, rm` (shifted register, no shift).
pub fn add_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x8b000000
    } else {
        0x0b000000
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `sub rd, rn, rm` (shifted register, no shift).
pub fn sub_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xcb000000
    } else {
        0x4b000000
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `add rd, rn, #imm12`, where SP is encodable as 31 for both operands.
pub fn add_imm(dst: u8, source: u8, value: i64, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x91000000
    } else {
        0x11000000
    };
    Ok(base | (imm12(value)? << 10) | (gpr_or_sp(source)? << 5) | gpr_or_sp(dst)?)
}

/// `sub rd, rn, #imm12`, where SP is encodable as 31 for both operands.
pub fn sub_imm(dst: u8, source: u8, value: i64, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xd1000000
    } else {
        0x51000000
    };
    Ok(base | (imm12(value)? << 10) | (gpr_or_sp(source)? << 5) | gpr_or_sp(dst)?)
}

/// `mov rd, rm` (`orr rd, xzr, rm`).
pub fn mov_reg(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xaa0003e0
    } else {
        0x2a0003e0
    };
    Ok(base | (gpr(source)? << 16) | gpr(dst)?)
}

/// `mov rd, sp` (`add rd, sp, #0`).
pub fn mov_sp_from(register: u8) -> Result<u32, EncodeError> {
    Ok(0x91000000 | (31 << 5) | gpr(register)?)
}

/// `add sp, sp, xm` (extended register, `uxtx`).
pub fn add_sp_from(register: u8) -> Result<u32, EncodeError> {
    Ok(0x8b200000 | (gpr(register)? << 16) | (3 << 13) | (31 << 5) | 31)
}

/// `sub sp, sp, xm` (extended register, `uxtx`).
pub fn sub_sp_from(register: u8) -> Result<u32, EncodeError> {
    Ok(0xcb200000 | (gpr(register)? << 16) | (3 << 13) | (31 << 5) | 31)
}

/// `movz rd, #imm16[, lsl #shift]`.
pub fn movz(dst: u8, value: i64, shift: u32, width: u32) -> Result<u32, EncodeError> {
    let halfword = shift / 16;
    if !shift.is_multiple_of(16) || halfword > if width64(width)? { 3 } else { 1 } {
        return Err(EncodeError::Shift(shift));
    }
    let base = if width64(width)? {
        0xd2800000
    } else {
        0x52800000
    };
    Ok(base | (halfword << 21) | (imm16(value)? << 5) | gpr(dst)?)
}

/// `movk rd, #imm16[, lsl #shift]`.
pub fn movk(dst: u8, value: i64, shift: u32, width: u32) -> Result<u32, EncodeError> {
    let halfword = shift / 16;
    if !shift.is_multiple_of(16) || halfword > if width64(width)? { 3 } else { 1 } {
        return Err(EncodeError::Shift(shift));
    }
    let base = if width64(width)? {
        0xf2800000
    } else {
        0x72800000
    };
    Ok(base | (halfword << 21) | (imm16(value)? << 5) | gpr(dst)?)
}

/// A materialized immediate: one `movz` followed by as many `movk`s as needed.
pub fn mov_imm(dst: u8, value: i64, width: u32) -> Result<Vec<u32>, EncodeError> {
    let bits: u32 = if width64(width)? { 64 } else { 32 };
    let value = if bits == 32 {
        u64::from(value as u32)
    } else {
        value as u64
    };
    let halfwords: u32 = if bits == 64 { 4 } else { 2 };
    let mut words = Vec::with_capacity(halfwords as usize);
    let mut first = true;
    for half in 0..halfwords {
        let part = (value >> (half * 16)) & 0xffff;
        if first {
            words.push(movz(dst, part as i64, half * 16, width)?);
            first = false;
        } else if part != 0 {
            words.push(movk(dst, part as i64, half * 16, width)?);
        }
    }
    Ok(words)
}

/// `and rd, rn, rm`.
pub fn and_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x8a000000
    } else {
        0x0a000000
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `orr rd, rn, rm`.
pub fn orr_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xaa000000
    } else {
        0x2a000000
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `eor rd, rn, rm`.
pub fn eor_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xca000000
    } else {
        0x4a000000
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `lsl rd, rn, #shift`.
pub fn lsl_imm(dst: u8, source: u8, shift: u32, width: u32) -> Result<u32, EncodeError> {
    let bits = if width64(width)? { 64 } else { 32 };
    if shift >= bits {
        return Err(EncodeError::Shift(shift));
    }
    let base = if bits == 64 { 0xd3400000 } else { 0x53000000 };
    let immr = (bits - shift) % bits;
    let imms = bits - 1 - shift;
    Ok(base | (immr << 16) | (imms << 10) | (gpr(source)? << 5) | gpr(dst)?)
}

/// `lsr rd, rn, #shift`.
pub fn lsr_imm(dst: u8, source: u8, shift: u32, width: u32) -> Result<u32, EncodeError> {
    let bits = if width64(width)? { 64 } else { 32 };
    if shift >= bits {
        return Err(EncodeError::Shift(shift));
    }
    let base = if bits == 64 { 0xd3400000 } else { 0x53000000 };
    let imms = bits - 1;
    Ok(base | (shift << 16) | (imms << 10) | (gpr(source)? << 5) | gpr(dst)?)
}

/// `asr rd, rn, #shift`.
pub fn asr_imm(dst: u8, source: u8, shift: u32, width: u32) -> Result<u32, EncodeError> {
    let bits = if width64(width)? { 64 } else { 32 };
    if shift >= bits {
        return Err(EncodeError::Shift(shift));
    }
    let base = if bits == 64 { 0x93400000 } else { 0x13000000 };
    let imms = bits - 1;
    Ok(base | (shift << 16) | (imms << 10) | (gpr(source)? << 5) | gpr(dst)?)
}

/// `cmp rn, rm` (`subs xzr, rn, rm`).
pub fn cmp_reg(left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xeb00001f
    } else {
        0x6b00001f
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5))
}

/// `cmp rn, #imm12` (`subs xzr, rn, #imm12`).
pub fn cmp_imm(left: u8, value: i64, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xf100001f
    } else {
        0x7100001f
    };
    Ok(base | (imm12(value)? << 10) | (gpr_or_sp(left)? << 5))
}

/// A `b` to a signed word distance.
pub fn b(distance: i64) -> Result<u32, EncodeError> {
    let value = distance / 4;
    if distance % 4 != 0 || !(-(1 << 25)..(1 << 25)).contains(&value) {
        return Err(EncodeError::Branch(distance));
    }
    Ok(0x14000000 | (value as u32 & 0x03ff_ffff))
}

/// A `b.cond` to a signed word distance.
pub fn b_cond(condition: Condition, distance: i64) -> Result<u32, EncodeError> {
    let value = distance / 4;
    if distance % 4 != 0 || !(-(1 << 18)..(1 << 18)).contains(&value) {
        return Err(EncodeError::Branch(distance));
    }
    Ok(0x54000000 | ((value as u32 & 0x7ffff) << 5) | condition as u32)
}

/// `cbz`/`cbnz` to a signed word distance.
pub fn cbz(register: u8, distance: i64, width: u32, non_zero: bool) -> Result<u32, EncodeError> {
    let value = distance / 4;
    if distance % 4 != 0 || !(-(1 << 18)..(1 << 18)).contains(&value) {
        return Err(EncodeError::Branch(distance));
    }
    let base = match (width64(width)?, non_zero) {
        (true, false) => 0xb4000000,
        (true, true) => 0xb5000000,
        (false, false) => 0x34000000,
        (false, true) => 0x35000000,
    };
    Ok(base | ((value as u32 & 0x7ffff) << 5) | gpr(register)?)
}

/// `ldr rt, [rn, #offset]` for a 1, 2, 4 or 8 byte general-register load.
pub fn ldr_gpr(dst: u8, base: u8, offset: i64, width: u32) -> Result<u32, EncodeError> {
    let (opcode, scale) = match width {
        1 => (0x39400000, 1),
        2 => (0x79400000, 2),
        4 => (0xb9400000, 4),
        8 => (0xf9400000, 8),
        _ => return Err(EncodeError::Width(width)),
    };
    Ok(opcode | (scaled_imm12(offset, scale)? << 10) | (gpr_or_sp(base)? << 5) | gpr(dst)?)
}

/// `str rt, [rn, #offset]` for a 1, 2, 4 or 8 byte general-register store.
pub fn str_gpr(source: u8, base: u8, offset: i64, width: u32) -> Result<u32, EncodeError> {
    let (opcode, scale) = match width {
        1 => (0x39000000, 1),
        2 => (0x79000000, 2),
        4 => (0xb9000000, 4),
        8 => (0xf9000000, 8),
        _ => return Err(EncodeError::Width(width)),
    };
    Ok(opcode | (scaled_imm12(offset, scale)? << 10) | (gpr_or_sp(base)? << 5) | gpr(source)?)
}

/// `ldr dt, [rn, #offset]` for an 8-byte double.
pub fn ldr_double(dst: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    Ok(0xfd400000 | (scaled_imm12(offset, 8)? << 10) | (gpr_or_sp(base)? << 5) | vector(dst)?)
}

/// `str dt, [rn, #offset]` for an 8-byte double.
pub fn str_double(source: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    Ok(0xfd000000 | (scaled_imm12(offset, 8)? << 10) | (gpr_or_sp(base)? << 5) | vector(source)?)
}

fn fp_binary(dst: u8, left: u8, right: u8, base: u32) -> Result<u32, EncodeError> {
    Ok(base | (vector(right)? << 16) | (vector(left)? << 5) | vector(dst)?)
}

/// `fadd dd, dn, dm`.
pub fn fadd_double(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary(dst, left, right, 0x1e602800)
}

/// `fsub dd, dn, dm`.
pub fn fsub_double(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary(dst, left, right, 0x1e603800)
}

/// `fmul dd, dn, dm`.
pub fn fmul_double(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary(dst, left, right, 0x1e600800)
}

/// `fdiv dd, dn, dm`.
pub fn fdiv_double(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary(dst, left, right, 0x1e601800)
}

/// `fmov dd, dn`.
pub fn fmov_double(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e604000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fmov dd, xn`.
pub fn fmov_double_from_gpr(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x9e670000 | (gpr(source)? << 5) | vector(dst)?)
}

/// `fmov xd, dn`.
pub fn fmov_gpr_from_double(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x9e660000 | (vector(source)? << 5) | gpr(dst)?)
}

/// `stp rt, rt2, [sp, #-16]!` for the frame-pointer/link-register pair.
pub fn stp_fp_lr_preindex() -> Result<u32, EncodeError> {
    // imm7 = -2, rt = 29, rt2 = 30, rn = 31.
    Ok(0xa9800000 | ((0x7e) << 15) | (30 << 10) | (31 << 5) | 29)
}

/// `ldp rt, rt2, [sp], #16` for the frame-pointer/link-register pair.
pub fn ldp_fp_lr_postindex() -> Result<u32, EncodeError> {
    Ok(0xa8c00000 | (2 << 15) | (30 << 10) | (31 << 5) | 29)
}

/// `stp rt, rt2, [rn, #offset]` (signed scaled 7-bit offset, no writeback).
pub fn stp(rt: u8, rt2: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    let scaled = offset / 8;
    if offset % 8 != 0 || !(-64..=63).contains(&scaled) {
        return Err(EncodeError::Offset(offset));
    }
    Ok(0xa9000000
        | ((scaled as u32 & 0x7f) << 15)
        | (gpr(rt2)? << 10)
        | (gpr_or_sp(base)? << 5)
        | gpr(rt)?)
}

/// `stp dt, dt2, [rn, #offset]` for a pair of 8-byte doubles.
pub fn stp_double(rt: u8, rt2: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    let scaled = offset / 8;
    if offset % 8 != 0 || !(-64..=63).contains(&scaled) {
        return Err(EncodeError::Offset(offset));
    }
    Ok(0x6d000000
        | ((scaled as u32 & 0x7f) << 15)
        | (vector(rt2)? << 10)
        | (gpr_or_sp(base)? << 5)
        | vector(rt)?)
}

/// `ldp dt, dt2, [rn, #offset]` for a pair of 8-byte doubles.
pub fn ldp_double(rt: u8, rt2: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    let scaled = offset / 8;
    if offset % 8 != 0 || !(-64..=63).contains(&scaled) {
        return Err(EncodeError::Offset(offset));
    }
    Ok(0x6d400000
        | ((scaled as u32 & 0x7f) << 15)
        | (vector(rt2)? << 10)
        | (gpr_or_sp(base)? << 5)
        | vector(rt)?)
}

/// `ldp rt, rt2, [rn, #offset]` (signed scaled 7-bit offset, no writeback).
pub fn ldp(rt: u8, rt2: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    let scaled = offset / 8;
    if offset % 8 != 0 || !(-64..=63).contains(&scaled) {
        return Err(EncodeError::Offset(offset));
    }
    Ok(0xa9400000
        | ((scaled as u32 & 0x7f) << 15)
        | (gpr(rt2)? << 10)
        | (gpr_or_sp(base)? << 5)
        | gpr(rt)?)
}

/// `bl` to a signed word distance.
pub fn bl(distance: i64) -> Result<u32, EncodeError> {
    let value = distance / 4;
    if distance % 4 != 0 || !(-(1 << 25)..(1 << 25)).contains(&value) {
        return Err(EncodeError::Branch(distance));
    }
    Ok(0x94000000 | (value as u32 & 0x03ff_ffff))
}

/// `blr xn`.
pub fn blr(register: u8) -> Result<u32, EncodeError> {
    Ok(0xd63f0000 | (gpr(register)? << 5))
}

/// `br xn`.
pub fn br(register: u8) -> Result<u32, EncodeError> {
    Ok(0xd61f0000 | (gpr(register)? << 5))
}

/// `ret`.
pub const RET: u32 = 0xd65f03c0;

/// The inverse of [`Condition`], used when a conditional branch is inverted.
#[must_use]
pub const fn invert(condition: Condition) -> Condition {
    condition.invert()
}

/// A checked instruction stream with labels and branch fixups.
#[derive(Default)]
pub struct Assembler {
    words: Vec<u32>,
    labels: Vec<Option<usize>>,
    fixups: Vec<(usize, usize, BranchKind)>,
    adr_fixups: Vec<(usize, usize, u8)>,
    data_fixups: Vec<(usize, usize, usize)>,
}

#[derive(Clone, Copy)]
enum BranchKind {
    B,
    BCond(Condition),
    Cbz {
        register: u8,
        width: u32,
        non_zero: bool,
    },
    Bl,
}

impl Assembler {
    /// An empty stream.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            words: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            adr_fixups: Vec::new(),
            data_fixups: Vec::new(),
        }
    }

    /// A fresh label.
    pub fn label(&mut self) -> usize {
        self.labels.push(None);
        self.labels.len() - 1
    }

    /// The current word index.
    #[must_use]
    pub fn position(&self) -> usize {
        self.words.len()
    }

    /// Appends a checked instruction word.
    pub fn emit(&mut self, word: u32) {
        self.words.push(word);
    }

    /// Binds `label` to the current position.
    pub fn bind(&mut self, label: usize) -> Result<(), EncodeError> {
        let Some(slot) = self.labels.get_mut(label) else {
            return Err(EncodeError::Unbound(label));
        };
        if slot.is_some() {
            return Err(EncodeError::Bound(label));
        }
        *slot = Some(self.words.len());
        Ok(())
    }

    /// A `b` to `label`.
    pub fn branch(&mut self, label: usize) -> Result<(), EncodeError> {
        self.fixups.push((self.words.len(), label, BranchKind::B));
        self.words.push(0);
        Ok(())
    }

    /// A `b.cond` to `label`.
    pub fn branch_cond(&mut self, condition: Condition, label: usize) -> Result<(), EncodeError> {
        self.fixups
            .push((self.words.len(), label, BranchKind::BCond(condition)));
        self.words.push(0);
        Ok(())
    }

    /// A `cbz`/`cbnz` to `label`.
    pub fn branch_zero(
        &mut self,
        register: u8,
        width: u32,
        non_zero: bool,
        label: usize,
    ) -> Result<(), EncodeError> {
        self.fixups.push((
            self.words.len(),
            label,
            BranchKind::Cbz {
                register,
                width,
                non_zero,
            },
        ));
        self.words.push(0);
        Ok(())
    }

    /// An `adr rd, label` fixup.
    pub fn adr_label(&mut self, dst: u8, label: usize) -> Result<(), EncodeError> {
        self.adr_fixups.push((self.words.len(), label, dst));
        self.words.push(0);
        Ok(())
    }

    /// An 8-byte table entry holding `target - base` in bytes.
    pub fn table_offset(&mut self, target: usize, base: usize) {
        self.data_fixups.push((self.words.len(), target, base));
        self.words.push(0);
        self.words.push(0);
    }

    /// A `bl` to `label`.
    pub fn call(&mut self, label: usize) -> Result<(), EncodeError> {
        self.fixups.push((self.words.len(), label, BranchKind::Bl));
        self.words.push(0);
        Ok(())
    }

    /// Resolves every branch and returns little-endian bytes.
    pub fn finish(self) -> Result<Vec<u8>, EncodeError> {
        let mut words = self.words;
        for (at, label, kind) in self.fixups {
            let target = self
                .labels
                .get(label)
                .copied()
                .flatten()
                .ok_or(EncodeError::Unbound(label))?;
            let distance = (target as i64 - at as i64) * 4;
            let word = match kind {
                BranchKind::B => b(distance)?,
                BranchKind::BCond(condition) => b_cond(condition, distance)?,
                BranchKind::Cbz {
                    register,
                    width,
                    non_zero,
                } => cbz(register, distance, width, non_zero)?,
                BranchKind::Bl => bl(distance)?,
            };
            words[at] = word;
        }
        for (at, label, dst) in self.adr_fixups {
            let target = self
                .labels
                .get(label)
                .copied()
                .flatten()
                .ok_or(EncodeError::Unbound(label))?;
            let offset = (target as i64 - at as i64) * 4;
            words[at] = adr(dst, offset)?;
        }
        for (at, target_label, base_label) in self.data_fixups {
            let target = self
                .labels
                .get(target_label)
                .copied()
                .flatten()
                .ok_or(EncodeError::Unbound(target_label))?;
            let base = self
                .labels
                .get(base_label)
                .copied()
                .flatten()
                .ok_or(EncodeError::Unbound(base_label))?;
            let value = (target as i64 - base as i64) * 4;
            if at + 1 >= words.len() {
                return Err(EncodeError::Unbound(target_label));
            }
            words[at] = value as u32;
            words[at + 1] = (value >> 32) as u32;
        }
        let mut bytes = Vec::with_capacity(words.len() * 4);
        for word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        Ok(bytes)
    }
}

/// `mul rd, rn, rm` (`madd rd, rn, rm, xzr`).
pub fn mul_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9b007c00
    } else {
        0x1b007c00
    };
    Ok(base | (gpr(right)? << 16) | (31 << 10) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `sdiv rd, rn, rm`.
pub fn sdiv_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9ac00c00
    } else {
        0x1ac00c00
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `udiv rd, rn, rm`.
pub fn udiv_reg(dst: u8, left: u8, right: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9ac00800
    } else {
        0x1ac00800
    };
    Ok(base | (gpr(right)? << 16) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `neg rd, rm` (`sub rd, xzr, rm`).
pub fn neg_reg(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xcb0003e0
    } else {
        0x4b0003e0
    };
    Ok(base | (gpr(source)? << 16) | gpr(dst)?)
}

/// `mvn rd, rm` (`orn rd, xzr, rm`).
pub fn mvn_reg(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0xaa2003e0
    } else {
        0x2a2003e0
    };
    Ok(base | (gpr(source)? << 16) | gpr(dst)?)
}

/// `sxtw xd, wn`.
pub fn sxtw(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x93407c00 | (gpr(source)? << 5) | gpr(dst)?)
}

/// `uxtw xd, wn` (`ubfm xd, xn, #0, #32`).
pub fn uxtw(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0xd3407c00 | (gpr(source)? << 5) | gpr(dst)?)
}

/// `csel rd, rn, rm, cond`.
pub fn csel(
    dst: u8,
    left: u8,
    right: u8,
    condition: Condition,
    width: u32,
) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9a800000
    } else {
        0x1a800000
    };
    Ok(base | (gpr(right)? << 16) | ((condition as u32) << 12) | (gpr(left)? << 5) | gpr(dst)?)
}

/// `fcmp dn, dm`.
pub fn fcmp_double(left: u8, right: u8) -> Result<u32, EncodeError> {
    Ok(0x1e602000 | (vector(right)? << 16) | (vector(left)? << 5))
}

/// `fneg dd, dn`.
pub fn fneg_double(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e614000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fabs dd, dn`.
pub fn fabs_double(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e60c000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fsqrt dd, dn`.
pub fn fsqrt_double(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e61c000 | (vector(source)? << 5) | vector(dst)?)
}

/// `scvtf dd, xn` or `scvtf dd, wn`.
pub fn scvtf_double(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9e620000
    } else {
        0x1e620000
    };
    Ok(base | (gpr(source)? << 5) | vector(dst)?)
}

/// `fcvtzs xd, dn` or `fcvtzs wd, dn`.
pub fn fcvtzs_gpr(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9e780000
    } else {
        0x1e780000
    };
    Ok(base | (vector(source)? << 5) | gpr(dst)?)
}

/// A sign-extending load, `ldrsb`/`ldrsh`/`ldrsw`.
///
/// `width` is the destination width (4 or 8); `source_width` is 1, 2 or 4.
pub fn ldr_signed(
    dst: u8,
    base: u8,
    offset: i64,
    width: u32,
    source_width: u32,
) -> Result<u32, EncodeError> {
    let (opcode, scale) = match (width, source_width) {
        (8, 1) => (0x39800000, 1),
        (4, 1) => (0x39c00000, 1),
        (8, 2) => (0x79800000, 2),
        (4, 2) => (0x79c00000, 2),
        (8, 4) => (0xb9800000, 4),
        _ => return Err(EncodeError::Width(width)),
    };
    Ok(opcode | (scaled_imm12(offset, scale)? << 10) | (gpr_or_sp(base)? << 5) | gpr(dst)?)
}

fn unscaled(offset: i64) -> Result<u32, EncodeError> {
    if !(-256..=255).contains(&offset) {
        return Err(EncodeError::Offset(offset));
    }
    Ok((offset as u32 & 0x1ff) << 12)
}

/// `ldur rt, [rn, #offset]` for a 1, 2, 4 or 8 byte general-register load.
pub fn ldur_gpr(dst: u8, base: u8, offset: i64, width: u32) -> Result<u32, EncodeError> {
    let opcode = match width {
        1 => 0x38400000,
        2 => 0x78400000,
        4 => 0xb8400000,
        8 => 0xf8400000,
        _ => return Err(EncodeError::Width(width)),
    };
    Ok(opcode | unscaled(offset)? | (gpr_or_sp(base)? << 5) | gpr(dst)?)
}

/// `stur rt, [rn, #offset]` for a 1, 2, 4 or 8 byte general-register store.
pub fn stur_gpr(source: u8, base: u8, offset: i64, width: u32) -> Result<u32, EncodeError> {
    let opcode = match width {
        1 => 0x38000000,
        2 => 0x78000000,
        4 => 0xb8000000,
        8 => 0xf8000000,
        _ => return Err(EncodeError::Width(width)),
    };
    Ok(opcode | unscaled(offset)? | (gpr_or_sp(base)? << 5) | gpr(source)?)
}

/// `ldr rt, label` for an 8-byte literal at a signed word offset.
pub fn ldr_literal(dst: u8, offset: i64) -> Result<u32, EncodeError> {
    if offset % 4 != 0 {
        return Err(EncodeError::Offset(offset));
    }
    let words = offset / 4;
    if !(-(1 << 18)..(1 << 18)).contains(&words) {
        return Err(EncodeError::Offset(offset));
    }
    Ok(0x58000000 | ((words as u32 & 0x7ffff) << 5) | gpr(dst)?)
}

fn fp_binary32(dst: u8, left: u8, right: u8, base: u32) -> Result<u32, EncodeError> {
    Ok(base | (vector(right)? << 16) | (vector(left)? << 5) | vector(dst)?)
}

/// `fadd sd, sn, sm`.
pub fn fadd_single(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary32(dst, left, right, 0x1e202800)
}

/// `fsub sd, sn, sm`.
pub fn fsub_single(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary32(dst, left, right, 0x1e203800)
}

/// `fmul sd, sn, sm`.
pub fn fmul_single(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary32(dst, left, right, 0x1e200800)
}

/// `fdiv sd, sn, sm`.
pub fn fdiv_single(dst: u8, left: u8, right: u8) -> Result<u32, EncodeError> {
    fp_binary32(dst, left, right, 0x1e201800)
}

/// `fneg sd, sn`.
pub fn fneg_single(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e214000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fabs sd, sn`.
pub fn fabs_single(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e20c000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fsqrt sd, sn`.
pub fn fsqrt_single(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e21c000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fcmp sn, sm`.
pub fn fcmp_single(left: u8, right: u8) -> Result<u32, EncodeError> {
    Ok(0x1e202000 | (vector(right)? << 16) | (vector(left)? << 5))
}

/// `fmov sd, sn`.
pub fn fmov_single(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e204000 | (vector(source)? << 5) | vector(dst)?)
}

/// `fmov sd, wn`.
pub fn fmov_single_from_gpr(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e270000 | (gpr(source)? << 5) | vector(dst)?)
}

/// `fmov wd, sn`.
pub fn fmov_gpr_from_single(dst: u8, source: u8) -> Result<u32, EncodeError> {
    Ok(0x1e260000 | (vector(source)? << 5) | gpr(dst)?)
}

/// `scvtf sd, wn` or `scvtf sd, xn`.
pub fn scvtf_single(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9e220000
    } else {
        0x1e220000
    };
    Ok(base | (gpr(source)? << 5) | vector(dst)?)
}

/// `fcvtzs wd, sn` or `fcvtzs xd, sn`.
pub fn fcvtzs_single(dst: u8, source: u8, width: u32) -> Result<u32, EncodeError> {
    let base = if width64(width)? {
        0x9e380000
    } else {
        0x1e380000
    };
    Ok(base | (vector(source)? << 5) | gpr(dst)?)
}

/// `ldr st, [rn, #offset]` for a 4-byte single.
pub fn ldr_single(dst: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    Ok(0xbd400000 | (scaled_imm12(offset, 4)? << 10) | (gpr_or_sp(base)? << 5) | vector(dst)?)
}

/// `str st, [rn, #offset]` for a 4-byte single.
pub fn str_single(source: u8, base: u8, offset: i64) -> Result<u32, EncodeError> {
    Ok(0xbd000000 | (scaled_imm12(offset, 4)? << 10) | (gpr_or_sp(base)? << 5) | vector(source)?)
}

/// `fcsel dd, dn, dm, cond`.
pub fn fcsel_double(
    dst: u8,
    left: u8,
    right: u8,
    condition: Condition,
) -> Result<u32, EncodeError> {
    Ok(0x1e600c00
        | (vector(right)? << 16)
        | ((condition as u32) << 12)
        | (vector(left)? << 5)
        | vector(dst)?)
}

/// `fcsel sd, sn, sm, cond`.
pub fn fcsel_single(
    dst: u8,
    left: u8,
    right: u8,
    condition: Condition,
) -> Result<u32, EncodeError> {
    Ok(0x1e200c00
        | (vector(right)? << 16)
        | ((condition as u32) << 12)
        | (vector(left)? << 5)
        | vector(dst)?)
}

/// `adr rd, label` for a signed byte displacement within 1 MiB.
pub fn adr(dst: u8, offset: i64) -> Result<u32, EncodeError> {
    if !(-(1 << 20)..(1 << 20)).contains(&offset) {
        return Err(EncodeError::Branch(offset));
    }
    let value = offset as u32;
    Ok(0x10000000 | ((value & 3) << 29) | (((value >> 2) & 0x7ffff) << 5) | gpr(dst)?)
}
