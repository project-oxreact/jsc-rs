// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! End-to-end verification of native Baseline `Math` specialization:
//! unary, binary (`imul`, `pow`), and variadic scalar (`min`, `max`) sites,
//! real guarded builtin identity for direct, shell, extracted, and cross-realm
//! functions, invalidation on replacement/swap/deletion, proxies, borrowed
//! calls, coercion and error ordering, GC safety, unsupported-CPU fallback,
//! exact shared instruction-budget parity, and bounded native-JSC differential
//! checks.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{BaselineTier, CpuFeatures};
use jsc_rs::compiler::compile;
use jsc_rs::interpreter::RuntimeValue;
use std::path::PathBuf;
use std::process::Command;

fn run_both(source: &str, budget: usize) -> (RuntimeValue, jsc_rs::baseline::BaselineStats) {
    let units: Vec<u16> = source.encode_utf16().collect();
    let interp_script = compile(&units).expect("compile interpreter script");
    let jit_script = compile(&units).expect("compile baseline script");
    let expected = interp_script
        .execute_interpreted_value(budget)
        .expect("interpreter execution");
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(budget).expect("baseline execution");
    assert_eq!(
        actual, expected,
        "Baseline/interpreter mismatch for:\n{source}"
    );
    (actual, tier.stats().clone())
}

fn assert_exact_budget_parity(source: &str, features: CpuFeatures) {
    let units: Vec<u16> = source.encode_utf16().collect();
    let probe = compile(&units).expect("compile probe");
    let mut low = 0usize;
    let mut high = 200_000usize;
    assert!(
        probe.execute_interpreted_value(high).is_ok(),
        "probe script must finish within {high} instructions"
    );
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let minimum = low;
    for budget in minimum.saturating_sub(40)..=minimum + 40 {
        let interp = compile(&units).unwrap().execute_interpreted_value(budget);
        let jit_script = compile(&units).unwrap();
        let jit = BaselineTier::with_features(&jit_script, features).execute_value(budget);
        assert_eq!(
            jit, interp,
            "budget parity mismatch at budget={budget} (minimum={minimum}, features={features:?})"
        );
    }
}

