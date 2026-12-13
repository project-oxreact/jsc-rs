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
        let direct = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(method)],
            direct,
        )?;
        self.emit_call(Callee::Host(Host::AsyncFromSync), &[source], call, false)?;
        self.out.bind(direct)?;
        // Opening is synchronous. Cache next before entering the loop,
        // but defer the return lookup until an abrupt exit.
        let state = self.iterator_call(source, method, &[], call)?;
        let cursor = self.iterator_member(state, "next")?;
        Ok(IteratorRegs {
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
        iterator: i32,
        method: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let raw = self.emit_call_with_receiver(
            Callee::Register(method),
            &[],
            call,
            false,
            Some(iterator),
        )?;
        let result = self.local()?;
        self.await_into(result, raw)?;
        self.require_iterator_result(result, call)?;
        Ok(result)
    }

    pub(super) fn async_iterator_step(
        &mut self,
        regs: &IteratorRegs,
        protocol: AsyncIterator,
    ) -> Result<()> {
        let result = self.await_iteration_result(regs.state, regs.cursor, protocol.call)?;
        let done = self.iterator_member(result, "done")?;
        self.mov(regs.done, done)?;
        let exhausted = self.out.new_label();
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
        let method = self.iterator_member(regs.state, "return")?;
        let missing = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            missing,
        )?;
        self.await_iteration_result(regs.state, method, protocol.call)?;
        self.out.bind(missing)?;
        Ok(())
    }
}
