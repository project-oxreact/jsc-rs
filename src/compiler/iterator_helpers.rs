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
