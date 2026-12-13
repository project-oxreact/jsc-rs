// SPDX-License-Identifier: BSD-3-Clause
//! Script checkpoints use VM frames and the instruction budget. Unlike the
//! stand-alone jobs module, queued handlers can capture live lexical frames.
//! Keep calls and completions iterative, including nested thenable getters.

mod async_generator;
mod capability;
mod combinators;
mod iteration;
mod modules;
mod species;
use super::*;
use crate::handles::Value;
use crate::objects::promise::{Function, Reaction};
use RuntimeValue as R;
use capability::Purpose;
use iteration::{Iteration, Phase};
pub(super) use modules::Modules;
use species::{Chain, Chaining};
use std::{cell::Cell, collections::VecDeque, rc::Rc};

type Outcome = Result<R, R>;
const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

enum Job {
    Import(String, R),
    Publish(R, Outcome),
    Reaction(R),
    Thenable { target: R, object: R, then: R },
}

enum Step {
    Pump(R, Option<Outcome>),
    CompleteRequest(R, Outcome),
    Nullish(Word),
    Resume(usize, Outcome),
    Call {
        function: R,
        receiver: R,
        args: Vec<R>,
        construct: bool,
    },
    Complete(Outcome),
    Drain,
}

enum ConstructorUse {
    Await(usize, R),
    Resolve(R),
    Chain(Chain),
}

enum After {
    // Resume a suspended intrinsic in its own realm after a foreign getter,
    // executor or reaction handler returns or throws.
    RestoreGlobal(usize),
    Pump(R),
    AwaitReturn(R),
    Module(usize),
    Iterate(Box<Iteration>, Phase),
    Try(R),
    Chaining(Chaining),
    RejectOnError(R),
    Capability(R, Purpose),
    Constructor {
        source: R,
        action: ConstructorUse,
    },
    Script,
    Job,
    Drain,
    Return(R),
    Executor {
        target: R,
        called: Rc<Cell<bool>>,
    },
    Getter {
        target: R,
        object: R,
        original: Option<Outcome>,
    },
    Handler(R),
    Finally {
        target: R,
        original: Outcome,
    },
}

#[derive(Default)]
pub(super) struct Tasks {
    pub(super) modules: Option<Box<Modules>>,
    pub(super) loading: Option<(String, R)>,
    pub(super) installing: Option<(String, R)>,
    queue: VecDeque<Job>,
    imports: VecDeque<Job>,
    /// The calls of `WebAssembly.compile` and `instantiate` whose tasks have
    /// yet to run, each a turn of the event loop of its own.
    wasm: VecDeque<Box<DeferredWasm>>,
    next: Option<Step>,
    after: Vec<After>,
}

fn callable(value: &R) -> bool {
    value.object().is_ok_and(|o| o.is_callback())
}

fn handler_id(value: &R) -> Value {
    value
        .object()
        .ok()
        .filter(|o| o.is_callback())
        .map_or(Value::UNDEFINED, |o| o.identity())
}

fn argument(args: &[R], index: usize) -> R {
    args.get(index).cloned().unwrap_or(UNDEFINED)
}

