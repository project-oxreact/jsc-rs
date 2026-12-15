// SPDX-License-Identifier: BSD-3-Clause
//! Runtime BigInt conversions, comparisons and operators.
//!
//! The arbitrary-precision arithmetic lives in [`crate::bigint`]. This module
//! maps it onto script values, including the exact mixed comparisons required
//! by `ToNumeric` without converting a BigInt to a `Number`.

use super::{Error, HOST_STRING_LIMIT, RuntimeValue as R};
use crate::bigint::{BigInt, BigIntError, MAX_BIT_LENGTH};
use std::cmp::Ordering;
use std::sync::Arc;

/// Conversion from `BigInt` to `Number` is explicit and never implicit.
pub(crate) const TO_NUMBER_MESSAGE: &str = "Conversion from 'BigInt' to 'number' is not allowed.";

/// Explicit `Number(bigint)` conversion using O(1) IEEE-754 ties-to-even
/// rounding directly from the BigInt's limbs.
pub(crate) fn to_f64(value: &BigInt) -> f64 {
    value.to_f64()
}

pub(crate) fn make(value: BigInt) -> R {
    R::BigInt(Arc::new(value))
}

pub(super) fn to_number_error() -> Error {
    Error::BigIntType(TO_NUMBER_MESSAGE)
}

fn mix_message(op: &str) -> &'static str {
    match op {
        "add" => "Invalid mix of BigInt and other type in addition.",
        "sub" => "Invalid mix of BigInt and other type in subtraction.",
        "mul" => "Invalid mix of BigInt and other type in multiplication.",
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
    BigInt::parse_utf16(&units).ok()
}

/// `StringToBigInt` only for a BigInt/String comparison: an unparseable
/// string yields `undefined`, which the caller treats as an unordered pair.
fn bigint_ordering(op: &str, ordering: Option<Ordering>) -> bool {
    let Some(ordering) = ordering else {
        // An unorderable pair is not less, equal or greater, so every negated
        // branch is taken.
        return matches!(
            op,
            "neq" | "nstricteq" | "nless" | "nlesseq" | "ngreater" | "ngreatereq"
        );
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
        R::Symbol(_) => return Err(super::object::symbol_number_error()),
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
        // `!(a < b)` is `!(b > a)`, and so on.
        "nless" => "ngreater",
        "nlesseq" => "ngreatereq",
        "ngreater" => "nless",
        "ngreatereq" => "nlesseq",
        other => other,
    }
}

pub(super) fn compare_other_bigint(left: &R, op: &str, right: &BigInt) -> Result<bool, Error> {
    compare_bigint_other(right, reverse_ordering_op(op), left)
}

