// SPDX-License-Identifier: BSD-3-Clause
//! Select a bounded multi-block SSA function into allocated Air.
//!
//! The B3 port in this tree is straight-line, so this module supplies the
//! multi-block shape the Air backend needs: blocks with phi nodes, jump,
//! conditional-branch and return terminators, and an optional argument
//! list. Phi transfers become parallel edge moves. A critical edge whose
//! predecessor has more than one successor is split into a one-successor
//! block, so every edge with moves reaches the existing edge lowering.
//!
//! The result is a [`Selected`] procedure plus precolored argument and
//! return registers, ready for the normal allocation, lowering and link
//! passes. No code is executed and no executable memory is created.

use super::lower::{AirBlock, AirInst, JumpTable, Op, Procedure};
use super::select::Selected;
use crate::air::{Bank, Tmp};

/// One SSA phi node in a block header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsaPhi {
    pub dst: Tmp,
    /// `(predecessor block, value)` pairs.
    pub incoming: Vec<(u32, Tmp)>,
    pub width: u32,
}

impl SsaPhi {
    #[must_use]
    pub fn new(dst: Tmp, width: u32, incoming: Vec<(u32, Tmp)>) -> Self {
        Self {
            dst,
            incoming,
            width,
        }
    }
}

/// One terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsaTerm {
    Jump(u32),
    Branch {
        left: Tmp,
        right: Tmp,
        condition: super::encoding::Condition,
        then_block: u32,
        else_block: u32,
    },
    /// An integer switch. `dense` adds signed range guards before the
    /// equality chain; both forms keep an explicit default edge.
    Switch {
        value: Tmp,
        cases: Vec<(i64, u32)>,
        default: u32,
        dense: bool,
    },
    Ret(Option<Tmp>),
}

/// One SSA block: phis, non-control operations and a terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsaBlock {
    pub phis: Vec<SsaPhi>,
    pub ops: Vec<Op>,
    pub term: SsaTerm,
}

impl SsaBlock {
    #[must_use]
    pub fn new(phis: Vec<SsaPhi>, ops: Vec<Op>, term: SsaTerm) -> Self {
        Self { phis, ops, term }
    }
}

/// A bounded SSA function. Block zero is the entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsaFunction {
    pub args: Vec<Tmp>,
    pub blocks: Vec<SsaBlock>,
}

impl SsaFunction {
    #[must_use]
    pub fn new(args: Vec<Tmp>, blocks: Vec<SsaBlock>) -> Self {
        Self { args, blocks }
    }
}

/// Why an SSA function is outside the selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsaError {
    Empty,
    Block(u32),
    /// A phi has no incoming value for a predecessor.
    MissingIncoming {
        block: u32,
        pred: u32,
    },
    /// A phi names the same predecessor twice.
    DuplicateIncoming {
        block: u32,
        pred: u32,
    },
    /// A block has more than the two successors the selector supports.
    TooManySuccessors(u32),
    /// An argument register cannot be named by the allocator.
    Argument(u32),
    /// An edge move crosses the two banks.
    MoveBank,
    /// An edge move width is not supported.
    MoveWidth(u32),
    /// More than 256 parallel-move scratch slots are needed.
    ScratchSlots,
    /// A switch names the same case value twice.
    DuplicateCase(i64),
    /// A switch exceeds the bounded case count.
    TooManyCases(usize),
}

impl std::fmt::Display for SsaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "the SSA function has no blocks"),
            Self::Block(block) => write!(f, "SSA block {block} does not exist"),
            Self::MissingIncoming { block, pred } => {
                write!(f, "phi in block {block} has no incoming from block {pred}")
            }
            Self::DuplicateIncoming { block, pred } => {
                write!(f, "phi in block {block} names block {pred} twice")
            }
            Self::TooManySuccessors(block) => {
                write!(f, "SSA block {block} has more than two successors")
            }
            Self::Argument(register) => {
                write!(f, "SSA argument register {register} is not allocatable")
            }
            Self::MoveBank => write!(f, "an SSA edge move crosses banks"),
            Self::MoveWidth(width) => write!(f, "SSA edge move width {width} is not supported"),
            Self::ScratchSlots => write!(f, "SSA edge moves need more than 256 scratch slots"),
            Self::DuplicateCase(value) => write!(f, "SSA switch repeats case {value}"),
            Self::TooManyCases(count) => write!(f, "SSA switch has {count} cases, over the bound"),
        }
    }
}

impl std::error::Error for SsaError {}

