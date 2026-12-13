// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3EnsureLoopPreHeaders.cpp     (Copyright (C) 2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3HoistLoopInvariantValues.cpp (Copyright (C) 2017 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Safe Loop-Invariant Code Motion (`hoist_loop_invariant_values`) and loop
//! pre-header insertion (`ensure_loop_pre_headers`), iterative and bounded by
//! [`WorkBudget`].
//!
//! Soundness invariants enforced:
//! - Never hoists `must_execute()` operations (terminals, `Check*`, `Store`,
//!   `Fence`, `Upsilon`, `Set`, effectful `Patchpoint`, fenced `Load`) or
//!   barrier/local-state opcodes (`Phi`, `Opaque`, `Depend`, `Patchpoint`).
//!   Unfenced trapping `Load`s (`is_trapping_load`) may hoist only when every
//!   loop entry is guaranteed to execute their block before any exit or
//!   backedge, no unhoisted trap barrier precedes them along any intra-loop
//!   path from the header, and no aliasing write or `Fence` occurs in the loop.
//! - Never hoists a value out of a loop unless all of its children dominate
//!   the target loop's pre-header.
//! - Never hoists `control_dependent` or trapping operations (`Div`/`Mod`/
//!   `UDiv`/`UMod`/`Load`) unless the block post-dominates the loop header
//!   within the loop (preventing incorrect-path hoisting out of conditional
//!   branches or unentered `while` bodies) and no unhoisted trap barrier
//!   precedes it along any intra-loop path from the header.
//! - For guarded single-entry loops (`Branch(guard) -> (header, exit)`),
//!   lazily inserts a dedicated `Jump` pre-header block on the entry edge only
//!   when at least one value actually hoists into it, preventing execution on
//!   bypassed exit paths and avoiding empty-block ping-pong with `simplify_cfg`.
//! - Never hoists a `Mutable` `Load` if any write or `Fence` in the loop body
//!   (including nested inner loops) overlaps its read `HeapRange`;
//!   `Mutability::Immutable` loads may hoist across loop writes when control
//!   and trap-barrier conditions hold.

use std::collections::{HashMap, HashSet};

use super::dominators::Dominators;
use super::natural_loops::NaturalLoops;
use super::procedure::Procedure;
use super::value::{
    BlockId, BudgetTracker, HeapRange, Mutability, Opcode, Origin, Value, ValueError, ValueId,
    WorkBudget,
};

#[derive(Clone, Debug, Default)]
struct LoopEffectsSummary {
    writes: Vec<HeapRange>,
    writes_local_state: bool,
    writes_pinned: bool,
    exits_sideways: bool,
    has_fence: bool,
    outside_pred: Option<BlockId>,
    needs_split_pre_header: bool,
    split_pre_header: Option<BlockId>,
}

impl LoopEffectsSummary {
    fn add_write_range(&mut self, range: HeapRange) {
        if range.is_empty() {
            return;
        }
        if range == HeapRange::TOP {
            self.writes.clear();
            self.writes.push(HeapRange::TOP);
            return;
        }
        if self.writes.first() == Some(&HeapRange::TOP) {
            return;
        }
        if !self.writes.contains(&range) {
            self.writes.push(range);
        }
    }

    fn merge_from(&mut self, inner: &LoopEffectsSummary) {
        for &r in &inner.writes {
            self.add_write_range(r);
        }
        self.writes_local_state |= inner.writes_local_state;
        self.writes_pinned |= inner.writes_pinned;
        self.exits_sideways |= inner.exits_sideways;
        self.has_fence |= inner.has_fence;
    }

    fn writes_overlap(&self, reads: HeapRange) -> bool {
        if reads.is_empty() {
            return false;
        }
        self.writes.iter().any(|&w| w.overlaps(reads))
    }
}

