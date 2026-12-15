// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The behavior of the
// shell's `setTimeout` (the callback check and its message, that only a number
// is a delay, and that each task is followed by a microtask drain) and `quit`
// (that it ignores its arguments and ends the run) is adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/jsc.cpp
//   Source/JavaScriptCore/runtime/DeferredWorkTimer.cpp
//
// jsc.cpp is available under the GNU Lesser General Public License, version 2
// or later. See COPYING.LIB in this repository.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2004-2025 Apple Inc. All rights reserved.
// Copyright (C) 2006 Bjoern Graf (bjoern.graf@gmail.com)
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//! Script checkpoints use VM frames and the instruction budget. Unlike the
//! stand-alone jobs module, queued handlers can capture live lexical frames.
//! Keep calls and completions iterative, including nested thenable getters.

mod async_generator;
mod atomic_wait;
mod capability;
mod combinators;
mod iteration;
mod modules;
mod rejections;
mod species;
use super::*;
use crate::handles::Value;
use crate::objects::promise::{Function, Reaction};
use RuntimeValue as R;
use capability::Purpose;
use iteration::{Iteration, Phase};
pub(super) use modules::Modules;
use species::{Chain, Chaining};
use std::{
    cell::Cell,
    cmp::{Ordering, Reverse},
    collections::{BinaryHeap, VecDeque},
    rc::Rc,
};

type Outcome = Result<R, R>;
const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

/// The most calls of the shell's `setTimeout` that may wait at once. A script
/// that queues more stops with a RangeError instead of growing without bound.
const MAX_TIMERS: usize = 1 << 18;

/// A call of the shell's `setTimeout` waiting for its turn of the event loop.
///
/// Time is virtual: nothing sleeps, and a callback takes no time. A timer is
/// due at the time of the task that queued it plus its delay in milliseconds,
/// and the timer that is due first runs first. Timers that are due at the same
/// time run in the order they were queued.
struct Timer {
    /// A NaN delay is the one the native event loop runs after every timer
    /// with a number for a delay, however large.
    late: bool,
    due: f64,
    sequence: u64,
    // Only used when racing a real-time atomic wait. Ordinary timers
    // retain their virtual clock and never need to sleep.
    wall_due: Option<std::time::Instant>,
    callback: R,
}

impl Timer {
    fn key(&self) -> (bool, f64, u64) {
        (self.late, self.due, self.sequence)
    }
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Timer {}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timer {
    fn cmp(&self, other: &Self) -> Ordering {
        let (late, due, sequence) = self.key();
        let (other_late, other_due, other_sequence) = other.key();
        late.cmp(&other_late)
            .then(due.total_cmp(&other_due))
            .then(sequence.cmp(&other_sequence))
    }
}

enum Job {
    Callback(R),
    Import(String, R),
    Publish(R, Outcome),
    Reaction(R),
    Thenable { target: R, object: R, then: R },
}

enum CallArgs {
    Empty,
    One(R),
    Many(Vec<R>),
}

impl CallArgs {
    fn from_vec(mut args: Vec<R>) -> Self {
        match args.len() {
            0 => Self::Empty,
            1 => Self::One(args.pop().expect("len == 1")),
            _ => Self::Many(args),
        }
    }

    fn as_slice(&self) -> &[R] {
        match self {
            Self::Empty => &[],
            Self::One(value) => core::slice::from_ref(value),
            Self::Many(values) => values.as_slice(),
        }
    }

    fn len(&self) -> usize {
        self.as_slice().len()
    }

