// SPDX-License-Identifier: BSD-3-Clause

//! Focused tests for Stage 8 DFG redundant check elimination and counted-loop
//! bounds check elimination (`perform_redundant_check_elimination`), including
//! before/after `checks_passed` / `CheckInBounds` evidence and soundness guards.

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArrayAccessFeedback, ArrayMode, ArrayShape, CompileOutcome, CompiledDfgPlan, DfgProfileData,
    EffectEvent, EvalHeap, EvalOutcome, EvalValue, ExitKind, ExitProfile, GraphBudget, IrOp,
    SpeculatedType, UseKind, build_function_ssa_graph, evaluate_compiled_plan_with_heap,
    evaluate_ssa_graph_with_heap, validate_osr_table, validate_ssa_graph,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn dense_array_profiles(graph: &jsc_rs::dfg::SsaGraph) -> DfgProfileData {
    let mode = ArrayMode::dense_int32_in_bounds();
    let mut profiles = DfgProfileData::empty();
    for node in &graph.nodes {
        if !node.alive {
            continue;
        }
        match &node.op {
            IrOp::GetArrayLength { .. } | IrOp::GetByVal { .. } | IrOp::PutByVal { .. } => {
                profiles.insert_array(
                    node.origin.semantic,
                    ArrayAccessFeedback::Dense {
                        mode,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::GetById { property, .. } if graph.property_name(*property) == Some("length") => {
                profiles.insert_array(
                    node.origin.semantic,
                    ArrayAccessFeedback::Dense {
                        mode,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            _ => {}
        }
    }
    profiles
}

#[test]
fn narrows_loop_phi_edges_and_eliminates_redundant_type_checks_with_evidence() {
    let source = "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } \
                  for (let k = 0; k < 25; k++) sum(5);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("sum block");
    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        DfgProfileData::empty(),
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };

    assert!(
        plan.report.checks_narrowed >= 4,
        "loop induction/accumulator Int32 edges must narrow to KnownInt32: {:?}",
        plan.report
    );
    validate_ssa_graph(&plan.transformed_graph).expect("valid graph");
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("valid osr");

    // Verify all ArithAdd nodes inside the loop use KnownInt32 edges (no per-iteration Int32 tag checks).
    for node in &plan.transformed_graph.nodes {
        if !node.alive || plan.transformed_graph.block(node.block).loop_depth == 0 {
            continue;
        }
        if let IrOp::ArithAdd(l, r) = node.op {
            assert_eq!(
                l.use_kind,
                UseKind::KnownInt32,
                "loop lhs must be KnownInt32"
            );
            assert_eq!(
                r.use_kind,
                UseKind::KnownInt32,
                "loop rhs must be KnownInt32"
            );
        }
    }

    // Before/after runtime check-count evidence on 50 iterations:
    // Only the incoming argument `n` needs a runtime Int32 check (at most 1 per loop header check).
    let mut heap = EvalHeap::new();
    let trace = evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Int32(50)], &mut heap, 10_000);
    assert_eq!(trace.outcome, EvalOutcome::Returned(EvalValue::Int32(1225)));
    assert!(
        trace.checks_passed <= 55,
        "loop Phis and constants should not run runtime tag checks: checks_passed={}",
        trace.checks_passed
    );

    // Passing a non-Int32 argument `n` must still OSR-exit cleanly on the first check of `n`.
    let mut heap_bad = EvalHeap::new();
    let bad = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::String("not-int".into())],
        &mut heap_bad,
        10_000,
    );
    match bad.outcome {
        EvalOutcome::OsrExit(ev) => assert_eq!(ev.exit_kind, ExitKind::BadType),
        other => panic!("expected BadType OsrExit on non-Int32 n, got {other:?}"),
    }
}

#[test]
fn eliminates_counted_loop_bounds_checks_and_unwraps_property_key() {
    let source = "function sumArr(a) { \
                  let s = 0; let i = 0; \
                  while (i < a.length) { s = s + a[i]; i++; } \
                  return s; } \
                  let arr = [1, 2, 3, 4]; for (let k = 0; k < 25; k++) sumArr(arr);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let initial = build_function_ssa_graph(&script, 0).expect("build ssa");
    let profiles = dense_array_profiles(&initial);

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::ARRAY),
    );
    let block = script.function_block(0).expect("sumArr block");
    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };

    assert!(
        plan.report.guards_hoisted >= 1,
        "CheckArray must hoist to preheader: {:?}",
        plan.report
    );
    assert!(
        plan.report.bounds_checks_eliminated >= 1,
        "counted-loop CheckInBounds(i, a.length) must be eliminated: {:?}",
        plan.report
    );
    validate_ssa_graph(&plan.transformed_graph).expect("valid graph");
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("valid osr");

    // Verify ZERO CheckInBounds and ZERO ToPrimitive(ToPropertyKey) remain alive in the transformed graph!
    let remaining_bounds = plan
        .transformed_graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::CheckInBounds { .. }))
        .count();
    let remaining_to_prop_key = plan
        .transformed_graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::ToPrimitive(_, _)))
        .count();
    assert_eq!(remaining_bounds, 0, "CheckInBounds must be eliminated");
    assert_eq!(
        remaining_to_prop_key, 0,
        "ToPrimitive(ToPropertyKey, i) must be unwrapped and DCE'd"
    );

    // Before/after runtime evidence across 30 array elements (sum 1..=30 = 465).
    let elements: Vec<Option<EvalValue>> = (1..=30).map(|v| Some(EvalValue::Int32(v))).collect();
    let mut heap_before = EvalHeap::new();
    let a_before = heap_before.alloc_array(ArrayShape::Int32, elements.clone(), None, true);
    let before = evaluate_ssa_graph_with_heap(
        &plan.original_graph,
        None,
        &[EvalValue::Array(a_before)],
        &mut heap_before,
        20_000,
    );

    let mut heap_after = EvalHeap::new();
    let a_after = heap_after.alloc_array(ArrayShape::Int32, elements, None, true);
    let after = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::Array(a_after)],
        &mut heap_after,
        20_000,
    );

    assert_eq!(before.outcome, EvalOutcome::Returned(EvalValue::Int32(465)));
    assert_eq!(after.outcome, EvalOutcome::Returned(EvalValue::Int32(465)));
    assert!(
        after.steps < before.steps,
        "eliminating bounds checks + ToPropertyKey must reduce steps: before={} after={}",
        before.steps,
        after.steps
    );
    let bounds_events = after
        .effects
        .iter()
        .filter(|e| {
            matches!(
                e,
                EffectEvent::GuardPassed {
                    guard: "CheckInBounds",
                    ..
                }
            )
        })
        .count();
    assert_eq!(bounds_events, 0, "zero runtime CheckInBounds checks");
    let array_events = after
        .effects
        .iter()
        .filter(|e| {
            matches!(
                e,
                EffectEvent::GuardPassed {
                    guard: "CheckArray",
                    ..
                }
            )
        })
        .count();
    assert_eq!(array_events, 1, "CheckArray runs once in preheader");
}

