// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITAddGenerator.cpp,
//     JITSubGenerator.cpp,JITMulGenerator.cpp,JITDivGenerator.cpp}
//   Source/JavaScriptCore/runtime/JSValue.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Portable IEEE-754 reference semantics for Baseline numeric specialization.

/// A binary double operation lowered to one SSE2 arithmetic instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DoubleBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

impl DoubleBinaryOp {
    /// The exact JavaScript result of applying this operation to two numbers.
    #[must_use]
    pub(crate) const fn apply(self, lhs: f64, rhs: f64) -> f64 {
        match self {
            Self::Add => lhs + rhs,
            Self::Sub => lhs - rhs,
            Self::Mul => lhs * rhs,
            Self::Div => lhs / rhs,
        }
    }
}

/// A JavaScript relational or equality comparison, including the unordered
/// (`NaN`) variants emitted for the negated branch opcodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DoubleCompareCondition {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    NotLess,
    NotLessOrEqual,
    NotGreater,
    NotGreaterOrEqual,
    Equal,
    NotEqual,
}

impl DoubleCompareCondition {
    /// The exact JavaScript result for two doubles, matching the interpreter's
    /// `Abstract Relational Comparison` / `IsStrictlyEqual` for numbers.
    #[must_use]
    pub(crate) fn eval(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Self::Less => lhs < rhs,
            Self::LessOrEqual => lhs <= rhs,
            Self::Greater => lhs > rhs,
            Self::GreaterOrEqual => lhs >= rhs,
            Self::NotLess => lhs >= rhs || lhs.is_nan() || rhs.is_nan(),
            Self::NotLessOrEqual => lhs > rhs || lhs.is_nan() || rhs.is_nan(),
            Self::NotGreater => lhs <= rhs || lhs.is_nan() || rhs.is_nan(),
            Self::NotGreaterOrEqual => lhs < rhs || lhs.is_nan() || rhs.is_nan(),
            Self::Equal => lhs == rhs,
            Self::NotEqual => lhs != rhs,
        }
    }
}

/// Map a value-producing comparison opcode to its double condition.
pub(crate) fn comparison_condition(name: &str) -> Option<DoubleCompareCondition> {
    Some(match name {
        "op_less" => DoubleCompareCondition::Less,
        "op_lesseq" => DoubleCompareCondition::LessOrEqual,
        "op_greater" => DoubleCompareCondition::Greater,
        "op_greatereq" => DoubleCompareCondition::GreaterOrEqual,
        "op_eq" | "op_stricteq" => DoubleCompareCondition::Equal,
        "op_neq" | "op_nstricteq" => DoubleCompareCondition::NotEqual,
        _ => return None,
    })
}

/// Map a fused comparison-and-branch opcode to its double condition.
pub(crate) fn fused_jump_condition(name: &str) -> Option<DoubleCompareCondition> {
    Some(match name {
        "op_jless" => DoubleCompareCondition::Less,
        "op_jlesseq" => DoubleCompareCondition::LessOrEqual,
        "op_jgreater" => DoubleCompareCondition::Greater,
        "op_jgreatereq" => DoubleCompareCondition::GreaterOrEqual,
        "op_jnless" => DoubleCompareCondition::NotLess,
        "op_jnlesseq" => DoubleCompareCondition::NotLessOrEqual,
        "op_jngreater" => DoubleCompareCondition::NotGreater,
        "op_jngreatereq" => DoubleCompareCondition::NotGreaterOrEqual,
        "op_jeq" | "op_jstricteq" => DoubleCompareCondition::Equal,
        "op_jneq" | "op_jnstricteq" => DoubleCompareCondition::NotEqual,
        _ => return None,
    })
}

/// Whether `value` is negative zero. The native boxing helper keeps `-0.0`
/// out of the Int32 representation precisely so this distinction survives.
#[must_use]
pub(crate) fn is_negative_zero(value: f64) -> bool {
    value == 0.0 && value.is_sign_negative()
}

/// The canonical NaN produced by the purified boxer and observed by scripts.
#[must_use]
pub(crate) const fn canonical_nan() -> f64 {
    f64::from_bits(crate::values::PNAN_BITS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_zero_and_nan_classification() {
        assert!(is_negative_zero(-0.0));
        assert!(!is_negative_zero(0.0));
        assert!(!is_negative_zero(-1.0));
        assert!(canonical_nan().is_nan());
    }

    #[test]
    fn unordered_comparisons_match_javascript() {
        let nan = f64::NAN;
        assert!(!DoubleCompareCondition::Less.eval(nan, 1.0));
        assert!(DoubleCompareCondition::NotLess.eval(nan, 1.0));
        assert!(DoubleCompareCondition::NotEqual.eval(nan, nan));
        assert!(!DoubleCompareCondition::Equal.eval(nan, nan));
        assert!(!DoubleCompareCondition::LessOrEqual.eval(nan, nan));
        assert!(DoubleCompareCondition::NotLessOrEqual.eval(nan, nan));
    }

    #[test]
    fn signed_zero_compares_equal_but_division_differs() {
        assert!(DoubleCompareCondition::Equal.eval(-0.0, 0.0));
        assert!(DoubleBinaryOp::Div.apply(1.0, -0.0).is_infinite());
        assert!(DoubleBinaryOp::Div.apply(1.0, -0.0).is_sign_negative());
        assert!(is_negative_zero(DoubleBinaryOp::Mul.apply(-0.0, 2.0)));
        assert!(!is_negative_zero(DoubleBinaryOp::Sub.apply(0.0, 0.0)));
        assert!(is_negative_zero(DoubleBinaryOp::Sub.apply(-0.0, 0.0)));
    }

    #[test]
    fn opcode_names_map_to_conditions() {
        assert_eq!(
            comparison_condition("op_less"),
            Some(DoubleCompareCondition::Less)
        );
        assert_eq!(
            fused_jump_condition("op_jnless"),
            Some(DoubleCompareCondition::NotLess)
        );
        assert_eq!(comparison_condition("op_add"), None);
    }
}