const MAX_SWITCH_CASES: usize = 64;
const MAX_JUMP_TABLE: i64 = 16;

fn successors(term: &SsaTerm) -> Vec<u32> {
    match term {
        SsaTerm::Jump(target) => vec![*target],
        SsaTerm::Branch {
            then_block,
            else_block,
            ..
        } => vec![*then_block, *else_block],
        SsaTerm::Switch { cases, default, .. } => cases
            .iter()
            .map(|(_, target)| *target)
            .chain(std::iter::once(*default))
            .collect(),
        SsaTerm::Ret(_) => Vec::new(),
    }
}

fn incoming(phi: &SsaPhi, pred: u32, block: u32) -> Result<Tmp, SsaError> {
    let mut found = None;
    for &(source, value) in &phi.incoming {
        if source == pred {
            if found.is_some() {
                return Err(SsaError::DuplicateIncoming { block, pred });
            }
            found = Some(value);
        }
    }
    found.ok_or(SsaError::MissingIncoming { block, pred })
}

fn edge_moves(
    function: &SsaFunction,
    pred: usize,
    succ: u32,
) -> Result<Vec<super::edge::EdgeMove>, SsaError> {
    let block = function
        .blocks
        .get(succ as usize)
        .ok_or(SsaError::Block(succ))?;
    let mut moves = Vec::with_capacity(block.phis.len());
    for phi in &block.phis {
        let value = incoming(phi, pred as u32, succ)?;
        moves.push(super::edge::EdgeMove::new(value, phi.dst, phi.width));
    }
    Ok(moves)
}

fn move_op(src: Tmp, dst: Tmp, width: u32) -> Result<Op, SsaError> {
    match (src.bank, dst.bank) {
        (Bank::Gp, Bank::Gp) => Ok(Op::Move {
            dst,
            source: src,
            width,
        }),
        (Bank::Fp, Bank::Fp) if width == 8 => Ok(Op::FMove { dst, source: src }),
        (Bank::Fp, Bank::Fp) if width == 4 => Ok(Op::FMove32 { dst, source: src }),
        (Bank::Fp, Bank::Fp) => Err(SsaError::MoveWidth(width)),
        _ => Err(SsaError::MoveBank),
    }
}

fn sequential_moves(moves: &[super::edge::EdgeMove], next: &mut u32) -> Result<Vec<Op>, SsaError> {
    let mut ops = Vec::new();
    for bank in [Bank::Gp, Bank::Fp] {
        let mut remaining: Vec<super::edge::EdgeMove> = moves
            .iter()
            .copied()
            .filter(|edge| edge.src.bank == bank && edge.dst.bank == bank && edge.src != edge.dst)
            .collect();
        let mut saved: Vec<(u8, Tmp, u32)> = Vec::new();
        let mut guard = 0usize;
        while !remaining.is_empty() {
            guard += 1;
            if guard > moves.len().saturating_mul(4).saturating_add(8) {
                return Err(SsaError::MoveBank);
            }
            let safe = (0..remaining.len()).find(|&index| {
                !remaining
                    .iter()
                    .enumerate()
                    .any(|(other, edge)| other != index && edge.src == remaining[index].dst)
            });
            if let Some(index) = safe {
                let edge = remaining.remove(index);
                ops.push(move_op(edge.src, edge.dst, edge.width)?);
                continue;
            }
            // Break a cycle by parking the chosen source in a reserved stack
            // slot. The chosen destination is restored after the remaining
            // chain has consumed the old value.
            let chosen = remaining.remove(0);
            let slot = *next;
            if slot > u8::MAX as u32 {
                return Err(SsaError::ScratchSlots);
            }
            *next += 1;
            ops.push(Op::ScratchStore {
                slot: slot as u8,
                value: chosen.src,
                width: chosen.width,
            });
            saved.push((slot as u8, chosen.dst, chosen.width));
        }
        for (slot, dst, width) in saved {
            ops.push(Op::ScratchLoad { slot, dst, width });
        }
    }
    Ok(ops)
}

struct SwitchPlan {
    block: usize,
    value: Tmp,
    cases: Vec<(i64, u32)>,
    default: u32,
    dense: bool,
}

fn switch_compare(value: Tmp, case: i64, constants: &mut u32) -> Vec<Op> {
    if (0..=4095).contains(&case) {
        vec![Op::CmpImm {
            left: value,
            value: case,
            width: 8,
        }]
    } else {
        let constant = Tmp::gp(2000 + *constants);
        *constants += 1;
        vec![
            Op::MoveImm {
                dst: constant,
                value: case,
                width: 8,
            },
            Op::Cmp {
                left: value,
                right: constant,
                width: 8,
            },
        ]
    }
}

