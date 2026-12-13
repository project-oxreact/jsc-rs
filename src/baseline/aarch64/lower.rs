// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h,
//     AssemblerCommon.h}
//   Source/JavaScriptCore/jit/{GPRInfo.h,AssemblyHelpers.h,JITAddGenerator.cpp,
//     JITSubGenerator.cpp,JITArithmetic.cpp,JITMathIC.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Bounded macOS ARM64 Baseline lowering for an eligible Int32 `op_add`/`op_sub`
//! code block.
//!
//! This consumes one [`BinaryArithPlan`] and emits a little-endian AArch64 code
//! block with the same structure as the Linux x86-64 [`super::super::x86_64`]
//! path: guarded Int32 fast path, checked 32-bit arithmetic with overflow exits,
//! `JSVALUE64` `NumberTag` boxing, and explicit slow-exit branch records. It
//! produces only data buffers; it allocates no executable memory, contains no
//! `unsafe`, and does not run any native code.
//!
//! # `JSVALUE64` Register and ABI Contract
//!
//! The default [`RegisterContract::BASELINE_JSVALUE64`] follows pinned
//! `jit/GPRInfo.h` for ARM64:
//!
//! | Field | Register | JSC role |
//! | --- | --- | --- |
//! | `left` | `x1` | `argumentGPR1` / `regT1` |
//! | `right` | `x2` | `argumentGPR2` / `regT2` |
//! | `result` | `x0` | `returnValueGPR` / `regT0` |
//! | `scratch` | `x5` | `regT5` (caller-saved temporary) |
//! | `number_tag` | `x27` | `numberTagRegister` |
//! | `global_object` | `x8` | `nonArgGPR0` (preserved untouched) |
//!
//! [`RegisterContract::validate`] requires every field to be a real register,
//! rejects `sp`/`zr` and the frame/link registers, and requires all six to be
//! distinct so the fast path and slow exits never alias.
//!
//! # Emitted sequence
//!
//! - Int32 guard: `cmp xreg, x27` (`subs xzr, xreg, x27`) then `b.lo slow`
//!   (`AssemblyHelpers::branchIfNotInt32`).
//! - Checked 32-bit add/sub: `adds`/`subs wD, wN, wM` writing a `W` register
//!   (zero-extending bits 32..63) then `b.vs slow` (`branchAdd32(Overflow, ...)`).
//! - Boxing: `orr xresult, xdst, x27` (`AssemblyHelpers::boxInt32`).
//! - Slow exits branch to `slow_path_offset`, the first byte after the fast path
//!   where a caller can append the out-of-line helper stub.

use std::fmt;

use super::{
    AArch64Encoder, BranchForm, Condition, DataSize, EncodeError, Gpr, LabelError, LogicalOp,
    Shift, ShiftedImm,
};
use crate::baseline::{
    AddInput, BinaryArithOp, BinaryArithPlan, BytecodeIndex, FastOperandLoads, FastPathStep,
    OperandSide, SlowCaseKind, SlowCaseSite, SlowPathEntry, SlowPathPlan,
};

/// `JSValue::NumberTag` on `JSVALUE64` (`0xfffe_0000_0000_0000`).
pub const NUMBER_TAG: u64 = 0xfffe_0000_0000_0000;

/// Register assignment contract for emitted macOS ARM64 Baseline arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterContract {
    /// Boxed `JSVALUE64` left operand on entry (preserved on slow exit).
    pub left: Gpr,
    /// Boxed `JSVALUE64` right operand on entry (preserved on slow exit).
    pub right: Gpr,
    /// Boxed `JSVALUE64` result on fast-path fallthrough.
    pub result: Gpr,
    /// Caller-saved scratch register, distinct from all operands.
    pub scratch: Gpr,
    /// Register holding `JSValue::NumberTag`.
    pub number_tag: Gpr,
    /// Caller-provided global-object register, never written by this block.
    pub global_object: Gpr,
}

impl RegisterContract {
    /// Pinned `jit/GPRInfo.h` ARM64 assignments for the Baseline JIT.
    pub const BASELINE_JSVALUE64: Self = Self {
        left: Gpr::X1,
        right: Gpr::X2,
        result: Gpr::X0,
        scratch: Gpr::X5,
        number_tag: Gpr::X27,
        global_object: Gpr::X8,
    };

