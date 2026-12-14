// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in Baseline tier reports over a compiled [`Script`].
//!
//! This module only reads the public Baseline session and its stats. It does
//! not lower bytecode, enter native code, or change interpreter behavior.

use crate::baseline::{
    BaselineStats, BaselineTier, JettisonReason, PropertyAccessKind, PropertySiteFeedback,
    PropertySiteState, SlowExitReason,
};
use crate::compiler::Script;
use crate::tier_profile::{FunctionProfile, GuardMissKind, HandoffKind};
use std::fmt::Write;

/// Maximum number of per-site property/array feedback rows rendered per function.
const MAX_REPORT_SITES: usize = 32;

/// Maximum number of function rows in one rendered report.
pub const MAX_REPORT_FUNCTIONS: usize = 64;
/// Maximum function name length rendered in one row.
const MAX_NAME_UNITS: usize = 48;

/// Process-local identity of one function in one compiled script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FunctionId {
    script: u64,
    index: Option<usize>,
}

impl FunctionId {
    #[must_use]
    pub const fn new(script: &Script, index: Option<usize>) -> Self {
        Self {
            script: script.tier_id(),
            index,
        }
    }

    #[must_use]
    pub const fn script(self) -> u64 {
        self.script
    }

    #[must_use]
    pub const fn index(self) -> Option<usize> {
        self.index
    }

    /// `entry` or `fnN`, stable for the script's lifetime.
    #[must_use]
    pub fn label(self) -> String {
        match self.index {
            None => "entry".into(),
            Some(index) => format!("fn{index}"),
        }
    }

    /// A script-qualified label for reports that can span compilations.
    #[must_use]
    pub fn qualified(self) -> String {
        format!("{}:{}", self.script, self.label())
    }
}

/// The observed execution tier of one function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TierStatus {
    /// No native block was compiled or refused for this function.
    Interpreter,
    /// A Baseline block is available to the active session.
    Baseline,
    /// Baseline compilation was attempted and refused; the interpreter runs it.
    Refused,
}

impl TierStatus {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Interpreter => "interpreter",
            Self::Baseline => "baseline",
            Self::Refused => "refused",
        }
    }
}

/// A JIT tier named by the shell or CLI. Only Baseline is available here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JitTier {
    Baseline,
    Dfg,
    Ftl,
    Bbq,
    Omg,
}

impl JitTier {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Dfg => "dfg",
            Self::Ftl => "ftl",
            Self::Bbq => "bbq",
            Self::Omg => "omg",
        }
    }

    /// Whether this machine can lower and run the tier.
    #[must_use]
    pub const fn available(self) -> bool {
        matches!(self, Self::Baseline)
    }

    /// Why an unavailable tier is explicit rather than silently accepted.
    #[must_use]
    pub const fn unsupported_reason(self) -> Option<&'static str> {
        match self {
            Self::Baseline => None,
            Self::Dfg => Some("DFG lowering is not built"),
            Self::Ftl => Some("FTL lowering is not built"),
            Self::Bbq => Some("BBQ lowering is not built"),
            Self::Omg => Some("OMG lowering is not built"),
        }
    }
}

/// Untimed per-site property / dense-index sample for one bytecode PC of a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertySiteReport {
    pub pc: usize,
    pub feedback: PropertySiteFeedback,
}

/// What one function did in the opt-in Baseline session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionTierReport {
    pub id: FunctionId,
    pub name: Option<String>,
    pub status: TierStatus,
    /// Successful compilations of this block, including recompilations.
    pub compiles: usize,
    /// Generated machine-code bytes for the currently resident block, if any.
    pub code_bytes: usize,
    /// Refusal diagnostic when `status` is [`TierStatus::Refused`].
    pub refusal: Option<String>,
    /// Times the tier discarded this compiled block.
    pub jettisons: usize,
    /// Most recent jettison reason for this block.
    pub last_jettison: Option<JettisonReason>,
    /// Untimed per-site property and dense-index feedback samples for this function.
    pub property_sites: Vec<PropertySiteReport>,
    pub profile: Option<FunctionProfile>,
}

