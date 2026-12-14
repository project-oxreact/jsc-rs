// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Pure reference evaluator for Stage 8 [`SsaGraph`] IR with checked OSR exit
//! materialization.
//!
//! Used for differential testing of pre-pass (`original_graph`) vs post-pass
//! (`transformed_graph`) DFG IR against the real bytecode interpreter and
//! bounded native JavaScriptCore runs. Allocates no executable memory, never
//! modifies the interpreter or GC heap, and enforces an explicit step budget.

use super::arith_mode::{should_check_negative_zero, should_check_overflow};
use super::bitwise::BitOp;
use super::eval_heap::{
    ArrId, CallableBody, EffectEvent, EvalHeap, NativeEffectKind, ObjId, PropertySlot,
};
use super::graph::{ConstantValue, ConvKind, IsPred, RelOp, TypeTestKind};
use super::heap::{ArrayShape, CalleeId, PropertyOffset};
use super::ir::{BlockId, Edge, IrOp, NodeId, NodeOrigin, SsaGraph, UseKind, VReg};
use super::osr::{CompiledDfgPlan, OsrExitTable, SpeculationGuardKind, ValueRecovery};
use super::plan::ExitKind;
use super::predict::double_is_int52;
use super::shifts::ShiftOp;
use crate::baseline::VirtualRegister;
use crate::interpreter::RuntimeValue;
use crate::numeric::{is_negative_zero, pow as js_pow, to_int32, to_uint32};
use crate::values::ValueBits as Word;
use std::collections::BTreeMap;

/// Default step budget for bounded IR evaluation.
pub const DEFAULT_EVAL_STEP_BUDGET: usize = 100_000;

/// Maximum nested call depth for bounded re-entrant IR evaluation.
pub const MAX_EVAL_CALL_DEPTH: usize = 32;

/// Canonical quiet NaN bit pattern for `exact_bits_eq`.
const CANONICAL_NAN_BITS: u64 = f64::NAN.to_bits();

/// Value representation for pure DFG IR evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalValue {
    /// Exact 32-bit signed integer (`JSValue::isInt32`).
    Int32(i32),
    /// IEEE-754 double stored as raw `f64::to_bits()` (preserves `-0.0` vs `+0.0`).
    Double(u64),
    Boolean(bool),
    Null,
    Undefined,
    /// Signed 64-bit BigInt value for differential tests.
    BigInt(i64),
    String(String),
    Symbol,
    /// Deterministic heap object reference (`EvalHeap::objects`).
    Object(ObjId),
    /// Deterministic heap array reference (`EvalHeap::arrays`).
    Array(ArrId),
    /// Deterministic callable function handle (`EvalHeap::callables`).
    Function(CalleeId),
    /// Internal dense-array hole sentinel (never exposed as a JS result).
    Hole,
    Other,
}

impl EvalValue {
    /// Construct a JS number matching JSC's `jsNumber(double)`: exact `i32`
    /// values (excluding `-0.0`) normalize to [`Self::Int32`]; all other
    /// doubles stay [`Self::Double`] with exact bit pattern preserved.
    #[must_use]
    pub fn from_js_number(x: f64) -> Self {
        if x.is_nan() {
            return Self::Double(CANONICAL_NAN_BITS);
        }
        if is_negative_zero(x) {
            return Self::Double((-0.0_f64).to_bits());
        }
        if x.is_finite() && x.fract() == 0.0 && x >= (i32::MIN as f64) && x <= (i32::MAX as f64) {
            return Self::Int32(x as i32);
        }
        Self::Double(x.to_bits())
    }

    /// Construct from a frozen IR [`ConstantValue`].
    #[must_use]
    pub fn from_constant(cv: ConstantValue) -> Self {
        match cv {
            ConstantValue::Int32(i) => Self::Int32(i),
            ConstantValue::Double(bits) => {
                let d = f64::from_bits(bits);
                if d.is_nan() {
                    Self::Double(CANONICAL_NAN_BITS)
                } else {
                    Self::Double(bits)
                }
            }
            ConstantValue::Boolean(b) => Self::Boolean(b),
            ConstantValue::Null => Self::Null,
            ConstantValue::Undefined => Self::Undefined,
            ConstantValue::BigInt(Some(n)) => Self::BigInt(n),
            ConstantValue::BigInt(None) | ConstantValue::Other => Self::Other,
            ConstantValue::String => Self::String(String::new()),
            ConstantValue::Symbol => Self::Symbol,
        }
    }

    /// Convert a live interpreter [`RuntimeValue`] into an [`EvalValue`].
    #[must_use]
    pub fn from_runtime(value: &RuntimeValue) -> Self {
        Self::for_tier(value).unwrap_or(Self::Other)
    }

    /// Convert a live interpreter [`RuntimeValue`] when the optimizing tier can
    /// represent it exactly. Heap objects, ropes and symbols return `None`, so
    /// the caller can fall back to the interpreter without partially writing a
    /// speculative frame.
    #[must_use]
    pub fn for_tier(value: &RuntimeValue) -> Option<Self> {
        match value {
            RuntimeValue::Scalar(word) => {
                if let Some(i) = word.as_i32() {
                    Some(Self::Int32(i))
                } else if let Some(d) = word.as_double() {
                    Some(Self::from_js_number(d))
                } else if let Some(b) = word.as_bool() {
                    Some(Self::Boolean(b))
                } else if word.is_null() {
                    Some(Self::Null)
                } else if word.is_undefined() {
                    Some(Self::Undefined)
                } else {
                    None
                }
            }
            RuntimeValue::String(text) => String::from_utf16(text).ok().map(Self::String),
            RuntimeValue::BigInt(bi) => bi.to_i64().map(Self::BigInt),
            RuntimeValue::Object(_)
            | RuntimeValue::Rope(_)
            | RuntimeValue::Symbol(_)
            | RuntimeValue::RegExp { .. } => None,
        }
    }

    /// Convert an exactly representable [`EvalValue`] back into the VM's value
    /// representation for an OSR resume or a returned completion.
    #[must_use]
    pub fn to_runtime(&self) -> Option<RuntimeValue> {
        Some(match self {
            Self::Int32(i) => RuntimeValue::from(Word::from_i32(*i)),
            Self::Double(bits) => {
                RuntimeValue::from(Word::from_number_purified(f64::from_bits(*bits)))
            }
            Self::Boolean(b) => RuntimeValue::from(Word::from_bool(*b)),
            Self::Null => RuntimeValue::from(Word::NULL),
            Self::Undefined => RuntimeValue::from(Word::UNDEFINED),
            Self::String(text) => {
                RuntimeValue::String(text.encode_utf16().collect::<Vec<u16>>().into())
            }
            Self::BigInt(n) => RuntimeValue::BigInt(std::sync::Arc::new((*n).into())),
            Self::Symbol
            | Self::Object(_)
            | Self::Array(_)
            | Self::Function(_)
            | Self::Hole
            | Self::Other => return None,
        })
    }

    /// Exact semantic + IEEE-754 bit equality (`-0.0 != +0.0`, all NaNs equal,
    /// `Int32(n) == Double(n as f64)` unless `-0.0`).
    #[must_use]
    pub fn exact_bits_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int32(a), Self::Int32(b)) => a == b,
            (Self::Double(a), Self::Double(b)) => {
                let fa = f64::from_bits(*a);
                let fb = f64::from_bits(*b);
                if fa.is_nan() && fb.is_nan() {
                    true
                } else {
                    *a == *b
                }
            }
            (Self::Int32(a), Self::Double(b)) | (Self::Double(b), Self::Int32(a)) => {
                let fb = f64::from_bits(*b);
                !is_negative_zero(fb) && (*a as f64).to_bits() == *b
            }
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Null, Self::Null)
            | (Self::Undefined, Self::Undefined)
            | (Self::Symbol, Self::Symbol)
            | (Self::Hole, Self::Hole)
            | (Self::Other, Self::Other) => true,
            (Self::BigInt(a), Self::BigInt(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => a == b,
            (Self::Function(a), Self::Function(b)) => a == b,
            _ => false,
        }
    }

    /// Whether this value is `-0.0`.
    #[must_use]
    pub const fn is_neg_zero(&self) -> bool {
        matches!(self, Self::Double(bits) if *bits == (-0.0_f64).to_bits())
    }

    /// Numeric `f64` when this value is `Int32` or `Double`.
    #[must_use]
    pub const fn as_number(&self) -> Option<f64> {
        match *self {
            Self::Int32(i) => Some(i as f64),
            Self::Double(bits) => Some(f64::from_bits(bits)),
            _ => None,
        }
    }

    /// JS `ToNumber` for primitive values (errors on BigInt / Symbol).
    pub fn to_number(&self) -> Result<f64, &'static str> {
        match self {
            Self::Int32(i) => Ok(*i as f64),
            Self::Double(bits) => Ok(f64::from_bits(*bits)),
            Self::Boolean(b) => Ok(if *b { 1.0 } else { 0.0 }),
            Self::Null => Ok(0.0),
            Self::Undefined => Ok(f64::NAN),
            Self::String(s) => Ok(RuntimeValue::text(s).to_number()),
            Self::BigInt(_) => Err("Cannot convert a BigInt value to a number"),
            Self::Symbol => Err("Cannot convert a Symbol value to a number"),
            Self::Object(_) | Self::Array(_) | Self::Function(_) | Self::Hole | Self::Other => {
                Ok(f64::NAN)
            }
        }
    }

    /// JS `ToBoolean`.
    #[must_use]
    pub fn to_boolean(&self) -> bool {
        match self {
            Self::Int32(i) => *i != 0,
            Self::Double(bits) => {
                let d = f64::from_bits(*bits);
                d != 0.0 && !d.is_nan()
            }
            Self::Boolean(b) => *b,
            Self::Null | Self::Undefined | Self::Hole => false,
            Self::BigInt(n) => *n != 0,
            Self::String(s) => !s.is_empty(),
            Self::Symbol | Self::Object(_) | Self::Array(_) | Self::Function(_) | Self::Other => {
                true
            }
        }
    }

    /// JS `ToString` for primitive values.
    pub fn to_js_string(&self) -> Result<String, &'static str> {
        match self {
            Self::Int32(i) => Ok(i.to_string()),
            Self::Double(bits) => Ok(RuntimeValue::Scalar(Word::from_number_purified(
                f64::from_bits(*bits),
            ))
            .to_string()),
            Self::Boolean(b) => Ok(if *b { "true" } else { "false" }.to_string()),
            Self::Null => Ok("null".to_string()),
            Self::Undefined | Self::Hole => Ok("undefined".to_string()),
            Self::BigInt(n) => Ok(n.to_string()),
            Self::String(s) => Ok(s.clone()),
            Self::Symbol => Err("Cannot convert a Symbol value to a string"),
            Self::Function(_) => Ok("function() {}".to_string()),
            Self::Object(_) | Self::Array(_) | Self::Other => Ok("[object Object]".to_string()),
        }
    }

    /// JS `typeof` result string.
    #[must_use]
    pub const fn js_typeof(&self) -> &'static str {
        match self {
            Self::Int32(_) | Self::Double(_) => "number",
            Self::Boolean(_) => "boolean",
            Self::Null | Self::Object(_) | Self::Array(_) | Self::Other => "object",
            Self::Undefined | Self::Hole => "undefined",
            Self::BigInt(_) => "bigint",
            Self::String(_) => "string",
            Self::Symbol => "symbol",
            Self::Function(_) => "function",
        }
    }
}

/// Materialized OSR exit event produced when a speculative guard fails during
/// DFG IR evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsrExitEvent {
    pub node: NodeId,
    pub block: BlockId,
    pub origin: NodeOrigin,
    pub exit_kind: ExitKind,
    pub guard: SpeculationGuardKind,
    /// Reconstructed live interpreter virtual registers valid at `origin.for_exit`.
    pub recovered_frame: Vec<(VReg, EvalValue)>,
}

/// Terminal outcome of [`evaluate_ssa_graph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalOutcome {
    Returned(EvalValue),
    Thrown(EvalValue),
    OsrExit(OsrExitEvent),
    RuntimeError(&'static str),
    BudgetExceeded { steps: usize },
    UnsupportedOp { node: NodeId },
}

/// Execution trace produced by [`evaluate_ssa_graph`] and
/// [`evaluate_ssa_graph_with_heap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalTrace {
    pub blocks_visited: Vec<BlockId>,
    pub steps: usize,
    /// Exact interpreter-equivalent VM instructions accounted from block
    /// `bytecode_offsets` (excluding net-zero `op_loop_hint` instructions).
    pub vm_fuel: usize,
    /// Bytecode PC at which exact VM fuel was exhausted, when applicable.
    pub budget_exceeded_pc: Option<usize>,
    pub checks_passed: usize,
    pub effects: Vec<EffectEvent>,
    pub outcome: EvalOutcome,
}

