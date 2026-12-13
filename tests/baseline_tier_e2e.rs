// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

use jsc_rs::baseline::{BaselineTier, CompileError};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::baseline::{
    RefusalReason, execute_script_with_baseline, execute_script_with_baseline_and_output,
};
use jsc_rs::compiler::compile;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::interpreter;

fn compile_js(source: &str) -> jsc_rs::compiler::Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile js")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn hot_integer_function_promotes_and_matches_interpreter() {
    let source = "
        function step(a, b) {
            let x = a + b;
            let y = x - 3;
            if (y < 0) return 0;
            return y;
        }
        let acc = 0;
        for (var i = 0; i < 80; i++) {
            acc = acc + step(i, 5);
        }
        acc;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_value(200_000).unwrap();

    let jit_script = compile_js(source);
    let run = execute_script_with_baseline(&jit_script, 200_000).unwrap();
    assert_eq!(run.value, expected);
    assert!(
        run.stats.compiled_blocks >= 1,
        "expected hot step() to compile: {:?}",
        run.stats
    );
    assert!(
        run.stats.native_entries >= 40,
        "expected repeated native entries after warm-up: {:?}",
        run.stats
    );
    assert_eq!(run.stats.native_returns, run.stats.native_entries);
    assert_eq!(run.stats.slow_exits, 0);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn hot_loop_osr_executes_natively_and_promotes_on_mid_loop_overflow() {
    let source = "
        function sumNearOverflow(start, count) {
            let s = start;
            let i = 0;
            while (i < count) {
                s = s + 1;
                i = i + 1;
            }
            return s;
        }
        let r1 = sumNearOverflow(2147483000, 800);
        let r2 = sumNearOverflow(0, 100);
        r1 + r2;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_value(500_000).unwrap();

    let jit_script = compile_js(source);
    let run = execute_script_with_baseline(&jit_script, 500_000).unwrap();
    assert_eq!(run.value, expected);
    assert!(
        run.stats.native_osr_entries >= 1,
        "expected first call to enter hot loop via OSR: {:?}",
        run.stats
    );
    assert_eq!(run.stats.slow_exits, 0);
    assert_eq!(run.stats.last_slow_exit, None);
    assert!(
        run.stats.native_entries >= 1,
        "expected second call to enter natively at pc=0: {:?}",
        run.stats
    );
    assert!(
        run.stats.native_returns >= 1,
        "expected second call to return natively: {:?}",
        run.stats
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn polymorphic_calls_exit_only_for_non_numbers() {
    let source = "
        function mix(a, b) {
            let t = a + b;
            return t;
        }
        function mixSub(a, b) {
            return a - b;
        }
        for (var i = 0; i < 45; i++) {
            mix(i, 1);
            mixSub(i, 1);
        }
        print(mix(10, 20));
        print(mix(1.5, 2.25));
        print(mix(10, 'px'));
        print(mix('a', 'b'));
        print(mix(true, null));
        print(mix(undefined, 1));
        print(mix(-0, -0));
        print(mixSub(-0, 0));
        print(mixSub(0, -0));
        print(mixSub(2147483647, -1));
        mixSub(-0, 0);
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_value_with_output(500_000, |args| interp_out.push(args.to_vec()))
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let run = execute_script_with_baseline_and_output(&jit_script, 500_000, |args| {
        jit_out.push(args.to_vec())
    })
    .unwrap();

    assert_eq!(run.value, expected);
    // Verify negative zero sign bit survived the slow-exit fallback verbatim.
    let expected_bits = expected.as_scalar().unwrap().as_number().unwrap().to_bits();
    let actual_bits = run
        .value
        .as_scalar()
        .unwrap()
        .as_number()
        .unwrap()
        .to_bits();
    assert_eq!(actual_bits, (-0.0f64).to_bits());
    assert_eq!(actual_bits, expected_bits);
    assert_eq!(jit_out, interp_out);
    assert!(run.stats.compiled_blocks >= 2);
    assert!(run.stats.native_entries > 0);
    assert_eq!(run.stats.slow_exits, 4);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn refused_blocks_gc_closures_and_mixed_call_stacks_match_interpreter() {
    let source = "
        function hotAdd(a, b) { return a + b; }
        function hotPick(flag, a, b) {
            if (flag) return a;
            return b;
        }
        function refusedTry(x) {
            try { return x + 1; } catch (e) { return 0; }
        }
        function makeCounter(seed) {
            let v = seed;
            return function (delta) {
                v = hotAdd(v, delta);
                return v;
            };
        }
        let total = 0;
        let lastObj = { val: 0 };
        for (var i = 0; i < 60; i++) {
            let c = makeCounter(i);
            let n = c(2);
            let chosen = hotPick(i % 2, { val: n }, { val: refusedTry(n) });
            total = hotAdd(total, chosen.val);
            lastObj = chosen;
        }
        total + lastObj.val;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_value(1_000_000).unwrap();

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(1_000_000).unwrap();
    assert_eq!(actual, expected);

    // hotAdd and hotPick compile and run natively; refusedTry is refused with HasExceptionHandlers.
    assert!(tier.compiled_block(Some(0)).is_some());
    assert!(tier.compiled_block(Some(1)).is_some());
    assert_eq!(
        tier.refusal(Some(2)),
        Some(&CompileError::Refused(RefusalReason::HasExceptionHandlers))
    );
    assert!(tier.stats().native_entries >= 40);
    assert!(tier.stats().refused_blocks >= 1);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn eval_async_suspension_and_proxy_getters_preserve_vm_semantics() {
    let source = "
        'use strict';
        function hotAdd(a, b) {
            return a + b;
        }
        function hotLoop(n) {
            var s = 0;
            for (var i = 0; i < n; i++) {
                s = s + i;
            }
            return s;
        }
        let proxyHits = 0;
        let target = { x: 10, y: 20 };
        let proxy = new Proxy(target, {
            get(t, prop) {
                proxyHits = hotAdd(proxyHits, 1);
                return hotAdd(t[prop], proxyHits);
            }
        });
        async function computeAsync(seed) {
            let a = hotAdd(seed, proxy.x);
            let awaited = await Promise.resolve(hotAdd(a, 5));
            let b = hotAdd(awaited, proxy.y);
            return b;
        }
        function runDirectEval(src, base) {
            return eval(src);
        }
        for (var i = 0; i < 45; i++) {
            hotAdd(i, 1);
        }
        let dynFn = new Function('n', 'var s = 0; for (var i = 0; i < n; i++) { s = s + 1; } return s;');
        let dynSum = dynFn(700);
        let directEval = runDirectEval('hotAdd(base, hotLoop(650))', dynSum);
        let indirectEval = (0, eval)('(function(k) { var t = 0; for (var j = 0; j < k; j++) t += 2; return t; })(650)');
        print(directEval, indirectEval);
        computeAsync(3).then(function (res) {
            print(res, proxyHits);
        });
        directEval + indirectEval;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_value_with_output(1_000_000, |args| interp_out.push(args.to_vec()))
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(1_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);
    assert_eq!(
        jit_out.len(),
        2,
        "expected sync and async microtask print lines"
    );
    // hotAdd (fn 0) and hotLoop (fn 1) compile natively alongside dynamic eval/new Function code;
    // dynamic Code::Eval bodies running 650-700 loop iterations are never promoted or collided
    // into static indices (compiled_blocks == 2), while hoisted async fn (fn 2), direct eval
    // wrapper (fn 3), and proxy getter (fn 4) are excluded/refused.
    assert!(tier.compiled_block(Some(0)).is_some());
    assert!(tier.compiled_block(Some(1)).is_some());
    assert_eq!(tier.stats().compiled_blocks, 2);
    assert!(tier.compiled_block(Some(2)).is_none());
    assert!(tier.compiled_block(Some(3)).is_none());
    assert!(tier.compiled_block(Some(4)).is_none());
    assert_eq!(
        jsc_rs::baseline::compile_script_function(&jit_script, 2).unwrap_err(),
        CompileError::Refused(RefusalReason::UnsupportedFunctionKind("async"))
    );
    assert_eq!(
        jsc_rs::baseline::compile_script_function(&jit_script, 3).unwrap_err(),
        CompileError::Refused(RefusalReason::HasEvalSites)
    );
    assert!(tier.stats().native_entries >= 5);
    assert!(tier.stats().native_osr_entries >= 1);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn exact_budget_exhaustion_matches_interpreter_across_promotion_and_osr() {
    let source = "
        function work(n) {
            let s = 0;
            let i = 0;
            while (i < n) {
                s = s + i;
                i = i + 1;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 50; k++) {
            total = total + work(40);
        }
        total;
    ";

    for budget in [100usize, 1_500, 4_000, 9_500, 15_000] {
        let interp_script = compile_js(source);
        let expected = interp_script.execute_value(budget);

        let jit_script = compile_js(source);
        let actual = execute_script_with_baseline(&jit_script, budget).map(|r| r.value);

        match (expected, actual) {
            (
                Err(interpreter::Error::BudgetExceeded(epc)),
                Err(interpreter::Error::BudgetExceeded(apc)),
            ) => {
                assert_eq!(apc, epc, "budget exhaustion pc diverged at budget={budget}");
            }
            (Ok(ev), Ok(av)) => assert_eq!(av, ev),
            (e, a) => panic!("mismatch at budget={budget}: interp={e:?}, baseline={a:?}"),
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
#[test]
fn unsupported_platform_falls_back_transparently_to_interpreter() {
    use jsc_rs::baseline::PlatformError;

    let source = "
        function sum(n) {
            let s = 0;
            let i = 0;
            while (i < n) { s = s + i; i = i + 1; }
            return s;
        }
        sum(700);
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_value(200_000).unwrap();

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(200_000).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(tier.stats().compiled_blocks, 0);
    assert_eq!(tier.stats().native_entries, 0);
    assert_eq!(tier.stats().native_osr_entries, 0);
    assert_eq!(
        tier.refusal(Some(0)),
        Some(&CompileError::Platform(PlatformError::UnsupportedPlatform))
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_cached_native_exit_charges_the_same_instructions_as_a_cold_call() {
    // Reuse the compiled function after each interruption. A slow exit must
    // return control at the arithmetic opcode before charging it a second time.
    for args in ["2147483647, 1", "'x', 4", "12, 3", "-0, -0", "1.25, -2.75"] {
        let source = format!(
            "function add(a,b) {{ return a+b }}
             for(let i=0; i<65; i++) add(1,2);
             add({args})"
        );
        let script = compile_js(&source);
        let compiled = compile_js(&source);
        let mut tier = BaselineTier::new(&compiled);
        let mut low = 0;
        let mut high = 100_000;
        let expected = script.execute_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match script.execute_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(error) => panic!("{args}: {error:?}"),
            }
        }
        for budget in high.saturating_sub(20)..high {
            match (script.execute_value(budget), tier.execute_value(budget)) {
                (
                    Err(interpreter::Error::BudgetExceeded(a)),
                    Err(interpreter::Error::BudgetExceeded(b)),
                ) => {
                    assert_eq!(a, b, "{args}, budget {budget}");
                }
                other => panic!("{args}, budget {budget}: {other:?}"),
            }
        }
        assert_eq!(tier.execute_value(high).unwrap(), expected);
        assert!(tier.stats().native_returns > 0);
        assert_eq!(tier.stats().slow_exits > 0, args == "'x', 4");
    }
}

#[test]
fn generators_stay_on_the_resumable_interpreter_stack() {
    let script = compile_js("function* gen(x) { yield x; return x + 1 }");
    assert_eq!(
        jsc_rs::baseline::compile_script_function(&script, 0).unwrap_err(),
        CompileError::Refused(jsc_rs::baseline::RefusalReason::UnsupportedFunctionKind(
            "generator"
        ))
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn hot_double_loops_osr_and_inc_dec_promotion_execute_natively_with_exact_budgets() {
    let source = "
        function doubleLoop(limit) {
            var acc = 0.25;
            for (var x = 0.5; x < limit; x++) {
                if (x >= 100.5 && x !== 200.5) {
                    acc = acc + x;
                }
            }
            return acc;
        }
        function crossMaxInc(start, end) {
            var count = 0;
            for (var i = start; i < end; i++) {
                count++;
            }
            return count;
        }
        function crossMinDec(start, end) {
            var count = 0;
            for (var i = start; i > end; i--) {
                count++;
            }
            return count;
        }
        function truthyCountdown(start) {
            var steps = 0;
            var x = start;
            while (x) {
                steps++;
                x = x - 0.5;
                if (x < 0) x = NaN;
            }
            return steps;
        }
        var a = doubleLoop(700.5);
        var b = crossMaxInc(2147483000, 2147483750);
        var c = crossMinDec(-2147483000, -2147483750);
        var d = truthyCountdown(350.0);
        var e = doubleLoop(25.5);
        var f = truthyCountdown(NaN);
        a + b + c + d + e + f;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_value(1_500_000).unwrap();

    let jit_script = compile_js(source);
    let run = execute_script_with_baseline(&jit_script, 1_500_000).unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(
        run.value.as_scalar().unwrap().raw(),
        expected.as_scalar().unwrap().raw()
    );
    assert!(
        run.stats.compiled_blocks >= 4,
        "expected all 4 hot double loop functions to compile: {:?}",
        run.stats
    );
    assert!(
        run.stats.native_osr_entries >= 4,
        "expected OSR entry across all 4 double loops: {:?}",
        run.stats
    );
    assert!(
        run.stats.native_entries >= 2,
        "expected post-OSR native entry calls (doubleLoop(25.5), truthyCountdown(NaN)): {:?}",
        run.stats
    );
    assert_eq!(
        run.stats.slow_exits, 0,
        "double comparisons, inc/dec promotion, and double truthiness must stay native: {:?}",
        run.stats
    );
    assert_eq!(run.stats.last_slow_exit, None);

    // Verify exact instruction budget exhaustion PC parity across double OSR + promotion.
    for budget in [100usize, 1_500, 6_000, 15_000, 40_000] {
        let interp = compile_js(source).execute_value(budget);
        let jit = execute_script_with_baseline(&compile_js(source), budget).map(|r| r.value);
        match (interp, jit) {
            (
                Err(interpreter::Error::BudgetExceeded(epc)),
                Err(interpreter::Error::BudgetExceeded(apc)),
            ) => {
                assert_eq!(apc, epc, "budget exhaustion pc diverged at budget={budget}");
            }
            (Ok(ev), Ok(av)) => assert_eq!(av, ev),
            (e, a) => panic!("budget mismatch at {budget}: interp={e:?}, baseline={a:?}"),
        }
    }
}
