// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Procedure.h         (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Procedure.cpp       (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ProcedureInlines.h  (Copyright (C) 2015 Apple Inc.)
//   Source/JavaScriptCore/b3/B3SparseCollection.h  (Copyright (C) 2016-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BasicBlock.{h,cpp}  (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BasicBlockUtils.h   (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Validate.cpp        (Copyright (C) 2015-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Value.h             (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Const32Value.h      (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Const64Value.h      (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstDoubleValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstFloatValue.cpp/.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ArgumentRegValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/WTF/wtf/GraphOrdering.h                 (Copyright (C) 2026 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! A minimal straight-line B3 procedure: the value arena that owns every
//! [`Value`] and hands out stable [`ValueId`]s, mirroring the pinned
//! `B3::Procedure::m_values` (`SparseCollection<Value>`) and
//! `Procedure::add`/`addValueImpl`. Blocks are straight-line only: a
//! procedure owns a list of blocks (`Procedure::addBlock` / `m_blocks`) that
//! each hold an append-ordered value list (`BasicBlock::append` sets
//! `value->owner`), with stable [`BlockId`]s, and `validate_block` checks
//! the B3Validate terminal placement rules. No branch lowering, no
//! successors/predecessors and no SSA verification yet.
//!
//! Construction validates each value like the pinned `Value` constructors
//! do (`numChildrenForKind`, `typeFor`, payload/opcode match) and then
//! constant-folds it through the representation when both children are
//! constants, mirroring the `*Constant` calls the optimizer performs.

use super::common::{
    count_leading_zeros_i32, count_leading_zeros_i64, count_trailing_zeros_i32,
    count_trailing_zeros_i64, popcount_i32, popcount_i64,
};
use super::dominators::Dominators;
use super::natural_loops::NaturalLoops;
use super::value::{
    BlockId, GraphOrder, HandleId, HeapRange, Kind, MemoryMeta, Opcode, Origin, PatchpointMeta,
    Payload, ProcedureId, Reg, Type, Value, ValueError, ValueId, VariableId, num_children_for_kind,
    type_for,
};
use super::{Const32, Const64, ConstDouble, ConstFloat};

/// Maximum number of entrypoints supported by `EntrySwitch`.
pub const MAX_ENTRYPOINTS: usize = 64;
/// Maximum number of scalar elements in a single `Type::Tuple`.
pub const MAX_TUPLE_ELEMENTS: usize = 64;
/// Maximum number of explicit cases in a single `Switch`.
pub const MAX_SWITCH_CASES: usize = 4_096;

/// The value arena and control-flow graph. Mirrors `B3::Procedure` for
/// scalar/tuple values, `Variable`s, and Jump/Branch/Switch/EntrySwitch/Return/Oops basic blocks.
#[derive(Debug)]
pub struct Procedure {
    /// Unique monotonic identity checked against minted handles and cached analyses.
    proc_id: ProcedureId,
    values: Vec<Value>,
    blocks: Vec<Vec<ValueId>>,
    /// Whether each block slot is still live in the procedure (`false`
    /// once `reset_reachability` removes a dead block, mirroring
    /// `m_blocks[i] = nullptr` while keeping live [`BlockId`]s stable).
    alive: Vec<bool>,
    /// Owning block of each value (`BasicBlock::append` sets
    /// `value->owner`); `None` while the value is only in the arena.
    owner: Vec<Option<BlockId>>,
    /// Outgoing edges of each block in explicit successor order
    /// (`BasicBlock::m_successors` as `FrequentedBlock`s without the
    /// frequency: Jump has one, Branch has taken then not-taken, Switch has
    /// case targets then fall-through, EntrySwitch has `num_entrypoints`).
    successors: Vec<Vec<BlockId>>,
    /// Incoming edges of each block, maintained incrementally by the edge
    /// setters (`BasicBlock::addPredecessor`); `recompute_predecessors`
    /// derives the same lists from the successors, like the pinned
    /// `recomputePredecessors`.
    predecessors: Vec<Vec<BlockId>>,
    /// `Procedure::m_variables`: live variables (`Some(ty)`) and deleted
    /// tombstones (`None`), preserving stable [`VariableId`] indices.
    variables: Vec<Option<Type>>,
    /// `Procedure::m_tuples`: registered tuple element type lists indexed by
    /// `Type::Tuple(idx)`.
    tuples: Vec<Vec<Type>>,
    /// `SwitchValue::m_values` side table indexed by `Payload::Switch(id)`.
    switch_cases: Vec<Vec<i64>>,
    /// `Procedure::m_numEntrypoints`: number of procedure entrypoints (`>= 1`).
    num_entrypoints: usize,
    /// Monotonic CFG version counter bumped on every block, terminal, or
    /// edge mutation and on explicit [`Procedure::invalidate_cfg`].
    cfg_epoch: u64,
    /// Cached dominator tree (`Procedure::m_dominators`), cleared
    /// automatically on every CFG mutation and by [`Procedure::invalidate_cfg`].
    dominators: Option<Dominators>,
    /// Cached natural loops (`Procedure::m_naturalLoops`), cleared
    /// automatically on every CFG mutation and by [`Procedure::invalidate_cfg`].
    natural_loops: Option<NaturalLoops>,
}

impl Default for Procedure {
    fn default() -> Procedure {
        Procedure::new()
    }
}

impl Procedure {
    pub fn new() -> Procedure {
        Procedure {
            proc_id: ProcedureId::next(),
            values: Vec::new(),
            blocks: Vec::new(),
            alive: Vec::new(),
            owner: Vec::new(),
            successors: Vec::new(),
            predecessors: Vec::new(),
            variables: Vec::new(),
            tuples: Vec::new(),
            switch_cases: Vec::new(),
            num_entrypoints: 1,
            cfg_epoch: 0,
            dominators: None,
            natural_loops: None,
        }
    }

    /// Unique identity of this procedure, carried by all handles it mints.
    pub fn id(&self) -> ProcedureId {
        self.proc_id
    }

    /// Construct a [`BlockId`] tagged with this procedure's identity.
    pub(crate) fn block_id(&self, index: u32) -> BlockId {
        BlockId::with_proc(index, self.proc_id)
    }

    /// Construct a [`ValueId`] tagged with this procedure's identity.
    pub(crate) fn value_id(&self, index: u32) -> ValueId {
        ValueId::with_proc(index, self.proc_id)
    }