/// Convenience wrapper evaluating `plan.transformed_graph` with its validated
/// `plan.osr_table` against an empty heap.
#[must_use]
pub fn evaluate_compiled_plan(
    plan: &CompiledDfgPlan,
    args: &[EvalValue],
    step_budget: usize,
) -> EvalTrace {
    let mut heap = EvalHeap::new();
    evaluate_compiled_plan_with_heap(plan, args, &mut heap, step_budget)
}

/// Evaluate `plan.transformed_graph` with its validated `plan.osr_table` against
/// a caller-supplied deterministic [`EvalHeap`].
#[must_use]
pub fn evaluate_compiled_plan_with_heap(
    plan: &CompiledDfgPlan,
    args: &[EvalValue],
    heap: &mut EvalHeap,
    step_budget: usize,
) -> EvalTrace {
    evaluate_ssa_graph_with_heap(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        args,
        heap,
        step_budget,
    )
}

/// Evaluate an [`SsaGraph`] with incoming formal arguments `args` (`this` is
/// `Undefined`) against an empty heap.
#[must_use]
pub fn evaluate_ssa_graph(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    args: &[EvalValue],
    step_budget: usize,
) -> EvalTrace {
    let mut heap = EvalHeap::new();
    evaluate_ssa_graph_with_heap(graph, osr_table, args, &mut heap, step_budget)
}

/// Evaluate an [`SsaGraph`] with incoming formal arguments `args` against a
/// deterministic [`EvalHeap`], recording all observable [`EffectEvent`]s.
#[must_use]
pub fn evaluate_ssa_graph_with_heap(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    args: &[EvalValue],
    heap: &mut EvalHeap,
    step_budget: usize,
) -> EvalTrace {
    evaluate_inner(
        graph,
        osr_table,
        &EvalValue::Undefined,
        args,
        heap,
        step_budget,
        None,
        0,
        BlockId(0),
        None,
        &[],
    )
}

/// Evaluate an [`SsaGraph`] with an explicit `receiver` (`this`) and `args`
/// against a deterministic [`EvalHeap`].
#[must_use]
pub fn evaluate_ssa_graph_with_receiver_and_heap(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    receiver: &EvalValue,
    args: &[EvalValue],
    heap: &mut EvalHeap,
    step_budget: usize,
) -> EvalTrace {
    evaluate_inner(
        graph,
        osr_table,
        receiver,
        args,
        heap,
        step_budget,
        None,
        0,
        BlockId(0),
        None,
        &[],
    )
}

/// Evaluate an [`SsaGraph`] from an explicit loop header or entry block,
/// seeding the live virtual registers observed by the interpreter.
///
/// The DFG tier uses this for loop OSR: the graph starts at the loop header
/// rather than block zero, and every register the loop can read before
/// redefining it is supplied by `registers`. Seed values for `Phi` nodes in
/// `start_block` enter the phi pending map, while other definitions seed the
/// SSA value arena, so the evaluator never reads an unexecuted predecessor.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_ssa_graph_from_block_with_registers(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    start_block: BlockId,
    receiver: &EvalValue,
    args: &[EvalValue],
    registers: &[(VReg, EvalValue)],
    heap: &mut EvalHeap,
    step_budget: usize,
) -> EvalTrace {
    evaluate_inner(
        graph,
        osr_table,
        receiver,
        args,
        heap,
        step_budget,
        None,
        0,
        start_block,
        None,
        registers,
    )
}

