// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the Uint8Array hex codecs from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewConstructor.cpp
//     decodeHexImpl
//     decodeHex
//     uint8ArrayConstructorFromHex
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototype.cpp
//     uint8ArrayPrototypeSetFromHex
//     uint8ArrayPrototypeToHex
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those files are covered by the following notice:
//
/*
 * Copyright (C) 2024 Devin Rousso <webkit@devinrousso.com>. All rights reserved.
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

//! The `Uint8Array` hex codecs: `Uint8Array.fromHex`,
//! `Uint8Array.prototype.setFromHex` and `Uint8Array.prototype.toHex`.
//!
//! These port `decodeHexImpl`, `uint8ArrayConstructorFromHex`,
//! `uint8ArrayPrototypeSetFromHex` and `uint8ArrayPrototypeToHex` from the
//! pinned JavaScriptCore. Decoding walks the string's UTF-16 code units two
//! at a time straight into the destination's existing bytes, so a rejected
//! character leaves the bytes decoded so far written (an observable partial
//! write for `setFromHex`); every failure is a `SyntaxError` and every wrong
//! receiver or argument type a `TypeError`, with the pinned messages.
//! Encoding writes lowercase digits into a buffer sized once as twice the
//! view length. The scalar SIMD paths of the original decode and encode the
//! same pairs here, character by character, so both Latin-1 and two-byte
//! strings behave identically.

use super::{ArrayBuffer, Error, RangeError, TypeError, TypedArray};

/// The digits `toHex` writes, `radixDigits` of the pinned source: lowercase.
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// The nibble value of one code unit, or `None` for a non-hex character:
/// `parseDigit(unit, 16)` of the pinned source.
fn hex_nibble(unit: u16) -> Option<u8> {
    let digit = match unit {
        0x30..=0x39 => unit - 0x30,
        0x61..=0x66 => unit - 0x61 + 10,
        0x41..=0x46 => unit - 0x41 + 10,
        _ => return None,
    };
    Some(u8::try_from(digit).unwrap_or(0))
}

/// The failures of the hex codecs, with the pinned error names and messages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HexError {
    /// The argument of `fromHex` or `setFromHex` is not a string.
    RequiresString,
    /// The string's length is odd.
    OddLength,
    /// A code unit within the decoded prefix is not a hexadecimal digit.
    InvalidCharacter,
    /// The receiver of a prototype method is not a `Uint8Array`.
    NotUint8Array,
    /// The receiver's buffer is detached or the view is out of bounds.
    OutOfBounds,
}

impl HexError {
    /// The pinned error name: `TypeError` for the type checks, `SyntaxError`
    /// for the string content checks.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::RequiresString | Self::NotUint8Array | Self::OutOfBounds => "TypeError",
            Self::OddLength | Self::InvalidCharacter => "SyntaxError",
        }
    }

    /// The pinned message. `context` is `Uint8Array.fromHex`,
    /// `Uint8Array.prototype.setFromHex` or `Uint8Array.prototype.toHex`.
    #[must_use]
    pub fn message(self, context: &str) -> String {
        match self {
            Self::RequiresString => format!("{context} requires a string"),
            Self::OddLength => format!("{context} requires a string of even length"),
            Self::InvalidCharacter => {
                format!("{context} requires a string containing only \"0123456789abcdefABCDEF\"")
            }
            Self::NotUint8Array => format!("{context} requires that |this| be a Uint8Array"),
            Self::OutOfBounds => super::TypeError::Detached.to_string(),
        }
    }
}

/// Decodes `units` two code units at a time, exactly like the scalar tail of
/// `decodeHexImpl`. `write` receives the byte each pair produces, in order,
/// before the next pair is read, so a rejected character leaves every earlier
/// byte written (the observable partial write of `setFromHex`).
///
/// Returns `Err(index)` with the offset of the first rejected code unit.
fn decode_hex(units: &[u16], mut write: impl FnMut(u8)) -> Result<(), usize> {
    let (pairs, remainder) = units.as_chunks::<2>();
    debug_assert!(remainder.is_empty());
    for (offset, pair) in pairs.iter().enumerate() {
        match (hex_nibble(pair[0]), hex_nibble(pair[1])) {
            (Some(tens), Some(ones)) => write((tens << 4) | ones),
            // The pinned loop reports the cursor at the bad character.
            (None, _) => return Err(offset * 2),
            (Some(_), None) => return Err(offset * 2 + 1),
        }
    }
    Ok(())
}

impl TypedArray {
    /// `Uint8Array.prototype.toHex`: the view's bytes as lowercase hex.
    ///
    /// A detached or out-of-bounds view raises [`TypeError::Detached`]; an
    /// empty view encodes as the empty string. The result is sized once as
    /// twice the length, so no unbounded intermediate allocation happens.
    pub fn to_hex(&self) -> Result<Vec<u16>, Error> {
        if self.is_out_of_bounds() {
            return Err(TypeError::Detached.into());
        }
        let length = self.length();
        let result_length = length
            .checked_mul(2)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let mut encoded = Vec::new();
        encoded
            .try_reserve_exact(result_length)
            .map_err(|_| RangeError::LengthOutOfRangeOfBuffer)?;
        let bytes = self
            .raw_bytes(0, length)
            .ok_or(Error::from(TypeError::Detached))?;
        for byte in bytes.iter() {
            encoded.push(u16::from(HEX_DIGITS[usize::from(byte >> 4)]));
            encoded.push(u16::from(HEX_DIGITS[usize::from(byte & 0xf)]));
        }
        Ok(encoded)
    }

    /// `Uint8Array.prototype.setFromHex(string)`: decode the hex string into
    /// this view's own bytes, writing at most as many bytes as the view holds.
    ///
    /// Returns `(read, written)`, the code units consumed and the bytes
    /// written. A detached or out-of-bounds view raises `OutOfBounds` before
    /// the string is examined. Bytes decoded before a rejected character
    /// stay written, exactly as the pinned scalar loop does.
    pub fn set_from_hex(&self, units: &[u16]) -> Result<(usize, usize), HexError> {
        if self.is_out_of_bounds() {
            return Err(HexError::OutOfBounds);
        }
        if !units.len().is_multiple_of(2) {
            return Err(HexError::OddLength);
        }
        let written = (units.len() / 2).min(self.length());
        let read = written * 2;
        // The pinned scalar loop writes each byte as it decodes it, so the
        // bytes decoded before a rejected character stay written.
        let mut produced = 0usize;
        let result = decode_hex(&units[..read], |byte| {
            // The range was validated against the current length above.
            if self.write_view_bytes(produced, &mut [byte]) {
                produced += 1;
            }
        });
        debug_assert!(result.is_ok() || produced == result.unwrap_err() / 2);
        result.map_err(|_| HexError::InvalidCharacter)?;
        Ok((read, written))
    }
}

/// `Uint8Array.fromHex(string)`: a fresh `Uint8Array` over a new zeroed
/// buffer of `units.len() / 2` bytes, filled by the same in-place decoder.
pub fn from_hex(units: &[u16]) -> Result<TypedArray, HexError> {
    if !units.len().is_multiple_of(2) {
        return Err(HexError::OddLength);
    }
    let count = units.len() / 2;
    let buffer = ArrayBuffer::new(count);
    let view = TypedArray::new(&buffer, super::ElementType::Uint8, 0, Some(count))
        .map_err(|_| HexError::OutOfBounds)?;
    let mut produced = 0usize;
    let result = decode_hex(units, |byte| {
        if view.write_view_bytes(produced, &mut [byte]) {
            produced += 1;
        }
    });
    debug_assert!(result.is_ok() || produced == result.unwrap_err() / 2);
    result.map_err(|_| HexError::InvalidCharacter)?;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn text(units: &[u16]) -> String {
        String::from_utf16_lossy(units)
    }

    fn hex_of(view: &TypedArray) -> String {
        text(&view.to_hex().unwrap())
    }

    #[test]
    fn from_hex_round_trips_every_byte() {
        let mut source = String::new();
        for byte in 0..=255u8 {
            source.push_str(&format!("{byte:02x}"));
        }
        let view = from_hex(&units(&source)).unwrap();
        assert_eq!(view.length(), 256);
        assert_eq!(hex_of(&view), source);
        // Uppercase digits decode the same.
        let upper = source.to_uppercase();
        assert_eq!(hex_of(&from_hex(&units(&upper)).unwrap()), source);
    }

    #[test]
    fn from_hex_accepts_empty_and_rejects_odd_and_malformed() {
        let empty = from_hex(&[]).unwrap();
        assert_eq!(empty.length(), 0);
        assert_eq!(hex_of(&empty), "");
        assert_eq!(from_hex(&units("abc")).err(), Some(HexError::OddLength));
        assert_eq!(
            from_hex(&units("0g")).err(),
            Some(HexError::InvalidCharacter)
        );
        assert_eq!(
            from_hex(&units("g0")).err(),
            Some(HexError::InvalidCharacter)
        );
        assert_eq!(
            from_hex(&units("0 ")).err(),
            Some(HexError::InvalidCharacter)
        );
        // A non-Latin-1 unit is not a hex digit either way.
        assert_eq!(
            from_hex(&units("0Ā")).err(),
            Some(HexError::InvalidCharacter)
        );
        assert_eq!(
            from_hex(&units("Ā0")).err(),
            Some(HexError::InvalidCharacter)
        );
    }

    #[test]
    fn set_from_hex_writes_into_the_existing_view() {
        let buffer = ArrayBuffer::new(8);
        let view = TypedArray::new(&buffer, super::super::ElementType::Uint8, 2, Some(4)).unwrap();
        let (read, written) = view.set_from_hex(&units("00ff10")).unwrap();
        assert_eq!((read, written), (6, 3));
        assert_eq!(hex_of(&view), "00ff1000");
        // The bytes outside the view are untouched.
        let whole = TypedArray::new(&buffer, super::super::ElementType::Uint8, 0, Some(8)).unwrap();
        assert_eq!(hex_of(&whole), "000000ff10000000");
        // A longer string stops at the destination limit.
        let (read, written) = view.set_from_hex(&units("aabbccdd")).unwrap();
        assert_eq!((read, written), (8, 4));
        assert_eq!(hex_of(&view), "aabbccdd");
        // An empty string writes nothing.
        let (read, written) = view.set_from_hex(&[]).unwrap();
        assert_eq!((read, written), (0, 0));
        assert_eq!(hex_of(&view), "aabbccdd");
    }

    #[test]
    fn set_from_hex_keeps_the_decoded_prefix_on_a_bad_character() {
        let buffer = ArrayBuffer::new(4);
        let view = TypedArray::new(&buffer, super::super::ElementType::Uint8, 0, Some(4)).unwrap();
        assert_eq!(
            view.set_from_hex(&units("ffeezz")),
            Err(HexError::InvalidCharacter)
        );
        assert_eq!(hex_of(&view), "ffee0000");
        // A bad character beyond the destination limit is never read.
        let small = TypedArray::new(&buffer, super::super::ElementType::Uint8, 0, Some(1)).unwrap();
        let (read, written) = small.set_from_hex(&units("ffzz")).unwrap();
        assert_eq!((read, written), (2, 1));
        assert_eq!(hex_of(&small), "ff");
    }

    #[test]
    fn set_from_hex_rejects_odd_before_decoding() {
        let buffer = ArrayBuffer::new(2);
        let view = TypedArray::new(&buffer, super::super::ElementType::Uint8, 0, Some(2)).unwrap();
        assert_eq!(view.set_from_hex(&units("f")), Err(HexError::OddLength));
        assert_eq!(hex_of(&view), "0000");
    }

    #[test]
    fn detached_and_out_of_bounds_views_are_refused() {
        let buffer = ArrayBuffer::new(4);
        let view = TypedArray::new(&buffer, super::super::ElementType::Uint8, 0, Some(4)).unwrap();
        buffer.detach();
        assert_eq!(view.to_hex(), Err(TypeError::Detached.into()));
        assert_eq!(view.set_from_hex(&units("ff")), Err(HexError::OutOfBounds));

        let resizable = ArrayBuffer::new_resizable(8, 8).unwrap();
        let fixed =
            TypedArray::new(&resizable, super::super::ElementType::Uint8, 4, Some(4)).unwrap();
        resizable.resize(2).unwrap();
        assert_eq!(fixed.to_hex(), Err(TypeError::Detached.into()));
        assert_eq!(fixed.set_from_hex(&units("ff")), Err(HexError::OutOfBounds));
    }

    #[test]
    fn error_names_and_messages_match_the_pinned_shell() {
        assert_eq!(HexError::RequiresString.name(), "TypeError");
        assert_eq!(HexError::NotUint8Array.name(), "TypeError");
        assert_eq!(HexError::OutOfBounds.name(), "TypeError");
        assert_eq!(HexError::OddLength.name(), "SyntaxError");
        assert_eq!(HexError::InvalidCharacter.name(), "SyntaxError");
        assert_eq!(
            HexError::RequiresString.message("Uint8Array.fromHex"),
            "Uint8Array.fromHex requires a string"
        );
        assert_eq!(
            HexError::OddLength.message("Uint8Array.prototype.setFromHex"),
            "Uint8Array.prototype.setFromHex requires a string of even length"
        );
        assert_eq!(
            HexError::InvalidCharacter.message("Uint8Array.prototype.fromHex"),
            "Uint8Array.prototype.fromHex requires a string containing only \"0123456789abcdefABCDEF\""
        );
        assert_eq!(
            HexError::NotUint8Array.message("Uint8Array.prototype.toHex"),
            "Uint8Array.prototype.toHex requires that |this| be a Uint8Array"
        );
    }
}
