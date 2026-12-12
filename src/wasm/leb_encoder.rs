// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/LEBEncoder.h
//
// Copyright (C) 2026 Anthropic PBC.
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
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// Rust adaptation: Copyright (c) 2026, jsc-rs contributors, under the BSD
// 3-Clause license in the LICENSE file at the root of this repository.
//! LEB128 encoding, ported from `WTF::LEBEncoder`.
//!
//! The encoder always produces the canonical (shortest) encoding. Decoders in
//! [`super::leb_decoder`] additionally accept padded encodings.

use super::leb_decoder::{SignedLeb, UnsignedLeb};

/// A growable byte sink; the Rust counterpart of the `VectorType` template
/// parameter in `WTF::LEBEncoder`.
pub trait Append {
    /// Appends one byte.
    fn append(&mut self, byte: u8);
}

impl Append for Vec<u8> {
    fn append(&mut self, byte: u8) {
        self.push(byte);
    }
}

/// Appends the unsigned LEB128 encoding of `value`.
pub fn encode_uint<T: UnsignedLeb, V: Append + ?Sized>(bytes: &mut V, value: T) {
    let mut value = value.widen();
    while value >= 0x80 {
        bytes.append((value as u8) | 0x80);
        value >>= 7;
    }
    bytes.append(value as u8);
}

/// Appends the signed LEB128 encoding of `value`.
pub fn encode_int<T: SignedLeb, V: Append + ?Sized>(bytes: &mut V, value: T) {
    // Sign-extending to 64 bits does not change the arithmetic shifts below.
    let mut value = value.widen();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0) {
            bytes.append(byte);
            return;
        }
        bytes.append(byte | 0x80);
    }
}

/// [`encode_uint`] for `u32`.
pub fn encode_uint32<V: Append + ?Sized>(bytes: &mut V, value: u32) {
    encode_uint::<u32, V>(bytes, value);
}

/// [`encode_uint`] for `u64`.
pub fn encode_uint64<V: Append + ?Sized>(bytes: &mut V, value: u64) {
    encode_uint::<u64, V>(bytes, value);
}

/// [`encode_int`] for `i32`.
pub fn encode_int32<V: Append + ?Sized>(bytes: &mut V, value: i32) {
    encode_int::<i32, V>(bytes, value);
}

/// [`encode_int`] for `i64`.
pub fn encode_int64<V: Append + ?Sized>(bytes: &mut V, value: i64) {
    encode_int::<i64, V>(bytes, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uint<T: UnsignedLeb>(value: T) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode_uint(&mut bytes, value);
        bytes
    }

    fn int<T: SignedLeb>(value: T) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode_int(&mut bytes, value);
        bytes
    }

    #[test]
    fn unsigned_known_vectors() {
        assert_eq!(uint(0u32), [0x00]);
        assert_eq!(uint(127u32), [0x7f]);
        assert_eq!(uint(128u32), [0x80, 0x01]);
        assert_eq!(uint(624485u32), [0xe5, 0x8e, 0x26]);
        assert_eq!(uint(u32::MAX), [0xff, 0xff, 0xff, 0xff, 0x0f]);
        assert_eq!(
            uint(u64::MAX),
            [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]
        );
        assert_eq!(uint(0u8), [0x00]);
        assert_eq!(uint(255u8), [0xff, 0x01]);
        assert_eq!(uint(0xffffu16), [0xff, 0xff, 0x03]);
    }

    #[test]
    fn signed_known_vectors() {
        assert_eq!(int(0i32), [0x00]);
        assert_eq!(int(63i32), [0x3f]);
        assert_eq!(int(64i32), [0xc0, 0x00]);
        assert_eq!(int(-1i32), [0x7f]);
        assert_eq!(int(-64i32), [0x40]);
        assert_eq!(int(-65i32), [0xbf, 0x7f]);
        assert_eq!(int(-123456i32), [0xc0, 0xbb, 0x78]);
        assert_eq!(int(i32::MAX), [0xff, 0xff, 0xff, 0xff, 0x07]);
        assert_eq!(int(i32::MIN), [0x80, 0x80, 0x80, 0x80, 0x78]);
        assert_eq!(
            int(i64::MIN),
            [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7f]
        );
        assert_eq!(
            int(i64::MAX),
            [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]
        );
        assert_eq!(int(-128i8), [0x80, 0x7f]);
    }

    #[test]
    fn width_does_not_change_the_encoding() {
        for value in [
            0i32,
            1,
            -1,
            63,
            64,
            -64,
            -65,
            1000,
            -1000,
            i32::MAX,
            i32::MIN,
        ] {
            assert_eq!(int(value), int(i64::from(value)));
        }
        for value in [0u32, 1, 127, 128, 70000, u32::MAX] {
            assert_eq!(uint(value), uint(u64::from(value)));
        }
    }

    #[test]
    fn encoding_is_shortest() {
        for shift in 0..64 {
            let value = 1u64 << shift;
            assert_eq!(uint(value).len(), shift / 7 + 1, "2^{shift}");
            assert_eq!(
                uint(value - 1).len(),
                ((shift.max(1) - 1) / 7) + 1,
                "2^{shift}-1"
            );
        }
        // 2^6 needs a second byte as a signed number, -2^6 does not.
        assert_eq!(int(1i64 << 6).len(), 2);
        assert_eq!(int(-(1i64 << 6)).len(), 1);
        assert_eq!(int(1i64 << 62).len(), 10);
    }

    #[test]
    fn appends_to_existing_contents() {
        let mut bytes = vec![0xaa];
        encode_uint32(&mut bytes, 300);
        encode_int32(&mut bytes, -2);
        encode_uint64(&mut bytes, 1);
        encode_int64(&mut bytes, -129);
        assert_eq!(bytes, [0xaa, 0xac, 0x02, 0x7e, 0x01, 0xff, 0x7e]);
    }

    #[test]
    fn works_with_any_sink() {
        struct Counter(usize);
        impl Append for Counter {
            fn append(&mut self, _byte: u8) {
                self.0 += 1;
            }
        }
        let mut counter = Counter(0);
        encode_uint64(&mut counter, u64::MAX);
        assert_eq!(counter.0, 10);
        let sink: &mut dyn Append = &mut counter;
        encode_int32(sink, -1);
        assert_eq!(counter.0, 11);
    }
}