    /// The register holding the boxed operand for `side`.
    #[must_use]
    pub const fn operand_gpr(self, side: OperandSide) -> Gpr {
        match side {
            OperandSide::Lhs => self.left,
            OperandSide::Rhs => self.right,
        }
    }

    /// Validate register class and pairwise distinctness.
    pub fn validate(self) -> Result<(), LowerError> {
        let registers = [
            self.left,
            self.right,
            self.result,
            self.scratch,
            self.number_tag,
            self.global_object,
        ];
        for (index, &reg) in registers.iter().enumerate() {
            if reg.is_sp() || reg.is_zr() {
                return Err(LowerError::InvalidContract(
                    "register contract may not name sp or zr",
                ));
            }
            let code = reg.code();
            if code == Gpr::FP.code() || code == Gpr::LR.code() {
                return Err(LowerError::InvalidContract(
                    "register contract may not clobber fp or lr",
                ));
            }
            for &other in registers.iter().skip(index + 1) {
                if reg.code() == other.code() {
                    return Err(LowerError::InvalidContract(
                        "register contract fields must be distinct",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Default for RegisterContract {
    fn default() -> Self {
        Self::BASELINE_JSVALUE64
    }
}

/// Why control leaves the lowered fast path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlowExitKind {
    /// Left operand failed the `JSVALUE64` Int32 tag check.
    LhsNotInt32,
    /// Right operand failed the `JSVALUE64` Int32 tag check.
    RhsNotInt32,
    /// Checked 32-bit add or sub overflowed signed `i32` range.
    Int32Overflow,
    /// Plan bypassed the Int32 fast path and branches directly to the slow path.
    DirectSlowCall,
}

impl fmt::Display for SlowExitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LhsNotInt32 => "lhs-not-int32",
            Self::RhsNotInt32 => "rhs-not-int32",
            Self::Int32Overflow => "int32-overflow",
            Self::DirectSlowCall => "direct-slow-call",
        })
    }
}

/// A linked slow-exit branch in a [`LoweredIntegerBlock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoweredSlowExit {
    /// Zero-based index into [`LoweredIntegerBlock::slow_exits`].
    pub index: usize,
    /// Reason control leaves the fast path.
    pub kind: SlowExitKind,
    /// Corresponding plan [`SlowCaseSite`] (`None` for [`SlowExitKind::DirectSlowCall`]).
    pub slow_case: Option<SlowCaseSite>,
    /// Byte offset of the branch instruction.
    pub site_offset: usize,
    /// Linked target byte offset (the shared slow-path entry).
    pub target_offset: usize,
    /// Branch instruction form.
    pub form: BranchForm,
}

/// A lowered macOS ARM64 integer code block plus slow-exit metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct LoweredIntegerBlock {
    /// Lowered opcode.
    pub op: BinaryArithOp,
    /// Source bytecode index.
    pub bytecode_index: BytecodeIndex,
    /// Continuation bytecode offset.
    pub resume_offset: usize,
    /// Register contract used for emission.
    pub contract: RegisterContract,
    /// Which operands the fast path loads.
    pub fast_loads: FastOperandLoads,
    /// Encoded little-endian AArch64 bytes.
    pub bytes: Vec<u8>,
    /// Fast-path fallthrough offset, or `None` for a direct slow call.
    pub fast_path_end: Option<usize>,
    /// First byte after the fast path where the caller may place the slow stub.
    pub slow_path_offset: usize,
    /// Linked slow exits, in `slow_cases` order.
    pub slow_exits: Vec<LoweredSlowExit>,
    /// Slow-path plan metadata carried through unchanged.
    pub slow_path: SlowPathPlan,
}

impl LoweredIntegerBlock {
    /// Encoded little-endian AArch64 bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Linked slow exits.
    #[must_use]
    pub fn slow_exits(&self) -> &[LoweredSlowExit] {
        &self.slow_exits
    }

    /// Whether every recorded slow exit targets the shared slow-path entry.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits
            .iter()
            .all(|exit| exit.target_offset == self.slow_path_offset)
    }
}

