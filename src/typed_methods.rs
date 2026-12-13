// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND MIT
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the bulk TypedArray algorithms from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototypeFunctions.h
//     argumentClampedIndexFromStartOrEnd
//     genericTypedArrayViewProtoFuncSet
//     genericTypedArrayViewProtoFuncCopyWithin
//     genericTypedArrayViewProtoFuncFill
//     genericTypedArrayViewProtoFuncReverse
//     genericTypedArrayViewProtoFuncSlice
//     genericTypedArrayViewProtoFuncSubarray
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewInlines.h
//     setFromTypedArray
//     setWithSpecificType
//     sort, sortFloat and sortKey (the default order of TypedArray.prototype.sort)
//
//   Source/JavaScriptCore/runtime/JSArrayBufferView.h
//     CopyType
//
//   Source/JavaScriptCore/runtime/TypedArrayAdaptors.h
//     contentType and convertTo
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The TypedArray algorithms are covered by the following notice:
//
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2013-2023 Apple Inc. All rights reserved.
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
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
// Part of the TypedArray#fill code is derived from bun and is covered by:
//
// Copyright (C) 2022 Jarred Sumner. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! Bulk TypedArray operations over the existing [`TypedArray`] views.
//!
//! The methods here port the generic paths of `TypedArray.prototype.set`,
//! `copyWithin`, `fill`, `reverse`, `slice`, `subarray` and the default `sort`. They use the
//! interior-mutable buffer storage from [`crate::buffers`], so mutating
//! methods take `&self` and can be called through a shared view handle.
//!
//! `copyWithin`, `reverse` and same-layout `set` copies move raw bytes. This
//! preserves NaN payloads, signed zero and every other bit pattern exactly as
//! `memmove` does in JavaScriptCore. A `set` between different layouts uses
//! the element conversion rules, and an overlapping source is snapshotted
//! first so converted values are read before the destination changes.
//! `slice` always creates a fixed-length copy; `subarray` shares the backing
//! buffer and keeps auto-length behavior for a resizable buffer when both the
//! source and the omitted end are auto-length.
//!
//! `start`, `target` and `offset` are already-coerced integer arguments.
//! Passing `0` models an omitted target or start, and `end: None` models an
//! omitted end. Detached or out-of-bounds views raise [`TypeError::Detached`]
//! for the validated methods. `subarray` follows JavaScriptCore's separate
//! path: a detached view raises `Detached`, while an out-of-bounds view is
//! empty and raises [`RangeError::LengthOutOfRangeOfBuffer`] only if the new view
//! would begin beyond the buffer.
//!
//! The default `sort` orders numbers by value, `-0` before `+0` and every NaN last, and BigInts
//! by their signed or unsigned 64-bit value. Like `sortFloat` it first replaces each NaN of a
//! float view with the canonical quiet NaN, so a payload or sign a script wrote through another
//! view does not survive, not even in a view of one element. Equal elements then have equal
//! bits, so no stable order is observable. One-byte elements are counted in a histogram, as
//! upstream does; the others are sorted by an unsigned key of their own width, so the scratch
//! space is one copy of the view.
//!
//! Species constructors, proxies and concurrent resizes are out of scope.
//! Resizable and growable buffers are supported by reading the current view
//! length at entry and by letting subarray construction retain the shared
//! buffer and auto-length flag.

use crate::buffers::{ArrayBuffer, ElementType, Error, RangeError, TypeError, TypedArray, Value};

/// Returns the clamped start/end index used by the TypedArray prototype.
///
/// Negative values count from the end and clamp to zero; positive values clamp
/// to `length`. The argument is already an integer after JavaScript coercion.
fn clamped_index(index: i64, length: usize) -> usize {
    if index < 0 {
        let adjusted = length as i128 + i128::from(index);
        if adjusted < 0 {
            0
        } else {
            usize::try_from(adjusted).unwrap_or(length)
        }
    } else {
        usize::try_from(index).unwrap_or(usize::MAX).min(length)
    }
}

fn validated_length(array: &TypedArray) -> Result<usize, Error> {
    if array.is_out_of_bounds() {
        return Err(TypeError::Detached.into());
    }
    Ok(array.length())
}

fn is_integer(element: ElementType) -> bool {
    !element.is_bigint() && !element.is_float()
}

/// Whether a `set` between these layouts can copy bytes without conversion.
///
/// This mirrors the memmove fast paths in `setFromTypedArray`: equal element
/// types, the Uint8/Uint8Clamped pair, and same-size integer layouts whose
/// destination is not Uint8Clamped.
fn bit_preserving_copy(target: ElementType, source: ElementType) -> bool {
    if target == source {
        return true;
    }
    if matches!(target, ElementType::Uint8 | ElementType::Uint8Clamped)
        && matches!(source, ElementType::Uint8 | ElementType::Uint8Clamped)
    {
        return true;
    }
    is_integer(target)
        && is_integer(source)
        && target != ElementType::Uint8Clamped
        && target.size() == source.size()
}

/// An unsigned integer wide enough for one element of a view, to sort by.
trait SortWord: Copy + Ord {
    fn read(bytes: &[u8]) -> Self;
    fn write(self, bytes: &mut [u8]);
    fn widen(self) -> u64;
    fn narrow(word: u64) -> Self;
}

macro_rules! sort_word {
    ($type:ty) => {
        impl SortWord for $type {
            fn read(bytes: &[u8]) -> Self {
                let mut word = [0; std::mem::size_of::<$type>()];
                word.copy_from_slice(bytes);
                <$type>::from_ne_bytes(word)
            }
            fn write(self, bytes: &mut [u8]) {
                bytes.copy_from_slice(&self.to_ne_bytes());
            }
            fn widen(self) -> u64 {
                u64::from(self)
            }
            fn narrow(word: u64) -> Self {
                // The keys are built to fit the width, so nothing is cut off here.
                debug_assert!(word <= u64::from(<$type>::MAX));
                word as $type
            }
        }
    };
}
sort_word!(u16);
sort_word!(u32);
sort_word!(u64);

/// Sorts the `W`-wide elements of `bytes` by `key`, and writes back `unkey` of each key.
fn sort_words<W: SortWord>(
    bytes: &mut [u8],
    width: usize,
    key: impl Fn(u64) -> u64,
    unkey: impl Fn(u64) -> u64,
) -> Result<(), Error> {
    if width == 0 || !bytes.len().is_multiple_of(width) {
        return Err(RangeError::LengthOutOfRangeOfBuffer.into());
    }
    let mut keys: Vec<W> = Vec::new();
    keys.try_reserve_exact(bytes.len() / width)
        .map_err(|_| RangeError::LengthOutOfRangeOfBuffer)?;
    keys.extend(
        bytes
            .chunks_exact(width)
            .map(|chunk| W::narrow(key(W::read(chunk).widen()))),
    );
    keys.sort_unstable();
    for (chunk, word) in bytes.chunks_exact_mut(width).zip(keys) {
        W::narrow(unkey(word.widen())).write(chunk);
    }
    Ok(())
}

