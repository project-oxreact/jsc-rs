// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-only
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the base64 encoding tables and size calculation from
// WebKit:
//
//   Source/WTF/wtf/text/Base64.cpp
//     base64EncMap, base64URLEncMap
//     base64EncodeInternal
//     calculateBase64EncodedSize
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

//! The base64 encoding used by `Uint8Array.prototype.toBase64`.
//!
//! This ports `base64EncMap`, `base64URLEncMap`, `base64EncodeInternal` and
//! `calculateBase64EncodedSize` from the pinned WTF. The two 64-character
//! alphabets differ only in the last two entries (`+`/`/` versus `-`/`_`),
//! and the encoder walks the input three bytes at a time, emitting four
//! alphabet characters per group and `=` padding for the final partial group
//! unless `omit_padding` is set. The output buffer is sized once with
//! [`encoded_len`], exactly as the pinned encoder asserts, so no intermediate
//! grows. The SIMD fast path of `simdutf::binary_to_base64` produces the same
//! bytes as the scalar loop here.

use super::{Error, RangeError, TypedArray};

/// `base64EncMap` of the pinned source: the standard alphabet.
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `base64URLEncMap`: the URL-safe alphabet, `-` and `_` instead of `+` and `/`.
const BASE64_URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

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
    pub fn to_base64(&self, options: Base64EncodeOptions) -> Result<Vec<u16>, Error> {
        if self.is_out_of_bounds() {
            return Err(super::TypeError::Detached.into());
        }
        let length = self.length();
        let bytes = self
            .raw_bytes(0, length)
            .ok_or(Error::from(super::TypeError::Detached))?;
        encode(&bytes, options).ok_or(RangeError::LengthOutOfRangeOfBuffer.into())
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
            Err(Error::from(super::super::TypeError::Detached))
        );
    }
}