/// Exact ordering between a BigInt and a finite, infinite or NaN `f64`.
/// The float is decomposed into its exact integer mantissa and binary
/// exponent, so no BigInt value is rounded through `f64`.
pub(crate) fn compare_magnitude(left: &BigInt, right: f64) -> Option<Ordering> {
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
    if left.is_zero() {
        return Ok(BigInt::zero());
    }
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

const TO_BIGINT_MESSAGE: &str = "Invalid argument type in ToBigInt operation";
const FAILED_MESSAGE: &str = "Failed to parse String to BigInt";
const TOO_BIG_MESSAGE: &str = "Out of memory: BigInt generated from this operation is too big";
const NOT_INTEGER_MESSAGE: &str = "Not an integer";
const BITS_NEGATIVE_MESSAGE: &str = "number of bits cannot be negative";
const BITS_TOO_LARGE_MESSAGE: &str = "number of bits larger than (2 ** 53) - 1";

fn is_js_whitespace_unit(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0D
            | 0x20
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

/// Recognizes decimal or prefixed all-zero strings without flattening them.
/// This keeps a huge zero input from allocating a flat buffer just to learn
/// that its value is zero.
fn string_is_zero(value: &R) -> bool {
    let Some(length) = value.string_len() else {
        return false;
    };
    let unit = |index| value.code_unit_at(index);
    let mut start = 0;
    let mut end = length;
    while start < end && unit(start).is_some_and(is_js_whitespace_unit) {
        start += 1;
    }
    while end > start && unit(end - 1).is_some_and(is_js_whitespace_unit) {
        end -= 1;
    }
    if start == end {
        return true;
    }
    let mut cursor = start;
    let signed = matches!(unit(cursor), Some(0x2B | 0x2D));
    if signed {
        cursor += 1;
    }
    // StringToBigInt rejects a sign before a radix prefix.
    let prefixed = !signed
        && cursor + 1 < end
        && unit(cursor) == Some(0x30)
        && matches!(
            unit(cursor + 1),
            Some(0x78 | 0x58 | 0x6F | 0x4F | 0x62 | 0x42)
        );
    if prefixed {
        cursor += 2;
    }
    if cursor == end {
        return false;
    }
    (cursor..end).all(|index| unit(index) == Some(0x30))
}

fn string_to_bigint_result(value: &R) -> Result<BigInt, Error> {
    if string_is_zero(value) {
        return Ok(BigInt::zero());
    }
    let units = match value.try_string_units(HOST_STRING_LIMIT) {
        Ok(units) => units,
        Err(Error::StringLimit) => return Err(Error::BigIntRange(TOO_BIG_MESSAGE)),
        Err(error) => return Err(error),
    };
    BigInt::parse_utf16(&units).map_err(|error| match error {
        BigIntError::TooLarge => Error::BigIntRange(TOO_BIG_MESSAGE),
        _ => Error::BigIntSyntax(FAILED_MESSAGE),
    })
}

/// Only the global BigInt function accepts integral numbers.
pub(crate) fn convert(value: &R) -> Result<BigInt, Error> {
    // A WebAssembly.Global converts as the value its valueOf returns.
    if let R::Object(object) = value
        && let Some(primitive) = object.ordinary_primitive()?
    {
        return convert(&primitive);
    }
    if let R::Scalar(word) = value
        && word.is_number()
    {
        return number_to_bigint(super::number(*word));
    }
    to_bigint(value)
}

/// The `ToBigInt` operation for non-numeric arguments and fixed-width casts.
pub(crate) fn to_bigint(value: &R) -> Result<BigInt, Error> {
    match value {
        R::BigInt(value) => Ok((**value).clone()),
        R::String(_) | R::Rope(_) => string_to_bigint_result(value),
        R::Scalar(word) if word.is_boolean() => {
            Ok(BigInt::from_u64(u64::from(word.as_bool() == Some(true))))
        }
        R::Scalar(_) | R::Symbol(_) => Err(Error::BigIntType(TO_BIGINT_MESSAGE)),
        R::Object(object) if object.wrapper_primitive()?.is_some() => {
            Err(Error::BigIntType(TO_BIGINT_MESSAGE))
        }
        R::Object(object) => {
            if let Some(primitive) = object.ordinary_primitive()? {
                return to_bigint(&primitive);
            }
            let text = value
                .intrinsic_string()?
                .unwrap_or_else(|| value.to_js_string());
            to_bigint(&text)
        }
        R::RegExp { .. } => Err(Error::BigIntType(TO_BIGINT_MESSAGE)),
    }
}

/// Converts an integral `f64` without routing the magnitude back through a
/// decimal string. Callers reject NaN, infinities and fractions first.
fn number_to_bigint(number: f64) -> Result<BigInt, Error> {
    if !number.is_finite() || number.fract() != 0.0 {
        return Err(Error::BigIntRange(NOT_INTEGER_MESSAGE));
    }
    if number == 0.0 {
        return Ok(BigInt::zero());
    }
    let bits = number.to_bits();
    let negative = bits >> 63 != 0;
    let exponent = ((bits >> 52) & 0x7FF) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), exponent - 1075)
    };
    let magnitude = BigInt::from_u64(mantissa);
    let magnitude = if exponent >= 0 {
        magnitude
            .shl(exponent as u64)
            .map_err(|_| Error::BigIntRange(TOO_BIG_MESSAGE))?
    } else {
        magnitude
            .shr((-exponent) as u64)
            .map_err(|_| Error::BigIntRange(TOO_BIG_MESSAGE))?
    };
    Ok(if negative { magnitude.neg() } else { magnitude })
}

/// A huge string is scanned without flattening up to this many units before
/// the engine reports its host string limit instead of guessing.
const MAX_HUGE_INDEX_SCAN: usize = 1 << 22;
const MAX_INDEX: u64 = 9_007_199_254_740_991;

