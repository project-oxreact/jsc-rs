// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 parity2 regression tests: per-site property/array telemetry,
//! polymorphic `op_mov` base-source property publication, coherent native
//! mutable property cells (including alias deduplication, invalidation,
//! read-only/accessor/proxy/prototype/typed-buffer fallbacks, exceptions, GC,
//! and exact instruction budgets), and guarded dense `PutByValDirect` fills.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::auto_tier::AutoTier;
use jsc_rs::baseline::{BaselineStats, BaselineTier, PropertySiteState};
use jsc_rs::compiler::{self, Script};
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::tier_report::TierReport;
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
    let res = script.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out)
}

fn run_baseline(
    source: &str,
    budget: usize,
    profile: bool,
) -> (
    Result<RuntimeValue, interpreter::Error>,
    String,
    BaselineStats,
    TierReport,
    Vec<(
        (Option<usize>, usize),
        jsc_rs::baseline::PropertySiteFeedback,
    )>,
) {
    let script = compile(source);
    let mut tier = BaselineTier::new(&script);
    if profile {
        tier.enable_profiling();
    }
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    let stats = tier.stats().clone();
    let report = TierReport::from_tier(&script, &tier);
    let sites = tier
        .all_property_site_feedback()
        .iter()
        .map(|(&k, v)| (k, v.clone()))
        .collect();
    (res, out, stats, report, sites)
}

fn run_auto(source: &str, budget: usize) -> (Result<RuntimeValue, interpreter::Error>, String) {
    let script = compile(source);
    let mut tier = AutoTier::new(&script);
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out)
}

fn assert_modes_match(
    source: &str,
    budget: usize,
) -> (
    String,
    BaselineStats,
    TierReport,
    Vec<(
        (Option<usize>, usize),
        jsc_rs::baseline::PropertySiteFeedback,
    )>,
) {
    let (ir, io) = run_interpreter(source, budget);
    let (br, bo, stats, report, sites) = run_baseline(source, budget, true);
    let (ar, ao) = run_auto(source, budget);
    assert_eq!(
        format!("{br:?}"),
        format!("{ir:?}"),
        "baseline completion mismatch"
    );
    assert_eq!(
        format!("{ar:?}"),
        format!("{ir:?}"),
        "auto completion mismatch"
    );
    assert_eq!(bo, io, "baseline stdout mismatch");
    assert_eq!(ao, io, "auto stdout mismatch");
    (io, stats, report, sites)
}

#[test]
fn polymorphic_move_sourced_property_loads_stay_native_and_chained() {
    let source = r#"
        function sumPair(o) {
            return o.a + o.b;
        }
        let s1 = { a: 1, b: 2 };
        let s2 = { b: 5, a: 3, c: 9 };
        let s3 = { d: 0, a: 7, b: 11 };
        let s4 = { e: 0, f: 0, b: 13, a: 17 };
        let shapes = [s1, s2, s3, s4];
        let total = 0;
        for (let i = 0; i < 400; i++) {
            total += sumPair(shapes[i & 3]);
        }
        print(total);
    "#;
    let (out, stats, report, sites) = assert_modes_match(source, 2_000_000);
    assert_eq!(out, "5900\n");
    assert!(
        stats.compiled_blocks >= 1 && stats.property_cache_fast_hits >= 500,
        "expected native polymorphic hits: {stats:?}"
    );
    assert!(
        stats.native_property_handoffs <= 20,
        "move-sourced polymorphic loads must stay native after learning: {stats:?}"
    );
    assert!(
        stats.direct_call_chain_deopts == 0
            || stats.direct_call_chain_returns > stats.direct_call_chain_deopts,
        "chained calls should return natively without property deopts: {stats:?}"
    );
    let poly_sites = sites
        .iter()
        .filter(|((id, _), fb)| *id == Some(0) && fb.state == PropertySiteState::Polymorphic)
        .count();
    assert!(
        poly_sites >= 2,
        "expected per-site polymorphic feedback for sumPair: {sites:?}"
    );
    let fn0 = report
        .functions
        .iter()
        .find(|f| f.id.index() == Some(0))
        .expect("fn0 report");
    assert!(fn0.code_bytes > 0, "expected generated code bytes: {fn0:?}");
    let profile = fn0.profile.as_ref().expect("fn0 profile");
    assert!(profile.code_bytes > 0, "{profile:?}");
}

