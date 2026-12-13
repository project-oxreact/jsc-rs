// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause. Async iterator emission adapted from
// WebKit Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp.
// See ../WEBKIT-LICENSES.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct AsyncIterator {
    call: (usize, usize),
    sync: i32,
    intrinsic: i32,
    adapter: usize,
}

impl Compiler<'_> {
    pub(super) fn open_async_iterator(
        &mut self,
        source: i32,
        call: (usize, usize),
    ) -> Result<IteratorRegs> {
        let symbol = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::AsyncIterator)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((source, symbol))?;
        let sync = self.conversion_test("op_is_undefined_or_null", method)?;
        let state = self.local()?;
        let cursor = self.local()?;
        let fallback = self.out.new_label();
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(sync)], fallback)?;
        // Opening is synchronous. Cache next before entering the loop,
        // but defer the return lookup until an abrupt exit.
        let iterator = self.iterator_call(source, method, &[], call)?;
        self.mov(state, iterator)?;
        let next = self.iterator_member(iterator, "next")?;
        self.mov(cursor, next)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;

        self.out.bind(fallback)?;
        let intrinsic = self.open_sync_source(source, state, cursor, call)?;
        self.out.bind(ready)?;
        let adapter = self.async_from_sync_adapter(cursor, call)?;
        Ok(IteratorRegs {
            cursor_mode: intrinsic,
            asynchronous: Some(AsyncIterator {
                call,
                sync,
                intrinsic,
                adapter,
            }),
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
        let raw = self.local()?;
        let direct = self.out.new_label();
        let wait = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(protocol.sync)], direct)?;
        let mode = self.constant(Word::from_bool(skip_if_missing_return.is_some()))?;
        let adapted = self.emit_call(
            Callee::Function(protocol.adapter),
            &[regs.state, regs.cursor, protocol.intrinsic, mode],
            protocol.call,
            false,
        )?;
        self.mov(raw, adapted)?;
        self.out.branch(opcode("op_jmp"), &[], wait)?;

        self.out.bind(direct)?;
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
        self.mov(raw, direct_result)?;
        self.out.bind(wait)?;
        let result = self.local()?;
        self.await_into(result, raw)?;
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
