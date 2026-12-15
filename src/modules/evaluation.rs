// SPDX-License-Identifier: BSD-3-Clause
//! The embedding boundary for a single, self-contained module evaluation.

use crate::{
    compiler::Script,
    interpreter::{Error, RuntimeValue},
};

/// The graph promise's state at a checkpoint. The one-shot execute methods
/// drain runnable jobs and release pending frames. Use [PendingEvaluation]
/// to keep the same execution across turns.
#[derive(Debug)]
pub enum Evaluation {
    Pending,
    /// The entry namespace, without assimilating an export named `then`.
    Fulfilled(RuntimeValue),
    /// The original JavaScript exception or rejection reason.
    Rejected(RuntimeValue),
}

/// A compiled graph with a promise-based evaluation checkpoint.
pub struct AsyncGraph(pub(crate) Script);

/// Why an unsettled entry has no runnable work. This is diagnostic only:
/// neither a module cycle nor an idle queue implicitly rejects a promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// A direct top-level import wait leads back to an unfinished module
    /// through awaited imports and/or blocked static dependencies.
    DependencyCycle,
    /// The host still owns at least one settlement capability.
    Host,
    /// No visible wake source. Arbitrary thenables and indirect waits
    /// through user promises are opaque to the module scheduler.
    Quiescent,
}

/// VM tracker operations occur immediately. Unhandled is delivered only
/// at exhaustion of the microtask queue, never on an arbitrary quota cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionKind {
    Tracker(crate::jobs::RejectionOperation),
    Unhandled,
}

/// A snapshot of a rejection notification from this VM. Values retain
/// their original heap identities. The private entry capability is observed
/// through [Evaluation] and does not produce unhandled notifications.
#[derive(Debug)]
pub struct RejectionEvent {
    pub kind: RejectionKind,
    pub promise: RuntimeValue,
    pub reason: RuntimeValue,
}

/// A checkpoint between complete jobs. A settled graph may still have
/// runnable work, including reactions queued by the entry module.
#[derive(Debug)]
pub struct Turn {
    pub evaluation: Evaluation,
    pub runnable: bool,
    pub waiting: Option<Waiting>,
    pub rejections: Vec<RejectionEvent>,
    /// Unsettled capabilities keep the session open even if the entry has
    /// completed. For example a dynamic import may still be awaiting one.
    pub pending_host: usize,
    pub jobs: usize,
    pub remaining_jobs: usize,
    pub remaining_instructions: usize,
}

#[derive(Debug)]
pub enum TurnError {
    /// A callback attempted to enter the active handle.
    Busy,
    /// Execution finished, failed or was cancelled.
    Closed,
    /// Runnable or already queued work would exceed the lifetime allowance.
    JobLimit,
    /// An invalid, duplicate or late registration, unknown settlement,
    /// oversized input or missing own data property.
    InvalidInput,
    Engine(Error),
}

impl From<Error> for TurnError {
    fn from(value: Error) -> Self {
        Self::Engine(value)
    }
}

/// Input to a host promise. Object references never cross VM boundaries.
/// GlobalData snapshots an own data property of the entry global without
/// running getters. The actual Promise resolution procedure runs as a job.
#[derive(Clone, Copy, Debug)]
pub enum HostValue<'a> {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Text(&'a str),
    GlobalData(&'a str),
}

/// A single-threaded evaluation. Dropping or cancelling it releases the
/// stack and its pending work without executing further JavaScript.
pub struct PendingEvaluation(std::cell::RefCell<Option<crate::compiler::ModuleSession>>);

impl PendingEvaluation {
    fn access<T>(
        &self,
        f: impl FnOnce(&mut crate::compiler::ModuleSession) -> Result<T, TurnError>,
    ) -> Result<T, TurnError> {
        let mut slot = self.0.try_borrow_mut().map_err(|_| TurnError::Busy)?;
        f(slot.as_mut().ok_or(TurnError::Closed)?)
    }

    /// Before the first turn, install a fresh promise on globalThis.
    /// A session accepts at most 256 names of 1..=256 UTF-8 bytes each.
    /// Existing properties cannot be replaced.
    pub fn install_promise(&self, name: &str) -> Result<(), TurnError> {
        self.access(|session| session.install_promise(name))
    }

