// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/SSACalculator.h (SSACalculator::computePhis,
//     reachingDefAtTail/reachingDefAtHead)
//   Source/JavaScriptCore/dfg/DFGSSAConversionPhase.cpp (liveness pruning
//     functor and Upsilon-per-successor-edge phi inputs)
//   Source/JavaScriptCore/dfg/DFGSSACalculator.h (SSACalculatorAdapter)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! SSA phi placement planning via the iterated dominance frontier.
//!
//! Ports `SSACalculator::computePhis` (`WTF/wtf/SSACalculator.h`) with the
//! DFG conversion phase's liveness-pruning functor
//! (`DFGSSAConversionPhase.cpp`): for each variable, seed the worklist with
//! its def blocks (unreachable def blocks are filtered out first, since
//! they have no idom chain and can never legitimately place a phi), walk
//! the shared dominance frontiers, and at each candidate block ask the
//! pruning predicate whether the variable is live at that block's head —
//! if not, the phi is pruned (the pinned code returns `nullptr` from the
//! functor, "the safest reason for pruning is liveness"). A placed phi
//! becomes a new def and is pushed back onto the worklist, closing the
//! iterated frontier.
//!
//! This module only *plans* placements; it builds no nodes and executes
//! nothing.

use super::cfg::Cfg;
use super::dominators::{Dominators, NONE};
use super::frontiers::DominanceFrontiers;
use crate::compiler::BlockView;
use crate::liveness::{self, Frame, Locals};

/// One planned phi placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhiPlacement {
    /// The variable (local index) the phi merges.
    pub variable: u32,
    /// The block the phi is placed at (head).
    pub block: usize,
}

/// The phi placement plan for every variable: `placements[v]` lists the
/// blocks where variable `v` gets a phi, in placement order.
#[derive(Debug, Clone, Default)]
pub struct PhiPlan {
    pub placements: Vec<Vec<PhiPlacement>>,
}

impl PhiPlan {
    /// Phi blocks for `variable`.
    #[must_use]
    pub fn phis_for(&self, variable: u32) -> &[PhiPlacement] {
        self.placements.get(variable as usize).map_or(&[], |v| v)
    }

    /// Total number of planned phis.
    #[must_use]
    pub fn total_phis(&self) -> usize {
        self.placements.iter().map(Vec::len).sum()
    }
}

/// `computePhis` over `cfg` with dominators `dom` and per-variable def
/// blocks. `live_at_head(block, variable)` is the liveness-pruning
/// predicate (`block->variablesAtHead.operand(...)` in
/// `DFGSSAConversionPhase.cpp`): return `false` to prune the phi at
/// `block`.
///
/// `def_blocks[v]` lists the blocks where variable `v` is defined.
#[must_use]
pub fn plan_phis(
    cfg: &Cfg,
    dom: &Dominators,
    def_blocks: &[Vec<usize>],
    live_at_head: &dyn Fn(usize, u32) -> bool,
) -> PhiPlan {
    let df = DominanceFrontiers::new(cfg, dom);
    let n = cfg.len();
    let num_vars = def_blocks.len();
    let mut plan = PhiPlan {
        placements: vec![Vec::new(); num_vars],
    };
    for (var_index, defs) in def_blocks.iter().enumerate() {
        let variable = var_index as u32;
        // Per-variable epoch `visited` set (`visited[to] == epoch`).
        let mut visited = vec![false; n];
        let mut worklist: Vec<usize> = Vec::new();
        for &b in defs {
            // Filter unreachable definition blocks: they have no idom and
            // their frontier walk is meaningless for phi placement.
            if b < n && dom.is_reachable(b) {
                worklist.push(b);
            }
        }
        while let Some(block) = worklist.pop() {
            for &to in df.frontier_of(block) {
                if visited[to] {
                    continue;
                }
                visited[to] = true;
                // Liveness pruning: the functor returns nullptr when the
                // variable is not live at the block head.
                if !live_at_head(to, variable) {
                    continue;
                }
                plan.placements[var_index].push(PhiPlacement {
                    variable,
                    block: to,
                });
                // The placed phi is a new def for the variable.
                worklist.push(to);
            }
        }
    }
    plan
}

