// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.cpp,DFGOSRExit.h,
//     DFGLivenessAnalysisPhase.cpp,DFGSSAConversionPhase.cpp}
//   Source/JavaScriptCore/bytecode/ValueRecovery.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Precise CFG liveness, register reuse, parallel edge shuffles and checked
//! OSR-style exit side tables for the ARM64 numeric plans.
//!
//! The model follows the pinned DFG exit shape: values live at a speculation
//! check are saved before any register is reused, each recovery technique is
//! materialized into a bytecode slot, and the exit table carries the block and
//! bytecode offset to resume. Liveness is a real fixed-point over the CFG,
//! including phi inputs on predecessor edges and loop backedges, rather than a
//! conservative later-use scan.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use super::adapter::{ExitValue, Location, NumericKind};
use super::{BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Machine, Recovery};

/// A graph value (`Node`/`Upsilon` value analogue).
pub type ValueId = u32;
/// A basic block index.
pub type BlockId = u32;
/// An exit-table index.
pub type ExitId = u32;

/// A block-local program point: `index` instructions into `block`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub block: BlockId,
    pub index: u32,
}

impl Position {
    pub fn after(self) -> Self {
        Self {
            block: self.block,
            index: self.index + 1,
        }
    }
}

/// A simple pure expression that can be rebuilt instead of spilled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PureOp {
    Add,
    Sub,
    Mul,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PureDoubleOp {
    Add,
    Sub,
    Mul,
    Neg,
}

/// A value that can be rebuilt instead of spilled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Remat {
    Const32(u32),
    Const64(u64),
    ConstDouble(f64),
    Pure32 {
        op: PureOp,
        lhs: u32,
        rhs: u32,
    },
    PureDouble {
        op: PureDoubleOp,
        lhs: u64,
        rhs: u64,
    },
}

impl Remat {
    pub fn evaluate(self) -> Option<ExitValue> {
        match self {
            Self::Const32(value) => Some(ExitValue::Int32(value as i32)),
            Self::Const64(value) => Some(ExitValue::Int52(value as i64)),
            Self::ConstDouble(value) => Some(ExitValue::Double(value)),
            Self::Pure32 { op, lhs, rhs } => {
                let lhs = lhs as i32;
                let rhs = rhs as i32;
                let value = match op {
                    PureOp::Add => i64::from(lhs).checked_add(i64::from(rhs))?,
                    PureOp::Sub => i64::from(lhs).checked_sub(i64::from(rhs))?,
                    PureOp::Mul => i64::from(lhs).checked_mul(i64::from(rhs))?,
                    PureOp::Neg => i64::from(lhs).checked_neg()?,
                };
                i32::try_from(value).ok().map(ExitValue::Int32)
            }
            Self::PureDouble { op, lhs, rhs } => {
                let lhs = f64::from_bits(lhs);
                let rhs = f64::from_bits(rhs);
                let value = match op {
                    PureDoubleOp::Add => lhs + rhs,
                    PureDoubleOp::Sub => lhs - rhs,
                    PureDoubleOp::Mul => lhs * rhs,
                    PureDoubleOp::Neg => -lhs,
                };
                if value.is_finite() && value != 0.0 {
                    Some(ExitValue::Double(value))
                } else {
                    None
                }
            }
        }
    }
}

/// A position-aware value locator used by lowering and exit tables.
pub trait ValueLocator {
    fn location_at(&self, value: ValueId, position: Position) -> Option<Location>;
    fn remat_at(&self, _value: ValueId, _position: Position) -> Option<Remat> {
        None
    }
    fn frame(&self) -> &FrameLayout;
}

/// Reserved scratch GPR for double constants in lowered numeric ops.
pub const CONST_SCRATCH_GPR: u8 = 29;
/// Reserved frame-base GPR for encoded spill accesses.
pub const FRAME_BASE_GPR: u8 = 28;
/// Reserved spill scratch GPRs.
pub const SPILL_SCRATCH_GPR: u8 = 26;
pub const SPILL_SCRATCH_GPR2: u8 = 27;
/// Reserved result scratch for checked multiplies that must preserve operands.
pub const MUL_SCRATCH_GPR: u8 = 30;
/// Reserved spill scratch FPRs.
pub const SPILL_SCRATCH_FPR: u8 = 28;
pub const SPILL_SCRATCH_FPR2: u8 = 29;
/// Highest allocatable GPR (inclusive); 26..31 are scratch/reserved.
pub const MAX_ALLOC_GPR: u8 = 25;
/// Highest allocatable FPR (inclusive); 28..31 are scratch/reserved.
pub const MAX_ALLOC_FPR: u8 = 27;

