// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in release-style performance evidence for the Baseline tier.
//!
//! These tests execute real scripts through compilation, an explicit or
//! warm-up-driven promotion, and two executions in the same Baseline session.
//! They assert correctness and counters, print timing evidence, and never
//! assert a speed threshold.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::tier_report::{TierReport, TierStatus};
use std::process::{Command, Output};
use std::time::Instant;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).unwrap()
}

fn function_index(script: &Script, name: &str) -> usize {
    (0..script.function_count())
        .find(|&index| script.tier_function_name(Some(index)) == Some(name))
        .unwrap_or_else(|| panic!("missing function {name}"))
}

fn execute(
    script: &Script,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, Vec<Vec<String>>) {
    let mut output = Vec::new();
    let result = script.execute_value_with_output_result(budget, |args| {
        output.push(args.iter().map(ToString::to_string).collect());
        Ok(())
    });
    (result, output)
}

fn execute_tier(
    tier: &mut BaselineTier<'_>,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, Vec<Vec<String>>) {
    let mut output = Vec::new();
    let result = tier.execute_value_with_output_result(budget, |args| {
        output.push(args.iter().map(ToString::to_string).collect());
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
    promoted: &'static [&'static str],
    measured: &'static str,
    work_units: u64,
    expect_osr: bool,
    expect_slow_exit: bool,
    expect_refused: bool,
    warm_up_naturally: bool,
}

struct Evidence {
    case: &'static Case,
    status: String,
    refusal: Option<String>,
    interpreter_only: bool,
    compile_nanos: u128,
    profile_compile_nanos: u64,
    cold_nanos: u128,
    warm_nanos: u128,
    warm_nanos_per_unit: f64,
    interpreter_warm_nanos_per_unit: f64,
    interpreted_bytecodes: u64,
    native_entries: u64,
    native_returns: u64,
    native_osr_entries: u64,
    budget_exits: u64,
    exit_sites: usize,
    exit_count: u64,
    native_call_handoffs: usize,
    native_property_handoffs: usize,
    completion_parity: bool,
    output_parity: bool,
}

const CASES: &[Case] = &[
    Case {
        name: "integer-loop",
        source: "
            function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
            print(sum(2000));
        ",
        promoted: &["sum"],
        measured: "sum",
        work_units: 2000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "branchy-loop",
        source: "
            function choose(n) {
                let s = 0; let i = 0;
                while (i < n) {
                    if ((i & 1) === 0) s = s + i; else s = s - 1;
                    i = i + 1;
                }
                return s;
            }
            print(choose(2000));
        ",
        promoted: &["choose"],
        measured: "choose",
        work_units: 2000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "nested-loops",
        source: "
            function nested(n) {
                let s = 0;
                for (let i = 0; i < n; i = i + 1) {
                    for (let j = 0; j < 16; j = j + 1) s = s + i + j;
                }
                return s;
            }
            print(nested(200));
        ",
        promoted: &["nested"],
        measured: "nested",
        work_units: 3200,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "monomorphic-calls",
        source: "
            function inc(x) { return x + 1; }
            function run(n) { let s = 0; let i = 0; while (i < n) { s = inc(s); i = i + 1; } return s; }
            print(run(2000));
        ",
        promoted: &["inc", "run"],
        measured: "run",
        work_units: 2000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "arithmetic-exit",
        source: "
            function mix(a, b) { return a + b; }
            function run(n) { let s = 0; let i = 0; while (i < n) { s = mix(s, 1); i = i + 1; } return s; }
            print(run(2000));
            print(mix('a', 'b'));
            // String addition can stay native. Object coercion needs a slow exit.
            print(mix(1, { valueOf() { return 2; } }));
        ",
        promoted: &["mix", "run"],
        measured: "mix",
        work_units: 2000,
        expect_osr: false,
        expect_slow_exit: true,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "typed-array-reads",
        source: "
            function sumTyped(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i]; i = i + 1; } return s; }
            let a = new Uint8Array(256);
            for (let i = 0; i < 256; i = i + 1) a[i] = i;
            print(sumTyped(a, 256));
        ",
        promoted: &["sumTyped"],
        measured: "sumTyped",
        work_units: 256,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "plain-array-reads",
        source: "
            function sumPlain(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i]; i = i + 1; } return s; }
            let a = [];
            for (let i = 0; i < 256; i = i + 1) a[i] = i;
            print(sumPlain(a, 256));
        ",
        promoted: &["sumPlain"],
        measured: "sumPlain",
        work_units: 256,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "object-property-reads",
        source: "
            function sumProps(o, n) { let s = 0; let i = 0; while (i < n) { s = s + o.value; i = i + 1; } return s; }
            let o = { value: 3 };
            print(sumProps(o, 2000));
        ",
        promoted: &["sumProps"],
        measured: "sumProps",
        work_units: 2000,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: false,
    },
    Case {
        name: "natural-warmup-osr",
        source: "
            function osr(n) { let s = 0; let i = 0; while (i < n) { s = s + 1; i = i + 1; } return s; }
            print(osr(2000));
        ",
        promoted: &[],
        measured: "osr",
        work_units: 2000,
        expect_osr: true,
        expect_slow_exit: false,
        expect_refused: false,
        warm_up_naturally: true,
    },
    Case {
        name: "interpreter-only-control",
        source: "
            function withEval(n) { eval('n'); return n + 1; }
            print(withEval(1));
        ",
        promoted: &["withEval"],
        measured: "withEval",
        work_units: 1,
        expect_osr: false,
        expect_slow_exit: false,
        expect_refused: true,
        warm_up_naturally: false,
    },
];

