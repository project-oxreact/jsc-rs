// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust glue is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/API/JSValueRef.cpp and runtime/{JSBigInt.cpp,JSBigIntInlines.h}.
// Full original notices and terms are in src/embedding/NOTICE.

use super::{Failure, Object, OpaqueJSContext, Value};
use crate::bigint::{BigInt, BigIntError};
use crate::{interpreter, numeric};

const MAX_INPUT_UNITS: usize = 8 << 20;

pub(super) fn parse(units: &[u16]) -> Result<BigInt, Failure> {
    if units.len() > MAX_INPUT_UNITS {
        return Err(Failure::Execution);
    }
    let text = String::from_utf16(units).map_err(|_| Failure::Syntax)?;
    BigInt::parse(&text).map_err(|err| match err {
        BigIntError::Syntax => Failure::Syntax,
        _ => Failure::Execution,
    })
}

pub(super) fn from_double(n: f64) -> Result<BigInt, Failure> {
    if !n.is_finite() || n.trunc() != n {
        return Err(Failure::Execution);
    }
    const HIDDEN: u64 = 1 << 52;
    if n.abs() < HIDDEN as f64 {
        return Ok(BigInt::from_i64(n as i64));
    }
    // Preserve the exact binary integer, including the low bits that a
    // shortest-decimal round trip would discard.
    let bits = n.abs().to_bits();
    let significand = HIDDEN | (bits & (HIDDEN - 1));
    let shift = (bits >> 52) - 1023 - 52;
    let magnitude = BigInt::from_u64(significand)
        .shl(shift)
        .map_err(|_| Failure::Execution)?;
    Ok(if n.is_sign_negative() {
        magnitude.neg()
    } else {
        magnitude
    })
}

// Loose equality compares the actual integer and treats invalid integer
// strings as unequal. The caller handles null, symbols and object coercion.
pub(super) fn equal(n: &BigInt, other: &Value) -> Result<bool, Failure> {
    match other {
        Value::Boolean(b) => Ok(*n == BigInt::from_u32(u32::from(*b))),
        Value::Number(f) => Ok(from_double(*f).is_ok_and(|v| *n == v)),
        Value::String(s) => match parse(s) {
            Ok(v) => Ok(*n == v),
            Err(Failure::Syntax) => Ok(false),
            Err(e) => Err(e),
        },
        _ => Err(Failure::Unsupported),
    }
}

impl Value {
    pub(super) fn as_bigint(&self) -> Option<&BigInt> {
        match self {
            Self::BigInt(n) => Some(n),
            Self::Object(object) => match object.as_ref() {
                Object::Boxed(Self::BigInt(n)) => Some(n),
                _ => None,
            },
            _ => None,
        }
    }
}

impl OpaqueJSContext {
    // JSValueRef.cpp uses ToNumeric here. Keep implicit ToNumber (e.g.
    // array length writes) separate so it still throws for BigInts.
    pub(super) fn to_number(&self, id: usize) -> Result<f64, Failure> {
        let input = self.numeric_input(id)?;
        let Some(n) = input.as_bigint() else {
            return input.number();
        };
        // Avoid formatting a potentially full-size integer on certain overflow.
        if n.bit_length() > 1024 {
            return Ok(if n.is_negative() {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            });
        }
        Ok(interpreter::bigint::to_f64(n))
    }

    pub(super) fn to_uint64(&self, id: usize) -> Result<u64, Failure> {
        let input = self.numeric_input(id)?;
        let Some(n) = input.as_bigint() else {
            return input.number().map(numeric::to_uint64);
        };
        low_bits(n)
    }
}

