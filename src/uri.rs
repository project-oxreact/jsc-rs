// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND Unicode-DFS-2016
//
// The tests and original Rust portions of this file are available under the
// BSD 3-Clause license in the repository's LICENSE file. The URI algorithms
// are adapted from WebKit; the applicable original notices and license terms
// are retained below, and adapted portions remain subject to those terms.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/JSGlobalObjectFunctions.cpp
//     JSC::encode                         lines 59-149
//     JSC::decode                         lines 151-233
//     globalFuncDecodeURI                 lines 639-651
//     globalFuncDecodeURIComponent        lines 653-657
//     globalFuncEncodeURI                 lines 659-668
//     globalFuncEncodeURIComponent        lines 670-677
//     globalFuncEscape                    lines 679-715
//     globalFuncUnescape                  lines 719-781
//
//   Source/WTF/icu/unicode/utf8.h
//     U8_COUNT_TRAIL_BYTES, U8_NEXT and U8_APPEND_UNSAFE
//
//   Source/JavaScriptCore/COPYING.LIB
//     The complete GNU Library General Public License, version 2.
//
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

// © 2016 and later: Unicode, Inc. and others.
// License & terms of use: https://www.unicode.org/copyright.html
/*
 * Copyright (C) 1999-2015, International Business Machines
 * Corporation and others.  All Rights Reserved.
 *
 * The UTF-8 sequence-length and validation rules in this file follow
 * Source/WTF/icu/unicode/utf8.h.
 */

//! JavaScript's `encodeURI`, `encodeURIComponent`, `decodeURI` and
//! `decodeURIComponent` over UTF-16 code units.
//!
//! The functions deliberately take and return `[u16]`/`Vec<u16>` rather than
//! `str`/`String`. JavaScript strings are sequences of UTF-16 code units and
//! may contain unpaired surrogates; encoding such a string is an error, but
//! decoding must preserve unpaired surrogates that were present literally in
//! the input. Both behaviours are observable and are reproduced here.
//!
//! Encoding mirrors `JSC::encode` and rejects an unpaired surrogate with the
//! JavaScriptCore message "String contained an illegal UTF-16 sequence.".
//! Decoding mirrors the strict path of `JSC::decode`: a percent escape that is
//! truncated, is not followed by two hexadecimal digits, or does not form a
//! well-formed UTF-8 scalar value is rejected with "URI error".
//!
//! The legacy [`escape`] and [`unescape`] functions are separate: they operate
//! on UTF-16 code units, use the `%uXXXX` extension and leave malformed
//! escapes unchanged, matching JavaScriptCore's non-strict decoding path.

use core::fmt;

/// A `URIError`, carrying the message JavaScriptCore uses for the failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UriError {
    /// `encodeURI` or `encodeURIComponent` encountered an unpaired surrogate.
    IllegalUtf16Sequence,
    /// A decoder encountered a malformed percent escape or invalid UTF-8.
    MalformedUri,
}

impl UriError {
    /// Returns the message JavaScriptCore attaches to this error.
    pub const fn message(self) -> &'static str {
        match self {
            Self::IllegalUtf16Sequence => "String contained an illegal UTF-16 sequence.",
            Self::MalformedUri => "URI error",
        }
    }
}

impl fmt::Display for UriError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for UriError {}

