// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3CFG.h        (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Dominators.h (Copyright (C) 2015-2023 Apple Inc.)
//   Source/WTF/wtf/Dominators.h             (Copyright (C) 2011-2017 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! B3 dominator tree computation and O(1) dominance queries.
//!
//! Mirrors pinned `B3::Dominators` (`WTF::Dominators<B3::CFG>`):
//! - Uses iterative Semi-NCA for procedures up to [`MAX_NODES_FOR_SEMI_NCA`]
//!   blocks and falls back to iterative Lengauer-Tarjan above that bound,
//!   with zero recursive walks over the CFG or dominator tree.
//! - Computes Dietz pre/post DFS numbers over the dominator tree for O(1)
//!   `dominates` / `strictly_dominates` queries.
//! - Tracks the procedure's CFG epoch so stale snapshots are explicitly
//!   detected after block, terminal, or edge mutations.
//! - Rejects out-of-range or removed [`BlockId`] handles with
//!   [`ValueError::OutOfRange`] instead of panicking; unreachable live
//!   blocks have no immediate dominator and participate in no dominance
//!   relation (matching pinned `NaiveDominators`).

use super::procedure::Procedure;
use super::value::{BlockId, HandleId, ProcedureId, ValueError};

/// Above this many block slots we switch from 16-bit Semi-NCA to
/// Lengauer-Tarjan, matching pinned `WTF::Dominators::maxNodesForSemiNCADominance`.
pub const MAX_NODES_FOR_SEMI_NCA: usize = 20_000;

/// Dominator tree for a validated B3 [`Procedure`], adapted from pinned
/// `B3::Dominators` / `WTF::Dominators<B3::CFG>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dominators {
    proc_id: ProcedureId,
    cfg_epoch: u64,
    alive: Vec<bool>,
    idom_parent: Vec<Option<BlockId>>,
    idom_kids: Vec<Vec<BlockId>>,
    pre_number: Vec<Option<u32>>,
    post_number: Vec<Option<u32>>,
}

impl Dominators {
    /// Compute dominators for `proc` after validating its CFG. Uses
    /// iterative Semi-NCA up to [`MAX_NODES_FOR_SEMI_NCA`] block slots and
    /// iterative Lengauer-Tarjan above that bound.
    pub fn compute(proc: &Procedure) -> Result<Dominators, ValueError> {
        proc.validate_cfg()?;
        let idom_parent = if proc.block_len() <= MAX_NODES_FOR_SEMI_NCA {
            compute_semi_nca(proc)
        } else {
            compute_lengauer_tarjan(proc)
        };
        Ok(Self::from_idoms(proc, idom_parent))
    }

    /// Compute dominators explicitly using the iterative Lengauer-Tarjan
    /// path (after validating `proc`), enabling deterministic cross-checks
    /// against Semi-NCA on small graphs.
    pub fn compute_with_lengauer_tarjan(proc: &Procedure) -> Result<Dominators, ValueError> {
        proc.validate_cfg()?;
        let idom_parent = compute_lengauer_tarjan(proc);
        Ok(Self::from_idoms(proc, idom_parent))
    }

