// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3FixSSA.cpp             (Copyright (C) 2016-2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BreakCriticalEdges.cpp (Copyright (C) 2016-2018 Apple Inc.)
//   Source/JavaScriptCore/b3/B3SSACalculator.h        (Copyright (C) 2016-2026 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! B3 SSA repair (`fix_ssa`): lowers mutable `Variable` (`Get`/`Set`) operations
//! into verified `Phi`/`Upsilon` SSA form across branch joins, loops, and
//! irreducible CFGs, with zero recursion and explicit [`WorkBudget`] limits.

use super::procedure::Procedure;
use super::validate::validate_procedure;
use super::value::{
    BlockId, BudgetTracker, Opcode, Origin, Type, ValueError, ValueId, VariableId, WorkBudget,
};

fn peel_identity(proc: &Procedure, mut id: ValueId) -> ValueId {
    let limit = proc.len();
    for _ in 0..limit {
        let Some(val) = proc.get_value(id) else {
            break;
        };
        if val.opcode() != Opcode::Identity {
            break;
        }
        id = val.child(0);
    }
    id
}

fn add_bottom_constant(
    proc: &mut Procedure,
    origin: Origin,
    ty: Type,
) -> Result<ValueId, ValueError> {
    match ty {
        Type::Int32 => Ok(proc.add_const32(origin, 0)),
        Type::Int64 => Ok(proc.add_const64(origin, 0)),
        Type::Float => Ok(proc.add_const_float(origin, 0.0)),
        Type::Double => Ok(proc.add_const_double(origin, 0.0)),
        Type::Tuple(_) => proc.add_bottom_tuple(origin, ty),
        Type::Void => unreachable!("variables never have Void type"),
    }
}

/// Rewrite every child of every live value through `Identity` chains.
fn substitute_identities(
    proc: &mut Procedure,
    budget: &mut BudgetTracker,
) -> Result<(), ValueError> {
    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
        for vid in values {
            budget.tick()?;
            let children: Vec<ValueId> = proc.value(vid).children().to_vec();
            for (ci, child) in children.into_iter().enumerate() {
                let peeled = peel_identity(proc, child);
                if peeled != child {
                    proc.replace_child(vid, ci, peeled)?;
                }
            }
        }
    }
    Ok(())
}

/// Fast local path (`fixSSALocally` in `B3FixSSA.cpp:56-104`): forwards
/// single-block `Set -> Get` chains and deletes variables that are never live
/// across block boundaries. Returns `Ok(true)` if no globally live variables
/// remain.
fn fix_ssa_locally(
    proc: &mut Procedure,
    values_to_delete: &mut [bool],
    budget: &mut BudgetTracker,
) -> Result<bool, ValueError> {
    let num_vars = proc.variable_len();
    let mut globally_live = vec![false; num_vars];
    let mut sets: Vec<(ValueId, VariableId)> = Vec::new();
    let mut local_def: Vec<Option<ValueId>> = vec![None; num_vars];

    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        local_def.fill(None);
        let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
        for vid in values {
            budget.tick()?;
            let val = proc.value(vid);
            match val.opcode() {
                Opcode::Get => {
                    let Some(var) = val.as_variable() else {
                        continue;
                    };
                    let vidx = var.index() as usize;
                    if let Some(def) = local_def[vidx] {
                        proc.replace_with_identity(vid, def)?;
                        values_to_delete[vid.index() as usize] = true;
                    } else {
                        globally_live[vidx] = true;
                    }
                }
                Opcode::Set => {
                    let Some(var) = val.as_variable() else {
                        continue;
                    };
                    let rhs = peel_identity(proc, val.child(0));
                    local_def[var.index() as usize] = Some(rhs);
                    sets.push((vid, var));
                }
                _ => {}
            }
        }
    }

    for (set_id, var) in sets {
        budget.tick()?;
        if !globally_live[var.index() as usize] {
            proc.replace_with_nop(set_id)?;
            values_to_delete[set_id.index() as usize] = true;
        }
    }

    let any_global = globally_live.iter().any(|&g| g);
    if !any_global {
        proc.delete_all_variables();
        return Ok(true);
    }

    let vars: Vec<VariableId> = proc.variables().collect();
    for var in vars {
        if !globally_live[var.index() as usize] {
            proc.delete_variable(var)?;
        }
    }
    Ok(false)
}

