// SPDX-License-Identifier: BSD-3-Clause
//! Compound Object operations use the same ordered internal methods as
//! their individual Reflect counterparts. Each call can suspend and the
//! loop itself consumes the current script's instruction budget.

use super::*;
use crate::interpreter::{ObjectMethod, ReflectMethod};

impl Compiler<'_> {
    pub(super) fn object_with_proxy(
        &mut self,
        method: ObjectMethod,
        inputs: &[i32],
        call: (usize, usize),
        // Object.keys itself, which may forward to a proxy's target. The
        // other listings of keys always take the proxy's.
        forwards: bool,
    ) -> Result<i32> {
        let proxy = self.emit_call(Callee::Host(Host::IsProxy), &inputs[..1], call, false)?;
        let slow = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(proxy)], slow)?;
        if method == ObjectMethod::Keys {
            let count =
                self.emit_call(Callee::Host(Host::TypedKeyCount), &inputs[..1], call, false)?;
            self.out
                .branch(opcode("op_jnundefined_or_null"), &[Register(count)], slow)?;
        }
        let result = self.emit_call(Callee::Host(Host::Object(method)), inputs, call, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(slow)?;
        let value = if method == ObjectMethod::Keys {
            self.object_enumerable(method, inputs, call, forwards)?
        } else {
            self.proxy_descriptors(method, inputs[0], call)?
        };
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `Object.getOwnPropertyDescriptors` follows the `ownKeys` order, asks
    /// the descriptor trap once per key, skips absent descriptors, preserves
    /// symbol keys in the result, and lets an abrupt trap end the call.
    fn proxy_descriptors(
        &mut self,
        method: ObjectMethod,
        object: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let done = self.out.new_label();
        let test = matches!(method, ObjectMethod::IsFrozen | ObjectMethod::IsSealed);
        let descriptors = method == ObjectMethod::GetOwnPropertyDescriptors;
        let result = self.local()?;
        if descriptors {
            self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        } else if test {
            let extensible = self.emit_call(
                Callee::Host(Host::Reflect(ReflectMethod::IsExtensible)),
                &[object],
                call,
                false,
            )?;
            let no = self.constant(Word::FALSE)?;
            self.mov(result, no)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(extensible)], done)?;
            let yes = self.constant(Word::TRUE)?;
            self.mov(result, yes)?;
        } else {
            self.emit_call(
                Callee::Host(Host::Object(ObjectMethod::PreventExtensions)),
                &[object],
                call,
                false,
            )?;
            self.mov(result, object)?;
        }
        let keys = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::OwnKeys)),
            &[object],
            call,
            false,
        )?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((keys, length_key))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let key = self.get_member((keys, index))?;
        // Seal requests configurable:false even for a key that disappeared.
        let desc = if method == ObjectMethod::Seal {
            self.constant(Word::UNDEFINED)?
        } else {
            let desc = self.emit_call(
                Callee::Host(Host::Reflect(ReflectMethod::GetOwnPropertyDescriptor)),
                &[object, key],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(desc)], next)?;
            desc
        };
        if descriptors {
            self.set_member((result, key), desc, true)?;
        } else {
            let status = self.emit_call(
                Callee::Host(Host::ProxyIntegrity(method)),
                &[object, key, desc],
                call,
                false,
            )?;
            if test {
                self.mov(result, status)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(result)], done)?;
            }
        }
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
