// SPDX-License-Identifier: BSD-3-Clause
//! The embedding boundary for a single, self-contained module evaluation.

use crate::{
    compiler::Script,
    interpreter::{Error, RuntimeValue},
};

/// The graph promise's state after all runnable microtasks have completed.
/// A pending run has no external event source and cannot be resumed. A new
/// execution of the compiled graph creates a fresh realm and bindings.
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

impl AsyncGraph {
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
