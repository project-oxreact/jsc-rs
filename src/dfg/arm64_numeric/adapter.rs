// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Validated lowering of real straight-line DFG graphs to the ARM64 numeric
//! sequences in this directory.
//!
//! The adapter keeps the graph's block and register mapping explicit: every
//! graph node gets a machine location, every speculation check becomes a
//! [`BailoutEdge`] with a live-value recovery list, and the result is read
//! from the same location the model executed. It does not build a second IR:
//! the only inputs are the existing [`DfgGraph`] nodes, their predictions and
//! the interpreter constant pool.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::convert::{int32_to_double, int64_to_double};
use super::double::{DoubleIntrinsic, DoubleOp, double_sequence, intrinsic_sequence};
use super::encode::{EncodeError, EncodedProgram, encode};
use super::int32::{Int32Op, int32_mul_sequence, int32_negate, int32_sequence};
use super::int52::{Int52Op, int52_sequence};
use super::{
    BailoutKind, Fpr, Gpr, Instruction, Machine, MachineError, Recovery, RunOutcome, apple_assembly,
};
use crate::baseline::VirtualRegister;
use crate::dfg::graph::{DfgGraph, NodeKind, Prediction};
use crate::dfg::predict::ResultKind;
use crate::dfg::{should_check_negative_zero, should_check_overflow};
use crate::values::ValueBits;

/// Numeric representation used by one graph node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericKind {
    Int32,
    Int52,
    Double,
}

impl NumericKind {
    fn is_float(self) -> bool {
        self == Self::Double
    }
}

/// A concrete machine location assigned to a graph node or input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Location {
    Gpr(Gpr),
    Fpr(Fpr),
    Frame(u32),
}

impl Location {
    pub fn gpr(self) -> Option<Gpr> {
        match self {
            Self::Gpr(register) => Some(register),
            Self::Fpr(_) | Self::Frame(_) => None,
        }
    }

    pub fn fpr(self) -> Option<Fpr> {
        match self {
            Self::Fpr(register) => Some(register),
            Self::Gpr(_) | Self::Frame(_) => None,
        }
    }

    pub fn frame(self) -> Option<u32> {
        match self {
            Self::Frame(slot) => Some(slot),
            Self::Gpr(_) | Self::Fpr(_) => None,
        }
    }
}

/// A concrete value at a plan exit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExitValue {
    Int32(i32),
    Int52(i64),
    Double(f64),
}

impl ExitValue {
    pub fn kind(self) -> NumericKind {
        match self {
            Self::Int32(_) => NumericKind::Int32,
            Self::Int52(_) => NumericKind::Int52,
            Self::Double(_) => NumericKind::Double,
        }
    }

    pub fn same_bits(self, other: Self) -> bool {
        match (self, other) {
            (Self::Int32(a), Self::Int32(b)) => a == b,
            (Self::Int52(a), Self::Int52(b)) => a == b,
            (Self::Double(a), Self::Double(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

/// One formal argument read by the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputBinding {
    pub argument: usize,
    pub kind: NumericKind,
    pub location: Location,
}

/// A value that must survive a bailout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveValue {
    pub node: usize,
    pub kind: NumericKind,
    pub location: Location,
}

/// One speculation check lowered from a graph node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BailoutEdge {
    pub node: usize,
    /// Instruction index in the flat plan.
    pub instruction: usize,
    pub kind: BailoutKind,
    pub recovery: Recovery,
    pub live: Vec<LiveValue>,
}

/// Lowered form of one graph node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodePlan {
    pub node: usize,
    pub kind: NumericKind,
    pub location: Location,
    pub code: Vec<Instruction>,
    /// Half-open range of this node's instructions in [`GraphPlan::code`].
    pub code_start: usize,
    pub code_end: usize,
    pub bailouts: Vec<BailoutEdge>,
}

/// Lowered plan for a straight-line graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphPlan {
    pub code: Vec<Instruction>,
    pub nodes: Vec<NodePlan>,
    pub inputs: Vec<InputBinding>,
    pub result: Location,
    pub result_kind: NumericKind,
    pub bailouts: Vec<BailoutEdge>,
    /// Node index of the terminal return's operand.
    pub result_node: usize,
}

