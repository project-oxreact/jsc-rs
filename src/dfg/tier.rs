// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGPlan.cpp,DFGOSRExit.cpp,DFGOSRExitCompiler.cpp,
//     DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/jit/JITWorklist.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Optimizing-tier execution over selected DFG SSA graphs.
//!
//! This is the narrow Rust execution boundary that sits between the validated
//! [`CompiledDfgPlan`] and the bytecode VM. It consumes the same per-block
//! [`crate::tiering::WarmUp`] events the interpreter records, compiles blocks
//! whose optimizing-tier counter fired, executes supported arithmetic and loop
//! graphs, and resumes the interpreter from a precise OSR exit frame.
//!
//! # Backend boundary
//!
//! [`DfgCompiledCode`] is the seam a future native code generator or FTL
//! pipeline implements. A backend receives a validated plan (SSA graph plus
//! [`super::osr::OsrExitTable`]) and returns code that accepts a
//! [`DfgEntry`], a mutable register frame and a budget. On a guard failure it
//! reports [`DfgExecution::Exit`] with the interpreter resume PC and exact
//! register values. The tier never asks a backend to allocate executable
//! memory or to know about the VM's frame layout.
//!
//! The reference backend below interprets the SSA graph in Rust. It is the
//! correctness oracle for the same contract and keeps new `unsafe` out of the
//! port. It executes only graphs whose values the tier can represent exactly
//! and whose nodes have no observable heap or call effects.

use super::eval::{EvalOutcome, EvalValue, evaluate_ssa_graph_with_exact_fuel};
use super::eval_heap::EvalHeap;
use super::ftl_transfer::{
    CheckedFtlTransfer, TransferEvalOutcome, TransferRefusal, evaluate_checked_transfer,
    extract_checked_integer_loop_transfer, extract_checked_integer_transfer,
};
use super::graph::ConstantValue;
use super::heap::DfgProfileData;
use super::ir::{BlockId, GraphBudget, IrOp, NodeId, VReg};
use super::osr::{CompileOutcome, CompiledDfgPlan, InvalidationReason, PlanCompileError};
use super::plan::{ExitKind, ExitProfile};
use crate::baseline::VirtualRegister;
use crate::compiler::{BlockView, DfgCandidate, Script};
use crate::interpreter::{DfgHook, RuntimeValue};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Instant;

/// How many speculative exits the tier tolerates before it stops entering a
/// block. The next entry falls back to the interpreter for the rest of the run.
pub const DEFAULT_MAX_EXIT_RETRIES: u32 = 2;

/// Bound cached optimizing-tier plans and one batch enumeration.
const MAX_DFG_ENTRIES: usize = 64;

/// Explicit enumeration examines a bounded number of script positions even
/// when the cache still has room. Indexed admission handles later sites.
const MAX_DFG_SCAN_POSITIONS: usize = MAX_DFG_ENTRIES * 4;

/// A compiled graph that never executes natively is retired after this many
/// consecutive fallbacks. Interpreted work is never charged for the decline.
const MAX_NONPROFITABLE_FALLBACKS: u32 = 4;

/// Entry point selected from the optimizing-tier counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DfgEntry {
    /// Whole-function entry at bytecode offset zero.
    FunctionEntry,
    /// Loop OSR at the `op_loop_hint` bytecode offset.
    OsrLoop { bytecode_offset: usize },
}

/// Result of executing one graph entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DfgExecution {
    /// The graph returned a completion; `remaining_budget` is what the VM may
    /// still spend after this tier's work.
    Return {
        value: RuntimeValue,
        remaining_budget: usize,
    },
    /// A speculative guard failed. The backend reconstructed `recovered` from
    /// the plan's OSR descriptors and the VM resumes at `pc`.
    Exit {
        pc: usize,
        kind: ExitKind,
        node: NodeId,
        recovered: Vec<(VReg, RuntimeValue)>,
        remaining_budget: usize,
    },
    /// The graph threw a JavaScript value.
    Threw {
        pc: usize,
        value: RuntimeValue,
        remaining_budget: usize,
    },
    /// The shared execution budget ran out before the graph finished.
    BudgetExceeded { pc: usize },
    /// The backend cannot execute this graph. The tier falls back without
    /// charging the interpreter and without writing any register.
    Unsupported,
}

/// A backend's compiled representation of one validated plan.
///
/// Native code and FTL implementations plug in here. `frame` is the live
/// bytecode register window; a backend must not retain it after `execute`
/// returns.
pub trait DfgCompiledCode {
    /// Execute `entry` against `frame`, charging at most `budget` work units.
    fn execute(
        &mut self,
        entry: DfgEntry,
        plan: &CompiledDfgPlan,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> DfgExecution;
}

/// Compilation seam for a native code emitter or an FTL pipeline.
///
/// A backend receives the validated SSA graph, profile snapshot and OSR exit
/// table in [`CompiledDfgPlan`] and returns code that implements
/// [`DfgCompiledCode`]. It may support more graphs than the reference
/// interpreter; it must reject a plan it cannot execute rather than return
/// code that changes observable behavior.
pub trait DfgBackend {
    fn compile(&mut self, plan: &CompiledDfgPlan) -> Result<Box<dyn DfgCompiledCode>, DfgRefusal>;
}

/// The reference backend: no executable memory, SSA interpreted in Rust.
#[derive(Debug, Default)]
pub struct ReferenceBackend;

impl DfgBackend for ReferenceBackend {
    fn compile(&mut self, plan: &CompiledDfgPlan) -> Result<Box<dyn DfgCompiledCode>, DfgRefusal> {
        if !supports_runtime_execution(plan) {
            return Err(DfgRefusal::UnsupportedGraph);
        }
        Ok(Box::new(ReferenceCode))
    }
}

/// Mutable interpreter register window exposed to a DFG backend.
pub struct DfgFrame<'a> {
    pub locals: &'a mut [RuntimeValue],
    pub arguments: &'a mut [RuntimeValue],
}

