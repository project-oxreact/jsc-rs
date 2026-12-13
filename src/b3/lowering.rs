// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Generate.cpp   (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/b3/B3LowerToAir.cpp (Copyright (C) 2015-2026 Apple Inc.; Copyright (C) 2014-2026 the V8 project authors)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Checked B3-to-Air lowering boundary with frozen, bijective block and value
//! mappings.
//!
//! Stops cleanly at the lowering interface: freezes reverse-postorder basic
//! blocks, immediate dominators, loop depth, dense SSA value indices,
//! `Phi`/`Upsilon` shadow slot assignments, and `Patchpoint` liveness/scratch
//! contracts without touching Air internals or emitting machine bytes.

use super::optimize::{PipelineConfig, PipelineReport, optimize_procedure};
use super::procedure::Procedure;
use super::validate::validate_procedure;
use super::value::{
    BlockId, Effects, HandleId, Kind, Opcode, Origin, Payload, ProcedureId, Type, ValueError,
    ValueId,
};

/// Dense index of a reachable block in a frozen [`LoweringPlan`] (RPO order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LowerBlockId(pub u32);

impl LowerBlockId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Dense index of a lowered SSA value in a frozen [`LoweringPlan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LowerValueId(pub u32);

impl LowerValueId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Dense shadow-slot index shared by a `Phi` and all `Upsilon`s targeting it,
/// matching B3->Air's `m_phiToTmp` contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhiSlotId(pub u32);

impl PhiSlotId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Frozen liveness and scratch-register contract for a lowered `Patchpoint`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LowerPatchpointContract {
    pub tag: u32,
    pub effects: Effects,
    pub live_children: Vec<LowerValueId>,
    pub result_type: Type,
    pub num_gp_scratch_registers: u8,
    pub num_fp_scratch_registers: u8,
}

/// One lowered B3 operation carrying frozen handles, origin, effects, and
/// optional Phi-slot / Patchpoint contracts.
#[derive(Clone, Debug, PartialEq)]
pub struct LowerOp {
    pub lower_id: LowerValueId,
    pub b3_id: ValueId,
    pub kind: Kind,
    pub ty: Type,
    pub origin: Origin,
    pub effects: Effects,
    pub children: Vec<LowerValueId>,
    pub payload: Payload,
    pub phi_slot: Option<PhiSlotId>,
    pub patchpoint: Option<LowerPatchpointContract>,
}

/// One lowered basic block in frozen reverse-postorder.
#[derive(Clone, Debug, PartialEq)]
pub struct LowerBlock {
    pub lower_id: LowerBlockId,
    pub b3_id: BlockId,
    pub idom: Option<LowerBlockId>,
    pub loop_depth: usize,
    pub is_loop_header: bool,
    pub successors: Vec<LowerBlockId>,
    pub predecessors: Vec<LowerBlockId>,
    /// For `Switch` blocks: explicit `(case_value, target_lower_block)` pairs
    /// matching successor order; empty otherwise.
    pub switch_cases: Vec<(i64, LowerBlockId)>,
    /// For `Switch` blocks: mandatory fall-through target (last successor).
    pub switch_fall_through: Option<LowerBlockId>,
    /// For `EntrySwitch` blocks: entrypoint targets in order `0..num_entrypoints`.
    pub entry_targets: Vec<LowerBlockId>,
    pub ops: Vec<LowerOp>,
}

/// Frozen lowering boundary snapshot for a verified B3 [`Procedure`].
#[derive(Clone, Debug, PartialEq)]
pub struct LoweringPlan {
    proc_id: ProcedureId,
    cfg_epoch: u64,
    b3_block_len: usize,
    b3_value_len: usize,
    is_reducible: bool,
    num_entrypoints: usize,
    tuples: Vec<Vec<Type>>,
    blocks: Vec<LowerBlock>,
    b3_to_lower_block: Vec<Option<LowerBlockId>>,
    b3_to_lower_value: Vec<Option<LowerValueId>>,
    lower_to_b3_value: Vec<ValueId>,
    lower_value_location: Vec<(LowerBlockId, usize)>,
    phi_slots: Vec<(PhiSlotId, LowerValueId, Type)>,
}

impl LoweringPlan {
    /// Validate `proc`, refresh its dominators and natural loops, and build a
    /// frozen, deterministic [`LoweringPlan`] in reverse-postorder.
    pub fn build(proc: &mut Procedure) -> Result<LoweringPlan, ValueError> {
        validate_procedure(proc)?;

        let dom = proc.dominators()?.clone();
        let loops = proc.natural_loops()?.clone();
        let rpo = proc.blocks_in_reverse_post_order();
        let b3_block_len = proc.block_len();
        let b3_value_len = proc.len();

        let mut b3_to_lower_block: Vec<Option<LowerBlockId>> = vec![None; b3_block_len];
        for (i, &b) in rpo.iter().enumerate() {
            b3_to_lower_block[b.index() as usize] = Some(LowerBlockId(i as u32));
        }

        // First assign dense LowerValueIds and PhiSlotIds deterministically in RPO + block order.
        let mut b3_to_lower_value: Vec<Option<LowerValueId>> = vec![None; b3_value_len];
        let mut lower_to_b3_value: Vec<ValueId> = Vec::new();
        let mut lower_value_location: Vec<(LowerBlockId, usize)> = Vec::new();
        let mut phi_slot_for_b3: Vec<Option<PhiSlotId>> = vec![None; b3_value_len];
        let mut phi_slots: Vec<(PhiSlotId, LowerValueId, Type)> = Vec::new();

        for (bi, &b) in rpo.iter().enumerate() {
            let lb = LowerBlockId(bi as u32);
            let vals = proc.get_block_values(b).unwrap_or(&[]);
            for (oi, &vid) in vals.iter().enumerate() {
                let lv = LowerValueId(lower_to_b3_value.len() as u32);
                b3_to_lower_value[vid.index() as usize] = Some(lv);
                lower_to_b3_value.push(vid);
                lower_value_location.push((lb, oi));
                let val = proc.value(vid);
                if matches!(val.opcode(), Opcode::Get | Opcode::Set) {
                    return Err(ValueError::UnsupportedOpcode {
                        opcode: val.opcode(),
                        detail: "Get/Set variables must be lowered by fix_ssa before lowering",
                    });
                }
                if val.opcode() == Opcode::Phi {
                    let slot = PhiSlotId(phi_slots.len() as u32);
                    phi_slot_for_b3[vid.index() as usize] = Some(slot);
                    phi_slots.push((slot, lv, val.ty()));
                }
            }
        }

        // Materialize frozen LowerBlock and LowerOp descriptors.
        let mut blocks = Vec::with_capacity(rpo.len());
        for (bi, &b) in rpo.iter().enumerate() {
            let lower_id = LowerBlockId(bi as u32);
            let idom = dom
                .idom(b)?
                .and_then(|p| b3_to_lower_block[p.index() as usize]);
            let loop_depth = loops.loop_depth(b)?;
            let is_loop_header = loops.header_of(b)?.is_some();

            let mut successors = Vec::new();
            for &s in proc.successors_of(b).unwrap_or(&[]) {
                let Some(ls) = b3_to_lower_block.get(s.index() as usize).copied().flatten() else {
                    return Err(ValueError::BadEdge {
                        block: b,
                        detail: "reachable block successor missing from lowering RPO map",
                    });
                };
                successors.push(ls);
            }

            let mut predecessors = Vec::new();
            for &p in proc.predecessors_of(b).unwrap_or(&[]) {
                if let Some(lp) = b3_to_lower_block.get(p.index() as usize).copied().flatten() {
                    predecessors.push(lp);
                }
            }

            let vals = proc.get_block_values(b).unwrap_or(&[]);
            let mut ops = Vec::with_capacity(vals.len());
            for &vid in vals {
                let val = proc.value(vid);
                let lv = b3_to_lower_value[vid.index() as usize].expect("mapped value");

                let mut children = Vec::with_capacity(val.num_children());
                for &cid in val.children() {
                    let Some(lc) = b3_to_lower_value
                        .get(cid.index() as usize)
                        .copied()
                        .flatten()
                    else {
                        return Err(ValueError::Validation {
                            block: Some(b),
                            value: Some(vid),
                            detail: "child missing from lowering value map",
                        });
                    };
                    children.push(lc);
                }

                let phi_slot = match val.opcode() {
                    Opcode::Phi => phi_slot_for_b3[vid.index() as usize],
                    Opcode::Upsilon => {
                        let Some(target_phi) = val.as_upsilon_phi() else {
                            return Err(ValueError::Validation {
                                block: Some(b),
                                value: Some(vid),
                                detail: "Upsilon missing target Phi during lowering",
                            });
                        };
                        let Some(slot) = phi_slot_for_b3
                            .get(target_phi.index() as usize)
                            .copied()
                            .flatten()
                        else {
                            return Err(ValueError::Validation {
                                block: Some(b),
                                value: Some(vid),
                                detail: "Upsilon target Phi is not in a reachable lowered block",
                            });
                        };
                        Some(slot)
                    }
                    _ => None,
                };

                let patchpoint = val.as_patchpoint().map(|meta| LowerPatchpointContract {
                    tag: meta.tag,
                    effects: meta.effects,
                    live_children: children.clone(),
                    result_type: val.ty(),
                    num_gp_scratch_registers: meta.num_gp_scratch_registers,
                    num_fp_scratch_registers: meta.num_fp_scratch_registers,
                });

                ops.push(LowerOp {
                    lower_id: lv,
                    b3_id: vid,
                    kind: val.kind(),
                    ty: val.ty(),
                    origin: val.origin(),
                    effects: val.effects(),
                    children,
                    payload: val.payload(),
                    phi_slot,
                    patchpoint,
                });
            }

            let mut switch_cases = Vec::new();
            let mut switch_fall_through = None;
            let mut entry_targets = Vec::new();
            if let Some(last_op) = ops.last() {
                match last_op.kind.opcode() {
                    Opcode::Switch => {
                        let case_vals =
                            proc.switch_case_values(last_op.b3_id)
                                .ok_or(ValueError::BadEdge {
                                    block: b,
                                    detail: "Switch missing case table during lowering",
                                })?;
                        if successors.len() != case_vals.len() + 1 {
                            return Err(ValueError::BadEdge {
                                block: b,
                                detail: "Switch successor count mismatch during lowering",
                            });
                        }
                        switch_cases = case_vals
                            .iter()
                            .copied()
                            .zip(successors[..case_vals.len()].iter().copied())
                            .collect();
                        switch_fall_through = successors.last().copied();
                    }
                    Opcode::EntrySwitch => {
                        if successors.len() != proc.num_entrypoints() {
                            return Err(ValueError::BadEdge {
                                block: b,
                                detail: "EntrySwitch target count mismatch during lowering",
                            });
                        }
                        entry_targets = successors.clone();
                    }
                    _ => {}
                }
            }

            blocks.push(LowerBlock {
                lower_id,
                b3_id: b,
                idom,
                loop_depth,
                is_loop_header,
                successors,
                predecessors,
                switch_cases,
                switch_fall_through,
                entry_targets,
                ops,
            });
        }

        let plan = LoweringPlan {
            proc_id: proc.id(),
            cfg_epoch: proc.cfg_epoch(),
            b3_block_len,
            b3_value_len,
            is_reducible: loops.is_reducible(),
            num_entrypoints: proc.num_entrypoints(),
            tuples: proc.tuples().to_vec(),
            blocks,
            b3_to_lower_block,
            b3_to_lower_value,
            lower_to_b3_value,
            lower_value_location,
            phi_slots,
        };
        plan.verify_internal_consistency()?;
        Ok(plan)
    }

    pub fn proc_id(&self) -> ProcedureId {
        self.proc_id
    }

    pub fn cfg_epoch(&self) -> u64 {
        self.cfg_epoch
    }

    pub fn is_stale(&self, proc: &Procedure) -> bool {
        self.proc_id != proc.id()
            || self.cfg_epoch != proc.cfg_epoch()
            || self.b3_block_len != proc.block_len()
            || self.b3_value_len != proc.len()
    }

    pub fn require_fresh(&self, proc: &Procedure) -> Result<(), ValueError> {
        if self.is_stale(proc) {
            return Err(ValueError::StaleAnalysis {
                expected_epoch: self.cfg_epoch,
                actual_epoch: proc.cfg_epoch(),
            });
        }
        Ok(())
    }

    pub fn is_reducible(&self) -> bool {
        self.is_reducible
    }

    pub fn num_entrypoints(&self) -> usize {
        self.num_entrypoints
    }

    pub fn tuples(&self) -> &[Vec<Type>] {
        &self.tuples
    }

    pub fn blocks(&self) -> &[LowerBlock] {
        &self.blocks
    }

    pub fn phi_slots(&self) -> &[(PhiSlotId, LowerValueId, Type)] {
        &self.phi_slots
    }

    pub fn num_lowered_values(&self) -> usize {
        self.lower_to_b3_value.len()
    }

    /// Map a B3 [`BlockId`] to its frozen [`LowerBlockId`], returning
    /// `Ok(None)` for unreachable/removed blocks and `Err(OutOfRange)` for
    /// out-of-bounds handles.
    pub fn map_block(&self, block: BlockId) -> Result<Option<LowerBlockId>, ValueError> {
        if !block.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Block(block),
            });
        }
        self.b3_to_lower_block
            .get(block.index() as usize)
            .copied()
            .ok_or(ValueError::OutOfRange {
                id: HandleId::Block(block),
            })
    }

    /// Map a B3 [`ValueId`] to its frozen [`LowerValueId`], returning
    /// `Ok(None)` for dead/orphan values and `Err(OutOfRange)` for
    /// out-of-bounds or foreign handles.
    pub fn map_value(&self, value: ValueId) -> Result<Option<LowerValueId>, ValueError> {
        if !value.belongs_to(self.proc_id) {
            return Err(ValueError::OutOfRange {
                id: HandleId::Value(value),
            });
        }
        self.b3_to_lower_value
            .get(value.index() as usize)
            .copied()
            .ok_or(ValueError::OutOfRange {
                id: HandleId::Value(value),
            })
    }

    /// Inverse block lookup: frozen [`LowerBlockId`] -> B3 [`BlockId`].
    pub fn b3_block_for(&self, lower: LowerBlockId) -> Option<BlockId> {
        self.blocks.get(lower.index()).map(|b| b.b3_id)
    }

    /// Inverse value lookup: frozen [`LowerValueId`] -> B3 [`ValueId`].
    pub fn b3_value_for(&self, lower: LowerValueId) -> Option<ValueId> {
        self.lower_to_b3_value.get(lower.index()).copied()
    }

    /// Look up a lowered operation descriptor by [`LowerValueId`].
    pub fn op(&self, lower: LowerValueId) -> Option<&LowerOp> {
        let &(lb, oi) = self.lower_value_location.get(lower.index())?;
        self.blocks.get(lb.index())?.ops.get(oi)
    }

    /// Verify internal bijective invariants across block/value maps, edge
    /// indices, child handles, and Phi/Upsilon slot agreements.
    pub fn verify_internal_consistency(&self) -> Result<(), ValueError> {
        let num_blocks = self.blocks.len();
        let num_vals = self.lower_to_b3_value.len();
        for (bi, block) in self.blocks.iter().enumerate() {
            if block.lower_id.index() != bi {
                return Err(ValueError::Validation {
                    block: Some(block.b3_id),
                    value: None,
                    detail: "lower block index mismatch",
                });
            }
            if self.b3_to_lower_block.get(block.b3_id.index() as usize)
                != Some(&Some(block.lower_id))
            {
                return Err(ValueError::Validation {
                    block: Some(block.b3_id),
                    value: None,
                    detail: "block mapping is not bijective",
                });
            }
            for &s in &block.successors {
                if s.index() >= num_blocks {
                    return Err(ValueError::BadEdge {
                        block: block.b3_id,
                        detail: "lowered successor out of range",
                    });
                }
            }
            for &p in &block.predecessors {
                if p.index() >= num_blocks {
                    return Err(ValueError::BadEdge {
                        block: block.b3_id,
                        detail: "lowered predecessor out of range",
                    });
                }
            }
            for op in &block.ops {
                if self.b3_to_lower_value.get(op.b3_id.index() as usize) != Some(&Some(op.lower_id))
                    || self.lower_to_b3_value.get(op.lower_id.index()) != Some(&op.b3_id)
                {
                    return Err(ValueError::Validation {
                        block: Some(block.b3_id),
                        value: Some(op.b3_id),
                        detail: "value mapping is not bijective",
                    });
                }
                for &c in &op.children {
                    if c.index() >= num_vals {
                        return Err(ValueError::Validation {
                            block: Some(block.b3_id),
                            value: Some(op.b3_id),
                            detail: "lowered child index out of range",
                        });
                    }
                }
                if let Some(slot) = op.phi_slot
                    && slot.index() >= self.phi_slots.len()
                {
                    return Err(ValueError::Validation {
                        block: Some(block.b3_id),
                        value: Some(op.b3_id),
                        detail: "phi slot index out of range",
                    });
                }
            }
        }
        Ok(())
    }
}

/// End-to-end pure B3 pipeline entry point: run [`optimize_procedure`] with
/// `config` (including before/after validation) and build a frozen, checked
/// [`LoweringPlan`] ready for Air lowering.
pub fn optimize_and_prepare_lowering(
    proc: &mut Procedure,
    config: PipelineConfig,
) -> Result<(PipelineReport, LoweringPlan), ValueError> {
    let report = optimize_procedure(proc, config)?;
    let plan = LoweringPlan::build(proc)?;
    Ok((report, plan))
}