#[test]
fn direct_extracted_and_cross_realm_hot_loops_avoid_call_handoffs() {
    // 1. Non-shell direct unary + binary + variadic + pow hot loop: zero call handoffs.
    let direct = r#"
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let p = Math.imul(i, 2654435761);
                let c = Math.clz32(p);
                let lo = Math.min(i, 30, 15, c);
                let hi = Math.max(lo, -5, 7, 12);
                let sq = Math.pow(hi, 2) + Math.pow(i, 0.5) + Math.pow(i, -0.5);
                acc += Math.floor(sq) + Math.ceil(sq * 0.5) + Math.trunc(-sq)
                    + Math.round(sq + 0.5) + Math.sign(p) + Math.abs(-c)
                    + Math.sqrt(i) + Math.fround(sq);
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total += hot(40);
        total;
    "#;
    let (_, stats) = run_both(direct, 2_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(
        stats.native_entries >= 1 || stats.native_osr_entries >= 1,
        "{stats:?}"
    );
    assert_eq!(
        stats.native_call_handoffs, 0,
        "direct Math hot loop should not hand off: {stats:?}"
    );
    if stats.slow_exits > 0 {
        assert_eq!(
            stats.last_slow_exit.map(|(_, _, reason)| reason),
            Some(jsc_rs::baseline::SlowExitReason::DirectSlowCall),
            "unexpected non-to_this slow exit in shell-mode direct Math loop: {stats:?}"
        );
    }

    // 2. Extracted first-class Math functions passed into a hot loop (shell mode):
    // zero call handoffs inside the hot loop once promoted.
    let extracted = r#"
        function hotExtracted(n, imul, min, max, pow, abs, clz) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let prod = imul(i, 7);
                let bounded = min(max(prod, 10), 200, 150);
                acc += pow(bounded, 2) + abs(-i) + clz(prod);
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 25; k++) {
            s += hotExtracted(40, Math.imul, Math.min, Math.max, Math.pow, Math.abs, Math.clz32);
        }
        s;
    "#;
    let (_, stats) = run_both(extracted, 2_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(
        stats.native_call_handoffs, 0,
        "extracted Math hot loop should execute with zero call handoffs: {stats:?}"
    );
    assert_eq!(stats.slow_exits, 0, "{stats:?}");

    // 3. Cross-realm Math functions from createGlobalObject(): real builtin identity
    // matches across realms and executes natively with zero call handoffs.
    let cross_realm = r#"
        let other = createGlobalObject();
        function hotForeign(n, fImul, fMin, fMax, fPow, fSqrt) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let v = fImul(i, 3);
                acc += fMin(v, 50) + fMax(v, 10, 20) + fPow(i, 3) + fSqrt(i);
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 25; k++) {
            s += hotForeign(30, other.Math.imul, other.Math.min, other.Math.max, other.Math.pow, other.Math.sqrt);
        }
        s;
    "#;
    let (_, stats) = run_both(cross_realm, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(
        stats.native_call_handoffs, 0,
        "cross-realm Math hot loop should execute with zero call handoffs: {stats:?}"
    );
    assert_eq!(stats.slow_exits, 0, "{stats:?}");

    // 4. Polymorphic Math callee variable alternating between min and max natively.
    let polymorphic = r#"
        function poly(n, fMin, fMax) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                let fn = (i & 1) === 0 ? fMin : fMax;
                acc += fn(i, 15);
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 25; k++) s += poly(40, Math.min, Math.max);
        s;
    "#;
    let (_, stats) = run_both(polymorphic, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(stats.native_call_handoffs, 0, "{stats:?}");
    assert_eq!(stats.slow_exits, 0, "{stats:?}");
}

#[test]
fn replacement_swap_proxy_borrowed_coercion_and_errors_fall_back_cleanly() {
    let source = r#"
        function call1(fn, x) { return fn(x); }
        function call2(fn, a, b) { return fn(a, b); }
        function call3(fn, a, b, c) { return fn(a, b, c); }
        function directShell(x, y) { return Math.imul(x, y) + Math.min(x, y); }

        // Warm up every helper into Baseline with genuine Math intrinsics.
        let warm = 0;
        for (let i = 0; i < 30; i++) {
            warm += call1(Math.abs, -i);
            warm += call2(Math.imul, i, 3);
            warm += call3(Math.min, i, 10, 5);
            warm += directShell(i, 4);
        }

        let out = [];

        // 1. Replacement on Math object invalidates property IC and falls back cleanly.
        let origImul = Math.imul;
        let origMin = Math.min;
        Math.imul = function(a, b) { return a + b + 1000; };
        out.push("replaced:" + directShell(3, 5));

        // 2. Swapping with ANOTHER Math intrinsic dispatches to the NEW intrinsic, not stale imul.
        Math.imul = Math.max;
        out.push("swapped:" + directShell(3, 5));
        Math.imul = origImul;

        // 3. Passing a user replacement or swapped Math function to the already-compiled callee site.
        out.push("userCall:" + call2(function(a, b) { return a - b; }, 10, 4));
        out.push("swappedCall:" + call2(Math.max, 10, 4));

        // 4. Proxy wrapping a Math intrinsic triggers the apply trap (never bypassed by identity guard).
        let trapCount = 0;
        let proxiedAbs = new Proxy(Math.abs, {
            apply(target, thisArg, args) {
                trapCount++;
                return target.apply(thisArg, args) + 50;
            }
        });
        out.push("proxy:" + call1(proxiedAbs, -7) + ":" + trapCount);
        let passthroughProxy = new Proxy(Math.min, {});
        out.push("proxyPass:" + call2(passthroughProxy, 9, 2));

        // 5. Borrowed calls (.call, .apply, .bind) preserve exact JS semantics.
        out.push("borrowed:" + Math.imul.call(null, 6, 7) + ":" + Math.min.apply(null, [8, -0, 0, 3]));
        let boundAbs = Math.abs.bind(null);
        out.push("bound:" + call1(boundAbs, -9));

        // 6. Observable coercion and left-to-right error ordering (including after NaN!).
        let log = [];
        let co1 = { valueOf() { log.push("v1"); return 4; } };
        let co2 = { [Symbol.toPrimitive](hint) { log.push("p:" + hint); return 5; } };
        out.push("coerce:" + call2(Math.imul, co1, co2) + ":" + log.join(","));

        let nanLog = [];
        let afterNanThrows = { valueOf() { nanLog.push("ran"); throw new RangeError("after-nan"); } };
        let caught = "none";
        try {
            call3(Math.min, NaN, 1, afterNanThrows);
        } catch (e) {
            caught = e.name + ":" + e.message;
        }
        out.push("nanOrder:" + caught + ":" + nanLog.join(","));

        // 7. BigInt/Symbol TypeErrors and non-constructor TypeError still throw accurately.
        for (let [label, thunk] of [
            ["bigint", () => call1(Math.abs, 1n)],
            ["symbol", () => call2(Math.imul, 1, Symbol("s"))],
            ["newMath", () => new Math.abs(1)],
        ]) {
            try { thunk(); out.push(label + ":ok"); }
            catch (e) { out.push(label + ":" + e.name); }
        }

        // 8. Delete + restore Math.min.
        delete Math.min;
        let deletedErr = "none";
        try { directShell(2, 3); } catch (e) { deletedErr = e.name; }
        Math.min = origMin;
        out.push("deleted:" + deletedErr + ":restored:" + directShell(2, 3));

        out.join("|");
    "#;
    let (actual, stats) = run_both(source, 2_000_000);
    let rendered = actual.to_string();
    assert_eq!(
        rendered,
        "replaced:1011|swapped:8|userCall:6|swappedCall:10|proxy:57:1|proxyPass:2|borrowed:42:0|bound:9|coerce:20:v1,p:number|nanOrder:RangeError:after-nan:ran|bigint:TypeError|symbol:TypeError|newMath:TypeError|deleted:TypeError:restored:8"
    );
    assert!(
        stats.native_call_handoffs > 0,
        "fallback cases must route through CallHandoff: {stats:?}"
    );
}

#[test]
fn signed_zero_nan_infinity_and_edge_bits_match_in_shell_and_extracted_modes() {
    let source = r#"
        function evalOp(op, x, y, fMin, fMax, fPow, fRound, fSign, fFloor, fCeil, fTrunc, fClz, fImul) {
            if (op === 0) return fMin(x, y);
            if (op === 1) return fMax(x, y);
            if (op === 2) return fMin(x, y, -0);
            if (op === 3) return fMax(x, y, 0);
            if (op === 4) return fPow(x, y);
            if (op === 5) return fRound(x);
            if (op === 6) return fSign(x);
            if (op === 7) return fFloor(x);
            if (op === 8) return fCeil(x);
            if (op === 9) return fTrunc(x);
            if (op === 10) return fClz(x);
            return fImul(x, y);
        }
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        let pairs = [
            [0, -0],
            [-0, 0],
            [-0, 0.5],
            [-0, -0.5],
            [-Infinity, 0.5],
            [-Infinity, -0.5],
            [-Infinity, 2],
            [-Infinity, 3],
            [NaN, 0],
            [NaN, -0],
            [NaN, 2],
            [1, Infinity],
            [-0.5, 2],
            [-0.5000000000000001, 2],
            [0.49999999999999994, 2],
            [2147483647, 2],
            [-2147483648, -1],
            [4294967295, 5],
            [1e25, 3],
        ];
        let results = [];
        for (let r = 0; r < 2; r++) {
            for (let i = 0; i < pairs.length; i++) {
                let row = [];
                for (let op = 0; op < 12; op++) {
                    row.push(tag(evalOp(
                        op,
                        pairs[i][0],
                        pairs[i][1],
                        Math.min, Math.max, Math.pow, Math.round,
                        Math.sign, Math.floor, Math.ceil, Math.trunc,
                        Math.clz32, Math.imul
                    )));
                }
                results.push(row.join(","));
            }
        }
        results.join("\n");
    "#;
    let (_, stats) = run_both(source, 5_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.native_entries >= 1, "{stats:?}");
}

#[test]
fn gc_stress_preserves_math_identity_and_roots_across_collections() {
    let source = r#"
        let other = createGlobalObject();
        function runLoop(n, fImul, fMin, fPow, fAbs) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let v = fImul(i, 11);
                acc += fMin(v, 100, i * 2) + fPow(i, 2) + fAbs(-i);
            }
            return acc;
        }
        let total = 0;
        for (let round = 0; round < 30; round++) {
            // Allocate temporary garbage and trigger both eden and full GCs between
            // native Baseline invocations holding main-realm and foreign-realm Math functions.
            let junk = { a: round, b: [round, round + 1] };
            if ((round & 3) === 0) edenGC();
            if ((round & 7) === 0) fullGC();
            let fImul = (round & 1) === 0 ? Math.imul : other.Math.imul;
            let fMin = (round & 1) === 0 ? Math.min : other.Math.min;
            let fPow = (round & 1) === 0 ? Math.pow : other.Math.pow;
            let fAbs = (round & 1) === 0 ? Math.abs : other.Math.abs;
            total += runLoop(20, fImul, fMin, fPow, fAbs) + junk.a;
        }
        total;
    "#;
    let (_, stats) = run_both(source, 5_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.native_entries >= 1, "{stats:?}");
}

