// SPDX-License-Identifier: BSD-3-Clause
//! A module batch runs without a checkpoint between ready bodies.
//! Imported graphs extend the same registry, frame graph and job queue.

use super::*;
use crate::modules::{Instance, ModuleBody, Registry};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

enum State {
    Fresh,
    Pending,
    Done,
    Failed(R),
}

struct Body {
    deferred: Option<crate::objects::Value>,
    function: Option<R>,
    has_await: bool,
    dependencies: Vec<usize>,
    requested: Vec<usize>,
    pending: usize,
    cycle_root: usize,
    state: State,
    parents: Vec<usize>,
    promise: Option<R>,
    // Distinct import promises, each resolving with its requested namespace.
    observers: Vec<(R, R)>,
}

struct Entry {
    capability: R,
    namespace: R,
    body: usize,
}

#[derive(Default)]
pub(in crate::interpreter::stack) struct Modules {
    entry: Option<Entry>,
    pub(in crate::interpreter::stack) deferred: crate::modules::DeferredMap,
    pub(in crate::interpreter::stack) registry: Registry,
    bodies: Vec<Body>,
    ready: BinaryHeap<Reverse<usize>>,
    // Explicit DFS cursor. A synchronous failure aborts this path only.
    walk: Vec<(usize, usize)>,
}

impl Modules {
    pub(in crate::interpreter::stack) fn new(
        realm: &Rc<Realm>,
        namespace: R,
        count: usize,
    ) -> Result<Self, Error> {
        Ok(Self {
            entry: Some(Entry {
                capability: realm.new_promise()?,
                namespace,
                body: count.checked_sub(1).ok_or(Error::Heap)?,
            }),
            ..Self::default()
        })
    }

    /// Whether no module of the graph waits on a promise, so that no queued
    /// job can resume or finish one.
    pub(in crate::interpreter::stack) fn is_synchronous(&self) -> bool {
        !self.bodies.iter().any(|body| body.has_await)
    }

    pub(in crate::interpreter::stack) fn install(
        &mut self,
        plan: &[ModuleBody],
        frame: &Frame<'_, R>,
        budget: &mut usize,
    ) -> Result<(), Error> {
        let work = plan
            .iter()
            .map(|m| 1 + m.dependencies.len() + m.cells.len())
            .sum();
        *budget = budget.checked_sub(work).ok_or(Error::BudgetExceeded(0))?;
        let base = self.bodies.len();
        for module in plan {
            let body = self.bodies.len();
            let namespace = frame.read(module.namespace)?;
            let deferred = module.deferred.map(|r| frame.read(r)).transpose()?;
            let handle = if let Some(ns) = &deferred {
                let handle = ns.object()?.identity();
                self.deferred.0.insert(handle, body);
                Some(handle)
            } else {
                None
            };
            let cells = module
                .cells
                .iter()
                .map(|(name, reg)| Ok((name.clone(), frame.read(*reg)?)))
                .collect::<Result<_, Error>>()?;
            self.registry.instances.insert(
                module.name.clone(),
                Instance {
                    linkage: module.linkage.clone(),
                    body,
                    namespace,
                    deferred,
                    cells,
                },
            );
            self.bodies.push(Body {
                deferred: handle,
                function: Some(frame.read(module.register)?),
                has_await: module.linkage.top_level_await,
                dependencies: Vec::new(),
                requested: Vec::new(),
                pending: 0,
                cycle_root: base + module.cycle_root,
                state: State::Fresh,
                parents: Vec::new(),
                promise: None,
                observers: Vec::new(),
            });
        }
        for (index, module) in plan.iter().enumerate() {
            let id = base + index;
            let requested = module.requested.as_ref().unwrap_or(&module.dependencies);
            self.bodies[id].requested = requested
                .iter()
                .map(|dep| self.registry.instances[dep].body)
                .collect();
            for dep in &module.dependencies {
                let target = self.registry.instances[dep].body;
                if !self.bodies[id].dependencies.contains(&target) {
                    self.bodies[id].dependencies.push(target);
                }
            }
        }
        Ok(())
    }

