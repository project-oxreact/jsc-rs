// SPDX-License-Identifier: BSD-3-Clause
//! Runtime BigInt conversions, comparisons and operators.
//!
//! The arbitrary-precision arithmetic lives in [`crate::bigint`]. This module
//! maps it onto script values, including the exact mixed comparisons required
//! by `ToNumeric` without converting a BigInt to a `Number`.

use super::{Error, HOST_STRING_LIMIT, RuntimeValue as R};
use crate::bigint::{BigInt, BigIntError};
use std::cmp::Ordering;
use std::sync::Arc;

/// Conversion from `BigInt` to `Number` is explicit and never implicit.
pub(crate) const TO_NUMBER_MESSAGE: &str = "Conversion from 'BigInt' to 'number' is not allowed.";

/// Explicit `Number(bigint)` conversion. Parsing the canonical decimal form
/// gives the correctly rounded `f64`; overflow becomes an infinity.
pub(crate) fn to_f64(value: &BigInt) -> f64 {
    value.to_string().parse().unwrap_or(if value.is_negative() {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    })
}

pub(super) fn make(value: BigInt) -> R {
    R::BigInt(Arc::new(value))
}

pub(super) fn to_number_error() -> Error {
    Error::BigIntType(TO_NUMBER_MESSAGE)
}

fn mix_message(op: &str) -> &'static str {
    match op {
        "add" => "Invalid mix of BigInt and other type in addition.",
        "sub" => "Invalid mix of BigInt and other type in subtraction.",
        "mul" => TO_NUMBER_MESSAGE,
        "div" => "Invalid mix of BigInt and other type in division.",
        "mod" => "Invalid mix of BigInt and other type in remainder.",
        "pow" => "Invalid mix of BigInt and other type in exponentiation.",
        "bitand" => "Invalid mix of BigInt and other type in bitwise 'and' operation.",
        "bitor" => "Invalid mix of BigInt and other type in bitwise 'or' operation.",
        "bitxor" => "Invalid mix of BigInt and other type in bitwise 'xor' operation.",
        "lshift" => "Invalid mix of BigInt and other type in left shift operation.",
        "rshift" => "Invalid mix of BigInt and other type in signed right shift operation.",
        "urshift" => "BigInt does not support >>> operator",
        _ => "Invalid mix of BigInt and other type.",
    }
}

pub(super) fn mix_error(op: &str) -> Error {
    Error::BigIntType(mix_message(op))
}

fn operation_error(error: BigIntError) -> Error {
    match error {
        BigIntError::DivisionByZero => Error::BigIntRange("0 is an invalid divisor value."),
        BigIntError::NegativeExponent => Error::BigIntRange("Negative exponent is not allowed"),
        BigIntError::TooLarge => {
            Error::BigIntRange("Out of memory: BigInt generated from this operation is too big")
        }
        BigIntError::InvalidRadix(_) | BigIntError::Syntax => Error::BigIntType("Invalid BigInt"),
    }
}

fn string_to_bigint(value: &R) -> Option<BigInt> {
    let units = value.try_string_units(HOST_STRING_LIMIT).ok()?;
    let text = String::from_utf16(&units).ok()?;
    BigInt::parse(&text).ok()
}

/// `StringToBigInt` only for a BigInt/String comparison: an unparseable
/// string yields `undefined`, which the caller treats as an unordered pair.
fn bigint_ordering(op: &str, ordering: Option<Ordering>) -> bool {
    let Some(ordering) = ordering else {
        return matches!(op, "neq" | "nstricteq");
    };
    match op {
        "eq" | "stricteq" => ordering == Ordering::Equal,
        "neq" | "nstricteq" => ordering != Ordering::Equal,
        "less" | "ngreatereq" => ordering == Ordering::Less,
        "lesseq" | "ngreater" => ordering != Ordering::Greater,
        "greater" | "nlesseq" => ordering == Ordering::Greater,
        "greatereq" | "nless" => ordering != Ordering::Less,
        _ => false,
    }
}

pub(super) fn compare_bigint_bigint(left: &BigInt, op: &str, right: &BigInt) -> bool {
    bigint_ordering(op, Some(left.cmp(right)))
}

