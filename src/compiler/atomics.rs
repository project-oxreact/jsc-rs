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
            Pause => {}
            IsLockFree => inputs[0] = self.primitive(first, (0, 0), Hint::Number)?,
            _ => {
                let len = self.typed_step(TypedOp::Atomic(AtomicOp::Validate(method)), &[first])?;
                let index = self.primitive(first + 1, (0, 0), Hint::Number)?;
                inputs.push(self.typed_step(TypedOp::Atomic(AtomicOp::Index), &[len, index])?);
                for offset in 2..parameters as i32 {
                    let input = first + offset;
                    let value = if method == Notify {
                        // Undefined defaults to all waiters. A conversion
                        // hook returning undefined instead produces NaN.
                        let all = self.constant(Word::from_number_purified(f64::INFINITY))?;
                        let count = self.snapshot(all)?;
                        let undefined = self.constant(Word::UNDEFINED)?;
                        let done = self.out.new_label();
                        self.out.branch(
                            opcode("op_jstricteq"),
                            &[Register(input), Register(undefined)],
                            done,
                        )?;
                        let numeric = self.numeric_input(input)?;
                        self.mov(count, numeric)?;
                        self.out.bind(done)?;
                        count
                    } else if matches!(method, Wait | WaitAsync) && offset == 3 {
                        self.numeric_input(input)?
                    } else {
                        let arg = self.primitive(input, (0, 0), Hint::Element)?;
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
