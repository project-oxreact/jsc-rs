// SPDX-License-Identifier: BSD-3-Clause
//! Boxed entry and exit boundary. Only tagged Number and Boolean arguments
//! enter this tier. Rejecting another value is a request to stay in the
//! caller, never a JavaScript exception or an implicit ToNumber.
use super::*;
use crate::values::ValueBits;

impl Scalar {
    pub fn boxed(self) -> ValueBits {
        match self {
            Self::Double(x) => ValueBits::from_number_purified(f64::from_bits(x)),
            Self::Boolean(b) => ValueBits::from_bool(b),
            Self::Int32(x) => ValueBits::from_i32(x),
        }
    }
}
impl Lowered {
    pub fn signature(&self) -> &[Rep] {
        &self.source.signature
    }
    pub(super) fn legacy_args(&self, args: &[i32]) -> Result<Vec<Scalar>, Fault> {
        if args.len() != self.signature().len() {
            return Err(Fault::Arguments);
        }
        self.signature()
            .iter()
            .zip(args)
            .enumerate()
            .map(|(i, (rep, &x))| match rep {
                Rep::Int32 => Ok(Scalar::Int32(x)),
                Rep::Boolean if matches!(x, 0 | 1) => Ok(Scalar::Boolean(x != 0)),
                _ => Err(Fault::ArgumentType(i)),
            })
            .collect()
    }
    pub(super) fn check_args(&self, args: &[Scalar]) -> Result<(), Fault> {
        if args.len() != self.signature().len() {
            return Err(Fault::Arguments);
        }
        for (i, (&x, rep)) in args.iter().zip(self.signature()).enumerate() {
            if x.rep() != *rep {
                return Err(Fault::ArgumentType(i));
            }
        }
        Ok(())
    }
    /// Check all formal parameters before evaluating the first node.
    /// No argument, including an unused one, is silently dropped.
    pub fn enter(
        &self,
        args: &[RuntimeValue],
        budget: &mut Budget<'_>,
    ) -> Result<Execution, Fault> {
        if args.len() != self.signature().len() {
            return Err(Fault::Arguments);
        }
        let mut unboxed = [Scalar::Int32(0); b3::GPR_COUNT as usize];
        for (index, arg) in args.iter().enumerate() {
            budget.step()?;
            let RuntimeValue::Scalar(bits) = arg else {
                return Err(Fault::ArgumentType(index));
            };
            unboxed[index] = match self.signature()[index] {
                Rep::Int32 if bits.is_well_formed() => bits.as_i32().map(Scalar::Int32),
                Rep::Double => bits.as_double().map(Scalar::double),
                Rep::Boolean => bits.as_bool().map(Scalar::Boolean),
                _ => None,
            }
            .ok_or(Fault::ArgumentType(index))?;
        }
        self.capture_b3_scalars(&unboxed[..args.len()], budget)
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
                .argument(raw.checked_sub(FIRST)? as usize)
                .map(Scalar::boxed),
            Vr::Constant(_) => None,
        }
    }
}
