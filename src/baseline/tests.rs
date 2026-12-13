// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use crate::bigint::BigInt;
use crate::bytecode::{
    DecodeError, FIRST_CONSTANT_REGISTER as K, Value, WIDE16, WIDE32, Width, decode_at,
    instructions,
};
use crate::compiler;
use crate::emitter::{Emitter, encode, opcode_id};
use crate::interpreter::{self, RuntimeValue};
use crate::regexp::Flags;
use crate::rope::Rope;
use crate::values::ValueBits as Word;
use std::collections::BTreeMap;
use std::sync::Arc;

fn compile_js(source: &str) -> compiler::Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).expect("script should compile")
}

fn js_str(s: &str) -> RuntimeValue {
    RuntimeValue::String(s.encode_utf16().collect())
}

fn unknown_operand_types() -> Value {
    Value::OperandTypes {
        first: ResultType::unknown().bits(),
        second: ResultType::unknown().bits(),
    }
}

fn emit_add_and_ret(
    dst: i32,
    lhs: i32,
    rhs: i32,
    profile_index: u32,
    types: Value,
    min_width: Width,
) -> (Vec<u8>, usize) {
    let mut e = Emitter::new();
    let add_site = e
        .emit_with_min_width(
            OP_ADD,
            &[
                Value::Register(dst),
                Value::Register(lhs),
                Value::Register(rhs),
                Value::Unsigned(profile_index),
                types,
            ],
            min_width,
        )
        .expect("emit op_add");
    let ret_site = e
        .emit(opcode_id("op_ret").unwrap(), &[Value::Register(dst)])
        .expect("emit op_ret");
    assert_eq!(add_site.offset(), 0);
    let code = e.finish().expect("finish bytecode");
    (code.bytes, ret_site.offset())
}

#[test]
fn lowers_all_pinned_widths_with_exact_offsets_and_operands() {
    let constants = [
        RuntimeValue::Scalar(Word::from_i32(7)),
        RuntimeValue::Scalar(Word::from_i32(11)),
    ];
    let profiles = vec![BinaryArithProfile::new(); 70_005];

    let cases = [
        (Width::Narrow, 6usize, -1, -2, K, 3u32),
        (Width::Wide16, 12usize, -200, -201, K + 1, 300u32),
        (Width::Wide32, 22usize, -40_000, -40_001, K, 70_000u32),
    ];

    for (expected_width, expected_size, dst, lhs, rhs, profile_index) in cases {
        let mut e = Emitter::new();
        e.emit(opcode_id("op_enter").unwrap(), &[]).unwrap();
        let add_site = e
            .emit(
                OP_ADD,
                &[
                    Value::Register(dst),
                    Value::Register(lhs),
                    Value::Register(rhs),
                    Value::Unsigned(profile_index),
                    unknown_operand_types(),
                ],
            )
            .unwrap();
        let ret_site = e
            .emit(opcode_id("op_ret").unwrap(), &[Value::Register(dst)])
            .unwrap();
        let code = e.finish().unwrap();

        let ctx = LoweringContext::new(&constants).with_profiles(&profiles);
        let plan = lower_op_add_at(&code.bytes, add_site.offset(), &ctx).unwrap();

        assert_eq!(plan.offset, 1);
        assert_eq!(plan.width, expected_width);
        assert_eq!(plan.size, expected_size);
        assert_eq!(plan.resume_offset, ret_site.offset());
        assert_eq!(plan.resume_offset, plan.offset + expected_size);
        assert_eq!(plan.bytecode_index, BytecodeIndex::new(1));
        assert_eq!(plan.dst, VirtualRegister::from_offset(dst).unwrap());
        assert_eq!(plan.lhs, VirtualRegister::from_offset(lhs).unwrap());
        assert_eq!(plan.rhs, VirtualRegister::from_offset(rhs).unwrap());
        assert_eq!(plan.profile_index, profile_index);
        assert_eq!(plan.operand_types, OperandTypes::default());

        let expected_const = if rhs == K { 7 } else { 11 };
        assert_eq!(plan.lhs_operand.as_const_int32(), None);
        assert_eq!(plan.rhs_operand.as_const_int32(), Some(expected_const));
        assert_eq!(
            plan.fast_loads,
            FastOperandLoads::OnlyLhs {
                elided_rhs_const: expected_const,
            }
        );
        assert_eq!(
            plan.slow_path.reload,
            Some(OperandReload {
                side: OperandSide::Rhs,
                register: VirtualRegister::from_offset(rhs).unwrap(),
                constant_int32: expected_const,
            })
        );
        assert_eq!(plan.slow_path.resume_offset, ret_site.offset());
    }
}

