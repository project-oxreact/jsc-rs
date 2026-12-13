// SPDX-License-Identifier: BSD-3-Clause
// Unit tests for the DFG add result prediction. Behavioural tests that run
// real compiled scripts live in tests/arithmetic_profiles.rs.

use super::*;
use crate::baseline::{BinaryArithProfile, ObservedResults, ObservedType, ResultType};

fn profile(lhs: ObservedType, rhs: ObservedType, results: ObservedResults) -> BinaryArithProfile {
    let mut p = BinaryArithProfile::with_observed_types(lhs, rhs);
    p.set_lhs_observed_type(lhs);
    p.set_rhs_observed_type(rhs);
    let bits = p.bits() | u16::from(results.bits());
    BinaryArithProfile::from_bits(bits).unwrap()
}

#[test]
fn arith_mode_predicates_match_original() {
    assert!(super::arith_mode::does_overflow(ArithMode::DoOverflow));
    assert!(!super::arith_mode::does_overflow(ArithMode::CheckOverflow));
    assert!(super::arith_mode::should_check_overflow(
        ArithMode::CheckOverflow
    ));
    assert!(super::arith_mode::should_check_overflow(
        ArithMode::CheckOverflowAndNegativeZero
    ));
    assert!(!super::arith_mode::should_check_overflow(
        ArithMode::Unchecked
    ));
    assert!(super::arith_mode::should_check_negative_zero(
        ArithMode::CheckOverflowAndNegativeZero
    ));
    assert!(!super::arith_mode::should_check_negative_zero(
        ArithMode::CheckOverflow
    ));
    assert!(super::arith_mode::subsumes(
        ArithMode::CheckOverflowAndNegativeZero,
        ArithMode::Unchecked
    ));
    assert!(!super::arith_mode::subsumes(
        ArithMode::CheckOverflow,
        ArithMode::CheckOverflowAndNegativeZero
    ));
}

#[test]
fn node_flags_can_speculate_int32_rules() {
    let flags = NodeFlags::empty();
    assert!(flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases));

    // Overflow seen: speculation allowed only when the result is not used as
    // a number (`nodeCanSpeculateInt32` returns `!bytecodeUsesAsNumber`).
    let mut overflow = NodeFlags::empty();
    overflow.merge(NodeFlags::MAY_OVERFLOW_INT32_IN_BASELINE);
    assert!(overflow.node_may_overflow_int32(RareCaseProfilingSource::BaselineRareCase));
    assert!(overflow.can_speculate_int32(RareCaseProfilingSource::AllRareCases));
    let mut as_number = overflow;
    as_number.merge(NodeFlags::BYTECODE_USES_AS_NUMBER);
    assert!(!as_number.can_speculate_int32(RareCaseProfilingSource::AllRareCases));

    // Negative zero seen, needs -0: cannot speculate.
    let mut neg_zero = NodeFlags::empty();
    neg_zero.merge(NodeFlags::MAY_NEG_ZERO_IN_BASELINE | NodeFlags::BYTECODE_NEEDS_NEG_ZERO);
    assert!(!neg_zero.can_speculate_int32(RareCaseProfilingSource::AllRareCases));
    let ignorable = NodeFlags::from_bits(NodeFlags::MAY_NEG_ZERO_IN_BASELINE);
    assert!(ignorable.can_speculate_int32(RareCaseProfilingSource::AllRareCases));
}

#[test]
fn int32_only_profile_predicts_checked_int32() {
    let p = profile(
        ObservedType::INT32,
        ObservedType::INT32,
        ObservedResults::from_bits(0).unwrap(),
    );
    let prediction = predict_add(
        crate::baseline::OperandTypes::new(
            ResultType::number_is_int32(),
            ResultType::number_is_int32(),
        ),
        Some(p),
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Int32Checked);
    assert_eq!(prediction.arith_mode, ArithMode::CheckOverflow);
    assert!(prediction.speculates_int32());
    assert!(prediction.checks_overflow());
    assert_eq!(prediction.result.bits(), SpeculatedType::INT32_ONLY);
}

