// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITOperations.cpp,AssemblyHelpers.h,GPRInfo.h}
//   Source/JavaScriptCore/assembler/{X86Assembler.h,MacroAssemblerX86_64.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Safe hot-leaf inlining planner and Linux x86-64 emitter for Baseline JIT callers.
//!
//! Validates pure, side-effect-free leaf callees referenced via statically immutable
//! `Callee::Function` bindings and emits inline x86-64 machine code using a
//! 16-byte-aligned scratch stack frame (`[rsp + ...]`). Caller locals and budget
//! remain unmodified until the inlined leaf completes `op_ret`; any guard miss
//! (non-number operand, unsupported bitwise double, or tight instruction budget)
//! falls back cleanly to the caller's existing `CallHandoff` at exact pre-call PC
//! without replaying any effects.

use super::function::{
    CompileError, PendingCall, RefusalReason, emit_load_vreg, emit_store_local, resolve_target,
    slot_disp,
};
use super::platform::CTX_INLINED_CALLS_OFFSET;
use super::x86_64::{BranchSite, Condition, Gpr, X86_64Encoder, Xmm};
use super::{FIRST_ARGUMENT_REGISTER, VirtualRegister, is_valid_js_scalar};
use crate::bytecode::{Instruction, Value, instructions, validate_branches};
use crate::compiler::{BlockView, Script};
use crate::interpreter::RuntimeValue;
use crate::values::{
    UNDEFINED_TAG, VALUE_FALSE, VALUE_NULL, VALUE_TRUE, VALUE_UNDEFINED, ValueBits,
};
use std::collections::{BTreeSet, HashMap, HashSet};

const MAX_INLINE_DEPTH: usize = 2;
const MAX_INLINE_LOCALS: usize = 48;
const MAX_INLINE_TOTAL_LOCALS: usize = 72;
const MAX_INLINE_PARAMS: usize = 8;
const MAX_INLINE_INSTRUCTIONS: usize = 64;
const MAX_INLINE_TOTAL_INSTRUCTIONS: usize = 128;
const MAX_NESTED_CALLS_PER_MID: usize = 4;
/// Second observed callee identity bound: only a compact leaf may share a dynamic site.
const MAX_SECOND_IDENTITY_SCRATCH_SLOTS: u32 = 12;
const MAX_SECOND_IDENTITY_BUDGET: u32 = 48;
const MAX_SECOND_IDENTITY_FRAME_WORDS: u32 = 72;

/// Where an inlined callee reads its actual arguments from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineArgSource {
    /// Level-1 inline call: actuals live in the outer caller's locals (`[rbx + ...]`).
    CallerLocals { this_local: usize, arg_count: usize },
    /// Level-2 inline call: actuals live in the enclosing inlined frame's scratch
    /// stack (`[rsp + (base_slot + ...) * 8]`).
    InlineScratch {
        base_slot: usize,
        this_local: usize,
        arg_count: usize,
    },
}

impl InlineArgSource {
    pub(super) const fn arg_count(self) -> usize {
        match self {
            Self::CallerLocals { arg_count, .. } | Self::InlineScratch { arg_count, .. } => {
                arg_count
            }
        }
    }

    pub(super) const fn this_local(self) -> usize {
        match self {
            Self::CallerLocals { this_local, .. } | Self::InlineScratch { this_local, .. } => {
                this_local
            }
        }
    }

    pub(super) const fn validate_in_bounds(self, caller_locals: usize) -> bool {
        let this_local = self.this_local();
        let arg_count = self.arg_count();
        this_local < caller_locals && arg_count <= this_local
    }

    pub(super) const fn aliases_local(self, local: usize) -> bool {
        let this_local = self.this_local();
        let arg_count = self.arg_count();
        local <= this_local && local >= this_local - arg_count
    }

    fn emit_load_actual(
        self,
        enc: &mut X86_64Encoder,
        param_idx: usize,
        dst: Gpr,
    ) -> Result<(), CompileError> {
        if param_idx >= self.arg_count() {
            enc.movl_i32r(VALUE_UNDEFINED as i32, dst);
            return Ok(());
        }
        match self {
            Self::CallerLocals { this_local, .. } => {
                let caller_slot = this_local - 1 - param_idx;
                enc.movq_mr(slot_disp(caller_slot)?, Gpr::Rbx, dst);
            }
            Self::InlineScratch {
                base_slot,
                this_local,
                ..
            } => {
                let scratch_slot = base_slot + (this_local - 1 - param_idx);
                enc.movq_mr(slot_disp(scratch_slot)?, Gpr::Rsp, dst);
            }
        }
        Ok(())
    }
}

/// Validated argument-shape metadata for a single inlined call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InlineArgShape {
    /// Declared fixed formal parameter count (`callee_view.parameters()`).
    pub(super) formal_params: usize,
    /// Actual argument count supplied by the caller (`count - 1`).
    pub(super) actual_args: usize,
    /// Highest formal parameter index referenced by the callee (+1), or 0.
    pub(super) max_read_param: usize,
    /// True if any instruction in the callee writes directly to a formal parameter register,
    /// requiring private scratch snapshots so caller argument slots are never mutated.
    pub(super) writes_formal_arg: bool,
    /// True if the caller destination local falls within `[this_local - actual_args ..= this_local]`.
    pub(super) dst_aliases_arg_window: bool,
}

impl InlineArgShape {
    #[cfg(test)]
    pub(super) const fn has_missing_args(self) -> bool {
        self.actual_args < self.formal_params
    }

    #[cfg(test)]
    pub(super) const fn has_extra_args(self) -> bool {
        self.actual_args > self.formal_params
    }

    pub(super) const fn snapshot_slots(self) -> usize {
        if self.writes_formal_arg {
            self.formal_params
        } else {
            0
        }
    }
}

/// Proven zero-scratch direct-return specialization for pure straight-line leaves
/// whose bytecode consists exclusively of `op_enter`, `op_nop`, `op_mov`, and `op_ret`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineDirectReturn {
    None,
    Constant(u64),
    Param(usize),
}

/// Control-flow classification for an inlined forward-only callee body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineControlFlow {
    StraightLine,
    Diamond,
    EarlyReturnDag,
}

/// Runtime callee-identity guard required before executing an inlined call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineCalleeGuard {
    /// Statically immutable `Callee::Function` binding: no runtime callee check needed.
    Static,
    /// Monomorphically observed dynamic callee register (`fn(x)`, `let op = g; op(x)`,
    /// `f(g(x))`): native code checks `[callee_vreg] == [r12 + guard_const_slot * 8]`
    /// before touching budget or caller state. Holds zero persistent heap references.
    DynamicMonomorphic {
        callee_vreg: VirtualRegister,
        guard_const_slot: usize,
    },
}

/// Forward-only DAG analysis metadata used to prune redundant scratch initializations,
/// compact local scratch frames, batch per-basic-block budget decrements, and eliminate
/// redundant tag guards on known-Int32 locals and compile-time scalar constants.
struct InlineDagAnalysis {
    needs_init_mask: u64,
    read_local_mask: u64,
    local_remap: Vec<u8>,
    compact_locals: usize,
    /// Straight-line locals whose single definition is a compile-time scalar constant.
    /// These are never stored into scratch; every read rematerializes the immediate.
    remat: HashMap<u16, u64>,
    known_int32_at_pc: HashMap<usize, u64>,
    bb_budget_before_pc: HashMap<usize, u32>,
    bb_budget_after_pc: HashMap<usize, u32>,
}

/// Compact compile-time cost estimate for one inline candidate, used to bound how much
/// code and scratch a site may add before it is worth the guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InlineCost {
    /// Straight-line or peak-path bytecode instructions copied into the caller.
    pub body_insts: u32,
    /// Exact peak budget units the inlined path will charge.
    pub budget: u32,
    /// Private scratch qwords reserved in the caller frame.
    pub scratch_slots: u32,
    /// Peak VM stack words this tree would occupy as real activations (spill pressure).
    pub frame_words: u32,
}

impl InlineCost {
    /// True when a second observed callee identity is compact enough to add beside the
    /// primary one without growing the guarded frame past its small bound.
    pub(super) const fn fits_second_identity(self) -> bool {
        self.scratch_slots <= MAX_SECOND_IDENTITY_SCRATCH_SLOTS
            && self.budget <= MAX_SECOND_IDENTITY_BUDGET
            && self.frame_words <= MAX_SECOND_IDENTITY_FRAME_WORDS
    }
}

/// Compile-time classification of a scalar constant operand in `plan.scalar_constants`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineConstScalar {
    Int32(i32),
    Double(u64),
    Misc(u64),
}

/// Validated compile-time plan for inlining a static or monomorphic dynamic `op_call`
/// site up to depth 2.
pub(super) struct InlineCalleePlan {
    callee_index: usize,
    guard: InlineCalleeGuard,
    locals: usize,
    scalar_constants: Vec<u64>,
    arg_source: InlineArgSource,
    arg_shape: InlineArgShape,
    has_branches: bool,
    any_branches: bool,
    direct_return: InlineDirectReturn,
    #[cfg_attr(not(test), allow(dead_code))]
    control_flow: InlineControlFlow,
    dag: InlineDagAnalysis,
    max_body_insts: usize,
    max_budget_cost: u32,
    straight_line_nested_calls: u32,
    required_frame_words: usize,
    max_depth: usize,
    max_nested_body_slots: usize,
    nested_plans: HashMap<usize, InlineCalleePlan>,
    all_callees: Vec<usize>,
    cost: InlineCost,
}

impl InlineCalleePlan {
    pub(super) const fn callee_index(&self) -> usize {
        self.callee_index
    }

    pub(super) const fn guard(&self) -> InlineCalleeGuard {
        self.guard
    }

    pub(super) const fn max_depth(&self) -> usize {
        self.max_depth
    }

    pub(super) fn all_callees(&self) -> &[usize] {
        &self.all_callees
    }

    #[cfg(test)]
    pub(super) const fn arg_shape(&self) -> InlineArgShape {
        self.arg_shape
    }

    #[cfg(test)]
    pub(super) const fn direct_return(&self) -> InlineDirectReturn {
        self.direct_return
    }

    #[cfg(test)]
    pub(super) const fn control_flow(&self) -> InlineControlFlow {
        self.control_flow
    }

    /// Private scratch slots occupied by this callee's compacted locals + optional formal snapshots.
    pub(super) const fn body_scratch_slots(&self) -> usize {
        if !matches!(self.direct_return, InlineDirectReturn::None) {
            return 0;
        }
        self.dag.compact_locals + self.arg_shape.snapshot_slots()
    }

    /// Number of 8-byte stack slots required in the outer caller's scratch frame.
    pub(super) fn scratch_slots(&self) -> usize {
        let bookkeep = usize::from(self.any_branches)
            + usize::from(self.any_branches && !self.nested_plans.is_empty());
        self.body_scratch_slots() + self.max_nested_body_slots + bookkeep
    }

    /// Peak stack register words this inline tree would occupy as real VM activations.
    pub(super) const fn required_frame_words(&self) -> usize {
        self.required_frame_words
    }

    /// Compact compile-time cost used to bound guarded multi-identity specialization.
    pub(super) const fn cost(&self) -> InlineCost {
        self.cost
    }
}

/// Validate whether the `op_call` at `call_pc` targets a pure scalar/numeric leaf
/// (or bounded depth-2 wrapper calling only pure leaves) safe to inline into
/// `caller_function_index`. Supports both statically immutable `Callee::Function`
/// sites and monomorphically observed dynamic callee sites guarded via `guard_const_slot`.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan_inline_callee(
    script: &Script,
    caller_function_index: Option<usize>,
    caller_locals: usize,
    caller_params: usize,
    caller_dst: usize,
    call_pc: usize,
    callee_raw_reg: i32,
    arg_source: InlineArgSource,
    observed_monomorphic_callee: Option<usize>,
    next_guard_const_slot: usize,
    deny_mod: bool,
) -> Option<InlineCalleePlan> {
    let mut ancestors = Vec::with_capacity(MAX_INLINE_DEPTH + 1);
    if let Some(caller_idx) = caller_function_index {
        ancestors.push(caller_idx);
    }
    plan_inline_callee_at_depth(
        script,
        caller_function_index,
        caller_locals,
        caller_params,
        caller_dst,
        call_pc,
        callee_raw_reg,
        arg_source,
        observed_monomorphic_callee,
        next_guard_const_slot,
        1,
        &ancestors,
        deny_mod,
    )
}

