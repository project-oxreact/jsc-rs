// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. The zip algorithm is adapted from
// WebKit's builtins/JSIteratorConstructor.js under the terms in
// src/compiler/ITERATOR-LICENSES.
//! `Iterator.zip`: opening the iterators, one step of the helper, and the
//! two ways of closing what is still open.

use super::*;
use crate::interpreter::IteratorOp;

const SHORTEST: i32 = 0;
const LONGEST: i32 = 1;
const STRICT: i32 = 2;
const UNEVEN: &str =
    "Iterator.zip strict mode requires all iterables to have the same number of elements";

impl Compiler<'_> {
    pub(super) fn zip_number(&mut self, value: i32) -> Result<i32> {
        self.constant(Word::from_i32(value))
    }

    pub(super) fn zip_array(&mut self) -> Result<i32> {
        let zero = self.zip_number(0)?;
        let array = self.local()?;
        self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
        Ok(array)
    }

    pub(super) fn zip_counter(&mut self, start: i32) -> Result<i32> {
        let start = self.zip_number(start)?;
        self.snapshot(start)
    }

    pub(super) fn zip_increment(&mut self, register: i32) -> Result<()> {
        self.emit("op_inc", &[Register(register), Unsigned(0)])?;
        Ok(())
    }

    pub(super) fn zip_jump(&mut self, to: Label) -> Result<()> {
        self.out.branch(opcode("op_jmp"), &[], to)?;
        Ok(())
    }

    // Branch away unless `value` is an object or, if allowed, undefined.
    pub(super) fn zip_require_object(
        &mut self,
        value: i32,
        or_undefined: bool,
        message: &'static str,
    ) -> Result<()> {
        let valid = self.out.new_label();
        if or_undefined {
            let undefined = self.constant(Word::UNDEFINED)?;
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(value), Register(undefined)],
                valid,
            )?;
        }
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.iterator_error(message, (0, 0))?;
        self.out.bind(valid)?;
        Ok(())
    }

    /// Close `element(count - 1)` down to `element(0)`. A normal completion
    /// throws the first failure after trying them all. A throw keeps its own.
    fn zip_close_all(
        &mut self,
        count: i32,
        report: bool,
        element: impl Fn(&mut Self, i32) -> Result<i32>,
    ) -> Result<()> {
        let zero = self.zip_number(0)?;
        let no = self.constant(Word::FALSE)?;
        let failed = self.snapshot(no)?;
        let first = self.local()?;
        let index = self.snapshot(count)?;
        let head = self.out.new_label();
        let end = self.out.new_label();
        self.out.bind(head)?;
        self.out
            .branch(opcode("op_jnless"), &[Register(zero), Register(index)], end)?;
        self.emit("op_dec", &[Register(index), Unsigned(0)])?;
        let iterator = element(self, index)?;
        let start = self.out.position();
        self.close_iterator(iterator, (0, 0))?;
        self.helper_catch(start, |c, error| {
            let seen = c.out.new_label();
            c.out
                .branch(opcode("op_jtrue"), &[Register(failed)], seen)?;
            let yes = c.constant(Word::TRUE)?;
            c.mov(failed, yes)?;
            c.mov(first, error)?;
            c.out.bind(seen)?;
            Ok(())
        })?;
        self.zip_jump(head)?;
        self.out.bind(end)?;
        if report {
            let clean = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(failed)], clean)?;
            self.emit("op_throw", &[Register(first)])?;
            self.out.bind(clean)?;
        }
        Ok(())
    }

    fn zip_close_open(&mut self, owner: i32, report: bool) -> Result<()> {
        let count = self.helper_op(IteratorOp::ZipOpenCount, &[owner])?;
        self.zip_close_all(count, report, |c, index| {
            c.helper_op(IteratorOp::ZipOpen, &[owner, index])
        })
    }

    pub(super) fn zip_close_listed(&mut self, count: i32, list: i32) -> Result<()> {
        self.zip_close_all(count, false, |c, index| c.get_member((list, index)))
    }

    // `IteratorStepValue`: `value` is read only from a result that is not done.
    fn zip_next(&mut self, iterator: i32, next: i32, done: i32, value: Option<i32>) -> Result<()> {
        let result = self.iterator_call(iterator, next, &[], (0, 0))?;
        let flag = self.iterator_member(result, "done")?;
        self.mov(done, flag)?;
        let Some(value) = value else {
            return Ok(());
        };
        let finished = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], finished)?;
        let item = self.iterator_member(result, "value")?;
        self.mov(value, item)?;
        self.out.bind(finished)?;
        Ok(())
    }

    // `GetIterator(source, SYNC)`, with the `next` method.
    fn zip_iterator(&mut self, source: i32) -> Result<(i32, i32)> {
        let method = self.iterator_method(source, (0, 0))?;
        let present = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(method)],
            present,
        )?;
        self.iterator_error("Symbol.iterator is not defined", (0, 0))?;
        self.out.bind(present)?;
        let callable = self.conversion_test("op_is_callable", method)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ready)?;
        self.iterator_error("Symbol.iterator is not callable", (0, 0))?;
        self.out.bind(ready)?;
        let iterator = self.raw_step(source, method)?;
        self.zip_require_object(iterator, false, "Iterator is not an object")?;
        let next = self.iterator_member(iterator, "next")?;
        Ok((iterator, next))
    }

    // The mode as a number, and `options.padding` when the mode is longest.
    pub(super) fn zip_options(&mut self) -> Result<(i32, i32)> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let mode = self.zip_counter(SHORTEST)?;
        let padding = self.snapshot(undefined)?;
        let tail = self.local()?;
        self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
        let supplied = self.iterator_member(tail, "length")?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(supplied)], done)?;
        let zero = self.zip_number(0)?;
        let options = self.get_member((tail, zero))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(options), Register(undefined)],
            done,
        )?;
        self.zip_require_object(
            options,
            false,
            "Expected object or null for options argument",
        )?;
        let name = self.iterator_member(options, "mode")?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(name), Register(undefined)],
            done,
        )?;
        let longest = self.out.new_label();
        for (text, value) in [
            ("shortest", SHORTEST),
            ("longest", LONGEST),
            ("strict", STRICT),
        ] {
            let text = self.constant(RuntimeValue::text(text))?;
            let other = self.out.new_label();
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(name), Register(text)],
                other,
            )?;
            let number = self.zip_number(value)?;
            self.mov(mode, number)?;
            self.zip_jump(if value == LONGEST { longest } else { done })?;
            self.out.bind(other)?;
        }
        self.iterator_error(
            "Expected \"shortest\", \"longest\" or \"strict\" for options.mode",
            (0, 0),
        )?;
        self.out.bind(longest)?;
        let option = self.iterator_member(options, "padding")?;
        self.zip_require_object(option, true, "Expected options.padding to be an object")?;
        self.mov(padding, option)?;
        self.out.bind(done)?;
        Ok((mode, padding))
    }

    /// `Iterator.zip(iterables, options)`.
    pub(super) fn zip_frame(&mut self, iterables: i32) -> Result<i32> {
        self.zip_require_object(
            iterables,
            false,
            "Iterator.zip expects its first argument to be an object",
        )?;
        let (mode, padding_option) = self.zip_options()?;
        let iterators = self.zip_array()?;
        let nexts = self.zip_array()?;
        let padding = self.zip_array()?;
        let count = self.zip_counter(0)?;
        let (input, input_next) = self.zip_iterator(iterables)?;
        let head = self.out.new_label();
        let opened = self.out.new_label();
        self.out.bind(head)?;
        let done = self.local()?;
        let value = self.local()?;
        let start = self.out.position();
        self.zip_next(input, input_next, done, Some(value))?;
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, iterators)?;
            c.emit("op_throw", &[Register(error)])
        })?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], opened)?;
        let start = self.out.position();
        let (iterator, next) = self.flattenable(value, true)?;
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, iterators)?;
            c.suppress_close(input)?;
            c.emit("op_throw", &[Register(error)])
        })?;
        self.set_member((iterators, count), iterator, true)?;
        self.set_member((nexts, count), next, true)?;
        self.zip_increment(count)?;
        self.zip_jump(head)?;
        self.out.bind(opened)?;
        self.zip_padding(mode, padding_option, padding, count, iterators)?;
        let keys = self.constant(Word::UNDEFINED)?;
        self.helper_op(
            IteratorOp::ZipCreate,
            &[iterators, nexts, padding, mode, keys],
        )
    }

    fn zip_padding(
        &mut self,
        mode: i32,
        option: i32,
        padding: i32,
        count: i32,
        iterators: i32,
    ) -> Result<()> {
        let done = self.out.new_label();
        let longest = self.zip_number(LONGEST)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(mode), Register(longest)],
            done,
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let no = self.constant(Word::FALSE)?;
        // Without a padding option there is nothing to step or close.
        let using = self.snapshot(no)?;
        let source = self.local()?;
        let next = self.local()?;
        let ready = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(option), Register(undefined)],
            ready,
        )?;
        let start = self.out.position();
        let (opened, method) = self.zip_iterator(option)?;
        self.mov(source, opened)?;
        self.mov(next, method)?;
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, iterators)?;
            c.emit("op_throw", &[Register(error)])
        })?;
        let yes = self.constant(Word::TRUE)?;
        self.mov(using, yes)?;
        self.out.bind(ready)?;
        let index = self.zip_counter(0)?;
        let head = self.out.new_label();
        let filled = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(count)],
            filled,
        )?;
        let value = self.snapshot(undefined)?;
        self.mov(value, undefined)?;
        let store = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(using)], store)?;
        let finished = self.local()?;
        let start = self.out.position();
        self.zip_next(source, next, finished, Some(value))?;
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, iterators)?;
            c.emit("op_throw", &[Register(error)])
        })?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(finished)], store)?;
        self.mov(using, no)?;
        self.out.bind(store)?;
        self.set_member((padding, index), value, true)?;
        self.zip_increment(index)?;
        self.zip_jump(head)?;
        self.out.bind(filled)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(using)], done)?;
        let start = self.out.position();
        self.close_iterator(source, (0, 0))?;
        self.helper_catch(start, |c, error| {
            c.zip_close_listed(count, iterators)?;
            c.emit("op_throw", &[Register(error)])
        })?;
        self.out.bind(done)?;
        Ok(())
    }

    // A failed step drops that iterator, closes the others and rethrows.
    fn zip_step_or_close(
        &mut self,
        owner: i32,
        index: i32,
        done: i32,
        value: Option<i32>,
    ) -> Result<()> {
        let iterator = self.helper_op(IteratorOp::ZipIterator, &[owner, index])?;
        let next = self.helper_op(IteratorOp::ZipNext, &[owner, index])?;
        let start = self.out.position();
        self.zip_next(iterator, next, done, value)?;
        self.helper_catch(start, |c, error| {
            c.helper_op(IteratorOp::ZipRetire, &[owner, index])?;
            c.zip_close_open(owner, false)?;
            c.emit("op_throw", &[Register(error)])
        })
    }

    // Strict mode: the first iterator finished, so all the others must have.
    fn zip_expect_all_done(&mut self, owner: i32, count: i32, finish: Label) -> Result<()> {
        let index = self.zip_counter(1)?;
        let head = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(count)],
            finish,
        )?;
        let done = self.local()?;
        self.zip_step_or_close(owner, index, done, None)?;
        let open = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(done)], open)?;
        self.helper_op(IteratorOp::ZipRetire, &[owner, index])?;
        self.zip_increment(index)?;
        self.zip_jump(head)?;
        self.out.bind(open)?;
        self.zip_close_open(owner, false)?;
        self.iterator_error(UNEVEN, (0, 0))
    }

    /// One `next` of the helper. Returns from the frame with the results, or
    /// jumps to `finish`.
    pub(super) fn zip_step(&mut self, owner: i32, finish: Label) -> Result<()> {
        let count = self.helper_op(IteratorOp::ZipCount, &[owner])?;
        let mode = self.helper_op(IteratorOp::ZipMode, &[owner])?;
        let zero = self.zip_number(0)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(zero), Register(count)],
            finish,
        )?;
        let results = self.zip_array()?;
        let index = self.zip_counter(0)?;
        let head = self.out.new_label();
        let full = self.out.new_label();
        let store = self.out.new_label();
        let pad = self.out.new_label();
        self.out.bind(head)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(count)],
            full,
        )?;
        let value = self.local()?;
        let iterator = self.helper_op(IteratorOp::ZipIterator, &[owner, index])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(iterator)], pad)?;
        let done = self.local()?;
        self.zip_step_or_close(owner, index, done, Some(value))?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(done)], store)?;
        self.helper_op(IteratorOp::ZipRetire, &[owner, index])?;

        let other = self.out.new_label();
        let shortest = self.zip_number(SHORTEST)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(mode), Register(shortest)],
            other,
        )?;
        self.zip_close_open(owner, true)?;
        self.zip_jump(finish)?;
        self.out.bind(other)?;

        let longest = self.out.new_label();
        let strict = self.zip_number(STRICT)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(mode), Register(strict)],
            longest,
        )?;
        let first = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(index)], first)?;
        self.zip_close_open(owner, false)?;
        self.iterator_error(UNEVEN, (0, 0))?;
        self.out.bind(first)?;
        self.zip_expect_all_done(owner, count, finish)?;
        self.out.bind(longest)?;

        let open = self.helper_op(IteratorOp::ZipOpenCount, &[owner])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(open)], finish)?;
        self.out.bind(pad)?;
        let padding = self.helper_op(IteratorOp::ZipPadding, &[owner, index])?;
        self.mov(value, padding)?;
        self.out.bind(store)?;
        self.set_member((results, index), value, true)?;
        self.zip_increment(index)?;
        self.zip_jump(head)?;
        self.out.bind(full)?;
        let value = self.helper_op(IteratorOp::ZipResult, &[owner, results])?;
        let result = self.helper_result(value, false)?;
        self.helper_op(IteratorOp::Suspend, &[owner])?;
        self.emit("op_ret", &[Register(result)])
    }

    /// `return()` on a zip helper closes everything still open.
    pub(super) fn zip_return(&mut self, owner: i32) -> Result<()> {
        self.zip_close_open(owner, true)
    }
}
