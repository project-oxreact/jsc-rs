// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{
    AddInput, AddStepOutcome, BinaryArithOp, BinaryArithProfile, DirectSlowReason,
    FIRST_ARGUMENT_REGISTER, FallbackMetadata, FallbackReason, FastOperandLoads, FastPathResult,
    FastPathStep, LoweringContext, LoweringError, MathIcInlineResult, NonInt32Kind, OP_ADD, OP_SUB,
    ObservedType, OperandSide, ResultType, SlowCaseKind, SlowPathEntry, SlowPathOperation,
    VirtualRegister, lower_block_subs, lower_function_arith, lower_function_subs, lower_op_sub_at,
    lower_script_arith, lower_script_function_arith, lower_script_function_subs, lower_script_subs,
};
use jsc_rs::bytecode::{FIRST_CONSTANT_REGISTER as K, Value, Width};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::emitter::{Emitter, encode, opcode_id};
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::values::ValueBits as Word;
use std::collections::BTreeMap;

fn compile_js(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("script compiles")
}

fn unknown_types() -> Value {
    Value::OperandTypes {
        first: ResultType::unknown().bits(),
        second: ResultType::unknown().bits(),
    }
}

fn emit_sub_and_ret(
    dst: i32,
    lhs: i32,
    rhs: i32,
    profile_index: u32,
    types: Value,
    min_width: Width,
) -> (Vec<u8>, usize) {
    let mut e = Emitter::new();
    let sub_site = e
        .emit_with_min_width(
            OP_SUB,
            &[
                Value::Register(dst),
                Value::Register(lhs),
                Value::Register(rhs),
                Value::Unsigned(profile_index),
                types,
            ],
            min_width,
        )
        .expect("emit op_sub");
    let ret_site = e
        .emit(opcode_id("op_ret").unwrap(), &[Value::Register(dst)])
        .expect("emit op_ret");
    assert_eq!(sub_site.offset(), 0);
    (e.finish().unwrap().bytes, ret_site.offset())
}

