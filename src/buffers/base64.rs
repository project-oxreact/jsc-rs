// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-only
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the base64 alphabets, decode maps, encoder, decoder and
// size formulas from WebKit:
//
//   Source/WTF/wtf/text/Base64.cpp
//     base64EncMap, base64URLEncMap, base64DecMap, base64URLDecMap, nonAlphabet
//     base64EncodeInternal
//     calculateBase64EncodedSize
//     base64DecodeInternal
//     fromBase64Impl (the scalar semantics of fromBase64)
//     maxLengthFromBase64
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
/*
   Copyright (C) 2000-2001 Dawit Alemayehu <adawit@kde.org>
   Copyright (C) 2006 Alexey Proskuryakov <ap@webkit.org>
   Copyright (C) 2007-2024 Apple Inc. All rights reserved.
   Copyright (C) 2010 Patrick Gansterer <paroga@paroga.com>

   This program is free software; you can redistribute it and/or modify
   it under the terms of the GNU Lesser General Public License (LGPL)
   version 2 as published by the Free Software Foundation.

   This program is distributed in the hope that it will be useful,
   but WITHOUT ANY WARRANTY; without even the implied warranty of
   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
   GNU General Public License for more details.

   You should have received a copy of the GNU Library General Public
   License along with this program; if not, write to the Free Software
   Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301, USA.

   This code is based on the java implementation in HTTPClient
   package by Ronald Tschalär Copyright (C) 1996-1999.
*/

//! The base64 codecs used by `Uint8Array.prototype.toBase64`, `setFromBase64`, and
//! `Uint8Array.fromBase64`.
//!
//! This ports `base64EncMap`, `base64URLEncMap`, `base64DecMap`,
//! `base64URLDecMap`, `base64EncodeInternal`, `calculateBase64EncodedSize`,
//! `base64DecodeInternal` and `fromBase64`'s scalar semantics from the
//! pinned WTF. The two 64-character alphabets differ only in the last two
//! entries (`+`/`/` versus `-`/`_`); the decode maps are the inverse over
//! the 128 ASCII entries, with `nonAlphabet` elsewhere. The encoder walks the
//! input three bytes at a time, emitting four alphabet characters per group
//! and `=` padding for the final partial group unless `omit_padding` is set.
//! The decoder skips ASCII whitespace and rejects invalid digits and misplaced
//! padding. Loose mode accepts two or three unpadded digits. Strict mode also
//! checks padding and discarded bits. Stop-before-partial mode leaves an
//! incomplete group unread. Output buffers are sized once, so no intermediate grows.
//! The SIMD fast paths of `simdutf` produce the same bytes as the scalar
//! loops here.

use super::{ArrayBuffer, ElementType, TypedArray};

/// `base64EncMap` of the pinned source: the standard alphabet.
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `base64URLEncMap`: the URL-safe alphabet, `-` and `_` instead of `+` and `/`.
const BASE64_URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// `nonAlphabet` of the pinned source: the decode maps mark every
/// non-alphabet character with it.
const NON_ALPHABET: i8 = -1;

/// `decodeMapSize` of the pinned source: the decode maps cover ASCII only.
const DECODE_MAP_SIZE: usize = 128;

/// `base64DecMap` of the pinned source: value 0..63 for each standard-alphabet
/// character in ASCII order, `NON_ALPHABET` elsewhere.
fn base64_decode_map(url: bool) -> [i8; DECODE_MAP_SIZE] {
    let mut map = [NON_ALPHABET; DECODE_MAP_SIZE];
    let alphabet = if url {
        BASE64_URL_ALPHABET
    } else {
        BASE64_ALPHABET
    };
    for (index, &ch) in alphabet.iter().enumerate() {
        map[usize::from(ch)] = i8::try_from(index).unwrap_or(0);
    }
    map
}

