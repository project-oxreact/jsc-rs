// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h,
//     AssemblerCommon.h}
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITMulGenerator.cpp,
//     JITBitAndGenerator.cpp,JITBitOrGenerator.cpp,JITBitXorGenerator.cpp,
//     JITLeftShiftGenerator.cpp,JITRightShiftGenerator.cpp,GPRInfo.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Generalized, bounded macOS ARM64 Baseline integer lowering.
//!
//! This layer lowers a small explicit integer IR — moves, checked add/sub/mul,
//! bitwise and/or/xor, register and immediate shifts, compare/test, and
//! unconditional/conditional branches with named labels — into a little-endian
//! AArch64 code block. It complements [`super::lower`], which handles the boxed
//! `JSVALUE64` guard/box envelope for `op_add`/`op_sub`: [`lower_integer_ops`]
//! operates on already-unboxed 32-bit values in registers and records explicit
//! overflow slow exits, per-site metadata and resolved branch relocations.
//!
//! Every emitted word is charged against a [`Budget`] *after* its operands have
//! been validated, so range errors are reported before budget exhaustion for the
//! same instruction. All arithmetic is modelled on pinned `ARM64Assembler.h`
//! (`addSubtract*`, `logical*`, `shift*`, `dataProcessing3Source`) and
//! `MacroAssemblerARM64.h` (`branchAdd32`, `branchMul32`) plus the matching
//! `jit/JIT*Generator.cpp` snippets.
//!
//! Branch labels may be bound before or after their uses, so forward branches,
//! backward branches and loops are all supported. [`checked_relocation`] checks
//! alignment and the signed `imm26`/`imm19` range without patching or publishing
//! anything; `b`/`bl` resolve through `imm26` and `b.cond` through `imm19`.
//!
//! Live-register and spill discipline is modelled explicitly:
//! [`compute_live_ranges`] derives conservative textual live ranges,
//! [`plan_spills`] assigns 8-byte [`SpillSlot`]s when peak pressure exceeds the
//! available registers and checks the [`SpillFrame`] budget, and explicit
//! `Spill`/`Reload` instructions emit checked `str`/`ldr` with per-site
//! [`SpillRecord`] metadata. [`schedule_parallel_moves`] orders register moves
//! and rotates cycles through a scratch register, while [`Aapcs64`] enforces
//! argument/callee-saved/reserved boundaries at a call edge.
//!
//! Nothing here allocates executable memory, publishes code, or runs native
//! code; only data buffers and metadata are produced.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::{
    AArch64Encoder, AddOp, BranchForm, Condition, DataSize, EncodeError, Gpr, Label, LabelError,
    LogicalImmediate, LogicalOp, MemOp, MemSize, Shift, ShiftedImm, add_sub_imm_flags_word,
    add_sub_reg_flags_word, compare_imm_word, compare_reg_word, cond_branch_word,
    load_store_unsigned_word, logical_imm_word, logical_shifted_reg_word, mov_reg_word, mul_word,
    shift_imm_word, shift_reg_word, smull_word, sxtw_word,
};

/// A stable per-instruction identity used to key emitted metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SiteId(pub u32);

/// A logical label identity referenced by branches and bound in the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LabelId(pub u32);

/// PC-relative relocation class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelocKind {
    /// `b`/`bl` (`imm26`).
    Branch26,
    /// `b.cond` (`imm19`).
    Branch19,
}

impl RelocKind {
    fn limits(self) -> (i32, i32) {
        match self {
            Self::Branch26 => (super::BRANCH_DISP_MIN, super::BRANCH_DISP_MAX),
            Self::Branch19 => (super::COND_BRANCH_DISP_MIN, super::COND_BRANCH_DISP_MAX),
        }
    }
}

/// Errors from standalone relocation checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelocError {
    /// A site or target is not on a 4-byte boundary.
    Misaligned {
        site_offset: usize,
        target_offset: usize,
    },
    /// The word displacement does not fit the selected branch form.
    OutOfRange { kind: RelocKind, words: i32 },
    /// The byte difference does not fit a signed 32-bit word count.
    Overflow {
        site_offset: usize,
        target_offset: usize,
    },
}

impl fmt::Display for RelocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Misaligned {
                site_offset,
                target_offset,
            } => write!(
                f,
                "AArch64 relocation from {site_offset:#x} to {target_offset:#x} is not 4-byte aligned"
            ),
            Self::OutOfRange { kind, words } => {
                write!(
                    f,
                    "AArch64 {kind:?} relocation displacement {words} is out of range"
                )
            }
            Self::Overflow {
                site_offset,
                target_offset,
            } => write!(
                f,
                "AArch64 relocation from {site_offset:#x} to {target_offset:#x} overflows"
            ),
        }
    }
}

impl std::error::Error for RelocError {}

/// Check that a branch between two byte offsets is aligned and in range for its
/// form, returning the word displacement. This performs only arithmetic; no
/// bytes are patched or published.
pub fn checked_relocation(
    kind: RelocKind,
    site_offset: usize,
    target_offset: usize,
) -> Result<i32, RelocError> {
    if !site_offset.is_multiple_of(4) || !target_offset.is_multiple_of(4) {
        return Err(RelocError::Misaligned {
            site_offset,
            target_offset,
        });
    }
    let site = i64::try_from(site_offset).map_err(|_| RelocError::Overflow {
        site_offset,
        target_offset,
    })?;
    let target = i64::try_from(target_offset).map_err(|_| RelocError::Overflow {
        site_offset,
        target_offset,
    })?;
    let words = i32::try_from((target - site) / 4).map_err(|_| RelocError::Overflow {
        site_offset,
        target_offset,
    })?;
    let (min, max) = kind.limits();
    if words < min || words > max {
        return Err(RelocError::OutOfRange { kind, words });
    }
    Ok(words)
}

/// A resolved branch relocation recorded for a lowered block. Recording is not
/// publication: the bytes remain a plain in-memory buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relocation {
    pub kind: RelocKind,
    pub site: SiteId,
    pub site_offset: usize,
    pub target_label: LabelId,
    pub target_offset: usize,
}

/// A 32-bit integer operand: an explicit register or an immediate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    Reg(Gpr),
    Imm(i32),
}

impl Operand {
    #[must_use]
    pub const fn reg(reg: Gpr) -> Self {
        Self::Reg(reg)
    }

    #[must_use]
    pub const fn imm(value: i32) -> Self {
        Self::Imm(value)
    }

    #[must_use]
    pub const fn as_reg(self) -> Option<Gpr> {
        match self {
            Self::Reg(reg) => Some(reg),
            Self::Imm(_) => None,
        }
    }
}

/// Integer binary operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    /// Signed 32-bit multiply (checked when [`Instr::Binary::checked`]).
    Mul,
    And,
    Or,
    Xor,
    Lsl,
    Lsr,
    Asr,
}

impl BinOp {
    /// Whether this operation can overflow a signed 32-bit result.
    #[must_use]
    pub const fn is_checked_overflow(self) -> bool {
        matches!(self, Self::Add | Self::Sub | Self::Mul)
    }

    fn add_op(self) -> AddOp {
        match self {
            Self::Add => AddOp::Add,
            Self::Sub => AddOp::Sub,
            _ => unreachable!("add_op is only called for Add/Sub"),
        }
    }