/// Characters left unescaped by the legacy `escape` function.
const ESCAPE_UNESCAPED: [bool; 128] =
    ascii_table(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789*+-./@_");

/// Legacy `escape`: percent-encode each UTF-16 code unit.
///
/// ASCII characters outside the legacy unescaped set use `%XX`. Code units at
/// or above U+0100 use `%uXXXX`. Surrogate code units are encoded one at a
/// time, so unpaired surrogates are preserved through a round trip with
/// [`unescape`].
#[must_use]
pub fn escape(input: &[u16]) -> Vec<u16> {
    let mut output = Vec::with_capacity(input.len());
    for &unit in input {
        if unit < 0x80 && ESCAPE_UNESCAPED[unit as usize] {
            output.push(unit);
        } else if unit <= 0xFF {
            output.push(u16::from(b'%'));
            output.push(u16::from(UPPER_HEX_DIGITS[(unit as usize >> 4) & 0xF]));
            output.push(u16::from(UPPER_HEX_DIGITS[unit as usize & 0xF]));
        } else {
            output.push(u16::from(b'%'));
            output.push(u16::from(b'u'));
            for shift in [12, 8, 4, 0] {
                output.push(u16::from(UPPER_HEX_DIGITS[(unit as usize >> shift) & 0xF]));
            }
        }
    }
    output
}

/// Legacy `unescape`: decode `%XX` and `%uXXXX` escapes, leaving malformed
/// escapes literal.
///
/// This is the non-strict legacy decoder, not `decodeURIComponent`: invalid or
/// truncated escapes are copied unchanged, surrogate code units are accepted,
/// and no UTF-8 validation is performed.
#[must_use]
pub fn unescape(input: &[u16]) -> Vec<u16> {
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        if input[index] == u16::from(b'%') {
            if index + 6 <= input.len()
                && input[index + 1] == u16::from(b'u')
                && is_ascii_hex_digit(input[index + 2])
                && is_ascii_hex_digit(input[index + 3])
                && is_ascii_hex_digit(input[index + 4])
                && is_ascii_hex_digit(input[index + 5])
            {
                let unit = (u16::from(hex_value(input[index + 2])) << 12)
                    | (u16::from(hex_value(input[index + 3])) << 8)
                    | (u16::from(hex_value(input[index + 4])) << 4)
                    | u16::from(hex_value(input[index + 5]));
                output.push(unit);
                index += 6;
                continue;
            }
            if index + 3 <= input.len()
                && is_ascii_hex_digit(input[index + 1])
                && is_ascii_hex_digit(input[index + 2])
            {
                let unit = (u16::from(hex_value(input[index + 1])) << 4)
                    | u16::from(hex_value(input[index + 2]));
                output.push(unit);
                index += 3;
                continue;
            }
        }
        output.push(input[index]);
        index += 1;
    }
    output
}

/// Builds an ASCII membership table at compile time.
///
/// This is the safe-Rust equivalent of the `WTF::BitSet<256>` tables built by
/// `makeLatin1CharacterBitSet` in `JSGlobalObjectFunctions.cpp`.
const fn ascii_table(characters: &[u8]) -> [bool; 128] {
    let mut table = [false; 128];
    let mut index = 0;
    while index < characters.len() {
        table[characters[index] as usize] = true;
        index += 1;
    }
    table
}

/// Characters left unescaped by `encodeURI`.
const ENCODE_URI_UNESCAPED: [bool; 128] = ascii_table(
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$&'()*+,-./:;=?@_~",
);