/// A numeric operation over graph values.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Input32 {
        dst: ValueId,
    },
    Input64 {
        dst: ValueId,
    },
    InputDouble {
        dst: ValueId,
    },
    Const32 {
        dst: ValueId,
        value: u32,
    },
    Const64 {
        dst: ValueId,
        value: u64,
    },
    ConstDouble {
        dst: ValueId,
        value: f64,
    },
    Copy32 {
        dst: ValueId,
        src: ValueId,
    },
    Copy64 {
        dst: ValueId,
        src: ValueId,
    },
    CopyDouble {
        dst: ValueId,
        src: ValueId,
    },
    Add32 {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    CheckedAdd32 {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    CheckedMul32 {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
        check_negative_zero: bool,
    },
    Neg32 {
        dst: ValueId,
        src: ValueId,
        check_negative_zero: bool,
    },
    Add64 {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    Fadd {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    Cmp32 {
        lhs: ValueId,
        rhs: ValueId,
    },
    Call {
        dst: Option<ValueId>,
        args: Vec<ValueId>,
        builtin: u32,
    },
    /// Check that a call-site register holds the registered callee token.
    CheckCallIdentity {
        callee: ValueId,
        identity: u32,
        call_site: u32,
    },
    /// A registered numeric call with explicit ABI locations.
    CallKnown {
        dst: Option<ValueId>,
        callee: u32,
        args: Vec<ValueId>,
        arg_kinds: Vec<NumericKind>,
        receiver: Option<usize>,
        result: Option<NumericKind>,
        arg_locations: Vec<Location>,
        call_site: u32,
    },
    BailoutIf {
        kind: BailoutKind,
        condition: Condition,
        recovery: Recovery,
    },
}

impl Op {
    pub fn uses(&self) -> Vec<ValueId> {
        match self {
            Self::Input32 { .. }
            | Self::Input64 { .. }
            | Self::InputDouble { .. }
            | Self::Const32 { .. }
            | Self::Const64 { .. }
            | Self::ConstDouble { .. } => Vec::new(),
            Self::Copy32 { src, .. } | Self::Copy64 { src, .. } | Self::CopyDouble { src, .. } => {
                vec![*src]
            }
            Self::Neg32 { src, .. } => vec![*src],
            Self::Add32 { lhs, rhs, .. }
            | Self::CheckedAdd32 { lhs, rhs, .. }
            | Self::CheckedMul32 { lhs, rhs, .. }
            | Self::Add64 { lhs, rhs, .. }
            | Self::Fadd { lhs, rhs, .. } => {
                vec![*lhs, *rhs]
            }
            Self::Cmp32 { lhs, rhs } => vec![*lhs, *rhs],
            Self::Call { args, .. } | Self::CallKnown { args, .. } => args.clone(),
            Self::CheckCallIdentity { callee, .. } => vec![*callee],
            Self::BailoutIf { .. } => Vec::new(),
        }
    }

    pub fn defs(&self) -> Vec<ValueId> {
        match self {
            Self::Input32 { dst }
            | Self::Input64 { dst }
            | Self::InputDouble { dst }
            | Self::Const32 { dst, .. }
            | Self::Const64 { dst, .. }
            | Self::ConstDouble { dst, .. }
            | Self::Copy32 { dst, .. }
            | Self::Copy64 { dst, .. }
            | Self::CopyDouble { dst, .. }
            | Self::Add32 { dst, .. }
            | Self::CheckedAdd32 { dst, .. }
            | Self::CheckedMul32 { dst, .. }
            | Self::Neg32 { dst, .. }
            | Self::Add64 { dst, .. }
            | Self::Fadd { dst, .. } => vec![*dst],
            Self::Call { dst, .. } | Self::CallKnown { dst, .. } => dst.iter().copied().collect(),
            Self::Cmp32 { .. } | Self::CheckCallIdentity { .. } | Self::BailoutIf { .. } => {
                Vec::new()
            }
        }
    }

    pub fn lower(&self, allocation: &Allocation) -> Vec<Instruction> {
        self.lower_with_exits(allocation).0
    }

    fn load_gpr(
        &self,
        value: ValueId,
        kind: NumericKind,
        allocation: &Allocation,
        scratch: Gpr,
        code: &mut Vec<Instruction>,
    ) -> Gpr {
        match allocation.location(value) {
            Some(Location::Gpr(register)) => register,
            Some(Location::Frame(slot)) => {
                match kind {
                    NumericKind::Int32 => {
                        code.push(Instruction::LoadFrame32 { dst: scratch, slot })
                    }
                    NumericKind::Int52 => {
                        code.push(Instruction::LoadFrame64 { dst: scratch, slot })
                    }
                    NumericKind::Double => panic!("double value in a GPR load"),
                }
                scratch
            }
            _ => panic!("value has no GPR location"),
        }
    }

    fn load_fpr(
        &self,
        value: ValueId,
        allocation: &Allocation,
        scratch: Fpr,
        code: &mut Vec<Instruction>,
    ) -> Fpr {
        match allocation.location(value) {
            Some(Location::Fpr(register)) => register,
            Some(Location::Frame(slot)) => {
                code.push(Instruction::LoadFrameFpr { dst: scratch, slot });
                scratch
            }
            _ => panic!("value has no FPR location"),
        }
    }

    fn gpr_destination(
        &self,
        value: ValueId,
        allocation: &Allocation,
        scratch: Gpr,
    ) -> (Gpr, Option<u32>) {
        match allocation.location(value) {
            Some(Location::Gpr(register)) => (register, None),
            Some(Location::Frame(slot)) => (scratch, Some(slot)),
            _ => panic!("value has no GPR destination"),
        }
    }

    fn fpr_destination(
        &self,
        value: ValueId,
        allocation: &Allocation,
        scratch: Fpr,
    ) -> (Fpr, Option<u32>) {
        match allocation.location(value) {
            Some(Location::Fpr(register)) => (register, None),
            Some(Location::Frame(slot)) => (scratch, Some(slot)),
            _ => panic!("value has no FPR destination"),
        }
    }

    pub fn lower_with_exits(&self, allocation: &Allocation) -> (Vec<Instruction>, Vec<OpExit>) {
        let mut code = Vec::new();
        let mut exits = Vec::new();
        match self {
            Self::Input32 { .. } | Self::Input64 { .. } | Self::InputDouble { .. } => {}
            Self::Const32 { dst, value } => {
                let (dst, slot) = self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                code.push(Instruction::MovImm32 { dst, value: *value });
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame32 { src: dst, slot });
                }
            }
            Self::Const64 { dst, value } => {
                let (dst, slot) = self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                code.push(Instruction::MovImm64 { dst, value: *value });
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame64 { src: dst, slot });
                }
            }
            Self::ConstDouble { dst, value } => {
                code.push(Instruction::MovImm64 {
                    dst: Gpr(CONST_SCRATCH_GPR),
                    value: value.to_bits(),
                });
                let (dst, slot) = self.fpr_destination(*dst, allocation, Fpr(SPILL_SCRATCH_FPR));
                code.push(Instruction::FmovFromGpr {
                    dst,
                    src: Gpr(CONST_SCRATCH_GPR),
                });
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrameFpr { src: dst, slot });
                }
            }
            Self::Copy32 { dst, src } => {
                let src = self.load_gpr(
                    *src,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let (dst, slot) = self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                if src != dst {
                    code.push(Instruction::Mov32 { dst, src });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame32 { src: dst, slot });
                }
            }
            Self::Copy64 { dst, src } => {
                let src = self.load_gpr(
                    *src,
                    NumericKind::Int52,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let (dst, slot) = self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                if src != dst {
                    code.push(Instruction::Mov64 { dst, src });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame64 { src: dst, slot });
                }
            }
            Self::CopyDouble { dst, src } => {
                let src = self.load_fpr(*src, allocation, Fpr(SPILL_SCRATCH_FPR), &mut code);
                let (dst, slot) = self.fpr_destination(*dst, allocation, Fpr(SPILL_SCRATCH_FPR));
                if src != dst {
                    code.push(Instruction::FmovFpr { dst, src });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrameFpr { src: dst, slot });
                }
            }
            Self::Add32 { dst, lhs, rhs } => {
                self.lower_add32(*dst, *lhs, *rhs, allocation, &mut code, None);
            }
            Self::CheckedAdd32 { dst, lhs, rhs } => {
                let bailout = self.lower_add32(
                    *dst,
                    *lhs,
                    *rhs,
                    allocation,
                    &mut code,
                    Some(BailoutKind::Overflow),
                );
                if let Some(instruction) = bailout {
                    exits.push(OpExit {
                        instruction,
                        kind: BailoutKind::Overflow,
                        condition: Condition::Vs,
                        recovery: Recovery::None,
                    });
                }
            }
            Self::CheckedMul32 {
                dst,
                lhs,
                rhs,
                check_negative_zero,
            } => {
                let lhs_reg = self.load_gpr(
                    *lhs,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let rhs_reg = self.load_gpr(
                    *rhs,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR2),
                    &mut code,
                );
                let (dst_reg, slot) =
                    self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                let result_reg = if *check_negative_zero
                    && (slot.is_some() || dst_reg == lhs_reg || dst_reg == rhs_reg)
                {
                    Gpr(MUL_SCRATCH_GPR)
                } else {
                    dst_reg
                };
                code.push(Instruction::Mul32 {
                    dst: result_reg,
                    lhs: lhs_reg,
                    rhs: rhs_reg,
                });
                let overflow = code.len();
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                }));
                exits.push(OpExit {
                    instruction: overflow,
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                });
                if *check_negative_zero {
                    code.push(Instruction::Tst32 {
                        lhs: lhs_reg,
                        rhs: lhs_reg,
                    });
                    let lhs_check = code.len();
                    code.push(Instruction::BailoutIf(BailoutPlan {
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Mi,
                        recovery: Recovery::None,
                    }));
                    exits.push(OpExit {
                        instruction: lhs_check,
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Mi,
                        recovery: Recovery::None,
                    });
                    code.push(Instruction::Tst32 {
                        lhs: rhs_reg,
                        rhs: rhs_reg,
                    });
                    let rhs_check = code.len();
                    code.push(Instruction::BailoutIf(BailoutPlan {
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Mi,
                        recovery: Recovery::None,
                    }));
                    exits.push(OpExit {
                        instruction: rhs_check,
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Mi,
                        recovery: Recovery::None,
                    });
                }
                if result_reg != dst_reg {
                    code.push(Instruction::Mov32 {
                        dst: dst_reg,
                        src: result_reg,
                    });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame32 { src: dst_reg, slot });
                }
            }
            Self::Neg32 {
                dst,
                src,
                check_negative_zero,
            } => {
                let src_reg = self.load_gpr(
                    *src,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let (dst_reg, slot) =
                    self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                let result_reg = if *check_negative_zero && dst_reg == src_reg {
                    Gpr(MUL_SCRATCH_GPR)
                } else {
                    dst_reg
                };
                code.push(Instruction::Neg32 {
                    dst: result_reg,
                    src: src_reg,
                });
                let overflow = code.len();
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                }));
                exits.push(OpExit {
                    instruction: overflow,
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                });
                if *check_negative_zero {
                    let zero = code.len();
                    code.push(Instruction::BailoutIf(BailoutPlan {
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Eq,
                        recovery: Recovery::None,
                    }));
                    exits.push(OpExit {
                        instruction: zero,
                        kind: BailoutKind::NegativeZero,
                        condition: Condition::Eq,
                        recovery: Recovery::None,
                    });
                }
                if result_reg != dst_reg {
                    code.push(Instruction::Mov32 {
                        dst: dst_reg,
                        src: result_reg,
                    });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame32 { src: dst_reg, slot });
                }
            }
            Self::Add64 { dst, lhs, rhs } => {
                let lhs = self.load_gpr(
                    *lhs,
                    NumericKind::Int52,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let rhs = self.load_gpr(
                    *rhs,
                    NumericKind::Int52,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR2),
                    &mut code,
                );
                let (dst, slot) = self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                code.push(Instruction::Add64 { dst, lhs, rhs });
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame64 { src: dst, slot });
                }
            }
            Self::Fadd { dst, lhs, rhs } => {
                let lhs = self.load_fpr(*lhs, allocation, Fpr(SPILL_SCRATCH_FPR), &mut code);
                let rhs = self.load_fpr(*rhs, allocation, Fpr(SPILL_SCRATCH_FPR2), &mut code);
                let (dst, slot) = self.fpr_destination(*dst, allocation, Fpr(SPILL_SCRATCH_FPR));
                code.push(Instruction::Fadd { dst, lhs, rhs });
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrameFpr { src: dst, slot });
                }
            }
            Self::Cmp32 { lhs, rhs } => {
                let lhs = self.load_gpr(
                    *lhs,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR),
                    &mut code,
                );
                let rhs = self.load_gpr(
                    *rhs,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR2),
                    &mut code,
                );
                code.push(Instruction::Cmp32 { lhs, rhs });
            }
            Self::Call { dst, args, builtin } => {
                for (index, arg) in args.iter().take(2).enumerate() {
                    let target = Gpr(index as u8);
                    match allocation.location(*arg) {
                        Some(Location::Gpr(register)) => {
                            if register != target {
                                code.push(Instruction::Mov32 {
                                    dst: target,
                                    src: register,
                                });
                            }
                        }
                        Some(Location::Frame(slot)) => {
                            code.push(Instruction::LoadFrame32 { dst: target, slot });
                        }
                        _ => panic!("call argument has no GPR location"),
                    }
                }
                code.push(Instruction::Call { builtin: *builtin });
                if let Some(dst) = dst {
                    let (dst, slot) =
                        self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                    if dst != Gpr(0) {
                        code.push(Instruction::Mov32 { dst, src: Gpr(0) });
                    }
                    if let Some(slot) = slot {
                        code.push(Instruction::StoreFrame32 { src: dst, slot });
                    }
                }
            }
            Self::CheckCallIdentity {
                callee, identity, ..
            } => {
                let callee = self.load_gpr(
                    *callee,
                    NumericKind::Int32,
                    allocation,
                    Gpr(SPILL_SCRATCH_GPR2),
                    &mut code,
                );
                code.push(Instruction::MovImm32 {
                    dst: Gpr(SPILL_SCRATCH_GPR),
                    value: *identity,
                });
                code.push(Instruction::Cmp32 {
                    lhs: callee,
                    rhs: Gpr(SPILL_SCRATCH_GPR),
                });
                exits.push(OpExit {
                    instruction: code.len(),
                    kind: BailoutKind::BadType,
                    condition: Condition::Ne,
                    recovery: Recovery::None,
                });
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::BadType,
                    condition: Condition::Ne,
                    recovery: Recovery::None,
                }));
            }
            Self::CallKnown {
                dst,
                callee,
                args,
                arg_kinds,
                result,
                arg_locations,
                ..
            } => {
                for ((arg, kind), location) in args.iter().zip(arg_kinds).zip(arg_locations) {
                    match (location, kind) {
                        (Location::Gpr(target), NumericKind::Int32)
                        | (Location::Gpr(target), NumericKind::Int52) => {
                            let src = self.load_gpr(
                                *arg,
                                *kind,
                                allocation,
                                Gpr(SPILL_SCRATCH_GPR),
                                &mut code,
                            );
                            if src != *target {
                                if *kind == NumericKind::Int52 {
                                    code.push(Instruction::Mov64 { dst: *target, src });
                                } else {
                                    code.push(Instruction::Mov32 { dst: *target, src });
                                }
                            }
                        }
                        (Location::Fpr(target), NumericKind::Double) => {
                            let src =
                                self.load_fpr(*arg, allocation, Fpr(SPILL_SCRATCH_FPR), &mut code);
                            if src != *target {
                                code.push(Instruction::FmovFpr { dst: *target, src });
                            }
                        }
                        _ => {}
                    }
                }
                code.push(Instruction::Call {
                    builtin: super::call_registry::CallRegistry::builtin(*callee),
                });
                if let (Some(dst), Some(kind)) = (dst, result) {
                    if *kind == NumericKind::Double {
                        let (dst, slot) =
                            self.fpr_destination(*dst, allocation, Fpr(SPILL_SCRATCH_FPR));
                        if dst != Fpr(0) {
                            code.push(Instruction::FmovFpr { dst, src: Fpr(0) });
                        }
                        if let Some(slot) = slot {
                            code.push(Instruction::StoreFrameFpr { src: dst, slot });
                        }
                    } else {
                        let (dst, slot) =
                            self.gpr_destination(*dst, allocation, Gpr(SPILL_SCRATCH_GPR));
                        if dst != Gpr(0) {
                            code.push(Instruction::Mov32 { dst, src: Gpr(0) });
                        }
                        if let Some(slot) = slot {
                            code.push(Instruction::StoreFrame32 { src: dst, slot });
                        }
                    }
                }
            }
            Self::BailoutIf {
                kind,
                condition,
                recovery,
            } => code.push(Instruction::BailoutIf(BailoutPlan {
                kind: *kind,
                condition: *condition,
                recovery: *recovery,
            })),
        }
        (code, exits)
    }

    fn lower_add32(
        &self,
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
        allocation: &Allocation,
        code: &mut Vec<Instruction>,
        bailout: Option<BailoutKind>,
    ) -> Option<usize> {
        let lhs = self.load_gpr(
            lhs,
            NumericKind::Int32,
            allocation,
            Gpr(SPILL_SCRATCH_GPR),
            code,
        );
        let rhs = self.load_gpr(
            rhs,
            NumericKind::Int32,
            allocation,
            Gpr(SPILL_SCRATCH_GPR2),
            code,
        );
        let (dst, slot) = self.gpr_destination(dst, allocation, Gpr(SPILL_SCRATCH_GPR));
        code.push(Instruction::Add32 { dst, lhs, rhs });
        let index = bailout.map(|kind| {
            let index = code.len();
            code.push(Instruction::BailoutIf(BailoutPlan {
                kind,
                condition: Condition::Vs,
                recovery: Recovery::None,
            }));
            index
        });
        if let Some(slot) = slot {
            code.push(Instruction::StoreFrame32 { src: dst, slot });
        }
        index
    }
}