/// A bounded snapshot of one opt-in Baseline session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierReport {
    pub script: u64,
    pub functions: Vec<FunctionTierReport>,
    /// Functions omitted from `functions` by [`MAX_REPORT_FUNCTIONS`].
    pub omitted_functions: usize,
    pub stats: BaselineStats,
    /// Whether the optional per-function profiler was enabled.
    pub profiling: bool,
    /// Bounded shell control diagnostics for this session.
    pub diagnostics: Vec<String>,
}

impl TierReport {
    /// Read a report from a completed or in-progress Baseline session.
    #[must_use]
    pub fn from_tier(script: &Script, tier: &BaselineTier<'_>) -> Self {
        let total = script.function_count() + 1;
        let visible = total.min(MAX_REPORT_FUNCTIONS);
        let snapshot = tier.session().profile().snapshot();
        let mut functions = Vec::with_capacity(visible);
        for position in 0..visible {
            let index = match position {
                0 => None,
                n => Some(n - 1),
            };
            let compiled_block = tier.compiled_block(index);
            let compiled = compiled_block.is_some();
            let code_bytes = compiled_block.map_or(0, |block| block.code_bytes().len());
            let refusal = tier.refusal(index).map(ToString::to_string);
            let status = if compiled {
                TierStatus::Baseline
            } else if refusal.is_some() {
                TierStatus::Refused
            } else {
                TierStatus::Interpreter
            };
            let counters = tier.block_stats(index);
            let mut property_sites: Vec<PropertySiteReport> = tier
                .all_property_site_feedback()
                .iter()
                .filter(|&(&(block, _), _)| block == index)
                .map(|(&(_, pc), feedback)| PropertySiteReport {
                    pc,
                    feedback: feedback.clone(),
                })
                .collect();
            property_sites.sort_by_key(|site| site.pc);
            property_sites.truncate(MAX_REPORT_SITES);
            functions.push(FunctionTierReport {
                id: FunctionId::new(script, index),
                name: script
                    .tier_function_name(index)
                    .map(truncate_name)
                    .map(str::to_owned),
                status,
                compiles: counters.map_or(0, |c| c.compilations),
                code_bytes,
                refusal,
                jettisons: counters.map_or(0, |c| c.jettisons),
                last_jettison: counters.and_then(|c| c.last_jettison),
                property_sites,
                profile: snapshot.functions.get(&index).cloned(),
            });
        }
        Self {
            script: script.tier_id(),
            functions,
            omitted_functions: total - visible,
            stats: tier.stats().clone(),
            profiling: snapshot.enabled,
            diagnostics: tier.session().diagnostics(),
        }
    }

    /// One bounded line with the machine-wide counters.
    #[must_use]
    pub fn summary(&self) -> String {
        let stats = &self.stats;
        format!(
            "script={} compiled={} refused={} entries={} osr={} returns={} call_handoffs={} property_handoffs={} scope_handoffs={} slow_exits={} budget_exits={} ic_hits={} ic_misses={} ic_invalidations={} scope_hits={} scope_misses={} scope_invalidations={}",
            self.script,
            stats.compiled_blocks,
            stats.refused_blocks,
            stats.native_entries,
            stats.native_osr_entries,
            stats.native_returns,
            stats.native_call_handoffs,
            stats.native_property_handoffs,
            stats.native_scope_handoffs,
            stats.slow_exits,
            stats.budget_exits,
            stats.property_cache_hits,
            stats.property_cache_misses,
            stats.property_cache_invalidations,
            stats.scope_cache_hits,
            stats.scope_cache_misses,
            stats.scope_cache_invalidations,
        )
    }