/// Errors that make a graph ineligible for the numeric adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    EmptyReturn,
    MissingChild {
        node: usize,
    },
    MissingPrediction {
        node: usize,
    },
    UnsupportedNode {
        node: usize,
        kind: NodeKind,
    },
    UnsupportedResult {
        node: usize,
        kind: ResultKind,
    },
    UndefinedLocal {
        node: usize,
    },
    InvalidConstant {
        node: usize,
    },
    InvalidInput {
        argument: usize,
    },
    InputKindMismatch {
        argument: usize,
        expected: NumericKind,
        found: NumericKind,
    },
    TooManyRegisters,
    Machine(MachineError),
    BadLocation {
        kind: NumericKind,
        location: Location,
    },
    UnsupportedConversion {
        node: usize,
        from: NumericKind,
        to: NumericKind,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyReturn => write!(f, "return node has no operand"),
            Self::MissingChild { node } => write!(f, "node {node} is missing an operand"),
            Self::MissingPrediction { node } => write!(f, "node {node} has no numeric prediction"),
            Self::UnsupportedNode { node, kind } => {
                write!(f, "node {node} kind {kind:?} is not numeric")
            }
            Self::UnsupportedResult { node, kind } => {
                write!(f, "node {node} prediction {kind:?} is not numeric")
            }
            Self::UndefinedLocal { node } => write!(f, "node {node} reads an undefined local"),
            Self::InvalidConstant { node } => write!(f, "node {node} constant is not numeric"),
            Self::InvalidInput { argument } => write!(f, "argument {argument} was not supplied"),
            Self::InputKindMismatch {
                argument,
                expected,
                found,
            } => write!(
                f,
                "argument {argument} has kind {found:?}, expected {expected:?}"
            ),
            Self::TooManyRegisters => write!(f, "plan needs more machine registers"),
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::BadLocation { kind, location } => {
                write!(f, "{kind:?} value does not fit {location:?}")
            }
            Self::UnsupportedConversion { node, from, to } => {
                write!(f, "node {node} cannot convert {from:?} to {to:?}")
            }
        }
    }
}

impl std::error::Error for PlanError {}

impl GraphPlan {
    /// Lower `graph` using the interpreter constant pool.
    ///
    /// `constants` must be the constant pool of the same block the graph was
    /// built from (`BlockView::constants`), not the script entry pool.
    pub fn lower(graph: &DfgGraph, constants: &[ValueBits]) -> Result<Self, PlanError> {
        let mut lowering = Lowering::new(graph, constants);
        let return_node = graph.return_node;
        let result_node = *graph
            .nodes
            .get(return_node)
            .and_then(|node| node.children.first())
            .ok_or(PlanError::EmptyReturn)?;
        let result_kind = lowering
            .node_kind(result_node)?
            .unwrap_or(NumericKind::Int32);
        let result = lowering.materialize(result_node, result_kind)?;
        lowering.finish(result_node, result_kind, result)
    }

    /// Execute the plan against formal-argument values.
    pub fn run(&self, arguments: &[ExitValue]) -> Result<PlanRun, PlanError> {
        let mut machine = Machine::new();
        for binding in &self.inputs {
            let value = *arguments
                .get(binding.argument)
                .ok_or(PlanError::InvalidInput {
                    argument: binding.argument,
                })?;
            if value.kind() != binding.kind {
                return Err(PlanError::InputKindMismatch {
                    argument: binding.argument,
                    expected: binding.kind,
                    found: value.kind(),
                });
            }
            set_value(&mut machine, binding.location, value)?;
        }
        let outcome = machine.run(&self.code).map_err(PlanError::Machine)?;
        match outcome {
            RunOutcome::Completed => {
                let value = read_value(&machine, self.result, self.result_kind)?;
                Ok(PlanRun {
                    outcome,
                    value: Some(value),
                    bailout: None,
                    recovered: Vec::new(),
                })
            }
            RunOutcome::Bailed(kind) => {
                let pc = machine.bailout_pc.unwrap_or(usize::MAX);
                let edge = self
                    .bailouts
                    .iter()
                    .find(|edge| edge.instruction == pc && edge.kind == kind)
                    .or_else(|| self.bailouts.iter().find(|edge| edge.kind == kind))
                    .cloned();
                let mut recovered = Vec::new();
                if let Some(edge) = &edge {
                    for live in &edge.live {
                        recovered
                            .push((live.node, read_value(&machine, live.location, live.kind)?));
                    }
                }
                Ok(PlanRun {
                    outcome,
                    value: None,
                    bailout: edge,
                    recovered,
                })
            }
        }
    }

