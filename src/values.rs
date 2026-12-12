// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code in this module: BSD-3-Clause (see the repository LICENSE).
// Portions are adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// The complete notice of each adapted file follows, verbatim, with its path.
//
// ---- Source/JavaScriptCore/runtime/JSCJSValue.h ----
//  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
//  Copyright (C) 2001 Peter Kelly (pmk@post.com)
//  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
//
//  This library is free software; you can redistribute it and/or
//  modify it under the terms of the GNU Library General Public
//  License as published by the Free Software Foundation; either
//  version 2 of the License, or (at your option) any later version.
//
//  This library is distributed in the hope that it will be useful,
//  but WITHOUT ANY WARRANTY; without even the implied warranty of
//  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
//  Library General Public License for more details.
//
//  You should have received a copy of the GNU Library General Public License
//  along with this library; see the file COPYING.LIB.  If not, write to
//  the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
//  Boston, MA 02110-1301, USA.
//
//
// ---- Source/JavaScriptCore/runtime/JSCJSValueInlines.h ----
// Copyright (C) 2011-2021 Apple Inc. All rights reserved.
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
// ---- Source/JavaScriptCore/runtime/PureNaN.h ----
// Copyright (C) 2014 Apple Inc. All rights reserved.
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
// ---- Source/WTF/wtf/MathExtras.h ----
// Copyright (C) 2006-2024 Apple Inc. All rights reserved.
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

//! Pure model of the 64-bit tagged `JSValue` word.
//!
//! This module ports the data-only part of `JSValue` for the `USE(JSVALUE64)`
//! configuration: the tag constants, the predicates that classify a word, the
//! checked numeric encode and decode paths, the internal sentinels and the
//! structural test for a cell word. It never materialises a pointer. A cell
//! word is an opaque address, and only the owning VM can say whether it names
//! a live cell.
//!
//! # Sources
//!
//! Paths are relative to `Source/` in the WebKit revision named above.
//!
//! * `JavaScriptCore/runtime/JSCJSValue.h`: the encoding comment, the tag and
//!   sentinel constants, the Int52 constants, `tryConvertToInt52` and the
//!   `JSValue` predicates, constructors and accessors for `JSVALUE64`.
//! * `JavaScriptCore/runtime/JSCJSValueInlines.h`: `JSValue(double)`,
//!   `jsNumber(double)`, `tryGetAsInt32`.
//! * `JavaScriptCore/runtime/PureNaN.h`: `PNaN`, `ImpureNaN`, `isImpureNaN`
//!   and `purifyNaN`.
//! * `WTF/wtf/MathExtras.h`: `tryConvertToStrictInt32`.
//! * `JavaScriptCore/interpreter/CalleeBits.h`: the native callee test.
//!
//! # Evidence
//!
//! Every constant is checked against the compiled values recorded in the
//! evidence kit: `data/llint.tsv` (`JSValue::NumberTag`, `NotCellMask`,
//! `NativeCalleeTag`, `NativeCalleeMask`, `LowestOfHighBits`, `OtherTag`,
//! `UndefinedTag` and the `JSValue::Value*` sentinels) and
//! `data/release-values.tsv` (`JSValue::DoubleEncodeOffset`,
//! `MarkedBlock::atomSize`, `sizeof(EncodedJSValue)`). Those measurements are
//! specific to Linux x86-64 JSCOnly. See the tests for the row-by-row checks.
//!
//! # Differences from the C++ API
//!
//! * C++ states preconditions with `ASSERT`. Here every accessor whose
//!   precondition can fail returns an `Option`, and every constructor with a
//!   precondition returns a `Result`.
//! * `isCell()` is only a mask test, so it also accepts the empty and deleted
//!   words and any misaligned pattern. [`ValueBits::is_cell`] keeps that
//!   meaning. [`ValueBits::cell_address`] is stricter.
//! * The 32-bit `JSVALUE32_64` layout, the hash-table traits and every
//!   operation that needs a heap object are out of scope.

use core::fmt;
use core::num::NonZeroU64;

