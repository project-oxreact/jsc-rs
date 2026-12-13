// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{BaselineTier, JettisonReason};
use jsc_rs::compiler::compile;
use jsc_rs::tier_report::{FunctionId, JitTier, MAX_REPORT_FUNCTIONS, TierReport, TierStatus};
use std::process::{Command, Output};

fn compile_js(source: &str) -> jsc_rs::compiler::Script {
    let source: Vec<u16> = source.encode_utf16().collect();
    compile(&source).unwrap()
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(args)
        .output()
        .unwrap()
}

const PROMOTE: &str = "
    function step(a, b) {
        let x = a + b;
        let y = x - 3;
        return y;
    }
    function cold(a) { return a; }
    let acc = 0;
    for (var i = 0; i < 40; i++) acc = acc + step(i, 5);
    print(acc + cold(1));
";

#[test]
fn report_uses_stable_function_ids_for_requested_promotion() {
    let script = compile_js(PROMOTE);
    let expected = script.execute_value(200_000).unwrap();
    let mut tier = BaselineTier::new(&script);
    tier.compile_requested(Some(0)).unwrap().unwrap();
    let value = tier.execute_value(200_000).unwrap();
    assert_eq!(value, expected);

    let report = TierReport::from_tier(&script, &tier);
    assert_eq!(report.script, script.tier_id());
    assert_eq!(report.functions[0].id, FunctionId::new(&script, None));
    assert_eq!(report.functions[0].status, TierStatus::Interpreter);
    assert_eq!(report.functions[1].id, FunctionId::new(&script, Some(0)));
    assert_eq!(report.functions[1].status, TierStatus::Baseline);
    assert_eq!(report.functions[1].compiles, 1);
    assert_eq!(report.functions[1].name.as_deref(), Some("step"));
    assert!(report.stats.native_entries > 0, "{:?}", report.stats);
    assert!(report.stats.native_returns > 0, "{:?}", report.stats);
    assert_eq!(report.functions[2].status, TierStatus::Interpreter);
    assert_eq!(report.omitted_functions, 0);

    let again = TierReport::from_tier(&script, &tier);
    assert_eq!(report.functions[1].id, again.functions[1].id);
    assert_eq!(report.summary(), again.summary());
    let rendered = report.render();
    assert!(rendered.contains("tier fn0 name=step status=baseline compiles=1"));
    assert!(rendered.contains("tier-support baseline=available dfg=unsupported"));
}

#[test]
fn refusal_is_reported_without_fabricating_native_success() {
    let source = "
        function withEval(x) { eval('x'); return x; }
        withEval(41) + 1;
    ";
    let script = compile_js(source);
    let expected = script.execute_value(100_000).unwrap();
    let mut tier = BaselineTier::new(&script);
    let refused = tier.compile_requested(Some(0)).unwrap();
    assert!(refused.is_err());
    let value = tier.execute_value(100_000).unwrap();
    assert_eq!(value, expected);

    let report = TierReport::from_tier(&script, &tier);
    let function = &report.functions[1];
    assert_eq!(function.status, TierStatus::Refused);
    assert_eq!(function.compiles, 0);
    assert!(report.stats.native_entries == 0);
    let refusal = function.refusal.as_deref().unwrap();
    assert!(refusal.contains("direct eval"), "{refusal}");
    assert!(report.render().contains("status=refused"));
}

