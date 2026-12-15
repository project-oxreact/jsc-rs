// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND MIT
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts TypedArray scalar access and DataView byte access from
// WebKit:
//
//   Source/JavaScriptCore/runtime/ArrayBuffer.cpp
//   Source/JavaScriptCore/runtime/ArrayBuffer.h
//   Source/JavaScriptCore/runtime/ArrayBufferView.cpp
//   Source/JavaScriptCore/runtime/ArrayBufferView.h
//   Source/JavaScriptCore/runtime/DataView.cpp
//   Source/JavaScriptCore/runtime/DataView.h
//   Source/JavaScriptCore/runtime/ExceptionHelpers.h
//   Source/JavaScriptCore/runtime/GenericTypedArrayView.h
//   Source/JavaScriptCore/runtime/GenericTypedArrayViewInlines.h
//   Source/JavaScriptCore/runtime/JSArrayBufferView.h
//   Source/JavaScriptCore/runtime/JSArrayBufferViewInlines.h
//   Source/JavaScriptCore/runtime/JSArrayBufferViewInlinesLight.h
//   Source/JavaScriptCore/runtime/JSDataView.cpp
//   Source/JavaScriptCore/runtime/JSDataView.h
//   Source/JavaScriptCore/runtime/JSDataViewPrototype.cpp
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayView.h
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewConstructorInlines.h
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewInlines.h
//   Source/JavaScriptCore/runtime/MathCommon.h
//   Source/JavaScriptCore/runtime/PureNaN.h
//   Source/JavaScriptCore/runtime/ToNativeFromValue.h
//   Source/JavaScriptCore/runtime/TypedArrayAdaptors.h
//   Source/JavaScriptCore/runtime/TypedArrayType.h
//   Source/WTF/wtf/FlipBytes.h
//   Source/WTF/wtf/Float16.h
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The TypedArray, ArrayBuffer, DataView, integer conversion and pure NaN
// algorithms are covered by the following notice:
//
// Copyright (C) 2009-2024 Apple Inc. All rights reserved.
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2013-2022 Apple Inc. All rights reserved.
// Copyright (C) 2013-2023 Apple Inc. All rights reserved.
// Copyright (C) 2013-2024 Apple Inc. All rights reserved.
// Copyright (C) 2013-2026 Apple Inc. All rights reserved.
// Copyright (C) 2014 Apple Inc. All rights reserved.
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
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
// The `toIndex` range checks are also covered by:
//
// Copyright (C) 2008-2021 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
//
// 1.  Redistributions of source code must retain the above copyright
//     notice, this list of conditions and the following disclaimer.
// 2.  Redistributions in binary form must reproduce the above copyright
//     notice, this list of conditions and the following disclaimer in the
//     documentation and/or other materials provided with the distribution.
// 3.  Neither the name of Apple Inc. ("Apple") nor the names of
//     its contributors may be used to endorse or promote products derived
//     from this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY APPLE AND ITS CONTRIBUTORS "AS IS" AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL APPLE OR ITS CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// The Float16 algorithms are covered by the following notices:
//
// Copyright (C) 2024 Apple Inc. All rights reserved.
// Copyright (C) 2011 the V8 project authors. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1.  Redistributions of source code must retain the above copyright
//     notice, this list of conditions and the following disclaimer.
// 2.  Redistributions in binary form must reproduce the above copyright
//     notice, this list of conditions and the following disclaimer in the
//     documentation and/or other materials provided with the distribution.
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
// Part of the Float16 code is from https://github.com/Maratyszcza/FP16
//
// The MIT License (MIT)
//
// Copyright (c) 2017 Facebook Inc.
// Copyright (c) 2017 Georgia Institute of Technology
// Copyright 2019 Google LLC
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

//! TypedArray element access and DataView byte access.
//!
//! This module ports the scalar paths of `JSC::JSGenericTypedArrayView`,
//! `JSC::DataView` and `JSC::ArrayBufferView`, together with the numeric
//! conversions in `JSC::TypedArrayAdaptors` and `WTF::Float16`.
//!
//! An [`ArrayBuffer`] is a reference-counted byte buffer that can be
//! detached. It can also be resizable, in which case views retain their
//! original byte offset and length: fixed-length views become out of bounds
//! while the buffer is too small and become valid again when it grows, while
//! auto-length views track the current buffer size. A detached or
//! out-of-bounds view reports length zero, and indexed writes are silently
//! ignored after the value has been converted.
//!
//! TypedArray elements use the host's native byte order, like JSC. DataView
//! access takes an explicit little-endian flag and converts to and from the
//! requested byte order. BigInt64 and BigUint64 elements are represented by
//! `i64` and `u64`; assigning either to either element wraps modulo 2^64.
//!
//! Offsets and lengths are Rust integers. Use [`to_index`] on a JavaScript
//! Number to model the `ToIndex` coercion before calling a constructor or
//! accessor. Buffer storage is a `Vec`, so allocator failure aborts instead of
//! throwing, and JSC's platform-specific `MAX_ARRAY_BUFFER_SIZE` limit is not
//! enforced.
//!
//! SharedArrayBuffer wrappers are VM-local. Only their synchronized backing
//! bytes can cross threads. Bulk methods live in [`crate::typed_methods`].

use crate::wasm_exec::Memory;
use core::fmt;
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The largest exact integer index accepted by `ToIndex`, 2^53 - 1.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The pure NaN bit pattern used by `JSC::PNaN`.
const PURE_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;

/// The element types shared by TypedArray views and DataView accessors.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ElementType {
    /// Signed 8-bit integer.
    Int8,
    /// Unsigned 8-bit integer.
    Uint8,
    /// Unsigned 8-bit integer with clamping and ties-to-even rounding.
    Uint8Clamped,
    /// Signed 16-bit integer.
    Int16,
    /// Unsigned 16-bit integer.
    Uint16,
    /// Signed 32-bit integer.
    Int32,
    /// Unsigned 32-bit integer.
    Uint32,
    /// IEEE 754 binary16.
    Float16,
    /// IEEE 754 binary32.
    Float32,
    /// IEEE 754 binary64.
    Float64,
    /// Signed 64-bit BigInt.
    BigInt64,
    /// Unsigned 64-bit BigInt.
    BigUint64,
}

impl ElementType {
    /// Every element type in `TypedArrayType` order.
    pub const ALL: [Self; 12] = [
        Self::Int8,
        Self::Uint8,
        Self::Uint8Clamped,
        Self::Int16,
        Self::Uint16,
        Self::Int32,
        Self::Uint32,
        Self::Float16,
        Self::Float32,
        Self::Float64,
        Self::BigInt64,
        Self::BigUint64,
    ];

    /// The element size in bytes, `JSC::elementSize`.
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 | Self::Float16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }

    /// Whether this is one of the BigInt element types.
    #[must_use]
    pub const fn is_bigint(self) -> bool {
        matches!(self, Self::BigInt64 | Self::BigUint64)
    }

    /// Whether this is one of the floating-point element types.
    #[must_use]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::Float16 | Self::Float32 | Self::Float64)
    }

    /// The native constructor frame reported on a typed array exception.
    pub(crate) const fn constructor_name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float16 => "Float16Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
            Self::BigInt64 => "BigInt64Array",
            Self::BigUint64 => "BigUint64Array",
        }
    }

    /// The unqualified element name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8",
            Self::Uint8 => "Uint8",
            Self::Uint8Clamped => "Uint8Clamped",
            Self::Int16 => "Int16",
            Self::Uint16 => "Uint16",
            Self::Int32 => "Int32",
            Self::Uint32 => "Uint32",
            Self::Float16 => "Float16",
            Self::Float32 => "Float32",
            Self::Float64 => "Float64",
            Self::BigInt64 => "BigInt64",
            Self::BigUint64 => "BigUint64",
        }
    }
}

/// A JavaScript value produced by, or accepted for, an element accessor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// A Number.
    Number(f64),
    /// A BigInt whose `ToBigInt64` result is the payload.
    BigInt64(i64),
    /// A BigInt whose `ToBigUint64` result is the payload.
    BigUint64(u64),
}

impl Value {
    /// Returns this value as a Number.
    #[must_use]
    pub const fn as_number(self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(value),
            Self::BigInt64(_) | Self::BigUint64(_) => None,
        }
    }

    /// Returns this value's ToBigInt64 result, wrapping `BigUint64`.
    #[must_use]
    pub const fn as_i64(self) -> Option<i64> {
        match self {
            Self::BigInt64(value) => Some(value),
            Self::BigUint64(value) => Some(value as i64),
            Self::Number(_) => None,
        }
    }

    /// Returns this value's ToBigUint64 result, wrapping `BigInt64`.
    #[must_use]
    pub const fn as_u64(self) -> Option<u64> {
        match self {
            Self::BigUint64(value) => Some(value),
            Self::BigInt64(value) => Some(value as u64),
            Self::Number(_) => None,
        }
    }
}

/// The TypeError cases raised by the ported operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypeError {
    /// A view operation reached a detached or out-of-bounds view.
    Detached,
    /// A constructor received a detached buffer.
    BufferAlreadyDetached,
    /// `ArrayBuffer.prototype.resize` reached a detached buffer.
    ReceiverDetached,
    /// `ArrayBuffer.prototype.resize` reached a non-resizable buffer.
    NotResizable,
    /// A BigInt was supplied where a Number was required.
    BigIntToNumber,
    /// A Number was supplied where a BigInt was required.
    NumberToBigInt,
    /// A typed-array source and destination have different content types.
    ContentTypeMismatch,
}

impl fmt::Display for TypeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Detached => {
                "Underlying ArrayBuffer has been detached from the view or out-of-bounds"
            }
            Self::BufferAlreadyDetached => "Buffer is already detached",
            Self::ReceiverDetached => "Receiver is detached",
            Self::NotResizable => "ArrayBuffer is not resizable",
            Self::BigIntToNumber => "Conversion from 'BigInt' to 'number' is not allowed.",
            Self::NumberToBigInt => "Invalid argument type in ToBigInt operation",
            Self::ContentTypeMismatch => {
                "Content types of source and destination typed arrays are different"
            }
        })
    }
}

/// The RangeError cases raised by the ported operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeError {
    /// `ToIndex` received a negative value.
    IndexNegative,
    /// `ToIndex` received a value above 2^53 - 1.
    IndexTooLarge,
    /// A DataView byte offset is beyond the backing buffer.
    ByteOffsetExceedsBuffer,
    /// A view's length does not fit in the backing buffer.
    LengthOutOfRangeOfBuffer,
    /// A TypedArray byte offset is not a multiple of the element size.
    MisalignedByteOffset,
    /// The remaining bytes are not a multiple of the element size.
    LengthNotMultipleOfElementSize,
    /// A DataView accessor is outside the view.
    OutOfBoundsAccess,
    /// The initial buffer length exceeds `maxByteLength`.
    LengthExceedsMaxByteLength,
    /// A resize request exceeds `maxByteLength`.
    ResizeFailed,
    /// A `TypedArray.prototype.set` offset was negative.
    OffsetNegative,
    /// A `TypedArray.prototype.set` source range does not fit the target.
    SetOutOfBounds,
}

impl fmt::Display for RangeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IndexNegative => formatter.write_str("byteOffset cannot be negative"),
            Self::IndexTooLarge => formatter.write_str("byteOffset larger than (2 ** 53) - 1"),
            Self::ByteOffsetExceedsBuffer => {
                formatter.write_str("byteOffset exceeds source ArrayBuffer byteLength")
            }
            Self::LengthOutOfRangeOfBuffer => formatter.write_str("Length out of range of buffer"),
            Self::MisalignedByteOffset => {
                formatter.write_str("byteOffset modulo TypedArray.BYTES_PER_ELEMENT must be 0")
            }
            Self::LengthNotMultipleOfElementSize => formatter.write_str(
                "ArrayBuffer length minus the byteOffset is not a multiple of the element size",
            ),
            Self::OutOfBoundsAccess => formatter.write_str("Out of bounds access"),
            Self::LengthExceedsMaxByteLength => {
                formatter.write_str("ArrayBuffer length exceeds maxByteLength option")
            }
            Self::ResizeFailed => formatter.write_str("ArrayBuffer resize failed"),
            Self::OffsetNegative => formatter.write_str("Offset should not be negative"),
            Self::SetOutOfBounds => {
                formatter.write_str("Range consisting of offset and length are out of bounds")
            }
        }
    }
}

