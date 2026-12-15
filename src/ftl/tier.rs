// SPDX-License-Identifier: BSD-3-Clause
//! Dedicated FTL session for one Script. Uses the VM's existing warm
//! function and loop hooks. Only eligible script frames enter native
//! code. Call, property and lexical handoffs remain in the interpreter.
mod deopt;
use super::*;
use crate::{
    baseline::{EntryKind, ExecError, FIRST_ARGUMENT_REGISTER, NativeExecution, SlowExitReason},
    compiler::Script,
    interpreter::{self, BaselineHook, Realm, ScopeAccess},
};
use std::rc::Rc;

use super::select::Cache;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub compiled: usize,
    pub inlined_sites: usize,
    pub inline_entries: usize,
    pub guarded_attempts: usize,
    pub inline_instructions: usize,
    pub inline_bytes: usize,
    pub avoided_checks: usize,
    pub avoided_moves: usize,
    pub guarded_entries: usize,
    pub selector_entries: usize,
    pub polymorphic_entries: usize,
    pub inline_handbacks: usize,
    pub megamorphic_sites: usize,
    pub inline_retries: usize,
    pub recursive_refusals: usize,
    pub inline_replacements: usize,
    pub inline_retired: usize,
    pub inline_osr: usize,
    pub inline_refusals: usize,
    pub inline_stack_refusals: usize,
    pub recovered_operands: usize,
    pub recovered_frames: usize,
    pub last_inline_budget: Option<inline::Location>,
    pub last_inline_exit: Option<(Reason, Vec<inline::Location>)>,
    pub cache_hits: usize,
    pub retired: usize,
    pub widened: usize,
    pub range_versions: usize,
    pub range_retries: usize,
    pub resident_bytes: usize,
    pub version_limit: usize,
    pub refused: usize,
    pub code_bytes: usize,
    pub compile_nanos: u64,
    pub native_calls: usize,
    pub loop_versions: usize,
    pub loop_entries: usize,
    pub loop_refusals: usize,
    pub osr_attempts: usize,
    pub osr_entries: usize,
    pub osr_rejected: usize,
    pub machine_entries: usize,
    pub native_returns: usize,
    pub guards: usize,
    pub exits: usize,
    pub budget_exits: usize,
    pub native_steps: usize,
    pub backedges: usize,
    pub errors: usize,
    pub last_exit: Option<(usize, Site)>,
}

