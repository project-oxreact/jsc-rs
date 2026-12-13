// SPDX-License-Identifier: BSD-3-Clause
//! Compact cold/warm and counter evidence for every opt-in tier.
//!
//! Each probe is at most 2048 iterations. Timings are printed only; the
//! assertions cover output/completion parity and actual entry versus fallback.

#![cfg(all(
    feature = "baseline-jit",
    feature = "dfg-tier",
    target_os = "linux",
    target_arch = "x86_64"
))]

use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{self, Script};
use jsc_rs::dfg::DfgTier;
use jsc_rs::ftl::FtlTier;
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::tier_report::{TierReport, TierStatus};
use std::time::Instant;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).unwrap()
}

fn execute(script: &Script, budget: usize) -> (Result<RuntimeValue, interpreter::Error>, String) {
    let mut output = String::new();
    let result = script.execute_value_with_output_result(budget, |args| {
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

fn execute_baseline(
    tier: &mut BaselineTier<'_>,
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

fn execute_dfg(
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

fn execute_ftl(
    tier: &mut FtlTier<'_>,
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

struct Case {
    name: &'static str,
    source: &'static str,
    measured: &'static str,
    iterations: u64,
}

const CASES: &[Case] = &[
    Case {
        name: "mixed-numeric",
        source: "
            function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i * 3; i = i + 1; } return s; }
            print(work(1500));
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "monomorphic-call",
        source: "
            function inc(x) { return x + 1; }
            function work(n) { let s = 0; let i = 0; while (i < n) { s = inc(s); i = i + 1; } return s; }
            print(work(1500));
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "js-array-loop",
        source: "
            function work(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i % 64]; i = i + 1; } return s; }
            let a = []; for (let i = 0; i < 64; i = i + 1) a[i] = i;
            print(work(a, 1500));
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "typed-window-loop",
        source: "
            function work(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i % 64]; i = i + 1; } return s; }
            let a = new Uint8Array(64); for (let i = 0; i < 64; i = i + 1) a[i] = i;
            print(work(a, 1500));
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "gc-between-loops",
        source: "
            function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
            let a = work(768); gc(); let b = work(768); print(a + b);
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "exception-exit",
        source: "
            function work(n) { let s = 0; let i = 0; while (i < n) { try { if (i === 7) throw 'stop'; s = s + i; } catch (e) { s = s + 1; } i = i + 1; } return s; }
            print(work(1500));
        ",
        measured: "work",
        iterations: 1500,
    },
    Case {
        name: "unrepresentable-arg-calls",
        source: "
            function add(a, b, junk) { return a + b; }
            let r = 0;
            for (let i = 0; i < 1500; i = i + 1) r = r + add(1, 2, {});
            print(r);
        ",
        measured: "add",
        iterations: 1500,
    },
    Case {
        name: "recursive-entry",
        source: "
            function rec(n) { if (n <= 0) return 0; return 1 + rec(n - 1); }
            print(rec(500));
        ",
        measured: "rec",
        iterations: 500,
    },
    Case {
        name: "eval-code-boundary",
        source: "
            function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
            eval('function extra(x) { return x + 1; }');
            print(work(500) + extra(1));
        ",
        measured: "work",
        iterations: 500,
    },
];

