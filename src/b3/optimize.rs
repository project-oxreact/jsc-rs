// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Generate.cpp          (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ReduceStrength.cpp    (Copyright (C) 2008-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3EliminateDeadCode.cpp (Copyright (C) 2015-2019 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Pure B3 optimization pipeline over verified [`Procedure`] IR.
//!
//! Provides deterministic, iterative passes mirroring pinned B3:
//! - [`simplify_cfg`]: folds constant and duplicate-target `Branch`es to
//!   `Jump`, strips redundant zero-compare branch predicates, prunes
//!   unreachable blocks via `reset_reachability`, and merges linear
//!   single-predecessor jump chains.
//! - [`reduce_strength`]: peels `Identity` chains, propagates integer and
//!   floating-point constants, applies bit-exact algebraic strength
//!   reductions, folds single-value / single-bit-pattern `Phi`s, and folds
//!   newly constant `Branch`es while preserving traps, infinities, NaN
//!   payload rules, signed zero, `Opaque`, `Depend`, and `Patchpoint` liveness.
//! - [`eliminate_dead_code`]: exact iterative liveness worklist from
//!   `B3EliminateDeadCode.cpp`, keeping all `must_execute()` operations
//!   (terminals, `Check*`, effectful `Patchpoint`s) and their full transitive
//!   use/Upsilon closure.
//! - [`optimize_procedure`]: deterministic pipeline driver with configurable
//!   opt level (`0..=2`), before/after full validation, and explicit
//!   [`PipelineReport`].

use super::cse::eliminate_common_subexpressions_with_budget;
use super::dse::eliminate_dead_stores_with_budget;
use super::licm::hoist_loop_invariant_values_with_budget;
use super::procedure::{CheckFold, CheckedFold, Folded, Procedure};
use super::ssa::fix_ssa;
use super::validate::validate_procedure;
use super::value::{
    BlockId, BudgetTracker, Kind, Opcode, Payload, Type, ValueError, ValueId, WorkBudget,
};

/// Configuration for [`optimize_procedure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipelineConfig {
    /// Optimization level (0 = reachability + SSA repair + validation only,
    /// 1 = single pass of simplify_cfg + reduce_strength + DCE,
    /// 2 = iterative fixed point up to `max_rounds`).
    pub opt_level: u8,
    /// Run full [`validate_procedure`] before optimization and after the
    /// final pass.
    pub validate_before_and_after: bool,
    /// Upper bound on fixed-point pipeline rounds at `opt_level >= 2`.
    pub max_rounds: usize,
    /// Work-step budget enforced per optimization pass.
    pub work_budget: WorkBudget,
}

impl Default for PipelineConfig {
    fn default() -> PipelineConfig {
        PipelineConfig {
            opt_level: 2,
            validate_before_and_after: true,
            max_rounds: 8,
            work_budget: WorkBudget::DEFAULT,
        }
    }
}

impl PipelineConfig {
    pub const fn o0() -> PipelineConfig {
        PipelineConfig {
            opt_level: 0,
            validate_before_and_after: true,
            max_rounds: 1,
            work_budget: WorkBudget::DEFAULT,
        }
    }

    pub const fn o1() -> PipelineConfig {
        PipelineConfig {
            opt_level: 1,
            validate_before_and_after: true,
            max_rounds: 1,
            work_budget: WorkBudget::DEFAULT,
        }
    }

    pub const fn o2() -> PipelineConfig {
        PipelineConfig {
            opt_level: 2,
            validate_before_and_after: true,
            max_rounds: 8,
            work_budget: WorkBudget::DEFAULT,
        }
    }

    pub const fn with_work_budget(mut self, budget: WorkBudget) -> PipelineConfig {
        self.work_budget = budget;
        self
    }
}

/// Summary of one pass invocation inside [`optimize_procedure`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassRecord {
    pub name: &'static str,
    pub changed: bool,
    pub cfg_epoch_after: u64,
}

/// Deterministic report produced by [`optimize_procedure`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineReport {
    pub passes: Vec<PassRecord>,
    pub blocks_before: usize,
    pub blocks_after: usize,
    pub live_values_before: usize,
    pub live_values_after: usize,
    pub final_cfg_epoch: u64,
}

fn count_live_values(proc: &Procedure) -> usize {
    proc.blocks()
        .map(|b| proc.get_block_values(b).map_or(0, |v| v.len()))
        .sum()
}

/// Iteratively peel a chain of `Identity` values to its root non-`Identity`
/// value, bounded by `proc.len()`.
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

/// Rewrite every child of every live value through `Identity` chains.
fn rewrite_identity_uses(proc: &mut Procedure) -> Result<bool, ValueError> {
    let mut changed = false;
    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
        for vid in values {
            let children: Vec<ValueId> = proc.value(vid).children().to_vec();
            for (ci, child) in children.into_iter().enumerate() {
                let peeled = peel_identity(proc, child);
                if peeled != child {
                    proc.replace_child(vid, ci, peeled)?;
                    changed = true;
                }
            }
        }
    }
    Ok(changed)
}

fn as_int_zero_predicate(proc: &Procedure, id: ValueId) -> Option<(Opcode, ValueId)> {
    let val = proc.get_value(id)?;
    let op = val.opcode();
    if !matches!(op, Opcode::Equal | Opcode::NotEqual) {
        return None;
    }
    let lhs = peel_identity(proc, val.child(0));
    let rhs = peel_identity(proc, val.child(1));
    let lhs_zero = matches!(
        proc.get_value(lhs)?.payload(),
        Payload::Const32(0) | Payload::Const64(0)
    );
    let rhs_zero = matches!(
        proc.get_value(rhs)?.payload(),
        Payload::Const32(0) | Payload::Const64(0)
    );
    if rhs_zero && proc.get_value(lhs)?.ty().is_int() {
        Some((op, lhs))
    } else if lhs_zero && proc.get_value(rhs)?.ty().is_int() {
        Some((op, rhs))
    } else {
        None
    }
}