/// Compilation and execution counters for one [`DfgTier`] session.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DfgStats {
    /// Calls into the tier from the interpreter.
    pub hook_calls: usize,
    /// Function index of the most recent call (`None` is the script entry).
    pub last_hook_function: Option<Option<usize>>,
    /// Blocks that produced an accepted graph.
    pub compiled_blocks: usize,
    /// Blocks rejected during graph construction or by the backend.
    pub refused_blocks: usize,
    /// Whole-function graph entries executed by the reference evaluator.
    pub graph_entries: usize,
    /// Loop OSR graph entries executed by the reference evaluator.
    pub graph_osr_entries: usize,
    /// Graph executions that returned a completion to the interpreter.
    pub graph_returns: usize,
    /// Speculative guard exits that recovered a bytecode frame.
    pub osr_exits: usize,
    /// Graph invalidations, from exits or live profile drift.
    pub invalidations: usize,
    /// Successful recompilations after an invalidating event.
    pub recompiles: usize,
    /// Blocks disabled after repeated exits, drift or a failed recompile.
    pub retry_exhausted: usize,
    /// Graph executions the backend declined. The interpreter continued with
    /// the register window unchanged and the tier charged no work.
    pub fallback_entries: usize,
    /// Graph executions stopped by the shared instruction budget.
    pub budget_exits: usize,
    /// Script positions examined by explicit hot-block enumeration, including
    /// cold positions. Indexed admissions do not scan unrelated functions.
    pub candidate_visits: u64,
    /// Hot candidates yielded by explicit enumeration. A yielded candidate can
    /// already be cached or can be compiled if the shared cache has room.
    pub candidate_yields: u64,
    /// Wall-clock nanoseconds spent compiling or recompiling graphs.
    pub compile_nanos: u64,
    /// Compiled graphs retired because they never executed natively.
    pub nonprofitable_retired: usize,
    /// `(function index, exit kind, semantic bytecode offset)` of the last
    /// guard exit.
    pub last_exit: Option<(Option<usize>, ExitKind, usize)>,
}

/// Why a selected block did not produce an executable plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DfgRefusal {
    /// Graph construction, optimization or OSR validation rejected the block.
    Compile(String),
    /// The graph is valid, but contains an operation the execution backend
    /// cannot run without VM effects.
    UnsupportedGraph,
    /// Recompilation after an exit failed.
    Recompile(String),
}

/// Recorded per-site admission and execution counters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DfgBlockStats {
    pub entries: u32,
    pub osr_entries: u32,
    pub fallbacks: u32,
    pub exits: u32,
    pub drift_recompiles: u32,
    pub retired: bool,
}

/// One cached compiled block and its retry state.
struct DfgCompiledBlock {
    plan: CompiledDfgPlan,
    code: Box<dyn DfgCompiledCode>,
    exits: u32,
    drift_recompiles: u32,
    entries: u32,
    osr_entries: u32,
    fallbacks: u32,
    disabled: bool,
}

/// Reference backend: executes the transformed SSA graph directly.
#[derive(Debug, Default)]
pub struct ReferenceCode;

