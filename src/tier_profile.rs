// SPDX-License-Identifier: BSD-3-Clause
//! Optional per-function tiering profile and per-realm control session.
//!
//! A session belongs to one opt-in Baseline run. It is never global: the
//! shell realm and the active Baseline tier share one `Rc<TierSession>` for
//! that run only. Recording is disabled until `enable_profiling` is called.

use crate::baseline::SlowExitReason;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

/// One native exit site and the number of times it returned to the interpreter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitSiteProfile {
    pub pc: usize,
    pub reason: SlowExitReason,
    pub count: u64,
}

/// Which native-to-VM handoff boundary returned control to the interpreter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffKind {
    Call,
    Property,
    Scope,
}

/// One native handoff site and the number of times it transitioned to the VM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffSiteProfile {
    pub pc: usize,
    pub kind: HandoffKind,
    pub count: u64,
}

/// Which Baseline guard missed at a bytecode site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardMissKind {
    Property,
    Array,
    Typed,
    Call,
    Scope,
}

/// One guard-miss site and how many times it missed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardMissSiteProfile {
    pub pc: usize,
    pub kind: GuardMissKind,
    pub count: u64,
}

/// Optional counters for one function in one Baseline session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FunctionProfile {
    /// Bytecode instructions interpreted in this function while profiling.
    pub interpreted_bytecodes: u64,
    /// Function-entry events observed by the dispatch hook.
    pub entry_visits: u64,
    /// Loop-hint events observed by the dispatch hook.
    pub loop_hint_visits: u64,
    /// Native entries at function offset zero.
    pub native_entries: u64,
    /// Native returns to the interpreter.
    pub native_returns: u64,
    /// Native entries through an OSR loop transfer.
    pub native_osr_entries: u64,
    /// Native runs that stopped at the instruction budget.
    pub budget_exits: u64,
    /// Native runs that handed work back to the interpreter, by site.
    pub exits: Vec<ExitSiteProfile>,
    /// Exit events at other sites after the per-function record limit.
    pub omitted_exit_events: u64,
    /// Native call/property/scope helper handoffs, by site.
    pub handoffs: Vec<HandoffSiteProfile>,
    /// Handoff events at other sites after the per-function record limit.
    pub omitted_handoff_events: u64,
    /// Per-site guard misses (property IC, array index, typed array, call IC, scope).
    pub guard_misses: Vec<GuardMissSiteProfile>,
    /// Guard-miss events at other sites after the per-function record limit.
    pub omitted_guard_miss_events: u64,
    /// Transitions that fell back to interpreter execution (unhandled handoffs or slow exits).
    pub fallbacks: u64,
    /// Successful Baseline compilations for this function.
    pub compilations: u64,
    /// Generated machine-code bytes for compilations of this function.
    pub code_bytes: usize,
    /// Wall-clock nanoseconds spent compiling this function.
    pub compile_nanos: u64,
    /// Wall-clock nanoseconds spent in OSR entry dispatch and frame marshaling.
    pub osr_entry_nanos: u64,
    /// Wall-clock nanoseconds spent executing compiled machine code (excluding OSR entry setup).
    pub native_exec_nanos: u64,
    /// Wall-clock nanoseconds spent inside VM helper transitions (property/call/scope handlers).
    pub helper_nanos: u64,
}

const MAX_EXIT_SITES: usize = 64;

impl FunctionProfile {
    fn exit_count(&mut self, pc: usize, reason: SlowExitReason) {
        if let Some(site) = self
            .exits
            .iter_mut()
            .find(|site| site.pc == pc && site.reason == reason)
        {
            site.count += 1;
        } else if self.exits.len() == MAX_EXIT_SITES {
            self.omitted_exit_events += 1;
        } else {
            self.exits.push(ExitSiteProfile {
                pc,
                reason,
                count: 1,
            });
        }
    }

    fn handoff_count(&mut self, pc: usize, kind: HandoffKind) {
        if let Some(site) = self
            .handoffs
            .iter_mut()
            .find(|site| site.pc == pc && site.kind == kind)
        {
            site.count += 1;
        } else if self.handoffs.len() == MAX_EXIT_SITES {
            self.omitted_handoff_events += 1;
        } else {
            self.handoffs
                .push(HandoffSiteProfile { pc, kind, count: 1 });
        }
    }

    fn guard_miss_count(&mut self, pc: usize, kind: GuardMissKind) {
        if let Some(site) = self
            .guard_misses
            .iter_mut()
            .find(|site| site.pc == pc && site.kind == kind)
        {
            site.count += 1;
        } else if self.guard_misses.len() == MAX_EXIT_SITES {
            self.omitted_guard_miss_events += 1;
        } else {
            self.guard_misses
                .push(GuardMissSiteProfile { pc, kind, count: 1 });
        }
    }
}