#[test]
fn coherent_mutable_property_cells_eliminate_loop_handoffs_and_handle_aliasing() {
    let source = r#"
        function bump(o, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                o.a = (o.a + 1) | 0;
                s = (s + o.a) | 0;
            }
            return s;
        }
        function aliased(p, q, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                p.v = (p.v + 2) | 0;
                s = (s + q.v) | 0;
            }
            return s;
        }
        let o1 = { a: 3 };
        let o2 = { tag: 1, a: 10 };
        let r1 = bump(o1, 1200);
        let r2 = bump(o2, 400);
        let shared = { v: 1 };
        let distinctA = { v: 1 };
        let distinctB = { v: 100 };
        let r3 = aliased(shared, shared, 300);
        let r4 = aliased(distinctA, distinctB, 300);
        print(r1, o1.a, r2, o2.a, r3, shared.v, r4, distinctA.v, distinctB.v);
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 5_000_000);
    assert_eq!(out, "724200 1203 84200 410 90600 601 30000 601 100\n");
    assert!(
        stats.property_cell_gets >= 1000 && stats.property_cell_stores >= 1000,
        "expected coherent mutable cell reads and stores: {stats:?}"
    );
    assert!(
        stats.property_cell_write_backs >= 2,
        "expected dirty cell write-backs on exit: {stats:?}"
    );
    assert!(
        stats.native_property_handoffs < 40,
        "in-loop field updates must stay native: {stats:?}"
    );
}

#[test]
fn mutable_cells_invalidate_and_preserve_effects_for_readonly_accessor_proxy_prototype_delete_and_throw()
 {
    let source = r#"
        let effects = [];
        function inc(o) {
            let prev = o.x;
            o.x = prev + 1;
            return o.x;
        }
        let plain = { x: 0 };
        for (let i = 0; i < 60; i++) inc(plain);

        // 1. Read-only own property (sloppy write must not mutate, strict would throw).
        let ro = {};
        Object.defineProperty(ro, "x", { value: 7, writable: false, configurable: true });
        let roRes = inc(ro);

        // 2. Accessor property: getter and setter effects execute exact count.
        let accBacking = 10;
        let acc = {
            get x() { effects.push("g"); return accBacking; },
            set x(v) { effects.push("s:" + v); accBacking = v; }
        };
        let accRes = inc(acc);

        // 3. Proxy trap fallback.
        let proxyTarget = { x: 20 };
        let proxy = new Proxy(proxyTarget, {
            get(t, k) { effects.push("pg"); return t[k]; },
            set(t, k, v) { effects.push("ps:" + v); t[k] = v; return true; }
        });
        let proxyRes = inc(proxy);

        // 4. Prototype change + delete invalidation.
        let proto = { x: 50 };
        let child = Object.create(proto);
        child.x = 1;
        for (let i = 0; i < 40; i++) inc(child);
        delete child.x;
        Object.defineProperty(proto, "x", {
            get() { effects.push("proto-g"); return 99; },
            set(v) { effects.push("proto-s:" + v); }
        });
        let protoRes = inc(child);

        // 5. Non-scalar write followed by GC and throwing callback preserves prior cell writeback.
        function writeThenThrow(o, fail) {
            o.x = o.x + 5;
            if (fail) throw new TypeError("after-write");
            return o.x;
        }
        let obj = { x: 1 };
        for (let i = 0; i < 60; i++) writeThenThrow(obj, false);
        gc();
        let caught = "";
        try { writeThenThrow(obj, true); } catch (e) { caught = e.name + ":" + e.message; }

        // 6. Write scalar then overwrite with non-scalar string in same activation.
        function writeScalarThenString(o, n) {
            for (let i = 0; i < n; i++) o.x = o.x + 1;
            o.x = "done";
            return o.x;
        }
        let mix = { x: 0 };
        for (let i = 0; i < 40; i++) { mix.x = 0; writeScalarThenString(mix, 8); }

        print(plain.x, roRes, ro.x, accRes, proxyRes, protoRes, obj.x, caught, mix.x, effects.join(","));
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 3_000_000);
    assert_eq!(
        out,
        "60 7 7 11 21 99 306 TypeError:after-write done g,s:11,g,pg,ps:21,pg,proto-g,proto-s:100,proto-g\n"
    );
    assert!(
        stats.property_cell_gets > 0 && stats.property_cell_stores > 0,
        "expected mutable cell execution before fallback: {stats:?}"
    );
    assert!(stats.abrupt_completions >= 1, "{stats:?}");
}

