// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.push` and `Array.prototype.pop` on any receiver. A plain array takes the host
//! method in one step; anything else runs the generic algorithm in the frame, every read, write
//! and deletion observable.

use super::array_slice::Step;
use super::*;

impl Compiler<'_> {
    /// The frame of `Array.prototype.push`. The arguments are in a rest array, because their
    /// number decides how the length is checked and how the receiver is stored into.
    pub(super) fn push_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let rest = self.local()?;
        self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
        let plain = self.slice_step(Step::PlainPush, &[receiver, rest], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayPushList),
            &[receiver, rest],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let length = self.generic_push(receiver, rest, call)?;
        self.mov(result, length)?;
        self.out.bind(done)?;
        self.native_frames
            .push((begin..self.out.position(), "push"));
        Ok(result)
    }

    /// `receiver.push(...rest)` by the algorithm of the specification.
    fn generic_push(&mut self, receiver: i32, rest: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::SpliceReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let passed = self.iterator_member(rest, "length")?;
        let new_len = self.binary(BinaryOp::Add, length, passed, call.0)?;
        let max = self.constant(Word::from_number_purified(9007199254740991.0))?;
        let too_long = self.binary(BinaryOp::Gt, new_len, max, call.0)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], valid)?;
        self.throw_error(
            "TypeError",
            "push cannot produce an array of length larger than (2 ** 53) - 1",
        )?;
        self.out.bind(valid)?;

        let at = self.snapshot(length)?;
        let item = self.snapshot(zero)?;
        let next = self.out.new_label();
        let finished = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, item, passed, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], finished)?;
        let value = self.get_member((rest, item))?;
        self.set_array_property(source, at, value)?;
        self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        self.emit("op_inc", &[Register(item), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finished)?;

        // One element pushed onto an array that has no room for it is a range error of its
        // own, after the element was stored.
        let single = self.binary(BinaryOp::StrictEq, passed, one, call.0)?;
        let checked = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(single)], checked)?;
        let real = self.slice_step(Step::RealArray, &[source], call)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(real)], checked)?;
        let largest = self.constant(Word::from_number_purified(4_294_967_295.0))?;
        let beyond = self.binary(BinaryOp::Gt, new_len, largest, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(beyond)], checked)?;
        self.throw_error("RangeError", "Length exceeded the maximum array length")?;
        self.out.bind(checked)?;
        self.set_builtin_length(source, new_len, call)?;
        Ok(new_len)
    }

    /// The frame of `Array.prototype.pop`.
    pub(super) fn pop_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let plain = self.slice_step(Step::PlainPop, &[receiver], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayMethod(builtins::ArrayMethod::Pop)),
            &[receiver],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let element = self.generic_pop(receiver, call)?;
        self.mov(result, element)?;
        self.out.bind(done)?;
        self.native_frames.push((begin..self.out.position(), "pop"));
        Ok(result)
    }

    /// `receiver.pop()` by the algorithm of the specification.
    fn generic_pop(&mut self, receiver: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::SpliceReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let result = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(result, undefined)?;
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(length), Register(zero)],
            done,
        )?;
        let one = self.constant(Word::from_i32(1))?;
        let index = self.binary(BinaryOp::Sub, length, one, call.0)?;
        let element = self.get_member((source, index))?;
        self.mov(result, element)?;
        self.delete_array_index(source, index)?;
        self.set_builtin_length(source, index, call)?;
        let end = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(done)?;
        self.set_builtin_length(source, zero, call)?;
        self.out.bind(end)?;
        Ok(result)
    }
}
