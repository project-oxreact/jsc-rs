// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h}
//   Source/JavaScriptCore/jit/{FPRInfo.h,JITMathIC.h,JITArithmetic.cpp}
//   Source/JavaScriptCore/runtime/PureNaN.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Bounded macOS ARM64 scalar-double lowering for Baseline numeric fast paths.
//!
//! This ARM64-specific module emits little-endian AArch64 for a small explicit
//! double IR: FP register moves, exact bit-pattern constants, arithmetic,
//! negation/absolute value, ordered and unordered compares, conditional edges,
//! and (in later sections) checked int32 conversions with NaN/range/precision
//! exits plus FP spill/reload. It reuses the integer lowerer's [`SiteId`],
//! [`LabelId`], relocation and spill contracts, and shares its budget shape.
//!
//! # Register and ABI contract
//!
//! [`DoubleContract::BASELINE`] follows pinned `jit/FPRInfo.h`:
//!
//! | Field | Register | Role |
//! | --- | --- | --- |
//! | `scratch` | `d30` | caller-saved FP temporary |
//! | `scratch2` | `d31` | caller-saved FP temporary |
//! | `gpr_scratch` | `x16` | `ip0`, for exact bit-pattern materialization |
//!
//! `d8..d15` are callee-saved and are rejected as scratch.
//!
//! # Signed zero and NaN
//!
//! Constants are materialized from their exact IEEE bit pattern (`movz`/`movk`
//! into `x16`, then `fmov dN, x16`), so `-0.0` and NaN payloads survive a move.
//! NaN constants are rejected as unsupported so a caller must apply its NaN
//! purification policy explicitly; `-0.0`, infinities and subnormals are allowed.
//!
//! # Compare semantics
//!
//! `fcmp` sets `N,Z,C,V` as: ordered less `1000`, equal `0011` (C=1,Z=1), greater
//! `0010` (C=1), unordered `0011` with `V=1`. [`DoublePredicate`] therefore maps
//! to `MI` (ordered `<`), `LS` (ordered `<=`), `GT` (ordered `>`), `GE` (ordered
//! `>=`), `EQ` (ordered `==`) and `NE` (unordered-aware `!=`).
//!
//! # Checked int32 conversion
//!
//! [`DoubleInstr::ToInt32`] with `checked` emits a NaN test (`fcmp dS,dS; b.vs`),
//! `[-2^31, 2^31)` bounds (`fcmp` against materialized constants; `b.ge`/`b.lt`),
//! then `fcvtzs` and an exact round-trip `scvtf`/`fcmp`/`b.ne` precision check.
//! Each exit records its site and [`DoubleExitKind`] and links to the shared
//! slow-path offset. Unchecked conversion emits `fcvtzs` alone.
//!
//! # Edges, spills and zero compares
//!
//! `Compare`/`BranchIf` against a `0.0` constant use `fcmp dN, #0.0` directly;
//! `-0.0` compares equal to `+0.0` so the flags are unchanged. `Spill`/`Reload`
//! use the integer lowerer's [`SpillSlot`]/[`SpillFrame`] contract to emit
//! checked 64-bit `str d`/`ldr d` against `sp`, recording [`FpSpillRecord`]
//! metadata, and reject unaligned or out-of-frame slots before charging budget.
//!
//! Nothing here allocates executable memory, publishes code, or runs native code.

use std::collections::BTreeMap;
use std::fmt;

use super::integer::{
    LabelId, RelocError, RelocKind, Relocation, SiteId, SiteRecord, SpillFrame, SpillKind,
    SpillSlot, checked_relocation,
};
use super::{
    AArch64Encoder, Condition, EncodeError, Gpr, IMM12_MAX, Label, LabelError, MemOp, MoveWideOp,
    move_wide_word,
};

/// `JSValue` double encoding offset (`PureNaN.h`: `1 << 49`).
pub const DOUBLE_ENCODE_OFFSET: u64 = 1 << 49;

/// Encode an IEEE double into the `JSVALUE64` double form.
#[must_use]
pub const fn encode_double_bits(value: f64) -> u64 {
    value.to_bits().wrapping_add(DOUBLE_ENCODE_OFFSET)
}

/// Decode a `JSVALUE64` double form back into an IEEE double.
#[must_use]
pub const fn decode_double_bits(bits: u64) -> f64 {
    f64::from_bits(bits.wrapping_sub(DOUBLE_ENCODE_OFFSET))
}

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
    pub const D8: Self = Self(8);
    pub const D9: Self = Self(9);
    pub const D10: Self = Self(10);
    pub const D11: Self = Self(11);
    pub const D12: Self = Self(12);
    pub const D13: Self = Self(13);
    pub const D14: Self = Self(14);
    pub const D15: Self = Self(15);
    pub const D16: Self = Self(16);
    pub const D17: Self = Self(17);
    pub const D18: Self = Self(18);
    pub const D19: Self = Self(19);
    pub const D20: Self = Self(20);
    pub const D21: Self = Self(21);
    pub const D22: Self = Self(22);
    pub const D23: Self = Self(23);
    pub const D24: Self = Self(24);
    pub const D25: Self = Self(25);
    pub const D26: Self = Self(26);
    pub const D27: Self = Self(27);
    pub const D28: Self = Self(28);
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

    /// Whether this register is callee-saved under AAPCS64 (`d8..d15`).
    #[must_use]
    pub const fn is_callee_saved(self) -> bool {
        self.0 >= 8 && self.0 <= 15
    }
}

impl fmt::Display for Fpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "d{}", self.0)
    }
}

const FP_DOUBLE: u32 = 1 << 22;

