// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/WTF/wtf/LEBDecoder.h
//
// Copyright (C) 2016, 2026 Apple Inc. All rights reserved.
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
//! LEB128 decoding, ported from `WTF::LEBDecoder`.
//!
//! WebAssembly encodes most integers as LEB128 varints. The decoders accept
//! *noncanonical* encodings (a value may be padded with extra continuation
//! bytes up to the maximum byte length for its width, e.g. `[0x80, 0x00]` is
//! `0u32`) but reject any encoding that is longer than the maximum, whose
//! final byte carries bits outside the integer's width, or that is cut off.
//!
//! Like the C++ original, each decoder takes the byte slice and a `&mut usize`
//! offset. On success the offset moves past the number. On failure it still
//! moves past the bytes that were examined (up to the maximum length), except
//! when the input is empty at `offset`, where it does not move. The WebAssembly
//! parser relies on this to report the byte offset of a malformed number.
//!
//! The multi-byte path first tries the branch-free 64-bit window described in
//! the upstream header and otherwise falls back to a byte loop. Both paths are
//! observably identical; the tests check that against each other and against an
//! independent reference decoder.

mod sealed {
    pub trait Sealed {}
}

/// An integer type that can be LEB128 encoded: `u8`/`u16`/`u32`/`u64` and
/// `i8`/`i16`/`i32`/`i64`.
pub trait LebInteger: Copy + sealed::Sealed {
    /// Width of the integer in bits.
    const BITS: u32;
    /// Whether the integer uses signed (sign-extended) LEB128.
    const SIGNED: bool;
    /// Truncates the low `BITS` bits of `bits` into `Self`.
    fn from_bits(bits: u64) -> Self;
}

/// Unsigned LEB128 integer types.
pub trait UnsignedLeb: LebInteger {
    /// Zero-extends the value to 64 bits.
    fn widen(self) -> u64;
}

/// Signed LEB128 integer types.
pub trait SignedLeb: LebInteger {
    /// Sign-extends the value to 64 bits.
    fn widen(self) -> i64;
}

macro_rules! impl_leb_integer {
    ($t:ty, $signed:expr) => {
        impl sealed::Sealed for $t {}
        impl LebInteger for $t {
            const BITS: u32 = <$t>::BITS;
            const SIGNED: bool = $signed;
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            fn from_bits(bits: u64) -> Self {
                bits as $t
            }
        }
        // `last_byte_mask` is meaningless for widths that are a multiple of 7.
        const _: () = assert!(<$t as LebInteger>::BITS % 7 != 0);
    };
}

macro_rules! impl_unsigned_leb {
    ($($t:ty),*) => {$(
        impl_leb_integer!($t, false);
        impl UnsignedLeb for $t {
            fn widen(self) -> u64 {
                u64::from(self)
            }
        }
    )*};
}

macro_rules! impl_signed_leb {
    ($($t:ty),*) => {$(
        impl_leb_integer!($t, true);
        impl SignedLeb for $t {
            fn widen(self) -> i64 {
                i64::from(self)
            }
        }
    )*};
}

impl_unsigned_leb!(u8, u16, u32, u64);
impl_signed_leb!(i8, i16, i32, i64);

/// The most bytes a LEB128 encoding of `T` may occupy: `ceil(BITS / 7)`.
pub const fn max_byte_length<T: LebInteger>() -> usize {
    ((T::BITS - 1) / 7 + 1) as usize
}

/// Mask of the bits in the final byte of a maximum-length encoding that fall
/// outside `T`.
pub const fn last_byte_mask<T: LebInteger>() -> u32 {
    !((1u32 << (T::BITS % 7)) - 1)
}

/// Whether `byte`, as the final byte of a maximum-length signed encoding of
/// `T`, has its out-of-range bits equal to the sign bit.
pub const fn is_valid_signed_last_byte<T: LebInteger>(byte: u8) -> bool {
    let mask = last_byte_mask::<T>() >> 1;
    if byte & 0x40 == 0 {
        // Non-negative: every bit above the number must be zero. For i32 the
        // last byte must be below 0b0000_1000, since 7 * 4 + 3 = 31.
        return byte as u32 & mask == 0;
    }
    // Negative: every bit above the number must be one. Setting bit 7 and
    // inverting turns "all ones" into "all zeros" in the bits being checked.
    (!(byte | 0x80)) as u32 & mask == 0
}

