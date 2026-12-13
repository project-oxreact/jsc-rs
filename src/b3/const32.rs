// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/b3/B3Const32Value.cpp (historically B3Int32Value.cpp),
// Copyright (C) 2015-2021 Apple Inc. See src/b3/WEBKIT-LICENSES for the complete
// original notice.

//! Typed constant folding for B3 `Const32` scalar values.
//!
//! In the pinned C++ these are the `Const32Value::*Constant` member
//! functions. Here the constant is the receiver, the `Proc`-allocated result
//! becomes the returned `Const32`, and a declined fold (non-constant or
//! overflowed operand) returns `None`.

use super::common::{chill_div, chill_mod, chill_udiv, chill_umod, rotate_left, rotate_right};

/// A folded B3 32-bit integer constant (`Const32Value`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Const32 {
    value: i32,
}

impl Const32 {
    /// Wrap a raw 32-bit pattern as a `Const32`, like constructing a
    /// `Const32Value`.
    pub const fn new(value: i32) -> Self {
        Self { value }
    }

    /// The folded payload, like `Value::asInt32()`.
    pub const fn value(self) -> i32 {
        self.value
    }

    /// `Neg` fold: wraps (two's complement), like `-m_value`.
    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Self {
        Self::new(self.value.wrapping_neg())
    }

    /// `Add` fold with a raw `int32_t`, like `addConstant(proc, int32_t)`.
    pub fn add_i32(self, other: i32) -> Self {
        Self::new(self.value.wrapping_add(other))
    }

