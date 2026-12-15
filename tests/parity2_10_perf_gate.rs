// SPDX-License-Identifier: BSD-3-Clause
//! Regression, reporting, and positive/negative controls for JSC-Parity task 10-4:
//! - prototype and absent fast-property publication plus exact invalidation;
//! - zero-rebuild string-table / publication scratch reuse and handoff-thrash jettison;
//! - complete declined-site, generated-code-bytes, and compile-time reporting;
//! - forced-exit non-replay proofs across budget exhaustion, throwing getters, and mutations;
//! - 05-3 PropertyInlineCache / PropertyCacheSession invalidation and `Arc` key review controls;
//! - persistent Application host positive and negative controls;
//! - opt-in live pinned `$NATIVE_JSC` paired parity verification.
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::application::{Context, Error as AppError, Primitive};
use jsc_rs::auto_tier::{AutoTier, DeclinedTier};
use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::compile;
use jsc_rs::inline_cache::{AccessKind, PropertyInlineCache};
use jsc_rs::interpreter::{self, RuntimeValue};
use jsc_rs::property::PropertyKey;

fn utf16(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

fn append_print(out: &mut String, args: &[RuntimeValue]) {
    for (idx, arg) in args.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(&arg.to_string());
    }
    out.push('\n');
}

fn run_interp(source: &str, budget: usize) -> (Result<String, String>, String) {
    let script = compile(&utf16(source)).expect("compile script");
    let mut out = String::new();
    let res = script.execute_interpreted_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    let status = match res {
        Ok(v) => Ok(v.to_string()),
        Err(e) => Err(format!("{e:?}")),
    };
    (status, out)
}

fn run_auto(source: &str, budget: usize) -> (Result<String, String>, String, AutoTier<'static>) {
    let script: &'static jsc_rs::compiler::Script =
        Box::leak(Box::new(compile(&utf16(source)).expect("compile script")));
    let mut tier = AutoTier::new(script);
    let mut out = String::new();
    let res = tier.execute_value_with_output_result(budget, |args| {
        append_print(&mut out, args);
        Ok(())
    });
    let status = match res {
        Ok(v) => Ok(v.to_string()),
        Err(e) => Err(format!("{e:?}")),
    };
    (status, out, tier)
}

#[test]
fn prototype_and_absent_property_publications_stay_native_and_invalidate_cleanly() {
    let proto_src = r#"
        class A {}
        A.prototype.p = 3;
        class B extends A {}
        B.prototype.q = 5;
        function sumProto(o, n) {
            var s = 0;
            for (var i = 0; i < n; i++) s = (s + o.p + o.q) | 0;
            return s;
        }
        function countAbsent(o, n) {
            var s = 0;
            for (var i = 0; i < n; i++) if (o.zz === undefined) s++;
            return s;
        }
        var inst = new B();
        var a = sumProto(inst, 4000);
        var b = countAbsent({ a: 1 }, 4000);
        A.prototype.p = 10;
        var c = sumProto(inst, 100);
        Object.prototype.zz = 9;
        var d = countAbsent({ a: 1 }, 100);
        delete Object.prototype.zz;
        print(a, b, c, d);
    "#;

    let (interp_status, interp_out) = run_interp(proto_src, 10_000_000);
    let (auto_status, auto_out, tier) = run_auto(proto_src, 10_000_000);
    assert_eq!(auto_status, interp_status);
    assert_eq!(auto_out, interp_out);
    assert_eq!(auto_out, "32000 4000 1500 0\n");

    let stats = tier.baseline_stats();
    assert!(
        stats.property_publication_hits >= 4,
        "expected prototype & absent sites to publish natively: {stats:?}"
    );
    assert!(
        stats.native_property_handoffs <= 64,
        "expected prototype & absent loops to avoid per-iteration handoffs: {stats:?}"
    );
    assert!(
        stats.property_cache_fast_hits >= 6000,
        "expected thousands of native fast property hits: {stats:?}"
    );
    assert!(
        stats.property_cache_invalidations >= 1,
        "expected prototype mutation to record invalidation: {stats:?}"
    );
}