/// Bit position of [`DOUBLE_ENCODE_OFFSET`] (`JSValueDoubleEncodeOffsetBit`).
pub const DOUBLE_ENCODE_OFFSET_BIT: u32 = 49;
/// `2^49`, added to a double's IEEE bits to encode it (`JSValue::DoubleEncodeOffset`).
pub const DOUBLE_ENCODE_OFFSET: u64 = 1 << DOUBLE_ENCODE_OFFSET_BIT;
/// Top 15 bits set. All of them set means int32, any of them set means a number
/// (`JSValue::NumberTag`).
pub const NUMBER_TAG: u64 = 0xfffe_0000_0000_0000;
/// `JSValue::LowestOfHighBits`, the lowest bit of [`NUMBER_TAG`].
pub const LOWEST_OF_HIGH_BITS: u64 = 1 << DOUBLE_ENCODE_OFFSET_BIT;

/// Bit 1, set on every non-numeric immediate (`JSValue::OtherTag`).
pub const OTHER_TAG: u64 = 0x2;
/// Distinguishes booleans from null and undefined (`JSValue::BoolTag`).
pub const BOOL_TAG: u64 = 0x4;
/// Distinguishes undefined from null (`JSValue::UndefinedTag`).
pub const UNDEFINED_TAG: u64 = 0x8;
/// `JSValue::MiscTag`.
pub const MISC_TAG: u64 = OTHER_TAG | BOOL_TAG | UNDEFINED_TAG;

/// `JSValue::ValueFalse`.
pub const VALUE_FALSE: u64 = OTHER_TAG | BOOL_TAG;
/// `JSValue::ValueTrue`.
pub const VALUE_TRUE: u64 = OTHER_TAG | BOOL_TAG | 1;
/// `JSValue::ValueUndefined`.
pub const VALUE_UNDEFINED: u64 = OTHER_TAG | UNDEFINED_TAG;
/// `JSValue::ValueNull`.
pub const VALUE_NULL: u64 = OTHER_TAG;
/// Array holes and the uninitialised value (`JSValue::ValueEmpty`). Never visible to JavaScript.
pub const VALUE_EMPTY: u64 = 0x0;
/// Hash-table deleted marker (`JSValue::ValueDeleted`). Never visible to JavaScript.
pub const VALUE_DELETED: u64 = 0x4;

/// All bits that a cell word must leave clear (`JSValue::NotCellMask`).
pub const NOT_CELL_MASK: u64 = NUMBER_TAG | OTHER_TAG;

/// Low tag of a boxed native (Wasm) callee (`JSValue::NativeCalleeTag`).
pub const NATIVE_CALLEE_TAG: u64 = OTHER_TAG | 0x1;
/// Mask applied before comparing with [`NATIVE_CALLEE_TAG`] (`JSValue::NativeCalleeMask`).
pub const NATIVE_CALLEE_MASK: u64 = NUMBER_TAG | 0x7;

/// `JSValue::numberOfInt52Bits`.
pub const NUMBER_OF_INT52_BITS: u32 = 52;
/// `JSValue::notInt52`, the C++ "not an Int52" sentinel. The Rust API returns `None` instead.
pub const NOT_INT52: i64 = 1 << NUMBER_OF_INT52_BITS;
/// `JSValue::int52ShiftAmount`.
pub const INT52_SHIFT_AMOUNT: u32 = 12;

/// Smallest alignment of a GC cell address.
///
/// Marked-block cells sit on 16-byte atoms (`MarkedBlock::atomSize`). Precise
/// allocations may place a cell at half of that
/// (`PreciseAllocation::halfAlignment`, `heap/PreciseAllocation.h`), so 8 is the
/// alignment that holds for every cell. The `JSValue` encoding itself does not
/// check this; [`ValueBits::from_cell_address`] does.
pub const MIN_CELL_ALIGNMENT: u64 = 8;

/// The canonical NaN that is safe to tag (`PNaNAsBits`).
pub const PNAN_BITS: u64 = 0x7ff8_0000_0000_0000;
/// A NaN whose encoding would not read back as a double (`ImpureNaNAsBits`).
pub const IMPURE_NAN_BITS: u64 = 0xffff_0000_0000_0000;

const _: () = {
    assert!(NUMBER_TAG == DOUBLE_ENCODE_OFFSET.wrapping_neg());
    assert!(LOWEST_OF_HIGH_BITS & NUMBER_TAG != 0);
    assert!((LOWEST_OF_HIGH_BITS >> 1) & NUMBER_TAG == 0);
    assert!(VALUE_FALSE == 6 && VALUE_TRUE == 7 && VALUE_UNDEFINED == 10 && VALUE_NULL == 2);
    assert!(NOT_CELL_MASK == 0xfffe_0000_0000_0002);
    assert!(NATIVE_CALLEE_MASK == 0xfffe_0000_0000_0007);
    assert!(MIN_CELL_ALIGNMENT.is_power_of_two());
};

