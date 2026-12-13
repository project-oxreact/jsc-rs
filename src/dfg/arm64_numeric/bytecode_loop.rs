// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp,DFGSSAConversionPhase.cpp,
//     DFGSSACalculator.h,DFGOSRExit.cpp}
//   Source/JavaScriptCore/bytecode/BytecodeList.rb
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Lower a real bytecode loop through the DFG CFG and SSA phi plan into the
//! owned numeric CFG. This is a bounded Int32 loop subset: `op_mov`,
//! `op_add`/`op_inc`, relational compares feeding `op_jfalse`/`op_jtrue`,
//! `op_jmp`, `op_loop_hint` and `op_ret`. The loop control edges and phi
//! placements come from the existing CFG/SSA planner, not a synthetic shape.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use crate::baseline::VirtualRegister;
use crate::bytecode::{Value, instructions};
use crate::compiler::BlockView;
use crate::dfg::cfg::{Cfg, CfgError, build_cfg};
use crate::dfg::phis::{PhiWithInputs, PlanPhisError, plan_block_phi_inputs};
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

use super::Condition;
use super::adapter::NumericKind;
use super::exit::{Block, Op, Phi, PhiInput, Program, Terminator, ValueId};

/// One lowered real-bytecode loop.
#[derive(Clone, Debug)]
pub struct LoweredBytecodeLoop {
    pub program: Program,
    pub cfg: Cfg,
    /// Real CFG block -> numeric block, `None` for unreachable blocks.
    pub block_map: Vec<Option<u32>>,
    /// Phi result per `(numeric block, bytecode local)`.
    pub phi_values: BTreeMap<(u32, u32), ValueId>,
    /// Argument index -> input value.
    pub argument_values: BTreeMap<u32, ValueId>,
}

#[derive(Debug)]
pub enum BytecodeLoopError {
    Cfg(CfgError),
    Phis(PlanPhisError),
    Decode {
        offset: usize,
        error: crate::bytecode::DecodeError,
    },
    Unsupported {
        offset: usize,
        opcode: &'static str,
    },
    Schema {
        offset: usize,
        opcode: &'static str,
    },
    UndefinedLocal {
        offset: usize,
        local: u32,
    },
    NonScalarConstant {
        offset: usize,
    },
    MergeMismatch {
        block: usize,
        local: u32,
    },
    MissingPhiInput {
        block: usize,
        value: ValueId,
        from: usize,
    },
    MissingTerminator {
        block: usize,
    },
    NoReachableBlocks,
    Validation(super::exit::ProgramError),
}

impl fmt::Display for BytecodeLoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cfg(error) => write!(f, "cfg: {error}"),
            Self::Phis(error) => write!(f, "phis: {error}"),
            Self::Decode { offset, error } => write!(f, "decode at {offset}: {error:?}"),
            Self::Unsupported { offset, opcode } => {
                write!(f, "unsupported {opcode} at {offset}")
            }
            Self::Schema { offset, opcode } => write!(f, "bad {opcode} schema at {offset}"),
            Self::UndefinedLocal { offset, local } => {
                write!(f, "local {local} is undefined at {offset}")
            }
            Self::NonScalarConstant { offset } => {
                write!(f, "non-scalar constant at {offset}")
            }
            Self::MergeMismatch { block, local } => {
                write!(f, "local {local} merges inconsistently at block {block}")
            }
            Self::MissingPhiInput { block, value, from } => {
                write!(f, "phi {value} at block {block} has no input from {from}")
            }
            Self::MissingTerminator { block } => write!(f, "block {block} has no terminator"),
            Self::NoReachableBlocks => write!(f, "no reachable blocks"),
            Self::Validation(error) => write!(f, "program: {error}"),
        }
    }
}

impl std::error::Error for BytecodeLoopError {}

impl From<CfgError> for BytecodeLoopError {
    fn from(error: CfgError) -> Self {
        Self::Cfg(error)
    }
}

