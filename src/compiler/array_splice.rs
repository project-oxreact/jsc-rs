// SPDX-License-Identifier: BSD-3-Clause
//! Splice with observable argument conversion, species or element access.
//! All calls and movements run in the enclosing frame and consume its budget.

use super::array_slice::Step;
use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    /// The frame of `Array.prototype.splice`. How many arguments were passed decides what the
    /// start and the count are, so the frame keeps them all in a rest array: a plain array with
    /// number arguments is spliced in one step by the host method, and anything else, which
    /// can run script while it reads or writes, takes the generic algorithm in this frame, so
    /// its exceptions show the native function in their stack.
    pub(super) fn splice_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let rest = self.local()?;
        self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
        let plain = self.slice_step(Step::PlainSplice, &[receiver, rest], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::SpliceRest),
            &[receiver, rest],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let removed = self.generic_splice(receiver, rest, call)?;
        self.mov(result, removed)?;
        self.out.bind(done)?;
        self.native_frames
            .push((begin..self.out.position(), "splice"));
        Ok(result)
    }

    /// `receiver.splice(...rest)` by the algorithm of the specification, each read and write
    /// observable.
    fn generic_splice(&mut self, receiver: i32, rest: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::SpliceReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let two = self.constant(Word::from_i32(2))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let passed = self.iterator_member(rest, "length")?;

        // Without a first argument the start is `undefined`, which is 0. A fresh array has
        // nothing at index 0 to read, but its prototype could, so only read what was passed.
        let raw = self.snapshot(undefined)?;
        let no_start = self.out.new_label();
        let any = self.binary(BinaryOp::Gt, passed, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(any)], no_start)?;
        let given = self.get_member((rest, zero))?;
        self.mov(raw, given)?;
        self.out.bind(no_start)?;
        let value = self.primitive(raw, call, Hint::Number)?;
        let start = self.slice_step(Step::Start, &[value, length], call)?;
        let remaining = self.binary(BinaryOp::Sub, length, start, call.0)?;

        // No arguments remove nothing, a start alone removes the rest, and a count is
        // converted only when it was passed.
        let count = self.snapshot(zero)?;
        let counted = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(any)], counted)?;
        self.mov(count, remaining)?;
        let many = self.binary(BinaryOp::Gt, passed, one, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(many)], counted)?;
        let given = self.get_member((rest, one))?;
        let value = self.primitive(given, call, Hint::Number)?;
        let converted = self.slice_step(Step::DeleteCount, &[value, remaining], call)?;
        self.mov(count, converted)?;
        self.out.bind(counted)?;

        let insert = self.snapshot(zero)?;
        let no_items = self.out.new_label();
        let items = self.binary(BinaryOp::Gt, passed, two, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(items)], no_items)?;
        let surplus = self.binary(BinaryOp::Sub, passed, two, call.0)?;
        self.mov(insert, surplus)?;
        self.out.bind(no_items)?;
        let delta = self.binary(BinaryOp::Sub, insert, count, call.0)?;
        let new_len = self.binary(BinaryOp::Add, length, delta, call.0)?;
        let max = self.constant(Word::from_number_purified(9007199254740991.0))?;
        let too_long = self.binary(BinaryOp::Gt, new_len, max, call.0)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], valid)?;
        self.throw_error(
            "TypeError",
            "Splice cannot produce an array of length larger than (2 ** 53) - 1",
        )?;
        self.out.bind(valid)?;

        // The array of the removed elements is made first, and no array has a length above
        // 2 ** 32 - 1. A species constructor of an array is given what the array has.
        let largest = self.constant(Word::from_number_purified(4_294_967_295.0))?;
        let too_many = self.binary(BinaryOp::Gt, count, largest, call.0)?;
        let few = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_many)], few)?;
        self.throw_error("RangeError", "Length exceeded the maximum array length")?;
        self.out.bind(few)?;

        // Finish populating the removed range (including its length setter)
        // before making any changes to the source.
        let cursor = self.snapshot(start)?;
        let removed = self.copy_array_range(source, cursor, count, call)?;
        let insert_items = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(delta)], insert_items)?;
        let shrink = self.binary(BinaryOp::Lt, delta, zero, call.0)?;
        let tail = self.binary(BinaryOp::Add, start, count, call.0)?;
        let from = self.snapshot(tail)?;
        let step = self.out.new_label();
        let copy = self.out.new_label();
        let missing = self.out.new_label();
        let advance = self.out.new_label();
        let trim = self.out.new_label();
        // Copy left forwards and right backwards so the ranges may overlap.
        self.out
            .branch(opcode("op_jtrue"), &[Register(shrink)], step)?;
        self.mov(from, length)?;
        self.out.bind(step)?;
        let forward = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(shrink)], forward)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(from), Register(tail)],
            insert_items,
        )?;
        self.emit("op_dec", &[Register(from), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], copy)?;
        self.out.bind(forward)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(from), Register(length)],
            trim,
        )?;
        self.out.bind(copy)?;
        let to = self.binary(BinaryOp::Add, from, delta, call.0)?;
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
        self.out
            .branch(opcode("op_jfalse"), &[Register(shrink)], step)?;
        self.emit("op_inc", &[Register(from), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;

        self.out.bind(trim)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(from), Register(new_len)],
            insert_items,
        )?;
        self.emit("op_dec", &[Register(from), Unsigned(0)])?;
        self.delete_array_index(source, from)?;
        self.out.branch(opcode("op_jmp"), &[], trim)?;
        self.out.bind(insert_items)?;
        let at = self.snapshot(start)?;
        let item = self.snapshot(two)?;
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
        self.set_builtin_length(source, new_len, call)?;
        Ok(removed)
    }

    pub(super) fn delete_array_index(&mut self, source: i32, index: i32) -> Result<()> {
        let deleted = self.local()?;
        self.emit(
            "op_del_by_val",
            &[
                Register(deleted),
                Register(source),
                Register(index),
                Unsigned(0),
            ],
        )
    }
}
