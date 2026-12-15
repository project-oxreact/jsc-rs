// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArithMode, BlockId, ByteOffset, CompilationState, CompileOutcome, CompiledDfgPlan,
    ConstantValue, DEFAULT_EVAL_STEP_BUDGET, EvalOutcome, EvalValue, ExitKind, ExitProfile,
    GraphBudget, InvalidationReason, IrOp, NodeId, NodeOrigin, OsrExitDescriptor, OsrExitTable,
    OsrValidationError, SkipReason, SpeculatedType, SpeculationGuardKind, UseKind, ValueRecovery,
    evaluate_compiled_plan, evaluate_ssa_graph, validate_osr_table, validate_ssa_graph,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

/// Run `fn_src` + `call_expr` in the real Rust bytecode interpreter and convert
/// the resulting `RuntimeValue` into an `EvalValue`.
fn run_interpreter(fn_src: &str, call_expr: &str) -> EvalValue {
    let full = format!("{fn_src}\n{call_expr};");
    let program = compile_script(&full);
    let rv = program
        .execute_interpreted_value(200_000)
        .expect("interpreter execution succeeded");
    EvalValue::from_runtime(&rv)
}

/// Compile `fn_src` warmed by `warmup_stmt`, build a `CompiledDfgPlan`, and
/// verify that `original_graph`, `transformed_graph`, and the real interpreter
/// all agree bit-for-bit on `args` (`call_expr`).
fn assert_triple_agreement(
    fn_src: &str,
    warmup_stmt: &str,
    call_expr: &str,
    args: &[EvalValue],
    arg_preds: BTreeMap<i32, SpeculatedType>,
) -> CompiledDfgPlan {
    let warm_src = format!("{fn_src}\n{warmup_stmt}");
    let program = compile_script(&warm_src);
    program
        .execute_interpreted_value(200_000)
        .expect("warmup run");
    let block = program.function_block(0).expect("function 0 block");

    let plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    )
    .expect("compile DFG plan");
    assert!(plan.is_valid());
    validate_ssa_graph(&plan.original_graph).expect("original graph valid");
    validate_ssa_graph(&plan.transformed_graph).expect("transformed graph valid");
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("OSR table valid");

    let interp_val = run_interpreter(fn_src, call_expr);
    let orig_trace = evaluate_ssa_graph(&plan.original_graph, None, args, DEFAULT_EVAL_STEP_BUDGET);
    let trans_trace = evaluate_compiled_plan(&plan, args, DEFAULT_EVAL_STEP_BUDGET);

    let EvalOutcome::Returned(orig_val) = orig_trace.outcome else {
        panic!(
            "original_graph did not return cleanly for `{call_expr}`: {:?}",
            orig_trace.outcome
        );
    };
    let EvalOutcome::Returned(trans_val) = trans_trace.outcome else {
        panic!(
            "transformed_graph did not return cleanly for `{call_expr}`: {:?}",
            trans_trace.outcome
        );
    };

    assert!(
        orig_val.exact_bits_eq(&interp_val),
        "original_graph mismatch for `{call_expr}`: orig={orig_val:?}, interp={interp_val:?}"
    );
    assert!(
        trans_val.exact_bits_eq(&interp_val),
        "transformed_graph mismatch for `{call_expr}`: trans={trans_val:?}, interp={interp_val:?}"
    );
    plan
}

fn int32_arg_preds(count: usize) -> BTreeMap<i32, SpeculatedType> {
    let mut map = BTreeMap::new();
    for i in 0..count {
        map.insert(
            VirtualRegister::Argument(6 + i as u32).offset(),
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        );
    }
    map
}