/// `fmov dD, dS`.
#[must_use]
pub fn fmov_reg_word(dst: Fpr, src: Fpr) -> u32 {
    0x1e20_4000 | FP_DOUBLE | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov dD, xS` (`FPIntConvOp_FMOV_XtoQ`).
#[must_use]
pub fn fmov_from_gpr_word(dst: Fpr, src: Gpr) -> u32 {
    0x9e20_0000 | FP_DOUBLE | (7 << 16) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov xD, dS` (`FPIntConvOp_FMOV_QtoX`).
#[must_use]
pub fn fmov_to_gpr_word(dst: Gpr, src: Fpr) -> u32 {
    0x9e20_0000 | FP_DOUBLE | (6 << 16) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fmov dD, #imm8` (VFP 8-bit immediate).
#[must_use]
pub fn fmov_imm_word(imm8: u8, dst: Fpr) -> u32 {
    0x1e20_1000 | FP_DOUBLE | (u32::from(imm8) << 13) | u32::from(dst.code())
}

fn fp2_word(opcode: u32, dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    0x1e20_0800
        | FP_DOUBLE
        | (u32::from(rhs.code()) << 16)
        | (opcode << 12)
        | (u32::from(lhs.code()) << 5)
        | u32::from(dst.code())
}

/// `fadd dD, dN, dM`.
#[must_use]
pub fn fadd_word(dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(2, dst, lhs, rhs)
}

/// `fsub dD, dN, dM`.
#[must_use]
pub fn fsub_word(dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(3, dst, lhs, rhs)
}

/// `fmul dD, dN, dM`.
#[must_use]
pub fn fmul_word(dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(0, dst, lhs, rhs)
}

/// `fdiv dD, dN, dM`.
#[must_use]
pub fn fdiv_word(dst: Fpr, lhs: Fpr, rhs: Fpr) -> u32 {
    fp2_word(1, dst, lhs, rhs)
}

fn fp1_word(opcode: u32, dst: Fpr, src: Fpr) -> u32 {
    0x1e20_4000 | FP_DOUBLE | (opcode << 15) | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fneg dD, dS`.
#[must_use]
pub fn fneg_word(dst: Fpr, src: Fpr) -> u32 {
    fp1_word(2, dst, src)
}

/// `fabs dD, dS`.
#[must_use]
pub fn fabs_word(dst: Fpr, src: Fpr) -> u32 {
    fp1_word(1, dst, src)
}

fn fcmp_word_with(opcode2: u32, lhs: Fpr, rhs: Fpr) -> u32 {
    0x1e20_2000 | FP_DOUBLE | (u32::from(rhs.code()) << 16) | (u32::from(lhs.code()) << 5) | opcode2
}

/// `fcmp dN, dM` (quiet, signals on quiet NaN only).
#[must_use]
pub fn fcmp_word(lhs: Fpr, rhs: Fpr) -> u32 {
    fcmp_word_with(0x00, lhs, rhs)
}

/// `fcmp dN, #0.0`.
#[must_use]
pub fn fcmp_zero_word(lhs: Fpr) -> u32 {
    fcmp_word_with(0x08, lhs, Fpr::D0)
}

/// `fcmpe dN, dM` (signals on any NaN).
#[must_use]
pub fn fcmpe_word(lhs: Fpr, rhs: Fpr) -> u32 {
    fcmp_word_with(0x10, lhs, rhs)
}

/// `fcmpe dN, #0.0`.
#[must_use]
pub fn fcmpe_zero_word(lhs: Fpr) -> u32 {
    fcmp_word_with(0x18, lhs, Fpr::D0)
}

fn fp_int_conv_word(sf64: bool, opcode: u32, rn: u32, rd: u32) -> u32 {
    let sf = if sf64 { 1u32 << 31 } else { 0 };
    0x1e20_0000 | sf | FP_DOUBLE | (opcode << 16) | (rn << 5) | rd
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

/// `scvtf dD, wS`.
#[must_use]
pub fn scvtf_w_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(false, 0x02, u32::from(src.code()), u32::from(dst.code()))
}

/// `ucvtf dD, wS`.
#[must_use]
pub fn ucvtf_w_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(false, 0x03, u32::from(src.code()), u32::from(dst.code()))
}

/// `fcvt dD, sN`.
#[must_use]
pub fn fcvt_s_to_d_word(dst: Fpr, src: Fpr) -> u32 {
    0x1E22_C000 | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `fcvt sD, dN`.
#[must_use]
pub fn fcvt_d_to_s_word(dst: Fpr, src: Fpr) -> u32 {
    0x1E62_4000 | (u32::from(src.code()) << 5) | u32::from(dst.code())
}

/// `scvtf dD, xS`.
#[must_use]
pub fn scvtf_x_word(dst: Fpr, src: Gpr) -> u32 {
    fp_int_conv_word(true, 0x02, u32::from(src.code()), u32::from(dst.code()))
}

/// Encoded `str d/ldr d` with an unsigned scaled immediate (`V = 1`, 64-bit).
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
    if scaled > i64::from(IMM12_MAX) {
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

/// A double operand: an FP register or an exact constant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoubleOperand {
    Reg(Fpr),
    Const(f64),
}

impl DoubleOperand {
    #[must_use]
    pub const fn reg(reg: Fpr) -> Self {
        Self::Reg(reg)
    }

    #[must_use]
    pub const fn constant(value: f64) -> Self {
        Self::Const(value)
    }

    #[must_use]
    pub const fn as_reg(self) -> Option<Fpr> {
        match self {
            Self::Reg(reg) => Some(reg),
            Self::Const(_) => None,
        }
    }
}

/// Scalar double binary operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoubleOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// JavaScript numeric comparison predicate (unordered-aware).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoublePredicate {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl DoublePredicate {
    /// AArch64 condition that is true exactly when the predicate holds after
    /// `fcmp`, including the unordered (NaN) outcomes of `!=` and false outcomes
    /// of the ordered relations.
    #[must_use]
    pub const fn condition(self) -> Condition {
        match self {
            Self::Eq => Condition::Eq,
            Self::Ne => Condition::Ne,
            Self::Lt => Condition::Mi,
            Self::Le => Condition::Ls,
            Self::Gt => Condition::Gt,
            Self::Ge => Condition::Ge,
        }
    }
}

/// Scratch registers for the double lowerer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoubleContract {
    pub scratch: Fpr,
    pub scratch2: Fpr,
    pub gpr_scratch: Gpr,
}

impl DoubleContract {
    /// Pinned `FPRInfo.h` temporaries, with `ip0` for bit-pattern materialization.
    pub const BASELINE: Self = Self {
        scratch: Fpr::D30,
        scratch2: Fpr::D31,
        gpr_scratch: Gpr::X16,
    };

    /// Validate scratch registers and the GPR scratch.
    pub fn validate(self) -> Result<(), DoubleError> {
        if self.scratch.code() == self.scratch2.code() {
            return Err(DoubleError::InvalidContract(
                "FP scratch registers must be distinct",
            ));
        }
        for reg in [self.scratch, self.scratch2] {
            if reg.is_callee_saved() {
                return Err(DoubleError::InvalidContract(
                    "FP scratch registers may not be callee-saved d8..d15",
                ));
            }
        }
        if self.gpr_scratch.is_sp() || self.gpr_scratch.is_zr() {
            return Err(DoubleError::InvalidContract(
                "GPR scratch may not be sp or zr",
            ));
        }
        if self.gpr_scratch.code() == Gpr::FP.code() || self.gpr_scratch.code() == Gpr::LR.code() {
            return Err(DoubleError::InvalidContract(
                "GPR scratch may not be fp or lr",
            ));
        }
        Ok(())
    }
}

impl Default for DoubleContract {
    fn default() -> Self {
        Self::BASELINE
    }
}

/// One instruction in the bounded double IR.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoubleInstr {
    Move {
        site: SiteId,
        dst: Fpr,
        src: DoubleOperand,
    },
    Binary {
        site: SiteId,
        op: DoubleOp,
        dst: Fpr,
        lhs: DoubleOperand,
        rhs: DoubleOperand,
    },
    Neg {
        site: SiteId,
        dst: Fpr,
        src: DoubleOperand,
    },
    Abs {
        site: SiteId,
        dst: Fpr,
        src: DoubleOperand,
    },
    /// `fcmp`/`fcmpe`, leaving flags for a following `CondBranch`.
    Compare {
        site: SiteId,
        lhs: DoubleOperand,
        rhs: DoubleOperand,
        signaling: bool,
    },
    /// `fcmp` + mapped `b.cond` for a JavaScript numeric predicate.
    BranchIf {
        site: SiteId,
        predicate: DoublePredicate,
        lhs: DoubleOperand,
        rhs: DoubleOperand,
        target: LabelId,
    },
    Branch {
        site: SiteId,
        target: LabelId,
    },
    CondBranch {
        site: SiteId,
        condition: Condition,
        target: LabelId,
    },
    Bind {
        site: SiteId,
        label: LabelId,
    },
    /// Convert a double to signed int32. `checked` adds NaN, range and
    /// non-integral slow exits; unchecked uses saturating `fcvtzs` directly.
    ToInt32 {
        site: SiteId,
        dst: Gpr,
        src: Fpr,
        checked: bool,
    },
    /// Convert signed int32 to double (`scvtf`, exact for all `i32`).
    FromInt32 {
        site: SiteId,
        dst: Fpr,
        src: Gpr,
    },
    /// Store a double to a spill slot (`str d, [sp, #slot]`).
    Spill {
        site: SiteId,
        reg: Fpr,
        slot: SpillSlot,
    },
    /// Load a double from a spill slot (`ldr d, [sp, #slot]`).
    Reload {
        site: SiteId,
        reg: Fpr,
        slot: SpillSlot,
    },
}