    fn logical_op(self) -> LogicalOp {
        match self {
            Self::And => LogicalOp::And,
            Self::Or => LogicalOp::Orr,
            Self::Xor => LogicalOp::Eor,
            _ => unreachable!("logical_op is only called for bitwise ops"),
        }
    }

    fn shift_op(self) -> Shift {
        match self {
            Self::Lsl => Shift::Lsl,
            Self::Lsr => Shift::Lsr,
            Self::Asr => Shift::Asr,
            _ => unreachable!("shift_op is only called for shift ops"),
        }
    }
}

/// Compare family: `cmp`/`cmn` set flags from a difference, `test` sets flags
/// from a bitwise AND.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompareMode {
    Compare,
    Test,
}

/// A spill slot identified by its byte offset from the spill base (`sp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpillSlot(pub u32);

impl SpillSlot {
    #[must_use]
    pub const fn new(offset_bytes: u32) -> Self {
        Self(offset_bytes)
    }

    #[must_use]
    pub const fn offset(self) -> u32 {
        self.0
    }
}

/// A bounded spill frame: `bytes` of guaranteed stack space above the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpillFrame {
    pub bytes: u32,
}

impl SpillFrame {
    /// No spill space; spill and reload instructions are rejected.
    #[must_use]
    pub const fn none() -> Self {
        Self { bytes: 0 }
    }

    /// A frame of `bytes`, which must be a multiple of 8.
    pub fn new(bytes: u32) -> Result<Self, IntegerError> {
        if !bytes.is_multiple_of(8) {
            return Err(IntegerError::Malformed(
                "spill frame size must be a multiple of 8",
            ));
        }
        Ok(Self { bytes })
    }

    /// Check that `slot` is 8-byte aligned and inside the frame.
    pub fn check_slot(self, slot: SpillSlot) -> Result<(), IntegerError> {
        if !slot.offset().is_multiple_of(8) || slot.offset().saturating_add(8) > self.bytes {
            return Err(IntegerError::SpillSlotOutOfFrame {
                offset: slot.offset(),
                frame_bytes: self.bytes,
            });
        }
        Ok(())
    }
}

/// Direction of a spill metadata record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpillKind {
    Spill,
    Reload,
}

/// Metadata for an emitted spill or reload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpillRecord {
    pub site: SiteId,
    pub reg: Gpr,
    pub slot: SpillSlot,
    pub kind: SpillKind,
    pub byte_offset: usize,
}

/// Errors from parallel-move scheduling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParallelMoveError {
    /// Two moves write the same destination register.
    DuplicateDestination(Gpr),
    /// The move graph contains a cycle and no scratch register was supplied.
    CycleWithoutScratch,
    /// The supplied scratch register is also a source or destination.
    ScratchConflict(Gpr),
    /// A move names `sp` or `zr`, which are not general move operands here.
    ReservedRegister(Gpr),
}

impl fmt::Display for ParallelMoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::DuplicateDestination(reg) => {
                write!(f, "parallel moves write {reg} more than once")
            }
            Self::CycleWithoutScratch => {
                write!(
                    f,
                    "parallel moves contain a cycle and no scratch register is free"
                )
            }
            Self::ScratchConflict(reg) => {
                write!(f, "parallel-move scratch register {reg} is a move operand")
            }
            Self::ReservedRegister(reg) => {
                write!(f, "parallel move may not name reserved register {reg}")
            }
        }
    }
}

impl std::error::Error for ParallelMoveError {}

/// AAPCS64 register class, with the Darwin platform register treated as reserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AbiRegClass {
    /// `x0..x7`: argument/result registers (caller-saved).
    Argument,
    /// Other caller-saved registers (`x8..x17`).
    CallerSaved,
    /// `x19..x28`, `fp`, `lr`: callee-saved or otherwise preserved.
    CalleeSaved,
    /// `x18` (Darwin platform), `sp`, `zr`.
    Reserved,
}

/// Errors from ABI boundary checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbiError {
    /// A clobber list names a reserved register.
    ReservedRegister(Gpr),
    /// A call boundary would clobber callee-saved registers.
    ClobbersCalleeSaved(Vec<u8>),
    /// An argument index outside `0..8` was requested.
    ArgumentIndexOutOfRange(u8),
}

impl fmt::Display for AbiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReservedRegister(reg) => {
                write!(f, "reserved register {reg} may not be clobbered")
            }
            Self::ClobbersCalleeSaved(regs) => {
                write!(f, "call boundary clobbers callee-saved registers {regs:?}")
            }
            Self::ArgumentIndexOutOfRange(index) => {
                write!(f, "argument index {index} is outside 0..=7")
            }
        }
    }
}

impl std::error::Error for AbiError {}

/// Minimal AAPCS64 boundary model for macOS ARM64.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Aapcs64;

impl Aapcs64 {
    /// Number of argument/result registers (`x0..x7`).
    pub const ARGUMENT_COUNT: u8 = 8;

    /// Classify a general-purpose register.
    #[must_use]
    pub fn class(reg: Gpr) -> AbiRegClass {
        if reg.is_sp() || reg.is_zr() {
            return AbiRegClass::Reserved;
        }
        match reg.code() {
            0..=7 => AbiRegClass::Argument,
            18 => AbiRegClass::Reserved,
            19..=28 => AbiRegClass::CalleeSaved,
            29 | 30 => AbiRegClass::CalleeSaved,
            _ => AbiRegClass::CallerSaved,
        }
    }

    /// Position of an argument register in `x0..x7`.
    #[must_use]
    pub fn argument_index(reg: Gpr) -> Option<u8> {
        match Self::class(reg) {
            AbiRegClass::Argument => Some(reg.code()),
            _ => None,
        }
    }

    /// Validate a call boundary given the registers a callee would clobber.
    ///
    /// Reserved registers and any callee-saved register are rejected; caller
    /// and argument registers are permitted because the caller owns them.
    pub fn check_call_boundary(clobbers: &[Gpr]) -> Result<(), AbiError> {
        let mut callee_saved = Vec::new();
        for &reg in clobbers {
            match Self::class(reg) {
                AbiRegClass::Reserved => return Err(AbiError::ReservedRegister(reg)),
                AbiRegClass::CalleeSaved => {
                    let code = reg.code();
                    if !callee_saved.contains(&code) {
                        callee_saved.push(code);
                    }
                }
                AbiRegClass::Argument | AbiRegClass::CallerSaved => {}
            }
        }
        if callee_saved.is_empty() {
            Ok(())
        } else {
            callee_saved.sort_unstable();
            Err(AbiError::ClobbersCalleeSaved(callee_saved))
        }
    }
}

/// One instruction in the bounded integer IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instr {
    Move {
        site: SiteId,
        dst: Gpr,
        src: Operand,
    },
    Binary {
        site: SiteId,
        op: BinOp,
        dst: Gpr,
        lhs: Operand,
        rhs: Operand,
        /// Emit a checked form with an overflow slow exit (Add/Sub/Mul only).
        checked: bool,
    },
    Compare {
        site: SiteId,
        mode: CompareMode,
        lhs: Gpr,
        rhs: Operand,
    },
    /// Unconditional `b label`.
    Branch { site: SiteId, target: LabelId },
    /// Conditional `b.cond label`.
    CondBranch {
        site: SiteId,
        condition: Condition,
        target: LabelId,
    },
    /// Bind `label` to the current offset.
    Bind { site: SiteId, label: LabelId },
    /// Store a 64-bit register to a spill slot (`str xreg, [sp, #slot]`).
    Spill {
        site: SiteId,
        reg: Gpr,
        slot: SpillSlot,
    },
    /// Load a 64-bit register from a spill slot (`ldr xreg, [sp, #slot]`).
    Reload {
        site: SiteId,
        reg: Gpr,
        slot: SpillSlot,
    },
}