    fn push_into(self, dst: &mut Vec<R>) {
        match self {
            Self::Empty => {}
            Self::One(value) => dst.push(value),
            Self::Many(values) => dst.extend(values),
        }
    }
}

enum Step {
    Pump(R, Option<Outcome>),
    CompleteRequest(R, Outcome),
    Nullish(Word),
    Resume(usize, Outcome),
    Call {
        function: R,
        receiver: R,
        args: CallArgs,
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
    Trap(Box<crate::interpreter::object::proxy::Trap>),
    Cleanup(R),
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
    /// `new Promise` while its new.target's `prototype` is read by a trap or
    /// a getter. The executor runs once the promise has that prototype.
    Construct {
        new_target: R,
        executor: R,
    },
    Callback,
    Job,
    /// A timer's callback, run by the event loop with nobody to catch it.
    Timer,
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
    /// An embedding owns checkpoint timing. Synchronous continuations
    /// still run immediately, including getters and promise executors.
    pub(super) manual: bool,
    // Handles live outside the machine. Weak registrations let a dropped
    // handle release its JS value without waiting for another request.
    pub(super) handles: Vec<std::rc::Weak<R>>,
    // Active embedded host calls whose HostCall structs are currently held
    // by the embedder. Keep their function, receiver and argument closures'
    // lexical environments alive across GC and frame reclamation until resumed.
    pub(super) suspended_hosts: Vec<Vec<R>>,
    pub(super) free_host_roots: Vec<Vec<R>>,
    pub(super) modules: Option<Box<Modules>>,
    pub(super) loading: Option<(String, R)>,
    pub(super) installing: Option<(String, R)>,
    // Only bounded module handles reserve future work. Ordinary scripts
    // and one-shot graphs retain their existing checkpoint semantics.
    pub(super) job_limit: Option<usize>,
    pub(super) tracker: Option<Box<rejections::Tracker>>,
    pub(super) gates: std::collections::HashMap<String, R>,
    queue: VecDeque<Job>,
    imports: VecDeque<Job>,
    /// The calls of `WebAssembly.compile` and `instantiate` whose tasks have
    /// yet to run, each a turn of the event loop of its own.
    wasm: VecDeque<Box<DeferredWasm>>,
    waits: Vec<crate::interpreter::object::AsyncWait>,
    /// The calls of `setTimeout` whose callbacks have yet to run, the one
    /// that is due first on top.
    timers: BinaryHeap<Reverse<Timer>>,
    /// The time of the timer that ran last, in milliseconds.
    clock: f64,
    timer_count: u64,
    /// A timer or an explicitly enqueued callback threw to the host.
    pub(super) uncaught: Option<R>,
    /// The script called `quit`. The run ends before anything else runs.
    pub(super) quit: bool,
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
    pub(super) fn charge_job(&mut self) {
        if let Some(left) = &mut self.job_limit {
            *left = left.saturating_sub(1);
        }
    }

    pub(super) fn over_limit(&self) -> bool {
        self.job_limit.is_some_and(|left| {
            self.queue.len()
                + self.imports.len()
                + self.wasm.len()
                + self.waits.len()
                + self.timers.len()
                > left
        })
    }

    pub(super) fn publish_input(&mut self, target: R, result: Outcome) {
        self.queue.push_back(Job::Publish(target, result));
    }

    pub(super) fn enqueue_microtask(&mut self, callback: R) {
        self.queue.push_back(Job::Callback(callback));
    }

    pub(super) fn pending_microtasks(&self) -> usize {
        self.queue.len()
    }

    pub(super) fn push_host_roots(&mut self, function: R, receiver: R, args: &[R]) {
        let mut roots = self.free_host_roots.pop().unwrap_or_default();
        roots.clear();
        roots.reserve(args.len() + 2);
        roots.push(function);
        roots.push(receiver);
        roots.extend(args.iter().cloned());
        self.suspended_hosts.push(roots);
    }

    pub(super) fn pop_host_roots(&mut self) {
        if let Some(mut roots) = self.suspended_hosts.pop() {
            // Clear immediately so no GC roots are ever retained in the pool.
            roots.clear();
            if roots.capacity() <= 32 && self.free_host_roots.len() < 8 {
                self.free_host_roots.push(roots);
            }
        }
    }

    /// A terminated invocation must never supply the continuation for a
    /// subsequent request. In manual mode retain jobs not yet admitted.
    pub(super) fn abort_request(&mut self) {
        self.next = None;
        self.after.clear();
        self.suspended_hosts.clear();
        self.loading = None;
        self.installing = None;
        self.uncaught = None;
        if !self.manual {
            self.abandon();
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.next.is_some() || self.loading.is_some()
    }
    pub(super) fn idle(&self) -> bool {
        !self.busy()
            && self.queue.is_empty()
            && self.imports.is_empty()
            && self.wasm.is_empty()
            && self.timers.is_empty()
            && self.waits.is_empty()
    }

    /// Forget the work that waits for a turn of the event loop: after an
    /// uncaught exception the shell runs no timer, though a microtask
    /// checkpoint still drains the jobs that are queued.
    pub(super) fn drop_timers(&mut self) {
        self.waits.clear();
        self.timers.clear();
    }

    /// An uncaught exception of a timer ends the shell at once: no job, task
    /// or timer runs after it.
    pub(super) fn abandon(&mut self) {
        self.queue.clear();
        self.imports.clear();
        self.wasm.clear();
        self.drop_timers();
    }

    pub(super) fn trace(&mut self, trace: &mut ClosureTrace<'_>, frames: &mut Vec<usize>) {
        let mut mark = |v: &R| trace.register(v);
        self.handles.retain(|handle| {
            if let Some(value) = handle.upgrade() {
                mark(&value);
                true
            } else {
                false
            }
        });
        for roots in &self.suspended_hosts {
            roots.iter().for_each(&mut mark);
        }
        if let Some(tracker) = &self.tracker {
            tracker.trace(&mut mark);
        }
        self.gates.values().for_each(&mut mark);
        if let Some(graph) = &self.modules {
            graph.trace(&mut mark);
        }
        for (_, target) in self.loading.iter().chain(&self.installing) {
            mark(target);
        }
        for wait in &self.waits {
            mark(&wait.promise);
        }
        self.wasm.iter().for_each(|task| task.trace(&mut mark));
        for Reverse(timer) in &self.timers {
            mark(&timer.callback);
        }
        if let Some(value) = &self.uncaught {
            mark(value);
        }
        for job in self.queue.iter().chain(&self.imports) {
            match job {
                Job::Import(_, target) => mark(target),
                Job::Publish(target, Ok(value) | Err(value)) => {
                    mark(target);
                    mark(value);
                }
                Job::Callback(source) | Job::Reaction(source) => mark(source),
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
                After::Cleanup(v)
                | After::Pump(v)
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
                After::Construct {
                    new_target,
                    executor,
                } => {
                    mark(new_target);
                    mark(executor);
                }
                After::Trap(_)
                | After::RestoreGlobal(_)
                | After::Module(_)
                | After::Script
                | After::Callback
                | After::Job
                | After::Timer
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
                args.as_slice().iter().for_each(mark)
            }
            Some(Step::Complete(Ok(value) | Err(value))) => mark(value),
            _ => {}
        }
        for after in &self.after {
            if let After::Trap(trap) = after {
                trap.trace(trace);
            }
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
            args: CallArgs::from_vec(args),
            construct,
        });
    }

    fn call(&mut self, function: R, receiver: R, args: Vec<R>, after: After) {
        self.after.push(after);
        self.next = Some(Step::Call {
            function,
            receiver,
            args: CallArgs::from_vec(args),
            construct: false,
        });
    }

    fn call_empty(&mut self, function: R, receiver: R, after: After) {
        self.after.push(after);
        self.next = Some(Step::Call {
            function,
            receiver,
            args: CallArgs::Empty,
            construct: false,
        });
    }

    fn call_one(&mut self, function: R, receiver: R, arg: R, after: After) {
        self.after.push(after);
        self.next = Some(Step::Call {
            function,
            receiver,
            args: CallArgs::One(arg),
            construct: false,
        });
    }

    fn call_accessor(&mut self, call: crate::interpreter::AccessorCall, after: Option<After>) {
        if let Some(after) = after {
            self.after.push(after);
        }
        let construct = call.proxy.as_ref().is_some_and(|t| t.forwards_construct());
        let args = match &call.proxy {
            Some(trap) => CallArgs::from_vec(trap.arguments()),
            None => match call.argument {
                Some(arg) => CallArgs::One(arg),
                None => CallArgs::Empty,
            },
        };
        if let Some(trap) = call.proxy {
            self.after.push(After::Trap(trap));
        }
        self.next = Some(Step::Call {
            function: R::Object(call.function),
            receiver: call.receiver,
            args,
            construct,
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
        self.resolve_slot(realm, target, rejected, result)?;
        self.finish(Ok(UNDEFINED));
        Ok(())
    }

    fn resolve_slot(
        &mut self,
        realm: &Rc<Realm>,
        target: R,
        rejected: bool,
        result: R,
    ) -> Result<(), Error> {
        let (n, notify) = realm.settle(&target, rejected, result)?;
        if notify && let Some(tracker) = &mut self.tracker {
            tracker.reject(&target)?;
        }
        self.queue
            .extend((0..n).map(|_| Job::Reaction(target.clone())));
        Ok(())
    }

    fn attach(&mut self, realm: &Realm, source: R, reaction: Reaction) -> Result<(), Error> {
        let (ready, handled) = realm.attach(&source, reaction)?;
        if handled && let Some(tracker) = &mut self.tracker {
            tracker.handle(&source)?;
        }
        if ready {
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

    /// Leaves the Wasm frame `frame` to await `value`, and returns `outer`
    /// to its caller. A promise is subscribed to directly, as the engine
    /// does; anything else resolves a new one.
    pub(super) fn suspend_wasm(
        &mut self,
        realm: &Rc<Realm>,
        frame: usize,
        value: R,
        outer: R,
    ) -> Result<(), Error> {
        if value.object().is_ok_and(|o| o.is_promise()) {
            self.attach(realm, value, Reaction::Await(frame))?;
            self.finish(Ok(outer));
            return Ok(());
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
    // synchronously. A user getter or proxy trap may run script or throw here.
    fn constructor(
        &mut self,
        realm: &Rc<Realm>,
        source: R,
        action: ConstructorUse,
    ) -> Result<(), Error> {
        let result = realm.read_property(&source, &R::text("constructor"));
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
            Err(Error::Property) => self.complete(realm, after, Err(realm.property_error()?)),
            Err(Error::Accessor(call)) => {
                self.call_accessor(*call, Some(after));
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
        let R::Object(_) = &value else {
            return self.then_value(realm, target, value, UNDEFINED, original);
        };
        match realm.read_property(&value, &R::text("then")) {
            Ok(then) => self.then_value(realm, target, value, then, original),
            Err(Error::Accessor(call)) => {
                self.call_accessor(
                    *call,
                    Some(After::Getter {
                        target,
                        object: value,
                        original,
                    }),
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
                if let Some(read) = realm.promise_prototype_read(&receiver) {
                    let after = After::Construct {
                        new_target: receiver,
                        executor: first,
                    };
                    return self.read_property(realm, read, after);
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
            Function::Drain if self.job_limit.is_some() => Err(Error::Unsupported {
                offset: 0,
                opcode: "nested module checkpoint",
            }),
            Function::Drain => {
                self.next = Some(Step::Drain);
                Ok(())
            }
            Function::Quit => {
                self.quit = true;
                self.finish(Ok(UNDEFINED));
                Ok(())
            }
            Function::SetTimeout => {
                if !first.object().is_ok_and(|o| o.is_js_function()) {
                    return self.fail(realm, "First argument is not a JS function");
                }
                self.set_timeout(realm, first, argument(args, 1))
            }
            Function::Print => unreachable!(),
        }
    }

    /// `setTimeout(callback, delay)`: only a number is a delay, and any other
    /// value is none. A negative delay is none either. A delay that is not
    /// a number at all (NaN) runs after the timers that have one. Infinity
    /// never comes due.
    fn set_timeout(&mut self, realm: &Rc<Realm>, callback: R, delay: R) -> Result<(), Error> {
        let milliseconds = match delay {
            R::Scalar(word) => word.as_number().unwrap_or(0.0),
            _ => 0.0,
        };
        let late = milliseconds.is_nan();
        let due = self.clock + milliseconds.max(0.0);
        if due.is_finite() || late {
            if self.timers.len() >= MAX_TIMERS {
                return self.finish_error(realm, "RangeError", "Too many pending timers");
            }
            self.timer_count += 1;
            self.timers.push(Reverse(Timer {
                late,
                due: if late { 0.0 } else { due },
                sequence: self.timer_count,
                wall_due: (!late)
                    .then(|| crate::interpreter::object::wait_deadline(milliseconds.max(0.0)))
                    .flatten(),
                callback,
            }));
        }
        self.finish(Ok(UNDEFINED));
        Ok(())
    }

    fn finish_error(
        &mut self,
        realm: &Rc<Realm>,
        name: &'static str,
        message: &str,
    ) -> Result<(), Error> {
        self.finish(Err(realm.exception(name, R::text(message))?));
        Ok(())
    }

    fn run_job(&mut self, realm: &Rc<Realm>, job: Job) -> Result<(), Error> {
        if crate::observability::is_jobs_enabled() {
            let kind = match &job {
                Job::Callback(_) => "callback",
                Job::Import(_, _) => "import",
                Job::Publish(_, _) => "publish",
                Job::Reaction(_) => "reaction",
                Job::Thenable { .. } => "thenable",
            };
            crate::observability::emit(crate::observability::Event::Job {
                kind,
                queue_depth: self.queue.len(),
            });
        }
        let origin = match &job {
            Job::Thenable { target, .. } | Job::Reaction(target) => {
                realm.intrinsic_global(target.object()?).unwrap_or(0)
            }
            Job::Callback(..) | Job::Import(..) | Job::Publish(..) => 0,
        };
        realm.enter_global(origin);
        let source = match job {
            Job::Callback(function) => {
                self.next = Some(Step::Call {
                    function,
                    receiver: UNDEFINED,
                    args: CallArgs::Empty,
                    construct: false,
                });
                return Ok(());
            }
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
                self.call_one(realm.promise_value(callback)?, UNDEFINED, value, after);
                Ok(())
            }
            Reaction::Finally { target, callback } => {
                let original = if rejected { Err(value) } else { Ok(value) };
                self.call_empty(
                    realm.promise_value(callback)?,
                    UNDEFINED,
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

    // A cleanup is a host task. Keep the registry rooted across each
    // callback and only select the next holding after a normal return.
    pub(super) fn cleanup(&mut self, realm: &Rc<Realm>, registry: R) -> Result<(), Error> {
        if let Some((function, holding)) = realm.take_finalizer(&registry)? {
            // The pinned shell calls the callback with itself as this.
            self.call_one(
                function.clone(),
                function,
                holding,
                After::Cleanup(registry),
            );
        }
        Ok(())
    }

    fn complete(&mut self, realm: &Rc<Realm>, after: After, result: Outcome) -> Result<(), Error> {
        match after {
            After::Construct {
                new_target,
                executor,
            } => {
                let made = result.map(|read| realm.promise_from_prototype(read, &new_target));
                match made {
                    Ok(Ok(target)) => {
                        self.after.push(After::Return(target.clone()));
                        self.executor(realm, target, executor, UNDEFINED)
                    }
                    Ok(Err(Error::Property)) => {
                        self.finish(Err(realm.property_error()?));
                        Ok(())
                    }
                    Ok(Err(error)) => Err(error),
                    Err(reason) => {
                        self.finish(Err(reason));
                        Ok(())
                    }
                }
            }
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
                    self.call_one(reject, UNDEFINED, reason, After::Return(UNDEFINED));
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
            After::Cleanup(registry) => {
                result.map_err(|value| Error::Thrown { offset: 0, value })?;
                self.cleanup(realm, registry)
            }
            After::Job => Ok(()),
            After::Callback => {
                // A queueMicrotask exception belongs to the host. It does
                // not reject a synthetic promise.
                self.uncaught = result.err();
                Ok(())
            }
            After::Timer => {
                if let Err(reason) = result {
                    self.uncaught = Some(reason);
                }
                self.finish(Ok(UNDEFINED));
                Ok(())
            }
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
            After::Script | After::Trap(_) => unreachable!(),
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
            // Hot path: drain queued microtasks before checking empty-queue host turns.
            if let Some(job) = self.tasks.queue.pop_front() {
                self.tasks.after.push(if matches!(job, Job::Callback(_)) {
                    After::Callback
                } else {
                    After::Job
                });
                return self.tasks.run_job(realm, job);
            }
            // Start a FIFO batch of host requests after the current JS
            // reactions drain. A request made by a body joins the next batch.
            if !self.tasks.imports.is_empty() {
                std::mem::swap(&mut self.tasks.queue, &mut self.tasks.imports);
                if let Some(job) = self.tasks.queue.pop_front() {
                    self.tasks.after.push(if matches!(job, Job::Callback(_)) {
                        After::Callback
                    } else {
                        After::Job
                    });
                    return self.tasks.run_job(realm, job);
                }
            }
            // Ready cleanup jobs precede timers, even zero-delay timers
            // registered before the collection. Already-notified waitAsync
            // completions signaled before the collection retain FIFO order
            // ahead of that cleanup turn.
            if self.tasks.wasm.is_empty()
                && let Some(cutoff) = realm.registry_ready_serial()?
            {
                if !self.tasks.waits.is_empty()
                    && self.tasks.deliver_ready_wait_before(realm, cutoff)?
                {
                    return Ok(());
                }
                if let Some(registry) = realm.next_registry()? {
                    realm.clear_kept_objects()?;
                    return self.tasks.cleanup(realm, registry);
                }
            }
            // An atomic wakeup is a host turn, not a microtask. Each
            // settlement gets a checkpoint before the next wakeup.
            if self.tasks.wasm.is_empty()
                && !self.tasks.waits.is_empty()
                && self.tasks.wait_turn(realm)?
            {
                return Ok(());
            }
            self.tasks.after.push(After::Job);
            // A task of the event loop starts once the microtasks and the
            // requests of modules have drained, and drains them in turn
            // before the next one.
            realm.clear_kept_objects()?;
            if let Some(task) = self.tasks.wasm.pop_front() {
                let (promise, outcome) = task.run()?;
                if let Some(work) = realm.take_wasm_work()
                    && outcome.is_ok()
                {
                    let code = builtin_code(&mut self.builtins, BuiltinFrame::WasmDrive)?;
                    let mut child = Activation::new_pooled(
                        &mut self.free_registers,
                        code,
                        &[],
                        *available,
                        None,
                    )?;
                    *available -= child.registers.len();
                    child.global = work.global();
                    child.wasm = Some(work);
                    child.job_callback = true;
                    self.tasks.after.push(After::Handler(promise));
                    self.push(child);
                    return Ok(());
                }
                return self.tasks.complete(realm, After::Handler(promise), outcome);
            }
            // The timer that is due first runs next, and the clock moves
            // to its time with no wait.
            let Reverse(timer) = self.tasks.timers.pop().ok_or(Error::Heap)?;
            if !timer.late {
                self.tasks.clock = self.tasks.clock.max(timer.due);
            }
            self.tasks.after.push(After::Timer);
            self.tasks.next = Some(Step::Call {
                function: timer.callback,
                receiver: UNDEFINED,
                args: CallArgs::Empty,
                construct: false,
            });
            return Ok(());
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
                        Code::Script(_) | Code::Owned(_) => script_source,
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
                let dst = match active.dst {
                    Destination::Register(dst) => Some(dst),
                    // A Wasm drive frame takes its input as it does a
                    // return value.
                    Destination::Wasm => None,
                    _ => return Err(Error::Heap),
                };
                match outcome {
                    Ok(value) => match dst {
                        Some(dst) => active.frame().0.write(dst, value),
                        None => active.receive(value, realm),
                    },
                    Err(reason) => {
                        // Re-enter the handler table at the original await,
                        // including pending completions inside finally.
                        self.raise(available, offset, reason)?;
                        Ok(())
                    }
                }
            }
            Step::Drain => {
                // The engine loads a pending import while it drains: the
                // requests made so far run as a batch once the jobs before
                // them are done, and what they queue is drained too.
                if self.tasks.queue.is_empty() && !self.tasks.imports.is_empty() {
                    std::mem::swap(&mut self.tasks.queue, &mut self.tasks.imports);
                }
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
                } else if let After::Trap(trap) = after {
                    match outcome {
                        Ok(value) => match trap.finish(value, &mut self.budget, 0) {
                            Ok(outcome) => self.tasks.finish(outcome),
                            Err(Error::Accessor(call)) => self.tasks.call_accessor(*call, None),
                            Err(Error::Property) => {
                                self.tasks.finish(Err(realm.property_error()?));
                            }
                            Err(Error::Thrown { value, .. }) => self.tasks.finish(Err(value)),
                            Err(error) => return Err(error),
                        },
                        Err(reason) => self.tasks.finish(Err(reason)),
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
                // Cleanup callbacks, Promise reactions, traps and constructors
                // may be proxies with apply/construct traps.
                let needs_forwarding = object.needs_call_forwarding()
                    || object.is_proxy()
                    || object.is_wasm_function()
                    || matches!(
                        object.host_constructor(),
                        Some(HostConstructor::Wasm(
                            super::super::object::WasmFunction::Instantiate
                        ))
                    )
                    || matches!(
                        self.tasks.after.last(),
                        Some(After::Cleanup(_) | After::Callback)
                    );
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
                let mut print_frame = None;
                if let Some(kind) = object.promise_function() {
                    if !construct && matches!(kind, Function::Print) {
                        // A typed array with a hook of its own converts in a frame
                        // of the script, which prints the converted arguments.
                        print_frame = BuiltinFrame::print(args.as_slice())?;
                    }
                    if !construct && matches!(kind, Function::Print) && print_frame.is_none() {
                        // A conversion can throw while formatting a shell argument.
                        // Pass that exception to the caller or promise reaction.
                        self.tasks.finish(match print(args.as_slice()) {
                            Ok(value) => Ok(value),
                            Err(error) => Err(realm.builtin_exception(error)?),
                        });
                        return Ok(());
                    }
                    if print_frame.is_none() {
                        return self.tasks.intrinsic(
                            realm,
                            kind,
                            receiver,
                            args.as_slice(),
                            construct,
                        );
                    }
                }
                let (receiver, args, construct, forward) = if needs_forwarding {
                    let mut forwarded = Vec::with_capacity(args.len() + 1);
                    forwarded.push(receiver);
                    args.push_into(&mut forwarded);
                    (
                        function.clone(),
                        CallArgs::Many(forwarded),
                        false,
                        Some(BuiltinFrame::ForwardBound { construct }),
                    )
                } else {
                    (receiver, args, construct, None)
                };
                let arg_slice = args.as_slice();
                let mut callback_index = None;
                let (block, parent) = if let Some(method) = forward {
                    (builtin_code(&mut self.builtins, method)?, None)
                } else if let Some(info) = object.callback_info() {
                    callback_index = Some(info.index);
                    (
                        functions.get(info.index).ok_or(Error::Heap)?.clone(),
                        Some(info.parent),
                    )
                } else if let Some(method) = print_frame {
                    (builtin_code(&mut self.builtins, method)?, None)
                } else if !construct
                    && let Some(method) = BuiltinFrame::for_call(object, arg_slice, None)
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
                        runtime.call_collection_function(method, &receiver, arg_slice, site, || {
                            self.reflected_caller(&receiver, realm)
                        })
                    } else if !construct && object.is_revoker() {
                        object.revoke().map(|()| UNDEFINED)
                    } else if !construct && let Some(builtin) = object.host_constructor() {
                        builtin.invoke(
                            runtime,
                            &function,
                            &receiver,
                            arg_slice,
                            CallKind::Call,
                            site,
                        )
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
                    Activation::new_pooled(
                        &mut self.free_registers,
                        block.clone(),
                        arg_slice,
                        *available,
                        parent,
                    )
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
                if !construct
                    && let Some(index) = callback_index
                    && matches!(child.block, Code::Script(_))
                {
                    child.block_id = Some(Some(index));
                }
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
