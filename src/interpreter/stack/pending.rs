// SPDX-License-Identifier: BSD-3-Clause
//! A movable VM checkpoint. Only static code ownership differs from a
//! one-shot evaluation. Eval and import blocks already own their sources.

use super::*;
use crate::modules::{Evaluation, HostValue, Turn, TurnError, Waiting};
use std::sync::Arc;

pub(crate) struct Session<B: 'static> {
    main: Rc<Block<B>>,
    machine: Option<Machine<'static, B>>,
    realm: Rc<Realm>,
    source: Arc<[u16]>,
    url: String,
    jobs: usize,
    started: bool,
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
        let mut machine = Machine::new(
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
        machine.stack.tasks.job_limit = Some(jobs);
        machine.stack.tasks.tracker = Some(Box::default());
        Ok(Self {
            main,
            realm,
            source,
            url,
            machine: Some(machine),
            jobs,
            started: false,
            finished: false,
        })
    }

    pub(crate) fn install_promise(&mut self, name: &str) -> Result<(), TurnError> {
        let tasks = &mut self.machine.as_mut().ok_or(TurnError::Closed)?.stack.tasks;
        if self.started || !(1..=256).contains(&name.len()) || tasks.gates.len() >= 256 {
            return Err(TurnError::InvalidInput);
        }
        let global = self.realm.global_this()?;
        if global.object()?.has(name.into())? {
            return Err(TurnError::InvalidInput);
        }
        let promise = self.realm.new_promise()?;
        global
            .object()?
            .put(name.into(), promise.clone(), true, true)?;
        tasks.gates.insert(name.to_owned(), promise);
        Ok(())
    }

    pub(crate) fn submit(
        &mut self,
        name: &str,
        value: HostValue<'_>,
        reject: bool,
    ) -> Result<(), TurnError> {
        let tasks = &mut self.machine.as_mut().ok_or(TurnError::Closed)?.stack.tasks;
        if !self.started || name.len() > 256 || !tasks.gates.contains_key(name) {
            return Err(TurnError::InvalidInput);
        }
        self.realm.enter_global(0);
        let value = match value {
            HostValue::Undefined => Word::UNDEFINED.into(),
            HostValue::Null => Word::NULL.into(),
            HostValue::Bool(b) => Word::from_bool(b).into(),
            HostValue::Number(n) => Word::from_number_purified(n).into(),
            HostValue::Text(text) if text.len() <= 65536 => RuntimeValue::text(text),
            HostValue::GlobalData(key) if key.len() <= 256 => self
                .realm
                .global_this()?
                .object()?
                .own_data(&key.into())
                .map_err(|error| match error {
                    Error::Property => TurnError::InvalidInput,
                    other => TurnError::Engine(other),
                })?,
            _ => return Err(TurnError::InvalidInput),
        };
        let target = tasks.gates.remove(name).ok_or(TurnError::InvalidInput)?;
        tasks.publish_input(target, if reject { Err(value) } else { Ok(value) });
        Ok(())
    }

    pub(crate) fn collect(&mut self) -> Result<usize, TurnError> {
        let machine = self.machine.as_mut().ok_or(TurnError::Closed)?;
        machine.stack.reclaim_with(
            &self.realm,
            &mut machine.available,
            None,
            ClosureTrace::new(&self.realm),
        )?;
        Ok(Runtime::new(&self.realm).collect_garbage(crate::heap::CollectionScope::Full)?)
    }

    pub(crate) fn resume(
        &mut self,
        limit: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Turn, TurnError> {
        self.started = true;
        let allowance = self.jobs.min(limit);
        let mut left = allowance;
        let (mut machine, idle) = drive(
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
        let rejections = machine.stack.tasks.take_events();
        let jobs = allowance - left;
        self.jobs -= jobs;
        if machine.stack.tasks.over_limit() || (!idle && self.jobs == 0) {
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
        let pending_host = machine.stack.tasks.gates.len();
        let waiting = if idle && matches!(evaluation, Evaluation::Pending) {
            let graph = machine.stack.tasks.modules.as_ref().ok_or(Error::Heap)?;
            let cycle = graph.entry_wait_cycle(&self.realm, |frame| {
                let activation = machine.stack.frames.get(frame)?.as_ref()?;
                Some(activation.async_promise.as_ref()?.object().ok()?.identity())
            })?;
            Some(if cycle {
                Waiting::DependencyCycle
            } else if pending_host != 0 {
                Waiting::Host
            } else {
                Waiting::Quiescent
            })
        } else {
            None
        };
        if idle && pending_host == 0 && !matches!(evaluation, Evaluation::Pending) {
            self.finished = true;
            // A script that ends by throwing ends its agents with it; only a
            // run that went well waits for them, as the script path does.
            if matches!(evaluation, Evaluation::Rejected(_)) {
                drop(self.realm.agent.guard());
            } else {
                self.realm.agent.guard().finish()?;
            }
        } else {
            self.machine = Some(machine);
        }
        Ok(Turn {
            evaluation,
            runnable: !idle,
            pending_host,
            waiting,
            rejections,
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