impl Instr {
    /// Site identity of this instruction.
    #[must_use]
    pub const fn site(self) -> SiteId {
        match self {
            Self::Move { site, .. }
            | Self::Binary { site, .. }
            | Self::Compare { site, .. }
            | Self::Branch { site, .. }
            | Self::CondBranch { site, .. }
            | Self::Bind { site, .. }
            | Self::Spill { site, .. }
            | Self::Reload { site, .. } => site,
        }
    }
}

/// Scratch register pair for the bounded integer lowerer.
///
/// `scratch` and `scratch2` are used for constant materialization and the
/// checked-multiply `smull`/`sxtw` sequence. They must be distinct and may not
/// be `sp`, `zr`, `fp` or `lr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntContract {
    pub scratch: Gpr,
    pub scratch2: Gpr,
}

impl IntContract {
    /// Pinned `GPRInfo.h`/`MacroAssemblerARM64.h` temporaries `ip0`/`ip1`.
    pub const BASELINE: Self = Self {
        scratch: Gpr::X16,
        scratch2: Gpr::X17,
    };

    /// Validate both scratch registers.
    pub fn validate(self) -> Result<(), IntegerError> {
        for reg in [self.scratch, self.scratch2] {
            if reg.is_sp() || reg.is_zr() {
                return Err(IntegerError::InvalidContract(
                    "scratch registers may not be sp or zr",
                ));
            }
            if reg.code() == Gpr::FP.code() || reg.code() == Gpr::LR.code() {
                return Err(IntegerError::InvalidContract(
                    "scratch registers may not be fp or lr",
                ));
            }
        }
        if self.scratch.code() == self.scratch2.code() {
            return Err(IntegerError::InvalidContract(
                "scratch registers must be distinct",
            ));
        }
        Ok(())
    }
}

impl Default for IntContract {
    fn default() -> Self {
        Self::BASELINE
    }
}

/// Upper bounds for a single lowered block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetLimit {
    /// Maximum number of 4-byte instructions (words).
    pub max_words: u32,
    /// Maximum number of bytes.
    pub max_bytes: u32,
}

impl BudgetLimit {
    /// A limit expressed in words, with `max_bytes = 4 * max_words`.
    #[must_use]
    pub const fn per_words(max_words: u32) -> Self {
        Self {
            max_words,
            max_bytes: max_words.saturating_mul(4),
        }
    }
}

impl Default for BudgetLimit {
    fn default() -> Self {
        Self::per_words(4096)
    }
}

/// Consumed-word/byte accounting for one lowered block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    limit: BudgetLimit,
    used_words: u32,
    used_bytes: u32,
}

impl Budget {
    #[must_use]
    pub const fn new(limit: BudgetLimit) -> Self {
        Self {
            limit,
            used_words: 0,
            used_bytes: 0,
        }
    }

    #[must_use]
    pub const fn limit(self) -> BudgetLimit {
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

    fn charge(&mut self, words: u32) -> Result<(), IntegerError> {
        let used_words = self.used_words.saturating_add(words);
        let used_bytes = self.used_bytes.saturating_add(words.saturating_mul(4));
        if used_words > self.limit.max_words || used_bytes > self.limit.max_bytes {
            return Err(IntegerError::BudgetExceeded {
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

/// Why control leaves the integer fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegerSlowExitKind {
    /// A checked 32-bit operation overflowed signed `i32` range.
    Int32Overflow,
}

/// A linked overflow exit emitted for a checked site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegerSlowExit {
    /// Site that produced the exit.
    pub site: SiteId,
    /// Reason for the exit.
    pub kind: IntegerSlowExitKind,
    /// Operation that overflowed.
    pub op: BinOp,
    /// Byte offset of the conditional branch.
    pub site_offset: usize,
    /// Linked slow-path entry offset.
    pub target_offset: usize,
    /// Branch instruction form.
    pub form: BranchForm,
}

/// Per-site byte extent metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteRecord {
    pub site: SiteId,
    pub byte_start: usize,
    pub byte_end: usize,
    pub words: u32,
}

/// A lowered integer code block plus budget, site and slow-exit metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweredIntegerBlock {
    pub bytes: Vec<u8>,
    pub sites: Vec<SiteRecord>,
    pub slow_exits: Vec<IntegerSlowExit>,
    pub relocations: Vec<Relocation>,
    pub spills: Vec<SpillRecord>,
    pub slow_path_offset: usize,
    pub budget: Budget,
}

impl LoweredIntegerBlock {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn sites(&self) -> &[SiteRecord] {
        &self.sites
    }

    #[must_use]
    pub fn slow_exits(&self) -> &[IntegerSlowExit] {
        &self.slow_exits
    }

    /// Resolved branch relocations in emission order.
    #[must_use]
    pub fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }

    /// Emitted spill/reload metadata in emission order.
    #[must_use]
    pub fn spills(&self) -> &[SpillRecord] {
        &self.spills
    }

    /// Whether each slow exit targets the shared slow-path entry.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits
            .iter()
            .all(|exit| exit.target_offset == self.slow_path_offset)
    }
}

/// Errors from bounded integer lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegerError {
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
    /// An immediate shift amount is outside `0..=31` for a 32-bit shift.
    ShiftAmountOutOfRange {
        amount: i32,
    },
    /// A branch referenced a label that was never bound.
    UnboundLabel(LabelId),
    /// A label was bound more than once.
    DuplicateLabel(LabelId),
    /// A relocation failed its alignment or range check.
    Relocation(RelocError),
    /// The reference model exceeded its bounded step count (possible loop).
    ReferenceStepLimit {
        steps: usize,
    },
    /// A spill slot is unaligned or outside the declared frame.
    SpillSlotOutOfFrame {
        offset: u32,
        frame_bytes: u32,
    },
    /// Spill planning needs more frame bytes than were declared.
    SpillFrameExceeded {
        needed_bytes: u32,
        frame_bytes: u32,
    },
    /// Parallel-move scheduling failed.
    ParallelMove(ParallelMoveError),
}