    pub(super) fn trace(&self, mark: &mut impl FnMut(&R)) {
        if let Some(entry) = &self.entry {
            mark(&entry.capability);
            mark(&entry.namespace);
        }
        for reason in self
            .registry
            .failures
            .values()
            .chain(self.registry.syntax_errors.values())
        {
            mark(reason);
        }
        for instance in self.registry.instances.values() {
            mark(&instance.namespace);
            if let Some(ns) = &instance.deferred {
                mark(ns);
            }
            for cell in instance.cells.values() {
                mark(cell);
            }
        }
        for body in &self.bodies {
            if let Some(function) = &body.function {
                mark(function);
            }
            if let Some(promise) = &body.promise {
                mark(promise);
            }
            if let State::Failed(reason) = &body.state {
                mark(reason);
            }
            for (promise, ns) in &body.observers {
                mark(promise);
                mark(ns);
            }
        }
    }

    // Reconstruct the wait graph only at quiescence. A static DFS back
    // edge is not a dependency wait. Conversely an import observer may
    // have several awaiters, only some of which are module bodies.
    pub(in crate::interpreter::stack) fn entry_wait_cycle(
        &self,
        realm: &Realm,
        mut outer: impl FnMut(usize) -> Option<Value>,
    ) -> Result<bool, Error> {
        let entry = self.entry.as_ref().ok_or(Error::Heap)?.body;
        let mut waiters = vec![Vec::new(); self.bodies.len()];
        let mut outstanding = vec![0usize; self.bodies.len()];
        let mut owners = std::collections::HashMap::new();
        for (id, body) in self.bodies.iter().enumerate() {
            if matches!(body.state, State::Pending) {
                if let Some(promise) = &body.promise {
                    owners.insert(promise.object()?.identity(), id);
                }
                for &parent in &body.parents {
                    if matches!(self.bodies[parent].state, State::Pending) {
                        waiters[id].push(parent);
                        outstanding[parent] += 1;
                    }
                }
            }
        }
        for (id, body) in self.bodies.iter().enumerate() {
            for (promise, _) in &body.observers {
                realm.direct_awaiters(promise, |frame| {
                    if let Some(parent) = outer(frame).and_then(|key| owners.get(&key).copied()) {
                        waiters[id].push(parent);
                        outstanding[parent] += 1;
                    }
                })?;
            }
        }
        // Peel sinks iteratively. What remains is a cycle and the bodies
        // that transitively depend on it, excluding unrelated imports.
        let mut ready: Vec<_> = (0..outstanding.len())
            .filter(|&i| outstanding[i] == 0)
            .collect();
        while let Some(id) = ready.pop() {
            for &parent in &waiters[id] {
                outstanding[parent] -= 1;
                if outstanding[parent] == 0 {
                    ready.push(parent);
                }
            }
        }
        Ok(outstanding[entry] != 0)
    }

    fn observe(&mut self, id: usize, target: R, namespace: R, queue: &mut VecDeque<Job>) {
        let on_walk = self.walk.iter().any(|&(node, _)| node == id);
        let root = match &self.bodies[id].state {
            State::Fresh => id,
            State::Failed(_) => id,
            State::Pending | State::Done => {
                let cycle_root = self.bodies[id].cycle_root;
                if matches!(
                    self.bodies[cycle_root].state,
                    State::Pending | State::Failed(_)
                ) {
                    cycle_root
                } else {
                    id
                }
            }
        };
        let body = &mut self.bodies[root];
        let result = match &body.state {
            State::Done => Ok(namespace),
            State::Failed(reason) => Err(reason.clone()),
            State::Fresh | State::Pending => {
                body.observers.push((target, namespace));
                if matches!(body.state, State::Fresh) && !on_walk {
                    self.walk.push((root, 0));
                }
                return;
            }
        };
        queue.push_back(Job::Publish(target, result));
    }

