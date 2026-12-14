// SPDX-License-Identifier: BSD-3-Clause
//! A single-threaded application realm. A host can retain JS callbacks across
//! events, answer synchronous calls, and install owned scalar kernels once.
//! Requests use the interpreter by default. Opt-in scalar entries share its budget.
//! The trusted host is responsible for bounding its own work.

use super::{Persistent, PersistentOutcome as Outcome, PersistentStep as Step};
use crate::domjit::{DirectStats, NumericKernel};
use crate::interpreter::{self, RuntimeValue};
use crate::values::ValueBits;
use std::rc::Rc;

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

pub struct Context<H> {
    owner: Rc<()>,
    scalar_result: Option<Rc<RuntimeValue>>,
    session: Persistent,
    host: H,
    first_host: u32,
    manual: bool,
}

impl Persistent {
    // Keep the interpreter and host adapter inside the library. Calling the
    // generic interpreter from Context<H> can generate another copy of the
    // VM loop in each application binary.
    fn call_application(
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
        self.finish(step)?;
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
        self.session
            .take_rejection_events()
            .into_iter()
            .map(|e| Rejection {
                kind: e.kind,
                promise: self.root(e.promise),
                reason: self.root(e.reason),
            })
            .collect()
    }

    /// Opt into baseline compilation for repeated scalar callback bodies.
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
        let step = self.session.begin(source, budget)?;
        self.finish(step)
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
        let step = self
            .session
            .call_application(function.value().clone(), forwarded, budget)?;
        self.finish(step)
    }

    fn check_ready(&self) -> Result<(), Error> {
        // A host panic caught by the embedder may have left a request open.
        if self.session.is_suspended() {
            return Err(Error::Engine(interpreter::Error::Heap));
        }
        Ok(())
    }

    fn root(&mut self, value: RuntimeValue) -> Handle {
        let owner = Rc::clone(&self.owner);
        // Reuse storage only after the last handle (including clones) is
        // dropped. The spare slot must never retain a heap cell.
        if let RuntimeValue::Scalar(bits) = value
            && let Some(slot) = &mut self.scalar_result
            && let Some(RuntimeValue::Scalar(previous)) = Rc::get_mut(slot)
        {
            *previous = bits;
            return Handle {
                owner,
                value: Rc::clone(slot),
            };
        }
        let value = Rc::new(value);
        match *value {
            RuntimeValue::Scalar(_) => self.scalar_result = Some(Rc::clone(&value)),
            RuntimeValue::Object(_) => self.session.inner.track_handle(&value),
            _ => {}
        }
        Handle { owner, value }
    }

    fn finish(&mut self, mut step: Step) -> Result<Handle, Error> {
        loop {
            match step {
                Step::Done(Outcome::Value(value)) => return Ok(self.root(value)),
                Step::Done(Outcome::Thrown(value)) => return Err(Error::Thrown(self.root(value))),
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
                    let answer = (self.host)(index as usize, &call.args);
                    step = self.session.resume(
                        answer
                            .as_ref()
                            .map(Primitive::to_value)
                            .map_err(Primitive::to_value),
                    )?;
                }
            }
        }
    }
}
