// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSValueRef.{h,cpp}.
// See src/embedding/NOTICE for the original terms and notices.

use super::coerce::SYMBOL_TO_NUMBER;
use super::{Failure, OpaqueJSContext, Value};
use crate::bigint::BigInt;
use crate::embedding::{JSRelationCondition as Relation, bigint};
use crate::interpreter::bigint::compare_magnitude;
use std::cmp::Ordering;

fn relation(order: Option<Ordering>) -> Relation {
    match order {
        None => Relation::Undefined,
        Some(Ordering::Equal) => Relation::Equal,
        Some(Ordering::Greater) => Relation::GreaterThan,
        Some(Ordering::Less) => Relation::LessThan,
    }
}

// Built-in Date, RegExp and typed storage conversions have already run.
// Only a primitive can be ordered.
fn primitive(value: &Value) -> Result<&Value, Failure> {
    match value {
        Value::Object(_) | Value::Exception(_) => Err(Failure::Unsupported),
        other => Ok(other),
    }
}

enum Numeric<'a> {
    Integer(&'a BigInt),
    Number(f64),
}

impl<'a> Numeric<'a> {
    fn convert(value: &'a Value) -> Result<Self, Failure> {
        match value {
            Value::BigInt(n) => Ok(Self::Integer(n)),
            other => Ok(Self::Number(other.number()?)),
        }
    }

    fn compare(self, other: Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Integer(a), Self::Integer(b)) => Some(a.cmp(b)),
            (Self::Integer(a), Self::Number(b)) => compare_magnitude(a, b),
            (Self::Number(a), Self::Integer(b)) => compare_magnitude(b, a).map(Ordering::reverse),
            (Self::Number(a), Self::Number(b)) => a.partial_cmp(&b),
        }
    }
}

fn integer_string(n: &BigInt, units: &[u16]) -> Result<Option<Ordering>, Failure> {
    match bigint::parse(units) {
        Ok(parsed) => Ok(Some(n.cmp(&parsed))),
        Err(Failure::Syntax) => Ok(None),
        Err(error) => Err(error),
    }
}

