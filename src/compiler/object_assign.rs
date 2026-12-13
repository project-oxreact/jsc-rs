// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.assign` into one key-snapshot loop per source. Each source
//! value is read with an ordinary `Get`, so script getters resume in their own
//! VM frames, and each write goes through the same `[[Set]]` path as an
//! ordinary assignment, so inherited and own script setters run there too.
//! The key snapshot and enumerability recheck are shared with object spread;
//! see `interpreter/object/object_assign.rs`.

use super::*;

impl Compiler<'_> {
    pub(super) fn object_assign(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let target_input = inputs.first().copied().unwrap_or(undefined);
        let target = self.emit_call(
            Callee::Host(Host::ObjectAssignPrepare),
            &[target_input],
            call,
            false,
        )?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let zero = self.constant(Word::from_i32(0))?;
        for &source in inputs.iter().skip(1) {
            let keys =
                self.emit_call(Callee::Host(Host::ObjectSpreadKeys), &[source], call, false)?;
            let length = self.get_member((keys, length_key))?;
            let index = self.snapshot(zero)?;
            let step = self.out.new_label();
            let next = self.out.new_label();
            let done = self.out.new_label();
            self.out.bind(step)?;
            let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(more)], done)?;
            let key = self.get_member((keys, index))?;
            let allowed = self.emit_call(
                Callee::Host(Host::ObjectKeyAllowed),
                &[source, key],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(allowed)], next)?;
            let value = self.get_member((source, key))?;
            self.emit_call(
                Callee::Host(Host::ObjectAssignWrite),
                &[target, key, value],
                call,
                false,
            )?;
            self.out.bind(next)?;
            self.emit("op_inc", &[Register(index), Unsigned(0)])?;
            self.out.branch(opcode("op_jmp"), &[], step)?;
            self.out.bind(done)?;
        }
        Ok(target)
    }
}
