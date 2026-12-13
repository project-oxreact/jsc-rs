// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/runtime/PureNaN.h    (Copyright (C) 2014 Apple Inc.)
//   Source/JavaScriptCore/runtime/MathCommon.h (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/runtime/MathCommon.cpp (Copyright (C) 2015-2016 Apple Inc.)
// See src/b3/WEBKIT-LICENSES for the complete original notices.

//! Floating-point helpers shared by the double and float folds.

/// `PNaNAsBits` from `runtime/PureNaN.h`: the canonical pure quiet NaN.
pub const P_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;

/// The canonical pure double NaN (`PNaN` in `PureNaN.h`).
pub const P_NAN: f64 = f64::from_bits(P_NAN_BITS);

/// `purifyNaN` from `runtime/PureNaN.h`: any NaN becomes the pure NaN, other
/// values pass through unchanged.
pub fn purify_nan(value: f64) -> f64 {
    // `value != value` in the pinned `PureNaN.h`; `is_nan` is the same test.
    if value.is_nan() { P_NAN } else { value }
}

/// Float NaN purification: `static_cast<float>(purifyNaN(m_value))` in
/// `B3ConstFloatValue.cpp`, where the double pure NaN narrows to the float
/// quiet NaN `0x7fc00000`.
pub fn purify_nan_f32(value: f32) -> f32 {
    if value.is_nan() {
        f32::from_bits(0x7fc0_0000)
    } else {
        value
    }
}

/// `Math::fMax` from `runtime/MathCommon.h`: NaN in either operand yields
/// `a + b` (a NaN); opposite-signed zeros yield positive zero; otherwise
/// the larger operand.
pub fn f_max<T: FloatOps>(a: T, b: T) -> T {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == T::zero() && b == T::zero() && a.is_sign_negative() != b.is_sign_negative() {
        return T::zero();
    }
    if a < b { b } else { a }
}

/// `Math::fMin` from `runtime/MathCommon.h`: NaN in either operand yields
/// `a + b`; opposite-signed zeros yield negative zero; otherwise the smaller
/// operand.
pub fn f_min<T: FloatOps>(a: T, b: T) -> T {
    if a.is_nan() || b.is_nan() {
        return a + b;
    }
    if a == T::zero() && b == T::zero() && a.is_sign_negative() != b.is_sign_negative() {
        return -T::zero();
    }
    if a < b { a } else { b }
}

/// The float operations the B3 float folds are templated over.
pub trait FloatOps:
    Copy
    + PartialEq
    + PartialOrd
    + core::ops::Add<Output = Self>
    + core::ops::Sub<Output = Self>
    + core::ops::Mul<Output = Self>
    + core::ops::Div<Output = Self>
    + core::ops::Neg<Output = Self>
{
    fn zero() -> Self;
    fn is_nan(self) -> bool;
    fn is_sign_negative(self) -> bool;
}

impl FloatOps for f64 {
    fn zero() -> Self {
        0.0
    }
    fn is_nan(self) -> bool {
        f64::is_nan(self)
    }
    fn is_sign_negative(self) -> bool {
        f64::is_sign_negative(self)
    }
}

impl FloatOps for f32 {
    fn zero() -> Self {
        0.0
    }
    fn is_nan(self) -> bool {
        f32::is_nan(self)
    }
    fn is_sign_negative(self) -> bool {
        f32::is_sign_negative(self)
    }
}