fn build_dense_table(
    blocks: &mut Vec<AirBlock>,
    function: &SsaFunction,
    plan: &SwitchPlan,
    cases: &[(i64, u32)],
    min: i64,
    max: i64,
    tables: &mut Vec<JumpTable>,
) -> Result<(), SsaError> {
    let default_moves = edge_moves(function, plan.block, plan.default)?;
    let mut split = std::collections::BTreeMap::new();
    let mut entries = Vec::with_capacity((max - min + 1) as usize);
    for value in min..=max {
        let target = cases
            .iter()
            .find(|(case, _)| *case == value)
            .map_or(plan.default, |(_, target)| *target);
        let entry = if let Some(&entry) = split.get(&target) {
            entry
        } else {
            let moves = edge_moves(function, plan.block, target)?;
            let entry = if moves.is_empty() {
                target
            } else {
                let mut block = AirBlock::new([Op::Branch { target }], [target]);
                block.edge_moves[0] = moves;
                let index = blocks.len() as u32;
                blocks.push(block);
                index
            };
            split.insert(target, entry);
            entry
        };
        entries.push(entry);
    }
    let table_index = tables.len() as u32;
    let mut dispatch_targets = entries.clone();
    dispatch_targets.sort_unstable();
    dispatch_targets.dedup();
    tables.push(JumpTable { entries });
    let base_index = 3000 + table_index * 10;
    let index = Tmp::gp(base_index);
    let base = Tmp::gp(base_index + 1);
    let min_temp = Tmp::gp(base_index + 2);
    let slot = Tmp::gp(base_index + 3);
    let dispatch_ops = vec![
        Op::MoveImm {
            dst: min_temp,
            value: min,
            width: 8,
        },
        Op::Sub {
            dst: index,
            left: plan.value,
            right: min_temp,
            width: 8,
        },
        Op::Lsl {
            dst: index,
            source: index,
            shift: 3,
            width: 8,
        },
        Op::AdrTable {
            dst: base,
            table: table_index,
        },
        Op::Add {
            dst: slot,
            left: base,
            right: index,
            width: 8,
        },
        Op::Load {
            dst: slot,
            base: slot,
            offset: 0,
            width: 8,
        },
        Op::Add {
            dst: slot,
            left: slot,
            right: base,
            width: 8,
        },
        Op::Br { source: slot },
    ];
    let dispatch = AirBlock::new(dispatch_ops, dispatch_targets);
    let dispatch_index = blocks.len() as u32;
    blocks.push(dispatch);
    let mut constants = 0u32;
    let mut upper_ops = switch_compare(plan.value, max, &mut constants);
    upper_ops.push(Op::BranchCond {
        condition: super::encoding::Condition::Gt,
        target: plan.default,
    });
    upper_ops.push(Op::Branch {
        target: dispatch_index,
    });
    let mut upper = AirBlock::new(upper_ops, [plan.default, dispatch_index]);
    upper.edge_moves = vec![default_moves.clone(), Vec::new()];
    let upper_index = blocks.len() as u32;
    blocks.push(upper);
    let mut lower_ops = switch_compare(plan.value, min, &mut constants);
    lower_ops.push(Op::BranchCond {
        condition: super::encoding::Condition::Lt,
        target: plan.default,
    });
    lower_ops.push(Op::Branch {
        target: upper_index,
    });
    let mut lower = AirBlock::new(lower_ops, [plan.default, upper_index]);
    lower.edge_moves = vec![default_moves, Vec::new()];
    let lower_index = blocks.len() as u32;
    blocks.push(lower);
    let block = &mut blocks[plan.block];
    block.successors = vec![lower_index];
    block.edge_moves = vec![Vec::new()];
    for inst in block.insts.iter_mut().rev() {
        if let Op::Branch { target } = &mut inst.op {
            *target = lower_index;
            break;
        }
    }
    Ok(())
}