fn request_functions(case: &Case, script: &Script, tier: &mut BaselineTier<'_>) {
    for name in case.promoted {
        let result = tier
            .compile_requested(Some(function_index(script, name)))
            .unwrap();
        assert_eq!(
            result.is_err(),
            case.expect_refused,
            "{}: {result:?}",
            case.name
        );
    }
}

fn measure(case: &'static Case) -> Evidence {
    const BUDGET: usize = 5_000_000;
    let interpreter_script = compile(case.source);
    let (cold_interp, cold_output) = execute(&interpreter_script, BUDGET);
    assert!(cold_interp.is_ok(), "{}: {cold_interp:?}", case.name);
    let interpreter_started = Instant::now();
    let (warm_interp, interpreter_output) = execute(&interpreter_script, BUDGET);
    let interpreter_warm_nanos = interpreter_started.elapsed().as_nanos();
    assert!(
        same_completion(&cold_interp, &warm_interp),
        "{}: interpreter runs diverged",
        case.name
    );

    // Time uninstrumented runs, then replay on a new script with counters enabled.
    let timed = compile(case.source);
    let mut timed_tier = BaselineTier::new(&timed);
    let start = Instant::now();
    request_functions(case, &timed, &mut timed_tier);
    let compile_nanos = if case.warm_up_naturally {
        0
    } else {
        start.elapsed().as_nanos()
    };
    let cold_started = Instant::now();
    let (cold_baseline, actual_output) = execute_tier(&mut timed_tier, BUDGET);
    let cold_nanos = cold_started.elapsed().as_nanos();
    assert_eq!(cold_output, actual_output);
    let warm_started = Instant::now();
    let (warm_baseline, baseline_output) = execute_tier(&mut timed_tier, BUDGET);
    let warm_nanos = warm_started.elapsed().as_nanos();
    assert!(
        same_completion(&cold_baseline, &cold_interp),
        "{}: cold completion diverged",
        case.name
    );

    let script = compile(case.source);
    let mut tier = BaselineTier::new(&script);
    tier.enable_profiling();
    request_functions(case, &script, &mut tier);
    for _ in 0..2 {
        let (outcome, output) = execute_tier(&mut tier, BUDGET);
        assert!(same_completion(&outcome, &warm_interp));
        assert_eq!(output, interpreter_output);
    }
    let report = TierReport::from_tier(&script, &tier);
    match case.measured {
        "sumTyped" => assert!(report.stats.typed_native.loads > 0),
        "sumPlain" => assert!(report.stats.array_native.gets > 0),
        _ => {}
    }
    let row = report
        .functions
        .iter()
        .find(|function| function.name.as_deref() == Some(case.measured))
        .unwrap_or_else(|| panic!("{}: no report row for {}", case.name, case.measured));
    let profile = row.profile.as_ref().unwrap_or_else(|| {
        panic!(
            "{}: profile unavailable; status {:?}",
            case.name, row.status
        )
    });
    let exit_count =
        profile.exits.iter().map(|site| site.count).sum::<u64>() + profile.omitted_exit_events;

    let completion_parity = same_completion(&warm_baseline, &warm_interp);
    let output_parity = baseline_output == interpreter_output;
    assert!(
        completion_parity,
        "{}: budget/completion diverged",
        case.name
    );
    assert!(output_parity, "{}: printed output diverged", case.name);
    if case.expect_refused {
        assert_eq!(row.status, TierStatus::Refused, "{}", case.name);
        assert!(row.refusal.is_some(), "{}: missing refusal", case.name);
        assert_eq!(profile.native_entries, 0, "{}", case.name);
    } else {
        assert_eq!(row.status, TierStatus::Baseline, "{}", case.name);
        assert!(
            profile.native_entries > 0,
            "{}: no native entries",
            case.name
        );
        assert!(
            profile.native_returns > 0,
            "{}: no native returns",
            case.name
        );
        if case.expect_osr {
            assert!(
                profile.native_osr_entries > 0,
                "{}: no OSR entries",
                case.name
            );
        }
        if case.expect_slow_exit {
            assert!(
                report.stats.slow_exits > 0 && exit_count > 0,
                "{}: expected a slow exit",
                case.name
            );
        }
    }

    let work_units = case.work_units.max(1);
    Evidence {
        case,
        status: row.status.name().to_owned(),
        refusal: row.refusal.clone(),
        interpreter_only: row.status != TierStatus::Baseline,
        compile_nanos,
        profile_compile_nanos: profile.compile_nanos,
        cold_nanos,
        warm_nanos,
        warm_nanos_per_unit: warm_nanos as f64 / work_units as f64,
        interpreter_warm_nanos_per_unit: interpreter_warm_nanos as f64 / work_units as f64,
        interpreted_bytecodes: profile.interpreted_bytecodes,
        native_entries: profile.native_entries,
        native_returns: profile.native_returns,
        native_osr_entries: profile.native_osr_entries,
        budget_exits: profile.budget_exits,
        exit_sites: profile.exits.len(),
        exit_count,
        native_call_handoffs: report.stats.native_call_handoffs,
        native_property_handoffs: report.stats.native_property_handoffs,
        completion_parity,
        output_parity,
    }
}