#[test]
fn lowers_and_compares_compiler_produced_int32_and_constant_streams() {
    // 1. Local + local
    let script = compile_js("let a = 19; let b = 23; a + b;");
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    let fast = plan.fast_path.as_ref().expect("int32 fast path");
    assert_eq!(fast.slow_cases.len(), 3);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::LhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::RhsNotInt32);
    assert_eq!(fast.slow_cases[2].kind, SlowCaseKind::Int32Overflow);

    let outcome = plan
        .evaluate(
            &RuntimeValue::Scalar(Word::from_i32(19)),
            &RuntimeValue::Scalar(Word::from_i32(23)),
        )
        .unwrap();
    let expected = script.execute_value(10_000).unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: expected.as_scalar().unwrap(),
            dst: plan.dst,
            next_offset: plan.resume_offset,
        })
    );
    assert_eq!(expected.as_scalar().unwrap().as_i32(), Some(42));

    // 2. Local + positive Int32 constant -> elides rhs load, reloads rhs on slow path.
    let script = compile_js("let a = 19; a + 23;");
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.rhs_operand.as_const_int32(), Some(23));
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 23,
        }
    );
    assert_eq!(
        plan.slow_path.reload,
        Some(OperandReload {
            side: OperandSide::Rhs,
            register: plan.rhs,
            constant_int32: 23,
        })
    );
    let fast = plan.fast_path.as_ref().unwrap();
    assert_eq!(fast.slow_cases.len(), 2);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::LhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::Int32Overflow);
    let outcome = plan
        .evaluate(
            &RuntimeValue::Scalar(Word::from_i32(19)),
            &RuntimeValue::Scalar(Word::from_i32(23)),
        )
        .unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: script.execute_value(10_000).unwrap().as_scalar().unwrap(),
            dst: plan.dst,
            next_offset: plan.resume_offset,
        })
    );

    // 3. Positive Int32 constant + local -> elides lhs load, reloads lhs on slow path.
    let script = compile_js("let a = 19; 23 + a;");
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.lhs_operand.as_const_int32(), Some(23));
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyRhs {
            elided_lhs_const: 23,
        }
    );
    assert_eq!(
        plan.slow_path.reload,
        Some(OperandReload {
            side: OperandSide::Lhs,
            register: plan.lhs,
            constant_int32: 23,
        })
    );
    let fast = plan.fast_path.as_ref().unwrap();
    assert_eq!(fast.slow_cases.len(), 2);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::RhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::Int32Overflow);

    // 4. Zero constant -> ConstInt32(0) is NOT positive, so fast path loads both
    //    (no slow reload needed) while still omitting the constant's Int32 guard.
    let script = compile_js("let a = 19; a + 0;");
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.rhs_operand.as_const_int32(), Some(0));
    assert!(!plan.rhs_operand.is_positive_const_int32());
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    let fast = plan.fast_path.as_ref().unwrap();
    assert_eq!(fast.slow_cases.len(), 2);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::LhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::Int32Overflow);
    assert_eq!(
        plan.evaluate(
            &RuntimeValue::Scalar(Word::from_i32(19)),
            &RuntimeValue::Scalar(Word::from_i32(0)),
        )
        .unwrap(),
        AddStepOutcome::FastPath(FastPathResult {
            value: script.execute_value(10_000).unwrap().as_scalar().unwrap(),
            dst: plan.dst,
            next_offset: plan.resume_offset,
        })
    );

    // 5. Both operands are constant Int32s (not constant-folded by compiler):
    //    matches JITArithmetic.cpp's `else if`, specializing lhs only.
    let script = compile_js("10 + 32;");
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.lhs_operand.as_const_int32(), Some(10));
    assert_eq!(plan.rhs_operand.as_const_int32(), None);
    assert_eq!(
        plan.fast_loads,
        FastOperandLoads::OnlyRhs {
            elided_lhs_const: 10,
        }
    );
    let outcome = plan
        .evaluate(
            &script.constants()[plan.lhs.constant_index().unwrap() as usize],
            &script.constants()[plan.rhs.constant_index().unwrap() as usize],
        )
        .unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: script.execute_value(10_000).unwrap().as_scalar().unwrap(),
            dst: plan.dst,
            next_offset: plan.resume_offset,
        })
    );
}

#[test]
fn compiler_produced_wide16_and_multi_add_loop_streams() {
    // Force >128 locals so the compiler itself emits a Wide16 op_add.
    let mut source = String::new();
    for i in 0..135 {
        source.push_str(&format!("let v{i} = {i}; "));
    }
    source.push_str("v130 + v134;");
    let script = compile_js(&source);
    let plans = lower_script(&script).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    assert_eq!(plan.width, Width::Wide16);
    assert_eq!(plan.size, 12);
    // Resume offset must land on a real subsequent instruction in the stream.
    let next = decode_at(&script.bytecode().bytes, plan.resume_offset).unwrap();
    assert_eq!(next.offset(), plan.resume_offset);
    let outcome = plan
        .evaluate(
            &RuntimeValue::Scalar(Word::from_i32(130)),
            &RuntimeValue::Scalar(Word::from_i32(134)),
        )
        .unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: script.execute_value(100_000).unwrap().as_scalar().unwrap(),
            dst: plan.dst,
            next_offset: plan.resume_offset,
        })
    );

    // Multi-op_add loop stream: verify every op_add lowers and resumes cleanly.
    let loop_script = compile_js("let s = 0; for (let i = 1; i <= 5; i = i + 1) { s = s + i; } s;");
    let loop_plans = lower_script(&loop_script).unwrap();
    assert_eq!(loop_plans.len(), 2);
    let starts: Vec<usize> = instructions(&loop_script.bytecode().bytes)
        .map(|inst| inst.unwrap().offset())
        .collect();
    for plan in &loop_plans {
        assert!(starts.contains(&plan.offset));
        assert!(starts.contains(&plan.resume_offset));
    }
    assert_eq!(
        loop_script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(15)
    );
}

