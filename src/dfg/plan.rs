// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGPlan.cpp,DFGPredictionPropagationPhase.cpp,
//     DFGFixupPhase.cpp,DFGBackwardsPropagationPhase.cpp,
//     DFGAbstractInterpreterInlines.h,DFGConstantFoldingPhase.cpp,
//     DFGDCEPhase.cpp,DFGCFGSimplificationPhase.cpp,DFGLICMPhase.cpp,
//     DFGIntegerCheckCombiningPhase.cpp,DFGStrengthReductionPhase.cpp}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Explicit `DFGPlan` analysis and optimization pipeline on stable [`NodeId`] /
//! [`BlockId`] IDs.
//!
//! Follows the pass ordering and conditions in pinned `DFGPlan.cpp:186-357`:
//! 1. Post-parse graph validation (`validate_ssa_graph`);
//! 2. Exit-site profile injection (`Overflow`, `NegativeZero`, `Int52Overflow`,
//!    `BadType`);
//! 3. `PredictionPropagationPhase` (`DFGPredictionPropagationPhase.cpp`);
//! 4. `BackwardsPropagationPhase` (`DFGBackwardsPropagationPhase.cpp`);
//! 5. `FixupPhase` (`DFGFixupPhase.cpp`);
//! 6. Post-fixup `BackwardsPropagationPhase` + mode refinement;
//! 7. `ConstantFoldingPhase` (`DFGAbstractInterpreterInlines.h` +
//!    `DFGConstantFoldingPhase.cpp`, including numeric edge cases and constant
//!    branch folding);
//! 8. Effect-aware `DCEPhase` (`DFGDCEPhase.cpp`).
//!
//! Every rewrite pass preserves stable [`NodeId`] indices (deactivated nodes
//! set `alive = false` without renumbering) and runs `validate_ssa_graph` at
//! pass boundaries. No machine code, Air, B3, or executable memory is touched.

use super::arith_mode::{
    ArithMode, does_overflow, should_check_negative_zero, should_check_overflow,
};
use super::bitnot::{bitnot_backward_flags, predict_bitnot};
use super::bitwise::{BitOp, bitwise_backward_flags, predict_bitwise};
use super::div::predict_div;
use super::dominators::DominatorError;
use super::graph::{ConstantValue, RelOp, TypeTestKind};
use super::heap::{
    AbstractHeapKind, ArrayAccessFeedback, ArrayMode, CallFeedback, CalleeId, ClobberSet,
    DfgProfileData, HeapPayload, PropertyAccessFeedback, PropertyId, PrototypeChainId, StructureId,
    clobberize,
};
use super::incdec::{IncDec, inc_dec_backward_flags, predict_inc_dec};
use super::ir::{
    BlockId, ByteOffset, Edge, HoistedVRegDef, IrBuildError, IrOp, NodeEffects, NodeId, NodeOrigin,
    SsaGraph, UseKind, sync_edges_from_terminators,
};
use super::loops::NO_LOOP;
use super::mul::predict_mul;
use super::negate::{negate_backward_flags, predict_negate};
use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{ResultKind, predict_add};
use super::shifts::{
    ShiftOp, predict_shift, predict_uint32_to_number, shift_backward_flags,
    uint32_to_number_backward_flags,
};
use super::speculated_type::SpeculatedType;
use super::sub::predict_sub;
use super::validate::{ValidationError, validate_ssa_graph};
use crate::baseline::{OperandTypes, ResultType, VirtualRegister};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// OSR exit reason recorded from prior speculative executions (`ExitKind` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitKind {
    /// Int32 arithmetic overflow (`Overflow`).
    Overflow,
    /// Negative-zero check failed (`NegativeZero`).
    NegativeZero,
    /// Speculated operand type check failed (`BadType`).
    BadType,
    /// Int52 range overflow (`Int52Overflow`).
    Int52Overflow,
    /// Structure or prototype-chain watchpoint check failed (`BadCache`).
    BadCache,
    /// Array indexing type / shape guard failed (`BadIndexingType`).
    BadIndexingType,
    /// Dense array index out of `[0, publicLength)` (`OutOfBounds`).
    OutOfBounds,
    /// Dense array element was a hole on a hole-checking load/store (`Hole`).
    Hole,
    /// Monomorphic callee identity guard failed (`BadFunction`).
    BadFunction,
    /// Observable JS exception or re-entry bailout (`Exception`).
    Exception,
}

/// Recorded OSR exit sites fed into a `DFGPlan` recompile (`CodeBlock::exitProfile`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExitProfile {
    pub sites: Vec<(ByteOffset, ExitKind)>,
}

impl ExitProfile {
    #[must_use]
    pub const fn empty() -> Self {
        Self { sites: Vec::new() }
    }

    pub fn record(&mut self, origin: ByteOffset, kind: ExitKind) {
        if !self.sites.contains(&(origin, kind)) {
            self.sites.push((origin, kind));
        }
    }

    #[must_use]
    pub fn has_exit_site(&self, origin: ByteOffset, kind: ExitKind) -> bool {
        self.sites.contains(&(origin, kind))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }
}

/// Per-pass execution metrics recorded by [`DfgPlan::run`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanReport {
    pub live_nodes_before: usize,
    pub live_nodes_after: usize,
    pub prediction_iterations: usize,
    pub backprop_iterations: usize,
    pub fixup_rewrites: usize,
    pub guards_hoisted: usize,
    pub invariants_hoisted: usize,
    pub guards_eliminated: usize,
    pub loads_forwarded: usize,
    pub checks_narrowed: usize,
    pub checks_eliminated: usize,
    pub bounds_checks_eliminated: usize,
    pub strength_reductions: usize,
    pub constants_folded: usize,
    pub branches_folded: usize,
    pub nodes_eliminated: usize,
    pub validations_passed: usize,
}

/// Metrics returned by [`perform_licm`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LicmReport {
    pub guards_hoisted: usize,
    pub invariants_hoisted: usize,
}

/// Metrics returned by [`perform_redundant_check_elimination`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckEliminationReport {
    pub checks_narrowed: usize,
    pub checks_eliminated: usize,
    pub bounds_checks_eliminated: usize,
}

/// Metrics returned by [`perform_cse_and_guard_elimination`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CseReport {
    pub guards_eliminated: usize,
    pub loads_forwarded: usize,
}