/// Prove a huge string is a plain decimal integer with an optional sign and
/// surrounding whitespace. `None` means the text is not fully proven and the
/// caller keeps the host `StringLimit`. The scan is bounded and performs no
/// allocation.
fn huge_decimal_index(value: &R) -> Option<Result<u64, Error>> {
    let unit = |index: usize| match value {
        R::String(units) => units.get(index).copied(),
        R::Rope(rope) => rope.get(index),
        _ => None,
    };
    let len = match value {
        R::String(units) => units.len(),
        R::Rope(rope) => rope.len(),
        _ => return None,
    };
    if len > MAX_HUGE_INDEX_SCAN {
        return None;
    }
    let mut index = 0;
    while index < len && crate::strings::is_ecmascript_whitespace(unit(index)?) {
        index += 1;
    }
    if index == len {
        return Some(Ok(0));
    }
    let negative = match unit(index)? {
        c if c == u16::from(b'-') => {
            index += 1;
            true
        }
        c if c == u16::from(b'+') => {
            index += 1;
            false
        }
        _ => false,
    };
    let mut saw_digit = false;
    let mut overflow = false;
    let mut number = 0_u64;
    while index < len {
        let c = unit(index)?;
        if !(u16::from(b'0')..=u16::from(b'9')).contains(&c) {
            break;
        }
        saw_digit = true;
        let digit = u64::from(c - u16::from(b'0'));
        if !overflow {
            if number > (MAX_INDEX - digit) / 10 {
                overflow = true;
            } else {
                number = number * 10 + digit;
            }
        }
        index += 1;
    }
    if !saw_digit {
        return None;
    }
    while index < len && crate::strings::is_ecmascript_whitespace(unit(index)?) {
        index += 1;
    }
    if index != len {
        return None;
    }
    if overflow {
        return Some(Err(Error::BigIntRange(if negative {
            BITS_NEGATIVE_MESSAGE
        } else {
            BITS_TOO_LARGE_MESSAGE
        })));
    }
    if negative && number != 0 {
        return Some(Err(Error::BigIntRange(BITS_NEGATIVE_MESSAGE)));
    }
    Some(Ok(number))
}

/// `ToIndex` for the `asIntN`/`asUintN` bit count.
pub(crate) fn to_index(value: &R) -> Result<u64, Error> {
    let number = match value.try_to_number() {
        Ok(number) => number,
        Err(Error::StringLimit) => match huge_decimal_index(value) {
            Some(result) => return result,
            None => return Err(Error::StringLimit),
        },
        Err(error) => return Err(error),
    };
    if number.is_nan() {
        return Ok(0);
    }
    if number == f64::INFINITY {
        return Err(Error::BigIntRange(BITS_TOO_LARGE_MESSAGE));
    }
    if number == f64::NEG_INFINITY {
        return Err(Error::BigIntRange(BITS_NEGATIVE_MESSAGE));
    }
    let number = number.trunc();
    if number < 0.0 {
        return Err(Error::BigIntRange(BITS_NEGATIVE_MESSAGE));
    }
    if number > 9_007_199_254_740_991.0 {
        return Err(Error::BigIntRange(BITS_TOO_LARGE_MESSAGE));
    }
    Ok(number as u64)
}

/// `BigInt.asIntN`/`asUintN` over a two's-complement window.
pub(crate) fn as_int_n(bits: u64, value: &BigInt, signed: bool) -> Result<BigInt, Error> {
    if bits == 0 {
        return Ok(BigInt::zero());
    }
    if bits > MAX_BIT_LENGTH as u64 {
        if signed || !value.is_negative() {
            return Ok(value.clone());
        }
        return Err(Error::BigIntRange(TOO_BIG_MESSAGE));
    }
    if value.bit_length() < bits as usize && (signed || !value.is_negative()) {
        return Ok(value.clone());
    }
    let mask = BigInt::low_mask(bits as usize).map_err(|_| Error::BigIntRange(TOO_BIG_MESSAGE))?;
    let unsigned = value
        .bitand(&mask)
        .map_err(|_| Error::BigIntRange(TOO_BIG_MESSAGE))?;
    if signed && !unsigned.is_zero() && unsigned.bit_length() == bits as usize {
        unsigned
            .sub(&mask)
            .and_then(|value| value.sub(&BigInt::from_u64(1)))
            .map_err(|_| Error::BigIntRange(TOO_BIG_MESSAGE))
    } else {
        Ok(unsigned)
    }
}

/// `BigInt.prototype.toString(radix)`.
pub(crate) fn to_string_radix(value: &BigInt, radix: Option<&R>) -> Result<String, Error> {
    let radix = match radix {
        None => 10,
        Some(value) if value.as_scalar().is_some_and(super::Word::is_undefined) => 10,
        Some(value) => {
            let number = value.try_to_number()?;
            let number = if number.is_nan() { 0.0 } else { number.trunc() };
            if !(2.0..=36.0).contains(&number) {
                return Err(Error::BigIntRange(
                    "toString() radix argument must be between 2 and 36",
                ));
            }
            number as u32
        }
    };
    value
        .to_string_radix(radix)
        .map_err(|_| Error::BigIntRange("toString() radix argument must be between 2 and 36"))
}
