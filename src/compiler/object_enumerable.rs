// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.values` and `Object.entries` into a bytecode loop over the
//! subject's own string-key snapshot. Each value read is an ordinary `Get`, so
//! a script getter resumes in its own VM frame, sees later mutations and can
//! throw before the next key is considered. The per-key existence and
//! enumerability check is a host call; see `interpreter/object/object_enumerable.rs`.

use super::*;
use crate::interpreter::ObjectMethod;

impl Compiler<'_> {
    pub(super) fn object_enumerable(
        &mut self,
        method: ObjectMethod,
        inputs: &[i32],
        call: (usize, usize),
        forwards: bool,
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let source = inputs.first().copied().unwrap_or(undefined);
        let source = if forwards {
            self.emit_call(Callee::Host(Host::ListedKeysSource), &[source], call, false)?
        } else {
            source
        };
        let mut keys = self.emit_call(
            Callee::Host(Host::ObjectEnumerableKeys(method)),
            &[source],
            call,
            false,
        )?;
        if method == ObjectMethod::Keys {
            keys = self.emit_call(
                Callee::Host(Host::ClassKeyOrder),
                &[source, keys],
                call,
                false,
            )?;
        }
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((keys, length_key))?;
        let result = self.emit_call(Callee::Host(Host::Array), &[], call, false)?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let output = self.snapshot(zero)?;
        // Typed indices are virtual enumerable own keys. Emit them
        // incrementally before the named keys so an instruction limit
        // also bounds the work and allocation for a large view.
        if method == ObjectMethod::Keys {
            let count =
                self.emit_call(Callee::Host(Host::TypedKeyCount), &[source], call, false)?;
            let names = self.out.new_label();
            let numeric = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(count)], names)?;
            self.out.bind(numeric)?;
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(output), Register(count)],
                names,
            )?;
            let key = self.emit_call(Callee::Host(Host::ToStringValue), &[output], call, false)?;
            self.set_member((result, output), key, true)?;
            self.emit("op_inc", &[Register(output), Unsigned(0)])?;
            self.out.branch(opcode("op_jmp"), &[], numeric)?;
            self.out.bind(names)?;
        }
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let key = self.get_member((keys, index))?;
        // A C class lists names which it need not also describe.
        let append = self.out.new_label();
        if method == ObjectMethod::Keys {
            let listed = self.emit_call(
                Callee::Host(Host::ClassListedKey),
                &[source, key],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(listed)], next)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(listed)], append)?;
        }
        let allowed = self.emit_call(
            Callee::Host(Host::ObjectKeyAllowed),
            &[source, key],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(allowed)], next)?;
        self.out.bind(append)?;
        let value = if method == ObjectMethod::Keys {
            key
        } else {
            self.get_member((source, key))?
        };
        let item = if method == ObjectMethod::Entries {
            self.emit_call(Callee::Host(Host::Array), &[key, value], call, false)?
        } else {
            value
        };
        self.set_member((result, output), item, true)?;
        self.emit("op_inc", &[Register(output), Unsigned(0)])?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
