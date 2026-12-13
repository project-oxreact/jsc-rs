// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,ARM64Registers.h,
//     AssemblerCommon.h}
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h (tryExtractShiftedImm)
// See src/wasm_arm64/WEBKIT-LICENSES for complete original notices and terms.

//! Safe, checked macOS ARM64 (AArch64) instruction encoders for the Wasm JIT.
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
//! - Logical operations ([`logical_shifted_reg_word`], [`logical_imm_word`]) mirror
//!   `logicalShiftedRegister` and `logicalImmediate`; [`LogicalImmediate`] ports
//!   `ARM64LogicalImmediate` from `assembler/AssemblerCommon.h`.
//! - Shifts ([`shift_imm_word`], [`shift_reg_word`]) mirror `lsl`/`lsr`/`asr` over
//!   `bitfield` and `dataProcessing2Source`.
//! - Comparison ([`compare_imm_word`], [`compare_reg_word`]) mirror `cmp`/`cmn` as
//!   `subs`/`adds` to the zero register; `tst` uses `ands` to the zero register.
//! - Conditional branches ([`cond_branch_word`]) mirror `conditionalBranchImmediate`
//!   with a signed 19-bit, word-scaled displacement.
//! - Register moves ([`mov_reg_word`]) mirror `ARM64Assembler::mov`, including the
//!   `sp`/`zr` aliases; move-wide immediates ([`move_wide_word`]) mirror
//!   `moveWideImediate`; [`AArch64Encoder::materialize_u32`] and
//!   [`AArch64Encoder::materialize_u64`] build constants from `movz`/`movk`.
//! - Load/store ([`load_store_unsigned_word`], [`load_store_unscaled_word`]) mirror
//!   `loadStoreRegisterUnsignedImmediate` and `loadStoreRegisterUnscaledImmediate`
//!   for GPRs.
//! - [`Label`] / [`AArch64Encoder::bind_label`] / [`AArch64Encoder::b_label`] /
//!   [`AArch64Encoder::b_cond_label`] / [`AArch64Encoder::resolve_labels`] provide
//!   forward and backward branch fixups with per-form (`imm26`/`imm19`) range
//!   checks, complementing the explicit-offset `emit_branch_fixup`/`link_branch`.
//!
//! This encoder is shared by the Wasm ARM64 backend. It only produces bytes
//! and link-time branch fixups; nothing here allocates executable memory or
//! runs native code.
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
/// construct one. `SP` and `ZR` are kept distinct (`31` vs WebKit's `0x3f`,
/// mirroring `ARM64Registers.h`) so that SP-sensitive forms such as `mov` select
/// the right alias, while [`Gpr::code`] masks both to the shared encoding `31`
/// exactly as `xOrZr`/`xOrSp` do.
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
    /// Stack pointer (`sp`, encoding `31`).
    pub const SP: Self = Self(31);
    /// Zero register (`zr`, WebKit's distinct `0x3f` alias of encoding `31`).
    pub const ZR: Self = Self(0x3f);

    /// Construct a numbered register `x0..x30` or `sp` from its 5-bit number,
    /// rejecting values above 31 (use [`Gpr::ZR`] for the zero register).
    #[must_use]
    pub const fn new(code: u8) -> Option<Self> {
        if code < 32 { Some(Self(code)) } else { None }
    }

    /// The 5-bit register number used in an instruction word.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0 & 31
    }

    /// Whether this is the stack pointer (`sp`).
    #[must_use]
    pub const fn is_sp(self) -> bool {
        self.0 == 31
    }

    /// Whether this is the zero register (`zr`).
    #[must_use]
    pub const fn is_zr(self) -> bool {
        self.0 == 0x3f
    }
}