/// Returns whether encoding `value` as a double would not read back as a double
/// (`isImpureNaN`).
#[must_use]
pub const fn is_impure_nan(value: f64) -> bool {
    let bits = value.to_bits().wrapping_add(DOUBLE_ENCODE_OFFSET);
    let mask = bits & NUMBER_TAG;
    mask == 0 || mask == NUMBER_TAG
}

/// Replaces any NaN with [`f64::from_bits`]`(`[`PNAN_BITS`]`)` (`purifyNaN`).
#[must_use]
pub const fn purify_nan(value: f64) -> f64 {
    if value.is_nan() {
        f64::from_bits(PNAN_BITS)
    } else {
        value
    }
}

/// Converts to `i32` only when the conversion is exact (`tryConvertToStrictInt32`).
///
/// Rejects NaN, infinities, fractions, out-of-range values and `-0.0`.
#[must_use]
pub const fn try_convert_to_strict_int32(value: f64) -> Option<i32> {
    if value.is_nan() || value < -2_147_483_648.0 || value > 2_147_483_647.0 {
        return None;
    }
    let int = value as i32;
    if int as f64 != value || (int == 0 && value.is_sign_negative()) {
        return None;
    }
    Some(int)
}

/// Converts to a signed 52-bit integer only when the conversion is exact
/// (`tryConvertToInt52`).
///
/// The C++ routine compares the bit patterns after a round trip through
/// `int64_t`, which rejects NaN, infinities, fractions and `-0.0` together.
/// Rust's saturating cast changes only the already-rejected out-of-range cases.
#[must_use]
pub const fn try_convert_to_int52(number: f64) -> Option<i64> {
    let int = number as i64;
    if (int as f64).to_bits() != number.to_bits() {
        return None;
    }
    let half = 1_u64 << (NUMBER_OF_INT52_BITS - 1);
    if (int as u64).wrapping_add(half) >= (1_u64 << NUMBER_OF_INT52_BITS) {
        return None;
    }
    Some(int)
}

/// Returns whether `number` is an exact signed 52-bit integer (`isInt52`).
#[must_use]
pub const fn is_int52(number: f64) -> bool {
    try_convert_to_int52(number).is_some()
}

/// An attempt to encode a NaN that would not read back as a double.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImpureNaN {
    /// IEEE bits of the rejected value.
    pub bits: u64,
}

impl fmt::Display for ImpureNaN {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "NaN {:#018x} is impure; purify it before encoding",
            self.bits
        )
    }
}

impl core::error::Error for ImpureNaN {}

/// Why an address cannot be a cell word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellAddressError {
    /// Zero is the empty word.
    Zero,
    /// Some of the top 15 bits are set, so the word would read as a number.
    NumberBits,
    /// The low three bits are not clear, so no cell can live there.
    Misaligned,
}

impl fmt::Display for CellAddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Zero => "zero is the empty value, not a cell",
            Self::NumberBits => "address has bits in the number tag range",
            Self::Misaligned => "address is not aligned for a cell",
        })
    }
}

impl core::error::Error for CellAddressError {}

/// The result of classifying a word by the `JSValue` predicates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// [`VALUE_EMPTY`].
    Empty,
    /// [`VALUE_DELETED`].
    Deleted,
    /// `null`.
    Null,
    /// `undefined`.
    Undefined,
    /// `false`.
    False,
    /// `true`.
    True,
    /// All top 15 bits set (`isInt32`).
    Int32,
    /// Some but not all of the top 15 bits set (`isDouble`).
    Double,
    /// Passes `x & NativeCalleeMask == NativeCalleeTag`.
    NativeCallee,
    /// Passes the cell mask test and is neither empty nor deleted.
    Cell,
    /// Bit 1 set but matching no defined immediate, for example `0xe`.
    Unassigned,
}

/// A 64-bit `JSValue` word. Equality is bit equality, like `JSValue::operator==`.
///
/// The default is the empty word, like `JSValue()`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ValueBits(u64);

