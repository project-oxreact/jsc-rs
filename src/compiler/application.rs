// SPDX-License-Identifier: BSD-3-Clause
//! A single-threaded application realm. A host can retain JS callbacks across
//! events, answer synchronous calls, and install owned scalar kernels once.
//! With `baseline-jit`, retained entries warm up automatically and share the
//! interpreter budget. Without that feature, requests use the interpreter.
//! The trusted host is responsible for bounding its own work.

use super::{Persistent, PersistentOutcome as Outcome, PersistentStep as Step};
use crate::domjit::{DirectStats, NumericKernel};
use crate::interpreter::{self, RuntimeValue};
use crate::values::ValueBits;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Cumulative activity since the retained scalar tier was enabled.
#[cfg(feature = "baseline-jit")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScalarTierStats {
    pub compiled: usize,
    pub declined: usize,
    pub returns: usize,
    pub exits: usize,
    pub budget_exits: usize,
    /// Total mapped bytes over successful compilations, including retired entries.
    pub mapped_bytes: usize,
    /// Total compilation and specialization time, including declined sites.
    pub compile_time: Duration,
    /// Calls completed by a guarded integer expression.
    pub reductions: usize,
    /// Direct host yields, including those that later reenter or throw.
    pub host_forwards: usize,
}

/// A result rooted in its original realm. Only its owner can invoke it.
#[derive(Debug, Clone)]
pub struct Handle {
    owner: Rc<()>,
    value: Rc<RuntimeValue>,
}

impl Handle {
    pub fn value(&self) -> &RuntimeValue {
        &self.value
    }
}

/// Inputs from the host cannot introduce foreign cells or internal VM words.
#[derive(Debug, Clone)]
pub enum Primitive {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Text(String),
}

impl Primitive {
    fn to_value(&self) -> RuntimeValue {
        match self {
            Self::Undefined => ValueBits::UNDEFINED,
            Self::Null => ValueBits::NULL,
            Self::Boolean(b) => ValueBits::from_bool(*b),
            Self::Number(n) => ValueBits::from_number_purified(*n),
            Self::Text(s) => return RuntimeValue::text(s),
        }
        .into()
    }
}

#[derive(Debug)]
pub enum Error {
    ForeignHandle,
    DuplicateName,
    Thrown(Handle),
    Engine(interpreter::Error),
}

impl From<interpreter::Error> for Error {
    fn from(value: interpreter::Error) -> Self {
        Self::Engine(value)
    }
}

#[derive(Debug)]
pub struct Rejection {
    pub kind: crate::modules::RejectionKind,
    pub promise: Handle,
    pub reason: Handle,
}

// Optional per-realm telemetry. The host and its resumes are timed apart
// from the first VM entry. No clock reads when profiling is disabled.
#[derive(Default)]
struct ApplicationStats {
    calls: usize,
    arguments: usize,
    begins: usize,
    callbacks: usize,
    roots: usize,
    reused: usize,
    throws: usize,
    begin: Duration,
    convert: Duration,
    enter: Duration,
    host: Duration,
    resume: Duration,
    root: Duration,
}

impl Drop for ApplicationStats {
    fn drop(&mut self) {
        eprintln!(
            "jsc-rs application=1 calls={} arguments={} begins={} callbacks={} roots={} reused={} throws={}",
            self.calls,
            self.arguments,
            self.begins,
            self.callbacks,
            self.roots,
            self.reused,
            self.throws
        );
        eprintln!(
            "jsc-rs begin_ns={} convert_ns={} execution_ns={} host_ns={} resume_ns={} root_ns={}",
            self.begin.as_nanos(),
            self.convert.as_nanos(),
            self.enter.as_nanos(),
            self.host.as_nanos(),
            self.resume.as_nanos(),
            self.root.as_nanos()
        );
    }
}

pub struct Context<H> {
    profile: Option<Box<ApplicationStats>>,
    owner: Rc<()>,
    scalar_result: Option<Rc<RuntimeValue>>,
    session: Persistent,
    host: H,
    first_host: u32,
    manual: bool,
}

