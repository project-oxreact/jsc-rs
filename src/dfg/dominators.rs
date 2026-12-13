// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/Dominators.h (WTF::Dominators, SemiNCA, LengauerTarjan,
//     pre/post numbers)
//   Source/JavaScriptCore/dfg/{DFGDominators.h,DFGCFG.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Immediate dominators and dominance queries over the DFG CFG.
//!
//! Ports `WTF::Dominators` (`WTF/wtf/Dominators.h`) for the CFG produced by
//! [`super::cfg`]. Blocks at or below [`MAX_NODES_FOR_SEMI_NCA`] use Semi-NCA,
//! larger graphs use the Lengauer-Tarjan fallback — exactly the original's
//! `numNodes() <= maxNodesForSemiNCADominance` switch, so no size is ever
//! rejected. Both paths then build an idom tree with a linear child list and
//! pre/post numbers that answer `dominates`/`strictly_dominates` in O(1).
//! Unreachable blocks get no DFS number, hence no idom and no dominance
//! relationship with anyone — matching the original's `preNumber == UINT_MAX`
//! skip.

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
    /// Pre number in the idom tree; 0 for unreachable blocks.
    pre: u32,
    /// Post number in the idom tree; 0 for unreachable blocks.
    post: u32,
    /// Immediate dominator (block index), `NONE` for the root.
    idom: u32,
}

/// `usize::MAX` sentinel for "no block" (`nullptr` in the original).
pub const NONE: usize = usize::MAX;

/// Immediate dominators, idom-tree child lists and pre/post numbers for one
/// CFG.
#[derive(Debug, Clone)]
pub struct Dominators {
    data: Vec<BlockData>,
    /// DFS number -> block index (index 0 unused, DFS is 1-based).
    node_at_dfs: Vec<usize>,
    /// Block index -> DFS number (0 = unreachable).
    dfs_of: Vec<u32>,
    /// Idom-tree children: `kids[i]` lists the blocks whose idom is `i`.
    kids: Vec<Vec<usize>>,
}

/// Errors from dominator computation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DominatorError {
    /// The CFG is empty (no entry block to root at).
    EmptyGraph,
}

impl std::fmt::Display for DominatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyGraph => write!(f, "cannot compute dominators of an empty CFG"),
        }
    }
}

impl std::error::Error for DominatorError {}

impl Dominators {
    /// Compute dominators for `cfg` rooted at `cfg.entry()`
    /// (`WTF::Dominators` constructor). Returns
    /// [`DominatorError::EmptyGraph`] for an empty CFG instead of panicking.
    ///
    /// Graphs with at most [`MAX_NODES_FOR_SEMI_NCA`] blocks use Semi-NCA;
    /// larger graphs fall back to Lengauer-Tarjan, like the original.
    pub fn new(cfg: &Cfg) -> Result<Self, DominatorError> {
        if cfg.is_empty() {
            return Err(DominatorError::EmptyGraph);
        }
        if cfg.len() <= MAX_NODES_FOR_SEMI_NCA {
            Self::semi_nca(cfg)
        } else {
            Self::lengauer_tarjan(cfg)
        }
    }

    /// Semi-NCA (`Dominators.h` `SemiNCA`): DFS numbers, semidominators with
    /// path-compressing EVAL, idom = NCA(parent, semi).
    fn semi_nca(cfg: &Cfg) -> Result<Self, DominatorError> {
        let n = cfg.len();
        let mut dom = Self {
            data: vec![BlockData::default(); n],
            node_at_dfs: vec![NONE; n + 1],
            dfs_of: vec![NO_DFS; n],
            kids: vec![Vec::new(); n],
        };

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
        Ok(dom.finish_pre_post(cfg))
    }

