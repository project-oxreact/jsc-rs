// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause. Async iterator emission adapted from
// WebKit Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp.
// See ../WEBKIT-LICENSES.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct AsyncIterator {
    call: (usize, usize),
}

impl Compiler<'_> {
    pub(in crate::compiler) fn open_async_iterator(
        &mut self,
        source: i32,
        call: (usize, usize),
    ) -> Result<IteratorRegs> {
        let source = self.snapshot(source)?;
        let symbol = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::AsyncIterator)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((source, symbol))?;
        let state = self.local()?;
        let fallback = self.out.new_label();
        let ready = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            fallback,
        )?;
        let iterator = self.iterator_call(source, method, &[], call)?;
        self.mov(state, iterator)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;

        self.out.bind(fallback)?;
        let method = self.iterator_method(source, call)?;
        self.require_sync_method(method, "iterable should have an iterator symbol")?;
        let iterator =
            self.emit_call_with_receiver(Callee::Register(method), &[], call, false, Some(source))?;
        let valid = self.out.new_label();
        let object = self.conversion_test("op_is_object", iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", "iterator method should return an object")?;
        self.out.bind(valid)?;
        let next = self.iterator_member(iterator, "next")?;
        let wrapped = self.helper_op(interpreter::IteratorOp::AsyncWrap, &[iterator, next])?;
        self.mov(state, wrapped)?;
        self.out.bind(ready)?;
        let cursor = self.iterator_member(state, "next")?;
        Ok(IteratorRegs {
            cursor_mode: self.constant(Word::UNDEFINED)?,
            asynchronous: Some(AsyncIterator { call }),
            script: self.constant(Word::TRUE)?,
            source,
            state,
            cursor,
            item: self.local()?,
            done: self.local()?,
        })
    }

    fn await_iteration_result(
        &mut self,
        regs: &IteratorRegs,
        protocol: AsyncIterator,
        skip_if_missing_return: Option<Label>,
    ) -> Result<i32> {
        let method = if let Some(missing) = skip_if_missing_return {
            let close = self.iterator_member(regs.state, "return")?;
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
            close
        } else {
            regs.cursor
        };
        let direct_result = self.emit_call_with_receiver(
            Callee::Register(method),
            &[],
            protocol.call,
            false,
            Some(regs.state),
        )?;

        let result = self.local()?;
        self.await_into(result, direct_result)?;
        self.require_iterator_result(result, protocol.call)?;
        Ok(result)
    }

    pub(super) fn async_iterator_step(
        &mut self,
        regs: &IteratorRegs,
        protocol: AsyncIterator,
    ) -> Result<()> {
        let exhausted = self.out.new_label();
        let result = self.await_iteration_result(regs, protocol, None)?;
        let done = self.iterator_member(result, "done")?;
        self.mov(regs.done, done)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], exhausted)?;
        // A true async iterator owns unwrapping its values. Only the
        // method result is awaited here, even if value is a promise.
        let item = self.iterator_member(result, "value")?;
        self.mov(regs.item, item)?;
        self.out.bind(exhausted)?;
        Ok(())
    }

    pub(super) fn close_async_iterator(
        &mut self,
        regs: &IteratorRegs,
        protocol: AsyncIterator,
    ) -> Result<()> {
        let missing = self.out.new_label();
        self.await_iteration_result(regs, protocol, Some(missing))?;
        self.out.bind(missing)?;
        Ok(())
    }
}
