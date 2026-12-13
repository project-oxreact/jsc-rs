// SPDX-License-Identifier: BSD-3-Clause
//! Boxed entry and exit boundary. Only tagged Int32 formal arguments
//! enter this tier. Rejecting another value is a request to stay in the
//! caller, never a JavaScript exception or an implicit ToNumber.
use super::*;
use crate::values::ValueBits;

impl Scalar {
    pub fn boxed(self) -> ValueBits {
        match self {
            Self::Boolean(b) => ValueBits::from_bool(b),
            Self::Int32(x) => ValueBits::from_i32(x),
        }
    }
}
impl Lowered {
    /// Check all formal parameters before evaluating the first node.
    /// No argument, including an unused one, is silently dropped.
    pub fn enter(
        &self,
        args: &[RuntimeValue],
        budget: &mut Budget<'_>,
    ) -> Result<Execution, Fault> {
        if args.len() != self.source.parameters {
            return Err(Fault::Arguments);
        }
        let mut unboxed = [0; b3::GPR_COUNT as usize];
        for (index, arg) in args.iter().enumerate() {
            budget.step()?;
            let RuntimeValue::Scalar(bits) = arg else {
                return Err(Fault::ArgumentType(index));
            };
            unboxed[index] = bits.as_i32().ok_or(Fault::ArgumentType(index))?;
        }
        self.capture_b3_with(&unboxed[..args.len()], budget)
    }
}
impl Snapshot {
    /// Materialize one bytecode slot at the origin being retried. The
    /// caller owns `this` and the constant pool. Absent locals have no
    /// recoverable value and must not be interpreted as boxed undefined.
    pub fn register(&self, reg: Vr) -> Option<ValueBits> {
        match reg {
            Vr::Local(slot) => self
                .saved
                .get(slot as usize)?
                .map(|(_, value)| value.boxed()),
            Vr::Argument(raw) => self
                .arguments
                .get(raw.checked_sub(FIRST)? as usize)
                .copied()
                .map(ValueBits::from_i32),
            Vr::Constant(_) => None,
        }
    }
}
