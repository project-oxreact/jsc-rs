// SPDX-License-Identifier: BSD-3-Clause
//! A global environment that outlives its evaluations, for an embedding
//! context. It is not a module session. Its first activation is a root that
//! never runs and is retired at once, the state an indirect eval already
//! relies on after the main script returned, so every later request compiles
//! as a script whose parent is the global environment. The embedder supplies
//! only text and a budget. The frame stack, realm, code tables and job queues
//! stay with this value and run on the shared interpreter loop.
use super::*;

/// Where an embedder's source came from, for the positions its errors report.
#[derive(Clone, Debug, Default)]
pub(crate) struct SourceOrigin {
    pub(crate) url: Option<std::sync::Arc<str>>,
    /// Line number of the first source line. Values below one mean one.
    pub(crate) first_line: i32,
}

impl From<i32> for SourceOrigin {
    fn from(first_line: i32) -> Self {
        Self {
            url: None,
            first_line,
        }
    }
}

/// Source accepted for one top-level request, in UTF-16 code units.
pub(crate) const MAX_REQUEST_SOURCE: usize = 1 << 20;

/// The end of a request. A script that throws completes with its exception.
#[derive(Debug)]
pub(crate) enum Outcome {
    Value(RuntimeValue),
    Thrown(RuntimeValue),
}

/// Calls that may wait for the embedder at once: one request inside each.
const MAX_HOST_DEPTH: usize = 64;

/// Where a request stands. The embedder answers a host call and resumes.
#[derive(Debug)]
pub(crate) enum Step {
    Done(Outcome),
    #[allow(dead_code)] // Delivered to the embedding layer.
    Host(HostCall),
}

// Only the embedding's closed operator expressions use this cache. Each
// activation still creates a fresh function. No closure, JS result, user
// source, lexical environment or explicit receiver is cached here.
struct Operators<B> {
    blocks: Vec<(OwnedBlock<B>, usize)>,
    hits: usize,
}

// Only a scalar, unmodified argument list is forwarded. Keep enough state
// to materialize the waiting JS frame on reentry, tracing or abrupt resume.
#[cfg(feature = "baseline-jit")]
struct Waiting {
    function: RuntimeValue,
    receiver: RuntimeValue,
    host: RuntimeValue,
    args: [Word; 3],
    len: usize,
    pc: usize,
    site: usize,
    dst: i32,
}

pub(crate) struct Persistent<B: ScriptHost + 'static> {
    operators: Operators<B>,
    realm: Rc<Realm>,
    root: Rc<Block<B>>,
    compiler: EvalCompiler<B>,
    // ForwardBound is immutable and shared by every call in this realm.
    // Retain the code handle after the first lookup in the builtin table.
    forwarder: Option<Code<'static, B>>,
    machine: Option<Machine<'static, B>>,
    // Consumed by the next `begin`.
    origin: Option<SourceOrigin>,
    // Host calls whose frames wait on the stack for an answer. Requests made
    // while any wait run on top of those frames and end before they resume.
    suspended: usize,
    #[cfg(feature = "baseline-jit")]
    waiting: Option<Waiting>,
    // An engine error that dropped every frame, for the answers still due.
    aborted: Option<Error>,
    // Only the outer request owns these counters, including while a
    // checkpoint is suspended in the embedder and JS reenters.
    remaining_jobs: Option<usize>,
    checkpoint_limit: usize,
    checkpoint_jobs: usize,
}

