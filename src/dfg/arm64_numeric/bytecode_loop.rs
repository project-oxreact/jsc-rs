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

use crate::baseline::{FIRST_ARGUMENT_REGISTER, VirtualRegister};
use crate::bytecode::{Value, instructions};
use crate::compiler::BlockView;
use crate::dfg::cfg::{Cfg, CfgBlock, CfgError, build_cfg};
use crate::dfg::dominators::{DominatorError, Dominators};
use crate::dfg::phis::plan_phis;
use crate::dfg::phis::{PhiWithInputs, PlanPhisError, phi_inputs, plan_block_phi_inputs};
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

use super::Condition;
use super::adapter::NumericKind;
use super::call_registry::{CallRegistry, CallRegistryError, numeric_kind};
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
    UnknownCall {
        offset: usize,
    },
    CallAbi {
        offset: usize,
        expected: usize,
        found: usize,
    },
    CallArgumentKind {
        offset: usize,
        expected: NumericKind,
        found: NumericKind,
    },
    CallRegistry(CallRegistryError),
    Dominators(DominatorError),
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
            Self::UnknownCall { offset } => {
                write!(f, "call at {offset} has no registered numeric callee")
            }
            Self::CallAbi {
                offset,
                expected,
                found,
            } => write!(
                f,
                "call at {offset} needs {expected} ABI arguments, found {found}"
            ),
            Self::CallArgumentKind {
                offset,
                expected,
                found,
            } => write!(f, "call at {offset} expects {expected:?}, found {found:?}"),
            Self::CallRegistry(error) => write!(f, "call registry: {error}"),
            Self::Dominators(error) => write!(f, "dominators: {error}"),
            Self::Validation(error) => write!(f, "program: {error}"),
        }
    }
}

impl std::error::Error for BytecodeLoopError {}

impl From<DominatorError> for BytecodeLoopError {
    fn from(error: DominatorError) -> Self {
        Self::Dominators(error)
    }
}

impl From<CallRegistryError> for BytecodeLoopError {
    fn from(error: CallRegistryError) -> Self {
        Self::CallRegistry(error)
    }
}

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
    registry: CallRegistry,
}

impl<'a> Builder<'a> {
    fn new(block: &'a BlockView<'a>) -> Result<Self, BytecodeLoopError> {
        Self::new_with_registry(block, CallRegistry::new())
    }

