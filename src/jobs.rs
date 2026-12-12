// SPDX-License-Identifier: BSD-3-Clause
//! Microtask queue and promise reaction state machine.
//!
//! This module adapts the pure scheduling and reaction machinery of WebKit's
//! `MicrotaskQueue`, `JSPromise`, and `JSPromiseReaction` to safe Rust. Jobs
//! and callbacks are owned Rust values, so no JavaScript VM, garbage
//! collector, cell storage, or C++ interop is involved.
//!
//! The behavior reproduced here is the observable ordering of the reference:
//!
//! - Jobs are appended to the back of a single FIFO queue. A job that appends
//!   another job re-enters the queue immediately; the appended job runs after
//!   every job that was already queued.
//! - Draining is explicit. [`MicrotaskQueue::perform_checkpoint`] drains the
//!   queue and then reports rejections that are still unhandled; nothing runs
//!   implicitly at the end of [`MicrotaskQueue::enqueue`].
//! - A pending promise stores its reactions in registration order. Settling it
//!   queues one reaction job per reaction, in that order, matching the list
//!   reversal that `JSPromise::triggerPromiseReactions` performs.
//! - `resolve`, `reject`, and `fulfill` are guarded by the first-resolving
//!   function flag. Later calls are ignored. The guarded entry points are the
//!   ones exposed to resolving functions; internal reaction jobs settle the
//!   resulting promise directly, as in `JSPromise`.
//! - Resolving a promise with another native promise queues a thenable job.
//!   The job takes the same fast path as
//!   `runPromiseResolveThenableJobFast`: a fulfilled source queues a
//!   resolve-without-handler job, while a pending or rejected source installs
//!   an internal reaction.
//! - A rejected promise whose `isHandled` flag is clear reports `Reject` to the
//!   rejection tracker and joins the about-to-be-notified list. At checkpoint
//!   exhaustion the unhandled-rejection callback observes every entry that is
//!   still unhandled. Attaching a reaction to such a promise later reports
//!   `Handle`, which is the "later handling" transition performed by
//!   `performPromiseThen`.
//! - A configurable [`JobBudget`] bounds one checkpoint. When the budget is
//!   exhausted the remaining jobs stay queued in FIFO order for the next
//!   checkpoint.
//!
//! Deliberate limits:
//!
//! - [`Value`] is an owned Rust value. Arbitrary JavaScript objects, getters,
//!   custom `then` methods, species constructors, and custom promise
//!   capabilities are not modeled. Only a native [`Promise`] participates in
//!   promise-to-promise assimilation.
//! - JSC stores one inline reaction, slim reactions, or full reactions
//!   depending on the shape of the `then` call. This port stores one
//!   [`Reaction`] per call. The queued job order is the same.
//! - A nested checkpoint is ignored and reported through
//!   [`CheckpointReport::already_performing`] instead of recursively draining.
//!   Hosts call checkpoints from the event loop, not from a running job.
//! - The job budget is an addition for embedders. JSC relies on termination
//!   and the host event loop rather than a microtask count.
//! - There are no threads. [`std::rc::Rc`] and [`std::cell::RefCell`] keep the
//!   model single-threaded and free of `unsafe`.
//!
//! Adapted from:
//! - `Source/JavaScriptCore/runtime/MicrotaskQueue.h`
//! - `Source/JavaScriptCore/runtime/MicrotaskQueue.cpp`
//! - `Source/JavaScriptCore/runtime/MicrotaskQueueInlines.h`
//! - `Source/JavaScriptCore/runtime/Microtask.h`
//! - `Source/JavaScriptCore/runtime/JSPromise.h`
//! - `Source/JavaScriptCore/runtime/JSPromise.cpp`
//! - `Source/JavaScriptCore/runtime/JSPromiseReaction.h`
//! - `Source/JavaScriptCore/runtime/JSPromiseReaction.cpp`
//! - `Source/JavaScriptCore/runtime/JSMicrotask.cpp`
//! - `Source/JavaScriptCore/runtime/VM.h`
//! - `Source/JavaScriptCore/runtime/VM.cpp`
//!
//! at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! Reference for FIFO storage, with no source text copied:
//! - `Source/WTF/wtf/Deque.h`
//!
//! The WebKit files listed above are distributed under the BSD 3-Clause
//! license. Their complete notices are reproduced below. The repository SPDX
//! identifier applies to the original Rust portions of this module and does
//! not replace or override the WebKit notices.
//!
//! ```text
//! Copyright (C) 2008-2025 Apple Inc. All rights reserved.
//! Copyright (C) 2013-2017 Apple Inc. All rights reserved.
//! Copyright (C) 2013-2021 Apple Inc. All rights reserved.
//! Copyright (C) 2013-2022 Apple Inc. All rights reserved.
//! Copyright (C) 2014 Apple Inc. All rights reserved.
//! Copyright (C) 2025 Apple Inc. All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
//! AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
//! THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
//! BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
//! CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
//! SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
//! INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
//! CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
//! ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
//! THE POSSIBILITY OF SUCH DAMAGE.
//! ```
//!
//! Original portions of this module are available under the repository's
//! BSD-3-Clause `LICENSE`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

/// A cap on how many jobs one drain or checkpoint may run.
///
/// `Unlimited` matches JSC, which drains until the queue is empty.
/// `Limited(limit)` leaves surplus jobs queued in FIFO order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobBudget {
    /// Run until the queue is empty.
    #[default]
    Unlimited,
    /// Run at most this many jobs.
    Limited(usize),
}

impl JobBudget {
    fn allows(self, executed: usize) -> bool {
        match self {
            Self::Unlimited => true,
            Self::Limited(limit) => executed < limit,
        }
    }
}

/// The result of draining jobs without reporting rejections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrainReport {
    /// Number of jobs that ran.
    pub executed: usize,
    /// Number of jobs still queued.
    pub remaining: usize,
    /// Whether the budget stopped the drain before the queue was empty.
    pub budget_exhausted: bool,
}

/// The result of a full microtask checkpoint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckpointReport {
    /// Number of jobs that ran.
    pub executed: usize,
    /// Number of jobs still queued when the checkpoint stopped.
    pub remaining: usize,
    /// Whether the budget stopped the checkpoint before the queue was empty.
    pub budget_exhausted: bool,
    /// Number of unhandled rejections observed at exhaustion.
    pub unhandled_rejections: usize,
    /// Whether a checkpoint was already running, in which case this call did
    /// nothing.
    pub already_performing: bool,
}