/// The encoding options of `Uint8Array.prototype.toBase64`,
/// `OptionSet<Base64EncodeOption>` of the pinned source.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Base64EncodeOptions {
    /// `Base64EncodeOption::URL`: the `base64url` alphabet.
    pub url: bool,
    /// `Base64EncodeOption::OmitPadding`: no trailing `=`.
    pub omit_padding: bool,
}

/// `maximumBase64EncoderInputBufferSize` of the pinned WTF: inputs beyond it
/// make `calculateBase64EncodedSize` return zero. On 64-bit this is
/// `u32::MAX / 77 * 76 / 4 * 3 - 2`, which fits a `usize`.
const MAX_ENCODER_INPUT: usize = (u32::MAX as usize) / 77 * 76 / 4 * 3 - 2;

/// The decoding options of `Uint8Array.fromBase64`: `Alphabet` and
/// `LastChunkHandling` of the pinned WTF.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Base64DecodeOptions {
    /// `Alphabet::Base64URL`: the `base64url` alphabet (`-` and `_`).
    pub url: bool,
    /// `LastChunkHandling`, defaulting to `Loose`.
    pub last_chunk_handling: LastChunkHandling,
}

/// `LastChunkHandling` of the pinned WTF, as `Uint8Array.fromBase64` reads it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LastChunkHandling {
    /// Accept a final chunk of 2 or 3 characters with or without padding.
    #[default]
    Loose,
    /// Require correct padding on the final chunk.
    Strict,
    /// Stop before a final partial chunk.
    StopBeforePartial,
}

/// The failure of base64 decoding: `FromBase64ShouldThrowError::Yes` becomes
/// the pinned `SyntaxError` at the call site.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeError;

/// The outcome of decoding into a bounded destination, as `fromBase64`
/// reports it with `OutputSizeIsMaxLength::Yes`: whether the input was
/// invalid, how many code units were read, and how many bytes were written.
///
/// Completed groups stay written on error. A group that cannot fit
/// leaves the read position at the end of the preceding group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeOutcome {
    /// `FromBase64ShouldThrowError::Yes` when the input is invalid.
    pub should_throw: bool,
    /// Code units read (`result.count` of the pinned call).
    pub read: usize,
    /// Bytes written to the destination.
    pub written: usize,
    /// The destination was too small for the whole output.
    pub truncated: bool,
}

/// `maxLengthFromBase64` of the pinned WTF: an upper bound on the decoded
/// length, `3 * ceil(len / 4)`, used to size the output buffer once.
#[must_use]
pub fn max_decoded_len(input_length: usize) -> Option<usize> {
    if input_length > u32::MAX as usize {
        return None;
    }
    input_length.div_ceil(4).checked_mul(3)
}

/// Whether `ch` is ASCII whitespace, as `isASCIIWhitespace` of the pinned
/// decoder treats it (the same set the `fromBase64` proposal skips).
const fn is_ascii_whitespace(ch: u16) -> bool {
    matches!(ch, 0x09 | 0x0a | 0x0c | 0x0d | 0x20)
}