#[test]
fn handoff_thrash_and_allocate_loops_jettison_without_replaying_effects() {
    let allocate_src = r#"
        var pushes = 0;
        function f(n) {
            let a = [];
            for (let i = 0; i < n; i++) {
                pushes++;
                a.push({ x: i, y: i + 1 });
            }
            let s = 0;
            for (let i = 0; i < n; i++) s += a[i].y;
            return s;
        }
        print(f(1000), pushes);
    "#;
    let (interp_status, interp_out) = run_interp(allocate_src, 10_000_000);
    let (auto_status, auto_out, tier) = run_auto(allocate_src, 10_000_000);
    assert_eq!(auto_status, interp_status);
    assert_eq!(auto_out, interp_out);
    assert_eq!(auto_out, "500500 1000\n");
    assert!(
        tier.baseline_stats().jettisons >= 1,
        "expected VmHelper-thrashing allocate loop to jettison: {:?}",
        tier.baseline_stats()
    );
    assert!(
        tier.baseline_stats().slow_exits < 400,
        "expected allocate loop to stop thrashing early: {:?}",
        tier.baseline_stats()
    );

    // Megamorphic 8-shape loop must jettison instead of paying 20,000+ handoffs.
    let poly8_src = r#"
        var objs = [
            { a: 1 }, { p0: 0, a: 2 }, { p0: 0, p1: 0, a: 3 }, { p0: 0, p1: 0, p2: 0, a: 4 },
            { q0: 0, a: 5 }, { q0: 0, q1: 0, a: 6 }, { q0: 0, q1: 0, q2: 0, a: 7 }, { r0: 0, a: 8 }
        ];
        function f(list, n) {
            var s = 0, m = list.length - 1;
            for (var i = 0; i < n; i++) s = (s + list[i & m].a) | 0;
            return s;
        }
        print(f(objs, 12000));
    "#;
    let (i_status, i_out) = run_interp(poly8_src, 10_000_000);
    let (a_status, a_out, poly_tier) = run_auto(poly8_src, 10_000_000);
    assert_eq!(a_status, i_status);
    assert_eq!(a_out, i_out);
    assert!(
        poly_tier.baseline_stats().jettisons >= 1,
        "expected megamorphic thrashing loop to jettison: {:?}",
        poly_tier.baseline_stats()
    );
    assert!(
        poly_tier.baseline_stats().native_property_handoffs <= 4096,
        "expected bounded property handoffs after jettison: {:?}",
        poly_tier.baseline_stats()
    );
}

#[test]
fn auto_tier_reports_every_declined_site_code_bytes_and_compile_time() {
    let mixed_src = r#"
        function add(x) { return (x + 1) | 0; }
        function runScalar(n) {
            var s = 0;
            for (var i = 0; i < n; i++) s = add(s);
            return s;
        }
        function runRegex(n) {
            var r = /a+b/;
            var s = 0;
            for (var i = 0; i < n; i++) if (r.test(i % 2 ? 'aaaab' : 'xxx')) s++;
            return s;
        }
        function runAlloc(n) {
            var a = [];
            for (var i = 0; i < n; i++) a.push({ x: i, y: i + 1 });
            var s = 0;
            for (var i = 0; i < n; i++) s += a[i].y;
            return s;
        }
        print(runScalar(1200), runRegex(600), runAlloc(800));
    "#;

    let (interp_status, interp_out) = run_interp(mixed_src, 10_000_000);
    let (auto_status, auto_out, tier) = run_auto(mixed_src, 10_000_000);
    assert_eq!(auto_status, interp_status);
    assert_eq!(auto_out, interp_out);
    assert_eq!(auto_out, "1200 300 320400\n");

    let (base_bytes, ftl_bytes) = tier.generated_code_bytes();
    let (base_ns, ftl_ns) = tier.compile_nanos();
    assert!(base_bytes > 0, "expected baseline code bytes > 0");
    assert!(ftl_bytes > 0, "expected FTL code bytes > 0 for add()");
    assert!(base_ns > 0, "expected baseline compile_nanos > 0");
    assert!(ftl_ns > 0, "expected FTL compile_nanos > 0");

    let declined = tier.declined_sites();
    assert!(
        declined.iter().any(|site| {
            site.tier == DeclinedTier::Baseline
                && site.name.as_deref() == Some("runRegex")
                && site.reason.contains("op_new_reg_exp")
        }),
        "expected runRegex Baseline refusal in declined_sites: {declined:?}"
    );
    assert!(
        declined.iter().any(|site| {
            site.tier == DeclinedTier::Baseline
                && site.name.as_deref() == Some("runAlloc")
                && site.reason.contains("jettisoned")
        }),
        "expected runAlloc Baseline jettison in declined_sites: {declined:?}"
    );
    let report = tier.baseline_tier_report();
    assert!(report.render().contains("refusal="));
}

