// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::ObservedResults;
use jsc_rs::bytecode::decode_at;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArithMode, ResultKind, SpeculatedType, lower_function_subs, lower_script_subs, pinned_profiles,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// Lower the first function's own stream with its real profile table.
fn first_function_subs(
    program: &Script,
) -> (
    jsc_rs::dfg::DfgSubPlan,
    jsc_rs::baseline::BinaryArithProfile,
) {
    let (code, sites) = program.function_arithmetic_profiles().next().unwrap();
    (
        lower_function_subs(code, sites).unwrap(),
        pinned_profiles(sites)[0],
    )
}

#[test]
fn dfg_int32_only_sub_feedback_predicts_checked_int32() {
    let program =
        script("function sub(a,b){return a-b} let n=100; for(let i=0;i<50;i++) n=sub(n,1); n - 0");
    // Cold: empty profile slot -> generic value path.
    let cold = lower_script_subs(&program).unwrap();
    assert_eq!(cold.len(), 1);
    assert_eq!(cold.sites[0].prediction.kind, ResultKind::Value);

    program.execute(10_000).unwrap();
    let (plan, profile) = first_function_subs(&program);
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert!(profile.lhs_observed_type().is_only_int32());
    assert!(profile.rhs_observed_type().is_only_int32());
    assert!(!profile.observed_results().did_observe_non_int32());
    assert_eq!(site.prediction.kind, ResultKind::Int32Checked);
    assert_eq!(site.prediction.arith_mode, ArithMode::CheckOverflow);
    assert!(site.prediction.speculates_int32());
    assert!(site.prediction.checks_overflow());
    assert_eq!(site.prediction.result.bits(), SpeculatedType::INT32_ONLY);
    let (code, _) = program.function_arithmetic_profiles().next().unwrap();
    let inst = decode_at(&code.bytes, site.offset).unwrap();
    assert_eq!(inst.opcode().name, "op_sub");
}

#[test]
fn dfg_int32_overflow_in_sub_widens_to_double() {
    // -2147483648 - 1 overflows Int32 MIN: the double result 2147483648 sets
    // Int32Overflow in the profile, so the DFG predicts a double sub.
    let program = script("let n=0; for(let i=0;i<40;i++) n = -2147483648 - 1; n");
    program.execute(1_000).unwrap();
    let plan = lower_script_subs(&program).unwrap();
    let site = plan.sites[0];
    let profile = jsc_rs::baseline::BinaryArithProfile::from_bits(
        program.arithmetic_profiles()[site.profile_index as usize].bits(),
    )
    .unwrap();
    assert!(profile.observed_results().did_observe_int32_overflow());
    assert!(!site.prediction.speculates_int32());
    assert_eq!(site.prediction.kind, ResultKind::Double);
    assert_eq!(
        site.prediction.result.bits(),
        SpeculatedType::BYTECODE_DOUBLE
    );
}

#[test]
fn dfg_negative_zero_sub_result_predicts_double() {
    // 0 - 0 is +0, but (0 - 0) with -0 operands produces -0: the profile's
    // NegZeroDouble bit must route the prediction to a double result.
    for (expression, expect_bits) in [
        ("(-0) - 0", ObservedResults::NEG_ZERO_DOUBLE),
        (
            "0.5 - 0.25",
            ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW,
        ),
        (
            "0.5 - 0",
            ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW,
        ),
    ] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let plan = lower_script_subs(&program).unwrap();
        let site = plan.sites[0];
        let profile = jsc_rs::baseline::BinaryArithProfile::from_bits(
            program.arithmetic_profiles()[site.profile_index as usize].bits(),
        )
        .unwrap();
        let results = profile.observed_results();
        assert_eq!(results.bits() & 0b11, expect_bits & 0b11, "{expression}");
        assert_eq!(site.prediction.kind, ResultKind::Double, "{expression}");
        assert!(
            site.prediction.flags.may_have_double_result(),
            "{expression}"
        );
    }
}

#[test]
fn dfg_string_operands_in_sub_coerce_to_number_not_string() {
    // 'a' - 'b' is NaN: a non-numeric profile observation, but the DFG must
    // NOT predict SpecString for subtraction (unlike add).
    let program = script(
        "function sub(a,b){return a-b} let r=0; for(let i=0;i<30;i++) r=sub('a','b'); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let (plan, profile) = first_function_subs(&program);
    assert_eq!(plan.len(), 1);
    // Both operands observed as non-numbers; the result is NaN, which the
    // interpreter records as a double (NonNegZero/Int32Overflow bits), not
    // as NonNumeric — subtraction coerces strings to numbers.
    assert!(profile.lhs_observed_type().is_only_non_number());
    assert!(profile.rhs_observed_type().is_only_non_number());
    let site = plan.sites[0];
    assert_ne!(site.prediction.kind, ResultKind::String);
    assert_ne!(site.prediction.result.bits(), SpeculatedType::STRING);
    assert_eq!(site.prediction.kind, ResultKind::Double);
}

#[test]
fn dfg_heap_bigint_sub_predicts_bigint_sub() {
    let program = script(
        "function sub(a,b){return a-b} let r=10n; for(let i=0;i<30;i++) r=sub(r,1n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let (plan, profile) = first_function_subs(&program);
    assert_eq!(plan.len(), 1);
    assert!(profile.observed_results().did_observe_heap_bigint());
    let site = plan.sites[0];
    assert_eq!(site.prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(site.prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn dfg_mixed_sub_inputs_predict_double_not_string() {
    // Int32, then double, then string operands at one site: the string
    // operand is observed as non-number on the lhs, and 'a' - 1 coerces to
    // NaN (a double result). Int32 speculation is off (double seen), so the
    // ValueSub catch-all predicts Int32 | double — never SpecString.
    let program =
        script("function sub(a,b){return a-b} sub(5,2); sub(0.5,1); sub('a',1); sub(5,2)");
    program.execute_value(1_000).unwrap();
    let (plan, profile) = first_function_subs(&program);
    assert_eq!(plan.len(), 1);
    let results = profile.observed_results();
    assert!(results.did_observe_double());
    let site = plan.sites[0];
    assert!(!site.prediction.speculates_int32());
    assert_ne!(site.prediction.kind, ResultKind::String);
    assert_ne!(site.prediction.result.bits(), SpeculatedType::STRING);
    assert_eq!(site.prediction.kind, ResultKind::Double);
}

#[test]
fn dfg_no_feedback_sub_predicts_generic_value() {
    let program = script("5-2; 'a'-'b'; 1n-2n; 0.5-0.25");
    let plan = lower_script_subs(&program).unwrap();
    assert_eq!(plan.len(), 4);
    assert!(
        plan.sites
            .iter()
            .all(|s| s.prediction.kind == ResultKind::Value)
    );
    assert!(plan.sites.iter().all(|s| !s.prediction.speculates_int32()));
}

#[test]
fn dfg_mixed_bigint_number_sub_records_non_numeric_and_throws() {
    // 1n - 2 throws TypeError; the profile still records the operands.
    let program = script("1n - 2");
    assert!(program.execute_value(100).is_err());
    let plan = lower_script_subs(&program).unwrap();
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    let profile = jsc_rs::baseline::BinaryArithProfile::from_bits(
        program.arithmetic_profiles()[site.profile_index as usize].bits(),
    )
    .unwrap();
    assert_eq!(profile.bits(), (4 << 9) | (1 << 6));
}