/// Decode one group at a time so a short destination never requires
/// allocating space for the remaining input. Invalid characters in the
/// current group are detected before testing whether that group fits.
pub fn decode_into(
    units: &[u16],
    destination: &mut [u8],
    options: Base64DecodeOptions,
) -> DecodeOutcome {
    use LastChunkHandling::{StopBeforePartial, Strict};
    let mut result = DecodeOutcome {
        read: 0,
        written: 0,
        truncated: false,
        should_throw: false,
    };
    if destination.is_empty() {
        return result;
    }
    let map = base64_decode_map(options.url);
    let mut bits = 0_u32;
    let mut count = 0;
    let mut padding = 0;
    for (index, &ch) in units.iter().enumerate() {
        if is_ascii_whitespace(ch) {
            continue;
        }
        if ch == u16::from(b'=') && count >= 2 && count + padding < 4 {
            padding += 1;
            continue;
        }
        let digit = map.get(usize::from(ch)).copied().unwrap_or(NON_ALPHABET);
        if digit == NON_ALPHABET || padding != 0 {
            return DecodeOutcome {
                should_throw: true,
                read: index,
                ..result
            };
        }
        bits = (bits << 6) | digit as u32;
        count += 1;
        if count == 4 {
            let Some(group) = destination[result.written..].get_mut(..3) else {
                return DecodeOutcome {
                    truncated: true,
                    ..result
                };
            };
            group.copy_from_slice(&bits.to_be_bytes()[1..]);
            result.written += 3;
            result.read = index + 1;
            count = 0;
            bits = 0;
        }
    }
    if count != 0 {
        let partial = count + padding != 4;
        if partial && options.last_chunk_handling == StopBeforePartial {
            return result;
        }
        let discarded = count * 6 % 8;
        let strict = options.last_chunk_handling == Strict;
        if count == 1
            || (partial && padding != 0)
            || (strict && (partial || bits & ((1 << discarded) - 1) != 0))
        {
            return DecodeOutcome {
                should_throw: true,
                read: units.len(),
                ..result
            };
        }
        let size = count - 1;
        let Some(tail) = destination[result.written..].get_mut(..size) else {
            return DecodeOutcome {
                truncated: true,
                ..result
            };
        };
        tail.copy_from_slice(&(bits >> discarded).to_be_bytes()[4 - size..]);
        result.written += size;
    }
    result.read = units.len();
    result
}

/// Decode into a new byte vector and discard the prefix on a syntax error.
pub fn decode(units: &[u16], options: Base64DecodeOptions) -> Result<Vec<u8>, DecodeError> {
    let cap = max_decoded_len(units.len()).ok_or(DecodeError)?;
    let mut output = Vec::new();
    output.try_reserve_exact(cap).map_err(|_| DecodeError)?;
    output.resize(cap, 0);
    let outcome = decode_into(units, &mut output, options);
    if outcome.should_throw {
        return Err(DecodeError);
    }
    output.truncate(outcome.written);
    Ok(output)
}

/// `Uint8Array.fromBase64(string, options)` on the byte level: a fresh
/// `Uint8Array` over a new buffer of the decoded length.
pub fn from_base64(units: &[u16], options: Base64DecodeOptions) -> Result<TypedArray, DecodeError> {
    let bytes = decode(units, options)?;
    let buffer = ArrayBuffer::new(bytes.len());
    let view = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(bytes.len()))
        .map_err(|_| DecodeError)?;
    let mut bytes = bytes;
    if view.write_view_bytes(0, &mut bytes) {
        return Ok(view);
    }
    // A fresh buffer always holds its bytes.
    Err(DecodeError)
}

/// `calculateBase64EncodedSize`: the exact output length of encoding
/// `input_length` bytes, or `None` when the input is beyond the pinned maximum.
#[must_use]
pub fn encoded_len(input_length: usize, options: Base64EncodeOptions) -> Option<usize> {
    if input_length > MAX_ENCODER_INPUT {
        return None;
    }
    // 4 * ceil(input_length / 3), minus the padding when omitted.
    let groups = input_length.div_ceil(3);
    let mut length = groups.checked_mul(4)?;
    if options.omit_padding {
        length -= match input_length % 3 {
            0 => 0,
            1 => 2,
            _ => 1,
        };
    }
    Some(length)
}

