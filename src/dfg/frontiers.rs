// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/SSACalculator.h (SSACalculator::ensureDominanceFrontiers)
//   Source/JavaScriptCore/dfg/DFGGraph.cpp (DFG::Graph SSA phi placement usage)
//   Source/WTF/wtf/Dominators.h (idom walk)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Dominance frontiers for DFG phi placement.
//!
//! Ports `SSACalculator::ensureDominanceFrontiers` (`WTF/wtf/SSACalculator.h`),
//! the "A Simple, Fast Dominance Algorithm" (Cooper, Harvey, Kennedy 2001)
//! runner walk the DFG's SSA calculator uses before placing phis: for every
//! block with ≥ 2 predecessors, walk each predecessor's idom chain up to
//! (but not including) the block's immediate dominator, adding the block to
//! each runner's frontier. `frontier_of(b)` is exactly the set of blocks where
//! a definition in `b` needs a phi.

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
        // Sort+dedup each frontier for a stable, query-friendly shape.
        for f in &mut frontiers {
            f.sort_unstable();
            f.dedup();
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
}
