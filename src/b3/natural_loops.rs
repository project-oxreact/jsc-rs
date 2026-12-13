// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3NaturalLoops.h    (Copyright (C) 2017-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ReduceStrength.cpp (Copyright (C) 2008-2023 Apple Inc.)
//   Source/WTF/wtf/NaturalLoops.h                (Copyright (C) 2013-2019 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! B3 natural loop discovery, nesting hierarchy, backedges, and explicit
//! irreducible CFG detection.
//!
//! Mirrors pinned `B3::NaturalLoops` (`WTF::NaturalLoops<B3::CFG>`) plus
//! B3's distinction between natural-loop backedges (`dominates(header, footer)`)
//! and irreducible retreating edges (`B3ReduceStrength.cpp`):
//! - Discovers every natural loop header and merges multiple backedges to the
//!   same header into a single [`NaturalLoop`].
//! - Collects each loop body via an iterative backward worklist from its
//!   footers to its header, skipping unreachable predecessors so stale dead
//!   code cannot corrupt live loop bodies or break laminar nesting.
//! - Derives the loop nesting forest (`outer_loop_index` / `inner_loop_indices`)
//!   and per-block innermost-loop map for O(loop depth) membership and depth
//!   queries.
//! - Scans the reachable CFG with an iterative DFS stack to report any
//!   non-dominating retreating edges (`irreducible_edges`), keeping
//!   irreducible control flow explicit rather than misclassifying it as a
//!   natural loop.

use super::dominators::Dominators;
use super::procedure::Procedure;
use super::value::{BlockId, HandleId, ProcedureId, ValueError};

/// A directed control-flow edge `from -> to` between two basic blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CfgEdge {
    pub from: BlockId,
    pub to: BlockId,
}

impl CfgEdge {
    pub const fn new(from: BlockId, to: BlockId) -> CfgEdge {
        CfgEdge { from, to }
    }
}

/// A single natural loop identified by its dominating header block, adapted
/// from pinned `WTF::NaturalLoop<B3::CFG>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaturalLoop {
    index: usize,
    header: BlockId,
    body: Vec<BlockId>,
    back_edges: Vec<BlockId>,
    outer_loop_index: Option<usize>,
    inner_loop_indices: Vec<usize>,
}

impl NaturalLoop {
    /// Index of this loop within [`NaturalLoops::loops`].
    pub fn index(&self) -> usize {
        self.index
    }

    /// The unique dominating header block of this natural loop.
    pub fn header(&self) -> BlockId {
        self.header
    }

    /// All blocks belonging to this natural loop (including [`Self::header`]),
    /// sorted in ascending [`BlockId`] order with no duplicates.
    pub fn body(&self) -> &[BlockId] {
        &self.body
    }

    /// All footer blocks `f` having a dominating backedge `f -> header`,
    /// sorted in ascending [`BlockId`] order with no duplicates.
    pub fn back_edges(&self) -> &[BlockId] {
        &self.back_edges
    }

    /// Number of blocks in the loop body (at least 1, since the header is
    /// always contained).
    pub fn size(&self) -> usize {
        self.body.len()
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
    }

    /// Membership check directly against this loop's sorted body.
    pub fn contains(&self, block: BlockId) -> bool {
        self.body.binary_search(&block).is_ok()
    }

    /// Index of the immediate enclosing outer loop, or `None` if outermost.
    pub fn outer_loop_index(&self) -> Option<usize> {
        self.outer_loop_index
    }

    /// Indices of all direct child loops immediately nested inside this loop.
    pub fn inner_loop_indices(&self) -> &[usize] {
        &self.inner_loop_indices
    }

    pub fn is_outermost(&self) -> bool {
        self.outer_loop_index.is_none()
    }

    pub fn is_innermost(&self) -> bool {
        self.inner_loop_indices.is_empty()
    }
}

/// Natural loop forest and irreducibility analysis for a validated B3
/// [`Procedure`], adapted from pinned `B3::NaturalLoops` / `WTF::NaturalLoops`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaturalLoops {
    proc_id: ProcedureId,
    cfg_epoch: u64,
    alive: Vec<bool>,
    loops: Vec<NaturalLoop>,
    /// Per block slot, the indices of its innermost and next-to-innermost
    /// containing loops (matching pinned `m_innerMostLoopIndices`).
    innermost_loop_indices: Vec<[Option<usize>; 2]>,
    /// Reachable DFS retreating edges `from -> to` where `to` does not
    /// dominate `from`. Empty iff the reachable CFG is reducible.
    irreducible_edges: Vec<CfgEdge>,
}