    fn publish(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        error: Option<&R>,
        queue: &mut VecDeque<Job>,
    ) -> Result<(), Error> {
        for (target, namespace) in std::mem::take(&mut self.bodies[id].observers) {
            queue.push_back(Job::Publish(
                target,
                error.map_or(Ok(namespace), |e| Err(e.clone())),
            ));
        }
        if let Some(entry) = &self.entry
            && id == entry.body
        {
            // The entry capability is private. Unlike import(), this does
            // not assimilate a namespace export named then.
            realm.settle(
                &entry.capability,
                error.is_some(),
                error.unwrap_or(&entry.namespace).clone(),
            )?;
        }
        Ok(())
    }

    fn complete(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        result: Outcome,
        queue: &mut VecDeque<Job>,
    ) -> Result<(), Error> {
        self.bodies[id].promise = None;
        if let Err(reason) = result {
            let mut failed = vec![id];
            failed.extend(self.walk.drain(..).map(|(node, _)| node));
            while let Some(node) = failed.pop() {
                let body = &mut self.bodies[node];
                if !matches!(body.state, State::Failed(_)) {
                    body.state = State::Failed(reason.clone());
                    failed.append(&mut body.parents);
                    self.publish(realm, node, Some(&reason), queue)?;
                }
            }
        } else {
            if let Some(handle) = self.bodies[id].deferred {
                self.deferred.0.remove(&handle);
            }
            self.bodies[id].state = State::Done;
            self.publish(realm, id, None, queue)?;
            for parent in std::mem::take(&mut self.bodies[id].parents) {
                let root = self.bodies[parent].cycle_root;
                if matches!(self.bodies[root].state, State::Failed(_))
                    || matches!(self.bodies[parent].state, State::Failed(_))
                {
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

    // Initial synchronous evaluation follows depth-first request order.
    // Promise completions release ancestors in original evaluation order.
    fn next_body(
        &mut self,
        realm: &Rc<Realm>,
        queue: &mut VecDeque<Job>,
    ) -> Result<Option<usize>, Error> {
        while let Some(&(id, next)) = self.walk.last() {
            if let Some(&dep) = self.bodies[id].dependencies.get(next) {
                if self.walk.iter().any(|&(node, _)| node == dep) {
                    self.walk.last_mut().unwrap().1 += 1;
                    continue;
                }
                let target = if matches!(self.bodies[dep].state, State::Fresh)
                    || self.bodies[dep].cycle_root == self.bodies[id].cycle_root
                {
                    dep
                } else {
                    let root = self.bodies[dep].cycle_root;
                    if matches!(self.bodies[root].state, State::Pending | State::Failed(_)) {
                        root
                    } else {
                        dep
                    }
                };
                match &self.bodies[target].state {
                    State::Fresh => {
                        self.walk.push((target, 0));
                        continue;
                    }
                    State::Pending => {
                        self.bodies[target].parents.push(id);
                        self.bodies[id].pending += 1;
                    }
                    State::Failed(reason) => {
                        self.complete(realm, id, Err(reason.clone()), queue)?;
                        return Ok(None);
                    }
                    State::Done => {}
                }
                self.walk.last_mut().unwrap().1 += 1;
                continue;
            }
            self.walk.pop();
            self.bodies[id].state = State::Pending;
            if self.bodies[id].pending == 0 {
                return Ok(Some(id));
            }
        }
        Ok(self.ready.pop().map(|Reverse(id)| id))
    }
}

impl Tasks {
    pub(in crate::interpreter::stack) fn import(
        &mut self,
        realm: &Rc<Realm>,
        args: Vec<R>,
        rejected: bool,
        deferred: bool,
        budget: &mut usize,
    ) -> Result<R, Error> {
        let promise = realm.new_promise()?;
        let reason = if rejected {
            args.into_iter().next().ok_or(Error::Heap)?
        } else if let [specifier, referrer, options @ ..] = args.as_slice() {
            let len = specifier.string_len().ok_or(Error::Heap)?;
            *budget = budget.checked_sub(len).ok_or(Error::BudgetExceeded(0))?;
            let referrer = referrer.try_display(4096)?;
            if len <= 4096
                && let Ok(text) = String::from_utf16(&specifier.try_string_units(4096)?)
                && let Ok(key) = crate::modules::resolve(Some(&referrer), &text)
            {
                use crate::modules::ModuleType;
                let kind = match options {
                    [] => ModuleType::JavaScript,
                    [value] if value.as_scalar().is_some_and(Word::is_undefined) => {
                        ModuleType::JavaScript
                    }
                    [value] => match value.try_display(4)?.as_str() {
                        "json" => ModuleType::Json,
                        "text" => ModuleType::Text,
                        _ => return Err(Error::Heap),
                    },
                    _ => return Err(Error::Heap),
                };
                let mut key = kind.key(&key);
                if deferred {
                    key.insert(0, 'd');
                }
                self.imports.push_back(Job::Import(key, promise.clone()));
                return Ok(promise);
            }
            realm.exception("TypeError", R::text("Invalid module specifier"))?
        } else {
            realm.exception("TypeError", R::text("No module loader for this script"))?
        };
        self.resolve_slot(realm, promise.clone(), true, reason)?;
        Ok(promise)
    }

    pub(in crate::interpreter::stack) fn start_modules(
        &mut self,
        realm: &Rc<Realm>,
        graph: Modules,
    ) -> Result<R, Error> {
        let mut graph = Box::new(graph);
        let entry = graph.entry.as_ref().ok_or(Error::Heap)?;
        let result = entry.capability.clone();
        graph.walk.push((entry.body, 0));
        self.modules = Some(graph);
        self.after.push(After::Job);
        self.run_modules(realm)?;
        Ok(result)
    }

    pub(in crate::interpreter::stack) fn request_module(
        &mut self,
        realm: &Rc<Realm>,
        key: String,
        promise: R,
    ) -> Result<(), Error> {
        let graph = self.modules.as_mut().ok_or(Error::Heap)?;
        // A settled phase may have published before the first synchronous
        // observation failed. Subsequent imports see the same failure.
        if let Some(regular) = key.strip_prefix('d')
            && let Some(instance) = graph.registry.instances.get(regular)
            && let State::Failed(reason) = &graph.bodies[instance.body].state
        {
            let reason = reason.clone();
            return self.settle(realm, promise, true, reason);
        }
        if let Some(instance) = graph.registry.instances.get(&key) {
            graph.observe(
                instance.body,
                promise,
                instance.namespace.clone(),
                &mut self.queue,
            );
            self.run_modules(realm)
        } else if let Some(reason) = graph
            .registry
            .failures
            .get(&key)
            .or_else(|| graph.registry.syntax_errors.get(&key))
            .cloned()
        {
            self.settle(realm, promise, true, reason)
        } else {
            self.loading = Some((key, promise));
            Ok(())
        }
    }

    fn run_modules(&mut self, realm: &Rc<Realm>) -> Result<(), Error> {
        let graph = self.modules.as_mut().ok_or(Error::Heap)?;
        while let Some(id) = graph.next_body(realm, &mut self.queue)? {
            if let Some(function) = graph.bodies[id].function.clone() {
                self.call(function, UNDEFINED, Vec::new(), After::Module(id));
                return Ok(());
            }
            // A deferred request joins its async prerequisites without
            // invoking the synchronous root or entering script.
            graph.complete(realm, id, Ok(UNDEFINED), &mut self.queue)?;
        }
        self.finish(Ok(UNDEFINED));
        Ok(())
    }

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
            return self.run_modules(realm);
        }
        self.module_complete(realm, id, result)
    }

    pub(super) fn module_complete(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        result: Outcome,
    ) -> Result<(), Error> {
        self.modules
            .as_mut()
            .unwrap()
            .complete(realm, id, result, &mut self.queue)?;
        self.run_modules(realm)
    }
}

impl Modules {
    // Find one runnable synchronous predecessor. Dispatch it on the current
    // stack, then retry the original observation. No job checkpoint occurs.
    pub(in crate::interpreter::stack) fn inline_body(
        &mut self,
        root: usize,
        realm: &Rc<Realm>,
        budget: &mut usize,
    ) -> Result<(Vec<usize>, R), Error> {
        // Readiness includes deferred and cyclic back edges. The scheduler
        // intentionally skips cyclic back edges while walking, so checking
        // requested edges here catches any suspended ancestor before entering.
        let mut stack = vec![root];
        let mut seen = std::collections::HashSet::new();
        while let Some(node) = stack.pop() {
            *budget = budget
                .checked_sub(1 + self.walk.len())
                .ok_or(Error::BudgetExceeded(0))?;
            if !seen.insert(node) {
                continue;
            }
            let body = &self.bodies[node];
            if matches!(body.state, State::Done | State::Failed(_)) {
                continue;
            }
            if body.has_await
                || matches!(body.state, State::Pending)
                || self.walk.iter().any(|&(n, _)| n == node)
            {
                return Err(Error::Thrown {
                    offset: 0,
                    value: realm.exception(
                        "TypeError",
                        R::text("Unable to synchronously evaluate deferred module"),
                    )?,
                });
            }
            stack.extend(body.requested.iter().rev());
        }
        let mut id = root;
        let mut chain = vec![id];
        let mut on_stack = std::collections::HashSet::from([id]);
        'walk: loop {
            let body = &self.bodies[id];
            *budget = budget
                .checked_sub(1 + body.dependencies.len())
                .ok_or(Error::BudgetExceeded(0))?;
            if let State::Failed(reason) = &body.state {
                let reason = reason.clone();
                for &node in &chain {
                    if !matches!(self.bodies[node].state, State::Failed(_)) {
                        self.bodies[node].state = State::Failed(reason.clone());
                    }
                }
                return Err(Error::Thrown {
                    offset: 0,
                    value: reason,
                });
            }
            if !matches!(body.state, State::Fresh) || body.has_await {
                return Err(Error::Heap);
            }
            for &dep in &body.dependencies {
                if !matches!(self.bodies[dep].state, State::Done) && on_stack.insert(dep) {
                    chain.push(dep);
                    id = dep;
                    continue 'walk;
                }
            }
            return Ok((chain, body.function.clone().ok_or(Error::Heap)?));
        }
    }
    pub(in crate::interpreter::stack) fn begin_inline(&mut self, id: usize) {
        self.bodies[id].state = State::Pending;
    }
    pub(in crate::interpreter::stack) fn finish_inline(
        &mut self,
        chain: &[usize],
        error: Option<R>,
    ) {
        if let Some(error) = error {
            for &id in chain {
                if !matches!(self.bodies[id].state, State::Failed(_)) {
                    self.bodies[id].state = State::Failed(error.clone());
                }
            }
        } else if let Some(&id) = chain.last() {
            let body = &mut self.bodies[id];
            body.state = State::Done;
            if let Some(handle) = body.deferred {
                self.deferred.0.remove(&handle);
            }
        }
    }
}

impl Modules {
    // A second observation record for the deferred phase. Its namespace
    // aliases the normal instance's live cells. The synchronous body
    // remains fresh until some caller requests ordinary evaluation.
    pub(in crate::interpreter::stack) fn install_phase(
        &mut self,
        key: &str,
        budget: &mut usize,
    ) -> Result<(), Error> {
        let instance = self.registry.instances.get(key).ok_or(Error::Heap)?;
        let namespace = instance.deferred.clone().ok_or(Error::Heap)?;
        let linkage = instance.linkage.clone();
        let mut stack = vec![instance.body];
        let mut seen = std::collections::HashSet::new();
        let mut dependencies = Vec::new();
        while let Some(id) = stack.pop() {
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(0))?;
            if !seen.insert(id) {
                continue;
            }
            let body = &self.bodies[id];
            if body.has_await {
                if !dependencies.contains(&body.cycle_root) {
                    dependencies.push(body.cycle_root);
                }
            } else {
                stack.extend(body.requested.iter().rev());
            }
        }
        let body = self.bodies.len();
        self.bodies.push(Body {
            function: None,
            has_await: false,
            deferred: None,
            dependencies,
            requested: Vec::new(),
            pending: 0,
            cycle_root: body,
            state: State::Fresh,
            parents: Vec::new(),
            promise: None,
            observers: Vec::new(),
        });
        self.registry.instances.insert(
            format!("d{key}"),
            Instance {
                namespace,
                linkage,
                body,
                deferred: None,
                cells: Default::default(),
            },
        );
        Ok(())
    }
}