impl DoubleInstr {
    #[must_use]
    pub const fn site(self) -> SiteId {
        match self {
            Self::Move { site, .. }
            | Self::Binary { site, .. }
            | Self::Neg { site, .. }
            | Self::Abs { site, .. }
            | Self::Compare { site, .. }
            | Self::BranchIf { site, .. }
            | Self::Branch { site, .. }
            | Self::CondBranch { site, .. }
            | Self::Bind { site, .. }
            | Self::ToInt32 { site, .. }
            | Self::FromInt32 { site, .. }
            | Self::Spill { site, .. }
            | Self::Reload { site, .. } => site,
        }
    }
}

/// Why control leaves the double fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoubleExitKind {
    /// A checked conversion received NaN.
    Nan,
    /// A checked conversion was outside `[-2^31, 2^31)`.
    OutOfRange,
    /// A checked conversion was in range but not integral (precision loss).
    NonIntegral,
}

impl fmt::Display for DoubleExitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nan => "nan",
            Self::OutOfRange => "out-of-range",
            Self::NonIntegral => "non-integral",
        })
    }
}

/// A linked slow-exit branch emitted for a checked conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoubleSlowExit {
    pub site: SiteId,
    pub kind: DoubleExitKind,
    pub site_offset: usize,
    pub target_offset: usize,
    pub form: super::BranchForm,
}

/// Metadata for an emitted FP spill or reload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FpSpillRecord {
    pub site: SiteId,
    pub reg: Fpr,
    pub slot: SpillSlot,
    pub kind: SpillKind,
    pub byte_offset: usize,
}

/// Consumed-word/byte accounting for one lowered double block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoubleBudget {
    limit: super::integer::BudgetLimit,
    used_words: u32,
    used_bytes: u32,
}

impl DoubleBudget {
    #[must_use]
    pub const fn new(limit: super::integer::BudgetLimit) -> Self {
        Self {
            limit,
            used_words: 0,
            used_bytes: 0,
        }
    }

    #[must_use]
    pub const fn limit(self) -> super::integer::BudgetLimit {
        self.limit
    }

    #[must_use]
    pub const fn used_words(self) -> u32 {
        self.used_words
    }

    #[must_use]
    pub const fn used_bytes(self) -> u32 {
        self.used_bytes
    }

    #[must_use]
    pub const fn remaining_words(self) -> u32 {
        self.limit.max_words.saturating_sub(self.used_words)
    }

    fn charge(&mut self, words: u32) -> Result<(), DoubleError> {
        let used_words = self.used_words.saturating_add(words);
        let used_bytes = self.used_bytes.saturating_add(words.saturating_mul(4));
        if used_words > self.limit.max_words || used_bytes > self.limit.max_bytes {
            return Err(DoubleError::BudgetExceeded {
                requested_words: words,
                used_words: self.used_words,
                max_words: self.limit.max_words,
            });
        }
        self.used_words = used_words;
        self.used_bytes = used_bytes;
        Ok(())
    }
}