    /// A bounded, deterministic multi-line report for CLI diagnostics.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "tier-report {}", self.summary());
        for function in &self.functions {
            let name = function
                .name
                .as_deref()
                .map_or("", |name| truncate_name(name));
            let _ = write!(
                out,
                "tier {} name={} status={} compiles={} jettisons={}",
                function.id.label(),
                name,
                function.status.name(),
                function.compiles,
                function.jettisons,
            );
            if let Some(reason) = function.last_jettison {
                let _ = write!(out, " last_jettison={}", jettison_name(reason));
            }
            if let Some(refusal) = &function.refusal {
                let _ = write!(out, " refusal={refusal}");
            }
            out.push('\n');
            if self.profiling
                && let Some(profile) = &function.profile
            {
                let _ = writeln!(
                    out,
                    "tier-profile {} interpreted={} entries={} returns={} osr={} budget_exits={} exits={} compiles={} compile_nanos={} code_bytes={} handoffs={} guard_misses={} fallbacks={} osr_entry_nanos={} native_exec_nanos={} helper_nanos={}",
                    function.id.label(),
                    profile.interpreted_bytecodes,
                    profile.native_entries,
                    profile.native_returns,
                    profile.native_osr_entries,
                    profile.budget_exits,
                    render_exits(profile),
                    profile.compilations,
                    profile.compile_nanos,
                    profile.code_bytes,
                    render_handoffs(profile),
                    render_guard_misses(profile),
                    profile.fallbacks,
                    profile.osr_entry_nanos,
                    profile.native_exec_nanos,
                    profile.helper_nanos,
                );
            }
            for site in function.property_sites.iter().take(8) {
                let fb = &site.feedback;
                let _ = writeln!(
                    out,
                    "tier-site {} pc={} kind={} state={} handoffs={} hits={} fast_hits={} misses={} inv={} arr_hits={} arr_misses={} arr_inv={}",
                    function.id.label(),
                    site.pc,
                    property_kind_name(fb.kind),
                    property_state_name(fb.state),
                    fb.handoffs,
                    fb.hits,
                    fb.fast_hits,
                    fb.misses,
                    fb.invalidations,
                    fb.array_hits,
                    fb.array_misses,
                    fb.array_invalidations,
                );
            }
        }
        for diagnostic in &self.diagnostics {
            let _ = writeln!(out, "tier-diagnostic {diagnostic}");
        }
        if self.omitted_functions != 0 {
            let _ = writeln!(
                out,
                "tier-report {} more function(s) omitted",
                self.omitted_functions
            );
        }
        let _ = writeln!(
            out,
            "tier-support baseline=available dfg=unsupported ftl=unsupported bbq=unsupported omg=unsupported"
        );
        out
    }
}

fn truncate_name(name: &str) -> &str {
    let mut end = name.len().min(MAX_NAME_UNITS);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

fn jettison_name(reason: JettisonReason) -> &'static str {
    match reason {
        JettisonReason::Explicit => "explicit",
        JettisonReason::ExcessiveSlowExits => "excessive-slow-exits",
        JettisonReason::ExcessiveCallInvalidations => "excessive-call-invalidations",
        JettisonReason::ExcessivePropertyInvalidations => "excessive-property-invalidations",
        JettisonReason::ExcessiveArrayInvalidations => "excessive-array-invalidations",
        JettisonReason::ExcessiveScopeInvalidations => "excessive-scope-invalidations",
    }
}