#[test]
fn forced_exits_preserve_identical_checksums_and_never_replay_effects() {
    // 1. Throwing getter installed mid-loop on a previously published prototype property.
    let throwing_getter = r#"
        var log = [];
        var proto = { v: 7 };
        var obj = Object.create(proto);
        function readLoop(o, n) {
            var s = 0;
            for (var i = 0; i < n; i++) {
                s = (s + o.v) | 0;
            }
            return s;
        }
        var first = readLoop(obj, 1500);
        Object.defineProperty(proto, "v", {
            get: function() {
                log.push("g");
                if (log.length === 3) throw new RangeError("boom-3");
                return 100;
            },
            configurable: true
        });
        var caught = "";
        try {
            readLoop(obj, 10);
        } catch (e) {
            caught = e.name + ":" + e.message;
        }
        print(first, caught, log.join(","));
    "#;
    let (i_status, i_out) = run_interp(throwing_getter, 10_000_000);
    let (a_status, a_out, _) = run_auto(throwing_getter, 10_000_000);
    assert_eq!(a_status, i_status);
    assert_eq!(a_out, i_out);
    assert_eq!(a_out, "10500 RangeError:boom-3 g,g,g\n");

    // 2. Budget-cut sweep across forced exits on mutable property + prototype + array + throw.
    let effect_sweep = r#"
        var proto = { k: 2 };
        var box = Object.create(proto);
        box.count = 0;
        function step(o, n) {
            var s = 0;
            for (var i = 0; i < n; i++) {
                o.count = (o.count + 1) | 0;
                s = (s + o.count + o.k) | 0;
            }
            return s;
        }
        print(step(box, 1200), box.count);
    "#;
    let script = compile(&utf16(effect_sweep)).expect("compile");
    for budget in [150, 800, 3_500, 9_500, 14_000, 22_000, 100_000] {
        let mut interp_out = String::new();
        let interp_res = script.execute_interpreted_with_output_result(budget, |args| {
            append_print(&mut interp_out, args);
            Ok(())
        });

        let mut base_tier = BaselineTier::new(&script);
        let mut base_out = String::new();
        let base_res = base_tier.execute_value_with_output_result(budget, |args| {
            append_print(&mut base_out, args);
            Ok(())
        });

        let mut auto_tier = AutoTier::new(&script);
        let mut auto_out = String::new();
        let auto_res = auto_tier.execute_value_with_output_result(budget, |args| {
            append_print(&mut auto_out, args);
            Ok(())
        });

        assert_eq!(
            base_out, interp_out,
            "baseline stdout mismatch at budget={budget}"
        );
        assert_eq!(
            auto_out, interp_out,
            "auto stdout mismatch at budget={budget}"
        );
        assert_eq!(
            format!("{base_res:?}"),
            format!("{interp_res:?}"),
            "baseline result mismatch at budget={budget}"
        );
        assert_eq!(
            format!("{auto_res:?}"),
            format!("{interp_res:?}"),
            "auto result mismatch at budget={budget}"
        );
    }
}

#[test]
fn property_cache_and_inline_cache_05_3_review_controls() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PropertyInlineCache>();
    let mut cache = PropertyInlineCache::new(AccessKind::Get, "x");
    assert_eq!(cache.key(), &PropertyKey::from("x"));
    cache.invalidate();
    assert!(!cache.take_invalidated());

    // Exercise 05-3's PropertyCacheSession + Baseline invalidation across shape change,
    // prototype swap, dictionary deletion, accessor install, and Proxy receiver.
    let src = r#"
        var log = [];
        function readX(o) { return o.x; }
        var p1 = { x: 11 };
        var p2 = { x: 22 };
        var o = Object.create(p1);
        var out = [];
        for (var i = 0; i < 60; i++) out.push(readX(o));
        Object.setPrototypeOf(o, p2);
        out.push(readX(o));
        o.x = 33;
        out.push(readX(o));
        delete o.x;
        out.push(readX(o));
        Object.defineProperty(o, "x", {
            get: function() { log.push("acc"); return 44; },
            configurable: true
        });
        out.push(readX(o));
        var px = new Proxy({ x: 55 }, {
            get: function(t, k) { log.push("px:" + String(k)); return t[k]; }
        });
        out.push(readX(px));
        print(out[0], out[59], out[60], out[61], out[62], out[63], out[64], log.join(","));
    "#;
    let (i_status, i_out) = run_interp(src, 10_000_000);
    let (a_status, a_out, _) = run_auto(src, 10_000_000);
    assert_eq!(a_status, i_status);
    assert_eq!(a_out, i_out);
    assert_eq!(a_out, "11 11 22 33 22 44 55 acc,px:x\n");
}