/// One speculation check emitted inside an [`Op`]'s lowered code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpExit {
    /// Instruction index inside the op's lowered code.
    pub instruction: usize,
    pub kind: BailoutKind,
    pub condition: Condition,
    pub recovery: Recovery,
}

impl Op {
    /// The pinned speculation-recovery recipe for an op exit, when the result
    /// register reuses an operand register.
    pub fn speculation_for(
        &self,
        allocation: &Allocation,
        exit: &OpExit,
    ) -> Option<SpeculationRecovery> {
        match self {
            Self::CheckedAdd32 {
                dst: dst_value,
                lhs: lhs_value,
                rhs: rhs_value,
            } if exit.kind == BailoutKind::Overflow => {
                let dst = allocation.location(*dst_value)?;
                let lhs = allocation.location(*lhs_value)?;
                let rhs = allocation.location(*rhs_value)?;
                match (dst, lhs, rhs) {
                    (Location::Gpr(dst), Location::Gpr(lhs), _) if dst == lhs => {
                        Some(SpeculationRecovery {
                            kind: Recovery::SpeculativeAdd,
                            dest: *lhs_value,
                            src: Some(*rhs_value),
                            immediate: None,
                        })
                    }
                    (Location::Gpr(dst), _, Location::Gpr(rhs)) if dst == rhs => {
                        Some(SpeculationRecovery {
                            kind: Recovery::SpeculativeAdd,
                            dest: *rhs_value,
                            src: Some(*lhs_value),
                            immediate: None,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// A phi at a block head: one input per predecessor edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phi {
    pub dst: ValueId,
    pub inputs: Vec<PhiInput>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhiInput {
    pub from: BlockId,
    pub value: ValueId,
}

/// Block terminator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        condition: Condition,
        taken: BlockId,
        fallthrough: BlockId,
    },
    Return,
}

impl Terminator {
    pub fn successors(self) -> Vec<BlockId> {
        match self {
            Self::Jump(target) => vec![target],
            Self::Branch {
                taken, fallthrough, ..
            } => vec![taken, fallthrough],
            Self::Return => Vec::new(),
        }
    }
}

/// A speculation check at `after` instructions into the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitPoint {
    pub id: ExitId,
    pub kind: BailoutKind,
    pub condition: Condition,
    pub bytecode_offset: u32,
    /// Number of block instructions already executed at the exit.
    pub after: usize,
    /// Values the exit must rebuild in addition to the live set.
    pub operands: Vec<ValueId>,
    pub recovery: Recovery,
    pub speculation: Option<SpeculationRecovery>,
}

/// Pinned speculation-recovery recipe (`SpeculationRecovery`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeculationRecovery {
    pub kind: Recovery,
    pub dest: ValueId,
    pub src: Option<ValueId>,
    pub immediate: Option<i32>,
}

/// One basic block.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub bytecode_offset: u32,
    pub phis: Vec<Phi>,
    pub instructions: Vec<Op>,
    pub exits: Vec<ExitPoint>,
    pub terminator: Terminator,
}

impl Block {
    pub fn successors(&self) -> Vec<BlockId> {
        self.terminator.successors()
    }
}

/// A bounded numeric CFG.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub entry: BlockId,
    pub blocks: Vec<Block>,
    pub value_kinds: BTreeMap<ValueId, NumericKind>,
    /// Values observable at a `Return` terminator.
    pub result_values: Vec<ValueId>,
}

impl Program {
    pub fn predecessors(&self) -> Vec<Vec<BlockId>> {
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for block in &self.blocks {
            for successor in block.successors() {
                if let Some(list) = preds.get_mut(successor as usize)
                    && !list.contains(&block.id)
                {
                    list.push(block.id);
                }
            }
        }
        for list in &mut preds {
            list.sort_unstable();
        }
        preds
    }

    pub fn validate(&self) -> Result<(), ProgramError> {
        if self.blocks.is_empty() {
            return Err(ProgramError::EmptyProgram);
        }
        if self.entry as usize >= self.blocks.len() {
            return Err(ProgramError::BadEntry(self.entry));
        }
        let mut defined: BTreeMap<ValueId, (BlockId, usize)> = BTreeMap::new();
        for (index, block) in self.blocks.iter().enumerate() {
            if block.id as usize != index {
                return Err(ProgramError::BadBlockId {
                    index,
                    id: block.id,
                });
            }
            for phi in &block.phis {
                self.require_kind(phi.dst, "phi result")?;
                if defined.insert(phi.dst, (block.id, 0)).is_some() {
                    return Err(ProgramError::DuplicateDef(phi.dst));
                }
            }
            for (position, op) in block.instructions.iter().enumerate() {
                for value in op.uses() {
                    self.require_kind(value, "operand")?;
                }
                for value in op.defs() {
                    self.require_kind(value, "definition")?;
                    if defined.insert(value, (block.id, position)).is_some() {
                        return Err(ProgramError::DuplicateDef(value));
                    }
                }
                self.validate_op_kinds(op)?;
            }
            for exit in &block.exits {
                if exit.after > block.instructions.len() {
                    return Err(ProgramError::ExitOutOfBounds {
                        block: block.id,
                        after: exit.after,
                        len: block.instructions.len(),
                    });
                }
                if exit.bytecode_offset < block.bytecode_offset {
                    return Err(ProgramError::BadBytecodeOffset {
                        block: block.id,
                        offset: exit.bytecode_offset,
                    });
                }
                for value in &exit.operands {
                    self.require_kind(*value, "exit operand")?;
                }
                if let Some(speculation) = &exit.speculation {
                    self.require_kind(speculation.dest, "recovery destination")?;
                    if let Some(src) = speculation.src {
                        self.require_kind(src, "recovery source")?;
                    }
                    if self.value_kinds[&speculation.dest] != NumericKind::Int32 {
                        return Err(ProgramError::BadRecoveryKind(speculation.dest));
                    }
                }
            }
        }
        let preds = self.predecessors();
        for block in &self.blocks {
            let expected = preds[block.id as usize].clone();
            for phi in &block.phis {
                let mut from: Vec<BlockId> = phi.inputs.iter().map(|input| input.from).collect();
                from.sort_unstable();
                from.dedup();
                if from != expected {
                    return Err(ProgramError::PhiPredecessorMismatch {
                        block: block.id,
                        value: phi.dst,
                    });
                }
                for input in &phi.inputs {
                    self.require_kind(input.value, "phi input")?;
                }
            }
            for successor in block.successors() {
                if successor as usize >= self.blocks.len() {
                    return Err(ProgramError::BadSuccessor {
                        block: block.id,
                        successor,
                    });
                }
            }
        }
        for block in &self.blocks {
            for op in &block.instructions {
                for value in op.uses() {
                    if !defined.contains_key(&value) {
                        return Err(ProgramError::UndefinedValue(value));
                    }
                }
            }
            for exit in &block.exits {
                for value in &exit.operands {
                    if !defined.contains_key(value) {
                        return Err(ProgramError::UndefinedValue(*value));
                    }
                }
            }
            for phi in &block.phis {
                for input in &phi.inputs {
                    if !defined.contains_key(&input.value) {
                        return Err(ProgramError::UndefinedValue(input.value));
                    }
                }
            }
        }
        for value in &self.result_values {
            self.require_kind(*value, "result")?;
            if !defined.contains_key(value) {
                return Err(ProgramError::UndefinedValue(*value));
            }
        }
        Ok(())
    }

    fn require_kind(&self, value: ValueId, what: &'static str) -> Result<(), ProgramError> {
        if self.value_kinds.contains_key(&value) {
            Ok(())
        } else {
            Err(ProgramError::MissingKind { value, what })
        }
    }

    fn validate_op_kinds(&self, op: &Op) -> Result<(), ProgramError> {
        let expect = |value: ValueId, kind: NumericKind| {
            if self.value_kinds.get(&value) == Some(&kind) {
                Ok(())
            } else {
                Err(ProgramError::KindMismatch { value, kind })
            }
        };
        match op {
            Op::Input32 { dst } => expect(*dst, NumericKind::Int32),
            Op::Input64 { dst } => expect(*dst, NumericKind::Int52),
            Op::InputDouble { dst } => expect(*dst, NumericKind::Double),
            Op::Const32 { dst, .. } => expect(*dst, NumericKind::Int32),
            Op::Const64 { dst, .. } => expect(*dst, NumericKind::Int52),
            Op::ConstDouble { dst, .. } => expect(*dst, NumericKind::Double),
            Op::Copy32 { dst, src } => {
                expect(*dst, NumericKind::Int32)?;
                expect(*src, NumericKind::Int32)
            }
            Op::Copy64 { dst, src } => {
                expect(*dst, NumericKind::Int52)?;
                expect(*src, NumericKind::Int52)
            }
            Op::CopyDouble { dst, src } => {
                expect(*dst, NumericKind::Double)?;
                expect(*src, NumericKind::Double)
            }
            Op::Add32 { dst, lhs, rhs } => {
                expect(*dst, NumericKind::Int32)?;
                expect(*lhs, NumericKind::Int32)?;
                expect(*rhs, NumericKind::Int32)
            }
            Op::CheckedAdd32 { dst, lhs, rhs } => {
                expect(*dst, NumericKind::Int32)?;
                expect(*lhs, NumericKind::Int32)?;
                expect(*rhs, NumericKind::Int32)
            }
            Op::CheckedMul32 { dst, lhs, rhs, .. } => {
                expect(*dst, NumericKind::Int32)?;
                expect(*lhs, NumericKind::Int32)?;
                expect(*rhs, NumericKind::Int32)
            }
            Op::Neg32 { dst, src, .. } => {
                expect(*dst, NumericKind::Int32)?;
                expect(*src, NumericKind::Int32)
            }
            Op::Add64 { dst, lhs, rhs } => {
                expect(*dst, NumericKind::Int52)?;
                expect(*lhs, NumericKind::Int52)?;
                expect(*rhs, NumericKind::Int52)
            }
            Op::Fadd { dst, lhs, rhs } => {
                expect(*dst, NumericKind::Double)?;
                expect(*lhs, NumericKind::Double)?;
                expect(*rhs, NumericKind::Double)
            }
            Op::Cmp32 { lhs, rhs } => {
                expect(*lhs, NumericKind::Int32)?;
                expect(*rhs, NumericKind::Int32)
            }
            Op::Call { dst, args, .. } => {
                for arg in args {
                    expect(*arg, NumericKind::Int32)?;
                }
                if let Some(dst) = dst {
                    expect(*dst, NumericKind::Int32)?;
                }
                Ok(())
            }
            Op::CheckCallIdentity { callee, .. } => expect(*callee, NumericKind::Int32),
            Op::CallKnown {
                dst,
                args,
                arg_kinds,
                receiver,
                result,
                arg_locations,
                ..
            } => {
                if args.len() != arg_kinds.len() || args.len() != arg_locations.len() {
                    return Err(ProgramError::CallAbi);
                }
                if receiver.is_some_and(|index| index >= args.len()) {
                    return Err(ProgramError::CallAbi);
                }
                for ((arg, kind), location) in args.iter().zip(arg_kinds).zip(arg_locations) {
                    expect(*arg, *kind)?;
                    match (kind, location) {
                        (NumericKind::Double, Location::Gpr(_))
                        | (NumericKind::Int32 | NumericKind::Int52, Location::Fpr(_)) => {
                            return Err(ProgramError::CallAbi);
                        }
                        _ => {}
                    }
                }
                match (dst, result) {
                    (Some(dst), Some(kind)) => expect(*dst, *kind),
                    (None, None) => Ok(()),
                    _ => Err(ProgramError::CallAbi),
                }
            }
            Op::BailoutIf { .. } => Ok(()),
        }
    }

    /// Fixed-point liveness over the CFG, including phi edge inputs and
    /// backedges, plus per-instruction live-before/live-after sets.
    pub fn liveness(&self) -> Result<Liveness, ProgramError> {
        self.validate()?;
        let n = self.blocks.len();
        let preds = self.predecessors();
        let mut block_defs: Vec<BTreeSet<ValueId>> = vec![BTreeSet::new(); n];
        let mut phi_defs: Vec<BTreeSet<ValueId>> = vec![BTreeSet::new(); n];
        let mut upward_uses: Vec<BTreeSet<ValueId>> = vec![BTreeSet::new(); n];
        let mut edge_uses: BTreeMap<(BlockId, BlockId), BTreeSet<ValueId>> = BTreeMap::new();
        for block in &self.blocks {
            let mut defined = BTreeSet::new();
            for phi in &block.phis {
                block_defs[block.id as usize].insert(phi.dst);
                phi_defs[block.id as usize].insert(phi.dst);
                defined.insert(phi.dst);
                for input in &phi.inputs {
                    edge_uses
                        .entry((input.from, block.id))
                        .or_default()
                        .insert(input.value);
                }
            }
            for op in &block.instructions {
                for value in op.uses() {
                    if !defined.contains(&value) {
                        upward_uses[block.id as usize].insert(value);
                    }
                }
                for value in op.defs() {
                    defined.insert(value);
                    block_defs[block.id as usize].insert(value);
                }
            }
        }

        let mut live_in: Vec<BTreeSet<ValueId>> = vec![BTreeSet::new(); n];
        let mut live_out: Vec<BTreeSet<ValueId>> = vec![BTreeSet::new(); n];
        let mut queue: VecDeque<BlockId> = (0..n as BlockId).collect();
        let mut in_queue = vec![true; n];
        let mut steps = 0usize;
        let step_limit = (n + 1) * (self.value_kinds.len() + 1) * 4 + 32;
        while let Some(block) = queue.pop_front() {
            in_queue[block as usize] = false;
            steps += 1;
            if steps > step_limit {
                return Err(ProgramError::LivenessDidNotConverge);
            }
            let mut out = BTreeSet::new();
            if matches!(self.blocks[block as usize].terminator, Terminator::Return) {
                out.extend(self.result_values.iter().copied());
            }
            for successor in self.blocks[block as usize].successors() {
                if let Some(uses) = edge_uses.get(&(block, successor)) {
                    out.extend(uses.iter().copied());
                }
                out.extend(live_in[successor as usize].iter().copied());
            }
            let mut new_in = upward_uses[block as usize].clone();
            for value in out.iter() {
                if !block_defs[block as usize].contains(value) {
                    new_in.insert(*value);
                }
            }
            for value in &phi_defs[block as usize] {
                new_in.remove(value);
            }
            if new_in != live_in[block as usize] || out != live_out[block as usize] {
                live_in[block as usize] = new_in;
                live_out[block as usize] = out;
                for &pred in &preds[block as usize] {
                    if !in_queue[pred as usize] {
                        in_queue[pred as usize] = true;
                        queue.push_back(pred);
                    }
                }
            }
        }

        let mut live_after = Vec::with_capacity(n);
        let mut live_before = Vec::with_capacity(n);
        for block in &self.blocks {
            let mut live = live_out[block.id as usize].clone();
            let mut after = vec![BTreeSet::new(); block.instructions.len()];
            let mut before = vec![BTreeSet::new(); block.instructions.len()];
            for index in (0..block.instructions.len()).rev() {
                after[index] = live.clone();
                let op = &block.instructions[index];
                for def in op.defs() {
                    live.remove(&def);
                }
                for use_value in op.uses() {
                    live.insert(use_value);
                }
                before[index] = live.clone();
            }
            if let Some(first) = before.first_mut() {
                for value in &phi_defs[block.id as usize] {
                    first.remove(value);
                }
            }
            live_after.push(after);
            live_before.push(before);
        }

        Ok(Liveness {
            live_in,
            live_out,
            live_before,
            live_after,
        })
    }
}

/// Liveness results indexed by block and instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Liveness {
    pub live_in: Vec<BTreeSet<ValueId>>,
    pub live_out: Vec<BTreeSet<ValueId>>,
    pub live_before: Vec<Vec<BTreeSet<ValueId>>>,
    pub live_after: Vec<Vec<BTreeSet<ValueId>>>,
}

impl Liveness {
    pub fn live_at_exit(
        &self,
        block: BlockId,
        after: usize,
        operands: &[ValueId],
    ) -> BTreeSet<ValueId> {
        let mut live = if after == 0 {
            if self.live_before[block as usize].is_empty() {
                self.live_in[block as usize].clone()
            } else {
                self.live_before[block as usize][0].clone()
            }
        } else {
            self.live_after[block as usize][after - 1].clone()
        };
        live.extend(operands.iter().copied());
        live
    }
}

/// Errors from CFG validation and liveness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramError {
    EmptyProgram,
    BadEntry(BlockId),
    BadBlockId {
        index: usize,
        id: BlockId,
    },
    BadSuccessor {
        block: BlockId,
        successor: BlockId,
    },
    DuplicateDef(ValueId),
    UndefinedValue(ValueId),
    MissingKind {
        value: ValueId,
        what: &'static str,
    },
    CallAbi,
    KindMismatch {
        value: ValueId,
        kind: NumericKind,
    },
    PhiPredecessorMismatch {
        block: BlockId,
        value: ValueId,
    },
    ExitOutOfBounds {
        block: BlockId,
        after: usize,
        len: usize,
    },
    BadBytecodeOffset {
        block: BlockId,
        offset: u32,
    },
    BadRecoveryKind(ValueId),
    LivenessDidNotConverge,
}

