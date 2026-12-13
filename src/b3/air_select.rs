// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3LowerToAir.cpp (Copyright (C) 2015-2026 Apple Inc.;
//                                              Copyright (C) 2014-2026 the V8 project authors)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Verified pure B3-to-Air selection boundary for the scalar integer and
//! control subset (`Int32`, `Int64`, `Jump`, `Branch`, `Return`, `Oops`,
//! `Phi`/`Upsilon`).
//!
//! Consumes ONLY public [`crate::air`] interfaces (`Code`, `Block`, `Inst`,
//! `Mention`, `Role`, `Tmp`, `Options`, `AllocateOptions`, `BankBudget`,
//! `analyze`, `allocate`) without mutating Air internals or emitting machine
//! bytes. Every selected [`AirSelection`] is immediately verified by
//! `air::analyze` and explicitly refuses unsupported opcodes or non-integer
//! types via [`ValueError::UnsupportedOpcode`] / [`ValueError::BadType`].

use std::collections::{BTreeMap, HashMap};

use crate::air::{
    self, AllocateError, AllocateOptions, Allocation, BankBudget, Block as AirBlock,
    Code as AirCode, Inst as AirInst, Liveness as AirLiveness, MAX_BLOCKS, MAX_INSTS,
    MAX_TMP_INDEX, Mention, Options as AirOptions, Role, Tmp,
};

use super::common::{
    chill_div, chill_mod, count_leading_zeros_i32, count_leading_zeros_i64,
    count_trailing_zeros_i32, count_trailing_zeros_i64, popcount_i32, popcount_i64, rotate_left,
    rotate_right,
};
use super::eval::{EvalOutcome, EvalTermination, EvalValue, TrapKind};
use super::lowering::{LowerBlockId, LoweringPlan};
use super::procedure::Procedure;
use super::value::{
    BlockId, GPR_COUNT, HandleId, Opcode, ProcedureId, Type, ValueError, ValueId, WorkBudget,
};

/// Symbolic frame pointer matching [`super::eval`].
const SYMBOLIC_FRAME_POINTER: i64 = 0x1000_0000;

/// Integer operand/result width in the pure integer Air subset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AirIntWidth {
    W32,
    W64,
}

impl AirIntWidth {
    pub const fn bytes(self) -> u32 {
        match self {
            AirIntWidth::W32 => 4,
            AirIntWidth::W64 => 8,
        }
    }

    const fn def_role(self) -> Role {
        match self {
            AirIntWidth::W32 => Role::ZDef,
            AirIntWidth::W64 => Role::Def,
        }
    }
}

/// Selected integer/control Air operation, 1-to-1 with each [`AirInst`] in
/// [`AirSelection::code`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirOp {
    Nop,
    MoveImm32 {
        dst: Tmp,
        value: i32,
    },
    MoveImm64 {
        dst: Tmp,
        value: i64,
    },
    CopyReg {
        src: Tmp,
        dst: Tmp,
    },
    LoadFramePointer {
        dst: Tmp,
    },
    Move {
        width: AirIntWidth,
        src: Tmp,
        dst: Tmp,
    },
    Depend {
        width: AirIntWidth,
        phantom: Tmp,
        dst: Tmp,
    },
    PhiRead {
        width: AirIntWidth,
        shadow: Tmp,
        dst: Tmp,
    },
    UpsilonMove {
        width: AirIntWidth,
        src: Tmp,
        shadow: Tmp,
    },
    Unary {
        op: Opcode,
        src_width: AirIntWidth,
        dst_width: AirIntWidth,
        src: Tmp,
        dst: Tmp,
    },
    Binary {
        op: Opcode,
        chill: bool,
        width: AirIntWidth,
        lhs: Tmp,
        rhs: Tmp,
        dst: Tmp,
    },
    Compare {
        op: Opcode,
        operand_width: AirIntWidth,
        lhs: Tmp,
        rhs: Tmp,
        dst: Tmp,
    },
    Select {
        width: AirIntWidth,
        cond: Tmp,
        if_true: Tmp,
        if_false: Tmp,
        dst: Tmp,
    },
    Jump {
        target: u32,
    },
    Branch {
        cond: Tmp,
        cond_width: AirIntWidth,
        taken: u32,
        not_taken: u32,
    },
    Return {
        value: Option<(Tmp, AirIntWidth)>,
    },
    Oops,
}

/// One selected Air basic block pairing its B3 origin block with typed [`AirOp`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedAirBlock {
    pub air_index: u32,
    pub b3_block: BlockId,
    pub ops: Vec<AirOp>,
    pub b3_values: Vec<ValueId>,
}