/// The two operations reported by a promise rejection tracker.
///
/// These mirror the operations that `JSPromise::rejectPromise` and
/// `JSPromise::performPromiseThen` deliver to a WebKit host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectionOperation {
    /// A reaction was attached to a previously unhandled rejection.
    Handle,
    /// A promise was rejected while its handled flag was clear.
    Reject,
}

/// A callback invoked for either rejection-tracking operation.
pub type RejectionTracker = Rc<dyn Fn(&Promise, RejectionOperation)>;

/// A callback invoked when a rejection is still unhandled at checkpoint
/// exhaustion.
///
/// The queue is passed so the callback may append jobs, exactly as a host
/// callback running JavaScript could enqueue microtasks.
pub type UnhandledRejectionCallback = Rc<dyn Fn(&mut MicrotaskQueue, &Promise, &Value)>;

type Job = Box<dyn FnOnce(&mut MicrotaskQueue)>;

/// A single FIFO queue of owned jobs plus the rejection-tracking state that
/// JSC keeps beside the queue in `VM`.
pub struct MicrotaskQueue {
    jobs: VecDeque<Job>,
    budget: JobBudget,
    performing_checkpoint: bool,
    rejected: Vec<Promise>,
    rejection_tracker: Option<RejectionTracker>,
    unhandled_rejection_callback: Option<UnhandledRejectionCallback>,
}

impl Default for MicrotaskQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl MicrotaskQueue {
    /// Create an empty queue with an unlimited job budget.
    pub fn new() -> Self {
        Self {
            jobs: VecDeque::new(),
            budget: JobBudget::Unlimited,
            performing_checkpoint: false,
            rejected: Vec::new(),
            rejection_tracker: None,
            unhandled_rejection_callback: None,
        }
    }

    /// Create an empty queue with the supplied budget.
    pub fn with_budget(budget: JobBudget) -> Self {
        let mut queue = Self::new();
        queue.budget = budget;
        queue
    }

    /// Return the budget used by [`Self::drain`] and
    /// [`Self::perform_checkpoint`].
    pub fn budget(&self) -> JobBudget {
        self.budget
    }

    /// Replace the budget for subsequent drains and checkpoints.
    pub fn set_budget(&mut self, budget: JobBudget) {
        self.budget = budget;
    }

    /// Append a job to the back of the queue.
    ///
    /// Calling `enqueue` from inside a running job is supported and appends
    /// after all jobs that are already queued.
    pub fn enqueue<F>(&mut self, job: F)
    where
        F: FnOnce(&mut MicrotaskQueue) + 'static,
    {
        self.jobs.push_back(Box::new(job));
    }

    /// Number of queued jobs.
    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Whether no jobs are queued.
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Remove every queued job without running it.
    ///
    /// Rejection notifications are host state in the reference, not queue
    /// entries, so they are retained.
    pub fn clear(&mut self) {
        self.jobs.clear();
    }

    /// Install the callback that observes `Reject` and `Handle` operations.
    pub fn set_rejection_tracker<F>(&mut self, tracker: F)
    where
        F: Fn(&Promise, RejectionOperation) + 'static,
    {
        self.rejection_tracker = Some(Rc::new(tracker));
    }

    /// Install the callback that observes unhandled rejections when the queue
    /// is exhausted.
    pub fn set_unhandled_rejection_callback<F>(&mut self, callback: F)
    where
        F: Fn(&mut MicrotaskQueue, &Promise, &Value) + 'static,
    {
        self.unhandled_rejection_callback = Some(Rc::new(callback));
    }

    /// Whether a checkpoint is currently running.
    pub fn is_performing_checkpoint(&self) -> bool {
        self.performing_checkpoint
    }

    /// Number of rejected promises waiting for the next exhaustion check.
    pub fn pending_unhandled_rejections(&self) -> usize {
        self.rejected.len()
    }

    /// Run exactly one queued job.
    ///
    /// Returns `false` when the queue was empty. This bypasses the budget and
    /// does not report rejections.
    pub fn drain_one(&mut self) -> bool {
        let Some(job) = self.jobs.pop_front() else {
            return false;
        };
        job(self);
        true
    }

    /// Drain jobs in FIFO order until the queue is empty or the budget is
    /// exhausted.
    ///
    /// This does not report unhandled rejections. Use
    /// [`Self::perform_checkpoint`] for the full event-loop step.
    pub fn drain(&mut self) -> DrainReport {
        let mut executed = 0;
        let mut budget_exhausted = false;

        while !self.jobs.is_empty() {
            if !self.budget.allows(executed) {
                budget_exhausted = true;
                break;
            }
            let Some(job) = self.jobs.pop_front() else {
                break;
            };
            job(self);
            executed += 1;
        }

        DrainReport {
            executed,
            remaining: self.jobs.len(),
            budget_exhausted,
        }
    }

    /// Perform an explicit microtask checkpoint.
    ///
    /// Jobs run in FIFO order. Once the queue is empty, promises that were
    /// rejected while unhandled are offered to the unhandled-rejection
    /// callback if they are still unhandled. A callback may append jobs and
    /// reject further promises; the checkpoint keeps draining and reporting
    /// until the queue and the rejection list are both empty, or until the
    /// budget is exhausted.
    pub fn perform_checkpoint(&mut self) -> CheckpointReport {
        if self.performing_checkpoint {
            return CheckpointReport {
                remaining: self.jobs.len(),
                already_performing: true,
                ..CheckpointReport::default()
            };
        }

        self.performing_checkpoint = true;
        let mut executed = 0;
        let mut unhandled_rejections = 0;
        let mut budget_exhausted = false;

        loop {
            while !self.jobs.is_empty() {
                if !self.budget.allows(executed) {
                    budget_exhausted = true;
                    break;
                }
                let Some(job) = self.jobs.pop_front() else {
                    break;
                };
                job(self);
                executed += 1;
            }

            if budget_exhausted {
                break;
            }

            if self.rejected.is_empty() {
                break;
            }

            unhandled_rejections += self.notify_unhandled_rejections();

            if self.jobs.is_empty() && self.rejected.is_empty() {
                break;
            }
        }

        self.performing_checkpoint = false;

        CheckpointReport {
            executed,
            remaining: self.jobs.len(),
            budget_exhausted,
            unhandled_rejections,
            already_performing: false,
        }
    }