/// A cloned, report-safe view of the optional profiler.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierProfileSnapshot {
    pub enabled: bool,
    pub functions: BTreeMap<Option<usize>, FunctionProfile>,
}

/// Per-session optional profiler. Every recorder is a no-op until enabled.
#[derive(Debug, Default)]
pub struct TierProfile {
    enabled: Cell<bool>,
    functions: RefCell<BTreeMap<Option<usize>, FunctionProfile>>,
}

impl TierProfile {
    pub fn enable(&self) {
        self.enabled.set(true);
    }

    pub fn enabled(&self) -> bool {
        self.enabled.get()
    }

    fn with<R>(
        &self,
        index: Option<usize>,
        f: impl FnOnce(&mut FunctionProfile) -> R,
    ) -> Option<R> {
        if !self.enabled.get() {
            return None;
        }
        let mut functions = self.functions.borrow_mut();
        Some(f(functions.entry(index).or_default()))
    }

    pub(crate) fn record_interpreted(&self, index: Option<usize>) {
        self.with(index, |profile| profile.interpreted_bytecodes += 1);
    }

    pub(crate) fn record_entry_visit(&self, index: Option<usize>) {
        self.with(index, |profile| profile.entry_visits += 1);
    }

    pub(crate) fn record_loop_hint_visit(&self, index: Option<usize>) {
        self.with(index, |profile| profile.loop_hint_visits += 1);
    }

    pub(crate) fn record_entry(&self, index: Option<usize>, osr: bool) {
        self.with(index, |profile| {
            if osr {
                profile.native_osr_entries += 1;
            } else {
                profile.native_entries += 1;
            }
        });
    }

    pub(crate) fn record_return(&self, index: Option<usize>) {
        self.with(index, |profile| profile.native_returns += 1);
    }

    pub(crate) fn record_budget_exit(&self, index: Option<usize>) {
        self.with(index, |profile| profile.budget_exits += 1);
    }

    pub(crate) fn record_exit(&self, index: Option<usize>, pc: usize, reason: SlowExitReason) {
        self.with(index, |profile| profile.exit_count(pc, reason));
    }

    pub(crate) fn record_handoff(&self, index: Option<usize>, pc: usize, kind: HandoffKind) {
        self.with(index, |profile| profile.handoff_count(pc, kind));
    }

    pub(crate) fn record_guard_miss(&self, index: Option<usize>, pc: usize, kind: GuardMissKind) {
        self.with(index, |profile| profile.guard_miss_count(pc, kind));
    }

    pub(crate) fn record_fallback(&self, index: Option<usize>) {
        self.with(index, |profile| profile.fallbacks += 1);
    }

    pub(crate) fn record_osr_entry_nanos(&self, index: Option<usize>, nanos: u64) {
        self.with(index, |profile| {
            profile.osr_entry_nanos = profile.osr_entry_nanos.saturating_add(nanos);
        });
    }

    pub(crate) fn record_native_exec_nanos(&self, index: Option<usize>, nanos: u64) {
        self.with(index, |profile| {
            profile.native_exec_nanos = profile.native_exec_nanos.saturating_add(nanos);
        });
    }

    pub(crate) fn record_helper_nanos(&self, index: Option<usize>, nanos: u64) {
        self.with(index, |profile| {
            profile.helper_nanos = profile.helper_nanos.saturating_add(nanos);
        });
    }

    pub(crate) fn record_compile(&self, index: Option<usize>, nanos: u64, code_bytes: usize) {
        self.with(index, |profile| {
            profile.compilations += 1;
            profile.code_bytes = profile.code_bytes.saturating_add(code_bytes);
            profile.compile_nanos = profile.compile_nanos.saturating_add(nanos);
        });
    }

    #[must_use]
    pub fn snapshot(&self) -> TierProfileSnapshot {
        TierProfileSnapshot {
            enabled: self.enabled.get(),
            functions: self.functions.borrow().clone(),
        }
    }
}

/// Why a shell request could not be attached to the active session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    NotInScript,
    OutOfRange,
    UnsupportedTier,
    NotAFunction,
    CrossRealm,
}

impl RequestError {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotInScript => "function is not part of the active Baseline script",
            Self::OutOfRange => "function index is out of range for the active Baseline script",
            Self::UnsupportedTier => "no Baseline session is active for this realm",
            Self::NotAFunction => "tiering request expects a script function",
            Self::CrossRealm => "function belongs to another realm",
        }
    }
}

const MAX_DIAGNOSTICS: usize = 16;

/// One run's shared control and profiling state.
#[derive(Debug, Default)]
pub struct TierSession {
    profile: std::rc::Rc<TierProfile>,
    requests: RefCell<BTreeSet<Option<usize>>>,
    diagnostics: RefCell<Vec<String>>,
    script_functions: Cell<usize>,
}

impl TierSession {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enable_profiling(&self) {
        self.profile.enable();
    }

