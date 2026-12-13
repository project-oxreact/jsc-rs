// SPDX-License-Identifier: BSD-3-Clause
//! Splice with observable argument conversion, species or element access.
//! All calls and movements run in the enclosing frame and consume its budget.

use super::array_slice::Step;
use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn borrowed_splice(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::BoxReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let start = if let Some(&raw) = inputs.get(1) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            zero
        };
        let remaining = self.binary(BinaryOp::Sub, length, start, call.0)?;
        let count = if let Some(&raw) = inputs.get(2) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::DeleteCount, &[value, remaining], call)?
        } else if inputs.len() == 2 {
            remaining
        } else {
            zero
        };
        let items = inputs.get(3..).unwrap_or_default();
        let insert = self.constant(Word::from_i32(
            i32::try_from(items.len()).map_err(|_| Error::Limit)?,
        ))?;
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
        for &value in items {
            self.set_array_property(source, at, value)?;
            self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        }
        self.set_array_result_length(source, new_len)?;
        Ok(removed)
    }

    fn delete_array_index(&mut self, source: i32, index: i32) -> Result<()> {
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
