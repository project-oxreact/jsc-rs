// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.fromEntries` into ordinary bytecode so source mutations and
//! entry getters use the enclosing VM frame. The validation and direct
//! property insertion are host calls; see `interpreter/object/from_entries.rs`
//! for the adapted WebKit notices.

use super::*;

impl Compiler<'_> {
    pub(super) fn object_from_entries(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let items = inputs.first().copied().unwrap_or(undefined);
        let result = self.emit_call(
            Callee::Host(Host::ObjectFromEntriesPrepare),
            &[items],
            call,
            false,
        )?;
        let iterator = self.open_iterator(items, true)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        let guard = self.protect_iterator(None)?;
        let entry = self.emit_call(
            Callee::Host(Host::ObjectFromEntriesEntry),
            &[iterator.item],
            call,
            false,
        )?;
        let key = self.get_member((entry, zero))?;
        let value = self.get_member((entry, one))?;
        self.emit_call(
            Callee::Host(Host::ObjectFromEntriesAdd),
            &[result, key, value],
            call,
            false,
        )?;
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