#[test]
fn differential_small_arithmetic_and_bitwise_functions_match_interpreter() {
    let cases: &[(&str, &str, &str, Vec<EvalValue>, usize)] = &[
        (
            "function f(a, b) { return ((a + b) - 3) * 2; }",
            "f(10, 5); f(1, 2);",
            "f(17, -4)",
            vec![EvalValue::Int32(17), EvalValue::Int32(-4)],
            2,
        ),
        (
            "function f(a, b) { return (a / b) + (a % b); }",
            "f(10, 2); f(8, 4);",
            "f(20, 4)",
            vec![EvalValue::Int32(20), EvalValue::Int32(4)],
            2,
        ),
        (
            "function f(a, b) { return (a ** 3) - b; }",
            "f(2, 1);",
            "f(3, 5)",
            vec![EvalValue::Int32(3), EvalValue::Int32(5)],
            2,
        ),
        (
            "function f(a, b) { return (~a & b) | (a ^ b); }",
            "f(15, 6); f(-3, 9);",
            "f(0x1234, 0x0ff0)",
            vec![EvalValue::Int32(0x1234), EvalValue::Int32(0x0ff0)],
            2,
        ),
        (
            "function f(a, b) { return ((a << 3) >> 1) + (b >>> 2); }",
            "f(7, 40); f(3, 12);",
            "f(11, 255)",
            vec![EvalValue::Int32(11), EvalValue::Int32(255)],
            2,
        ),
        (
            "function f(a) { let x = a; let prev = x++; let next = --x; return prev + next + (-a); }",
            "f(5); f(10);",
            "f(42)",
            vec![EvalValue::Int32(42)],
            1,
        ),
        (
            "function f(a) { return ((-a) | 0) + ((a >>> 0) | 0); }",
            "f(7); f(-5);",
            "f(0)",
            vec![EvalValue::Int32(0)],
            1,
        ),
    ];

    for (fn_src, warmup, call_expr, args, n_args) in cases {
        assert_triple_agreement(fn_src, warmup, call_expr, args, int32_arg_preds(*n_args));
    }
}

#[test]
fn differential_diamond_control_flow_and_constant_folded_branch() {
    let diamond = "function f(a, b) { let r = 0; if (a < b) { r = (a + b) * 2; } else { r = (a - b) | 1; } return r; }";
    assert_triple_agreement(
        diamond,
        "f(1, 5); f(10, 2);",
        "f(3, 9)",
        &[EvalValue::Int32(3), EvalValue::Int32(9)],
        int32_arg_preds(2),
    );
    assert_triple_agreement(
        diamond,
        "f(1, 5); f(10, 2);",
        "f(12, 4)",
        &[EvalValue::Int32(12), EvalValue::Int32(4)],
        int32_arg_preds(2),
    );

    // Constant branch folding removes the dead arm while preserving exact value.
    let folded = "function f(a) { let x = 0; if (2 + 3 === 5) { x = a + 10; } else { x = a - 99; } return x; }";
    let plan = assert_triple_agreement(
        folded,
        "f(7);",
        "f(32)",
        &[EvalValue::Int32(32)],
        int32_arg_preds(1),
    );
    assert!(
        plan.report.branches_folded >= 1,
        "expected constant branch to fold"
    );
    assert!(
        plan.transformed_graph.blocks.iter().any(|b| !b.reachable),
        "dead else block should be marked unreachable after constant branch folding"
    );
}