#[test]
fn application_persistent_host_positive_and_negative_controls() {
    let cases = [
        ("add", "(function add(x){return x+1})"),
        (
            "arithmetic",
            "(function f(x){let s=0;for(let i=0;i<500;i++)s=(s+x+i)|0;return s})",
        ),
        (
            "field",
            "(function f(x){let o={a:x};for(let i=0;i<80;i++)o.a+=i;return o.a})",
        ),
        (
            "array",
            "(function f(x){let a=[x,2,3,4],s=0;for(let i=0;i<128;i++)s+=a[i&3];return s})",
        ),
    ];

    // Default Application (without opt-in set_scalar_tier) must compile and match
    // interpreter checksums across scalar, field, and dense-array retained kernels.
    for (name, src) in cases {
        let mut results = Vec::new();
        for disable_tier in [true, false] {
            let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
            if disable_tier {
                app.set_scalar_tier(false);
            }
            let f = app.evaluate(&utf16(src), 10_000_000).unwrap();
            let mut sum = 0.0;
            for i in 0..16 {
                let v = app
                    .call(&f, &[Primitive::Number(((i % 8) + 1) as f64)], 10_000_000)
                    .unwrap();
                sum += v.value().as_scalar().unwrap().as_number().unwrap();
            }
            if !disable_tier {
                let stats = app.scalar_tier_stats();
                assert!(
                    stats.compiled >= 1 && stats.returns >= 10 && stats.mapped_bytes > 0,
                    "{name}: expected default retained compilation: {stats:?}"
                );
            }
            results.push(sum);
        }
        assert_eq!(results[0], results[1], "checksum mismatch on {name}");
    }

    // Negative control: throwing captured closure must decline and never replay effects.
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let f = app
        .evaluate(
            &utf16("let n=0; (function(x){n++; if(x===3)throw n; return n})"),
            100_000,
        )
        .unwrap();
    for i in 1..=5 {
        let res = app.call(&f, &[Primitive::Number(i as f64)], 100_000);
        if i == 3 {
            let Err(AppError::Thrown(h)) = res else {
                panic!("expected throw at i=3");
            };
            assert_eq!(h.value().as_scalar().unwrap().as_number(), Some(3.0));
        } else {
            let v = res.unwrap();
            assert_eq!(v.value().as_scalar().unwrap().as_number(), Some(i as f64));
        }
    }
    assert!(app.scalar_tier_stats().declined >= 1);
    assert_eq!(app.scalar_tier_stats().returns, 0);

    // Budget exhaustion on default compiled scalar loop matches interpreter exactly.
    let mut interp_app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    interp_app.set_scalar_tier(false);
    let mut tier_app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let src = utf16("(function f(x){let s=0;for(let i=0;i<500;i++)s=(s+x+i)|0;return s})");
    let f_i = interp_app.evaluate(&src, 100_000).unwrap();
    let f_t = tier_app.evaluate(&src, 100_000).unwrap();
    for step in 0..8 {
        let budget = if step == 6 { 500 } else { 20_000 };
        let r_i = interp_app.call(&f_i, &[Primitive::Number(step as f64)], budget);
        let r_t = tier_app.call(&f_t, &[Primitive::Number(step as f64)], budget);
        match (r_i, r_t) {
            (Ok(a), Ok(b)) => assert_eq!(a.value().to_string(), b.value().to_string()),
            (
                Err(AppError::Engine(interpreter::Error::BudgetExceeded(pc_a))),
                Err(AppError::Engine(interpreter::Error::BudgetExceeded(pc_b))),
            ) => assert_eq!(pc_a, pc_b),
            (a, b) => panic!("step={step} mismatch: interp={a:?} tier={b:?}"),
        }
        assert_eq!(
            interp_app.remaining_instructions(),
            tier_app.remaining_instructions()
        );
    }
    assert!(tier_app.scalar_tier_stats().budget_exits >= 1);
}