fn order(left: &Value, right: &Value) -> Result<Option<Ordering>, Failure> {
    match (left, right) {
        (Value::String(a), Value::String(b)) => Ok(Some(a.cmp(b))),
        (Value::BigInt(n), Value::String(s)) => integer_string(n, s),
        (Value::String(s), Value::BigInt(n)) => Ok(integer_string(n, s)?.map(Ordering::reverse)),
        _ => Ok(Numeric::convert(left)?.compare(Numeric::convert(right)?)),
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn compare(&self, a: usize, b: usize) -> Result<Relation, Failure> {
        if self.equal(a, b)? {
            return Ok(Relation::Equal);
        }
        // JSValueCompare performs both less-than operations, including a
        // second observable conversion in reverse order.
        let less = |a, b| {
            let left = self.numeric_input(a)?;
            let right = self.numeric_input(b)?;
            let (left, right) = (primitive(&left)?, primitive(&right)?);
            if matches!(left, Value::Symbol(_)) || matches!(right, Value::Symbol(_)) {
                return Err(self.type_error(SYMBOL_TO_NUMBER));
            }
            Ok::<_, Failure>(order(left, right)? == Some(Ordering::Less))
        };
        let ab = less(a, b)?;
        let ba = less(b, a)?;
        Ok(if ab {
            Relation::LessThan
        } else if ba {
            Relation::GreaterThan
        } else {
            Relation::Undefined
        })
    }

    fn compare_numeric(&self, id: usize, right: Numeric<'_>) -> Result<Relation, Failure> {
        let input = self.numeric_input(id)?;
        Ok(relation(
            Numeric::convert(primitive(&input)?)?.compare(right),
        ))
    }

    pub(in crate::embedding) fn compare_integer(
        &self,
        id: usize,
        right: BigInt,
    ) -> Result<Relation, Failure> {
        self.compare_numeric(id, Numeric::Integer(&right))
    }

    pub(in crate::embedding) fn compare_double(
        &self,
        id: usize,
        right: f64,
    ) -> Result<Relation, Failure> {
        self.compare_numeric(id, Numeric::Number(right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::ValueBits;
    use std::sync::Arc;

    #[test]
    fn adjacent_bigints_stay_distinct_even_at_the_largest_double() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        for double in [f64::MIN, i64::MIN as f64, u64::MAX as f64, f64::MAX] {
            let exact = bigint::from_double(double).unwrap();
            let number = ctx
                .immediate(ValueBits::from_number_purified(double))
                .unwrap();
            for (delta, expected, reverse) in [
                (-1, Relation::LessThan, Relation::GreaterThan),
                (0, Relation::Equal, Relation::Equal),
                (1, Relation::GreaterThan, Relation::LessThan),
            ] {
                let n = exact.add(&BigInt::from_i32(delta)).unwrap();
                let big = ctx.allocate(Value::BigInt(Arc::new(n))).unwrap();
                assert_eq!(ctx.compare(big, number), Ok(expected));
                assert_eq!(ctx.compare(number, big), Ok(reverse));
                assert_eq!(ctx.compare_double(big, double), Ok(expected));
            }
        }
        OpaqueJSContext::release(id);
    }

    #[test]
    fn unordered_values_and_unsupported_conversions_are_distinct() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let zero = ctx.immediate(ValueBits::from_i32(0)).unwrap();
        let nan = ctx.immediate(ValueBits::nan()).unwrap();
        let big = ctx
            .allocate(Value::BigInt(Arc::new(BigInt::zero())))
            .unwrap();
        let invalid = ctx
            .allocate(Value::String(Arc::from([48, 0xd800])))
            .unwrap();
        assert_eq!(ctx.compare(nan, nan), Ok(Relation::Undefined));
        assert_eq!(ctx.compare(0, zero), Ok(Relation::Undefined));
        assert_eq!(ctx.compare_double(0, -0.0), Ok(Relation::Equal));
        assert_eq!(ctx.compare(big, invalid), Ok(Relation::Undefined));
        for unsupported in [
            ctx.make_object(None).unwrap(),
            ctx.make_object(Some(&[])).unwrap(),
            ctx.exception(Failure::Execution),
        ] {
            assert_eq!(ctx.compare(unsupported, unsupported), Ok(Relation::Equal));
            assert_eq!(ctx.compare(unsupported, zero), Err(Failure::Unsupported));
            assert_eq!(
                ctx.compare_double(unsupported, f64::NAN),
                Err(Failure::Unsupported)
            );
        }
        // A symbol has no number: the reference throws instead of ordering.
        let symbol = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
        assert_eq!(ctx.compare(symbol, symbol), Ok(Relation::Equal));
        assert!(matches!(ctx.compare(symbol, zero), Err(Failure::Thrown(_))));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn comparisons_borrow_group_values_without_changing_protections() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let units: Arc<[u16]> = "42".encode_utf16().collect();
        let weak = Arc::downgrade(&units);
        let string = ctx.allocate(Value::String(units)).unwrap();
        let boxed = ctx.to_object(string).unwrap();
        assert_eq!(ctx.protect(boxed, true), Some(1));
        // The wrapper lives in the script realm: its first conversion binds the
        // conversion methods it finds, and every later one reuses those handles.
        assert_eq!(ctx.compare(string, boxed), Ok(Relation::Equal));
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.compare(string, boxed), Ok(Relation::Equal));
        assert_eq!(
            ctx.compare_integer(boxed, BigInt::from_u64(43)),
            Ok(Relation::LessThan)
        );
        assert_eq!(ctx.compare_double(boxed, 41.5), Ok(Relation::GreaterThan));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        assert_eq!(ctx.protect(boxed, false), Some(0));
        drop(ctx);
        OpaqueJSContext::release(id);
        assert!(weak.upgrade().is_none());
    }
}