#[test]
fn preserves_bounds_check_when_index_starts_negative_or_post_increments() {
    // Case A: negative initial index `i = -1` -> MUST keep CheckInBounds!
    let src_neg = "function negStart(a) { \
                   let s = 0; let i = -1; \
                   while (i < a.length) { s = s + a[i]; i++; } \
                   return s; } \
                   let arr = [1, 2, 3]; negStart(arr);";
    let prog_neg = compile_script(src_neg);
    let raw_neg = build_function_ssa_graph(&prog_neg, 0).expect("build negStart");
    let prof_neg = dense_array_profiles(&raw_neg);
    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::ARRAY),
    );
    let blk_neg = prog_neg.function_block(0).expect("negStart block");
    let plan_neg = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &blk_neg,
        prof_neg,
        ExitProfile::empty(),
        arg_preds.clone(),
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };
    assert_eq!(
        plan_neg.report.bounds_checks_eliminated, 0,
        "negative start index must NOT eliminate CheckInBounds"
    );
    let mut heap_neg = EvalHeap::new();
    let a_neg = heap_neg.alloc_array(
        ArrayShape::Int32,
        vec![Some(EvalValue::Int32(10)), Some(EvalValue::Int32(20))],
        None,
        true,
    );
    let res_neg = evaluate_compiled_plan_with_heap(
        &plan_neg,
        &[EvalValue::Array(a_neg)],
        &mut heap_neg,
        10_000,
    );
    match res_neg.outcome {
        EvalOutcome::OsrExit(ev) => assert!(
            matches!(ev.exit_kind, ExitKind::OutOfBounds | ExitKind::BadType),
            "expected OutOfBounds or BadType OsrExit for i = -1, got {:?}",
            ev.exit_kind
        ),
        other => panic!("expected OutOfBounds/BadType OsrExit for i = -1, got {other:?}"),
    }

    // Case B: `i++` BEFORE `a[i]` -> index is `i + 1` (reaches `a.length`), MUST keep CheckInBounds!
    let src_post = "function postInc(a) { \
                    let s = 0; let i = 0; \
                    while (i < a.length) { i++; s = s + a[i]; } \
                    return s; } \
                    let arr = [1, 2, 3]; for (let k = 0; k < 5; k++) postInc(arr);";
    let prog_post = compile_script(src_post);
    prog_post
        .execute_interpreted_value(200_000)
        .expect("warm postInc");
    let raw_post = build_function_ssa_graph(&prog_post, 0).expect("build postInc");
    let prof_post = dense_array_profiles(&raw_post);
    let blk_post = prog_post.function_block(0).expect("postInc block");
    let plan_post = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &blk_post,
        prof_post,
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };
    assert_eq!(
        plan_post.report.bounds_checks_eliminated, 0,
        "post-incremented `a[i]` must NOT eliminate CheckInBounds"
    );
    let mut heap_post = EvalHeap::new();
    let a_post = heap_post.alloc_array(
        ArrayShape::Int32,
        vec![Some(EvalValue::Int32(10)), Some(EvalValue::Int32(20))],
        None,
        true,
    );
    let res_post = evaluate_compiled_plan_with_heap(
        &plan_post,
        &[EvalValue::Array(a_post)],
        &mut heap_post,
        10_000,
    );
    match res_post.outcome {
        EvalOutcome::OsrExit(ev) => assert_eq!(ev.exit_kind, ExitKind::OutOfBounds),
        other => panic!("expected OutOfBounds OsrExit on post-incremented a[i], got {other:?}"),
    }
}

