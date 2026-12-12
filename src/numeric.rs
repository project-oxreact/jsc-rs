/*
 * Copyright (C) 2015-2016 Apple Inc. All rights reserved.
 * Copyright (C) 2015-2023 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Numeric conversions and arithmetic adapted from JavaScriptCore's
//! runtime/MathCommon.h and runtime/MathCommon.cpp (Apple, 2015–2016).
//! Inputs are already numbers. Object coercion belongs to the caller.

pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// JavaScriptCore operationMathPow. The repeated-squaring order matters
/// for rounding. Non-integral powers other than square roots use platform libm.
pub fn pow(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() || (base.abs() == 1.0 && exponent.is_infinite()) {
        return f64::NAN;
    }
    if exponent.abs() == 0.5 {
        let root = if base == 0.0 || base.is_infinite() {
            base.abs()
        } else {
            base.sqrt()
        };
        return if exponent.is_sign_negative() {
            root.recip()
        } else {
            root
        };
    }
    if (0.0..=1000.0).contains(&exponent) && is_integer(exponent) {
        let mut n = exponent as u32;
        let mut factor = base;
        let mut result = 1.0;
        while n != 0 {
            if n & 1 != 0 {
                result *= factor;
            }
            factor *= factor;
            n >>= 1;
        }
        return result;
    }
    base.powf(exponent)
}

pub fn is_integer(value: f64) -> bool {
    value.fract() == 0.0
}

pub fn is_safe_integer(value: f64) -> bool {
    value.abs() <= MAX_SAFE_INTEGER && is_integer(value)
}

pub fn is_negative_zero(value: f64) -> bool {
    value.to_bits() == (-0.0_f64).to_bits()
}

/// Truncate toward zero, then reduce modulo 2^64. A saturating float
/// cast loses the low bits of large but still relevant magnitudes.
pub fn to_uint64(value: f64) -> u64 {
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023;
    // Sub-unit values truncate to zero. Beyond 2^116 the spacing between
    // doubles is at least 2^64. This also handles infinities and NaNs.
    if !(0..116).contains(&exponent) {
        return 0;
    }
    let implicit = 1_u64 << 52;
    let significand = implicit | (bits & (implicit - 1));
    let low = if exponent < 52 {
        significand >> (52 - exponent)
    } else {
        significand << (exponent - 52)
    };
    if value.is_sign_negative() {
        low.wrapping_neg()
    } else {
        low
    }
}

pub fn to_int64(value: f64) -> i64 {
    to_uint64(value) as i64
}

pub fn to_uint32(value: f64) -> u32 {
    to_uint64(value) as u32
}

pub fn to_int32(value: f64) -> i32 {
    to_uint32(value) as i32
}

/// ECMAScript Math.round ties go toward positive infinity, even for
/// negative inputs. Adding 0.5 before rounding can change adjacent values.
pub fn round(value: f64) -> f64 {
    let upper = value.ceil();
    if upper - 0.5 > value {
        upper - 1.0
    } else {
        upper
    }
}

pub fn sign(value: f64) -> f64 {
    if value.is_nan() {
        f64::NAN
    } else if value == 0.0 {
        value
    } else {
        value.signum()
    }
}

pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        a + b
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        a + b
    } else if a > b || (a == b && a.is_sign_positive()) {
        a
    } else {
        b
    }
}

/// Return a multiplication factor only when both operands of the
/// reciprocal calculation are positive, normal powers of two.
pub fn safe_reciprocal_for_div_by_const(value: f64) -> Option<f64> {
    (value.is_normal()
        && value.is_sign_positive()
        && value.to_bits().trailing_zeros() >= 52
        && value < f64::from_bits(2046 << 52))
    .then(|| value.recip())
}

pub fn power_of_two_divisor_for_double_mod(value: f64) -> Option<f64> {
    let divisor = value.abs();
    (divisor >= 1.0 && divisor.is_finite() && divisor.to_bits().trailing_zeros() >= 52)
        .then_some(divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exceptional_values() {
        for x in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::from_bits(1),
        ] {
            assert_eq!(to_uint64(x), 0);
            assert!(!is_integer(x));
            assert!(!is_safe_integer(x));
            assert_eq!(safe_reciprocal_for_div_by_const(x), None);
            assert_eq!(power_of_two_divisor_for_double_mod(x), None);
        }
        assert!(is_safe_integer(-MAX_SAFE_INTEGER));
        assert!(!is_safe_integer(MAX_SAFE_INTEGER + 1.0));
    }

    #[test]
    fn wrap_and_truncate() {
        assert_eq!(to_int32(-4_294_967_297.875), -1);
        assert_eq!(to_uint32(-0.875), 0);
        assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
        assert_eq!(to_int64(-2_f64.powi(63)), i64::MIN);
        for exponent in 0..=1023 {
            let x = 2_f64.powi(exponent).next_up();
            let expected = (1_u64.checked_shl(exponent as u32).unwrap_or(0))
                .wrapping_add(1_u64.checked_shl((exponent - 52) as u32).unwrap_or(0));
            assert_eq!(to_uint64(x), expected);
            assert_eq!(to_uint64(-x), expected.wrapping_neg());
        }
    }

    #[test]
    fn signed_zero_and_nan() {
        for (a, b) in [(0.0, -0.0), (-0.0, 0.0)] {
            assert!(is_negative_zero(min(a, b)));
            assert_eq!(max(a, b).to_bits(), 0);
            assert!(min(a, f64::NAN).is_nan());
            assert!(max(f64::NAN, b).is_nan());
        }
        assert!(is_negative_zero(sign(-0.0)));
        assert!(is_negative_zero(round(-0.5)));
        assert_eq!(round(0.5_f64.next_down()), 0.0);
        assert_eq!(round((-0.5_f64).next_down()), -1.0);
        assert_eq!(round(-1.5), -1.0);
    }

    #[test]
    fn exact_scaling() {
        assert_eq!(safe_reciprocal_for_div_by_const(0.5), Some(2.0));
        assert_eq!(safe_reciprocal_for_div_by_const(2_f64.powi(1023)), None);
        assert_eq!(safe_reciprocal_for_div_by_const(-4.0), None);
        assert_eq!(power_of_two_divisor_for_double_mod(-4.0), Some(4.0));
        assert_eq!(power_of_two_divisor_for_double_mod(0.5), None);
        assert_eq!(power_of_two_divisor_for_double_mod(2.0_f64.next_up()), None);
    }
}
