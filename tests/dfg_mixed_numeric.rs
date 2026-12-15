// SPDX-License-Identifier: BSD-3-Clause

//! Focused tests for Stage 8 mixed Int32/Double loop transfer: exact
//! Int32-to-Double widening, pure mixed arithmetic/comparison with IEEE-754
//! special values, OSR live-in materialization, and permanent refusals.

#![cfg(feature = "dfg-tier")]

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::compile;
use jsc_rs::dfg::{
    BlockId, CompileOutcome, CompiledDfgPlan, DfgProfileData, EvalHeap, EvalOutcome, EvalValue,
    ExitProfile, GraphBudget, SpeculatedType, TransferEvalOutcome, TransferRep,
    evaluate_checked_transfer, evaluate_ssa_graph_with_exact_fuel,
    extract_checked_integer_loop_transfer,
};
use std::collections::BTreeMap;

fn compile_plan(source: &str) -> CompiledDfgPlan {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
    script.execute_interpreted_value(500_000).expect("warm");
    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let block = script.function_block(0).expect("function 0");
    match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        DfgProfileData::empty(),
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(plan) => *plan,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    }
}

fn return_of_ssa(trace: &jsc_rs::dfg::EvalTrace) -> EvalValue {
    let EvalOutcome::Returned(value) = &trace.outcome else {
        panic!("expected SSA return, got {:?}", trace.outcome);
    };
    value.clone()
}

fn return_of_transfer(result: &jsc_rs::dfg::TransferEvalResult) -> EvalValue {
    let TransferEvalOutcome::Return(value) = &result.outcome else {
        panic!("expected transfer return, got {:?}", result.outcome);
    };
    value.clone()
}

#[test]
fn mixed_double_loop_matches_reference_bit_exactly_and_fuel() {
    let source = "function spec(n) { \
                    let s = 1.5; let i = 0; \
                    while (i < n) { s = s * 2.5 - s / 2.0; i++; } \
                    return s; } \
                    for (let k = 0; k < 25; k++) spec(4);";
    let plan = compile_plan(source);
    let transfer = extract_checked_integer_loop_transfer(&plan)
        .expect("mixed Int32/Double loop must transfer");
    transfer.verify_invariants().expect("invariants");
    assert!(
        transfer
            .nodes()
            .iter()
            .any(|n| n.rep == TransferRep::Double),
        "mixed loop must lower Double nodes"
    );
    assert!(
        transfer
            .nodes()
            .iter()
            .any(|n| matches!(n.op, jsc_rs::dfg::TransferOp::DoubleDiv(..)))
            && transfer
                .nodes()
                .iter()
                .any(|n| matches!(n.op, jsc_rs::dfg::TransferOp::DoubleMul(..)))
            && transfer
                .nodes()
                .iter()
                .any(|n| matches!(n.op, jsc_rs::dfg::TransferOp::DoubleSub(..))),
        "mixed loop must carry pure Double arithmetic"
    );

    for n in [0i32, 1, 4, 9] {
        let mut heap = EvalHeap::new();
        let ssa = evaluate_ssa_graph_with_exact_fuel(
            &plan.transformed_graph,
            Some(&plan.osr_table),
            BlockId(0),
            None,
            &EvalValue::Undefined,
            &[EvalValue::Int32(n)],
            &[],
            &mut heap,
            50_000,
        );
        let xfer = evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(n)], 50_000);
        let expected = return_of_ssa(&ssa);
        let actual = return_of_transfer(&xfer);
        assert!(
            actual.exact_bits_eq(&expected),
            "value mismatch for n={n}: {actual:?} vs {expected:?}"
        );
        assert_eq!(xfer.vm_fuel_used, ssa.vm_fuel, "fuel mismatch for n={n}");
    }

    // Exact fuel sweep: identical BudgetExceeded(pc) at every budget.
    let mut heap = EvalHeap::new();
    let full = evaluate_ssa_graph_with_exact_fuel(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        BlockId(0),
        None,
        &EvalValue::Undefined,
        &[EvalValue::Int32(2)],
        &[],
        &mut heap,
        50_000,
    );
    for fuel in 0..=full.vm_fuel {
        let mut h = EvalHeap::new();
        let ssa = evaluate_ssa_graph_with_exact_fuel(
            &plan.transformed_graph,
            Some(&plan.osr_table),
            BlockId(0),
            None,
            &EvalValue::Undefined,
            &[EvalValue::Int32(2)],
            &[],
            &mut h,
            fuel,
        );
        let xfer = evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(2)], fuel);
        if fuel == full.vm_fuel {
            assert_eq!(
                return_of_transfer(&xfer),
                return_of_ssa(&full),
                "final value at full fuel"
            );
            assert_eq!(xfer.remaining_fuel, 0);
        } else {
            assert_eq!(
                xfer.outcome,
                TransferEvalOutcome::BudgetExceeded {
                    pc: ssa.budget_exceeded_pc.expect("ssa exceeded pc"),
                },
                "exact BudgetExceeded(pc) mismatch at fuel={fuel}"
            );
        }
    }
}

