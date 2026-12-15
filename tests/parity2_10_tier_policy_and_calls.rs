// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-3 (Targets 1 & 2): Promotion policy via 04-3 `BlockLayout::tier_map`,
//! compilation-cost elimination of futile FTL retries, and call-tree / graph-window improvements.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::{AutoPolicy, AutoTier};
use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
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

fn run_auto(source: &str, budget: usize) -> (String, AutoTier<'static>) {
    let script = Box::leak(Box::new(compile(source)));
    let mut tier = AutoTier::with_policy(script, AutoPolicy::default());
    let mut out = String::new();
    tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    })
    .expect("auto execution");
    (out, tier)
}

const POLY_ARRAY_AND_NUMERIC: &str = r#"
    function readArray(a) {
        var result = a[0];
        if (result) result += a[1];
        if (result) result += a[2];
        if (result) result += a[3];
        if (result) result += a[4];
        return result;
    }
    function readObj(o) {
        return (o.a + o.b) | 0;
    }
    function scalarLeaf(n, step) {
        var s = 0;
        for (var j = 0; j < n; ++j) {
            s = (s + step) | 0;
        }
        return s;
    }
    var total = 0;
    for (var i = 0; i < 60; ++i) {
        var arr = [1, 2, 3, 4, 5];
        if (i & 1) arr.f = 42;
        total += readArray(arr);
    }
    var objs = [{ a: 1, b: 2 }, { b: 4, a: 3, c: 5 }];
    for (var i = 0; i < 60; ++i) {
        total += readObj(objs[i & 1]);
    }
    var num = 0;
    for (var i = 0; i < 60; ++i) {
        num = (num + scalarLeaf(3, 7)) | 0;
    }
    print(total, num);
"#;

const MIXED_ROOT_CALL_TREE: &str = r#"
    function leafA(x) {
        var s = x;
        for (var i = 0; i < 2; ++i) s = (s + 1) | 0;
        return s;
    }
    function leafB(x) {
        var s = x;
        for (var i = 0; i < 2; ++i) s = (s + 2) | 0;
        return s;
    }
    function mid(x) {
        var a = leafA(x);
        var b = leafB(x);
        return (a + b) | 0;
    }
    function driver(n) {
        var acc = 0;
        for (var i = 0; i < n; ++i) {
            acc = (acc + mid(i & 63)) | 0;
        }
        print(acc);
        return acc;
    }
    var r = 0;
    for (var k = 0; k < 50; ++k) {
        r = (r + driver(40)) | 0;
    }
    print(r);
"#;

const NEGATIVE_HANDLER_AND_THROW_CALL_TREE: &str = r#"
    var log = "";
    function withTry(x) {
        try {
            if (x === 50) throw new TypeError("cut");
            return (x + 1) | 0;
        } catch (e) {
            log += e.name + ":" + e.message + ",";
            return -1;
        }
    }
    function deepC(x) {
        if (x === 3) {
            log += "throw,";
            throw new RangeError("deep");
        }
        return (x + 10) | 0;
    }
    function deepB(x) { return (deepC(x) + 1) | 0; }
    function deepA(x) { return (deepB(x) + 1) | 0; }

    var sum = 0;
    for (var i = 0; i < 80; ++i) {
        sum += withTry(i);
    }
    for (var j = 0; j < 40; ++j) {
        sum += deepA(j & 1);
    }
    var caught = "none";
    try {
        deepA(3);
    } catch (e) {
        caught = e.name + ":" + e.message;
    }
    print(sum, caught, log);
"#;