    fn from_idoms(proc: &Procedure, idom_parent: Vec<Option<BlockId>>) -> Dominators {
        let n = proc.block_len();
        let mut alive = vec![false; n];
        let mut idom_kids: Vec<Vec<BlockId>> = vec![Vec::new(); n];
        for idx in 0..n {
            let block = proc.block_id(idx as u32);
            if !proc.is_block_live(block) {
                continue;
            }
            alive[idx] = true;
            if let Some(parent) = idom_parent[idx] {
                let pidx = parent.index() as usize;
                if pidx < n {
                    idom_kids[pidx].push(block);
                }
            }
        }
        // Keep child lists in ascending BlockId order for deterministic
        // pre/post numbering and tree walks.
        for kids in &mut idom_kids {
            kids.sort();
        }

        let mut pre_number = vec![None; n];
        let mut post_number = vec![None; n];
        if n > 0 && alive[0] {
            #[derive(Clone, Copy)]
            enum TreeVisit {
                Pre(usize),
                Post(usize),
            }
            let mut next_pre: u32 = 0;
            let mut next_post: u32 = 0;
            let mut stack: Vec<TreeVisit> = vec![TreeVisit::Pre(0)];
            while let Some(step) = stack.pop() {
                match step {
                    TreeVisit::Pre(idx) => {
                        pre_number[idx] = Some(next_pre);
                        next_pre += 1;
                        stack.push(TreeVisit::Post(idx));
                        for &kid in idom_kids[idx].iter().rev() {
                            stack.push(TreeVisit::Pre(kid.index() as usize));
                        }
                    }
                    TreeVisit::Post(idx) => {
                        post_number[idx] = Some(next_post);
                        next_post += 1;
                    }
                }
            }
        }

        Dominators {
            proc_id: proc.id(),
            cfg_epoch: proc.cfg_epoch(),
            alive,
            idom_parent,
            idom_kids,
            pre_number,
            post_number,
        }
    }