#[test]
fn compiler_produced_overflow_negative_zero_string_and_bigint_fallbacks() {
    // 1. Int32 overflow: 2147483647 + 1 -> slow path with rhs reload.
    let script = compile_js("let a = 2147483647; a + 1;");
    let profile = [BinaryArithProfile::new()];
    let ctx = LoweringContext::for_script(&script).with_profiles(&profile);
    let plans = lower_stream_adds(&script.bytecode().bytes, &ctx).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = &plans[0];
    let outcome = plan
        .evaluate(
            &RuntimeValue::Scalar(Word::from_i32(i32::MAX)),
            &RuntimeValue::Scalar(Word::from_i32(1)),
        )
        .unwrap();
    let AddStepOutcome::Fallback(fb) = outcome else {
        panic!("expected overflow fallback");
    };
    assert_eq!(
        fb.reason,
        FallbackReason::Int32Overflow {
            lhs: i32::MAX,
            rhs: 1,
        }
    );
    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::Int32Overflow);
    assert_eq!(
        fb.reload,
        Some(OperandReload {
            side: OperandSide::Rhs,
            register: plan.rhs,
            constant_int32: 1,
        })
    );
    assert_eq!(fb.operation, SlowPathOperation::ValueAddProfiled);
    assert_eq!(fb.resume_offset, plan.resume_offset);
    assert!(fb.can_throw);
    let mut updated_profile = fb.observed_operand_profile.unwrap();
    assert!(updated_profile.lhs_observed_type().is_only_int32());
    assert!(updated_profile.rhs_observed_type().is_only_int32());
    let interp_result = script.execute_value(10_000).unwrap();
    assert_eq!(
        interp_result.as_scalar().unwrap().as_double(),
        Some(2_147_483_648.0)
    );
    updated_profile.observe_result(&interp_result);
    assert!(
        updated_profile
            .observed_results()
            .did_observe_int32_overflow()
    );
    assert!(updated_profile.observed_results().did_observe_double());
    assert!(
        !updated_profile
            .observed_results()
            .did_observe_int52_overflow()
    );

    // 2. Negative zero: -0.0 is a JSValue double, never Int32.
    let neg_zero = Word::from_number_purified(-0.0);
    assert!(!neg_zero.is_int32() && neg_zero.is_double());

    for (src, rhs_val, expected_bits) in [
        ("let a = -0; a + 0;", Word::from_i32(0), (0.0f64).to_bits()),
        ("let a = -0; a + -0;", neg_zero, (-0.0f64).to_bits()),
    ] {
        let script = compile_js(src);
        let profile = [BinaryArithProfile::new()];
        let ctx = LoweringContext::for_script(&script).with_profiles(&profile);
        let plans = lower_stream_adds(&script.bytecode().bytes, &ctx).unwrap();
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        let outcome = plan
            .evaluate(
                &RuntimeValue::Scalar(neg_zero),
                &RuntimeValue::Scalar(rhs_val),
            )
            .unwrap();
        let AddStepOutcome::Fallback(fb) = outcome else {
            panic!("expected negative zero fallback for {src}");
        };
        assert_eq!(
            fb.reason,
            FallbackReason::LhsNotInt32(NonInt32Kind::NegativeZero)
        );
        assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::LhsNotInt32);
        let obs = fb.observed_operand_profile.unwrap();
        assert!(obs.lhs_observed_type().is_only_number());
        let interp = script.execute_value(10_000).unwrap().as_scalar().unwrap();
        assert_eq!(interp.as_number().unwrap().to_bits(), expected_bits);
    }

    // 3. String addition: string + string, int + string, string + int, and rope strings.
    for (src, lhs_val, rhs_val, expected_reason, expected_str) in [
        (
            r#"let a = "foo"; let b = "bar"; a + b;"#,
            js_str("foo"),
            js_str("bar"),
            FallbackReason::LhsNotInt32(NonInt32Kind::String),
            "foobar",
        ),
        (
            r#"let a = 1; a + "2";"#,
            RuntimeValue::Scalar(Word::from_i32(1)),
            js_str("2"),
            FallbackReason::RhsNotInt32(NonInt32Kind::String),
            "12",
        ),
        (
            r#"let a = "1"; a + 2;"#,
            js_str("1"),
            RuntimeValue::Scalar(Word::from_i32(2)),
            FallbackReason::LhsNotInt32(NonInt32Kind::String),
            "12",
        ),
    ] {
        let script = compile_js(src);
        let profile = [BinaryArithProfile::new()];
        let ctx = LoweringContext::for_script(&script).with_profiles(&profile);
        let plans = lower_stream_adds(&script.bytecode().bytes, &ctx).unwrap();
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        let outcome = plan.evaluate(&lhs_val, &rhs_val).unwrap();
        let AddStepOutcome::Fallback(fb) = outcome else {
            panic!("expected string fallback for {src}");
        };
        assert_eq!(fb.reason, expected_reason);
        let mut obs = fb.observed_operand_profile.unwrap();
        let interp = script.execute_value(10_000).unwrap();
        assert_eq!(interp.try_display(1024).unwrap(), expected_str);
        obs.observe_result(&interp);
        assert!(obs.observed_results().did_observe_non_numeric());
    }

    // Rope string also classifies as NonInt32Kind::String.
    let rope = RuntimeValue::Rope(Rope::from_units(&[b'a' as u16, b'b' as u16]).unwrap());
    let script = compile_js("let a = 1; let b = 2; a + b;");
    let plan = &lower_script(&script).unwrap()[0];
    let AddStepOutcome::Fallback(fb) = plan
        .evaluate(&RuntimeValue::Scalar(Word::from_i32(1)), &rope)
        .unwrap()
    else {
        panic!("expected rope string fallback");
    };
    assert_eq!(fb.reason, FallbackReason::RhsNotInt32(NonInt32Kind::String));

    // 4. BigInt addition falls back as NonInt32Kind::BigInt.
    let script = compile_js("let a = 1n; let b = 2n; a + b;");
    let profile = [BinaryArithProfile::new()];
    let ctx = LoweringContext::for_script(&script).with_profiles(&profile);
    let plan = &lower_stream_adds(&script.bytecode().bytes, &ctx).unwrap()[0];
    let bi_a = RuntimeValue::BigInt(Arc::new(BigInt::from(1i64)));
    let bi_b = RuntimeValue::BigInt(Arc::new(BigInt::from(2i64)));
    let AddStepOutcome::Fallback(fb) = plan.evaluate(&bi_a, &bi_b).unwrap() else {
        panic!("expected BigInt fallback");
    };
    assert_eq!(fb.reason, FallbackReason::LhsNotInt32(NonInt32Kind::BigInt));
    let mut obs = fb.observed_operand_profile.unwrap();
    assert!(obs.lhs_observed_type().is_only_non_number());
    assert!(obs.rhs_observed_type().is_only_non_number());
    let interp = script.execute_value(10_000).unwrap();
    assert_eq!(interp.try_display(64).unwrap(), "3");
    obs.observe_result(&interp);
    assert!(obs.observed_results().did_observe_heap_bigint());
}

