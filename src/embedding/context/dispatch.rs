// SPDX-License-Identifier: BSD-3-Clause
//! Send only opaque handles through the channel. The evaluator yields before
//! calling C, leaving the worker free to service synchronous reentry.

use super::{Arc, Evaluated, Failure, OpaqueJSContext, RuntimeValue};
use crate::compiler::{
    Persistent, PersistentOutcome as Outcome, PersistentStep as Step, SourceOrigin,
};
use crate::embedding::{INSTRUCTION_BUDGET, evaluator::Evaluator, ffi};
use crate::interpreter::Error;

pub(super) enum Action {
    Begin(Vec<u16>, Option<usize>, SourceOrigin),
    Call {
        function: usize,
        receiver: usize,
        args: Vec<usize>,
    },
    Resume(Result<usize, usize>),
}

pub(in crate::embedding) struct Callback {
    pub(in crate::embedding) function: usize,
    pub(in crate::embedding) receiver: usize,
    pub(in crate::embedding) args: Vec<usize>,
    /// Entered by `new`.
    pub(in crate::embedding) construct: bool,
}

enum Reply {
    Done(Evaluated),
    Host(Callback),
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
        mut action: Action,
        keep_thrown: bool,
    ) -> Result<Evaluated, Failure> {
        let evaluator = self
            .evaluator
            .get_or_init(Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)?;
        let _request = evaluator.request()?;
        loop {
            let ctx = self.clone();
            let reply = evaluator.call(move |slot| {
                let session = slot.as_mut().ok_or(Failure::Execution)?;
                ctx.advance(session, action, keep_thrown)
            })??;
            match reply {
                Reply::Done(result) => return Ok(result),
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
        keep_thrown: bool,
    ) -> Result<Reply, Failure> {
        let mut step = match action {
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
                let function = self.import(session, function)?;
                let receiver = self.import(session, receiver)?;
                let args = args
                    .into_iter()
                    .map(|id| self.import(session, id))
                    .collect::<Result<Vec<_>, _>>()?;
                session.call(function, receiver, &args, INSTRUCTION_BUDGET)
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
        loop {
            match step {
                Ok(Step::Done(Outcome::Value(v))) => {
                    return self
                        .export(session, v)
                        .map(Evaluated::Normal)
                        .map(Reply::Done);
                }
                Ok(Step::Done(Outcome::Thrown(v))) => {
                    return Ok(Reply::Done(if keep_thrown {
                        Evaluated::Thrown(self.export(session, v)?)
                    } else {
                        Evaluated::Discarded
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