/// Evaluate an [`SsaGraph`] while enforcing exact interpreter-equivalent VM
/// instruction fuel (`vm_fuel_budget`) tracked from each block's decoded
/// `bytecode_offsets`.
///
/// Used by the DFG execution tier so LICM, check elimination, strength
/// reduction, and branch folding preserve exact VM instruction budgets across
/// normal returns, OSR exits, and `BudgetExceeded` stops.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_ssa_graph_with_exact_fuel(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    start_block: BlockId,
    start_pc: Option<usize>,
    receiver: &EvalValue,
    args: &[EvalValue],
    registers: &[(VReg, EvalValue)],
    heap: &mut EvalHeap,
    vm_fuel_budget: usize,
) -> EvalTrace {
    let has_bytecode_fuel = graph.blocks.iter().any(|b| !b.bytecode_offsets.is_empty());
    let (step_budget, exact_limit) = if has_bytecode_fuel {
        (
            vm_fuel_budget.saturating_mul(16).max(1_024),
            Some(vm_fuel_budget),
        )
    } else {
        (vm_fuel_budget, None)
    };
    evaluate_inner(
        graph,
        osr_table,
        receiver,
        args,
        heap,
        step_budget,
        exact_limit,
        0,
        start_block,
        start_pc,
        registers,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_inner(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    receiver: &EvalValue,
    args: &[EvalValue],
    heap: &mut EvalHeap,
    step_budget: usize,
    vm_fuel_budget: Option<usize>,
    call_depth: usize,
    start_block: BlockId,
    start_pc: Option<usize>,
    registers: &[(VReg, EvalValue)],
) -> EvalTrace {
    let mut blocks_visited = Vec::new();
    let mut steps = 0usize;
    let mut vm_fuel = 0usize;
    let mut budget_exceeded_pc: Option<usize> = None;
    let mut checks_passed = 0usize;
    let mut effects = Vec::new();

    if call_depth > MAX_EVAL_CALL_DEPTH {
        return EvalTrace {
            blocks_visited,
            steps,
            vm_fuel,
            budget_exceeded_pc,
            checks_passed,
            effects,
            outcome: EvalOutcome::BudgetExceeded { steps },
        };
    }

    if graph.blocks.is_empty() {
        return EvalTrace {
            blocks_visited,
            steps,
            vm_fuel,
            budget_exceeded_pc,
            checks_passed,
            effects,
            outcome: EvalOutcome::Returned(EvalValue::Undefined),
        };
    }

    if start_block.index() >= graph.blocks.len() {
        return EvalTrace {
            blocks_visited,
            steps,
            vm_fuel,
            budget_exceeded_pc,
            checks_passed,
            effects,
            outcome: EvalOutcome::RuntimeError("start block is outside the graph"),
        };
    }

    let mut node_values: Vec<Option<EvalValue>> = vec![None; graph.nodes.len()];
    let mut phi_pending: BTreeMap<NodeId, EvalValue> = BTreeMap::new();
    if !registers.is_empty() {
        let mut seeds: BTreeMap<i32, &EvalValue> = BTreeMap::new();
        for (vreg, value) in registers {
            seeds.insert(vreg.offset(), value);
        }
        // Seed entry Phis in `start_block` directly from the live interpreter
        // register for each Phi's `def_vreg`.
        for &nid in &graph.blocks[start_block.index()].nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            if matches!(node.op, IrOp::Phi { .. })
                && let Some(vreg) = node.def_vreg
                && let Some(value) = seeds.get(&vreg.offset())
            {
                phi_pending.insert(node.id, (*value).clone());
            }
        }
        // Seed strictly dominating SSA nodes from the exact live VReg
        // availability map at `start_block` entry (honoring `mov_aliases` and
        // later overwrites), never from a stale overwritten `def_vreg`.
        let entry_avail = super::osr::availability_at_block_entry(graph, start_block);
        for &(vreg, rec) in entry_avail.values() {
            let ValueRecovery::NodeValue(nid) = rec else {
                continue;
            };
            let Some(value) = seeds.get(&vreg.offset()) else {
                continue;
            };
            let mut cur = nid;
            for _ in 0..16 {
                let node = graph.node(cur);
                if !node.alive {
                    break;
                }
                if !matches!(node.op, IrOp::JSConstant(_) | IrOp::GetArgument { .. })
                    && node_values[cur.index()].is_none()
                {
                    node_values[cur.index()] = Some((*value).clone());
                }
                if let IrOp::Identity(edge) = node.op {
                    cur = edge.node;
                } else {
                    break;
                }
            }
        }
    }
    if start_block != BlockId(0)
        && let Err(event) = seed_dominating_hoisted_nodes(
            graph,
            start_block,
            receiver,
            args,
            registers,
            heap,
            &mut node_values,
            &mut checks_passed,
            &mut effects,
        )
    {
        return EvalTrace {
            blocks_visited,
            steps,
            vm_fuel,
            budget_exceeded_pc,
            checks_passed,
            effects,
            outcome: EvalOutcome::OsrExit(event),
        };
    }
    let mut current_block = start_block;
    let mut first_block = true;

    loop {
        blocks_visited.push(current_block);
        let blk = &graph.blocks[current_block.index()];
        let mut next_block: Option<BlockId> = None;
        let mut offset_idx = if first_block {
            first_block = false;
            if let Some(osr_pc) = start_pc {
                blk.bytecode_offsets
                    .iter()
                    .position(|&off| off >= osr_pc)
                    .unwrap_or(blk.bytecode_offsets.len())
            } else {
                0
            }
        } else {
            0
        };

        for &nid in &blk.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            if !matches!(node.op, IrOp::Phi { .. } | IrOp::Upsilon { .. }) {
                let target_off = node.origin.for_exit.0;
                while offset_idx < blk.bytecode_offsets.len()
                    && blk.bytecode_offsets[offset_idx] < target_off
                {
                    let off = blk.bytecode_offsets[offset_idx];
                    if let Some(limit) = vm_fuel_budget
                        && vm_fuel >= limit
                    {
                        budget_exceeded_pc = Some(off);
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::BudgetExceeded { steps },
                        };
                    }
                    vm_fuel += 1;
                    offset_idx += 1;
                }
                if matches!(node.op, IrOp::LoopHint)
                    && let Some(limit) = vm_fuel_budget
                    && vm_fuel >= limit
                {
                    budget_exceeded_pc = Some(node.origin.semantic.0);
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        vm_fuel,
                        budget_exceeded_pc,
                        checks_passed,
                        effects,
                        outcome: EvalOutcome::BudgetExceeded { steps },
                    };
                }
            }
            steps += 1;
            if steps > step_budget {
                return EvalTrace {
                    blocks_visited,
                    steps,
                    vm_fuel,
                    budget_exceeded_pc,
                    checks_passed,
                    effects,
                    outcome: EvalOutcome::BudgetExceeded { steps },
                };
            }

            // 1. Check all operand edge UseKind speculations before executing.
            if start_block != BlockId(0) {
                let mut missing_osr_operand = false;
                node.op.for_each_edge(|edge| {
                    if node_values[edge.node.index()].is_none() {
                        missing_osr_operand = true;
                    }
                });
                if missing_osr_operand {
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        vm_fuel,
                        budget_exceeded_pc,
                        checks_passed,
                        effects,
                        outcome: EvalOutcome::RuntimeError("unseeded dominating node at OSR entry"),
                    };
                }
            }
            let mut failed_edge: Option<Edge> = None;
            node.op.for_each_edge(|edge| {
                if failed_edge.is_some() {
                    return;
                }
                if !matches!(edge.use_kind, UseKind::Untyped | UseKind::KnownInt32) {
                    let val = node_values[edge.node.index()]
                        .as_ref()
                        .unwrap_or(&EvalValue::Undefined);
                    if !matches_use_kind(val, edge.use_kind) {
                        failed_edge = Some(edge);
                    } else {
                        checks_passed += 1;
                    }
                }
            });
            if let Some(edge) = failed_edge {
                let guard = SpeculationGuardKind::UseKindCheck {
                    edge: edge.node,
                    expected: edge.use_kind,
                };
                effects.push(EffectEvent::GuardFailed {
                    node: nid,
                    origin: node.origin.semantic,
                    exit_kind: ExitKind::BadType,
                });
                let event = build_exit_event(
                    nid,
                    current_block,
                    node.origin,
                    ExitKind::BadType,
                    guard,
                    osr_table,
                    &node_values,
                    receiver,
                    args,
                );
                return EvalTrace {
                    blocks_visited,
                    steps,
                    vm_fuel,
                    budget_exceeded_pc,
                    checks_passed,
                    effects,
                    outcome: EvalOutcome::OsrExit(event),
                };
            }

            // Helper closure to fetch already-computed operand values.
            let get = |e: Edge| -> &EvalValue {
                node_values[e.node.index()]
                    .as_ref()
                    .unwrap_or(&EvalValue::Undefined)
            };

            // 2. Execute node operation.
            let produced: Option<EvalValue> = match node.op.clone() {
                IrOp::GetArgument { vreg } => Some(read_argument(vreg, receiver, args)),
                IrOp::JSConstant(cv) => Some(EvalValue::from_constant(cv)),
                IrOp::Phi { .. } => Some(phi_pending.remove(&nid).unwrap_or(EvalValue::Undefined)),
                IrOp::Upsilon { value, phi } => {
                    phi_pending.insert(phi, get(value).clone());
                    None
                }
                IrOp::Identity(e) => Some(get(e).clone()),
                IrOp::Check(_) | IrOp::LoopHint => None,

                // --- Binary arithmetic ---
                IrOp::ArithAdd(l, r) => {
                    match eval_arith_add(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueAdd(l, r) => match eval_value_add(get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ArithSub(l, r) => {
                    match eval_arith_sub(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueSub(l, r) => match eval_value_sub(get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ArithMul(l, r) => {
                    match eval_arith_mul(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueMul(l, r) => match eval_value_mul(get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ArithDiv(l, r) => {
                    match eval_arith_div(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueDiv(l, r) => match eval_value_div(get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ArithMod(l, r) => {
                    match eval_arith_mod(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueMod(l, r) => match eval_value_mod(get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ValuePow(l, r) | IrOp::ArithPow(l, r) => match eval_value_pow(get(l), get(r))
                {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },

                // --- Unary arithmetic ---
                IrOp::ArithNegate(e) => {
                    match eval_arith_negate(get(e), e.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                kind,
                                guard,
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::ValueNegate(e) => match eval_value_negate(get(e)) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::Inc(e) => match eval_inc_dec(get(e), 1) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::Dec(e) => match eval_inc_dec(get(e), -1) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },

                // --- Bitwise & shifts ---
                IrOp::ArithBitNot(e) => match get(e).to_number() {
                    Ok(n) => Some(EvalValue::Int32(!to_int32(n))),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ValueBitNot(e) => match get(e) {
                    EvalValue::BigInt(n) => Some(EvalValue::BigInt(!n)),
                    other => match other.to_number() {
                        Ok(n) => Some(EvalValue::Int32(!to_int32(n))),
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    },
                },
                IrOp::ArithBitwise(op, l, r) | IrOp::ValueBitwise(op, l, r) => {
                    match eval_bitwise(op, get(l), get(r)) {
                        Ok(v) => Some(v),
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    }
                }
                IrOp::ArithShift(op, l, r) | IrOp::ValueShift(op, l, r) => {
                    match eval_shift(op, get(l), get(r)) {
                        Ok(v) => Some(v),
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    }
                }
                IrOp::UInt32ToNumber(e) => {
                    let n = match get(e).to_number() {
                        Ok(n) => n,
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    };
                    let u = to_uint32(n);
                    if u <= i32::MAX as u32 {
                        Some(EvalValue::Int32(u as i32))
                    } else if should_check_overflow(node.arith_mode) {
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::Overflow,
                            SpeculationGuardKind::Int32Overflow,
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    } else {
                        Some(EvalValue::Double((u as f64).to_bits()))
                    }
                }

                // --- Logical & comparisons ---
                IrOp::LogicalNot(e) => Some(EvalValue::Boolean(!get(e).to_boolean())),
                IrOp::CompareStrictEq(l, r) => Some(EvalValue::Boolean(strict_eq(get(l), get(r)))),
                IrOp::CompareEq(l, r) => Some(EvalValue::Boolean(loose_eq(get(l), get(r)))),
                IrOp::CompareEqNull(e) => Some(EvalValue::Boolean(matches!(
                    get(e),
                    EvalValue::Null | EvalValue::Undefined
                ))),
                IrOp::CompareRel(op, l, r) => match eval_rel(op, get(l), get(r)) {
                    Ok(b) => Some(EvalValue::Boolean(b)),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::CompareBelow(l, r) => {
                    let a = get(l).to_number().unwrap_or(0.0);
                    let b = get(r).to_number().unwrap_or(0.0);
                    Some(EvalValue::Boolean(to_uint32(a) < to_uint32(b)))
                }
                IrOp::CompareBelowEq(l, r) => {
                    let a = get(l).to_number().unwrap_or(0.0);
                    let b = get(r).to_number().unwrap_or(0.0);
                    Some(EvalValue::Boolean(to_uint32(a) <= to_uint32(b)))
                }

                // --- Type tests & conversions ---
                IrOp::TypeTest(kind, e) => {
                    let v = get(e);
                    let b = match kind {
                        TypeTestKind::IsUndefinedOrNull => {
                            matches!(v, EvalValue::Undefined | EvalValue::Null)
                        }
                        TypeTestKind::IsBoolean => matches!(v, EvalValue::Boolean(_)),
                        TypeTestKind::IsNumber => {
                            matches!(v, EvalValue::Int32(_) | EvalValue::Double(_))
                        }
                        TypeTestKind::IsObject => matches!(
                            v,
                            EvalValue::Object(_)
                                | EvalValue::Array(_)
                                | EvalValue::Function(_)
                                | EvalValue::Other
                        ),
                    };
                    Some(EvalValue::Boolean(b))
                }
                IrOp::Pred(pred, e) => {
                    let b = match pred {
                        IsPred::IsEmpty => false,
                        IsPred::IsCallable => matches!(get(e), EvalValue::Function(_)),
                    };
                    Some(EvalValue::Boolean(b))
                }
                IrOp::ToNumber(e) => match get(e).to_number() {
                    Ok(n) => Some(EvalValue::from_js_number(n)),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ToNumeric(e) => match get(e) {
                    EvalValue::BigInt(n) => Some(EvalValue::BigInt(*n)),
                    other => match other.to_number() {
                        Ok(n) => Some(EvalValue::from_js_number(n)),
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    },
                },
                IrOp::ToString(e) => match get(e).to_js_string() {
                    Ok(s) => Some(EvalValue::String(s)),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::TypeOf(e) => Some(EvalValue::String(get(e).js_typeof().to_string())),
                IrOp::ToPrimitive(kind, e) => match kind {
                    ConvKind::ToPrimitive => Some(get(e).clone()),
                    ConvKind::ToPropertyKey => match get(e) {
                        EvalValue::Symbol => Some(EvalValue::Symbol),
                        other => match other.to_js_string() {
                            Ok(s) => Some(EvalValue::String(s)),
                            Err(msg) => {
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::RuntimeError(msg),
                                };
                            }
                        },
                    },
                },
                IrOp::ToPropKeyOrNumber(e) => match get(e) {
                    EvalValue::Int32(_) | EvalValue::Double(_) | EvalValue::Symbol => {
                        Some(get(e).clone())
                    }
                    other => match other.to_js_string() {
                        Ok(s) => Some(EvalValue::String(s)),
                        Err(msg) => {
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    },
                },

                // --- Terminators ---
                IrOp::Jump { target } => {
                    while offset_idx < blk.bytecode_offsets.len() {
                        let off = blk.bytecode_offsets[offset_idx];
                        if let Some(limit) = vm_fuel_budget
                            && vm_fuel >= limit
                        {
                            budget_exceeded_pc = Some(off);
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                        vm_fuel += 1;
                        offset_idx += 1;
                    }
                    next_block = Some(target);
                    break;
                }
                IrOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } => {
                    while offset_idx < blk.bytecode_offsets.len() {
                        let off = blk.bytecode_offsets[offset_idx];
                        if let Some(limit) = vm_fuel_budget
                            && vm_fuel >= limit
                        {
                            budget_exceeded_pc = Some(off);
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                        vm_fuel += 1;
                        offset_idx += 1;
                    }
                    next_block = Some(if get(condition).to_boolean() {
                        taken
                    } else {
                        not_taken
                    });
                    break;
                }
                IrOp::Return(e) => {
                    while offset_idx < blk.bytecode_offsets.len() {
                        let off = blk.bytecode_offsets[offset_idx];
                        if let Some(limit) = vm_fuel_budget
                            && vm_fuel >= limit
                        {
                            budget_exceeded_pc = Some(off);
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                        vm_fuel += 1;
                        offset_idx += 1;
                    }
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        vm_fuel,
                        budget_exceeded_pc,
                        checks_passed,
                        effects,
                        outcome: EvalOutcome::Returned(get(e).clone()),
                    };
                }
                IrOp::Throw(e) | IrOp::ThrowStaticError { message: e, .. } => {
                    if offset_idx < blk.bytecode_offsets.len()
                        && blk.bytecode_offsets[offset_idx] == node.origin.semantic.0
                    {
                        let off = blk.bytecode_offsets[offset_idx];
                        if let Some(limit) = vm_fuel_budget
                            && vm_fuel >= limit
                        {
                            budget_exceeded_pc = Some(off);
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                        vm_fuel += 1;
                    }
                    let val = get(e).clone();
                    effects.push(EffectEvent::ExceptionThrown {
                        node: nid,
                        value: val.clone(),
                    });
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        vm_fuel,
                        budget_exceeded_pc,
                        checks_passed,
                        effects,
                        outcome: EvalOutcome::Thrown(val),
                    };
                }
                // --- Structure / Prototype / Array / Bounds / Hole / Function Guards ---
                IrOp::CheckStructure {
                    base,
                    expected,
                    prototype_chain,
                } => {
                    let ok = match get(base) {
                        EvalValue::Object(oid) => heap.object(*oid).is_some_and(|obj| {
                            obj.structure == expected
                                && prototype_chain.is_none_or(|c| {
                                    obj.prototype_chain == c
                                        && !heap.invalidated_chains.contains(&c)
                                })
                        }),
                        _ => false,
                    };
                    if ok {
                        checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckStructure",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadCache,
                        });
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::BadCache,
                            SpeculationGuardKind::StructureCheck {
                                base: base.node,
                                expected,
                                prototype_chain,
                            },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                }
                IrOp::CheckArray { base, array_mode } => {
                    let ok = match get(base) {
                        EvalValue::Array(aid) => heap.array(*aid).is_some_and(|arr| {
                            arr.shape == array_mode.shape
                                && (!array_mode.sane_chain || arr.sane_chain)
                        }),
                        _ => false,
                    };
                    if ok {
                        checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckArray",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadIndexingType,
                        });
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::BadIndexingType,
                            SpeculationGuardKind::ArrayCheck {
                                base: base.node,
                                expected: array_mode,
                            },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                }
                IrOp::CheckInBounds { index, length } => {
                    let ok = match (eval_as_array_index(get(index)), get(length)) {
                        (Some(i), EvalValue::Int32(len)) => i >= 0 && i < *len,
                        _ => false,
                    };
                    if ok {
                        checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckInBounds",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::OutOfBounds,
                        });
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::OutOfBounds,
                            SpeculationGuardKind::BoundsCheck {
                                index: index.node,
                                length: length.node,
                            },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                }
                IrOp::CheckNotHole(e) => {
                    if matches!(get(e), EvalValue::Hole) {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::Hole,
                        });
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::Hole,
                            SpeculationGuardKind::HoleCheck { node: nid },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                    checks_passed += 1;
                    effects.push(EffectEvent::GuardPassed {
                        node: nid,
                        origin: node.origin.semantic,
                        guard: "CheckNotHole",
                    });
                    None
                }
                IrOp::CheckFunction { callee, expected } => {
                    if matches!(get(callee), EvalValue::Function(cid) if *cid == expected) {
                        checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckFunction",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadFunction,
                        });
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::BadFunction,
                            SpeculationGuardKind::FunctionCheck {
                                callee: callee.node,
                                expected,
                            },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                }
                // --- Specialized Fixed-Offset Property Access ---
                IrOp::GetByOffset {
                    base,
                    property,
                    offset,
                    structure,
                    prototype_holder,
                } => {
                    let prop_name = graph
                        .property_name(property)
                        .unwrap_or("<unknown>")
                        .to_owned();
                    let found = match get(base) {
                        EvalValue::Object(oid) => {
                            let loaded = if let Some(holder_s) = prototype_holder {
                                load_proto_offset(heap, *oid, holder_s, &prop_name, offset)
                            } else {
                                load_own_offset(heap, *oid, structure, &prop_name, offset)
                            };
                            loaded.map(|v| (*oid, v))
                        }
                        _ => None,
                    };
                    match found {
                        Some((oid, val)) => {
                            effects.push(EffectEvent::PropertyLoad {
                                node: nid,
                                base: oid,
                                property: prop_name,
                                via_offset: true,
                            });
                            Some(val)
                        }
                        None => {
                            // Never fabricate a value if structure/offset invariant was broken.
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadCache,
                                SpeculationGuardKind::StructureCheck {
                                    base: base.node,
                                    expected: structure,
                                    prototype_chain: None,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                IrOp::PutByOffset {
                    base,
                    property,
                    offset,
                    value,
                    structure,
                    transition_to,
                } => {
                    let prop_name = graph
                        .property_name(property)
                        .unwrap_or("<unknown>")
                        .to_owned();
                    let new_val = get(value).clone();
                    let stored = match get(base) {
                        EvalValue::Object(oid) => {
                            let oid = *oid;
                            if let Some(obj) = heap.object_mut(oid)
                                && obj.structure == structure
                            {
                                if let Some(next_s) = transition_to {
                                    obj.own_properties.insert(
                                        prop_name.clone(),
                                        PropertySlot::Data {
                                            value: new_val,
                                            writable: true,
                                            offset,
                                        },
                                    );
                                    obj.structure = next_s;
                                    Some(oid)
                                } else if let Some(PropertySlot::Data {
                                    value: slot_val,
                                    writable: true,
                                    offset: slot_off,
                                }) = obj.own_properties.get_mut(&prop_name)
                                    && *slot_off == offset
                                {
                                    *slot_val = new_val;
                                    Some(oid)
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    match stored {
                        Some(oid) => {
                            effects.push(EffectEvent::PropertyStore {
                                node: nid,
                                base: oid,
                                property: prop_name,
                                via_offset: true,
                                transitioned_to: transition_to,
                            });
                            None
                        }
                        None => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadCache,
                                SpeculationGuardKind::StructureCheck {
                                    base: base.node,
                                    expected: structure,
                                    prototype_chain: None,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                }
                // --- Generic Named Property Access ---
                IrOp::GetById { base, property } => {
                    let prop_name = graph
                        .property_name(property)
                        .unwrap_or("<unknown>")
                        .to_owned();
                    let base_val = get(base).clone();
                    match eval_get_property(
                        nid,
                        &base_val,
                        &prop_name,
                        heap,
                        &mut effects,
                        step_budget.saturating_sub(steps),
                        call_depth,
                    ) {
                        HeapOpResult::Value(v, sub_steps) => {
                            steps += sub_steps;
                            Some(v)
                        }
                        HeapOpResult::Thrown(ex, sub_steps) => {
                            steps += sub_steps;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::Thrown(ex),
                            };
                        }
                        HeapOpResult::Bail => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::Exception,
                                SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                        HeapOpResult::BudgetExceeded(sub_steps) => {
                            steps += sub_steps;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                    }
                }
                IrOp::PutById {
                    base,
                    property,
                    value,
                    strict,
                    direct,
                } => {
                    let prop_name = graph
                        .property_name(property)
                        .unwrap_or("<unknown>")
                        .to_owned();
                    let base_val = get(base).clone();
                    let new_val = get(value).clone();
                    match eval_put_property(
                        nid,
                        &base_val,
                        &prop_name,
                        new_val,
                        strict,
                        direct,
                        heap,
                        &mut effects,
                        step_budget.saturating_sub(steps),
                        call_depth,
                    ) {
                        HeapOpResult::Value(_, sub_steps) => {
                            steps += sub_steps;
                            None
                        }
                        HeapOpResult::Thrown(ex, sub_steps) => {
                            steps += sub_steps;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::Thrown(ex),
                            };
                        }
                        HeapOpResult::Bail => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::Exception,
                                SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                        HeapOpResult::BudgetExceeded(sub_steps) => {
                            steps += sub_steps;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                    }
                }
                // --- Array Length & Indexed Element Access ---
                IrOp::GetArrayLength { base, array_mode } => match get(base).clone() {
                    EvalValue::Array(aid) => {
                        if let Some(arr) = heap.array(aid) {
                            Some(EvalValue::from_js_number(arr.elements.len() as f64))
                        } else {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadIndexingType,
                                SpeculationGuardKind::ArrayCheck {
                                    base: base.node,
                                    expected: array_mode,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                    }
                    other if !array_mode.is_dense() => {
                        match eval_get_property(
                            nid,
                            &other,
                            "length",
                            heap,
                            &mut effects,
                            step_budget.saturating_sub(steps),
                            call_depth,
                        ) {
                            HeapOpResult::Value(v, sub) => {
                                steps += sub;
                                Some(v)
                            }
                            HeapOpResult::Thrown(ex, sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::Thrown(ex),
                                };
                            }
                            HeapOpResult::Bail => {
                                let ev = build_exit_event(
                                    nid,
                                    current_block,
                                    node.origin,
                                    ExitKind::Exception,
                                    SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                    osr_table,
                                    &node_values,
                                    receiver,
                                    args,
                                );
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::OsrExit(ev),
                                };
                            }
                            HeapOpResult::BudgetExceeded(sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::BudgetExceeded { steps },
                                };
                            }
                        }
                    }
                    _ => {
                        let ev = build_exit_event(
                            nid,
                            current_block,
                            node.origin,
                            ExitKind::BadIndexingType,
                            SpeculationGuardKind::ArrayCheck {
                                base: base.node,
                                expected: array_mode,
                            },
                            osr_table,
                            &node_values,
                            receiver,
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::OsrExit(ev),
                        };
                    }
                },
                IrOp::GetByVal {
                    base,
                    index,
                    array_mode,
                } => {
                    let base_val = get(base).clone();
                    let idx_val = get(index).clone();
                    if array_mode.is_dense() && array_mode.is_in_bounds() {
                        let (EvalValue::Array(aid), Some(i)) =
                            (&base_val, eval_as_array_index(&idx_val))
                        else {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadIndexingType,
                                SpeculationGuardKind::ArrayCheck {
                                    base: base.node,
                                    expected: array_mode,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        };
                        let elem = heap.array(*aid).and_then(|arr| {
                            usize::try_from(i)
                                .ok()
                                .and_then(|u| arr.elements.get(u).cloned())
                        });
                        match elem {
                            Some(Some(val)) => {
                                effects.push(EffectEvent::ArrayLoad {
                                    node: nid,
                                    array: *aid,
                                    index: i,
                                    dense: true,
                                });
                                Some(val)
                            }
                            Some(None) => {
                                if array_mode.hole_check_required {
                                    effects.push(EffectEvent::GuardFailed {
                                        node: nid,
                                        origin: node.origin.semantic,
                                        exit_kind: ExitKind::Hole,
                                    });
                                    let ev = build_exit_event(
                                        nid,
                                        current_block,
                                        node.origin,
                                        ExitKind::Hole,
                                        SpeculationGuardKind::HoleCheck { node: nid },
                                        osr_table,
                                        &node_values,
                                        receiver,
                                        args,
                                    );
                                    return EvalTrace {
                                        blocks_visited,
                                        steps,
                                        vm_fuel,
                                        budget_exceeded_pc,
                                        checks_passed,
                                        effects,
                                        outcome: EvalOutcome::OsrExit(ev),
                                    };
                                }
                                effects.push(EffectEvent::ArrayLoad {
                                    node: nid,
                                    array: *aid,
                                    index: i,
                                    dense: true,
                                });
                                Some(EvalValue::Undefined)
                            }
                            None => {
                                let ev = build_exit_event(
                                    nid,
                                    current_block,
                                    node.origin,
                                    ExitKind::OutOfBounds,
                                    SpeculationGuardKind::BoundsCheck {
                                        index: index.node,
                                        length: base.node,
                                    },
                                    osr_table,
                                    &node_values,
                                    receiver,
                                    args,
                                );
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::OsrExit(ev),
                                };
                            }
                        }
                    } else {
                        // Generic indexed / computed property read.
                        match eval_generic_get_by_val(
                            nid,
                            &base_val,
                            &idx_val,
                            heap,
                            &mut effects,
                            step_budget.saturating_sub(steps),
                            call_depth,
                        ) {
                            HeapOpResult::Value(v, sub) => {
                                steps += sub;
                                Some(v)
                            }
                            HeapOpResult::Thrown(ex, sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::Thrown(ex),
                                };
                            }
                            HeapOpResult::Bail => {
                                let ev = build_exit_event(
                                    nid,
                                    current_block,
                                    node.origin,
                                    ExitKind::Exception,
                                    SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                    osr_table,
                                    &node_values,
                                    receiver,
                                    args,
                                );
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::OsrExit(ev),
                                };
                            }
                            HeapOpResult::BudgetExceeded(sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::BudgetExceeded { steps },
                                };
                            }
                        }
                    }
                }
                IrOp::PutByVal {
                    base,
                    index,
                    value,
                    array_mode,
                    strict,
                    direct,
                } => {
                    let base_val = get(base).clone();
                    let idx_val = get(index).clone();
                    let new_val = get(value).clone();
                    if array_mode.is_dense() && array_mode.is_in_bounds() {
                        let (EvalValue::Array(aid), Some(i)) =
                            (&base_val, eval_as_array_index(&idx_val))
                        else {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadIndexingType,
                                SpeculationGuardKind::ArrayCheck {
                                    base: base.node,
                                    expected: array_mode,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        };
                        let u = match usize::try_from(i) {
                            Ok(u) => u,
                            Err(_) => {
                                let ev = build_exit_event(
                                    nid,
                                    current_block,
                                    node.origin,
                                    ExitKind::OutOfBounds,
                                    SpeculationGuardKind::BoundsCheck {
                                        index: index.node,
                                        length: base.node,
                                    },
                                    osr_table,
                                    &node_values,
                                    receiver,
                                    args,
                                );
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::OsrExit(ev),
                                };
                            }
                        };
                        let Some(arr) = heap.array_mut(*aid) else {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::BadIndexingType,
                                SpeculationGuardKind::ArrayCheck {
                                    base: base.node,
                                    expected: array_mode,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        };
                        if u >= arr.elements.len() {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::OutOfBounds,
                                SpeculationGuardKind::BoundsCheck {
                                    index: index.node,
                                    length: base.node,
                                },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                        if arr.elements[u].is_none() && array_mode.hole_check_required {
                            effects.push(EffectEvent::GuardFailed {
                                node: nid,
                                origin: node.origin.semantic,
                                exit_kind: ExitKind::Hole,
                            });
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::Hole,
                                SpeculationGuardKind::HoleCheck { node: nid },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                        arr.elements[u] = Some(new_val);
                        effects.push(EffectEvent::ArrayStore {
                            node: nid,
                            array: *aid,
                            index: i,
                            dense: true,
                        });
                        None
                    } else {
                        match eval_generic_put_by_val(
                            nid,
                            &base_val,
                            &idx_val,
                            new_val,
                            strict,
                            direct,
                            heap,
                            &mut effects,
                            step_budget.saturating_sub(steps),
                            call_depth,
                        ) {
                            HeapOpResult::Value(_, sub) => {
                                steps += sub;
                                None
                            }
                            HeapOpResult::Thrown(ex, sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::Thrown(ex),
                                };
                            }
                            HeapOpResult::Bail => {
                                let ev = build_exit_event(
                                    nid,
                                    current_block,
                                    node.origin,
                                    ExitKind::Exception,
                                    SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                    osr_table,
                                    &node_values,
                                    receiver,
                                    args,
                                );
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::OsrExit(ev),
                                };
                            }
                            HeapOpResult::BudgetExceeded(sub) => {
                                steps += sub;
                                return EvalTrace {
                                    blocks_visited,
                                    steps,
                                    vm_fuel,
                                    budget_exceeded_pc,
                                    checks_passed,
                                    effects,
                                    outcome: EvalOutcome::BudgetExceeded { steps },
                                };
                            }
                        }
                    }
                }
                // --- Function Call (Generic & Monomorphic) ---
                IrOp::Call {
                    callee,
                    receiver: call_recv,
                    args: call_args,
                    monomorphic_target,
                } => {
                    let callee_val = get(callee).clone();
                    let recv_val = get(call_recv).clone();
                    let arg_vals: Vec<EvalValue> =
                        call_args.iter().map(|&e| get(e).clone()).collect();
                    let EvalValue::Function(cid) = callee_val else {
                        let err =
                            EvalValue::String("TypeError: callee is not a function".to_owned());
                        effects.push(EffectEvent::ExceptionThrown {
                            node: nid,
                            value: err.clone(),
                        });
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            vm_fuel,
                            budget_exceeded_pc,
                            checks_passed,
                            effects,
                            outcome: EvalOutcome::Thrown(err),
                        };
                    };
                    effects.push(EffectEvent::CallEntered {
                        node: nid,
                        callee: cid,
                        argc: arg_vals.len(),
                        monomorphic: monomorphic_target.is_some(),
                    });
                    match eval_invoke_callable(
                        nid,
                        cid,
                        &recv_val,
                        &arg_vals,
                        heap,
                        &mut effects,
                        step_budget.saturating_sub(steps),
                        call_depth,
                    ) {
                        HeapOpResult::Value(v, sub) => {
                            steps += sub;
                            effects.push(EffectEvent::CallReturned {
                                node: nid,
                                callee: cid,
                            });
                            Some(v)
                        }
                        HeapOpResult::Thrown(ex, sub) => {
                            steps += sub;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::Thrown(ex),
                            };
                        }
                        HeapOpResult::Bail => {
                            let ev = build_exit_event(
                                nid,
                                current_block,
                                node.origin,
                                ExitKind::Exception,
                                SpeculationGuardKind::ExceptionOrReentry { node: nid },
                                osr_table,
                                &node_values,
                                receiver,
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::OsrExit(ev),
                            };
                        }
                        HeapOpResult::BudgetExceeded(sub) => {
                            steps += sub;
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                vm_fuel,
                                budget_exceeded_pc,
                                checks_passed,
                                effects,
                                outcome: EvalOutcome::BudgetExceeded { steps },
                            };
                        }
                    }
                }
                IrOp::Unreachable => {
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        vm_fuel,
                        budget_exceeded_pc,
                        checks_passed,
                        effects,
                        outcome: EvalOutcome::UnsupportedOp { node: nid },
                    };
                }
            };

            if let Some(val) = produced {
                node_values[nid.index()] = Some(val);
            }
        }

        match next_block {
            Some(target) => current_block = target,
            None => {
                return EvalTrace {
                    blocks_visited,
                    steps,
                    vm_fuel,
                    budget_exceeded_pc,
                    checks_passed,
                    effects,
                    outcome: EvalOutcome::Returned(EvalValue::Undefined),
                };
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn seed_dominating_hoisted_nodes(
    graph: &SsaGraph,
    start_block: BlockId,
    receiver: &EvalValue,
    args: &[EvalValue],
    registers: &[(VReg, EvalValue)],
    heap: &EvalHeap,
    node_values: &mut [Option<EvalValue>],
    checks_passed: &mut usize,
    effects: &mut Vec<EffectEvent>,
) -> Result<(), OsrExitEvent> {
    // Walk the strict dominator chain from entry (0) down to idom(start_block).
    let mut chain = Vec::new();
    let mut cur = graph.dominators.idom(start_block.index());
    while cur < graph.blocks.len() && cur != start_block.index() {
        chain.push(cur);
        if cur == 0 {
            break;
        }
        let next = graph.dominators.idom(cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    chain.reverse();

    let start_pc = graph.blocks[start_block.index()].bytecode_range.start;
    let make_exit = |nid: NodeId,
                     semantic: super::ir::ByteOffset,
                     exit_kind: ExitKind,
                     guard: SpeculationGuardKind| {
        OsrExitEvent {
            node: nid,
            block: start_block,
            origin: NodeOrigin {
                semantic,
                for_exit: super::ir::ByteOffset(start_pc),
                exit_ok: true,
                was_hoisted: true,
            },
            exit_kind,
            guard,
            recovered_frame: registers.to_vec(),
        }
    };

    for b_idx in chain {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        for &nid in &graph.blocks[b_idx].nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            match &node.op {
                IrOp::JSConstant(cv) => {
                    if node_values[nid.index()].is_none() {
                        node_values[nid.index()] = Some(EvalValue::from_constant(*cv));
                    }
                    continue;
                }
                IrOp::GetArgument { vreg } => {
                    if node_values[nid.index()].is_none() {
                        node_values[nid.index()] = Some(read_argument(*vreg, receiver, args));
                    }
                    continue;
                }
                IrOp::Identity(e) => {
                    if node_values[nid.index()].is_none()
                        && let Some(val) = node_values[e.node.index()].clone()
                    {
                        node_values[nid.index()] = Some(val);
                    }
                    continue;
                }
                _ => {}
            }
            if !node.origin.was_hoisted {
                continue;
            }

            // Validate edge speculations on the hoisted node.
            let mut failed_edge: Option<Edge> = None;
            node.op.for_each_edge(|edge| {
                if failed_edge.is_some() {
                    return;
                }
                if !matches!(edge.use_kind, UseKind::Untyped | UseKind::KnownInt32) {
                    let val = node_values[edge.node.index()]
                        .as_ref()
                        .unwrap_or(&EvalValue::Undefined);
                    if !matches_use_kind(val, edge.use_kind) {
                        failed_edge = Some(edge);
                    } else {
                        *checks_passed += 1;
                    }
                }
            });
            if let Some(edge) = failed_edge {
                effects.push(EffectEvent::GuardFailed {
                    node: nid,
                    origin: node.origin.semantic,
                    exit_kind: ExitKind::BadType,
                });
                return Err(make_exit(
                    nid,
                    node.origin.semantic,
                    ExitKind::BadType,
                    SpeculationGuardKind::UseKindCheck {
                        edge: edge.node,
                        expected: edge.use_kind,
                    },
                ));
            }

            let get = |e: Edge| -> &EvalValue {
                node_values[e.node.index()]
                    .as_ref()
                    .unwrap_or(&EvalValue::Undefined)
            };

            let produced: Option<EvalValue> = match node.op.clone() {
                IrOp::Check(_) => None,
                IrOp::CheckStructure {
                    base,
                    expected,
                    prototype_chain,
                } => {
                    let ok = match get(base) {
                        EvalValue::Object(oid) => heap.object(*oid).is_some_and(|obj| {
                            obj.structure == expected
                                && prototype_chain.is_none_or(|c| {
                                    obj.prototype_chain == c
                                        && !heap.invalidated_chains.contains(&c)
                                })
                        }),
                        _ => false,
                    };
                    if ok {
                        *checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckStructure",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadCache,
                        });
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadCache,
                            SpeculationGuardKind::StructureCheck {
                                base: base.node,
                                expected,
                                prototype_chain,
                            },
                        ));
                    }
                }
                IrOp::CheckArray { base, array_mode } => {
                    let ok = match get(base) {
                        EvalValue::Array(aid) => heap.array(*aid).is_some_and(|arr| {
                            arr.shape == array_mode.shape
                                && (!array_mode.sane_chain || arr.sane_chain)
                        }),
                        _ => false,
                    };
                    if ok {
                        *checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckArray",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadIndexingType,
                        });
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadIndexingType,
                            SpeculationGuardKind::ArrayCheck {
                                base: base.node,
                                expected: array_mode,
                            },
                        ));
                    }
                }
                IrOp::CheckFunction { callee, expected } => {
                    let ok = matches!(get(callee), EvalValue::Function(id) if *id == expected);
                    if ok {
                        *checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckFunction",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::BadFunction,
                        });
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadFunction,
                            SpeculationGuardKind::FunctionCheck {
                                callee: callee.node,
                                expected,
                            },
                        ));
                    }
                }
                IrOp::CheckInBounds { index, length } => {
                    let idx_opt = eval_as_array_index(get(index));
                    let len_opt = match get(length) {
                        EvalValue::Int32(l) => Some(*l),
                        _ => None,
                    };
                    let ok = matches!((idx_opt, len_opt), (Some(i), Some(l)) if i >= 0 && i < l);
                    if ok {
                        *checks_passed += 1;
                        effects.push(EffectEvent::GuardPassed {
                            node: nid,
                            origin: node.origin.semantic,
                            guard: "CheckInBounds",
                        });
                        None
                    } else {
                        effects.push(EffectEvent::GuardFailed {
                            node: nid,
                            origin: node.origin.semantic,
                            exit_kind: ExitKind::OutOfBounds,
                        });
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::OutOfBounds,
                            SpeculationGuardKind::BoundsCheck {
                                index: index.node,
                                length: length.node,
                            },
                        ));
                    }
                }
                IrOp::GetArrayLength { base, array_mode } if array_mode.is_dense() => {
                    match get(base) {
                        EvalValue::Array(aid) => {
                            if let Some(arr) = heap.array(*aid) {
                                Some(EvalValue::Int32(arr.elements.len() as i32))
                            } else {
                                return Err(make_exit(
                                    nid,
                                    node.origin.semantic,
                                    ExitKind::BadIndexingType,
                                    SpeculationGuardKind::ArrayCheck {
                                        base: base.node,
                                        expected: array_mode,
                                    },
                                ));
                            }
                        }
                        _ => {
                            return Err(make_exit(
                                nid,
                                node.origin.semantic,
                                ExitKind::BadIndexingType,
                                SpeculationGuardKind::ArrayCheck {
                                    base: base.node,
                                    expected: array_mode,
                                },
                            ));
                        }
                    }
                }
                IrOp::GetByOffset {
                    base,
                    property,
                    offset,
                    structure,
                    prototype_holder,
                } => {
                    let prop_name = graph.property_name(property).unwrap_or("");
                    let loaded = match get(base) {
                        EvalValue::Object(oid) => match prototype_holder {
                            None => load_own_offset(heap, *oid, structure, prop_name, offset),
                            Some(holder_struct) => {
                                load_proto_offset(heap, *oid, holder_struct, prop_name, offset)
                            }
                        },
                        _ => None,
                    };
                    match loaded {
                        Some(v) => Some(v),
                        None => {
                            return Err(make_exit(
                                nid,
                                node.origin.semantic,
                                ExitKind::BadCache,
                                SpeculationGuardKind::StructureCheck {
                                    base: base.node,
                                    expected: structure,
                                    prototype_chain: None,
                                },
                            ));
                        }
                    }
                }
                IrOp::ArithAdd(l, r) => {
                    match eval_arith_add(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithSub(l, r) => {
                    match eval_arith_sub(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithMul(l, r) => {
                    match eval_arith_mul(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithDiv(l, r) => {
                    match eval_arith_div(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithMod(l, r) => {
                    match eval_arith_mod(get(l), get(r), l.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithNegate(e) => {
                    match eval_arith_negate(get(e), e.use_kind, node.arith_mode) {
                        Ok(v) => Some(v),
                        Err((kind, guard)) => {
                            return Err(make_exit(nid, node.origin.semantic, kind, guard));
                        }
                    }
                }
                IrOp::ArithBitwise(op, l, r) => match eval_bitwise(op, get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(_) => {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadType,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    }
                },
                IrOp::ArithShift(op, l, r) => match eval_shift(op, get(l), get(r)) {
                    Ok(v) => Some(v),
                    Err(_) => {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadType,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    }
                },
                IrOp::ArithBitNot(e) => match get(e).to_number() {
                    Ok(n) => Some(EvalValue::Int32(!to_int32(n))),
                    Err(_) => {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadType,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    }
                },
                IrOp::UInt32ToNumber(e) => {
                    let Ok(n) = get(e).to_number() else {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadType,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    };
                    let u = to_uint32(n);
                    if should_check_overflow(node.arith_mode) && u > i32::MAX as u32 {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::Overflow,
                            SpeculationGuardKind::Int32Overflow,
                        ));
                    }
                    if u <= i32::MAX as u32 {
                        Some(EvalValue::Int32(u as i32))
                    } else {
                        Some(EvalValue::from_js_number(f64::from(u)))
                    }
                }
                IrOp::CompareRel(op, l, r) => match eval_rel(op, get(l), get(r)) {
                    Ok(b) => Some(EvalValue::Boolean(b)),
                    Err(_) => {
                        return Err(make_exit(
                            nid,
                            node.origin.semantic,
                            ExitKind::BadType,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    }
                },
                IrOp::CompareStrictEq(l, r) => Some(EvalValue::Boolean(strict_eq(get(l), get(r)))),
                IrOp::CompareEq(l, r) => Some(EvalValue::Boolean(loose_eq(get(l), get(r)))),
                IrOp::LogicalNot(e) => Some(EvalValue::Boolean(!get(e).to_boolean())),
                _ => None,
            };
            if let Some(val) = produced {
                node_values[nid.index()] = Some(val);
            }
        }
    }
    Ok(())
}

fn read_argument(vreg: VReg, receiver: &EvalValue, args: &[EvalValue]) -> EvalValue {
    match vreg {
        VirtualRegister::Argument(5) => receiver.clone(),
        VirtualRegister::Argument(slot) if slot >= 6 => args
            .get((slot - 6) as usize)
            .cloned()
            .unwrap_or(EvalValue::Undefined),
        _ => EvalValue::Undefined,
    }
}

fn matches_use_kind(val: &EvalValue, kind: UseKind) -> bool {
    match kind {
        UseKind::Untyped | UseKind::KnownInt32 => true,
        UseKind::Int32 => matches!(val, EvalValue::Int32(_)),
        UseKind::Int52Rep => match *val {
            EvalValue::Int32(_) => true,
            EvalValue::Double(bits) => double_is_int52(f64::from_bits(bits)),
            _ => false,
        },
        UseKind::DoubleRep => matches!(val, EvalValue::Int32(_) | EvalValue::Double(_)),
        UseKind::Boolean => matches!(val, EvalValue::Boolean(_)),
        UseKind::HeapBigInt => matches!(val, EvalValue::BigInt(_)),
        UseKind::String => matches!(val, EvalValue::String(_)),
        UseKind::NotCellNorBigInt => matches!(
            val,
            EvalValue::Int32(_)
                | EvalValue::Double(_)
                | EvalValue::Boolean(_)
                | EvalValue::Null
                | EvalValue::Undefined
        ),
        UseKind::Int32Truncate => matches!(
            val,
            EvalValue::Int32(_) | EvalValue::Double(_) | EvalValue::Boolean(_)
        ),
        UseKind::ArrayIndex => eval_as_array_index(val).is_some(),
    }
}

/// Extract an `Int32` array index from an `Int32` value or canonical decimal
/// Int32 string produced by `op_to_property_key` (rejects non-index strings,
/// leading zeros, floats, and non-primitives).
fn eval_as_array_index(val: &EvalValue) -> Option<i32> {
    match val {
        EvalValue::Int32(i) => Some(*i),
        EvalValue::String(s) => {
            if s == "0" {
                return Some(0);
            }
            let bytes = s.as_bytes();
            if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
                return None;
            }
            s.parse::<i32>().ok()
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_exit_event(
    node: NodeId,
    block: BlockId,
    origin: NodeOrigin,
    exit_kind: ExitKind,
    guard: SpeculationGuardKind,
    osr_table: Option<&OsrExitTable>,
    node_values: &[Option<EvalValue>],
    receiver: &EvalValue,
    args: &[EvalValue],
) -> OsrExitEvent {
    let recovered_frame = osr_table
        .and_then(|t| {
            t.find(node, exit_kind)
                .or_else(|| t.descriptors_for(node).into_iter().next())
        })
        .map(|desc| {
            desc.live_recovery
                .iter()
                .map(|&(vreg, rec)| {
                    let val = match rec {
                        ValueRecovery::NodeValue(rid) => node_values
                            .get(rid.index())
                            .and_then(Option::as_ref)
                            .cloned()
                            .unwrap_or(EvalValue::Undefined),
                        ValueRecovery::Constant(cv) => EvalValue::from_constant(cv),
                        ValueRecovery::Argument(av) => read_argument(av, receiver, args),
                    };
                    (vreg, val)
                })
                .collect()
        })
        .unwrap_or_default();

    OsrExitEvent {
        node,
        block,
        origin,
        exit_kind,
        guard,
        recovered_frame,
    }
}

fn eval_arith_add(
    l: &EvalValue,
    r: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let (EvalValue::Int32(a), EvalValue::Int32(b)) = (l, r) else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32Overflow));
            };
            match a.checked_add(*b) {
                Some(sum) => Ok(EvalValue::Int32(sum)),
                None if should_check_overflow(mode) => {
                    Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
                }
                None => Ok(EvalValue::from_js_number((*a as f64) + (*b as f64))),
            }
        }
        UseKind::Int52Rep => {
            let a = l.as_number().unwrap_or(0.0) as i64;
            let b = r.as_number().unwrap_or(0.0) as i64;
            let sum = (a as i128) + (b as i128);
            let sum_f = sum as f64;
            if double_is_int52(sum_f) && (sum_f as i128) == sum {
                Ok(EvalValue::from_js_number(sum_f))
            } else {
                Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
            }
        }
        _ => {
            let a = l.as_number().unwrap_or(f64::NAN);
            let b = r.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(a + b))
        }
    }
}

fn eval_value_add(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    if matches!(l, EvalValue::String(_)) || matches!(r, EvalValue::String(_)) {
        let ls = l.to_js_string()?;
        let rs = r.to_js_string()?;
        return Ok(EvalValue::String(format!("{ls}{rs}")));
    }
    match (l, r) {
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a
            .checked_add(*b)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(l.to_number()? + r.to_number()?)),
    }
}

fn eval_arith_sub(
    l: &EvalValue,
    r: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let (EvalValue::Int32(a), EvalValue::Int32(b)) = (l, r) else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32Overflow));
            };
            match a.checked_sub(*b) {
                Some(diff) => Ok(EvalValue::Int32(diff)),
                None if should_check_overflow(mode) => {
                    Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
                }
                None => Ok(EvalValue::from_js_number((*a as f64) - (*b as f64))),
            }
        }
        UseKind::Int52Rep => {
            let a = l.as_number().unwrap_or(0.0) as i64;
            let b = r.as_number().unwrap_or(0.0) as i64;
            let diff = (a as i128) - (b as i128);
            let diff_f = diff as f64;
            if double_is_int52(diff_f) && (diff_f as i128) == diff {
                Ok(EvalValue::from_js_number(diff_f))
            } else {
                Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
            }
        }
        _ => {
            let a = l.as_number().unwrap_or(f64::NAN);
            let b = r.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(a - b))
        }
    }
}

fn eval_value_sub(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a
            .checked_sub(*b)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(l.to_number()? - r.to_number()?)),
    }
}

fn eval_arith_mul(
    l: &EvalValue,
    r: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let (EvalValue::Int32(a), EvalValue::Int32(b)) = (l, r) else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32Overflow));
            };
            if (*a == 0 && *b < 0) || (*b == 0 && *a < 0) {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            match a.checked_mul(*b) {
                Some(prod) => Ok(EvalValue::Int32(prod)),
                None if should_check_overflow(mode) => {
                    Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
                }
                None => Ok(EvalValue::from_js_number((*a as f64) * (*b as f64))),
            }
        }
        UseKind::Int52Rep => {
            let a = l.as_number().unwrap_or(0.0) as i64;
            let b = r.as_number().unwrap_or(0.0) as i64;
            if (a == 0 && b < 0) || (b == 0 && a < 0) {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            let prod = (a as i128) * (b as i128);
            let prod_f = prod as f64;
            if double_is_int52(prod_f) && (prod_f as i128) == prod {
                Ok(EvalValue::from_js_number(prod_f))
            } else {
                Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow))
            }
        }
        _ => {
            let a = l.as_number().unwrap_or(f64::NAN);
            let b = r.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(a * b))
        }
    }
}

