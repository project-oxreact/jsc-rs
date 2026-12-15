// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 differential tier-execution, guard-exit, and regression tests.
//!
//! Captures hot workloads across all five execution modes (Interpreter,
//! Baseline, DFG, FTL, Auto) with explicit path-execution assertions so silent
//! fallbacks cannot count as parity, verifies guarded exits record side effects
//! exactly once, and pairs every case against the pinned `NATIVE_JSC` binary.

#![cfg(all(
    feature = "baseline-jit",
    feature = "dfg-tier",
    target_os = "linux",
    target_arch = "x86_64"
))]

use jsc_rs::auto_tier::{AutoPolicy, AutoStats, AutoTier};
use jsc_rs::baseline::{BaselineStats, BaselineTier};
use jsc_rs::compiler::{self, Script};
use jsc_rs::dfg::{
    ArithMode, DfgStats, DfgTier, Edge, EvalOutcome, EvalValue, ExitKind, IrOp,
    SpeculationGuardKind, UseKind, build_osr_exit_descriptors, build_ssa_graph, evaluate_ssa_graph,
    validate_ssa_graph,
};
use jsc_rs::ftl::{FtlTier, Stats as FtlStats};
use jsc_rs::interpreter::{self, RuntimeValue};
use std::process::Command;

fn compile(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compiler::compile(&units).expect("compile test script")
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

fn run_dfg(
    source: &str,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String, DfgStats) {
    let script = compile(source);
    let mut tier = DfgTier::new(&script);
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    (res, out, tier.stats().clone())
}

fn run_ftl(
    source: &str,
    budget: usize,
) -> (Result<RuntimeValue, interpreter::Error>, String, FtlStats) {
    let script = compile(source);
    let mut tier = FtlTier::new(&script);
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

struct FiveModeRun {
    output: String,
    baseline: BaselineStats,
    dfg: DfgStats,
    ftl: FtlStats,
    auto: AutoStats,
}

fn run_five_modes(source: &str, budget: usize) -> FiveModeRun {
    let (ir, io) = run_interpreter(source, budget);
    let (br, bo, bs) = run_baseline(source, budget);
    let (dr, do_, ds) = run_dfg(source, budget);
    let (fr, fo, fs) = run_ftl(source, budget);
    let (ar, ao, as_) = run_auto(source, AutoPolicy::default(), budget);

    assert!(
        same_completion(&ir, &br),
        "baseline completion mismatch: {br:?} vs {ir:?}"
    );
    assert!(
        same_completion(&ir, &dr),
        "dfg completion mismatch: {dr:?} vs {ir:?}"
    );
    assert!(
        same_completion(&ir, &fr),
        "ftl completion mismatch: {fr:?} vs {ir:?}"
    );
    assert!(
        same_completion(&ir, &ar),
        "auto completion mismatch: {ar:?} vs {ir:?}"
    );

    assert_eq!(bo, io, "baseline stdout mismatch");
    assert_eq!(do_, io, "dfg stdout mismatch");
    assert_eq!(fo, io, "ftl stdout mismatch");
    assert_eq!(ao, io, "auto stdout mismatch");

    FiveModeRun {
        output: io,
        baseline: bs,
        dfg: ds,
        ftl: fs,
        auto: as_,
    }
}

const HOT_FIVE_MODE: &str = r#"
    function sum(n, step) {
        var i = 0;
        var s = 0;
        while (i < n) {
            s = s + step;
            i = i + 1;
        }
        return s;
    }
    var acc = 0;
    for (var k = 0; k < 200; k = k + 1) {
        acc = sum(4, 3);
    }
    var overflowed = sum(3, 2147483647);
    print(acc, overflowed);
"#;

const NEGATIVE_ZERO_GUARD: &str = r#"
    var effects = 0;
    function mul(a, b) { return a * b; }
    function neg(a) { return -a; }
    for (var i = 1; i <= 150; i = i + 1) {
        effects = effects + 1;
        mul(i, 2);
        neg(i);
    }
    effects = effects + 1;
    var r0 = mul(0, -1);
    var r1 = neg(0);
    print(effects, 1 / r0, 1 / r1);
"#;

const NAN_GUARD: &str = r#"
    var effects = 0;
    function classify(a, b) {
        var r = 0;
        if (a < b) r = r + 1;
        if (a <= b) r = r + 2;
        if (a > b) r = r + 4;
        if (a >= b) r = r + 8;
        if (a === b) r = r + 16;
        if (a !== b) r = r + 32;
        return r;
    }
    for (var i = 0; i < 150; i = i + 1) {
        effects = effects + 1;
        classify(i, 50);
    }
    effects = effects + 1;
    var r1 = classify(0 / 0, 1);
    effects = effects + 1;
    var r2 = classify(0 / 0, 0 / 0);
    effects = effects + 1;
    var r3 = classify(-0, 0);
    print(effects, r1, r2, r3);
"#;

const OVERFLOW_GUARD: &str = r#"
    var effects = 0;
    function add(a, b) { return a + b; }
    function sub(a, b) { return a - b; }
    function mul(a, b) { return a * b; }
    function div(a, b) { return a / b; }
    function ushr(a) { return a >>> 0; }
    for (var i = 1; i <= 150; i = i + 1) {
        add(i, 1);
        sub(i, 1);
        mul(i, 2);
        div(i * 2, 2);
        ushr(i);
    }
    effects = effects + 1;
    print(
        effects,
        add(2147483647, 1),
        sub(-2147483648, 1),
        mul(65536, 65536),
        div(-2147483648, -1),
        ushr(-1)
    );
"#;

const STRUCTURE_AND_VALUEOF_GUARD: &str = r#"
    var effects = 0;
    var getterCalls = 0;
    var valueOfCalls = 0;
    function readAndAdd(o, x) {
        effects = effects + 1;
        return o.x + x;
    }
    var plain = { x: 10 };
    for (var i = 0; i < 150; i = i + 1) {
        readAndAdd(plain, i);
    }
    var accessor = {};
    Object.defineProperty(accessor, "x", {
        get: function() {
            getterCalls = getterCalls + 1;
            return 41;
        }
    });
    var coercer = {
        valueOf: function() {
            valueOfCalls = valueOfCalls + 1;
            return 99;
        }
    };
    var r1 = readAndAdd(accessor, 1);
    var r2 = readAndAdd(plain, coercer);
    print(effects, getterCalls, valueOfCalls, r1, r2);
"#;

const EXCEPTION_GUARD: &str = r#"
    var effects = 0;
    function work(o, a) {
        effects = effects + 1;
        var base = a + 1;
        return base + o.y;
    }
    var ok = { y: 2 };
    for (var i = 0; i < 150; i = i + 1) {
        work(ok, i);
    }
    var bad = {};
    Object.defineProperty(bad, "y", {
        get: function() {
            effects = effects + 10;
            throw new TypeError("guard-boom");
        }
    });
    var caught = "none";
    try {
        work(bad, 5);
    } catch (e) {
        caught = e.name + ":" + e.message;
    } finally {
        effects = effects + 100;
    }
    print(effects, caught);
"#;

const DFG_OSR_PHI_ALIAS: &str = r#"
    function f(a, n) {
        var x = a;
        var j = 0;
        while (j < 2) {
            x = x + 1;
            j = j + 1;
        }
        var y = x;
        x = x + 1000;
        var i = 0;
        while (i < n) {
            x = x + y;
            i = i + 1;
        }
        return x;
    }
    print(f(2, 5000));
"#;

const DFG_OSR_BRANCH_PHI_ALIAS: &str = r#"
    function f(a, n) {
        var x = 0;
        if (a > 0) {
            x = a + 1;
        } else {
            x = a + 2;
        }
        var y = x;
        x = 1000;
        var i = 0;
        while (i < n) {
            x = x + y;
            i = i + 1;
        }
        return x;
    }
    print(f(2, 5000));
"#;

const DFG_OSR_BRANCH_PHI_ALIAS_EXIT: &str = r#"
    function f(a, n, step) {
        var x = 0;
        if (a > 0) {
            x = a + 1;
        } else {
            x = a + 2;
        }
        var y = x;
        x = 1000;
        var i = 0;
        while (i < n) {
            x = x + step;
            i = i + 1;
        }
        return x + y;
    }
    print(f(2, 5000, 1000000));
"#;

const DFG_CONVERSIONS: &str = r#"
    function toNum(s) { return s - 0; }
    function toStr(a, b) { return a + b; }
    for (var i = 0; i < 200; i = i + 1) {
        toNum(i);
        toStr("k", i);
    }
    print(toNum("inf"), toNum("-inf"), toNum("infinity"), toNum("0x10"), toNum("0b101"), toNum("0o10"));
    print(toStr("", 1e21), toStr("", 1e-7));
"#;

const DFG_LONE_SURROGATE: &str = r#"
    function join(a, b) { return a + b; }
    for (var i = 0; i < 200; i = i + 1) {
        join("a", "b");
    }
    var s = join("\uD800", "z");
    print(s.charCodeAt(0), s.charCodeAt(1), s.length);
"#;

const AUTO_MATH_SCOPE: &str = r#"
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
    for (let k = 0; k < 25; k++) {
        total = (total + hot(40)) | 0;
    }
    print(total);
"#;

const AUTO_GUARD_DEMOTION: &str = r#"
    var effects = 0;
    function add(a, b) { return a + b; }
    var last = 0;
    for (var i = 0; i < 80; i = i + 1) {
        effects = effects + 1;
        last = add(i, 1);
    }
    var coercer = {
        valueOf: function() {
            effects = effects + 10;
            return 7;
        }
    };
    var coerced = add(5, coercer);
    var mixed = add(5, "x");
    print(effects, last, coerced, mixed);
"#;

const SHAPE_AND_DENSE_INDEX_MIXED_KEYS: &str = r#"
    function sumPair(o) { return o.a + o.b; }
    function bumpField(o, n) {
        let s = 0;
        for (let i = 0; i < n; i++) { o.x = (o.x + 1) | 0; s = (s + o.x) | 0; }
        return s;
    }
    function denseOps(a) {
        let s = a[0] + a[1] + a.length;
        a[0] = (a[0] + 1) | 0;
        a.push(7);
        s += a.pop();
        return s;
    }
    function getMix(a, k) { return a[k]; }
    function putMix(a, k, v) { a[k] = v; return a[k]; }

    let shapes = [{ a: 1, b: 2 }, { b: 5, a: 3, c: 9 }, { d: 0, a: 7, b: 11 }];
    let pSum = 0;
    for (let i = 0; i < 180; i++) pSum += sumPair(shapes[i % 3]);

    let cellObj = { x: 2 };
    let cSum = bumpField(cellObj, 600);

    let dArr = [1, 2, 3, 4];
    let dSum = 0;
    for (let i = 0; i < 80; i++) dSum += denseOps(dArr);

    let arr = [10, 20, 30, 40];
    let u8 = new Uint8Array([1, 2, 3, 4]);
    let i16 = new Int16Array([5, 6, 7, 8]);
    let numKeys = [0, 1, 2, 4, -1, -0];
    let nSum = 0;
    for (let i = 0; i < 240; i++) {
        let recv = (i % 3 === 0) ? arr : ((i % 3 === 1) ? u8 : i16);
        let r = getMix(recv, numKeys[i % numKeys.length]);
        if (r !== undefined) nSum += r;
    }
    let strKeys = ["-0", "0", "2", "4", "01", "-1", "1.5", "NaN", "Infinity"];
    let sSum = 0;
    for (let i = 0; i < 180; i++) {
        let recv = (i & 1) === 0 ? arr : u8;
        let r = putMix(recv, strKeys[i % strKeys.length], 9);
        if (r !== undefined) sSum += r;
    }
    print(pSum, cSum, cellObj.x, dSum, dArr[0], nSum, sSum, u8[0], u8[2], arr[0], arr[2]);
"#;

const PROTOTYPE_INVALIDATION_TYPED_PROXY_ACCESSOR: &str = r#"
    let log = "";
    function readX(o) { return o.x; }
    function touchIdx(a, k, v) { let old = a[k]; a[k] = v; return old; }

    let proto = { x: 10 };
    let child = Object.create(proto);
    let acc = 0;
    for (let i = 0; i < 50; i++) acc += readX(child);
    proto.x = 20;
    acc += readX(child);
    Object.setPrototypeOf(child, { x: 30 });
    acc += readX(child);
    Object.defineProperty(child, "x", { get() { log += "gx,"; return 40; }, configurable: true });
    acc += readX(child);

    let rab = new ArrayBuffer(8, { maxByteLength: 16 });
    let r8 = new Uint8Array(rab);
    r8[0] = 1; r8[1] = 2; r8[2] = 3; r8[3] = 4;
    let sab = new SharedArrayBuffer(16, { maxByteLength: 32 });
    let s32 = new Int32Array(sab);
    s32[0] = 5;
    Atomics.add(s32, 0, 7);
    sab.grow(32);

    let tSum = 0;
    for (let i = 0; i < 60; i++) {
        tSum += touchIdx((i & 1) === 0 ? r8 : s32, 0, (i & 7) + 1);
    }
    rab.resize(2);
    let oobAfterShrink = touchIdx(r8, 3, 9);
    rab.resize(12);
    let afterGrow = touchIdx(r8, 5, 11);

    let doomed = new Uint8Array([3, 4, 5, 6]);
    touchIdx(doomed, 1, 9);
    doomed.buffer.transfer();
    let afterDetach = touchIdx(doomed, 1, 8);

    let proxyTypes = "";
    let pTarget = [10, 20, 30];
    let proxy = new Proxy(pTarget, {
        get(t, k) { proxyTypes += typeof k + ":" + String(k) + ","; return t[k]; },
        set(t, k, v) { t[k] = v; return true; }
    });
    let pr1 = touchIdx(proxy, -0, 99);
    let pr2 = touchIdx(proxy, 1, 88);

    let rev = Proxy.revocable({ x: 1 }, {});
    rev.revoke();
    let revErr = "";
    try { readX(rev.proxy); } catch (e) { revErr = e.name; }

    Object.defineProperty(Uint8Array.prototype, "-0", { get() { log += "bad-ta,"; return 999; }, configurable: true });
    Object.defineProperty(Array.prototype, "-0", { get() { log += "arr-nz,"; return 77; }, configurable: true });
    let taNz = r8["-0"];
    let arrNz = [1, 2]["-0"];
    delete Uint8Array.prototype["-0"];
    delete Array.prototype["-0"];

    print(acc, tSum, oobAfterShrink, afterGrow, afterDetach, pr1, pr2, pTarget[0], pTarget[1], revErr, taNz, arrNz, proxyTypes, log);
"#;

const EXIT_EFFECTS_AND_ROOTS_RECONSTRUCTION: &str = r#"
    let clog = "";
    function mutateAndExit(o, a, u, cb) {
        o.n = (o.n + 3) | 0;
        a[0] = (a[0] + 4) | 0;
        u[0] = (u[0] + 5) & 255;
        let res = cb(o, a, u);
        return o.n + a[0] + u[0] + res;
    }
    function noop(o, a, u) { return 1; }
    let mo = { n: 1 }, ma = [2, 3, 4], mu = new Uint8Array([3, 4, 5]);
    let msum = 0;
    for (let i = 0; i < 60; i++) msum += mutateAndExit(mo, ma, mu, noop);
    let seenInCb = "";
    let cErr = "";
    try {
        mutateAndExit(mo, ma, mu, function(o, a, u) {
            seenInCb = o.n + ":" + a[0] + ":" + u[0];
            if (typeof fullGC === "function") fullGC();
            clog += "throw,";
            throw new RangeError("exit-reconstruct");
        });
    } catch (e) {
        cErr = e.name + ":" + e.message;
    }
    print(msum, seenInCb, mo.n, ma[0], mu[0], cErr, clog);
"#;

#[test]
fn hot_case_captured_in_five_modes_with_separated_counters() {
    let run = run_five_modes(HOT_FIVE_MODE, 1_000_000);
    assert_eq!(run.output, "12 6442450941\n");

    // Verify each tier actually executed its intended path (no silent fallback).
    assert!(
        run.baseline.compiled_blocks > 0 && run.baseline.native_entries > 0,
        "baseline did not execute natively: {:?}",
        run.baseline
    );
    assert!(
        run.dfg.compiled_blocks > 0
            && run.dfg.graph_entries > 0
            && run.dfg.osr_exits > 0
            && run.dfg.recompiles > 0,
        "dfg did not execute and exit/recompile: {:?}",
        run.dfg
    );
    assert!(
        run.ftl.compiled > 0
            && run.ftl.machine_entries > 0
            && run.ftl.exits > 0
            && run.ftl.errors == 0,
        "ftl did not execute natively and take exit: {:?}",
        run.ftl
    );
    assert!(
        run.auto.baseline_entries > 0
            && run.auto.promotions > 0
            && run.auto.ftl_entries > 0
            && run.auto.ftl_slow_exits > 0,
        "auto did not promote and exit cleanly: {:?}",
        run.auto
    );
}

#[test]
fn differential_guarded_exits_record_side_effects_exactly_once() {
    // 1. Negative zero guard exit (`0 * -1` and `-0`) with side-effect counter.
    let neg = run_five_modes(NEGATIVE_ZERO_GUARD, 1_000_000);
    assert_eq!(neg.output, "151 -Infinity -Infinity\n");
    assert!(neg.baseline.native_entries > 0, "{:?}", neg.baseline);
    assert!(
        neg.dfg.graph_entries > 0
            && neg.dfg.osr_exits >= 1
            && neg.dfg.recompiles >= 1
            && matches!(neg.dfg.last_exit, Some((_, ExitKind::NegativeZero, _))),
        "{:?}",
        neg.dfg
    );
    assert!(
        neg.ftl.machine_entries > 0 && neg.ftl.exits >= 2,
        "{:?}",
        neg.ftl
    );
    assert!(
        neg.auto.promotions >= 2 && neg.auto.ftl_slow_exits >= 2,
        "{:?}",
        neg.auto
    );

    // 2. NaN unordered comparisons and signed-zero equality.
    let nan = run_five_modes(NAN_GUARD, 1_000_000);
    assert_eq!(nan.output, "153 32 32 26\n");
    assert!(nan.baseline.native_entries > 0, "{:?}", nan.baseline);
    assert!(nan.dfg.graph_entries > 0, "{:?}", nan.dfg);
    assert!(nan.ftl.machine_entries > 0, "{:?}", nan.ftl);
    assert!(
        nan.auto.promotions > 0 && nan.auto.ftl_entries > 0,
        "{:?}",
        nan.auto
    );

    // 3. Int32 overflow across add, sub, mul, div, and unsigned shift.
    let ovf = run_five_modes(OVERFLOW_GUARD, 1_000_000);
    assert_eq!(
        ovf.output,
        "1 2147483648 -2147483649 4294967296 2147483648 4294967295\n"
    );
    assert!(ovf.baseline.native_entries > 0, "{:?}", ovf.baseline);
    assert!(
        ovf.dfg.graph_entries > 0 && ovf.dfg.osr_exits >= 5,
        "{:?}",
        ovf.dfg
    );
    assert!(
        ovf.ftl.machine_entries > 0 && ovf.ftl.exits >= 5,
        "{:?}",
        ovf.ftl
    );
    assert!(
        ovf.auto.promotions >= 5 && ovf.auto.ftl_slow_exits >= 5,
        "{:?}",
        ovf.auto
    );

    // 4. Structure / getter change and valueOf coercion execute hooks once.
    let prop = run_five_modes(STRUCTURE_AND_VALUEOF_GUARD, 1_000_000);
    assert_eq!(prop.output, "152 1 1 42 109\n");
    assert!(
        prop.baseline.native_entries > 0
            && prop.baseline.property_cache_hits > 0
            && prop.baseline.slow_exits > 0,
        "{:?}",
        prop.baseline
    );
    assert!(prop.auto.baseline_entries > 0, "{:?}", prop.auto);

    // 5. Exception exit from getter unwinds into catch/finally with exact effects.
    let exc = run_five_modes(EXCEPTION_GUARD, 1_000_000);
    assert_eq!(exc.output, "261 TypeError:guard-boom\n");
    assert!(
        exc.baseline.native_entries > 0 && exc.baseline.abrupt_completions > 0,
        "{:?}",
        exc.baseline
    );
    assert!(exc.auto.baseline_entries > 0, "{:?}", exc.auto);
}

#[test]
fn budget_exit_boundaries_match_interpreter_across_all_five_modes() {
    let source = r#"
        function sum(n, step) {
            var i = 0;
            var s = 0;
            while (i < n) {
                s = s + step;
                i = i + 1;
            }
            return s;
        }
        var acc = 0;
        for (var k = 0; k < 80; k = k + 1) {
            acc = sum(3, 2);
        }
        sum(3, 2147483647) + acc;
    "#;
    let reference = compile(source);
    let mut lo = 0usize;
    let mut hi = 40_000usize;
    for _ in 0..16 {
        let mid = (lo + hi) / 2;
        match reference.execute_interpreted_value(mid) {
            Err(interpreter::Error::BudgetExceeded(_)) => lo = mid,
            Ok(_) => hi = mid,
            other => panic!("unexpected interpreter result at budget {mid}: {other:?}"),
        }
    }
    assert!(hi > 16 && hi < 40_000, "unexpected boundary {hi}");

    let baseline_script = compile(source);
    let mut baseline = BaselineTier::new(&baseline_script);
    let dfg_script = compile(source);
    let mut dfg = DfgTier::new(&dfg_script);
    let ftl_script = compile(source);
    let mut ftl = FtlTier::new(&ftl_script);
    let auto_script = compile(source);
    let mut auto = AutoTier::with_policy(
        &auto_script,
        AutoPolicy {
            min_entries: 1,
            min_returns: 1,
            stable_entries: 0,
            ..AutoPolicy::default()
        },
    );

    // Warm each tier once so compiled code is active during the boundary sweep.
    let expected_ok = reference.execute_interpreted_value(hi).unwrap();
    assert_eq!(baseline.execute_value(hi).unwrap(), expected_ok);
    assert_eq!(dfg.execute_value(hi).unwrap(), expected_ok);
    assert_eq!(ftl.execute_value(hi).unwrap(), expected_ok);
    assert_eq!(auto.execute_value(hi).unwrap(), expected_ok);

    for budget in hi - 6..=hi {
        let exp = reference.execute_interpreted_value(budget);
        let b = baseline.execute_value(budget);
        let d = dfg.execute_value(budget);
        let f = ftl.execute_value(budget);
        let a = auto.execute_value(budget);
        assert!(
            same_completion(&exp, &b),
            "baseline mismatch at {budget}: {b:?} vs {exp:?}"
        );
        assert!(
            same_completion(&exp, &d),
            "dfg mismatch at {budget}: {d:?} vs {exp:?}"
        );
        assert!(
            same_completion(&exp, &f),
            "ftl mismatch at {budget}: {f:?} vs {exp:?}"
        );
        assert!(
            same_completion(&exp, &a),
            "auto mismatch at {budget}: {a:?} vs {exp:?}"
        );
    }

    assert!(baseline.stats().budget_exits > 0, "{:?}", baseline.stats());
    assert!(dfg.stats().budget_exits > 0, "{:?}", dfg.stats());
    assert!(ftl.stats().budget_exits > 0, "{:?}", ftl.stats());
    assert!(auto.stats().ftl_budget_exits > 0, "{:?}", auto.stats());
}

#[test]
fn dfg_loop_osr_preserves_overwritten_phi_aliases_on_return_and_exit() {
    let r1 = run_five_modes(DFG_OSR_PHI_ALIAS, 1_000_000);
    assert_eq!(r1.output, "21004\n");
    assert!(
        r1.dfg.graph_osr_entries > 0 && r1.dfg.graph_returns > 0,
        "expected DFG Loop OSR return: {:?}",
        r1.dfg
    );

    let r2 = run_five_modes(DFG_OSR_BRANCH_PHI_ALIAS, 1_000_000);
    assert_eq!(r2.output, "16000\n");
    assert!(
        r2.dfg.graph_osr_entries > 0 && r2.dfg.graph_returns > 0,
        "expected DFG Loop OSR return: {:?}",
        r2.dfg
    );

    let r3 = run_five_modes(DFG_OSR_BRANCH_PHI_ALIAS_EXIT, 1_000_000);
    assert_eq!(r3.output, "5000001003\n");
    assert!(
        r3.dfg.graph_osr_entries > 0 && r3.dfg.osr_exits > 0 && r3.dfg.recompiles > 0,
        "expected DFG Loop OSR mid-loop exit and recompile: {:?}",
        r3.dfg
    );
}

#[test]
fn dfg_arith_mod_guard_exits_on_negative_zero_and_zero_divisor() {
    let script = compile("function m(a, b) { return a % b; } m(7, 3);");
    script.execute_value(10_000).unwrap();
    let block = script.function_block(0).unwrap();
    let mut graph = build_ssa_graph(&block).unwrap();

    let mod_nid = graph
        .nodes
        .iter()
        .find_map(|n| (n.alive && matches!(n.op, IrOp::ValueMod(_, _))).then_some(n.id))
        .expect("ValueMod node");
    let (l_node, r_node, mod_origin) = match graph.node(mod_nid).op {
        IrOp::ValueMod(l, r) => (l.node, r.node, graph.node(mod_nid).origin.for_exit),
        _ => unreachable!(),
    };
    {
        let node = graph.node_mut(mod_nid);
        node.op = IrOp::ArithMod(
            Edge::new(l_node, UseKind::Int32),
            Edge::new(r_node, UseKind::Int32),
        );
        node.arith_mode = ArithMode::CheckOverflowAndNegativeZero;
    }
    validate_ssa_graph(&graph).unwrap();
    let table = build_osr_exit_descriptors(&graph).unwrap();

    // Ordinary positive remainder succeeds in Int32.
    let ok = evaluate_ssa_graph(
        &graph,
        Some(&table),
        &[EvalValue::Int32(7), EvalValue::Int32(3)],
        100,
    );
    assert_eq!(ok.outcome, EvalOutcome::Returned(EvalValue::Int32(1)));

    // `-4 % 2` produces `-0.0` and must exit with NegativeZero at the mod origin.
    let neg_zero = evaluate_ssa_graph(
        &graph,
        Some(&table),
        &[EvalValue::Int32(-4), EvalValue::Int32(2)],
        100,
    );
    match neg_zero.outcome {
        EvalOutcome::OsrExit(ev) => {
            assert_eq!(ev.exit_kind, ExitKind::NegativeZero);
            assert_eq!(ev.guard, SpeculationGuardKind::NegativeZero);
            assert_eq!(ev.origin.for_exit, mod_origin);
        }
        other => panic!("expected NegativeZero OsrExit for -4 % 2, got {other:?}"),
    }

    // `i32::MIN % -1` produces `-0.0` (must not trap on host idiv) and must exit with NegativeZero.
    let min_mod = evaluate_ssa_graph(
        &graph,
        Some(&table),
        &[EvalValue::Int32(i32::MIN), EvalValue::Int32(-1)],
        100,
    );
    match min_mod.outcome {
        EvalOutcome::OsrExit(ev) => {
            assert_eq!(ev.exit_kind, ExitKind::NegativeZero);
            assert_eq!(ev.guard, SpeculationGuardKind::NegativeZero);
        }
        other => panic!("expected NegativeZero OsrExit for i32::MIN % -1, got {other:?}"),
    }

    // `5 % 0` produces `NaN` and must exit with Overflow.
    let div_zero = evaluate_ssa_graph(
        &graph,
        Some(&table),
        &[EvalValue::Int32(5), EvalValue::Int32(0)],
        100,
    );
    match div_zero.outcome {
        EvalOutcome::OsrExit(ev) => {
            assert_eq!(ev.exit_kind, ExitKind::Overflow);
            assert_eq!(ev.guard, SpeculationGuardKind::Int32Overflow);
        }
        other => panic!("expected Overflow OsrExit for 5 % 0, got {other:?}"),
    }
}

#[test]
fn dfg_conversions_and_lone_surrogates_match_interpreter() {
    let conv = run_five_modes(DFG_CONVERSIONS, 1_000_000);
    assert_eq!(conv.output, "NaN NaN NaN 16 5 8\n1e+21 1e-7\n");
    assert!(
        conv.dfg.graph_entries > 0 && conv.dfg.osr_exits > 0,
        "expected DFG execution on conversions: {:?}",
        conv.dfg
    );

    let sur = run_five_modes(DFG_LONE_SURROGATE, 1_000_000);
    assert_eq!(sur.output, "55296 122 2\n");
    assert!(
        sur.dfg.graph_entries > 0 && sur.dfg.fallback_entries > 0,
        "expected DFG clean fallback on lone UTF-16 surrogate: {:?}",
        sur.dfg
    );
}

#[test]
fn auto_tier_preserves_math_scope_fast_path_and_counts_guard_demotions() {
    // 1. AutoTier forwards `math_global_scope_slots`, avoiding per-iteration scope handoffs.
    let (expected_res, expected_out) = run_interpreter(AUTO_MATH_SCOPE, 2_000_000);
    assert!(expected_res.is_ok());

    let script = compile(AUTO_MATH_SCOPE);
    let mut auto = AutoTier::new(&script);
    let mut out = String::new();
    let auto_res = auto.execute_value_with_output_result(2_000_000, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    assert!(same_completion(&expected_res, &auto_res));
    assert_eq!(out, expected_out);
    let hot_counters = auto
        .baseline_block_stats(Some(0))
        .expect("hot() ran on Baseline under AutoTier");
    assert!(
        hot_counters.entries + hot_counters.osr_entries > 0,
        "{hot_counters:?}"
    );
    assert!(
        hot_counters.scope_handoffs <= 2,
        "expected hoisted globalThis.Math scope reads under AutoTier, got {hot_counters:?}"
    );

    // 2. Post-promotion FTL argument guard failure increments `demotions` (not `promotion_failures`)
    //    and records side effects exactly once.
    let demote = run_five_modes(AUTO_GUARD_DEMOTION, 1_000_000);
    assert_eq!(demote.output, "90 80 12 5x\n");
    assert!(
        demote.auto.promotions >= 1
            && demote.auto.promotion_failures == 0
            && demote.auto.ftl_guards >= 1
            && demote.auto.demotions >= 1,
        "expected FTL promotion followed by guard demotion: {:?}",
        demote.auto
    );
}

#[test]
fn shape_guarded_property_and_dense_index_paths_stay_native() {
    let run = run_five_modes(SHAPE_AND_DENSE_INDEX_MIXED_KEYS, 5_000_000);
    assert_eq!(run.output, "1740 181500 602 4280 81 960 1080 9 9 9 9\n");
    assert!(
        run.baseline.property_cache_fast_hits > 0
            && run.baseline.property_cell_gets > 50
            && run.baseline.property_cell_stores > 50
            && run.baseline.property_cell_write_backs > 0,
        "expected shape-guarded polymorphic reads and coherent mutable property cells: {:?}",
        run.baseline
    );
    assert!(
        run.baseline.array_native.gets > 100
            && run.baseline.array_native.stores >= 40
            && run.baseline.array_native.pushes >= 40
            && run.baseline.array_native.pops >= 40
            && run.baseline.array_native.write_backs >= 40,
        "expected native dense-index array reads, writes, push, pop, and write-backs: {:?}",
        run.baseline
    );
    assert!(
        run.baseline.typed_native.loads > 100 && run.baseline.typed_invalidations <= 16,
        "expected native typed-array OOB/-0/element reads with bounded invalidations: {:?}",
        run.baseline
    );
    assert!(run.auto.baseline_entries > 0, "{:?}", run.auto);
}

#[test]
fn prototype_invalidation_typed_buffer_proxy_and_accessor_fallbacks() {
    let run = run_five_modes(PROTOTYPE_INVALIDATION_TYPED_PROXY_ACCESSOR, 5_000_000);
    assert_eq!(
        run.output,
        "590 268 undefined 0 undefined 10 20 99 88 TypeError undefined 77 string:0,string:1, gx,arr-nz,\n"
    );
    assert!(
        run.baseline.property_cache_hits > 0
            && run.baseline.property_cache_invalidations >= 1
            && run.baseline.abrupt_completions >= 1,
        "expected prototype/accessor invalidation and revoked-proxy exception: {:?}",
        run.baseline
    );
    assert!(
        run.baseline.typed_load_hits > 0
            && run.baseline.typed_store_hits > 0
            && run.baseline.typed_invalidations <= 16,
        "expected live resizable/shared typed-buffer hits and bounded invalidations: {:?}",
        run.baseline
    );
    assert!(run.auto.baseline_entries > 0, "{:?}", run.auto);
}

#[test]
fn exit_reconstruction_pending_effects_budget_and_roots() {
    // 1. Pending effects (mutable property cell, dense array store, typed window store) must be
    //    flushed before call/GC/throw exits and match across all five modes.
    let run = run_five_modes(EXIT_EFFECTS_AND_ROOTS_RECONSTRUCTION, 5_000_000);
    assert_eq!(
        run.output,
        "19820 184:246:52 184 246 52 RangeError:exit-reconstruct throw,\n"
    );
    assert!(
        run.baseline.property_cell_write_backs > 0
            && run.baseline.array_native.write_backs > 0
            && run.baseline.typed_native.write_backs > 0
            && run.baseline.abrupt_completions >= 1,
        "expected all three write-back paths plus abrupt exit: {:?}",
        run.baseline
    );

    // 2. Exact GC root tracking across handoff, resume, and collection on mixed frames.
    let gc_script = compile(EXIT_EFFECTS_AND_ROOTS_RECONSTRUCTION);
    let mut gc_tier = BaselineTier::new(&gc_script);
    let mut gc_out = String::new();
    gc_tier
        .execute_value_with_output_result(5_000_000, |args| {
            append_print(&mut gc_out, args);
            Ok(())
        })
        .unwrap();
    assert_eq!(gc_out, run.output);
    let roots = *gc_tier.root_stats();
    assert!(
        roots.mapped_handoffs > 0 && roots.mapped_resumes > 0 && roots.live_cell_slots > 0,
        "expected exact root map coverage across handoff/resume/GC: {roots:?}"
    );
    assert_eq!(roots.conservative_frames, 0, "{roots:?}");

    // 3. Exact instruction budget reconstruction across property cells, dense arrays, typed
    //    arrays, OOB/-0 keys, and side-effecting exits in all five execution modes.
    let budget_source = r#"
        function step(o, a, u, k) {
            o.n = (o.n + 1) | 0;
            a[0] = (a[0] + 1) | 0;
            let v = u[k];
            return o.n + a[0] + (v === undefined ? 0 : v);
        }
        let o = { n: 0 }, a = [1, 2, 3, 4], u = new Uint8Array([2, 4, 6, 8]);
        let keys = [0, 1, 4, -1, -0, "2"];
        let total = 0;
        for (let i = 0; i < 60; i++) {
            total += step(o, a, u, keys[i % keys.length]);
        }
        total + o.n + a[0];
    "#;
    let reference = compile(budget_source);
    let mut lo = 0usize;
    let mut hi = 120_000usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if reference.execute_interpreted_value(mid).is_ok() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let min_budget = lo;
    assert!(min_budget > 500 && min_budget < 120_000, "min={min_budget}");

    let b_script = compile(budget_source);
    let mut baseline = BaselineTier::new(&b_script);
    let d_script = compile(budget_source);
    let mut dfg = DfgTier::new(&d_script);
    let f_script = compile(budget_source);
    let mut ftl = FtlTier::new(&f_script);
    let a_script = compile(budget_source);
    let mut auto = AutoTier::new(&a_script);

    let expected_ok = reference.execute_interpreted_value(min_budget).unwrap();
    assert_eq!(baseline.execute_value(min_budget).unwrap(), expected_ok);
    assert_eq!(dfg.execute_value(min_budget).unwrap(), expected_ok);
    assert_eq!(ftl.execute_value(min_budget).unwrap(), expected_ok);
    assert_eq!(auto.execute_value(min_budget).unwrap(), expected_ok);

    let mut cuts: Vec<usize> = (min_budget.saturating_sub(15)..=min_budget + 1).collect();
    cuts.extend([min_budget / 3, min_budget / 2, (min_budget * 2) / 3]);
    for budget in cuts {
        let exp = reference.execute_interpreted_value(budget);
        let b = baseline.execute_value(budget);
        let d = dfg.execute_value(budget);
        let f = ftl.execute_value(budget);
        let a = auto.execute_value(budget);
        assert!(same_completion(&exp, &b), "baseline mismatch at {budget}");
        assert!(same_completion(&exp, &d), "dfg mismatch at {budget}");
        assert!(same_completion(&exp, &f), "ftl mismatch at {budget}");
        assert!(same_completion(&exp, &a), "auto mismatch at {budget}");
    }
    assert!(baseline.stats().budget_exits > 0, "{:?}", baseline.stats());
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_jsc_paired_differential_guard_exit_matrix() {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to bounded native shell");
    let cases = [
        ("hot_five_mode", HOT_FIVE_MODE),
        ("negative_zero_guard", NEGATIVE_ZERO_GUARD),
        ("nan_guard", NAN_GUARD),
        ("overflow_guard", OVERFLOW_GUARD),
        ("structure_and_valueof_guard", STRUCTURE_AND_VALUEOF_GUARD),
        ("exception_guard", EXCEPTION_GUARD),
        ("dfg_osr_phi_alias", DFG_OSR_PHI_ALIAS),
        ("dfg_osr_branch_phi_alias", DFG_OSR_BRANCH_PHI_ALIAS),
        (
            "dfg_osr_branch_phi_alias_exit",
            DFG_OSR_BRANCH_PHI_ALIAS_EXIT,
        ),
        ("dfg_conversions", DFG_CONVERSIONS),
        ("dfg_lone_surrogate", DFG_LONE_SURROGATE),
        ("auto_math_scope", AUTO_MATH_SCOPE),
        ("auto_guard_demotion", AUTO_GUARD_DEMOTION),
        (
            "shape_and_dense_index_mixed_keys",
            SHAPE_AND_DENSE_INDEX_MIXED_KEYS,
        ),
        (
            "prototype_invalidation_typed_proxy_accessor",
            PROTOTYPE_INVALIDATION_TYPED_PROXY_ACCESSOR,
        ),
        (
            "exit_effects_and_roots_reconstruction",
            EXIT_EFFECTS_AND_ROOTS_RECONSTRUCTION,
        ),
    ];

    for (name, source) in cases {
        let native = Command::new(&shell)
            .args(["-e", source])
            .output()
            .expect("run NATIVE_JSC");
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "native shell failed on {name}: {native:?}"
        );
        let expected = String::from_utf8(native.stdout).expect("utf-8 native stdout");
        let run = run_five_modes(source, 2_000_000);
        assert_eq!(
            run.output, expected,
            "five-mode vs native mismatch on {name}"
        );
    }
}
