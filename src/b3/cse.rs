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
    BlockId, BudgetTracker, HeapRange, Kind, Mutability, Opcode, Origin, Type, ValueError, ValueId,
    WorkBudget,
};

const MAX_ADDR_NORM_DEPTH: usize = 4;
const MAX_MEM_ENTRIES_PER_BASE: usize = 32;

pub(crate) fn peel_identity(proc: &Procedure, mut id: ValueId) -> ValueId {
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

/// Canonical `(base, signed_offset)` address obtained by iteratively peeling
/// `Identity` chains and `Add`/`Sub` constant 64-bit displacements that fit `i32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CanonAddr {
    pub(crate) base: ValueId,
    pub(crate) offset: i32,
}

pub(crate) fn canonical_addr(proc: &Procedure, raw_ptr: ValueId, raw_offset: i32) -> CanonAddr {
    let mut cur = peel_identity(proc, raw_ptr);
    let mut offset = i64::from(raw_offset);
    for _ in 0..MAX_ADDR_NORM_DEPTH {
        let Some(val) = proc.get_value(cur) else {
            break;
        };
        if val.ty() != Type::Int64 || val.num_children() != 2 {
            break;
        }
        let l = peel_identity(proc, val.child(0));
        let r = peel_identity(proc, val.child(1));
        let step = match val.opcode() {
            Opcode::Add => {
                if let Some(k) = proc.get_value(r).and_then(|v| v.as_const64()) {
                    offset
                        .checked_add(k)
                        .filter(|&sum| i32::try_from(sum).is_ok())
                        .map(|sum| (l, sum))
                } else if let Some(k) = proc.get_value(l).and_then(|v| v.as_const64()) {
                    offset
                        .checked_add(k)
                        .filter(|&sum| i32::try_from(sum).is_ok())
                        .map(|sum| (r, sum))
                } else {
                    None
                }
            }
            Opcode::Sub => proc
                .get_value(r)
                .and_then(|v| v.as_const64())
                .and_then(|k| offset.checked_sub(k))
                .filter(|&sum| i32::try_from(sum).is_ok())
                .map(|sum| (l, sum)),
            _ => None,
        };
        if let Some((next, next_off)) = step {
            cur = next;
            offset = next_off;
        } else {
            break;
        }
    }
    CanonAddr {
        base: cur,
        offset: offset as i32,
    }
}

pub(crate) fn scalar_byte_size(ty: Type) -> u32 {
    match ty {
        Type::Int32 | Type::Float => 4,
        Type::Int64 | Type::Double => 8,
        Type::Void | Type::Tuple(_) => 0,
    }
}