impl Persistent {
    pub(crate) fn begin_operator(
        &mut self,
        source: &[u16],
        budget: usize,
    ) -> Result<Step, interpreter::Error> {
        self.inner.begin_operator(
            source,
            budget,
            super::shell_print(),
            super::host_call(&mut self.zone),
        )
    }

    pub(crate) fn operator_stats(&self) -> (usize, usize) {
        self.inner.operator_stats()
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn finish_scalar_tail(&mut self) -> bool {
        self.inner.finish_scalar_tail()
    }

    // Keep the interpreter and host adapter inside the library. Calling the
    // generic interpreter from Context<H> can generate another copy of the
    // VM loop in each application binary.
    pub(crate) fn call_forwarded(
        &mut self,
        function: RuntimeValue,
        forwarded: &[RuntimeValue],
        budget: usize,
    ) -> Result<Step, interpreter::Error> {
        self.inner.call_forwarded(
            function,
            forwarded,
            budget,
            super::shell_print(),
            super::host_call(&mut self.zone),
        )
    }
}

impl<H: FnMut(usize, &[RuntimeValue]) -> Result<Primitive, Primitive>> Context<H> {
    /// Install non-constructible host globals by (name, length). The host
    /// receives the index in this list and the actual arguments. Returning
    /// Err throws the supplied primitive at the call site in JavaScript.
    pub fn new(globals: &[(&str, u32)], kernels: &[NumericKernel], host: H) -> Result<Self, Error> {
        Self::create(globals, kernels, host, false)
    }

    /// Let the host choose each microtask checkpoint, including the one
    /// after startup. Installs queueMicrotask on the same FIFO as promises.
    pub fn with_checkpoints(
        globals: &[(&str, u32)],
        kernels: &[NumericKernel],
        host: H,
    ) -> Result<Self, Error> {
        Self::create(globals, kernels, host, true)
    }

    fn create(
        globals: &[(&str, u32)],
        kernels: &[NumericKernel],
        host: H,
        manual: bool,
    ) -> Result<Self, Error> {
        let mut names = std::collections::HashSet::new();
        if manual {
            names.insert("queueMicrotask");
        }
        for name in globals
            .iter()
            .map(|g| g.0)
            .chain(kernels.iter().map(|k| k.name.as_str()))
        {
            if !names.insert(name) {
                return Err(Error::DuplicateName);
            }
        }
        let mut session = Persistent::new().ok_or(interpreter::Error::Heap)?;
        if manual {
            session.set_manual_microtasks(true)?;
            let name: Vec<_> = "queueMicrotask".encode_utf16().collect();
            let function = session.embedded_function(u32::MAX, &name, 1., false)?;
            session.define_global_builtin(&name, &function)?;
        }
        session.inner.install_kernels(kernels)?;
        let first_host = u32::try_from(kernels.len()).map_err(|_| interpreter::Error::Heap)?;
        for (index, &(name, length)) in globals.iter().enumerate() {
            let id = u32::try_from(index)
                .ok()
                .and_then(|i| first_host.checked_add(i))
                .filter(|&id| id != u32::MAX)
                .ok_or(interpreter::Error::Heap)?;
            let name: Vec<_> = name.encode_utf16().collect();
            let function = session.embedded_function(id, &name, length.into(), false)?;
            session.define_global_builtin(&name, &function)?;
        }
        Ok(Self {
            profile: std::env::var_os("JSCRS_HOST_STATS").map(|_| Box::default()),
            owner: Rc::new(()),
            scalar_result: None,
            session,
            host,
            first_host,
            manual,
        })
    }

