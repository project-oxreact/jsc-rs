// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.shift` and `Array.prototype.unshift` on any receiver. A plain array takes the
//! host method in one step; anything else runs the generic algorithm in the frame, every read,
//! write and deletion observable.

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

    /// The frame of `Array.prototype.unshift`. The arguments are in a rest array, because their
    /// number decides how far the elements move.
    pub(super) fn unshift_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let rest = self.local()?;
        self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
        let plain = self.slice_step(Step::PlainUnshift, &[receiver, rest], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayUnshiftList),
            &[receiver, rest],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let length = self.generic_unshift(receiver, rest, call)?;
        self.mov(result, length)?;
        self.out.bind(done)?;
        self.native_frames
            .push((begin..self.out.position(), "unshift"));
        Ok(result)
    }

    /// `receiver.unshift(...rest)` by the algorithm of the specification: the elements move up by
    /// the number of arguments, from the last, then the arguments are stored and the length set.
    fn generic_unshift(&mut self, receiver: i32, rest: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::SpliceReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let passed = self.iterator_member(rest, "length")?;
        let new_len = self.binary(BinaryOp::Add, length, passed, call.0)?;
        let finish = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(passed), Register(zero)],
            finish,
        )?;

        let max = self.constant(Word::from_number_purified(9007199254740991.0))?;
        let too_long = self.binary(BinaryOp::Gt, new_len, max, call.0)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], valid)?;
        self.throw_error(
            "TypeError",
            "unshift cannot produce an array of length larger than (2 ** 53) - 1",
        )?;
        self.out.bind(valid)?;
        // An array that cannot have the length is refused before an element moves.
        let real = self.slice_step(Step::RealArray, &[source], call)?;
        let room = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(real)], room)?;
        let largest = self.constant(Word::from_number_purified(4_294_967_295.0))?;
        let beyond = self.binary(BinaryOp::Gt, new_len, largest, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(beyond)], room)?;
        self.throw_error("RangeError", "Length exceeded the maximum array length")?;
        self.out.bind(room)?;

        let at = self.snapshot(length)?;
        let next = self.out.new_label();
        let insert = self.out.new_label();
        let missing = self.out.new_label();
        let advance = self.out.new_label();
        self.out.bind(next)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(at), Register(zero)],
            insert,
        )?;
        let from = self.binary(BinaryOp::Sub, at, one, call.0)?;
        let to = self.binary(BinaryOp::Add, from, passed, call.0)?;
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
        self.emit("op_dec", &[Register(at), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;

        self.out.bind(insert)?;
        let item = self.snapshot(zero)?;
        let more = self.out.new_label();
        self.out.bind(more)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(item), Register(passed)],
            finish,
        )?;
        let value = self.get_member((rest, item))?;
        self.set_array_property(source, item, value)?;
        self.emit("op_inc", &[Register(item), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], more)?;
        self.out.bind(finish)?;
        self.set_builtin_length(source, new_len, call)?;
        Ok(new_len)
    }
}
