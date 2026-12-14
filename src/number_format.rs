// SPDX-License-Identifier: BSD-3-Clause
//! ECMAScript number formatting for binary64 values.
//!
//! This module implements the observable behavior of `Number.prototype`
//! `toString`, `toFixed`, `toExponential`, and `toPrecision`. Radix 10 uses the
//! full shortest/fixed/precision paths. `toString` also supports exact
//! conversion for every finite binary64 in radices 2 through 36: integrals of
//! any magnitude up to the largest finite value, and fractions. Fractions use
//! an exact terminating expansion in the power-of-two radices and the
//! reference shortfall/rounding loop elsewhere. The formatting rules come from
//! ECMA-262 (Number::toString and the three prototype methods), and the
//! results are checked against the WebKit shell built from the reference
//! revision below.
//!
//! The conversion is exact: a finite binary64 value is expanded into its
//! complete decimal representation with a small internal big integer, then
//! rounded once to the requested precision. This avoids any dependency on the
//! host `printf` implementation and keeps the tie-breaking rules explicit.
//!
//! Checked fast paths cover the common calls. Integers below 2^53 and short
//! binary fractions bypass the big integer, and fixed or significant rounding
//! uses checked `u128` scaling when the coefficient fits. Each path either
//! proves its result from the exact bits or returns early to the big-integer
//! formatter, so the dtoa thresholds, tie rule, negative zero, exponent
//! boundaries and subnormals stay identical.
//!
//! Rounding rules reproduced from the reference:
//! - `toFixed`, `toExponential`, and `toPrecision` round to nearest and break
//!   an exact tie away from zero (toward the larger magnitude), as specified by
//!   ECMA-262.
//! - Shortest `toString` digit selection first minimizes the number of
//!   significant digits, then picks the candidate closest to the exact value.
//!   When two shortest candidates are exactly equidistant, the even candidate
//!   is chosen. This is the behavior of WebKit's dtoa implementation, and it
//!   is exercised by values such as `1113178120592002.2`.
//! - Negative zero formats without a sign, `NaN` has no sign, and infinities
//!   are `Infinity` / `-Infinity`.
//!
//! Limits match the reference shell: `toFixed` accepts 0..=100 fractional
//! digits, `toExponential` accepts 0..=100 fractional digits (or no argument),
//! and `toPrecision` accepts 1..=100 significant digits (or no argument).
//!
//! Source correspondence in WebKit (observed behavior, independently
//! reimplemented in safe Rust without copying source text):
//! - `Source/JavaScriptCore/runtime/NumberPrototype.cpp`: argument coercion,
//!   range checks, special values, `toStringWithRadix`, and the three
//!   prototype methods.
//! - `Source/JavaScriptCore/runtime/Uint16WithFraction.h` (BSD-2-Clause,
//!   Apple Inc.): the exact fraction comparisons and the half-delta stopping
//!   and rounding decisions reproduced by [`format_general_fraction`]. Only
//!   the observed behavior is reimplemented here; no source text is copied.
//! - `Source/WTF/wtf/dtoa/double-conversion.cc`,
//!   `Source/WTF/wtf/dtoa/bignum-dtoa.cc`, and the associated headers:
//!   shortest/fixed/precision digit generation and the ECMAScript thresholds
//!   (`decimal_in_shortest_low = -6`, `decimal_in_shortest_high = 21`) and
//!   exponent formatting.
//! - `Source/WTF/wtf/dtoa.cpp` and `Source/WTF/wtf/dtoa.h`: the
//!   `numberToShortestString`, `numberToFixedWidthString`, and
//!   `numberToFixedPrecisionString` entry points.
//! - `Source/WTF/wtf/zmij/zmij.cc.h` and `Source/WTF/wtf/zmij/zmij.h`: the
//!   current shortest decimal writer used by `String::number(double)`.
//!
//! at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! Portions of the reference behavior are covered by the following notices.
//!
//! ```text
//! Copyright 2010 the V8 project authors. All rights reserved.
//! Copyright (C) 2011-2024 Apple Inc. All rights reserved.
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions are
//! met:
//!
//!     * Redistributions of source code must retain the above copyright
//!       notice, this list of conditions and the following disclaimer.
//!     * Redistributions in binary form must reproduce the above
//!       copyright notice, this list of conditions and the following
//!       disclaimer in the documentation and/or other materials provided
//!       with the distribution.
//!     * Neither the name of Google Inc. nor the names of its
//!       contributors may be used to endorse or promote products derived
//!       from this software without specific prior written permission.
//!
//! THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
//! "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
//! LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
//! A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
//! OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
//! SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
//! LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
//! DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
//! THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
//! OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//! ```
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2025 Victor Zverovich
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! `Source/JavaScriptCore/runtime/NumberPrototype.cpp` is licensed under
//! LGPL-2.1-or-later. It is cited above only as the behavioral reference for
//! argument handling and method dispatch; no source text from that file is
//! reproduced here. The original Rust implementation in this file is
//! distributed under the BSD 3-Clause license in the repository's LICENSE file.

use std::cmp::Ordering;
use std::fmt;

/// Largest number of fractional digits accepted by [`to_fixed`] and
/// [`to_exponential`].
pub const MAX_FRACTION_DIGITS: usize = 100;

/// Largest number of significant digits accepted by [`to_precision`].
pub const MAX_SIGNIFICANT_DIGITS: usize = 100;

/// Lowercase digit alphabet shared by the radix formatter and the big integer
/// conversion used for large exact integers.
const RADIX_DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// Error returned when a formatting limit is exceeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormatError {
    /// The requested number of digits or radix is outside the ECMAScript range.
    Range,
    /// The requested conversion is valid JavaScript but outside this port's
    /// exact support. The radix formatter no longer produces it; the variant
    /// remains for callers that map unsupported formatting requests.
    Unsupported,
}

impl fmt::Display for NumberFormatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Range => "number formatting argument is out of range",
            Self::Unsupported => "number formatting is not supported for this value",
        })
    }
}

impl std::error::Error for NumberFormatError {}

/// Formats `value` like `Number.prototype.toString()` with radix 10.
///
/// The result is the shortest decimal string that parses back to the same
/// binary64 value. Finite values use fixed notation for decimal exponents in
/// `-6..=20` and exponential notation otherwise. `NaN`, the infinities, and
/// both signed zeros are handled without a sign on zero or NaN.
pub fn to_string(value: f64) -> String {
    if value.is_nan() {
        return String::from("NaN");
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            String::from("-Infinity")
        } else {
            String::from("Infinity")
        };
    }
    if value == 0.0 {
        return String::from("0");
    }
    // Every integer below 2^53 is its own shortest form, printed in full.
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        return (value as i64).to_string();
    }

    let negative = value.is_sign_negative();
    let (digits, exponent) = shortest_decimal_parts(value.abs());
    let mut result = String::new();
    if negative {
        result.push('-');
    }
    result.push_str(&format_shortest(&digits, exponent));
    result
}

/// Returns the shortest significant digits and scientific exponent.
///
/// Common inputs take a checked fast path and everything else falls back to the
/// exact big-integer expansion. The fast paths never round: they either give
/// the uniquely shortest digits for an integer below 2^53, or expose an exact
/// decimal expansion that fits a `u128` for the existing selector to reduce.
fn shortest_decimal_parts(magnitude: f64) -> (String, i32) {
    if let Some(parts) = shortest_integer_parts(magnitude) {
        return parts;
    }
    if let Some(decimal) = compact_exact_decimal(magnitude) {
        if let Some(parts) = shortest_from_exact(&decimal, magnitude) {
            return parts;
        }
        return shortest_components(&decimal, magnitude);
    }
    shortest_components(&exact_decimal(magnitude), magnitude)
}

/// Returns the shortest digits when `decimal` already is a shortest
/// representation with at most seventeen significant digits.
///
/// The exact coefficient represents the value uniquely, so it is the chosen
/// candidate at its own digit count. A shorter representation exists exactly
/// when one of the two adjacent decimals with one fewer digit parses back to
/// the value; if neither does, no coarser decimal can either, since coarser
/// grids are subsets. Returning `None` lets the general selector handle that
/// case and the reference tie rule.
fn shortest_from_exact(decimal: &ExactDecimal, magnitude: f64) -> Option<(String, i32)> {
    let (digits, exponent) = normalize(decimal.digits.clone(), decimal.exponent);
    let length = digits.len();
    if length == 0 || length > 17 {
        return None;
    }
    let scientific_exponent = exponent + length as i32 - 1;
    if length == 1 {
        return Some((digits, scientific_exponent));
    }

    let prefix = &digits[..length - 1];
    let unit_exponent = exponent + 1;
    if parses_to(prefix, unit_exponent, magnitude) {
        return None;
    }
    let (ceiling, ceiling_exponent) = increment_with_carry(prefix, unit_exponent);
    if parses_to(&ceiling, ceiling_exponent, magnitude) {
        return None;
    }
    Some((digits, scientific_exponent))
}

/// Formats `value` like `Number.prototype.toString(radix)`.
///
/// Radix 10 always uses [`to_string`]. For radices 2 through 36 this port
/// supports every finite binary64 exactly: integrals of any magnitude,
/// including values at and above 2^128 up to the largest finite value, and
/// fractions in every radix. Non-finite values use [`to_string`], as
/// JavaScriptCore does, and signed zero formats as `0`. A radix outside
/// `2..=36` returns [`NumberFormatError::Range`].
pub fn to_string_radix(value: f64, radix: i32) -> Result<String, NumberFormatError> {
    if !(2..=36).contains(&radix) {
        return Err(NumberFormatError::Range);
    }
    if radix == 10 || !value.is_finite() {
        return Ok(to_string(value));
    }
    if value == 0.0 {
        return Ok(String::from("0"));
    }

    let magnitude = value.abs();
    if magnitude.fract() != 0.0 {
        // A power-of-two radix terminates exactly; the others use the
        // reference shortfall/rounding loop.
        let radix = radix as u32;
        let digits = if radix.is_power_of_two() {
            format_power_of_two_fraction(magnitude, radix)
        } else {
            format_general_fraction(magnitude, radix)
        };
        let mut result = String::new();
        if value < 0.0 {
            result.push('-');
        }
        result.push_str(&digits);
        return Ok(result);
    }

    // Small integers use the native u128 path. At and above 2^128 the cast
    // would saturate, so the exact significand and binary exponent are expanded
    // into a big integer instead. Both paths emit lowercase radix digits and
    // the sign is applied once, after conversion.
    let digits = if magnitude < 2f64.powi(128) {
        let mut integer = magnitude as u128;
        let radix = radix as u128;
        let mut digits = Vec::with_capacity(128);
        loop {
            digits.push(RADIX_DIGITS[(integer % radix) as usize]);
            integer /= radix;
            if integer == 0 {
                break;
            }
        }
        digits.reverse();
        digits
    } else {
        integer_to_biguint(magnitude).to_radix_string(radix as u32)
    };

    let mut result = String::new();
    if value < 0.0 {
        result.push('-');
    }
    result.push_str(std::str::from_utf8(&digits).expect("radix digits are ASCII"));
    Ok(result)
}

