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
use super::graph::{ConstantValue, ConvKind, IsPred, RelOp, TypeTestKind};
use super::ir::{BlockId, Edge, IrOp, NodeId, NodeOrigin, SsaGraph, UseKind, VReg};
use super::osr::{CompiledDfgPlan, OsrExitTable, SpeculationGuardKind, ValueRecovery};
use super::plan::ExitKind;
use super::predict::double_is_int52;
use super::shifts::ShiftOp;
use crate::baseline::VirtualRegister;
use crate::interpreter::{HOST_STRING_LIMIT, RuntimeValue};
use crate::numeric::{is_negative_zero, pow as js_pow, to_int32, to_uint32};
use std::collections::BTreeMap;

/// Default step budget for bounded IR evaluation.
pub const DEFAULT_EVAL_STEP_BUDGET: usize = 100_000;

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
        match value {
            RuntimeValue::Scalar(word) => {
                if let Some(i) = word.as_i32() {
                    Self::Int32(i)
                } else if let Some(d) = word.as_double() {
                    Self::from_js_number(d)
                } else if let Some(b) = word.as_bool() {
                    Self::Boolean(b)
                } else if word.is_null() {
                    Self::Null
                } else if word.is_undefined() {
                    Self::Undefined
                } else {
                    Self::Other
                }
            }
            RuntimeValue::String(_) | RuntimeValue::Rope(_) => value
                .try_display(HOST_STRING_LIMIT)
                .map_or(Self::Other, Self::String),
            RuntimeValue::BigInt(bi) => bi.to_i64().map_or(Self::Other, Self::BigInt),
            RuntimeValue::Symbol(_) => Self::Symbol,
            RuntimeValue::Object(_) | RuntimeValue::RegExp { .. } => Self::Other,
        }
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
            | (Self::Other, Self::Other) => true,
            (Self::BigInt(a), Self::BigInt(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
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
            Self::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    Ok(0.0)
                } else if trimmed == "Infinity" || trimmed == "+Infinity" {
                    Ok(f64::INFINITY)
                } else if trimmed == "-Infinity" {
                    Ok(f64::NEG_INFINITY)
                } else {
                    Ok(trimmed.parse::<f64>().unwrap_or(f64::NAN))
                }
            }
            Self::BigInt(_) => Err("Cannot convert a BigInt value to a number"),
            Self::Symbol => Err("Cannot convert a Symbol value to a number"),
            Self::Other => Ok(f64::NAN),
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
            Self::Null | Self::Undefined => false,
            Self::BigInt(n) => *n != 0,
            Self::String(s) => !s.is_empty(),
            Self::Symbol | Self::Other => true,
        }
    }

    /// JS `ToString` for primitive values.
    pub fn to_js_string(&self) -> Result<String, &'static str> {
        match self {
            Self::Int32(i) => Ok(i.to_string()),
            Self::Double(bits) => {
                let d = f64::from_bits(*bits);
                if d.is_nan() {
                    Ok("NaN".to_string())
                } else if d == 0.0 {
                    Ok("0".to_string())
                } else if d.is_infinite() {
                    Ok(if d.is_sign_negative() {
                        "-Infinity".to_string()
                    } else {
                        "Infinity".to_string()
                    })
                } else {
                    Ok(d.to_string())
                }
            }
            Self::Boolean(b) => Ok(if *b { "true" } else { "false" }.to_string()),
            Self::Null => Ok("null".to_string()),
            Self::Undefined => Ok("undefined".to_string()),
            Self::BigInt(n) => Ok(n.to_string()),
            Self::String(s) => Ok(s.clone()),
            Self::Symbol => Err("Cannot convert a Symbol value to a string"),
            Self::Other => Ok("[object Object]".to_string()),
        }
    }

    /// JS `typeof` result string.
    #[must_use]
    pub const fn js_typeof(&self) -> &'static str {
        match self {
            Self::Int32(_) | Self::Double(_) => "number",
            Self::Boolean(_) => "boolean",
            Self::Null => "object",
            Self::Undefined => "undefined",
            Self::BigInt(_) => "bigint",
            Self::String(_) => "string",
            Self::Symbol => "symbol",
            Self::Other => "object",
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

/// Execution trace produced by [`evaluate_ssa_graph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalTrace {
    pub blocks_visited: Vec<BlockId>,
    pub steps: usize,
    pub checks_passed: usize,
    pub outcome: EvalOutcome,
}

/// Convenience wrapper evaluating `plan.transformed_graph` with its validated
/// `plan.osr_table`.
#[must_use]
pub fn evaluate_compiled_plan(
    plan: &CompiledDfgPlan,
    args: &[EvalValue],
    step_budget: usize,
) -> EvalTrace {
    evaluate_ssa_graph(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        args,
        step_budget,
    )
}