#[test]
#[ignore = "bounded release measurement, run explicitly"]
fn baseline_performance_harness_reports_structured_evidence() {
    println!(
        "counter-availability profile=interpreted,native_entries,returns,osr,budget_exits,exit_sites,compiles,compile_nanos stats=global_entries,osr,returns,handoffs,cache,slow_exits,budget_exits report=status,compiles,refusal,jettisons,profile"
    );
    println!(
        "case\tstatus\tinterp_only\tcompile_ns\tprofile_compile_ns\tcold_ns\twarm_ns\twarm_ns_per_unit\treference_ns_per_unit\tinterpreted\tentries\treturns\tosr\tbudget_exits\texit_sites\texit_count\tcall_handoffs\tproperty_handoffs\tcompletion_parity\toutput_parity\trefusal"
    );
    let mut evidence = Vec::new();
    for case in CASES {
        evidence.push(measure(case));
    }
    for row in &evidence {
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.case.name,
            row.status,
            row.interpreter_only,
            row.compile_nanos,
            row.profile_compile_nanos,
            row.cold_nanos,
            row.warm_nanos,
            row.warm_nanos_per_unit,
            row.interpreter_warm_nanos_per_unit,
            row.interpreted_bytecodes,
            row.native_entries,
            row.native_returns,
            row.native_osr_entries,
            row.budget_exits,
            row.exit_sites,
            row.exit_count,
            row.native_call_handoffs,
            row.native_property_handoffs,
            row.completion_parity,
            row.output_parity,
            row.refusal.as_deref().unwrap_or("-"),
        );
    }
    let mut ranked: Vec<_> = evidence.iter().collect();
    ranked.sort_by(|left, right| {
        let left_ratio = left.warm_nanos_per_unit / left.interpreter_warm_nanos_per_unit.max(0.001);
        let right_ratio =
            right.warm_nanos_per_unit / right.interpreter_warm_nanos_per_unit.max(0.001);
        right_ratio.total_cmp(&left_ratio)
    });
    for (rank, row) in ranked.iter().enumerate() {
        let ratio = row.warm_nanos_per_unit / row.interpreter_warm_nanos_per_unit.max(0.001);
        println!(
            "bottleneck-rank {} {} warm_ns_per_unit={:.3} reference_ns_per_unit={:.3} ratio={:.3}",
            rank + 1,
            row.case.name,
            row.warm_nanos_per_unit,
            row.interpreter_warm_nanos_per_unit,
            ratio,
        );
    }
    assert!(
        evidence.iter().any(|row| !row.interpreter_only)
            && evidence
                .iter()
                .any(|row| row.interpreter_only && row.case.expect_refused),
        "expected native and fallback evidence"
    );
    assert!(
        evidence
            .iter()
            .all(|row| row.completion_parity && row.output_parity),
        "every case must preserve output and completion"
    );
}

