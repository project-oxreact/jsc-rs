// SPDX-License-Identifier: BSD-3-Clause
//! Regression tests for Agent 10 JIT policy fallback safety:
//! - VmHelper handoff-thrash jettison & retirement with in-flight mutations,
//!   exceptions, and exact instruction budget cuts.
//! - AutoTier FTL-decline fast return to Baseline with zero repeated side
//!   effects, exact exception propagation, exact budget accounting, and
//!   bounded tier builds (permanent backoff only for immutable FTL refusals).

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::{AutoPolicy, AutoStats, AutoTier};
use jsc_rs::baseline::{BaselineStats, BaselineTier};
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
use std::process::Command;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).expect("compile script")
}

fn append_print(out: &mut String, args: &[RuntimeValue]) {
    for (index, value) in args.iter().enumerate() {
        if index != 0 {
            out.push(' ');
        }
        out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
    }
    out.push('\n');
}

fn run_interpreter(
    source: &str,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String) {
    let script = compile(source);
    let mut out = String::new();
    let res = script.execute_interpreted_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out)
}

fn run_baseline(
    source: &str,
    budget: usize,
) -> (
    Result<RuntimeValue, interpreter::Error>,
    String,
    BaselineStats,
) {
    let script = compile(source);
    let mut tier = BaselineTier::new(&script);
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out, tier.stats().clone())
}

fn run_auto(
    source: &str,
    policy: AutoPolicy,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String, AutoStats) {
    let script = compile(source);
    let mut tier = AutoTier::with_policy(&script, policy);
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out, tier.stats().clone())
}

fn same_completion(
    left: &Result<RuntimeValue, interpreter::Error>,
    right: &Result<RuntimeValue, interpreter::Error>,
) -> bool {
    match (left, right) {
        (Ok(a), Ok(b)) => a == b,
        (Err(a), Err(b)) => format!("{a:?}") == format!("{b:?}"),
        _ => false,
    }
}

#[test]
fn ftl_decline_fast_return_to_baseline_never_repeats_side_effects_or_loses_exceptions() {
    // 1. Hot numeric function promotes to FTL, then receives:
    //    - an object with side-effecting `valueOf()` (FTL argument guard declines ->
    //      immediate Baseline fallback -> slow exit to interpreter -> `valueOf()` runs ONCE),
    //    - a throwing `valueOf()` (exception unwinds cleanly to catch/finally with exact effects),
    //    - scalar inputs again (still matches interpreter).
    let source = r#"
        let log = [];
        let sideEffects = 0;
        function compute(a, b) {
            sideEffects += 1;
            return a + b;
        }
        let acc = 0;
        for (let i = 0; i < 60; i++) {
            acc += compute(i, 1);
        }
        let coercer = {
            valueOf() {
                log.push("coercer");
                sideEffects += 10;
                return 7;
            }
        };
        let throwing = {
            valueOf() {
                log.push("throw");
                sideEffects += 100;
                throw new RangeError("guard-decline-boom");
            }
        };
        let r1 = compute(5, coercer);
        let caught = "none";
        try {
            compute(5, throwing);
        } catch (e) {
            caught = e.name + ":" + e.message;
        } finally {
            log.push("finally");
        }
        let r2 = compute(10, 20);
        print(acc, sideEffects, r1, r2, caught, log.join(","));
    "#;
    let (ir, io) = run_interpreter(source, 2_000_000);
    let (br, bo, _) = run_baseline(source, 2_000_000);
    let policy = AutoPolicy {
        min_entries: 2,
        min_returns: 2,
        stable_entries: 1,
        ..AutoPolicy::default()
    };
    let (ar, ao, astats) = run_auto(source, policy, 2_000_000);
    assert!(same_completion(&ir, &br), "{br:?} vs {ir:?}");
    assert!(same_completion(&ir, &ar), "{ar:?} vs {ir:?}");
    assert_eq!(bo, io);
    assert_eq!(ao, io);
    assert_eq!(
        io,
        "1830 173 12 30 RangeError:guard-decline-boom coercer,throw,finally\n"
    );
    // `compute` mutates a captured lexical `sideEffects`, so FTL refuses it and
    // AutoTier immediately falls back to Baseline without repeating effects.
    assert!(astats.baseline_entries > 0, "{astats:?}");

    // 2. Pure scalar FTL function that actually promotes to FTL, then declines
    //    on an object with side-effecting `valueOf()` and a throwing `valueOf()`.
    let pure_source = r#"
        let log = [];
        function add(a, b) {
            return a + b;
        }
        let sum = 0;
        for (let i = 0; i < 60; i++) {
            sum += add(i, 2);
        }
        let coercer = {
            valueOf() {
                log.push("v");
                return 9;
            }
        };
        let boom = {
            valueOf() {
                log.push("e");
                throw new TypeError("ftl-decline-throw");
            }
        };
        let r1 = add(3, coercer);
        let caught = "none";
        try {
            add(3, boom);
        } catch (e) {
            caught = e.name + ":" + e.message;
        } finally {
            log.push("f");
        }
        let r2 = add(4, 5);
        print(sum, r1, r2, caught, log.join(","));
    "#;
    let (pir, pio) = run_interpreter(pure_source, 2_000_000);
    let (pbr, pbo, _) = run_baseline(pure_source, 2_000_000);
    let (par, pao, pastats) = run_auto(pure_source, policy, 2_000_000);
    assert!(same_completion(&pir, &pbr), "{pbr:?} vs {pir:?}");
    assert!(same_completion(&pir, &par), "{par:?} vs {pir:?}");
    assert_eq!(pbo, pio);
    assert_eq!(pao, pio);
    assert_eq!(pio, "1890 12 9 TypeError:ftl-decline-throw v,e,f\n");
    assert!(
        pastats.promotions >= 1
            && pastats.ftl_entries > 0
            && pastats.ftl_guards >= 1
            && pastats.demotions >= 1
            && pastats.baseline_entries > 0,
        "expected FTL promotion, guard decline, immediate Baseline fallback: {pastats:?}"
    );
}