#[test]
fn tier_map_prescreen_eliminates_futile_ftl_trials_while_preserving_numeric_promotion() {
    let expected = run_interp(POLY_ARRAY_AND_NUMERIC, 10_000_000);
    let (actual, tier) = run_auto(POLY_ARRAY_AND_NUMERIC, 10_000_000);
    assert_eq!(actual, expected);

    let stats = tier.stats();
    // Positive control: `scalarLeaf` still promotes cleanly to FTL.
    assert_eq!(stats.promotions, 1, "{stats:?}");
    assert_eq!(stats.promotion_attempts, 1, "{stats:?}");
    assert_eq!(stats.promotion_failures, 0, "{stats:?}");
    assert!(stats.ftl_entries > 0, "{stats:?}");

    // `readArray` and `readObj` are statically prescreened via 04-3 `BlockLayout::tier_map`
    // without wasting FTL promotion attempts or backoff cycles.
    assert!(
        tier.tier_map_prescreened() >= 2,
        "expected >=2 tier_map static skips, got {} ({stats:?})",
        tier.tier_map_prescreened()
    );
    assert!(stats.rejected_unsupported >= 2, "{stats:?}");
    assert_eq!(stats.backoffs, 0, "{stats:?}");
}

#[test]
fn mixed_root_call_tree_admits_graph_windows_with_cold_host_print_and_deep_frames() {
    let expected = run_interp(MIXED_ROOT_CALL_TREE, 10_000_000);
    let script = compile(MIXED_ROOT_CALL_TREE);
    let mut tier = BaselineTier::new(&script);
    let mut actual = String::new();
    tier.execute_value_with_output_result(10_000_000, |args| {
        append_print(&mut actual, args);
        Ok(())
    })
    .expect("baseline execution");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.graph_windows > 0 && stats.graph_returns > 0,
        "expected multi-site driver with post-loop print to enter graph_windows: {stats:?}"
    );
}

#[test]
fn negative_control_handler_and_throwing_call_tree_preserve_effects_and_zero_futile_trials() {
    let expected = run_interp(NEGATIVE_HANDLER_AND_THROW_CALL_TREE, 5_000_000);
    let (actual, tier) = run_auto(NEGATIVE_HANDLER_AND_THROW_CALL_TREE, 5_000_000);
    assert_eq!(actual, expected);
    assert!(actual.contains("RangeError:deep"), "{actual}");
    assert!(actual.contains("TypeError:cut,throw,"), "{actual}");

    let stats = tier.stats();
    assert!(
        tier.tier_map_prescreened() >= 1,
        "expected try/catch function to be prescreened by tier_map: {} ({stats:?})",
        tier.tier_map_prescreened()
    );
    assert!(
        stats.promotion_failures <= 1,
        "at most one FTL trial for wrapper deepA, zero retries for prescreened functions: {stats:?}"
    );

    // Exact budget boundary parity across throwing call tree.
    let ref_script = compile(NEGATIVE_HANDLER_AND_THROW_CALL_TREE);
    let auto_script = compile(NEGATIVE_HANDLER_AND_THROW_CALL_TREE);
    let mut auto = AutoTier::new(&auto_script);
    for fuel in [50, 500, 2_000, 10_000] {
        let mut r_out = String::new();
        let mut a_out = String::new();
        let r = ref_script.execute_interpreted_with_output_result(fuel, |args| {
            append_print(&mut r_out, args);
            Ok(())
        });
        let a = auto.execute_value_with_output_result(fuel, |args| {
            append_print(&mut a_out, args);
            Ok(())
        });
        assert_eq!(r.is_ok(), a.is_ok(), "fuel={fuel}");
        assert_eq!(r_out, a_out, "fuel={fuel}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn paired_native_jsc_tier_policy_and_call_trees() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for (name, source) in [
        ("poly_array_and_numeric", POLY_ARRAY_AND_NUMERIC),
        ("mixed_root_call_tree", MIXED_ROOT_CALL_TREE),
        (
            "negative_handler_and_throw",
            NEGATIVE_HANDLER_AND_THROW_CALL_TREE,
        ),
    ] {
        let out = Command::new(&native).args(["-e", source]).output().unwrap();
        assert!(out.status.success(), "{name}: {out:?}");
        let native_stdout = String::from_utf8_lossy(&out.stdout);
        let (auto_stdout, _) = run_auto(source, 10_000_000);
        assert_eq!(auto_stdout, native_stdout, "{name}");
    }
}