/// A ported operation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A TypeError.
    Type(TypeError),
    /// A RangeError.
    Range(RangeError),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Type(error) => fmt::Display::fmt(error, formatter),
            Self::Range(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for Error {}

impl From<TypeError> for Error {
    fn from(error: TypeError) -> Self {
        Self::Type(error)
    }
}

impl From<RangeError> for Error {
    fn from(error: RangeError) -> Self {
        Self::Range(error)
    }
}

pub use crate::numeric::{to_int32, to_uint32};

/// The Uint8Clamped conversion: clamp to [0, 255] and round ties to even.
#[must_use]
pub fn to_uint8_clamped(number: f64) -> u8 {
    if number.is_nan() || number < 0.0 {
        0
    } else if number > 255.0 {
        255
    } else {
        number.round_ties_even() as u8
    }
}

/// JavaScript `ToIndex`.
///
/// NaN becomes zero, fractions round toward zero, negative values raise
/// [`RangeError::IndexNegative`], and values above 2^53 - 1 raise
/// [`RangeError::IndexTooLarge`].
pub fn to_index(number: f64) -> Result<u64, Error> {
    if number.is_nan() {
        return Ok(0);
    }
    let integer = number.trunc();
    if integer < 0.0 {
        return Err(RangeError::IndexNegative.into());
    }
    if integer > MAX_SAFE_INTEGER as f64 {
        return Err(RangeError::IndexTooLarge.into());
    }
    Ok(integer as u64)
}

/// Replaces any NaN with the pure NaN `JSC::PNaN`.
#[must_use]
pub fn purify_nan(value: f64) -> f64 {
    if value.is_nan() {
        f64::from_bits(PURE_NAN_BITS)
    } else {
        value
    }
}

/// Converts an IEEE binary64 value to IEEE binary16 bits.
///
/// This is the portable `WTF::convertFloat64ToFloat16` algorithm: NaN maps to
/// the positive quiet NaN `0x7e00` with the sign preserved, overflow maps to
/// infinity, and subnormals round to nearest with ties to even.
#[must_use]
pub fn f64_to_f16_bits(value: f64) -> u16 {
    const SIGN_MASK: u64 = 1 << 63;
    const INFINITY: u64 = 2047 << 52;
    const INFINITY_AND_NAN_INFIMUM: u64 = (1023 + 16) << 52;
    const MIN_NORMAL: u64 = (1023 - 14) << 52;
    const DENORMAL_MAGIC: u64 = ((1023 - 14) + (52 - 10)) << 52;
    const ROUNDING_ADDEND: u64 = (1 << ((52 - 10) - 1)) - 1;
    const REBIAS_AND_ROUND: u64 = ((15u64.wrapping_sub(1023)) << 52).wrapping_add(ROUNDING_ADDEND);
    const QUIET_NAN: u16 = 0x7e00;
    const INFINITY16: u16 = 0x7c00;

    let mut bits = value.to_bits();
    let sign = bits & SIGN_MASK;
    bits ^= sign;

    let magnitude = if bits >= INFINITY_AND_NAN_INFIMUM {
        if bits > INFINITY {
            QUIET_NAN
        } else {
            INFINITY16
        }
    } else if bits < MIN_NORMAL {
        let rounded = f64::from_bits(bits) + f64::from_bits(DENORMAL_MAGIC);
        rounded.to_bits().wrapping_sub(DENORMAL_MAGIC) as u16
    } else {
        let mantissa_odd = (bits >> (52 - 10)) & 1;
        bits = bits
            .wrapping_add(REBIAS_AND_ROUND)
            .wrapping_add(mantissa_odd);
        (bits >> (52 - 10)) as u16
    };

    magnitude | ((sign >> 48) as u16)
}

/// Converts IEEE binary16 bits to an exact `f64`.
///
/// NaN payloads are not preserved and the sign of a NaN is retained; callers
/// that expose the value as a JavaScript Number must also apply
/// [`purify_nan`].
#[must_use]
pub fn f16_to_f64(bits: u16) -> f64 {
    let negative = bits & 0x8000 != 0;
    let sign = if negative { -1.0 } else { 1.0 };
    let exponent = (bits >> 10) & 0x1f;
    let fraction = f64::from(bits & 0x03ff);
    if exponent == 0x1f {
        if fraction == 0.0 {
            return if negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        // Multiplication does not reliably preserve a NaN sign, so set it
        // directly as the WTF sign-OR conversion does.
        let sign_bit = u64::from(bits & 0x8000) << 48;
        return f64::from_bits(PURE_NAN_BITS | sign_bit);
    }
    let magnitude = if exponent == 0 {
        fraction * 2f64.powi(-24)
    } else {
        (1.0 + fraction / 1024.0) * 2f64.powi(i32::from(exponent) - 15)
    };
    sign * magnitude
}

const NATIVE_LITTLE_ENDIAN: bool = cfg!(target_endian = "little");

fn read_u16(bytes: &[u8], little_endian: bool) -> u16 {
    let value = [bytes[0], bytes[1]];
    if little_endian {
        u16::from_le_bytes(value)
    } else {
        u16::from_be_bytes(value)
    }
}

fn read_u32(bytes: &[u8], little_endian: bool) -> u32 {
    let value = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if little_endian {
        u32::from_le_bytes(value)
    } else {
        u32::from_be_bytes(value)
    }
}

fn read_u64(bytes: &[u8], little_endian: bool) -> u64 {
    let value = [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ];
    if little_endian {
        u64::from_le_bytes(value)
    } else {
        u64::from_be_bytes(value)
    }
}

fn write_u16(value: u16, little_endian: bool) -> [u8; 2] {
    if little_endian {
        value.to_le_bytes()
    } else {
        value.to_be_bytes()
    }
}

fn write_u32(value: u32, little_endian: bool) -> [u8; 4] {
    if little_endian {
        value.to_le_bytes()
    } else {
        value.to_be_bytes()
    }
}

fn write_u64(value: u64, little_endian: bool) -> [u8; 8] {
    if little_endian {
        value.to_le_bytes()
    } else {
        value.to_be_bytes()
    }
}

fn encode_number(element: ElementType, value: f64, little_endian: bool) -> ([u8; 8], usize) {
    let mut bytes = [0u8; 8];
    let size = element.size();
    match element {
        ElementType::Int8 => bytes[0] = to_int32(value) as i8 as u8,
        ElementType::Uint8 => bytes[0] = to_int32(value) as u8,
        ElementType::Uint8Clamped => bytes[0] = to_uint8_clamped(value),
        ElementType::Int16 => {
            bytes[..2].copy_from_slice(&write_u16(to_int32(value) as i16 as u16, little_endian));
        }
        ElementType::Uint16 => {
            bytes[..2].copy_from_slice(&write_u16(to_int32(value) as u16, little_endian));
        }
        ElementType::Int32 => {
            bytes[..4].copy_from_slice(&write_u32(to_int32(value) as u32, little_endian));
        }
        ElementType::Uint32 => {
            bytes[..4].copy_from_slice(&write_u32(to_uint32(value), little_endian));
        }
        ElementType::Float16 => {
            bytes[..2].copy_from_slice(&write_u16(f64_to_f16_bits(value), little_endian));
        }
        ElementType::Float32 => {
            bytes[..4].copy_from_slice(&write_u32((value as f32).to_bits(), little_endian));
        }
        ElementType::Float64 => {
            bytes[..8].copy_from_slice(&write_u64(value.to_bits(), little_endian));
        }
        ElementType::BigInt64 | ElementType::BigUint64 => {
            unreachable!("BigInt elements are encoded from BigInt values")
        }
    }
    (bytes, size)
}

fn encode_int64(value: i64, little_endian: bool) -> ([u8; 8], usize) {
    (write_u64(value as u64, little_endian), 8)
}

fn encode_value(
    element: ElementType,
    value: Value,
    little_endian: bool,
) -> Result<([u8; 8], usize), Error> {
    match (element.is_bigint(), value) {
        (false, Value::Number(number)) => Ok(encode_number(element, number, little_endian)),
        (false, Value::BigInt64(_) | Value::BigUint64(_)) => Err(TypeError::BigIntToNumber.into()),
        (true, Value::Number(_)) => Err(TypeError::NumberToBigInt.into()),
        (true, Value::BigInt64(value)) => Ok(encode_int64(
            if element == ElementType::BigUint64 {
                value as u64 as i64
            } else {
                value
            },
            little_endian,
        )),
        (true, Value::BigUint64(value)) => Ok(encode_int64(value as i64, little_endian)),
    }
}

fn decode_number(element: ElementType, bytes: &[u8], little_endian: bool) -> f64 {
    purify_nan(decode_number_unpurified(element, bytes, little_endian))
}

/// Like [`decode_number`], but a NaN keeps its sign and payload bits, widened the way
/// the hardware conversions of `static_cast<double>` do (and quieted).
fn decode_number_unpurified(element: ElementType, bytes: &[u8], little_endian: bool) -> f64 {
    match element {
        ElementType::Int8 => f64::from(bytes[0] as i8),
        ElementType::Uint8 => f64::from(bytes[0]),
        ElementType::Uint8Clamped => f64::from(bytes[0]),
        ElementType::Int16 => f64::from(read_u16(bytes, little_endian) as i16),
        ElementType::Uint16 => f64::from(read_u16(bytes, little_endian)),
        ElementType::Int32 => f64::from(read_u32(bytes, little_endian) as i32),
        ElementType::Uint32 => f64::from(read_u32(bytes, little_endian)),
        ElementType::Float16 => {
            let bits = read_u16(bytes, little_endian);
            if bits & 0x7c00 == 0x7c00 && bits & 0x03ff != 0 {
                let sign = u64::from(bits & 0x8000) << 48;
                let payload = u64::from(bits & 0x03ff) << 42;
                f64::from_bits(sign | (0x7ff << 52) | (1 << 51) | payload)
            } else {
                f16_to_f64(bits)
            }
        }
        ElementType::Float32 => f64::from(f32::from_bits(read_u32(bytes, little_endian))),
        ElementType::Float64 => f64::from_bits(read_u64(bytes, little_endian)),
        ElementType::BigInt64 | ElementType::BigUint64 => {
            unreachable!("BigInt elements are decoded as BigInt values")
        }
    }
}

fn decode_value(element: ElementType, bytes: &[u8], little_endian: bool) -> Value {
    match element {
        ElementType::BigInt64 => Value::BigInt64(read_u64(bytes, little_endian) as i64),
        ElementType::BigUint64 => Value::BigUint64(read_u64(bytes, little_endian)),
        _ => Value::Number(decode_number(element, bytes, little_endian)),
    }
}

// Fixed-size scratch words let the embedding reuse the same conversions
// without sharing a realm's Rc-backed storage with native clients.
impl Value {
    pub(crate) fn from_native_bytes(element: ElementType, bytes: [u8; 8]) -> Self {
        decode_value(element, &bytes, NATIVE_LITTLE_ENDIAN)
    }

    pub(crate) fn to_native_bytes(self, element: ElementType) -> Result<[u8; 8], Error> {
        encode_value(element, self, NATIVE_LITTLE_ENDIAN).map(|(bytes, _)| bytes)
    }
}

/// No VM pointers or views cross the agent boundary. The length is the
/// initialized prefix of the vector, published under the same lock as
/// scalar stores, DataView access and atomic read-modify-write operations.
#[derive(Clone, Debug)]
pub(crate) struct SharedBacking {
    bytes: Arc<Mutex<Vec<u8>>>,
    waiters: Arc<WaitList>,
    maximum: Option<usize>,
}

impl SharedBacking {
    fn lock(&self) -> MutexGuard<'_, Vec<u8>> {
        self.bytes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) mod host;

/// Where the bytes of a buffer are.
#[derive(Debug)]
enum Storage {
    /// Bytes the buffer owns.
    Owned(Vec<u8>),
    Shared(SharedBacking),
    Host(Arc<host::HostBuffer>),
    /// The bytes of a WebAssembly memory, shared with whoever else holds the
    /// memory (its instances, and the host). The buffer is good only for as
    /// long as the memory has not grown since it was made: `generation` is
    /// what the memory said then.
    Memory {
        memory: Memory,
        generation: u64,
        // A fixed shared wrapper keeps the extent it was given. The
        // underlying memory can subsequently grow without detaching it.
        fixed_shared_length: Option<usize>,
    },
}

/// Bytes read out of a [`Storage`].
enum Bytes<'a> {
    Plain(&'a [u8]),
    Memory(crate::wasm_exec::MemoryBytes<'a>),
    Locked(MutexGuard<'a, Vec<u8>>, Range<usize>),
    Host(host::Access<'a>),
}

impl Deref for Bytes<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Plain(bytes) => bytes,
            Bytes::Memory(bytes) => bytes,
            Bytes::Host(bytes) => bytes,
            Bytes::Locked(bytes, range) => &bytes[range.clone()],
        }
    }
}

/// Bytes written into a [`Storage`].
enum BytesMut<'a> {
    Plain(&'a mut [u8]),
    Memory(crate::wasm_exec::MemoryBytesMut<'a>),
    Locked(MutexGuard<'a, Vec<u8>>, Range<usize>),
    Host(host::Access<'a>),
}

impl Deref for BytesMut<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            BytesMut::Plain(bytes) => bytes,
            BytesMut::Memory(bytes) => bytes,
            BytesMut::Host(bytes) => bytes,
            BytesMut::Locked(bytes, range) => &bytes[range.clone()],
        }
    }
}

impl DerefMut for BytesMut<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            BytesMut::Plain(bytes) => bytes,
            BytesMut::Memory(bytes) => bytes,
            BytesMut::Host(bytes) => bytes,
            BytesMut::Locked(bytes, range) => &mut bytes[range.clone()],
        }
    }
}

impl Storage {
    fn len(&self) -> usize {
        match self {
            Storage::Owned(data) => data.len(),
            Storage::Host(data) => data.length(),
            Storage::Shared(data) => data.lock().len(),
            Storage::Memory {
                memory,
                fixed_shared_length,
                ..
            } => fixed_shared_length.unwrap_or_else(|| memory.len()),
        }
    }

    /// The bytes in `range`, if they are all inside the storage and, for a
    /// memory, nothing else is writing it.
    fn get(&self, range: Range<usize>) -> Option<Bytes<'_>> {
        match self {
            Storage::Owned(data) => data.get(range).map(Bytes::Plain),
            Storage::Host(data) => data.access(range, false).map(Bytes::Host),
            Storage::Shared(data) => {
                let bytes = data.lock();
                bytes.get(range.clone())?;
                Some(Bytes::Locked(bytes, range))
            }
            Storage::Memory {
                fixed_shared_length: Some(n),
                ..
            } if range.end > *n => None,
            Storage::Memory { memory, .. } => {
                memory.borrow_bytes()?.narrow(range).map(Bytes::Memory)
            }
        }
    }

    /// Whether the bytes are held under a lock that agents other than this one take.
    fn is_cross_agent(&self) -> bool {
        match self {
            Storage::Shared(_) => true,
            Storage::Memory { memory, .. } => memory.is_shared(),
            Storage::Owned(_) | Storage::Host(_) => false,
        }
    }

    fn get_mut(&mut self, range: Range<usize>) -> Option<BytesMut<'_>> {
        match self {
            Storage::Owned(data) => data.get_mut(range).map(BytesMut::Plain),
            Storage::Host(data) => data.access(range, true).map(BytesMut::Host),
            Storage::Shared(data) => {
                let bytes = data.lock();
                bytes.get(range.clone())?;
                Some(BytesMut::Locked(bytes, range))
            }
            Storage::Memory {
                fixed_shared_length: Some(n),
                ..
            } if range.end > *n => None,
            Storage::Memory { memory, .. } => memory
                .borrow_bytes_mut()?
                .narrow(range)
                .map(BytesMut::Memory),
        }
    }
}