/// Verified pure B3-to-Air selection output for the integer + control subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirSelection {
    proc_id: ProcedureId,
    cfg_epoch: u64,
    code: AirCode,
    liveness: AirLiveness,
    blocks: Vec<SelectedAirBlock>,
    b3_to_air_block: HashMap<BlockId, u32>,
    b3_to_tmp: HashMap<ValueId, Tmp>,
    phi_to_shadow_tmp: HashMap<ValueId, Tmp>,
    precolored_gprs: BTreeMap<Tmp, u32>,
    tmp_widths: BTreeMap<Tmp, u32>,
}

impl AirSelection {
    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
    }

    pub fn is_stale(&self, proc: &Procedure) -> bool {
        self.proc_id != proc.id() || self.cfg_epoch != proc.cfg_epoch()
    }

    pub fn require_fresh(&self, proc: &Procedure) -> Result<(), ValueError> {
        if self.is_stale(proc) {
            return Err(ValueError::StaleAnalysis {
                expected_epoch: self.cfg_epoch,
                actual_epoch: proc.cfg_epoch(),
            });
        }
        Ok(())
    }

    /// Public [`crate::air::Code`] ready for `air::analyze`, `air::build_interference`,
    /// `air::allocate`, and `air::verify_allocation`.
    pub fn code(&self) -> &AirCode {
        &self.code
    }

    /// Verified [`crate::air::Liveness`] computed by `air::analyze` during selection.
    pub fn liveness(&self) -> &AirLiveness {
        &self.liveness
    }

    pub fn blocks(&self) -> &[SelectedAirBlock] {
        &self.blocks
    }

    pub fn air_block_of(&self, b3_block: BlockId) -> Option<u32> {
        self.b3_to_air_block.get(&b3_block).copied()
    }

    pub fn tmp_of(&self, b3_value: ValueId) -> Option<Tmp> {
        self.b3_to_tmp.get(&b3_value).copied()
    }

    pub fn phi_shadow_tmp_of(&self, phi: ValueId) -> Option<Tmp> {
        self.phi_to_shadow_tmp.get(&phi).copied()
    }

    pub fn precolored_gprs(&self) -> &BTreeMap<Tmp, u32> {
        &self.precolored_gprs
    }

    pub fn tmp_widths(&self) -> &BTreeMap<Tmp, u32> {
        &self.tmp_widths
    }

    /// Run public [`crate::air::allocate`] (coloring, spill assignment,
    /// spill/fill planning, and independent [`crate::air::verify_allocation`])
    /// over the selected GP temporaries with the given physical register palette.
    pub fn allocate_gp(&self, gp_palette: &[u32]) -> Result<Allocation, AllocateError> {
        let opts = AllocateOptions {
            gp: BankBudget {
                palette: gp_palette.to_vec(),
                precolored: self.precolored_gprs.clone(),
                widths: self.tmp_widths.clone(),
            },
            fp: BankBudget::default(),
            ..AllocateOptions::default()
        };
        air::allocate(&self.code, &opts)
    }
}

fn int_width_of(opcode: Opcode, ty: Type) -> Result<AirIntWidth, ValueError> {
    match ty {
        Type::Int32 => Ok(AirIntWidth::W32),
        Type::Int64 => Ok(AirIntWidth::W64),
        Type::Float | Type::Double | Type::Tuple(_) => Err(ValueError::UnsupportedOpcode {
            opcode,
            detail: "pure B3-to-Air integer selector only supports Int32/Int64/Void types",
        }),
        Type::Void => Err(ValueError::BadType {
            opcode,
            detail: "expected Int32 or Int64 value type in Air selection",
        }),
    }
}

fn push_unique_use(mentions: &mut Vec<Mention>, tmp: Tmp) {
    let m = Mention::new(tmp, Role::Use);
    if !mentions.contains(&m) {
        mentions.push(m);
    }
}

fn coalescable_copy(width: AirIntWidth, src: Tmp, dst: Tmp) -> AirInst {
    match width {
        AirIntWidth::W32 => AirInst::coalescable_zmove(src, dst),
        AirIntWidth::W64 => AirInst::coalescable_move(src, dst),
    }
}

/// Select a validated B3 [`Procedure`] in the integer + control subset into a
/// verified [`AirSelection`], bounded by `budget`.
///
/// Explicitly rejects unlowered `Get`/`Set`, unlowered `Switch`/`EntrySwitch`,
/// floats, tuples, memory ops (`Load`/`Store`/`Fence`), `Check*`, and
/// `Patchpoint` with [`ValueError::UnsupportedOpcode`].
pub fn select_b3_to_air(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    let plan = LoweringPlan::build(proc)?;
    select_lowering_plan_to_air(proc, &plan, budget)
}