#[test]
fn sub_lowering_matches_jit_sub_generator_and_slow_operations() {
    let constants = [RuntimeValue::Scalar(Word::from_i32(5))];
    let (stream_const, resume) = emit_sub_and_ret(-1, -2, K, 0, unknown_types(), Width::Narrow);

    // Unlike op_add, JITSubGenerator never elides positive constant loads:
    // both operands are loaded and guarded, no slow-path reload, always uses scratch.
    let plan = lower_op_sub_at(&stream_const, 0, &LoweringContext::new(&constants)).unwrap();
    assert_eq!(plan.op, BinaryArithOp::Sub);
    assert_eq!(plan.width, Width::Narrow);
    assert_eq!(plan.size, 6);
    assert_eq!(plan.resume_offset, resume);
    assert_eq!(plan.fast_loads, FastOperandLoads::Both);
    assert_eq!(plan.slow_path.reload, None);
    assert_eq!(
        plan.slow_path.operation,
        SlowPathOperation::ValueSubOptimize
    );
    assert!(plan.slow_path.should_repatch);

    let fast = plan.fast_path.as_ref().unwrap();
    assert_eq!(fast.slow_cases.len(), 3);
    assert_eq!(fast.slow_cases[0].kind, SlowCaseKind::LhsNotInt32);
    assert_eq!(fast.slow_cases[1].kind, SlowCaseKind::RhsNotInt32);
    assert_eq!(fast.slow_cases[2].kind, SlowCaseKind::Int32Overflow);
    assert!(fast.steps.contains(&FastPathStep::CheckedSubInt32 {
        lhs: AddInput::Operand(OperandSide::Lhs),
        rhs: AddInput::Operand(OperandSide::Rhs),
        uses_scratch: true,
        slow_case_index: 2,
    }));

    // Int32-only profile -> ValueSubProfiledOptimize, repatch=true.
    let int_profile = [BinaryArithProfile::with_observed_types(
        ObservedType::INT32,
        ObservedType::INT32,
    )];
    let plan_int = lower_op_sub_at(
        &stream_const,
        0,
        &LoweringContext::new(&constants).with_profiles(&int_profile),
    )
    .unwrap();
    assert_eq!(
        plan_int.math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert!(plan_int.slow_path.should_repatch);
    assert_eq!(
        plan_int.slow_path.operation,
        SlowPathOperation::ValueSubProfiledOptimize
    );

    // Double-only profile even with a constant operand -> DeferredDoubleProfile (JITSubGenerator.cpp:49).
    let dbl_profile = [BinaryArithProfile::with_observed_types(
        ObservedType::NUMBER,
        ObservedType::NUMBER,
    )];
    let plan_dbl = lower_op_sub_at(
        &stream_const,
        0,
        &LoweringContext::new(&constants).with_profiles(&dbl_profile),
    )
    .unwrap();
    assert!(plan_dbl.fast_path.is_none());
    assert_eq!(
        plan_dbl.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile)
    );
    assert_eq!(
        plan_dbl.slow_path.operation,
        SlowPathOperation::ValueSubProfiled
    );

    // NonNumber-only profile -> DontGenerate -> ValueSubProfiled / ValueSub.
    let non_num = [BinaryArithProfile::with_observed_types(
        ObservedType::NON_NUMBER,
        ObservedType::NON_NUMBER,
    )];
    let plan_nn = lower_op_sub_at(
        &stream_const,
        0,
        &LoweringContext::new(&constants).with_profiles(&non_num),
    )
    .unwrap();
    assert_eq!(plan_nn.math_ic_result, MathIcInlineResult::DontGenerate);
    assert!(plan_nn.fast_path.is_none());
    assert_eq!(
        plan_nn.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
    );
    assert_eq!(
        plan_nn.slow_path.operation,
        SlowPathOperation::ValueSubProfiled
    );

    let plan_nn_unprof = lower_op_sub_at(
        &stream_const,
        0,
        &LoweringContext::new(&constants)
            .with_profiles(&non_num)
            .with_emit_profiling(false),
    )
    .unwrap();
    assert_eq!(
        plan_nn_unprof.slow_path.operation,
        SlowPathOperation::ValueSub
    );

    // Unlike op_add, static ResultType::string() with an empty profile still generates
    // the Int32 fast path snippet in JITSubGenerator::generateFastPath.
    let (stream_str_type, _) = emit_sub_and_ret(
        -1,
        -2,
        -3,
        0,
        Value::OperandTypes {
            first: ResultType::string().bits(),
            second: ResultType::unknown().bits(),
        },
        Width::Narrow,
    );
    let empty_profile = [BinaryArithProfile::new()];
    let plan_str_type = lower_op_sub_at(
        &stream_str_type,
        0,
        &LoweringContext::new(&[]).with_profiles(&empty_profile),
    )
    .unwrap();
    assert_eq!(
        plan_str_type.math_ic_result,
        MathIcInlineResult::GenerateFullSnippet
    );
    assert!(plan_str_type.fast_path.is_some());
    assert!(!plan_str_type.slow_path.should_repatch);
    assert_eq!(
        plan_str_type.slow_path.operation,
        SlowPathOperation::ValueSubProfiled
    );
}