#[derive(Debug)]
struct BufferInner {
    data: Storage,
    max_byte_length: Option<usize>,
    detached: bool,
    /// Whether the buffer was made as the view of a WebAssembly memory. A detached one stays
    /// one: its bytes are gone but a script still cannot transfer it.
    of_memory: bool,
}

/// The last epoch handed out, and the epoch that says "unknown".
static LAST_EPOCH: AtomicU64 = AtomicU64::new(0);
const UNKNOWN_EPOCH: u64 = u64::MAX;

/// The shape of runs of bytes of a buffer: `blocks` runs of `width` bytes, the first at `start`
/// and each `pitch` bytes after the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlockShape {
    pub(crate) start: usize,
    pub(crate) pitch: usize,
    pub(crate) width: usize,
    pub(crate) blocks: usize,
}

impl BlockShape {
    /// The bytes the runs cover if the shape is good for a buffer in its present state, as
    /// [`ArrayBuffer::read_blocks`] says, and `None` if it is not.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    fn extent(self, inner: &BufferInner, limit: usize) -> Option<usize> {
        if !matches!(inner.data, Storage::Owned(_))
            || inner.detached
            || inner.of_memory
            || inner.max_byte_length.is_some()
            || self.width == 0
            || self.width > self.pitch
            || self.blocks == 0
        {
            return None;
        }
        let total = self.blocks.checked_mul(self.width)?;
        let last = (self.blocks - 1)
            .checked_mul(self.pitch)?
            .checked_add(self.start)?;
        (total <= limit && last.checked_add(self.width)? <= inner.data.len()).then_some(total)
    }
}

/// A number no buffer has had and none will have again, so that a buffer's epoch alone says
/// which buffer in which state it is. The counter stops at [`UNKNOWN_EPOCH`] instead of
/// wrapping, and every epoch drawn after that is the unknown one.
fn next_epoch() -> u64 {
    draw_epoch(&LAST_EPOCH)
}

fn draw_epoch(counter: &AtomicU64) -> u64 {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(last.saturating_add(1))
        })
        .map_or(UNKNOWN_EPOCH, |last| last.saturating_add(1))
}

/// The shared state of a buffer and of the views over it. Every borrow first
/// notices a memory that has grown since the buffer was made, which detaches
/// the buffer, as the engine does when it refreshes the `buffer` of a memory.
///
/// The bytes of an owned buffer are a `Vec` inside the `RefCell`, so they change only through
/// [`Self::borrow_mut`] or the refresh in [`Self::borrow`]. Both draw a new `epoch`, which is
/// how a holder of a copy of the bytes can tell, without holding the buffer, that they have not
/// changed since it made the copy. A shared buffer and the bytes of a memory change behind the
/// `RefCell`, and have no epoch.
#[derive(Debug)]
struct SharedBuffer {
    inner: RefCell<BufferInner>,
    epoch: Cell<u64>,
}

impl SharedBuffer {
    fn new(inner: BufferInner) -> Rc<Self> {
        Rc::new(Self {
            inner: RefCell::new(inner),
            epoch: Cell::new(next_epoch()),
        })
    }

    fn borrow(&self) -> Ref<'_, BufferInner> {
        if let Ok(mut inner) = self.inner.try_borrow_mut() {
            let was_detached = inner.detached;
            inner.refresh();
            if inner.detached != was_detached {
                self.epoch.set(next_epoch());
            }
        }
        self.inner.borrow()
    }

    /// Every way to change a buffer's bytes, length or detached state passes here, and a
    /// mutable borrow is taken to be a change whether or not one is made.
    fn borrow_mut(&self) -> RefMut<'_, BufferInner> {
        self.epoch.set(next_epoch());
        let mut inner = self.inner.borrow_mut();
        inner.refresh();
        inner
    }
}

impl BufferInner {
    /// Backing bytes when this is a fixed, attached, non-shared, non-Wasm buffer.
    fn fixed_owned_bytes(&self) -> Option<&[u8]> {
        if self.detached || self.of_memory || self.max_byte_length.is_some() {
            return None;
        }
        match &self.data {
            Storage::Owned(bytes) => Some(bytes),
            Storage::Host(_) | Storage::Shared(_) | Storage::Memory { .. } => None,
        }
    }

    /// Detaches the buffer if it is the fixed view of a memory that has grown.
    /// A resizable view follows the memory instead.
    fn refresh(&mut self) {
        if let Storage::Host(host) = &self.data
            && host.detached()
        {
            self.detached = true;
            self.max_byte_length = self.max_byte_length.map(|_| 0);
        }
        if let Storage::Memory {
            memory, generation, ..
        } = &self.data
            && !memory.is_shared()
            && self.max_byte_length.is_none()
            && memory.generation() != *generation
        {
            self.detached = true;
            self.data = Storage::Owned(Vec::new());
        }
    }

    fn byte_length(&self) -> usize {
        if self.detached { 0 } else { self.data.len() }
    }

    fn is_shared(&self) -> bool {
        matches!(self.data, Storage::Shared(_))
            || matches!(&self.data,Storage::Memory{memory,..} if memory.is_shared())
    }

    // Both growable shared and resizable ordinary buffers support
    // length-tracking views, even though only the latter can shrink.
    fn is_resizable(&self) -> bool {
        self.max_byte_length.is_some()
    }
}

/// A reference-counted ArrayBuffer.
#[derive(Clone, Debug)]
pub struct ArrayBuffer {
    inner: Rc<SharedBuffer>,
}

impl ArrayBuffer {
    /// The byte length of a fixed, attached, non-shared, non-WebAssembly
    /// buffer, or `None` otherwise.
    #[must_use]
    pub(crate) fn fixed_byte_length(&self) -> Option<usize> {
        self.inner.borrow().fixed_owned_bytes().map(<[u8]>::len)
    }

    /// Copies `dest.len()` bytes starting at `offset` from a fixed, attached,
    /// non-shared, non-WebAssembly buffer into `dest`.
    ///
    /// Returns `false` without mutating `dest` if the buffer is detached,
    /// resizable, shared, backed by a WebAssembly memory, or if
    /// `offset..offset + dest.len()` overflows or exceeds the buffer.
    #[must_use]
    pub(crate) fn copy_fixed_into(&self, offset: usize, dest: &mut [u8]) -> bool {
        let inner = self.inner.borrow();
        let Some(bytes) = inner.fixed_owned_bytes() else {
            return false;
        };
        let Some(end) = offset.checked_add(dest.len()) else {
            return false;
        };
        let Some(source) = bytes.get(offset..end) else {
            return false;
        };
        dest.copy_from_slice(source);
        true
    }

    /// Creates a fixed-length, zero-filled ArrayBuffer.
    #[must_use]
    pub fn new(byte_length: usize) -> Self {
        Self {
            inner: SharedBuffer::new(BufferInner {
                data: Storage::Owned(vec![0; byte_length]),
                max_byte_length: None,
                detached: false,
                of_memory: false,
            }),
        }
    }

    /// Creates a resizable ArrayBuffer with the given initial and maximum
    /// byte lengths.
    pub fn new_resizable(byte_length: usize, max_byte_length: usize) -> Result<Self, Error> {
        if byte_length > max_byte_length {
            return Err(RangeError::LengthExceedsMaxByteLength.into());
        }
        Ok(Self {
            inner: SharedBuffer::new(BufferInner {
                data: Storage::Owned(vec![0; byte_length]),
                max_byte_length: Some(max_byte_length),
                detached: false,
                of_memory: false,
            }),
        })
    }

    /// The caller has already reserved the full maximum against the VM
    /// budget. Allocate only the current prefix before publishing the cell.
    pub(crate) fn new_shared(length: usize, max: Option<usize>) -> Option<Self> {
        if max.is_some_and(|limit| length > limit) {
            return None;
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).ok()?;
        bytes.resize(length, 0);
        Some(Self::from_shared(SharedBacking {
            bytes: Arc::new(Mutex::new(bytes)),
            waiters: Arc::default(),
            maximum: max,
        }))
    }

    pub(crate) fn from_shared(backing: SharedBacking) -> Self {
        Self {
            inner: SharedBuffer::new(BufferInner {
                max_byte_length: backing.maximum,
                data: Storage::Shared(backing),
                detached: false,
                of_memory: false,
            }),
        }
    }

    pub(crate) fn shared_backing(&self) -> Option<SharedBacking> {
        match &self.inner.borrow().data {
            Storage::Shared(backing) => Some(backing.clone()),
            _ => None,
        }
    }

    pub(crate) fn is_shared(&self) -> bool {
        self.inner.borrow().is_shared()
    }

    pub(crate) fn grow(&self, length: usize) -> bool {
        let inner = self.inner.borrow();
        if inner.max_byte_length.is_none_or(|max| length > max) {
            return false;
        }
        if let Storage::Memory { memory, .. } = &inner.data {
            let Some(delta) = length.checked_sub(memory.len()) else {
                return false;
            };
            return delta.is_multiple_of(65536) && memory.grow((delta / 65536) as u32).is_some();
        }
        let Storage::Shared(data) = &inner.data else {
            return false;
        };
        let mut data = data.lock();
        let current = data.len();
        if length < current || data.try_reserve_exact(length - current).is_err() {
            return false;
        }
        data.resize(length, 0);
        true
    }

    /// Copy between distinct buffers after species construction. No borrows
    /// survive a call into script.
    pub(crate) fn copy_range_to(&self, start: usize, count: usize, dest: &Self) -> bool {
        if Rc::ptr_eq(&self.inner, &dest.inner) {
            return false;
        }
        let Some(end) = start.checked_add(count) else {
            return false;
        };
        // Concurrent A -> B and B -> A copies must not deadlock. Take
        // bounded snapshots and release the source before locking the
        // target. Shared lengths never decrease.
        if let (Some(src), Some(dst)) = (self.shared_backing(), dest.shared_backing()) {
            if Arc::ptr_eq(&src.bytes, &dst.bytes)
                || end > src.lock().len()
                || count > dst.lock().len()
            {
                return false;
            }
            let mut chunk = [0; 4096];
            for i in (0..count).step_by(chunk.len()) {
                let n = (count - i).min(chunk.len());
                chunk[..n].copy_from_slice(&src.lock()[start + i..start + i + n]);
                dst.lock()[i..i + n].copy_from_slice(&chunk[..n]);
            }
            return true;
        }
        let source = self.inner.borrow();
        let mut target = dest.inner.borrow_mut();
        // Different species results may alias the same WebAssembly
        // memory. Borrow it once and use a checked overlapping copy.
        if let (Storage::Memory { memory: a, .. }, Storage::Memory { memory: b, .. }) =
            (&source.data, &target.data)
            && a.same(b)
        {
            if end > source.byte_length() || count > target.byte_length() {
                return false;
            }
            let Some(mut bytes) = a.borrow_bytes_mut() else {
                return false;
            };
            bytes.copy_within(start..end, 0);
            return true;
        }
        // Never hold two host backing locks across a cross-realm copy, nor the
        // locks of two stores another agent can reach: it may be copying the
        // other way. The source is read out and let go first.
        if (matches!(source.data, Storage::Host(_)) && matches!(target.data, Storage::Host(_)))
            || source.data.is_cross_agent()
            || target.data.is_cross_agent()
        {
            let Some(bytes) = source.data.get(start..end).map(|b| b.to_vec()) else {
                return false;
            };
            let Some(mut to) = target.data.get_mut(0..count) else {
                return false;
            };
            to.copy_from_slice(&bytes);
            return true;
        }
        let (Some(from), Some(mut to)) =
            (source.data.get(start..end), target.data.get_mut(0..count))
        else {
            return false;
        };
        to.copy_from_slice(&from);
        true
    }

    /// A fixed-length buffer over the bytes of a WebAssembly memory. It sees
    /// every write the memory sees and the other way round, and it is
    /// detached on growth for ordinary memory. Shared wrappers stay live.
    #[must_use]
    pub fn from_memory(memory: &Memory) -> Self {
        Self::memory_view(memory, None)
    }

    pub(crate) fn memory_view(memory: &Memory, max_byte_length: Option<usize>) -> Self {
        Self {
            inner: SharedBuffer::new(BufferInner {
                data: Storage::Memory {
                    generation: memory.generation(),
                    fixed_shared_length: (memory.is_shared() && max_byte_length.is_none())
                        .then(|| memory.len()),
                    memory: memory.clone(),
                },
                max_byte_length,
                detached: false,
                of_memory: true,
            }),
        }
    }

    /// A number that names this buffer in its present state: while a buffer reports the same
    /// epoch, its bytes, its length and whether it is detached are as they were. No other buffer
    /// ever reports it, so a copy of the bytes can be kept with the epoch alone, without the
    /// buffer.
    ///
    /// `None` for a buffer whose bytes can change without passing through the engine's borrow
    /// of it (a shared buffer, the bytes of a memory) or that is detached or resizable, and
    /// once the counter that numbers the epochs has run out.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    #[must_use]
    pub(crate) fn mutation_epoch(&self) -> Option<u64> {
        let inner = self.inner.borrow();
        let epoch = self.inner.epoch.get();
        (matches!(inner.data, Storage::Owned(_))
            && !inner.detached
            && !inner.of_memory
            && inner.max_byte_length.is_none()
            && epoch != UNKNOWN_EPOCH)
            .then_some(epoch)
    }

    /// The bytes of the runs of `shape`, one run after another, copied under one borrow.
    ///
    /// `None` unless the buffer is one whose bytes only the engine's borrow of it changes (the
    /// buffers [`Self::mutation_epoch`] names), the shape is one (`0 < width <= pitch`,
    /// `0 < blocks`), no run passes the end of the buffer, and the copy is at most `limit` bytes.
    /// Every sum and product is checked, so a shape that would wrap is no shape.
    #[must_use]
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn read_blocks(&self, shape: BlockShape, limit: usize) -> Option<Vec<u8>> {
        let inner = self.inner.borrow();
        let total = shape.extent(&inner, limit)?;
        let mut out = Vec::with_capacity(total);
        for block in 0..shape.blocks {
            // In range by `extent`: the last run ends inside the buffer.
            let at = shape.start + block * shape.pitch;
            out.extend_from_slice(&inner.data.get(at..at + shape.width)?);
        }
        Some(out)
    }

