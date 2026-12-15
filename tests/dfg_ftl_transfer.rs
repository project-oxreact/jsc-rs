// SPDX-License-Identifier: BSD-3-Clause

//! Focused tests for Stage 8 checked DFG-to-FTL integer-loop transfer
//! (`src/dfg/ftl_transfer.rs`), proving origin, fuel, and state equivalence
//! directly from optimized `CompiledDfgPlan` SSA graphs without bytecode
//! reparsing.

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    BlockId, CompileOutcome, CompiledDfgPlan, DfgProfileData, EvalHeap, EvalOutcome, EvalValue,
    ExitKind, ExitProfile, GraphBudget, InvalidationReason, SpeculatedType, TransferEvalOutcome,
    TransferOp, TransferRefusal, evaluate_checked_transfer, evaluate_ssa_graph_with_exact_fuel,
    extract_checked_integer_loop_transfer, extract_checked_integer_transfer,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn compile_int32_plan(source: &str, params: usize, exit_profile: ExitProfile) -> CompiledDfgPlan {
    let script = compile_script(source);
    script
        .execute_interpreted_value(500_000)
        .expect("warm script");
    let mut arg_preds = BTreeMap::new();
    for p in 0..params {
        arg_preds.insert(
            VirtualRegister::Argument(6 + p as u32).offset(),
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        );
    }
    let block = script.function_block(0).expect("function 0");
    match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        DfgProfileData::empty(),
        exit_profile,
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(plan) => *plan,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    }
}

#[test]
fn transfers_optimized_integer_loop_directly_without_reparsing() {
    // Warm within <= 2048 iterations.
    let source = "function spec(n) { \
                  let s = 0; let i = 0; \
                  while (i < n) { \
                      if (i < 0) { s = s + 999; } \
                      s = s + (i * 1) + (i * 2) + (i | 0); \
                      i++; \
                  } \
                  return s; } \
                  for (let k = 0; k < 25; k++) spec(6);";
    let plan = compile_int32_plan(source, 1, ExitProfile::empty());
    assert!(plan.report.strength_reductions >= 3);
    assert!(plan.report.branches_folded >= 1);

    let transfer =
        extract_checked_integer_loop_transfer(&plan).expect("optimized integer loop must transfer");
    transfer
        .verify_invariants()
        .expect("transfer invariants must hold");
    assert!(transfer.has_loop());

    // Proof that transfer came directly from the OPTIMIZED SSA graph (NOT reparsed bytecode):
    // i*1, i*2->i+i, and i|0 were eliminated/reduced before transfer, and dead `if (i < 0)` pruned!
    assert!(
        transfer.nodes().iter().all(|n| !matches!(
            n.op,
            TransferOp::CheckedMul { .. } | TransferOp::Bitwise(..)
        )),
        "transfer must reflect DFG strength reduction without reparsing bytecode"
    );
    assert!(
        transfer.blocks().len() < plan.original_graph.blocks.len(),
        "dead folded branch block must not exist in transferred graph"
    );

    // Compare full execution & exact VM fuel against exact-fuel SSA evaluator.
    let mut heap = EvalHeap::new();
    let ssa = evaluate_ssa_graph_with_exact_fuel(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(25)],
        &[],
        &mut heap,
        50_000,
    );
    let xfer = evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(25)], 50_000);
    // sum_{i=0}^{24} 4*i = 4 * 300 = 1200.
    assert_eq!(ssa.outcome, EvalOutcome::Returned(EvalValue::Int32(1200)));
    assert_eq!(
        xfer.outcome,
        TransferEvalOutcome::Return(EvalValue::Int32(1200))
    );
    assert_eq!(xfer.vm_fuel_used, ssa.vm_fuel);
    assert!(xfer.backedges >= 25);

    // Exhaustive exact fuel sweep 0..=ssa.vm_fuel: identical BudgetExceeded(pc) at every single budget!
    for fuel in 0..=ssa.vm_fuel {
        let mut h = EvalHeap::new();
        let ssa_step = evaluate_ssa_graph_with_exact_fuel(
            &plan.transformed_graph,
            Some(&plan.osr_table),
            BlockId(0),
            None,
            &EvalValue::Undefined,
            &[EvalValue::Int32(25)],
            &[],
            &mut h,
            fuel,
        );
        let xfer_step =
            evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(25)], fuel);
        if fuel == ssa.vm_fuel {
            assert_eq!(
                xfer_step.outcome,
                TransferEvalOutcome::Return(EvalValue::Int32(1200))
            );
            assert_eq!(xfer_step.remaining_fuel, 0);
        } else {
            assert_eq!(
                xfer_step.outcome,
                TransferEvalOutcome::BudgetExceeded {
                    pc: ssa_step.budget_exceeded_pc.expect("ssa exceeded pc"),
                },
                "exact BudgetExceeded(pc) mismatch at fuel={fuel}"
            );
        }
    }
}