impl fmt::Display for ProgramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyProgram => write!(f, "program has no blocks"),
            Self::BadEntry(entry) => write!(f, "entry block {entry} is out of range"),
            Self::BadBlockId { index, id } => write!(f, "block {index} has id {id}"),
            Self::BadSuccessor { block, successor } => {
                write!(f, "block {block} has bad successor {successor}")
            }
            Self::DuplicateDef(value) => write!(f, "value {value} is defined twice"),
            Self::UndefinedValue(value) => write!(f, "value {value} is used before definition"),
            Self::MissingKind { value, what } => {
                write!(f, "{what} {value} has no numeric kind")
            }
            Self::KindMismatch { value, kind } => {
                write!(f, "value {value} does not have kind {kind:?}")
            }
            Self::PhiPredecessorMismatch { block, value } => {
                write!(
                    f,
                    "phi {value} at block {block} does not match predecessors"
                )
            }
            Self::ExitOutOfBounds { block, after, len } => {
                write!(
                    f,
                    "exit in block {block} after {after} of {len} instructions"
                )
            }
            Self::BadBytecodeOffset { block, offset } => {
                write!(f, "exit offset {offset} precedes block {block}")
            }
            Self::BadRecoveryKind(value) => {
                write!(f, "recovery destination {value} is not Int32")
            }
            Self::CallAbi => write!(f, "call argument or result kinds do not match its ABI"),
            Self::LivenessDidNotConverge => write!(f, "liveness did not converge"),
        }
    }
}