    /// Admit at most max_jobs from the FIFO, subject to a shared instruction
    /// budget. On a thrown callback the host may drain the remaining jobs later.
    pub fn checkpoint(&mut self, max_jobs: usize, budget: usize) -> Result<usize, Error> {
        self.check_ready()?;
        let step = self.session.microtask_checkpoint(max_jobs, budget)?;
        // A successful checkpoint exposes only the job count. Keep throws
        // rooted, but do not allocate a handle for the discarded result.
        self.drive(step)?;
        Ok(self.session.checkpoint_jobs())
    }

    pub fn pending_microtasks(&self) -> usize {
        self.session.pending_microtasks()
    }

    pub fn remaining_instructions(&self) -> usize {
        self.session.remaining_instructions()
    }

    /// Full collection also traces lexical parents of live callback handles.
    pub fn collect(&mut self) -> Result<usize, Error> {
        self.check_ready()?;
        Ok(self.session.collect(&[])?)
    }

    pub fn set_rejection_tracking(&mut self, enabled: bool) -> Result<(), Error> {
        Ok(self.session.set_rejection_tracking(enabled)?)
    }

    /// Drain observations regularly when tracking is enabled. Only Unhandled
    /// means the rejection survived a complete microtask checkpoint.
    pub fn take_rejection_events(&mut self) -> Vec<Rejection> {
        let events = self.session.take_rejection_events();
        let mut result: Vec<Rejection> = Vec::with_capacity(events.len());
        for event in events {
            // Reject often immediately precedes Handle or Unhandled. A settled
            // promise has one immutable reason, so both roots can be shared.
            let (promise, reason) = match result.last() {
                Some(last) if last.promise.value() == &event.promise => {
                    (last.promise.clone(), last.reason.clone())
                }
                _ => (self.root(event.promise), self.root(event.reason)),
            };
            result.push(Rejection {
                kind: event.kind,
                promise,
                reason,
            });
        }
        result
    }

    /// Enable or disable the retained tier for repeated callback bodies.
    /// Disabling releases cached code and resets the counters.
    #[cfg(feature = "baseline-jit")]
    pub fn set_scalar_tier(&mut self, enabled: bool) {
        self.session.inner.set_scalar_tier(enabled);
    }

    /// Counters are zero when execution is interpreter-only.
    #[cfg(feature = "baseline-jit")]
    pub fn scalar_tier_stats(&self) -> ScalarTierStats {
        self.session.inner.scalar_tier_stats()
    }

    pub fn stats(&self) -> DirectStats {
        self.session.direct_stats()
    }

    pub fn evaluate(&mut self, source: &[u16], budget: usize) -> Result<Handle, Error> {
        self.check_ready()?;
        let start = self.profile.as_ref().map(|_| Instant::now());
        let step = self.session.begin(source, budget);
        if let (Some(stats), Some(start)) = (&mut self.profile, start) {
            stats.begins += 1;
            stats.begin += start.elapsed();
        }
        self.finish(step?)
    }

    /// Invoke an event callback with undefined as the receiver.
    pub fn call(
        &mut self,
        function: &Handle,
        args: &[Primitive],
        budget: usize,
    ) -> Result<Handle, Error> {
        if !Rc::ptr_eq(&self.owner, &function.owner) {
            return Err(Error::ForeignHandle);
        }
        self.check_ready()?;
        let start = self.profile.as_ref().map(|_| Instant::now());
        // ForwardBound takes the receiver as its first argument. Build that
        // layout once, on the stack for common signatures.
        let receiver = ValueBits::UNDEFINED.into();
        let mut many;
        let forwarded: &[RuntimeValue] = match args {
            [] => &[receiver],
            [a] => &[receiver, a.to_value()],
            [a, b] => &[receiver, a.to_value(), b.to_value()],
            [a, b, c] => &[receiver, a.to_value(), b.to_value(), c.to_value()],
            _ => {
                many = Vec::with_capacity(args.len() + 1);
                many.push(receiver);
                many.extend(args.iter().map(Primitive::to_value));
                &many
            }
        };
        let function = function.value().clone();
        let entered = self.profile.as_mut().zip(start).map(|(stats, start)| {
            let now = Instant::now();
            stats.calls += 1;
            stats.arguments += args.len();
            stats.convert += now - start;
            now
        });
        let step = self.session.call_forwarded(function, forwarded, budget);
        if let (Some(stats), Some(entered)) = (&mut self.profile, entered) {
            stats.enter += entered.elapsed();
        }
        self.finish(step?)
    }