#[test]
fn guard_failure_and_side_exit_recovery_match_osr_table_and_refund_fuel() {
    let source = "function grow(n) { \
                  let s = 0; let i = 0; \
                  while (i < n) { s = s + 1500000; i++; } \
                  return s; } \
                  for (let k = 0; k < 25; k++) grow(5);";
    let plan = compile_int32_plan(source, 1, ExitProfile::empty());
    let transfer = extract_checked_integer_loop_transfer(&plan).expect("grow loop must transfer");

    // 1. Entry parameter guard failure spends ZERO fuel and leaves registers untouched.
    let bad_guard = evaluate_checked_transfer(
        &transfer,
        None,
        &[],
        &[EvalValue::String("not-int".into())],
        10_000,
    );
    assert_eq!(
        bad_guard.outcome,
        TransferEvalOutcome::GuardFailed { param_index: 0 }
    );
    assert_eq!(bad_guard.vm_fuel_used, 0);
    assert_eq!(bad_guard.remaining_fuel, 10_000);

    // 2. Mid-loop Int32 overflow side exit (at i = 1431 -> 1432, <= 2048 iterations):
    // must match SSA evaluator's exact PC, recovered locals, and exact refunded fuel!
    let mut heap = EvalHeap::new();
    let ssa_ovf = evaluate_ssa_graph_with_exact_fuel(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(1600)],
        &[],
        &mut heap,
        200_000,
    );
    let xfer_ovf =
        evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(1600)], 200_000);
    let EvalOutcome::OsrExit(ssa_ev) = ssa_ovf.outcome else {
        panic!("expected SSA OsrExit, got {:?}", ssa_ovf.outcome);
    };
    let TransferEvalOutcome::SideExit {
        pc,
        kind,
        dfg_node,
        recovered_locals,
        ..
    } = xfer_ovf.outcome
    else {
        panic!("expected transfer SideExit, got {:?}", xfer_ovf.outcome);
    };
    assert_eq!(kind, ExitKind::Overflow);
    assert_eq!(pc, ssa_ev.origin.for_exit.0);
    assert_eq!(dfg_node, ssa_ev.node);
    assert_eq!(
        xfer_ovf.vm_fuel_used, ssa_ovf.vm_fuel,
        "side-exit refunded VM fuel must match exact SSA pre-exit fuel"
    );
    // Verify every recovered local matches the SSA OSR exit frame.
    for &(slot, ref val) in &recovered_locals {
        let ssa_val = ssa_ev
            .recovered_frame
            .iter()
            .find(|(vr, _)| *vr == VirtualRegister::Local(slot))
            .map(|(_, v)| v.clone());
        assert_eq!(
            ssa_val.as_ref(),
            Some(val),
            "local r{slot} recovery mismatch on overflow side exit"
        );
    }
    assert!(
        recovered_locals
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(1431)),
        "expected loop counter i = 1431 in recovered locals: {recovered_locals:?}"
    );
}