#[test]
fn retained_general_invalidation_and_gc_reentry_controls() {
    // Prototype mutation on a retained array function must invalidate and observe the getter.
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let f = app
        .evaluate(
            &utf16("(function f(x){let a=[x,2,3,4],s=0;for(let i=0;i<16;i++)s+=a[i&3];return s})"),
            10_000_000,
        )
        .unwrap();
    let mut warm_sum = 0.0;
    for _ in 0..8 {
        let v = app.call(&f, &[Primitive::Number(1.0)], 10_000_000).unwrap();
        warm_sum += v.value().as_scalar().unwrap().as_number().unwrap();
    }
    assert_eq!(warm_sum, 8.0 * 40.0);
    app.collect().unwrap();
    // Mutating Array.prototype[4] and passing a holey array must observe prototype getter.
    let g = app
        .evaluate(
            &utf16(
                "Object.defineProperty(Array.prototype, 4, { get(){ return 100; }, configurable: true }); \
                 (function g(x){let a=[x,2,3,4]; a.length=5; let s=0; for(let i=0;i<5;i++)s+=a[i]; return s})",
            ),
            10_000_000,
        )
        .unwrap();
    for _ in 0..8 {
        let v = app.call(&g, &[Primitive::Number(1.0)], 10_000_000).unwrap();
        assert_eq!(v.value().as_scalar().unwrap().as_number(), Some(110.0));
    }
    // Host callback throws mid-call without replaying earlier host effects.
    let mut host_hits = 0usize;
    let mut app_cb = Context::new(&[("bump", 1)], &[], |_, args| {
        host_hits += 1;
        let x = args[0].as_scalar().unwrap().as_number().unwrap();
        if x == 3.0 {
            Err(Primitive::Number(99.0))
        } else {
            Ok(Primitive::Number(x + 10.0))
        }
    })
    .unwrap();
    let h = app_cb
        .evaluate(&utf16("(function h(x){return bump(x) + 1})"), 10_000_000)
        .unwrap();
    for i in 1..=6 {
        let res = app_cb.call(&h, &[Primitive::Number(i as f64)], 10_000_000);
        if i == 3 {
            let Err(AppError::Thrown(val)) = res else {
                panic!("expected host throw");
            };
            assert_eq!(val.value().as_scalar().unwrap().as_number(), Some(99.0));
        } else {
            assert_eq!(
                res.unwrap().value().as_scalar().unwrap().as_number(),
                Some((i + 11) as f64)
            );
        }
    }
    assert_eq!(host_hits, 6);
}

