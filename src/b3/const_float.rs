// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/b3/B3ConstFloatValue.cpp (Copyright (C) 2015-2016
// Apple Inc.), with Math::fMin/fMax/truncFloat/purifyNaN from
// runtime/MathCommon.{h,cpp} and runtime/PureNaN.h.
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Typed constant folding for B3 `ConstFloat` scalar values.
//!
//! These are the `ConstFloatValue::*Constant` member functions of the pinned
//! `b3/B3ConstFloatValue.cpp`. Same contract as the double folds: the
//! receiver is the constant, a non-float operand declines with `None`.
//! Note the pinned float source has no `modConstant` — float remainder is
//! refused here rather than invented.

use super::float_common::{f_max, f_min, purify_nan_f32};

/// A folded B3 float constant (`ConstFloatValue`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstFloat {
    value: f32,
}

impl ConstFloat {
    /// Wrap a raw `float` as a `ConstFloat`.
    pub const fn new(value: f32) -> Self {
        Self { value }
    }

    /// The folded payload, like `Value::asFloat()`.
    pub const fn value(self) -> f32 {
        self.value
    }

    /// `Neg` fold.
    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Self {
        Self::new(-self.value)
    }

    /// `Add` fold with a raw `int32_t`, like `addConstant(proc, int32_t)`.
    pub fn add_i32(self, other: i32) -> Self {
        Self::new(self.value + other as f32)
    }

    /// `Add` fold against another `ConstFloat`, or `None` when `other` is
    /// not a float constant.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(self.value + other.value))
    }

    /// `Sub` fold.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(self.value - other.value))
    }

    /// `Mul` fold.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(self.value * other.value))
    }

    /// `Div` fold, IEEE semantics (`x / 0` is ±Infinity/NaN).
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(self.value / other.value))
    }

    /// `FMin` fold: `Math::fMin` over floats.
    pub fn f_min(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(f_min(self.value, other.value)))
    }

    /// `FMax` fold: `Math::fMax` over floats.
    pub fn f_max(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(f_max(self.value, other.value)))
    }

    /// Bitwise folds over the IEEE-754 bit patterns.
    pub fn bit_and(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(f32::from_bits(self.value.to_bits() & other.value.to_bits())))
    }

    pub fn bit_or(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(f32::from_bits(self.value.to_bits() | other.value.to_bits())))
    }

    pub fn bit_xor(self, other: Option<ConstFloat>) -> Option<Self> {
        other.map(|other| Self::new(f32::from_bits(self.value.to_bits() ^ other.value.to_bits())))
    }

    /// Bitwise cast to an integer payload (`std::bit_cast<int32_t>(m_value)`).
    pub fn bitwise_cast_i32(self) -> i32 {
        self.value.to_bits() as i32
    }

    /// Float-to-double fold (`static_cast<double>(m_value)`): exact for every
    /// finite and non-finite float, always succeeds.
    pub fn float_to_double(self) -> super::ConstDouble {
        super::ConstDouble::new(f64::from(self.value))
    }

    /// `Abs` fold (`static_cast<float>(std::abs(m_value))`).
    pub fn abs(self) -> Self {
        Self::new(self.value.abs())
    }

    /// `Ceil` fold (`ceilf`).
    pub fn ceil(self) -> Self {
        Self::new(self.value.ceil())
    }

    /// `Floor` fold (`floorf`).
    pub fn floor(self) -> Self {
        Self::new(self.value.floor())
    }

    /// `FTrunc` fold (`Math::truncFloat` = `std::trunc`).
    pub fn trunc(self) -> Self {
        Self::new(self.value.trunc())
    }

    /// `SquareRoot` fold (`static_cast<float>(sqrt(m_value))`): negative
    /// inputs yield NaN per IEEE.
    pub fn sqrt(self) -> Self {
        Self::new((self.value as f64).sqrt() as f32)
    }

    /// `PurifyNaN` fold: any NaN becomes the float quiet NaN `0x7fc00000`.
    pub fn purify_nan(self) -> Self {
        Self::new(purify_nan_f32(self.value))
    }

    /// Ordered comparison folds; NaN operands make them all false (or true
    /// for `not_equal`).
    pub fn equal(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value == other.value)
    }

    pub fn not_equal(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value != other.value)
    }

    pub fn less_than(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value < other.value)
    }

    pub fn greater_than(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value > other.value)
    }

    pub fn less_equal(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value <= other.value)
    }

    pub fn greater_equal(self, other: Option<ConstFloat>) -> Option<bool> {
        other.map(|other| self.value >= other.value)
    }

    /// `equalOrUnorderedConstant`: a NaN receiver is always true; otherwise
    /// true when either operand is NaN or the values are equal.
    pub fn equal_or_unordered(self, other: Option<ConstFloat>) -> Option<bool> {
        if self.value.is_nan() {
            return Some(true);
        }
        other.map(|other| {
            let other_value = other.value;
            self.value.is_nan() || other_value.is_nan() || self.value == other_value
        })
    }
}