pub(crate) fn byte_intervals_overlap(off1: i32, size1: u32, off2: i32, size2: u32) -> bool {
    let s1 = i64::from(off1);
    let e1 = s1 + i64::from(size1);
    let s2 = i64::from(off2);
    let e2 = s2 + i64::from(size2);
    s1 < e2 && s2 < e1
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

#[derive(Clone, Copy, Debug)]
struct MemEntry {
    def_vid: ValueId,
    offset: i32,
    ty: Type,
    size: u32,
    value: ValueId,
    range: HeapRange,
    mutability: Mutability,
    /// True once an overlapping write or fence occurred after this entry was
    /// recorded; only `Mutability::Immutable` loads may reuse such an entry.
    clobbered_mutable: bool,
}

/// Optional exact byte-interval write on a known canonical base for defense-in-depth
/// clobbering alongside `HeapRange` overlap.
#[derive(Clone, Copy, Debug)]
struct ExactStoreClobber {
    base: ValueId,
    offset: i32,
    size: u32,
}

/// Check if a prior access of `(src_off, src_ty)` can soundly forward to a
/// `Load` of `(dst_off, dst_ty)` on the same little-endian canonical base.
fn can_forward_mem(src_off: i32, src_ty: Type, dst_off: i32, dst_ty: Type) -> bool {
    if src_off == dst_off {
        if src_ty == dst_ty {
            return true;
        }
        if scalar_byte_size(src_ty) == scalar_byte_size(dst_ty) && scalar_byte_size(dst_ty) > 0 {
            return true;
        }
        return matches!(
            (src_ty, dst_ty),
            (Type::Int64 | Type::Double, Type::Int32 | Type::Float)
        );
    }
    src_off.checked_add(4) == Some(dst_off)
        && matches!(
            (src_ty, dst_ty),
            (Type::Int64 | Type::Double, Type::Int32 | Type::Float)
        )
}

/// Materialize any bit-exact conversion (`BitwiseCast`, `Trunc`, `ZShr(32)`)
/// required to forward `src_val` (`src_ty` at `src_off`) to a load of `dst_ty`
/// at `dst_off`, inserting new values immediately before `anchor` in `block`
/// with `origin`.
#[allow(clippy::too_many_arguments)]
fn materialize_forwarded_value(
    proc: &mut Procedure,
    block: BlockId,
    anchor: ValueId,
    origin: Origin,
    src_val: ValueId,
    src_ty: Type,
    src_off: i32,
    dst_ty: Type,
    dst_off: i32,
) -> Result<Option<ValueId>, ValueError> {
    if !can_forward_mem(src_off, src_ty, dst_off, dst_ty) {
        return Ok(None);
    }
    if src_off == dst_off && src_ty == dst_ty {
        return Ok(Some(src_val));
    }
    if src_off == dst_off && scalar_byte_size(src_ty) == scalar_byte_size(dst_ty) {
        let cast = proc.add_bitwise_cast(origin, src_val)?;
        proc.insert_before_value_in_block(block, anchor, cast)?;
        return Ok(Some(cast));
    }

    // 8-byte source -> 4-byte destination (low half at +0, high half at +4).
    let bits64 = if src_ty == Type::Double {
        let cast = proc.add_bitwise_cast(origin, src_val)?;
        proc.insert_before_value_in_block(block, anchor, cast)?;
        cast
    } else {
        src_val
    };
    let word64 = if src_off == dst_off {
        bits64
    } else {
        let shift32 = proc.add_const32(origin, 32);
        proc.insert_before_value_in_block(block, anchor, shift32)?;
        let shifted = proc.add_binary(Opcode::ZShr, false, origin, bits64, shift32)?;
        proc.insert_before_value_in_block(block, anchor, shifted)?;
        shifted
    };
    let low32 = proc.add_trunc(origin, word64)?;
    proc.insert_before_value_in_block(block, anchor, low32)?;
    if dst_ty == Type::Float {
        let f = proc.add_bitwise_cast(origin, low32)?;
        proc.insert_before_value_in_block(block, anchor, f)?;
        Ok(Some(f))
    } else {
        Ok(Some(low32))
    }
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
    RestoreBase(ValueId, Option<Vec<MemEntry>>),
}

fn record_mem_entry(
    mem_map: &mut HashMap<ValueId, Vec<MemEntry>>,
    mem_undo: &mut Vec<MemUndo>,
    base: ValueId,
    entry: MemEntry,
) {
    let prev = mem_map.get(&base).cloned();
    mem_undo.push(MemUndo::RestoreBase(base, prev));
    let list = mem_map.entry(base).or_default();
    // Replace any existing entry with the exact same (offset, ty), or append.
    list.retain(|e| !(e.offset == entry.offset && e.ty == entry.ty));
    if list.len() >= MAX_MEM_ENTRIES_PER_BASE {
        list.remove(0);
    }
    list.push(entry);
}

fn clobber_mem_map(
    mem_map: &mut HashMap<ValueId, Vec<MemEntry>>,
    mem_undo: &mut Vec<MemUndo>,
    ranges: &[HeapRange],
    is_fence: bool,
    exact_store: Option<ExactStoreClobber>,
) {
    if !is_fence && ranges.is_empty() && exact_store.is_none() {
        return;
    }
    let bases: Vec<ValueId> = mem_map.keys().copied().collect();
    for base in bases {
        let Some(entries) = mem_map.get(&base) else {
            continue;
        };
        let mut modified = false;
        let mut next_entries = Vec::with_capacity(entries.len());
        for &entry in entries {
            let range_hit = is_fence || ranges.iter().any(|&w| w.overlaps(entry.range));
            let byte_hit = exact_store.is_some_and(|st| {
                st.base == base
                    && byte_intervals_overlap(st.offset, st.size, entry.offset, entry.size)
            });
            if !range_hit && !byte_hit {
                next_entries.push(entry);
                continue;
            }
            if entry.mutability == Mutability::Immutable {
                if !entry.clobbered_mutable {
                    let mut updated = entry;
                    updated.clobbered_mutable = true;
                    next_entries.push(updated);
                    modified = true;
                } else {
                    next_entries.push(entry);
                }
            } else {
                modified = true;
            }
        }
        if modified {
            let prev = mem_map.get(&base).cloned();
            mem_undo.push(MemUndo::RestoreBase(base, prev));
            if next_entries.is_empty() {
                mem_map.remove(&base);
            } else {
                mem_map.insert(base, next_entries);
            }
        }
    }
}

fn find_forwarding_entry(
    mem_map: &HashMap<ValueId, Vec<MemEntry>>,
    base: ValueId,
    offset: i32,
    load_ty: Type,
    load_mutability: Mutability,
) -> Option<MemEntry> {
    let entries = mem_map.get(&base)?;
    entries
        .iter()
        .rev()
        .copied()
        .find(|entry| {
            (!entry.clobbered_mutable || load_mutability == Mutability::Immutable)
                && entry.offset == offset
                && entry.ty == load_ty
        })
        .or_else(|| {
            entries.iter().rev().copied().find(|entry| {
                (!entry.clobbered_mutable || load_mutability == Mutability::Immutable)
                    && can_forward_mem(entry.offset, entry.ty, offset, load_ty)
            })
        })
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

    let mut mem_map: HashMap<ValueId, Vec<MemEntry>> = HashMap::new();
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
                        let MemUndo::RestoreBase(base, prev) = mem_undo.pop().expect("mem undo");
                        match prev {
                            Some(entries) => {
                                mem_map.insert(base, entries);
                            }
                            None => {
                                mem_map.remove(&base);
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
                        clobber_mem_map(
                            &mut mem_map,
                            &mut mem_undo,
                            &clobber_ranges,
                            has_fence,
                            None,
                        );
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
                            let addr = canonical_addr(proc, val.child(0), meta.offset);
                            let size = scalar_byte_size(meta.access_type);

                            if !meta.traps
                                && !meta.has_fence()
                                && let Some(entry) = find_forwarding_entry(
                                    &mem_map,
                                    addr.base,
                                    addr.offset,
                                    meta.access_type,
                                    meta.mutability,
                                )
                            {
                                let src_val = peel_identity(proc, entry.value);
                                if src_val != vid
                                    && let Some(forwarded) = materialize_forwarded_value(
                                        proc,
                                        block,
                                        vid,
                                        val.origin(),
                                        src_val,
                                        entry.ty,
                                        entry.offset,
                                        meta.access_type,
                                        addr.offset,
                                    )?
                                {
                                    proc.replace_with_identity(vid, forwarded)?;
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
                                    None,
                                );
                            }

                            if !meta.range.is_empty() || meta.mutability == Mutability::Immutable {
                                record_mem_entry(
                                    &mut mem_map,
                                    &mut mem_undo,
                                    addr.base,
                                    MemEntry {
                                        def_vid: vid,
                                        offset: addr.offset,
                                        ty: meta.access_type,
                                        size,
                                        value: vid,
                                        range: meta.range,
                                        mutability: meta.mutability,
                                        clobbered_mutable: false,
                                    },
                                );
                            }
                        }
                        Opcode::Store => {
                            let Some(meta) = val.as_memory() else {
                                continue;
                            };
                            let stored_val = peel_identity(proc, val.child(0));
                            let addr = canonical_addr(proc, val.child(1), meta.offset);
                            let size = scalar_byte_size(meta.access_type);

                            clobber_mem_map(
                                &mut mem_map,
                                &mut mem_undo,
                                &[meta.range],
                                meta.has_fence(),
                                Some(ExactStoreClobber {
                                    base: addr.base,
                                    offset: addr.offset,
                                    size,
                                }),
                            );

                            // Record store-to-load forwarding entry for non-fenced stores
                            // with a non-empty HeapRange so subsequent overlapping writes
                            // reliably invalidate it.
                            if !meta.has_fence() && !meta.range.is_empty() {
                                record_mem_entry(
                                    &mut mem_map,
                                    &mut mem_undo,
                                    addr.base,
                                    MemEntry {
                                        def_vid: vid,
                                        offset: addr.offset,
                                        ty: meta.access_type,
                                        size,
                                        value: stored_val,
                                        range: meta.range,
                                        mutability: Mutability::Mutable,
                                        clobbered_mutable: false,
                                    },
                                );
                            }
                        }
                        Opcode::Fence => {
                            let (_read, write) =
                                val.as_fence().unwrap_or((HeapRange::TOP, HeapRange::TOP));
                            clobber_mem_map(&mut mem_map, &mut mem_undo, &[write], true, None);
                        }
                        _ => {
                            let eff = val.effects();
                            if eff.fence || !eff.writes.is_empty() {
                                let ranges = if eff.writes.is_empty() {
                                    &[][..]
                                } else {
                                    std::slice::from_ref(&eff.writes)
                                };
                                clobber_mem_map(
                                    &mut mem_map,
                                    &mut mem_undo,
                                    ranges,
                                    eff.fence,
                                    None,
                                );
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

    if global_load_forwarding(proc, &dom, &mut tracker)? {
        changed = true;
        rewrite_identity_uses(proc, &mut tracker)?;
    }

    Ok(changed)
}

/// Per-block summary of writes, fences, and surviving memory values at the
/// block's tail, used for bounded multi-predecessor load forwarding.
#[derive(Clone, Debug, Default)]
struct BlockTailSummary {
    writes: BlockWriteSummary,
    tail_map: HashMap<ValueId, Vec<MemEntry>>,
}

fn summarize_block_tails(
    proc: &Procedure,
    budget: &mut BudgetTracker,
) -> Result<Vec<BlockTailSummary>, ValueError> {
    let mut summaries = vec![BlockTailSummary::default(); proc.block_len()];
    let mut dummy_undo = Vec::new();
    for block in proc.blocks() {
        let s = &mut summaries[block.index() as usize];
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            budget.tick()?;
            let val = proc.value(vid);
            let eff = val.effects();
            if eff.fence {
                s.writes.has_fence = true;
            }
            if !eff.writes.is_empty() {
                s.writes.record_range(eff.writes);
            }
            match val.opcode() {
                Opcode::Load => {
                    let Some(meta) = val.as_memory() else {
                        continue;
                    };
                    if meta.has_fence() {
                        dummy_undo.clear();
                        clobber_mem_map(
                            &mut s.tail_map,
                            &mut dummy_undo,
                            &[meta.fence_range],
                            true,
                            None,
                        );
                    }
                    if !meta.range.is_empty() || meta.mutability == Mutability::Immutable {
                        let addr = canonical_addr(proc, val.child(0), meta.offset);
                        dummy_undo.clear();
                        record_mem_entry(
                            &mut s.tail_map,
                            &mut dummy_undo,
                            addr.base,
                            MemEntry {
                                def_vid: vid,
                                offset: addr.offset,
                                ty: meta.access_type,
                                size: scalar_byte_size(meta.access_type),
                                value: vid,
                                range: meta.range,
                                mutability: meta.mutability,
                                clobbered_mutable: false,
                            },
                        );
                    }
                }
                Opcode::Store => {
                    let Some(meta) = val.as_memory() else {
                        continue;
                    };
                    let stored_val = peel_identity(proc, val.child(0));
                    let addr = canonical_addr(proc, val.child(1), meta.offset);
                    let size = scalar_byte_size(meta.access_type);
                    dummy_undo.clear();
                    clobber_mem_map(
                        &mut s.tail_map,
                        &mut dummy_undo,
                        &[meta.range],
                        meta.has_fence(),
                        Some(ExactStoreClobber {
                            base: addr.base,
                            offset: addr.offset,
                            size,
                        }),
                    );
                    if !meta.has_fence() && !meta.range.is_empty() {
                        dummy_undo.clear();
                        record_mem_entry(
                            &mut s.tail_map,
                            &mut dummy_undo,
                            addr.base,
                            MemEntry {
                                def_vid: vid,
                                offset: addr.offset,
                                ty: meta.access_type,
                                size,
                                value: stored_val,
                                range: meta.range,
                                mutability: Mutability::Mutable,
                                clobbered_mutable: false,
                            },
                        );
                    }
                }
                Opcode::Fence => {
                    let (_read, write) = val.as_fence().unwrap_or((HeapRange::TOP, HeapRange::TOP));
                    dummy_undo.clear();
                    clobber_mem_map(&mut s.tail_map, &mut dummy_undo, &[write], true, None);
                }
                _ => {
                    if eff.fence || !eff.writes.is_empty() {
                        let ranges = if eff.writes.is_empty() {
                            &[][..]
                        } else {
                            std::slice::from_ref(&eff.writes)
                        };
                        dummy_undo.clear();
                        clobber_mem_map(&mut s.tail_map, &mut dummy_undo, ranges, eff.fence, None);
                    }
                }
            }
        }
    }
    Ok(summaries)
}

/// Resolve the unique available [`MemEntry`] reaching the tail of `start_pred`
/// along all incoming paths without any intervening clobbering write/fence.
/// Returns `Ok(None)` if any path reaches procedure entry without a match, hits
/// an overlapping write/fence, hits a cycle without a match, or produces two
/// distinct values.
#[allow(clippy::too_many_arguments)]
fn resolve_pred_mem_entry(
    proc: &Procedure,
    dom: &Dominators,
    start_pred: BlockId,
    load_vid: ValueId,
    addr: CanonAddr,
    load_ty: Type,
    load_range: HeapRange,
    load_mutability: Mutability,
    summaries: &[BlockTailSummary],
    budget: &mut BudgetTracker,
) -> Result<Option<MemEntry>, ValueError> {
    let mut visited = vec![false; proc.block_len()];
    visited[start_pred.index() as usize] = true;
    let mut stack = vec![start_pred];
    let mut found: Option<MemEntry> = None;

    while let Some(b) = stack.pop() {
        budget.tick()?;
        let s = &summaries[b.index() as usize];
        if let Some(entry) = find_forwarding_entry(
            &s.tail_map,
            addr.base,
            addr.offset,
            load_ty,
            load_mutability,
        ) && entry.def_vid != load_vid
        {
            let src_val = peel_identity(proc, entry.value);
            if src_val == load_vid {
                return Ok(None);
            }
            let Some(def_block) = proc.owner_of(src_val) else {
                return Ok(None);
            };
            if !dom.dominates(def_block, start_pred)? {
                return Ok(None);
            }
            if let Some(prev) = found {
                if peel_identity(proc, prev.value) != src_val
                    || prev.offset != entry.offset
                    || prev.ty != entry.ty
                {
                    return Ok(None);
                }
            } else {
                found = Some(entry);
            }
            continue;
        }

        if load_mutability != Mutability::Immutable
            && (s.writes.has_fence || s.writes.writes.iter().any(|&w| w.overlaps(load_range)))
        {
            return Ok(None);
        }

        let preds: Vec<BlockId> = proc
            .predecessors_of(b)
            .unwrap_or(&[])
            .iter()
            .copied()
            .filter(|&p| proc.is_block_live(p))
            .collect();
        if preds.is_empty() {
            // Reached procedure entry without a defining load/store on this path.
            return Ok(None);
        }
        for pred in preds {
            let pidx = pred.index() as usize;
            if visited[pidx] {
                // Reached a cycle without finding a defining load/store.
                return Ok(None);
            }
            visited[pidx] = true;
            stack.push(pred);
        }
    }

    Ok(found)
}

/// Global multi-predecessor (diamond and reducible-loop) load forwarding.
///
/// For each non-trapping, non-fenced `Load` at a multi-predecessor block `join`
/// before any overlapping write or `Fence` in `join`, verifies that every live
/// incoming predecessor provides an unclobbered matching `Load`/`Store` value
/// (including mixed-width and cross-bank conversions), then synthesizes a
/// verified `Phi` at the head of `join` and `Upsilon`s in each predecessor.
fn global_load_forwarding(
    proc: &mut Procedure,
    dom: &Dominators,
    budget: &mut BudgetTracker,
) -> Result<bool, ValueError> {
    let mut summaries = summarize_block_tails(proc, budget)?;
    let rpo = proc.blocks_in_reverse_post_order();
    let mut changed = false;

    for join in rpo {
        budget.tick()?;
        if !proc.is_block_live(join) {
            continue;
        }
        let mut direct_preds: Vec<BlockId> = Vec::new();
        let mut has_self_or_dup = false;
        for &p in proc.predecessors_of(join).unwrap_or(&[]) {
            if !proc.is_block_live(p) {
                continue;
            }
            if p == join || direct_preds.contains(&p) {
                has_self_or_dup = true;
                break;
            }
            direct_preds.push(p);
        }
        if has_self_or_dup || direct_preds.len() < 2 {
            continue;
        }
        // Only place Upsilons in predecessors ending in Jump or Branch with a
        // single edge to `join` (no EntrySwitch or duplicate Branch edges).
        let preds_eligible = direct_preds.iter().all(|&p| {
            let term_ok = proc
                .get_block_values(p)
                .and_then(|v| v.last())
                .is_some_and(|&tid| {
                    matches!(proc.value(tid).opcode(), Opcode::Jump | Opcode::Branch)
                });
            let edge_count = proc
                .successors_of(p)
                .unwrap_or(&[])
                .iter()
                .filter(|&&s| s == join)
                .count();
            term_ok && edge_count == 1
        });
        if !preds_eligible {
            continue;
        }

        let mut local_writes = BlockWriteSummary::default();
        let values: Vec<ValueId> = proc.get_block_values(join).unwrap_or(&[]).to_vec();
        for vid in values {
            budget.tick()?;
            let val = proc.value(vid).clone();
            let eff = val.effects();

            if val.opcode() == Opcode::Load
                && let Some(meta) = val.as_memory()
            {
                let clobbered_locally = meta.mutability != Mutability::Immutable
                    && (local_writes.has_fence
                        || local_writes.writes.iter().any(|&w| w.overlaps(meta.range)));
                if !meta.traps && !meta.has_fence() && !clobbered_locally && !meta.range.is_empty()
                {
                    let addr = canonical_addr(proc, val.child(0), meta.offset);
                    let mut per_pred: Vec<(BlockId, MemEntry)> =
                        Vec::with_capacity(direct_preds.len());
                    let mut all_ok = true;
                    for &pred in &direct_preds {
                        if let Some(entry) = resolve_pred_mem_entry(
                            proc,
                            dom,
                            pred,
                            vid,
                            addr,
                            meta.access_type,
                            meta.range,
                            meta.mutability,
                            &summaries,
                            budget,
                        )? {
                            per_pred.push((pred, entry));
                        } else {
                            all_ok = false;
                            break;
                        }
                    }

                    if all_ok {
                        let origin = val.origin();
                        let phi = proc.add_phi(origin, meta.access_type)?;
                        let first_in_join = proc.get_block_values(join).unwrap()[0];
                        proc.insert_before_value_in_block(join, first_in_join, phi)?;

                        for (pred, entry) in per_pred {
                            let pred_term = *proc.get_block_values(pred).unwrap().last().unwrap();
                            let src_val = peel_identity(proc, entry.value);
                            let converted = materialize_forwarded_value(
                                proc,
                                pred,
                                pred_term,
                                origin,
                                src_val,
                                entry.ty,
                                entry.offset,
                                meta.access_type,
                                addr.offset,
                            )?
                            .expect("validated forwardable entry");
                            let up = proc.add_upsilon(origin, converted, Some(phi))?;
                            proc.insert_before_last_in_block(pred, up)?;
                        }

                        proc.replace_with_identity(vid, phi)?;
                        // Update `join`'s tail summary if this Load survived to the tail
                        // so downstream blocks see `phi` as the value.
                        if let Some(entries) = summaries[join.index() as usize]
                            .tail_map
                            .get_mut(&addr.base)
                        {
                            for entry in entries.iter_mut() {
                                if entry.def_vid == vid {
                                    entry.value = phi;
                                }
                            }
                        }
                        changed = true;
                        continue;
                    }
                }
            }

            if eff.fence {
                local_writes.has_fence = true;
            }
            if !eff.writes.is_empty() {
                local_writes.record_range(eff.writes);
            }
        }
    }

    Ok(changed)
}

/// Dominator-based common subexpression elimination with the default [`WorkBudget`].
pub fn eliminate_common_subexpressions(proc: &mut Procedure) -> Result<bool, ValueError> {
    eliminate_common_subexpressions_with_budget(proc, WorkBudget::DEFAULT)
}