/// Errors from bounded ARM64 Baseline lowering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    /// The register contract is not usable for this block.
    InvalidContract(&'static str),
    /// The plan's fast-path steps are inconsistent with its metadata.
    MalformedPlan(&'static str),
    /// A checked instruction operand or branch failed to encode.
    Encode(EncodeError),
    /// A label failed to bind or resolve.
    Label(LabelError),
    /// The instruction form is deliberately outside this bounded backend.
    Unsupported(&'static str),
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContract(reason) => write!(f, "invalid ARM64 register contract: {reason}"),
            Self::MalformedPlan(reason) => write!(f, "malformed baseline plan for ARM64: {reason}"),
            Self::Encode(error) => write!(f, "AArch64 encode error: {error}"),
            Self::Label(error) => write!(f, "AArch64 label error: {error}"),
            Self::Unsupported(reason) => write!(f, "unsupported ARM64 lowering: {reason}"),
        }
    }
}

impl std::error::Error for LowerError {}

impl From<EncodeError> for LowerError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<LabelError> for LowerError {
    fn from(error: LabelError) -> Self {
        Self::Label(error)
    }
}

/// Lower one `op_add`/`op_sub` plan into a macOS ARM64 code block using the
/// pinned [`RegisterContract::BASELINE_JSVALUE64`].
pub fn lower_integer_block(plan: &BinaryArithPlan) -> Result<LoweredIntegerBlock, LowerError> {
    lower_integer_block_with_contract(plan, RegisterContract::BASELINE_JSVALUE64)
}

/// Lower one `op_add`/`op_sub` plan into a macOS ARM64 code block using an
/// explicit [`RegisterContract`].
pub fn lower_integer_block_with_contract(
    plan: &BinaryArithPlan,
    contract: RegisterContract,
) -> Result<LoweredIntegerBlock, LowerError> {
    contract.validate()?;

    match (&plan.fast_path, plan.slow_path.entry) {
        (None, SlowPathEntry::DirectSlowCall(_)) => lower_direct_slow(plan, contract),
        (None, SlowPathEntry::FromSlowCases) | (Some(_), SlowPathEntry::DirectSlowCall(_)) => Err(
            LowerError::MalformedPlan("fast_path presence disagrees with slow_path.entry"),
        ),
        (Some(fast), SlowPathEntry::FromSlowCases) => lower_fast_path(plan, fast, contract),
    }
}

fn lower_direct_slow(
    plan: &BinaryArithPlan,
    contract: RegisterContract,
) -> Result<LoweredIntegerBlock, LowerError> {
    let mut enc = AArch64Encoder::with_capacity(4);
    let label = enc.new_label();
    enc.b_label(label)?;
    let slow_path_offset = enc.bind_label(label)?;
    enc.resolve_labels()?;
    Ok(LoweredIntegerBlock {
        op: plan.op,
        bytecode_index: plan.bytecode_index,
        resume_offset: plan.resume_offset,
        contract,
        fast_loads: plan.fast_loads,
        bytes: enc.into_bytes(),
        fast_path_end: None,
        slow_path_offset,
        slow_exits: Vec::new(),
        slow_path: plan.slow_path.clone(),
    })
}

