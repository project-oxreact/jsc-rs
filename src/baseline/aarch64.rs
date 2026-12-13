// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,ARM64Registers.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Safe, checked macOS ARM64 (AArch64) instruction encoders for the Baseline JIT.
//!
//! This is the first step of the macOS ARM64 backend. It emits pure `Vec<u8>` data
//! buffers with zero `unsafe` code, no executable/RWX memory, and no runtime
//! dependency on an external assembler. It does not execute any native code; it
//! only produces bytes and link-time branch fixups that higher layers may inspect
//! or place later.
//!
//! Encoding fields, operand ranges and the branch-displacement convention follow
//! pinned `assembler/ARM64Assembler.h`:
//!
//! - [`add_sub_imm_word`] / [`AArch64Encoder::add_imm`] / [`AArch64Encoder::sub_imm`]
//!   mirror `ARM64Assembler::addSubtractImmediate` (`add`/`sub` with `UInt12`, optional
//!   `<< 12`), including SP support on `Rn`/`Rd`.
//! - [`add_sub_reg_word`] / [`AArch64Encoder::add_reg`] / [`AArch64Encoder::sub_reg`]
//!   mirror `ARM64Assembler::addSubtractShiftedRegister` (`ShiftType`, 6-bit shift).
//! - [`ret_word`] / [`AArch64Encoder::ret`] mirror
//!   `ARM64Assembler::unconditionalBranchRegister(BranchType_RET, rn)`.
//! - [`branch_word`] / [`patch_branch`] / [`AArch64Encoder::emit_branch_fixup`] /
//!   [`AArch64Encoder::link_branch`] mirror
//!   `ARM64Assembler::unconditionalBranchImmediate` and `branchDisplacement`: a
//!   signed 26-bit, word-scaled, PC-relative displacement `(target - site) / 4`.
//!
//! All instruction words are little-endian in the byte buffer, matching AArch64
//! little-endian (`arm64e`/`arm64-apple-darwin`) code.

use std::fmt;

/// Base opcode for add/sub immediate (`ARM64Assembler::addSubtractImmediate`):
/// `sf op S shift imm12 Rn Rd` with `S = 0`.
const ADD_SUB_IMM_BASE: u32 = 0x1100_0000;

/// Base opcode for add/sub shifted register
/// (`ARM64Assembler::addSubtractShiftedRegister`): `sf op S shift Rm imm6 Rn Rd`
/// with `S = 0`.
const ADD_SUB_REG_BASE: u32 = 0x0b00_0000;

/// Base opcode for unconditional branch register
/// (`ARM64Assembler::unconditionalBranchRegister`).
const BR_REG_BASE: u32 = 0xd600_0000;

/// Fixed `op2 = 0b11111` field of BR/BLR/RET.
const BR_REG_OP2: u32 = 0x1f;

/// `BranchType_RET` (`ARM64Assembler.h`) is the third `BranchType`, encoded as
/// `opc = 0b010`.
const BR_REG_OPC_RET: u32 = 2;

/// Base opcode for unconditional branch immediate
/// (`ARM64Assembler::unconditionalBranchImmediate`): `op imm26`, with `op = 1`
/// for BL.
const BR_IMM_BASE: u32 = 0x1400_0000;

/// Inclusive bounds of the signed 26-bit branch displacement, in instructions.
pub const BRANCH_DISP_MIN: i32 = -(1 << 25);
pub const BRANCH_DISP_MAX: i32 = (1 << 25) - 1;

/// Maximum unsigned 12-bit immediate (`UInt12` in `ARM64Assembler.h`).
pub const IMM12_MAX: u32 = 0xfff;

/// Register width, the `Datasize` template parameter / `sf` bit of
/// `ARM64Assembler.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DataSize {
    /// 32-bit `W` register (`sf = 0`); shift amounts are 0..=31.
    W = 0,
    /// 64-bit `X` register (`sf = 1`); shift amounts are 0..=63.
    X = 1,
}

impl DataSize {
    /// The `sf` encoding bit.
    #[must_use]
    pub const fn sf(self) -> u32 {
        self as u32
    }

    /// Largest legal 6-bit shift amount for this register width.
    #[must_use]
    pub const fn max_shift(self) -> u8 {
        match self {
            Self::W => 31,
            Self::X => 63,
        }
    }
}

/// Add or subtract, the `AddOp` enum of `ARM64Assembler.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AddOp {
    /// `ADD` (`op = 0`).
    Add = 0,
    /// `SUB` (`op = 1`).
    Sub = 1,
}

impl AddOp {
    /// The `op` encoding bit.
    #[must_use]
    pub const fn bit(self) -> u32 {
        self as u32
    }
}

