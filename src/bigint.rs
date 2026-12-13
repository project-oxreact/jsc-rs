// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Arbitrary-precision signed integers for JavaScript `BigInt`.
//!
//! This module adapts the signed limb arithmetic and the radix parsing and
//! formatting paths of WebKit's `runtime/JSBigInt.cpp` (with constants from
//! `runtime/JSBigInt.h`) to safe Rust. A value is a sign bit and a little-endian
//! vector of 64-bit limbs. The vector never has high zero limbs, so every zero
//! is canonically non-negative.
//!
//! The implementation keeps the observable rules of `JSBigInt`: truncating
//! division, remainder with the dividend's sign, two's-complement bitwise
//! operations, arithmetic right shift with floor rounding for negative values,
//! ECMAScript string-to-BigInt whitespace/sign/prefix handling, and the
//! 2..=36 radix range. Allocation-size checks mirror `maxLengthBits`.
//!
//! The optimized multiplication and division strategies in the original file
//! (Karatsuba, Toom-3, FFT, Burnikel-Ziegler, cached modulo) are not reproduced;
//! this port uses the schoolbook paths and Knuth's Algorithm D, which produce
//! the same results. Power-of-two formatting and parsing use O(limbs) bit
//! extraction and packing matching `toStringBasePowerOfTwo` and `parseInt`.
//!
//! Source correspondence in `runtime/JSBigInt.cpp`:
//! - limb helpers and `multiplyAdd`: `digitAdd`, `digitAdd3`, `digitSub`,
//!   `digitSub2`, `digitMul`, `digitDiv`, `multiplyAdd`
//! - magnitude and signed arithmetic: `addSchoolbook`, `subSchoolbook`,
//!   `multiplySchoolbook`, `absoluteAdd`, `absoluteSub`, `addImpl`, `subImpl`,
//!   `multiplyImpl`
//! - division: `divideSingle`, `divideSchoolbook`, `divideImpl`,
//!   `remainderImpl`
//! - bitwise and shifts: `absoluteAnd`, `absoluteOr`, `absoluteAndNot`,
//!   `absoluteXor`, `absoluteAddOne`, `absoluteSubOne`, `leftShiftByAbsolute`,
//!   `rightShiftByAbsolute`, `bitwiseAndImpl`, `bitwiseOrImpl`,
//!   `bitwiseXorImpl`, `bitwiseNotImpl`
//! - formatting: `toStringBasePowerOfTwo`, `toStringGeneric`,
//!   `calculateMaximumCharactersRequired`
//! - parsing: `parseInt`, `maxBitsPerCharTable`, and `multiplyAdd`
//!
//! Adapted from:
//! - `Source/JavaScriptCore/runtime/JSBigInt.cpp`
//! - `Source/JavaScriptCore/runtime/JSBigInt.h`
//!
//! at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! ```text
//! Copyright (C) 2017 Caio Lima <ticaiolima@gmail.com>
//! Copyright (C) 2017-2024 Apple Inc. All rights reserved.
//! Copyright (C) 2019-2022 Apple Inc. All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
//! EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
//! IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
//! CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
//! EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
//! PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
//! PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
//! OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
//! OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//!
//! Parts of the implementation below:
//!
//! Copyright 2017-2021 the V8 project authors. All rights reserved.
//! Use of this source code is governed by a BSD-style license that can be
//! found in the LICENSE file.
//!
//! Copyright (c) 2014 the Dart project authors.  Please see the AUTHORS file [1]
//! for details. All rights reserved. Use of this source code is governed by a
//! BSD-style license that can be found in the LICENSE file [2].
//!
//! [1] https://github.com/dart-lang/sdk/blob/master/AUTHORS
//! [2] https://github.com/dart-lang/sdk/blob/master/LICENSE
//!
//! Copyright 2009 The Go Authors. All rights reserved.
//! Use of this source code is governed by a BSD-style
//! license that can be found in the LICENSE file [3].
//!
//! [3] https://golang.org/LICENSE
//! ```
//!
//! The division algorithm follows Knuth, *The Art of Computer Programming*,
//! Volume 2, section 4.3.1, Algorithm D, as used by the original code.

use std::cmp::Ordering;
use std::error::Error;
use std::fmt::{self, Debug, Display, Formatter};
use std::str::FromStr;

/// The number of bits in one limb. `JSBigInt::digitBits` is 64 on a 64-bit
/// register target.
const DIGIT_BITS: usize = u64::BITS as usize;

/// `JSBigInt::maxLengthBits` from `runtime/JSBigInt.h`.
pub const MAX_BIT_LENGTH: usize = 1024 * 1024;

/// `JSBigInt::maxLength`: the maximum number of limbs. Values whose magnitude
/// needs more limbs are rejected instead of allocating without bound.
const MAX_DIGITS: usize = MAX_BIT_LENGTH / DIGIT_BITS;

/// Characters used by `JSBigInt` for every radix. Output is lowercase, as in
/// `toString(radix)`.
const RADIX_DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// `maxBitsPerCharTable` from `runtime/JSBigInt.cpp`: `ceil(log2(radix) * 32)`
/// for radices `0..=36`.
const MAX_BITS_PER_CHAR_TABLE: [u8; 37] = [
    0, 0, 32, 51, 64, 75, 83, 90, 96, // 0..=8
    102, 107, 111, 115, 119, 122, 126, 128, // 9..=16
    131, 134, 136, 139, 141, 143, 145, 147, // 17..=24
    149, 151, 153, 154, 156, 158, 159, 160, // 25..=32
    162, 163, 165, 166, // 33..=36
];

const BITS_PER_CHAR_TABLE_SHIFT: usize = 5;
const BITS_PER_CHAR_TABLE_ROUNDUP: usize = (1 << BITS_PER_CHAR_TABLE_SHIFT) - 1;

/// Errors reported by this module.
///
/// The original code reports parse failures as `SyntaxError`, zero divisors and
/// negative exponents as `RangeError`, and oversized results as an out-of-memory
/// error. This type preserves those distinctions without depending on a VM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BigIntError {
    /// The radix is outside the supported 2..=36 range.
    InvalidRadix(u32),
    /// The input was not a valid BigInt string for the selected radix.
    Syntax,
    /// The divisor was zero.
    DivisionByZero,
    /// The exponent was negative.
    NegativeExponent,
    /// The result would exceed `MAX_BIT_LENGTH` bits (or the input did).
    TooLarge,
}

impl Display for BigIntError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRadix(radix) => write!(formatter, "invalid radix {radix}"),
            Self::Syntax => formatter.write_str("Failed to parse String to BigInt"),
            Self::DivisionByZero => formatter.write_str("0 is an invalid divisor value."),
            Self::NegativeExponent => formatter.write_str("negative exponent is not allowed"),
            Self::TooLarge => {
                formatter.write_str("BigInt generated from this operation is too big")
            }
        }
    }
}

impl Error for BigIntError {}

/// A signed arbitrary-precision integer with `u64` limbs.
///
/// The representation is canonical: `digits` is little-endian, has no trailing
/// zero limbs, and a zero value has an empty `digits` vector and a false sign.
#[derive(Clone, Default, Eq, Hash, PartialEq)]
pub struct BigInt {
    negative: bool,
    digits: Vec<u64>,
}

impl BigInt {
    /// The value `0n`.
    pub fn zero() -> Self {
        Self::default()
    }

    /// Build 2^bits - 1 without allocating an extra limb at the limit.
    pub(crate) fn low_mask(bits: usize) -> Result<Self, BigIntError> {
        if bits > MAX_BIT_LENGTH {
            return Err(BigIntError::TooLarge);
        }
        let mut digits = vec![u64::MAX; bits / DIGIT_BITS];
        let remainder = bits % DIGIT_BITS;
        if remainder != 0 {
            digits.push((1_u64 << remainder) - 1);
        }
        Self::from_magnitude(digits, false)
    }

    /// Creates a value from a signed 64-bit integer.
    pub fn from_i64(value: i64) -> Self {
        Self::from_magnitude(vec![value.unsigned_abs()], value < 0)
            .expect("a 64-bit value fits in one limb")
    }

    /// Creates a value from an unsigned 64-bit integer.
    pub fn from_u64(value: u64) -> Self {
        Self::from_magnitude(vec![value], false).expect("a 64-bit value fits in one limb")
    }

    /// Creates a value from a signed 32-bit integer.
    pub fn from_i32(value: i32) -> Self {
        Self::from_i64(i64::from(value))
    }

    /// Creates a value from an unsigned 32-bit integer.
    pub fn from_u32(value: u32) -> Self {
        Self::from_u64(u64::from(value))
    }

    /// Creates a value from a signed 128-bit integer.
    pub fn from_i128(value: i128) -> Self {
        let magnitude = Self::from_u128(value.unsigned_abs());
        if value < 0 {
            magnitude.neg()
        } else {
            magnitude
        }
    }

    /// Creates a value from an unsigned 128-bit integer.
    pub fn from_u128(value: u128) -> Self {
        let digits = vec![value as u64, (value >> 64) as u64];
        Self::from_magnitude(digits, false).expect("a 128-bit value fits in two limbs")
    }

    /// Returns whether the value is zero.
    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// Returns whether the value has a negative sign. Zero is not negative.
    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// Returns `-1`, `0`, or `1` according to the sign.
    pub fn sign(&self) -> i8 {
        if self.is_zero() {
            0
        } else if self.negative {
            -1
        } else {
            1
        }
    }

    /// Returns the number of bits needed to represent the magnitude. The value
    /// zero reports 1, matching `JSBigInt::bitLength`.
    pub fn bit_length(&self) -> usize {
        match self.digits.last() {
            None => 1,
            Some(last) => self.digits.len() * DIGIT_BITS - last.leading_zeros() as usize,
        }
    }

    /// Returns the absolute value.
    pub fn abs(&self) -> Self {
        Self {
            negative: false,
            digits: self.digits.clone(),
        }
    }

    /// Returns the negation. Negating zero still returns zero.
    pub fn neg(&self) -> Self {
        Self {
            negative: !self.negative && !self.is_zero(),
            digits: self.digits.clone(),
        }
    }

