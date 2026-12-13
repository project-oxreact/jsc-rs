// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{AssemblyHelpers.h,JITInlines.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Guard outcomes for Baseline numeric specialization.
//!
//! A native fast path is only correct while its guards hold. When one declines,
//! the tier must hand the interpreter the exact pre-instruction frame and
//! remaining budget, so the guard vocabulary names the reason precisely.

use super::double::DoubleCompareCondition;
use super::int32::Int32GuardMiss;

/// A reason a numeric fast path returned to the VM before storing a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumericGuardMiss {
    /// A word was not a JavaScript Number (neither Int32 nor boxed double).
    NotNumber,
    /// The value cannot use the strict Int32 representation (`-0.0`, fractional,
    /// or outside the signed 32-bit range).
    NotStrictInt32,
    /// Signed 32-bit arithmetic overflowed and must promote to double.
    Int32Overflow,
    /// A comparison observed an unordered operand where the opcode requires a
    /// defined ordering.
    Unordered,
    /// The intrinsic's argument count or shape did not match the fast path.
    UnsupportedArity,
}

impl NumericGuardMiss {
    /// Whether the miss must be re-executed by the interpreter rather than
    /// recovered inside the native code (promotion or unordered handling).
    #[must_use]
    pub(crate) const fn requires_vm_resume(self) -> bool {
        match self {
            Self::NotNumber | Self::UnsupportedArity => true,
            Self::NotStrictInt32 | Self::Int32Overflow | Self::Unordered => false,
        }
    }
}

impl From<Int32GuardMiss> for NumericGuardMiss {
    fn from(miss: Int32GuardMiss) -> Self {
        match miss {
            Int32GuardMiss::LeftNotInt32 | Int32GuardMiss::RightNotInt32 => Self::NotStrictInt32,
            Int32GuardMiss::Overflow => Self::Int32Overflow,
        }
    }
}

/// Whether a double comparison is true when either operand is `NaN`.
#[must_use]
pub(crate) fn unordered_result(condition: DoubleCompareCondition) -> bool {
    condition.eval(f64::NAN, f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_non_numeric_misses_need_a_vm_resume() {
        assert!(NumericGuardMiss::NotNumber.requires_vm_resume());
        assert!(NumericGuardMiss::UnsupportedArity.requires_vm_resume());
        assert!(!NumericGuardMiss::Int32Overflow.requires_vm_resume());
        assert!(!NumericGuardMiss::Unordered.requires_vm_resume());
    }

    #[test]
    fn unordered_results_follow_the_negated_branch_opcodes() {
        assert!(!unordered_result(DoubleCompareCondition::Less));
        assert!(unordered_result(DoubleCompareCondition::NotLess));
        assert!(unordered_result(DoubleCompareCondition::NotEqual));
    }
}