fn eval_value_mul(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a
            .checked_mul(*b)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(l.to_number()? * r.to_number()?)),
    }
}

fn eval_arith_div(
    l: &EvalValue,
    r: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let (EvalValue::Int32(a), EvalValue::Int32(b)) = (l, r) else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32DivExactness));
            };
            if *b == 0 {
                return Err((ExitKind::Overflow, SpeculationGuardKind::Int32DivExactness));
            }
            if *a == i32::MIN && *b == -1 {
                return Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow));
            }
            if *a == 0 && *b < 0 {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            if a % b != 0 {
                return Err((ExitKind::Overflow, SpeculationGuardKind::Int32DivExactness));
            }
            Ok(EvalValue::Int32(a / b))
        }
        _ => {
            let a = l.as_number().unwrap_or(f64::NAN);
            let b = r.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(a / b))
        }
    }
}

fn eval_value_div(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(_), EvalValue::BigInt(0)) => Err("Division by zero"),
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a
            .checked_div(*b)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(l.to_number()? / r.to_number()?)),
    }
}

fn eval_arith_mod(
    l: &EvalValue,
    r: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let (EvalValue::Int32(a), EvalValue::Int32(b)) = (l, r) else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32Overflow));
            };
            if *b == 0 {
                return Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow));
            }
            let rem = if *a == i32::MIN && *b == -1 { 0 } else { a % b };
            if *a < 0 && rem == 0 {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            Ok(EvalValue::Int32(rem))
        }
        UseKind::Int52Rep => {
            let a = l.as_number().unwrap_or(0.0) as i64;
            let b = r.as_number().unwrap_or(0.0) as i64;
            if b == 0 {
                return Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow));
            }
            let rem = if a == i64::MIN && b == -1 { 0 } else { a % b };
            if a < 0 && rem == 0 {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            Ok(EvalValue::from_js_number(rem as f64))
        }
        _ => {
            let a = l.as_number().unwrap_or(f64::NAN);
            let b = r.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(a % b))
        }
    }
}