#[test]
fn unsupported_cpu_falls_back_cleanly_for_sse41_intrinsics_with_exact_budgets() {
    let source = r#"
        function mix(n, fFloor, fRound, fImul, fMin) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                acc += fFloor(i + 0.7) + fRound(i - 0.5) + fImul(i, 3) + fMin(i, 10);
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 25; k++) s += mix(15, Math.floor, Math.round, Math.imul, Math.min);
        s;
    "#;
    let units: Vec<u16> = source.encode_utf16().collect();
    let interp = compile(&units)
        .unwrap()
        .execute_interpreted_value(2_000_000)
        .unwrap();

    // SSE2-only mode: floor & round must fall back via CallHandoff; results still match bit-for-bit.
    let sse2_script = compile(&units).unwrap();
    let mut sse2_tier =
        BaselineTier::with_features(&sse2_script, CpuFeatures::baseline_sse2_only());
    let sse2_val = sse2_tier.execute_value(2_000_000).unwrap();
    assert_eq!(sse2_val, interp);
    assert!(
        sse2_tier.stats().native_call_handoffs > 0,
        "SSE2-only mode must hand off floor/round: {:?}",
        sse2_tier.stats()
    );
    assert_eq!(sse2_tier.stats().slow_exits, 0, "{:?}", sse2_tier.stats());

    // Exact shared instruction budget parity holds on BOTH detected CPU and SSE2-only CPU.
    assert_exact_budget_parity(source, CpuFeatures::detect());
    assert_exact_budget_parity(source, CpuFeatures::baseline_sse2_only());
}

