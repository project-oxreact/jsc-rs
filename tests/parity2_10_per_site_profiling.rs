// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-1 tests: untimed per-site samples on slow programs,
//! separation of OSR entry from compiled execution and helper transitions,
//! per-site guard misses/exits/fallbacks, positive numeric controls, and
//! negative fallback/refusal controls.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::{AutoPolicy, AutoTier};
use jsc_rs::baseline::{BaselineTier, PropertySiteState};
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::tier_profile::{GuardMissKind, HandoffKind};
use jsc_rs::tier_report::{TierReport, TierStatus};
use std::process::Command;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).expect("compile script")
}

fn append_print(out: &mut String, args: &[RuntimeValue]) {
    for (i, value) in args.iter().enumerate() {
        if i != 0 {
            out.push(' ');
        }
        out.push_str(&value.try_display(interpreter::HOST_STRING_LIMIT).unwrap());
    }
    out.push('\n');
}

fn run_interp(source: &str, budget: usize) -> String {
    let script = compile(source);
    let mut out = String::new();
    script
        .execute_interpreted_with_output_result(budget, |args| {
            append_print(&mut out, args);
            Ok(())
        })
        .expect("interpreter execution");
    out
}

fn run_baseline_report(source: &str, budget: usize, profiled: bool) -> (String, TierReport) {
    let script = compile(source);
    let mut tier = BaselineTier::new(&script);
    if profiled {
        tier.enable_profiling();
    }
    let mut out = String::new();
    tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    })
    .expect("baseline execution");
    let report = TierReport::from_tier(&script, &tier);
    (out, report)
}

const POLY_STRUCT_AND_FIELD_UPDATE: &str = r#"
    function sumPair(o) {
        return o.a + o.b;
    }
    function bumpField(o, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            o.x = (o.x + 1) | 0;
            s = (s + o.x) | 0;
        }
        return s;
    }
    let shapes = [
        { a: 1, b: 2 },
        { b: 5, a: 3, c: 9 },
        { d: 0, a: 7, b: 11 },
        { e: 0, f: 0, b: 13, a: 17 }
    ];
    let pTotal = 0;
    for (let i = 0; i < 400; i++) {
        pTotal += sumPair(shapes[i & 3]);
    }
    let fieldObj = { x: 2 };
    let fTotal = bumpField(fieldObj, 1200);
    print(pTotal, fTotal, fieldObj.x);
"#;

const POLY_ARRAY_ALLOC_SLOW: &str = r#"
    function foo(a) {
        var result = a[0];
        if (result) result += a[1];
        if (result) result += a[2];
        if (result) result += a[3];
        if (result) result += a[4];
        return result;
    }
    var total = 0;
    for (var i = 0; i < 1200; ++i) {
        var array = [1, 2, 3, 4, 5];
        if (i & 1) array.f = 42;
        total += foo(array);
    }
    print(total);
"#;

const POSITIVE_NUMERIC_OSR_CONTROL: &str = r#"
    function sumLoop(n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            s = (s + i) | 0;
        }
        return s;
    }
    function scalarLeaf(a, b) {
        return ((a * 3) + b) | 0;
    }
    let a = sumLoop(2000);
    let b = 0;
    for (let k = 0; k < 200; k++) {
        b = (b + scalarLeaf(k, 7)) | 0;
    }
    print(a, b);
"#;

const NEGATIVE_FALLBACK_AND_REFUSAL_CONTROL: &str = r#"
    let log = "";
    function withEval(x) {
        eval("x");
        return x + 1;
    }
    function readProp(o) {
        return o.v;
    }
    let plain = { v: 10 };
    let sum = 0;
    for (let i = 0; i < 60; i++) {
        sum += readProp(plain);
    }
    let proxy = new Proxy({ v: 25 }, {
        get(t, k) {
            log += "pg,";
            return t[k];
        }
    });
    sum += readProp(proxy);
    let bad = {};
    Object.defineProperty(bad, "v", {
        get() {
            log += "throw,";
            throw new TypeError("neg-control-boom");
        }
    });
    let caught = "none";
    try {
        readProp(bad);
    } catch (e) {
        caught = e.name + ":" + e.message;
    }
    print(withEval(41), sum, caught, log);
"#;