#[test]
fn jettison_counts_and_reasons_come_from_the_session() {
    let source = "
        function mix(a, b) { return a + b; }
        for (var i = 0; i < 20; i++) mix(i, 1);
        mix('a', 'b'); // Guarded string materialization resumes natively.
        mix(false, 1); // Force the numeric guard exit used by the report.
    ";
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    tier.compile_requested(Some(0)).unwrap().unwrap();
    tier.execute_value(100_000).unwrap();

    let report = TierReport::from_tier(&script, &tier);
    let function = &report.functions[1];
    assert_eq!(function.status, TierStatus::Baseline);
    assert_eq!(report.stats.slow_exits, 1);
    assert_eq!(function.jettisons, 0);
    assert_eq!(function.last_jettison, None);
    assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
    let report = TierReport::from_tier(&script, &tier);
    let function = &report.functions[1];
    assert_eq!(function.status, TierStatus::Interpreter);
    assert_eq!(function.jettisons, 1);
    assert_eq!(function.last_jettison, Some(JettisonReason::Explicit));
    assert!(
        report
            .render()
            .contains("jettisons=1 last_jettison=explicit")
    );
    assert_eq!(tier.recompile_block(Some(0)), Ok(true));
    assert_eq!(
        TierReport::from_tier(&script, &tier).functions[1].compiles,
        2
    );
}

#[test]
fn reports_are_bounded_by_function_count() {
    let mut source = String::new();
    for index in 0..(MAX_REPORT_FUNCTIONS + 4) {
        source.push_str(&format!("function f{index}(x) {{ return x + {index}; }}\n"));
    }
    source.push_str("f0(1);\n");
    let script = compile_js(&source);
    let tier = BaselineTier::new(&script);
    let report = TierReport::from_tier(&script, &tier);
    assert_eq!(report.functions.len(), MAX_REPORT_FUNCTIONS);
    assert_eq!(
        report.omitted_functions,
        script.function_count() + 1 - MAX_REPORT_FUNCTIONS
    );
    assert!(report.render().contains("more function(s) omitted"));
}

