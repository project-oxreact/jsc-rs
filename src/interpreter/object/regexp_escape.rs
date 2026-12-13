// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The `RegExp.escape`
// algorithm is adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpConstructor.cpp
//   Source/JavaScriptCore/parser/SourceCharacters.h
//   Source/WTF/wtf/ASCIICType.h
//
// Those files are available under the GNU Lesser General Public License,
// version 2 or later. See COPYING.LIB in this repository.
//
// Copyright (C) 2003-2026 Apple Inc. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! `RegExp.escape` over a string primitive.
//!
//! WebKit walks the argument as code points. Only the first code point of the
//! result is rewritten with an unpadded `\x` escape when it is an ASCII
//! alphanumeric; later alphanumerics stay literal. The regular-expression
//! syntax characters, the five control escapes, ASCII punctuation and BMP
//! whitespace or lone surrogates are escaped, while astral code points and
//! unescaped BMP characters pass through as their UTF-16 units.
//!
//! The output uses the same flat host string bound as the other direct string
//! builtins. A larger result is reported as [`Error::StringLimit`] before the
//! buffer grows past that bound.

use super::*;

/// Match the compiler's flat host string bound.
const ESCAPE_LIMIT: usize = 1 << 24;

const HEX: &[u8; 16] = b"0123456789abcdef";
const SYNTAX: &[u8] = b"^$\\.*+?()[]{}|/";
const PUNCTUATION: &[u8] = b",-=<>#&!%:;@~'`\"";

fn is_ascii_alphanumeric(code_point: u32) -> bool {
    matches!(
        code_point,
        0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A
    )
}

fn is_ascii_in(code_point: u32, characters: &[u8]) -> bool {
    u8::try_from(code_point).is_ok_and(|unit| characters.contains(&unit))
}

/// ECMAScript white space plus line terminators, as `isStrWhiteSpace` reads
/// the generated `whiteSpaceTable` and `isLineTerminator`.
fn is_str_white_space(code_point: u32) -> bool {
    matches!(
        code_point,
        0x0009 | 0x000A | 0x000B | 0x000C | 0x000D | 0x0020 | 0x00A0 | 0x1680 | 0x2000
            ..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

fn push_hex(output: &mut Vec<u16>, value: u32, width: usize) {
    for shift in (0..width).rev() {
        let digit = (value >> (shift * 4)) & 0xF;
        output.push(u16::from(HEX[digit as usize]));
    }
}

fn push_hex_escape(output: &mut Vec<u16>, marker: u8, value: u32, width: usize) {
    output.push(u16::from(b'\\'));
    output.push(u16::from(marker));
    push_hex(output, value, width);
}

fn push_control_escape(output: &mut Vec<u16>, marker: u8) {
    output.push(u16::from(b'\\'));
    output.push(u16::from(marker));
}

impl Runtime<'_> {
    /// `RegExp.escape(value)`. A non-string primitive or an object is rejected
    /// before any property or coercion is observed.
    pub(crate) fn regexp_escape(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        let flattened;
        let units: &[u16] = match value {
            R::String(units) => {
                if units.len() > ESCAPE_LIMIT {
                    return Err(Error::StringLimit);
                }
                units.as_ref()
            }
            R::Rope(rope) => {
                if rope.len() > ESCAPE_LIMIT {
                    return Err(Error::StringLimit);
                }
                flattened = rope.flatten(ESCAPE_LIMIT).map_err(|_| Error::StringLimit)?;
                &flattened
            }
            _ => {
                return Err(self.throw_type_error("RegExp.escape requires a string", site));
            }
        };

        let mut output = Vec::with_capacity(units.len());
        let mut index = 0;
        while index < units.len() {
            // Every branch below appends at most six units.
            if output.len() > ESCAPE_LIMIT - 6 {
                return Err(Error::StringLimit);
            }

            let first = units[index];
            index += 1;
            let mut code_point = u32::from(first);
            if (0xD800..=0xDBFF).contains(&first)
                && index < units.len()
                && (0xDC00..=0xDFFF).contains(&units[index])
            {
                let second = units[index];
                index += 1;
                code_point =
                    0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00);
            }

            if output.is_empty() && is_ascii_alphanumeric(code_point) {
                let width = if code_point > 0xF { 2 } else { 1 };
                push_hex_escape(&mut output, b'x', code_point, width);
                continue;
            }

            if is_ascii_in(code_point, SYNTAX) {
                output.push(u16::from(b'\\'));
                output.push(code_point as u16);
                continue;
            }

            match code_point {
                0x09 => push_control_escape(&mut output, b't'),
                0x0A => push_control_escape(&mut output, b'n'),
                0x0B => push_control_escape(&mut output, b'v'),
                0x0C => push_control_escape(&mut output, b'f'),
                0x0D => push_control_escape(&mut output, b'r'),
                _ => {
                    if is_ascii_in(code_point, PUNCTUATION)
                        || (code_point <= 0xFFFF
                            && (is_str_white_space(code_point)
                                || (0xD800..=0xDFFF).contains(&code_point)))
                    {
                        if code_point <= 0xFF {
                            push_hex_escape(&mut output, b'x', code_point, 2);
                        } else {
                            push_hex_escape(&mut output, b'u', code_point, 4);
                        }
                    } else if code_point <= 0xFFFF {
                        output.push(code_point as u16);
                    } else {
                        let value = code_point - 0x10000;
                        output.push(0xD800 + (value >> 10) as u16);
                        output.push(0xDC00 + (value & 0x3FF) as u16);
                    }
                }
            }
        }

        Ok(R::String(output.into()))
    }
}