    /// Checked machine-code words for the whole plan.
    pub fn encode(&self) -> Result<EncodedProgram, EncodeError> {
        encode(&self.code)
    }

    /// Apple-syntax fixture lines for the whole plan.
    pub fn apple_assembly(&self) -> Vec<String> {
        apple_assembly(&self.code)
    }
}

/// Result of executing a plan.
#[derive(Clone, Debug)]
pub struct PlanRun {
    pub outcome: RunOutcome,
    pub value: Option<ExitValue>,
    pub bailout: Option<BailoutEdge>,
    /// Recovered live values keyed by graph node index.
    pub recovered: Vec<(usize, ExitValue)>,
}

struct Lowering<'a> {
    graph: &'a DfgGraph,
    constants: &'a [ValueBits],
    code: Vec<Instruction>,
    nodes: Vec<NodePlan>,
    inputs: Vec<InputBinding>,
    cache: BTreeMap<(usize, NumericKind), Location>,
    node_kinds: BTreeMap<usize, NumericKind>,
    node_ranges: BTreeMap<usize, (usize, usize)>,
    next_gpr: u8,
    next_fpr: u8,
}

impl<'a> Lowering<'a> {
    const FIRST_SCRATCH_GPR: u8 = 29;

    fn new(graph: &'a DfgGraph, constants: &'a [ValueBits]) -> Self {
        Self {
            graph,
            constants,
            code: Vec::new(),
            nodes: Vec::new(),
            inputs: Vec::new(),
            cache: BTreeMap::new(),
            node_kinds: BTreeMap::new(),
            node_ranges: BTreeMap::new(),
            next_gpr: 0,
            next_fpr: 0,
        }
    }

    fn allocate(&mut self, kind: NumericKind) -> Result<Location, PlanError> {
        if kind.is_float() {
            if self.next_fpr >= 30 {
                return Err(PlanError::TooManyRegisters);
            }
            let register = Fpr(self.next_fpr);
            self.next_fpr += 1;
            Ok(Location::Fpr(register))
        } else {
            if self.next_gpr >= Self::FIRST_SCRATCH_GPR {
                return Err(PlanError::TooManyRegisters);
            }
            let register = Gpr(self.next_gpr);
            self.next_gpr += 1;
            Ok(Location::Gpr(register))
        }
    }

    fn scratch_gpr(&self) -> Gpr {
        Gpr(Self::FIRST_SCRATCH_GPR)
    }

    fn node_kind(&self, node: usize) -> Result<Option<NumericKind>, PlanError> {
        let node_ref = &self.graph.nodes[node];
        let prediction = match node_ref.kind {
            NodeKind::ValueAdd => node_ref.prediction.as_ref().and_then(|p| match p {
                Prediction::Add(p) => Some(p.kind),
                _ => None,
            }),
            NodeKind::ValueSub => node_ref.prediction.as_ref().and_then(|p| match p {
                Prediction::Sub(p) => Some(p.kind),
                _ => None,
            }),
            NodeKind::ValueMul => node_ref.prediction.as_ref().and_then(|p| match p {
                Prediction::Mul(p) => Some(p.kind),
                _ => None,
            }),
            NodeKind::ValueDiv => node_ref.prediction.as_ref().and_then(|p| match p {
                Prediction::Div(p) => Some(p.kind),
                _ => None,
            }),
            NodeKind::ValueNegate => node_ref.prediction.as_ref().and_then(|p| match p {
                Prediction::Negate(p) => Some(p.kind),
                _ => None,
            }),
            _ => return Ok(None),
        };
        let Some(kind) = prediction else {
            if matches!(
                node_ref.kind,
                NodeKind::ValueAdd
                    | NodeKind::ValueSub
                    | NodeKind::ValueMul
                    | NodeKind::ValueDiv
                    | NodeKind::ValueNegate
            ) {
                return Err(PlanError::MissingPrediction { node });
            }
            return Ok(None);
        };
        let kind = match kind {
            ResultKind::Int32Checked => NumericKind::Int32,
            ResultKind::Int52Checked => NumericKind::Int52,
            ResultKind::Double => NumericKind::Double,
            other => return Err(PlanError::UnsupportedResult { node, kind: other }),
        };
        Ok(Some(kind))
    }