#[test]
fn refuses_invalidated_and_object_plans_and_transfers_double_widened_loops() {
    // 1. Invalidated plan -> TransferRefusal::InvalidPlan.
    let loop_src = "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } \
                    for (let k = 0; k < 25; k++) sum(5);";
    let mut plan = compile_int32_plan(loop_src, 1, ExitProfile::empty());
    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: jsc_rs::dfg::ByteOffset(0),
        kind: ExitKind::Overflow,
    });
    assert_eq!(
        extract_checked_integer_loop_transfer(&plan),
        Err(TransferRefusal::InvalidPlan)
    );

    // 2. Double-widened plan (after an Overflow exit was recorded at the add
    //    site) now transfers through the mixed numeric path instead of being
    //    refused: Double arithmetic, Double phis, and Int32->Double widening
    //    are all proven exact.
    let mut wide_exit = ExitProfile::empty();
    let fresh = compile_int32_plan(loop_src, 1, ExitProfile::empty());
    for desc in &fresh.osr_table.descriptors {
        if desc.exit_kind == ExitKind::Overflow {
            wide_exit.record(desc.origin.semantic, ExitKind::Overflow);
        }
    }
    let widened = compile_int32_plan(loop_src, 1, wide_exit);
    let widened_xfer = extract_checked_integer_loop_transfer(&widened)
        .expect("double-widened loop must transfer through mixed numeric support");
    assert!(
        widened_xfer
            .nodes()
            .iter()
            .any(|n| n.rep == jsc_rs::dfg::TransferRep::Double),
        "widened loop must lower at least one Double node"
    );
    let mut heap = EvalHeap::new();
    let ssa = evaluate_ssa_graph_with_exact_fuel(
        &widened.transformed_graph,
        Some(&widened.osr_table),
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(5)],
        &[],
        &mut heap,
        50_000,
    );
    let xfer = evaluate_checked_transfer(&widened_xfer, None, &[], &[EvalValue::Int32(5)], 50_000);
    let EvalOutcome::Returned(expected) = ssa.outcome else {
        panic!("expected widened SSA return, got {:?}", ssa.outcome);
    };
    let TransferEvalOutcome::Return(actual) = xfer.outcome else {
        panic!("expected widened transfer return, got {:?}", xfer.outcome);
    };
    assert!(actual.exact_bits_eq(&expected));
    assert_eq!(xfer.vm_fuel_used, ssa.vm_fuel);

    // 3. Straight-line Int32 function: loop-only extractor refuses with NoIntegerLoop,
    // general extractor accepts cleanly!
    let straight_src =
        "function add(a, b) { return a + b; } for (let k = 0; k < 25; k++) add(1, 2);";
    let straight = compile_int32_plan(straight_src, 2, ExitProfile::empty());
    assert_eq!(
        extract_checked_integer_loop_transfer(&straight),
        Err(TransferRefusal::NoIntegerLoop)
    );
    let straight_xfer = extract_checked_integer_transfer(&straight)
        .expect("general extractor accepts straight Int32");
    assert!(!straight_xfer.has_loop());
    let res = evaluate_checked_transfer(
        &straight_xfer,
        None,
        &[],
        &[EvalValue::Int32(19), EvalValue::Int32(23)],
        1_000,
    );
    assert_eq!(
        res.outcome,
        TransferEvalOutcome::Return(EvalValue::Int32(42))
    );

    // 4. Property/object loop -> UnsupportedOp.
    let obj_src = "function prop(o, n) { let s = 0; let i = 0; while (i < n) { s = s + o.x; i++; } return s; } \
                   let obj = { x: 3 }; for (let k = 0; k < 10; k++) prop(obj, 4);";
    let obj_plan = compile_int32_plan(obj_src, 2, ExitProfile::empty());
    assert!(
        matches!(
            extract_checked_integer_loop_transfer(&obj_plan),
            Err(TransferRefusal::UnsupportedOp(_))
        ),
        "property-access loop must be explicitly refused"
    );
}

#[test]
fn loop_osr_entry_and_div_negzero_side_exits_preserve_exact_state_and_fuel() {
    // 1. Loop OSR entry directly at `op_loop_hint` block head with seeded locals.
    let loop_src = "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } \
                    for (let k = 0; k < 25; k++) sum(5);";
    let plan = compile_int32_plan(loop_src, 1, ExitProfile::empty());
    let transfer = extract_checked_integer_loop_transfer(&plan).expect("sum loop must transfer");
    assert!(
        !transfer.osr_entry_pcs().is_empty(),
        "loop_hint block head must expose an OSR entry PC"
    );
    let osr_pc = transfer.osr_entry_pcs()[0];
    let osr_block = transfer
        .blocks()
        .iter()
        .find(|b| b.loop_hint_pc == Some(osr_pc))
        .expect("osr block");
    // Seed live locals matching the loop body head (s = 10, i = 5; any live
    // boolean comparison slot is true on entry to the loop body) and run to n = 10:
    // 10 + (5 + 6 + 7 + 8 + 9) = 45.
    let mut locals = vec![EvalValue::Undefined; transfer.num_locals()];
    let mut phi_slots: Vec<usize> = Vec::new();
    for (slot, opt_n) in osr_block.head_locals.iter().enumerate() {
        let Some(n_idx) = *opt_n else {
            continue;
        };
        match transfer.nodes()[n_idx].op {
            TransferOp::Phi { .. } => phi_slots.push(slot),
            _ if transfer.nodes()[n_idx].rep == jsc_rs::dfg::TransferRep::Boolean => {
                locals[slot] = EvalValue::Boolean(true);
            }
            _ => locals[slot] = EvalValue::Int32(0),
        }
    }
    phi_slots.sort_unstable();
    assert_eq!(phi_slots.len(), 2, "expected s and i phis at loop head");
    locals[phi_slots[0]] = EvalValue::Int32(10);
    locals[phi_slots[1]] = EvalValue::Int32(5);
    let osr_res = evaluate_checked_transfer(
        &transfer,
        Some(osr_pc),
        &locals,
        &[EvalValue::Int32(10)],
        10_000,
    );
    assert_eq!(
        osr_res.outcome,
        TransferEvalOutcome::Return(EvalValue::Int32(45))
    );
    assert!(osr_res.vm_fuel_used > 0);

    // 2. CheckedNegate negative-zero side exit (`-0`) on a loop returning `-x`.
    let neg_src = "function negLoop(a, n) { let r = 0; let i = 0; while (i < n) { r = -a; i++; } return r; } \
                   for (let k = 0; k < 25; k++) negLoop(3, 3);";
    let neg_plan = compile_int32_plan(neg_src, 2, ExitProfile::empty());
    let neg_xfer = extract_checked_integer_loop_transfer(&neg_plan).expect("negLoop transfers");
    let neg_zero = evaluate_checked_transfer(
        &neg_xfer,
        None,
        &[],
        &[EvalValue::Int32(0), EvalValue::Int32(3)],
        10_000,
    );
    match neg_zero.outcome {
        TransferEvalOutcome::SideExit { kind, .. } => assert_eq!(kind, ExitKind::NegativeZero),
        other => panic!("expected NegativeZero SideExit for -0, got {other:?}"),
    }
}

