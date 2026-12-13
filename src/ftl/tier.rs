// SPDX-License-Identifier: BSD-3-Clause
//! Dedicated FTL session for one Script. Uses the VM's existing warm
//! function-entry hook; ordinary execution and other tiers are unchanged.
//! No loop OSR, callback, property or lexical handoff entry is accepted.
use super::*;
use crate::{
    baseline::{EntryKind, ExecError, FIRST_ARGUMENT_REGISTER, NativeExecution, SlowExitReason},
    compiler::Script,
    interpreter::{self, BaselineHook, Realm, ScopeAccess},
};
use std::rc::Rc;

const MAX_FUNCTIONS: usize = 32;
const MAX_BYTES: usize = 4 << 20;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub compiled: usize,
    pub refused: usize,
    pub code_bytes: usize,
    pub native_calls: usize,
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

/// A bounded, monomorphic cache. The first hot scalar call chooses
/// the signature. Subsequent mismatches run the original interpreter.
pub struct FtlTier<'a> {
    script: &'a Script,
    cache: HashMap<usize, Result<NativeFunction, NativeError>>,
    stats: Stats,
}
impl<'a> FtlTier<'a> {
    pub fn new(script: &'a Script) -> Self {
        Self {
            script,
            cache: HashMap::new(),
            stats: Stats::default(),
        }
    }
    pub fn stats(&self) -> &Stats {
        &self.stats
    }
    pub fn compiled(&self, index: usize) -> Option<&NativeFunction> {
        self.cache.get(&index)?.as_ref().ok()
    }
    pub fn refusal(&self, index: usize) -> Option<&NativeError> {
        self.cache.get(&index)?.as_ref().err()
    }
    pub fn execute_value(&mut self, budget: usize) -> Result<RuntimeValue, interpreter::Error> {
        self.execute_with_output(budget, |_| {})
    }
    pub fn execute_with_output(
        &mut self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.script.run_with_baseline(
            budget,
            |args| {
                print(args);
                Ok(())
            },
            self,
        )
    }

    fn select(&mut self, index: usize, args: &[RuntimeValue]) -> Option<()> {
        if self.cache.contains_key(&index) {
            return Some(());
        }
        if self.cache.len() >= MAX_FUNCTIONS || self.stats.code_bytes >= MAX_BYTES {
            return None;
        }
        let signature = args
            .iter()
            .map(|v| {
                let word = v.as_scalar()?;
                if word.is_int32() && word.is_well_formed() {
                    Some(Rep::Int32)
                } else if word.is_boolean() {
                    Some(Rep::Boolean)
                } else {
                    None
                }
            })
            .collect::<Option<Vec<_>>>()?;
        let selected = compile_function(self.script, index, &signature, &ACTIVE).and_then(|f| {
            if f.code_size() > MAX_BYTES - self.stats.code_bytes {
                return Err(NativeError::CodeSize);
            }
            Ok(f)
        });
        match &selected {
            Ok(f) => {
                self.stats.compiled += 1;
                self.stats.code_bytes += f.code_size();
            }
            Err(_) => self.stats.refused += 1,
        }
        self.cache.insert(index, selected);
        Some(())
    }
    fn dispatch(
        &mut self,
        index: usize,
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
        self.select(index, args)?;
        let f = self.cache.get(&index)?.as_ref().ok()?;
        let run = match f.run(args, budget, &ACTIVE) {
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
                for (local, saved) in locals.iter_mut().zip(snapshot.saved()) {
                    if let Some((_, value)) = saved {
                        *local = RuntimeValue::Scalar(value.boxed());
                    }
                }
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
    fn try_execute(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        captured: &[usize],
        locals: &mut [RuntimeValue],
        arguments: &mut [RuntimeValue],
        budget: usize,
    ) -> Option<Result<NativeExecution, ExecError>> {
        if entry != EntryKind::FunctionEntry || !captured.is_empty() {
            return None;
        }
        self.dispatch(block_id?, locals, arguments, budget).map(Ok)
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