fn eval_value_mod(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(_), EvalValue::BigInt(0)) => Err("Division by zero"),
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a
            .checked_rem(*b)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(l.to_number()? % r.to_number()?)),
    }
}

fn eval_value_pow(l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => {
            if *b < 0 {
                return Err("BigInt negative exponent");
            }
            let exp = u32::try_from(*b).map_err(|_| "BigInt exponent overflow")?;
            a.checked_pow(exp)
                .map(EvalValue::BigInt)
                .ok_or("BigInt overflow")
        }
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => Ok(EvalValue::from_js_number(js_pow(
            l.to_number()?,
            r.to_number()?,
        ))),
    }
}

fn eval_arith_negate(
    v: &EvalValue,
    use_kind: UseKind,
    mode: super::arith_mode::ArithMode,
) -> Result<EvalValue, (ExitKind, SpeculationGuardKind)> {
    match use_kind {
        UseKind::Int32 | UseKind::KnownInt32 => {
            let EvalValue::Int32(a) = *v else {
                return Err((ExitKind::BadType, SpeculationGuardKind::Int32Overflow));
            };
            if a == 0 {
                if should_check_negative_zero(mode) {
                    return Err((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
                }
                return Ok(EvalValue::Int32(0));
            }
            if a == i32::MIN {
                if should_check_overflow(mode) {
                    return Err((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow));
                }
                return Ok(EvalValue::from_js_number(-(a as f64)));
            }
            Ok(EvalValue::Int32(-a))
        }
        _ => {
            let a = v.as_number().unwrap_or(f64::NAN);
            Ok(EvalValue::from_js_number(-a))
        }
    }
}

fn eval_value_negate(v: &EvalValue) -> Result<EvalValue, &'static str> {
    match v {
        EvalValue::BigInt(n) => n
            .checked_neg()
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        _ => Ok(EvalValue::from_js_number(-v.to_number()?)),
    }
}

fn eval_inc_dec(v: &EvalValue, delta: i64) -> Result<EvalValue, &'static str> {
    match v {
        EvalValue::BigInt(n) => n
            .checked_add(delta)
            .map(EvalValue::BigInt)
            .ok_or("BigInt overflow"),
        _ => Ok(EvalValue::from_js_number(v.to_number()? + (delta as f64))),
    }
}