impl fmt::Display for IntegerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContract(reason) => {
                write!(f, "invalid ARM64 integer contract: {reason}")
            }
            Self::Malformed(reason) => write!(f, "malformed ARM64 integer plan: {reason}"),
            Self::Unsupported(reason) => write!(f, "unsupported ARM64 integer lowering: {reason}"),
            Self::Encode(error) => write!(f, "AArch64 encode error: {error}"),
            Self::Label(error) => write!(f, "AArch64 label error: {error}"),
            Self::BudgetExceeded {
                requested_words,
                used_words,
                max_words,
            } => write!(
                f,
                "ARM64 integer budget exceeded: requested {requested_words} words after {used_words} of {max_words}"
            ),
            Self::ShiftAmountOutOfRange { amount } => {
                write!(f, "ARM64 immediate shift amount {amount} is outside 0..=31")
            }
            Self::UnboundLabel(label) => {
                write!(f, "ARM64 integer label {} was never bound", label.0)
            }
            Self::DuplicateLabel(label) => {
                write!(f, "ARM64 integer label {} was bound twice", label.0)
            }
            Self::Relocation(error) => write!(f, "AArch64 relocation error: {error}"),
            Self::ReferenceStepLimit { steps } => {
                write!(f, "ARM64 reference model exceeded {steps} steps")
            }
            Self::SpillSlotOutOfFrame {
                offset,
                frame_bytes,
            } => write!(
                f,
                "ARM64 spill slot at {offset} is unaligned or beyond the {frame_bytes}-byte frame"
            ),
            Self::SpillFrameExceeded {
                needed_bytes,
                frame_bytes,
            } => write!(
                f,
                "ARM64 spill plan needs {needed_bytes} bytes but the frame has {frame_bytes}"
            ),
            Self::ParallelMove(error) => write!(f, "ARM64 parallel move error: {error}"),
        }
    }
}

impl std::error::Error for IntegerError {}

impl From<EncodeError> for IntegerError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<LabelError> for IntegerError {
    fn from(error: LabelError) -> Self {
        Self::Label(error)
    }
}

impl From<RelocError> for IntegerError {
    fn from(error: RelocError) -> Self {
        Self::Relocation(error)
    }
}

impl From<ParallelMoveError> for IntegerError {
    fn from(error: ParallelMoveError) -> Self {
        Self::ParallelMove(error)
    }
}

struct PendingSlow {
    site: SiteId,
    label: Label,
    kind: IntegerSlowExitKind,
    op: BinOp,
    site_offset: usize,
    cond: Condition,
}

/// Bounded emitter that charges the budget before each word.
struct BoundedEmitter {
    enc: AArch64Encoder,
    budget: Budget,
}

impl BoundedEmitter {
    fn new(limit: BudgetLimit) -> Self {
        Self {
            enc: AArch64Encoder::new(),
            budget: Budget::new(limit),
        }
    }

    fn len(&self) -> usize {
        self.enc.len()
    }

    fn charge(&mut self, words: u32) -> Result<(), IntegerError> {
        self.budget.charge(words)
    }

    /// Validate `word`, charge one word, then emit it.
    fn emit(&mut self, word: Result<u32, EncodeError>) -> Result<usize, IntegerError> {
        let word = word?;
        self.charge(1)?;
        Ok(self.enc.emit_instruction_word(word))
    }

    fn emit_materialize(&mut self, value: u32, rd: Gpr) -> Result<(), IntegerError> {
        let words = if value >> 16 == 0 { 1 } else { 2 };
        self.charge(words)?;
        self.enc.materialize_u32(value, rd);
        Ok(())
    }

    fn new_label(&mut self) -> Label {
        self.enc.new_label()
    }

    fn b_label(&mut self, label: Label) -> Result<usize, IntegerError> {
        self.charge(1)?;
        Ok(self.enc.b_label(label)?)
    }

    fn b_cond_label(&mut self, cond: Condition, label: Label) -> Result<usize, IntegerError> {
        // Reject unconditional AL before charging so range/condition errors win.
        let _ = cond_branch_word(cond, 0)?;
        self.charge(1)?;
        Ok(self.enc.b_cond_label(cond, label)?)
    }

    fn bind_label(&mut self, label: Label) -> Result<usize, IntegerError> {
        Ok(self.enc.bind_label(label)?)
    }

    fn label_bound_offset(&self, label: Label) -> Option<Option<usize>> {
        self.enc.label_bound_offset(label)
    }

    fn resolve_labels(&mut self) -> Result<usize, IntegerError> {
        Ok(self.enc.resolve_labels()?)
    }

    fn finish(self) -> (Vec<u8>, Budget) {
        (self.enc.into_bytes(), self.budget)
    }
}

fn materialization_temp(contract: IntContract, forbidden: &[Gpr]) -> Result<Gpr, IntegerError> {
    for candidate in [contract.scratch, contract.scratch2] {
        if !forbidden.iter().any(|reg| reg.code() == candidate.code()) {
            return Ok(candidate);
        }
    }
    Err(IntegerError::Unsupported(
        "no scratch register is free for constant materialization",
    ))
}

fn flip(op: AddOp) -> AddOp {
    match op {
        AddOp::Add => AddOp::Sub,
        AddOp::Sub => AddOp::Add,
    }
}

/// Lower a bounded integer block with the pinned [`IntContract::BASELINE`] and
/// no spill frame (spill/reload instructions are rejected).
pub fn lower_integer_ops(
    instrs: &[Instr],
    limit: BudgetLimit,
) -> Result<LoweredIntegerBlock, IntegerError> {
    lower_integer_ops_with_frame(instrs, IntContract::BASELINE, limit, SpillFrame::none())
}

/// Lower a bounded integer block with an explicit scratch contract and no spill
/// frame.
pub fn lower_integer_ops_with_contract(
    instrs: &[Instr],
    contract: IntContract,
    limit: BudgetLimit,
) -> Result<LoweredIntegerBlock, IntegerError> {
    lower_integer_ops_with_frame(instrs, contract, limit, SpillFrame::none())
}

