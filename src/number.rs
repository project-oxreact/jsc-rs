// Ported to Rust for jsc-rs on 2026-12-12.
// Adapted from WebKit Source/JavaScriptCore/runtime/JSGlobalObjectFunctions.cpp.
// See Source/JavaScriptCore/COPYING.LIB, included in number/COPYING.LIB.
/*
 *  Copyright (C) 1999-2002 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2025 Apple Inc. All rights reserved.
 *  Copyright (C) 2007 Cameron Zwarich (cwzwarich@uwaterloo.ca)
 *  Copyright (C) 2007 Maks Orlovich
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Library General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Library General Public License for more details.
 *
 *  You should have received a copy of the GNU Library General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to
 *  the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 *  Boston, MA 02110-1301, USA.
 *
 */

// Adapted from WebKit Source/JavaScriptCore/runtime/ParseInt.h.
/*
 * Copyright (C) 2017 Apple Inc. All rights reserved.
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

// Adapted from WebKit Source/JavaScriptCore/parser/SourceCharacters.h and
// Source/JavaScriptCore/parser/SourceCharacters.cpp.
/*
 * Copyright (C) 2026 Anthropic PBC.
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

// Adapted from WebKit Source/WTF/wtf/FastFloat.h.
/*
 * Copyright (C) 2022 Apple Inc. All rights reserved.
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

//! ECMAScript numeric conversions on UTF-16 (`u16`) and Latin-1 (`u8`) code
//! units. A lone surrogate or non-ASCII non-whitespace code unit terminates a
//! numeric prefix.

use crate::decimal::{DecimalFractionSyntax, ScannedDecimalNumber, scan_decimal_number};

/// Convert a complete JavaScript UTF-16 string to a number. Whitespace alone
/// gives positive zero. Any non-whitespace after the number gives NaN.
pub fn to_number(input: &[u16]) -> f64 {
    to_number_units(input)
}

/// Convert a complete JavaScript Latin-1 string to a number.
pub fn to_number_latin1(input: &[u8]) -> f64 {
    to_number_units(input)
}

/// JavaScript `parseFloat` on UTF-16 code units: accepts the longest signed
/// decimal or Infinity prefix after leading whitespace.
pub fn parse_float(input: &[u16]) -> f64 {
    parse_float_units(input)
}

/// JavaScript `parseFloat` on Latin-1 code units.
pub fn parse_float_latin1(input: &[u8]) -> f64 {
    parse_float_units(input)
}

/// JavaScript `parseInt` on UTF-16 code units with the radix already converted
/// to an Int32. Zero selects decimal unless the signed input has a `0x`/`0X`
/// prefix.
pub fn parse_int(input: &[u16], radix: i32) -> f64 {
    parse_int_units(input, radix)
}

/// JavaScript `parseInt` on Latin-1 code units with the radix already converted
/// to an Int32.
pub fn parse_int_latin1(input: &[u8], radix: i32) -> f64 {
    parse_int_units(input, radix)
}

fn to_number_units<T: Copy + Into<u16>>(input: &[T]) -> f64 {
    let input = skip_space(input);
    if input.is_empty() {
        return 0.0;
    }

    // Only unsigned strings can use the non-decimal literal prefixes.
    let parsed = match radix_prefix(input) {
        Some(radix) => integer_prefix(&input[2..], radix),
        None => decimal_prefix(input),
    };
    match parsed {
        Some((number, rest)) if skip_space(rest).is_empty() => number,
        _ => f64::NAN,
    }
}

fn parse_float_units<T: Copy + Into<u16>>(input: &[T]) -> f64 {
    decimal_prefix(skip_space(input)).map_or(f64::NAN, |(number, _)| number)
}

fn parse_int_units<T: Copy + Into<u16>>(input: &[T], radix: i32) -> f64 {
    let (sign, input) = strip_sign(skip_space(input));
    let (radix, input) = match radix {
        0 | 16 if radix_prefix(input) == Some(16) => (16, &input[2..]),
        0 => (10, input),
        2..=36 => (radix as u32, input),
        _ => return f64::NAN,
    };
    integer_prefix(input, radix).map_or(f64::NAN, |(value, _)| sign * value)
}

fn skip_space<T: Copy + Into<u16>>(mut input: &[T]) -> &[T] {
    // ECMAScript WhiteSpace and LineTerminator include BOM and exclude NEL.
    while let Some((&first, rest)) = input.split_first() {
        if matches!(
            first.into(),
            0x09..=0x0d
                | 0x20
                | 0xa0
                | 0x1680
                | 0x2000..=0x200a
                | 0x2028
                | 0x2029
                | 0x202f
                | 0x205f
                | 0x3000
                | 0xfeff
        ) {
            input = rest;
        } else {
            break;
        }
    }
    input
}

fn first_byte<T: Copy + Into<u16>>(input: &[T]) -> Option<u8> {
    u8::try_from((*input.first()?).into()).ok()
}

fn strip_sign<T: Copy + Into<u16>>(input: &[T]) -> (f64, &[T]) {
    match first_byte(input) {
        Some(b'-') => (-1.0, &input[1..]),
        Some(b'+') => (1.0, &input[1..]),
        _ => (1.0, input),
    }
}

fn radix_prefix<T: Copy + Into<u16>>(input: &[T]) -> Option<u32> {
    if first_byte(input) != Some(b'0') {
        return None;
    }
    match first_byte(&input[1..])? {
        b'x' | b'X' => Some(16),
        b'o' | b'O' => Some(8),
        b'b' | b'B' => Some(2),
        _ => None,
    }
}

fn strip_ascii_prefix<'a, T: Copy + Into<u16>>(input: &'a [T], prefix: &[u8]) -> Option<&'a [T]> {
    if input.len() < prefix.len() {
        return None;
    }
    if input
        .iter()
        .zip(prefix)
        .all(|(&unit, &byte)| unit.into() == u16::from(byte))
    {
        Some(&input[prefix.len()..])
    } else {
        None
    }
}

fn decimal_prefix<T: Copy + Into<u16>>(input: &[T]) -> Option<(f64, &[T])> {
    let (sign, input) = strip_sign(input);
    if let Some(rest) = strip_ascii_prefix(input, b"Infinity") {
        return Some((sign * f64::INFINITY, rest));
    }

    let mut integer_end = 0;
    let mut integer = 0_u64;
    while let Some(digit @ b'0'..=b'9') = first_byte(&input[integer_end..]) {
        // The scanner discards the accumulator for more than 19 integer digits.
        integer = integer
            .wrapping_mul(10)
            .wrapping_add(u64::from(digit - b'0'));
        integer_end += 1;
    }
    if integer_end == 0 && first_byte(input) != Some(b'.') {
        return None;
    }
    let scanned = scan_decimal_number(
        input,
        0,
        integer_end,
        input.len(),
        integer,
        DecimalFractionSyntax::AllowsEmpty,
    );
    let end = if let Some(decimal) = scanned {
        if let Some(value) = fast_decimal(decimal) {
            return Some((sign * value, &input[decimal.end..]));
        }
        decimal.end
    } else {
        decimal_prefix_end(input, integer_end)?
    };
    Some((sign * round_decimal(&input[..end]), &input[end..]))
}

fn fast_decimal(decimal: ScannedDecimalNumber) -> Option<f64> {
    if decimal.exponent == 0 {
        return Some(decimal.mantissa as f64);
    }
    // Both operands must be exact so only the final operation rounds.
    if decimal.digit_count > 15 || !(-22..=22).contains(&decimal.exponent) {
        return None;
    }
    let scale = 10.0_f64.powi(decimal.exponent.abs() as i32);
    let mantissa = decimal.mantissa as f64;
    Some(if decimal.exponent < 0 {
        mantissa / scale
    } else {
        mantissa * scale
    })
}

// The fast scanner declines long mantissas, large exponents and syntax errors.
// parseFloat still needs the valid prefix before an incomplete exponent.
fn decimal_prefix_end<T: Copy + Into<u16>>(input: &[T], integer_end: usize) -> Option<usize> {
    let mut rest = &input[integer_end..];
    if first_byte(rest) == Some(b'.') {
        let fraction = &rest[1..];
        rest = skip_digits(fraction);
        if integer_end == 0 && rest.len() == fraction.len() {
            return None;
        }
    }
    if matches!(first_byte(rest), Some(b'e' | b'E')) {
        let (_, exponent) = strip_sign(&rest[1..]);
        let tail = skip_digits(exponent);
        if tail.len() < exponent.len() {
            rest = tail;
        }
    }
    Some(input.len() - rest.len())
}

fn skip_digits<T: Copy + Into<u16>>(mut input: &[T]) -> &[T] {
    while first_byte(input).is_some_and(|c| c.is_ascii_digit()) {
        input = &input[1..];
    }
    input
}

// Only validated ASCII reaches Rust's binary64 parser. For very long strings
// combine the decimal point and exponent first, before the parser can clamp
// a large exponent that would have cancelled a long run of zeros.
fn round_decimal<T: Copy + Into<u16>>(input: &[T]) -> f64 {
    // Every binary64 midpoint has at most 768 significant decimal digits:
    // even (2^54 - 1) * 5^1075 is below 10^768. Beyond that, only a nonzero
    // remainder matters, to distinguish an exact tie from a value above it.
    const PRECISION: usize = 768;
    if input.len() <= PRECISION {
        let text: String = input.iter().map(|&c| char::from(c.into() as u8)).collect();
        return text.parse().unwrap_or(f64::NAN);
    }

    let mut text = String::new();
    let mut fraction = false;
    let mut scale = 0_i64;
    let mut remainder = false;
    let mut explicit = 0_i64;
    for (i, &unit) in input.iter().enumerate() {
        match unit.into() as u8 {
            b'.' => fraction = true,
            b'e' | b'E' => {
                let (sign, exponent) = strip_sign(&input[i + 1..]);
                for &digit in exponent {
                    explicit = explicit
                        .saturating_mul(10)
                        .saturating_add(i64::from(digit.into() - u16::from(b'0')));
                }
                if sign < 0.0 {
                    explicit = -explicit;
                }
                break;
            }
            digit => {
                scale -= i64::from(fraction);
                if text.len() == PRECISION {
                    scale += 1;
                    remainder |= digit != b'0';
                } else if digit != b'0' || !text.is_empty() {
                    text.push(char::from(digit));
                }
            }
        }
    }
    if text.is_empty() {
        return 0.0;
    }
    if remainder {
        text.push('1');
        scale -= 1;
    }
    text.push('e');
    text.push_str(&scale.saturating_add(explicit).to_string());
    text.parse().unwrap_or(f64::NAN)
}

fn digit(unit: u16, radix: u32) -> Option<u32> {
    char::from_u32(u32::from(unit))?.to_digit(radix)
}

fn integer_prefix<T: Copy + Into<u16>>(input: &[T], radix: u32) -> Option<(f64, &[T])> {
    let mut number = 0.0;
    let mut end = 0;
    for &unit in input {
        let Some(digit) = digit(unit.into(), radix) else {
            break;
        };
        number = number * f64::from(radix) + f64::from(digit);
        end += 1;
    }
    if end == 0 {
        return None;
    }

    // Above 2^53 the order of rounding matters. Other radices keep JSC's
    // left-to-right approximation.
    if number >= (1_u64 << 53) as f64 {
        if radix == 10 {
            number = round_decimal(&input[..end]);
        } else if radix.is_power_of_two() {
            number = power_of_two_integer(&input[..end], radix);
        }
    }
    Some((number, &input[end..]))
}

fn power_of_two_integer<T: Copy + Into<u16>>(digits: &[T], radix: u32) -> f64 {
    let mut value = 0.0;
    let mut place = 1.0_f64;
    for &unit in digits.iter().rev() {
        // A zero in an overflowing place contributes nothing, even when
        // the place itself is infinite.
        let unit = unit.into();
        if unit != u16::from(b'0') {
            if place.is_infinite() {
                return f64::INFINITY;
            }
            let digit = digit(unit, radix).expect("integer_prefix validated this digit");
            value += f64::from(digit) * place;
        }
        place *= f64::from(radix);
    }
    value
}

#[cfg(test)]
mod tests;