#[test]
fn profile_and_operand_type_lowering_matrix_matches_webkit() {
    let constants = [RuntimeValue::Scalar(Word::from_i32(5))];
    let (stream_unknown, resume) =
        emit_add_and_ret(-1, -2, K, 0, unknown_operand_types(), Width::Narrow);

    // 1. No profile attached -> defaults to Int32/Int32, repatch=true, ValueAddOptimize.
    let plan = lower_op_add_at(&stream_unknown, 0, &LoweringContext::new(&constants)).unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::GeneratedFastPath);
    assert!(plan.fast_path.is_some());
    assert!(plan.slow_path.should_repatch);
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddOptimize
    );
    assert!(!plan.emit_profiling);

    // 2. Int32-only profile + profiling enabled -> ValueAddProfiledOptimize, repatch=true.
    let int_profile = [BinaryArithProfile::with_observed_types(
        ObservedType::INT32,
        ObservedType::INT32,
    )];
    let plan = lower_op_add_at(
        &stream_unknown,
        0,
        &LoweringContext::new(&constants).with_profiles(&int_profile),
    )
    .unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::GeneratedFastPath);
    assert!(plan.fast_path.is_some());
    assert!(plan.slow_path.should_repatch);
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddProfiledOptimize
    );

    // 3. Int32-only profile + emit_profiling=false -> ValueAddOptimize.
    let plan = lower_op_add_at(
        &stream_unknown,
        0,
        &LoweringContext::new(&constants)
            .with_profiles(&int_profile)
            .with_emit_profiling(false),
    )
    .unwrap();
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddOptimize
    );

    // 4. Empty profile + unknown OperandTypes -> GenerateFullSnippet, repatch=false, ValueAddProfiled.
    let empty_profile = [BinaryArithProfile::new()];
    let plan = lower_op_add_at(
        &stream_unknown,
        0,
        &LoweringContext::new(&constants).with_profiles(&empty_profile),
    )
    .unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::GenerateFullSnippet);
    assert!(plan.fast_path.is_some());
    assert!(!plan.slow_path.should_repatch);
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );

    // 5. NonNumber-only profile on both sides -> DontGenerate -> DirectSlowCall(ObservedNonNumberProfile).
    let non_num_profile = [BinaryArithProfile::with_observed_types(
        ObservedType::NON_NUMBER,
        ObservedType::NON_NUMBER,
    )];
    let plan = lower_op_add_at(
        &stream_unknown,
        0,
        &LoweringContext::new(&constants).with_profiles(&non_num_profile),
    )
    .unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::DontGenerate);
    assert!(plan.fast_path.is_none());
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    assert_eq!(
        plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
    );
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );
    assert!(!plan.slow_path.should_repatch);
    assert_eq!(plan.slow_path.resume_offset, resume);
    let AddStepOutcome::Fallback(fb) = plan
        .evaluate(&js_str("a"), &RuntimeValue::Scalar(Word::from_i32(5)))
        .unwrap()
    else {
        panic!("expected direct slow call fallback");
    };
    assert_eq!(
        fb.reason,
        FallbackReason::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
    );
    assert_eq!(fb.slow_case, None);

    // NonNumber-only profile with emit_profiling=false -> ValueAdd.
    let plan_unprofiled = lower_op_add_at(
        &stream_unknown,
        0,
        &LoweringContext::new(&constants)
            .with_profiles(&non_num_profile)
            .with_emit_profiling(false),
    )
    .unwrap();
    assert_eq!(
        plan_unprofiled.slow_path.operation,
        SlowPathOperation::ValueAdd
    );

    // 6. Double-only profile with non-constant operands -> DeferredDoubleProfile.
    let (stream_vars, _) = emit_add_and_ret(-1, -2, -3, 0, unknown_operand_types(), Width::Narrow);
    let double_profile = [BinaryArithProfile::with_observed_types(
        ObservedType::NUMBER,
        ObservedType::NUMBER,
    )];
    let plan = lower_op_add_at(
        &stream_vars,
        0,
        &LoweringContext::new(&[]).with_profiles(&double_profile),
    )
    .unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::GeneratedFastPath);
    assert!(plan.fast_path.is_none());
    assert_eq!(
        plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile)
    );
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );

    // 7. Static OperandTypes proves lhs is String (cannot be number) with empty profile:
    //    JITAddGenerator::generateFastPath returns false -> DirectSlowCall(StaticNonNumberOperand).
    let (stream_str_type, _) = emit_add_and_ret(
        -1,
        -2,
        K,
        0,
        Value::OperandTypes {
            first: ResultType::string().bits(),
            second: ResultType::unknown().bits(),
        },
        Width::Narrow,
    );
    let plan = lower_op_add_at(
        &stream_str_type,
        0,
        &LoweringContext::new(&constants).with_profiles(&empty_profile),
    )
    .unwrap();
    assert_eq!(plan.math_ic_result, MathIcInlineResult::GenerateFullSnippet);
    assert!(plan.fast_path.is_none());
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    assert_eq!(
        plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::StaticNonNumberOperand)
    );
}

#[test]
fn aliasing_uses_scratch_and_preserves_destination_on_fallback() {
    // x = x + x (dst == lhs == rhs == -1)
    let (stream, _) = emit_add_and_ret(-1, -1, -1, 0, unknown_operand_types(), Width::Narrow);
    let plan = lower_op_add_at(&stream, 0, &LoweringContext::new(&[])).unwrap();
    let fast = plan.fast_path.as_ref().unwrap();
    assert!(fast.steps.iter().any(|step| matches!(
        step,
        FastPathStep::CheckedAddInt32 {
            uses_scratch: true,
            ..
        }
    )));

    // Fast path updates dst.
    let mut locals = [Word::from_i32(21)];
    let outcome = plan.execute_scalar_frame(&mut locals, &[], &[]).unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(42),
            dst: VirtualRegister::Local(0),
            next_offset: plan.resume_offset,
        })
    );
    assert_eq!(locals[0], Word::from_i32(42));

    // Overflow must leave aliased dst intact!
    let mut locals = [Word::from_i32(i32::MAX)];
    let outcome = plan.execute_scalar_frame(&mut locals, &[], &[]).unwrap();
    assert!(matches!(
        outcome,
        AddStepOutcome::Fallback(FallbackMetadata {
            reason: FallbackReason::Int32Overflow {
                lhs: i32::MAX,
                rhs: i32::MAX,
            },
            ..
        })
    ));
    assert_eq!(locals[0], Word::from_i32(i32::MAX));

    // Non-Int32 (-0.0) must leave aliased dst intact!
    let neg_zero = Word::from_number_purified(-0.0);
    let mut locals = [neg_zero];
    let outcome = plan.execute_scalar_frame(&mut locals, &[], &[]).unwrap();
    assert!(matches!(
        outcome,
        AddStepOutcome::Fallback(FallbackMetadata {
            reason: FallbackReason::LhsNotInt32(NonInt32Kind::NegativeZero),
            ..
        })
    ));
    assert_eq!(locals[0], neg_zero);

    // Non-aliased dst has uses_scratch == false, and sentinel is preserved on fallback.
    let (stream_distinct, _) =
        emit_add_and_ret(-1, -2, -3, 0, unknown_operand_types(), Width::Narrow);
    let plan_distinct = lower_op_add_at(&stream_distinct, 0, &LoweringContext::new(&[])).unwrap();
    assert!(
        plan_distinct
            .fast_path
            .as_ref()
            .unwrap()
            .steps
            .iter()
            .any(|step| matches!(
                step,
                FastPathStep::CheckedAddInt32 {
                    uses_scratch: false,
                    ..
                }
            ))
    );
    let sentinel = Word::from_i32(999);
    let mut locals = [sentinel, Word::from_i32(i32::MIN), Word::from_i32(-1)];
    let outcome = plan_distinct
        .execute_scalar_frame(&mut locals, &[], &[])
        .unwrap();
    assert!(matches!(
        outcome,
        AddStepOutcome::Fallback(FallbackMetadata {
            reason: FallbackReason::Int32Overflow {
                lhs: i32::MIN,
                rhs: -1,
            },
            ..
        })
    ));
    assert_eq!(locals[0], sentinel);
}