#[test]
fn baseline_budget_parity_holds_for_small_and_large_budgets() {
    let source = "
        function work(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i = i + 1; } return s; }
        print(work(400));
    ";
    for budget in [50usize, 200, 1000, 10_000, 200_000] {
        let interpreter_script = compile(source);
        let expected = execute(&interpreter_script, budget).0;

        let script = compile(source);
        let mut tier = BaselineTier::new(&script);
        let index = function_index(&script, "work");
        tier.compile_requested(Some(index)).unwrap().unwrap();
        let actual = execute_tier(&mut tier, budget).0;
        assert!(
            same_completion(&expected, &actual),
            "budget {budget}: interpreter {expected:?} baseline {actual:?}"
        );
    }
}

fn run_shell(command: &mut Command, source: &str) -> Output {
    command.args(["-e", source]).output().unwrap()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and RUST_SHELL"]
fn bounded_in_script_timings_match_matched_workloads() {
    let workloads = [
        (
            "integer",
            "function work(n){let s=0;let i=0;while(i<n){s=s+i;i=i+1}return s}",
            600,
        ),
        (
            "nested",
            "function work(n){let s=0;for(let i=0;i<n;i=i+1){for(let j=0;j<8;j=j+1)s=s+i+j}return s}",
            120,
        ),
        (
            "calls",
            "function inc(x){return x+1}function work(n){let s=0;let i=0;while(i<n){s=inc(s);i=i+1}return s}",
            600,
        ),
    ];
    for (name, definitions, n) in workloads {
        let source = format!(
            "{definitions}\nwork({n});for (let sample = 0; sample < 3; sample = sample + 1) {{ let t = $262.agent.monotonicNow(); let r = work({n}); print(r, $262.agent.monotonicNow() - t); }}"
        );
        let native = run_shell(
            &mut Command::new(std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC")),
            &source,
        );
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{name}: native {native:?}"
        );
        let ours = run_shell(
            Command::new(std::env::var_os("RUST_SHELL").expect("set bounded RUST_SHELL"))
                .arg(env!("CARGO_BIN_EXE_jsc"))
                .arg("--baseline-jit"),
            &source,
        );
        assert!(
            ours.status.success() && ours.stderr.is_empty(),
            "{name}: ours {ours:?}"
        );
        let native_lines: Vec<_> = String::from_utf8(native.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        let our_lines: Vec<_> = String::from_utf8(ours.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(native_lines.len(), 3, "{name}: native samples");
        assert_eq!(our_lines.len(), 3, "{name}: our samples");
        for (native_line, our_line) in native_lines.iter().zip(&our_lines) {
            let native_fields: Vec<_> = native_line.split_whitespace().collect();
            let our_fields: Vec<_> = our_line.split_whitespace().collect();
            assert_eq!(native_fields.len(), 2, "{name}: {native_line}");
            assert_eq!(our_fields.len(), 2, "{name}: {our_line}");
            assert_eq!(native_fields[0], our_fields[0], "{name}: result");
            assert!(
                native_fields[1]
                    .parse::<f64>()
                    .is_ok_and(|time| time.is_finite() && time >= 0.0),
                "{name}: native time {native_line}"
            );
            assert!(
                our_fields[1]
                    .parse::<f64>()
                    .is_ok_and(|time| time.is_finite() && time >= 0.0),
                "{name}: our time {our_line}"
            );
        }
    }
}