#[allow(clippy::too_many_arguments)]
fn plan_inline_callee_at_depth(
    script: &Script,
    caller_function_index: Option<usize>,
    caller_locals: usize,
    caller_params: usize,
    caller_dst: usize,
    call_pc: usize,
    callee_raw_reg: i32,
    arg_source: InlineArgSource,
    observed_monomorphic_callee: Option<usize>,
    next_guard_const_slot: usize,
    depth: usize,
    ancestors: &[usize],
    deny_mod: bool,
) -> Option<InlineCalleePlan> {
    if depth > MAX_INLINE_DEPTH
        || caller_dst >= caller_locals
        || !arg_source.validate_in_bounds(caller_locals)
    {
        return None;
    }
    let first_arg = FIRST_ARGUMENT_REGISTER as usize;
    let (callee_index, guard) = if let Some((target_reg, Some(static_idx))) =
        script.block_call_target(caller_function_index, call_pc)
    {
        if target_reg != callee_raw_reg {
            return None;
        }
        (static_idx, InlineCalleeGuard::Static)
    } else if depth == 1
        && let Some(dyn_idx) = observed_monomorphic_callee
    {
        let callee_vreg = VirtualRegister::from_offset(callee_raw_reg)?;
        let caller_arg_limit = first_arg + caller_params;
        match callee_vreg {
            VirtualRegister::Local(slot) if (slot as usize) < caller_locals => {}
            VirtualRegister::Argument(slot)
                if (slot as usize) >= first_arg && (slot as usize) < caller_arg_limit => {}
            _ => return None,
        }
        (
            dyn_idx,
            InlineCalleeGuard::DynamicMonomorphic {
                callee_vreg,
                guard_const_slot: next_guard_const_slot,
            },
        )
    } else {
        return None;
    };
    if ancestors.contains(&callee_index) {
        return None;
    }
    if !script.is_direct_chain_callee(callee_index)
        || script.block_has_handlers(Some(callee_index))
        || script.block_has_eval_sites(Some(callee_index))
    {
        return None;
    }
    let callee_view = script.function_block(callee_index)?;
    let callee_locals = callee_view.locals();
    let callee_params = callee_view.parameters();
    if callee_locals > MAX_INLINE_LOCALS || callee_params > MAX_INLINE_PARAMS {
        return None;
    }
    let bytecode = callee_view.bytecode();
    let bytes = &bytecode.bytes;
    let lookup = |offset: usize| bytecode.out_of_line.get(&offset).copied();
    if bytes.is_empty() || validate_branches(bytes, lookup).is_err() {
        return None;
    }
    let scalar_constants: Vec<u64> = callee_view
        .constants()
        .iter()
        .map(|value| match value {
            RuntimeValue::Scalar(word) if is_valid_js_scalar(*word) => Some(word.raw()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;

    let first_arg = FIRST_ARGUMENT_REGISTER as usize;
    let arg_limit = first_arg + callee_params;
    let const_len = scalar_constants.len();
    let mut max_read_param = 0usize;
    let mut writes_formal_arg = false;
    let check_src = |inst: Instruction<'_>,
                     idx: usize,
                     max_read_param: &mut usize|
     -> Option<VirtualRegister> {
        let raw = inst.register(idx)?;
        let vreg = VirtualRegister::from_offset(raw)?;
        match vreg {
            VirtualRegister::Local(slot) if (slot as usize) < callee_locals => Some(vreg),
            VirtualRegister::Argument(slot)
                if (slot as usize) >= first_arg && (slot as usize) < arg_limit =>
            {
                let param_idx = (slot as usize) - first_arg;
                *max_read_param = (*max_read_param).max(param_idx + 1);
                Some(vreg)
            }
            VirtualRegister::Constant(slot) if (slot as usize) < const_len => Some(vreg),
            _ => None,
        }
    };
    let check_dst = |inst: Instruction<'_>,
                     idx: usize,
                     max_read_param: &mut usize,
                     writes_formal_arg: &mut bool|
     -> Option<VirtualRegister> {
        let raw = inst.register(idx)?;
        let vreg = VirtualRegister::from_offset(raw)?;
        match vreg {
            VirtualRegister::Local(slot) if (slot as usize) < callee_locals => Some(vreg),
            VirtualRegister::Argument(slot)
                if (slot as usize) >= first_arg && (slot as usize) < arg_limit =>
            {
                let param_idx = (slot as usize) - first_arg;
                *max_read_param = (*max_read_param).max(param_idx + 1);
                *writes_formal_arg = true;
                Some(vreg)
            }
            _ => None,
        }
    };

    let mut inst_count = 0usize;
    let mut straight_line_count: Option<usize> = None;
    let mut has_branches = false;
    let mut has_ret = false;
    let mut last_terminates = false;
    let mut starts_with_enter = false;
    let mut valid_pcs = BTreeSet::new();
    let mut forward_targets = Vec::new();
    let mut nested_plans: HashMap<usize, InlineCalleePlan> = HashMap::new();
    let mut nested_any_branches = false;
    let mut total_nested_max_body_insts = 0usize;
    let mut reachable_straight_nested_insts = 0usize;
    let mut straight_line_nested_calls = 0u32;
    let mut max_nested_body_slots = 0usize;
    let mut max_nested_frame_words = 0usize;
    let mut all_callees_set = BTreeSet::new();
    all_callees_set.insert(callee_index);
    let mut next_ancestors = Vec::with_capacity(ancestors.len() + 1);
    next_ancestors.extend_from_slice(ancestors);
    next_ancestors.push(callee_index);

    for item in instructions(bytes) {
        let inst = item.ok()?;
        inst_count += 1;
        if inst_count > MAX_INLINE_INSTRUCTIONS {
            return None;
        }
        let pc = inst.offset();
        valid_pcs.insert(pc);
        let name = inst.opcode().name;
        if inst_count == 1 && name == "op_enter" {
            starts_with_enter = true;
        }
        last_terminates = false;
        match name {
            "op_enter" | "op_nop" => {}
            "op_mov"
            | "op_bitnot"
            | "op_unsigned"
            | "op_negate"
            | "op_not"
            | "op_to_numeric"
            | "op_to_number"
            | "op_eq_null"
            | "op_neq_null"
            | "op_is_undefined_or_null"
            | "op_is_boolean"
            | "op_is_number" => {
                check_dst(inst, 0, &mut max_read_param, &mut writes_formal_arg)?;
                check_src(inst, 1, &mut max_read_param)?;
            }
            "op_inc" | "op_dec" => {
                check_dst(inst, 0, &mut max_read_param, &mut writes_formal_arg)?;
            }
            "op_mod" if deny_mod => return None,
            "op_add" | "op_sub" | "op_mul" | "op_div" | "op_mod" | "op_bitand" | "op_bitor"
            | "op_bitxor" | "op_lshift" | "op_rshift" | "op_urshift" | "op_eq" | "op_neq"
            | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater"
            | "op_greatereq" => {
                check_dst(inst, 0, &mut max_read_param, &mut writes_formal_arg)?;
                check_src(inst, 1, &mut max_read_param)?;
                check_src(inst, 2, &mut max_read_param)?;
            }
            "op_call" => {
                // Bounded two-level leaf inlining: depth 1 (`mid`) may inline strictly pure
                // depth-2 leaf calls; depth 2 never permits further calls or unknown effects.
                if depth >= MAX_INLINE_DEPTH || nested_plans.len() >= MAX_NESTED_CALLS_PER_MID {
                    return None;
                }
                let Value::Register(dst_raw) = inst.operands().next()?.value else {
                    return None;
                };
                let VirtualRegister::Local(nested_dst) = VirtualRegister::from_offset(dst_raw)?
                else {
                    return None;
                };
                if (nested_dst as usize) >= callee_locals {
                    return None;
                }
                let Value::Register(nested_callee_raw) = inst.operands().nth(1)?.value else {
                    return None;
                };
                let Value::Unsigned(count) = inst.operands().nth(2)?.value else {
                    return None;
                };
                let Value::Unsigned(argv_offset) = inst.operands().nth(3)?.value else {
                    return None;
                };
                let count_usize = count as usize;
                let end = (argv_offset as usize).checked_sub(first_arg)?;
                if count_usize == 0 || end >= callee_locals || count_usize - 1 > end {
                    return None;
                }
                let nested_arg_source = InlineArgSource::InlineScratch {
                    base_slot: 0,
                    this_local: end,
                    arg_count: count_usize - 1,
                };
                let nested_plan = plan_inline_callee_at_depth(
                    script,
                    Some(callee_index),
                    callee_locals,
                    callee_params,
                    nested_dst as usize,
                    pc,
                    nested_callee_raw,
                    nested_arg_source,
                    None,
                    0,
                    depth + 1,
                    &next_ancestors,
                    // Nested leaves also compete with the active call window.
                    true,
                )?;
                nested_any_branches |= nested_plan.any_branches;
                total_nested_max_body_insts =
                    total_nested_max_body_insts.checked_add(nested_plan.max_body_insts)?;
                if !has_branches && !has_ret {
                    reachable_straight_nested_insts =
                        reachable_straight_nested_insts.checked_add(nested_plan.max_body_insts)?;
                    straight_line_nested_calls = straight_line_nested_calls.checked_add(1)?;
                }
                max_nested_body_slots = max_nested_body_slots.max(nested_plan.body_scratch_slots());
                max_nested_frame_words =
                    max_nested_frame_words.max(nested_plan.required_frame_words);
                for &nested_id in &nested_plan.all_callees {
                    all_callees_set.insert(nested_id);
                }
                nested_plans.insert(pc, nested_plan);
            }
            "op_jmp" => {
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                last_terminates = true;
                forward_targets.push(target);
            }
            "op_jtrue"
            | "op_jfalse"
            | "op_jeq_null"
            | "op_jneq_null"
            | "op_jundefined_or_null"
            | "op_jnundefined_or_null" => {
                check_src(inst, 0, &mut max_read_param)?;
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                forward_targets.push(target);
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                check_src(inst, 0, &mut max_read_param)?;
                check_src(inst, 1, &mut max_read_param)?;
                let target = resolve_target(inst, lookup).ok()?;
                if target <= pc {
                    return None;
                }
                has_branches = true;
                forward_targets.push(target);
            }
            "op_ret" => {
                check_src(inst, 0, &mut max_read_param)?;
                if !has_branches && straight_line_count.is_none() {
                    straight_line_count = Some(inst_count);
                }
                has_ret = true;
                last_terminates = true;
            }
            _ => return None,
        }
    }
    if !has_ret || !last_terminates {
        return None;
    }
    if (callee_locals > 0 || writes_formal_arg) && !starts_with_enter {
        return None;
    }
    if forward_targets.iter().any(|t| !valid_pcs.contains(t)) {
        return None;
    }

    let combined_insts = inst_count.checked_add(total_nested_max_body_insts)?;
    if combined_insts > MAX_INLINE_TOTAL_INSTRUCTIONS {
        return None;
    }

    // Classify forward-only control flow (straight-line, reconverging diamond, or early-return DAG)
    // and check whether a pure straight-line leaf qualifies for zero-scratch direct-return elision.
    let control_flow = if !has_branches {
        InlineControlFlow::StraightLine
    } else {
        let mut in_edges: HashMap<usize, usize> = HashMap::new();
        let mut prev_falls_through = false;
        for item in instructions(bytes) {
            let inst = item.ok()?;
            let pc = inst.offset();
            if prev_falls_through {
                *in_edges.entry(pc).or_insert(0) += 1;
            }
            let name = inst.opcode().name;
            prev_falls_through = !matches!(name, "op_jmp" | "op_ret");
            if name == "op_jmp" || name.starts_with("op_j") {
                let target = resolve_target(inst, lookup).ok()?;
                *in_edges.entry(target).or_insert(0) += 1;
            }
        }
        if in_edges.values().any(|&count| count >= 2) {
            InlineControlFlow::Diamond
        } else {
            InlineControlFlow::EarlyReturnDag
        }
    };

    let direct_return = if !has_branches && nested_plans.is_empty() && !writes_formal_arg {
        analyze_direct_return(bytes, callee_locals, first_arg, &scalar_constants)
    } else {
        InlineDirectReturn::None
    };

    let dag = analyze_inline_dag(
        bytes,
        lookup,
        callee_locals,
        first_arg,
        &scalar_constants,
        nested_plans.is_empty(),
        !has_branches && nested_plans.is_empty() && !writes_formal_arg,
    )?;

    let own_body_slots = if !matches!(direct_return, InlineDirectReturn::None) {
        0
    } else {
        dag.compact_locals + if writes_formal_arg { callee_params } else { 0 }
    };
    if own_body_slots.checked_add(max_nested_body_slots)? > MAX_INLINE_TOTAL_LOCALS {
        return None;
    }

    let any_branches = has_branches || nested_any_branches;
    let max_body_insts = if has_branches {
        inst_count.checked_add(total_nested_max_body_insts)?
    } else {
        straight_line_count?.checked_add(reachable_straight_nested_insts)?
    };
    let max_budget_cost = u32::try_from(1usize.checked_add(max_body_insts)?).ok()?;
    let actual_args = arg_source.arg_count();
    let own_frame_words = callee_locals + first_arg + callee_params.max(actual_args);
    let required_frame_words = own_frame_words.checked_add(max_nested_frame_words)?;
    let max_depth = if nested_plans.is_empty() { 1 } else { 2 };
    let arg_shape = InlineArgShape {
        formal_params: callee_params,
        actual_args,
        max_read_param,
        writes_formal_arg,
        dst_aliases_arg_window: arg_source.aliases_local(caller_dst),
    };
    let cost_bookkeep =
        usize::from(any_branches) + usize::from(any_branches && !nested_plans.is_empty());
    let cost_scratch_slots = own_body_slots
        .checked_add(max_nested_body_slots)?
        .checked_add(cost_bookkeep)?;
    let cost = InlineCost {
        body_insts: u32::try_from(max_body_insts).ok()?,
        budget: max_budget_cost,
        scratch_slots: u32::try_from(cost_scratch_slots).ok()?,
        frame_words: u32::try_from(required_frame_words).ok()?,
    };
    Some(InlineCalleePlan {
        callee_index,
        guard,
        locals: callee_locals,
        scalar_constants,
        arg_source,
        arg_shape,
        has_branches,
        any_branches,
        direct_return,
        control_flow,
        dag,
        max_body_insts,
        max_budget_cost,
        straight_line_nested_calls,
        required_frame_words,
        max_depth,
        max_nested_body_slots,
        nested_plans,
        all_callees: all_callees_set.into_iter().collect(),
        cost,
    })
}

fn analyze_inline_dag(
    bytes: &[u8],
    lookup: impl Fn(usize) -> Option<i32>,
    callee_locals: usize,
    first_arg: usize,
    scalar_constants: &[u64],
    allow_compact_remap: bool,
    allow_remat: bool,
) -> Option<InlineDagAnalysis> {
    let mut insts = Vec::new();
    let mut branch_targets = BTreeSet::new();
    for item in instructions(bytes) {
        let inst = item.ok()?;
        let name = inst.opcode().name;
        if name == "op_jmp" || name.starts_with("op_j") {
            let target = resolve_target(inst, &lookup).ok()?;
            branch_targets.insert(target);
        }
        insts.push(inst);
    }

    let mut reachable: HashSet<usize> = HashSet::new();
    let mut defined_in: HashMap<usize, u64> = HashMap::new();
    let mut known_int32_in: HashMap<usize, u64> = HashMap::new();
    let mut known_int32_at_pc: HashMap<usize, u64> = HashMap::new();
    let mut needs_init_mask = 0u64;
    let mut read_local_mask = 0u64;
    let mut non_mov_written_mask = 0u64;
    let mut bb_budget_before_pc: HashMap<usize, u32> = HashMap::new();
    let mut bb_budget_after_pc: HashMap<usize, u32> = HashMap::new();

    if let Some(first) = insts.first() {
        let pc0 = first.offset();
        reachable.insert(pc0);
        defined_in.insert(pc0, 0);
        known_int32_in.insert(pc0, 0);
    }

    let merge_edge = |target_pc: usize,
                      def: u64,
                      kint: u64,
                      reachable: &mut HashSet<usize>,
                      defined_in: &mut HashMap<usize, u64>,
                      known_int32_in: &mut HashMap<usize, u64>| {
        if reachable.insert(target_pc) {
            defined_in.insert(target_pc, def);
            known_int32_in.insert(target_pc, kint);
        } else {
            if let Some(d) = defined_in.get_mut(&target_pc) {
                *d &= def;
            }
            if let Some(k) = known_int32_in.get_mut(&target_pc) {
                *k &= kint;
            }
        }
    };

    let mut bb_count = 0u32;
    for (idx, inst) in insts.iter().enumerate() {
        let pc = inst.offset();
        if !reachable.contains(&pc) {
            bb_count = 0;
            continue;
        }
        let mut def = *defined_in.get(&pc).unwrap_or(&0);
        let mut kint = *known_int32_in.get(&pc).unwrap_or(&0);
        known_int32_at_pc.insert(pc, kint);

        let name = inst.opcode().name;
        bb_count += 1;

        let mut note_read = |reg_idx: usize, def_cur: u64| {
            if let Some(raw) = inst.register(reg_idx)
                && let Some(VirtualRegister::Local(slot)) = VirtualRegister::from_offset(raw)
            {
                let bit = 1u64 << (slot as usize);
                read_local_mask |= bit;
                if (def_cur & bit) == 0 {
                    needs_init_mask |= bit;
                }
            }
        };

        let mut note_write = |reg_idx: usize,
                              is_mov: bool,
                              produces_int32: bool,
                              def_cur: &mut u64,
                              kint_cur: &mut u64| {
            if let Some(raw) = inst.register(reg_idx)
                && let Some(VirtualRegister::Local(slot)) = VirtualRegister::from_offset(raw)
            {
                let bit = 1u64 << (slot as usize);
                *def_cur |= bit;
                if !is_mov {
                    non_mov_written_mask |= bit;
                }
                if produces_int32 {
                    *kint_cur |= bit;
                } else {
                    *kint_cur &= !bit;
                }
            }
        };

        let mut is_terminator_or_call = false;
        let mut falls_through = true;
        match name {
            "op_enter" | "op_nop" => {}
            "op_mov" => {
                note_read(1, def);
                let src_is_int32 = inst
                    .register(1)
                    .and_then(VirtualRegister::from_offset)
                    .is_some_and(|vreg| match vreg {
                        VirtualRegister::Local(s) => (kint & (1u64 << (s as usize))) != 0,
                        VirtualRegister::Constant(c) => {
                            ValueBits::from_raw(scalar_constants[c as usize]).is_int32()
                        }
                        VirtualRegister::Argument(_) => false,
                    });
                note_write(0, true, src_is_int32, &mut def, &mut kint);
            }
            "op_bitnot" | "op_unsigned" => {
                note_read(1, def);
                note_write(0, false, true, &mut def, &mut kint);
            }
            "op_negate"
            | "op_not"
            | "op_to_numeric"
            | "op_to_number"
            | "op_eq_null"
            | "op_neq_null"
            | "op_is_undefined_or_null"
            | "op_is_boolean"
            | "op_is_number" => {
                note_read(1, def);
                note_write(0, false, false, &mut def, &mut kint);
            }
            "op_inc" | "op_dec" => {
                note_read(0, def);
                note_write(0, false, false, &mut def, &mut kint);
            }
            "op_mod" | "op_bitand" | "op_bitor" | "op_bitxor" | "op_lshift" | "op_rshift"
            | "op_urshift" => {
                note_read(1, def);
                note_read(2, def);
                note_write(0, false, true, &mut def, &mut kint);
            }
            "op_add" | "op_sub" | "op_mul" | "op_div" | "op_eq" | "op_neq" | "op_stricteq"
            | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater" | "op_greatereq" => {
                note_read(1, def);
                note_read(2, def);
                note_write(0, false, false, &mut def, &mut kint);
            }
            "op_call" => {
                is_terminator_or_call = true;
                if let (Some(Value::Unsigned(count)), Some(Value::Unsigned(argv_offset))) = (
                    inst.operands().nth(2).map(|o| o.value),
                    inst.operands().nth(3).map(|o| o.value),
                ) && let Some(end) = (argv_offset as usize).checked_sub(first_arg)
                {
                    let arg_count = (count as usize).saturating_sub(1);
                    let start = end.saturating_sub(arg_count);
                    for slot in start..=end {
                        if slot < callee_locals {
                            let bit = 1u64 << slot;
                            read_local_mask |= bit;
                            if (def & bit) == 0 {
                                needs_init_mask |= bit;
                            }
                        }
                    }
                }
                note_write(0, false, false, &mut def, &mut kint);
            }
            "op_jmp" => {
                is_terminator_or_call = true;
                falls_through = false;
                let target = resolve_target(*inst, &lookup).ok()?;
                merge_edge(
                    target,
                    def,
                    kint,
                    &mut reachable,
                    &mut defined_in,
                    &mut known_int32_in,
                );
            }
            "op_jtrue"
            | "op_jfalse"
            | "op_jeq_null"
            | "op_jneq_null"
            | "op_jundefined_or_null"
            | "op_jnundefined_or_null" => {
                is_terminator_or_call = true;
                note_read(0, def);
                let target = resolve_target(*inst, &lookup).ok()?;
                merge_edge(
                    target,
                    def,
                    kint,
                    &mut reachable,
                    &mut defined_in,
                    &mut known_int32_in,
                );
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                is_terminator_or_call = true;
                note_read(0, def);
                note_read(1, def);
                let target = resolve_target(*inst, &lookup).ok()?;
                merge_edge(
                    target,
                    def,
                    kint,
                    &mut reachable,
                    &mut defined_in,
                    &mut known_int32_in,
                );
            }
            "op_ret" => {
                is_terminator_or_call = true;
                falls_through = false;
                note_read(0, def);
            }
            _ => return None,
        }

        if is_terminator_or_call {
            bb_budget_before_pc.insert(pc, bb_count);
            bb_count = 0;
        } else if let Some(next_inst) = insts.get(idx + 1)
            && branch_targets.contains(&next_inst.offset())
        {
            bb_budget_after_pc.insert(pc, bb_count);
            bb_count = 0;
        }

        if falls_through && let Some(next_inst) = insts.get(idx + 1) {
            merge_edge(
                next_inst.offset(),
                def,
                kint,
                &mut reachable,
                &mut defined_in,
                &mut known_int32_in,
            );
        }
    }

    // Build compact local slot mapping for leaf plans (preserving identity for depth-1 `mid`
    // frames whose nested calls index contiguous `[this_local - arg_count ..= this_local]` windows).
    let remat = if allow_remat {
        analyze_remat_constants(
            bytes,
            callee_locals,
            first_arg,
            scalar_constants,
            needs_init_mask,
        )
    } else {
        HashMap::new()
    };
    let mut remat_mask = 0u64;
    for &slot in remat.keys() {
        if (slot as usize) < 64 {
            remat_mask |= 1u64 << slot;
        }
    }
    let used_mask = (read_local_mask | non_mov_written_mask | needs_init_mask) & !remat_mask;
    let mut local_remap = vec![0u8; callee_locals];
    let compact_locals = if allow_compact_remap {
        let mut next = 0usize;
        for (slot, mapped) in local_remap.iter_mut().enumerate() {
            if (used_mask & (1u64 << slot)) != 0 {
                *mapped = u8::try_from(next).ok()?;
                next += 1;
            }
        }
        next
    } else {
        for (slot, mapped) in local_remap.iter_mut().enumerate() {
            *mapped = u8::try_from(slot).ok()?;
        }
        callee_locals
    };

    Some(InlineDagAnalysis {
        needs_init_mask,
        read_local_mask,
        local_remap,
        compact_locals,
        remat,
        known_int32_at_pc,
        bb_budget_before_pc,
        bb_budget_after_pc,
    })
}

/// Find straight-line locals whose only definition is a compile-time scalar constant and
/// which are never passed through an observable call argument window. Reads of such locals
/// rematerialize the immediate instead of occupying a scratch slot.
fn analyze_remat_constants(
    bytes: &[u8],
    callee_locals: usize,
    first_arg: usize,
    scalar_constants: &[u64],
    needs_init_mask: u64,
) -> HashMap<u16, u64> {
    let mut def_count = vec![0u32; callee_locals];
    let mut origin: Vec<Option<u64>> = vec![None; callee_locals];
    let mut poisoned = vec![false; callee_locals];
    let mut call_read_mask = 0u64;
    let const_len = scalar_constants.len();

    for item in instructions(bytes) {
        let Ok(inst) = item else {
            return HashMap::new();
        };
        let name = inst.opcode().name;
        let dst_slot = inst
            .register(0)
            .and_then(VirtualRegister::from_offset)
            .and_then(|vreg| match vreg {
                VirtualRegister::Local(slot) => Some(slot as usize),
                _ => None,
            });
        match name {
            "op_enter" | "op_nop" => {}
            "op_mov" => {
                let Some(dst) = dst_slot else {
                    continue;
                };
                if dst >= callee_locals {
                    continue;
                }
                def_count[dst] += 1;
                let src = inst
                    .register(1)
                    .and_then(VirtualRegister::from_offset)
                    .and_then(|vreg| match vreg {
                        VirtualRegister::Constant(idx) if (idx as usize) < const_len => {
                            Some(scalar_constants[idx as usize])
                        }
                        VirtualRegister::Local(idx)
                            if (idx as usize) < callee_locals && !poisoned[idx as usize] =>
                        {
                            origin[idx as usize]
                        }
                        _ => None,
                    });
                match src {
                    Some(raw) => origin[dst] = Some(raw),
                    None => poisoned[dst] = true,
                }
            }
            "op_call" => {
                if let (Some(Value::Unsigned(count)), Some(Value::Unsigned(argv_offset))) = (
                    inst.operands().nth(2).map(|o| o.value),
                    inst.operands().nth(3).map(|o| o.value),
                ) && let Some(end) = (argv_offset as usize).checked_sub(first_arg)
                {
                    let arg_count = (count as usize).saturating_sub(1);
                    let start = end.saturating_sub(arg_count);
                    for slot in start..=end {
                        if slot < 64 {
                            call_read_mask |= 1u64 << slot;
                        }
                    }
                }
            }
            _ => {
                if let Some(dst) = dst_slot
                    && dst < callee_locals
                {
                    def_count[dst] += 1;
                    poisoned[dst] = true;
                }
                // Read-only locals feeding an unsupported write still keep their origin.
            }
        }
    }

    let mut remat = HashMap::new();
    for slot in 0..callee_locals.min(64) {
        let bit = 1u64 << slot;
        if def_count[slot] == 1
            && !poisoned[slot]
            && (call_read_mask & bit) == 0
            && (needs_init_mask & bit) == 0
            && let Some(raw) = origin[slot]
        {
            remat.insert(slot as u16, raw);
        }
    }
    remat
}

fn const_scalar(plan: &InlineCalleePlan, vreg: VirtualRegister) -> Option<InlineConstScalar> {
    let raw = match vreg {
        VirtualRegister::Constant(idx) => plan.scalar_constants[idx as usize],
        VirtualRegister::Local(slot) => *plan.dag.remat.get(&(slot as u16))?,
        VirtualRegister::Argument(_) => return None,
    };
    if raw <= VALUE_UNDEFINED {
        Some(InlineConstScalar::Misc(raw))
    } else {
        let bits = ValueBits::from_raw(raw);
        if bits.is_int32() {
            Some(InlineConstScalar::Int32(raw as i32))
        } else {
            bits.as_double()
                .map(|d| InlineConstScalar::Double(d.to_bits()))
        }
    }
}

fn const_number_f64_bits(plan: &InlineCalleePlan, vreg: VirtualRegister) -> Option<u64> {
    match const_scalar(plan, vreg)? {
        InlineConstScalar::Int32(i) => Some((i as f64).to_bits()),
        InlineConstScalar::Double(bits) => Some(bits),
        InlineConstScalar::Misc(_) => None,
    }
}

fn is_known_int32(plan: &InlineCalleePlan, known_int32: u64, vreg: VirtualRegister) -> bool {
    match vreg {
        VirtualRegister::Local(slot) => (known_int32 & (1u64 << (slot as usize))) != 0,
        VirtualRegister::Constant(_) => {
            matches!(const_scalar(plan, vreg), Some(InlineConstScalar::Int32(_)))
        }
        VirtualRegister::Argument(_) => false,
    }
}

fn emit_sub_budget(enc: &mut X86_64Encoder, count: u32) {
    if count == 1 {
        enc.decq_r(Gpr::R13);
    } else if count > 1 {
        enc.subq_ir(count as i32, Gpr::R13);
    }
}

/// Prove whether a straight-line, side-effect-free leaf directly returns a scalar constant
/// or unmodified formal parameter (enabling zero-scratch, zero-bailout direct-return emission).
fn analyze_direct_return(
    bytes: &[u8],
    callee_locals: usize,
    first_arg: usize,
    scalar_constants: &[u64],
) -> InlineDirectReturn {
    let mut origins: Vec<InlineDirectReturn> = vec![InlineDirectReturn::None; callee_locals];
    for item in instructions(bytes) {
        let Ok(inst) = item else {
            return InlineDirectReturn::None;
        };
        match inst.opcode().name {
            "op_enter" => {
                origins.fill(InlineDirectReturn::Constant(VALUE_UNDEFINED));
            }
            "op_nop" => {}
            "op_mov" => {
                let Some(dst_raw) = inst.register(0) else {
                    return InlineDirectReturn::None;
                };
                let Some(src_raw) = inst.register(1) else {
                    return InlineDirectReturn::None;
                };
                let Some(VirtualRegister::Local(dst_slot)) = VirtualRegister::from_offset(dst_raw)
                else {
                    return InlineDirectReturn::None;
                };
                let Some(src_vreg) = VirtualRegister::from_offset(src_raw) else {
                    return InlineDirectReturn::None;
                };
                let origin = match src_vreg {
                    VirtualRegister::Local(slot) => origins[slot as usize],
                    VirtualRegister::Argument(slot) => {
                        InlineDirectReturn::Param((slot as usize) - first_arg)
                    }
                    VirtualRegister::Constant(slot) => {
                        InlineDirectReturn::Constant(scalar_constants[slot as usize])
                    }
                };
                origins[dst_slot as usize] = origin;
            }
            "op_ret" => {
                let Some(ret_raw) = inst.register(0) else {
                    return InlineDirectReturn::None;
                };
                let Some(ret_vreg) = VirtualRegister::from_offset(ret_raw) else {
                    return InlineDirectReturn::None;
                };
                return match ret_vreg {
                    VirtualRegister::Local(slot) => origins[slot as usize],
                    VirtualRegister::Argument(slot) => {
                        InlineDirectReturn::Param((slot as usize) - first_arg)
                    }
                    VirtualRegister::Constant(slot) => {
                        InlineDirectReturn::Constant(scalar_constants[slot as usize])
                    }
                };
            }
            _ => return InlineDirectReturn::None,
        }
    }
    InlineDirectReturn::None
}

fn emit_inline_load_vreg(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    base_slot: usize,
    vreg: VirtualRegister,
    dst: Gpr,
) -> Result<(), CompileError> {
    match vreg {
        VirtualRegister::Local(index) => {
            if let Some(raw) = plan.dag.remat.get(&(index as u16)) {
                if *raw <= u32::MAX as u64 {
                    enc.movl_i32r(*raw as i32, dst);
                } else {
                    enc.movq_i64r(*raw, dst);
                }
            } else {
                let mapped = plan.dag.local_remap[index as usize] as usize;
                enc.movq_mr(slot_disp(base_slot + mapped)?, Gpr::Rsp, dst);
            }
        }
        VirtualRegister::Argument(offset) => {
            let param_idx = (offset as usize) - (FIRST_ARGUMENT_REGISTER as usize);
            if plan.arg_shape.writes_formal_arg {
                let snap_slot = base_slot + plan.dag.compact_locals + param_idx;
                enc.movq_mr(slot_disp(snap_slot)?, Gpr::Rsp, dst);
            } else {
                plan.arg_source.emit_load_actual(enc, param_idx, dst)?;
            }
        }
        VirtualRegister::Constant(index) => {
            let raw = plan.scalar_constants[index as usize];
            if raw <= u32::MAX as u64 {
                enc.movl_i32r(raw as i32, dst);
            } else {
                enc.movq_i64r(raw, dst);
            }
        }
    }
    Ok(())
}

fn emit_inline_store_dst(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    base_slot: usize,
    src: Gpr,
    dst: VirtualRegister,
) -> Result<(), CompileError> {
    match dst {
        VirtualRegister::Local(local_index) => {
            let mapped = plan.dag.local_remap[local_index as usize] as usize;
            enc.movq_rm(src, slot_disp(base_slot + mapped)?, Gpr::Rsp);
        }
        VirtualRegister::Argument(offset) => {
            debug_assert!(plan.arg_shape.writes_formal_arg);
            let param_idx = (offset as usize) - (FIRST_ARGUMENT_REGISTER as usize);
            let snap_slot = base_slot + plan.dag.compact_locals + param_idx;
            enc.movq_rm(src, slot_disp(snap_slot)?, Gpr::Rsp);
        }
        VirtualRegister::Constant(_) => unreachable!("validated inline destination"),
    }
    Ok(())
}

/// Load a numeric operand into `xmm`, folding compile-time scalar constants directly to
/// IEEE-754 bits without tag guards or bailout branches.
fn emit_inline_vreg_to_xmm(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    base_slot: usize,
    vreg: VirtualRegister,
    xmm: Xmm,
    tmp_gpr: Gpr,
    bailouts: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    if let Some(fbits) = const_number_f64_bits(plan, vreg) {
        if fbits == 0 {
            enc.xorl_rr(tmp_gpr, tmp_gpr);
        } else {
            enc.movq_i64r(fbits, tmp_gpr);
        }
        enc.movq_gpr_xmm(tmp_gpr, xmm);
        return Ok(());
    }
    emit_inline_load_vreg(enc, plan, base_slot, vreg, tmp_gpr)?;
    let not_num = enc
        .extract_number_to_xmm(tmp_gpr, Gpr::Rcx, xmm, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    bailouts.push(not_num);
    Ok(())
}

/// Emit SSE2 double binary arithmetic (`add`, `sub`, `mul`, `div`) directly from `lhs` and `rhs`
/// `VirtualRegister`s, folding numeric constants without redundant tag checks.
fn emit_inline_double_binary_vregs(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    base_slot: usize,
    op: &str,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    bailouts: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    emit_inline_vreg_to_xmm(enc, plan, base_slot, lhs, Xmm::Xmm0, Gpr::Rsi, bailouts)?;
    emit_inline_vreg_to_xmm(enc, plan, base_slot, rhs, Xmm::Xmm1, Gpr::Rdx, bailouts)?;
    match op {
        "op_add" => enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        "op_sub" => enc.subsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        "op_mul" => enc.mulsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        "op_div" => enc.divsd_rr(Xmm::Xmm1, Xmm::Xmm0),
        _ => unreachable!("unsupported double binary op {op}"),
    }
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Emit IEEE-754 double comparison branch directly from `lhs` and `rhs` `VirtualRegister`s,
/// folding compile-time numeric constants directly to XMM bits without tag guards.
#[allow(clippy::too_many_arguments)]
fn emit_inline_double_compare_branch_vregs(
    enc: &mut X86_64Encoder,
    plan: &InlineCalleePlan,
    base_slot: usize,
    op: &str,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    target_bc: usize,
    bailouts: &mut Vec<BranchSite>,
    inline_jumps: &mut Vec<(BranchSite, usize)>,
) -> Result<(), CompileError> {
    emit_inline_vreg_to_xmm(enc, plan, base_slot, lhs, Xmm::Xmm0, Gpr::Rsi, bailouts)?;
    emit_inline_vreg_to_xmm(enc, plan, base_slot, rhs, Xmm::Xmm1, Gpr::Rdx, bailouts)?;
    emit_inline_ucomisd_branch(enc, op, target_bc, inline_jumps)
}

/// Emit IEEE-754 double comparison value (`0` or `1` in `Rax`) from boxed numbers in
/// `Rsi` (lhs) and `Rdx` (rhs). Unordered (`NaN`) returns `0` for `<, <=, >, >=, ==, ===`
/// and `1` for `!=, !==`. Non-number operands bail out.
fn emit_inline_double_compare_value(
    enc: &mut X86_64Encoder,
    op: &str,
    bailouts: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    let lhs_not_num = enc
        .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    bailouts.push(lhs_not_num);
    let rhs_not_num = enc
        .extract_number_to_xmm(Gpr::Rdx, Gpr::Rcx, Xmm::Xmm1, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    bailouts.push(rhs_not_num);

    match op {
        "op_less" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::Above, Gpr::Rax);
        }
        "op_lesseq" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            enc.setcc_r(Condition::AboveOrEqual, Gpr::Rax);
        }
        "op_greater" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::Above, Gpr::Rax);
        }
        "op_greatereq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::AboveOrEqual, Gpr::Rax);
        }
        "op_eq" | "op_stricteq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::Equal, Gpr::Rax);
            enc.setcc_r(Condition::NotParity, Gpr::Rcx);
            enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
            enc.movzbl_rr(Gpr::Rcx, Gpr::Rcx);
            enc.andl_rr(Gpr::Rcx, Gpr::Rax);
        }
        "op_neq" | "op_nstricteq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            enc.setcc_r(Condition::NotEqual, Gpr::Rax);
            enc.setcc_r(Condition::Parity, Gpr::Rcx);
            enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
            enc.movzbl_rr(Gpr::Rcx, Gpr::Rcx);
            enc.orl_rr(Gpr::Rcx, Gpr::Rax);
        }
        _ => unreachable!("unsupported double compare op {op}"),
    }
    Ok(())
}