impl DfgCompiledCode for ReferenceCode {
    fn execute(
        &mut self,
        entry: DfgEntry,
        plan: &CompiledDfgPlan,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> DfgExecution {
        let (start, entry_pc) = match entry {
            DfgEntry::FunctionEntry => (BlockId(0), 0),
            DfgEntry::OsrLoop { bytecode_offset } => {
                match loop_header(&plan.transformed_graph, bytecode_offset) {
                    Some(block) => (block, bytecode_offset),
                    None => return DfgExecution::Unsupported,
                }
            }
        };
        let receiver = match frame.arguments.get(5) {
            Some(value) => match EvalValue::for_tier(value) {
                Some(value) => value,
                None => return DfgExecution::Unsupported,
            },
            None => EvalValue::Undefined,
        };
        let formal = frame.arguments.get(6..).unwrap_or(&[]);
        let mut args = Vec::with_capacity(formal.len());
        for value in formal {
            match EvalValue::for_tier(value) {
                Some(value) => args.push(value),
                None => return DfgExecution::Unsupported,
            }
        }
        let seeds = match entry {
            DfgEntry::FunctionEntry => Vec::new(),
            DfgEntry::OsrLoop { .. } => {
                let mut seeds = Vec::with_capacity(frame.locals.len() + frame.arguments.len());
                for (index, value) in frame.locals.iter().enumerate() {
                    let Some(value) = EvalValue::for_tier(value) else {
                        return DfgExecution::Unsupported;
                    };
                    seeds.push((VirtualRegister::Local(index as u32), value));
                }
                for (index, value) in frame.arguments.iter().enumerate() {
                    let Some(value) = EvalValue::for_tier(value) else {
                        return DfgExecution::Unsupported;
                    };
                    seeds.push((VirtualRegister::Argument(index as u32), value));
                }
                seeds
            }
        };
        let mut heap = EvalHeap::new();
        let start_pc = match entry {
            DfgEntry::FunctionEntry => None,
            DfgEntry::OsrLoop { bytecode_offset } => Some(bytecode_offset),
        };
        let trace = evaluate_ssa_graph_with_exact_fuel(
            &plan.transformed_graph,
            Some(&plan.osr_table),
            start,
            start_pc,
            &receiver,
            &args,
            &seeds,
            &mut heap,
            budget,
        );
        let has_bytecode_fuel = plan
            .transformed_graph
            .blocks
            .iter()
            .any(|b| !b.bytecode_offsets.is_empty());
        let consumed = if has_bytecode_fuel {
            trace.vm_fuel
        } else {
            trace.steps
        };
        let remaining_budget = budget.saturating_sub(consumed);
        match trace.outcome {
            EvalOutcome::Returned(value) => match value.to_runtime() {
                Some(value) => DfgExecution::Return {
                    value,
                    remaining_budget,
                },
                None => DfgExecution::Unsupported,
            },
            EvalOutcome::OsrExit(event) => {
                let mut recovered = Vec::with_capacity(event.recovered_frame.len());
                for (vreg, value) in &event.recovered_frame {
                    let Some(value) = value.to_runtime() else {
                        return DfgExecution::Unsupported;
                    };
                    recovered.push((*vreg, value));
                }
                DfgExecution::Exit {
                    pc: event.origin.for_exit.0,
                    kind: event.exit_kind,
                    node: event.node,
                    recovered,
                    remaining_budget,
                }
            }
            EvalOutcome::Thrown(value) => match value.to_runtime() {
                Some(value) => DfgExecution::Threw {
                    pc: entry_pc,
                    value,
                    remaining_budget,
                },
                None => DfgExecution::Unsupported,
            },
            EvalOutcome::BudgetExceeded { .. } => DfgExecution::BudgetExceeded {
                pc: trace.budget_exceeded_pc.unwrap_or(entry_pc),
            },
            EvalOutcome::RuntimeError(_) | EvalOutcome::UnsupportedOp { .. } => {
                DfgExecution::Unsupported
            }
        }
    }
}

/// Optimizing-tier compiler and executor bound to one validated [`Script`].
pub struct DfgTier<'a> {
    script: &'a Script,
    backend: Box<dyn DfgBackend>,
    cache: HashMap<Option<usize>, Result<DfgCompiledBlock, DfgRefusal>>,
    stats: DfgStats,
    max_exit_retries: u32,
}

impl<'a> DfgTier<'a> {
    /// Create a tier session with an empty code cache.
    #[must_use]
    pub fn new(script: &'a Script) -> Self {
        Self {
            script,
            backend: Box::new(ReferenceBackend),
            cache: HashMap::new(),
            stats: DfgStats::default(),
            max_exit_retries: DEFAULT_MAX_EXIT_RETRIES,
        }
    }

    /// Use an alternate compilation backend, such as a native emitter or an
    /// FTL pipeline. The backend owns any executable memory it allocates.
    #[must_use]
    pub fn with_backend(mut self, backend: Box<dyn DfgBackend>) -> Self {
        self.backend = backend;
        self
    }

    /// Set how many speculative exits a block may take before it is disabled.
    #[must_use]
    pub fn with_max_exit_retries(mut self, retries: u32) -> Self {
        self.max_exit_retries = retries;
        self
    }

    /// Accumulated compilation, execution and invalidation counters.
    #[must_use]
    pub const fn stats(&self) -> &DfgStats {
        &self.stats
    }

    /// Execute the script with optimizing-tier promotion and interpreter
    /// fallback.
    pub fn execute_value(
        &mut self,
        budget: usize,
    ) -> Result<RuntimeValue, crate::interpreter::Error> {
        self.execute_value_with_output(budget, |_| {})
    }