impl NaturalLoops {
    /// Discover all natural loops, their nesting hierarchy, and any
    /// irreducible retreating edges for `proc` using a fresh `dominators`.
    /// Rejects stale dominators and invalid CFGs without mutating state.
    pub fn compute(proc: &Procedure, dominators: &Dominators) -> Result<NaturalLoops, ValueError> {
        dominators.require_fresh(proc)?;
        proc.validate_cfg()?;

        let n = proc.block_len();
        let mut alive = vec![false; n];
        for b in proc.blocks() {
            alive[b.index() as usize] = true;
        }

        // Step 1: discover natural-loop headers and merge multiple backedges
        // targeting the same header into one loop (deterministic header order).
        let mut loops: Vec<NaturalLoop> = Vec::new();
        for header in proc.blocks() {
            if !dominators.is_reachable(header)? {
                continue;
            }
            let Some(preds) = proc.predecessors_of(header) else {
                continue;
            };
            let mut footers: Vec<BlockId> = Vec::new();
            for &footer in preds {
                if !proc.is_block_live(footer) || !dominators.is_reachable(footer)? {
                    continue;
                }
                if dominators.dominates(header, footer)? {
                    footers.push(footer);
                }
            }
            if footers.is_empty() {
                continue;
            }
            footers.sort();
            footers.dedup();
            let index = loops.len();
            loops.push(NaturalLoop {
                index,
                header,
                body: footers.clone(),
                back_edges: footers,
                outer_loop_index: None,
                inner_loop_indices: Vec::new(),
            });
        }

        // Step 2: iterative backward worklist from each loop's footers to its
        // header, skipping unreachable predecessors so dead blocks pointing
        // into live loops cannot contaminate loop bodies.
        let mut seen_stamp: Vec<u32> = vec![0; n];
        let mut worklist: Vec<BlockId> = Vec::new();
        for (loop_idx, nat_loop) in loops.iter_mut().enumerate() {
            let stamp = (loop_idx as u32).saturating_add(1);
            worklist.clear();
            for &footer in &nat_loop.body {
                seen_stamp[footer.index() as usize] = stamp;
                worklist.push(footer);
            }
            while let Some(block) = worklist.pop() {
                if block == nat_loop.header {
                    continue;
                }
                let Some(preds) = proc.predecessors_of(block) else {
                    continue;
                };
                for &pred in preds {
                    let pidx = pred.index() as usize;
                    if pidx >= n
                        || !alive[pidx]
                        || !dominators.is_reachable(pred)?
                        || seen_stamp[pidx] == stamp
                    {
                        continue;
                    }
                    seen_stamp[pidx] = stamp;
                    nat_loop.body.push(pred);
                    worklist.push(pred);
                }
            }
            nat_loop.body.sort();
            debug_assert!(nat_loop.contains(nat_loop.header));
        }

        // Step 3: reverse map from each block to its two smallest containing
        // natural loops, then derive loop nesting (pinned NaturalLoops.h).
        let mut innermost_loop_indices: Vec<[Option<usize>; 2]> = vec![[None, None]; n];
        for (loop_idx, nat_loop) in loops.iter().enumerate() {
            let loop_size = nat_loop.size();
            for &block in &nat_loop.body {
                let slots = &mut innermost_loop_indices[block.index() as usize];
                if slots[0].is_none_or(|cur| loop_size < loops[cur].size()) {
                    slots[1] = slots[0];
                    slots[0] = Some(loop_idx);
                } else if slots[1].is_none_or(|cur| loop_size < loops[cur].size()) {
                    slots[1] = Some(loop_idx);
                }
            }
        }

        let mut parent_links: Vec<(usize, usize)> = Vec::new();
        for (loop_idx, nat_loop) in loops.iter_mut().enumerate() {
            let header_slots = innermost_loop_indices[nat_loop.header.index() as usize];
            debug_assert_eq!(header_slots[0], Some(loop_idx));
            nat_loop.outer_loop_index = header_slots[1];
            if let Some(outer_idx) = header_slots[1] {
                parent_links.push((outer_idx, loop_idx));
            }
        }
        for (outer_idx, inner_idx) in parent_links {
            loops[outer_idx].inner_loop_indices.push(inner_idx);
        }
        for nat_loop in &mut loops {
            nat_loop.inner_loop_indices.sort();
        }

        // Step 4: iterative DFS retreating-edge scan to explicitly report
        // irreducible control flow (retreating edges whose target does not
        // dominate their source).
        let irreducible_edges = find_irreducible_retreating_edges(proc, dominators, &alive)?;

        Ok(NaturalLoops {
            proc_id: proc.id(),
            cfg_epoch: proc.cfg_epoch(),
            alive,
            loops,
            innermost_loop_indices,
            irreducible_edges,
        })
    }

