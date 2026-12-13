// SPDX-License-Identifier: BSD-3-Clause
//! An async generator owns a FIFO of requests. Run the head synchronously
//! until an await, then let its reaction re-enter the parked activation.
//! Completing a request starts the next one in the same turn.

use super::*;
use crate::interpreter::ResumeMode;
use crate::objects::promise::Request;
use generator::Suspension;

impl Tasks {
    pub(super) fn enqueue_generator(
        &mut self,
        realm: &Rc<Realm>,
        receiver: R,
        mode: ResumeMode,
        argument: R,
    ) -> Result<(), Error> {
        let promise = realm.new_promise()?;
        self.after.push(After::Return(promise.clone()));
        let started = if let R::Object(iterator) = &receiver {
            iterator.enqueue_request(Request {
                mode,
                promise: promise.object()?.identity(),
                argument: realm.promise_result(argument)?,
            })?
        } else {
            None
        };
        match started {
            None => {
                let reason =
                    realm.exception("TypeError", R::text("|this| should be an async generator"))?;
                self.settle(realm, promise, true, reason)
            }
            Some(true) => {
                self.next = Some(Step::Pump(receiver, None));
                Ok(())
            }
            Some(false) => {
                self.finish(Ok(UNDEFINED));
                Ok(())
            }
        }
    }

    pub(in crate::interpreter::stack) fn reject_request(&mut self, iterator: R, reason: R) {
        self.next = Some(Step::CompleteRequest(iterator, Err(reason)));
    }

    pub(in crate::interpreter::stack) fn complete_request(
        &mut self,
        realm: &Rc<Realm>,
        iterator: R,
        outcome: Outcome,
    ) -> Result<(), Error> {
        let request = iterator
            .object()?
            .async_generator_queue(|queue| queue.requests.pop_front())?
            .flatten()
            .ok_or(Error::Heap)?;
        let promise = realm.promise_value(request.promise)?;
        // Keep the generator busy while resolving the result object. Its
        // inherited then getter can enqueue another request reentrantly.
        self.after.push(After::Pump(iterator));
        match outcome {
            Ok(result) => self.resolve(realm, promise, result),
            Err(reason) => self.settle(realm, promise, true, reason),
        }
    }
}

impl<B: Copy> Stack<'_, B> {
    pub(super) fn pump_generator(
        &mut self,
        iterator: R,
        resumed: Option<Outcome>,
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let object = iterator.object()?;
        let head = object
            .async_generator_queue(|queue| {
                if queue.requests.is_empty() {
                    queue.busy = false;
                }
                queue.requests.front().copied()
            })?
            .ok_or(Error::Heap)?;
        let Some(request) = head else {
            self.tasks.finish(Ok(UNDEFINED));
            return Ok(());
        };
        // Unwrap return before dispatch. At a delegated yield a rejection
        // must reach the inner iterator's throw hook, just like .throw().
        let (mode, arg) = match resumed {
            Some(Ok(value)) => (ResumeMode::Return, value),
            Some(Err(reason)) => (ResumeMode::Throw, reason),
            None if request.mode == ResumeMode::Return => {
                self.tasks.after.push(After::AwaitReturn(iterator));
                return self.tasks.intrinsic(
                    realm,
                    Function::Resolve,
                    Runtime::new(realm).promise_constructor()?,
                    &[realm.promise_value(request.argument)?],
                    false,
                );
            }
            None => (request.mode, realm.promise_value(request.argument)?),
        };
        match object.generator_state().ok_or(Error::Heap)? {
            GeneratorState::Executing => return Err(Error::Heap),
            GeneratorState::Completed => {}
            GeneratorState::Suspended(id) => {
                if self.live.len() > MAX_CALLS {
                    let reason = realm
                        .exception("RangeError", R::text("Maximum call stack size exceeded."))?;
                    return self.tasks.complete_request(realm, iterator, Err(reason));
                }
                self.live.push(id);
                let active = self.frame(id);
                object.set_generator_state(GeneratorState::Executing);
                active.generator = Some(iterator.clone());
                match active.suspension.take().ok_or(Error::Heap)? {
                    Suspension::Start if mode == ResumeMode::Next => return Ok(()),
                    Suspension::Start => self.pop(available),
                    Suspension::Yield { dst, mode: slot } => {
                        let (mut registers, _) = active.frame();
                        registers.write(dst, arg)?;
                        return registers.write(slot, Word::from_i32(mode as i32).into());
                    }
                }
            }
        }
        let outcome = match mode {
            ResumeMode::Next => Ok(realm.iterator_result(UNDEFINED, true)?),
            ResumeMode::Throw => Err(arg),
            ResumeMode::Return => Ok(realm.iterator_result(arg, true)?),
        };
        self.tasks.complete_request(realm, iterator, outcome)
    }
}