#[test]
fn untimed_per_site_samples_and_profiled_phase_timings_cover_poly_struct_and_field_updates() {
    let expected = run_interp(POLY_STRUCT_AND_FIELD_UPDATE, 5_000_000);
    assert_eq!(expected, "5900 723000 1202\n");

    // 1. Untimed per-site samples (profiling disabled: zero timer overhead, structured site data).
    let (untimed_out, untimed) =
        run_baseline_report(POLY_STRUCT_AND_FIELD_UPDATE, 5_000_000, false);
    assert_eq!(untimed_out, expected);
    assert!(!untimed.profiling);
    let fn0_untimed = untimed
        .functions
        .iter()
        .find(|f| f.id.index() == Some(0))
        .expect("sumPair");
    assert!(fn0_untimed.profile.is_none());
    assert!(
        fn0_untimed
            .property_sites
            .iter()
            .filter(|s| s.feedback.state == PropertySiteState::Polymorphic)
            .count()
            >= 2,
        "expected untimed polymorphic per-site feedback for sumPair: {:?}",
        fn0_untimed.property_sites
    );
    let fn1_untimed = untimed
        .functions
        .iter()
        .find(|f| f.id.index() == Some(1))
        .expect("bumpField");
    assert_eq!(fn1_untimed.status, TierStatus::Baseline);
    assert!(
        untimed.stats.property_cell_gets >= 500
            && untimed.stats.property_cell_stores >= 500
            && untimed.stats.property_cell_write_backs >= 1,
        "expected coherent field-update cells: {:?}",
        untimed.stats
    );
    let untimed_rendered = untimed.render();
    assert!(
        untimed_rendered.contains("tier-site fn0 ") && !untimed_rendered.contains("tier-profile "),
        "untimed report should render per-site samples without timer lines:\n{untimed_rendered}"
    );

    // 2. Profiled run separates OSR entry from compiled code time and helper transitions.
    let (prof_out, prof) = run_baseline_report(POLY_STRUCT_AND_FIELD_UPDATE, 5_000_000, true);
    assert_eq!(prof_out, expected);
    assert!(prof.profiling);
    let fn1 = prof
        .functions
        .iter()
        .find(|f| f.id.index() == Some(1))
        .expect("bumpField profiled");
    let fn1_prof = fn1.profile.as_ref().expect("bumpField FunctionProfile");
    assert!(
        fn1_prof.native_osr_entries >= 1
            && fn1_prof.osr_entry_nanos > 0
            && fn1_prof.native_exec_nanos > 0,
        "expected separated OSR entry vs compiled code timings: {fn1_prof:?}"
    );

    let rendered = prof.render();
    assert!(
        rendered.contains("osr_entry_nanos=")
            && rendered.contains("native_exec_nanos=")
            && rendered.contains("helper_nanos=")
            && rendered.contains("guard_misses=")
            && rendered.contains("fallbacks=")
            && rendered.contains("tier-site fn0 "),
        "{rendered}"
    );
}

#[test]
fn slow_polymorphic_array_alloc_records_helper_transitions_guard_misses_exits_and_fallbacks() {
    let expected = run_interp(POLY_ARRAY_ALLOC_SLOW, 10_000_000);
    assert_eq!(expected, "18000\n");

    let (prof_out, prof) = run_baseline_report(POLY_ARRAY_ALLOC_SLOW, 10_000_000, true);
    assert_eq!(prof_out, expected);

    let entry = prof
        .functions
        .iter()
        .find(|f| f.id.index().is_none())
        .expect("entry");
    let entry_prof = entry.profile.as_ref().expect("entry profile");
    assert!(
        entry_prof.native_osr_entries >= 1 && entry_prof.osr_entry_nanos > 0,
        "expected OSR entry on outer allocation loop: {entry_prof:?}"
    );
    assert!(
        entry_prof
            .handoffs
            .iter()
            .any(|h| h.kind == HandoffKind::Property)
            && !entry_prof.exits.is_empty()
            && entry_prof
                .guard_misses
                .iter()
                .any(|m| m.kind == GuardMissKind::Property)
            && entry_prof.fallbacks > 0
            && entry_prof.helper_nanos > 0,
        "expected helper transitions, guard misses, exits, and fallbacks on outer loop: {entry_prof:?}"
    );

    let foo = prof
        .functions
        .iter()
        .find(|f| f.id.index() == Some(0))
        .expect("foo");
    let foo_prof = foo.profile.as_ref().expect("foo profile");
    assert_eq!(foo.status, TierStatus::Baseline);
    assert!(
        foo_prof.native_entries >= 1000
            && foo_prof.native_exec_nanos > 0
            && foo_prof.exits.is_empty()
            && foo_prof.fallbacks == 0,
        "expected polymorphic dense-array leaf foo() to stay native with zero fallbacks: {foo_prof:?}"
    );
}