#[cfg(feature = "dfg-tier")]
mod tier_transfer {
    use super::*;
    use jsc_rs::dfg::{CheckedTransferBackend, DfgTier, ReferenceTransferCompiler};

    const BUDGET: usize = 2_000_000;

    fn minimal_interpreter_budget(source: &str) -> (usize, jsc_rs::compiler::RuntimeValue) {
        let expected = compile_script(source)
            .execute_interpreted_value(BUDGET)
            .expect("interpreter execution");
        let mut lo = 0usize;
        let mut hi = BUDGET;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if compile_script(source)
                .execute_interpreted_value(mid)
                .is_ok()
            {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        (lo, expected)
    }

    #[test]
    fn dfg_tier_executes_checked_transfer_loops_with_exact_fuel_and_guard_recovery() {
        // Warm with <= 2048 total iterations, execute through CheckedTransferBackend,
        // hit a non-Int32 argument guard exit without invalidating the loop, and
        // continue executing subsequent Int32 calls through the transferred code.
        let source = "function spec(n) { \
                      let s = 0; let i = 0; \
                      while (i < n) { \
                          if (i < 0) { s = s + 999; } \
                          s = s + (i * 1) + (i * 2) + (i | 0); \
                          i++; \
                      } \
                      return s; } \
                      let r = 0; \
                      for (let k = 0; k < 400; k++) r = spec(2); \
                      r = r + spec('4'); \
                      r = r + spec(25); \
                      r;";
        let (min_budget, expected) = minimal_interpreter_budget(source);

        let script = compile_script(source);
        let backend = CheckedTransferBackend::new(Box::new(ReferenceTransferCompiler));
        let counters = backend.counters_handle();
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));
        let actual = tier
            .execute_value(min_budget)
            .expect("dfg transfer tier must succeed at exact minimal budget");
        assert_eq!(actual, expected);

        let c = counters.borrow().clone();
        assert!(c.accepted >= 1, "expected accepted integer loop: {c:?}");
        assert!(c.entries > 0 && c.returns == c.entries, "{c:?}");
        assert!(
            c.guard_exits >= 1,
            "non-Int32 call spec('4') must trigger guard exit and interpreter fallback: {c:?}"
        );
        assert_eq!(
            tier.stats().invalidations,
            0,
            "entry guard failure must not invalidate the Int32 loop plan: {:?}",
            tier.stats()
        );