impl std::error::Error for ProgramError {}

/// One checked frame slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSlot {
    pub index: u32,
    pub kind: NumericKind,
}

/// Checked spill frame layout. Each slot is one 8-byte cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameLayout {
    pub slots: Vec<FrameSlot>,
}

impl FrameLayout {
    pub fn allocate(&mut self, kind: NumericKind) -> u32 {
        let index = self.slots.len() as u32;
        self.slots.push(FrameSlot { index, kind });
        index
    }

    pub fn kind(&self, slot: u32) -> Option<NumericKind> {
        self.slots
            .get(slot as usize)
            .filter(|entry| entry.index == slot)
            .map(|entry| entry.kind)
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn validate(&self) -> Result<(), FrameError> {
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.index as usize != index {
                return Err(FrameError::BadIndex {
                    position: index,
                    slot: slot.index,
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    BadIndex { position: usize, slot: u32 },
    BadSlot(u32),
    KindMismatch { slot: u32, kind: NumericKind },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadIndex { position, slot } => {
                write!(f, "frame slot {position} has index {slot}")
            }
            Self::BadSlot(slot) => write!(f, "frame slot {slot} is out of range"),
            Self::KindMismatch { slot, kind } => {
                write!(f, "frame slot {slot} does not hold {kind:?}")
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// Register assignment produced by interference-graph coloring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    pub locations: BTreeMap<ValueId, Location>,
    pub frame: FrameLayout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllocationError {
    OutOfRegisters { value: ValueId, kind: NumericKind },
    Interference { a: ValueId, b: ValueId },
    Frame(FrameError),
}

impl fmt::Display for AllocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRegisters { value, kind } => {
                write!(f, "no free {kind:?} register for value {value}")
            }
            Self::Interference { a, b } => write!(f, "values {a} and {b} share a register"),
            Self::Frame(error) => write!(f, "frame: {error}"),
        }
    }
}

impl std::error::Error for AllocationError {}

impl Program {
    /// Assign registers with greedy interference coloring. Values whose live
    /// ranges do not overlap reuse the same register, including values in a
    /// loop that are not live across the backedge.
    pub fn allocate(&self, liveness: &Liveness) -> Result<Allocation, AllocationError> {
        let mut interferes: BTreeMap<ValueId, BTreeSet<ValueId>> = BTreeMap::new();
        let mut clique = |set: &BTreeSet<ValueId>| {
            let values: Vec<ValueId> = set.iter().copied().collect();
            for (i, a) in values.iter().enumerate() {
                for b in &values[i + 1..] {
                    interferes.entry(*a).or_default().insert(*b);
                    interferes.entry(*b).or_default().insert(*a);
                }
            }
        };
        for block in 0..self.blocks.len() {
            clique(&liveness.live_in[block]);
            clique(&liveness.live_out[block]);
            for set in &liveness.live_before[block] {
                clique(set);
            }
            for set in &liveness.live_after[block] {
                clique(set);
            }
            for exit in &self.blocks[block].exits {
                clique(&liveness.live_at_exit(block as BlockId, exit.after, &exit.operands));
            }
        }

        let mut first: BTreeMap<ValueId, (usize, usize)> = BTreeMap::new();
        for block in &self.blocks {
            for phi in &block.phis {
                first.entry(phi.dst).or_insert((block.id as usize, 0));
            }
            for (index, op) in block.instructions.iter().enumerate() {
                for value in op.defs() {
                    first.entry(value).or_insert((block.id as usize, index + 1));
                }
            }
        }
        let mut values: Vec<ValueId> = first.keys().copied().collect();
        values.sort_by_key(|value| first[value]);

        let mut call_live = BTreeSet::new();
        for block in 0..self.blocks.len() {
            for (index, op) in self.blocks[block].instructions.iter().enumerate() {
                if let Op::Call { dst, .. } | Op::CallKnown { dst, .. } = op {
                    for value in &liveness.live_after[block][index] {
                        if Some(*value) != *dst {
                            call_live.insert(*value);
                        }
                    }
                }
            }
        }

        let mut locations = BTreeMap::new();
        let mut frame = FrameLayout::default();
        for value in values {
            let kind = self.value_kinds[&value];
            if call_live.contains(&value) {
                locations.insert(value, Location::Frame(frame.allocate(kind)));
                continue;
            }
            let mut used = BTreeSet::new();
            if let Some(neighbors) = interferes.get(&value) {
                for neighbor in neighbors {
                    if let Some(location) = locations.get(neighbor) {
                        let same_file = matches!(
                            (kind, *location),
                            (NumericKind::Double, Location::Fpr(_))
                                | (NumericKind::Int32, Location::Gpr(_))
                                | (NumericKind::Int52, Location::Gpr(_))
                        );
                        if same_file {
                            used.insert(location_index(*location));
                        }
                    }
                }
            }
            let limit = if kind == NumericKind::Double {
                MAX_ALLOC_FPR
            } else {
                MAX_ALLOC_GPR
            };
            let mut chosen = None;
            for index in 0..=limit {
                if !used.contains(&index) {
                    chosen = Some(index);
                    break;
                }
            }
            let location = match chosen {
                Some(index) if kind == NumericKind::Double => Location::Fpr(Fpr(index)),
                Some(index) => Location::Gpr(Gpr(index)),
                None => Location::Frame(frame.allocate(kind)),
            };
            locations.insert(value, location);
        }
        let allocation = Allocation { locations, frame };
        allocation.validate(&interferes)?;
        for (value, location) in &allocation.locations {
            if let Location::Frame(slot) = location {
                let kind = self.value_kinds[value];
                if allocation.frame.kind(*slot) != Some(kind) {
                    return Err(AllocationError::Frame(FrameError::KindMismatch {
                        slot: *slot,
                        kind,
                    }));
                }
            }
        }
        Ok(allocation)
    }
}

impl Allocation {
    pub fn location(&self, value: ValueId) -> Option<Location> {
        self.locations.get(&value).copied()
    }

    fn validate(
        &self,
        interferes: &BTreeMap<ValueId, BTreeSet<ValueId>>,
    ) -> Result<(), AllocationError> {
        self.frame.validate().map_err(AllocationError::Frame)?;
        for (value, neighbors) in interferes {
            for neighbor in neighbors {
                if value < neighbor
                    && self.locations.contains_key(value)
                    && self.locations.get(value) == self.locations.get(neighbor)
                {
                    return Err(AllocationError::Interference {
                        a: *value,
                        b: *neighbor,
                    });
                }
            }
        }
        Ok(())
    }
}

impl ValueLocator for Allocation {
    fn location_at(&self, value: ValueId, _position: Position) -> Option<Location> {
        self.location(value)
    }

    fn frame(&self) -> &FrameLayout {
        &self.frame
    }
}

fn location_index(location: Location) -> u8 {
    match location {
        Location::Gpr(register) => register.0,
        Location::Fpr(register) => register.0,
        Location::Frame(_) => 0,
    }
}

/// One parallel move for an edge shuffle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub dst: Location,
    pub src: Location,
    pub kind: NumericKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveError {
    KindMismatch { dst: Location, src: Location },
    NoScratch { kind: NumericKind },
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KindMismatch { dst, src } => {
                write!(f, "parallel move from {src:?} to {dst:?} mixes files")
            }
            Self::NoScratch { kind } => write!(f, "no scratch register for {kind:?} moves"),
        }
    }
}

impl std::error::Error for MoveError {}

/// Lower parallel edge moves, breaking cycles with a scratch register.
pub fn lower_parallel_moves(moves: &[Move]) -> Result<Vec<Instruction>, MoveError> {
    let mut moves = moves.to_vec();
    let mut out = Vec::new();
    // Save frame sources that are also frame destinations before overwriting.
    let frame_destinations: BTreeSet<u32> = moves.iter().filter_map(|mv| mv.dst.frame()).collect();
    let mut saved_gpr: BTreeMap<u32, Gpr> = BTreeMap::new();
    let mut saved_fpr: BTreeMap<u32, Fpr> = BTreeMap::new();
    for mv in &moves {
        let Location::Frame(slot) = mv.src else {
            continue;
        };
        if !frame_destinations.contains(&slot) {
            continue;
        }
        if mv.kind == NumericKind::Double {
            if !saved_fpr.contains_key(&slot) {
                if saved_fpr.len() >= 2 {
                    return Err(MoveError::NoScratch {
                        kind: NumericKind::Double,
                    });
                }
                let scratch = if saved_fpr.is_empty() {
                    Fpr(SPILL_SCRATCH_FPR)
                } else {
                    Fpr(SPILL_SCRATCH_FPR2)
                };
                out.push(Instruction::LoadFrameFpr { dst: scratch, slot });
                saved_fpr.insert(slot, scratch);
            }
        } else if !saved_gpr.contains_key(&slot) {
            if saved_gpr.len() >= 2 {
                return Err(MoveError::NoScratch { kind: mv.kind });
            }
            let scratch = if saved_gpr.is_empty() {
                Gpr(SPILL_SCRATCH_GPR)
            } else {
                Gpr(SPILL_SCRATCH_GPR2)
            };
            out.push(load_gpr_frame(mv.kind, scratch, slot));
            saved_gpr.insert(slot, scratch);
        }
    }
    for mv in &mut moves {
        if let Location::Frame(slot) = mv.src {
            if mv.kind == NumericKind::Double {
                if let Some(scratch) = saved_fpr.get(&slot) {
                    mv.src = Location::Fpr(*scratch);
                }
            } else if let Some(scratch) = saved_gpr.get(&slot) {
                mv.src = Location::Gpr(*scratch);
            }
        }
    }
    // Frame destinations do not clobber register sources, so write them first.
    for mv in &moves {
        let Location::Frame(dst) = mv.dst else {
            continue;
        };
        match mv.src {
            Location::Gpr(src) => out.push(match mv.kind {
                NumericKind::Int52 => Instruction::StoreFrame64 { src, slot: dst },
                NumericKind::Int32 => Instruction::StoreFrame32 { src, slot: dst },
                NumericKind::Double => {
                    return Err(MoveError::KindMismatch {
                        dst: mv.dst,
                        src: mv.src,
                    });
                }
            }),
            Location::Fpr(src) => {
                if mv.kind != NumericKind::Double {
                    return Err(MoveError::KindMismatch {
                        dst: mv.dst,
                        src: mv.src,
                    });
                }
                out.push(Instruction::StoreFrameFpr { src, slot: dst });
            }
            Location::Frame(src) => {
                if src == dst {
                    continue;
                }
                match mv.kind {
                    NumericKind::Double => {
                        out.push(Instruction::LoadFrameFpr {
                            dst: Fpr(SPILL_SCRATCH_FPR),
                            slot: src,
                        });
                        out.push(Instruction::StoreFrameFpr {
                            src: Fpr(SPILL_SCRATCH_FPR),
                            slot: dst,
                        });
                    }
                    NumericKind::Int52 => {
                        out.push(Instruction::LoadFrame64 {
                            dst: Gpr(SPILL_SCRATCH_GPR),
                            slot: src,
                        });
                        out.push(Instruction::StoreFrame64 {
                            src: Gpr(SPILL_SCRATCH_GPR),
                            slot: dst,
                        });
                    }
                    NumericKind::Int32 => {
                        out.push(Instruction::LoadFrame32 {
                            dst: Gpr(SPILL_SCRATCH_GPR),
                            slot: src,
                        });
                        out.push(Instruction::StoreFrame32 {
                            src: Gpr(SPILL_SCRATCH_GPR),
                            slot: dst,
                        });
                    }
                }
            }
        }
    }
    for kind in [NumericKind::Int32, NumericKind::Int52, NumericKind::Double] {
        let group: Vec<Move> = moves
            .iter()
            .copied()
            .filter(|mv| mv.kind == kind && mv.dst.frame().is_none())
            .collect();
        if group.is_empty() {
            continue;
        }
        if kind == NumericKind::Double {
            out.extend(lower_fpr_group(&group)?);
        } else {
            out.extend(lower_gpr_group(&group, kind)?);
        }
    }
    Ok(out)
}

fn move_gpr(kind: NumericKind, dst: Gpr, src: Gpr) -> Instruction {
    if kind == NumericKind::Int52 {
        Instruction::Mov64 { dst, src }
    } else {
        Instruction::Mov32 { dst, src }
    }
}

fn load_gpr_frame(kind: NumericKind, dst: Gpr, slot: u32) -> Instruction {
    if kind == NumericKind::Int52 {
        Instruction::LoadFrame64 { dst, slot }
    } else {
        Instruction::LoadFrame32 { dst, slot }
    }
}

fn lower_gpr_group(moves: &[Move], kind: NumericKind) -> Result<Vec<Instruction>, MoveError> {
    let mut used = BTreeSet::new();
    for mv in moves {
        if let Location::Gpr(register) = mv.dst {
            used.insert(register.0);
        }
        if let Location::Gpr(register) = mv.src {
            used.insert(register.0);
        }
    }
    let scratch = [Gpr(SPILL_SCRATCH_GPR), Gpr(SPILL_SCRATCH_GPR2)]
        .into_iter()
        .find(|register| !used.contains(&register.0))
        .ok_or(MoveError::NoScratch { kind })?;
    let mut pending: Vec<Move> = moves
        .iter()
        .copied()
        .filter(|mv| mv.dst != mv.src)
        .collect();
    let mut out = Vec::new();
    while !pending.is_empty() {
        let sources: BTreeSet<Location> = pending
            .iter()
            .filter_map(|mv| match mv.src {
                Location::Gpr(_) => Some(mv.src),
                _ => None,
            })
            .collect();
        if let Some(index) = pending.iter().position(|mv| !sources.contains(&mv.dst)) {
            let mv = pending.remove(index);
            let dst = mv.dst.gpr().expect("gpr destination");
            match mv.src {
                Location::Gpr(src) => out.push(move_gpr(kind, dst, src)),
                Location::Frame(slot) => out.push(load_gpr_frame(kind, dst, slot)),
                Location::Fpr(_) => {
                    return Err(MoveError::KindMismatch {
                        dst: mv.dst,
                        src: mv.src,
                    });
                }
            }
            continue;
        }
        // A register cycle: save one register source and rewrite its readers.
        let Some(first) = pending.iter().copied().find(|mv| mv.src.gpr().is_some()) else {
            return Err(MoveError::NoScratch { kind });
        };
        let src = first.src.gpr().expect("gpr source");
        out.push(move_gpr(kind, scratch, src));
        for mv in &mut pending {
            if mv.src == first.src {
                mv.src = Location::Gpr(scratch);
            }
        }
    }
    Ok(out)
}

fn lower_fpr_group(moves: &[Move]) -> Result<Vec<Instruction>, MoveError> {
    let mut used = BTreeSet::new();
    for mv in moves {
        if let Location::Fpr(register) = mv.dst {
            used.insert(register.0);
        }
        if let Location::Fpr(register) = mv.src {
            used.insert(register.0);
        }
    }
    let scratch = [Fpr(SPILL_SCRATCH_FPR), Fpr(SPILL_SCRATCH_FPR2)]
        .into_iter()
        .find(|register| !used.contains(&register.0))
        .ok_or(MoveError::NoScratch {
            kind: NumericKind::Double,
        })?;
    let mut pending: Vec<Move> = moves
        .iter()
        .copied()
        .filter(|mv| mv.dst != mv.src)
        .collect();
    let mut out = Vec::new();
    while !pending.is_empty() {
        let sources: BTreeSet<Location> = pending
            .iter()
            .filter_map(|mv| match mv.src {
                Location::Fpr(_) => Some(mv.src),
                _ => None,
            })
            .collect();
        if let Some(index) = pending.iter().position(|mv| !sources.contains(&mv.dst)) {
            let mv = pending.remove(index);
            let dst = mv.dst.fpr().expect("fpr destination");
            match mv.src {
                Location::Fpr(src) => out.push(Instruction::FmovFpr { dst, src }),
                Location::Frame(slot) => {
                    out.push(Instruction::LoadFrameFpr { dst, slot });
                }
                Location::Gpr(_) => {
                    return Err(MoveError::KindMismatch {
                        dst: mv.dst,
                        src: mv.src,
                    });
                }
            }
            continue;
        }
        let Some(first) = pending.iter().copied().find(|mv| mv.src.fpr().is_some()) else {
            return Err(MoveError::NoScratch {
                kind: NumericKind::Double,
            });
        };
        let src = first.src.fpr().expect("fpr source");
        out.push(Instruction::FmovFpr { dst: scratch, src });
        for mv in &mut pending {
            if mv.src == first.src {
                mv.src = Location::Fpr(scratch);
            }
        }
    }
    Ok(out)
}

/// One value in a checked exit side table.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitValueSlot {
    pub value: ValueId,
    pub kind: NumericKind,
    pub technique: RecoveryTechnique,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecoveryTechnique {
    Register(Location),
    Constant(ExitValue),
}

/// A checked exit side table that rebuilds bytecode state.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitSideTable {
    pub exit: ExitId,
    pub block: BlockId,
    pub bytecode_offset: u32,
    /// Program point where this table is used.
    pub position: Position,
    pub kind: BailoutKind,
    pub recovery: Recovery,
    pub speculation: Option<SpeculationRecovery>,
    pub slots: Vec<ExitValueSlot>,
    /// Frame layout for spill slots referenced by this table.
    pub frame: FrameLayout,
}

/// Rebuilt bytecode state at an exit.
#[derive(Clone, Debug, PartialEq)]
pub struct BytecodeState {
    pub block: BlockId,
    pub bytecode_offset: u32,
    pub values: BTreeMap<ValueId, ExitValue>,
}

impl BytecodeState {
    pub fn same_bits(&self, other: &Self) -> bool {
        self.block == other.block
            && self.bytecode_offset == other.bytecode_offset
            && self.values.len() == other.values.len()
            && self.values.iter().all(|(value, left)| {
                other
                    .values
                    .get(value)
                    .is_some_and(|right| left.same_bits(*right))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitError {
    BadBlock(BlockId),
    BadOffset { block: BlockId, offset: u32 },
    MissingKind(ValueId),
    MissingLocation(ValueId),
    DuplicateValue(ValueId),
    KindLocationMismatch { value: ValueId, kind: NumericKind },
    BadRecovery(ValueId),
    UndefinedValue(ValueId),
    Frame(FrameError),
}

impl fmt::Display for ExitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadBlock(block) => write!(f, "exit block {block} is out of range"),
            Self::BadOffset { block, offset } => {
                write!(f, "exit offset {offset} precedes block {block}")
            }
            Self::MissingKind(value) => write!(f, "value {value} has no kind"),
            Self::MissingLocation(value) => write!(f, "value {value} has no location"),
            Self::DuplicateValue(value) => write!(f, "value {value} appears twice"),
            Self::KindLocationMismatch { value, kind } => {
                write!(f, "value {value} kind {kind:?} does not match its location")
            }
            Self::BadRecovery(value) => write!(f, "bad recovery destination {value}"),
            Self::UndefinedValue(value) => write!(f, "value {value} is not defined"),
            Self::Frame(error) => write!(f, "frame: {error}"),
        }
    }
}

impl std::error::Error for ExitError {}

impl ExitSideTable {
    pub fn build(
        program: &Program,
        liveness: &Liveness,
        allocation: &Allocation,
        block: BlockId,
        exit: &ExitPoint,
    ) -> Result<Self, ExitError> {
        Self::build_at(
            program,
            liveness,
            allocation,
            Position {
                block,
                index: exit.after as u32,
            },
            block,
            exit,
        )
    }

