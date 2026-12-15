// SPDX-License-Identifier: BSD-3-Clause

//! Focused tests for Stage 8 DFG numeric strength reduction, induction-range
//! loop branch folding, precise OSR recovery after algebraic/branch rewrites,
//! and exact VM instruction fuel accounting with before/after evidence.

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    BlockId, CompileOutcome, CompiledDfgPlan, DfgProfileData, EvalHeap, EvalOutcome, EvalValue,
    ExitKind, ExitProfile, GraphBudget, IrOp, SpeculatedType, evaluate_compiled_plan_with_heap,
    evaluate_ssa_graph_with_exact_fuel, evaluate_ssa_graph_with_heap, validate_osr_table,
    validate_ssa_graph,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

#[test]
fn strength_reduces_loop_algebra_and_folds_induction_range_branches_with_evidence() {
    let source = "function specialized(n) { \
                  let s = 0; let i = 0; let t = 0; \
                  while (i < n) { \
                      if (i < 0) { s = s + 999; } \
                      t = (i * 1) + (i * 2) + (i | 0) + (i - i); \
                      s = s + t; \
                      i++; \
                  } \
                  return s; } \
                  for (let k = 0; k < 25; k++) specialized(6);";
    let script = compile_script(source);
    let expected = script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");
    assert_eq!(EvalValue::from_runtime(&expected), EvalValue::Int32(60));

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("specialized block");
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
        plan.report.strength_reductions >= 5,
        "expected i*1, i*2->i+i, i|0, i-i, and i<0 reductions: {:?}",
        plan.report
    );
    assert!(
        plan.report.branches_folded >= 1,
        "induction-range guard `if (i < 0)` must fold away: {:?}",
        plan.report
    );
    validate_ssa_graph(&plan.transformed_graph).expect("valid transformed graph");
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("valid osr table");

    // Verify ZERO ArithMul and ZERO ArithBitwise remain alive in the transformed graph!
    let live_muls = plan
        .transformed_graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::ArithMul(_, _)))
        .count();
    let live_bitops = plan
        .transformed_graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::ArithBitwise(_, _, _)))
        .count();
    assert_eq!(live_muls, 0, "i*1 and i*2 must both be strength-reduced");
    assert_eq!(live_bitops, 0, "i | 0 on KnownInt32 must be eliminated");

    // Before/after evidence on n = 40: sum_{i=0}^{39} 4*i = 4 * 780 = 3120.
    let mut heap_before = EvalHeap::new();
    let before = evaluate_ssa_graph_with_heap(
        &plan.original_graph,
        None,
        &[EvalValue::Int32(40)],
        &mut heap_before,
        50_000,
    );
    let mut heap_after = EvalHeap::new();
    let after =
        evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Int32(40)], &mut heap_after, 50_000);
    assert_eq!(
        before.outcome,
        EvalOutcome::Returned(EvalValue::Int32(3120))
    );
    assert_eq!(after.outcome, EvalOutcome::Returned(EvalValue::Int32(3120)));
    assert!(
        after.steps < before.steps,
        "strength reduction + branch folding must cut dynamic IR steps: before={} after={}",
        before.steps,
        after.steps
    );
    let reachable_before = plan
        .original_graph
        .blocks
        .iter()
        .filter(|b| b.reachable)
        .count();
    let reachable_after = plan
        .transformed_graph
        .blocks
        .iter()
        .filter(|b| b.reachable)
        .count();
    assert!(
        reachable_after < reachable_before,
        "folding `if (i < 0)` must prune the dead branch block: before={reachable_before} after={reachable_after}"
    );
    // Exact VM fuel matches between original and transformed graphs!
    assert_eq!(
        after.vm_fuel, before.vm_fuel,
        "strength reduction and branch folding must preserve exact VM instruction fuel"
    );
}

