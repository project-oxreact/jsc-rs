// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/b3/B3Common.h (Copyright (C) 2015-2020 Apple Inc.).
// See src/b3/WEBKIT-LICENSES for the complete original notice.

//! Chilled division/remainder and rotate helpers from `b3/B3Common.h`.
//!
//! "Chilled" means the IEEE-754/UB corner cases are folded to defined values
//! instead of trapping: division by zero yields zero, and the one signed
//! overflow case (`MIN / -1`) yields `MIN` for division and zero for the
//! remainder. Unsigned variants reinterpret the bit patterns as unsigned.

/// Signed division with the B3 chill semantics: `x / 0` is `0`, and
/// `IntType::MIN / -1` is `IntType::MIN` (the one case where C++ signed
/// division would overflow).
pub fn chill_div<T: ChillInt>(numerator: T, denominator: T) -> T {
    if denominator.is_zero() {
        return T::zero();
    }
    if denominator.is_minus_one() && numerator.is_min() {
        return T::min_value();
    }
    numerator / denominator
}

/// Signed remainder with the B3 chill semantics: `x % 0` is `0`, and
/// `IntType::MIN % -1` is `0` (the case where C++ signed remainder would
/// overflow).
pub fn chill_mod<T: ChillInt>(numerator: T, denominator: T) -> T {
    if denominator.is_zero() {
        return T::zero();
    }
    if denominator.is_minus_one() && numerator.is_min() {
        return T::zero();
    }
    numerator % denominator
}

/// Unsigned division of the bit patterns with the B3 chill semantics:
/// `x / 0` is `0`.
pub fn chill_udiv<T: ChillInt>(numerator: T, denominator: T) -> T {
    let unsigned_denominator = denominator.to_unsigned();
    if unsigned_denominator == T::zero().to_unsigned() {
        return T::zero();
    }
    T::from_unsigned(numerator.to_unsigned() / unsigned_denominator)
}

/// Unsigned remainder of the bit patterns with the B3 chill semantics:
/// `x % 0` is `0`.
pub fn chill_umod<T: ChillInt>(numerator: T, denominator: T) -> T {
    let unsigned_denominator = denominator.to_unsigned();
    if unsigned_denominator == T::zero().to_unsigned() {
        return T::zero();
    }
    T::from_unsigned(numerator.to_unsigned() % unsigned_denominator)
}

/// Rotate right by `shift & (bits - 1)`, matching `rotateRight` in
/// `B3Common.h`.
pub fn rotate_right<T: ChillInt>(value: T, shift: i32) -> T {
    let bits = T::BITS as i32;
    let mask = bits - 1;
    let shift = shift & mask;
    T::from_unsigned(
        (value.to_unsigned() >> shift) | (value.to_unsigned() << ((bits - shift) & mask)),
    )
}

/// Rotate left by `shift & (bits - 1)`, matching `rotateLeft` in `B3Common.h`.
pub fn rotate_left<T: ChillInt>(value: T, shift: i32) -> T {
    let bits = T::BITS as i32;
    let mask = bits - 1;
    let shift = shift & mask;
    T::from_unsigned(
        (value.to_unsigned() << shift) | (value.to_unsigned() >> ((bits - shift) & mask)),
    )
}

/// Count leading zeros of `value`, returning 32/64 for zero (matching
/// `u32::leading_zeros` / hardware CLZ, which the B3 `Clz` opcode lowers to).
pub fn count_leading_zeros_i32(value: i32) -> i32 {
    (value as u32).leading_zeros() as i32
}

/// Count leading zeros of `value`, returning 64 for zero.
pub fn count_leading_zeros_i64(value: i64) -> i64 {
    (value as u64).leading_zeros() as i64
}

/// Count trailing zeros of `value`, returning 32/64 for zero (matching
/// `u32::trailing_zeros` / hardware CTZ).
pub fn count_trailing_zeros_i32(value: i32) -> i32 {
    (value as u32).trailing_zeros() as i32
}

/// Count trailing zeros of `value`, returning 64 for zero.
pub fn count_trailing_zeros_i64(value: i64) -> i64 {
    (value as u64).trailing_zeros() as i64
}

/// Count set bits of `value` (`std::popcount`).
pub fn popcount_i32(value: i32) -> i32 {
    (value as u32).count_ones() as i32
}

/// Count set bits of `value` (`std::popcount`).
pub fn popcount_i64(value: i64) -> i64 {
    (value as u64).count_ones() as i64
}

/// The integer types the chilled helpers are instantiated over in B3
/// (`int32_t` and `int64_t`).
pub trait ChillInt:
    Copy + Eq + core::ops::Div<Output = Self> + core::ops::Rem<Output = Self>
{
    type Unsigned: Copy
        + Eq
        + core::ops::BitOr<Output = Self::Unsigned>
        + core::ops::Div<Output = Self::Unsigned>
        + core::ops::Rem<Output = Self::Unsigned>
        + core::ops::Shl<i32, Output = Self::Unsigned>
        + core::ops::Shr<i32, Output = Self::Unsigned>;
    const BITS: u32;
    fn zero() -> Self;
    fn min_value() -> Self;
    fn is_zero(self) -> bool;
    fn is_minus_one(self) -> bool;
    fn is_min(self) -> bool;
    fn to_unsigned(self) -> Self::Unsigned;
    fn from_unsigned(value: Self::Unsigned) -> Self;
}

impl ChillInt for i32 {
    type Unsigned = u32;
    const BITS: u32 = 32;
    fn zero() -> Self {
        0
    }
    fn min_value() -> Self {
        i32::MIN
    }
    fn is_zero(self) -> bool {
        self == 0
    }
    fn is_minus_one(self) -> bool {
        self == -1
    }
    fn is_min(self) -> bool {
        self == i32::MIN
    }
    fn to_unsigned(self) -> u32 {
        self as u32
    }
    fn from_unsigned(value: u32) -> Self {
        value as i32
    }
}

impl ChillInt for i64 {
    type Unsigned = u64;
    const BITS: u32 = 64;
    fn zero() -> Self {
        0
    }
    fn min_value() -> Self {
        i64::MIN
    }
    fn is_zero(self) -> bool {
        self == 0
    }
    fn is_minus_one(self) -> bool {
        self == -1
    }
    fn is_min(self) -> bool {
        self == i64::MIN
    }
    fn to_unsigned(self) -> u64 {
        self as u64
    }
    fn from_unsigned(value: u64) -> Self {
        value as i64
    }
}