    /// Execute the script with optimizing-tier promotion, capturing `print`.
    pub fn execute_value_with_output(
        &mut self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<RuntimeValue, crate::interpreter::Error> {
        self.execute_value_with_output_result(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Execute the script with optimizing-tier promotion and a fallible
    /// `print(...)` sink.
    pub fn execute_value_with_output_result(
        &mut self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), crate::interpreter::Error>,
    ) -> Result<RuntimeValue, crate::interpreter::Error> {
        self.script.run_with_dfg(budget, print, self)
    }

    /// Compile hot blocks found by a bounded explicit scan. The scan examines
    /// at most [`MAX_DFG_SCAN_POSITIONS`] script positions and never grows the
    /// cache past the same [`MAX_DFG_ENTRIES`] ceiling used by indexed
    /// admission. Refusals are cached and never retried.
    pub fn compile_hot_candidates(&mut self) -> usize {
        if self.cache.len() >= MAX_DFG_ENTRIES {
            return 0;
        }
        let positions = self
            .script
            .function_count()
            .saturating_add(1)
            .min(MAX_DFG_SCAN_POSITIONS);
        let mut newly_compiled = 0;
        let mut scanned = 0_u64;
        for position in 0..positions {
            if self.cache.len() >= MAX_DFG_ENTRIES {
                break;
            }
            scanned = scanned.saturating_add(1);
            let id = match position {
                0 => None,
                n => Some(n - 1),
            };
            let Some(candidate) = self.script.hot_dfg_candidate(id) else {
                continue;
            };
            self.stats.candidate_yields = self.stats.candidate_yields.saturating_add(1);
            if self.cache.contains_key(&id) {
                continue;
            }
            match self.compile_timed(candidate) {
                Ok(block) => {
                    self.stats.compiled_blocks += 1;
                    newly_compiled += 1;
                    self.cache.insert(id, Ok(block));
                }
                Err(refusal) => {
                    self.stats.refused_blocks += 1;
                    self.cache.insert(id, Err(refusal));
                }
            }
        }
        self.stats.candidate_visits = self.stats.candidate_visits.saturating_add(scanned);
        newly_compiled
    }

    /// On a cache miss admit only the block that is executing. This mirrors
    /// the bounded Baseline ensure() path and avoids rescanning every function
    /// on each hook call.
    fn ensure(&mut self, function_index: Option<usize>) {
        if self.cache.contains_key(&function_index) || self.cache.len() >= MAX_DFG_ENTRIES {
            return;
        }
        let Some(candidate) = self.script.hot_dfg_candidate(function_index) else {
            return;
        };
        match self.compile_timed(candidate) {
            Ok(block) => {
                self.stats.compiled_blocks += 1;
                self.cache.insert(function_index, Ok(block));
            }
            Err(refusal) => {
                self.stats.refused_blocks += 1;
                self.cache.insert(function_index, Err(refusal));
            }
        }
    }

    /// The compiled plan for `function_index`, when the block was selected and
    /// accepted.
    #[must_use]
    pub fn compiled_plan(&self, function_index: Option<usize>) -> Option<&CompiledDfgPlan> {
        self.cache
            .get(&function_index)
            .and_then(|entry| entry.as_ref().ok())
            .map(|block| &block.plan)
    }

    /// Why `function_index` was refused, when it was selected and rejected.
    #[must_use]
    pub fn refusal(&self, function_index: Option<usize>) -> Option<&DfgRefusal> {
        self.cache
            .get(&function_index)
            .and_then(|entry| entry.as_ref().err())
    }

    /// Per-site admission and execution counters for a compiled graph.
    #[must_use]
    pub fn block_stats(&self, function_index: Option<usize>) -> Option<DfgBlockStats> {
        let compiled = self.cache.get(&function_index)?.as_ref().ok()?;
        Some(DfgBlockStats {
            entries: compiled.entries,
            osr_entries: compiled.osr_entries,
            fallbacks: compiled.fallbacks,
            exits: compiled.exits,
            drift_recompiles: compiled.drift_recompiles,
            retired: compiled.disabled,
        })
    }

    fn refresh_profile_drift(&mut self) {
        let ids: Vec<Option<usize>> = self.cache.keys().copied().collect();
        for id in ids {
            let Some(block) = self.block(id) else {
                continue;
            };
            let (drifted, exceeded) = {
                let Some(compiled) = self.cache.get_mut(&id).and_then(|e| e.as_mut().ok()) else {
                    continue;
                };
                if compiled.disabled || !compiled.plan.is_valid() {
                    continue;
                }
                let drifted = compiled.plan.check_profile_drift(&block);
                if drifted {
                    compiled.drift_recompiles += 1;
                }
                (
                    drifted,
                    drifted && compiled.drift_recompiles > self.max_exit_retries,
                )
            };
            if !drifted {
                continue;
            }
            self.stats.invalidations += 1;
            if exceeded {
                if let Some(compiled) = self.cache.get_mut(&id).and_then(|e| e.as_mut().ok()) {
                    compiled.disabled = true;
                }
                self.stats.retry_exhausted += 1;
            } else {
                self.recompile_after_exit(id);
            }
        }
    }

    fn compile_candidate(
        &mut self,
        candidate: DfgCandidate<'a>,
    ) -> Result<DfgCompiledBlock, DfgRefusal> {
        let block = candidate.block();
        let outcome = CompiledDfgPlan::compile_or_skip_with_profiles(
            &block,
            DfgProfileData::empty(),
            ExitProfile::empty(),
            BTreeMap::new(),
            GraphBudget::default(),
        );
        let plan = match outcome {
            CompileOutcome::Skipped { error, .. } => {
                let detail = match error {
                    PlanCompileError::Build(error) => error.to_string(),
                    PlanCompileError::Plan(error) => error.to_string(),
                    PlanCompileError::Osr(error) => error.to_string(),
                };
                return Err(DfgRefusal::Compile(detail));
            }
            CompileOutcome::Compiled(plan) => *plan,
        };
        let code = self.backend.compile(&plan)?;
        Ok(DfgCompiledBlock {
            plan,
            code,
            exits: 0,
            drift_recompiles: 0,
            entries: 0,
            osr_entries: 0,
            fallbacks: 0,
            disabled: false,
        })
    }

    fn compile_timed(
        &mut self,
        candidate: DfgCandidate<'a>,
    ) -> Result<DfgCompiledBlock, DfgRefusal> {
        let started = Instant::now();
        let result = self.compile_candidate(candidate);
        self.stats.compile_nanos = self
            .stats
            .compile_nanos
            .saturating_add(started.elapsed().as_nanos() as u64);
        result
    }

    fn block(&self, function_index: Option<usize>) -> Option<BlockView<'a>> {
        match function_index {
            None => Some(self.script.entry_block()),
            Some(index) => self.script.function_block(index),
        }
    }

    fn recompile_after_exit(&mut self, function_index: Option<usize>) {
        let Some(block) = self.block(function_index) else {
            if let Some(compiled) = self
                .cache
                .get_mut(&function_index)
                .and_then(|entry| entry.as_mut().ok())
            {
                compiled.disabled = true;
            }
            return;
        };
        let (exceeded, recompiled) = {
            let Some(compiled) = self
                .cache
                .get(&function_index)
                .and_then(|entry| entry.as_ref().ok())
            else {
                return;
            };
            if compiled.exits > self.max_exit_retries {
                (true, None)
            } else {
                (
                    false,
                    Some(compiled.plan.recompile(&block, BTreeMap::new())),
                )
            }
        };
        if exceeded {
            if let Some(compiled) = self
                .cache
                .get_mut(&function_index)
                .and_then(|entry| entry.as_mut().ok())
            {
                compiled.disabled = true;
            }
            self.stats.retry_exhausted += 1;
            return;
        }
        let Some(Ok(plan)) = recompiled else {
            if let Some(compiled) = self
                .cache
                .get_mut(&function_index)
                .and_then(|entry| entry.as_mut().ok())
            {
                compiled.disabled = true;
            }
            self.stats.refused_blocks += 1;
            return;
        };
        let compile_started = Instant::now();
        match self.backend.compile(&plan) {
            Ok(code) => {
                self.stats.compile_nanos = self
                    .stats
                    .compile_nanos
                    .saturating_add(compile_started.elapsed().as_nanos() as u64);
                if let Some(compiled) = self
                    .cache
                    .get_mut(&function_index)
                    .and_then(|entry| entry.as_mut().ok())
                {
                    compiled.plan = plan;
                    compiled.code = code;
                }
                self.stats.recompiles += 1;
            }
            Err(_) => {
                self.stats.compile_nanos = self
                    .stats
                    .compile_nanos
                    .saturating_add(compile_started.elapsed().as_nanos() as u64);
                if let Some(compiled) = self
                    .cache
                    .get_mut(&function_index)
                    .and_then(|entry| entry.as_mut().ok())
                {
                    compiled.disabled = true;
                }
                self.stats.retry_exhausted += 1;
            }
        }
    }
}

impl DfgHook for DfgTier<'_> {
    fn try_execute(
        &mut self,
        function_index: Option<usize>,
        entry: DfgEntry,
        locals: &mut [RuntimeValue],
        arguments: &mut [RuntimeValue],
        budget: usize,
    ) -> Option<DfgExecution> {
        self.stats.hook_calls += 1;
        self.stats.last_hook_function = Some(function_index);
        self.ensure(function_index);
        self.refresh_profile_drift();
        let (result, exit) = {
            let compiled = self.cache.get_mut(&function_index)?.as_mut().ok()?;
            if compiled.disabled || !compiled.plan.is_valid() {
                return None;
            }
            let mut frame = DfgFrame { locals, arguments };
            let result = compiled
                .code
                .execute(entry, &compiled.plan, &mut frame, budget);
            let exit = match &result {
                DfgExecution::Exit {
                    pc,
                    kind,
                    node,
                    recovered,
                    ..
                } => {
                    for (vreg, value) in recovered {
                        match vreg {
                            VirtualRegister::Local(index) => {
                                if let Some(slot) = frame.locals.get_mut(*index as usize) {
                                    *slot = value.clone();
                                }
                            }
                            VirtualRegister::Argument(index) => {
                                if let Some(slot) = frame.arguments.get_mut(*index as usize) {
                                    *slot = value.clone();
                                }
                            }
                            VirtualRegister::Constant(_) => {}
                        }
                    }
                    let origin = compiled
                        .plan
                        .osr_table
                        .descriptors
                        .iter()
                        .find(|descriptor| descriptor.node == *node)
                        .map(|descriptor| descriptor.origin.semantic)
                        .unwrap_or(super::ir::ByteOffset(*pc));
                    compiled
                        .plan
                        .invalidate(InvalidationReason::OsrExitObserved {
                            origin,
                            kind: *kind,
                        });
                    compiled.exits += 1;
                    Some((origin, *kind))
                }
                _ => None,
            };
            (result, exit)
        };
        if let Some((origin, kind)) = exit {
            self.stats.osr_exits += 1;
            self.stats.invalidations += 1;
            self.stats.last_exit = Some((function_index, kind, origin.0));
            self.recompile_after_exit(function_index);
        }
        let retired = if matches!(result, DfgExecution::Unsupported) {
            let mut retired = false;
            if let Some(compiled) = self
                .cache
                .get_mut(&function_index)
                .and_then(|entry| entry.as_mut().ok())
            {
                compiled.fallbacks = compiled.fallbacks.saturating_add(1);
                if compiled.entries == 0
                    && compiled.osr_entries == 0
                    && compiled.fallbacks >= MAX_NONPROFITABLE_FALLBACKS
                {
                    compiled.disabled = true;
                    retired = true;
                }
            }
            retired
        } else {
            if let Some(compiled) = self
                .cache
                .get_mut(&function_index)
                .and_then(|entry| entry.as_mut().ok())
            {
                if matches!(entry, DfgEntry::FunctionEntry) {
                    compiled.entries = compiled.entries.saturating_add(1);
                } else {
                    compiled.osr_entries = compiled.osr_entries.saturating_add(1);
                }
                compiled.fallbacks = 0;
            }
            false
        };
        if retired {
            self.stats.nonprofitable_retired += 1;
        }
        if !matches!(result, DfgExecution::Unsupported) {
            if matches!(entry, DfgEntry::FunctionEntry) {
                self.stats.graph_entries += 1;
            } else {
                self.stats.graph_osr_entries += 1;
            }
        }
        match result {
            DfgExecution::Return { .. } => {
                self.stats.graph_returns += 1;
                Some(result)
            }
            DfgExecution::Exit { .. } => Some(result),
            DfgExecution::Threw { .. } => Some(result),
            DfgExecution::BudgetExceeded { .. } => {
                self.stats.budget_exits += 1;
                Some(result)
            }
            DfgExecution::Unsupported => {
                self.stats.fallback_entries += 1;
                None
            }
        }
    }
}