/// Characters left unescaped by `encodeURIComponent`.
const ENCODE_URI_COMPONENT_UNESCAPED: [bool; 128] =
    ascii_table(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!'()*-._~");

/// Reserved characters that `decodeURI` leaves percent-escaped.
const DECODE_URI_RESERVED: [bool; 128] = ascii_table(b"#$&+,/:;=?@");

const UPPER_HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

const fn is_ascii_hex_digit(unit: u16) -> bool {
    matches!(unit, 0x30..=0x39 | 0x41..=0x46 | 0x61..=0x66)
}

/// Converts one validated ASCII hexadecimal digit to its value.
const fn hex_value(unit: u16) -> u8 {
    match unit {
        0x30..=0x39 => (unit - 0x30) as u8,
        0x41..=0x46 => (unit - 0x41 + 10) as u8,
        0x61..=0x66 => (unit - 0x61 + 10) as u8,
        _ => 0,
    }
}

const fn upper_hex_digit(value: u8) -> u16 {
    UPPER_HEX_DIGITS[(value & 0x0F) as usize] as u16
}

/// The number of continuation bytes implied by a UTF-8 lead byte.
///
/// This reproduces ICU's `U8_COUNT_TRAIL_BYTES` as pinned in
/// `Source/WTF/icu/unicode/utf8.h`: bytes outside `0xC2..=0xF4` are not leads
/// and report zero. The callers add one to obtain the sequence length.
const fn utf8_trail_byte_count(lead: u8) -> usize {
    match lead {
        0xC2..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF4 => 3,
        _ => 0,
    }
}

const fn is_utf8_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// Decodes a short UTF-8 sequence with the validity rules of ICU's `U8_NEXT`.
///
/// `sequence.len()` is always the length implied by `sequence[0]` in the
/// decoder below. Returning `None` corresponds to `U8_NEXT` producing
/// `U_SENTINEL` for an ill-formed sequence.
fn decode_utf8(sequence: &[u8]) -> Option<u32> {
    let first = *sequence.first()?;

    if first < 0x80 {
        return (sequence.len() == 1).then_some(u32::from(first));
    }

    match first {
        0xC2..=0xDF => {
            if sequence.len() != 2 {
                return None;
            }
            let second = *sequence.get(1)?;
            if !is_utf8_continuation(second) {
                return None;
            }
            Some(((u32::from(first) & 0x1F) << 6) | u32::from(second & 0x3F))
        }
        0xE0..=0xEF => {
            if sequence.len() != 3 {
                return None;
            }
            let second = *sequence.get(1)?;
            let third = *sequence.get(2)?;
            let second_is_valid = match first {
                // Reject overlong forms and UTF-16 surrogate code points.
                0xE0 => (0xA0..=0xBF).contains(&second),
                0xED => (0x80..=0x9F).contains(&second),
                _ => is_utf8_continuation(second),
            };
            if !second_is_valid || !is_utf8_continuation(third) {
                return None;
            }
            Some(
                ((u32::from(first) & 0x0F) << 12)
                    | ((u32::from(second) & 0x3F) << 6)
                    | u32::from(third & 0x3F),
            )
        }
        0xF0..=0xF4 => {
            if sequence.len() != 4 {
                return None;
            }
            let second = *sequence.get(1)?;
            let third = *sequence.get(2)?;
            let fourth = *sequence.get(3)?;
            let second_is_valid = match first {
                // Reject overlong forms and values above U+10FFFF.
                0xF0 => (0x90..=0xBF).contains(&second),
                0xF4 => (0x80..=0x8F).contains(&second),
                _ => is_utf8_continuation(second),
            };
            if !second_is_valid || !is_utf8_continuation(third) || !is_utf8_continuation(fourth) {
                return None;
            }
            Some(
                ((u32::from(first) & 0x07) << 18)
                    | ((u32::from(second) & 0x3F) << 12)
                    | ((u32::from(third) & 0x3F) << 6)
                    | u32::from(fourth & 0x3F),
            )
        }
        _ => None,
    }
}

/// Encodes a Unicode scalar value as UTF-8 into `buffer`.
///
/// This mirrors `U8_APPEND_UNSAFE`; callers only pass values produced either
/// from a non-surrogate BMP code unit or from a validated surrogate pair.
fn encode_utf8(code_point: u32, buffer: &mut [u8; 4]) -> usize {
    if code_point <= 0x7F {
        buffer[0] = code_point as u8;
        1
    } else if code_point <= 0x7FF {
        buffer[0] = 0xC0 | ((code_point >> 6) as u8);
        buffer[1] = 0x80 | ((code_point & 0x3F) as u8);
        2
    } else if code_point <= 0xFFFF {
        buffer[0] = 0xE0 | ((code_point >> 12) as u8);
        buffer[1] = 0x80 | (((code_point >> 6) & 0x3F) as u8);
        buffer[2] = 0x80 | ((code_point & 0x3F) as u8);
        3
    } else {
        buffer[0] = 0xF0 | ((code_point >> 18) as u8);
        buffer[1] = 0x80 | (((code_point >> 12) & 0x3F) as u8);
        buffer[2] = 0x80 | (((code_point >> 6) & 0x3F) as u8);
        buffer[3] = 0x80 | ((code_point & 0x3F) as u8);
        4
    }
}

/// `JSC::encode` at `JSGlobalObjectFunctions.cpp:59`.
fn encode(input: &[u16], unescaped: &[bool; 128]) -> Result<Vec<u16>, UriError> {
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0;

    while index < input.len() {
        let unit = input[index];

        if unit < 0x80 && unescaped[usize::from(unit)] {
            output.push(unit);
            index += 1;
            continue;
        }

        // A trail surrogate without its lead is never a valid code point.
        if (0xDC00..=0xDFFF).contains(&unit) {
            return Err(UriError::IllegalUtf16Sequence);
        }

        let code_point = if (0xD800..=0xDBFF).contains(&unit) {
            let Some(&trail) = input.get(index + 1) else {
                return Err(UriError::IllegalUtf16Sequence);
            };
            if !(0xDC00..=0xDFFF).contains(&trail) {
                return Err(UriError::IllegalUtf16Sequence);
            }
            index += 2;
            0x10000 + ((u32::from(unit - 0xD800)) << 10) + u32::from(trail - 0xDC00)
        } else {
            index += 1;
            u32::from(unit)
        };

        let mut utf8 = [0u8; 4];
        let utf8_len = encode_utf8(code_point, &mut utf8);
        for &byte in &utf8[..utf8_len] {
            output.push(u16::from(b'%'));
            output.push(upper_hex_digit(byte >> 4));
            output.push(upper_hex_digit(byte));
        }
    }

    Ok(output)
}

/// `JSC::decode` at `JSGlobalObjectFunctions.cpp:151`, strict path only.
fn decode(input: &[u16], do_not_unescape: &[bool; 128]) -> Result<Vec<u16>, UriError> {
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0;

    while index < input.len() {
        let unit = input[index];

        if unit == u16::from(b'%') {
            let mut char_len = 0;
            let mut decoded = 0_u16;

            if index + 3 <= input.len()
                && is_ascii_hex_digit(input[index + 1])
                && is_ascii_hex_digit(input[index + 2])
            {
                let first = (hex_value(input[index + 1]) << 4) | hex_value(input[index + 2]);
                let sequence_len = 1 + utf8_trail_byte_count(first);

                if index + sequence_len * 3 <= input.len() {
                    char_len = sequence_len * 3;

                    let mut sequence = [0u8; 4];
                    sequence[0] = first;
                    for (offset, byte) in sequence.iter_mut().enumerate().take(sequence_len).skip(1)
                    {
                        let position = index + offset * 3;
                        if input[position] == u16::from(b'%')
                            && is_ascii_hex_digit(input[position + 1])
                            && is_ascii_hex_digit(input[position + 2])
                        {
                            *byte = (hex_value(input[position + 1]) << 4)
                                | hex_value(input[position + 2]);
                        } else {
                            char_len = 0;
                            break;
                        }
                    }

                    if char_len != 0 {
                        if let Some(code_point) = decode_utf8(&sequence[..sequence_len]) {
                            if code_point <= 0xFFFF {
                                decoded = code_point as u16;
                            } else {
                                let supplementary = code_point - 0x10000;
                                output.push(0xD800 + ((supplementary >> 10) as u16));
                                decoded = 0xDC00 + ((supplementary & 0x3FF) as u16);
                            }
                        } else {
                            char_len = 0;
                        }
                    }
                }
            }

            if char_len == 0 {
                return Err(UriError::MalformedUri);
            }

            // `decodeURI` leaves its reserved characters escaped. The check
            // only applies to single-byte escapes because every multi-byte
            // UTF-8 scalar is at least U+0080.
            if decoded >= 0x80 || !do_not_unescape[usize::from(decoded)] {
                output.push(decoded);
                index += char_len;
                continue;
            }
        }

        output.push(unit);
        index += 1;
    }

    Ok(output)
}

/// Implements JavaScript's `encodeURI`.
///
/// The result contains only ASCII code units. An unpaired surrogate in
/// `input` returns [`UriError::IllegalUtf16Sequence`].
pub fn encode_uri(input: &[u16]) -> Result<Vec<u16>, UriError> {
    encode(input, &ENCODE_URI_UNESCAPED)
}

/// Implements JavaScript's `encodeURIComponent`.
///
/// The result contains only ASCII code units. An unpaired surrogate in
/// `input` returns [`UriError::IllegalUtf16Sequence`].
pub fn encode_uri_component(input: &[u16]) -> Result<Vec<u16>, UriError> {
    encode(input, &ENCODE_URI_COMPONENT_UNESCAPED)
}

/// Implements JavaScript's `decodeURI`.
///
/// Percent escapes for the reserved characters `#$&+,/:;=?@` are preserved
/// verbatim, including the case of their hexadecimal digits. A malformed
/// escape or invalid UTF-8 sequence returns [`UriError::MalformedUri`].
pub fn decode_uri(input: &[u16]) -> Result<Vec<u16>, UriError> {
    decode(input, &DECODE_URI_RESERVED)
}

/// Implements JavaScript's `decodeURIComponent`.
///
/// Every valid percent escape is decoded. A malformed escape or invalid UTF-8
/// sequence returns [`UriError::MalformedUri`].
pub fn decode_uri_component(input: &[u16]) -> Result<Vec<u16>, UriError> {
    decode(input, &[false; 128])
}

#[cfg(test)]
mod tests {
    use super::{
        DECODE_URI_RESERVED, ENCODE_URI_COMPONENT_UNESCAPED, ENCODE_URI_UNESCAPED, UriError,
        decode_uri, decode_uri_component, encode_uri, encode_uri_component, escape, unescape,
    };

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn percent(byte: u8) -> Vec<u16> {
        format!("%{byte:02X}").encode_utf16().collect()
    }

    #[test]
    fn error_messages_match_javascript_core() {
        assert_eq!(
            UriError::IllegalUtf16Sequence.message(),
            "String contained an illegal UTF-16 sequence."
        );
        assert_eq!(UriError::MalformedUri.message(), "URI error");
        assert_eq!(
            UriError::IllegalUtf16Sequence.to_string(),
            "String contained an illegal UTF-16 sequence."
        );
        assert_eq!(UriError::MalformedUri.to_string(), "URI error");
    }

    #[test]
    fn empty_input_round_trips() {
        assert_eq!(encode_uri(&[]), Ok(Vec::new()));
        assert_eq!(encode_uri_component(&[]), Ok(Vec::new()));
        assert_eq!(decode_uri(&[]), Ok(Vec::new()));
        assert_eq!(decode_uri_component(&[]), Ok(Vec::new()));
    }

    #[test]
    fn encode_uri_handles_every_ascii_code_unit() {
        let mut input = Vec::new();
        let mut expected = Vec::new();

        for value in 0_u16..0x80 {
            input.push(value);
            if ENCODE_URI_UNESCAPED[usize::from(value)] {
                expected.push(value);
            } else {
                expected.extend(percent(value as u8));
            }
        }

        assert_eq!(encode_uri(&input), Ok(expected));
    }

    #[test]
    fn encode_uri_component_handles_every_ascii_code_unit() {
        let mut input = Vec::new();
        let mut expected = Vec::new();

        for value in 0_u16..0x80 {
            input.push(value);
            if ENCODE_URI_COMPONENT_UNESCAPED[usize::from(value)] {
                expected.push(value);
            } else {
                expected.extend(percent(value as u8));
            }
        }

        assert_eq!(encode_uri_component(&input), Ok(expected));
    }

    #[test]
    fn encode_preserves_uri_and_component_unreserved_sets() {
        let uri_unreserved =
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$&'()*+,-./:;=?@_~";
        let component_unreserved =
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!'()*-._~";

        assert_eq!(
            encode_uri(&utf16(uri_unreserved)),
            Ok(utf16(uri_unreserved))
        );
        assert_eq!(
            encode_uri_component(&utf16(component_unreserved)),
            Ok(utf16(component_unreserved))
        );
    }

    #[test]
    fn encode_escapes_uri_component_reserved_characters() {
        assert_eq!(
            encode_uri_component(&utf16(";/?:@&=+$,#[]")),
            Ok(utf16("%3B%2F%3F%3A%40%26%3D%2B%24%2C%23%5B%5D"))
        );
        assert_eq!(
            encode_uri(&utf16(";/?:@&=+$,#[]")),
            Ok(utf16(";/?:@&=+$,#%5B%5D"))
        );
    }

    #[test]
    fn encode_uses_uppercase_hexadecimal_and_utf8() {
        assert_eq!(encode_uri(&utf16(" ")), Ok(utf16("%20")));
        assert_eq!(encode_uri(&utf16("\u{00E9}")), Ok(utf16("%C3%A9")));
        assert_eq!(encode_uri(&utf16("\u{20AC}")), Ok(utf16("%E2%82%AC")));
        assert_eq!(encode_uri(&utf16("\u{FFFF}")), Ok(utf16("%EF%BF%BF")));
        assert_eq!(encode_uri(&utf16("\u{1F600}")), Ok(utf16("%F0%9F%98%80")));
    }

    #[test]
    fn encode_surrogate_pair_boundaries() {
        assert_eq!(encode_uri(&[0xD800, 0xDC00]), Ok(utf16("%F0%90%80%80")));
        assert_eq!(encode_uri(&[0xDBFF, 0xDFFF]), Ok(utf16("%F4%8F%BF%BF")));
        assert_eq!(
            encode_uri_component(&[0xD83D, 0xDE00]),
            Ok(utf16("%F0%9F%98%80"))
        );
    }

    #[test]
    fn encode_rejects_unpaired_surrogates() {
        let cases: &[&[u16]] = &[
            &[0xD800],
            &[0xDBFF],
            &[0xDC00],
            &[0xDFFF],
            &[0xD800, 0x0041],
            &[0xD800, 0xD800],
            &[0x0041, 0xDC00],
            &[0x0041, 0xDFFF, 0x0042],
        ];

        for input in cases {
            assert_eq!(
                encode_uri(input),
                Err(UriError::IllegalUtf16Sequence),
                "{input:?}"
            );
            assert_eq!(
                encode_uri_component(input),
                Err(UriError::IllegalUtf16Sequence),
                "{input:?}"
            );
        }
    }

    #[test]
    fn encode_all_non_surrogate_bmp_units() {
        for value in 0_u16..=0xFFFF {
            if (0xD800..=0xDFFF).contains(&value) {
                assert_eq!(
                    encode_uri(&[value]),
                    Err(UriError::IllegalUtf16Sequence),
                    "{value:04X}"
                );
                continue;
            }

            let expected = if value < 0x80 && ENCODE_URI_UNESCAPED[usize::from(value)] {
                vec![value]
            } else {
                let code_point = u32::from(value);
                let mut bytes = [0_u8; 4];
                let length = if code_point <= 0x7F {
                    bytes[0] = code_point as u8;
                    1
                } else if code_point <= 0x7FF {
                    bytes[0] = 0xC0 | ((code_point >> 6) as u8);
                    bytes[1] = 0x80 | ((code_point & 0x3F) as u8);
                    2
                } else {
                    bytes[0] = 0xE0 | ((code_point >> 12) as u8);
                    bytes[1] = 0x80 | (((code_point >> 6) & 0x3F) as u8);
                    bytes[2] = 0x80 | ((code_point & 0x3F) as u8);
                    3
                };
                bytes[..length]
                    .iter()
                    .flat_map(|&byte| percent(byte))
                    .collect()
            };

            assert_eq!(encode_uri(&[value]), Ok(expected), "{value:04X}");
        }
    }

    #[test]
    fn decode_component_decodes_every_single_byte_escape() {
        for value in 0_u16..=0xFF {
            let input = percent(value as u8);
            if value < 0x80 {
                assert_eq!(decode_uri_component(&input), Ok(vec![value]), "{value:04X}");
            } else {
                assert_eq!(
                    decode_uri_component(&input),
                    Err(UriError::MalformedUri),
                    "{value:04X}"
                );
            }
        }
    }

    #[test]
    fn decode_component_handles_every_two_byte_escape_pair() {
        for first in 0_u16..=0xFF {
            for second in 0_u16..=0xFF {
                let mut input = percent(first as u8);
                input.extend(percent(second as u8));

                let expected = if first < 0x80 {
                    if second < 0x80 {
                        Ok(vec![first, second])
                    } else {
                        Err(UriError::MalformedUri)
                    }
                } else if (0xC2..=0xDF).contains(&first) {
                    if (0x80..=0xBF).contains(&second) {
                        Ok(vec![((first & 0x1F) << 6) | (second & 0x3F)])
                    } else {
                        Err(UriError::MalformedUri)
                    }
                } else {
                    Err(UriError::MalformedUri)
                };

                assert_eq!(
                    decode_uri_component(&input),
                    expected,
                    "{first:02X} {second:02X}"
                );
            }
        }
    }

    #[test]
    fn decode_uri_preserves_every_reserved_single_byte_escape() {
        for value in 0_u16..=0xFF {
            let input = percent(value as u8);
            if value < 0x80 {
                if DECODE_URI_RESERVED[usize::from(value)] {
                    assert_eq!(decode_uri(&input), Ok(input), "{value:04X}");
                } else {
                    assert_eq!(decode_uri(&input), Ok(vec![value]), "{value:04X}");
                }
            } else {
                assert_eq!(
                    decode_uri(&input),
                    Err(UriError::MalformedUri),
                    "{value:04X}"
                );
            }
        }
    }

    #[test]
    fn decode_preserves_hex_digit_case_for_reserved_escapes() {
        assert_eq!(decode_uri(&utf16("%2f")), Ok(utf16("%2f")));
        assert_eq!(decode_uri(&utf16("%2F")), Ok(utf16("%2F")));
        assert_eq!(
            decode_uri(&utf16("%23%24%26%2b%2c%2f%3a%3b%3d%3f%40")),
            Ok(utf16("%23%24%26%2b%2c%2f%3a%3b%3d%3f%40"))
        );
        assert_eq!(
            decode_uri_component(&utf16("%23%24%26%2b%2c%2f%3a%3b%3d%3f%40")),
            Ok(utf16("#$&+,/:;=?@"))
        );
    }

    #[test]
    fn decode_utf8_two_byte_boundaries() {
        assert_eq!(decode_uri_component(&utf16("%C2%80")), Ok(vec![0x0080]));
        assert_eq!(decode_uri_component(&utf16("%DF%BF")), Ok(vec![0x07FF]));
        assert_eq!(decode_uri_component(&utf16("%C3%A9")), Ok(vec![0x00E9]));
        assert_eq!(
            decode_uri_component(&utf16("%C0%80")),
            Err(UriError::MalformedUri)
        );
        assert_eq!(
            decode_uri_component(&utf16("%C1%BF")),
            Err(UriError::MalformedUri)
        );
        assert_eq!(
            decode_uri_component(&utf16("%C2%7F")),
            Err(UriError::MalformedUri)
        );
    }

    #[test]
    fn decode_utf8_three_byte_boundaries() {
        assert_eq!(decode_uri_component(&utf16("%E0%A0%80")), Ok(vec![0x0800]));
        assert_eq!(decode_uri_component(&utf16("%ED%9F%BF")), Ok(vec![0xD7FF]));
        assert_eq!(decode_uri_component(&utf16("%EE%80%80")), Ok(vec![0xE000]));
        assert_eq!(decode_uri_component(&utf16("%EF%BF%BF")), Ok(vec![0xFFFF]));
        assert_eq!(decode_uri_component(&utf16("%E2%82%AC")), Ok(vec![0x20AC]));

        for malformed in [
            "%E0%80%80",
            "%E0%9F%BF",
            "%ED%A0%80",
            "%ED%BF%BF",
            "%E2%82",
            "%E2%FF%AC",
        ] {
            assert_eq!(
                decode_uri_component(&utf16(malformed)),
                Err(UriError::MalformedUri),
                "{malformed}"
            );
        }
    }

    #[test]
    fn decode_utf8_four_byte_boundaries() {
        assert_eq!(
            decode_uri_component(&utf16("%F0%90%80%80")),
            Ok(vec![0xD800, 0xDC00])
        );
        assert_eq!(
            decode_uri_component(&utf16("%F0%9F%98%80")),
            Ok(vec![0xD83D, 0xDE00])
        );
        assert_eq!(
            decode_uri_component(&utf16("%F4%8F%BF%BF")),
            Ok(vec![0xDBFF, 0xDFFF])
        );

        for malformed in [
            "%F0%80%80%80",
            "%F0%8F%BF%BF",
            "%F4%90%80%80",
            "%F5%80%80%80",
            "%F0%9F%98",
        ] {
            assert_eq!(
                decode_uri_component(&utf16(malformed)),
                Err(UriError::MalformedUri),
                "{malformed}"
            );
        }
    }

    #[test]
    fn decode_rejects_invalid_leads_and_truncation() {
        for malformed in [
            "%", "%4", "%41%", "%41%2", "%%41", "%G0", "%u0041", "%80", "%BF", "%C0%80", "%FE%80",
            "%FF",
        ] {
            assert_eq!(
                decode_uri(&utf16(malformed)),
                Err(UriError::MalformedUri),
                "{malformed}"
            );
            assert_eq!(
                decode_uri_component(&utf16(malformed)),
                Err(UriError::MalformedUri),
                "{malformed}"
            );
        }
    }

    #[test]
    fn decode_rejects_literal_characters_inside_a_multibyte_escape() {
        assert_eq!(
            decode_uri_component(&utf16("%C3é")),
            Err(UriError::MalformedUri)
        );
        assert_eq!(
            decode_uri_component(&utf16("%E2%82€")),
            Err(UriError::MalformedUri)
        );
    }

    #[test]
    fn decode_does_not_redecode_percent_escapes() {
        assert_eq!(decode_uri(&utf16("%25")), Ok(utf16("%")));
        assert_eq!(decode_uri(&utf16("%2541")), Ok(utf16("%41")));
        assert_eq!(decode_uri_component(&utf16("%2525")), Ok(utf16("%25")));
    }

    #[test]
    fn decode_preserves_literal_and_unpaired_utf16_units() {
        assert_eq!(decode_uri(&[0xD800]), Ok(vec![0xD800]));
        assert_eq!(
            decode_uri_component(&[0xDC00, 0xDFFF]),
            Ok(vec![0xDC00, 0xDFFF])
        );
        assert_eq!(
            decode_uri(&[0xD800, 0x0041, 0xDFFF]),
            Ok(vec![0xD800, 0x0041, 0xDFFF])
        );
        assert_eq!(decode_uri(&utf16("%41é")), Ok(vec![0x0041, 0x00E9]));
    }

    #[test]
    fn decode_handles_nul_and_adjacent_escapes() {
        assert_eq!(decode_uri(&utf16("%00%41")), Ok(vec![0x0000, 0x0041]));
        assert_eq!(
            decode_uri_component(&utf16("%C3%A9%C3%A9")),
            Ok(vec![0x00E9, 0x00E9])
        );
        assert_eq!(
            decode_uri_component(&utf16("a%F0%9F%98%80b")),
            Ok(vec![0x0061, 0xD83D, 0xDE00, 0x0062])
        );
    }

    #[test]
    fn valid_strings_round_trip_through_both_encoders() {
        let inputs = [
            "",
            "Hello, world!",
            ";/?:@&=+$,#[]",
            "é€𐀀😀",
            "\u{0000}\u{007F}\u{0080}\u{07FF}\u{0800}\u{FFFF}",
            "100% of %41 is not A",
        ];

        for text in inputs {
            let input = utf16(text);
            let uri_encoded = encode_uri(&input).expect("valid UTF-16");
            let component_encoded = encode_uri_component(&input).expect("valid UTF-16");
            assert_eq!(decode_uri(&uri_encoded), Ok(input.clone()), "{text:?}");
            assert_eq!(
                decode_uri_component(&component_encoded),
                Ok(input.clone()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn deterministic_fuzz_round_trips_and_rejects_only_unpaired_surrogates() {
        let mut state = 0x4D59_5DF4_D0F3_3173_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for _ in 0..10_000 {
            let length = (next() % 33) as usize;
            let input: Vec<u16> = (0..length).map(|_| next() as u16).collect();

            let mut has_unpaired = false;
            let mut index = 0;
            while index < input.len() {
                let unit = input[index];
                if (0xD800..=0xDBFF).contains(&unit) {
                    if input
                        .get(index + 1)
                        .is_some_and(|trail| (0xDC00..=0xDFFF).contains(trail))
                    {
                        index += 2;
                        continue;
                    }
                    has_unpaired = true;
                    break;
                }
                if (0xDC00..=0xDFFF).contains(&unit) {
                    has_unpaired = true;
                    break;
                }
                index += 1;
            }

            if has_unpaired {
                assert_eq!(
                    encode_uri(&input),
                    Err(UriError::IllegalUtf16Sequence),
                    "{input:?}"
                );
                assert_eq!(
                    encode_uri_component(&input),
                    Err(UriError::IllegalUtf16Sequence),
                    "{input:?}"
                );
            } else {
                let uri_encoded = encode_uri(&input).expect("valid UTF-16");
                let component_encoded = encode_uri_component(&input).expect("valid UTF-16");
                assert!(uri_encoded.iter().all(|&unit| unit < 0x80));
                assert!(component_encoded.iter().all(|&unit| unit < 0x80));
                assert_eq!(decode_uri(&uri_encoded), Ok(input.clone()));
                assert_eq!(decode_uri_component(&component_encoded), Ok(input));
            }
        }
    }

    #[test]
    fn deterministic_fuzz_decodes_valid_utf8_escapes() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for _ in 0..10_000 {
            let mut code_point = (next() % 0x11_0000) as u32;
            if (0xD800..=0xDFFF).contains(&code_point) {
                code_point = 0x20;
            }

            let mut bytes = [0_u8; 4];
            let length = if code_point <= 0x7F {
                bytes[0] = code_point as u8;
                1
            } else if code_point <= 0x7FF {
                bytes[0] = 0xC0 | ((code_point >> 6) as u8);
                bytes[1] = 0x80 | ((code_point & 0x3F) as u8);
                2
            } else if code_point <= 0xFFFF {
                bytes[0] = 0xE0 | ((code_point >> 12) as u8);
                bytes[1] = 0x80 | (((code_point >> 6) & 0x3F) as u8);
                bytes[2] = 0x80 | ((code_point & 0x3F) as u8);
                3
            } else {
                bytes[0] = 0xF0 | ((code_point >> 18) as u8);
                bytes[1] = 0x80 | (((code_point >> 12) & 0x3F) as u8);
                bytes[2] = 0x80 | (((code_point >> 6) & 0x3F) as u8);
                bytes[3] = 0x80 | ((code_point & 0x3F) as u8);
                4
            };

            let mut encoded = Vec::new();
            for &byte in &bytes[..length] {
                encoded.extend(percent(byte));
            }

            let expected = if code_point <= 0xFFFF {
                vec![code_point as u16]
            } else {
                let supplementary = code_point - 0x10000;
                vec![
                    0xD800 + ((supplementary >> 10) as u16),
                    0xDC00 + ((supplementary & 0x3FF) as u16),
                ]
            };

            assert_eq!(
                decode_uri_component(&encoded),
                Ok(expected),
                "{code_point:06X}"
            );
        }
    }

    #[test]
    fn long_inputs_expand_and_contract_correctly() {
        let input: Vec<u16> = utf16("\u{1F600}").repeat(1_000);
        let encoded = encode_uri(&input).expect("valid UTF-16");
        assert_eq!(encoded.len(), 12_000);
        assert_eq!(decode_uri(&encoded), Ok(input));
    }

    #[test]
    fn legacy_escape_round_trips_every_utf16_code_unit() {
        for unit in 0..=u16::MAX {
            let encoded = escape(&[unit]);
            assert_eq!(unescape(&encoded), vec![unit], "{unit:04X}");
        }
    }

    #[test]
    fn legacy_escape_and_unescape_follow_old_rules() {
        assert_eq!(escape(&utf16("abc*+-./@_")), utf16("abc*+-./@_"));
        assert_eq!(
            escape(&utf16(" ~\u{00A9}\u{0100}")),
            utf16("%20%7E%A9%u0100")
        );
        assert_eq!(escape(&[0xD800, 0xDC00]), utf16("%uD800%uDC00"));
        assert_eq!(unescape(&utf16("%u0041%42%2520")), utf16("AB%20"));
        assert_eq!(unescape(&utf16("%")), utf16("%"));
        assert_eq!(unescape(&utf16("%2")), utf16("%2"));
        assert_eq!(unescape(&utf16("%GG")), utf16("%GG"));
        assert_eq!(unescape(&utf16("%u12")), utf16("%u12"));
        assert_eq!(unescape(&utf16("%uZZZZ")), utf16("%uZZZZ"));
        assert_eq!(unescape(&utf16("%uD800")), vec![0xD800]);
    }
}
