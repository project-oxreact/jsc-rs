// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/SSACalculator.h (SSACalculator::computePhis)
//   Source/JavaScriptCore/dfg/DFGSSAConversionPhase.cpp (liveness pruning functor)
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
use super::dominators::Dominators;
use super::frontiers::DominanceFrontiers;
use crate::liveness::Locals;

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