/// Sorts one-byte elements with a histogram, as `countingSort` does: a signed element is
/// counted at its value plus 128, so that -128 comes first. It needs 256 counters and no copy.
fn counting_sort(bytes: &mut [u8], signed: bool) {
    let bias = if signed { 0x80 } else { 0 };
    let mut counts = [0usize; 256];
    for byte in bytes.iter() {
        counts[usize::from(*byte ^ bias)] += 1;
    }
    let mut cursor = 0;
    for (key, count) in counts.iter().enumerate() {
        let value = u8::try_from(key).unwrap_or(u8::MAX) ^ bias;
        bytes[cursor..cursor + count].fill(value);
        cursor += count;
    }
    debug_assert_eq!(cursor, bytes.len());
}

/// The bits that tell a float format apart, as the sort needs them.
struct FloatShape {
    sign: u64,
    infinity: u64,
    canonical_nan: u64,
    mask: u64,
}

impl FloatShape {
    const HALF: Self = Self {
        sign: 0x8000,
        infinity: 0x7c00,
        canonical_nan: 0x7e00,
        mask: 0xffff,
    };
    const SINGLE: Self = Self {
        sign: 0x8000_0000,
        infinity: 0x7f80_0000,
        canonical_nan: 0x7fc0_0000,
        mask: 0xffff_ffff,
    };
    const DOUBLE: Self = Self {
        sign: 1 << 63,
        infinity: 0x7ff0_0000_0000_0000,
        canonical_nan: 0x7ff8_0000_0000_0000,
        mask: u64::MAX,
    };

    /// `purifyNaN` of `sortFloat` and then `sortKey`: a NaN becomes the canonical quiet NaN,
    /// a negative float's bits are all flipped, and a positive one gets its sign bit set, so
    /// that the keys run -Infinity, ..., -0, +0, ..., +Infinity, NaN.
    fn key(&self, bits: u64) -> u64 {
        let bits = if bits & !self.sign > self.infinity {
            self.canonical_nan
        } else {
            bits
        };
        if bits & self.sign != 0 {
            !bits & self.mask
        } else {
            bits | self.sign
        }
    }

    /// The bits of the float a key stands for.
    fn unkey(&self, key: u64) -> u64 {
        if key & self.sign != 0 {
            key ^ self.sign
        } else {
            !key & self.mask
        }
    }
}

impl TypedArray {
    /// Implements the default `TypedArray.prototype.sort` (no comparator): ascending numeric
    /// or BigInt order, `-0` before `+0`, NaN last.
    ///
    /// The view is read and written back as raw bytes, so only the order and the NaN
    /// canonicalization of a float view change anything.
    pub fn sort(&self) -> Result<(), Error> {
        let length = validated_length(self)?;
        let element = self.element_type();
        let byte_count = length
            .checked_mul(element.size())
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let mut bytes = self.raw_bytes(0, byte_count).ok_or(TypeError::Detached)?;
        let signed = matches!(
            element,
            ElementType::Int8 | ElementType::Int16 | ElementType::Int32 | ElementType::BigInt64
        );
        let flip = |bits: u64, sign: u64| if signed { bits ^ sign } else { bits };
        match element {
            ElementType::Int8 | ElementType::Uint8 | ElementType::Uint8Clamped => {
                counting_sort(&mut bytes, signed);
            }
            ElementType::Int16 | ElementType::Uint16 => {
                sort_words::<u16>(
                    &mut bytes,
                    element.size(),
                    |bits| flip(bits, 0x8000),
                    |key| flip(key, 0x8000),
                )?;
            }
            ElementType::Int32 | ElementType::Uint32 => {
                sort_words::<u32>(
                    &mut bytes,
                    element.size(),
                    |bits| flip(bits, 1 << 31),
                    |key| flip(key, 1 << 31),
                )?;
            }
            ElementType::BigInt64 | ElementType::BigUint64 => {
                sort_words::<u64>(
                    &mut bytes,
                    element.size(),
                    |bits| flip(bits, 1 << 63),
                    |key| flip(key, 1 << 63),
                )?;
            }
            ElementType::Float16 => {
                let shape = FloatShape::HALF;
                sort_words::<u16>(
                    &mut bytes,
                    element.size(),
                    |bits| shape.key(bits),
                    |key| shape.unkey(key),
                )?;
            }
            ElementType::Float32 => {
                let shape = FloatShape::SINGLE;
                sort_words::<u32>(
                    &mut bytes,
                    element.size(),
                    |bits| shape.key(bits),
                    |key| shape.unkey(key),
                )?;
            }
            ElementType::Float64 => {
                let shape = FloatShape::DOUBLE;
                sort_words::<u64>(
                    &mut bytes,
                    element.size(),
                    |bits| shape.key(bits),
                    |key| shape.unkey(key),
                )?;
            }
        }
        self.write_raw_bytes(0, &bytes)
    }

    /// Implements `TypedArray.prototype.copyWithin`.
    ///
    /// `target` and `start` are clamped relative indices; `end: None` means the
    /// captured length. The copy uses raw bytes, so overlapping ranges behave
    /// like `memmove` and preserve element bit patterns.
    pub fn copy_within(&self, target: i64, start: i64, end: Option<i64>) -> Result<(), Error> {
        let length = validated_length(self)?;
        let to = clamped_index(target, length);
        let from = clamped_index(start, length);
        let final_index = end.map_or(length, |end| clamped_index(end, length));
        if final_index < from {
            return Ok(());
        }
        let count = (length - to.max(from)).min(final_index - from);
        if count == 0 {
            return Ok(());
        }
        let size = self.element_type().size();
        let byte_count = count
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let source_offset = from
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let target_offset = to
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let bytes = self
            .raw_bytes(source_offset, byte_count)
            .ok_or(TypeError::Detached)?;
        self.write_raw_bytes(target_offset, &bytes)
    }

    /// `TypedArray.prototype.copyWithin` after observable offset conversion.
    /// The offsets were clamped against `initial_length`; a later resize can
    /// only trim the count, never grow the copy into the new space.
    pub fn copy_within_from_length(
        &self,
        target: i64,
        start: i64,
        end: i64,
        initial_length: usize,
    ) -> Result<(), Error> {
        let length = validated_length(self)?;
        let to = target.max(0) as usize;
        let from = start.max(0) as usize;
        let final_index = end.max(0) as usize;
        if final_index < from {
            return Ok(());
        }
        let max = to.max(from);
        let mut count = initial_length
            .saturating_sub(max)
            .min(final_index.saturating_sub(from));
        if count == 0 {
            return Ok(());
        }
        if length != initial_length {
            if max > length {
                return Ok(());
            }
            count = count.min(length - max);
        }
        if count == 0 {
            return Ok(());
        }
        let size = self.element_type().size();
        let byte_count = count
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let source_offset = from
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let target_offset = to
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let bytes = self
            .raw_bytes(source_offset, byte_count)
            .ok_or(TypeError::Detached)?;
        self.write_raw_bytes(target_offset, &bytes)
    }