    fn notify_unhandled_rejections(&mut self) -> usize {
        let batch = std::mem::take(&mut self.rejected);
        let mut notified = 0;

        for promise in batch {
            if promise.unhandled_rejection_reason().is_none() {
                continue;
            }
            notified += 1;
            let callback = self.unhandled_rejection_callback.clone();
            if let Some(callback) = callback {
                let reason = promise.result();
                callback(self, &promise, &reason);
            }
        }

        notified
    }

    fn promise_rejected(&mut self, promise: &Promise) {
        let tracker = self.rejection_tracker.clone();
        if let Some(tracker) = tracker {
            tracker(promise, RejectionOperation::Reject);
        }
        self.rejected.push(promise.clone());
    }

    fn promise_handled(&self, promise: &Promise) {
        let tracker = self.rejection_tracker.clone();
        if let Some(tracker) = tracker {
            tracker(promise, RejectionOperation::Handle);
        }
    }
}

/// The settlement status of a [`Promise`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromiseStatus {
    /// Not settled.
    Pending,
    /// Settled with a fulfillment value.
    Fulfilled,
    /// Settled with a rejection reason.
    Rejected,
}

/// An owned promise value.
///
/// `Promise` is a handle to shared state; cloning it clones the handle, not
/// the promise. Identity comparison uses the handle, matching the cell
/// identity used by `JSPromise`.
#[derive(Clone)]
pub struct Promise(Rc<RefCell<PromiseState>>);

impl PartialEq for Promise {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Promise {}

impl fmt::Debug for Promise {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Promise({:?})", self.status())
    }
}

/// An owned value carried by a promise.
#[derive(Clone, Debug)]
pub enum Value {
    /// The JavaScript `undefined` value.
    Undefined,
    /// The JavaScript `null` value.
    Null,
    /// A boolean.
    Boolean(bool),
    /// A number.
    Number(f64),
    /// A string.
    String(String),
    /// An error object, represented by its message.
    Error(String),
    /// A native promise.
    Promise(Promise),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(left), Self::Boolean(right)) => left == right,
            (Self::Number(left), Self::Number(right)) => {
                left == right || (left.is_nan() && right.is_nan())
            }
            (Self::String(left), Self::String(right)) => left == right,
            (Self::Error(left), Self::Error(right)) => left == right,
            (Self::Promise(left), Self::Promise(right)) => left == right,
            _ => false,
        }
    }
}

impl Eq for Value {}

impl Value {
    /// Create a string value.
    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }

    /// Create a number value.
    pub fn number(value: f64) -> Self {
        Self::Number(value)
    }
}

/// The completion produced by a promise reaction handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    /// The handler returned a value.
    Return(Value),
    /// The handler threw a reason.
    Throw(Value),
}

/// A promise reaction callback.
///
/// The callback receives the queue so it may append jobs, mirroring a
/// JavaScript handler that calls `queueMicrotask` or settles another promise.
pub type ReactionHandler = Rc<dyn Fn(&mut MicrotaskQueue, Value) -> Completion>;

struct PromiseState {
    status: PromiseStatus,
    is_handled: bool,
    is_first_resolving_function_called: bool,
    value: Value,
    reactions: Vec<Reaction>,
}

struct Reaction {
    target: Promise,
    kind: ReactionKind,
}

enum ReactionKind {
    Handlers {
        on_fulfilled: Option<ReactionHandler>,
        on_rejected: Option<ReactionHandler>,
    },
    ResolveTarget,
    FulfillTarget,
}

#[derive(Clone, Copy)]
enum InternalReaction {
    Resolve,
    Fulfill,
}