/// Convenience: same as [`plan_phis`] but reading live-in sets from the
/// CFG blocks directly (variable live at block head iff it is live-in
/// to the block — the liveness analysis' `live_in`).
#[must_use]
pub fn plan_phis_live_in(cfg: &Cfg, dom: &Dominators, def_blocks: &[Vec<usize>]) -> PhiPlan {
    let live: Vec<Locals> = cfg.blocks.iter().map(|b| b.live_in.clone()).collect();
    plan_phis(cfg, dom, def_blocks, &|block, variable| {
        live.get(block).is_some_and(|s| s.contains(&variable))
    })
}

/// Local definition blocks extracted from a compiled block's real bytecode:
/// for each local, the CFG block indices containing an instruction that
/// defines it (`Operation::defs` in the liveness analysis, which models
/// `op_mov`/`op_add`/... destinations and `op_enter`'s whole-frame init).
pub fn local_def_blocks(block: &BlockView<'_>) -> Result<Vec<Vec<usize>>, liveness::Error> {
    let count = block.locals() as u32;
    let frame = Frame {
        num_vars: count,
        num_callee_locals: count,
    };
    let analysis = liveness::analyze(block.bytecode(), frame)?;
    let mut def_blocks: Vec<Vec<usize>> = vec![Vec::new(); count as usize];
    // Real blocks are analysis.blocks()[1..len-1]; our Cfg block index i
    // is raw analysis index i+1.
    let raw_blocks = analysis.blocks();
    for (raw, b) in raw_blocks.iter().enumerate().skip(1) {
        if raw == raw_blocks.len() - 1 {
            break; // synthetic exit
        }
        let cfg_index = raw - 1;
        for op in &b.operations {
            for local in op.defs.clone() {
                if (local as usize) < def_blocks.len() {
                    def_blocks[local as usize].push(cfg_index);
                }
            }
        }
    }
    Ok(def_blocks)
}

/// Plan phis for every local of a compiled block, using the block's real
/// bytecode def sites and its live-in sets for pruning.
pub fn plan_block_phis(block: &BlockView<'_>) -> Result<(Cfg, Dominators, PhiPlan), PlanPhisError> {
    let cfg = super::cfg::build_cfg(block).map_err(PlanPhisError::Cfg)?;
    let dom = Dominators::new(&cfg).map_err(PlanPhisError::Dominators)?;
    let def_blocks = local_def_blocks(block).map_err(PlanPhisError::Liveness)?;
    let plan = plan_phis_live_in(&cfg, &dom, &def_blocks);
    Ok((cfg, dom, plan))
}

/// Errors from [`plan_block_phis`].
#[derive(Debug)]
pub enum PlanPhisError {
    /// CFG construction/validation failed.
    Cfg(super::cfg::CfgError),
    /// Dominator computation failed.
    Dominators(super::dominators::DominatorError),
    /// Liveness analysis (def extraction) failed.
    Liveness(liveness::Error),
}

impl std::fmt::Display for PlanPhisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cfg(e) => write!(f, "cfg: {e}"),
            Self::Dominators(e) => write!(f, "dominators: {e}"),
            Self::Liveness(e) => write!(f, "liveness: {e}"),
        }
    }
}

impl std::error::Error for PlanPhisError {}

/// Where a reaching definition comes from for one phi input edge.
///
/// Mirrors the DFG SSA conversion's value provenance
/// (`DFGSSAConversionPhase.cpp`: `valueForOperand` at a block's tail feeds
/// the `Upsilon`s into the successor phi):
///
/// - [`DefSource::Block`] — a plain definition instruction in the
///   predecessor block (a `SetLocal`/`PutStack` in CPS form);
/// - [`DefSource::Phi`] — another phi's result at the head of the
///   predecessor block (loop-carried values propagate phi-to-phi);
/// - [`DefSource::Argument`] — the implicit live-in argument value for the
///   variable at the entry block (`reachingDefAtHead` of the root, where
///   the original variable's `undefined`/argument value reaches).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefSource {
    /// A block-local definition in the predecessor block. Payload is the
    /// defining block's own index (== the predecessor for a block def).
    Block(usize),
    /// A phi result at the head of the given block (the predecessor).
    Phi(usize),
    /// The variable's live-in argument at the entry block.
    Argument,
}