    fn check_ready(&self) -> Result<(), Error> {
        // A host panic caught by the embedder may have left a request open.
        if self.session.is_suspended() {
            return Err(Error::Engine(interpreter::Error::Heap));
        }
        Ok(())
    }

    fn root(&mut self, value: RuntimeValue) -> Handle {
        let start = self.profile.as_ref().map(|_| Instant::now());
        let owner = Rc::clone(&self.owner);
        // Reuse storage only after the last handle (including clones) is
        // dropped. The spare slot must never retain a heap cell.
        if let RuntimeValue::Scalar(bits) = value
            && let Some(slot) = &mut self.scalar_result
            && let Some(RuntimeValue::Scalar(previous)) = Rc::get_mut(slot)
        {
            *previous = bits;
            let handle = Handle {
                owner,
                value: Rc::clone(slot),
            };
            if let (Some(stats), Some(start)) = (&mut self.profile, start) {
                stats.roots += 1;
                stats.reused += 1;
                stats.root += start.elapsed();
            }
            return handle;
        }
        let value = Rc::new(value);
        match *value {
            RuntimeValue::Scalar(_) => self.scalar_result = Some(Rc::clone(&value)),
            RuntimeValue::Object(_) => self.session.inner.track_handle(&value),
            _ => {}
        }
        if let (Some(stats), Some(start)) = (&mut self.profile, start) {
            stats.roots += 1;
            stats.root += start.elapsed();
        }
        Handle { owner, value }
    }

    fn finish(&mut self, step: Step) -> Result<Handle, Error> {
        let value = self.drive(step)?;
        Ok(self.root(value))
    }