/// A lowered double code block plus site, relocation and budget metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct LoweredDoubleBlock {
    pub bytes: Vec<u8>,
    pub sites: Vec<SiteRecord>,
    pub slow_exits: Vec<DoubleSlowExit>,
    pub relocations: Vec<Relocation>,
    pub spills: Vec<FpSpillRecord>,
    pub slow_path_offset: usize,
    pub budget: DoubleBudget,
}

impl LoweredDoubleBlock {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn sites(&self) -> &[SiteRecord] {
        &self.sites
    }

    #[must_use]
    pub fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }

    #[must_use]
    pub fn slow_exits(&self) -> &[DoubleSlowExit] {
        &self.slow_exits
    }

    /// Emitted FP spill/reload metadata in emission order.
    #[must_use]
    pub fn spills(&self) -> &[FpSpillRecord] {
        &self.spills
    }

    /// Whether every slow exit targets the shared slow-path entry.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits
            .iter()
            .all(|exit| exit.target_offset == self.slow_path_offset)
    }
}

/// Errors from bounded double lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoubleError {
    InvalidContract(&'static str),
    Malformed(&'static str),
    Unsupported(&'static str),
    Encode(EncodeError),
    Label(LabelError),
    BudgetExceeded {
        requested_words: u32,
        used_words: u32,
        max_words: u32,
    },
    UnboundLabel(LabelId),
    DuplicateLabel(LabelId),
    Relocation(RelocError),
    SpillSlotOutOfFrame {
        offset: u32,
        frame_bytes: u32,
    },
    ReferenceStepLimit {
        steps: usize,
    },
}

impl fmt::Display for DoubleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContract(reason) => {
                write!(f, "invalid ARM64 double contract: {reason}")
            }
            Self::Malformed(reason) => write!(f, "malformed ARM64 double plan: {reason}"),
            Self::Unsupported(reason) => write!(f, "unsupported ARM64 double lowering: {reason}"),
            Self::Encode(error) => write!(f, "AArch64 encode error: {error}"),
            Self::Label(error) => write!(f, "AArch64 label error: {error}"),
            Self::BudgetExceeded {
                requested_words,
                used_words,
                max_words,
            } => write!(
                f,
                "ARM64 double budget exceeded: requested {requested_words} words after {used_words} of {max_words}"
            ),
            Self::UnboundLabel(label) => {
                write!(f, "ARM64 double label {} was never bound", label.0)
            }
            Self::DuplicateLabel(label) => {
                write!(f, "ARM64 double label {} was bound twice", label.0)
            }
            Self::Relocation(error) => write!(f, "AArch64 relocation error: {error}"),
            Self::SpillSlotOutOfFrame {
                offset,
                frame_bytes,
            } => write!(
                f,
                "ARM64 double spill slot at {offset} is unaligned or beyond the {frame_bytes}-byte frame"
            ),
            Self::ReferenceStepLimit { steps } => {
                write!(f, "ARM64 double reference model exceeded {steps} steps")
            }
        }
    }
}

impl std::error::Error for DoubleError {}

impl From<EncodeError> for DoubleError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<LabelError> for DoubleError {
    fn from(error: LabelError) -> Self {
        Self::Label(error)
    }
}

impl From<RelocError> for DoubleError {
    fn from(error: RelocError) -> Self {
        Self::Relocation(error)
    }
}

struct PendingReloc {
    site: SiteId,
    kind: RelocKind,
    target: LabelId,
    site_offset: usize,
}

struct PendingDoubleSlow {
    site: SiteId,
    kind: DoubleExitKind,
    label: Label,
    site_offset: usize,
    condition: Condition,
}

struct BoundedFpEmitter {
    enc: AArch64Encoder,
    budget: DoubleBudget,
}

impl BoundedFpEmitter {
    fn new(limit: super::integer::BudgetLimit) -> Self {
        Self {
            enc: AArch64Encoder::new(),
            budget: DoubleBudget::new(limit),
        }
    }

    fn len(&self) -> usize {
        self.enc.len()
    }

    fn charge(&mut self, words: u32) -> Result<(), DoubleError> {
        self.budget.charge(words)
    }

    fn emit(&mut self, word: u32) -> Result<usize, DoubleError> {
        self.charge(1)?;
        Ok(self.enc.emit_instruction_word(word))
    }

    fn new_label(&mut self) -> Label {
        self.enc.new_label()
    }

    fn b_label(&mut self, label: Label) -> Result<usize, DoubleError> {
        self.charge(1)?;
        Ok(self.enc.b_label(label)?)
    }

    fn b_cond_label(&mut self, cond: Condition, label: Label) -> Result<usize, DoubleError> {
        if cond == Condition::Al {
            return Err(DoubleError::Unsupported(
                "b.al is not a valid conditional branch",
            ));
        }
        self.charge(1)?;
        Ok(self.enc.b_cond_label(cond, label)?)
    }

    fn bind_label(&mut self, label: Label) -> Result<usize, DoubleError> {
        Ok(self.enc.bind_label(label)?)
    }

    fn label_bound_offset(&self, label: Label) -> Option<Option<usize>> {
        self.enc.label_bound_offset(label)
    }

    fn resolve_labels(&mut self) -> Result<usize, DoubleError> {
        Ok(self.enc.resolve_labels()?)
    }

    fn finish(self) -> (Vec<u8>, DoubleBudget) {
        (self.enc.into_bytes(), self.budget)
    }
}

