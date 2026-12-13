// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/DFGArithMode.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! `Arith::Mode` (`dfg/DFGArithMode.h`): the mode of an arithmetic operation
//! that speculates integer.

/// Arithmetic mode of a DFG node (`Arith::Mode`).
///
/// Not all modes are valid for all operations; the original notes `NotSet`
/// should never be seen after the fixup phase for integer-speculating nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithMode {
    /// Mode unknown or irrelevant because the node already works on doubles.
    NotSet,
    /// Direct hardware operation with no checks.
    Unchecked,
    /// Check for overflow but not for negative zero.
    CheckOverflow,
    /// Check for both overflow and negative zero.
    CheckOverflowAndNegativeZero,
    /// Up-convert to the smallest type that soundly represents all possible
    /// results after input type speculation.
    DoOverflow,
}

/// `doesOverflow(Arith::Mode)` (`DFGArithMode.h`).
#[must_use]
pub const fn does_overflow(mode: ArithMode) -> bool {
    matches!(mode, ArithMode::DoOverflow)
}

/// `shouldCheckOverflow(Arith::Mode)` (`DFGArithMode.h`).
#[must_use]
pub const fn should_check_overflow(mode: ArithMode) -> bool {
    matches!(
        mode,
        ArithMode::CheckOverflow | ArithMode::CheckOverflowAndNegativeZero
    )
}

/// `shouldCheckNegativeZero(Arith::Mode)` (`DFGArithMode.h`).
#[must_use]
pub const fn should_check_negative_zero(mode: ArithMode) -> bool {
    matches!(mode, ArithMode::CheckOverflowAndNegativeZero)
}

/// `subsumes(Arith::Mode, Arith::Mode)` (`DFGArithMode.h`).
#[must_use]
pub const fn subsumes(earlier: ArithMode, later: ArithMode) -> bool {
    match earlier {
        ArithMode::CheckOverflow => {
            matches!(later, ArithMode::Unchecked | ArithMode::CheckOverflow)
        }
        ArithMode::CheckOverflowAndNegativeZero => matches!(
            later,
            ArithMode::Unchecked
                | ArithMode::CheckOverflow
                | ArithMode::CheckOverflowAndNegativeZero
        ),
        ArithMode::NotSet | ArithMode::Unchecked | ArithMode::DoOverflow => {
            matches!(
                (earlier, later),
                (ArithMode::NotSet, ArithMode::NotSet)
                    | (ArithMode::Unchecked, ArithMode::Unchecked)
                    | (ArithMode::DoOverflow, ArithMode::DoOverflow)
            )
        }
    }
}