#[test]
fn independent_sub_fast_path_and_interpreter_comparison_across_widths() {
    let neg_zero = Word::from_number_purified(-0.0);
    let pairs: &[(Word, Word)] = &[
        // Exact Int32 fast-path hits (including boundary i32::MIN and +0 results)
        (Word::from_i32(0), Word::from_i32(0)),
        (Word::from_i32(5), Word::from_i32(5)),
        (Word::from_i32(10), Word::from_i32(3)),
        (Word::from_i32(3), Word::from_i32(10)),
        (Word::from_i32(-1), Word::from_i32(i32::MAX)),
        (Word::from_i32(0), Word::from_i32(i32::MAX)),
        (Word::from_i32(i32::MIN), Word::from_i32(i32::MIN)),
        (Word::from_i32(i32::MAX), Word::from_i32(i32::MAX)),
        (Word::from_i32(i32::MIN), Word::from_i32(0)),
        (Word::from_i32(i32::MAX), Word::from_i32(0)),
        // Exact Int32 subtraction overflows -> fallback
        (Word::from_i32(0), Word::from_i32(i32::MIN)),
        (Word::from_i32(i32::MIN), Word::from_i32(1)),
        (Word::from_i32(i32::MAX), Word::from_i32(-1)),
        (Word::from_i32(i32::MAX), Word::from_i32(i32::MIN)),
        (Word::from_i32(i32::MIN), Word::from_i32(i32::MAX)),
        // Negative zero -> must fail Int32 guard so slow path preserves IEEE sign bit
        (neg_zero, Word::from_i32(0)),
        (Word::from_i32(0), neg_zero),
        (neg_zero, neg_zero),
        (neg_zero, Word::from_i32(1)),
        // Doubles and non-numbers -> fallback
        (
            Word::from_number_purified(5.5),
            Word::from_number_purified(2.25),
        ),
        (Word::nan(), Word::from_i32(1)),
        (
            Word::from_number_purified(f64::INFINITY),
            Word::from_number_purified(f64::INFINITY),
        ),
        (Word::TRUE, Word::from_i32(1)),
        (Word::NULL, Word::from_i32(2)),
        (Word::UNDEFINED, Word::from_i32(1)),
    ];

    let jumps = BTreeMap::new();

    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        let (stream, ret_offset) =
            emit_sub_and_ret(-1, FIRST_ARGUMENT_REGISTER, -2, 0, unknown_types(), width);
        let plan = lower_op_sub_at(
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
            .expect("interpreter executes op_sub");

            let sentinel = Word::from_i32(0x5678);
            let mut jit_locals = [sentinel, rhs];
            let outcome = plan
                .execute_scalar_frame(&mut jit_locals, &args, &[])
                .expect("plan evaluates valid scalars");

            match (lhs.as_i32(), rhs.as_i32()) {
                (Some(a), Some(b)) if a.checked_sub(b).is_some() => {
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
                        panic!("expected overflow fallback for {a} - {b}");
                    };
                    assert_eq!(fb.reason, FallbackReason::Int32Overflow { lhs: a, rhs: b });
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::Int32Overflow);
                    assert_eq!(fb.resume_offset, ret_offset);
                    assert_eq!(jit_locals[0], sentinel);
                    assert!(oracle.is_double());
                }
                (None, _) => {
                    let AddStepOutcome::Fallback(fb) = outcome else {
                        panic!("expected lhs non-int32 fallback for {lhs:?} - {rhs:?}");
                    };
                    assert!(matches!(fb.reason, FallbackReason::LhsNotInt32(_)));
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::LhsNotInt32);
                    assert_eq!(jit_locals[0], sentinel);
                }
                (Some(_), None) => {
                    let AddStepOutcome::Fallback(fb) = outcome else {
                        panic!("expected rhs non-int32 fallback for {lhs:?} - {rhs:?}");
                    };
                    assert!(matches!(fb.reason, FallbackReason::RhsNotInt32(_)));
                    assert_eq!(fb.slow_case.unwrap().kind, SlowCaseKind::RhsNotInt32);
                    assert_eq!(jit_locals[0], sentinel);
                }
            }
        }
    }

    // Verify aliased destination (x = x - x) does not clobber dst on fallback (-0.0 - -0.0).
    let (alias_stream, _) = emit_sub_and_ret(-1, -1, -1, 0, unknown_types(), Width::Narrow);
    let alias_plan = lower_op_sub_at(&alias_stream, 0, &LoweringContext::new(&[])).unwrap();
    let mut locals = [neg_zero];
    assert!(matches!(
        alias_plan
            .execute_scalar_frame(&mut locals, &[], &[])
            .unwrap(),
        AddStepOutcome::Fallback(FallbackMetadata {
            reason: FallbackReason::LhsNotInt32(NonInt32Kind::NegativeZero),
            ..
        })
    ));
    assert_eq!(locals[0], neg_zero);
}