    fn materialize(&mut self, node: usize, kind: NumericKind) -> Result<Location, PlanError> {
        if let Some(location) = self.cache.get(&(node, kind)) {
            return Ok(*location);
        }
        let plan_kind = self.node_kind(node)?;
        let Some(plan_kind) = plan_kind else {
            return self.lower_leaf(node, kind);
        };
        if plan_kind != kind {
            let location = self.materialize(node, plan_kind)?;
            let converted = self.convert(node, location, plan_kind, kind)?;
            self.cache.insert((node, kind), converted);
            return Ok(converted);
        }
        self.node_kinds.insert(node, plan_kind);
        let location = self.allocate(kind)?;
        let children = self.graph.nodes[node].children.clone();
        let code = match self.graph.nodes[node].kind {
            NodeKind::ValueAdd | NodeKind::ValueSub | NodeKind::ValueMul => {
                if children.len() != 2 {
                    return Err(PlanError::MissingChild { node });
                }
                let lhs = self.materialize(children[0], kind)?;
                let rhs = self.materialize(children[1], kind)?;
                let op = match self.graph.nodes[node].kind {
                    NodeKind::ValueAdd => Some(Int32Op::Add),
                    NodeKind::ValueSub => Some(Int32Op::Sub),
                    NodeKind::ValueMul => Some(Int32Op::Mul),
                    _ => None,
                };
                match kind {
                    NumericKind::Int32 => {
                        let (op, checks) = (op.expect("integer op"), self.checks_overflow(node));
                        let dst = location.gpr().expect("int32 location");
                        let lhs = lhs.gpr().expect("int32 lhs");
                        let rhs = rhs.gpr().expect("int32 rhs");
                        if op == Int32Op::Mul {
                            int32_mul_sequence(
                                dst,
                                lhs,
                                rhs,
                                checks,
                                self.checks_negative_zero(node),
                                Recovery::None,
                            )
                        } else {
                            int32_sequence(op, dst, lhs, rhs, checks, Recovery::None)
                        }
                    }
                    NumericKind::Int52 => {
                        let op = match self.graph.nodes[node].kind {
                            NodeKind::ValueAdd => Int52Op::Add,
                            NodeKind::ValueSub => Int52Op::Sub,
                            _ => {
                                return Err(PlanError::UnsupportedResult {
                                    node,
                                    kind: ResultKind::Int52Checked,
                                });
                            }
                        };
                        int52_sequence(
                            op,
                            location.gpr().expect("int52 location"),
                            lhs.gpr().expect("int52 lhs"),
                            rhs.gpr().expect("int52 rhs"),
                            self.checks_overflow(node),
                        )
                    }
                    NumericKind::Double => {
                        let op = match self.graph.nodes[node].kind {
                            NodeKind::ValueAdd => DoubleOp::Add,
                            NodeKind::ValueSub => DoubleOp::Sub,
                            NodeKind::ValueMul => DoubleOp::Mul,
                            _ => unreachable!(),
                        };
                        double_sequence(
                            op,
                            location.fpr().expect("double location"),
                            lhs.fpr().expect("double lhs"),
                            rhs.fpr().expect("double rhs"),
                        )
                    }
                }
            }
            NodeKind::ValueDiv => {
                if kind != NumericKind::Double || children.len() != 2 {
                    return Err(PlanError::UnsupportedResult {
                        node,
                        kind: ResultKind::Double,
                    });
                }
                let lhs = self.materialize(children[0], kind)?;
                let rhs = self.materialize(children[1], kind)?;
                double_sequence(
                    DoubleOp::Div,
                    location.fpr().expect("double location"),
                    lhs.fpr().expect("double lhs"),
                    rhs.fpr().expect("double rhs"),
                )
            }
            NodeKind::ValueNegate => {
                if children.len() != 1 {
                    return Err(PlanError::MissingChild { node });
                }
                let src = self.materialize(children[0], kind)?;
                match kind {
                    NumericKind::Int32 => int32_negate(
                        location.gpr().expect("int32 location"),
                        src.gpr().expect("int32 src"),
                        self.checks_overflow(node),
                        self.checks_negative_zero(node),
                    ),
                    NumericKind::Double => intrinsic_sequence(
                        DoubleIntrinsic::Negate,
                        location.fpr().expect("double location"),
                        src.fpr().expect("double src"),
                        src.fpr().expect("double src"),
                    ),
                    NumericKind::Int52 => {
                        return Err(PlanError::UnsupportedResult {
                            node,
                            kind: ResultKind::Int52Checked,
                        });
                    }
                }
            }
            other => return Err(PlanError::UnsupportedNode { node, kind: other }),
        };
        let start = self.code.len();
        self.code.extend(code.iter().cloned());
        let end = self.code.len();
        self.cache.insert((node, kind), location);
        self.nodes.push(NodePlan {
            node,
            kind,
            location,
            code: code.clone(),
            code_start: start,
            code_end: end,
            bailouts: Vec::new(),
        });
        self.node_ranges.insert(node, (start, end));
        Ok(location)
    }

