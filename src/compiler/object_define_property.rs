// SPDX-License-Identifier: BSD-3-Clause
//! Lower `Object.defineProperty`, `Reflect.defineProperty` and
//! `Object.defineProperties` descriptor conversion into bytecode so a script
//! getter on a descriptor object runs in its own VM frame. The six fields are
//! read in `ToPropertyDescriptor` order, with the presence check before each
//! `Get`, and the getter/setter callability checks happen as soon as those
//! fields have been read. `Object.defineProperties` records every converted
//! descriptor and defines them only after the whole first pass succeeds. See
//! `interpreter/object/define_property.rs`.

use super::*;

impl Compiler<'_> {
    /// Emit the six `ToPropertyDescriptor` field reads and return their values
    /// and presence flags interleaved after `descriptor`.
    fn descriptor_fields(&mut self, descriptor: i32, call: (usize, usize)) -> Result<Vec<i32>> {
        let undefined = self.constant(Word::UNDEFINED)?;
        // Presence is kept separately from the value so an absent field stays
        // absent even when a later getter mutates the descriptor.
        let fields = [
            ("enumerable", None),
            ("configurable", None),
            ("value", None),
            ("writable", None),
            ("get", Some(Host::DescriptorCheckGetter)),
            ("set", Some(Host::DescriptorCheckSetter)),
        ];
        let mut result = Vec::with_capacity(2 * fields.len());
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
            result.push(value);
            result.push(present);
        }
        Ok(result)
    }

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

        let mut finish = vec![target, property];
        finish.extend(self.descriptor_fields(descriptor, call)?);
        self.emit_call(
            Callee::Host(Host::DefinePropertyFinish(reflect)),
            &finish,
            call,
            false,
        )
    }

    pub(super) fn object_define_properties(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let target_input = inputs.first().copied().unwrap_or(undefined);
        let properties_input = inputs.get(1).copied().unwrap_or(undefined);
        let target = self.emit_call(
            Callee::Host(Host::DefinePropertiesTarget),
            &[target_input, properties_input],
            call,
            false,
        )?;
        let plan = self.emit_call(
            Callee::Host(Host::DefinePropertiesPlan),
            &[properties_input],
            call,
            false,
        )?;
        let zero_key = self.constant(Word::from_i32(0))?;
        let one_key = self.constant(Word::from_i32(1))?;
        let keys = self.get_member((plan, zero_key))?;
        let recheck = self.get_member((plan, one_key))?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((keys, length_key))?;
        // The keys are the enumerable own keys at snapshot time; records stay
        // in that order for the deferred definition pass.
        let records = self.emit_call(Callee::Host(Host::Array), &[length], call, false)?;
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
        let allowed = self.emit_call(
            Callee::Host(Host::DefinePropertiesKeyAllowed),
            &[properties_input, key, recheck],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(allowed)], next)?;
        let descriptor = self.get_member((properties_input, key))?;
        let descriptor = self.emit_call(
            Callee::Host(Host::DescriptorPrepare),
            &[descriptor],
            call,
            false,
        )?;
        let fields = self.descriptor_fields(descriptor, call)?;
        let record = self.emit_call(Callee::Host(Host::DescriptorRecord), &fields, call, false)?;
        self.set_member((records, index), record, true)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.emit_call(
            Callee::Host(Host::DefinePropertiesCommit),
            &[target, keys, records],
            call,
            false,
        )?;
        Ok(target)
    }
}