/// Up to eight bytes of a number gathered in one word, with every byte after
/// the terminating byte cleared (and, for signed numbers, the bits above the
/// number filled with its sign).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LebWindow {
    /// The masked bytes, little endian.
    pub bytes: u64,
    /// Number of bytes the number occupies.
    pub length: usize,
}

/// Loads the branch-free window for the number at `offset`.
///
/// Returns `None` when fewer than eight bytes remain, no byte in the window
/// terminates the number, or the number is too long or overflows `T`. In every
/// such case the caller must use the byte loop, which classifies the input.
pub fn load_leb_window<T: LebInteger>(bytes: &[u8], offset: usize) -> Option<LebWindow> {
    let chunk = bytes.get(offset..)?.first_chunk::<8>()?;
    let window = u64::from_le_bytes(*chunk);
    // Bit 7 is clear exactly in the terminating bytes.
    let mut terminators = !window & 0x8080_8080_8080_8080;
    if terminators == 0 {
        return None;
    }
    // Keep only the lowest terminating byte.
    terminators &= terminators.wrapping_neg();
    let length = ((terminators.trailing_zeros() + 1) / 8) as usize;
    let max = max_byte_length::<T>();
    if max <= size_of::<u64>() {
        if length > max {
            return None;
        }
        if length == max {
            let last_byte = (window >> (8 * (max - 1))) as u8;
            let valid = if T::SIGNED {
                is_valid_signed_last_byte::<T>(last_byte)
            } else {
                u32::from(last_byte) & last_byte_mask::<T>() == 0
            };
            if !valid {
                return None;
            }
        }
    }
    let mut payload = window & (terminators - 1);
    if T::SIGNED {
        // Fill the bits above the number with its sign bit (bit 6 of the
        // terminating byte).
        payload |= (window & (terminators >> 1)).wrapping_neg();
    }
    Some(LebWindow {
        bytes: payload,
        length,
    })
}

/// Squeezes the 7-bit payload of each of the eight bytes of `bytes` together
/// into the low 56 bits.
pub const fn gather_leb_payloads(bytes: u64) -> u64 {
    let mut result = 0;
    let mut i = 0;
    while i < size_of::<u64>() {
        result |= (bytes >> i) & (0x7f_u64 << (7 * i));
        i += 1;
    }
    result
}

/// Byte-by-byte decoder for unsigned numbers.
///
/// Advances `offset` over the bytes it examines whether or not decoding
/// succeeds. Returns `None` if `offset` is already at or past the end.
pub fn decode_uint_byte_loop<T: UnsignedLeb>(bytes: &[u8], offset: &mut usize) -> Option<T> {
    let remaining = bytes.len().checked_sub(*offset).filter(|&n| n > 0)?;
    let max = max_byte_length::<T>();
    let last = max.min(remaining) - 1;
    let mut result = 0u64;
    let mut shift = 0u32;
    let mut i = 0;
    loop {
        let byte = bytes[*offset];
        *offset += 1;
        result |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            let overflows = max - 1 == i && u32::from(byte) & last_byte_mask::<T>() != 0;
            return (!overflows).then(|| T::from_bits(result));
        }
        if i == last {
            return None;
        }
        i += 1;
    }
}

/// Decodes an unsigned number of at least two bytes, or one that failed the
/// single-byte fast path. Takes and returns the offset by value, as the C++
/// does, to keep it in a register.
///
/// The returned offset is the position after the bytes consumed, also on
/// failure.
pub fn decode_uint_multi_byte<T: UnsignedLeb>(bytes: &[u8], offset: usize) -> (Option<T>, usize) {
    match load_leb_window::<T>(bytes, offset) {
        Some(window) => (
            Some(T::from_bits(gather_leb_payloads(window.bytes))),
            offset + window.length,
        ),
        // The byte loop reports invalid numbers, leaving the offset where the
        // callers' error messages expect it.
        None => {
            let mut offset = offset;
            let result = decode_uint_byte_loop::<T>(bytes, &mut offset);
            (result, offset)
        }
    }
}

/// Decodes an unsigned LEB128 number at `*offset`.
///
/// On success advances `*offset` past it. See the module documentation for the
/// offset on failure.
#[must_use]
pub fn decode_uint<T: UnsignedLeb>(bytes: &[u8], offset: &mut usize) -> Option<T> {
    let &first_byte = bytes.get(*offset)?;
    if first_byte & 0x80 == 0 {
        *offset += 1;
        return Some(T::from_bits(u64::from(first_byte)));
    }
    let (result, new_offset) = decode_uint_multi_byte::<T>(bytes, *offset);
    *offset = new_offset;
    result
}

