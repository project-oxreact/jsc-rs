// SPDX-License-Identifier: BSD-3-Clause
//! Per-session baseline entries for retained functions.
//! Pure scalar bodies run on a direct zero-frame fast path; guarded object,
//! property, and dense/typed array bodies execute through [`RetainedExecutor`]
//! with weak-root watchpoints and exact pre-op deoptimization.
//! The eval code object is the cache identity. A weak key prevents stale hits
//! after GC without extending a closure's life.
mod affine;
mod tail;
use super::*;
use crate::baseline::{
    CompiledBaselineBlock, EntryKind, ExecError, NativeExecution, RetainedExecutor,
    compile_retained_general,
};
use crate::compiler::{BlockView, application::ScalarTierStats};
pub(super) use tail::Tail;

const MAX_ENTRIES: usize = 32;
const WARMUP: u8 = 4;
const MAX_BYTES: usize = 4096;
const DIRECT_MAX_REGS: usize = 32;

pub(super) enum DirectCall {
    Return(RuntimeValue),
    Host(Tail),
    BudgetExceeded(usize),
    SlowExit {
        pc: usize,
        locals: Vec<RuntimeValue>,
    },
    Fallback,
}

enum SlotKind {
    Uncompiled,
    Forward,
    Scalar(Box<CompiledBaselineBlock>),
    General {
        id: usize,
        prefer_loop_osr: bool,
        osr_target: Option<usize>,
    },
    Declined,
}

struct Slot<B> {
    key: std::rc::Weak<(Block<B>, Rc<[u16]>, Origin)>,
    calls: u8,
    kind: SlotKind,
    affine: Option<affine::Plan>,
    tail: Option<tail::Plan>,
}

pub(super) struct Cache<B> {
    entries: Vec<Slot<B>>,
    last: Option<(usize, usize, crate::interpreter::InlineIdentity)>,
    next_general_id: usize,
    executor: RetainedExecutor,
    pub(super) stats: ScalarTierStats,
}

