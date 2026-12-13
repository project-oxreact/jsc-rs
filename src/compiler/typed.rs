// SPDX-License-Identifier: BSD-3-Clause
//! Typed array construction shares the VM frame, budget and unwinder
//! used for the other first-class intrinsic constructors.

use super::*;
use interpreter::TypedOp;

impl Compiler<'_> {
    fn typed_step(&mut self, op: TypedOp, inputs: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Typed(op)), inputs, (0, 0), false)
    }

    pub(super) fn typed_construct(&mut self) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let callee = interpreter::CALLEE as i32;
        // A primitive length is checked before GetPrototypeFromConstructor.
        // For objects the prototype precedes even the iterator lookup.
        self.typed_step(TypedOp::CheckLength, &[first])?;
        let prototype = self.iterator_member(target, "prototype")?;
        self.typed_step(
            TypedOp::Construct,
            &[callee, target, prototype, first, first + 1, first + 2],
        )
    }
}