#[test]
fn mutable_cells_preserve_exact_instruction_budget() {
    let source = r#"
        function bump(o, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                o.a = (o.a + 1) | 0;
                s = (s + o.a) | 0;
            }
            return s;
        }
        let obj = { a: 1 };
        let out = 0;
        for (let r = 0; r < 24; r++) out = (out + bump(obj, 16)) | 0;
        out + obj.a;
    "#;
    let script = compile(source);
    let mut lo = 0usize;
    let mut hi = 200_000usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if script.execute_value(mid).is_ok() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let min_budget = lo;
    assert!(min_budget > 100 && min_budget < 200_000);

    let mut tier = BaselineTier::new(&script);
    let expected_ok = script.execute_value(min_budget).unwrap();
    assert_eq!(tier.execute_value(min_budget).unwrap(), expected_ok);
    assert!(tier.stats().property_cell_stores > 0, "{:?}", tier.stats());

    for budget in min_budget.saturating_sub(40)..=min_budget + 2 {
        let interp = script.execute_value(budget);
        let jit = tier.execute_value(budget);
        assert_eq!(
            format!("{jit:?}"),
            format!("{interp:?}"),
            "budget mismatch at {budget} (min={min_budget})"
        );
    }
}

#[test]
fn dense_put_by_val_direct_and_typed_buffer_invalidation_match_interpreter() {
    let source = r#"
        function sumArr(a) {
            let r = a[0];
            if (r) r += a[1];
            if (r) r += a[2];
            if (r) r += a[3];
            if (r) r += a[4];
            return r;
        }
        function buildAndSum(n) {
            let total = 0;
            for (let i = 0; i < n; i++) {
                let a = [1, 2, 3, 4, 5];
                if (i & 1) a.f = 42;
                total += sumArr(a);
            }
            return total;
        }
        let total = buildAndSum(650);

        // Negative control: Array.prototype indexed setter must NOT fire for array literals.
        let protoSets = 0;
        Object.defineProperty(Array.prototype, 2, {
            set(v) { protoSets += v; },
            configurable: true
        });
        let litTotal = buildAndSum(4);
        delete Array.prototype[2];

        // Typed-buffer mutation / view-kind change fallback.
        function sumView(v) {
            let s = 0;
            for (let i = 0; i < v.length; i++) {
                v[i] = (v[i] + 1) | 0;
                s += v[i];
            }
            return s;
        }
        let u8 = new Uint8Array([1, 2, 3, 4]);
        let i16 = new Int16Array([10, 20, 30, 40]);
        let typedSum = 0;
        for (let i = 0; i < 60; i++) {
            typedSum += sumView(u8);
            if (i === 40) typedSum += sumView(i16);
        }

        print(total, protoSets, litTotal, typedSum);
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 5_000_000);
    assert_eq!(out, "9750 0 60 8024\n");
    assert!(
        stats.array_index_hits >= 500
            && stats.array_native.gets >= 500
            && stats.typed_native.loads > 0
            && stats.typed_native.stores > 0,
        "expected guarded dense PutByValDirect, native array reads, and typed windows: {stats:?}"
    );
}

