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
                self.object_with_proxy(method, inputs, call)?
            }
            Values | Entries => self.object_enumerable(method, inputs, call)?,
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
