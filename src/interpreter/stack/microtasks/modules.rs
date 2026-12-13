// SPDX-License-Identifier: BSD-3-Clause
//! A module batch runs without a microtask checkpoint between ready bodies.
//! Only the fulfillment of an actual async body starts another batch.

use super::*;
use crate::modules::ModuleBody;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

struct Body {
    function: R,
    has_await: bool,
    pending: usize,
    cycle_root: usize,
    failed: bool,
    parents: Vec<usize>,
    promise: Option<R>,
}

pub(in crate::interpreter::stack) struct Modules {
    capability: R,
    namespace: R,
    bodies: Vec<Body>,
    ready: BinaryHeap<Reverse<usize>>,
    initial: bool,
    limit: usize,
}

impl Modules {
    pub(in crate::interpreter::stack) fn new(
        plan: &[ModuleBody],
        frame: &Frame<'_, R>,
        realm: &Rc<Realm>,
        namespace: R,
        budget: &mut usize,
    ) -> Result<Self, Error> {
        // Each node is launched at most once, and each edge is released
        // at most once. Account for the whole graph before running user code.
        let work = plan.iter().map(|m| 1 + m.waits.len()).sum();
        *budget = budget.checked_sub(work).ok_or(Error::BudgetExceeded(0))?;
        let mut bodies: Vec<Body> = Vec::with_capacity(plan.len());
        let mut ready = BinaryHeap::new();
        for (id, module) in plan.iter().enumerate() {
            for &dependency in &module.waits {
                bodies[dependency].parents.push(id);
            }
            if module.waits.is_empty() {
                ready.push(Reverse(id));
            }
            bodies.push(Body {
                function: frame.read(module.register)?,
                has_await: module.has_await,
                pending: module.waits.len(),
                cycle_root: module.cycle_root,
                failed: false,
                parents: Vec::new(),
                promise: None,
            });
        }
        Ok(Self {
            capability: realm.new_promise()?,
            namespace,
            bodies,
            ready,
            initial: true,
            limit: plan.len(),
        })
    }

    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        mark(&self.capability);
        mark(&self.namespace);
        for body in &self.bodies {
            mark(&body.function);
            if let Some(promise) = &body.promise {
                mark(promise);
            }
        }
    }

    fn complete(&mut self, realm: &Rc<Realm>, id: usize, result: Outcome) -> Result<(), Error> {
        self.bodies[id].promise = None;
        if let Err(reason) = result {
            // A synchronous failure during DFS aborts traversal. Branches
            // already started still get their own jobs and continuations.
            if self.initial {
                self.ready.clear();
                self.limit = id;
            }
            // Reject waiting ancestors iteratively. A later dependency
            // must not wake another member of a failed cycle, even when
            // that member has no direct wait edge to the rejection.
            let mut failed = vec![id];
            while let Some(node) = failed.pop() {
                let body = &mut self.bodies[node];
                if !body.failed {
                    body.failed = true;
                    failed.append(&mut body.parents);
                }
            }
            // The capability is private to the host. No script reactions
            // are attached to it, and only the first rejection takes effect.
            realm.settle(&self.capability, true, reason)?;
        } else if id + 1 == self.bodies.len() {
            realm.settle(&self.capability, false, self.namespace.clone())?;
        } else {
            for parent in std::mem::take(&mut self.bodies[id].parents) {
                let root = self.bodies[parent].cycle_root;
                if root >= self.limit || self.bodies[root].failed {
                    continue;
                }
                let body = &mut self.bodies[parent];
                body.pending -= 1;
                if body.pending == 0 {
                    self.ready.push(Reverse(parent));
                }
            }
        }
        Ok(())
    }
}

impl Tasks {
    pub(in crate::interpreter::stack) fn import(
        &mut self,
        realm: &Rc<Realm>,
        args: Vec<R>,
        rejected: bool,
    ) -> Result<R, Error> {
        let promise = realm.new_promise()?;
        let reason = if rejected {
            args.into_iter().next().ok_or(Error::Heap)?
        } else {
            realm.exception("TypeError", R::text("No module loader for this script"))?
        };
        realm.settle(&promise, true, reason)?;
        Ok(promise)
    }

    pub(in crate::interpreter::stack) fn start_modules(&mut self, graph: Modules) -> R {
        let result = graph.capability.clone();
        self.modules = Some(Box::new(graph));
        self.after.push(After::Job);
        self.run_modules();
        result
    }

    fn run_modules(&mut self) {
        let graph = self.modules.as_mut().unwrap();
        if let Some(Reverse(id)) = graph.ready.pop() {
            let function = graph.bodies[id].function.clone();
            self.call(function, UNDEFINED, Vec::new(), After::Module(id));
        } else {
            graph.initial = false;
            self.finish(Ok(UNDEFINED));
        }
    }

    // The first return from an async activation hands us its outer promise,
    // even if the body threw before awaiting or skipped every await.
    pub(super) fn module_return(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        result: Outcome,
    ) -> Result<(), Error> {
        let body = &mut self.modules.as_mut().unwrap().bodies[id];
        if body.has_await
            && let Ok(promise) = result
        {
            body.promise = Some(promise.clone());
            self.attach(realm, promise, Reaction::Module(id))?;
            self.run_modules();
            return Ok(());
        }
        self.module_complete(realm, id, result)
    }

    pub(super) fn module_complete(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        result: Outcome,
    ) -> Result<(), Error> {
        self.modules.as_mut().unwrap().complete(realm, id, result)?;
        self.run_modules();
        Ok(())
    }
}
