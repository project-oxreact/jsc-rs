// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/runtime/AsyncFromSyncIteratorPrototype.cpp and
// JSMicrotask.cpp (asyncFromSyncIteratorContinueOrDone).
// See ../WEBKIT-LICENSES.

use super::*;
use crate::interpreter::{IteratorOp, ResumeMode};

impl Compiler<'_> {
    pub(in crate::compiler) fn require_iteration_method(
        &mut self,
        method: i32,
        message: &str,
    ) -> Result<()> {
        let callable = self.conversion_test("op_is_callable", method)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(ok)?;
        Ok(())
    }

    // The slot is shared by all requests. Only next is cached; every
    // return or throw observes a fresh Get on the original sync iterator.
    pub(in crate::compiler) fn adapt_sync_step(
        &mut self,
        mode: ResumeMode,
        supplied: bool,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let owner = first - 1;
        let iterator = self.helper_op(IteratorOp::SyncIterator, &[owner])?;
        let method = match mode {
            ResumeMode::Next => self.helper_op(IteratorOp::SyncNext, &[owner])?,
            ResumeMode::Return | ResumeMode::Throw => {
                let name = if mode == ResumeMode::Return {
                    "return"
                } else {
                    "throw"
                };
                let method = self.iterator_member(iterator, name)?;
                let present = self.out.new_label();
                self.out.branch(
                    opcode("op_jnundefined_or_null"),
                    &[Register(method)],
                    present,
                )?;
                if mode == ResumeMode::Return {
                    // No underlying return: the value itself isn't awaited.
                    let yes = self.constant(Word::TRUE)?;
                    self.return_iterator_result(first, yes)?;
                } else {
                    let close = self.iterator_member(iterator, "return")?;
                    let absent = self.out.new_label();
                    self.out
                        .branch(opcode("op_jundefined_or_null"), &[Register(close)], absent)?;
                    self.require_iteration_method(
                        close,
                        "Iterator return method is not callable.",
                    )?;
                    self.iterator_call(iterator, close, &[], (0, 0))?;
                    self.out.bind(absent)?;
                    self.throw_error("TypeError", "Iterator does not provide a throw method.")?;
                }
                self.out.bind(present)?;
                method
            }
        };
        self.require_iteration_method(method, "Iterator method is not callable.")?;
        let argument = supplied.then_some(first);
        let result = self.iterator_call(iterator, method, argument.as_slice(), (0, 0))?;
        let flag = self.iterator_member(result, "done")?;
        let more = self.conversion_test("op_not", flag)?;
        let done = self.conversion_test("op_not", more)?;
        let value = self.iterator_member(result, "value")?;
        self.await_sync_value(iterator, value, done, mode == ResumeMode::Return)?;
        // Success and rejection both terminate inside the continuation.
        Ok((value, 1))
    }

    fn return_iterator_result(&mut self, value: i32, done: i32) -> Result<()> {
        let result = self.local()?;
        self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        for (name, field) in [("value", value), ("done", done)] {
            let key = self.constant(RuntimeValue::text(name))?;
            self.set_member((result, key), field, true)?;
        }
        self.emit("op_ret", &[Register(result)])
    }

    fn await_sync_value(
        &mut self,
        iterator: i32,
        value: i32,
        done: i32,
        closing: bool,
    ) -> Result<()> {
        let reason = self.local()?;
        let resolved = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        self.await_into(resolved, value)?;
        let end = self.out.position();
        self.return_iterator_result(resolved, done)?;
        if closing {
            return Ok(());
        }
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: reason,
        });
        // On a rejected yield (not a rejected next or return call), close
        // the sync iterator synchronously. Ignore its return value and
        // preserve the rejection even if lookup or invocation throws.
        let rethrow = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], rethrow)?;
        let ignored = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        let close = self.iterator_member(iterator, "return")?;
        let callable = self.conversion_test("op_is_callable", close)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], rethrow)?;
        self.emit_call_with_receiver(Callee::Register(close), &[], (0, 0), false, Some(iterator))?;
        self.out.bind(rethrow)?;
        self.handlers.push(interpreter::Handler {
            range: start..self.out.position(),
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: ignored,
        });
        self.emit("op_throw", &[Register(reason)])
    }
}