/// Shift type for the shifted-register form (`ShiftType` in `ARM64Assembler.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Shift {
    /// Logical shift left (`LSL = 0`).
    Lsl = 0,
    /// Logical shift right (`LSR = 1`).
    Lsr = 1,
    /// Arithmetic shift right (`ASR = 2`).
    Asr = 2,
}

impl Shift {
    /// The two `shift` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// An AArch64 general-purpose register number (`ARM64Registers.h`).
///
/// The inner value is private so only the named constants (or [`Gpr::new`]) can
/// construct one. `ZR` and `SP` share encoding 31 by design: register 31 means
/// the zero register in the shifted-register form and the stack pointer in the
/// immediate form, exactly as in `ARM64Assembler.h` (`xOrZr` / `xOrSp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gpr(u8);

impl Gpr {
    pub const X0: Self = Self(0);
    pub const X1: Self = Self(1);
    pub const X2: Self = Self(2);
    pub const X3: Self = Self(3);
    pub const X4: Self = Self(4);
    pub const X5: Self = Self(5);
    pub const X6: Self = Self(6);
    pub const X7: Self = Self(7);
    pub const X8: Self = Self(8);
    pub const X9: Self = Self(9);
    pub const X10: Self = Self(10);
    pub const X11: Self = Self(11);
    pub const X12: Self = Self(12);
    pub const X13: Self = Self(13);
    pub const X14: Self = Self(14);
    pub const X15: Self = Self(15);
    pub const X16: Self = Self(16);
    pub const X17: Self = Self(17);
    pub const X18: Self = Self(18);
    pub const X19: Self = Self(19);
    pub const X20: Self = Self(20);
    pub const X21: Self = Self(21);
    pub const X22: Self = Self(22);
    pub const X23: Self = Self(23);
    pub const X24: Self = Self(24);
    pub const X25: Self = Self(25);
    pub const X26: Self = Self(26);
    pub const X27: Self = Self(27);
    pub const X28: Self = Self(28);
    /// Frame pointer (`x29`, `fp`).
    pub const FP: Self = Self(29);
    /// Link register (`x30`, `lr`).
    pub const LR: Self = Self(30);
    /// Zero register (register form of encoding 31).
    pub const ZR: Self = Self(31);
    /// Stack pointer (immediate form of encoding 31).
    pub const SP: Self = Self(31);

    /// Construct a register from its 5-bit number, rejecting values above 31.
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

impl fmt::Display for Gpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.0 {
            29 => "fp",
            30 => "lr",
            31 => "zr/sp",
            n => {
                return write!(f, "x{n}");
            }
        };
        f.write_str(name)
    }
}

/// Unconditional branch immediate kind, the `op` ("link") bit of
/// `ARM64Assembler::unconditionalBranchImmediate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BranchKind {
    /// `b` (`op = 0`, no link).
    B = 0,
    /// `bl` (`op = 1`, link into `lr`).
    Bl = 1,
}

impl BranchKind {
    /// The `op` ("link") encoding bit.
    #[must_use]
    pub const fn bit(self) -> u32 {
        self as u32
    }
}

/// A recorded branch fixup in an [`AArch64Encoder`] byte buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchFixup {
    /// Branch instruction form to write at [`Self::site_offset`].
    pub kind: BranchKind,
    /// Byte offset of the 4-byte branch instruction in the buffer.
    pub site_offset: usize,
    /// Linked target byte offset, or `None` while the site holds a placeholder.
    pub target_offset: Option<usize>,
}

impl BranchFixup {
    /// Whether this fixup has been linked to a target.
    #[must_use]
    pub const fn is_linked(self) -> bool {
        self.target_offset.is_some()
    }
}

/// Errors from checked operand encoding or branch fixup patching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// `imm12` does not fit the unsigned 12-bit `UInt12` field.
    Immediate12OutOfRange(u32),
    /// The immediate-form shift must be `0` or `12` (`UInt12` `shift` argument).
    InvalidImmediateShift(u32),
    /// The register-form shift amount exceeds the legal range for its width.
    ShiftAmountOutOfRange { amount: u8, max: u8 },
    /// A raw word displacement does not fit the signed 26-bit field.
    BranchDisplacementOutOfRange(i32),
    /// A branch between two byte offsets does not fit a signed 26-bit field.
    BranchOutOfRange { from: usize, to: usize },
    /// A branch site is misaligned or outside the byte buffer.
    InvalidBranchSite { offset: usize, len: usize },
    /// A branch target is not on a 4-byte instruction boundary.
    MisalignedTarget(usize),
    /// No recorded branch fixup exists at the requested site.
    UnknownBranchSite(usize),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Immediate12OutOfRange(value) => {
                write!(f, "AArch64 imm12 {value:#x} exceeds 12-bit range")
            }
            Self::InvalidImmediateShift(shift) => {
                write!(f, "AArch64 immediate shift {shift} must be 0 or 12")
            }
            Self::ShiftAmountOutOfRange { amount, max } => {
                write!(f, "AArch64 register shift amount {amount} exceeds {max}")
            }
            Self::BranchDisplacementOutOfRange(words) => {
                write!(
                    f,
                    "AArch64 branch displacement {words} exceeds signed 26-bit range"
                )
            }
            Self::BranchOutOfRange { from, to } => write!(
                f,
                "AArch64 branch displacement from {from:#x} to {to:#x} exceeds signed 26-bit range"
            ),
            Self::InvalidBranchSite { offset, len } => {
                write!(
                    f,
                    "AArch64 branch site {offset:#x} invalid for buffer length {len}"
                )
            }
            Self::MisalignedTarget(target) => {
                write!(f, "AArch64 branch target {target:#x} is not 4-byte aligned")
            }
            Self::UnknownBranchSite(offset) => {
                write!(f, "no AArch64 branch fixup at site {offset:#x}")
            }
        }
    }
}