#[test]
fn mixed_double_nan_negative_zero_and_division_match_reference() {
    let sources = [
        // Unordered comparison: `NaN < 1.0` is false, so the accumulator stays 0.
        "function nanCond(n) { let nan = 0.0 / 0.0; let i = 0; let s = 0.0; \
         while (i < n) { if (nan < 1.0) { s = s + 1.0; } i++; } return s; } \
         for (let k = 0; k < 25; k++) nanCond(3);",
        // `s / 0.0 * 0.0` produces Infinity * 0 = canonical NaN.
        "function nanLoop(n) { let s = 1.0; let i = 0; \
         while (i < n) { s = s / 0.0 * 0.0; i++; } return s; } \
         for (let k = 0; k < 25; k++) nanLoop(3);",
        // `z = z * 0.0; z = -z;` models +0 -> -0; `s / 0.0` is +Infinity.
        "function divz(n) { let z = 1.0 / 3.0; let s = 1.0; let i = 0; \
         while (i < n) { z = z * 0.0; z = -z; s = s / 0.0; i++; } return s + z; } \
         for (let k = 0; k < 25; k++) divz(3);",
    ];
    let mut any_double = false;
    for source in sources {
        let plan = compile_plan(source);
        let transfer = extract_checked_integer_loop_transfer(&plan)
            .expect("special-value double loop must transfer");
        for n in [0i32, 1, 2, 3] {
            let mut heap = EvalHeap::new();
            let ssa = evaluate_ssa_graph_with_exact_fuel(
                &plan.transformed_graph,
                Some(&plan.osr_table),
                BlockId(0),
                None,
                &EvalValue::Undefined,
                &[EvalValue::Int32(n)],
                &[],
                &mut heap,
                50_000,
            );
            let xfer =
                evaluate_checked_transfer(&transfer, None, &[], &[EvalValue::Int32(n)], 50_000);
            let expected = return_of_ssa(&ssa);
            let actual = return_of_transfer(&xfer);
            any_double |= matches!(expected, EvalValue::Double(_));
            assert!(
                actual.exact_bits_eq(&expected),
                "special-value mismatch for n={n}: {actual:?} vs {expected:?}"
            );
            assert_eq!(xfer.vm_fuel_used, ssa.vm_fuel, "fuel mismatch for n={n}");
        }
    }
    assert!(
        any_double,
        "special-value sources must exercise non-Int32 (NaN/Infinity) results"
    );
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
mod native {
    use super::*;
    use jsc_rs::dfg::{
        CheckedTransferBackend, DfgEntry, DfgFrame, DfgTier, TransferCompiler, TransferRun,
    };
    use jsc_rs::ftl::{
        FtlNativeTransferCompiler, NATIVE_PROGRAM_DEOPT_LIMIT, compile_checked_transfer,
    };
    use std::sync::atomic::AtomicBool;

    const BUDGET: usize = 2_000_000;

    fn run_tier(
        source: &str,
    ) -> (
        jsc_rs::compiler::RuntimeValue,
        jsc_rs::ftl::NativeTransferStats,
    ) {
        let expected = compile(&source.encode_utf16().collect::<Vec<_>>())
            .expect("compile")
            .execute_interpreted_value(BUDGET)
            .expect("interpreter");
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let compiler = FtlNativeTransferCompiler::new();
        let stats = compiler.stats_handle();
        let backend = CheckedTransferBackend::new(Box::new(compiler));
        let mut tier = DfgTier::new(&script).with_backend(Box::new(backend));
        let actual = tier.execute_value(BUDGET).expect("tier");
        assert_eq!(actual, expected, "native tier result mismatch");
        let snapshot = stats.borrow().clone();
        (actual, snapshot)
    }

    #[test]
    fn mixed_native_osr_materializes_pure_double_livein() {
        // `n * 1.5` is hoisted out of the loop and has no local slot: OSR must
        // rematerialize the pure DoubleMul at the loop entry.
        let source = "function g(n) { let s = 0.5; let i = 0; \
                      while (i < n) { s = s + n * 1.5; i++; } \
                      return s; } g(1200);";
        let plan = compile_plan(source);
        let transfer = extract_checked_integer_loop_transfer(&plan).expect("transfer");
        let compiled =
            compile_checked_transfer(&transfer, &AtomicBool::new(false)).expect("native");
        assert!(
            compiled
                .osr_safe_pcs()
                .contains(&transfer.osr_entry_pcs()[0]),
            "pure Double live-in must make the loop header OSR-safe"
        );

        let (_value, stats) = run_tier(source);
        assert!(stats.compilations >= 1, "{stats:?}");
        assert!(stats.native_osr_entries >= 1, "{stats:?}");
        assert!(stats.native_backedges > 0, "{stats:?}");
    }

    fn grow_transfer() -> jsc_rs::dfg::CheckedFtlTransfer {
        // Warm with a small argument so the plan stays Int32-checked; the test
        // then drives it with 1600 iterations to force an overflow side exit.
        let source = "function grow(n) { let s = 0; let i = 0; \
                      while (i < n) { s = s + 1500000; i++; } return s; } grow(5);";
        let plan = compile_plan(source);
        extract_checked_integer_loop_transfer(&plan).expect("transfer")
    }

    #[test]
    fn native_program_cache_hits_keyed_programs_and_keys_generation() {
        let transfer = grow_transfer();
        let mut compiler = FtlNativeTransferCompiler::new();
        let stats = compiler.stats_handle();

        // First request compiles and inserts; the identical request hits.
        let _first = compiler.compile_transfer(&transfer).expect("first compile");
        let _second = compiler.compile_transfer(&transfer).expect("cached hit");
        let s = stats.borrow().clone();
        assert_eq!(
            s.compilations, 1,
            "identical program must compile once: {s:?}"
        );
        assert_eq!(s.cache_hits, 1, "{s:?}");
        assert_eq!(s.cache_misses, 1, "{s:?}");
        assert_eq!(compiler.cached_programs(), 1);

        // Bumping the plan generation changes the key: the stale program is
        // never served for a new specialisation.
        let mut future = transfer.clone();
        future.generation = transfer.generation.saturating_add(1);
        let _third = compiler
            .compile_transfer(&future)
            .expect("generation compile");
        let s = stats.borrow().clone();
        assert_eq!(s.compilations, 2, "new generation must recompile: {s:?}");
        assert_eq!(s.cache_hits, 1, "{s:?}");
        assert_eq!(s.cache_misses, 2, "{s:?}");
    }

    #[test]
    fn native_program_cache_is_bounded_with_lru_eviction() {
        let transfer = grow_transfer();
        let mut compiler = FtlNativeTransferCompiler::with_cache_capacity(2);
        let stats = compiler.stats_handle();
        for generation in 0..6u64 {
            let mut variant = transfer.clone();
            variant.generation = generation;
            let _handle = compiler
                .compile_transfer(&variant)
                .expect("distinct generation compiles");
        }
        let s = stats.borrow().clone();
        assert_eq!(
            compiler.cached_programs(),
            2,
            "cache must stay bounded: {s:?}"
        );
        assert!(
            s.cache_evictions >= 4,
            "old programs must be evicted: {s:?}"
        );
    }

    #[test]
    fn native_program_cache_never_retains_code_across_cancellation() {
        let transfer = grow_transfer();
        let stop: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(true)));
        let mut compiler = FtlNativeTransferCompiler::new().with_stop(stop);
        let stats = compiler.stats_handle();

        assert!(
            compiler.compile_transfer(&transfer).is_err(),
            "cancelled compilation must refuse"
        );
        let s = stats.borrow().clone();
        assert_eq!(s.cancelled_compiles, 1, "{s:?}");
        assert_eq!(s.compilations, 0, "{s:?}");
        assert_eq!(
            compiler.cached_programs(),
            0,
            "no executable pointer retained"
        );

        stop.store(false, std::sync::atomic::Ordering::Release);
        let _handle = compiler
            .compile_transfer(&transfer)
            .expect("resume compile");
        assert_eq!(compiler.cached_programs(), 1);
        assert_eq!(stats.borrow().compilations, 1);
    }

    #[test]
    fn native_program_cache_retires_program_after_deopt_storm() {
        let transfer = grow_transfer();
        let mut compiler = FtlNativeTransferCompiler::new();
        let stats = compiler.stats_handle();
        let mut handle = compiler.compile_transfer(&transfer).expect("compile");
        assert_eq!(stats.borrow().compilations, 1);

        let locals = vec![EvalValue::Undefined; transfer.num_locals()];
        let mut args = vec![EvalValue::Undefined; 7];
        args[6] = EvalValue::Int32(1600);
        for _ in 0..=NATIVE_PROGRAM_DEOPT_LIMIT {
            let mut local_values = locals
                .iter()
                .map(|v| v.to_runtime().expect("runtime local"))
                .collect::<Vec<_>>();
            let mut argument_values = args
                .iter()
                .map(|v| v.to_runtime().expect("runtime argument"))
                .collect::<Vec<_>>();
            let mut frame = DfgFrame {
                locals: &mut local_values,
                arguments: &mut argument_values,
            };
            let run =
                handle.execute_transfer(DfgEntry::FunctionEntry, &transfer, &mut frame, 100_000);
            assert!(
                matches!(run, TransferRun::SideExit { .. }),
                "expected Int32 overflow side exit, got {run:?}"
            );
        }
        let s = stats.borrow().clone();
        assert!(
            s.cache_retirements >= 1,
            "deopt storm must retire the cached program: {s:?}"
        );
        assert_eq!(compiler.cached_programs(), 0, "{s:?}");

        // A retired key is recompiled rather than served from cache.
        let hits_before = stats.borrow().cache_hits;
        let _fresh = compiler.compile_transfer(&transfer).expect("recompile");
        let s = stats.borrow().clone();
        assert_eq!(s.cache_hits, hits_before, "retired key must not hit: {s:?}");
        assert!(s.cache_misses >= 2, "{s:?}");
    }

    #[test]
    fn mixed_native_counters_feed_tier_stats_and_warm_matches_cold_paths() {
        use std::time::Instant;
        let source = "function spec(n) { let s = 0.5; let i = 0; \
                      while (i < n) { s = s + 0.25; i++; } return s; } \
                      let r = 0; for (let k = 0; k < 1100; k++) r = spec(1); \
                      r = r + spec(25); r;";

        let cold_start = Instant::now();
        let cold = compile(&source.encode_utf16().collect::<Vec<_>>())
            .expect("compile")
            .execute_interpreted_value(BUDGET)
            .expect("cold interpreter");
        let cold_us = cold_start.elapsed().as_micros();

        let reference_script =
            compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let reference_start = Instant::now();
        let reference = DfgTier::new(&reference_script)
            .execute_value(BUDGET)
            .expect("reference dfg tier");
        let reference_us = reference_start.elapsed().as_micros();

        let ftl_script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let mut ftl = jsc_rs::ftl::FtlTier::new(&ftl_script);
        let ftl_start = Instant::now();
        let ftl_value = ftl.execute_value(BUDGET).expect("ordinary ftl tier");
        let ftl_us = ftl_start.elapsed().as_micros();

        let native_script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let backend = CheckedTransferBackend::new(Box::new(FtlNativeTransferCompiler::new()));
        let mut native_tier = DfgTier::new(&native_script).with_backend(Box::new(backend));
        let native_start = Instant::now();
        let native = native_tier
            .execute_value(BUDGET)
            .expect("native mixed tier");
        let native_us = native_start.elapsed().as_micros();

        assert_eq!(cold, reference, "cold interpreter vs reference tier");
        assert_eq!(cold, ftl_value, "cold interpreter vs ordinary FTL");
        assert_eq!(cold, native, "cold interpreter vs native mixed tier");

        let stats = native_tier.stats();
        assert!(
            stats.transfer_returns > 0,
            "transfer counters must reach tier stats: {stats:?}"
        );
        assert!(
            stats.transfer_entries + stats.transfer_osr_entries > 0,
            "{stats:?}"
        );
        assert!(
            stats.native_entries > 0 && stats.native_backedges > 0,
            "{stats:?}"
        );

        // One focused measurement line: warmed native vs cold interpreter,
        // reference DFG tier, and the ordinary FTL tier.
        println!(
            "MIXED-MEASURE cold_us={cold_us} reference_us={reference_us} ftl_us={ftl_us} \
             native_us={native_us} transfer_returns={} native_entries={} native_backedges={} \
             ftl_compiled={} ftl_refused={}",
            stats.transfer_returns,
            stats.native_entries,
            stats.native_backedges,
            ftl.stats().compiled,
            ftl.stats().refused,
        );
    }

    #[test]
    fn mixed_long_loop_osr_measurement_matches_cold_paths() {
        use std::time::Instant;
        // Single long mixed loop (1200 iterations <= probe bound): the native
        // path enters through Loop OSR and runs the body in sealed code.
        let source = "function g(n) { let s = 0.5; let i = 0; \
                      while (i < n) { s = s + n * 1.5; i++; } return s; } g(1200);";

        let cold_start = Instant::now();
        let cold = compile(&source.encode_utf16().collect::<Vec<_>>())
            .expect("compile")
            .execute_interpreted_value(BUDGET)
            .expect("cold interpreter");
        let cold_us = cold_start.elapsed().as_micros();

        let reference_script =
            compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let reference_start = Instant::now();
        let reference = DfgTier::new(&reference_script)
            .execute_value(BUDGET)
            .expect("reference dfg tier");
        let reference_us = reference_start.elapsed().as_micros();

        let ftl_script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let mut ftl = jsc_rs::ftl::FtlTier::new(&ftl_script);
        let ftl_start = Instant::now();
        let ftl_value = ftl.execute_value(BUDGET).expect("ordinary ftl tier");
        let ftl_us = ftl_start.elapsed().as_micros();

        let native_script = compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile");
        let backend = CheckedTransferBackend::new(Box::new(FtlNativeTransferCompiler::new()));
        let mut native_tier = DfgTier::new(&native_script).with_backend(Box::new(backend));
        let native_start = Instant::now();
        let native = native_tier
            .execute_value(BUDGET)
            .expect("native mixed tier");
        let native_us = native_start.elapsed().as_micros();

        assert_eq!(cold, reference);
        assert_eq!(cold, ftl_value);
        assert_eq!(cold, native);
        let stats = native_tier.stats();
        assert!(stats.native_osr_entries >= 1, "{stats:?}");
        assert!(stats.native_backedges > 0, "{stats:?}");
        println!(
            "MIXED-OSR-MEASURE cold_us={cold_us} reference_us={reference_us} ftl_us={ftl_us} \
             native_us={native_us} osr_entries={} native_entries={} native_backedges={} \
             ftl_compiled={} ftl_refused={}",
            stats.native_osr_entries,
            stats.native_entries,
            stats.native_backedges,
            ftl.stats().compiled,
            ftl.stats().refused,
        );
    }

    #[test]
    fn mixed_checked_int_livein_permanently_refuses_osr_but_runs_correctly() {
        // `n - 1` is a hoisted *checked* Int32 operation. Recomputing it at an
        // OSR entry could side-exit at the wrong origin, so there is no proof:
        // the loop header is permanently OSR-ineligible while execution stays
        // exact (interpreter fallback here).
        let source = "function h(n) { let s = 0.5; let i = 0; \
                      while (i < n) { s = s + 2.5 * (n - 1); i++; } \
                      return s; } h(1200);";
        let plan = compile_plan(source);
        let transfer = extract_checked_integer_loop_transfer(&plan).expect("transfer");
        let compiled =
            compile_checked_transfer(&transfer, &AtomicBool::new(false)).expect("native");
        assert!(
            compiled.osr_safe_pcs().is_empty(),
            "checked Int32 live-in must not be recomputed at OSR entry"
        );

        let (_value, stats) = run_tier(source);
        assert_eq!(stats.native_osr_entries, 0, "{stats:?}");
        assert!(stats.native_osr_fallbacks >= 1, "{stats:?}");
    }
}
