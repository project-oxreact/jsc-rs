// SPDX-License-Identifier: BSD-3-Clause
//! CLI view of the automatic tier scheduler.

#[cfg(feature = "baseline-jit")]
use jsc_rs::auto_tier::{AutoStats, AutoTier};
use jsc_rs::{compiler, interpreter, modules};

pub(super) const DEFAULT: bool = cfg!(all(
    feature = "baseline-jit",
    target_os = "linux",
    target_arch = "x86_64"
));

#[derive(Clone, Copy, Default)]
pub(super) struct Options {
    pub enabled: bool,
    pub disabled: bool,
    pub stats: bool,
}

impl Options {
    pub(super) fn validate(
        &self,
        baseline_selected: bool,
        ftl_selected: bool,
        dfg_selected: bool,
    ) -> Result<(), String> {
        let manual = baseline_selected || ftl_selected || dfg_selected;
        if self.disabled && (manual || self.enabled || self.stats) {
            return Err("--no-jit cannot be combined with JavaScript tier flags".into());
        }
        if (self.enabled || self.stats) && manual {
            return Err(
                "--auto-jit cannot be combined with --baseline-jit, --ftl-jit or --dfg-tier".into(),
            );
        }
        if self.stats && !self.enabled && !DEFAULT {
            return Err("--auto-jit-stats requires --auto-jit".into());
        }
        if self.enabled && !cfg!(feature = "baseline-jit") {
            return Err("--auto-jit requires building with --features baseline-jit".into());
        }
        if self.enabled && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err("--auto-jit is only supported on Linux x86-64".into());
        }
        Ok(())
    }

    #[cfg(feature = "baseline-jit")]
    fn report(&self, stats: &AutoStats) {
        if self.stats {
            #[cfg(feature = "dfg-tier")]
            super::write_dfg_stats(&stats.dfg);
            eprintln!(
                "auto-jit: baseline_entries={} baseline_osr={} baseline_returns={} baseline_compiled={} baseline_refused={} ftl_entries={} ftl_osr={} ftl_returns={} ftl_slow_exits={} ftl_guards={} ftl_budget_exits={} ftl_compiled={} ftl_refused={} promotions={} promotion_attempts={} promotion_failures={} demotions={} backoffs={} rejected_not_function={} rejected_native_handoff={} rejected_suspended={} rejected_cold={} rejected_unstable={} rejected_backoff={} rejected_unsupported={} rejected_refused={}",
                stats.baseline_entries,
                stats.baseline_osr_entries,
                stats.baseline_returns,
                stats.baseline_compiled,
                stats.baseline_refused,
                stats.ftl_entries,
                stats.ftl_osr_entries,
                stats.ftl_returns,
                stats.ftl_slow_exits,
                stats.ftl_guards,
                stats.ftl_budget_exits,
                stats.ftl_compiled,
                stats.ftl_refused,
                stats.promotions,
                stats.promotion_attempts,
                stats.promotion_failures,
                stats.demotions,
                stats.backoffs,
                stats.rejected_not_function,
                stats.rejected_native_handoff,
                stats.rejected_suspended,
                stats.rejected_cold,
                stats.rejected_unstable,
                stats.rejected_backoff,
                stats.rejected_unsupported,
                stats.rejected_refused,
            );
        }
    }

    pub(super) fn script(
        &self,
        script: &compiler::Script,
        budget: usize,
        print: impl FnMut(&[compiler::RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<compiler::RuntimeValue, interpreter::Error> {
        #[cfg(feature = "baseline-jit")]
        if self.enabled {
            let mut tier = AutoTier::new(script);
            let outcome = tier.execute_value_with_output_result(budget, print);
            self.report(tier.stats());
            return outcome;
        }
        script.execute_interpreted_with_output_result(budget, print)
    }

    pub(super) fn module(
        &self,
        graph: &modules::AsyncGraph,
        budget: usize,
        print: impl FnMut(&[compiler::RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<modules::Evaluation, interpreter::Error> {
        #[cfg(feature = "baseline-jit")]
        if self.enabled {
            let (outcome, stats) = graph.execute_with_auto_output_result(budget, print);
            self.report(&stats);
            return outcome;
        }
        graph.execute_interpreted_with_output_result(budget, print)
    }
}
