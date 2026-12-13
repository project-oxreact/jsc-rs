// SPDX-License-Identifier: BSD-3-Clause
//! Explicit resource management. Each completed acquisition protects the
//! rest of its scope, including subsequent acquisitions and their cleanup.

use super::*;

pub(super) struct Resource {
    guard: finally::Region,
    receiver: i32,
    method: i32,
    offset: usize,
}

impl Compiler<'_> {
    pub(super) fn scoped_statements(
        &mut self,
        p: &Program,
        body: &[StmtId],
        depth: u16,
    ) -> Result<()> {
        let mark = self.resources.len();
        for &id in body {
            self.statement(p, id, depth)?;
        }
        self.dispose_to(mark)
    }

    pub(super) fn register_resource(&mut self, value: i32, offset: usize) -> Result<()> {
        let receiver = self.snapshot(value)?;
        let method = self.disposal_method(receiver)?;
        let guard = self.protect_region(None)?;
        self.resources.push(Resource {
            guard,
            receiver,
            method,
            offset,
        });
        Ok(())
    }

    fn disposal_method(&mut self, receiver: i32) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let method = self.snapshot(undefined)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(receiver)], done)?;
        let object = self.conversion_test("op_is_object", receiver)?;
        let lookup = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error(
            "TypeError",
            "Disposable value must be an object, null, or undefined",
        )?;
        self.out.bind(lookup)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Dispose)),
            &[],
            (0, 0),
            false,
        )?;
        let value = self.get_member((receiver, key))?;
        self.mov(method, value)?;
        let check = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(method)], check)?;
        self.throw_error("TypeError", "@@dispose must not be undefined or null")?;
        self.out.bind(check)?;
        let callable = self.conversion_test("op_is_callable", method)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], done)?;
        self.throw_error("TypeError", "@@dispose must be callable")?;
        self.out.bind(done)?;
        Ok(method)
    }

    pub(super) fn dispose_to(&mut self, mark: usize) -> Result<()> {
        while self.resources.len() > mark {
            let Resource {
                guard,
                receiver,
                method,
                offset,
            } = self.resources.pop().unwrap();
            self.mark_location(offset);
            self.finish_resource(guard, |c| {
                let done = c.out.new_label();
                c.out
                    .branch(opcode("op_jundefined_or_null"), &[Register(method)], done)?;
                c.emit_call_with_receiver(
                    Callee::Register(method),
                    &[],
                    (0, 0),
                    false,
                    Some(receiver),
                )?;
                c.out.bind(done)?;
                Ok(())
            })?;
        }
        Ok(())
    }
}
