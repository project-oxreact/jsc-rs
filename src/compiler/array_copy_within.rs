// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//! Lower `Array.prototype.copyWithin.call` over array-like receivers through
//! bytecode so property gets, sets, deletes, conversions and typed-array
//! detach or resize checks stay observable.

use super::array_slice::Step;
use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn borrowed_copy_within(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::CopyWithinReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let target = if let Some(&raw) = inputs.get(1) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            zero
        };
        let start = if let Some(&raw) = inputs.get(2) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            zero
        };
        let end = if let Some(&raw) = inputs.get(3) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::End, &[value, length, raw], call)?
        } else {
            length
        };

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

        let done = self.out.new_label();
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
        Ok(source)
    }
}