/// Ensure every natural loop with more than one outside predecessor has a
/// single dedicated `Jump` pre-header block (`B3::ensureLoopPreHeaders`),
/// bounded by `budget`.
pub fn ensure_loop_pre_headers_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    proc.validate_cfg()?;
    let mut tracker = budget.tracker("ensure_loop_pre_headers");
    let loops: NaturalLoops = proc.natural_loops()?.clone();
    if loops.is_empty() {
        return Ok(false);
    }

    let mut changed = false;
    for loop_index in (0..loops.num_loops()).rev() {
        tracker.tick()?;
        let Some(nat_loop) = loops.get_loop(loop_index) else {
            continue;
        };
        let header = nat_loop.header();
        let preds = proc.predecessors_of(header).unwrap_or(&[]).to_vec();
        let mut outside_preds = Vec::new();
        for pred in preds {
            tracker.tick()?;
            if proc.is_block_live(pred) && !loops.belongs_to(pred, loop_index)? {
                outside_preds.push(pred);
            }
        }
        if outside_preds.len() <= 1 {
            continue;
        }

        let origin = proc
            .get_block_values(header)
            .and_then(|v| v.first())
            .map_or(Origin::NONE, |&vid| proc.value(vid).origin());
        let pre_header = proc.append_block();
        let jump = proc.add_jump(origin);
        proc.append_to_block(pre_header, jump)?;
        proc.set_jump(pre_header, header)?;

        for pred in outside_preds {
            tracker.tick()?;
            proc.replace_successor(pred, header, pre_header)?;
        }
        changed = true;
    }

    Ok(changed)
}

/// Ensure natural loop pre-headers with the default [`WorkBudget`].
pub fn ensure_loop_pre_headers(proc: &mut Procedure) -> Result<bool, ValueError> {
    ensure_loop_pre_headers_with_budget(proc, WorkBudget::DEFAULT)
}

fn is_hoistable_opcode(op: Opcode) -> bool {
    !matches!(
        op,
        Opcode::Nop
            | Opcode::Identity
            | Opcode::Opaque
            | Opcode::Depend
            | Opcode::Phi
            | Opcode::Upsilon
            | Opcode::Get
            | Opcode::Set
            | Opcode::Store
            | Opcode::Fence
            | Opcode::Patchpoint
            | Opcode::Check
            | Opcode::CheckAdd
            | Opcode::CheckSub
            | Opcode::CheckMul
            | Opcode::Jump
            | Opcode::Branch
            | Opcode::Switch
            | Opcode::EntrySwitch
            | Opcode::Return
            | Opcode::Oops
    )
}

/// Adapted from pinned `B3HoistLoopInvariantValues.cpp:isTrappingLoad`:
/// an unfenced trapping `Load` has `exits_sideways`, which normally marks it
/// `must_execute()`, yet its fault is its only escaping effect so it may still
/// hoist when guaranteed to execute first before any trap barrier or aliasing
/// write.
fn is_trapping_load(val: &Value) -> bool {
    val.opcode() == Opcode::Load && val.as_memory().is_some_and(|m| m.traps && !m.has_fence())
}

fn may_trap_int_div(val: &Value) -> bool {
    match val.opcode() {
        Opcode::Div | Opcode::Mod => val.ty().is_int() && !val.kind().is_chill(),
        Opcode::UDiv | Opcode::UMod => true,
        _ => false,
    }
}

fn is_licm_trap_barrier(val: &Value) -> bool {
    val.effects().is_trap_barrier() || may_trap_int_div(val)
}

/// Exact dominance query supporting lazily inserted critical-edge pre-headers
/// (`outside_pred -> split -> header`) without recomputing `Dominators`.
fn dominates_with_splits(
    dom: &Dominators,
    split_map: &HashMap<BlockId, (BlockId, BlockId)>,
    a: BlockId,
    b: BlockId,
) -> Result<bool, ValueError> {
    if a == b {
        return Ok(true);
    }
    let a_orig = split_map.get(&a).map_or(a, |&(_, header)| header);
    let b_orig = split_map
        .get(&b)
        .map_or(b, |&(outside_pred, _)| outside_pred);
    dom.dominates(a_orig, b_orig)
}