    fn drive(&mut self, mut step: Step) -> Result<RuntimeValue, Error> {
        loop {
            match step {
                Step::Done(Outcome::Value(value)) => return Ok(value),
                Step::Done(Outcome::Thrown(value)) => {
                    if let Some(stats) = &mut self.profile {
                        stats.throws += 1;
                    }
                    return Err(Error::Thrown(self.root(value)));
                }
                Step::Host(call) if self.manual && call.id == u32::MAX => {
                    let undefined = RuntimeValue::from(ValueBits::UNDEFINED);
                    let callback = call
                        .args
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| undefined.clone());
                    let answer = match self.session.enqueue_microtask(callback) {
                        Ok(()) => Ok(undefined),
                        Err(interpreter::Error::Thrown { value, .. }) => Err(value),
                        Err(error) => return Err(error.into()),
                    };
                    step = self.session.resume(answer)?;
                }
                Step::Host(call) => {
                    let index = call
                        .id
                        .checked_sub(self.first_host)
                        .ok_or(interpreter::Error::Heap)?;
                    let start = self.profile.as_ref().map(|_| Instant::now());
                    let answer = (self.host)(index as usize, &call.args);
                    let answer = answer
                        .as_ref()
                        .map(Primitive::to_value)
                        .map_err(Primitive::to_value);
                    let entered = self.profile.as_mut().zip(start).map(|(stats, start)| {
                        let now = Instant::now();
                        stats.callbacks += 1;
                        stats.host += now - start;
                        now
                    });
                    let next = self.session.resume(answer);
                    if let (Some(stats), Some(entered)) = (&mut self.profile, entered) {
                        stats.resume += entered.elapsed();
                    }
                    step = next?;
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn recursive_host_requests_preserve_thrown_closures_and_waiting_frames() {
    let mut app = Context::new(&[("down", 1)], &[], |_, _| unreachable!()).unwrap();
    let source = r#"(function dive(a, b, c) {
        "use strict";
        const n = arguments.length;
        const local = {sum: n + (a || 0) + (b || 0) + (c || 0)};
        if (!n) throw () => local.sum + 40;
        try { return down(n); }
        catch (read) {
            if (n === 3) return read() + local.sum;
            throw () => read() + local.sum;
        }
    })"#;
    let dive = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 5000)
        .unwrap();
    let args = [
        Primitive::Undefined.to_value(),
        Primitive::Number(1.).to_value(),
        Primitive::Number(2.).to_value(),
        Primitive::Number(3.).to_value(),
    ];
    // Drive the host protocol explicitly. Only Persistent accepts nested
    // requests, and they must use the outer budget even when passed zero.
    let mut step = app
        .session
        .call_forwarded(dive.value().clone(), &args, 5000)
        .unwrap();
    let until_host = 5000 - app.remaining_instructions();
    for n in (1..=3).rev() {
        let Step::Host(call) = step else {
            panic!("missing host call")
        };
        assert_eq!(
            call.args[0].as_scalar().unwrap().as_number(),
            Some(n as f64)
        );
        assert!(matches!(
            app.call(&dive, &[], 5000),
            Err(Error::Engine(interpreter::Error::Heap))
        ));
        app.session.collect(&[]).unwrap();
        step = app
            .session
            .call_forwarded(dive.value().clone(), &args[..n], 0)
            .unwrap();
    }
    for _ in 0..3 {
        let Err(Error::Thrown(read)) = app.finish(step) else {
            panic!("expected thrown closure")
        };
        app.session.collect(&[]).unwrap();
        step = app.session.resume(Err(read.value().clone())).unwrap();
    }
    let result = app.finish(step).unwrap();
    app.collect().unwrap();
    assert_eq!(result.value().as_scalar().unwrap().as_number(), Some(56.));
    // Stop exactly at the first host call. Reentry must not refill the
    // shared budget, and the pending answer must see the same failure.
    let step = app
        .session
        .call_forwarded(dive.value().clone(), &args, until_host)
        .unwrap();
    assert!(matches!(step, Step::Host(_)));
    assert_eq!(app.remaining_instructions(), 0);
    let nested = app
        .session
        .call_forwarded(dive.value().clone(), &args[..1], 5000);
    assert!(matches!(nested, Err(interpreter::Error::BudgetExceeded(_))));
    assert!(matches!(
        app.session.resume(Ok(result.value().clone())),
        Err(interpreter::Error::BudgetExceeded(_))
    ));
    app.collect().unwrap();
    let Err(Error::Thrown(read)) = app.call(&dive, &[], 5000) else {
        panic!("missing closure after recovery")
    };
    app.collect().unwrap();
    let recovered = app.call(&read, &[], 5000).unwrap();
    assert_eq!(
        recovered.value().as_scalar().unwrap().as_number(),
        Some(40.)
    );
    assert_eq!(result.value().as_scalar().unwrap().as_number(), Some(56.));
}

#[cfg(test)]
#[test]
fn checkpoint_preserves_the_scalar_slot_and_shares_rejection_roots() {
    let mut app = Context::with_checkpoints(&[], &[], |_, _| unreachable!()).unwrap();
    app.set_rejection_tracking(true).unwrap();
    let source = "Promise.reject(42); 7";
    let live = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 5000)
        .unwrap();
    assert_eq!(app.checkpoint(0, 5000).unwrap(), 0);
    assert!(Rc::ptr_eq(app.scalar_result.as_ref().unwrap(), &live.value));

    let events = app.take_rejection_events();
    let [reject, unhandled] = events.as_slice() else {
        panic!("expected both notifications");
    };
    assert!(Rc::ptr_eq(&reject.promise.value, &unhandled.promise.value));
    assert!(Rc::ptr_eq(&reject.reason.value, &unhandled.reason.value));
    assert_eq!(live.value().as_scalar().unwrap().as_number(), Some(7.));
    assert_eq!(
        reject.reason.value().as_scalar().unwrap().as_number(),
        Some(42.)
    );
}
