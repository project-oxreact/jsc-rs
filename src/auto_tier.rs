// SPDX-License-Identifier: BSD-3-Clause
//! Automatic Baseline and FTL selection with optional DFG graph fallback.
//!
//! One VM execution drives both tiers through the public [`BaselineHook`]
//! dispatch interface. Baseline remains the default owner. A block is offered
//! to FTL only after stable native Baseline entries and only on a fresh
//! function entry or loop OSR, never while a native continuation or suspended
//! frame is active.
//!
//! The module is deliberately a scheduler over the existing hooks. It does not
//! clone interpreter state, run a nested VM, inspect compiler optimizer
//! internals, or retain generated code, script roots, or GC data.

use crate::baseline::{
    BaselineTier, BlockTransitionCounters, EntryKind, ExecError, FrameLease, NativeExecution,
    NativeFrame, PropertySiteFeedback,
};
use crate::compiler::{LinkError, Script};
use crate::ftl::FtlTier;
use crate::interpreter::{
    self, BaselineHook, CallSiteInfo, ChainExecution, ChainLimits, ObservedCallCallee, Realm,
    RuntimeValue, ScopeAccess,
};
use std::collections::HashMap;
use std::rc::Rc;

/// Bounded policy for automatic Baseline ownership and FTL promotion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoPolicy {
    /// Native Baseline entries, including loop OSR, required before an FTL trial.
    pub min_entries: usize,
    /// Native Baseline returns required before an FTL trial.
    pub min_returns: usize,
    /// Consecutive stable Baseline observations required before an FTL trial.
    pub stable_entries: u32,
    /// Baseline entries to wait after one failed FTL trial.
    pub backoff_entries: usize,
    /// Ceiling for repeated failed trials.
    pub max_backoff_entries: usize,
    /// Slow exits allowed after a successful promotion before returning to Baseline.
    pub max_deopts: usize,
}

impl Default for AutoPolicy {
    fn default() -> Self {
        Self {
            min_entries: 4,
            min_returns: 2,
            stable_entries: 2,
            backoff_entries: 8,
            max_backoff_entries: 4096,
            max_deopts: 2,
        }
    }
}

/// Which tier declined or jettisoned a hot function or script entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclinedTier {
    Baseline,
    Ftl,
}

/// Complete record of one site declined, refused, jettisoned, or backed off
/// during an [`AutoTier`] execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclinedSite {
    pub block_id: Option<usize>,
    pub label: String,
    pub name: Option<String>,
    pub tier: DeclinedTier,
    pub reason: String,
}

/// Why a site stayed on Baseline or lost its FTL attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromotionRejection {
    NotFunction,
    NativeHandoffActive,
    SuspendedFrame,
    Cold,
    Unstable,
    Backoff,
    Unsupported,
    Refused,
}

/// Per-tier and promotion counters for one automatic run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoStats {
    /// DFG graph executions in the most recent run, separate from native entries.
    #[cfg(feature = "dfg-tier")]
    pub dfg: crate::dfg::DfgStats,
    /// Baseline-owned native entries, including OSR.
    pub baseline_entries: usize,
    /// The OSR subset of `baseline_entries`.
    pub baseline_osr_entries: usize,
    pub baseline_returns: usize,
    /// Baseline blocks resident at the end of the run.
    pub baseline_compiled: usize,
    /// Baseline blocks refused at the end of the run.
    pub baseline_refused: usize,
    /// FTL machine entries, including inline-cache entries and OSR.
    pub ftl_entries: usize,
    /// The OSR subset of `ftl_entries`.
    pub ftl_osr_entries: usize,
    pub ftl_returns: usize,
    pub ftl_slow_exits: usize,
    pub ftl_guards: usize,
    pub ftl_budget_exits: usize,
    /// FTL blocks compiled at the end of the run.
    pub ftl_compiled: usize,
    /// FTL blocks refused at the end of the run.
    pub ftl_refused: usize,
    /// Successful first FTL entries.
    pub promotions: usize,
    /// FTL trials started.
    pub promotion_attempts: usize,
    /// FTL trials that did not enter native code.
    pub promotion_failures: usize,
    /// Promoted sites returned to Baseline after repeated slow exits or guards.
    pub demotions: usize,
    /// Backoff windows opened after a failed trial or demotion.
    pub backoffs: usize,
    pub rejected_not_function: usize,
    pub rejected_native_handoff: usize,
    pub rejected_suspended: usize,
    pub rejected_cold: usize,
    pub rejected_unstable: usize,
    pub rejected_backoff: usize,
    pub rejected_unsupported: usize,
    pub rejected_refused: usize,
}