    fn lower_leaf(&mut self, node: usize, kind: NumericKind) -> Result<Location, PlanError> {
        let node_ref = &self.graph.nodes[node];
        if node_ref.kind == NodeKind::GetLocal {
            // The builder represents a move as `GetLocal` with the moved
            // value as its child; only a childless `GetLocal` is undefined.
            if let Some(&child) = node_ref.children.first() {
                let location = self.materialize(child, kind)?;
                self.node_kinds.insert(node, kind);
                self.cache.insert((node, kind), location);
                return Ok(location);
            }
            return Err(PlanError::UndefinedLocal { node });
        }
        let location = self.allocate(kind)?;
        match node_ref.kind {
            NodeKind::GetArgument => {
                let VirtualRegister::Argument(raw) =
                    node_ref.def.ok_or(PlanError::UndefinedLocal { node })?
                else {
                    return Err(PlanError::UndefinedLocal { node });
                };
                let argument = raw.saturating_sub(6) as usize;
                self.inputs.push(InputBinding {
                    argument,
                    kind,
                    location,
                });
            }
            NodeKind::Constant => {
                let Some(VirtualRegister::Constant(index)) = node_ref.def else {
                    return Err(PlanError::InvalidConstant { node });
                };
                let constant = self
                    .constants
                    .get(index as usize)
                    .copied()
                    .ok_or(PlanError::InvalidConstant { node })?;
                self.load_constant(node, location, kind, constant)?;
            }
            other => return Err(PlanError::UnsupportedNode { node, kind: other }),
        }
        self.node_kinds.insert(node, kind);
        self.cache.insert((node, kind), location);
        Ok(location)
    }

    fn load_constant(
        &mut self,
        node: usize,
        location: Location,
        kind: NumericKind,
        constant: ValueBits,
    ) -> Result<(), PlanError> {
        match kind {
            NumericKind::Int32 => {
                let value = constant
                    .as_i32()
                    .ok_or(PlanError::InvalidConstant { node })?;
                self.code.push(Instruction::MovImm32 {
                    dst: location.gpr().expect("int32 location"),
                    value: value as u32,
                });
            }
            NumericKind::Int52 => {
                let value = constant
                    .as_any_int()
                    .ok_or(PlanError::InvalidConstant { node })?;
                self.code.push(Instruction::MovImm64 {
                    dst: location.gpr().expect("int52 location"),
                    value: value as u64,
                });
            }
            NumericKind::Double => {
                let value = constant
                    .as_number()
                    .ok_or(PlanError::InvalidConstant { node })?;
                self.code.push(Instruction::MovImm64 {
                    dst: self.scratch_gpr(),
                    value: value.to_bits(),
                });
                self.code.push(Instruction::FmovFromGpr {
                    dst: location.fpr().expect("double location"),
                    src: self.scratch_gpr(),
                });
            }
        }
        Ok(())
    }