/// Whether the reference backend can execute every live node in `plan`.
///
/// Supported values are exactly representable primitives and every operation
/// is free of calls, property effects and exceptions. Loops, branches, phi
/// joins and checked arithmetic stay in the selected graph; anything that
/// needs a VM object falls back to the interpreter.
#[must_use]
pub fn supports_runtime_execution(plan: &CompiledDfgPlan) -> bool {
    let graph = &plan.transformed_graph;
    let mut has_return = false;
    for block in &graph.blocks {
        if !block.reachable {
            continue;
        }
        for &nid in &block.nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            if matches!(node.op, IrOp::Return(_)) {
                has_return = true;
            }
            let supported = match &node.op {
                IrOp::GetArgument { .. }
                | IrOp::Phi { .. }
                | IrOp::Upsilon { .. }
                | IrOp::Identity(_)
                | IrOp::Check(_)
                | IrOp::LoopHint
                | IrOp::ValueAdd(_, _)
                | IrOp::ArithAdd(_, _)
                | IrOp::ValueSub(_, _)
                | IrOp::ArithSub(_, _)
                | IrOp::ValueMul(_, _)
                | IrOp::ArithMul(_, _)
                | IrOp::ValueDiv(_, _)
                | IrOp::ArithDiv(_, _)
                | IrOp::ValueMod(_, _)
                | IrOp::ArithMod(_, _)
                | IrOp::ValuePow(_, _)
                | IrOp::ArithPow(_, _)
                | IrOp::ValueNegate(_)
                | IrOp::ArithNegate(_)
                | IrOp::Inc(_)
                | IrOp::Dec(_)
                | IrOp::ValueBitwise(_, _, _)
                | IrOp::ArithBitwise(_, _, _)
                | IrOp::ValueShift(_, _, _)
                | IrOp::ArithShift(_, _, _)
                | IrOp::ValueBitNot(_)
                | IrOp::ArithBitNot(_)
                | IrOp::UInt32ToNumber(_)
                | IrOp::LogicalNot(_)
                | IrOp::CompareStrictEq(_, _)
                | IrOp::CompareEq(_, _)
                | IrOp::CompareEqNull(_)
                | IrOp::CompareRel(_, _, _)
                | IrOp::CompareBelow(_, _)
                | IrOp::CompareBelowEq(_, _)
                | IrOp::TypeTest(_, _)
                | IrOp::Pred(_, _)
                | IrOp::ToNumber(_)
                | IrOp::ToNumeric(_)
                | IrOp::ToString(_)
                | IrOp::TypeOf(_)
                | IrOp::ToPrimitive(_, _)
                | IrOp::ToPropKeyOrNumber(_)
                | IrOp::Jump { .. }
                | IrOp::Branch { .. }
                | IrOp::Return(_)
                | IrOp::Unreachable => true,
                IrOp::JSConstant(constant) => supported_constant(*constant),
                _ => false,
            };
            if !supported {
                return false;
            }
        }
    }
    has_return
}