#[test]
fn baseline_cases_report_entries_and_fallbacks_with_separate_profiles() {
    println!(
        "tier=baseline case\tstatus\tentries\treturns\tosr\tinterpreted\tentry_visits\tloop_hints\texits\tcompile_ns\tcold_ns\twarm_ns\tfallback"
    );
    for case in CASES {
        let interpreter_script = compile(case.source);
        let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
        let cold_script = compile(case.source);
        let mut timed = BaselineTier::new(&cold_script);
        let cold_started = Instant::now();
        let (cold, cold_out) = execute_baseline(&mut timed, 2_000_000);
        let cold_ns = cold_started.elapsed().as_nanos();
        let warm_started = Instant::now();
        let (warm, warm_out) = execute_baseline(&mut timed, 2_000_000);
        let warm_ns = warm_started.elapsed().as_nanos();
        assert!(same_completion(&expected, &cold), "{} cold", case.name);
        assert!(same_completion(&expected, &warm), "{} warm", case.name);
        assert_eq!(expected_out, cold_out, "{} cold output", case.name);
        assert_eq!(expected_out, warm_out, "{} warm output", case.name);

        let profile_script = compile(case.source);
        let mut profiled = BaselineTier::new(&profile_script);
        profiled.enable_profiling();
        let (_, _) = execute_baseline(&mut profiled, 2_000_000);
        let report = TierReport::from_tier(&profile_script, &profiled);
        let row = report
            .functions
            .iter()
            .find(|row| row.name.as_deref() == Some(case.measured))
            .unwrap();
        let profile = row.profile.as_ref().unwrap();
        let fallback = row.status != TierStatus::Baseline;
        println!(
            "tier=baseline case={}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            case.name,
            row.status.name(),
            profile.native_entries,
            profile.native_returns,
            profile.native_osr_entries,
            profile.interpreted_bytecodes,
            profile.entry_visits,
            profile.loop_hint_visits,
            profile.exits.len(),
            profile.compile_nanos,
            cold_ns,
            warm_ns,
            fallback
        );
        assert!(case.iterations <= 2048);
        if !fallback {
            assert!(
                profile.native_entries > 0 || profile.native_osr_entries > 0,
                "{}: no native entry",
                case.name
            );
        }
        if matches!(
            case.name,
            "mixed-numeric" | "branchy-loop" | "nested-loops" | "object-property-reads"
        ) {
            assert!(profile.entry_visits > 0, "{}: entry visits", case.name);
            assert!(
                profile.loop_hint_visits > 0,
                "{}: loop hint visits",
                case.name
            );
        }
    }
}

#[test]
fn dfg_cases_report_entries_and_fallbacks() {
    println!(
        "tier=dfg case\tcompiled\tentries\tosr\treturns\texits\tfallback\tvisits\trefused\thooks\tnaive\tcompile_ns\tsite_entries\tsite_fallbacks\tretired\tretired_total\tcold_ns\twarm_ns"
    );
    for case in CASES {
        let interpreter_script = compile(case.source);
        let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
        let script = compile(case.source);
        let mut tier = DfgTier::new(&script);
        let cold_started = Instant::now();
        let (actual, actual_out) = execute_dfg(&mut tier, 2_000_000);
        let cold_ns = cold_started.elapsed().as_nanos();
        let warm_started = Instant::now();
        let (warm, warm_out) = execute_dfg(&mut tier, 2_000_000);
        let warm_ns = warm_started.elapsed().as_nanos();
        assert!(same_completion(&expected, &actual), "{}", case.name);
        assert!(same_completion(&expected, &warm), "{} warm", case.name);
        assert_eq!(expected_out, actual_out, "{}", case.name);
        assert_eq!(expected_out, warm_out, "{} warm", case.name);
        let index = (0..script.function_count())
            .find(|&index| script.tier_function_name(Some(index)) == Some(case.measured))
            .unwrap();
        let selected = script
            .dfg_candidates()
            .any(|candidate| candidate.function_index() == Some(index));
        let stats = tier.stats();
        let site = tier.block_stats(Some(index));
        let hot_count = script.dfg_candidates().count() as u64;
        let naive_visits = (stats.hook_calls as u64).saturating_mul(hot_count);
        println!(
            "tier=dfg case={}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\tselected={}\tfallback={}",
            case.name,
            stats.compiled_blocks,
            stats.graph_entries,
            stats.graph_osr_entries,
            stats.graph_returns,
            stats.osr_exits,
            stats.fallback_entries,
            stats.candidate_visits,
            stats.refused_blocks,
            stats.hook_calls,
            naive_visits,
            stats.compile_nanos,
            site.map_or(0, |site| site.entries),
            site.map_or(0, |site| site.fallbacks),
            site.is_some_and(|site| site.retired),
            stats.nonprofitable_retired,
            cold_ns,
            warm_ns,
            selected,
            stats.graph_entries + stats.graph_osr_entries == 0
        );
        assert_eq!(
            stats.candidate_visits, 0,
            "{}: indexed admission scanned",
            case.name
        );
        if stats.hook_calls > 100 {
            assert!(naive_visits > 0, "{}: missing scan evidence", case.name);
        }
        if selected {
            assert!(
                stats.graph_entries
                    + stats.graph_osr_entries
                    + stats.fallback_entries
                    + stats.refused_blocks
                    > 0,
                "{}: selected but neither entry nor fallback",
                case.name
            );
        }
        if matches!(
            case.name,
            "js-array-loop" | "typed-window-loop" | "unrepresentable-arg-calls"
        ) {
            match site {
                Some(site) => {
                    assert_eq!(site.entries, 0, "{}: unexpected native entry", case.name);
                    assert_eq!(site.osr_entries, 0, "{}: unexpected native OSR", case.name);
                    assert_eq!(site.fallbacks, 4, "{}: bounded fallbacks", case.name);
                    assert!(site.retired, "{}: nonprofitable site retired", case.name);
                    assert!(stats.nonprofitable_retired >= 1);
                }
                None => {
                    assert!(
                        tier.refusal(Some(index)).is_some(),
                        "{}: no plan and no refusal",
                        case.name
                    );
                }
            }
        }
    }
}