    pub fn set_script_functions(&self, count: usize) {
        self.script_functions.set(count);
    }

    /// Attach a request for a function in the active script.
    pub fn request(&self, index: Option<usize>) -> Result<(), RequestError> {
        let count = self.script_functions.get();
        if index.is_some_and(|index| index >= count) {
            return Err(RequestError::OutOfRange);
        }
        self.requests.borrow_mut().insert(index);
        Ok(())
    }

    #[must_use]
    pub fn is_requested(&self, index: Option<usize>) -> bool {
        self.requests.borrow().contains(&index)
    }

    #[must_use]
    pub fn requests(&self) -> Vec<Option<usize>> {
        self.requests.borrow().iter().copied().collect()
    }

    pub fn record_diagnostic(&self, message: impl Into<String>) {
        let mut diagnostics = self.diagnostics.borrow_mut();
        if diagnostics.len() < MAX_DIAGNOSTICS {
            diagnostics.push(message.into());
        }
    }

    #[must_use]
    pub fn diagnostics(&self) -> Vec<String> {
        self.diagnostics.borrow().clone()
    }

    #[must_use]
    pub fn profile(&self) -> std::rc::Rc<TierProfile> {
        std::rc::Rc::clone(&self.profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_is_off_until_enabled() {
        let session = TierSession::new();
        session.set_script_functions(2);
        session.profile().record_interpreted(Some(0));
        assert_eq!(session.profile().snapshot().functions.len(), 0);
        session.enable_profiling();
        session.profile().record_interpreted(Some(0));
        session.profile().record_entry(Some(0), false);
        session.profile().record_entry(Some(0), true);
        session.profile().record_return(Some(0));
        session
            .profile()
            .record_exit(Some(0), 12, SlowExitReason::LhsNotInt32);
        session
            .profile()
            .record_handoff(Some(0), 16, HandoffKind::Property);
        session
            .profile()
            .record_guard_miss(Some(0), 16, GuardMissKind::Property);
        session.profile().record_fallback(Some(0));
        session.profile().record_osr_entry_nanos(Some(0), 11);
        session.profile().record_native_exec_nanos(Some(0), 23);
        session.profile().record_helper_nanos(Some(0), 5);
        session.profile().record_budget_exit(Some(0));
        session.profile().record_compile(Some(0), 7, 128);
        let snapshot = session.profile().snapshot();
        let profile = &snapshot.functions[&Some(0)];
        assert_eq!(profile.interpreted_bytecodes, 1);
        assert_eq!(profile.native_entries, 1);
        assert_eq!(profile.native_osr_entries, 1);
        assert_eq!(profile.native_returns, 1);
        assert_eq!(profile.budget_exits, 1);
        assert_eq!(profile.compilations, 1);
        assert_eq!(profile.code_bytes, 128);
        assert_eq!(profile.compile_nanos, 7);
        assert_eq!(profile.osr_entry_nanos, 11);
        assert_eq!(profile.native_exec_nanos, 23);
        assert_eq!(profile.helper_nanos, 5);
        assert_eq!(profile.fallbacks, 1);
        assert_eq!(profile.exits.len(), 1);
        assert_eq!(profile.exits[0].count, 1);
        assert_eq!(profile.handoffs.len(), 1);
        assert_eq!(profile.handoffs[0].kind, HandoffKind::Property);
        assert_eq!(profile.handoffs[0].count, 1);
        assert_eq!(profile.guard_misses.len(), 1);
        assert_eq!(profile.guard_misses[0].kind, GuardMissKind::Property);
        assert_eq!(profile.guard_misses[0].count, 1);
    }

    #[test]
    fn requests_are_bounded_to_the_script() {
        let session = TierSession::new();
        session.set_script_functions(2);
        assert!(session.request(Some(0)).is_ok());
        assert!(session.request(Some(1)).is_ok());
        assert_eq!(session.request(Some(2)), Err(RequestError::OutOfRange));
        assert!(session.is_requested(Some(1)));
        assert_eq!(session.requests(), vec![Some(0), Some(1)]);
    }

    #[test]
    fn saturated_exit_table_still_counts_known_sites() {
        let mut profile = FunctionProfile::default();
        for pc in 0..MAX_EXIT_SITES + 3 {
            profile.exit_count(pc, SlowExitReason::LhsNotInt32);
        }
        profile.exit_count(0, SlowExitReason::LhsNotInt32);
        assert_eq!(profile.exits.len(), MAX_EXIT_SITES);
        assert_eq!(profile.exits[0].count, 2);
        assert_eq!(profile.omitted_exit_events, 3);
    }

    #[test]
    fn diagnostics_are_bounded() {
        let session = TierSession::new();
        for index in 0..(MAX_DIAGNOSTICS + 4) {
            session.record_diagnostic(format!("d{index}"));
        }
        assert_eq!(session.diagnostics().len(), MAX_DIAGNOSTICS);
    }
}