    /// Whether `shape` is one this buffer would give runs of in its present state, within
    /// `limit` bytes.
    #[must_use]
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn has_blocks(&self, shape: BlockShape, limit: usize) -> bool {
        shape.extent(&self.inner.borrow(), limit).is_some()
    }

    /// Writes `bytes` over the runs of `shape` from run `first` on, one run after another, under
    /// one borrow that is one change to the buffer. Returns whether it did: nothing is written
    /// unless all of it can be, and a `bytes` that is not a whole number of runs, or runs past
    /// the last, is refused.
    #[cfg_attr(not(feature = "baseline-jit"), allow(dead_code))]
    pub(crate) fn write_blocks(
        &self,
        shape: BlockShape,
        first: usize,
        bytes: &[u8],
        limit: usize,
    ) -> bool {
        if shape.width == 0 || !bytes.len().is_multiple_of(shape.width) {
            return false;
        }
        let Some(end) = first.checked_add(bytes.len() / shape.width) else {
            return false;
        };
        if end > shape.blocks {
            return false;
        }
        // The shape is judged before the change is made: a refusal leaves the epoch alone. Nothing
        // runs between the two borrows.
        if shape.extent(&self.inner.borrow(), limit).is_none() {
            return false;
        }
        let mut inner = self.inner.borrow_mut();
        for (block, run) in bytes.chunks_exact(shape.width).enumerate() {
            let at = shape.start + (first + block) * shape.pitch;
            match inner.data.get_mut(at..at + shape.width) {
                Some(mut destination) => destination.copy_from_slice(run),
                None => return false,
            }
        }
        true
    }

    /// Whether `other` is this very buffer, not an equal one.
    #[cfg(feature = "baseline-jit")]
    #[must_use]
    pub(crate) fn is_same_buffer(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }

    /// Whether the buffer is the view of a WebAssembly memory, which the
    /// engine does not let a script resize, transfer or copy by reference.
    #[must_use]
    pub fn is_memory(&self) -> bool {
        self.inner.borrow().of_memory
    }

    /// The current byte length, or zero when detached.
    #[must_use]
    pub fn byte_length(&self) -> usize {
        self.inner.borrow().byte_length()
    }

    /// The internal maximum byte length, or `None` when the buffer is not
    /// resizable.
    ///
    /// A detached resizable buffer keeps `Some(0)` and stays resizable,
    /// mirroring the flag retention in `ArrayBufferContents::detach`.
    #[must_use]
    pub fn max_byte_length(&self) -> Option<usize> {
        self.inner.borrow().max_byte_length
    }

    /// Whether the buffer is resizable, including after detachment.
    #[must_use]
    pub fn is_resizable(&self) -> bool {
        let inner = self.inner.borrow();
        !inner.is_shared() && inner.is_resizable()
    }

    /// Whether the buffer has been detached.
    #[must_use]
    pub fn is_detached(&self) -> bool {
        self.inner.borrow().detached
    }

    /// Resizes the buffer, preserving the prefix and zero-filling growth.
    pub fn resize(&self, new_byte_length: usize) -> Result<(), Error> {
        let mut inner = self.inner.borrow_mut();
        if inner.is_shared() {
            return Err(TypeError::NotResizable.into());
        }
        let Some(max_byte_length) = inner.max_byte_length else {
            return Err(TypeError::NotResizable.into());
        };
        if inner.detached {
            return Err(TypeError::ReceiverDetached.into());
        }
        if new_byte_length > max_byte_length {
            return Err(RangeError::ResizeFailed.into());
        }
        match &mut inner.data {
            Storage::Owned(data) => data.resize(new_byte_length, 0),
            Storage::Host(data) => {
                if !data.resize(new_byte_length) {
                    return Err(TypeError::ReceiverDetached.into());
                }
            }
            // The view of a memory grows it, by whole pages, and never
            // shrinks it. The memory may refuse.
            Storage::Memory { memory, .. } if !memory.is_shared() => {
                let grown = new_byte_length
                    .checked_sub(memory.len())
                    .filter(|delta| delta.is_multiple_of(65536))
                    .and_then(|delta| u32::try_from(delta / 65536).ok())
                    .and_then(|pages| memory.grow(pages));
                if grown.is_none() {
                    return Err(RangeError::ResizeFailed.into());
                }
            }
            Storage::Memory { .. } | Storage::Shared(_) => {
                return Err(TypeError::NotResizable.into());
            }
        }
        Ok(())
    }

    /// Whether the embedder holds its bytes, so that it cannot be detached.
    pub(crate) fn is_pinned(&self) -> bool {
        matches!(&self.inner.borrow().data, Storage::Host(host) if host.pinned())
    }

    /// Detaches the buffer. Every view over it becomes out of bounds.
    pub fn detach(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.is_shared() {
            return;
        }
        if let Storage::Host(host) = &inner.data
            && !host.detach()
        {
            return;
        }
        inner.detached = true;
        // The bytes of a memory stay the memory's; only this view of them goes.
        inner.data = Storage::Owned(Vec::new());
        // ArrayBufferContents::detach keeps the resizable flag but clears the
        // maximum, so maxByteLength reads zero while `resizable` stays true.
        if inner.max_byte_length.is_some() {
            inner.max_byte_length = Some(0);
        }
    }
}

/// A TypedArray view over an ArrayBuffer.
#[derive(Clone, Debug)]
pub struct TypedArray {
    buffer: Rc<SharedBuffer>,
    element: ElementType,
    byte_offset: usize,
    length: Option<usize>,
}

impl TypedArray {
    /// Creates a view, performing the TypedArray constructor checks.
    ///
    /// `length` of `None` selects the auto-length form, which is only kept for
    /// resizable buffers; on a fixed buffer it means "the rest of the buffer"
    /// and is subject to the element-size multiple check.
    pub fn new(
        buffer: &ArrayBuffer,
        element: ElementType,
        byte_offset: usize,
        length: Option<usize>,
    ) -> Result<Self, Error> {
        if !byte_offset.is_multiple_of(element.size()) {
            return Err(RangeError::MisalignedByteOffset.into());
        }

        let inner = buffer.inner.borrow();
        if inner.detached {
            return Err(TypeError::BufferAlreadyDetached.into());
        }
        let buffer_byte_length = inner.data.len();
        let stored_length = match length {
            Some(length) => {
                let byte_length = length
                    .checked_mul(element.size())
                    .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
                if byte_offset > buffer_byte_length
                    || byte_length > buffer_byte_length - byte_offset
                {
                    return Err(RangeError::LengthOutOfRangeOfBuffer.into());
                }
                Some(length)
            }
            None if inner.is_resizable() => {
                if byte_offset > buffer_byte_length {
                    return Err(RangeError::ByteOffsetExceedsBuffer.into());
                }
                None
            }
            None => {
                // Match the size_t subtraction in
                // constructGenericTypedArrayViewWithArrayBuffer: an offset
                // beyond the buffer wraps, so the multiple check can win
                // before the subrange check rejects the view.
                let remaining = buffer_byte_length.wrapping_sub(byte_offset);
                if !remaining.is_multiple_of(element.size()) {
                    return Err(RangeError::LengthNotMultipleOfElementSize.into());
                }
                if byte_offset > buffer_byte_length {
                    return Err(RangeError::LengthOutOfRangeOfBuffer.into());
                }
                Some(remaining / element.size())
            }
        };
        drop(inner);

        Ok(Self {
            buffer: Rc::clone(&buffer.inner),
            element,
            byte_offset,
            length: stored_length,
        })
    }

    /// The element type.
    #[must_use]
    pub const fn element_type(&self) -> ElementType {
        self.element
    }

    /// The backing buffer.
    #[must_use]
    pub fn buffer(&self) -> ArrayBuffer {
        ArrayBuffer {
            inner: Rc::clone(&self.buffer),
        }
    }

    /// Whether this view was created without an explicit length.
    #[must_use]
    pub const fn is_auto_length(&self) -> bool {
        self.length.is_none()
    }

    /// Whether the backing buffer is detached.
    #[must_use]
    pub fn is_detached(&self) -> bool {
        self.buffer.borrow().detached
    }

    /// Whether this view is detached or outside a resizable buffer.
    #[must_use]
    pub fn is_out_of_bounds(&self) -> bool {
        let inner = self.buffer.borrow();
        self.is_out_of_bounds_in(&inner)
    }

    fn is_out_of_bounds_in(&self, inner: &BufferInner) -> bool {
        if inner.detached {
            return true;
        }
        if inner.max_byte_length.is_none() {
            return false;
        }
        let buffer_byte_length = inner.data.len();
        if self.byte_offset > buffer_byte_length {
            return true;
        }
        match self.length {
            None => false,
            Some(length) => length > (buffer_byte_length - self.byte_offset) / self.element.size(),
        }
    }

    fn view_length(&self, inner: &BufferInner) -> usize {
        if self.is_out_of_bounds_in(inner) {
            return 0;
        }
        match self.length {
            Some(length) => length,
            None => inner.data.len().saturating_sub(self.byte_offset) / self.element.size(),
        }
    }

    /// The current element count; zero when detached or out of bounds.
    #[must_use]
    pub fn length(&self) -> usize {
        self.view_length(&self.buffer.borrow())
    }

    /// The raw element count captured at construction; zero for auto-length.
    #[must_use]
    pub const fn length_raw(&self) -> usize {
        match self.length {
            Some(length) => length,
            None => 0,
        }
    }

    /// The current byte offset; zero when detached or out of bounds.
    #[must_use]
    pub fn byte_offset(&self) -> usize {
        let inner = self.buffer.borrow();
        if self.is_out_of_bounds_in(&inner) {
            0
        } else {
            self.byte_offset
        }
    }

    /// The raw byte offset captured at construction.
    #[must_use]
    pub const fn byte_offset_raw(&self) -> usize {
        self.byte_offset
    }

    /// The current byte length; zero when detached or out of bounds.
    #[must_use]
    pub fn byte_length(&self) -> usize {
        self.length() * self.element.size()
    }

    /// The raw byte length captured at construction.
    #[must_use]
    pub const fn byte_length_raw(&self) -> usize {
        self.length_raw() * self.element.size()
    }

    /// Reads an indexed element, or `None` for an invalid index.
    #[must_use]
    pub fn get(&self, index: u64) -> Option<Value> {
        let inner = self.buffer.borrow();
        let length = self.view_length(&inner);
        if index >= length as u64 {
            return None;
        }
        let index = usize::try_from(index).ok()?;
        let start = self
            .byte_offset
            .checked_add(index.checked_mul(self.element.size())?)?;
        let end = start.checked_add(self.element.size())?;
        let bytes = inner.data.get(start..end)?;
        Some(decode_value(self.element, &bytes, NATIVE_LITTLE_ENDIAN))
    }

    /// Reads an indexed Number element keeping the bits of a NaN, as the element
    /// conversions of `set` between typed arrays do. `None` for a BigInt element or
    /// an index beyond the view.
    pub(crate) fn get_number_unpurified(&self, index: u64) -> Option<f64> {
        if self.element.is_bigint() {
            return None;
        }
        let inner = self.buffer.borrow();
        if index >= self.view_length(&inner) as u64 {
            return None;
        }
        let index = usize::try_from(index).ok()?;
        let start = self
            .byte_offset
            .checked_add(index.checked_mul(self.element.size())?)?;
        let bytes = inner
            .data
            .get(start..start.checked_add(self.element.size())?)?;
        Some(decode_number_unpurified(
            self.element,
            &bytes,
            NATIVE_LITTLE_ENDIAN,
        ))
    }

    /// Writes an indexed element.
    ///
    /// The value is converted first, so a type mismatch is reported even when
    /// the view is detached or the index is out of bounds. A write to a
    /// detached or out-of-bounds view is otherwise silently ignored.
    pub fn set(&self, index: u64, value: Value) -> Result<(), Error> {
        let (bytes, size) = encode_value(self.element, value, NATIVE_LITTLE_ENDIAN)?;
        let mut inner = self.buffer.borrow_mut();
        let length = self.view_length(&inner);
        if index >= length as u64 {
            return Ok(());
        }
        let Some(index) = usize::try_from(index).ok() else {
            return Ok(());
        };
        let Some(element_offset) = index.checked_mul(self.element.size()) else {
            return Ok(());
        };
        let Some(start) = self.byte_offset.checked_add(element_offset) else {
            return Ok(());
        };
        let Some(end) = start.checked_add(size) else {
            return Ok(());
        };
        if let Some(mut destination) = inner.data.get_mut(start..end) {
            destination.copy_from_slice(&bytes[..size]);
        }
        Ok(())
    }

    /// Checks that `value` can be converted to this view's element type.
    ///
    /// Bulk `fill` performs this conversion even when the selected range is
    /// empty, so the content-type error wins over the empty range.
    pub(crate) fn validate_value(&self, value: Value) -> Result<(), Error> {
        encode_value(self.element, value, NATIVE_LITTLE_ENDIAN).map(|_| ())
    }

    /// Writes a Number, rejecting BigInt elements.
    pub fn set_number(&self, index: u64, value: f64) -> Result<(), Error> {
        if self.element.is_bigint() {
            return Err(TypeError::NumberToBigInt.into());
        }
        self.set(index, Value::Number(value))
    }

    /// Writes a BigInt, rejecting Number elements.
    pub fn set_bigint64(&self, index: u64, value: i64) -> Result<(), Error> {
        if !self.element.is_bigint() {
            return Err(TypeError::BigIntToNumber.into());
        }
        self.set(index, Value::BigInt64(value))
    }

    /// Writes an unsigned BigInt, rejecting Number elements.
    pub fn set_biguint64(&self, index: u64, value: u64) -> Result<(), Error> {
        if !self.element.is_bigint() {
            return Err(TypeError::BigIntToNumber.into());
        }
        self.set(index, Value::BigUint64(value))
    }