fn materialize_u64(em: &mut BoundedFpEmitter, value: u64, rd: Gpr) -> Result<(), DoubleError> {
    let chunks: [u16; 4] = [
        (value & 0xffff) as u16,
        ((value >> 16) & 0xffff) as u16,
        ((value >> 32) & 0xffff) as u16,
        ((value >> 48) & 0xffff) as u16,
    ];
    let Some(first) = chunks.iter().position(|&chunk| chunk != 0) else {
        em.emit(move_wide_word(
            super::DataSize::X,
            MoveWideOp::Movz,
            0,
            0,
            rd,
        )?)?;
        return Ok(());
    };
    em.emit(move_wide_word(
        super::DataSize::X,
        MoveWideOp::Movz,
        first as u32,
        chunks[first],
        rd,
    )?)?;
    for (index, &chunk) in chunks.iter().enumerate().skip(first + 1) {
        if chunk != 0 {
            em.emit(move_wide_word(
                super::DataSize::X,
                MoveWideOp::Movk,
                index as u32,
                chunk,
                rd,
            )?)?;
        }
    }
    Ok(())
}

fn materialize_fpr(
    em: &mut BoundedFpEmitter,
    contract: DoubleContract,
    value: f64,
    forbidden: &[Fpr],
) -> Result<Fpr, DoubleError> {
    let temp = [contract.scratch, contract.scratch2]
        .into_iter()
        .find(|reg| !forbidden.iter().any(|other| other.code() == reg.code()))
        .ok_or(DoubleError::Unsupported(
            "no FP scratch register is free for constant materialization",
        ))?;
    materialize_u64(em, value.to_bits(), contract.gpr_scratch)?;
    em.emit(fmov_from_gpr_word(temp, contract.gpr_scratch))?;
    Ok(temp)
}

fn resolve_operand(
    em: &mut BoundedFpEmitter,
    contract: DoubleContract,
    operand: DoubleOperand,
    forbidden: &mut Vec<Fpr>,
) -> Result<Fpr, DoubleError> {
    match operand {
        DoubleOperand::Reg(reg) => {
            if !forbidden.contains(&reg) {
                forbidden.push(reg);
            }
            Ok(reg)
        }
        DoubleOperand::Const(value) => {
            let reg = materialize_fpr(em, contract, value, forbidden)?;
            forbidden.push(reg);
            Ok(reg)
        }
    }
}

fn is_zero_constant(operand: DoubleOperand) -> bool {
    matches!(operand, DoubleOperand::Const(value) if value == 0.0)
}

fn check_spill_slot(frame: SpillFrame, slot: SpillSlot) -> Result<(), DoubleError> {
    if !slot.offset().is_multiple_of(8) || slot.offset().saturating_add(8) > frame.bytes {
        return Err(DoubleError::SpillSlotOutOfFrame {
            offset: slot.offset(),
            frame_bytes: frame.bytes,
        });
    }
    Ok(())
}

fn validate_instr(instr: &DoubleInstr) -> Result<(), DoubleError> {
    let check = |operand: DoubleOperand| match operand {
        DoubleOperand::Const(value) if value.is_nan() => Err(DoubleError::Unsupported(
            "NaN constants must be purified before lowering",
        )),
        _ => Ok(()),
    };
    match *instr {
        DoubleInstr::Move { src, .. }
        | DoubleInstr::Neg { src, .. }
        | DoubleInstr::Abs { src, .. } => check(src),
        DoubleInstr::Binary { lhs, rhs, .. }
        | DoubleInstr::Compare { lhs, rhs, .. }
        | DoubleInstr::BranchIf { lhs, rhs, .. } => {
            check(lhs)?;
            check(rhs)
        }
        DoubleInstr::Branch { .. }
        | DoubleInstr::CondBranch { .. }
        | DoubleInstr::Bind { .. }
        | DoubleInstr::ToInt32 { .. }
        | DoubleInstr::FromInt32 { .. }
        | DoubleInstr::Spill { .. }
        | DoubleInstr::Reload { .. } => Ok(()),
    }
}

/// Lower a bounded double block with the pinned [`DoubleContract::BASELINE`] and
/// no spill frame (FP spill/reload is rejected).
pub fn lower_double_ops(
    instrs: &[DoubleInstr],
    limit: super::integer::BudgetLimit,
) -> Result<LoweredDoubleBlock, DoubleError> {
    lower_double_ops_with_frame(instrs, DoubleContract::BASELINE, limit, SpillFrame::none())
}

/// Lower a bounded double block with an explicit scratch contract and no spill
/// frame.
pub fn lower_double_ops_with_contract(
    instrs: &[DoubleInstr],
    contract: DoubleContract,
    limit: super::integer::BudgetLimit,
) -> Result<LoweredDoubleBlock, DoubleError> {
    lower_double_ops_with_frame(instrs, contract, limit, SpillFrame::none())
}