/// Safe CFG simplification pass with an explicit [`WorkBudget`].
pub fn simplify_cfg_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    const MAX_CFG_ROUNDS: usize = 32;
    proc.validate_cfg()?;
    let mut tracker = budget.tracker("simplify_cfg");

    let mut any_changed = false;
    for _ in 0..MAX_CFG_ROUNDS {
        tracker.tick()?;
        let mut round_changed = false;
        if rewrite_identity_uses(proc)? {
            round_changed = true;
        }

        // Step 1: fold constant / duplicate-arm / zero-compare Branches,
        // constant / degenerate / 1-case Switches, and uniform EntrySwitches.
        let rpo = proc.blocks_in_reverse_post_order();
        for block in rpo {
            tracker.tick()?;
            if !proc.is_block_live(block) {
                continue;
            }
            let Some(&term_id) = proc.get_block_values(block).and_then(|v| v.last()) else {
                continue;
            };
            let term = proc.value(term_id).clone();
            let origin = term.origin();
            let succs = proc.successors_of(block).unwrap_or(&[]).to_vec();

            match term.opcode() {
                Opcode::Branch => {
                    if succs.len() != 2 {
                        continue;
                    }
                    let (taken, not_taken) = (succs[0], succs[1]);
                    let cond = peel_identity(proc, term.child(0));

                    if taken == not_taken {
                        let jump = proc.add_jump(origin);
                        let _ = proc.replace_last_in_block(block, jump)?;
                        proc.set_jump(block, taken)?;
                        round_changed = true;
                        continue;
                    }

                    let const_cond = match proc.get_value(cond).map(|v| v.payload()) {
                        Some(Payload::Const32(c)) => Some(c != 0),
                        Some(Payload::Const64(c)) => Some(c != 0),
                        _ => None,
                    };
                    if let Some(is_taken) = const_cond {
                        let target = if is_taken { taken } else { not_taken };
                        let jump = proc.add_jump(origin);
                        let _ = proc.replace_last_in_block(block, jump)?;
                        proc.set_jump(block, target)?;
                        round_changed = true;
                        continue;
                    }

                    if let Some((cmp_op, inner)) = as_int_zero_predicate(proc, cond) {
                        if proc.value(inner).ty() == proc.value(cond).ty() {
                            proc.replace_child(term_id, 0, inner)?;
                        } else {
                            let new_br = proc.add_branch(origin, inner)?;
                            let _ = proc.replace_last_in_block(block, new_br)?;
                        }
                        if cmp_op == Opcode::Equal {
                            proc.set_branch(block, not_taken, taken)?;
                        }
                        round_changed = true;
                    }
                }
                Opcode::Switch => {
                    let Some(case_vals) = proc.switch_case_values(term_id).map(|s| s.to_vec())
                    else {
                        continue;
                    };
                    if succs.len() != case_vals.len() + 1 {
                        continue;
                    }
                    let fall_through = *succs.last().expect("switch fall-through");
                    let disc = peel_identity(proc, term.child(0));
                    let disc_ty = proc.value(disc).ty();

                    // Constant discriminant folds directly to Jump.
                    let const_disc = match proc.get_value(disc).map(|v| v.payload()) {
                        Some(Payload::Const32(c)) => Some(i64::from(c)),
                        Some(Payload::Const64(c)) => Some(c),
                        _ => None,
                    };
                    if let Some(val_i64) = const_disc {
                        let target = case_vals
                            .iter()
                            .position(|&c| c == val_i64)
                            .map_or(fall_through, |idx| succs[idx]);
                        let jump = proc.add_jump(origin);
                        let _ = proc.replace_last_in_block(block, jump)?;
                        proc.set_jump(block, target)?;
                        round_changed = true;
                        continue;
                    }

                    // Prune cases targeting fall_through or impossible for Int32.
                    let mut kept_vals = Vec::with_capacity(case_vals.len());
                    let mut kept_targets = Vec::with_capacity(case_vals.len());
                    for (&cv, &tgt) in case_vals.iter().zip(&succs[..case_vals.len()]) {
                        let reachable_val = disc_ty != Type::Int32 || i64::from(cv as i32) == cv;
                        if tgt != fall_through && reachable_val {
                            kept_vals.push(cv);
                            kept_targets.push(tgt);
                        }
                    }

                    if kept_vals.is_empty() {
                        let jump = proc.add_jump(origin);
                        let _ = proc.replace_last_in_block(block, jump)?;
                        proc.set_jump(block, fall_through)?;
                        round_changed = true;
                    } else if kept_vals.len() == 1 {
                        // Single-case switch folds to Equal + Branch (B3ReduceStrength).
                        let cv = kept_vals[0];
                        let target = kept_targets[0];
                        let c_val = if disc_ty == Type::Int32 {
                            proc.add_const32(origin, cv as i32)
                        } else {
                            proc.add_const64(origin, cv)
                        };
                        let eq = proc.add_compare(Opcode::Equal, origin, disc, c_val)?;
                        let br = proc.add_branch(origin, eq)?;
                        proc.insert_before_last_in_block(block, c_val)?;
                        proc.insert_before_last_in_block(block, eq)?;
                        let _ = proc.replace_last_in_block(block, br)?;
                        proc.set_branch(block, target, fall_through)?;
                        round_changed = true;
                    } else if kept_vals.len() < case_vals.len() {
                        proc.set_switch_case_values(term_id, kept_vals)?;
                        proc.set_switch(block, &kept_targets, fall_through)?;
                        round_changed = true;
                    }
                }
                Opcode::EntrySwitch
                    if !succs.is_empty() && succs.iter().all(|&t| t == succs[0]) =>
                {
                    let target = succs[0];
                    let jump = proc.add_jump(origin);
                    let _ = proc.replace_last_in_block(block, jump)?;
                    proc.set_jump(block, target)?;
                    round_changed = true;
                }
                _ => {}
            }
        }

        // Step 2: prune newly unreachable blocks and clean dead-Phi Upsilons.
        let removed = proc.reset_reachability();
        if !removed.is_empty() {
            round_changed = true;
        }

        // Step 3: merge single-predecessor linear Jump blocks (`A -> B`).
        let rpo_after = proc.blocks_in_reverse_post_order();
        for block in rpo_after {
            tracker.tick()?;
            if !proc.is_block_live(block) {
                continue;
            }
            let target = match proc.successors_of(block) {
                Some(&[t]) => t,
                _ => continue,
            };
            if proc.is_block_live(target) && proc.merge_jump_successor(block, target)? {
                round_changed = true;
            }
        }

        if round_changed {
            any_changed = true;
        } else {
            break;
        }
    }

    Ok(any_changed)
}