fn eval_bitwise(op: BitOp, l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (l, r) {
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => Ok(EvalValue::BigInt(match op {
            BitOp::And => a & b,
            BitOp::Or => a | b,
            BitOp::Xor => a ^ b,
        })),
        (EvalValue::BigInt(_), _) | (_, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        _ => {
            let a = to_int32(l.to_number()?);
            let b = to_int32(r.to_number()?);
            Ok(EvalValue::Int32(match op {
                BitOp::And => a & b,
                BitOp::Or => a | b,
                BitOp::Xor => a ^ b,
            }))
        }
    }
}

fn eval_shift(op: ShiftOp, l: &EvalValue, r: &EvalValue) -> Result<EvalValue, &'static str> {
    match (op, l, r) {
        (ShiftOp::URShift, EvalValue::BigInt(_), _)
        | (ShiftOp::URShift, _, EvalValue::BigInt(_)) => {
            Err("BigInts have no unsigned right shift")
        }
        (ShiftOp::LShift, EvalValue::BigInt(a), EvalValue::BigInt(b)) => {
            if *b < 0 {
                let s = u32::try_from(b.unsigned_abs()).unwrap_or(63).min(63);
                Ok(EvalValue::BigInt(a >> s))
            } else {
                let s = u32::try_from(*b).map_err(|_| "BigInt shift overflow")?;
                a.checked_shl(s)
                    .map(EvalValue::BigInt)
                    .ok_or("BigInt shift overflow")
            }
        }
        (ShiftOp::RShift, EvalValue::BigInt(a), EvalValue::BigInt(b)) => {
            if *b < 0 {
                let s = u32::try_from(b.unsigned_abs()).map_err(|_| "BigInt shift overflow")?;
                a.checked_shl(s)
                    .map(EvalValue::BigInt)
                    .ok_or("BigInt shift overflow")
            } else {
                let s = u32::try_from(*b).unwrap_or(63).min(63);
                Ok(EvalValue::BigInt(a >> s))
            }
        }
        (_, EvalValue::BigInt(_), _) | (_, _, EvalValue::BigInt(_)) => {
            Err("Cannot mix BigInt and other types")
        }
        (ShiftOp::LShift, _, _) => {
            let a = to_int32(l.to_number()?);
            let b = to_uint32(r.to_number()?) & 31;
            Ok(EvalValue::Int32(a.wrapping_shl(b)))
        }
        (ShiftOp::RShift, _, _) => {
            let a = to_int32(l.to_number()?);
            let b = to_uint32(r.to_number()?) & 31;
            Ok(EvalValue::Int32(a.wrapping_shr(b)))
        }
        (ShiftOp::URShift, _, _) => {
            // Matches JSC `op_urshift` semantics: yields signed Int32 bits;
            // `op_unsigned` (`UInt32ToNumber`) follows when unsigned widening
            // is observable.
            let a = to_uint32(l.to_number()?);
            let b = to_uint32(r.to_number()?) & 31;
            Ok(EvalValue::Int32(a.wrapping_shr(b) as i32))
        }
    }
}