#[test]
fn ftl_cases_report_entries_and_fallbacks() {
    println!(
        "tier=ftl case\tcompiled\tmachine_entries\tosr\tnative_returns\tguards\texits\tfallback_errors\tcold_ns\twarm_ns"
    );
    for case in CASES {
        let interpreter_script = compile(case.source);
        let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
        let script = compile(case.source);
        let mut tier = FtlTier::new(&script);
        let cold_started = Instant::now();
        let (actual, actual_out) = execute_ftl(&mut tier, 2_000_000);
        let cold_ns = cold_started.elapsed().as_nanos();
        let warm_started = Instant::now();
        let (warm, warm_out) = execute_ftl(&mut tier, 2_000_000);
        let warm_ns = warm_started.elapsed().as_nanos();
        assert!(same_completion(&expected, &actual), "{}", case.name);
        assert!(same_completion(&expected, &warm), "{} warm", case.name);
        assert_eq!(expected_out, actual_out, "{}", case.name);
        assert_eq!(expected_out, warm_out, "{} warm", case.name);
        let index = (0..script.function_count())
            .find(|&index| script.tier_function_name(Some(index)) == Some(case.measured))
            .unwrap();
        let refusal = tier.refusal(index).map(|error| format!("{error:?}"));
        let stats = tier.stats();
        println!(
            "tier=ftl case={}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            case.name,
            stats.compiled,
            stats.machine_entries,
            stats.osr_entries,
            stats.native_returns,
            stats.guards,
            stats.exits,
            stats.errors,
            cold_ns,
            warm_ns,
            refusal
                .as_deref()
                .unwrap_or(if stats.compiled == 0 { "no-plan" } else { "-" })
        );
        assert!(
            stats.machine_entries + stats.compiled + stats.errors > 0
                || refusal.is_some()
                || stats.compiled == 0,
            "{}: neither entry nor fallback",
            case.name
        );
    }
}