/// Select a frozen [`LoweringPlan`] into a verified [`AirSelection`], checking
/// freshness against `proc` and enforcing `budget`.
pub fn select_lowering_plan_to_air(
    proc: &Procedure,
    plan: &LoweringPlan,
    budget: WorkBudget,
) -> Result<AirSelection, ValueError> {
    plan.require_fresh(proc)?;
    let mut tracker = budget.tracker("select_b3_to_air");

    let lower_blocks = plan.blocks();
    if lower_blocks.len() > MAX_BLOCKS {
        return Err(ValueError::BudgetExceeded {
            pass: "select_b3_to_air_blocks",
            limit: MAX_BLOCKS,
        });
    }

    // Reserve GP Tmp indices 0..GPR_COUNT for precolored argument GPRs;
    // virtual SSA/Phi temps start at GPR_COUNT.
    let mut next_vtmp: u32 = u32::from(GPR_COUNT);
    let mut alloc_tmp =
        |width: AirIntWidth, tmp_widths: &mut BTreeMap<Tmp, u32>| -> Result<Tmp, ValueError> {
            if next_vtmp > MAX_TMP_INDEX {
                return Err(ValueError::BudgetExceeded {
                    pass: "select_b3_to_air_tmps",
                    limit: MAX_TMP_INDEX as usize,
                });
            }
            let t = Tmp::gp(next_vtmp);
            next_vtmp += 1;
            tmp_widths.insert(t, width.bytes());
            Ok(t)
        };

    let mut b3_to_air_block: HashMap<BlockId, u32> = HashMap::with_capacity(lower_blocks.len());
    for lb in lower_blocks {
        b3_to_air_block.insert(lb.b3_id, lb.lower_id.0);
    }

    let mut b3_to_tmp: HashMap<ValueId, Tmp> = HashMap::new();
    let mut phi_to_shadow_tmp: HashMap<ValueId, Tmp> = HashMap::new();
    let mut precolored_gprs: BTreeMap<Tmp, u32> = BTreeMap::new();
    let mut tmp_widths: BTreeMap<Tmp, u32> = BTreeMap::new();

    // Pre-assign virtual Tmps for every non-Void B3 value and every Phi shadow slot.
    for lb in lower_blocks {
        if lb.ops.len() > MAX_INSTS {
            return Err(ValueError::BudgetExceeded {
                pass: "select_b3_to_air_insts",
                limit: MAX_INSTS,
            });
        }
        for op in &lb.ops {
            tracker.tick()?;
            let opcode = op.kind.opcode();
            // Reject unsupported opcodes explicitly up front.
            match opcode {
                Opcode::Const32
                | Opcode::Const64
                | Opcode::ArgumentReg
                | Opcode::FramePointer
                | Opcode::Nop
                | Opcode::Identity
                | Opcode::Opaque
                | Opcode::Depend
                | Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Mod
                | Opcode::UDiv
                | Opcode::UMod
                | Opcode::MulHigh
                | Opcode::UMulHigh
                | Opcode::BitAnd
                | Opcode::BitOr
                | Opcode::BitXor
                | Opcode::Shl
                | Opcode::SShr
                | Opcode::ZShr
                | Opcode::RotL
                | Opcode::RotR
                | Opcode::Clz
                | Opcode::Ctz
                | Opcode::Popcount
                | Opcode::Neg
                | Opcode::SExt8
                | Opcode::SExt16
                | Opcode::SExt8To64
                | Opcode::SExt16To64
                | Opcode::SExt32
                | Opcode::ZExt32
                | Opcode::Trunc
                | Opcode::Equal
                | Opcode::NotEqual
                | Opcode::LessThan
                | Opcode::GreaterThan
                | Opcode::LessEqual
                | Opcode::GreaterEqual
                | Opcode::Above
                | Opcode::Below
                | Opcode::AboveEqual
                | Opcode::BelowEqual
                | Opcode::Select
                | Opcode::Phi
                | Opcode::Upsilon
                | Opcode::Jump
                | Opcode::Branch
                | Opcode::Return
                | Opcode::Oops => {}
                _ => {
                    return Err(ValueError::UnsupportedOpcode {
                        opcode,
                        detail: "opcode is outside the pure integer/control B3-to-Air selection subset",
                    });
                }
            }

            if op.ty != Type::Void {
                let w = int_width_of(opcode, op.ty)?;
                let dst = alloc_tmp(w, &mut tmp_widths)?;
                b3_to_tmp.insert(op.b3_id, dst);
                if opcode == Opcode::Phi {
                    let shadow = alloc_tmp(w, &mut tmp_widths)?;
                    phi_to_shadow_tmp.insert(op.b3_id, shadow);
                }
            }
        }
    }

    // Emit parallel AirBlocks (`air::Block`) and typed `SelectedAirBlock`s.
    let mut air_blocks = Vec::with_capacity(lower_blocks.len());
    let mut selected_blocks = Vec::with_capacity(lower_blocks.len());

    let map_lower_block = |id: LowerBlockId| -> u32 { id.0 };

    for lb in lower_blocks {
        let mut insts = Vec::with_capacity(lb.ops.len());
        let mut ops = Vec::with_capacity(lb.ops.len());
        let mut b3_values = Vec::with_capacity(lb.ops.len());

        for lo in &lb.ops {
            tracker.tick()?;
            let opcode = lo.kind.opcode();
            let b3_val = proc.value(lo.b3_id);
            let child_tmp = |ci: usize| -> Result<(Tmp, AirIntWidth), ValueError> {
                let cid = b3_val.child(ci);
                let c_ty = proc.value(cid).ty();
                let w = int_width_of(opcode, c_ty)?;
                let t = b3_to_tmp.get(&cid).copied().ok_or(ValueError::OutOfRange {
                    id: HandleId::Value(cid),
                })?;
                Ok((t, w))
            };

            let (air_inst, air_op) =
                match opcode {
                    Opcode::Nop => (AirInst::pad(), AirOp::Nop),
                    Opcode::Const32 => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let value = b3_val.as_const32().unwrap_or(0);
                        (
                            AirInst::mentions([Mention::new(dst, Role::ZDef)]),
                            AirOp::MoveImm32 { dst, value },
                        )
                    }
                    Opcode::Const64 => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let value = b3_val.as_const64().unwrap_or(0);
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::MoveImm64 { dst, value },
                        )
                    }
                    Opcode::ArgumentReg => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let reg = b3_val
                            .as_argument_reg()
                            .ok_or(ValueError::BadPayload { opcode })?;
                        let r_idx = u32::from(reg.index());
                        let src = Tmp::gp(r_idx);
                        precolored_gprs.insert(src, r_idx);
                        tmp_widths.insert(src, 8);
                        (
                            AirInst::coalescable_move(src, dst),
                            AirOp::CopyReg { src, dst },
                        )
                    }
                    Opcode::FramePointer => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        (
                            AirInst::mentions([Mention::new(dst, Role::Def)]),
                            AirOp::LoadFramePointer { dst },
                        )
                    }
                    Opcode::Identity | Opcode::Opaque => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let (src, width) = child_tmp(0)?;
                        (
                            coalescable_copy(width, src, dst),
                            AirOp::Move { width, src, dst },
                        )
                    }
                    Opcode::Depend => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let (phantom, width) = child_tmp(0)?;
                        (
                            AirInst::mentions([
                                Mention::new(phantom, Role::Use),
                                Mention::new(dst, width.def_role()),
                            ]),
                            AirOp::Depend {
                                width,
                                phantom,
                                dst,
                            },
                        )
                    }
                    Opcode::Phi => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let shadow = phi_to_shadow_tmp[&lo.b3_id];
                        let width = int_width_of(opcode, lo.ty)?;
                        (
                            coalescable_copy(width, shadow, dst),
                            AirOp::PhiRead { width, shadow, dst },
                        )
                    }
                    Opcode::Upsilon => {
                        let (src, width) = child_tmp(0)?;
                        let phi_id = b3_val.as_upsilon_phi().ok_or(ValueError::Validation {
                            block: Some(lb.b3_id),
                            value: Some(lo.b3_id),
                            detail: "Upsilon missing target Phi during Air selection",
                        })?;
                        let shadow = phi_to_shadow_tmp.get(&phi_id).copied().ok_or(
                            ValueError::OutOfRange {
                                id: HandleId::Value(phi_id),
                            },
                        )?;
                        (
                            coalescable_copy(width, src, shadow),
                            AirOp::UpsilonMove { width, src, shadow },
                        )
                    }
                    Opcode::Add
                    | Opcode::Sub
                    | Opcode::Mul
                    | Opcode::Div
                    | Opcode::Mod
                    | Opcode::UDiv
                    | Opcode::UMod
                    | Opcode::MulHigh
                    | Opcode::UMulHigh
                    | Opcode::BitAnd
                    | Opcode::BitOr
                    | Opcode::BitXor
                    | Opcode::Shl
                    | Opcode::SShr
                    | Opcode::ZShr
                    | Opcode::RotL
                    | Opcode::RotR => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let width = int_width_of(opcode, lo.ty)?;
                        let (lhs, _) = child_tmp(0)?;
                        let (rhs, _) = child_tmp(1)?;
                        let mut mentions = Vec::with_capacity(3);
                        push_unique_use(&mut mentions, lhs);
                        push_unique_use(&mut mentions, rhs);
                        mentions.push(Mention::new(dst, width.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Binary {
                                op: opcode,
                                chill: lo.kind.is_chill(),
                                width,
                                lhs,
                                rhs,
                                dst,
                            },
                        )
                    }
                    Opcode::Neg
                    | Opcode::Clz
                    | Opcode::Ctz
                    | Opcode::Popcount
                    | Opcode::SExt8
                    | Opcode::SExt16
                    | Opcode::SExt8To64
                    | Opcode::SExt16To64
                    | Opcode::SExt32
                    | Opcode::ZExt32
                    | Opcode::Trunc => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let dst_width = int_width_of(opcode, lo.ty)?;
                        let (src, src_width) = child_tmp(0)?;
                        (
                            AirInst::mentions([
                                Mention::new(src, Role::Use),
                                Mention::new(dst, dst_width.def_role()),
                            ]),
                            AirOp::Unary {
                                op: opcode,
                                src_width,
                                dst_width,
                                src,
                                dst,
                            },
                        )
                    }
                    Opcode::Equal
                    | Opcode::NotEqual
                    | Opcode::LessThan
                    | Opcode::GreaterThan
                    | Opcode::LessEqual
                    | Opcode::GreaterEqual
                    | Opcode::Above
                    | Opcode::Below
                    | Opcode::AboveEqual
                    | Opcode::BelowEqual => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let (lhs, operand_width) = child_tmp(0)?;
                        let (rhs, _) = child_tmp(1)?;
                        let mut mentions = Vec::with_capacity(3);
                        push_unique_use(&mut mentions, lhs);
                        push_unique_use(&mut mentions, rhs);
                        mentions.push(Mention::new(dst, Role::ZDef));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Compare {
                                op: opcode,
                                operand_width,
                                lhs,
                                rhs,
                                dst,
                            },
                        )
                    }
                    Opcode::Select => {
                        let dst = b3_to_tmp[&lo.b3_id];
                        let width = int_width_of(opcode, lo.ty)?;
                        let (cond, _) = child_tmp(0)?;
                        let (if_true, _) = child_tmp(1)?;
                        let (if_false, _) = child_tmp(2)?;
                        let mut mentions = Vec::with_capacity(4);
                        push_unique_use(&mut mentions, cond);
                        push_unique_use(&mut mentions, if_true);
                        push_unique_use(&mut mentions, if_false);
                        mentions.push(Mention::new(dst, width.def_role()));
                        (
                            AirInst::mentions(mentions),
                            AirOp::Select {
                                width,
                                cond,
                                if_true,
                                if_false,
                                dst,
                            },
                        )
                    }
                    Opcode::Jump => {
                        let target = map_lower_block(lb.successors[0]);
                        (AirInst::pad(), AirOp::Jump { target })
                    }
                    Opcode::Branch => {
                        let (cond, cond_width) = child_tmp(0)?;
                        let taken = map_lower_block(lb.successors[0]);
                        let not_taken = map_lower_block(lb.successors[1]);
                        (
                            AirInst::mentions([Mention::new(cond, Role::Use)]),
                            AirOp::Branch {
                                cond,
                                cond_width,
                                taken,
                                not_taken,
                            },
                        )
                    }
                    Opcode::Return => {
                        if b3_val.num_children() == 1 {
                            let (ret_tmp, ret_w) = child_tmp(0)?;
                            (
                                AirInst::mentions([Mention::new(ret_tmp, Role::Use)]),
                                AirOp::Return {
                                    value: Some((ret_tmp, ret_w)),
                                },
                            )
                        } else {
                            (AirInst::pad(), AirOp::Return { value: None })
                        }
                    }
                    Opcode::Oops => (AirInst::pad(), AirOp::Oops),
                    _ => unreachable!("unsupported opcodes already rejected above"),
                };

            insts.push(air_inst);
            ops.push(air_op);
            b3_values.push(lo.b3_id);
        }

        // Air liveness rejects duplicate successor indices on a single block.
        let mut air_succs: Vec<u32> = Vec::with_capacity(lb.successors.len());
        for &s in &lb.successors {
            let idx = map_lower_block(s);
            if !air_succs.contains(&idx) {
                air_succs.push(idx);
            }
        }

        air_blocks.push(AirBlock::new(insts, air_succs));
        selected_blocks.push(SelectedAirBlock {
            air_index: lb.lower_id.0,
            b3_block: lb.b3_id,
            ops,
            b3_values,
        });
    }

    let code = AirCode::new(air_blocks);
    let liveness =
        air::analyze(&code, AirOptions::default()).map_err(|_| ValueError::Validation {
            block: None,
            value: None,
            detail: "selected Air code failed air::analyze verification",
        })?;

    Ok(AirSelection {
        proc_id: proc.id(),
        cfg_epoch: proc.cfg_epoch(),
        code,
        liveness,
        blocks: selected_blocks,
        b3_to_air_block,
        b3_to_tmp,
        phi_to_shadow_tmp,
        precolored_gprs,
        tmp_widths,
    })
}

