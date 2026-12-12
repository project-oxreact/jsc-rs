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
        let one = self.constant(Word::from_i32(1))?;
        let true_value = self.constant(Word::TRUE)?;
        let false_value = self.constant(Word::FALSE)?;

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
        let kind = self.emit_call(
            Callee::Host(Host::ArrayFromPrepare),
            &[items, map_fn],
            call,
            false,
        )?;
        let source = self.snapshot(items)?;
        let length = self.local()?;
        self.mov(length, zero)?;
        let dynamic = self.local()?;
        self.mov(dynamic, false_value)?;

        let string_path = self.out.new_label();
        let array_path = self.out.new_label();
        let before_loop = self.out.new_label();

        let is_string = self.binary(BinaryOp::Eq, kind, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_string)], string_path)?;
        let is_array = self.binary(BinaryOp::Eq, kind, one, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_array)], array_path)?;

        // Plain array-like object or scalar: the length is captured once.
        let array_like_length =
            self.emit_call(Callee::Host(Host::ArrayFromLength), &[items], call, false)?;
        self.mov(length, array_like_length)?;
        self.out.branch(opcode("op_jmp"), &[], before_loop)?;

        self.out.bind(string_path)?;
        let string_source = self.emit_call(
            Callee::Host(Host::ArrayFromStringSource),
            &[items],
            call,
            false,
        )?;
        self.mov(source, string_source)?;
        let string_length =
            self.emit_call(Callee::Host(Host::ArrayFromLength), &[source], call, false)?;
        self.mov(length, string_length)?;
        self.out.branch(opcode("op_jmp"), &[], before_loop)?;

        self.out.bind(array_path)?;
        self.mov(dynamic, true_value)?;
        self.out.branch(opcode("op_jmp"), &[], before_loop)?;

        self.out.bind(before_loop)?;
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(zero)],
        )?;
        let index = self.snapshot(zero)?;
        let loop_start = self.out.new_label();
        self.out.bind(loop_start)?;

        // Array iteration reads the length again on every step. Array-like
        // objects and the normalized string source use the captured length.
        let fixed_length = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(dynamic)], fixed_length)?;
        let refreshed =
            self.emit_call(Callee::Host(Host::ArrayFromLength), &[source], call, false)?;
        self.mov(length, refreshed)?;
        self.out.bind(fixed_length)?;

        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let element = self.get_member((source, index))?;
        let mapped = self.emit_call_with_receiver(
            Callee::Register(map_fn),
            &[element, index],
            call,
            false,
            this_arg,
        )?;
        self.set_member((result, index), mapped, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_start)?;

        self.out.bind(done)?;
        Ok(result)
    }
}