    fn convert(
        &mut self,
        node: usize,
        location: Location,
        from: NumericKind,
        to: NumericKind,
    ) -> Result<Location, PlanError> {
        if from == to {
            return Ok(location);
        }
        let target = self.allocate(to)?;
        let code = match (from, to) {
            (NumericKind::Int32, NumericKind::Double) => int32_to_double(
                target.fpr().expect("double target"),
                location.gpr().expect("gpr"),
            ),
            (NumericKind::Int52, NumericKind::Double) => int64_to_double(
                target.fpr().expect("double target"),
                location.gpr().expect("gpr"),
            ),
            (NumericKind::Int32, NumericKind::Int52) => vec![Instruction::Sxtw {
                dst: target.gpr().expect("gpr"),
                src: location.gpr().expect("gpr"),
            }],
            (NumericKind::Int52, NumericKind::Int32) => vec![Instruction::Mov32 {
                dst: target.gpr().expect("gpr"),
                src: location.gpr().expect("gpr"),
            }],
            (NumericKind::Double, NumericKind::Int32)
            | (NumericKind::Double, NumericKind::Int52) => {
                // Conversion bailouts would need their own live-value edge;
                // keep the adapter's bailout accounting exact by rejecting
                // them here. The standalone conversion plans remain available.
                return Err(PlanError::UnsupportedConversion { node, from, to });
            }
            _ => {
                return Err(PlanError::UnsupportedConversion { node, from, to });
            }
        };
        self.code.extend(code);
        Ok(target)
    }

    fn checks_overflow(&self, node: usize) -> bool {
        let prediction = &self.graph.nodes[node].prediction;
        match prediction {
            Some(Prediction::Add(p)) => should_check_overflow(p.arith_mode),
            Some(Prediction::Sub(p)) => should_check_overflow(p.arith_mode),
            Some(Prediction::Mul(p)) => should_check_overflow(p.arith_mode),
            Some(Prediction::Negate(p)) => should_check_overflow(p.arith_mode),
            _ => false,
        }
    }

    fn checks_negative_zero(&self, node: usize) -> bool {
        let prediction = &self.graph.nodes[node].prediction;
        match prediction {
            Some(Prediction::Add(p)) => should_check_negative_zero(p.arith_mode),
            Some(Prediction::Sub(p)) => should_check_negative_zero(p.arith_mode),
            Some(Prediction::Mul(p)) => should_check_negative_zero(p.arith_mode),
            Some(Prediction::Negate(p)) => should_check_negative_zero(p.arith_mode),
            _ => false,
        }
    }

    fn graph_liveness(&self, result_node: usize) -> Vec<BTreeSet<usize>> {
        let n = self.graph.nodes.len();
        let mut live_in = vec![BTreeSet::new(); n];
        let mut live_out = vec![BTreeSet::new(); n];
        live_out[result_node].insert(result_node);
        for node in (0..n).rev() {
            if self.graph.nodes[node].kind == NodeKind::Return {
                continue;
            }
            let mut set = live_out[node].clone();
            set.remove(&node);
            for &child in &self.graph.nodes[node].children {
                set.insert(child);
            }
            live_in[node] = set.clone();
            for &child in &self.graph.nodes[node].children {
                for &value in &set {
                    // A value defined after the child is not live before it.
                    if value <= child {
                        live_out[child].insert(value);
                    }
                }
            }
        }
        live_in
    }