impl fmt::Display for Gpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.0 {
            0x3f => "zr",
            31 => "sp",
            29 => "fp",
            30 => "lr",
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

/// The two PC-relative branch instruction forms handled by the encoders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BranchForm {
    /// `b`/`bl`, a signed 26-bit word displacement (`imm26`).
    Unconditional(BranchKind),
    /// `b.cond`, a signed 19-bit word displacement (`imm19`).
    Conditional(Condition),
    /// `cbz`/`cbnz`, a signed 19-bit word displacement (`imm19`).
    CompareAndBranch {
        size: DataSize,
        nonzero: bool,
        rt: Gpr,
    },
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
    /// A conditional-branch displacement does not fit the signed 19-bit field.
    CondBranchDisplacementOutOfRange(i32),
    /// The immediate cannot be represented by an AArch64 logical-immediate bitmask.
    LogicalImmediateNotEncodable(u64),
    /// The requested `movz`/`movn`/`movk` halfword index is outside the width.
    MoveWideHwOutOfRange { hw: u32, max: u32 },
    /// A load/store offset is negative, exceeds the field, or is out of range.
    MemOffsetOutOfRange(i64),
    /// A load/store offset is not a multiple of the access width.
    MemOffsetMisaligned { offset: i64, size: u8 },
    /// The instruction form is deliberately not encoded by this bounded backend.
    Unsupported(&'static str),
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
            Self::CondBranchDisplacementOutOfRange(words) => write!(
                f,
                "AArch64 conditional branch displacement {words} exceeds signed 19-bit range"
            ),
            Self::LogicalImmediateNotEncodable(value) => {
                write!(f, "AArch64 logical immediate {value:#x} is not encodable")
            }
            Self::MoveWideHwOutOfRange { hw, max } => {
                write!(f, "AArch64 move-wide halfword index {hw} exceeds {max}")
            }
            Self::MemOffsetOutOfRange(offset) => {
                write!(f, "AArch64 load/store offset {offset} is out of range")
            }
            Self::MemOffsetMisaligned { offset, size } => write!(
                f,
                "AArch64 load/store offset {offset} is not a multiple of {size} bytes"
            ),
            Self::Unsupported(reason) => {
                write!(f, "unsupported AArch64 encoding: {reason}")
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
    encode_add_sub_imm(size, op, false, rd, rn, imm12, shift)
}

/// `addSubtractImmediate` with an explicit `S` (set-flags) bit.
fn encode_add_sub_imm(
    size: DataSize,
    op: AddOp,
    set_flags: bool,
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
        | (u32::from(set_flags) << 29)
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
    encode_add_sub_reg(size, op, false, rd, rn, rm, (shift, amount))
}

/// `addSubtractShiftedRegister` with an explicit `S` (set-flags) bit.
fn encode_add_sub_reg(
    size: DataSize,
    op: AddOp,
    set_flags: bool,
    rd: Gpr,
    rn: Gpr,
    rm: Gpr,
    (shift, amount): (Shift, u8),
) -> Result<u32, EncodeError> {
    let max = size.max_shift();
    if amount > max {
        return Err(EncodeError::ShiftAmountOutOfRange { amount, max });
    }
    Ok(ADD_SUB_REG_BASE
        | (size.sf() << 31)
        | (op.bit() << 30)
        | (u32::from(set_flags) << 29)
        | (shift.bits() << 22)
        | (u32::from(rm.code()) << 16)
        | (u32::from(amount) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `addSubtractShiftedRegister` with an explicit `S` (set-flags) bit.
///
/// This is the public form used by callers that need the checked `ADDS`/`SUBS`
/// variants; the `S = 0` convenience form remains [`add_sub_reg_word`].
#[allow(clippy::too_many_arguments)]
pub fn add_sub_reg_flags_word(
    size: DataSize,
    op: AddOp,
    set_flags: bool,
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
        | (u32::from(set_flags) << 29)
        | (shift.bits() << 22)
        | (u32::from(rm.code()) << 16)
        | (u32::from(amount) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `addSubtractImmediate` with an explicit `S` (set-flags) bit.
#[allow(clippy::too_many_arguments)]
pub fn add_sub_imm_flags_word(
    size: DataSize,
    op: AddOp,
    set_flags: bool,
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
        | (u32::from(set_flags) << 29)
        | (shifted << 22)
        | (imm12 << 10)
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
    patch_branch_form(
        bytes,
        site_offset,
        BranchForm::Unconditional(kind),
        target_offset,
    )
}

/// Patch a recorded branch of either form at `site_offset` so that it targets
/// `target_offset`, returning the word displacement.
///
/// The site and target must be 4-byte aligned and lie inside `bytes`; the
/// displacement must fit `imm26` for [`BranchForm::Unconditional`] or `imm19`
/// for [`BranchForm::Conditional`]. On any error `bytes` is left unchanged.
pub fn patch_branch_form(
    bytes: &mut [u8],
    site_offset: usize,
    form: BranchForm,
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
    let imm = i32::try_from(disp).map_err(|_| EncodeError::BranchOutOfRange {
        from: site_offset,
        to: target_offset,
    })?;
    let word = match form {
        BranchForm::Unconditional(kind) => branch_word(kind, imm)?,
        BranchForm::Conditional(cond) => cond_branch_word(cond, imm)?,
        BranchForm::CompareAndBranch { size, nonzero, rt } => {
            compare_branch_word(size, nonzero, rt, imm)?
        }
    };
    bytes[site_offset..end].copy_from_slice(&word.to_le_bytes());
    Ok(imm)
}

/// An opaque, encoder-local label handle for forward and backward branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Label(usize);

impl Label {
    /// Encoder-local label index.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "label.{}", self.0)
    }
}

/// A recorded branch-to-label relocation awaiting [`AArch64Encoder::resolve_labels`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelRelocation {
    /// Target label.
    pub label: Label,
    /// Byte offset of the 4-byte branch instruction in the buffer.
    pub site_offset: usize,
    /// Branch instruction form written at [`Self::site_offset`].
    pub form: BranchForm,
}

/// Errors from label binding and resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelError {
    /// The label handle does not belong to this encoder.
    UnknownLabel(Label),
    /// The label was already bound to an offset.
    AlreadyBound(Label),
    /// The label was never bound before [`AArch64Encoder::resolve_labels`].
    Unbound(Label),
    /// A conditional branch was requested with an unconditional-only condition.
    InvalidCondition(Condition),
    /// A resolved displacement does not fit the target branch form.
    DisplacementOutOfRange {
        label: Label,
        site_offset: usize,
        target_offset: usize,
    },
}

impl fmt::Display for LabelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnknownLabel(label) => write!(f, "unknown {label}"),
            Self::AlreadyBound(label) => write!(f, "{label} is already bound"),
            Self::Unbound(label) => write!(f, "{label} was never bound"),
            Self::InvalidCondition(cond) => {
                write!(f, "invalid condition {cond:?} for a conditional branch")
            }
            Self::DisplacementOutOfRange {
                label,
                site_offset,
                target_offset,
            } => write!(
                f,
                "branch to {label} from {site_offset:#x} to {target_offset:#x} is out of range"
            ),
        }
    }
}

impl std::error::Error for LabelError {}

/// Minimal safe AArch64 instruction encoder following pinned
/// `assembler/ARM64Assembler.h` and `assembler/ARM64Registers.h`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AArch64Encoder {
    bytes: Vec<u8>,
    fixups: Vec<BranchFixup>,
    labels: Vec<Option<usize>>,
    label_relocs: Vec<LabelRelocation>,
}

impl AArch64Encoder {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: Vec::new(),
            fixups: Vec::new(),
            labels: Vec::new(),
            label_relocs: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            fixups: Vec::new(),
            labels: Vec::new(),
            label_relocs: Vec::new(),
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

    /// Append one already-encoded instruction word and return its byte offset.
    ///
    /// Callers that obtained `word` from a checked `*_word` helper can use this
    /// to control budget accounting and error ordering precisely. Passing an
    /// arbitrary word is the caller's responsibility.
    pub fn emit_instruction_word(&mut self, word: u32) -> usize {
        self.emit_word(word)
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

// ---------------------------------------------------------------------------
// Extended integer instruction set (Stage 8).
// ---------------------------------------------------------------------------

/// Logical operation (`LogicalOp` in `ARM64Assembler.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LogicalOp {
    /// Bitwise AND (`opc = 0b00`).
    And = 0,
    /// Bitwise OR (`opc = 0b01`).
    Orr = 1,
    /// Bitwise exclusive OR (`opc = 0b10`).
    Eor = 2,
    /// Bitwise AND setting flags (`opc = 0b11`).
    Ands = 3,
}

impl LogicalOp {
    /// The two `opc` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// ARM64 condition code (`Condition` in `ARM64Assembler.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Condition {
    Eq = 0,
    Ne = 1,
    /// Carry set / unsigned higher or same (`HS`, alias `CS`).
    Hs = 2,
    /// Carry clear / unsigned lower (`LO`, alias `CC`).
    Lo = 3,
    /// Minus / negative (`MI`).
    Mi = 4,
    /// Plus / positive or zero (`PL`).
    Pl = 5,
    /// Overflow set (`VS`).
    Vs = 6,
    /// Overflow clear (`VC`).
    Vc = 7,
    /// Unsigned higher (`HI`).
    Hi = 8,
    /// Unsigned lower or same (`LS`).
    Ls = 9,
    /// Signed greater than or equal (`GE`).
    Ge = 10,
    /// Signed less than (`LT`).
    Lt = 11,
    /// Signed greater than (`GT`).
    Gt = 12,
    /// Signed less than or equal (`LE`).
    Le = 13,
    /// Always (unconditional, `AL`).
    Al = 14,
}

impl Condition {
    /// The four `cond` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }

    /// Invert a condition by flipping the low bit (`ARM64Assembler::invert`).
    /// Returns `None` for [`Condition::Al`], which has no inverse.
    #[must_use]
    pub const fn invert(self) -> Option<Self> {
        match self {
            Self::Al => None,
            other => Self::from_bits(other as u8 ^ 1),
        }
    }