impl<B: ScriptHost + Copy + 'static> Persistent<B> {
    /// `root` is never executed. It must carry the global eval compiler so
    /// the retired frame stays reachable to the code that follows it.
    pub(crate) fn new(
        root: Block<B>,
        compiler: EvalCompiler<B>,
        agent: super::super::Agent,
    ) -> Result<Self, Error> {
        let realm = Rc::new(Realm::with_agent(agent));
        realm.enable_shell(false, false);
        realm.enable_session();
        let root = Rc::new(root);
        let mut machine = Machine::new(
            Code::Owned(root.clone()),
            Vec::new(),
            0,
            error_trace::Sources::new(Vec::new(), String::new(), false, realm.clone()),
        )?;
        let Machine {
            stack, available, ..
        } = &mut machine;
        stack.pop(available);
        stack.property_cache = crate::interpreter::PropertyCacheSession::new(true, false);
        #[cfg(feature = "baseline-jit")]
        {
            stack.retained = Some(Box::new(retained::Cache::new()));
        }
        Ok(Self {
            realm,
            root,
            compiler,
            machine: Some(machine),
            forwarder: None,
            operators: Operators {
                blocks: Vec::new(),
                hits: 0,
            },
            origin: None,
            suspended: 0,
            #[cfg(feature = "baseline-jit")]
            waiting: None,
            aborted: None,
            remaining_jobs: None,
            checkpoint_limit: 0,
            checkpoint_jobs: 0,
        })
    }

    /// Name the source of the next `begin`. From then on errors of this realm
    /// record `line`, `column`, `sourceURL` and `stack`, as for a C host.
    pub(crate) fn set_request_origin(&mut self, origin: SourceOrigin) {
        self.realm.locate_errors();
        self.origin = Some(origin);
    }

    pub(crate) fn install_kernels(
        &self,
        kernels: &[crate::domjit::NumericKernel],
    ) -> Result<(), Error> {
        self.realm.install_typed_functions(&[], kernels)
    }

    fn require_idle(&self) -> Result<(), Error> {
        if let Some(error) = &self.aborted {
            return Err(error.clone());
        }
        if self.is_suspended() {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "microtask checkpoint during host call",
            });
        }
        Ok(())
    }

    pub(crate) fn set_manual_microtasks(&mut self, enabled: bool) -> Result<(), Error> {
        self.require_idle()?;
        self.machine.as_mut().ok_or(Error::Heap)?.stack.tasks.manual = enabled;
        Ok(())
    }

    /// The host can enqueue the argument of a queueMicrotask binding
    /// while a call is suspended. Never execute it on this stack.
    pub(crate) fn enqueue_microtask(&mut self, callback: RuntimeValue) -> Result<(), Error> {
        if let Some(error) = &self.aborted {
            return Err(error.clone());
        }
        let tasks = &mut self.machine.as_mut().ok_or(Error::Heap)?.stack.tasks;
        if !tasks.manual {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "automatic microtask policy",
            });
        }
        if !matches!(&callback, RuntimeValue::Object(o) if o.belongs_to(&self.realm) && o.is_callable()?)
        {
            return Err(Error::Thrown {
                offset: 0,
                value: self.realm.exception(
                    "TypeError",
                    RuntimeValue::text("queueMicrotask requires a function"),
                )?,
            });
        }
        tasks.enqueue_microtask(callback);
        Ok(())
    }

    pub(crate) fn global_this(&self) -> Result<RuntimeValue, Error> {
        self.realm.global_this()
    }

    pub(crate) fn track_handle(&mut self, value: &Rc<RuntimeValue>) {
        if let Some(machine) = &mut self.machine {
            let handles = &mut machine.stack.tasks.handles;
            if handles.len() == handles.capacity() {
                handles.retain(|handle| handle.strong_count() != 0);
            }
            handles.push(Rc::downgrade(value));
        }
    }

    pub(crate) fn set_rejection_tracking(&mut self, enabled: bool) -> Result<(), Error> {
        self.require_idle()?;
        let tasks = &mut self.machine.as_mut().ok_or(Error::Heap)?.stack.tasks;
        if enabled {
            tasks.tracker.get_or_insert_with(Box::default);
        } else {
            tasks.tracker = None;
        }
        Ok(())
    }

    /// The object of the last uncaught stack overflow, if one was made.
    pub(crate) fn take_overflow(&mut self) -> Option<RuntimeValue> {
        self.machine.as_mut()?.stack.overflow.take()
    }

    pub(crate) fn take_rejection_events(&mut self) -> Vec<crate::modules::RejectionEvent> {
        self.machine
            .as_mut()
            .map_or_else(Vec::new, |machine| machine.stack.tasks.take_events())
    }

    /// In addition to the task queue and active frames, trace any handles
    /// which only the embedding can see. Heap protection alone does not
    /// keep the retired lexical parents of callable values alive.
    pub(crate) fn collect(&mut self, roots: &[RuntimeValue]) -> Result<usize, Error> {
        #[cfg(feature = "baseline-jit")]
        self.materialize_host()?;
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        let mut trace = ClosureTrace::new(&self.realm);
        for value in roots {
            if matches!(value,RuntimeValue::Object(o)|RuntimeValue::Symbol(o) if !o.belongs_to(&self.realm))
            {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "foreign persistent root",
                });
            }
            trace.register(value);
        }
        machine
            .stack
            .reclaim_with(&self.realm, &mut machine.available, None, trace)?;
        Runtime::new(&self.realm).collect_garbage(crate::heap::CollectionScope::Full)
    }

    pub(crate) fn pending_microtasks(&self) -> usize {
        self.machine
            .as_ref()
            .map_or(0, |m| m.stack.tasks.pending_microtasks())
    }

    pub(crate) fn checkpoint_jobs(&self) -> usize {
        self.checkpoint_jobs
    }

    pub(crate) fn remaining_instructions(&self) -> usize {
        self.machine.as_ref().map_or(0, |m| m.stack.budget)
    }

    /// The job quota stops between jobs. Instruction exhaustion aborts
    /// the current invocation without replaying it or dropping the FIFO.
    pub(crate) fn microtask_checkpoint(
        &mut self,
        max_jobs: usize,
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        self.require_idle()?;
        if !self.machine.as_ref().ok_or(Error::Heap)?.stack.tasks.manual {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "automatic microtask policy",
            });
        }
        self.start(budget)?;
        self.checkpoint_limit = max_jobs;
        self.remaining_jobs = Some(max_jobs);
        self.checkpoint_jobs = 0;
        self.run(print, host)
    }

    /// Start one script. The instruction budget applies to a top-level request
    /// alone and is replenished by the caller between requests; a request that
    /// starts while a host call waits shares the budget that is left. It ends
    /// with `Done`, or stops at a call of an embedder function. A refusal or
    /// an exhausted budget leaves the realm usable; a broken invariant ends
    /// the session and every later request reports it.
    pub(crate) fn begin(
        &mut self,
        source: &[u16],
        receiver: Option<(EvalCompiler<B>, RuntimeValue)>,
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        self.begin_script(source, receiver, false, budget, print, host)
    }

    /// For the bridge's generated operators only. They have no template
    /// sites, source labels, global references or top-level declarations.
    pub(crate) fn begin_operator(
        &mut self,
        source: &[u16],
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        self.begin_script(source, None, true, budget, print, host)
    }

    pub(crate) fn operator_stats(&self) -> (usize, usize) {
        (self.operators.blocks.len(), self.operators.hits)
    }

    fn begin_script(
        &mut self,
        source: &[u16],
        receiver: Option<(EvalCompiler<B>, RuntimeValue)>,
        operator: bool,
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        let origin = self.origin.take();
        if source.len() > MAX_REQUEST_SOURCE {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "session source limit",
            });
        }
        self.start(budget)?;
        let entered = (|| {
            let machine = self.machine.as_mut().ok_or(Error::Heap)?;
            match receiver {
                None => {
                    let cache = (operator && origin.is_none() && source.len() <= 128)
                        .then_some(&mut self.operators);
                    Self::enter(
                        machine,
                        &self.realm,
                        &self.compiler,
                        source,
                        origin,
                        None,
                        cache,
                    )
                }
                Some((compiler, value)) => Self::enter(
                    machine,
                    &self.realm,
                    &compiler,
                    source,
                    origin,
                    Some(value),
                    None,
                ),
            }
        })();
        match entered {
            Ok(None) => self.run(print, host),
            Ok(Some(value)) => {
                self.finish();
                Ok(Step::Done(Outcome::Thrown(value)))
            }
            Err(error) => Err(self.fail(error)),
        }
    }

    /// Start a call of `function` as its own request, as `begin` does.
    pub(crate) fn call(
        &mut self,
        function: RuntimeValue,
        receiver: RuntimeValue,
        args: &[RuntimeValue],
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        let mut forwarded = Vec::with_capacity(args.len() + 1);
        forwarded.push(receiver);
        forwarded.extend_from_slice(args);
        self.call_forwarded(function, &forwarded, budget, print, host)
    }

    /// Enter the same forwarding frame with the receiver already at slot zero.
    pub(crate) fn call_forwarded(
        &mut self,
        function: RuntimeValue,
        forwarded: &[RuntimeValue],
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        if forwarded.is_empty() {
            return Err(Error::Heap);
        }
        self.start(budget)?;
        #[cfg(feature = "baseline-jit")]
        let mut slow_resume: Option<(usize, Vec<RuntimeValue>)> = None;
        #[cfg(not(feature = "baseline-jit"))]
        let slow_resume: Option<(usize, Vec<RuntimeValue>)> = None;
        #[cfg(feature = "baseline-jit")]
        if self.suspended == 0
            && budget >= 3 + 2 * (forwarded.len() - 1)
            && let Some(machine) = self.machine.as_mut()
            && machine.stack.live.is_empty()
            && machine.stack.tasks.idle()
            && !self.realm.has_registry().unwrap_or(true)
            && let RuntimeValue::Object(obj) = &function
            && let Some(cache) = machine.stack.retained.as_mut()
            && let Some(index) = cache.function_index(obj, &self.realm)
            && let Some(Code::Eval(unit)) = machine.functions.get(index)
        {
            match cache.try_direct_call(
                unit,
                &forwarded[1..],
                &mut machine.stack.budget,
                machine.available,
                &self.realm,
            ) {
                retained::DirectCall::Host(tail) => {
                    let mut args = [Word::UNDEFINED; 3];
                    for (slot, v) in args.iter_mut().zip(&tail.call.args) {
                        *slot = v.as_scalar().ok_or(Error::Heap)?;
                    }
                    self.waiting = Some(Waiting {
                        function,
                        receiver: forwarded[0].clone(),
                        host: tail.call.function.clone(),
                        args,
                        len: tail.call.args.len(),
                        pc: tail.pc,
                        site: tail.site,
                        dst: tail.dst,
                    });
                    self.suspended = 1;
                    return Ok(Step::Host(tail.call));
                }
                retained::DirectCall::Return(value) => {
                    return Ok(Step::Done(Outcome::Value(value)));
                }
                retained::DirectCall::BudgetExceeded(pc) => {
                    return Err(self.fail(Error::BudgetExceeded(pc)));
                }
                retained::DirectCall::SlowExit { pc, locals } => {
                    slow_resume = Some((pc, locals));
                }
                retained::DirectCall::Fallback => {}
            }
        }
        let entered = (|| {
            let machine = self.machine.as_mut().ok_or(Error::Heap)?;
            Self::enter_call(
                machine,
                &self.realm,
                &mut self.forwarder,
                function,
                forwarded,
                slow_resume,
            )
        })();
        match entered {
            Ok(()) => self.run(print, host),
            Err(error) => Err(self.fail(error)),
        }
    }

    #[cfg(feature = "baseline-jit")]
    fn materialize_host(&mut self) -> Result<(), Error> {
        let Some(wait) = self.waiting.take() else {
            return Ok(());
        };
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        // No captured locals, handlers or further reads except the host
        // result. Restore the caller and its original arguments without
        // re-reading the global or charging the already-executed prefix.
        let mut forwarded = Vec::with_capacity(wait.len + 1);
        forwarded.push(wait.receiver);
        forwarded.extend(
            wait.args[..wait.len]
                .iter()
                .copied()
                .map(RuntimeValue::from),
        );
        Self::enter_call(
            machine,
            &self.realm,
            &mut self.forwarder,
            wait.function,
            &forwarded,
            Some((wait.pc, Vec::new())),
        )?;
        let active = machine.stack.last_mut().ok_or(Error::Heap)?;
        active.call_site = wait.site;
        active.dst = Destination::Register(wait.dst);
        active.native_call = Some(EMBEDDED_CALL);
        machine
            .stack
            .tasks
            .push_host_roots(wait.host, Word::UNDEFINED.into(), &forwarded[1..]);
        Ok(())
    }

    // Only a still compact continuation can complete without restoring the
    // caller. Any reentry or collection has already materialized the frame.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn finish_scalar_tail(&mut self) -> bool {
        if self.waiting.is_none() || self.suspended != 1 || self.aborted.is_some() {
            return false;
        }
        let Some(machine) = self.machine.as_mut() else {
            return false;
        };
        // Entry reserved the ret and the forwarding return.
        machine.stack.budget -= 2;
        self.waiting = None;
        self.suspended = 0;
        true
    }

    /// Answer the host call that `begin`, `call` or an earlier `resume`
    /// returned, the innermost one not yet answered. A throw is the script's
    /// exception at the call.
    pub(crate) fn resume(
        &mut self,
        answer: Result<RuntimeValue, RuntimeValue>,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        if let Some(error) = &self.aborted {
            let error = error.clone();
            self.suspended = self.suspended.saturating_sub(1);
            if self.suspended == 0 {
                self.aborted = None;
            }
            return Err(error);
        }
        if self.suspended == 0 {
            return Err(Error::Heap);
        }
        #[cfg(feature = "baseline-jit")]
        if self.waiting.is_some() {
            if let Ok(RuntimeValue::Scalar(word)) = &answer
                && self.finish_scalar_tail()
            {
                return Ok(Step::Done(Outcome::Value((*word).into())));
            }
            self.materialize_host()?;
        }
        self.suspended -= 1;
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        let Machine {
            stack, available, ..
        } = machine;
        match stack.resume_host(answer, &self.realm, available) {
            Ok(()) => self.run(print, host),
            Err(error) => Err(self.fail(error)),
        }
    }

    /// A function that stops the interpreter and asks the embedder, as a
    /// value of this realm.
    pub(crate) fn embedded_function(
        &self,
        id: u32,
        name: &[u16],
        length: f64,
        constructor: bool,
    ) -> Result<RuntimeValue, Error> {
        self.realm.embedded_function(id, name, length, constructor)
    }

    /// A typed host function of this realm: calls that satisfy its signature
    /// run in place, and the others go to the embedder like any host call.
    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn typed_function(
        &self,
        id: u32,
        host: &crate::domjit::HostFunction,
        embedder_answers: bool,
    ) -> Result<RuntimeValue, Error> {
        self.realm.typed_function(id, host, embedder_answers)
    }

    /// Tag an object with the embedder's class for receiver guards.
    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn set_host_class(
        &self,
        object: &RuntimeValue,
        class: crate::domjit::ClassId,
    ) -> Result<(), Error> {
        self.realm.set_host_class(object, class)
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn set_scalar_tier(&mut self, enabled: bool) {
        if let Some(machine) = &mut self.machine {
            if enabled {
                machine
                    .stack
                    .retained
                    .get_or_insert_with(|| Box::new(retained::Cache::new()));
            } else {
                machine.stack.retained = None;
            }
        }
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn scalar_tier_stats(&self) -> crate::compiler::application::ScalarTierStats {
        self.machine
            .as_ref()
            .and_then(|m| m.stack.retained.as_ref())
            .map_or_else(Default::default, |c| c.stats)
    }

    /// What the calls to typed host functions came to.
    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn direct_stats(&self) -> crate::domjit::DirectStats {
        self.realm.direct_stats()
    }

    /// Define a writable, configurable, non-enumerable global, as builtins are.
    #[allow(dead_code)] // Used by the tests until the embedding layer calls it.
    pub(crate) fn define_global_builtin(
        &self,
        name: &[u16],
        value: &RuntimeValue,
    ) -> Result<(), Error> {
        self.realm.define_global_builtin(name, value)
    }

    /// Define a property of the global object.
    pub(crate) fn define_global(&self, name: &[u16], value: &RuntimeValue) -> Result<(), Error> {
        self.realm.define_global_property(name, value)
    }

    /// Whether a host call is waiting, so a request made now runs inside it.
    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended > 0
    }

    fn start(&mut self, budget: usize) -> Result<(), Error> {
        #[cfg(feature = "baseline-jit")]
        self.materialize_host()?;
        if let Some(error) = &self.aborted {
            return Err(error.clone());
        }
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        if self.suspended > 0 {
            if self.suspended >= MAX_HOST_DEPTH {
                return Err(Error::StackOverflow);
            }
            machine.stack.nested += 1;
            return Ok(());
        }
        while self.realm.pending_trace().is_some() {}
        machine.stack.budget = budget;
        machine.stack.completion = None;
        if machine.stack.retired_words >= MAX_STACK_WORDS / 16 {
            let Machine {
                stack, available, ..
            } = machine;
            stack.reclaim(&self.realm, available, None)?;
        }
        Ok(())
    }

    /// Run until the request completes or waits for the embedder.
    fn run(
        &mut self,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Step, Error> {
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        let quota = if self.suspended == 0 {
            self.remaining_jobs.as_mut()
        } else {
            None
        };
        let draining = quota.is_some();
        let result = drive_in_place(
            machine,
            &self.root,
            self.realm.clone(),
            (&[], "", None),
            print,
            host,
            quota,
            #[cfg(feature = "baseline-jit")]
            None,
            #[cfg(feature = "dfg-tier")]
            None,
        );
        if let Some(left) = self.remaining_jobs {
            self.checkpoint_jobs = self.checkpoint_limit - left;
        }
        if let Err(error) = result {
            return Err(self.fail(error));
        }
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        if let Some(call) = machine.stack.yielded.take() {
            self.suspended += 1;
            return Ok(Step::Host(call));
        }
        let completion = machine.stack.completion.take();
        self.finish();
        if draining {
            self.remaining_jobs = None;
            if completion.is_none() {
                return Ok(Step::Done(Outcome::Value(Word::UNDEFINED.into())));
            }
        }
        match completion {
            Some(Ok(value)) => Ok(Step::Done(Outcome::Value(value))),
            Some(Err(Error::Thrown { value, .. })) => Ok(Step::Done(Outcome::Thrown(value))),
            Some(Err(error)) => Err(self.fail(error)),
            None => Err(self.fail(Error::Heap)),
        }
    }

    /// A request ended: a nested one stops counting.
    fn finish(&mut self) {
        if let Some(machine) = self.machine.as_mut()
            && self.suspended > 0
        {
            machine.stack.nested = machine.stack.nested.saturating_sub(1);
        }
    }

    /// Compile and activate the request. A thrown error is the result.
    fn enter(
        machine: &mut Machine<'static, B>,
        realm: &Rc<Realm>,
        compiler: &EvalCompiler<B>,
        source: &[u16],
        origin: Option<SourceOrigin>,
        receiver: Option<RuntimeValue>,
        mut cache: Option<&mut Operators<B>>,
    ) -> Result<Option<RuntimeValue>, Error> {
        let Machine {
            functions,
            dynamic,
            available,
            stack,
            ..
        } = machine;
        let budget = stack.budget;
        let cached = cache.as_deref_mut().and_then(|ops| {
            let (block, charge) = ops
                .blocks
                .iter()
                .find(|(block, _)| block.1.as_ref() == source)?;
            // A short nested request takes the original compiler path so
            // exhaustion occurs at the same stage with the same remainder.
            stack.budget = budget.checked_sub(*charge)?;
            ops.hits += 1;
            Some(Code::Eval(block.clone()))
        });
        let code = if let Some(code) = cached {
            code
        } else {
            let code = match dynamic.compile(
                Some(compiler),
                (dynamic::Input::Session(source.to_vec(), origin), None),
                functions,
                Runtime::new(realm),
                0,
                &mut stack.budget,
            ) {
                Ok(code) => code,
                Err(Error::Thrown { value, .. }) => {
                    // No frame will claim the errors made while compiling.
                    while realm.pending_trace().is_some() {}
                    return Ok(Some(value));
                }
                Err(error) => return Err(error),
            };
            if let Some(ops) = cache
                && ops.blocks.len() < 8
                && let Code::Eval(block) = &code
            {
                ops.blocks.push((block.clone(), budget - stack.budget));
            }
            code
        };
        let parent = Link {
            frame: 0,
            version: stack.frame(0).version,
        };
        match stack.activate(code, &[], parent, None, realm, available)? {
            Some(mut child) => {
                if let Some(receiver) = receiver {
                    child.registers[child.block.locals + FIRST_ARGUMENT - 1] = receiver;
                }
                child.request = true;
                stack.push(child);
                Ok(None)
            }
            None => Err(Error::StackOverflow),
        }
    }

    /// Activate a call of `function`. Ordinary closures in this realm enter
    /// directly without building a `ForwardBound` rest-array wrapper; all
    /// other callables (bound, proxy, host, constructors, async/generators,
    /// non-callables) use the shared forwarding frame.
    fn enter_call(
        machine: &mut Machine<'static, B>,
        realm: &Rc<Realm>,
        forwarder: &mut Option<Code<'static, B>>,
        function: RuntimeValue,
        forwarded: &[RuntimeValue],
        slow_resume: Option<(usize, Vec<RuntimeValue>)>,
    ) -> Result<(), Error> {
        let Machine {
            stack,
            available,
            functions,
            ..
        } = machine;
        // A short budget can fail between either of the two variable-cost
        // forwarding operations. Preserve the failing PC and unused balance
        // by entering the normal wrapper when the prefix cannot complete.
        if (slow_resume.is_some() || stack.budget >= 3 + 2 * (forwarded.len() - 1))
            && let RuntimeValue::Object(obj) = &function
            && let Some(info) = obj.direct_script_callback(realm)
            && let Some(callee) = functions.get(info.index)
            && matches!(callee.kind, FunctionKind::Ordinary | FunctionKind::Callable)
        {
            let args = &forwarded[1..];
            let needed = callee
                .locals
                .checked_add(FIRST_ARGUMENT)
                .and_then(|n| n.checked_add(callee.parameters.max(args.len())));
            if needed.is_some_and(|n| n <= *available || !stack.live.is_empty()) {
                if slow_resume.is_none() {
                    let entry_charge = 3 + 2 * args.len();
                    stack.budget = match stack.budget.checked_sub(entry_charge) {
                        Some(rem) => rem,
                        None => {
                            stack.budget = 0;
                            return Err(Error::BudgetExceeded(0));
                        }
                    };
                }
                let parent = info.parent;
                realm.enter_global(stack.frame(parent.frame).global);
                return match stack.activate(callee.clone(), args, parent, None, realm, available)? {
                    Some(mut child) => {
                        child.request = true;
                        child.direct_forward_return = true;
                        child.block_id = Some(Some(info.index));
                        child.registers[callee.locals + CALLEE] = function;
                        child.registers[callee.locals + FIRST_ARGUMENT - 1] = forwarded[0].clone();
                        #[cfg(feature = "baseline-jit")]
                        if let Some((pc, locals)) = slow_resume {
                            child.registers[..locals.len()].clone_from_slice(&locals);
                            child.pc = pc;
                            child.native_entry_attempted = true;
                        }
                        #[cfg(not(feature = "baseline-jit"))]
                        let _ = slow_resume;
                        stack.push(child);
                        Ok(())
                    }
                    None => Err(Error::StackOverflow),
                };
            }
        }
        let code = match forwarder {
            Some(code) => code,
            None => forwarder.insert(builtin_code(
                &mut stack.builtins,
                BuiltinFrame::ForwardBound { construct: false },
            )?),
        };
        let parent = Link {
            frame: 0,
            version: stack.frame(0).version,
        };
        match stack.activate(code.clone(), forwarded, parent, None, realm, available)? {
            Some(mut child) => {
                child.request = true;
                child.registers[child.block.locals + FIRST_ARGUMENT - 1] = function;
                stack.push(child);
                Ok(())
            }
            None => Err(Error::StackOverflow),
        }
    }

    /// Drop active frames and their continuations on error and keep the
    /// realm. Answers still due for host calls that waited fail with the same
    /// error. An invariant failure ends the session instead.
    fn fail(&mut self, error: Error) -> Error {
        self.remaining_jobs = None;
        if matches!(error, Error::Heap) {
            self.machine = None;
        } else if let Some(Machine {
            available, stack, ..
        }) = self.machine.as_mut()
        {
            while !stack.live.is_empty() {
                stack.pop(available);
            }
            stack.tasks.abort_request();
            stack.completion = None;
            stack.yielded = None;
            stack.nested = 0;
        }
        if self.suspended > 0 {
            self.aborted = Some(error.clone());
        }
        error
    }
}
