// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/Dominators.h (WTF::Dominators, SemiNCA, pre/post numbers)
//   Source/JavaScriptCore/dfg/{DFGDominators.h,DFGCFG.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Immediate dominators and dominance queries over the DFG CFG.
//!
//! Ports `WTF::Dominators` (`WTF/wtf/Dominators.h`) for the CFG produced by
//! [`super::cfg`]: Semi-NCA for idoms (graphs below `MAX_NODES_FOR_SEMI_NCA`,
//! the only path this engine's small CFGs take), then an idom-tree pre/post
//! numbering that answers `dominates`/`strictly_dominates` in O(1), exactly
//! as the original does. Unreachable blocks get no DFS number, hence no idom
//! and no dominance relationship with anyone — matching the original's
//! `preNumber == UINT_MAX` skip.

use super::cfg::Cfg;

/// Above this many nodes the original switches from Semi-NCA to
/// Lengauer-Tarjan (`maxNodesForSemiNCADominance`).
pub const MAX_NODES_FOR_SEMI_NCA: usize = 20_000;

/// 0 is reserved as "no DFS number" (`SemiNCA::noDFSNumber`); DFS numbers are
/// 1-based.
const NO_DFS: u32 = 0;

/// Per-block dominator data (`Dominators::BlockData` + pre/post numbers).
#[derive(Debug, Clone, Copy, Default)]
struct BlockData {
    /// DFS number -> this block has no entry for unreachable blocks (0).
    pre: u32,
    post: u32,
    /// Immediate dominator (block index), `NONE` for the root.
    idom: u32,
}

/// `usize::MAX` sentinel for "no block" (`nullptr` in the original).
pub const NONE: usize = usize::MAX;

/// Immediate dominators and pre/post numbers for one CFG.
#[derive(Debug, Clone)]
pub struct Dominators {
    data: Vec<BlockData>,
    /// DFS number -> block index (index 0 unused, DFS is 1-based).
    node_at_dfs: Vec<usize>,
    /// Block index -> DFS number (0 = unreachable).
    dfs_of: Vec<u32>,
}

impl Dominators {
    /// Compute dominators for `cfg` rooted at `cfg.entry()`
    /// (`WTF::Dominators` constructor; Semi-NCA branch).
    #[must_use]
    pub fn new(cfg: &Cfg) -> Self {
        let n = cfg.len();
        assert!(
            n <= MAX_NODES_FOR_SEMI_NCA,
            "Semi-NCA is bounded to {MAX_NODES_FOR_SEMI_NCA} nodes like the original"
        );
        let mut dom = Self {
            data: vec![BlockData::default(); n],
            node_at_dfs: vec![NONE; n + 1],
            dfs_of: vec![NO_DFS; n],
        };
        if n == 0 {
            return dom;
        }

        // Step 1: iterative DFS from the root, assigning 1-based DFS numbers
        // and recording DFS-tree parents.
        let mut parent: Vec<u32> = vec![NO_DFS; n + 1];
        let mut semi: Vec<u32> = vec![NO_DFS; n + 1];
        let mut next_dfs: u32 = 0;
        let mut worklist: Vec<(usize, u32)> = vec![(cfg.entry(), NO_DFS)];
        while let Some((node, parent_dfs)) = worklist.pop() {
            if dom.dfs_of[node] != NO_DFS {
                continue;
            }
            next_dfs += 1;
            let dfs = next_dfs;
            dom.dfs_of[node] = dfs;
            dom.node_at_dfs[dfs as usize] = node;
            parent[dfs as usize] = parent_dfs;
            semi[dfs as usize] = dfs;
            for &succ in &cfg.blocks[node].successors {
                if dom.dfs_of[succ] == NO_DFS {
                    worklist.push((succ, dfs));
                }
            }
        }
        let count = next_dfs;

        // Step 2: semidominators in reverse DFS order, with path-compressing
        // EVAL, then LINK (ancestor = parent).
        let mut label: Vec<u32> = vec![NO_DFS; n + 1];
        let mut ancestor: Vec<u32> = vec![NO_DFS; n + 1];
        for (i, slot) in label.iter_mut().enumerate().skip(1) {
            if i <= count as usize {
                *slot = i as u32;
            }
        }
        fn eval(v: u32, ancestor: &mut [u32], label: &mut [u32], semi: &[u32]) -> u32 {
            if ancestor[v as usize] == NO_DFS {
                return label[v as usize];
            }
            // Iterative path compression.
            let mut stack: Vec<u32> = Vec::new();
            let mut u = v;
            while ancestor[ancestor[u as usize] as usize] != NO_DFS {
                stack.push(u);
                u = ancestor[u as usize];
            }
            for &w in stack.iter().rev() {
                let a = ancestor[w as usize];
                if semi[label[a as usize] as usize] < semi[label[w as usize] as usize] {
                    label[w as usize] = label[a as usize];
                }
                ancestor[w as usize] = ancestor[a as usize];
            }
            label[v as usize]
        }
        for w in (2..=count).rev() {
            let node = dom.node_at_dfs[w as usize];
            for &pred in &cfg.blocks[node].predecessors {
                let v = dom.dfs_of[pred];
                if v == NO_DFS {
                    continue; // predecessor unreachable from the root
                }
                let u = eval(v, &mut ancestor, &mut label, &semi);
                semi[w as usize] = semi[w as usize].min(semi[u as usize]);
            }
            ancestor[w as usize] = parent[w as usize];
        }

        // Step 3: idom(w) = NCA(parent(w), semi(w)) — walk the idom tree up.
        let mut idom: Vec<u32> = vec![NO_DFS; n + 1];
        if count >= 1 {
            idom[1] = 1;
        }
        for w in 2..=count {
            let mut d = parent[w as usize];
            while d > semi[w as usize] {
                d = idom[d as usize];
            }
            idom[w as usize] = d;
        }
        for (w, &node) in dom
            .node_at_dfs
            .iter()
            .enumerate()
            .skip(1)
            .take(count as usize)
        {
            let idom_dfs = idom[w];
            dom.data[node].idom = if idom_dfs == w as u32 || idom_dfs == NO_DFS {
                NONE as u32
            } else {
                dom.node_at_dfs[idom_dfs as usize] as u32
            };
        }

        // Idom-tree pre/post numbering (`Dominators` worklist, Pre/Post).
        let mut next_pre: u32 = 0;
        let mut next_post: u32 = 0;
        let mut stack: Vec<(usize, bool)> = vec![(cfg.entry(), false)];
        while let Some((node, is_post)) = stack.pop() {
            if !is_post {
                dom.data[node].pre = next_pre;
                next_pre += 1;
                stack.push((node, true));
                for kid in idom_kids(&dom.data, node, n) {
                    stack.push((kid, false));
                }
            } else {
                dom.data[node].post = next_post;
                next_post += 1;
            }
        }
        dom
    }