#[test]
fn independent_fast_path_and_interpreter_comparison_across_widths() {
    let neg_zero = Word::from_number_purified(-0.0);
    let pairs: &[(Word, Word)] = &[
        // Int32 fast-path hits
        (Word::from_i32(0), Word::from_i32(0)),
        (Word::from_i32(1), Word::from_i32(2)),
        (Word::from_i32(-1), Word::from_i32(1)),
        (Word::from_i32(-42), Word::from_i32(-58)),
        (Word::from_i32(i32::MAX), Word::from_i32(0)),
        (Word::from_i32(i32::MIN), Word::from_i32(0)),
        (Word::from_i32(i32::MAX), Word::from_i32(-1)),
        (Word::from_i32(i32::MIN), Word::from_i32(1)),
        (Word::from_i32(i32::MAX), Word::from_i32(i32::MIN)),
        // Int32 overflow -> fallback
        (Word::from_i32(i32::MAX), Word::from_i32(1)),
        (Word::from_i32(1), Word::from_i32(i32::MAX)),
        (Word::from_i32(i32::MIN), Word::from_i32(-1)),
        (Word::from_i32(i32::MAX), Word::from_i32(i32::MAX)),
        (Word::from_i32(i32::MIN), Word::from_i32(i32::MIN)),
        // Negative zero -> fallback (never Int32)
        (neg_zero, Word::from_i32(0)),
        (Word::from_i32(0), neg_zero),
        (neg_zero, neg_zero),
        (neg_zero, Word::from_i32(1)),
        // Other doubles -> fallback
        (
            Word::from_number_purified(1.5),
            Word::from_number_purified(2.5),
        ),
        (Word::from_i32(1), Word::from_number_purified(0.5)),
        (Word::nan(), Word::from_i32(1)),
        (Word::from_number_purified(f64::INFINITY), Word::from_i32(1)),
        (
            Word::from_number_purified(f64::INFINITY),
            Word::from_number_purified(f64::NEG_INFINITY),
        ),
        // Non-number scalars -> fallback
        (Word::TRUE, Word::from_i32(1)),
        (Word::from_i32(1), Word::FALSE),
        (Word::NULL, Word::from_i32(5)),
        (Word::UNDEFINED, Word::from_i32(1)),
        (Word::TRUE, Word::NULL),
    ];

    let jumps = BTreeMap::new();

    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        // Test argument + local register inputs (arg0 is register 6, local1 is -2, dst is -1).
        let (stream, ret_offset) = emit_add_and_ret(-1, 6, -2, 0, unknown_operand_types(), width);
        let plan = lower_op_add_at(
            &stream,
            0,
            &LoweringContext::new(&[])
                .with_num_locals(2)
                .with_num_arguments(7),
        )
        .unwrap();
        assert_eq!(plan.width, width);
        assert_eq!(plan.resume_offset, ret_offset);

        for &(lhs, rhs) in pairs {
            let mut interp_locals = [Word::UNDEFINED, rhs];
            let args = [
                Word::UNDEFINED,
                Word::UNDEFINED,
                Word::UNDEFINED,
                Word::UNDEFINED,
                Word::UNDEFINED,
                Word::UNDEFINED,
                lhs,
            ];
            let oracle = interpreter::Frame {
                locals: &mut interp_locals,
                arguments: &args,
                constants: &[],
                jumps: &jumps,
            }
            .execute(&stream, 100)
            .expect("interpreter executes scalar op_add");

            let sentinel = Word::from_i32(0x1234);
            let mut jit_locals = [sentinel, rhs];
            let outcome = plan
                .execute_scalar_frame(&mut jit_locals, &args, &[])
                .expect("plan evaluates valid scalars");

            match (lhs.as_i32(), rhs.as_i32()) {
                (Some(a), Some(b)) if a.checked_add(b).is_some() => {
                    assert_eq!(
                        outcome,
                        AddStepOutcome::FastPath(FastPathResult {
                            value: oracle,
                            dst: VirtualRegister::Local(0),
                            next_offset: ret_offset,
                        })
                    );
                    assert_eq!(jit_locals[0], oracle);
                }
                (Some(a), Some(b)) => {
                    let AddStepOutcome::Fallback(fb) = outcome else {
                        panic!("expected overflow fallback for {a} + {b}");
                    };
                    assert_eq!(fb.reason, FallbackReason::Int32Overflow { lhs: a, rhs: b });
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::Int32Overflow);
                    assert_eq!(fb.resume_offset, ret_offset);
                    assert_eq!(jit_locals[0], sentinel);
                    assert!(oracle.is_double());
                }
                (None, _) => {
                    let AddStepOutcome::Fallback(fb) = outcome else {
                        panic!("expected lhs non-int32 fallback for {lhs:?} + {rhs:?}");
                    };
                    assert!(matches!(fb.reason, FallbackReason::LhsNotInt32(_)));
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::LhsNotInt32);
                    assert_eq!(fb.resume_offset, ret_offset);
                    assert_eq!(jit_locals[0], sentinel);
                }
                (Some(_), None) => {
                    let AddStepOutcome::Fallback(fb) = outcome else {
                        panic!("expected rhs non-int32 fallback for {lhs:?} + {rhs:?}");
                    };
                    assert!(matches!(fb.reason, FallbackReason::RhsNotInt32(_)));
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::RhsNotInt32);
                    assert_eq!(fb.resume_offset, ret_offset);
                    assert_eq!(jit_locals[0], sentinel);
                }
            }
        }
    }
}