/// Safe CFG simplification pass:
/// - Folds `Branch(cond, t, t)` and `Branch(Const, taken, not_taken)` to `Jump`.
/// - Strips `Equal(x, 0)` (swapping arms) and `NotEqual(x, 0)` on `Branch`.
/// - Removes newly unreachable blocks via `reset_reachability` (converting
///   live `Upsilon`s targeting dead `Phi`s to `Nop`).
/// - Merges single-predecessor linear `Jump` blocks.
///
/// Explicitly invalidates and recomputes CFG analyses whenever edges change.
pub fn simplify_cfg(proc: &mut Procedure) -> Result<bool, ValueError> {
    simplify_cfg_with_budget(proc, WorkBudget::DEFAULT)
}

/// Bit-exact constant payload representation for safe Phi merging (distinguishes
/// `+0.0` from `-0.0` and preserves distinct NaN payloads via raw bit patterns).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExactConst {
    I32(i32),
    I64(i64),
    F32Bits(u32),
    F64Bits(u64),
}

impl ExactConst {
    fn from_payload(payload: Payload) -> Option<ExactConst> {
        match payload {
            Payload::Const32(v) => Some(ExactConst::I32(v)),
            Payload::Const64(v) => Some(ExactConst::I64(v)),
            Payload::ConstFloat(v) => Some(ExactConst::F32Bits(v.to_bits())),
            Payload::ConstDouble(v) => Some(ExactConst::F64Bits(v.to_bits())),
            _ => None,
        }
    }

    fn to_folded(self) -> Folded {
        match self {
            ExactConst::I32(v) => Folded::I32(v),
            ExactConst::I64(v) => Folded::I64(v),
            ExactConst::F32Bits(b) => Folded::F32(f32::from_bits(b)),
            ExactConst::F64Bits(b) => Folded::F64(f64::from_bits(b)),
        }
    }
}

/// Trap-preserving constant fold of a single pure/non-trapping value.
/// Never folds:
/// - `Opaque`, `Depend`, `Patchpoint`, `Phi`, `Upsilon`, `ArgumentReg`, `FramePointer`, `Nop`, terminals
/// - Unchilled `Div`/`Mod` on `b == 0` or `(MIN, -1)`
/// - `UDiv`/`UMod` on `b == 0`
fn safe_fold_constant(proc: &Procedure, id: ValueId) -> Option<Folded> {
    let val = proc.get_value(id)?;
    let op = val.opcode();
    if op.is_constant() {
        return None;
    }
    match op {
        Opcode::Opaque
        | Opcode::Depend
        | Opcode::Patchpoint
        | Opcode::Phi
        | Opcode::Upsilon
        | Opcode::Get
        | Opcode::Set
        | Opcode::Load
        | Opcode::Store
        | Opcode::Fence
        | Opcode::BottomTuple
        | Opcode::Extract
        | Opcode::ArgumentReg
        | Opcode::FramePointer
        | Opcode::Nop
        | Opcode::Identity
        | Opcode::Check
        | Opcode::CheckAdd
        | Opcode::CheckSub
        | Opcode::CheckMul
        | Opcode::Jump
        | Opcode::Branch
        | Opcode::Switch
        | Opcode::EntrySwitch
        | Opcode::Return
        | Opcode::Oops => return None,
        // Guard non-chilled integer Div/Mod against divide-by-zero and MIN/-1 traps.
        Opcode::Div | Opcode::Mod if val.ty().is_int() && !val.kind().is_chill() => {
            let lv = proc.get_value(val.child(0))?.payload();
            let rv = proc.get_value(val.child(1))?.payload();
            return match (op, lv, rv) {
                (Opcode::Div, Payload::Const32(a), Payload::Const32(b))
                    if b != 0 && !(a == i32::MIN && b == -1) =>
                {
                    Some(Folded::I32(a / b))
                }
                (Opcode::Mod, Payload::Const32(a), Payload::Const32(b))
                    if b != 0 && !(a == i32::MIN && b == -1) =>
                {
                    Some(Folded::I32(a % b))
                }
                (Opcode::Div, Payload::Const64(a), Payload::Const64(b))
                    if b != 0 && !(a == i64::MIN && b == -1) =>
                {
                    Some(Folded::I64(a / b))
                }
                (Opcode::Mod, Payload::Const64(a), Payload::Const64(b))
                    if b != 0 && !(a == i64::MIN && b == -1) =>
                {
                    Some(Folded::I64(a % b))
                }
                _ => None,
            };
        }
        // Guard UDiv/UMod against divide-by-zero traps (preserve trapping divisor 0).
        Opcode::UDiv | Opcode::UMod => {
            let rv = proc.get_value(val.child(1))?.payload();
            if matches!(rv, Payload::Const32(0) | Payload::Const64(0)) {
                return None;
            }
        }
        _ => {}
    }
    proc.fold_binary(id)
}

fn int_zero(ty: Type) -> Option<Folded> {
    match ty {
        Type::Int32 => Some(Folded::I32(0)),
        Type::Int64 => Some(Folded::I64(0)),
        _ => None,
    }
}

fn int_neg_one(ty: Type) -> Option<Folded> {
    match ty {
        Type::Int32 => Some(Folded::I32(-1)),
        Type::Int64 => Some(Folded::I64(-1)),
        _ => None,
    }
}

