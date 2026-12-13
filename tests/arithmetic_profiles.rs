// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    baseline::ObservedResults,
    bytecode::decode_at,
    compiler::{Script, compile},
    dfg::{ArithMode, DfgAddPlan, ResultKind, SpeculatedType, lower_script_adds},
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn profile_indices_and_offsets_survive_width_changes() {
    let source = "let n=0;".to_string() + &"n=n+1;".repeat(270) + "n";
    let program = script(&source);
    let profiles = program.arithmetic_profiles();
    assert_eq!(profiles.len(), 270);
    for (index, profile) in profiles.iter().enumerate() {
        let inst = decode_at(&program.bytecode().bytes, profile.offset()).unwrap();
        assert_eq!(inst.opcode().name, "op_add");
        assert_eq!(inst.operands().nth(3).unwrap().raw as usize, index);
        assert_eq!(profile.bits(), 0);
    }
    assert_eq!(program.execute(10_000).unwrap().as_number(), Some(270.0));
    assert!(profiles.iter().all(|p| p.only_int32_operands()));
}

#[test]
fn functions_accumulate_observations_without_sharing_slots() {
    let program = script(
        "function add(a,b){return a+b}
        add(1,2);add('a',2);add(0.25,3);2147483647 + 1",
    );
    let (_, sites) = program.function_arithmetic_profiles().next().unwrap();
    assert_eq!(sites.len(), 1);
    let entry = &program.arithmetic_profiles()[0];
    for _ in 0..2 {
        program.execute(1000).unwrap();
        assert_eq!(sites[0].bits(), (7 << 9) | (1 << 6) | 5);
        assert!(!sites[0].only_int32_operands());
        assert!(entry.only_int32_operands());
        assert_eq!(entry.bits() & 63, 9);
    }
}

#[test]
fn precise_numeric_boundaries_and_throwing_operands() {
    for (expression, flags) in [
        ("0 * -1", 10),
        ("0 / 0", 25),
        ("1 / 0", 25),
        ("2251799813685248 * 1", 17),
        ("-2251799813685248 * 1", 1),
        ("1n + 2n", 32),
        ("'a' + 3", 4),
        ("3 - 1", 0),
        ("3 / 2", 9),
    ] {
        let program = script(expression);
        program.execute_value(100).unwrap();
        assert_eq!(
            program.arithmetic_profiles()[0].bits() & 63,
            flags,
            "{expression}"
        );
    }
    let program = script("1n + 2");
    assert!(program.execute_value(100).is_err());
    assert_eq!(program.arithmetic_profiles()[0].bits(), (4 << 9) | (1 << 6));
}

#[test]
fn unprofiled_operations_do_not_consume_slots() {
    let program = script("3%2;1>>>1;2**4;2===3;3|1;3^1;3&1;2<<1;4>>1");
    program.execute(100).unwrap();
    assert_eq!(program.arithmetic_profiles().len(), 5);
    assert!(
        program
            .arithmetic_profiles()
            .iter()
            .all(|p| p.only_int32_operands())
    );
}

#[test]
fn baseline_lowers_the_profile_at_each_bytecode_site() {
    use jsc_rs::baseline::lower_script;
    let program = script("let x=1,y=2,s='a',t='b'; x*y; x+y; s+t");
    let cold = lower_script(&program).unwrap();
    assert_eq!(cold.len(), 2);
    assert!(cold.iter().all(|plan| plan.profile_snapshot.is_none()));
    program.execute_value(1000).unwrap();
    let warm = lower_script(&program).unwrap();
    for (index, plan) in warm.iter().enumerate() {
        assert_eq!(plan.profile_index as usize, index + 1);
        let site = &program.arithmetic_profiles()[index + 1];
        assert_eq!(plan.offset, site.offset());
        assert_eq!(plan.profile_snapshot.unwrap().bits(), site.bits());
        assert!(plan.emit_profiling);
    }
    assert!(warm[0].fast_path.is_some());
    assert!(warm[1].fast_path.is_none());
    assert!(cold[1].profile_snapshot.is_none());
}

fn dfg_sites(program: &Script) -> DfgAddPlan {
    lower_script_adds(program).unwrap()
}

/// Lower the first function's own stream with its real profile table.
fn dfg_first_function_sites(
    program: &Script,
) -> (DfgAddPlan, jsc_rs::baseline::BinaryArithProfile) {
    use jsc_rs::dfg::{lower_function_adds, pinned_profiles};
    let (code, sites) = program.function_arithmetic_profiles().next().unwrap();
    let plan = lower_function_adds(code, sites).unwrap();
    let pinned = pinned_profiles(sites);
    (plan, pinned[0])
}