/// Expands a finite, non-negative, integral binary64 into its exact integer.
///
/// The value is `significand * 2^exponent`; callers only pass magnitudes at or
/// above 2^128, whose binary exponent is always non-negative, so a left shift
/// of the significand reproduces the integer exactly.
fn integer_to_biguint(value: f64) -> BigUint {
    debug_assert!(value.is_finite() && value >= 0.0 && value.fract() == 0.0);
    let bits = value.to_bits();
    let biased_exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let exponent = biased_exponent - 1075;
    debug_assert!(exponent >= 0);

    let mut integer = BigUint::from_u64(fraction | (1_u64 << 52));
    integer.shl(exponent as u32);
    integer
}

/// Formats a finite, positive binary64 with a fractional part in a
/// power-of-two radix, without a sign.
///
/// A binary64 value is `significand * 2^exponent`. For a power-of-two radix
/// `2^k` the fractional expansion is a finite run of `k`-bit groups taken
/// directly from the significand, so the digits are exact and need no
/// rounding. Digits after the point are trimmed of trailing zeros, matching the
/// reference formatter. The fraction uses at most 1074 bits (a subnormal), so
/// the work and output stay bounded.
fn format_power_of_two_fraction(value: f64, radix: u32) -> String {
    debug_assert!(value > 0.0 && value.is_finite() && value.fract() != 0.0);
    debug_assert!(radix.is_power_of_two() && (2..=32).contains(&radix));

    let bits_per_digit = radix.trailing_zeros();
    let digit_mask = (1_u64 << bits_per_digit) - 1;
    let (integer_part, fraction_part, shift) = split_fraction(value);

    let mut result = String::new();
    let mut integer = u128::from(integer_part);
    let radix = u128::from(radix);
    let mut integer_digits = Vec::with_capacity(64);
    loop {
        integer_digits.push(RADIX_DIGITS[(integer % radix) as usize]);
        integer /= radix;
        if integer == 0 {
            break;
        }
    }
    integer_digits.reverse();
    result.push_str(std::str::from_utf8(&integer_digits).expect("radix digits are ASCII"));

    if fraction_part != 0 {
        result.push('.');
        let digit_count = shift.div_ceil(bits_per_digit);
        let mut fraction_digits = Vec::with_capacity(digit_count as usize);
        for index in 0..digit_count {
            // Digit `index` covers fractional bits ending at `position`,
            // counted from the least significant bit of the 53-bit fraction.
            // The final group is padded with zero bits on the right.
            let position = shift as i32 - (index as i32 + 1) * bits_per_digit as i32;
            let digit = if position >= 64 {
                // The significand has at most 53 bits, so any group above it
                // is a leading zero.
                0
            } else if position >= 0 {
                (fraction_part >> position) & digit_mask
            } else {
                (fraction_part << -position) & digit_mask
            };
            fraction_digits.push(RADIX_DIGITS[digit as usize]);
        }
        while fraction_digits.last() == Some(&b'0') {
            fraction_digits.pop();
        }
        result.push_str(std::str::from_utf8(&fraction_digits).expect("radix digits are ASCII"));
    }

    result
}

/// Splits a finite positive binary64 with a fractional part into
/// `integer_part + fraction_part / 2^shift`.
///
/// The binary exponent is negative for such a value, so `shift` is at least
/// one and `fraction_part` is non-zero. The significand has at most 53 bits, so
/// the integer quotient is zero once `shift` reaches that width.
fn split_fraction(value: f64) -> (u64, u64, u32) {
    debug_assert!(value > 0.0 && value.is_finite() && value.fract() != 0.0);
    let bits = value.to_bits();
    let biased_exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction_bits = bits & ((1_u64 << 52) - 1);
    let (significand, exponent) = if biased_exponent == 0 {
        (fraction_bits, -1074_i32)
    } else {
        (fraction_bits | (1_u64 << 52), biased_exponent - 1075)
    };
    debug_assert!(exponent < 0);
    let shift = (-exponent) as u32;
    let integer_part = if shift >= 64 { 0 } else { significand >> shift };
    let fraction_part = if shift >= 64 {
        significand
    } else {
        significand & ((1_u64 << shift) - 1)
    };
    debug_assert!(fraction_part != 0);
    (integer_part, fraction_part, shift)
}

/// Number of 64-bit limbs used for the exact fraction accumulator.
///
/// A subnormal fraction needs `shift = 1074` bits and the rounding comparison
/// adds two more, so 18 limbs (1152 bits) leave a comfortable margin without
/// any heap allocation.
const FRACTION_LIMBS: usize = 18;

/// A fixed-width non-negative integer used by the repeated-digit loop.
#[derive(Clone, Copy)]
struct FractionBig {
    limbs: [u64; FRACTION_LIMBS],
}

impl FractionBig {
    const ZERO: Self = Self {
        limbs: [0; FRACTION_LIMBS],
    };

    fn from_u64(value: u64) -> Self {
        let mut big = Self::ZERO;
        big.limbs[0] = value;
        big
    }

    /// Returns `self * multiplier` and whether the product outgrew the limbs.
    fn multiply_small(&self, multiplier: u64) -> (Self, bool) {
        let mut product = Self::ZERO;
        let mut carry = 0_u128;
        for index in 0..FRACTION_LIMBS {
            let value = u128::from(self.limbs[index]) * u128::from(multiplier) + carry;
            product.limbs[index] = value as u64;
            carry = value >> 64;
        }
        (product, carry != 0)
    }

    /// Returns `self + addend` and whether the sum outgrew the limbs.
    fn add(&self, addend: &Self) -> (Self, bool) {
        let mut sum = Self::ZERO;
        let mut carry = 0_u128;
        for index in 0..FRACTION_LIMBS {
            let value = u128::from(self.limbs[index]) + u128::from(addend.limbs[index]) + carry;
            sum.limbs[index] = value as u64;
            carry = value >> 64;
        }
        (sum, carry != 0)
    }

    /// Returns `self * 4` and whether the result outgrew the limbs.
    fn shift_left_two(&self) -> (Self, bool) {
        let mut shifted = Self::ZERO;
        let mut carry = 0_u64;
        for index in 0..FRACTION_LIMBS {
            shifted.limbs[index] = (self.limbs[index] << 2) | carry;
            carry = self.limbs[index] >> 62;
        }
        (shifted, carry != 0)
    }

    fn compare(&self, other: &Self) -> Ordering {
        for index in (0..FRACTION_LIMBS).rev() {
            match self.limbs[index].cmp(&other.limbs[index]) {
                Ordering::Equal => {}
                ordering => return ordering,
            }
        }
        Ordering::Equal
    }

    /// Returns true when any bit at or above `exponent` is set.
    fn at_least_power_of_two(&self, exponent: u32) -> bool {
        let index = (exponent / 64) as usize;
        let bit = exponent % 64;
        self.limbs[index + 1..].iter().any(|limb| *limb != 0) || (self.limbs[index] >> bit) & 1 != 0
    }

    /// Returns true when `self > 2^exponent`.
    fn greater_than_power_of_two(&self, exponent: u32) -> bool {
        let index = (exponent / 64) as usize;
        let bit = exponent % 64;
        if self.limbs[index + 1..].iter().any(|limb| *limb != 0) {
            return true;
        }
        if bit != 63 && self.limbs[index] >> (bit + 1) != 0 {
            return true;
        }
        if (self.limbs[index] >> bit) & 1 == 0 {
            return false;
        }
        let low_mask = if bit == 0 { 0 } else { (1_u64 << bit) - 1 };
        if self.limbs[index] & low_mask != 0 {
            return true;
        }
        self.limbs[..index].iter().any(|limb| *limb != 0)
    }

    /// Compares `self` with `1 / 2`, where `self` is a numerator over `2^shift`.
    fn compare_half(&self, shift: u32) -> Ordering {
        let exponent = shift - 1;
        let index = (exponent / 64) as usize;
        let bit = exponent % 64;
        if (self.limbs[index] >> bit) & 1 == 0 {
            return Ordering::Less;
        }
        let low_mask = if bit == 0 { 0 } else { (1_u64 << bit) - 1 };
        let mut lower = self.limbs[index] & low_mask;
        for limb in &self.limbs[..index] {
            lower |= *limb;
        }
        if lower != 0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }

    /// Multiplies by `radix`, returns the bits shifted past `shift`, and keeps
    /// the remaining `shift` bits as the new remainder.
    fn multiply_and_extract_digit(&mut self, radix: u64, shift: u32) -> u64 {
        let (product, _) = self.multiply_small(radix);
        let nlimbs = (shift as usize).div_ceil(64);
        let bit = shift % 64;
        let digit = if bit == 0 {
            product.limbs[nlimbs]
        } else {
            (product.limbs[nlimbs - 1] >> bit) | (product.limbs[nlimbs] << (64 - bit))
        };
        let mut remainder = Self::ZERO;
        if bit == 0 {
            remainder.limbs[..nlimbs].copy_from_slice(&product.limbs[..nlimbs]);
        } else {
            remainder.limbs[..nlimbs - 1].copy_from_slice(&product.limbs[..nlimbs - 1]);
            remainder.limbs[nlimbs - 1] = product.limbs[nlimbs - 1] & ((1_u64 << bit) - 1);
        }
        *self = remainder;
        digit
    }
}

