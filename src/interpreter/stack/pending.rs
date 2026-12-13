// SPDX-License-Identifier: BSD-3-Clause
//! A movable VM checkpoint. Only static code ownership differs from a
//! one-shot evaluation. Eval and import blocks already own their sources.

use super::*;
use crate::modules::{Evaluation, Turn, TurnError};
use std::sync::Arc;

pub(crate) struct Session<B: 'static> {
    main: Rc<Block<B>>,
    machine: Option<Machine<'static, B>>,
    realm: Rc<Realm>,
    source: Arc<[u16]>,
    url: String,
    jobs: usize,
    finished: bool,
}

impl<B: ScriptHost + 'static> Session<B> {
    pub(crate) fn new(
        main: Block<B>,
        functions: Vec<Block<B>>,
        source: Arc<[u16]>,
        url: String,
        budget: usize,
        jobs: usize,
    ) -> Result<Self, Error> {
        let realm = Rc::new(Realm::default());
        realm.enable_shell(main.shell_eval.is_some(), false);
        let main = Rc::new(main);
        let machine = Machine::new(
            Code::Owned(main.clone()),
            functions
                .into_iter()
                .map(|block| Code::Owned(Rc::new(block)))
                .collect(),
            budget,
            error_trace::Sources::new(
                source.to_vec(),
                url.clone(),
                main.shell_eval.is_some(),
                realm.clone(),
            ),
        )?;
        Ok(Self {
            main,
            realm,
            source,
            url,
            machine: Some(machine),
            jobs,
            finished: false,
        })
    }

    pub(crate) fn resume(
        &mut self,
        limit: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Turn, TurnError> {
        let allowance = self.jobs.min(limit);
        let mut left = allowance;
        let (machine, idle) = drive(
            self.machine.take().ok_or(Error::Heap)?,
            &self.main,
            self.realm.clone(),
            (&self.source, &self.url, None),
            print,
            host,
            Some(&mut left),
            #[cfg(feature = "baseline-jit")]
            None,
        )?;
        let jobs = allowance - left;
        self.jobs -= jobs;
        if !idle && self.jobs == 0 {
            return Err(TurnError::JobLimit);
        }
        let promise = match machine.stack.completion.as_ref() {
            Some(Ok(p)) => p,
            _ => {
                return Err(machine
                    .stack
                    .completion
                    .and_then(Result::err)
                    .unwrap_or(Error::Heap)
                    .into());
            }
        };
        let evaluation = promise.object()?.module_evaluation()?;
        let remaining_instructions = machine.stack.budget;
        if idle && !matches!(evaluation, Evaluation::Pending) {
            self.finished = true;
            self.realm.agent.guard().finish()?;
        } else {
            self.machine = Some(machine);
        }
        Ok(Turn {
            evaluation,
            runnable: !idle,
            jobs,
            remaining_jobs: self.jobs,
            remaining_instructions,
        })
    }
}

impl<B> Drop for Session<B> {
    fn drop(&mut self) {
        if !self.finished {
            drop(self.realm.agent.guard());
        }
    }
}
