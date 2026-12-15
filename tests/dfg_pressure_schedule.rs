// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic DFG cancellation, pressure, instability and generation tests.

#![cfg(all(feature = "dfg-tier", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::compiler::{self, Script};
use jsc_rs::dfg::{DfgPolicy, DfgTier};
use jsc_rs::interpreter::{self, RuntimeValue};
use std::time::Instant;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).unwrap()
}

fn execute(script: &Script, budget: usize) -> (Result<RuntimeValue, interpreter::Error>, String) {
    let mut output = String::new();
    let result = script.execute_interpreted_with_output_result(budget, |args| {
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(
            &args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        Ok(())
    });
    (result, output)
}

fn execute_tier(
    tier: &mut DfgTier<'_>,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String) {
    let mut output = String::new();
    let result = tier.execute_value_with_output_result(budget, |args| {
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(
            &args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        Ok(())
    });
    (result, output)
}

fn same_completion(
    left: &Result<RuntimeValue, interpreter::Error>,
    right: &Result<RuntimeValue, interpreter::Error>,
) -> bool {
    match (left, right) {
        (Ok(left), Ok(right)) => left == right,
        (Err(left), Err(right)) => format!("{left:?}") == format!("{right:?}"),
        _ => false,
    }
}

fn warm_upper(source: &str) -> Script {
    let script = compile(source);
    script.execute_interpreted_value(2_000_000).unwrap();
    script
}

const TWO_HOT: &str = "
    function a(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
    function b(n) { let s = 0; let i = 0; while (i < n) { s = s + i * 2; i = i + 1; } return s; }
    print(a(1000) + b(1000));
";

const UNREPRESENTABLE: &str = "
    function add(a, b, junk) { return a + b; }
    let r = 0;
    for (let i = 0; i < 1500; i = i + 1) r = r + add(1, 2, {});
    print(r);
";

#[test]
fn stop_request_cancels_compilation_and_clear_resumes() {
    let script = warm_upper(TWO_HOT);
    let mut tier = DfgTier::new(&script);
    tier.request_stop();
    assert_eq!(tier.compile_hot_candidates(), 0);
    assert!(tier.stats().cancelled_compiles > 0);
    assert!(tier.compiled_plan(Some(0)).is_none());
    tier.clear_stop();
    assert!(tier.compile_hot_candidates() > 0);
    assert!(tier.compiled_plan(Some(0)).is_some() || tier.compiled_plan(Some(1)).is_some());
}

#[test]
fn compile_budget_declines_then_next_epoch_recovers() {
    let script = warm_upper(TWO_HOT);
    let policy = DfgPolicy {
        compile_attempts: 1,
        ..DfgPolicy::default()
    };
    let mut tier = DfgTier::new(&script).with_policy(policy);
    assert!(tier.compile_hot_candidates() > 0);
    assert_eq!(tier.compile_hot_candidates(), 0);
    assert!(tier.stats().cancelled_compiles > 0);
    let before = tier.stats().compiled_blocks;
    let (result, output) = execute_tier(&mut tier, 2_000_000);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(output, "1498500");
    assert!(tier.stats().compiled_blocks >= before);
}

#[test]
fn pressure_evicts_dead_refusal_to_admit_unrelated_hot_loop() {
    let source = "
        function bad(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i % 8]; i = i + 1; } return s; }
        function good(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        let a = [0, 1, 2, 3, 4, 5, 6, 7];
        print(bad(a, 1000) + good(1000));
    ";
    let script = warm_upper(source);
    let policy = DfgPolicy {
        max_entries: 1,
        scan_positions: 2,
        ..DfgPolicy::default()
    };
    let mut tier = DfgTier::new(&script).with_policy(policy);
    let first = tier.compile_hot_candidates();
    assert_eq!(first, 0, "first candidate is structurally refused");
    assert_eq!(
        tier.compile_hot_candidates(),
        0,
        "full cache must not churn"
    );
    let (result, output) = execute_tier(&mut tier, 2_000_000);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(output, "503000");
    assert!(tier.stats().evicted_slots > 0, "{:?}", tier.stats());
    assert!(tier.stats().compiled_blocks > 0, "{:?}", tier.stats());
}

#[test]
fn instability_stops_then_recovers_after_stable_epochs() {
    let script = warm_upper(UNREPRESENTABLE);
    let policy = DfgPolicy {
        instability_threshold: 4,
        stable_epochs: 1,
        ..DfgPolicy::default()
    };
    let mut tier = DfgTier::new(&script).with_policy(policy);
    let mut previous = None;
    for sample in 0..3 {
        let (result, output) = execute_tier(&mut tier, 2_000_000);
        assert!(result.is_ok(), "sample {sample}: {result:?}");
        assert_eq!(output, "4500");
        let hot = tier
            .block_stats(Some(0))
            .unwrap_or_else(|| panic!("missing site stats at sample {sample}"));
        if sample == 0 {
            assert!(hot.retired, "first epoch should stop the site: {hot:?}");
        }
        println!(
            "pressure epoch={sample} retired={} generation={} instability={} stable={}",
            hot.retired, hot.generation, hot.instability, hot.stable_epochs
        );
        previous = Some(hot);
    }
    assert!(tier.stats().recovered_sites > 0, "{:?}", tier.stats());
    assert!(previous.is_some());
}

#[test]
fn generation_guard_recompiles_multi_entry_exit() {
    let source = "
        function grow(n) { let s = 0; let i = 0; while (i < n) { s = s + 2000000; i = i + 1; } return s; }
        print(grow(1500));
    ";
    let interpreter_script = compile(source);
    let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
    let script = compile(source);
    let mut tier = DfgTier::new(&script);
    let (first, first_out) = execute_tier(&mut tier, 2_000_000);
    assert!(same_completion(&expected, &first), "{first:?}");
    assert_eq!(expected_out, first_out);
    let site = tier.block_stats(Some(0)).expect("site stats");
    assert!(site.generation > 0, "{site:?}");
    let (second, second_out) = execute_tier(&mut tier, 2_000_000);
    assert!(same_completion(&expected, &second), "{second:?}");
    assert_eq!(expected_out, second_out);
    assert_eq!(tier.stats().budget_exits, 0, "{:?}", tier.stats());
}

#[test]
fn pressure_and_default_throughput_evidence() {
    let source = TWO_HOT;
    let interpreter_script = compile(source);
    let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
    for (label, policy) in [
        ("default", DfgPolicy::default()),
        (
            "pressure",
            DfgPolicy {
                max_entries: 1,
                compile_attempts: 1,
                scan_positions: 1,
                ..DfgPolicy::default()
            },
        ),
    ] {
        let script = warm_upper(source);
        let mut tier = DfgTier::new(&script).with_policy(policy);
        let cold_started = Instant::now();
        let (cold, cold_out) = execute_tier(&mut tier, 2_000_000);
        let cold_ns = cold_started.elapsed().as_nanos();
        let warm_started = Instant::now();
        let (warm, warm_out) = execute_tier(&mut tier, 2_000_000);
        let warm_ns = warm_started.elapsed().as_nanos();
        assert!(same_completion(&expected, &cold), "{label} cold: {cold:?}");
        assert!(same_completion(&expected, &warm), "{label} warm: {warm:?}");
        assert_eq!(expected_out, cold_out);
        assert_eq!(expected_out, warm_out);
        println!(
            "pressure-throughput policy={label} cold_ns={cold_ns} warm_ns={warm_ns} stats={:?}",
            tier.stats()
        );
    }
}
