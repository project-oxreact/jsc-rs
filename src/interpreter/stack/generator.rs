// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Resume behavior adapted from WebKit
// Source/JavaScriptCore/builtins/GeneratorPrototype.js. See ../WEBKIT-LICENSES.

use super::*;
use crate::interpreter::ResumeMode;

pub(super) enum Suspension {
    Start,
    Yield { dst: i32, mode: i32 },
}

impl<B> Activation<'_, B> {
    pub(super) fn suspend(
        &mut self,
        realm: &Rc<Realm>,
        id: usize,
        point: u32,
        dst: i32,
        value: RuntimeValue,
    ) -> Result<RuntimeValue, Error> {
        let (iterator, result) = if point == 0 {
            let iterator = realm.generator(&self.registers[self.block.locals + CALLEE])?;
            self.suspension = Some(Suspension::Start);
            (iterator.clone(), iterator)
        } else {
            let mode = -i32::try_from(point).map_err(|_| Error::Heap)?;
            self.suspension = Some(Suspension::Yield { dst, mode });
            (
                self.generator.take().ok_or(Error::Heap)?,
                realm.iterator_result(value, false)?,
            )
        };
        iterator
            .object()?
            .set_generator_state(GeneratorState::Suspended(id));
        Ok(result)
    }
}

impl<B: Copy> Stack<'_, B> {
    pub(super) fn resume_generator(
        &mut self,
        method: ResumeMode,
        receiver: RuntimeValue,
        arg: RuntimeValue,
        realm: &Rc<Realm>,
        available: &mut usize,
    ) -> Result<(), Error> {
        let offset = self.last_mut().ok_or(Error::Heap)?.call_site;
        let state = receiver.object().ok().and_then(|obj| obj.generator_state());
        match state {
            None | Some(GeneratorState::Executing) => {
                let message = if state.is_none() {
                    "|this| should be a generator"
                } else {
                    "Generator is executing"
                };
                let value = realm.exception("TypeError", RuntimeValue::text(message))?;
                return self.raise(available, offset, value);
            }
            Some(GeneratorState::Completed) => {}
            Some(GeneratorState::Suspended(id)) => {
                if self.live.len() > MAX_CALLS {
                    let error = realm.exception(
                        "RangeError",
                        RuntimeValue::text("Maximum call stack size exceeded."),
                    )?;
                    return self.raise(available, offset, error);
                }
                receiver
                    .object()?
                    .set_generator_state(GeneratorState::Executing);
                self.live.push(id);
                let frame = self.frame(id);
                frame.generator = Some(receiver);
                match frame.suspension.take().ok_or(Error::Heap)? {
                    Suspension::Start if method == ResumeMode::Next => return Ok(()),
                    // An abrupt resume before the first next bypasses even
                    // try/finally statements at the start of the body.
                    Suspension::Start => self.pop(available),
                    Suspension::Yield { dst, mode } => {
                        let (mut registers, _) = frame.frame();
                        registers.write(dst, arg)?;
                        return registers.write(mode, Word::from_i32(method as i32).into());
                    }
                }
            }
        }
        let result = match method {
            ResumeMode::Next => Word::UNDEFINED.into(),
            ResumeMode::Return => arg,
            ResumeMode::Throw => return self.raise(available, offset, arg),
        };
        self.last_mut()
            .ok_or(Error::Heap)?
            .receive(realm.iterator_result(result, true)?, realm)
    }
}