/// Encodes `bytes` into a fresh `Vec<u16>`, one ASCII unit per character, like
/// the 16-bit branch of `base64EncodeInternal`. The destination is sized with
/// [`encoded_len`]; `None` means the input is beyond the pinned maximum.
pub fn encode(bytes: &[u8], options: Base64EncodeOptions) -> Option<Vec<u16>> {
    let length = encoded_len(bytes.len(), options)?;
    let alphabet = if options.url {
        BASE64_URL_ALPHABET
    } else {
        BASE64_ALPHABET
    };
    let mut encoded = Vec::new();
    encoded.try_reserve_exact(length).ok()?;
    let mut sidx = 0usize;
    while sidx + 2 < bytes.len() {
        let (b0, b1, b2) = (bytes[sidx], bytes[sidx + 1], bytes[sidx + 2]);
        encoded.push(u16::from(alphabet[usize::from((b0 >> 2) & 0x3f)]));
        encoded.push(u16::from(
            alphabet[usize::from(((b1 >> 4) & 0x0f) | ((b0 << 4) & 0x30))],
        ));
        encoded.push(u16::from(
            alphabet[usize::from(((b2 >> 6) & 0x03) | ((b1 << 2) & 0x3f))],
        ));
        encoded.push(u16::from(alphabet[usize::from(b2 & 0x3f)]));
        sidx += 3;
    }
    if sidx < bytes.len() {
        let b0 = bytes[sidx];
        encoded.push(u16::from(alphabet[usize::from((b0 >> 2) & 0x3f)]));
        if sidx + 1 < bytes.len() {
            let b1 = bytes[sidx + 1];
            encoded.push(u16::from(
                alphabet[usize::from(((b1 >> 4) & 0x0f) | ((b0 << 4) & 0x30))],
            ));
            encoded.push(u16::from(alphabet[usize::from((b1 << 2) & 0x3f)]));
        } else {
            encoded.push(u16::from(alphabet[usize::from((b0 << 4) & 0x30)]));
        }
    }
    if !options.omit_padding {
        while encoded.len() < length {
            encoded.push(u16::from(b'='));
        }
    }
    debug_assert_eq!(encoded.len(), length);
    Some(encoded)
}

impl TypedArray {
    /// `Uint8Array.prototype.toBase64` on the byte level: the view's bytes
    /// encoded with `options`.
    ///
    /// A detached or out-of-bounds view raises
    /// [`super::TypeError::Detached`]. The result is sized once, so no
    /// unbounded intermediate allocation happens.
    pub fn to_base64(&self, options: Base64EncodeOptions) -> Result<Vec<u16>, super::Error> {
        if self.is_out_of_bounds() {
            return Err(super::TypeError::Detached.into());
        }
        let length = self.length();
        let bytes = self
            .raw_bytes(0, length)
            .ok_or(super::Error::from(super::TypeError::Detached))?;
        encode(&bytes, options).ok_or(super::RangeError::LengthOutOfRangeOfBuffer.into())
    }