#[test]
fn strength_reduced_mul_by_two_still_exits_precisely_on_int32_overflow() {
    // `x * 2` rewritten to `x + x` with `CheckOverflow` MUST still OSR-exit on
    // `1_500_000_000 * 2` (overflowing i32::MAX) with exact recovered locals!
    let source = "function dbl(x) { let y = x + 0; return y * 2; } \
                  for (let k = 0; k < 25; k++) dbl(k);";
    let script = compile_script(source);
    script.execute_interpreted_value(200_000).expect("warm dbl");

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("dbl block");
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
        plan.report.strength_reductions >= 1,
        "expected y * 2 -> y + y reduction: {:?}",
        plan.report
    );

    let mut heap_ok = EvalHeap::new();
    let ok = evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Int32(21)], &mut heap_ok, 1_000);
    assert_eq!(ok.outcome, EvalOutcome::Returned(EvalValue::Int32(42)));

    let mut heap_ovf = EvalHeap::new();
    let ovf = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::Int32(1_500_000_000)],
        &mut heap_ovf,
        1_000,
    );
    match ovf.outcome {
        EvalOutcome::OsrExit(ev) => {
            assert_eq!(ev.exit_kind, ExitKind::Overflow);
            assert!(
                ev.recovered_frame
                    .iter()
                    .any(|(_, v)| *v == EvalValue::Int32(1_500_000_000)),
                "recovered frame must retain pre-overflow value: {:?}",
                ev.recovered_frame
            );
        }
        other => panic!("expected Overflow OsrExit on 1_500_000_000 * 2, got {other:?}"),
    }
}

#[test]
fn exact_vm_fuel_stops_at_identical_pc_across_original_and_optimized_graphs() {
    let source = "function loopWork(n) { \
                  let s = 0; let i = 0; \
                  while (i < n) { \
                      if (i < 0) { s = s + 10; } \
                      s = s + (i * 2) + (i & -1); \
                      i++; \
                  } \
                  return s; } \
                  for (let k = 0; k < 25; k++) loopWork(5);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm loopWork");

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("loopWork block");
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

    let mut h1 = EvalHeap::new();
    let full_orig = evaluate_ssa_graph_with_exact_fuel(
        &plan.original_graph,
        None,
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(12)],
        &[],
        &mut h1,
        10_000,
    );
    let mut h2 = EvalHeap::new();
    let full_opt = evaluate_ssa_graph_with_exact_fuel(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(12)],
        &[],
        &mut h2,
        10_000,
    );
    assert_eq!(full_orig.outcome, full_opt.outcome);
    assert_eq!(full_orig.vm_fuel, full_opt.vm_fuel);
    assert!(full_opt.steps < full_orig.steps);

    // Exhaustive fuel sweep 0..=full_opt.vm_fuel: every single budget must agree
    // on success vs BudgetExceeded AND exact bytecode PC!
    for fuel in 0..=full_opt.vm_fuel {
        let mut ho = EvalHeap::new();
        let orig = evaluate_ssa_graph_with_exact_fuel(
            &plan.original_graph,
            None,
            BlockId(0),
            None,
            &EvalValue::Undefined,
            &[EvalValue::Int32(12)],
            &[],
            &mut ho,
            fuel,
        );
        let mut ht = EvalHeap::new();
        let opt = evaluate_ssa_graph_with_exact_fuel(
            &plan.transformed_graph,
            Some(&plan.osr_table),
            BlockId(0),
            None,
            &EvalValue::Undefined,
            &[EvalValue::Int32(12)],
            &[],
            &mut ht,
            fuel,
        );
        assert_eq!(
            opt.vm_fuel, orig.vm_fuel,
            "vm_fuel mismatch at budget={fuel}"
        );
        assert_eq!(
            opt.budget_exceeded_pc, orig.budget_exceeded_pc,
            "budget_exceeded_pc mismatch at budget={fuel}"
        );
        if fuel == full_opt.vm_fuel {
            assert_eq!(opt.outcome, full_orig.outcome);
        } else {
            assert!(
                matches!(opt.outcome, EvalOutcome::BudgetExceeded { .. }),
                "expected BudgetExceeded at fuel={fuel}"
            );
        }
    }
}
