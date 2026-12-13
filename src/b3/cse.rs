// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3PureCSE.cpp                       (Copyright (C) 2016-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ValueKey.h                        (Copyright (C) 2015-2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3EliminateCommonSubexpressions.cpp (Copyright (C) 2016-2026 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Dominator-based common subexpression elimination (`eliminate_common_subexpressions`)
//! with alias-aware memory invalidation and store-to-load forwarding.
//!
//! Performs an iterative pre-order walk over the dominator tree with scoped
//! undo logs (zero recursion, bounded by [`WorkBudget`]):
//! - Deduplicates pure scalar operations via canonical [`ValueKey`] (preserving
//!   bit-exact IEEE-754 NaN payload ordering, `Opaque`, `Depend`, `Check*`, and
//!   `Patchpoint` ordering and metadata).
//! - Deduplicates redundant non-trapping, non-fenced `Load`s and forwards
//!   dominating `Store`s to matching `Load`s when no intervening overlapping
//!   write or `Fence` invalidates the entry.
//! - Conservatively clobbers overlapping mutable memory entries at
//!   multi-predecessor join blocks (diamonds, natural loops, and irreducible
//!   CFGs) using the exact backward write-set summary between `idom(block)` and
//!   `block`, while allowing `Mutability::Immutable` loads to survive writes.

use std::collections::HashMap;

use super::dominators::Dominators;
use super::procedure::Procedure;
use super::value::{
    BlockId, BudgetTracker, HeapRange, Kind, Mutability, Opcode, Type, ValueError, ValueId,
    WorkBudget,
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

/// Canonical key for pure CSE matching pinned `B3::ValueKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PureKey {
    FramePointer,
    ArgumentReg(u8),
    BottomTuple(Type),
    Extract {
        tuple: ValueId,
        index: u32,
        ty: Type,
    },
    Unary {
        kind: Kind,
        ty: Type,
        c0: ValueId,
    },
    Binary {
        kind: Kind,
        ty: Type,
        c0: ValueId,
        c1: ValueId,
    },
    Ternary {
        kind: Kind,
        ty: Type,
        c0: ValueId,
        c1: ValueId,
        c2: ValueId,
    },
}

fn is_bit_exact_commutative(op: Opcode, ty: Type) -> bool {
    match op {
        // Integer binary commutative operations are bit-exact under operand swap.
        // Floating-point Add/Mul/FMin/FMax are NOT swapped so NaN payload
        // selection remains bit-exact.
        Opcode::Add
        | Opcode::Mul
        | Opcode::MulHigh
        | Opcode::UMulHigh
        | Opcode::BitAnd
        | Opcode::BitOr
        | Opcode::BitXor => ty.is_int(),
        // Equality comparisons return Int32 0/1 with no NaN payload difference.
        Opcode::Equal | Opcode::NotEqual | Opcode::EqualOrUnordered => true,
        _ => false,
    }
}

fn compute_pure_key(proc: &Procedure, id: ValueId) -> Option<PureKey> {
    let val = proc.get_value(id)?;
    let op = val.opcode();
    if op.is_constant() {
        return None;
    }
    match op {
        Opcode::Nop
        | Opcode::Identity
        | Opcode::Opaque
        | Opcode::Depend
        | Opcode::Phi
        | Opcode::Upsilon
        | Opcode::Get
        | Opcode::Set
        | Opcode::Load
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
        | Opcode::Oops => None,
        Opcode::BottomTuple => Some(PureKey::BottomTuple(val.ty())),
        Opcode::Extract => Some(PureKey::Extract {
            tuple: peel_identity(proc, val.child(0)),
            index: val.as_extract_index()?,
            ty: val.ty(),
        }),
        Opcode::FramePointer => Some(PureKey::FramePointer),
        Opcode::ArgumentReg => Some(PureKey::ArgumentReg(val.as_argument_reg()?.index())),
        _ => {
            let kind = val.kind();
            let ty = val.ty();
            match val.num_children() {
                1 => Some(PureKey::Unary {
                    kind,
                    ty,
                    c0: peel_identity(proc, val.child(0)),
                }),
                2 => {
                    let mut c0 = peel_identity(proc, val.child(0));
                    let mut c1 = peel_identity(proc, val.child(1));
                    if is_bit_exact_commutative(op, ty) && c0.index() > c1.index() {
                        std::mem::swap(&mut c0, &mut c1);
                    }
                    Some(PureKey::Binary { kind, ty, c0, c1 })
                }
                3 => Some(PureKey::Ternary {
                    kind,
                    ty,
                    c0: peel_identity(proc, val.child(0)),
                    c1: peel_identity(proc, val.child(1)),
                    c2: peel_identity(proc, val.child(2)),
                }),
                _ => None,
            }
        }
    }
}

/// Canonical memory access key `(pointer, byte_offset, scalar_type)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct MemKey {
    ptr: ValueId,
    offset: i32,
    ty: Type,
}