#[test]
fn positive_numeric_control_keeps_osr_compiled_code_and_auto_ftl_promotion_clean() {
    let expected = run_interp(POSITIVE_NUMERIC_OSR_CONTROL, 5_000_000);
    assert_eq!(expected, "1999000 61100\n");

    let (prof_out, prof) = run_baseline_report(POSITIVE_NUMERIC_OSR_CONTROL, 5_000_000, true);
    assert_eq!(prof_out, expected);

    let sum_loop = prof
        .functions
        .iter()
        .find(|f| f.id.index() == Some(0))
        .expect("sumLoop");
    let loop_prof = sum_loop.profile.as_ref().expect("sumLoop profile");
    assert!(
        loop_prof.native_osr_entries >= 1
            && loop_prof.osr_entry_nanos > 0
            && loop_prof.native_exec_nanos > 0
            && loop_prof.helper_nanos == 0
            && loop_prof.handoffs.is_empty()
            && loop_prof.guard_misses.is_empty()
            && loop_prof.exits.is_empty()
            && loop_prof.fallbacks == 0,
        "positive numeric OSR control must stay 100% native with zero helpers/misses/fallbacks: {loop_prof:?}"
    );

    // Keep numeric FTL promotion success under AutoTier.
    let script = compile(POSITIVE_NUMERIC_OSR_CONTROL);
    let mut auto = AutoTier::with_policy(&script, AutoPolicy::default());
    let mut auto_out = String::new();
    auto.execute_value_with_output_result(5_000_000, |args| {
        append_print(&mut auto_out, args);
        Ok(())
    })
    .expect("auto execution");
    assert_eq!(auto_out, expected);
    assert!(
        auto.stats().promotions >= 1 && auto.stats().ftl_entries > 0,
        "expected numeric scalar leaf to promote to FTL: {:?}",
        auto.stats()
    );
}

#[test]
fn negative_control_records_refusal_proxy_and_throwing_getter_fallbacks_with_exact_effects() {
    let expected = run_interp(NEGATIVE_FALLBACK_AND_REFUSAL_CONTROL, 5_000_000);
    assert_eq!(expected, "42 625 TypeError:neg-control-boom pg,throw,\n");

    let (prof_out, prof) =
        run_baseline_report(NEGATIVE_FALLBACK_AND_REFUSAL_CONTROL, 5_000_000, true);
    assert_eq!(prof_out, expected);

    // Direct-eval function is never fabricated as native.
    let eval_fn = prof
        .functions
        .iter()
        .find(|f| f.id.index() == Some(0))
        .expect("withEval");
    assert_ne!(eval_fn.status, TierStatus::Baseline);
    if let Some(p) = &eval_fn.profile {
        assert_eq!(p.native_entries, 0);
        assert_eq!(p.native_exec_nanos, 0);
    }

    // readProp hits on plain object, then records guard misses and fallbacks on Proxy + throwing getter.
    let read_prop = prof
        .functions
        .iter()
        .find(|f| f.id.index() == Some(1))
        .expect("readProp");
    let rp = read_prop.profile.as_ref().expect("readProp profile");
    assert!(
        rp.native_entries > 0
            && rp
                .guard_misses
                .iter()
                .any(|m| m.kind == GuardMissKind::Property)
            && rp.fallbacks >= 2
            && prof.stats.abrupt_completions >= 1,
        "expected negative-control guard misses and fallbacks: {rp:?}, stats={:?}",
        prof.stats
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn paired_native_jsc_10_1_controls_and_slow_workloads() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    let cases = [
        ("poly_struct_and_field_update", POLY_STRUCT_AND_FIELD_UPDATE),
        ("poly_array_alloc_slow", POLY_ARRAY_ALLOC_SLOW),
        ("positive_numeric_osr_control", POSITIVE_NUMERIC_OSR_CONTROL),
        (
            "negative_fallback_and_refusal_control",
            NEGATIVE_FALLBACK_AND_REFUSAL_CONTROL,
        ),
    ];
    for (name, source) in cases {
        let native = Command::new(&native_jsc)
            .args(["-e", source])
            .output()
            .expect("run NATIVE_JSC");
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "native failed on {name}: {native:?}"
        );
        let expected = String::from_utf8(native.stdout).expect("utf-8");
        let (out, _) = run_baseline_report(source, 10_000_000, true);
        assert_eq!(out, expected, "baseline mismatch on {name}");
    }
}