    /// Returns the value as a `u64` when it is non-negative and fits.
    pub fn to_u64(&self) -> Option<u64> {
        if self.negative {
            return None;
        }
        self.magnitude_to_u64()
    }

    /// Returns the value as an `i64` when it fits.
    pub fn to_i64(&self) -> Option<i64> {
        let magnitude = self.magnitude_to_u64()?;
        if self.negative {
            if magnitude == 1_u64 << 63 {
                Some(i64::MIN)
            } else if magnitude <= i64::MAX as u64 {
                Some(-(magnitude as i64))
            } else {
                None
            }
        } else if magnitude <= i64::MAX as u64 {
            Some(magnitude as i64)
        } else {
            None
        }
    }

    /// Converts this BigInt to an IEEE-754 binary64 value using
    /// round-to-nearest, ties-to-even directly from its limbs (`JSBigInt::toNumber`),
    /// avoiding decimal string formatting for out-of-range magnitudes.
    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let bits = self.bit_length();
        if bits > 1024 {
            return if self.negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        if bits <= 53 {
            let value = self.digits[0] as f64;
            return if self.negative { -value } else { value };
        }

        let top_idx = self.digits.len() - 1;
        let top_bits = DIGIT_BITS - self.digits[top_idx].leading_zeros() as usize;
        let (top53, round_bit, sticky) = if self.digits.len() == 1 {
            let shift = bits - 53;
            let d0 = self.digits[0];
            let top53 = d0 >> shift;
            let round_bit = (d0 >> (shift - 1)) & 1 != 0;
            let sticky = (d0 & ((1_u64 << (shift - 1)) - 1)) != 0;
            (top53, round_bit, sticky)
        } else {
            let combined =
                (u128::from(self.digits[top_idx]) << 64) | u128::from(self.digits[top_idx - 1]);
            let combined_shift = (top_bits + DIGIT_BITS) - 53;
            let top53 = (combined >> combined_shift) as u64;
            let round_bit = ((combined >> (combined_shift - 1)) & 1) != 0;
            let low_mask = (1_u128 << (combined_shift - 1)) - 1;
            let sticky =
                (combined & low_mask) != 0 || self.digits[..top_idx - 1].iter().any(|&d| d != 0);
            (top53, round_bit, sticky)
        };

        let round_up = round_bit && (sticky || (top53 & 1) != 0);
        let mut mantissa = top53 + u64::from(round_up);
        let mut exponent = (bits - 1) as i32;
        if mantissa == (1_u64 << 53) {
            mantissa >>= 1;
            exponent += 1;
        }
        if exponent > 1023 {
            return if self.negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        let sign_bit = if self.negative { 1_u64 << 63 } else { 0 };
        let biased_exp = ((exponent + 1023) as u64) << 52;
        let fraction = mantissa & ((1_u64 << 52) - 1);
        f64::from_bits(sign_bit | biased_exp | fraction)
    }

    /// Signed addition.
    pub fn add(&self, other: &Self) -> Result<Self, BigIntError> {
        if self.negative == other.negative {
            let digits = add_magnitude(&self.digits, &other.digits);
            Self::from_magnitude(digits, self.negative)
        } else {
            match compare_magnitude(&self.digits, &other.digits) {
                Ordering::Equal => Ok(Self::zero()),
                Ordering::Greater => {
                    Self::from_magnitude(sub_magnitude(&self.digits, &other.digits), self.negative)
                }
                Ordering::Less => {
                    Self::from_magnitude(sub_magnitude(&other.digits, &self.digits), other.negative)
                }
            }
        }
    }

    /// Signed subtraction.
    pub fn sub(&self, other: &Self) -> Result<Self, BigIntError> {
        self.add(&other.neg())
    }

    /// Signed multiplication.
    pub fn mul(&self, other: &Self) -> Result<Self, BigIntError> {
        if self.is_zero() || other.is_zero() {
            return Ok(Self::zero());
        }
        // Lower bound on product bit length: |a * b| >= 2^(la + lb - 2).
        if self.bit_length() + other.bit_length() - 1 > MAX_BIT_LENGTH {
            return Err(BigIntError::TooLarge);
        }
        let digits = multiply_magnitude(&self.digits, &other.digits);
        Self::from_magnitude(digits, self.negative ^ other.negative)
    }

    /// Truncating division and remainder. The quotient is rounded toward zero
    /// and the remainder has the dividend's sign, matching BigInt division.
    pub fn div_rem(&self, other: &Self) -> Result<(Self, Self), BigIntError> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (quotient, remainder) = div_rem_magnitude(&self.digits, &other.digits);
        let quotient = Self::from_magnitude(quotient, self.negative ^ other.negative)?;
        let remainder = Self::from_magnitude(remainder, self.negative)?;
        Ok((quotient, remainder))
    }

    /// Truncating division.
    pub fn div(&self, other: &Self) -> Result<Self, BigIntError> {
        self.div_rem(other).map(|(quotient, _)| quotient)
    }

    /// Remainder with the dividend's sign.
    pub fn rem(&self, other: &Self) -> Result<Self, BigIntError> {
        self.div_rem(other).map(|(_, remainder)| remainder)
    }

    /// Raises this value to a non-negative integer exponent by squaring.
    ///
    /// The original API accepts a BigInt exponent and rejects negative
    /// exponents with a `RangeError`; this method takes the non-negative
    /// magnitude after that check.
    pub fn pow(&self, mut exponent: u64) -> Result<Self, BigIntError> {
        if exponent == 0 {
            return Ok(Self::from_u64(1));
        }
        if self.is_zero() {
            return Ok(Self::zero());
        }
        if self.digits.as_slice() == [1] {
            return Ok(Self::from_i64(if self.negative && exponent & 1 == 1 {
                -1
            } else {
                1
            }));
        }
        let min_step_bits = (self.bit_length() - 1) as u64;
        if exponent > (MAX_BIT_LENGTH - 1) as u64 / min_step_bits {
            return Err(BigIntError::TooLarge);
        }
        if self.digits.as_slice() == [2] {
            let unit = Self::from_i64(if self.negative && exponent & 1 == 1 {
                -1
            } else {
                1
            });
            return unit.shl(exponent);
        }
        let mut result = Self::from_u64(1);
        let mut base = self.clone();
        while exponent > 0 {
            if exponent & 1 == 1 {
                result = result.mul(&base)?;
            }
            exponent >>= 1;
            if exponent > 0 {
                base = base.mul(&base)?;
            }
        }
        Ok(result)
    }

    /// Raises this value to a BigInt exponent, rejecting negative exponents
    /// with `NegativeExponent` as BigInt exponentiation does.
    pub fn pow_bigint(&self, exponent: &Self) -> Result<Self, BigIntError> {
        if exponent.negative {
            return Err(BigIntError::NegativeExponent);
        }
        if exponent.is_zero() {
            return Ok(Self::from_u64(1));
        }
        if self.is_zero() {
            return Ok(Self::zero());
        }
        if self.digits.as_slice() == [1] {
            if !self.negative {
                return Ok(Self::from_u64(1));
            }
            let odd = exponent.digits.first().is_some_and(|digit| digit & 1 == 1);
            return Ok(Self::from_i64(if odd { -1 } else { 1 }));
        }
        let exponent = exponent.to_u64().ok_or(BigIntError::TooLarge)?;
        self.pow(exponent)
    }

    /// Left shift by `bits`, preserving the sign.
    pub fn shl(&self, bits: u64) -> Result<Self, BigIntError> {
        if self.is_zero() || bits == 0 {
            return Ok(self.clone());
        }
        if bits > (MAX_BIT_LENGTH - self.bit_length()) as u64 {
            return Err(BigIntError::TooLarge);
        }
        let bits = usize::try_from(bits).map_err(|_| BigIntError::TooLarge)?;
        let digit_shift = bits / DIGIT_BITS;
        let bit_shift = bits % DIGIT_BITS;
        let last = self
            .digits
            .last()
            .expect("a non-zero value has at least one limb");
        let grow = usize::from(bit_shift != 0 && last >> (DIGIT_BITS - bit_shift) != 0);
        let length = self.digits.len() + digit_shift + grow;
        if length > MAX_DIGITS {
            return Err(BigIntError::TooLarge);
        }

        let mut digits = vec![0; length];
        if bit_shift == 0 {
            digits[digit_shift..digit_shift + self.digits.len()].copy_from_slice(&self.digits);
        } else {
            let mut carry = 0;
            for (index, &digit) in self.digits.iter().enumerate() {
                digits[index + digit_shift] = (digit << bit_shift) | carry;
                carry = digit >> (DIGIT_BITS - bit_shift);
            }
            if grow != 0 {
                digits[length - 1] = carry;
            } else {
                debug_assert_eq!(carry, 0);
            }
        }
        Self::from_magnitude(digits, self.negative)
    }

    /// Arithmetic right shift by `bits`. Negative values round down, so
    /// `-5n >> 1n` is `-3n`.
    pub fn shr(&self, bits: u64) -> Result<Self, BigIntError> {
        if self.is_zero() || bits == 0 {
            return Ok(self.clone());
        }
        if bits > MAX_BIT_LENGTH as u64 {
            return Ok(Self::from_i64(if self.negative { -1 } else { 0 }));
        }
        let bits = bits as usize;
        let digit_shift = bits / DIGIT_BITS;
        let bit_shift = bits % DIGIT_BITS;
        if digit_shift >= self.digits.len() {
            return Ok(Self::from_i64(if self.negative { -1 } else { 0 }));
        }

        let discarded = self.negative && {
            let mut any = false;
            if bit_shift != 0 {
                let mask = (1_u64 << bit_shift) - 1;
                any = self.digits[digit_shift] & mask != 0;
            }
            if !any {
                any = self.digits[..digit_shift].iter().any(|&digit| digit != 0);
            }
            any
        };

        let remaining = self.digits.len() - digit_shift;
        let mut digits = vec![0; remaining];
        if bit_shift == 0 {
            digits.copy_from_slice(&self.digits[digit_shift..]);
        } else {
            let mut carry = self.digits[digit_shift] >> bit_shift;
            for (slot, &digit) in digits
                .iter_mut()
                .take(remaining - 1)
                .zip(&self.digits[digit_shift + 1..])
            {
                *slot = (digit << (DIGIT_BITS - bit_shift)) | carry;
                carry = digit >> bit_shift;
            }
            digits[remaining - 1] = carry;
        }
        if discarded {
            digits = add_one_magnitude(&digits);
        }
        Self::from_magnitude(digits, self.negative)
    }