    /// Owning procedure identity at the time these dominators were computed.
    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    /// CFG epoch at which these dominators were computed.
    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
    }

    /// Number of block slots in the procedure when computed.
    pub fn block_len(&self) -> usize {
        self.alive.len()
    }

    /// Whether `proc` is a different procedure or has mutated its CFG since
    /// this analysis was computed.
    pub fn is_stale(&self, proc: &Procedure) -> bool {
        self.proc_id != proc.id()
            || self.cfg_epoch != proc.cfg_epoch()
            || self.alive.len() != proc.block_len()
    }

    /// Return `Err(ValueError::StaleAnalysis)` if `proc` is a different
    /// procedure or has mutated its CFG since this analysis was computed.
    pub fn require_fresh(&self, proc: &Procedure) -> Result<(), ValueError> {
        if self.is_stale(proc) {
            return Err(ValueError::StaleAnalysis {
                expected_epoch: self.cfg_epoch,
                actual_epoch: proc.cfg_epoch(),
            });
        }
        Ok(())
    }

    fn check_live(&self, block: BlockId) -> Result<usize, ValueError> {
        if !block.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            });
        }
        let idx = block.index() as usize;
        if self.alive.get(idx).copied().unwrap_or(false) {
            Ok(idx)
        } else {
            Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            })
        }
    }

    /// Whether `block` was reachable from the root (block 0) when dominators
    /// were computed.
    pub fn is_reachable(&self, block: BlockId) -> Result<bool, ValueError> {
        let idx = self.check_live(block)?;
        Ok(self.pre_number[idx].is_some())
    }

    /// Immediate dominator of `block`, or `Ok(None)` for the root block and
    /// unreachable live blocks.
    pub fn idom(&self, block: BlockId) -> Result<Option<BlockId>, ValueError> {
        let idx = self.check_live(block)?;
        Ok(self.idom_parent[idx])
    }

    /// Direct children of `block` in the dominator tree (ascending id order).
    pub fn idom_children(&self, block: BlockId) -> Result<&[BlockId], ValueError> {
        let idx = self.check_live(block)?;
        Ok(&self.idom_kids[idx])
    }

    /// O(1) strict dominance test via Dietz pre/post intervals. Returns
    /// `Ok(false)` if either live block is unreachable.
    pub fn strictly_dominates(&self, from: BlockId, to: BlockId) -> Result<bool, ValueError> {
        let fidx = self.check_live(from)?;
        let tidx = self.check_live(to)?;
        match (
            self.pre_number[fidx],
            self.post_number[fidx],
            self.pre_number[tidx],
            self.post_number[tidx],
        ) {
            (Some(f_pre), Some(f_post), Some(t_pre), Some(t_post)) => {
                Ok(t_pre > f_pre && t_post < f_post)
            }
            _ => Ok(false),
        }
    }

    /// O(1) reflexive dominance test. Returns `Ok(false)` if either live
    /// block is unreachable (unreachable blocks are dominated by nothing,
    /// matching pinned `NaiveDominators`).
    pub fn dominates(&self, from: BlockId, to: BlockId) -> Result<bool, ValueError> {
        let fidx = self.check_live(from)?;
        let tidx = self.check_live(to)?;
        if self.pre_number[fidx].is_none() || self.pre_number[tidx].is_none() {
            return Ok(false);
        }
        if from == to {
            return Ok(true);
        }
        self.strictly_dominates(from, to)
    }

    /// All dominators of `to`, starting with `to` itself and walking up the
    /// immediate-dominator chain to the root (matching pinned
    /// `forAllDominatorsOf`). Returns empty for an unreachable live block.
    pub fn dominators_of(&self, to: BlockId) -> Result<Vec<BlockId>, ValueError> {
        let idx = self.check_live(to)?;
        if self.pre_number[idx].is_none() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut cur = Some(to);
        let limit = self.alive.len();
        while let Some(block) = cur {
            if out.len() >= limit {
                break;
            }
            out.push(block);
            cur = self.idom_parent[block.index() as usize];
        }
        Ok(out)
    }

    /// All strict dominators of `to`, starting with `idom(to)` and walking
    /// up to the root (matching pinned `forAllStrictDominatorsOf`).
    pub fn strict_dominators_of(&self, to: BlockId) -> Result<Vec<BlockId>, ValueError> {
        let idx = self.check_live(to)?;
        if self.pre_number[idx].is_none() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut cur = self.idom_parent[idx];
        let limit = self.alive.len();
        while let Some(block) = cur {
            if out.len() >= limit {
                break;
            }
            out.push(block);
            cur = self.idom_parent[block.index() as usize];
        }
        Ok(out)
    }

    /// All blocks dominated by `from` (including `from` itself), collected
    /// iteratively in dominator-tree pre-order. Empty for an unreachable
    /// live block.
    pub fn blocks_dominated_by(&self, from: BlockId) -> Result<Vec<BlockId>, ValueError> {
        let idx = self.check_live(from)?;
        if self.pre_number[idx].is_none() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut stack = vec![from];
        while let Some(block) = stack.pop() {
            out.push(block);
            for &kid in self.idom_kids[block.index() as usize].iter().rev() {
                stack.push(kid);
            }
        }
        Ok(out)
    }

    /// All blocks strictly dominated by `from`, collected iteratively in
    /// dominator-tree pre-order. Empty for an unreachable live block.
    pub fn blocks_strictly_dominated_by(&self, from: BlockId) -> Result<Vec<BlockId>, ValueError> {
        let idx = self.check_live(from)?;
        if self.pre_number[idx].is_none() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut stack: Vec<BlockId> = self.idom_kids[idx].iter().rev().copied().collect();
        while let Some(block) = stack.pop() {
            out.push(block);
            for &kid in self.idom_kids[block.index() as usize].iter().rev() {
                stack.push(kid);
            }
        }
        Ok(out)
    }

    /// All reachable blocks in deterministic dominator-tree pre-order.
    pub fn dominator_tree_pre_order(&self) -> Vec<BlockId> {
        if self.alive.is_empty() || !self.alive[0] {
            return Vec::new();
        }
        self.blocks_dominated_by(BlockId::with_proc(0, self.proc_id))
            .unwrap_or_default()
    }

    /// Dominance frontier of `from` over `proc`, matching pinned
    /// `WTF::Dominators::dominanceFrontierOf`: all blocks `to` such that
    /// `from` dominates an immediate predecessor of `to` but does not
    /// strictly dominate `to`. Rejects stale analysis and out-of-range
    /// handles. Returned sorted and deduplicated.
    pub fn dominance_frontier_of(
        &self,
        proc: &Procedure,
        from: BlockId,
    ) -> Result<Vec<BlockId>, ValueError> {
        self.require_fresh(proc)?;
        let dominated = self.blocks_dominated_by(from)?;
        let mut seen = vec![false; self.alive.len()];
        let mut frontier = Vec::new();
        for block in dominated {
            if let Some(succs) = proc.successors_of(block) {
                for &to in succs {
                    let tidx = to.index() as usize;
                    if tidx < seen.len()
                        && self.alive[tidx]
                        && !seen[tidx]
                        && !self.strictly_dominates(from, to)?
                    {
                        seen[tidx] = true;
                        frontier.push(to);
                    }
                }
            }
        }
        frontier.sort();
        Ok(frontier)
    }

    /// Iterated dominance frontier of `blocks` over `proc`, matching pinned
    /// `WTF::Dominators::iteratedDominanceFrontierOf` via an iterative
    /// worklist. Rejects stale analysis and out-of-range handles.
    pub fn iterated_dominance_frontier_of(
        &self,
        proc: &Procedure,
        blocks: &[BlockId],
    ) -> Result<Vec<BlockId>, ValueError> {
        self.require_fresh(proc)?;
        for &block in blocks {
            self.check_live(block)?;
        }
        let mut in_idf = vec![false; self.alive.len()];
        let mut worklist: Vec<BlockId> = blocks.to_vec();
        let mut result = Vec::new();
        while let Some(block) = worklist.pop() {
            for df_block in self.dominance_frontier_of(proc, block)? {
                let idx = df_block.index() as usize;
                if !in_idf[idx] {
                    in_idf[idx] = true;
                    result.push(df_block);
                    worklist.push(df_block);
                }
            }
        }
        result.sort();
        Ok(result)
    }

    /// Self-check mirroring pinned `WTF::Dominators(..., selfCheck = true)`:
    /// verifies that range-based `dominates` matches both the iterative
    /// idom-chain walk and the independent fixed-point [`naive_dominator_sets`]
    /// oracle on every pair of live blocks.
    pub fn self_check(&self, proc: &Procedure) -> Result<(), ValueError> {
        self.require_fresh(proc)?;
        let oracle = naive_dominator_sets(proc)?;
        for from in proc.blocks() {
            for to in proc.blocks() {
                let range_dom = self.dominates(from, to)?;
                let chain_dom = self.idom_chain_dominates(from, to);
                let oracle_dom = oracle[to.index() as usize].binary_search(&from).is_ok();
                if range_dom != chain_dom || range_dom != oracle_dom {
                    return Err(ValueError::BadEdge {
                        block: to,
                        detail: "dominator self-check failed against reference oracle",
                    });
                }
            }
        }
        Ok(())
    }

    fn idom_chain_dominates(&self, from: BlockId, to: BlockId) -> bool {
        let tidx = to.index() as usize;
        let fidx = from.index() as usize;
        if tidx >= self.alive.len()
            || fidx >= self.alive.len()
            || self.pre_number[tidx].is_none()
            || self.pre_number[fidx].is_none()
        {
            return false;
        }
        let mut cur = Some(to);
        let mut steps = 0usize;
        while let Some(block) = cur {
            if block == from {
                return true;
            }
            steps += 1;
            if steps > self.alive.len() {
                break;
            }
            cur = self.idom_parent[block.index() as usize];
        }
        false
    }
}