    pub fn build_at(
        program: &Program,
        liveness: &Liveness,
        locator: &dyn ValueLocator,
        position: Position,
        block: BlockId,
        exit: &ExitPoint,
    ) -> Result<Self, ExitError> {
        let block_ref = program
            .blocks
            .get(block as usize)
            .ok_or(ExitError::BadBlock(block))?;
        if exit.bytecode_offset < block_ref.bytecode_offset {
            return Err(ExitError::BadOffset {
                block,
                offset: exit.bytecode_offset,
            });
        }
        let live = liveness.live_at_exit(block, exit.after, &exit.operands);
        let mut slots = Vec::new();
        for value in live {
            let kind = *program
                .value_kinds
                .get(&value)
                .ok_or(ExitError::MissingKind(value))?;
            if let Some(remat) = locator.remat_at(value, position) {
                let constant = remat.evaluate().ok_or(ExitError::BadRecovery(value))?;
                slots.push(ExitValueSlot {
                    value,
                    kind,
                    technique: RecoveryTechnique::Constant(constant),
                });
                continue;
            }
            let location = locator
                .location_at(value, position)
                .ok_or(ExitError::MissingLocation(value))?;
            let location_ok = match (kind, location) {
                (NumericKind::Double, Location::Fpr(_))
                | (NumericKind::Int32, Location::Gpr(_))
                | (NumericKind::Int52, Location::Gpr(_)) => true,
                (NumericKind::Double, Location::Frame(slot))
                | (NumericKind::Int32, Location::Frame(slot))
                | (NumericKind::Int52, Location::Frame(slot)) => {
                    locator.frame().kind(slot) == Some(kind)
                }
                _ => false,
            };
            if !location_ok {
                return Err(ExitError::KindLocationMismatch { value, kind });
            }
            slots.push(ExitValueSlot {
                value,
                kind,
                technique: RecoveryTechnique::Register(location),
            });
        }
        let table = Self {
            exit: exit.id,
            block,
            bytecode_offset: exit.bytecode_offset,
            position,
            kind: exit.kind,
            recovery: exit.recovery,
            speculation: exit.speculation.clone(),
            slots,
            frame: locator.frame().clone(),
        };
        table.validate(program)?;
        Ok(table)
    }