        // Tight budget below minimal interpreter budget must stop at exact same PC!
        for delta in [1usize, 5, 29] {
            let budget = min_budget - delta;
            let interp_err = compile_script(source)
                .execute_interpreted_value(budget)
                .expect_err("interpreter must exceed budget");
            let s2 = compile_script(source);
            let b2 = CheckedTransferBackend::new(Box::new(ReferenceTransferCompiler));
            let mut t2 = DfgTier::new(&s2).with_backend(Box::new(b2));
            let tier_err = t2
                .execute_value(budget)
                .expect_err("transfer tier must exceed budget");
            assert_eq!(tier_err, interp_err, "exact PC mismatch at delta={delta}");
        }
    }

    #[test]
    fn dfg_tier_transfer_handles_loop_osr_side_exit_invalidation_and_interpreter_fallback() {
        // 1. Hot loop OSR + mid-loop overflow side exit -> exact local recovery ->
        //    invalidation -> recompile to a Double-widened mixed plan that now
        //    transfers and finishes the loop natively.
        let source = "function grow(n) { \
                      let s = 0; let i = 0; \
                      while (i < n) { s = s + 1500000; i++; } \
                      return s; } \
                      grow(1600);";
        let (min_budget, expected) = minimal_interpreter_budget(source);

        let script = compile_script(source);
        let backend = CheckedTransferBackend::new(Box::new(ReferenceTransferCompiler));
        let counters = backend.counters_handle();
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));
        let actual = tier
            .execute_value(min_budget)
            .expect("osr + side exit + fallback must succeed at exact minimal budget");
        assert_eq!(actual, expected);

        let c = counters.borrow().clone();
        assert!(c.accepted >= 1, "initial Int32 loop must transfer: {c:?}");
        assert!(c.osr_entries >= 1, "loop must enter via OSR: {c:?}");
        assert!(c.side_exits >= 1, "overflow must trigger side exit: {c:?}");
        assert!(
            c.accepted >= 2,
            "recompiled Double-widened plan must transfer through the mixed path: {c:?}"
        );
        assert!(
            tier.stats().invalidations >= 1 && tier.stats().osr_exits >= 1,
            "side exit must record invalidation and osr_exit: {:?}",
            tier.stats()
        );

        // 2. Explicit refusal of non-loop / object scripts retains exact interpreter fallback.
        let non_loop = "function add(a, b) { return a + b; } \
                        let r = 0; for (let k = 0; k < 1200; k++) r = add(k, 1); r;";
        let expected_nl = compile_script(non_loop)
            .execute_interpreted_value(BUDGET)
            .unwrap();
        let script_nl = compile_script(non_loop);
        let backend_nl = CheckedTransferBackend::new(Box::new(ReferenceTransferCompiler));
        let counters_nl = backend_nl.counters_handle();
        let mut tier_nl = DfgTier::new(&script_nl).with_backend(Box::new(backend_nl));
        assert_eq!(tier_nl.execute_value(BUDGET).unwrap(), expected_nl);
        let c_nl = counters_nl.borrow().clone();
        assert!(
            c_nl.refused >= 1 && c_nl.accepted == 0,
            "straight-line function must be refused by loop-only transfer: {c_nl:?}"
        );
    }
}

#[cfg(all(
    feature = "baseline-jit",
    feature = "dfg-tier",
    target_os = "linux",
    target_arch = "x86_64"
))]
mod native_ftl_transfer {
    use super::*;
    use jsc_rs::b3::Opcode as B3Op;
    use jsc_rs::dfg::{
        CheckedTransferBackend, DfgTier, ExitProfile, extract_checked_integer_loop_transfer,
    };
    use jsc_rs::ftl::{FtlNativeTransferCompiler, compile_checked_transfer};
    use jsc_rs::interpreter::RuntimeValue;
    use std::sync::atomic::AtomicBool;

    const NATIVE_BUDGET: usize = 2_000_000;

