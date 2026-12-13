// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Effect-aware dead and redundant store elimination (`eliminate_dead_stores`),
//! iterative and bounded by [`WorkBudget`] with zero recursion.
//!
//! Eliminates two classes of provably dead non-trapping, non-fenced `Store`s:
//! 1. **Overwritten stores** (backward post-dominating dataflow across blocks):
//!    a `Store` to canonical `(base, offset, size, range)` is eliminated when
//!    every path from that point unconditionally overwrites the entire byte
//!    interval `[offset, offset + size)` (exact, wider 8-byte covering 4-byte
//!    low/high halves, or two adjacent 4-byte halves covering an 8-byte store)
//!    before any overlapping read, `Fence` or fenced access, `Check*`/sideways
//!    exit, trapping integer division, or procedure termination (`Return`/`Oops`).
//! 2. **Redundant stores** (dominator-based forward tracking with join-clobber
//!    invalidation): a `Store(val, ptr, offset, ty)` is eliminated when
//!    canonical `(base, offset, size)` already holds the exact same SSA value
//!    or identical constant bit pattern from a dominating `Load` or `Store`
//!    with no intervening overlapping write, call, or `Fence`.

use std::collections::HashMap;

use super::cse::{byte_intervals_overlap, canonical_addr, peel_identity, scalar_byte_size};
use super::dominators::Dominators;
use super::procedure::Procedure;
use super::value::{
    BlockId, BudgetTracker, HeapRange, Opcode, Payload, Type, Value, ValueError, ValueId,
    WorkBudget,
};

const MAX_DSE_SLOTS_PER_BASE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OverwriteSlot {
    offset: i32,
    size: u32,
    range: HeapRange,
}

type OverwriteMap = HashMap<ValueId, Vec<OverwriteSlot>>;

fn union_heap_range(a: HeapRange, b: HeapRange) -> HeapRange {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    HeapRange::new(a.begin.min(b.begin), a.end.max(b.end))
}

fn slot_covers(outer_off: i32, outer_size: u32, inner_off: i32, inner_size: u32) -> bool {
    let os = i64::from(outer_off);
    let oe = os + i64::from(outer_size);
    let is = i64::from(inner_off);
    let ie = is + i64::from(inner_size);
    os <= is && ie <= oe
}

/// Returns `true` if `slots` on the same canonical base unconditionally cover
/// the entire byte interval `[offset, offset + size)`.
fn slots_cover_interval(slots: &[OverwriteSlot], offset: i32, size: u32) -> bool {
    if size == 0 {
        return false;
    }
    if slots
        .iter()
        .any(|s| slot_covers(s.offset, s.size, offset, size))
    {
        return true;
    }
    // An 8-byte store is also fully overwritten if both its low 4 bytes and
    // high 4 bytes are unconditionally overwritten.
    if size == 8
        && let Some(hi_off) = offset.checked_add(4)
    {
        let lo_ok = slots
            .iter()
            .any(|s| slot_covers(s.offset, s.size, offset, 4));
        let hi_ok = slots
            .iter()
            .any(|s| slot_covers(s.offset, s.size, hi_off, 4));
        return lo_ok && hi_ok;
    }
    false
}

/// Returns the conservative covering `HeapRange` if `slots` cover `[offset, offset + size)`.
fn covering_range_in_slots(slots: &[OverwriteSlot], offset: i32, size: u32) -> Option<HeapRange> {
    if let Some(s) = slots
        .iter()
        .find(|s| slot_covers(s.offset, s.size, offset, size))
    {
        return Some(s.range);
    }
    if size == 8
        && let Some(hi_off) = offset.checked_add(4)
    {
        let lo = slots
            .iter()
            .find(|s| slot_covers(s.offset, s.size, offset, 4))?;
        let hi = slots
            .iter()
            .find(|s| slot_covers(s.offset, s.size, hi_off, 4))?;
        return Some(union_heap_range(lo.range, hi.range));
    }
    None
}