    /// After starting, enqueue exactly one settlement for a registered promise. No JS
    /// executes until resume. Input text is limited to 64 KiB per promise.
    pub fn resolve(&self, name: &str, value: HostValue<'_>) -> Result<(), TurnError> {
        self.access(|session| session.submit(name, value, false))
    }

    /// As in [Self::resolve], without thenable assimilation.
    pub fn reject(&self, name: &str, reason: HostValue<'_>) -> Result<(), TurnError> {
        self.access(|session| session.submit(name, reason, true))
    }

    /// Trace suspended frames, then collect the realm. Scheduled cleanups
    /// are dispatched on resume, never from inside the collection.
    pub fn collect_garbage(&self) -> Result<usize, TurnError> {
        self.access(|session| session.collect())
    }

    /// Execute the initial module batch once and run at most limit queued
    /// jobs. A zero limit can start the graph without draining reactions.
    pub fn resume(&self, limit: usize) -> Result<Turn, TurnError> {
        self.resume_with_output_result(limit, |_| Ok(()))
    }

    pub fn resume_with_output(
        &self,
        limit: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<Turn, TurnError> {
        self.resume_with_output_result(limit, |args| {
            print(args);
            Ok(())
        })
    }

    /// The output callback is borrowed for this turn only. A failed turn
    /// consumes the execution so side effects cannot be replayed.
    pub fn resume_with_output_result(
        &self,
        limit: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> Result<Turn, TurnError> {
        let mut slot = self.0.try_borrow_mut().map_err(|_| TurnError::Busy)?;
        let mut session = slot.take().ok_or(TurnError::Closed)?;
        let turn = session.resume(limit, print)?;
        if turn.runnable || turn.pending_host != 0 || matches!(turn.evaluation, Evaluation::Pending)
        {
            *slot = Some(session);
        }
        Ok(turn)
    }

    /// Returns false if this execution is already closed.
    pub fn cancel(&self) -> Result<bool, TurnError> {
        let mut slot = self.0.try_borrow_mut().map_err(|_| TurnError::Busy)?;
        Ok(slot.take().is_some())
    }
}

impl AsyncGraph {
    /// Transfer the compiled graph into an owned VM without running it.
    /// Both limits apply to the entire execution, across all resumes.
    /// The job allowance bounds queued work as well as jobs dispatched.
    /// Nested shell drains are unavailable on a bounded handle.
    pub fn into_evaluation(
        self,
        instructions: usize,
        jobs: usize,
    ) -> Result<PendingEvaluation, Error> {
        let session = crate::compiler::ModuleSession::new(self.0, instructions, jobs)?;
        Ok(PendingEvaluation(std::cell::RefCell::new(Some(session))))
    }

    /// Evaluate in a fresh realm. Engine limits and unsupported operations
    /// are errors, distinct from JavaScript promise rejections.
    pub fn execute(&self, budget: usize) -> Result<Evaluation, Error> {
        self.execute_with_output(budget, |_| {})
    }

    /// As in [Self::execute], with the shell's print callback.
    pub fn execute_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> Result<Evaluation, Error> {
        self.execute_with_output_result(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Return the bytecode for the linked graph before evaluation.
    pub fn bytecode(&self) -> &crate::emitter::Bytecode {
        self.0.bytecode()
    }

    /// Number of functions in the linked entry script.
    pub fn function_count(&self) -> usize {
        self.0.function_count()
    }

    /// As in [Self::execute_with_output], with a fallible print callback.
    pub fn execute_with_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> Result<Evaluation, Error> {
        let RuntimeValue::Object(promise) =
            self.0.execute_value_with_output_result(budget, print)?
        else {
            return Err(Error::Heap);
        };
        promise.module_evaluation()
    }

    /// Evaluate the module graph without JavaScript tier promotion.
    pub fn execute_interpreted_with_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> Result<Evaluation, Error> {
        let RuntimeValue::Object(promise) = self
            .0
            .execute_interpreted_with_output_result(budget, print)?
        else {
            return Err(Error::Heap);
        };
        promise.module_evaluation()
    }

    /// Like [Self::execute_with_output_result], using the Baseline JIT tier
    /// for eligible static module functions and returning accumulated tiering stats.
    #[cfg(feature = "baseline-jit")]
    pub fn execute_with_baseline_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> (Result<Evaluation, Error>, crate::baseline::BaselineStats) {
        let (outcome, report) =
            self.execute_with_baseline_output_result_and_requests(budget, print, &[]);
        (outcome, report.stats)
    }

    /// Like [Self::execute_with_baseline_output_result], with explicit
    /// per-function Baseline requests and a bounded report from the session.
    #[cfg(feature = "baseline-jit")]
    pub fn execute_with_baseline_output_result_and_requests(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
        requests: &[Option<usize>],
    ) -> (Result<Evaluation, Error>, crate::tier_report::TierReport) {
        self.execute_with_baseline_profile(budget, print, requests, false)
    }

    /// Execute with explicit Baseline requests and optionally record per-function counters.
    #[cfg(feature = "baseline-jit")]
    pub fn execute_with_baseline_profile(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
        requests: &[Option<usize>],
        profile: bool,
    ) -> (Result<Evaluation, Error>, crate::tier_report::TierReport) {
        let mut tier = crate::baseline::BaselineTier::new(&self.0);
        if profile {
            tier.enable_profiling();
        }
        for &request in requests {
            // Refusals remain available on the session report. Embedders
            // own their diagnostics and never write to the shell's stderr.
            let _ = tier.compile_requested(request);
        }
        let outcome = match tier.execute_value_with_output_result(budget, print) {
            Ok(RuntimeValue::Object(promise)) => promise.module_evaluation(),
            Ok(_) => Err(Error::Heap),
            Err(error) => Err(error),
        };
        let report = crate::tier_report::TierReport::from_tier(&self.0, &tier);
        (outcome, report)
    }
}

/// Body registers in DFS finishing order.
pub(crate) struct ModuleBody {
    pub register: i32,
    pub linkage: std::sync::Arc<crate::parser::Module>,
    pub cycle_root: usize,
    pub name: String,
    pub namespace: i32,
    pub deferred: Option<i32>,
    pub cells: Vec<(String, i32)>,
    pub dependencies: Vec<String>,
    pub requested: Option<Vec<String>>,
}

// The compiler can reuse an existing cell, but never reevaluates user code.
// Slots on this boundary are rooted runtime values local to one execution.
pub(crate) struct Instance {
    pub linkage: std::sync::Arc<crate::parser::Module>,
    pub body: usize,
    pub namespace: RuntimeValue,
    pub deferred: Option<RuntimeValue>,
    pub cells: std::collections::HashMap<String, RuntimeValue>,
}

#[derive(Default)]
pub(crate) struct Registry {
    pub instances: std::collections::HashMap<String, Instance>,
    // Parsing fails for the source itself, independently of the importing
    // graph. Other link failures are specific to a request.
    pub syntax_errors: std::collections::HashMap<String, RuntimeValue>,
    pub failures: std::collections::HashMap<String, RuntimeValue>,
}

pub(crate) struct LoadedCode<B> {
    pub source: std::rc::Rc<[u16]>,
    pub main: crate::interpreter::Block<B>,
    pub functions: Vec<crate::interpreter::Block<B>>,
}

pub(crate) enum LoadError {
    Link(super::Error),
    Cached(RuntimeValue),
    Budget,
}

impl From<super::Error> for LoadError {
    fn from(error: super::Error) -> Self {
        Self::Link(error)
    }
}

pub(crate) type Loader<B> =
    std::rc::Rc<dyn Fn(&str, &Registry, usize, &mut usize) -> Result<LoadedCode<B>, LoadError>>;

pub(crate) enum ModulePlan<B> {
    // A script has a loader but no entry namespace or evaluation promise.
    Script(Loader<B>),
    Graph {
        bodies: Vec<ModuleBody>,
        synchronous: bool,
        loader: Option<Loader<B>>,
    },
}

// Weak identity index. The instance table roots each live namespace and
// the VM removes successful bodies from the lookup fast path.
#[derive(Default)]
pub(crate) struct DeferredMap(pub std::collections::HashMap<crate::objects::Value, usize>);
impl DeferredMap {
    pub(crate) fn pending(&self, base: &RuntimeValue, key: Option<&RuntimeValue>) -> Option<usize> {
        let RuntimeValue::Object(object) = base else {
            return None;
        };
        let id = *self.0.get(&object.identity())?;
        if let Some(key) = key
            && (matches!(key, RuntimeValue::Symbol(_))
                || (key.string_len() == Some(4)
                    && key.try_display(4).ok().as_deref() == Some("then")))
        {
            return None;
        }
        Some(id)
    }
}
