// SPDX-License-Identifier: BSD-3-Clause
//! Focused automatic Baseline/FTL selection tests.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::{AutoPolicy, AutoStats, AutoTier};
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
use std::process::Command;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).unwrap()
}

fn run_auto(
    script: &Script,
    policy: AutoPolicy,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String, AutoStats) {
    let mut tier = AutoTier::with_policy(script, policy);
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
    let stats = tier.stats().clone();
    (result, output, stats)
}

fn run_interpreter(
    script: &Script,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String) {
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

const MIXED: &str = r#"
    function text() { return "x"; }
    function numeric(n) {
        let s = 0;
        let i = 0;
        while (i < n) { s = s + i; i = i + 1; }
        return s;
    }
    let a = 0;
    let b = 0;
    for (let k = 0; k < 60; k = k + 1) { a = a + text().length; }
    for (let k = 0; k < 45; k = k + 1) { b = b + numeric(3); }
    print(a + b);
"#;

#[test]
fn mixed_script_uses_baseline_and_ftl() {
    let script = compile(MIXED);
    let (expected, expected_out) = run_interpreter(&script, 1_000_000);
    let script = compile(MIXED);
    let (actual, output, stats) = run_auto(&script, AutoPolicy::default(), 1_000_000);
    assert!(same_completion(&expected, &actual), "{actual:?}");
    assert_eq!(expected_out, output);
    assert_eq!(output, "195");
    assert!(stats.baseline_entries > 0, "{stats:?}");
    assert!(stats.baseline_compiled > 0, "{stats:?}");
    assert!(stats.ftl_entries > 0, "{stats:?}");
    assert!(stats.ftl_compiled > 0, "{stats:?}");
    assert_eq!(stats.promotions, 1, "{stats:?}");
    assert!(stats.rejected_cold > 0, "{stats:?}");
    assert!(stats.rejected_unsupported > 0, "{stats:?}");
    assert!(stats.promotion_failures > 0, "{stats:?}");
    println!("auto-mixed {stats:?}");
}

const STRINGS: &str = r#"
    function text() { return "x"; }
    let n = 0;
    for (let k = 0; k < 60; k = k + 1) { n = n + text().length; }
    print(n);
"#;

#[test]
fn failed_ftl_promotion_backs_off_on_baseline() {
    let script = compile(STRINGS);
    let (expected, expected_out) = run_interpreter(&script, 1_000_000);
    let script = compile(STRINGS);
    let policy = AutoPolicy {
        min_entries: 1,
        min_returns: 1,
        stable_entries: 0,
        backoff_entries: 4,
        ..AutoPolicy::default()
    };
    let (actual, output, stats) = run_auto(&script, policy, 1_000_000);
    assert!(same_completion(&expected, &actual), "{actual:?}");
    assert_eq!(expected_out, output);
    assert_eq!(output, "60");
    assert!(stats.baseline_entries > 0, "{stats:?}");
    assert!(stats.promotion_attempts > 0, "{stats:?}");
    assert!(stats.promotion_failures > 0, "{stats:?}");
    assert!(stats.rejected_unsupported > 0, "{stats:?}");
    assert!(stats.rejected_backoff > 0, "{stats:?}");
    assert!(stats.ftl_slow_exits == 0, "{stats:?}");
    println!("auto-backoff {stats:?}");
}

const DEOPT: &str = r#"
    function sum(n, step) {
        let i = 0;
        let s = 0;
        while (i < n) { s = s + step; i = i + 1; }
        return s;
    }
    let r = 0;
    for (let k = 0; k < 45; k = k + 1) { r = sum(2, 2); }
    r = sum(3, 2147483647);
    print(r);
"#;

#[test]
fn deopt_fallback_matches_interpreter() {
    let script = compile(DEOPT);
    let (expected, expected_out) = run_interpreter(&script, 1_000_000);
    let script = compile(DEOPT);
    let policy = AutoPolicy {
        min_entries: 1,
        min_returns: 1,
        stable_entries: 0,
        ..AutoPolicy::default()
    };
    let (actual, output, stats) = run_auto(&script, policy, 1_000_000);
    assert!(same_completion(&expected, &actual), "{actual:?}");
    assert_eq!(expected_out, output);
    assert_eq!(output, "6442450941");
    assert!(stats.ftl_entries > 0, "{stats:?}");
    assert!(stats.ftl_osr_entries > 0, "{stats:?}");
    assert!(stats.ftl_slow_exits > 0, "{stats:?}");
    assert_eq!(stats.ftl_guards, 0, "{stats:?}");
    println!("auto-deopt {stats:?}");
}

const DEOPT_VALUE: &str = r#"
    function sum(n, step) {
        let i = 0;
        let s = 0;
        while (i < n) { s = s + step; i = i + 1; }
        return s;
    }
    let r = 0;
    for (let k = 0; k < 45; k = k + 1) { r = sum(2, 2); }
    r = sum(3, 2147483647);
    r;
"#;

#[test]
fn exact_fuel_matches_interpreter_across_deopt() {
    let script = compile(DEOPT_VALUE);
    let policy = AutoPolicy {
        min_entries: 1,
        min_returns: 1,
        stable_entries: 0,
        backoff_entries: 2,
        ..AutoPolicy::default()
    };
    let mut tier = AutoTier::with_policy(&script, policy);
    let warm = tier.execute_value(1_000_000).unwrap();
    assert_eq!(warm.to_number(), 6442450941.0);
    let reference = compile(DEOPT_VALUE);
    for fuel in [1, 5, 9, 12, 15, 21, 27, 30, 34, 41, 47, 52, 65, 80, 96, 150] {
        let actual = tier.execute_value(fuel);
        let expected = reference.execute_interpreted_value(fuel);
        assert!(
            same_completion(&actual, &expected),
            "fuel {fuel}: actual={actual:?} expected={expected:?}"
        );
    }
    assert!(tier.stats().ftl_entries > 0, "{:?}", tier.stats());
    println!("auto-fuel {:?}", tier.stats());
}

fn jsc(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(args)
        .output()
        .expect("jsc runs")
}

#[test]
fn manual_tier_flags_conflict_with_auto() {
    for conflicting in [
        ["--no-jit", "--baseline-jit", "-e", "0"],
        ["--no-jit", "--ftl-jit", "-e", "0"],
        ["--no-jit", "--dfg-tier", "-e", "0"],
        ["--no-jit", "--auto-jit", "-e", "0"],
        ["--no-jit", "--auto-jit-stats", "-e", "0"],
        ["--auto-jit", "--baseline-jit", "-e", "0"],
        ["--auto-jit", "--ftl-jit", "-e", "0"],
        ["--auto-jit", "--dfg-tier", "-e", "0"],
    ] {
        let output = jsc(&conflicting);
        assert!(!output.status.success(), "{conflicting:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("cannot be combined"),
            "{conflicting:?}: {stderr}"
        );
    }
    let ok = jsc(&["--auto-jit", "-e", "print(7)"]);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(String::from_utf8(ok.stdout).unwrap(), "7\n");
}

const THROWING: &str = r#"
    function f(n) {
        if (n < 0) throw "neg";
        return n + 1;
    }
    let hits = 0;
    for (let k = 0; k < 60; k = k + 1) { hits = hits + f(k); }
    try { f(-1); } catch (e) { hits = hits + 100; }
    print(hits);
"#;

const RECURSIVE: &str = r#"
    function descend(n) {
        if (n <= 0) return 0;
        return 1 + descend(n - 1);
    }
    let r = 0;
    for (let k = 0; k < 50; k = k + 1) { r = r + descend(4); }
    print(r);
"#;

#[test]
fn recursive_call_resume_matches_interpreter() {
    let script = compile(RECURSIVE);
    let (expected, expected_out) = run_interpreter(&script, 1_000_000);
    let script = compile(RECURSIVE);
    let (actual, output, stats) = run_auto(&script, AutoPolicy::default(), 1_000_000);
    assert!(same_completion(&expected, &actual), "{actual:?}");
    assert_eq!(expected_out, output);
    assert_eq!(output, "200");
    assert!(stats.baseline_entries > 0, "{stats:?}");
    println!("auto-recursive {stats:?}");
}

#[test]
fn exception_path_matches_interpreter() {
    let script = compile(THROWING);
    let (expected, expected_out) = run_interpreter(&script, 1_000_000);
    let script = compile(THROWING);
    let (actual, output, stats) = run_auto(
        &script,
        AutoPolicy {
            min_entries: 1,
            min_returns: 1,
            stable_entries: 0,
            ..AutoPolicy::default()
        },
        1_000_000,
    );
    assert!(same_completion(&expected, &actual), "{actual:?}");
    assert_eq!(expected_out, output);
    assert_eq!(output, "1930");
    assert!(stats.baseline_entries > 0, "{stats:?}");
    println!("auto-throw {stats:?}");
}

#[test]
fn default_cli_promotes_to_ftl_and_allows_interpreter_control() {
    let source = "function f(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}let r=0;for(var k=0;k<45;k=k+1){r=r+f(3)}print(r)";
    for mode in [&[][..], &["-m"][..]] {
        let run = |flags: &[&str]| jsc(&[mode, flags, &["-e", source]].concat());
        let output = run(&["--auto-jit-stats"]);
        assert_eq!(output, run(&["--auto-jit", "--auto-jit-stats"]));
        let default = run(&[]);
        assert_eq!(default, run(&["--no-jit"]));
        assert!(default.status.success());
        assert!(default.stderr.is_empty());
        assert_eq!(default.stdout, output.stdout);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stderr}");
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "135\n");
        assert!(stderr.contains("auto-jit:"), "{stderr}");
        #[cfg(feature = "dfg-tier")]
        assert!(stderr.contains("dfg-tier:"), "{stderr}");
        assert!(!stderr.contains("baseline_entries=0 "), "{stderr}");
        assert!(stderr.contains("promotions=1"), "{stderr}");
        assert!(!stderr.contains("ftl_entries=0 "), "{stderr}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn bounded_pinned_comparison() {
    let bounded = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    let source = "function f(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}let r=0;for(var k=0;k<45;k=k+1){r=r+f(3)}print(r)";
    let native = Command::new("timeout")
        .arg("15s")
        .arg(bounded)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(native.status.success(), "{:?}", native.status);
    let native = String::from_utf8(native.stdout).unwrap();
    let script = compile(source);
    let (actual, output, stats) = run_auto(
        &script,
        AutoPolicy {
            min_entries: 1,
            min_returns: 1,
            stable_entries: 0,
            ..AutoPolicy::default()
        },
        1_000_000,
    );
    assert!(actual.is_ok(), "{actual:?}");
    assert_eq!(normalize(&output), normalize(&native));
    assert!(stats.ftl_entries > 0, "{stats:?}");
}

fn normalize(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn reusing_the_tier_discards_the_previous_realms_guards() {
    let script = compile(
        "
        function read(o) { return o.x; }
        let obj = { x: 7 };
        let total = 0;
        for (let k = 0; k < 96; ++k) total += read(obj);
        total;
    ",
    );
    let mut tier = AutoTier::new(&script);
    let first = tier.execute_value(100_000).unwrap();
    let before = tier
        .baseline_block_stats(Some(0))
        .unwrap()
        .property_cache_invalidations;
    let second = tier.execute_value(100_000).unwrap();
    assert_eq!(first, second);
    assert_eq!(second.to_string(), "672");
    assert!(
        tier.baseline_block_stats(Some(0))
            .unwrap()
            .property_cache_invalidations
            > before
    );
}