fn insert_overwrite_slot(map: &mut OverwriteMap, base: ValueId, slot: OverwriteSlot) {
    let list = map.entry(base).or_default();
    if let Some(existing) = list
        .iter_mut()
        .find(|s| s.offset == slot.offset && s.size == slot.size)
    {
        existing.range = union_heap_range(existing.range, slot.range);
        return;
    }
    if list.len() >= MAX_DSE_SLOTS_PER_BASE {
        list.remove(0);
    }
    list.push(slot);
}

fn may_trap_int_div(val: &Value) -> bool {
    match val.opcode() {
        Opcode::Div | Opcode::Mod => val.ty().is_int() && !val.kind().is_chill(),
        Opcode::UDiv | Opcode::UMod => true,
        _ => false,
    }
}

/// Compute the intersection of `head_maps[succ]` across all successors of
/// `block`. Returns empty if `block` has 0 successors (`Return`/`Oops`) or
/// any self-loop successor.
fn tail_overwrites_for_block(
    proc: &Procedure,
    block: BlockId,
    head_maps: &[OverwriteMap],
) -> OverwriteMap {
    let succs = proc.successors_of(block).unwrap_or(&[]);
    if succs.is_empty() || succs.contains(&block) {
        return HashMap::new();
    }
    let first = &head_maps[succs[0].index() as usize];
    if succs.len() == 1 || first.is_empty() {
        return first.clone();
    }
    let mut out: OverwriteMap = HashMap::new();
    for (&base, slots) in first {
        for &slot in slots {
            let mut combined = slot.range;
            let mut covered_all = true;
            for &succ in &succs[1..] {
                let Some(other_slots) = head_maps[succ.index() as usize].get(&base) else {
                    covered_all = false;
                    break;
                };
                if let Some(r) = covering_range_in_slots(other_slots, slot.offset, slot.size) {
                    combined = union_heap_range(combined, r);
                } else {
                    covered_all = false;
                    break;
                }
            }
            if covered_all {
                insert_overwrite_slot(
                    &mut out,
                    base,
                    OverwriteSlot {
                        offset: slot.offset,
                        size: slot.size,
                        range: combined,
                    },
                );
            }
        }
    }
    out
}

fn invalidate_overwrites_by_read(
    live_overwrites: &mut OverwriteMap,
    read_range: HeapRange,
    exact_load: Option<(ValueId, i32, u32)>,
) {
    live_overwrites.retain(|&base, slots| {
        slots.retain(|slot| {
            let range_hit = !read_range.is_empty() && read_range.overlaps(slot.range);
            let byte_hit = exact_load.is_some_and(|(lb, lo, ls)| {
                lb == base && byte_intervals_overlap(lo, ls, slot.offset, slot.size)
            });
            !range_hit && !byte_hit
        });
        !slots.is_empty()
    });
}

/// Apply the backward dead-store transfer function across `block`.
/// When `dead_stores` is `Some`, records dead `Store` [`ValueId`]s.
fn scan_block_backward(
    proc: &Procedure,
    block: BlockId,
    mut live_overwrites: OverwriteMap,
    mut dead_stores: Option<&mut Vec<ValueId>>,
    budget: &mut BudgetTracker,
) -> Result<OverwriteMap, ValueError> {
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
            let addr = canonical_addr(proc, val.child(1), meta.offset);
            let size = scalar_byte_size(meta.access_type);
            if !meta.has_fence()
                && !meta.traps
                && !meta.range.is_empty()
                && live_overwrites
                    .get(&addr.base)
                    .is_some_and(|slots| slots_cover_interval(slots, addr.offset, size))
            {
                if let Some(dead) = dead_stores.as_deref_mut() {
                    dead.push(vid);
                }
                continue;
            }
            if eff.exits_sideways || eff.fence {
                live_overwrites.clear();
            } else if !eff.reads.is_empty() {
                invalidate_overwrites_by_read(&mut live_overwrites, eff.reads, None);
            }
            // Never record a fenced or trapping store as a killing overwrite for
            // earlier stores, because an earlier store could be observed at the
            // fence or trap boundary.
            if !meta.traps && !meta.has_fence() && !meta.range.is_empty() && size > 0 {
                insert_overwrite_slot(
                    &mut live_overwrites,
                    addr.base,
                    OverwriteSlot {
                        offset: addr.offset,
                        size,
                        range: meta.range,
                    },
                );
            }
            continue;
        }

        if eff.exits_sideways || eff.fence || may_trap_int_div(val) {
            live_overwrites.clear();
        } else if val.opcode() == Opcode::Load
            && let Some(meta) = val.as_memory()
        {
            let addr = canonical_addr(proc, val.child(0), meta.offset);
            let size = scalar_byte_size(meta.access_type);
            invalidate_overwrites_by_read(
                &mut live_overwrites,
                eff.reads,
                Some((addr.base, addr.offset, size)),
            );
        } else if !eff.reads.is_empty() {
            invalidate_overwrites_by_read(&mut live_overwrites, eff.reads, None);
        }
    }
    Ok(live_overwrites)
}

