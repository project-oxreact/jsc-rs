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
//! Nothing here allocates executable memory, publishes code, or runs native
//! code; only data buffers and metadata are produced.

use std::collections::BTreeMap;
use std::fmt;

use super::{
    AArch64Encoder, AddOp, BranchForm, Condition, DataSize, EncodeError, Gpr, Label, LabelError,
    LogicalImmediate, LogicalOp, Shift, ShiftedImm, add_sub_imm_flags_word, add_sub_reg_flags_word,
    compare_imm_word, compare_reg_word, cond_branch_word, logical_imm_word,
    logical_shifted_reg_word, mov_reg_word, mul_word, shift_imm_word, shift_reg_word, smull_word,
    sxtw_word,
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
            | Self::Bind { site, .. } => site,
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

/// Lower a bounded integer block with the pinned [`IntContract::BASELINE`].
pub fn lower_integer_ops(
    instrs: &[Instr],
    limit: BudgetLimit,
) -> Result<LoweredIntegerBlock, IntegerError> {
    lower_integer_ops_with_contract(instrs, IntContract::BASELINE, limit)
}

/// Lower a bounded integer block with an explicit scratch contract.
pub fn lower_integer_ops_with_contract(
    instrs: &[Instr],
    contract: IntContract,
    limit: BudgetLimit,
) -> Result<LoweredIntegerBlock, IntegerError> {
    contract.validate()?;
    let mut em = BoundedEmitter::new(limit);
    let mut site_map: BTreeMap<u32, SiteRecord> = BTreeMap::new();
    let mut pending_slow: Vec<PendingSlow> = Vec::new();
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
        Instr::Branch { .. } | Instr::CondBranch { .. } | Instr::Bind { .. } => {
            return Err(IntegerError::Malformed(
                "control-flow instruction reached the non-control lowerer",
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
        }
    }

    Ok(ReferenceOutcome {
        registers: regs.into_iter().collect(),
        overflowed: false,
    })
}
