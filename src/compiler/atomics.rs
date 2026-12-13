// SPDX-License-Identifier: BSD-3-Clause
//! Each observable conversion is in the same VM as the caller. Snapshot
//! the view length before ToIndex and revalidate access after conversion.
use super::*;
use conversion::Hint;
use interpreter::{AtomicMethod, AtomicOp, TypedOp};

impl Compiler<'_> {
    pub(super) fn atomic_frame(
        &mut self,
        method: AtomicMethod,
        first: i32,
    ) -> Result<(i32, usize)> {
        use AtomicMethod::*;
        let mut inputs = vec![first];
        let parameters = method.length().max(1) as usize;
        match method {
            Wait | WaitAsync | Pause => {}
            IsLockFree => inputs[0] = self.primitive(first, (0, 0), Hint::Number)?,
            _ => {
                let len = self.typed_step(
                    TypedOp::Atomic(AtomicOp::Validate {
                        notify: method == Notify,
                    }),
                    &[first],
                )?;
                let index = self.primitive(first + 1, (0, 0), Hint::Number)?;
                inputs.push(self.typed_step(TypedOp::Atomic(AtomicOp::Index), &[len, index])?);
                for offset in 2..parameters as i32 {
                    let hint = if method == Notify {
                        Hint::Number
                    } else {
                        Hint::Element
                    };
                    let arg = self.primitive(first + offset, (0, 0), hint)?;
                    let value = if method == Notify {
                        arg
                    } else {
                        self.typed_step(TypedOp::Atomic(AtomicOp::Operand), &[first, arg])?
                    };
                    inputs.push(value);
                }
            }
        }
        let result = self.typed_step(TypedOp::Atomic(AtomicOp::Apply(method)), &inputs)?;
        Ok((result, parameters))
    }
}