    /// Bitwise AND with two's-complement semantics.
    pub fn bitand(&self, other: &Self) -> Result<Self, BigIntError> {
        match (self.negative, other.negative) {
            (false, false) => {
                Self::from_magnitude(and_magnitude(&self.digits, &other.digits), false)
            }
            (true, true) => {
                // (-x) & (-y) == -(((x-1) | (y-1)) + 1)
                let x = sub_one_magnitude(&self.digits);
                let y = sub_one_magnitude(&other.digits);
                let mut result = or_magnitude(&x, &y);
                result = add_one_magnitude(&result);
                Self::from_magnitude(result, true)
            }
            (false, true) => {
                // x & (-y) == x & ~(y-1)
                let y = sub_one_magnitude(&other.digits);
                Self::from_magnitude(and_not_magnitude(&self.digits, &y), false)
            }
            (true, false) => {
                // x & (-y) for a negative x and positive y is y & ~(x-1).
                let x = sub_one_magnitude(&self.digits);
                Self::from_magnitude(and_not_magnitude(&other.digits, &x), false)
            }
        }
    }

    /// Bitwise OR with two's-complement semantics.
    pub fn bitor(&self, other: &Self) -> Result<Self, BigIntError> {
        match (self.negative, other.negative) {
            (false, false) => {
                Self::from_magnitude(or_magnitude(&self.digits, &other.digits), false)
            }
            (true, true) => {
                // (-x) | (-y) == -(((x-1) & (y-1)) + 1)
                let x = sub_one_magnitude(&self.digits);
                let y = sub_one_magnitude(&other.digits);
                let mut result = and_magnitude(&x, &y);
                result = add_one_magnitude(&result);
                Self::from_magnitude(result, true)
            }
            _ => {
                let (positive, negative) = if self.negative {
                    (other, self)
                } else {
                    (self, other)
                };
                // x | (-y) == -(((y-1) & ~x) + 1)
                let minus_one = sub_one_magnitude(&negative.digits);
                let mut result = and_not_magnitude(&minus_one, &positive.digits);
                result = add_one_magnitude(&result);
                Self::from_magnitude(result, true)
            }
        }
    }

    /// Bitwise XOR with two's-complement semantics.
    pub fn bitxor(&self, other: &Self) -> Result<Self, BigIntError> {
        match (self.negative, other.negative) {
            (false, false) => {
                Self::from_magnitude(xor_magnitude(&self.digits, &other.digits), false)
            }
            (true, true) => {
                // (-x) ^ (-y) == (x-1) ^ (y-1)
                let x = sub_one_magnitude(&self.digits);
                let y = sub_one_magnitude(&other.digits);
                Self::from_magnitude(xor_magnitude(&x, &y), false)
            }
            _ => {
                let (positive, negative) = if self.negative {
                    (other, self)
                } else {
                    (self, other)
                };
                // x ^ (-y) == -((x ^ (y-1)) + 1)
                let minus_one = sub_one_magnitude(&negative.digits);
                let mut result = xor_magnitude(&positive.digits, &minus_one);
                result = add_one_magnitude(&result);
                Self::from_magnitude(result, true)
            }
        }
    }

    /// Bitwise NOT with two's-complement semantics.
    pub fn bitnot(&self) -> Result<Self, BigIntError> {
        if self.negative {
            // ~(-x) == x-1
            Self::from_magnitude(sub_one_magnitude(&self.digits), false)
        } else {
            // ~x == -(x+1)
            Self::from_magnitude(add_one_magnitude(&self.digits), true)
        }
    }

    /// Parses a string with the `BigInt(value)` / `StringToBigInt` rules:
    /// ECMAScript whitespace around the text, an optional sign, and the
    /// `0b`, `0o`, and `0x` prefixes. An empty or whitespace-only string is
    /// zero. A prefix cannot be preceded by a sign.
    pub fn parse(text: &str) -> Result<Self, BigIntError> {
        let text = text.trim_matches(is_js_whitespace);
        parse_trimmed_ascii(text.as_bytes())
    }

    /// Parses Latin-1 (`u8`) code units with the `StringToBigInt` rules.
    pub fn parse_latin1(units: &[u8]) -> Result<Self, BigIntError> {
        parse_units(units)
    }

    /// Parses UTF-16 (`u16`) code units with the `StringToBigInt` rules.
    /// Any lone surrogate or non-ASCII non-whitespace code unit fails with `Syntax`.
    pub fn parse_utf16(units: &[u16]) -> Result<Self, BigIntError> {
        parse_units(units)
    }

    /// Parses digits in `radix`, accepting an optional leading `+` or `-` and
    /// no whitespace or prefix.
    pub fn from_str_radix(text: &str, radix: u32) -> Result<Self, BigIntError> {
        if !(2..=36).contains(&radix) {
            return Err(BigIntError::InvalidRadix(radix));
        }
        let (negative, digits) = if let Some(rest) = text.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = text.strip_prefix('+') {
            (false, rest)
        } else {
            (false, text)
        };
        if digits.is_empty() {
            return Err(BigIntError::Syntax);
        }
        parse_digits(digits, radix, negative)
    }

    /// Formats the value in `radix`, using a leading `-` for negative values
    /// and lowercase letters for digits above nine.
    pub fn to_string_radix(&self, radix: u32) -> Result<String, BigIntError> {
        if !(2..=36).contains(&radix) {
            return Err(BigIntError::InvalidRadix(radix));
        }
        Ok(self.format_radix(radix))
    }

    fn magnitude_to_u64(&self) -> Option<u64> {
        match self.digits.as_slice() {
            [] => Some(0),
            [digit] => Some(*digit),
            _ => None,
        }
    }

    fn format_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".to_owned();
        }
        if radix.is_power_of_two() {
            return self.format_power_of_two(radix);
        }
        self.format_radix_generic(radix)
    }

    /// O(limbs) formatting for power-of-two radices (2, 4, 8, 16, 32), adapted
    /// from `JSBigInt::toStringBasePowerOfTwo`.
    fn format_power_of_two(&self, radix: u32) -> String {
        debug_assert!(radix.is_power_of_two() && (2..=32).contains(&radix));
        debug_assert!(!self.is_zero());

        let bits_per_char = radix.trailing_zeros();
        let char_mask = u64::from(radix - 1);
        let msd = *self.digits.last().expect("a non-zero value has a top limb");
        let bit_length = self.digits.len() * DIGIT_BITS - msd.leading_zeros() as usize;
        let chars_required =
            bit_length.div_ceil(bits_per_char as usize) + usize::from(self.negative);
        let mut output = vec![0_u8; chars_required];
        let mut pos = chars_required;
        let mut carry = 0_u64;
        let mut available_bits = 0_u32;

        for &limb in &self.digits[..self.digits.len() - 1] {
            let current = (carry | (limb << available_bits)) & char_mask;
            pos -= 1;
            output[pos] = RADIX_DIGITS[current as usize];
            let consumed_bits = bits_per_char - available_bits;
            carry = limb >> consumed_bits;
            available_bits = DIGIT_BITS as u32 - consumed_bits;
            while available_bits >= bits_per_char {
                pos -= 1;
                output[pos] = RADIX_DIGITS[(carry & char_mask) as usize];
                carry >>= bits_per_char;
                available_bits -= bits_per_char;
            }
        }

        let current = (carry | (msd << available_bits)) & char_mask;
        pos -= 1;
        output[pos] = RADIX_DIGITS[current as usize];
        carry = msd >> (bits_per_char - available_bits);
        while carry != 0 {
            pos -= 1;
            output[pos] = RADIX_DIGITS[(carry & char_mask) as usize];
            carry >>= bits_per_char;
        }

        if self.negative {
            pos -= 1;
            output[pos] = b'-';
        }
        debug_assert_eq!(pos, 0);
        String::from_utf8(output).expect("radix digits and '-' are ASCII")
    }

    fn format_radix_generic(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".to_owned();
        }

        let radix_u64 = u64::from(radix);
        let (chunk_base, chunk_chars) = largest_power(radix);
        let mut rest = self.digits.clone();
        let mut output = Vec::new();

        while rest.len() > 1 {
            let (quotient, remainder) = divide_single(&rest, chunk_base);
            let mut chunk = remainder;
            for _ in 0..chunk_chars {
                output.push(RADIX_DIGITS[(chunk % radix_u64) as usize]);
                chunk /= radix_u64;
            }
            rest = quotient;
        }

        let mut last = *rest.first().expect("a non-zero value has a top limb");
        loop {
            output.push(RADIX_DIGITS[(last % radix_u64) as usize]);
            last /= radix_u64;
            if last == 0 {
                break;
            }
        }

        while output.len() > 1 && output.last() == Some(&b'0') {
            output.pop();
        }
        if self.negative {
            output.push(b'-');
        }
        output.reverse();
        String::from_utf8(output).expect("radix digits and '-' are ASCII")
    }

    fn from_magnitude(mut digits: Vec<u64>, negative: bool) -> Result<Self, BigIntError> {
        normalize(&mut digits);
        if digits.len() > MAX_DIGITS {
            return Err(BigIntError::TooLarge);
        }
        Ok(Self {
            negative: negative && !digits.is_empty(),
            digits,
        })
    }
}

impl Debug for BigInt {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "BigInt({self})")
    }
}

impl Display for BigInt {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.format_radix(10))
    }
}

impl FromStr for BigInt {
    type Err = BigIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::from_str_radix(text, 10)
    }
}

impl From<i64> for BigInt {
    fn from(value: i64) -> Self {
        Self::from_i64(value)
    }
}

impl From<u64> for BigInt {
    fn from(value: u64) -> Self {
        Self::from_u64(value)
    }
}

impl From<i32> for BigInt {
    fn from(value: i32) -> Self {
        Self::from_i32(value)
    }
}