impl Tasks {
    pub(super) fn busy(&self) -> bool {
        self.next.is_some() || self.loading.is_some()
    }
    pub(super) fn idle(&self) -> bool {
        !self.busy() && self.queue.is_empty() && self.imports.is_empty() && self.wasm.is_empty()
    }

    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>, frames: &mut Vec<usize>) {
        let mut mark = |v: &R| trace.register(v);
        if let Some(graph) = &self.modules {
            graph.trace(&mut mark);
        }
        for (_, target) in self.loading.iter().chain(&self.installing) {
            mark(target);
        }
        self.wasm.iter().for_each(|task| task.trace(&mut mark));
        for job in self.queue.iter().chain(&self.imports) {
            match job {
                Job::Import(_, target) => mark(target),
                Job::Publish(target, Ok(value) | Err(value)) => {
                    mark(target);
                    mark(value);
                }
                Job::Reaction(source) => mark(source),
                Job::Thenable {
                    target,
                    object,
                    then,
                } => {
                    mark(target);
                    mark(object);
                    mark(then)
                }
            }
        }
        for after in &self.after {
            match after {
                After::Capability(executor, purpose) => {
                    mark(executor);
                    purpose.trace(&mut mark);
                }
                After::Iterate(walk, phase) => walk.trace(phase, &mut mark),
                After::Chaining(c) => c.trace(&mut mark),
                After::Constructor { source, action } => {
                    mark(source);
                    match action {
                        ConstructorUse::Await(id, outer) => {
                            frames.push(*id);
                            mark(outer);
                        }
                        ConstructorUse::Resolve(receiver) => mark(receiver),
                        ConstructorUse::Chain(chain) => chain.trace(&mut mark),
                    }
                }
                After::Pump(v)
                | After::AwaitReturn(v)
                | After::RejectOnError(v)
                | After::Try(v)
                | After::Return(v)
                | After::Handler(v)
                | After::Executor { target: v, .. } => mark(v),
                After::Getter {
                    target,
                    object,
                    original,
                } => {
                    mark(target);
                    mark(object);
                    if let Some(Ok(value) | Err(value)) = original {
                        mark(value)
                    }
                }
                After::Finally { target, original } => {
                    mark(target);
                    mark(original.as_ref().unwrap_or_else(|v| v))
                }
                After::RestoreGlobal(_)
                | After::Module(_)
                | After::Script
                | After::Job
                | After::Drain => {}
            }
        }
        match &self.next {
            Some(Step::Pump(iterator, None)) => mark(iterator),
            Some(Step::Pump(iterator, Some(Ok(value) | Err(value))))
            | Some(Step::CompleteRequest(iterator, Ok(value) | Err(value))) => {
                mark(iterator);
                mark(value)
            }
            Some(Step::Resume(frame, Ok(value) | Err(value))) => {
                frames.push(*frame);
                mark(value);
            }
            Some(Step::Call {
                function,
                receiver,
                args,
                ..
            }) => {
                mark(function);
                mark(receiver);
                args.iter().for_each(mark)
            }
            Some(Step::Complete(Ok(value) | Err(value))) => mark(value),
            _ => {}
        }
    }

    pub(super) fn defer_wasm(&mut self, task: Box<DeferredWasm>) {
        self.wasm.push_back(task);
    }

    pub(super) fn start(&mut self, function: R, receiver: R, args: Vec<R>, construct: bool) {
        self.after.push(After::Script);
        self.next = Some(Step::Call {
            function,
            receiver,
            args,
            construct,
        });
    }

    fn call(&mut self, function: R, receiver: R, args: Vec<R>, after: After) {
        self.after.push(after);
        self.next = Some(Step::Call {
            function,
            receiver,
            args,
            construct: false,
        });
    }

    pub(super) fn script_result(&mut self) {
        self.after.push(After::Script);
    }

    // An async function's caller receives the outer promise, even when
    // parameter initialization or the synchronous part of the body throws.
    pub(super) fn finish_callback(&mut self, promise: Option<R>, result: Outcome) {
        if let Some(target) = promise {
            self.after.push(After::Return(target.clone()));
            self.after.push(After::Handler(target));
        }
        self.finish(result);
    }

    /// Array.fromAsync has already performed the observable Get(then).
    /// Continue at the existing getter completion without an extra job.
    pub(super) fn finish_collection(&mut self, target: R, object: R, then: R) {
        self.after.push(After::Return(target.clone()));
        self.after.push(After::Getter {
            target,
            object,
            original: None,
        });
        self.finish(Ok(then));
    }

    fn finish(&mut self, result: Outcome) {
        self.next = Some(Step::Complete(result));
    }

    fn fail(&mut self, realm: &Rc<Realm>, message: &str) -> Result<(), Error> {
        self.finish(Err(realm.exception("TypeError", R::text(message))?));
        Ok(())
    }

    pub(super) fn settle(
        &mut self,
        realm: &Rc<Realm>,
        target: R,
        rejected: bool,
        result: R,
    ) -> Result<(), Error> {
        let n = realm.settle(&target, rejected, result)?;
        self.queue
            .extend((0..n).map(|_| Job::Reaction(target.clone())));
        self.finish(Ok(UNDEFINED));
        Ok(())
    }

    fn attach(&mut self, realm: &Realm, source: R, reaction: Reaction) -> Result<(), Error> {
        if realm.attach(&source, reaction)? {
            self.queue.push_back(Job::Reaction(source));
        }
        Ok(())
    }

    // Even an immediate value resumes in a new job. For an intrinsic
    // promise, await bypasses any user override of the then method.
    pub(super) fn await_value(
        &mut self,
        realm: &Rc<Realm>,
        frame: usize,
        value: R,
        outer: R,
    ) -> Result<(), Error> {
        if value.object().is_ok_and(|o| o.is_promise()) {
            return self.constructor(realm, value, ConstructorUse::Await(frame, outer));
        }
        self.await_wrapped(realm, frame, value, outer)
    }

    fn await_wrapped(
        &mut self,
        realm: &Rc<Realm>,
        frame: usize,
        value: R,
        outer: R,
    ) -> Result<(), Error> {
        let source = realm.new_promise()?;
        self.attach(realm, source.clone(), Reaction::Await(frame))?;
        self.after.push(After::Return(outer));
        self.resolve(realm, source, value)
    }

    // PromiseResolve and SpeciesConstructor both read the constructor
    // synchronously. A user getter may run script or throw at this point.
    fn constructor(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        action: ConstructorUse,
    ) -> Result<(), Error> {
        let result = source
            .object()?
            .get(&"constructor".encode_utf16().collect::<Vec<_>>());
        self.read_property(realm, result, After::Constructor { source, action })
    }

    fn read_property(
        &mut self,
        realm: &Rc<Realm>,
        result: Result<R, Error>,
        after: After,
    ) -> Result<(), Error> {
        match result {
            Ok(value) => self.complete(realm, after, Ok(value)),
            Err(Error::Accessor(call)) if call.proxy.is_some() => Err(Error::Unsupported {
                offset: 0,
                opcode: "proxy promise property",
            }),
            Err(Error::Property) => self.complete(realm, after, Err(realm.property_error()?)),
            Err(Error::Accessor(call)) => {
                self.call(R::Object(call.function), call.receiver, vec![], after);
                Ok(())
            }
            Err(Error::Thrown { value, .. }) => self.complete(realm, after, Err(value)),
            Err(e) => Err(e),
        }
    }

    fn use_constructor(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        action: ConstructorUse,
        result: Outcome,
    ) -> Result<(), Error> {
        let constructor = match result {
            Ok(value) => value,
            Err(reason) => {
                match action {
                    // PromiseResolve failed before scheduling the reaction.
                    // Re-enter the await in this turn, before returning to its caller.
                    ConstructorUse::Await(id, _) => self.next = Some(Step::Resume(id, Err(reason))),
                    _ => self.finish(Err(reason)),
                }
                return Ok(());
            }
        };
        match action {
            ConstructorUse::Await(id, outer) => {
                if constructor != Runtime::new(realm).promise_constructor()? {
                    return self.await_wrapped(realm, id, source, outer);
                }
                self.attach(realm, source, Reaction::Await(id))?;
                self.finish(Ok(outer));
                Ok(())
            }
            ConstructorUse::Resolve(receiver) => {
                if constructor == receiver {
                    self.finish(Ok(source));
                    return Ok(());
                }
                self.static_result(realm, receiver, Ok(source))
            }
            ConstructorUse::Chain(chain) => self.species(realm, source, chain, constructor),
        }
    }

    // Get(then) is synchronous, but calling it is always a new microtask.
    fn resolve(&mut self, realm: &Rc<Realm>, target: R, value: R) -> Result<(), Error> {
        if target == value {
            let reason =
                realm.exception("TypeError", R::text("Cannot resolve a promise with itself"))?;
            return self.settle(realm, target, true, reason);
        }
        self.get_then(realm, target, value, None)
    }

    // A finally callback only delays propagation if its result is thenable.
    fn get_then(
        &mut self,
        realm: &Rc<Realm>,
        target: R,
        value: R,
        original: Option<Outcome>,
    ) -> Result<(), Error> {
        let R::Object(object) = &value else {
            return self.then_value(realm, target, value, UNDEFINED, original);
        };
        match object.get(&"then".encode_utf16().collect::<Vec<_>>()) {
            Ok(then) => self.then_value(realm, target, value, then, original),
            Err(Error::Accessor(call)) => {
                self.call(
                    R::Object(call.function),
                    call.receiver,
                    vec![],
                    After::Getter {
                        target,
                        object: value,
                        original,
                    },
                );
                Ok(())
            }
            Err(Error::Thrown { value, .. }) => self.settle(realm, target, true, value),
            Err(Error::Property) => self.settle(realm, target, true, realm.property_error()?),
            Err(e) => Err(e),
        }
    }

    fn then_value(
        &mut self,
        realm: &Rc<Realm>,
        target: R,
        object: R,
        then: R,
        original: Option<Outcome>,
    ) -> Result<(), Error> {
        if let Some(original) = original {
            if !callable(&then) {
                return self.complete(realm, After::Handler(target), original);
            }
            let native = object.object()?.is_promise()
                && matches!(then.object()?.promise_function(), Some(Function::Then));
            let wait = if native {
                object.clone()
            } else {
                realm.new_promise()?
            };
            let rejected = original.is_err();
            let result = realm.promise_result(original.unwrap_or_else(|v| v))?;
            self.attach(
                realm,
                wait.clone(),
                Reaction::Restore {
                    target: target.object()?.identity(),
                    result,
                    rejected,
                },
            )?;
            if !native {
                self.queue.push_back(Job::Thenable {
                    target: wait,
                    object,
                    then,
                });
            }
            self.finish(Ok(UNDEFINED));
            return Ok(());
        }
        if !callable(&then) {
            return self.settle(realm, target, false, object);
        }
        self.queue.push_back(Job::Thenable {
            target,
            object,
            then,
        });
        self.finish(Ok(UNDEFINED));
        Ok(())
    }

    fn executor(
        &mut self,
        realm: &Rc<Realm>,
        target: R,
        function: R,
        receiver: R,
    ) -> Result<(), Error> {
        let called = Rc::new(Cell::new(false));
        let pair = realm.resolvers(&target, &called)?;
        self.call(
            function,
            receiver,
            pair.into(),
            After::Executor { target, called },
        );
        Ok(())
    }

    fn intrinsic(
        &mut self,
        realm: &Rc<Realm>,
        kind: Function,
        receiver: R,
        args: &[R],
        construct: bool,
    ) -> Result<(), Error> {
        if construct && !matches!(kind, Function::Constructor) {
            return self.fail(realm, "Value is not a constructor");
        }
        let first = argument(args, 0);
        match kind {
            Function::AsyncGenerator(mode) => self.enqueue_generator(realm, receiver, mode, first),
            Function::Constructor => {
                if !construct {
                    return self.fail(realm, "Cannot call a constructor Promise without |new|");
                }
                if !callable(&first) {
                    return self.fail(realm, "Promise constructor takes a function argument");
                }
                let target = realm.construct_promise(&receiver)?;
                self.after.push(After::Return(target.clone()));
                self.executor(realm, target, first, UNDEFINED)
            }
            Function::Resolver {
                promise,
                called,
                reject,
            } => {
                if called.replace(true) {
                    self.finish(Ok(UNDEFINED));
                    return Ok(());
                }
                let target = realm.promise_value(promise)?;
                if reject {
                    self.settle(realm, target, true, first)
                } else {
                    self.resolve(realm, target, first)
                }
            }
            Function::Element {
                group,
                index,
                called,
                rejected,
            } => self.element(realm, &group, index, &called, rejected, first),
            Function::Resolve
            | Function::Reject
            | Function::WithResolvers
            | Function::Try
            | Function::Combine(_) => {
                if !matches!(kind, Function::WithResolvers) && !matches!(receiver, R::Object(_)) {
                    return self.fail(realm, "|this| is not an object");
                }
                if let Function::Combine(kind) = kind {
                    return self.new_capability(
                        realm,
                        receiver.clone(),
                        Purpose::Combine(kind, receiver, first),
                    );
                }
                if matches!(kind, Function::WithResolvers) {
                    return self.new_capability(realm, receiver, Purpose::Record);
                }
                if matches!(kind, Function::Try) {
                    if callable(&first) {
                        self.call(first, UNDEFINED, args[1..].to_vec(), After::Try(receiver));
                    } else {
                        let name = match &first {
                            R::Object(_) => "Object".to_owned(),
                            R::String(_) | R::Rope(_) => format!("\"{first}\""),
                            _ => first.to_string(),
                        };
                        self.after.push(After::Try(receiver));
                        self.fail(realm, &format!("{name} is not a function"))?;
                    }
                    return Ok(());
                }
                if matches!(kind, Function::Resolve) && first.object().is_ok_and(|o| o.is_promise())
                {
                    return self.constructor(realm, first, ConstructorUse::Resolve(receiver));
                }
                let result = if matches!(kind, Function::Reject) {
                    Err(first)
                } else {
                    Ok(first)
                };
                self.static_result(realm, receiver, result)
            }
            Function::CapabilityExecutor(pair) => {
                let [resolve, reject] = pair.get();
                if resolve != Value::UNDEFINED {
                    return self.fail(realm, "resolve function is already set");
                }
                if reject != Value::UNDEFINED {
                    return self.fail(realm, "reject function is already set");
                }
                pair.set([
                    realm.promise_result(first)?,
                    realm.promise_result(argument(args, 1))?,
                ]);
                self.finish(Ok(UNDEFINED));
                Ok(())
            }
            Function::Then => self.chain(realm, receiver, Chain::Then(first, argument(args, 1))),
            Function::Finally => self.chain(realm, receiver, Chain::Finally(first)),
            Function::Catch => self.invoke_then(realm, receiver, vec![UNDEFINED, first]),
            Function::Cleanup {
                constructor,
                callback,
                rejected,
            } => {
                let original = if rejected { Err(first) } else { Ok(first) };
                self.call(
                    realm.promise_value(callback)?,
                    UNDEFINED,
                    vec![],
                    After::Chaining(Chaining::Cleaned(
                        realm.promise_value(constructor)?,
                        original,
                    )),
                );
                Ok(())
            }
            Function::Restore { result, rejected } => {
                let value = realm.promise_value(result)?;
                self.finish(if rejected { Err(value) } else { Ok(value) });
                Ok(())
            }
            Function::Drain
                if self.modules.is_some()
                    && self
                        .after
                        .iter()
                        .any(|after| matches!(after, After::Module(_))) =>
            {
                Err(Error::Unsupported {
                    offset: 0,
                    opcode: "nested module checkpoint",
                })
            }
            Function::Drain => {
                self.next = Some(Step::Drain);
                Ok(())
            }
            Function::Print => unreachable!(),
        }
    }

    fn run_job(&mut self, realm: &Rc<Realm>, job: Job) -> Result<(), Error> {
        let origin = match &job {
            Job::Thenable { target, .. } | Job::Reaction(target) => {
                realm.intrinsic_global(target.object()?).unwrap_or(0)
            }
            Job::Import(..) | Job::Publish(..) => 0,
        };
        realm.enter_global(origin);
        let source = match job {
            Job::Thenable {
                target,
                object,
                then,
            } => {
                // Invoke even an intrinsic then. An adopted promise can
                // have an observable species constructor at job time.
                return self.executor(realm, target, then, object);
            }
            Job::Import(key, promise) => return self.request_module(realm, key, promise),
            Job::Publish(target, result) => {
                return self.complete(realm, After::Handler(target), result);
            }
            Job::Reaction(source) => source,
        };
        let (reaction, rejected, value) = realm.take_reaction(&source)?;
        match reaction {
            Reaction::GeneratorReturn(iterator) => {
                let outcome = if rejected { Err(value) } else { Ok(value) };
                self.next = Some(Step::Pump(realm.promise_value(iterator)?, Some(outcome)));
                Ok(())
            }
            Reaction::Module(id) => {
                self.module_complete(realm, id, if rejected { Err(value) } else { Ok(value) })
            }
            Reaction::Await(frame) => {
                let outcome = if rejected { Err(value) } else { Ok(value) };
                self.next = Some(Step::Resume(frame, outcome));
                Ok(())
            }
            Reaction::Forward(target) => {
                self.settle(realm, realm.promise_value(target)?, rejected, value)
            }
            Reaction::Then {
                target,
                pair,
                fulfilled,
                rejected: on_error,
                ..
            } => {
                let callback = if rejected { on_error } else { fulfilled };
                let after = match pair {
                    Some([resolve, reject]) => After::Chaining(Chaining::Dispatch(
                        realm.promise_value(resolve)?,
                        realm.promise_value(reject)?,
                    )),
                    None => After::Handler(realm.promise_value(target)?),
                };
                if callback == Value::UNDEFINED {
                    return self.complete(
                        realm,
                        after,
                        if rejected { Err(value) } else { Ok(value) },
                    );
                }
                self.call(
                    realm.promise_value(callback)?,
                    UNDEFINED,
                    vec![value],
                    after,
                );
                Ok(())
            }
            Reaction::Finally { target, callback } => {
                let original = if rejected { Err(value) } else { Ok(value) };
                self.call(
                    realm.promise_value(callback)?,
                    UNDEFINED,
                    vec![],
                    After::Finally {
                        target: realm.promise_value(target)?,
                        original,
                    },
                );
                Ok(())
            }
            Reaction::Restore {
                target,
                result,
                rejected: original_error,
            } => {
                if rejected {
                    self.settle(realm, realm.promise_value(target)?, true, value)
                } else {
                    let value = realm.promise_value(result)?;
                    let original = if original_error {
                        Err(value)
                    } else {
                        Ok(value)
                    };
                    self.complete(
                        realm,
                        After::Handler(realm.promise_value(target)?),
                        original,
                    )
                }
            }
        }
    }

    fn complete(&mut self, realm: &Rc<Realm>, after: After, result: Outcome) -> Result<(), Error> {
        match after {
            After::Pump(iterator) => {
                self.next = Some(Step::Pump(iterator, None));
                Ok(())
            }
            After::AwaitReturn(iterator) => match result {
                Ok(source) => {
                    self.attach(
                        realm,
                        source,
                        Reaction::GeneratorReturn(iterator.object()?.identity()),
                    )?;
                    self.finish(Ok(UNDEFINED));
                    Ok(())
                }
                Err(reason) => {
                    self.next = Some(Step::Pump(iterator, Some(Err(reason))));
                    Ok(())
                }
            },
            After::Chaining(action) => self.chaining(realm, action, result),
            After::Module(id) => self.module_return(realm, id, result),
            After::Constructor { source, action } => {
                self.use_constructor(realm, source, action, result)
            }
            After::Iterate(walk, phase) => walk.resume(self, realm, phase, result),
            After::Capability(executor, purpose) => {
                self.constructed(realm, executor, purpose, result)
            }
            After::RejectOnError(reject) => {
                if let Err(reason) = result {
                    self.call(reject, UNDEFINED, vec![reason], After::Return(UNDEFINED));
                } else {
                    self.finish(Ok(UNDEFINED));
                }
                Ok(())
            }
            After::Try(receiver) => {
                let (method, value) = match result {
                    Ok(value) => (Function::Resolve, value),
                    Err(reason) => (Function::Reject, reason),
                };
                self.intrinsic(realm, method, receiver, &[value], false)
            }
            After::RestoreGlobal(global) => {
                realm.enter_global(global);
                self.finish(result);
                Ok(())
            }
            After::Job => Ok(()),
            After::Drain => {
                self.next = Some(Step::Drain);
                Ok(())
            }
            After::Return(value) => {
                self.finish(result.map(|_| value));
                Ok(())
            }
            After::Executor { target, called } => {
                if let Err(reason) = result
                    && !called.replace(true)
                {
                    return self.settle(realm, target, true, reason);
                }
                self.finish(Ok(UNDEFINED));
                Ok(())
            }
            After::Getter {
                target,
                object,
                original,
            } => match result {
                Ok(then) => self.then_value(realm, target, object, then, original),
                Err(reason) => self.settle(realm, target, true, reason),
            },
            After::Handler(target) => match result {
                Ok(value) => self.resolve(realm, target, value),
                Err(reason) => self.settle(realm, target, true, reason),
            },
            After::Finally { target, original } => {
                let value = match result {
                    Ok(v) => v,
                    Err(reason) => return self.settle(realm, target, true, reason),
                };
                self.get_then(realm, target, value, Some(original))
            }
            After::Script => unreachable!(),
        }
    }
}

