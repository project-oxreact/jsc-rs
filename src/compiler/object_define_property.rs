// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.defineProperty` and `Reflect.defineProperty` descriptor
//! conversion into bytecode so a script getter on the descriptor object runs in
//! its own VM frame. The six fields are read in `ToPropertyDescriptor` order,
//! with the presence check before each `Get`, and the getter/setter callability
//! checks happen as soon as those fields have been read. The final definition is
//! a host call; see `interpreter/object/define_property.rs`.

use super::*;

impl Compiler<'_> {
    pub(super) fn object_define_property(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
        reflect: bool,
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let target_input = inputs.first().copied().unwrap_or(undefined);
        let property_input = inputs.get(1).copied().unwrap_or(undefined);
        let descriptor_input = inputs.get(2).copied().unwrap_or(undefined);
        // The ordinary Object method still rejects typed arguments before any
        // of them is coerced or read; Reflect.defineProperty has no such guard.
        let target = self.emit_call(
            Callee::Host(Host::DefinePropertyTarget(reflect)),
            &[target_input, property_input, descriptor_input],
            call,
            false,
        )?;
        let property = self.emit_call(
            Callee::Host(Host::DefinePropertyKey),
            &[property_input],
            call,
            false,
        )?;
        let descriptor = self.emit_call(
            Callee::Host(Host::DescriptorPrepare),
            &[descriptor_input],
            call,
            false,
        )?;

        // ToPropertyDescriptor reads the fields in this order. Presence is kept
        // separately from the value so an absent field stays absent even when a
        // later getter mutates the descriptor.
        let fields = [
            ("enumerable", None),
            ("configurable", None),
            ("value", None),
            ("writable", None),
            ("get", Some(Host::DescriptorCheckGetter)),
            ("set", Some(Host::DescriptorCheckSetter)),
        ];
        let mut values = Vec::with_capacity(fields.len());
        let mut presences = Vec::with_capacity(fields.len());
        for (name, check) in fields {
            let name = self.constant(RuntimeValue::text(name))?;
            let present = self.emit_call(
                Callee::Host(Host::DescriptorHasField),
                &[descriptor, name],
                call,
                false,
            )?;
            let value = self.snapshot(undefined)?;
            let absent = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(present)], absent)?;
            let found = self.get_member((descriptor, name))?;
            self.mov(value, found)?;
            if let Some(check) = check {
                self.emit_call(Callee::Host(check), &[value], call, false)?;
            }
            self.out.bind(absent)?;
            values.push(value);
            presences.push(present);
        }

        let mut finish = Vec::with_capacity(2 + 2 * fields.len());
        finish.push(target);
        finish.push(property);
        for (value, present) in values.into_iter().zip(presences) {
            finish.push(value);
            finish.push(present);
        }
        self.emit_call(
            Callee::Host(Host::DefinePropertyFinish(reflect)),
            &finish,
            call,
            false,
        )
    }
}
