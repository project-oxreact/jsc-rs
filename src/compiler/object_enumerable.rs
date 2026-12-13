// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.values` and `Object.entries` into a bytecode loop over the
//! subject's own string-key snapshot. Each value read is an ordinary `Get`, so
//! a script getter resumes in its own VM frame, sees later mutations and can
//! throw before the next key is considered. The per-key existence and
//! enumerability check is a host call; see `interpreter/object/object_enumerable.rs`.

use super::*;
use crate::interpreter::ObjectMethod;

impl Compiler<'_> {
    /// Ordinary keys need no script calls. For proxies the key snapshot
    /// and each descriptor query may independently suspend or throw.
    pub(super) fn keys_with_proxy(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let proxy = self.emit_call(Callee::Host(Host::IsProxy), &inputs[..1], call, false)?;
        let slow = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(proxy)], slow)?;
        let result = self.emit_call(
            Callee::Host(Host::Object(ObjectMethod::Keys)),
            inputs,
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(slow)?;
        let keys = self.object_enumerable(ObjectMethod::Keys, inputs, call)?;
        self.mov(result, keys)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn object_enumerable(
        &mut self,
        method: ObjectMethod,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let source = inputs.first().copied().unwrap_or(undefined);
        let keys = self.emit_call(
            Callee::Host(Host::ObjectEnumerableKeys(method)),
            &[source],
            call,
            false,
        )?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((keys, length_key))?;
        let result = self.emit_call(Callee::Host(Host::Array), &[], call, false)?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let output = self.snapshot(zero)?;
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