fn strict_eq(l: &EvalValue, r: &EvalValue) -> bool {
    match (l, r) {
        (EvalValue::Int32(a), EvalValue::Int32(b)) => a == b,
        (EvalValue::Int32(a), EvalValue::Double(b))
        | (EvalValue::Double(b), EvalValue::Int32(a)) => (*a as f64) == f64::from_bits(*b),
        (EvalValue::Double(a), EvalValue::Double(b)) => f64::from_bits(*a) == f64::from_bits(*b),
        (EvalValue::Boolean(a), EvalValue::Boolean(b)) => a == b,
        (EvalValue::Null, EvalValue::Null) | (EvalValue::Undefined, EvalValue::Undefined) => true,
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => a == b,
        (EvalValue::String(a), EvalValue::String(b)) => a == b,
        _ => false,
    }
}

fn loose_eq(l: &EvalValue, r: &EvalValue) -> bool {
    match (l, r) {
        (EvalValue::Null, EvalValue::Undefined) | (EvalValue::Undefined, EvalValue::Null) => true,
        (EvalValue::BigInt(a), EvalValue::Int32(b))
        | (EvalValue::Int32(b), EvalValue::BigInt(a)) => *a == (*b as i64),
        (EvalValue::BigInt(a), EvalValue::Double(b))
        | (EvalValue::Double(b), EvalValue::BigInt(a)) => {
            let d = f64::from_bits(*b);
            d.is_finite() && d.fract() == 0.0 && (*a as f64) == d
        }
        (EvalValue::Boolean(_), _) => {
            let ln = EvalValue::from_js_number(l.to_number().unwrap_or(f64::NAN));
            loose_eq(&ln, r)
        }
        (_, EvalValue::Boolean(_)) => {
            let rn = EvalValue::from_js_number(r.to_number().unwrap_or(f64::NAN));
            loose_eq(l, &rn)
        }
        (EvalValue::String(_), EvalValue::Int32(_) | EvalValue::Double(_)) => {
            let ln = EvalValue::from_js_number(l.to_number().unwrap_or(f64::NAN));
            strict_eq(&ln, r)
        }
        (EvalValue::Int32(_) | EvalValue::Double(_), EvalValue::String(_)) => {
            let rn = EvalValue::from_js_number(r.to_number().unwrap_or(f64::NAN));
            strict_eq(l, &rn)
        }
        _ => strict_eq(l, r),
    }
}

fn eval_rel(op: RelOp, l: &EvalValue, r: &EvalValue) -> Result<bool, &'static str> {
    match (l, r) {
        (EvalValue::String(a), EvalValue::String(b)) => Ok(match op {
            RelOp::Less => a < b,
            RelOp::LessEq => a <= b,
            RelOp::Greater => a > b,
            RelOp::GreaterEq => a >= b,
        }),
        (EvalValue::BigInt(a), EvalValue::BigInt(b)) => Ok(match op {
            RelOp::Less => a < b,
            RelOp::LessEq => a <= b,
            RelOp::Greater => a > b,
            RelOp::GreaterEq => a >= b,
        }),
        (EvalValue::BigInt(a), EvalValue::Int32(b)) => Ok(match op {
            RelOp::Less => *a < (*b as i64),
            RelOp::LessEq => *a <= (*b as i64),
            RelOp::Greater => *a > (*b as i64),
            RelOp::GreaterEq => *a >= (*b as i64),
        }),
        (EvalValue::Int32(a), EvalValue::BigInt(b)) => Ok(match op {
            RelOp::Less => (*a as i64) < *b,
            RelOp::LessEq => (*a as i64) <= *b,
            RelOp::Greater => (*a as i64) > *b,
            RelOp::GreaterEq => (*a as i64) >= *b,
        }),
        _ => {
            let a = l.to_number()?;
            let b = r.to_number()?;
            Ok(match op {
                RelOp::Less => a < b,
                RelOp::LessEq => a <= b,
                RelOp::Greater => a > b,
                RelOp::GreaterEq => a >= b,
            })
        }
    }
}

enum HeapOpResult {
    Value(EvalValue, usize),
    Thrown(EvalValue, usize),
    Bail,
    BudgetExceeded(usize),
}

fn load_own_offset(
    heap: &EvalHeap,
    oid: ObjId,
    expected_structure: super::heap::StructureId,
    prop_name: &str,
    offset: PropertyOffset,
) -> Option<EvalValue> {
    let obj = heap.object(oid)?;
    if obj.structure != expected_structure {
        return None;
    }
    match obj.own_properties.get(prop_name)? {
        PropertySlot::Data {
            value,
            offset: slot_off,
            ..
        } if *slot_off == offset => Some(value.clone()),
        _ => None,
    }
}

fn load_proto_offset(
    heap: &EvalHeap,
    oid: ObjId,
    holder_structure: super::heap::StructureId,
    prop_name: &str,
    offset: PropertyOffset,
) -> Option<EvalValue> {
    let mut cur = heap.object(oid)?.prototype;
    for _ in 0..32 {
        let pid = cur?;
        let proto = heap.object(pid)?;
        if proto.structure == holder_structure {
            return match proto.own_properties.get(prop_name)? {
                PropertySlot::Data {
                    value,
                    offset: slot_off,
                    ..
                } if *slot_off == offset => Some(value.clone()),
                _ => None,
            };
        }
        cur = proto.prototype;
    }
    None
}

