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
        .execute_value(budget)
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
        probe.execute_value(high).is_ok(),
        "probe script must finish within {high} instructions"
    );
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let minimum = low;
    for budget in minimum.saturating_sub(40)..=minimum + 40 {
        let interp = compile(&units).unwrap().execute_value(budget);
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
    let interp = compile(&units).unwrap().execute_value(2_000_000).unwrap();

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