impl From<u32> for BigInt {
    fn from(value: u32) -> Self {
        Self::from_u32(value)
    }
}

impl From<i128> for BigInt {
    fn from(value: i128) -> Self {
        Self::from_i128(value)
    }
}

impl From<u128> for BigInt {
    fn from(value: u128) -> Self {
        Self::from_u128(value)
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, false) => compare_magnitude(&self.digits, &other.digits),
            (true, true) => compare_magnitude(&other.digits, &self.digits),
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn normalize(digits: &mut Vec<u64>) {
    while digits.last() == Some(&0) {
        digits.pop();
    }
}

fn compare_magnitude(left: &[u64], right: &[u64]) -> Ordering {
    if left.len() != right.len() {
        return left.len().cmp(&right.len());
    }
    for (left_digit, right_digit) in left.iter().zip(right).rev() {
        if left_digit != right_digit {
            return left_digit.cmp(right_digit);
        }
    }
    Ordering::Equal
}

fn add_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    let (longer, shorter) = if left.len() >= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    let mut result = Vec::with_capacity(longer.len() + 1);
    let mut carry = 0;
    for (index, &digit) in longer.iter().enumerate() {
        let other = shorter.get(index).copied().unwrap_or(0);
        let (partial, carry_a) = digit.overflowing_add(other);
        let (sum, carry_b) = partial.overflowing_add(carry);
        result.push(sum);
        carry = u64::from(carry_a) + u64::from(carry_b);
    }
    if carry != 0 {
        result.push(carry);
    }
    result
}

fn sub_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    debug_assert!(compare_magnitude(left, right) != Ordering::Less);
    let mut result = Vec::with_capacity(left.len());
    let mut borrow = 0;
    for (index, &digit) in left.iter().enumerate() {
        let other = right.get(index).copied().unwrap_or(0);
        let (partial, borrow_a) = digit.overflowing_sub(other);
        let (difference, borrow_b) = partial.overflowing_sub(borrow);
        result.push(difference);
        borrow = u64::from(borrow_a) + u64::from(borrow_b);
    }
    debug_assert_eq!(borrow, 0);
    normalize(&mut result);
    result
}

fn add_one_magnitude(digits: &[u64]) -> Vec<u64> {
    let mut result = Vec::with_capacity(digits.len() + 1);
    let mut carry = 1;
    for &digit in digits {
        let (sum, overflow) = digit.overflowing_add(carry);
        result.push(sum);
        carry = u64::from(overflow);
    }
    if carry != 0 {
        result.push(carry);
    }
    normalize(&mut result);
    result
}

fn sub_one_magnitude(digits: &[u64]) -> Vec<u64> {
    debug_assert!(!digits.is_empty());
    let mut result = Vec::with_capacity(digits.len());
    let mut borrow = 1;
    for &digit in digits {
        let (difference, underflow) = digit.overflowing_sub(borrow);
        result.push(difference);
        borrow = u64::from(underflow);
    }
    debug_assert_eq!(borrow, 0);
    normalize(&mut result);
    result
}

fn and_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    let length = left.len().min(right.len());
    let mut result: Vec<u64> = (0..length)
        .map(|index| left[index] & right[index])
        .collect();
    normalize(&mut result);
    result
}

fn or_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    let length = left.len().max(right.len());
    let mut result: Vec<u64> = (0..length)
        .map(|index| {
            let lhs = left.get(index).copied().unwrap_or(0);
            let rhs = right.get(index).copied().unwrap_or(0);
            lhs | rhs
        })
        .collect();
    normalize(&mut result);
    result
}

fn xor_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    let length = left.len().max(right.len());
    let mut result: Vec<u64> = (0..length)
        .map(|index| {
            let lhs = left.get(index).copied().unwrap_or(0);
            let rhs = right.get(index).copied().unwrap_or(0);
            lhs ^ rhs
        })
        .collect();
    normalize(&mut result);
    result
}

fn and_not_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    let mut result: Vec<u64> = left
        .iter()
        .enumerate()
        .map(|(index, &digit)| digit & !right.get(index).copied().unwrap_or(0))
        .collect();
    normalize(&mut result);
    result
}

fn multiply_magnitude(left: &[u64], right: &[u64]) -> Vec<u64> {
    if left.is_empty() || right.is_empty() {
        return Vec::new();
    }

    let mut result = vec![0; left.len() + right.len() + 1];
    for (left_index, &left_digit) in left.iter().enumerate() {
        if left_digit == 0 {
            continue;
        }
        let mut carry = 0_u128;
        for (right_index, &right_digit) in right.iter().enumerate() {
            let index = left_index + right_index;
            let product = u128::from(left_digit) * u128::from(right_digit)
                + u128::from(result[index])
                + carry;
            result[index] = product as u64;
            carry = product >> 64;
        }
        let mut index = left_index + right.len();
        while carry != 0 {
            let sum = u128::from(result[index]) + carry;
            result[index] = sum as u64;
            carry = sum >> 64;
            index += 1;
        }
    }
    normalize(&mut result);
    result
}

fn divide_single(dividend: &[u64], divisor: u64) -> (Vec<u64>, u64) {
    debug_assert_ne!(divisor, 0);
    let mut quotient = vec![0; dividend.len()];
    let mut remainder = 0_u64;
    for index in (0..dividend.len()).rev() {
        let current = (u128::from(remainder) << 64) | u128::from(dividend[index]);
        quotient[index] = (current / u128::from(divisor)) as u64;
        remainder = (current % u128::from(divisor)) as u64;
    }
    normalize(&mut quotient);
    (quotient, remainder)
}

fn div_rem_magnitude(dividend: &[u64], divisor: &[u64]) -> (Vec<u64>, Vec<u64>) {
    debug_assert!(!divisor.is_empty());
    match compare_magnitude(dividend, divisor) {
        Ordering::Less => return (Vec::new(), dividend.to_vec()),
        Ordering::Equal => return (vec![1], Vec::new()),
        Ordering::Greater => {}
    }
    if divisor.len() == 1 {
        let (quotient, remainder) = divide_single(dividend, divisor[0]);
        return (
            quotient,
            if remainder == 0 {
                Vec::new()
            } else {
                vec![remainder]
            },
        );
    }

    // Knuth, Volume 2, section 4.3.1, Algorithm D.
    let divisor_length = divisor.len();
    let quotient_length = dividend.len() - divisor_length + 1;
    let shift = divisor[divisor_length - 1].leading_zeros();
    let normalized_divisor = shift_left(divisor, shift);
    let mut normalized_dividend = shift_left(dividend, shift);
    normalized_dividend.resize(dividend.len() + 1, 0);

    let mut quotient = vec![0; quotient_length];
    let top_divisor = normalized_divisor[divisor_length - 1];
    let next_divisor = normalized_divisor[divisor_length - 2];

    for j in (0..quotient_length).rev() {
        let top_dividend = normalized_dividend[j + divisor_length];
        let mut quotient_digit = u64::MAX;
        if top_dividend != top_divisor {
            let numerator = (u128::from(top_dividend) << 64)
                | u128::from(normalized_dividend[j + divisor_length - 1]);
            let denominator = u128::from(top_divisor);
            quotient_digit = (numerator / denominator) as u64;
            let mut remainder_estimate = (numerator % denominator) as u64;

            let next_dividend = normalized_dividend[j + divisor_length - 2];
            while product_greater_than(
                quotient_digit,
                next_divisor,
                remainder_estimate,
                next_dividend,
            ) {
                quotient_digit -= 1;
                let previous = remainder_estimate;
                remainder_estimate = remainder_estimate.wrapping_add(top_divisor);
                if remainder_estimate < previous {
                    break;
                }
            }
        }

        let mut carry = 0_u64;
        let mut borrow = 0_u64;
        for index in 0..divisor_length {
            let product = u128::from(quotient_digit) * u128::from(normalized_divisor[index])
                + u128::from(carry);
            let low = product as u64;
            carry = (product >> 64) as u64;

            let (partial, borrow_a) = normalized_dividend[j + index].overflowing_sub(low);
            let (difference, borrow_b) = partial.overflowing_sub(borrow);
            normalized_dividend[j + index] = difference;
            borrow = u64::from(borrow_a) + u64::from(borrow_b);
            debug_assert!(borrow <= 1);
        }

        let (partial, borrow_a) = normalized_dividend[j + divisor_length].overflowing_sub(carry);
        let (difference, borrow_b) = partial.overflowing_sub(borrow);
        normalized_dividend[j + divisor_length] = difference;
        let negative = borrow_a || borrow_b;

        if negative {
            quotient_digit -= 1;
            let mut add_carry = 0_u64;
            for index in 0..divisor_length {
                let (partial, carry_a) =
                    normalized_dividend[j + index].overflowing_add(normalized_divisor[index]);
                let (sum, carry_b) = partial.overflowing_add(add_carry);
                normalized_dividend[j + index] = sum;
                add_carry = u64::from(carry_a) + u64::from(carry_b);
            }
            normalized_dividend[j + divisor_length] =
                normalized_dividend[j + divisor_length].wrapping_add(add_carry);
        }

        quotient[j] = quotient_digit;
    }

    let mut remainder = if shift == 0 {
        normalized_dividend[..divisor_length].to_vec()
    } else {
        let mut result = vec![0; divisor_length];
        for index in 0..divisor_length - 1 {
            result[index] = (normalized_dividend[index] >> shift)
                | (normalized_dividend[index + 1] << (64 - shift));
        }
        result[divisor_length - 1] = normalized_dividend[divisor_length - 1] >> shift;
        result
    };
    normalize(&mut quotient);
    normalize(&mut remainder);
    (quotient, remainder)
}

fn shift_left(digits: &[u64], shift: u32) -> Vec<u64> {
    if shift == 0 {
        return digits.to_vec();
    }
    let mut result = vec![0; digits.len() + 1];
    let mut carry = 0;
    for (index, &digit) in digits.iter().enumerate() {
        result[index] = (digit << shift) | carry;
        carry = digit >> (64 - shift);
    }
    result[digits.len()] = carry;
    normalize(&mut result);
    result
}