fn supported_constant(constant: ConstantValue) -> bool {
    !matches!(
        constant,
        ConstantValue::String
            | ConstantValue::Symbol
            | ConstantValue::Other
            | ConstantValue::BigInt(None)
    )
}

fn loop_header(graph: &super::ir::SsaGraph, bytecode_offset: usize) -> Option<BlockId> {
    graph
        .nodes
        .iter()
        .find(|node| {
            node.alive
                && matches!(node.op, IrOp::LoopHint)
                && node.origin.semantic.0 == bytecode_offset
        })
        .map(|node| node.block)
}

/// Execution outcome returned by a [`CompiledTransferCode`] implementation
/// (such as the reference transfer verifier or an opt-in native FTL adapter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferRun {
    Return {
        value: RuntimeValue,
        remaining_budget: usize,
    },
    /// Entry parameter or OSR head-local guard failed before committing work;
    /// interpreter resumes with untouched registers and full budget.
    GuardFailed,
    /// Speculative numeric side exit with pre-op local recovery and exact
    /// refunded remaining VM fuel.
    SideExit {
        pc: usize,
        kind: ExitKind,
        dfg_node: NodeId,
        recovered: Vec<(VReg, RuntimeValue)>,
        remaining_budget: usize,
    },
    /// Exact VM instruction fuel exhausted at `pc`.
    BudgetExceeded { pc: usize },
    /// Transfer handle could not execute this entry (e.g. non-OSR loop offset);
    /// caller falls back cleanly to the interpreter.
    Unsupported,
}