    /// Owning procedure identity at the time these loops were computed.
    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    /// CFG epoch at which these natural loops were computed.
    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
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

    /// Number of discovered natural loops.
    pub fn num_loops(&self) -> usize {
        self.loops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.loops.is_empty()
    }

    /// All discovered natural loops, ordered by ascending header [`BlockId`].
    pub fn loops(&self) -> &[NaturalLoop] {
        &self.loops
    }

    /// Look up a natural loop by index.
    pub fn get_loop(&self, index: usize) -> Option<&NaturalLoop> {
        self.loops.get(index)
    }

    /// All natural-loop backedges (`footer -> header`) in deterministic order.
    pub fn back_edges(&self) -> Vec<CfgEdge> {
        let mut edges = Vec::new();
        for nat_loop in &self.loops {
            for &footer in &nat_loop.back_edges {
                edges.push(CfgEdge::new(footer, nat_loop.header));
            }
        }
        edges.sort();
        edges
    }

    /// Reachable DFS retreating edges `from -> to` where `to` does not
    /// dominate `from`. Empty iff the reachable CFG is reducible.
    pub fn irreducible_edges(&self) -> &[CfgEdge] {
        &self.irreducible_edges
    }

    /// Whether the reachable CFG is reducible (every retreating edge is a
    /// natural-loop backedge).
    pub fn is_reducible(&self) -> bool {
        self.irreducible_edges.is_empty()
    }

    /// Whether the reachable CFG contains any irreducible cycle.
    pub fn has_irreducible_control_flow(&self) -> bool {
        !self.irreducible_edges.is_empty()
    }

    /// If `block` is the header of a natural loop, return that loop;
    /// otherwise `Ok(None)`. Rejects out-of-range or removed handles.
    pub fn header_of(&self, block: BlockId) -> Result<Option<&NaturalLoop>, ValueError> {
        let Some(nat_loop) = self.innermost_loop_of(block)? else {
            return Ok(None);
        };
        if nat_loop.header == block {
            Ok(Some(nat_loop))
        } else {
            Ok(None)
        }
    }

    /// Innermost natural loop containing `block`, or `Ok(None)` if `block`
    /// is not inside any natural loop. Rejects out-of-range or removed handles.
    pub fn innermost_loop_of(&self, block: BlockId) -> Result<Option<&NaturalLoop>, ValueError> {
        let idx = self.check_live(block)?;
        Ok(self.innermost_loop_indices[idx][0].map(|i| &self.loops[i]))
    }

    /// Immediate enclosing outer loop of `loop_index`, or `None` if outermost
    /// or `loop_index` is out of bounds.
    pub fn outer_loop_of(&self, loop_index: usize) -> Option<&NaturalLoop> {
        let outer = self.loops.get(loop_index)?.outer_loop_index?;
        self.loops.get(outer)
    }

    /// O(loop depth) membership query matching pinned `NaturalLoops::belongsTo`.
    /// Rejects out-of-range or removed `block` handles; returns `Ok(false)`
    /// when `loop_index` does not refer to a loop.
    pub fn belongs_to(&self, block: BlockId, loop_index: usize) -> Result<bool, ValueError> {
        let _ = self.check_live(block)?;
        let Some(candidate) = self.loops.get(loop_index) else {
            return Ok(false);
        };
        if candidate.size() < 4 {
            return Ok(candidate.contains(block));
        }
        let mut cur = self.innermost_loop_of(block)?;
        let mut steps = 0usize;
        while let Some(nat_loop) = cur {
            if nat_loop.index == loop_index {
                return Ok(true);
            }
            steps += 1;
            if steps > self.loops.len() {
                break;
            }
            cur = nat_loop.outer_loop_index.and_then(|i| self.loops.get(i));
        }
        Ok(false)
    }

    /// Nesting depth of `block` (0 outside all natural loops). Rejects
    /// out-of-range or removed handles.
    pub fn loop_depth(&self, block: BlockId) -> Result<usize, ValueError> {
        let _ = self.check_live(block)?;
        let mut depth = 0usize;
        let mut cur = self.innermost_loop_of(block)?;
        while let Some(nat_loop) = cur {
            depth += 1;
            if depth > self.loops.len() {
                break;
            }
            cur = nat_loop.outer_loop_index.and_then(|i| self.loops.get(i));
        }
        Ok(depth)
    }

    /// All natural loops containing `block`, ordered from innermost to
    /// outermost (matching pinned `WTF::NaturalLoops::loopsOf`).
    pub fn loops_of(&self, block: BlockId) -> Result<Vec<&NaturalLoop>, ValueError> {
        let _ = self.check_live(block)?;
        let mut out = Vec::new();
        let mut cur = self.innermost_loop_of(block)?;
        while let Some(nat_loop) = cur {
            if out.len() >= self.loops.len() {
                break;
            }
            out.push(nat_loop);
            cur = nat_loop.outer_loop_index.and_then(|i| self.loops.get(i));
        }
        Ok(out)
    }