fn product_greater_than(factor1: u64, factor2: u64, high: u64, low: u64) -> bool {
    let product = u128::from(factor1) * u128::from(factor2);
    let other = (u128::from(high) << 64) | u128::from(low);
    product > other
}

fn largest_power(radix: u32) -> (u64, u32) {
    let radix = u64::from(radix);
    let mut base = 1_u64;
    let mut exponent = 0_u32;
    while let Some(next) = base.checked_mul(radix) {
        base = next;
        exponent += 1;
    }
    (base, exponent)
}

fn mul_add_small(digits: &mut Vec<u64>, factor: u64, addend: u64) -> Result<(), BigIntError> {
    let mut carry = u128::from(addend);
    for digit in digits.iter_mut() {
        let product = u128::from(*digit) * u128::from(factor) + carry;
        *digit = product as u64;
        carry = product >> 64;
    }
    if carry != 0 {
        digits.push(carry as u64);
    }
    if digits.len() > MAX_DIGITS {
        return Err(BigIntError::TooLarge);
    }
    Ok(())
}

fn parse_trimmed_ascii(bytes: &[u8]) -> Result<BigInt, BigIntError> {
    if bytes.is_empty() {
        return Ok(BigInt::zero());
    }
    if bytes.len() >= 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'b' | b'B' => Some(2),
            b'o' | b'O' => Some(8),
            b'x' | b'X' => Some(16),
            _ => None,
        };
        if let Some(radix) = radix {
            return parse_digit_units(&bytes[2..], radix, false);
        }
    }
    let (negative, digits) = match bytes {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bytes),
    };
    if digits.is_empty() {
        return Err(BigIntError::Syntax);
    }
    parse_digit_units(digits, 10, negative)
}

fn parse_units<T: Copy + Into<u16>>(units: &[T]) -> Result<BigInt, BigIntError> {
    let mut start = 0;
    let mut end = units.len();
    while start < end && is_js_whitespace_unit(units[start].into()) {
        start += 1;
    }
    while end > start && is_js_whitespace_unit(units[end - 1].into()) {
        end -= 1;
    }
    let slice = &units[start..end];
    if slice.is_empty() {
        return Ok(BigInt::zero());
    }
    if slice.len() >= 2 && slice[0].into() == u16::from(b'0') {
        let radix = match slice[1].into() {
            0x62 | 0x42 => Some(2),
            0x6f | 0x4f => Some(8),
            0x78 | 0x58 => Some(16),
            _ => None,
        };
        if let Some(radix) = radix {
            return parse_digit_units(&slice[2..], radix, false);
        }
    }
    let (negative, digits) = match slice[0].into() {
        0x2d => (true, &slice[1..]),
        0x2b => (false, &slice[1..]),
        _ => (false, slice),
    };
    if digits.is_empty() {
        return Err(BigIntError::Syntax);
    }
    parse_digit_units(digits, 10, negative)
}

fn parse_digits(text: &str, radix: u32, negative: bool) -> Result<BigInt, BigIntError> {
    parse_digit_units(text.as_bytes(), radix, negative)
}

fn compute_parsed_length(radix: u32, char_count: usize) -> Option<usize> {
    let bits_per_char = usize::from(MAX_BITS_PER_CHAR_TABLE[radix as usize]);
    let bits_min = char_count
        .checked_mul(bits_per_char)?
        .checked_add(BITS_PER_CHAR_TABLE_ROUNDUP)?
        >> BITS_PER_CHAR_TABLE_SHIFT;
    let limbs = bits_min.div_ceil(DIGIT_BITS);
    (limbs <= MAX_DIGITS).then_some(limbs)
}

fn initial_chunk_limit(radix: u32) -> usize {
    match radix {
        2 => 30,
        8 => 10,
        10 => 9,
        16 => 7,
        _ => 1,
    }
}

fn decode_digit_unit<T: Copy + Into<u16>>(unit: T, radix: u32) -> Result<u32, BigIntError> {
    let byte = u8::try_from(unit.into()).map_err(|_| BigIntError::Syntax)?;
    let digit = digit_value(byte).ok_or(BigIntError::Syntax)?;
    if digit >= radix {
        return Err(BigIntError::Syntax);
    }
    Ok(digit)
}

fn parse_power_of_two_units<T: Copy + Into<u16>>(
    units: &[T],
    radix: u32,
    negative: bool,
) -> Result<BigInt, BigIntError> {
    let bits_per_char = radix.trailing_zeros() as usize;
    let mut digits = Vec::with_capacity((units.len() * bits_per_char).div_ceil(DIGIT_BITS));
    let mut current = 0_u64;
    let mut bit_offset = 0_usize;
    for &unit in units.iter().rev() {
        let d = u64::from(decode_digit_unit(unit, radix)?);
        current |= d << bit_offset;
        bit_offset += bits_per_char;
        if bit_offset >= DIGIT_BITS {
            digits.push(current);
            bit_offset -= DIGIT_BITS;
            current = if bit_offset == 0 {
                0
            } else {
                d >> (bits_per_char - bit_offset)
            };
        }
    }
    if current != 0 {
        digits.push(current);
    }
    BigInt::from_magnitude(digits, negative)
}

fn parse_digit_units<T: Copy + Into<u16>>(
    units: &[T],
    radix: u32,
    negative: bool,
) -> Result<BigInt, BigIntError> {
    if units.is_empty() {
        return Err(BigIntError::Syntax);
    }

    let mut start = 0;
    while start < units.len() && units[start].into() == u16::from(b'0') {
        start += 1;
    }
    let trimmed = &units[start..];
    if trimmed.is_empty() {
        return Ok(BigInt::zero());
    }

    // Match `JSBigInt::parseInt`: validate the leading small chunk before
    // enforcing the O(1) parsed-length bound so syntax errors at the start
    // take precedence over `TooLarge`, while oversized inputs fail in O(1).
    let head = initial_chunk_limit(radix).min(trimmed.len());
    for &unit in &trimmed[..head] {
        decode_digit_unit(unit, radix)?;
    }
    let Some(estimated_limbs) = compute_parsed_length(radix, trimmed.len()) else {
        return Err(BigIntError::TooLarge);
    };

    if radix.is_power_of_two() {
        return parse_power_of_two_units(trimmed, radix, negative);
    }

    let radix_u64 = u64::from(radix);
    let (chunk_base, chunk_chars) = largest_power(radix);
    let chunk_chars = chunk_chars as usize;
    let mut digits = Vec::with_capacity(estimated_limbs);
    let mut cursor = 0;

    while cursor < trimmed.len() {
        let end = (cursor + chunk_chars).min(trimmed.len());
        let mut value = 0_u64;
        let mut base = 1_u64;
        for &unit in &trimmed[cursor..end] {
            let digit = decode_digit_unit(unit, radix)?;
            value = value * radix_u64 + u64::from(digit);
            base *= radix_u64;
            debug_assert!(base <= chunk_base);
        }
        mul_add_small(&mut digits, base, value)?;
        cursor = end;
    }

    BigInt::from_magnitude(digits, negative)
}

fn digit_value(byte: u8) -> Option<u32> {
    match byte {
        b'0'..=b'9' => Some(u32::from(byte - b'0')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 10),
        b'A'..=b'Z' => Some(u32::from(byte - b'A') + 10),
        _ => None,
    }
}

fn is_js_whitespace(character: char) -> bool {
    u16::try_from(u32::from(character)).is_ok_and(is_js_whitespace_unit)
}