    /// Lengauer-Tarjan (`Dominators.h` `LengauerTarjan`, the simple EVAL/LINK
    /// variant): DFS pre-numbering, semidominators + implicit idoms via buckets,
    /// then explicit idoms. Used above [`MAX_NODES_FOR_SEMI_NCA`] where the
    /// original switches algorithms. All numbering is pre-number based, so it
    /// is not bounded by 16-bit DFS numbers.
    fn lengauer_tarjan(cfg: &Cfg) -> Result<Self, DominatorError> {
        let n = cfg.len();
        let mut dom = Self {
            data: vec![BlockData::default(); n],
            node_at_dfs: vec![NONE; n + 1],
            dfs_of: vec![NO_DFS; n],
            kids: vec![Vec::new(); n],
        };

        // Step 1: `computeDepthFirstPreNumbering` — worklist that tracks the
        // successor index so a block's parent is set by the first discovery.
        #[derive(Clone, Copy)]
        struct Item {
            node: usize,
            succ_index: usize,
        }
        let mut pre_of: Vec<u32> = vec![NO_DFS; n];
        let mut parent: Vec<usize> = vec![NONE; n];
        let mut next_pre: u32 = 0;
        let mut worklist: Vec<Item> = vec![Item {
            node: cfg.entry(),
            succ_index: 0,
        }];
        while let Some(item) = worklist.pop() {
            let block = item.node;
            if item.succ_index == 0 {
                next_pre += 1;
                pre_of[block] = next_pre;
                dom.dfs_of[block] = next_pre;
                dom.node_at_dfs[next_pre as usize] = block;
            }
            let succs = &cfg.blocks[block].successors;
            if item.succ_index < succs.len() {
                let succ = succs[item.succ_index];
                if item.succ_index + 1 < succs.len() {
                    worklist.push(Item {
                        node: block,
                        succ_index: item.succ_index + 1,
                    });
                }
                if pre_of[succ] == NO_DFS {
                    worklist.push(Item {
                        node: succ,
                        succ_index: 0,
                    });
                    parent[succ] = block;
                }
            }
        }
        let count = next_pre;

        // Steps 2-4, indexed by pre number (1-based, 0 unused).
        let mut semi: Vec<u32> = vec![NO_DFS; n + 1];
        let mut ancestor: Vec<usize> = vec![NONE; n];
        let mut label: Vec<usize> = vec![NONE; n];
        let mut implicit_dom: Vec<usize> = vec![NONE; n];
        let mut bucket: Vec<Vec<usize>> = vec![Vec::new(); n];
        for b in 0..n {
            if pre_of[b] != NO_DFS {
                semi[pre_of[b] as usize] = pre_of[b];
                label[b] = b;
            }
        }
        fn eval(
            block: usize,
            ancestor: &[usize],
            label: &mut [usize],
            semi_pre: &[u32],
            pre_of: &[u32],
        ) -> usize {
            if ancestor[block] == NONE {
                return block;
            }
            compress(block, ancestor, label, semi_pre, pre_of);
            label[block]
        }
        fn compress(
            initial: usize,
            ancestor: &[usize],
            label: &mut [usize],
            semi_pre: &[u32],
            pre_of: &[u32],
        ) {
            let anc = ancestor[initial];
            if anc == NONE || ancestor[anc] == NONE {
                return;
            }
            let mut stack: Vec<usize> = Vec::new();
            let mut b = initial;
            while ancestor[b] != NONE {
                stack.push(b);
                b = ancestor[b];
            }
            // Process from the top of the chain down, skipping the last two
            // (they have no ancestor-of-ancestor).
            for i in (0..stack.len().saturating_sub(2)).rev() {
                let block = stack[i];
                let a = ancestor[block];
                let label_of_a = label[a];
                if semi_pre[pre_of[label_of_a] as usize] < semi_pre[pre_of[label[block]] as usize] {
                    label[block] = label_of_a;
                }
            }
        }
        for current_pre in (2..=count as usize).rev() {
            let block = dom.node_at_dfs[current_pre];
            // Step 2: semidominator over predecessors.
            for &pred in &cfg.blocks[block].predecessors {
                if pre_of[pred] == NO_DFS {
                    continue; // unreachable predecessor
                }
                let intermediate = eval(pred, &ancestor, &mut label, &semi, &pre_of);
                semi[current_pre] = semi[current_pre].min(semi[pre_of[intermediate] as usize]);
            }
            let bucket_pre = semi[current_pre] as usize;
            bucket[dom.node_at_dfs[bucket_pre]].push(block);
            // LINK(parent, block).
            ancestor[block] = parent[block];
            // Step 3: implicit idoms for the parent's bucket.
            let p = parent[block];
            let bucket_blocks: Vec<usize> = std::mem::take(&mut bucket[p]);
            for semi_dominee in bucket_blocks {
                let possible = eval(semi_dominee, &ancestor, &mut label, &semi, &pre_of);
                implicit_dom[semi_dominee] =
                    if semi[pre_of[possible] as usize] < semi[pre_of[semi_dominee] as usize] {
                        possible
                    } else {
                        p
                    };
            }
        }
        // Step 4: explicit idoms. The root (pre 1) has no idom; leave it NONE.
        for (current_pre, &block) in dom
            .node_at_dfs
            .iter()
            .enumerate()
            .skip(2)
            .take((count as usize).saturating_sub(1))
        {
            let d = implicit_dom[block];
            let semi_block = dom.node_at_dfs[semi[current_pre] as usize];
            implicit_dom[block] = if d != semi_block && d != NONE {
                implicit_dom[d]
            } else {
                d
            };
        }
        for &block in dom.node_at_dfs.iter().skip(1).take(count as usize) {
            let d = implicit_dom[block];
            dom.data[block].idom = if d == block || d == NONE {
                NONE as u32
            } else {
                d as u32
            };
        }
        Ok(dom.finish_pre_post(cfg))
    }

    /// Build the idom-tree child lists once, then pre/post number the tree
    /// (`Dominators` worklist, Pre/Post). Linear in the number of nodes.
    fn finish_pre_post(mut self, cfg: &Cfg) -> Self {
        let n = self.data.len();
        self.kids = vec![Vec::new(); n];
        for block in 0..n {
            let idom = self.data[block].idom;
            if idom != NONE as u32 && (idom as usize) < n {
                self.kids[idom as usize].push(block);
            }
        }
        let mut next_pre: u32 = 0;
        let mut next_post: u32 = 0;
        let mut stack: Vec<(usize, bool)> = vec![(cfg.entry(), false)];
        while let Some((node, is_post)) = stack.pop() {
            if !is_post {
                self.data[node].pre = next_pre;
                next_pre += 1;
                stack.push((node, true));
                for &kid in &self.kids[node] {
                    stack.push((kid, false));
                }
            } else {
                self.data[node].post = next_post;
                next_post += 1;
            }
        }
        self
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

    /// Children of `block` in the idom tree (linear precomputed list).
    #[must_use]
    pub fn idom_children(&self, block: usize) -> &[usize] {
        self.kids.get(block).map_or(&[], |k| k)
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
