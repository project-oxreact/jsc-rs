// SPDX-License-Identifier: BSD-3-Clause
//! Each Object static runs in its own realm. The caller has already
//! evaluated all arguments, including any extras.

use super::*;
use crate::interpreter::{ObjectMethod, ReflectMethod};

impl Compiler<'_> {
    pub(super) fn reflect_frame(
        &mut self,
        method: ReflectMethod,
        receiver: bool,
    ) -> Result<(i32, usize)> {
        use ReflectMethod::*;
        let first = FIRST_ARGUMENT as i32;
        let arity = method.length() as usize + usize::from(receiver);
        let mut args = [first, first + 1, first + 2, first + 3];
        let inputs = &mut args[..arity];
        let call = (0, 0);
        if method == DefineProperty {
            return Ok((self.object_define_property(inputs, call, true)?, arity));
        }
        if matches!(
            method,
            Get | Set | Has | DeleteProperty | GetOwnPropertyDescriptor
        ) {
            self.emit_call(
                Callee::Host(Host::ReflectKeyTarget(method)),
                &[first],
                call,
                false,
            )?;
            inputs[1] = self.property_key_with_hooks(first + 1, call)?;
        }
        if method == Set {
            // A typed array element takes a primitive, so convert here
            // where the object's hooks can run.
            let element = self.emit_call(
                Callee::Host(Host::ReflectSetNeedsElement),
                inputs,
                call,
                false,
            )?;
            let original = self.local()?;
            self.mov(original, inputs[2])?;
            let ready = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(element)], ready)?;
            let converted = self.primitive(original, call, super::conversion::Hint::Element)?;
            self.mov(original, converted)?;
            self.out.bind(ready)?;
            inputs[2] = original;
            let needs = self.emit_call(
                Callee::Host(Host::ReflectSetNeedsNumber),
                inputs,
                call,
                false,
            )?;
            let fast = self.out.new_label();
            let done = self.out.new_label();
            let result = self.local()?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(needs)], fast)?;
            let first_primitive =
                self.primitive(first + 2, call, super::conversion::Hint::Number)?;
            let first_number = self.local()?;
            self.emit(
                "op_to_number",
                &[
                    Register(first_number),
                    Register(first_primitive),
                    Unsigned(0),
                ],
            )?;
            // Array length conversion runs the object's hooks twice: once in
            // Reflect.set and again in the array length write.
            let primitive = self.primitive(first + 2, call, super::conversion::Hint::Number)?;
            let number = self.local()?;
            self.emit(
                "op_to_number",
                &[Register(number), Register(primitive), Unsigned(0)],
            )?;
            let mut slow = inputs.to_vec();
            slow[2] = number;
            let value = self.emit_call(Callee::Host(Host::Reflect(Set)), &slow, call, false)?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(fast)?;
            let value = self.emit_call(Callee::Host(Host::Reflect(Set)), inputs, call, false)?;
            self.mov(result, value)?;
            self.out.bind(done)?;
            return Ok((result, arity));
        }
        Ok((
            self.emit_call(Callee::Host(Host::Reflect(method)), inputs, call, false)?,
            arity,
        ))
    }

    pub(super) fn object_frame(&mut self, method: ObjectMethod) -> Result<(i32, usize)> {
        use ObjectMethod::*;
        let first = FIRST_ARGUMENT as i32;
        let arity = method.length() as usize;
        let mut args = [first, first + 1, first + 2];
        let inputs = &mut args[..arity];
        let call = (0, 0);
        let result = match method {
            Keys | Freeze | Seal | IsFrozen | IsSealed | GetOwnPropertyDescriptors => {
                self.object_with_proxy(method, inputs, call, method == Keys)?
            }
            Values | Entries => self.object_enumerable(method, inputs, call, false)?,
            Assign => self.object_assign(first, call)?,
            DefineProperty => self.object_define_property(inputs, call, false)?,
            DefineProperties => self.object_define_properties(inputs, call)?,
            Create => self.object_create(inputs, call)?,
            _ => {
                if matches!(method, HasOwn | GetOwnPropertyDescriptor) {
                    self.emit_call(
                        Callee::Host(Host::ObjectHasOwnTarget),
                        &[first],
                        call,
                        false,
                    )?;
                    inputs[1] = self.property_key_with_hooks(first + 1, call)?;
                }
                self.emit_call(Callee::Host(Host::Object(method)), inputs, call, false)?
            }
        };
        Ok((result, arity))
    }
}