    /// Implements the typed-source branch of `TypedArray.prototype.set`.
    ///
    /// The source range must fit after `offset`; otherwise
    /// [`RangeError::SetOutOfBounds`] is raised. A source and destination with
    /// different content types raise [`TypeError::ContentTypeMismatch`]. Same
    /// layout copies share the raw memmove path; other layouts convert element
    /// by element from a snapshot, which also makes overlapping views safe.
    pub fn set_from_typed_array(&self, source: &TypedArray, offset: i64) -> Result<(), Error> {
        if offset < 0 {
            return Err(RangeError::OffsetNegative.into());
        }
        let target_length = validated_length(self)?;
        let source_length = validated_length(source)?;
        let offset = usize::try_from(offset).map_err(|_| RangeError::SetOutOfBounds)?;
        let end = offset
            .checked_add(source_length)
            .ok_or(RangeError::SetOutOfBounds)?;
        if end > target_length {
            return Err(RangeError::SetOutOfBounds.into());
        }
        if self.element_type().is_bigint() != source.element_type().is_bigint() {
            return Err(TypeError::ContentTypeMismatch.into());
        }
        if source_length == 0 {
            return Ok(());
        }

        let target_size = self.element_type().size();
        let source_size = source.element_type().size();
        if bit_preserving_copy(self.element_type(), source.element_type()) {
            let byte_count = source_length
                .checked_mul(source_size)
                .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
            let bytes = source.raw_bytes(0, byte_count).ok_or(TypeError::Detached)?;
            let target_offset = offset
                .checked_mul(target_size)
                .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
            return self.write_raw_bytes(target_offset, &bytes);
        }

        // A different element layout can overlap the destination even when the
        // element sizes differ. Snapshot all source values before writing so
        // each read observes the original bytes.
        let mut values = Vec::with_capacity(source_length);
        for index in 0..source_length {
            // A float keeps the bits of a NaN across the conversion, as in JavaScriptCore.
            let value = match source.get_number_unpurified(index as u64) {
                Some(number) => Value::Number(number),
                None => source.get(index as u64).ok_or(TypeError::Detached)?,
            };
            values.push(value);
        }
        for (index, value) in values.into_iter().enumerate() {
            self.set((offset + index) as u64, value)?;
        }
        Ok(())
    }

    /// The copy `TypedArray.prototype.slice` makes from `source` into the start of this array:
    /// element by element from the left, so a destination that shares memory with the source
    /// reads what earlier steps wrote, as `CopyType::LeftToRight` does in JavaScriptCore.
    pub fn copy_left_to_right(&self, source: &TypedArray) -> Result<(), Error> {
        let target_length = validated_length(self)?;
        let source_length = validated_length(source)?;
        if source_length > target_length {
            return Err(RangeError::SetOutOfBounds.into());
        }
        if self.element_type().is_bigint() != source.element_type().is_bigint() {
            return Err(TypeError::ContentTypeMismatch.into());
        }
        if bit_preserving_copy(self.element_type(), source.element_type()) {
            // The bits of each element move unchanged, a signaling NaN included.
            let size = source.element_type().size();
            for index in 0..source_length {
                let bytes = source
                    .raw_bytes(index * size, size)
                    .ok_or(TypeError::Detached)?;
                self.write_raw_bytes(index * size, &bytes)?;
            }
            return Ok(());
        }
        for index in 0..source_length as u64 {
            let value = match source.get_number_unpurified(index) {
                Some(number) => Value::Number(number),
                None => source.get(index).ok_or(TypeError::Detached)?,
            };
            self.set(index, value)?;
        }
        Ok(())
    }

    /// Implements `TypedArray.prototype.fill`.
    ///
    /// The value is converted once before the range is examined, matching
    /// JavaScriptCore where a content-type error wins even for an empty range.
    /// `start` and `end` use the same clamped relative indexing as
    /// [`TypedArray::copy_within`].
    pub fn fill(&self, value: Value, start: i64, end: Option<i64>) -> Result<(), Error> {
        let length = validated_length(self)?;
        self.validate_value(value)?;
        let start = clamped_index(start, length);
        let end = end.map_or(length, |end| clamped_index(end, length));
        if start >= end {
            return Ok(());
        }
        for index in start..end {
            self.set(index as u64, value)?;
        }
        Ok(())
    }

    /// Implements `TypedArray.prototype.reverse`.
    ///
    /// Raw element bytes are swapped, preserving every bit of NaN payloads and
    /// signed zero values.
    pub fn reverse(&self) -> Result<(), Error> {
        let length = validated_length(self)?;
        if length <= 1 {
            return Ok(());
        }
        let size = self.element_type().size();
        let byte_count = length
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let bytes = self.raw_bytes(0, byte_count).ok_or(TypeError::Detached)?;
        let mut reversed = Vec::with_capacity(byte_count);
        for chunk in bytes.chunks_exact(size).rev() {
            reversed.extend_from_slice(chunk);
        }
        self.write_raw_bytes(0, &reversed)
    }

    /// Implements `TypedArray.prototype.slice`.
    ///
    /// The result is a new fixed-length view over a fresh buffer, so it does not
    /// share storage with the source. The copy preserves raw element bits.
    pub fn slice(&self, start: i64, end: Option<i64>) -> Result<TypedArray, Error> {
        let source_length = validated_length(self)?;
        let begin = clamped_index(start, source_length);
        let mut end = end.map_or(source_length, |end| clamped_index(end, source_length));
        end = end.max(begin);
        let initial_length = end - begin;
        let size = self.element_type().size();
        let byte_count = initial_length
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let buffer = ArrayBuffer::new(byte_count);
        let result = TypedArray::new(&buffer, self.element_type(), 0, Some(initial_length))?;
        if initial_length == 0 {
            return Ok(result);
        }

        // JavaScriptCore re-reads the source length after species creation and
        // clamps the copy. There are no intervening callbacks in this port, but
        // keeping the recheck documents the resizable-buffer rule.
        let updated_length = validated_length(self)?;
        end = end.min(updated_length);
        if begin >= end {
            return Ok(result);
        }
        let copy_length = end - begin;
        let copy_bytes = copy_length
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let source_offset = begin
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let bytes = self
            .raw_bytes(source_offset, copy_bytes)
            .ok_or(TypeError::Detached)?;
        result.write_raw_bytes(0, &bytes)?;
        Ok(result)
    }

    /// Copies the original `initial_length` elements for
    /// `TypedArray.prototype.with` after its index and replacement have been
    /// converted. The live view supplies whatever remains after a shrink; the
    /// missing integer tail stays zero and a floating tail becomes NaN, while
    /// BigInt views reject the missing elements before this copy.
    pub fn with_copy(&self, initial_length: usize) -> Result<TypedArray, Error> {
        let size = self.element_type().size();
        let byte_count = initial_length
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let buffer = ArrayBuffer::new(byte_count);
        let result = TypedArray::new(&buffer, self.element_type(), 0, Some(initial_length))?;
        let copy = initial_length.min(self.length());
        if copy > 0 {
            let copy_bytes = copy
                .checked_mul(size)
                .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
            let bytes = self.raw_bytes(0, copy_bytes).ok_or(TypeError::Detached)?;
            result.write_raw_bytes(0, &bytes)?;
        }
        if self.element_type().is_float() {
            for index in copy..initial_length {
                result.set(index as u64, Value::Number(f64::NAN))?;
            }
        }
        Ok(result)
    }

