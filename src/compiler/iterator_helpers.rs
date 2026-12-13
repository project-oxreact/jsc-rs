// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Iterator algorithms and diagnostics
// adapted from WebKit under the terms in src/compiler/ITERATOR-LICENSES.
//! Iterator builtins run in ordinary strict VM frames. Only internal
//! slots are host operations. Property lookups and calls can run script.
use super::*;
use crate::interpreter::{IteratorBuiltin, IteratorOp};

impl Compiler<'_> {
    fn helper_op(&mut self, op: IteratorOp, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::IteratorOp(op)), args, (0, 0), false)
    }
    fn raw_step(&mut self, iterator: i32, method: i32) -> Result<i32> {
        self.emit_call_with_receiver(Callee::Register(method), &[], (0, 0), false, Some(iterator))
    }
    fn helper_result(&mut self, item: i32, done: bool) -> Result<i32> {
        let result = self.local()?;
        self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        let key = self.constant(RuntimeValue::text("value"))?;
        self.set_member((result, key), item, true)?;
        let key = self.constant(RuntimeValue::text("done"))?;
        let flag = self.constant(Word::from_bool(done))?;
        self.set_member((result, key), flag, true)?;
        Ok(result)
    }
    fn flattenable(&mut self, source: i32) -> Result<(i32, i32)> {
        self.helper_op(IteratorOp::Flattenable, &[source])?;
        let method = self.iterator_method(source, (0, 0))?;
        let iter = self.snapshot(source)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(method)], ready)?;
        let result = self.raw_step(source, method)?;
        self.mov(iter, result)?;
        self.out.bind(ready)?;
        let valid = self.conversion_test("op_is_object", iter)?;
        let object = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(valid)], object)?;
        self.iterator_error("Iterator is not an object", (0, 0))?;
        self.out.bind(object)?;
        Ok((iter, self.iterator_member(iter, "next")?))
    }
    pub(super) fn iterator_frame(&mut self, method: IteratorBuiltin) -> Result<(i32, usize)> {
        use IteratorBuiltin::*;
        use IteratorOp::*;
        let first = FIRST_ARGUMENT as i32;
        let this = first - 1;
        let value = match method {
            ToArray | ForEach | Reduce | SomeMatch | Every | Find => {
                self.terminal(method, this, first)?
            }
            Construct => {
                let ctor = self.helper_op(Constructor, &[])?;
                let derived = self.out.new_label();
                self.out.branch(
                    opcode("op_jnstricteq"),
                    &[Register(this), Register(ctor)],
                    derived,
                )?;
                self.iterator_error("Iterator cannot be constructed directly", (0, 0))?;
                self.out.bind(derived)?;
                let proto = self.iterator_member(this, "prototype")?;
                self.helper_op(Instance, &[proto])?
            }
            From => {
                let (iter, next) = self.flattenable(first)?;
                let ctor = self.helper_op(Constructor, &[])?;
                let test = self.local()?;
                let scratch = self.local()?;
                self.emit(
                    "op_instanceof",
                    &[
                        Register(test),
                        Register(iter),
                        Register(ctor),
                        Register(scratch),
                        Unsigned(0),
                        Unsigned(0),
                    ],
                )?;
                let wrap = self.out.new_label();
                self.out
                    .branch(opcode("op_jfalse"), &[Register(test)], wrap)?;
                self.emit("op_ret", &[Register(iter)])?;
                self.out.bind(wrap)?;
                self.helper_op(Wrap, &[iter, next])?
            }
            WrapperNext => {
                let iter = self.helper_op(WrappedIterator, &[this])?;
                let next = self.helper_op(WrappedNext, &[this])?;
                self.raw_step(iter, next)?
            }
            WrapperReturn => {
                let iter = self.helper_op(WrappedIterator, &[this])?;
                let close = self.iterator_member(iter, "return")?;
                let missing = self.out.new_label();
                self.out
                    .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
                let result = self.raw_step(iter, close)?;
                self.emit("op_ret", &[Register(result)])?;
                self.out.bind(missing)?;
                let undefined = self.constant(Word::UNDEFINED)?;
                self.helper_result(undefined, true)?
            }
        };
        Ok((value, method.length() as usize))
    }
}
impl Compiler<'_> {
    // Emit a handler around just the operation that owns the cleanup.
    // In particular, a failing outer step must never call return.
    fn helper_catch(
        &mut self,
        start: usize,
        cleanup: impl FnOnce(&mut Self, i32) -> Result<()>,
    ) -> Result<()> {
        let end = self.out.position();
        let ok = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], ok)?;
        let error = self.local()?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: 0..0,
            target: self.out.position(),
            binding: error,
        });
        cleanup(self, error)?;
        self.out.bind(ok)?;
        Ok(())
    }

    fn suppress_close(&mut self, iter: i32) -> Result<()> {
        let start = self.out.position();
        self.close_iterator(iter, (0, 0))?;
        self.helper_catch(start, |_, _| Ok(()))
    }

    fn close_on_error(&mut self, start: usize, iter: i32) -> Result<()> {
        self.helper_catch(start, |c, error| {
            c.suppress_close(iter)?;
            c.emit("op_throw", &[Register(error)])
        })
    }

    fn check_helper_args(
        &mut self,
        iter: i32,
        callback: i32,
        method: IteratorBuiltin,
    ) -> Result<()> {
        use IteratorBuiltin::*;
        let name = match method {
            ToArray => "toArray",
            ForEach => "forEach",
            Reduce => "reduce",
            SomeMatch => "some",
            Every => "every",
            Find => "find",
            _ => unreachable!(),
        };
        let object = self.conversion_test("op_is_object", iter)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error(
            "TypeError",
            &format!("Iterator.prototype.{name} requires that |this| be an Object."),
        )?;
        self.out.bind(valid)?;
        if method != ToArray {
            let callable = self.conversion_test("op_is_callable", callback)?;
            let ok = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
            self.suppress_close(iter)?;
            let reason = match method {
                ForEach => "requires the callback argument to be callable.",
                Reduce => "reducer argument must be a function.",
                _ => "callback must be a function.",
            };
            self.throw_error("TypeError", &format!("Iterator.prototype.{name} {reason}"))?;
            self.out.bind(ok)?;
        }
        Ok(())
    }

    fn terminal(&mut self, method: IteratorBuiltin, iter: i32, callback: i32) -> Result<i32> {
        use IteratorBuiltin::*;
        self.check_helper_args(iter, callback, method)?;
        let next = self.iterator_member(iter, "next")?;
        // Pinned JSC uses its native iterator protocol for these two
        // consumers, which reports a generic error for non-callable next.
        if matches!(method, ToArray | ForEach) {
            let callable = self.conversion_test("op_is_callable", next)?;
            let ok = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
            self.iterator_error("Type error", (0, 0))?;
            self.out.bind(ok)?;
        }
        let regs = self.direct_iterator(iter, next)?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let loop_head = self.out.new_label();
        let done = self.out.new_label();
        let result = match method {
            ToArray => {
                let array = self.local()?;
                self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
                array
            }
            Reduce => {
                // The second argument may be explicitly undefined.
                let tail = self.local()?;
                self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
                let count = self.iterator_member(tail, "length")?;
                let empty = self.out.new_label();
                let acc = self.local()?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(count)], empty)?;
                let initial = self.get_member((tail, zero))?;
                self.mov(acc, initial)?;
                self.out.branch(opcode("op_jmp"), &[], loop_head)?;
                self.out.bind(empty)?;
                self.iterator_next(&regs)?;
                self.mov(acc, regs.item)?;
                self.emit("op_inc", &[Register(index), Unsigned(0)])?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(regs.done)], loop_head)?;
                self.iterator_error("Iterator.prototype.reduce requires an initial value or an iterator that is not done.",(0,0))?;
                acc
            }
            SomeMatch | Every => self.constant(Word::from_bool(method == Every))?,
            _ => self.constant(Word::UNDEFINED)?,
        };
        self.out.bind(loop_head)?;
        self.iterator_next(&regs)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], done)?;
        if method == ToArray {
            self.set_member((result, index), regs.item, true)?;
        } else {
            let args = if method == Reduce {
                vec![result, regs.item, index]
            } else {
                vec![regs.item, index]
            };
            let start = self.out.position();
            let value = self.emit_call(Callee::Register(callback), &args, (0, 0), false)?;
            self.close_on_error(start, iter)?;
            if method == Reduce {
                self.mov(result, value)?;
            } else if method != ForEach {
                let more = self.out.new_label();
                self.out.branch(
                    opcode(if method == Every {
                        "op_jtrue"
                    } else {
                        "op_jfalse"
                    }),
                    &[Register(value)],
                    more,
                )?;
                self.close_iterator(iter, (0, 0))?;
                let early = if method == Find {
                    regs.item
                } else {
                    self.constant(Word::from_bool(method == SomeMatch))?
                };
                self.emit("op_ret", &[Register(early)])?;
                self.out.bind(more)?;
            }
        }
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_head)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