impl Default for ValueBits {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl fmt::Debug for ValueBits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ValueBits({:#018x})", self.0)
    }
}

impl ValueBits {
    /// `JSValue()`.
    pub const EMPTY: Self = Self(VALUE_EMPTY);
    /// `JSValue(HashTableDeletedValue)`.
    pub const DELETED: Self = Self(VALUE_DELETED);
    /// `jsNull()`.
    pub const NULL: Self = Self(VALUE_NULL);
    /// `jsUndefined()`.
    pub const UNDEFINED: Self = Self(VALUE_UNDEFINED);
    /// `jsBoolean(false)`.
    pub const FALSE: Self = Self(VALUE_FALSE);
    /// `jsBoolean(true)`.
    pub const TRUE: Self = Self(VALUE_TRUE);

    /// Wraps a raw word without interpreting it (`JSValue::decode`).
    #[must_use]
    pub const fn from_raw(bits: u64) -> Self {
        Self(bits)
    }

    /// The raw word (`JSValue::encode`, as unsigned).
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Wraps an `EncodedJSValue`, which is a signed 64-bit integer.
    #[must_use]
    pub const fn from_encoded(encoded: i64) -> Self {
        Self(encoded as u64)
    }

    /// The `EncodedJSValue` form of the word.
    #[must_use]
    pub const fn encoded(self) -> i64 {
        self.0 as i64
    }

    /// `jsBoolean`.
    #[must_use]
    pub const fn from_bool(value: bool) -> Self {
        if value { Self::TRUE } else { Self::FALSE }
    }

    /// `JSValue(int32_t)`. The value is zero-extended so a negative input does
    /// not sign-extend over the tag.
    #[must_use]
    pub const fn from_i32(value: i32) -> Self {
        Self(NUMBER_TAG | value as u32 as u64)
    }

    /// `JSValue(unsigned)`: int32 when the top bit is clear, otherwise a double.
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        if (value as i32) < 0 {
            Self::encode_finite(value as f64)
        } else {
            Self::from_i32(value as i32)
        }
    }

    /// `JSValue(long long)`: int32 when it fits, otherwise the nearest double.
    #[must_use]
    pub const fn from_i64(value: i64) -> Self {
        if value as i32 as i64 != value {
            Self::encode_finite(value as f64)
        } else {
            Self::from_i32(value as i32)
        }
    }

    /// `JSValue(unsigned long long)`: unsigned int32 path when it fits in 32
    /// bits, otherwise the nearest double.
    #[must_use]
    pub const fn from_u64(value: u64) -> Self {
        if value as u32 as u64 != value {
            Self::encode_finite(value as f64)
        } else {
            Self::from_u32(value as u32)
        }
    }

    /// `JSValue(EncodeAsDouble, d)`: always encodes as a double, even when the
    /// value is integral. Fails for an impure NaN instead of asserting.
    pub const fn encode_double(value: f64) -> Result<Self, ImpureNaN> {
        if is_impure_nan(value) {
            return Err(ImpureNaN {
                bits: value.to_bits(),
            });
        }
        Ok(Self::encode_finite(value))
    }

    /// `JSValue(double)` and `jsNumber(double)`: int32 when the conversion is
    /// exact (never for `-0.0`), otherwise a double.
    pub const fn from_number(value: f64) -> Result<Self, ImpureNaN> {
        match try_convert_to_strict_int32(value) {
            Some(int) => Ok(Self::from_i32(int)),
            None => Self::encode_double(value),
        }
    }

    /// [`Self::from_number`] after [`purify_nan`], which cannot fail.
    #[must_use]
    pub const fn from_number_purified(value: f64) -> Self {
        // Every NaN that `is_impure_nan` rejects is a NaN, so a purified value is always encodable.
        let value = purify_nan(value);
        match try_convert_to_strict_int32(value) {
            Some(int) => Self::from_i32(int),
            None => Self::encode_finite(value),
        }
    }

    /// `jsNaN()`.
    #[must_use]
    pub const fn nan() -> Self {
        Self::encode_finite(f64::from_bits(PNAN_BITS))
    }

    /// Wraps an address as a cell word after a structural check.
    ///
    /// The check is the one the encoding relies on: non-zero, no bits in the
    /// number tag range, and the low three bits clear (see
    /// [`MIN_CELL_ALIGNMENT`]). It cannot show that a live cell exists there.
    pub const fn from_cell_address(address: u64) -> Result<Self, CellAddressError> {
        match check_cell_address(address) {
            Ok(_) => Ok(Self(address)),
            Err(error) => Err(error),
        }
    }

    // Adds the offset without checking the NaN precondition. Callers pass finite or pure values.
    const fn encode_finite(value: f64) -> Self {
        Self(value.to_bits().wrapping_add(DOUBLE_ENCODE_OFFSET))
    }

