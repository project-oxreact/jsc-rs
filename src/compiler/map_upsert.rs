// SPDX-License-Identifier: BSD-3-Clause
//! `Map.prototype.getOrInsertComputed`: the callback runs before the insertion
//! and may mutate the map, so the compiler lowers the lookup, callback and
//! final set into ordinary bytecode using the VM call stack.

use super::*;
use crate::interpreter::CollectionMethod;

impl Compiler<'_> {
    pub(super) fn map_get_or_insert_computed(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let receiver = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let key = inputs.get(1).copied().unwrap_or(undefined);
        let callback = inputs.get(2).copied().unwrap_or(undefined);
        // Validates the Map receiver and callable callback, and normalizes
        // -0 to +0 before the callback sees the key.
        let key = self.emit_call(
            Callee::Host(Host::MapGetOrInsertComputedKey),
            &[receiver, key, callback],
            call,
            false,
        )?;
        let present = self.emit_call(
            Callee::Host(Host::CollectionMethod(CollectionMethod::Has)),
            &[receiver, key],
            call,
            false,
        )?;
        let existing = self.emit_call(
            Callee::Host(Host::CollectionMethod(CollectionMethod::Get)),
            &[receiver, key],
            call,
            false,
        )?;
        let result = self.local()?;
        let absent = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], absent)?;
        self.mov(result, existing)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(absent)?;
        let value = self.emit_call_with_receiver(
            Callee::Register(callback),
            &[key],
            call,
            false,
            Some(undefined),
        )?;
        // The callback can insert the same key; the native implementation
        // updates that entry's value to the callback result.
        self.emit_call(
            Callee::Host(Host::CollectionMethod(CollectionMethod::Set)),
            &[receiver, key, value],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
