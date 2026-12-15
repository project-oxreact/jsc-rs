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
use crate::interpreter::{ReflectMethod, TypedOp};
use conversion::Hint;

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

    // ArraySetLength calls ToUint32 and ToNumber separately on the original
    // value. A hook can mutate the array or throw on either call. Keep both
    // conversions in the VM and let the final definition see the updated array.
    fn array_descriptor_length(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        let mut numbers = [0; 2];
        for number in &mut numbers {
            let primitive = self.primitive(value, call, Hint::Number)?;
            *number = self.emit_call(Callee::Host(Host::ToNumber), &[primitive], call, false)?;
        }
        self.emit_call(Callee::Host(Host::CheckArrayLength), &numbers, call, false)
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
        // Validate before coercion. A symbol on a typed array has
        // ordinary descriptor semantics, independent of indexed storage.
        let target = self.emit_call(
            Callee::Host(Host::DefinePropertyTarget(reflect)),
            &[target_input, descriptor_input],
            call,
            false,
        )?;
        let property = self.property_key_with_hooks(property_input, call)?;
        let descriptor = self.emit_call(
            Callee::Host(Host::DescriptorPrepare),
            &[descriptor_input],
            call,
            false,
        )?;

        // A descriptor with only data fields needs no script calls. A
        // declined fast path returns undefined before reading any getter.
        let result = self.emit_call(
            Callee::Host(Host::DefineDataFields(reflect)),
            &[target, property, descriptor],
            call,
            false,
        )?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(result)], done)?;
        let mut finish = vec![target, property];
        finish.extend(self.descriptor_fields(descriptor, call)?);
        // An object value stored into a typed array element converts in script, after the
        // checks that precede it, and the store then ignores an index the conversion broke.
        let converts = self.typed_step(TypedOp::DefineCheck, &finish)?;
        let plain = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(converts)], plain)?;
        // The field list is the target, the key, then each value with its presence flag.
        let value = self.primitive(finish[6], call, Hint::Element)?;
        self.typed_step(TypedOp::DefineStore, &[target, property, value])?;
        let success = if reflect {
            self.constant(Word::TRUE)?
        } else {
            target
        };
        self.mov(result, success)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(plain)?;
        // A descriptor containing both a value and an accessor is invalid.
        // Let the normal validator reject it before any value conversion.
        let ready = self.out.new_label();
        let length = self.emit_call(
            Callee::Host(Host::ArrayLengthDefinition),
            &[target, property],
            call,
            false,
        )?;
        for flag in [length, finish[7]] {
            self.out
                .branch(opcode("op_jfalse"), &[Register(flag)], ready)?;
        }
        for accessor in [finish[11], finish[13]] {
            self.out
                .branch(opcode("op_jtrue"), &[Register(accessor)], ready)?;
        }
        let converted = self.array_descriptor_length(finish[6], call)?;
        self.mov(finish[6], converted)?;
        self.out.bind(ready)?;
        let defined = self.emit_call(
            Callee::Host(Host::DefinePropertyFinish(reflect)),
            &finish,
            call,
            false,
        )?;
        self.mov(result, defined)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// Emit the shared `Object.defineProperties` conversion and commit steps
    /// for an already-validated target and property-list argument.
    fn define_properties_from(
        &mut self,
        target: i32,
        properties: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let keys = self.local()?;
        let recheck = self.local()?;
        // A proxy property list takes its ownKeys snapshot through the trap.
        // The per-key loop then asks its descriptor trap for enumerability.
        let property_proxy =
            self.emit_call(Callee::Host(Host::IsProxy), &[properties], call, false)?;
        let proxy_plan = self.out.new_label();
        let plan_done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(property_proxy)], proxy_plan)?;
        let plan = self.emit_call(
            Callee::Host(Host::DefinePropertiesPlan),
            &[properties],
            call,
            false,
        )?;
        let zero_key = self.constant(Word::from_i32(0))?;
        let one_key = self.constant(Word::from_i32(1))?;
        let plan_keys = self.get_member((plan, zero_key))?;
        self.mov(keys, plan_keys)?;
        let plan_recheck = self.get_member((plan, one_key))?;
        self.mov(recheck, plan_recheck)?;
        self.out.branch(opcode("op_jmp"), &[], plan_done)?;
        self.out.bind(proxy_plan)?;
        let proxy_keys = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::OwnKeys)),
            &[properties],
            call,
            false,
        )?;
        self.mov(keys, proxy_keys)?;
        let recheck_all = self.constant(Word::TRUE)?;
        self.mov(recheck, recheck_all)?;
        self.out.bind(plan_done)?;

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
            &[properties, key, recheck],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(allowed)], next)?;
        let descriptor = self.get_member((properties, key))?;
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

        // A proxy target defines one key per bytecode call so its trap can
        // suspend and resume with the remaining keys still pending.
        let target_proxy = self.emit_call(Callee::Host(Host::IsProxy), &[target], call, false)?;
        let per_key = self.out.new_label();
        let commit_done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(target_proxy)], per_key)?;
        // Direct arrays also need resumable coercion of the length value.
        let resumable =
            self.emit_call(Callee::Host(Host::DefinesPerKey), &[target], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(resumable)], per_key)?;
        // A typed array converts each object value in script, between its definitions.
        let typed = self.typed_step(TypedOp::IsTypedArray, &[target])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(typed)], per_key)?;
        self.emit_call(
            Callee::Host(Host::DefinePropertiesCommit),
            &[target, keys, records],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], commit_done)?;
        self.out.bind(per_key)?;
        let commit_index = self.snapshot(zero)?;
        let commit_step = self.out.new_label();
        let commit_next = self.out.new_label();
        self.out.bind(commit_step)?;
        let more = self.binary(BinaryOp::Lt, commit_index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], commit_done)?;
        let key = self.get_member((keys, commit_index))?;
        let record = self.get_member((records, commit_index))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(record)],
            commit_next,
        )?;
        let converts = self.typed_step(TypedOp::DefineRecordCheck, &[target, key, record])?;
        let plain = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(converts)], plain)?;
        // Slot 2 of a record holds the value.
        let slot = self.constant(Word::from_i32(2))?;
        let value = self.get_member((record, slot))?;
        let value = self.primitive(value, call, Hint::Element)?;
        self.typed_step(TypedOp::DefineStore, &[target, key, value])?;
        self.out.branch(opcode("op_jmp"), &[], commit_next)?;
        self.out.bind(plain)?;
        let ready = self.out.new_label();
        let length = self.emit_call(
            Callee::Host(Host::ArrayLengthDefinition),
            &[target, key],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(length)], ready)?;
        // Descriptor records are private arrays with a presence flag at 1
        // and the value at 2. Finish the first pass before coercing anything.
        let present = self.get_member((record, one_key))?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], ready)?;
        let value_slot = self.constant(Word::from_i32(2))?;
        let original = self.get_member((record, value_slot))?;
        let converted = self.array_descriptor_length(original, call)?;
        self.set_member((record, value_slot), converted, false)?;
        self.out.bind(ready)?;
        self.emit_call(
            Callee::Host(Host::DefinePropertiesCommitAt),
            &[target, key, record],
            call,
            false,
        )?;
        self.out.bind(commit_next)?;
        self.emit("op_inc", &[Register(commit_index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], commit_step)?;
        self.out.bind(commit_done)?;
        Ok(())
    }

    pub(super) fn object_define_properties(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let target_input = inputs.first().copied().unwrap_or(undefined);
        let properties = inputs.get(1).copied().unwrap_or(undefined);
        let target = self.emit_call(
            Callee::Host(Host::DefinePropertiesTarget),
            &[target_input, properties],
            call,
            false,
        )?;
        self.define_properties_from(target, properties, call)?;
        Ok(target)
    }

    pub(super) fn object_create(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let proto = inputs.first().copied().unwrap_or(undefined);
        let properties = inputs.get(1).copied().unwrap_or(undefined);
        let target = self.emit_call(
            Callee::Host(Host::ObjectCreateTarget),
            &[proto, properties],
            call,
            false,
        )?;
        let done = self.out.new_label();
        let absent = self.binary(BinaryOp::StrictEq, properties, undefined, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(absent)], done)?;
        self.define_properties_from(target, properties, call)?;
        self.out.bind(done)?;
        Ok(target)
    }
}