/// Errors returned by [`DfgPlan::run`] or individual DFG passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Validation(ValidationError),
    Build(IrBuildError),
    Dominators(DominatorError),
    BudgetExceeded { phase: &'static str, limit: usize },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(e) => write!(f, "post-pass validation failed: {e}"),
            Self::Build(e) => write!(f, "ir rewrite failed: {e}"),
            Self::Dominators(e) => write!(f, "dominator recomputation failed: {e}"),
            Self::BudgetExceeded { phase, limit } => {
                write!(f, "phase {phase} exceeded iteration budget ({limit})")
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Compilation plan orchestrating Stage 8 DFG analysis and optimization passes
/// in pinned `DFGPlan.cpp` order.
#[derive(Debug, Clone)]
pub struct DfgPlan {
    /// Exit-site profile injected from prior OSR exits.
    pub exit_profile: ExitProfile,
    /// Inline-cache feedback for property, dense array, and call sites.
    pub profiles: DfgProfileData,
    /// Optional argument speculation hints keyed by `VReg::offset()`.
    pub argument_predictions: BTreeMap<i32, SpeculatedType>,
    /// Whether to run `validate_ssa_graph` after every pass (enabled by default).
    pub validate_each_phase: bool,
}

impl Default for DfgPlan {
    fn default() -> Self {
        Self {
            exit_profile: ExitProfile::empty(),
            profiles: DfgProfileData::empty(),
            argument_predictions: BTreeMap::new(),
            validate_each_phase: true,
        }
    }
}

impl DfgPlan {
    #[must_use]
    pub fn with_exit_profile(exit_profile: ExitProfile) -> Self {
        Self {
            exit_profile,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_profiles(profiles: DfgProfileData, exit_profile: ExitProfile) -> Self {
        Self {
            exit_profile,
            profiles,
            ..Self::default()
        }
    }

    /// Execute the full `DFGPlan` pass pipeline on `graph` in place, validating
    /// after every rewrite pass and returning a structured [`PlanReport`].
    pub fn run(&self, graph: &mut SsaGraph) -> Result<PlanReport, PlanError> {
        let mut report = PlanReport {
            live_nodes_before: graph.live_node_count(),
            ..PlanReport::default()
        };

        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Inject exit-site profile flags (DFGByteCodeParser::makeSafe) and
        // any supplied argument speculation hints.
        inject_exit_profile(graph, &self.exit_profile, &self.argument_predictions);

        // Pass 1: Prediction propagation (primary).
        report.prediction_iterations += perform_prediction_propagation(graph)?;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 2: Backwards propagation (pre-fixup usage flags so Fixup sees
        // consumer truncation vs uses-as-number / needs-neg-zero).
        report.backprop_iterations += perform_backwards_propagation(graph)?;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 3: Arithmetic, bitwise, property, dense array, and call Fixup.
        report.fixup_rewrites +=
            perform_fixup_with_profiles(graph, &self.exit_profile, &self.profiles)?;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 4: Post-fixup PredictionPropagation + BackwardsPropagation so
        // rewritten nodes (like Inc/Dec -> ArithAdd/Sub) and UInt32ToNumber
        // converge with final flags.
        report.prediction_iterations += perform_prediction_propagation(graph)?;
        report.backprop_iterations += perform_backwards_propagation(graph)?;
        refine_modes_after_backprop(graph);
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 5: Early Constant Folding & CFG branch folding (prunes dead
        // slow-path branches like `ToPropertyKey` object checks before LICM).
        let early_fold = perform_constant_folding(graph)?;
        report.constants_folded += early_fold.constants_folded;
        report.branches_folded += early_fold.branches_folded;
        if early_fold.branches_folded > 0 {
            // Branch folding collapses join Phis (e.g. fast-path Int32 vs dead
            // slow-path Call), unlocking tighter predictions and Fixup rewrites
            // before LICM computes loop clobber summaries.
            report.prediction_iterations += perform_prediction_propagation(graph)?;
            report.fixup_rewrites +=
                perform_fixup_with_profiles(graph, &self.exit_profile, &self.profiles)?;
        }
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 6: Loop-Invariant Code Motion (guard and invariant load/arithmetic hoisting).
        let licm = perform_licm(graph, &self.exit_profile)?;
        report.guards_hoisted = licm.guards_hoisted;
        report.invariants_hoisted = licm.invariants_hoisted;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 7: Effect-aware CSE, load forwarding, and redundant guard elimination.
        let cse = perform_cse_and_guard_elimination(graph)?;
        report.guards_eliminated = cse.guards_eliminated;
        report.loads_forwarded = cse.loads_forwarded;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 8: Post-CSE Constant folding + CFG branch folding (folds constants
        // and nullish/type-test branches exposed by LICM + CSE before check elimination).
        let fold = perform_constant_folding(graph)?;
        report.constants_folded += fold.constants_folded;
        report.branches_folded += fold.branches_folded;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 9: Redundant type-check narrowing/elimination and counted-loop
        // bounds check elimination.
        let checks = perform_redundant_check_elimination(graph)?;
        report.checks_narrowed = checks.checks_narrowed;
        report.checks_eliminated = checks.checks_eliminated;
        report.bounds_checks_eliminated = checks.bounds_checks_eliminated;
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 10: Numeric strength reduction and induction-range comparison
        // folding (`DFGStrengthReductionPhase.cpp`), followed by branch/constant
        // cleanup whenever rewrites expose new constant conditions.
        let sr = perform_strength_reduction(graph)?;
        report.strength_reductions = sr;
        if sr > 0 {
            let sr_fold = perform_constant_folding(graph)?;
            report.constants_folded += sr_fold.constants_folded;
            report.branches_folded += sr_fold.branches_folded;
        }
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        // Pass 11: Effect-aware Dead Code Elimination.
        report.nodes_eliminated = perform_dce(graph);
        graph.phase_generation += 1;
        if self.validate_each_phase {
            validate_ssa_graph(graph).map_err(PlanError::Validation)?;
            report.validations_passed += 1;
        }

        report.live_nodes_after = graph.live_node_count();
        Ok(report)
    }
}

/// Inject prior OSR exit observations (`MAY_OVERFLOW_INT32_IN_DFG`,
/// `MAY_NEG_ZERO_IN_DFG`, `MAY_OVERFLOW_INT52`) and argument speculation hints.
pub fn inject_exit_profile(
    graph: &mut SsaGraph,
    exit_profile: &ExitProfile,
    arg_preds: &BTreeMap<i32, SpeculatedType>,
) {
    for node in &mut graph.nodes {
        if !node.alive {
            continue;
        }
        let origin = node.origin.semantic;
        if exit_profile.has_exit_site(origin, ExitKind::Overflow) {
            node.flags.merge(NodeFlags::MAY_OVERFLOW_INT32_IN_DFG);
        }
        if exit_profile.has_exit_site(origin, ExitKind::NegativeZero) {
            node.flags.merge(NodeFlags::MAY_NEG_ZERO_IN_DFG);
        }
        if exit_profile.has_exit_site(origin, ExitKind::Int52Overflow) {
            node.flags.merge(NodeFlags::MAY_OVERFLOW_INT52);
        }
        if let IrOp::GetArgument { vreg } = node.op
            && let Some(&pred) = arg_preds.get(&vreg.offset())
        {
            node.prediction = node.prediction.union(pred);
        }
    }
}

/// Pass: `DFGPredictionPropagationPhase` (`DFGPredictionPropagationPhase.cpp`).
///
/// Iterates forward over reachable blocks until `SpeculatedType` reaches a
/// fixed point (or returns `PlanError::BudgetExceeded`). Returns iterations run.
pub fn perform_prediction_propagation(graph: &mut SsaGraph) -> Result<usize, PlanError> {
    let max_iters = graph.budget.max_phase_iterations.max(1);
    for iter in 1..=max_iters {
        let mut changed = false;
        let n_blocks = graph.blocks.len();
        for b_idx in 0..n_blocks {
            if !graph.blocks[b_idx].reachable {
                continue;
            }
            let node_ids = graph.blocks[b_idx].nodes.clone();
            for nid in node_ids {
                if !graph.node(nid).alive {
                    continue;
                }
                let new_pred = compute_node_prediction(graph, nid);
                let cur = graph.node(nid).prediction;
                let merged = cur.union(new_pred);
                if merged != cur {
                    graph.node_mut(nid).prediction = merged;
                    changed = true;
                }
                // Upsilon feeds its target Phi's prediction.
                if let IrOp::Upsilon { value, phi } = graph.node(nid).op {
                    let vp = graph.node(value.node).prediction;
                    if !vp.is_none() {
                        let old_phi = graph.node(phi).prediction;
                        let merged_phi = old_phi.union(vp);
                        if merged_phi != old_phi {
                            graph.node_mut(phi).prediction = merged_phi;
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            return Ok(iter);
        }
    }
    Err(PlanError::BudgetExceeded {
        phase: "PredictionPropagation",
        limit: max_iters,
    })
}

fn compute_node_prediction(graph: &SsaGraph, nid: NodeId) -> SpeculatedType {
    let node = graph.node(nid);
    let flags = node.flags;
    let prof = node.binary_profile;
    let otypes = node
        .operand_types
        .unwrap_or_else(|| OperandTypes::new(ResultType::unknown(), ResultType::unknown()));
    match &node.op {
        IrOp::JSConstant(cv) => cv.speculated_type(),
        IrOp::GetArgument { .. } | IrOp::Phi { .. } => node.prediction,
        IrOp::Identity(e) => graph.node(e.node).prediction,
        IrOp::Check(_)
        | IrOp::CheckStructure { .. }
        | IrOp::CheckArray { .. }
        | IrOp::CheckInBounds { .. }
        | IrOp::CheckNotHole(_)
        | IrOp::CheckFunction { .. }
        | IrOp::PutById { .. }
        | IrOp::PutByOffset { .. }
        | IrOp::PutByVal { .. }
        | IrOp::Upsilon { .. }
        | IrOp::LoopHint
        | IrOp::Jump { .. }
        | IrOp::Branch { .. }
        | IrOp::Return(_)
        | IrOp::Throw(_)
        | IrOp::ThrowStaticError { .. }
        | IrOp::Unreachable => SpeculatedType::none(),
        IrOp::GetById { .. } | IrOp::GetByOffset { .. } | IrOp::Call { .. } => {
            if node.prediction.is_none() {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_TOP)
            } else {
                node.prediction
            }
        }
        IrOp::GetArrayLength { array_mode, .. } => {
            if array_mode.is_dense() {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_TOP)
            }
        }
        IrOp::GetByVal { array_mode, .. } => {
            if !node.prediction.is_none() {
                node.prediction
            } else {
                array_mode.load_prediction()
            }
        }
        IrOp::LogicalNot(_)
        | IrOp::CompareStrictEq(_, _)
        | IrOp::CompareEq(_, _)
        | IrOp::CompareEqNull(_)
        | IrOp::CompareRel(_, _, _)
        | IrOp::CompareBelow(_, _)
        | IrOp::CompareBelowEq(_, _)
        | IrOp::TypeTest(_, _)
        | IrOp::Pred(_, _) => SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
        IrOp::ToString(_) | IrOp::TypeOf(_) => SpeculatedType::from_bits(SpeculatedType::STRING),
        IrOp::ToPrimitive(_, _) => SpeculatedType::from_bits(
            SpeculatedType::STRING
                | SpeculatedType::SYMBOL
                | SpeculatedType::BYTECODE_NUMBER
                | SpeculatedType::MISC
                | SpeculatedType::HEAP_BIGINT,
        ),
        IrOp::ToPropKeyOrNumber(e) => {
            let cp = graph.node(e.node).prediction;
            if cp.is_int32_or_boolean() && !cp.intersects(SpeculatedType::BOOLEAN) {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else if cp.is_full_number_or_boolean_expecting_defined()
                && !cp.intersects(SpeculatedType::BOOLEAN)
            {
                cp
            } else {
                SpeculatedType::from_bits(
                    SpeculatedType::FULL_NUMBER | SpeculatedType::STRING | SpeculatedType::SYMBOL,
                )
            }
        }
        IrOp::ValueAdd(l, r) | IrOp::ArithAdd(l, r) => {
            let (l, r) = (*l, *r);
            if prof.is_some() {
                predict_add(otypes, prof, flags).result
            } else {
                predict_binary_from_children(
                    graph.node(l.node).prediction,
                    graph.node(r.node).prediction,
                    flags,
                    true,
                )
            }
        }
        IrOp::ValueSub(l, r) | IrOp::ArithSub(l, r) => {
            if prof.is_some() {
                predict_sub(otypes, prof, flags).result
            } else {
                predict_binary_from_children(
                    graph.node(l.node).prediction,
                    graph.node(r.node).prediction,
                    flags,
                    false,
                )
            }
        }
        IrOp::ValueMul(l, r) | IrOp::ArithMul(l, r) => {
            if prof.is_some() {
                predict_mul(otypes, prof, flags).result
            } else {
                predict_binary_from_children(
                    graph.node(l.node).prediction,
                    graph.node(r.node).prediction,
                    flags,
                    false,
                )
            }
        }
        IrOp::ValueDiv(l, r) | IrOp::ArithDiv(l, r) => {
            if prof.is_some() {
                predict_div(otypes, prof, flags).result
            } else {
                let lp = graph.node(l.node).prediction;
                let rp = graph.node(r.node).prediction;
                if lp.is_full_number_or_boolean_expecting_defined()
                    && rp.is_full_number_or_boolean_expecting_defined()
                {
                    SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::BYTECODE_NUMBER)
                }
            }
        }
        IrOp::ValueMod(l, r) | IrOp::ArithMod(l, r) => {
            let lp = graph.node(l.node).prediction;
            let rp = graph.node(r.node).prediction;
            if lp.is_int32_or_boolean()
                && rp.is_int32_or_boolean()
                && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
            {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
            }
        }
        IrOp::ValuePow(l, r) | IrOp::ArithPow(l, r) => {
            let lp = graph.node(l.node).prediction;
            let rp = graph.node(r.node).prediction;
            if lp.is_heap_bigint() && rp.is_heap_bigint() {
                SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
            } else if lp.is_full_number_or_boolean_expecting_defined()
                && rp.is_full_number_or_boolean_expecting_defined()
            {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
            } else {
                SpeculatedType::from_bits(
                    SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT,
                )
            }
        }
        IrOp::Inc(e) | IrOp::Dec(e) => {
            let cp = graph.node(e.node).prediction;
            if cp.is_none() {
                let op = if matches!(node.op, IrOp::Inc(_)) {
                    IncDec::Inc
                } else {
                    IncDec::Dec
                };
                predict_inc_dec(op, otypes.first, prof, flags).result
            } else if cp.is_full_number_or_boolean_expecting_defined() {
                if cp.is_int32_or_boolean_for_arithmetic()
                    && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                    && !flags.may_have_double_result()
                {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                } else if cp.intersects(SpeculatedType::INT52_ANY)
                    && flags.can_speculate_int52(RareCaseProfilingSource::AllRareCases)
                {
                    SpeculatedType::from_bits(SpeculatedType::INT52_ANY)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
                }
            } else if cp.is_heap_bigint() {
                SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
            } else {
                let mut res = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
                if flags.may_have_double_result() {
                    res = res.union(SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE));
                }
                if flags.may_have_bigint_result() {
                    res = res.union(SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT));
                }
                res
            }
        }
        IrOp::ValueNegate(e) | IrOp::ArithNegate(e) => {
            let cp = graph.node(e.node).prediction;
            if cp.is_none() {
                predict_negate(otypes.first, prof, flags).result
            } else if cp.is_int32_or_boolean()
                && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                && !flags.may_have_double_result()
            {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else if cp.intersects(SpeculatedType::INT52_ANY)
                && flags.can_speculate_int52(RareCaseProfilingSource::AllRareCases)
            {
                SpeculatedType::from_bits(SpeculatedType::INT52_ANY)
            } else if cp.is_full_number_or_boolean_expecting_defined() {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
            } else if cp.is_heap_bigint() {
                SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
            } else {
                let mut res = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
                if flags.may_have_double_result() {
                    res = res.union(SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE));
                }
                if matches!(node.op, IrOp::ValueNegate(_)) && flags.may_have_bigint_result() {
                    res = res.union(SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT));
                }
                res
            }
        }
        IrOp::ValueBitNot(e) | IrOp::ArithBitNot(e) => {
            if matches!(node.op, IrOp::ArithBitNot(_)) {
                return SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
            }
            let cp = graph.node(e.node).prediction;
            if cp.is_full_number_or_boolean_expecting_defined() {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else if cp.is_heap_bigint() {
                SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
            } else {
                predict_bitnot(otypes.first, prof, flags).result
            }
        }
        IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ValueShift(ShiftOp::URShift, _, _) => {
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
        }
        IrOp::ValueBitwise(op, l, r) => {
            if prof.is_some() {
                predict_bitwise(*op, otypes, prof, flags).result
            } else {
                let lp = graph.node(l.node).prediction;
                let rp = graph.node(r.node).prediction;
                if lp.is_full_number_or_boolean_expecting_defined()
                    && rp.is_full_number_or_boolean_expecting_defined()
                {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                } else if lp.is_heap_bigint() && rp.is_heap_bigint() {
                    SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                }
            }
        }
        IrOp::ValueShift(op, l, r) => {
            if prof.is_some() {
                predict_shift(*op, otypes, prof, flags).result
            } else {
                let lp = graph.node(l.node).prediction;
                let rp = graph.node(r.node).prediction;
                if lp.is_full_number_or_boolean_expecting_defined()
                    && rp.is_full_number_or_boolean_expecting_defined()
                {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                } else if lp.is_heap_bigint() && rp.is_heap_bigint() {
                    SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                }
            }
        }
        IrOp::UInt32ToNumber(_) => predict_uint32_to_number(prof, flags).result,
        IrOp::ToNumber(e) => {
            let cp = graph.node(e.node).prediction;
            if cp.is_int32_or_boolean()
                && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
            {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else if cp.is_full_number_or_boolean_expecting_defined() {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
            } else {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_NUMBER)
            }
        }
        IrOp::ToNumeric(e) => {
            let cp = graph.node(e.node).prediction;
            if cp.is_heap_bigint() {
                SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT)
            } else if cp.is_int32_or_boolean()
                && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
            {
                SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
            } else if cp.is_full_number_or_boolean_expecting_defined() {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
            } else {
                SpeculatedType::from_bits(
                    SpeculatedType::BYTECODE_NUMBER | SpeculatedType::HEAP_BIGINT,
                )
            }
        }
    }
}

fn predict_binary_from_children(
    lp: SpeculatedType,
    rp: SpeculatedType,
    flags: NodeFlags,
    allows_string: bool,
) -> SpeculatedType {
    if lp.is_none() || rp.is_none() {
        return SpeculatedType::none();
    }
    if lp.is_full_number_or_boolean_expecting_defined()
        && rp.is_full_number_or_boolean_expecting_defined()
    {
        if lp.is_int32_or_boolean_for_arithmetic()
            && rp.is_int32_or_boolean_for_arithmetic()
            && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
            && !flags.may_have_double_result()
        {
            return SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
        }
        return SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE);
    }
    if allows_string && (lp.is_string() || rp.is_string()) {
        return SpeculatedType::from_bits(SpeculatedType::STRING);
    }
    if lp.is_heap_bigint() && rp.is_heap_bigint() {
        return SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT);
    }
    let mut bits = SpeculatedType::INT32_ONLY;
    if flags.may_have_double_result() {
        bits |= SpeculatedType::BYTECODE_DOUBLE;
    }
    if flags.may_have_bigint_result() {
        bits |= SpeculatedType::HEAP_BIGINT;
    }
    if allows_string && flags.may_have_non_numeric_result() {
        bits |= SpeculatedType::STRING;
    }
    SpeculatedType::from_bits(bits)
}

/// Whether `node` is guaranteed not to be `-0.0` (`isNotNegZero` in
/// `DFGBackwardsPropagationPhase.cpp`).
fn is_not_neg_zero(graph: &SsaGraph, id: NodeId) -> bool {
    match &graph.node(id).op {
        IrOp::JSConstant(cv) => !cv.is_neg_zero(),
        IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ArithBitNot(_)
        | IrOp::ValueBitwise(_, _, _)
        | IrOp::ValueShift(_, _, _)
        | IrOp::ValueBitNot(_)
        | IrOp::UInt32ToNumber(_) => true,
        _ => false,
    }
}

/// Whether `node` is guaranteed not to be `+0.0` (`isNotPosZero`).
fn is_not_pos_zero(graph: &SsaGraph, id: NodeId) -> bool {
    match &graph.node(id).op {
        IrOp::JSConstant(cv) => !cv.is_pos_zero(),
        _ => false,
    }
}

/// Whether `node` is guaranteed within `[-2^32, 2^32]` (`isWithinPowerOfTwo<32>`).
fn is_within_power_of_two_32(graph: &SsaGraph, id: NodeId) -> bool {
    matches!(
        graph.node(id).op,
        IrOp::JSConstant(ConstantValue::Int32(_))
            | IrOp::ArithBitwise(_, _, _)
            | IrOp::ArithShift(_, _, _)
            | IrOp::ArithBitNot(_)
            | IrOp::UInt32ToNumber(_)
    )
}

/// Pass: `DFGBackwardsPropagationPhase` (`DFGBackwardsPropagationPhase.cpp`).
///
/// Propagates consumer usage flags backward across blocks, loops, and Phis
/// until fixed point. Returns the number of iterations executed.
pub fn perform_backwards_propagation(graph: &mut SsaGraph) -> Result<usize, PlanError> {
    let max_iters = graph.budget.max_phase_iterations.max(1);
    for iter in 1..=max_iters {
        let mut changed = false;
        let n_blocks = graph.blocks.len();
        for b_idx in (0..n_blocks).rev() {
            if !graph.blocks[b_idx].reachable {
                continue;
            }
            let node_ids = graph.blocks[b_idx].nodes.clone();
            for &nid in node_ids.iter().rev() {
                if !graph.node(nid).alive {
                    continue;
                }
                let node_flags = graph.node(nid).flags;
                let mut merge_child = |g: &mut SsaGraph, child: NodeId, add_bits: u32| {
                    let old = g.node(child).flags.bits();
                    g.node_mut(child).flags.merge(add_bits);
                    if g.node(child).flags.bits() != old {
                        changed = true;
                    }
                };
                match graph.node(nid).op.clone() {
                    IrOp::Return(e)
                    | IrOp::Throw(e)
                    | IrOp::ThrowStaticError { message: e, .. } => {
                        merge_child(graph, e.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                    }
                    IrOp::Branch { condition, .. } => {
                        // Branch truthiness does not distinguish -0 from +0.
                        merge_child(
                            graph,
                            condition.node,
                            NodeFlags::BYTECODE_USES_AS_VALUE & !NodeFlags::BYTECODE_NEEDS_NEG_ZERO,
                        );
                    }
                    IrOp::Upsilon { value, phi } => {
                        let phi_back = graph.node(phi).flags.back_prop_flags().bits();
                        merge_child(graph, value.node, phi_back);
                    }
                    IrOp::Identity(e) | IrOp::Check(e) => {
                        merge_child(graph, e.node, node_flags.back_prop_flags().bits());
                    }
                    IrOp::ValueBitNot(e) | IrOp::ArithBitNot(e) => {
                        let propagated = bitnot_backward_flags(node_flags);
                        merge_child(graph, e.node, propagated.bits());
                    }
                    IrOp::ValueBitwise(_, l, r) | IrOp::ArithBitwise(_, l, r) => {
                        let propagated = bitwise_backward_flags(node_flags);
                        merge_child(graph, l.node, propagated.bits());
                        merge_child(graph, r.node, propagated.bits());
                    }
                    IrOp::ValueShift(_, l, r) | IrOp::ArithShift(_, l, r) => {
                        let propagated = shift_backward_flags(node_flags);
                        merge_child(graph, l.node, propagated.bits());
                        merge_child(graph, r.node, propagated.bits());
                    }
                    IrOp::UInt32ToNumber(e) => {
                        let propagated = uint32_to_number_backward_flags(node_flags);
                        merge_child(graph, e.node, propagated.bits());
                    }
                    IrOp::ValueNegate(e) | IrOp::ArithNegate(e) => {
                        let propagated = negate_backward_flags(node_flags);
                        merge_child(graph, e.node, propagated.bits());
                    }
                    IrOp::Inc(e) | IrOp::Dec(e) => {
                        let within = is_within_power_of_two_32(graph, e.node);
                        let propagated = inc_dec_backward_flags(node_flags, within, true);
                        merge_child(graph, e.node, propagated.bits());
                    }
                    IrOp::ValueAdd(l, r) | IrOp::ArithAdd(l, r) => {
                        let mut f = node_flags.back_prop_flags();
                        f.clear(NodeFlags::BYTECODE_USES_AS_OTHER);
                        if is_not_neg_zero(graph, l.node) || is_not_neg_zero(graph, r.node) {
                            f.clear(NodeFlags::BYTECODE_NEEDS_NEG_ZERO);
                        }
                        if !is_within_power_of_two_32(graph, l.node)
                            && !is_within_power_of_two_32(graph, r.node)
                        {
                            f.merge(NodeFlags::BYTECODE_USES_AS_NUMBER);
                        }
                        f.merge(NodeFlags::BYTECODE_NEEDS_NAN_OR_INFINITY);
                        merge_child(graph, l.node, f.bits());
                        merge_child(graph, r.node, f.bits());
                    }
                    IrOp::ValueSub(l, r) | IrOp::ArithSub(l, r) => {
                        let mut f = node_flags.back_prop_flags();
                        f.clear(NodeFlags::BYTECODE_USES_AS_OTHER);
                        if is_not_neg_zero(graph, l.node) || is_not_pos_zero(graph, r.node) {
                            f.clear(NodeFlags::BYTECODE_NEEDS_NEG_ZERO);
                        }
                        if !is_within_power_of_two_32(graph, l.node)
                            && !is_within_power_of_two_32(graph, r.node)
                        {
                            f.merge(NodeFlags::BYTECODE_USES_AS_NUMBER);
                        }
                        f.merge(NodeFlags::BYTECODE_NEEDS_NAN_OR_INFINITY);
                        merge_child(graph, l.node, f.bits());
                        merge_child(graph, r.node, f.bits());
                    }
                    IrOp::ValueMul(l, r) | IrOp::ArithMul(l, r) => {
                        let mut f = node_flags.back_prop_flags();
                        f.merge(
                            NodeFlags::BYTECODE_USES_AS_NUMBER
                                | NodeFlags::BYTECODE_NEEDS_NEG_ZERO
                                | NodeFlags::BYTECODE_NEEDS_NAN_OR_INFINITY,
                        );
                        merge_child(graph, l.node, f.bits());
                        merge_child(graph, r.node, f.bits());
                    }
                    IrOp::ValueDiv(l, r)
                    | IrOp::ArithDiv(l, r)
                    | IrOp::ValueMod(l, r)
                    | IrOp::ArithMod(l, r)
                    | IrOp::ValuePow(l, r)
                    | IrOp::ArithPow(l, r)
                    | IrOp::CompareStrictEq(l, r)
                    | IrOp::CompareEq(l, r)
                    | IrOp::CompareRel(_, l, r)
                    | IrOp::CompareBelow(l, r)
                    | IrOp::CompareBelowEq(l, r) => {
                        merge_child(graph, l.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        merge_child(graph, r.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                    }
                    IrOp::LogicalNot(e)
                    | IrOp::CompareEqNull(e)
                    | IrOp::TypeTest(_, e)
                    | IrOp::Pred(_, e)
                    | IrOp::ToNumber(e)
                    | IrOp::ToNumeric(e)
                    | IrOp::ToString(e)
                    | IrOp::TypeOf(e)
                    | IrOp::ToPrimitive(_, e)
                    | IrOp::ToPropKeyOrNumber(e)
                    | IrOp::GetById { base: e, .. }
                    | IrOp::GetByOffset { base: e, .. }
                    | IrOp::GetArrayLength { base: e, .. }
                    | IrOp::CheckStructure { base: e, .. }
                    | IrOp::CheckArray { base: e, .. }
                    | IrOp::CheckNotHole(e)
                    | IrOp::CheckFunction { callee: e, .. } => {
                        merge_child(graph, e.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                    }
                    IrOp::PutById { base, value, .. } | IrOp::PutByOffset { base, value, .. } => {
                        merge_child(graph, base.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        merge_child(graph, value.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                    }
                    IrOp::GetByVal {
                        base,
                        index,
                        array_mode,
                    } => {
                        merge_child(graph, base.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        let idx_flags = if array_mode.is_dense() {
                            NodeFlags::BYTECODE_USES_AS_ARRAY_INDEX
                                | NodeFlags::BYTECODE_USES_AS_INT
                        } else {
                            NodeFlags::BYTECODE_USES_AS_VALUE
                        };
                        merge_child(graph, index.node, idx_flags);
                    }
                    IrOp::PutByVal {
                        base,
                        index,
                        value,
                        array_mode,
                        ..
                    } => {
                        merge_child(graph, base.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        let idx_flags = if array_mode.is_dense() {
                            NodeFlags::BYTECODE_USES_AS_ARRAY_INDEX
                                | NodeFlags::BYTECODE_USES_AS_INT
                        } else {
                            NodeFlags::BYTECODE_USES_AS_VALUE
                        };
                        merge_child(graph, index.node, idx_flags);
                        merge_child(graph, value.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                    }
                    IrOp::CheckInBounds { index, length } => {
                        merge_child(
                            graph,
                            index.node,
                            NodeFlags::BYTECODE_USES_AS_ARRAY_INDEX
                                | NodeFlags::BYTECODE_USES_AS_INT,
                        );
                        merge_child(graph, length.node, NodeFlags::BYTECODE_USES_AS_INT);
                    }
                    IrOp::Call {
                        callee,
                        receiver,
                        args,
                        ..
                    } => {
                        merge_child(graph, callee.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        merge_child(graph, receiver.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        for arg in args {
                            merge_child(graph, arg.node, NodeFlags::BYTECODE_USES_AS_VALUE);
                        }
                    }
                    IrOp::GetArgument { .. }
                    | IrOp::JSConstant(_)
                    | IrOp::Phi { .. }
                    | IrOp::LoopHint
                    | IrOp::Jump { .. }
                    | IrOp::Unreachable => {}
                }
            }
        }
        if !changed {
            return Ok(iter);
        }
    }
    Err(PlanError::BudgetExceeded {
        phase: "BackwardsPropagation",
        limit: max_iters,
    })
}

/// Pass: `DFGFixupPhase` (`DFGFixupPhase.cpp`) without inline-cache profiles.
pub fn perform_fixup(graph: &mut SsaGraph, exit_profile: &ExitProfile) -> Result<usize, PlanError> {
    perform_fixup_with_profiles(graph, exit_profile, &DfgProfileData::empty())
}

/// Pass: `DFGFixupPhase` (`DFGFixupPhase.cpp`) with explicit property, array,
/// and call inline-cache profiles.
///
/// Rewrites pre-fixup `Value*` / `Inc` / `Dec` / `GetById` / `PutById` /
/// `GetArrayLength` / `GetByVal` / `PutByVal` / `Call` nodes into guarded
/// typed/offset/dense/monomorphic forms whenever feedback is valid and no
/// disqualifying exit has been recorded. Returns the count of rewritten nodes.
pub fn perform_fixup_with_profiles(
    graph: &mut SsaGraph,
    exit_profile: &ExitProfile,
    profiles: &DfgProfileData,
) -> Result<usize, PlanError> {
    let mut rewrites = 0usize;
    let n_blocks = graph.blocks.len();
    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let original_nodes = graph.blocks[b_idx].nodes.clone();
        for nid in original_nodes {
            if !graph.node(nid).alive {
                continue;
            }
            let origin = graph.node(nid).origin;
            let has_bad_type = exit_profile.has_exit_site(origin.semantic, ExitKind::BadType);
            let flags = graph.node(nid).flags;
            let prof = graph.node(nid).binary_profile;
            let otypes = graph
                .node(nid)
                .operand_types
                .unwrap_or_else(|| OperandTypes::new(ResultType::unknown(), ResultType::unknown()));

            match graph.node(nid).op.clone() {
                IrOp::ValueAdd(l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let pred = if prof.is_some() {
                        Some(predict_add(otypes, prof, flags))
                    } else {
                        let lp = graph.node(l.node).prediction;
                        let rp = graph.node(r.node).prediction;
                        if lp.is_int32_or_boolean()
                            && rp.is_int32_or_boolean()
                            && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                            && !flags.may_have_double_result()
                        {
                            Some(predict_add(
                                OperandTypes::new(
                                    ResultType::number_is_int32(),
                                    ResultType::number_is_int32(),
                                ),
                                Some(crate::baseline::BinaryArithProfile::with_observed_types(
                                    crate::baseline::ObservedType::INT32,
                                    crate::baseline::ObservedType::INT32,
                                )),
                                flags,
                            ))
                        } else if lp.is_full_number_or_boolean_expecting_defined()
                            && rp.is_full_number_or_boolean_expecting_defined()
                        {
                            Some(predict_add(
                                OperandTypes::new(ResultType::number(), ResultType::number()),
                                Some(crate::baseline::BinaryArithProfile::with_observed_types(
                                    crate::baseline::ObservedType::NUMBER,
                                    crate::baseline::ObservedType::NUMBER,
                                )),
                                flags,
                            ))
                        } else {
                            None
                        }
                    };
                    if let Some(p) = pred {
                        match p.kind {
                            ResultKind::Int32Checked => {
                                let n = graph.node_mut(nid);
                                n.op = IrOp::ArithAdd(
                                    Edge::new(l.node, UseKind::Int32),
                                    Edge::new(r.node, UseKind::Int32),
                                );
                                n.arith_mode = ArithMode::CheckOverflow;
                                n.effects.clobbers_world = false;
                                n.effects.may_exit = true;
                                n.effects.must_generate = true;
                                rewrites += 1;
                            }
                            ResultKind::Int52Checked => {
                                let n = graph.node_mut(nid);
                                n.op = IrOp::ArithAdd(
                                    Edge::new(l.node, UseKind::Int52Rep),
                                    Edge::new(r.node, UseKind::Int52Rep),
                                );
                                n.arith_mode = ArithMode::CheckOverflow;
                                n.effects.clobbers_world = false;
                                n.effects.may_exit = true;
                                n.effects.must_generate = true;
                                rewrites += 1;
                            }
                            ResultKind::Double => {
                                let n = graph.node_mut(nid);
                                n.op = IrOp::ArithAdd(
                                    Edge::new(l.node, UseKind::DoubleRep),
                                    Edge::new(r.node, UseKind::DoubleRep),
                                );
                                n.arith_mode = ArithMode::Unchecked;
                                n.effects.clobbers_world = false;
                                n.effects.may_exit = true;
                                n.effects.must_generate = false;
                                rewrites += 1;
                            }
                            ResultKind::HeapBigInt => {
                                let n = graph.node_mut(nid);
                                n.op = IrOp::ValueAdd(
                                    Edge::new(l.node, UseKind::HeapBigInt),
                                    Edge::new(r.node, UseKind::HeapBigInt),
                                );
                                n.effects.clobbers_world = false;
                                n.effects.may_exit = true;
                                n.effects.must_generate = false;
                                rewrites += 1;
                            }
                            ResultKind::String | ResultKind::Value | ResultKind::Boolean => {}
                        }
                    }
                }
                IrOp::ValueSub(l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let lp = graph.node(l.node).prediction;
                    let rp = graph.node(r.node).prediction;
                    let kind = if prof.is_some() {
                        predict_sub(otypes, prof, flags).kind
                    } else if lp.is_int32_or_boolean()
                        && rp.is_int32_or_boolean()
                        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                        && !flags.may_have_double_result()
                    {
                        ResultKind::Int32Checked
                    } else if lp.is_full_number_or_boolean_expecting_defined()
                        && rp.is_full_number_or_boolean_expecting_defined()
                    {
                        ResultKind::Double
                    } else if lp.is_heap_bigint() && rp.is_heap_bigint() {
                        ResultKind::HeapBigInt
                    } else {
                        ResultKind::Value
                    };
                    match kind {
                        ResultKind::Int32Checked => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithSub(
                                Edge::new(l.node, UseKind::Int32),
                                Edge::new(r.node, UseKind::Int32),
                            );
                            n.arith_mode = ArithMode::CheckOverflow;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = true;
                            rewrites += 1;
                        }
                        ResultKind::Int52Checked => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithSub(
                                Edge::new(l.node, UseKind::Int52Rep),
                                Edge::new(r.node, UseKind::Int52Rep),
                            );
                            n.arith_mode = ArithMode::CheckOverflow;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = true;
                            rewrites += 1;
                        }
                        ResultKind::Double => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithSub(
                                Edge::new(l.node, UseKind::DoubleRep),
                                Edge::new(r.node, UseKind::DoubleRep),
                            );
                            n.arith_mode = ArithMode::Unchecked;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        ResultKind::HeapBigInt => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ValueSub(
                                Edge::new(l.node, UseKind::HeapBigInt),
                                Edge::new(r.node, UseKind::HeapBigInt),
                            );
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        ResultKind::String | ResultKind::Value | ResultKind::Boolean => {}
                    }
                }
                IrOp::ValueMul(l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let lp = graph.node(l.node).prediction;
                    let rp = graph.node(r.node).prediction;
                    let kind = if prof.is_some() {
                        predict_mul(otypes, prof, flags).kind
                    } else if lp.is_int32_or_boolean()
                        && rp.is_int32_or_boolean()
                        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                        && !flags.may_have_double_result()
                    {
                        ResultKind::Int32Checked
                    } else if lp.is_full_number_or_boolean_expecting_defined()
                        && rp.is_full_number_or_boolean_expecting_defined()
                    {
                        ResultKind::Double
                    } else {
                        ResultKind::Value
                    };
                    match kind {
                        ResultKind::Int32Checked => {
                            let mode = if flags.bytecode_can_ignore_negative_zero() {
                                ArithMode::CheckOverflow
                            } else {
                                ArithMode::CheckOverflowAndNegativeZero
                            };
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithMul(
                                Edge::new(l.node, UseKind::Int32),
                                Edge::new(r.node, UseKind::Int32),
                            );
                            n.arith_mode = mode;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = true;
                            rewrites += 1;
                        }
                        ResultKind::Double => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithMul(
                                Edge::new(l.node, UseKind::DoubleRep),
                                Edge::new(r.node, UseKind::DoubleRep),
                            );
                            n.arith_mode = ArithMode::Unchecked;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        ResultKind::HeapBigInt => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ValueMul(
                                Edge::new(l.node, UseKind::HeapBigInt),
                                Edge::new(r.node, UseKind::HeapBigInt),
                            );
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        _ => {}
                    }
                }
                IrOp::ValueDiv(l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let lp = graph.node(l.node).prediction;
                    let rp = graph.node(r.node).prediction;
                    let kind = if prof.is_some() {
                        predict_div(otypes, prof, flags).kind
                    } else if lp.is_full_number_or_boolean_expecting_defined()
                        && rp.is_full_number_or_boolean_expecting_defined()
                    {
                        ResultKind::Double
                    } else {
                        ResultKind::Value
                    };
                    match kind {
                        ResultKind::Int32Checked => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithDiv(
                                Edge::new(l.node, UseKind::Int32),
                                Edge::new(r.node, UseKind::Int32),
                            );
                            n.arith_mode = ArithMode::CheckOverflowAndNegativeZero;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = true;
                            rewrites += 1;
                        }
                        ResultKind::Double => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithDiv(
                                Edge::new(l.node, UseKind::DoubleRep),
                                Edge::new(r.node, UseKind::DoubleRep),
                            );
                            n.arith_mode = ArithMode::Unchecked;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        _ => {}
                    }
                }
                IrOp::Inc(e) | IrOp::Dec(e) => {
                    if has_bad_type {
                        continue;
                    }
                    let is_inc = matches!(graph.node(nid).op, IrOp::Inc(_));
                    let cp = graph.node(e.node).prediction;
                    if cp.is_heap_bigint() {
                        let one = insert_constant_before(
                            graph,
                            bid,
                            nid,
                            ConstantValue::BigInt(Some(1)),
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        let (c1, c2) = (
                            Edge::new(e.node, UseKind::HeapBigInt),
                            Edge::new(one, UseKind::HeapBigInt),
                        );
                        n.op = if is_inc {
                            IrOp::ValueAdd(c1, c2)
                        } else {
                            IrOp::ValueSub(c1, c2)
                        };
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    } else if cp.is_int32_or_boolean()
                        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                        && !flags.may_have_double_result()
                    {
                        let one = insert_constant_before(
                            graph,
                            bid,
                            nid,
                            ConstantValue::Int32(1),
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        let (c1, c2) = (
                            Edge::new(e.node, UseKind::Int32),
                            Edge::new(one, UseKind::Int32),
                        );
                        n.op = if is_inc {
                            IrOp::ArithAdd(c1, c2)
                        } else {
                            IrOp::ArithSub(c1, c2)
                        };
                        n.arith_mode = ArithMode::CheckOverflow;
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = true;
                        rewrites += 1;
                    } else if cp.is_full_number_or_boolean_expecting_defined() {
                        let one = insert_constant_before(
                            graph,
                            bid,
                            nid,
                            ConstantValue::from_f64(1.0),
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        let (c1, c2) = (
                            Edge::new(e.node, UseKind::DoubleRep),
                            Edge::new(one, UseKind::DoubleRep),
                        );
                        n.op = if is_inc {
                            IrOp::ArithAdd(c1, c2)
                        } else {
                            IrOp::ArithSub(c1, c2)
                        };
                        n.arith_mode = ArithMode::Unchecked;
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    }
                }
                IrOp::ValueNegate(e) => {
                    if has_bad_type {
                        continue;
                    }
                    let cp = graph.node(e.node).prediction;
                    if cp.is_int32_or_boolean()
                        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
                        && !flags.may_have_double_result()
                    {
                        let mode = if flags.bytecode_can_ignore_negative_zero() {
                            ArithMode::CheckOverflow
                        } else {
                            ArithMode::CheckOverflowAndNegativeZero
                        };
                        let n = graph.node_mut(nid);
                        n.op = IrOp::ArithNegate(Edge::new(e.node, UseKind::Int32));
                        n.arith_mode = mode;
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = true;
                        rewrites += 1;
                    } else if cp.is_full_number_or_boolean_expecting_defined() {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::ArithNegate(Edge::new(e.node, UseKind::DoubleRep));
                        n.arith_mode = ArithMode::NotSet;
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    }
                }
                IrOp::ValueBitNot(e) => {
                    if has_bad_type {
                        continue;
                    }
                    let cp = graph.node(e.node).prediction;
                    if cp.is_heap_bigint() {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::ValueBitNot(Edge::new(e.node, UseKind::HeapBigInt));
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = true;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    } else if cp.is_full_number_or_boolean_expecting_defined() {
                        let known = cp.is_int32_or_boolean()
                            && matches!(
                                graph.node(e.node).op,
                                IrOp::JSConstant(ConstantValue::Int32(_))
                            );
                        let use_kind = if known {
                            UseKind::KnownInt32
                        } else {
                            UseKind::Int32Truncate
                        };
                        let n = graph.node_mut(nid);
                        n.op = IrOp::ArithBitNot(Edge::new(e.node, use_kind));
                        n.arith_mode = ArithMode::Unchecked;
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = !known;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    }
                }
                IrOp::ValueBitwise(op, l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let lp = graph.node(l.node).prediction;
                    let rp = graph.node(r.node).prediction;
                    let kind = if prof.is_some() {
                        predict_bitwise(op, otypes, prof, flags).kind
                    } else if lp.is_full_number_or_boolean_expecting_defined()
                        && rp.is_full_number_or_boolean_expecting_defined()
                    {
                        ResultKind::Int32Checked
                    } else if lp.is_heap_bigint() && rp.is_heap_bigint() {
                        ResultKind::HeapBigInt
                    } else {
                        ResultKind::Value
                    };
                    match kind {
                        ResultKind::Int32Checked => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithBitwise(
                                op,
                                Edge::new(l.node, UseKind::Int32Truncate),
                                Edge::new(r.node, UseKind::Int32Truncate),
                            );
                            n.arith_mode = ArithMode::Unchecked;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        ResultKind::HeapBigInt => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ValueBitwise(
                                op,
                                Edge::new(l.node, UseKind::HeapBigInt),
                                Edge::new(r.node, UseKind::HeapBigInt),
                            );
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        _ => {}
                    }
                }
                IrOp::ValueShift(op, l, r) => {
                    if has_bad_type {
                        continue;
                    }
                    let lp = graph.node(l.node).prediction;
                    let rp = graph.node(r.node).prediction;
                    let kind = if prof.is_some() {
                        predict_shift(op, otypes, prof, flags).kind
                    } else if lp.is_full_number_or_boolean_expecting_defined()
                        && rp.is_full_number_or_boolean_expecting_defined()
                    {
                        ResultKind::Int32Checked
                    } else if op != ShiftOp::URShift && lp.is_heap_bigint() && rp.is_heap_bigint() {
                        ResultKind::HeapBigInt
                    } else {
                        ResultKind::Value
                    };
                    match kind {
                        ResultKind::Int32Checked => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ArithShift(
                                op,
                                Edge::new(l.node, UseKind::Int32Truncate),
                                Edge::new(r.node, UseKind::Int32Truncate),
                            );
                            n.arith_mode = ArithMode::Unchecked;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        ResultKind::HeapBigInt if op != ShiftOp::URShift => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::ValueShift(
                                op,
                                Edge::new(l.node, UseKind::HeapBigInt),
                                Edge::new(r.node, UseKind::HeapBigInt),
                            );
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = true;
                            n.effects.must_generate = false;
                            rewrites += 1;
                        }
                        _ => {}
                    }
                }
                IrOp::UInt32ToNumber(e) => {
                    let pred = predict_uint32_to_number(prof, flags);
                    let n = graph.node_mut(nid);
                    n.op = IrOp::UInt32ToNumber(Edge::new(e.node, UseKind::Int32Truncate));
                    n.arith_mode = pred.arith_mode;
                    n.prediction = pred.result;
                    n.effects.clobbers_world = false;
                    n.effects.may_exit = should_check_overflow(pred.arith_mode);
                    n.effects.must_generate = n.effects.may_exit;
                    rewrites += 1;
                }
                IrOp::ToNumber(e) | IrOp::ToNumeric(e) | IrOp::ToPropKeyOrNumber(e) => {
                    if has_bad_type {
                        continue;
                    }
                    let cp = graph.node(e.node).prediction;
                    if cp.is_int32_or_boolean() && !cp.intersects(SpeculatedType::BOOLEAN) {
                        // Already Int32: ToNumber/ToNumeric/ToPropKeyOrNumber is a pure
                        // identity with an Int32 check (or no check if constant).
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Identity(Edge::new(e.node, UseKind::Int32));
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = false;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    } else if cp.is_full_number_or_boolean_expecting_defined()
                        && !cp.intersects(SpeculatedType::BOOLEAN)
                    {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Identity(Edge::new(e.node, UseKind::DoubleRep));
                        n.effects.clobbers_world = false;
                        n.effects.may_exit = false;
                        n.effects.must_generate = false;
                        rewrites += 1;
                    }
                }
                IrOp::ToPrimitive(conv_kind, e) => {
                    if !has_bad_type && matches!(e.use_kind, UseKind::Untyped) {
                        let cp = graph.node(e.node).prediction;
                        let use_kind = if cp.is_int32_or_boolean()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::Int32)
                        } else if cp.is_full_number_or_boolean_expecting_defined()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::DoubleRep)
                        } else {
                            None
                        };
                        if let Some(uk) = use_kind {
                            let n = graph.node_mut(nid);
                            match conv_kind {
                                super::graph::ConvKind::ToPrimitive => {
                                    n.op = IrOp::Identity(Edge::new(e.node, uk));
                                    n.effects = NodeEffects {
                                        must_generate: false,
                                        clobbers_world: false,
                                        may_exit: true,
                                    };
                                }
                                super::graph::ConvKind::ToPropertyKey => {
                                    n.op = IrOp::ToPrimitive(conv_kind, Edge::new(e.node, uk));
                                    n.effects = NodeEffects {
                                        must_generate: false,
                                        clobbers_world: false,
                                        may_exit: true,
                                    };
                                }
                            }
                            rewrites += 1;
                        }
                    }
                }
                IrOp::TypeTest(kind, e) => {
                    if !has_bad_type && matches!(e.use_kind, UseKind::Untyped) {
                        let cp = graph.node(e.node).prediction;
                        let use_kind = if cp.is_int32_or_boolean()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::Int32)
                        } else if cp.is_full_number_or_boolean_expecting_defined()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::DoubleRep)
                        } else {
                            None
                        };
                        if let Some(uk) = use_kind {
                            let result = matches!(kind, TypeTestKind::IsNumber);
                            insert_node_before(
                                graph,
                                bid,
                                nid,
                                IrOp::Check(Edge::new(e.node, uk)),
                                origin,
                            )?;
                            let n = graph.node_mut(nid);
                            n.op = IrOp::JSConstant(ConstantValue::Boolean(result));
                            n.prediction = SpeculatedType::from_bits(SpeculatedType::BOOLEAN);
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: false,
                            };
                            rewrites += 1;
                        }
                    }
                }
                IrOp::CompareEqNull(e) => {
                    if !has_bad_type && matches!(e.use_kind, UseKind::Untyped) {
                        let cp = graph.node(e.node).prediction;
                        let use_kind = if cp.is_int32_or_boolean()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::Int32)
                        } else if cp.is_full_number_or_boolean_expecting_defined()
                            && !cp.intersects(SpeculatedType::BOOLEAN)
                        {
                            Some(UseKind::DoubleRep)
                        } else {
                            None
                        };
                        if let Some(uk) = use_kind {
                            insert_node_before(
                                graph,
                                bid,
                                nid,
                                IrOp::Check(Edge::new(e.node, uk)),
                                origin,
                            )?;
                            let n = graph.node_mut(nid);
                            n.op = IrOp::JSConstant(ConstantValue::Boolean(false));
                            n.prediction = SpeculatedType::from_bits(SpeculatedType::BOOLEAN);
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: false,
                            };
                            rewrites += 1;
                        }
                    }
                }
                IrOp::CompareRel(rel_op, l, r) => {
                    if !has_bad_type
                        && matches!(l.use_kind, UseKind::Untyped)
                        && matches!(r.use_kind, UseKind::Untyped)
                    {
                        let lp = graph.node(l.node).prediction;
                        let rp = graph.node(r.node).prediction;
                        let l_int32 =
                            lp.is_int32_or_boolean() && !lp.intersects(SpeculatedType::BOOLEAN);
                        let r_int32 =
                            rp.is_int32_or_boolean() && !rp.intersects(SpeculatedType::BOOLEAN);
                        let l_num = lp.is_full_number_or_boolean_expecting_defined()
                            && !lp.intersects(SpeculatedType::BOOLEAN);
                        let r_num = rp.is_full_number_or_boolean_expecting_defined()
                            && !rp.intersects(SpeculatedType::BOOLEAN);
                        let use_kind = if l_int32 && r_int32 {
                            Some(UseKind::Int32)
                        } else if l_num && r_num {
                            Some(UseKind::DoubleRep)
                        } else {
                            None
                        };
                        if let Some(uk) = use_kind {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::CompareRel(
                                rel_op,
                                Edge::new(l.node, uk),
                                Edge::new(r.node, uk),
                            );
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: true,
                            };
                            rewrites += 1;
                        }
                    }
                }
                IrOp::CompareEq(l, r) => {
                    if !has_bad_type
                        && matches!(l.use_kind, UseKind::Untyped)
                        && matches!(r.use_kind, UseKind::Untyped)
                    {
                        let lp = graph.node(l.node).prediction;
                        let rp = graph.node(r.node).prediction;
                        let l_int32 =
                            lp.is_int32_or_boolean() && !lp.intersects(SpeculatedType::BOOLEAN);
                        let r_int32 =
                            rp.is_int32_or_boolean() && !rp.intersects(SpeculatedType::BOOLEAN);
                        let l_num = lp.is_full_number_or_boolean_expecting_defined()
                            && !lp.intersects(SpeculatedType::BOOLEAN);
                        let r_num = rp.is_full_number_or_boolean_expecting_defined()
                            && !rp.intersects(SpeculatedType::BOOLEAN);
                        let use_kind = if l_int32 && r_int32 {
                            Some(UseKind::Int32)
                        } else if l_num && r_num {
                            Some(UseKind::DoubleRep)
                        } else {
                            None
                        };
                        if let Some(uk) = use_kind {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::CompareEq(Edge::new(l.node, uk), Edge::new(r.node, uk));
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: true,
                            };
                            rewrites += 1;
                        }
                    }
                }
                IrOp::GetById { base, property } => {
                    let is_length = graph.property_name(property) == Some("length");
                    if is_length
                        && !exit_profile.has_exit_site(origin.semantic, ExitKind::BadIndexingType)
                        && let Some(ArrayAccessFeedback::Dense { mode, .. }) =
                            profiles.array_sites.get(&origin.semantic)
                        && mode.is_dense()
                    {
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckArray {
                                base,
                                array_mode: *mode,
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::GetArrayLength {
                            base,
                            array_mode: *mode,
                        };
                        n.prediction = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
                        n.effects = NodeEffects {
                            must_generate: false,
                            clobbers_world: false,
                            may_exit: false,
                        };
                        rewrites += 1;
                        continue;
                    }
                    if exit_profile.has_exit_site(origin.semantic, ExitKind::BadCache) {
                        continue;
                    }
                    match profiles.property_sites.get(&origin.semantic) {
                        Some(PropertyAccessFeedback::StructureLoad {
                            structure,
                            offset,
                            prototype_chain,
                            watchpoint_valid: true,
                            result_prediction,
                        }) => {
                            insert_node_before(
                                graph,
                                bid,
                                nid,
                                IrOp::CheckStructure {
                                    base,
                                    expected: *structure,
                                    prototype_chain: *prototype_chain,
                                },
                                origin,
                            )?;
                            let n = graph.node_mut(nid);
                            n.op = IrOp::GetByOffset {
                                base,
                                property,
                                offset: *offset,
                                structure: *structure,
                                prototype_holder: None,
                            };
                            if !result_prediction.is_none() {
                                n.prediction = *result_prediction;
                            }
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: false,
                            };
                            rewrites += 1;
                        }
                        Some(PropertyAccessFeedback::PrototypeLoad {
                            receiver_structure,
                            holder_structure,
                            holder_offset,
                            prototype_chain,
                            watchpoint_valid: true,
                            result_prediction,
                        }) => {
                            insert_node_before(
                                graph,
                                bid,
                                nid,
                                IrOp::CheckStructure {
                                    base,
                                    expected: *receiver_structure,
                                    prototype_chain: Some(*prototype_chain),
                                },
                                origin,
                            )?;
                            let n = graph.node_mut(nid);
                            n.op = IrOp::GetByOffset {
                                base,
                                property,
                                offset: *holder_offset,
                                structure: *receiver_structure,
                                prototype_holder: Some(*holder_structure),
                            };
                            if !result_prediction.is_none() {
                                n.prediction = *result_prediction;
                            }
                            n.effects = NodeEffects {
                                must_generate: false,
                                clobbers_world: false,
                                may_exit: false,
                            };
                            rewrites += 1;
                        }
                        _ => {}
                    }
                }
                IrOp::PutById {
                    base,
                    property,
                    value,
                    ..
                } => {
                    if exit_profile.has_exit_site(origin.semantic, ExitKind::BadCache) {
                        continue;
                    }
                    if let Some(PropertyAccessFeedback::StructureStore {
                        structure,
                        offset,
                        transition_to,
                        prototype_chain,
                        watchpoint_valid: true,
                    }) = profiles.property_sites.get(&origin.semantic)
                    {
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckStructure {
                                base,
                                expected: *structure,
                                prototype_chain: *prototype_chain,
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::PutByOffset {
                            base,
                            property,
                            offset: *offset,
                            value,
                            structure: *structure,
                            transition_to: *transition_to,
                        };
                        n.effects = NodeEffects {
                            must_generate: true,
                            clobbers_world: false,
                            may_exit: false,
                        };
                        rewrites += 1;
                    }
                }
                IrOp::GetArrayLength { base, array_mode } => {
                    if array_mode.is_dense()
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::BadIndexingType)
                    {
                        continue;
                    }
                    if let Some(ArrayAccessFeedback::Dense { mode, .. }) =
                        profiles.array_sites.get(&origin.semantic)
                        && mode.is_dense()
                    {
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckArray {
                                base,
                                array_mode: *mode,
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::GetArrayLength {
                            base,
                            array_mode: *mode,
                        };
                        n.prediction = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
                        n.effects = NodeEffects {
                            must_generate: false,
                            clobbers_world: false,
                            may_exit: false,
                        };
                        rewrites += 1;
                    }
                }
                IrOp::GetByVal {
                    base,
                    index,
                    array_mode,
                } => {
                    if array_mode.is_dense()
                        || has_bad_type
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::BadIndexingType)
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::OutOfBounds)
                    {
                        continue;
                    }
                    if let Some(ArrayAccessFeedback::Dense {
                        mode,
                        result_prediction,
                    }) = profiles.array_sites.get(&origin.semantic)
                        && mode.is_dense()
                        && mode.is_in_bounds()
                    {
                        let effective_mode =
                            if exit_profile.has_exit_site(origin.semantic, ExitKind::Hole) {
                                if mode.sane_chain {
                                    mode.with_sane_chain()
                                } else {
                                    // Prototype chain may contain indexed properties: cannot
                                    // safely ignore holes; fall back to generic GetByVal.
                                    continue;
                                }
                            } else {
                                *mode
                            };
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckArray {
                                base,
                                array_mode: effective_mode,
                            },
                            origin,
                        )?;
                        let len_id = insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::GetArrayLength {
                                base,
                                array_mode: effective_mode,
                            },
                            origin,
                        )?;
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckInBounds {
                                index: Edge::new(index.node, UseKind::ArrayIndex),
                                length: Edge::new(len_id, UseKind::KnownInt32),
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::GetByVal {
                            base,
                            index: Edge::new(index.node, UseKind::ArrayIndex),
                            array_mode: effective_mode,
                        };
                        n.prediction = if !result_prediction.is_none()
                            && !exit_profile.has_exit_site(origin.semantic, ExitKind::Hole)
                        {
                            *result_prediction
                        } else {
                            effective_mode.load_prediction()
                        };
                        n.effects = NodeEffects {
                            must_generate: effective_mode.hole_check_required,
                            clobbers_world: false,
                            may_exit: effective_mode.hole_check_required,
                        };
                        rewrites += 1;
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
                    if array_mode.is_dense()
                        || has_bad_type
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::BadIndexingType)
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::OutOfBounds)
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::Hole)
                    {
                        continue;
                    }
                    if let Some(ArrayAccessFeedback::Dense { mode, .. }) =
                        profiles.array_sites.get(&origin.semantic)
                        && mode.is_dense()
                        && mode.is_in_bounds()
                    {
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckArray {
                                base,
                                array_mode: *mode,
                            },
                            origin,
                        )?;
                        let len_id = insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::GetArrayLength {
                                base,
                                array_mode: *mode,
                            },
                            origin,
                        )?;
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckInBounds {
                                index: Edge::new(index.node, UseKind::ArrayIndex),
                                length: Edge::new(len_id, UseKind::KnownInt32),
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::PutByVal {
                            base,
                            index: Edge::new(index.node, UseKind::ArrayIndex),
                            value: Edge::new(value.node, mode.store_value_use_kind()),
                            array_mode: *mode,
                            strict,
                            direct,
                        };
                        n.effects = NodeEffects {
                            must_generate: true,
                            clobbers_world: false,
                            may_exit: true,
                        };
                        rewrites += 1;
                    }
                }
                IrOp::Call {
                    callee,
                    receiver,
                    args,
                    monomorphic_target,
                } => {
                    if monomorphic_target.is_some()
                        || exit_profile.has_exit_site(origin.semantic, ExitKind::BadFunction)
                    {
                        continue;
                    }
                    if let Some(CallFeedback::Monomorphic {
                        callee: expected,
                        result_prediction,
                        ..
                    }) = profiles.call_sites.get(&origin.semantic)
                    {
                        insert_node_before(
                            graph,
                            bid,
                            nid,
                            IrOp::CheckFunction {
                                callee,
                                expected: *expected,
                            },
                            origin,
                        )?;
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Call {
                            callee,
                            receiver,
                            args,
                            monomorphic_target: Some(*expected),
                        };
                        if !result_prediction.is_none() {
                            n.prediction = *result_prediction;
                        }
                        // Calls always clobber World (may mutate heap, throw, or re-enter).
                        n.effects = NodeEffects {
                            must_generate: true,
                            clobbers_world: true,
                            may_exit: true,
                        };
                        rewrites += 1;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(rewrites)
}

/// Insert an arbitrary newly allocated node immediately before `target_node` inside `block`.
fn insert_node_before(
    graph: &mut SsaGraph,
    block: BlockId,
    target_node: NodeId,
    op: IrOp,
    origin: NodeOrigin,
) -> Result<NodeId, PlanError> {
    let nid = graph
        .alloc_node(block, op, origin, None)
        .map_err(PlanError::Build)?;
    let pos = graph.blocks[block.index()]
        .nodes
        .iter()
        .position(|&id| id == target_node)
        .unwrap_or(0);
    graph.blocks[block.index()].nodes.insert(pos, nid);
    Ok(nid)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CseIndexKey {
    ConstInt32(i32),
    Node(NodeId),
}

fn cse_index_key(graph: &SsaGraph, id: NodeId) -> CseIndexKey {
    match const_of(graph, id) {
        Some(ConstantValue::Int32(i)) => CseIndexKey::ConstInt32(i),
        _ => CseIndexKey::Node(id),
    }
}

#[derive(Debug, Clone, Default)]
struct CseHeapState {
    /// Proven `(StructureId, Option<PrototypeChainId>)` for SSA base nodes.
    known_structures: BTreeMap<NodeId, (StructureId, Option<PrototypeChainId>)>,
    /// Proven dense `ArrayMode` for SSA base nodes.
    known_arrays: BTreeMap<NodeId, ArrayMode>,
    /// Proven dense `GetArrayLength` node for SSA base nodes.
    known_lengths: BTreeMap<NodeId, NodeId>,
    /// Proven bounds checks `(index_key, length_node)`.
    known_bounds: BTreeSet<(CseIndexKey, NodeId)>,
    /// Proven immutable callee identity `callee_node -> CalleeId` (survives World clobbers).
    known_functions: BTreeMap<NodeId, CalleeId>,
    /// Proven JS object/array/function cells (immutable per SSA value; survives clobbers).
    known_object_cells: BTreeSet<NodeId>,
    /// Available named-property values `(base_node, prop_id) -> (value_node, is_prototype_load)`.
    known_named_props: BTreeMap<(NodeId, PropertyId), (NodeId, bool)>,
    /// Available dense indexed element values `(base_node, index_key) -> value_node`.
    known_indexed_props: BTreeMap<(NodeId, CseIndexKey), NodeId>,
}

impl CseHeapState {
    fn clear_mutable(&mut self) {
        self.known_structures.clear();
        self.known_arrays.clear();
        self.known_lengths.clear();
        self.known_bounds.clear();
        self.known_named_props.clear();
        self.known_indexed_props.clear();
    }

    fn apply_clobbers(&mut self, clob: &ClobberSet) {
        if clob.writes_world() {
            self.clear_mutable();
            return;
        }
        if clob.clobbers_structure() {
            self.known_structures.clear();
            self.known_arrays.clear();
            // Prototype-chain loads depend on structures along the chain.
            self.known_named_props.retain(|_, (_, is_proto)| !*is_proto);
        }
        if clob.clobbers_indexing_type() {
            self.known_arrays.clear();
        }
        if clob.clobbers_public_length() {
            self.known_lengths.clear();
            self.known_bounds.clear();
        }
        for &w in clob.writes() {
            match (w.kind, w.payload) {
                (AbstractHeapKind::Heap, _)
                | (AbstractHeapKind::NamedProperties, HeapPayload::Top) => {
                    self.known_named_props.clear();
                    if w.kind == AbstractHeapKind::Heap {
                        self.known_indexed_props.clear();
                        self.known_lengths.clear();
                        self.known_bounds.clear();
                        self.known_structures.clear();
                        self.known_arrays.clear();
                    }
                }
                (AbstractHeapKind::NamedProperties, HeapPayload::Exact(raw_id)) => {
                    let prop = PropertyId(raw_id as u32);
                    // Aliasing soundness: any base `b1` may alias `b2`, so clobber
                    // `prop` across ALL bases before recording the store's own value.
                    self.known_named_props.retain(|&(_, p), _| p != prop);
                }
                (k, _) if k.is_indexed_subtype() => {
                    // Aliasing soundness: bases or indices may alias, so clear all indexed facts.
                    self.known_indexed_props.clear();
                }
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LicmCandidateKind {
    Guard,
    Invariant,
}

fn licm_candidate_kind(op: &IrOp) -> Option<LicmCandidateKind> {
    match op {
        IrOp::CheckStructure { .. }
        | IrOp::CheckArray { .. }
        | IrOp::CheckFunction { .. }
        | IrOp::Check(_)
        | IrOp::CheckInBounds { .. } => Some(LicmCandidateKind::Guard),
        IrOp::GetArrayLength { array_mode, .. } if array_mode.is_dense() => {
            Some(LicmCandidateKind::Invariant)
        }
        IrOp::JSConstant(_)
        | IrOp::GetByOffset { .. }
        | IrOp::ArithAdd(_, _)
        | IrOp::ArithSub(_, _)
        | IrOp::ArithMul(_, _)
        | IrOp::ArithDiv(_, _)
        | IrOp::ArithMod(_, _)
        | IrOp::ArithNegate(_)
        | IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ArithBitNot(_)
        | IrOp::UInt32ToNumber(_)
        | IrOp::CompareRel(_, _, _)
        | IrOp::CompareStrictEq(_, _)
        | IrOp::CompareEq(_, _)
        | IrOp::LogicalNot(_) => Some(LicmCandidateKind::Invariant),
        _ => None,
    }
}

fn node_may_exit_for_licm(node: &super::ir::IrNode) -> bool {
    if node.effects.may_exit
        || should_check_overflow(node.arith_mode)
        || should_check_negative_zero(node.arith_mode)
    {
        return true;
    }
    if matches!(
        node.op,
        IrOp::Check(_)
            | IrOp::CheckStructure { .. }
            | IrOp::CheckArray { .. }
            | IrOp::CheckInBounds { .. }
            | IrOp::CheckNotHole(_)
            | IrOp::CheckFunction { .. }
    ) {
        return true;
    }
    if matches!(
        node.op,
        IrOp::ArithDiv(l, r)
            if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
    ) {
        return true;
    }
    let mut speculative_edge = false;
    node.op.for_each_edge(|edge| {
        if !matches!(edge.use_kind, UseKind::Untyped | UseKind::KnownInt32) {
            speculative_edge = true;
        }
    });
    speculative_edge
}

#[derive(Default)]
struct PreheaderFacts {
    structures: BTreeMap<NodeId, (StructureId, Option<PrototypeChainId>)>,
    arrays: BTreeMap<NodeId, ArrayMode>,
}

/// Seed structure and array facts known to hold at the tail of `pre_idx` by
/// walking its dominator chain from entry (`0`) to `pre_idx`.
fn seed_preheader_facts(graph: &SsaGraph, pre_idx: usize) -> PreheaderFacts {
    let mut chain = Vec::new();
    let mut cur = pre_idx;
    loop {
        chain.push(cur);
        if cur == 0 {
            break;
        }
        let idom = graph.dominators.idom(cur);
        if idom == cur || idom >= graph.blocks.len() {
            break;
        }
        cur = idom;
    }
    chain.reverse();

    let mut structures: BTreeMap<NodeId, (StructureId, Option<PrototypeChainId>)> = BTreeMap::new();
    let mut arrays: BTreeMap<NodeId, ArrayMode> = BTreeMap::new();
    for &b_idx in &chain {
        if b_idx != 0 {
            let idom = graph.dominators.idom(b_idx);
            let preds = &graph.blocks[b_idx].predecessors;
            if graph.blocks[b_idx].is_loop_header
                || preds.len() > 1
                || (preds.len() == 1 && preds[0].index() != idom)
            {
                structures.clear();
                arrays.clear();
            }
        }
        for &nid in &graph.blocks[b_idx].nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            match &node.op {
                IrOp::CheckStructure {
                    base,
                    expected,
                    prototype_chain,
                } => {
                    structures.insert(base.node, (*expected, *prototype_chain));
                    continue;
                }
                IrOp::CheckArray { base, array_mode } => {
                    arrays.insert(base.node, *array_mode);
                    continue;
                }
                _ => {}
            }
            let clob = clobberize(graph, nid);
            if clob.clobbers_structure() || clob.writes_world() {
                structures.clear();
            }
            if clob.clobbers_indexing_type()
                || clob.writes_heap(super::heap::AbstractHeap::JSOBJECT_BUTTERFLY)
                || clob.writes_world()
            {
                arrays.clear();
            }
            if let IrOp::PutByOffset {
                base,
                transition_to: Some(new_struct),
                ..
            } = &node.op
            {
                structures.insert(base.node, (*new_struct, None));
            }
        }
    }
    PreheaderFacts { structures, arrays }
}

/// Pass: Loop-Invariant Code Motion (`DFGLICMPhase.cpp`).
///
/// Hoists loop-invariant guards (`CheckStructure`, `CheckArray`, `CheckFunction`,
/// `Check`, `CheckInBounds`), dense `GetArrayLength`, guarded `GetByOffset`, and
/// pure/checked loop-invariant numeric computations into each natural loop's
/// validated single preheader when the loop's aggregate [`ClobberSet`] does not
/// clobber any read heap and all operand edges strictly dominate the loop.
///
/// Hoisted nodes receive the preheader terminal's `for_exit` origin with
/// `was_hoisted = true`, and any original `def_vreg` is cleared on the hoisted
/// node and recorded in `graph.hoisted_vreg_defs` so OSR recovery stays exact
/// both in the preheader and inside the loop body.
pub fn perform_licm(
    graph: &mut SsaGraph,
    exit_profile: &ExitProfile,
) -> Result<LicmReport, PlanError> {
    let mut report = LicmReport::default();
    let n_blocks = graph.blocks.len();
    let n_loops = graph.loops.len();
    if n_blocks == 0 || n_loops == 0 {
        return Ok(report);
    }

    // Step 1: Aggregate clobber sets for each natural loop (body already
    // includes inner loops, and we also merge explicitly up the outer chain).
    let mut loop_writes: Vec<ClobberSet> = vec![ClobberSet::pure(); n_loops];
    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let mut loop_opt = graph.loops.innermost_loop_of(b_idx).map(|l| l.index);
        if loop_opt.is_none() {
            continue;
        }
        let mut block_clob = ClobberSet::pure();
        for &nid in &graph.blocks[b_idx].nodes {
            if graph.node(nid).alive {
                block_clob.merge(&clobberize(graph, nid));
            }
        }
        while let Some(l_idx) = loop_opt {
            loop_writes[l_idx].merge(&block_clob);
            let outer = graph.loops.loop_at(l_idx).outer;
            loop_opt = if outer == NO_LOOP { None } else { Some(outer) };
        }
    }

    // Step 2: Validate each loop's single preheader and seed its tail facts.
    let mut preheaders: Vec<Option<(usize, NodeOrigin)>> = vec![None; n_loops];
    let mut preheader_facts: Vec<PreheaderFacts> =
        (0..n_loops).map(|_| PreheaderFacts::default()).collect();

    for l_idx in 0..n_loops {
        let header = graph.loops.loop_at(l_idx).header;
        let Some(pre_idx) = graph.loops.preheader(&graph.cfg, l_idx) else {
            continue;
        };
        if pre_idx == header
            || !graph.blocks[pre_idx].reachable
            || !graph.dominators.dominates(pre_idx, header)
        {
            continue;
        }
        let Some(&term_id) = graph.blocks[pre_idx].nodes.last() else {
            continue;
        };
        let term = graph.node(term_id);
        if !term.alive || !term.origin.exit_ok {
            continue;
        }
        if !matches!(term.op, IrOp::Jump { target } if target.index() == header) {
            continue;
        }
        preheaders[l_idx] = Some((pre_idx, term.origin));
        preheader_facts[l_idx] = seed_preheader_facts(graph, pre_idx);
    }

    // Step 3: Walk reachable blocks in dominator-tree preorder, attempting to
    // hoist each eligible loop node to the outermost legal loop preheader.
    let mut order = Vec::with_capacity(n_blocks);
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        order.push(b);
        for &kid in graph.dominators.idom_children(b).iter().rev() {
            stack.push(kid);
        }
    }

    for b_idx in order {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let loop_indices: Vec<usize> = graph
            .loops
            .loops_of(b_idx)
            .into_iter()
            .map(|l| l.index)
            .rev()
            .collect();
        if loop_indices.is_empty() {
            continue;
        }

        let block_nodes = graph.blocks[b_idx].nodes.clone();
        let mut hoisted_from_block: BTreeSet<NodeId> = BTreeSet::new();

        for nid in block_nodes {
            if !graph.node(nid).alive {
                continue;
            }
            let Some(kind) = licm_candidate_kind(&graph.node(nid).op) else {
                continue;
            };
            let node_clob = clobberize(graph, nid);
            if !node_clob.writes().is_empty() {
                continue;
            }

            let may_exit = node_may_exit_for_licm(graph.node(nid));
            let semantic_origin = graph.node(nid).origin.semantic;
            if may_exit
                && exit_profile
                    .sites
                    .iter()
                    .any(|&(off, _)| off == semantic_origin)
            {
                // Suppress blind hoisting once an exit has been observed at this semantic site.
                continue;
            }

            for &l_idx in &loop_indices {
                let Some((pre_idx, term_origin)) = preheaders[l_idx] else {
                    continue;
                };
                if node_clob.reads_clobbered_by(&loop_writes[l_idx]) {
                    continue;
                }

                // Every operand must be alive, outside this loop, and dominate the preheader.
                let mut operands_invariant = true;
                let loop_ref = graph.loops.loop_at(l_idx);
                graph.node(nid).op.for_each_edge(|edge| {
                    if !operands_invariant {
                        return;
                    }
                    let target = graph.node(edge.node);
                    let def_b = target.block.index();
                    if !target.alive
                        || loop_ref.contains(def_b)
                        || !graph.dominators.dominates(def_b, pre_idx)
                    {
                        operands_invariant = false;
                    }
                });
                if !operands_invariant {
                    continue;
                }

                // Guarded loads may only hoist once their required guard already holds at preheader.
                match &graph.node(nid).op {
                    IrOp::GetByOffset {
                        base, structure, ..
                    } if !preheader_facts[l_idx]
                        .structures
                        .get(&base.node)
                        .is_some_and(|&(s, _)| s == *structure) =>
                    {
                        continue;
                    }
                    IrOp::GetArrayLength { base, array_mode }
                        if preheader_facts[l_idx].arrays.get(&base.node) != Some(array_mode) =>
                    {
                        continue;
                    }
                    _ => {}
                }

                // Legal to hoist into `pre_idx` immediately before its Upsilons / terminal Jump.
                let insert_pos = graph.blocks[pre_idx]
                    .nodes
                    .iter()
                    .position(|&id| {
                        let op = &graph.node(id).op;
                        matches!(op, IrOp::Upsilon { .. }) || op.is_terminal()
                    })
                    .unwrap_or(graph.blocks[pre_idx].nodes.len());
                graph.blocks[pre_idx].nodes.insert(insert_pos, nid);
                hoisted_from_block.insert(nid);

                let old_origin = graph.node(nid).origin;
                let old_def = graph.node_mut(nid).def_vreg.take();
                {
                    let node = graph.node_mut(nid);
                    node.block = BlockId(pre_idx as u32);
                    node.origin = NodeOrigin {
                        semantic: old_origin.semantic,
                        for_exit: term_origin.for_exit,
                        exit_ok: term_origin.exit_ok,
                        was_hoisted: true,
                    };
                }
                if let Some(vreg) = old_def
                    && !matches!(vreg, VirtualRegister::Constant(_))
                {
                    graph.hoisted_vreg_defs.push(HoistedVRegDef {
                        block: BlockId(b_idx as u32),
                        offset: old_origin.semantic,
                        vreg,
                        node: nid,
                    });
                }

                // Update preheader tail facts so subsequent guarded loads in this loop can also hoist.
                match &graph.node(nid).op {
                    IrOp::CheckStructure {
                        base,
                        expected,
                        prototype_chain,
                    } => {
                        preheader_facts[l_idx]
                            .structures
                            .insert(base.node, (*expected, *prototype_chain));
                    }
                    IrOp::CheckArray { base, array_mode } => {
                        preheader_facts[l_idx].arrays.insert(base.node, *array_mode);
                    }
                    _ => {}
                }

                match kind {
                    LicmCandidateKind::Guard => report.guards_hoisted += 1,
                    LicmCandidateKind::Invariant => report.invariants_hoisted += 1,
                }
                break;
            }
        }

        if !hoisted_from_block.is_empty() {
            graph.blocks[b_idx]
                .nodes
                .retain(|nid| !hoisted_from_block.contains(nid));
        }
    }

    Ok(report)
}

/// Pass: Effect-aware CSE, load/store-to-load forwarding, and redundant guard
/// elimination (`DFGCSEPhase.cpp` + `DFGAbstractInterpreterInlines.h`).
///
/// Uses [`clobberize`] to preserve aliasing soundness across objects, arrays,
/// structure transitions, prototype chains, loops, and world-clobbering calls.
pub fn perform_cse_and_guard_elimination(graph: &mut SsaGraph) -> Result<CseReport, PlanError> {
    let mut report = CseReport::default();
    let n_blocks = graph.blocks.len();
    if n_blocks == 0 {
        return Ok(report);
    }

    // Precompute aggregate clobber sets for each natural loop header so loop
    // headers only inherit dominator facts that are provably invariant across
    // the entire loop body.
    let mut loop_header_clobbers: BTreeMap<usize, ClobberSet> = BTreeMap::new();
    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let mut loop_opt = graph.loops.innermost_loop_of(b_idx).map(|l| l.index);
        if loop_opt.is_none() {
            continue;
        }
        let mut block_clob = ClobberSet::pure();
        for &nid in &graph.blocks[b_idx].nodes {
            if graph.node(nid).alive {
                block_clob.merge(&clobberize(graph, nid));
            }
        }
        while let Some(l_idx) = loop_opt {
            let header = graph.loops.loop_at(l_idx).header;
            loop_header_clobbers
                .entry(header)
                .or_default()
                .merge(&block_clob);
            let outer = graph.loops.loop_at(l_idx).outer;
            loop_opt = if outer == NO_LOOP { None } else { Some(outer) };
        }
    }

    // Dominator-tree preorder traversal.
    let mut order = Vec::with_capacity(n_blocks);
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        order.push(b);
        for &kid in graph.dominators.idom_children(b).iter().rev() {
            stack.push(kid);
        }
    }

    let mut tail_states: Vec<Option<CseHeapState>> = vec![None; n_blocks];
    let mut identity_map: BTreeMap<NodeId, NodeId> = BTreeMap::new();

    for b_idx in order {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let mut state = if b_idx == 0 {
            CseHeapState::default()
        } else {
            let idom = graph.dominators.idom(b_idx);
            let mut inherited = tail_states[idom].clone().unwrap_or_default();
            let preds = &graph.blocks[b_idx].predecessors;
            if graph.blocks[b_idx].is_loop_header {
                // Keep only facts not clobbered anywhere in this loop.
                if let Some(lclob) = loop_header_clobbers.get(&b_idx) {
                    inherited.apply_clobbers(lclob);
                } else {
                    inherited.clear_mutable();
                }
            } else if preds.len() > 1 || (preds.len() == 1 && preds[0].index() != idom) {
                // Multi-predecessor join (diamond): drop mutable heap facts
                // conservatively; retain immutable function-identity facts.
                inherited.clear_mutable();
            }
            inherited
        };

        let block_nodes = graph.blocks[b_idx].nodes.clone();
        for nid in block_nodes {
            if !graph.node(nid).alive {
                continue;
            }

            // Rewrite any operand edges that refer to CSE-forwarded identities
            // (preserving UseKind on the edge).
            if !identity_map.is_empty() {
                graph.node_mut(nid).op.for_each_edge_mut(|edge| {
                    let mut cur = edge.node;
                    for _ in 0..16 {
                        if let Some(&next) = identity_map.get(&cur) {
                            cur = next;
                        } else {
                            break;
                        }
                    }
                    edge.node = cur;
                });
            }

            let op = graph.node(nid).op.clone();
            let mut eliminated_or_forwarded = false;

            match op {
                IrOp::CheckStructure {
                    base,
                    expected,
                    prototype_chain,
                } => {
                    state.known_object_cells.insert(base.node);
                    if state.known_structures.get(&base.node) == Some(&(expected, prototype_chain))
                    {
                        graph.node_mut(nid).alive = false;
                        report.guards_eliminated += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state
                            .known_structures
                            .insert(base.node, (expected, prototype_chain));
                    }
                }
                IrOp::CheckArray { base, array_mode } => {
                    state.known_object_cells.insert(base.node);
                    if state.known_arrays.get(&base.node) == Some(&array_mode) {
                        graph.node_mut(nid).alive = false;
                        report.guards_eliminated += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state.known_arrays.insert(base.node, array_mode);
                    }
                }
                IrOp::CheckFunction { callee, expected } => {
                    state.known_object_cells.insert(callee.node);
                    if state.known_functions.get(&callee.node) == Some(&expected) {
                        graph.node_mut(nid).alive = false;
                        report.guards_eliminated += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state.known_functions.insert(callee.node, expected);
                    }
                }
                IrOp::TypeTest(kind, e) if state.known_object_cells.contains(&e.node) => {
                    let result = matches!(kind, TypeTestKind::IsObject);
                    let n = graph.node_mut(nid);
                    n.op = IrOp::JSConstant(ConstantValue::Boolean(result));
                    n.prediction = SpeculatedType::from_bits(SpeculatedType::BOOLEAN);
                    n.effects = NodeEffects::default();
                    eliminated_or_forwarded = true;
                }
                IrOp::CompareEqNull(e) if state.known_object_cells.contains(&e.node) => {
                    let n = graph.node_mut(nid);
                    n.op = IrOp::JSConstant(ConstantValue::Boolean(false));
                    n.prediction = SpeculatedType::from_bits(SpeculatedType::BOOLEAN);
                    n.effects = NodeEffects::default();
                    eliminated_or_forwarded = true;
                }
                IrOp::CheckInBounds { index, length } => {
                    let key = (cse_index_key(graph, index.node), length.node);
                    if state.known_bounds.contains(&key) {
                        graph.node_mut(nid).alive = false;
                        report.guards_eliminated += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state.known_bounds.insert(key);
                    }
                }
                IrOp::GetArrayLength { base, array_mode } if array_mode.is_dense() => {
                    if let Some(&existing) = state.known_lengths.get(&base.node) {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Identity(Edge::untyped(existing));
                        n.effects = NodeEffects::default();
                        identity_map.insert(nid, existing);
                        report.loads_forwarded += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state.known_lengths.insert(base.node, nid);
                    }
                }
                IrOp::GetByOffset {
                    base,
                    property,
                    prototype_holder,
                    ..
                } => {
                    if let Some(&(existing, _)) =
                        state.known_named_props.get(&(base.node, property))
                    {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Identity(Edge::untyped(existing));
                        n.effects = NodeEffects::default();
                        identity_map.insert(nid, existing);
                        report.loads_forwarded += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state
                            .known_named_props
                            .insert((base.node, property), (nid, prototype_holder.is_some()));
                    }
                }
                IrOp::GetByVal {
                    base,
                    index,
                    array_mode,
                } if array_mode.is_dense() && array_mode.is_in_bounds() => {
                    let key = (base.node, cse_index_key(graph, index.node));
                    if let Some(&existing) = state.known_indexed_props.get(&key) {
                        let n = graph.node_mut(nid);
                        n.op = IrOp::Identity(Edge::untyped(existing));
                        n.effects = NodeEffects::default();
                        identity_map.insert(nid, existing);
                        report.loads_forwarded += 1;
                        eliminated_or_forwarded = true;
                    } else {
                        state.known_indexed_props.insert(key, nid);
                    }
                }
                _ => {}
            }

            if eliminated_or_forwarded {
                continue;
            }

            // Apply clobbers from this node before recording any post-store facts.
            let clob = clobberize(graph, nid);
            state.apply_clobbers(&clob);

            match &graph.node(nid).op {
                IrOp::PutByOffset {
                    base,
                    property,
                    value,
                    transition_to,
                    ..
                } => {
                    state
                        .known_named_props
                        .insert((base.node, *property), (value.node, false));
                    if let Some(new_struct) = *transition_to {
                        state.known_structures.insert(base.node, (new_struct, None));
                    }
                }
                IrOp::PutByVal {
                    base,
                    index,
                    value,
                    array_mode,
                    ..
                } if array_mode.is_dense() && array_mode.is_in_bounds() => {
                    let key = (base.node, cse_index_key(graph, index.node));
                    state.known_indexed_props.insert(key, value.node);
                }
                _ => {}
            }
        }

        // Remove dead guards from `block.nodes` while keeping node arena IDs stable.
        graph.blocks[b_idx]
            .nodes
            .retain(|&nid| graph.nodes[nid.index()].alive);
        tail_states[b_idx] = Some(state);
    }

    Ok(report)
}

fn chase_identity_node(graph: &SsaGraph, mut nid: NodeId) -> NodeId {
    for _ in 0..16 {
        let node = graph.node(nid);
        if !node.alive {
            break;
        }
        if let IrOp::Identity(edge) = node.op
            && matches!(edge.use_kind, UseKind::Untyped | UseKind::KnownInt32)
        {
            nid = edge.node;
            continue;
        }
        break;
    }
    nid
}

fn is_int32_edge(kind: UseKind) -> bool {
    matches!(kind, UseKind::Int32 | UseKind::KnownInt32)
}

fn compute_proven_int32(graph: &SsaGraph) -> Vec<bool> {
    let n_nodes = graph.nodes.len();
    let mut proven = vec![false; n_nodes];
    let mut phi_upsilons: Vec<Vec<NodeId>> = vec![Vec::new(); n_nodes];

    for blk in &graph.blocks {
        if !blk.reachable {
            continue;
        }
        for &nid in &blk.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            if let IrOp::Upsilon { value, phi } = node.op {
                phi_upsilons[phi.index()].push(value.node);
                continue;
            }
            let is_direct_int32 = match &node.op {
                IrOp::JSConstant(ConstantValue::Int32(_))
                | IrOp::ArithBitwise(_, _, _)
                | IrOp::ArithShift(_, _, _)
                | IrOp::ArithBitNot(_) => true,
                IrOp::GetArrayLength { array_mode, .. } => array_mode.is_dense(),
                IrOp::UInt32ToNumber(_) => should_check_overflow(node.arith_mode),
                IrOp::ArithAdd(l, r) | IrOp::ArithSub(l, r) | IrOp::ArithMul(l, r) => {
                    is_int32_edge(l.use_kind)
                        && is_int32_edge(r.use_kind)
                        && should_check_overflow(node.arith_mode)
                }
                IrOp::ArithDiv(l, r) => is_int32_edge(l.use_kind) && is_int32_edge(r.use_kind),
                IrOp::ArithNegate(e) => {
                    is_int32_edge(e.use_kind) && should_check_overflow(node.arith_mode)
                }
                IrOp::Identity(e) => is_int32_edge(e.use_kind),
                _ => false,
            };
            if is_direct_int32 {
                proven[nid.index()] = true;
            }
        }
    }

    // Optimistic fixed point for reachable Phis and untyped Identity chains:
    // a Phi is proven Int32 iff it has >= 1 reachable incoming Upsilon and
    // every incoming value is proven Int32 (including self-cyclic Int32 loops).
    let mut candidate_phis = Vec::new();
    let mut untyped_identities = Vec::new();
    for blk in &graph.blocks {
        if !blk.reachable {
            continue;
        }
        for &nid in &blk.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            match node.op {
                IrOp::Phi { .. } if !phi_upsilons[nid.index()].is_empty() => {
                    proven[nid.index()] = true;
                    candidate_phis.push(nid);
                }
                IrOp::Identity(e) if !proven[nid.index()] => {
                    untyped_identities.push((nid, e.node));
                }
                _ => {}
            }
        }
    }

    let max_iters = graph.budget.max_phase_iterations.max(1);
    for _ in 0..max_iters {
        let mut changed = false;
        for &(id, src) in &untyped_identities {
            let next = proven[src.index()];
            if proven[id.index()] != next {
                proven[id.index()] = next;
                changed = true;
            }
        }
        for &phi in &candidate_phis {
            if !proven[phi.index()] {
                continue;
            }
            if phi_upsilons[phi.index()]
                .iter()
                .any(|&src| !proven[src.index()])
            {
                proven[phi.index()] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    proven
}

fn unwrap_int32_property_key(graph: &SsaGraph, index_node: NodeId) -> Option<NodeId> {
    let root = chase_identity_node(graph, index_node);
    if let IrOp::ToPrimitive(super::graph::ConvKind::ToPropertyKey, inner) = graph.node(root).op
        && is_int32_edge(inner.use_kind)
    {
        return Some(inner.node);
    }
    None
}

fn extract_loop_upper_bound(graph: &SsaGraph, term_op: &IrOp) -> Option<(NodeId, NodeId, BlockId)> {
    let IrOp::Branch {
        condition,
        taken,
        not_taken,
    } = *term_op
    else {
        return None;
    };
    let cond_root = chase_identity_node(graph, condition.node);
    match graph.node(cond_root).op {
        IrOp::CompareRel(RelOp::Less, l, r) => Some((l.node, r.node, taken)),
        IrOp::CompareRel(RelOp::Greater, l, r) => Some((r.node, l.node, taken)),
        IrOp::CompareRel(RelOp::GreaterEq, l, r) => Some((l.node, r.node, not_taken)),
        IrOp::CompareRel(RelOp::LessEq, l, r) => Some((r.node, l.node, not_taken)),
        IrOp::LogicalNot(inner) => {
            let inner_root = chase_identity_node(graph, inner.node);
            match graph.node(inner_root).op {
                IrOp::CompareRel(RelOp::Less, l, r) => Some((l.node, r.node, not_taken)),
                IrOp::CompareRel(RelOp::Greater, l, r) => Some((r.node, l.node, not_taken)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_non_negative_step_induction_phi(graph: &SsaGraph, loop_index: usize, iv: NodeId) -> bool {
    let loop_ref = graph.loops.loop_at(loop_index);
    let iv_node = graph.node(iv);
    if !iv_node.alive
        || !matches!(iv_node.op, IrOp::Phi { .. })
        || iv_node.block.index() != loop_ref.header
    {
        return false;
    }

    let mut outside_count = 0usize;
    let mut inside_count = 0usize;
    for blk in &graph.blocks {
        if !blk.reachable {
            continue;
        }
        let in_loop = loop_ref.contains(blk.id.index());
        for &nid in &blk.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            let IrOp::Upsilon { value, phi } = node.op else {
                continue;
            };
            if phi != iv {
                continue;
            }
            let val_root = chase_identity_node(graph, value.node);
            if !in_loop {
                match graph.node(val_root).op {
                    IrOp::JSConstant(ConstantValue::Int32(init)) if init >= 0 => {
                        outside_count += 1;
                    }
                    _ => return false,
                }
            } else {
                let step_node = graph.node(val_root);
                if !should_check_overflow(step_node.arith_mode) {
                    return false;
                }
                let IrOp::ArithAdd(a, b) = step_node.op else {
                    return false;
                };
                if !is_int32_edge(a.use_kind) || !is_int32_edge(b.use_kind) {
                    return false;
                }
                let a_root = chase_identity_node(graph, a.node);
                let b_root = chase_identity_node(graph, b.node);
                let positive_step = if a_root == iv {
                    matches!(
                        graph.node(b_root).op,
                        IrOp::JSConstant(ConstantValue::Int32(step)) if step > 0
                    )
                } else if b_root == iv {
                    matches!(
                        graph.node(a_root).op,
                        IrOp::JSConstant(ConstantValue::Int32(step)) if step > 0
                    )
                } else {
                    false
                };
                if !positive_step {
                    return false;
                }
                inside_count += 1;
            }
        }
    }
    outside_count >= 1 && inside_count >= 1
}

/// Pass: Redundant type-check narrowing/elimination and counted-loop bounds
/// check elimination (`DFGIntegerCheckCombiningPhase.cpp`).
///
/// 1. Proves SSA nodes that are unconditionally Int32 (including loop-carried
///    Int32 Phis via optimistic fixed point);
/// 2. Walks the dominator tree to narrow dominated `UseKind::Int32` edges to
///    `UseKind::KnownInt32`, unwrap Int32 `ToPropertyKey` indices on dense
///    array accesses, and remove redundant `IrOp::Check(Int32)` guards;
/// 3. Eliminates `CheckInBounds(iv, len)` inside counted loops whose header
///    proves `0 <= iv < len` for a non-negative monotonic checked-Int32
///    induction variable `iv` and an unclobbered loop-invariant dense
///    `GetArrayLength`.
pub fn perform_redundant_check_elimination(
    graph: &mut SsaGraph,
) -> Result<CheckEliminationReport, PlanError> {
    let mut report = CheckEliminationReport::default();
    let n_blocks = graph.blocks.len();
    if n_blocks == 0 {
        return Ok(report);
    }

    // Step 1: Compute globally proven Int32 SSA nodes.
    let proven_int32 = compute_proven_int32(graph);
    let mut base_proven: BTreeSet<NodeId> = BTreeSet::new();
    for (idx, &is_int32) in proven_int32.iter().enumerate() {
        if is_int32 {
            base_proven.insert(NodeId(idx as u32));
        }
    }

    // Step 2: Dominator-tree preorder narrowing & redundant Check removal.
    let mut order = Vec::with_capacity(n_blocks);
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        order.push(b);
        for &kid in graph.dominators.idom_children(b).iter().rev() {
            stack.push(kid);
        }
    }

    let mut tail_checked: Vec<Option<BTreeSet<NodeId>>> = vec![None; n_blocks];
    for &b_idx in &order {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let mut checked = if b_idx == 0 {
            base_proven.clone()
        } else {
            let idom = graph.dominators.idom(b_idx);
            tail_checked[idom]
                .clone()
                .unwrap_or_else(|| base_proven.clone())
        };

        let block_nodes = graph.blocks[b_idx].nodes.clone();
        for nid in block_nodes {
            if !graph.node(nid).alive {
                continue;
            }

            // Unwrap Int32 `ToPrimitive(ToPropertyKey, i)` on dense array ops
            // so `CheckInBounds` / `GetByVal` / `PutByVal` consume `i` directly.
            let unwrapped_index = match &graph.node(nid).op {
                IrOp::CheckInBounds { index, .. } => unwrap_int32_property_key(graph, index.node),
                IrOp::GetByVal {
                    index, array_mode, ..
                }
                | IrOp::PutByVal {
                    index, array_mode, ..
                } if array_mode.is_dense() && array_mode.is_in_bounds() => {
                    unwrap_int32_property_key(graph, index.node)
                }
                _ => None,
            };
            if let Some(inner) = unwrapped_index {
                let uk = if checked.contains(&inner) {
                    report.checks_narrowed += 1;
                    UseKind::KnownInt32
                } else {
                    checked.insert(inner);
                    UseKind::Int32
                };
                match &mut graph.node_mut(nid).op {
                    IrOp::CheckInBounds { index, .. }
                    | IrOp::GetByVal { index, .. }
                    | IrOp::PutByVal { index, .. } => {
                        *index = Edge::new(inner, uk);
                    }
                    _ => {}
                }
            }

            // Eliminate redundant `Check(Int32)` when operand is already proven/checked.
            if let IrOp::Check(edge) = graph.node(nid).op {
                if is_int32_edge(edge.use_kind) && checked.contains(&edge.node) {
                    graph.node_mut(nid).alive = false;
                    report.checks_eliminated += 1;
                    continue;
                }
                if edge.use_kind == UseKind::Int32 {
                    checked.insert(edge.node);
                }
                continue;
            }

            // Narrow dominated `UseKind::Int32` edges to `UseKind::KnownInt32`.
            graph.node_mut(nid).op.for_each_edge_mut(|edge| {
                if edge.use_kind == UseKind::Int32 {
                    if checked.contains(&edge.node) {
                        edge.use_kind = UseKind::KnownInt32;
                        report.checks_narrowed += 1;
                    } else {
                        checked.insert(edge.node);
                    }
                }
            });
        }

        graph.blocks[b_idx]
            .nodes
            .retain(|&nid| graph.nodes[nid.index()].alive);
        tail_checked[b_idx] = Some(checked);
    }

    // Step 3: Counted-loop induction-variable `CheckInBounds` elimination.
    let n_loops = graph.loops.len();
    if n_loops > 0 {
        let mut loop_writes: Vec<ClobberSet> = vec![ClobberSet::pure(); n_loops];
        for b_idx in 0..n_blocks {
            if !graph.blocks[b_idx].reachable {
                continue;
            }
            let mut loop_opt = graph.loops.innermost_loop_of(b_idx).map(|l| l.index);
            if loop_opt.is_none() {
                continue;
            }
            let mut block_clob = ClobberSet::pure();
            for &nid in &graph.blocks[b_idx].nodes {
                if graph.node(nid).alive {
                    block_clob.merge(&clobberize(graph, nid));
                }
            }
            while let Some(l_idx) = loop_opt {
                loop_writes[l_idx].merge(&block_clob);
                let outer = graph.loops.loop_at(l_idx).outer;
                loop_opt = if outer == NO_LOOP { None } else { Some(outer) };
            }
        }

        for (l_idx, writes) in loop_writes.iter().enumerate() {
            if writes.writes_world()
                || writes.writes_heap(super::heap::AbstractHeap::BUTTERFLY_PUBLIC_LENGTH)
                || writes.writes_heap(super::heap::AbstractHeap::JSOBJECT_BUTTERFLY)
                || writes.clobbers_indexing_type()
            {
                continue;
            }
            let header = graph.loops.loop_at(l_idx).header;
            let Some(&term_id) = graph.blocks[header].nodes.last() else {
                continue;
            };
            let term_op = graph.node(term_id).op.clone();
            let Some((iv_raw, bound_raw, body_target)) = extract_loop_upper_bound(graph, &term_op)
            else {
                continue;
            };
            if !graph.loops.loop_at(l_idx).contains(body_target.index())
                || graph.blocks[body_target.index()].predecessors.len() != 1
            {
                continue;
            }

            let iv = chase_identity_node(graph, iv_raw);
            let bound = chase_identity_node(graph, bound_raw);
            if !is_non_negative_step_induction_phi(graph, l_idx, iv) {
                continue;
            }

            let bound_node = graph.node(bound);
            let bound_block = bound_node.block.index();
            let IrOp::GetArrayLength {
                base: arr_base,
                array_mode,
            } = bound_node.op
            else {
                continue;
            };
            if !bound_node.alive
                || !array_mode.is_dense()
                || graph.loops.loop_at(l_idx).contains(bound_block)
                || !graph.dominators.dominates(bound_block, header)
            {
                continue;
            }
            let arr_base_root = chase_identity_node(graph, arr_base.node);

            let body_blocks: Vec<usize> = graph
                .loops
                .loop_at(l_idx)
                .body()
                .iter()
                .copied()
                .filter(|&b| {
                    graph.blocks[b].reachable && graph.dominators.dominates(body_target.index(), b)
                })
                .collect();

            for b_idx in body_blocks {
                let mut removed_any = false;
                let nodes = graph.blocks[b_idx].nodes.clone();
                for nid in nodes {
                    if !graph.node(nid).alive {
                        continue;
                    }
                    let IrOp::CheckInBounds { index, length } = graph.node(nid).op else {
                        continue;
                    };
                    if chase_identity_node(graph, index.node) != iv {
                        continue;
                    }
                    let len_root = chase_identity_node(graph, length.node);
                    let len_matches = len_root == bound
                        || matches!(
                            graph.node(len_root).op,
                            IrOp::GetArrayLength { base, array_mode }
                                if array_mode.is_dense()
                                    && chase_identity_node(graph, base.node) == arr_base_root
                        );
                    if len_matches {
                        graph.node_mut(nid).alive = false;
                        report.bounds_checks_eliminated += 1;
                        removed_any = true;
                    }
                }
                if removed_any {
                    graph.blocks[b_idx]
                        .nodes
                        .retain(|&nid| graph.nodes[nid.index()].alive);
                }
            }
        }
    }

    Ok(report)
}

struct LoopInductionInfo {
    loop_index: usize,
    iv: NodeId,
    upper: Option<(NodeId, BlockId)>,
}

/// Pass: Numeric strength reduction and counted-loop range comparison folding
/// (`DFGStrengthReductionPhase.cpp`).
///
/// Simplifies algebraic identities on proven `KnownInt32` operands (preserving
/// exact Int32 overflow and negative-zero semantics), rewrites `x * 2` into
/// `x + x`, folds reflexive `KnownInt32` comparisons (`x < x`, `x <= x`,
/// `x === x`), and folds range-proven comparisons (`iv < 0`, `iv >= 0`,
/// `iv < bound`, `iv >= bound`) for non-negative checked-Int32 loop induction
/// variables so dead branches collapse in subsequent constant folding.
pub fn perform_strength_reduction(graph: &mut SsaGraph) -> Result<usize, PlanError> {
    let mut reduced = 0usize;
    let n_blocks = graph.blocks.len();
    if n_blocks == 0 {
        return Ok(0);
    }

    // Collect non-negative checked-Int32 induction variables and optional upper
    // bounds per natural loop: `(loop_idx, iv, Option<(bound, body_target)>)`.
    let mut loop_ivs: Vec<LoopInductionInfo> = Vec::new();
    for l_idx in 0..graph.loops.len() {
        let header = graph.loops.loop_at(l_idx).header;
        if !graph.blocks[header].reachable {
            continue;
        }
        let bound_info = graph.blocks[header]
            .nodes
            .last()
            .and_then(|&term_id| extract_loop_upper_bound(graph, &graph.node(term_id).op))
            .and_then(|(iv_raw, bound_raw, body_target)| {
                let l = graph.loops.loop_at(l_idx);
                if !l.contains(body_target.index())
                    || graph.blocks[body_target.index()].predecessors.len() != 1
                {
                    return None;
                }
                let iv = chase_identity_node(graph, iv_raw);
                let bound = chase_identity_node(graph, bound_raw);
                let bound_b = graph.node(bound).block.index();
                if !graph.node(bound).alive
                    || l.contains(bound_b)
                    || !graph.dominators.dominates(bound_b, header)
                {
                    return None;
                }
                Some((iv, bound, body_target))
            });

        let header_phis: Vec<NodeId> = graph.blocks[header]
            .nodes
            .iter()
            .copied()
            .filter(|&nid| {
                let n = graph.node(nid);
                n.alive && matches!(n.op, IrOp::Phi { .. })
            })
            .collect();
        for phi in header_phis {
            if is_non_negative_step_induction_phi(graph, l_idx, phi) {
                let upper = bound_info
                    .filter(|&(iv, _, _)| iv == phi)
                    .map(|(_, bound, body_target)| (bound, body_target));
                loop_ivs.push(LoopInductionInfo {
                    loop_index: l_idx,
                    iv: phi,
                    upper,
                });
            }
        }
    }

    let const_i32 = |g: &SsaGraph, nid: NodeId| -> Option<i32> {
        let root = chase_identity_node(g, nid);
        match g.node(root).op {
            IrOp::JSConstant(ConstantValue::Int32(v)) => Some(v),
            _ => None,
        }
    };

    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let nodes = graph.blocks[b_idx].nodes.clone();
        for nid in nodes {
            if !graph.node(nid).alive {
                continue;
            }
            let op = graph.node(nid).op.clone();
            let mode = graph.node(nid).arith_mode;
            let flags = graph.node(nid).flags;

            // 1. Algebraic identities and strength reductions on KnownInt32.
            let replacement: Option<(IrOp, SpeculatedType, ArithMode, NodeEffects)> = match op {
                IrOp::ArithAdd(l, r)
                    if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32 =>
                {
                    if const_i32(graph, r.node) == Some(0) {
                        Some((
                            IrOp::Identity(Edge::untyped(l.node)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else if const_i32(graph, l.node) == Some(0) {
                        Some((
                            IrOp::Identity(Edge::untyped(r.node)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else {
                        None
                    }
                }
                IrOp::ArithSub(l, r)
                    if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32 =>
                {
                    if const_i32(graph, r.node) == Some(0) {
                        Some((
                            IrOp::Identity(Edge::untyped(l.node)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else if chase_identity_node(graph, l.node)
                        == chase_identity_node(graph, r.node)
                    {
                        Some((
                            IrOp::JSConstant(ConstantValue::Int32(0)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else {
                        None
                    }
                }
                IrOp::ArithMul(l, r)
                    if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32 =>
                {
                    let lc = const_i32(graph, l.node);
                    let rc = const_i32(graph, r.node);
                    if rc == Some(1) {
                        Some((
                            IrOp::Identity(Edge::untyped(l.node)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else if lc == Some(1) {
                        Some((
                            IrOp::Identity(Edge::untyped(r.node)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else if (rc == Some(0) || lc == Some(0))
                        && (!should_check_negative_zero(mode)
                            || flags.bytecode_can_ignore_negative_zero())
                    {
                        Some((
                            IrOp::JSConstant(ConstantValue::Int32(0)),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        ))
                    } else if rc == Some(2)
                        && matches!(
                            mode,
                            ArithMode::CheckOverflow
                                | ArithMode::CheckOverflowAndNegativeZero
                                | ArithMode::Unchecked
                        )
                    {
                        let e = Edge::new(l.node, UseKind::KnownInt32);
                        let add_mode = if should_check_overflow(mode) {
                            ArithMode::CheckOverflow
                        } else {
                            ArithMode::Unchecked
                        };
                        Some((
                            IrOp::ArithAdd(e, e),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            add_mode,
                            graph.node(nid).effects,
                        ))
                    } else if lc == Some(2)
                        && matches!(
                            mode,
                            ArithMode::CheckOverflow
                                | ArithMode::CheckOverflowAndNegativeZero
                                | ArithMode::Unchecked
                        )
                    {
                        let e = Edge::new(r.node, UseKind::KnownInt32);
                        let add_mode = if should_check_overflow(mode) {
                            ArithMode::CheckOverflow
                        } else {
                            ArithMode::Unchecked
                        };
                        Some((
                            IrOp::ArithAdd(e, e),
                            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                            add_mode,
                            graph.node(nid).effects,
                        ))
                    } else {
                        None
                    }
                }
                IrOp::ArithBitwise(bit_op, l, r)
                    if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32 =>
                {
                    let lc = const_i32(graph, l.node);
                    let rc = const_i32(graph, r.node);
                    let same =
                        chase_identity_node(graph, l.node) == chase_identity_node(graph, r.node);
                    match bit_op {
                        BitOp::Or => {
                            if rc == Some(0) || same {
                                Some((
                                    IrOp::Identity(Edge::untyped(l.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else if lc == Some(0) {
                                Some((
                                    IrOp::Identity(Edge::untyped(r.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else {
                                None
                            }
                        }
                        BitOp::Xor => {
                            if same {
                                Some((
                                    IrOp::JSConstant(ConstantValue::Int32(0)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else if rc == Some(0) {
                                Some((
                                    IrOp::Identity(Edge::untyped(l.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else if lc == Some(0) {
                                Some((
                                    IrOp::Identity(Edge::untyped(r.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else {
                                None
                            }
                        }
                        BitOp::And => {
                            if lc == Some(0) || rc == Some(0) {
                                Some((
                                    IrOp::JSConstant(ConstantValue::Int32(0)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else if rc == Some(-1) || same {
                                Some((
                                    IrOp::Identity(Edge::untyped(l.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else if lc == Some(-1) {
                                Some((
                                    IrOp::Identity(Edge::untyped(r.node)),
                                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                                    ArithMode::NotSet,
                                    NodeEffects::default(),
                                ))
                            } else {
                                None
                            }
                        }
                    }
                }
                IrOp::ArithShift(ShiftOp::LShift | ShiftOp::RShift, l, r)
                    if l.use_kind == UseKind::KnownInt32
                        && r.use_kind == UseKind::KnownInt32
                        && const_i32(graph, r.node) == Some(0) =>
                {
                    Some((
                        IrOp::Identity(Edge::untyped(l.node)),
                        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                        ArithMode::NotSet,
                        NodeEffects::default(),
                    ))
                }
                IrOp::CompareStrictEq(l, r) | IrOp::CompareEq(l, r)
                    if l.use_kind == UseKind::KnownInt32
                        && r.use_kind == UseKind::KnownInt32
                        && chase_identity_node(graph, l.node)
                            == chase_identity_node(graph, r.node) =>
                {
                    Some((
                        IrOp::JSConstant(ConstantValue::Boolean(true)),
                        SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                        ArithMode::NotSet,
                        NodeEffects::default(),
                    ))
                }
                IrOp::CompareRel(rel_op, l, r)
                    if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32 =>
                {
                    let l_root = chase_identity_node(graph, l.node);
                    let r_root = chase_identity_node(graph, r.node);
                    let lc = const_i32(graph, l_root);
                    let rc = const_i32(graph, r_root);
                    let folded_bool = if l_root == r_root {
                        Some(matches!(rel_op, RelOp::LessEq | RelOp::GreaterEq))
                    } else {
                        // Range-proven comparisons for non-negative checked-Int32 induction variables.
                        let mut proven = None;
                        for info in &loop_ivs {
                            let l_idx = info.loop_index;
                            let iv = info.iv;
                            let upper = info.upper;
                            if !graph.loops.loop_at(l_idx).contains(b_idx) {
                                continue;
                            }
                            // Throughout the loop, `iv >= 0`.
                            if l_root == iv && rc.is_some_and(|c| c <= 0) {
                                proven = match rel_op {
                                    RelOp::Less => Some(false),
                                    RelOp::GreaterEq => Some(true),
                                    RelOp::LessEq if rc.is_some_and(|c| c < 0) => Some(false),
                                    RelOp::Greater if rc.is_some_and(|c| c < 0) => Some(true),
                                    _ => None,
                                };
                            } else if r_root == iv && lc.is_some_and(|c| c <= 0) {
                                proven = match rel_op {
                                    RelOp::Greater => Some(false),
                                    RelOp::LessEq => Some(true),
                                    RelOp::GreaterEq if lc.is_some_and(|c| c < 0) => Some(false),
                                    RelOp::Less if lc.is_some_and(|c| c < 0) => Some(true),
                                    _ => None,
                                };
                            }
                            if proven.is_some() {
                                break;
                            }
                            // In blocks dominated by `body_target`, `iv < bound`.
                            if let Some((bound, body_target)) = upper
                                && graph.dominators.dominates(body_target.index(), b_idx)
                            {
                                if l_root == iv && r_root == bound {
                                    proven = match rel_op {
                                        RelOp::Less | RelOp::LessEq => Some(true),
                                        RelOp::Greater | RelOp::GreaterEq => Some(false),
                                    };
                                } else if l_root == bound && r_root == iv {
                                    proven = match rel_op {
                                        RelOp::Greater | RelOp::GreaterEq => Some(true),
                                        RelOp::Less | RelOp::LessEq => Some(false),
                                    };
                                }
                                if proven.is_some() {
                                    break;
                                }
                            }
                        }
                        proven
                    };
                    folded_bool.map(|b| {
                        (
                            IrOp::JSConstant(ConstantValue::Boolean(b)),
                            SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                            ArithMode::NotSet,
                            NodeEffects::default(),
                        )
                    })
                }
                _ => None,
            };

            if let Some((new_op, new_pred, new_mode, new_effects)) = replacement {
                let n = graph.node_mut(nid);
                n.op = new_op;
                n.prediction = new_pred;
                n.arith_mode = new_mode;
                n.effects = new_effects;
                reduced += 1;
            }
        }
    }

    Ok(reduced)
}

/// Insert a `JSConstant` node immediately before `target_node` inside `block`.
fn insert_constant_before(
    graph: &mut SsaGraph,
    block: BlockId,
    target_node: NodeId,
    value: ConstantValue,
    origin: NodeOrigin,
) -> Result<NodeId, PlanError> {
    let cid = graph
        .alloc_node(block, IrOp::JSConstant(value), origin, None)
        .map_err(PlanError::Build)?;
    let pos = graph.blocks[block.index()]
        .nodes
        .iter()
        .position(|&id| id == target_node)
        .unwrap_or(0);
    graph.blocks[block.index()].nodes.insert(pos, cid);
    Ok(cid)
}

/// Post-fixup refinement: re-apply `UInt32ToNumber` and `ArithNegate` mode
/// checks after post-fixup backwards propagation settles.
fn refine_modes_after_backprop(graph: &mut SsaGraph) {
    for node in &mut graph.nodes {
        if !node.alive {
            continue;
        }
        match &node.op {
            IrOp::UInt32ToNumber(_) => {
                let pred = predict_uint32_to_number(node.binary_profile, node.flags);
                node.arith_mode = pred.arith_mode;
                node.prediction = pred.result;
                node.effects.may_exit = should_check_overflow(pred.arith_mode);
                node.effects.must_generate = node.effects.may_exit;
            }
            IrOp::ArithNegate(Edge {
                use_kind: UseKind::Int32,
                ..
            }) => {
                if node.flags.bytecode_can_ignore_negative_zero() {
                    node.arith_mode = ArithMode::CheckOverflow;
                } else {
                    node.arith_mode = ArithMode::CheckOverflowAndNegativeZero;
                }
            }
            _ => {}
        }
    }
}

/// Metrics returned by [`perform_constant_folding`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoldReport {
    pub constants_folded: usize,
    pub branches_folded: usize,
}

/// Pass: `DFGAbstractInterpreterInlines.h` + `DFGConstantFoldingPhase.cpp` +
/// constant `Branch` simplification.
pub fn perform_constant_folding(graph: &mut SsaGraph) -> Result<FoldReport, PlanError> {
    let mut report = FoldReport::default();
    let max_iters = graph.budget.max_phase_iterations.max(1);

    for _iter in 0..max_iters {
        let mut changed = false;
        let mut cfg_changed = false;

        // 1. Forward Identity edges so constant folding sees through chains.
        let n_nodes = graph.nodes.len();
        for nid_idx in 0..n_nodes {
            if !graph.nodes[nid_idx].alive {
                continue;
            }
            let mut op = graph.nodes[nid_idx].op.clone();
            let mut touched = false;
            op.for_each_edge_mut(|edge| {
                if let IrOp::Identity(inner) = graph.nodes[edge.node.index()].op {
                    edge.node = inner.node;
                    touched = true;
                }
            });
            if touched {
                graph.nodes[nid_idx].op = op;
                changed = true;
            }
        }

        // 2. Fold constant operations and algebraic identities.
        let n_blocks = graph.blocks.len();
        for b_idx in 0..n_blocks {
            if !graph.blocks[b_idx].reachable {
                continue;
            }
            let bid = BlockId(b_idx as u32);
            let node_ids = graph.blocks[b_idx].nodes.clone();
            for nid in node_ids {
                if !graph.node(nid).alive {
                    continue;
                }
                let node_op = graph.node(nid).op.clone();
                let arith_mode = graph.node(nid).arith_mode;
                let origin = graph.node(nid).origin;

                if let Some(folded) = try_fold_node(graph, &node_op, arith_mode) {
                    match folded {
                        FoldResult::Constant(cv) => {
                            let n = graph.node_mut(nid);
                            n.op = IrOp::JSConstant(cv);
                            n.prediction = cv.speculated_type();
                            n.arith_mode = ArithMode::NotSet;
                            n.effects.must_generate = false;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = false;
                            report.constants_folded += 1;
                            changed = true;
                        }
                        FoldResult::Identity(target) => {
                            let target_pred = graph.node(target).prediction;
                            let n = graph.node_mut(nid);
                            n.op = IrOp::Identity(Edge::untyped(target));
                            n.prediction = target_pred;
                            n.arith_mode = ArithMode::NotSet;
                            n.effects.must_generate = false;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = false;
                            report.constants_folded += 1;
                            changed = true;
                        }
                        FoldResult::ConstantWithCheck(cv, check_edge) => {
                            let cid = graph
                                .alloc_node(bid, IrOp::Check(check_edge), origin, None)
                                .map_err(PlanError::Build)?;
                            let pos = graph.blocks[b_idx]
                                .nodes
                                .iter()
                                .position(|&id| id == nid)
                                .unwrap_or(0);
                            graph.blocks[b_idx].nodes.insert(pos, cid);
                            let n = graph.node_mut(nid);
                            n.op = IrOp::JSConstant(cv);
                            n.prediction = cv.speculated_type();
                            n.arith_mode = ArithMode::NotSet;
                            n.effects.must_generate = false;
                            n.effects.clobbers_world = false;
                            n.effects.may_exit = false;
                            report.constants_folded += 1;
                            changed = true;
                        }
                    }
                    continue;
                }

                // 3. Fold Branch with constant condition -> Jump { target }.
                if let IrOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } = node_op
                    && let Some(truthy) = constant_truthiness(graph, condition.node)
                {
                    let chosen = if truthy { taken } else { not_taken };
                    let pruned = if truthy { not_taken } else { taken };
                    graph.node_mut(nid).op = IrOp::Jump { target: chosen };
                    // Remove Upsilons in this block targeting Phis in pruned successor.
                    if pruned != chosen {
                        let to_remove: Vec<NodeId> = graph.blocks[b_idx]
                            .nodes
                            .iter()
                            .copied()
                            .filter(|&uid| {
                                matches!(
                                    graph.node(uid).op,
                                    IrOp::Upsilon { phi, .. } if graph.node(phi).block == pruned
                                )
                            })
                            .collect();
                        for uid in to_remove {
                            graph.node_mut(uid).alive = false;
                            graph.blocks[b_idx].nodes.retain(|&id| id != uid);
                        }
                    }
                    report.branches_folded += 1;
                    changed = true;
                    cfg_changed = true;
                }
            }
        }

        if cfg_changed {
            cleanup_after_cfg_change(graph)?;
        }

        if !changed {
            return Ok(report);
        }
    }
    Err(PlanError::BudgetExceeded {
        phase: "ConstantFolding",
        limit: max_iters,
    })
}

/// After a branch folds to a Jump, sync edges, recompute reachability,
/// dominators, and loops, deactivate dead unreachable blocks, and collapse any
/// reachable Phi that now has only a single reachable predecessor.
fn cleanup_after_cfg_change(graph: &mut SsaGraph) -> Result<(), PlanError> {
    sync_edges_from_terminators(graph);
    graph
        .recompute_cfg_metadata()
        .map_err(PlanError::Dominators)?;

    // Deactivate non-terminal nodes in newly unreachable blocks so no dead
    // Upsilons linger.
    let n_blocks = graph.blocks.len();
    for b_idx in 0..n_blocks {
        if graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let old = std::mem::take(&mut graph.blocks[b_idx].nodes);
        for nid in old {
            graph.node_mut(nid).alive = false;
        }
        let uid = graph
            .alloc_node(
                bid,
                IrOp::Unreachable,
                NodeOrigin::new(graph.blocks[b_idx].bytecode_range.start),
                None,
            )
            .map_err(PlanError::Build)?;
        graph.blocks[b_idx].nodes.push(uid);
        graph.blocks[b_idx].successors.clear();
    }
    sync_edges_from_terminators(graph);
    graph
        .recompute_cfg_metadata()
        .map_err(PlanError::Dominators)?;

    // Collapse any Phi in a reachable block that now has <= 1 reachable predecessor.
    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let reachable_preds: Vec<BlockId> = graph.blocks[b_idx]
            .predecessors
            .iter()
            .copied()
            .filter(|p| graph.blocks[p.index()].reachable)
            .collect();
        if reachable_preds.len() != 1 {
            continue;
        }
        let only_pred = reachable_preds[0];
        let phis: Vec<NodeId> = graph.blocks[b_idx]
            .nodes
            .iter()
            .copied()
            .filter(|&id| matches!(graph.node(id).op, IrOp::Phi { .. }))
            .collect();
        for phi_id in phis {
            let ups = graph.upsilons_for(phi_id);
            if let Some((_, uid, edge)) = ups.into_iter().find(|(from, _, _)| *from == only_pred) {
                graph.node_mut(phi_id).op = IrOp::Identity(Edge::untyped(edge.node));
                graph.node_mut(phi_id).prediction = graph.node(edge.node).prediction;
                graph.node_mut(uid).alive = false;
                graph.blocks[only_pred.index()]
                    .nodes
                    .retain(|&id| id != uid);
            }
        }
    }
    Ok(())
}

enum FoldResult {
    Constant(ConstantValue),
    Identity(NodeId),
    ConstantWithCheck(ConstantValue, Edge),
}

fn const_of(graph: &SsaGraph, mut id: NodeId) -> Option<ConstantValue> {
    for _ in 0..16 {
        match &graph.node(id).op {
            IrOp::JSConstant(cv) => return Some(*cv),
            IrOp::Identity(e) if e.use_kind == UseKind::Untyped => id = e.node,
            _ => return None,
        }
    }
    None
}

fn constant_truthiness(graph: &SsaGraph, id: NodeId) -> Option<bool> {
    match const_of(graph, id)? {
        ConstantValue::Boolean(b) => Some(b),
        ConstantValue::Int32(i) => Some(i != 0),
        ConstantValue::Double(bits) => {
            let d = f64::from_bits(bits);
            Some(d != 0.0 && !d.is_nan())
        }
        ConstantValue::Null | ConstantValue::Undefined => Some(false),
        ConstantValue::BigInt(Some(v)) => Some(v != 0),
        _ => None,
    }
}

/// JS `ToInt32` (`MathCommon.h`) for constant folding.
fn js_to_int32(x: f64) -> i32 {
    if !x.is_finite() || x == 0.0 {
        return 0;
    }
    let truncated = x.trunc();
    let modulo = truncated.rem_euclid(4_294_967_296.0);
    (modulo as u32) as i32
}

fn constant_number_as_int32(cv: ConstantValue) -> Option<i32> {
    match cv {
        ConstantValue::Int32(i) => Some(i),
        ConstantValue::Double(bits) => Some(js_to_int32(f64::from_bits(bits))),
        ConstantValue::Boolean(b) => Some(i32::from(b)),
        _ => None,
    }
}

fn try_fold_node(graph: &SsaGraph, op: &IrOp, arith_mode: ArithMode) -> Option<FoldResult> {
    match *op {
        IrOp::ArithAdd(l, r) | IrOp::ValueAdd(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
            {
                let (a, b) = (lc.as_i32()?, rc.as_i32()?);
                if should_check_overflow(arith_mode) {
                    return a
                        .checked_add(b)
                        .map(|sum| FoldResult::Constant(ConstantValue::Int32(sum)));
                }
                return Some(FoldResult::Constant(ConstantValue::Int32(
                    a.wrapping_add(b),
                )));
            }
            if let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) {
                let sum = a + b;
                return Some(FoldResult::Constant(box_js_number(sum)));
            }
            None
        }
        IrOp::ArithSub(l, r) | IrOp::ValueSub(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
            {
                let (a, b) = (lc.as_i32()?, rc.as_i32()?);
                if should_check_overflow(arith_mode) {
                    return a
                        .checked_sub(b)
                        .map(|d| FoldResult::Constant(ConstantValue::Int32(d)));
                }
                return Some(FoldResult::Constant(ConstantValue::Int32(
                    a.wrapping_sub(b),
                )));
            }
            if let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) {
                return Some(FoldResult::Constant(box_js_number(a - b)));
            }
            None
        }
        IrOp::ArithMul(l, r) | IrOp::ValueMul(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
            {
                let (a, b) = (lc.as_i32()?, rc.as_i32()?);
                if should_check_negative_zero(arith_mode)
                    && ((a == 0 && b < 0) || (b == 0 && a < 0))
                {
                    // Produces -0.0; must trigger OSR exit in CheckOverflowAndNegativeZero!
                    return None;
                }
                if should_check_overflow(arith_mode) {
                    return a
                        .checked_mul(b)
                        .map(|p| FoldResult::Constant(ConstantValue::Int32(p)));
                }
                return Some(FoldResult::Constant(ConstantValue::Int32(
                    a.wrapping_mul(b),
                )));
            }
            if let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) {
                return Some(FoldResult::Constant(box_js_number(a * b)));
            }
            None
        }
        IrOp::ArithDiv(l, r) | IrOp::ValueDiv(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
            {
                let (a, b) = (lc.as_i32()?, rc.as_i32()?);
                if b == 0 || (a == i32::MIN && b == -1) || (a % b != 0) {
                    return None;
                }
                if should_check_negative_zero(arith_mode) && a == 0 && b < 0 {
                    return None;
                }
                return Some(FoldResult::Constant(ConstantValue::Int32(a / b)));
            }
            if let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) {
                return Some(FoldResult::Constant(box_js_number(a / b)));
            }
            None
        }
        IrOp::ArithPow(l, r) | IrOp::ValuePow(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) else {
                return None;
            };
            // JS Math.pow edge case: abs(base) == 1 and exp is +/-Infinity => NaN.
            let res = if a.abs() == 1.0 && b.is_infinite() {
                f64::NAN
            } else {
                a.powf(b)
            };
            Some(FoldResult::Constant(box_js_number(res)))
        }
        IrOp::ArithNegate(e) => {
            let cv = const_of(graph, e.node)?;
            match e.use_kind {
                UseKind::Int32 | UseKind::KnownInt32 => {
                    let a = cv.as_i32()?;
                    if !should_check_overflow(arith_mode) {
                        return Some(FoldResult::Constant(ConstantValue::Int32(a.wrapping_neg())));
                    }
                    let d = if should_check_negative_zero(arith_mode) {
                        -(a as f64)
                    } else {
                        0.0 - (a as f64)
                    };
                    if d.to_bits() == (-0.0_f64).to_bits() {
                        return None;
                    }
                    let res = d as i32;
                    if (res as f64).to_bits() == d.to_bits() {
                        Some(FoldResult::Constant(ConstantValue::Int32(res)))
                    } else {
                        None
                    }
                }
                UseKind::DoubleRep => {
                    let d = cv.as_f64()?;
                    Some(FoldResult::Constant(ConstantValue::from_f64(-d)))
                }
                _ => None,
            }
        }
        IrOp::ValueBitNot(e) | IrOp::ArithBitNot(e) => {
            let cv = const_of(graph, e.node)?;
            let a = constant_number_as_int32(cv)?;
            Some(FoldResult::Constant(ConstantValue::Int32(!a)))
        }
        IrOp::ArithBitwise(bitop, l, r) => {
            if let (Some(lc), Some(rc)) = (const_of(graph, l.node), const_of(graph, r.node))
                && let (Some(a), Some(b)) =
                    (constant_number_as_int32(lc), constant_number_as_int32(rc))
            {
                let res = match bitop {
                    BitOp::And => a & b,
                    BitOp::Or => a | b,
                    BitOp::Xor => a ^ b,
                };
                return Some(FoldResult::Constant(ConstantValue::Int32(res)));
            }
            // Algebraic identities (`DFGAbstractInterpreterInlines.h:690-735`),
            // preserving edge speculation check when the surviving operand is
            // not already proven Int32!
            let rc_int = const_of(graph, r.node).and_then(constant_number_as_int32);
            let lc_int = const_of(graph, l.node).and_then(constant_number_as_int32);
            let l_is_int32 = graph.node(l.node).prediction.bits() == SpeculatedType::INT32_ONLY;
            let r_is_int32 = graph.node(r.node).prediction.bits() == SpeculatedType::INT32_ONLY;
            match bitop {
                BitOp::And => {
                    if rc_int == Some(0) {
                        return Some(if l_is_int32 {
                            FoldResult::Constant(ConstantValue::Int32(0))
                        } else {
                            FoldResult::ConstantWithCheck(ConstantValue::Int32(0), l)
                        });
                    }
                    if lc_int == Some(0) {
                        return Some(if r_is_int32 {
                            FoldResult::Constant(ConstantValue::Int32(0))
                        } else {
                            FoldResult::ConstantWithCheck(ConstantValue::Int32(0), r)
                        });
                    }
                    if (rc_int == Some(-1) || l.node == r.node) && l_is_int32 {
                        return Some(FoldResult::Identity(l.node));
                    }
                }
                BitOp::Or => {
                    if rc_int == Some(-1) {
                        return Some(if l_is_int32 {
                            FoldResult::Constant(ConstantValue::Int32(-1))
                        } else {
                            FoldResult::ConstantWithCheck(ConstantValue::Int32(-1), l)
                        });
                    }
                    if (rc_int == Some(0) || l.node == r.node) && l_is_int32 {
                        return Some(FoldResult::Identity(l.node));
                    }
                }
                BitOp::Xor => {
                    if l.node == r.node {
                        return Some(if l_is_int32 {
                            FoldResult::Constant(ConstantValue::Int32(0))
                        } else {
                            FoldResult::ConstantWithCheck(ConstantValue::Int32(0), l)
                        });
                    }
                    if rc_int == Some(0) && l_is_int32 {
                        return Some(FoldResult::Identity(l.node));
                    }
                }
            }
            None
        }
        IrOp::ValueBitwise(bitop, l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            let (a, b) = (lc.as_i32()?, rc.as_i32()?);
            let res = match bitop {
                BitOp::And => a & b,
                BitOp::Or => a | b,
                BitOp::Xor => a ^ b,
            };
            Some(FoldResult::Constant(ConstantValue::Int32(res)))
        }
        IrOp::ArithShift(sop, l, r) | IrOp::ValueShift(sop, l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            let (a, b) = if matches!(op, IrOp::ArithShift(..)) {
                (constant_number_as_int32(lc)?, constant_number_as_int32(rc)?)
            } else {
                (lc.as_i32()?, rc.as_i32()?)
            };
            let shift = (b as u32) & 0x1f;
            let res = match sop {
                ShiftOp::LShift => a.wrapping_shl(shift),
                ShiftOp::RShift => a.wrapping_shr(shift),
                ShiftOp::URShift => ((a as u32).wrapping_shr(shift)) as i32,
            };
            Some(FoldResult::Constant(ConstantValue::Int32(res)))
        }
        IrOp::UInt32ToNumber(e) => {
            let cv = const_of(graph, e.node)?;
            let a = constant_number_as_int32(cv)?;
            if does_overflow(arith_mode) {
                let u = a as u32;
                return Some(FoldResult::Constant(box_js_number(f64::from(u))));
            }
            if a >= 0 {
                return Some(FoldResult::Constant(ConstantValue::Int32(a)));
            }
            None
        }
        IrOp::LogicalNot(e) => {
            let b = constant_truthiness(graph, e.node)?;
            Some(FoldResult::Constant(ConstantValue::Boolean(!b)))
        }
        IrOp::CompareStrictEq(l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            let eq = match (lc, rc) {
                (ConstantValue::Int32(a), ConstantValue::Int32(b)) => a == b,
                (ConstantValue::Boolean(a), ConstantValue::Boolean(b)) => a == b,
                (ConstantValue::Null, ConstantValue::Null)
                | (ConstantValue::Undefined, ConstantValue::Undefined) => true,
                _ => match (lc.as_f64(), rc.as_f64()) {
                    (Some(a), Some(b)) => a == b,
                    _ => return None,
                },
            };
            Some(FoldResult::Constant(ConstantValue::Boolean(eq)))
        }
        IrOp::CompareEqNull(e) => {
            let cv = const_of(graph, e.node)?;
            let is_nullish = matches!(cv, ConstantValue::Null | ConstantValue::Undefined);
            Some(FoldResult::Constant(ConstantValue::Boolean(is_nullish)))
        }
        IrOp::TypeTest(kind, e) => {
            let cv = const_of(graph, e.node)?;
            let res = match kind {
                TypeTestKind::IsUndefinedOrNull => {
                    matches!(cv, ConstantValue::Null | ConstantValue::Undefined)
                }
                TypeTestKind::IsBoolean => matches!(cv, ConstantValue::Boolean(_)),
                TypeTestKind::IsNumber => {
                    matches!(cv, ConstantValue::Int32(_) | ConstantValue::Double(_))
                }
                TypeTestKind::IsObject => return None,
            };
            Some(FoldResult::Constant(ConstantValue::Boolean(res)))
        }
        IrOp::CompareRel(rel, l, r) => {
            let (lc, rc) = (const_of(graph, l.node)?, const_of(graph, r.node)?);
            let (Some(a), Some(b)) = (lc.as_f64(), rc.as_f64()) else {
                return None;
            };
            let res = match rel {
                RelOp::Less => a < b,
                RelOp::LessEq => a <= b,
                RelOp::Greater => a > b,
                RelOp::GreaterEq => a >= b,
            };
            Some(FoldResult::Constant(ConstantValue::Boolean(res)))
        }
        IrOp::ToNumber(e) | IrOp::ToNumeric(e) => {
            let cv = const_of(graph, e.node)?;
            match cv {
                ConstantValue::Int32(_) | ConstantValue::Double(_) => {
                    Some(FoldResult::Constant(cv))
                }
                ConstantValue::Boolean(b) => {
                    Some(FoldResult::Constant(ConstantValue::Int32(i32::from(b))))
                }
                ConstantValue::Null => Some(FoldResult::Constant(ConstantValue::Int32(0))),
                ConstantValue::Undefined => {
                    Some(FoldResult::Constant(ConstantValue::from_f64(f64::NAN)))
                }
                ConstantValue::BigInt(_) if matches!(op, IrOp::ToNumeric(_)) => {
                    Some(FoldResult::Constant(cv))
                }
                _ => None,
            }
        }
        IrOp::Identity(e) if e.use_kind == UseKind::Untyped => {
            let cv = const_of(graph, e.node)?;
            Some(FoldResult::Constant(cv))
        }
        _ => None,
    }
}

/// Box an `f64` into `ConstantValue::Int32` if it is an exact non-negative-zero
/// 32-bit integer, else `ConstantValue::Double` preserving IEEE-754 bits.
fn box_js_number(value: f64) -> ConstantValue {
    if value.to_bits() == (-0.0_f64).to_bits() {
        return ConstantValue::from_f64(-0.0);
    }
    let as_i32 = value as i32;
    if (as_i32 as f64).to_bits() == value.to_bits() {
        ConstantValue::Int32(as_i32)
    } else {
        ConstantValue::from_f64(value)
    }
}

/// Pass: Effect-aware Dead Code Elimination (`DFGDCEPhase.cpp`).
///
/// Marks every `must_generate` node (terminators, `LoopHint`, `Check`,
/// effectful `Value*`/conversion/comparison nodes, checked overflowing ops)
/// and propagates liveness backward through operand edges and `Phi`/`Upsilon`
/// pairs. Eliminated nodes are deactivated (`alive = false`) and removed from
/// `block.nodes` without renumbering any surviving [`NodeId`]. Returns the
/// number of eliminated nodes.
pub fn perform_dce(graph: &mut SsaGraph) -> usize {
    let n_nodes = graph.nodes.len();
    let mut live = vec![false; n_nodes];
    let mut worklist: Vec<NodeId> = Vec::new();

    // Seed with all must_generate roots in reachable blocks EXCEPT Upsilons
    // (an Upsilon is live iff its target Phi is live).
    for b in &graph.blocks {
        if !b.reachable {
            continue;
        }
        for &nid in &b.nodes {
            let node = &graph.nodes[nid.index()];
            if !node.alive {
                continue;
            }
            if matches!(node.op, IrOp::Upsilon { .. }) {
                continue;
            }
            if node.effects.must_generate
                || node.effects.clobbers_world
                || node.op.is_terminal()
                || !clobberize(graph, nid).writes().is_empty()
            {
                live[nid.index()] = true;
                worklist.push(nid);
            }
        }
    }

    // Build reverse Phi -> incoming Upsilon index for reachable blocks.
    let mut phi_upsilons: Vec<Vec<NodeId>> = vec![Vec::new(); n_nodes];
    for b in &graph.blocks {
        if !b.reachable {
            continue;
        }
        for &nid in &b.nodes {
            if let IrOp::Upsilon { phi, .. } = graph.nodes[nid.index()].op {
                phi_upsilons[phi.index()].push(nid);
            }
        }
    }

    while let Some(nid) = worklist.pop() {
        let node = &graph.nodes[nid.index()];
        node.op.for_each_edge(|edge| {
            let ci = edge.node.index();
            if ci < n_nodes && !live[ci] {
                live[ci] = true;
                worklist.push(edge.node);
            }
        });
        if matches!(node.op, IrOp::Phi { .. }) {
            for &uid in &phi_upsilons[nid.index()] {
                if !live[uid.index()] {
                    live[uid.index()] = true;
                    worklist.push(uid);
                }
            }
        }
    }

    let mut eliminated = 0usize;
    for b in &mut graph.blocks {
        if !b.reachable {
            continue;
        }
        let mut kept = Vec::with_capacity(b.nodes.len());
        for &nid in &b.nodes {
            if live[nid.index()] {
                kept.push(nid);
            } else {
                graph.nodes[nid.index()].alive = false;
                eliminated += 1;
            }
        }
        b.nodes = kept;
    }
    eliminated
}