    fn minimal_interpreter_budget(source: &str) -> (usize, RuntimeValue) {
        let expected = compile_script(source)
            .execute_interpreted_value(NATIVE_BUDGET)
            .expect("interpreter must succeed within budget");
        let mut lo = 1usize;
        let mut hi = NATIVE_BUDGET;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if compile_script(source)
                .execute_interpreted_value(mid)
                .is_ok()
            {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        (lo, expected)
    }

    #[test]
    fn optimized_dfg_loop_lowers_to_native_x86_without_reparsing_bytecode() {
        // Strength reduction converts `i * 2` -> `i + i`, removes `i * 1` and
        // `i | 0`, and folds `if (i < 0)` dead branch. The native FTL adapter
        // must compile the optimized SSA graph directly so the emitted B3
        // procedure contains ZERO CheckMul / BitOr operations.
        let source = "function optLoop(n) { \
                      let s = 0; let i = 0; let d = 0; \
                      while (i < n) { \
                        d = (i * 2) + (i * 1) + (i | 0); \
                        if (i < 0) { d = d + 99; } \
                        s = s + d; \
                        i++; \
                      } \
                      return s; } \
                      let out = 0; \
                      for (let k = 0; k < 400; k++) out = optLoop(1); \
                      out = out + optLoop(25); \
                      out;";

        let plan = compile_int32_plan(source, 1, ExitProfile::default());
        let transfer = extract_checked_integer_loop_transfer(&plan)
            .expect("optimized integer loop must produce CheckedFtlTransfer");
        let stop = AtomicBool::new(false);
        let compiled = compile_checked_transfer(&transfer, &stop)
            .expect("CheckedFtlTransfer must compile into sealed x86-64 native code");

        assert!(
            compiled.code_size() > 0,
            "sealed x86-64 native code buffer must be non-empty"
        );
        assert!(
            !compiled.osr_safe_pcs().is_empty(),
            "counted integer loop header must be proven OSR-safe"
        );

        let proc = compiled.lowered().procedure();
        let has_check_mul = proc
            .blocks()
            .flat_map(|b| proc.block_values(b).iter().copied())
            .any(|id| proc.value(id).opcode() == B3Op::CheckMul);
        let has_bit_or = proc
            .blocks()
            .flat_map(|b| proc.block_values(b).iter().copied())
            .any(|id| proc.value(id).opcode() == B3Op::BitOr);
        assert!(
            !has_check_mul && !has_bit_or,
            "B3 procedure must reflect optimized DFG graph (no CheckMul/BitOr): {proc:?}"
        );

        // Execute end-to-end via DfgTier + CheckedTransferBackend + FtlNativeTransferCompiler.
        let (min_budget, expected) = minimal_interpreter_budget(source);
        let script = compile_script(source);
        let compiler = FtlNativeTransferCompiler::new();
        let native_stats = compiler.stats_handle();
        let backend = CheckedTransferBackend::new(Box::new(compiler));
        let counters = backend.counters_handle();
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));
        let actual = tier
            .execute_value(min_budget)
            .expect("native DFG transfer must succeed at exact minimal VM budget");
        assert_eq!(actual, expected);

        let ns = native_stats.borrow().clone();
        let tc = counters.borrow().clone();
        assert_eq!(ns.compilations, 1, "must compile exactly once: {ns:?}");
        assert!(
            ns.total_code_bytes > 0,
            "must emit native x86-64 bytes: {ns:?}"
        );
        assert!(
            ns.native_entries >= 10 && ns.native_backedges > 0,
            "must execute real native x86-64 loop iterations: {ns:?}"
        );
        assert!(
            tc.accepted == 1 && tc.returns >= 10,
            "transfer counters: {tc:?}"
        );