    /// Decode a 4-bit condition code.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        Some(match bits & 0xf {
            0 => Self::Eq,
            1 => Self::Ne,
            2 => Self::Hs,
            3 => Self::Lo,
            4 => Self::Mi,
            5 => Self::Pl,
            6 => Self::Vs,
            7 => Self::Vc,
            8 => Self::Hi,
            9 => Self::Ls,
            10 => Self::Ge,
            11 => Self::Lt,
            12 => Self::Gt,
            13 => Self::Le,
            14 => Self::Al,
            _ => return None,
        })
    }
}

/// Move-wide operation (`MoveWideOp` in `ARM64Assembler.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MoveWideOp {
    /// `MOVN` (`opc = 0b00`).
    Movn = 0,
    /// `MOVZ` (`opc = 0b10`).
    Movz = 2,
    /// `MOVK` (`opc = 0b11`).
    Movk = 3,
}

impl MoveWideOp {
    /// The two `opc` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// Access width for a GPR load/store (`MemOpSize` with `V = 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MemSize {
    /// 8-bit byte access (`size = 0`).
    B = 0,
    /// 16-bit halfword access (`size = 1`).
    H = 1,
    /// 32-bit word access (`size = 2`).
    W = 2,
    /// 64-bit doubleword access (`size = 3`).
    X = 3,
}

impl MemSize {
    /// Access width in bytes.
    #[must_use]
    pub const fn bytes(self) -> u8 {
        1 << (self as u8)
    }

    /// Base-2 logarithm of the access width, used to scale unsigned offsets.
    #[must_use]
    pub const fn shift(self) -> u8 {
        self as u8
    }

    /// The two `size` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// Load or store direction for the plain GPR forms (`MemOp` with `opc < 2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MemOp {
    /// Store (`opc = 0b00`).
    Store = 0,
    /// Load, zero-extending into the destination register (`opc = 0b01`).
    Load = 1,
    /// Load and sign-extend to 32 bits (`opc = 0b10`; for a 32-bit access this
    /// is the `ldrsw` form that sign-extends to 64 bits).
    LoadSigned = 2,
    /// Load and sign-extend to 64 bits (`opc = 0b11`; byte and halfword only).
    LoadSignedTo64 = 3,
}

impl MemOp {
    /// The two `opc` encoding bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// Inclusive bounds of a conditional-branch displacement, in instructions.
pub const COND_BRANCH_DISP_MIN: i32 = -(1 << 18);
pub const COND_BRANCH_DISP_MAX: i32 = (1 << 18) - 1;

/// Range of the 9-bit signed unscaled load/store offset.
pub const IMM9_MIN: i32 = -256;
pub const IMM9_MAX: i32 = 255;

const LOGICAL_SHIFTED_REG_BASE: u32 = 0x0a00_0000;
const LOGICAL_IMM_BASE: u32 = 0x1200_0000;
const BITFIELD_BASE: u32 = 0x1300_0000;
const DATA_PROC_2SOURCE_BASE: u32 = 0x1ac0_0000;
const DATA_PROC_3SOURCE_BASE: u32 = 0x1b00_0000;
const DATA_OP3_MADD: u32 = 0;
const DATA_OP3_SMADDL: u32 = 2;
const COND_BRANCH_BASE: u32 = 0x5400_0000;
const MOVE_WIDE_BASE: u32 = 0x1280_0000;
const LOAD_STORE_UNSIGNED_BASE: u32 = 0x3900_0000;
const LOAD_STORE_UNSCALED_BASE: u32 = 0x3800_0000;

/// `NOP` (`hint #0`), also the `mov zr, sp` no-op form of `mov`.
pub const NOP: u32 = 0xd503_201f;

/// Base opcode for `BRK` (`ARM64Assembler::brk`).
const BRK_BASE: u32 = 0xd420_0000;

/// `BRK #imm16` (`ARM64Assembler::brk`).
#[must_use]
pub const fn brk_word(imm16: u16) -> u32 {
    BRK_BASE | ((imm16 as u32) << 5)
}

/// Base opcode for the data-processing 2-source `UDIV`/`SDIV` forms
/// (`ARM64Assembler::dataProcessing2Source` with `opcode = 0b00001x`).
const DIVIDE_BASE: u32 = 0x1ac0_0800;

/// `udiv`/`sdiv rd, rn, rm`.
///
/// `signed` selects `SDIV` (`opcode = 0b000011`) over `UDIV`
/// (`opcode = 0b000010`), matching `ARM64Assembler.h`.
#[must_use]
pub fn divide_word(size: DataSize, signed: bool, rd: Gpr, rn: Gpr, rm: Gpr) -> u32 {
    DIVIDE_BASE
        | (size.sf() << 31)
        | (u32::from(signed) << 10)
        | (u32::from(rm.code()) << 16)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code())
}

/// A validated AArch64 logical-immediate bitmask (`ARM64LogicalImmediate` in
/// `assembler/AssemblerCommon.h`), encoded as `N:immr:imms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LogicalImmediate {
    encoded: u16,
}

impl LogicalImmediate {
    /// Encode a 32-bit bitmask immediate, rejecting `0` and `0xffff_ffff`.
    #[must_use]
    pub fn create32(value: u32) -> Option<Self> {
        if value == 0 || value == u32::MAX {
            return None;
        }
        let wide = u64::from(value);
        if let Some((hsb, lsb, inverted)) = find_bit_range(wide, 32) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 32,
            )));
        }
        if (value & 0xffff) != (value >> 16) {
            return None;
        }
        let value = value & 0xffff;
        if let Some((hsb, lsb, inverted)) = find_bit_range(u64::from(value), 16) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 16,
            )));
        }
        if (value & 0xff) != (value >> 8) {
            return None;
        }
        let value = value & 0xff;
        if let Some((hsb, lsb, inverted)) = find_bit_range(u64::from(value), 8) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 8,
            )));
        }
        if (value & 0xf) != (value >> 4) {
            return None;
        }
        let value = value & 0xf;
        if let Some((hsb, lsb, inverted)) = find_bit_range(u64::from(value), 4) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 4,
            )));
        }
        if (value & 0x3) != (value >> 2) {
            return None;
        }
        let value = value & 0x3;
        if let Some((hsb, lsb, inverted)) = find_bit_range(u64::from(value), 2) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 2,
            )));
        }
        None
    }

    /// Encode a 64-bit bitmask immediate, rejecting `0` and `u64::MAX`.
    #[must_use]
    pub fn create64(value: u64) -> Option<Self> {
        if value == 0 || value == u64::MAX {
            return None;
        }
        if let Some((hsb, lsb, inverted)) = find_bit_range(value, 64) {
            return Some(Self::from_encoded(encode_logical_immediate(
                hsb, lsb, inverted, 64,
            )));
        }
        if (value as u32) == ((value >> 32) as u32) {
            return Self::create32(value as u32);
        }
        None
    }

    const fn from_encoded(raw: u32) -> Self {
        Self {
            encoded: raw as u16,
        }
    }

    /// The packed `N:immr:imms` field (`N` in bit 12).
    #[must_use]
    pub const fn encoded(self) -> u32 {
        self.encoded as u32
    }

    /// Whether this is a 64-bit pattern (`N = 1`).
    #[must_use]
    pub const fn is_64bit(self) -> bool {
        self.encoded & 0x1000 != 0
    }
}