fn build_switch_chain(
    blocks: &mut Vec<AirBlock>,
    function: &SsaFunction,
    plan: &SwitchPlan,
    tables: &mut Vec<JumpTable>,
) -> Result<(), SsaError> {
    let pred = plan.block as u32;
    let mut constants = 0u32;
    let default_moves = edge_moves(function, plan.block, plan.default)?;
    let mut cases = plan.cases.clone();
    cases.sort_by_key(|(value, _)| *value);
    if plan.dense && !cases.is_empty() {
        let min = cases.first().unwrap().0;
        let max = cases.last().unwrap().0;
        if max - min < MAX_JUMP_TABLE {
            return build_dense_table(blocks, function, plan, &cases, min, max, tables);
        }
    }
    let mut next = plan.default;
    let mut next_moves = default_moves.clone();
    let mut tail_case = None;
    for &(case, target) in cases.iter().rev() {
        let case_moves = edge_moves(function, pred as usize, target)?;
        let mut ops = switch_compare(plan.value, case, &mut constants);
        ops.push(Op::BranchCond {
            condition: super::encoding::Condition::Eq,
            target,
        });
        ops.push(Op::Branch { target: next });
        let mut block = AirBlock::new(ops, [target, next]);
        block.edge_moves = vec![case_moves, next_moves.clone()];
        let index = blocks.len() as u32;
        blocks.push(block);
        next = index;
        next_moves = Vec::new();
        if tail_case.is_none() {
            tail_case = Some(index);
        }
    }
    if plan.dense && !cases.is_empty() {
        let min = cases.first().unwrap().0;
        let max = cases.last().unwrap().0;
        let mut ops = switch_compare(plan.value, max, &mut constants);
        ops.push(Op::BranchCond {
            condition: super::encoding::Condition::Gt,
            target: plan.default,
        });
        ops.push(Op::Branch { target: next });
        let mut upper = AirBlock::new(ops, [plan.default, next]);
        upper.edge_moves = vec![default_moves.clone(), Vec::new()];
        let upper_index = blocks.len() as u32;
        blocks.push(upper);
        let mut ops = switch_compare(plan.value, min, &mut constants);
        ops.push(Op::BranchCond {
            condition: super::encoding::Condition::Lt,
            target: plan.default,
        });
        ops.push(Op::Branch {
            target: upper_index,
        });
        let mut lower = AirBlock::new(ops, [plan.default, upper_index]);
        lower.edge_moves = vec![default_moves.clone(), Vec::new()];
        let lower_index = blocks.len() as u32;
        blocks.push(lower);
        if let Some(tail) = tail_case {
            let block = &mut blocks[tail as usize];
            block.successors[1] = upper_index;
            block.edge_moves[1].clear();
            for inst in block.insts.iter_mut().rev() {
                if let Op::Branch { target } = &mut inst.op {
                    *target = upper_index;
                    break;
                }
            }
        }
        next = lower_index;
    }
    let block = &mut blocks[plan.block];
    block.successors = vec![next];
    block.edge_moves = vec![if cases.is_empty() {
        default_moves
    } else {
        Vec::new()
    }];
    for inst in block.insts.iter_mut().rev() {
        if let Op::Branch { target } = &mut inst.op {
            *target = next;
            break;
        }
    }
    Ok(())
}