/// Lower a bounded integer block with an explicit scratch contract and spill
/// frame. `Spill`/`Reload` instructions outside the frame are rejected.
pub fn lower_integer_ops_with_frame(
    instrs: &[Instr],
    contract: IntContract,
    limit: BudgetLimit,
    frame: SpillFrame,
) -> Result<LoweredIntegerBlock, IntegerError> {
    contract.validate()?;
    let mut em = BoundedEmitter::new(limit);
    let mut site_map: BTreeMap<u32, SiteRecord> = BTreeMap::new();
    let mut pending_slow: Vec<PendingSlow> = Vec::new();
    let mut spills: Vec<SpillRecord> = Vec::new();
    let mut label_map: BTreeMap<u32, Label> = BTreeMap::new();
    let mut pending_relocs: Vec<PendingReloc> = Vec::new();

    for instr in instrs {
        let site = instr.site();
        let start = em.len();
        match *instr {
            Instr::Branch { target, .. } => {
                let label = label_for(&mut em, &mut label_map, target);
                let site_offset = em.b_label(label)?;
                pending_relocs.push(PendingReloc {
                    site,
                    kind: RelocKind::Branch26,
                    target,
                    site_offset,
                });
            }
            Instr::CondBranch {
                condition, target, ..
            } => {
                // Validate the condition before creating labels or charging.
                let _ = cond_branch_word(condition, 0)?;
                let label = label_for(&mut em, &mut label_map, target);
                let site_offset = em.b_cond_label(condition, label)?;
                pending_relocs.push(PendingReloc {
                    site,
                    kind: RelocKind::Branch19,
                    target,
                    site_offset,
                });
            }
            Instr::Bind { label, .. } => {
                let enc_label = label_for(&mut em, &mut label_map, label);
                match em.label_bound_offset(enc_label) {
                    Some(Some(_)) => return Err(IntegerError::DuplicateLabel(label)),
                    Some(None) => {
                        em.bind_label(enc_label)?;
                    }
                    None => return Err(IntegerError::UnboundLabel(label)),
                }
            }
            Instr::Spill { reg, slot, .. } => {
                // Validate the slot before charging so range errors win.
                frame.check_slot(slot)?;
                let word = load_store_unsigned_word(
                    MemSize::X,
                    MemOp::Store,
                    reg,
                    Gpr::SP,
                    i64::from(slot.offset()),
                )?;
                let byte_offset = em.emit(Ok(word))?;
                spills.push(SpillRecord {
                    site,
                    reg,
                    slot,
                    kind: SpillKind::Spill,
                    byte_offset,
                });
            }
            Instr::Reload { reg, slot, .. } => {
                frame.check_slot(slot)?;
                let word = load_store_unsigned_word(
                    MemSize::X,
                    MemOp::Load,
                    reg,
                    Gpr::SP,
                    i64::from(slot.offset()),
                )?;
                let byte_offset = em.emit(Ok(word))?;
                spills.push(SpillRecord {
                    site,
                    reg,
                    slot,
                    kind: SpillKind::Reload,
                    byte_offset,
                });
            }
            other => lower_instr(&mut em, contract, other, &mut pending_slow)?,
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

    // Every referenced label must have been bound before resolution.
    for (&id, &label) in &label_map {
        if em.label_bound_offset(label) == Some(None) {
            return Err(IntegerError::UnboundLabel(LabelId(id)));
        }
    }

    let slow_path_offset = em.len();
    for exit in &pending_slow {
        em.bind_label(exit.label)?;
    }
    em.resolve_labels()?;

    let slow_exits = pending_slow
        .into_iter()
        .map(|exit| IntegerSlowExit {
            site: exit.site,
            kind: exit.kind,
            op: exit.op,
            site_offset: exit.site_offset,
            target_offset: slow_path_offset,
            form: BranchForm::Conditional(exit.cond),
        })
        .collect();

    let mut relocations = Vec::with_capacity(pending_relocs.len());
    for reloc in pending_relocs {
        let label = *label_map
            .get(&reloc.target.0)
            .ok_or(IntegerError::UnboundLabel(reloc.target))?;
        let target_offset = em
            .label_bound_offset(label)
            .flatten()
            .ok_or(IntegerError::UnboundLabel(reloc.target))?;
        // Re-check alignment and range as an explicit relocation record.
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
    Ok(LoweredIntegerBlock {
        bytes,
        sites: site_map.into_values().collect(),
        slow_exits,
        relocations,
        spills,
        slow_path_offset,
        budget,
    })
}

struct PendingReloc {
    site: SiteId,
    kind: RelocKind,
    target: LabelId,
    site_offset: usize,
}

fn label_for(em: &mut BoundedEmitter, map: &mut BTreeMap<u32, Label>, id: LabelId) -> Label {
    if let Some(&label) = map.get(&id.0) {
        return label;
    }
    let label = em.new_label();
    map.insert(id.0, label);
    label
}

fn lower_instr(
    em: &mut BoundedEmitter,
    contract: IntContract,
    instr: Instr,
    pending: &mut Vec<PendingSlow>,
) -> Result<(), IntegerError> {
    match instr {
        Instr::Move { site: _, dst, src } => match src {
            Operand::Reg(src_reg) => {
                if dst.code() != src_reg.code() {
                    em.emit(Ok(mov_reg_word(DataSize::W, dst, src_reg)))?;
                }
            }
            Operand::Imm(value) => em.emit_materialize(value as u32, dst)?,
        },
        Instr::Binary {
            site,
            op,
            dst,
            lhs,
            rhs,
            checked,
        } => lower_binary(
            em,
            contract,
            BinaryOutput { site, dst, checked },
            op,
            lhs,
            rhs,
            pending,
        )?,
        Instr::Compare {
            site: _,
            mode,
            lhs,
            rhs,
        } => lower_compare(em, contract, mode, lhs, rhs)?,
        Instr::Branch { .. }
        | Instr::CondBranch { .. }
        | Instr::Bind { .. }
        | Instr::Spill { .. }
        | Instr::Reload { .. } => {
            return Err(IntegerError::Malformed(
                "control-flow or spill instruction reached the scalar lowerer",
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct BinaryOutput {
    site: SiteId,
    dst: Gpr,
    checked: bool,
}

fn lower_binary(
    em: &mut BoundedEmitter,
    contract: IntContract,
    output: BinaryOutput,
    op: BinOp,
    lhs: Operand,
    rhs: Operand,
    pending: &mut Vec<PendingSlow>,
) -> Result<(), IntegerError> {
    let BinaryOutput { dst, checked, .. } = output;
    if checked && !op.is_checked_overflow() {
        return Err(IntegerError::Malformed(
            "checked flag is only valid for add/sub/mul",
        ));
    }
    let lhs_reg = lhs
        .as_reg()
        .ok_or(IntegerError::Unsupported("binary lhs must be a register"))?;
    match op {
        BinOp::Add | BinOp::Sub => lower_add_sub(em, contract, output, op, lhs_reg, rhs, pending),
        BinOp::Mul => lower_mul(em, contract, output, lhs_reg, rhs, pending),
        BinOp::And | BinOp::Or | BinOp::Xor => {
            lower_bitwise(em, contract, dst, lhs_reg, rhs, op.logical_op())
        }
        BinOp::Lsl | BinOp::Lsr | BinOp::Asr => lower_shift(em, dst, lhs_reg, rhs, op.shift_op()),
    }
}

fn lower_add_sub(
    em: &mut BoundedEmitter,
    contract: IntContract,
    output: BinaryOutput,
    op: BinOp,
    lhs_reg: Gpr,
    rhs: Operand,
    pending: &mut Vec<PendingSlow>,
) -> Result<(), IntegerError> {
    let BinaryOutput { site, dst, checked } = output;
    let add_op = op.add_op();
    match rhs {
        Operand::Reg(reg) => {
            em.emit(add_sub_reg_flags_word(
                DataSize::W,
                add_op,
                checked,
                dst,
                lhs_reg,
                reg,
                Shift::Lsl,
                0,
            ))?;
        }
        Operand::Imm(value) => {
            if let Some(shifted) = ShiftedImm::from_i32(value) {
                let effective = if shifted.inverted {
                    flip(add_op)
                } else {
                    add_op
                };
                em.emit(add_sub_imm_flags_word(
                    DataSize::W,
                    effective,
                    checked,
                    dst,
                    lhs_reg,
                    shifted.imm12,
                    shifted.shift,
                ))?;
            } else {
                let temp = materialization_temp(contract, &[lhs_reg])?;
                em.emit_materialize(value as u32, temp)?;
                em.emit(add_sub_reg_flags_word(
                    DataSize::W,
                    add_op,
                    checked,
                    dst,
                    lhs_reg,
                    temp,
                    Shift::Lsl,
                    0,
                ))?;
            }
        }
    }
    if checked {
        let label = em.new_label();
        let site_offset = em.b_cond_label(Condition::Vs, label)?;
        pending.push(PendingSlow {
            site,
            label,
            kind: IntegerSlowExitKind::Int32Overflow,
            op,
            site_offset,
            cond: Condition::Vs,
        });
    }
    Ok(())
}

fn lower_mul(
    em: &mut BoundedEmitter,
    contract: IntContract,
    output: BinaryOutput,
    lhs_reg: Gpr,
    rhs: Operand,
    pending: &mut Vec<PendingSlow>,
) -> Result<(), IntegerError> {
    let BinaryOutput { site, dst, checked } = output;
    let rhs_reg = rhs.as_reg().ok_or(IntegerError::Unsupported(
        "multiply requires a register right operand; move constants first",
    ))?;
    if !checked {
        em.emit(Ok(mul_word(DataSize::W, dst, lhs_reg, rhs_reg)))?;
        return Ok(());
    }
    // Signed 32-bit overflow check: widen to 64 bits, sign-extend the low word,
    // and compare. `smull`/`sxtw` mirror `branchMul32`'s widening sequence.
    let product = contract.scratch;
    let extended = contract.scratch2;
    em.emit(Ok(smull_word(product, lhs_reg, rhs_reg)))?;
    em.emit(sxtw_word(extended, product))?;
    em.emit(compare_reg_word(
        DataSize::X,
        AddOp::Sub,
        product,
        extended,
        Shift::Lsl,
        0,
    ))?;
    let label = em.new_label();
    let site_offset = em.b_cond_label(Condition::Ne, label)?;
    pending.push(PendingSlow {
        site,
        label,
        kind: IntegerSlowExitKind::Int32Overflow,
        op: BinOp::Mul,
        site_offset,
        cond: Condition::Ne,
    });
    // Keep only the low 32 bits, zero-extending bits 32..63.
    em.emit(Ok(mov_reg_word(DataSize::W, dst, product)))?;
    Ok(())
}

fn lower_bitwise(
    em: &mut BoundedEmitter,
    contract: IntContract,
    dst: Gpr,
    lhs_reg: Gpr,
    rhs: Operand,
    logical: LogicalOp,
) -> Result<(), IntegerError> {
    match rhs {
        Operand::Reg(reg) => {
            em.emit(logical_shifted_reg_word(
                DataSize::W,
                logical,
                dst,
                lhs_reg,
                reg,
                Shift::Lsl,
                0,
                false,
            ))?;
        }
        Operand::Imm(value) => {
            if let Some(imm) = LogicalImmediate::create32(value as u32) {
                em.emit(logical_imm_word(DataSize::W, logical, dst, lhs_reg, imm))?;
            } else {
                let temp = materialization_temp(contract, &[lhs_reg])?;
                em.emit_materialize(value as u32, temp)?;
                em.emit(logical_shifted_reg_word(
                    DataSize::W,
                    logical,
                    dst,
                    lhs_reg,
                    temp,
                    Shift::Lsl,
                    0,
                    false,
                ))?;
            }
        }
    }
    Ok(())
}

fn lower_shift(
    em: &mut BoundedEmitter,
    dst: Gpr,
    lhs_reg: Gpr,
    rhs: Operand,
    shift: Shift,
) -> Result<(), IntegerError> {
    match rhs {
        Operand::Reg(reg) => {
            em.emit(shift_reg_word(DataSize::W, shift, dst, lhs_reg, reg))?;
        }
        Operand::Imm(value) => {
            let amount = u32::try_from(value)
                .ok()
                .filter(|&amount| amount < 32)
                .ok_or(IntegerError::ShiftAmountOutOfRange { amount: value })?;
            em.emit(shift_imm_word(DataSize::W, shift, dst, lhs_reg, amount))?;
        }
    }
    Ok(())
}

fn lower_compare(
    em: &mut BoundedEmitter,
    contract: IntContract,
    mode: CompareMode,
    lhs: Gpr,
    rhs: Operand,
) -> Result<(), IntegerError> {
    match mode {
        CompareMode::Compare => match rhs {
            Operand::Reg(reg) => {
                em.emit(compare_reg_word(
                    DataSize::W,
                    AddOp::Sub,
                    lhs,
                    reg,
                    Shift::Lsl,
                    0,
                ))?;
            }
            Operand::Imm(value) => {
                if let Some(shifted) = ShiftedImm::from_i32(value) {
                    let op = if shifted.inverted {
                        AddOp::Add
                    } else {
                        AddOp::Sub
                    };
                    em.emit(compare_imm_word(
                        DataSize::W,
                        op,
                        lhs,
                        shifted.imm12,
                        shifted.shift,
                    ))?;
                } else {
                    let temp = materialization_temp(contract, &[lhs])?;
                    em.emit_materialize(value as u32, temp)?;
                    em.emit(compare_reg_word(
                        DataSize::W,
                        AddOp::Sub,
                        lhs,
                        temp,
                        Shift::Lsl,
                        0,
                    ))?;
                }
            }
        },
        CompareMode::Test => match rhs {
            Operand::Reg(reg) => {
                em.emit(logical_shifted_reg_word(
                    DataSize::W,
                    LogicalOp::Ands,
                    Gpr::ZR,
                    lhs,
                    reg,
                    Shift::Lsl,
                    0,
                    false,
                ))?;
            }
            Operand::Imm(value) => {
                if let Some(imm) = LogicalImmediate::create32(value as u32) {
                    em.emit(logical_imm_word(
                        DataSize::W,
                        LogicalOp::Ands,
                        Gpr::ZR,
                        lhs,
                        imm,
                    ))?;
                } else {
                    let temp = materialization_temp(contract, &[lhs])?;
                    em.emit_materialize(value as u32, temp)?;
                    em.emit(logical_shifted_reg_word(
                        DataSize::W,
                        LogicalOp::Ands,
                        Gpr::ZR,
                        lhs,
                        temp,
                        Shift::Lsl,
                        0,
                        false,
                    ))?;
                }
            }
        },
    }
    Ok(())
}

/// Outcome of the pure-Rust reference model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceOutcome {
    /// Final low-32-bit register contents, keyed by register code.
    pub registers: Vec<(u8, u32)>,
    /// Whether a checked operation left through the overflow path.
    pub overflowed: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    n: bool,
    z: bool,
    c: bool,
    v: bool,
}

fn flags_add(left: u32, right: u32) -> Flags {
    let sum = left.wrapping_add(right);
    Flags {
        n: (sum as i32) < 0,
        z: sum == 0,
        c: sum < left,
        v: (left as i32).checked_add(right as i32).is_none(),
    }
}

fn flags_sub(left: u32, right: u32) -> Flags {
    let diff = left.wrapping_sub(right);
    Flags {
        n: (diff as i32) < 0,
        z: diff == 0,
        c: left >= right,
        v: (left as i32).checked_sub(right as i32).is_none(),
    }
}

fn flags_test(left: u32, right: u32) -> Flags {
    let bits = left & right;
    Flags {
        n: (bits as i32) < 0,
        z: bits == 0,
        c: false,
        v: false,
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

/// Evaluate the integer IR with wrapping 32-bit semantics, mirroring the
/// lowering's operand rules, overflow exits and conditional branches without
/// executing machine code.
///
/// `initial` seeds register values (low 32 bits used). The model stops on the
/// first checked overflow and reports it. Control flow is bounded: exceeding
/// `instrs.len() * 256` executed instructions (a likely non-terminating loop)
/// returns [`IntegerError::ReferenceStepLimit`].
pub fn reference_eval(
    instrs: &[Instr],
    initial: &[(Gpr, i32)],
) -> Result<ReferenceOutcome, IntegerError> {
    let mut regs: BTreeMap<u8, u32> = BTreeMap::new();
    for &(reg, value) in initial {
        regs.insert(reg.code(), value as u32);
    }
    let read = |regs: &BTreeMap<u8, u32>, operand: Operand| -> Result<u32, IntegerError> {
        match operand {
            Operand::Reg(reg) => Ok(*regs.get(&reg.code()).unwrap_or(&0)),
            Operand::Imm(value) => Ok(value as u32),
        }
    };

    let mut labels: BTreeMap<u32, usize> = BTreeMap::new();
    for (index, instr) in instrs.iter().enumerate() {
        if let Instr::Bind { label, .. } = *instr
            && labels.insert(label.0, index).is_some()
        {
            return Err(IntegerError::DuplicateLabel(label));
        }
    }

    let mut spill_memory: BTreeMap<u32, u32> = BTreeMap::new();
    let mut flags = Flags::default();
    let mut pc = 0usize;
    let mut steps = 0usize;
    let step_limit = instrs.len().saturating_mul(256).max(256);

    while pc < instrs.len() {
        steps += 1;
        if steps > step_limit {
            return Err(IntegerError::ReferenceStepLimit { steps });
        }
        match instrs[pc] {
            Instr::Move { dst, src, .. } => {
                let value = read(&regs, src)?;
                regs.insert(dst.code(), value);
                pc += 1;
            }
            Instr::Binary {
                op,
                dst,
                lhs,
                rhs,
                checked,
                ..
            } => {
                if checked && !op.is_checked_overflow() {
                    return Err(IntegerError::Malformed(
                        "checked flag is only valid for add/sub/mul",
                    ));
                }
                let left = read(&regs, lhs)?;
                let right = read(&regs, rhs)?;
                let mut new_flags = None;
                let result = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let (left_i, right_i) = (left as i32, right as i32);
                        let checked_result = match op {
                            BinOp::Add => left_i.checked_add(right_i),
                            BinOp::Sub => left_i.checked_sub(right_i),
                            BinOp::Mul => left_i.checked_mul(right_i),
                            _ => unreachable!(),
                        };
                        match checked_result {
                            Some(value) => {
                                if checked {
                                    new_flags = Some(match op {
                                        BinOp::Add => flags_add(left, right),
                                        BinOp::Sub => flags_sub(left, right),
                                        // `cmp` after the widened multiply covers
                                        // the overflow check and leaves Z set.
                                        _ => Flags {
                                            n: false,
                                            z: true,
                                            c: true,
                                            v: false,
                                        },
                                    });
                                }
                                value as u32
                            }
                            None if checked => {
                                return Ok(ReferenceOutcome {
                                    registers: regs.into_iter().collect(),
                                    overflowed: true,
                                });
                            }
                            None => match op {
                                BinOp::Add => left.wrapping_add(right),
                                BinOp::Sub => left.wrapping_sub(right),
                                _ => left.wrapping_mul(right),
                            },
                        }
                    }
                    BinOp::And => left & right,
                    BinOp::Or => left | right,
                    BinOp::Xor => left ^ right,
                    BinOp::Lsl | BinOp::Lsr | BinOp::Asr => {
                        let amount = match rhs {
                            Operand::Imm(value) => u32::try_from(value)
                                .ok()
                                .filter(|&amount| amount < 32)
                                .ok_or(IntegerError::ShiftAmountOutOfRange { amount: value })?,
                            Operand::Reg(_) => right & 31,
                        };
                        match op {
                            BinOp::Lsl => left << amount,
                            BinOp::Lsr => left >> amount,
                            BinOp::Asr => ((left as i32) >> amount) as u32,
                            _ => unreachable!(),
                        }
                    }
                };
                if let Some(flags_value) = new_flags {
                    flags = flags_value;
                }
                regs.insert(dst.code(), result);
                pc += 1;
            }
            Instr::Compare { mode, lhs, rhs, .. } => {
                let left = *regs.get(&lhs.code()).unwrap_or(&0);
                let right = read(&regs, rhs)?;
                flags = match mode {
                    CompareMode::Compare => flags_sub(left, right),
                    CompareMode::Test => flags_test(left, right),
                };
                pc += 1;
            }
            Instr::Branch { target, .. } => {
                pc = *labels
                    .get(&target.0)
                    .ok_or(IntegerError::UnboundLabel(target))?;
            }
            Instr::CondBranch {
                condition, target, ..
            } => {
                if eval_condition(condition, flags) {
                    pc = *labels
                        .get(&target.0)
                        .ok_or(IntegerError::UnboundLabel(target))?;
                } else {
                    pc += 1;
                }
            }
            Instr::Bind { .. } => pc += 1,
            Instr::Spill { reg, slot, .. } => {
                let value = *regs.get(&reg.code()).unwrap_or(&0);
                spill_memory.insert(slot.offset(), value);
                pc += 1;
            }
            Instr::Reload { reg, slot, .. } => {
                let value = *spill_memory.get(&slot.offset()).unwrap_or(&0);
                regs.insert(reg.code(), value);
                pc += 1;
            }
        }
    }

    Ok(ReferenceOutcome {
        registers: regs.into_iter().collect(),
        overflowed: false,
    })
}

/// A conservative textual live range for one register, in instruction indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveRange {
    pub reg: Gpr,
    pub first: usize,
    pub last: usize,
}

fn uses_defs(instr: &Instr) -> (Vec<Gpr>, Vec<Gpr>) {
    match *instr {
        Instr::Move { dst, src, .. } => {
            let uses = match src {
                Operand::Reg(reg) => vec![reg],
                Operand::Imm(_) => Vec::new(),
            };
            (uses, vec![dst])
        }
        Instr::Binary { dst, lhs, rhs, .. } => {
            let mut uses = Vec::new();
            if let Operand::Reg(reg) = lhs {
                uses.push(reg);
            }
            if let Operand::Reg(reg) = rhs {
                uses.push(reg);
            }
            (uses, vec![dst])
        }
        Instr::Compare { lhs, rhs, .. } => {
            let mut uses = vec![lhs];
            if let Operand::Reg(reg) = rhs {
                uses.push(reg);
            }
            (uses, Vec::new())
        }
        Instr::Spill { reg, .. } => (vec![reg], Vec::new()),
        Instr::Reload { reg, .. } => (Vec::new(), vec![reg]),
        Instr::Branch { .. } | Instr::CondBranch { .. } | Instr::Bind { .. } => {
            (Vec::new(), Vec::new())
        }
    }
}

fn register_code(reg: Gpr) -> Option<u8> {
    if reg.is_sp() || reg.is_zr() {
        None
    } else {
        Some(reg.code())
    }
}

/// Compute conservative live ranges over the instruction sequence.
///
/// Liveness is computed textually (backward over instruction order) and ignores
/// control-flow edges, so it over-approximates around branches and loops. That is
/// safe for spill planning and is deliberately bounded.
pub fn compute_live_ranges(instrs: &[Instr]) -> Result<Vec<LiveRange>, IntegerError> {
    let count = instrs.len();
    let mut uses = Vec::with_capacity(count);
    let mut defs = Vec::with_capacity(count);
    let mut all: BTreeSet<u8> = BTreeSet::new();
    for instr in instrs {
        let (use_regs, def_regs) = uses_defs(instr);
        let use_set: BTreeSet<u8> = use_regs.iter().filter_map(|&r| register_code(r)).collect();
        let def_set: BTreeSet<u8> = def_regs.iter().filter_map(|&r| register_code(r)).collect();
        all.extend(use_set.iter().copied());
        all.extend(def_set.iter().copied());
        uses.push(use_set);
        defs.push(def_set);
    }

    let mut live: BTreeSet<u8> = BTreeSet::new();
    let mut live_in = vec![BTreeSet::new(); count];
    let mut live_out = vec![BTreeSet::new(); count];
    for index in (0..count).rev() {
        live_out[index] = live.clone();
        let mut current = live.clone();
        for code in &defs[index] {
            current.remove(code);
        }
        for code in &uses[index] {
            current.insert(*code);
        }
        live_in[index] = current.clone();
        live = current;
    }

    let mut ranges = Vec::new();
    for code in all {
        let mut first: Option<usize> = None;
        let mut last: Option<usize> = None;
        for index in 0..count {
            if defs[index].contains(&code) || live_in[index].contains(&code) {
                first = Some(first.map_or(index, |value: usize| value.min(index)));
            }
            if uses[index].contains(&code) || live_out[index].contains(&code) {
                last = Some(last.map_or(index, |value: usize| value.max(index)));
            }
        }
        if let (Some(first), Some(last), Some(reg)) = (first, last, Gpr::new(code)) {
            ranges.push(LiveRange { reg, first, last });
        }
    }
    ranges.sort_by_key(|range| (range.first, range.last, range.reg.code()));
    Ok(ranges)
}

/// A spill assignment produced by [`plan_spills`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpillPlan {
    pub frame: SpillFrame,
    pub peak_live: u32,
    pub available: u32,
    pub assignments: Vec<(Gpr, SpillSlot)>,
}

/// Plan spill slots when peak register pressure exceeds `available`.
///
/// The longest-lived registers at the peak are assigned 8-byte slots from the
/// frame base. The plan is a recommendation only; it emits nothing and never
/// touches a stack.
pub fn plan_spills(
    live_ranges: &[LiveRange],
    available: u32,
    frame: SpillFrame,
) -> Result<SpillPlan, IntegerError> {
    if live_ranges.is_empty() {
        return Ok(SpillPlan {
            frame,
            peak_live: 0,
            available,
            assignments: Vec::new(),
        });
    }

    let mut events: Vec<(usize, i32)> = Vec::with_capacity(live_ranges.len() * 2);
    for range in live_ranges {
        events.push((range.first, 1));
        events.push((range.last + 1, -1));
    }
    events.sort_by_key(|event| event.0);
    let mut current = 0i32;
    let mut peak = 0i32;
    let mut peak_index = 0usize;
    let mut cursor = 0usize;
    while cursor < events.len() {
        let index = events[cursor].0;
        while cursor < events.len() && events[cursor].0 == index {
            current += events[cursor].1;
            cursor += 1;
        }
        if current > peak {
            peak = current;
            peak_index = index;
        }
    }

    let peak_live = u32::try_from(peak).unwrap_or(u32::MAX);
    if peak_live <= available {
        return Ok(SpillPlan {
            frame,
            peak_live,
            available,
            assignments: Vec::new(),
        });
    }

    let excess = peak_live - available;
    let needed_bytes = excess.saturating_mul(8);
    if needed_bytes > frame.bytes {
        return Err(IntegerError::SpillFrameExceeded {
            needed_bytes,
            frame_bytes: frame.bytes,
        });
    }

    let mut candidates: Vec<&LiveRange> = live_ranges
        .iter()
        .filter(|range| range.first <= peak_index && range.last >= peak_index)
        .collect();
    candidates.sort_by_key(|range| std::cmp::Reverse(range.last - range.first));
    if u32::try_from(candidates.len()).unwrap_or(u32::MAX) < excess {
        return Err(IntegerError::Malformed(
            "fewer live ranges than peak pressure at the spill point",
        ));
    }

    let assignments = candidates
        .into_iter()
        .take(excess as usize)
        .enumerate()
        .map(|(index, range)| (range.reg, SpillSlot::new((index as u32) * 8)))
        .collect();
    Ok(SpillPlan {
        frame,
        peak_live,
        available,
        assignments,
    })
}

/// Schedule parallel register moves, using `scratch` to break cycles.
///
/// Identity moves are dropped. Without a scratch register a cycle returns
/// [`ParallelMoveError::CycleWithoutScratch`]; with one, the cycle is rotated
/// through it. The returned order is safe to emit sequentially.
pub fn schedule_parallel_moves(
    moves: &[(Gpr, Gpr)],
    scratch: Option<Gpr>,
) -> Result<Vec<(Gpr, Gpr)>, ParallelMoveError> {
    let mut pending: Vec<(Gpr, Gpr)> = Vec::with_capacity(moves.len());
    let mut destinations: BTreeSet<u8> = BTreeSet::new();
    for &(dst, src) in moves {
        if dst.is_sp() || dst.is_zr() || src.is_sp() || src.is_zr() {
            return Err(ParallelMoveError::ReservedRegister(
                if dst.is_sp() || dst.is_zr() { dst } else { src },
            ));
        }
        if dst.code() == src.code() {
            continue;
        }
        if !destinations.insert(dst.code()) {
            return Err(ParallelMoveError::DuplicateDestination(dst));
        }
        pending.push((dst, src));
    }
    if let Some(scratch) = scratch {
        if scratch.is_sp() || scratch.is_zr() {
            return Err(ParallelMoveError::ReservedRegister(scratch));
        }
        if pending
            .iter()
            .any(|(dst, src)| dst.code() == scratch.code() || src.code() == scratch.code())
        {
            return Err(ParallelMoveError::ScratchConflict(scratch));
        }
    }

    let mut schedule = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let sources: BTreeSet<u8> = pending.iter().map(|(_, src)| src.code()).collect();
        if let Some(position) = pending
            .iter()
            .position(|(dst, _)| !sources.contains(&dst.code()))
        {
            schedule.push(pending.remove(position));
            continue;
        }
        // Every remaining destination is also a source: rotate one through scratch.
        let Some(scratch) = scratch else {
            return Err(ParallelMoveError::CycleWithoutScratch);
        };
        let (dst, _) = pending[0];
        schedule.push((scratch, dst));
        for (_, src) in pending.iter_mut() {
            if src.code() == dst.code() {
                *src = scratch;
            }
        }
    }
    Ok(schedule)
}

/// A lowered parallel-move sequence plus its scheduled order and budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParallelMoveBlock {
    pub bytes: Vec<u8>,
    pub schedule: Vec<(Gpr, Gpr)>,
    pub budget: Budget,
}

impl ParallelMoveBlock {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Schedule and emit parallel 64-bit register moves.
pub fn lower_parallel_moves(
    moves: &[(Gpr, Gpr)],
    scratch: Option<Gpr>,
    limit: BudgetLimit,
) -> Result<ParallelMoveBlock, IntegerError> {
    let schedule = schedule_parallel_moves(moves, scratch)?;
    let mut em = BoundedEmitter::new(limit);
    for &(dst, src) in &schedule {
        em.emit(Ok(mov_reg_word(DataSize::X, dst, src)))?;
    }
    let (bytes, budget) = em.finish();
    Ok(ParallelMoveBlock {
        bytes,
        schedule,
        budget,
    })
}