/// One phi input: the predecessor edge and its reaching definition source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhiInput {
    /// Predecessor block whose tail feeds this phi edge.
    pub from_block: usize,
    /// Reaching definition source along that edge.
    pub source: DefSource,
}

/// A planned phi with its per-edge input sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhiWithInputs {
    /// The placement (variable + block).
    pub placement: PhiPlacement,
    /// One input per predecessor of the phi block, in predecessor order.
    /// Unreachable predecessors are included with an explicit
    /// [`DefSource::Argument`]-fallback marker so no edge is silently
    /// dropped.
    pub inputs: Vec<PhiInput>,
}

/// Compute reaching definition sources per incoming edge for every phi
/// in `plan`, using the CFG's real def blocks (`def_blocks[v]` = blocks with
/// a definition of variable `v`).
///
/// For each phi at block `b` for variable `v`, each predecessor `p` of `b`
/// contributes an input whose source is:
/// - [`DefSource::Phi`] if `p` itself has a phi for `v` (the phi result at
///   `p`'s head reaches through), otherwise
/// - [`DefSource::Block`] if `p` defines `v`, otherwise
/// - the nearest dominator of `p` that defines `v` (walking the idom chain,
///   like `reachingDefAtTail`), or [`DefSource::Argument`] when `p` is the
///   entry block / unreachable (no dominator defines `v`).
#[must_use]
pub fn phi_inputs(
    cfg: &Cfg,
    dom: &Dominators,
    def_blocks: &[Vec<usize>],
    plan: &PhiPlan,
) -> Vec<PhiWithInputs> {
    let n = cfg.len();
    // phis_at[b] = variables with a phi at block b.
    let mut phis_at: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (v, ps) in plan.placements.iter().enumerate() {
        for p in ps {
            if p.block < n {
                phis_at[p.block].push(v as u32);
            }
        }
    }
    let mut out = Vec::new();
    for (v, ps) in plan.placements.iter().enumerate() {
        let variable = v as u32;
        let defs = def_blocks.get(v).map_or(&[][..], |d| d.as_slice());
        for placement in ps {
            let b = placement.block;
            if b >= n {
                continue;
            }
            let mut inputs = Vec::new();
            for &p in &cfg.blocks[b].predecessors {
                let source = if phis_at[p].contains(&variable) {
                    DefSource::Phi(p)
                } else if defs.contains(&p) {
                    DefSource::Block(p)
                } else {
                    // Walk the idom chain from p for the nearest def
                    // (reachingDefAtTail). Unreachable p has idom NONE ->
                    // Argument marker, never silently skipped.
                    let mut runner = p;
                    let mut found = None;
                    while runner != NONE {
                        if phis_at[runner].contains(&variable) {
                            found = Some(DefSource::Phi(runner));
                            break;
                        }
                        if defs.contains(&runner) {
                            found = Some(DefSource::Block(runner));
                            break;
                        }
                        runner = dom.idom(runner);
                    }
                    found.unwrap_or(DefSource::Argument)
                };
                inputs.push(PhiInput {
                    from_block: p,
                    source,
                });
            }
            out.push(PhiWithInputs {
                placement: *placement,
                inputs,
            });
        }
    }
    out
}

/// Convenience: plan phis for a compiled block and compute their inputs in
/// one call.
pub fn plan_block_phi_inputs(
    block: &BlockView<'_>,
) -> Result<(Cfg, Dominators, PhiPlan, Vec<PhiWithInputs>), PlanPhisError> {
    let (cfg, dom, plan) = plan_block_phis(block)?;
    let def_blocks = local_def_blocks(block).map_err(PlanPhisError::Liveness)?;
    let inputs = phi_inputs(&cfg, &dom, &def_blocks, &plan);
    Ok((cfg, dom, plan, inputs))
}
