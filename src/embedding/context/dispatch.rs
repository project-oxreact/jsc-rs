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

pub(super) enum Action {
    Begin(Vec<u16>, Option<usize>, SourceOrigin),
    Operator(Vec<u16>),
    Call {
        function: usize,
        receiver: usize,
        args: Vec<usize>,
    },
    Object(usize, super::objects::live::Operation),
    Resume(Result<usize, usize>),
}

pub(in crate::embedding) struct Callback {
    pub(in crate::embedding) function: usize,
    pub(in crate::embedding) receiver: usize,
    pub(in crate::embedding) args: Vec<usize>,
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

pub(in crate::embedding) struct Script {
    context: Arc<OpaqueJSContext>,
    action: Action,
    output: Output,
    queued: Option<Instant>,
}

// Worker-local counters for retained script calls. Begin and Resume steps
// are separate from calls, so startup and suspended host time are excluded.
#[derive(Default)]
pub(in crate::embedding) struct ScriptStats {
    calls: usize,
    arguments: usize,
    direct: usize,
    queue: Duration,
    imports: Duration,
    execution: Duration,
    completion: Duration,
}

struct CompletionTimer<'a>(Instant, &'a mut Duration);

impl Drop for CompletionTimer<'_> {
    fn drop(&mut self) {
        *self.1 += self.0.elapsed();
    }
}

impl ScriptStats {
    pub(in crate::embedding) fn report(&self) {
        eprintln!(
            "jsc-rs calls={} arguments={} queue_ns={} import_ns={} execution_ns={} completion_ns={}",
            self.calls,
            self.arguments,
            self.queue.as_nanos(),
            self.imports.as_nanos(),
            self.execution.as_nanos(),
            self.completion.as_nanos()
        );
        eprintln!(
            "jsc-rs direct={} fallback={}",
            self.direct,
            self.calls - self.direct
        );
    }
}

impl Script {
    pub(in crate::embedding) fn run(
        self,
        session: &mut Persistent,
        stats: &mut ScriptStats,
    ) -> Result<Reply, Failure> {
        let start = self.queued.map(|queued| {
            let now = Instant::now();
            stats.queue += now - queued;
            stats.calls += 1;
            now
        });
        self.context
            .advance(session, self.action, self.output, stats, start)
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn call_script(
        self: &Arc<Self>,
        function: usize,
        receiver: usize,
        args: Vec<usize>,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        self.drive(
            Action::Call {
                function,
                receiver,
                args,
            },
            keep_thrown,
        )
    }

    pub(super) fn drive(
        self: &Arc<Self>,
        action: Action,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        match self.request(action, Output::Handle { keep_thrown })? {
            Reply::Done(value) => Ok(value),
            _ => Err(Failure::Execution),
        }
    }

    pub(super) fn drive_primitive(
        self: &Arc<Self>,
        action: Action,
        limit: usize,
    ) -> Result<Option<super::Value>, Failure> {
        match self.request(action, Output::Primitive { limit })? {
            Reply::Primitive(value) => Ok(value),
            Reply::Done(Evaluated::Thrown(id)) => Err(Failure::Thrown(id)),
            _ => Err(Failure::Execution),
        }
    }

    fn request(self: &Arc<Self>, mut action: Action, output: Output) -> Result<Reply, Failure> {
        let evaluator = self
            .evaluator
            .get_or_init(Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)?;
        let request = evaluator.request()?;
        loop {
            let queued =
                (evaluator.profile && matches!(action, Action::Call { .. })).then(Instant::now);
            let reply = request.script(Script {
                context: self.clone(),
                action,
                output,
                queued,
            })?;
            match reply {
                Reply::Done(_) | Reply::Primitive(_) => return Ok(reply),
                Reply::Host(callback) => {
                    action = Action::Resume(ffi::invoke_host(self.id, callback));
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
        let mut step = match action {
            Action::Operator(source) => session.begin_operator(&source, INSTRUCTION_BUDGET),
            Action::Begin(source, None, origin) => {
                session.set_request_origin(origin);
                session.begin(&source, INSTRUCTION_BUDGET)
            }
            Action::Begin(source, Some(id), origin) => {
                let receiver = self.import(session, id)?;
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
                let frame;
                let mut many;
                let (function, forwarded): (_, &[RuntimeValue]) = if let Some((callee, inline)) =
                    self.retained_call(session, function, receiver, &args)
                {
                    if start.is_some() {
                        stats.direct += 1;
                    }
                    frame = inline;
                    (callee, &frame[..=args.len()])
                } else {
                    let callee = self.import(session, function)?;
                    many = Vec::with_capacity(args.len() + 1);
                    many.push(self.import(session, receiver)?);
                    for &id in &args {
                        many.push(self.import(session, id)?);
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
                    Ok(id) => self.import(session, id).map(Ok),
                    Err(id) => self.import(session, id).map(Err),
                };
                // Even an invalid callback result must settle its waiting frame.
                session.resume(
                    result.unwrap_or_else(|_| Err(RuntimeValue::text("invalid host result"))),
                )
            }
        };
        let _completion = start.map(|_| CompletionTimer(Instant::now(), &mut stats.completion));
        loop {
            match step {
                Ok(Step::Done(Outcome::Value(v))) => {
                    if let Output::Primitive { limit } = output {
                        return self
                            .primitive_result(session, v, limit)
                            .map(Reply::Primitive);
                    }
                    return self
                        .export(session, v)
                        .map(Evaluated::Normal)
                        .map(Reply::Done);
                }
                Ok(Step::Done(Outcome::Thrown(v))) => {
                    return Ok(Reply::Done(match output {
                        Output::Handle { keep_thrown: false } => Evaluated::Discarded,
                        _ => Evaluated::Thrown(self.export(session, v)?),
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
                            value => self.export(session, value)?,
                        };
                        let args = call
                            .args
                            .into_iter()
                            .map(|v| self.export(session, v))
                            .collect::<Result<Vec<_>, _>>()?;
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