    /// Implements `TypedArray.prototype.subarray`.
    ///
    /// The result shares the backing buffer. If the source and the omitted end
    /// are both auto-length, the result is auto-length too and tracks later
    /// resizes. A detached source raises `Detached`. An out-of-bounds source
    /// counts as empty, so it raises [`RangeError::LengthOutOfRangeOfBuffer`] only when
    /// the new view would start beyond the buffer, matching JavaScriptCore.
    pub fn subarray(&self, start: i64, end: Option<i64>) -> Result<TypedArray, Error> {
        if self.is_detached() {
            return Err(TypeError::Detached.into());
        }
        // An out-of-bounds view has length zero here, as in JavaScriptCore; the new
        // view's own range check rejects an offset that lies beyond the buffer.
        let source_length = self.length();
        let begin = clamped_index(start, source_length);
        let count = if self.is_auto_length() && end.is_none() {
            None
        } else {
            let end = end.map_or(source_length, |end| clamped_index(end, source_length));
            Some(end.max(begin) - begin)
        };
        let size = self.element_type().size();
        let element_offset = begin
            .checked_mul(size)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let byte_offset = self
            .byte_offset_raw()
            .checked_add(element_offset)
            .ok_or(RangeError::LengthOutOfRangeOfBuffer)?;
        let buffer = self.buffer();
        // JavaScriptCore creates this view without the constructor's offset check, so
        // an offset beyond the buffer reports the range message instead.
        TypedArray::new(&buffer, self.element_type(), byte_offset, count).map_err(|error| {
            if error == Error::Range(RangeError::ByteOffsetExceedsBuffer) {
                RangeError::LengthOutOfRangeOfBuffer.into()
            } else {
                error
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(element: ElementType, length: usize) -> (ArrayBuffer, TypedArray) {
        let buffer = ArrayBuffer::new(length * element.size());
        let view = TypedArray::new(&buffer, element, 0, Some(length)).expect("view");
        (buffer, view)
    }

    fn numbers(view: &TypedArray) -> Vec<f64> {
        (0..view.length())
            .map(|index| {
                view.get(index as u64)
                    .and_then(Value::as_number)
                    .expect("number")
            })
            .collect()
    }

    fn set_numbers(view: &TypedArray, values: &[f64]) {
        for (index, value) in values.iter().enumerate() {
            view.set_number(index as u64, *value).expect("set");
        }
    }

    fn raw_u64(view: &TypedArray, index: usize) -> u64 {
        let offset = index * view.element_type().size();
        let bytes = view.raw_bytes(offset, 8).expect("raw element bytes");
        let mut array = [0u8; 8];
        array.copy_from_slice(&bytes);
        u64::from_ne_bytes(array)
    }

    fn raw_u16(view: &TypedArray, index: usize) -> u16 {
        let offset = index * view.element_type().size();
        let bytes = view.raw_bytes(offset, 2).expect("raw element bytes");
        let mut array = [0u8; 2];
        array.copy_from_slice(&bytes);
        u16::from_ne_bytes(array)
    }

    fn joined(view: &TypedArray) -> String {
        numbers(view)
            .into_iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    fn bigint_joined(view: &TypedArray) -> String {
        (0..view.length())
            .map(|index| match view.get(index as u64) {
                Some(Value::BigInt64(value)) => value.to_string(),
                Some(Value::BigUint64(value)) => value.to_string(),
                _ => panic!("expected a BigInt element"),
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn hex64(value: u64) -> String {
        format!("{value:016x}")
    }

    fn hex16(value: u16) -> String {
        format!("{value:04x}")
    }

    fn error_name(error: Error) -> &'static str {
        match error {
            Error::Type(_) => "TypeError",
            Error::Range(_) => "RangeError",
        }
    }

    fn native_jsc() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("NATIVE_JSC") {
            return std::path::PathBuf::from(path);
        }
        if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
            return std::path::PathBuf::from(release).join("bin").join("jsc");
        }
        panic!("set NATIVE_JSC or WEBKIT_RELEASE to the pinned jsc shell");
    }

    #[test]
    fn copy_within_overlaps_forward_and_backward() {
        let (_buffer, array) = view(ElementType::Uint8, 5);
        set_numbers(&array, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        array.copy_within(1, 0, Some(3)).unwrap();
        assert_eq!(numbers(&array), vec![1.0, 1.0, 2.0, 3.0, 5.0]);

        let (_buffer, array) = view(ElementType::Uint8, 5);
        set_numbers(&array, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        array.copy_within(0, 1, Some(4)).unwrap();
        assert_eq!(numbers(&array), vec![2.0, 3.0, 4.0, 4.0, 5.0]);

        let (_buffer, array) = view(ElementType::Uint8, 5);
        set_numbers(&array, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        array.copy_within(-2, -4, Some(-1)).unwrap();
        assert_eq!(numbers(&array), vec![1.0, 2.0, 3.0, 2.0, 3.0]);
    }

    #[test]
    fn fill_clamps_and_rejects_content_mismatches() {
        let (_buffer, array) = view(ElementType::Int32, 5);
        set_numbers(&array, &[0.0, 0.0, 0.0, 0.0, 0.0]);
        array.fill(Value::Number(7.0), 1, Some(3)).unwrap();
        assert_eq!(numbers(&array), vec![0.0, 7.0, 7.0, 0.0, 0.0]);

        array.fill(Value::Number(9.0), -2, None).unwrap();
        assert_eq!(numbers(&array), vec![0.0, 7.0, 7.0, 9.0, 9.0]);

        array.fill(Value::Number(4.0), 3, Some(1)).unwrap();
        assert_eq!(numbers(&array), vec![0.0, 7.0, 7.0, 9.0, 9.0]);

        let (_buffer, bigint) = view(ElementType::BigInt64, 2);
        assert_eq!(
            bigint.fill(Value::Number(1.0), 0, None),
            Err(TypeError::NumberToBigInt.into())
        );
        let (_buffer, int32) = view(ElementType::Int32, 2);
        assert_eq!(
            int32.fill(Value::BigInt64(1), 0, None),
            Err(TypeError::BigIntToNumber.into())
        );
    }

    #[test]
    fn reverse_and_bulk_copies_preserve_nan_payloads() {
        let (_buffer, array) = view(ElementType::Float64, 3);
        let payload_a = 0x7ff8_0000_0000_0001u64;
        let payload_b = 0xfff8_0000_0000_0002u64;
        array
            .set(0, Value::Number(f64::from_bits(payload_a)))
            .unwrap();
        array.set(1, Value::Number(-0.0)).unwrap();
        array
            .set(2, Value::Number(f64::from_bits(payload_b)))
            .unwrap();
        array.reverse().unwrap();
        assert_eq!(raw_u64(&array, 0), payload_b);
        assert_eq!(raw_u64(&array, 1), (-0.0f64).to_bits());
        assert_eq!(raw_u64(&array, 2), payload_a);

        let sliced = array.slice(0, Some(2)).unwrap();
        assert_eq!(raw_u64(&sliced, 0), payload_b);
        assert_eq!(raw_u64(&sliced, 1), (-0.0f64).to_bits());

        array.copy_within(1, 0, Some(2)).unwrap();
        assert_eq!(raw_u64(&array, 1), payload_b);
        assert_eq!(raw_u64(&array, 2), (-0.0f64).to_bits());
    }

    fn bits64(view: &TypedArray) -> Vec<u64> {
        (0..view.length())
            .map(|index| raw_u64(view, index))
            .collect()
    }

    #[test]
    fn sort_orders_numbers_by_value_with_signed_zero_and_nan() {
        let (_buffer, array) = view(ElementType::Float64, 8);
        set_numbers(
            &array,
            &[
                3.0,
                f64::NAN,
                -0.0,
                0.0,
                f64::NEG_INFINITY,
                f64::INFINITY,
                -1.5,
                -0.0,
            ],
        );
        array.sort().unwrap();
        let expected = [
            f64::NEG_INFINITY.to_bits(),
            (-1.5f64).to_bits(),
            (-0.0f64).to_bits(),
            (-0.0f64).to_bits(),
            0.0f64.to_bits(),
            3.0f64.to_bits(),
            f64::INFINITY.to_bits(),
            0x7ff8_0000_0000_0000,
        ];
        assert_eq!(bits64(&array), expected);

        let (_buffer, ints) = view(ElementType::Int16, 6);
        set_numbers(&ints, &[10.0, -3.0, 32767.0, -32768.0, 0.0, 9.0]);
        ints.sort().unwrap();
        assert_eq!(numbers(&ints), [-32768.0, -3.0, 0.0, 9.0, 10.0, 32767.0]);

        let (_buffer, bytes) = view(ElementType::Int8, 5);
        set_numbers(&bytes, &[127.0, -128.0, 0.0, -1.0, 1.0]);
        bytes.sort().unwrap();
        assert_eq!(numbers(&bytes), [-128.0, -1.0, 0.0, 1.0, 127.0]);
        let (_buffer, bytes) = view(ElementType::Uint8Clamped, 4);
        set_numbers(&bytes, &[255.0, 0.0, 128.0, 127.0]);
        bytes.sort().unwrap();
        assert_eq!(numbers(&bytes), [0.0, 127.0, 128.0, 255.0]);
    }

    #[test]
    fn sort_canonicalizes_nans_even_in_a_view_of_one_element() {
        for (element, canonical) in [
            (ElementType::Float64, 0x7ff8_0000_0000_0000u64),
            (ElementType::Float32, 0x7fc0_0000),
            (ElementType::Float16, 0x7e00),
        ] {
            let (_buffer, array) = view(element, 1);
            let ones = u64::MAX >> (64 - 8 * element.size());
            array
                .write_raw_bytes(0, &ones.to_ne_bytes()[..element.size()])
                .unwrap();
            array.sort().unwrap();
            let bytes = array.raw_bytes(0, element.size()).unwrap();
            let mut word = [0u8; 8];
            word[..element.size()].copy_from_slice(&bytes);
            assert_eq!(u64::from_ne_bytes(word), canonical, "{element:?}");
        }
    }

    #[test]
    fn sort_compares_bigints_exactly() {
        let (_buffer, signed) = view(ElementType::BigInt64, 5);
        for (index, value) in [i64::MAX, i64::MIN, (1 << 53) + 1, 1 << 53, -1]
            .into_iter()
            .enumerate()
        {
            signed.set_bigint64(index as u64, value).unwrap();
        }
        signed.sort().unwrap();
        let sorted: Vec<i64> = bits64(&signed)
            .into_iter()
            .map(|bits| bits as i64)
            .collect();
        assert_eq!(sorted, [i64::MIN, -1, 1 << 53, (1 << 53) + 1, i64::MAX]);

        let (_buffer, unsigned) = view(ElementType::BigUint64, 4);
        for (index, value) in [u64::MAX, 1 << 63, (1 << 63) - 1, 0]
            .into_iter()
            .enumerate()
        {
            unsigned.set_biguint64(index as u64, value).unwrap();
        }
        unsigned.sort().unwrap();
        assert_eq!(bits64(&unsigned), [0, (1 << 63) - 1, 1 << 63, u64::MAX]);
    }

    #[test]
    fn sort_refuses_a_view_that_is_out_of_bounds() {
        let buffer = ArrayBuffer::new(8);
        let array = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(8)).unwrap();
        buffer.detach();
        assert!(matches!(
            array.sort(),
            Err(Error::Type(TypeError::Detached))
        ));
    }

    #[test]
    fn left_to_right_copy_reads_what_it_wrote() {
        let (_buffer, array) = view(ElementType::Uint8, 4);
        set_numbers(&array, &[1.0, 2.0, 3.0, 4.0]);
        let source = array.subarray(0, Some(3)).unwrap();
        let target = array.subarray(1, Some(4)).unwrap();
        target.copy_left_to_right(&source).unwrap();
        assert_eq!(numbers(&array), vec![1.0, 1.0, 1.0, 1.0]);
        let short = TypedArray::new(&ArrayBuffer::new(1), ElementType::Uint8, 0, Some(1)).unwrap();
        assert!(matches!(
            short.copy_left_to_right(&array),
            Err(Error::Range(RangeError::SetOutOfBounds))
        ));
    }

    #[test]
    fn set_from_typed_array_handles_overlap_and_layouts() {
        let (_buffer, array) = view(ElementType::Uint8, 5);
        set_numbers(&array, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        let source = array.subarray(0, Some(3)).unwrap();
        array.set_from_typed_array(&source, 1).unwrap();
        assert_eq!(numbers(&array), vec![1.0, 1.0, 2.0, 3.0, 5.0]);

        let buffer = ArrayBuffer::new(16);
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(16)).unwrap();
        let words = TypedArray::new(&buffer, ElementType::Uint32, 0, Some(2)).unwrap();
        words
            .set(0, Value::Number(f64::from(0x0403_0201u32)))
            .unwrap();
        words
            .set(1, Value::Number(f64::from(0x0807_0605u32)))
            .unwrap();
        let source = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(4)).unwrap();
        bytes.set_from_typed_array(&source, 2).unwrap();
        assert_eq!(
            numbers(&bytes),
            vec![
                1.0, 2.0, 1.0, 2.0, 3.0, 4.0, 7.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0
            ]
        );
    }

    #[test]
    fn set_from_typed_array_wraps_bigints_and_rejects_mixed_content() {
        let (_buffer, target) = view(ElementType::BigUint64, 2);
        let (_buffer, source) = view(ElementType::BigInt64, 2);
        source.set_bigint64(0, -1).unwrap();
        source.set_bigint64(1, i64::MIN).unwrap();
        target.set_from_typed_array(&source, 0).unwrap();
        assert_eq!(target.get(0), Some(Value::BigUint64(u64::MAX)));
        assert_eq!(target.get(1), Some(Value::BigUint64(i64::MIN as u64)));

        let (_buffer, number_target) = view(ElementType::Int32, 2);
        assert_eq!(
            number_target.set_from_typed_array(&source, 0),
            Err(TypeError::ContentTypeMismatch.into())
        );
        let (_buffer, bigint_target) = view(ElementType::BigInt64, 2);
        let (_buffer, number_source) = view(ElementType::Uint8, 2);
        assert_eq!(
            bigint_target.set_from_typed_array(&number_source, 0),
            Err(TypeError::ContentTypeMismatch.into())
        );
    }

    #[test]
    fn set_offsets_are_checked() {
        let (_buffer, target) = view(ElementType::Uint8, 4);
        let (_buffer, source) = view(ElementType::Uint8, 3);
        assert_eq!(
            target.set_from_typed_array(&source, -1),
            Err(RangeError::OffsetNegative.into())
        );
        assert_eq!(
            target.set_from_typed_array(&source, 2),
            Err(RangeError::SetOutOfBounds.into())
        );
        target.set_from_typed_array(&source, 1).unwrap();
    }

    #[test]
    fn slice_clamps_bounds_and_does_not_share_storage() {
        let (_buffer, array) = view(ElementType::Int16, 5);
        set_numbers(&array, &[0.0, 1.0, 2.0, 3.0, 4.0]);
        let sliced = array.slice(1, Some(4)).unwrap();
        assert_eq!(numbers(&sliced), vec![1.0, 2.0, 3.0]);
        array.set_number(1, 9.0).unwrap();
        assert_eq!(numbers(&sliced), vec![1.0, 2.0, 3.0]);

        let tail = array.slice(-2, None).unwrap();
        assert_eq!(numbers(&tail), vec![3.0, 4.0]);
        let empty = array.slice(3, Some(1)).unwrap();
        assert_eq!(empty.length(), 0);
        assert_eq!(array.slice(99, None).unwrap().length(), 0);
    }

    #[test]
    fn subarray_shares_the_buffer_and_tracks_resizes() {
        let buffer = ArrayBuffer::new(8);
        let array = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(8)).unwrap();
        set_numbers(&array, &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        let middle = array.subarray(2, Some(5)).unwrap();
        assert_eq!(middle.length(), 3);
        assert_eq!(middle.byte_offset(), 2);
        middle.set_number(0, 9.0).unwrap();
        assert_eq!(array.get(2), Some(Value::Number(9.0)));

        let resizable = ArrayBuffer::new_resizable(8, 16).unwrap();
        let auto = TypedArray::new(&resizable, ElementType::Uint8, 2, None).unwrap();
        assert!(auto.is_auto_length());
        let child = auto.subarray(1, None).unwrap();
        assert!(child.is_auto_length());
        assert_eq!(child.byte_offset(), 3);
        assert_eq!(child.length(), 5);
        resizable.resize(12).unwrap();
        assert_eq!(child.length(), 9);

        let fixed = auto.subarray(1, Some(3)).unwrap();
        assert!(!fixed.is_auto_length());
        assert_eq!(fixed.length(), 2);
        resizable.resize(4).unwrap();
        assert!(fixed.is_out_of_bounds());
        assert_eq!(fixed.length(), 0);
    }

    #[test]
    fn detached_and_out_of_bounds_views_report_the_expected_errors() {
        let buffer = ArrayBuffer::new(8);
        let array = TypedArray::new(&buffer, ElementType::Uint8, 0, Some(8)).unwrap();
        buffer.detach();
        assert_eq!(
            array.copy_within(0, 1, None),
            Err(TypeError::Detached.into())
        );
        assert_eq!(
            array.fill(Value::Number(1.0), 0, None),
            Err(TypeError::Detached.into())
        );
        assert_eq!(array.reverse(), Err(TypeError::Detached.into()));
        assert_eq!(
            array.slice(0, None).unwrap_err(),
            TypeError::Detached.into()
        );
        assert_eq!(
            array.subarray(0, None).unwrap_err(),
            TypeError::Detached.into()
        );

        let resizable = ArrayBuffer::new_resizable(8, 8).unwrap();
        let fixed = TypedArray::new(&resizable, ElementType::Uint8, 4, Some(2)).unwrap();
        resizable.resize(2).unwrap();
        assert!(fixed.is_out_of_bounds());
        assert_eq!(
            fixed.slice(0, None).unwrap_err(),
            TypeError::Detached.into()
        );
        assert_eq!(
            fixed.subarray(0, None).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
    }

    /// JavaScriptCore treats an out-of-bounds view as empty for `subarray`: the call fails
    /// only when the new view would begin beyond the buffer.
    #[test]
    fn subarray_of_an_out_of_bounds_view_is_empty_unless_it_leaves_the_buffer() {
        let buffer = ArrayBuffer::new_resizable(16, 16).unwrap();
        let tail = TypedArray::new(&buffer, ElementType::Uint8, 8, None).unwrap();
        let fixed = TypedArray::new(&buffer, ElementType::Uint8, 4, Some(8)).unwrap();
        buffer.resize(6).unwrap();
        assert!(tail.is_out_of_bounds());
        assert!(fixed.is_out_of_bounds());
        let empty = fixed.subarray(0, None).unwrap();
        assert_eq!((empty.length(), empty.byte_offset_raw()), (0, 4));
        assert_eq!(
            tail.subarray(0, None).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
        assert_eq!(
            tail.subarray(0, Some(2)).unwrap_err(),
            RangeError::LengthOutOfRangeOfBuffer.into()
        );
    }

    #[test]
    #[ignore = "set NATIVE_JSC or WEBKIT_RELEASE to run against the pinned jsc shell"]
    fn differential_bulk_methods_against_native_jsc() {
        let script = r#"
"use strict";
function run(name, body) {
    try { print(name + " " + body()); }
    catch (error) { print(name + " ERR:" + error.name); }
}
run("copywithin", () => {
    const a = new Uint8Array([1, 2, 3, 4, 5]); a.copyWithin(1, 0, 3);
    const b = new Uint8Array([1, 2, 3, 4, 5]); b.copyWithin(0, 1, 4);
    const c = new Uint8Array([1, 2, 3, 4, 5]); c.copyWithin(-2, -4, -1);
    return [a.join(","), b.join(","), c.join(",")].join("|");
});
run("copywithinbits", () => {
    const a = new Float64Array(3);
    const data = new DataView(a.buffer);
    data.setBigUint64(0, 0x7ff8000000000001n, true);
    data.setBigUint64(8, 0x8000000000000000n, true);
    data.setBigUint64(16, 0xfff8000000000002n, true);
    a.copyWithin(1, 0, 2);
    return [0, 1, 2].map(i => data.getBigUint64(i * 8, true).toString(16).padStart(16, "0")).join(",");
});
run("fill", () => {
    const i = new Int32Array(5); i.fill(7, 1, 3);
    const c = new Uint8ClampedArray(4); c.fill(300, 0, 2);
    const f = new Float16Array(3); f.fill(1.5, -2);
    const fbits = Array.from(new Uint16Array(f.buffer)).map(x => x.toString(16).padStart(4, "0")).join(",");
    return [i.join(","), c.join(","), fbits].join("|");
});
run("fillbigint", () => {
    const b = new BigInt64Array(3); b.fill(5n, 1, 3);
    return [b[0], b[1], b[2]].map(String).join(",");
});
run("fillerrors", () => {
    const out = [];
    try { new BigInt64Array(1).fill(1); } catch (error) { out.push(error.name); }
    try { new Int32Array(1).fill(1n); } catch (error) { out.push(error.name); }
    return out.join(",");
});
run("reversebits", () => {
    const a = new Float64Array(3);
    const data = new DataView(a.buffer);
    data.setBigUint64(0, 0x7ff8000000000001n, true);
    data.setBigUint64(8, 0x8000000000000000n, true);
    data.setBigUint64(16, 0xfff8000000000002n, true);
    a.reverse();
    return [0, 1, 2].map(i => data.getBigUint64(i * 8, true).toString(16).padStart(16, "0")).join(",");
});
run("slice", () => {
    const a = new Int16Array([0, 1, 2, 3, 4]);
    const r1 = a.slice(1, 4), r2 = a.slice(-2), r3 = a.slice(3, 1), r4 = a.slice(99);
    return [r1.join(","), r2.join(","), r3.length, r4.length].join("|");
});
run("slicebits", () => {
    const a = new Float64Array(3);
    const data = new DataView(a.buffer);
    data.setBigUint64(0, 0x7ff8000000000001n, true);
    data.setBigUint64(8, 0x8000000000000000n, true);
    data.setBigUint64(16, 0xfff8000000000002n, true);
    const s = a.slice(0, 2);
    const result = new DataView(s.buffer);
    return [0, 1].map(i => result.getBigUint64(i * 8, true).toString(16).padStart(16, "0")).join(",");
});
run("sliceerrors", () => {
    const b = new ArrayBuffer(8, { maxByteLength: 8 });
    const a = new Uint8Array(b, 4, 2);
    b.resize(2);
    try { a.slice(0); } catch (error) { return error.name; }
    return "none";
});
run("subarray", () => {
    const a = new Uint8Array([0, 1, 2, 3, 4, 5, 6, 7]);
    const s = a.subarray(2, 5);
    s[0] = 9;
    return [a.join(","), s.length, s.byteOffset, s[0]].join("|");
});
run("subarrayresize", () => {
    const b = new ArrayBuffer(8, { maxByteLength: 16 });
    const a = new Uint8Array(b, 2);
    const s = a.subarray(1);
    const before = [s.length, s.byteOffset].join(",");
    b.resize(12);
    const after = [s.length, s.byteOffset].join(",");
    const f = a.subarray(1, 3);
    b.resize(4);
    const shrunk = [s.length, s.byteOffset, f.length, f.byteOffset].join(",");
    return [before, after, shrunk].join("|");
});
run("subarrayerrors", () => {
    const out = [];
    {
        const b = new ArrayBuffer(8);
        const a = new Uint8Array(b);
        b.transfer();
        try { a.subarray(0); } catch (error) { out.push(error.name); }
    }
    {
        const b = new ArrayBuffer(8, { maxByteLength: 8 });
        const a = new Uint8Array(b, 4, 2);
        b.resize(2);
        try { a.subarray(0); } catch (error) { out.push(error.name); }
    }
    return out.join(",");
});
run("setoverlap", () => {
    const a = new Uint8Array([1, 2, 3, 4, 5]);
    a.set(a.subarray(0, 3), 1);
    return a.join(",");
});
run("setlayout", () => {
    const b = new ArrayBuffer(16);
    const words = new Uint32Array(b);
    words[0] = 0x04030201;
    words[1] = 0x08070605;
    const bytes = new Uint8Array(b);
    bytes.set(new Uint8Array(b, 0, 4), 2);
    return bytes.join(",");
});
run("setbigint", () => {
    const source = new BigInt64Array([-1n, -9223372036854775808n]);
    const target = new BigUint64Array(2);
    target.set(source);
    return [target[0], target[1]].map(String).join(",");
});
run("seterrors", () => {
    const out = [];
    const a = new Uint8Array(4), s = new Uint8Array(3);
    try { a.set(s, -1); } catch (error) { out.push(error.name); }
    try { a.set(s, 2); } catch (error) { out.push(error.name); }
    try { new BigInt64Array(2).set(new Uint8Array(2)); } catch (error) { out.push(error.name); }
    try { new Int32Array(2).set(new BigInt64Array(2)); } catch (error) { out.push(error.name); }
    return out.join(",");
});
run("resizablemutate", () => {
    const b = new ArrayBuffer(8, { maxByteLength: 16 });
    const a = new Uint8Array(b, 2);
    a.fill(7, 0, 3);
    a.copyWithin(1, 4, 6);
    b.resize(12);
    const view = new Uint8Array(b, 2, 6);
    return [view.join(","), a.length, a.byteOffset].join("|");
});
run("setresize", () => {
    const b = new ArrayBuffer(8, { maxByteLength: 8 });
    const source = new Uint8Array(b, 4);
    b.resize(2);
    try { new Uint8Array(4).set(source); } catch (error) { return error.name; }
    return "none";
});
"#;

        let output = std::process::Command::new(native_jsc())
            .arg("-e")
            .arg(script)
            .output()
            .expect("run the pinned jsc shell");
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let native = String::from_utf8(output.stdout).expect("jsc output is utf8");

        let mut ours = Vec::new();

        let (_buffer, a) = view(ElementType::Uint8, 5);
        set_numbers(&a, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        a.copy_within(1, 0, Some(3)).unwrap();
        let (_buffer, b) = view(ElementType::Uint8, 5);
        set_numbers(&b, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        b.copy_within(0, 1, Some(4)).unwrap();
        let (_buffer, c) = view(ElementType::Uint8, 5);
        set_numbers(&c, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        c.copy_within(-2, -4, Some(-1)).unwrap();
        ours.push(format!(
            "copywithin {}|{}|{}",
            joined(&a),
            joined(&b),
            joined(&c)
        ));

        let (_buffer, bits) = view(ElementType::Float64, 3);
        bits.set(0, Value::Number(f64::from_bits(0x7ff8_0000_0000_0001)))
            .unwrap();
        bits.set(1, Value::Number(-0.0)).unwrap();
        bits.set(2, Value::Number(f64::from_bits(0xfff8_0000_0000_0002)))
            .unwrap();
        bits.copy_within(1, 0, Some(2)).unwrap();
        ours.push(format!(
            "copywithinbits {},{},{}",
            hex64(raw_u64(&bits, 0)),
            hex64(raw_u64(&bits, 1)),
            hex64(raw_u64(&bits, 2))
        ));

        let (_buffer, int32) = view(ElementType::Int32, 5);
        int32.fill(Value::Number(7.0), 1, Some(3)).unwrap();
        let (_buffer, clamped) = view(ElementType::Uint8Clamped, 4);
        clamped.fill(Value::Number(300.0), 0, Some(2)).unwrap();
        let (_buffer, float16) = view(ElementType::Float16, 3);
        float16.fill(Value::Number(1.5), -2, None).unwrap();
        ours.push(format!(
            "fill {}|{}|{},{},{}",
            joined(&int32),
            joined(&clamped),
            hex16(raw_u16(&float16, 0)),
            hex16(raw_u16(&float16, 1)),
            hex16(raw_u16(&float16, 2))
        ));

        let (_buffer, bigint_fill) = view(ElementType::BigInt64, 3);
        bigint_fill.fill(Value::BigInt64(5), 1, Some(3)).unwrap();
        ours.push(format!("fillbigint {}", bigint_joined(&bigint_fill)));

        let (_buffer, bigint_one) = view(ElementType::BigInt64, 1);
        let (_buffer, int32_one) = view(ElementType::Int32, 1);
        let fill_errors = [
            bigint_one.fill(Value::Number(1.0), 0, None).unwrap_err(),
            int32_one.fill(Value::BigInt64(1), 0, None).unwrap_err(),
        ];
        ours.push(format!(
            "fillerrors {},{}",
            error_name(fill_errors[0]),
            error_name(fill_errors[1])
        ));

        let (_buffer, reverse) = view(ElementType::Float64, 3);
        reverse
            .set(0, Value::Number(f64::from_bits(0x7ff8_0000_0000_0001)))
            .unwrap();
        reverse.set(1, Value::Number(-0.0)).unwrap();
        reverse
            .set(2, Value::Number(f64::from_bits(0xfff8_0000_0000_0002)))
            .unwrap();
        reverse.reverse().unwrap();
        ours.push(format!(
            "reversebits {},{},{}",
            hex64(raw_u64(&reverse, 0)),
            hex64(raw_u64(&reverse, 1)),
            hex64(raw_u64(&reverse, 2))
        ));

        let (_buffer, slice_source) = view(ElementType::Int16, 5);
        set_numbers(&slice_source, &[0.0, 1.0, 2.0, 3.0, 4.0]);
        let slice_one = slice_source.slice(1, Some(4)).unwrap();
        let slice_two = slice_source.slice(-2, None).unwrap();
        let slice_three = slice_source.slice(3, Some(1)).unwrap();
        let slice_four = slice_source.slice(99, None).unwrap();
        ours.push(format!(
            "slice {}|{}|{}|{}",
            joined(&slice_one),
            joined(&slice_two),
            slice_three.length(),
            slice_four.length()
        ));

        let (_buffer, slice_bits_source) = view(ElementType::Float64, 3);
        slice_bits_source
            .set(0, Value::Number(f64::from_bits(0x7ff8_0000_0000_0001)))
            .unwrap();
        slice_bits_source.set(1, Value::Number(-0.0)).unwrap();
        slice_bits_source
            .set(2, Value::Number(f64::from_bits(0xfff8_0000_0000_0002)))
            .unwrap();
        let slice_bits = slice_bits_source.slice(0, Some(2)).unwrap();
        ours.push(format!(
            "slicebits {},{}",
            hex64(raw_u64(&slice_bits, 0)),
            hex64(raw_u64(&slice_bits, 1))
        ));

        let slice_buffer = ArrayBuffer::new_resizable(8, 8).unwrap();
        let slice_oob = TypedArray::new(&slice_buffer, ElementType::Uint8, 4, Some(2)).unwrap();
        slice_buffer.resize(2).unwrap();
        ours.push(format!(
            "sliceerrors {}",
            error_name(slice_oob.slice(0, None).unwrap_err())
        ));

        let (_buffer, parent) = view(ElementType::Uint8, 8);
        set_numbers(&parent, &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        let middle = parent.subarray(2, Some(5)).unwrap();
        middle.set_number(0, 9.0).unwrap();
        let parent_first = middle
            .get(0)
            .and_then(Value::as_number)
            .expect("number")
            .to_string();
        ours.push(format!(
            "subarray {}|{}|{}|{}",
            joined(&parent),
            middle.length(),
            middle.byte_offset(),
            parent_first
        ));

        let resize_buffer = ArrayBuffer::new_resizable(8, 16).unwrap();
        let auto = TypedArray::new(&resize_buffer, ElementType::Uint8, 2, None).unwrap();
        let child = auto.subarray(1, None).unwrap();
        let before = format!("{},{}", child.length(), child.byte_offset());
        resize_buffer.resize(12).unwrap();
        let after = format!("{},{}", child.length(), child.byte_offset());
        let fixed = auto.subarray(1, Some(3)).unwrap();
        resize_buffer.resize(4).unwrap();
        let shrunk = format!(
            "{},{},{},{}",
            child.length(),
            child.byte_offset(),
            fixed.length(),
            fixed.byte_offset()
        );
        ours.push(format!("subarrayresize {before}|{after}|{shrunk}"));

        let detached_buffer = ArrayBuffer::new(8);
        let detached = TypedArray::new(&detached_buffer, ElementType::Uint8, 0, Some(8)).unwrap();
        detached_buffer.detach();
        let oob_buffer = ArrayBuffer::new_resizable(8, 8).unwrap();
        let oob = TypedArray::new(&oob_buffer, ElementType::Uint8, 4, Some(2)).unwrap();
        oob_buffer.resize(2).unwrap();
        ours.push(format!(
            "subarrayerrors {},{}",
            error_name(detached.subarray(0, None).unwrap_err()),
            error_name(oob.subarray(0, None).unwrap_err())
        ));

        let (_buffer, overlap) = view(ElementType::Uint8, 5);
        set_numbers(&overlap, &[1.0, 2.0, 3.0, 4.0, 5.0]);
        let overlap_source = overlap.subarray(0, Some(3)).unwrap();
        overlap.set_from_typed_array(&overlap_source, 1).unwrap();
        ours.push(format!("setoverlap {}", joined(&overlap)));

        let layout_buffer = ArrayBuffer::new(16);
        let words = TypedArray::new(&layout_buffer, ElementType::Uint32, 0, Some(2)).unwrap();
        words
            .set(0, Value::Number(f64::from(0x0403_0201u32)))
            .unwrap();
        words
            .set(1, Value::Number(f64::from(0x0807_0605u32)))
            .unwrap();
        let layout_bytes =
            TypedArray::new(&layout_buffer, ElementType::Uint8, 0, Some(16)).unwrap();
        let layout_source =
            TypedArray::new(&layout_buffer, ElementType::Uint8, 0, Some(4)).unwrap();
        layout_bytes
            .set_from_typed_array(&layout_source, 2)
            .unwrap();
        ours.push(format!("setlayout {}", joined(&layout_bytes)));

        let (_buffer, bigint_source) = view(ElementType::BigInt64, 2);
        bigint_source.set_bigint64(0, -1).unwrap();
        bigint_source.set_bigint64(1, i64::MIN).unwrap();
        let (_buffer, bigint_target) = view(ElementType::BigUint64, 2);
        bigint_target
            .set_from_typed_array(&bigint_source, 0)
            .unwrap();
        ours.push(format!("setbigint {}", bigint_joined(&bigint_target)));

        let (_buffer, set_target) = view(ElementType::Uint8, 4);
        let (_buffer, set_source) = view(ElementType::Uint8, 3);
        let (_buffer, mixed_target) = view(ElementType::BigInt64, 2);
        let (_buffer, mixed_number_source) = view(ElementType::Uint8, 2);
        let (_buffer, number_target) = view(ElementType::Int32, 2);
        let (_buffer, mixed_bigint_source) = view(ElementType::BigInt64, 2);
        let set_errors = [
            set_target
                .set_from_typed_array(&set_source, -1)
                .unwrap_err(),
            set_target.set_from_typed_array(&set_source, 2).unwrap_err(),
            mixed_target
                .set_from_typed_array(&mixed_number_source, 0)
                .unwrap_err(),
            number_target
                .set_from_typed_array(&mixed_bigint_source, 0)
                .unwrap_err(),
        ];
        ours.push(format!(
            "seterrors {},{},{},{}",
            error_name(set_errors[0]),
            error_name(set_errors[1]),
            error_name(set_errors[2]),
            error_name(set_errors[3])
        ));

        let mutate_buffer = ArrayBuffer::new_resizable(8, 16).unwrap();
        let mutate = TypedArray::new(&mutate_buffer, ElementType::Uint8, 2, None).unwrap();
        mutate.fill(Value::Number(7.0), 0, Some(3)).unwrap();
        mutate.copy_within(1, 4, Some(6)).unwrap();
        mutate_buffer.resize(12).unwrap();
        let mutate_view = TypedArray::new(&mutate_buffer, ElementType::Uint8, 2, Some(6)).unwrap();
        ours.push(format!(
            "resizablemutate {}|{}|{}",
            joined(&mutate_view),
            mutate.length(),
            mutate.byte_offset()
        ));

        let set_resize_buffer = ArrayBuffer::new_resizable(8, 8).unwrap();
        let set_resize_source =
            TypedArray::new(&set_resize_buffer, ElementType::Uint8, 4, None).unwrap();
        set_resize_buffer.resize(2).unwrap();
        let (_buffer, set_resize_target) = view(ElementType::Uint8, 4);
        ours.push(format!(
            "setresize {}",
            error_name(
                set_resize_target
                    .set_from_typed_array(&set_resize_source, 0)
                    .unwrap_err()
            )
        ));

        assert_eq!(ours.join("\n"), native.trim_end());
    }
}