#[test]
fn vm_helper_thrash_retires_outer_loop_while_keeping_polymorphic_array_callee_native_and_auto_backoff_bounded()
 {
    let source = r#"
        let effects = 0;
        function foo(a) {
            var result = a[0];
            if (result) result += a[1];
            if (result) result += a[2];
            if (result) result += a[3];
            if (result) result += a[4];
            return result;
        }
        var total = 0;
        for (var i = 0; i < 2000; ++i) {
            effects += 1;
            var array = [1, 2, 3, 4, 5];
            if (i & 1) array.f = 42;
            total += foo(array);
        }
        print(total, effects);
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 20_000_000);
    assert_eq!(out, "30000 2000\n");
    assert!(
        stats.jettisons >= 1 && stats.native_property_handoffs < 4000,
        "expected thrashing outer loop to jettison/retire early: {stats:?}"
    );
    assert!(
        stats.array_native.gets >= 5000,
        "expected polymorphic dense-array callee foo() to stay native: {stats:?}"
    );

    // Verify AutoTier falls back immediately to Baseline on non-scalar FTL refusal
    // and keeps promotion attempts bounded via exponential/permanent backoff.
    let script = compile(source);
    let mut auto = AutoTier::new(&script);
    let mut auto_out = String::new();
    auto.execute_value_with_output_result(20_000_000, |args| {
        append_print(&mut auto_out, args);
        Ok(())
    })
    .unwrap();
    assert_eq!(auto_out, "30000 2000\n");
    let astats = auto.stats();
    assert!(
        astats.baseline_entries >= 1000 && astats.promotion_attempts <= 16,
        "expected bounded FTL retries and continuous Baseline execution: {astats:?}"
    );
}

#[test]
fn mixed_array_and_typed_array_avoids_invalidation_storm_and_stays_native() {
    // Reproducer from round3/10-probe/poly_typed_and_array.js: alternating dense Array,
    // Uint8Array, and Int16Array at one polymorphic leaf must stay native via ArrayPlan +
    // TypedPlan instead of mutually backing off and triggering 1,801 typed_invalidations.
    let source = r#"
        function sum4(a) { return a[0] + a[1] + a[2] + a[3]; }
        var arr = [1, 2, 3, 4];
        var u8 = new Uint8Array([1, 2, 3, 4]);
        var i16 = new Int16Array([10, 20, 30, 40]);
        var total = 0;
        for (var i = 0; i < 1500; ++i) {
            var m = i % 3;
            total += sum4(m === 0 ? arr : (m === 1 ? u8 : i16));
        }
        print(total);
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 20_000_000);
    assert_eq!(out, "60000\n");
    assert!(
        stats.typed_invalidations <= 16,
        "expected bounded/zero typed_invalidations instead of storm: {stats:?}"
    );
    assert!(
        stats.array_native.gets >= 1500 && stats.typed_native.loads >= 3000,
        "expected both dense array and typed windows to stay native: {stats:?}"
    );
    assert!(
        stats.direct_call_chain_returns >= 900 && stats.direct_call_chain_deopts <= 16,
        "expected chained calls to return natively without property deopt storm: {stats:?}"
    );
    assert!(
        stats.native_property_handoffs <= 40,
        "expected minimal property handoffs on mixed Array + TypedArray: {stats:?}"
    );

    // Host-site mixed resizable TypedArray + non-view object (cannot be windowed by TypedPlan
    // or admitted by ArrayPlan): TypedSiteCache must cap invalidations and transition cleanly
    // to megamorphic instead of invalidating on every iteration.
    let host_mixed = r#"
        function read2(a) { return a[0] + a[1]; }
        let rab = new ArrayBuffer(16, { maxByteLength: 32 });
        let u8 = new Uint8Array(rab, 0, 4);
        u8[0] = 3; u8[1] = 4;
        let obj = { 0: 10, 1: 20 };
        let sum = 0;
        for (let i = 0; i < 600; i++) {
            sum += read2((i & 1) === 0 ? u8 : obj);
        }
        print(sum);
    "#;
    let (hout, hstats, _, _) = assert_modes_match(host_mixed, 10_000_000);
    assert_eq!(hout, "11100\n");
    assert!(
        hstats.typed_megamorphic_sites >= 2,
        "expected host typed sites to go megamorphic on repeated NotView mix: {hstats:?}"
    );
    assert!(
        hstats.typed_invalidations <= 16,
        "expected host typed invalidations strictly bounded (was linear in loop count): {hstats:?}"
    );
}