fn eval_get_property(
    nid: NodeId,
    base: &EvalValue,
    prop_name: &str,
    heap: &mut EvalHeap,
    effects: &mut Vec<EffectEvent>,
    remaining_budget: usize,
    call_depth: usize,
) -> HeapOpResult {
    match base {
        EvalValue::Null | EvalValue::Undefined => {
            let err = EvalValue::String(format!(
                "TypeError: Cannot read property '{prop_name}' of null or undefined"
            ));
            effects.push(EffectEvent::ExceptionThrown {
                node: nid,
                value: err.clone(),
            });
            HeapOpResult::Thrown(err, 0)
        }
        EvalValue::Array(aid) => {
            if prop_name == "length" {
                return match heap.array(*aid) {
                    Some(arr) => {
                        HeapOpResult::Value(EvalValue::from_js_number(arr.elements.len() as f64), 0)
                    }
                    None => HeapOpResult::Bail,
                };
            }
            if let Ok(idx) = prop_name.parse::<usize>()
                && let Some(arr) = heap.array(*aid)
                && idx < arr.elements.len()
                && let Some(val) = arr.elements[idx].clone()
            {
                effects.push(EffectEvent::ArrayLoad {
                    node: nid,
                    array: *aid,
                    index: idx as i32,
                    dense: false,
                });
                return HeapOpResult::Value(val, 0);
            }
            let proto = heap.array(*aid).and_then(|a| a.prototype);
            if let Some(pid) = proto {
                return eval_get_property(
                    nid,
                    &EvalValue::Object(pid),
                    prop_name,
                    heap,
                    effects,
                    remaining_budget,
                    call_depth,
                );
            }
            HeapOpResult::Value(EvalValue::Undefined, 0)
        }
        EvalValue::Object(oid) => {
            let mut cur = Some(*oid);
            for _ in 0..32 {
                let Some(obj_id) = cur else {
                    break;
                };
                let Some(obj) = heap.object(obj_id) else {
                    return HeapOpResult::Bail;
                };
                let slot = obj.own_properties.get(prop_name).cloned();
                let next_proto = obj.prototype;
                if let Some(slot) = slot {
                    effects.push(EffectEvent::PropertyLoad {
                        node: nid,
                        base: *oid,
                        property: prop_name.to_owned(),
                        via_offset: false,
                    });
                    return match slot {
                        PropertySlot::Data { value, .. } => HeapOpResult::Value(value, 0),
                        PropertySlot::Accessor {
                            getter: Some(cid), ..
                        } => eval_invoke_callable(
                            nid,
                            cid,
                            &EvalValue::Object(*oid),
                            &[],
                            heap,
                            effects,
                            remaining_budget,
                            call_depth,
                        ),
                        PropertySlot::Accessor { getter: None, .. } => {
                            HeapOpResult::Value(EvalValue::Undefined, 0)
                        }
                    };
                }
                cur = next_proto;
            }
            effects.push(EffectEvent::PropertyLoad {
                node: nid,
                base: *oid,
                property: prop_name.to_owned(),
                via_offset: false,
            });
            HeapOpResult::Value(EvalValue::Undefined, 0)
        }
        _ => HeapOpResult::Bail,
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_put_property(
    nid: NodeId,
    base: &EvalValue,
    prop_name: &str,
    new_val: EvalValue,
    strict: bool,
    direct: bool,
    heap: &mut EvalHeap,
    effects: &mut Vec<EffectEvent>,
    remaining_budget: usize,
    call_depth: usize,
) -> HeapOpResult {
    match base {
        EvalValue::Null | EvalValue::Undefined => {
            let err = EvalValue::String(format!(
                "TypeError: Cannot set property '{prop_name}' of null or undefined"
            ));
            effects.push(EffectEvent::ExceptionThrown {
                node: nid,
                value: err.clone(),
            });
            HeapOpResult::Thrown(err, 0)
        }
        EvalValue::Object(oid) => {
            let Some(own_slot) = heap
                .object(*oid)
                .map(|o| o.own_properties.get(prop_name).cloned())
            else {
                return HeapOpResult::Bail;
            };
            if let Some(slot) = own_slot {
                match slot {
                    PropertySlot::Data { writable: true, .. } => {
                        if let Some(PropertySlot::Data { value, .. }) = heap
                            .object_mut(*oid)
                            .and_then(|o| o.own_properties.get_mut(prop_name))
                        {
                            *value = new_val;
                        }
                        effects.push(EffectEvent::PropertyStore {
                            node: nid,
                            base: *oid,
                            property: prop_name.to_owned(),
                            via_offset: false,
                            transitioned_to: None,
                        });
                        return HeapOpResult::Value(EvalValue::Undefined, 0);
                    }
                    PropertySlot::Data {
                        writable: false, ..
                    } => {
                        if strict {
                            let err = EvalValue::String(format!(
                                "TypeError: Cannot assign to read only property '{prop_name}'"
                            ));
                            effects.push(EffectEvent::ExceptionThrown {
                                node: nid,
                                value: err.clone(),
                            });
                            return HeapOpResult::Thrown(err, 0);
                        }
                        return HeapOpResult::Value(EvalValue::Undefined, 0);
                    }
                    PropertySlot::Accessor { setter, .. } if !direct => {
                        if let Some(cid) = setter {
                            return eval_invoke_callable(
                                nid,
                                cid,
                                &EvalValue::Object(*oid),
                                &[new_val],
                                heap,
                                effects,
                                remaining_budget,
                                call_depth,
                            );
                        }
                        if strict {
                            let err = EvalValue::String(format!(
                                "TypeError: Cannot set property '{prop_name}' which has only a getter"
                            ));
                            effects.push(EffectEvent::ExceptionThrown {
                                node: nid,
                                value: err.clone(),
                            });
                            return HeapOpResult::Thrown(err, 0);
                        }
                        return HeapOpResult::Value(EvalValue::Undefined, 0);
                    }
                    PropertySlot::Accessor { .. } => {}
                }
            }

            // Check prototype chain for inherited setter/non-writable unless `direct`.
            if !direct {
                let mut cur = heap.object(*oid).and_then(|o| o.prototype);
                for _ in 0..32 {
                    let Some(pid) = cur else {
                        break;
                    };
                    let Some(proto) = heap.object(pid) else {
                        return HeapOpResult::Bail;
                    };
                    let slot = proto.own_properties.get(prop_name).cloned();
                    let next = proto.prototype;
                    if let Some(slot) = slot {
                        match slot {
                            PropertySlot::Accessor { setter, .. } => {
                                if let Some(cid) = setter {
                                    return eval_invoke_callable(
                                        nid,
                                        cid,
                                        &EvalValue::Object(*oid),
                                        &[new_val],
                                        heap,
                                        effects,
                                        remaining_budget,
                                        call_depth,
                                    );
                                }
                                if strict {
                                    let err = EvalValue::String(format!(
                                        "TypeError: Cannot set property '{prop_name}' which has only a getter"
                                    ));
                                    effects.push(EffectEvent::ExceptionThrown {
                                        node: nid,
                                        value: err.clone(),
                                    });
                                    return HeapOpResult::Thrown(err, 0);
                                }
                                return HeapOpResult::Value(EvalValue::Undefined, 0);
                            }
                            PropertySlot::Data {
                                writable: false, ..
                            } => {
                                if strict {
                                    let err = EvalValue::String(format!(
                                        "TypeError: Cannot assign to read only property '{prop_name}'"
                                    ));
                                    effects.push(EffectEvent::ExceptionThrown {
                                        node: nid,
                                        value: err.clone(),
                                    });
                                    return HeapOpResult::Thrown(err, 0);
                                }
                                return HeapOpResult::Value(EvalValue::Undefined, 0);
                            }
                            PropertySlot::Data { writable: true, .. } => break,
                        }
                    }
                    cur = next;
                }
            }

            // Add new own data property and transition the receiver's structure.
            let new_struct = heap.alloc_structure_id();
            let obj = heap.object_mut(*oid).expect("checked above");
            let offset = PropertyOffset(obj.own_properties.len() as u32);
            obj.own_properties.insert(
                prop_name.to_owned(),
                PropertySlot::Data {
                    value: new_val,
                    writable: true,
                    offset,
                },
            );
            obj.structure = new_struct;
            effects.push(EffectEvent::PropertyStore {
                node: nid,
                base: *oid,
                property: prop_name.to_owned(),
                via_offset: false,
                transitioned_to: Some(new_struct),
            });
            HeapOpResult::Value(EvalValue::Undefined, 0)
        }
        _ => HeapOpResult::Bail,
    }
}

fn eval_generic_get_by_val(
    nid: NodeId,
    base: &EvalValue,
    index: &EvalValue,
    heap: &mut EvalHeap,
    effects: &mut Vec<EffectEvent>,
    remaining_budget: usize,
    call_depth: usize,
) -> HeapOpResult {
    match base {
        EvalValue::Null | EvalValue::Undefined => {
            let err = EvalValue::String("TypeError: null or undefined is not an object".to_owned());
            effects.push(EffectEvent::ExceptionThrown {
                node: nid,
                value: err.clone(),
            });
            HeapOpResult::Thrown(err, 0)
        }
        EvalValue::Array(aid) => {
            let idx_opt = match index {
                EvalValue::Int32(i) if *i >= 0 => Some(*i as usize),
                EvalValue::Double(bits) => {
                    let d = f64::from_bits(*bits);
                    if d >= 0.0 && d.fract() == 0.0 && d < (u32::MAX as f64) {
                        Some(d as usize)
                    } else {
                        None
                    }
                }
                EvalValue::String(s) => s.parse::<usize>().ok(),
                _ => None,
            };
            if let Some(u) = idx_opt {
                let Some(arr) = heap.array(*aid) else {
                    return HeapOpResult::Bail;
                };
                if u < arr.elements.len()
                    && let Some(val) = arr.elements[u].clone()
                {
                    effects.push(EffectEvent::ArrayLoad {
                        node: nid,
                        array: *aid,
                        index: u as i32,
                        dense: false,
                    });
                    return HeapOpResult::Value(val, 0);
                }
                // Hole or out-of-bounds: walk array prototype chain if present.
                let proto = arr.prototype;
                if let Some(pid) = proto {
                    return eval_get_property(
                        nid,
                        &EvalValue::Object(pid),
                        &u.to_string(),
                        heap,
                        effects,
                        remaining_budget,
                        call_depth,
                    );
                }
                effects.push(EffectEvent::ArrayLoad {
                    node: nid,
                    array: *aid,
                    index: u as i32,
                    dense: false,
                });
                return HeapOpResult::Value(EvalValue::Undefined, 0);
            }
            let Ok(key) = index.to_js_string() else {
                return HeapOpResult::Bail;
            };
            eval_get_property(nid, base, &key, heap, effects, remaining_budget, call_depth)
        }
        EvalValue::Object(_) => {
            let Ok(key) = index.to_js_string() else {
                return HeapOpResult::Bail;
            };
            eval_get_property(nid, base, &key, heap, effects, remaining_budget, call_depth)
        }
        _ => HeapOpResult::Bail,
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_generic_put_by_val(
    nid: NodeId,
    base: &EvalValue,
    index: &EvalValue,
    new_val: EvalValue,
    strict: bool,
    direct: bool,
    heap: &mut EvalHeap,
    effects: &mut Vec<EffectEvent>,
    remaining_budget: usize,
    call_depth: usize,
) -> HeapOpResult {
    match base {
        EvalValue::Null | EvalValue::Undefined => {
            let err = EvalValue::String("TypeError: null or undefined is not an object".to_owned());
            effects.push(EffectEvent::ExceptionThrown {
                node: nid,
                value: err.clone(),
            });
            HeapOpResult::Thrown(err, 0)
        }
        EvalValue::Array(aid) => {
            let idx_opt = match index {
                EvalValue::Int32(i) if *i >= 0 => Some(*i as usize),
                EvalValue::Double(bits) => {
                    let d = f64::from_bits(*bits);
                    if d >= 0.0 && d.fract() == 0.0 && d < 10_000.0 {
                        Some(d as usize)
                    } else {
                        None
                    }
                }
                EvalValue::String(s) => s.parse::<usize>().ok().filter(|&u| u < 10_000),
                _ => None,
            };
            if let Some(u) = idx_opt {
                let Some(arr) = heap.array_mut(*aid) else {
                    return HeapOpResult::Bail;
                };
                if u >= arr.elements.len() {
                    arr.elements.resize(u + 1, None);
                }
                // Widen array shape when storing a value incompatible with the current shape.
                arr.shape = match (arr.shape, &new_val) {
                    (ArrayShape::Int32, EvalValue::Int32(_)) => ArrayShape::Int32,
                    (ArrayShape::Int32, EvalValue::Double(_)) => ArrayShape::Double,
                    (ArrayShape::Double, EvalValue::Int32(_) | EvalValue::Double(_)) => {
                        ArrayShape::Double
                    }
                    (ArrayShape::Generic, _) => ArrayShape::Generic,
                    _ => ArrayShape::Contiguous,
                };
                arr.elements[u] = Some(new_val);
                effects.push(EffectEvent::ArrayStore {
                    node: nid,
                    array: *aid,
                    index: u as i32,
                    dense: false,
                });
                return HeapOpResult::Value(EvalValue::Undefined, 0);
            }
            let Ok(key) = index.to_js_string() else {
                return HeapOpResult::Bail;
            };
            eval_put_property(
                nid,
                base,
                &key,
                new_val,
                strict,
                direct,
                heap,
                effects,
                remaining_budget,
                call_depth,
            )
        }
        EvalValue::Object(_) => {
            let Ok(key) = index.to_js_string() else {
                return HeapOpResult::Bail;
            };
            eval_put_property(
                nid,
                base,
                &key,
                new_val,
                strict,
                direct,
                heap,
                effects,
                remaining_budget,
                call_depth,
            )
        }
        _ => HeapOpResult::Bail,
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_invoke_callable(
    nid: NodeId,
    callee: CalleeId,
    receiver: &EvalValue,
    args: &[EvalValue],
    heap: &mut EvalHeap,
    effects: &mut Vec<EffectEvent>,
    remaining_budget: usize,
    call_depth: usize,
) -> HeapOpResult {
    if call_depth >= MAX_EVAL_CALL_DEPTH {
        return HeapOpResult::BudgetExceeded(0);
    }
    let Some(body) = heap.callables.get(&callee).cloned() else {
        // Never fabricate return values for unknown callees: bail to interpreter.
        return HeapOpResult::Bail;
    };
    match body {
        CallableBody::Graph(callee_graph) => {
            let sub = evaluate_inner(
                &callee_graph,
                None,
                receiver,
                args,
                heap,
                remaining_budget,
                None,
                call_depth + 1,
                BlockId(0),
                None,
                &[],
            );
            effects.extend(sub.effects);
            match sub.outcome {
                EvalOutcome::Returned(v) => HeapOpResult::Value(v, sub.steps),
                EvalOutcome::Thrown(ex) => HeapOpResult::Thrown(ex, sub.steps),
                EvalOutcome::BudgetExceeded { .. } => HeapOpResult::BudgetExceeded(sub.steps),
                EvalOutcome::OsrExit(_)
                | EvalOutcome::RuntimeError(_)
                | EvalOutcome::UnsupportedOp { .. } => HeapOpResult::Bail,
            }
        }
        CallableBody::CompiledPlan(plan) => {
            let sub = evaluate_inner(
                &plan.transformed_graph,
                Some(&plan.osr_table),
                receiver,
                args,
                heap,
                remaining_budget,
                None,
                call_depth + 1,
                BlockId(0),
                None,
                &[],
            );
            effects.extend(sub.effects);
            match sub.outcome {
                EvalOutcome::Returned(v) => HeapOpResult::Value(v, sub.steps),
                EvalOutcome::Thrown(ex) => HeapOpResult::Thrown(ex, sub.steps),
                EvalOutcome::BudgetExceeded { .. } => HeapOpResult::BudgetExceeded(sub.steps),
                EvalOutcome::OsrExit(_)
                | EvalOutcome::RuntimeError(_)
                | EvalOutcome::UnsupportedOp { .. } => HeapOpResult::Bail,
            }
        }
        CallableBody::NativeEffect(effect) => match effect {
            NativeEffectKind::MutateProperty {
                target,
                property,
                value,
                transition_to,
                return_value,
            } => {
                if let Some(obj) = heap.object_mut(target) {
                    let offset = obj
                        .own_properties
                        .get(&property)
                        .and_then(|s| match s {
                            PropertySlot::Data { offset, .. } => Some(*offset),
                            PropertySlot::Accessor { .. } => None,
                        })
                        .unwrap_or(PropertyOffset(obj.own_properties.len() as u32));
                    obj.own_properties.insert(
                        property.clone(),
                        PropertySlot::Data {
                            value,
                            writable: true,
                            offset,
                        },
                    );
                    if let Some(s) = transition_to {
                        obj.structure = s;
                    }
                    effects.push(EffectEvent::PropertyStore {
                        node: nid,
                        base: target,
                        property,
                        via_offset: false,
                        transitioned_to: transition_to,
                    });
                }
                HeapOpResult::Value(return_value, 1)
            }
            NativeEffectKind::MutateArg0Property {
                property,
                value,
                transition_to,
                return_value,
            } => {
                let target_val = args.first().unwrap_or(receiver);
                if let EvalValue::Object(oid) = target_val
                    && let Some(obj) = heap.object_mut(*oid)
                {
                    let offset = obj
                        .own_properties
                        .get(&property)
                        .and_then(|s| match s {
                            PropertySlot::Data { offset, .. } => Some(*offset),
                            PropertySlot::Accessor { .. } => None,
                        })
                        .unwrap_or(PropertyOffset(obj.own_properties.len() as u32));
                    obj.own_properties.insert(
                        property.clone(),
                        PropertySlot::Data {
                            value,
                            writable: true,
                            offset,
                        },
                    );
                    if let Some(s) = transition_to {
                        obj.structure = s;
                    }
                    effects.push(EffectEvent::PropertyStore {
                        node: nid,
                        base: *oid,
                        property,
                        via_offset: false,
                        transitioned_to: transition_to,
                    });
                }
                HeapOpResult::Value(return_value, 1)
            }
            NativeEffectKind::MutateArg0ArrayElement {
                index,
                value,
                new_shape,
                return_value,
            } => {
                let target_val = args.first().unwrap_or(receiver);
                if let EvalValue::Array(aid) = target_val
                    && let Some(arr) = heap.array_mut(*aid)
                {
                    if index >= arr.elements.len() {
                        arr.elements.resize(index + 1, None);
                    }
                    arr.elements[index] = value;
                    if let Some(sh) = new_shape {
                        arr.shape = sh;
                    }
                    effects.push(EffectEvent::ArrayStore {
                        node: nid,
                        array: *aid,
                        index: index as i32,
                        dense: false,
                    });
                }
                HeapOpResult::Value(return_value, 1)
            }
            NativeEffectKind::ThrowValue(ex) => {
                effects.push(EffectEvent::ExceptionThrown {
                    node: nid,
                    value: ex.clone(),
                });
                HeapOpResult::Thrown(ex, 1)
            }
            NativeEffectKind::ReturnConstant(v) => HeapOpResult::Value(v, 1),
        },
    }
}