#[test]
fn rejects_invalid_bytecode_metadata_and_runtime_inputs() {
    let empty_ctx = LoweringContext::new(&[]);

    // 1. Decode errors: empty stream, truncated Narrow/Wide16/Wide32, unknown opcode, nested prefix.
    assert!(matches!(
        lower_op_add_at(&[], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::Truncated {
            offset: 0,
            ..
        }))
    ));
    assert!(matches!(
        lower_op_add_at(&[OP_ADD, 255, 254], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::Truncated {
            offset: 0,
            needed: 6,
            available: 3,
        }))
    ));
    assert!(matches!(
        lower_op_add_at(&[WIDE16, OP_ADD, 0, 0], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::Truncated {
            offset: 0,
            needed: 12,
            available: 4,
        }))
    ));
    assert!(matches!(
        lower_op_add_at(&[WIDE32, OP_ADD, 0, 0], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::Truncated {
            offset: 0,
            needed: 22,
            available: 4,
        }))
    ));
    assert!(matches!(
        lower_op_add_at(&[WIDE16, WIDE32, OP_ADD], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::NestedPrefix {
            offset: 0,
            id: WIDE32
        }))
    ));
    assert!(matches!(
        lower_op_add_at(&[255], 0, &empty_ctx),
        Err(LoweringError::Decode(DecodeError::UnknownOpcode {
            offset: 0,
            id: 255
        }))
    ));

    // 2. Non-op_add opcode at target offset.
    let sub_bytes = encode(
        opcode_id("op_sub").unwrap(),
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
            Value::Unsigned(0),
            unknown_operand_types(),
        ],
        Width::Narrow,
    )
    .unwrap();
    assert!(matches!(
        lower_op_add_at(&sub_bytes, 0, &empty_ctx),
        Err(LoweringError::NotOpAdd { offset: 0, opcode }) if opcode.name == "op_sub"
    ));

    // 3. Invalid destination registers: constant, argument, header, INVALID_VIRTUAL_REGISTER.
    for bad_dst in [K, 6, 5, 0, 3, INVALID_VIRTUAL_REGISTER] {
        let bytes = encode(
            OP_ADD,
            &[
                Value::Register(bad_dst),
                Value::Register(-1),
                Value::Register(-2),
                Value::Unsigned(0),
                unknown_operand_types(),
            ],
            Width::Narrow,
        )
        .unwrap();
        assert_eq!(
            lower_op_add_at(&bytes, 0, &empty_ctx),
            Err(LoweringError::InvalidDestination {
                offset: 0,
                register: bad_dst,
            })
        );
    }

    // 4. Invalid source registers: CallFrame header 0..5 and INVALID_VIRTUAL_REGISTER.
    for bad_src in [0, 1, 4, INVALID_VIRTUAL_REGISTER] {
        let bytes = encode(
            OP_ADD,
            &[
                Value::Register(-1),
                Value::Register(bad_src),
                Value::Register(-2),
                Value::Unsigned(0),
                unknown_operand_types(),
            ],
            Width::Narrow,
        )
        .unwrap();
        assert_eq!(
            lower_op_add_at(&bytes, 0, &empty_ctx),
            Err(LoweringError::InvalidRegister {
                offset: 0,
                register: bad_src,
            })
        );
    }

    // 5. Frame local / argument bounds.
    let add_locals = encode(
        OP_ADD,
        &[
            Value::Register(-1),
            Value::Register(-3),
            Value::Register(7),
            Value::Unsigned(0),
            unknown_operand_types(),
        ],
        Width::Narrow,
    )
    .unwrap();
    assert_eq!(
        lower_op_add_at(&add_locals, 0, &empty_ctx.with_num_locals(2)),
        Err(LoweringError::RegisterOutOfRange {
            offset: 0,
            register: VirtualRegister::Local(2),
            limit: 2,
        })
    );
    assert_eq!(
        lower_op_add_at(
            &add_locals,
            0,
            &empty_ctx.with_num_locals(3).with_num_arguments(7),
        ),
        Err(LoweringError::RegisterOutOfRange {
            offset: 0,
            register: VirtualRegister::Argument(7),
            limit: 7,
        })
    );

    // 6. Constant index out of range and invalid constant pool values.
    let add_const = encode(
        OP_ADD,
        &[
            Value::Register(-1),
            Value::Register(K),
            Value::Register(-2),
            Value::Unsigned(0),
            unknown_operand_types(),
        ],
        Width::Narrow,
    )
    .unwrap();
    assert_eq!(
        lower_op_add_at(&add_const, 0, &empty_ctx),
        Err(LoweringError::ConstantOutOfRange {
            offset: 0,
            index: 0,
            len: 0,
        })
    );
    for bad_const in [
        RuntimeValue::Scalar(Word::EMPTY),
        RuntimeValue::Scalar(Word::DELETED),
        RuntimeValue::Scalar(Word::from_raw(0xe)),
        RuntimeValue::Scalar(Word::from_raw(0xfffe_0001_0000_0000)),
        RuntimeValue::RegExp {
            source: Arc::from([]),
            flags: Flags::EMPTY,
        },
    ] {
        let pool = [bad_const];
        assert_eq!(
            lower_op_add_at(&add_const, 0, &LoweringContext::new(&pool)),
            Err(LoweringError::InvalidConstant {
                offset: 0,
                index: 0,
            })
        );
    }

    // 7. Profile index out of range.
    let add_prof = encode(
        OP_ADD,
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
            Value::Unsigned(2),
            unknown_operand_types(),
        ],
        Width::Narrow,
    )
    .unwrap();
    let profiles = [BinaryArithProfile::new(); 2];
    assert_eq!(
        lower_op_add_at(&add_prof, 0, &empty_ctx.with_profiles(&profiles)),
        Err(LoweringError::ProfileOutOfRange {
            offset: 0,
            profile_index: 2,
            len: 2,
        })
    );

    // 8. Invalid OperandTypes encodings (bit 7 set, zero, TypeInt32 without TypeMaybeNumber, Wide32 upper bits).
    for (first, second) in [(0x80, 0x7e), (0x00, 0x7e), (0x01, 0x7e), (0x7e, 0xff)] {
        let bytes = encode(
            OP_ADD,
            &[
                Value::Register(-1),
                Value::Register(-2),
                Value::Register(-3),
                Value::Unsigned(0),
                Value::OperandTypes { first, second },
            ],
            Width::Wide16,
        )
        .unwrap();
        assert!(matches!(
            lower_op_add_at(&bytes, 0, &empty_ctx),
            Err(LoweringError::InvalidOperandTypes { offset: 0, .. })
        ));
    }
    let mut wide32_bad_upper = encode(
        OP_ADD,
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
            Value::Unsigned(0),
            unknown_operand_types(),
        ],
        Width::Wide32,
    )
    .unwrap();
    // Set byte 2 of the 4-byte operandTypes slot (bytes 18..22).
    wide32_bad_upper[20] = 1;
    assert!(matches!(
        lower_op_add_at(&wide32_bad_upper, 0, &empty_ctx),
        Err(LoweringError::InvalidOperandTypes { offset: 0, .. })
    ));

    // 9. Invalid BinaryArithProfile bits.
    assert!(BinaryArithProfile::from_bits(0x1fff).is_some());
    assert!(BinaryArithProfile::from_bits(0x2000).is_none());
    assert!(ObservedType::from_bits(0x7).is_some());
    assert!(ObservedType::from_bits(0x8).is_none());
    assert!(ObservedResults::from_bits(0x3f).is_some());
    assert!(ObservedResults::from_bits(0x40).is_none());

    // 10. Invalid runtime evaluation inputs & constant mismatch & bad frame registers.
    let pool = [RuntimeValue::Scalar(Word::from_i32(7))];
    let plan = lower_op_add_at(&add_const, 0, &LoweringContext::new(&pool)).unwrap();
    assert_eq!(
        plan.evaluate(
            &RuntimeValue::Scalar(Word::from_i32(8)),
            &RuntimeValue::Scalar(Word::from_i32(1)),
        ),
        Err(EvalError::ConstantMismatch {
            side: OperandSide::Lhs,
            expected: 7,
        })
    );
    assert_eq!(
        plan.evaluate(
            &RuntimeValue::Scalar(Word::from_i32(7)),
            &RuntimeValue::Scalar(Word::EMPTY),
        ),
        Err(EvalError::InvalidScalarBits(Word::EMPTY.raw()))
    );
    assert_eq!(
        plan.evaluate(
            &RuntimeValue::Scalar(Word::from_i32(7)),
            &RuntimeValue::Scalar(Word::from_raw(0xfffe_0001_0000_0000)),
        ),
        Err(EvalError::InvalidScalarBits(0xfffe_0001_0000_0000))
    );
    assert_eq!(
        plan.evaluate(
            &RuntimeValue::Scalar(Word::from_i32(7)),
            &RuntimeValue::RegExp {
                source: Arc::from([]),
                flags: Flags::EMPTY,
            },
        ),
        Err(EvalError::InvalidRuntimeValue)
    );
    let mut too_small_locals = [Word::UNDEFINED; 1];
    assert_eq!(
        plan.execute_scalar_frame(&mut too_small_locals, &[], &[Word::from_i32(7)]),
        Err(EvalError::BadRegister(VirtualRegister::Local(1)))
    );

    // 11. lower_stream_adds stops and reports DecodeError if trailing bytes are corrupted.
    let mut corrupt_stream = add_const.clone();
    corrupt_stream.push(WIDE16);
    assert!(matches!(
        lower_stream_adds(&corrupt_stream, &LoweringContext::new(&pool)),
        Err(LoweringError::Decode(DecodeError::Truncated { .. }))
    ));
}