#[test]
fn dfg_int32_only_feedback_predicts_checked_int32_add() {
    let program =
        script("function add(a,b){return a+b} let n=0; for(let i=0;i<50;i++) n=add(n,1); n + 0");
    // Cold: no observations yet; the site exists but predicts the generic
    // value path because the profile slot is empty.
    let cold = dfg_sites(&program);
    assert_eq!(cold.len(), 1);
    assert_eq!(cold.sites[0].prediction.kind, ResultKind::Value);

    program.execute(10_000).unwrap();
    let (plan, profile) = dfg_first_function_sites(&program);
    assert_eq!(plan.len(), 1);
    let site = plan.sites[0];
    assert!(profile.lhs_observed_type().is_only_int32());
    assert!(profile.rhs_observed_type().is_only_int32());
    assert!(!profile.observed_results().did_observe_non_int32());
    assert_eq!(site.prediction.kind, ResultKind::Int32Checked);
    assert_eq!(site.prediction.arith_mode, ArithMode::CheckOverflow);
    assert!(site.prediction.speculates_int32());
    assert!(site.prediction.checks_overflow());
    assert!(!site.prediction.flags.may_have_non_int_result());
    assert_eq!(site.prediction.result.bits(), SpeculatedType::INT32_ONLY);
    // The site offset is a real op_add instruction in the function stream.
    let (code, _) = program.function_arithmetic_profiles().next().unwrap();
    let inst = decode_at(&code.bytes, site.offset).unwrap();
    assert_eq!(inst.opcode().name, "op_add");
}

#[test]
fn dfg_int32_overflow_profile_widens_to_double() {
    let program = script("let n=0; for(let i=0;i<40;i++) n = 2147483647 + 1; n");
    program.execute(1_000).unwrap();
    let plan = dfg_sites(&program);
    let site = plan.sites[0];
    let profile = jsc_rs::baseline::BinaryArithProfile::from_bits(
        program.arithmetic_profiles()[site.profile_index as usize].bits(),
    )
    .unwrap();
    assert!(profile.observed_results().did_observe_int32_overflow());
    // Int32 speculation is off (overflow seen, result used as a number),
    // and both operands are number-typed, so the DFG predicts a double add.
    assert!(!site.prediction.speculates_int32());
    assert_eq!(site.prediction.kind, ResultKind::Double);
    assert_eq!(
        site.prediction.result.bits(),
        SpeculatedType::BYTECODE_DOUBLE
    );
}

#[test]
fn dfg_negative_zero_and_fractional_results_predict_double() {
    for (expression, expect_bits) in [
        ("(-0) + (-0)", ObservedResults::NEG_ZERO_DOUBLE),
        (
            "0.5 + 0.25",
            ObservedResults::NON_NEG_ZERO_DOUBLE | ObservedResults::INT32_OVERFLOW,
        ),
    ] {
        let program = script(&format!("let x = {expression}; x"));
        program.execute(100).unwrap();
        let plan = dfg_sites(&program);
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
fn dfg_string_operands_predict_string_concat() {
    let program =
        script("function cat(a,b){return a+b} let s=''; for(let i=0;i<30;i++) s=cat('a','b'); s");
    program.execute_value(1_000).unwrap();
    let (plan, profile) = dfg_first_function_sites(&program);
    assert_eq!(plan.len(), 1);
    assert!(profile.observed_results().did_observe_non_numeric());
    let site = plan.sites[0];
    assert_eq!(site.prediction.kind, ResultKind::String);
    assert_eq!(site.prediction.result.bits(), SpeculatedType::STRING);
}

#[test]
fn dfg_heap_bigint_operands_predict_bigint_add() {
    let program = script(
        "function add(a,b){return a+b} let r=0n; for(let i=0;i<30;i++) r=add(1n,2n); Number(r)",
    );
    program.execute_value(1_000).unwrap();
    let (plan, profile) = dfg_first_function_sites(&program);
    assert_eq!(plan.len(), 1);
    assert!(profile.observed_results().did_observe_heap_bigint());
    let site = plan.sites[0];
    assert_eq!(site.prediction.kind, ResultKind::HeapBigInt);
    assert_eq!(site.prediction.result.bits(), SpeculatedType::HEAP_BIGINT);
}

#[test]
fn dfg_mixed_inputs_fall_back_to_generic_value() {
    // One site that sees Int32, then a double, then a string: the profile
    // marks double + non-numeric results, so neither Int32 nor a pure string
    // prediction is sound; the DFG keeps the generic ValueAdd path.
    let program =
        script("function add(a,b){return a+b} add(1,2); add(0.5,1); add('a',1); add(1,2)");
    program.execute_value(1_000).unwrap();
    let (plan, profile) = dfg_first_function_sites(&program);
    assert_eq!(plan.len(), 1);
    let results = profile.observed_results();
    assert!(results.did_observe_double(), "double result observed");
    assert!(
        results.did_observe_non_numeric(),
        "non-numeric result observed"
    );
    let site = plan.sites[0];
    assert!(!site.prediction.speculates_int32());
    assert_eq!(site.prediction.kind, ResultKind::Value);
}

#[test]
fn dfg_no_feedback_site_predicts_generic_value() {
    // Compile but never execute: every profile slot is empty, so the DFG
    // prediction for each op_add is the generic ValueAdd path.
    let program = script("1+2; 'a'+'b'; 1n+2n; 0.5+0.25");
    let plan = dfg_sites(&program);
    assert_eq!(plan.len(), 4);
    assert!(
        plan.sites
            .iter()
            .all(|s| s.prediction.kind == ResultKind::Value)
    );
    assert!(plan.sites.iter().all(|s| !s.prediction.speculates_int32()));
}