#[test]
fn permanent_ftl_refusal_stops_futile_rebuilds_while_transient_refusal_recovers() {
    // 1. Immutable FTL bytecode refusal (`op_new_object` / string literal):
    //    FTL marks the function permanently blocked after 1 attempt, so AutoTier
    //    must never waste repeated promotion trials on it.
    let perm_source = r#"
        function text() { return "ok"; }
        let n = 0;
        for (let i = 0; i < 400; i++) {
            n += text().length;
        }
        print(n);
    "#;
    let (ir, io) = run_interpreter(perm_source, 2_000_000);
    let policy = AutoPolicy {
        min_entries: 2,
        min_returns: 2,
        stable_entries: 1,
        backoff_entries: 4,
        max_backoff_entries: 16,
        max_deopts: 2,
    };
    let (ar, ao, astats) = run_auto(perm_source, policy, 2_000_000);
    assert!(same_completion(&ir, &ar), "{ar:?} vs {ir:?}");
    assert_eq!(ao, io);
    assert_eq!(io, "800\n");
    assert_eq!(
        astats.promotion_attempts, 1,
        "permanently blocked function must not trigger repeated FTL builds: {astats:?}"
    );
    assert_eq!(astats.ftl_refused, 1, "{astats:?}");
    assert!(
        astats.rejected_unsupported == 1 && astats.rejected_backoff > 100,
        "{astats:?}"
    );

    // 2. Transient refusal (non-scalar argument first, then scalar arguments):
    //    Must NOT be permanently blocked — after backoff expires, scalar inputs promote to FTL.
    let trans_source = r#"
        function bump(x) { return x + 1; }
        let out = 0;
        let obj = { valueOf() { return 1; } };
        for (let i = 0; i < 40; i++) {
            out += bump(i < 35 ? 1 : obj);
        }
        for (let i = 0; i < 40; i++) {
            out += bump(2);
        }
        print(out);
    "#;
    let (tir, tio) = run_interpreter(trans_source, 2_000_000);
    let (tar, tao, tastats) = run_auto(trans_source, policy, 2_000_000);
    assert!(same_completion(&tir, &tar), "{tar:?} vs {tir:?}");
    assert_eq!(tao, tio);
    assert_eq!(tio, "200\n");
    assert!(
        tastats.promotions >= 1 && tastats.ftl_entries > 0,
        "transient non-scalar decline must still allow FTL promotion on scalar calls: {tastats:?}"
    );
}