    fn finish(
        mut self,
        result_node: usize,
        result_kind: NumericKind,
        result: Location,
    ) -> Result<GraphPlan, PlanError> {
        let live_in = self.graph_liveness(result_node);
        let live_kinds = self.node_kinds.clone();
        for plan in &mut self.nodes {
            let (start, end) = self.node_ranges[&plan.node];
            for index in start..end {
                let Instruction::BailoutIf(bailout) = &self.code[index] else {
                    continue;
                };
                let mut live = Vec::new();
                for &node in &live_in[plan.node] {
                    if node == plan.node {
                        continue;
                    }
                    if let Some((start_of_node, _)) = self.node_ranges.get(&node)
                        && *start_of_node >= index
                    {
                        continue;
                    }
                    let Some(&kind) = live_kinds.get(&node) else {
                        continue;
                    };
                    if let Some(location) = self.cache.get(&(node, kind)) {
                        live.push(LiveValue {
                            node,
                            kind,
                            location: *location,
                        });
                    }
                }
                live.sort_by_key(|value| value.node);
                plan.bailouts.push(BailoutEdge {
                    node: plan.node,
                    instruction: index,
                    kind: bailout.kind,
                    recovery: bailout.recovery,
                    live,
                });
            }
        }
        let bailouts = self
            .nodes
            .iter()
            .flat_map(|node| node.bailouts.iter().cloned())
            .collect();
        Ok(GraphPlan {
            code: self.code,
            nodes: self.nodes,
            inputs: self.inputs,
            result,
            result_kind,
            bailouts,
            result_node,
        })
    }
}

fn set_value(machine: &mut Machine, location: Location, value: ExitValue) -> Result<(), PlanError> {
    match (location, value) {
        (Location::Gpr(register), ExitValue::Int32(value)) => {
            machine.set_u64(register, u64::from(value as u32));
        }
        (Location::Gpr(register), ExitValue::Int52(value)) => {
            machine.set_u64(register, value as u64);
        }
        (Location::Fpr(register), ExitValue::Double(value)) => machine.set_f64(register, value),
        _ => {
            return Err(PlanError::BadLocation {
                kind: value.kind(),
                location,
            });
        }
    }
    Ok(())
}

/// A hot loop that carries one Int32, one Int52 and one double accumulator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixedLoopPlan {
    pub code: Vec<Instruction>,
    pub iterations: u32,
    pub int32: Location,
    pub int52: Location,
    pub double: Location,
    pub bailouts: Vec<BailoutEdge>,
}

/// Result of one mixed hot-loop run.
#[derive(Clone, Debug)]
pub struct MixedLoopRun {
    pub outcome: RunOutcome,
    pub int32: Option<i32>,
    pub int52: Option<i64>,
    pub double: Option<f64>,
    pub bailout: Option<BailoutEdge>,
    pub recovered: Vec<(usize, ExitValue)>,
}

impl MixedLoopPlan {
    /// Build a counted loop with the three accumulator lanes.
    pub fn new(iterations: u32, int32_start: i32, int52_start: i64) -> Self {
        let counter = Gpr(0);
        let limit = Gpr(1);
        let one = Gpr(2);
        let int32 = Gpr(3);
        let int52 = Gpr(4);
        let step52 = Gpr(5);
        let scratch = Gpr(6);
        let double = Fpr(0);
        let half = Fpr(1);
        let code = vec![
            Instruction::MovImm32 {
                dst: counter,
                value: 0,
            },
            Instruction::MovImm32 {
                dst: limit,
                value: iterations,
            },
            Instruction::MovImm32 { dst: one, value: 1 },
            Instruction::MovImm32 {
                dst: int32,
                value: int32_start as u32,
            },
            Instruction::MovImm64 {
                dst: int52,
                value: int52_start as u64,
            },
            Instruction::MovImm64 {
                dst: step52,
                value: 1u64 << 32,
            },
            Instruction::MovImm64 {
                dst: scratch,
                value: 0.5_f64.to_bits(),
            },
            Instruction::FmovZero { dst: double },
            Instruction::FmovFromGpr {
                dst: half,
                src: scratch,
            },
            Instruction::Label(0),
            Instruction::Cmp32 {
                lhs: counter,
                rhs: limit,
            },
            Instruction::Bcond {
                condition: super::Condition::Ge,
                target: 1,
            },
            Instruction::Add32 {
                dst: int32,
                lhs: int32,
                rhs: one,
            },
            Instruction::BailoutIf(super::BailoutPlan {
                kind: BailoutKind::Overflow,
                condition: super::Condition::Vs,
                recovery: Recovery::None,
            }),
            Instruction::Add64 {
                dst: int52,
                lhs: int52,
                rhs: step52,
            },
            Instruction::BailoutIf(super::BailoutPlan {
                kind: BailoutKind::Int52Overflow,
                condition: super::Condition::Vs,
                recovery: Recovery::None,
            }),
            Instruction::Fadd {
                dst: double,
                lhs: double,
                rhs: half,
            },
            Instruction::Add32 {
                dst: counter,
                lhs: counter,
                rhs: one,
            },
            Instruction::B { target: 0 },
            Instruction::Label(1),
        ];
        let live = vec![
            LiveValue {
                node: 0,
                kind: NumericKind::Int32,
                location: Location::Gpr(counter),
            },
            LiveValue {
                node: 1,
                kind: NumericKind::Int32,
                location: Location::Gpr(int32),
            },
            LiveValue {
                node: 2,
                kind: NumericKind::Int52,
                location: Location::Gpr(int52),
            },
            LiveValue {
                node: 3,
                kind: NumericKind::Double,
                location: Location::Fpr(double),
            },
        ];
        let bailouts = vec![
            BailoutEdge {
                node: 0,
                instruction: 13,
                kind: BailoutKind::Overflow,
                recovery: Recovery::None,
                live: live.clone(),
            },
            BailoutEdge {
                node: 1,
                instruction: 15,
                kind: BailoutKind::Int52Overflow,
                recovery: Recovery::None,
                live,
            },
        ];
        Self {
            code,
            iterations,
            int32: Location::Gpr(int32),
            int52: Location::Gpr(int52),
            double: Location::Fpr(double),
            bailouts,
        }
    }