impl<'a, B: ScriptHost> Stack<'a, B> {
    pub(super) fn step(
        &mut self,
        functions: &[Code<'a, B>],
        script_source: &[u16],
        realm: &Rc<Realm>,
        available: &mut usize,
        print: impl FnOnce(&[R]) -> Result<R, Error>,
    ) -> Result<(), Error> {
        let Some(step) = self.tasks.next.take() else {
            // Start a FIFO batch of host requests after the current JS
            // reactions drain. A request made by a body joins the next batch.
            if self.tasks.queue.is_empty() {
                std::mem::swap(&mut self.tasks.queue, &mut self.tasks.imports);
            }
            self.tasks.after.push(After::Job);
            let Some(job) = self.tasks.queue.pop_front() else {
                // A task of the event loop starts once the microtasks and the
                // requests of modules have drained, and drains them in turn
                // before the next one.
                let task = self.tasks.wasm.pop_front().ok_or(Error::Heap)?;
                let (promise, outcome) = task.run()?;
                return self.tasks.complete(realm, After::Handler(promise), outcome);
            };
            return self.tasks.run_job(realm, job);
        };
        match step {
            Step::Pump(iterator, resumed) => {
                self.pump_generator(iterator, resumed, realm, available)
            }
            Step::CompleteRequest(iterator, outcome) => {
                self.tasks.complete_request(realm, iterator, outcome)
            }
            Step::Nullish(word) => {
                // Only fetch the expression when formatting an exception.
                // The suspended caller can be an eval activation.
                let value = R::Scalar(word);
                let mut message = format!("{value} is not an object");
                if let Some(caller) = self.last_mut() {
                    let source = match &caller.block {
                        Code::Script(_) => script_source,
                        Code::Eval(unit) => unit.1.as_ref(),
                    };
                    if let Some(&(start, end)) =
                        caller.block.expression_spans.get(&caller.call_site)
                        && let Some(text) = source.get(start..end)
                    {
                        message.push_str(&format!(
                            " (evaluating '{}')",
                            String::from_utf16_lossy(text)
                        ));
                    }
                }
                self.tasks
                    .finish(Err(realm.exception("TypeError", R::text(&message))?));
                Ok(())
            }
            Step::Resume(frame, outcome) => {
                self.live.push(frame);
                let active = self.last_mut().ok_or(Error::Heap)?;
                realm.enter_global(active.global);
                if let Some(iterator) = &active.generator {
                    iterator
                        .object()?
                        .set_generator_state(GeneratorState::Executing);
                }
                let offset = active.call_site;
                let Destination::Register(dst) = active.dst else {
                    return Err(Error::Heap);
                };
                match outcome {
                    Ok(value) => active.frame().0.write(dst, value),
                    Err(reason) => {
                        // Re-enter the handler table at the original await,
                        // including pending completions inside finally.
                        self.raise(available, offset, reason)?;
                        Ok(())
                    }
                }
            }
            Step::Drain => {
                if let Some(job) = self.tasks.queue.pop_front() {
                    self.tasks.after.push(After::Drain);
                    self.tasks.run_job(realm, job)
                } else {
                    realm.clear_kept_objects()?;
                    self.tasks.finish(Ok(UNDEFINED));
                    Ok(())
                }
            }
            Step::Complete(outcome) => {
                let after = self.tasks.after.pop().ok_or(Error::Heap)?;
                if let After::Script = after {
                    let caller = self.last_mut().ok_or(Error::Heap)?;
                    realm.enter_global(caller.global);
                    let offset = caller.call_site;
                    match outcome {
                        Ok(v) => caller.receive(v, realm)?,
                        Err(value) => {
                            self.raise(available, offset, value)?;
                        }
                    }
                    Ok(())
                } else {
                    self.tasks.complete(realm, after, outcome)
                }
            }
            Step::Call {
                function,
                receiver,
                args,
                construct,
            } => {
                // Bound and dynamically compiling jobs re-enter VM dispatch even
                // when the original script frame has already returned.
                let object = function.object()?;
                let needs_forwarding = object.needs_call_forwarding();
                let owner = if let Some(info) = object.callback_info() {
                    self.frame(info.parent.frame).global
                } else {
                    realm
                        .intrinsic_global(object)
                        .unwrap_or(realm.current_global())
                };
                if owner != realm.current_global() {
                    self.tasks
                        .after
                        .push(After::RestoreGlobal(realm.current_global()));
                    realm.enter_global(owner);
                }
                if let Some(kind) = object.promise_function() {
                    if !construct && matches!(kind, Function::Print) {
                        self.tasks.finish(Ok(print(&args)?));
                        return Ok(());
                    }
                    return self
                        .tasks
                        .intrinsic(realm, kind, receiver, &args, construct);
                }
                let (receiver, args, construct, forward) = if needs_forwarding {
                    let mut forwarded = Vec::with_capacity(args.len() + 1);
                    forwarded.push(receiver);
                    forwarded.extend(args);
                    (
                        function.clone(),
                        forwarded,
                        false,
                        Some(BuiltinFrame::ForwardBound { construct }),
                    )
                } else {
                    (receiver, args, construct, None)
                };
                let (block, parent) = if let Some(method) = forward {
                    (builtin_code(&mut self.builtins, method)?, None)
                } else if let Some(info) = object.callback_info() {
                    (
                        functions.get(info.index).ok_or(Error::Heap)?.clone(),
                        Some(info.parent),
                    )
                } else if !construct
                    && let Some(method) = BuiltinFrame::for_call(object, &args, None)
                {
                    // A job can run after the outermost script returned.
                    // Builtin frames capture no script lexical environment.
                    (builtin_code(&mut self.builtins, method)?, None)
                } else {
                    let runtime = Runtime::new(realm);
                    let site = Site {
                        offset: 0,
                        text: &[],
                    };
                    let result = if let Some(method) = object.collection_function() {
                        runtime.call_collection_function(method, &receiver, &args, site)
                    } else if object.is_wasm_function() {
                        runtime.call_wasm_function(object, &args, site)
                    } else if !construct && let Some(builtin) = object.host_constructor() {
                        builtin.invoke(runtime, &function, &receiver, &args, CallKind::Call, site)
                    } else {
                        return Err(Error::Unsupported {
                            offset: 0,
                            opcode: "promise host callback",
                        });
                    };
                    // A call of `WebAssembly.compile` or `instantiate` leaves its
                    // task for the event loop.
                    if let Some(task) = realm.wasm_take_deferred()
                        && result.is_ok()
                    {
                        self.tasks.defer_wasm(task);
                    }
                    self.tasks.finish(match result {
                        Ok(value) => Ok(value),
                        Err(error) => Err(realm.builtin_exception(error)?),
                    });
                    return Ok(());
                };
                if !construct && let FunctionKind::ClassConstructor(name) = &block.kind {
                    return self.tasks.fail(
                        realm,
                        &format!(
                            "Cannot call a class constructor{} without |new|",
                            class_suffix(name.as_deref())
                        ),
                    );
                }
                let child = if self.live.len() > MAX_CALLS {
                    Err(Error::StackOverflow)
                } else {
                    Activation::new(block.clone(), &args, *available, parent)
                };
                let mut child = match child {
                    Ok(frame) => frame,
                    Err(Error::StackOverflow) => {
                        self.tasks.finish(Err(realm.exception(
                            "RangeError",
                            R::text("Maximum call stack size exceeded."),
                        )?));
                        return Ok(());
                    }
                    Err(e) => return Err(e),
                };
                *available -= child.registers.len();
                child.global = realm.current_global();
                child.job_callback = true;
                if matches!(block.kind, FunctionKind::Async { .. }) {
                    child.async_promise = Some(realm.new_promise()?);
                }
                child.registers[block.locals + CALLEE] = function;
                if construct {
                    return self.construct(child, receiver, functions, realm, available);
                }
                child.registers[block.locals + FIRST_ARGUMENT - 1] = receiver;
                self.push(child);
                Ok(())
            }
        }
    }
}