/// Byte-by-byte decoder for signed numbers; see [`decode_uint_byte_loop`].
pub fn decode_int_byte_loop<T: SignedLeb>(bytes: &[u8], offset: &mut usize) -> Option<T> {
    let remaining = bytes.len().checked_sub(*offset).filter(|&n| n > 0)?;
    let max = max_byte_length::<T>();
    let last = max.min(remaining) - 1;
    let mut result = 0u64;
    let mut shift = 0u32;
    let mut byte;
    let mut i = 0;
    loop {
        byte = bytes[*offset];
        *offset += 1;
        result |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            if max - 1 == i && !is_valid_signed_last_byte::<T>(byte) {
                return None;
            }
            break;
        }
        if i == last {
            return None;
        }
        i += 1;
    }
    if shift < T::BITS && byte & 0x40 != 0 {
        result |= u64::MAX << shift;
    }
    Some(T::from_bits(result))
}

/// Signed counterpart of [`decode_uint_multi_byte`].
pub fn decode_int_multi_byte<T: SignedLeb>(bytes: &[u8], offset: usize) -> (Option<T>, usize) {
    match load_leb_window::<T>(bytes, offset) {
        Some(window) => {
            // Sign-extend from the 56 gathered bits.
            let value = ((gather_leb_payloads(window.bytes) << 8) as i64) >> 8;
            (Some(T::from_bits(value as u64)), offset + window.length)
        }
        None => {
            let mut offset = offset;
            let result = decode_int_byte_loop::<T>(bytes, &mut offset);
            (result, offset)
        }
    }
}

/// Decodes a signed LEB128 number at `*offset`; see [`decode_uint`].
#[must_use]
pub fn decode_int<T: SignedLeb>(bytes: &[u8], offset: &mut usize) -> Option<T> {
    let &first_byte = bytes.get(*offset)?;
    if first_byte & 0x80 == 0 {
        *offset += 1;
        // Sign-extend from bit 6.
        let value = (((first_byte << 1) as i8) >> 1) as i64;
        return Some(T::from_bits(value as u64));
    }
    let (result, new_offset) = decode_int_multi_byte::<T>(bytes, *offset);
    *offset = new_offset;
    result
}

/// Decodes a `u32`; see [`decode_uint`].
#[must_use]
pub fn decode_uint32(bytes: &[u8], offset: &mut usize) -> Option<u32> {
    decode_uint::<u32>(bytes, offset)
}

/// Decodes a `u64`; see [`decode_uint`].
#[must_use]
pub fn decode_uint64(bytes: &[u8], offset: &mut usize) -> Option<u64> {
    decode_uint::<u64>(bytes, offset)
}

/// Decodes an `i32`; see [`decode_int`].
#[must_use]
pub fn decode_int32(bytes: &[u8], offset: &mut usize) -> Option<i32> {
    decode_int::<i32>(bytes, offset)
}

/// Decodes an `i64`; see [`decode_int`].
#[must_use]
pub fn decode_int64(bytes: &[u8], offset: &mut usize) -> Option<i64> {
    decode_int::<i64>(bytes, offset)
}

/// For streams this process encoded itself, where a malformed number is a bug
/// rather than input. Panics on malformed input.
pub fn decode_uint_or_crash<T: UnsignedLeb>(bytes: &[u8], offset: &mut usize) -> T {
    decode_uint::<T>(bytes, offset).expect("malformed LEB128 in a stream this process encoded")
}

/// Signed counterpart of [`decode_uint_or_crash`].
pub fn decode_int_or_crash<T: SignedLeb>(bytes: &[u8], offset: &mut usize) -> T {
    decode_int::<T>(bytes, offset).expect("malformed LEB128 in a stream this process encoded")
}

/// [`decode_uint_or_crash`] for `u32`.
pub fn decode_uint32_or_crash(bytes: &[u8], offset: &mut usize) -> u32 {
    decode_uint_or_crash::<u32>(bytes, offset)
}

/// [`decode_uint_or_crash`] for `u64`.
pub fn decode_uint64_or_crash(bytes: &[u8], offset: &mut usize) -> u64 {
    decode_uint_or_crash::<u64>(bytes, offset)
}

/// [`decode_int_or_crash`] for `i32`.
pub fn decode_int32_or_crash(bytes: &[u8], offset: &mut usize) -> i32 {
    decode_int_or_crash::<i32>(bytes, offset)
}