// A two's-complement mask works for either sign and every limb count.
pub(super) fn low_bits(n: &BigInt) -> Result<u64, Failure> {
    n.bitand(&BigInt::from_u64(u64::MAX))
        .ok()
        .and_then(|low| low.to_u64())
        .ok_or(Failure::Execution)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{Completion, JSType, RuntimeValue, evaluate};
    use std::sync::Arc;

    #[test]
    fn integral_doubles_keep_every_significand_bit() {
        for n in [
            0.5,
            -1.25,
            f64::from_bits(1),
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            assert_eq!(from_double(n), Err(Failure::Execution));
        }
        assert_eq!(from_double(-0.0), Ok(BigInt::zero()));
        let next = f64::from_bits((u64::MAX as f64).to_bits() + 1);
        assert_eq!(
            from_double(next).unwrap().to_string(),
            "18446744073709555712"
        );
        for n in [
            1.0,
            -1.0,
            4503599627370495.0,
            4503599627370496.0,
            next,
            -next,
            f64::MAX,
            f64::MIN,
        ] {
            let big = from_double(n).unwrap();
            assert_eq!(big.to_string(), format!("{n:.0}"));
            assert_eq!(interpreter::bigint::to_f64(&big), n);
        }
    }

    #[test]
    fn low_bits_and_mixed_equality_do_not_round_through_number() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        for (text, low, rounded) in [
            ("9007199254740993", 9007199254740993, 9007199254740992.0),
            ("9007199254740995", 9007199254740995, 9007199254740996.0),
            ("-9223372036854775809", i64::MAX as u64, i64::MIN as f64),
            ("18446744073709551615", u64::MAX, u64::MAX as f64),
            ("-18446744073709551617", u64::MAX, -(u64::MAX as f64)),
            (
                "340282366920938463463374607431768211457",
                1,
                2.0_f64.powi(128),
            ),
        ] {
            let big = Value::BigInt(Arc::new(BigInt::parse(text).unwrap()));
            let token = ctx.allocate(big.clone()).unwrap();
            assert_eq!(ctx.to_uint64(token), Ok(low));
            assert_eq!(ctx.to_number(token), Ok(rounded));
            assert_eq!(big.equal(&Value::Number(rounded)), Ok(false));
            let string = Value::String(text.encode_utf16().collect());
            assert_eq!(string.equal(&big), Ok(true));
            assert!(!string.strict_equal(&big));
            assert_eq!(big.number(), Err(Failure::Unsupported));
        }
        assert_eq!(ctx.to_uint64(usize::MAX), Err(Failure::Unsupported));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn utf16_integer_parsing_is_bounded_and_consumes_every_unit() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        assert_eq!(parse(&units("\u{feff}0Xff\u{2029}")), Ok(BigInt::from(255)));
        assert_eq!(parse(&units(" \t")), Ok(BigInt::zero()));
        for text in ["-0x1", "+", "1.0", "1e0", "1\0", "1n"] {
            assert_eq!(parse(&units(text)), Err(Failure::Syntax));
        }
        assert_eq!(parse(&[49, 0xd800]), Err(Failure::Syntax));
        assert_eq!(
            parse(&vec![0; MAX_INPUT_UNITS + 1]),
            Err(Failure::Execution)
        );
    }

    #[test]
    fn thrown_bigint_storage_survives_a_thread_and_retires_with_its_group() {
        let id = OpaqueJSContext::create().unwrap();
        let sibling =
            OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
        let (token, weak) = std::thread::spawn(move || {
            let ctx = OpaqueJSContext::lookup(id).unwrap();
            let script: Vec<_> = "throw -((1n << 200n) + 3n)".encode_utf16().collect();
            let Completion::Thrown(RuntimeValue::BigInt(big)) = evaluate(&script, 100).unwrap()
            else {
                panic!("expected a thrown BigInt");
            };
            let weak = Arc::downgrade(&big);
            let token = ctx.store_result(RuntimeValue::BigInt(big)).unwrap();
            assert_eq!(ctx.protect(token, true), Some(1));
            OpaqueJSContext::release(id);
            (token, weak)
        })
        .join()
        .unwrap();
        let ctx = OpaqueJSContext::lookup(sibling).unwrap();
        assert!(weak.upgrade().is_some());
        assert_eq!(ctx.decode(token).unwrap().ty(), JSType::BigInt);
        assert_eq!(ctx.to_uint64(token), Ok(u64::MAX - 2));
        assert_eq!(ctx.protect(token, false), Some(0));
        assert_eq!(ctx.protect(token, false), None);
        assert_eq!(ctx.protect(token, true), Some(1));
        drop(ctx);
        OpaqueJSContext::release(sibling);
        assert!(weak.upgrade().is_none());
    }
}