/// Independent iterative dataflow fixed-point dominator-set solver, adapted
/// from pinned `WTF::Dominators::NaiveDominators` (extended to handle back
/// edges into root block 0 and unreachable cycles cleanly). Returns, for
/// every block slot `i`, the sorted list of blocks dominating `i` (empty for
/// unreachable or removed blocks).
pub fn naive_dominator_sets(proc: &Procedure) -> Result<Vec<Vec<BlockId>>, ValueError> {
    proc.validate_cfg()?;
    let n = proc.block_len();
    if n == 0 || !proc.is_block_live(proc.block_id(0)) {
        return Ok(vec![Vec::new(); n]);
    }

    let rpo = proc.blocks_in_reverse_post_order();
    let mut reachable = vec![false; n];
    for &b in &rpo {
        reachable[b.index() as usize] = true;
    }

    let words = n.div_ceil(64);
    let mut all_reachable = vec![0u64; words];
    for (idx, &is_reach) in reachable.iter().enumerate() {
        if is_reach {
            all_reachable[idx / 64] |= 1u64 << (idx % 64);
        }
    }

    let mut doms: Vec<Vec<u64>> = vec![vec![0u64; words]; n];
    doms[0][0] = 1u64; // root is dominated only by itself
    for &b in &rpo {
        let idx = b.index() as usize;
        if idx != 0 {
            doms[idx].clone_from(&all_reachable);
        }
    }

    let mut scratch = vec![0u64; words];
    let max_iters = rpo.len().saturating_add(2);
    for _ in 0..max_iters {
        let mut changed = false;
        for &b in &rpo {
            let idx = b.index() as usize;
            if idx == 0 {
                continue;
            }
            let Some(preds) = proc.predecessors_of(b) else {
                continue;
            };
            let mut first = true;
            for &p in preds {
                let pidx = p.index() as usize;
                if pidx >= n || !reachable[pidx] {
                    continue;
                }
                if first {
                    scratch.clone_from(&doms[pidx]);
                    first = false;
                } else {
                    for (s, &d) in scratch.iter_mut().zip(&doms[pidx]) {
                        *s &= d;
                    }
                }
            }
            if first {
                // No reachable predecessors (should not happen for non-root RPO block).
                continue;
            }
            scratch[idx / 64] |= 1u64 << (idx % 64);
            if doms[idx] != scratch {
                doms[idx].clone_from(&scratch);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut out = vec![Vec::new(); n];
    for (idx, bits) in doms.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        let mut set = Vec::new();
        for (w, &word) in bits.iter().enumerate() {
            let mut rem = word;
            while rem != 0 {
                let bit = rem.trailing_zeros() as usize;
                let bidx = w * 64 + bit;
                if bidx < n {
                    set.push(proc.block_id(bidx as u32));
                }
                rem &= rem - 1;
            }
        }
        out[idx] = set;
    }
    Ok(out)
}

/// Iterative Semi-NCA immediate dominator solver (Georgiadis 2005), adapted
/// from pinned `WTF::Dominators::SemiNCA`. Uses 16-bit 1-based DFS numbers
/// (`0` = unreachable / no ancestor), valid for `proc.block_len() <= MAX_NODES_FOR_SEMI_NCA`.
fn compute_semi_nca(proc: &Procedure) -> Vec<Option<BlockId>> {
    const NO_DFS: u16 = 0;

    #[derive(Clone, Copy, Default)]
    struct SemiData {
        node_index: u16,
        parent: u16,
        semi: u16,
        label: u16,
        ancestor: u16,
        idom: u16,
    }

    let n = proc.block_len();
    let mut idom_parent = vec![None; n];
    if n == 0 || !proc.is_block_live(proc.block_id(0)) {
        return idom_parent;
    }
    debug_assert!(n < u16::MAX as usize);

    let mut node_to_dfs: Vec<u16> = vec![NO_DFS; n];
    let mut data: Vec<SemiData> = vec![SemiData::default(); n + 1];

    // Step 1: iterative DFS numbering and DFS-tree parent links.
    let mut count: u16 = 0;
    let mut worklist: Vec<(u16, u16)> = vec![(0, NO_DFS)];
    while let Some((node_idx, parent_dfs)) = worklist.pop() {
        if node_to_dfs[node_idx as usize] != NO_DFS {
            continue;
        }
        count += 1;
        let dfs = count;
        node_to_dfs[node_idx as usize] = dfs;
        data[dfs as usize] = SemiData {
            node_index: node_idx,
            parent: parent_dfs,
            semi: dfs,
            label: dfs,
            ancestor: NO_DFS,
            idom: NO_DFS,
        };
        if let Some(succs) = proc.successors_of(proc.block_id(u32::from(node_idx))) {
            for &succ in succs {
                let sidx = succ.index() as usize;
                if sidx < n && proc.is_block_live(succ) && node_to_dfs[sidx] == NO_DFS {
                    worklist.push((sidx as u16, dfs));
                }
            }
        }
    }

    // Step 2: compute semidominators in reverse DFS order using iterative
    // path-compressing EVAL, then LINK each node to its DFS parent.
    let mut compress_stack: Vec<u16> = Vec::new();
    let eval = |v: u16, data: &mut [SemiData], stack: &mut Vec<u16>| -> u16 {
        if data[v as usize].ancestor == NO_DFS {
            return data[v as usize].label;
        }
        stack.clear();
        let mut u = v;
        while data[data[u as usize].ancestor as usize].ancestor != NO_DFS {
            stack.push(u);
            u = data[u as usize].ancestor;
        }
        while let Some(node) = stack.pop() {
            let anc = data[node as usize].ancestor;
            let anc_label = data[anc as usize].label;
            let cur_label = data[node as usize].label;
            if data[anc_label as usize].semi < data[cur_label as usize].semi {
                data[node as usize].label = anc_label;
            }
            data[node as usize].ancestor = data[anc as usize].ancestor;
        }
        data[v as usize].label
    };

    for w in (2..=count).rev() {
        let node_idx = data[w as usize].node_index;
        let mut semi = data[w as usize].semi;
        if let Some(preds) = proc.predecessors_of(proc.block_id(u32::from(node_idx))) {
            for &pred in preds {
                let pidx = pred.index() as usize;
                if pidx >= n {
                    continue;
                }
                let v = node_to_dfs[pidx];
                if v == NO_DFS {
                    continue; // Predecessor not reachable from the root.
                }
                let u = eval(v, &mut data, &mut compress_stack);
                semi = semi.min(data[u as usize].semi);
            }
        }
        data[w as usize].semi = semi;
        data[w as usize].ancestor = data[w as usize].parent;
    }

    // Step 3: derive immediate dominators via nearest-common-ancestor walk
    // over the partially built dominator tree.
    if count >= 1 {
        data[1].idom = 1;
    }
    for w in 2..=count {
        let mut idom = data[w as usize].parent;
        let w_semi = data[w as usize].semi;
        while idom > w_semi {
            idom = data[idom as usize].idom;
        }
        data[w as usize].idom = idom;
    }

    for (idx, &dfs) in node_to_dfs.iter().enumerate() {
        if dfs > 1 {
            let idom_dfs = data[dfs as usize].idom;
            let idom_node = data[idom_dfs as usize].node_index;
            idom_parent[idx] = Some(proc.block_id(u32::from(idom_node)));
        }
    }
    idom_parent
}

/// Iterative Lengauer-Tarjan immediate dominator solver (TOPLAS 1979, simple
/// LINK/EVAL with iterative DFS and iterative path compression), adapted
/// from pinned `WTF::Dominators::LengauerTarjan`. Handles arbitrarily large
/// CFGs (> 20,000 blocks) without recursion.
fn compute_lengauer_tarjan(proc: &Procedure) -> Vec<Option<BlockId>> {
    const UNVISITED: usize = usize::MAX;

    let n = proc.block_len();
    let mut idom_parent = vec![None; n];
    if n == 0 || !proc.is_block_live(proc.block_id(0)) {
        return idom_parent;
    }

    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut semi: Vec<usize> = vec![UNVISITED; n];
    let mut ancestor: Vec<Option<usize>> = vec![None; n];
    let mut label: Vec<usize> = (0..n).collect();
    let mut bucket: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dom: Vec<Option<usize>> = vec![None; n];
    let mut block_by_pre: Vec<usize> = Vec::new();

    // Step 1: iterative DFS pre-numbering with explicit (block, succ_idx)
    // frames so DFS tree parents match true recursive DFS order.
    let mut seen = vec![false; n];
    seen[0] = true;
    let mut dfs_stack: Vec<(usize, usize)> = vec![(0, 0)];
    while let Some((block, succ_idx)) = dfs_stack.pop() {
        if succ_idx == 0 {
            semi[block] = block_by_pre.len();
            block_by_pre.push(block);
        }
        if let Some(succs) = proc.successors_of(proc.block_id(block as u32))
            && succ_idx < succs.len()
        {
            let next_idx = succ_idx + 1;
            if next_idx < succs.len() {
                dfs_stack.push((block, next_idx));
            }
            let succ = succs[succ_idx];
            let sidx = succ.index() as usize;
            if sidx < n && proc.is_block_live(succ) && !seen[sidx] {
                seen[sidx] = true;
                parent[sidx] = Some(block);
                dfs_stack.push((sidx, 0));
            }
        }
    }

    let mut compress_stack: Vec<usize> = Vec::new();
    let eval = |v: usize,
                ancestor: &mut [Option<usize>],
                label: &mut [usize],
                semi: &[usize],
                stack: &mut Vec<usize>|
     -> usize {
        let Some(anc) = ancestor[v] else {
            return v;
        };
        if ancestor[anc].is_some() {
            stack.clear();
            let mut cur = v;
            while let Some(a) = ancestor[cur] {
                stack.push(cur);
                cur = a;
            }
            stack.push(cur);
            // Only nodes whose ancestor also has an ancestor need compression.
            for i in (0..stack.len() - 2).rev() {
                let b = stack[i];
                let a = ancestor[b].expect("ancestor present during compression");
                if semi[label[a]] < semi[label[b]] {
                    label[b] = label[a];
                }
                ancestor[b] = ancestor[a];
            }
        }
        label[v]
    };

    // Steps 2 & 3: semidominators and implicit immediate dominators.
    for current_pre in (1..block_by_pre.len()).rev() {
        let block = block_by_pre[current_pre];
        if let Some(preds) = proc.predecessors_of(proc.block_id(block as u32)) {
            for &pred in preds {
                let pidx = pred.index() as usize;
                if pidx >= n || semi[pidx] == UNVISITED {
                    continue; // Unreachable predecessor.
                }
                let u = eval(pidx, &mut ancestor, &mut label, &semi, &mut compress_stack);
                semi[block] = semi[block].min(semi[u]);
            }
        }
        let bucket_owner = block_by_pre[semi[block]];
        bucket[bucket_owner].push(block);
        let p = parent[block].expect("non-root reachable block has DFS parent");
        ancestor[block] = Some(p);

        let parent_bucket = std::mem::take(&mut bucket[p]);
        for semi_dominee in parent_bucket {
            let possible_dom = eval(
                semi_dominee,
                &mut ancestor,
                &mut label,
                &semi,
                &mut compress_stack,
            );
            if semi[possible_dom] < semi[semi_dominee] {
                dom[semi_dominee] = Some(possible_dom);
            } else {
                dom[semi_dominee] = Some(p);
            }
        }
    }

    // Step 4: explicit immediate dominators.
    for &block in block_by_pre.iter().skip(1) {
        if let Some(d) = dom[block]
            && d != block_by_pre[semi[block]]
        {
            dom[block] = dom[d];
        }
    }

    for (idx, d) in dom.into_iter().enumerate() {
        idom_parent[idx] = d.map(|p| proc.block_id(p as u32));
    }
    idom_parent
}
