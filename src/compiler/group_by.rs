// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.groupBy` and `Map.groupBy` into ordinary bytecode so the
//! callback runs in the enclosing VM's call stack, exception handlers and
//! instruction budget. The result container and per-item insertion are host
//! calls; see `interpreter/object/group_by.rs` for the adapted WebKit notices.

use super::*;

impl Compiler<'_> {
    pub(super) fn group_by(
        &mut self,
        kind: GroupByKind,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let items = inputs.first().copied().unwrap_or(undefined);
        let callback = inputs.get(1).copied().unwrap_or(undefined);

        // Validate both arguments and make the result before opening the
        // source iterator, as the native builtin does.
        let result = self.emit_call(
            Callee::Host(Host::GroupByPrepare(kind)),
            &[items, callback],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let iterator =
            self.open_sync_iterator(items, true, enumeration::Consumer::GroupBy(kind))?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        let guard = self.protect_iterator(None)?;
        let key = self.emit_call_with_receiver(
            Callee::Register(callback),
            &[iterator.item, index],
            call,
            false,
            None,
        )?;
        let key = if kind == GroupByKind::Object {
            self.group_iterator_property_key(key, call)?
        } else {
            key
        };
        self.emit_call(
            Callee::Host(Host::GroupByAdd(kind)),
            &[result, key, iterator.item],
            call,
            false,
        )?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