/// A bounded cache of guarded scalar variants tied to one script.
pub struct FtlTier<'a> {
    script: &'a Script,
    cache: Cache,
    inline: Option<inline_cache::Cache>,
    loops: super::region::Loops,
    stats: Stats,
    exits: deopt::Exits<'a>,
}
impl<'a> FtlTier<'a> {
    pub fn new(script: &'a Script) -> Self {
        Self {
            script,
            cache: Cache::default(),
            inline: Some(inline_cache::Cache::default()),
            loops: super::region::Loops::default(),
            stats: Stats::default(),
            exits: deopt::Exits::default(),
        }
    }
    pub fn exit_writes(&self) -> crate::baseline::deopt::WriteStats {
        self.exits.counts
    }
    pub fn set_recovery_mode(&mut self, mode: crate::baseline::deopt::Mode) {
        self.exits.mode = mode;
    }
    /// Retain only one guarded identity per caller for comparisons.
    pub fn monomorphic(script: &'a Script) -> Self {
        let mut tier = Self::new(script);
        tier.inline.as_mut().unwrap().monomorphic = true;
        tier
    }
    /// Control for comparing native leaf dispatch with caller inlining.
    pub fn without_inlining(script: &'a Script) -> Self {
        Self {
            inline: None,
            ..Self::new(script)
        }
    }
    pub fn stats(&self) -> &Stats {
        &self.stats
    }
    pub fn compiled(&self, index: usize) -> Option<&NativeFunction> {
        self.cache.compiled(index)
    }
    pub fn refusal(&self, index: usize) -> Option<&NativeError> {
        self.cache.refusal(index)
    }
    pub(crate) fn is_permanently_blocked(&self, index: usize) -> bool {
        self.cache.is_blocked(index)
    }
    pub fn execute_value(&mut self, budget: usize) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_with_output(budget, |_| {})
    }
    pub fn execute_with_output(
        &mut self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output_result(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Host callbacks run in the VM and may abort execution. Native
    /// return values have already been boxed before the callback runs.
    pub fn execute_value_with_output_result(
        &mut self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.begin_session();
        self.script.run_with_baseline(budget, print, self)
    }

    pub(crate) fn begin_session(&mut self) {
        if let Some(cache) = &mut self.inline {
            cache.begin_execution(&mut self.stats);
        }
    }

    fn dispatch(
        &mut self,
        index: usize,
        osr: Option<usize>,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        budget: usize,
    ) -> Option<NativeExecution> {
        let view = self.script.function_block(index)?;
        let first = FIRST_ARGUMENT_REGISTER as usize;
        if locals.len() != view.locals() || view.parameters() > b3::GPR_COUNT as usize {
            return None;
        }
        let args = arguments.get(first..first + view.parameters())?;
        let result = self
            .cache
            .run(self.script, index, args, &mut self.stats, |f| match osr {
                Some(pc) => f.run_osr(pc, locals, args, budget, &ACTIVE),
                None => f.run(args, budget, &ACTIVE),
            });
        let result = match (result, osr) {
            (None | Some(Err(NativeError::MissingOsr(_) | NativeError::OsrLocal(_))), Some(pc)) => {
                self.loops
                    .run(self.script, index, pc, locals, budget, &mut self.stats)?
            }
            (result, _) => result?,
        };
        let run = match result {
            Err(NativeError::MissingOsr(_) | NativeError::OsrLocal(_)) => return None,
            Ok(run) => run,
            Err(_) => {
                self.stats.errors += 1;
                return None;
            }
        };
        let stats = &mut self.stats;
        stats.native_calls += usize::from(run.entries != 0);
        stats.machine_entries = stats.machine_entries.saturating_add(run.entries);
        stats.backedges = stats.backedges.saturating_add(run.backedges);
        stats.native_steps = stats.native_steps.saturating_add(run.steps);
        let remaining_budget = run.remaining;
        match run.completion {
            Completion::Guard(_) => {
                stats.guards += 1;
                None
            }
            Completion::Cancelled => None,
            Completion::Budget { pc } => {
                stats.budget_exits += 1;
                Some(NativeExecution::BudgetExceeded { pc })
            }
            Completion::Return(value) => {
                stats.native_returns += 1;
                Some(NativeExecution::Return {
                    value: RuntimeValue::Scalar(value.boxed()),
                    remaining_budget,
                })
            }
            Completion::Exit(snapshot) => {
                // All data is validated before writing the activation. Dead slots
                // retain their entry values; the VM resumes before the failed op.
                let site = snapshot.site();
                if locals.len() != snapshot.saved().len() {
                    stats.errors += 1;
                    return None;
                }
                self.exits.restore(self.script, index, &snapshot, locals);
                stats.exits += 1;
                stats.last_exit = Some((index, site));
                // The hook uses a single integer-promotion exit for out-of-domain
                // numeric results. Keep the precise FTL cause in the site above.
                Some(NativeExecution::SlowExit {
                    pc: site.origin.offset,
                    reason: SlowExitReason::Int32Overflow,
                    remaining_budget,
                })
            }
        }
    }
}

impl BaselineHook for FtlTier<'_> {
    fn try_inline(&mut self, input: inline_cache::Request<'_>) -> Option<inline_cache::Action> {
        let osr = input.osr.is_some();
        let action = self
            .inline
            .as_mut()?
            .run(self.script, input, &mut self.stats)?;
        if osr && matches!(action, inline_cache::Action::Interpret) {
            self.stats.osr_attempts += 1;
            self.stats.osr_rejected += 1;
        }
        Some(action)
    }
    #[allow(clippy::too_many_arguments)]
    fn try_execute_chained(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        frame: crate::baseline::NativeFrame<'_>,
        budget: usize,
        _limits: interpreter::ChainLimits,
        _realm: Option<&std::rc::Rc<interpreter::Realm>>,
        _global_scope_mask: u64,
    ) -> Option<Result<interpreter::ChainExecution, ExecError>> {
        let crate::baseline::NativeFrame {
            locals,
            arguments,
            captured,
            ..
        } = frame;
        if !captured.is_empty() {
            return None;
        }
        let index = block_id?;
        let osr = match entry {
            EntryKind::FunctionEntry => None,
            EntryKind::OsrLoop(pc) => Some(pc),
            _ => return None,
        };
        let outcome = self.dispatch(index, osr, locals, arguments, budget);
        if osr.is_some() {
            self.stats.osr_attempts += 1;
            if outcome.is_some() {
                self.stats.osr_entries += 1;
            } else {
                self.stats.osr_rejected += 1;
            }
        }
        outcome.map(interpreter::ChainExecution::Direct).map(Ok)
    }
    // Only pure scalar functions enter this tier. An interpreter handoff
    // completes the activation in bytecode, with no native continuation.
    fn call_site_info(&self, _: Option<usize>, _: usize) -> Option<interpreter::CallSiteInfo> {
        None
    }
    fn try_call_fast_path(
        &mut self,
        _: Option<usize>,
        _: usize,
        _: interpreter::ObservedCallCallee,
    ) -> bool {
        false
    }
    fn slow_resume_offset(&self, _: Option<usize>, _: usize) -> Option<usize> {
        None
    }
    fn on_abrupt_completion(&mut self, _: Option<usize>, _: usize, _: bool) {}
    fn try_property_fast_path(
        &mut self,
        _: Option<usize>,
        _: usize,
        _: &mut [RuntimeValue],
        _: &[RuntimeValue],
        _: &[RuntimeValue],
        _: &Rc<Realm>,
    ) -> Result<bool, interpreter::Error> {
        Ok(false)
    }
    fn try_scope_fast_path(&mut self, _: Option<usize>, _: usize, _: &mut dyn ScopeAccess) -> bool {
        false
    }
}

impl crate::modules::AsyncGraph {
    /// Evaluate through the ordinary module job queue. Only eligible
    /// functions in this graph's static script can enter the FTL cache.
    pub fn execute_with_ftl_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> (
        Result<crate::modules::Evaluation, interpreter::Error>,
        Stats,
    ) {
        let mut tier = FtlTier::new(&self.0);
        let outcome = tier
            .execute_value_with_output_result(budget, print)
            .and_then(|value| match value {
                RuntimeValue::Object(promise) => promise.module_evaluation(),
                _ => Err(interpreter::Error::Heap),
            });
        (outcome, tier.stats)
    }
}