    pub fn validate(&self, program: &Program) -> Result<(), ExitError> {
        let block = program
            .blocks
            .get(self.block as usize)
            .ok_or(ExitError::BadBlock(self.block))?;
        if self.bytecode_offset < block.bytecode_offset {
            return Err(ExitError::BadOffset {
                block: self.block,
                offset: self.bytecode_offset,
            });
        }
        let mut seen = BTreeSet::new();
        self.frame.validate().map_err(ExitError::Frame)?;
        for slot in &self.slots {
            if !seen.insert(slot.value) {
                return Err(ExitError::DuplicateValue(slot.value));
            }
            if !program.value_kinds.contains_key(&slot.value) {
                return Err(ExitError::UndefinedValue(slot.value));
            }
            if let RecoveryTechnique::Register(location) = slot.technique {
                match (slot.kind, location) {
                    (NumericKind::Double, Location::Fpr(register)) => {
                        if register.0 > MAX_ALLOC_FPR {
                            return Err(ExitError::KindLocationMismatch {
                                value: slot.value,
                                kind: slot.kind,
                            });
                        }
                    }
                    (NumericKind::Int32, Location::Gpr(register))
                    | (NumericKind::Int52, Location::Gpr(register)) => {
                        if register.0 > MAX_ALLOC_GPR {
                            return Err(ExitError::KindLocationMismatch {
                                value: slot.value,
                                kind: slot.kind,
                            });
                        }
                    }
                    (_, Location::Frame(frame_slot)) => {
                        if self.frame.kind(frame_slot) != Some(slot.kind) {
                            return Err(ExitError::KindLocationMismatch {
                                value: slot.value,
                                kind: slot.kind,
                            });
                        }
                    }
                    _ => {
                        return Err(ExitError::KindLocationMismatch {
                            value: slot.value,
                            kind: slot.kind,
                        });
                    }
                }
            }
        }
        if let Some(speculation) = &self.speculation {
            if !program.value_kinds.contains_key(&speculation.dest) {
                return Err(ExitError::BadRecovery(speculation.dest));
            }
            if let Some(src) = speculation.src
                && !program.value_kinds.contains_key(&src)
            {
                return Err(ExitError::BadRecovery(src));
            }
        }
        Ok(())
    }