fn lower_fast_path(
    plan: &BinaryArithPlan,
    fast: &crate::baseline::Int32BinaryFastPath,
    contract: RegisterContract,
) -> Result<LoweredIntegerBlock, LowerError> {
    let case_count = fast.slow_cases.len();
    let mut enc = AArch64Encoder::with_capacity(4 * case_count + 32);
    let mut labels = Vec::with_capacity(case_count);
    for _ in 0..case_count {
        labels.push(enc.new_label());
    }
    let mut exits: Vec<Option<LoweredSlowExit>> = vec![None; case_count];

    let mut guarded_lhs = false;
    let mut guarded_rhs = false;
    let mut arith_dest: Option<Gpr> = None;
    let mut boxed = false;

    for step in &fast.steps {
        match *step {
            FastPathStep::LoadOperand { .. } => {
                if guarded_lhs || guarded_rhs || arith_dest.is_some() || boxed {
                    return Err(LowerError::MalformedPlan(
                        "LoadOperand appeared after guards or arithmetic",
                    ));
                }
            }
            FastPathStep::GuardInt32 {
                side,
                slow_case_index,
                ..
            } => {
                if arith_dest.is_some() || boxed {
                    return Err(LowerError::MalformedPlan(
                        "GuardInt32 appeared after arithmetic",
                    ));
                }
                if side_is_elided(plan.fast_loads, side) {
                    return Err(LowerError::MalformedPlan(
                        "GuardInt32 targeted an elided constant operand",
                    ));
                }
                let (expected, kind, already) = match side {
                    OperandSide::Lhs => (
                        SlowCaseKind::LhsNotInt32,
                        SlowExitKind::LhsNotInt32,
                        guarded_lhs,
                    ),
                    OperandSide::Rhs => (
                        SlowCaseKind::RhsNotInt32,
                        SlowExitKind::RhsNotInt32,
                        guarded_rhs,
                    ),
                };
                if already {
                    return Err(LowerError::MalformedPlan("duplicate Int32 guard"));
                }
                let slow_case = expect_slow_case(&fast.slow_cases, slow_case_index, expected)?;
                let label = label_at(&labels, slow_case_index)?;

                // `branchIfNotInt32`: `cmp value, numberTag; b.lo`.
                enc.cmp_reg(
                    DataSize::X,
                    contract.operand_gpr(side),
                    contract.number_tag,
                    Shift::Lsl,
                    0,
                )?;
                let site = enc.b_cond_label(Condition::Lo, label)?;
                set_exit(
                    &mut exits,
                    LoweredSlowExit {
                        index: slow_case_index,
                        kind,
                        slow_case: Some(slow_case),
                        site_offset: site,
                        target_offset: 0,
                        form: BranchForm::Conditional(Condition::Lo),
                    },
                )?;
                match side {
                    OperandSide::Lhs => guarded_lhs = true,
                    OperandSide::Rhs => guarded_rhs = true,
                }
            }
            FastPathStep::CheckedAddInt32 {
                lhs,
                rhs,
                slow_case_index,
                ..
            } => {
                if plan.op != BinaryArithOp::Add {
                    return Err(LowerError::MalformedPlan(
                        "CheckedAddInt32 appeared in a non-add plan",
                    ));
                }
                if arith_dest.is_some() || boxed {
                    return Err(LowerError::MalformedPlan(
                        "duplicate or misordered CheckedAddInt32",
                    ));
                }
                let slow_case = expect_slow_case(
                    &fast.slow_cases,
                    slow_case_index,
                    SlowCaseKind::Int32Overflow,
                )?;
                let label = label_at(&labels, slow_case_index)?;
                let dest = emit_add(
                    &mut enc,
                    plan.fast_loads,
                    contract,
                    lhs,
                    rhs,
                    guarded_lhs,
                    guarded_rhs,
                )?;
                let site = enc.b_cond_label(Condition::Vs, label)?;
                set_exit(
                    &mut exits,
                    LoweredSlowExit {
                        index: slow_case_index,
                        kind: SlowExitKind::Int32Overflow,
                        slow_case: Some(slow_case),
                        site_offset: site,
                        target_offset: 0,
                        form: BranchForm::Conditional(Condition::Vs),
                    },
                )?;
                arith_dest = Some(dest);
            }
            FastPathStep::CheckedSubInt32 {
                lhs,
                rhs,
                slow_case_index,
                ..
            } => {
                if plan.op != BinaryArithOp::Sub {
                    return Err(LowerError::MalformedPlan(
                        "CheckedSubInt32 appeared in a non-sub plan",
                    ));
                }
                if arith_dest.is_some() || boxed {
                    return Err(LowerError::MalformedPlan(
                        "duplicate or misordered CheckedSubInt32",
                    ));
                }
                if lhs != AddInput::Operand(OperandSide::Lhs)
                    || rhs != AddInput::Operand(OperandSide::Rhs)
                {
                    return Err(LowerError::MalformedPlan(
                        "CheckedSubInt32 requires register operands (Lhs, Rhs)",
                    ));
                }
                if !guarded_lhs || !guarded_rhs {
                    return Err(LowerError::MalformedPlan(
                        "both operands in CheckedSubInt32 must be Int32-guarded",
                    ));
                }
                let slow_case = expect_slow_case(
                    &fast.slow_cases,
                    slow_case_index,
                    SlowCaseKind::Int32Overflow,
                )?;
                let label = label_at(&labels, slow_case_index)?;
                let dest = choose_dest(plan.fast_loads, contract)?;
                // `branchSub32(Overflow, right, left, dest)`:
                // `subs wdest, wleft, wright; b.vs`.
                emit_add_sub_reg(
                    &mut enc,
                    super::AddOp::Sub,
                    dest,
                    contract.left,
                    contract.right,
                )?;
                let site = enc.b_cond_label(Condition::Vs, label)?;
                set_exit(
                    &mut exits,
                    LoweredSlowExit {
                        index: slow_case_index,
                        kind: SlowExitKind::Int32Overflow,
                        slow_case: Some(slow_case),
                        site_offset: site,
                        target_offset: 0,
                        form: BranchForm::Conditional(Condition::Vs),
                    },
                )?;
                arith_dest = Some(dest);
            }
            FastPathStep::BoxAndStoreInt32 { .. } => {
                let Some(dest) = arith_dest else {
                    return Err(LowerError::MalformedPlan(
                        "BoxAndStoreInt32 appeared without arithmetic",
                    ));
                };
                if boxed {
                    return Err(LowerError::MalformedPlan("duplicate BoxAndStoreInt32"));
                }
                // `boxInt32`: `orr xresult, xdest, xnumberTag`.
                enc.logical_shifted(
                    DataSize::X,
                    LogicalOp::Orr,
                    contract.result,
                    dest,
                    contract.number_tag,
                    Shift::Lsl,
                    0,
                    false,
                )?;
                boxed = true;
            }
        }
    }

    if !boxed {
        return Err(LowerError::MalformedPlan(
            "fast path missing BoxAndStoreInt32 terminator",
        ));
    }

    let mut slow_exits = Vec::with_capacity(case_count);
    for (index, slot) in exits.into_iter().enumerate() {
        let Some(mut exit) = slot else {
            return Err(LowerError::MalformedPlan(
                "fast path did not emit a slow exit for every slow case",
            ));
        };
        exit.index = index;
        slow_exits.push(exit);
    }
    if slow_exits.len() != case_count {
        return Err(LowerError::MalformedPlan(
            "emitted slow-exit count does not match plan slow_cases",
        ));
    }

    let fast_path_end = enc.len();
    for &label in &labels {
        enc.bind_label(label)?;
    }
    enc.resolve_labels()?;

    for exit in &mut slow_exits {
        exit.target_offset = fast_path_end;
    }

    Ok(LoweredIntegerBlock {
        op: plan.op,
        bytecode_index: plan.bytecode_index,
        resume_offset: plan.resume_offset,
        contract,
        fast_loads: plan.fast_loads,
        bytes: enc.into_bytes(),
        fast_path_end: Some(fast_path_end),
        slow_path_offset: fast_path_end,
        slow_exits,
        slow_path: plan.slow_path.clone(),
    })
}