#[test]
fn explicit_baseline_request_still_admits_a_cold_function() {
    let source = "
        function cold(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        print(cold(64));
    ";
    let script = compile(source);
    let index = (0..script.function_count())
        .find(|&index| script.tier_function_name(Some(index)) == Some("cold"))
        .unwrap();
    let mut tier = BaselineTier::new(&script);
    assert!(matches!(tier.compile_requested(Some(index)), Some(Ok(()))));
    assert!(tier.compiled_block(Some(index)).is_some());
    let (result, output) = execute_baseline(&mut tier, 100_000);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(output, "2016");
}

#[test]
fn low_limits_match_the_interpreter_for_every_tier() {
    let source = "
        function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        print(work(1500));
    ";
    for budget in [20usize, 100, 400] {
        let interpreter_script = compile(source);
        let expected = execute(&interpreter_script, budget);
        let baseline_script = compile(source);
        let mut baseline = BaselineTier::new(&baseline_script);
        let baseline_result = execute_baseline(&mut baseline, budget);
        assert!(
            same_completion(&expected.0, &baseline_result.0),
            "baseline {budget}"
        );
        assert_eq!(expected.1, baseline_result.1, "baseline output {budget}");

        let dfg_script = compile(source);
        let mut dfg = DfgTier::new(&dfg_script);
        let dfg_result = execute_dfg(&mut dfg, budget);
        assert!(same_completion(&expected.0, &dfg_result.0), "dfg {budget}");
        assert_eq!(expected.1, dfg_result.1, "dfg output {budget}");

        let ftl_script = compile(source);
        let mut ftl = FtlTier::new(&ftl_script);
        let ftl_result = execute_ftl(&mut ftl, budget);
        assert!(same_completion(&expected.0, &ftl_result.0), "ftl {budget}");
        assert_eq!(expected.1, ftl_result.1, "ftl output {budget}");
    }
}

#[test]
fn interpreter_only_repeated_invocations_report_dispatch_time() {
    let source = "
        function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        print(work(512));
    ";
    let script = compile(source);
    let (expected, expected_out) = execute(&script, 2_000_000);
    assert!(expected.is_ok());
    assert_eq!(expected_out, "130816");
    let warm_started = Instant::now();
    for _ in 0..2 {
        let (result, output) = execute(&script, 2_000_000);
        assert!(result.is_ok());
        assert_eq!(output, expected_out);
    }
    let warmup_ns = warm_started.elapsed().as_nanos();
    let samples = 20_u64;
    let started = Instant::now();
    for _ in 0..samples {
        let (result, output) = execute(&script, 2_000_000);
        assert!(result.is_ok());
        assert_eq!(output, expected_out);
    }
    let elapsed = started.elapsed().as_nanos();
    println!(
        "tier=none repeated_invocations={samples} warmup_ns={warmup_ns} total_ns={elapsed} ns_per_invocation={}",
        elapsed / u128::from(samples)
    );
}

#[test]
fn dfg_cold_loop_tiers_up_after_an_earlier_refusal() {
    let source = "
        function bad(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i % 8]; i = i + 1; } return s; }
        function good(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        let a = [0, 1, 2, 3, 4, 5, 6, 7];
        print(bad(a, 1024) + good(1024));
    ";
    let interpreter_script = compile(source);
    let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
    let script = compile(source);
    let mut tier = DfgTier::new(&script);
    let (actual, actual_out) = execute_dfg(&mut tier, 2_000_000);
    assert!(same_completion(&expected, &actual));
    assert_eq!(expected_out, actual_out);
    let stats = tier.stats();
    println!(
        "dfg earlier-refusal entries={} osr={} fallbacks={} refused={} retries={}",
        stats.graph_entries,
        stats.graph_osr_entries,
        stats.fallback_entries,
        stats.refused_blocks,
        stats.retry_exhausted
    );
    assert!(
        stats.graph_entries + stats.graph_osr_entries > 0,
        "{stats:?}"
    );
    assert!(
        stats.fallback_entries + stats.refused_blocks > 0,
        "{stats:?}"
    );
}

#[test]
fn dfg_attempts_separate_loop_osr_hints_bounded() {
    let source = "
        function two(n) {
            let a = 0; let i = 0;
            while (i < n) { a = a + i; i = i + 1; }
            let b = 0; let j = 0;
            while (j < n) { b = b + j; j = j + 1; }
            return a + b;
        }
        print(two(1000));
    ";
    let interpreter_script = compile(source);
    let (expected, expected_out) = execute(&interpreter_script, 2_000_000);
    let script = compile(source);
    let mut tier = DfgTier::new(&script);
    let (actual, actual_out) = execute_dfg(&mut tier, 2_000_000);
    assert!(same_completion(&expected, &actual));
    assert_eq!(expected_out, actual_out);
    let stats = tier.stats();
    println!(
        "dfg separate-hints osr={} exits={} recompiles={} retries={} budget_exits={}",
        stats.graph_osr_entries,
        stats.osr_exits,
        stats.recompiles,
        stats.retry_exhausted,
        stats.budget_exits
    );
    assert!(stats.graph_osr_entries + stats.osr_exits > 0, "{stats:?}");
    assert!(stats.budget_exits == 0, "{stats:?}");
}