/// Evaluate an [`SsaGraph`] with incoming formal arguments `args` (`this` is
/// `Undefined`), enforcing speculative [`UseKind`] / overflow / negative-zero
/// guards and materializing [`OsrExitEvent`] recovery frames when `osr_table`
/// is provided.
#[must_use]
pub fn evaluate_ssa_graph(
    graph: &SsaGraph,
    osr_table: Option<&OsrExitTable>,
    args: &[EvalValue],
    step_budget: usize,
) -> EvalTrace {
    let mut blocks_visited = Vec::new();
    let mut steps = 0usize;
    let mut checks_passed = 0usize;

    if graph.blocks.is_empty() {
        return EvalTrace {
            blocks_visited,
            steps,
            checks_passed,
            outcome: EvalOutcome::Returned(EvalValue::Undefined),
        };
    }

    let mut node_values: Vec<Option<EvalValue>> = vec![None; graph.nodes.len()];
    let mut phi_pending: BTreeMap<NodeId, EvalValue> = BTreeMap::new();
    let mut current_block = BlockId(0);

    loop {
        blocks_visited.push(current_block);
        let blk = &graph.blocks[current_block.index()];
        let mut next_block: Option<BlockId> = None;

        for &nid in &blk.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            steps += 1;
            if steps > step_budget {
                return EvalTrace {
                    blocks_visited,
                    steps,
                    checks_passed,
                    outcome: EvalOutcome::BudgetExceeded { steps },
                };
            }

            // 1. Check all operand edge UseKind speculations before executing.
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
                let event = build_exit_event(
                    nid,
                    current_block,
                    node.origin,
                    ExitKind::BadType,
                    guard,
                    osr_table,
                    &node_values,
                    args,
                );
                return EvalTrace {
                    blocks_visited,
                    steps,
                    checks_passed,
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
                IrOp::GetArgument { vreg } => Some(read_argument(vreg, args)),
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
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                checks_passed,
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
                            checks_passed,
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
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                checks_passed,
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
                            checks_passed,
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
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                checks_passed,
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
                            checks_passed,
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
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                checks_passed,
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
                            checks_passed,
                            outcome: EvalOutcome::RuntimeError(msg),
                        };
                    }
                },
                IrOp::ValueMod(l, r) | IrOp::ArithMod(l, r) => match eval_value_mod(get(l), get(r))
                {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            checks_passed,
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
                            checks_passed,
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
                                args,
                            );
                            return EvalTrace {
                                blocks_visited,
                                steps,
                                checks_passed,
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
                            checks_passed,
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
                            checks_passed,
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
                            checks_passed,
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
                            checks_passed,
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
                                checks_passed,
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
                                checks_passed,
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
                                checks_passed,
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
                                checks_passed,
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
                            args,
                        );
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            checks_passed,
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
                            checks_passed,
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
                        TypeTestKind::IsObject => matches!(v, EvalValue::Other),
                    };
                    Some(EvalValue::Boolean(b))
                }
                IrOp::Pred(pred, _) => {
                    let b = match pred {
                        IsPred::IsEmpty | IsPred::IsCallable => false,
                    };
                    Some(EvalValue::Boolean(b))
                }
                IrOp::ToNumber(e) => match get(e).to_number() {
                    Ok(n) => Some(EvalValue::from_js_number(n)),
                    Err(msg) => {
                        return EvalTrace {
                            blocks_visited,
                            steps,
                            checks_passed,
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
                                checks_passed,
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
                            checks_passed,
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
                                    checks_passed,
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
                                checks_passed,
                                outcome: EvalOutcome::RuntimeError(msg),
                            };
                        }
                    },
                },

                // --- Terminators ---
                IrOp::Jump { target } => {
                    next_block = Some(target);
                    break;
                }
                IrOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } => {
                    next_block = Some(if get(condition).to_boolean() {
                        taken
                    } else {
                        not_taken
                    });
                    break;
                }
                IrOp::Return(e) => {
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        checks_passed,
                        outcome: EvalOutcome::Returned(get(e).clone()),
                    };
                }
                IrOp::Throw(e) | IrOp::ThrowStaticError { message: e, .. } => {
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        checks_passed,
                        outcome: EvalOutcome::Thrown(get(e).clone()),
                    };
                }
                IrOp::GetById { .. }
                | IrOp::PutById { .. }
                | IrOp::GetArrayLength { .. }
                | IrOp::GetByVal { .. }
                | IrOp::PutByVal { .. }
                | IrOp::Call { .. }
                | IrOp::CheckStructure { .. }
                | IrOp::CheckArray { .. }
                | IrOp::CheckInBounds { .. }
                | IrOp::CheckNotHole(_)
                | IrOp::CheckFunction { .. }
                | IrOp::GetByOffset { .. }
                | IrOp::PutByOffset { .. }
                | IrOp::Unreachable => {
                    return EvalTrace {
                        blocks_visited,
                        steps,
                        checks_passed,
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
                    checks_passed,
                    outcome: EvalOutcome::Returned(EvalValue::Undefined),
                };
            }
        }
    }
}

fn read_argument(vreg: VReg, args: &[EvalValue]) -> EvalValue {
    match vreg {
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
                        ValueRecovery::Argument(av) => read_argument(av, args),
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