#[test]
fn differential_loops_nested_loops_and_step_budget() {
    let sum_loop =
        "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; }";
    let plan = assert_triple_agreement(
        sum_loop,
        "sum(5);",
        "sum(20)",
        &[EvalValue::Int32(20)],
        int32_arg_preds(1),
    );
    let trace = evaluate_compiled_plan(&plan, &[EvalValue::Int32(10)], DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(trace.outcome, EvalOutcome::Returned(EvalValue::Int32(45)));
    assert!(
        trace.blocks_visited.len() > 10,
        "loop trace should visit header/body across all iterations"
    );

    // Tight step budget halts cleanly with BudgetExceeded.
    let bounded = evaluate_compiled_plan(&plan, &[EvalValue::Int32(500)], 25);
    assert!(matches!(
        bounded.outcome,
        EvalOutcome::BudgetExceeded { .. }
    ));

    // Countdown with prefix decrement and bitwise mix.
    let countdown = "function mix(n) { let acc = 1; while (n > 0) { acc = ((acc << 1) ^ n) | 1; --n; } return acc; }";
    assert_triple_agreement(
        countdown,
        "mix(4);",
        "mix(12)",
        &[EvalValue::Int32(12)],
        int32_arg_preds(1),
    );

    // Nested while loops with multiple loop-carried locals.
    let nested = "function grid(r, c) { let total = 0; let i = 0; let j = 0; while (i < r) { j = 0; while (j < c) { total = total + (i * c) + j; j++; } i++; } return total; }";
    let nested_plan = assert_triple_agreement(
        nested,
        "grid(2, 2);",
        "grid(4, 5)",
        &[EvalValue::Int32(4), EvalValue::Int32(5)],
        int32_arg_preds(2),
    );
    assert!(
        nested_plan.transformed_graph.loops.len() >= 2,
        "expected >= 2 natural loops in nested grid()"
    );
}

#[test]
fn osr_exit_int32_overflow_recovers_live_frame_invalidates_and_recompiles() {
    let fn_src = "function add(a, b) { return a + b; }";
    let warm_src = format!("{fn_src}\nadd(1, 2); add(10, 20);");
    let program = compile_script(&warm_src);
    program.execute_interpreted_value(10_000).unwrap();
    let block = program.function_block(0).unwrap();

    let mut plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        int32_arg_preds(2),
        GraphBudget::default(),
    )
    .unwrap();
    assert_eq!(plan.generation, 1);
    assert!(plan.is_valid());
    assert!(
        !plan.osr_table.is_empty(),
        "specialized ArithAdd must have OSR exit descriptors"
    );

    // Trigger Int32 overflow: 2147483647 + 1.
    let args = [EvalValue::Int32(i32::MAX), EvalValue::Int32(1)];
    let trace = evaluate_compiled_plan(&plan, &args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = trace.outcome else {
        panic!("expected Int32 Overflow OSR exit, got {:?}", trace.outcome);
    };
    assert_eq!(ev.exit_kind, ExitKind::Overflow);
    assert_eq!(ev.guard, SpeculationGuardKind::Int32Overflow);
    assert!(ev.origin.exit_ok);
    // Live arguments must be recovered accurately in the frame.
    assert!(
        ev.recovered_frame
            .contains(&(VirtualRegister::Argument(6), EvalValue::Int32(i32::MAX))),
        "expected Arg(6) == i32::MAX in recovered_frame: {:?}",
        ev.recovered_frame
    );
    assert!(
        ev.recovered_frame
            .contains(&(VirtualRegister::Argument(7), EvalValue::Int32(1))),
        "expected Arg(7) == 1 in recovered_frame: {:?}",
        ev.recovered_frame
    );

    // Invalidate gen 1 with the observed OSR exit and recompile to gen 2.
    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    assert!(!plan.is_valid());
    let plan2 = plan.recompile(&block, int32_arg_preds(2)).unwrap();
    assert_eq!(plan2.generation, 2);
    assert!(plan2.is_valid());

    // Gen 2 now evaluates (i32::MAX, 1) without exiting and matches original + interpreter!
    let expected = run_interpreter(fn_src, "add(2147483647, 1)");
    assert_eq!(expected, EvalValue::from_js_number(2147483648.0));

    let orig = evaluate_ssa_graph(&plan2.original_graph, None, &args, DEFAULT_EVAL_STEP_BUDGET);
    let trans = evaluate_compiled_plan(&plan2, &args, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(orig.outcome, EvalOutcome::Returned(expected.clone()));
    assert_eq!(trans.outcome, EvalOutcome::Returned(expected));
}

#[test]
fn osr_exit_negative_zero_mul_and_negate_recompile_preserving_sign_bit() {
    // 1. ArithMul negative zero: 0 * -1 => -0.0.
    let mul_src = "function mul(a, b) { return a * b; }";
    let mul_prog = compile_script(&format!("{mul_src}\nmul(2, 3); mul(4, 5);"));
    mul_prog.execute_value(10_000).unwrap();
    let mul_block = mul_prog.function_block(0).unwrap();

    let mut mul_plan = CompiledDfgPlan::compile(
        &mul_block,
        ExitProfile::empty(),
        int32_arg_preds(2),
        GraphBudget::default(),
    )
    .unwrap();
    let mul_args = [EvalValue::Int32(0), EvalValue::Int32(-1)];
    let mul_exit = evaluate_compiled_plan(&mul_plan, &mul_args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = mul_exit.outcome else {
        panic!(
            "expected NegativeZero exit on ArithMul, got {:?}",
            mul_exit.outcome
        );
    };
    assert_eq!(ev.exit_kind, ExitKind::NegativeZero);
    assert_eq!(ev.guard, SpeculationGuardKind::NegativeZero);

    mul_plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let mul_plan2 = mul_plan.recompile(&mul_block, int32_arg_preds(2)).unwrap();
    let interp_neg_zero = run_interpreter(mul_src, "mul(0, -1)");
    assert!(interp_neg_zero.is_neg_zero());
    let mul_re = evaluate_compiled_plan(&mul_plan2, &mul_args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::Returned(val) = mul_re.outcome else {
        panic!(
            "expected Returned(-0.0) after recompile, got {:?}",
            mul_re.outcome
        );
    };
    assert!(val.is_neg_zero());
    assert!(val.exact_bits_eq(&interp_neg_zero));

    // 2. ArithNegate negative zero: -0 => -0.0.
    let neg_src = "function neg(a) { return -a; }";
    let neg_prog = compile_script(&format!("{neg_src}\nneg(5);"));
    neg_prog.execute_value(10_000).unwrap();
    let neg_block = neg_prog.function_block(0).unwrap();

    let mut neg_plan = CompiledDfgPlan::compile(
        &neg_block,
        ExitProfile::empty(),
        int32_arg_preds(1),
        GraphBudget::default(),
    )
    .unwrap();
    let neg_args = [EvalValue::Int32(0)];
    let neg_exit = evaluate_compiled_plan(&neg_plan, &neg_args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(nev) = neg_exit.outcome else {
        panic!(
            "expected NegativeZero exit on ArithNegate, got {:?}",
            neg_exit.outcome
        );
    };
    assert_eq!(nev.exit_kind, ExitKind::NegativeZero);

    neg_plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: nev.origin.semantic,
        kind: nev.exit_kind,
    });
    let neg_plan2 = neg_plan.recompile(&neg_block, int32_arg_preds(1)).unwrap();
    let interp_neg = run_interpreter(neg_src, "neg(0)");
    assert!(interp_neg.is_neg_zero());
    let neg_re = evaluate_compiled_plan(&neg_plan2, &neg_args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::Returned(nval) = neg_re.outcome else {
        panic!(
            "expected Returned(-0.0) after negate recompile, got {:?}",
            neg_re.outcome
        );
    };
    assert!(nval.is_neg_zero());
    assert!(nval.exact_bits_eq(&interp_neg));
}

#[test]
fn osr_exit_uint32_to_number_overflow_recompiles_to_do_overflow() {
    let fn_src = "function u32(a) { return a >>> 0; }";
    let prog = compile_script(&format!("{fn_src}\nu32(7);"));
    prog.execute_value(10_000).unwrap();
    let block = prog.function_block(0).unwrap();

    let mut plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        int32_arg_preds(1),
        GraphBudget::default(),
    )
    .unwrap();
    let args = [EvalValue::Int32(-1)];
    let trace = evaluate_compiled_plan(&plan, &args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = trace.outcome else {
        panic!(
            "expected UInt32ToNumber Overflow exit, got {:?}",
            trace.outcome
        );
    };
    assert_eq!(ev.exit_kind, ExitKind::Overflow);

    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let plan2 = plan.recompile(&block, int32_arg_preds(1)).unwrap();
    let u_node = plan2
        .transformed_graph
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::UInt32ToNumber(_)))
        .expect("UInt32ToNumber alive in gen 2");
    assert_eq!(u_node.arith_mode, ArithMode::DoOverflow);

    let expected = run_interpreter(fn_src, "u32(-1)");
    assert_eq!(expected, EvalValue::from_js_number(4_294_967_295.0));
    let trace2 = evaluate_compiled_plan(&plan2, &args, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(trace2.outcome, EvalOutcome::Returned(expected));
}

#[test]
fn osr_exit_mixed_type_bad_type_deopts_and_recompiles_for_strings_and_bigints() {
    let fn_src = "function add(a, b) { return a + b; }";
    let prog = compile_script(&format!("{fn_src}\nadd(1, 2);"));
    prog.execute_value(10_000).unwrap();
    let block = prog.function_block(0).unwrap();

    let mut plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        int32_arg_preds(2),
        GraphBudget::default(),
    )
    .unwrap();

    // Passing strings into Int32-specialized add triggers BadType OSR exit.
    let str_args = [
        EvalValue::String("hi".to_string()),
        EvalValue::String("!".to_string()),
    ];
    let trace = evaluate_compiled_plan(&plan, &str_args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = trace.outcome else {
        panic!("expected BadType exit for strings, got {:?}", trace.outcome);
    };
    assert_eq!(ev.exit_kind, ExitKind::BadType);
    assert!(matches!(
        ev.guard,
        SpeculationGuardKind::UseKindCheck {
            expected: UseKind::Int32,
            ..
        }
    ));

    // Invalidate & recompile: gen 2 stays generic ValueAdd (Untyped).
    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let plan2 = plan.recompile(&block, BTreeMap::new()).unwrap();

    let str_interp = run_interpreter(fn_src, "add('hi', '!')");
    let str_res = evaluate_compiled_plan(&plan2, &str_args, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(str_res.outcome, EvalOutcome::Returned(str_interp));

    let bi_args = [EvalValue::BigInt(100), EvalValue::BigInt(23)];
    let bi_interp = run_interpreter(fn_src, "add(100n, 23n)");
    let bi_res = evaluate_compiled_plan(&plan2, &bi_args, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(bi_res.outcome, EvalOutcome::Returned(bi_interp));
}

#[test]
fn osr_exit_mid_loop_overflow_recovers_live_loop_registers_and_recompiles() {
    let fn_src = "function grow(n, start) { let s = start; let i = 0; while (i < n) { s = s + 1000000000; i++; } return s; }";
    let prog = compile_script(&format!("{fn_src}\ngrow(2, 0);"));
    prog.execute_value(20_000).unwrap();
    let block = prog.function_block(0).unwrap();

    let mut plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        int32_arg_preds(2),
        GraphBudget::default(),
    )
    .unwrap();

    // 5 iterations of +1_000_000_000 overflows Int32 on iteration 3 (when s == 2_000_000_000, i == 2).
    let args = [EvalValue::Int32(5), EvalValue::Int32(0)];
    let trace = evaluate_compiled_plan(&plan, &args, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = trace.outcome else {
        panic!("expected mid-loop Overflow exit, got {:?}", trace.outcome);
    };
    assert_eq!(ev.exit_kind, ExitKind::Overflow);
    assert!(ev.origin.exit_ok);
    // Recovered frame must carry the exact mid-loop values (s = 2_000_000_000, i = 2, n = 5).
    assert!(
        ev.recovered_frame
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(2_000_000_000)),
        "expected recovered mid-loop s == 2_000_000_000, got {:?}",
        ev.recovered_frame
    );
    assert!(
        ev.recovered_frame
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(2)),
        "expected recovered mid-loop i == 2, got {:?}",
        ev.recovered_frame
    );
    assert!(
        ev.recovered_frame
            .contains(&(VirtualRegister::Argument(6), EvalValue::Int32(5))),
        "expected recovered Arg(6) n == 5, got {:?}",
        ev.recovered_frame
    );

    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let plan2 = plan.recompile(&block, int32_arg_preds(2)).unwrap();
    let expected = run_interpreter(fn_src, "grow(5, 0)");
    assert_eq!(expected, EvalValue::from_js_number(5_000_000_000.0));
    let trace2 = evaluate_compiled_plan(&plan2, &args, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(trace2.outcome, EvalOutcome::Returned(expected));
}

#[test]
fn profile_drift_invalidation_and_explicit_skipped_unsupported_sites() {
    // 1. Profile drift: compile cold plan (profile bits == 0), execute function
    //    in interpreter to populate real profile feedback, then check_profile_drift.
    let prog = compile_script("function f(a, b) { return a + b; } f(1, 2);");
    let block = prog.function_block(0).unwrap();
    let mut cold_plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    assert!(cold_plan.is_valid());
    assert!(!cold_plan.check_profile_drift(&block));

    prog.execute_value(10_000).unwrap();
    assert!(
        cold_plan.check_profile_drift(&block),
        "live interpreter execution must trigger profile drift invalidation"
    );
    assert!(!cold_plan.is_valid());
    let CompilationState::Invalidated { reasons, .. } = &cold_plan.state else {
        panic!("expected Invalidated state");
    };
    assert!(
        reasons
            .iter()
            .any(|r| matches!(r, InvalidationReason::ProfileDrift { old_bits: 0, new_bits, .. } if *new_bits != 0)),
        "expected ProfileDrift reason with non-zero new_bits: {reasons:?}"
    );

    // 2. Explicit skipped site for unsupported property deletion (`op_del_by_val`).
    let del_prog = compile_script("function g(o) { return delete o.x; }");
    let del_block = del_prog.function_block(0).unwrap();
    match CompiledDfgPlan::compile_or_skip(
        &del_block,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    ) {
        CompileOutcome::Skipped { skipped_site, .. } => {
            assert_eq!(skipped_site.reason, SkipReason::UnsupportedOpcode);
            assert_eq!(skipped_site.opcode, "op_del_by_val");
        }
        CompileOutcome::Compiled(_) => {
            panic!("expected property deletion to be explicitly skipped")
        }
    }

    // 3. Explicit skipped site for block-scoped `for (let i = ...)` lexical env.
    let lex_prog = compile_script(
        "function h(n) { let s = 0; for (let i = 0; i < n; i++) { s = s + (() => i)(); } return s; }",
    );
    let lex_block = lex_prog.function_block(0).unwrap();
    match CompiledDfgPlan::compile_or_skip(
        &lex_block,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    ) {
        CompileOutcome::Skipped { skipped_site, .. } => {
            assert_eq!(skipped_site.reason, SkipReason::UnsupportedOpcode);
        }
        CompileOutcome::Compiled(_) => {
            panic!("expected lexical environment loop to be explicitly skipped")
        }
    }
}

#[test]
fn validate_osr_table_rejects_malformed_exit_descriptors() {
    let prog = compile_script("function f(a, b) { return a + b; } f(1, 2);");
    prog.execute_value(10_000).unwrap();
    let block = prog.function_block(0).unwrap();
    let plan = CompiledDfgPlan::compile(
        &block,
        ExitProfile::empty(),
        int32_arg_preds(2),
        GraphBudget::default(),
    )
    .unwrap();
    let graph = &plan.transformed_graph;
    let base_desc = plan.osr_table.descriptors[0].clone();

    // 1. exit_ok == false rejected.
    let mut bad_exit_ok = base_desc.clone();
    bad_exit_ok.origin = bad_exit_ok.origin.with_exit_ok(false);
    let err = validate_osr_table(
        graph,
        &OsrExitTable {
            descriptors: vec![bad_exit_ok],
        },
    )
    .unwrap_err();
    assert!(matches!(err, OsrValidationError::ExitNotAllowed { .. }));

    // 2. Resume offset beyond bytecode end rejected.
    let mut bad_offset = base_desc.clone();
    bad_offset.origin = NodeOrigin::new(999_999);
    let err = validate_osr_table(
        graph,
        &OsrExitTable {
            descriptors: vec![bad_offset],
        },
    )
    .unwrap_err();
    assert!(matches!(
        err,
        OsrValidationError::ResumeOffsetOutOfRange { .. }
    ));

    // 3. Dead / out-of-range recovery node rejected.
    let mut bad_dead = base_desc.clone();
    bad_dead.live_recovery = vec![(
        VirtualRegister::Local(0),
        ValueRecovery::NodeValue(NodeId(99_999)),
    )];
    let err = validate_osr_table(
        graph,
        &OsrExitTable {
            descriptors: vec![bad_dead],
        },
    )
    .unwrap_err();
    assert!(matches!(err, OsrValidationError::DeadRecoveryNode { .. }));

    // 4. Recovery node positioned AT or AFTER exiting node in same block rejected.
    let mut bad_dom = base_desc;
    bad_dom.live_recovery = vec![(
        VirtualRegister::Local(0),
        ValueRecovery::NodeValue(bad_dom.node),
    )];
    let err = validate_osr_table(
        graph,
        &OsrExitTable {
            descriptors: vec![bad_dom],
        },
    )
    .unwrap_err();
    assert!(matches!(
        err,
        OsrValidationError::RecoveryDominanceViolation { .. }
    ));

    // 5. Wrong block claim rejected.
    let mut bad_block = OsrExitDescriptor {
        node: plan.osr_table.descriptors[0].node,
        block: BlockId(99),
        origin: plan.osr_table.descriptors[0].origin,
        exit_kind: ExitKind::Overflow,
        guard: SpeculationGuardKind::Int32Overflow,
        live_recovery: vec![(
            VirtualRegister::Local(0),
            ValueRecovery::Constant(ConstantValue::Undefined),
        )],
    };
    bad_block.origin.for_exit = ByteOffset(0);
    let err = validate_osr_table(
        graph,
        &OsrExitTable {
            descriptors: vec![bad_block],
        },
    )
    .unwrap_err();
    assert!(matches!(err, OsrValidationError::WrongBlock { .. }));
}

/// Bounded differential test comparing the Rust bytecode interpreter, original
/// DFG SSA IR, transformed post-`DFGPlan` DFG SSA IR, and the pinned native
/// JavaScriptCore shell via `$NATIVE_JSC`.
#[test]
#[ignore]
fn native_jsc_differential_end_to_end_arithmetic_diamonds_loops_and_deopts() {
    let jsc = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point to bounded/jsc");

    let cases: &[(&str, &str, &str, Vec<EvalValue>, usize)] = &[
        (
            "function f(a, b) { return ((a + b) * 3) - (a ^ b); }",
            "f(1, 2);",
            "f(17, -9)",
            vec![EvalValue::Int32(17), EvalValue::Int32(-9)],
            2,
        ),
        (
            "function f(a, b) { let r = 0; if (a < b) { r = (a << 2) + b; } else { r = (~a) & b; } return r; }",
            "f(1, 3); f(5, 2);",
            "f(4, 9)",
            vec![EvalValue::Int32(4), EvalValue::Int32(9)],
            2,
        ),
        (
            "function f(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; }",
            "f(4);",
            "f(25)",
            vec![EvalValue::Int32(25)],
            1,
        ),
        (
            "function f(a) { return a >>> 0; }",
            "f(-1);",
            "f(-1)",
            vec![EvalValue::Int32(-1)],
            1,
        ),
        (
            "function f(a, b) { return a * b; }",
            "f(0, -1);",
            "f(0, -1)",
            vec![EvalValue::Int32(0), EvalValue::Int32(-1)],
            2,
        ),
        (
            "function f(a, b) { return a + b; }",
            "f(2147483647, 1);",
            "f(2147483647, 1)",
            vec![EvalValue::Int32(i32::MAX), EvalValue::Int32(1)],
            2,
        ),
    ];

    for (fn_src, warmup, call_expr, args, n_args) in cases {
        // Warm up & compile (allowing one recompile if a speculative guard exits).
        let warm_src = format!("{fn_src}\n{warmup}");
        let program = compile_script(&warm_src);
        program.execute_interpreted_value(100_000).unwrap();
        let block = program.function_block(0).unwrap();
        let mut plan = CompiledDfgPlan::compile(
            &block,
            ExitProfile::empty(),
            int32_arg_preds(*n_args),
            GraphBudget::default(),
        )
        .unwrap();

        let trans_val = match evaluate_compiled_plan(&plan, args, DEFAULT_EVAL_STEP_BUDGET).outcome
        {
            EvalOutcome::Returned(v) => v,
            EvalOutcome::OsrExit(ev) => {
                plan.invalidate(InvalidationReason::OsrExitObserved {
                    origin: ev.origin.semantic,
                    kind: ev.exit_kind,
                });
                let plan2 = plan.recompile(&block, int32_arg_preds(*n_args)).unwrap();
                match evaluate_compiled_plan(&plan2, args, DEFAULT_EVAL_STEP_BUDGET).outcome {
                    EvalOutcome::Returned(v) => v,
                    other => {
                        panic!("unexpected outcome after recompile for `{call_expr}`: {other:?}")
                    }
                }
            }
            other => panic!("unexpected outcome for `{call_expr}`: {other:?}"),
        };

        let EvalOutcome::Returned(orig_val) =
            evaluate_ssa_graph(&plan.original_graph, None, args, DEFAULT_EVAL_STEP_BUDGET).outcome
        else {
            panic!("original_graph did not return for `{call_expr}`");
        };
        let interp_val = run_interpreter(fn_src, call_expr);

        assert!(orig_val.exact_bits_eq(&interp_val));
        assert!(trans_val.exact_bits_eq(&interp_val));

        // Check against bounded native JSC (distinguishing -0 via Object.is).
        let probe =
            format!("{fn_src}\nlet r = {call_expr};\nprint(Object.is(r, -0) ? '-0' : String(r));");
        let output = std::process::Command::new(&jsc)
            .args(["-e", &probe])
            .output()
            .expect("invoke bounded native jsc");
        assert!(
            output.status.success(),
            "native jsc failed for `{call_expr}`: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let jsc_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let trans_str = if trans_val.is_neg_zero() {
            "-0".to_string()
        } else {
            trans_val.to_js_string().unwrap()
        };
        assert_eq!(
            trans_str, jsc_str,
            "DFG transformed IR diverged from native JSC on `{call_expr}`"
        );
    }
}