fn is_js_whitespace_unit(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000d
            | 0x0020
            | 0x00a0
            | 0x1680
            | 0x2000..=0x200a
            | 0x2028
            | 0x2029
            | 0x202f
            | 0x205f
            | 0x3000
            | 0xfeff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> BigInt {
        BigInt::parse(text).expect("test input should parse")
    }

    fn limbs(digits: &[u64], negative: bool) -> BigInt {
        BigInt::from_magnitude(digits.to_vec(), negative).expect("test limbs should fit")
    }

    fn bit_at(value: &BigInt, index: usize) -> bool {
        value
            .digits
            .get(index / DIGIT_BITS)
            .is_some_and(|digit| (digit >> (index % DIGIT_BITS)) & 1 != 0)
    }

    fn reference_div_rem(dividend: &BigInt, divisor: &BigInt) -> (BigInt, BigInt) {
        let mut quotient = BigInt::zero();
        let mut remainder = BigInt::zero();
        for bit in (0..dividend.bit_length()).rev() {
            remainder = remainder.shl(1).expect("reference shift");
            if bit_at(dividend, bit) {
                remainder = remainder
                    .add(&BigInt::from_u64(1))
                    .expect("reference increment");
            }
            if remainder.cmp(divisor) != Ordering::Less {
                remainder = remainder.sub(divisor).expect("reference subtraction");
                let one = BigInt::from_u64(1).shl(bit as u64).expect("reference bit");
                quotient = quotient.bitor(&one).expect("reference quotient update");
            }
        }
        (quotient, remainder)
    }

    fn next_random(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *state
    }

    #[test]
    fn zero_is_canonical() {
        assert!(BigInt::zero().is_zero());
        assert_eq!(BigInt::zero().sign(), 0);
        assert!(!BigInt::zero().is_negative());
        assert_eq!(value("-0"), BigInt::zero());
        assert_eq!(value("+0"), BigInt::zero());
        assert_eq!(value("000000"), BigInt::zero());
        assert_eq!(BigInt::parse("-0x0"), Err(BigIntError::Syntax));
        assert_eq!(BigInt::from_i64(0), BigInt::zero());
        assert_eq!(BigInt::zero().to_string(), "0");
        assert_eq!(BigInt::zero().bit_length(), 1);
    }

    #[test]
    fn signs_and_formatting() {
        assert_eq!(value("-1").to_string(), "-1");
        assert_eq!(value("+1").to_string(), "1");
        assert_eq!(
            value("-12345678901234567890").to_string(),
            "-12345678901234567890"
        );
        assert_eq!(value("255").to_string_radix(16).unwrap(), "ff");
        assert_eq!(value("-255").to_string_radix(16).unwrap(), "-ff");
        assert_eq!(value("255").to_string_radix(2).unwrap(), "11111111");
        assert_eq!(value("255").to_string_radix(8).unwrap(), "377");
        assert_eq!(value("35").to_string_radix(36).unwrap(), "z");
        assert_eq!(
            value("18446744073709551615").to_string(),
            "18446744073709551615"
        );
    }

    #[test]
    fn carries_and_borrows_cross_limbs() {
        let max_limb = BigInt::from_u64(u64::MAX);
        let one = BigInt::from_u64(1);
        let two_to_64 = value("18446744073709551616");

        assert_eq!(max_limb.add(&one).unwrap(), two_to_64);
        assert_eq!(two_to_64.sub(&one).unwrap(), max_limb);
        assert_eq!(
            max_limb.add(&max_limb).unwrap(),
            value("36893488147419103230")
        );

        let max_128 = value("340282366920938463463374607431768211455");
        assert_eq!(
            max_128.add(&one).unwrap(),
            value("340282366920938463463374607431768211456")
        );
        assert_eq!(max_128.add(&one).unwrap().sub(&one).unwrap(), max_128);

        let carry_chain = value("340282366920938463463374607431768211455")
            .add(&value("340282366920938463463374607431768211455"))
            .unwrap();
        assert_eq!(
            carry_chain,
            value("680564733841876926926749214863536422910")
        );

        let borrow_chain = value("340282366920938463463374607431768211456")
            .sub(&one)
            .unwrap();
        assert_eq!(borrow_chain, max_128);
    }

    #[test]
    fn signed_add_and_subtract_match_i64() {
        let values = -100_i64..=100;
        for left in values.clone() {
            for right in values.clone() {
                let left_big = BigInt::from_i64(left);
                let right_big = BigInt::from_i64(right);
                let sum = left_big.add(&right_big).unwrap();
                let difference = left_big.sub(&right_big).unwrap();
                assert_eq!(sum.to_string(), (left + right).to_string());
                assert_eq!(difference.to_string(), (left - right).to_string());
            }
        }

        assert_eq!(
            BigInt::from_i64(i64::MAX)
                .add(&BigInt::from_i64(1))
                .unwrap()
                .to_string(),
            "9223372036854775808"
        );
        assert_eq!(
            BigInt::from_i64(i64::MIN)
                .sub(&BigInt::from_i64(1))
                .unwrap()
                .to_string(),
            "-9223372036854775809"
        );
    }

    #[test]
    fn multiplication_matches_i128_and_handles_signs() {
        let values = [
            -1000_i64,
            -65,
            -2,
            -1,
            0,
            1,
            2,
            64,
            1000,
            i64::MAX,
            i64::MIN,
        ];
        for &left in &values {
            for &right in &values {
                let product = BigInt::from_i64(left)
                    .mul(&BigInt::from_i64(right))
                    .unwrap();
                assert_eq!(
                    product.to_string(),
                    (i128::from(left) * i128::from(right)).to_string()
                );
            }
        }

        let max_limb = BigInt::from_u64(u64::MAX);
        assert_eq!(
            max_limb.mul(&max_limb).unwrap(),
            value("340282366920938463426481119284349108225")
        );
        assert_eq!(
            value("-4294967296").mul(&value("4294967296")).unwrap(),
            value("-18446744073709551616")
        );
    }

    #[test]
    fn division_truncates_toward_zero_and_keeps_dividend_sign() {
        let cases = [
            (7_i64, 3_i64, 2_i64, 1_i64),
            (-7, 3, -2, -1),
            (7, -3, -2, 1),
            (-7, -3, 2, -1),
            (6, 3, 2, 0),
            (-6, 3, -2, 0),
            (6, -3, -2, 0),
            (-6, -3, 2, 0),
            (0, 5, 0, 0),
        ];
        for (left, right, quotient, remainder) in cases {
            let (actual_quotient, actual_remainder) = BigInt::from_i64(left)
                .div_rem(&BigInt::from_i64(right))
                .unwrap();
            assert_eq!(actual_quotient.to_string(), quotient.to_string());
            assert_eq!(actual_remainder.to_string(), remainder.to_string());
        }

        assert_eq!(
            BigInt::from_i64(1).div_rem(&BigInt::zero()).unwrap_err(),
            BigIntError::DivisionByZero
        );
        assert_eq!(
            BigInt::from_i64(0).div_rem(&BigInt::zero()).unwrap_err(),
            BigIntError::DivisionByZero
        );
    }

    #[test]
    fn division_large_values_matches_reference() {
        let mut state = 0x4d59_5df4_d0f3_3173_u64;
        for iteration in 0..300 {
            let dividend_limbs = (next_random(&mut state) as usize % 7) + 1;
            let divisor_limbs = (next_random(&mut state) as usize % 4) + 1;
            let mut dividend_digits = Vec::new();
            let mut divisor_digits = Vec::new();
            for _ in 0..dividend_limbs {
                dividend_digits.push(next_random(&mut state));
            }
            for _ in 0..divisor_limbs {
                divisor_digits.push(next_random(&mut state));
            }
            normalize(&mut dividend_digits);
            normalize(&mut divisor_digits);
            if divisor_digits.is_empty() {
                divisor_digits.push(next_random(&mut state) | 1);
            }
            let dividend = limbs(&dividend_digits, iteration % 3 == 0);
            let divisor = limbs(&divisor_digits, iteration % 5 == 0);

            let (quotient, remainder) = dividend.div_rem(&divisor).unwrap();
            let (expected_quotient_magnitude, expected_remainder_magnitude) =
                reference_div_rem(&dividend.abs(), &divisor.abs());
            let expected_quotient = if dividend.negative ^ divisor.negative {
                expected_quotient_magnitude.neg()
            } else {
                expected_quotient_magnitude
            };
            let expected_remainder = if dividend.negative {
                expected_remainder_magnitude.neg()
            } else {
                expected_remainder_magnitude
            };
            assert_eq!(
                quotient, expected_quotient,
                "quotient iteration {iteration}"
            );
            assert_eq!(
                remainder, expected_remainder,
                "remainder iteration {iteration}"
            );

            let reconstructed = quotient.mul(&divisor).unwrap().add(&remainder).unwrap();
            assert_eq!(reconstructed, dividend, "identity iteration {iteration}");
            if !remainder.is_zero() {
                assert_eq!(remainder.sign(), dividend.sign());
                assert!(remainder.abs().cmp(&divisor.abs()) == Ordering::Less);
            }
        }
    }

    #[test]
    fn division_by_single_limb_matches_expectations() {
        let dividend = value("340282366920938463463374607431768211455");
        let (quotient, remainder) = dividend.div_rem(&BigInt::from_u64(10)).unwrap();
        assert_eq!(quotient, value("34028236692093846346337460743176821145"));
        assert_eq!(remainder, BigInt::from_u64(5));

        let (quotient, remainder) = value("-340282366920938463463374607431768211455")
            .div_rem(&BigInt::from_u64(10))
            .unwrap();
        assert_eq!(quotient, value("-34028236692093846346337460743176821145"));
        assert_eq!(remainder, BigInt::from_u64(5).neg());
    }

    #[test]
    fn bitwise_operations_match_i64_twos_complement() {
        let values = [
            0_i64,
            1,
            -1,
            2,
            -2,
            7,
            -7,
            255,
            -256,
            1_000_000_007,
            -1_000_000_007,
            i64::MAX,
            i64::MIN,
        ];
        for &left in &values {
            for &right in &values {
                let left_big = BigInt::from_i64(left);
                let right_big = BigInt::from_i64(right);
                assert_eq!(
                    left_big.bitand(&right_big).unwrap().to_string(),
                    (left & right).to_string()
                );
                assert_eq!(
                    left_big.bitor(&right_big).unwrap().to_string(),
                    (left | right).to_string()
                );
                assert_eq!(
                    left_big.bitxor(&right_big).unwrap().to_string(),
                    (left ^ right).to_string()
                );
            }
            assert_eq!(
                BigInt::from_i64(left).bitnot().unwrap().to_string(),
                (!left).to_string()
            );
        }

        let large = value("123456789012345678901234567890123456789");
        let minus_one = BigInt::from_i64(-1);
        assert_eq!(large.bitand(&minus_one).unwrap(), large);
        assert_eq!(large.bitor(&BigInt::zero()).unwrap(), large);
        assert_eq!(large.bitxor(&large).unwrap(), BigInt::zero());
        assert_eq!(large.bitnot().unwrap().bitnot().unwrap(), large);
        assert_eq!(
            large.bitand(&large.bitnot().unwrap()).unwrap(),
            BigInt::zero()
        );
    }

    #[test]
    fn shifts_match_arithmetic_semantics() {
        let values = [-1000_i64, -65, -3, -2, -1, 0, 1, 2, 3, 65, 1000, i64::MAX];
        for &value in &values {
            for shift in 0..64_u32 {
                let expected_left = (i128::from(value)) << shift;
                assert_eq!(
                    BigInt::from_i64(value)
                        .shl(u64::from(shift))
                        .unwrap()
                        .to_string(),
                    expected_left.to_string()
                );
            }
            for shift in 0..80_u32 {
                let expected_right = (i128::from(value)) >> shift;
                assert_eq!(
                    BigInt::from_i64(value)
                        .shr(u64::from(shift))
                        .unwrap()
                        .to_string(),
                    expected_right.to_string()
                );
            }
        }

        assert_eq!(value("-5").shr(1).unwrap(), BigInt::from_i64(-3));
        assert_eq!(value("-1").shr(1000).unwrap(), BigInt::from_i64(-1));
        assert_eq!(value("1").shr(1000).unwrap(), BigInt::zero());
        assert_eq!(
            BigInt::from_u64(1).shl(64).unwrap(),
            value("18446744073709551616")
        );
        assert!(BigInt::from_u64(1).shl(MAX_BIT_LENGTH as u64).is_err());
    }

    #[test]
    fn exponentiation_and_signs() {
        assert_eq!(BigInt::from_u64(2).pow(10).unwrap(), BigInt::from_u64(1024));
        assert_eq!(BigInt::from_i64(-2).pow(3).unwrap(), BigInt::from_i64(-8));
        assert_eq!(BigInt::from_i64(-2).pow(4).unwrap(), BigInt::from_u64(16));
        assert_eq!(BigInt::from_u64(0).pow(0).unwrap(), BigInt::from_u64(1));
        assert_eq!(BigInt::from_u64(7).pow(0).unwrap(), BigInt::from_u64(1));
        assert_eq!(BigInt::from_u64(0).pow(5).unwrap(), BigInt::zero());
        assert_eq!(
            BigInt::from_u64(2).pow(MAX_BIT_LENGTH as u64),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            BigInt::from_u64(2).pow_bigint(&BigInt::from_i64(-1)),
            Err(BigIntError::NegativeExponent)
        );
        assert_eq!(
            BigInt::from_u64(2)
                .pow_bigint(&BigInt::from_u64(10))
                .unwrap(),
            BigInt::from_u64(1024)
        );
        assert_eq!(
            BigInt::from_i64(-1)
                .pow_bigint(&BigInt::parse("18446744073709551617").unwrap())
                .unwrap(),
            BigInt::from_i64(-1)
        );
        assert_eq!(
            BigInt::from_u64(1)
                .pow_bigint(&BigInt::parse("18446744073709551617").unwrap())
                .unwrap(),
            BigInt::from_u64(1)
        );
    }

    #[test]
    fn parse_prefixes_whitespace_and_errors() {
        assert_eq!(value("0b1010"), BigInt::from_u64(10));
        assert_eq!(value("0B1010"), BigInt::from_u64(10));
        assert_eq!(value("0o17"), BigInt::from_u64(15));
        assert_eq!(value("0O17"), BigInt::from_u64(15));
        assert_eq!(value("0x1f"), BigInt::from_u64(31));
        assert_eq!(value("0X1F"), BigInt::from_u64(31));
        assert_eq!(value("  42  "), BigInt::from_u64(42));
        assert_eq!(value("\u{feff}0x10\u{2028}"), BigInt::from_u64(16));
        assert_eq!(value("\u{00a0}-17\u{3000}"), BigInt::from_i64(-17));
        assert_eq!(value(""), BigInt::zero());
        assert_eq!(value(" \t\n\r"), BigInt::zero());
        assert_eq!(value("-000000"), BigInt::zero());
    }

    #[test]
    fn parse_errors_are_syntax_errors() {
        for invalid in [
            "+", "-", "0x", "0b", "0o", "0b2", "0o8", "0xg", "12x", "- 1", "1 2",
        ] {
            assert_eq!(
                BigInt::parse(invalid),
                Err(BigIntError::Syntax),
                "invalid input accepted: {invalid:?}"
            );
        }
        assert_eq!(BigInt::parse("-0x10"), Err(BigIntError::Syntax));
        assert_eq!(BigInt::parse("+0b10"), Err(BigIntError::Syntax));
        assert_eq!(BigInt::from_str_radix("", 10), Err(BigIntError::Syntax));
        assert_eq!(BigInt::from_str_radix("+", 10), Err(BigIntError::Syntax));
        assert_eq!(BigInt::from_str_radix("2", 2), Err(BigIntError::Syntax));
        assert_eq!(
            BigInt::from_str_radix("1", 1),
            Err(BigIntError::InvalidRadix(1))
        );
        assert_eq!(
            BigInt::from_str_radix("1", 37),
            Err(BigIntError::InvalidRadix(37))
        );
        assert_eq!(
            BigInt::from_u64(1).to_string_radix(1),
            Err(BigIntError::InvalidRadix(1))
        );
        assert_eq!(
            BigInt::from_u64(1).to_string_radix(37),
            Err(BigIntError::InvalidRadix(37))
        );
    }

    #[test]
    fn parse_and_format_round_trip_all_radices() {
        let values = [
            BigInt::zero(),
            BigInt::from_u64(1),
            BigInt::from_i64(-1),
            BigInt::from_u64(u64::MAX),
            BigInt::from_i64(i64::MIN),
            BigInt::from_i64(i64::MAX),
            value("123456789012345678901234567890123456789012345678901234567890"),
            value("-98765432109876543210987654321098765432109876543210"),
            BigInt::from_u64(1).shl(1000).unwrap(),
        ];
        for value in &values {
            for radix in 2..=36 {
                let text = value.to_string_radix(radix).unwrap();
                let reparsed = BigInt::from_str_radix(&text, radix).unwrap();
                assert_eq!(&reparsed, value, "radix {radix}, text {text}");
            }
        }

        assert_eq!(
            BigInt::from_str_radix("-ff", 16).unwrap(),
            BigInt::from_i64(-255)
        );
        assert_eq!(
            BigInt::from_str_radix("+101", 2).unwrap(),
            BigInt::from_u64(5)
        );
        assert_eq!("-123".parse::<BigInt>().unwrap(), BigInt::from_i64(-123));
        assert_eq!("123".parse::<BigInt>().unwrap(), BigInt::from_u64(123));
    }

    #[test]
    fn size_limits_follow_max_length_bits() {
        let one = BigInt::from_u64(1);
        let largest_power = one
            .shl((MAX_BIT_LENGTH - 1) as u64)
            .expect("2^(MAX_BIT_LENGTH - 1) fits");
        assert_eq!(largest_power.bit_length(), MAX_BIT_LENGTH);
        assert!(largest_power.add(&largest_power).is_err());
        assert!(largest_power.shl(1).is_err());

        let largest_value = largest_power.sub(&one).unwrap();
        assert!(largest_value.add(&one).is_ok());
        assert!(largest_value.mul(&BigInt::from_u64(2)).is_ok());
        assert!(largest_value.mul(&BigInt::from_u64(4)).is_err());

        let full = vec![u64::MAX; MAX_DIGITS];
        let maximum = limbs(&full, false);
        assert_eq!(maximum.bit_length(), MAX_BIT_LENGTH);
        assert!(maximum.add(&one).is_err());
        assert!(maximum.bitnot().is_err());
    }

    #[test]
    fn conversions_and_ordering() {
        assert_eq!(BigInt::from_i64(i64::MIN).to_i64(), Some(i64::MIN));
        assert_eq!(BigInt::from_i64(i64::MAX).to_i64(), Some(i64::MAX));
        assert_eq!(BigInt::from_u64(u64::MAX).to_i64(), None);
        assert_eq!(BigInt::from_u64(u64::MAX).to_u64(), Some(u64::MAX));
        assert_eq!(BigInt::from_i64(-1).to_u64(), None);
        assert_eq!(BigInt::from_i64(-1).to_i64(), Some(-1));
        assert_eq!(
            BigInt::from_u128(u128::MAX).to_string(),
            u128::MAX.to_string()
        );
        assert_eq!(
            BigInt::from_i128(i128::MIN).to_string(),
            i128::MIN.to_string()
        );

        let mut values = [
            value("-100000000000000000000"),
            value("-1"),
            value("-0"),
            value("0"),
            value("1"),
            value("99999999999999999999"),
        ];
        values.sort();
        assert_eq!(
            values.iter().map(ToString::to_string).collect::<Vec<_>>(),
            vec![
                "-100000000000000000000",
                "-1",
                "0",
                "0",
                "1",
                "99999999999999999999"
            ]
        );
    }

    #[test]
    fn largest_power_chunks_are_valid() {
        for radix in 2..=36 {
            let (base, exponent) = largest_power(radix);
            assert!(exponent >= 1);
            assert!(base.checked_mul(u64::from(radix)).is_none());
            assert_eq!(
                u64::from(radix).checked_pow(exponent),
                Some(base),
                "radix {radix}"
            );
        }
    }

    #[test]
    fn error_display_mentions_the_failure() {
        assert_eq!(
            BigIntError::InvalidRadix(99).to_string(),
            "invalid radix 99"
        );
        assert_eq!(
            BigIntError::Syntax.to_string(),
            "Failed to parse String to BigInt"
        );
        assert_eq!(
            BigIntError::DivisionByZero.to_string(),
            "0 is an invalid divisor value."
        );
        assert_eq!(
            BigIntError::TooLarge.to_string(),
            "BigInt generated from this operation is too big"
        );
    }

    #[test]
    fn to_f64_rounds_ties_to_even_and_bounds_huge_values() {
        let one = BigInt::from_u64(1);
        assert_eq!(BigInt::zero().to_f64().to_bits(), 0.0_f64.to_bits());
        assert_eq!(BigInt::from_i64(-42).to_f64(), -42.0);
        // 2^53 + 1 ties to even (2^53); 2^53 + 3 ties to even (2^53 + 4).
        let p53 = one.shl(53).unwrap();
        assert_eq!(
            p53.add(&one).unwrap().to_f64().to_bits(),
            ((1_u64 << 53) as f64).to_bits()
        );
        assert_eq!(
            p53.add(&BigInt::from_u64(3)).unwrap().to_f64().to_bits(),
            (((1_u64 << 53) + 4) as f64).to_bits()
        );
        assert_eq!(
            p53.add(&one).unwrap().neg().to_f64().to_bits(),
            (-((1_u64 << 53) as f64)).to_bits()
        );
        // Multi-limb sticky bit: 2^184 + 2^131 ties down to 2^184, while +1 rounds up.
        let t0 = one.shl(184).unwrap().add(&one.shl(131).unwrap()).unwrap();
        let t1 = t0.add(&one).unwrap();
        assert_eq!(t0.to_f64().to_bits(), 0x4b70_0000_0000_0000);
        assert_eq!(t1.to_f64().to_bits(), 0x4b70_0000_0000_0001);
        assert_eq!(t1.neg().to_f64().to_bits(), 0xcb70_0000_0000_0001);
        // Overflow threshold: 2^1024 - 2^970 - 1 is f64::MAX; +1 ties to Infinity.
        let max_f64_int = one
            .shl(1024)
            .unwrap()
            .sub(&one.shl(970).unwrap())
            .unwrap()
            .sub(&one)
            .unwrap();
        let tie_inf = max_f64_int.add(&one).unwrap();
        assert_eq!(max_f64_int.to_f64().to_bits(), f64::MAX.to_bits());
        assert_eq!(max_f64_int.neg().to_f64().to_bits(), (-f64::MAX).to_bits());
        assert_eq!(tie_inf.to_f64().to_bits(), f64::INFINITY.to_bits());
        assert_eq!(
            tie_inf.neg().to_f64().to_bits(),
            f64::NEG_INFINITY.to_bits()
        );
        // Huge BigInt overflows to Infinity in O(1) without formatting digits.
        let huge = one.shl((MAX_BIT_LENGTH - 1) as u64).unwrap();
        assert_eq!(huge.to_f64(), f64::INFINITY);
        assert_eq!(huge.neg().to_f64(), f64::NEG_INFINITY);
    }

    #[test]
    fn mul_pow_shl_enforce_exact_bit_limit_without_oversized_work() {
        let one = BigInt::from_u64(1);
        let two = BigInt::from_u64(2);
        let three = BigInt::from_u64(3);
        // Exact MAX_BIT_LENGTH boundaries.
        assert_eq!(
            one.shl((MAX_BIT_LENGTH - 1) as u64).unwrap().bit_length(),
            MAX_BIT_LENGTH
        );
        assert_eq!(one.shl(MAX_BIT_LENGTH as u64), Err(BigIntError::TooLarge));
        assert_eq!(
            three.shl((MAX_BIT_LENGTH - 2) as u64).unwrap().bit_length(),
            MAX_BIT_LENGTH
        );
        assert_eq!(
            three.shl((MAX_BIT_LENGTH - 1) as u64),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            two.pow((MAX_BIT_LENGTH - 1) as u64).unwrap(),
            one.shl((MAX_BIT_LENGTH - 1) as u64).unwrap()
        );
        assert_eq!(two.pow(MAX_BIT_LENGTH as u64), Err(BigIntError::TooLarge));
        assert_eq!(two.pow(1_000_000_000), Err(BigIntError::TooLarge));
        assert_eq!(
            BigInt::from_i64(-2)
                .pow((MAX_BIT_LENGTH - 1) as u64)
                .unwrap()
                .is_negative(),
            true
        );
        // O(1) pre-check rejects products whose lower bound exceeds MAX_BIT_LENGTH.
        let big = one.shl(600_000).unwrap();
        assert_eq!(big.mul(&big), Err(BigIntError::TooLarge));
    }

    #[test]
    fn knuth_division_addback_and_negative_limb_shifts() {
        // Trigger Knuth Algorithm D step D6 (add-back when top normalized limbs match).
        let u = limbs(&[0, 0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], false);
        let v = limbs(&[u64::MAX, 0x8000_0000_0000_0000], false);
        for neg_u in [false, true] {
            for neg_v in [false, true] {
                let a = if neg_u { u.neg() } else { u.clone() };
                let b = if neg_v { v.neg() } else { v.clone() };
                let (q, r) = a.div_rem(&b).unwrap();
                assert_eq!(q.mul(&b).unwrap().add(&r).unwrap(), a);
                assert!(r.abs() < b.abs());
                assert!(r.is_zero() || r.is_negative() == neg_u);
            }
        }
        // Negative arithmetic right shifts at exact limb boundaries.
        let one = BigInt::from_u64(1);
        let p64 = one.shl(64).unwrap();
        let p128 = one.shl(128).unwrap();
        assert_eq!(p64.neg().shr(64).unwrap(), BigInt::from_i64(-1));
        assert_eq!(
            p64.add(&one).unwrap().neg().shr(64).unwrap(),
            BigInt::from_i64(-2)
        );
        assert_eq!(
            p64.sub(&one).unwrap().neg().shr(64).unwrap(),
            BigInt::from_i64(-1)
        );
        assert_eq!(
            p128.add(&one).unwrap().neg().shr(128).unwrap(),
            BigInt::from_i64(-2)
        );
    }

    #[test]
    fn parse_latin1_and_utf16_agree_and_reject_invalid_units() {
        for (latin1, expected) in [
            (&b""[..], Ok(BigInt::zero())),
            (&b" \t\n\r\x0b\x0c\xa0"[..], Ok(BigInt::zero())),
            (&b"\xa0-0000000042\xa0"[..], Ok(BigInt::from_i64(-42))),
            (&b" 0xDeadBeef "[..], Ok(BigInt::from_u64(0xdead_beef))),
            (&b" 0b101010 "[..], Ok(BigInt::from_u64(42))),
            (&b" 0o777 "[..], Ok(BigInt::from_u64(0o777))),
            (&b"+0"[..], Ok(BigInt::zero())),
            (&b"-0"[..], Ok(BigInt::zero())),
            (&b"\x8542"[..], Err(BigIntError::Syntax)),
            (&b"-0x1"[..], Err(BigIntError::Syntax)),
            (&b"+0b1"[..], Err(BigIntError::Syntax)),
            (&b"0x"[..], Err(BigIntError::Syntax)),
            (&b"1_0"[..], Err(BigIntError::Syntax)),
            (&b"1.0"[..], Err(BigIntError::Syntax)),
        ] {
            let utf16: Vec<u16> = latin1.iter().map(|&b| u16::from(b)).collect();
            assert_eq!(BigInt::parse_latin1(latin1), expected, "{latin1:?}");
            assert_eq!(BigInt::parse_utf16(&utf16), expected, "{latin1:?}");
        }
        // UTF-16 Unicode whitespace succeeds; lone surrogates and ZWSP fail.
        let wide_ok: Vec<u16> = [
            0x1680,
            0x2000,
            0x2028,
            0x2029,
            0x3000,
            0xfeff,
            b'9' as u16,
            0xfeff,
        ]
        .to_vec();
        assert_eq!(BigInt::parse_utf16(&wide_ok), Ok(BigInt::from_u64(9)));
        assert_eq!(
            BigInt::parse_utf16(&[b'1' as u16, 0xd800]),
            Err(BigIntError::Syntax)
        );
        assert_eq!(
            BigInt::parse_utf16(&[0x200b, b'1' as u16]),
            Err(BigIntError::Syntax)
        );
        // Many leading zeros still parse without hitting MAX_DIGITS.
        let mut zeros = vec![b'0'; 40_000];
        zeros.extend_from_slice(b"123");
        assert_eq!(BigInt::parse_latin1(&zeros), Ok(BigInt::from_u64(123)));
    }

    #[test]
    fn power_of_two_formatting_matches_generic_and_handles_max_bits() {
        let samples = [
            BigInt::zero(),
            BigInt::from_i64(1),
            BigInt::from_i64(-1),
            BigInt::from_u64(u64::MAX),
            BigInt::from_u64(u64::MAX).neg(),
            limbs(&[0, 1], false),
            limbs(&[0, 1], true),
            limbs(&[u64::MAX, u64::MAX], false),
            limbs(&[0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210, 0x15], false),
            limbs(
                &[0xdead_beef_cafe_babe, 0x0000_0000_0000_0001, u64::MAX, 7],
                true,
            ),
        ];
        for sample in &samples {
            for radix in [2_u32, 4, 8, 16, 32] {
                let fast = sample.to_string_radix(radix).unwrap();
                let generic = sample.format_radix_generic(radix);
                assert_eq!(fast, generic, "radix {radix} for {sample}");
                assert_eq!(
                    BigInt::from_str_radix(&fast, radix).unwrap(),
                    *sample,
                    "round-trip radix {radix}"
                );
            }
        }

        // Exact MAX_BIT_LENGTH value formats in O(limbs) time.
        let max = BigInt::low_mask(MAX_BIT_LENGTH).unwrap();
        let hex = max.to_string_radix(16).unwrap();
        assert_eq!(hex.len(), MAX_BIT_LENGTH / 4);
        assert!(hex.bytes().all(|b| b == b'f'));
        assert_eq!(max.to_string_radix(2).unwrap().len(), MAX_BIT_LENGTH);
        assert_eq!(
            max.neg().to_string_radix(16).unwrap().len(),
            MAX_BIT_LENGTH / 4 + 1
        );
    }

    #[test]
    fn parse_power_of_two_and_length_bounds_match_jsc() {
        // Exact max-length power-of-two inputs parse in O(N) for Latin-1 and UTF-16.
        let max_hex = format!("0x{}", "f".repeat(262_144));
        let parsed = BigInt::parse_latin1(max_hex.as_bytes()).unwrap();
        assert_eq!(parsed, BigInt::low_mask(MAX_BIT_LENGTH).unwrap());
        let max_hex_utf16: Vec<u16> = max_hex.encode_utf16().collect();
        assert_eq!(BigInt::parse_utf16(&max_hex_utf16).unwrap(), parsed);

        let max_bin = format!("0b1{}", "0".repeat(MAX_BIT_LENGTH - 1));
        assert_eq!(
            BigInt::parse_latin1(max_bin.as_bytes()).unwrap(),
            BigInt::from_u64(1)
                .shl((MAX_BIT_LENGTH - 1) as u64)
                .unwrap()
        );

        let max_oct = format!("0o{}", "7".repeat(349_525));
        assert_eq!(
            BigInt::parse_latin1(max_oct.as_bytes()).unwrap(),
            BigInt::low_mask(349_525 * 3).unwrap()
        );

        // One digit past each radix threshold fails in O(1) with TooLarge.
        assert_eq!(
            BigInt::parse(&format!("0x1{}", "0".repeat(262_144))),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            BigInt::parse(&format!("0b1{}", "0".repeat(MAX_BIT_LENGTH))),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            BigInt::parse(&format!("0o1{}", "7".repeat(349_525))),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            BigInt::parse(&format!("1{}", "0".repeat(313_592))),
            Err(BigIntError::TooLarge)
        );

        // Leading syntax error precedes TooLarge; trailing syntax error past the
        // bound reports TooLarge, while one within the bound reports Syntax.
        assert_eq!(
            BigInt::parse(&format!("0xz{}", "0".repeat(262_145))),
            Err(BigIntError::Syntax)
        );
        assert_eq!(
            BigInt::parse(&format!("0x1{}z", "0".repeat(262_144))),
            Err(BigIntError::TooLarge)
        );
        assert_eq!(
            BigInt::parse(&format!("0x1{}z", "0".repeat(262_142))),
            Err(BigIntError::Syntax)
        );
        assert_eq!(
            BigInt::parse(&format!("z{}", "0".repeat(400_000))),
            Err(BigIntError::Syntax)
        );
    }
}