fn render_exits(profile: &FunctionProfile) -> String {
    let mut out = String::new();
    for (index, site) in profile.exits.iter().take(4).enumerate() {
        if index != 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{}@{}({})",
            slow_exit_name(site.reason),
            site.pc,
            site.count
        );
    }
    if profile.exits.len() > 4 {
        let _ = write!(out, ",+{}", profile.exits.len() - 4);
    }
    if profile.omitted_exit_events > 0 {
        let _ = write!(out, ",omitted-events={}", profile.omitted_exit_events);
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

fn render_handoffs(profile: &FunctionProfile) -> String {
    let mut out = String::new();
    for (index, site) in profile.handoffs.iter().take(4).enumerate() {
        if index != 0 {
            out.push(',');
        }
        let kind = match site.kind {
            HandoffKind::Call => "call",
            HandoffKind::Property => "property",
            HandoffKind::Scope => "scope",
        };
        let _ = write!(out, "{kind}@{}({})", site.pc, site.count);
    }
    if profile.handoffs.len() > 4 {
        let _ = write!(out, ",+{}", profile.handoffs.len() - 4);
    }
    if profile.omitted_handoff_events > 0 {
        let _ = write!(out, ",omitted-events={}", profile.omitted_handoff_events);
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

fn render_guard_misses(profile: &FunctionProfile) -> String {
    let mut out = String::new();
    for (index, site) in profile.guard_misses.iter().take(4).enumerate() {
        if index != 0 {
            out.push(',');
        }
        let kind = match site.kind {
            GuardMissKind::Property => "property",
            GuardMissKind::Array => "array",
            GuardMissKind::Typed => "typed",
            GuardMissKind::Call => "call",
            GuardMissKind::Scope => "scope",
        };
        let _ = write!(out, "{kind}@{}({})", site.pc, site.count);
    }
    if profile.guard_misses.len() > 4 {
        let _ = write!(out, ",+{}", profile.guard_misses.len() - 4);
    }
    if profile.omitted_guard_miss_events > 0 {
        let _ = write!(out, ",omitted-events={}", profile.omitted_guard_miss_events);
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

fn property_kind_name(kind: Option<PropertyAccessKind>) -> &'static str {
    match kind {
        Some(PropertyAccessKind::GetById) => "get-by-id",
        Some(PropertyAccessKind::PutById) => "put-by-id",
        Some(PropertyAccessKind::GetByVal) => "get-by-val",
        Some(PropertyAccessKind::PutByVal) => "put-by-val",
        Some(PropertyAccessKind::PutByValDirect) => "put-by-val-direct",
        Some(PropertyAccessKind::InByVal) => "in-by-val",
        Some(PropertyAccessKind::ToPropertyKey) => "to-property-key",
        Some(PropertyAccessKind::StringMaterialization) => "string-mat",
        None => "unknown",
    }
}

fn property_state_name(state: PropertySiteState) -> &'static str {
    match state {
        PropertySiteState::Unlinked => "unlinked",
        PropertySiteState::Monomorphic => "monomorphic",
        PropertySiteState::Polymorphic => "polymorphic",
        PropertySiteState::Megamorphic => "megamorphic",
        PropertySiteState::Invalidated => "invalidated",
    }
}

fn slow_exit_name(reason: SlowExitReason) -> &'static str {
    match reason {
        SlowExitReason::LhsNotInt32 => "lhs-not-int32",
        SlowExitReason::RhsNotInt32 => "rhs-not-int32",
        SlowExitReason::Int32Overflow => "int32-overflow",
        SlowExitReason::NonInt32OrBooleanCondition => "non-int32-condition",
        SlowExitReason::DirectSlowCall => "direct-slow-call",
        SlowExitReason::NonScalarPredicate => "non-scalar-predicate",
        SlowExitReason::Throw => "throw",
        SlowExitReason::VmHelper => "vm-helper",
        SlowExitReason::ThrowStaticError => "throw-static-error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::compile;

    fn script(source: &str) -> Script {
        let source: Vec<u16> = source.encode_utf16().collect();
        compile(&source).unwrap()
    }

    #[test]
    fn function_ids_are_stable_and_script_qualified() {
        let first = script("function step(a, b) { return a + b; }");
        let second = script("function step(a, b) { return a + b; }");
        let id = FunctionId::new(&first, Some(0));
        assert_eq!(id, FunctionId::new(&first, Some(0)));
        assert_eq!(id.label(), "fn0");
        assert_eq!(id.qualified(), format!("{}:fn0", first.tier_id()));
        assert_ne!(id.script(), FunctionId::new(&second, Some(0)).script());
        assert_eq!(FunctionId::new(&first, None).label(), "entry");
    }

    #[test]
    fn unavailable_tiers_are_explicit() {
        assert!(JitTier::Baseline.available());
        assert_eq!(JitTier::Baseline.unsupported_reason(), None);
        for tier in [JitTier::Dfg, JitTier::Ftl, JitTier::Bbq, JitTier::Omg] {
            assert!(!tier.available());
            assert!(tier.unsupported_reason().is_some());
        }
    }
}
