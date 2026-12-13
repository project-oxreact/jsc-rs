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
//!   `Fence`, `Upsilon`, `Set`, effectful `Patchpoint`, trapping/fenced `Load`)
//!   or barrier/local-state opcodes (`Phi`, `Opaque`, `Depend`, `Patchpoint`).
//! - Never hoists a value out of a loop unless all of its children dominate
//!   the target loop's pre-header.
//! - Never hoists `control_dependent` operations (`Div`/`Mod`/`UDiv`/`UMod`/
//!   `Load`) unless the pre-header unconditionally jumps to the loop header,
//!   the value resides in the loop header itself, and no unhoisted trap barrier
//!   precedes it in the header.
//! - Never hoists a `Mutable` `Load` if any write or `Fence` in the loop body
//!   (including nested inner loops) overlaps its read `HeapRange`;
//!   `Mutability::Immutable` loads may hoist across loop writes when control
//!   and trap conditions hold.

use super::dominators::Dominators;
use super::natural_loops::NaturalLoops;
use super::procedure::Procedure;
use super::value::{
    BlockId, HeapRange, Mutability, Opcode, Origin, ValueError, ValueId, WorkBudget,
};

#[derive(Clone, Debug, Default)]
struct LoopEffectsSummary {
    writes: Vec<HeapRange>,
    writes_local_state: bool,
    writes_pinned: bool,
    exits_sideways: bool,
    has_fence: bool,
    pre_header: Option<BlockId>,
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

    // Record the unique outside pre-header (if any; root-header loops have none).
    for (loop_index, data) in loop_data.iter_mut().enumerate() {
        tracker.tick()?;
        let header = loops.get_loop(loop_index).expect("valid loop").header();
        let mut outside_count = 0usize;
        let mut candidate = None;
        for &pred in proc.predecessors_of(header).unwrap_or(&[]) {
            if proc.is_block_live(pred) && !loops.belongs_to(pred, loop_index)? {
                outside_count += 1;
                candidate = Some(pred);
            }
        }
        if outside_count == 1 {
            data.pre_header = candidate;
        }
    }

    // Accumulate write and trap effects per innermost loop.
    for block in proc.blocks() {
        let Some(innermost) = loops.innermost_loop_of(block)? else {
            continue;
        };
        let lidx = innermost.index();
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            tracker.tick()?;
            let eff = proc.value(vid).effects();
            let d = &mut loop_data[lidx];
            d.add_write_range(eff.writes);
            d.writes_local_state |= eff.writes_local_state;
            d.writes_pinned |= eff.writes_pinned;
            d.exits_sideways |= eff.exits_sideways;
            d.has_fence |= eff.fence;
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
            let mut hoisted = false;

            if is_hoistable_opcode(val.opcode()) && !effects.must_execute() {
                // Try outermost enclosing loop first.
                for &loop_index in block_loop_indices.iter().rev() {
                    tracker.tick()?;
                    let data = &loop_data[loop_index];
                    let Some(pre_header) = data.pre_header else {
                        continue;
                    };
                    let header = loops.get_loop(loop_index).expect("valid loop").header();

                    // All children must dominate the target pre-header.
                    let mut children_ok = true;
                    for &child in val.children() {
                        let Some(child_block) = proc.owner_of(child) else {
                            children_ok = false;
                            break;
                        };
                        if !dom.dominates(child_block, pre_header)? {
                            children_ok = false;
                            break;
                        }
                    }
                    if !children_ok {
                        continue;
                    }

                    // Control-dependent ops (Div/Mod/UDiv/UMod/Load) may only
                    // hoist when guaranteed to run on every loop entry without
                    // crossing any preceding trap barrier or conditional guard.
                    if effects.control_dependent {
                        let pre_header_jumps_directly_to_header =
                            proc.successors_of(pre_header) == Some(&[header]);
                        if !pre_header_jumps_directly_to_header
                            || block != header
                            || trap_barrier_in_block
                        {
                            continue;
                        }
                    }

                    if effects.reads_pinned && data.writes_pinned {
                        continue;
                    }
                    if effects.reads_local_state && data.writes_local_state {
                        continue;
                    }
                    if !effects.reads.is_empty()
                        && effects.reads_mutability != Mutability::Immutable
                        && (data.has_fence || data.writes_overlap(effects.reads))
                    {
                        continue;
                    }

                    proc.move_value_before_last_in_block(block, vid, pre_header)?;
                    changed = true;
                    hoisted = true;
                    break;
                }
            }

            if !hoisted {
                trap_barrier_in_block |= effects.is_trap_barrier();
            }
        }
    }

    Ok(changed)
}

/// Hoist loop-invariant values with the default [`WorkBudget`].
pub fn hoist_loop_invariant_values(proc: &mut Procedure) -> Result<bool, ValueError> {
    hoist_loop_invariant_values_with_budget(proc, WorkBudget::DEFAULT)
}
