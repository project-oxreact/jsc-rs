// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/wasm/WasmParser.h (ParserBase and Parser)
//   Source/WTF/wtf/LEBDecoder.h (via leb_decoder)
//   Source/WTF/wtf/unicode/UTF8Conversion.cpp (checkUTF8WithoutUTF16Length
//     is a strict UTF-8 validation; str::from_utf8 is used for it here)
//
// Copyright (C) 2016-2017 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Rust adaptation: Copyright (c) 2026, jsc-rs contributors, under the BSD
// 3-Clause license in the LICENSE file at the root of this repository.
//! Cursor and primitive readers of the WebAssembly binary parser.
//!
//! [`Reader`] combines `JSC::Wasm::ParserBase` (the primitives that work on a
//! `pc` span) with the `withCursor` wrapper of `JSC::Wasm::Parser`, which keeps
//! the byte offset between calls. Primitives that need module state
//! (`parseValueType`, `parseRefType`, `parseHeapType`, `parseExternalKind`) are
//! not part of this layer.
//!
//! As in the C++ code, a failed read can still move the cursor, and the
//! parser's error messages report that position. The documentation of each
//! method says where the cursor ends up on failure.

use super::leb_decoder::{SignedLeb, UnsignedLeb, decode_int_multi_byte, decode_uint_multi_byte};

/// Reads a variable-length number with the single-byte fast path of
/// `ParserBase::parseVarInt`. Moves `pc` past the bytes examined even when the
/// number is malformed, but not when `pc` is empty.
fn parse_var_uint<T: UnsignedLeb>(pc: &mut &[u8]) -> Option<T> {
    let &first_byte = pc.first()?;
    if first_byte & 0x80 == 0 {
        *pc = &pc[1..];
        return Some(T::from_bits(u64::from(first_byte)));
    }
    let (result, bytes_consumed) = decode_uint_multi_byte::<T>(pc, 0);
    *pc = &pc[bytes_consumed..];
    result
}

/// Signed counterpart of [`parse_var_uint`].
fn parse_var_int<T: SignedLeb>(pc: &mut &[u8]) -> Option<T> {
    let &first_byte = pc.first()?;
    if first_byte & 0x80 == 0 {
        *pc = &pc[1..];
        let value = (((first_byte << 1) as i8) >> 1) as i64;
        return Some(T::from_bits(value as u64));
    }
    let (result, bytes_consumed) = decode_int_multi_byte::<T>(pc, 0);
    *pc = &pc[bytes_consumed..];
    result
}

/// Interprets a byte as an `int7`: a one-byte signed LEB128 number.
fn int7_from_byte(byte: u8) -> Option<i8> {
    let value = if byte & 0x40 != 0 { byte | 0x80 } else { byte } as i8;
    (byte & 0x80 == 0).then_some(value)
}

/// A cursor over a WebAssembly binary.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    source: &'a [u8],
    // Invariant: `offset <= source.len()`.
    offset: usize,
}

impl<'a> Reader<'a> {
    /// Creates a reader positioned at the start of `source`.
    pub const fn new(source: &'a [u8]) -> Self {
        Self { source, offset: 0 }
    }

