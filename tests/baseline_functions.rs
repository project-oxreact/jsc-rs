// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::{
    AddStepOutcome, BinaryArithProfile, DirectSlowReason, FIRST_ARGUMENT_REGISTER,
    FastOperandLoads, FastPathResult, INVALID_VIRTUAL_REGISTER, LoweringError, MathIcInlineResult,
    NonInt32Kind, OP_ADD, OperandReload, OperandSide, ResultType, SlowPathEntry, SlowPathOperation,
    THIS_ARGUMENT_REGISTER, VirtualRegister, lower_block_adds, lower_function_adds,
    lower_script_adds, lower_script_function_adds,
};
use jsc_rs::bytecode::{Value, Width};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::emitter::{Emitter, opcode_id};
use jsc_rs::interpreter::RuntimeValue;
use jsc_rs::values::ValueBits as Word;

fn compile_js(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("script compiles")
}

fn unknown_types() -> Value {
    Value::OperandTypes {
        first: ResultType::unknown().bits(),
        second: ResultType::unknown().bits(),
    }
}

#[test]
fn two_functions_keep_independent_profile_indices_and_constants() {
    let script = compile_js(
        "function first(a, b) {
             let prod = a * b;
             return (prod + a) + 7;
         }
         function second(x, y) {
             return x + y;
         }
         first(3, 4);
         second('hi ', 'there');",
    );

    assert_eq!(script.function_count(), 2);
    let first_block = script.function_block(0).unwrap();
    let second_block = script.function_block(1).unwrap();
    assert_eq!(first_block.parameters(), 2);
    assert_eq!(second_block.parameters(), 2);
    assert_eq!(first_block.arithmetic_profiles().len(), 3);
    assert_eq!(second_block.arithmetic_profiles().len(), 1);

    // Cold lowering: unprofiled Int32 speculation in both functions.
    let cold_all = lower_script_function_adds(&script).unwrap();
    assert_eq!(cold_all.len(), 2);
    assert_eq!(cold_all[0].len(), 2);
    assert_eq!(cold_all[1].len(), 1);
    assert_eq!(cold_all[0], lower_function_adds(&script, 0).unwrap());
    assert_eq!(cold_all[1], lower_function_adds(&script, 1).unwrap());

    // Function 0 has `a * b` at profileIndex 0, so its two `op_add`s occupy 1 and 2.
    assert_eq!(cold_all[0][0].profile_index, 1);
    assert_eq!(cold_all[0][1].profile_index, 2);
    assert_eq!(cold_all[0][1].rhs_operand.as_const_int32(), Some(7));
    assert_eq!(
        cold_all[0][1].fast_loads,
        FastOperandLoads::OnlyLhs {
            elided_rhs_const: 7,
        }
    );
    assert_eq!(
        cold_all[0][1].slow_path.reload,
        Some(OperandReload {
            side: OperandSide::Rhs,
            register: cold_all[0][1].rhs,
            constant_int32: 7,
        })
    );
    // Function 1 has its own profile table starting at index 0.
    assert_eq!(cold_all[1][0].profile_index, 0);
    assert!(
        cold_all
            .iter()
            .flatten()
            .all(|p| p.profile_snapshot.is_none())
    );
    assert!(cold_all.iter().flatten().all(|p| !p.emit_profiling));

    // Execute the script and re-lower both functions with their live profiles.
    let completion = script.execute_value(10_000).unwrap();
    assert_eq!(completion.try_display(64).unwrap(), "hi there");

    let warm_all = lower_script_function_adds(&script).unwrap();
    assert_eq!(warm_all.len(), 2);

    // Function 0 observed Int32 operands at both op_add sites.
    for (i, plan) in warm_all[0].iter().enumerate() {
        let slot = i + 1;
        let site = &first_block.arithmetic_profiles()[slot];
        assert_eq!(plan.profile_index as usize, slot);
        assert_eq!(plan.offset, site.offset());
        assert_eq!(plan.profile_snapshot.unwrap().bits(), site.bits());
        assert!(plan.emit_profiling);
        assert_eq!(plan.math_ic_result, MathIcInlineResult::GeneratedFastPath);
        assert!(plan.fast_path.is_some());
        assert!(plan.slow_path.should_repatch);
        assert_eq!(
            plan.slow_path.operation,
            SlowPathOperation::ValueAddProfiledOptimize
        );
    }
    assert_eq!(
        warm_all[0][1]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(15)),
                &RuntimeValue::Scalar(Word::from_i32(7)),
            )
            .unwrap(),
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(22),
            dst: warm_all[0][1].dst,
            next_offset: warm_all[0][1].resume_offset,
        })
    );

    // Function 1 observed NonNumber/NonNumber (strings) at slot 0 independently of function 0.
    let g_plan = &warm_all[1][0];
    let g_site = &second_block.arithmetic_profiles()[0];
    assert_eq!(g_plan.profile_index, 0);
    assert_eq!(g_plan.offset, g_site.offset());
    assert_eq!(g_plan.profile_snapshot.unwrap().bits(), g_site.bits());
    assert!(g_plan.emit_profiling);
    assert_eq!(g_plan.math_ic_result, MathIcInlineResult::DontGenerate);
    assert!(g_plan.fast_path.is_none());
    assert_eq!(
        g_plan.slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::ObservedNonNumberProfile)
    );
    assert_eq!(
        g_plan.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );
}