/// Lower a bounded double block with an explicit scratch contract and spill
/// frame; FP spill/reload outside the frame is rejected before charging budget.
pub fn lower_double_ops_with_frame(
    instrs: &[DoubleInstr],
    contract: DoubleContract,
    limit: super::integer::BudgetLimit,
    frame: SpillFrame,
) -> Result<LoweredDoubleBlock, DoubleError> {
    contract.validate()?;
    for instr in instrs {
        validate_instr(instr)?;
    }

    let mut em = BoundedFpEmitter::new(limit);
    let mut site_map: BTreeMap<u32, SiteRecord> = BTreeMap::new();
    let mut label_map: BTreeMap<u32, Label> = BTreeMap::new();
    let mut pending_relocs: Vec<PendingReloc> = Vec::new();
    let mut pending_slow: Vec<PendingDoubleSlow> = Vec::new();
    let mut spills: Vec<FpSpillRecord> = Vec::new();

    for instr in instrs {
        let site = instr.site();
        let start = em.len();
        match *instr {
            DoubleInstr::Move { dst, src, .. } => match src {
                DoubleOperand::Reg(src_reg) => {
                    if dst.code() != src_reg.code() {
                        em.emit(fmov_reg_word(dst, src_reg))?;
                    }
                }
                DoubleOperand::Const(value) => {
                    materialize_u64(&mut em, value.to_bits(), contract.gpr_scratch)?;
                    em.emit(fmov_from_gpr_word(dst, contract.gpr_scratch))?;
                }
            },
            DoubleInstr::Binary {
                op, dst, lhs, rhs, ..
            } => {
                let mut forbidden = vec![dst];
                let left = resolve_operand(&mut em, contract, lhs, &mut forbidden)?;
                let right = resolve_operand(&mut em, contract, rhs, &mut forbidden)?;
                let word = match op {
                    DoubleOp::Add => fadd_word(dst, left, right),
                    DoubleOp::Sub => fsub_word(dst, left, right),
                    DoubleOp::Mul => fmul_word(dst, left, right),
                    DoubleOp::Div => fdiv_word(dst, left, right),
                };
                em.emit(word)?;
            }
            DoubleInstr::Neg { dst, src, .. } => {
                let source = resolve_operand(&mut em, contract, src, &mut vec![dst])?;
                em.emit(fneg_word(dst, source))?;
            }
            DoubleInstr::Abs { dst, src, .. } => {
                let source = resolve_operand(&mut em, contract, src, &mut vec![dst])?;
                em.emit(fabs_word(dst, source))?;
            }
            DoubleInstr::Compare {
                lhs,
                rhs,
                signaling,
                ..
            } => {
                if is_zero_constant(rhs) {
                    let mut forbidden = Vec::new();
                    let left = resolve_operand(&mut em, contract, lhs, &mut forbidden)?;
                    em.emit(if signaling {
                        fcmpe_zero_word(left)
                    } else {
                        fcmp_zero_word(left)
                    })?;
                } else {
                    let mut forbidden = Vec::new();
                    let left = resolve_operand(&mut em, contract, lhs, &mut forbidden)?;
                    let right = resolve_operand(&mut em, contract, rhs, &mut forbidden)?;
                    let word = if signaling {
                        fcmpe_word(left, right)
                    } else {
                        fcmp_word(left, right)
                    };
                    em.emit(word)?;
                }
            }
            DoubleInstr::BranchIf {
                predicate,
                lhs,
                rhs,
                target,
                ..
            } => {
                if is_zero_constant(rhs) {
                    let mut forbidden = Vec::new();
                    let left = resolve_operand(&mut em, contract, lhs, &mut forbidden)?;
                    em.emit(fcmp_zero_word(left))?;
                } else {
                    let mut forbidden = Vec::new();
                    let left = resolve_operand(&mut em, contract, lhs, &mut forbidden)?;
                    let right = resolve_operand(&mut em, contract, rhs, &mut forbidden)?;
                    em.emit(fcmp_word(left, right))?;
                }
                let label = label_for(&mut em, &mut label_map, target);
                let site_offset = em.b_cond_label(predicate.condition(), label)?;
                pending_relocs.push(PendingReloc {
                    site,
                    kind: RelocKind::Branch19,
                    target,
                    site_offset,
                });
            }
            DoubleInstr::Branch { target, .. } => {
                let label = label_for(&mut em, &mut label_map, target);
                let site_offset = em.b_label(label)?;
                pending_relocs.push(PendingReloc {
                    site,
                    kind: RelocKind::Branch26,
                    target,
                    site_offset,
                });
            }
            DoubleInstr::CondBranch {
                condition, target, ..
            } => {
                let label = label_for(&mut em, &mut label_map, target);
                let site_offset = em.b_cond_label(condition, label)?;
                pending_relocs.push(PendingReloc {
                    site,
                    kind: RelocKind::Branch19,
                    target,
                    site_offset,
                });
            }
            DoubleInstr::Bind { label, .. } => {
                let enc_label = label_for(&mut em, &mut label_map, label);
                match em.label_bound_offset(enc_label) {
                    Some(Some(_)) => return Err(DoubleError::DuplicateLabel(label)),
                    Some(None) => {
                        em.bind_label(enc_label)?;
                    }
                    None => return Err(DoubleError::UnboundLabel(label)),
                }
            }
            DoubleInstr::ToInt32 {
                dst, src, checked, ..
            } => {
                if checked {
                    lower_checked_to_int32(&mut em, contract, site, dst, src, &mut pending_slow)?;
                } else {
                    em.emit(fcvtzs_w_word(dst, src))?;
                }
            }
            DoubleInstr::FromInt32 { dst, src, .. } => {
                em.emit(scvtf_w_word(dst, src))?;
            }
            DoubleInstr::Spill { reg, slot, .. } => {
                check_spill_slot(frame, slot)?;
                let word = fp_load_store_unsigned_word(
                    MemOp::Store,
                    reg,
                    Gpr::SP,
                    i64::from(slot.offset()),
                )?;
                let byte_offset = em.emit(word)?;
                spills.push(FpSpillRecord {
                    site,
                    reg,
                    slot,
                    kind: SpillKind::Spill,
                    byte_offset,
                });
            }
            DoubleInstr::Reload { reg, slot, .. } => {
                check_spill_slot(frame, slot)?;
                let word = fp_load_store_unsigned_word(
                    MemOp::Load,
                    reg,
                    Gpr::SP,
                    i64::from(slot.offset()),
                )?;
                let byte_offset = em.emit(word)?;
                spills.push(FpSpillRecord {
                    site,
                    reg,
                    slot,
                    kind: SpillKind::Reload,
                    byte_offset,
                });
            }
        }
        let end = em.len();
        let words = u32::try_from((end - start) / 4).unwrap_or(u32::MAX);
        site_map
            .entry(site.0)
            .and_modify(|record| {
                record.byte_end = end;
                record.words = record.words.saturating_add(words);
            })
            .or_insert(SiteRecord {
                site,
                byte_start: start,
                byte_end: end,
                words,
            });
    }

    for (&id, &label) in &label_map {
        if em.label_bound_offset(label) == Some(None) {
            return Err(DoubleError::UnboundLabel(LabelId(id)));
        }
    }

    let slow_path_offset = em.len();
    for slow in &pending_slow {
        em.bind_label(slow.label)?;
    }
    em.resolve_labels()?;

    let slow_exits = pending_slow
        .into_iter()
        .map(|slow| DoubleSlowExit {
            site: slow.site,
            kind: slow.kind,
            site_offset: slow.site_offset,
            target_offset: slow_path_offset,
            form: super::BranchForm::Conditional(slow.condition),
        })
        .collect();

    let mut relocations = Vec::with_capacity(pending_relocs.len());
    for reloc in pending_relocs {
        let label = *label_map
            .get(&reloc.target.0)
            .ok_or(DoubleError::UnboundLabel(reloc.target))?;
        let target_offset = em
            .label_bound_offset(label)
            .flatten()
            .ok_or(DoubleError::UnboundLabel(reloc.target))?;
        checked_relocation(reloc.kind, reloc.site_offset, target_offset)?;
        relocations.push(Relocation {
            kind: reloc.kind,
            site: reloc.site,
            site_offset: reloc.site_offset,
            target_label: reloc.target,
            target_offset,
        });
    }

    let (bytes, budget) = em.finish();
    Ok(LoweredDoubleBlock {
        bytes,
        sites: site_map.into_values().collect(),
        slow_exits,
        relocations,
        spills,
        slow_path_offset,
        budget,
    })
}