    /// The whole binary being read.
    pub const fn source(&self) -> &'a [u8] {
        self.source
    }

    /// The current byte offset into [`source`](Self::source).
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// The bytes not yet read.
    pub fn remaining(&self) -> &'a [u8] {
        &self.source[self.offset..]
    }

    /// Whether every byte has been read.
    pub fn at_end(&self) -> bool {
        self.offset == self.source.len()
    }

    /// Runs `f` on the unread bytes and moves the cursor to wherever `f` left
    /// them, whether or not `f` succeeded.
    fn with_cursor<R>(&mut self, f: impl FnOnce(&mut &'a [u8]) -> R) -> R {
        let mut pc = self.remaining();
        let result = f(&mut pc);
        self.offset = self.source.len() - pc.len();
        result
    }

    /// Formats a parse error the way `ParserBase::fail` does, with the current
    /// offset.
    pub fn fail(&self, message: &str) -> String {
        format!(
            "WebAssembly.Module doesn't parse at byte {}: {message}",
            self.offset
        )
    }

    /// Consumes `c` if it is the next byte. Does not move on mismatch.
    #[must_use]
    pub fn consume_character(&mut self, c: u8) -> bool {
        self.with_cursor(|pc| match pc.split_first() {
            Some((&first, rest)) if first == c => {
                *pc = rest;
                true
            }
            _ => false,
        })
    }

    /// Consumes `string` (an ASCII literal) if it is next. Does not move on
    /// mismatch. As in the C++ code, an empty `string` fails at the end of the
    /// input and succeeds elsewhere.
    #[must_use]
    pub fn consume_string(&mut self, string: &str) -> bool {
        self.with_cursor(|pc| {
            if pc.is_empty() {
                return false;
            }
            match pc.strip_prefix(string.as_bytes()) {
                Some(rest) => {
                    *pc = rest;
                    true
                }
                None => false,
            }
        })
    }

    /// Consumes `length` bytes that form well-formed UTF-8 and returns them
    /// as a string. A zero `length` succeeds without reading anything. Does
    /// not move when fewer than `length` bytes remain or the bytes are not
    /// valid UTF-8.
    #[must_use]
    pub fn consume_utf8_string(&mut self, length: usize) -> Option<&'a str> {
        self.with_cursor(|pc| {
            let (bytes, rest) = pc.split_at_checked(length)?;
            let string = str::from_utf8(bytes).ok()?;
            *pc = rest;
            Some(string)
        })
    }

    /// Reads a `varuint1`: a LEB128 `u32` that must be 0 or 1. Moves past the
    /// number even if it is out of range.
    #[must_use]
    pub fn parse_var_uint1(&mut self) -> Option<u8> {
        let value = self.parse_var_uint32()?;
        u8::try_from(value).ok().filter(|&bit| bit <= 1)
    }

    /// Reads an `int7`: one byte, sign-extended from bit 6, whose bit 7 must be
    /// clear. Moves one byte even if bit 7 is set.
    #[must_use]
    pub fn parse_int7(&mut self) -> Option<i8> {
        self.with_cursor(|pc| {
            let (&byte, rest) = pc.split_first()?;
            *pc = rest;
            int7_from_byte(byte)
        })
    }

    /// [`parse_int7`](Self::parse_int7) without moving the cursor.
    #[must_use]
    pub fn peek_int7(&self) -> Option<i8> {
        self.remaining()
            .first()
            .and_then(|&byte| int7_from_byte(byte))
    }

    /// Reads a `uint7`: one byte below `0x80`. Moves one byte even if it is
    /// `0x80` or above.
    #[must_use]
    pub fn parse_uint7(&mut self) -> Option<u8> {
        self.with_cursor(|pc| {
            let (&byte, rest) = pc.split_first()?;
            *pc = rest;
            (byte < 0x80).then_some(byte)
        })
    }

    /// The next byte, without moving the cursor.
    #[must_use]
    pub fn peek_uint8(&self) -> Option<u8> {
        self.remaining().first().copied()
    }

    /// Reads one byte.
    #[must_use]
    pub fn parse_uint8(&mut self) -> Option<u8> {
        self.with_cursor(|pc| {
            let (&byte, rest) = pc.split_first()?;
            *pc = rest;
            Some(byte)
        })
    }

    /// Reads a fixed-width little-endian `u32`. Does not move when fewer than
    /// four bytes remain.
    #[must_use]
    pub fn parse_uint32(&mut self) -> Option<u32> {
        self.with_cursor(|pc| {
            let (&bytes, rest) = pc.split_first_chunk::<4>()?;
            *pc = rest;
            Some(u32::from_le_bytes(bytes))
        })
    }

    /// Reads a fixed-width little-endian `u64`. Does not move when fewer than
    /// eight bytes remain.
    #[must_use]
    pub fn parse_uint64(&mut self) -> Option<u64> {
        self.with_cursor(|pc| {
            let (&bytes, rest) = pc.split_first_chunk::<8>()?;
            *pc = rest;
            Some(u64::from_le_bytes(bytes))
        })
    }

    /// Reads the 16 immediate bytes of a `v128` constant or shuffle. Does not
    /// move when fewer than 16 bytes remain.
    #[must_use]
    pub fn parse_imm_byte_array16(&mut self) -> Option<[u8; 16]> {
        self.with_cursor(|pc| {
            let (&bytes, rest) = pc.split_first_chunk::<16>()?;
            *pc = rest;
            Some(bytes)
        })
    }

    /// Reads a LEB128 `u32`. Noncanonical encodings of up to five bytes are
    /// accepted. On a malformed number the cursor moves past the bytes
    /// examined (at most five); on empty input it does not move.
    #[must_use]
    pub fn parse_var_uint32(&mut self) -> Option<u32> {
        self.with_cursor(parse_var_uint::<u32>)
    }

    /// [`parse_var_uint32`](Self::parse_var_uint32) without moving the cursor.
    #[must_use]
    pub fn peek_var_uint32(&self) -> Option<u32> {
        parse_var_uint::<u32>(&mut self.remaining())
    }

    /// Reads a LEB128 `u64`; see [`parse_var_uint32`](Self::parse_var_uint32).
    /// At most ten bytes are examined.
    #[must_use]
    pub fn parse_var_uint64(&mut self) -> Option<u64> {
        self.with_cursor(parse_var_uint::<u64>)
    }

    /// Reads a signed LEB128 `i32`; see
    /// [`parse_var_uint32`](Self::parse_var_uint32).
    #[must_use]
    pub fn parse_var_int32(&mut self) -> Option<i32> {
        self.with_cursor(parse_var_int::<i32>)
    }

    /// Reads a signed LEB128 `i64`; see
    /// [`parse_var_uint32`](Self::parse_var_uint32).
    #[must_use]
    pub fn parse_var_int64(&mut self) -> Option<i64> {
        self.with_cursor(parse_var_int::<i64>)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_basics() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.offset(), 0);
        assert!(!reader.at_end());
        assert_eq!(reader.peek_uint8(), Some(1));
        assert_eq!(reader.offset(), 0);
        assert_eq!(reader.parse_uint8(), Some(1));
        assert_eq!(reader.remaining(), [2, 3]);
        assert_eq!(reader.source(), [1, 2, 3]);
        assert_eq!(reader.parse_uint8(), Some(2));
        assert_eq!(reader.parse_uint8(), Some(3));
        assert!(reader.at_end());
        assert_eq!(reader.parse_uint8(), None);
        assert_eq!(reader.peek_uint8(), None);
        assert_eq!(reader.offset(), 3);
    }

    #[test]
    fn fixed_width_integers_are_little_endian() {
        let mut reader = Reader::new(&[0x78, 0x56, 0x34, 0x12, 1, 2, 3, 4, 5, 6, 7, 0x80]);
        assert_eq!(reader.parse_uint32(), Some(0x1234_5678));
        assert_eq!(reader.offset(), 4);
        assert_eq!(reader.parse_uint64(), Some(0x8007_0605_0403_0201));
        assert!(reader.at_end());
    }

    #[test]
    fn short_fixed_width_reads_fail_without_moving() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.parse_uint32(), None);
        assert_eq!(reader.parse_uint64(), None);
        assert_eq!(reader.parse_imm_byte_array16(), None);
        assert_eq!(reader.offset(), 0);
        let mut reader = Reader::new(&[0; 7]);
        assert_eq!(reader.parse_uint64(), None);
        assert_eq!(reader.offset(), 0);
    }

    #[test]
    fn imm_byte_array16() {
        let bytes: Vec<u8> = (0..17).collect();
        let mut reader = Reader::new(&bytes);
        let array = reader.parse_imm_byte_array16().unwrap();
        assert_eq!(array.as_slice(), &bytes[..16]);
        assert_eq!(reader.offset(), 16);
        assert_eq!(reader.parse_imm_byte_array16(), None);
        assert_eq!(reader.offset(), 16);
    }

    #[test]
    fn var_uint32_accepts_noncanonical_encodings() {
        let mut reader = Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x00, 0x05, 0xe5, 0x8e, 0x26]);
        assert_eq!(reader.parse_var_uint32(), Some(0));
        assert_eq!(reader.offset(), 5);
        assert_eq!(reader.parse_var_uint32(), Some(5));
        assert_eq!(reader.parse_var_uint32(), Some(624485));
        assert!(reader.at_end());
    }

    #[test]
    fn var_ints_cover_all_widths() {
        let mut reader = Reader::new(&[0x7f, 0xff, 0x00, 0x80, 0x7f]);
        assert_eq!(reader.parse_var_int32(), Some(-1));
        assert_eq!(reader.parse_var_int32(), Some(127));
        assert_eq!(reader.parse_var_int64(), Some(-128));
        let mut reader = Reader::new(&[0xff; 9]);
        assert_eq!(reader.parse_var_uint64(), None);
        assert_eq!(reader.offset(), 9);
        let mut bytes = vec![0xff; 9];
        bytes.push(0x01);
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.parse_var_uint64(), Some(u64::MAX));
        assert!(reader.at_end());
    }

    #[test]
    fn malformed_varints_leave_the_cursor_where_the_errors_report_it() {
        // Overlong: five bytes are examined.
        let mut reader = Reader::new(&[0x80; 8]);
        assert_eq!(reader.parse_var_uint32(), None);
        assert_eq!(reader.offset(), 5);
        // Overflowing terminal byte: the whole number is consumed.
        let mut reader = Reader::new(&[0xff, 0xff, 0xff, 0xff, 0x1f, 0x00]);
        assert_eq!(reader.parse_var_int32(), None);
        assert_eq!(reader.offset(), 5);
        // Truncated: everything left is consumed.
        let mut reader = Reader::new(&[0x01, 0x80, 0x80]);
        assert_eq!(reader.parse_var_uint32(), Some(1));
        assert_eq!(reader.parse_var_uint32(), None);
        assert_eq!(reader.offset(), 3);
        // Empty: no move.
        assert_eq!(reader.parse_var_uint32(), None);
        assert_eq!(reader.parse_var_int64(), None);
        assert_eq!(reader.offset(), 3);
    }

    #[test]
    fn peek_var_uint32_does_not_move() {
        let reader = Reader::new(&[0xe5, 0x8e, 0x26, 0x00]);
        assert_eq!(reader.peek_var_uint32(), Some(624485));
        assert_eq!(reader.offset(), 0);
        assert_eq!(Reader::new(&[0x80]).peek_var_uint32(), None);
        assert_eq!(Reader::new(&[]).peek_var_uint32(), None);
    }

    #[test]
    fn var_uint1() {
        let mut reader = Reader::new(&[0, 1, 2, 0x80, 0x00, 0x81, 0x00]);
        assert_eq!(reader.parse_var_uint1(), Some(0));
        assert_eq!(reader.parse_var_uint1(), Some(1));
        // Out of range, but the number was consumed.
        assert_eq!(reader.parse_var_uint1(), None);
        assert_eq!(reader.offset(), 3);
        // Noncanonical zero and one are accepted.
        assert_eq!(reader.parse_var_uint1(), Some(0));
        assert_eq!(reader.parse_var_uint1(), Some(1));
        assert_eq!(reader.parse_var_uint1(), None);
        assert_eq!(
            Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x10]).parse_var_uint1(),
            None
        );
    }

    #[test]
    fn int7() {
        for byte in 0..=255u8 {
            let bytes = [byte, 0x55];
            let mut reader = Reader::new(&bytes);
            let expected = match byte {
                0x00..=0x3f => Some(byte as i8),
                0x40..=0x7f => Some((byte | 0x80) as i8),
                _ => None,
            };
            assert_eq!(reader.peek_int7(), expected, "peek {byte:#x}");
            assert_eq!(reader.offset(), 0);
            assert_eq!(reader.parse_int7(), expected, "parse {byte:#x}");
            // The byte is consumed even when it is rejected.
            assert_eq!(reader.offset(), 1);
        }
        assert_eq!(Reader::new(&[0x40]).parse_int7(), Some(-64));
        assert_eq!(Reader::new(&[0x7f]).parse_int7(), Some(-1));
        assert_eq!(Reader::new(&[0x7e]).parse_int7(), Some(-2));
        let mut empty = Reader::new(&[]);
        assert_eq!(empty.parse_int7(), None);
        assert_eq!(empty.peek_int7(), None);
    }

    #[test]
    fn uint7() {
        let mut reader = Reader::new(&[0x7f, 0x80, 0xff, 0x00]);
        assert_eq!(reader.parse_uint7(), Some(0x7f));
        assert_eq!(reader.parse_uint7(), None);
        assert_eq!(reader.offset(), 2);
        assert_eq!(reader.parse_uint7(), None);
        assert_eq!(reader.parse_uint7(), Some(0));
        assert_eq!(reader.parse_uint7(), None);
        assert_eq!(reader.offset(), 4);
    }

    #[test]
    fn consume_character_and_string() {
        let mut reader = Reader::new(b"\0asm\x01\0\0\0");
        assert!(!reader.consume_character(b'a'));
        assert!(reader.consume_character(0));
        assert!(!reader.consume_string("asx"));
        assert_eq!(reader.offset(), 1, "a failed match does not move");
        assert!(reader.consume_string("asm"));
        assert_eq!(reader.offset(), 4);
        assert!(!reader.consume_string("\u{1}\0\0\0\0"));
        assert_eq!(reader.offset(), 4);
        assert!(reader.consume_string("\u{1}\0\0\0"));
        assert!(reader.at_end());
        assert!(!reader.consume_character(0));
        assert!(!reader.consume_string("x"));
    }

    #[test]
    fn consume_empty_string_quirk_matches_upstream() {
        // `consumeString` rejects before looking at the literal when the input
        // is exhausted, so an empty literal succeeds only mid-stream.
        assert!(Reader::new(&[1]).consume_string(""));
        assert!(!Reader::new(&[]).consume_string(""));
    }

    #[test]
    fn consume_utf8_string() {
        let mut reader = Reader::new("héllo, wörld".as_bytes());
        assert_eq!(reader.consume_utf8_string(0), Some(""));
        assert_eq!(reader.offset(), 0);
        assert_eq!(reader.consume_utf8_string(6), Some("héllo"));
        assert_eq!(reader.offset(), 6);
        // Not enough bytes.
        assert_eq!(reader.consume_utf8_string(100), None);
        assert_eq!(reader.offset(), 6);
        // Four bytes would split the two-byte "ö".
        assert_eq!(reader.consume_utf8_string(4), None);
        assert_eq!(reader.offset(), 6);
        assert_eq!(reader.consume_utf8_string(5), Some(", wö"));
        assert_eq!(reader.consume_utf8_string(3), Some("rld"));
        assert!(reader.at_end());
    }

    #[test]
    fn consume_utf8_string_rejects_ill_formed_sequences() {
        let ill_formed: [&[u8]; 8] = [
            &[0xff],
            &[0xc0, 0x80],             // overlong NUL
            &[0xe0, 0x80, 0x80],       // overlong
            &[0xed, 0xa0, 0x80],       // UTF-16 surrogate
            &[0xf4, 0x90, 0x80, 0x80], // above U+10FFFF
            &[0x80],                   // lone continuation
            &[0xe2, 0x82],             // truncated
            &[0xf0, 0x9f, 0x98],       // truncated
        ];
        for bytes in ill_formed {
            let mut reader = Reader::new(bytes);
            assert_eq!(
                reader.consume_utf8_string(bytes.len()),
                None,
                "{bytes:02x?}"
            );
            assert_eq!(reader.offset(), 0);
        }
        let mut reader = Reader::new("a€😀".as_bytes());
        assert_eq!(reader.consume_utf8_string(8), Some("a€😀"));
    }

    #[test]
    fn fail_formats_like_the_parser() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.parse_uint8(), Some(1));
        assert_eq!(
            reader.fail("bad thing"),
            "WebAssembly.Module doesn't parse at byte 1: bad thing"
        );
    }
}
