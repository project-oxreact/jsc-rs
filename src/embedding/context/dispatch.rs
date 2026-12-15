// SPDX-License-Identifier: BSD-3-Clause
//! Send handles and owned primitive results through the channel. The evaluator yields before
//! calling C, leaving the worker free to service synchronous reentry.

use super::{Arc, Evaluated, Failure, OpaqueJSContext, RuntimeValue};
use crate::compiler::{
    Persistent, PersistentOutcome as Outcome, PersistentStep as Step, SourceOrigin,
};
use crate::embedding::{INSTRUCTION_BUDGET, evaluator::Evaluator, ffi};
use crate::interpreter::Error;
use std::time::{Duration, Instant};
mod stats;
pub(in crate::embedding) use stats::ScriptStats;

/// Inline storage for up to 4 handle IDs, avoiding heap allocation on hot calls.
pub(in crate::embedding) enum SmallIds {
    Inline([usize; 4], u8),
    Heap(Vec<usize>),
}

impl SmallIds {
    pub(in crate::embedding) fn from_slice(ids: &[usize]) -> Self {
        if ids.len() <= 4 {
            let mut buf = [0usize; 4];
            buf[..ids.len()].copy_from_slice(ids);
            Self::Inline(buf, ids.len() as u8)
        } else {
            Self::Heap(ids.to_vec())
        }
    }

    pub(in crate::embedding) fn as_slice(&self) -> &[usize] {
        match self {
            Self::Inline(buf, len) => &buf[..usize::from(*len)],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

impl From<Vec<usize>> for SmallIds {
    fn from(vec: Vec<usize>) -> Self {
        if vec.len() <= 4 {
            Self::from_slice(&vec)
        } else {
            Self::Heap(vec)
        }
    }
}

impl std::ops::Deref for SmallIds {
    type Target = [usize];
    fn deref(&self) -> &[usize] {
        self.as_slice()
    }
}

pub(super) enum Action {
    Begin(Vec<u16>, Option<usize>, SourceOrigin),
    Operator(Vec<u16>),
    Call {
        function: usize,
        receiver: usize,
        args: SmallIds,
    },
    Object(usize, super::objects::live::Operation),
    Resume(Result<usize, usize>),
}

pub(in crate::embedding) struct Callback {
    pub(in crate::embedding) function: usize,
    pub(in crate::embedding) receiver: usize,
    pub(in crate::embedding) args: SmallIds,
    /// Entered by `new`.
    pub(in crate::embedding) construct: bool,
}

// Intermediate strings from ToPrimitive and JSON must not become
// permanent entries in the C handle table. Preserve this choice on Resume.
#[derive(Clone, Copy)]
enum Output {
    Handle { keep_thrown: bool },
    Primitive { limit: usize },
}

pub(in crate::embedding) enum Reply {
    Done(Evaluated),
    Primitive(Option<super::Value>),
    Host(Callback),
}

pub(in crate::embedding) struct Script<'a> {
    context: &'a OpaqueJSContext,
    action: Action,
    output: Output,
    queued: Option<(Instant, Duration)>,
}

struct CompletionTimer<'a>(Instant, &'a mut Duration);

impl Drop for CompletionTimer<'_> {
    fn drop(&mut self) {
        *self.1 += self.0.elapsed();
    }
}

