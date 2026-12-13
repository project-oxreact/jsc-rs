// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITAddGenerator.cpp,JITSubGenerator.cpp,
//     JITMulGenerator.cpp,JITDivGenerator.cpp}
//   Source/JavaScriptCore/runtime/JSValue.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Int32 fast-path boundaries shared by Baseline guarded arithmetic.
//!
//! The tier stores an exact signed 32-bit integer as an Int32-tagged word and
//! promotes every other number (including `-0.0`) to a boxed double. These
//! helpers are the portable specification for the guard decisions and for the
//! JavaScript integer conversions used by the `Math` integer intrinsics.

pub(crate) use crate::values::try_convert_to_strict_int32;

/// Why a guarded Int32 arithmetic step could not stay in the fast path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Int32GuardMiss {
    /// The left operand is not a boxed Int32.
    LeftNotInt32,
    /// The right operand is not a boxed Int32.
    RightNotInt32,
    /// Both operands were Int32, but the exact result left the 32-bit range.
    Overflow,
}

/// The exact result of Int32 addition, or [`Int32GuardMiss::Overflow`].
pub(crate) fn add_i32(lhs: i32, rhs: i32) -> Result<i32, Int32GuardMiss> {
    lhs.checked_add(rhs).ok_or(Int32GuardMiss::Overflow)
}

/// The exact result of Int32 subtraction, or [`Int32GuardMiss::Overflow`].
pub(crate) fn sub_i32(lhs: i32, rhs: i32) -> Result<i32, Int32GuardMiss> {
    lhs.checked_sub(rhs).ok_or(Int32GuardMiss::Overflow)
}

/// The exact result of Int32 negation, or [`Int32GuardMiss::Overflow`] for
/// `i32::MIN` (whose positive magnitude is not representable).
pub(crate) fn negate_i32(value: i32) -> Result<i32, Int32GuardMiss> {
    value.checked_neg().ok_or(Int32GuardMiss::Overflow)
}

/// Whether `value` must be promoted to a double instead of stored as Int32.
///
/// `-0.0` is the only zero that cannot round-trip through the Int32 tag, and
/// only exact integers in `i32::MIN..=i32::MAX` may use it.
#[must_use]
pub(crate) fn int32_slot(value: f64) -> Option<i32> {
    try_convert_to_strict_int32(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_int32_excludes_negative_zero_and_fractions() {
        assert_eq!(int32_slot(0.0), Some(0));
        assert_eq!(int32_slot(-0.0), None);
        assert_eq!(int32_slot(1.5), None);
        assert_eq!(int32_slot(i32::MAX as f64), Some(i32::MAX));
        assert_eq!(int32_slot(i32::MIN as f64), Some(i32::MIN));
        assert_eq!(int32_slot(i32::MAX as f64 + 1.0), None);
    }

    #[test]
    fn checked_arithmetic_reports_overflow_exactly() {
        assert_eq!(add_i32(i32::MAX, 1), Err(Int32GuardMiss::Overflow));
        assert_eq!(sub_i32(i32::MIN, 1), Err(Int32GuardMiss::Overflow));
        assert_eq!(negate_i32(i32::MIN), Err(Int32GuardMiss::Overflow));
        assert_eq!(add_i32(2, 3), Ok(5));
        assert_eq!(sub_i32(2, 3), Ok(-1));
        assert_eq!(negate_i32(0), Ok(0));
    }

    #[test]
    fn javascript_integer_conversions_wrap() {
        use crate::numeric::{to_int32, to_uint32};
        assert_eq!(to_int32(4294967296.0 + 5.0), 5);
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_uint32(-1.0), u32::MAX);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(f64::INFINITY), 0);
    }
}