/// Compares `left <op> right` where `left` is a BigInt. The right side may be
/// any primitive; objects are converted with their intrinsic string form.
pub(super) fn compare_bigint_other(left: &BigInt, op: &str, right: &R) -> Result<bool, Error> {
    let ordering = match right {
        R::BigInt(right) => Some(left.cmp(right)),
        R::String(_) | R::Rope(_) => string_to_bigint(right).map(|right| left.cmp(&right)),
        // Loose equality with null or undefined never coerces the BigInt.
        R::Scalar(word) if word.is_undefined_or_null() && matches!(op, "eq" | "neq") => None,
        R::Scalar(word) if word.is_undefined() => None,
        R::Scalar(word) => compare_magnitude(left, super::number(*word)),
        R::Object(_) => {
            let converted = right
                .intrinsic_string()?
                .unwrap_or_else(|| right.to_js_string());
            return compare_bigint_other(left, op, &converted);
        }
        R::RegExp { .. } => None,
    };
    Ok(bigint_ordering(op, ordering))
}

fn reverse_ordering_op(op: &str) -> &str {
    match op {
        "less" => "greater",
        "lesseq" => "greatereq",
        "greater" => "less",
        "greatereq" => "lesseq",
        "nless" => "ngreatereq",
        "nlesseq" => "ngreater",
        "ngreater" => "nlesseq",
        "ngreatereq" => "nless",
        other => other,
    }
}

pub(super) fn compare_other_bigint(left: &R, op: &str, right: &BigInt) -> Result<bool, Error> {
    compare_bigint_other(right, reverse_ordering_op(op), left)
}

/// Exact ordering between a BigInt and a finite, infinite or NaN `f64`.
/// The float is decomposed into its exact integer mantissa and binary
/// exponent, so no BigInt value is rounded through `f64`.
fn compare_magnitude(left: &BigInt, right: f64) -> Option<Ordering> {
    if right.is_nan() {
        return None;
    }
    if right == f64::INFINITY {
        return Some(Ordering::Less);
    }
    if right == f64::NEG_INFINITY {
        return Some(Ordering::Greater);
    }

    let bits = right.to_bits();
    let negative = bits >> 63 != 0;
    let exponent = ((bits >> 52) & 0x7FF) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), exponent - 1075)
    };

    let left_sign = left.sign();
    if mantissa == 0 {
        return Some(left_sign.cmp(&0));
    }
    let right_sign = if negative { -1 } else { 1 };
    if left_sign != right_sign {
        return Some(left_sign.cmp(&right_sign));
    }

    let magnitude = left.abs();
    let rhs = BigInt::from_u64(mantissa);
    let ordering = if exponent >= 0 {
        let rhs = rhs.shl(exponent as u64).ok()?;
        magnitude.cmp(&rhs)
    } else {
        match magnitude.shl((-exponent) as u64) {
            Ok(lhs) => lhs.cmp(&rhs),
            // A value too large to shift is certainly larger than a mantissa.
            Err(_) => Ordering::Greater,
        }
    };
    Some(if negative {
        ordering.reverse()
    } else {
        ordering
    })
}

pub(super) fn binary(op: &str, left: &BigInt, right: &BigInt) -> Result<R, Error> {
    let value = match op {
        "add" => left.add(right),
        "sub" => left.sub(right),
        "mul" => left.mul(right),
        "div" => left.div(right),
        "mod" => left.rem(right),
        "pow" => left.pow_bigint(right),
        "bitand" => left.bitand(right),
        "bitor" => left.bitor(right),
        "bitxor" => left.bitxor(right),
        "lshift" => shift(left, right, true),
        "rshift" => shift(left, right, false),
        "urshift" => return Err(mix_error(op)),
        _ => return Err(Error::BigIntType("Unsupported BigInt operator")),
    }
    .map_err(operation_error)?;
    Ok(make(value))
}

fn shift(left: &BigInt, right: &BigInt, leftward: bool) -> Result<BigInt, BigIntError> {
    let direction = leftward != right.is_negative();
    let amount = right.abs().to_u64();
    match amount {
        Some(bits) if direction => left.shl(bits),
        Some(bits) => left.shr(bits),
        // A shift count beyond u64 is either too large to materialize or
        // larger than every bit, which right shift saturates.
        None if direction => Err(BigIntError::TooLarge),
        None => left.shr(u64::MAX),
    }
}

pub(super) fn negate(value: &BigInt) -> R {
    make(value.neg())
}

pub(super) fn bitnot(value: &BigInt) -> Result<R, Error> {
    value.bitnot().map(make).map_err(operation_error)
}

pub(super) fn increment(value: &BigInt, add: bool) -> Result<R, Error> {
    let one = BigInt::from_u64(1);
    let result = if add {
        value.add(&one)
    } else {
        value.sub(&one)
    };
    result.map(make).map_err(operation_error)
}