#[test]
fn overflow_profile_blocks_int32_when_used_as_number() {
    let mut results = ObservedResults::from_bits(0).unwrap();
    results = ObservedResults::from_bits(results.bits() | ObservedResults::INT32_OVERFLOW).unwrap();
    let p = profile(ObservedType::INT32, ObservedType::INT32, results);
    let mut usage = NodeFlags::empty();
    usage.merge(NodeFlags::BYTECODE_USES_AS_NUMBER);
    let prediction = predict_add(
        crate::baseline::OperandTypes::new(ResultType::number(), ResultType::number()),
        Some(p),
        usage,
    );
    // canSpeculateInt32 is false (overflow + uses-as-number), and neither
    // operand is Int52, so no Int52; both number -> double.
    assert_eq!(prediction.kind, ResultKind::Double);
    assert_eq!(prediction.arith_mode, ArithMode::DoOverflow);
    assert!(!prediction.speculates_int32());
}

#[test]
fn double_only_profile_predicts_double_add() {
    let results = ObservedResults::from_bits(
        ObservedResults::NON_NEG_ZERO_DOUBLE
            | ObservedResults::NEG_ZERO_DOUBLE
            | ObservedResults::INT32_OVERFLOW,
    )
    .unwrap();
    let p = profile(ObservedType::NUMBER, ObservedType::NUMBER, results);
    let prediction = predict_add(
        crate::baseline::OperandTypes::new(ResultType::number(), ResultType::number()),
        Some(p),
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Double);
    assert_eq!(prediction.result.bits(), SpeculatedType::BYTECODE_DOUBLE);
}

#[test]
fn non_numeric_profile_predicts_string_or_value() {
    let results = ObservedResults::from_bits(ObservedResults::NON_NUMERIC).unwrap();
    let p = profile(ObservedType::NON_NUMBER, ObservedType::NON_NUMBER, results);
    let string_types =
        crate::baseline::OperandTypes::new(ResultType::string(), ResultType::string());
    let prediction = predict_add(string_types, Some(p), NodeFlags::empty());
    assert_eq!(prediction.kind, ResultKind::String);

    // Mixed string/number static types where one operand also saw numbers:
    // not all operands are pure non-number, so the site stays generic.
    let mut results2 = ObservedResults::from_bits(ObservedResults::NON_NUMERIC).unwrap();
    results2 =
        ObservedResults::from_bits(results2.bits() | ObservedResults::NON_NEG_ZERO_DOUBLE).unwrap();
    let p2 = profile(ObservedType::NON_NUMBER, ObservedType::INT32, results2);
    let mixed =
        crate::baseline::OperandTypes::new(ResultType::string_or_number(), ResultType::number());
    let prediction = predict_add(mixed, Some(p2), NodeFlags::empty());
    assert_eq!(prediction.kind, ResultKind::Value);
}