/// Formats a finite, positive binary64 with a fractional part in a radix that
/// is not a power of two, without a sign.
///
/// This follows the reference `toStringWithRadixInternal` loop: emit digits
/// until the truncated prefix is within half of the gap to an adjacent double,
/// then round up or trim trailing zeros. Exact integer arithmetic over a fixed
/// `2^shift` denominator replaces the reference's 32-bit limb fraction, so the
/// comparison decisions match while the working set stays bounded. `scale`
/// tracks `radix^d` and saturates once it exceeds the rounding threshold.
fn format_general_fraction(value: f64, radix: u32) -> String {
    debug_assert!(value > 0.0 && value.is_finite() && value.fract() != 0.0);
    debug_assert!(!radix.is_power_of_two() && (2..=36).contains(&radix));

    let (mut integer_part, fraction_part, shift) = split_fraction(value);
    let radix_u64 = u64::from(radix);

    // `delta_next` and `delta_last` are the distances to the adjacent doubles.
    // They differ only at a power of two, where the lower gap is half as wide.
    let delta_next = next_up_positive(value) - value;
    let delta_last = value - next_down_positive(value);
    let up_coefficient = rounding_coefficient(delta_next, shift);
    let down_coefficient = rounding_coefficient(delta_last, shift);

    let mut remainder = FractionBig::from_u64(fraction_part);
    let mut scale = FractionBig::from_u64(1);
    let mut saturated = false;
    let mut round_up = false;
    let mut previous_digit = (integer_part & 1) as u32;
    let mut odd_in_odd_radix = previous_digit != 0;
    let mut digits = Vec::with_capacity(shift as usize + 2);

    loop {
        let take_upper = match remainder.compare_half(shift) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => {
                if radix % 2 == 1 {
                    odd_in_odd_radix
                } else {
                    previous_digit & 1 != 0
                }
            }
        };

        if take_upper {
            // Round up when the next grid point is within half the delta.
            let stop = saturated || {
                let (four_remainder, remainder_overflow) = remainder.shift_left_two();
                let (half_delta, _) = scale.multiply_small(up_coefficient);
                let (sum, sum_overflow) = four_remainder.add(&half_delta);
                remainder_overflow || sum_overflow || sum.greater_than_power_of_two(shift + 2)
            };
            if stop {
                round_up = true;
                break;
            }
        } else {
            // Round down when the remainder is already within half the delta.
            let stop = saturated || {
                let (four_remainder, _) = remainder.shift_left_two();
                let (half_delta, _) = scale.multiply_small(down_coefficient);
                four_remainder.compare(&half_delta) == Ordering::Less
            };
            if stop {
                break;
            }
        }

        let digit = remainder.multiply_and_extract_digit(radix_u64, shift);
        debug_assert!(digit < radix_u64);
        digits.push(RADIX_DIGITS[digit as usize]);
        if digit & 1 != 0 {
            odd_in_odd_radix = !odd_in_odd_radix;
        }
        previous_digit = digit as u32;

        if !saturated {
            let (next_scale, _) = scale.multiply_small(radix_u64);
            scale = next_scale;
            saturated = scale.at_least_power_of_two(shift + 2);
        }

        // The loop provably stops within `shift + 2` digits once `scale`
        // saturates, so this bound only guards against a future mistake.
        debug_assert!(digits.len() <= shift as usize + 2);
    }

    if round_up {
        let maximum = RADIX_DIGITS[radix as usize - 1];
        while digits.last() == Some(&maximum) {
            digits.pop();
        }
        if let Some(last) = digits.last_mut() {
            if *last == b'9' {
                *last = b'a';
            } else {
                *last += 1;
            }
        } else {
            integer_part += 1;
        }
    } else {
        while digits.last() == Some(&b'0') {
            digits.pop();
        }
    }

    let mut result = String::new();
    let mut integer = u128::from(integer_part);
    let radix = u128::from(radix);
    let mut integer_digits = Vec::with_capacity(64);
    loop {
        integer_digits.push(RADIX_DIGITS[(integer % radix) as usize]);
        integer /= radix;
        if integer == 0 {
            break;
        }
    }
    integer_digits.reverse();
    result.push_str(std::str::from_utf8(&integer_digits).expect("radix digits are ASCII"));
    if !digits.is_empty() {
        result.push('.');
        result.push_str(std::str::from_utf8(&digits).expect("radix digits are ASCII"));
    }
    result
}

/// Returns the next representable double above a positive finite value.
fn next_up_positive(value: f64) -> f64 {
    debug_assert!(value > 0.0 && value.is_finite());
    f64::from_bits(value.to_bits() + 1)
}

/// Returns the next representable double below a positive finite value,
/// saturating at positive zero for the smallest subnormal.
fn next_down_positive(value: f64) -> f64 {
    debug_assert!(value > 0.0 && value.is_finite());
    let bits = value.to_bits();
    if bits == 0 {
        0.0
    } else {
        f64::from_bits(bits - 1)
    }
}

/// Returns `p` for a positive power of two `2^p`, including subnormal powers.
fn power_of_two_exponent(value: f64) -> i32 {
    let bits = value.to_bits();
    let biased_exponent = ((bits >> 52) & 0x7ff) as i32;
    if biased_exponent == 0 {
        let mantissa = bits & ((1_u64 << 52) - 1);
        -1074 + (63 - mantissa.leading_zeros() as i32)
    } else {
        biased_exponent - 1023
    }
}

/// Returns the small coefficient that turns the `radix^d` scale into the
/// doubled half-delta comparison used by [`format_general_fraction`].
///
/// With `delta = 2^p` and a fraction denominator `2^shift`, the comparison is
/// `4 * remainder + 2^(p + shift + 1) * radix^d > 2^(shift + 2)`. The exponent
/// is -1 or -2 for every finite binary64, so the coefficient is 2 or 1.
fn rounding_coefficient(delta: f64, shift: u32) -> u64 {
    let exponent = power_of_two_exponent(delta) + shift as i32 + 1;
    debug_assert!((0..=2).contains(&exponent));
    1_u64 << exponent as u32
}

/// Formats `value` like `Number.prototype.toFixed(fraction_digits)`.
///
/// At most [`MAX_FRACTION_DIGITS`] fractional digits are accepted. Values whose
/// magnitude is at least `1e21`, as well as `NaN` and infinities, fall back to
/// [`to_string`] as required by ECMA-262.
pub fn to_fixed(value: f64, fraction_digits: usize) -> Result<String, NumberFormatError> {
    if fraction_digits > MAX_FRACTION_DIGITS {
        return Err(NumberFormatError::Range);
    }
    if !value.is_finite() || value.abs() >= 1e21 {
        return Ok(to_string(value));
    }

    let negative = value < 0.0;
    let magnitude = value.abs();
    let rounded = fast_fixed_coefficient(magnitude, fraction_digits)
        .unwrap_or_else(|| round_scaled(&exact_decimal(magnitude), -(fraction_digits as i32)));
    Ok(place_fixed_digits(&rounded, fraction_digits, negative))
}

/// Returns the exact scaled coefficient `round(value * 10^fraction_digits)` as
/// a decimal digit string, when it fits checked `u128` arithmetic.
///
/// The result is identical to [`round_scaled`] on the exact expansion. Ties
/// round away from zero, and an oversized coefficient returns `None` so the
/// caller falls back to the big-integer path.
fn fast_fixed_coefficient(magnitude: f64, fraction_digits: usize) -> Option<String> {
    if magnitude == 0.0 {
        return Some(zeros(fraction_digits + 1));
    }
    if magnitude.fract() == 0.0 && magnitude < 1e21 {
        // An integral value needs no rounding: append the requested zeros.
        let integer = integral_u128(magnitude)?;
        let mut digits = integer.to_string();
        push_zeros(&mut digits, fraction_digits);
        return Some(digits);
    }
    Some(fixed_coefficient_u128(magnitude, fraction_digits)?.to_string())
}

/// Computes `round(magnitude * 10^fraction_digits)` exactly in `u128`.
fn fixed_coefficient_u128(magnitude: f64, fraction_digits: usize) -> Option<u128> {
    let (significand, exponent) = decompose_normalized(magnitude);
    if significand == 0 {
        return None;
    }
    let power5 = 5_u128.checked_pow(fraction_digits as u32)?;
    let mut coefficient = u128::from(significand).checked_mul(power5)?;

    let shift = exponent + fraction_digits as i32;
    if shift >= 0 {
        let factor = 1_u128.checked_shl(shift as u32)?;
        coefficient = coefficient.checked_mul(factor)?;
        Some(coefficient)
    } else {
        let shift = (-shift) as u32;
        if shift > 128 {
            return Some(0);
        }
        if shift == 128 {
            return Some(u128::from(coefficient >= (1_u128 << 127)));
        }
        let half = 1_u128 << (shift - 1);
        let rounded = coefficient.checked_add(half)?;
        Some(rounded >> shift)
    }
}

/// Places a decimal coefficient at `fraction_digits` fractional places.
fn place_fixed_digits(digits: &str, fraction_digits: usize, negative: bool) -> String {
    let mut result = String::new();
    if negative {
        result.push('-');
    }
    if digits.len() <= fraction_digits {
        result.push('0');
        if fraction_digits > 0 {
            result.push('.');
            push_zeros(&mut result, fraction_digits - digits.len());
            result.push_str(digits);
        }
    } else {
        let split = digits.len() - fraction_digits;
        result.push_str(&digits[..split]);
        if fraction_digits > 0 {
            result.push('.');
            result.push_str(&digits[split..]);
        }
    }
    result
}

/// Formats `value` like `Number.prototype.toExponential(fraction_digits)`.
///
/// `None` selects the shortest exponential form (the no-argument call). With
/// `Some(n)`, exactly `n` fractional digits are produced; at most
/// [`MAX_FRACTION_DIGITS`] are accepted. `NaN` and infinities fall back to
/// [`to_string`].
pub fn to_exponential(
    value: f64,
    fraction_digits: Option<usize>,
) -> Result<String, NumberFormatError> {
    if fraction_digits.is_some_and(|digits| digits > MAX_FRACTION_DIGITS) {
        return Err(NumberFormatError::Range);
    }
    if !value.is_finite() {
        return Ok(to_string(value));
    }
    if value == 0.0 {
        let digits = match fraction_digits {
            None => String::from("0"),
            Some(fraction_digits) => zeros(fraction_digits + 1),
        };
        return Ok(format_exponential(&digits, 0));
    }

    let negative = value < 0.0;
    let magnitude = value.abs();
    let decimal = compact_exact_decimal(magnitude).unwrap_or_else(|| exact_decimal(magnitude));

    let (digits, exponent) = match fraction_digits {
        None => shortest_components(&decimal, magnitude),
        Some(fraction_digits) => round_to_significant(&decimal, fraction_digits + 1),
    };

    let mut result = String::new();
    if negative {
        result.push('-');
    }
    result.push_str(&format_exponential(&digits, exponent));
    Ok(result)
}

/// Formats `value` like `Number.prototype.toPrecision(precision)`.
///
/// `None` selects [`to_string`] (the no-argument call). With `Some(p)`, exactly
/// `p` significant digits are produced; the accepted range is
/// `1..=MAX_SIGNIFICANT_DIGITS`. `NaN` and infinities fall back to
/// [`to_string`].
pub fn to_precision(value: f64, precision: Option<usize>) -> Result<String, NumberFormatError> {
    let Some(precision) = precision else {
        return Ok(to_string(value));
    };
    if !(1..=MAX_SIGNIFICANT_DIGITS).contains(&precision) {
        return Err(NumberFormatError::Range);
    }
    if !value.is_finite() {
        return Ok(to_string(value));
    }
    if value == 0.0 {
        return Ok(format_fixed(&zeros(precision), 0));
    }

    let negative = value < 0.0;
    let magnitude = value.abs();
    let decimal = compact_exact_decimal(magnitude).unwrap_or_else(|| exact_decimal(magnitude));
    let (digits, exponent) = round_to_significant(&decimal, precision);

    let mut result = String::new();
    if negative {
        result.push('-');
    }
    if exponent < -6 || exponent >= precision as i32 {
        result.push_str(&format_exponential(&digits, exponent));
    } else {
        result.push_str(&format_fixed(&digits, exponent));
    }
    Ok(result)
}

/// An exact finite decimal expansion of a non-negative binary64 value.
///
/// `digits` is the decimal integer `d` and `exponent` is `q`, so the value is
/// exactly `d * 10^q`. The digit string has no leading zeros and is `"0"` only
/// for zero.
struct ExactDecimal {
    digits: String,
    exponent: i32,
}