/// Bits `hsb..0` set, matching `ARM64LogicalImmediate::mask`.
fn mask_below(hsb: u32) -> u64 {
    if hsb >= 63 {
        u64::MAX
    } else {
        u64::MAX >> (63 - hsb)
    }
}

/// Index of the highest set bit of a non-zero value (`highestSetBit`).
fn highest_set_bit(value: u64) -> u32 {
    63 - value.leading_zeros()
}

/// Locate a contiguous bit range per `ARM64LogicalImmediate::findBitRange`.
fn find_bit_range(value: u64, width: u32) -> Option<(u32, u32, bool)> {
    let full = mask_below(width - 1);
    if value == 0 || value == full || (value & !full) != 0 {
        return None;
    }
    let mut value = value;
    let inverted = (value & (1u64 << (width - 1))) != 0;
    if inverted {
        value ^= full;
    }
    let hsb = highest_set_bit(value);
    value ^= mask_below(hsb);
    if value == 0 {
        return Some((hsb, 0, inverted));
    }
    let mut lsb = highest_set_bit(value);
    value ^= mask_below(lsb);
    if value == 0 {
        lsb += 1;
        return Some((hsb, lsb, inverted));
    }
    None
}

/// Pack `N:immr:imms` per `ARM64LogicalImmediate::encodeLogicalImmediate`.
fn encode_logical_immediate(hsb: u32, lsb: u32, inverted: bool, width: u32) -> u32 {
    let (imm_n, base_imms) = if width == 64 {
        (1, 0)
    } else {
        (0, 63 & !(width + width - 1))
    };
    let (immr, imms) = if inverted {
        let immr = (width - 1) - hsb;
        let imms = base_imms | ((width - ((hsb - lsb) + 1)) - 1);
        (immr, imms)
    } else {
        let immr = (width - lsb) & (width - 1);
        let imms = base_imms | (hsb - lsb);
        (immr, imms)
    };
    (imm_n << 12) | (immr << 6) | imms
}