const TIER_MAP_WORK_BUDGET: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FtlEligibility {
    Eligible,
    StaticUnsupported,
}

fn is_static_ftl_unsupported_opcode(name: &str) -> bool {
    matches!(
        name,
        "op_get_by_val"
            | "op_put_by_val"
            | "op_put_by_val_direct"
            | "op_get_by_id"
            | "op_put_by_id"
            | "op_put_by_id_direct"
            | "op_del_by_id"
            | "op_del_by_val"
            | "op_in_by_id"
            | "op_in_by_val"
            | "op_instanceof"
            | "op_new_object"
            | "op_new_array"
            | "op_new_array_with_size"
            | "op_new_array_buffer"
            | "op_create_this"
            | "op_construct"
            | "op_new_func"
            | "op_new_func_exp"
            | "op_new_generator_func"
            | "op_new_async_func"
            | "op_direct_eval"
            | "op_put_to_scope"
            | "op_to_this"
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SiteState {
    stable: u32,
    last_entries: usize,
    last_returns: usize,
    last_slow_exits: usize,
    last_jettisons: usize,
    promoted: bool,
    backoff_until: usize,
    backoff_failures: u32,
    promotion_attempted: bool,
    ftl_deopts: usize,
    eligibility: Option<FtlEligibility>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackoffKind {
    Transient,
    Permanent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Baseline,
    Ftl,
}

/// A single-execution Baseline/FTL composite.
pub struct AutoTier<'a> {
    script: &'a Script,
    baseline: BaselineTier<'a>,
    ftl: FtlTier<'a>,
    owners: HashMap<Option<usize>, Owner>,
    sites: HashMap<Option<usize>, SiteState>,
    stats: AutoStats,
    policy: AutoPolicy,
    tier_map_prescreened: usize,
}

impl<'a> AutoTier<'a> {
    #[must_use]
    pub fn new(script: &'a Script) -> Self {
        Self::with_policy(script, AutoPolicy::default())
    }

    #[must_use]
    pub fn with_policy(script: &'a Script, policy: AutoPolicy) -> Self {
        Self {
            script,
            baseline: BaselineTier::new(script),
            ftl: FtlTier::new(script),
            owners: HashMap::new(),
            sites: HashMap::new(),
            stats: AutoStats::default(),
            policy,
            tier_map_prescreened: 0,
        }
    }

    /// Number of warm functions declined statically via [`crate::compiler::BlockLayout::tier_map`]
    /// before attempting FTL compilation or backoff retries.
    #[must_use]
    pub const fn tier_map_prescreened(&self) -> usize {
        self.tier_map_prescreened
    }

    #[must_use]
    pub const fn policy(&self) -> AutoPolicy {
        self.policy
    }

    #[must_use]
    pub const fn stats(&self) -> &AutoStats {
        &self.stats
    }

    #[must_use]
    pub fn ftl_stats(&self) -> &crate::ftl::Stats {
        self.ftl.stats()
    }

    /// Per-block Baseline transitions, if that block was observed.
    #[must_use]
    pub fn baseline_block_stats(
        &self,
        function_index: Option<usize>,
    ) -> Option<&BlockTransitionCounters> {
        self.baseline.block_stats(function_index)
    }

    /// Per-property-site Baseline feedback for `(function_index, pc)`.
    #[must_use]
    pub fn baseline_property_site_feedback(
        &self,
        function_index: Option<usize>,
        pc: usize,
    ) -> Option<&PropertySiteFeedback> {
        self.baseline.property_site_feedback(function_index, pc)
    }

    /// Accumulated Baseline session counters from the underlying Baseline tier.
    #[must_use]
    pub const fn baseline_stats(&self) -> &crate::baseline::BaselineStats {
        self.baseline.stats()
    }

    /// Bounded per-function Baseline tier report for this automatic session.
    #[must_use]
    pub fn baseline_tier_report(&self) -> crate::tier_report::TierReport {
        crate::tier_report::TierReport::from_tier(self.script, &self.baseline)
    }

    /// Generated native machine-code bytes emitted during this session as
    /// `(baseline_bytes, ftl_bytes)`.
    #[must_use]
    pub fn generated_code_bytes(&self) -> (usize, usize) {
        (
            self.baseline.stats().emitted_code_bytes,
            self.ftl.stats().code_bytes,
        )
    }

    /// Cumulative compilation time in nanoseconds as `(baseline_nanos, ftl_nanos)`.
    #[must_use]
    pub fn compile_nanos(&self) -> (u64, u64) {
        (
            self.baseline.stats().compile_nanos,
            self.ftl.stats().compile_nanos,
        )
    }

    /// Every site declined, refused, jettisoned, retired, or backed off across
    /// both Baseline and FTL in deterministic script order.
    #[must_use]
    pub fn declined_sites(&self) -> Vec<DeclinedSite> {
        let mut out = Vec::new();
        for position in 0..=self.script.function_count() {
            let block_id = match position {
                0 => None,
                n => Some(n - 1),
            };
            let label = match block_id {
                None => "entry".to_owned(),
                Some(index) => format!("fn{index}"),
            };
            let name = self.script.tier_function_name(block_id).map(str::to_owned);
            if let Some(refusal) = self.baseline.refusal(block_id) {
                out.push(DeclinedSite {
                    block_id,
                    label: label.clone(),
                    name: name.clone(),
                    tier: DeclinedTier::Baseline,
                    reason: format!("refused:{refusal}"),
                });
            } else if let Some((reason, retired)) = self.baseline.jettison_state(block_id) {
                let state = if retired { "retired" } else { "jettisoned" };
                out.push(DeclinedSite {
                    block_id,
                    label: label.clone(),
                    name: name.clone(),
                    tier: DeclinedTier::Baseline,
                    reason: format!("{state}:{reason:?}"),
                });
            }
            if let Some(index) = block_id {
                if let Some(refusal) = self.ftl.refusal(index) {
                    out.push(DeclinedSite {
                        block_id,
                        label,
                        name,
                        tier: DeclinedTier::Ftl,
                        reason: format!("refused:{refusal:?}"),
                    });
                } else if let Some(site) = self.sites.get(&block_id) {
                    if site.eligibility == Some(FtlEligibility::StaticUnsupported) {
                        out.push(DeclinedSite {
                            block_id,
                            label,
                            name,
                            tier: DeclinedTier::Ftl,
                            reason: "prescreened:static-unsupported".to_owned(),
                        });
                    } else if site.backoff_until > 0 && !site.promoted {
                        let kind = if site.backoff_until == usize::MAX {
                            "permanent-backoff"
                        } else {
                            "transient-backoff"
                        };
                        out.push(DeclinedSite {
                            block_id,
                            label,
                            name,
                            tier: DeclinedTier::Ftl,
                            reason: format!("{kind}:failures={}", site.backoff_failures),
                        });
                    }
                }
            }
        }
        out
    }

    /// Install a typed DOMJIT host function on this automatic tier session.
    pub fn install_host_function(&mut self, function: crate::domjit::HostFunction) {
        self.baseline.install_host_function(function);
    }

    /// Install a scalar DOMJIT numeric kernel on this automatic tier session.
    pub fn install_numeric_kernel(&mut self, kernel: crate::domjit::NumericKernel) {
        self.baseline.install_numeric_kernel(kernel);
    }

    /// Aggregated DOMJIT call-site dispatch cache statistics across this session.
    #[must_use]
    pub fn dispatch_stats(&self) -> crate::domjit::DispatchStats {
        self.baseline.dispatch_stats()
    }

    /// Direct DOMJIT host-call execution counters from the underlying Baseline tier.
    #[must_use]
    pub const fn host_call_stats(&self) -> crate::domjit::DirectStats {
        self.baseline.stats().host_calls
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

    pub fn execute_value_with_output_result(
        &mut self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> Result<RuntimeValue, interpreter::Error> {
        self.baseline.begin_session();
        self.ftl.begin_session();
        // Native code gets first refusal. Both hooks share one interpreter
        // stack, so DFG fallback cannot replay a completed native operation.
        #[cfg(feature = "dfg-tier")]
        let mut dfg = crate::dfg::DfgTier::new(self.script);
        let outcome = self.script.run_with_tiers(
            budget,
            print,
            interpreter::TierHooks {
                baseline: self,
                #[cfg(feature = "dfg-tier")]
                dfg: Some(&mut dfg),
            },
        );
        #[cfg(feature = "dfg-tier")]
        {
            self.stats.dfg = dfg.stats().clone();
        }
        self.baseline.finish_session();
        self.refresh_tier_totals();
        outcome
    }

    fn reject(&mut self, reason: PromotionRejection) {
        let stats = &mut self.stats;
        match reason {
            PromotionRejection::NotFunction => stats.rejected_not_function += 1,
            PromotionRejection::NativeHandoffActive => stats.rejected_native_handoff += 1,
            PromotionRejection::SuspendedFrame => stats.rejected_suspended += 1,
            PromotionRejection::Cold => stats.rejected_cold += 1,
            PromotionRejection::Unstable => stats.rejected_unstable += 1,
            PromotionRejection::Backoff => stats.rejected_backoff += 1,
            PromotionRejection::Unsupported => stats.rejected_unsupported += 1,
            PromotionRejection::Refused => stats.rejected_refused += 1,
        }
    }

    fn baseline_counters(&self, id: Option<usize>) -> Option<(usize, usize, usize, usize)> {
        let counters = self.baseline.block_stats(id)?;
        Some((
            counters.entries + counters.osr_entries,
            counters.returns,
            counters.slow_exits,
            counters.jettisons,
        ))
    }

    fn backoff_after(&self, failures: u32) -> usize {
        let shift = failures.saturating_sub(1).min(12);
        self.policy
            .backoff_entries
            .saturating_mul(1usize << shift)
            .min(self.policy.max_backoff_entries)
    }

    fn open_backoff(&mut self, id: Option<usize>, entries: usize, permanent: BackoffKind) {
        let failures = self.sites.get(&id).map_or(0, |site| site.backoff_failures);
        let failures = failures.saturating_add(1);
        let wait = self.backoff_after(failures);
        let site = self.sites.entry(id).or_default();
        site.backoff_failures = failures;
        site.backoff_until = match permanent {
            BackoffKind::Permanent => usize::MAX,
            BackoffKind::Transient => entries.saturating_add(wait),
        };
        site.promoted = false;
        site.promotion_attempted = false;
        site.ftl_deopts = 0;
        site.stable = 0;
        site.last_entries = 0;
        site.last_returns = 0;
        site.last_slow_exits = 0;
        site.last_jettisons = 0;
        self.stats.backoffs = self.stats.backoffs.saturating_add(1);
    }

    fn prescreen_ftl(&self, index: usize) -> FtlEligibility {
        let layouts = self.script.layout();
        let Some(block) = layouts.get(index + 1) else {
            return FtlEligibility::Eligible;
        };
        if block.generator
            || block.async_generator
            || !block.handlers.is_empty()
            || !block.eval_sites.is_empty()
        {
            return FtlEligibility::StaticUnsupported;
        }
        match block.tier_map(TIER_MAP_WORK_BUDGET) {
            Err(LinkError::Unsupported(_)) => FtlEligibility::StaticUnsupported,
            Err(_) => FtlEligibility::Eligible,
            Ok(map) => {
                if map.sites.iter().any(|site| {
                    site.reachable
                        && (site.handler.is_some()
                            || is_static_ftl_unsupported_opcode(site.instruction.opcode.name))
                }) {
                    FtlEligibility::StaticUnsupported
                } else {
                    FtlEligibility::Eligible
                }
            }
        }
    }

    fn should_promote(
        &mut self,
        id: Option<usize>,
        entry: EntryKind,
        pending: bool,
        captured: bool,
    ) -> bool {
        if id.is_none() {
            self.reject(PromotionRejection::NotFunction);
            return false;
        }
        if !matches!(entry, EntryKind::FunctionEntry | EntryKind::OsrLoop(_)) {
            self.reject(PromotionRejection::NativeHandoffActive);
            return false;
        }
        if pending {
            self.reject(PromotionRejection::SuspendedFrame);
            return false;
        }
        if captured {
            self.reject(PromotionRejection::Unsupported);
            return false;
        }
        let Some((entries, returns, slow_exits, jettisons)) = self.baseline_counters(id) else {
            self.reject(PromotionRejection::Cold);
            return false;
        };
        let mut site = *self.sites.get(&id).unwrap_or(&SiteState::default());
        if site.promoted {
            if self.policy.max_deopts != 0 && site.ftl_deopts >= self.policy.max_deopts {
                self.owners.remove(&id);
                self.stats.demotions = self.stats.demotions.saturating_add(1);
                self.open_backoff(id, entries, BackoffKind::Transient);
                self.reject(PromotionRejection::Backoff);
                return false;
            }
            return true;
        }
        if entries < self.policy.min_entries || returns < self.policy.min_returns {
            self.reject(PromotionRejection::Cold);
            return false;
        }
        if site.backoff_until > entries {
            self.reject(PromotionRejection::Backoff);
            return false;
        }
        if let Some(index) = id {
            let eligibility = match site.eligibility {
                Some(cached) => cached,
                None => {
                    let computed = self.prescreen_ftl(index);
                    site.eligibility = Some(computed);
                    computed
                }
            };
            if eligibility == FtlEligibility::StaticUnsupported {
                site.backoff_until = usize::MAX;
                self.sites.insert(id, site);
                self.tier_map_prescreened = self.tier_map_prescreened.saturating_add(1);
                self.reject(PromotionRejection::Unsupported);
                return false;
            }
        }
        let changed = site.last_entries != 0
            && (slow_exits != site.last_slow_exits || jettisons != site.last_jettisons);
        if changed {
            site.stable = 0;
        } else if entries > site.last_entries {
            site.stable = site.stable.saturating_add(1);
        }
        site.last_entries = entries;
        site.last_returns = returns;
        site.last_slow_exits = slow_exits;
        site.last_jettisons = jettisons;
        self.sites.insert(id, site);
        if site.stable < self.policy.stable_entries {
            self.reject(PromotionRejection::Unstable);
            return false;
        }
        site.promoted = true;
        site.promotion_attempted = true;
        site.ftl_deopts = 0;
        self.sites.insert(id, site);
        self.stats.promotion_attempts = self.stats.promotion_attempts.saturating_add(1);
        true
    }

    fn note_ftl(&mut self, id: Option<usize>, result: &ChainExecution) {
        self.owners.insert(id, Owner::Ftl);
        let mut site = *self.sites.get(&id).unwrap_or(&SiteState::default());
        if site.promotion_attempted {
            site.promotion_attempted = false;
            site.backoff_failures = 0;
            self.stats.promotions = self.stats.promotions.saturating_add(1);
        }
        match result {
            ChainExecution::Direct(NativeExecution::Return { .. }) => {
                site.ftl_deopts = 0;
            }
            ChainExecution::Direct(NativeExecution::SlowExit { .. }) => {
                site.ftl_deopts = site.ftl_deopts.saturating_add(1);
            }
            _ => {}
        }
        self.sites.insert(id, site);
    }

    fn note_ftl_failure(&mut self, id: Option<usize>, entries: usize) {
        let was_trial = self
            .sites
            .get(&id)
            .is_some_and(|site| site.promotion_attempted);
        if was_trial {
            self.stats.promotion_failures = self.stats.promotion_failures.saturating_add(1);
        } else {
            self.stats.demotions = self.stats.demotions.saturating_add(1);
        }
        let refused = id.and_then(|idx| self.ftl.refusal(idx)).is_some();
        let blocked = id.is_some_and(|idx| self.ftl.is_permanently_blocked(idx));
        let reason = if refused {
            PromotionRejection::Unsupported
        } else {
            PromotionRejection::Refused
        };
        let kind = if blocked {
            BackoffKind::Permanent
        } else {
            BackoffKind::Transient
        };
        self.reject(reason);
        self.owners.remove(&id);
        self.open_backoff(id, entries, kind);
    }

    fn note_baseline(&mut self, id: Option<usize>, entry: EntryKind, result: &ChainExecution) {
        self.owners.insert(id, Owner::Baseline);
        match entry {
            EntryKind::FunctionEntry => {
                self.stats.baseline_entries = self.stats.baseline_entries.saturating_add(1);
            }
            EntryKind::OsrLoop(_) => {
                self.stats.baseline_entries = self.stats.baseline_entries.saturating_add(1);
                self.stats.baseline_osr_entries = self.stats.baseline_osr_entries.saturating_add(1);
            }
            _ => {}
        }
        if matches!(
            result,
            ChainExecution::Direct(NativeExecution::Return { .. })
        ) {
            self.stats.baseline_returns = self.stats.baseline_returns.saturating_add(1);
        }
    }

    fn owner(&self, id: Option<usize>) -> Owner {
        self.owners.get(&id).copied().unwrap_or(Owner::Baseline)
    }

    fn refresh_tier_totals(&mut self) {
        let mut compiled = 0;
        let mut refused = 0;
        for index in 0..self.script.function_count() {
            if self.baseline.compiled_block(Some(index)).is_some() {
                compiled += 1;
            } else if self.baseline.refusal(Some(index)).is_some() {
                refused += 1;
            }
        }
        self.stats.baseline_compiled = compiled;
        self.stats.baseline_refused = refused;
        let (
            ftl_compiled,
            ftl_refused,
            ftl_entries,
            ftl_osr,
            ftl_returns,
            ftl_exits,
            ftl_guards,
            ftl_budget,
        ) = {
            let stats = self.ftl.stats();
            (
                stats.compiled,
                stats.refused,
                stats.machine_entries,
                stats.osr_entries,
                stats.native_returns,
                stats.exits,
                stats.guards,
                stats.budget_exits,
            )
        };
        self.stats.ftl_compiled = ftl_compiled;
        self.stats.ftl_refused = ftl_refused;
        self.stats.ftl_entries = ftl_entries;
        self.stats.ftl_osr_entries = ftl_osr;
        self.stats.ftl_returns = ftl_returns;
        self.stats.ftl_slow_exits = ftl_exits;
        self.stats.ftl_guards = ftl_guards;
        self.stats.ftl_budget_exits = ftl_budget;
    }

    fn note_inline_action(&mut self, id: Option<usize>, action: &crate::ftl::inline_cache::Action) {
        if self.owner(id) != Owner::Ftl {
            return;
        }
        let mut site = *self.sites.get(&id).unwrap_or(&SiteState::default());
        match action {
            crate::ftl::inline_cache::Action::Completed(NativeExecution::Return { .. }) => {
                site.ftl_deopts = 0;
            }
            crate::ftl::inline_cache::Action::Completed(NativeExecution::SlowExit { .. })
            | crate::ftl::inline_cache::Action::Resume { .. } => {
                site.ftl_deopts = site.ftl_deopts.saturating_add(1);
            }
            _ => {}
        }
        self.sites.insert(id, site);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_baseline(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        frame: NativeFrame<'_>,
        budget: usize,
        limits: ChainLimits,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Option<Result<ChainExecution, ExecError>> {
        let result = self.baseline.try_execute_chained(
            block_id,
            entry,
            frame,
            budget,
            limits,
            realm,
            global_scope_mask,
        );
        if let Some(Ok(execution)) = &result {
            self.note_baseline(block_id, entry, execution);
        }
        result
    }
}

impl BaselineHook for AutoTier<'_> {
    fn try_inline(
        &mut self,
        input: crate::ftl::inline_cache::Request<'_>,
    ) -> Option<crate::ftl::inline_cache::Action> {
        let id = Some(input.index);
        if self.owner(id) != Owner::Ftl {
            return self.baseline.try_inline(input);
        }
        let deopts = self.sites.get(&id).map_or(0, |site| site.ftl_deopts);
        if self.policy.max_deopts != 0 && deopts >= self.policy.max_deopts {
            let entries = self
                .baseline_counters(id)
                .map_or(0, |(entries, ..)| entries);
            self.owners.remove(&id);
            self.stats.demotions = self.stats.demotions.saturating_add(1);
            self.open_backoff(id, entries, BackoffKind::Transient);
            self.reject(PromotionRejection::Backoff);
            return self.baseline.try_inline(input);
        }
        let action = self.ftl.try_inline(input)?;
        self.note_inline_action(id, &action);
        Some(action)
    }

    fn math_global_scope_slots(
        &self,
        block_id: Option<usize>,
    ) -> &[(u32, usize, crate::baseline::ScopeProvenance)] {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.math_global_scope_slots(block_id),
            Owner::Baseline => self.baseline.math_global_scope_slots(block_id),
        }
    }

    fn bind_script_call(
        &mut self,
        caller: Option<usize>,
        resume: usize,
        index: usize,
        pending: &mut FrameLease,
    ) {
        self.baseline
            .bind_script_call(caller, resume, index, pending);
    }

    fn observe_ineligible(&mut self, block_id: Option<usize>) {
        self.baseline.observe_ineligible(block_id);
    }

    fn host_functions(&self) -> Vec<crate::domjit::HostFunction> {
        self.baseline.host_functions()
    }

    fn numeric_kernels(&self) -> Vec<crate::domjit::NumericKernel> {
        self.baseline.numeric_kernels()
    }

    fn record_direct_stats(&mut self, stats: crate::domjit::DirectStats) {
        self.baseline.record_direct_stats(stats);
    }

    fn host_calls(&mut self) -> Option<&mut crate::baseline::HostCalls> {
        self.baseline.host_calls()
    }

    fn try_execute_chained(
        &mut self,
        block_id: Option<usize>,
        entry: EntryKind,
        frame: NativeFrame<'_>,
        budget: usize,
        limits: ChainLimits,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Option<Result<ChainExecution, ExecError>> {
        let fresh = matches!(entry, EntryKind::FunctionEntry | EntryKind::OsrLoop(_));
        // FTL never leaves a return continuation. A resume entry or a pending
        // lease belongs to Baseline, even when another activation promoted the
        // same function. Give it back to Baseline so the lease is resumed or
        // dropped there instead of being left stale in the interpreter frame.
        if !fresh {
            if self.owner(block_id) == Owner::Ftl {
                self.reject(PromotionRejection::NativeHandoffActive);
            }
            return self.run_baseline(
                block_id,
                entry,
                frame,
                budget,
                limits,
                realm,
                global_scope_mask,
            );
        }
        let pending_active = frame.pending.is_some();
        if pending_active {
            self.reject(PromotionRejection::SuspendedFrame);
            return self.run_baseline(
                block_id,
                entry,
                frame,
                budget,
                limits,
                realm,
                global_scope_mask,
            );
        }
        let captured = !frame.captured.is_empty();
        let promote = self.should_promote(block_id, entry, false, captured);
        if !promote {
            return self.run_baseline(
                block_id,
                entry,
                frame,
                budget,
                limits,
                realm,
                global_scope_mask,
            );
        }
        let entries = self
            .baseline_counters(block_id)
            .map_or(0, |(entries, ..)| entries);
        let ftl_frame = NativeFrame {
            locals: frame.locals,
            arguments: frame.arguments,
            captured: frame.captured,
            pending: frame.pending,
        };
        match self.ftl.try_execute_chained(
            block_id,
            entry,
            ftl_frame,
            budget,
            limits,
            realm,
            global_scope_mask,
        ) {
            Some(Ok(result)) => {
                self.note_ftl(block_id, &result);
                Some(Ok(result))
            }
            Some(Err(error)) => {
                self.owners.insert(block_id, Owner::Ftl);
                Some(Err(error))
            }
            None => {
                self.note_ftl_failure(block_id, entries);
                self.run_baseline(
                    block_id,
                    entry,
                    frame,
                    budget,
                    limits,
                    realm,
                    global_scope_mask,
                )
            }
        }
    }

    fn call_site_info(&self, block_id: Option<usize>, pc: usize) -> Option<CallSiteInfo> {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.call_site_info(block_id, pc),
            Owner::Baseline => self.baseline.call_site_info(block_id, pc),
        }
    }

    fn try_call_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        observed: ObservedCallCallee,
    ) -> bool {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.try_call_fast_path(block_id, pc, observed),
            Owner::Baseline => self.baseline.try_call_fast_path(block_id, pc, observed),
        }
    }

    fn tier_session(&self) -> Option<Rc<crate::tier_profile::TierSession>> {
        self.baseline.tier_session()
    }

    fn try_property_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        locals: &mut [RuntimeValue],
        arguments: &[RuntimeValue],
        constants: &[RuntimeValue],
        realm: &Rc<Realm>,
    ) -> Result<bool, interpreter::Error> {
        match self.owner(block_id) {
            Owner::Ftl => self
                .ftl
                .try_property_fast_path(block_id, pc, locals, arguments, constants, realm),
            Owner::Baseline => self
                .baseline
                .try_property_fast_path(block_id, pc, locals, arguments, constants, realm),
        }
    }

    fn try_scope_fast_path(
        &mut self,
        block_id: Option<usize>,
        pc: usize,
        scope: &mut dyn ScopeAccess,
    ) -> bool {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.try_scope_fast_path(block_id, pc, scope),
            Owner::Baseline => self.baseline.try_scope_fast_path(block_id, pc, scope),
        }
    }

    fn slow_resume_offset(&self, block_id: Option<usize>, slow_pc: usize) -> Option<usize> {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.slow_resume_offset(block_id, slow_pc),
            Owner::Baseline => self.baseline.slow_resume_offset(block_id, slow_pc),
        }
    }

    fn on_abrupt_completion(&mut self, block_id: Option<usize>, site: usize, caught: bool) {
        match self.owner(block_id) {
            Owner::Ftl => self.ftl.on_abrupt_completion(block_id, site, caught),
            Owner::Baseline => self.baseline.on_abrupt_completion(block_id, site, caught),
        }
    }

    fn needs_string_methods(&mut self, block_id: Option<usize>) -> bool {
        self.baseline.needs_string_methods(block_id)
    }

    fn set_pristine_string_methods(&mut self, methods: [Option<RuntimeValue>; 10]) {
        self.baseline.set_pristine_string_methods(methods);
    }
}