/// Expands `value` (finite, non-negative) into its exact decimal digits.
///
/// With `value = m * 2^e`, a non-negative exponent gives the integer
/// `m << e`, while a negative exponent gives `m * 5^-e` shifted left by
/// `e` decimal places.
fn exact_decimal(value: f64) -> ExactDecimal {
    let bits = value.to_bits();
    let biased_exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);

    let (significand, exponent) = if biased_exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), biased_exponent - 1075)
    };

    if significand == 0 {
        return ExactDecimal {
            digits: String::from("0"),
            exponent: 0,
        };
    }

    let mut integer = BigUint::from_u64(significand);
    let decimal_exponent = if exponent >= 0 {
        integer.shl(exponent as u32);
        0
    } else {
        let power = (-exponent) as u32;
        integer.mul_pow5(power);
        exponent
    };

    ExactDecimal {
        digits: integer.to_decimal_string(),
        exponent: decimal_exponent,
    }
}

/// Returns the exact decimal digits and exponent of a finite, positive value.
///
/// This is the narrow bridge used by the pure Intl number-format core, which
/// needs the exact mathematical value before applying its own digit rounding.
/// Returns `None` for zero, negative, or non-finite input.
pub(crate) fn exact_decimal_parts(value: f64) -> Option<(String, i32)> {
    if value <= 0.0 || !value.is_finite() {
        return None;
    }
    let decimal = exact_decimal(value);
    Some((decimal.digits, decimal.exponent))
}

/// Decomposes a finite value into `significand * 2^exponent`.
///
/// The significand keeps the implicit bit for normals; subnormals use the
/// fraction field directly with the minimum exponent.
fn decompose_binary64(value: f64) -> (u64, i32) {
    let bits = value.to_bits();
    let biased_exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    if biased_exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), biased_exponent - 1075)
    }
}

/// Like [`decompose_binary64`], but removes factors of two from the
/// significand so the fast paths see the smallest binary denominator.
fn decompose_normalized(value: f64) -> (u64, i32) {
    let (significand, exponent) = decompose_binary64(value);
    if significand == 0 {
        return (0, exponent);
    }
    let trailing = significand.trailing_zeros();
    (significand >> trailing, exponent + trailing as i32)
}

/// Multiplies by `5^power`, returning `None` if the result does not fit `u128`.
fn mul_pow5_checked(value: u128, mut power: u32) -> Option<u128> {
    // 5^27 is the largest power of five below 2^64.
    const POW5_27: u128 = 7_450_580_596_923_828_125;
    let mut result = value;
    while power >= 27 {
        result = result.checked_mul(POW5_27)?;
        power -= 27;
    }
    if power > 0 {
        result = result.checked_mul(5_u128.pow(power))?;
    }
    Some(result)
}

/// Expands a finite, positive value exactly when the decimal coefficient fits a
/// `u128`.
///
/// This is the fast form of [`exact_decimal`]: for small binary exponents the
/// exact decimal expansion is a single `u128` instead of a `BigUint`. Every
/// multiplication is checked, so an oversized coefficient returns `None` and
/// the caller uses the big-integer path.
fn compact_exact_decimal(value: f64) -> Option<ExactDecimal> {
    let (significand, exponent) = decompose_normalized(value);
    if significand == 0 {
        return Some(ExactDecimal {
            digits: String::from("0"),
            exponent: 0,
        });
    }
    if exponent >= 0 {
        let shift = exponent as u32;
        if shift >= 128 {
            return None;
        }
        let integer = u128::from(significand).checked_mul(1_u128 << shift)?;
        Some(ExactDecimal {
            digits: integer.to_string(),
            exponent: 0,
        })
    } else {
        let integer = mul_pow5_checked(u128::from(significand), (-exponent) as u32)?;
        Some(ExactDecimal {
            digits: integer.to_string(),
            exponent,
        })
    }
}

/// Returns the exact integer value of a finite non-negative binary64 below
/// `2^128` that has no fractional part.
fn integral_u128(value: f64) -> Option<u128> {
    if value < 0.0 || value >= 2_f64.powi(128) || value.fract() != 0.0 {
        return None;
    }
    let integer = value as u128;
    if (integer as f64).to_bits() == value.to_bits() {
        Some(integer)
    } else {
        None
    }
}

/// Returns the shortest digits and scientific exponent of a positive integer
/// below `2^53`, or `None` for any other value.
///
/// Such an integer is exactly representable, and the spacing to the adjacent
/// doubles is at most one. Any representation with fewer significant digits is
/// a multiple of ten, so unless the integer itself ends in zeros its distance
/// is at least one, beyond half a gap; dropping trailing zeros is therefore the
/// minimal significant-digit count.
fn shortest_integer_parts(magnitude: f64) -> Option<(String, i32)> {
    if magnitude <= 0.0 || magnitude >= 2_f64.powi(53) || magnitude.fract() != 0.0 {
        return None;
    }
    let integer = magnitude as u64;
    let mut digits = integer.to_string();
    let exponent = digits.len() as i32 - 1;
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    Some((digits, exponent))
}

/// Returns the scientific exponent `e` such that `10^(e-1) <= value < 10^e`.
fn highest_exponent(decimal: &ExactDecimal) -> i32 {
    decimal.digits.len() as i32 + decimal.exponent
}

/// Rounds `decimal` to a multiple of `10^unit_exponent`, returning the integer
/// coefficient without a decimal point. Exact ties round away from zero.
fn round_scaled(decimal: &ExactDecimal, unit_exponent: i32) -> String {
    let shift = unit_exponent - decimal.exponent;
    let length = decimal.digits.len() as i32;

    if shift <= 0 {
        let mut digits = decimal.digits.clone();
        push_zeros(&mut digits, (-shift) as usize);
        return digits;
    }
    if shift > length {
        return String::from("0");
    }
    if shift == length {
        return if decimal.digits.as_bytes()[0] >= b'5' {
            String::from("1")
        } else {
            String::from("0")
        };
    }

    let keep = (length - shift) as usize;
    let mut digits = String::from(&decimal.digits[..keep]);
    if decimal.digits.as_bytes()[keep] >= b'5' {
        increment_decimal(&mut digits);
    }
    digits
}

/// Rounds `decimal` to exactly `precision` significant digits.
///
/// Returns the digit string (with trailing zeros preserved) and the scientific
/// exponent of the leading digit. Exact ties round away from zero.
fn round_to_significant(decimal: &ExactDecimal, precision: usize) -> (String, i32) {
    let exponent = highest_exponent(decimal);
    let mut unit_exponent = exponent - precision as i32;
    let mut digits = round_scaled(decimal, unit_exponent);

    if digits.len() > precision {
        // Rounding carried out of the top digit, for example 9.99 -> 10.0.
        // The extra digit is necessarily a trailing zero.
        digits.pop();
        unit_exponent += 1;
    }

    debug_assert_eq!(digits.len(), precision);
    let scientific_exponent = unit_exponent + precision as i32 - 1;
    (digits, scientific_exponent)
}

/// Finds the shortest round-tripping digits for a non-zero value.
///
/// Returns the significant digits (without trailing zeros) and the scientific
/// exponent of the leading digit.
fn shortest_components(decimal: &ExactDecimal, value: f64) -> (String, i32) {
    let (digits, coefficient_exponent) = shortest_coefficient(decimal, value);
    let scientific_exponent = coefficient_exponent + digits.len() as i32 - 1;
    (digits, scientific_exponent)
}

/// Returns the shortest coefficient `d` and power `q` with value `d * 10^q`.
fn shortest_coefficient(decimal: &ExactDecimal, value: f64) -> (String, i32) {
    let exact = decimal.digits.as_str();
    let length = exact.len() as i32;
    let exponent = highest_exponent(decimal);

    for precision in 1..=17_i32 {
        let unit_exponent = exponent - precision;
        let (floor_digits, remainder) = if precision < length {
            (
                String::from(&exact[..precision as usize]),
                &exact[precision as usize..],
            )
        } else if precision == length {
            (String::from(exact), "")
        } else {
            let mut padded = String::from(exact);
            push_zeros(&mut padded, (precision - length) as usize);
            (padded, "")
        };

        let floor_ok = parses_to(&floor_digits, unit_exponent, value);
        let (ceiling_digits, ceiling_exponent) = increment_with_carry(&floor_digits, unit_exponent);
        let ceiling_ok = parses_to(&ceiling_digits, ceiling_exponent, value);

        let selected = match (floor_ok, ceiling_ok) {
            (true, true) => match compare_remainder_to_half(remainder) {
                Ordering::Less => (floor_digits, unit_exponent),
                Ordering::Greater => (ceiling_digits, ceiling_exponent),
                Ordering::Equal => {
                    // Exact halfway between two shortest candidates. Match the
                    // reference dtoa behavior: choose the even last digit.
                    let last = floor_digits.as_bytes()[floor_digits.len() - 1] - b'0';
                    if last.is_multiple_of(2) {
                        (floor_digits, unit_exponent)
                    } else {
                        (ceiling_digits, ceiling_exponent)
                    }
                }
            },
            (true, false) => (floor_digits, unit_exponent),
            (false, true) => (ceiling_digits, ceiling_exponent),
            (false, false) => continue,
        };

        return normalize(selected.0, selected.1);
    }

    // Every finite binary64 value round-trips with at most 17 significant
    // digits, so this is unreachable for non-zero values.
    let precision = 17;
    let unit_exponent = exponent - precision;
    normalize(round_scaled(decimal, unit_exponent), unit_exponent)
}

/// Removes trailing zeros from a coefficient, adjusting its power of ten.
fn normalize(mut digits: String, mut exponent: i32) -> (String, i32) {
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
        exponent += 1;
    }
    (digits, exponent)
}