#[test]
fn narrows_repeated_argument_checks_to_known_int32_after_first_dominating_check() {
    let source = "function f(a) { let x = a + 1; let y = a + 2; return x + y; } \
                  for (let k = 0; k < 25; k++) f(k);";
    let script = compile_script(source);
    script.execute_interpreted_value(200_000).expect("warm f");

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("f block");
    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        DfgProfileData::empty(),
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };

    assert!(
        plan.report.checks_narrowed >= 5,
        "repeated argument `a`, constants 1/2, and x/y results must narrow: {:?}",
        plan.report
    );

    // Only ONE runtime type check (on the first use of `a`) executes!
    let mut heap = EvalHeap::new();
    let ok = evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Int32(10)], &mut heap, 1_000);
    assert_eq!(ok.outcome, EvalOutcome::Returned(EvalValue::Int32(23)));
    assert_eq!(
        ok.checks_passed, 1,
        "only the first check on argument `a` should run"
    );

    // Non-Int32 argument still exits cleanly on that single check.
    let mut heap_bad = EvalHeap::new();
    let bad = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::String("bad".into())],
        &mut heap_bad,
        1_000,
    );
    match bad.outcome {
        EvalOutcome::OsrExit(ev) => assert_eq!(ev.exit_kind, ExitKind::BadType),
        other => panic!("expected BadType OsrExit, got {other:?}"),
    }
}