/// Emit IEEE-754 double conditional jump to `target_bc` from boxed numbers in
/// `Rsi` (lhs) and `Rdx` (rhs), preserving unordered `NaN` semantics for all 12
/// relational and equality branch opcodes.
fn emit_inline_double_compare_branch(
    enc: &mut X86_64Encoder,
    op: &str,
    target_bc: usize,
    bailouts: &mut Vec<BranchSite>,
    inline_jumps: &mut Vec<(BranchSite, usize)>,
) -> Result<(), CompileError> {
    let lhs_not_num = enc
        .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    bailouts.push(lhs_not_num);
    let rhs_not_num = enc
        .extract_number_to_xmm(Gpr::Rdx, Gpr::Rcx, Xmm::Xmm1, Gpr::R14)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    bailouts.push(rhs_not_num);
    emit_inline_ucomisd_branch(enc, op, target_bc, inline_jumps)
}

fn emit_inline_ucomisd_branch(
    enc: &mut X86_64Encoder,
    op: &str,
    target_bc: usize,
    inline_jumps: &mut Vec<(BranchSite, usize)>,
) -> Result<(), CompileError> {
    match op {
        "op_jless" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            inline_jumps.push((enc.ja_rel32(), target_bc));
        }
        "op_jlesseq" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            inline_jumps.push((enc.jae_rel32(), target_bc));
        }
        "op_jgreater" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            inline_jumps.push((enc.ja_rel32(), target_bc));
        }
        "op_jgreatereq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            inline_jumps.push((enc.jae_rel32(), target_bc));
        }
        "op_jnless" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            inline_jumps.push((enc.jbe_rel32(), target_bc));
        }
        "op_jnlesseq" => {
            enc.ucomisd_rr(Xmm::Xmm0, Xmm::Xmm1);
            inline_jumps.push((enc.jb_rel32(), target_bc));
        }
        "op_jngreater" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            inline_jumps.push((enc.jbe_rel32(), target_bc));
        }
        "op_jngreatereq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            inline_jumps.push((enc.jb_rel32(), target_bc));
        }
        "op_jeq" | "op_jstricteq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            let is_nan = enc.jp_rel32();
            inline_jumps.push((enc.je_rel32(), target_bc));
            let after = enc.len();
            enc.patch_rel32(is_nan, after)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        "op_jneq" | "op_jnstricteq" => {
            enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
            inline_jumps.push((enc.jp_rel32(), target_bc));
            inline_jumps.push((enc.jne_rel32(), target_bc));
        }
        _ => unreachable!("unsupported double branch op {op}"),
    }
    Ok(())
}