impl std::error::Error for EncodeError {}

/// Encode `ARM64Assembler::addSubtractImmediate` as a single instruction word.
///
/// `shift` must be `0` or `12` (the latter sets the `<< 12` bit). `imm12` must fit
/// in 12 unsigned bits. Register 31 encodes SP for both `rn` and `rd` in this
/// form (`S = 0`).
pub fn add_sub_imm_word(
    size: DataSize,
    op: AddOp,
    rd: Gpr,
    rn: Gpr,
    imm12: u32,
    shift: u32,
) -> Result<u32, EncodeError> {
    if imm12 > IMM12_MAX {
        return Err(EncodeError::Immediate12OutOfRange(imm12));
    }
    let shifted = match shift {
        0 => 0,
        12 => 1,
        other => return Err(EncodeError::InvalidImmediateShift(other)),
    };
    Ok(ADD_SUB_IMM_BASE
        | (size.sf() << 31)
        | (op.bit() << 30)
        | (shifted << 22)
        | (imm12 << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `ARM64Assembler::addSubtractShiftedRegister` as a single word.
///
/// `amount` is the 6-bit shift and must be `0..=31` for [`DataSize::W`] and
/// `0..=63` for [`DataSize::X`]. All three register fields use the zero register
/// for encoding 31 (this form cannot name SP).
pub fn add_sub_reg_word(
    size: DataSize,
    op: AddOp,
    rd: Gpr,
    rn: Gpr,
    rm: Gpr,
    shift: Shift,
    amount: u8,
) -> Result<u32, EncodeError> {
    let max = size.max_shift();
    if amount > max {
        return Err(EncodeError::ShiftAmountOutOfRange { amount, max });
    }
    Ok(ADD_SUB_REG_BASE
        | (size.sf() << 31)
        | (op.bit() << 30)
        | (shift.bits() << 22)
        | (u32::from(rm.code()) << 16)
        | (u32::from(amount) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `ARM64Assembler::unconditionalBranchRegister(BranchType_RET, rn)`.
///
/// Defaults to `lr` in WebKit; callers pass the return-address register
/// explicitly here.
#[must_use]
pub fn ret_word(rn: Gpr) -> u32 {
    BR_REG_BASE | (BR_REG_OPC_RET << 21) | (BR_REG_OP2 << 16) | (u32::from(rn.code()) << 5)
}

/// Encode `ARM64Assembler::unconditionalBranchImmediate`: `b`/`bl` with a
/// signed word-scaled displacement `imm26`.
pub fn branch_word(kind: BranchKind, imm26: i32) -> Result<u32, EncodeError> {
    if !(BRANCH_DISP_MIN..=BRANCH_DISP_MAX).contains(&imm26) {
        return Err(EncodeError::BranchDisplacementOutOfRange(imm26));
    }
    Ok(BR_IMM_BASE | (kind.bit() << 31) | ((imm26 as u32) & 0x03ff_ffff))
}

/// Patch a 4-byte `b`/`bl` instruction at `site_offset` in `bytes` so that it
/// branches to `target_offset`, following `ARM64Assembler::branchDisplacement`
/// (`(target - site) >> 2`).
///
/// Both offsets are byte offsets into the same buffer and must be 4-byte
/// aligned; the site plus its 4 instruction bytes must lie inside `bytes`. On
/// any error `bytes` is left unchanged. Returns the written word displacement.
pub fn patch_branch(
    bytes: &mut [u8],
    site_offset: usize,
    kind: BranchKind,
    target_offset: usize,
) -> Result<i32, EncodeError> {
    let end = site_offset
        .checked_add(4)
        .filter(|&end| end <= bytes.len())
        .filter(|_| site_offset.is_multiple_of(4))
        .ok_or(EncodeError::InvalidBranchSite {
            offset: site_offset,
            len: bytes.len(),
        })?;
    if !target_offset.is_multiple_of(4) {
        return Err(EncodeError::MisalignedTarget(target_offset));
    }
    let from = i64::try_from(site_offset).map_err(|_| EncodeError::BranchOutOfRange {
        from: site_offset,
        to: target_offset,
    })?;
    let to = i64::try_from(target_offset).map_err(|_| EncodeError::BranchOutOfRange {
        from: site_offset,
        to: target_offset,
    })?;
    let disp = (to - from) / 4;
    let imm26 = i32::try_from(disp).map_err(|_| EncodeError::BranchOutOfRange {
        from: site_offset,
        to: target_offset,
    })?;
    let word = branch_word(kind, imm26)?;
    bytes[site_offset..end].copy_from_slice(&word.to_le_bytes());
    Ok(imm26)
}

/// Minimal safe AArch64 instruction encoder following pinned
/// `assembler/ARM64Assembler.h` and `assembler/ARM64Registers.h`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AArch64Encoder {
    bytes: Vec<u8>,
    fixups: Vec<BranchFixup>,
}

impl AArch64Encoder {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: Vec::new(),
            fixups: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            fixups: Vec::new(),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Recorded branch fixups, in emission order.
    #[must_use]
    pub fn fixups(&self) -> &[BranchFixup] {
        &self.fixups
    }

    /// Append one little-endian instruction word and return its byte offset.
    fn emit_word(&mut self, word: u32) -> usize {
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(&word.to_le_bytes());
        offset
    }

    /// Emit `add rd, rn, #imm12` (optionally `, lsl #12`) and return its offset.
    pub fn add_imm(
        &mut self,
        size: DataSize,
        rd: Gpr,
        rn: Gpr,
        imm12: u32,
        shift: u32,
    ) -> Result<usize, EncodeError> {
        let word = add_sub_imm_word(size, AddOp::Add, rd, rn, imm12, shift)?;
        Ok(self.emit_word(word))
    }

    /// Emit `sub rd, rn, #imm12` (optionally `, lsl #12`) and return its offset.
    pub fn sub_imm(
        &mut self,
        size: DataSize,
        rd: Gpr,
        rn: Gpr,
        imm12: u32,
        shift: u32,
    ) -> Result<usize, EncodeError> {
        let word = add_sub_imm_word(size, AddOp::Sub, rd, rn, imm12, shift)?;
        Ok(self.emit_word(word))
    }

    /// Emit `add rd, rn, rm` shifted by `amount` and return its offset.
    #[allow(clippy::too_many_arguments)]
    pub fn add_reg(
        &mut self,
        size: DataSize,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
    ) -> Result<usize, EncodeError> {
        let word = add_sub_reg_word(size, AddOp::Add, rd, rn, rm, shift, amount)?;
        Ok(self.emit_word(word))
    }

    /// Emit `sub rd, rn, rm` shifted by `amount` and return its offset.
    #[allow(clippy::too_many_arguments)]
    pub fn sub_reg(
        &mut self,
        size: DataSize,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
    ) -> Result<usize, EncodeError> {
        let word = add_sub_reg_word(size, AddOp::Sub, rd, rn, rm, shift, amount)?;
        Ok(self.emit_word(word))
    }

    /// Emit `ret rn` and return its byte offset.
    pub fn ret(&mut self, rn: Gpr) -> usize {
        self.emit_word(ret_word(rn))
    }

    /// Emit `b`/`bl` with an explicit word displacement and return its offset.
    pub fn branch(&mut self, kind: BranchKind, imm26: i32) -> Result<usize, EncodeError> {
        let word = branch_word(kind, imm26)?;
        Ok(self.emit_word(word))
    }

    /// Emit a placeholder `b`/`bl` (displacement `0`), record a fixup, and return
    /// the branch instruction's byte offset.
    pub fn emit_branch_fixup(&mut self, kind: BranchKind) -> usize {
        let offset = self.emit_word(branch_word(kind, 0).expect("zero is in range"));
        self.fixups.push(BranchFixup {
            kind,
            site_offset: offset,
            target_offset: None,
        });
        offset
    }

    /// Link a recorded branch site to `target_offset`, writing the displacement
    /// and returning it. The buffer and fixup record are unchanged on error.
    pub fn link_branch(
        &mut self,
        site_offset: usize,
        target_offset: usize,
    ) -> Result<i32, EncodeError> {
        let index = self
            .fixups
            .iter()
            .position(|fixup| fixup.site_offset == site_offset)
            .ok_or(EncodeError::UnknownBranchSite(site_offset))?;
        let kind = self.fixups[index].kind;
        let disp = patch_branch(&mut self.bytes, site_offset, kind, target_offset)?;
        self.fixups[index].target_offset = Some(target_offset);
        Ok(disp)
    }
}
