// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Validate.cpp (Copyright (C) 2015-2017 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Full B3 procedure validation, adapted from pinned `B3Validate.cpp`.
//!
//! Validates, with zero recursion over untrusted graphs:
//! - CFG integrity (`validate_cfg`: non-empty live blocks, terminal placement,
//!   Jump/Branch/Return/Oops successor arity, live targets, deduplicated
//!   predecessors matching live successors).
//! - Value ownership and placement uniqueness across live blocks.
//! - SSA dominance of all child uses (same-block earlier index or dominating
//!   predecessor block, rejecting orphan and Void children).
//! - `Phi` and `Upsilon` structural rules, type agreement, and backwards
//!   dataflow proof that every `Phi` is dominated by its `Upsilon`s on all
//!   paths from entry block 0 (`validatePhisAreDominatedByUpsilons`).
//! - Effect boundary invariants (`exits_sideways` must declare non-empty
//!   `reads`).

use super::dominators::Dominators;
use super::procedure::Procedure;
use super::value::{
    BlockId, HandleId, Opcode, Type, Value, ValueError, ValueId, num_children_for_kind, type_for,
};

/// Validate a complete B3 [`Procedure`], mirroring pinned `B3::validate`.
/// Computes dominators without mutating `proc`.
pub fn validate_procedure(proc: &Procedure) -> Result<(), ValueError> {
    proc.validate_cfg()?;

    // Verify predecessor lists are deduplicated (B3Validate.cpp:1006-1012).
    for block in proc.blocks() {
        if let Some(preds) = proc.predecessors_of(block) {
            let mut sorted = preds.to_vec();
            sorted.sort();
            let orig_len = sorted.len();
            sorted.dedup();
            if sorted.len() != orig_len {
                return Err(ValueError::BadEdge {
                    block,
                    detail: "predecessor list contains duplicate blocks",
                });
            }
        }
    }

    // Record exact placement `(block, index_in_block)` of every value in live blocks.
    let num_values = proc.len();
    let mut placement: Vec<Option<(BlockId, usize)>> = vec![None; num_values];
    for block in proc.blocks() {
        let values = proc.get_block_values(block).unwrap_or(&[]);
        for (idx, &vid) in values.iter().enumerate() {
            let vidx = vid.index() as usize;
            if vidx >= num_values {
                return Err(ValueError::OutOfRange {
                    id: HandleId::Value(vid),
                });
            }
            if placement[vidx].is_some() {
                return Err(ValueError::Validation {
                    block: Some(block),
                    value: Some(vid),
                    detail: "value appears more than once across live blocks",
                });
            }
            if proc.owner_of(vid) != Some(block) {
                return Err(ValueError::Validation {
                    block: Some(block),
                    value: Some(vid),
                    detail: "value owner does not match its containing block",
                });
            }
            placement[vidx] = Some((block, idx));
        }
    }

    // Compute dominators non-perturbingly for SSA use-dominance checks.
    let dominators = Dominators::compute(proc)?;

    for block in proc.blocks() {
        let values = proc.get_block_values(block).unwrap_or(&[]);
        for (v_idx, &vid) in values.iter().enumerate() {
            let Some(val) = proc.get_value(vid) else {
                return Err(ValueError::OutOfRange {
                    id: HandleId::Value(vid),
                });
            };

            // Verify arity and type rules on every placed value.
            num_children_for_kind(val.kind(), val.num_children())?;
            let mut child_vals: Vec<Value> = Vec::with_capacity(val.num_children());
            for &cid in val.children() {
                let Some(child) = proc.get_value(cid) else {
                    return Err(ValueError::OutOfRange {
                        id: HandleId::Value(cid),
                    });
                };
                if child.ty() == Type::Void {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "value child must not have Void type",
                    });
                }
                let Some((c_block, c_idx)) = placement[cid.index() as usize] else {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "value references an orphan child not placed in any live block",
                    });
                };
                if c_block == block {
                    if c_idx >= v_idx {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "same-block child must precede its user",
                        });
                    }
                } else if !dominators.dominates(c_block, block)? {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "child block does not dominate user block",
                    });
                }
                child_vals.push(child.clone());
            }

            let expected_ty = type_for(val.kind(), &child_vals, val.payload())?;
            if val.ty() != expected_ty {
                return Err(ValueError::Validation {
                    block: Some(block),
                    value: Some(vid),
                    detail: "value result type disagrees with type_for",
                });
            }
            if val.ty().is_tuple() && !proc.is_valid_tuple(val.ty()) {
                return Err(ValueError::Validation {
                    block: Some(block),
                    value: Some(vid),
                    detail: "value references an unregistered Tuple type",
                });
            }

            // Phi / Upsilon / Variable / Memory / Tuple / Switch validation.
            match val.opcode() {
                Opcode::BottomTuple if !proc.is_valid_tuple(val.ty()) => {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "BottomTuple references an unregistered Tuple type",
                    });
                }
                Opcode::Extract => {
                    let Some(idx) = val.as_extract_index() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Extract missing element index payload",
                        });
                    };
                    let Some(elem_ty) = proc.extract_from_tuple(child_vals[0].ty(), idx as usize)
                    else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Extract index out of bounds for child Tuple type",
                        });
                    };
                    if val.ty() != elem_ty {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Extract result type does not match Tuple element type",
                        });
                    }
                }
                Opcode::Switch => {
                    let Some(case_vals) = proc.switch_case_values(vid) else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Switch missing case value table",
                        });
                    };
                    let succs = proc.successors_of(block).unwrap_or(&[]);
                    if succs.len() != case_vals.len() + 1 {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Switch successor count does not equal num_cases + 1",
                        });
                    }
                    let mut sorted = case_vals.to_vec();
                    sorted.sort_unstable();
                    if sorted.windows(2).any(|w| w[0] == w[1]) {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Switch has duplicate case values",
                        });
                    }
                }
                Opcode::EntrySwitch
                    if proc.successors_of(block).unwrap_or(&[]).len() != proc.num_entrypoints() =>
                {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "EntrySwitch successor count does not match Procedure::num_entrypoints",
                    });
                }
                Opcode::Upsilon => {
                    let Some(phi_id) = val.as_upsilon_phi() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Upsilon must reference a target Phi",
                        });
                    };
                    let Some(phi_val) = proc.get_value(phi_id) else {
                        return Err(ValueError::OutOfRange {
                            id: HandleId::Value(phi_id),
                        });
                    };
                    if placement[phi_id.index() as usize].is_none() {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Upsilon target Phi is not placed in any live block",
                        });
                    }
                    if phi_val.opcode() != Opcode::Phi {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Upsilon target is not a Phi",
                        });
                    }
                    if child_vals[0].ty() != phi_val.ty() {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Upsilon child type does not match target Phi type",
                        });
                    }
                }
                Opcode::Phi if val.ty() == Type::Void || val.num_children() != 0 => {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "Phi must be childless and non-Void",
                    });
                }
                Opcode::Get => {
                    let Some(var) = val.as_variable() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Get must reference a VariableId",
                        });
                    };
                    let Some(var_ty) = proc.variable_type(var) else {
                        return Err(ValueError::OutOfRange {
                            id: HandleId::Variable(var),
                        });
                    };
                    if val.ty() != var_ty {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Get result type does not match variable type",
                        });
                    }
                }
                Opcode::Set => {
                    let Some(var) = val.as_variable() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Set must reference a VariableId",
                        });
                    };
                    let Some(var_ty) = proc.variable_type(var) else {
                        return Err(ValueError::OutOfRange {
                            id: HandleId::Variable(var),
                        });
                    };
                    if child_vals[0].ty() != var_ty {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Set value type does not match variable type",
                        });
                    }
                }
                Opcode::Load => {
                    let Some(meta) = val.as_memory() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Load must carry MemoryMeta payload",
                        });
                    };
                    if meta.access_type == Type::Void || val.ty() != meta.access_type {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Load result type does not match non-Void MemoryMeta access_type",
                        });
                    }
                    if child_vals[0].ty() != Type::pointer_type() {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Load pointer child must have Int64 pointer type",
                        });
                    }
                }
                Opcode::Store => {
                    let Some(meta) = val.as_memory() else {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Store must carry MemoryMeta payload",
                        });
                    };
                    if meta.access_type == Type::Void || val.ty() != Type::Void {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Store must have Void result and non-Void access_type",
                        });
                    }
                    if child_vals[0].ty() != meta.access_type {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Store value child type does not match MemoryMeta access_type",
                        });
                    }
                    if child_vals[1].ty() != Type::pointer_type() {
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(vid),
                            detail: "Store pointer child must have Int64 pointer type",
                        });
                    }
                }
                Opcode::Fence
                    if val.as_fence().is_none()
                        || val.ty() != Type::Void
                        || val.num_children() != 0 =>
                {
                    return Err(ValueError::Validation {
                        block: Some(block),
                        value: Some(vid),
                        detail: "Fence must be childless Void with Fence payload",
                    });
                }
                _ => {}
            }

            // Effect boundary check (B3Validate.cpp:1000): any value that
            // exits sideways must declare non-empty reads.
            let eff = val.effects();
            if eff.exits_sideways && eff.reads.is_empty() {
                return Err(ValueError::Validation {
                    block: Some(block),
                    value: Some(vid),
                    detail: "value exiting sideways must declare non-empty reads",
                });
            }
        }
    }

    validate_phis_are_dominated_by_upsilons(proc, &dominators)?;
    Ok(())
}