/// True when `side` is a constant elided from the fast path.
fn side_is_elided(fast_loads: FastOperandLoads, side: OperandSide) -> bool {
    matches!(
        (fast_loads, side),
        (FastOperandLoads::OnlyRhs { .. }, OperandSide::Lhs)
            | (FastOperandLoads::OnlyLhs { .. }, OperandSide::Rhs)
    )
}

fn label_at(labels: &[super::Label], index: usize) -> Result<super::Label, LowerError> {
    labels
        .get(index)
        .copied()
        .ok_or(LowerError::MalformedPlan("slow_case_index out of bounds"))
}

fn set_exit(
    exits: &mut [Option<LoweredSlowExit>],
    exit: LoweredSlowExit,
) -> Result<(), LowerError> {
    let index = exit.index;
    let slot = exits
        .get_mut(index)
        .ok_or(LowerError::MalformedPlan("slow_case_index out of bounds"))?;
    if slot.is_some() {
        return Err(LowerError::MalformedPlan(
            "multiple fast-path steps referenced one slow case",
        ));
    }
    *slot = Some(exit);
    Ok(())
}

fn expect_slow_case(
    slow_cases: &[SlowCaseSite],
    index: usize,
    expected: SlowCaseKind,
) -> Result<SlowCaseSite, LowerError> {
    let site = *slow_cases
        .get(index)
        .ok_or(LowerError::MalformedPlan("slow_case_index out of bounds"))?;
    if site.index != index || site.kind != expected {
        return Err(LowerError::MalformedPlan(
            "slow_case_index or kind does not match fast-path step",
        ));
    }
    Ok(site)
}

