// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Effect-aware dead store elimination (`eliminate_dead_stores`), bounded by
//! [`WorkBudget`] with zero recursion.
//!
//! Eliminates two classes of provably dead non-trapping, non-fenced `Store`s:
//! 1. **Overwritten stores** (backward post-dominating dataflow across blocks):
//!    a `Store` to `(ptr, offset, ty, range)` is eliminated when every path
//!    from that point unconditionally overwrites the exact same `(ptr, offset, ty)`
//!    before any overlapping read, `Fence`, `Check*`/sideways exit, trapping
//!    integer division, or procedure termination (`Return`/`Oops`).
//! 2. **Redundant stores** (intra-block forward tracking):
//!    a `Store(val, ptr, offset, ty)` is eliminated when `(ptr, offset, ty)`
//!    already holds `val` from a prior `Load` or `Store` in the same block with
//!    no intervening overlapping write or `Fence`.

use std::collections::HashMap;

use super::procedure::Procedure;
use super::value::{
    BlockId, BudgetTracker, HeapRange, Opcode, Type, Value, ValueError, ValueId, WorkBudget,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StoreKey {
    ptr: ValueId,
    offset: i32,
    ty: Type,
}

fn may_trap_int_div(val: &Value) -> bool {
    match val.opcode() {
        Opcode::Div | Opcode::Mod => val.ty().is_int() && !val.kind().is_chill(),
        Opcode::UDiv | Opcode::UMod => true,
        _ => false,
    }
}

/// Compute the intersection of `must_overwrite_at_head[succ]` across all
/// successors of `block`. Returns empty if `block` has 0 successors (e.g.
/// `Return`/`Oops`) or any self-loop successor.
fn tail_overwrites_for_block(
    proc: &Procedure,
    block: BlockId,
    head_maps: &[HashMap<StoreKey, HeapRange>],
) -> HashMap<StoreKey, HeapRange> {
    let succs = proc.successors_of(block).unwrap_or(&[]);
    if succs.is_empty() || succs.contains(&block) {
        return HashMap::new();
    }
    let first = &head_maps[succs[0].index() as usize];
    if succs.len() == 1 || first.is_empty() {
        return first.clone();
    }
    let mut out = HashMap::new();
    for (&key, &range) in first {
        if succs[1..]
            .iter()
            .all(|&s| head_maps[s.index() as usize].contains_key(&key))
        {
            out.insert(key, range);
        }
    }
    out
}

/// Apply the backward dead-store transfer function across `block`.
/// When `dead_stores` is `Some`, records dead `Store` [`ValueId`]s.
fn scan_block_backward(
    proc: &Procedure,
    block: BlockId,
    mut live_overwrites: HashMap<StoreKey, HeapRange>,
    mut dead_stores: Option<&mut Vec<ValueId>>,
    budget: &mut BudgetTracker,
) -> Result<HashMap<StoreKey, HeapRange>, ValueError> {
    let values = proc.get_block_values(block).unwrap_or(&[]);
    for &vid in values.iter().rev() {
        budget.tick()?;
        let val = proc.value(vid);
        if val.is_terminal() {
            continue;
        }
        let eff = val.effects();
        if val.opcode() == Opcode::Store
            && let Some(meta) = val.as_memory()
        {
            let ptr = peel_identity(proc, val.child(1));
            let key = StoreKey {
                ptr,
                offset: meta.offset,
                ty: meta.access_type,
            };
            if !meta.has_fence()
                && !meta.traps
                && !meta.range.is_empty()
                && live_overwrites.contains_key(&key)
            {
                if let Some(dead) = dead_stores.as_deref_mut() {
                    dead.push(vid);
                }
                continue;
            }
            if eff.exits_sideways || eff.fence {
                live_overwrites.clear();
            } else if !eff.reads.is_empty() {
                live_overwrites.retain(|_, r| !eff.reads.overlaps(*r));
            }
            if !meta.traps && !meta.range.is_empty() {
                live_overwrites.insert(key, meta.range);
            }
            continue;
        }

        if eff.exits_sideways || eff.fence || may_trap_int_div(val) {
            live_overwrites.clear();
        } else if !eff.reads.is_empty() {
            live_overwrites.retain(|_, r| !eff.reads.overlaps(*r));
        }
    }
    Ok(live_overwrites)
}

/// Forward intra-block redundant-store scan: detects `Store(val, ptr, off, ty)`
/// when `(ptr, off, ty)` is already known to contain `val` with no intervening
/// aliasing write or `Fence`.
fn find_redundant_stores(
    proc: &Procedure,
    budget: &mut BudgetTracker,
) -> Result<Vec<ValueId>, ValueError> {
    let mut dead = Vec::new();
    for block in proc.blocks() {
        let mut known: HashMap<StoreKey, (ValueId, HeapRange)> = HashMap::new();
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            budget.tick()?;
            let val = proc.value(vid);
            let eff = val.effects();
            match val.opcode() {
                Opcode::Load => {
                    let Some(meta) = val.as_memory() else {
                        continue;
                    };
                    if meta.has_fence() {
                        known.clear();
                    }
                    if !meta.range.is_empty() {
                        let key = StoreKey {
                            ptr: peel_identity(proc, val.child(0)),
                            offset: meta.offset,
                            ty: meta.access_type,
                        };
                        known.insert(key, (vid, meta.range));
                    }
                }
                Opcode::Store => {
                    let Some(meta) = val.as_memory() else {
                        continue;
                    };
                    let stored = peel_identity(proc, val.child(0));
                    let ptr = peel_identity(proc, val.child(1));
                    let key = StoreKey {
                        ptr,
                        offset: meta.offset,
                        ty: meta.access_type,
                    };
                    if !meta.has_fence()
                        && !meta.traps
                        && !meta.range.is_empty()
                        && known.get(&key).is_some_and(|&(cur, _)| cur == stored)
                    {
                        dead.push(vid);
                        continue;
                    }
                    if meta.has_fence() {
                        known.clear();
                    } else if !meta.range.is_empty() {
                        known.retain(|_, (_, r)| !meta.range.overlaps(*r));
                    }
                    if !meta.has_fence() && !meta.range.is_empty() {
                        known.insert(key, (stored, meta.range));
                    }
                }
                _ => {
                    if eff.fence {
                        known.clear();
                    } else if !eff.writes.is_empty() {
                        known.retain(|_, (_, r)| !eff.writes.overlaps(*r));
                    }
                }
            }
        }
    }
    Ok(dead)
}

