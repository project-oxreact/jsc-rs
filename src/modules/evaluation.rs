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
        print: impl FnMut(&[RuntimeValue]),
    ) -> Result<Evaluation, Error> {
        let RuntimeValue::Object(promise) = self.0.execute_value_with_output(budget, print)? else {
            return Err(Error::Heap);
        };
        promise.module_evaluation()
    }
}

/// Body registers in DFS finishing order. Wait indices always point backwards.
pub(crate) struct ModuleBody {
    pub register: i32,
    pub has_await: bool,
    pub cycle_root: usize,
    pub waits: Vec<usize>,
}