impl From<PlanPhisError> for BytecodeLoopError {
    fn from(error: PlanPhisError) -> Self {
        Self::Phis(error)
    }
}

impl From<super::exit::ProgramError> for BytecodeLoopError {
    fn from(error: super::exit::ProgramError) -> Self {
        Self::Validation(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comparison {
    Less,
    LessEq,
    Greater,
    GreaterEq,
}

impl Comparison {
    fn condition(self, jump_if_true: bool) -> Condition {
        match (self, jump_if_true) {
            (Self::Less, true) | (Self::GreaterEq, false) => Condition::Lt,
            (Self::LessEq, true) | (Self::Greater, false) => Condition::Le,
            (Self::Greater, true) | (Self::LessEq, false) => Condition::Gt,
            (Self::GreaterEq, true) | (Self::Less, false) => Condition::Ge,
        }
    }
}

struct ComparisonUse {
    dst: u32,
    lhs: ValueId,
    rhs: ValueId,
    kind: Comparison,
}

struct Builder<'a> {
    block: &'a BlockView<'a>,
    cfg: Cfg,
    phi_inputs: Vec<PhiWithInputs>,
    real_to_new: Vec<Option<u32>>,
    new_to_real: Vec<usize>,
    value_kinds: BTreeMap<ValueId, NumericKind>,
    next_value: ValueId,
    entry_ops: Vec<Op>,
    argument_values: BTreeMap<u32, ValueId>,
    constant_values: BTreeMap<(NumericKind, u64), ValueId>,
    phi_values: BTreeMap<(u32, u32), ValueId>,
    phi_edge_values: BTreeMap<(u32, u32, u32), ValueId>,
    entry_values: Vec<BTreeMap<u32, ValueId>>,
    block_ops: Vec<Vec<Op>>,
    block_terminators: Vec<Option<Terminator>>,
    block_results: Vec<Vec<ValueId>>,
    block_offsets: Vec<u32>,
    result_values: Vec<ValueId>,
    processed: Vec<bool>,
}

impl<'a> Builder<'a> {
    fn new(block: &'a BlockView<'a>) -> Result<Self, BytecodeLoopError> {
        let cfg = build_cfg(block)?;
        let (_, _, _, phi_inputs) = plan_block_phi_inputs(block)?;
        let mut real_to_new = vec![None; cfg.blocks.len()];
        let mut new_to_real = Vec::new();
        for (real, block) in cfg.blocks.iter().enumerate() {
            if block.reachable {
                real_to_new[real] = Some(new_to_real.len() as u32);
                new_to_real.push(real);
            }
        }
        if new_to_real.is_empty() {
            return Err(BytecodeLoopError::NoReachableBlocks);
        }
        let n = new_to_real.len();
        let mut builder = Self {
            block,
            cfg,
            phi_inputs,
            real_to_new,
            new_to_real,
            value_kinds: BTreeMap::new(),
            next_value: 0,
            entry_ops: Vec::new(),
            argument_values: BTreeMap::new(),
            constant_values: BTreeMap::new(),
            phi_values: BTreeMap::new(),
            phi_edge_values: BTreeMap::new(),
            entry_values: vec![BTreeMap::new(); n],
            block_ops: vec![Vec::new(); n],
            block_terminators: vec![None; n],
            block_results: vec![Vec::new(); n],
            block_offsets: vec![0; n],
            result_values: Vec::new(),
            processed: vec![false; n],
        };
        builder.assign_phi_values();
        Ok(builder)
    }

    fn new_value(&mut self, kind: NumericKind) -> ValueId {
        let value = self.next_value;
        self.next_value += 1;
        self.value_kinds.insert(value, kind);
        value
    }

    fn assign_phi_values(&mut self) {
        let placements: Vec<(usize, u32)> = self
            .phi_inputs
            .iter()
            .map(|phi| (phi.placement.block, phi.placement.variable))
            .collect();
        for (real, variable) in placements {
            let Some(new_block) = self.real_to_new[real] else {
                continue;
            };
            let value = self.new_value(NumericKind::Int32);
            self.phi_values.insert((new_block, variable), value);
        }
    }

    fn constant_value(
        &mut self,
        bits: ValueBits,
        offset: usize,
    ) -> Result<ValueId, BytecodeLoopError> {
        let (kind, key) = if let Some(value) = bits.as_i32() {
            (NumericKind::Int32, u64::from(value as u32))
        } else if let Some(value) = bits.as_any_int() {
            (NumericKind::Int52, value as u64)
        } else if let Some(value) = bits.as_number() {
            (NumericKind::Double, value.to_bits())
        } else {
            return Err(BytecodeLoopError::NonScalarConstant { offset });
        };
        if let Some(value) = self.constant_values.get(&(kind, key)) {
            return Ok(*value);
        }
        let value = self.new_value(kind);
        let op = match kind {
            NumericKind::Int32 => Op::Const32 {
                dst: value,
                value: key as u32,
            },
            NumericKind::Int52 => Op::Const64 {
                dst: value,
                value: key,
            },
            NumericKind::Double => Op::ConstDouble {
                dst: value,
                value: f64::from_bits(key),
            },
        };
        self.entry_ops.push(op);
        self.constant_values.insert((kind, key), value);
        Ok(value)
    }

    fn value_for_register(
        &mut self,
        raw: i32,
        current: &BTreeMap<u32, ValueId>,
        offset: usize,
    ) -> Result<ValueId, BytecodeLoopError> {
        let register = VirtualRegister::from_offset(raw).ok_or(BytecodeLoopError::Schema {
            offset,
            opcode: "register",
        })?;
        match register {
            VirtualRegister::Local(local) => current
                .get(&local)
                .copied()
                .ok_or(BytecodeLoopError::UndefinedLocal { offset, local }),
            VirtualRegister::Argument(raw) => {
                let argument = raw.saturating_sub(6);
                if let Some(value) = self.argument_values.get(&argument) {
                    return Ok(*value);
                }
                let value = self.new_value(NumericKind::Int32);
                self.entry_ops.push(Op::Input32 { dst: value });
                self.argument_values.insert(argument, value);
                Ok(value)
            }
            VirtualRegister::Constant(index) => {
                let constant = self.block.constants().get(index as usize).ok_or(
                    BytecodeLoopError::Schema {
                        offset,
                        opcode: "constant",
                    },
                )?;
                let bits = match constant {
                    RuntimeValue::Scalar(bits) => *bits,
                    _ => return Err(BytecodeLoopError::NonScalarConstant { offset }),
                };
                self.constant_value(bits, offset)
            }
        }
    }

    fn process_block(
        &mut self,
        real: usize,
        new_block: u32,
        queue: &mut VecDeque<usize>,
    ) -> Result<(), BytecodeLoopError> {
        let mut current = self.entry_values[new_block as usize].clone();
        for ((block, local), value) in &self.phi_values {
            if *block == new_block {
                current.insert(*local, *value);
            }
        }
        let mut ops = Vec::new();
        let mut comparison: Option<ComparisonUse> = None;
        let mut terminator = None;
        let mut results = Vec::new();
        let bytes = self.cfg.blocks[real].bytes.clone();
        for item in instructions(&self.block.bytecode().bytes) {
            let inst = item.map_err(|error| BytecodeLoopError::Decode {
                offset: bytes.start,
                error,
            })?;
            let offset = inst.offset();
            if offset < bytes.start || offset >= bytes.end {
                continue;
            }
            let name = inst.opcode().name;
            let mut operands = inst.operands();
            let mut operand = |_index: usize| {
                operands
                    .next()
                    .map(|operand| operand.value)
                    .ok_or(BytecodeLoopError::Schema {
                        offset,
                        opcode: name,
                    })
            };
            let mut register = |index: usize| -> Result<i32, BytecodeLoopError> {
                match operand(index)? {
                    Value::Register(raw) => Ok(raw),
                    _ => Err(BytecodeLoopError::Schema {
                        offset,
                        opcode: name,
                    }),
                }
            };
            match name {
                "op_enter" | "op_loop_hint" => {}
                "op_mov" => {
                    let dst = register(0)?;
                    let src = register(1)?;
                    let value = self.value_for_register(src, &current, offset)?;
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    current.insert(local, value);
                }
                "op_add" => {
                    let dst = register(0)?;
                    let lhs = register(1)?;
                    let rhs = register(2)?;
                    let lhs = self.value_for_register(lhs, &current, offset)?;
                    let rhs = self.value_for_register(rhs, &current, offset)?;
                    if self.value_kinds[&lhs] != NumericKind::Int32
                        || self.value_kinds[&rhs] != NumericKind::Int32
                    {
                        return Err(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "non-int32 op_add",
                        });
                    }
                    let value = self.new_value(NumericKind::Int32);
                    ops.push(Op::CheckedAdd32 {
                        dst: value,
                        lhs,
                        rhs,
                    });
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    current.insert(local, value);
                }
                "op_inc" => {
                    let dst = register(0)?;
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    let src = current
                        .get(&local)
                        .copied()
                        .ok_or(BytecodeLoopError::UndefinedLocal { offset, local })?;
                    let one = self.constant_value(ValueBits::from_i32(1), offset)?;
                    let value = self.new_value(NumericKind::Int32);
                    ops.push(Op::CheckedAdd32 {
                        dst: value,
                        lhs: src,
                        rhs: one,
                    });
                    current.insert(local, value);
                }
                "op_mul" => {
                    let dst = register(0)?;
                    let lhs = register(1)?;
                    let rhs = register(2)?;
                    let lhs = self.value_for_register(lhs, &current, offset)?;
                    let rhs = self.value_for_register(rhs, &current, offset)?;
                    if self.value_kinds[&lhs] != NumericKind::Int32
                        || self.value_kinds[&rhs] != NumericKind::Int32
                    {
                        return Err(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "non-int32 op_mul",
                        });
                    }
                    let value = self.new_value(NumericKind::Int32);
                    ops.push(Op::CheckedMul32 {
                        dst: value,
                        lhs,
                        rhs,
                        check_negative_zero: true,
                    });
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    current.insert(local, value);
                }
                "op_to_numeric" => {
                    let dst = register(0)?;
                    let src = register(1)?;
                    let value = self.value_for_register(src, &current, offset)?;
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    current.insert(local, value);
                }
                "op_negate" => {
                    let dst = register(0)?;
                    let src = register(1)?;
                    let src = self.value_for_register(src, &current, offset)?;
                    if self.value_kinds[&src] != NumericKind::Int32 {
                        return Err(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "non-int32 op_negate",
                        });
                    }
                    let value = self.new_value(NumericKind::Int32);
                    ops.push(Op::Neg32 {
                        dst: value,
                        src,
                        check_negative_zero: false,
                    });
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(local) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    current.insert(local, value);
                }
                "op_less" | "op_lesseq" | "op_greater" | "op_greatereq" => {
                    let dst = register(0)?;
                    let lhs = register(1)?;
                    let rhs = register(2)?;
                    let lhs = self.value_for_register(lhs, &current, offset)?;
                    let rhs = self.value_for_register(rhs, &current, offset)?;
                    let kind = match name {
                        "op_less" => Comparison::Less,
                        "op_lesseq" => Comparison::LessEq,
                        "op_greater" => Comparison::Greater,
                        _ => Comparison::GreaterEq,
                    };
                    let dst =
                        VirtualRegister::from_offset(dst).ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let VirtualRegister::Local(dst) = dst else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    comparison = Some(ComparisonUse {
                        dst,
                        lhs,
                        rhs,
                        kind,
                    });
                }
                "op_jfalse" | "op_jtrue" => {
                    let condition_register = register(0)?;
                    let target = match operand(1)? {
                        Value::BranchOffset(offset) => offset,
                        _ => {
                            return Err(BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            });
                        }
                    };
                    let use_site = comparison.take().ok_or(BytecodeLoopError::Unsupported {
                        offset,
                        opcode: "branch without compare",
                    })?;
                    let VirtualRegister::Local(local) = VirtualRegister::from_offset(
                        condition_register,
                    )
                    .ok_or(BytecodeLoopError::Schema {
                        offset,
                        opcode: name,
                    })?
                    else {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    };
                    if local != use_site.dst {
                        return Err(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "branch on non-compare value",
                        });
                    }
                    ops.push(Op::Cmp32 {
                        lhs: use_site.lhs,
                        rhs: use_site.rhs,
                    });
                    let target_offset = offset as i32 + target;
                    let target_real = self.cfg.block_at(target_offset.max(0) as usize).ok_or(
                        BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        },
                    )?;
                    let taken =
                        self.real_to_new[target_real].ok_or(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "unreachable branch target",
                        })?;
                    let fallthrough_real = self.cfg.blocks[real]
                        .successors
                        .iter()
                        .copied()
                        .find(|successor| *successor != target_real)
                        .ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                    let fallthrough = self.real_to_new[fallthrough_real].ok_or(
                        BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "unreachable fallthrough",
                        },
                    )?;
                    terminator = Some(Terminator::Branch {
                        condition: use_site.kind.condition(name == "op_jtrue"),
                        taken,
                        fallthrough,
                    });
                }
                "op_jmp" => {
                    let target = match operand(0)? {
                        Value::BranchOffset(offset) => offset,
                        _ => {
                            return Err(BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            });
                        }
                    };
                    let target_offset = offset as i32 + target;
                    let target_real = self.cfg.block_at(target_offset.max(0) as usize).ok_or(
                        BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        },
                    )?;
                    let target =
                        self.real_to_new[target_real].ok_or(BytecodeLoopError::Unsupported {
                            offset,
                            opcode: "unreachable jump target",
                        })?;
                    terminator = Some(Terminator::Jump(target));
                }
                "op_ret" => {
                    let src = register(0)?;
                    let value = self.value_for_register(src, &current, offset)?;
                    results.push(value);
                    terminator = Some(Terminator::Return);
                }
                _ => {
                    return Err(BytecodeLoopError::Unsupported {
                        offset,
                        opcode: name,
                    });
                }
            }
        }
        let terminator = match terminator {
            Some(terminator) => terminator,
            None => {
                let successors = &self.cfg.blocks[real].successors;
                match successors.as_slice() {
                    [only] => Terminator::Jump(self.real_to_new[*only].ok_or(
                        BytecodeLoopError::Unsupported {
                            offset: bytes.start,
                            opcode: "unreachable fallthrough",
                        },
                    )?),
                    _ => {
                        return Err(BytecodeLoopError::MissingTerminator { block: real });
                    }
                }
            }
        };
        self.block_ops[new_block as usize] = ops;
        self.block_terminators[new_block as usize] = Some(terminator);
        self.block_results[new_block as usize] = results.clone();
        self.block_offsets[new_block as usize] = bytes.start as u32;
        self.result_values.extend(results);

        for successor in self.cfg.blocks[real].successors.clone() {
            let Some(successor_new) = self.real_to_new[successor] else {
                continue;
            };
            for ((block, local), value) in &self.phi_values {
                if *block != successor_new {
                    continue;
                }
                if let Some(input) = current.get(local) {
                    self.phi_edge_values
                        .insert((successor_new, *local, new_block), *input);
                }
                let _ = value;
            }
            for local in &self.cfg.blocks[successor].live_in {
                if self.phi_values.contains_key(&(successor_new, *local)) {
                    continue;
                }
                let Some(value) = current.get(local).copied() else {
                    continue;
                };
                if let Some(existing) =
                    self.entry_values[successor_new as usize].insert(*local, value)
                    && existing != value
                {
                    return Err(BytecodeLoopError::MergeMismatch {
                        block: successor,
                        local: *local,
                    });
                }
            }
            if !self.processed[successor_new as usize] {
                queue.push_back(successor);
            }
        }
        Ok(())
    }

    fn build(mut self) -> Result<LoweredBytecodeLoop, BytecodeLoopError> {
        let mut queue = VecDeque::new();
        queue.push_back(self.cfg.entry());
        while let Some(real) = queue.pop_front() {
            let Some(new_block) = self.real_to_new[real] else {
                continue;
            };
            if self.processed[new_block as usize] {
                continue;
            }
            self.processed[new_block as usize] = true;
            self.process_block(real, new_block, &mut queue)?;
        }

        let mut phis: Vec<Vec<Phi>> = vec![Vec::new(); self.new_to_real.len()];
        for ((new_block, local), value) in &self.phi_values {
            let real = self.new_to_real[*new_block as usize];
            let mut inputs = Vec::new();
            for predecessor in &self.cfg.blocks[real].predecessors {
                let Some(predecessor_new) = self.real_to_new[*predecessor] else {
                    continue;
                };
                let input = self
                    .phi_edge_values
                    .get(&(*new_block, *local, predecessor_new))
                    .copied()
                    .or_else(|| self.entry_values[*new_block as usize].get(local).copied())
                    .ok_or(BytecodeLoopError::MissingPhiInput {
                        block: real,
                        value: *value,
                        from: *predecessor,
                    })?;
                inputs.push(PhiInput {
                    from: predecessor_new,
                    value: input,
                });
            }
            phis[*new_block as usize].push(Phi {
                dst: *value,
                inputs,
            });
        }

        let mut blocks = Vec::new();
        for (new_block, phis) in phis.into_iter().enumerate() {
            let mut instructions = self.block_ops[new_block].clone();
            if new_block == 0 {
                let mut entry = self.entry_ops.clone();
                entry.extend(instructions);
                instructions = entry;
            }
            let terminator = self.block_terminators[new_block].take().ok_or(
                BytecodeLoopError::MissingTerminator {
                    block: self.new_to_real[new_block],
                },
            )?;
            blocks.push(Block {
                id: new_block as u32,
                bytecode_offset: self.block_offsets[new_block],
                phis,
                instructions,
                exits: Vec::new(),
                terminator,
            });
        }
        let program = Program {
            entry: 0,
            blocks,
            value_kinds: self.value_kinds,
            result_values: self.result_values,
        };
        program.validate()?;
        Ok(LoweredBytecodeLoop {
            program,
            cfg: self.cfg,
            block_map: self.real_to_new,
            phi_values: self.phi_values,
            argument_values: self.argument_values,
        })
    }
}

/// Lower a real bytecode function block into the numeric CFG.
pub fn lower_bytecode_loop(
    block: &BlockView<'_>,
) -> Result<LoweredBytecodeLoop, BytecodeLoopError> {
    Builder::new(block)?.build()
}

/// The reachable real loop header, if the lowered CFG has a backedge.
pub fn loop_header(lowered: &LoweredBytecodeLoop) -> Option<u32> {
    for (real, block) in lowered.cfg.blocks.iter().enumerate() {
        if block
            .predecessors
            .iter()
            .any(|predecessor| *predecessor > real)
        {
            return lowered.block_map[real];
        }
    }
    None
}

/// Bytecode locals that are live into the loop header, mapped to numeric
/// block/value pairs for the test fixtures.
pub fn live_in_header(lowered: &LoweredBytecodeLoop) -> Option<(u32, BTreeSet<u32>)> {
    let header = loop_header(lowered)?;
    let real = lowered
        .block_map
        .iter()
        .position(|block| *block == Some(header))?;
    Some((header, lowered.cfg.blocks[real].live_in.clone()))
}
