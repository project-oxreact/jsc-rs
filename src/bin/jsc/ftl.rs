// SPDX-License-Identifier: BSD-3-Clause
//! This tier reuses the sealed Linux x86-64 Baseline platform. Enabling
//! that build feature alone never selects an execution tier.
#[cfg(feature = "baseline-jit")]
use jsc_rs::ftl::{FtlTier, Stats};
use jsc_rs::{compiler, interpreter, modules};

#[derive(Default)]
pub(super) struct Options {
    pub enabled: bool,
    pub stats: bool,
}

impl Options {
    pub fn validate(&self, baseline_selected: bool) -> Result<(), String> {
        if (self.enabled || self.stats) && baseline_selected {
            return Err("--ftl-jit and --baseline-jit cannot be combined".into());
        }
        if self.stats && !self.enabled {
            return Err("--ftl-jit-stats requires --ftl-jit".into());
        }
        if self.enabled && !cfg!(feature = "baseline-jit") {
            return Err("--ftl-jit requires building with --features baseline-jit".into());
        }
        if self.enabled && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err("--ftl-jit is only supported on Linux x86-64".into());
        }
        Ok(())
    }

    #[cfg(feature = "baseline-jit")]
    fn report(&self, s: &Stats) {
        if self.stats {
            eprintln!(
                "ftl-jit: compiled={} refused={} code_bytes={} calls={} entries={} osr_attempts={} osr={} osr_rejected={} returns={} guards={} slow_exits={} budget_exits={} steps={} backedges={} errors={} inlined_sites={} inline_entries={} recovered_frames={} guarded_entries={} inline_osr={} inline_retired={} polymorphic_entries={} selector_entries={} handbacks={} megamorphic={} inline_bytes={} inline_instructions={} avoided_moves={} avoided_checks={}",
                s.compiled,
                s.refused,
                s.code_bytes,
                s.native_calls,
                s.machine_entries,
                s.osr_attempts,
                s.osr_entries,
                s.osr_rejected,
                s.native_returns,
                s.guards,
                s.exits,
                s.budget_exits,
                s.native_steps,
                s.backedges,
                s.errors,
                s.inlined_sites,
                s.inline_entries,
                s.recovered_frames,
                s.guarded_entries,
                s.inline_osr,
                s.inline_retired,
                s.polymorphic_entries,
                s.selector_entries,
                s.inline_handbacks,
                s.megamorphic_sites,
                s.inline_bytes,
                s.inline_instructions,
                s.avoided_moves,
                s.avoided_checks
            );
        }
    }

    pub fn script(
        &self,
        script: &compiler::Script,
        budget: usize,
        print: impl FnMut(&[compiler::RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<compiler::RuntimeValue, interpreter::Error> {
        #[cfg(feature = "baseline-jit")]
        if self.enabled {
            let mut tier = FtlTier::new(script);
            let outcome = tier.execute_value_with_output_result(budget, print);
            self.report(tier.stats());
            return outcome;
        }
        script.execute_value_with_output_result(budget, print)
    }

    pub fn module(
        &self,
        graph: &modules::AsyncGraph,
        budget: usize,
        print: impl FnMut(&[compiler::RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<modules::Evaluation, interpreter::Error> {
        #[cfg(feature = "baseline-jit")]
        if self.enabled {
            let (outcome, stats) = graph.execute_with_ftl_output_result(budget, print);
            self.report(&stats);
            return outcome;
        }
        graph.execute_with_output_result(budget, print)
    }
}