    /// `Uint8Array.prototype.setFromBase64(string, options)` on the byte level:
    /// decode into this view's own bytes, in place, bounded by the current
    /// view length.
    ///
    /// A detached or out-of-bounds view raises
    /// [`super::TypeError::Detached`] before the string is examined. The
    /// outcome's `read`/`written` are the pinned counts; `should_throw` marks
    /// invalid input, in which case the decoded prefix stays written.
    pub fn set_from_base64(
        &self,
        units: &[u16],
        options: Base64DecodeOptions,
    ) -> Result<DecodeOutcome, super::Error> {
        if self.is_out_of_bounds() {
            return Err(super::TypeError::Detached.into());
        }
        let length = self
            .length()
            .min(max_decoded_len(units.len()).ok_or(super::RangeError::LengthOutOfRangeOfBuffer)?);
        let mut sink = Vec::new();
        sink.try_reserve_exact(length)
            .map_err(|_| super::Error::from(super::RangeError::LengthOutOfRangeOfBuffer))?;
        sink.resize(length, 0);
        let outcome = decode_into(units, &mut sink, options);
        if outcome.written > 0 && !self.write_view_bytes(0, &mut sink[..outcome.written]) {
            return Err(super::TypeError::Detached.into());
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(units: &[u16]) -> String {
        String::from_utf16_lossy(units)
    }

    fn bytes(values: &[u8]) -> Vec<u8> {
        values.to_vec()
    }

    #[test]
    fn rfc_4648_vectors_round_the_alphabets() {
        let cases: [(&[u8], &str, &str); 7] = [
            (b"", "", ""),
            (b"f", "Zg==", "Zg"),
            (b"fo", "Zm8=", "Zm8"),
            (b"foo", "Zm9v", "Zm9v"),
            (b"foob", "Zm9vYg==", "Zm9vYg"),
            (b"fooba", "Zm9vYmE=", "Zm9vYmE"),
            (b"foobar", "Zm9vYmFy", "Zm9vYmFy"),
        ];
        for (input, standard, url_no_pad) in cases {
            let standard_encoded =
                encode(&bytes(input), Base64EncodeOptions::default()).expect("standard alphabet");
            assert_eq!(text(&standard_encoded), standard, "{input:?}");
            let url_encoded = encode(
                &bytes(input),
                Base64EncodeOptions {
                    url: true,
                    omit_padding: true,
                },
            )
            .expect("url alphabet without padding");
            assert_eq!(text(&url_encoded), url_no_pad, "{input:?}");
        }
    }

    #[test]
    fn the_url_alphabet_swaps_the_last_two_entries() {
        let input = bytes(&[0xfb, 0xff, 0xbe]);
        assert_eq!(
            text(&encode(&input, Base64EncodeOptions::default()).unwrap()),
            "+/++"
        );
        assert_eq!(
            text(
                &encode(
                    &input,
                    Base64EncodeOptions {
                        url: true,
                        omit_padding: false
                    }
                )
                .unwrap()
            ),
            "-_--"
        );
    }

    #[test]
    fn encoded_len_matches_the_encoder_for_bounded_lengths() {
        for length in 0..64usize {
            for url in [false, true] {
                for omit_padding in [false, true] {
                    let options = Base64EncodeOptions { url, omit_padding };
                    let encoded = encode(&vec![0u8; length], options).expect("encodes");
                    assert_eq!(encoded.len(), encoded_len(length, options).unwrap());
                }
            }
        }
        // Beyond the pinned maximum there is no size at all.
        assert_eq!(
            encoded_len(MAX_ENCODER_INPUT + 1, Base64EncodeOptions::default()),
            None
        );
    }

    #[test]
    fn every_byte_value_encodes() {
        let input: Vec<u8> = (0..=255u8).collect();
        let encoded = encode(&input, Base64EncodeOptions::default()).unwrap();
        assert_eq!(encoded.len(), 344);
        assert!(encoded.iter().all(|unit| *unit < 128));
    }

    #[test]
    fn out_of_bounds_views_are_refused() {
        let resizable = super::super::ArrayBuffer::new_resizable(8, 8).unwrap();
        let view =
            TypedArray::new(&resizable, super::super::ElementType::Uint8, 4, Some(4)).unwrap();
        resizable.resize(2).unwrap();
        assert_eq!(
            view.to_base64(Base64EncodeOptions::default()),
            Err(crate::buffers::Error::from(
                crate::buffers::TypeError::Detached
            ))
        );
    }

    fn units_of(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn dec(text: &str, options: Base64DecodeOptions) -> Result<String, DecodeError> {
        decode(&units_of(text), options).map(|bytes| hex(&bytes))
    }

    fn std() -> Base64DecodeOptions {
        Base64DecodeOptions::default()
    }

    fn strict() -> Base64DecodeOptions {
        Base64DecodeOptions {
            url: false,
            last_chunk_handling: LastChunkHandling::Strict,
        }
    }

    fn stop() -> Base64DecodeOptions {
        Base64DecodeOptions {
            url: false,
            last_chunk_handling: LastChunkHandling::StopBeforePartial,
        }
    }

    fn url() -> Base64DecodeOptions {
        Base64DecodeOptions {
            url: true,
            last_chunk_handling: LastChunkHandling::Loose,
        }
    }

    #[test]
    fn rfc_4648_decode_vectors() {
        let cases: [(&str, &str); 7] = [
            ("", ""),
            ("Zg==", "66"),
            ("Zm8=", "666f"),
            ("Zm9v", "666f6f"),
            ("Zm9vYg==", "666f6f62"),
            ("Zm9vYmE=", "666f6f6261"),
            ("Zm9vYmFy", "666f6f626172"),
        ];
        for (input, expected) in cases {
            assert_eq!(dec(input, std()).as_deref(), Ok(expected), "{input}");
        }
    }

    #[test]
    fn url_alphabet_decodes_and_cross_alphabet_input_fails() {
        assert_eq!(dec("-_--", url()).as_deref(), Ok("fbffbe"));
        assert_eq!(dec("-_--", std()), Err(DecodeError));
        assert_eq!(dec("+/++", url()), Err(DecodeError));
        assert_eq!(dec("-_8=", url()).as_deref(), Ok("fbff"));
    }

    #[test]
    fn whitespace_is_skipped_in_every_mode() {
        assert_eq!(dec(" T Q== ", std()).as_deref(), Ok("4d"));
        assert_eq!(dec("T Q== ", strict()).as_deref(), Ok("4d"));
        assert_eq!(dec("T W F u", stop()).as_deref(), Ok("4d616e"));
        assert_eq!(dec("TQ\n==", std()).as_deref(), Ok("4d"));
        assert_eq!(dec("   ", std()).as_deref(), Ok(""));
    }

    #[test]
    fn last_chunk_handling_rules_match_the_pinned_shell() {
        // loose: 2 or 3 trailing characters are fine, 1 is not.
        assert_eq!(dec("TWE", std()).as_deref(), Ok("4d61"));
        assert_eq!(dec("T", std()), Err(DecodeError));
        assert_eq!(dec("TWFuT", std()), Err(DecodeError));
        // strict: the final chunk must be complete and correctly padded.
        assert_eq!(dec("TWE=", strict()).as_deref(), Ok("4d61"));
        assert_eq!(dec("TQ==", strict()).as_deref(), Ok("4d"));
        // Unpadded or wrongly padded partial chunks are rejected.
        assert_eq!(dec("TWE", strict()), Err(DecodeError));
        assert_eq!(dec("TQ", strict()), Err(DecodeError));
        assert_eq!(dec("TQ=", strict()), Err(DecodeError));
        assert_eq!(dec("TWE==", strict()), Err(DecodeError));
        assert_eq!(dec("TQ===", strict()), Err(DecodeError));
        assert_eq!(dec("TWFu", strict()).as_deref(), Ok("4d616e"));
        // '=' in the middle is rejected in every mode.
        assert_eq!(dec("T=Fu", std()), Err(DecodeError));
        assert_eq!(dec("T=Fu", strict()), Err(DecodeError));
        assert_eq!(dec("TQ==TWFu", std()), Err(DecodeError));
        // stop-before-partial drops a partial final chunk.
        assert_eq!(dec("TWFuTWE", stop()).as_deref(), Ok("4d616e"));
        assert_eq!(dec("T", stop()).as_deref(), Ok(""));
        assert_eq!(dec("TQ==", stop()).as_deref(), Ok("4d"));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(dec("TW!u", std()), Err(DecodeError));
        assert_eq!(dec("TQĀ=", std()), Err(DecodeError));
        assert_eq!(dec("=TQ=", std()), Err(DecodeError));
        assert_eq!(dec("====", std()), Err(DecodeError));
    }

    #[test]
    fn decode_round_trips_the_encoder_for_bounded_lengths() {
        for length in 0..48usize {
            let bytes: Vec<u8> = (0..length as u8)
                .map(|i| i.wrapping_mul(37).wrapping_add(11))
                .collect();
            let encoded = encode(&bytes, Base64EncodeOptions::default()).unwrap();
            let back = decode(&encoded, std()).unwrap();
            assert_eq!(back, bytes, "length {length}");
            let encoded_url = encode(
                &bytes,
                Base64EncodeOptions {
                    url: true,
                    omit_padding: false,
                },
            )
            .unwrap();
            assert_eq!(
                decode(&encoded_url, url()).unwrap(),
                bytes,
                "url length {length}"
            );
        }
    }

    #[test]
    fn all_256_byte_values_round_trip() {
        let bytes: Vec<u8> = (0..=255u8).collect();
        let encoded = encode(&bytes, Base64EncodeOptions::default()).unwrap();
        assert_eq!(decode(&encoded, std()).unwrap(), bytes);
        let encoded_url = encode(
            &bytes,
            Base64EncodeOptions {
                url: true,
                omit_padding: true,
            },
        )
        .unwrap();
        let mut url_opts = url();
        url_opts.last_chunk_handling = LastChunkHandling::Loose;
        assert_eq!(decode(&encoded_url, url_opts).unwrap(), bytes);
    }

    fn outcome(text: &str, dest: usize, options: Base64DecodeOptions) -> DecodeOutcome {
        let mut sink = vec![0u8; dest];
        decode_into(&units_of(text), &mut sink, options)
    }

    #[test]
    fn decode_into_reports_read_written_and_truncation() {
        // Full fit.
        let o = outcome("TWFu", 8, std());
        assert_eq!(
            (o.read, o.written, o.should_throw, o.truncated),
            (4, 3, false, false)
        );
        // Padding counts in read when the final chunk is written.
        let o = outcome("TQ==", 8, std());
        assert_eq!((o.read, o.written), (4, 1));
        // Whitespace counts in read too.
        let o = outcome(" T Q== ", 8, std());
        assert_eq!((o.read, o.written), (7, 1));
        // Destination too small for even one complete group: nothing happens.
        let o = outcome("TWFuTWFu", 2, std());
        assert_eq!(
            (o.read, o.written, o.should_throw, o.truncated),
            (0, 0, false, true)
        );
        // Only room for one of two complete groups.
        let o = outcome("TWFuTWFu", 4, std());
        assert_eq!((o.read, o.written, o.truncated), (4, 3, true));
        // A fitting partial final group is written and counted with its padding.
        let o = outcome("TWE=", 2, std());
        assert_eq!((o.read, o.written, o.truncated), (4, 2, false));
        // A partial group that does not fit is not read.
        let o = outcome("TWFuTWE=", 2, std());
        assert_eq!((o.read, o.written, o.truncated), (0, 0, true));
        // Empty destination accepts even invalid input (step 3 of the proposal).
        let mut sink = [];
        let o = decode_into(&units_of("!!"), &mut sink, std());
        assert_eq!((o.read, o.written, o.should_throw), (0, 0, false));
        // Invalid input throws with nothing written and read at the bad char.
        let o = outcome("TW!u", 8, std());
        assert_eq!((o.read, o.written, o.should_throw), (2, 0, true));
        // stop-before-partial drops the partial tail from output and read.
        let o = outcome("TWFuTWE", 8, stop());
        assert_eq!((o.read, o.written, o.should_throw), (4, 3, false));
        let o = outcome("T", 8, stop());
        assert_eq!((o.read, o.written), (0, 0));
        // strict rejects an unpadded partial chunk.
        let o = outcome("TWE", 8, strict());
        assert_eq!((o.read, o.should_throw, o.written), (3, true, 0));
    }

    #[test]
    fn decode_into_writes_into_the_destination_in_place() {
        let mut prefix = [0xccu8; 8];
        let error = decode_into(&units_of("TWFu!"), &mut prefix, std());
        assert!(error.should_throw);
        assert_eq!(error.written, 3);
        assert_eq!(&prefix[..4], b"Man\xcc");
        assert!(outcome("AB==", 8, strict()).should_throw);
        assert!(outcome("AAB=", 8, strict()).should_throw);
        let mut sink = [0xccu8; 8];
        let o = decode_into(&units_of("TWFu"), &mut sink, std());
        assert_eq!(o.written, 3);
        assert_eq!(&sink[..3], [0x4d, 0x61, 0x6e]);
        assert_eq!(&sink[3..], [0xcc; 5]);
    }
}