impl<B: ScriptHost> Cache<B> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            last: None,
            next_general_id: 1,
            executor: RetainedExecutor::new(),
            stats: ScalarTierStats::default(),
        }
    }

    // A direct callback's target and realm are immutable. Use the exact
    // weak root, never a bare heap slot that could be recycled after GC.
    pub(super) fn function_index(
        &mut self,
        object: &crate::interpreter::ObjectRef,
        realm: &Rc<Realm>,
    ) -> Option<usize> {
        if let Some((index, global, key)) = &self.last
            && *global == realm.current_global()
            && key.matches(object)
        {
            return Some(*index);
        }
        object.direct_script_callback(realm)?;
        let (index, key) = object.inline_identity(realm)?;
        self.last = Some((index, realm.current_global(), key));
        Some(index)
    }

    fn is_pure_scalar_op(op: &str) -> bool {
        matches!(
            op,
            "op_enter"
                | "op_mov"
                | "op_ret"
                | "op_loop_hint"
                | "op_create_lexical_environment"
                | "op_jmp"
                | "op_jtrue"
                | "op_jfalse"
                | "op_jless"
                | "op_jlesseq"
                | "op_jgreater"
                | "op_jgreatereq"
                | "op_jnless"
                | "op_jnlesseq"
                | "op_jngreater"
                | "op_jngreatereq"
                | "op_less"
                | "op_lesseq"
                | "op_greater"
                | "op_greatereq"
                | "op_stricteq"
                | "op_nstricteq"
                | "op_inc"
                | "op_dec"
                | "op_add"
                | "op_sub"
                | "op_mul"
                | "op_div"
                | "op_mod"
                | "op_negate"
                | "op_bitand"
                | "op_bitor"
                | "op_bitxor"
                | "op_bitnot"
                | "op_lshift"
                | "op_rshift"
                | "op_urshift"
                | "op_unsigned"
                | "op_not"
                | "op_to_number"
                | "op_to_numeric"
        )
    }

    fn compile_scalar(block: &Block<B>) -> Option<CompiledBaselineBlock> {
        if !block.handlers.is_empty()
            || !block.eval_sites.is_empty()
            || !block.captured.is_empty()
            || !block.calls.is_empty()
            || block.global_eval.is_some()
            || block.module_plan.is_some()
            || block.code.bytes.len() > MAX_BYTES
            || !block.constants.iter().all(|v| v.as_scalar().is_some())
        {
            return None;
        }
        // Exclude reads of lexical state, property operations, calls and
        // allocation. A guard may still have to exit, e.g. on overflow.
        for item in crate::bytecode::instructions(&block.code.bytes) {
            let op = item.ok()?.opcode().name;
            if !Self::is_pure_scalar_op(op) {
                return None;
            }
        }
        let view = BlockView::new(
            &block.code,
            &block.constants,
            block.locals,
            block.parameters,
            &block.arithmetic_profiles,
        );
        crate::baseline::compile_retained_scalar(view).ok()
    }

    fn compile_general(block: &Block<B>) -> Option<(CompiledBaselineBlock, bool, Option<usize>)> {
        if !block.handlers.is_empty()
            || !block.eval_sites.is_empty()
            || !block.captured.is_empty()
            || block.global_eval.is_some()
            || block.module_plan.is_some()
            || block.code.bytes.len() > MAX_BYTES
        {
            return None;
        }
        let mut first_loop_hint = None;
        let mut prologue_alloc_or_direct = false;
        let mut has_property_or_alloc = false;
        for item in crate::bytecode::instructions(&block.code.bytes) {
            let inst = item.ok()?;
            let op = inst.opcode().name;
            if op == "op_loop_hint" && first_loop_hint.is_none() {
                first_loop_hint = Some(inst.offset());
            }
            if matches!(
                op,
                "op_get_from_scope"
                    | "op_put_to_scope"
                    | "op_get_from_arguments"
                    | "op_put_to_arguments"
                    | "op_resolve_scope"
            ) {
                return None;
            }
            if matches!(
                op,
                "op_new_object"
                    | "op_new_array_with_size"
                    | "op_put_by_val_direct"
                    | "op_get_by_id"
                    | "op_put_by_id"
                    | "op_get_by_val"
                    | "op_put_by_val"
                    | "op_in_by_val"
                    | "op_to_property_key"
            ) {
                has_property_or_alloc = true;
                if first_loop_hint.is_none()
                    && matches!(
                        op,
                        "op_new_object" | "op_new_array_with_size" | "op_put_by_val_direct"
                    )
                {
                    prologue_alloc_or_direct = true;
                }
            }
        }
        if !has_property_or_alloc {
            return None;
        }
        let view = BlockView::new(
            &block.code,
            &block.constants,
            block.locals,
            block.parameters,
            &block.arithmetic_profiles,
        );
        let compiled = compile_retained_general(view, first_loop_hint).ok()?;
        let prefer_loop_osr = first_loop_hint.is_some() && prologue_alloc_or_direct;
        Some((compiled, prefer_loop_osr, first_loop_hint))
    }

    fn slot_index(&mut self, unit: &OwnedBlock<B>) -> Option<usize> {
        if let Some(i) = self
            .entries
            .iter()
            .position(|s| std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(unit)))
        {
            return Some(i);
        }
        if self.entries.len() == MAX_ENTRIES {
            self.entries.retain(|s| s.key.strong_count() != 0);
            if self.entries.len() == MAX_ENTRIES {
                return None;
            }
        }
        self.entries.push(Slot {
            key: Rc::downgrade(unit),
            calls: 0,
            kind: SlotKind::Uncompiled,
            affine: None,
            tail: None,
        });
        Some(self.entries.len() - 1)
    }

    fn ensure_compiled(&mut self, index: usize, block: &Block<B>) -> bool {
        if self.entries[index].calls < WARMUP {
            self.entries[index].calls += 1;
            if self.entries[index].calls < WARMUP {
                return false;
            }
            let started = std::time::Instant::now();
            if let Some(plan) = tail::Plan::compile(block) {
                self.entries[index].tail = Some(plan);
                self.entries[index].kind = SlotKind::Forward;
            } else if let Some(code) = Self::compile_scalar(block) {
                self.stats.compiled += 1;
                self.stats.mapped_bytes += code.mapped_code_len();
                self.entries[index].kind = SlotKind::Scalar(Box::new(code));
            } else if let Some((code, prefer_loop_osr, osr_target)) = Self::compile_general(block) {
                let mapped = code.mapped_code_len();
                let id = self.next_general_id;
                self.next_general_id = self.next_general_id.wrapping_add(1).max(1);
                if self.executor.install(id, code) {
                    self.stats.compiled += 1;
                    self.stats.mapped_bytes += mapped;
                    self.entries[index].kind = SlotKind::General {
                        id,
                        prefer_loop_osr,
                        osr_target,
                    };
                } else {
                    self.stats.declined += 1;
                    self.entries[index].kind = SlotKind::Declined;
                }
            } else {
                self.stats.declined += 1;
                self.entries[index].kind = SlotKind::Declined;
            }
            if !matches!(self.entries[index].kind, SlotKind::Declined) {
                self.entries[index].affine = affine::compile(block);
            }
            self.stats.compile_time += started.elapsed();
        }
        true
    }

    /// Direct zero-frame entry for already-compiled pure scalar retained calls
    /// at top level. Warmup and compilation stay on `enter` so calls are never
    /// double-counted.
    pub(super) fn try_direct_call(
        &mut self,
        unit: &OwnedBlock<B>,
        args: &[RuntimeValue],
        budget: &mut usize,
        available: usize,
        realm: &Rc<Realm>,
    ) -> DirectCall {
        let block = &unit.0;
        if !matches!(block.kind, FunctionKind::Ordinary | FunctionKind::Callable) {
            return DirectCall::Fallback;
        }
        let arg_slots = block.parameters.max(args.len());
        let Some(total_regs) = block
            .locals
            .checked_add(FIRST_ARGUMENT)
            .and_then(|n| n.checked_add(arg_slots))
        else {
            return DirectCall::Fallback;
        };
        if total_regs > available {
            return DirectCall::Fallback;
        }
        let Some(slot) = self
            .entries
            .iter()
            .find(|s| std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(unit)))
        else {
            return DirectCall::Fallback;
        };
        if let Some(plan) = &slot.tail
            && args.len() == block.parameters
            && let Some(tail) = plan.enter(realm, args, budget)
        {
            self.stats.host_forwards += 1;
            return DirectCall::Host(tail);
        }
        if let Some(plan) = &slot.affine
            && let Some(result) = plan.execute(args, budget)
        {
            self.stats.reductions += 1;
            self.stats.returns += 1;
            return DirectCall::Return(result);
        }
        if total_regs > DIRECT_MAX_REGS {
            return DirectCall::Fallback;
        }
        let SlotKind::Scalar(code) = &slot.kind else {
            return DirectCall::Fallback;
        };
        if !args.iter().all(|v| v.as_scalar().is_some()) {
            self.stats.declined += 1;
            return DirectCall::Fallback;
        }
        let entry_charge = 3 + 2 * args.len();
        let Some(after_entry) = budget.checked_sub(entry_charge) else {
            *budget = 0;
            return DirectCall::BudgetExceeded(0);
        };
        let mut slow_locals = Vec::new();
        match code.execute_pure_scalar_direct(args, &mut slow_locals, after_entry) {
            Ok(Some(NativeExecution::Return {
                value,
                remaining_budget,
            })) => {
                let Some(final_budget) = remaining_budget.checked_sub(1) else {
                    *budget = 0;
                    self.stats.budget_exits += 1;
                    return DirectCall::BudgetExceeded(0);
                };
                *budget = final_budget;
                self.stats.returns += 1;
                DirectCall::Return(value)
            }
            Ok(Some(NativeExecution::SlowExit {
                pc,
                remaining_budget,
                ..
            })) => {
                *budget = remaining_budget;
                self.stats.exits += 1;
                DirectCall::SlowExit {
                    pc,
                    locals: slow_locals,
                }
            }
            Ok(Some(NativeExecution::BudgetExceeded { pc })) => {
                *budget = 0;
                self.stats.budget_exits += 1;
                DirectCall::BudgetExceeded(pc)
            }
            _ => DirectCall::Fallback,
        }
    }

    pub(super) fn can_osr(&self, active: &Activation<'_, B>) -> bool {
        let Code::Eval(unit) = &active.block else {
            return false;
        };
        if active.constructing
            || active.last_capture.is_some()
            || !active.saved.is_empty()
            || !active.declarations.is_empty()
            || active.trap.is_some()
            || active.async_promise.is_some()
        {
            return false;
        }
        self.entries.iter().any(|s| {
            std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(unit))
                && matches!(
                    s.kind,
                    SlotKind::General {
                        id,
                        osr_target: Some(pc),
                        ..
                    } if self.executor.has_osr_entry(id, pc)
                )
        })
    }

    pub(super) fn enter(
        &mut self,
        active: &mut Activation<'_, B>,
        budget: &mut usize,
        realm: &Rc<Realm>,
    ) -> Option<Result<Exit, Error>> {
        let Code::Eval(unit) = active.block.clone() else {
            return None;
        };
        let block = &unit.0;
        if active.constructing
            || active.last_capture.is_some()
            || !active.saved.is_empty()
            || !active.declarations.is_empty()
            || active.trap.is_some()
            || active.async_promise.is_some()
            || !matches!(block.kind, FunctionKind::Ordinary | FunctionKind::Callable)
        {
            return None;
        }
        // Check pending PropertyResume / SlowResume for general retained blocks.
        if let Some(pending) = active.baseline_resume {
            if active.pc == pending.resume_pc {
                active.baseline_resume = None;
                let entry_kind = match pending.kind {
                    BaselineResumeKind::Call => EntryKind::CallResume(pending.resume_pc),
                    BaselineResumeKind::Property => EntryKind::PropertyResume(pending.resume_pc),
                    BaselineResumeKind::Slow => EntryKind::SlowResume(pending.resume_pc),
                    _ => return None,
                };
                let general_id = self.entries.iter().find_map(|s| {
                    if std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(&unit))
                        && let SlotKind::General { id, .. } = s.kind
                    {
                        Some(id)
                    } else {
                        None
                    }
                })?;
                return self.run_general(general_id, entry_kind, active, block, budget, realm);
            } else if active.pc == pending.handoff_pc {
                return None;
            } else {
                active.baseline_resume = None;
                return None;
            }
        }
        if active.pc != 0 || active.native_entry_attempted {
            return None;
        }
        let index = self.slot_index(&unit)?;
        if !self.ensure_compiled(index, block) {
            return None;
        }
        match &self.entries[index].kind {
            SlotKind::Scalar(code) => {
                let (locals, arguments) = active.registers.split_at_mut(block.locals);
                if !arguments
                    .get(FIRST_ARGUMENT..)?
                    .iter()
                    .all(|v| v.as_scalar().is_some())
                {
                    self.stats.declined += 1;
                    return None;
                }
                active.native_entry_attempted = true;
                match code.execute_activation_frame(
                    EntryKind::FunctionEntry,
                    locals,
                    arguments,
                    *budget,
                ) {
                    Ok(NativeExecution::Return {
                        value,
                        remaining_budget,
                    }) => {
                        *budget = remaining_budget;
                        self.stats.returns += 1;
                        Some(Ok(Exit::Return(value)))
                    }
                    Ok(NativeExecution::SlowExit {
                        pc,
                        remaining_budget,
                        ..
                    }) => {
                        active.pc = pc;
                        *budget = remaining_budget;
                        self.stats.exits += 1;
                        None
                    }
                    Ok(NativeExecution::BudgetExceeded { pc }) => {
                        *budget = 0;
                        self.stats.budget_exits += 1;
                        Some(Err(Error::BudgetExceeded(pc)))
                    }
                    _ => Some(Err(Error::Heap)),
                }
            }
            SlotKind::General {
                id,
                prefer_loop_osr,
                ..
            } => {
                let id = *id;
                if *prefer_loop_osr || !self.executor.is_active(id) {
                    return None;
                }
                active.native_entry_attempted = true;
                self.run_general(id, EntryKind::FunctionEntry, active, block, budget, realm)
            }
            SlotKind::Uncompiled | SlotKind::Forward | SlotKind::Declined => None,
        }
    }

    pub(super) fn enter_osr(
        &mut self,
        active: &mut Activation<'_, B>,
        offset: usize,
        budget: &mut usize,
        realm: &Rc<Realm>,
    ) -> Option<Result<Exit, Error>> {
        let Code::Eval(unit) = active.block.clone() else {
            return None;
        };
        let block = &unit.0;
        if active
            .osr_attempted
            .contains(&(offset, crate::interpreter::OsrTier::Baseline))
        {
            return None;
        }
        let id = self.entries.iter().find_map(|s| {
            if std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(&unit))
                && let SlotKind::General { id, .. } = s.kind
            {
                Some(id)
            } else {
                None
            }
        })?;
        if !self.executor.has_osr_entry(id, offset) {
            return None;
        }
        active
            .osr_attempted
            .push((offset, crate::interpreter::OsrTier::Baseline));
        self.run_general(id, EntryKind::OsrLoop(offset), active, block, budget, realm)
    }

    fn run_general(
        &mut self,
        id: usize,
        entry: EntryKind,
        active: &mut Activation<'_, B>,
        block: &Block<B>,
        budget: &mut usize,
        realm: &Rc<Realm>,
    ) -> Option<Result<Exit, Error>> {
        let (locals, arguments) = active.registers.split_at_mut(block.locals);
        let result = self
            .executor
            .execute(id, entry, locals, arguments, realm, *budget)?;
        match result {
            Ok(NativeExecution::Return {
                value,
                remaining_budget,
            }) => {
                *budget = remaining_budget;
                self.stats.returns += 1;
                Some(Ok(Exit::Return(value)))
            }
            Ok(NativeExecution::CallHandoff {
                pc,
                resume_pc,
                remaining_budget,
            }) => {
                *budget = remaining_budget;
                active.pc = pc;
                active.baseline_resume = Some(BaselinePendingResume {
                    handoff_pc: pc,
                    resume_pc,
                    kind: BaselineResumeKind::Call,
                });
                None
            }
            Ok(NativeExecution::PropertyHandoff {
                pc,
                resume_pc,
                remaining_budget,
                ..
            }) => {
                if remaining_budget > 0
                    && match self.executor.try_property_fast_path(
                        id,
                        pc,
                        locals,
                        arguments,
                        &block.constants,
                        realm,
                    ) {
                        Ok(hit) => hit,
                        Err(err) => return Some(Err(err)),
                    }
                {
                    *budget = remaining_budget - 1;
                    active.baseline_resume = Some(BaselinePendingResume {
                        handoff_pc: pc,
                        resume_pc,
                        kind: BaselineResumeKind::Property,
                    });
                    Some(Ok(Exit::BaselineResume { resume: resume_pc }))
                } else {
                    *budget = remaining_budget;
                    active.pc = pc;
                    active.baseline_resume = Some(BaselinePendingResume {
                        handoff_pc: pc,
                        resume_pc,
                        kind: BaselineResumeKind::Property,
                    });
                    None
                }
            }
            Ok(NativeExecution::SlowExit {
                pc,
                remaining_budget,
                ..
            }) => {
                *budget = remaining_budget;
                self.stats.exits += 1;
                active.pc = pc;
                active.baseline_resume =
                    self.executor.slow_resume_offset(id, pc).map(|resume_pc| {
                        BaselinePendingResume {
                            handoff_pc: pc,
                            resume_pc,
                            kind: BaselineResumeKind::Slow,
                        }
                    });
                None
            }
            Ok(NativeExecution::BudgetExceeded { pc }) => {
                *budget = 0;
                self.stats.budget_exits += 1;
                Some(Err(Error::BudgetExceeded(pc)))
            }
            Err(ExecError::TypedWriteBack | ExecError::ChainTransfer) => Some(Err(Error::Heap)),
            _ => None,
        }
    }
}