fn as_int_const(proc: &Procedure, id: ValueId) -> Option<i64> {
    match proc.get_value(id)?.payload() {
        Payload::Const32(c) => Some(i64::from(c)),
        Payload::Const64(c) => Some(c),
        _ => None,
    }
}

/// Try applying a bit-exact algebraic strength reduction to `vid` in `block`.
/// Never applies float-unsafe algebraic identities (`x + 0.0`, `x * 1.0`,
/// `x * 0.0`, `x - x`), preserving signed zero, infinities, and NaN payloads.
fn try_strength_reduce_value(
    proc: &mut Procedure,
    block: BlockId,
    vid: ValueId,
) -> Result<bool, ValueError> {
    let val = proc.value(vid).clone();
    let op = val.opcode();
    let ty = val.ty();

    // 1. Check / CheckAdd / CheckSub / CheckMul folding (traps strictly preserved!).
    match op {
        Opcode::Check => {
            if proc.fold_check(vid) == Some(CheckFold::NeverExits) {
                proc.replace_with_nop(vid)?;
                return Ok(true);
            }
            return Ok(false);
        }
        Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
            if let Some(CheckedFold::Value(folded)) = proc.fold_checked(vid) {
                proc.replace_with_constant(vid, folded)?;
                return Ok(true);
            }
            return Ok(false);
        }
        _ => {}
    }

    // 2. Trap-preserving constant folding (integers and IEEE-754 floats).
    if let Some(folded) = safe_fold_constant(proc, vid) {
        proc.replace_with_constant(vid, folded)?;
        return Ok(true);
    }

    // 3. Type-polymorphic & bit-exact float/int identities.
    match op {
        Opcode::Load | Opcode::Store => {
            if let Some(meta) = val.as_memory() {
                let ptr_child = if op == Opcode::Load { 0 } else { 1 };
                let ptr_id = peel_identity(proc, val.child(ptr_child));
                if let Some(ptr_val) = proc.get_value(ptr_id)
                    && ptr_val.ty() == Type::Int64
                    && ptr_val.num_children() == 2
                {
                    let l = peel_identity(proc, ptr_val.child(0));
                    let r = peel_identity(proc, ptr_val.child(1));
                    let candidate = match ptr_val.opcode() {
                        Opcode::Add => proc
                            .get_value(r)
                            .and_then(|v| v.as_const64())
                            .map(|k| (l, k))
                            .or_else(|| {
                                proc.get_value(l)
                                    .and_then(|v| v.as_const64())
                                    .map(|k| (r, k))
                            }),
                        Opcode::Sub => proc
                            .get_value(r)
                            .and_then(|v| v.as_const64())
                            .and_then(|k| k.checked_neg().map(|nk| (l, nk))),
                        _ => None,
                    };
                    if let Some((base, delta)) = candidate
                        && let Some(sum) = i64::from(meta.offset).checked_add(delta)
                        && let Ok(new_off) = i32::try_from(sum)
                    {
                        // Avoid folding opposite-sign overflow cancellation on trapping accesses.
                        let trap_safe = !meta.traps
                            || meta.offset == 0
                            || delta == 0
                            || (delta > 0) == (meta.offset > 0);
                        if trap_safe && proc.get_value(base).is_some_and(|v| v.ty() == Type::Int64)
                        {
                            proc.update_memory_address(vid, base, new_off)?;
                            return Ok(true);
                        }
                    }
                }
            }
        }
        Opcode::Extract => {
            // Extract(BottomTuple, i) always yields the zero constant of element i.
            let tuple_id = peel_identity(proc, val.child(0));
            if proc
                .get_value(tuple_id)
                .is_some_and(|v| v.opcode() == Opcode::BottomTuple)
            {
                let zero = match ty {
                    Type::Int32 => Some(Folded::I32(0)),
                    Type::Int64 => Some(Folded::I64(0)),
                    Type::Float => Some(Folded::F32(0.0)),
                    Type::Double => Some(Folded::F64(0.0)),
                    Type::Void | Type::Tuple(_) => None,
                };
                if let Some(folded) = zero {
                    proc.replace_with_constant(vid, folded)?;
                    return Ok(true);
                }
            }
        }
        Opcode::Select => {
            let (cond, a, b) = (val.child(0), val.child(1), val.child(2));
            if a == b {
                proc.replace_with_identity(vid, a)?;
                return Ok(true);
            }
            if let Some(Payload::Const32(c)) = proc.get_value(cond).map(|v| v.payload()) {
                proc.replace_with_identity(vid, if c != 0 { a } else { b })?;
                return Ok(true);
            }
        }
        Opcode::Neg => {
            // Neg(Neg(x)) == x bit-exactly for both ints and IEEE floats (even -0.0 and NaN!).
            let inner_id = val.child(0);
            if let Some(inner) = proc.get_value(inner_id)
                && inner.opcode() == Opcode::Neg
            {
                let x = inner.child(0);
                proc.replace_with_identity(vid, x)?;
                return Ok(true);
            }
        }
        Opcode::Abs => {
            // Abs(Abs(x)) == Abs(x) bit-exactly for IEEE floats.
            let inner_id = val.child(0);
            if let Some(inner) = proc.get_value(inner_id)
                && inner.opcode() == Opcode::Abs
            {
                proc.replace_with_identity(vid, inner_id)?;
                return Ok(true);
            }
        }
        Opcode::PurifyNaN => {
            // PurifyNaN(PurifyNaN(x)) == PurifyNaN(x) bit-exactly.
            let inner_id = val.child(0);
            if let Some(inner) = proc.get_value(inner_id)
                && inner.opcode() == Opcode::PurifyNaN
            {
                proc.replace_with_identity(vid, inner_id)?;
                return Ok(true);
            }
        }
        Opcode::BitwiseCast => {
            // BitwiseCast(BitwiseCast(x)) == x bit-exactly.
            let inner_id = val.child(0);
            if let Some(inner) = proc.get_value(inner_id)
                && inner.opcode() == Opcode::BitwiseCast
            {
                let x = inner.child(0);
                proc.replace_with_identity(vid, x)?;
                return Ok(true);
            }
        }
        // EqualOrUnordered(x, x) is always true (1): true for equal numbers and true for NaN!
        Opcode::EqualOrUnordered if val.child(0) == val.child(1) => {
            proc.replace_with_constant(vid, Folded::I32(1))?;
            return Ok(true);
        }
        _ => {}
    }

    // 4. Integer-only algebraic strength reductions (NEVER applied to floats!).
    if !ty.is_int() {
        return Ok(false);
    }

    match op {
        Opcode::Add => {
            let (l, r) = (val.child(0), val.child(1));
            if as_int_const(proc, r) == Some(0) {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if as_int_const(proc, l) == Some(0) {
                proc.replace_with_identity(vid, r)?;
                return Ok(true);
            }
        }
        Opcode::Sub => {
            let (l, r) = (val.child(0), val.child(1));
            if l == r {
                proc.replace_with_constant(vid, int_zero(ty).expect("int ty"))?;
                return Ok(true);
            }
            if as_int_const(proc, r) == Some(0) {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if as_int_const(proc, l) == Some(0) {
                proc.replace_kind_and_children(vid, Kind::new(Opcode::Neg), vec![r])?;
                return Ok(true);
            }
        }
        Opcode::Mul => {
            let (l, r) = (val.child(0), val.child(1));
            let lc = as_int_const(proc, l);
            let rc = as_int_const(proc, r);
            if lc == Some(0) || rc == Some(0) {
                proc.replace_with_constant(vid, int_zero(ty).expect("int ty"))?;
                return Ok(true);
            }
            if rc == Some(1) {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if lc == Some(1) {
                proc.replace_with_identity(vid, r)?;
                return Ok(true);
            }
            if rc == Some(-1) {
                proc.replace_kind_and_children(vid, Kind::new(Opcode::Neg), vec![l])?;
                return Ok(true);
            }
            if lc == Some(-1) {
                proc.replace_kind_and_children(vid, Kind::new(Opcode::Neg), vec![r])?;
                return Ok(true);
            }
            // Mul(x, 2^k) -> Shl(x, k) for positive power-of-two constants.
            let pow2_shift = |c: Option<i64>| -> Option<i32> {
                let c = c?;
                if c <= 1 {
                    return None;
                }
                let u = c as u64;
                if u.is_power_of_two() {
                    let shift = u.trailing_zeros() as i32;
                    let width = if ty == Type::Int32 { 32 } else { 64 };
                    (shift < width).then_some(shift)
                } else {
                    None
                }
            };
            if let Some(k) = pow2_shift(rc) {
                let shift_amt = proc.add_const32(val.origin(), k);
                proc.insert_before_value_in_block(block, vid, shift_amt)?;
                proc.replace_kind_and_children(vid, Kind::new(Opcode::Shl), vec![l, shift_amt])?;
                return Ok(true);
            }
            if let Some(k) = pow2_shift(lc) {
                let shift_amt = proc.add_const32(val.origin(), k);
                proc.insert_before_value_in_block(block, vid, shift_amt)?;
                proc.replace_kind_and_children(vid, Kind::new(Opcode::Shl), vec![r, shift_amt])?;
                return Ok(true);
            }
        }
        Opcode::BitAnd => {
            let (l, r) = (val.child(0), val.child(1));
            if as_int_const(proc, l) == Some(0) || as_int_const(proc, r) == Some(0) {
                proc.replace_with_constant(vid, int_zero(ty).expect("int ty"))?;
                return Ok(true);
            }
            if as_int_const(proc, r) == Some(-1) || l == r {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if as_int_const(proc, l) == Some(-1) {
                proc.replace_with_identity(vid, r)?;
                return Ok(true);
            }
        }
        Opcode::BitOr => {
            let (l, r) = (val.child(0), val.child(1));
            if as_int_const(proc, l) == Some(-1) || as_int_const(proc, r) == Some(-1) {
                proc.replace_with_constant(vid, int_neg_one(ty).expect("int ty"))?;
                return Ok(true);
            }
            if as_int_const(proc, r) == Some(0) || l == r {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if as_int_const(proc, l) == Some(0) {
                proc.replace_with_identity(vid, r)?;
                return Ok(true);
            }
        }
        Opcode::BitXor => {
            let (l, r) = (val.child(0), val.child(1));
            if l == r {
                proc.replace_with_constant(vid, int_zero(ty).expect("int ty"))?;
                return Ok(true);
            }
            if as_int_const(proc, r) == Some(0) {
                proc.replace_with_identity(vid, l)?;
                return Ok(true);
            }
            if as_int_const(proc, l) == Some(0) {
                proc.replace_with_identity(vid, r)?;
                return Ok(true);
            }
        }
        Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotL | Opcode::RotR => {
            let (l, r) = (val.child(0), val.child(1));
            if let Some(Payload::Const32(c)) = proc.get_value(r).map(|v| v.payload()) {
                let mask = if ty == Type::Int32 { 31 } else { 63 };
                if (c & mask) == 0 {
                    proc.replace_with_identity(vid, l)?;
                    return Ok(true);
                }
            }
        }
        Opcode::Equal
        | Opcode::LessEqual
        | Opcode::GreaterEqual
        | Opcode::AboveEqual
        | Opcode::BelowEqual => {
            let (l, r) = (val.child(0), val.child(1));
            if l == r && proc.get_value(l).is_some_and(|v| v.ty().is_int()) {
                proc.replace_with_constant(vid, Folded::I32(1))?;
                return Ok(true);
            }
        }
        Opcode::NotEqual
        | Opcode::LessThan
        | Opcode::GreaterThan
        | Opcode::Above
        | Opcode::Below => {
            let (l, r) = (val.child(0), val.child(1));
            if l == r && proc.get_value(l).is_some_and(|v| v.ty().is_int()) {
                proc.replace_with_constant(vid, Folded::I32(0))?;
                return Ok(true);
            }
        }
        _ => {}
    }

    Ok(false)
}

/// Fold `Phi`s whose reachable incoming `Upsilon` values all agree on either:
/// - a single dominating SSA `ValueId` (ignoring self-referential `Upsilon(phi, ^phi)`), or
/// - a single bit-exact constant (comparing IEEE float bits so `+0.0` vs `-0.0`
///   and distinct NaN payloads are never conflated).
fn try_fold_phis(proc: &mut Procedure) -> Result<bool, ValueError> {
    let dom = proc.dominators()?.clone();
    let rpo = proc.blocks_in_reverse_post_order();
    let num_values = proc.len();

    // Map each placed value to `(block, index)` and group reachable Upsilons by target Phi.
    let mut placement: Vec<Option<(BlockId, usize)>> = vec![None; num_values];
    let mut upsilons_for_phi: Vec<Vec<ValueId>> = vec![Vec::new(); num_values];
    let mut phis: Vec<(BlockId, usize, ValueId)> = Vec::new();

    for &block in &rpo {
        let values = proc.get_block_values(block).unwrap_or(&[]);
        for (idx, &vid) in values.iter().enumerate() {
            placement[vid.index() as usize] = Some((block, idx));
            let val = proc.value(vid);
            match val.opcode() {
                Opcode::Phi => phis.push((block, idx, vid)),
                Opcode::Upsilon => {
                    if let Some(phi_id) = val.as_upsilon_phi()
                        && (phi_id.index() as usize) < num_values
                    {
                        upsilons_for_phi[phi_id.index() as usize].push(vid);
                    }
                }
                _ => {}
            }
        }
    }

    let mut changed = false;
    for (phi_block, phi_idx, phi_id) in phis {
        let upsilons = &upsilons_for_phi[phi_id.index() as usize];
        if upsilons.is_empty() {
            continue;
        }
        let mut unique_val: Option<ValueId> = None;
        let mut same_val = true;
        let mut unique_const: Option<ExactConst> = None;
        let mut same_const = true;

        for &up_id in upsilons {
            let incoming = peel_identity(proc, proc.value(up_id).child(0));
            if incoming == phi_id {
                continue; // self-loop Upsilon(phi, ^phi)
            }
            match unique_val {
                None => unique_val = Some(incoming),
                Some(prev) if prev == incoming => {}
                Some(_) => same_val = false,
            }
            match proc
                .get_value(incoming)
                .and_then(|v| ExactConst::from_payload(v.payload()))
            {
                Some(ec) => match unique_const {
                    None => unique_const = Some(ec),
                    Some(prev) if prev == ec => {}
                    Some(_) => same_const = false,
                },
                None => same_const = false,
            }
        }

        if same_const && let Some(ec) = unique_const {
            proc.replace_with_constant(phi_id, ec.to_folded())?;
            for &up_id in upsilons {
                proc.replace_with_nop(up_id)?;
            }
            changed = true;
            continue;
        }

        if same_val
            && let Some(src) = unique_val
            && let Some((src_block, src_idx)) = placement[src.index() as usize]
        {
            let dominates = if src_block == phi_block {
                src_idx < phi_idx
            } else {
                dom.dominates(src_block, phi_block)?
            };
            if dominates {
                proc.replace_with_identity(phi_id, src)?;
                for &up_id in upsilons {
                    proc.replace_with_nop(up_id)?;
                }
                changed = true;
            }
        }
    }

    Ok(changed)
}

/// Constant propagation, algebraic strength reduction, Phi folding, and
/// constant-branch folding with an explicit [`WorkBudget`].
pub fn reduce_strength_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    const MAX_ROUNDS: usize = 16;
    proc.validate_cfg()?;
    let mut tracker: BudgetTracker = budget.tracker("reduce_strength");

    let mut any_changed = false;
    for _ in 0..MAX_ROUNDS {
        tracker.tick()?;
        let mut round_changed = false;

        if rewrite_identity_uses(proc)? {
            round_changed = true;
        }

        let rpo = proc.blocks_in_reverse_post_order();
        for block in rpo {
            if !proc.is_block_live(block) {
                continue;
            }
            let values: Vec<ValueId> = proc.get_block_values(block).unwrap_or(&[]).to_vec();
            for vid in values {
                tracker.tick()?;
                if try_strength_reduce_value(proc, block, vid)? {
                    round_changed = true;
                }
            }
        }

        if rewrite_identity_uses(proc)? {
            round_changed = true;
        }

        if try_fold_phis(proc)? {
            round_changed = true;
        }

        if simplify_cfg_with_budget(proc, budget)? {
            round_changed = true;
        }

        if round_changed {
            any_changed = true;
        } else {
            break;
        }
    }

    Ok(any_changed)
}

/// Constant propagation, algebraic strength reduction, Phi folding, and
/// constant-branch folding adapted from pinned `B3ReduceStrength.cpp`.
/// Iterative fixed point with explicit invalidation/recomputation when CFG
/// edges change.
pub fn reduce_strength(proc: &mut Procedure) -> Result<bool, ValueError> {
    reduce_strength_with_budget(proc, WorkBudget::DEFAULT)
}

/// Dead-value elimination with an explicit [`WorkBudget`].
pub fn eliminate_dead_code_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    proc.validate_cfg()?;
    let mut tracker = budget.tracker("eliminate_dead_code");

    let num_values = proc.len();
    let mut live = vec![false; num_values];
    let mut worklist: Vec<ValueId> = Vec::new();
    let mut upsilons: Vec<ValueId> = Vec::new();

    for block in proc.blocks() {
        for &vid in proc.get_block_values(block).unwrap_or(&[]) {
            tracker.tick()?;
            let val = proc.value(vid);
            match val.opcode() {
                Opcode::Phi => {}
                Opcode::Upsilon => upsilons.push(vid),
                _ => {
                    if val.must_execute() {
                        let idx = vid.index() as usize;
                        if !live[idx] {
                            live[idx] = true;
                            worklist.push(vid);
                        }
                    }
                }
            }
        }
    }

    // Exact iterative fixed point from B3EliminateDeadCode.cpp:62-80.
    loop {
        while let Some(vid) = worklist.pop() {
            tracker.tick()?;
            let children = proc.value(vid).children();
            for &child in children {
                let cidx = child.index() as usize;
                if cidx < num_values && !live[cidx] {
                    live[cidx] = true;
                    worklist.push(child);
                }
            }
        }

        let mut did_push = false;
        let mut i = 0;
        while i < upsilons.len() {
            tracker.tick()?;
            let up_id = upsilons[i];
            let phi_live = proc.value(up_id).as_upsilon_phi().is_some_and(|phi| {
                (phi.index() as usize) < num_values && live[phi.index() as usize]
            });
            if phi_live {
                let uidx = up_id.index() as usize;
                if !live[uidx] {
                    live[uidx] = true;
                    worklist.push(up_id);
                }
                upsilons.swap_remove(i);
                did_push = true;
            } else {
                i += 1;
            }
        }
        if !did_push {
            break;
        }
    }

    let mut changed = false;
    let blocks: Vec<BlockId> = proc.blocks().collect();
    for block in blocks {
        tracker.tick()?;
        let removed = proc.compact_block_values(block, |vid| {
            live.get(vid.index() as usize).copied().unwrap_or(false)
        })?;
        if removed > 0 {
            changed = true;
        }
    }

    Ok(changed)
}

/// Iteratively lower every `Switch` terminal in `proc` into a balanced binary
/// search tree of `LessThan`/`Equal` + `Branch` blocks (adapted from pinned
/// `B3LowerMacros.cpp` without recursion), preserving `Phi`/`Upsilon`
/// dominance and enforcing `budget`.
pub fn lower_switches_to_branches_with_budget(
    proc: &mut Procedure,
    budget: WorkBudget,
) -> Result<bool, ValueError> {
    proc.validate_cfg()?;
    let mut tracker = budget.tracker("lower_switches_to_branches");

    let blocks: Vec<BlockId> = proc.blocks().collect();
    let mut changed = false;

    for block in blocks {
        tracker.tick()?;
        if !proc.is_block_live(block) {
            continue;
        }
        let Some(&term_id) = proc.get_block_values(block).and_then(|v| v.last()) else {
            continue;
        };
        if proc.value(term_id).opcode() != Opcode::Switch {
            continue;
        }

        let origin = proc.value(term_id).origin();
        let disc = peel_identity(proc, proc.value(term_id).child(0));
        let disc_ty = proc.value(disc).ty();
        let fall_through = proc.switch_fall_through(block).ok_or(ValueError::BadEdge {
            block,
            detail: "Switch missing fall-through target",
        })?;
        let mut cases: Vec<(i64, BlockId)> = proc
            .switch_cases_of(block)
            .unwrap_or_default()
            .into_iter()
            .filter(|&(cv, tgt)| {
                tgt != fall_through && (disc_ty != Type::Int32 || i64::from(cv as i32) == cv)
            })
            .collect();
        cases.sort_unstable_by_key(|&(cv, _)| cv);

        // Helper to emit a matching Int32/Int64 constant into `target_block`.
        let add_case_const = |proc: &mut Procedure, cv: i64| -> ValueId {
            if disc_ty == Type::Int32 {
                proc.add_const32(origin, cv as i32)
            } else {
                proc.add_const64(origin, cv)
            }
        };

        if cases.is_empty() {
            let jump = proc.add_jump(origin);
            let _ = proc.replace_last_in_block(block, jump)?;
            proc.set_jump(block, fall_through)?;
            changed = true;
            continue;
        }

        if cases.len() == 1 {
            let (cv, tgt) = cases[0];
            let c_val = add_case_const(proc, cv);
            let eq = proc.add_compare(Opcode::Equal, origin, disc, c_val)?;
            let br = proc.add_branch(origin, eq)?;
            proc.insert_before_last_in_block(block, c_val)?;
            proc.insert_before_last_in_block(block, eq)?;
            let _ = proc.replace_last_in_block(block, br)?;
            proc.set_branch(block, tgt, fall_through)?;
            changed = true;
            continue;
        }

        // Explicit iterative stack: `(target_block, is_original_switch_block, lo, hi)`.
        let mut work: Vec<(BlockId, bool, usize, usize)> = vec![(block, true, 0, cases.len())];
        while let Some((cur, is_root, lo, hi)) = work.pop() {
            tracker.tick()?;
            let count = hi - lo;
            if count == 0 {
                let jump = proc.add_jump(origin);
                if is_root {
                    let _ = proc.replace_last_in_block(cur, jump)?;
                } else {
                    proc.append_to_block(cur, jump)?;
                }
                proc.set_jump(cur, fall_through)?;
            } else if count == 1 {
                let (cv, tgt) = cases[lo];
                let c_val = add_case_const(proc, cv);
                let eq = proc.add_compare(Opcode::Equal, origin, disc, c_val)?;
                let br = proc.add_branch(origin, eq)?;
                if is_root {
                    proc.insert_before_last_in_block(cur, c_val)?;
                    proc.insert_before_last_in_block(cur, eq)?;
                    let _ = proc.replace_last_in_block(cur, br)?;
                } else {
                    proc.append_to_block(cur, c_val)?;
                    proc.append_to_block(cur, eq)?;
                    proc.append_to_block(cur, br)?;
                }
                proc.set_branch(cur, tgt, fall_through)?;
            } else {
                let mid = lo + count / 2;
                let pivot = cases[mid].0;
                let lt_block = proc.append_block();
                let ge_block = proc.append_block();

                let c_pivot = add_case_const(proc, pivot);
                let lt = proc.add_compare(Opcode::LessThan, origin, disc, c_pivot)?;
                let br = proc.add_branch(origin, lt)?;
                if is_root {
                    proc.insert_before_last_in_block(cur, c_pivot)?;
                    proc.insert_before_last_in_block(cur, lt)?;
                    let _ = proc.replace_last_in_block(cur, br)?;
                } else {
                    proc.append_to_block(cur, c_pivot)?;
                    proc.append_to_block(cur, lt)?;
                    proc.append_to_block(cur, br)?;
                }
                proc.set_branch(cur, lt_block, ge_block)?;

                work.push((ge_block, false, mid, hi));
                work.push((lt_block, false, lo, mid));
            }
        }
        changed = true;
    }

    if changed {
        let _ = proc.reset_reachability();
    }
    Ok(changed)
}

/// Lower all `Switch` terminals to balanced binary-search `Branch` trees using
/// the default [`WorkBudget`].
pub fn lower_switches_to_branches(proc: &mut Procedure) -> Result<bool, ValueError> {
    lower_switches_to_branches_with_budget(proc, WorkBudget::DEFAULT)
}

/// Dead-value elimination adapted from pinned `B3EliminateDeadCode.cpp`.
///
/// Seeds an iterative liveness worklist with every non-`Phi`, non-`Upsilon`
/// value whose `must_execute()` is true (terminals, `Check*`, effectful
/// `Patchpoint`s), propagates liveness through all children (preserving full
/// `Patchpoint` stackmap liveness), and marks any `Upsilon` live once its
/// target `Phi` is live. Dead values and `Nop`s are compacted out of live
/// blocks.
pub fn eliminate_dead_code(proc: &mut Procedure) -> Result<bool, ValueError> {
    eliminate_dead_code_with_budget(proc, WorkBudget::DEFAULT)
}

/// Deterministic B3 pure optimization pipeline driver, adapted from pinned
/// `B3Generate.cpp`:
/// 1. `reset_reachability`
/// 2. Optional pre-validation (`validate_procedure`)
/// 3. `fix_ssa` when any mutable `Variable`s exist (at all opt levels, matching `B3Generate.cpp:116`)
/// 4. At `opt_level >= 1`: `simplify_cfg` -> `reduce_strength` -> `eliminate_dead_code`
/// 5. At `opt_level >= 2`: iterate bounded cleanup rounds until fixed point
/// 6. Optional post-validation (`validate_procedure`)
pub fn optimize_procedure(
    proc: &mut Procedure,
    config: PipelineConfig,
) -> Result<PipelineReport, ValueError> {
    let blocks_before = proc.live_block_count();
    let live_values_before = count_live_values(proc);
    let mut passes = Vec::new();

    let removed = proc.reset_reachability();
    passes.push(PassRecord {
        name: "reset_reachability",
        changed: !removed.is_empty(),
        cfg_epoch_after: proc.cfg_epoch(),
    });

    if config.validate_before_and_after {
        validate_procedure(proc)?;
        passes.push(PassRecord {
            name: "validate_before",
            changed: false,
            cfg_epoch_after: proc.cfg_epoch(),
        });
    }

    if proc.live_variable_count() > 0 {
        let ssa_changed = fix_ssa(proc, config.work_budget)?;
        passes.push(PassRecord {
            name: "fix_ssa",
            changed: ssa_changed,
            cfg_epoch_after: proc.cfg_epoch(),
        });
    }

    // B3-to-Air has no switch terminal. Lower every live Switch into a
    // balanced branch tree before selection, at every opt level, matching the
    // pinned `B3LowerMacros.cpp` recursion boundary and keeping the CFG a
    // fixed point for the later cleanup passes.
    let c_switch = lower_switches_to_branches_with_budget(proc, config.work_budget)?;
    passes.push(PassRecord {
        name: "lower_switches_to_branches",
        changed: c_switch,
        cfg_epoch_after: proc.cfg_epoch(),
    });

    if config.opt_level >= 1 {
        let max_rounds = if config.opt_level >= 2 {
            config.max_rounds.max(1)
        } else {
            1
        };
        for _ in 0..max_rounds {
            let c1 = simplify_cfg_with_budget(proc, config.work_budget)?;
            passes.push(PassRecord {
                name: "simplify_cfg",
                changed: c1,
                cfg_epoch_after: proc.cfg_epoch(),
            });

            let c2 = reduce_strength_with_budget(proc, config.work_budget)?;
            passes.push(PassRecord {
                name: "reduce_strength",
                changed: c2,
                cfg_epoch_after: proc.cfg_epoch(),
            });

            let c_licm = if config.opt_level >= 2 {
                let changed = hoist_loop_invariant_values_with_budget(proc, config.work_budget)?;
                passes.push(PassRecord {
                    name: "hoist_loop_invariant_values",
                    changed,
                    cfg_epoch_after: proc.cfg_epoch(),
                });
                changed
            } else {
                false
            };

            let c_cse = eliminate_common_subexpressions_with_budget(proc, config.work_budget)?;
            passes.push(PassRecord {
                name: "eliminate_common_subexpressions",
                changed: c_cse,
                cfg_epoch_after: proc.cfg_epoch(),
            });

            let c_dse = if config.opt_level >= 2 {
                let changed = eliminate_dead_stores_with_budget(proc, config.work_budget)?;
                passes.push(PassRecord {
                    name: "eliminate_dead_stores",
                    changed,
                    cfg_epoch_after: proc.cfg_epoch(),
                });
                changed
            } else {
                false
            };

            let c3 = eliminate_dead_code_with_budget(proc, config.work_budget)?;
            passes.push(PassRecord {
                name: "eliminate_dead_code",
                changed: c3,
                cfg_epoch_after: proc.cfg_epoch(),
            });

            if !(c1 || c2 || c_licm || c_cse || c_dse || c3) {
                break;
            }
        }
    }

    if config.validate_before_and_after {
        validate_procedure(proc)?;
        passes.push(PassRecord {
            name: "validate_after",
            changed: false,
            cfg_epoch_after: proc.cfg_epoch(),
        });
    }

    Ok(PipelineReport {
        passes,
        blocks_before,
        blocks_after: proc.live_block_count(),
        live_values_before,
        live_values_after: count_live_values(proc),
        final_cfg_epoch: proc.cfg_epoch(),
    })
}