#[test]
fn heap_bigint_profile_predicts_bigint_add() {
    let results = ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap();
    let p = profile(ObservedType::NON_NUMBER, ObservedType::NON_NUMBER, results);
    let bigint_types =
        crate::baseline::OperandTypes::new(ResultType::bigint(), ResultType::bigint());
    let prediction = predict_add(bigint_types, Some(p), NodeFlags::empty());
    assert_eq!(prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn no_feedback_predicts_generic_value() {
    // No profile table: the original's binaryArithProfileForBytecodeIndex
    // returns null and makeSafe breaks out; prediction falls to ValueAdd.
    let prediction = predict_add(
        crate::baseline::OperandTypes::new(ResultType::add_result(), ResultType::add_result()),
        None,
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Value);
    assert_eq!(prediction.arith_mode, ArithMode::NotSet);
}

#[test]
fn sub_int32_only_profile_predicts_checked_int32_sub() {
    use crate::dfg::predict_sub;
    let p = profile(
        ObservedType::INT32,
        ObservedType::INT32,
        ObservedResults::from_bits(0).unwrap(),
    );
    let prediction = predict_sub(
        crate::baseline::OperandTypes::new(
            ResultType::number_is_int32(),
            ResultType::number_is_int32(),
        ),
        Some(p),
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Int32Checked);
    assert_eq!(prediction.arith_mode, ArithMode::CheckOverflow);
    assert!(prediction.speculates_int32());
    assert_eq!(prediction.result.bits(), SpeculatedType::INT32_ONLY);
}

#[test]
fn sub_never_predicts_string_for_non_numeric_result() {
    use crate::dfg::predict_sub;
    // 'a' - 'b' coerces to NaN: pure non-number operands with a double result
    // must predict a double, never SpecString.
    let results = ObservedResults::from_bits(
        ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW,
    )
    .unwrap();
    let p = profile(ObservedType::NON_NUMBER, ObservedType::NON_NUMBER, results);
    let types =
        crate::baseline::OperandTypes::new(ResultType::add_result(), ResultType::add_result());
    let prediction = predict_sub(types, Some(p), NodeFlags::empty());
    assert_ne!(prediction.kind, ResultKind::String);
    assert_ne!(prediction.result.bits(), SpeculatedType::STRING);
    assert_eq!(prediction.kind, ResultKind::Double);
}

#[test]
fn sub_heap_bigint_profile_predicts_bigint_sub() {
    use crate::dfg::predict_sub;
    let results = ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap();
    let p = profile(ObservedType::NON_NUMBER, ObservedType::NON_NUMBER, results);
    let types = crate::baseline::OperandTypes::new(ResultType::bigint(), ResultType::bigint());
    let prediction = predict_sub(types, Some(p), NodeFlags::empty());
    assert_eq!(prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn sub_no_feedback_predicts_generic_value() {
    use crate::dfg::predict_sub;
    let prediction = predict_sub(
        crate::baseline::OperandTypes::new(ResultType::add_result(), ResultType::add_result()),
        None,
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Value);
    assert_eq!(prediction.arith_mode, ArithMode::NotSet);
}

#[test]
fn pow_no_feedback_predicts_conservative_value_pow_catch_all() {
    use crate::dfg::predict_pow;
    // No profile: the pinned ValuePow propagation catch-all is
    // SpecBytecodeDouble | SpecBigInt (never SpecString — pow coerces through
    // ToNumeric), and pow has no checked-integer result kind, so no Int32.
    let prediction = predict_pow(
        crate::baseline::OperandTypes::new(ResultType::unknown(), ResultType::unknown()),
        None,
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Value);
    assert_eq!(prediction.arith_mode, ArithMode::NotSet);
    assert_eq!(
        prediction.result.bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT
    );
    assert!(!prediction.speculates_int32());
}

#[test]
fn pow_both_bigint_operands_predict_heap_bigint() {
    use crate::dfg::predict_pow;
    let results = ObservedResults::from_bits(ObservedResults::HEAP_BIGINT).unwrap();
    let p = profile(ObservedType::NON_NUMBER, ObservedType::NON_NUMBER, results);
    let prediction = predict_pow(
        crate::baseline::OperandTypes::new(ResultType::bigint(), ResultType::bigint()),
        Some(p),
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn pow_full_number_operands_predict_bytecode_double() {
    use crate::dfg::predict_pow;
    // ArithPow case (both operands number-or-any-int, NodeResultDouble):
    // full number-or-boolean operand predictions narrow to SpecBytecodeDouble.
    let p = profile(
        ObservedType::INT32,
        ObservedType::NUMBER,
        ObservedResults::from_bits(ObservedResults::NON_NEG_ZERO_DOUBLE).unwrap(),
    );
    let prediction = predict_pow(
        crate::baseline::OperandTypes::new(ResultType::number(), ResultType::number()),
        Some(p),
        NodeFlags::empty(),
    );
    assert_eq!(prediction.kind, ResultKind::Double);
    assert_eq!(prediction.result.bits(), SpeculatedType::BYTECODE_DOUBLE);
    assert!(!prediction.speculates_int32());
}

#[test]
fn pow_never_predicts_string() {
    use crate::dfg::predict_pow;
    // Even with non-numeric result observations (mixed BigInt/number throws),
    // the ValuePow catch-all keeps double-or-BigInt, never SpecString.
    let p = profile(
        ObservedType::NON_NUMBER,
        ObservedType::INT32,
        ObservedResults::from_bits(ObservedResults::NON_NUMERIC).unwrap(),
    );
    let prediction = predict_pow(
        crate::baseline::OperandTypes::new(ResultType::unknown(), ResultType::unknown()),
        Some(p),
        NodeFlags::empty(),
    );
    assert_ne!(prediction.kind, ResultKind::String);
    assert!(!prediction.result.intersects(SpeculatedType::STRING));
}