/// [`decode_int_or_crash`] for `i64`.
pub fn decode_int64_or_crash(bytes: &[u8], offset: &mut usize) -> i64 {
    decode_int_or_crash::<i64>(bytes, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wasm::leb_encoder::{encode_int, encode_uint};

    /// Decodes at offset 0 and returns the value and the final offset.
    fn u32_at(bytes: &[u8]) -> (Option<u32>, usize) {
        let mut offset = 0;
        let value = decode_uint32(bytes, &mut offset);
        (value, offset)
    }

    fn u64_at(bytes: &[u8]) -> (Option<u64>, usize) {
        let mut offset = 0;
        let value = decode_uint64(bytes, &mut offset);
        (value, offset)
    }

    fn i32_at(bytes: &[u8]) -> (Option<i32>, usize) {
        let mut offset = 0;
        let value = decode_int32(bytes, &mut offset);
        (value, offset)
    }

    fn i64_at(bytes: &[u8]) -> (Option<i64>, usize) {
        let mut offset = 0;
        let value = decode_int64(bytes, &mut offset);
        (value, offset)
    }

    /// An independent decoder written from the LEB128 definition rather than
    /// from the upstream code. Returns the value as `i128` and the number of
    /// bytes consumed, or `None` and the bytes consumed.
    fn reference<T: LebInteger>(bytes: &[u8]) -> (Option<i128>, usize) {
        let max = max_byte_length::<T>();
        let mut value: i128 = 0;
        for (i, &byte) in bytes.iter().take(max).enumerate() {
            value |= i128::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 == 0 {
                let used_bits = 7 * (i as u32 + 1);
                if T::SIGNED && byte & 0x40 != 0 {
                    value -= 1i128 << used_bits;
                }
                let bits = T::BITS;
                let (min, max_value) = if T::SIGNED {
                    (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
                } else {
                    (0, (1i128 << bits) - 1)
                };
                let in_range = (min..=max_value).contains(&value);
                return (in_range.then_some(value), i + 1);
            }
        }
        (None, max.min(bytes.len()))
    }

    /// Deterministic generator; no dependencies are available for this.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn widths_and_masks_match_upstream() {
        assert_eq!(max_byte_length::<u8>(), 2);
        assert_eq!(max_byte_length::<u16>(), 3);
        assert_eq!(max_byte_length::<u32>(), 5);
        assert_eq!(max_byte_length::<u64>(), 10);
        assert_eq!(max_byte_length::<i32>(), 5);
        assert_eq!(max_byte_length::<i64>(), 10);
        assert_eq!(last_byte_mask::<u32>(), !0xf);
        assert_eq!(last_byte_mask::<u64>(), !1);
    }

    #[test]
    fn single_byte_values() {
        assert_eq!(u32_at(&[0x00]), (Some(0), 1));
        assert_eq!(u32_at(&[0x7f]), (Some(127), 1));
        assert_eq!(u64_at(&[0x2a]), (Some(42), 1));
        assert_eq!(i32_at(&[0x00]), (Some(0), 1));
        assert_eq!(i32_at(&[0x3f]), (Some(63), 1));
        assert_eq!(i32_at(&[0x40]), (Some(-64), 1));
        assert_eq!(i32_at(&[0x7f]), (Some(-1), 1));
        assert_eq!(i64_at(&[0x7f]), (Some(-1), 1));
        assert_eq!(i64_at(&[0x41]), (Some(-63), 1));
    }

    #[test]
    fn known_multi_byte_values() {
        // Examples from the LEB128 article and the WebAssembly spec.
        assert_eq!(u32_at(&[0xe5, 0x8e, 0x26]), (Some(624485), 3));
        assert_eq!(i32_at(&[0xc0, 0xbb, 0x78]), (Some(-123456), 3));
        assert_eq!(u32_at(&[0x80, 0x01]), (Some(128), 2));
        assert_eq!(i32_at(&[0x80, 0x7f]), (Some(-128), 2));
        assert_eq!(i32_at(&[0xff, 0x00]), (Some(127), 2));
        assert_eq!(u32_at(&[0xff, 0xff, 0xff, 0xff, 0x0f]), (Some(u32::MAX), 5));
        assert_eq!(i32_at(&[0xff, 0xff, 0xff, 0xff, 0x07]), (Some(i32::MAX), 5));
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x78]), (Some(i32::MIN), 5));
        let u64_max = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert_eq!(u64_at(&u64_max), (Some(u64::MAX), 10));
        let i64_min = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7f];
        assert_eq!(i64_at(&i64_min), (Some(i64::MIN), 10));
        let i64_max = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
        assert_eq!(i64_at(&i64_max), (Some(i64::MAX), 10));
    }

    #[test]
    fn decoding_stops_after_the_number() {
        let bytes = [0x81, 0x01, 0x2a, 0xbb];
        let mut offset = 0;
        assert_eq!(decode_uint32(&bytes, &mut offset), Some(129));
        assert_eq!(offset, 2);
        assert_eq!(decode_uint32(&bytes, &mut offset), Some(0x2a));
        // 0xbb has its continuation bit set and nothing follows it.
        assert_eq!(decode_uint32(&bytes, &mut offset), None);
    }

    #[test]
    fn noncanonical_unsigned_encodings_are_valid() {
        // Zero padded to every legal length.
        assert_eq!(u32_at(&[0x80, 0x00]), (Some(0), 2));
        assert_eq!(u32_at(&[0x80, 0x80, 0x00]), (Some(0), 3));
        assert_eq!(u32_at(&[0x80, 0x80, 0x80, 0x00]), (Some(0), 4));
        assert_eq!(u32_at(&[0x80, 0x80, 0x80, 0x80, 0x00]), (Some(0), 5));
        assert_eq!(u32_at(&[0xff, 0x80, 0x80, 0x80, 0x00]), (Some(127), 5));
        assert_eq!(u32_at(&[0x81, 0x80, 0x00]), (Some(1), 3));
        let padded_zero_64 = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
        assert_eq!(u64_at(&padded_zero_64), (Some(0), 10));
        // Eight, nine and ten byte padded numbers exercise both decoder paths.
        assert_eq!(
            u64_at(&[0x85, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00]),
            (Some(5), 8)
        );
        assert_eq!(
            u64_at(&[0x85, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00]),
            (Some(5), 9)
        );
    }

    #[test]
    fn noncanonical_signed_encodings_are_valid() {
        assert_eq!(i32_at(&[0x80, 0x00]), (Some(0), 2));
        assert_eq!(i32_at(&[0xff, 0x7f]), (Some(-1), 2));
        assert_eq!(i32_at(&[0xff, 0xff, 0xff, 0xff, 0x7f]), (Some(-1), 5));
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x00]), (Some(0), 5));
        assert_eq!(i32_at(&[0x81, 0x80, 0x80, 0x80, 0x00]), (Some(1), 5));
        assert_eq!(i32_at(&[0xc0, 0xff, 0xff, 0xff, 0x7f]), (Some(-64), 5));
        assert_eq!(
            i32_at(&[0xff, 0xff, 0xff, 0xff, 0x78]),
            (Some(0x8fff_ffff_u32 as i32), 5)
        );
        let minus_one = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f];
        assert_eq!(i64_at(&minus_one), (Some(-1), 10));
        let zero = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
        assert_eq!(i64_at(&zero), (Some(0), 10));
        assert_eq!(
            i64_at(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]),
            (Some(-1), 8)
        );
    }

    #[test]
    fn empty_input_and_offsets_past_the_end_fail_without_moving() {
        for bytes in [&[][..], &[0x05][..]] {
            let mut offset = bytes.len();
            assert_eq!(decode_uint32(bytes, &mut offset), None);
            assert_eq!(decode_int64(bytes, &mut offset), None);
            assert_eq!(offset, bytes.len());
        }
        let mut offset = 100;
        assert_eq!(decode_uint64(&[1, 2, 3], &mut offset), None);
        assert_eq!(offset, 100);
        assert_eq!(decode_int_multi_byte::<i32>(&[], 0), (None, 0));
        assert_eq!(decode_uint_multi_byte::<u32>(&[], 3), (None, 3));
        let mut offset = 0;
        assert_eq!(decode_uint_byte_loop::<u32>(&[], &mut offset), None);
        assert_eq!(offset, 0);
    }

    #[test]
    fn truncated_numbers_fail_and_consume_what_was_present() {
        assert_eq!(u32_at(&[0x80]), (None, 1));
        assert_eq!(u32_at(&[0x80, 0x80]), (None, 2));
        assert_eq!(u32_at(&[0xff, 0xff, 0xff, 0xff]), (None, 4));
        assert_eq!(i32_at(&[0xff, 0xff, 0xff]), (None, 3));
        assert_eq!(u64_at(&[0x80; 9]), (None, 9));
        assert_eq!(i64_at(&[0xff; 7]), (None, 7));
        // Also when the truncated number is preceded by other bytes.
        let bytes = [0x01, 0x80, 0x80];
        let mut offset = 1;
        assert_eq!(decode_uint32(&bytes, &mut offset), None);
        assert_eq!(offset, 3);
    }

    #[test]
    fn overlong_numbers_fail_after_the_maximum_length() {
        // A sixth byte is never read for a 32-bit number.
        assert_eq!(u32_at(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x00]), (None, 5));
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x00]), (None, 5));
        assert_eq!(u32_at(&[0xff; 12]), (None, 5));
        // An eleventh byte is never read for a 64-bit number.
        let mut long = [0x80; 12];
        long[10] = 0x00;
        assert_eq!(u64_at(&long), (None, 10));
        assert_eq!(i64_at(&long), (None, 10));
        assert_eq!(u64_at(&[0xff; 16]), (None, 10));
    }

    #[test]
    fn terminal_byte_overflow_fails_and_consumes_the_number() {
        // Bit 4 of the fifth byte would be bit 32.
        assert_eq!(u32_at(&[0xff, 0xff, 0xff, 0xff, 0x10]), (None, 5));
        assert_eq!(u32_at(&[0x80, 0x80, 0x80, 0x80, 0x7f]), (None, 5));
        // 2^32 does not fit in 32 bits but fits in 64.
        assert_eq!(u32_at(&[0x80, 0x80, 0x80, 0x80, 0x10]), (None, 5));
        assert_eq!(u64_at(&[0x80, 0x80, 0x80, 0x80, 0x10]), (Some(1 << 32), 5));
        // u64: the tenth byte may only be 0 or 1.
        let mut ten = [0xff; 10];
        ten[9] = 0x02;
        assert_eq!(u64_at(&ten), (None, 10));
        ten[9] = 0x7f;
        assert_eq!(u64_at(&ten), (None, 10));
    }

    #[test]
    fn signed_terminal_byte_must_agree_with_the_sign() {
        // Positive numbers: bits above the 31st must be zero.
        assert_eq!(i32_at(&[0xff, 0xff, 0xff, 0xff, 0x08]), (None, 5));
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x10]), (None, 5));
        // Negative numbers: bits above the 31st must be one.
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x47]), (None, 5));
        assert_eq!(i32_at(&[0x80, 0x80, 0x80, 0x80, 0x70]), (None, 5));
        // i64: the tenth byte is exactly 0x00 or 0x7f.
        for tenth in 1..=0x7e_u8 {
            let mut bytes = [0x80; 10];
            bytes[9] = tenth;
            assert_eq!(i64_at(&bytes), (None, 10), "tenth byte {tenth:#x}");
        }
    }

    #[test]
    fn failure_offsets_agree_between_the_window_and_the_byte_loop() {
        // These inputs are long enough for the window path to look at them and
        // reject them, after which the byte loop determines the offset.
        let overflow = [0xff, 0xff, 0xff, 0xff, 0x10, 0, 0, 0, 0];
        assert_eq!(u32_at(&overflow), (None, 5));
        let overlong = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00, 0, 0];
        assert_eq!(u32_at(&overlong), (None, 5));
        assert_eq!(u64_at(&overlong), (Some(0), 7));
        let unterminated = [0x80; 9];
        assert_eq!(u32_at(&unterminated), (None, 5));
        assert_eq!(u64_at(&unterminated), (None, 9));
        assert!(load_leb_window::<u32>(&overflow, 0).is_none());
        assert!(load_leb_window::<u32>(&overlong, 0).is_none());
    }

    #[test]
    fn window_decodes_what_it_accepts() {
        let bytes = [0xe5, 0x8e, 0x26, 0xff, 0xff, 0xff, 0xff, 0xff];
        let window = load_leb_window::<u32>(&bytes, 0).unwrap();
        assert_eq!(window.length, 3);
        assert_eq!(window.bytes, 0x26_8e_e5);
        assert_eq!(gather_leb_payloads(window.bytes), 624485);
        // Fewer than eight bytes: no window.
        assert!(load_leb_window::<u32>(&bytes[..7], 0).is_none());
        assert!(load_leb_window::<u32>(&bytes, 1).is_none());
        // Offsets past the end do not panic.
        assert!(load_leb_window::<u32>(&bytes, 100).is_none());
        let negative = [0xc0, 0xbb, 0x78, 0, 0, 0, 0, 0];
        let window = load_leb_window::<i32>(&negative, 0).unwrap();
        assert_eq!(window.length, 3);
        // The bits above the number are filled with the sign.
        assert_eq!(window.bytes >> 22, (1 << 42) - 1);
    }

    #[test]
    fn narrow_types_follow_the_same_rules() {
        let mut offset = 0;
        assert_eq!(decode_uint::<u8>(&[0xff, 0x01], &mut offset), Some(0xff));
        offset = 0;
        assert_eq!(decode_uint::<u8>(&[0x80, 0x02], &mut offset), None);
        assert_eq!(offset, 2);
        offset = 0;
        assert_eq!(
            decode_uint::<u16>(&[0xff, 0xff, 0x03], &mut offset),
            Some(0xffff)
        );
        offset = 0;
        assert_eq!(decode_uint::<u16>(&[0xff, 0xff, 0x04], &mut offset), None);
        offset = 0;
        assert_eq!(decode_int::<i8>(&[0x80, 0x7f], &mut offset), Some(-128));
        offset = 0;
        assert_eq!(decode_int::<i8>(&[0x80, 0x01], &mut offset), None);
        offset = 0;
        assert_eq!(
            decode_int::<i16>(&[0x80, 0x80, 0x7e], &mut offset),
            Some(i16::MIN)
        );
        offset = 0;
        assert_eq!(decode_int::<i8>(&[0x40], &mut offset), Some(-64));
    }

    #[test]
    fn matches_the_reference_decoder_on_random_inputs() {
        let mut rng = Lcg(0x5eed);
        for _ in 0..200_000 {
            let len = (rng.next() % 14) as usize;
            let mut buffer = vec![0u8; len + 3];
            for byte in &mut buffer {
                let r = rng.next();
                // Bias towards continuation bytes so long numbers occur.
                let payload = (r & 0x7f) as u8;
                *byte = match (r >> 8) % 8 {
                    0 | 1 => payload,
                    2 => 0x00,
                    3 => 0x7f | 0x80,
                    _ => payload | 0x80,
                };
            }
            let start = (rng.next() % 3) as usize;
            let bytes = &buffer[start..];
            let slice = &bytes[..bytes.len().min(len)];
            check::<u32>(slice);
            check::<u64>(slice);
            check::<i32>(slice);
            check::<i64>(slice);
            check::<u16>(slice);
            check::<i16>(slice);
            check::<u8>(slice);
            check::<i8>(slice);
            // The offset form: the same number preceded by a prefix.
            let mut prefixed = vec![0xaa, 0xbb];
            prefixed.extend_from_slice(slice);
            let mut offset = 2;
            let expected = reference::<u32>(slice);
            assert_eq!(
                decode_uint32(&prefixed, &mut offset).map(i128::from),
                expected.0
            );
            assert_eq!(offset - 2, expected.1.min(slice.len()));
        }
    }

    /// Checks one decode of `bytes` against the reference decoder, including
    /// the final offset, on the public path and on the byte loop alone.
    fn check<T>(bytes: &[u8])
    where
        T: LebInteger + Dispatch,
    {
        let (want_value, want_consumed) = reference::<T>(bytes);
        let consumed = if bytes.is_empty() { 0 } else { want_consumed };
        let (got, got_offset) = T::decode_public(bytes);
        assert_eq!(got, want_value, "{bytes:02x?}");
        assert_eq!(got_offset, consumed, "{bytes:02x?}");
        let (loop_got, loop_offset) = T::decode_loop(bytes);
        assert_eq!(loop_got, want_value, "loop {bytes:02x?}");
        assert_eq!(loop_offset, consumed, "loop {bytes:02x?}");
    }

    /// Lets the generic [`check`] call the unsigned or signed entry points.
    trait Dispatch: Sized {
        fn decode_public(bytes: &[u8]) -> (Option<i128>, usize);
        fn decode_loop(bytes: &[u8]) -> (Option<i128>, usize);
    }

    macro_rules! impl_dispatch {
        ($t:ty, $decode:ident, $loop:ident) => {
            impl Dispatch for $t {
                fn decode_public(bytes: &[u8]) -> (Option<i128>, usize) {
                    let mut offset = 0;
                    let value = $decode::<$t>(bytes, &mut offset).map(i128::from);
                    (value, offset)
                }
                fn decode_loop(bytes: &[u8]) -> (Option<i128>, usize) {
                    let mut offset = 0;
                    let value = $loop::<$t>(bytes, &mut offset).map(i128::from);
                    (value, offset)
                }
            }
        };
    }

    impl_dispatch!(u8, decode_uint, decode_uint_byte_loop);
    impl_dispatch!(u16, decode_uint, decode_uint_byte_loop);
    impl_dispatch!(u32, decode_uint, decode_uint_byte_loop);
    impl_dispatch!(u64, decode_uint, decode_uint_byte_loop);
    impl_dispatch!(i8, decode_int, decode_int_byte_loop);
    impl_dispatch!(i16, decode_int, decode_int_byte_loop);
    impl_dispatch!(i32, decode_int, decode_int_byte_loop);
    impl_dispatch!(i64, decode_int, decode_int_byte_loop);

    #[test]
    fn every_one_and_two_byte_input_matches_the_reference() {
        for first in 0..=255u8 {
            check::<u32>(&[first]);
            check::<i32>(&[first]);
            check::<u64>(&[first]);
            check::<i64>(&[first]);
            for second in 0..=255u8 {
                check::<u32>(&[first, second]);
                check::<i32>(&[first, second]);
                check::<u8>(&[first, second]);
                check::<i8>(&[first, second]);
                check::<u64>(&[first, second]);
                check::<i64>(&[first, second]);
            }
        }
    }

    #[test]
    fn every_terminal_byte_of_a_maximum_length_number_matches_the_reference() {
        for last in 0..=255u8 {
            let mut five = [0xff; 5];
            five[4] = last;
            check::<u32>(&five);
            check::<i32>(&five);
            let mut padded = [0x80; 13];
            padded[4] = last;
            check::<u32>(&padded);
            check::<i32>(&padded);
            for fill in [0x80, 0xff] {
                let mut ten = [fill; 13];
                ten[9] = last;
                check::<u64>(&ten);
                check::<i64>(&ten);
            }
        }
    }

    #[test]
    fn round_trips_boundary_values() {
        let unsigned: [u64; 14] = [
            0,
            1,
            0x7f,
            0x80,
            0x3fff,
            0x4000,
            0x1f_ffff,
            0x20_0000,
            0x0fff_ffff,
            0x1000_0000,
            u32::MAX as u64,
            u32::MAX as u64 + 1,
            u64::MAX - 1,
            u64::MAX,
        ];
        for value in unsigned {
            let mut bytes = Vec::new();
            encode_uint(&mut bytes, value);
            let mut offset = 0;
            assert_eq!(decode_uint64_or_crash(&bytes, &mut offset), value);
            assert_eq!(offset, bytes.len());
            if let Ok(narrow) = u32::try_from(value) {
                let mut bytes = Vec::new();
                encode_uint(&mut bytes, narrow);
                let mut offset = 0;
                assert_eq!(decode_uint32_or_crash(&bytes, &mut offset), narrow);
                assert_eq!(offset, bytes.len());
            }
        }
        let signed: [i64; 15] = [
            0,
            1,
            -1,
            63,
            64,
            -64,
            -65,
            8191,
            -8192,
            i32::MAX as i64,
            i32::MIN as i64,
            i32::MAX as i64 + 1,
            i32::MIN as i64 - 1,
            i64::MAX,
            i64::MIN,
        ];
        for value in signed {
            let mut bytes = Vec::new();
            encode_int(&mut bytes, value);
            let mut offset = 0;
            assert_eq!(decode_int64_or_crash(&bytes, &mut offset), value);
            assert_eq!(offset, bytes.len());
            if let Ok(narrow) = i32::try_from(value) {
                let mut bytes = Vec::new();
                encode_int(&mut bytes, narrow);
                let mut offset = 0;
                assert_eq!(decode_int32_or_crash(&bytes, &mut offset), narrow);
                assert_eq!(offset, bytes.len());
            }
        }
    }

    #[test]
    fn round_trips_random_values() {
        let mut rng = Lcg(42);
        for _ in 0..50_000 {
            let wide = (rng.next() << 31) ^ rng.next() ^ (rng.next() << 62);
            let value = wide >> (rng.next() % 64);
            let mut bytes = Vec::new();
            encode_uint(&mut bytes, value);
            assert_eq!(u64_at(&bytes), (Some(value), bytes.len()));
            let signed = (value as i64) >> (rng.next() % 3);
            let mut bytes = Vec::new();
            encode_int(&mut bytes, signed);
            assert_eq!(i64_at(&bytes), (Some(signed), bytes.len()));
        }
    }

    #[test]
    #[should_panic(expected = "malformed LEB128")]
    fn or_crash_panics_on_malformed_input() {
        let mut offset = 0;
        let _ = decode_uint32_or_crash(&[0x80], &mut offset);
    }

    #[test]
    #[should_panic(expected = "malformed LEB128")]
    fn signed_or_crash_panics_on_overflow() {
        let mut offset = 0;
        let _ = decode_int32_or_crash(&[0xff, 0xff, 0xff, 0xff, 0x08], &mut offset);
    }
}