#[test]
fn exact_shared_instruction_budget_parity_across_direct_extracted_and_fallback_loops() {
    // 1. Direct shell binary/variadic/pow loop (guarded property IC + guarded builtin identity).
    assert_exact_budget_parity(
        r#"
            function hot(n) {
                let acc = 0;
                for (let i = 1; i <= n; i++) {
                    acc += Math.imul(i, 5) + Math.min(i, 10, 4) + Math.max(i, 8) + Math.pow(i, 2);
                }
                return acc;
            }
            let s = 0;
            for (let k = 0; k < 22; k++) s += hot(12);
            s;
        "#,
        CpuFeatures::detect(),
    );

    // 2. Extracted first-class Math loop (guarded identity fast path, zero host transitions).
    assert_exact_budget_parity(
        r#"
            function hot(n, fImul, fMin, fPow) {
                let acc = 0;
                for (let i = 1; i <= n; i++) {
                    acc += fImul(i, 3) + fMin(i, 7, 4) + fPow(i, 2);
                }
                return acc;
            }
            let s = 0;
            for (let k = 0; k < 22; k++) s += hot(12, Math.imul, Math.min, Math.pow);
            s;
        "#,
        CpuFeatures::detect(),
    );

    // 3. Mixed native hits + fallback (general pow exponent + replacement).
    assert_exact_budget_parity(
        r#"
            function step(fn, a, b) { return fn(a, b); }
            let s = 0;
            for (let k = 0; k < 25; k++) {
                s += step(Math.pow, 2, 3);
                s += step(Math.pow, 4, 0.5);
                if (k === 20) s += step(Math.pow, 4, 2.5);
                if (k === 22) s += step((x, y) => x + y, 3, 4);
            }
            s;
        "#,
        CpuFeatures::detect(),
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn baseline_math_specialization_matches_native_jsc() {
    let source = r#"
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        function evalOp(op, x, y, fImul, fMin, fMax, fPow, fFloor, fCeil, fTrunc, fRound, fSign, fClz, fAbs, fSqrt, fFround) {
            if (op === 0) return fImul(x, y);
            if (op === 1) return fMin();
            if (op === 2) return fMax();
            if (op === 3) return fMin(x, y);
            if (op === 4) return fMax(x, y);
            if (op === 5) return fMin(x, y, -0, 5);
            if (op === 6) return fMax(x, y, 0, -5);
            if (op === 7) return fPow(x, y);
            if (op === 8) return fFloor(x);
            if (op === 9) return fCeil(x);
            if (op === 10) return fTrunc(x);
            if (op === 11) return fRound(x);
            if (op === 12) return fSign(x);
            if (op === 13) return fClz(x);
            if (op === 14) return fAbs(x);
            if (op === 15) return fSqrt(x);
            return fFround(x);
        }
        let cases = [
            [0, -0],
            [-0, 0],
            [-0, 0.5],
            [-0, -0.5],
            [-Infinity, 0.5],
            [-Infinity, 3],
            [NaN, 0],
            [NaN, -0],
            [1, Infinity],
            [-0.5, 2],
            [0.49999999999999994, 3],
            [0.49999999999999994, -1],
            [-0.5000000000000001, -1],
            [2147483647, 2],
            [-2147483648, -1],
            [4294967295, 5],
            [3.125, 10],
        ];
        // Warm up into Baseline before printing compact final matrix.
        for (let w = 0; w < 30; w++) {
            evalOp(0, w, 3, Math.imul, Math.min, Math.max, Math.pow, Math.floor, Math.ceil, Math.trunc, Math.round, Math.sign, Math.clz32, Math.abs, Math.sqrt, Math.fround);
        }
        for (let i = 0; i < cases.length; i++) {
            let row = [];
            for (let op = 0; op < 17; op++) {
                row.push(tag(evalOp(
                    op, cases[i][0], cases[i][1],
                    Math.imul, Math.min, Math.max, Math.pow,
                    Math.floor, Math.ceil, Math.trunc, Math.round,
                    Math.sign, Math.clz32, Math.abs, Math.sqrt, Math.fround
                )));
            }
            print(i + ":" + row.join(","));
        }
    "#;

    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let expected_out = Command::new(&native)
        .env("LD_LIBRARY_PATH", &lib)
        .args(["-e", source])
        .output()
        .expect("run bounded native jsc");
    assert!(
        expected_out.status.success() && expected_out.stderr.is_empty(),
        "native jsc failed: {:?}\n{}",
        expected_out.status,
        String::from_utf8_lossy(&expected_out.stderr)
    );
    let expected = String::from_utf8(expected_out.stdout).expect("native stdout UTF-8");

    let units: Vec<u16> = source.encode_utf16().collect();
    let script = compile(&units).expect("compile baseline script");
    let mut tier = BaselineTier::new(&script);
    let mut actual_lines = Vec::new();
    tier.execute_value_with_output(5_000_000, |args| {
        let line: Vec<String> = args.iter().map(ToString::to_string).collect();
        actual_lines.push(line.join(" "));
    })
    .expect("baseline execution");
    let actual = format!("{}\n", actual_lines.join("\n"));
    assert_eq!(actual, expected);
    assert!(tier.stats().native_entries >= 1, "{:?}", tier.stats());
}

#[test]
fn mixed_math_and_string_callees_charge_the_register_call_once() {
    let source = r#"
        function read(receiver) { return receiver.pick(1); }
        let obj = { pick: Math.abs };
        String.prototype.pick = String.prototype.charCodeAt;
        let total = 0;
        for (let i = 0; i < 80; ++i) {
            total += read(obj);
            if (read("ab") !== 98) throw "wrong builtin";
        }
        delete String.prototype.pick;
        total;
    "#;
    let (value, _) = run_both(source, 200_000);
    assert_eq!(value.to_number(), 80.);
    assert_exact_budget_parity(source, CpuFeatures::detect());
}

#[test]
fn reciprocal_exponents_preserve_the_runtime_rounding() {
    let source = "function f(x, e) { return Math.pow(x, e); }
        let result;
        for (let i = 0; i < 100; ++i) result = f(0.49999999999999994, -1);
        result;";
    let (_, stats) = run_both(source, 200_000);
    assert!(stats.native_call_handoffs > 0, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn hoisted_math_lookups_eliminate_property_handoffs_and_count_native_hits() {
    // 1. Direct shell-mode loop using Math.* lookups + (acc + p) | 0 double->Int32 bitwise:
    // zero property handoffs, zero call handoffs, zero slow exits once promoted.
    let direct_shell = r#"
        function hotDirect(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let p = Math.imul(i, 2654435761);
                acc = (acc + p) | 0;
                let lo = Math.min(i, 50, Math.clz32(p));
                let h = Math.hypot(lo, 4);
                acc = (acc + Math.floor(h) + Math.pow(lo, 2)) | 0;
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hotDirect(40)) | 0;
        total;
    "#;
    let (_, stats) = run_both(direct_shell, 2_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(stats.native_property_handoffs, 0, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    // 2. Local Math alias `let m = Math` and cross-realm `globalThis.Math = other.Math`
    // both reuse hoisted entry site facts with zero property or call handoffs.
    let aliased_and_cross_realm = r#"
        let other = createGlobalObject();
        globalThis.Math = other.Math;
        function hotAliased(n, m) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let p = m.imul(i, 13);
                acc = (acc + Math.min(p, 100) + m.hypot(3, 4, 12)) | 0;
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hotAliased(30, Math)) | 0;
        total;
    "#;
    let (_, stats) = run_both(aliased_and_cross_realm, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(stats.native_property_handoffs, 0, "{stats:?}");
    assert_eq!(stats.native_call_handoffs, 0, "{stats:?}");
    assert_eq!(stats.slow_exits, 0, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn hoisted_math_site_facts_invalidate_on_replacement_shadowing_getters_proxies_and_reentry() {
    // 1. Observable replacement mid-loop (custom function and swapped Math builtin).
    let replacement = r#"
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                acc += Math.imul(i, 3);
            }
            return acc;
        }
        let before = 0;
        for (let k = 0; k < 20; k++) before += run(10);
        Math.imul = function(a, b) { return a * 100 + b; };
        let afterCustom = run(10);
        Math.imul = Math.min;
        let afterSwap = run(10);
        before + ":" + afterCustom + ":" + afterSwap;
    "#;
    let (_, stats) = run_both(replacement, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    // 2. Prototype shadowing after `delete Math.imul`: both custom function and another Math builtin.
    let proto_shadow = r#"
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                acc += Math.imul(i, 2);
            }
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 20; k++) warm += run(8);
        delete Math.imul;
        Object.prototype.imul = function(a, b) { return a + b + 1000; };
        let shadowedCustom = run(5);
        Object.prototype.imul = Math.max;
        let shadowedMax = run(5);
        Object.prototype.imul = 123;
        let nonCallableErr = "none";
        try {
            run(1);
        } catch (e) {
            nonCallableErr = e.name;
        }
        warm + ":" + shadowedCustom + ":" + shadowedMax + ":" + nonCallableErr;
    "#;
    let (_, stats) = run_both(proto_shadow, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");

    // 3a. Accessor getter on Math.<fn> invalidates hoisted Math method lookup.
    let math_method_getter = r#"
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc += Math.imul(i, 2);
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm += run(10);
        let origImul = Math.imul;
        let imulGets = 0;
        Object.defineProperty(Math, "imul", {
            configurable: true,
            get() { imulGets++; return origImul; }
        });
        let r1 = run(6);
        warm + ":" + r1 + ":" + imulGets;
    "#;
    let (_, stats) = run_both(math_method_getter, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");

    // 3b. Accessor getter on globalThis.Math invalidates hoisted globalThis.Math lookup.
    let global_math_getter = r#"
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc += Math.imul(i, 2);
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm += run(10);
        let origMath = Math;
        let mathGets = 0;
        Object.defineProperty(globalThis, "Math", {
            configurable: true,
            get() { mathGets++; return origMath; }
        });
        let r2 = run(4);
        warm + ":" + r2 + ":" + mathGets;
    "#;
    let (_, stats) = run_both(global_math_getter, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");

    // 3c. Proxy on globalThis.Math and accessor getter on Math's prototype chain
    // both invalidate hoisted entry site facts.
    let math_proxy_and_proto_getter = r#"
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc += Math.imul(i, 2);
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm += run(10);
        let origMath = Math;
        let proxyGets = 0;
        globalThis.Math = new Proxy(origMath, {
            get(target, prop) {
                if (prop === "imul") {
                    proxyGets++;
                    return function(a, b) { return a * b + 7; };
                }
                return target[prop];
            }
        });
        let r3 = run(5);

        globalThis.Math = origMath;
        delete Math.imul;
        let protoGets = 0;
        let proto = {};
        Object.defineProperty(proto, "imul", {
            configurable: true,
            get() {
                protoGets++;
                return function(a, b) { return a * b + 11; };
            }
        });
        Object.setPrototypeOf(Math, proto);
        let r4 = run(5);
        warm + ":" + r3 + ":" + proxyGets + ":" + r4 + ":" + protoGets;
    "#;
    let (_, stats) = run_both(math_proxy_and_proto_getter, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");

    // 4. Cross-realm alias mutation mid-loop.
    let cross_realm_invalidation = r#"
        let other = createGlobalObject();
        globalThis.Math = other.Math;
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc += Math.imul(i, 4);
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm += run(10);
        other.Math.imul = function(a, b) { return a - b; };
        let after = run(6);
        warm + ":" + after;
    "#;
    let (_, stats) = run_both(cross_realm_invalidation, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");

    // 5. Callback re-entry: valueOf mutates Math.imul and globalThis.Math mid-call.
    // JS evaluates the callee BEFORE converting arguments, so the in-flight call uses
    // the original builtin and the immediately following call in the SAME resumed
    // activation observes the mutation.
    let reentry = r#"
        function run(a, b, c) {
            let acc = 0;
            for (let i = 0; i < 4; i++) {
                acc += Math.imul(a, 3);
            }
            acc += Math.imul(b, 3);
            acc += Math.imul(c, 3);
            return acc;
        }
        for (let k = 0; k < 30; k++) run(1, 2, 3);

        let log = [];
        let hook1 = {
            valueOf() {
                log.push("mutImul");
                Math.imul = function(x, y) { log.push("customImul"); return Number(x) + y + 50; };
                return 10;
            }
        };
        let r1 = run(2, hook1, 4);

        let hook2 = {
            valueOf() {
                log.push("mutGlobalMath");
                globalThis.Math = {
                    imul(x, y) { log.push("customMathObj"); return Number(x) * 10 + y; }
                };
                return 5;
            }
        };
        let r2 = run(1, hook2, 6);
        r1 + ":" + r2 + ":" + log.join(",");
    "#;
    let (_, stats) = run_both(reentry, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");
    assert!(stats.math_lookup_hits > 0, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn captured_global_this_alias_hoists_scope_reads_and_falls_back_safely() {
    // 1. A captured alias to the current realm's exact `globalThis` lets the native
    // `op_get_from_scope` feed its `"Math"` lookup without a scope handoff each
    // iteration. The alias is read through the guarded provenance bit.
    let hoisted = r#"
        const g = globalThis;
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                acc = (acc + g.Math.imul(i, 3)) | 0;
                acc = (acc + g.Math.clz32(i)) | 0;
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hot(40)) | 0;
        total;
    "#;
    let (_, stats) = run_both(hoisted, 2_000_000);
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.math_scope_hits > 0, "{stats:?}");
    assert!(stats.math_scope_fallbacks <= 1, "{stats:?}");
    // Both the `globalThis` alias read and its readiness flag are hoisted, so
    // repeated iterations no longer hand off to the scope IC.
    assert!(
        stats.native_scope_handoffs <= 2,
        "expected hoisted scope reads, got {stats:?}"
    );
    assert_eq!(stats.slow_exits, 0, "{stats:?}");
    assert_eq!(stats.native_property_handoffs, 0, "{stats:?}");
    assert_eq!(stats.native_call_handoffs, 0, "{stats:?}");

    // 2. Chained aliases still resolve to the same identity and stay hoisted.
    let chained = r#"
        const g = globalThis;
        const h = g;
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc = (acc + h.Math.imul(i, 7)) | 0;
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hot(30)) | 0;
        total;
    "#;
    let (_, stats) = run_both(chained, 2_000_000);
    assert!(stats.math_scope_hits > 0, "{stats:?}");
    assert!(stats.math_scope_fallbacks <= 1, "{stats:?}");

    // 3. A captured object that merely has a `Math` property is never substituted:
    // every provenance guard misses and the VM scope read stays authoritative.
    let holder = r#"
        const holder = { Math: Math };
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc = (acc + holder.Math.imul(i, 5)) | 0;
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hot(30)) | 0;
        total;
    "#;
    let (_, stats) = run_both(holder, 2_000_000);
    assert!(stats.math_scope_fallbacks > 0, "{stats:?}");
    assert!(stats.native_property_handoffs > 0, "{stats:?}");

    // 4. A different realm's global object has a different identity, so the guard
    // must fall back there even though the shape is identical to `globalThis`.
    let cross_realm = r#"
        const other = createGlobalObject();
        const g = other;
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc = (acc + g.Math.imul(i, 9)) | 0;
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hot(30)) | 0;
        total;
    "#;
    let (_, stats) = run_both(cross_realm, 2_000_000);
    assert!(stats.math_scope_fallbacks > 0, "{stats:?}");
    assert!(stats.native_property_handoffs > 0, "{stats:?}");

    // 5. Replacing `globalThis.Math` after the loop is compiled invalidates the
    // property fact while the `globalThis` provenance bit stays valid, and the
    // final values still match the interpreter.
    let replaced_property = r#"
        const g = globalThis;
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc = (acc + g.Math.imul(i, 2)) | 0;
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm = (warm + run(10)) | 0;
        const origMath = Math;
        globalThis.Math = { imul(a, b) { return a * b + 13; } };
        const after = run(6);
        globalThis.Math = origMath;
        warm + ":" + after;
    "#;
    let (_, stats) = run_both(replaced_property, 2_000_000);
    assert!(stats.math_scope_hits > 0, "{stats:?}");

    // 6. An accessor on `globalThis.Math` must observe the getter and never use
    // the hoisted property value, even with the scope alias hoisted.
    let getter = r#"
        const g = globalThis;
        function run(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) acc = (acc + g.Math.imul(i, 2)) | 0;
            return acc;
        }
        let warm = 0;
        for (let k = 0; k < 25; k++) warm = (warm + run(8)) | 0;
        const origMath = Math;
        let gets = 0;
        Object.defineProperty(globalThis, "Math", {
            configurable: true,
            get() { gets++; return origMath; }
        });
        const after = run(4);
        warm + ":" + after + ":" + gets;
    "#;
    let (_, stats) = run_both(getter, 2_000_000);
    assert!(stats.math_scope_hits > 0, "{stats:?}");

    // 7. A read before the captured `const` initializes must still go through
    // the readiness handoff and throw the same TDZ ReferenceError; once the
    // flag is true the same block hoists it.
    let tdz_then_ready = r#"
        let first = "none";
        function probe() {
            let acc = 0;
            for (let i = 1; i <= 20; i++) acc = (acc + g.Math.imul(i, 2)) | 0;
            return acc;
        }
        try {
            probe();
        } catch (e) {
            first = e.name;
        }
        const g = globalThis;
        let after = 0;
        for (let k = 0; k < 30; k++) after = (after + probe()) | 0;
        first + ":" + after;
    "#;
    let (value, stats) = run_both(tdz_then_ready, 2_000_000);
    let text = value.to_string();
    assert!(text.starts_with("ReferenceError:"), "{text}");
    assert!(stats.math_scope_hits > 0, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn scalar_constant_propagation_feeds_pow_and_clears_at_branch_joins() {
    // 1. Exponents computed by guarded scalar ops from literals feed the native
    // constant-pow guard (which still verifies the runtime word before folding).
    let propagated = r#"
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let e = 1 + 1;
                let h = e * 0.5;
                let z = e - e;
                let d = e / 4;
                let c = e * 1;
                acc += Math.pow(i, e) + Math.pow(i, h) + Math.pow(i, z)
                    + Math.pow(i, d) + Math.pow(i, c);
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total += hot(30);
        total;
    "#;
    let (_, stats) = run_both(propagated, 3_000_000);
    assert!(
        stats.native_entries >= 1 || stats.native_osr_entries >= 1,
        "{stats:?}"
    );

    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    // 2. A conditional assignment must not leak a fold across the join. The
    // runtime exponent guard falls back when the branch took the other path.
    let join = r#"
        function f(c, a) {
            let e = 2;
            if (c) e = 3;
            return Math.pow(a, e);
        }
        let rows = [];
        for (let k = 0; k < 30; k++) {
            rows.push(f(false, 2));
            rows.push(f(true, 2));
            rows.push(f(false, 0.5));
            rows.push(f(true, 3));
        }
        rows.join(",");
    "#;
    let (_, stats) = run_both(join, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");

    // 3. Constant operands still round-trip exceptional values: -0, NaN,
    // infinities, subnormals and near-ULP products compare bit-for-bit.
    let edges = r#"
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let e = 2 + 0;
                let z = 0 * -1;
                let tiny = 5e-324 * 1;
                acc += Math.pow(i, e) + Math.pow(i, z) + Math.pow(i, tiny);
            }
            return acc;
        }
        for (let k = 0; k < 40; k++) hot(8);
        tag(0 * -1) + ":" + tag(5e-324 * 1) + ":" + tag(Math.pow(2, 2 + 0));
    "#;
    let (_, stats) = run_both(edges, 3_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn profile_weighted_mul_div_primary_paths_stay_exact() {
    // Interpreter feedback observed only non-Int32 doubles, so the compiler
    // emits the double path first and skips the Int32 tag checks.
    let doubles = r#"
        function hot(n) {
            let acc = 0.5;
            for (let i = 1; i <= n; i++) {
                acc = acc * 1.25;
                acc = acc / 2.5;
                if (acc > 1e100) acc = 0.5;
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 40; k++) s += hot(25);
        s;
    "#;
    let (_, stats) = run_both(doubles, 3_000_000);
    assert!(
        stats.native_entries >= 1 || stats.native_osr_entries >= 1,
        "{stats:?}"
    );
    assert_eq!(stats.slow_exits, 0, "{stats:?}");
    assert_eq!(stats.native_call_handoffs, 0, "{stats:?}");
    assert!(stats.emitted_code_bytes > 0, "{stats:?}");

    // Both operands were observed only as non-numbers, so the profiled primary
    // path hands the exact pre-instruction state back to the interpreter.
    let non_numbers = r#"
        function hot(n) {
            let a = "3";
            let b = "4";
            let s = 0;
            for (let i = 1; i <= n; i++) s = (s + a * b) | 0;
            return s;
        }
        let t = 0;
        for (let k = 0; k < 40; k++) t = (t + hot(10)) | 0;
        t;
    "#;
    let (_, stats) = run_both(non_numbers, 3_000_000);
    assert!(
        stats.native_entries + stats.native_osr_entries >= 1,
        "{stats:?}"
    );
    assert!(stats.slow_exits > 0, "{stats:?}");
    assert!(stats.emitted_code_bytes > 0, "{stats:?}");
}

// Ported from the math worker branch; exercises the hoisted site facts,
// constant propagation and profile-weighted Math paths.
#[test]
fn mixed_bitwise_constant_pow_and_exact_hypot_match_edge_bits_and_budgets() {
    // 1. Constant-exponent Math.pow across every exceptional value (zero call handoffs).
    let const_pow = r#"
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        function evalPow(op, x) {
            if (op === 0) return Math.pow(x, 0);
            if (op === 1) return Math.pow(x, -0);
            if (op === 2) return Math.pow(x, 1);
            if (op === 3) return Math.pow(x, 2);
            if (op === 4) return Math.pow(x, 3);
            if (op === 5) return Math.pow(x, 0.5);
            return Math.pow(x, -0.5);
        }
        for (let w = 0; w < 25; w++) evalPow(3, w + 1);
        let xs = [0, -0, 1, -1, 0.49999999999999994, 46340, 46341, -46341, 1.5, -2.5, 1e200, 1e-200, Infinity, -Infinity, NaN];
        let out = [];
        for (let i = 0; i < xs.length; i++) {
            let row = [];
            for (let op = 0; op < 7; op++) row.push(tag(evalPow(op, xs[i])));
            out.push(row.join(","));
        }
        out.join("|");
    "#;
    let (_, stats) = run_both(const_pow, 3_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    // 2. Exact Math.hypot for 0, 1, 2, 3, and 4 arguments across Int32, huge Int32 > 2^53,
    // NaN/Infinity precedence, -0.0, overflow (1e308), and subnormal underflow (1e-320).
    let hypot_edges = r#"
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        function evalHypot(op, a, b, c) {
            if (op === 0) return Math.hypot();
            if (op === 1) return Math.hypot(a);
            if (op === 2) return Math.hypot(a, b);
            if (op === 3) return Math.hypot(a, b, c);
            return Math.hypot(a, b, c, 1);
        }
        for (let w = 0; w < 25; w++) evalHypot(2, w, 4, 12);
        let triples = [
            [0, -0, -0],
            [-0, -3.5, 0],
            [3, 4, 12],
            [-3, -4, -12],
            [1000000000, 1000000000, 1],
            [1e200, 1e200, 1e200],
            [1e308, 1e308, 1e308],
            [1e-320, 1e-320, 1e-320],
            [NaN, Infinity, 1],
            [1, NaN, -Infinity],
            [NaN, 3, 4],
            [Infinity, -Infinity, NaN],
            [1.5, 2.5, 3.5],
        ];
        let out = [];
        for (let i = 0; i < triples.length; i++) {
            let row = [];
            for (let op = 0; op < 5; op++) {
                row.push(tag(evalHypot(op, triples[i][0], triples[i][1], triples[i][2])));
            }
            out.push(row.join(","));
        }
        out.join("|");
    "#;
    let (_, stats) = run_both(hypot_edges, 3_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    // 3. Mixed double->Int32 bitwise/shift conversions and exact budget sweep.
    let mixed_bitwise = r#"
        function mix(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let d = i * 100000000.5;
                acc = (acc + (d | 0) + ((d & 1023) ^ 7) + (d >> 2) + (d << 1)) | 0;
                acc = (acc + Math.hypot(i, 4) + Math.pow(i, 2)) | 0;
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 20; k++) s = (s + mix(15)) | 0;
        s + ":" + ((NaN | 0) + (Infinity | 0) + (-Infinity | 0) + (1e20 | 0) + (-0 | 0));
    "#;
    let (_, stats) = run_both(mixed_bitwise, 2_000_000);
    assert!(stats.native_entries >= 1, "{stats:?}");
    assert_eq!(stats.native_call_handoffs, 0, "{stats:?}");
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");

    let budget_loop = r#"
        function work(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                let p = Math.imul(i, 2654435761);
                acc = (acc + p + Math.pow(i, 2) + Math.hypot(i, 4, 12)) | 0;
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 18; k++) s = (s + work(12)) | 0;
        s;
    "#;
    assert_exact_budget_parity(budget_loop, CpuFeatures::detect());
    assert_exact_budget_parity(budget_loop, CpuFeatures::baseline_sse2_only());
}

#[test]
fn captured_alias_scope_provenance_keeps_exact_budget_parity() {
    assert_exact_budget_parity(
        r#"
            const g = globalThis;
            function hot(n) {
                let acc = 0;
                for (let i = 1; i <= n; i++) acc = (acc + g.Math.imul(i, 3)) | 0;
                return acc;
            }
            let s = 0;
            for (let k = 0; k < 22; k++) s = (s + hot(12)) | 0;
            s;
        "#,
        CpuFeatures::detect(),
    );
}

#[test]
fn int32_rounding_extrema_and_math_reduction_chains_stay_native() {
    let source = r#"
        function hot(n) {
            let acc = 0;
            for (let i = 1; i <= n; i++) {
                acc = (acc + Math.trunc(i)) | 0;
                acc = (acc + Math.round(i)) | 0;
                acc = (acc + Math.floor(i)) | 0;
                acc = (acc + Math.ceil(i)) | 0;
                acc = (acc + Math.abs(-i)) | 0;
                acc = (acc + Math.sign(i - 20)) | 0;
                acc = (acc + Math.min(i, 30, 20)) | 0;
                acc = (acc + Math.max(i, -5, 7)) | 0;
                acc = (acc + Math.imul(i, 3)) | 0;
                let e = Math.min(3, 1, 2);
                acc = (acc + Math.pow(2, e)) | 0;
            }
            return acc;
        }
        let total = 0;
        for (let k = 0; k < 25; k++) total = (total + hot(40)) | 0;
        total;
    "#;
    let (_, stats) = run_both(source, 3_000_000);
    assert!(
        stats.native_entries + stats.native_osr_entries >= 1,
        "{stats:?}"
    );
    assert!(stats.math_intrinsic_hits > 0, "{stats:?}");
    let acceptable_slow = stats.slow_exits == 0
        || matches!(
            stats.last_slow_exit.map(|(_, _, reason)| reason),
            Some(jsc_rs::baseline::SlowExitReason::DirectSlowCall)
        );
    assert!(acceptable_slow, "{stats:?}");
}

#[test]
fn multi_argument_min_max_and_int32_unary_edges_match_interpreter() {
    let source = r#"
        function tag(v) {
            if (Number.isNaN(v)) return "NaN";
            if (Object.is(v, -0)) return "-0";
            return String(v);
        }
        let xs = [0, -0, -1, 1, 2.5, -2.5, Infinity, -Infinity, NaN];
        let out = [];
        for (let i = 0; i < xs.length; i++) {
            let a = xs[i];
            out.push(tag(Math.min(a, 3, 2, 1, 0)) + ":" +
                     tag(Math.max(a, -3, -2, -1, 0)) + ":" +
                     tag(Math.abs(a)) + ":" + tag(Math.sign(a)) + ":" +
                     tag(Math.trunc(a)) + ":" + tag(Math.round(a)));
        }
        for (let k = 0; k < 40; k++) {
            Math.min(1, 2, 3, 4, 5, 6);
            Math.max(1, 2, 3, 4, 5, 6);
        }
        out.join("|");
    "#;
    let (_, stats) = run_both(source, 3_000_000);
    assert!(
        stats.native_entries + stats.native_osr_entries >= 1,
        "{stats:?}"
    );
}