type BlockVarLiveness = (Vec<Vec<u64>>, Vec<Vec<u64>>);

/// Iterative backwards variable liveness analysis over reachable blocks in
/// post-order, bounded by `budget`. Returns `(live_at_head, live_at_tail)`
/// bitsets indexed by `[block_slot][word]`.
fn compute_variable_liveness(
    proc: &Procedure,
    num_vars: usize,
    budget: &mut BudgetTracker,
) -> Result<BlockVarLiveness, ValueError> {
    let n_blocks = proc.block_len();
    let words = num_vars.div_ceil(64).max(1);
    let mut live_at_head: Vec<Vec<u64>> = vec![vec![0u64; words]; n_blocks];
    let mut live_at_tail: Vec<Vec<u64>> = vec![vec![0u64; words]; n_blocks];

    let post_order = proc.blocks_in_post_order();
    let mut dirty = vec![false; n_blocks];
    for &b in &post_order {
        dirty[b.index() as usize] = true;
    }

    let mut cur = vec![0u64; words];
    loop {
        let mut changed = false;
        for &block in &post_order {
            let bidx = block.index() as usize;
            if !dirty[bidx] {
                continue;
            }
            dirty[bidx] = false;
            budget.tick()?;

            // live_at_tail = union of live_at_head[succ]
            cur.fill(0);
            for &succ in proc.successors_of(block).unwrap_or(&[]) {
                let sidx = succ.index() as usize;
                for (dst, &src) in cur.iter_mut().zip(&live_at_head[sidx]) {
                    *dst |= src;
                }
            }
            live_at_tail[bidx].clone_from(&cur);

            // Walk backward through block values: Set kills, Get generates.
            let vals = proc.get_block_values(block).unwrap_or(&[]);
            for &vid in vals.iter().rev() {
                budget.tick()?;
                let val = proc.value(vid);
                match val.opcode() {
                    Opcode::Set => {
                        if let Some(var) = val.as_variable() {
                            let vi = var.index() as usize;
                            cur[vi / 64] &= !(1u64 << (vi % 64));
                        }
                    }
                    Opcode::Get => {
                        if let Some(var) = val.as_variable() {
                            let vi = var.index() as usize;
                            cur[vi / 64] |= 1u64 << (vi % 64);
                        }
                    }
                    _ => {}
                }
            }

            if live_at_head[bidx] != cur {
                live_at_head[bidx].clone_from(&cur);
                changed = true;
                for &pred in proc.predecessors_of(block).unwrap_or(&[]) {
                    if proc.is_block_live(pred) {
                        dirty[pred.index() as usize] = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    Ok((live_at_head, live_at_tail))
}

fn bit_is_set(words: &[u64], bit: usize) -> bool {
    (words[bit / 64] & (1u64 << (bit % 64))) != 0
}

/// Repair mutable `Variable` (`Get`/`Set`) accesses in `proc` into verified
/// `Phi`/`Upsilon` SSA form across straight-line code, diamonds, loops, and
/// irreducible CFGs, adapted from pinned `B3::fixSSA`.
///
/// Enforces `budget` across all iterative loops and validates the resulting
/// procedure. Returns `Ok(true)` if any variable repair was performed.
pub fn fix_ssa(proc: &mut Procedure, budget: WorkBudget) -> Result<bool, ValueError> {
    if proc.live_variable_count() == 0 {
        return Ok(false);
    }
    validate_procedure(proc)?;

    let mut tracker = budget.tracker("fix_ssa");
    let _ = proc.reset_reachability();

    let mut values_to_delete = vec![false; proc.len()];
    if fix_ssa_locally(proc, &mut values_to_delete, &mut tracker)? {
        substitute_identities(proc, &mut tracker)?;
        let blocks: Vec<BlockId> = proc.blocks().collect();
        for block in blocks {
            proc.compact_block_values(block, |vid| {
                !values_to_delete
                    .get(vid.index() as usize)
                    .copied()
                    .unwrap_or(false)
            })?;
        }
        validate_procedure(proc)?;
        return Ok(true);
    }

    // Break critical edges so Upsilon insertion at predecessor tails never
    // conflicts across sibling successors (B3FixSSA.cpp:372).
    let _ = proc.break_critical_edges()?;

    let num_vars = proc.variable_len();
    let (live_at_head, live_at_tail) = compute_variable_liveness(proc, num_vars, &mut tracker)?;

    // Kill dead Sets whose variable is not live immediately after the Set.
    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        let bidx = block.index() as usize;
        let mut live = live_at_tail[bidx].clone();
        let vals: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
        for vid in vals.into_iter().rev() {
            tracker.tick()?;
            let val = proc.value(vid);
            match val.opcode() {
                Opcode::Set => {
                    if let Some(var) = val.as_variable() {
                        let vi = var.index() as usize;
                        if !bit_is_set(&live, vi) {
                            proc.replace_with_nop(vid)?;
                            if vid.index() as usize >= values_to_delete.len() {
                                values_to_delete.resize(vid.index() as usize + 1, false);
                            }
                            values_to_delete[vid.index() as usize] = true;
                        }
                        live[vi / 64] &= !(1u64 << (vi % 64));
                    }
                }
                Opcode::Get => {
                    if let Some(var) = val.as_variable() {
                        let vi = var.index() as usize;
                        live[vi / 64] |= 1u64 << (vi % 64);
                    }
                }
                _ => {}
            }
        }
    }

    // Collect defining blocks per live variable and place pruned Phis at IDF.
    let dom = proc.dominators()?.clone();
    let mut def_blocks: Vec<Vec<BlockId>> = vec![Vec::new(); num_vars];
    for block in proc.blocks() {
        if !dom.is_reachable(block)? {
            continue;
        }
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            tracker.tick()?;
            let val = proc.value(vid);
            if val.opcode() == Opcode::Set
                && let Some(var) = val.as_variable()
            {
                let list = &mut def_blocks[var.index() as usize];
                if list.last() != Some(&block) {
                    list.push(block);
                }
            }
        }
    }

    // Per block slot, list of `(VariableId, Phi ValueId)` to place at block head.
    let mut phis_for_block: Vec<Vec<(VariableId, ValueId)>> = vec![Vec::new(); proc.block_len()];
    let live_vars: Vec<VariableId> = proc.variables().collect();
    for var in live_vars {
        let Some(var_ty) = proc.variable_type(var) else {
            continue;
        };
        let defs = &def_blocks[var.index() as usize];
        if defs.is_empty() {
            continue;
        }
        let idf = dom.iterated_dominance_frontier_of(proc, defs)?;
        for join in idf {
            tracker.tick()?;
            if bit_is_set(&live_at_head[join.index() as usize], var.index() as usize) {
                let origin = proc
                    .get_block_values(join)
                    .and_then(|v| v.first())
                    .map_or(Origin::NONE, |&vid| proc.value(vid).origin());
                let phi = proc.add_phi(origin, var_ty)?;
                phis_for_block[join.index() as usize].push((var, phi));
            }
        }
    }

    // Iterative dominator-tree pre-order walk with undo log (B3FixSSA.cpp:169-259).
    let mut reaching_defs: Vec<Option<ValueId>> = vec![None; num_vars];
    let mut undo_log: Vec<(usize, Option<ValueId>)> = Vec::new();
    let mut undo_marks: Vec<usize> = Vec::new();

    #[derive(Clone, Copy)]
    enum DomStep {
        Enter(BlockId),
        Exit,
    }

    let mut stack = Vec::new();
    if proc.block_len() > 0 && proc.is_block_live(proc.block_id(0)) {
        stack.push(DomStep::Enter(proc.block_id(0)));
    }

    while let Some(step) = stack.pop() {
        tracker.tick()?;
        match step {
            DomStep::Exit => {
                if let Some(mark) = undo_marks.pop() {
                    while undo_log.len() > mark {
                        let (vi, prev) = undo_log.pop().expect("undo entry");
                        reaching_defs[vi] = prev;
                    }
                }
            }
            DomStep::Enter(block) => {
                undo_marks.push(undo_log.len());

                let original_values: Vec<ValueId> =
                    proc.get_block_values(block).unwrap_or(&[]).to_vec();

                // Insert Phis at block head (preserving deterministic order).
                let block_phis = phis_for_block[block.index() as usize].clone();
                for &(_var, phi) in block_phis.iter().rev() {
                    proc.prepend_to_block(block, phi)?;
                }
                for &(var, phi) in &block_phis {
                    let vi = var.index() as usize;
                    undo_log.push((vi, reaching_defs[vi]));
                    reaching_defs[vi] = Some(phi);
                }

                // Walk original block values: substitute identities, lower Get/Set.
                for vid in original_values {
                    tracker.tick()?;
                    let children: Vec<ValueId> = proc.value(vid).children().to_vec();
                    for (ci, child) in children.into_iter().enumerate() {
                        let peeled = peel_identity(proc, child);
                        if peeled != child {
                            proc.replace_child(vid, ci, peeled)?;
                        }
                    }

                    let op = proc.value(vid).opcode();
                    let origin = proc.value(vid).origin();
                    match op {
                        Opcode::Get => {
                            let Some(var) = proc.value(vid).as_variable() else {
                                continue;
                            };
                            let vi = var.index() as usize;
                            let def = if let Some(existing) = reaching_defs[vi] {
                                existing
                            } else {
                                let ty = proc.value(vid).ty();
                                let bottom = add_bottom_constant(proc, origin, ty)?;
                                proc.insert_before_value_in_block(block, vid, bottom)?;
                                undo_log.push((vi, reaching_defs[vi]));
                                reaching_defs[vi] = Some(bottom);
                                bottom
                            };
                            proc.replace_with_identity(vid, def)?;
                            if vid.index() as usize >= values_to_delete.len() {
                                values_to_delete.resize(vid.index() as usize + 1, false);
                            }
                            values_to_delete[vid.index() as usize] = true;
                        }
                        Opcode::Set => {
                            let Some(var) = proc.value(vid).as_variable() else {
                                continue;
                            };
                            let rhs = peel_identity(proc, proc.value(vid).child(0));
                            let vi = var.index() as usize;
                            undo_log.push((vi, reaching_defs[vi]));
                            reaching_defs[vi] = Some(rhs);
                            proc.replace_with_nop(vid)?;
                            if vid.index() as usize >= values_to_delete.len() {
                                values_to_delete.resize(vid.index() as usize + 1, false);
                            }
                            values_to_delete[vid.index() as usize] = true;
                        }
                        _ => {}
                    }
                }

                // Emit Upsilons right before block's terminal for every Phi in
                // every unique successor block.
                let term_origin = proc
                    .get_block_values(block)
                    .and_then(|v| v.last())
                    .map_or(Origin::NONE, |&vid| proc.value(vid).origin());
                let mut succs = proc.successors_of(block).unwrap_or(&[]).to_vec();
                succs.sort();
                succs.dedup();
                for succ in succs {
                    let succ_phis = phis_for_block[succ.index() as usize].clone();
                    for (var, phi) in succ_phis {
                        tracker.tick()?;
                        let vi = var.index() as usize;
                        let mapped = if let Some(existing) = reaching_defs[vi] {
                            peel_identity(proc, existing)
                        } else {
                            let ty = proc.value(phi).ty();
                            let bottom = add_bottom_constant(proc, term_origin, ty)?;
                            proc.insert_before_last_in_block(block, bottom)?;
                            undo_log.push((vi, reaching_defs[vi]));
                            reaching_defs[vi] = Some(bottom);
                            bottom
                        };
                        let up = proc.add_upsilon(term_origin, mapped, Some(phi))?;
                        proc.insert_before_last_in_block(block, up)?;
                    }
                }

                stack.push(DomStep::Exit);
                for &kid in dom.idom_children(block)?.iter().rev() {
                    stack.push(DomStep::Enter(kid));
                }
            }
        }
    }

    // Final substitution & compaction of removed Gets/Sets.
    substitute_identities(proc, &mut tracker)?;
    let all_blocks: Vec<BlockId> = proc.blocks().collect();
    for block in all_blocks {
        proc.compact_block_values(block, |vid| {
            !values_to_delete
                .get(vid.index() as usize)
                .copied()
                .unwrap_or(false)
        })?;
    }

    proc.delete_all_variables();
    proc.invalidate_cfg();
    validate_procedure(proc)?;
    Ok(true)
}