#[derive(Clone, Copy, Debug)]
struct MemEntry {
    value: ValueId,
    range: HeapRange,
    mutability: Mutability,
    /// True once an overlapping write or fence occurred after this entry was
    /// recorded; only `Mutability::Immutable` loads may reuse such an entry.
    clobbered_mutable: bool,
}

/// Summary of writes occurring inside a single basic block.
#[derive(Clone, Debug, Default)]
struct BlockWriteSummary {
    writes: Vec<HeapRange>,
    has_fence: bool,
}

impl BlockWriteSummary {
    fn record_range(&mut self, range: HeapRange) {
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

fn summarize_block_writes(
    proc: &Procedure,
    budget: &mut BudgetTracker,
) -> Result<Vec<BlockWriteSummary>, ValueError> {
    let mut summaries = vec![BlockWriteSummary::default(); proc.block_len()];
    for block in proc.blocks() {
        let s = &mut summaries[block.index() as usize];
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            budget.tick()?;
            let eff = proc.value(vid).effects();
            if eff.fence {
                s.has_fence = true;
            }
            if !eff.writes.is_empty() {
                s.record_range(eff.writes);
            }
        }
    }
    Ok(summaries)
}

/// Collect the conservative union of writes along all CFG paths from `idom`
/// (exclusive) to `join` (including `join` itself if `join` lies on a cycle
/// back to `join`). Zero recursion, bounded by `budget`.
fn collect_join_clobbers(
    proc: &Procedure,
    idom: BlockId,
    join: BlockId,
    block_writes: &[BlockWriteSummary],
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
        if s.has_fence {
            has_fence = true;
        }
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

enum MemUndo {
    Restore(MemKey, Option<MemEntry>),
}

fn clobber_mem_map(
    mem_map: &mut HashMap<MemKey, MemEntry>,
    mem_undo: &mut Vec<MemUndo>,
    ranges: &[HeapRange],
    is_fence: bool,
) {
    if !is_fence && ranges.is_empty() {
        return;
    }
    let keys: Vec<MemKey> = mem_map.keys().copied().collect();
    for key in keys {
        let Some(&entry) = mem_map.get(&key) else {
            continue;
        };
        let affected = is_fence || ranges.iter().any(|&w| w.overlaps(entry.range));
        if !affected {
            continue;
        }
        if entry.mutability == Mutability::Immutable {
            if !entry.clobbered_mutable {
                mem_undo.push(MemUndo::Restore(key, Some(entry)));
                let mut updated = entry;
                updated.clobbered_mutable = true;
                mem_map.insert(key, updated);
            }
        } else {
            mem_undo.push(MemUndo::Restore(key, Some(entry)));
            mem_map.remove(&key);
        }
    }
}

fn rewrite_identity_uses(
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

/// Dominator-based pure and alias-aware memory CSE with store-to-load
/// forwarding, bounded by `budget`.
///
/// Preserves traps, `Fence`s, `Check*` side-exits, `Patchpoint` ordering and
/// metadata, `Opaque`, `Depend`, signed zero, and NaN payloads.
pub fn eliminate_common_subexpressions_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    proc.validate_cfg()?;
    if proc.block_len() == 0 || !proc.is_block_live(proc.block_id(0)) {
        return Ok(false);
    }

    let mut tracker = budget.tracker("eliminate_common_subexpressions");
    let dom: Dominators = proc.dominators()?.clone();
    let block_writes = summarize_block_writes(proc, &mut tracker)?;

    let mut pure_map: HashMap<PureKey, ValueId> = HashMap::new();
    let mut pure_undo: Vec<(PureKey, Option<ValueId>)> = Vec::new();
    let mut pure_marks: Vec<usize> = Vec::new();

    let mut mem_map: HashMap<MemKey, MemEntry> = HashMap::new();
    let mut mem_undo: Vec<MemUndo> = Vec::new();
    let mut mem_marks: Vec<usize> = Vec::new();

    #[derive(Clone, Copy)]
    enum DomStep {
        Enter(BlockId),
        Exit,
    }

    let mut stack = vec![DomStep::Enter(proc.block_id(0))];
    let mut changed = false;

    while let Some(step) = stack.pop() {
        tracker.tick()?;
        match step {
            DomStep::Exit => {
                if let Some(mark) = pure_marks.pop() {
                    while pure_undo.len() > mark {
                        let (k, prev) = pure_undo.pop().expect("pure undo");
                        match prev {
                            Some(v) => {
                                pure_map.insert(k, v);
                            }
                            None => {
                                pure_map.remove(&k);
                            }
                        }
                    }
                }
                if let Some(mark) = mem_marks.pop() {
                    while mem_undo.len() > mark {
                        let MemUndo::Restore(k, prev) = mem_undo.pop().expect("mem undo");
                        match prev {
                            Some(e) => {
                                mem_map.insert(k, e);
                            }
                            None => {
                                mem_map.remove(&k);
                            }
                        }
                    }
                }
            }
            DomStep::Enter(block) => {
                pure_marks.push(pure_undo.len());
                mem_marks.push(mem_undo.len());

                // At multi-predecessor joins or loop headers, clobber memory
                // entries invalidated along any path from idom(block) to block.
                if let Some(idom) = dom.idom(block)? {
                    let preds = proc.predecessors_of(block).unwrap_or(&[]);
                    let needs_join_clobber = preds.len() > 1 || preds.iter().any(|&p| p != idom);
                    if needs_join_clobber && !mem_map.is_empty() {
                        let (clobber_ranges, has_fence) =
                            collect_join_clobbers(proc, idom, block, &block_writes, &mut tracker)?;
                        clobber_mem_map(&mut mem_map, &mut mem_undo, &clobber_ranges, has_fence);
                    }
                }

                let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
                for vid in values {
                    tracker.tick()?;

                    // Peel any identities introduced by dominating replacements.
                    let children: Vec<ValueId> = proc.value(vid).children().to_vec();
                    for (ci, child) in children.into_iter().enumerate() {
                        let peeled = peel_identity(proc, child);
                        if peeled != child {
                            proc.replace_child(vid, ci, peeled)?;
                            changed = true;
                        }
                    }

                    let val = proc.value(vid).clone();
                    match val.opcode() {
                        Opcode::Load => {
                            let Some(meta) = val.as_memory() else {
                                continue;
                            };
                            let ptr = peel_identity(proc, val.child(0));
                            let key = MemKey {
                                ptr,
                                offset: meta.offset,
                                ty: meta.access_type,
                            };

                            if !meta.traps
                                && !meta.has_fence()
                                && let Some(&entry) = mem_map.get(&key)
                                && (!entry.clobbered_mutable
                                    || meta.mutability == Mutability::Immutable)
                            {
                                let target = peel_identity(proc, entry.value);
                                if target != vid {
                                    proc.replace_with_identity(vid, target)?;
                                    changed = true;
                                    continue;
                                }
                            }

                            if meta.has_fence() {
                                clobber_mem_map(
                                    &mut mem_map,
                                    &mut mem_undo,
                                    &[meta.fence_range],
                                    true,
                                );
                            }

                            if !meta.range.is_empty() || meta.mutability == Mutability::Immutable {
                                let prev = mem_map.insert(
                                    key,
                                    MemEntry {
                                        value: vid,
                                        range: meta.range,
                                        mutability: meta.mutability,
                                        clobbered_mutable: false,
                                    },
                                );
                                mem_undo.push(MemUndo::Restore(key, prev));
                            }
                        }
                        Opcode::Store => {
                            let Some(meta) = val.as_memory() else {
                                continue;
                            };
                            let stored_val = peel_identity(proc, val.child(0));
                            let ptr = peel_identity(proc, val.child(1));

                            clobber_mem_map(
                                &mut mem_map,
                                &mut mem_undo,
                                &[meta.range],
                                meta.has_fence(),
                            );

                            // Record store-to-load forwarding entry for non-fenced stores
                            // with a non-empty HeapRange so subsequent overlapping writes
                            // reliably invalidate it.
                            if !meta.has_fence() && !meta.range.is_empty() {
                                let key = MemKey {
                                    ptr,
                                    offset: meta.offset,
                                    ty: meta.access_type,
                                };
                                let prev = mem_map.insert(
                                    key,
                                    MemEntry {
                                        value: stored_val,
                                        range: meta.range,
                                        mutability: Mutability::Mutable,
                                        clobbered_mutable: false,
                                    },
                                );
                                mem_undo.push(MemUndo::Restore(key, prev));
                            }
                        }
                        Opcode::Fence => {
                            let (read, write) =
                                val.as_fence().unwrap_or((HeapRange::TOP, HeapRange::TOP));
                            let _ = read;
                            clobber_mem_map(&mut mem_map, &mut mem_undo, &[write], true);
                        }
                        _ => {
                            let eff = val.effects();
                            if eff.fence || !eff.writes.is_empty() {
                                let ranges = if eff.writes.is_empty() {
                                    &[][..]
                                } else {
                                    std::slice::from_ref(&eff.writes)
                                };
                                clobber_mem_map(&mut mem_map, &mut mem_undo, ranges, eff.fence);
                            } else if let Some(pk) = compute_pure_key(proc, vid) {
                                if let Some(&dom_val) = pure_map.get(&pk) {
                                    let target = peel_identity(proc, dom_val);
                                    if target != vid {
                                        proc.replace_with_identity(vid, target)?;
                                        changed = true;
                                    }
                                } else {
                                    let prev = pure_map.insert(pk, vid);
                                    pure_undo.push((pk, prev));
                                }
                            }
                        }
                    }
                }

                stack.push(DomStep::Exit);
                for &kid in dom.idom_children(block)?.iter().rev() {
                    stack.push(DomStep::Enter(kid));
                }
            }
        }
    }

    if changed {
        rewrite_identity_uses(proc, &mut tracker)?;
    }

    Ok(changed)
}

/// Dominator-based common subexpression elimination with the default [`WorkBudget`].
pub fn eliminate_common_subexpressions(proc: &mut Procedure) -> Result<bool, ValueError> {
    eliminate_common_subexpressions_with_budget(proc, WorkBudget::DEFAULT)
}