#[test]
fn real_interpreter_observations_for_sub_overflow_neg_zero_entry_and_functions() {
    // Entry script with exact overflow, negative zero (-0 - 0 === -0 and 0 - -0 === +0),
    // and interleaved op_add / op_sub sites.
    let entry_script = compile_js(
        "let min = -2147483648;
         let ov = 0 - min;
         let nz = (-0) - 0;
         let pz = 0 - (-0);
         let ok = (10 + 5) - 3;
         ok;",
    );

    // Cold lowering before execution.
    let cold_subs = lower_script_subs(&entry_script).unwrap();
    assert_eq!(cold_subs.len(), 4);
    assert!(cold_subs.iter().all(|p| p.op == BinaryArithOp::Sub));
    assert!(cold_subs.iter().all(|p| p.profile_snapshot.is_none()));
    assert_eq!(lower_script_arith(&entry_script).unwrap().len(), 5);

    assert_eq!(
        entry_script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(12)
    );

    let warm_subs = lower_script_subs(&entry_script).unwrap();
    assert_eq!(warm_subs.len(), 4);

    // Site 0: `0 - (-2147483648)` -> Int32 operands, Int32Overflow + NonNegZeroDouble.
    let ov_snap = warm_subs[0].profile_snapshot.unwrap();
    assert!(ov_snap.lhs_observed_type().is_only_int32());
    assert!(ov_snap.rhs_observed_type().is_only_int32());
    assert!(ov_snap.observed_results().did_observe_int32_overflow());
    assert!(ov_snap.observed_results().did_observe_non_neg_zero_double());
    assert_eq!(
        warm_subs[0].math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert!(matches!(
        warm_subs[0]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(0)),
                &RuntimeValue::Scalar(Word::from_i32(i32::MIN)),
            )
            .unwrap(),
        AddStepOutcome::Fallback(fb)
            if fb.reason == FallbackReason::Int32Overflow { lhs: 0, rhs: i32::MIN }
    ));

    // Site 1: `(-0) - 0` -> lhs=Number, rhs=Int32, NegZeroDouble result flag!
    let nz_snap = warm_subs[1].profile_snapshot.unwrap();
    assert!(nz_snap.lhs_observed_type().is_only_number());
    assert!(nz_snap.rhs_observed_type().is_only_int32());
    assert!(nz_snap.observed_results().did_observe_neg_zero_double());
    assert!(!nz_snap.observed_results().did_observe_non_neg_zero_double());
    assert_eq!(
        warm_subs[1].math_ic_result,
        MathIcInlineResult::GenerateFullSnippet
    );
    let neg_zero = Word::from_number_purified(-0.0);
    assert!(matches!(
        warm_subs[1]
            .evaluate(
                &RuntimeValue::Scalar(neg_zero),
                &RuntimeValue::Scalar(Word::from_i32(0)),
            )
            .unwrap(),
        AddStepOutcome::Fallback(fb)
            if fb.reason == FallbackReason::LhsNotInt32(NonInt32Kind::NegativeZero)
    ));

    // Confirm interpreter preserves negative zero sign bit on `(-0) - 0` and +0 on `0 - (-0)`.
    let nz_res = compile_js("(-0) - 0;")
        .execute_value(1000)
        .unwrap()
        .as_scalar()
        .unwrap();
    assert_eq!(nz_res.as_number().unwrap().to_bits(), (-0.0f64).to_bits());
    let pz_res = compile_js("0 - (-0);")
        .execute_value(1000)
        .unwrap()
        .as_scalar()
        .unwrap();
    assert_eq!(pz_res.as_number().unwrap().to_bits(), (0.0f64).to_bits());

    // Site 2: `0 - (-0)` -> lhs=Int32, rhs=Number, result is Int32(0) so no double result bits.
    let pz_snap = warm_subs[2].profile_snapshot.unwrap();
    assert!(pz_snap.lhs_observed_type().is_only_int32());
    assert!(pz_snap.rhs_observed_type().is_only_number());
    assert!(!pz_snap.observed_results().did_observe_non_int32());
    assert!(matches!(
        warm_subs[2]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(0)),
                &RuntimeValue::Scalar(neg_zero),
            )
            .unwrap(),
        AddStepOutcome::Fallback(fb)
            if fb.reason == FallbackReason::RhsNotInt32(NonInt32Kind::NegativeZero)
    ));

    // Site 3: `(10 + 5) - 3` -> Int32-only fast path producing 12.
    assert_eq!(
        warm_subs[3]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(15)),
                &RuntimeValue::Scalar(Word::from_i32(3)),
            )
            .unwrap(),
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(12),
            dst: warm_subs[3].dst,
            next_offset: warm_subs[3].resume_offset,
        })
    );

    // Nested functions & closures with independent indices, string coercion, BigInt, and cold sites.
    let fn_script = compile_js(
        "function subInt(a, b) { return (a + 1) - b; }
         function subStr(a, b) { return a - b; }
         function makeSub(base) { return (x) => base - x; }
         function coldSub(a, b) { return a - b; }
         subInt(10, 4);
         subStr('9', '4');
         let fromTwenty = makeSub(20);
         fromTwenty(7);",
    );
    assert_eq!(fn_script.function_count(), 5);
    assert_eq!(
        fn_script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(13)
    );

    let all_subs = lower_script_function_subs(&fn_script).unwrap();
    let all_arith = lower_script_function_arith(&fn_script).unwrap();
    assert_eq!(all_subs.len(), 5);
    assert_eq!(all_arith.len(), 5);

    // fn 0 (subInt): 1 op_add (profile 0) + 1 op_sub (profile 1), both Int32-only.
    assert_eq!(all_arith[0].len(), 2);
    assert_eq!(all_arith[0][0].op, BinaryArithOp::Add);
    assert_eq!(all_arith[0][1].op, BinaryArithOp::Sub);
    assert_eq!(all_subs[0].len(), 1);
    assert_eq!(all_subs[0][0].profile_index, 1);
    assert_eq!(
        all_subs[0][0],
        lower_function_subs(&fn_script, 0).unwrap()[0]
    );
    assert_eq!(all_arith[0], lower_function_arith(&fn_script, 0).unwrap());
    assert_eq!(
        all_subs[0][0].slow_path.operation,
        SlowPathOperation::ValueSubProfiledOptimize
    );

    // fn 1 (subStr): `'9' - '4'` -> NonNumber/NonNumber -> DontGenerate (even though result is 5).
    assert_eq!(all_subs[1].len(), 1);
    assert_eq!(
        all_subs[1][0].math_ic_result,
        MathIcInlineResult::DontGenerate
    );
    assert!(all_subs[1][0].fast_path.is_none());
    assert_eq!(
        all_subs[1][0].slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
    );
    assert!(
        !all_subs[1][0]
            .profile_snapshot
            .unwrap()
            .observed_results()
            .did_observe_non_int32()
    );

    // Hoisted function declarations occupy indices 0..4; the arrow expression inside
    // makeSub is compiled after hoisting at index 4.
    // fn 2 (makeSub) has 0 subs.
    assert!(all_subs[2].is_empty());

    // fn 3 (coldSub): uncalled -> cold (profile_snapshot == None, ValueSubOptimize).
    assert_eq!(all_subs[3].len(), 1);
    assert!(all_subs[3][0].profile_snapshot.is_none());
    assert_eq!(
        all_subs[3][0].slow_path.operation,
        SlowPathOperation::ValueSubOptimize
    );

    // fn 4 (inner arrow closure `base - x`): warm Int32-only.
    assert_eq!(all_subs[4].len(), 1);
    let closure_snap = all_subs[4][0].profile_snapshot.unwrap();
    assert!(closure_snap.lhs_observed_type().is_only_int32());
    assert!(closure_snap.rhs_observed_type().is_only_int32());
    assert_eq!(
        all_subs[4][0].math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert_eq!(
        all_subs[4][0].slow_path.operation,
        SlowPathOperation::ValueSubProfiledOptimize
    );
    assert_eq!(
        all_subs[4][0]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(20)),
                &RuntimeValue::Scalar(Word::from_i32(7)),
            )
            .unwrap(),
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(13),
            dst: all_subs[4][0].dst,
            next_offset: all_subs[4][0].resume_offset,
        })
    );
}

#[test]
fn guards_malformed_op_sub_inputs() {
    let add_bytes = encode(
        OP_ADD,
        &[
            Value::Register(-1),
            Value::Register(-2),
            Value::Register(-3),
            Value::Unsigned(0),
            unknown_types(),
        ],
        Width::Narrow,
    )
    .unwrap();
    assert!(matches!(
        lower_op_sub_at(&add_bytes, 0, &LoweringContext::new(&[])),
        Err(LoweringError::NotOpSub { offset: 0, opcode }) if opcode.name == "op_add"
    ));

    let script = compile_js("function f(a, b) { return a - b; } f(5, 2);");
    assert_eq!(
        lower_function_subs(&script, 1),
        Err(LoweringError::FunctionOutOfRange { index: 1, len: 1 })
    );

    let f_block = script.function_block(0).unwrap();
    let bad_profiles = BlockView::new(
        f_block.bytecode(),
        f_block.constants(),
        f_block.locals(),
        f_block.parameters(),
        &[],
    );
    assert!(matches!(
        lower_block_subs(bad_profiles),
        Err(LoweringError::ProfileOutOfRange {
            profile_index: 0,
            len: 0,
            ..
        })
    ));
}
