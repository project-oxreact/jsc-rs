// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Algorithms and diagnostics adapted from
// WebKit runtime/JSIteratorPrototype.cpp; see src/compiler/ITERATOR-LICENSES.
//! `Iterator.prototype.includes` and `join`. Neither coerces its receiver,
//! and both validate their argument before reading `next`.
use super::*;

impl Compiler<'_> {
    pub(super) fn consumer_receiver(&mut self, iter: i32, message: &str) -> Result<()> {
        let object = self.conversion_test("op_is_object", iter)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(valid)?;
        Ok(())
    }

    // Consumers that native implements in C++ report a generic error here.
    pub(super) fn require_native_next(&mut self, next: i32) -> Result<()> {
        let callable = self.conversion_test("op_is_callable", next)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.iterator_error("Type error", (0, 0))?;
        self.out.bind(ok)?;
        Ok(())
    }

    pub(super) fn includes_frame(&mut self, iter: i32, search: i32) -> Result<i32> {
        const SKIP: &str = "Iterator.prototype.includes requires that the second argument is a non-negative safe integral Number or Infinity.";
        self.consumer_receiver(
            iter,
            "Iterator.prototype.includes requires that |this| be an Object.",
        )?;
        let zero = self.zip_number(0)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let skip = self.zip_counter(0)?;
        let tail = self.local()?;
        self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
        let supplied = self.iterator_member(tail, "length")?;
        let validated = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(supplied)], validated)?;
        let given = self.get_member((tail, zero))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(given), Register(undefined)],
            validated,
        )?;
        let count = self.helper_op(IteratorOp::IncludesSkip, &[given])?;
        for (code, kind) in [(-1, "TypeError"), (-2, "RangeError")] {
            let code = self.zip_number(code)?;
            let other = self.out.new_label();
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(count), Register(code)],
                other,
            )?;
            self.suppress_close(iter)?;
            self.throw_error(kind, SKIP)?;
            self.out.bind(other)?;
        }
        self.mov(skip, count)?;
        self.out.bind(validated)?;
        let next = self.iterator_member(iter, "next")?;
        self.require_native_next(next)?;
        let regs = self.direct_iterator(iter, next)?;
        let skipped = self.zip_counter(0)?;
        let head = self.out.new_label();
        let found = self.out.new_label();
        let other = self.out.new_label();
        let missing = self.out.new_label();
        self.out.bind(head)?;
        // A skipped result observes `done` and never reads `value`.
        let skipping = self.binary(BinaryOp::Lt, skipped, skip, 0)?;
        self.iterator_step(&regs, Some(skipping))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], missing)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(skipping)], other)?;
        self.zip_increment(skipped)?;
        self.zip_jump(head)?;
        // SameValueZero.
        self.out.bind(other)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(regs.item), Register(search)],
            found,
        )?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(regs.item), Register(regs.item)],
            head,
        )?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(search), Register(search)],
            head,
        )?;
        self.out.bind(found)?;
        self.close_iterator(iter, (0, 0))?;
        let yes = self.constant(Word::TRUE)?;
        self.emit("op_ret", &[Register(yes)])?;
        self.out.bind(missing)?;
        self.constant(Word::FALSE)
    }

    pub(super) fn join_frame(&mut self, iter: i32, separator: i32) -> Result<i32> {
        self.consumer_receiver(
            iter,
            "Iterator.prototype.join requires that |this| be an Object.",
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let comma = self.constant(RuntimeValue::text(","))?;
        let text = self.snapshot(comma)?;
        let ready = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(separator), Register(undefined)],
            ready,
        )?;
        let start = self.out.position();
        let converted = self.string_value(separator, (0, 0))?;
        self.mov(text, converted)?;
        self.close_on_error(start, iter)?;
        self.out.bind(ready)?;
        let next = self.iterator_member(iter, "next")?;
        self.require_native_next(next)?;
        let regs = self.direct_iterator(iter, next)?;
        let empty = self.constant(RuntimeValue::text(""))?;
        let joined = self.snapshot(empty)?;
        let no = self.constant(Word::FALSE)?;
        let started = self.snapshot(no)?;
        let head = self.out.new_label();
        let first = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(head)?;
        self.iterator_next(&regs)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], done)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(started)], first)?;
        let start = self.out.position();
        let longer = self.binary(BinaryOp::Add, joined, text, 0)?;
        self.mov(joined, longer)?;
        self.close_on_error(start, iter)?;
        self.out.bind(first)?;
        let yes = self.constant(Word::TRUE)?;
        self.mov(started, yes)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(regs.item)],
            head,
        )?;
        let start = self.out.position();
        let item = self.string_value(regs.item, (0, 0))?;
        let longer = self.binary(BinaryOp::Add, joined, item, 0)?;
        self.mov(joined, longer)?;
        self.close_on_error(start, iter)?;
        self.zip_jump(head)?;
        self.out.bind(done)?;
        Ok(joined)
    }
}
