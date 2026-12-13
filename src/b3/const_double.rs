// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/b3/B3ConstDoubleValue.cpp (Copyright (C) 2015-2016
// Apple Inc.), with Math::fMin/fMax/truncDouble/purifyNaN from
// runtime/MathCommon.{h,cpp} and runtime/PureNaN.h.
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Typed constant folding for B3 `ConstDouble` scalar values.
//!
//! These are the `ConstDoubleValue::*Constant` member functions of the
//! pinned `b3/B3ConstDoubleValue.cpp`. The receiver is the constant, the
//! `Proc`-allocated result becomes the returned `ConstDouble`, and a
//! declined fold (operand is not a double constant) returns `None`. Notably
//! absent from the pinned source, and therefore refused here: division by
//! zero is *not* chilled for doubles (IEEE semantics apply), and there are
//! no `modConstant` NaN guards either — `fmod` semantics apply directly.

use super::float_common::{f_max, f_min, purify_nan};

/// A folded B3 double constant (`ConstDoubleValue`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstDouble {
    value: f64,
}

impl ConstDouble {
    /// Wrap a raw `double` as a `ConstDouble`, like constructing a
    /// `ConstDoubleValue`.
    pub const fn new(value: f64) -> Self {
        Self { value }
    }

    /// The folded payload, like `Value::asDouble()`.
    pub const fn value(self) -> f64 {
        self.value
    }

    /// `Neg` fold, like `-m_value`.
    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Self {
        Self::new(-self.value)
    }

    /// `Add` fold with a raw `int32_t`, like `addConstant(proc, int32_t)`.
    pub fn add_i32(self, other: i32) -> Self {
        Self::new(self.value + f64::from(other))
    }

    /// `Add` fold against another `ConstDouble`, or `None` when `other` is
    /// not a double constant.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(self.value + other.value))
    }

    /// `Sub` fold.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(self.value - other.value))
    }

    /// `Mul` fold.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(self.value * other.value))
    }

    /// `Div` fold. Unlike the integer chilled division, double division
    /// keeps IEEE semantics: `x / 0` is ±Infinity/NaN, `0 / 0` is NaN.
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(self.value / other.value))
    }

    /// `Mod` fold: `fmod(m_value, other)`, IEEE remainder semantics (NaN when
    /// either operand is NaN or the divisor is zero with finite dividend).
    #[allow(clippy::should_implement_trait)]
    pub fn rem(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(self.value % other.value))
    }

    /// `FMin` fold: `Math::fMin` (NaN propagates as `a + b`, mixed-sign zero
    /// yields -0).
    pub fn f_min(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(f_min(self.value, other.value)))
    }

    /// `FMax` fold: `Math::fMax` (NaN propagates as `a + b`, mixed-sign zero
    /// yields +0).
    pub fn f_max(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(f_max(self.value, other.value)))
    }

    /// Bitwise folds over the IEEE-754 bit patterns.
    pub fn bit_and(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(f64::from_bits(self.value.to_bits() & other.value.to_bits())))
    }

    pub fn bit_or(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(f64::from_bits(self.value.to_bits() | other.value.to_bits())))
    }

    pub fn bit_xor(self, other: Option<ConstDouble>) -> Option<Self> {
        other.map(|other| Self::new(f64::from_bits(self.value.to_bits() ^ other.value.to_bits())))
    }

    /// Bitwise cast to an integer payload (`std::bit_cast<int64_t>(m_value)`).
    pub fn bitwise_cast_i64(self) -> i64 {
        self.value.to_bits() as i64
    }

    /// Double-to-float fold (`static_cast<float>(m_value)`). Refused for
    /// values that are not exactly representable as a float, matching the
    /// refusal policy of this port; finite values that round are folded.
    pub fn double_to_float(self) -> Option<super::ConstFloat> {
        let narrowed = self.value as f32;
        if narrowed.is_infinite() && self.value.is_finite() {
            return None;
        }
        Some(super::ConstFloat::new(narrowed))
    }

    /// `Abs` fold (`std::abs`).
    pub fn abs(self) -> Self {
        Self::new(self.value.abs())
    }

    /// `Ceil` fold (`ceil`).
    pub fn ceil(self) -> Self {
        Self::new(self.value.ceil())
    }

    /// `Floor` fold (`floor`).
    pub fn floor(self) -> Self {
        Self::new(self.value.floor())
    }

    /// `FTrunc` fold (`Math::truncDouble` = `std::trunc`).
    pub fn trunc(self) -> Self {
        Self::new(self.value.trunc())
    }

    /// `SquareRoot` fold (`sqrt`): negative inputs yield NaN per IEEE.
    pub fn sqrt(self) -> Self {
        Self::new(self.value.sqrt())
    }

    /// `PurifyNaN` fold: any NaN becomes the pure NaN `0x7ff8000000000000`.
    pub fn purify_nan(self) -> Self {
        Self::new(purify_nan(self.value))
    }

    /// Ordered comparison folds. With NaN operands these all yield `false`
    /// (or `true` for `not_equal`), exactly as IEEE comparisons behave.
    pub fn equal(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value == other.value)
    }

    pub fn not_equal(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value != other.value)
    }

    pub fn less_than(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value < other.value)
    }

    pub fn greater_than(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value > other.value)
    }

    pub fn less_equal(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value <= other.value)
    }

    pub fn greater_equal(self, other: Option<ConstDouble>) -> Option<bool> {
        other.map(|other| self.value >= other.value)
    }

    /// `equalOrUnorderedConstant`: a NaN receiver is always true; otherwise
    /// true when either operand is NaN or the values are equal.
    pub fn equal_or_unordered(self, other: Option<ConstDouble>) -> Option<bool> {
        if self.value.is_nan() {
            return Some(true);
        }
        other.map(|other| {
            let other_value = other.value;
            self.value.is_nan() || other_value.is_nan() || self.value == other_value
        })
    }
}