impl crate::modules::AsyncGraph {
    /// Evaluate through the ordinary module job queue with automatic tier choice.
    pub fn execute_with_auto_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), interpreter::Error>,
    ) -> (
        Result<crate::modules::Evaluation, interpreter::Error>,
        AutoStats,
    ) {
        let mut tier = AutoTier::new(&self.0);
        let outcome = tier
            .execute_value_with_output_result(budget, print)
            .and_then(|value| match value {
                RuntimeValue::Object(promise) => promise.module_evaluation(),
                _ => Err(interpreter::Error::Heap),
            });
        (outcome, tier.stats().clone())
    }
}

#[cfg(all(
    test,
    feature = "dfg-tier",
    target_os = "linux",
    target_arch = "x86_64"
))]
#[test]
fn hot_loop_can_enter_dfg_after_native_cache_refusal() {
    use crate::baseline::capacity::Limits;

    let source = "function sum(n){let s=0;let i=0;while(i<n){s=s+i;i++;}return s;} sum(3000);";
    let units: Vec<_> = source.encode_utf16().collect();
    let script = crate::compiler::compile(&units).unwrap();
    let mut tier = AutoTier::new(&script);
    tier.baseline = BaselineTier::with_limits(
        &script,
        Limits {
            entries: 0,
            ..Default::default()
        },
    );
    assert_eq!(
        tier.execute_value(100_000).unwrap().to_number(),
        4_498_500.0
    );
    assert!(tier.baseline.capacity_stats().refusals > 0);
    assert_eq!(tier.stats().dfg.graph_osr_entries, 1);
    assert_eq!(tier.stats().dfg.graph_returns, 1);
}