fn lower_checked_to_int32(
    em: &mut BoundedFpEmitter,
    contract: DoubleContract,
    site: SiteId,
    dst: Gpr,
    src: Fpr,
    pending: &mut Vec<PendingDoubleSlow>,
) -> Result<(), DoubleError> {
    // NaN: `fcmp dS, dS` sets V for unordered.
    em.emit(fcmp_word(src, src))?;
    let nan = em.new_label();
    let site_offset = em.b_cond_label(Condition::Vs, nan)?;
    pending.push(PendingDoubleSlow {
        site,
        kind: DoubleExitKind::Nan,
        label: nan,
        site_offset,
        condition: Condition::Vs,
    });

    let temp = [contract.scratch, contract.scratch2]
        .into_iter()
        .find(|reg| reg.code() != src.code())
        .ok_or(DoubleError::Unsupported(
            "no FP scratch register is free for conversion bounds",
        ))?;

    // Range: reject value >= 2^31.
    materialize_u64(em, 2_147_483_648.0f64.to_bits(), contract.gpr_scratch)?;
    em.emit(fmov_from_gpr_word(temp, contract.gpr_scratch))?;
    em.emit(fcmp_word(src, temp))?;
    let high = em.new_label();
    let site_offset = em.b_cond_label(Condition::Ge, high)?;
    pending.push(PendingDoubleSlow {
        site,
        kind: DoubleExitKind::OutOfRange,
        label: high,
        site_offset,
        condition: Condition::Ge,
    });

    // Range: reject value < -2^31.
    materialize_u64(em, (-2_147_483_648.0f64).to_bits(), contract.gpr_scratch)?;
    em.emit(fmov_from_gpr_word(temp, contract.gpr_scratch))?;
    em.emit(fcmp_word(src, temp))?;
    let low = em.new_label();
    let site_offset = em.b_cond_label(Condition::Lt, low)?;
    pending.push(PendingDoubleSlow {
        site,
        kind: DoubleExitKind::OutOfRange,
        label: low,
        site_offset,
        condition: Condition::Lt,
    });

    // Convert and verify the round trip is exact (no fractional precision loss).
    em.emit(fcvtzs_w_word(dst, src))?;
    em.emit(scvtf_w_word(temp, dst))?;
    em.emit(fcmp_word(src, temp))?;
    let inexact = em.new_label();
    let site_offset = em.b_cond_label(Condition::Ne, inexact)?;
    pending.push(PendingDoubleSlow {
        site,
        kind: DoubleExitKind::NonIntegral,
        label: inexact,
        site_offset,
        condition: Condition::Ne,
    });
    Ok(())
}

fn label_for(em: &mut BoundedFpEmitter, map: &mut BTreeMap<u32, Label>, id: LabelId) -> Label {
    if let Some(&label) = map.get(&id.0) {
        return label;
    }
    let label = em.new_label();
    map.insert(id.0, label);
    label
}

// ---------------------------------------------------------------------------
// Bounded software reference model.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    n: bool,
    z: bool,
    c: bool,
    v: bool,
}

fn fp_flags(lhs: f64, rhs: f64) -> Flags {
    match lhs.partial_cmp(&rhs) {
        None => Flags {
            n: false,
            z: false,
            c: true,
            v: true,
        },
        Some(std::cmp::Ordering::Less) => Flags {
            n: true,
            z: false,
            c: false,
            v: false,
        },
        Some(std::cmp::Ordering::Equal) => Flags {
            n: false,
            z: true,
            c: true,
            v: false,
        },
        Some(std::cmp::Ordering::Greater) => Flags {
            n: false,
            z: false,
            c: true,
            v: false,
        },
    }
}

fn eval_condition(condition: Condition, flags: Flags) -> bool {
    match condition {
        Condition::Eq => flags.z,
        Condition::Ne => !flags.z,
        Condition::Hs => flags.c,
        Condition::Lo => !flags.c,
        Condition::Mi => flags.n,
        Condition::Pl => !flags.n,
        Condition::Vs => flags.v,
        Condition::Vc => !flags.v,
        Condition::Hi => flags.c && !flags.z,
        Condition::Ls => !flags.c || flags.z,
        Condition::Ge => flags.n == flags.v,
        Condition::Lt => flags.n != flags.v,
        Condition::Gt => !flags.z && flags.n == flags.v,
        Condition::Le => flags.z || flags.n != flags.v,
        Condition::Al => true,
    }
}

fn eval_predicate(predicate: DoublePredicate, lhs: f64, rhs: f64) -> bool {
    match predicate {
        DoublePredicate::Eq => lhs == rhs,
        DoublePredicate::Ne => lhs != rhs,
        DoublePredicate::Lt => lhs < rhs,
        DoublePredicate::Le => lhs <= rhs,
        DoublePredicate::Gt => lhs > rhs,
        DoublePredicate::Ge => lhs >= rhs,
    }
}

/// Outcome of the double reference model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoubleReferenceOutcome {
    /// FP register values as raw IEEE bits, keyed by register code.
    pub doubles: Vec<(u8, u64)>,
    /// Integer register values, keyed by register code.
    pub ints: Vec<(u8, u32)>,
    /// Checked-conversion exit, if one was taken.
    pub exited: Option<DoubleExitKind>,
}