    /// Copies raw view bytes without element conversion.
    ///
    /// `byte_offset` is relative to the view start and `byte_length` must fit
    /// inside the current view. `None` means the range is unavailable because
    /// the view is detached, out of bounds, or the range is invalid. Bulk
    /// methods use this path to preserve NaN payloads, signed zero and every
    /// other bit pattern for same-layout copies.
    #[must_use]
    pub(crate) fn raw_bytes(&self, byte_offset: usize, byte_length: usize) -> Option<Vec<u8>> {
        let inner = self.buffer.borrow();
        let view_bytes = self.view_length(&inner).checked_mul(self.element.size())?;
        let range_end = byte_offset.checked_add(byte_length)?;
        if range_end > view_bytes {
            return None;
        }
        let start = self.byte_offset.checked_add(byte_offset)?;
        let end = start.checked_add(byte_length)?;
        inner.data.get(start..end).map(|bytes| bytes.to_vec())
    }

    /// Writes the decoded `bytes` at `byte_offset` of the current view, in
    /// place, after the same bounds check [`Self::write_raw_bytes`] makes.
    /// Used by the hex decoder, which has already validated the range.
    pub(crate) fn write_view_bytes(&self, byte_offset: usize, bytes: &mut [u8]) -> bool {
        let mut inner = self.buffer.borrow_mut();
        if self.is_out_of_bounds_in(&inner) {
            return false;
        }
        let Some(view_bytes) = self.view_length(&inner).checked_mul(self.element.size()) else {
            return false;
        };
        let (Some(range_end), Some(start)) = (
            byte_offset.checked_add(bytes.len()),
            self.byte_offset.checked_add(byte_offset),
        ) else {
            return false;
        };
        if range_end > view_bytes {
            return false;
        }
        let Some(end) = start.checked_add(bytes.len()) else {
            return false;
        };
        match inner.data.get_mut(start..end) {
            Some(mut destination) => {
                destination.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }

    /// Writes raw view bytes without element conversion.
    ///
    /// `byte_offset` is relative to the view start and the bytes must fit
    /// inside the current view.
    pub(crate) fn write_raw_bytes(&self, byte_offset: usize, bytes: &[u8]) -> Result<(), Error> {
        let mut inner = self.buffer.borrow_mut();
        if self.is_out_of_bounds_in(&inner) {
            return Err(TypeError::Detached.into());
        }
        let view_bytes = self
            .view_length(&inner)
            .checked_mul(self.element.size())
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let range_end = byte_offset
            .checked_add(bytes.len())
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        if range_end > view_bytes {
            return Err(RangeError::LengthOutOfRangeOfBuffer.into());
        }
        let start = self
            .byte_offset
            .checked_add(byte_offset)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let end = start
            .checked_add(bytes.len())
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let mut target = inner
            .data
            .get_mut(start..end)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        target.copy_from_slice(bytes);
        Ok(())
    }
}

mod atomics;
mod waiters;
pub(crate) use atomics::AtomicAction;
pub(crate) use waiters::{Registration, WaitList, WaitSignal, WaitTicket};
mod base64;
mod hex;

pub use base64::{
    Base64DecodeOptions, Base64EncodeOptions, DecodeError, DecodeOutcome, LastChunkHandling,
    decode as base64_decode, decode_into as base64_decode_into, encoded_len as base64_encoded_len,
    from_base64,
};
pub use hex::{HexError, from_hex};

/// A DataView over an ArrayBuffer.
#[derive(Clone, Debug)]
pub struct DataView {
    buffer: Rc<SharedBuffer>,
    byte_offset: usize,
    byte_length: Option<usize>,
}

impl DataView {
    /// Creates a DataView, performing the DataView constructor checks.
    ///
    /// `byte_length` of `None` is auto-length for a resizable buffer and the
    /// rest of the buffer for a fixed one.
    pub fn new(
        buffer: &ArrayBuffer,
        byte_offset: usize,
        byte_length: Option<usize>,
    ) -> Result<Self, Error> {
        let inner = buffer.inner.borrow();
        if inner.detached {
            return Err(TypeError::BufferAlreadyDetached.into());
        }
        let buffer_byte_length = inner.data.len();
        if byte_offset > buffer_byte_length {
            return Err(RangeError::ByteOffsetExceedsBuffer.into());
        }
        let stored_length = match byte_length {
            Some(length) => {
                let end = byte_offset
                    .checked_add(length)
                    .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
                if end > buffer_byte_length {
                    return Err(RangeError::LengthOutOfRangeOfBuffer.into());
                }
                Some(length)
            }
            None if inner.is_resizable() => None,
            None => Some(buffer_byte_length - byte_offset),
        };
        drop(inner);

        Ok(Self {
            buffer: Rc::clone(&buffer.inner),
            byte_offset,
            byte_length: stored_length,
        })
    }

    /// The backing buffer.
    #[must_use]
    pub fn buffer(&self) -> ArrayBuffer {
        ArrayBuffer {
            inner: Rc::clone(&self.buffer),
        }
    }

    /// Whether this view was created without an explicit length on a
    /// resizable buffer.
    #[must_use]
    pub const fn is_auto_length(&self) -> bool {
        self.byte_length.is_none()
    }

    /// Whether the backing buffer is detached.
    #[must_use]
    pub fn is_detached(&self) -> bool {
        self.buffer.borrow().detached
    }

    /// The raw byte offset captured at construction.
    #[must_use]
    pub const fn byte_offset_raw(&self) -> usize {
        self.byte_offset
    }

    /// The raw byte length captured at construction; zero for auto-length.
    #[must_use]
    pub const fn byte_length_raw(&self) -> usize {
        match self.byte_length {
            Some(length) => length,
            None => 0,
        }
    }

    fn is_out_of_bounds_in(&self, inner: &BufferInner) -> bool {
        if inner.detached {
            return true;
        }
        if !inner.is_resizable() {
            return false;
        }
        let buffer_byte_length = inner.data.len();
        match self.byte_length {
            None => self.byte_offset > buffer_byte_length,
            Some(length) => {
                self.byte_offset > buffer_byte_length
                    || length > buffer_byte_length - self.byte_offset
            }
        }
    }

    fn view_byte_length(&self, inner: &BufferInner) -> Result<usize, Error> {
        if self.is_out_of_bounds_in(inner) {
            return Err(TypeError::Detached.into());
        }
        Ok(match self.byte_length {
            Some(length) => length,
            None => inner.data.len().saturating_sub(self.byte_offset),
        })
    }

    /// The current byte length, or a TypeError when detached or out of bounds.
    pub fn byte_length(&self) -> Result<usize, Error> {
        self.view_byte_length(&self.buffer.borrow())
    }

    /// The current byte offset, or a TypeError when detached or out of bounds.
    pub fn byte_offset(&self) -> Result<usize, Error> {
        let inner = self.buffer.borrow();
        self.view_byte_length(&inner)?;
        Ok(self.byte_offset)
    }

    /// Reads an element at `offset` in the selected byte order.
    pub fn get(
        &self,
        element: ElementType,
        offset: u64,
        little_endian: bool,
    ) -> Result<Value, Error> {
        let inner = self.buffer.borrow();
        let view_byte_length = self.view_byte_length(&inner)?;
        let size = element.size();
        let offset = usize::try_from(offset).map_err(|_| RangeError::OutOfBoundsAccess)?;
        if size > view_byte_length || offset > view_byte_length - size {
            return Err(RangeError::OutOfBoundsAccess.into());
        }
        let start = self
            .byte_offset
            .checked_add(offset)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        let end = start
            .checked_add(size)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        let bytes = inner
            .data
            .get(start..end)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        Ok(decode_value(element, &bytes, little_endian))
    }

    /// Writes an element at `offset` in the selected byte order.
    ///
    /// The value is converted before the view and range checks, matching
    /// `setData` in `JSDataViewPrototype.cpp`.
    pub fn set(
        &self,
        element: ElementType,
        offset: u64,
        value: Value,
        little_endian: bool,
    ) -> Result<(), Error> {
        let (bytes, size) = encode_value(element, value, little_endian)?;
        let mut inner = self.buffer.borrow_mut();
        let view_byte_length = self.view_byte_length(&inner)?;
        let offset = usize::try_from(offset).map_err(|_| RangeError::OutOfBoundsAccess)?;
        if size > view_byte_length || offset > view_byte_length - size {
            return Err(RangeError::OutOfBoundsAccess.into());
        }
        let start = self
            .byte_offset
            .checked_add(offset)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        let end = start
            .checked_add(size)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        let mut destination = inner
            .data
            .get_mut(start..end)
            .ok_or(RangeError::OutOfBoundsAccess)?;
        destination.copy_from_slice(&bytes[..size]);
        Ok(())
    }

    /// Writes a Number, rejecting BigInt elements.
    pub fn set_number(
        &self,
        element: ElementType,
        offset: u64,
        value: f64,
        little_endian: bool,
    ) -> Result<(), Error> {
        if element.is_bigint() {
            return Err(TypeError::NumberToBigInt.into());
        }
        self.set(element, offset, Value::Number(value), little_endian)
    }

    /// Writes a signed BigInt, rejecting Number elements.
    pub fn set_bigint64(
        &self,
        element: ElementType,
        offset: u64,
        value: i64,
        little_endian: bool,
    ) -> Result<(), Error> {
        if !element.is_bigint() {
            return Err(TypeError::BigIntToNumber.into());
        }
        self.set(element, offset, Value::BigInt64(value), little_endian)
    }

    /// Writes an unsigned BigInt, rejecting Number elements.
    pub fn set_biguint64(
        &self,
        element: ElementType,
        offset: u64,
        value: u64,
        little_endian: bool,
    ) -> Result<(), Error> {
        if !element.is_bigint() {
            return Err(TypeError::BigIntToNumber.into());
        }
        self.set(element, offset, Value::BigUint64(value), little_endian)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(start: usize, pitch: usize, width: usize, blocks: usize) -> BlockShape {
        BlockShape {
            start,
            pitch,
            width,
            blocks,
        }
    }

    fn number_view(element: ElementType, length: usize) -> (ArrayBuffer, TypedArray) {
        let buffer = ArrayBuffer::new(length * element.size());
        let view = TypedArray::new(&buffer, element, 0, None).expect("view");
        (buffer, view)
    }

    fn get_number(view: &TypedArray, index: u64) -> f64 {
        view.get(index).and_then(Value::as_number).expect("number")
    }

    fn bytes(view: &DataView, start: usize, end: usize) -> Vec<u8> {
        (start..end)
            .map(|offset| {
                let value = view
                    .get(ElementType::Uint8, offset as u64, true)
                    .expect("byte");
                value.as_number().expect("byte") as u8
            })
            .collect()
    }

    #[test]
    fn blocks_are_gathered_and_scattered_under_one_borrow_and_one_change() {
        let buffer = ArrayBuffer::new(64);
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, None).unwrap();
        for at in 0..64u32 {
            bytes.set_number(u64::from(at), f64::from(at)).unwrap();
        }
        // Three runs of 4 bytes, 16 apart, from byte 2.
        let got = buffer.read_blocks(shape(2, 16, 4, 3), 64).unwrap();
        assert_eq!(got, vec![2, 3, 4, 5, 18, 19, 20, 21, 34, 35, 36, 37]);
        // Reading changes nothing.
        let before = buffer.mutation_epoch();
        let _ = buffer.read_blocks(shape(2, 16, 4, 3), 64).unwrap();
        assert_eq!(buffer.mutation_epoch(), before);
        // Writing runs 1 and 2 only, in one change; the bytes between and before stay.
        assert!(buffer.write_blocks(shape(2, 16, 4, 3), 1, &[90, 91, 92, 93, 94, 95, 96, 97], 64));
        assert_ne!(buffer.mutation_epoch(), before);
        let all = bytes.raw_bytes(0, 64).unwrap();
        assert_eq!(&all[18..22], &[90, 91, 92, 93]);
        assert_eq!(&all[34..38], &[94, 95, 96, 97]);
        assert_eq!(&all[2..6], &[2, 3, 4, 5]);
        assert_eq!(&all[22..34], &(22..34).collect::<Vec<u8>>()[..]);
        assert_eq!(&all[38..], &(38..64).collect::<Vec<u8>>()[..]);
        // One change, however many runs: a refused write is none.
        let now = buffer.mutation_epoch();
        assert!(!buffer.write_blocks(shape(2, 16, 4, 3), 2, &[0; 8], 64));
        assert!(!buffer.write_blocks(shape(2, 16, 4, 3), 0, &[0; 3], 64));
        assert_eq!(buffer.mutation_epoch(), now);
    }

    #[test]
    fn a_shape_that_wraps_passes_the_end_or_is_not_one_has_no_blocks() {
        let buffer = ArrayBuffer::new(64);
        assert!(buffer.read_blocks(shape(0, 16, 4, 4), 64).is_some());
        assert!(buffer.read_blocks(shape(0, 16, 4, 5), 64).is_none());
        assert!(buffer.read_blocks(shape(61, 16, 4, 1), 64).is_none());
        assert!(buffer.read_blocks(shape(60, 16, 4, 1), 64).is_some());
        assert!(buffer.read_blocks(shape(0, 3, 4, 2), 64).is_none());
        assert!(buffer.read_blocks(shape(0, 4, 0, 2), 64).is_none());
        assert!(buffer.read_blocks(shape(0, 4, 4, 0), 64).is_none());
        assert!(buffer.read_blocks(shape(0, usize::MAX, 4, 3), 64).is_none());
        assert!(buffer.read_blocks(shape(usize::MAX, 4, 4, 1), 64).is_none());
        let wide = shape(0, 4, usize::MAX, 2);
        assert!(buffer.read_blocks(wide, usize::MAX).is_none());
        let many = shape(0, 16, 4, usize::MAX);
        assert!(buffer.read_blocks(many, usize::MAX).is_none());
        // The limit is on the bytes copied, not on the extent.
        assert!(buffer.read_blocks(shape(0, 16, 4, 4), 15).is_none());
        assert!(buffer.read_blocks(shape(0, 16, 4, 4), 16).is_some());
        assert!(!buffer.write_blocks(shape(0, 16, 4, usize::MAX), 0, &[0; 4], 64));
        assert!(!buffer.write_blocks(shape(0, 16, 4, 4), usize::MAX, &[0; 4], 64));
    }

    #[test]
    fn blocks_are_refused_for_a_buffer_that_has_no_epoch() {
        let buffer = ArrayBuffer::new(64);
        let moved = buffer.clone();
        assert!(buffer.read_blocks(shape(0, 8, 4, 2), 64).is_some());
        buffer.detach();
        assert!(moved.read_blocks(shape(0, 8, 4, 2), 64).is_none());
        assert!(!moved.write_blocks(shape(0, 8, 4, 2), 0, &[0; 4], 64));
        let growable = ArrayBuffer::new_resizable(64, 128).unwrap();
        assert!(growable.read_blocks(shape(0, 8, 4, 2), 64).is_none());
        assert!(!growable.write_blocks(shape(0, 8, 4, 2), 0, &[0; 4], 64));
    }

    #[test]
    fn a_buffers_epoch_names_its_bytes_and_changes_on_every_way_they_can_change() {
        let buffer = ArrayBuffer::new(32);
        let other = ArrayBuffer::new(32);
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, None).unwrap();
        let wide = TypedArray::new(&buffer, ElementType::Float64, 8, Some(2)).unwrap();
        let data = DataView::new(&buffer, 3, Some(8)).unwrap();
        let epoch = |buffer: &ArrayBuffer| buffer.mutation_epoch().expect("an epoch");
        // No two buffers share one.
        assert_ne!(epoch(&buffer), epoch(&other));
        assert_ne!(epoch(&buffer), epoch(&ArrayBuffer::new(32)));
        // Reads of every kind leave it alone.
        let first = epoch(&buffer);
        assert!(bytes.get(3).is_some() && wide.get(1).is_some());
        assert!(data.get(ElementType::Uint8, 2, true).is_ok());
        assert!(bytes.raw_bytes(0, 32).is_some());
        assert_eq!(buffer.byte_length(), 32);
        assert!(!buffer.is_detached());
        assert_eq!(epoch(&buffer), first);
        // Each way to write moves it, through whichever view is used, and moves it for the
        // views that did not write.
        let mut last = first;
        let mut changed = |what: &str| {
            let now = epoch(&buffer);
            assert_ne!(now, last, "{what}");
            last = now;
        };
        bytes.set_number(0, 1.0).unwrap();
        changed("a typed array element");
        wide.set_number(1, 2.5).unwrap();
        changed("a wider typed array element");
        data.set_number(ElementType::Int16, 1, 7.0, false).unwrap();
        changed("a DataView member");
        bytes.write_raw_bytes(4, &[9, 9]).unwrap();
        changed("raw bytes");
        assert!(bytes.write_view_bytes(0, &mut [5, 6, 7]));
        changed("view bytes");
        assert!(other.copy_range_to(0, 4, &buffer));
        changed("a copy into it");
        // A copy out of it, which only reads it, leaves it as it is, and moves the target.
        let before_copy = epoch(&other);
        assert!(buffer.copy_range_to(0, 4, &other));
        assert_eq!(epoch(&buffer), last);
        assert_ne!(epoch(&other), before_copy);
        buffer.detach();
        assert_eq!(buffer.mutation_epoch(), None);
        assert_ne!(other.mutation_epoch(), None);
    }

    #[test]
    fn a_buffer_whose_bytes_can_change_unseen_or_whose_length_can_change_has_no_epoch() {
        let shared = ArrayBuffer::new_shared(8, Some(16)).unwrap();
        assert_eq!(shared.mutation_epoch(), None);
        assert_eq!(
            ArrayBuffer::from_memory(&Memory::new(1, Some(2)).unwrap()).mutation_epoch(),
            None
        );
        assert_eq!(
            ArrayBuffer::from_memory(&Memory::new_shared(1, 2).unwrap()).mutation_epoch(),
            None
        );
        let growable = ArrayBuffer::new_resizable(8, 16).unwrap();
        assert_eq!(growable.mutation_epoch(), None);
        growable.resize(12).unwrap();
        assert_eq!(growable.mutation_epoch(), None);
    }

    #[test]
    fn an_epoch_moves_when_a_memory_growth_detaches_the_buffer_over_it() {
        let memory = Memory::new(1, Some(3)).expect("memory");
        let buffer = ArrayBuffer::from_memory(&memory);
        assert_eq!(buffer.mutation_epoch(), None);
        memory.grow(1).expect("grows");
        assert!(buffer.is_detached());
        assert_eq!(buffer.mutation_epoch(), None);
    }

    #[test]
    fn the_epoch_counter_stops_at_unknown_instead_of_wrapping() {
        let counter = AtomicU64::new(0);
        assert_eq!(draw_epoch(&counter), 1);
        assert_eq!(draw_epoch(&counter), 2);
        counter.store(u64::MAX - 2, Ordering::Relaxed);
        assert_eq!(draw_epoch(&counter), u64::MAX - 1);
        assert_eq!(draw_epoch(&counter), UNKNOWN_EPOCH);
        for _ in 0..4 {
            assert_eq!(draw_epoch(&counter), UNKNOWN_EPOCH);
        }
        assert_eq!(counter.load(Ordering::Relaxed), UNKNOWN_EPOCH);
    }

    #[test]
    fn a_buffer_given_the_unknown_epoch_reports_none() {
        let buffer = ArrayBuffer::new(4);
        buffer.inner.epoch.set(UNKNOWN_EPOCH);
        assert_eq!(buffer.mutation_epoch(), None);
    }

    #[test]
    fn element_type_layout_matches_typed_array_type() {
        assert_eq!(ElementType::ALL.len(), 12);
        let expected = [
            ("Int8", 1),
            ("Uint8", 1),
            ("Uint8Clamped", 1),
            ("Int16", 2),
            ("Uint16", 2),
            ("Int32", 4),
            ("Uint32", 4),
            ("Float16", 2),
            ("Float32", 4),
            ("Float64", 8),
            ("BigInt64", 8),
            ("BigUint64", 8),
        ];
        for (element, (name, size)) in ElementType::ALL.into_iter().zip(expected) {
            assert_eq!(element.name(), name);
            assert_eq!(element.size(), size);
            assert_eq!(element.is_bigint(), name.starts_with("Big"));
        }
    }

    #[test]
    fn to_int32_matches_ecmascript() {
        let cases = [
            (0.0, 0),
            (-0.0, 0),
            (1.0, 1),
            (-1.0, -1),
            (1.9, 1),
            (-1.9, -1),
            (2_147_483_647.0, 2_147_483_647),
            (2_147_483_648.0, -2_147_483_648),
            (4_294_967_295.0, -1),
            (4_294_967_296.0, 0),
            (4_294_967_297.0, 1),
            (-2_147_483_648.0, -2_147_483_648),
            (-2_147_483_649.0, 2_147_483_647),
            (-4_294_967_296.0, 0),
            (-4_294_967_297.0, -1),
            (9_007_199_254_740_992.0, 0),
            (1e300, 0),
            (-1e300, 0),
            (f64::NAN, 0),
            (f64::INFINITY, 0),
            (f64::NEG_INFINITY, 0),
        ];
        for (input, expected) in cases {
            assert_eq!(to_int32(input), expected, "input {input}");
        }
        assert_eq!(to_uint32(-1.0), u32::MAX);
        assert_eq!(to_uint32(4_294_967_297.0), 1);
    }

    #[test]
    fn integral_typed_arrays_wrap() {
        // Each row is a Number and its resulting Int8, Uint8, Int16, Uint16,
        // Int32 and Uint32 element, produced by the native JSC shell.
        let cases: &[(f64, [i64; 6])] = &[
            (1.5, [1, 1, 1, 1, 1, 1]),
            (-1.5, [-1, 255, -1, 65535, -1, 4_294_967_295]),
            (128.0, [-128, 128, 128, 128, 128, 128]),
            (255.0, [-1, 255, 255, 255, 255, 255]),
            (256.0, [0, 0, 256, 256, 256, 256]),
            (-128.0, [-128, 128, -128, 65_408, -128, 4_294_967_168]),
            (-129.0, [127, 127, -129, 65_407, -129, 4_294_967_167]),
            (32_767.0, [-1, 255, 32_767, 32_767, 32_767, 32_767]),
            (32_768.0, [0, 0, -32_768, 32_768, 32_768, 32_768]),
            (65_535.0, [-1, 255, -1, 65_535, 65_535, 65_535]),
            (65_536.0, [0, 0, 0, 0, 65_536, 65_536]),
            (
                2_147_483_647.0,
                [-1, 255, -1, 65_535, 2_147_483_647, 2_147_483_647],
            ),
            (2_147_483_648.0, [0, 0, 0, 0, -2_147_483_648, 2_147_483_648]),
            (4_294_967_295.0, [-1, 255, -1, 65_535, -1, 4_294_967_295]),
            (4_294_967_296.0, [0, 0, 0, 0, 0, 0]),
            (4_294_967_297.5, [1, 1, 1, 1, 1, 1]),
            (
                -2_147_483_648.0,
                [0, 0, 0, 0, -2_147_483_648, 2_147_483_648],
            ),
            (
                -2_147_483_649.0,
                [-1, 255, -1, 65_535, 2_147_483_647, 2_147_483_647],
            ),
            (-4_294_967_296.0, [0, 0, 0, 0, 0, 0]),
            (-4_294_967_297.0, [-1, 255, -1, 65_535, -1, 4_294_967_295]),
            (9_007_199_254_740_992.0, [0, 0, 0, 0, 0, 0]),
            (1e300, [0, 0, 0, 0, 0, 0]),
            (-1e300, [0, 0, 0, 0, 0, 0]),
            (f64::NAN, [0, 0, 0, 0, 0, 0]),
            (f64::INFINITY, [0, 0, 0, 0, 0, 0]),
            (f64::NEG_INFINITY, [0, 0, 0, 0, 0, 0]),
        ];
        let elements = [
            ElementType::Int8,
            ElementType::Uint8,
            ElementType::Int16,
            ElementType::Uint16,
            ElementType::Int32,
            ElementType::Uint32,
        ];
        for (input, expected) in cases {
            for (element, expected) in elements.into_iter().zip(*expected) {
                let (_buffer, view) = number_view(element, 1);
                view.set_number(0, *input).expect("set");
                assert_eq!(
                    get_number(&view, 0),
                    expected as f64,
                    "{element:?} from {input}"
                );
            }
        }
    }

    #[test]
    fn uint8_clamped_rounds_ties_to_even() {
        // Vector from the native JSC shell.
        let cases = [
            (-1.0, 0),
            (0.4, 0),
            (0.5, 0),
            (1.5, 2),
            (2.5, 2),
            (254.5, 254),
            (255.5, 255),
            (300.0, 255),
            (f64::NAN, 0),
            (-0.5, 0),
            (-0.0, 0),
            (2_147_483_647.5, 255),
            (4_294_967_296.5, 255),
            (f64::INFINITY, 255),
            (f64::NEG_INFINITY, 0),
        ];
        let (_buffer, view) = number_view(ElementType::Uint8Clamped, 1);
        for (input, expected) in cases {
            view.set_number(0, input).expect("set");
            assert_eq!(get_number(&view, 0), f64::from(expected), "input {input}");
        }
    }

    #[test]
    fn float32_and_float64_store_and_purify_nan() {
        let (_buffer32, view32) = number_view(ElementType::Float32, 1);
        view32.set_number(0, 1.1).expect("set");
        assert_eq!(
            get_number(&view32, 0).to_bits(),
            (1.1f64 as f32 as f64).to_bits()
        );

        view32
            .set_number(0, f64::from_bits(0x7ff8_0000_0000_0001))
            .expect("set");
        assert_eq!(get_number(&view32, 0).to_bits(), PURE_NAN_BITS);
        view32.set_number(0, -0.0).expect("set");
        assert_eq!(get_number(&view32, 0).to_bits(), (-0.0f64).to_bits());

        let (_buffer64, view64) = number_view(ElementType::Float64, 1);
        view64
            .set_number(0, f64::from_bits(0xfff8_0000_0000_0001))
            .expect("set");
        assert_eq!(get_number(&view64, 0).to_bits(), PURE_NAN_BITS);
        view64.set_number(0, f64::INFINITY).expect("set");
        assert_eq!(get_number(&view64, 0), f64::INFINITY);
        view64.set_number(0, -0.0).expect("set");
        assert_eq!(get_number(&view64, 0).to_bits(), (-0.0f64).to_bits());
    }

    #[test]
    fn float16_encoding_matches_jsc() {
        // Inputs and bit patterns from the native JSC shell.
        let cases: &[(f64, u16)] = &[
            (0.0, 0x0000),
            (-0.0, 0x8000),
            (1.0, 0x3c00),
            (-1.0, 0xbc00),
            (1.000_976_562_5, 0x3c01),
            (65_504.0, 0x7bff),
            (65_519.0, 0x7bff),
            (65_519.996, 0x7bff),
            (65_520.0, 0x7c00),
            (65_536.0, 0x7c00),
            (2f64.powi(-24), 0x0001),
            (2f64.powi(-25), 0x0000),
            (2f64.powi(-26), 0x0000),
            (3.0 * 2f64.powi(-26), 0x0001),
            (5.0 * 2f64.powi(-26), 0x0001),
            (7.0 * 2f64.powi(-26), 0x0002),
            (1e-8, 0x0000),
            (1e9, 0x7c00),
            (-1e9, 0xfc00),
            (0.1, 0x2e66),
            (1.0 / 3.0, 0x3555),
            (2f64.powi(-15), 0x0200),
            (2f64.powi(-14), 0x0400),
            (1.999_023_437_5 * 2f64.powi(-14), 0x07ff),
            (1023.0 * 2f64.powi(-24), 0x03ff),
            (1024.0 * 2f64.powi(-24), 0x0400),
            (f64::NAN, 0x7e00),
            (-f64::NAN, 0xfe00),
            (f64::INFINITY, 0x7c00),
            (f64::NEG_INFINITY, 0xfc00),
            (1.5, 0x3e00),
            (1.499_023_437_5, 0x3dff),
            (1.499_023_437_4, 0x3dff),
        ];
        for (input, expected) in cases {
            assert_eq!(f64_to_f16_bits(*input), *expected, "input {input}");
        }
    }

    #[test]
    fn float16_decoding_matches_jsc() {
        // Bit patterns and the resulting Number bits from the native JSC shell.
        let cases: &[(u16, u64)] = &[
            (0x0000, 0x0000_0000_0000_0000),
            (0x0001, 0x3e70_0000_0000_0000),
            (0x0002, 0x3e80_0000_0000_0000),
            (0x0003, 0x3e88_0000_0000_0000),
            (0x03ff, 0x3f0f_f800_0000_0000),
            (0x0400, 0x3f10_0000_0000_0000),
            (0x0401, 0x3f10_0400_0000_0000),
            (0x3800, 0x3fe0_0000_0000_0000),
            (0x3555, 0x3fd5_5400_0000_0000),
            (0x2e66, 0x3fb9_9800_0000_0000),
            (0x3c00, 0x3ff0_0000_0000_0000),
            (0x3c01, 0x3ff0_0400_0000_0000),
            (0x7bff, 0x40ef_fc00_0000_0000),
            (0xfbff, 0xc0ef_fc00_0000_0000),
            (0x7c00, 0x7ff0_0000_0000_0000),
            (0xfc00, 0xfff0_0000_0000_0000),
            (0x8000, 0x8000_0000_0000_0000),
            (0x8001, 0xbe70_0000_0000_0000),
            (0x7e00, PURE_NAN_BITS),
            (0x7e01, PURE_NAN_BITS),
            (0xfc01, PURE_NAN_BITS),
            (0x7c01, PURE_NAN_BITS),
        ];
        for (bits, expected) in cases {
            assert_eq!(
                purify_nan(f16_to_f64(*bits)).to_bits(),
                *expected,
                "bits {bits:04x}"
            );
        }
    }

    #[test]
    fn float16_round_trips_every_non_nan_pattern() {
        for bits in 0..=u16::MAX {
            let value = f16_to_f64(bits);
            if value.is_nan() {
                continue;
            }
            assert_eq!(f64_to_f16_bits(value), bits, "bits {bits:04x}");
        }
        for bits in [0x7e00u16, 0x7e01, 0xfc01, 0x7fff] {
            let value = f16_to_f64(bits);
            assert!(value.is_nan());
            assert_eq!(f64_to_f16_bits(value), bits & 0x8000 | 0x7e00);
        }
    }

    #[test]
    fn bigint_arrays_wrap_and_reject_numbers() {
        let (_buffer, signed) = number_view(ElementType::BigInt64, 1);
        signed
            .set(0, Value::BigUint64(u64::MAX))
            .expect("set unsigned");
        assert_eq!(signed.get(0), Some(Value::BigInt64(-1)));
        signed.set_bigint64(0, i64::MIN).expect("set signed");
        assert_eq!(signed.get(0), Some(Value::BigInt64(i64::MIN)));
        assert_eq!(
            signed.set_number(0, 1.0),
            Err(TypeError::NumberToBigInt.into())
        );

        let (_buffer, unsigned) = number_view(ElementType::BigUint64, 1);
        unsigned.set(0, Value::BigInt64(-1)).expect("set signed");
        assert_eq!(unsigned.get(0), Some(Value::BigUint64(u64::MAX)));
        unsigned.set_biguint64(0, u64::MAX).expect("set unsigned");
        assert_eq!(unsigned.get(0), Some(Value::BigUint64(u64::MAX)));
        assert_eq!(
            unsigned.set_number(0, 1.0),
            Err(TypeError::NumberToBigInt.into())
        );

        let (_buffer, int8) = number_view(ElementType::Int8, 1);
        assert_eq!(
            int8.set(0, Value::BigInt64(1)),
            Err(TypeError::BigIntToNumber.into())
        );
    }

    #[test]
    fn typed_array_constructor_range_checks() {
        let buffer = ArrayBuffer::new(8);
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint16, 1, Some(2)).unwrap_err(),
            RangeError::MisalignedByteOffset.into()
        );
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint16, 0, Some(5)).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint32, 12, None).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint8, 9, None).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );

        let buffer = ArrayBuffer::new(5);
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint32, 0, None).unwrap_err(),
            RangeError::LengthNotMultipleOfElementSize.into()
        );
        let buffer = ArrayBuffer::new(6);
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint32, 12, None).unwrap_err(),
            RangeError::LengthNotMultipleOfElementSize.into()
        );
        let buffer = ArrayBuffer::new(8);
        let view = TypedArray::new(&buffer, ElementType::Uint32, 0, None).expect("view");
        assert_eq!(view.length(), 2);
        let empty = TypedArray::new(&buffer, ElementType::Uint32, 8, None).expect("view");
        assert_eq!(empty.length(), 0);
        assert_eq!(
            TypedArray::new(&buffer, ElementType::Uint32, 12, None).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );

        let resizable = ArrayBuffer::new_resizable(8, 16).expect("buffer");
        assert_eq!(
            TypedArray::new(&resizable, ElementType::Uint8, 9, None).unwrap_err(),
            RangeError::ByteOffsetExceedsBuffer.into()
        );
        assert_eq!(
            TypedArray::new(&resizable, ElementType::Uint8, 4, Some(8)).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
        let auto = TypedArray::new(&resizable, ElementType::Uint8, 8, None).expect("view");
        assert_eq!(auto.length(), 0);
        assert!(auto.is_auto_length());

        let detached = ArrayBuffer::new(8);
        detached.detach();
        assert_eq!(
            TypedArray::new(&detached, ElementType::Uint16, 0, None).unwrap_err(),
            TypeError::BufferAlreadyDetached.into()
        );
    }

    #[test]
    fn typed_array_tracks_detach_and_resize() {
        let buffer = ArrayBuffer::new(8);
        let view = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(4)).expect("view");
        view.set_number(0, 7.0).expect("set");
        buffer.detach();
        assert!(view.is_detached());
        assert!(view.is_out_of_bounds());
        assert_eq!(view.length(), 0);
        assert_eq!(view.byte_length(), 0);
        assert_eq!(view.byte_offset(), 0);
        assert_eq!(view.length_raw(), 4);
        assert_eq!(view.byte_length_raw(), 4);
        assert_eq!(view.byte_offset_raw(), 0);
        assert_eq!(view.get(0), None);
        assert_eq!(view.set_number(0, 9.0), Ok(()));
        assert_eq!(view.get(0), None);

        let (_buffer, signed) = number_view(ElementType::BigInt64, 1);
        let buffer = signed.buffer();
        buffer.detach();
        assert_eq!(
            signed.set_number(0, 1.0),
            Err(TypeError::NumberToBigInt.into())
        );

        let buffer = ArrayBuffer::new_resizable(8, 16).expect("buffer");
        let fixed = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(4)).expect("view");
        let auto = TypedArray::new(&buffer, ElementType::Uint8, 2, None).expect("view");
        fixed.set_number(0, 1.0).expect("set");
        fixed.set_number(1, 2.0).expect("set");
        assert_eq!(auto.length(), 6);
        buffer.resize(2).expect("shrink");
        assert!(fixed.is_out_of_bounds());
        assert_eq!(fixed.length(), 0);
        assert_eq!(fixed.byte_offset(), 0);
        assert_eq!(auto.length(), 0);
        assert_eq!(auto.byte_offset(), 2);
        assert_eq!(fixed.get(0), None);
        fixed.set_number(0, 9.0).expect("ignored");
        buffer.resize(8).expect("grow");
        assert!(!fixed.is_out_of_bounds());
        assert_eq!(fixed.length(), 4);
        assert_eq!(fixed.byte_offset(), 0);
        assert_eq!(auto.length(), 6);
        assert_eq!(fixed.get(0), Some(Value::Number(1.0)));
        assert_eq!(fixed.get(1), Some(Value::Number(2.0)));
        assert_eq!(fixed.get(2), Some(Value::Number(0.0)));
        assert_eq!(auto.get(0), Some(Value::Number(0.0)));
    }

    #[test]
    fn typed_array_index_access_is_bounded() {
        let buffer = ArrayBuffer::new(4);
        let view = TypedArray::new(&buffer, ElementType::Int16, 0, None).expect("view");
        assert_eq!(view.length(), 2);
        view.set_number(0, -1.0).expect("set");
        view.set_number(1, 32768.0).expect("set");
        assert_eq!(view.get(0), Some(Value::Number(-1.0)));
        assert_eq!(view.get(1), Some(Value::Number(-32768.0)));
        assert_eq!(view.get(2), None);
        assert_eq!(view.get(u64::MAX), None);
        assert_eq!(view.set_number(2, 5.0), Ok(()));
        assert_eq!(view.get(2), None);
    }

    #[test]
    fn dataview_endianness_and_bytes() {
        let buffer = ArrayBuffer::new(8);
        let view = DataView::new(&buffer, 0, None).expect("view");
        assert_eq!(view.byte_length(), Ok(8));

        view.set_number(ElementType::Int16, 0, 0x1234 as f64, false)
            .expect("set");
        assert_eq!(bytes(&view, 0, 2), [0x12, 0x34]);
        view.set_number(ElementType::Int16, 0, 0x1234 as f64, true)
            .expect("set");
        assert_eq!(bytes(&view, 0, 2), [0x34, 0x12]);
        assert_eq!(
            view.get(ElementType::Int16, 0, false),
            Ok(Value::Number(0x3412 as f64))
        );

        view.set_number(ElementType::Uint32, 2, 0x89ab_cdefu32 as f64, false)
            .expect("set");
        assert_eq!(bytes(&view, 2, 6), [0x89, 0xab, 0xcd, 0xef]);
        view.set_number(ElementType::Uint32, 2, 0x89ab_cdefu32 as f64, true)
            .expect("set");
        assert_eq!(bytes(&view, 2, 6), [0xef, 0xcd, 0xab, 0x89]);

        view.set_number(ElementType::Float32, 0, 1.5, true)
            .expect("set");
        assert_eq!(bytes(&view, 0, 4), [0x00, 0x00, 0xc0, 0x3f]);
        view.set_number(ElementType::Float32, 0, 1.5, false)
            .expect("set");
        assert_eq!(bytes(&view, 0, 4), [0x3f, 0xc0, 0x00, 0x00]);

        view.set_number(ElementType::Float16, 4, -2.5, true)
            .expect("set");
        assert_eq!(bytes(&view, 4, 6), [0x00, 0xc1]);
        view.set_number(ElementType::Float16, 4, -2.5, false)
            .expect("set");
        assert_eq!(bytes(&view, 4, 6), [0xc1, 0x00]);

        view.set_number(ElementType::Float64, 0, core::f64::consts::PI, true)
            .expect("set");
        assert_eq!(
            bytes(&view, 0, 8),
            [0x18, 0x2d, 0x44, 0x54, 0xfb, 0x21, 0x09, 0x40]
        );

        view.set_bigint64(ElementType::BigInt64, 0, -2, true)
            .expect("set");
        assert_eq!(
            bytes(&view, 0, 8),
            [0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
        );
        view.set_biguint64(ElementType::BigUint64, 0, u64::MAX, false)
            .expect("set");
        assert_eq!(bytes(&view, 0, 8), [0xff; 8]);
    }

    #[test]
    fn dataview_range_and_type_checks() {
        let buffer = ArrayBuffer::new(8);
        let view = DataView::new(&buffer, 0, None).expect("view");
        assert_eq!(
            view.get(ElementType::Uint32, 5, true),
            Err(RangeError::OutOfBoundsAccess.into())
        );
        assert_eq!(
            view.set_number(ElementType::Uint32, 5, 1.0, true),
            Err(RangeError::OutOfBoundsAccess.into())
        );
        assert_eq!(
            view.get(ElementType::Uint32, u64::MAX, true),
            Err(RangeError::OutOfBoundsAccess.into())
        );
        assert_eq!(
            view.get(ElementType::Uint32, 4, true),
            Ok(Value::Number(0.0))
        );
        assert_eq!(
            view.set_number(ElementType::BigInt64, 0, 1.0, true),
            Err(TypeError::NumberToBigInt.into())
        );
        assert_eq!(
            view.set_bigint64(ElementType::Int8, 0, 1, true),
            Err(TypeError::BigIntToNumber.into())
        );

        assert_eq!(
            DataView::new(&buffer, 9, None).unwrap_err(),
            RangeError::ByteOffsetExceedsBuffer.into()
        );
        assert_eq!(
            DataView::new(&buffer, 0, Some(9)).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );

        let detached = ArrayBuffer::new(8);
        let view = DataView::new(&detached, 0, None).expect("view");
        detached.detach();
        assert!(view.is_detached());
        assert_eq!(view.byte_length(), Err(TypeError::Detached.into()));
        assert_eq!(view.byte_offset(), Err(TypeError::Detached.into()));
        assert_eq!(
            view.get(ElementType::Uint8, 0, true),
            Err(TypeError::Detached.into())
        );
        assert_eq!(
            view.set_number(ElementType::Uint8, 0, 1.0, true),
            Err(TypeError::Detached.into())
        );
        assert_eq!(
            view.set_number(ElementType::BigInt64, 0, 1.0, true),
            Err(TypeError::NumberToBigInt.into())
        );

        let detached = ArrayBuffer::new(8);
        detached.detach();
        assert_eq!(
            DataView::new(&detached, 0, None).unwrap_err(),
            TypeError::BufferAlreadyDetached.into()
        );
    }

    #[test]
    fn dataview_tracks_resizable_buffers() {
        let buffer = ArrayBuffer::new_resizable(8, 16).expect("buffer");
        let fixed = DataView::new(&buffer, 0, Some(4)).expect("view");
        let auto = DataView::new(&buffer, 2, None).expect("view");
        assert!(auto.is_auto_length());
        assert_eq!(auto.byte_length(), Ok(6));

        buffer.resize(2).expect("shrink");
        assert_eq!(fixed.byte_length(), Err(TypeError::Detached.into()));
        assert_eq!(fixed.byte_offset(), Err(TypeError::Detached.into()));
        assert_eq!(
            fixed.get(ElementType::Uint8, 0, true),
            Err(TypeError::Detached.into())
        );
        assert_eq!(auto.byte_length(), Ok(0));

        buffer.resize(8).expect("grow");
        assert_eq!(fixed.byte_length(), Ok(4));
        assert_eq!(auto.byte_length(), Ok(6));

        let beyond = DataView::new(&buffer, 4, None).expect("view");
        buffer.resize(3).expect("shrink");
        assert_eq!(beyond.byte_length(), Err(TypeError::Detached.into()));
        buffer.resize(8).expect("grow");
        assert_eq!(beyond.byte_length(), Ok(4));
    }

    #[test]
    fn arraybuffer_resize_and_detach() {
        let buffer = ArrayBuffer::new_resizable(4, 8).expect("buffer");
        let view = DataView::new(&buffer, 0, None).expect("view");
        view.set_number(ElementType::Uint8, 0, 1.0, true)
            .expect("set");
        view.set_number(ElementType::Uint8, 1, 2.0, true)
            .expect("set");
        view.set_number(ElementType::Uint8, 2, 3.0, true)
            .expect("set");
        view.set_number(ElementType::Uint8, 3, 4.0, true)
            .expect("set");
        buffer.resize(2).expect("shrink");
        assert_eq!(buffer.byte_length(), 2);
        buffer.resize(8).expect("grow");
        assert_eq!(buffer.byte_length(), 8);
        assert_eq!(bytes(&view, 0, 8), [1, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(buffer.max_byte_length(), Some(8));
        assert_eq!(buffer.resize(9), Err(RangeError::ResizeFailed.into()));

        let fixed = ArrayBuffer::new(4);
        assert_eq!(fixed.resize(2), Err(TypeError::NotResizable.into()));
        fixed.detach();
        assert!(fixed.is_detached());
        assert_eq!(fixed.byte_length(), 0);
        assert_eq!(
            ArrayBuffer::new_resizable(9, 8).unwrap_err(),
            RangeError::LengthExceedsMaxByteLength.into()
        );

        let detached = ArrayBuffer::new_resizable(4, 8).expect("buffer");
        detached.detach();
        assert!(detached.is_resizable());
        assert_eq!(detached.max_byte_length(), Some(0));
        assert_eq!(detached.resize(2), Err(TypeError::ReceiverDetached.into()));
    }

    #[test]
    fn to_index_matches_ecmascript() {
        let cases = [
            (f64::NAN, Ok(0)),
            (-0.0, Ok(0)),
            (0.9, Ok(0)),
            (1.9, Ok(1)),
            (MAX_SAFE_INTEGER as f64, Ok(MAX_SAFE_INTEGER)),
            (-1.0, Err(RangeError::IndexNegative.into())),
            (f64::NEG_INFINITY, Err(RangeError::IndexNegative.into())),
            (
                MAX_SAFE_INTEGER as f64 + 1.0,
                Err(RangeError::IndexTooLarge.into()),
            ),
            (f64::INFINITY, Err(RangeError::IndexTooLarge.into())),
        ];
        for (input, expected) in cases {
            assert_eq!(to_index(input), expected, "input {input}");
        }
    }

    #[test]
    #[ignore = "set NATIVE_JSC to the native jsc shell to run the differential test"]
    fn differential_conversions_against_native_jsc() {
        let jsc = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point at the jsc binary");

        let mut values = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -0.5,
            1.5,
            -1.5,
            255.5,
            256.5,
            65_520.0,
            2f64.powi(-25),
            3.0 * 2f64.powi(-26),
            2_147_483_647.5,
            4_294_967_296.5,
            1e300,
            -1e300,
            9_007_199_254_740_991.0,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        let mut state = 0x243f_6a88_85a3_08d3u64;
        for _ in 0..512 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            values.push(purify_nan(f64::from_bits(state)));
        }

        let encoded = values
            .iter()
            .map(|value| format!("0x{:016x}n", value.to_bits()))
            .collect::<Vec<_>>()
            .join(",");
        let script = format!(
            r#"
(function () {{
    const values = [{encoded}];
    const data = new DataView(new ArrayBuffer(8));
    function fromBits(bits) {{
        data.setBigUint64(0, bits, true);
        return data.getFloat64(0, true);
    }}
    const lines = [];
    for (const bits of values) {{
        const value = fromBits(bits);
        const i8 = new Int8Array(1); i8[0] = value;
        const u8 = new Uint8Array(1); u8[0] = value;
        const clamped = new Uint8ClampedArray(1); clamped[0] = value;
        const i16 = new Int16Array(1); i16[0] = value;
        const u16 = new Uint16Array(1); u16[0] = value;
        const i32 = new Int32Array(1); i32[0] = value;
        const u32 = new Uint32Array(1); u32[0] = value;
        data.setFloat16(0, value, true);
        const f16 = data.getUint16(0, true);
        data.setFloat32(0, value, true);
        const f32 = data.getUint32(0, true);
        data.setFloat64(0, value, true);
        const f64 = data.getBigUint64(0, true);
        lines.push([i8[0], u8[0], clamped[0], i16[0], u16[0], i32[0], u32[0], f16, f32, f64].join('|'));
    }}
    print(lines.join('\n'));
}})();
"#
        );
        let output = std::process::Command::new(jsc)
            .arg("-e")
            .arg(script)
            .output()
            .expect("run jsc");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).expect("utf8");
        let lines = stdout.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), values.len());

        for (line, value) in lines.iter().zip(&values) {
            let fields = line.split('|').collect::<Vec<_>>();
            assert_eq!(fields.len(), 10, "line {line}");
            let parse_i64 = |field: &str| field.parse::<i64>().expect("i64");
            let parse_u64 = |field: &str| field.parse::<u64>().expect("u64");
            assert_eq!(parse_i64(fields[0]), i64::from(to_int32(*value) as i8));
            assert_eq!(parse_i64(fields[1]), i64::from(to_int32(*value) as u8));
            assert_eq!(parse_i64(fields[2]), i64::from(to_uint8_clamped(*value)));
            assert_eq!(parse_i64(fields[3]), i64::from(to_int32(*value) as i16));
            assert_eq!(parse_i64(fields[4]), i64::from(to_int32(*value) as u16));
            assert_eq!(parse_i64(fields[5]), i64::from(to_int32(*value)));
            assert_eq!(parse_i64(fields[6]), i64::from(to_uint32(*value)));
            assert_eq!(
                fields[7].parse::<u16>().expect("u16"),
                f64_to_f16_bits(*value),
                "f16 for {:016x}",
                value.to_bits()
            );
            assert_eq!(
                fields[8].parse::<u32>().expect("u32"),
                (*value as f32).to_bits(),
                "f32 for {:016x}",
                value.to_bits()
            );
            assert_eq!(
                parse_u64(fields[9]),
                value.to_bits(),
                "f64 for {:016x}",
                value.to_bits()
            );
        }
    }

    #[test]
    fn atomic_polling_distinguishes_failed_comparisons_from_writes() {
        use AtomicAction::*;
        let buffer = ArrayBuffer::new_shared(8, None).unwrap();
        let view = TypedArray::new(&buffer, ElementType::Int8, 0, None).unwrap();
        let access = |op| view.atomic_access(0, op).unwrap();
        assert!(!access(Load).wrote);
        assert!(!access(CompareExchange(1, 7)).wrote);
        assert!(access(CompareExchange(256, 255)).wrote);
        assert!(access(CompareExchange(u64::MAX, 255)).wrote);
        assert_eq!(access(Load).previous, Value::Number(-1.0));
        assert!(access(Add(0)).wrote);
        let wide = TypedArray::new(&buffer, ElementType::BigInt64, 0, None).unwrap();
        assert!(wide.atomic_access(0, Exchange(1)).unwrap().wrote);
        let failed = wide.atomic_access(0, CompareExchange(0, 1)).unwrap();
        assert!(!failed.wrote);
        assert_eq!(failed.previous, Value::BigInt64(1));
        assert!(wide.atomic_access(0, CompareExchange(1, 0)).unwrap().wrote);
    }

    #[test]
    fn shared_backing_crosses_threads_without_wrappers() {
        let buffer = ArrayBuffer::new_shared(8, Some(16)).unwrap();
        let view = TypedArray::new(&buffer, ElementType::BigInt64, 0, None).unwrap();
        let mut jobs = vec![];
        for _ in 0..3 {
            let backing = buffer.shared_backing().unwrap();
            jobs.push(std::thread::spawn(move || {
                let alias = ArrayBuffer::from_shared(backing);
                let view = TypedArray::new(&alias, ElementType::BigInt64, 0, None).unwrap();
                assert!(alias.grow(16));
                for _ in 0..64 {
                    view.atomic_access(0, AtomicAction::Add(1)).unwrap();
                }
            }));
        }
        for job in jobs {
            job.join().unwrap();
        }
        assert_eq!(view.length(), 2);
        assert_eq!(view.get(0), Some(Value::BigInt64(192)));
        assert_eq!(view.get(1), Some(Value::BigInt64(0)));
        assert!(!buffer.grow(8));
        assert!(ArrayBuffer::new(8).shared_backing().is_none());
        assert!(
            ArrayBuffer::from_memory(&Memory::new_shared(1, 2).unwrap())
                .shared_backing()
                .is_none()
        );
    }

    #[test]
    fn opposite_shared_copies_never_nest_locks() {
        let a = ArrayBuffer::new_shared(4200, None).unwrap();
        let b = ArrayBuffer::new_shared(4200, None).unwrap();
        let x = a.shared_backing().unwrap();
        let y = b.shared_backing().unwrap();
        let job = std::thread::spawn(move || {
            let src = ArrayBuffer::from_shared(y);
            let dst = ArrayBuffer::from_shared(x);
            assert!(src.copy_range_to(1, 4199, &dst));
        });
        assert!(a.copy_range_to(1, 4199, &b));
        job.join().unwrap();
        let alias = ArrayBuffer::from_shared(b.shared_backing().unwrap());
        assert!(!alias.copy_range_to(0, 1, &b));
    }

    #[test]
    fn shared_aliases_cannot_detach_shrink_or_resize() {
        let buffer = ArrayBuffer::new_shared(3, Some(7)).unwrap();
        let view = TypedArray::new(&buffer, ElementType::Uint16, 0, None).unwrap();
        let alias = view.buffer();
        view.set_number(0, 257.0).unwrap();
        alias.detach();
        assert!(!buffer.is_detached());
        assert!(!alias.is_resizable());
        assert!(alias.resize(4).is_err());
        assert!(!alias.grow(1));
        assert!(alias.grow(7));
        assert!(!buffer.grow(8));
        assert_eq!(view.length(), 3);
        assert_eq!(get_number(&view, 0), 257.0);
        assert_eq!(get_number(&view, 2), 0.0);
        assert!(!ArrayBuffer::new(4).grow(4));
    }

    #[test]
    fn shared_memory_wrappers_keep_their_extent_and_share_their_prefix() {
        let memory = Memory::new_shared(1, 2).unwrap();
        let first = ArrayBuffer::from_memory(&memory);
        let tracking = ArrayBuffer::memory_view(&memory, Some(2 * 65536));
        assert!(!tracking.grow(65537));
        assert!(tracking.grow(2 * 65536));
        assert_eq!(memory.pages(), 2);
        assert_eq!(first.byte_length(), 65536);
        assert_eq!(tracking.byte_length(), 131072);
        first.detach();
        assert!(memory.write(0, &[1, 2, 3, 4]));
        assert!(first.copy_range_to(1, 3, &tracking));
        assert_eq!(memory.read(0, 4).unwrap(), [2, 3, 4, 4]);
        assert!(!first.copy_range_to(65536, 1, &tracking));
    }

    #[test]
    fn a_memory_buffer_shares_the_memory_s_bytes_in_both_directions() {
        let memory = Memory::new(1, Some(2)).expect("memory");
        let buffer = ArrayBuffer::from_memory(&memory);
        assert!(buffer.is_memory());
        assert_eq!(buffer.byte_length(), 65536);
        let view = TypedArray::new(&buffer, ElementType::Uint8, 0, None).expect("view");
        view.set_number(7, 42.0).expect("write through the buffer");
        assert_eq!(memory.borrow_bytes().expect("bytes")[7], 42);
        memory.borrow_bytes_mut().expect("bytes")[8] = 9;
        assert_eq!(get_number(&view, 8), 9.0);
    }

    #[test]
    fn growing_the_memory_detaches_its_buffers_and_their_views() {
        let memory = Memory::new(1, Some(3)).expect("memory");
        let buffer = ArrayBuffer::from_memory(&memory);
        let view = TypedArray::new(&buffer, ElementType::Uint8, 0, None).expect("view");
        assert!(!buffer.is_detached());
        // Growth by zero pages still replaces the buffer, as in the engine.
        assert_eq!(memory.grow(0), Some(1));
        assert!(buffer.is_detached());
        assert_eq!(buffer.byte_length(), 0);
        assert_eq!(view.length(), 0);
        assert!(view.get(0).is_none());
        let fresh = ArrayBuffer::from_memory(&memory);
        assert!(!fresh.is_detached());
        assert_eq!(memory.grow(1), Some(1));
        assert!(fresh.is_detached());
        assert_eq!(ArrayBuffer::from_memory(&memory).byte_length(), 131072);
    }

    #[test]
    fn a_failed_growth_keeps_the_buffer() {
        let memory = Memory::new(1, Some(1)).expect("memory");
        let buffer = ArrayBuffer::from_memory(&memory);
        assert_eq!(memory.grow(1), None);
        assert!(!buffer.is_detached());
        assert_eq!(buffer.byte_length(), 65536);
    }

    #[test]
    fn detaching_a_memory_buffer_leaves_the_memory_alone() {
        let memory = Memory::new(1, None).expect("memory");
        memory.borrow_bytes_mut().expect("bytes")[0] = 5;
        let buffer = ArrayBuffer::from_memory(&memory);
        buffer.detach();
        assert!(buffer.is_detached());
        assert_eq!(memory.borrow_bytes().expect("bytes")[0], 5);
        assert_eq!(memory.pages(), 1);
    }

    #[test]
    fn a_memory_buffer_cannot_be_resized() {
        let memory = Memory::new(1, None).expect("memory");
        let buffer = ArrayBuffer::from_memory(&memory);
        assert!(matches!(
            buffer.resize(1),
            Err(Error::Type(TypeError::NotResizable))
        ));
    }
}