/// Effect-aware dead store elimination with an explicit [`WorkBudget`].
pub fn eliminate_dead_stores_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    const MAX_DSE_ROUNDS: usize = 16;
    proc.validate_cfg()?;
    if proc.block_len() == 0 || !proc.is_block_live(proc.block_id(0)) {
        return Ok(false);
    }

    let mut tracker = budget.tracker("eliminate_dead_stores");
    let post_order = proc.blocks_in_post_order();
    let mut head_maps: Vec<HashMap<StoreKey, HeapRange>> = vec![HashMap::new(); proc.block_len()];

    // Iterative backward fixed point over post-order blocks.
    for _ in 0..MAX_DSE_ROUNDS {
        tracker.tick()?;
        let mut round_changed = false;
        for &block in &post_order {
            tracker.tick()?;
            let tail = tail_overwrites_for_block(proc, block, &head_maps);
            let new_head = scan_block_backward(proc, block, tail, None, &mut tracker)?;
            let bidx = block.index() as usize;
            if head_maps[bidx] != new_head {
                head_maps[bidx] = new_head;
                round_changed = true;
            }
        }
        if !round_changed {
            break;
        }
    }

    // Collect overwritten dead stores using the converged fixed point.
    let mut dead_stores: Vec<ValueId> = Vec::new();
    for &block in &post_order {
        let tail = tail_overwrites_for_block(proc, block, &head_maps);
        let _ = scan_block_backward(proc, block, tail, Some(&mut dead_stores), &mut tracker)?;
    }

    // Collect intra-block redundant stores (store of already-loaded/stored value).
    dead_stores.extend(find_redundant_stores(proc, &mut tracker)?);

    if dead_stores.is_empty() {
        return Ok(false);
    }

    let mut is_dead = vec![false; proc.len()];
    for vid in dead_stores {
        let idx = vid.index() as usize;
        if !is_dead[idx] {
            is_dead[idx] = true;
            proc.replace_with_nop(vid)?;
        }
    }

    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        tracker.tick()?;
        proc.compact_block_values(block, |vid| {
            !is_dead.get(vid.index() as usize).copied().unwrap_or(false)
        })?;
    }

    Ok(true)
}

/// Effect-aware dead store elimination with the default [`WorkBudget`].
pub fn eliminate_dead_stores(proc: &mut Procedure) -> Result<bool, ValueError> {
    eliminate_dead_stores_with_budget(proc, WorkBudget::DEFAULT)
}