    /// `idom(block)`: the immediate dominator, or `NONE` for the root and
    /// for unreachable blocks (both have no DFS number, like the original's
    /// `dfs <= 1` -> `nullptr`).
    #[must_use]
    pub fn idom(&self, block: usize) -> usize {
        if !self.is_reachable(block) {
            return NONE;
        }
        let d = self.data[block].idom;
        if d == NONE as u32 || d as usize == block {
            NONE
        } else {
            d as usize
        }
    }

    /// `strictlyDominates(from, to)` via pre/post interval nesting. Both
    /// blocks must be reachable (have DFS numbers) — the original skips
    /// `preNumber == UINT_MAX` blocks in every dominance query.
    #[must_use]
    pub fn strictly_dominates(&self, from: usize, to: usize) -> bool {
        match (self.dfs_of.get(from), self.dfs_of.get(to)) {
            (Some(&f), Some(&t)) if f != NO_DFS && t != NO_DFS => {
                let fd = &self.data[from];
                let td = &self.data[to];
                td.pre > fd.pre && td.post < fd.post
            }
            _ => false,
        }
    }

    /// `dominates(from, to)`: `from == to || strictlyDominates(from, to)`.
    /// Unreachable blocks are dominated by nothing, not even themselves
    /// (mirroring the original, where they have no pre number and are
    /// skipped in the self-check loops).
    #[must_use]
    pub fn dominates(&self, from: usize, to: usize) -> bool {
        if !self.is_reachable(from) || !self.is_reachable(to) {
            return false;
        }
        from == to || self.strictly_dominates(from, to)
    }

    /// Whether `block` is reachable from the root (has a DFS number).
    #[must_use]
    pub fn is_reachable(&self, block: usize) -> bool {
        self.dfs_of.get(block).copied().unwrap_or(NO_DFS) != NO_DFS
    }

    /// Iterate all strict dominators of `to`, nearest first
    /// (`forAllStrictDominatorsOf`).
    pub fn strict_dominators_of(&self, to: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = self.idom(to);
        while cur != NONE {
            out.push(cur);
            cur = self.idom(cur);
        }
        out
    }
}

/// Children of `node` in the idom tree, in index order.
fn idom_kids(data: &[BlockData], node: usize, n: usize) -> Vec<usize> {
    (0..n).filter(|&k| data[k].idom as usize == node).collect()
}

/// Independent oracle: naive iterative dominator sets
/// (`Dominators`' `naiveDominators` self-check). dom(root) = {root};
/// dom(n) = {n} ∪ ⋂ dom(p) over reachable predecessors p; iterate to a
/// fixed point. Unreachable nodes are excluded.
#[must_use]
pub fn naive_dominator_sets(cfg: &Cfg) -> Vec<Vec<usize>> {
    let n = cfg.len();
    let reachable: Vec<bool> = {
        let mut r = vec![false; n];
        if n > 0 {
            let mut stack = vec![cfg.entry()];
            while let Some(b) = stack.pop() {
                if r[b] {
                    continue;
                }
                r[b] = true;
                stack.extend(cfg.blocks[b].successors.iter().copied());
            }
        }
        r
    };
    let mut dom: Vec<Option<Vec<usize>>> = vec![None; n];
    if n > 0 {
        dom[cfg.entry()] = Some(vec![cfg.entry()]);
    }
    let all: Vec<usize> = (0..n).filter(|&i| reachable[i]).collect();
    for &i in &all {
        if dom[i].is_none() {
            dom[i] = Some(all.clone());
        }
    }
    loop {
        let mut changed = false;
        for i in 0..n {
            if !reachable[i] || i == cfg.entry() || dom[i].is_none() {
                continue;
            }
            let preds: Vec<usize> = cfg.blocks[i]
                .predecessors
                .iter()
                .copied()
                .filter(|&p| reachable[p] && dom[p].is_some())
                .collect();
            let mut set: Vec<usize> = if preds.is_empty() {
                Vec::new()
            } else {
                let mut s = dom[preds[0]].clone().unwrap();
                for &p in &preds[1..] {
                    let dp = dom[p].clone().unwrap();
                    s.retain(|x| dp.contains(x));
                }
                s
            };
            set.push(i);
            set.sort_unstable();
            set.dedup();
            if dom[i].as_ref() != Some(&set) {
                dom[i] = Some(set);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    dom.into_iter().map(|d| d.unwrap_or_default()).collect()
}