#[derive(Clone, Copy, Debug)]
struct KnownMemVal {
    offset: i32,
    size: u32,
    ty: Type,
    value: ValueId,
    range: HeapRange,
}

#[derive(Clone, Debug, Default)]
struct BlockWriteSet {
    writes: Vec<HeapRange>,
    has_fence: bool,
}

impl BlockWriteSet {
    fn add_range(&mut self, range: HeapRange) {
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
}

fn summarize_writes(
    proc: &Procedure,
    budget: &mut BudgetTracker,
) -> Result<Vec<BlockWriteSet>, ValueError> {
    let mut out = vec![BlockWriteSet::default(); proc.block_len()];
    for block in proc.blocks() {
        let s = &mut out[block.index() as usize];
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            budget.tick()?;
            let eff = proc.value(vid).effects();
            if eff.fence {
                s.has_fence = true;
            }
            if !eff.writes.is_empty() {
                s.add_range(eff.writes);
            }
        }
    }
    Ok(out)
}

fn collect_join_writes(
    proc: &Procedure,
    idom: BlockId,
    join: BlockId,
    block_writes: &[BlockWriteSet],
    budget: &mut BudgetTracker,
) -> Result<(Vec<HeapRange>, bool), ValueError> {
    let mut visited = vec![false; proc.block_len()];
    visited[idom.index() as usize] = true;
    let mut stack = Vec::new();
    for &pred in proc.predecessors_of(join).unwrap_or(&[]) {
        let pidx = pred.index() as usize;
        if proc.is_block_live(pred) && !visited[pidx] {
            visited[pidx] = true;
            stack.push(pred);
        }
    }
    let mut writes: Vec<HeapRange> = Vec::new();
    let mut has_fence = false;
    while let Some(b) = stack.pop() {
        budget.tick()?;
        let s = &block_writes[b.index() as usize];
        has_fence |= s.has_fence;
        for &r in &s.writes {
            if r == HeapRange::TOP {
                writes.clear();
                writes.push(HeapRange::TOP);
            } else if writes.first() != Some(&HeapRange::TOP) && !writes.contains(&r) {
                writes.push(r);
            }
        }
        for &pred in proc.predecessors_of(b).unwrap_or(&[]) {
            let pidx = pred.index() as usize;
            if proc.is_block_live(pred) && !visited[pidx] {
                visited[pidx] = true;
                stack.push(pred);
            }
        }
    }
    Ok((writes, has_fence))
}

fn constant_bit_pattern(proc: &Procedure, id: ValueId) -> Option<(u32, u64)> {
    let val = proc.get_value(peel_identity(proc, id))?;
    match val.payload() {
        Payload::Const32(v) => Some((4, u64::from(v as u32))),
        Payload::Const64(v) => Some((8, v as u64)),
        Payload::ConstFloat(v) => Some((4, u64::from(v.to_bits()))),
        Payload::ConstDouble(v) => Some((8, v.to_bits())),
        _ => None,
    }
}

fn same_stored_bits(
    proc: &Procedure,
    known_val: ValueId,
    known_ty: Type,
    new_val: ValueId,
    new_ty: Type,
) -> bool {
    let a = peel_identity(proc, known_val);
    let b = peel_identity(proc, new_val);
    if a == b && known_ty == new_ty {
        return true;
    }
    // Bit-exact constant equality across same-width types (distinguishes -0.0 vs +0.0
    // and NaN payloads by exact bit pattern!).
    if let (Some((wa, ba)), Some((wb, bb))) =
        (constant_bit_pattern(proc, a), constant_bit_pattern(proc, b))
    {
        return wa == wb && ba == bb;
    }
    false
}