#[test]
fn mixed_array_and_typed_array_preserves_mutations_detach_exceptions_and_exact_budget() {
    // Verify mutations (array writes + typed writes), detach/resize invalidation, prototype
    // getter side effects, and exceptions across mixed dense Array + TypedArray + holey/accessor
    // calls produce identical results and side effects across interpreter, Baseline, and AutoTier.
    let source = r#"
        let log = "";
        function touch(a, idx, delta) {
            let v = a[idx];
            a[idx] = v + delta;
            return a[idx];
        }
        let arr = [1, 2, 3, 4];
        let u8 = new Uint8Array([10, 20, 30, 40]);
        let rab = new ArrayBuffer(8, { maxByteLength: 16 });
        let r16 = new Int16Array(rab);
        r16[0] = 5; r16[1] = 6; r16[2] = 7; r16[3] = 8;

        let total = 0;
        for (let i = 0; i < 180; i++) {
            let m = i % 3;
            let recv = m === 0 ? arr : (m === 1 ? u8 : r16);
            total += touch(recv, i & 3, 1);
        }

        // Resize resizable buffer smaller, then larger, and detach a fixed buffer mid-stream.
        rab.resize(4);
        let shrunk = touch(r16, 2, 1);
        rab.resize(12);
        let grown = touch(r16, 4, 9);

        let doomed = new Uint8Array([7, 8, 9, 10]);
        let beforeDetach = touch(doomed, 1, 2);
        doomed.buffer.transfer();
        let afterDetach = touch(doomed, 1, 2);

        // Holey array with prototype getter and throwing getter.
        let holey = [1, , 3, 4];
        Object.defineProperty(Array.prototype, 1, {
            get() { log += "proto-get,"; return 50; },
            set(v) { log += "proto-set:" + v + ","; },
            configurable: true
        });
        let holeyRes = touch(holey, 1, 5);
        delete Array.prototype[1];

        let throwing = {
            get 0() { log += "boom-get,"; throw new RangeError("mixed-boom"); }
        };
        let caught = "none";
        try {
            touch(throwing, 0, 1);
        } catch (e) {
            caught = e.name + ":" + e.message;
        } finally {
            log += "finally";
        }

        // Continue with healthy dense array + typed array after exception.
        let afterArr = touch(arr, 0, 2);
        let afterU8 = touch(u8, 0, 2);
        print(
            total,
            arr.join(","),
            Array.from(u8).join(","),
            shrunk,
            grown,
            beforeDetach,
            afterDetach,
            holeyRes,
            caught,
            afterArr,
            afterU8,
            log
        );
    "#;
    let (out, stats, _, _) = assert_modes_match(source, 5_000_000);
    assert_eq!(
        out,
        "3480 18,17,18,19 27,35,45,55 undefined 9 10 undefined 50 RangeError:mixed-boom 18 27 proto-get,proto-set:55,proto-get,boom-get,finally\n"
    );
    assert!(
        stats.array_native.stores > 0
            && stats.typed_native.stores > 0
            && stats.abrupt_completions >= 1,
        "expected native array + typed stores and exception unwinding: {stats:?}"
    );

    // Exact instruction budget sweep on mixed Array + TypedArray + resizable TypedArray.
    let budget_source = r#"
        function sum4(a) { return a[0] + a[1] + a[2] + a[3]; }
        let arr = [1, 2, 3, 4];
        let u8 = new Uint8Array([2, 3, 4, 5]);
        let rab = new ArrayBuffer(8, { maxByteLength: 16 });
        let r8 = new Uint8Array(rab, 0, 4);
        r8[0] = 3; r8[1] = 4; r8[2] = 5; r8[3] = 6;
        let total = 0;
        for (let i = 0; i < 120; i++) {
            let m = i % 3;
            total += sum4(m === 0 ? arr : (m === 1 ? u8 : r8));
        }
        total;
    "#;
    let script = compile(budget_source);
    let mut lo = 0usize;
    let mut hi = 200_000usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if script.execute_value(mid).is_ok() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let min_budget = lo;
    assert!(min_budget > 500 && min_budget < 200_000);

    let mut baseline = BaselineTier::new(&script);
    let mut auto = AutoTier::new(&script);
    let expected_ok = script.execute_value(min_budget).unwrap();
    assert_eq!(baseline.execute_value(min_budget).unwrap(), expected_ok);
    assert_eq!(auto.execute_value(min_budget).unwrap(), expected_ok);
    assert!(
        baseline.stats().typed_invalidations <= 16,
        "{:?}",
        baseline.stats()
    );

    let mut budgets: Vec<usize> = (min_budget.saturating_sub(30)..=min_budget + 2).collect();
    budgets.extend([min_budget / 3, min_budget / 2, (min_budget * 2) / 3]);
    for budget in budgets {
        let interp = script.execute_value(budget);
        let b = baseline.execute_value(budget);
        let a = auto.execute_value(budget);
        assert_eq!(
            format!("{b:?}"),
            format!("{interp:?}"),
            "baseline budget mismatch at {budget} (min={min_budget})"
        );
        assert_eq!(
            format!("{a:?}"),
            format!("{interp:?}"),
            "auto budget mismatch at {budget} (min={min_budget})"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn paired_native_jsc_polymorphic_and_mutable_property_matrix() {
    let native_jsc = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    let cases = [
        r#"
            function bump(o, n) {
                let s = 0;
                for (let i = 0; i < n; i++) { o.a = (o.a + 1) | 0; s = (s + o.a) | 0; }
                return s;
            }
            let o = { a: 3 };
            print(bump(o, 600), o.a);
        "#,
        r#"
            function sumPair(o) { return o.a + o.b; }
            let shapes = [{ a: 1, b: 2 }, { b: 5, a: 3, c: 9 }, { d: 0, a: 7, b: 11 }];
            let total = 0;
            for (let i = 0; i < 300; i++) total += sumPair(shapes[i % 3]);
            print(total);
        "#,
        r#"
            function foo(a) {
                var r = a[0]; if (r) r += a[1]; if (r) r += a[2]; if (r) r += a[3]; if (r) r += a[4]; return r;
            }
            var r = 0;
            for (var i = 0; i < 650; ++i) {
                var a = [1, 2, 3, 4, 5];
                if (i & 1) a.f = 42;
                r += foo(a);
            }
            print(r);
        "#,
        r#"
            function sum4(a) { return a[0] + a[1] + a[2] + a[3]; }
            var arr = [1, 2, 3, 4];
            var u8 = new Uint8Array([1, 2, 3, 4]);
            var i16 = new Int16Array([10, 20, 30, 40]);
            var total = 0;
            for (var i = 0; i < 1500; ++i) {
                var m = i % 3;
                total += sum4(m === 0 ? arr : (m === 1 ? u8 : i16));
            }
            print(total);
        "#,
    ];
    for source in cases {
        let native = Command::new(&native_jsc)
            .args(["-e", source])
            .output()
            .expect("run NATIVE_JSC");
        assert!(native.status.success(), "{native:?}");
        let native_out = String::from_utf8(native.stdout).unwrap();
        let (rust_out, _, _, _) = assert_modes_match(source, 5_000_000);
        assert_eq!(rust_out, native_out, "mismatch against NATIVE_JSC");
    }
}