/// Iterative intra-loop post-dominance check: returns `true` iff every path
/// starting at `header` must pass through `block` before exiting `loop_index`,
/// exiting the procedure, or revisiting any block on the current path.
fn block_post_dominates_header_in_loop(
    proc: &Procedure,
    loops: &NaturalLoops,
    loop_index: usize,
    header: BlockId,
    block: BlockId,
    split_map: &HashMap<BlockId, (BlockId, BlockId)>,
    tracker: &mut BudgetTracker,
) -> Result<bool, ValueError> {
    if block == header {
        return Ok(true);
    }
    // A path may loop forever before the candidate, even when it has no
    // other way out. Only a revisit on the active path is a cycle. Reusing
    // a fully checked tail is safe, e.g. where the arms of a diamond join.
    #[derive(Clone, Copy)]
    enum Visit {
        New,
        Active,
        Done,
    }
    let mut states = vec![Visit::New; proc.block_len()];
    states[header.index() as usize] = Visit::Active;
    let mut stack = vec![(header, 0)];
    while let Some((cur, next)) = stack.last_mut() {
        tracker.tick()?;
        let succs = proc.successors_of(*cur).unwrap_or(&[]);
        if succs.is_empty() {
            return Ok(false);
        }
        let Some(&raw) = succs.get(*next) else {
            states[cur.index() as usize] = Visit::Done;
            stack.pop();
            continue;
        };
        *next += 1;
        let succ = split_map.get(&raw).map_or(raw, |&(_, split_hdr)| split_hdr);
        if succ == block {
            continue;
        }
        if !loops.belongs_to(succ, loop_index)? {
            return Ok(false);
        }
        let status = &mut states[succ.index() as usize];
        match status {
            Visit::Active => return Ok(false),
            Visit::Done => continue,
            Visit::New => {
                *status = Visit::Active;
                stack.push((succ, 0));
            }
        }
    }
    Ok(true)
}