/// Bounded pure reference evaluator over [`AirSelection`] for differential
/// cross-checking against [`super::eval::eval_procedure`].
pub fn eval_air_selection(
    sel: &AirSelection,
    args: &[i64],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    if sel.blocks.is_empty() {
        return Ok(EvalOutcome {
            termination: EvalTermination::Returned(None),
            patchpoints: Vec::new(),
            fences: Vec::new(),
            final_memory: Vec::new(),
            steps: 0,
        });
    }

    let mut regs: HashMap<Tmp, u64> = HashMap::new();
    for (i, &arg_val) in args.iter().enumerate() {
        if i < usize::from(GPR_COUNT) {
            regs.insert(Tmp::gp(i as u32), arg_val as u64);
        }
    }
    for &pre_tmp in sel.precolored_gprs.keys() {
        regs.entry(pre_tmp).or_insert(0);
    }

    let mut cur_block: u32 = 0;
    let mut steps = 0usize;

    loop {
        let block = &sel.blocks[cur_block as usize];
        for (&op, &b3_val) in block.ops.iter().zip(&block.b3_values) {
            if steps >= step_budget {
                return Ok(EvalOutcome {
                    termination: EvalTermination::StepBudgetExceeded { steps },
                    patchpoints: Vec::new(),
                    fences: Vec::new(),
                    final_memory: Vec::new(),
                    steps,
                });
            }
            steps += 1;

            let read = |t: Tmp, regs: &HashMap<Tmp, u64>| -> Result<u64, ValueError> {
                regs.get(&t).copied().ok_or(ValueError::Validation {
                    block: Some(block.b3_block),
                    value: Some(b3_val),
                    detail: "Air evaluator read uninitialized Tmp",
                })
            };

            match op {
                AirOp::Nop => {}
                AirOp::MoveImm32 { dst, value } => {
                    regs.insert(dst, u64::from(value as u32));
                }
                AirOp::MoveImm64 { dst, value } => {
                    regs.insert(dst, value as u64);
                }
                AirOp::CopyReg { src, dst } => {
                    let v = read(src, &regs)?;
                    regs.insert(dst, v);
                }
                AirOp::LoadFramePointer { dst } => {
                    regs.insert(dst, SYMBOLIC_FRAME_POINTER as u64);
                }
                AirOp::Move { width, src, dst }
                | AirOp::PhiRead {
                    width,
                    shadow: src,
                    dst,
                }
                | AirOp::UpsilonMove {
                    width,
                    src,
                    shadow: dst,
                } => {
                    let v = read(src, &regs)?;
                    let masked = match width {
                        AirIntWidth::W32 => u64::from(v as u32),
                        AirIntWidth::W64 => v,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::Depend { phantom, dst, .. } => {
                    let _ = read(phantom, &regs)?;
                    regs.insert(dst, 0);
                }
                AirOp::Unary {
                    op,
                    dst_width,
                    src,
                    dst,
                    ..
                } => {
                    let a = read(src, &regs)?;
                    let res: u64 = match (op, dst_width) {
                        (Opcode::Neg, AirIntWidth::W32) => {
                            u64::from((a as i32).wrapping_neg() as u32)
                        }
                        (Opcode::Neg, AirIntWidth::W64) => (a as i64).wrapping_neg() as u64,
                        (Opcode::Clz, AirIntWidth::W32) => {
                            u64::from(count_leading_zeros_i32(a as i32) as u32)
                        }
                        (Opcode::Clz, AirIntWidth::W64) => count_leading_zeros_i64(a as i64) as u64,
                        (Opcode::Ctz, AirIntWidth::W32) => {
                            u64::from(count_trailing_zeros_i32(a as i32) as u32)
                        }
                        (Opcode::Ctz, AirIntWidth::W64) => {
                            count_trailing_zeros_i64(a as i64) as u64
                        }
                        (Opcode::Popcount, AirIntWidth::W32) => {
                            u64::from(popcount_i32(a as i32) as u32)
                        }
                        (Opcode::Popcount, AirIntWidth::W64) => popcount_i64(a as i64) as u64,
                        (Opcode::SExt8, AirIntWidth::W32) => u64::from((a as i8 as i32) as u32),
                        (Opcode::SExt16, AirIntWidth::W32) => u64::from((a as i16 as i32) as u32),
                        (Opcode::SExt8To64, AirIntWidth::W64) => (a as i8 as i64) as u64,
                        (Opcode::SExt16To64, AirIntWidth::W64) => (a as i16 as i64) as u64,
                        (Opcode::SExt32, AirIntWidth::W64) => i64::from(a as i32) as u64,
                        (Opcode::ZExt32, AirIntWidth::W64) => u64::from(a as u32),
                        (Opcode::Trunc, AirIntWidth::W32) => u64::from(a as u32),
                        _ => {
                            return Err(ValueError::UnsupportedOpcode {
                                opcode: op,
                                detail: "unsupported unary op in Air evaluator",
                            });
                        }
                    };
                    regs.insert(dst, res);
                }
                AirOp::Binary {
                    op,
                    chill,
                    width,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read(rhs, &regs)?;
                    let res: u64 = match width {
                        AirIntWidth::W32 => {
                            let a = lv as i32;
                            let b = rv as i32;
                            let r: i32 = match op {
                                Opcode::Add => a.wrapping_add(b),
                                Opcode::Sub => a.wrapping_sub(b),
                                Opcode::Mul => a.wrapping_mul(b),
                                Opcode::MulHigh => ((i64::from(a) * i64::from(b)) >> 32) as i32,
                                Opcode::UMulHigh => {
                                    ((u64::from(a as u32) * u64::from(b as u32)) >> 32) as i32
                                }
                                Opcode::Div => {
                                    if chill {
                                        chill_div(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else if a == i32::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else {
                                        a / b
                                    }
                                }
                                Opcode::Mod => {
                                    if chill {
                                        chill_mod(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else if a == i32::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else {
                                        a % b
                                    }
                                }
                                Opcode::UDiv => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    }
                                    ((a as u32) / (b as u32)) as i32
                                }
                                Opcode::UMod => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    }
                                    ((a as u32) % (b as u32)) as i32
                                }
                                Opcode::BitAnd => a & b,
                                Opcode::BitOr => a | b,
                                Opcode::BitXor => a ^ b,
                                Opcode::Shl => a.wrapping_shl((b as u32) & 31),
                                Opcode::SShr => a.wrapping_shr((b as u32) & 31),
                                Opcode::ZShr => (a as u32).wrapping_shr((b as u32) & 31) as i32,
                                Opcode::RotL => rotate_left(a, b),
                                Opcode::RotR => rotate_right(a, b),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported binary op in Air evaluator",
                                    });
                                }
                            };
                            u64::from(r as u32)
                        }
                        AirIntWidth::W64 => {
                            let a = lv as i64;
                            let b = rv as i64;
                            let r: i64 = match op {
                                Opcode::Add => a.wrapping_add(b),
                                Opcode::Sub => a.wrapping_sub(b),
                                Opcode::Mul => a.wrapping_mul(b),
                                Opcode::MulHigh => ((i128::from(a) * i128::from(b)) >> 64) as i64,
                                Opcode::UMulHigh => {
                                    ((u128::from(a as u64) * u128::from(b as u64)) >> 64) as i64
                                }
                                Opcode::Div => {
                                    if chill {
                                        chill_div(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else if a == i64::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else {
                                        a / b
                                    }
                                }
                                Opcode::Mod => {
                                    if chill {
                                        chill_mod(a, b)
                                    } else if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else if a == i64::MIN && b == -1 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivOverflow,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    } else {
                                        a % b
                                    }
                                }
                                Opcode::UDiv => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    }
                                    ((a as u64) / (b as u64)) as i64
                                }
                                Opcode::UMod => {
                                    if b == 0 {
                                        return Ok(EvalOutcome {
                                            termination: EvalTermination::Trapped {
                                                value: b3_val,
                                                kind: TrapKind::IntDivByZero,
                                            },
                                            patchpoints: Vec::new(),
                                            fences: Vec::new(),
                                            final_memory: Vec::new(),
                                            steps,
                                        });
                                    }
                                    ((a as u64) % (b as u64)) as i64
                                }
                                Opcode::BitAnd => a & b,
                                Opcode::BitOr => a | b,
                                Opcode::BitXor => a ^ b,
                                Opcode::Shl => a.wrapping_shl((rv as u32) & 63),
                                Opcode::SShr => a.wrapping_shr((rv as u32) & 63),
                                Opcode::ZShr => (a as u64).wrapping_shr((rv as u32) & 63) as i64,
                                Opcode::RotL => rotate_left(a, rv as i32),
                                Opcode::RotR => rotate_right(a, rv as i32),
                                _ => {
                                    return Err(ValueError::UnsupportedOpcode {
                                        opcode: op,
                                        detail: "unsupported binary op in Air evaluator",
                                    });
                                }
                            };
                            r as u64
                        }
                    };
                    regs.insert(dst, res);
                }
                AirOp::Compare {
                    op,
                    operand_width,
                    lhs,
                    rhs,
                    dst,
                } => {
                    let lv = read(lhs, &regs)?;
                    let rv = read(rhs, &regs)?;
                    let flag = match operand_width {
                        AirIntWidth::W32 => {
                            let (a, b) = (lv as i32, rv as i32);
                            let (ua, ub) = (lv as u32, rv as u32);
                            match op {
                                Opcode::Equal => a == b,
                                Opcode::NotEqual => a != b,
                                Opcode::LessThan => a < b,
                                Opcode::GreaterThan => a > b,
                                Opcode::LessEqual => a <= b,
                                Opcode::GreaterEqual => a >= b,
                                Opcode::Above => ua > ub,
                                Opcode::Below => ua < ub,
                                Opcode::AboveEqual => ua >= ub,
                                Opcode::BelowEqual => ua <= ub,
                                _ => false,
                            }
                        }
                        AirIntWidth::W64 => {
                            let (a, b) = (lv as i64, rv as i64);
                            let (ua, ub) = (lv, rv);
                            match op {
                                Opcode::Equal => a == b,
                                Opcode::NotEqual => a != b,
                                Opcode::LessThan => a < b,
                                Opcode::GreaterThan => a > b,
                                Opcode::LessEqual => a <= b,
                                Opcode::GreaterEqual => a >= b,
                                Opcode::Above => ua > ub,
                                Opcode::Below => ua < ub,
                                Opcode::AboveEqual => ua >= ub,
                                Opcode::BelowEqual => ua <= ub,
                                _ => false,
                            }
                        }
                    };
                    regs.insert(dst, u64::from(u32::from(flag)));
                }
                AirOp::Select {
                    width,
                    cond,
                    if_true,
                    if_false,
                    dst,
                } => {
                    let c = (read(cond, &regs)? as u32) != 0;
                    let chosen = if c {
                        read(if_true, &regs)?
                    } else {
                        read(if_false, &regs)?
                    };
                    let masked = match width {
                        AirIntWidth::W32 => u64::from(chosen as u32),
                        AirIntWidth::W64 => chosen,
                    };
                    regs.insert(dst, masked);
                }
                AirOp::Jump { target } => {
                    cur_block = target;
                    break;
                }
                AirOp::Branch {
                    cond,
                    cond_width,
                    taken,
                    not_taken,
                } => {
                    let v = read(cond, &regs)?;
                    let is_true = match cond_width {
                        AirIntWidth::W32 => (v as u32) != 0,
                        AirIntWidth::W64 => v != 0,
                    };
                    cur_block = if is_true { taken } else { not_taken };
                    break;
                }
                AirOp::Return { value } => {
                    let ret = match value {
                        Some((t, AirIntWidth::W32)) => Some(EvalValue::I32(read(t, &regs)? as i32)),
                        Some((t, AirIntWidth::W64)) => Some(EvalValue::I64(read(t, &regs)? as i64)),
                        None => None,
                    };
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Returned(ret),
                        patchpoints: Vec::new(),
                        fences: Vec::new(),
                        final_memory: Vec::new(),
                        steps,
                    });
                }
                AirOp::Oops => {
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Oops {
                            block: block.b3_block,
                        },
                        patchpoints: Vec::new(),
                        fences: Vec::new(),
                        final_memory: Vec::new(),
                        steps,
                    });
                }
            }
        }
    }
}