    fn new_with_registry(
        block: &'a BlockView<'a>,
        registry: CallRegistry,
    ) -> Result<Self, BytecodeLoopError> {
        let (cfg, phi_inputs) = if registry.is_empty() && !stream_has_calls(block)? {
            let cfg = build_cfg(block)?;
            let (_, _, _, phi_inputs) = plan_block_phi_inputs(block)?;
            (cfg, phi_inputs)
        } else {
            local_cfg_and_phis(block)?
        };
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
            registry,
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
                "op_call" | "op_call_ignore_result" => {
                    let ignore_result = name == "op_call_ignore_result";
                    let dst_raw = if ignore_result {
                        None
                    } else {
                        Some(register(0)?)
                    };
                    let callee_raw = register(if ignore_result { 0 } else { 1 })?;
                    let argc = match operand(if ignore_result { 1 } else { 2 })? {
                        Value::Unsigned(value) => value as usize,
                        _ => {
                            return Err(BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            });
                        }
                    };
                    let argv = match operand(if ignore_result { 2 } else { 3 })? {
                        Value::Unsigned(value) => value as usize,
                        _ => {
                            return Err(BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            });
                        }
                    };
                    let spec = self
                        .registry
                        .get(offset)
                        .cloned()
                        .ok_or(BytecodeLoopError::UnknownCall { offset })?;
                    if argc == 0 {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    }
                    let end = argv.checked_sub(FIRST_ARGUMENT_REGISTER as usize).ok_or(
                        BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        },
                    )?;
                    let argument_count = argc - 1;
                    if end >= self.block.locals() || argument_count > end {
                        return Err(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        });
                    }
                    let mut values = Vec::new();
                    for slot in (end - argument_count..end).rev() {
                        let raw = !(slot as i32);
                        values.push(self.value_for_register(raw, &current, offset)?);
                    }
                    if spec.include_receiver {
                        let receiver = self.value_for_register(!(end as i32), &current, offset)?;
                        values.insert(0, receiver);
                    }
                    let expected = spec.node.plan.args.len();
                    if values.len() != expected {
                        return Err(BytecodeLoopError::CallAbi {
                            offset,
                            expected,
                            found: values.len(),
                        });
                    }
                    for (value, kind) in values.iter().zip(&spec.node.plan.args) {
                        let expected = numeric_kind(*kind)?;
                        let found = self.value_kinds.get(value).copied().ok_or(
                            BytecodeLoopError::CallAbi {
                                offset,
                                expected: expected as usize,
                                found: 0,
                            },
                        )?;
                        if found != expected {
                            return Err(BytecodeLoopError::CallArgumentKind {
                                offset,
                                expected,
                                found,
                            });
                        }
                    }
                    if let Some(callee_local) = spec.callee_local {
                        if callee_local != callee_raw {
                            return Err(BytecodeLoopError::CallAbi {
                                offset,
                                expected: 1,
                                found: 0,
                            });
                        }
                        let callee = self.value_for_register(callee_local, &current, offset)?;
                        if self.value_kinds.get(&callee) != Some(&NumericKind::Int32) {
                            return Err(BytecodeLoopError::CallAbi {
                                offset,
                                expected: 1,
                                found: 0,
                            });
                        }
                        ops.push(Op::CheckCallIdentity {
                            callee,
                            identity: spec.identity,
                            call_site: offset as u32,
                        });
                    }
                    let result_kind = spec.result_kind()?;
                    let dst = if ignore_result {
                        if result_kind.is_some() {
                            return Err(BytecodeLoopError::CallAbi {
                                offset,
                                expected: 0,
                                found: 1,
                            });
                        }
                        None
                    } else {
                        let result_kind = result_kind.ok_or(BytecodeLoopError::CallAbi {
                            offset,
                            expected: 1,
                            found: 0,
                        })?;
                        let dst = self.new_value(result_kind);
                        Some(dst)
                    };
                    ops.push(Op::CallKnown {
                        dst,
                        callee: spec.identity,
                        args: values,
                        arg_kinds: spec
                            .node
                            .plan
                            .args
                            .iter()
                            .copied()
                            .map(numeric_kind)
                            .collect::<Result<Vec<_>, _>>()?,
                        receiver: spec.include_receiver.then_some(0),
                        result: result_kind,
                        arg_locations: spec.abi()?,
                        call_site: offset as u32,
                    });
                    if let Some(value) = dst {
                        let dst_raw = dst_raw.ok_or(BytecodeLoopError::Schema {
                            offset,
                            opcode: name,
                        })?;
                        let register = VirtualRegister::from_offset(dst_raw).ok_or(
                            BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            },
                        )?;
                        let VirtualRegister::Local(local) = register else {
                            return Err(BytecodeLoopError::Schema {
                                offset,
                                opcode: name,
                            });
                        };
                        current.insert(local, value);
                    }
                    if !ignore_result {
                        continue;
                    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocalFlow {
    Next,
    Conditional,
    Jump,
    Return,
}

struct LocalInst {
    offset: usize,
    end: usize,
    opcode: &'static str,
    flow: LocalFlow,
    target: Option<usize>,
    uses: Vec<u32>,
    defs: Vec<u32>,
}

fn stream_has_calls(block: &BlockView<'_>) -> Result<bool, BytecodeLoopError> {
    for item in instructions(&block.bytecode().bytes) {
        let inst = item.map_err(|error| BytecodeLoopError::Decode { offset: 0, error })?;
        if inst.opcode().name.starts_with("op_call") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn local_index(raw: i32) -> Option<u32> {
    (raw < 0).then_some(!raw as u32)
}

fn numeric_binary(name: &str) -> bool {
    matches!(
        name,
        "op_add"
            | "op_sub"
            | "op_mul"
            | "op_div"
            | "op_mod"
            | "op_pow"
            | "op_bitand"
            | "op_bitor"
            | "op_bitxor"
            | "op_lshift"
            | "op_rshift"
            | "op_urshift"
            | "op_less"
            | "op_lesseq"
            | "op_greater"
            | "op_greatereq"
            | "op_eq"
            | "op_neq"
            | "op_stricteq"
            | "op_nstricteq"
    )
}

fn numeric_unary(name: &str) -> bool {
    matches!(
        name,
        "op_mov"
            | "op_to_numeric"
            | "op_to_number"
            | "op_negate"
            | "op_bitnot"
            | "op_not"
            | "op_unsigned"
            | "op_typeof"
    )
}

fn decode_local_inst(
    inst: &crate::bytecode::Instruction<'_>,
) -> Result<LocalInst, BytecodeLoopError> {
    let name = inst.opcode().name;
    let offset = inst.offset();
    let end = offset + inst.size();
    let values: Vec<crate::bytecode::Value> =
        inst.operands().map(|operand| operand.value).collect();
    let mut uses = Vec::new();
    let mut defs = Vec::new();
    let mut flow = LocalFlow::Next;
    let mut target = None;
    match name {
        "op_enter" => {
            // The fixed-point below adds every frame local as a definition.
        }
        "op_call" | "op_call_ignore_result" => {
            let ignore = name == "op_call_ignore_result";
            let dst = if ignore {
                None
            } else {
                values.first().copied()
            };
            let callee = values.get(if ignore { 0 } else { 1 }).copied();
            let argc = values.get(if ignore { 1 } else { 2 }).copied();
            let argv = values.get(if ignore { 2 } else { 3 }).copied();
            let (
                Some(crate::bytecode::Value::Register(callee)),
                Some(crate::bytecode::Value::Unsigned(argc)),
                Some(crate::bytecode::Value::Unsigned(argv)),
            ) = (callee, argc, argv)
            else {
                return Err(BytecodeLoopError::Schema {
                    offset,
                    opcode: name,
                });
            };
            if let Some(crate::bytecode::Value::Register(raw)) = dst
                && let Some(local) = local_index(raw)
            {
                defs.push(local);
            }
            if let Some(local) = local_index(callee) {
                uses.push(local);
            }
            let end = (argv as usize)
                .checked_sub(FIRST_ARGUMENT_REGISTER as usize)
                .ok_or(BytecodeLoopError::Schema {
                    offset,
                    opcode: name,
                })?;
            if argc == 0 {
                return Err(BytecodeLoopError::Schema {
                    offset,
                    opcode: name,
                });
            }
            let count = argc as usize - 1;
            if count > end {
                return Err(BytecodeLoopError::Schema {
                    offset,
                    opcode: name,
                });
            }
            uses.push(end as u32);
            for slot in end - count..end {
                uses.push(slot as u32);
            }
        }
        "op_inc" | "op_dec" => {
            if let Some(Value::Register(raw)) = values.first()
                && let Some(local) = local_index(*raw)
            {
                uses.push(local);
                defs.push(local);
            }
        }
        "op_jmp" => {
            flow = LocalFlow::Jump;
            target = inst
                .branch_target(|_| None)
                .map_err(|error| BytecodeLoopError::Decode { offset, error })?;
        }
        "op_jfalse" | "op_jtrue" => {
            flow = LocalFlow::Conditional;
            target = inst
                .branch_target(|_| None)
                .map_err(|error| BytecodeLoopError::Decode { offset, error })?;
            if let Some(Value::Register(raw)) = values.first()
                && let Some(local) = local_index(*raw)
            {
                uses.push(local);
            }
        }
        "op_ret" => {
            flow = LocalFlow::Return;
            if let Some(Value::Register(raw)) = values.first()
                && let Some(local) = local_index(*raw)
            {
                uses.push(local);
            }
        }
        "op_loop_hint" => {}
        _ if numeric_binary(name) => {
            if let Some(Value::Register(raw)) = values.first()
                && let Some(local) = local_index(*raw)
            {
                defs.push(local);
            }
            for value in values.iter().skip(1).take(2) {
                if let Value::Register(raw) = value
                    && let Some(local) = local_index(*raw)
                {
                    uses.push(local);
                }
            }
        }
        _ if numeric_unary(name) => {
            if let Some(Value::Register(raw)) = values.first()
                && let Some(local) = local_index(*raw)
            {
                defs.push(local);
            }
            if let Some(Value::Register(raw)) = values.get(1)
                && let Some(local) = local_index(*raw)
            {
                uses.push(local);
            }
        }
        _ => {
            return Err(BytecodeLoopError::Unsupported {
                offset,
                opcode: name,
            });
        }
    }
    if flow != LocalFlow::Next && flow != LocalFlow::Return && target.is_none() {
        return Err(BytecodeLoopError::Schema {
            offset,
            opcode: name,
        });
    }
    uses.sort_unstable();
    uses.dedup();
    defs.sort_unstable();
    defs.dedup();
    Ok(LocalInst {
        offset,
        end,
        opcode: name,
        flow,
        target,
        uses,
        defs,
    })
}

fn local_cfg_and_phis(
    block: &BlockView<'_>,
) -> Result<(Cfg, Vec<PhiWithInputs>), BytecodeLoopError> {
    let mut insts = Vec::new();
    for item in instructions(&block.bytecode().bytes) {
        let inst = item.map_err(|error| BytecodeLoopError::Decode { offset: 0, error })?;
        insts.push(decode_local_inst(&inst)?);
    }
    if insts.is_empty() {
        return Err(BytecodeLoopError::NoReachableBlocks);
    }
    let stream_len = block.bytecode().bytes.len();
    let mut leaders = std::collections::BTreeSet::new();
    leaders.insert(0usize);
    for inst in &insts {
        if let Some(target) = inst.target {
            leaders.insert(target);
        }
        if inst.flow != LocalFlow::Next && inst.end < stream_len {
            leaders.insert(inst.end);
        }
    }
    if leaders.is_empty() {
        return Err(BytecodeLoopError::NoReachableBlocks);
    }
    let leaders: Vec<usize> = leaders.into_iter().collect();
    let block_at = |offset: usize| -> Option<usize> {
        leaders.binary_search(&offset).ok().or_else(|| {
            leaders
                .iter()
                .position(|start| *start <= offset && offset < next_block_start(&leaders, *start))
        })
    };
    let mut blocks: Vec<CfgBlock> = Vec::with_capacity(leaders.len());
    for (index, start) in leaders.iter().copied().enumerate() {
        let end = leaders.get(index + 1).copied().unwrap_or(stream_len);
        if start >= stream_len {
            continue;
        }
        let mut instruction_offsets = Vec::new();
        let mut last = None;
        for inst in insts
            .iter()
            .filter(|inst| inst.offset >= start && inst.offset < end)
        {
            instruction_offsets.push(inst.offset);
            last = Some(inst);
        }
        let Some(last) = last else {
            continue;
        };
        let mut successors = Vec::new();
        match last.flow {
            LocalFlow::Jump => {
                if let Some(target) = last.target.and_then(block_at) {
                    successors.push(target);
                }
            }
            LocalFlow::Conditional => {
                if let Some(target) = last.target.and_then(block_at) {
                    successors.push(target);
                }
                if let Some(fallthrough) = block_at(last.end) {
                    successors.push(fallthrough);
                }
            }
            LocalFlow::Return => {}
            LocalFlow::Next => {
                if let Some(fallthrough) = block_at(last.end) {
                    successors.push(fallthrough);
                }
            }
        }
        successors.sort_unstable();
        successors.dedup();
        blocks.push(CfgBlock {
            index: blocks.len(),
            bytes: start..end,
            instruction_offsets,
            terminator: last.opcode,
            successors,
            predecessors: Vec::new(),
            reachable: false,
            live_in: BTreeSet::new(),
            live_out: BTreeSet::new(),
        });
    }
    if blocks.is_empty() {
        return Err(BytecodeLoopError::NoReachableBlocks);
    }
    let mut cfg = Cfg { blocks };
    for index in 0..cfg.blocks.len() {
        for successor in cfg.blocks[index].successors.clone() {
            if let Some(target) = cfg.blocks.get_mut(successor)
                && !target.predecessors.contains(&index)
            {
                target.predecessors.push(index);
            }
        }
    }
    for block in &mut cfg.blocks {
        block.predecessors.sort_unstable();
    }
    let mut reachable = vec![false; cfg.blocks.len()];
    let mut stack = vec![0usize];
    while let Some(index) = stack.pop() {
        if reachable[index] {
            continue;
        }
        reachable[index] = true;
        for successor in &cfg.blocks[index].successors {
            if !reachable[*successor] {
                stack.push(*successor);
            }
        }
    }
    for (index, value) in reachable.into_iter().enumerate() {
        cfg.blocks[index].reachable = value;
    }

    let local_count = block.locals();
    let mut block_uses = vec![BTreeSet::new(); cfg.blocks.len()];
    let mut block_defs = vec![BTreeSet::new(); cfg.blocks.len()];
    let mut def_blocks = vec![Vec::new(); local_count];
    for (index, cfg_block) in cfg.blocks.iter().enumerate() {
        let mut defined = BTreeSet::new();
        let mut used = BTreeSet::new();
        for inst in insts.iter().filter(|inst| {
            inst.offset >= cfg_block.bytes.start && inst.offset < cfg_block.bytes.end
        }) {
            for value in &inst.uses {
                if !defined.contains(value) {
                    used.insert(*value);
                }
            }
            for value in &inst.defs {
                if *value >= local_count as u32 {
                    return Err(BytecodeLoopError::UndefinedLocal {
                        offset: inst.offset,
                        local: *value,
                    });
                }
                defined.insert(*value);
                block_defs[index].insert(*value);
                if !def_blocks[*value as usize].contains(&index) {
                    def_blocks[*value as usize].push(index);
                }
            }
        }
        if cfg_block.bytes.start == 0 && insts.first().is_some_and(|inst| inst.opcode == "op_enter")
        {
            for local in 0..local_count as u32 {
                defined.insert(local);
                block_defs[index].insert(local);
                if !def_blocks[local as usize].contains(&index) {
                    def_blocks[local as usize].push(index);
                }
            }
        }
        block_uses[index] = used;
    }

    let mut live_in = vec![BTreeSet::new(); cfg.blocks.len()];
    let mut live_out = vec![BTreeSet::new(); cfg.blocks.len()];
    loop {
        let mut changed = false;
        for index in (0..cfg.blocks.len()).rev() {
            let mut out = BTreeSet::new();
            for successor in &cfg.blocks[index].successors {
                out.extend(live_in[*successor].iter().copied());
            }
            let mut incoming = block_uses[index].clone();
            for value in out.difference(&block_defs[index]) {
                incoming.insert(*value);
            }
            if live_out[index] != out {
                live_out[index] = out;
                changed = true;
            }
            if live_in[index] != incoming {
                live_in[index] = incoming;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for index in 0..cfg.blocks.len() {
        cfg.blocks[index].live_in = live_in[index].clone();
        cfg.blocks[index].live_out = live_out[index].clone();
    }
    for defs in &mut def_blocks {
        defs.sort_unstable();
    }
    let dominators = Dominators::new(&cfg)?;
    let plan = plan_phis(&cfg, &dominators, &def_blocks, &|block, variable| {
        cfg.blocks[block].live_in.contains(&variable)
    });
    let inputs = phi_inputs(&cfg, &dominators, &def_blocks, &plan);
    Ok((cfg, inputs))
}

fn next_block_start(leaders: &[usize], start: usize) -> usize {
    leaders
        .iter()
        .copied()
        .find(|candidate| *candidate > start)
        .unwrap_or(usize::MAX)
}

/// Lower a real bytecode function block into the numeric CFG.
pub fn lower_bytecode_loop(
    block: &BlockView<'_>,
) -> Result<LoweredBytecodeLoop, BytecodeLoopError> {
    Builder::new(block)?.build()
}

/// Lower a function with a registry of known numeric call sites.
pub fn lower_bytecode_loop_with_calls(
    block: &BlockView<'_>,
    registry: &CallRegistry,
) -> Result<LoweredBytecodeLoop, BytecodeLoopError> {
    Builder::new_with_registry(block, registry.clone())?.build()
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