    /// `Add` fold against another `Const32`, or `None` when `other` is not a
    /// 32-bit constant.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_add(other.value)))
    }

    /// `Sub` fold, wrapping.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_sub(other.value)))
    }

    /// `Mul` fold, wrapping.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_mul(other.value)))
    }

    /// Signed high word of the product: `int32_t(int64_t(a) * int64_t(b) >> 32)`.
    pub fn mul_high(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| {
            let product = i64::from(self.value) * i64::from(other.value);
            Self::new((product >> 32) as i32)
        })
    }

    /// Unsigned high word of the product:
    /// `int32_t(uint64_t(uint32_t(a)) * uint64_t(uint32_t(b)) >> 32)`.
    pub fn u_mul_high(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| {
            let product = u64::from(self.value as u32) * u64::from(other.value as u32);
            Self::new((product >> 32) as u32 as i32)
        })
    }

    /// `CheckAdd` fold: `None` on signed overflow, like
    /// `CheckedInt32::hasOverflowed`.
    pub fn checked_add(self, other: Option<Const32>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_add(other.value))
            .map(Self::new)
    }

    /// `CheckSub` fold: `None` on signed overflow.
    pub fn checked_sub(self, other: Option<Const32>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_sub(other.value))
            .map(Self::new)
    }

    /// `CheckMul` fold: `None` on signed overflow.
    pub fn checked_mul(self, other: Option<Const32>) -> Option<Self> {
        other
            .and_then(|other| self.value.checked_mul(other.value))
            .map(Self::new)
    }

    /// `CheckNeg` fold: `None` for `INT32_MIN`, otherwise the `Neg` fold.
    pub fn checked_neg(self) -> Option<Self> {
        if self.value == i32::MIN {
            None
        } else {
            Some(self.neg())
        }
    }

    /// Chilled signed division fold (`chillDiv`).
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(chill_div(self.value, other.value)))
    }

    /// Chilled unsigned division fold (`chillUDiv`).
    pub fn u_div(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(chill_udiv(self.value, other.value)))
    }

    /// Chilled signed remainder fold (`chillMod`).
    #[allow(clippy::should_implement_trait)]
    pub fn rem(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(chill_mod(self.value, other.value)))
    }

    /// Chilled unsigned remainder fold (`chillUMod`).
    pub fn u_rem(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(chill_umod(self.value, other.value)))
    }

    /// Bitwise folds.
    pub fn bit_and(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value & other.value))
    }

    pub fn bit_or(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value | other.value))
    }

    pub fn bit_xor(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value ^ other.value))
    }

    /// `Shl` fold: the shift count is masked with 31, like
    /// `m_value << (other & 31)`.
    #[allow(clippy::should_implement_trait)]
    pub fn shl(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_shl((other.value & 31) as u32)))
    }

    /// `SShr` fold (arithmetic shift right), count masked with 31.
    pub fn s_shr(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(self.value.wrapping_shr((other.value & 31) as u32)))
    }

    /// `ZShr` fold (logical shift right on the unsigned bit pattern), count
    /// masked with 31.
    pub fn z_shr(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| {
            Self::new((self.value as u32).wrapping_shr((other.value & 31) as u32) as i32)
        })
    }

    /// Rotate-right fold (`rotateRight`), count masked with 31.
    pub fn rot_r(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(rotate_right(self.value, other.value)))
    }

    /// Rotate-left fold (`rotateLeft`), count masked with 31.
    pub fn rot_l(self, other: Option<Const32>) -> Option<Self> {
        other.map(|other| Self::new(rotate_left(self.value, other.value)))
    }

    /// Bitwise cast to a float payload (`std::bit_cast<float>(m_value)`).
    pub fn bitwise_cast_f32(self) -> f32 {
        f32::from_bits(self.value as u32)
    }

    /// Int32-to-double fold.
    pub fn i_to_d(self) -> f64 {
        f64::from(self.value)
    }

    /// Int32-to-float fold.
    pub fn i_to_f(self) -> f32 {
        self.value as f32
    }

    /// Comparison folds returning a tri-state. The boundary shortcuts
    /// (`INT32_MAX < x` is false, etc.) come before the operand check, so a
    /// non-constant operand still yields `Some` at a boundary.
    pub fn equal(self, other: Option<Const32>) -> Option<bool> {
        other.map(|other| self.value == other.value)
    }

    pub fn not_equal(self, other: Option<Const32>) -> Option<bool> {
        other.map(|other| self.value != other.value)
    }

    pub fn less_than(self, other: Option<Const32>) -> Option<bool> {
        // INT32_MAX < x is always false.
        if self.value == i32::MAX {
            return Some(false);
        }
        other.map(|other| self.value < other.value)
    }

    pub fn greater_than(self, other: Option<Const32>) -> Option<bool> {
        // INT32_MIN > x is always false.
        if self.value == i32::MIN {
            return Some(false);
        }
        other.map(|other| self.value > other.value)
    }

    pub fn less_equal(self, other: Option<Const32>) -> Option<bool> {
        // INT32_MIN <= x is always true.
        if self.value == i32::MIN {
            return Some(true);
        }
        other.map(|other| self.value <= other.value)
    }

    pub fn greater_equal(self, other: Option<Const32>) -> Option<bool> {
        // INT32_MAX >= x is always true.
        if self.value == i32::MAX {
            return Some(true);
        }
        other.map(|other| self.value >= other.value)
    }

    /// Unsigned comparisons compare the `uint32_t` bit patterns.
    pub fn above(self, other: Option<Const32>) -> Option<bool> {
        // UINT32_MIN(0) > x is always false.
        if self.value as u32 == u32::MIN {
            return Some(false);
        }
        other.map(|other| (self.value as u32) > (other.value as u32))
    }

    pub fn below(self, other: Option<Const32>) -> Option<bool> {
        // UINT32_MAX < x is always false.
        if self.value as u32 == u32::MAX {
            return Some(false);
        }
        other.map(|other| (self.value as u32) < (other.value as u32))
    }

    pub fn above_equal(self, other: Option<Const32>) -> Option<bool> {
        // UINT32_MAX >= x is always true.
        if self.value as u32 == u32::MAX {
            return Some(true);
        }
        other.map(|other| (self.value as u32) >= (other.value as u32))
    }

    pub fn below_equal(self, other: Option<Const32>) -> Option<bool> {
        // UINT32_MIN(0) <= x is always true.
        if self.value as u32 == u32::MIN {
            return Some(true);
        }
        other.map(|other| (self.value as u32) <= (other.value as u32))
    }
}