/// Compares the fractional remainder after `precision` digits with one half.
fn compare_remainder_to_half(remainder: &str) -> Ordering {
    let Some(&first) = remainder.as_bytes().first() else {
        return Ordering::Less;
    };
    match first {
        b'0'..=b'4' => Ordering::Less,
        b'5' => {
            if remainder.as_bytes()[1..].iter().any(|digit| *digit != b'0') {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
        _ => Ordering::Greater,
    }
}

/// Tests whether `digits * 10^exponent` parses back to `value`.
fn parses_to(digits: &str, exponent: i32, value: f64) -> bool {
    let mut text = String::with_capacity(digits.len() + 12);
    text.push_str(digits);
    text.push('e');
    text.push_str(&exponent.to_string());
    text.parse::<f64>()
        .is_ok_and(|parsed| parsed.to_bits() == value.to_bits())
}

/// Increments a decimal coefficient, carrying into a new leading digit.
///
/// Returning the adjusted exponent keeps a carry such as `999 -> 1000`
/// equivalent to `1 * 10^3`.
fn increment_with_carry(digits: &str, exponent: i32) -> (String, i32) {
    let mut result = String::from(digits);
    increment_decimal(&mut result);
    if result.len() > digits.len() {
        (String::from("1"), exponent + digits.len() as i32)
    } else {
        (result, exponent)
    }
}

/// Increments a non-empty decimal digit string in place.
fn increment_decimal(digits: &mut String) {
    let mut bytes = digits.as_bytes().to_vec();
    let mut index = bytes.len();
    while index > 0 {
        index -= 1;
        if bytes[index] == b'9' {
            bytes[index] = b'0';
        } else {
            bytes[index] += 1;
            *digits = String::from_utf8(bytes).expect("decimal digits are ASCII");
            return;
        }
    }
    bytes.insert(0, b'1');
    *digits = String::from_utf8(bytes).expect("decimal digits are ASCII");
}

/// Formats shortest digits using the ECMAScript fixed/exponential thresholds.
fn format_shortest(digits: &str, exponent: i32) -> String {
    if !(-6..21).contains(&exponent) {
        format_exponential(digits, exponent)
    } else {
        format_fixed(digits, exponent)
    }
}

/// Formats a coefficient in scientific notation, for example `1.25e+21`.
fn format_exponential(digits: &str, exponent: i32) -> String {
    let mut result = String::new();
    result.push(digits.as_bytes()[0] as char);
    if digits.len() > 1 {
        result.push('.');
        result.push_str(&digits[1..]);
    }
    result.push('e');
    if exponent < 0 {
        result.push('-');
        result.push_str(&exponent.unsigned_abs().to_string());
    } else {
        result.push('+');
        result.push_str(&exponent.to_string());
    }
    result
}

/// Formats a coefficient at a decimal point position, keeping all its digits.
fn format_fixed(digits: &str, exponent: i32) -> String {
    let mut result = String::new();
    let length = digits.len() as i32;
    if exponent >= length - 1 {
        result.push_str(digits);
        push_zeros(&mut result, (exponent - (length - 1)) as usize);
    } else if exponent >= 0 {
        let split = exponent as usize + 1;
        result.push_str(&digits[..split]);
        result.push('.');
        result.push_str(&digits[split..]);
    } else {
        result.push_str("0.");
        push_zeros(&mut result, (-exponent - 1) as usize);
        result.push_str(digits);
    }
    result
}

/// Appends `count` ASCII zeroes.
fn push_zeros(output: &mut String, count: usize) {
    for _ in 0..count {
        output.push('0');
    }
}

/// Returns a string of `count` ASCII zeroes.
fn zeros(count: usize) -> String {
    let mut output = String::with_capacity(count);
    push_zeros(&mut output, count);
    output
}

/// A minimal non-negative big integer used only to expand powers of two/five.
struct BigUint {
    /// Little-endian base-2^32 limbs. There are no high zero limbs.
    limbs: Vec<u32>,
}

impl BigUint {
    fn from_u64(value: u64) -> Self {
        let mut limbs = vec![value as u32, (value >> 32) as u32];
        while limbs.len() > 1 && limbs.last() == Some(&0) {
            limbs.pop();
        }
        Self { limbs }
    }

    /// Multiplies in place by a small value that fits in 32 bits.
    fn mul_small(&mut self, multiplier: u32) {
        let mut carry = 0_u64;
        for limb in &mut self.limbs {
            let product = u64::from(*limb) * u64::from(multiplier) + carry;
            *limb = product as u32;
            carry = product >> 32;
        }
        if carry != 0 {
            self.limbs.push(carry as u32);
        }
    }

    /// Multiplies in place by `5^power`.
    fn mul_pow5(&mut self, mut power: u32) {
        // 5^13 is the largest power of five below 2^32; chunking keeps the
        // number of passes small even for the 1074-bit subnormal exponents.
        const POW5_13: u32 = 1_220_703_125;
        while power >= 13 {
            self.mul_small(POW5_13);
            power -= 13;
        }
        if power > 0 {
            self.mul_small(5_u32.pow(power));
        }
    }

    /// Shifts in place left by `bits`.
    fn shl(&mut self, bits: u32) {
        if bits == 0 {
            return;
        }
        let words = (bits / 32) as usize;
        let remainder = bits % 32;
        if words > 0 {
            let mut shifted = vec![0_u32; words];
            shifted.extend_from_slice(&self.limbs);
            self.limbs = shifted;
        }
        if remainder > 0 {
            let mut carry = 0_u32;
            for limb in &mut self.limbs {
                let next_carry = *limb >> (32 - remainder);
                *limb = (*limb << remainder) | carry;
                carry = next_carry;
            }
            if carry != 0 {
                self.limbs.push(carry);
            }
        }
    }

    /// Divides in place by a small divisor and returns the remainder.
    fn div_rem_small(&mut self, divisor: u32) -> u32 {
        let divisor = u64::from(divisor);
        let mut remainder = 0_u64;
        for limb in self.limbs.iter_mut().rev() {
            let current = (remainder << 32) | u64::from(*limb);
            *limb = (current / divisor) as u32;
            remainder = current % divisor;
        }
        while self.limbs.len() > 1 && self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        remainder as u32
    }

    fn is_zero(&self) -> bool {
        self.limbs.len() == 1 && self.limbs[0] == 0
    }

    /// Converts to lowercase radix digits without leading zeros.
    ///
    /// Repeated division peels one digit at a time, so a binary64 integer (at
    /// most 1024 bits) needs at most 1024 passes and the digit buffer is
    /// bounded regardless of the radix.
    fn to_radix_string(&self, radix: u32) -> Vec<u8> {
        if self.is_zero() {
            return vec![b'0'];
        }
        let mut value = Self {
            limbs: self.limbs.clone(),
        };
        let mut digits = Vec::with_capacity(1024);
        while !value.is_zero() {
            digits.push(RADIX_DIGITS[value.div_rem_small(radix) as usize]);
        }
        digits.reverse();
        digits
    }

    /// Converts to a decimal string without leading zeros.
    fn to_decimal_string(&self) -> String {
        if self.is_zero() {
            return String::from("0");
        }

        let mut value = Self {
            limbs: self.limbs.clone(),
        };
        let mut chunks = Vec::new();
        while !value.is_zero() {
            chunks.push(value.div_rem_small(1_000_000_000));
        }

        let mut result = String::new();
        let mut chunks = chunks.iter().rev();
        if let Some(first) = chunks.next() {
            result.push_str(&first.to_string());
        }
        for chunk in chunks {
            result.push_str(&format!("{chunk:09}"));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_values_and_signed_zero() {
        assert_eq!(to_string(f64::NAN), "NaN");
        assert_eq!(to_string(f64::INFINITY), "Infinity");
        assert_eq!(to_string(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(to_string(0.0), "0");
        assert_eq!(to_string(-0.0), "0");

        assert_eq!(to_fixed(-0.0, 2).unwrap(), "0.00");
        assert_eq!(to_fixed(f64::NAN, 2).unwrap(), "NaN");
        assert_eq!(to_fixed(f64::NEG_INFINITY, 2).unwrap(), "-Infinity");
        assert_eq!(to_exponential(-0.0, None).unwrap(), "0e+0");
        assert_eq!(to_exponential(-0.0, Some(2)).unwrap(), "0.00e+0");
        assert_eq!(to_precision(-0.0, None).unwrap(), "0");
        assert_eq!(to_precision(-0.0, Some(3)).unwrap(), "0.00");
    }

    #[test]
    fn shortest_thresholds_and_exponents() {
        assert_eq!(to_string(0.000001), "0.000001");
        assert_eq!(to_string(0.0000001), "1e-7");
        assert_eq!(to_string(1e20), "100000000000000000000");
        assert_eq!(to_string(1e21), "1e+21");
        assert_eq!(to_string(1e-7), "1e-7");
        assert_eq!(to_string(1e21 + 1.0), "1e+21");
        assert_eq!(to_string(1.7976931348623157e308), "1.7976931348623157e+308");
        assert_eq!(to_string(5e-324), "5e-324");
        assert_eq!(
            to_string(2.2250738585072014e-308),
            "2.2250738585072014e-308"
        );
    }

    #[test]
    fn shortest_tricky_digits() {
        assert_eq!(to_string(0.1), "0.1");
        assert_eq!(to_string(0.30000000000000004), "0.30000000000000004");
        assert_eq!(to_string(9007199254740992.0), "9007199254740992");
        assert_eq!(to_string(1.2345678901234567), "1.2345678901234567");
        assert_eq!(to_string(623203260495222.8), "623203260495222.8");
        // Exact halfway between two shortest candidates; the even candidate wins.
        assert_eq!(to_string(1113178120592002.2), "1113178120592002.2");
        assert_eq!(to_string(2152548015248394.2), "2152548015248394.2");
        assert_eq!(to_string(233891771783429.62), "233891771783429.62");
    }

    /// The pre-fast-path shortest formatter, kept as the exact oracle.
    fn to_string_exact(value: f64) -> String {
        if value.is_nan() {
            return String::from("NaN");
        }
        if value.is_infinite() {
            return if value.is_sign_negative() {
                String::from("-Infinity")
            } else {
                String::from("Infinity")
            };
        }
        if value == 0.0 {
            return String::from("0");
        }
        let negative = value.is_sign_negative();
        let magnitude = value.abs();
        let decimal = exact_decimal(magnitude);
        let (digits, exponent) = shortest_components(&decimal, magnitude);
        let mut result = String::new();
        if negative {
            result.push('-');
        }
        result.push_str(&format_shortest(&digits, exponent));
        result
    }

    #[test]
    fn integers_below_2_53_match_the_exact_formatter() {
        let mut values = Vec::new();
        for shift in 0..=54 {
            let power = (1u64 << shift) as f64;
            values.extend([power - 1.0, power, power + 1.0]);
        }
        for power in 0..=22 {
            let ten = 10f64.powi(power);
            values.extend([ten - 1.0, ten, ten + 1.0]);
        }
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for index in 0..4000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            values.push((state >> (11 + index % 53)) as f64);
        }
        for value in values {
            for value in [value, -value] {
                assert_eq!(to_string(value), to_string_exact(value), "value {value:?}");
            }
        }
    }

    #[test]
    fn shortest_fast_paths_match_the_exact_formatter() {
        let values = [
            1.0,
            2.0,
            10.0,
            1200.0,
            255.0,
            4096.0,
            123_456_789.0,
            4_294_967_295.0,
            9_007_199_254_740_991.0, // 2^53 - 1
            0.5,
            1.5,
            2.25,
            0.125,
            255.5,
            0.1,
            1.005,
            1.0 / 3.0,
            123.456,
            2f64.powi(53),
            1e21,
            1e-7,
            2.2250738585072014e-308,
            5e-324,
            f64::MAX,
            1113178120592002.2,
            2152548015248394.2,
        ];
        for value in values {
            assert_eq!(to_string(value), to_string_exact(value), "value {value:?}");
            assert_eq!(
                to_string(-value),
                to_string_exact(-value),
                "value {:?}",
                -value
            );
        }
        assert_eq!(to_string(0.0), "0");
        assert_eq!(to_string(-0.0), "0");
        assert_eq!(to_string(f64::NAN), "NaN");
        assert_eq!(to_string(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn shortest_fast_path_covers_common_values() {
        // Count how many representative ordinary inputs avoid the big integer.
        let values = [
            0.0,
            1.0,
            2.0,
            42.0,
            255.0,
            1000.0,
            65_536.0,
            65_537.0,
            1e15,
            0.5,
            1.5,
            2.25,
            0.125,
            255.5,
            0.75,
            3.5,
            0.5 + 0.25,
            2f64.powi(20),
        ];
        let mut fast = 0;
        for value in values {
            if value == 0.0
                || shortest_integer_parts(value.abs()).is_some()
                || compact_exact_decimal(value.abs()).is_some()
            {
                fast += 1;
            }
        }
        assert_eq!(fast, values.len(), "all representative values are fast");
    }

    #[test]
    fn compact_shortest_shortcut_matches_the_selector() {
        for value in [0.5, 1.5, 2.25, 0.75, 0.125, 255.5, 123.25] {
            let decimal = compact_exact_decimal(value).expect("compact expansion");
            let shortcut = shortest_from_exact(&decimal, value).expect("short exact form");
            assert_eq!(
                shortcut,
                shortest_components(&decimal, value),
                "value {value}"
            );
        }
        // 2^-32 has a 23-digit exact expansion; it must not take the shortcut.
        let value = 2f64.powi(-32);
        let decimal = compact_exact_decimal(value).expect("compact expansion");
        assert!(shortest_from_exact(&decimal, value).is_none());
    }

    #[test]
    fn shortest_integer_parts_rejects_large_or_fractional_values() {
        assert_eq!(
            shortest_integer_parts(1200.0),
            Some((String::from("12"), 3))
        );
        assert_eq!(
            shortest_integer_parts(9_007_199_254_740_991.0),
            Some((String::from("9007199254740991"), 15))
        );
        assert_eq!(shortest_integer_parts(2f64.powi(53)), None);
        assert_eq!(shortest_integer_parts(1.5), None);
        assert_eq!(shortest_integer_parts(0.0), None);
    }

    /// Exact oracle for `to_fixed`, always using the big-integer expansion.
    fn to_fixed_exact(value: f64, fraction_digits: usize) -> String {
        if !value.is_finite() || value.abs() >= 1e21 {
            return to_string_exact(value);
        }
        let negative = value < 0.0;
        let rounded = round_scaled(&exact_decimal(value.abs()), -(fraction_digits as i32));
        place_fixed_digits(&rounded, fraction_digits, negative)
    }

    /// Exact oracle for `to_exponential`, always using the big-integer expansion.
    fn to_exponential_exact(value: f64, fraction_digits: Option<usize>) -> String {
        let negative = value < 0.0;
        let magnitude = value.abs();
        let decimal = exact_decimal(magnitude);
        let (digits, exponent) = match fraction_digits {
            None => {
                if magnitude == 0.0 {
                    (String::from("0"), 0)
                } else {
                    shortest_components(&decimal, magnitude)
                }
            }
            Some(fraction_digits) => {
                if magnitude == 0.0 {
                    (zeros(fraction_digits + 1), 0)
                } else {
                    round_to_significant(&decimal, fraction_digits + 1)
                }
            }
        };
        let mut result = String::new();
        if negative {
            result.push('-');
        }
        result.push_str(&format_exponential(&digits, exponent));
        result
    }

    /// Exact oracle for `to_precision`, always using the big-integer expansion.
    fn to_precision_exact(value: f64, precision: Option<usize>) -> String {
        let Some(precision) = precision else {
            return to_string_exact(value);
        };
        let negative = value < 0.0;
        let magnitude = value.abs();
        let decimal = exact_decimal(magnitude);
        let (digits, exponent) = if magnitude == 0.0 {
            (zeros(precision), 0)
        } else {
            round_to_significant(&decimal, precision)
        };
        let mut result = String::new();
        if negative {
            result.push('-');
        }
        if exponent < -6 || exponent >= precision as i32 {
            result.push_str(&format_exponential(&digits, exponent));
        } else {
            result.push_str(&format_fixed(&digits, exponent));
        }
        result
    }

    const DECIMAL_SAMPLES: [f64; 18] = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        5.0,
        1.5,
        -1.5,
        0.1,
        1.005,
        2.55,
        123.456,
        1e20,
        -1e20,
        9.999,
        0.00009999,
        1e-7,
        9_007_199_254_740_992.0,
        4_503_599_627_370_495.5, // 2^52 - 0.5
    ];

    #[test]
    fn fixed_fast_paths_match_the_exact_formatter() {
        for value in DECIMAL_SAMPLES {
            for fraction_digits in [0, 1, 2, 5, 20, 100] {
                assert_eq!(
                    to_fixed(value, fraction_digits).unwrap(),
                    to_fixed_exact(value, fraction_digits),
                    "value {value:?} digits {fraction_digits}"
                );
            }
        }
        assert_eq!(to_fixed(f64::NAN, 2).unwrap(), "NaN");
        assert_eq!(to_fixed(f64::NEG_INFINITY, 2).unwrap(), "-Infinity");
        assert_eq!(to_fixed(1e21, 2).unwrap(), "1e+21");
    }

    #[test]
    fn exponential_and_precision_fast_paths_match_the_exact_formatter() {
        for value in DECIMAL_SAMPLES {
            for fraction_digits in [None, Some(0), Some(1), Some(2), Some(5), Some(20)] {
                assert_eq!(
                    to_exponential(value, fraction_digits).unwrap(),
                    to_exponential_exact(value, fraction_digits),
                    "exponential value {value:?} digits {fraction_digits:?}"
                );
            }
            for precision in [None, Some(1), Some(2), Some(5), Some(20), Some(100)] {
                assert_eq!(
                    to_precision(value, precision).unwrap(),
                    to_precision_exact(value, precision),
                    "precision value {value:?} digits {precision:?}"
                );
            }
        }
        assert_eq!(to_exponential(f64::NAN, Some(2)).unwrap(), "NaN");
        assert_eq!(
            to_precision(f64::NEG_INFINITY, Some(2)).unwrap(),
            "-Infinity"
        );
    }

    #[test]
    fn fixed_scaled_fast_path_is_exact() {
        // The checked u128 coefficient must equal the big-integer rounding for
        // every input where the fast path applies.
        for value in [0.1, 0.5, 1.5, 1.005, 2.55, 123.456, 0.00009999, 9.999] {
            for fraction_digits in [0, 1, 2, 5, 20] {
                let fast = fixed_coefficient_u128(value, fraction_digits)
                    .unwrap_or_else(|| panic!("value {value} digits {fraction_digits}"));
                let exact = round_scaled(&exact_decimal(value), -(fraction_digits as i32));
                assert_eq!(
                    fast.to_string(),
                    exact,
                    "value {value} digits {fraction_digits}"
                );
            }
        }
        assert!(fixed_coefficient_u128(0.0, 2).is_none());
    }

    #[test]
    fn compact_exact_expansion_matches_the_big_integer_one() {
        for value in [
            1.0,
            1.5,
            0.5,
            2.25,
            0.125,
            255.5,
            1e20,
            2f64.powi(-30),
            0.75,
        ] {
            let compact = compact_exact_decimal(value).expect("compact expansion");
            let exact = exact_decimal(value);
            // The expansions are not canonical, so compare after removing
            // trailing zeros (which preserves the represented value).
            let (compact_digits, compact_exponent) = normalize(compact.digits, compact.exponent);
            let (exact_digits, exact_exponent) = normalize(exact.digits, exact.exponent);
            assert_eq!(compact_digits, exact_digits, "value {value}");
            assert_eq!(compact_exponent, exact_exponent, "value {value}");
        }
        // 0.1 has a 55-digit exact expansion that does not fit a u128.
        assert!(compact_exact_decimal(0.1).is_none());
        // Its fixed rounding still fits the scaled checked path.
        assert_eq!(
            fast_fixed_coefficient(0.1, 2).as_deref(),
            Some("10"),
            "0.1 to two places"
        );
    }

    #[test]
    fn decimal_fast_path_coverage() {
        let values = [0.0, 1.0, 42.0, 1e20, 1.5, 0.5, 255.5, 0.75, 2.25, 0.125];
        for value in values {
            assert!(
                fast_fixed_coefficient(value, 2).is_some(),
                "fixed fast path for {value}"
            );
            if value != 0.0 {
                assert!(
                    compact_exact_decimal(value).is_some(),
                    "expansion fast path for {value}"
                );
            }
        }
        assert_eq!(to_fixed(-0.0, 0).unwrap(), "0");
        assert_eq!(to_fixed(-0.0, 2).unwrap(), "0.00");
        assert_eq!(to_exponential(-0.0, None).unwrap(), "0e+0");
        assert_eq!(to_precision(-0.0, Some(3)).unwrap(), "0.00");
    }

    #[test]
    fn fixed_rounding_and_limits() {
        assert_eq!(to_fixed(1.25, 1).unwrap(), "1.3");
        assert_eq!(to_fixed(1.005, 2).unwrap(), "1.00");
        assert_eq!(to_fixed(2.55, 1).unwrap(), "2.5");
        assert_eq!(to_fixed(9.999, 2).unwrap(), "10.00");
        assert_eq!(to_fixed(2.5, 0).unwrap(), "3");
        assert_eq!(to_fixed(-2.5, 0).unwrap(), "-3");
        assert_eq!(to_fixed(0.5, 0).unwrap(), "1");
        assert_eq!(to_fixed(-0.5, 0).unwrap(), "-1");
        assert_eq!(to_fixed(-0.0001, 2).unwrap(), "-0.00");
        assert_eq!(to_fixed(-1e-7, 2).unwrap(), "-0.00");
        assert_eq!(to_fixed(1e21, 2).unwrap(), "1e+21");
        assert_eq!(to_fixed(-1e21, 2).unwrap(), "-1e+21");
        assert_eq!(to_fixed(1e-7, 2).unwrap(), "0.00");
        assert_eq!(
            to_fixed(1.5, 100).unwrap(),
            "1.5000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
        );
        assert_eq!(to_fixed(1.0, 0).unwrap(), "1");
        assert_eq!(to_fixed(1.0, 2).unwrap(), "1.00");
        assert_eq!(to_fixed(1.0, 101), Err(NumberFormatError::Range));
    }

    #[test]
    fn exponential_rounding_and_limits() {
        assert_eq!(to_exponential(123.456, Some(2)).unwrap(), "1.23e+2");
        assert_eq!(to_exponential(9.999, Some(2)).unwrap(), "1.00e+1");
        assert_eq!(to_exponential(1.25, Some(1)).unwrap(), "1.3e+0");
        assert_eq!(to_exponential(-1.25, Some(1)).unwrap(), "-1.3e+0");
        assert_eq!(to_exponential(999.9, Some(2)).unwrap(), "1.00e+3");
        assert_eq!(to_exponential(123.456, None).unwrap(), "1.23456e+2");
        assert_eq!(to_exponential(1e21, None).unwrap(), "1e+21");
        assert_eq!(to_exponential(1e-7, None).unwrap(), "1e-7");
        assert_eq!(to_exponential(0.0, Some(2)).unwrap(), "0.00e+0");
        assert_eq!(to_exponential(0.0, None).unwrap(), "0e+0");
        assert_eq!(
            to_exponential(0.1, Some(100)).unwrap(),
            "1.0000000000000000555111512312578270211815834045410156250000000000000000000000000000000000000000000000e-1"
        );
        assert_eq!(
            to_exponential(1.0, Some(101)),
            Err(NumberFormatError::Range)
        );
    }

    #[test]
    fn precision_rounding_formatting_and_limits() {
        assert_eq!(to_precision(123.456, Some(4)).unwrap(), "123.5");
        assert_eq!(to_precision(1.25, Some(2)).unwrap(), "1.3");
        assert_eq!(to_precision(-1.25, Some(2)).unwrap(), "-1.3");
        assert_eq!(to_precision(0.09999, Some(2)).unwrap(), "0.10");
        assert_eq!(to_precision(1e21, Some(2)).unwrap(), "1.0e+21");
        assert_eq!(to_precision(0.000001234, Some(2)).unwrap(), "0.0000012");
        assert_eq!(to_precision(0.0000001234, Some(2)).unwrap(), "1.2e-7");
        assert_eq!(to_precision(1234.0, Some(2)).unwrap(), "1.2e+3");
        assert_eq!(to_precision(999.9, Some(3)).unwrap(), "1.00e+3");
        assert_eq!(to_precision(9.999, Some(2)).unwrap(), "10");
        assert_eq!(to_precision(0.00009999, Some(2)).unwrap(), "0.00010");
        assert_eq!(to_precision(0.0, Some(3)).unwrap(), "0.00");
        assert_eq!(to_precision(1.0, Some(1)).unwrap(), "1");
        assert_eq!(
            to_precision(0.1, Some(100)).unwrap(),
            "0.1000000000000000055511151231257827021181583404541015625000000000000000000000000000000000000000000000"
        );
        assert_eq!(to_precision(1.0, None).unwrap(), "1");
        assert_eq!(to_precision(1.0, Some(0)), Err(NumberFormatError::Range));
        assert_eq!(to_precision(1.0, Some(101)), Err(NumberFormatError::Range));
    }

    #[test]
    fn big_uint_matches_known_decimal_expansions() {
        let mut value = BigUint::from_u64(1);
        value.mul_pow5(1074);
        let digits = value.to_decimal_string();
        assert_eq!(digits.len(), 751);
        assert!(digits.starts_with("49406564584124654417"));
        assert!(digits.ends_with("19718265533447265625"));
        assert_eq!(BigUint::from_u64(0).to_decimal_string(), "0");
        assert_eq!(
            BigUint::from_u64(1_000_000_000).to_decimal_string(),
            "1000000000"
        );
    }

    #[test]
    fn integer_radix_formatting() {
        for radix in 2..=36 {
            assert_eq!(to_string_radix(0.0, radix).unwrap(), "0");
            assert_eq!(to_string_radix(-0.0, radix).unwrap(), "0");
            assert_eq!(to_string_radix(1.0, radix).unwrap(), "1");
            assert_eq!(to_string_radix(-1.0, radix).unwrap(), "-1");
        }
        assert_eq!(to_string_radix(255.0, 16).unwrap(), "ff");
        assert_eq!(to_string_radix(-255.0, 16).unwrap(), "-ff");
        assert_eq!(to_string_radix(10.0, 2).unwrap(), "1010");
        assert_eq!(to_string_radix(1_000_000.0, 36).unwrap(), "lfls");
        assert_eq!(to_string_radix(4_294_967_295.0, 16).unwrap(), "ffffffff");
        assert_eq!(to_string_radix(1.5, 10).unwrap(), "1.5");
        assert_eq!(to_string_radix(f64::NAN, 2).unwrap(), "NaN");
        assert_eq!(to_string_radix(f64::INFINITY, 36).unwrap(), "Infinity");
        assert_eq!(to_string_radix(1.0, 1), Err(NumberFormatError::Range));
        assert_eq!(to_string_radix(1.0, 37), Err(NumberFormatError::Range));
        assert_eq!(
            to_string_radix(1.5, 3).unwrap(),
            "1.111111111111111111111111111111111"
        );
    }

    #[test]
    fn fractional_power_of_two_radix_formatting() {
        // Small dyadic fractions terminate exactly in every power-of-two radix.
        assert_eq!(to_string_radix(0.5, 2).unwrap(), "0.1");
        assert_eq!(to_string_radix(0.5, 4).unwrap(), "0.2");
        assert_eq!(to_string_radix(0.5, 8).unwrap(), "0.4");
        assert_eq!(to_string_radix(0.5, 16).unwrap(), "0.8");
        assert_eq!(to_string_radix(0.5, 32).unwrap(), "0.g");

        assert_eq!(to_string_radix(0.25, 2).unwrap(), "0.01");
        assert_eq!(to_string_radix(0.25, 4).unwrap(), "0.1");
        assert_eq!(to_string_radix(0.25, 8).unwrap(), "0.2");
        assert_eq!(to_string_radix(0.25, 16).unwrap(), "0.4");
        assert_eq!(to_string_radix(0.25, 32).unwrap(), "0.8");

        assert_eq!(to_string_radix(0.75, 2).unwrap(), "0.11");
        assert_eq!(to_string_radix(0.75, 4).unwrap(), "0.3");
        assert_eq!(to_string_radix(0.75, 8).unwrap(), "0.6");
        assert_eq!(to_string_radix(0.75, 16).unwrap(), "0.c");
        assert_eq!(to_string_radix(0.75, 32).unwrap(), "0.o");

        assert_eq!(to_string_radix(1.5, 2).unwrap(), "1.1");
        assert_eq!(to_string_radix(1.5, 4).unwrap(), "1.2");
        assert_eq!(to_string_radix(1.5, 8).unwrap(), "1.4");
        assert_eq!(to_string_radix(1.5, 16).unwrap(), "1.8");
        assert_eq!(to_string_radix(1.5, 32).unwrap(), "1.g");

        assert_eq!(to_string_radix(255.5, 2).unwrap(), "11111111.1");
        assert_eq!(to_string_radix(255.5, 4).unwrap(), "3333.2");
        assert_eq!(to_string_radix(255.5, 8).unwrap(), "377.4");
        assert_eq!(to_string_radix(255.5, 16).unwrap(), "ff.8");
        assert_eq!(to_string_radix(255.5, 32).unwrap(), "7v.g");

        // Negative zero and negative fractions keep the reference sign rules.
        assert_eq!(to_string_radix(-0.0, 2).unwrap(), "0");
        assert_eq!(to_string_radix(-0.5, 2).unwrap(), "-0.1");
        assert_eq!(to_string_radix(-255.5, 16).unwrap(), "-ff.8");
    }

    #[test]
    fn fractional_power_of_two_radix_long_exact_expansions() {
        // A value with a full-width significand terminates with its exact bits,
        // so these pin the per-digit grouping, not a rounded shortest form.
        assert_eq!(
            to_string_radix(0.1, 2).unwrap(),
            "0.0001100110011001100110011001100110011001100110011001101"
        );
        assert_eq!(
            to_string_radix(0.1, 4).unwrap(),
            "0.0121212121212121212121212122"
        );
        assert_eq!(to_string_radix(0.1, 8).unwrap(), "0.0631463146314631464");
        assert_eq!(to_string_radix(0.1, 16).unwrap(), "0.1999999999999a");
        assert_eq!(to_string_radix(0.1, 32).unwrap(), "0.36cpj6cpj6d");

        assert_eq!(to_string_radix(0.1 + 0.2, 16).unwrap(), "0.4cccccccccccd");
        assert_eq!(
            to_string_radix(0.1 + 0.2, 2).unwrap(),
            "0.0100110011001100110011001100110011001100110011001101"
        );

        assert_eq!(
            to_string_radix(1.0 / 3.0, 2).unwrap(),
            "0.010101010101010101010101010101010101010101010101010101"
        );
        assert_eq!(
            to_string_radix(1.0 / 3.0, 8).unwrap(),
            "0.252525252525252525"
        );
        assert_eq!(to_string_radix(1.0 / 3.0, 16).unwrap(), "0.55555555555554");
        assert_eq!(to_string_radix(1.0 / 3.0, 32).unwrap(), "0.alalalalala");

        // Values just below one and just above a large integer exercise a
        // long run of ones and a full 52-bit integer part.
        assert_eq!(
            to_string_radix(0.9999999999999999, 2).unwrap(),
            format!("0.{}", "1".repeat(53))
        );
        assert_eq!(
            to_string_radix(0.9999999999999999, 16).unwrap(),
            "0.fffffffffffff8"
        );
        assert_eq!(
            to_string_radix(2f64.powi(52) - 0.5, 2).unwrap(),
            format!("{}.1", "1".repeat(52))
        );
        assert_eq!(
            to_string_radix(2f64.powi(52) - 0.5, 16).unwrap(),
            format!("{}.8", "f".repeat(13))
        );
        assert_eq!(
            to_string_radix(2f64.powi(51) + 0.5, 32).unwrap(),
            "20000000000.g"
        );
    }

    #[test]
    fn fractional_power_of_two_radix_extreme_exponents() {
        // The smallest subnormal is a single bit at position 1074, so the
        // expansion has 1073 leading zero bits; each radix groups them.
        let min_subnormal = f64::from_bits(1);
        assert_eq!(
            to_string_radix(min_subnormal, 2).unwrap(),
            format!("0.{}1", "0".repeat(1073))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 4).unwrap(),
            format!("0.{}1", "0".repeat(536))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 8).unwrap(),
            format!("0.{}1", "0".repeat(357))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 16).unwrap(),
            format!("0.{}4", "0".repeat(268))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 32).unwrap(),
            format!("0.{}2", "0".repeat(214))
        );

        // The smallest normal sets the implicit bit, leaving 1021 zero bits.
        let min_normal = f64::from_bits(1_u64 << 52);
        assert_eq!(
            to_string_radix(min_normal, 2).unwrap(),
            format!("0.{}1", "0".repeat(1021))
        );
        assert_eq!(
            to_string_radix(min_normal, 16).unwrap(),
            format!("0.{}4", "0".repeat(255))
        );
        assert_eq!(
            to_string_radix(min_normal, 32).unwrap(),
            format!("0.{}8", "0".repeat(204))
        );

        // The largest subnormal fills all 52 low significand bits.
        let max_subnormal = f64::from_bits((1_u64 << 52) - 1);
        assert_eq!(
            to_string_radix(max_subnormal, 2).unwrap(),
            format!("0.{}{}", "0".repeat(1022), "1".repeat(52))
        );
        // The final hex digit is padded with two zero bits, so it ends in `c`.
        assert_eq!(
            to_string_radix(max_subnormal, 16).unwrap(),
            format!("0.{}3{}c", "0".repeat(255), "f".repeat(12))
        );
    }

    #[test]
    fn fractional_general_radix_formatting() {
        // Radices that are not powers of two repeat or round to the shortest
        // prefix that parses back to the same binary64.
        assert_eq!(
            to_string_radix(1.5, 3).unwrap(),
            "1.111111111111111111111111111111111"
        );
        assert_eq!(
            to_string_radix(2.5, 3).unwrap(),
            "2.111111111111111111111111111111112"
        );
        assert_eq!(
            to_string_radix(0.1, 3).unwrap(),
            "0.0022002200220022002200220022002201"
        );
        assert_eq!(to_string_radix(0.1, 7).unwrap(), "0.04620462046204620463");
        assert_eq!(to_string_radix(0.1, 36).unwrap(), "0.3lllllllllm");
        assert_eq!(
            to_string_radix(255.5, 3).unwrap(),
            "100110.11111111111111111111111111111"
        );
        assert_eq!(to_string_radix(255.5, 7).unwrap(), "513.33333333333333333");
        assert_eq!(
            to_string_radix(1.0 / 3.0, 7).unwrap(),
            "0.2222222222222222222"
        );
        assert_eq!(to_string_radix(123.456, 36).unwrap(), "3f.gez4w97ry");
        assert_eq!(
            to_string_radix(-0.1, 3).unwrap(),
            "-0.0022002200220022002200220022002201"
        );
    }

    #[test]
    fn fractional_general_radix_rounding_and_boundaries() {
        // A power of two has unequal gaps above and below; 0.5 exercises the
        // asymmetric half-delta path and rounds the repeating tail up.
        assert_eq!(
            to_string_radix(0.5, 3).unwrap(),
            "0.11111111111111111111111111111111112"
        );
        assert_eq!(
            to_string_radix(0.25, 3).unwrap(),
            "0.02020202020202020202020202020202021"
        );
        // Rounding the digit `9` up in a radix above ten must produce `a`.
        assert_eq!(to_string_radix(0.5, 19).unwrap(), "0.999999999999a");
        // A value just below one rounds up within its last fraction digit.
        assert_eq!(
            to_string_radix(0.9999999999999999, 3).unwrap(),
            "0.2222222222222222222222222222222221"
        );
        // A large odd part keeps the fraction independent of the integer.
        assert_eq!(
            to_string_radix(2f64.powi(52) - 0.5, 3).unwrap(),
            "210212120220220211102011121012020.1"
        );
    }

    #[test]
    fn fractional_general_radix_subnormal_extremes() {
        // The smallest subnormal rounds to a single final digit in these
        // radices, after hundreds of leading zero digits.
        let min_subnormal = f64::from_bits(1);
        assert_eq!(
            to_string_radix(min_subnormal, 3).unwrap(),
            format!("0.{}2", "0".repeat(677))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 7).unwrap(),
            format!("0.{}2", "0".repeat(382))
        );
        assert_eq!(
            to_string_radix(min_subnormal, 36).unwrap(),
            format!("0.{}3", "0".repeat(207))
        );
        // Signed zero and non-finite values are unchanged in general radices.
        assert_eq!(to_string_radix(-0.0, 19).unwrap(), "0");
        assert_eq!(to_string_radix(f64::NAN, 19).unwrap(), "NaN");
        assert_eq!(to_string_radix(f64::NEG_INFINITY, 19).unwrap(), "-Infinity");
        assert_eq!(to_string_radix(0.5, 1), Err(NumberFormatError::Range));
        assert_eq!(to_string_radix(0.5, 37), Err(NumberFormatError::Range));
    }

    #[test]
    fn power_of_two_radix_formatting_at_and_above_two_to_the_128() {
        let two_128 = 2f64.powi(128);
        assert_eq!(two_128.fract(), 0.0);
        assert_eq!(
            to_string_radix(two_128, 2).unwrap(),
            format!("1{}", "0".repeat(128))
        );
        assert_eq!(
            to_string_radix(two_128, 4).unwrap(),
            format!("1{}", "0".repeat(64))
        );
        assert_eq!(
            to_string_radix(two_128, 8).unwrap(),
            format!("4{}", "0".repeat(42))
        );
        assert_eq!(
            to_string_radix(two_128, 16).unwrap(),
            format!("1{}", "0".repeat(32))
        );
        assert_eq!(
            to_string_radix(two_128, 32).unwrap(),
            format!("8{}", "0".repeat(25))
        );
        assert_eq!(
            to_string_radix(-two_128, 2).unwrap(),
            format!("-1{}", "0".repeat(128))
        );

        // Larger powers keep the exact binary exponent, so their digit count
        // grows without leaving the bounded repeated-division loop.
        assert_eq!(
            to_string_radix(2f64.powi(129), 8).unwrap(),
            format!("1{}", "0".repeat(43))
        );
        assert_eq!(
            to_string_radix(2f64.powi(130), 32).unwrap(),
            format!("1{}", "0".repeat(26))
        );
        assert_eq!(
            to_string_radix(2f64.powi(200), 16).unwrap(),
            format!("1{}", "0".repeat(50))
        );

        // The adjacent representable integers exercise non-zero low digits on
        // both sides of the u128 / big integer boundary.
        let next = two_128 + 2f64.powi(76);
        assert_eq!(
            to_string_radix(next, 16).unwrap(),
            format!("1{}1{}", "0".repeat(12), "0".repeat(19))
        );
        let previous = two_128 - 2f64.powi(75);
        assert_eq!(
            to_string_radix(previous, 16).unwrap(),
            format!("{}8{}", "f".repeat(13), "0".repeat(18))
        );
    }

    #[test]
    fn maximum_finite_value_radix_formatting() {
        assert_eq!(
            to_string_radix(f64::MAX, 2).unwrap(),
            format!("{}{}", "1".repeat(53), "0".repeat(971))
        );
        assert_eq!(
            to_string_radix(-f64::MAX, 2).unwrap(),
            format!("-{}{}", "1".repeat(53), "0".repeat(971))
        );
        assert_eq!(
            to_string_radix(f64::MAX, 8).unwrap(),
            format!("1{}4{}", "7".repeat(17), "0".repeat(323))
        );
        assert_eq!(
            to_string_radix(f64::MAX, 16).unwrap(),
            format!("{}8{}", "f".repeat(13), "0".repeat(242))
        );
        assert_eq!(to_string_radix(f64::MAX, 1), Err(NumberFormatError::Range));
        assert_eq!(to_string_radix(f64::MAX, 37), Err(NumberFormatError::Range));
        assert_eq!(to_string_radix(f64::NAN, 36).unwrap(), "NaN");
        assert_eq!(to_string_radix(f64::NEG_INFINITY, 2).unwrap(), "-Infinity");
        assert_eq!(to_string_radix(-0.0, 36).unwrap(), "0");
    }

    #[test]
    fn large_integer_non_power_radix_formatting() {
        let two_128 = 2f64.powi(128);
        assert_eq!(
            to_string_radix(two_128, 3).unwrap(),
            "202201102121002021012000211012011021221022212021111001022110211020010021100121011"
        );
        assert_eq!(
            to_string_radix(two_128, 5).unwrap(),
            "11031110441201303134210404233413032443021130230130231311"
        );
        assert_eq!(
            to_string_radix(two_128, 7).unwrap(),
            "3115512162124626343001006330151620356026315304"
        );
        assert_eq!(
            to_string_radix(two_128, 11).unwrap(),
            "1000a504186892265432152aa27a7929366353"
        );
        assert_eq!(
            to_string_radix(two_128, 36).unwrap(),
            "f5lxx1zz5pnorynqglhzmsp34"
        );
        assert_eq!(
            to_string_radix(-two_128, 36).unwrap(),
            "-f5lxx1zz5pnorynqglhzmsp34"
        );
        let next = two_128 + 2f64.powi(76);
        assert_eq!(
            to_string_radix(next, 36).unwrap(),
            "f5lxx1zz5pzzpvvvl8fspn1fk"
        );
        assert_eq!(
            to_string_radix(f64::MAX, 36).unwrap(),
            "1a1e4vngaiku6scyil2a1vcbg6qvbzjfseu5nty6qyr6ft0fmxyr3nmwlm21axdq6ed914edar7zmc0m6nphl75ran22ulsb7gk2x0w8eh76j4mr2dvcv9tlpr9qo3ap6my00o4k4hhs2393945uo1rspbz2qhhhvhwp0k4z956e50710y4rp9wvby29lpsvd8xlurk"
        );
    }

    #[test]
    fn fast_paths_match_exact_on_bounded_bit_patterns() {
        // A small deterministic corpus across signs, exponents and significands.
        let mut state = 0x1234_5678_9abc_def0_u64;
        let mut checked = 0;
        for _ in 0..80 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let mut bits = state;
            if (bits >> 52) & 0x7ff == 0x7ff {
                // Keep the sample finite by choosing a normal exponent.
                bits &= !(0x7ff_u64 << 52);
                bits |= 0x3ff_u64 << 52;
            }
            let value = f64::from_bits(bits);
            if !value.is_finite() {
                continue;
            }
            assert_eq!(
                to_string(value),
                to_string_exact(value),
                "shortest {value:?} ({bits:016x})"
            );
            assert_eq!(
                to_fixed(value, 2).unwrap(),
                to_fixed_exact(value, 2),
                "fixed {value:?} ({bits:016x})"
            );
            assert_eq!(
                to_exponential(value, Some(3)).unwrap(),
                to_exponential_exact(value, Some(3)),
                "exponential {value:?} ({bits:016x})"
            );
            assert_eq!(
                to_precision(value, Some(6)).unwrap(),
                to_precision_exact(value, Some(6)),
                "precision {value:?} ({bits:016x})"
            );
            checked += 1;
        }
        assert!(checked >= 70, "checked {checked} bound patterns");
    }

    #[test]
    #[ignore = "timing only; run with --ignored --nocapture"]
    fn decimal_fast_path_timing() {
        use std::hint::black_box;
        use std::time::Instant;

        // A bounded mix of ordinary script numbers, all covered by the
        // shortest fast path except the exact 0.1 case.
        let shortest = [
            1.0, 42.0, 1234.0, 1e15, 0.5, 1.5, 2.25, 255.5, 0.75, 0.125, 0.1,
        ];
        let fixed = [1.0, 42.0, 1.5, 0.1, 1.005, 255.5];
        let significant = [1.0, 42.0, 1.5, 0.1, 123.456, 255.5];
        const ROUNDS: usize = 2_000;

        let time = |mut body: Box<dyn FnMut()>| {
            body(); // warm up
            let start = Instant::now();
            for _ in 0..ROUNDS {
                body();
            }
            start.elapsed()
        };

        let shortest_fast = time(Box::new(|| {
            for value in shortest {
                black_box(to_string(black_box(value)));
            }
        }));
        let shortest_exact = time(Box::new(|| {
            for value in shortest {
                black_box(to_string_exact(black_box(value)));
            }
        }));
        let fixed_fast = time(Box::new(|| {
            for value in fixed {
                black_box(to_fixed(black_box(value), 2).unwrap());
            }
        }));
        let fixed_exact = time(Box::new(|| {
            for value in fixed {
                black_box(to_fixed_exact(black_box(value), 2));
            }
        }));
        let significant_fast = time(Box::new(|| {
            for value in significant {
                black_box(to_exponential(black_box(value), Some(2)).unwrap());
            }
        }));
        let significant_exact = time(Box::new(|| {
            for value in significant {
                black_box(to_exponential_exact(black_box(value), Some(2)));
            }
        }));

        let per_op = |elapsed: std::time::Duration, count: usize| {
            elapsed.as_nanos() as f64 / (ROUNDS * count) as f64
        };
        eprintln!(
            "shortest ns/op fast={:.1} exact={:.1}",
            per_op(shortest_fast, shortest.len()),
            per_op(shortest_exact, shortest.len())
        );
        eprintln!(
            "toFixed ns/op fast={:.1} exact={:.1}",
            per_op(fixed_fast, fixed.len()),
            per_op(fixed_exact, fixed.len())
        );
        eprintln!(
            "toExponential ns/op fast={:.1} exact={:.1}",
            per_op(significant_fast, significant.len()),
            per_op(significant_exact, significant.len())
        );
    }
}
