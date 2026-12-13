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

/// A checkpoint between complete jobs. A settled graph may still have
/// runnable work, including reactions queued by the entry module.
#[derive(Debug)]
pub struct Turn {
    pub evaluation: Evaluation,
    pub runnable: bool,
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
    /// Runnable work remains after the lifetime job allowance ran out.
    JobLimit,
    Engine(Error),
}

impl From<Error> for TurnError {
    fn from(value: Error) -> Self {
        Self::Engine(value)
    }
}

/// A single-threaded evaluation. Dropping or cancelling it releases the
/// stack and its pending work without executing further JavaScript.
pub struct PendingEvaluation(std::cell::RefCell<Option<crate::compiler::ModuleSession>>);

impl PendingEvaluation {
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
        if turn.runnable || matches!(turn.evaluation, Evaluation::Pending) {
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

    /// Like [Self::execute_with_output_result], using the opt-in Baseline JIT tier
    /// for eligible static module functions and returning accumulated tiering stats.
    #[cfg(feature = "baseline-jit")]
    pub fn execute_with_baseline_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> Result<(), Error>,
    ) -> (Result<Evaluation, Error>, crate::baseline::BaselineStats) {
        let mut tier = crate::baseline::BaselineTier::new(&self.0);
        let outcome = match tier.execute_value_with_output_result(budget, print) {
            Ok(RuntimeValue::Object(promise)) => promise.module_evaluation(),
            Ok(_) => Err(Error::Heap),
            Err(error) => Err(error),
        };
        (outcome, tier.stats().clone())
    }
}

/// Body registers in DFS finishing order.
pub(crate) struct ModuleBody {
    pub register: i32,
    pub linkage: std::sync::Arc<crate::parser::Module>,
    pub cycle_root: usize,
    pub name: String,
    pub namespace: i32,
    pub cells: Vec<(String, i32)>,
    pub dependencies: Vec<String>,
}

// The compiler can reuse an existing cell, but never reevaluates user code.
// Slots on this boundary are rooted runtime values local to one execution.
pub(crate) struct Instance {
    pub linkage: std::sync::Arc<crate::parser::Module>,
    pub body: usize,
    pub namespace: RuntimeValue,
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
