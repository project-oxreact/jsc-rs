// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Opt-in Linux x86-64 Baseline execution tier over validated [`Script`] blocks.
//!
//! Default script execution (`Script::execute*`) remains purely interpreted.
//! Callers opt into Baseline compilation and execution via [`BaselineTier`] or
//! [`execute_script_with_baseline`], which consume [`Script::baseline_candidates`],
//! compile supported hot numeric blocks to strict-W^X x86-64 code, enter at
//! function entry (`pc == 0`) or hot-loop OSR (`op_loop_hint`), and fall back
//! to the interpreter when compilation is refused or a guard fails.

use super::function::{
    CompileError, CompiledBaselineBlock, EntryKind, ExecError, NativeExecution, SlowExitReason,
    compile_baseline_candidate,
};
use crate::compiler::Script;
use crate::interpreter::{self, BaselineHook, RuntimeValue};
use std::collections::HashMap;

/// Execution and compilation counters recorded by an opt-in [`BaselineTier`] run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BaselineStats {
    pub compiled_blocks: usize,
    pub refused_blocks: usize,
    pub native_entries: usize,
    pub native_osr_entries: usize,
    pub native_call_handoffs: usize,
    pub native_call_resumes: usize,
    pub native_property_handoffs: usize,
    pub native_property_resumes: usize,
    pub native_returns: usize,
    pub slow_exits: usize,
    pub budget_exits: usize,
    pub last_slow_exit: Option<(Option<usize>, usize, SlowExitReason)>,
}

/// Completion value and tiering statistics from [`execute_script_with_baseline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineRunResult {
    pub value: RuntimeValue,
    pub stats: BaselineStats,
}

/// Opt-in Baseline compiler/executor session bound to one validated [`Script`].
pub struct BaselineTier<'a> {
    script: &'a Script,
    cache: HashMap<Option<usize>, Result<CompiledBaselineBlock, CompileError>>,
    stats: BaselineStats,
}

impl<'a> BaselineTier<'a> {
    /// Create a new opt-in Baseline session for `script` with an empty code cache.
    #[must_use]
    pub fn new(script: &'a Script) -> Self {
        Self {
            script,
            cache: HashMap::new(),
            stats: BaselineStats::default(),
        }
    }

    /// Inspect [`Script::baseline_candidates`] and compile any hot candidate block
    /// not yet cached, returning the number of newly compiled native blocks.
    pub fn compile_hot_candidates(&mut self) -> usize {
        let mut newly_compiled = 0usize;
        for candidate in self.script.baseline_candidates() {
            let id = candidate.function_index();
            if self.cache.contains_key(&id) {
                continue;
            }
            match compile_baseline_candidate(candidate) {
                Ok(compiled) => {
                    self.stats.compiled_blocks += 1;
                    newly_compiled += 1;
                    self.cache.insert(id, Ok(compiled));
                }
                Err(err) => {
                    self.stats.refused_blocks += 1;
                    self.cache.insert(id, Err(err));
                }
            }
        }
        newly_compiled
    }

    /// Look up the compiled native block for `function_index` (`None` = script entry).
    #[must_use]
    pub fn compiled_block(&self, function_index: Option<usize>) -> Option<&CompiledBaselineBlock> {
        self.cache
            .get(&function_index)
            .and_then(|r| r.as_ref().ok())
    }

    /// Look up why `function_index` was refused compilation, if it was attempted and refused.
    #[must_use]
    pub fn refusal(&self, function_index: Option<usize>) -> Option<&CompileError> {
        self.cache
            .get(&function_index)
            .and_then(|r| r.as_ref().err())
    }

    /// Accumulated compilation and native execution statistics for this session.
    #[must_use]
    pub const fn stats(&self) -> &BaselineStats {
        &self.stats
    }

    /// Execute `script` with opt-in Baseline promotion and interpreter fallback.
    pub fn execute_value(&mut self, budget: usize) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output(budget, |_| {})
    }

    /// Execute `script` with opt-in Baseline promotion, capturing `print(...)` output.
    pub fn execute_value_with_output(
        &mut self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output_result(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Execute `script` with opt-in Baseline promotion and a fallible `print(...)` sink.
    pub fn execute_value_with_output_result(
        &mut self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.script.run_with_baseline(budget, print, self)
    }
}

impl BaselineHook for BaselineTier<'_> {
    fn try_execute(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
    ) -> Option<Result<NativeExecution, ExecError>> {
        if !self.cache.contains_key(&block_id) {
            self.compile_hot_candidates();
        }
        let compiled = self.cache.get(&block_id)?.as_ref().ok()?;
        match entry {
            EntryKind::FunctionEntry => self.stats.native_entries += 1,
            EntryKind::OsrLoop(offset) => {
                if compiled.osr_bytecode_offset() != Some(offset) {
                    return None;
                }
                self.stats.native_osr_entries += 1;
            }
            EntryKind::CallResume(resume_pc) => {
                if !compiled.has_call_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_call_resumes += 1;
            }
            EntryKind::PropertyResume(resume_pc) => {
                if !compiled.has_property_resume_offset(resume_pc) {
                    return None;
                }
                self.stats.native_property_resumes += 1;
            }
        }
        let result = compiled.execute_activation_frame(entry, locals, arguments, budget);
        match &result {
            Ok(NativeExecution::Return { .. }) => self.stats.native_returns += 1,
            Ok(NativeExecution::CallHandoff { .. }) => self.stats.native_call_handoffs += 1,
            Ok(NativeExecution::PropertyHandoff { .. }) => {
                self.stats.native_property_handoffs += 1;
            }
            Ok(NativeExecution::SlowExit { pc, reason, .. }) => {
                self.stats.slow_exits += 1;
                self.stats.last_slow_exit = Some((block_id, *pc, *reason));
            }
            Ok(NativeExecution::BudgetExceeded { .. }) => self.stats.budget_exits += 1,
            Err(_) => {}
        }
        Some(result)
    }
}

/// Opt-in convenience helper: execute `script` with the Linux x86-64 Baseline tier
/// enabled for hot integer blocks, falling back transparently to the interpreter.
pub fn execute_script_with_baseline(
    script: &Script,
    budget: usize,
) -> Result<BaselineRunResult, interpreter::Error> {
    let mut tier = BaselineTier::new(script);
    let value = tier.execute_value(budget)?;
    Ok(BaselineRunResult {
        value,
        stats: tier.stats,
    })
}

/// Like [`execute_script_with_baseline`], forwarding `print(...)` calls to `print`.
pub fn execute_script_with_baseline_and_output(
    script: &Script,
    budget: usize,
    print: impl FnMut(&[RuntimeValue]),
) -> Result<BaselineRunResult, interpreter::Error> {
    let mut tier = BaselineTier::new(script);
    let value = tier.execute_value_with_output(budget, print)?;
    Ok(BaselineRunResult {
        value,
        stats: tier.stats,
    })
}
