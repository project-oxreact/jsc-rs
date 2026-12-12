// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/DecimalNumberScanner.h.
/*
 * Copyright (C) 2026 Apple Inc. All rights reserved.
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
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Finish scanning an unsigned decimal after its integer part has been read.
//! Callers handle signs, check the following code unit and select the full
//! number parser when this fast path returns `None`.

pub const MAX_MANTISSA_DIGITS_FOR_DECIMAL_NUMBER: usize = 19;
const MAX_EXPLICIT_EXPONENT: i64 = 100_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecimalFractionSyntax {
    /// JSON requires a digit after the decimal point.
    RequiresDigit,
    /// JavaScript also accepts `1.` and `1.e5`.
    AllowsEmpty,
}

/// The scanned prefix represents `mantissa * 10^exponent`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScannedDecimalNumber {
    /// Absolute code unit offset of the first unconsumed character.
    pub end: usize,
    pub mantissa: u64,
    pub exponent: i64,
    /// Includes leading zeros unless they were discounted to fit the digit limit.
    pub digit_count: usize,
}

/// Finish the number in `input[start..end]` using the supplied value of
/// `input[start..integer_end]`. All offsets are in code units (`u8` or `u16`).
/// The integer prefix is trusted and may be empty for inputs such as `.5`.
///
/// Returns `None` for invalid offsets, incomplete fractions or exponents, or
/// numbers outside the fast path's limits. A successful scan may stop before
/// `end`, for example at a numeric separator or BigInt suffix.
#[inline]
pub fn scan_decimal_number<T: Copy + Into<u16>>(
    input: &[T],
    start: usize,
    integer_end: usize,
    end: usize,
    integer: u64,
    syntax: DecimalFractionSyntax,
) -> Option<ScannedDecimalNumber> {
    let input = input.get(..end)?;
    let integer_digits = integer_end.checked_sub(start)?;
    if integer_end > end || integer_digits > MAX_MANTISSA_DIGITS_FOR_DECIMAL_NUMBER {
        return None;
    }

    let at = |index: usize| input.get(index).copied().map(narrow);
    let mut mantissa = integer;
    let mut cursor = integer_end;
    let mut fraction_start = cursor;
    if at(cursor) == Some(b'.') {
        cursor += 1;
        fraction_start = cursor;
        cursor += scan_fraction(&input[cursor..], &mut mantissa);
        if cursor == fraction_start
            && (syntax == DecimalFractionSyntax::RequiresDigit || integer_digits == 0)
        {
            return None;
        }
    }

    let fraction_end = cursor;
    let fraction_digits = fraction_end - fraction_start;
    let mut exponent = -(fraction_digits as i64);
    if matches!(at(cursor), Some(b'e' | b'E')) {
        cursor += 1;
        let sign = at(cursor);
        if matches!(sign, Some(b'+' | b'-')) {
            cursor += 1;
        }
        let exponent_start = cursor;
        let mut explicit = 0;
        while let Some(digit @ b'0'..=b'9') = at(cursor) {
            explicit = explicit * 10 + i64::from(digit - b'0');
            if explicit >= MAX_EXPLICIT_EXPONENT {
                return None;
            }
            cursor += 1;
        }
        if cursor == exponent_start {
            return None;
        }
        exponent += if sign == Some(b'-') {
            -explicit
        } else {
            explicit
        };
    }

    let mut digit_count = integer_digits + fraction_digits;
    if digit_count > MAX_MANTISSA_DIGITS_FOR_DECIMAL_NUMBER {
        if integer != 0 {
            return None;
        }
        // Dropping leading zeros changes the digit count but not the scale.
        let mut first = fraction_start;
        while first < fraction_end && at(first) == Some(b'0') {
            first += 1;
        }
        digit_count = fraction_end - first;
        if digit_count > MAX_MANTISSA_DIGITS_FOR_DECIMAL_NUMBER {
            return None;
        }
    }

    Some(ScannedDecimalNumber {
        end: cursor,
        mantissa,
        exponent,
        digit_count,
    })
}

// Saturate so a wide character with an ASCII low byte cannot become a digit.
fn narrow(unit: impl Into<u16>) -> u8 {
    unit.into().min(255) as u8
}

#[inline]
fn scan_fraction<T: Copy + Into<u16>>(input: &[T], mantissa: &mut u64) -> usize {
    const POWERS_OF_TEN: [u64; 8] = [1, 10, 100, 1000, 10000, 100000, 1000000, 10000000];

    let mut cursor = 0;
    while let Some(chunk) = input[cursor..].first_chunk::<8>() {
        // Put the first digit in the low byte. Carries and borrows can only
        // affect later bytes, so the first flagged byte is the first non-digit.
        let bytes = u64::from_le_bytes(chunk.map(narrow));
        let digits = bytes.wrapping_sub(0x3030_3030_3030_3030);
        let non_digits =
            (bytes.wrapping_add(0x4646_4646_4646_4646) | digits) & 0x8080_8080_8080_8080;
        if non_digits != 0 {
            let count = non_digits.trailing_zeros() as usize / 8;
            if count != 0 {
                let prefix = digits << (64 - 8 * count);
                *mantissa = mantissa
                    .wrapping_mul(POWERS_OF_TEN[count])
                    .wrapping_add(value_of_digits(prefix));
            }
            return cursor + count;
        }
        // Overlong mantissas can wrap before the caller checks the digit count.
        *mantissa = mantissa
            .wrapping_mul(100_000_000)
            .wrapping_add(value_of_digits(digits));
        cursor += 8;
    }

    for &unit in &input[cursor..] {
        let digit = narrow(unit);
        if !digit.is_ascii_digit() {
            break;
        }
        *mantissa = mantissa
            .wrapping_mul(10)
            .wrapping_add(u64::from(digit - b'0'));
        cursor += 1;
    }
    cursor
}

fn value_of_digits(digits: u64) -> u64 {
    // Combine adjacent digits into pairs, then weight the four pairs by
    // 10^6, 10^4, 10^2 and 1 in the high half of the two products.
    let pairs = digits.wrapping_mul(10).wrapping_add(digits >> 8);
    const MASK: u64 = 0x0000_00ff_0000_00ff;
    let even = (pairs & MASK).wrapping_mul((1_000_000 << 32) | 100);
    let odd = ((pairs >> 16) & MASK).wrapping_mul((10_000 << 32) | 1);
    even.wrapping_add(odd) >> 32
}

#[cfg(test)]
mod tests;