#[test]
fn arith_profile_bit_layout_and_int52_overflow_boundary() {
    let mut profile = BinaryArithProfile::new();
    assert!(profile.is_observed_type_empty());
    assert_eq!(profile.bits(), 0);

    // Int52 range: [-2^51, 2^51 - 1] does not overflow; 2^51 and -2^51 - 1 do; NaN/Inf do.
    let limit = (1i64 << 51) as f64;
    assert!(!ObservedResults::is_int52_overflow(-limit));
    assert!(!ObservedResults::is_int52_overflow(limit - 1.0));
    assert!(ObservedResults::is_int52_overflow(limit));
    assert!(ObservedResults::is_int52_overflow(-limit - 2.0));
    assert!(ObservedResults::is_int52_overflow(f64::NAN));
    assert!(ObservedResults::is_int52_overflow(f64::INFINITY));
    assert!(ObservedResults::is_int52_overflow(f64::NEG_INFINITY));
    assert!(!ObservedResults::is_int52_overflow(-0.0));

    // Observing Int32 result leaves result bits clear.
    profile.observe_result_bits(Word::from_i32(123));
    assert!(!profile.observed_results().did_observe_non_int32());

    // Observing -0.0 sets Int32Overflow | NonNegZeroDouble | NegZeroDouble without Int52Overflow.
    profile.observe_result_bits(Word::from_number_purified(-0.0));
    assert!(profile.observed_results().did_observe_int32_overflow());
    assert!(profile.observed_results().did_observe_neg_zero_double());
    assert!(profile.observed_results().did_observe_non_neg_zero_double());
    assert!(!profile.observed_results().did_observe_int52_overflow());

    // Observing 2^51 also sets Int52Overflow.
    profile.observe_result_bits(Word::from_number_purified(limit));
    assert!(profile.observed_results().did_observe_int52_overflow());
}

