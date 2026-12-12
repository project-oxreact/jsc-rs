// SPDX-License-Identifier: BSD-3-Clause
//! Lower callback-form `Array.from` into ordinary bytecode so map callbacks use
//! the enclosing VM's call stack, exception handlers and instruction budget.
//! The no-callback form stays on the existing host path.

use super::*;

impl Compiler<'_> {
    /// `Array.from(items, mapFn, thisArg)`. The caller has already evaluated
    /// every argument. A runtime-undefined map function falls back to the
    /// no-callback host call, preserving the existing fast path.
    pub(super) fn array_from_callback(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let items = inputs[0];
        let map_fn = inputs[1];
        let this_arg = inputs.get(2).copied();
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;

        let result = self.local()?;
        let done = self.out.new_label();

        let is_undefined = self.binary(BinaryOp::StrictEq, map_fn, undefined, call.0)?;
        let callback = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undefined)], callback)?;
        let plain = self.emit_call(Callee::Host(Host::ArrayFrom), &[items], call, false)?;
        self.mov(result, plain)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(callback)?;
        // Array-like objects capture their length once. An undefined length
        // selects the same live intrinsic iterator used by for-of.
        let length = self.emit_call(
            Callee::Host(Host::ArrayFromPrepare),
            &[items, map_fn],
            call,
            false,
        )?;
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(zero)],
        )?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let indexed = self.out.new_label();
        let invoke = self.out.new_label();
        let element = self.local()?;
        let iterable = self.binary(BinaryOp::StrictEq, length, undefined, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(iterable)], indexed)?;
        let iterator = self.open_iterator(items, true)?;
        self.out.bind(step)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(iterable)], indexed)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        self.emit_call(
            Callee::Host(Host::ArrayFromLimit),
            &[items, index],
            call,
            false,
        )?;
        self.mov(element, iterator.item)?;
        self.out.branch(opcode("op_jmp"), &[], invoke)?;

        self.out.bind(indexed)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let item = self.get_member((items, index))?;
        self.mov(element, item)?;
        self.out.bind(invoke)?;
        let mapped = self.emit_call_with_receiver(
            Callee::Register(map_fn),
            &[element, index],
            call,
            false,
            this_arg,
        )?;
        self.set_member((result, index), mapped, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;

        self.out.bind(done)?;
        Ok(result)
    }
}