#[test]
fn cli_requests_promote_and_report_real_baseline_status() {
    let out = run(&[
        "--baseline-jit",
        "--baseline-report",
        "--baseline-request=fn0",
        "-e",
        PROMOTE,
    ]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("tier-report script="), "{stderr}");
    assert!(
        stderr.contains("tier fn0 name=step status=baseline compiles=1"),
        "{stderr}"
    );
    assert!(
        stderr.contains("tier-support baseline=available"),
        "{stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "861\n");
}

#[test]
fn cli_rejects_invalid_and_unavailable_tier_requests() {
    for (args, message) in [
        (
            vec!["--baseline-report", "-e", "1"],
            "--baseline-report requires --baseline-jit",
        ),
        (
            vec!["--baseline-jit", "--baseline-profile", "-e", "1"],
            "--baseline-profile requires --baseline-report",
        ),
        (
            vec!["--baseline-jit", "--baseline-request=dfg", "-e", "1"],
            "DFG tier is not available",
        ),
        (
            vec![
                "--baseline-jit",
                "--baseline-request=fn99",
                "-e",
                "function f(){}",
            ],
            "out of range",
        ),
        (
            vec!["--baseline-jit", "--baseline-request=bogus", "-e", "1"],
            "invalid Baseline request",
        ),
    ] {
        let out = run(&args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}

const DIRECTIVES: &str = "
        function target(x) { return x + 1; }
        noOSRExitFuzzing(target);
        optimizeNextInvocation(target);
        print(numberOfDFGCompiles(target), isFinalTier(target),
              reoptimizationRetryCount(target), target(41));
    ";

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn observable_directives_match_native() {
    let native = Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
        .args(["-e", DIRECTIVES])
        .output()
        .unwrap();
    assert!(
        native.status.success() && native.stderr.is_empty(),
        "{native:?}"
    );
    let ours = run(&["--baseline-jit", "-e", DIRECTIVES]);
    assert!(ours.status.success() && ours.stderr.is_empty(), "{ours:?}");
    assert_eq!(ours.stdout, native.stdout);
}

#[test]
fn interpreter_and_baseline_agree_on_observable_directives() {
    let source = DIRECTIVES;
    let interpreted = run(&["-e", source]);
    let baseline = run(&["--baseline-jit", "-e", source]);
    assert!(interpreted.status.success(), "{interpreted:?}");
    assert!(baseline.status.success(), "{baseline:?}");
    assert_eq!(interpreted.stdout, baseline.stdout);
    assert_eq!(interpreted.stdout, b"0 false 0 42\n");
}

#[test]
fn bound_wrappers_keep_reports_scoped_to_the_script() {
    let source = "
        function step(a, b) { return a + b; }
        function run() {
            let bound = step.bind(null, 5);
            let acc = 0;
            for (var i = 0; i < 30; i++) acc = bound(i);
            return acc;
        }
        run();
    ";
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    for index in 0..script.function_count() {
        let _ = tier.compile_requested(Some(index));
    }
    tier.execute_value(200_000).unwrap();
    let report = TierReport::from_tier(&script, &tier);
    assert_eq!(report.functions.len(), script.function_count() + 1);
    let step = report
        .functions
        .iter()
        .find(|function| function.name.as_deref() == Some("step"))
        .unwrap();
    assert_eq!(step.status, TierStatus::Baseline);
    assert!(report.stats.native_entries > 0, "{:?}", report.stats);
    assert_eq!(report.omitted_functions, 0);
}

#[test]
fn eval_code_does_not_add_function_rows() {
    let source = "
        function hot(a, b) { return a + b; }
        eval('function inner(x) { return x + 1; }');
        hot(1, 2) + inner(1);
    ";
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    let _ = tier.compile_requested(Some(0));
    tier.execute_value(200_000).unwrap();
    let report = TierReport::from_tier(&script, &tier);
    assert_eq!(report.functions.len(), script.function_count() + 1);
    assert_eq!(report.omitted_functions, 0);
    assert!(
        report
            .functions
            .iter()
            .all(|function| function.name.as_deref() != Some("inner")),
        "eval code must not add report rows: {report:?}"
    );
}

#[test]
fn gc_keeps_stable_ids_in_the_report() {
    let source = "
        function step(a, b) { return a + b; }
        let acc = 0;
        for (var i = 0; i < 50; i++) acc = step(acc, i);
        gc();
        for (var j = 0; j < 50; j++) acc = step(acc, j);
        acc;
    ";
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    tier.compile_requested(Some(0)).unwrap().unwrap();
    let _ = tier.execute_value(500_000);
    let report = TierReport::from_tier(&script, &tier);
    assert_eq!(report.functions[1].status, TierStatus::Baseline);
    assert_eq!(report.functions[1].compiles, 1);
    assert_eq!(
        report.functions[1].id,
        FunctionId::new(&script, Some(0)),
        "GC must not change stable function IDs"
    );
    assert!(report.stats.native_entries > 0, "{:?}", report.stats);
}

#[test]
fn budget_exits_are_reported_without_promotion_claims() {
    let source = "
        function work(n) {
            let s = 0;
            let i = 0;
            while (i < n) { s = s + i; i = i + 1; }
            return s;
        }
        work(1000);
    ";
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    tier.compile_requested(Some(0)).unwrap().unwrap();
    assert!(tier.execute_value(2_000).is_err());
    let report = TierReport::from_tier(&script, &tier);
    assert!(report.stats.budget_exits > 0, "{:?}", report.stats);
    assert!(report.summary().contains("budget_exits="));
    assert_eq!(report.functions[1].status, TierStatus::Baseline);
}

#[test]
fn cli_module_report_covers_the_entry_script() {
    let directory = std::env::temp_dir();
    let tag = std::process::id();
    let module = directory.join(format!("jsc_tier_{tag}.mjs"));
    std::fs::write(
        &module,
        "export function bump(x) { return x + 1; }\nprint(bump(41));\n",
    )
    .unwrap();
    let out = run(&[
        "-m",
        "--baseline-jit",
        "--baseline-report",
        "--baseline-request=fn0",
        module.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_file(&module);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("tier-report script="), "{stderr}");
    assert!(
        stderr.contains("tier fn0 name=bump status=baseline compiles=1"),
        "{stderr}"
    );
}

#[test]
fn cold_function_profile_counts_each_dispatched_instruction() {
    let script = compile_js("function add(a,b){return a+b} add(2,3)");
    let block = script.function_block(0).unwrap();
    // The compiler also emits an implicit return after the explicit one.
    let expected = 1 + jsc_rs::bytecode::instructions(&block.bytecode().bytes)
        .position(|inst| inst.unwrap().opcode().name == "op_ret")
        .unwrap() as u64;
    assert!(expected > 1);
    let mut tier = BaselineTier::new(&script);
    tier.enable_profiling();
    tier.execute_value(10_000).unwrap();
    let snapshot = tier.session().profile().snapshot();
    let profile = &snapshot.functions[&Some(0)];
    assert_eq!(profile.interpreted_bytecodes, expected);
    assert_eq!(profile.native_entries, 0);
}

#[test]
fn shell_requests_promote_and_profile_a_real_function() {
    let source = "
        function step(a, b) { return a + b; }
        for (var i = 0; i < 5; i++) step(i, 1);
        optimizeNextInvocation(step);
        noOSRExitFuzzing(step);
        let acc = 0;
        for (var j = 5; j < 20; j++) acc = step(j, 1);
        print(acc);
    ";
    let out = run(&[
        "--baseline-jit",
        "--baseline-report",
        "--baseline-profile",
        "-e",
        source,
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "20\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("tier fn0 name=step status=baseline compiles=1"),
        "{stderr}"
    );
    let row = stderr
        .lines()
        .find(|line| line.starts_with("tier-profile fn0 "))
        .unwrap();
    let count = row
        .split_once("interpreted=")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    // Five cold invocations, each executing multiple bytecodes.
    assert!(count > 5, "{row}");
    assert!(
        row.contains(" entries=15 returns=15 osr=0 budget_exits=0 exits=- compiles=1"),
        "{stderr}"
    );
    assert!(
        stderr.contains("tier-diagnostic noOSRExitFuzzing(0): no OSR exit fuzzing"),
        "{stderr}"
    );
}

#[test]
fn shell_requests_keep_budget_exhaustion_in_step_with_the_interpreter() {
    let source = "
        function work(n) {
            let s = 0;
            let i = 0;
            while (i < n) { s = s + i; i = i + 1; }
            return s;
        }
        optimizeNextInvocation(work);
        let total = 0;
        for (var k = 0; k < 20; k++) total = total + work(40);
        print(total);
    ";
    for budget in ["100", "1500", "4000", "15000"] {
        let interpreted = run(&["--max-instructions", budget, "-e", source]);
        let baseline = run(&[
            "--baseline-jit",
            "--baseline-request=fn0",
            "--max-instructions",
            budget,
            "-e",
            source,
        ]);
        assert_eq!(
            interpreted.status.success(),
            baseline.status.success(),
            "budget {budget}"
        );
        assert_eq!(interpreted.stdout, baseline.stdout, "budget {budget}");
    }
}

#[test]
fn shell_requests_report_unsupported_wrapper_control() {
    let source = "
        function step(a, b) { return a + b; }
        let bound = step.bind(null, 1);
        optimizeNextInvocation(bound);
        print(step(1, 2));
    ";
    let out = run(&[
        "--baseline-jit",
        "--baseline-report",
        "--baseline-profile",
        "-e",
        source,
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("does not unwrap bound functions"),
        "{stderr}"
    );
}

#[test]
fn shell_requests_profile_exit_sites() {
    let source = "
        function mix(a, b) { return a + b; }
        optimizeNextInvocation(mix);
        for (var i = 0; i < 10; i++) mix(i, 1);
        mix('a', 'b'); // Guarded string materialization resumes natively.
        mix(false, 1); // Force the numeric guard exit used by the report.
    ";
    let out = run(&[
        "--baseline-jit",
        "--baseline-report",
        "--baseline-profile",
        "-e",
        source,
    ]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("exits=lhs-not-int32@"), "{stderr}");
}

#[test]
fn unsupported_tiers_are_named() {
    assert!(JitTier::Baseline.available());
    for tier in [JitTier::Dfg, JitTier::Ftl, JitTier::Bbq, JitTier::Omg] {
        assert!(!tier.available());
        assert!(tier.unsupported_reason().is_some());
    }
}