/// Iterative backwards dataflow proof matching pinned
/// `B3Validate::validatePhisAreDominatedByUpsilons`: verifies no execution
/// path from entry block 0 can reach a `Phi` without first executing an
/// `Upsilon` targeting that `Phi`.
fn validate_phis_are_dominated_by_upsilons(
    proc: &Procedure,
    dominators: &Dominators,
) -> Result<(), ValueError> {
    let n_blocks = proc.block_len();
    if n_blocks == 0 || !proc.is_block_live(proc.block_id(0)) {
        return Ok(());
    }

    // Index all reachable live Phis densely into 0..num_phis.
    let post_order = proc.blocks_in_post_order();
    let mut phi_bit: Vec<Option<usize>> = vec![None; proc.len()];
    let mut phis: Vec<ValueId> = Vec::new();
    for &block in &post_order {
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            if proc.value(vid).opcode() == Opcode::Phi {
                let bit = phis.len();
                phi_bit[vid.index() as usize] = Some(bit);
                phis.push(vid);
            }
        }
    }
    if phis.is_empty() {
        return Ok(());
    }

    let words = phis.len().div_ceil(64);
    let mut undominated_at_tail: Vec<Vec<u64>> = vec![vec![0u64; words]; n_blocks];
    let mut blocks_to_visit = vec![false; n_blocks];
    for &block in &post_order {
        blocks_to_visit[block.index() as usize] = true;
    }

    let max_rounds = post_order
        .len()
        .saturating_mul(phis.len().saturating_add(2))
        .saturating_add(4);
    let mut undom = vec![0u64; words];

    for _ in 0..max_rounds {
        let mut changed = false;
        for &block in &post_order {
            let bidx = block.index() as usize;
            if !blocks_to_visit[bidx] {
                continue;
            }
            blocks_to_visit[bidx] = false;

            undom.clone_from(&undominated_at_tail[bidx]);
            let values = proc.get_block_values(block).unwrap_or(&[]);
            // Scan backward over non-terminal values (B3Validate.cpp:1113).
            if values.len() > 1 {
                for &vid in values[..values.len() - 1].iter().rev() {
                    let val = proc.value(vid);
                    match val.opcode() {
                        Opcode::Upsilon => {
                            if let Some(phi_id) = val.as_upsilon_phi()
                                && let Some(bit) = phi_bit[phi_id.index() as usize]
                            {
                                undom[bit / 64] &= !(1u64 << (bit % 64));
                            }
                        }
                        Opcode::Phi => {
                            if let Some(bit) = phi_bit[vid.index() as usize] {
                                undom[bit / 64] |= 1u64 << (bit % 64);
                            }
                        }
                        _ => {}
                    }
                }
            }

            if bidx == 0 {
                for (w, &word) in undom.iter().enumerate() {
                    if word != 0 {
                        let bit = w * 64 + word.trailing_zeros() as usize;
                        let bad_phi = phis[bit];
                        return Err(ValueError::Validation {
                            block: Some(block),
                            value: Some(bad_phi),
                            detail: "phi is not dominated by upsilons on all paths from entry",
                        });
                    }
                }
            }

            for &pred in proc.predecessors_of(block).unwrap_or(&[]) {
                if !proc.is_block_live(pred) || !dominators.is_reachable(pred)? {
                    continue;
                }
                let pidx = pred.index() as usize;
                let mut pred_changed = false;
                for (dst, &src) in undominated_at_tail[pidx].iter_mut().zip(&undom) {
                    let before = *dst;
                    *dst |= src;
                    if *dst != before {
                        pred_changed = true;
                    }
                }
                if pred_changed {
                    blocks_to_visit[pidx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    Ok(())
}
