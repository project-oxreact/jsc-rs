// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/SSACalculator.h (SSACalculator::ensureDominanceFrontiers
//     and SSACalculator::computePhis)
//   Source/WTF/wtf/Dominators.h (WTF::Dominators idom walk)
//   Source/JavaScriptCore/dfg/DFGGraph.cpp (DFG::Graph SSA phi placement usage)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Dominance frontiers and iterated dominance frontier for DFG phi placement.
//!
//! Ports `SSACalculator::ensureDominanceFrontiers` and
//! `SSACalculator::computePhis` (`WTF/wtf/SSACalculator.h`):
//!
//! - [`DominanceFrontiers::new`] is the "A Simple, Fast Dominance Algorithm"
//!   (Cooper, Harvey, Kennedy 2001) runner walk: for every block with ≥ 2
//!   predecessors, walk each predecessor's idom chain up to (but not
//!   including) the block's immediate dominator, adding the block to each
//!   runner's frontier. An unreachable predecessor records the join,
//!   then its walk ends immediately at [`NONE`].
//! - [`DominanceFrontiers::iterated_frontier`] is `computePhis`'s worklist:
//!   starting from a set of blocks with defs, take each block's frontier,
//!   and push each frontier block back onto the worklist, closing over the
//!   iterated dominance frontier (the classic phi-placement closure). The
//!   per-call `visited` set prevents duplicate work, so duplicate
//!   def blocks yield each phi candidate exactly once.

use super::cfg::Cfg;
use super::dominators::{Dominators, NONE};

/// Dominance frontiers of every block, computed once
/// (`m_dominanceFrontiers` in `SSACalculator`).
#[derive(Debug, Clone, Default)]
pub struct DominanceFrontiers {
    /// `frontiers[b]` = sorted, unique blocks in the dominance frontier of
    /// `b`.
    frontiers: Vec<Vec<usize>>,
}

impl DominanceFrontiers {
    /// `ensureDominanceFrontiers` over `cfg` with dominators `dom`.
    #[must_use]
    pub fn new(cfg: &Cfg, dom: &Dominators) -> Self {
        let n = cfg.len();
        let mut frontiers: Vec<Vec<usize>> = vec![Vec::new(); n];
        for block in 0..n {
            // `if (!block || cfg.predecessors(block).size() < 2) continue;`
            if cfg.blocks[block].predecessors.len() < 2 {
                continue;
            }
            let idom = dom.idom(block);
            for &predecessor in &cfg.blocks[block].predecessors {
                let mut runner = predecessor;
                while runner != NONE && runner != idom {
                    let frontier = &mut frontiers[runner];
                    // `if (frontier.isEmpty() || frontier.last() != block)`
                    if frontier.last() != Some(&block) {
                        frontier.push(block);
                    }
                    runner = dom.idom(runner);
                }
            }
        }
        Self { frontiers }
    }

    /// The dominance frontier of `block` (`m_dominanceFrontiers[block]`).
    #[must_use]
    pub fn frontier_of(&self, block: usize) -> &[usize] {
        self.frontiers.get(block).map_or(&[], |f| f)
    }

    /// Whether `block` has a non-empty frontier.
    #[must_use]
    pub fn has_frontier(&self, block: usize) -> bool {
        !self.frontier_of(block).is_empty()
    }

    /// Iterated dominance frontier of a set of def blocks
    /// (`SSACalculator::computePhis` worklist): the closure of
    /// `frontier_of` over `def_blocks`, returned sorted and unique. Each phi candidate is returned once.
    #[must_use]
    pub fn iterated_frontier(&self, def_blocks: &[usize]) -> Vec<usize> {
        let n = self.frontiers.len();
        // A definition can itself require a phi, for example at a loop header.
        let mut visited = vec![false; n];
        let mut worklist: Vec<usize> = Vec::new();
        for &b in def_blocks {
            if b < n {
                worklist.push(b);
            }
        }
        let mut result: Vec<usize> = Vec::new();
        while let Some(block) = worklist.pop() {
            for &to in self.frontier_of(block) {
                if visited[to] {
                    continue;
                }
                visited[to] = true;
                result.push(to);
                // Phi placed at `to` becomes a new def: push it back on the
                // worklist (the closure).
                worklist.push(to);
            }
        }
        result.sort_unstable();
        result
    }
}