    /// Monotonic CFG epoch used to detect stale external analyses after
    /// block, terminal, or edge mutations.
    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
    }

    /// `Procedure::invalidateCFG()`: drop cached CFG analyses and advance
    /// the CFG epoch so any prior analysis snapshot is marked stale.
    pub fn invalidate_cfg(&mut self) {
        self.dominators = None;
        self.natural_loops = None;
        self.cfg_epoch = self.cfg_epoch.wrapping_add(1);
    }

    /// Whether a fresh cached dominator tree is currently held by this procedure.
    pub fn has_cached_dominators(&self) -> bool {
        self.dominators
            .as_ref()
            .is_some_and(|dom| !dom.is_stale(self))
    }

    /// Whether a fresh cached natural-loop analysis is currently held by this procedure.
    pub fn has_cached_natural_loops(&self) -> bool {
        self.natural_loops
            .as_ref()
            .is_some_and(|loops| !loops.is_stale(self))
    }

    /// `Procedure::dominators()`: lazily validate the CFG, compute and
    /// cache the dominator tree if absent or invalidated, and return a
    /// shared reference to it.
    pub fn dominators(&mut self) -> Result<&Dominators, ValueError> {
        let needs_recompute = self
            .dominators
            .as_ref()
            .is_none_or(|dom| dom.is_stale(self));
        if needs_recompute {
            let computed = Dominators::compute(self)?;
            self.dominators = Some(computed);
        }
        Ok(self.dominators.as_ref().expect("dominators just computed"))
    }

    /// Compute a fresh dominator tree without mutating or caching on this
    /// procedure (mirrors `B3Validate`'s non-perturbing `Dominators(proc)`).
    pub fn compute_dominators(&self) -> Result<Dominators, ValueError> {
        Dominators::compute(self)
    }

    /// `Procedure::naturalLoops()`: lazily ensure cached dominators,
    /// compute and cache natural loops and irreducible edge information if
    /// absent or invalidated, and return a shared reference.
    pub fn natural_loops(&mut self) -> Result<&NaturalLoops, ValueError> {
        let needs_recompute = self
            .natural_loops
            .as_ref()
            .is_none_or(|loops| loops.is_stale(self));
        if needs_recompute {
            let _ = self.dominators()?;
            let dom = self.dominators.as_ref().expect("dominators just computed");
            let computed = NaturalLoops::compute(self, dom)?;
            self.natural_loops = Some(computed);
        }
        Ok(self
            .natural_loops
            .as_ref()
            .expect("natural loops just computed"))
    }

    /// Compute fresh natural loops without mutating or caching on this
    /// procedure.
    pub fn compute_natural_loops(&self) -> Result<NaturalLoops, ValueError> {
        let dom = Dominators::compute(self)?;
        NaturalLoops::compute(self, &dom)
    }

    /// Number of values in the arena.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// All values in insertion order, like `Procedure::values()`.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// Look a value up by its stable id. Returns `None` when the id is out of
    /// bounds or belongs to a different [`Procedure`].
    pub fn get_value(&self, id: ValueId) -> Option<&Value> {
        if !id.belongs_to(self.proc_id) {
            return None;
        }
        self.values.get(id.index() as usize)
    }

    /// Look a value up by its stable id.
    ///
    /// # Panics
    /// Panics if `id` is out of range for this arena. The block/value
    /// queries that must never panic use [`Procedure::get_value`] and
    /// return `ValueError::OutOfRange` instead.
    pub fn value(&self, id: ValueId) -> &Value {
        &self.values[id.index() as usize]
    }

    /// `Procedure::add`: validate, assign the next stable index (the pinned
    /// `m_index`), and store. The id is stable for the arena's lifetime.
    fn add(
        &mut self,
        kind: Kind,
        origin: Origin,
        children: Vec<ValueId>,
        payload: Payload,
    ) -> Result<ValueId, ValueError> {
        let num_args = children.len();
        num_children_for_kind(kind, num_args)?;
        let child_refs: Vec<Value> = children
            .iter()
            .map(|&id| {
                self.get_value(id).cloned().ok_or(ValueError::OutOfRange {
                    id: HandleId::Value(id),
                })
            })
            .collect::<Result<_, _>>()?;
        let ty = type_for(kind, &child_refs, payload)?;
        let id = self.value_id(self.values.len() as u32);
        self.values
            .push(Value::new(id.index(), kind, ty, origin, children, payload));
        self.owner.push(None);
        Ok(id)
    }

    /// `Procedure::addBlock`: a new empty block at the next index, like
    /// the pinned `m_blocks` growth (`BasicBlock(m_blocks.size(), ...)`).
    /// Returns its stable id.
    pub fn append_block(&mut self) -> BlockId {
        let id = self.block_id(self.blocks.len() as u32);
        self.blocks.push(Vec::new());
        self.alive.push(true);
        self.successors.push(Vec::new());
        self.predecessors.push(Vec::new());
        self.invalidate_cfg();
        id
    }

    /// Number of block slots (including any dead blocks cleared by
    /// [`Procedure::reset_reachability`]), like `Procedure::size()`.
    pub fn block_len(&self) -> usize {
        self.blocks.len()
    }

    /// Number of currently live blocks in the procedure.
    pub fn live_block_count(&self) -> usize {
        self.alive.iter().filter(|&&a| a).count()
    }

    /// Whether `block` is an in-bounds, live block in this procedure
    /// (`false` for foreign, out-of-range, or removed ids).
    pub fn is_block_live(&self, block: BlockId) -> bool {
        if !block.belongs_to(self.proc_id) {
            return false;
        }
        self.alive
            .get(block.index() as usize)
            .copied()
            .unwrap_or(false)
    }

    /// All live block ids in stable insertion order, like iterating
    /// `Procedure` (skips dead blocks cleared by `reset_reachability`).
    pub fn blocks(&self) -> impl Iterator<Item = BlockId> + '_ {
        let pid = self.proc_id;
        self.alive
            .iter()
            .enumerate()
            .filter_map(move |(i, &alive)| alive.then_some(BlockId::with_proc(i as u32, pid)))
    }

    /// The values of a block in append order, like `BasicBlock::values()`.
    /// Returns `None` when the block id is foreign, out of bounds, or removed.
    pub fn get_block_values(&self, block: BlockId) -> Option<&[ValueId]> {
        if !self.is_block_live(block) {
            return None;
        }
        self.blocks.get(block.index() as usize).map(Vec::as_slice)
    }

    /// The values of a block in append order, like `BasicBlock::values()`.
    ///
    /// # Panics
    /// Panics if `block` is out of range for this procedure; use
    /// [`Procedure::get_block_values`] when the id may be invalid.
    pub fn block_values(&self, block: BlockId) -> &[ValueId] {
        &self.blocks[block.index() as usize]
    }

    /// The owning block of a value, like `Value::owner()`. Returns `None`
    /// while the value is only in the arena or when the id is foreign/out of bounds.
    pub fn owner_of(&self, value: ValueId) -> Option<BlockId> {
        if !value.belongs_to(self.proc_id) {
            return None;
        }
        self.owner.get(value.index() as usize).copied().flatten()
    }

    /// Explicit membership check: is `value` appended to `block`?
    pub fn contains(&self, block: BlockId, value: ValueId) -> bool {
        self.is_block_live(block) && self.owner_of(value) == Some(block)
    }

    /// `BasicBlock::append`: append a value to a block and take ownership
    /// (`value->owner = this`). Rejects duplicate ownership and any handle
    /// that does not belong to a live block in this procedure, without
    /// mutating state.
    pub fn append_to_block(&mut self, block: BlockId, value: ValueId) -> Result<(), ValueError> {
        self.check_block(block)?;
        if !value.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        }
        let Some(owner_slot) = self.owner.get_mut(value.index() as usize) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        match *owner_slot {
            Some(owner) if owner != block => {
                return Err(ValueError::DuplicateOwner { value });
            }
            Some(_) => return Ok(()), // already in this block: idempotent
            None => {}
        }
        self.blocks[block.index() as usize].push(value);
        *owner_slot = Some(block);
        self.invalidate_cfg();
        Ok(())
    }

    /// Insert an unowned `value` at the head (index 0) of `block` (used for
    /// inserting `Phi`s during SSA repair).
    pub fn prepend_to_block(&mut self, block: BlockId, value: ValueId) -> Result<(), ValueError> {
        self.check_block(block)?;
        if !value.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        }
        let Some(&owner) = self.owner.get(value.index() as usize) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        if owner.is_some() {
            return Err(ValueError::DuplicateOwner { value });
        }
        self.blocks[block.index() as usize].insert(0, value);
        self.owner[value.index() as usize] = Some(block);
        self.invalidate_cfg();
        Ok(())
    }

    /// `BasicBlock::replaceLast`: replace the last value of `block` (for
    /// example rewriting a `Branch` terminal to a `Jump` or `Return`),
    /// returning the replaced value id. Rejects out-of-range/foreign handles,
    /// empty blocks, and values already owned by another block without
    /// mutating state.
    pub fn replace_last_in_block(
        &mut self,
        block: BlockId,
        replacement: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.check_block(block)?;
        let idx = block.index() as usize;
        let Some(&old_last) = self.blocks[idx].last() else {
            return Err(ValueError::BadTerminalPlacement {
                block,
                detail: "cannot replace last value of an empty block",
            });
        };
        if !replacement.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(replacement),
            });
        }
        let Some(&owner) = self.owner.get(replacement.index() as usize) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(replacement),
            });
        };
        if let Some(existing_owner) = owner {
            if existing_owner != block {
                return Err(ValueError::DuplicateOwner { value: replacement });
            }
            if replacement != old_last {
                return Err(ValueError::DuplicateOwner { value: replacement });
            }
            // Replacing the last value with itself is a no-op.
            return Ok(old_last);
        }
        if let Some(slot) = self.blocks[idx].last_mut() {
            *slot = replacement;
        }
        self.owner[old_last.index() as usize] = None;
        self.owner[replacement.index() as usize] = Some(block);
        self.invalidate_cfg();
        Ok(old_last)
    }

    /// The outgoing edges of a block in explicit successor order, like
    /// `BasicBlock::successors()`: one entry for a `Jump`, taken then
    /// not-taken for a `Branch`. Returns `None` for a foreign, out-of-bounds,
    /// or removed id.
    pub fn successors_of(&self, block: BlockId) -> Option<&[BlockId]> {
        if !self.is_block_live(block) {
            return None;
        }
        self.successors
            .get(block.index() as usize)
            .map(Vec::as_slice)
    }

    /// The incoming edges of a block, like `BasicBlock::predecessors()`.
    /// Returns `None` for a foreign, out-of-bounds, or removed id.
    pub fn predecessors_of(&self, block: BlockId) -> Option<&[BlockId]> {
        if !self.is_block_live(block) {
            return None;
        }
        self.predecessors
            .get(block.index() as usize)
            .map(Vec::as_slice)
    }

    /// Check a block id is in range and live (bounds-only, like the other
    /// handle checks). Shared prelude of the edge setters.
    fn check_block(&self, block: BlockId) -> Result<(), ValueError> {
        if self.is_block_live(block) {
            Ok(())
        } else {
            Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            })
        }
    }

    /// `BasicBlock::setSuccessors(FrequentedBlock)`: the block's terminal
    /// is a `Jump` to `target`. Replaces any existing edges, updates the
    /// predecessor lists, and rejects an out-of-range or removed target
    /// without mutating state.
    pub fn set_jump(&mut self, block: BlockId, target: BlockId) -> Result<(), ValueError> {
        self.set_successors(block, &[target])
    }

    /// `BasicBlock::setSuccessors(FrequentedBlock, FrequentedBlock)`: the
    /// block's terminal is a `Branch` with `taken` as successor 0 and
    /// `not_taken` as successor 1 (the pinned `m_successors` order).
    pub fn set_branch(
        &mut self,
        block: BlockId,
        taken: BlockId,
        not_taken: BlockId,
    ) -> Result<(), ValueError> {
        self.set_successors(block, &[taken, not_taken])
    }

    /// `BasicBlock::clearSuccessors()`: disconnect all outgoing edges of
    /// `block`, update targets' predecessor lists, and invalidate CFG
    /// analyses. Rejects an out-of-range or removed block without mutating.
    pub fn clear_successors(&mut self, block: BlockId) -> Result<(), ValueError> {
        self.set_successors(block, &[])
    }

    /// `BasicBlock::replaceSuccessor(from, to)`: replace every occurrence
    /// of `from` in `block`'s successor list with `to` (preserving
    /// duplicate-edge slots like `Branch(cond, x, x)`), update
    /// predecessors, and invalidate CFG analyses when an edge changes.
    /// Rejects out-of-range or removed handles without mutating state.
    pub fn replace_successor(
        &mut self,
        block: BlockId,
        from: BlockId,
        to: BlockId,
    ) -> Result<bool, ValueError> {
        self.check_block(block)?;
        if !self.is_block_live(from) {
            return Err(ValueError::BadEdge {
                block,
                detail: "replaced successor is not a live block in this procedure",
            });
        }
        if !self.is_block_live(to) {
            return Err(ValueError::BadEdge {
                block,
                detail: "replacement successor target is not a live block in this procedure",
            });
        }
        let idx = block.index() as usize;
        let mut changed = false;
        for succ in &mut self.successors[idx] {
            if *succ == from {
                *succ = to;
                changed = true;
            }
        }
        if changed {
            if from != to {
                self.remove_predecessor(from, block);
                self.add_predecessor(to, block);
            }
            self.invalidate_cfg();
        }
        Ok(changed)
    }

    /// Shared edge setter: validates all ids first so a bad target never
    /// mutates state, then swaps the successor list, maintains the
    /// predecessor lists, and invalidates CFG analyses.
    pub fn set_successors(
        &mut self,
        block: BlockId,
        targets: &[BlockId],
    ) -> Result<(), ValueError> {
        self.check_block(block)?;
        for &target in targets {
            if !self.is_block_live(target) {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "successor target is not a block in this procedure",
                });
            }
        }
        let old = std::mem::take(&mut self.successors[block.index() as usize]);
        self.successors[block.index() as usize].extend_from_slice(targets);
        for &target in &old {
            if !targets.contains(&target) {
                self.remove_predecessor(target, block);
            }
        }
        for &target in targets {
            self.add_predecessor(target, block);
        }
        self.invalidate_cfg();
        Ok(())
    }

    /// `B3::addPredecessor`: append if not already present. No-op for
    /// out-of-bounds ids.
    fn add_predecessor(&mut self, block: BlockId, predecessor: BlockId) {
        if let Some(list) = self.predecessors.get_mut(block.index() as usize)
            && !list.contains(&predecessor)
        {
            list.push(predecessor);
        }
    }

    /// `B3::removePredecessor`: remove if present. No-op for out-of-bounds
    /// ids.
    fn remove_predecessor(&mut self, block: BlockId, predecessor: BlockId) {
        if let Some(list) = self.predecessors.get_mut(block.index() as usize) {
            list.retain(|&p| p != predecessor);
        }
    }

    /// Iterative traversal from the given `roots`, matching the pinned
    /// `WTF::appendNodeOrderFromRoots` in `Source/WTF/wtf/GraphOrdering.h`:
    /// an explicit worklist stack with pre/post frames and zero recursion.
    /// Validates that every root is a live block in this procedure before
    /// mutating `visited`.
    ///
    /// Successors are pushed in forward order so the LIFO stack pops the
    /// last successor first, matching pinned `GraphOrdering.h` (which makes
    /// reverse postorder visit `taken` before `not_taken`).
    pub fn blocks_in_order_from_roots(
        &self,
        roots: &[BlockId],
        order: GraphOrder,
        visited: &mut Vec<bool>,
    ) -> Result<Vec<BlockId>, ValueError> {
        for &root in roots {
            self.check_block(root)?;
        }
        Ok(self.blocks_in_order_from_roots_unchecked(roots, order, visited))
    }

    fn blocks_in_order_from_roots_unchecked(
        &self,
        roots: &[BlockId],
        order: GraphOrder,
        visited: &mut Vec<bool>,
    ) -> Vec<BlockId> {
        #[derive(Clone, Copy)]
        enum WalkFrame {
            Pre(usize),
            Post(usize),
        }

        let n = self.blocks.len();
        if visited.len() < n {
            visited.resize(n, false);
        }
        let mut out = Vec::new();
        let mut stack: Vec<WalkFrame> = Vec::with_capacity(roots.len());
        for &root in roots {
            let idx = root.index() as usize;
            if idx < n && self.alive[idx] {
                stack.push(WalkFrame::Pre(idx));
            }
        }
        while let Some(frame) = stack.pop() {
            match frame {
                WalkFrame::Post(idx) => {
                    out.push(self.block_id(idx as u32));
                }
                WalkFrame::Pre(idx) => {
                    if idx >= n || !self.alive[idx] || visited[idx] {
                        continue;
                    }
                    visited[idx] = true;
                    match order {
                        GraphOrder::PreOrder => out.push(self.block_id(idx as u32)),
                        GraphOrder::PostOrder => stack.push(WalkFrame::Post(idx)),
                    }
                    // Pinned GraphOrdering.h pushes successors in forward
                    // list order and pops from the end, so PostOrder emits
                    // the last successor first and ReversePostOrder visits
                    // successor 0 (Branch taken) before successor 1.
                    for &succ in &self.successors[idx] {
                        let sidx = succ.index() as usize;
                        if sidx < n && self.alive[sidx] && !visited[sidx] {
                            stack.push(WalkFrame::Pre(sidx));
                        }
                    }
                }
            }
        }
        out
    }

    /// Iterative traversal from the root block (block 0, the pinned
    /// `CFG::root()` = `m_proc[0]`), like the pinned
    /// `WTF::appendNodeOrderFromRoots` in `wtf/GraphOrdering.h`: an
    /// explicit stack with pre/post frames, never a recursive walk.
    /// Out-of-range or removed successor ids are skipped (bounded), so a
    /// broken edge cannot derail or overflow the traversal.
    ///
    /// `order` selects pre-order (`PreOrder`) or post-order (`PostOrder`);
    /// the caller-owned `visited` is set for every appended block and may
    /// be reused across calls. Returns the blocks in traversal order.
    pub fn blocks_in_order(&self, order: GraphOrder, visited: &mut Vec<bool>) -> Vec<BlockId> {
        let root = self.block_id(0);
        if self.is_block_live(root) {
            self.blocks_in_order_from_roots_unchecked(&[root], order, visited)
        } else {
            let n = self.blocks.len();
            if visited.len() < n {
                visited.resize(n, false);
            }
            Vec::new()
        }
    }

    /// `Procedure::blocksInPreOrder()`: pre-order block list from the
    /// root, iterative (see [`Procedure::blocks_in_order`]).
    pub fn blocks_in_pre_order(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        self.blocks_in_order(GraphOrder::PreOrder, &mut visited)
    }

    /// `Procedure::blocksInPostOrder()`: post-order block list from the
    /// root, iterative.
    pub fn blocks_in_post_order(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        self.blocks_in_order(GraphOrder::PostOrder, &mut visited)
    }

    /// Reverse postorder: the post-order list reversed, the order the
    /// pinned CFG analyses iterate (`blocksInPostOrder() | views::reverse`).
    /// Iterative by construction.
    pub fn blocks_in_reverse_post_order(&self) -> Vec<BlockId> {
        let mut rpo = self.blocks_in_post_order();
        rpo.reverse();
        rpo
    }

    /// Validate every live block in the procedure (terminal placement,
    /// Jump/Branch/Return/Oops successor arity, live successor targets,
    /// and predecessor consistency) in O(V + E) time.
    pub fn validate_cfg(&self) -> Result<(), ValueError> {
        let mut derived_preds: Vec<Vec<BlockId>> = vec![Vec::new(); self.blocks.len()];
        for block in self.blocks() {
            self.validate_block_local(block)?;
            for &succ in &self.successors[block.index() as usize] {
                let preds = &mut derived_preds[succ.index() as usize];
                if preds.last() != Some(&block) {
                    preds.push(block);
                }
            }
        }
        for block in self.blocks() {
            let idx = block.index() as usize;
            let mut stored = self.predecessors[idx].clone();
            stored.sort();
            let derived = &mut derived_preds[idx];
            derived.sort();
            derived.dedup();
            if stored != *derived {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "predecessors do not match the blocks linking here",
                });
            }
        }
        Ok(())
    }

    /// Pre-order block list from the root after validating all Jump/Branch
    /// terminals and edges with [`Procedure::validate_cfg`].
    pub fn validated_blocks_in_pre_order(&self) -> Result<Vec<BlockId>, ValueError> {
        self.validate_cfg()?;
        Ok(self.blocks_in_pre_order())
    }

    /// Post-order block list from the root after validating all Jump/Branch
    /// terminals and edges with [`Procedure::validate_cfg`].
    pub fn validated_blocks_in_post_order(&self) -> Result<Vec<BlockId>, ValueError> {
        self.validate_cfg()?;
        Ok(self.blocks_in_post_order())
    }

    /// Reverse postorder from the root after validating all Jump/Branch
    /// terminals and edges with [`Procedure::validate_cfg`].
    pub fn validated_blocks_in_reverse_post_order(&self) -> Result<Vec<BlockId>, ValueError> {
        self.validate_cfg()?;
        Ok(self.blocks_in_reverse_post_order())
    }

    /// Reachable blocks in stable id order after validating all Jump/Branch
    /// terminals and edges with [`Procedure::validate_cfg`].
    pub fn validated_reachable_blocks(&self) -> Result<Vec<BlockId>, ValueError> {
        self.validate_cfg()?;
        Ok(self.reachable_blocks())
    }

    /// `B3::isBlockDead`: block 0 (the root, when live) is never dead; any
    /// other live block with no predecessors is dead, and out-of-range or
    /// removed ids are dead. Like pinned `B3::isBlockDead`, this reflects
    /// the stored predecessor list (exact for dead cycles after
    /// [`Procedure::recompute_predecessors`] or [`Procedure::reset_reachability`]);
    /// use [`Procedure::is_block_reachable`] for an exact graph reachability
    /// check without mutating predecessors.
    pub fn is_block_dead(&self, block: BlockId) -> bool {
        let idx = block.index() as usize;
        if !self.is_block_live(block) {
            return true;
        }
        if idx == 0 {
            return false;
        }
        self.predecessors[idx].is_empty()
    }

    /// Exact iterative reachability check from the root (block 0) to
    /// `block`, accurately returning `Ok(false)` for unreachable cycles even
    /// before `recompute_predecessors`. Rejects out-of-range or removed
    /// handles with `ValueError::OutOfRange`.
    pub fn is_block_reachable(&self, block: BlockId) -> Result<bool, ValueError> {
        self.check_block(block)?;
        let mut visited = vec![false; self.blocks.len()];
        let _ = self.blocks_in_order(GraphOrder::PreOrder, &mut visited);
        Ok(visited[block.index() as usize])
    }

    /// Blocks reachable from the root (block 0) over the current successor
    /// edges, in stable id order. Out-of-range or removed successors are
    /// skipped.
    pub fn reachable_blocks(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        let mut reached = self.blocks_in_order(GraphOrder::PreOrder, &mut visited);
        reached.sort();
        reached
    }

    /// Live blocks not reachable from the root (block 0), in stable id order.
    pub fn unreachable_blocks(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        let _ = self.blocks_in_order(GraphOrder::PreOrder, &mut visited);
        self.blocks()
            .filter(|&b| !visited[b.index() as usize])
            .collect()
    }

    /// `recomputePredecessors(m_blocks)`: derive every predecessor list
    /// from the successor lists, starting at block 0 (the pinned roots
    /// default). Returns the derived lists; also stored back so
    /// `predecessors_of` matches, and invalidates CFG analyses.
    pub fn recompute_predecessors(&mut self) -> Vec<Vec<BlockId>> {
        let mut derived: Vec<Vec<BlockId>> = self.blocks.iter().map(|_| Vec::new()).collect();
        // Worklist over reachable blocks; visiting each reachable block once
        // and comparing with the last entry dedups repeated edges, like the
        // pinned GraphNodeWorklist + last() trick.
        let mut visited = vec![false; self.blocks.len()];
        let mut stack: Vec<BlockId> = Vec::new();
        let root = self.block_id(0);
        if self.is_block_live(root) {
            stack.push(root);
        }
        while let Some(block) = stack.pop() {
            let idx = block.index() as usize;
            if idx >= self.blocks.len() || !self.alive[idx] || visited[idx] {
                continue;
            }
            visited[idx] = true;
            for &succ in &self.successors[idx] {
                let sidx = succ.index() as usize;
                if sidx < derived.len() && self.alive[sidx] {
                    let preds = &mut derived[sidx];
                    if preds.last() != Some(&block) {
                        preds.push(block);
                    }
                    if !visited[sidx] {
                        stack.push(succ);
                    }
                }
            }
        }
        self.predecessors.clone_from(&derived);
        self.invalidate_cfg();
        derived
    }

    /// `Procedure::resetReachability()`: recompute predecessors from the
    /// root block (block 0), turn live `Upsilon`s targeting dead `Phi`s into
    /// `Nop` (matching pinned `B3Procedure.cpp:218-238`), remove every
    /// unreachable block (detaching its values and clearing its edges while
    /// keeping live [`BlockId`] indices stable, like pinned
    /// `m_blocks[i] = nullptr`), and invalidate cached CFG analyses. Returns
    /// the removed block ids in stable id order.
    pub fn reset_reachability(&mut self) -> Vec<BlockId> {
        let _ = self.recompute_predecessors();
        let mut dead_blocks = Vec::new();
        let mut dead_phis = vec![false; self.values.len()];
        let mut has_dead_phis = false;
        for idx in 1..self.blocks.len() {
            if self.alive[idx] && self.predecessors[idx].is_empty() {
                dead_blocks.push(idx);
                for &v in &self.blocks[idx] {
                    if self
                        .get_value(v)
                        .is_some_and(|val| val.opcode() == Opcode::Phi)
                    {
                        dead_phis[v.index() as usize] = true;
                        has_dead_phis = true;
                    }
                }
            }
        }
        if dead_blocks.is_empty() {
            return Vec::new();
        }
        if has_dead_phis {
            for val in &mut self.values {
                if val.opcode() == Opcode::Upsilon
                    && let Some(phi) = val.as_upsilon_phi()
                    && dead_phis
                        .get(phi.index() as usize)
                        .copied()
                        .unwrap_or(false)
                {
                    val.replace_with_nop();
                }
            }
        }
        let mut removed = Vec::with_capacity(dead_blocks.len());
        for idx in dead_blocks {
            let block = self.block_id(idx as u32);
            for v in self.blocks[idx].drain(..) {
                if let Some(slot) = self.owner.get_mut(v.index() as usize) {
                    *slot = None;
                }
            }
            self.successors[idx].clear();
            self.predecessors[idx].clear();
            self.alive[idx] = false;
            removed.push(block);
        }
        self.invalidate_cfg();
        removed
    }

    /// Run full B3 IR validation (`validate_procedure`), checking CFG
    /// structure, value ownership, SSA dominance of uses, Phi/Upsilon rules
    /// and dominance, types, and effect boundaries.
    pub fn validate(&self) -> Result<(), ValueError> {
        super::validate::validate_procedure(self)
    }

    /// `BasicBlock::appendNonTerminal`: insert `value` immediately before the
    /// last value (the terminal) of `block`, taking ownership. Rejects empty
    /// blocks, out-of-range handles, and duplicate ownership without mutating.
    pub fn insert_before_last_in_block(
        &mut self,
        block: BlockId,
        value: ValueId,
    ) -> Result<(), ValueError> {
        self.check_block(block)?;
        let idx = block.index() as usize;
        if self.blocks[idx].is_empty() {
            return Err(ValueError::BadTerminalPlacement {
                block,
                detail: "cannot insert before last value in an empty block",
            });
        }
        if !value.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        }
        let Some(&owner) = self.owner.get(value.index() as usize) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        if owner.is_some() {
            return Err(ValueError::DuplicateOwner { value });
        }
        let pos = self.blocks[idx].len() - 1;
        self.blocks[idx].insert(pos, value);
        self.owner[value.index() as usize] = Some(block);
        self.invalidate_cfg();
        Ok(())
    }

    /// Insert an unowned `value` into `block` immediately before `anchor`.
    /// Rejects out-of-range handles, duplicate ownership, or an `anchor` not
    /// in `block` without mutating state.
    pub fn insert_before_value_in_block(
        &mut self,
        block: BlockId,
        anchor: ValueId,
        value: ValueId,
    ) -> Result<(), ValueError> {
        self.check_block(block)?;
        let idx = block.index() as usize;
        let Some(pos) = self.blocks[idx].iter().position(|&v| v == anchor) else {
            return Err(ValueError::NotInBlock {
                value: anchor,
                block,
            });
        };
        if !value.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        }
        let Some(&owner) = self.owner.get(value.index() as usize) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        if owner.is_some() {
            return Err(ValueError::DuplicateOwner { value });
        }
        self.blocks[idx].insert(pos, value);
        self.owner[value.index() as usize] = Some(block);
        self.invalidate_cfg();
        Ok(())
    }

    /// Merge a linear jump edge `from -> to` when `from` ends in `Jump(to)`,
    /// `to != from`, `to != BlockId(0)`, and `from` is `to`'s sole live
    /// predecessor. Moves all values of `to` onto `from` (replacing `from`'s
    /// `Jump`), adopts `to`'s successors, marks `to` dead, and invalidates
    /// CFG analyses. Returns `Ok(true)` if merged, `Ok(false)` if not eligible.
    pub fn merge_jump_successor(&mut self, from: BlockId, to: BlockId) -> Result<bool, ValueError> {
        self.check_block(from)?;
        self.check_block(to)?;
        if from == to || to.index() == 0 {
            return Ok(false);
        }
        let fidx = from.index() as usize;
        let tidx = to.index() as usize;
        if self.successors[fidx].as_slice() != [to] {
            return Ok(false);
        }
        if self.predecessors[tidx].as_slice() != [from] {
            return Ok(false);
        }
        let Some(&last_vid) = self.blocks[fidx].last() else {
            return Ok(false);
        };
        if self.get_value(last_vid).map(Value::opcode) != Some(Opcode::Jump) {
            return Ok(false);
        }

        // Remove `from`'s Jump terminal.
        let popped = self.blocks[fidx].pop().expect("non-empty from block");
        self.owner[popped.index() as usize] = None;

        // Move all values from `to` into `from`.
        let moved = std::mem::take(&mut self.blocks[tidx]);
        for &vid in &moved {
            self.owner[vid.index() as usize] = Some(from);
        }
        self.blocks[fidx].extend(moved);

        // Adopt `to`'s successors on `from` (rewriting any self-loop `to -> to`
        // would not happen since pred(to) == [from], and rewriting `to -> from`
        // preserves `from -> from`).
        let to_succs = std::mem::take(&mut self.successors[tidx]);
        for &s in &to_succs {
            self.remove_predecessor(s, to);
        }
        self.predecessors[tidx].clear();
        self.alive[tidx] = false;
        self.successors[fidx].clear();
        self.successors[fidx].extend_from_slice(&to_succs);
        for &s in &to_succs {
            self.add_predecessor(s, from);
        }
        self.invalidate_cfg();
        Ok(true)
    }

    /// Replace `id` in-place with `Identity(target)` while preserving its
    /// stable [`ValueId`]. Rejects out-of-range handles, self-identity, and
    /// mismatched or Void types without mutating.
    pub fn replace_with_identity(
        &mut self,
        id: ValueId,
        target: ValueId,
    ) -> Result<(), ValueError> {
        let Some(val_ty) = self.get_value(id).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(id),
            });
        };
        let Some(target_ty) = self.get_value(target).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(target),
            });
        };
        if id == target {
            return Err(ValueError::Validation {
                block: self.owner_of(id),
                value: Some(id),
                detail: "cannot replace a value with an Identity pointing to itself",
            });
        }
        if val_ty == Type::Void || val_ty != target_ty {
            return Err(ValueError::BadType {
                opcode: Opcode::Identity,
                detail: "replace_with_identity requires matching non-Void types",
            });
        }
        self.values[id.index() as usize].replace_with_identity(target);
        Ok(())
    }

    /// Replace `id` in-place with `Nop` (Void, 0 children). Invalidates CFG
    /// analyses if `id` was a terminal.
    pub fn replace_with_nop(&mut self, id: ValueId) -> Result<(), ValueError> {
        let Some(was_terminal) = self.get_value(id).map(Value::is_terminal) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(id),
            });
        };
        self.values[id.index() as usize].replace_with_nop();
        if was_terminal {
            self.invalidate_cfg();
        }
        Ok(())
    }

    /// Replace `id` in-place with a scalar constant matching its type.
    pub fn replace_with_constant(&mut self, id: ValueId, folded: Folded) -> Result<(), ValueError> {
        let Some(val_ty) = self.get_value(id).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(id),
            });
        };
        if val_ty != folded.ty() {
            return Err(ValueError::BadType {
                opcode: self.values[id.index() as usize].opcode(),
                detail: "constant replacement type does not match value type",
            });
        }
        let (opcode, payload) = match folded {
            Folded::I32(v) => (Opcode::Const32, Payload::Const32(v)),
            Folded::I64(v) => (Opcode::Const64, Payload::Const64(v)),
            Folded::F32(v) => (Opcode::ConstFloat, Payload::ConstFloat(v)),
            Folded::F64(v) => (Opcode::ConstDouble, Payload::ConstDouble(v)),
        };
        self.values[id.index() as usize].replace_with_constant_payload(opcode, payload);
        Ok(())
    }

    /// Rewrite child slot `child_index` of `id` to `new_child`, checking
    /// handle bounds and preserving the child's type.
    pub fn replace_child(
        &mut self,
        id: ValueId,
        child_index: usize,
        new_child: ValueId,
    ) -> Result<(), ValueError> {
        let Some(old_child) = self
            .get_value(id)
            .and_then(|v| v.children().get(child_index).copied())
        else {
            if self.get_value(id).is_none() {
                return Err(ValueError::OutOfRange {
                    id: HandleId::Value(id),
                });
            }
            return Err(ValueError::BadChildCount {
                opcode: self.values[id.index() as usize].opcode(),
                num_args: child_index,
            });
        };
        let Some(new_ty) = self.get_value(new_child).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(new_child),
            });
        };
        let old_ty = self.values[old_child.index() as usize].ty();
        if old_ty != new_ty {
            return Err(ValueError::BadType {
                opcode: self.values[id.index() as usize].opcode(),
                detail: "replacement child type does not match original child type",
            });
        }
        self.values[id.index() as usize].replace_child(child_index, new_child);
        Ok(())
    }

    /// Replace a non-terminal value's kind and children in-place after
    /// verifying `num_children_for_kind` and `type_for` preserve its result
    /// type (used by strength reduction such as `Mul(x, 2^k) -> Shl(x, k)`).
    pub fn replace_kind_and_children(
        &mut self,
        id: ValueId,
        kind: Kind,
        children: Vec<ValueId>,
    ) -> Result<(), ValueError> {
        let Some(val_ty) = self.get_value(id).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(id),
            });
        };
        num_children_for_kind(kind, children.len())?;
        let child_vals: Vec<Value> = children
            .iter()
            .map(|&cid| {
                self.get_value(cid).cloned().ok_or(ValueError::OutOfRange {
                    id: HandleId::Value(cid),
                })
            })
            .collect::<Result<_, _>>()?;
        let new_ty = type_for(kind, &child_vals, Payload::None)?;
        if new_ty != val_ty {
            return Err(ValueError::BadType {
                opcode: kind.opcode(),
                detail: "replacement opcode does not preserve value type",
            });
        }
        self.values[id.index() as usize].replace_kind_and_children(kind, children);
        Ok(())
    }

    /// Update a `Load` or `Store` value's pointer operand and signed 32-bit
    /// byte displacement in-place while preserving its origin, access type,
    /// mutability, heap range, fence range, and trap bit.
    pub fn update_memory_address(
        &mut self,
        id: ValueId,
        new_ptr: ValueId,
        new_offset: i32,
    ) -> Result<(), ValueError> {
        let Some(val) = self.get_value(id) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(id),
            });
        };
        let ptr_child_index = match val.opcode() {
            Opcode::Load => 0,
            Opcode::Store => 1,
            opcode => {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "update_memory_address requires Load or Store",
                });
            }
        };
        let Some(ptr_val) = self.get_value(new_ptr) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(new_ptr),
            });
        };
        if ptr_val.ty() != Type::Int64 {
            return Err(ValueError::BadType {
                opcode: val.opcode(),
                detail: "memory address pointer must have Int64 type",
            });
        }
        let slot = &mut self.values[id.index() as usize];
        slot.replace_child(ptr_child_index, new_ptr);
        slot.set_memory_offset(new_offset);
        Ok(())
    }

    /// Compact `block`'s value list by retaining only values for which `keep`
    /// returns `true`, detaching removed values (`owner = None`) and returning
    /// the count removed.
    pub fn compact_block_values(
        &mut self,
        block: BlockId,
        mut keep: impl FnMut(ValueId) -> bool,
    ) -> Result<usize, ValueError> {
        self.check_block(block)?;
        let idx = block.index() as usize;
        let old = std::mem::take(&mut self.blocks[idx]);
        let mut removed = 0usize;
        for v in old {
            if keep(v) {
                self.blocks[idx].push(v);
            } else {
                if let Some(slot) = self.owner.get_mut(v.index() as usize) {
                    *slot = None;
                }
                removed += 1;
            }
        }
        if removed > 0 {
            self.invalidate_cfg();
        }
        Ok(removed)
    }

    /// Move a non-terminal value `value` from `from_block` to immediately
    /// before the terminal of `to_block`, updating ownership and invalidating
    /// cached CFG/lowering snapshots. Rejects invalid handles, terminals, or
    /// empty `to_block` without mutating state.
    pub fn move_value_before_last_in_block(
        &mut self,
        from_block: BlockId,
        value: ValueId,
        to_block: BlockId,
    ) -> Result<(), ValueError> {
        self.check_block(from_block)?;
        self.check_block(to_block)?;
        let Some(val) = self.get_value(value) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        if val.is_terminal() {
            return Err(ValueError::BadTerminalPlacement {
                block: from_block,
                detail: "cannot move a terminal value across blocks",
            });
        }
        let from_idx = from_block.index() as usize;
        let to_idx = to_block.index() as usize;
        if self.blocks[to_idx].is_empty() {
            return Err(ValueError::BadTerminalPlacement {
                block: to_block,
                detail: "cannot insert before last value in an empty block",
            });
        }
        let Some(pos) = self.blocks[from_idx].iter().position(|&v| v == value) else {
            return Err(ValueError::NotInBlock {
                value,
                block: from_block,
            });
        };
        if from_block == to_block {
            return Ok(());
        }
        self.blocks[from_idx].remove(pos);
        let insert_pos = self.blocks[to_idx].len() - 1;
        self.blocks[to_idx].insert(insert_pos, value);
        self.owner[value.index() as usize] = Some(to_block);
        self.invalidate_cfg();
        Ok(())
    }

    /// Per-block terminal placement and outgoing edge checks shared by
    /// [`Procedure::validate_block`] and [`Procedure::validate_cfg`].
    fn validate_block_local(&self, block: BlockId) -> Result<(), ValueError> {
        let Some(values) = self.get_block_values(block) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            });
        };
        if values.is_empty() {
            return Err(ValueError::BadTerminalPlacement {
                block,
                detail: "block must be non-empty",
            });
        }
        let mut last_value_id = None;
        for (i, &v) in values.iter().enumerate() {
            // Values in a block always belong to this arena, but stay
            // panic-free even if that invariant is ever broken.
            let Some(value) = self.get_value(v) else {
                return Err(ValueError::OutOfRange {
                    id: HandleId::Value(v),
                });
            };
            let terminal = value.is_terminal();
            if i + 1 == values.len() {
                if !terminal {
                    return Err(ValueError::BadTerminalPlacement {
                        block,
                        detail: "last value must be terminal (Jump/Branch/Switch/EntrySwitch/Return/Oops)",
                    });
                }
                last_value_id = Some(v);
            } else if terminal {
                return Err(ValueError::BadTerminalPlacement {
                    block,
                    detail: "non-last value must not be terminal",
                });
            }
        }
        // Edge checks (B3Validate: `blocks.contains(successor)` and
        // predecessor consistency): every successor must be a live block of
        // this procedure, and the successor count must match the terminal's
        // arity (Jump=1, Branch=2, Switch=cases+1, EntrySwitch=num_entrypoints, Return/Oops=0).
        let Some(succs) = self.successors_of(block) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            });
        };
        for &succ in succs {
            if !self.is_block_live(succ) {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "successor target is not a block in this procedure",
                });
            }
        }
        let last_val = last_value_id.and_then(|id| self.get_value(id));
        match last_val.map(Value::opcode) {
            Some(Opcode::Branch) => {
                if succs.len() != 2 {
                    return Err(ValueError::BadEdge {
                        block,
                        detail: "Branch must have exactly 2 successors (taken, not-taken)",
                    });
                }
            }
            Some(Opcode::Jump) => {
                if succs.len() != 1 {
                    return Err(ValueError::BadEdge {
                        block,
                        detail: "Jump must have exactly 1 successor",
                    });
                }
            }
            Some(Opcode::Switch) => {
                let Some(case_vals) = last_value_id.and_then(|id| self.switch_case_values(id))
                else {
                    return Err(ValueError::BadEdge {
                        block,
                        detail: "Switch terminal missing case value table",
                    });
                };
                if succs.len() != case_vals.len() + 1 {
                    return Err(ValueError::BadEdge {
                        block,
                        detail: "Switch successor count must equal num_cases + 1 (fall-through last)",
                    });
                }
                // B3Validate.cpp:981-985: duplicate switch case values are illegal.
                let mut sorted = case_vals.to_vec();
                sorted.sort_unstable();
                if sorted.windows(2).any(|w| w[0] == w[1]) {
                    return Err(ValueError::BadEdge {
                        block,
                        detail: "Switch contains duplicate case values",
                    });
                }
            }
            Some(Opcode::EntrySwitch)
                if self.num_entrypoints == 0 || succs.len() != self.num_entrypoints =>
            {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "EntrySwitch successor count must match Procedure::num_entrypoints",
                });
            }
            Some(Opcode::Return | Opcode::Oops) | None if !succs.is_empty() => {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "Return/Oops must have 0 successors",
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// B3Validate block rules: a live block must be non-empty, only its
    /// last value may have the terminal effect (`Jump`/`Branch`/`Return`/
    /// `Oops` in this port), and no earlier value may. Edges are checked
    /// too: every successor must be a live block of this procedure, the
    /// successor count must match the terminal (one for `Jump`, two for
    /// `Branch`, zero for `Return`/`Oops`), and stored predecessors must
    /// match the live blocks linking here. Returns the first violation
    /// found, or `ValueError::OutOfRange` for an out-of-bounds or removed
    /// block id.
    pub fn validate_block(&self, block: BlockId) -> Result<(), ValueError> {
        self.validate_block_local(block)?;
        // Predecessor derivation check (B3Validate: predecessors == the set
        // of live blocks whose successors point here), bounded to this block.
        let derived: Vec<BlockId> = self
            .blocks()
            .filter(|&b| {
                self.successors_of(b)
                    .is_some_and(|s| s.contains(&block) && self.is_block_live(b))
            })
            .collect();
        let mut stored = self.predecessors_of(block).unwrap_or(&[]).to_vec();
        stored.sort();
        let mut derived_sorted = derived;
        derived_sorted.sort();
        if stored != derived_sorted {
            return Err(ValueError::BadEdge {
                block,
                detail: "predecessors do not match the blocks linking here",
            });
        }
        Ok(())
    }

    /// `proc.add<Const32Value>(origin, value)`.
    pub fn add_const32(&mut self, origin: Origin, value: i32) -> ValueId {
        self.add(
            Kind::new(Opcode::Const32),
            origin,
            Vec::new(),
            Payload::Const32(value),
        )
        .expect("Const32 construction is always valid")
    }

    /// `proc.add<Const64Value>(origin, value)`.
    pub fn add_const64(&mut self, origin: Origin, value: i64) -> ValueId {
        self.add(
            Kind::new(Opcode::Const64),
            origin,
            Vec::new(),
            Payload::Const64(value),
        )
        .expect("Const64 construction is always valid")
    }

    /// `proc.add<ConstDoubleValue>(origin, value)`.
    pub fn add_const_double(&mut self, origin: Origin, value: f64) -> ValueId {
        self.add(
            Kind::new(Opcode::ConstDouble),
            origin,
            Vec::new(),
            Payload::ConstDouble(value),
        )
        .expect("ConstDouble construction is always valid")
    }

    /// `proc.add<ConstFloatValue>(origin, value)`.
    pub fn add_const_float(&mut self, origin: Origin, value: f32) -> ValueId {
        self.add(
            Kind::new(Opcode::ConstFloat),
            origin,
            Vec::new(),
            Payload::ConstFloat(value),
        )
        .expect("ConstFloat construction is always valid")
    }

    /// `proc.add<ArgumentRegValue>(origin, reg)`: a GPR argument, typed
    /// `pointerType()` = Int64.
    pub fn add_argument_reg(&mut self, origin: Origin, reg: Reg) -> ValueId {
        self.add(
            Kind::new(Opcode::ArgumentReg),
            origin,
            Vec::new(),
            Payload::ArgumentReg(reg),
        )
        .expect("ArgumentReg construction is always valid for a GPR")
    }

    /// `proc.add<FramePointerValue>(origin)`: the symbolic frame pointer,
    /// typed `pointerType()` = Int64 with no children (pinned typeFor /
    /// B3Validate). No host address is ever materialized; the node only
    /// denotes the frame pointer value, and it never constant-folds.
    pub fn add_frame_pointer(&mut self, origin: Origin) -> ValueId {
        self.add(
            Kind::new(Opcode::FramePointer),
            origin,
            Vec::new(),
            Payload::None,
        )
        .expect("FramePointer construction is always valid")
    }

    /// `proc.add<Value>(proc, Nop, origin)`: a no-op, Void result, no
    /// children (pinned typeFor / B3Validate). It never constant-folds.
    pub fn add_nop(&mut self, origin: Origin) -> ValueId {
        self.add(Kind::new(Opcode::Nop), origin, Vec::new(), Payload::None)
            .expect("Nop construction is always valid")
    }

    /// `root->appendNew<Value>(proc, Identity, origin, child)`.
    pub fn add_identity(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Identity),
            origin,
            vec![child],
            Payload::None,
        )
    }

    /// `proc.add<Value>(kind, origin, left, right)` for the binary integer
    /// arithmetic opcodes. When both children are constants of the same
    /// type, the value is constant-folded through the representation, like
    /// the pinned optimizer calling `Const32Value::addConstant` et al. The
    /// un-folded value is appended either way (straight-line scope keeps
    /// the node), but the fold result is recorded on the value so callers
    /// can inspect it.
    pub fn add_binary(
        &mut self,
        opcode: Opcode,
        chill: bool,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        let kind = if chill {
            if !Kind::new(opcode).has_is_chill() {
                return Err(ValueError::BadType {
                    opcode,
                    detail: "chill bit on a non-Div/Mod opcode",
                });
            }
            Kind::chill(opcode)
        } else {
            Kind::new(opcode)
        };
        let id = self.add(kind, origin, vec![left, right], Payload::None)?;
        Ok(id)
    }

    /// `add_binary` for Add.
    pub fn add_add(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::Add, false, origin, left, right)
    }

    /// `add_binary` for Sub.
    pub fn add_sub(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::Sub, false, origin, left, right)
    }

    /// `add_binary` for Mul.
    pub fn add_mul(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::Mul, false, origin, left, right)
    }

    /// `chill(Div)`: chilled division folds with `chillDiv` semantics.
    pub fn add_chill_div(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::Div, true, origin, left, right)
    }

    /// `MulHigh`/`UMulHigh`: high half of the signed/unsigned product. Int-only,
    /// no chill bit (B3Validate). Folding uses the mul_high/u_mul_high
    /// constant folds (full-width intermediates).
    pub(super) fn add_mul_high(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        debug_assert!(matches!(opcode, Opcode::MulHigh | Opcode::UMulHigh));
        self.add_binary(opcode, false, origin, left, right)
    }

    pub fn add_mulhigh(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_mul_high(Opcode::MulHigh, origin, left, right)
    }

    pub fn add_umulhigh(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_mul_high(Opcode::UMulHigh, origin, left, right)
    }

    /// `UDiv`: unsigned division of the bit patterns (no chill bit —
    /// B3Validate forbids extra bits on UDiv). Construction validates types;
    /// folding uses chillUDiv semantics (zero divisor folds to 0, pinned
    /// ReduceStrength treats UDiv(x, 0) as freely replaceable).
    pub fn add_udiv(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::UDiv, false, origin, left, right)
    }

    /// `UMod`: unsigned remainder of the bit patterns (chillUMod fold).
    pub fn add_umod(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::UMod, false, origin, left, right)
    }

    /// `chill(Mod)`: chilled remainder folds with `chillMod` semantics.
    pub fn add_chill_mod(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_binary(Opcode::Mod, true, origin, left, right)
    }

    /// `root->appendNew<CheckValue>(proc, kind, origin, left, right)` for a
    /// checked arithmetic opcode (CheckAdd/CheckSub/CheckMul). The value is
    /// an overflow exit: it keeps the operand type and origin, and stays
    /// in the arena even when its constant fold succeeds (the pinned
    /// optimizer replaces the node, but this straight-line port only
    /// records the fold result).
    pub fn add_checked(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(
            opcode,
            Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul
        ) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a checked arithmetic opcode",
            });
        }
        self.add_binary(opcode, false, origin, left, right)
    }

    pub fn add_check_add(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_checked(Opcode::CheckAdd, origin, left, right)
    }

    pub fn add_check_sub(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_checked(Opcode::CheckSub, origin, left, right)
    }

    pub fn add_check_mul(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_checked(Opcode::CheckMul, origin, left, right)
    }

    /// `root->appendNew<CheckValue>(proc, Check, origin, predicate)`: the
    /// bare side-exit check. One Int predicate child (B3Validate requires an
    /// Int child(0)); result is Void and the node exits sideways
    /// (`Effects::forCheck()`). A true predicate jumps to the slow path, so
    /// an unknown (non-constant) predicate can never be folded away.
    pub fn add_check(&mut self, origin: Origin, predicate: ValueId) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Check),
            origin,
            vec![predicate],
            Payload::None,
        )
    }

    /// Integer shift/rotate opcodes (Shl/SShr/ZShr/RotR/RotL): value on the
    /// left, Int32 count on the right. The count is masked to 5/6 bits by
    /// the fold (pinned `maskConstantShiftAmount` / `& 31` / `& 63`).
    pub fn add_shift(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        value: ValueId,
        count: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(
            opcode,
            Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotR | Opcode::RotL
        ) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a shift or rotate opcode",
            });
        }
        self.add_binary(opcode, false, origin, value, count)
    }

    /// A comparison opcode (Equal .. BelowEqual): two same-typed operands,
    /// result is Int32 bool. Like the pinned `Value(Kind, Origin, left,
    /// right)` constructor with `typeFor` returning Int32.
    pub fn add_compare(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !super::value::COMPARE_OPCODES.contains(&opcode) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a comparison opcode",
            });
        }
        self.add_binary(opcode, false, origin, left, right)
    }

    /// `EqualOrUnordered`: unordered-or-equal comparison, float operands only
    /// (B3Validate requires same-typed float children), Int32 bool result.
    pub fn add_equal_or_unordered(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_compare(Opcode::EqualOrUnordered, origin, left, right)
    }

    /// `root->appendNew<Value>(proc, Select, origin, cond, true_value, false_value)`.
    /// The condition must be Int32 (bool); both arms share a non-Void type and
    /// the result type is the arm type (pinned `typeFor` returns
    /// `secondChild->type()`).
    pub fn add_select(
        &mut self,
        origin: Origin,
        cond: ValueId,
        when_true: ValueId,
        when_false: ValueId,
    ) -> Result<ValueId, ValueError> {
        let kind = Kind::new(Opcode::Select);
        self.add(
            kind,
            origin,
            vec![cond, when_true, when_false],
            Payload::None,
        )
    }

    /// Int32<->Int64 conversion opcodes: Trunc (Int64 -> Int32), ZExt32 and
    /// SExt32 (Int32 -> Int64). One child, origin preserved.
    pub fn add_conversion(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(opcode, Opcode::Trunc | Opcode::ZExt32 | Opcode::SExt32) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected an integer conversion opcode",
            });
        }
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_trunc(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_conversion(Opcode::Trunc, origin, child)
    }

    pub fn add_zext32(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_conversion(Opcode::ZExt32, origin, child)
    }

    pub fn add_sext32(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_conversion(Opcode::SExt32, origin, child)
    }

    /// Bitwise opcodes (BitAnd/BitOr/BitXor): two same-typed Int operands,
    /// origin preserved.
    pub fn add_bitwise(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(opcode, Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a bitwise opcode",
            });
        }
        self.add_binary(opcode, false, origin, left, right)
    }

    /// Clz (count leading zeros): one Int child, result keeps the Int type
    /// (pinned typeFor / B3Validate).
    pub fn add_clz(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(Kind::new(Opcode::Clz), origin, vec![child], Payload::None)
    }

    /// Ctz (count trailing zeros): local extension, not a pinned B3 opcode
    /// (pinned B3Opcode.h has only Clz). One Int child, result keeps the Int
    /// type, same validation shape as the pinned Clz case.
    pub fn add_ctz(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(Kind::new(Opcode::Ctz), origin, vec![child], Payload::None)
    }

    /// Popcount (population count): local extension, not a pinned B3 opcode
    /// (pinned B3Opcode.h has only Clz). One Int child, result keeps the Int
    /// type, same validation shape as the pinned Clz case.
    pub fn add_popcount(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Popcount),
            origin,
            vec![child],
            Payload::None,
        )
    }

    /// Neg: one numeric child, result type equals the child type (pinned
    /// typeFor / B3Validate), origin preserved.
    pub fn add_neg(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(Kind::new(Opcode::Neg), origin, vec![child], Payload::None)
    }

    /// Abs (float absolute value): one Float/Double child, result keeps the
    /// child type (pinned typeFor / B3Validate), origin preserved.
    pub fn add_abs(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(Kind::new(Opcode::Abs), origin, vec![child], Payload::None)
    }

    /// Sqrt (float square root): one Float/Double child, result keeps the
    /// child type, origin preserved.
    pub fn add_sqrt(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(Kind::new(Opcode::Sqrt), origin, vec![child], Payload::None)
    }

    /// Float rounding opcodes (Ceil/Floor/FTrunc): one Float/Double child,
    /// result keeps the child type, origin preserved.
    pub fn add_rounding(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(opcode, Opcode::Ceil | Opcode::Floor | Opcode::FTrunc) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a floating point rounding opcode",
            });
        }
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_ceil(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_rounding(Opcode::Ceil, origin, child)
    }

    pub fn add_floor(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_rounding(Opcode::Floor, origin, child)
    }

    pub fn add_ftrunc(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_rounding(Opcode::FTrunc, origin, child)
    }

    /// FMin/FMax: two Float/Double operands of the same type, result keeps
    /// the operand type (pinned typeFor / B3Validate), origin preserved.
    pub fn add_fminmax(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(opcode, Opcode::FMin | Opcode::FMax) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a floating point minimum or maximum opcode",
            });
        }
        self.add_binary(opcode, false, origin, left, right)
    }

    pub fn add_fmin(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_fminmax(Opcode::FMin, origin, left, right)
    }

    pub fn add_fmax(
        &mut self,
        origin: Origin,
        left: ValueId,
        right: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_fminmax(Opcode::FMax, origin, left, right)
    }

    /// FloatToDouble (Float -> Double) and DoubleToFloat (Double -> Float):
    /// one child of the exact pinned source type, origin preserved.
    pub fn add_float_conversion(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        if !matches!(opcode, Opcode::FloatToDouble | Opcode::DoubleToFloat) {
            return Err(ValueError::BadType {
                opcode,
                detail: "expected a floating point conversion opcode",
            });
        }
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_float_to_double(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_float_conversion(Opcode::FloatToDouble, origin, child)
    }

    pub fn add_double_to_float(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_float_conversion(Opcode::DoubleToFloat, origin, child)
    }

    /// IToD (Int32/Int64 -> Double) and IToF (Int32/Int64 -> Float): one Int
    /// child, result type pinned by B3Validate, origin preserved. The
    /// builder rejects any other opcode (pinned constructor check).
    pub fn add_int_to_float(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        // Pinned constructor checks the opcode in every build (RELEASE_ASSERT
        // analogue): only IToD/IToF may go through this specialized builder.
        if !matches!(opcode, Opcode::IToD | Opcode::IToF) {
            return Err(ValueError::BadType {
                opcode,
                detail: "add_int_to_float only accepts IToD/IToF",
            });
        }
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_itod(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_int_to_float(Opcode::IToD, origin, child)
    }

    pub fn add_itof(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_int_to_float(Opcode::IToF, origin, child)
    }

    /// BitwiseCast: reinterprets the child's bits as the paired type
    /// (Int64<->Double, Int32<->Float). The public builder validates the
    /// pairing in every build (the pinned constructor's release check
    /// analogue) and returns an error for unsupported shapes.
    pub fn add_bitwise_cast(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        let Some(child_val) = self.get_value(child) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(child),
            });
        };
        let child_ty = child_val.ty();
        let supported = matches!(
            child_ty,
            Type::Int64 | Type::Double | Type::Int32 | Type::Float
        );
        if !supported {
            return Err(ValueError::BadType {
                opcode: Opcode::BitwiseCast,
                detail: "BitwiseCast supports only Int64<->Double and Int32<->Float",
            });
        }
        self.add(
            Kind::new(Opcode::BitwiseCast),
            origin,
            vec![child],
            Payload::None,
        )
    }

    /// PurifyNaN: one Float/Double child, result keeps the child type,
    /// origin preserved. The specialized builder rejects any non-PurifyNaN
    /// opcode in every build (pinned constructor's release opcode check
    /// analogue).
    pub fn add_purify_nan(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_purify_nan_opcode(Opcode::PurifyNaN, origin, child)
    }

    pub(crate) fn add_purify_nan_opcode(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        if opcode != Opcode::PurifyNaN {
            return Err(ValueError::BadType {
                opcode,
                detail: "add_purify_nan only accepts PurifyNaN",
            });
        }
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    /// SExt8/SExt16: one Int32 child, Int32 result (pinned B3Validate),
    /// origin preserved.
    pub fn add_sext(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        debug_assert!(matches!(opcode, Opcode::SExt8 | Opcode::SExt16));
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_sext8(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_sext(Opcode::SExt8, origin, child)
    }

    pub fn add_sext16(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add_sext(Opcode::SExt16, origin, child)
    }

    /// SExt8To64/SExt16To64: one Int32 child, Int64 result (pinned B3Validate
    /// groups them with ZExt32/SExt32), origin preserved.
    pub fn add_sext_to64(
        &mut self,
        opcode: Opcode,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        debug_assert!(matches!(opcode, Opcode::SExt8To64 | Opcode::SExt16To64));
        self.add(Kind::new(opcode), origin, vec![child], Payload::None)
    }

    pub fn add_sext8_to64(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_sext_to64(Opcode::SExt8To64, origin, child)
    }

    pub fn add_sext16_to64(
        &mut self,
        origin: Origin,
        child: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add_sext_to64(Opcode::SExt16To64, origin, child)
    }

    /// `Opaque`: one non-Void child (B3Validate), result type equals the
    /// child type, origin preserved. The value is a folding barrier:
    /// `fold_binary` never looks through it.
    pub fn add_opaque(&mut self, origin: Origin, child: ValueId) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Opaque),
            origin,
            vec![child],
            Payload::None,
        )
    }

    /// `root->appendNew<Value>(proc, Depend, origin, phantom)`: an invisible
    /// dependency that blocks motion of the result's users until the phantom
    /// is computed. One Int child, result keeps the Int type (pinned
    /// typeFor / B3Validate). The pinned source forbids reasoning that Depend
    /// "really is zero", so constant folding never replaces it with 0 here —
    /// the node is preserved.
    pub fn add_depend(&mut self, origin: Origin, phantom: ValueId) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Depend),
            origin,
            vec![phantom],
            Payload::None,
        )
    }

    /// `B3::breakCriticalEdges`: for every edge `from -> to` where `from` has
    /// at least 2 successors and `to` has at least 2 predecessors, insert a
    /// dedicated split `Jump(to)` block between `from` and `to`. Invalidates
    /// CFG analyses when any edge is split.
    pub fn break_critical_edges(&mut self) -> Result<bool, ValueError> {
        self.validate_cfg()?;
        let blocks: Vec<BlockId> = self.blocks().collect();
        let mut changed = false;
        for from in blocks {
            let succs = self.successors_of(from).unwrap_or(&[]).to_vec();
            if succs.len() <= 1 {
                continue;
            }
            let origin = self
                .get_block_values(from)
                .and_then(|v| v.last())
                .map_or(Origin::NONE, |&vid| self.value(vid).origin());
            let mut new_succs = succs.clone();
            let mut from_changed = false;
            for slot in &mut new_succs {
                let to = *slot;
                let pred_count = self.predecessors_of(to).map_or(0, |p| p.len());
                if pred_count > 1 {
                    let split = self.append_block();
                    let jump = self.add_jump(origin);
                    self.append_to_block(split, jump)?;
                    self.set_jump(split, to)?;
                    *slot = split;
                    from_changed = true;
                }
            }
            if from_changed {
                self.set_successors(from, &new_succs)?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// `Procedure::addVariable(Type)`: allocate a new non-Void B3 variable
    /// with a stable [`VariableId`] tagged with this procedure's identity.
    pub fn add_variable(&mut self, ty: Type) -> Result<VariableId, ValueError> {
        if ty == Type::Void || (ty.is_tuple() && !self.is_valid_tuple(ty)) {
            return Err(ValueError::BadType {
                opcode: Opcode::Get,
                detail: "variable type must be non-Void numeric or a valid Tuple in this procedure",
            });
        }
        let id = VariableId::with_proc(self.variables.len() as u32, self.proc_id);
        self.variables.push(Some(ty));
        Ok(id)
    }

    /// Look up the type of a live variable, or `None` if foreign, out of range,
    /// or deleted.
    pub fn variable_type(&self, var: VariableId) -> Option<Type> {
        if !var.belongs_to(self.proc_id) {
            return None;
        }
        self.variables.get(var.index() as usize).copied().flatten()
    }

    pub fn is_variable_live(&self, var: VariableId) -> bool {
        self.variable_type(var).is_some()
    }

    pub fn variable_len(&self) -> usize {
        self.variables.len()
    }

    pub fn live_variable_count(&self) -> usize {
        self.variables.iter().filter(|v| v.is_some()).count()
    }

    pub fn variables(&self) -> impl Iterator<Item = VariableId> + '_ {
        let pid = self.proc_id;
        self.variables
            .iter()
            .enumerate()
            .filter_map(move |(i, slot)| slot.map(|_| VariableId::with_proc(i as u32, pid)))
    }

    /// `Procedure::deleteVariable`: mark a variable deleted (tombstone, keeping
    /// live [`VariableId`] indices stable).
    pub fn delete_variable(&mut self, var: VariableId) -> Result<(), ValueError> {
        if !self.is_variable_live(var) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Variable(var),
            });
        }
        self.variables[var.index() as usize] = None;
        Ok(())
    }

    /// `Procedure::deleteAllVariables`: clear all live variables after `fix_ssa`.
    pub fn delete_all_variables(&mut self) {
        self.variables.fill(None);
    }

    /// `proc.add<VariableValue>(Get, origin, variable)`.
    pub fn add_get(&mut self, origin: Origin, var: VariableId) -> Result<ValueId, ValueError> {
        let Some(ty) = self.variable_type(var) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Variable(var),
            });
        };
        self.add(
            Kind::new(Opcode::Get),
            origin,
            Vec::new(),
            Payload::Variable { id: var, ty },
        )
    }

    /// `proc.add<VariableValue>(Set, origin, variable, value)`.
    pub fn add_set(
        &mut self,
        origin: Origin,
        var: VariableId,
        value: ValueId,
    ) -> Result<ValueId, ValueError> {
        let Some(ty) = self.variable_type(var) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Variable(var),
            });
        };
        self.add(
            Kind::new(Opcode::Set),
            origin,
            vec![value],
            Payload::Variable { id: var, ty },
        )
    }

    /// `proc.add<MemoryValue>(Load, access_type, origin, pointer, offset, range, fence_range)`.
    pub fn add_load(
        &mut self,
        origin: Origin,
        pointer: ValueId,
        meta: MemoryMeta,
    ) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Load),
            origin,
            vec![pointer],
            Payload::Memory(meta),
        )
    }

    /// `proc.add<MemoryValue>(Store, origin, value, pointer, offset, range, fence_range)`.
    pub fn add_store(
        &mut self,
        origin: Origin,
        value: ValueId,
        pointer: ValueId,
        meta: MemoryMeta,
    ) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Store),
            origin,
            vec![value, pointer],
            Payload::Memory(meta),
        )
    }

    /// `proc.add<FenceValue>(origin, read, write)`.
    pub fn add_fence(
        &mut self,
        origin: Origin,
        read: HeapRange,
        write: HeapRange,
    ) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Fence),
            origin,
            Vec::new(),
            Payload::Fence { read, write },
        )
    }

    /// `Procedure::addTuple(Vector<Type>)`: register a non-empty flat tuple of
    /// numeric scalar types and return its [`Type::Tuple`] handle.
    pub fn add_tuple(&mut self, elements: Vec<Type>) -> Result<Type, ValueError> {
        if elements.is_empty() || elements.len() > MAX_TUPLE_ELEMENTS {
            return Err(ValueError::BadType {
                opcode: Opcode::BottomTuple,
                detail: "tuple must have between 1 and MAX_TUPLE_ELEMENTS scalar elements",
            });
        }
        if elements.iter().any(|t| !t.is_numeric()) {
            return Err(ValueError::BadType {
                opcode: Opcode::BottomTuple,
                detail: "tuple elements must all be numeric scalar types (no Void or nested Tuple)",
            });
        }
        let idx = self.tuples.len() as u32;
        self.tuples.push(elements);
        Ok(Type::Tuple(idx))
    }

    /// All registered tuple definitions (`Procedure::tuples()`).
    pub fn tuples(&self) -> &[Vec<Type>] {
        &self.tuples
    }

    /// `Procedure::isValidTuple(Type)`.
    pub fn is_valid_tuple(&self, ty: Type) -> bool {
        ty.tuple_index()
            .is_some_and(|idx| (idx as usize) < self.tuples.len())
    }

    /// `Procedure::tupleForType(Type)`.
    pub fn tuple_for_type(&self, ty: Type) -> Option<&[Type]> {
        let idx = ty.tuple_index()? as usize;
        self.tuples.get(idx).map(Vec::as_slice)
    }

    /// `Procedure::extractFromTuple(Type, unsigned)`.
    pub fn extract_from_tuple(&self, ty: Type, index: usize) -> Option<Type> {
        self.tuple_for_type(ty)?.get(index).copied()
    }

    /// `proc.add<Value>(BottomTuple, type, origin)`: childless all-zero tuple.
    pub fn add_bottom_tuple(&mut self, origin: Origin, ty: Type) -> Result<ValueId, ValueError> {
        if !self.is_valid_tuple(ty) {
            return Err(ValueError::BadType {
                opcode: Opcode::BottomTuple,
                detail: "BottomTuple requires a registered Tuple type in this procedure",
            });
        }
        self.add(
            Kind::new(Opcode::BottomTuple),
            origin,
            Vec::new(),
            Payload::BottomTuple(ty),
        )
    }

    /// `proc.add<ExtractValue>(origin, elem_ty, tuple_val, index)`.
    pub fn add_extract(
        &mut self,
        origin: Origin,
        tuple_val: ValueId,
        index: usize,
    ) -> Result<ValueId, ValueError> {
        let Some(tuple_ty) = self.get_value(tuple_val).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(tuple_val),
            });
        };
        let Some(elem_ty) = self.extract_from_tuple(tuple_ty, index) else {
            return Err(ValueError::BadType {
                opcode: Opcode::Extract,
                detail: "Extract child is not a valid Tuple or element index is out of bounds",
            });
        };
        self.add(
            Kind::new(Opcode::Extract),
            origin,
            vec![tuple_val],
            Payload::Extract {
                index: index as u32,
                ty: elem_ty,
            },
        )
    }

    /// `Procedure::numEntrypoints()`.
    pub fn num_entrypoints(&self) -> usize {
        self.num_entrypoints
    }

    /// `Procedure::setNumEntrypoints(unsigned)`: configure the number of
    /// entrypoints (`1..=MAX_ENTRYPOINTS`) and invalidate CFG analyses.
    pub fn set_num_entrypoints(&mut self, count: usize) -> Result<(), ValueError> {
        if count == 0 || count > MAX_ENTRYPOINTS {
            return Err(ValueError::BadEdge {
                block: self.block_id(0),
                detail: "num_entrypoints must be between 1 and MAX_ENTRYPOINTS",
            });
        }
        self.num_entrypoints = count;
        self.invalidate_cfg();
        Ok(())
    }

    /// `proc.add<Value>(EntrySwitch, Void, origin)`.
    pub fn add_entry_switch(&mut self, origin: Origin) -> ValueId {
        self.add(
            Kind::new(Opcode::EntrySwitch),
            origin,
            Vec::new(),
            Payload::None,
        )
        .expect("EntrySwitch construction is always valid")
    }

    /// Wire an `EntrySwitch` block's entrypoint successors in exact order
    /// `0..num_entrypoints`.
    pub fn set_entry_switch(
        &mut self,
        block: BlockId,
        targets: &[BlockId],
    ) -> Result<(), ValueError> {
        if targets.len() != self.num_entrypoints {
            return Err(ValueError::BadEdge {
                block,
                detail: "EntrySwitch target count must match Procedure::num_entrypoints",
            });
        }
        self.set_successors(block, targets)
    }

    /// `proc.add<SwitchValue>(origin, discriminant)` initialized with
    /// distinct `case_values`. Rejects non-Int discriminants, duplicate case
    /// values, or more than `MAX_SWITCH_CASES` cases.
    pub fn add_switch(
        &mut self,
        origin: Origin,
        discriminant: ValueId,
        case_values: Vec<i64>,
    ) -> Result<ValueId, ValueError> {
        if case_values.len() > MAX_SWITCH_CASES {
            return Err(ValueError::BudgetExceeded {
                pass: "add_switch",
                limit: MAX_SWITCH_CASES,
            });
        }
        let mut sorted = case_values.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|w| w[0] == w[1]) {
            return Err(ValueError::BadType {
                opcode: Opcode::Switch,
                detail: "Switch case values must be distinct",
            });
        }
        let Some(disc_ty) = self.get_value(discriminant).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(discriminant),
            });
        };
        if !disc_ty.is_int() {
            return Err(ValueError::BadType {
                opcode: Opcode::Switch,
                detail: "Switch discriminant must be Int32 or Int64",
            });
        }
        let switch_id = self.switch_cases.len() as u32;
        self.switch_cases.push(case_values);
        self.add(
            Kind::new(Opcode::Switch),
            origin,
            vec![discriminant],
            Payload::Switch(switch_id),
        )
    }

    /// Wire a `Switch` block's successors: `case_targets` (1-to-1 with
    /// `case_values`) followed by `fall_through` as the last successor.
    pub fn set_switch(
        &mut self,
        block: BlockId,
        case_targets: &[BlockId],
        fall_through: BlockId,
    ) -> Result<(), ValueError> {
        let mut targets = Vec::with_capacity(case_targets.len() + 1);
        targets.extend_from_slice(case_targets);
        targets.push(fall_through);
        self.set_successors(block, &targets)
    }

    /// Case discriminant values for a `Switch` value (`SwitchValue::caseValues`).
    pub fn switch_case_values(&self, id: ValueId) -> Option<&[i64]> {
        let sid = self.get_value(id)?.as_switch_id()? as usize;
        self.switch_cases.get(sid).map(Vec::as_slice)
    }

    /// Update the case values of an existing `Switch` value after verifying
    /// they are distinct and within `MAX_SWITCH_CASES`.
    pub fn set_switch_case_values(
        &mut self,
        id: ValueId,
        new_cases: Vec<i64>,
    ) -> Result<(), ValueError> {
        if new_cases.len() > MAX_SWITCH_CASES {
            return Err(ValueError::BudgetExceeded {
                pass: "set_switch_case_values",
                limit: MAX_SWITCH_CASES,
            });
        }
        let mut sorted = new_cases.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|w| w[0] == w[1]) {
            return Err(ValueError::BadType {
                opcode: Opcode::Switch,
                detail: "Switch case values must be distinct",
            });
        }
        let Some(sid) = self.get_value(id).and_then(Value::as_switch_id) else {
            return Err(ValueError::BadPayload {
                opcode: Opcode::Switch,
            });
        };
        self.switch_cases[sid as usize] = new_cases;
        self.invalidate_cfg();
        Ok(())
    }

    /// Explicit `(case_value, target_block)` pairs of a `Switch` block.
    pub fn switch_cases_of(&self, block: BlockId) -> Option<Vec<(i64, BlockId)>> {
        let term = *self.get_block_values(block)?.last()?;
        let cases = self.switch_case_values(term)?;
        let succs = self.successors_of(block)?;
        if succs.len() != cases.len() + 1 {
            return None;
        }
        Some(
            cases
                .iter()
                .copied()
                .zip(succs[..cases.len()].iter().copied())
                .collect(),
        )
    }

    /// Mandatory fall-through target of a `Switch` block (`SwitchValue::fallThrough`).
    pub fn switch_fall_through(&self, block: BlockId) -> Option<BlockId> {
        let term = *self.get_block_values(block)?.last()?;
        let cases = self.switch_case_values(term)?;
        let succs = self.successors_of(block)?;
        if succs.len() != cases.len() + 1 {
            return None;
        }
        succs.last().copied()
    }

    /// `proc.add<Value>(Phi, type, origin)`: SSA merge node (`readsLocalState`).
    /// Childless, non-Void result type (scalar or valid Tuple). Values are fed into it via `Upsilon`.
    pub fn add_phi(&mut self, origin: Origin, ty: Type) -> Result<ValueId, ValueError> {
        if ty.is_tuple() && !self.is_valid_tuple(ty) {
            return Err(ValueError::BadType {
                opcode: Opcode::Phi,
                detail: "Phi Tuple type is not registered in this procedure",
            });
        }
        self.add(Kind::new(Opcode::Phi), origin, Vec::new(), Payload::Phi(ty))
    }

    /// `proc.add<UpsilonValue>(origin, value, phi?)`: writes `value` into the
    /// shadow slot of `phi` (`writesLocalState`). Passing `phi = None` mirrors
    /// the pinned two-phase pattern where the `Phi` is linked later via
    /// [`Procedure::set_upsilon_phi`].
    pub fn add_upsilon(
        &mut self,
        origin: Origin,
        value: ValueId,
        phi: Option<ValueId>,
    ) -> Result<ValueId, ValueError> {
        let Some(val_ty) = self.get_value(value).map(Value::ty) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        };
        if let Some(phi_id) = phi {
            let Some(phi_val) = self.get_value(phi_id) else {
                return Err(ValueError::OutOfRange {
                    id: HandleId::Value(phi_id),
                });
            };
            if phi_val.opcode() != Opcode::Phi {
                return Err(ValueError::BadType {
                    opcode: Opcode::Upsilon,
                    detail: "Upsilon target must be a Phi",
                });
            }
            if phi_val.ty() != val_ty {
                return Err(ValueError::BadType {
                    opcode: Opcode::Upsilon,
                    detail: "Upsilon value type must match target Phi type",
                });
            }
        }
        self.add(
            Kind::new(Opcode::Upsilon),
            origin,
            vec![value],
            Payload::Upsilon(phi),
        )
    }

    /// `UpsilonValue::setPhi(phi)`: bind an existing `Upsilon` to its target
    /// `Phi`, checking handles, opcodes, and type match without mutating on error.
    pub fn set_upsilon_phi(&mut self, upsilon: ValueId, phi: ValueId) -> Result<(), ValueError> {
        let Some(up_val) = self.get_value(upsilon) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(upsilon),
            });
        };
        if up_val.opcode() != Opcode::Upsilon {
            return Err(ValueError::BadType {
                opcode: Opcode::Upsilon,
                detail: "set_upsilon_phi target value is not an Upsilon",
            });
        }
        let child_ty = self.values[up_val.child(0).index() as usize].ty();
        let Some(phi_val) = self.get_value(phi) else {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(phi),
            });
        };
        if phi_val.opcode() != Opcode::Phi {
            return Err(ValueError::BadType {
                opcode: Opcode::Upsilon,
                detail: "Upsilon target must be a Phi",
            });
        }
        if phi_val.ty() != child_ty {
            return Err(ValueError::BadType {
                opcode: Opcode::Upsilon,
                detail: "Upsilon value type must match target Phi type",
            });
        }
        self.values[upsilon.index() as usize].set_upsilon_phi(phi);
        Ok(())
    }

    /// `proc.add<PatchpointValue>(type, origin)`: stackmap/patchpoint node
    /// carrying varargs live children and explicit [`PatchpointMeta`] effects
    /// and scratch-register counts.
    pub fn add_patchpoint(
        &mut self,
        origin: Origin,
        ty: Type,
        children: Vec<ValueId>,
        meta: PatchpointMeta,
    ) -> Result<ValueId, ValueError> {
        if ty.is_tuple() && !self.is_valid_tuple(ty) {
            return Err(ValueError::BadType {
                opcode: Opcode::Patchpoint,
                detail: "Patchpoint Tuple result type is not registered in this procedure",
            });
        }
        self.add(
            Kind::new(Opcode::Patchpoint),
            origin,
            children,
            Payload::Patchpoint { ty, meta },
        )
    }

    /// `root->appendNew<Value>(proc, Jump, origin)`: the unconditional
    /// control-flow terminal. Childless, Void (pinned numChildrenForKind /
    /// typeFor), terminal effect (`constantEffectsForOpcode` sets
    /// `terminal = true`). Its target block is linked separately with
    /// [`Procedure::set_jump`]. Never folds.
    pub fn add_jump(&mut self, origin: Origin) -> ValueId {
        self.add(Kind::new(Opcode::Jump), origin, Vec::new(), Payload::None)
            .expect("Jump construction is always valid")
    }

    /// `root->appendNew<Value>(proc, Branch, origin, condition)`: the
    /// polymorphic conditional terminal "branch if not equal to zero".
    /// One Int child, Void result (pinned numChildrenForKind / typeFor),
    /// terminal effect. Its taken/not-taken targets are linked separately
    /// with [`Procedure::set_branch`]. Never folds.
    pub fn add_branch(
        &mut self,
        origin: Origin,
        condition: ValueId,
    ) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Branch),
            origin,
            vec![condition],
            Payload::None,
        )
    }

    /// `root->appendNew<Value>(proc, Return, origin, child?)`.
    pub fn add_return(
        &mut self,
        origin: Origin,
        child: Option<ValueId>,
    ) -> Result<ValueId, ValueError> {
        self.add(
            Kind::new(Opcode::Return),
            origin,
            child.into_iter().collect(),
            Payload::None,
        )
    }

    /// `proc.add<Value>(proc, Oops, origin)`: the unreachable terminal ("we
    /// will never get here"). Childless, Void result (pinned typeFor /
    /// B3Validate), terminal effect (`constantEffectsForOpcode` sets
    /// `terminal = true`), origin preserved. Never folds.
    pub fn add_oops(&mut self, origin: Origin) -> ValueId {
        self.add(Kind::new(Opcode::Oops), origin, Vec::new(), Payload::None)
            .expect("Oops construction is always valid")
    }

    /// Exercise the landed constant folds through this representation:
    /// fold a binary value whose children are both constants of the value's
    /// type. Returns `Some(folded)` when a fold applies, `None` when either
    /// child is not a constant or the fold declines (e.g. checked-style
    /// chill corner). This is the read side the optimizer would use; it
    /// does not mutate the arena.
    pub fn fold_binary(&self, id: ValueId) -> Option<Folded> {
        let value = self.value(id);
        match value.opcode() {
            Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotR | Opcode::RotL => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                // The count must be an Int32 constant (pinned
                // shlConstant et al. check hasInt32()); the shift amount
                // is masked to the value width.
                let count = match rv.payload() {
                    Payload::Const32(c) => c,
                    _ => return None,
                };
                match (lv.payload(), value.ty()) {
                    (Payload::Const32(a), Type::Int32) => {
                        let (x, c) = (Const32::new(a), Const32::new(count));
                        let folded = match value.opcode() {
                            Opcode::Shl => x.shl(Some(c)),
                            Opcode::SShr => x.s_shr(Some(c)),
                            Opcode::ZShr => x.z_shr(Some(c)),
                            Opcode::RotR => x.rot_r(Some(c)),
                            Opcode::RotL => x.rot_l(Some(c)),
                            _ => None,
                        };
                        folded.map(|v| Folded::I32(v.value()))
                    }
                    (Payload::Const64(a), Type::Int64) => {
                        let x = Const64::new(a);
                        let folded = match value.opcode() {
                            Opcode::Shl => x.shl(Some(count)),
                            Opcode::SShr => x.s_shr(Some(count)),
                            Opcode::ZShr => x.z_shr(Some(count)),
                            Opcode::RotR => x.rot_r(Some(count)),
                            Opcode::RotL => x.rot_l(Some(count)),
                            _ => None,
                        };
                        folded.map(|v| Folded::I64(v.value()))
                    }
                    _ => None,
                }
            }
            Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                match (lv.payload(), rv.payload(), value.ty()) {
                    (Payload::Const32(a), Payload::Const32(b), Type::Int32) => {
                        let (x, y) = (Const32::new(a), Const32::new(b));
                        let folded = match value.opcode() {
                            Opcode::BitAnd => x.bit_and(Some(y)),
                            Opcode::BitOr => x.bit_or(Some(y)),
                            Opcode::BitXor => x.bit_xor(Some(y)),
                            _ => None,
                        };
                        folded.map(|c| Folded::I32(c.value()))
                    }
                    (Payload::Const64(a), Payload::Const64(b), Type::Int64) => {
                        let (x, y) = (Const64::new(a), Const64::new(b));
                        let folded = match value.opcode() {
                            Opcode::BitAnd => x.bit_and(Some(y)),
                            Opcode::BitOr => x.bit_or(Some(y)),
                            Opcode::BitXor => x.bit_xor(Some(y)),
                            _ => None,
                        };
                        folded.map(|c| Folded::I64(c.value()))
                    }
                    _ => None,
                }
            }
            Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Mod
            | Opcode::UDiv
            | Opcode::UMod
            | Opcode::MulHigh
            | Opcode::UMulHigh => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                match (lv.payload(), rv.payload(), value.ty()) {
                    (Payload::Const32(a), Payload::Const32(b), Type::Int32) => {
                        let (x, y) = (Const32::new(a), Const32::new(b));
                        let folded = match value.opcode() {
                            Opcode::Add => x.add(Some(y)),
                            Opcode::Sub => x.sub(Some(y)),
                            Opcode::Mul => x.mul(Some(y)),
                            Opcode::Div if value.kind().is_chill() => x.div(Some(y)),
                            Opcode::Mod if value.kind().is_chill() => x.rem(Some(y)),
                            Opcode::UDiv => x.u_div(Some(y)),
                            Opcode::UMod => x.u_rem(Some(y)),
                            Opcode::MulHigh => x.mul_high(Some(y)),
                            Opcode::UMulHigh => x.u_mul_high(Some(y)),
                            _ => None,
                        };
                        folded.map(|c| Folded::I32(c.value()))
                    }
                    (Payload::Const64(a), Payload::Const64(b), Type::Int64) => {
                        let (x, y) = (Const64::new(a), Const64::new(b));
                        let folded = match value.opcode() {
                            Opcode::Add => x.add(Some(y)),
                            Opcode::Sub => x.sub(Some(y)),
                            Opcode::Mul => x.mul(Some(y)),
                            Opcode::Div if value.kind().is_chill() => x.div(Some(y)),
                            Opcode::Mod if value.kind().is_chill() => x.rem(Some(y)),
                            Opcode::UDiv => x.u_div(Some(y)),
                            Opcode::UMod => x.u_rem(Some(y)),
                            Opcode::MulHigh => x.mul_high(Some(y)),
                            Opcode::UMulHigh => x.u_mul_high(Some(y)),
                            _ => None,
                        };
                        folded.map(|c| Folded::I64(c.value()))
                    }
                    (Payload::ConstDouble(a), Payload::ConstDouble(b), Type::Double) => {
                        let (x, y) = (ConstDouble::new(a), ConstDouble::new(b));
                        match value.opcode() {
                            Opcode::Add => x.add(Some(y)).map(|c| Folded::F64(c.value())),
                            Opcode::Sub => x.sub(Some(y)).map(|c| Folded::F64(c.value())),
                            Opcode::Mul => x.mul(Some(y)).map(|c| Folded::F64(c.value())),
                            Opcode::Div => x.div(Some(y)).map(|c| Folded::F64(c.value())),
                            _ => None,
                        }
                    }
                    (Payload::ConstFloat(a), Payload::ConstFloat(b), Type::Float) => {
                        let (x, y) = (ConstFloat::new(a), ConstFloat::new(b));
                        match value.opcode() {
                            Opcode::Add => x.add(Some(y)).map(|c| Folded::F32(c.value())),
                            Opcode::Sub => x.sub(Some(y)).map(|c| Folded::F32(c.value())),
                            Opcode::Mul => x.mul(Some(y)).map(|c| Folded::F32(c.value())),
                            Opcode::Div => x.div(Some(y)).map(|c| Folded::F32(c.value())),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            // A leaf constant folds to its own payload.
            Opcode::Const32 => match value.payload() {
                Payload::Const32(a) => Some(Folded::I32(a)),
                _ => None,
            },
            Opcode::Const64 => match value.payload() {
                Payload::Const64(a) => Some(Folded::I64(a)),
                _ => None,
            },
            Opcode::ConstDouble => match value.payload() {
                Payload::ConstDouble(a) => Some(Folded::F64(a)),
                _ => None,
            },
            Opcode::ConstFloat => match value.payload() {
                Payload::ConstFloat(a) => Some(Folded::F32(a)),
                _ => None,
            },
            Opcode::Identity => {
                // Identity(x) folds to whatever x folds to (the pinned
                // Value::foldIdentity), peeled iteratively to avoid deep
                // recursion on untrusted chains.
                let mut cur = value.child(0);
                let limit = self.values.len();
                let mut steps = 0usize;
                while let Some(v) = self.get_value(cur) {
                    if v.opcode() != Opcode::Identity {
                        return self.fold_binary(cur);
                    }
                    steps += 1;
                    if steps > limit {
                        return None;
                    }
                    cur = v.child(0);
                }
                None
            }
            // Opaque is a folding barrier: never look through it (pinned
            // ReduceStrength only collapses Opaque(Opaque(x)); the child is
            // otherwise opaque to every fold).
            Opcode::Opaque => None,
            // Depend is preserved, never folded: the pinned source forbids
            // reasoning about the fact that Depend codegens like `$0` (it
            // would unlock unsound reordering of users vs the phantom). Even a
            // constant phantom does not fold here.
            Opcode::Depend => None,
            // FramePointer and Nop are explicit non-folding: the frame
            // pointer is a symbolic register value (never a constant), and
            // Nop has no payload to fold.
            Opcode::FramePointer | Opcode::Nop => None,
            // Comparisons fold to a bool constant (Int32 0/1) through the
            // landed Const32/Const64 comparison folds, including the pinned
            // boundary shortcuts for Int32/Int64 and the unsigned Above/
            // Below family (which compare the bit patterns).
            Opcode::Equal
            | Opcode::NotEqual
            | Opcode::LessThan
            | Opcode::GreaterThan
            | Opcode::LessEqual
            | Opcode::GreaterEqual
            | Opcode::Above
            | Opcode::Below
            | Opcode::AboveEqual
            | Opcode::BelowEqual => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                // The pinned boundary shortcuts fire before the operand
                // check, so a boundary constant folds even against a
                // non-constant other operand.
                let boundary = |r: Option<bool>| r.map(|b| Folded::I32(b as i32));
                let left_ty = match lv.payload() {
                    Payload::Const32(_) => Type::Int32,
                    Payload::Const64(_) => Type::Int64,
                    Payload::ConstFloat(_) => Type::Float,
                    Payload::ConstDouble(_) => Type::Double,
                    _ => value.ty(),
                };
                match (lv.payload(), rv.payload(), left_ty) {
                    (Payload::Const64(a), _, Type::Int64) => {
                        let x = Const64::new(a);
                        let r = match value.opcode() {
                            Opcode::LessThan => x.less_than(None),
                            Opcode::GreaterThan => x.greater_than(None),
                            Opcode::LessEqual => x.less_equal(None),
                            Opcode::GreaterEqual => x.greater_equal(None),
                            Opcode::Above => x.above(None),
                            Opcode::Below => x.below(None),
                            Opcode::AboveEqual => x.above_equal(None),
                            Opcode::BelowEqual => x.below_equal(None),
                            _ => None,
                        };
                        if let Some(f) = boundary(r) {
                            return Some(f);
                        }
                        match rv.payload() {
                            Payload::Const64(b) => {
                                let y = Const64::new(b);
                                let r = match value.opcode() {
                                    Opcode::Equal => x.equal(Some(y)),
                                    Opcode::NotEqual => x.not_equal(Some(y)),
                                    Opcode::LessThan => x.less_than(Some(y)),
                                    Opcode::GreaterThan => x.greater_than(Some(y)),
                                    Opcode::LessEqual => x.less_equal(Some(y)),
                                    Opcode::GreaterEqual => x.greater_equal(Some(y)),
                                    Opcode::Above => x.above(Some(y)),
                                    Opcode::Below => x.below(Some(y)),
                                    Opcode::AboveEqual => x.above_equal(Some(y)),
                                    Opcode::BelowEqual => x.below_equal(Some(y)),
                                    _ => None,
                                };
                                r.map(|b| Folded::I32(b as i32))
                            }
                            _ => None,
                        }
                    }
                    (Payload::Const32(a), _, Type::Int32) => {
                        let _ = a;
                        let x = Const32::new(a);
                        let r = match value.opcode() {
                            Opcode::LessThan => x.less_than(None),
                            Opcode::GreaterThan => x.greater_than(None),
                            Opcode::LessEqual => x.less_equal(None),
                            Opcode::GreaterEqual => x.greater_equal(None),
                            Opcode::Above => x.above(None),
                            Opcode::Below => x.below(None),
                            Opcode::AboveEqual => x.above_equal(None),
                            Opcode::BelowEqual => x.below_equal(None),
                            _ => None,
                        };
                        if let Some(f) = boundary(r) {
                            return Some(f);
                        }
                        match rv.payload() {
                            Payload::Const32(b) => {
                                let y = Const32::new(b);
                                let r = match value.opcode() {
                                    Opcode::Equal => x.equal(Some(y)),
                                    Opcode::NotEqual => x.not_equal(Some(y)),
                                    Opcode::LessThan => x.less_than(Some(y)),
                                    Opcode::GreaterThan => x.greater_than(Some(y)),
                                    Opcode::LessEqual => x.less_equal(Some(y)),
                                    Opcode::GreaterEqual => x.greater_equal(Some(y)),
                                    Opcode::Above => x.above(Some(y)),
                                    Opcode::Below => x.below(Some(y)),
                                    Opcode::AboveEqual => x.above_equal(Some(y)),
                                    Opcode::BelowEqual => x.below_equal(Some(y)),
                                    _ => None,
                                };
                                r.map(|b| Folded::I32(b as i32))
                            }
                            _ => None,
                        }
                    }
                    (Payload::ConstDouble(a), Payload::ConstDouble(b), Type::Double) => {
                        let x = ConstDouble::new(a);
                        let y = ConstDouble::new(b);
                        let r = match value.opcode() {
                            Opcode::Equal => x.equal(Some(y)),
                            Opcode::NotEqual => x.not_equal(Some(y)),
                            Opcode::LessThan => x.less_than(Some(y)),
                            Opcode::GreaterThan => x.greater_than(Some(y)),
                            Opcode::LessEqual => x.less_equal(Some(y)),
                            Opcode::GreaterEqual => x.greater_equal(Some(y)),
                            _ => None,
                        };
                        r.map(|b| Folded::I32(b as i32))
                    }
                    (Payload::ConstFloat(a), Payload::ConstFloat(b), Type::Float) => {
                        let x = ConstFloat::new(a);
                        let y = ConstFloat::new(b);
                        let r = match value.opcode() {
                            Opcode::Equal => x.equal(Some(y)),
                            Opcode::NotEqual => x.not_equal(Some(y)),
                            Opcode::LessThan => x.less_than(Some(y)),
                            Opcode::GreaterThan => x.greater_than(Some(y)),
                            Opcode::LessEqual => x.less_equal(Some(y)),
                            Opcode::GreaterEqual => x.greater_equal(Some(y)),
                            _ => None,
                        };
                        r.map(|b| Folded::I32(b as i32))
                    }
                    _ => None,
                }
            }
            // EqualOrUnordered folds two float constants conservatively via
            // the landed equalOrUnorderedConstant folds: NaN on either side
            // is true; otherwise true iff the values compare equal (so +0.0
            // == -0.0 is true, any NaN payload is true). A non-constant
            // operand never folds.
            Opcode::EqualOrUnordered => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                match (lv.payload(), rv.payload(), value.ty()) {
                    (Payload::ConstDouble(a), Payload::ConstDouble(b), Type::Int32) => {
                        ConstDouble::new(a)
                            .equal_or_unordered(Some(ConstDouble::new(b)))
                            .map(|r| Folded::I32(r as i32))
                    }
                    (Payload::ConstFloat(a), Payload::ConstFloat(b), Type::Int32) => {
                        ConstFloat::new(a)
                            .equal_or_unordered(Some(ConstFloat::new(b)))
                            .map(|r| Folded::I32(r as i32))
                    }
                    _ => None,
                }
            }
            // Select folds to the arm chosen by a known Int32 condition
            // (pinned `Select(constant, a, b) -> constant ? a : b`), and to
            // either arm when both arms are the same value. The fold returns
            // the chosen child's folded value bit-exactly.
            Opcode::Select => {
                let (cond, when_true, when_false) =
                    (value.child(0), value.child(1), value.child(2));
                if when_true == when_false {
                    return self.fold_binary(when_true);
                }
                let cv = self.value(cond);
                match cv.payload() {
                    Payload::Const32(c) => {
                        self.fold_binary(if c != 0 { when_true } else { when_false })
                    }
                    _ => None,
                }
            }
            // Conversions fold constant children (pinned ReduceStrength:
            // Trunc(int64Constant) -> (int32_t)v; ZExt32/SExt32(int32Constant)
            // -> (uint64_t)(uint32_t)v / (int64_t)v; SExt8To64/SExt16To64
            // -> static_cast<int8_t/int16_t>(v) widened to Int64).
            Opcode::Trunc
            | Opcode::ZExt32
            | Opcode::SExt32
            | Opcode::SExt8To64
            | Opcode::SExt16To64 => {
                let child = self.value(value.child(0));
                match (value.opcode(), child.payload()) {
                    (Opcode::Trunc, Payload::Const64(a)) => Some(Folded::I32(a as i32)),
                    (Opcode::ZExt32, Payload::Const32(a)) => Some(Folded::I64((a as u32) as i64)),
                    (Opcode::SExt32, Payload::Const32(a)) => Some(Folded::I64(a as i64)),
                    (Opcode::SExt8To64, Payload::Const32(a)) => {
                        Some(Folded::I64(i64::from(a as i8)))
                    }
                    (Opcode::SExt16To64, Payload::Const32(a)) => {
                        Some(Folded::I64(i64::from(a as i16)))
                    }
                    _ => None,
                }
            }
            // Clz (pinned) and the local Ctz/Popcount extensions fold a
            // constant child over the unsigned bit pattern (32 for Int32, 64
            // for Int64; zero input gives the width for Clz/Ctz, matching
            // hardware CountLeading/TrailingZeros).
            Opcode::Clz | Opcode::Ctz | Opcode::Popcount => {
                let child = self.value(value.child(0));
                match (child.payload(), value.ty()) {
                    (Payload::Const32(a), Type::Int32) => {
                        let folded = match value.opcode() {
                            Opcode::Clz => count_leading_zeros_i32(a),
                            Opcode::Ctz => count_trailing_zeros_i32(a),
                            Opcode::Popcount => popcount_i32(a),
                            _ => unreachable!(),
                        };
                        Some(Folded::I32(folded))
                    }
                    (Payload::Const64(a), Type::Int64) => {
                        let folded = match value.opcode() {
                            Opcode::Clz => count_leading_zeros_i64(a),
                            Opcode::Ctz => count_trailing_zeros_i64(a),
                            Opcode::Popcount => popcount_i64(a),
                            _ => unreachable!(),
                        };
                        Some(Folded::I64(folded))
                    }
                    _ => None,
                }
            }
            // Neg folds a constant child with the landed negConstant folds:
            // integer Neg wraps (so MIN negates to MIN), float Neg flips the
            // sign bit exactly (0.0 -> -0.0, NaN payload preserved).
            Opcode::Neg => {
                let child = self.value(value.child(0));
                match (child.payload(), value.ty()) {
                    (Payload::Const32(a), Type::Int32) => {
                        Some(Folded::I32(Const32::new(a).neg().value()))
                    }
                    (Payload::Const64(a), Type::Int64) => {
                        Some(Folded::I64(Const64::new(a).neg().value()))
                    }
                    (Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).neg().value()))
                    }
                    (Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).neg().value()))
                    }
                    _ => None,
                }
            }
            // Abs folds a constant child with the landed absConstant folds:
            // fabs clears the sign bit (-0.0 -> +0.0, NaN payload preserved,
            // -Inf -> +Inf).
            Opcode::Abs => {
                let child = self.value(value.child(0));
                match (child.payload(), value.ty()) {
                    (Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).abs().value()))
                    }
                    (Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).abs().value()))
                    }
                    _ => None,
                }
            }
            // Sqrt folds a constant child with the landed sqrtConstant folds.
            // IEEE sqrt: sqrt(-x) is NaN for x > 0, sqrt(-0) is -0, sqrt(+Inf)
            // is +Inf, sqrt(NaN) is NaN (payload quieted per hardware).
            Opcode::Sqrt => {
                let child = self.value(value.child(0));
                match (child.payload(), value.ty()) {
                    (Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).sqrt().value()))
                    }
                    (Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).sqrt().value()))
                    }
                    _ => None,
                }
            }
            // Ceil/Floor/FTrunc fold a constant child with the landed
            // ceilConstant/floorConstant/fTruncConstant folds. IEEE rules:
            // ceil(-0.0) = -0.0, floor(-0.0) = -0.0, trunc(-0.0) = -0.0;
            // NaN stays NaN (payload may be quieted by hardware).
            Opcode::Ceil | Opcode::Floor | Opcode::FTrunc => {
                let child = self.value(value.child(0));
                match (value.opcode(), child.payload(), value.ty()) {
                    (Opcode::Ceil, Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).ceil().value()))
                    }
                    (Opcode::Floor, Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).floor().value()))
                    }
                    (Opcode::FTrunc, Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).trunc().value()))
                    }
                    (Opcode::Ceil, Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).ceil().value()))
                    }
                    (Opcode::Floor, Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).floor().value()))
                    }
                    (Opcode::FTrunc, Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).trunc().value()))
                    }
                    _ => None,
                }
            }
            // FMin/FMax fold constant pairs through the landed fMin/fMax folds
            // (MathCommon.h): NaN in either operand yields a+b (a NaN);
            // opposite-signed zeros yield -0 for FMin and +0 for FMax.
            Opcode::FMin | Opcode::FMax => {
                let (left, right) = (value.child(0), value.child(1));
                let lv = self.value(left);
                let rv = self.value(right);
                match (lv.payload(), rv.payload(), value.ty()) {
                    (Payload::ConstFloat(a), Payload::ConstFloat(b), Type::Float) => {
                        let (x, y) = (ConstFloat::new(a), ConstFloat::new(b));
                        match value.opcode() {
                            Opcode::FMin => x.f_min(Some(y)).map(|c| Folded::F32(c.value())),
                            Opcode::FMax => x.f_max(Some(y)).map(|c| Folded::F32(c.value())),
                            _ => None,
                        }
                    }
                    (Payload::ConstDouble(a), Payload::ConstDouble(b), Type::Double) => {
                        let (x, y) = (ConstDouble::new(a), ConstDouble::new(b));
                        match value.opcode() {
                            Opcode::FMin => x.f_min(Some(y)).map(|c| Folded::F64(c.value())),
                            Opcode::FMax => x.f_max(Some(y)).map(|c| Folded::F64(c.value())),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            // FloatToDouble/DoubleToFloat fold a constant child through the
            // landed floatToDoubleConstant / doubleToFloatConstant folds.
            // DoubleToFloat narrows (finite overflow -> Inf, subnormal
            // underflow, NaN payload narrowed); FloatToDouble is exact.
            Opcode::FloatToDouble | Opcode::DoubleToFloat => {
                let child = self.value(value.child(0));
                match (value.opcode(), child.payload()) {
                    (Opcode::FloatToDouble, Payload::ConstFloat(a)) => {
                        Some(Folded::F64(ConstFloat::new(a).float_to_double().value()))
                    }
                    (Opcode::DoubleToFloat, Payload::ConstDouble(a)) => {
                        Some(Folded::F32(ConstDouble::new(a).double_to_float().value()))
                    }
                    _ => None,
                }
            }
            // IToD/IToF fold a constant Int child through the landed
            // iToDConstant/iToFConstant folds (static_cast to double/float).
            Opcode::IToD | Opcode::IToF => {
                let child = self.value(value.child(0));
                match (value.opcode(), child.payload()) {
                    (Opcode::IToD, Payload::Const32(a)) => {
                        Some(Folded::F64(Const32::new(a).i_to_d()))
                    }
                    (Opcode::IToD, Payload::Const64(a)) => {
                        Some(Folded::F64(Const64::new(a).i_to_d()))
                    }
                    (Opcode::IToF, Payload::Const32(a)) => {
                        Some(Folded::F32(Const32::new(a).i_to_f()))
                    }
                    (Opcode::IToF, Payload::Const64(a)) => {
                        Some(Folded::F32(Const64::new(a).i_to_f()))
                    }
                    _ => None,
                }
            }
            // BitwiseCast folds a constant child by bit reinterpretation via
            // the landed bitwiseCastConstant folds (exact payload, including
            // signed zeros and NaN payloads).
            Opcode::BitwiseCast => {
                let child = self.value(value.child(0));
                match (value.ty(), child.payload()) {
                    (Type::Double, Payload::Const64(a)) => {
                        Some(Folded::F64(f64::from_bits(a as u64)))
                    }
                    (Type::Int64, Payload::ConstDouble(a)) => Some(Folded::I64(a.to_bits() as i64)),
                    (Type::Float, Payload::Const32(a)) => {
                        Some(Folded::F32(f32::from_bits(a as u32)))
                    }
                    (Type::Int32, Payload::ConstFloat(a)) => Some(Folded::I32(a.to_bits() as i32)),
                    _ => None,
                }
            }
            // PurifyNaN folds a constant child via the landed purifyNaN folds:
            // any NaN becomes the pure NaN (PNaN 0x7ff8000000000000 for Double,
            // 0x7fc00000 for Float); other values pass through unchanged,
            // including signed zeros and infinities.
            Opcode::PurifyNaN => {
                let child = self.value(value.child(0));
                match (child.payload(), value.ty()) {
                    (Payload::ConstFloat(a), Type::Float) => {
                        Some(Folded::F32(ConstFloat::new(a).purify_nan().value()))
                    }
                    (Payload::ConstDouble(a), Type::Double) => {
                        Some(Folded::F64(ConstDouble::new(a).purify_nan().value()))
                    }
                    _ => None,
                }
            }
            // SExt8/SExt16 fold a constant Int32 child via static_cast<int8_t>
            // / static_cast<int16_t> (pinned ReduceStrength).
            Opcode::SExt8 | Opcode::SExt16 => {
                let child = self.value(value.child(0));
                match (value.opcode(), child.payload()) {
                    (Opcode::SExt8, Payload::Const32(a)) => Some(Folded::I32(a as i8 as i32)),
                    (Opcode::SExt16, Payload::Const32(a)) => Some(Folded::I32(a as i16 as i32)),
                    _ => None,
                }
            }
            // Checked arithmetic does not fold to a plain value here; see
            // fold_checked, which preserves the overflow exit. The bare
            // Check side-exit likewise never folds to a plain value.
            Opcode::Check | Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => None,
            // Terminals (Return/Oops) have no value to fold to.
            Opcode::Return | Opcode::Oops => None,
            _ => None,
        }
    }

    /// Conservative fold of a bare `Check` side-exit, following the pinned
    /// ReduceStrength: a predicate that `isLikeZero` becomes a Nop (no exit
    /// can be taken), and a predicate that `isLikeNonZero` always exits
    /// (represented here as `CheckFold::AlwaysExits`); anything else —
    /// including every unknown non-constant value — is
    /// `CheckFold::Unknown`, i.e. the check must stay.
    pub fn fold_check(&self, id: ValueId) -> Option<CheckFold> {
        let value = self.value(id);
        if value.opcode() != Opcode::Check {
            return None;
        }
        match self.value(value.child(0)).payload() {
            Payload::Const32(c) => Some(if c == 0 {
                CheckFold::NeverExits
            } else {
                CheckFold::AlwaysExits
            }),
            Payload::Const64(c) => Some(if c == 0 {
                CheckFold::NeverExits
            } else {
                CheckFold::AlwaysExits
            }),
            // Unknown non-constant predicate: conservatively keep the exit.
            _ => Some(CheckFold::Unknown),
        }
    }

    /// Fold a CheckAdd/CheckSub/CheckMul whose children are both constants,
    /// following the pinned `check*Constant` behavior: the checked fold
    /// declines (returns no value, i.e. the check must stay) on signed
    /// overflow, exactly like `CheckedInt32::hasOverflowed`. The result
    /// distinguishes the exceptional case so the overflow exit is
    /// preserved during constant folding.
    pub fn fold_checked(&self, id: ValueId) -> Option<CheckedFold> {
        let value = self.value(id);
        if !matches!(
            value.opcode(),
            Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul
        ) {
            return None;
        }
        let lv = self.value(value.child(0));
        let rv = self.value(value.child(1));
        match (lv.payload(), rv.payload(), value.ty()) {
            (Payload::Const32(a), Payload::Const32(b), Type::Int32) => {
                let (x, y) = (Const32::new(a), Const32::new(b));
                let folded = match value.opcode() {
                    Opcode::CheckAdd => x.checked_add(Some(y)),
                    Opcode::CheckSub => x.checked_sub(Some(y)),
                    Opcode::CheckMul => x.checked_mul(Some(y)),
                    _ => None,
                };
                Some(match folded {
                    Some(c) => CheckedFold::Value(Folded::I32(c.value())),
                    None => CheckedFold::Overflow,
                })
            }
            (Payload::Const64(a), Payload::Const64(b), Type::Int64) => {
                let (x, y) = (Const64::new(a), Const64::new(b));
                let folded = match value.opcode() {
                    Opcode::CheckAdd => x.checked_add(Some(y)),
                    Opcode::CheckSub => x.checked_sub(Some(y)),
                    Opcode::CheckMul => x.checked_mul(Some(y)),
                    _ => None,
                };
                Some(match folded {
                    Some(c) => CheckedFold::Value(Folded::I64(c.value())),
                    None => CheckedFold::Overflow,
                })
            }
            _ => None,
        }
    }

    /// The value a `Return` would produce when its child is constant
    /// (through `Identity` chains), if any.
    pub fn return_value(&self, id: ValueId) -> Option<Folded> {
        let value = self.value(id);
        debug_assert_eq!(value.opcode(), Opcode::Return);
        if value.num_children() == 1 {
            self.fold_binary(value.child(0))
        } else {
            None
        }
    }
}

/// A constant-folded scalar, tagged with the B3 type it folds to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Folded {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

/// The outcome of folding a checked arithmetic value: either the checked
/// constant (no overflow) or the overflow exit the check would take. This
/// is the pinned `checkAddConstant` returning nullptr on
/// `hasOverflowed()`, made explicit so the exceptional path is preserved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CheckedFold {
    Value(Folded),
    Overflow,
}

/// Conservative fold outcome for a bare `Check` side-exit (pinned
/// ReduceStrength `isLikeZero` -> Nop, `isLikeNonZero` -> always-exit
/// patchpoint; anything else is unknown and the check stays).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckFold {
    /// Predicate is like zero: the exit is never taken (pinned: Nop).
    NeverExits,
    /// Predicate is like non-zero: the exit is always taken.
    AlwaysExits,
    /// Unknown (non-constant) predicate: the side-exit must be preserved.
    Unknown,
}

impl Folded {
    pub const fn ty(self) -> Type {
        match self {
            Folded::I32(_) => Type::Int32,
            Folded::I64(_) => Type::Int64,
            Folded::F32(_) => Type::Float,
            Folded::F64(_) => Type::Double,
        }
    }
}