#[test]
fn vm_helper_thrash_jettison_preserves_mutations_exceptions_and_exact_budget() {
    // Thrashing outer loop mutates a shared counter + object field on every iteration,
    // throws on the final iteration, and runs across a tight budget cut sweep.
    let source = r#"
        let state = { count: 0, sum: 0 };
        function readArr(a) {
            return a[0] + a[1] + a[2];
        }
        let caught = "none";
        try {
            for (let i = 0; i < 650; i++) {
                let a = [1, 2, 3];
                if (i & 1) a.tag = 9;
                state.count += 1;
                state.sum += readArr(a);
                if (i === 649) {
                    throw new Error("end-of-thrash:" + state.count);
                }
            }
        } catch (e) {
            caught = e.name + ":" + e.message;
        } finally {
            state.count += 1000;
        }
        print(state.count, state.sum, caught);
    "#;
    let (ir, io) = run_interpreter(source, 5_000_000);
    let (br, bo, bstats) = run_baseline(source, 5_000_000);
    let (ar, ao, _) = run_auto(source, AutoPolicy::default(), 5_000_000);
    assert!(same_completion(&ir, &br), "{br:?} vs {ir:?}");
    assert!(same_completion(&ir, &ar), "{ar:?} vs {ir:?}");
    assert_eq!(bo, io);
    assert_eq!(ao, io);
    assert_eq!(io, "1650 3900 Error:end-of-thrash:650\n");
    assert!(bstats.array_native.gets >= 100, "{bstats:?}");

    // Exact instruction budget sweep spanning OSR entry, VmHelper thrash jettison,
    // and FTL-decline fast return to Baseline.
    let budget_source = r#"
        function add(a, b) { return a + b; }
        function readArr(a) { return a[0] + a[1] + a[2]; }
        function thrashLoop(n) {
            let total = 0;
            for (let i = 0; i < n; i++) {
                let a = [1, 2, 3];
                if (i & 1) a.f = 4;
                total = total + readArr(a);
            }
            return total;
        }
        let total = thrashLoop(650);
        for (let k = 0; k < 40; k++) total = add(total, 1);
        let coercer = { valueOf() { return 5; } };
        add(total, coercer);
    "#;
    let script = compile(budget_source);
    let mut lo = 0usize;
    let mut hi = 400_000usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if script.execute_value(mid).is_ok() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let min_budget = lo;
    assert!(min_budget > 1_000 && min_budget < 400_000);

    let policy = AutoPolicy {
        min_entries: 2,
        min_returns: 2,
        stable_entries: 1,
        ..AutoPolicy::default()
    };
    let mut baseline = BaselineTier::new(&script);
    let mut auto = AutoTier::with_policy(&script, policy);
    let expected_ok = script.execute_value(min_budget).unwrap();
    assert_eq!(baseline.execute_value(min_budget).unwrap(), expected_ok);
    assert_eq!(auto.execute_value(min_budget).unwrap(), expected_ok);
    assert!(baseline.stats().jettisons >= 1, "{:?}", baseline.stats());
    assert!(auto.stats().promotions >= 1, "{:?}", auto.stats());

    // Sweep right around the exact completion boundary and mid-run jettison/deopt points.
    let mut budgets: Vec<usize> = (min_budget.saturating_sub(25)..=min_budget + 2).collect();
    budgets.extend([
        min_budget / 4,
        min_budget / 2,
        (min_budget * 3) / 4,
        min_budget.saturating_sub(120),
    ]);
    for budget in budgets {
        let interp = script.execute_interpreted_value(budget);
        let b = baseline.execute_value(budget);
        let a = auto.execute_value(budget);
        assert!(
            same_completion(&interp, &b),
            "baseline budget mismatch at {budget} (min={min_budget}): {b:?} vs {interp:?}"
        );
        assert!(
            same_completion(&interp, &a),
            "auto budget mismatch at {budget} (min={min_budget}): {a:?} vs {interp:?}"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn paired_native_jsc_policy_fallback_matrix() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    let cases = [
        r#"
            let log = [];
            function add(a, b) { return a + b; }
            let sum = 0;
            for (let i = 0; i < 60; i++) sum += add(i, 2);
            let coercer = { valueOf() { log.push("v"); return 9; } };
            let boom = { valueOf() { log.push("e"); throw new TypeError("ftl-decline-throw"); } };
            let r1 = add(3, coercer);
            let caught = "none";
            try { add(3, boom); } catch (e) { caught = e.name + ":" + e.message; } finally { log.push("f"); }
            print(sum, r1, add(4, 5), caught, log.join(","));
        "#,
        r#"
            let state = { count: 0, sum: 0 };
            function readArr(a) { return a[0] + a[1] + a[2]; }
            let caught = "none";
            try {
                for (let i = 0; i < 650; i++) {
                    let a = [1, 2, 3];
                    if (i & 1) a.tag = 9;
                    state.count += 1;
                    state.sum += readArr(a);
                    if (i === 649) throw new Error("end-of-thrash:" + state.count);
                }
            } catch (e) { caught = e.name + ":" + e.message; } finally { state.count += 1000; }
            print(state.count, state.sum, caught);
        "#,
    ];
    for source in cases {
        let native = Command::new(&native_jsc)
            .args(["-e", source])
            .output()
            .expect("run NATIVE_JSC");
        assert!(native.status.success(), "{native:?}");
        let native_out = String::from_utf8(native.stdout).unwrap();
        let (_, auto_out, _) = run_auto(source, AutoPolicy::default(), 5_000_000);
        let (_, base_out, _) = run_baseline(source, 5_000_000);
        assert_eq!(auto_out, native_out, "auto mismatch against NATIVE_JSC");
        assert_eq!(base_out, native_out, "baseline mismatch against NATIVE_JSC");
    }
}
