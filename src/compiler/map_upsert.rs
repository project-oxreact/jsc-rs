// SPDX-License-Identifier: BSD-3-Clause
//! Map and WeakMap getOrInsertComputed: the callback runs before the insertion
//! and may mutate the map, so the compiler lowers the lookup, callback and
//! final set into ordinary bytecode using the VM call stack.

use super::*;
use crate::interpreter::CollectionMethod;

impl Compiler<'_> {
    pub(super) fn map_get_or_insert_computed(
        &mut self,
        [receiver, key, callback]: [i32; 3],
        call: (usize, usize),
        weak: bool,
    ) -> Result<i32> {
        use crate::{interpreter::WeakMethod, objects::CollectionKind};
        let undefined = self.constant(Word::UNDEFINED)?;
        // Validation precedes even the hit path. Only Map normalizes -0.
        let (check, has, get, set) = if weak {
            let op = |method| Host::WeakMethod(CollectionKind::Map, method);
            (
                op(WeakMethod::GetOrInsertComputed),
                op(WeakMethod::Has),
                op(WeakMethod::Get),
                op(WeakMethod::Set),
            )
        } else {
            (
                Host::MapGetOrInsertComputedKey,
                Host::CollectionMethod(CollectionMethod::Has),
                Host::CollectionMethod(CollectionMethod::Get),
                Host::CollectionMethod(CollectionMethod::Set),
            )
        };
        let key = self.emit_call(Callee::Host(check), &[receiver, key, callback], call, false)?;
        let present = self.emit_call(Callee::Host(has), &[receiver, key], call, false)?;
        let result = self.local()?;
        let absent = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], absent)?;
        let existing = self.emit_call(Callee::Host(get), &[receiver, key], call, false)?;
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
        self.emit_call(Callee::Host(set), &[receiver, key, value], call, false)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
