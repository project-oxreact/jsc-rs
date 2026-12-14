// SPDX-License-Identifier: BSD-3-Clause
//! Per-session baseline entries for retained, side-effect-free scalar functions.
//! The eval code object is the cache identity. It has no global block index.
//! A weak key prevents stale hits after GC without extending a closure's life.
use super::*;
use crate::baseline::{CompiledBaselineBlock, EntryKind, NativeExecution};
use crate::compiler::{BlockView, application::ScalarTierStats};

const MAX_ENTRIES: usize = 32;
const WARMUP: u8 = 4;
const MAX_BYTES: usize = 4096;

struct Slot<B> {
    key: std::rc::Weak<(Block<B>, Rc<[u16]>, Origin)>,
    calls: u8,
    code: Option<CompiledBaselineBlock>,
}

pub(super) struct Cache<B> {
    entries: Vec<Slot<B>>,
    pub(super) stats: ScalarTierStats,
}

impl<B: Copy> Cache<B> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            stats: ScalarTierStats::default(),
        }
    }

    fn compile(block: &Block<B>) -> Option<CompiledBaselineBlock> {
        if !block.handlers.is_empty()
            || !block.eval_sites.is_empty()
            || !block.captured.is_empty()
            || !block.calls.is_empty()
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
            if !matches!(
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
            ) {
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

    pub(super) fn enter(
        &mut self,
        active: &mut Activation<'_, B>,
        budget: &mut usize,
    ) -> Option<Result<Exit, Error>> {
        let Code::Eval(unit) = &active.block else {
            return None;
        };
        let block = &unit.0;
        if active.pc != 0
            || active.native_entry_attempted
            || active.constructing
            || active.last_capture.is_some()
            || !active.saved.is_empty()
            || !active.declarations.is_empty()
            || active.request
            || active.trap.is_some()
            || active.async_promise.is_some()
            || !matches!(block.kind, FunctionKind::Ordinary | FunctionKind::Callable)
        {
            return None;
        }
        let slot = if let Some(i) = self
            .entries
            .iter()
            .position(|s| std::ptr::eq(s.key.as_ptr(), Rc::as_ptr(unit)))
        {
            &mut self.entries[i]
        } else {
            if self.entries.len() == MAX_ENTRIES {
                self.entries.retain(|s| s.key.strong_count() != 0);
                if self.entries.len() == MAX_ENTRIES {
                    return None;
                }
            }
            self.entries.push(Slot {
                key: Rc::downgrade(unit),
                calls: 0,
                code: None,
            });
            self.entries.last_mut()?
        };
        if slot.calls < WARMUP {
            slot.calls += 1;
            if slot.calls < WARMUP {
                return None;
            }
            slot.code = Self::compile(block);
            if let Some(code) = &slot.code {
                self.stats.compiled += 1;
                self.stats.mapped_bytes += code.mapped_code_len();
            } else {
                self.stats.declined += 1
            }
        }
        let code = slot.code.as_ref()?;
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
        match code.execute_activation_frame(EntryKind::FunctionEntry, locals, arguments, *budget) {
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
                // The baseline executor materializes the pre-op locals. Resume
                // the same activation in the interpreter without replay.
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
            // No operation on the admission list can hand off to script.
            _ => Some(Err(Error::Heap)),
        }
    }
}