impl Promise {
    /// Create a pending promise.
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(PromiseState {
            status: PromiseStatus::Pending,
            is_handled: false,
            is_first_resolving_function_called: false,
            value: Value::Undefined,
            reactions: Vec::new(),
        })))
    }

    /// Create an already-fulfilled promise.
    ///
    /// Because no host realm exists at construction time, this bypasses
    /// reaction scheduling. Use [`Self::resolve`] when the fulfillment value
    /// is another promise.
    pub fn fulfilled(value: Value) -> Self {
        Self(Rc::new(RefCell::new(PromiseState {
            status: PromiseStatus::Fulfilled,
            is_handled: false,
            is_first_resolving_function_called: false,
            value,
            reactions: Vec::new(),
        })))
    }

    /// Return the current status.
    pub fn status(&self) -> PromiseStatus {
        self.0.borrow().status
    }

    /// Whether a reaction has been attached or the promise was explicitly
    /// marked handled.
    pub fn is_handled(&self) -> bool {
        self.0.borrow().is_handled
    }

    /// Return the settlement value, or `undefined` while pending.
    pub fn result(&self) -> Value {
        let state = self.0.borrow();
        match state.status {
            PromiseStatus::Pending => Value::Undefined,
            _ => state.value.clone(),
        }
    }

    /// Return the rejection reason when this is a rejected promise whose
    /// handled flag is clear.
    pub fn unhandled_rejection_reason(&self) -> Option<Value> {
        let state = self.0.borrow();
        (state.status == PromiseStatus::Rejected && !state.is_handled).then(|| state.value.clone())
    }

    /// Resolve this promise, as a resolving function would.
    ///
    /// Only the first call has an effect. A promise value is assimilated
    /// through a queued thenable job.
    pub fn resolve(&self, queue: &mut MicrotaskQueue, value: Value) {
        if self.mark_first_resolving_function_called() {
            self.resolve_promise(queue, value);
        }
    }

    /// Reject this promise, as a rejecting function would.
    ///
    /// Only the first call has an effect.
    pub fn reject(&self, queue: &mut MicrotaskQueue, reason: Value) {
        if self.mark_first_resolving_function_called() {
            self.reject_promise(queue, reason);
        }
    }

    /// Fulfill this promise directly, as an internal job would.
    ///
    /// Only the first call has an effect.
    pub fn fulfill(&self, queue: &mut MicrotaskQueue, value: Value) {
        if self.mark_first_resolving_function_called() {
            self.fulfill_promise(queue, value);
        }
    }

    /// Mark this promise handled before rejecting it.
    ///
    /// The rejection is not reported as unhandled. Only the first call has an
    /// effect.
    pub fn reject_as_handled(&self, queue: &mut MicrotaskQueue, reason: Value) {
        if self.mark_first_resolving_function_called() {
            self.0.borrow_mut().is_handled = true;
            self.reject_promise(queue, reason);
        }
    }

    /// Attach fulfillment and rejection reactions and return the result
    /// promise.
    ///
    /// The handled flag is set, as required by `PerformPromiseThen`. If this
    /// promise is already rejected and was not handled, the rejection tracker
    /// observes `Handle` and the reaction job is queued for the checkpoint.
    pub fn then(
        &self,
        queue: &mut MicrotaskQueue,
        on_fulfilled: Option<ReactionHandler>,
        on_rejected: Option<ReactionHandler>,
    ) -> Promise {
        let child = Promise::new();

        let (status, value, handler, unhandled) = {
            let mut state = self.0.borrow_mut();
            match state.status {
                PromiseStatus::Pending => {
                    state.reactions.push(Reaction {
                        target: child.clone(),
                        kind: ReactionKind::Handlers {
                            on_fulfilled,
                            on_rejected,
                        },
                    });
                    state.is_handled = true;
                    return child;
                }
                PromiseStatus::Fulfilled => (
                    PromiseStatus::Fulfilled,
                    state.value.clone(),
                    on_fulfilled,
                    false,
                ),
                PromiseStatus::Rejected => (
                    PromiseStatus::Rejected,
                    state.value.clone(),
                    on_rejected,
                    !state.is_handled,
                ),
            }
        };

        if unhandled {
            queue.promise_handled(self);
        }

        match handler {
            Some(handler) => queue_reaction_job(queue, &child, value, handler),
            None => queue_passthrough_job(queue, &child, status, value),
        }

        if status == PromiseStatus::Rejected {
            self.0.borrow_mut().is_handled = true;
        }

        child
    }

    /// Pipe the settlement of `from` into this promise without observation.
    ///
    /// This matches `JSPromise::pipeFrom`: a fulfilled source always fulfills
    /// the target, even when the fulfillment value is itself a promise.
    pub fn pipe_from(&self, queue: &mut MicrotaskQueue, from: &Promise) {
        if !self.mark_first_resolving_function_called() {
            return;
        }
        from.attach_internal(queue, self.clone(), InternalReaction::Fulfill);
    }

    fn mark_first_resolving_function_called(&self) -> bool {
        let mut state = self.0.borrow_mut();
        if state.is_first_resolving_function_called {
            false
        } else {
            state.is_first_resolving_function_called = true;
            true
        }
    }

    fn resolve_promise(&self, queue: &mut MicrotaskQueue, resolution: Value) {
        if self.status() != PromiseStatus::Pending {
            return;
        }

        match resolution {
            Value::Promise(other) if other == *self => {
                self.reject_promise(
                    queue,
                    Value::Error("Cannot resolve a promise with itself".into()),
                );
            }
            Value::Promise(other) => {
                queue_thenable_job(queue, other, self.clone());
            }
            value => self.fulfill_promise(queue, value),
        }
    }

    fn fulfill_promise(&self, queue: &mut MicrotaskQueue, value: Value) {
        self.settle(queue, PromiseStatus::Fulfilled, value);
    }

    fn reject_promise(&self, queue: &mut MicrotaskQueue, reason: Value) {
        self.settle(queue, PromiseStatus::Rejected, reason);
    }

    fn settle(&self, queue: &mut MicrotaskQueue, status: PromiseStatus, value: Value) {
        let (reactions, unhandled) = {
            let mut state = self.0.borrow_mut();
            if state.status != PromiseStatus::Pending {
                return;
            }
            state.status = status;
            state.value = value.clone();
            let reactions = std::mem::take(&mut state.reactions);
            let unhandled = status == PromiseStatus::Rejected && !state.is_handled;
            (reactions, unhandled)
        };

        if unhandled {
            queue.promise_rejected(self);
        }

        for reaction in reactions {
            queue_reaction(queue, reaction, status, value.clone());
        }
    }

    fn attach_internal(&self, queue: &mut MicrotaskQueue, target: Promise, kind: InternalReaction) {
        let (status, value, unhandled) = {
            let mut state = self.0.borrow_mut();
            match state.status {
                PromiseStatus::Pending => {
                    state.reactions.push(Reaction {
                        target,
                        kind: match kind {
                            InternalReaction::Resolve => ReactionKind::ResolveTarget,
                            InternalReaction::Fulfill => ReactionKind::FulfillTarget,
                        },
                    });
                    state.is_handled = true;
                    return;
                }
                PromiseStatus::Fulfilled => (PromiseStatus::Fulfilled, state.value.clone(), false),
                PromiseStatus::Rejected => (
                    PromiseStatus::Rejected,
                    state.value.clone(),
                    !state.is_handled,
                ),
            }
        };

        if unhandled {
            queue.promise_handled(self);
        }

        match kind {
            InternalReaction::Resolve => queue_passthrough_job(queue, &target, status, value),
            InternalReaction::Fulfill => queue_fulfill_target_job(queue, &target, status, value),
        }

        if status == PromiseStatus::Rejected {
            self.0.borrow_mut().is_handled = true;
        }
    }
}

impl Default for Promise {
    fn default() -> Self {
        Self::new()
    }
}

fn queue_thenable_job(queue: &mut MicrotaskQueue, source: Promise, target: Promise) {
    queue.enqueue(move |queue| {
        if source.status() == PromiseStatus::Fulfilled {
            let value = source.result();
            queue.enqueue(move |queue| {
                settle_without_handler(queue, &target, PromiseStatus::Fulfilled, value);
            });
        } else {
            source.attach_internal(queue, target, InternalReaction::Resolve);
        }
    });
}

fn queue_reaction(
    queue: &mut MicrotaskQueue,
    reaction: Reaction,
    status: PromiseStatus,
    value: Value,
) {
    let Reaction { target, kind } = reaction;

    match kind {
        ReactionKind::Handlers {
            on_fulfilled,
            on_rejected,
        } => {
            let handler = match status {
                PromiseStatus::Fulfilled => on_fulfilled,
                PromiseStatus::Rejected => on_rejected,
                PromiseStatus::Pending => None,
            };
            match handler {
                Some(handler) => queue_reaction_job(queue, &target, value, handler),
                None => queue_passthrough_job(queue, &target, status, value),
            }
        }
        ReactionKind::ResolveTarget => queue_passthrough_job(queue, &target, status, value),
        ReactionKind::FulfillTarget => queue_fulfill_target_job(queue, &target, status, value),
    }
}