fn read_double(doubles: &BTreeMap<u8, f64>, operand: DoubleOperand) -> f64 {
    match operand {
        DoubleOperand::Reg(reg) => *doubles.get(&reg.code()).unwrap_or(&0.0),
        DoubleOperand::Const(value) => value,
    }
}

/// Evaluate the double IR with IEEE semantics, mirroring operand rules and
/// control flow without executing machine code.
///
/// `initial` seeds FP registers with bit patterns (so `-0.0` and NaN payloads are
/// preserved). Control flow is bounded by `instrs.len() * 256` steps.
pub fn reference_eval(
    instrs: &[DoubleInstr],
    initial: &[(Fpr, u64)],
) -> Result<DoubleReferenceOutcome, DoubleError> {
    let mut doubles: BTreeMap<u8, f64> = BTreeMap::new();
    for &(reg, bits) in initial {
        doubles.insert(reg.code(), f64::from_bits(bits));
    }
    let mut ints: BTreeMap<u8, u32> = BTreeMap::new();

    let mut labels: BTreeMap<u32, usize> = BTreeMap::new();

    for (index, instr) in instrs.iter().enumerate() {
        if let DoubleInstr::Bind { label, .. } = *instr
            && labels.insert(label.0, index).is_some()
        {
            return Err(DoubleError::DuplicateLabel(label));
        }
    }

    let mut spill_memory: BTreeMap<u32, u64> = BTreeMap::new();
    let mut flags = Flags::default();
    let mut pc = 0usize;
    let mut steps = 0usize;
    let step_limit = instrs.len().saturating_mul(256).max(256);

    while pc < instrs.len() {
        steps += 1;
        if steps > step_limit {
            return Err(DoubleError::ReferenceStepLimit { steps });
        }
        match instrs[pc] {
            DoubleInstr::Move { dst, src, .. } => {
                let value = read_double(&doubles, src);
                doubles.insert(dst.code(), value);
                pc += 1;
            }
            DoubleInstr::Binary {
                op, dst, lhs, rhs, ..
            } => {
                let left = read_double(&doubles, lhs);
                let right = read_double(&doubles, rhs);
                let value = match op {
                    DoubleOp::Add => left + right,
                    DoubleOp::Sub => left - right,
                    DoubleOp::Mul => left * right,
                    DoubleOp::Div => left / right,
                };
                doubles.insert(dst.code(), value);
                pc += 1;
            }
            DoubleInstr::Neg { dst, src, .. } => {
                let value = -read_double(&doubles, src);
                doubles.insert(dst.code(), value);
                pc += 1;
            }
            DoubleInstr::Abs { dst, src, .. } => {
                let value = read_double(&doubles, src).abs();
                doubles.insert(dst.code(), value);
                pc += 1;
            }
            DoubleInstr::Compare { lhs, rhs, .. } => {
                flags = fp_flags(read_double(&doubles, lhs), read_double(&doubles, rhs));
                pc += 1;
            }
            DoubleInstr::BranchIf {
                predicate,
                lhs,
                rhs,
                target,
                ..
            } => {
                if eval_predicate(
                    predicate,
                    read_double(&doubles, lhs),
                    read_double(&doubles, rhs),
                ) {
                    pc = *labels
                        .get(&target.0)
                        .ok_or(DoubleError::UnboundLabel(target))?;
                } else {
                    pc += 1;
                }
            }
            DoubleInstr::Branch { target, .. } => {
                pc = *labels
                    .get(&target.0)
                    .ok_or(DoubleError::UnboundLabel(target))?;
            }
            DoubleInstr::CondBranch {
                condition, target, ..
            } => {
                if eval_condition(condition, flags) {
                    pc = *labels
                        .get(&target.0)
                        .ok_or(DoubleError::UnboundLabel(target))?;
                } else {
                    pc += 1;
                }
            }
            DoubleInstr::Bind { .. } => pc += 1,
            DoubleInstr::ToInt32 {
                dst, src, checked, ..
            } => {
                let value = *doubles.get(&src.code()).unwrap_or(&0.0);
                if checked {
                    if value.is_nan() {
                        return Ok(DoubleReferenceOutcome {
                            doubles: doubles
                                .into_iter()
                                .map(|(code, value)| (code, value.to_bits()))
                                .collect(),
                            ints: ints.into_iter().collect(),
                            exited: Some(DoubleExitKind::Nan),
                        });
                    }
                    if !(-2_147_483_648.0..2_147_483_648.0).contains(&value) {
                        return Ok(DoubleReferenceOutcome {
                            doubles: doubles
                                .into_iter()
                                .map(|(code, value)| (code, value.to_bits()))
                                .collect(),
                            ints: ints.into_iter().collect(),
                            exited: Some(DoubleExitKind::OutOfRange),
                        });
                    }
                    if value.fract() != 0.0 {
                        return Ok(DoubleReferenceOutcome {
                            doubles: doubles
                                .into_iter()
                                .map(|(code, value)| (code, value.to_bits()))
                                .collect(),
                            ints: ints.into_iter().collect(),
                            exited: Some(DoubleExitKind::NonIntegral),
                        });
                    }
                }
                ints.insert(dst.code(), (value as i32) as u32);
                pc += 1;
            }
            DoubleInstr::FromInt32 { dst, src, .. } => {
                let value = *ints.get(&src.code()).unwrap_or(&0) as i32;
                doubles.insert(dst.code(), value as f64);
                pc += 1;
            }
            DoubleInstr::Spill { reg, slot, .. } => {
                let value = *doubles.get(&reg.code()).unwrap_or(&0.0);
                spill_memory.insert(slot.offset(), value.to_bits());
                pc += 1;
            }
            DoubleInstr::Reload { reg, slot, .. } => {
                let bits = *spill_memory.get(&slot.offset()).unwrap_or(&0);
                doubles.insert(reg.code(), f64::from_bits(bits));
                pc += 1;
            }
        }
    }

    Ok(DoubleReferenceOutcome {
        doubles: doubles
            .into_iter()
            .map(|(code, value)| (code, value.to_bits()))
            .collect(),
        ints: ints.into_iter().collect(),
        exited: None,
    })
}