        // Exact VM fuel parity below minimal budget: native code must stop at
        // the exact same PC as the bytecode interpreter.
        let mut saw_native_budget_exit = false;
        for delta in [1usize, 3, 17, 41] {
            let tight = min_budget - delta;
            let interp_err = compile_script(source)
                .execute_interpreted_value(tight)
                .expect_err("interpreter must exceed tight budget");
            let s2 = compile_script(source);
            let c2 = FtlNativeTransferCompiler::new();
            let ns2 = c2.stats_handle();
            let b2 = CheckedTransferBackend::new(Box::new(c2));
            let mut t2 = DfgTier::new(&s2).with_backend(Box::new(b2));
            let tier_err = t2
                .execute_value(tight)
                .expect_err("native transfer must exceed tight budget");
            assert_eq!(tier_err, interp_err, "exact PC mismatch at delta={delta}");
            if ns2.borrow().native_budget_exits >= 1 {
                saw_native_budget_exit = true;
            }
        }
        assert!(
            saw_native_budget_exit,
            "at least one tight budget inside optLoop(25) must exit directly from native x86-64 code"
        );
    }

    #[test]
    fn native_ftl_transfer_entry_guard_recovers_without_invalidation() {
        let source = "function sumTo(n) { \
                      let s = 0; let i = 0; \
                      while (i < n) { s = s + (i * 2); i++; } \
                      return s; } \
                      let total = 0; \
                      for (let k = 0; k < 400; k++) total = sumTo(1); \
                      total = total + sumTo('4'); \
                      total = total + sumTo(25); \
                      total;";
        let (min_budget, expected) = minimal_interpreter_budget(source);

        let script = compile_script(source);
        let compiler = FtlNativeTransferCompiler::new();
        let native_stats = compiler.stats_handle();
        let backend = CheckedTransferBackend::new(Box::new(compiler));
        let counters = backend.counters_handle();
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));

        let actual = tier
            .execute_value(min_budget)
            .expect("native guard failure must recover cleanly at exact minimal budget");
        assert_eq!(actual, expected);

        let ns = native_stats.borrow().clone();
        let tc = counters.borrow().clone();
        assert_eq!(ns.compilations, 1, "guard exit must not recompile: {ns:?}");
        assert!(
            ns.native_guard_exits >= 1,
            "string arg must trip native guard: {ns:?}"
        );
        assert!(
            tc.guard_exits >= 1 && tc.returns >= 10,
            "transfer counters: {tc:?}"
        );
        assert_eq!(
            tier.stats().invalidations,
            0,
            "entry guard failure must not invalidate compiled native Int32 plan: {:?}",
            tier.stats()
        );
    }

    #[test]
    fn native_ftl_transfer_loop_osr_overflow_exit_invalidation_and_fallback() {
        // Total loop iterations = 1600 (<= 2048): warms up in interpreter,
        // enters compiled x86-64 code via Loop OSR, overflows Int32 mid-loop
        // triggering native Completion::Exit(Snapshot) with exact local recovery
        // and refunded fuel, invalidates the Int32 plan, recompiles to the
        // Double-widened mixed plan, and finishes the loop in native code.
        let source = "function grow(n) { \
                      let s = 0; let i = 0; \
                      while (i < n) { s = s + 1500000; i++; } \
                      return s; } \
                      grow(1600);";
        let (min_budget, expected) = minimal_interpreter_budget(source);

        let script = compile_script(source);
        let compiler = FtlNativeTransferCompiler::new();
        let native_stats = compiler.stats_handle();
        let backend = CheckedTransferBackend::new(Box::new(compiler));
        let counters = backend.counters_handle();
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));

        let actual = tier
            .execute_value(min_budget)
            .expect("native Loop OSR + overflow exit + fallback must match exact fuel");
        assert_eq!(actual, expected);

        let ns = native_stats.borrow().clone();
        let tc = counters.borrow().clone();
        assert_eq!(
            ns.compilations, 2,
            "Int32 loop and Double-widened recompile each compile natively once: {ns:?}"
        );
        assert!(ns.total_code_bytes > 0, "must emit x86-64 code: {ns:?}");
        assert!(
            ns.native_osr_entries >= 1,
            "must enter native x86-64 via Loop OSR: {ns:?}"
        );
        assert!(
            ns.native_backedges > 0,
            "must execute native backedges before exit: {ns:?}"
        );
        assert!(
            ns.native_side_exits >= 1,
            "overflow must fire native side exit: {ns:?}"
        );
        assert!(
            tc.accepted == 2 && tc.osr_entries >= 1 && tc.side_exits >= 1 && tc.refused == 0,
            "transfer counters must reflect OSR, side exit, and mixed recompile: {tc:?}"
        );
        assert!(
            tier.stats().invalidations >= 1 && tier.stats().osr_exits >= 1,
            "DFG tier must invalidate and count OSR side exit: {:?}",
            tier.stats()
        );
    }

    #[test]
    fn native_ftl_transfer_preserves_licm_hoisted_loops_and_refuses_unsupported_scripts() {
        // 1. Loop with LICM-hoisted invariant expression (`a + b`) must produce
        //    exact results on both FunctionEntry and high-iteration OSR loops.
        let licm_src = "function hoisted(n, a, b) { \
                        let s = 0; let i = 0; \
                        while (i < n) { s = s + (a + b) + i; i++; } \
                        return s; } \
                        let r = 0; \
                        for (let k = 0; k < 400; k++) r = hoisted(1, 3, 4); \
                        r = r + hoisted(40, 3, 4); \
                        r;";
        let expected_licm = compile_script(licm_src)
            .execute_interpreted_value(NATIVE_BUDGET)
            .unwrap();
        let script_licm = compile_script(licm_src);
        let compiler_licm = FtlNativeTransferCompiler::new();
        let ns_licm = compiler_licm.stats_handle();
        let backend_licm = CheckedTransferBackend::new(Box::new(compiler_licm));
        let mut tier_licm = DfgTier::new(&script_licm).with_backend(Box::new(backend_licm));
        assert_eq!(
            tier_licm.execute_value(NATIVE_BUDGET).unwrap(),
            expected_licm
        );
        assert!(
            ns_licm.borrow().compilations >= 1 && ns_licm.borrow().native_entries > 0,
            "LICM-hoisted integer loop must execute natively on FunctionEntry: {:?}",
            ns_licm.borrow()
        );

        // 2. Mixed Double loop: now accepted and executed natively.
        let dbl_src = "function dbl(n) { let s = 0.5; let i = 0; while (i < n) { s += 0.25; i++; } return s; } \
                       let r = 0; for (let k = 0; k < 1100; k++) r = dbl(1); r;";
        let expected_dbl = compile_script(dbl_src)
            .execute_interpreted_value(NATIVE_BUDGET)
            .unwrap();
        let script_dbl = compile_script(dbl_src);
        let compiler_dbl = FtlNativeTransferCompiler::new();
        let ns_dbl = compiler_dbl.stats_handle();
        let backend_dbl = CheckedTransferBackend::new(Box::new(compiler_dbl));
        let mut tier_dbl = DfgTier::new(&script_dbl).with_backend(Box::new(backend_dbl));
        assert_eq!(tier_dbl.execute_value(NATIVE_BUDGET).unwrap(), expected_dbl);
        assert!(
            ns_dbl.borrow().compilations >= 1 && ns_dbl.borrow().native_entries > 0,
            "mixed Double loop must compile and execute natively: {:?}",
            ns_dbl.borrow()
        );

        // 3. Explicit refusals (straight-line function, try/catch handler) must
        //    refuse native transfer and keep exact interpreter results.
        for script_src in [
            "function flat(a, b) { return a + b; } \
             let r = 0; for (let k = 0; k < 400; k++) r = flat(k, 1); r;",
            "function handled(n) { let s = 0; try { for (let i = 0; i < n; i++) s += i; } catch (e) { return -1; } return s; } \
             let r = 0; for (let k = 0; k < 400; k++) r = handled(1); r;",
        ] {
            let expected = compile_script(script_src)
                .execute_interpreted_value(NATIVE_BUDGET)
                .unwrap();
            let s = compile_script(script_src);
            let c = FtlNativeTransferCompiler::new();
            let ns = c.stats_handle();
            let b = CheckedTransferBackend::new(Box::new(c));
            let mut t = DfgTier::new(&s).with_backend(Box::new(b));
            assert_eq!(t.execute_value(NATIVE_BUDGET).unwrap(), expected);
            assert_eq!(
                ns.borrow().compilations,
                0,
                "unsupported script must not emit native transfer code: {script_src}"
            );
        }
    }

    #[test]
    #[ignore = "requires bounded NATIVE_JSC wrapper"]
    fn native_ftl_transfer_matches_bounded_native_jsc() {
        let jsc = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point to bounded jsc");
        let js = "function optLoop(n) { \
                    let s = 0; let i = 0; let d = 0; \
                    while (i < n) { \
                      d = (i * 2) + (i * 1) + (i | 0); \
                      if (i < 0) { d = d + 99; } \
                      s = s + d; i++; \
                    } \
                    return s; \
                  } \
                  function grow(n) { \
                    let s = 0; let i = 0; \
                    while (i < n) { s = s + 1500000; i++; } \
                    return s; \
                  } \
                  let r = 0; \
                  for (let k = 0; k < 190; k++) r = optLoop(1); \
                  let finalResult = r + optLoop(20) + optLoop('4') + grow(1600); \
                  finalResult;";

        let native_out = std::process::Command::new(&jsc)
            .args(["-e", &format!("{js} print(finalResult);")])
            .output()
            .expect("bounded NATIVE_JSC must run");
        assert!(
            native_out.status.success(),
            "bounded NATIVE_JSC failed: {}",
            String::from_utf8_lossy(&native_out.stderr)
        );
        let native_text = String::from_utf8_lossy(&native_out.stdout)
            .trim()
            .to_string();

        let script = compile_script(js);
        let compiler = FtlNativeTransferCompiler::new();
        let ns = compiler.stats_handle();
        let backend = CheckedTransferBackend::new(Box::new(compiler));
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));
        let rust_val = tier
            .execute_value(NATIVE_BUDGET)
            .expect("native DFG transfer must complete");
        let rust_text = match rust_val {
            RuntimeValue::Scalar(bits) => {
                if let Some(i) = bits.as_i32() {
                    i.to_string()
                } else if let Some(d) = bits.as_double() {
                    format!("{d}")
                } else {
                    panic!("unexpected scalar {bits:?}");
                }
            }
            other => panic!("unexpected value {other:?}"),
        };
        assert_eq!(rust_text, native_text, "must match bounded native JSC");
        assert!(
            ns.borrow().compilations >= 2
                && ns.borrow().native_entries > 0
                && ns.borrow().native_guard_exits >= 1
                && ns.borrow().native_side_exits >= 1,
            "native transfer must exercise compile, execute, guard, and side exit: {:?}",
            ns.borrow()
        );
    }
}