    pub fn run(&self) -> Result<MixedLoopRun, PlanError> {
        let mut machine = Machine::new();
        let outcome = machine.run(&self.code).map_err(PlanError::Machine)?;
        match outcome {
            RunOutcome::Completed => Ok(MixedLoopRun {
                outcome,
                int32: Some(read_value(&machine, self.int32, NumericKind::Int32)?.into_int32()),
                int52: Some(read_value(&machine, self.int52, NumericKind::Int52)?.into_int52()),
                double: Some(read_value(&machine, self.double, NumericKind::Double)?.into_double()),
                bailout: None,
                recovered: Vec::new(),
            }),
            RunOutcome::Bailed(kind) => {
                let pc = machine.bailout_pc.unwrap_or(usize::MAX);
                let edge = self
                    .bailouts
                    .iter()
                    .find(|edge| edge.instruction == pc && edge.kind == kind)
                    .cloned();
                let mut recovered = Vec::new();
                if let Some(edge) = &edge {
                    for live in &edge.live {
                        recovered
                            .push((live.node, read_value(&machine, live.location, live.kind)?));
                    }
                }
                Ok(MixedLoopRun {
                    outcome,
                    int32: None,
                    int52: None,
                    double: None,
                    bailout: edge,
                    recovered,
                })
            }
        }
    }

    pub fn encode(&self) -> Result<EncodedProgram, EncodeError> {
        encode(&self.code)
    }
}

impl ExitValue {
    fn into_int32(self) -> i32 {
        match self {
            Self::Int32(value) => value,
            _ => panic!("expected Int32"),
        }
    }

    fn into_int52(self) -> i64 {
        match self {
            Self::Int52(value) => value,
            _ => panic!("expected Int52"),
        }
    }

    fn into_double(self) -> f64 {
        match self {
            Self::Double(value) => value,
            _ => panic!("expected Double"),
        }
    }
}

fn read_value(
    machine: &Machine,
    location: Location,
    kind: NumericKind,
) -> Result<ExitValue, PlanError> {
    Ok(match (location, kind) {
        (Location::Gpr(register), NumericKind::Int32) => {
            ExitValue::Int32(machine.u64(register) as u32 as i32)
        }
        (Location::Gpr(register), NumericKind::Int52) => {
            ExitValue::Int52(machine.u64(register) as i64)
        }
        (Location::Fpr(register), NumericKind::Double) => ExitValue::Double(machine.f64(register)),
        _ => return Err(PlanError::BadLocation { kind, location }),
    })
}