/// Choose a destination register that does not clobber a live slow-path input.
fn choose_dest(
    fast_loads: FastOperandLoads,
    contract: RegisterContract,
) -> Result<Gpr, LowerError> {
    let (lhs_live, rhs_live) = match fast_loads {
        FastOperandLoads::Both => (true, true),
        FastOperandLoads::OnlyRhs { .. } => (false, true),
        FastOperandLoads::OnlyLhs { .. } => (true, false),
    };
    let allowed = |dest: Gpr| {
        !(dest.code() == contract.left.code() && lhs_live)
            && !(dest.code() == contract.right.code() && rhs_live)
    };
    if allowed(contract.result) {
        Ok(contract.result)
    } else if allowed(contract.scratch) {
        Ok(contract.scratch)
    } else {
        Err(LowerError::InvalidContract(
            "no destination register survives the slow-path inputs",
        ))
    }
}

/// Emit `adds`/`subs` for the checked add step and return the destination.
fn emit_add(
    enc: &mut AArch64Encoder,
    fast_loads: FastOperandLoads,
    contract: RegisterContract,
    lhs: AddInput,
    rhs: AddInput,
    guarded_lhs: bool,
    guarded_rhs: bool,
) -> Result<Gpr, LowerError> {
    let dest = choose_dest(fast_loads, contract)?;
    match (lhs, rhs) {
        (AddInput::Operand(side), AddInput::ConstInt32(imm))
        | (AddInput::ConstInt32(imm), AddInput::Operand(side)) => {
            let guarded = match side {
                OperandSide::Lhs => guarded_lhs,
                OperandSide::Rhs => guarded_rhs,
            };
            if !guarded {
                return Err(LowerError::MalformedPlan(
                    "variable operand in CheckedAddInt32 was not Int32-guarded",
                ));
            }
            let var = contract.operand_gpr(side);
            emit_add_const(enc, dest, var, imm, contract.scratch)?;
        }
        (AddInput::Operand(OperandSide::Lhs), AddInput::Operand(OperandSide::Rhs)) => {
            if !guarded_lhs || !guarded_rhs {
                return Err(LowerError::MalformedPlan(
                    "both operands in CheckedAddInt32 must be Int32-guarded",
                ));
            }
            // Three-operand `adds` needs no pre-move: `adds wdest, wleft, wright`.
            emit_add_sub_reg(enc, super::AddOp::Add, dest, contract.left, contract.right)?;
        }
        _ => {
            return Err(LowerError::MalformedPlan(
                "CheckedAddInt32 operands are not a supported combination",
            ));
        }
    }
    Ok(dest)
}

/// Emit a checked 32-bit `adds`/`subs` (set flags) into `dest`.
fn emit_add_sub_reg(
    enc: &mut AArch64Encoder,
    op: super::AddOp,
    dest: Gpr,
    rn: Gpr,
    rm: Gpr,
) -> Result<(), LowerError> {
    let word = super::encode_add_sub_reg(DataSize::W, op, true, dest, rn, rm, Shift::Lsl, 0)?;
    enc.emit_word(word);
    Ok(())
}

/// Emit `adds wdest, wvar, #imm` (or inverted `subs`), materializing the
/// constant when it does not fit the shifted-immediate form.
fn emit_add_const(
    enc: &mut AArch64Encoder,
    dest: Gpr,
    var: Gpr,
    imm: i32,
    scratch: Gpr,
) -> Result<(), LowerError> {
    if let Some(shifted) = ShiftedImm::from_i32(imm) {
        let op = if shifted.inverted {
            super::AddOp::Sub
        } else {
            super::AddOp::Add
        };
        let word = super::encode_add_sub_imm(
            DataSize::W,
            op,
            true,
            dest,
            var,
            shifted.imm12,
            shifted.shift,
        )?;
        enc.emit_word(word);
        return Ok(());
    }
    // Materialize into `scratch`, or into `dest` itself when the caller's
    // scratch register is already the destination.
    let temp = if dest.code() != scratch.code() {
        scratch
    } else {
        dest
    };
    enc.materialize_u32(imm as u32, temp);
    let word = super::encode_add_sub_reg(
        DataSize::W,
        super::AddOp::Add,
        true,
        dest,
        var,
        temp,
        Shift::Lsl,
        0,
    )?;
    enc.emit_word(word);
    Ok(())
}
