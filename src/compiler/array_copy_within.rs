// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//! The frame of `Array.prototype.copyWithin`. The offsets are converted in the order of the
//! pinned engine (the receiver, its length, then the target, the start and the end), then an
//! array of data elements whose length is still the one that was read is copied by the host,
//! and any other receiver is read and written by bytecode, so property gets, sets, deletes,
//! conversions and typed-array detach or resize checks stay observable.

use super::array_slice::Step;
use super::builtins::ArrayMethod;
use super::conversion::Hint;
use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    /// The frame of `Array.prototype.copyWithin`, with `this`, the target, the start and the
    /// end in its first four registers.
    pub(super) fn copy_within_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let (raw_target, raw_start, raw_end) = (first, first + 1, first + 2);
        let source = self.slice_step(Step::CopyWithinReceiver, &[first - 1], call)?;
        let start_of_region = self.out.position();
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let value = self.primitive(raw_target, call, Hint::Number)?;
        let target = self.slice_step(Step::Start, &[value, length], call)?;
        let value = self.primitive(raw_start, call, Hint::Number)?;
        let start = self.slice_step(Step::Start, &[value, length], call)?;
        let value = self.primitive(raw_end, call, Hint::Number)?;
        let end = self.slice_step(Step::End, &[value, length, raw_end], call)?;

        let done = self.out.new_label();
        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ArrayPlain, &[source, length])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        self.emit_call(
            Callee::Host(Host::ArrayMethod(ArrayMethod::CopyWithin)),
            &[source, target, start, end],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;

        // count = min(length - max(target, start), end - start), floored at 0.
        let target_ge_start = self.binary(BinaryOp::Ge, target, start, call.0)?;
        let max = self.local()?;
        let use_start = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(target_ge_start)], use_start)?;
        self.mov(max, target)?;
        let have_max = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], have_max)?;
        self.out.bind(use_start)?;
        self.mov(max, start)?;
        self.out.bind(have_max)?;
        let length_left = self.binary(BinaryOp::Sub, length, max, call.0)?;
        let source_left = self.binary(BinaryOp::Sub, end, start, call.0)?;
        let count = self.local()?;
        let use_source = self.out.new_label();
        let have_count = self.out.new_label();
        let source_shorter = self.binary(BinaryOp::Lt, source_left, length_left, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(source_shorter)], use_source)?;
        self.mov(count, length_left)?;
        self.out.branch(opcode("op_jmp"), &[], have_count)?;
        self.out.bind(use_source)?;
        self.mov(count, source_left)?;
        self.out.bind(have_count)?;

        let positive = self.binary(BinaryOp::Gt, count, zero, call.0)?;
        let forward = self.out.new_label();
        let loop_head = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(positive)], done)?;

        let from = self.local()?;
        let to = self.local()?;
        let step = self.local()?;
        let one = self.constant(Word::from_i32(1))?;
        let minus_one = self.constant(Word::from_i32(-1))?;
        let start_lt_target = self.binary(BinaryOp::Lt, start, target, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(start_lt_target)], forward)?;
        let start_plus_count = self.binary(BinaryOp::Add, start, count, call.0)?;
        let target_lt_end = self.binary(BinaryOp::Lt, target, start_plus_count, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(target_lt_end)], forward)?;
        // Overlap copies backwards, including the last source element first.
        let last = self.binary(BinaryOp::Sub, start_plus_count, one, call.0)?;
        self.mov(from, last)?;
        let target_plus_count = self.binary(BinaryOp::Add, target, count, call.0)?;
        let last_target = self.binary(BinaryOp::Sub, target_plus_count, one, call.0)?;
        self.mov(to, last_target)?;
        self.mov(step, minus_one)?;
        let backward_ready = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], backward_ready)?;

        self.out.bind(forward)?;
        self.mov(from, start)?;
        self.mov(to, target)?;
        self.mov(step, one)?;
        self.out.bind(backward_ready)?;

        let index = self.snapshot(zero)?;
        self.out.bind(loop_head)?;
        let more = self.binary(BinaryOp::Lt, index, count, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(source), Register(from)],
        )?;
        let missing = self.out.new_label();
        let advance = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], missing)?;
        let value = self.get_member((source, from))?;
        // JSC's copyWithin always uses a throwing index write, even from
        // sloppy script, so a readonly destination reports TypeError.
        let strict = self.strict;
        self.strict = true;
        let written = self.set_member((source, to), value, false);
        self.strict = strict;
        written?;
        self.out.branch(opcode("op_jmp"), &[], advance)?;
        self.out.bind(missing)?;
        let deleted = self.local()?;
        self.emit(
            "op_del_by_val",
            &[
                Register(deleted),
                Register(source),
                Register(to),
                Unsigned(0),
            ],
        )?;
        self.out.bind(advance)?;
        let next_from = self.binary(BinaryOp::Add, from, step, call.0)?;
        self.mov(from, next_from)?;
        let next_to = self.binary(BinaryOp::Add, to, step, call.0)?;
        self.mov(to, next_to)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_head)?;

        self.out.bind(done)?;
        // A throw from a getter, a setter or a trap shows the native function in its stack.
        self.native_frames
            .push((start_of_region..self.out.position(), "copyWithin"));
        Ok(source)
    }
}