enum InlineRetTarget {
    /// Level-1 return: commit budget + `ctx.inlined_calls` and store into outer caller local.
    OuterCallerLocal {
        caller_dst: u32,
        straight_line_budget_cost: u32,
        straight_line_total_calls: u32,
    },
    /// Level-2 return: store into enclosing level-1 scratch local and bump nested-call counter.
    MidScratchLocal { mid_base_slot: usize, mid_dst: u32 },
}

/// Emit an inline x86-64 copy of a validated pure leaf (or bounded depth-2 wrapper)
/// directly at `caller_pc`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_inlined_scalar_leaf(
    enc: &mut X86_64Encoder,
    script: &Script,
    plan: &InlineCalleePlan,
    callee_view: BlockView<'_>,
    caller_dst: u32,
    caller_pc: usize,
    resume_pc: usize,
    pending_calls: &mut Vec<PendingCall>,
    guard_miss: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    if let InlineCalleeGuard::DynamicMonomorphic {
        callee_vreg,
        guard_const_slot,
    } = plan.guard
    {
        // Guard dynamic callee identity against the per-activation expected handle word
        // populated by `BaselineTier` in `[r12 + guard_const_slot * 8]` (0 = absent/mismatch).
        // Any changed target, Proxy, bound function, or non-callable exits cleanly at `caller_pc`
        // before touching budget or any caller state.
        emit_load_vreg(enc, callee_vreg, Gpr::Rax)?;
        enc.movq_mr(slot_disp(guard_const_slot)?, Gpr::R12, Gpr::Rcx);
        enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
        guard_miss.push(enc.jne_rel32());
    }

    enc.cmpq_ir(plan.max_budget_cost as i32, Gpr::R13);
    let tight_budget = enc.jb_rel32();
    pending_calls.push(PendingCall {
        site: tight_budget,
        pc: caller_pc,
        resume_pc,
    });

    let base_slot = 0usize;
    let nested_base_slot = plan.body_scratch_slots();
    let saved_budget_slot = nested_base_slot + plan.max_nested_body_slots;
    let saved_budget_disp = slot_disp(saved_budget_slot)?;
    let track_per_inst_budget = plan.any_branches;
    let nested_calls_disp = if track_per_inst_budget && !plan.nested_plans.is_empty() {
        Some(slot_disp(saved_budget_slot + 1)?)
    } else {
        None
    };

    if track_per_inst_budget {
        enc.movq_rm(Gpr::R13, saved_budget_disp, Gpr::Rsp);
        enc.decq_r(Gpr::R13);
        if let Some(disp) = nested_calls_disp {
            enc.xorl_rr(Gpr::Rax, Gpr::Rax);
            enc.movq_rm(Gpr::Rax, disp, Gpr::Rsp);
        }
    }

    let mut bailouts: Vec<BranchSite> = Vec::new();
    let ret_target = InlineRetTarget::OuterCallerLocal {
        caller_dst,
        straight_line_budget_cost: plan.max_budget_cost,
        straight_line_total_calls: 1 + plan.straight_line_nested_calls,
    };
    let inline_rets = emit_inline_body(
        enc,
        script,
        plan,
        callee_view,
        base_slot,
        nested_base_slot,
        track_per_inst_budget,
        nested_calls_disp,
        ret_target,
        &mut bailouts,
    )?;

    if track_per_inst_budget && !bailouts.is_empty() {
        let bailout_pos = enc.len();
        for site in bailouts {
            enc.patch_rel32(site, bailout_pos)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        enc.movq_mr(saved_budget_disp, Gpr::Rsp, Gpr::R13);
        let fallback_jmp = enc.jmp_rel32();
        pending_calls.push(PendingCall {
            site: fallback_jmp,
            pc: caller_pc,
            resume_pc,
        });
    } else {
        for site in bailouts {
            pending_calls.push(PendingCall {
                site,
                pc: caller_pc,
                resume_pc,
            });
        }
    }

    let done_pos = enc.len();
    for ret_jmp in inline_rets {
        enc.patch_rel32(ret_jmp, done_pos)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

/// Emit one or two guarded inlined bodies for a single dynamic call site.
///
/// Each alternative is entered only when its callee-identity guard matches; a mismatch
/// falls through to the next alternative, and the last mismatch jumps to the ordinary
/// call handoff at `caller_pc`. Budget-tight and body bailouts always jump straight to
/// the handoff, so a matched guard never retries a different callee. All alternatives
/// share one scratch frame sized by the maximum candidate.
pub(super) fn emit_inlined_call_site(
    enc: &mut X86_64Encoder,
    script: &Script,
    plans: &[InlineCalleePlan],
    caller_dst: u32,
    caller_pc: usize,
    resume_pc: usize,
    pending_calls: &mut Vec<PendingCall>,
) -> Result<(), CompileError> {
    let mut done_jumps: Vec<BranchSite> = Vec::new();
    let mut next_alt: Vec<BranchSite> = Vec::new();
    let mut emitted_any = false;
    for plan in plans {
        let Some(callee_view) = script.function_block(plan.callee_index()) else {
            continue;
        };
        let entry = enc.len();
        for site in next_alt.drain(..) {
            enc.patch_rel32(site, entry)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        let mut guard_miss: Vec<BranchSite> = Vec::new();
        emit_inlined_scalar_leaf(
            enc,
            script,
            plan,
            callee_view,
            caller_dst,
            caller_pc,
            resume_pc,
            pending_calls,
            &mut guard_miss,
        )?;
        done_jumps.push(enc.jmp_rel32());
        next_alt = guard_miss;
        emitted_any = true;
    }

    let had_guard_miss = !next_alt.is_empty();
    let fallback = enc.len();
    for site in next_alt {
        enc.patch_rel32(site, fallback)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    if had_guard_miss || !emitted_any {
        let site = enc.jmp_rel32();
        pending_calls.push(PendingCall {
            site,
            pc: caller_pc,
            resume_pc,
        });
    }

    let done = enc.len();
    for site in done_jumps {
        enc.patch_rel32(site, done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_inline_body(
    enc: &mut X86_64Encoder,
    script: &Script,
    plan: &InlineCalleePlan,
    callee_view: BlockView<'_>,
    base_slot: usize,
    nested_base_slot: usize,
    track_per_inst_budget: bool,
    nested_calls_disp: Option<i32>,
    ret_target: InlineRetTarget,
    bailouts: &mut Vec<BranchSite>,
) -> Result<Vec<BranchSite>, CompileError> {
    if !matches!(plan.direct_return, InlineDirectReturn::None) {
        match plan.direct_return {
            InlineDirectReturn::Constant(raw) => {
                if raw <= u32::MAX as u64 {
                    enc.movl_i32r(raw as i32, Gpr::Rax);
                } else {
                    enc.movq_i64r(raw, Gpr::Rax);
                }
            }
            InlineDirectReturn::Param(param_idx) => {
                plan.arg_source.emit_load_actual(enc, param_idx, Gpr::Rax)?;
            }
            InlineDirectReturn::None => unreachable!(),
        }
        match ret_target {
            InlineRetTarget::OuterCallerLocal {
                caller_dst,
                straight_line_budget_cost,
                straight_line_total_calls,
            } => {
                enc.subq_ir(straight_line_budget_cost as i32, Gpr::R13);
                enc.movq_mr(CTX_INLINED_CALLS_OFFSET, Gpr::R15, Gpr::Rcx);
                enc.addq_ir(straight_line_total_calls as i32, Gpr::Rcx);
                enc.movq_rm(Gpr::Rcx, CTX_INLINED_CALLS_OFFSET, Gpr::R15);
                emit_store_local(enc, Gpr::Rax, caller_dst)?;
            }
            InlineRetTarget::MidScratchLocal {
                mid_base_slot,
                mid_dst,
            } => {
                if track_per_inst_budget {
                    enc.subq_ir(plan.max_body_insts as i32, Gpr::R13);
                    if let Some(disp) = nested_calls_disp {
                        enc.movq_mr(disp, Gpr::Rsp, Gpr::Rcx);
                        enc.addq_ir(1, Gpr::Rcx);
                        enc.movq_rm(Gpr::Rcx, disp, Gpr::Rsp);
                    }
                }
                enc.movq_rm(
                    Gpr::Rax,
                    slot_disp(mid_base_slot + mid_dst as usize)?,
                    Gpr::Rsp,
                );
            }
        }
        return Ok(Vec::new());
    }

    let bytecode = callee_view.bytecode();
    let bytes = &bytecode.bytes;
    let lookup = |offset: usize| bytecode.out_of_line.get(&offset).copied();
    let mut inline_bc_to_native: HashMap<usize, usize> = HashMap::new();
    let mut inline_jumps: Vec<(BranchSite, usize)> = Vec::new();
    let mut inline_rets: Vec<BranchSite> = Vec::new();

    let decode_vreg = |inst: Instruction<'_>, idx: usize| -> VirtualRegister {
        VirtualRegister::from_offset(inst.register(idx).expect("validated inline reg"))
            .expect("validated inline vreg")
    };

    for item in instructions(bytes) {
        let inst = item.map_err(|e| CompileError::Refused(RefusalReason::Decode(e)))?;
        let pc = inst.offset();
        inline_bc_to_native.insert(pc, enc.len());
        let known_int32 = plan.dag.known_int32_at_pc.get(&pc).copied().unwrap_or(0);
        if track_per_inst_budget && let Some(&bb_cost) = plan.dag.bb_budget_before_pc.get(&pc) {
            emit_sub_budget(enc, bb_cost);
        }
        let name = inst.opcode().name;
        match name {
            "op_enter" => {
                if plan.dag.needs_init_mask != 0 {
                    enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::Rax);
                    for slot in 0..plan.locals {
                        if (plan.dag.needs_init_mask & (1u64 << slot)) != 0 {
                            let mapped = plan.dag.local_remap[slot] as usize;
                            enc.movq_rm(Gpr::Rax, slot_disp(base_slot + mapped)?, Gpr::Rsp);
                        }
                    }
                }
                if plan.arg_shape.writes_formal_arg {
                    for param_idx in 0..plan.arg_shape.formal_params {
                        plan.arg_source.emit_load_actual(enc, param_idx, Gpr::Rax)?;
                        enc.movq_rm(
                            Gpr::Rax,
                            slot_disp(base_slot + plan.dag.compact_locals + param_idx)?,
                            Gpr::Rsp,
                        );
                    }
                }
            }
            "op_nop" => {}
            "op_mov" => {
                let dst = decode_vreg(inst, 0);
                let remat_dst = matches!(
                    dst,
                    VirtualRegister::Local(slot) if plan.dag.remat.contains_key(&(slot as u16))
                );
                // Elide dead `op_mov` to unread write-only locals (e.g. parameter `ready`
                // flags) and constant-def copies that are rematerialized at every read.
                if remat_dst
                    || matches!(
                        dst,
                        VirtualRegister::Local(slot)
                            if (plan.dag.read_local_mask & (1u64 << (slot as usize))) == 0
                    )
                {
                    // Budget is already accounted for in basic-block / straight-line totals.
                } else {
                    let src = decode_vreg(inst, 1);
                    emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rax)?;
                    emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
                }
            }
            "op_to_numeric" | "op_to_number" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rsi)?;
                if !is_known_int32(plan, known_int32, src)
                    && !matches!(const_scalar(plan, src), Some(InlineConstScalar::Double(_)))
                {
                    bailouts.push(enc.branch_if_not_number(Gpr::Rsi, Gpr::R14));
                }
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rsi, dst)?;
            }
            "op_add" | "op_sub" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                let lhs_is_dbl_const =
                    matches!(const_scalar(plan, lhs), Some(InlineConstScalar::Double(_)));
                let rhs_is_dbl_const =
                    matches!(const_scalar(plan, rhs), Some(InlineConstScalar::Double(_)));
                if lhs_is_dbl_const || rhs_is_dbl_const {
                    emit_inline_double_binary_vregs(
                        enc, plan, base_slot, name, lhs, rhs, bailouts,
                    )?;
                    emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
                } else {
                    let lhs_known_int = is_known_int32(plan, known_int32, lhs);
                    let rhs_known_int = is_known_int32(plan, known_int32, rhs);
                    let rhs_int_const = match const_scalar(plan, rhs) {
                        Some(InlineConstScalar::Int32(imm)) => Some(imm),
                        _ => None,
                    };
                    emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                    if rhs_int_const.is_none() {
                        emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                    }
                    let mut to_double = Vec::new();
                    if !lhs_known_int {
                        to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                    }
                    if !rhs_known_int {
                        to_double.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                    }
                    enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                    if let Some(imm) = rhs_int_const {
                        if name == "op_add" {
                            enc.addl_ir(imm, Gpr::Rax);
                        } else {
                            enc.subl_ir(imm, Gpr::Rax);
                        }
                    } else if name == "op_add" {
                        enc.addl_rr(Gpr::Rdx, Gpr::Rax);
                    } else {
                        enc.subl_rr(Gpr::Rdx, Gpr::Rax);
                    }
                    to_double.push(enc.jo_rel32());
                    enc.orq_rr(Gpr::R14, Gpr::Rax);
                    let done_int = enc.jmp_rel32();

                    let double_path = enc.len();
                    for br in to_double {
                        enc.patch_rel32(br, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_inline_double_binary_vregs(
                        enc, plan, base_slot, name, lhs, rhs, bailouts,
                    )?;

                    let store_label = enc.len();
                    enc.patch_rel32(done_int, store_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
                }
            }
            "op_mul" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                let lhs_is_dbl_const =
                    matches!(const_scalar(plan, lhs), Some(InlineConstScalar::Double(_)));
                let rhs_is_dbl_const =
                    matches!(const_scalar(plan, rhs), Some(InlineConstScalar::Double(_)));
                if lhs_is_dbl_const || rhs_is_dbl_const {
                    emit_inline_double_binary_vregs(
                        enc, plan, base_slot, "op_mul", lhs, rhs, bailouts,
                    )?;
                    emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
                } else {
                    let lhs_known_int = is_known_int32(plan, known_int32, lhs);
                    let rhs_known_int = is_known_int32(plan, known_int32, rhs);
                    emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                    emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                    let mut to_double = Vec::new();
                    if !lhs_known_int {
                        to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                    }
                    if !rhs_known_int {
                        to_double.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                    }
                    enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                    enc.imull_rr(Gpr::Rdx, Gpr::Rax);
                    to_double.push(enc.jo_rel32());
                    enc.testl_rr(Gpr::Rax, Gpr::Rax);
                    let non_zero = enc.jne_rel32();
                    enc.movl_rr(Gpr::Rsi, Gpr::Rcx);
                    enc.orl_rr(Gpr::Rdx, Gpr::Rcx);
                    to_double.push(enc.js_rel32());
                    let ok_pos = enc.len();
                    enc.patch_rel32(non_zero, ok_pos)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.orq_rr(Gpr::R14, Gpr::Rax);
                    let done_int = enc.jmp_rel32();

                    let double_path = enc.len();
                    for br in to_double {
                        enc.patch_rel32(br, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    emit_inline_double_binary_vregs(
                        enc, plan, base_slot, "op_mul", lhs, rhs, bailouts,
                    )?;

                    let store_label = enc.len();
                    enc.patch_rel32(done_int, store_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
                }
            }
            "op_div" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                emit_inline_double_binary_vregs(
                    enc, plan, base_slot, "op_div", lhs, rhs, bailouts,
                )?;
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_mod" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rcx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rcx, Gpr::R14));
                enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
                bailouts.push(enc.je_rel32());
                enc.cmpl_ir(-1, Gpr::Rcx);
                let not_neg_one = enc.jne_rel32();
                enc.cmpl_ir(i32::MIN, Gpr::Rsi);
                bailouts.push(enc.je_rel32());
                let do_div = enc.len();
                enc.patch_rel32(not_neg_one, do_div)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.cdq();
                enc.idivl_r(Gpr::Rcx);
                enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
                let non_zero_rem = enc.jne_rel32();
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                bailouts.push(enc.js_rel32());
                let ok_pos = enc.len();
                enc.patch_rel32(non_zero_rem, ok_pos)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.movl_rr(Gpr::Rdx, Gpr::Rax);
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_bitand" | "op_bitor" | "op_bitxor" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                let lhs_known_int = is_known_int32(plan, known_int32, lhs);
                let rhs_known_int = is_known_int32(plan, known_int32, rhs);
                let rhs_int_const = match const_scalar(plan, rhs) {
                    Some(InlineConstScalar::Int32(imm)) => Some(imm),
                    _ => None,
                };
                emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                if !lhs_known_int {
                    bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                }
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if let Some(imm) = rhs_int_const {
                    match name {
                        "op_bitand" => enc.andl_ir(imm, Gpr::Rax),
                        "op_bitor" => enc.orl_ir(imm, Gpr::Rax),
                        "op_bitxor" => enc.xorl_ir(imm, Gpr::Rax),
                        _ => unreachable!(),
                    }
                } else {
                    emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                    if !rhs_known_int {
                        bailouts.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                    }
                    match name {
                        "op_bitand" => enc.andl_rr(Gpr::Rdx, Gpr::Rax),
                        "op_bitor" => enc.orl_rr(Gpr::Rdx, Gpr::Rax),
                        "op_bitxor" => enc.xorl_rr(Gpr::Rdx, Gpr::Rax),
                        _ => unreachable!(),
                    }
                }
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_bitnot" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.notl_r(Gpr::Rax);
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_lshift" | "op_rshift" | "op_urshift" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rcx)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                bailouts.push(enc.branch_if_not_int32(Gpr::Rcx, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                match name {
                    "op_lshift" => enc.shll_cl_r(Gpr::Rax),
                    "op_rshift" => enc.sarl_cl_r(Gpr::Rax),
                    "op_urshift" => {
                        enc.shrl_cl_r(Gpr::Rax);
                        enc.testl_rr(Gpr::Rax, Gpr::Rax);
                        bailouts.push(enc.js_rel32());
                    }
                    _ => unreachable!(),
                }
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_unsigned" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rsi)?;
                bailouts.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                bailouts.push(enc.js_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_negate" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rsi)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                let is_zero = enc.je_rel32();
                enc.negl_r(Gpr::Rax);
                let overflow = enc.jo_rel32();
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                let done_int = enc.jmp_rel32();

                let double_path = enc.len();
                for br in [not_int, is_zero, overflow] {
                    enc.patch_rel32(br, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                let not_num = enc
                    .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                bailouts.push(not_num);
                enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rax);
                enc.movq_i64r(1u64 << 63, Gpr::Rcx);
                enc.xorq_rr(Gpr::Rcx, Gpr::Rax);
                enc.movq_gpr_xmm(Gpr::Rax, Xmm::Xmm0);
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

                let store_label = enc.len();
                enc.patch_rel32(done_int, store_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_inc" | "op_dec" => {
                let dst = decode_vreg(inst, 0);
                emit_inline_load_vreg(enc, plan, base_slot, dst, Gpr::Rsi)?;
                let not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.movl_rr(Gpr::Rsi, Gpr::Rax);
                if name == "op_inc" {
                    enc.addl_ir(1, Gpr::Rax);
                } else {
                    enc.subl_ir(1, Gpr::Rax);
                }
                let overflow = enc.jo_rel32();
                enc.box_int32(Gpr::Rax, Gpr::Rax, Gpr::R14);
                let done_int = enc.jmp_rel32();

                let double_path = enc.len();
                for br in [not_int, overflow] {
                    enc.patch_rel32(br, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                let not_num = enc
                    .extract_number_to_xmm(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                bailouts.push(not_num);
                enc.movq_i64r(1.0f64.to_bits(), Gpr::Rcx);
                enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
                if name == "op_inc" {
                    enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0);
                } else {
                    enc.subsd_rr(Xmm::Xmm1, Xmm::Xmm0);
                }
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

                let store_label = enc.len();
                enc.patch_rel32(done_int, store_label)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_eq_null" | "op_neq_null" | "op_is_undefined_or_null" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rax)?;
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let cond = if name == "op_neq_null" {
                    Condition::NotEqual
                } else {
                    Condition::Equal
                };
                enc.setcc_r(cond, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_is_boolean" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rax)?;
                enc.andq_ir(!1i32, Gpr::Rax);
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                enc.setcc_r(Condition::Equal, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_is_number" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rax)?;
                enc.testq_rr(Gpr::R14, Gpr::Rax);
                enc.setcc_r(Condition::NotEqual, Gpr::Rax);
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_not" => {
                let dst = decode_vreg(inst, 0);
                let src = decode_vreg(inst, 1);
                emit_inline_load_vreg(enc, plan, base_slot, src, Gpr::Rsi)?;
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                bailouts.push(enc.branch_if_not_number(Gpr::Rsi, Gpr::R14));
                let is_double = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();
                let is_false_2 = enc.jmp_rel32();

                let double_path = enc.len();
                enc.patch_rel32(is_double, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.unbox_double(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14);
                enc.xorpd_rr(Xmm::Xmm1, Xmm::Xmm1);
                enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
                let is_nan = enc.jp_rel32();
                let is_true_3 = enc.jne_rel32();

                let falsy_label = enc.len();
                for br in [is_false_1, is_false_2, is_nullish, is_nan] {
                    enc.patch_rel32(br, falsy_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                enc.movl_i32r(VALUE_TRUE as i32, Gpr::Rax);
                let done_not = enc.jmp_rel32();

                let truthy_label = enc.len();
                for br in [is_true_1, is_true_2, is_true_3] {
                    enc.patch_rel32(br, truthy_label)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);

                let end_not = enc.len();
                enc.patch_rel32(done_not, end_not)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_eq" | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq"
            | "op_greater" | "op_greatereq" => {
                let dst = decode_vreg(inst, 0);
                let lhs = decode_vreg(inst, 1);
                let rhs = decode_vreg(inst, 2);
                emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                let int_cond = match name {
                    "op_eq" | "op_stricteq" => Condition::Equal,
                    "op_neq" | "op_nstricteq" => Condition::NotEqual,
                    "op_less" => Condition::Less,
                    "op_lesseq" => Condition::LessOrEqual,
                    "op_greater" => Condition::Greater,
                    "op_greatereq" => Condition::GreaterOrEqual,
                    _ => unreachable!(),
                };
                let mut done_sites = Vec::new();
                if matches!(name, "op_stricteq" | "op_nstricteq") {
                    // Misc scalar fast path (`null`, `undefined`, `true`, `false` <= VALUE_UNDEFINED).
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                    let lhs_misc = enc.jbe_rel32();
                    enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                    let rhs_misc = enc.jbe_rel32();

                    let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(int_cond, Gpr::Rax);
                    done_sites.push(enc.jmp_rel32());

                    let double_path = enc.len();
                    enc.patch_rel32(lhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_inline_double_compare_value(enc, name, bailouts)?;
                    done_sites.push(enc.jmp_rel32());

                    let misc_cmp = enc.len();
                    enc.patch_rel32(lhs_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_misc, misc_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(int_cond, Gpr::Rax);
                } else {
                    if matches!(name, "op_eq" | "op_neq") {
                        // Loose equality fast path for nullish operands (`null`/`undefined` only
                        // equal each other, never any other JS value) and boolean pairs.
                        enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                        enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                        let lhs_not_nullish = enc.jne_rel32();
                        // lhs is nullish: equal iff rhs is also nullish.
                        enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                        enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                        enc.setcc_r(int_cond, Gpr::Rax);
                        done_sites.push(enc.jmp_rel32());

                        let check_rhs_nullish = enc.len();
                        enc.patch_rel32(lhs_not_nullish, check_rhs_nullish)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                        enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                        let rhs_not_nullish = enc.jne_rel32();
                        // lhs is non-nullish and rhs is nullish: strictly not equal.
                        enc.movl_i32r(if name == "op_eq" { 0 } else { 1 }, Gpr::Rax);
                        done_sites.push(enc.jmp_rel32());

                        let check_bool = enc.len();
                        enc.patch_rel32(rhs_not_nullish, check_bool)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                        enc.andq_ir(!1i32, Gpr::Rax);
                        enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                        let lhs_not_bool = enc.jne_rel32();
                        enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                        enc.andq_ir(!1i32, Gpr::Rax);
                        enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                        let rhs_not_bool = enc.jne_rel32();
                        enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                        enc.setcc_r(int_cond, Gpr::Rax);
                        done_sites.push(enc.jmp_rel32());

                        let num_entry = enc.len();
                        enc.patch_rel32(lhs_not_bool, num_entry)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.patch_rel32(rhs_not_bool, num_entry)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                    let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                    enc.setcc_r(int_cond, Gpr::Rax);
                    done_sites.push(enc.jmp_rel32());

                    let double_path = enc.len();
                    enc.patch_rel32(lhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    enc.patch_rel32(rhs_not_int, double_path)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    emit_inline_double_compare_value(enc, name, bailouts)?;
                }

                let done_cmp = enc.len();
                for br in done_sites {
                    enc.patch_rel32(br, done_cmp)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
                enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
                enc.addl_ir(VALUE_FALSE as i32, Gpr::Rax);
                emit_inline_store_dst(enc, plan, base_slot, Gpr::Rax, dst)?;
            }
            "op_jmp" => {
                let target_bc = resolve_target(inst, lookup)?;
                inline_jumps.push((enc.jmp_rel32(), target_bc));
            }
            "op_jeq_null" | "op_jundefined_or_null" | "op_jneq_null" | "op_jnundefined_or_null" => {
                let val_reg = decode_vreg(inst, 0);
                let target_bc = resolve_target(inst, lookup)?;
                let jump_on_nullish = matches!(name, "op_jeq_null" | "op_jundefined_or_null");
                emit_inline_load_vreg(enc, plan, base_slot, val_reg, Gpr::Rax)?;
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let taken = if jump_on_nullish {
                    enc.je_rel32()
                } else {
                    enc.jne_rel32()
                };
                inline_jumps.push((taken, target_bc));
            }
            "op_jtrue" | "op_jfalse" => {
                let cond = decode_vreg(inst, 0);
                let target_bc = resolve_target(inst, lookup)?;
                let jump_on_true = name == "op_jtrue";
                emit_inline_load_vreg(enc, plan, base_slot, cond, Gpr::Rsi)?;
                enc.cmpq_ir(VALUE_TRUE as i32, Gpr::Rsi);
                let is_true_1 = enc.je_rel32();
                enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rsi);
                let is_false_1 = enc.je_rel32();
                enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                let is_nullish = enc.je_rel32();
                bailouts.push(enc.branch_if_not_number(Gpr::Rsi, Gpr::R14));
                let is_double = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
                let is_true_2 = enc.jne_rel32();
                let is_false_2 = enc.jmp_rel32();

                let double_path = enc.len();
                enc.patch_rel32(is_double, double_path)
                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                enc.unbox_double(Gpr::Rsi, Gpr::Rcx, Xmm::Xmm0, Gpr::R14);
                enc.xorpd_rr(Xmm::Xmm1, Xmm::Xmm1);
                enc.ucomisd_rr(Xmm::Xmm1, Xmm::Xmm0);
                let is_nan = enc.jp_rel32();
                let is_true_3 = enc.jne_rel32();

                if jump_on_true {
                    let falsy_fall = enc.len();
                    for br in [is_false_1, is_false_2, is_nullish, is_nan] {
                        enc.patch_rel32(br, falsy_fall)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    let fall_jmp = enc.jmp_rel32();
                    let take = enc.len();
                    for br in [is_true_1, is_true_2, is_true_3] {
                        enc.patch_rel32(br, take)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    inline_jumps.push((enc.jmp_rel32(), target_bc));
                    let after = enc.len();
                    enc.patch_rel32(fall_jmp, after)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                } else {
                    let take = enc.len();
                    for br in [is_false_1, is_false_2, is_nullish, is_nan] {
                        enc.patch_rel32(br, take)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                    inline_jumps.push((enc.jmp_rel32(), target_bc));
                    let after = enc.len();
                    for br in [is_true_1, is_true_2, is_true_3] {
                        enc.patch_rel32(br, after)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                }
            }
            "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
            | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jeq" | "op_jneq"
            | "op_jstricteq" | "op_jnstricteq" => {
                let lhs = decode_vreg(inst, 0);
                let rhs = decode_vreg(inst, 1);
                let target_bc = resolve_target(inst, lookup)?;
                let int_cond = match name {
                    "op_jless" | "op_jngreatereq" => Condition::Less,
                    "op_jlesseq" | "op_jngreater" => Condition::LessOrEqual,
                    "op_jgreater" | "op_jnlesseq" => Condition::Greater,
                    "op_jgreatereq" | "op_jnless" => Condition::GreaterOrEqual,
                    "op_jeq" | "op_jstricteq" => Condition::Equal,
                    "op_jneq" | "op_jnstricteq" => Condition::NotEqual,
                    _ => unreachable!(),
                };
                // Fast path for `x === undefined/null/true/false` (used by every default param!).
                if matches!(name, "op_jstricteq" | "op_jnstricteq")
                    && let Some(InlineConstScalar::Misc(raw)) = const_scalar(plan, rhs)
                {
                    emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                    enc.cmpq_ir(raw as i32, Gpr::Rsi);
                    inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                } else if matches!(name, "op_jstricteq" | "op_jnstricteq")
                    && let Some(InlineConstScalar::Misc(raw)) = const_scalar(plan, lhs)
                {
                    emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                    enc.cmpq_ir(raw as i32, Gpr::Rdx);
                    inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                } else if !matches!(
                    name,
                    "op_jeq" | "op_jneq" | "op_jstricteq" | "op_jnstricteq"
                ) && (matches!(
                    const_scalar(plan, lhs),
                    Some(InlineConstScalar::Double(_))
                ) || matches!(
                    const_scalar(plan, rhs),
                    Some(InlineConstScalar::Double(_))
                )) {
                    emit_inline_double_compare_branch_vregs(
                        enc,
                        plan,
                        base_slot,
                        name,
                        lhs,
                        rhs,
                        target_bc,
                        bailouts,
                        &mut inline_jumps,
                    )?;
                } else {
                    emit_inline_load_vreg(enc, plan, base_slot, lhs, Gpr::Rsi)?;
                    emit_inline_load_vreg(enc, plan, base_slot, rhs, Gpr::Rdx)?;
                    let mut fallthroughs = Vec::new();
                    if matches!(name, "op_jstricteq" | "op_jnstricteq") {
                        enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rsi);
                        let lhs_misc = enc.jbe_rel32();
                        enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rdx);
                        let rhs_misc = enc.jbe_rel32();

                        let lhs_not_int = enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14);
                        let rhs_not_int = enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14);
                        enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                        inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                        fallthroughs.push(enc.jmp_rel32());

                        let double_path = enc.len();
                        enc.patch_rel32(lhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.patch_rel32(rhs_not_int, double_path)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        emit_inline_double_compare_branch(
                            enc,
                            name,
                            target_bc,
                            bailouts,
                            &mut inline_jumps,
                        )?;
                        fallthroughs.push(enc.jmp_rel32());

                        let misc_cmp = enc.len();
                        enc.patch_rel32(lhs_misc, misc_cmp)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.patch_rel32(rhs_misc, misc_cmp)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                        inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                    } else {
                        if matches!(name, "op_jeq" | "op_jneq") {
                            enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                            enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                            enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                            let lhs_not_nullish = enc.jne_rel32();
                            enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                            enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                            enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                            inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                            fallthroughs.push(enc.jmp_rel32());

                            let check_rhs_nullish = enc.len();
                            enc.patch_rel32(lhs_not_nullish, check_rhs_nullish)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                            enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
                            enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
                            let rhs_not_nullish = enc.jne_rel32();
                            if name == "op_jneq" {
                                inline_jumps.push((enc.jmp_rel32(), target_bc));
                            } else {
                                fallthroughs.push(enc.jmp_rel32());
                            }

                            let check_bool = enc.len();
                            enc.patch_rel32(rhs_not_nullish, check_bool)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            enc.movq_rr(Gpr::Rsi, Gpr::Rax);
                            enc.andq_ir(!1i32, Gpr::Rax);
                            enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                            let lhs_not_bool = enc.jne_rel32();
                            enc.movq_rr(Gpr::Rdx, Gpr::Rax);
                            enc.andq_ir(!1i32, Gpr::Rax);
                            enc.cmpq_ir(VALUE_FALSE as i32, Gpr::Rax);
                            let rhs_not_bool = enc.jne_rel32();
                            enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
                            inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                            fallthroughs.push(enc.jmp_rel32());

                            let num_entry = enc.len();
                            enc.patch_rel32(lhs_not_bool, num_entry)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            enc.patch_rel32(rhs_not_bool, num_entry)
                                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                        }

                        let lhs_known_int = is_known_int32(plan, known_int32, lhs);
                        let rhs_known_int = is_known_int32(plan, known_int32, rhs);
                        let mut to_double = Vec::new();
                        if !lhs_known_int {
                            to_double.push(enc.branch_if_not_int32(Gpr::Rsi, Gpr::R14));
                        }
                        if !rhs_known_int {
                            to_double.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
                        }
                        enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
                        inline_jumps.push((enc.jcc_rel32_cond(int_cond), target_bc));
                        if !to_double.is_empty() {
                            fallthroughs.push(enc.jmp_rel32());
                            let double_path = enc.len();
                            for br in to_double {
                                enc.patch_rel32(br, double_path)
                                    .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                            }
                            emit_inline_double_compare_branch_vregs(
                                enc,
                                plan,
                                base_slot,
                                name,
                                lhs,
                                rhs,
                                target_bc,
                                bailouts,
                                &mut inline_jumps,
                            )?;
                        }
                    }

                    let after_branch = enc.len();
                    for br in fallthroughs {
                        enc.patch_rel32(br, after_branch)
                            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                    }
                }
            }
            "op_call" => {
                let nested_plan = plan
                    .nested_plans
                    .get(&inst.offset())
                    .expect("validated nested inline plan");
                let leaf_view = script
                    .function_block(nested_plan.callee_index)
                    .expect("validated nested leaf block");
                let VirtualRegister::Local(mid_dst) = decode_vreg(inst, 0) else {
                    unreachable!("validated nested call local destination");
                };
                let leaf_rets = emit_inline_body(
                    enc,
                    script,
                    nested_plan,
                    leaf_view,
                    nested_base_slot,
                    nested_base_slot,
                    track_per_inst_budget,
                    nested_calls_disp,
                    InlineRetTarget::MidScratchLocal {
                        mid_base_slot: base_slot,
                        mid_dst,
                    },
                    bailouts,
                )?;
                let after_leaf = enc.len();
                for ret_jmp in leaf_rets {
                    enc.patch_rel32(ret_jmp, after_leaf)
                        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
                }
            }
            "op_ret" => {
                let ret_src = decode_vreg(inst, 0);
                emit_inline_load_vreg(enc, plan, base_slot, ret_src, Gpr::Rax)?;
                match ret_target {
                    InlineRetTarget::OuterCallerLocal {
                        caller_dst,
                        straight_line_budget_cost,
                        straight_line_total_calls,
                    } => {
                        if track_per_inst_budget {
                            if let Some(disp) = nested_calls_disp {
                                enc.movq_mr(disp, Gpr::Rsp, Gpr::Rcx);
                                enc.addq_ir(1, Gpr::Rcx);
                                enc.movq_mr(CTX_INLINED_CALLS_OFFSET, Gpr::R15, Gpr::Rsi);
                                enc.addq_rr(Gpr::Rcx, Gpr::Rsi);
                                enc.movq_rm(Gpr::Rsi, CTX_INLINED_CALLS_OFFSET, Gpr::R15);
                            } else {
                                enc.movq_mr(CTX_INLINED_CALLS_OFFSET, Gpr::R15, Gpr::Rcx);
                                enc.addq_ir(1, Gpr::Rcx);
                                enc.movq_rm(Gpr::Rcx, CTX_INLINED_CALLS_OFFSET, Gpr::R15);
                            }
                        } else {
                            enc.subq_ir(straight_line_budget_cost as i32, Gpr::R13);
                            enc.movq_mr(CTX_INLINED_CALLS_OFFSET, Gpr::R15, Gpr::Rcx);
                            enc.addq_ir(straight_line_total_calls as i32, Gpr::Rcx);
                            enc.movq_rm(Gpr::Rcx, CTX_INLINED_CALLS_OFFSET, Gpr::R15);
                        }
                        emit_store_local(enc, Gpr::Rax, caller_dst)?;
                    }
                    InlineRetTarget::MidScratchLocal {
                        mid_base_slot,
                        mid_dst,
                    } => {
                        if track_per_inst_budget && let Some(disp) = nested_calls_disp {
                            enc.movq_mr(disp, Gpr::Rsp, Gpr::Rcx);
                            enc.addq_ir(1, Gpr::Rcx);
                            enc.movq_rm(Gpr::Rcx, disp, Gpr::Rsp);
                        }
                        enc.movq_rm(
                            Gpr::Rax,
                            slot_disp(mid_base_slot + mid_dst as usize)?,
                            Gpr::Rsp,
                        );
                    }
                }
                inline_rets.push(enc.jmp_rel32());
                if !plan.has_branches {
                    break;
                }
            }
            _ => unreachable!("validated inline opcode {name}"),
        }
        if track_per_inst_budget && let Some(&bb_cost) = plan.dag.bb_budget_after_pc.get(&pc) {
            emit_sub_budget(enc, bb_cost);
        }
    }

    for (site, target_bc) in inline_jumps {
        let &native_target = inline_bc_to_native
            .get(&target_bc)
            .ok_or(CompileError::Refused(RefusalReason::InvalidBranchTarget {
                offset: target_bc,
            }))?;
        enc.patch_rel32(site, native_target)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }

    Ok(inline_rets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::Value;
    use crate::compiler::compile;

    fn plan_first_call_in(source: &str, caller_fn: Option<usize>) -> Option<InlineCalleePlan> {
        let units: Vec<u16> = source.encode_utf16().collect();
        let script = compile(&units).expect("compile js");
        let block = match caller_fn {
            None => script.entry_block(),
            Some(idx) => script.function_block(idx).expect("caller block"),
        };
        let locals = block.locals();
        for item in instructions(&block.bytecode().bytes) {
            let inst = item.expect("decode inst");
            if inst.opcode().name != "op_call" {
                continue;
            }
            let pc = inst.offset();
            let Value::Register(dst_raw) = inst.operands().next()?.value else {
                continue;
            };
            let VirtualRegister::Local(caller_dst) = VirtualRegister::from_offset(dst_raw)? else {
                continue;
            };
            let Value::Register(callee_raw) = inst.operands().nth(1)?.value else {
                continue;
            };
            let Value::Unsigned(count) = inst.operands().nth(2)?.value else {
                continue;
            };
            let Value::Unsigned(argv_offset) = inst.operands().nth(3)?.value else {
                continue;
            };
            let end = (argv_offset as usize).checked_sub(FIRST_ARGUMENT_REGISTER as usize)?;
            let arg_source = InlineArgSource::CallerLocals {
                this_local: end,
                arg_count: (count as usize).checked_sub(1)?,
            };
            return plan_inline_callee(
                &script,
                caller_fn,
                locals,
                block.parameters(),
                caller_dst as usize,
                pc,
                callee_raw,
                arg_source,
                None,
                0,
                false,
            );
        }
        None
    }

    #[test]
    fn inline_arg_shape_classifies_missing_extra_default_and_duplicate_params() {
        let missing = plan_first_call_in(
            "function f(a, b) { return b === undefined ? a + 1 : a + b; }
             function c(x) { return f(x); }",
            Some(1),
        )
        .expect("missing-arg leaf plans");
        assert!(missing.arg_shape().has_missing_args());
        assert!(!missing.arg_shape().has_extra_args());
        assert_eq!(missing.arg_shape().formal_params, 2);
        assert_eq!(missing.arg_shape().actual_args, 1);

        let extra = plan_first_call_in(
            "function f(a) { return a * 2; }
             function c(x, y, z) { return f(x, y, z, 99); }",
            Some(1),
        )
        .expect("extra-arg leaf plans");
        assert!(!extra.arg_shape().has_missing_args());
        assert!(extra.arg_shape().has_extra_args());
        assert_eq!(extra.arg_shape().formal_params, 1);
        assert_eq!(extra.arg_shape().actual_args, 4);
        assert!(extra.required_frame_words() >= FIRST_ARGUMENT_REGISTER as usize + 4);

        let defaults = plan_first_call_in(
            "function f(a, b = 10, c = a + b) { return a + b + c; }
             function c(x) { return f(x); }",
            Some(1),
        )
        .expect("default-param leaf plans");
        assert!(defaults.arg_shape().has_missing_args());
        assert_eq!(defaults.arg_shape().formal_params, 3);
        assert_eq!(defaults.arg_shape().actual_args, 1);

        let duplicate = plan_first_call_in(
            "function f(a, a) { return a === undefined ? -1 : a + 1; }
             function c(x) { return f(x); }",
            Some(1),
        )
        .expect("duplicate-param leaf plans");
        assert!(duplicate.arg_shape().has_missing_args());
        assert_eq!(duplicate.arg_shape().formal_params, 2);
        assert_eq!(duplicate.arg_shape().actual_args, 1);
    }

    #[test]
    fn inline_planner_refuses_arguments_rest_tdz_and_this_callees() {
        assert!(
            plan_first_call_in(
                "function f(a) { arguments[0] = 9; return a; }
                 function c(x) { return f(x); }",
                Some(1),
            )
            .is_none()
        );
        assert!(
            plan_first_call_in(
                "function f(a, ...rest) { return a + rest.length; }
                 function c(x) { return f(x, 1, 2); }",
                Some(1),
            )
            .is_none()
        );
        assert!(
            plan_first_call_in(
                "function f(a = b, b = 1) { return a + b; }
                 function c() { return f(); }",
                Some(1),
            )
            .is_none()
        );
        assert!(
            plan_first_call_in(
                "'use strict';
                 function f(a) { return this === undefined ? a : 0; }
                 function c(x) { return f(x); }",
                Some(1),
            )
            .is_none()
        );
    }

    #[test]
    fn two_level_inlining_respects_depth_cycle_and_effect_guards() {
        let two_level = plan_first_call_in(
            "function leaf(a, b) { return (a + b) * 0.5; }
             function mid(x, y) { return leaf(x, y) + leaf(y, 1.5); }
             function outer(a, b) { return mid(a, b); }",
            Some(2),
        )
        .expect("two-level outer -> mid -> leaf plans");
        assert_eq!(two_level.max_depth(), 2);
        assert_eq!(two_level.callee_index(), 1);
        assert_eq!(two_level.all_callees(), &[0, 1]);
        assert_eq!(two_level.straight_line_nested_calls, 2);

        // Depth-3 chain: outer -> mid1 -> mid2 -> leaf must refuse depth-3 in outer,
        // while mid1 -> mid2 -> leaf is still valid at depth 2.
        let depth3_src = "
            function leaf(x) { return x + 1; }
            function mid2(x) { return leaf(x) * 2; }
            function mid1(x) { return mid2(x) + 3; }
            function outer(x) { return mid1(x); }
        ";
        assert!(
            plan_first_call_in(depth3_src, Some(3)).is_none(),
            "depth-3 chain must be refused"
        );
        let depth2_from_mid1 =
            plan_first_call_in(depth3_src, Some(2)).expect("mid1 -> mid2 -> leaf is depth 2");
        assert_eq!(depth2_from_mid1.max_depth(), 2);
        assert_eq!(depth2_from_mid1.all_callees(), &[0, 1]);

        // Mutual recursion and self-recursion cycles must never be inlined.
        assert!(
            plan_first_call_in(
                "function even(n) { return n === 0 ? 1 : odd(n - 1); }
                 function odd(n) { return n === 0 ? 0 : even(n - 1); }
                 function outer(x) { return even(x); }",
                Some(2),
            )
            .is_none()
        );

        // Never inline through observable/dynamic calls or side-effecting helpers.
        assert!(
            plan_first_call_in(
                "function mid(cb, x) { return cb(x) + 1; }
                 function outer(cb, x) { return mid(cb, x); }",
                Some(1),
            )
            .is_none()
        );
        assert!(
            plan_first_call_in(
                "let g = 0;
                 function dirtyLeaf(x) { g = g + 1; return x + g; }
                 function mid(x) { return dirtyLeaf(x) * 2; }
                 function outer(x) { return mid(x); }",
                Some(2),
            )
            .is_none()
        );
        // Explicit fan-out guard (> MAX_NESTED_CALLS_PER_MID = 4) must refuse.
        assert!(
            plan_first_call_in(
                "function leaf(x) { return x + 1; }
                 function mid(x) { return leaf(x) + leaf(x) + leaf(x) + leaf(x) + leaf(x); }
                 function outer(x) { return mid(x); }",
                Some(2),
            )
            .is_none()
        );
    }

    #[test]
    fn planner_classifies_checked_numeric_diamonds_and_zero_scratch_direct_returns() {
        let diamond = plan_first_call_in(
            "function diamond(a, b, flag) {
                 let t;
                 if (flag) { t = (a + b) * 0.5; } else { t = (a - b) * 0.25; }
                 return t + 1;
             }
             function c(x, y, f) { return diamond(x, y, f); }",
            Some(1),
        )
        .expect("numeric diamond plans");
        assert_eq!(diamond.control_flow(), InlineControlFlow::Diamond);
        assert_eq!(diamond.direct_return(), InlineDirectReturn::None);

        let clamp = plan_first_call_in(
            "function clamp(x, lo, hi) {
                 let v = x < lo ? lo : (x > hi ? hi : x);
                 return v * 2 - 1;
             }
             function c(x) { return clamp(x, 0, 100); }",
            Some(1),
        )
        .expect("nested ternary diamond plans");
        assert_eq!(clamp.control_flow(), InlineControlFlow::Diamond);

        let id = plan_first_call_in(
            "function id(a) { return a; }
             function c(x) { return id(x, 99); }",
            Some(1),
        )
        .expect("identity direct-return plans");
        assert_eq!(id.control_flow(), InlineControlFlow::StraightLine);
        assert_eq!(id.direct_return(), InlineDirectReturn::Param(0));
        assert_eq!(id.scratch_slots(), 0);
        assert!(id.arg_shape().has_extra_args());

        let second = plan_first_call_in(
            "function second(a, b) { return b; }
             function c(x) { return second(x); }",
            Some(1),
        )
        .expect("missing-arg direct-return plans");
        assert_eq!(second.direct_return(), InlineDirectReturn::Param(1));
        assert_eq!(second.scratch_slots(), 0);
        assert!(second.arg_shape().has_missing_args());

        let dup_ret = plan_first_call_in(
            "function dup(a, a) { return a; }
             function c(x) { return dup(x); }",
            Some(1),
        )
        .expect("duplicate-param direct-return plans");
        assert_eq!(dup_ret.direct_return(), InlineDirectReturn::Param(1));
        assert_eq!(dup_ret.scratch_slots(), 0);

        let k_ret = plan_first_call_in(
            "function k() { return 42; }
             function c() { return k(1, 2); }",
            Some(1),
        )
        .expect("constant direct-return plans");
        assert!(matches!(
            k_ret.direct_return(),
            InlineDirectReturn::Constant(_)
        ));
        assert_eq!(k_ret.scratch_slots(), 0);
    }

    #[test]
    fn dynamic_monomorphic_guard_plans_and_refuses_self_recursion() {
        let src = "
            function leaf(a, b) { return (a + b) * 0.5; }
            function callDyn(fn, x, y) { return fn(x, y); }
        ";
        let units: Vec<u16> = src.encode_utf16().collect();
        let script = compile(&units).expect("compile js");
        let block = script.function_block(1).expect("callDyn block");
        let locals = block.locals();
        let params = block.parameters();
        let call_inst = instructions(&block.bytecode().bytes)
            .map(|r| r.expect("decode"))
            .find(|i| i.opcode().name == "op_call")
            .expect("op_call in callDyn");
        let pc = call_inst.offset();
        let Value::Register(dst_raw) = call_inst.operands().next().unwrap().value else {
            panic!("dst");
        };
        let VirtualRegister::Local(caller_dst) = VirtualRegister::from_offset(dst_raw).unwrap()
        else {
            panic!("local dst");
        };
        let Value::Register(callee_raw) = call_inst.operands().nth(1).unwrap().value else {
            panic!("callee");
        };
        let Value::Unsigned(count) = call_inst.operands().nth(2).unwrap().value else {
            panic!("count");
        };
        let Value::Unsigned(argv_offset) = call_inst.operands().nth(3).unwrap().value else {
            panic!("argv");
        };
        let end = (argv_offset as usize) - (FIRST_ARGUMENT_REGISTER as usize);
        let arg_source = InlineArgSource::CallerLocals {
            this_local: end,
            arg_count: (count as usize) - 1,
        };

        // Without observed feedback, dynamic callee parameter is not inlined.
        assert!(
            plan_inline_callee(
                &script,
                Some(1),
                locals,
                params,
                caller_dst as usize,
                pc,
                callee_raw,
                arg_source,
                None,
                4,
                false,
            )
            .is_none()
        );
        // With observed monomorphic feedback targeting `leaf` (0), planner produces a
        // zero-persistent-reference `DynamicMonomorphic` guard pointing at `guard_const_slot = 4`.
        let dyn_plan = plan_inline_callee(
            &script,
            Some(1),
            locals,
            params,
            caller_dst as usize,
            pc,
            callee_raw,
            arg_source,
            Some(0),
            4,
            false,
        )
        .expect("dynamic monomorphic leaf plans");
        assert!(matches!(
            dyn_plan.guard(),
            InlineCalleeGuard::DynamicMonomorphic {
                guard_const_slot: 4,
                ..
            }
        ));
        assert_eq!(dyn_plan.callee_index(), 0);
        // Self-recursion (observed target == caller `1`) must always be refused.
        assert!(
            plan_inline_callee(
                &script,
                Some(1),
                locals,
                params,
                caller_dst as usize,
                pc,
                callee_raw,
                arg_source,
                Some(1),
                4,
                false,
            )
            .is_none()
        );
    }

    #[test]
    fn dag_analysis_prunes_init_compacts_scratch_and_batches_diamond_budgets() {
        let diamond = plan_first_call_in(
            "function diamond(a, b, flag) {
                 let t;
                 if (flag) { t = (a + b) * 0.5; } else { t = (a - b) * 0.25 + 1.5; }
                 return t + 1;
             }
             function c(x, y, f) { return diamond(x, y, f); }",
            Some(1),
        )
        .expect("diamond plans");
        // Every reachable local in `diamond` is written before any read -> zero op_enter init stores!
        assert_eq!(diamond.dag.needs_init_mask, 0);
        // Basic-block budget batching emits far fewer budget updates than raw instructions.
        let bb_updates =
            diamond.dag.bb_budget_before_pc.len() + diamond.dag.bb_budget_after_pc.len();
        assert!(
            bb_updates <= 6 && bb_updates < diamond.max_body_insts,
            "expected batched BB budget updates (<=6) vs {} insts, got {bb_updates}",
            diamond.max_body_insts
        );

        let defaults = plan_first_call_in(
            "function defMix(a, b = 10, c = a * 2 + b) { return a + b + c; }
             function c(x) { return defMix(x); }",
            Some(1),
        )
        .expect("default-param leaf plans");
        assert_eq!(defaults.dag.needs_init_mask, 0);
        // Unread parameter `ready` locals are compacted away from the scratch frame!
        assert!(
            defaults.dag.compact_locals < defaults.locals,
            "expected compact scratch locals ({}) < raw locals ({})",
            defaults.dag.compact_locals,
            defaults.locals
        );

        // Uninitialized `var` read on one path (`var t; if (flag) t = a; return t;`) MUST retain
        // `needs_init_mask != 0` so `t` is initialized to `undefined` at `op_enter`!
        let partial_init = plan_first_call_in(
            "function maybe(a, flag) {
                 var t;
                 if (flag) t = a + 1;
                 return t === undefined ? -1 : t;
             }
             function c(x, f) { return maybe(x, f); }",
            Some(1),
        )
        .expect("partial-init diamond plans");
        assert_ne!(
            partial_init.dag.needs_init_mask, 0,
            "var local read on uninitialized branch must stay in needs_init_mask"
        );
    }

    #[test]
    fn dag_rematerializes_constants_and_reports_compact_cost() {
        let plan = plan_first_call_in(
            "function k(a) {
                 let half = 0.5;
                 let two = 2;
                 return (a * half + two) * half;
             }
             function c(x) { return k(x); }",
            Some(1),
        )
        .expect("constant-local leaf plans");
        assert!(
            plan.dag.remat.len() >= 2,
            "both single-definition scalar locals must rematerialize: {:?}",
            plan.dag.remat
        );
        assert!(
            plan.dag.compact_locals < plan.locals,
            "rematerialization must shrink scratch locals ({} < {})",
            plan.dag.compact_locals,
            plan.locals
        );
        assert!(plan.body_scratch_slots() < plan.locals);
        let cost = plan.cost();
        assert!(cost.body_insts > 0);
        assert!(cost.budget >= cost.body_insts);
        assert_eq!(cost.scratch_slots, plan.scratch_slots() as u32);
        assert!(
            cost.fits_second_identity(),
            "tiny rematerialized leaf should fit a second identity: {cost:?}"
        );

        // A mutable accumulator is not rematerializable and still needs one scratch slot.
        let mutable = plan_first_call_in(
            "function m(a) { let acc = 1; acc = acc + a; return acc * 2; }
             function c(x) { return m(x); }",
            Some(1),
        )
        .expect("mutable local leaf plans");
        assert!(
            mutable.dag.compact_locals >= 1,
            "a re-assigned accumulator must still require scratch (remat={:?})",
            mutable.dag.remat
        );
        assert!(mutable.cost().scratch_slots >= 1);
    }

    #[test]
    fn planner_accepts_tiny_guarded_early_return_scalar_helpers() {
        // Tiny branch-return helpers: accepted, compact, and eligible as a second identity.
        let min = plan_first_call_in(
            "function min(a, b) { if (a < b) return a; return b; }
             function c(x, y) { return min(x, y); }",
            Some(1),
        )
        .expect("tiny early-return min must inline");
        assert!(matches!(
            min.control_flow(),
            InlineControlFlow::Diamond | InlineControlFlow::EarlyReturnDag
        ));
        assert!(matches!(min.direct_return(), InlineDirectReturn::None));
        assert!(
            min.cost().fits_second_identity(),
            "min cost={:?}",
            min.cost()
        );

        let clamp = plan_first_call_in(
            "function clamp(x, lo, hi) {
                 if (x < lo) return lo;
                 if (x > hi) return hi;
                 return x;
             }
             function c(x) { return clamp(x, -10, 10); }",
            Some(1),
        )
        .expect("tiny early-return clamp must inline");
        assert!(matches!(
            clamp.control_flow(),
            InlineControlFlow::Diamond | InlineControlFlow::EarlyReturnDag
        ));
        // Compact 3-arg clamp fits within the second-identity bound.
        assert!(
            clamp.cost().fits_second_identity(),
            "compact clamp should fit second-identity bound: {:?}",
            clamp.cost()
        );

        // A genuinely spill-heavy helper is still a valid primary inline
        // candidate but exceeds the compact second-identity scratch bound.
        let heavy = plan_first_call_in(
            "function heavy(a, b, c, d, e, f) {
                 a = a + 1; b = b + 2; c = c + 3; d = d + 4; e = e + 5; f = f + 6;
                 var t0 = a + b, t1 = c + d, t2 = e + f, t3 = t0 + t1;
                 var t4 = t2 + t3, t5 = t4 + a, t6 = t5 + b;
                 return t0 + t1 + t2 + t3 + t4 + t5 + t6;
             }
             function c(x) { return heavy(x, 1, 2, 3, 4, 5); }",
            Some(1),
        )
        .expect("spill-heavy straight-line helper must inline as primary");
        assert!(
            !heavy.cost().fits_second_identity(),
            "heavy must exceed the second-identity spill bound: {:?}",
            heavy.cost()
        );

        let select = plan_first_call_in(
            "function select(c, a, b) { if (c) return a; return b; }
             function c(x, s) { return select((x & 1) === 0, s, -0.0); }",
            Some(1),
        )
        .expect("tiny early-return select must inline");
        assert!(matches!(
            select.control_flow(),
            InlineControlFlow::Diamond | InlineControlFlow::EarlyReturnDag
        ));

        // Straight-line constant locals still rematerialize in a tiny helper.
        let consty = plan_first_call_in(
            "function scale(a, t) {
                 let half = 0.5;
                 let two = 2;
                 return a * half + t * two;
             }
             function c(x, t) { return scale(x, t); }",
            Some(1),
        )
        .expect("tiny constant helper must inline");
        assert!(
            !consty.dag.remat.is_empty(),
            "constant locals should rematerialize: {:?}",
            consty.dag.remat
        );
    }
}