/// Encode `ARM64Assembler::logicalShiftedRegister`.
///
/// `negate` sets `N`, giving `BIC`/`ORN`/`EON` when combined with the matching
/// [`LogicalOp`]. All register fields use the zero register for encoding 31.
#[allow(clippy::too_many_arguments)]
pub fn logical_shifted_reg_word(
    size: DataSize,
    op: LogicalOp,
    rd: Gpr,
    rn: Gpr,
    rm: Gpr,
    shift: Shift,
    amount: u8,
    negate: bool,
) -> Result<u32, EncodeError> {
    let max = size.max_shift();
    if amount > max {
        return Err(EncodeError::ShiftAmountOutOfRange { amount, max });
    }
    Ok(LOGICAL_SHIFTED_REG_BASE
        | (size.sf() << 31)
        | (op.bits() << 29)
        | (shift.bits() << 22)
        | (u32::from(negate) << 21)
        | (u32::from(rm.code()) << 16)
        | (u32::from(amount) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `ARM64Assembler::logicalImmediate`.
pub fn logical_imm_word(
    size: DataSize,
    op: LogicalOp,
    rd: Gpr,
    rn: Gpr,
    imm: LogicalImmediate,
) -> Result<u32, EncodeError> {
    if size == DataSize::W && imm.is_64bit() {
        return Err(EncodeError::Unsupported(
            "64-bit logical immediate used with a 32-bit operation",
        ));
    }
    Ok(LOGICAL_IMM_BASE
        | (size.sf() << 31)
        | (op.bits() << 29)
        | (imm.encoded() << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode one bitfield instruction (`ubfm`/`sbfm`/`bfm`, `ARM64Assembler::bitfield`).
///
/// `opc` is 0 for `SBFM`, 1 for `BFM`, and 2 for `UBFM`.
pub fn bitfield_word(
    size: DataSize,
    opc: u32,
    rd: Gpr,
    rn: Gpr,
    immr: u32,
    imms: u32,
) -> Result<u32, EncodeError> {
    let limit = u32::from(size.max_shift());
    if opc > 3 {
        return Err(EncodeError::Unsupported("bitfield opc out of range"));
    }
    if immr > limit || imms > limit {
        return Err(EncodeError::Unsupported("bitfield immr/imms out of range"));
    }
    let imm_n = size.sf();
    Ok(BITFIELD_BASE
        | (size.sf() << 31)
        | (opc << 29)
        | (imm_n << 22)
        | (immr << 16)
        | (imms << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `ARM64Assembler::dataProcessing3Source` for `MADD`/`MSUB`-style forms:
/// `rd = ra + rn * rm` (`MADD`) when `sub == false`, or `rd = ra - rn * rm`
/// (`MSUB`) when `sub == true`, with the `S` field fixed to zero.
#[allow(clippy::too_many_arguments)]
pub fn madd_msub_word(size: DataSize, rd: Gpr, rn: Gpr, rm: Gpr, ra: Gpr, sub: bool) -> u32 {
    let opcode = if sub {
        DATA_OP3_MADD + 1
    } else {
        DATA_OP3_MADD
    };
    data_processing_3source(size, opcode, rd, rn, rm, ra)
}

/// `dataProcessing3Source`: `sf op54 op31 Rm op0 Ra Rn Rd`.
fn data_processing_3source(size: DataSize, opcode: u32, rd: Gpr, rn: Gpr, rm: Gpr, ra: Gpr) -> u32 {
    let op54 = opcode >> 4;
    let op31 = (opcode >> 1) & 7;
    let op0 = opcode & 1;
    DATA_PROC_3SOURCE_BASE
        | (size.sf() << 31)
        | (op54 << 29)
        | (op31 << 21)
        | (u32::from(rm.code()) << 16)
        | (op0 << 15)
        | (u32::from(ra.code()) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code())
}

/// Encode `madd rd, rn, rm, ra` (`rd = ra + rn * rm`).
#[must_use]
pub fn madd_word(size: DataSize, rd: Gpr, rn: Gpr, rm: Gpr, ra: Gpr) -> u32 {
    madd_msub_word(size, rd, rn, rm, ra, false)
}

/// Encode `mul rd, rn, rm` (`madd rd, rn, rm, xzr`).
#[must_use]
pub fn mul_word(size: DataSize, rd: Gpr, rn: Gpr, rm: Gpr) -> u32 {
    madd_word(size, rd, rn, rm, Gpr::ZR)
}

/// Encode `smull xd, wn, wm` (`smaddl xd, wn, wm, xzr`): the signed 64-bit
/// product of two 32-bit registers.
#[must_use]
pub fn smull_word(rd: Gpr, rn: Gpr, rm: Gpr) -> u32 {
    data_processing_3source(DataSize::X, DATA_OP3_SMADDL, rd, rn, rm, Gpr::ZR)
}

/// Encode `sxtw xd, wn` (`sbfm xd, xn, #0, #31`), sign-extending a 32-bit value.
pub fn sxtw_word(rd: Gpr, rn: Gpr) -> Result<u32, EncodeError> {
    bitfield_word(DataSize::X, 0, rd, rn, 0, 31)
}

/// Encode a shift-by-immediate (`lsl`/`lsr`/`asr`, `ARM64Assembler::lsl`/`lsr`/`asr`).
///
/// `LSL` and `LSR` use `UBFM`; `ASR` uses `SBFM`. The amount must be less than
/// the register width.
pub fn shift_imm_word(
    size: DataSize,
    shift: Shift,
    rd: Gpr,
    rn: Gpr,
    amount: u32,
) -> Result<u32, EncodeError> {
    let width = u32::from(size.max_shift()) + 1;
    if amount >= width {
        return Err(EncodeError::ShiftAmountOutOfRange {
            amount: amount as u8,
            max: (width - 1) as u8,
        });
    }
    match shift {
        Shift::Lsl => bitfield_word(
            size,
            2,
            rd,
            rn,
            (width - amount) & (width - 1),
            width - 1 - amount,
        ),
        Shift::Lsr => bitfield_word(size, 2, rd, rn, amount, width - 1),
        Shift::Asr => bitfield_word(size, 0, rd, rn, amount, width - 1),
    }
}

/// Encode a shift-by-register (`lslv`/`lsrv`/`asrv`, `ARM64Assembler::dataProcessing2Source`).
pub fn shift_reg_word(
    size: DataSize,
    shift: Shift,
    rd: Gpr,
    rn: Gpr,
    rm: Gpr,
) -> Result<u32, EncodeError> {
    let opcode = match shift {
        Shift::Lsl => 8,
        Shift::Lsr => 9,
        Shift::Asr => 10,
    };
    Ok(DATA_PROC_2SOURCE_BASE
        | (size.sf() << 31)
        | (u32::from(rm.code()) << 16)
        | (opcode << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rd.code()))
}

/// Encode `cmp`/`cmn` against an immediate (`subs`/`adds` to the zero register).
pub fn compare_imm_word(
    size: DataSize,
    op: AddOp,
    rn: Gpr,
    imm12: u32,
    shift: u32,
) -> Result<u32, EncodeError> {
    encode_add_sub_imm(size, op, true, Gpr::ZR, rn, imm12, shift)
}

/// Encode `cmp`/`cmn` against a shifted register (`subs`/`adds` to `zr`).
pub fn compare_reg_word(
    size: DataSize,
    op: AddOp,
    rn: Gpr,
    rm: Gpr,
    shift: Shift,
    amount: u8,
) -> Result<u32, EncodeError> {
    encode_add_sub_reg(size, op, true, Gpr::ZR, rn, rm, (shift, amount))
}

/// Encode `b.cond` (`ARM64Assembler::conditionalBranchImmediate`) with a signed
/// word-scaled `imm19`.
pub fn cond_branch_word(cond: Condition, imm19: i32) -> Result<u32, EncodeError> {
    if !(COND_BRANCH_DISP_MIN..=COND_BRANCH_DISP_MAX).contains(&imm19) {
        return Err(EncodeError::CondBranchDisplacementOutOfRange(imm19));
    }
    if cond == Condition::Al {
        return Err(EncodeError::Unsupported(
            "b.al is not a valid conditional branch (use b)",
        ));
    }
    Ok(COND_BRANCH_BASE | (((imm19 as u32) & 0x7ffff) << 5) | cond.bits())
}

/// Encode `cbz`/`cbnz` (`ARM64Assembler::compareAndBranchImmediate`) with a
/// signed word-scaled `imm19`.
pub fn compare_branch_word(
    size: DataSize,
    nonzero: bool,
    rt: Gpr,
    imm19: i32,
) -> Result<u32, EncodeError> {
    if !(COND_BRANCH_DISP_MIN..=COND_BRANCH_DISP_MAX).contains(&imm19) {
        return Err(EncodeError::CondBranchDisplacementOutOfRange(imm19));
    }
    let base = if nonzero { 0x3500_0000 } else { 0x3400_0000 };
    Ok(base | (size.sf() << 31) | (((imm19 as u32) & 0x7ffff) << 5) | u32::from(rt.code()))
}

/// Encode `cset rd, cond` (`csinc rd, zr, zr, invert(cond)`), producing 0/1.
pub fn cset_word(size: DataSize, dst: Gpr, condition: Condition) -> Result<u32, EncodeError> {
    let inverted = condition
        .invert()
        .ok_or(EncodeError::Unsupported("cset with the AL condition"))?;
    // conditionalSelect: op = 0, S = 0, rm = zr, rn = zr, op2 = 1 (increment).
    Ok(0x1a80_0000
        | (size.sf() << 31)
        | (31 << 16)
        | (inverted.bits() << 12)
        | (1 << 10)
        | (31 << 5)
        | u32::from(dst.code()))
}

/// Encode `ARM64Assembler::moveWideImediate` (`movn`/`movz`/`movk`).
pub fn move_wide_word(
    size: DataSize,
    op: MoveWideOp,
    hw: u32,
    imm16: u16,
    rd: Gpr,
) -> Result<u32, EncodeError> {
    let max = if size == DataSize::X { 4 } else { 2 };
    if hw >= max {
        return Err(EncodeError::MoveWideHwOutOfRange { hw, max });
    }
    Ok(MOVE_WIDE_BASE
        | (size.sf() << 31)
        | (op.bits() << 29)
        | (hw << 21)
        | (u32::from(imm16) << 5)
        | u32::from(rd.code()))
}

/// Encode `mov rd, rm` (`ARM64Assembler::mov`), handling SP and `zr` aliases
/// exactly as upstream: `and`/`nop`/`add #0`/`orr` depending on the operands.
#[must_use]
pub fn mov_reg_word(size: DataSize, rd: Gpr, rm: Gpr) -> u32 {
    let is_sp = Gpr::is_sp;
    let is_zr = Gpr::is_zr;
    if is_sp(rd) && is_zr(rm) {
        // `and rd, rm, #1` sets bit 0 into SP; the immediate is always encodable.
        let imm = LogicalImmediate::create32(1).expect("1 is a valid logical immediate");
        return logical_imm_word(size, LogicalOp::And, rd, rm, imm)
            .expect("valid logical immediate");
    }
    if is_zr(rd) && is_sp(rm) {
        return NOP;
    }
    if is_sp(rd) || is_sp(rm) {
        return add_sub_imm_word(size, AddOp::Add, rd, rm, 0, 0).expect("zero immediate is valid");
    }
    logical_shifted_reg_word(size, LogicalOp::Orr, rd, Gpr::ZR, rm, Shift::Lsl, 0, false)
        .expect("zero shift is valid")
}

/// Encode a plain GPR load/store with an unsigned scaled immediate
/// (`loadStoreRegisterUnsignedImmediate`, `V = 0`).
///
/// `offset_bytes` must be non-negative, a multiple of the access width, and
/// within `0..=(0xfff * width)`.
pub fn load_store_unsigned_word(
    size: MemSize,
    op: MemOp,
    rt: Gpr,
    rn: Gpr,
    offset_bytes: i64,
) -> Result<u32, EncodeError> {
    let width = i64::from(size.bytes());
    if offset_bytes < 0 || offset_bytes % width != 0 {
        return Err(EncodeError::MemOffsetMisaligned {
            offset: offset_bytes,
            size: size.bytes(),
        });
    }
    let scaled = offset_bytes / width;
    if scaled > i64::from(IMM12_MAX) {
        return Err(EncodeError::MemOffsetOutOfRange(offset_bytes));
    }
    Ok(LOAD_STORE_UNSIGNED_BASE
        | (size.bits() << 30)
        | (op.bits() << 22)
        | ((scaled as u32) << 10)
        | (u32::from(rn.code()) << 5)
        | u32::from(rt.code()))
}

/// Encode a plain GPR load/store with a signed unscaled 9-bit immediate
/// (`loadStoreRegisterUnscaledImmediate`, `V = 0`).
pub fn load_store_unscaled_word(
    size: MemSize,
    op: MemOp,
    rt: Gpr,
    rn: Gpr,
    offset_bytes: i32,
) -> Result<u32, EncodeError> {
    if !(IMM9_MIN..=IMM9_MAX).contains(&offset_bytes) {
        return Err(EncodeError::MemOffsetOutOfRange(i64::from(offset_bytes)));
    }
    Ok(LOAD_STORE_UNSCALED_BASE
        | (size.bits() << 30)
        | (op.bits() << 22)
        | (((offset_bytes as u32) & 0x1ff) << 12)
        | (u32::from(rn.code()) << 5)
        | u32::from(rt.code()))
}

/// A validated `add`/`sub` immediate operand, mirroring
/// `MacroAssemblerARM64::tryExtractShiftedImm`: `imm12`, optional `lsl #12`, and
/// whether the operation should be inverted (`add` becomes `sub` and vice versa).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShiftedImm {
    pub imm12: u32,
    pub shift: u32,
    pub inverted: bool,
}

impl ShiftedImm {
    /// Decompose a 32-bit immediate into `+/- (imm12 << shift)` when possible,
    /// mirroring `MacroAssemblerARM64::tryExtractShiftedImm` (signed arithmetic
    /// shift and negation).
    #[must_use]
    pub fn from_i32(value: i32) -> Option<Self> {
        let fits = |candidate: i32| (0..=IMM12_MAX as i32).contains(&candidate);
        if fits(value) {
            return Some(Self {
                imm12: value as u32,
                shift: 0,
                inverted: false,
            });
        }
        let negated = value.wrapping_neg();
        if fits(negated) {
            return Some(Self {
                imm12: negated as u32,
                shift: 0,
                inverted: true,
            });
        }
        let shifted = value >> 12;
        if (i64::from(shifted) << 12) == i64::from(value) {
            if fits(shifted) {
                return Some(Self {
                    imm12: shifted as u32,
                    shift: 12,
                    inverted: false,
                });
            }
            let negated_shifted = shifted.wrapping_neg();
            if fits(negated_shifted) {
                return Some(Self {
                    imm12: negated_shifted as u32,
                    shift: 12,
                    inverted: true,
                });
            }
        }
        None
    }
}

impl AArch64Encoder {
    /// Emit a logical shifted-register instruction and return its offset.
    #[allow(clippy::too_many_arguments)]
    pub fn logical_shifted(
        &mut self,
        size: DataSize,
        op: LogicalOp,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
        negate: bool,
    ) -> Result<usize, EncodeError> {
        let word = logical_shifted_reg_word(size, op, rd, rn, rm, shift, amount, negate)?;
        Ok(self.emit_word(word))
    }

    /// Emit a logical-immediate instruction and return its offset.
    pub fn logical_imm(
        &mut self,
        size: DataSize,
        op: LogicalOp,
        rd: Gpr,
        rn: Gpr,
        imm: LogicalImmediate,
    ) -> Result<usize, EncodeError> {
        let word = logical_imm_word(size, op, rd, rn, imm)?;
        Ok(self.emit_word(word))
    }

    /// Emit a shift-by-immediate instruction and return its offset.
    pub fn shift_imm(
        &mut self,
        size: DataSize,
        shift: Shift,
        rd: Gpr,
        rn: Gpr,
        amount: u32,
    ) -> Result<usize, EncodeError> {
        let word = shift_imm_word(size, shift, rd, rn, amount)?;
        Ok(self.emit_word(word))
    }

    /// Emit a shift-by-register instruction and return its offset.
    pub fn shift_reg(
        &mut self,
        size: DataSize,
        shift: Shift,
        rd: Gpr,
        rn: Gpr,
        rm: Gpr,
    ) -> Result<usize, EncodeError> {
        let word = shift_reg_word(size, shift, rd, rn, rm)?;
        Ok(self.emit_word(word))
    }

    /// Emit `mul rd, rn, rm` (`madd rd, rn, rm, xzr`) and return its offset.
    pub fn mul(&mut self, size: DataSize, rd: Gpr, rn: Gpr, rm: Gpr) -> usize {
        self.emit_word(mul_word(size, rd, rn, rm))
    }

    /// Emit `udiv`/`sdiv rd, rn, rm` and return its offset.
    pub fn divide(&mut self, size: DataSize, signed: bool, rd: Gpr, rn: Gpr, rm: Gpr) -> usize {
        self.emit_word(divide_word(size, signed, rd, rn, rm))
    }

    /// Emit `brk #imm16` and return its offset.
    pub fn brk(&mut self, imm16: u16) -> usize {
        self.emit_word(brk_word(imm16))
    }

    /// Emit `madd rd, rn, rm, ra` and return its offset.
    pub fn madd(&mut self, size: DataSize, rd: Gpr, rn: Gpr, rm: Gpr, ra: Gpr) -> usize {
        self.emit_word(madd_word(size, rd, rn, rm, ra))
    }

    /// Emit `smull rd, rn, rm` and return its offset.
    pub fn smull(&mut self, rd: Gpr, rn: Gpr, rm: Gpr) -> usize {
        self.emit_word(smull_word(rd, rn, rm))
    }

    /// Emit `sxtw rd, rn` and return its offset.
    pub fn sxtw(&mut self, rd: Gpr, rn: Gpr) -> Result<usize, EncodeError> {
        let word = sxtw_word(rd, rn)?;
        Ok(self.emit_word(word))
    }

    /// Emit `cmp rn, #imm12` (`subs zr, rn, #imm12`) and return its offset.
    pub fn cmp_imm(
        &mut self,
        size: DataSize,
        rn: Gpr,
        imm12: u32,
        shift: u32,
    ) -> Result<usize, EncodeError> {
        let word = compare_imm_word(size, AddOp::Sub, rn, imm12, shift)?;
        Ok(self.emit_word(word))
    }

    /// Emit `cmp rn, rm` (`subs zr, rn, rm`) and return its offset.
    pub fn cmp_reg(
        &mut self,
        size: DataSize,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
    ) -> Result<usize, EncodeError> {
        let word = compare_reg_word(size, AddOp::Sub, rn, rm, shift, amount)?;
        Ok(self.emit_word(word))
    }

    /// Emit `cmn rn, #imm12` (`adds zr, rn, #imm12`) and return its offset.
    pub fn cmn_imm(
        &mut self,
        size: DataSize,
        rn: Gpr,
        imm12: u32,
        shift: u32,
    ) -> Result<usize, EncodeError> {
        let word = compare_imm_word(size, AddOp::Add, rn, imm12, shift)?;
        Ok(self.emit_word(word))
    }

    /// Emit `cmn rn, rm` (`adds zr, rn, rm`) and return its offset.
    pub fn cmn_reg(
        &mut self,
        size: DataSize,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
    ) -> Result<usize, EncodeError> {
        let word = compare_reg_word(size, AddOp::Add, rn, rm, shift, amount)?;
        Ok(self.emit_word(word))
    }

    /// Emit `tst rn, rm` (`ands zr, rn, rm`) and return its offset.
    pub fn tst_reg(
        &mut self,
        size: DataSize,
        rn: Gpr,
        rm: Gpr,
        shift: Shift,
        amount: u8,
    ) -> Result<usize, EncodeError> {
        let word =
            logical_shifted_reg_word(size, LogicalOp::Ands, Gpr::ZR, rn, rm, shift, amount, false)?;
        Ok(self.emit_word(word))
    }

    /// Emit `b.cond` with an explicit word displacement and return its offset.
    pub fn b_cond(&mut self, cond: Condition, imm19: i32) -> Result<usize, EncodeError> {
        let word = cond_branch_word(cond, imm19)?;
        Ok(self.emit_word(word))
    }

    /// Emit `mov rd, rm` and return its offset.
    pub fn mov_reg(&mut self, size: DataSize, rd: Gpr, rm: Gpr) -> usize {
        self.emit_word(mov_reg_word(size, rd, rm))
    }

    /// Emit `movn`/`movz`/`movk` and return its offset.
    pub fn move_wide(
        &mut self,
        size: DataSize,
        op: MoveWideOp,
        hw: u32,
        imm16: u16,
        rd: Gpr,
    ) -> Result<usize, EncodeError> {
        let word = move_wide_word(size, op, hw, imm16, rd)?;
        Ok(self.emit_word(word))
    }

    /// Emit an unsigned-offset load/store and return its offset.
    pub fn load_store_unsigned(
        &mut self,
        size: MemSize,
        op: MemOp,
        rt: Gpr,
        rn: Gpr,
        offset_bytes: i64,
    ) -> Result<usize, EncodeError> {
        let word = load_store_unsigned_word(size, op, rt, rn, offset_bytes)?;
        Ok(self.emit_word(word))
    }

    /// Emit an unscaled-offset load/store and return its offset.
    pub fn load_store_unscaled(
        &mut self,
        size: MemSize,
        op: MemOp,
        rt: Gpr,
        rn: Gpr,
        offset_bytes: i32,
    ) -> Result<usize, EncodeError> {
        let word = load_store_unscaled_word(size, op, rt, rn, offset_bytes)?;
        Ok(self.emit_word(word))
    }

    /// Materialize a 32-bit immediate into `rd` using `movz`/`movn` plus `movk`.
    ///
    /// Returns the number of instructions emitted (1 or 2). The destination is
    /// left with bits 32..63 cleared, matching a `W`-register write.
    pub fn materialize_u32(&mut self, value: u32, rd: Gpr) -> usize {
        let low = (value & 0xffff) as u16;
        let high = (value >> 16) as u16;
        if high == 0 {
            self.emit_word(
                move_wide_word(DataSize::W, MoveWideOp::Movz, 0, low, rd).expect("hw 0 < 2"),
            );
            return 1;
        }
        self.emit_word(
            move_wide_word(DataSize::W, MoveWideOp::Movz, 0, low, rd).expect("hw 0 < 2"),
        );
        self.emit_word(
            move_wide_word(DataSize::W, MoveWideOp::Movk, 1, high, rd).expect("hw 1 < 2"),
        );
        2
    }

    /// Materialize a 64-bit immediate into `rd` using `movz` plus `movk`.
    ///
    /// Emits at most four instructions. The lowest non-zero halfword becomes a
    /// `movz` and the remaining non-zero halfwords become `movk`, so every word
    /// is directly encodable and the final value is exact.
    pub fn materialize_u64(&mut self, value: u64, rd: Gpr) -> usize {
        let chunks: [u16; 4] = [
            (value & 0xffff) as u16,
            ((value >> 16) & 0xffff) as u16,
            ((value >> 32) & 0xffff) as u16,
            ((value >> 48) & 0xffff) as u16,
        ];
        let first = chunks.iter().position(|&c| c != 0);
        let Some(first) = first else {
            self.emit_word(
                move_wide_word(DataSize::X, MoveWideOp::Movz, 0, 0, rd).expect("hw 0 < 4"),
            );
            return 1;
        };
        self.emit_word(
            move_wide_word(
                DataSize::X,
                MoveWideOp::Movz,
                first as u32,
                chunks[first],
                rd,
            )
            .expect("hw < 4"),
        );
        let mut count = 1;
        for (index, &chunk) in chunks.iter().enumerate().skip(first + 1) {
            if chunk != 0 {
                self.emit_word(
                    move_wide_word(DataSize::X, MoveWideOp::Movk, index as u32, chunk, rd)
                        .expect("hw < 4"),
                );
                count += 1;
            }
        }
        count
    }
}

// ---------------------------------------------------------------------------
// Label binding and forward/backward branch resolution.
// ---------------------------------------------------------------------------

impl AArch64Encoder {
    /// Create a fresh unbound label in this encoder.
    pub fn new_label(&mut self) -> Label {
        let label = Label(self.labels.len());
        self.labels.push(None);
        label
    }

    /// Number of labels created so far.
    #[must_use]
    pub fn label_count(&self) -> usize {
        self.labels.len()
    }

    /// Whether `label` is known and, if so, whether it is bound.
    #[must_use]
    pub fn label_bound_offset(&self, label: Label) -> Option<Option<usize>> {
        self.labels.get(label.0).copied()
    }

    /// Pending branch-to-label relocations, in emission order.
    #[must_use]
    pub fn label_relocations(&self) -> &[LabelRelocation] {
        &self.label_relocs
    }

    fn check_label(&self, label: Label) -> Result<(), LabelError> {
        if label.0 < self.labels.len() {
            Ok(())
        } else {
            Err(LabelError::UnknownLabel(label))
        }
    }

    /// Bind `label` to the current end-of-buffer offset.
    pub fn bind_label(&mut self, label: Label) -> Result<usize, LabelError> {
        self.check_label(label)?;
        let slot = &mut self.labels[label.0];
        if slot.is_some() {
            return Err(LabelError::AlreadyBound(label));
        }
        let offset = self.bytes.len();
        *slot = Some(offset);
        Ok(offset)
    }

    /// Emit a placeholder `b label` and record a relocation.
    pub fn b_label(&mut self, label: Label) -> Result<usize, LabelError> {
        self.check_label(label)?;
        let offset = self.emit_word(branch_word(BranchKind::B, 0).expect("zero is in range"));
        self.label_relocs.push(LabelRelocation {
            label,
            site_offset: offset,
            form: BranchForm::Unconditional(BranchKind::B),
        });
        Ok(offset)
    }

    /// Emit a placeholder `bl label` and record a relocation.
    pub fn bl_label(&mut self, label: Label) -> Result<usize, LabelError> {
        self.check_label(label)?;
        let offset = self.emit_word(branch_word(BranchKind::Bl, 0).expect("zero is in range"));
        self.label_relocs.push(LabelRelocation {
            label,
            site_offset: offset,
            form: BranchForm::Unconditional(BranchKind::Bl),
        });
        Ok(offset)
    }

    /// Emit a placeholder `b.cond label` and record a relocation.
    pub fn b_cond_label(&mut self, cond: Condition, label: Label) -> Result<usize, LabelError> {
        if cond == Condition::Al {
            return Err(LabelError::InvalidCondition(cond));
        }
        self.check_label(label)?;
        let offset = self.emit_word(cond_branch_word(cond, 0).expect("zero is in range"));
        self.label_relocs.push(LabelRelocation {
            label,
            site_offset: offset,
            form: BranchForm::Conditional(cond),
        });
        Ok(offset)
    }

    /// Emit a placeholder `cbz rt, label` and record a relocation.
    pub fn cbz_label(
        &mut self,
        size: DataSize,
        rt: Gpr,
        label: Label,
    ) -> Result<usize, LabelError> {
        self.check_label(label)?;
        let offset =
            self.emit_word(compare_branch_word(size, false, rt, 0).expect("zero is in range"));
        self.label_relocs.push(LabelRelocation {
            label,
            site_offset: offset,
            form: BranchForm::CompareAndBranch {
                size,
                nonzero: false,
                rt,
            },
        });
        Ok(offset)
    }

    /// Emit a placeholder `cbnz rt, label` and record a relocation.
    pub fn cbnz_label(
        &mut self,
        size: DataSize,
        rt: Gpr,
        label: Label,
    ) -> Result<usize, LabelError> {
        self.check_label(label)?;
        let offset =
            self.emit_word(compare_branch_word(size, true, rt, 0).expect("zero is in range"));
        self.label_relocs.push(LabelRelocation {
            label,
            site_offset: offset,
            form: BranchForm::CompareAndBranch {
                size,
                nonzero: true,
                rt,
            },
        });
        Ok(offset)
    }

    /// Resolve every branch-to-label relocation after all labels are bound.
    ///
    /// Forward and backward branches are handled uniformly because binding may
    /// occur before or after emission. All displacements are validated before
    /// any bytes are written, so a failed resolution leaves the buffer unchanged.
    /// Returns the number of relocations patched.
    pub fn resolve_labels(&mut self) -> Result<usize, LabelError> {
        let mut resolved: Vec<(usize, BranchForm, i32)> =
            Vec::with_capacity(self.label_relocs.len());
        for reloc in &self.label_relocs {
            let target = self
                .labels
                .get(reloc.label.0)
                .copied()
                .flatten()
                .ok_or(LabelError::Unbound(reloc.label))?;
            let from = i64::try_from(reloc.site_offset).map_err(|_| {
                LabelError::DisplacementOutOfRange {
                    label: reloc.label,
                    site_offset: reloc.site_offset,
                    target_offset: target,
                }
            })?;
            let to = i64::try_from(target).map_err(|_| LabelError::DisplacementOutOfRange {
                label: reloc.label,
                site_offset: reloc.site_offset,
                target_offset: target,
            })?;
            if (to - from) % 4 != 0 {
                return Err(LabelError::DisplacementOutOfRange {
                    label: reloc.label,
                    site_offset: reloc.site_offset,
                    target_offset: target,
                });
            }
            let disp =
                i32::try_from((to - from) / 4).map_err(|_| LabelError::DisplacementOutOfRange {
                    label: reloc.label,
                    site_offset: reloc.site_offset,
                    target_offset: target,
                })?;
            let in_range = match reloc.form {
                BranchForm::Unconditional(_) => (BRANCH_DISP_MIN..=BRANCH_DISP_MAX).contains(&disp),
                BranchForm::Conditional(_) | BranchForm::CompareAndBranch { .. } => {
                    (COND_BRANCH_DISP_MIN..=COND_BRANCH_DISP_MAX).contains(&disp)
                }
            };
            if !in_range {
                return Err(LabelError::DisplacementOutOfRange {
                    label: reloc.label,
                    site_offset: reloc.site_offset,
                    target_offset: target,
                });
            }
            resolved.push((reloc.site_offset, reloc.form, disp));
        }

        for (site, form, disp) in resolved {
            let word = match form {
                BranchForm::Unconditional(kind) => {
                    branch_word(kind, disp).expect("validated displacement")
                }
                BranchForm::Conditional(cond) => {
                    cond_branch_word(cond, disp).expect("validated displacement")
                }
                BranchForm::CompareAndBranch { size, nonzero, rt } => {
                    compare_branch_word(size, nonzero, rt, disp).expect("validated displacement")
                }
            };
            self.bytes[site..site + 4].copy_from_slice(&word.to_le_bytes());
        }
        let count = self.label_relocs.len();
        self.label_relocs.clear();
        Ok(count)
    }
}