    /// `isEmpty`.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == VALUE_EMPTY
    }

    /// Whether the word is [`VALUE_DELETED`].
    #[must_use]
    pub const fn is_deleted(self) -> bool {
        self.0 == VALUE_DELETED
    }

    /// `isUndefined`.
    #[must_use]
    pub const fn is_undefined(self) -> bool {
        self.0 == VALUE_UNDEFINED
    }

    /// `isNull`.
    #[must_use]
    pub const fn is_null(self) -> bool {
        self.0 == VALUE_NULL
    }

    /// `isUndefinedOrNull`.
    #[must_use]
    pub const fn is_undefined_or_null(self) -> bool {
        self.0 & !UNDEFINED_TAG == VALUE_NULL
    }

    /// `isTrue`.
    #[must_use]
    pub const fn is_true(self) -> bool {
        self.0 == VALUE_TRUE
    }

    /// `isFalse`.
    #[must_use]
    pub const fn is_false(self) -> bool {
        self.0 == VALUE_FALSE
    }

    /// `isBoolean`.
    #[must_use]
    pub const fn is_boolean(self) -> bool {
        self.0 & !1 == VALUE_FALSE
    }

    /// `isNumber`: any of the top 15 bits set.
    #[must_use]
    pub const fn is_number(self) -> bool {
        self.0 & NUMBER_TAG != 0
    }

    /// `isInt32`: all of the top 15 bits set. Like the C++ test, this does not
    /// look at bits 32 to 48; see [`Self::is_well_formed`].
    #[must_use]
    pub const fn is_int32(self) -> bool {
        self.0 & NUMBER_TAG == NUMBER_TAG
    }

    /// `isDouble`.
    #[must_use]
    pub const fn is_double(self) -> bool {
        self.is_number() && !self.is_int32()
    }

    /// `isUInt32`.
    #[must_use]
    pub const fn is_uint32(self) -> bool {
        self.is_int32() && (self.0 as i32) >= 0
    }

    /// `isCell`: the mask test alone. True for the empty and deleted words and
    /// for misaligned patterns too. See [`Self::cell_address`].
    #[must_use]
    pub const fn is_cell(self) -> bool {
        self.0 & NOT_CELL_MASK == 0
    }

    /// The boxed native callee test: `x & NativeCalleeMask == NativeCalleeTag`.
    ///
    /// Such a word is not a cell, a number or a defined immediate.
    #[must_use]
    pub const fn is_native_callee(self) -> bool {
        self.0 & NATIVE_CALLEE_MASK == NATIVE_CALLEE_TAG
    }

    /// The address of a cell word, when the word passes the structural test of
    /// [`Self::from_cell_address`]. The address is returned as an integer and
    /// is never turned into a pointer here.
    #[must_use]
    pub const fn cell_address(self) -> Option<NonZeroU64> {
        match check_cell_address(self.0) {
            Ok(address) => Some(address),
            Err(_) => None,
        }
    }

    /// Classifies the word with the same predicates as the methods above.
    #[must_use]
    pub const fn kind(self) -> Kind {
        if self.is_int32() {
            return Kind::Int32;
        }
        if self.is_number() {
            return Kind::Double;
        }
        match self.0 {
            VALUE_EMPTY => return Kind::Empty,
            VALUE_DELETED => return Kind::Deleted,
            VALUE_NULL => return Kind::Null,
            VALUE_UNDEFINED => return Kind::Undefined,
            VALUE_FALSE => return Kind::False,
            VALUE_TRUE => return Kind::True,
            _ => {}
        }
        if self.is_native_callee() {
            Kind::NativeCallee
        } else if self.is_cell() {
            Kind::Cell
        } else {
            Kind::Unassigned
        }
    }

    /// Whether the word is one that the C++ constructors can produce or a
    /// cell-shaped word that could be a real address.
    ///
    /// Stricter than the predicates: an int32 must have bits 32 to 47 clear,
    /// a cell must pass [`Self::cell_address`], and unassigned patterns are
    /// rejected. Use this on words that come from outside the engine.
    #[must_use]
    pub const fn is_well_formed(self) -> bool {
        match self.kind() {
            Kind::Int32 => self.0 >> 32 == NUMBER_TAG >> 32,
            Kind::Cell => self.cell_address().is_some(),
            Kind::Unassigned => false,
            _ => true,
        }
    }

    /// `asBoolean`, or `None` when the word is not a boolean.
    #[must_use]
    pub const fn as_bool(self) -> Option<bool> {
        if self.is_boolean() {
            Some(self.0 == VALUE_TRUE)
        } else {
            None
        }
    }

    /// `asInt32`, or `None` when the word is not an int32.
    #[must_use]
    pub const fn as_i32(self) -> Option<i32> {
        if self.is_int32() {
            Some(self.0 as i32)
        } else {
            None
        }
    }

    /// `asUInt32`, or `None` when the word is not a non-negative int32.
    #[must_use]
    pub const fn as_u32(self) -> Option<u32> {
        if self.is_uint32() {
            Some(self.0 as u32)
        } else {
            None
        }
    }

    /// `asInt32ForArithmetic`: a boolean reads as 0 or 1, otherwise `asInt32`.
    #[must_use]
    pub const fn as_i32_for_arithmetic(self) -> Option<i32> {
        match self.as_bool() {
            Some(flag) => Some(flag as i32),
            None => self.as_i32(),
        }
    }

    /// `asDouble`, or `None` when the word is not an encoded double.
    #[must_use]
    pub const fn as_double(self) -> Option<f64> {
        if self.is_double() {
            Some(f64::from_bits(self.0.wrapping_sub(DOUBLE_ENCODE_OFFSET)))
        } else {
            None
        }
    }

    /// `asNumber`, or `None` when the word is not a number.
    #[must_use]
    pub const fn as_number(self) -> Option<f64> {
        match self.as_i32() {
            Some(int) => Some(int as f64),
            None => self.as_double(),
        }
    }

    /// `isAnyInt` and `asAnyInt` together: an int32, or a double that is an
    /// exact signed 52-bit integer.
    #[must_use]
    pub const fn as_any_int(self) -> Option<i64> {
        match self.as_i32() {
            Some(int) => Some(int as i64),
            None => match self.as_double() {
                Some(double) => try_convert_to_int52(double),
                None => None,
            },
        }
    }

    /// `isAnyInt`.
    #[must_use]
    pub const fn is_any_int(self) -> bool {
        self.as_any_int().is_some()
    }

    /// `isInt32AsAnyInt` and `asInt32AsAnyInt` together.
    #[must_use]
    pub const fn as_i32_as_any_int(self) -> Option<i32> {
        match self.as_any_int() {
            Some(int) if int >= i32::MIN as i64 && int <= i32::MAX as i64 => Some(int as i32),
            _ => None,
        }
    }

    /// `isUInt32AsAnyInt` and `asUInt32AsAnyInt` together.
    #[must_use]
    pub const fn as_u32_as_any_int(self) -> Option<u32> {
        match self.as_any_int() {
            Some(int) if int >= 0 && int <= u32::MAX as i64 => Some(int as u32),
            _ => None,
        }
    }

    /// `getUInt32`: a non-negative int32, or a double with an exact `uint32`
    /// value. As in C++, a double `-0.0` yields `0` because `0 == -0.0`.
    #[must_use]
    pub const fn get_u32(self) -> Option<u32> {
        if let Some(int) = self.as_i32() {
            return if int >= 0 { Some(int as u32) } else { None };
        }
        match self.as_double() {
            Some(double) if double >= 0.0 && double < 4_294_967_296.0 => {
                let int = double as u32;
                if int as f64 == double {
                    Some(int)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// `tryGetAsInt32`: an int32, or a number with an exact `int32` value. As in
    /// C++, `-0.0` yields `0`.
    #[must_use]
    pub const fn try_get_as_i32(self) -> Option<i32> {
        if let Some(int) = self.as_i32() {
            return Some(int);
        }
        match self.as_double() {
            Some(double) if double >= -2_147_483_648.0 && double <= 2_147_483_647.0 => {
                let int = double as i32;
                if int as f64 == double {
                    Some(int)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

const fn check_cell_address(address: u64) -> Result<NonZeroU64, CellAddressError> {
    if address & NUMBER_TAG != 0 {
        return Err(CellAddressError::NumberBits);
    }
    if address & (MIN_CELL_ALIGNMENT - 1) != 0 {
        return Err(CellAddressError::Misaligned);
    }
    match NonZeroU64::new(address) {
        Some(address) => Ok(address),
        None => Err(CellAddressError::Zero),
    }
}

#[cfg(test)]
mod tests;