#[test]
fn lowers_nested_closures_and_shared_closure_profiles() {
    // 1. Closure capturing an outer local while both outer and inner blocks have op_add.
    let int_closure = compile_js(
        "function makeAdder(base) {
             let shifted = base + 1;
             return function (x) {
                 return shifted + x;
             };
         }
         let add11 = makeAdder(10);
         add11(5);",
    );
    assert_eq!(int_closure.function_count(), 2);
    assert_eq!(lower_script_adds(&int_closure).unwrap().len(), 0);

    // Cold lowering before execution.
    let cold_outer = lower_function_adds(&int_closure, 0).unwrap();
    let cold_inner = lower_function_adds(&int_closure, 1).unwrap();
    assert_eq!(cold_outer.len(), 1);
    assert_eq!(cold_inner.len(), 1);
    assert!(cold_outer[0].profile_snapshot.is_none());
    assert!(cold_inner[0].profile_snapshot.is_none());
    assert_eq!(cold_outer[0].rhs_operand.as_const_int32(), Some(1));
    assert_eq!(cold_inner[0].lhs_operand.as_const_int32(), None);
    assert_eq!(cold_inner[0].rhs_operand.as_const_int32(), None);

    assert_eq!(
        int_closure
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(16)
    );

    let warm_outer = lower_function_adds(&int_closure, 0).unwrap();
    let warm_inner = lower_function_adds(&int_closure, 1).unwrap();
    assert_eq!(
        warm_outer[0].math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert_eq!(
        warm_inner[0].math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert!(
        warm_outer[0]
            .profile_snapshot
            .unwrap()
            .lhs_observed_type()
            .is_only_int32()
    );
    assert!(
        warm_inner[0]
            .profile_snapshot
            .unwrap()
            .lhs_observed_type()
            .is_only_int32()
    );
    assert!(
        warm_inner[0]
            .profile_snapshot
            .unwrap()
            .rhs_observed_type()
            .is_only_int32()
    );
    assert_eq!(
        warm_inner[0]
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(11)),
                &RuntimeValue::Scalar(Word::from_i32(5)),
            )
            .unwrap(),
        AddStepOutcome::FastPath(FastPathResult {
            value: Word::from_i32(16),
            dst: warm_inner[0].dst,
            next_offset: warm_inner[0].resume_offset,
        })
    );

    // 2. Two closure instances created from the same inner function share its profile slot:
    //    one observes Int32, the other observes strings -> mixed GenerateFullSnippet.
    let shared_closure = compile_js(
        "function makeAdder(base) {
             return (x) => base + x;
         }
         let addNum = makeAdder(10);
         let addStr = makeAdder('hi ');
         addNum(5);
         addStr('there');",
    );
    assert_eq!(shared_closure.function_count(), 2);
    assert!(lower_function_adds(&shared_closure, 0).unwrap().is_empty());
    assert_eq!(
        shared_closure
            .execute_value(10_000)
            .unwrap()
            .try_display(64)
            .unwrap(),
        "hi there"
    );

    let inner_plans = lower_function_adds(&shared_closure, 1).unwrap();
    assert_eq!(inner_plans.len(), 1);
    let inner = &inner_plans[0];
    let snapshot = inner.profile_snapshot.unwrap();
    assert!(snapshot.lhs_observed_type().saw_int32());
    assert!(snapshot.lhs_observed_type().saw_non_number());
    assert!(snapshot.rhs_observed_type().saw_int32());
    assert!(snapshot.rhs_observed_type().saw_non_number());
    assert!(snapshot.observed_results().did_observe_non_numeric());
    assert_eq!(
        inner.math_ic_result,
        MathIcInlineResult::GenerateFullSnippet
    );
    assert!(inner.fast_path.is_some());
    assert!(!inner.slow_path.should_repatch);
    assert_eq!(
        inner.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );

    // Fast path still handles Int32 while string operands fall back with NonInt32Kind::String.
    assert!(matches!(
        inner
            .evaluate(
                &RuntimeValue::Scalar(Word::from_i32(10)),
                &RuntimeValue::Scalar(Word::from_i32(5)),
            )
            .unwrap(),
        AddStepOutcome::FastPath(FastPathResult { value, .. }) if value == Word::from_i32(15)
    ));
    let str_hi = RuntimeValue::String("hi ".encode_utf16().collect());
    let str_there = RuntimeValue::String("there".encode_utf16().collect());
    assert!(matches!(
        inner.evaluate(&str_hi, &str_there).unwrap(),
        AddStepOutcome::Fallback(fb)
            if fb.reason == jsc_rs::baseline::FallbackReason::LhsNotInt32(NonInt32Kind::String)
    ));
}