fn clobber_known_map(
    known: &mut HashMap<ValueId, Vec<KnownMemVal>>,
    undo: &mut Vec<(ValueId, Option<Vec<KnownMemVal>>)>,
    ranges: &[HeapRange],
    is_fence: bool,
    exact_store: Option<(ValueId, i32, u32)>,
) {
    if !is_fence && ranges.is_empty() && exact_store.is_none() {
        return;
    }
    let bases: Vec<ValueId> = known.keys().copied().collect();
    for base in bases {
        let Some(entries) = known.get(&base) else {
            continue;
        };
        let mut next = Vec::with_capacity(entries.len());
        let mut modified = false;
        for &entry in entries {
            let range_hit = is_fence || ranges.iter().any(|&w| w.overlaps(entry.range));
            let byte_hit = exact_store.is_some_and(|(sb, so, ss)| {
                sb == base && byte_intervals_overlap(so, ss, entry.offset, entry.size)
            });
            if range_hit || byte_hit {
                modified = true;
            } else {
                next.push(entry);
            }
        }
        if modified {
            let prev = known.get(&base).cloned();
            undo.push((base, prev));
            if next.is_empty() {
                known.remove(&base);
            } else {
                known.insert(base, next);
            }
        }
    }
}

fn record_known_val(
    known: &mut HashMap<ValueId, Vec<KnownMemVal>>,
    undo: &mut Vec<(ValueId, Option<Vec<KnownMemVal>>)>,
    base: ValueId,
    entry: KnownMemVal,
) {
    let prev = known.get(&base).cloned();
    undo.push((base, prev));
    let list = known.entry(base).or_default();
    list.retain(|e| !(e.offset == entry.offset && e.size == entry.size));
    if list.len() >= MAX_DSE_SLOTS_PER_BASE {
        list.remove(0);
    }
    list.push(entry);
}