    /// Self-check mirroring pinned `WTF::NaturalLoops(..., selfCheck = true)`:
    /// verifies that `loops_of(block)` matches scanning every loop's
    /// `contains(block)`, verifies backedge dominance and laminar nesting
    /// invariants, and verifies every irreducible edge is a non-dominating
    /// edge inside a reachable cycle.
    pub fn self_check(&self, proc: &Procedure, dominators: &Dominators) -> Result<(), ValueError> {
        self.require_fresh(proc)?;
        dominators.require_fresh(proc)?;

        for nat_loop in &self.loops {
            if !nat_loop.contains(nat_loop.header) {
                return Err(ValueError::BadEdge {
                    block: nat_loop.header,
                    detail: "natural loop self-check: header missing from loop body",
                });
            }
            for &footer in &nat_loop.back_edges {
                let has_edge = proc
                    .successors_of(footer)
                    .is_some_and(|s| s.contains(&nat_loop.header));
                if !has_edge || !dominators.dominates(nat_loop.header, footer)? {
                    return Err(ValueError::BadEdge {
                        block: footer,
                        detail: "natural loop self-check: invalid backedge",
                    });
                }
            }
            for &member in &nat_loop.body {
                if !dominators.dominates(nat_loop.header, member)? {
                    return Err(ValueError::BadEdge {
                        block: member,
                        detail: "natural loop self-check: member not dominated by header",
                    });
                }
            }
            if let Some(outer_idx) = nat_loop.outer_loop_index {
                let outer = &self.loops[outer_idx];
                if nat_loop.size() >= outer.size()
                    || !nat_loop.body.iter().all(|&b| outer.contains(b))
                {
                    return Err(ValueError::BadEdge {
                        block: nat_loop.header,
                        detail: "natural loop self-check: nested loop not strictly contained in outer loop",
                    });
                }
            }
        }

        for block in proc.blocks() {
            let mut simple: Vec<usize> = self
                .loops
                .iter()
                .filter(|l| l.contains(block))
                .map(|l| l.index)
                .collect();
            let mut fancy: Vec<usize> = self.loops_of(block)?.iter().map(|l| l.index).collect();
            simple.sort();
            fancy.sort();
            if simple != fancy {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "natural loop self-check: loops_of does not match body membership",
                });
            }
        }

        for &edge in &self.irreducible_edges {
            let has_edge = proc
                .successors_of(edge.from)
                .is_some_and(|s| s.contains(&edge.to));
            if !has_edge
                || !dominators.is_reachable(edge.from)?
                || !dominators.is_reachable(edge.to)?
                || dominators.dominates(edge.to, edge.from)?
            {
                return Err(ValueError::BadEdge {
                    block: edge.from,
                    detail: "natural loop self-check: invalid irreducible retreating edge",
                });
            }
        }
        Ok(())
    }
}

/// Iterative DFS over the reachable CFG starting at block 0 to find all
/// retreating edges (`u -> v` where `v` is currently on the DFS stack) that
/// are not natural-loop backedges (`!dominates(v, u)`). By Hecht-Ullman /
/// Tarjan, this list is empty iff the reachable CFG is reducible.
fn find_irreducible_retreating_edges(
    proc: &Procedure,
    dominators: &Dominators,
    alive: &[bool],
) -> Result<Vec<CfgEdge>, ValueError> {
    let n = alive.len();
    if n == 0 || !alive[0] {
        return Ok(Vec::new());
    }

    let mut visited = vec![false; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    visited[0] = true;
    on_stack[0] = true;

    let mut irreducible = Vec::new();
    while let Some(top) = stack.last_mut() {
        let u = top.0;
        let next_i = top.1;
        let u_block = proc.block_id(u as u32);
        let succs = proc.successors_of(u_block).unwrap_or(&[]);
        if next_i < succs.len() {
            top.1 += 1;
            let v_block = succs[next_i];
            let v = v_block.index() as usize;
            if v >= n || !alive[v] {
                continue;
            }
            if !visited[v] {
                visited[v] = true;
                on_stack[v] = true;
                stack.push((v, 0));
            } else if on_stack[v] && !dominators.dominates(v_block, u_block)? {
                irreducible.push(CfgEdge::new(u_block, v_block));
            }
        } else {
            on_stack[u] = false;
            stack.pop();
        }
    }

    irreducible.sort();
    irreducible.dedup();
    Ok(irreducible)
}