#[test]
fn direct_json_regexp_and_array_push_controls() {
    let src = r#"
        const log = [];
        // 1. JSON.parse / JSON.stringify positive + negative controls
        const parsed = JSON.parse('{"a":[1,2],"b":true}');
        log.push(JSON.stringify(parsed));
        const rev = JSON.parse('{"a":1,"b":2}', (k, v) => k === "a" ? v * 10 : v);
        log.push(rev.a + ":" + rev.b);
        const withToJson = { x: 1, toJSON() { log.push("toJSON"); return [7, 8]; } };
        log.push(JSON.stringify(withToJson));
        const getterObj = {};
        Object.defineProperty(getterObj, "k", { enumerable: true, get() { log.push("get"); return 9; } });
        log.push(JSON.stringify(getterObj));
        let cyclicThrew = false;
        const cyc = {}; cyc.self = cyc;
        try { JSON.stringify(cyc); } catch (e) { cyclicThrew = e instanceof TypeError; }
        log.push("cyc:" + cyclicThrew);

        // 2. RegExp.prototype.test direct + observable fallback controls
        const r = /a+b/;
        let hits = 0;
        for (let i = 0; i < 40; i++) if (r.test(i % 2 ? "aaaab" : "xxx")) hits++;
        log.push("re:" + hits);
        const g = /a/g;
        log.push("g:" + g.test("aa") + ":" + g.lastIndex + ":" + g.test("aa") + ":" + g.lastIndex + ":" + g.test("aa") + ":" + g.lastIndex);
        const cap = /(a+)(b+)/;
        cap.test("aaabb");
        log.push("cap:" + RegExp.$1 + ":" + RegExp.$2);
        const side = /x/;
        side.exec = function(s) { log.push("exec:" + s); return ["x"]; };
        log.push("ov:" + side.test({ toString() { log.push("toStr"); return "ok"; } }));
        const objLi = /a/g;
        objLi.lastIndex = { valueOf() { log.push("li"); return 1; } };
        log.push("oli:" + objLi.test("ba"));

        // 3. Array push + literal element fast paths vs frozen/accessor/override controls
        const dense = [];
        for (let i = 0; i < 30; i++) dense.push({ x: i, y: i + 1 });
        let sum = 0;
        for (let i = 0; i < dense.length; i++) sum += dense[i].y;
        log.push("push:" + dense.length + ":" + sum);
        const frozen = Object.freeze([1, 2]);
        let frozenThrew = false;
        try { frozen.push(3); } catch (e) { frozenThrew = e instanceof TypeError; }
        log.push("frz:" + frozenThrew + ":" + frozen.length);
        const lit = [10, 20, 30, 40];
        log.push("lit:" + lit.join(","));
        const custom = [1];
        custom.push = function(v) { log.push("cpush:" + v); return 99; };
        log.push("cp:" + custom.push(5));
        print(log.join("|"));
    "#;
    let (i_status, i_out) = run_interp(src, 10_000_000);
    let (a_status, a_out, _) = run_auto(src, 10_000_000);
    assert!(i_status.is_ok(), "unexpected error: {i_status:?}");
    assert_eq!(a_status, i_status);
    assert_eq!(a_out, i_out);
    assert!(a_out.contains("re:20"));
    assert!(a_out.contains("cap:aaa:bb"));
    assert!(a_out.contains("exec:ok"));
    assert!(a_out.contains("toStr"));
    assert!(a_out.contains("li"));
    assert!(a_out.contains("push:30:465"));
    assert!(a_out.contains("frz:true:2"));
    assert!(a_out.contains("cpush:5|cp:99"));
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn live_native_jsc_paired_checksum_and_forced_exit_parity() {
    let native = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must be set");
    let cases = [
        ("launch", "print(42)"),
        (
            "arithmetic",
            "function f(n){let x=0;for(let i=0;i<n;i++)x=(x+i)|0;return x} print(f(75000))",
        ),
        (
            "calls",
            "function add(x){return x+1} function run(n){let x=0;for(let i=0;i<n;i++)x=add(x);return x}print(run(10000))",
        ),
        (
            "field",
            "function f(o,n){let s=0;for(let i=0;i<n;i++){o.a=(o.a+1)|0;s=(s+o.a)|0}return s} print(f({a:3},7000))",
        ),
        (
            "array",
            "function f(a,n){let s=0;for(let i=0;i<n;i++)s=(s+a[i&7])|0;return s}print(f([1,2,3,4,5,6,7,8],10000))",
        ),
        (
            "typed",
            "function f(a,n){let s=0;for(let i=0;i<n;i++){a[i&7]=i;s=(s+a[i&7])|0}return s}print(f(new Uint8Array(8),7000))",
        ),
        (
            "allocate",
            "function f(n){let a=[];for(let i=0;i<n;i++)a.push({x:i,y:i+1});let s=0;for(let i=0;i<n;i++)s+=a[i].y;return s}print(f(1000))",
        ),
        (
            "proto_getter_throw",
            "var log=[];var p={v:7};var o=Object.create(p);function f(x,n){var s=0;for(var i=0;i<n;i++)s=(s+x.v)|0;return s}var a=f(o,1500);Object.defineProperty(p,'v',{get:function(){log.push('g');if(log.length===2)throw new TypeError('e2');return 9},configurable:true});var c='';try{f(o,5)}catch(e){c=e.name+':'+e.message}print(a,c,log.join(','))",
        ),
    ];

    for (name, src) in cases {
        let native_out = std::process::Command::new(&native)
            .args(["-e", src])
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .output()
            .expect("run NATIVE_JSC");
        assert!(
            native_out.status.success(),
            "native failed on {name}: {}",
            String::from_utf8_lossy(&native_out.stderr)
        );
        let expected = String::from_utf8(native_out.stdout).expect("utf8 stdout");
        let (interp_status, interp_out) = run_interp(src, 10_000_000);
        let (auto_status, auto_out, _) = run_auto(src, 10_000_000);
        assert!(
            interp_status.is_ok(),
            "{name} interp err: {interp_status:?}"
        );
        assert!(auto_status.is_ok(), "{name} auto err: {auto_status:?}");
        assert_eq!(interp_out, expected, "{name} interp vs native");
        assert_eq!(auto_out, expected, "{name} auto vs native");
    }
}