/// Select a multi-block SSA function.
pub fn select_ssa(function: &SsaFunction) -> Result<Selected, SsaError> {
    if function.blocks.is_empty() {
        return Err(SsaError::Empty);
    }
    for (index, block) in function.blocks.iter().enumerate() {
        if let SsaTerm::Switch { cases, default, .. } = &block.term {
            if cases.len() > MAX_SWITCH_CASES {
                return Err(SsaError::TooManyCases(cases.len()));
            }
            let mut seen = Vec::new();
            for &(value, target) in cases {
                if seen.contains(&value) {
                    return Err(SsaError::DuplicateCase(value));
                }
                seen.push(value);
                if target as usize >= function.blocks.len() {
                    return Err(SsaError::Block(target));
                }
            }
            if *default as usize >= function.blocks.len() {
                return Err(SsaError::Block(*default));
            }
        } else {
            let succ = successors(&block.term);
            if succ.len() > 2 {
                return Err(SsaError::TooManySuccessors(index as u32));
            }
            for target in succ {
                if target as usize >= function.blocks.len() {
                    return Err(SsaError::Block(target));
                }
            }
        }
    }

    let mut precolored = std::collections::BTreeMap::new();
    for &arg in &function.args {
        let register = arg.index;
        let allowed = match arg.bank {
            Bank::Gp => super::registers::is_allocatable_gpr(register),
            Bank::Fp => super::registers::is_allocatable_fp(register),
        };
        if !allowed {
            return Err(SsaError::Argument(register));
        }
        precolored.insert(arg, register);
    }

    let mut ret_gp = None;
    let mut ret_fp = None;
    let mut blocks = Vec::with_capacity(function.blocks.len());
    let mut switch_plans = Vec::new();
    let mut tables = Vec::new();
    for (index, source) in function.blocks.iter().enumerate() {
        let mut insts: Vec<AirInst> = source.ops.iter().copied().map(AirInst::new).collect();
        let term = source.term.clone();
        let (successors, edges) = if let SsaTerm::Switch {
            value,
            cases,
            default,
            dense,
        } = &term
        {
            switch_plans.push(SwitchPlan {
                block: index,
                value: *value,
                cases: cases.clone(),
                default: *default,
                dense: *dense,
            });
            (vec![0], vec![Vec::new()])
        } else {
            let succ = successors(&term);
            let mut edges = Vec::new();
            for target in &succ {
                edges.push(edge_moves(function, index, *target)?);
            }
            (succ, edges)
        };
        match &term {
            SsaTerm::Jump(target) => insts.push(AirInst::new(Op::Branch { target: *target })),
            SsaTerm::Branch {
                left,
                right,
                condition,
                then_block,
                else_block,
            } => {
                insts.push(AirInst::new(Op::Cmp {
                    left: *left,
                    right: *right,
                    width: 8,
                }));
                insts.push(AirInst::new(Op::BranchCond {
                    condition: *condition,
                    target: *then_block,
                }));
                insts.push(AirInst::new(Op::Branch {
                    target: *else_block,
                }));
            }
            SsaTerm::Switch { .. } => insts.push(AirInst::new(Op::Branch { target: 0 })),
            SsaTerm::Ret(value) => {
                if let Some(value) = *value {
                    let (dst, width) = match value.bank {
                        Bank::Gp => {
                            let dst = *ret_gp.get_or_insert_with(|| Tmp::gp(30));
                            precolored.insert(dst, 0);
                            (dst, 8)
                        }
                        Bank::Fp => {
                            let dst = *ret_fp.get_or_insert_with(|| Tmp::fp(30));
                            precolored.insert(dst, 0);
                            (dst, 8)
                        }
                    };
                    insts.push(AirInst::new(if value.bank == Bank::Gp {
                        Op::Move {
                            dst,
                            source: value,
                            width,
                        }
                    } else {
                        Op::FMove { dst, source: value }
                    }));
                }
                insts.push(AirInst::new(Op::Ret));
            }
        }
        let mut block = AirBlock::new(insts.into_iter().map(|inst| inst.op), successors);
        block.edge_moves = edges;
        blocks.push(block);
    }
    for plan in switch_plans {
        build_switch_chain(&mut blocks, function, &plan, &mut tables)?;
    }

    // Split every edge that carries phi moves out of a multi-successor block.
    let original = blocks.len();
    for index in 0..original {
        let successors = blocks[index].successors.clone();
        if successors.len() <= 1 {
            continue;
        }
        for (edge, &succ) in successors.iter().enumerate() {
            let moves = blocks[index].edge_moves[edge].clone();
            if moves.is_empty() {
                continue;
            }
            let split_index = blocks.len() as u32;
            let mut split = AirBlock::new([Op::Branch { target: succ }], [succ]);
            split.edge_moves[0] = moves;
            blocks.push(split);
            blocks[index].successors[edge] = split_index;
            blocks[index].edge_moves[edge].clear();
            match edge {
                0 => {
                    for inst in &mut blocks[index].insts {
                        if let Op::BranchCond { target, .. } = &mut inst.op {
                            *target = split_index;
                            break;
                        }
                    }
                }
                1 => {
                    for inst in blocks[index].insts.iter_mut().rev() {
                        if let Op::Branch { target } = &mut inst.op {
                            *target = split_index;
                            break;
                        }
                    }
                }
                _ => return Err(SsaError::TooManySuccessors(index as u32)),
            }
        }
    }

    let mut next_scratch = 0u32;
    for block in &mut blocks {
        if block.successors.len() != 1 || block.edge_moves.is_empty() {
            continue;
        }
        let moves = block.edge_moves[0].clone();
        if moves.is_empty() {
            continue;
        }
        let ops = sequential_moves(&moves, &mut next_scratch)?;
        let term = block.insts.len().saturating_sub(1);
        for (offset, op) in ops.into_iter().enumerate() {
            block.insts.insert(term + offset, AirInst::new(op));
        }
        block.edge_moves[0].clear();
    }

    let mut procedure = Procedure::new(blocks);
    procedure.tables = tables;
    Ok(Selected {
        procedure,
        precolored,
    })
}