/// Iterative ancestor scan adapted from pinned
/// `B3HoistLoopInvariantValues.cpp:isReachedWithoutTrapBarrier`: returns `true`
/// iff no intra-loop ancestor block on any path from `header` to `block`
/// contains a trap barrier.
#[allow(clippy::too_many_arguments)]
fn is_reached_without_trap_barrier(
    proc: &Procedure,
    loops: &NaturalLoops,
    loop_index: usize,
    header: BlockId,
    block: BlockId,
    block_barriers: &[bool],
    split_map: &HashMap<BlockId, (BlockId, BlockId)>,
    split_barriers: &HashSet<BlockId>,
    tracker: &mut BudgetTracker,
) -> Result<bool, ValueError> {
    if block == header {
        return Ok(true);
    }
    let mut seen = vec![false; proc.block_len()];
    let mut worklist = Vec::new();
    let enqueue_preds = |cur: BlockId,
                         seen: &mut [bool],
                         worklist: &mut Vec<BlockId>,
                         tracker: &mut BudgetTracker|
     -> Result<bool, ValueError> {
        for &raw_pred in proc.predecessors_of(cur).unwrap_or(&[]) {
            tracker.tick()?;
            if split_barriers.contains(&raw_pred) {
                return Ok(false);
            }
            let pred = split_map
                .get(&raw_pred)
                .map_or(raw_pred, |&(outside_pred, _)| outside_pred);
            if !proc.is_block_live(pred) || !loops.belongs_to(pred, loop_index)? {
                continue;
            }
            let pidx = pred.index() as usize;
            if pidx >= seen.len() || seen[pidx] {
                continue;
            }
            seen[pidx] = true;
            if block_barriers.get(pidx).copied().unwrap_or(false) {
                return Ok(false);
            }
            if pred != header {
                worklist.push(pred);
            }
        }
        Ok(true)
    };

    if !enqueue_preds(block, &mut seen, &mut worklist, tracker)? {
        return Ok(false);
    }
    while let Some(cur) = worklist.pop() {
        tracker.tick()?;
        if !enqueue_preds(cur, &mut seen, &mut worklist, tracker)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Hoist loop-invariant pure expressions and alias-safe loads to the outermost
/// valid loop pre-header (`B3::hoistLoopInvariantValues`), bounded by `budget`.
pub fn hoist_loop_invariant_values_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    proc.validate_cfg()?;
    let mut tracker = budget.tracker("hoist_loop_invariant_values");

    let pre_headers_added = ensure_loop_pre_headers_with_budget(proc, budget)?;
    let loops: NaturalLoops = proc.natural_loops()?.clone();
    if loops.is_empty() {
        return Ok(pre_headers_added);
    }
    let dom: Dominators = proc.dominators()?.clone();

    let num_loops = loops.num_loops();
    let mut loop_data: Vec<LoopEffectsSummary> = vec![LoopEffectsSummary::default(); num_loops];
    let mut block_barriers: Vec<bool> = vec![false; proc.block_len()];

    // Record the unique outside predecessor (if any; root-header loops have none).
    // When that sole outside predecessor has multiple successors (e.g. a guarded
    // loop `Branch(guard) -> (header, exit)`), mark it for lazy split-preheader
    // insertion so hoisted ops never run on the bypassed exit path.
    for (loop_index, data) in loop_data.iter_mut().enumerate() {
        tracker.tick()?;
        let header = loops.get_loop(loop_index).expect("valid loop").header();
        let mut outside_count = 0usize;
        let mut candidate = None;
        for &pred in proc.predecessors_of(header).unwrap_or(&[]) {
            if proc.is_block_live(pred)
                && dom.is_reachable(pred)?
                && !loops.belongs_to(pred, loop_index)?
            {
                outside_count += 1;
                candidate = Some(pred);
            }
        }
        if outside_count == 1
            && let Some(pred) = candidate
        {
            data.outside_pred = Some(pred);
            data.needs_split_pre_header = proc.successors_of(pred) != Some(&[header]);
        }
    }

    // Accumulate write and trap effects per innermost loop, and mark blocks
    // containing trap barriers.
    for block in proc.blocks() {
        let Some(innermost) = loops.innermost_loop_of(block)? else {
            continue;
        };
        let lidx = innermost.index();
        let bidx = block.index() as usize;
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            tracker.tick()?;
            let val = proc.value(vid);
            let eff = val.effects();
            let d = &mut loop_data[lidx];
            d.add_write_range(eff.writes);
            d.writes_local_state |= eff.writes_local_state;
            d.writes_pinned |= eff.writes_pinned;
            d.exits_sideways |= eff.exits_sideways;
            d.has_fence |= eff.fence;
            if is_licm_trap_barrier(val) {
                block_barriers[bidx] = true;
            }
        }
    }

    // Propagate inner-loop effects into all enclosing outer loops.
    for loop_index in 0..num_loops {
        tracker.tick()?;
        let inner_summary = loop_data[loop_index].clone();
        let mut cur = loops.outer_loop_of(loop_index);
        let mut steps = 0usize;
        while let Some(outer) = cur {
            tracker.tick()?;
            loop_data[outer.index()].merge_from(&inner_summary);
            steps += 1;
            if steps > num_loops {
                break;
            }
            cur = loops.outer_loop_of(outer.index());
        }
    }

    let mut changed = pre_headers_added;
    // Maps lazily inserted split pre-header -> (original outside_pred, header).
    let mut split_map: HashMap<BlockId, (BlockId, BlockId)> = HashMap::new();
    let mut split_barriers: HashSet<BlockId> = HashSet::new();

    // Pre-order walk ensures dominating definitions are hoisted before their
    // dependents, enabling cascading loop-invariant hoisting in a single sweep.
    let pre_order = proc.blocks_in_pre_order();
    for block in pre_order {
        let block_loop_indices: Vec<usize> = loops
            .loops_of(block)?
            .into_iter()
            .map(|l| l.index())
            .collect();
        if block_loop_indices.is_empty() {
            continue;
        }

        let mut trap_barrier_in_block = false;
        let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();

        for vid in values {
            tracker.tick()?;
            let val = proc.value(vid).clone();
            let effects = val.effects();
            let trapping_load = is_trapping_load(&val);
            let mut hoisted = false;

            if is_hoistable_opcode(val.opcode()) && (!effects.must_execute() || trapping_load) {
                // Try outermost enclosing loop first.
                for &loop_index in block_loop_indices.iter().rev() {
                    tracker.tick()?;
                    let Some(outside_pred) = loop_data[loop_index].outside_pred else {
                        continue;
                    };
                    let header = loops.get_loop(loop_index).expect("valid loop").header();
                    let dom_target = loop_data[loop_index]
                        .split_pre_header
                        .unwrap_or(outside_pred);

                    // All children must dominate the target pre-header.
                    let mut children_ok = true;
                    for &child in val.children() {
                        let Some(child_block) = proc.owner_of(child) else {
                            children_ok = false;
                            break;
                        };
                        if !dominates_with_splits(&dom, &split_map, child_block, dom_target)? {
                            children_ok = false;
                            break;
                        }
                    }
                    if !children_ok {
                        continue;
                    }

                    // Control-dependent ops (Div/Mod/UDiv/UMod/Load) and unfenced
                    // trapping loads may only hoist when `block` post-dominates
                    // `header` within the loop and no trap barrier precedes them
                    // along any intra-loop path from `header`.
                    if effects.control_dependent || trapping_load {
                        if !block_post_dominates_header_in_loop(
                            proc,
                            &loops,
                            loop_index,
                            header,
                            block,
                            &split_map,
                            &mut tracker,
                        )? {
                            continue;
                        }
                        if (loop_data[loop_index].exits_sideways
                            || trapping_load
                            || may_trap_int_div(&val))
                            && (trap_barrier_in_block
                                || !is_reached_without_trap_barrier(
                                    proc,
                                    &loops,
                                    loop_index,
                                    header,
                                    block,
                                    &block_barriers,
                                    &split_map,
                                    &split_barriers,
                                    &mut tracker,
                                )?)
                        {
                            continue;
                        }
                    }

                    if effects.reads_pinned && loop_data[loop_index].writes_pinned {
                        continue;
                    }
                    if effects.reads_local_state && loop_data[loop_index].writes_local_state {
                        continue;
                    }
                    if !effects.reads.is_empty()
                        && effects.reads_mutability != Mutability::Immutable
                        && (loop_data[loop_index].has_fence
                            || loop_data[loop_index].writes_overlap(effects.reads))
                    {
                        continue;
                    }

                    // Lazily create a dedicated Jump pre-header on the guarded
                    // entry edge only when a value actually hoists into it.
                    let target_pre_header = if loop_data[loop_index].needs_split_pre_header {
                        if let Some(split) = loop_data[loop_index].split_pre_header {
                            split
                        } else {
                            let origin = proc
                                .get_block_values(header)
                                .and_then(|v| v.first())
                                .map_or(Origin::NONE, |&first_vid| proc.value(first_vid).origin());
                            let split = proc.append_block();
                            let jump = proc.add_jump(origin);
                            proc.append_to_block(split, jump)?;
                            proc.set_jump(split, header)?;
                            proc.replace_successor(outside_pred, header, split)?;
                            loop_data[loop_index].split_pre_header = Some(split);
                            split_map.insert(split, (outside_pred, header));
                            split
                        }
                    } else {
                        outside_pred
                    };

                    proc.move_value_before_last_in_block(block, vid, target_pre_header)?;
                    if is_licm_trap_barrier(&val) {
                        if split_map.contains_key(&target_pre_header) {
                            split_barriers.insert(target_pre_header);
                        } else if let Some(slot) =
                            block_barriers.get_mut(target_pre_header.index() as usize)
                        {
                            *slot = true;
                        }
                    }
                    changed = true;
                    hoisted = true;
                    break;
                }
            }

            if !hoisted {
                trap_barrier_in_block |= is_licm_trap_barrier(&val);
            }
        }
    }

    Ok(changed)
}

/// Hoist loop-invariant values with the default [`WorkBudget`].
pub fn hoist_loop_invariant_values(proc: &mut Procedure) -> Result<bool, ValueError> {
    hoist_loop_invariant_values_with_budget(proc, WorkBudget::DEFAULT)
}