/// Executable handle compiled from a verified [`CheckedFtlTransfer`].
pub trait CompiledTransferCode {
    fn execute_transfer(
        &mut self,
        entry: DfgEntry,
        transfer: &CheckedFtlTransfer,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> TransferRun;
}

/// Compilation seam accepting a verified [`CheckedFtlTransfer`] directly from
/// an optimized [`CompiledDfgPlan`] without reparsing bytecode.
pub trait TransferCompiler {
    fn compile_transfer(
        &mut self,
        transfer: &CheckedFtlTransfer,
    ) -> Result<Box<dyn CompiledTransferCode>, TransferRefusal>;
}

/// Reference transfer compiler (pure Rust verifier oracle, zero `unsafe`).
#[derive(Debug, Default)]
pub struct ReferenceTransferCompiler;

struct ReferenceTransferCode;

impl TransferCompiler for ReferenceTransferCompiler {
    fn compile_transfer(
        &mut self,
        transfer: &CheckedFtlTransfer,
    ) -> Result<Box<dyn CompiledTransferCode>, TransferRefusal> {
        transfer.verify_invariants()?;
        Ok(Box::new(ReferenceTransferCode))
    }
}

impl CompiledTransferCode for ReferenceTransferCode {
    fn execute_transfer(
        &mut self,
        entry: DfgEntry,
        transfer: &CheckedFtlTransfer,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> TransferRun {
        let formal = frame.arguments.get(6..).unwrap_or(&[]);
        if formal.len() < transfer.num_parameters {
            return TransferRun::GuardFailed;
        }
        let mut args = Vec::with_capacity(transfer.num_parameters);
        for value in formal.iter().take(transfer.num_parameters) {
            let Some(ev) = EvalValue::for_tier(value) else {
                return TransferRun::GuardFailed;
            };
            args.push(ev);
        }
        let (osr_pc, locals) = match entry {
            DfgEntry::FunctionEntry => (None, Vec::new()),
            DfgEntry::OsrLoop { bytecode_offset } => {
                if !transfer.osr_entry_pcs.contains(&bytecode_offset) {
                    return TransferRun::Unsupported;
                }
                let mut seeded = Vec::with_capacity(frame.locals.len());
                for value in frame.locals.iter() {
                    let Some(ev) = EvalValue::for_tier(value) else {
                        return TransferRun::GuardFailed;
                    };
                    seeded.push(ev);
                }
                (Some(bytecode_offset), seeded)
            }
        };

        let result = evaluate_checked_transfer(transfer, osr_pc, &locals, &args, budget);
        match result.outcome {
            TransferEvalOutcome::Return(value) => match value.to_runtime() {
                Some(rv) => TransferRun::Return {
                    value: rv,
                    remaining_budget: result.remaining_fuel,
                },
                None => TransferRun::Unsupported,
            },
            TransferEvalOutcome::GuardFailed { .. } => TransferRun::GuardFailed,
            TransferEvalOutcome::SideExit {
                pc,
                kind,
                dfg_node,
                recovered_locals,
                ..
            } => {
                let mut recovered = Vec::with_capacity(recovered_locals.len());
                for (slot, val) in recovered_locals {
                    let Some(rv) = val.to_runtime() else {
                        return TransferRun::Unsupported;
                    };
                    recovered.push((VirtualRegister::Local(slot), rv));
                }
                TransferRun::SideExit {
                    pc,
                    kind,
                    dfg_node,
                    recovered,
                    remaining_budget: result.remaining_fuel,
                }
            }
            TransferEvalOutcome::BudgetExceeded { pc } => TransferRun::BudgetExceeded { pc },
        }
    }
}

/// Observable counters for [`CheckedTransferBackend`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TransferCounters {
    pub attempts: usize,
    pub accepted: usize,
    pub refused: usize,
    pub entries: usize,
    pub osr_entries: usize,
    pub returns: usize,
    pub side_exits: usize,
    pub guard_exits: usize,
    pub budget_exits: usize,
    pub reference_fallbacks: usize,
    pub last_refusal: Option<TransferRefusal>,
}

/// [`DfgBackend`] that transfers proven optimized integer graphs directly into
/// a [`TransferCompiler`] (e.g. an opt-in native FTL/B3 adapter), with explicit
/// fallback to [`ReferenceBackend`] or the bytecode interpreter when a plan is
/// refused.
pub struct CheckedTransferBackend {
    compiler: Box<dyn TransferCompiler>,
    counters: Rc<RefCell<TransferCounters>>,
    require_loop: bool,
    fallback_to_reference: bool,
}

impl CheckedTransferBackend {
    /// Create a checked transfer backend targeting optimized integer loops with
    /// explicit fallback to the bytecode interpreter for unverified plans.
    #[must_use]
    pub fn new(compiler: Box<dyn TransferCompiler>) -> Self {
        Self {
            compiler,
            counters: Rc::new(RefCell::new(TransferCounters::default())),
            require_loop: true,
            fallback_to_reference: false,
        }
    }

    /// Also allow straight-line proven integer graphs (not only loops).
    #[must_use]
    pub fn allow_straight_line(mut self) -> Self {
        self.require_loop = false;
        self
    }

    /// Fall back to [`ReferenceBackend`] instead of the interpreter when a plan
    /// is refused by checked transfer (useful for mixed integer/double sessions).
    #[must_use]
    pub fn with_reference_fallback(mut self) -> Self {
        self.fallback_to_reference = true;
        self
    }

