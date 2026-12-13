// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/b3/B3Const64Value.cpp (historically B3Int64Value.cpp),
// Copyright (C) 2015-2021 Apple Inc. See src/b3/WEBKIT-LICENSES for the complete
// original notice.

//! Typed constant folding for B3 `Const64` scalar values.
//!
//! In the pinned C++ these are the `Const64Value::*Constant` member
//! functions. Differences from the 32-bit variant are exactly the ones the
//! pinned source has: `addConstant(proc, int32_t)` widens the raw operand,
//! shifts take an `int32_t` count masked with 63, and the high-word
//! products use 128-bit intermediates.

use super::common::{chill_div, chill_mod, chill_udiv, chill_umod, rotate_left, rotate_right};

/// A folded B3 64-bit integer constant (`Const64Value`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Const64 {
    value: i64,
}

impl Const64 {
    /// Wrap a raw 64-bit pattern as a `Const64`.
    pub const fn new(value: i64) -> Self {
        Self { value }
    }

    /// The folded payload, like `Value::asInt64()`.
    pub const fn value(self) -> i64 {
        self.value
    }

    /// `Neg` fold: wraps (two's complement), like `-m_value`.
    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Self {
        Self::new(self.value.wrapping_neg())
    }

    /// `Add` fold with a raw `int32_t` (sign-extended), like
    /// `addConstant(proc, int32_t)`.
    pub fn add_i32(self, other: i32) -> Self {
        Self::new(self.value.wrapping_add(i64::from(other)))
    }