    /// Rebuild the bytecode state from a machine state at this exit.
    pub fn rebuild(
        &self,
        program: &Program,
        allocation: &Allocation,
        machine: &Machine,
    ) -> Result<BytecodeState, ExitError> {
        self.rebuild_with(program, allocation, machine)
    }

    /// Rebuild using a position-aware locator.
    pub fn rebuild_with(
        &self,
        program: &Program,
        locator: &dyn ValueLocator,
        machine: &Machine,
    ) -> Result<BytecodeState, ExitError> {
        self.validate(program)?;
        let recovered = self.speculation.as_ref().and_then(|speculation| {
            recover_with(program, locator, self.position, machine, speculation)
        });
        let mut values = BTreeMap::new();
        for slot in &self.slots {
            let value = if let Some((dest, value)) = recovered {
                if dest == slot.value {
                    value
                } else {
                    read_slot(slot, machine)?
                }
            } else {
                read_slot(slot, machine)?
            };
            values.insert(slot.value, value);
        }
        Ok(BytecodeState {
            block: self.block,
            bytecode_offset: self.bytecode_offset,
            values,
        })
    }
}

fn read_slot(slot: &ExitValueSlot, machine: &Machine) -> Result<ExitValue, ExitError> {
    match slot.technique {
        RecoveryTechnique::Constant(value) => Ok(value),
        RecoveryTechnique::Register(location) => match (slot.kind, location) {
            (NumericKind::Int32, Location::Gpr(register)) => {
                Ok(ExitValue::Int32(machine.u64(register) as u32 as i32))
            }
            (NumericKind::Int52, Location::Gpr(register)) => {
                Ok(ExitValue::Int52(machine.u64(register) as i64))
            }
            (NumericKind::Double, Location::Fpr(register)) => {
                Ok(ExitValue::Double(machine.f64(register)))
            }
            (NumericKind::Int32, Location::Frame(slot)) => {
                Ok(ExitValue::Int32(machine.frame_u64(slot) as u32 as i32))
            }
            (NumericKind::Int52, Location::Frame(slot)) => {
                Ok(ExitValue::Int52(machine.frame_u64(slot) as i64))
            }
            (NumericKind::Double, Location::Frame(slot)) => {
                Ok(ExitValue::Double(machine.frame_f64(slot)))
            }
            _ => Err(ExitError::KindLocationMismatch {
                value: slot.value,
                kind: slot.kind,
            }),
        },
    }
}

fn recover_with(
    program: &Program,
    locator: &dyn ValueLocator,
    position: Position,
    machine: &Machine,
    speculation: &SpeculationRecovery,
) -> Option<(ValueId, ExitValue)> {
    let dest_location = locator.location_at(speculation.dest, position)?;
    let dest = match (program.value_kinds.get(&speculation.dest)?, dest_location) {
        (NumericKind::Int32, Location::Gpr(register)) => machine.u64(register) as u32 as i32,
        (NumericKind::Int32, Location::Frame(slot)) => machine.frame_u64(slot) as u32 as i32,
        _ => return None,
    };
    let src = speculation
        .src
        .and_then(|value| locator.location_at(value, position))
        .and_then(|location| match location {
            Location::Gpr(register) => Some(machine.u64(register) as u32 as i32),
            Location::Frame(slot) => Some(machine.frame_u64(slot) as u32 as i32),
            Location::Fpr(_) => None,
        });
    let value = match speculation.kind {
        Recovery::SpeculativeAdd => dest.wrapping_sub(src?),
        Recovery::SpeculativeAddSelf => (dest >> 1) ^ 0x8000_0000u32 as i32,
        Recovery::SpeculativeAddImmediate => dest.wrapping_sub(speculation.immediate?),
        Recovery::None => return None,
    };
    Some((speculation.dest, ExitValue::Int32(value)))
}