#[test]
fn non_positive_and_non_int32_constants_and_runtime_frame_execution() {
    let neg_zero = Word::from_number_purified(-0.0);
    let constants = [
        RuntimeValue::Scalar(Word::from_i32(-5)),
        RuntimeValue::Scalar(Word::from_i32(7)),
        RuntimeValue::Scalar(neg_zero),
        js_str("abc"),
    ];

    // Negative constant Int32 on lhs + positive constant Int32 on rhs:
    // JITArithmetic.cpp `else if` specializes lhs (-5) only; since -5 <= 0,
    // fast_loads is Both and slow_path.reload is None, while lhs guard is omitted.
    let (stream_neg_pos, _) =
        emit_add_and_ret(-1, K, K + 1, 0, unknown_operand_types(), Width::Narrow);
    let plan = lower_op_add_at(&stream_neg_pos, 0, &LoweringContext::new(&constants)).unwrap();
    assert_eq!(plan.lhs_operand.as_const_int32(), Some(-5));
    assert!(!plan.lhs_operand.is_positive_const_int32());
    assert_eq!(plan.rhs_operand.as_const_int32(), None);
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    let fast = plan.fast_path.as_ref().unwrap();
    assert_eq!(fast.slow_cases.len(), 2);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::RhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::Int32Overflow);

    let mut locals = [RuntimeValue::Scalar(Word::UNDEFINED)];
    let outcome = plan.execute_frame(&mut locals, &[], &constants).unwrap();
    assert_eq!(
        outcome,
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(2),
            dst: VirtualRegister::Local(0),
            next_offset: plan.resume_offset,
        })
    );
    assert_eq!(locals[0], RuntimeValue::Scalar(Word::from_i32(2)));

    // Constant -0.0 in the constant pool is NOT ConstInt32 -> guarded and rejected as NegativeZero.
    let (stream_neg_zero, _) =
        emit_add_and_ret(-1, K + 2, -2, 0, unknown_operand_types(), Width::Narrow);
    let plan_nz = lower_op_add_at(&stream_neg_zero, 0, &LoweringContext::new(&constants)).unwrap();
    assert_eq!(plan_nz.lhs_operand.as_const_int32(), None);
    let mut locals = [
        RuntimeValue::Scalar(Word::from_i32(99)),
        RuntimeValue::Scalar(Word::from_i32(0)),
    ];
    let AddStepOutcome::Fallback(fb) = plan_nz.execute_frame(&mut locals, &[], &constants).unwrap()
    else {
        panic!("expected negative zero constant fallback");
    };
    assert_eq!(
        fb.reason,
        FallbackReason::LhsNotInt32(NonInt32Kind::NegativeZero)
    );
    assert_eq!(locals[0], RuntimeValue::Scalar(Word::from_i32(99)));

    // Constant string in the constant pool is NOT ConstInt32 -> guarded and rejected as String.
    let (stream_str_const, _) =
        emit_add_and_ret(-1, -2, K + 3, 0, unknown_operand_types(), Width::Narrow);
    let plan_str =
        lower_op_add_at(&stream_str_const, 0, &LoweringContext::new(&constants)).unwrap();
    assert_eq!(plan_str.rhs_operand.as_const_int32(), None);
    let mut locals = [
        RuntimeValue::Scalar(Word::from_i32(77)),
        RuntimeValue::Scalar(Word::from_i32(1)),
    ];
    let AddStepOutcome::Fallback(fb) = plan_str
        .execute_frame(&mut locals, &[], &constants)
        .unwrap()
    else {
        panic!("expected string constant fallback");
    };
    assert_eq!(fb.reason, FallbackReason::RhsNotInt32(NonInt32Kind::String));
    assert_eq!(locals[0], RuntimeValue::Scalar(Word::from_i32(77)));

    // Object and Symbol values classify accurately through execute_frame without clobbering dst.
    let obj = compile_js("({});").execute_value(10_000).unwrap();
    let sym = compile_js("Symbol('tag');").execute_value(10_000).unwrap();
    let (stream_vars, _) = emit_add_and_ret(-1, -2, -3, 0, unknown_operand_types(), Width::Narrow);
    let plan_vars = lower_op_add_at(&stream_vars, 0, &LoweringContext::new(&[])).unwrap();

    let mut locals = [
        RuntimeValue::Scalar(Word::from_i32(55)),
        obj,
        RuntimeValue::Scalar(Word::from_i32(1)),
    ];
    let AddStepOutcome::Fallback(fb) = plan_vars.execute_frame(&mut locals, &[], &[]).unwrap()
    else {
        panic!("expected object fallback");
    };
    assert_eq!(fb.reason, FallbackReason::LhsNotInt32(NonInt32Kind::Object));
    assert_eq!(locals[0], RuntimeValue::Scalar(Word::from_i32(55)));

    let mut locals = [
        RuntimeValue::Scalar(Word::from_i32(66)),
        RuntimeValue::Scalar(Word::from_i32(1)),
        sym,
    ];
    let AddStepOutcome::Fallback(fb) = plan_vars.execute_frame(&mut locals, &[], &[]).unwrap()
    else {
        panic!("expected symbol fallback");
    };
    assert_eq!(fb.reason, FallbackReason::RhsNotInt32(NonInt32Kind::Symbol));
    assert_eq!(locals[0], RuntimeValue::Scalar(Word::from_i32(66)));

    // Frame bounds error on execute_frame.
    let mut short_locals = [
        RuntimeValue::Scalar(Word::UNDEFINED),
        RuntimeValue::Scalar(Word::UNDEFINED),
    ];
    assert_eq!(
        plan_vars.execute_frame(&mut short_locals, &[], &[]),
        Err(EvalError::BadRegister(VirtualRegister::Local(2)))
    );
}