    /// `Add` fold against another `Const64`, or `None` when `other` is not a
    /// 64-bit constant.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_add(other.value)))
    }

    /// `Sub` fold, wrapping.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_sub(other.value)))
    }

    /// `Mul` fold, wrapping.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_mul(other.value)))
    }

    /// Signed high word of the product using a 128-bit intermediate, like
    /// `int64_t(Int128(a) * Int128(b) >> 64)`.
    pub fn mul_high(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| {
            let product = i128::from(self.value) * i128::from(other.value);
            Self::new((product >> 64) as i64)
        })
    }

    /// Unsigned high word of the product using a 128-bit intermediate, like
    /// `int64_t(UInt128(uint64_t(a)) * UInt128(uint64_t(b)) >> 64)`.
    pub fn u_mul_high(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| {
            let product = u128::from(self.value as u64) * u128::from(other.value as u64);
            Self::new((product >> 64) as u64 as i64)
        })
    }

    /// `CheckAdd` fold: `None` on signed overflow.
    pub fn checked_add(self, other: Option<Const64>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_add(other.value))
            .map(Self::new)
    }

    /// `CheckSub` fold: `None` on signed overflow.
    pub fn checked_sub(self, other: Option<Const64>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_sub(other.value))
            .map(Self::new)
    }

    /// `CheckMul` fold: `None` on signed overflow.
    pub fn checked_mul(self, other: Option<Const64>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_mul(other.value))
            .map(Self::new)
    }

    /// `CheckNeg` fold: `None` for `INT64_MIN`, otherwise the `Neg` fold.
    pub fn checked_neg(self) -> Option<Self> {
        if self.value == i64::MIN {
            None
        } else {
            Some(self.neg())
        }
    }

    /// Chilled signed division fold (`chillDiv`).
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(chill_div(self.value, other.value)))
    }

    /// Chilled unsigned division fold (`chillUDiv`).
    pub fn u_div(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(chill_udiv(self.value, other.value)))
    }

    /// Chilled signed remainder fold (`chillMod`).
    #[allow(clippy::should_implement_trait)]
    pub fn rem(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(chill_mod(self.value, other.value)))
    }

    /// Chilled unsigned remainder fold (`chillUMod`).
    pub fn u_rem(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(chill_umod(self.value, other.value)))
    }

    /// Bitwise folds.
    pub fn bit_and(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value & other.value))
    }

    pub fn bit_or(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value | other.value))
    }

    pub fn bit_xor(self, other: Option<Const64>) -> Option<Self> {
        other.map(|other| Self::new(self.value ^ other.value))
    }

    /// `Shl` fold: the `int32_t` count is masked with 63.
    #[allow(clippy::should_implement_trait)]
    pub fn shl(self, shift: Option<i32>) -> Option<Self> {
        shift.map(|shift| Self::new(self.value.wrapping_shl((shift & 63) as u32)))
    }

    /// `SShr` fold (arithmetic shift right), count masked with 63.
    pub fn s_shr(self, shift: Option<i32>) -> Option<Self> {
        shift.map(|shift| Self::new(self.value.wrapping_shr((shift & 63) as u32)))
    }

    /// `ZShr` fold (logical shift right on the unsigned bit pattern), count
    /// masked with 63.
    pub fn z_shr(self, shift: Option<i32>) -> Option<Self> {
        shift.map(|shift| Self::new((self.value as u64).wrapping_shr((shift & 63) as u32) as i64))
    }

    /// Rotate-right fold (`rotateRight`), count masked with 63.
    pub fn rot_r(self, shift: Option<i32>) -> Option<Self> {
        shift.map(|shift| Self::new(rotate_right(self.value, shift)))
    }

    /// Rotate-left fold (`rotateLeft`), count masked with 63.
    pub fn rot_l(self, shift: Option<i32>) -> Option<Self> {
        shift.map(|shift| Self::new(rotate_left(self.value, shift)))
    }

    /// Bitwise cast to a double payload (`std::bit_cast<double>(m_value)`).
    pub fn bitwise_cast_f64(self) -> f64 {
        f64::from_bits(self.value as u64)
    }

    /// Int64-to-double fold.
    pub fn i_to_d(self) -> f64 {
        self.value as f64
    }

    /// Int64-to-float fold.
    pub fn i_to_f(self) -> f32 {
        self.value as f32
    }

    /// Comparison folds returning a tri-state, with the same boundary
    /// shortcuts as the 32-bit variant.
    pub fn equal(self, other: Option<Const64>) -> Option<bool> {
        other.map(|other| self.value == other.value)
    }

    pub fn not_equal(self, other: Option<Const64>) -> Option<bool> {
        other.map(|other| self.value != other.value)
    }

    pub fn less_than(self, other: Option<Const64>) -> Option<bool> {
        // INT64_MAX < x is always false.
        if self.value == i64::MAX {
            return Some(false);
        }
        other.map(|other| self.value < other.value)
    }

    pub fn greater_than(self, other: Option<Const64>) -> Option<bool> {
        // INT64_MIN > x is always false.
        if self.value == i64::MIN {
            return Some(false);
        }
        other.map(|other| self.value > other.value)
    }

    pub fn less_equal(self, other: Option<Const64>) -> Option<bool> {
        // INT64_MIN <= x is always true.
        if self.value == i64::MIN {
            return Some(true);
        }
        other.map(|other| self.value <= other.value)
    }

    pub fn greater_equal(self, other: Option<Const64>) -> Option<bool> {
        // INT64_MAX >= x is always true.
        if self.value == i64::MAX {
            return Some(true);
        }
        other.map(|other| self.value >= other.value)
    }

    /// Unsigned comparisons compare the `uint64_t` bit patterns.
    pub fn above(self, other: Option<Const64>) -> Option<bool> {
        // UINT64_MIN(0) > x is always false.
        if self.value as u64 == u64::MIN {
            return Some(false);
        }
        other.map(|other| (self.value as u64) > (other.value as u64))
    }

    pub fn below(self, other: Option<Const64>) -> Option<bool> {
        // UINT64_MAX < x is always false.
        if self.value as u64 == u64::MAX {
            return Some(false);
        }
        other.map(|other| (self.value as u64) < (other.value as u64))
    }

    pub fn above_equal(self, other: Option<Const64>) -> Option<bool> {
        // UINT64_MAX >= x is always true.
        if self.value as u64 == u64::MAX {
            return Some(true);
        }
        other.map(|other| (self.value as u64) >= (other.value as u64))
    }

    pub fn below_equal(self, other: Option<Const64>) -> Option<bool> {
        // UINT64_MIN(0) <= x is always true.
        if self.value as u64 == u64::MIN {
            return Some(true);
        }
        other.map(|other| (self.value as u64) <= (other.value as u64))
    }
}