fn queue_reaction_job(
    queue: &mut MicrotaskQueue,
    target: &Promise,
    value: Value,
    handler: ReactionHandler,
) {
    let target = target.clone();
    queue.enqueue(move |queue| match handler(queue, value) {
        Completion::Return(result) => target.resolve_promise(queue, result),
        Completion::Throw(reason) => target.reject_promise(queue, reason),
    });
}

fn queue_passthrough_job(
    queue: &mut MicrotaskQueue,
    target: &Promise,
    status: PromiseStatus,
    value: Value,
) {
    let target = target.clone();
    queue.enqueue(move |queue| settle_without_handler(queue, &target, status, value));
}

fn queue_fulfill_target_job(
    queue: &mut MicrotaskQueue,
    target: &Promise,
    status: PromiseStatus,
    value: Value,
) {
    let target = target.clone();
    queue.enqueue(move |queue| match status {
        PromiseStatus::Fulfilled => target.fulfill_promise(queue, value),
        PromiseStatus::Rejected => target.reject_promise(queue, value),
        PromiseStatus::Pending => {}
    });
}

fn settle_without_handler(
    queue: &mut MicrotaskQueue,
    target: &Promise,
    status: PromiseStatus,
    value: Value,
) {
    match status {
        PromiseStatus::Fulfilled => target.resolve_promise(queue, value),
        PromiseStatus::Rejected => target.reject_promise(queue, value),
        PromiseStatus::Pending => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    type Log = Rc<RefCell<Vec<String>>>;

    fn new_log() -> Log {
        Rc::new(RefCell::new(Vec::new()))
    }

    fn text(value: &Value) -> String {
        match value {
            Value::Undefined => "undefined".into(),
            Value::Null => "null".into(),
            Value::Boolean(value) => value.to_string(),
            Value::Number(value) => {
                if value.fract() == 0.0 {
                    format!("{}", *value as i64)
                } else {
                    value.to_string()
                }
            }
            Value::String(value) => value.clone(),
            Value::Error(message) => format!("TypeError: {message}"),
            Value::Promise(_) => "[promise]".into(),
        }
    }

    fn noop_handler() -> ReactionHandler {
        Rc::new(|_queue, _value| Completion::Return(Value::Undefined))
    }

    fn log_handler(log: &Log, prefix: &str) -> ReactionHandler {
        let log = log.clone();
        let prefix = prefix.to_string();
        Rc::new(move |_queue, value| {
            log.borrow_mut().push(format!("{prefix}{}", text(&value)));
            Completion::Return(Value::Undefined)
        })
    }

    fn literal_handler(log: &Log, label: &str) -> ReactionHandler {
        let log = log.clone();
        let label = label.to_string();
        Rc::new(move |_queue, _value| {
            log.borrow_mut().push(label.clone());
            Completion::Return(Value::Undefined)
        })
    }

    fn log_and_return(log: &Log, prefix: &str, result: Value) -> ReactionHandler {
        let log = log.clone();
        let prefix = prefix.to_string();
        Rc::new(move |_queue, value| {
            log.borrow_mut().push(format!("{prefix}{}", text(&value)));
            Completion::Return(result.clone())
        })
    }

    fn log_and_reenter(log: &Log, label: &str, nested: &str) -> ReactionHandler {
        let log = log.clone();
        let label = label.to_string();
        let nested = nested.to_string();
        Rc::new(move |queue, _value| {
            log.borrow_mut().push(label.clone());
            let nested_log = log.clone();
            let nested_label = nested.clone();
            queue.enqueue(move |_queue| nested_log.borrow_mut().push(nested_label));
            Completion::Return(Value::Undefined)
        })
    }

    fn push_job(queue: &mut MicrotaskQueue, log: &Log, label: &'static str) {
        let log = log.clone();
        queue.enqueue(move |_queue| log.borrow_mut().push(label.to_string()));
    }

    #[test]
    fn fifo_drain_runs_jobs_in_order() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        push_job(&mut queue, &log, "a");
        push_job(&mut queue, &log, "b");
        push_job(&mut queue, &log, "c");

        assert_eq!(queue.len(), 3);
        let report = queue.drain();

        assert_eq!(
            report,
            DrainReport {
                executed: 3,
                remaining: 0,
                budget_exhausted: false
            }
        );
        assert_eq!(*log.borrow(), vec!["a", "b", "c"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn reentrant_append_goes_after_queued_jobs() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();

        let log_a = log.clone();
        queue.enqueue(move |queue| {
            log_a.borrow_mut().push("a".into());
            let log_d = log_a.clone();
            queue.enqueue(move |_queue| log_d.borrow_mut().push("d".into()));
        });
        push_job(&mut queue, &log, "b");
        push_job(&mut queue, &log, "c");

        queue.perform_checkpoint();

        assert_eq!(*log.borrow(), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn drain_one_steps_the_queue() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        push_job(&mut queue, &log, "a");
        push_job(&mut queue, &log, "b");

        assert!(queue.drain_one());
        assert_eq!(*log.borrow(), vec!["a"]);
        assert_eq!(queue.len(), 1);

        assert!(queue.drain_one());
        assert_eq!(*log.borrow(), vec!["a", "b"]);
        assert!(!queue.drain_one());
    }

    #[test]
    fn budget_stops_and_resumes_fifo() {
        let log = new_log();
        let mut queue = MicrotaskQueue::with_budget(JobBudget::Limited(2));
        push_job(&mut queue, &log, "a");
        push_job(&mut queue, &log, "b");
        push_job(&mut queue, &log, "c");

        let first = queue.perform_checkpoint();
        assert_eq!(first.executed, 2);
        assert_eq!(first.remaining, 1);
        assert!(first.budget_exhausted);
        assert_eq!(*log.borrow(), vec!["a", "b"]);

        let second = queue.perform_checkpoint();
        assert_eq!(second.executed, 1);
        assert_eq!(second.remaining, 0);
        assert!(!second.budget_exhausted);
        assert_eq!(*log.borrow(), vec!["a", "b", "c"]);
    }

    #[test]
    fn zero_budget_runs_nothing() {
        let log = new_log();
        let mut queue = MicrotaskQueue::with_budget(JobBudget::Limited(0));
        push_job(&mut queue, &log, "a");

        let report = queue.perform_checkpoint();
        assert_eq!(report.executed, 0);
        assert_eq!(report.remaining, 1);
        assert!(report.budget_exhausted);
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn nested_checkpoint_is_reported_and_ignored() {
        let inner = Rc::new(RefCell::new(None));
        let mut queue = MicrotaskQueue::new();

        let inner_result = inner.clone();
        queue.enqueue(move |queue| {
            *inner_result.borrow_mut() = Some(queue.perform_checkpoint());
        });

        let outer = queue.perform_checkpoint();
        assert_eq!(outer.executed, 1);
        assert!(!outer.already_performing);

        let inner = inner.borrow().expect("inner checkpoint ran");
        assert!(inner.already_performing);
        assert_eq!(inner.executed, 0);
    }

    #[test]
    fn rejection_tracker_reports_reject_then_later_handle() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let observer = events.clone();
        let mut queue = MicrotaskQueue::new();
        queue.set_rejection_tracker(move |_promise, operation| {
            observer.borrow_mut().push(operation);
        });

        let promise = Promise::new();
        promise.reject(&mut queue, Value::string("bad"));
        assert_eq!(*events.borrow(), vec![RejectionOperation::Reject]);

        let _child = promise.then(&mut queue, None, Some(noop_handler()));
        assert_eq!(
            *events.borrow(),
            vec![RejectionOperation::Reject, RejectionOperation::Handle]
        );

        let _second = promise.then(&mut queue, None, Some(noop_handler()));
        assert_eq!(
            *events.borrow(),
            vec![RejectionOperation::Reject, RejectionOperation::Handle]
        );
    }

    #[test]
    fn unhandled_rejection_is_notified_once_and_can_be_handled_later() {
        let notifications = Rc::new(RefCell::new(Vec::new()));
        let observer = notifications.clone();
        let mut queue = MicrotaskQueue::new();
        queue.set_unhandled_rejection_callback(move |_queue, _promise, reason| {
            observer.borrow_mut().push(text(reason));
        });

        let promise = Promise::new();
        promise.reject(&mut queue, Value::string("x"));
        assert_eq!(queue.pending_unhandled_rejections(), 1);

        let first = queue.perform_checkpoint();
        assert_eq!(first.unhandled_rejections, 1);
        assert_eq!(*notifications.borrow(), vec!["x"]);
        assert_eq!(queue.pending_unhandled_rejections(), 0);

        let _child = promise.then(&mut queue, None, Some(noop_handler()));
        let second = queue.perform_checkpoint();
        assert_eq!(second.unhandled_rejections, 0);
        assert_eq!(*notifications.borrow(), vec!["x"]);
    }

    #[test]
    fn handled_before_checkpoint_is_not_notified() {
        let notifications = Rc::new(RefCell::new(Vec::new()));
        let observer = notifications.clone();
        let mut queue = MicrotaskQueue::new();
        queue.set_unhandled_rejection_callback(move |_queue, _promise, reason| {
            observer.borrow_mut().push(text(reason));
        });

        let promise = Promise::new();
        promise.reject(&mut queue, Value::string("y"));
        let _child = promise.then(&mut queue, None, Some(noop_handler()));

        let report = queue.perform_checkpoint();
        assert_eq!(report.unhandled_rejections, 0);
        assert!(notifications.borrow().is_empty());
        assert_eq!(queue.pending_unhandled_rejections(), 0);
    }

    #[test]
    fn reject_as_handled_skips_rejection_tracking() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let observer = events.clone();
        let mut queue = MicrotaskQueue::new();
        queue.set_rejection_tracker(move |_promise, operation| {
            observer.borrow_mut().push(operation);
        });

        let promise = Promise::new();
        promise.reject_as_handled(&mut queue, Value::string("quiet"));

        let report = queue.perform_checkpoint();
        assert_eq!(report.unhandled_rejections, 0);
        assert!(events.borrow().is_empty());
        assert!(promise.is_handled());
    }

    #[test]
    fn first_resolving_function_wins() {
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::new();

        promise.resolve(&mut queue, Value::number(1.0));
        promise.reject(&mut queue, Value::string("late"));
        promise.fulfill(&mut queue, Value::number(2.0));

        assert_eq!(promise.status(), PromiseStatus::Fulfilled);
        assert_eq!(promise.result(), Value::number(1.0));

        let rejected = Promise::new();
        rejected.reject(&mut queue, Value::string("first"));
        rejected.resolve(&mut queue, Value::string("second"));
        assert_eq!(rejected.status(), PromiseStatus::Rejected);
        assert_eq!(rejected.result(), Value::string("first"));
    }

    #[test]
    fn rejecting_an_already_fulfilled_promise_is_ignored() {
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::fulfilled(Value::string("kept"));
        promise.reject(&mut queue, Value::string("ignored"));

        assert_eq!(promise.status(), PromiseStatus::Fulfilled);
        assert_eq!(promise.result(), Value::string("kept"));
    }

    #[test]
    fn self_resolution_rejects_with_type_error() {
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::new();

        promise.resolve(&mut queue, Value::Promise(promise.clone()));

        assert_eq!(promise.status(), PromiseStatus::Rejected);
        assert_eq!(
            promise.result(),
            Value::Error("Cannot resolve a promise with itself".into())
        );
    }

    #[test]
    fn pending_reactions_run_in_registration_order() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::new();

        promise.then(&mut queue, Some(log_handler(&log, "one:")), None);
        promise.then(&mut queue, Some(log_handler(&log, "two:")), None);
        assert!(promise.is_handled());

        promise.resolve(&mut queue, Value::string("v"));
        queue.perform_checkpoint();

        assert_eq!(*log.borrow(), vec!["one:v", "two:v"]);
    }

    #[test]
    fn handler_throw_rejects_the_child() {
        let mut queue = MicrotaskQueue::new();
        let child = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(Rc::new(|_queue, _value| {
                Completion::Throw(Value::string("boom"))
            })),
            None,
        );

        queue.perform_checkpoint();

        assert_eq!(child.status(), PromiseStatus::Rejected);
        assert_eq!(child.result(), Value::string("boom"));
    }

    #[test]
    fn handler_returning_a_promise_is_assimilated_through_a_job() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::fulfilled(Value::string("x"));

        let inner_result = inner.clone();
        let child = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(Rc::new(move |_queue, _value| {
                Completion::Return(Value::Promise(inner_result.clone()))
            })),
            None,
        );
        child.then(&mut queue, Some(log_handler(&log, "got:")), None);

        queue.perform_checkpoint();

        assert_eq!(child.status(), PromiseStatus::Fulfilled);
        assert_eq!(child.result(), Value::string("x"));
        assert_eq!(*log.borrow(), vec!["got:x"]);
    }

    #[test]
    fn fulfilled_source_pipe_always_fulfills() {
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::fulfilled(Value::string("inner"));
        let source = Promise::fulfilled(Value::Promise(inner.clone()));
        let target = Promise::new();

        target.pipe_from(&mut queue, &source);
        queue.perform_checkpoint();

        assert_eq!(target.status(), PromiseStatus::Fulfilled);
        assert_eq!(target.result(), Value::Promise(inner));
    }

    #[test]
    fn rejected_source_pipe_rejects() {
        let mut queue = MicrotaskQueue::new();
        let source = Promise::new();
        source.reject(&mut queue, Value::string("upstream"));
        let target = Promise::new();

        target.pipe_from(&mut queue, &source);
        queue.perform_checkpoint();

        assert_eq!(target.status(), PromiseStatus::Rejected);
        assert_eq!(target.result(), Value::string("upstream"));
        assert!(source.is_handled());
    }

    #[test]
    fn clear_drops_jobs_without_running_them() {
        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        push_job(&mut queue, &log, "a");
        push_job(&mut queue, &log, "b");

        queue.clear();

        assert!(queue.is_empty());
        let report = queue.perform_checkpoint();
        assert_eq!(report.executed, 0);
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn unlimited_budget_is_the_default() {
        assert_eq!(MicrotaskQueue::new().budget(), JobBudget::Unlimited);
        assert_eq!(JobBudget::default(), JobBudget::Unlimited);
    }

    #[test]
    fn value_equality_uses_promise_identity() {
        let left = Promise::new();
        let right = Promise::new();
        assert_eq!(Value::Promise(left.clone()), Value::Promise(left.clone()));
        assert_ne!(Value::Promise(left), Value::Promise(right));
        assert_eq!(Value::number(f64::NAN), Value::number(f64::NAN));
    }

    fn run_jsc(jsc: &PathBuf, name: &str, source: &str) -> String {
        let script =
            std::env::temp_dir().join(format!("jsc-rs-jobs-{}-{name}.js", std::process::id()));
        {
            use std::io::Write;
            let mut file = std::fs::File::create_new(&script).expect("create temporary script");
            file.write_all(source.as_bytes())
                .expect("write temporary script");
        }
        let output = Command::new(jsc)
            .arg(&script)
            .output()
            .expect("run native jsc");
        let _ = std::fs::remove_file(&script);
        assert!(
            output.status.success(),
            "jsc failed for {name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .expect("jsc output is UTF-8")
            .trim_end()
            .to_string()
    }

    fn scenario_fifo_reentrant() -> (String, String) {
        let source = r#"
const log = [];
Promise.resolve().then(() => { log.push('a'); Promise.resolve().then(() => log.push('d')); });
Promise.resolve().then(() => log.push('b'));
Promise.resolve(1).then(v => log.push('p' + v));
log.push('sync');
drainMicrotasks();
log.push('end');
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let _ = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(log_and_reenter(&log, "a", "d")),
            None,
        );
        let _ = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(literal_handler(&log, "b")),
            None,
        );
        let _ = Promise::fulfilled(Value::number(1.0)).then(
            &mut queue,
            Some(log_handler(&log, "p")),
            None,
        );
        log.borrow_mut().push("sync".into());
        queue.perform_checkpoint();
        log.borrow_mut().push("end".into());

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_registration_order() -> (String, String) {
        let source = r#"
const log = [];
const p = Promise.resolve('v');
p.then(v => log.push('one:' + v));
p.then(v => log.push('two:' + v));
p.then(v => { log.push('three:' + v); return 'r'; }).then(v => log.push('four:' + v));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::fulfilled(Value::string("v"));
        let _ = promise.then(&mut queue, Some(log_handler(&log, "one:")), None);
        let _ = promise.then(&mut queue, Some(log_handler(&log, "two:")), None);
        let child = promise.then(
            &mut queue,
            Some(log_and_return(&log, "three:", Value::string("r"))),
            None,
        );
        child.then(&mut queue, Some(log_handler(&log, "four:")), None);
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_settle_pending() -> (String, String) {
        let source = r#"
const log = [];
let resolveFirst;
const first = new Promise(resolve => { resolveFirst = resolve; });
first.then(v => log.push('f:' + v), e => log.push('e:' + e));
resolveFirst('x');
const second = new Promise((resolve, reject) => reject('bad'));
second.then(null, e => log.push('c:' + e));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let first = Promise::new();
        first.then(
            &mut queue,
            Some(log_handler(&log, "f:")),
            Some(log_handler(&log, "e:")),
        );
        first.resolve(&mut queue, Value::string("x"));

        let second = Promise::new();
        second.reject(&mut queue, Value::string("bad"));
        second.then(&mut queue, None, Some(log_handler(&log, "c:")));

        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_thenable_fulfilled_source() -> (String, String) {
        let source = r#"
const log = [];
const inner = Promise.resolve('x');
const outer = new Promise(resolve => resolve(inner));
outer.then(v => log.push('outer:' + v));
Promise.resolve().then(() => log.push('tick'));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::fulfilled(Value::string("x"));
        let outer = Promise::new();
        outer.resolve(&mut queue, Value::Promise(inner));
        outer.then(&mut queue, Some(log_handler(&log, "outer:")), None);
        let _ = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(literal_handler(&log, "tick")),
            None,
        );
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_thenable_pending_source() -> (String, String) {
        let source = r#"
const log = [];
let resolveInner;
const inner = new Promise(resolve => { resolveInner = resolve; });
const outer = new Promise(resolve => resolve(inner));
outer.then(v => log.push('outer:' + v));
Promise.resolve().then(() => log.push('tick'));
resolveInner('x');
log.push('after');
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::new();
        let outer = Promise::new();
        outer.resolve(&mut queue, Value::Promise(inner.clone()));
        outer.then(&mut queue, Some(log_handler(&log, "outer:")), None);
        let _ = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(literal_handler(&log, "tick")),
            None,
        );
        inner.resolve(&mut queue, Value::string("x"));
        log.borrow_mut().push("after".into());
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_thenable_pending_reaction() -> (String, String) {
        let source = r#"
const log = [];
let resolveInner;
const inner = new Promise(resolve => { resolveInner = resolve; });
const outer = new Promise(resolve => resolve(inner));
outer.then(v => log.push('outer:' + v));
Promise.resolve().then(() => { log.push('tick'); resolveInner('x'); });
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::new();
        let outer = Promise::new();
        outer.resolve(&mut queue, Value::Promise(inner.clone()));
        outer.then(&mut queue, Some(log_handler(&log, "outer:")), None);

        let resolver = inner.clone();
        let tick_log = log.clone();
        queue.enqueue(move |queue| {
            tick_log.borrow_mut().push("tick".into());
            resolver.resolve(queue, Value::string("x"));
        });
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_thenable_rejected_source() -> (String, String) {
        let source = r#"
const log = [];
setUnhandledRejectionCallback((promise, reason) => log.push('unhandled:' + reason));
const inner = new Promise((resolve, reject) => reject('bad'));
const outer = new Promise(resolve => resolve(inner));
outer.catch(reason => log.push('caught:' + reason));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        queue.set_unhandled_rejection_callback({
            let log = log.clone();
            move |_queue, _promise, reason| {
                log.borrow_mut().push(format!("unhandled:{}", text(reason)));
            }
        });

        let inner = Promise::new();
        inner.reject(&mut queue, Value::string("bad"));
        let outer = Promise::new();
        outer.resolve(&mut queue, Value::Promise(inner));
        outer.then(&mut queue, None, Some(log_handler(&log, "caught:")));
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_self_resolution() -> (String, String) {
        let source = r#"
const log = [];
let resolvePromise;
const promise = new Promise(resolve => { resolvePromise = resolve; });
resolvePromise(promise);
promise.catch(error => log.push(error.name + ': ' + error.message));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let promise = Promise::new();
        promise.resolve(&mut queue, Value::Promise(promise.clone()));
        promise.then(&mut queue, None, Some(log_handler(&log, "")));
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_handler_throw() -> (String, String) {
        let source = r#"
const log = [];
Promise.resolve().then(() => { log.push('throw'); throw 'boom'; }).then(null, e => log.push('caught:' + e));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let _ = Promise::fulfilled(Value::Undefined)
            .then(
                &mut queue,
                Some(Rc::new({
                    let log = log.clone();
                    move |_queue, _value| {
                        log.borrow_mut().push("throw".into());
                        Completion::Throw(Value::string("boom"))
                    }
                })),
                None,
            )
            .then(&mut queue, None, Some(log_handler(&log, "caught:")));
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_returned_promise() -> (String, String) {
        let source = r#"
const log = [];
const inner = Promise.resolve('x');
Promise.resolve().then(() => inner).then(v => log.push('got:' + v));
Promise.resolve().then(() => log.push('tick'));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        let inner = Promise::fulfilled(Value::string("x"));
        let inner_result = inner.clone();
        let child = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(Rc::new(move |_queue, _value| {
                Completion::Return(Value::Promise(inner_result.clone()))
            })),
            None,
        );
        child.then(&mut queue, Some(log_handler(&log, "got:")), None);
        let _ = Promise::fulfilled(Value::Undefined).then(
            &mut queue,
            Some(literal_handler(&log, "tick")),
            None,
        );
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_unhandled_later_handling() -> (String, String) {
        let source = r#"
const log = [];
setUnhandledRejectionCallback((promise, reason) => log.push('unhandled:' + reason));
const promise = Promise.reject('x');
drainMicrotasks();
log.push('checkpoint1');
promise.catch(reason => log.push('handled:' + reason));
drainMicrotasks();
log.push('checkpoint2');
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        queue.set_unhandled_rejection_callback({
            let log = log.clone();
            move |_queue, _promise, reason| {
                log.borrow_mut().push(format!("unhandled:{}", text(reason)));
            }
        });

        let promise = Promise::new();
        promise.reject(&mut queue, Value::string("x"));
        queue.perform_checkpoint();
        log.borrow_mut().push("checkpoint1".into());
        promise.then(&mut queue, None, Some(log_handler(&log, "handled:")));
        queue.perform_checkpoint();
        log.borrow_mut().push("checkpoint2".into());

        (source.to_string(), log.borrow().join("|"))
    }

    fn scenario_handled_before_checkpoint() -> (String, String) {
        let source = r#"
const log = [];
setUnhandledRejectionCallback((promise, reason) => log.push('unhandled:' + reason));
const promise = Promise.reject('y');
promise.catch(reason => log.push('handled:' + reason));
drainMicrotasks();
print(log.join('|'));
"#;

        let log = new_log();
        let mut queue = MicrotaskQueue::new();
        queue.set_unhandled_rejection_callback({
            let log = log.clone();
            move |_queue, _promise, reason| {
                log.borrow_mut().push(format!("unhandled:{}", text(reason)));
            }
        });

        let promise = Promise::new();
        promise.reject(&mut queue, Value::string("y"));
        promise.then(&mut queue, None, Some(log_handler(&log, "handled:")));
        queue.perform_checkpoint();

        (source.to_string(), log.borrow().join("|"))
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_order_against_native_jsc() {
        let jsc = PathBuf::from(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));

        let scenarios = [
            ("fifo_reentrant", scenario_fifo_reentrant()),
            ("registration_order", scenario_registration_order()),
            ("settle_pending", scenario_settle_pending()),
            ("thenable_fulfilled", scenario_thenable_fulfilled_source()),
            ("thenable_pending", scenario_thenable_pending_source()),
            (
                "thenable_pending_reaction",
                scenario_thenable_pending_reaction(),
            ),
            ("thenable_rejected", scenario_thenable_rejected_source()),
            ("self_resolution", scenario_self_resolution()),
            ("handler_throw", scenario_handler_throw()),
            ("returned_promise", scenario_returned_promise()),
            ("unhandled_later", scenario_unhandled_later_handling()),
            ("handled_before", scenario_handled_before_checkpoint()),
        ];

        for (name, (source, rust_log)) in scenarios {
            let jsc_log = run_jsc(&jsc, name, &source);
            assert_eq!(rust_log, jsc_log, "native JSC order differs for {name}");
        }
    }
}