#[test]
fn mixed_cold_and_warm_observations_across_and_within_functions() {
    // Mix warm Int32 function, warm double (-0.0) function, cold uncalled function,
    // cold uncalled closure, and a warm function with both taken and skipped op_add sites.
    let script = compile_js(
        "function warmInt(a, b) { return a + b; }
         function warmDouble(a, b) { return a + b; }
         function coldUnused(a, b) { return a + b; }
         function partial(flag, a, b) {
             let scale = a * b;
             if (flag) {
                 return scale + a;
             }
             return scale + b;
         }
         function makeColdClosure(base) {
             return function (x) { return base + x; };
         }
         warmInt(2, 3);
         warmDouble(-0, 1.5);
         partial(true, 4, 5);",
    );

    assert_eq!(script.function_count(), 6);
    assert_eq!(
        script
            .execute_value(10_000)
            .unwrap()
            .as_scalar()
            .unwrap()
            .as_i32(),
        Some(24)
    );

    let all = lower_script_function_adds(&script).unwrap();
    assert_eq!(all.len(), 6);

    // fn 0: warmInt -> Int32-only GeneratedFastPath.
    assert_eq!(all[0].len(), 1);
    assert!(all[0][0].profile_snapshot.is_some());
    assert_eq!(
        all[0][0].math_ic_result,
        MathIcInlineResult::GeneratedFastPath
    );
    assert!(all[0][0].fast_path.is_some());
    assert_eq!(
        all[0][0].slow_path.operation,
        SlowPathOperation::ValueAddProfiledOptimize
    );

    // fn 1: warmDouble (-0.0 + 1.5) -> Number/Number -> DeferredDoubleProfile.
    assert_eq!(all[1].len(), 1);
    let dbl_snap = all[1][0].profile_snapshot.unwrap();
    assert!(dbl_snap.lhs_observed_type().is_only_number());
    assert!(dbl_snap.rhs_observed_type().is_only_number());
    assert!(all[1][0].fast_path.is_none());
    assert_eq!(
        all[1][0].slow_path.entry,
        SlowPathEntry::DirectSlowCall(DirectSlowReason::DeferredDoubleProfile)
    );

    // fn 2: coldUnused -> never executed, stays cold (profile_snapshot == None).
    assert_eq!(all[2].len(), 1);
    assert!(all[2][0].profile_snapshot.is_none());
    assert!(!all[2][0].emit_profiling);
    assert_eq!(
        all[2][0].slow_path.operation,
        SlowPathOperation::ValueAddOptimize
    );

    // fn 3: partial -> slot 0 is a*b (warm), slot 1 is scale+a (warm Int32),
    //       slot 2 is scale+b (skipped -> snapshotted as empty BinaryArithProfile(0)).
    assert_eq!(all[3].len(), 2);
    let taken = &all[3][0];
    let skipped = &all[3][1];
    assert_eq!(taken.profile_index, 1);
    assert_eq!(skipped.profile_index, 2);
    assert!(
        taken
            .profile_snapshot
            .unwrap()
            .lhs_observed_type()
            .is_only_int32()
    );
    assert!(
        taken
            .profile_snapshot
            .unwrap()
            .rhs_observed_type()
            .is_only_int32()
    );
    assert_eq!(taken.math_ic_result, MathIcInlineResult::GeneratedFastPath);
    assert!(taken.slow_path.should_repatch);
    assert_eq!(
        taken.slow_path.operation,
        SlowPathOperation::ValueAddProfiledOptimize
    );

    assert_eq!(skipped.profile_snapshot, Some(BinaryArithProfile::new()));
    assert!(skipped.emit_profiling);
    assert_eq!(
        skipped.math_ic_result,
        MathIcInlineResult::GenerateFullSnippet
    );
    assert!(skipped.fast_path.is_some());
    assert!(!skipped.slow_path.should_repatch);
    assert_eq!(
        skipped.slow_path.operation,
        SlowPathOperation::ValueAddProfiled
    );

    // fn 4 (makeColdClosure) has no op_add; fn 5 (its inner closure) is cold.
    assert!(all[4].is_empty());
    assert_eq!(all[5].len(), 1);
    assert!(all[5][0].profile_snapshot.is_none());
    assert!(!all[5][0].emit_profiling);
}

