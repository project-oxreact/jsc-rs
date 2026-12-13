// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.shift` on any receiver. A plain array takes the host method in one step;
//! anything else runs the generic algorithm in the frame, every read, write and deletion
//! observable.

use super::array_slice::Step;
use super::*;

impl Compiler<'_> {
    /// The frame of `Array.prototype.shift`.
    pub(super) fn shift_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let plain = self.slice_step(Step::PlainShift, &[receiver], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayMethod(builtins::ArrayMethod::Shift)),
            &[receiver],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let first = self.generic_shift(receiver, call)?;
        self.mov(result, first)?;
        self.out.bind(done)?;
        self.native_frames
            .push((begin..self.out.position(), "shift"));
        Ok(result)
    }

    /// `receiver.shift()` by the algorithm of the specification: the first element is read, every
    /// later one is moved down by one (or its place deleted, if it is a hole), then the last
    /// place is deleted and the length set.
    fn generic_shift(&mut self, receiver: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::SpliceReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let result = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(result, undefined)?;
        let empty = self.out.new_label();
        let end = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(length), Register(zero)],
            empty,
        )?;
        let first = self.get_member((source, zero))?;
        self.mov(result, first)?;

        let from = self.snapshot(one)?;
        let next = self.out.new_label();
        let trim = self.out.new_label();
        let missing = self.out.new_label();
        let advance = self.out.new_label();
        self.out.bind(next)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(from), Register(length)],
            trim,
        )?;
        let to = self.binary(BinaryOp::Sub, from, one, call.0)?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(source), Register(from)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], missing)?;
        let value = self.get_member((source, from))?;
        self.set_array_property(source, to, value)?;
        self.out.branch(opcode("op_jmp"), &[], advance)?;
        self.out.bind(missing)?;
        self.delete_array_index(source, to)?;
        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(from), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;

        self.out.bind(trim)?;
        let last = self.binary(BinaryOp::Sub, length, one, call.0)?;
        self.delete_array_index(source, last)?;
        self.set_builtin_length(source, last, call)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(empty)?;
        self.set_builtin_length(source, zero, call)?;
        self.out.bind(end)?;
        Ok(result)
    }
}