impl Script<'_> {
    pub(in crate::embedding) fn run(
        self,
        session: &mut Persistent,
        stats: &mut ScriptStats,
    ) -> Result<Reply, Failure> {
        let start = self.queued.map(|(queued, reserve)| {
            let now = Instant::now();
            stats.reserve += reserve;
            stats.steps += 1;
            stats.queued += now - queued;
            if matches!(self.action, Action::Call { .. }) {
                stats.queue += now - queued;
                stats.calls += 1;
            }
            now
        });
        let begin = matches!(self.action, Action::Begin(..) | Action::Operator(_));
        let resume = matches!(self.action, Action::Resume(_));
        // A numeric result already issued by this context needs no
        // conversion on a direct return. Throws, objects and callbacks that
        // reentered the VM always settle through the full resume path.
        #[cfg(feature = "baseline-jit")]
        if let Action::Resume(Ok(id)) = &self.action
            && matches!(self.output, Output::Handle { .. })
            && OpaqueJSContext::issued_number(self.context.id, *id).is_some()
            && session.finish_scalar_tail()
        {
            if let Some(start) = start {
                stats.resumes += 1;
                stats.resume += start.elapsed();
                stats.handles.primitives += 1;
                stats.handles.exports += 1;
            }
            return Ok(Reply::Done(Evaluated::Normal(*id)));
        }
        let result = self
            .context
            .advance(session, self.action, self.output, stats, start);
        if let Some(start) = start {
            if begin {
                stats.begins += 1;
                stats.startup += start.elapsed();
            } else if resume {
                stats.resumes += 1;
                stats.resume += start.elapsed();
            }
            match result {
                Ok(Reply::Host(_)) => stats.yields += 1,
                Ok(Reply::Done(Evaluated::Thrown(_) | Evaluated::Discarded)) => stats.throws += 1,
                Err(_) => stats.failures += 1,
                _ => {}
            }
        }
        result
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn call_script(
        self: &Arc<Self>,
        function: usize,
        receiver: usize,
        args: impl Into<SmallIds>,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        self.drive(
            Action::Call {
                function,
                receiver,
                args: args.into(),
            },
            keep_thrown,
        )
    }

    pub(super) fn drive(
        self: &Arc<Self>,
        action: Action,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        match self.request(action, Output::Handle { keep_thrown }) {
            Ok(Reply::Done(value)) => Ok(value),
            Ok(_) => Err(Failure::Execution),
            Err(Failure::Overflow) if keep_thrown => self.overflow().map(Evaluated::Thrown),
            Err(Failure::Overflow) => Ok(Evaluated::Discarded),
            Err(failure) => Err(failure),
        }
    }

    pub(super) fn drive_primitive(
        self: &Arc<Self>,
        action: Action,
        limit: usize,
    ) -> Result<Option<super::Value>, Failure> {
        match self.request(action, Output::Primitive { limit }) {
            Ok(Reply::Primitive(value)) => Ok(value),
            Ok(Reply::Done(Evaluated::Thrown(id))) => Err(Failure::Thrown(id)),
            Err(Failure::Overflow) => Err(Failure::Thrown(self.overflow()?)),
            Ok(_) => Err(Failure::Execution),
            Err(failure) => Err(failure),
        }
    }

    /// The RangeError of an overflow which left no frame to hold it. It is
    /// made here, outside the evaluator thread which reported it.
    fn overflow(&self) -> Result<usize, Failure> {
        self.make_range_error("Maximum call stack size exceeded.")
    }

    fn request(self: &Arc<Self>, mut action: Action, output: Output) -> Result<Reply, Failure> {
        let evaluator = self
            .evaluator
            .get_or_init(Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)?;
        let waiting = evaluator.profile.then(Instant::now);
        let request = evaluator.request()?;
        let mut reserve = waiting.map(|t| t.elapsed());
        loop {
            let queued = evaluator
                .profile
                .then(|| (Instant::now(), reserve.take().unwrap_or_default()));
            let reply = request.script(Script {
                context: self,
                action,
                output,
                queued,
            })?;
            match reply {
                Reply::Done(_) | Reply::Primitive(_) => return Ok(reply),
                Reply::Host(callback) => {
                    action = Action::Resume(ffi::invoke_host(self, self.id, callback));
                }
            }
        }
    }

    fn advance(
        &self,
        session: &mut Persistent,
        action: Action,
        output: Output,
        stats: &mut ScriptStats,
        start: Option<Instant>,
    ) -> Result<Reply, Failure> {
        let profile = start.is_some();
        let call = matches!(action, Action::Call { .. });
        let handles = &mut stats.handles;
        let mut step = match action {
            Action::Operator(source) => session.begin_operator(&source, INSTRUCTION_BUDGET),
            Action::Begin(source, None, origin) => {
                session.set_request_origin(origin);
                session.begin(&source, INSTRUCTION_BUDGET)
            }
            Action::Begin(source, Some(id), origin) => {
                let receiver = handles.import(self, session, id, profile)?;
                session.set_request_origin(origin);
                session.begin_with_receiver(&source, receiver, INSTRUCTION_BUDGET)
            }
            Action::Call {
                function,
                receiver,
                args,
            } => {
                // Both paths enter the same cached forwarding frame. Do not
                // skip the persistent request, its FIFO drain or host yields.
                let mut lookup_done = start;
                let frame;
                let mut many;
                let (function, forwarded): (_, &[RuntimeValue]) = if let Some((callee, inline)) =
                    self.retained_call(session, function, receiver, &args, lookup_done.as_mut())
                {
                    if let Some((start, split)) = start.zip(lookup_done) {
                        stats.direct_lookup += split - start;
                        stats.direct_convert += split.elapsed();
                        stats.direct += 1;
                        handles.rooted += 2;
                        handles.primitives += args.len();
                    }
                    frame = inline;
                    (callee, &frame[..=args.len()])
                } else {
                    let callee = handles.import(self, session, function, profile)?;
                    many = Vec::with_capacity(args.len() + 1);
                    many.push(handles.import(self, session, receiver, profile)?);
                    for &id in args.as_slice() {
                        many.push(handles.import(self, session, id, profile)?);
                    }
                    (callee, &many)
                };
                let entered = start.map(|start| {
                    let now = Instant::now();
                    stats.arguments += args.len();
                    stats.imports += now - start;
                    now
                });
                let result = session.call_forwarded(function, forwarded, INSTRUCTION_BUDGET);
                if let Some(entered) = entered {
                    stats.execution += entered.elapsed();
                }
                result
            }
            Action::Object(id, op) => {
                use super::objects::live::Started;
                match op.start(self, session, id)? {
                    Started::Value(value) => return Ok(Reply::Done(Evaluated::Normal(value))),
                    Started::Step(step) => step,
                }
            }
            Action::Resume(answer) => {
                let result = match answer {
                    Ok(id) => handles.import(self, session, id, profile).map(Ok),
                    Err(id) => handles.import(self, session, id, profile).map(Err),
                };
                // Even an invalid callback result must settle its waiting frame.
                session.resume(
                    result.unwrap_or_else(|_| Err(RuntimeValue::text("invalid host result"))),
                )
            }
        };
        let _completion = start
            .filter(|_| call)
            .map(|_| CompletionTimer(Instant::now(), &mut stats.completion));
        loop {
            match step {
                Ok(Step::Done(Outcome::Value(v))) => {
                    if let Output::Primitive { limit } = output {
                        return self
                            .primitive_result(session, v, limit)
                            .map(Reply::Primitive);
                    }
                    return handles
                        .export(self, session, v, profile)
                        .map(Evaluated::Normal)
                        .map(Reply::Done);
                }
                Ok(Step::Done(Outcome::Thrown(v))) => {
                    return Ok(Reply::Done(match output {
                        Output::Handle { keep_thrown: false } => Evaluated::Discarded,
                        _ => Evaluated::Thrown(handles.export(self, session, v, profile)?),
                    }));
                }
                Ok(Step::Host(call)) => {
                    let prepare = || -> Result<Callback, Failure> {
                        let function =
                            self.host_id(session, call.id).ok_or(Failure::Unsupported)?;
                        let receiver = match call.receiver {
                            RuntimeValue::Scalar(word) if word.is_undefined_or_null() => {
                                self.global_object().ok_or(Failure::Execution)?
                            }
                            value => match handles.export(self, session, value, profile) {
                                // A proxy as new.target cannot cross into C.
                                // There it only chooses the prototype.
                                Err(_) if call.construct => function,
                                exported => exported?,
                            },
                        };
                        let args = if call.args.len() <= 4 {
                            let mut buf = [0usize; 4];
                            let len = call.args.len();
                            for (slot, v) in buf[..len].iter_mut().zip(call.args) {
                                *slot = handles.export(self, session, v, profile)?;
                            }
                            SmallIds::Inline(buf, len as u8)
                        } else {
                            let vec = call
                                .args
                                .into_iter()
                                .map(|v| handles.export(self, session, v, profile))
                                .collect::<Result<Vec<_>, _>>()?;
                            SmallIds::Heap(vec)
                        };
                        Ok(Callback {
                            function,
                            receiver,
                            args,
                            construct: call.construct,
                        })
                    };
                    match prepare() {
                        Ok(callback) => return Ok(Reply::Host(callback)),
                        Err(_) => {
                            step =
                                session.resume(Err(RuntimeValue::text("unsupported host argument")))
                        }
                    }
                }
                Err(Error::StackOverflow) => {
                    let Some(v) = session.take_overflow() else {
                        return Err(Failure::Overflow);
                    };
                    return Ok(Reply::Done(match output {
                        Output::Handle { keep_thrown: false } => Evaluated::Discarded,
                        _ => Evaluated::Thrown(handles.export(self, session, v, profile)?),
                    }));
                }
                Err(Error::Unsupported { .. } | Error::NonScalar) => {
                    return Err(Failure::Unsupported);
                }
                Err(_) => return Err(Failure::Execution),
            }
        }
    }

    pub(in crate::embedding) fn collect(self: &Arc<Self>) {
        if let Some(Some(evaluator)) = self.evaluator.get() {
            let ctx = self.clone();
            let _ = evaluator.call(move |slot| {
                if let Some(session) = slot {
                    let _ = ctx.collect_live(session);
                }
            });
        }
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn deferred_promise(self: &Arc<Self>) -> Result<[usize; 3], Failure> {
        let evaluator = self
            .evaluator
            .get_or_init(Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)?;
        let context = self.clone();
        evaluator.call(move |slot| {
            let session = slot.as_mut().ok_or(Failure::Execution)?;
            let RuntimeValue::Object(global) =
                session.global_this().map_err(|_| Failure::Execution)?
            else {
                return Err(Failure::Execution);
            };
            let [promise, resolve, reject] =
                global.deferred_promise().map_err(|_| Failure::Execution)?;
            Ok([
                context.export(session, promise)?,
                context.export(session, resolve)?,
                context.export(session, reject)?,
            ])
        })?
    }
}
