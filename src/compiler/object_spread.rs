// SPDX-License-Identifier: BSD-3-Clause
//! Lower one object-literal spread source to a bytecode loop over the own-key
//! snapshot. The value read is an ordinary `Get`, so script accessors resume in
//! their own frames; the target write is a direct own data property.
//! See `interpreter/object/object_spread.rs` for the key helpers.

use super::*;

impl Compiler<'_> {
    pub(super) fn object_spread(
        &mut self,
        target: i32,
        source: i32,
        call: (usize, usize),
    ) -> Result<()> {
        self.copy_data_properties(target, source, &[], call)
    }

    pub(super) fn copy_data_properties(
        &mut self,
        target: i32,
        source: i32,
        excluded: &[i32],
        call: (usize, usize),
    ) -> Result<()> {
        let keys = self.emit_call(Callee::Host(Host::ObjectSpreadKeys), &[source], call, false)?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((keys, length_key))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let key = self.get_member((keys, index))?;
        // Excluded keys do not even trigger a proxy descriptor query.
        for &skip in excluded {
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(key), Register(skip)],
                next,
            )?;
        }
        let allowed = self.emit_call(
            Callee::Host(Host::ObjectKeyAllowed),
            &[source, key],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(allowed)], next)?;
        let value = self.get_member((source, key))?;
        self.set_member((target, key), value, true)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(())
    }
}