#[test]
fn guards_malformed_function_indices_parameter_bounds_and_block_views() {
    let script = compile_js(
        "function one(a) { return a + 10; }
         function two(a, b) { let t = a * b; return t + b; }
         one(5);",
    );
    script.execute_value(10_000).unwrap();

    // 1. Out-of-range function index.
    assert!(script.function_block(2).is_none());
    assert_eq!(
        lower_function_adds(&script, 2),
        Err(LoweringError::FunctionOutOfRange { index: 2, len: 2 })
    );
    assert_eq!(
        lower_function_adds(&script, usize::MAX),
        Err(LoweringError::FunctionOutOfRange {
            index: usize::MAX,
            len: 2,
        })
    );

    let one_block = script.function_block(0).unwrap();
    let two_block = script.function_block(1).unwrap();

    // 2. Overflowing / invalid frame bounds on BlockView.
    let bad_locals = BlockView::new(
        one_block.bytecode(),
        one_block.constants(),
        (1usize << 31) + 1,
        one_block.parameters(),
        one_block.arithmetic_profiles(),
    );
    assert_eq!(
        lower_block_adds(bad_locals),
        Err(LoweringError::InvalidFrameBounds {
            locals: (1usize << 31) + 1,
            parameters: one_block.parameters(),
        })
    );

    let bad_params = BlockView::new(
        one_block.bytecode(),
        one_block.constants(),
        one_block.locals(),
        INVALID_VIRTUAL_REGISTER as usize,
        one_block.arithmetic_profiles(),
    );
    assert_eq!(
        lower_block_adds(bad_params),
        Err(LoweringError::InvalidFrameBounds {
            locals: one_block.locals(),
            parameters: INVALID_VIRTUAL_REGISTER as usize,
        })
    );

    // 3. Parameter register bounds: `this` (5) is allowed when parameters == 0,
    //    formal arg 0 (6) requires parameters >= 1, and arg 1 (7) fails when parameters == 1.
    let mut e_arg = Emitter::new();
    let add_site = e_arg
        .emit_with_min_width(
            OP_ADD,
            &[
                Value::Register(-1),
                Value::Register(THIS_ARGUMENT_REGISTER),
                Value::Register(FIRST_ARGUMENT_REGISTER + 1),
                Value::Unsigned(0),
                unknown_types(),
            ],
            Width::Narrow,
        )
        .unwrap();
    e_arg
        .emit(opcode_id("op_ret").unwrap(), &[Value::Register(-1)])
        .unwrap();
    let arg_code = e_arg.finish().unwrap();
    assert_eq!(add_site.offset(), 0);

    // With parameters == 1, arg limit is 6 + 1 = 7, so register 7 is out of range.
    let arg_oob_view = BlockView::new(&arg_code, &[], 1, 1, &[]);
    assert_eq!(
        lower_block_adds(arg_oob_view),
        Err(LoweringError::RegisterOutOfRange {
            offset: 0,
            register: VirtualRegister::Argument(7),
            limit: 7,
        })
    );

    // `this` (5) is in range even when parameters == 0, while formal arg 0 (6) is rejected.
    let mut e_this = Emitter::new();
    e_this
        .emit_with_min_width(
            OP_ADD,
            &[
                Value::Register(-1),
                Value::Register(THIS_ARGUMENT_REGISTER),
                Value::Register(-1),
                Value::Unsigned(0),
                unknown_types(),
            ],
            Width::Narrow,
        )
        .unwrap();
    e_this
        .emit(opcode_id("op_ret").unwrap(), &[Value::Register(-1)])
        .unwrap();
    let this_code = e_this.finish().unwrap();
    let this_ctx = jsc_rs::baseline::LoweringContext::try_for_block(BlockView::new(
        &this_code,
        &[],
        1,
        0,
        &[],
    ))
    .unwrap();
    assert!(jsc_rs::baseline::lower_stream_adds(&this_code.bytes, &this_ctx).is_ok());

    let mut e_arg0 = Emitter::new();
    e_arg0
        .emit_with_min_width(
            OP_ADD,
            &[
                Value::Register(-1),
                Value::Register(FIRST_ARGUMENT_REGISTER),
                Value::Register(-1),
                Value::Unsigned(0),
                unknown_types(),
            ],
            Width::Narrow,
        )
        .unwrap();
    e_arg0
        .emit(opcode_id("op_ret").unwrap(), &[Value::Register(-1)])
        .unwrap();
    let arg0_code = e_arg0.finish().unwrap();
    assert_eq!(
        lower_block_adds(BlockView::new(&arg0_code, &[], 1, 0, &[])),
        Err(LoweringError::RegisterOutOfRange {
            offset: 0,
            register: VirtualRegister::Argument(FIRST_ARGUMENT_REGISTER as u32),
            limit: FIRST_ARGUMENT_REGISTER as u32,
        })
    );

    // 4. Cold block with missing / truncated arithmetic_profiles still rejects ProfileOutOfRange.
    let truncated_cold = BlockView::new(
        two_block.bytecode(),
        two_block.constants(),
        two_block.locals(),
        two_block.parameters(),
        &[],
    );
    assert!(matches!(
        lower_block_adds(truncated_cold),
        Err(LoweringError::ProfileOutOfRange {
            profile_index: 1,
            len: 0,
            ..
        })
    ));

    // 5. Warm block with truncated arithmetic_profiles rejects ProfileOutOfRange.
    let truncated_warm = BlockView::new(
        one_block.bytecode(),
        one_block.constants(),
        one_block.locals(),
        one_block.parameters(),
        &[],
    );
    assert!(matches!(
        lower_block_adds(truncated_warm),
        Err(LoweringError::ProfileOutOfRange {
            profile_index: 0,
            len: 0,
            ..
        })
    ));

    // 6. Mismatched profile table from another block rejects ProfileOffsetMismatch
    //    (both when warm and when cold).
    let other_warm = compile_js("let a = 1, b = 2; a + b; a + b;");
    other_warm.execute_value(1000).unwrap();
    let other_cold = compile_js("let a = 1, b = 2; a + b; a + b;");
    assert_ne!(
        two_block.arithmetic_profiles()[1].offset(),
        other_warm.arithmetic_profiles()[1].offset()
    );
    let wrong_profiles_warm = BlockView::new(
        two_block.bytecode(),
        two_block.constants(),
        two_block.locals(),
        two_block.parameters(),
        other_warm.arithmetic_profiles(),
    );
    assert_eq!(
        lower_block_adds(wrong_profiles_warm),
        Err(LoweringError::ProfileOffsetMismatch {
            offset: two_block.arithmetic_profiles()[1].offset(),
            profile_index: 1,
            recorded_offset: other_warm.arithmetic_profiles()[1].offset(),
        })
    );
    let wrong_profiles_cold = BlockView::new(
        two_block.bytecode(),
        two_block.constants(),
        two_block.locals(),
        two_block.parameters(),
        other_cold.arithmetic_profiles(),
    );
    assert_eq!(
        lower_block_adds(wrong_profiles_cold),
        Err(LoweringError::ProfileOffsetMismatch {
            offset: two_block.arithmetic_profiles()[1].offset(),
            profile_index: 1,
            recorded_offset: other_cold.arithmetic_profiles()[1].offset(),
        })
    );

    // 7. Mismatched constant pool (shorter constants) rejects ConstantOutOfRange.
    let missing_consts = BlockView::new(
        one_block.bytecode(),
        &[],
        one_block.locals(),
        one_block.parameters(),
        one_block.arithmetic_profiles(),
    );
    assert!(matches!(
        lower_block_adds(missing_consts),
        Err(LoweringError::ConstantOutOfRange { len: 0, .. })
    ));

    // 8. Too-small local bound rejects RegisterOutOfRange.
    let small_locals = BlockView::new(
        one_block.bytecode(),
        one_block.constants(),
        0,
        one_block.parameters(),
        one_block.arithmetic_profiles(),
    );
    assert!(matches!(
        lower_block_adds(small_locals),
        Err(LoweringError::RegisterOutOfRange {
            register: VirtualRegister::Local(_),
            limit: 0,
            ..
        })
    ));
}