/// Dominator-based forward redundant-store scan: detects `Store(val, ptr, off, ty)`
/// when canonical `(base, off, size)` already holds `val` (or identical constant
/// bits) with no intervening aliasing write, call, or `Fence` along any path.
fn find_redundant_stores(
    proc: &Procedure,
    dom: &Dominators,
    budget: &mut BudgetTracker,
) -> Result<Vec<ValueId>, ValueError> {
    let block_writes = summarize_writes(proc, budget)?;
    let mut known: HashMap<ValueId, Vec<KnownMemVal>> = HashMap::new();
    let mut undo: Vec<(ValueId, Option<Vec<KnownMemVal>>)> = Vec::new();
    let mut marks: Vec<usize> = Vec::new();
    let mut dead = Vec::new();

    #[derive(Clone, Copy)]
    enum Step {
        Enter(BlockId),
        Exit,
    }

    let mut stack = vec![Step::Enter(proc.block_id(0))];
    while let Some(step) = stack.pop() {
        budget.tick()?;
        match step {
            Step::Exit => {
                if let Some(mark) = marks.pop() {
                    while undo.len() > mark {
                        let (base, prev) = undo.pop().expect("known undo");
                        match prev {
                            Some(entries) => {
                                known.insert(base, entries);
                            }
                            None => {
                                known.remove(&base);
                            }
                        }
                    }
                }
            }
            Step::Enter(block) => {
                marks.push(undo.len());
                if let Some(idom) = dom.idom(block)? {
                    let preds = proc.predecessors_of(block).unwrap_or(&[]);
                    let needs_join = preds.len() > 1 || preds.iter().any(|&p| p != idom);
                    if needs_join && !known.is_empty() {
                        let (ranges, has_fence) =
                            collect_join_writes(proc, idom, block, &block_writes, budget)?;
                        clobber_known_map(&mut known, &mut undo, &ranges, has_fence, None);
                    }
                }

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
                                clobber_known_map(
                                    &mut known,
                                    &mut undo,
                                    &[meta.fence_range],
                                    true,
                                    None,
                                );
                            }
                            let size = scalar_byte_size(meta.access_type);
                            if !meta.range.is_empty() && size > 0 {
                                let addr = canonical_addr(proc, val.child(0), meta.offset);
                                record_known_val(
                                    &mut known,
                                    &mut undo,
                                    addr.base,
                                    KnownMemVal {
                                        offset: addr.offset,
                                        size,
                                        ty: meta.access_type,
                                        value: vid,
                                        range: meta.range,
                                    },
                                );
                            }
                        }
                        Opcode::Store => {
                            let Some(meta) = val.as_memory() else {
                                continue;
                            };
                            let stored = peel_identity(proc, val.child(0));
                            let addr = canonical_addr(proc, val.child(1), meta.offset);
                            let size = scalar_byte_size(meta.access_type);
                            let is_redundant = !meta.has_fence()
                                && !meta.traps
                                && !meta.range.is_empty()
                                && known.get(&addr.base).is_some_and(|entries| {
                                    entries.iter().any(|e| {
                                        e.offset == addr.offset
                                            && e.size == size
                                            && same_stored_bits(
                                                proc,
                                                e.value,
                                                e.ty,
                                                stored,
                                                meta.access_type,
                                            )
                                    })
                                });
                            if is_redundant {
                                dead.push(vid);
                                continue;
                            }
                            clobber_known_map(
                                &mut known,
                                &mut undo,
                                &[meta.range],
                                meta.has_fence(),
                                Some((addr.base, addr.offset, size)),
                            );
                            if !meta.has_fence() && !meta.range.is_empty() && size > 0 {
                                record_known_val(
                                    &mut known,
                                    &mut undo,
                                    addr.base,
                                    KnownMemVal {
                                        offset: addr.offset,
                                        size,
                                        ty: meta.access_type,
                                        value: stored,
                                        range: meta.range,
                                    },
                                );
                            }
                        }
                        _ => {
                            if eff.fence || !eff.writes.is_empty() {
                                let ranges = if eff.writes.is_empty() {
                                    &[][..]
                                } else {
                                    std::slice::from_ref(&eff.writes)
                                };
                                clobber_known_map(&mut known, &mut undo, ranges, eff.fence, None);
                            }
                        }
                    }
                }

                stack.push(Step::Exit);
                for &kid in dom.idom_children(block)?.iter().rev() {
                    stack.push(Step::Enter(kid));
                }
            }
        }
    }

    Ok(dead)
}

/// Effect-aware dead and redundant store elimination with an explicit [`WorkBudget`].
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
    let mut head_maps: Vec<OverwriteMap> = vec![HashMap::new(); proc.block_len()];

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

    // Collect overwritten dead stores using the converged fixed point and commit
    // them BEFORE running forward redundant-store elimination, so a store killed
    // by a successor overwrite can never simultaneously justify eliminating that
    // successor store as redundant.
    let mut overwritten_dead: Vec<ValueId> = Vec::new();
    for &block in &post_order {
        let tail = tail_overwrites_for_block(proc, block, &head_maps);
        let _ = scan_block_backward(proc, block, tail, Some(&mut overwritten_dead), &mut tracker)?;
    }

    let mut any_changed = false;
    if !overwritten_dead.is_empty() {
        remove_dead_stores(proc, &overwritten_dead, &mut tracker)?;
        any_changed = true;
    }

    // Now run dominator-based redundant store elimination against the updated IR.
    let dom = proc.dominators()?.clone();
    let redundant_dead = find_redundant_stores(proc, &dom, &mut tracker)?;
    if !redundant_dead.is_empty() {
        remove_dead_stores(proc, &redundant_dead, &mut tracker)?;
        any_changed = true;
    }

    Ok(any_changed)
}

fn remove_dead_stores(
    proc: &mut Procedure,
    dead_stores: &[ValueId],
    tracker: &mut BudgetTracker,
) -> Result<(), ValueError> {
    let mut is_dead = vec![false; proc.len()];
    for &vid in dead_stores {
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
    Ok(())
}

/// Effect-aware dead store elimination with the default [`WorkBudget`].
pub fn eliminate_dead_stores(proc: &mut Procedure) -> Result<bool, ValueError> {
    eliminate_dead_stores_with_budget(proc, WorkBudget::DEFAULT)
}