    /// Shared handle for reading [`TransferCounters`] while the backend is owned
    /// by [`DfgTier`].
    #[must_use]
    pub fn counters_handle(&self) -> Rc<RefCell<TransferCounters>> {
        self.counters.clone()
    }
}

struct CheckedTransferCode {
    transfer: CheckedFtlTransfer,
    code: Box<dyn CompiledTransferCode>,
    counters: Rc<RefCell<TransferCounters>>,
}

impl DfgCompiledCode for CheckedTransferCode {
    fn execute(
        &mut self,
        entry: DfgEntry,
        _plan: &CompiledDfgPlan,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> DfgExecution {
        let run = self
            .code
            .execute_transfer(entry, &self.transfer, frame, budget);
        let mut c = self.counters.borrow_mut();
        match run {
            TransferRun::Return {
                value,
                remaining_budget,
            } => {
                match entry {
                    DfgEntry::FunctionEntry => c.entries += 1,
                    DfgEntry::OsrLoop { .. } => c.osr_entries += 1,
                }
                c.returns += 1;
                DfgExecution::Return {
                    value,
                    remaining_budget,
                }
            }
            TransferRun::GuardFailed => {
                c.guard_exits += 1;
                DfgExecution::Unsupported
            }
            TransferRun::SideExit {
                pc,
                kind,
                dfg_node,
                recovered,
                remaining_budget,
            } => {
                match entry {
                    DfgEntry::FunctionEntry => c.entries += 1,
                    DfgEntry::OsrLoop { .. } => c.osr_entries += 1,
                }
                c.side_exits += 1;
                DfgExecution::Exit {
                    pc,
                    kind,
                    node: dfg_node,
                    recovered,
                    remaining_budget,
                }
            }
            TransferRun::BudgetExceeded { pc } => {
                match entry {
                    DfgEntry::FunctionEntry => c.entries += 1,
                    DfgEntry::OsrLoop { .. } => c.osr_entries += 1,
                }
                c.budget_exits += 1;
                DfgExecution::BudgetExceeded { pc }
            }
            TransferRun::Unsupported => DfgExecution::Unsupported,
        }
    }
}

impl DfgBackend for CheckedTransferBackend {
    fn compile(&mut self, plan: &CompiledDfgPlan) -> Result<Box<dyn DfgCompiledCode>, DfgRefusal> {
        self.counters.borrow_mut().attempts += 1;
        let extracted = if self.require_loop {
            extract_checked_integer_loop_transfer(plan)
        } else {
            extract_checked_integer_transfer(plan)
        };
        let refusal = match extracted {
            Ok(transfer) => match self.compiler.compile_transfer(&transfer) {
                Ok(code) => {
                    self.counters.borrow_mut().accepted += 1;
                    return Ok(Box::new(CheckedTransferCode {
                        transfer,
                        code,
                        counters: self.counters.clone(),
                    }));
                }
                Err(reason) => reason,
            },
            Err(reason) => reason,
        };
        {
            let mut c = self.counters.borrow_mut();
            c.refused += 1;
            c.last_refusal = Some(refusal);
        }
        if self.fallback_to_reference {
            self.counters.borrow_mut().reference_fallbacks += 1;
            ReferenceBackend.compile(plan)
        } else {
            Err(DfgRefusal::UnsupportedGraph)
        }
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    use crate::compiler::compile;

    fn warm_upper(source: &str) -> Script {
        let units: Vec<u16> = source.encode_utf16().collect();
        let script = compile(&units).unwrap();
        script.execute_value(200_000).unwrap();
        script
    }

    #[test]
    fn explicit_scan_counts_cold_positions_separately_from_yields() {
        let mut source = String::new();
        for index in 0..8 {
            source.push_str(&format!(
                "function cold{index}(x) {{ return x + {index}; }}\n"
            ));
        }
        source.push_str(
            "function hot(n) { let s = 0; let i = 0; while (i < n) { s = s + 1; i = i + 1; } return s; }\nhot(1500);\n",
        );
        let script = warm_upper(&source);
        let mut tier = DfgTier::new(&script);
        assert_eq!(tier.compile_hot_candidates(), 1);
        let stats = tier.stats();
        assert_eq!(stats.candidate_yields, 1, "{stats:?}");
        assert_eq!(stats.candidate_visits, 10, "{stats:?}");
        assert!(stats.candidate_visits > stats.candidate_yields);
        assert_eq!(tier.cache.len(), 1);
    }

    #[test]
    fn mixed_indexed_and_explicit_admission_share_the_total_ceiling() {
        let script = warm_upper(
            "function hot(n) { let s = 0; let i = 0; while (i < n) { s = s + 1; i = i + 1; } return s; }\nhot(1500);\n",
        );
        let index = (0..script.function_count())
            .find(|&index| script.tier_function_name(Some(index)) == Some("hot"))
            .unwrap();
        let mut tier = DfgTier::new(&script);
        for offset in 0..(MAX_DFG_ENTRIES - 1) {
            tier.cache
                .insert(Some(1000 + offset), Err(DfgRefusal::UnsupportedGraph));
        }
        assert_eq!(tier.cache.len(), MAX_DFG_ENTRIES - 1);
        tier.ensure(Some(index));
        assert_eq!(tier.cache.len(), MAX_DFG_ENTRIES);
        assert_eq!(tier.stats().candidate_visits, 0);
        let yields = tier.stats().candidate_yields;
        assert_eq!(tier.compile_hot_candidates(), 0);
        assert_eq!(tier.cache.len(), MAX_DFG_ENTRIES);
        assert_eq!(tier.stats().candidate_visits, 0);
        assert_eq!(tier.stats().candidate_yields, yields);
    }
}
