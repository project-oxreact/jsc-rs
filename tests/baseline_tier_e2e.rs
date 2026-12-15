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
    let expected = interp_script.execute_interpreted_value(200_000).unwrap();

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
    let expected = interp_script.execute_interpreted_value(500_000).unwrap();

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
        .execute_interpreted_with_output_result(500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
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
    // `'a' + 'b'` now stays native through the guarded primitive-string
    // `op_add` handoff. `10 + 'px'` (numeric lhs), `true + null` and
    // `undefined + 1` still exit to the interpreter.
    assert_eq!(run.stats.slow_exits, 3);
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
        function refusedDelete(o) {
            delete o.x;
            return 1;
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
            let chosen = hotPick(i % 2, { val: n }, { val: n + refusedDelete({ x: n }) });
            total = hotAdd(total, chosen.val);
            lastObj = chosen;
        }
        total + lastObj.val;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_interpreted_value(1_000_000).unwrap();

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(1_000_000).unwrap();
    assert_eq!(actual, expected);

    // hotAdd and hotPick compile and run natively; refusedDelete is refused with UnsupportedOpcode.
    assert!(tier.compiled_block(Some(0)).is_some());
    assert!(tier.compiled_block(Some(1)).is_some());
    assert!(matches!(
        tier.refusal(Some(2)),
        Some(CompileError::Refused(
            RefusalReason::UnsupportedOpcode { .. }
        ))
    ));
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
        .execute_interpreted_with_output_result(1_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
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
        let expected = interp_script.execute_interpreted_value(budget);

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
    let expected = interp_script.execute_interpreted_value(200_000).unwrap();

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
fn hot_pow_loops_osr_natively_with_exact_budgets_and_delegated_fractional_exponents() {
    let source = "
        function sumSquares(n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                s = s + i ** 2;
            }
            return s;
        }
        function sumPower(a, e, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                s = s + a ** e;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 60; k = k + 1) {
            total = total + sumSquares(30);
            total = total + sumPower(2, 3, 30);
        }
        total;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_interpreted_value(400_000).unwrap();

    let jit_script = compile_js(source);
    let run = execute_script_with_baseline(&jit_script, 400_000).unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(run.stats.refused_blocks, 0, "{:?}", run.stats);
    assert!(run.stats.compiled_blocks >= 2, "{:?}", run.stats);
    assert!(run.stats.native_osr_entries >= 1, "{:?}", run.stats);
    assert_eq!(
        run.stats.slow_exits, 0,
        "integer exponents must stay native: {:?}",
        run.stats
    );
    assert!(run.stats.native_returns > 0);

    // Fractional constant exponents are delegated per instruction but must never cause the
    // surrounding numeric block to be jettisoned.
    let fractional_source = "
        function sumRoots(n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                s = s + (i + 1) ** 1.5;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 40; k = k + 1) {
            total = total + sumRoots(25);
        }
        total;
    ";
    let interp_fractional = compile_js(fractional_source);
    let expected_fractional = interp_fractional
        .execute_interpreted_value(400_000)
        .unwrap();
    let jit_fractional = compile_js(fractional_source);
    let fractional = execute_script_with_baseline(&jit_fractional, 400_000).unwrap();
    assert_eq!(fractional.value, expected_fractional);
    assert_eq!(fractional.stats.refused_blocks, 0, "{:?}", fractional.stats);
    assert!(fractional.stats.slow_exits >= 500, "{:?}", fractional.stats);
    assert_eq!(
        fractional.stats.jettisons, 0,
        "delegated pow must not jettison the block: {:?}",
        fractional.stats
    );
    assert!(fractional.stats.native_returns > 0);

    for budget in [250usize, 2_000, 9_000, 24_000] {
        for (body, label) in [(source, "integer"), (fractional_source, "fractional")] {
            let interp = compile_js(body).execute_interpreted_value(budget);
            let actual = execute_script_with_baseline(&compile_js(body), budget).map(|r| r.value);
            match (interp, actual) {
                (
                    Err(interpreter::Error::BudgetExceeded(epc)),
                    Err(interpreter::Error::BudgetExceeded(apc)),
                ) => assert_eq!(apc, epc, "{label} budget pc at {budget}"),
                (Ok(ev), Ok(av)) => assert_eq!(av, ev, "{label} value at budget {budget}"),
                (e, a) => {
                    panic!("{label} mismatch at budget={budget}: interp={e:?} baseline={a:?}")
                }
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_typeof_scalar_tags_and_identical_cell_equality_avoid_round_trips() {
    // One loop per scalar tag so the block's constant pool holds the compared string.
    let source = "
        function isNumber(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (typeof x === 'number') s = s + 1; else s = s + 2;
            }
            return s;
        }
        function isBoolean(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (typeof x === 'boolean') s = s + 1; else s = s + 2;
            }
            return s;
        }
        function isUndefined(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (typeof x === 'undefined') s = s + 1; else s = s + 2;
            }
            return s;
        }
        function isNull(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                let v = typeof x;
                if (v === 'object') s = s + 1; else s = s + 2;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 50; k = k + 1) {
            total = total + isNumber(7, 25);
            total = total + isBoolean(true, 25);
            total = total + isUndefined(undefined, 25);
            total = total + isNull(null, 25);
        }
        total;
    ";
    let expected = compile_js(source)
        .execute_interpreted_value(600_000)
        .unwrap();
    let run = execute_script_with_baseline(&compile_js(source), 600_000).unwrap();
    assert_eq!(run.value, expected);
    assert_eq!(run.stats.refused_blocks, 0, "{:?}", run.stats);
    assert!(run.stats.compiled_blocks >= 4, "{:?}", run.stats);
    assert!(run.stats.native_osr_entries >= 1, "{:?}", run.stats);
    // Every tag above is a scalar or null and must be answered without leaving native code.
    // In particular the undefined tag must load the pool's string, not the undefined scalar.
    assert_eq!(
        run.stats.slow_exits, 0,
        "scalar typeof must not hand off: {:?}",
        run.stats
    );
    assert_eq!(run.stats.jettisons, 0, "{:?}", run.stats);

    // Identical marshalled handles (here a parameter compared with itself) are the same
    // JavaScript value, including strings and objects, so no guard exit is needed.
    let identity_source = "
        function selfString(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (x === x) s = s + 1; else s = s + 2;
            }
            return s;
        }
        function selfObject(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (x === x) s = s + 1; else s = s + 2;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 60; k = k + 1) {
            total = total + selfString('alpha', 20);
            total = total + selfObject({a: 1}, 20);
        }
        total;
    ";
    let expected_identity = compile_js(identity_source)
        .execute_interpreted_value(300_000)
        .unwrap();
    let identity = execute_script_with_baseline(&compile_js(identity_source), 300_000).unwrap();
    assert_eq!(identity.value, expected_identity);
    assert_eq!(identity.stats.refused_blocks, 0, "{:?}", identity.stats);
    assert_eq!(
        identity.stats.slow_exits, 0,
        "identical cells must compare natively: {:?}",
        identity.stats
    );

    // A non-scalar typeof still takes the VM result for that one instruction, must not
    // change any value, and must not be auto-jettisoned.
    let object_source = "
        function isObject(x, n) {
            let s = 0;
            for (let i = 0; i < n; i = i + 1) {
                if (typeof x === 'object') s = s + 1; else s = s + 2;
            }
            return s;
        }
        let total = 0;
        for (var k = 0; k < 80; k = k + 1) { total = total + isObject({a: 1}, 20); }
        total;
    ";
    let expected_object = compile_js(object_source)
        .execute_interpreted_value(300_000)
        .unwrap();
    let object = execute_script_with_baseline(&compile_js(object_source), 300_000).unwrap();
    assert_eq!(object.value, expected_object);
    assert!(object.stats.slow_exits > 0, "{:?}", object.stats);

    // Exact instruction budget parity across promotion and delegated typeof instructions.
    for budget in [200usize, 1_500, 6_000, 18_000] {
        let interp = compile_js(source).execute_interpreted_value(budget);
        let actual = execute_script_with_baseline(&compile_js(source), budget).map(|r| r.value);
        match (interp, actual) {
            (
                Err(interpreter::Error::BudgetExceeded(epc)),
                Err(interpreter::Error::BudgetExceeded(apc)),
            ) => assert_eq!(apc, epc, "typeof budget pc at {budget}"),
            (Ok(ev), Ok(av)) => assert_eq!(av, ev, "typeof value at budget {budget}"),
            (e, a) => panic!("typeof mismatch at budget={budget}: interp={e:?} baseline={a:?}"),
        }
    }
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
        let expected = script.execute_interpreted_value(high).unwrap();
        while high - low > 1 {
            let mid = (low + high) / 2;
            match script.execute_interpreted_value(mid) {
                Ok(_) => high = mid,
                Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
                Err(error) => panic!("{args}: {error:?}"),
            }
        }
        for budget in high.saturating_sub(20)..high {
            match (
                script.execute_interpreted_value(budget),
                tier.execute_value(budget),
            ) {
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
    let expected = interp_script.execute_interpreted_value(1_500_000).unwrap();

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
        let interp = compile_js(source).execute_interpreted_value(budget);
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn nested_numeric_hot_functions_and_osr_loops_handoff_and_resume_natively() {
    let source = "
        function leaf(a, b) {
            return a * 3 + b * 2 - 1;
        }
        function mid(x, y) {
            let p = leaf(x + 1, y);
            let q = leaf(y, p - x);
            return p + q;
        }
        function outer(n) {
            let acc = 0;
            for (var i = 0; i < n; i++) {
                acc = acc + mid(i, i + 2);
            }
            return acc;
        }
        let r1 = outer(650);
        let r2 = outer(30);
        r1 + r2;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_interpreted_value(3_000_000).unwrap();

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(3_000_000).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        actual.as_scalar().unwrap().raw(),
        expected.as_scalar().unwrap().raw()
    );

    // leaf (0), mid (1), and outer (2) must all compile natively and hand off / resume cleanly.
    assert!(tier.compiled_block(Some(0)).is_some(), "leaf must compile");
    assert!(tier.compiled_block(Some(1)).is_some(), "mid must compile");
    assert!(tier.compiled_block(Some(2)).is_some(), "outer must compile");

    let stats = tier.stats();
    assert!(
        stats.native_osr_entries >= 1,
        "expected OSR entry into outer() loop containing op_call: {stats:?}"
    );
    // With bounded two-level leaf inlining, outer() inlines mid() -> leaf() directly inside
    // its OSR loop so every nested call stays inline with zero call handoffs.
    assert_eq!(
        stats.native_call_handoffs, 0,
        "two-level inlining must eliminate call handoffs in outer -> mid -> leaf: {stats:?}"
    );
    assert!(
        stats.inlined_call_hits >= 1000,
        "expected >=1000 two-level inlined calls across outer -> mid -> leaf: {stats:?}"
    );
    assert_eq!(
        stats.native_call_resumes, stats.native_call_handoffs,
        "every normal call handoff must resume its compiled continuation: {stats:?}"
    );
    assert!(
        stats.native_entries >= 200,
        "expected compiled callees and post-OSR outer() to enter natively: {stats:?}"
    );
    assert_eq!(stats.slow_exits, 0, "unexpected slow exit: {stats:?}");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn polymorphic_calls_getters_no_duplicate_execution_and_exceptions() {
    let source = "
        function hotLeaf(a, b) {
            return a * 10 + b;
        }
        function interpretedTry(a, b) {
            try { return a - b; } catch (e) { return -1; }
        }
        function applyPoly(fn, a, b) {
            let live = a + 7;
            let res = fn(a, b);
            return res + live;
        }
        function callGetterAndTrack(getFn, obj, key, stepFn, n) {
            let a = stepFn(1);
            let g = getFn(obj, key);
            let b = stepFn(2);
            return a + g + b + n;
        }
        function orderedTrace(pre, body, post, x) {
            let t1 = pre(x);
            let t2 = body(t1, x + 1);
            let t3 = post(t2);
            return t1 + t2 + t3;
        }

        let sideEffects = 0;
        let log = '';
        let closureFn = function(a, b) {
            sideEffects = sideEffects + 1;
            return a + b + sideEffects;
        };
        let boundFn = hotLeaf.bind(null, 5);
        let proxyFn = new Proxy(hotLeaf, {
            apply(target, thisArg, argList) {
                sideEffects = sideEffects + 10;
                return target(argList[0], argList[1]) + 100;
            }
        });
        let box = {
            get val() {
                sideEffects = sideEffects + 100;
                // Allocate short-lived objects inside getter to exercise GC across live caller frame.
                let tmp = { a: sideEffects, b: [1, 2, 3] };
                return hotLeaf(tmp.a, 4);
            }
        };
        let pre = function(x) { log = log + 'B' + x + ','; return x + 1; };
        let body = function(a, b) { log = log + 'C' + a + ':' + b + ','; return a + b; };
        let post = function(v) { log = log + 'A' + v + ';'; return v * 2; };
        let stepFn = function(tag) { log = log + 'S' + tag + ','; return tag * 3; };

        // Warm up applyPoly, callGetterAndTrack, orderedTrace, hotLeaf.
        for (var i = 0; i < 60; i++) {
            applyPoly(hotLeaf, i, 2);
            callGetterAndTrack(Reflect.get, { val: i }, 'val', function(t) { return t; }, i);
            orderedTrace(function(x) { return x; }, hotLeaf, function(x) { return x; }, i);
        }

        print('leaf', applyPoly(hotLeaf, 3, 4));
        print('try', applyPoly(interpretedTry, 9, 2));
        print('closure', applyPoly(closureFn, 4, 6));
        print('math', applyPoly(Math.max, 12, 30));
        print('bound', applyPoly(boundFn, 8, 99));
        print('proxy', applyPoly(proxyFn, 2, 3));
        print('getter', callGetterAndTrack(Reflect.get, box, 'val', stepFn, 5));
        print('trace', orderedTrace(pre, body, post, 10));

        // Exception inside callee and non-callable TypeError must unwind without resuming caller.
        let caught = 0;
        try {
            applyPoly(null, 1, 2);
        } catch (e) {
            caught = caught + 1;
            print('non_callable', e.name);
        }
        try {
            applyPoly(function() { throw new RangeError('boom'); }, 1, 2);
        } catch (e) {
            caught = caught + 10;
            print('callee_throw', e.name, e.message);
        }
        print('log', log);
        print('sideEffects', sideEffects, caught);
        sideEffects + caught;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(2_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // applyPoly (2), callGetterAndTrack (3), orderedTrace (4) must all compile natively.
    assert!(tier.compiled_block(Some(0)).is_some());
    assert!(tier.compiled_block(Some(2)).is_some());
    assert!(tier.compiled_block(Some(3)).is_some());
    assert!(tier.compiled_block(Some(4)).is_some());
    let stats = tier.stats();
    assert!(stats.native_call_handoffs >= 30, "{stats:?}");
    assert!(stats.native_call_resumes >= 28, "{stats:?}");
    // Exactly two calls threw (null non-callable + RangeError), so handoffs strictly exceed resumes.
    assert_eq!(
        stats.native_call_handoffs - stats.native_call_resumes,
        2,
        "throwing calls must unwind without resuming continuation: {stats:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn recursion_mutual_recursion_stack_overflow_and_exact_budget_sweeps() {
    let source = "
        function fib(n) {
            if (n <= 1) return n;
            return fib(n - 1) + fib(n - 2);
        }
        function isEven(n) {
            if (n === 0) return 1;
            return isOdd(n - 1);
        }
        function isOdd(n) {
            if (n === 0) return 0;
            return isEven(n - 1);
        }
        function blowStack(n) {
            return blowStack(n + 1) + 1;
        }
        let f = fib(14);
        let e = 0;
        for (var k = 0; k < 45; k++) {
            e = e + isEven(20) + isOdd(21);
        }
        let overflowed = 0;
        try {
            blowStack(0);
        } catch (err) {
            if (err.name === 'RangeError') overflowed = 1;
        }
        let after = fib(10);
        f * 1000 + e * 10 + overflowed + after;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script.execute_interpreted_value(3_000_000).unwrap();

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(3_000_000).unwrap();
    assert_eq!(actual, expected);

    assert!(tier.compiled_block(Some(0)).is_some(), "fib must compile");
    assert!(
        tier.compiled_block(Some(1)).is_some(),
        "isEven must compile"
    );
    assert!(tier.compiled_block(Some(2)).is_some(), "isOdd must compile");
    let stats = tier.stats();
    assert!(stats.native_entries >= 100, "{stats:?}");
    assert!(stats.native_call_handoffs >= 100, "{stats:?}");
    assert!(stats.native_call_resumes >= 100, "{stats:?}");
    assert!(stats.native_returns >= 100, "{stats:?}");
    assert_eq!(stats.slow_exits, 0, "{stats:?}");

    // Fine-grained exact budget sweep across recursive + nested calls.
    let sweep_src = "
        function leaf(x) { return x * 2 + 1; }
        function rec(n) {
            if (n <= 1) return leaf(n);
            return rec(n - 1) + rec(n - 2);
        }
        let s = 0;
        for (var i = 0; i < 45; i++) {
            s = s + leaf(i);
        }
        s + rec(8);
    ";
    let base_script = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 200_000usize;
    let sweep_expected = base_script.execute_interpreted_value(high).unwrap();
    while high - low > 1 {
        let mid = (low + high) / 2;
        match base_script.execute_interpreted_value(mid) {
            Ok(_) => high = mid,
            Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
            Err(err) => panic!("unexpected interpreter error: {err:?}"),
        }
    }
    let exact_min_budget = high;

    // Sweep every single budget at start, around warm-up transition, and right up to completion.
    let mut budgets: Vec<usize> = (0..=40).collect();
    let mid_warm = exact_min_budget / 2;
    budgets.extend(mid_warm.saturating_sub(20)..=mid_warm.saturating_add(20));
    budgets.extend(exact_min_budget.saturating_sub(45)..=exact_min_budget);
    budgets.sort_unstable();
    budgets.dedup();

    for budget in budgets {
        let interp = compile_js(sweep_src).execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&compile_js(sweep_src), budget);
        match (interp, jit) {
            (
                Err(interpreter::Error::BudgetExceeded(epc)),
                Err(interpreter::Error::BudgetExceeded(apc)),
            ) => {
                assert_eq!(
                    apc, epc,
                    "budget exhaustion pc diverged at budget={budget} (min={exact_min_budget})"
                );
            }
            (Ok(ev), Ok(run)) => {
                assert_eq!(run.value, ev);
                assert_eq!(ev, sweep_expected);
                assert!(run.stats.native_call_handoffs >= 10, "{:?}", run.stats);
                assert_eq!(
                    run.stats.native_call_resumes, run.stats.native_call_handoffs,
                    "{:?}",
                    run.stats
                );
            }
            (e, a) => panic!("mismatch at budget={budget}: interp={e:?}, baseline={a:?}"),
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn mixed_mode_property_reads_writes_getters_setters_proxies_and_osr_loops() {
    let source = "
        function sumPropLoop(obj, n) {
            let acc = 0;
            for (var i = 0; i < n; i++) {
                let cur = obj.val;
                obj.val = cur + 1;
                acc = acc + cur;
            }
            return acc;
        }
        function readPair(o) {
            return o.a + o.b;
        }
        function writeStrict(o, v) {
            'use strict';
            o.x = v;
            return o.x;
        }
        function writeSloppy(o, v) {
            o.x = v;
            return o.x;
        }

        let proto = { b: 100 };
        let child = Object.create(proto);
        child.a = 7;

        let counter = { val: 0 };
        let loopSum = sumPropLoop(counter, 620);

        let getterCalls = 0;
        let setterCalls = 0;
        let backing = 5;
        let accObj = {
            get a() {
                getterCalls = getterCalls + 1;
                let garbage = { k: getterCalls, arr: [1, 2, 3] };
                return backing + garbage.k;
            },
            b: 20,
            get x() { return backing; },
            set x(v) {
                setterCalls = setterCalls + 1;
                if (v < 0) throw new RangeError('neg');
                backing = v * 2;
            }
        };

        let proxyLog = 0;
        let proxyObj = new Proxy({ a: 11, b: 22, x: 3 }, {
            get(t, k) { proxyLog = proxyLog + 1; return t[k] + 1; },
            set(t, k, v) { proxyLog = proxyLog + 10; t[k] = v + 5; return true; }
        });

        let roObj = {};
        Object.defineProperty(roObj, 'x', { value: 9, writable: false, configurable: true });

        for (var i = 0; i < 60; i++) {
            readPair(child);
            writeStrict({ x: i }, i + 1);
            writeSloppy({ x: i }, i + 1);
        }

        print('loop', loopSum, counter.val);
        print('proto', readPair(child));
        print('getter', readPair(accObj), getterCalls);
        print('setter', writeStrict(accObj, 12), setterCalls, backing);
        print('proxy_get', readPair(proxyObj), proxyLog);
        print('proxy_set', writeStrict(proxyObj, 4), proxyLog);
        print('sloppy_ro', writeSloppy(roObj, 99));

        let errs = '';
        try { writeStrict(roObj, 99); } catch (e) { errs = errs + e.name + ','; }
        try { writeStrict(accObj, -1); } catch (e) { errs = errs + e.name + ':' + e.message + ','; }
        try { readPair(null); } catch (e) { errs = errs + e.name + ','; }
        print('errs', errs);
        loopSum + getterCalls + setterCalls + proxyLog;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(2_500_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    assert!(
        tier.compiled_block(Some(0)).is_some(),
        "sumPropLoop must compile"
    );
    assert!(
        tier.compiled_block(Some(1)).is_some(),
        "readPair must compile"
    );
    assert!(
        tier.compiled_block(Some(2)).is_some(),
        "writeStrict must compile"
    );
    assert!(
        tier.compiled_block(Some(3)).is_some(),
        "writeSloppy must compile"
    );

    let stats = tier.stats();
    assert!(stats.native_osr_entries >= 1, "{stats:?}");
    assert!(stats.property_cache_fast_hits >= 200, "{stats:?}");
    assert!(stats.native_property_resumes > 0, "{stats:?}");
    let cell_ops = stats.property_cell_gets + stats.property_cell_stores;
    assert!(
        stats.native_property_handoffs + cell_ops >= 200,
        "{stats:?}"
    );
    assert!(stats.native_property_resumes + cell_ops >= 195, "{stats:?}");
    // Exactly 3 property accesses threw (strict roObj write, throwing setter, null.a read).
    assert_eq!(
        stats.native_property_handoffs - stats.native_property_resumes,
        3,
        "throwing property accesses must unwind without resuming: {stats:?}"
    );
    assert!(
        stats.property_cache_hits >= 200,
        "monomorphic own/proto data accesses must hit the guarded IC: {stats:?}"
    );
    assert!(
        stats.property_cache_misses >= 5,
        "getters, setters, proxies, read-only and null must miss to VM: {stats:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn property_inline_cache_hits_transitions_invalidations_and_exact_budgets() {
    let source = "
        function getX(o) { return o.x; }
        function setX(o, v) { 'use strict'; o.x = v; return o.x; }
        function setXSloppy(o, v) { o.x = v; return o.x; }
        function getMissing(o) { return o.missing; }
        function getPoly(o) { return o.k; }
        function getComputed(o, k) { return o[k]; }
        function makeObj(a, b) { return { x: a, y: b }; }

        // Warm all functions into Baseline.
        let p0 = { x: 1, k: 1 };
        for (var i = 0; i < 60; i++) {
            getX(p0);
            setX(p0, i);
            setXSloppy(p0, i);
            getMissing(p0);
            getPoly(p0);
            getComputed(p0, 'x');
            makeObj(i, i + 1);
        }

        // 1. Prototype-chain reads, guarded absences, prototype mutation, and setPrototypeOf.
        let protoA = { x: 100 };
        let protoB = { x: 200, missing: 77 };
        let child = Object.create(protoA);
        let r1 = getX(child);
        let m1 = getMissing(child);
        protoA.missing = 42;
        let m2 = getMissing(child);
        Object.setPrototypeOf(child, protoB);
        let r2 = getX(child);
        let m3 = getMissing(child);
        print('proto', r1, m1, m2, r2, m3);

        // 2. StoreNewProperty shape transition then cached own write hits.
        let fresh = {};
        let t1 = setX(fresh, 11);
        let t2 = setX(fresh, 22);
        let t3 = getX(fresh);
        print('transition', t1, t2, t3);

        // 3. Attribute transition (writable: false), freeze, data->accessor, delete.
        let mut = { x: 5 };
        setX(mut, 6);
        Object.defineProperty(mut, 'x', { writable: false });
        let roSloppy = setXSloppy(mut, 99);
        let roErr = '';
        try { setX(mut, 99); } catch (e) { roErr = e.name; }

        let accTarget = { x: 10 };
        getX(accTarget);
        let accCount = 0;
        let accStore = 30;
        Object.defineProperty(accTarget, 'x', {
            get() { accCount = accCount + 1; return accStore; },
            set(v) { accCount = accCount + 10; accStore = v + 1; },
            configurable: true
        });
        let a1 = getX(accTarget);
        let a2 = setX(accTarget, 50);
        print('attrs', roSloppy, roErr, a1, a2, accCount);

        let delProto = { x: 88 };
        let delObj = Object.create(delProto);
        delObj.x = 3;
        let d1 = getX(delObj);
        delete delObj.x;
        let d2 = getX(delObj);
        let frozen = { x: 17 };
        setX(frozen, 18);
        Object.freeze(frozen);
        let fSloppy = setXSloppy(frozen, 99);
        let fErr = '';
        try { setX(frozen, 99); } catch (e) { fErr = e.name; }
        print('del_freeze', d1, d2, fSloppy, fErr);

        // 4. Polymorphic (4 shapes) -> megamorphic (5+ shapes).
        let shapes = [
            { k: 1 },
            { a: 0, k: 2 },
            { b: 0, k: 3 },
            { c: 0, k: 4 },
            { d: 0, k: 5 },
            { e: 0, k: 6 }
        ];
        let polySum = 0;
        for (var j = 0; j < shapes.length; j++) {
            polySum = polySum + getPoly(shapes[j]);
        }
        print('poly', polySum);

        // 5. Direct Proxy traps, string wrapper, primitive, array, computed key.
        let pTraps = 0;
        let proxyObj = new Proxy({ x: 333 }, {
            get(t, k) { pTraps = pTraps + 1; return t[k] + 7; },
            set(t, k, v) { pTraps = pTraps + 10; t[k] = v + 3; return true; }
        });
        let px1 = getX(proxyObj);
        let px2 = setX(proxyObj, 40);
        let sw = new String('abc');
        let s0 = getComputed(sw, 0);
        let sl = getComputed(sw, 'length');
        let pl = getComputed('hello', 'length');
        let arr = [10, 20, 30];
        let al = getComputed(arr, 'length');
        let a0 = getComputed(arr, 1);
        let lit = makeObj(7, 8);
        print('exotic', px1, px2, pTraps, s0, sl, pl, al, a0, lit.x + lit.y);

        polySum + px1 + px2 + pTraps + t2 + d2 + a2;
    ";
    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(2_500_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    let stats = tier.stats();
    assert!(
        stats.property_cache_hits >= 100,
        "own/proto/absent/polymorphic reads and writes must hit IC: {stats:?}"
    );
    assert!(
        stats.property_cache_misses >= 10,
        "megamorphic, transitions, accessors, proxies, computed/direct must miss: {stats:?}"
    );
    assert!(
        stats.property_cache_invalidations >= 1,
        "megamorphic overflow must record at least one IC invalidation: {stats:?}"
    );

    // Exact budget sweep parity across cached IC hits and slow-path getter/setter misses.
    let budget_source = "
        function step(o, delta) {
            o.n = o.n + delta;
            return o.n;
        }
        let plain = { n: 0 };
        let backing = 10;
        let acc = {
            get n() { return backing; },
            set n(v) { backing = v; }
        };
        let total = 0;
        for (var i = 0; i < 65; i++) {
            total = total + step(i % 15 === 0 ? acc : plain, 2);
        }
        total;
    ";
    let budget_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 100_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if budget_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 200 && min_budget < 100_000);

    // Sweep dense windows at start, around promotion threshold, and around completion.
    let mut budgets: Vec<usize> = (0..=80).collect();
    let mid_start = min_budget.saturating_sub(250);
    budgets.extend(mid_start..=min_budget + 5);
    for step_b in (80..mid_start).step_by(37) {
        budgets.push(step_b);
    }
    for budget in budgets {
        let interp = budget_script.execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&budget_script, budget).map(|r| r.value);
        assert_eq!(
            jit, interp,
            "exact budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn loaded_scripts_job_callbacks_builtin_callbacks_and_module_helpers_execute_natively() {
    use jsc_rs::compiler::{ScriptLoader, compile_with_loader};
    use jsc_rs::modules::{self, Evaluation};
    use std::collections::HashMap;
    use std::rc::Rc;

    struct TestLoader;
    impl ScriptLoader for TestLoader {
        fn load(
            &self,
            caller: &str,
            request: &str,
            relative: bool,
            _limit: usize,
        ) -> Option<(String, String)> {
            let text = match (caller, request, relative) {
                ("entry.js", "helper.js", true) => {
                    "var loadedAcc = 0; for (var j = 0; j < 25; j++) { loadedAcc = loadedAcc + hotAdd(j, 3); } loadedAcc;"
                }
                ("entry.js", "step.js", true) => "7;",
                _ => return None,
            };
            Some((request.to_owned(), text.to_owned()))
        }
    }

    let source = "
        function hotAdd(a, b) {
            return a + b;
        }
        function hotLoadDriver(loadFn, name) {
            var before = 10;
            var got = loadFn(name, 'caller relative');
            return before + got;
        }
        function hotTimerJob() {
            var sum = 0;
            for (var i = 0; i < 610; i++) {
                sum = sum + i;
            }
            return sum;
        }
        function hotPromiseJob(v) {
            var acc = v;
            for (var i = 0; i < 610; i++) {
                acc = acc + 1;
            }
            return acc;
        }
        function hotMapCb(x) {
            return x * 2 + 1;
        }
        function hotReviver(k, v) {
            if (k === '') return v;
            return v + 5;
        }

        // Warm hotAdd, hotLoadDriver, hotMapCb, hotReviver.
        for (var i = 0; i < 55; i++) {
            hotAdd(i, 1);
            hotLoadDriver(function(n) { return n.length; }, 'step.js');
            hotMapCb(i);
            hotReviver('k', i);
        }

        // 1. Loaded script calls static hotAdd, and hotLoadDriver calls load() via CallHandoff + CallResume.
        var fromHelper = load('helper.js', 'caller relative');
        var fromDriver = hotLoadDriver(load, 'step.js');
        print('loaded', fromHelper, fromDriver);

        // 2. Builtin callbacks (Array.prototype.map, JSON.parse reviver).
        var mapped = [1, 2, 3, 4, 5].map(hotMapCb);
        var parsed = JSON.parse('{\"a\":10,\"b\":20}', hotReviver);
        print('callbacks', mapped.join(','), parsed.a + parsed.b);

        // 3. Synchronous job callbacks (Promise.then + setTimeout) promote via OSR directly.
        Promise.resolve(100).then(hotPromiseJob).then(function(res) {
            print('promise', res);
        });
        setTimeout(hotTimerJob, 0);
        setTimeout(function() {
            print('timer', hotTimerJob());
        }, 1);

        fromHelper + fromDriver + parsed.a + parsed.b;
    ";
    let units: Vec<u16> = source.encode_utf16().collect();
    let mut interp_script = compile_with_loader(&units, Rc::new(TestLoader)).unwrap();
    interp_script.set_source_url("entry.js");
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(2_500_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let mut jit_script = compile_with_loader(&units, Rc::new(TestLoader)).unwrap();
    jit_script.set_source_url("entry.js");
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(2_500_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);
    assert_eq!(
        jit_out.len(),
        4,
        "expected loaded, callbacks, promise, timer lines"
    );

    let stats = tier.stats();
    assert!(
        stats.compiled_blocks >= 5,
        "expected hot functions & job callbacks compiled: {stats:?}"
    );
    assert!(stats.native_entries >= 40, "{stats:?}");
    assert!(
        stats.native_osr_entries >= 2,
        "expected both Promise.then and setTimeout job callbacks to enter OSR natively: {stats:?}"
    );
    assert!(
        stats.native_call_handoffs >= 10 && stats.native_call_resumes >= 10,
        "expected hotLoadDriver call handoffs and resumes through load(): {stats:?}"
    );

    // 4. Static module helpers execute natively via execute_with_baseline_output_result.
    let sources = HashMap::from([
        (
            "main.js",
            "import { sumLoop } from './math.js'; print('mod', sumLoop(620));",
        ),
        (
            "math.js",
            "export function sumLoop(n) { var s = 0; for (var i = 0; i < n; i++) s = s + i; return s; }",
        ),
    ]);
    let graph_interp = modules::link("main.js", &sources)
        .and_then(|g| g.compile_async())
        .unwrap();
    let mut mod_interp_out = Vec::new();
    let mod_interp = graph_interp
        .execute_with_output_result(2_000_000, |args| {
            mod_interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let graph_jit = modules::link("main.js", &sources)
        .and_then(|g| g.compile_async())
        .unwrap();
    let mut mod_jit_out = Vec::new();
    let (mod_jit, mod_stats) = graph_jit.execute_with_baseline_output_result(2_000_000, |args| {
        mod_jit_out.push(args.to_vec());
        Ok(())
    });
    assert!(matches!(mod_interp, Evaluation::Fulfilled(_)));
    assert!(matches!(mod_jit, Ok(Evaluation::Fulfilled(_))));
    assert_eq!(mod_jit_out, mod_interp_out);
    assert!(
        mod_stats.compiled_blocks >= 1 && mod_stats.native_osr_entries >= 1,
        "expected exported module helper to promote natively: {mod_stats:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn captured_lexical_closures_tdz_const_arguments_and_eval_handoff_and_resume_natively() {
    let source = "
        function makeCounter(start, stepObj) {
            let acc = start;
            const factor = 3;
            function helper(x) {
                return x * factor;
            }
            function inc(n) {
                acc = acc + helper(n) + stepObj.bias;
                return acc;
            }
            function loopSum(limit) {
                let s = 0;
                for (let i = 0; i < limit; i++) {
                    acc = acc + 1;
                    s = s + acc + stepObj.bias;
                }
                return s;
            }
            return { inc: inc, loopSum: loopSum };
        }

        function makeNested(a) {
            let x = a;
            return function mid(b) {
                let y = b;
                return function leaf(c) {
                    x = x + 1;
                    y = y + 2;
                    return x + y + c;
                };
            };
        }

        function makeTdz() {
            function readBeforeInit() {
                return later + 1;
            }
            let err = 'none';
            try {
                readBeforeInit();
            } catch (e) {
                err = e.name;
            }
            let later = 40;
            let ok = 0;
            for (let i = 0; i < 55; i++) {
                ok = readBeforeInit();
            }
            return err + ':' + ok;
        }

        function makeConstErr() {
            const fixed = 9;
            function tryMutate(v) {
                if (v > 0) return fixed + v;
                fixed = 12;
                return fixed;
            }
            let sum = 0;
            for (let i = 1; i <= 55; i++) {
                sum = sum + tryMutate(i);
            }
            let err = 'none';
            try {
                tryMutate(0);
            } catch (e) {
                err = e.name;
            }
            return err + ':' + sum;
        }

        function makeAliased(a) {
            function bump(delta) {
                a = a + delta;
                return a;
            }
            let out = 0;
            for (let i = 0; i < 55; i++) {
                out = bump(2);
            }
            arguments[0] = 500;
            let afterArgWrite = bump(5);
            return out + ':' + afterArgWrite + ':' + arguments[0];
        }

        function perIterationCaptures() {
            let fns = [];
            for (let i = 0; i < 6; i++) {
                fns.push(function readI(mult) {
                    let s = 0;
                    for (let k = 0; k < mult; k++) {
                        s = s + i;
                    }
                    return s;
                });
            }
            let total = 0;
            for (let w = 0; w < 50; w++) {
                total = total + fns[w % 6](3);
            }
            return total;
        }

        let box = { bias: 2 };
        let c1 = makeCounter(10, box);
        let c2 = makeCounter(100, { bias: 5 });
        let r1 = 0;
        let r2 = 0;
        for (let i = 0; i < 55; i++) {
            r1 = c1.inc(1);
            r2 = c2.inc(2);
        }
        let osrSum = c1.loopSum(620);

        let leaf1 = makeNested(1)(10);
        let leaf2 = makeNested(50)(200);
        let n1 = 0;
        let n2 = 0;
        for (let i = 0; i < 55; i++) {
            n1 = leaf1(i);
            n2 = leaf2(i);
        }

        // Cross-realm invocation of a hot closure.
        let other = createGlobalObject();
        let crossRes = other.Function('fn', 'var s = 0; for (var i = 0; i < 20; i++) s = fn(1); return s;')(c1.inc);

        // Global eval invalidation alongside hot closure reading a global var.
        var dynGlobal = 10;
        function readDynGlobal(n) {
            return dynGlobal + n;
        }
        for (let i = 0; i < 55; i++) {
            readDynGlobal(i);
        }
        let beforeEval = readDynGlobal(5);
        (0, eval)('var dynGlobal = 77;');
        let afterEval = readDynGlobal(5);

        print('counters', r1, r2, osrSum, crossRes);
        print('nested', n1, n2);
        print('tdz', makeTdz());
        print('const', makeConstErr());
        print('aliased', makeAliased(10));
        print('per_iter', perIterationCaptures());
        print('eval', beforeEval, afterEval);
        r1 + r2 + osrSum + n1 + n2 + crossRes + beforeEval + afterEval;
    ";

    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(4_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(4_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    let stats = tier.stats();
    let refusals: Vec<_> = (0..jit_script.function_count())
        .filter_map(|i| tier.refusal(Some(i)).map(|e| (i, e)))
        .collect();
    assert!(
        stats.compiled_blocks >= 6,
        "expected hot closures to compile natively: {stats:?}, refusals={refusals:?}"
    );
    assert!(stats.native_entries >= 100, "{stats:?}");
    assert!(
        stats.native_osr_entries >= 1,
        "expected closure OSR loop: {stats:?}"
    );
    assert!(
        stats.native_scope_handoffs >= 200 && stats.native_scope_resumes >= 200,
        "expected scope handoffs and resumes across closures: {stats:?}"
    );
    assert!(
        stats.native_call_handoffs >= 20 && stats.native_call_resumes >= 20,
        "expected outer helper call handoffs and resumes: {stats:?}"
    );
    assert!(
        stats.property_cache_hits >= 100,
        "expected mixed property IC hits inside closures: {stats:?}"
    );
    assert!(
        stats.scope_cache_hits >= 200,
        "expected guarded scope fast-path hits for provable closures: {stats:?}"
    );
    assert!(
        stats.scope_cache_misses >= 10,
        "expected per-iteration saved closures and aliased arguments to miss to VM: {stats:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_scope_cache_hits_invalidations_megamorphic_gc_and_exact_budgets() {
    let source = "
        function makeCell(seed) {
            let obj = { v: seed };
            let count = 0;
            function step(delta) {
                count = count + 1;
                obj.v = obj.v + delta;
                return count + obj.v;
            }
            return step;
        }

        // 6 distinct live closure environments -> polymorphic (4) then megamorphic (>4) invalidation!
        let cells = [];
        for (let k = 0; k < 6; k++) {
            cells.push(makeCell(k * 10));
        }
        let polyTotal = 0;
        for (let round = 0; round < 80; round++) {
            polyTotal = polyTotal + cells[round % 6](2);
        }

        // Mid-flight invalidation: iteration 0 closure executes while owner.saved is empty (cached!),
        // then iteration 1 runs `reenter`, snapshotting iteration 0 into owner.saved -> cached case MUST invalidate!
        function liveReenterInvalidation() {
            let captured = [];
            let trace = [];
            for (let i = 0; i < 4; i++) {
                function readAndBump() {
                    let s = 0;
                    for (let j = 0; j < 20; j++) {
                        s = s + i;
                    }
                    return s;
                }
                captured.push(readAndBump);
                // Warm and run iteration 0's closure BEFORE iteration 1 triggers `reenter`!
                if (i === 0) {
                    for (let w = 0; w < 55; w++) {
                        readAndBump();
                    }
                }
                trace.push(captured[0]());
            }
            // Now read all 4 captured closures after `reenter` has snapshotted every iteration.
            for (let k = 0; k < captured.length; k++) {
                trace.push(captured[k]());
            }
            return trace.join(',');
        }

        // GC survival: captured object reference replaced inside hot closure across fullGC().
        function makeHolder() {
            let cur = { tag: 1 };
            function swap(next) {
                let prev = cur.tag;
                cur = { tag: next };
                return prev;
            }
            function readTag() {
                return cur.tag;
            }
            return { swap: swap, readTag: readTag };
        }
        let h = makeHolder();
        let gcSum = 0;
        for (let i = 1; i <= 60; i++) {
            gcSum = gcSum + h.swap(i);
            if (i % 20 === 0) fullGC();
            gcSum = gcSum + h.readTag();
        }

        let reinv = liveReenterInvalidation();
        print('scope_cache', polyTotal, reinv, gcSum);
        polyTotal + gcSum;
    ";

    let interp_script = compile_js(source);
    let mut interp_out = Vec::new();
    let expected = interp_script
        .execute_interpreted_with_output_result(3_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(3_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    let stats = tier.stats();
    assert!(stats.scope_cache_hits >= 100, "{stats:?}");
    assert!(stats.scope_cache_misses >= 10, "{stats:?}");
    assert!(
        stats.scope_cache_invalidations >= 2,
        "expected both megamorphic and live reenter invalidations: {stats:?}"
    );

    // Exact budget sweep parity across guarded scope hits, misses, and OSR loops.
    let budget_source = "
        function makeAcc(seed, biasObj) {
            let total = seed;
            function helper(x) { return x * 2; }
            return function run(n) {
                let sum = 0;
                for (let i = 0; i < n; i++) {
                    total = total + helper(1) + biasObj.b;
                    sum = sum + total;
                }
                return sum;
            };
        }
        let fn = makeAcc(5, { b: 3 });
        fn(520);
    ";
    let budget_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 200_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if budget_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 200_000);

    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let interp = budget_script.execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&budget_script, budget).map(|r| r.value);
        assert_eq!(
            jit, interp,
            "exact scope budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_array_element_fast_paths_osr_length_and_captured_loops_match_interpreter() {
    let source = "
        function fillAndSum(arr, n) {
            for (let i = 0; i < n; i++) {
                arr[i] = i * 3 + 1;
            }
            let sum = 0;
            for (let j = 0; j < arr.length; j++) {
                let v = arr[j];
                arr[j] = v + 2;
                sum += arr[j];
            }
            return sum;
        }

        function hotOsrArrayLoop(arr) {
            let acc = 0;
            for (let i = 0; i < arr.length; i++) {
                acc += arr[i];
                arr[i] = arr[i] + 1;
            }
            return acc;
        }

        function capturedLoopClosures(arr) {
            let fns = [];
            for (let i = 0; i < arr.length; i++) {
                let idx = i;
                fns[i] = function (scale) {
                    return arr[idx] * scale + idx;
                };
            }
            let total = 0;
            for (let k = 0; k < fns.length; k++) {
                total += fns[k](2);
            }
            return total;
        }

        let a = [];
        let first = fillAndSum(a, 80);
        let second = fillAndSum(a, 80);

        let big = [];
        for (let k = 0; k < 560; k++) {
            big[k] = (k % 17) - 5;
        }
        let osr1 = hotOsrArrayLoop(big);
        let osr2 = hotOsrArrayLoop(big);

        let small = [4, 7, 11, 15, 19, 23, 27, 31];
        let cap = 0;
        for (let r = 0; r < 40; r++) {
            cap += capturedLoopClosures(small);
        }
        first + second + osr1 + osr2 + cap + a.length + big[559];
    ";
    let interp_script = compile_js(source);
    let interp = interp_script
        .execute_interpreted_value(2_000_000)
        .expect("interpreter ok");
    let jit_script = compile_js(source);
    let jit = execute_script_with_baseline(&jit_script, 2_000_000).expect("baseline ok");

    assert_eq!(jit.value, interp);
    assert!(
        jit.stats.compiled_blocks >= 2,
        "expected compiled array loop functions: {:?}",
        jit.stats
    );
    assert!(
        jit.stats.native_osr_entries >= 1,
        "expected OSR entry on hot array loop: {:?}",
        jit.stats
    );
    assert!(
        jit.stats.array_index_hits
            + jit.stats.array_native.gets
            + jit.stats.array_native.lengths
            + jit.stats.array_native.stores
            + jit.stats.array_native.appends
            + jit.stats.array_native.shrinks
            >= 500,
        "expected dense array element fast-path hits: {:?}",
        jit.stats
    );
    assert!(
        jit.stats.property_cache_hits + jit.stats.array_native.lengths >= 300,
        "expected arr.length fast-path hits: {:?}",
        jit.stats
    );
    assert_eq!(
        jit.stats.array_index_invalidations, 0,
        "dense ordinary array loops should not invalidate: {:?}",
        jit.stats
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn array_holes_prototypes_invalidations_exceptions_gc_and_exact_budgets() {
    let source = "
        'use strict';
        let log = 0;

        function readLoop(arr, n) {
            let sum = 0;
            for (let i = 0; i < n; i++) {
                let v = arr[i];
                if (v !== undefined) sum += v;
            }
            return sum;
        }

        function writeLoop(arr, n, delta) {
            for (let i = 0; i < n; i++) {
                arr[i] = i + delta;
            }
            return arr.length;
        }

        // 1. Warm dense read and write sites.
        let dense = [1, 2, 3, 4, 5, 6, 7, 8];
        let total = 0;
        for (let r = 0; r < 60; r++) {
            total += readLoop(dense, 8);
            writeLoop(dense, 8, r);
        }

        // 2. Holes with clean prototypes: miss on hole, keep hitting dense elements.
        let holey = [10, , 30, , 50];
        total += readLoop(holey, 5);

        // 3. Prototype indexed getter/setter triggers invalidation and runs JS hooks.
        Object.defineProperty(Array.prototype, 1, {
            configurable: true,
            get() { log += 7; return 700; },
            set(v) { log += v; }
        });
        total += readLoop(holey, 5);
        let target = [];
        target[0] = 1;
        writeLoop(target, 3, 10);
        delete Array.prototype[1];

        // 4. Object.prototype indexed property invalidation on write to hole.
        Object.defineProperty(Object.prototype, 2, {
            configurable: true,
            get() { log += 13; return 1300; },
            set(v) { log += v * 2; }
        });
        let target2 = [1, 2];
        writeLoop(target2, 4, 5);
        delete Object.prototype[2];

        // 5. Own accessor element invalidates and runs getter/setter.
        let accArr = [1, 2, 3];
        let backing = 9;
        Object.defineProperty(accArr, 1, {
            configurable: true,
            enumerable: true,
            get() { log += 3; return backing; },
            set(v) { backing = v + 100; }
        });
        total += readLoop(accArr, 3);
        writeLoop(accArr, 3, 2);
        total += backing;

        // 6. Frozen, read-only, non-writable length, and non-extensible throws in strict mode.
        let frozen = Object.freeze([10, 20, 30]);
        let caught = 0;
        try { writeLoop(frozen, 2, 1); } catch (e) { caught += 1; }

        let sealed = Object.preventExtensions([1, 2]);
        try { writeLoop(sealed, 3, 1); } catch (e) { caught += 2; }

        let fixedLen = [1, 2];
        Object.defineProperty(fixedLen, 'length', { writable: false });
        try { writeLoop(fixedLen, 3, 1); } catch (e) { caught += 4; }

        // 7. Proxy, TypedArray, and String-wrapper prototype fallbacks.
        let pReads = 0;
        let proxy = new Proxy([5, 6, 7], {
            get(t, k, r) {
                if (k === '0' || k === '1' || k === '2') pReads++;
                return Reflect.get(t, k, r);
            }
        });
        total += readLoop(proxy, 3);

        let ta = new Int32Array([11, 22, 33]);
        total += readLoop(ta, 3);
        writeLoop(ta, 3, 4);
        total += ta[2];

        let strProto = [];
        Object.setPrototypeOf(strProto, new String('abc'));
        let strElem = strProto[1];

        // 8. GC churn: allocate fresh objects inside array write loop.
        let objs = [];
        for (let i = 0; i < 60; i++) {
            objs[i] = { v: i };
        }
        let gcSum = 0;
        for (let i = 0; i < objs.length; i++) {
            gcSum += objs[i].v;
        }

        total + log + caught * 1000 + pReads * 10 + gcSum + (strElem === 'b' ? 1 : 0);
    ";
    let interp_script = compile_js(source);
    let interp = interp_script
        .execute_interpreted_value(2_000_000)
        .expect("interpreter ok");
    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let jit_value = tier.execute_value(2_000_000).expect("baseline ok");

    assert_eq!(jit_value, interp);
    assert_eq!(tier.refusal(Some(0)), None, "readLoop should compile");
    assert_eq!(tier.refusal(Some(1)), None, "writeLoop should compile");
    let stats = tier.stats();
    assert!(
        stats.array_index_hits
            + stats.array_native.gets
            + stats.array_native.lengths
            + stats.array_native.stores
            + stats.array_native.appends
            + stats.array_native.shrinks
            >= 100,
        "expected dense array hits before invalidation: {stats:?}"
    );
    assert!(
        stats.array_index_invalidations >= 2,
        "expected invalidations on prototype/accessor/frozen array sites: {stats:?}"
    );
    assert!(
        stats.array_index_misses >= 10,
        "expected misses on holes/proxy/typed-array/invalidated sites: {stats:?}"
    );

    // Exact instruction budget sweep across dense array OSR + hole/prototype fallback.
    let budget_source = "
        function sumArr(arr) {
            let s = 0;
            for (let i = 0; i < arr.length; i++) {
                arr[i] = arr[i] + 1;
                s += arr[i];
            }
            return s;
        }
        let arr = [];
        for (let k = 0; k < 24; k++) arr[k] = k;
        let out = 0;
        for (let r = 0; r < 15; r++) {
            out += sumArr(arr);
        }
        out;
    ";
    let budget_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if budget_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);

    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let interp = budget_script.execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&budget_script, budget).map(|r| r.value);
        assert_eq!(
            jit, interp,
            "exact array budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn multi_loop_osr_and_slow_exit_reentry_never_replay_side_effects_and_match_budgets() {
    let source = "
        function twoStageOsr(n1, n2) {
            let a = 0;
            for (let i = 0; i < n1; i++) {
                a += i;
            }
            let b = 0;
            for (let j = 0; j < n2; j++) {
                b += j * 3;
            }
            return a + b;
        }

        function slowThenHotLoop(x, n) {
            let head = x + 5;
            let acc = 0;
            for (let i = 0; i < n; i++) {
                acc += i;
            }
            return typeof head === 'string' ? head + ':' + acc : head + acc;
        }

        // First loop is short (20 < 500), second loop is long (700 > 500) -> OSR on loop #2!
        let r1 = twoStageOsr(20, 700);
        // Warm slowThenHotLoop with integers first so it compiles cleanly.
        let warm = 0;
        for (let k = 0; k < 55; k++) {
            warm += slowThenHotLoop(k, 4);
        }

        // Now pass an object with observable valueOf() + a string: each slow-exits at `x + 5`,
        // runs valueOf()/concat strictly ONCE in the interpreter, and re-enters native code
        // at SlowResume to execute the loop natively without replaying `x + 5`!
        let valueOfCalls = 0;
        let boxObj = {
            valueOf() {
                valueOfCalls++;
                return 40;
            }
        };
        let r2 = slowThenHotLoop(boxObj, 25);
        let r3 = slowThenHotLoop('hi', 10);

        '' + r1 + '|' + warm + '|' + r2 + '|' + valueOfCalls + '|' + r3;
    ";
    let interp_script = compile_js(source);
    let interp = interp_script
        .execute_interpreted_value(2_000_000)
        .expect("interpreter ok");
    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let jit_val = tier.execute_value(2_000_000).expect("baseline ok");

    assert_eq!(jit_val, interp);
    assert_eq!(tier.refusal(Some(0)), None, "twoStageOsr must compile");
    assert_eq!(tier.refusal(Some(1)), None, "slowThenHotLoop must compile");
    let stats = tier.stats();
    assert!(
        stats.native_osr_entries >= 1,
        "expected OSR on second loop in twoStageOsr: {stats:?}"
    );
    assert!(
        stats.slow_exits >= 2,
        "expected slow exits on valueOf object + string: {stats:?}"
    );
    assert!(
        stats.native_slow_resumes >= 2,
        "expected native slow-exit continuations without replay: {stats:?}"
    );

    // Exact instruction budget sweep across slow-exit re-entry (object valueOf + string + loop).
    let budget_source = "
        function step(x, n) {
            let base = x + 3;
            let s = 0;
            for (let i = 0; i < n; i++) s += i;
            return base + s;
        }
        let acc = 0;
        for (let k = 0; k < 45; k++) acc += step(k, 4);
        let hits = 0;
        let o = { valueOf() { hits++; return 7; } };
        acc + step(o, 6) + hits * 100;
    ";
    let probe_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 120_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 120_000);

    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(150);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(109) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_script = compile_js(budget_source);
        let j_script = compile_js(budget_source);
        let interp_res = i_script.execute_interpreted_value(budget);
        let jit_res = execute_script_with_baseline(&j_script, budget).map(|r| r.value);
        assert_eq!(
            jit_res, interp_res,
            "exact slow-resume budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn try_catch_finally_abrupt_completion_through_calls_getters_and_throws_match_interpreter() {
    let source = "
        'use strict';
        let finRuns = 0;
        let getterRuns = 0;
        let setterRuns = 0;
        let calleeRuns = 0;

        function maybeThrowCallee(x) {
            calleeRuns++;
            if (x < 0) throw x * -10;
            return x + 5;
        }

        function guardCallAndProp(obj, arr, x) {
            let out = 0;
            try {
                let a = maybeThrowCallee(x);
                let b = obj.val;
                arr[0] = a + b;
                if (x === 7) throw 777;
                out = a + b + arr[0];
            } catch (e) {
                out = typeof e === 'number' ? e : 900;
            } finally {
                finRuns++;
            }
            return out;
        }

        function unwindMiddle(obj, arr, x) {
            let v = maybeThrowCallee(x);
            let p = obj.val;
            arr[0] = v + p;
            return v + p;
        }

        function outerCatch(obj, arr, x) {
            try {
                return unwindMiddle(obj, arr, x);
            } catch (e) {
                return typeof e === 'number' ? e + 1 : 500;
            } finally {
                finRuns += 2;
            }
        }

        let plain = { val: 3 };
        let buf = [0];
        let acc = 0;
        // Warm all functions into Baseline native code.
        for (let i = 0; i < 65; i++) {
            acc += guardCallAndProp(plain, buf, i % 5);
            acc += outerCatch(plain, buf, i % 4);
        }

        // 1. Direct `op_throw` inside compiled try/catch/finally.
        acc += guardCallAndProp(plain, buf, 7);

        // 2. Callee throws inside compiled try/catch/finally (must not replay callee).
        acc += guardCallAndProp(plain, buf, -3);

        // 3. Throwing getter inside compiled try/catch/finally (must run getter strictly once).
        let throwGet = {
            get val() {
                getterRuns++;
                throw 42;
            }
        };
        acc += guardCallAndProp(throwGet, buf, 2);
        acc += outerCatch(throwGet, buf, 2);

        // 4. Throwing setter on property write inside compiled try/catch/finally.
        let throwSet = {
            set x(v) {
                setterRuns++;
                throw v + 1;
            }
        };
        function setGuard(o, v) {
            let r = 0;
            try {
                o.x = v;
                r = v;
            } catch (e) {
                r = e;
            } finally {
                finRuns += 3;
            }
            return r;
        }
        let normalBox = { x: 0 };
        for (let i = 0; i < 60; i++) {
            acc += setGuard(normalBox, i);
        }
        acc += setGuard(throwSet, 19);

        // 5. Strict frozen array write throws inside compiled try/catch/finally.
        let frozen = Object.freeze([1]);
        acc += guardCallAndProp(plain, frozen, 1);
        acc += outerCatch(plain, frozen, 1);

        // 6. Hot loop OSR inside try/finally.
        function osrTryFinally(n) {
            let s = 0;
            try {
                for (let i = 0; i < n; i++) {
                    s += i;
                }
                return s;
            } finally {
                finRuns += 5;
            }
        }
        acc += osrTryFinally(620);

        '' + acc + '|' + finRuns + '|' + getterRuns + '|' + setterRuns + '|' + calleeRuns;
    ";
    let interp_script = compile_js(source);
    let interp = interp_script
        .execute_interpreted_value(2_000_000)
        .expect("interpreter ok");
    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let jit_val = tier.execute_value(2_000_000).expect("baseline ok");

    assert_eq!(jit_val, interp);
    // guardCallAndProp (1), outerCatch (3), setGuard (6), osrTryFinally (7) have handlers and compile!
    assert!(
        tier.compiled_block(Some(1))
            .is_some_and(|b| b.has_exception_handlers()),
        "guardCallAndProp should compile with handlers: {:?}",
        tier.refusal(Some(1))
    );
    assert!(
        tier.compiled_block(Some(3))
            .is_some_and(|b| b.has_exception_handlers()),
        "outerCatch should compile with handlers: {:?}",
        tier.refusal(Some(3))
    );
    let stats = tier.stats();
    assert!(
        stats.abrupt_completions >= 6,
        "expected tracked abrupt completions across throws/calls/getters/setters/frozen: {stats:?}"
    );
    assert!(
        stats.native_osr_entries >= 1,
        "expected OSR inside try/finally loop: {stats:?}"
    );

    // Exact instruction budget sweep across compiled try/catch/finally + throwing call/getter.
    let budget_source = "
        function boom(x) {
            if (x === 3) throw 99;
            return x + 1;
        }
        function run(x) {
            let r = 0;
            try {
                r = boom(x);
            } catch (e) {
                r = e;
            } finally {
                r = r + 10;
            }
            return r;
        }
        let sum = 0;
        for (let i = 0; i < 45; i++) {
            sum += run(i % 5);
        }
        sum;
    ";
    let probe_script = compile_js(budget_source);
    let mut low = 0usize;
    let mut high = 120_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe_script.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 120_000);

    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(101) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_script = compile_js(budget_source);
        let j_script = compile_js(budget_source);
        let interp_res = i_script.execute_interpreted_value(budget);
        let jit_res = execute_script_with_baseline(&j_script, budget).map(|r| r.value);
        assert_eq!(
            jit_res, interp_res,
            "exact try/catch/finally budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn per_block_transition_counters_jettison_recompilation_and_retirement_preserve_semantics() {
    use jsc_rs::baseline::JettisonReason;

    // 1. Explicit invalidation/jettison + recompilation across two executions of the same tier.
    let explicit_src = "
        function work(o, a, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                a[i] = i + o.k;
                s += a[i];
            }
            return s;
        }
        let obj = { k: 3 };
        let arr = [];
        let out = 0;
        for (let r = 0; r < 20; r++) {
            out += work(obj, arr, 30);
        }
        out;
    ";
    let interp_script = compile_js(explicit_src);
    let expected = interp_script
        .execute_interpreted_value(1_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(explicit_src);
    let mut tier = BaselineTier::new(&jit_script);
    let run1 = tier.execute_value(1_000_000).expect("baseline run 1 ok");
    assert_eq!(run1, expected);

    let b0 = tier
        .block_stats(Some(0))
        .expect("per-block counters for work")
        .clone();
    assert_eq!(b0.generation, 1);
    assert_eq!(b0.compilations, 1);
    assert_eq!(b0.recompilations, 0);
    assert_eq!(b0.jettisons, 0);
    assert!(b0.entries + b0.osr_entries >= 1);
    // Dense loads completed natively never reach the host index cache.
    assert!(b0.array_index_hits + tier.stats().array_native.gets >= 100);
    assert!(b0.property_cache_hits >= 100);

    // Aggregate BaselineStats equals the sum of per-block counters.
    let sum_entries: usize = tier.all_block_stats().values().map(|c| c.entries).sum();
    let sum_array_hits: usize = tier
        .all_block_stats()
        .values()
        .map(|c| c.array_index_hits)
        .sum();
    assert_eq!(sum_entries, tier.stats().native_entries);
    assert_eq!(sum_array_hits, tier.stats().array_index_hits);

    // Explicitly jettison block 0, verify unmapped + jettisoned state, then recompile & re-run!
    assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
    assert!(tier.compiled_block(Some(0)).is_none());
    assert!(tier.is_jettisoned(Some(0)));
    assert!(!tier.is_retired(Some(0)));
    assert_eq!(
        tier.block_stats(Some(0)).unwrap().last_jettison,
        Some(JettisonReason::Explicit)
    );
    assert_eq!(tier.recompile_block(Some(0)), Ok(true));
    assert!(tier.compiled_block(Some(0)).is_some());
    assert!(!tier.is_jettisoned(Some(0)));
    assert_eq!(tier.block_stats(Some(0)).unwrap().generation, 2);
    assert_eq!(tier.block_stats(Some(0)).unwrap().recompilations, 1);

    let run2 = tier.execute_value(1_000_000).expect("baseline run 2 ok");
    assert_eq!(run2, expected);
    assert_eq!(tier.stats().jettisons, 1);
    assert_eq!(tier.stats().recompilations, 1);

    // 2. Automatic jettison -> cooldown -> recompilation -> retirement on sustained slow exits,
    //    including an active recursive/callback frame that triggers jettison mid-call!
    let thrash_src = "
        function polyAdd(a, b) {
            let r = a + b;
            return r;
        }
        function caller(x, n) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                let v = polyAdd(x, i);
                acc = typeof v === 'string' ? acc + v.length : acc + v;
            }
            return acc;
        }
        // Warm both polyAdd and caller on Int32.
        let total = 0;
        for (let k = 0; k < 60; k++) {
            total += caller(k, 4);
        }
        // Now trigger sustained string slow exits across 150 calls -> multiple auto-jettisons,
        // cooldowns, recompilations, and clean retirement without thrashing or losing precision.
        total += caller('prefix', 150);
        // After retirement, numeric calls continue cleanly with exact semantics.
        total += caller(5, 20);
        total;
    ";
    let t_interp_script = compile_js(thrash_src);
    let t_expected = t_interp_script
        .execute_interpreted_value(2_000_000)
        .expect("thrash interp ok");
    let t_jit_script = compile_js(thrash_src);
    let mut t_tier = BaselineTier::new(&t_jit_script);
    let t_actual = t_tier.execute_value(2_000_000).expect("thrash baseline ok");
    assert_eq!(t_actual, t_expected);

    let poly_stats = t_tier
        .block_stats(Some(0))
        .expect("per-block stats for polyAdd");
    assert!(
        poly_stats.jettisons >= 3,
        "expected repeated auto-jettisons up to retirement: {poly_stats:?}"
    );
    assert_eq!(
        poly_stats.recompilations, 2,
        "expected bounded recompilation cap: {poly_stats:?}"
    );
    assert_eq!(
        poly_stats.last_jettison,
        Some(JettisonReason::ExcessiveSlowExits)
    );
    assert!(
        t_tier.is_retired(Some(0)),
        "expected chronically slow-exiting block to retire cleanly: {poly_stats:?}"
    );
    assert_eq!(
        t_tier.stats().jettisons,
        poly_stats.jettisons + t_tier.block_stats(Some(1)).map_or(0, |b| b.jettisons)
    );

    // Exact budget parity across auto-jettison and recompilation.
    let mut low = 0usize;
    let mut high = 300_000usize;
    let probe = compile_js(thrash_src);
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    for budget in [
        0,
        15,
        min_budget / 3,
        (min_budget * 2) / 3,
        min_budget - 10,
        min_budget - 1,
        min_budget,
        min_budget + 1,
    ] {
        let i_s = compile_js(thrash_src);
        let j_s = compile_js(thrash_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "jettison budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_monomorphic_script_calls_preserve_lexical_env_receiver_args_slow_exits_exceptions_and_jettison()
 {
    use jsc_rs::baseline::{CallSiteState, JettisonReason};

    let source = "
        'use strict';
        let sideEffects = 0;

        // 1. Direct static script callee + missing/extra arguments + callee slow exit.
        function directCallee(a, b) {
            sideEffects++;
            let second = b === undefined ? 10 : b;
            let combined = a + second;
            return b === 5 ? combined.length : combined;
        }

        // 1b. Interpreter-only callee verifying extra/missing `arguments.length` from Baseline caller.
        function countArgs(a, b) {
            sideEffects++;
            return arguments.length * 10 + (a === undefined ? 0 : a) + (b === undefined ? 0 : b);
        }

        // 2. Method callee verifying receiver `this`.
        function methodCallee(delta) {
            sideEffects++;
            return this.base + delta;
        }

        // 3. Closure factory verifying distinct lexical environments sharing one callee_index.
        function makeScaler(factor) {
            let bias = factor * 2;
            return function scale(v) {
                sideEffects++;
                return v * factor + bias;
            };
        }

        // 4. Throwing callee inside nested try/catch/finally.
        function mayThrow(x) {
            sideEffects++;
            if (x < 0) throw x * -7;
            return x + 3;
        }

        // 5. Generator excluded callee (must stay on interpreter fallback).
        function* genCallee(seed) {
            yield seed + 1;
            yield seed + 2;
        }

        function driver(obj, fn, gen, n) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                // Direct monomorphic calls with missing (1 arg) and extra (4 args) arguments.
                acc += directCallee(i);
                acc += directCallee(i, 2, 99, 100);
                // Baseline caller -> interpreter callee verifying `arguments.length` on missing/extra args.
                acc += countArgs(i);
                acc += countArgs(i, 2, 99, 100);
                // Method monomorphic call preserving `this === obj`.
                acc += obj.m(i % 5);
                // Closure monomorphic call preserving lexical environment.
                acc += fn(i % 4);
                // Nested try/catch/finally over monomorphic call.
                try {
                    acc += mayThrow(i === 10 ? -3 : (i % 6));
                } catch (e) {
                    acc += e;
                } finally {
                    acc += 1;
                }
            }
            // Callee interpreter slow exit (string arg) returning to Baseline without replay.
            acc += directCallee('hello', 5);
            // Excluded generator callee falls back cleanly.
            let it = gen(4);
            acc += it.next().value + it.next().value;
            return acc;
        }

        // Recursive monomorphic call + catchable stack overflow.
        function fib(n) {
            if (n <= 1) return n;
            return fib(n - 1) + fib(n - 2);
        }

        let box = { base: 100, m: methodCallee };
        let s1 = makeScaler(3);
        let s2 = makeScaler(5);
        let total = 0;
        for (let r = 0; r < 24; r++) {
            // Alternate closure instances of the same script function (`scale`) + allocate GC churn.
            let fresh = { pad: [r, r + 1, r + 2] };
            let scaler = (r % 2 === 0) ? s1 : s2;
            total += driver(box, scaler, genCallee, 20) + fresh.pad[1];
        }
        // Getter returning closure + throwing getter caught around call.
        let getterHits = 0;
        let carrier = {
            get fn() {
                getterHits++;
                return s1;
            }
        };
        total += driver(box, carrier.fn, genCallee, 15);
        total += fib(12);
        '' + total + '|' + sideEffects + '|' + getterHits;
    ";
    let interp_script = compile_js(source);
    let expected = interp_script
        .execute_interpreted_value(6_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(6_000_000).expect("baseline ok");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.compiled_blocks >= 5,
        "expected driver + direct/method/closure/throwing/fib blocks to compile: {stats:?}"
    );
    assert!(
        stats.call_ic_hits >= 1500,
        "expected monomorphic call IC hits across direct/method/closure/recursive calls: {stats:?}"
    );
    assert!(
        stats.call_ic_misses >= 10,
        "expected cold link misses + excluded generator misses: {stats:?}"
    );
    assert_eq!(
        stats.call_ic_invalidations, 0,
        "monomorphic sites should stay linked without invalidation: {stats:?}"
    );
    assert!(
        tier.all_call_site_feedback()
            .values()
            .filter(|fb| fb.state == CallSiteState::Monomorphic && fb.hits >= 20)
            .count()
            >= 5,
        "expected multiple Monomorphic call feedback entries: {:?}",
        tier.all_call_site_feedback()
    );

    // Explicitly jettison a linked callee (`directCallee` = function 0) and verify incoming
    // call-site links are unlinked (`call_ic_invalidations >= 1`), then recompile & re-run cleanly.
    assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
    assert!(
        tier.stats().call_ic_invalidations >= 1,
        "jettisoning a linked callee must unlink incoming call sites: {:?}",
        tier.stats()
    );
    assert_eq!(tier.recompile_block(Some(0)), Ok(true));
    let rerun = tier.execute_value(6_000_000).expect("baseline rerun ok");
    assert_eq!(rerun, expected);

    // Exact budget parity sweep over monomorphic calls + missing/extra args + interpreter callee.
    let budget_src = "
        function leaf(a, b) {
            let rhs = b === undefined ? 4 : b;
            return a + rhs;
        }
        function countArgs(a, b) {
            return arguments.length + a + (b === undefined ? 0 : b);
        }
        function caller(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s += leaf(i);
                s += countArgs(i, 2, 9);
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 24; r++) acc += caller(12);
        acc;
    ";
    let probe = compile_js(budget_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(budget_src);
        let j_s = compile_js(budget_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "monomorphic call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_polymorphic_call_sites_megamorphic_invalidation_gc_and_exact_budgets() {
    use jsc_rs::baseline::{CallSiteState, JettisonReason};

    let source = "
        'use strict';
        let calls = 0;

        function f1(x, y) { calls++; return x + (y === undefined ? 1 : y); }
        function f2(x) { calls++; return x * 2 + 2; }
        function f3(x, y) { calls++; return this.bias + x + y; }
        function makeF4(k) {
            let captured = k * 3;
            return function f4(x) { calls++; return captured + x; };
        }
        function f5(x) { calls++; return x + 50; }
        function f6(x) { calls++; return x + 60; }
        function* excludedGen(x) { yield x + 100; }

        // 4-way polymorphic method call site (stays Polymorphic and hits fast path).
        function poly4(obj, x) {
            return obj.invoke(x, 2);
        }
        // 3-target polymorphic closure/direct call site (with ephemeral closure instances).
        function polyDispatch(fn, x) {
            return fn(x);
        }

        // 5-way megamorphic call site (overflows to Megamorphic and falls back cleanly).
        function megaDispatch(fn, x) {
            return fn(x);
        }

        // Polymorphic site later invalidated by excluded callees (generator, Proxy, bound, non-callable).
        function guardedSite(fn, x) {
            let res = 0;
            try {
                let v = fn(x);
                res = (v >= 0 || v < 0) ? v : 7;
            } catch (e) {
                res = 900;
            } finally {
                res += 1;
            }
            return res;
        }

        let o1 = { bias: 10, invoke: f1 };
        let o2 = { bias: 20, invoke: f2 };
        let o3 = { bias: 30, invoke: f3 };
        let f4a = makeF4(4);
        let f4b = makeF4(7);
        let o4 = { bias: 40, invoke: f4a };
        let objs = [o1, o2, o3, o4];
        let fns4 = [f1, f2, f4a, f4b];
        let fns5 = [f1, f2, f4a, f5, f6];

        let total = 0;
        // Warm poly4, polyDispatch, megaDispatch, and guardedSite.
        for (let i = 0; i < 160; i++) {
            // Allocate short-lived closures and objects to exercise GC rooting.
            let ephemeral = makeF4(i % 5);
            let o = objs[i % 4];
            total += poly4(o, i % 7);
            total += polyDispatch(fns4[i % 3], i % 9);
            total += polyDispatch(ephemeral, i % 5);
            total += megaDispatch(fns5[i % 5], i % 6);
            total += guardedSite((i % 2 === 0) ? f2 : f5, i % 8);
        }

        // Trigger excluded-callee invalidations on `guardedSite`: generator, Proxy, bound, non-callable.
        let proxyCalls = 0;
        let proxyFn = new Proxy(f2, {
            apply(target, thisArg, argList) {
                proxyCalls++;
                return target.apply(thisArg, argList);
            }
        });
        let boundFn = f2.bind(null, 10);
        total += guardedSite(excludedGen, 5);
        total += guardedSite(proxyFn, 6);
        total += guardedSite(boundFn, 7);
        total += guardedSite(123, 8);
        // After excluded fallbacks, normal script calls still re-link and work cleanly!
        for (let i = 0; i < 20; i++) {
            total += guardedSite((i % 2 === 0) ? f2 : f5, i);
        }

        '' + total + '|' + calls + '|' + proxyCalls;
    ";

    let interp_script = compile_js(source);
    let expected = interp_script
        .execute_interpreted_value(6_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(6_000_000).expect("baseline ok");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.call_ic_polymorphic_hits >= 200,
        "expected guarded polymorphic call hits: {stats:?}"
    );
    assert!(
        stats.call_ic_invalidations >= 2,
        "expected megamorphic + excluded-callee invalidations: {stats:?}"
    );
    assert!(
        tier.all_call_site_feedback()
            .values()
            .any(|fb| fb.state == CallSiteState::Polymorphic && fb.polymorphic_hits >= 50),
        "expected Polymorphic call-site feedback: {:?}",
        tier.all_call_site_feedback()
    );
    assert!(
        tier.all_call_site_feedback()
            .values()
            .any(|fb| fb.state == CallSiteState::Megamorphic),
        "expected Megamorphic overflow on 5-way call site: {:?}",
        tier.all_call_site_feedback()
    );

    // Jettison one target (`f2` = function 1) inside polymorphic sites and verify unlinking + rerun!
    assert!(tier.invalidate_block(Some(1), JettisonReason::Explicit));
    let inv_after = tier.stats().call_ic_invalidations;
    assert!(
        inv_after >= 3,
        "expected polymorphic sites targeting f2 to unlink: {:?}",
        tier.stats()
    );
    assert_eq!(tier.recompile_block(Some(1)), Ok(true));
    let rerun = tier.execute_value(6_000_000).expect("rerun ok");
    assert_eq!(rerun, expected);

    // Exact instruction budget sweep across 4-way polymorphic call loop + try/catch/finally.
    let budget_src = "
        function a(x) { return x + 1; }
        function b(x) { return x * 2; }
        function c(x) { if (x === 3) throw 19; return x + 5; }
        function d(x) { return x + 7; }
        function run(fns, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                try {
                    s += fns[i % 4](i % 5);
                } catch (e) {
                    s += e;
                }
            }
            return s;
        }
        let fns = [a, b, c, d];
        let total = 0;
        for (let r = 0; r < 18; r++) total += run(fns, 12);
        total;
    ";
    let probe = compile_js(budget_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(budget_src);
        let j_s = compile_js(budget_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "polymorphic call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_construct_sites_new_target_prototype_watch_returns_and_exact_budgets() {
    use jsc_rs::baseline::{CallSiteState, JettisonReason};

    let source = "
        'use strict';
        let constructed = 0;
        let protoGetters = 0;
        let proxyConstructs = 0;
        let finHits = 0;

        function Point(x, y, mode) {
            constructed++;
            this.x = x;
            this.y = y;
            this.nt = new.target;
            if (mode === 1) return { x: x * 10, y: y * 10, custom: 1 };
            if (mode === 2) return 42;
            if (mode === 3) return 'ignored';
            if (mode === 4) return null;
            if (mode === 5) throw 73;
        }
        Point.prototype.tag = 100;

        function Vec(x, y) {
            constructed++;
            this.x = x + 1;
            this.y = y + 2;
        }
        Vec.prototype.tag = 200;

        function Pair(x, y) {
            constructed++;
            this.x = x * 2;
            this.y = y * 3;
        }
        Pair.prototype.tag = 300;

        function Box(x, y) {
            constructed++;
            let acc = x;
            for (let i = 0; i < y; i++) acc += i;
            this.x = acc;
            this.y = y;
        }
        Box.prototype.tag = 400;

        function OsrBox(x, n) {
            constructed++;
            let acc = x;
            for (let i = 0; i < n; i++) acc += i;
            this.x = acc;
        }
        OsrBox.prototype.tag = 450;

        function SubTarget() {}
        SubTarget.prototype.tag = 555;

        function monoMake(C, x, y, mode) {
            let out = 0;
            try {
                let obj = new C(x, y, mode);
                if (mode === 1) {
                    out = obj.x + obj.y + obj.custom;
                } else {
                    out = obj.x + obj.y + (obj.tag | 0);
                }
            } catch (e) {
                out = typeof e === 'number' ? e : 999;
            } finally {
                finHits++;
            }
            return out;
        }

        function polyMake(C, x, y) {
            let obj = new C(x, y, 0);
            return obj.x + obj.y + obj.tag;
        }

        function reflectMake(C, x, y, NT) {
            let obj = Reflect.construct(C, [x, y, 0], NT);
            return obj.x + obj.y + obj.tag + (obj.nt === NT ? 1 : 0);
        }

        let ctors = [Point, Vec, Pair, Box];
        let total = 0;
        // Warm monomorphic + 4-way polymorphic construct sites so all 4 constructors promote.
        for (let i = 0; i < 150; i++) {
            total += monoMake(Point, i % 7, i % 5, 0);
            total += polyMake(ctors[i % 4], i % 6, i % 4);
        }
        // Trigger mid-loop OSR inside a cold constructor (`OsrBox`).
        let osrInst = new OsrBox(3, 620);
        total += osrInst.x + osrInst.tag;

        // Object vs primitive returns and constructor throws.
        let rObj = monoMake(Point, 4, 5, 1);
        let rNum = monoMake(Point, 4, 5, 2);
        let rStr = monoMake(Point, 4, 5, 3);
        let rNull = monoMake(Point, 4, 5, 4);
        let rThrow = monoMake(Point, 4, 5, 5);

        // Arbitrary new.target via Reflect.construct and derived subclass.
        let rReflect = 0;
        for (let i = 0; i < 65; i++) {
            rReflect += reflectMake(Point, i % 5, 2, SubTarget);
        }
        class SubPoint extends Point {
            constructor(x, y) {
                super(x, y, 0);
            }
        }
        SubPoint.prototype.tag = 777;
        let subInst = new SubPoint(3, 4);
        let rSub = subInst.x + subInst.y + subInst.tag + (subInst.nt === SubPoint ? 1 : 0);

        // Prototype watch invalidation 1: reassign Point.prototype to a new object.
        let protoV2 = { tag: 888 };
        Point.prototype = protoV2;
        let rProtoV2 = 0;
        for (let i = 0; i < 12; i++) {
            rProtoV2 += monoMake(Point, i, 1, 0);
        }

        // Prototype watch invalidation 2: replace Point.prototype with a primitive -> %Object.prototype%.
        Point.prototype = 123;
        let rProtoPrim = 0;
        for (let i = 0; i < 10; i++) {
            let inst = new Point(i, 2, 0);
            rProtoPrim += inst.x + (Object.getPrototypeOf(inst) === Object.prototype ? 10 : 0);
            total += monoMake(Point, i, 3, 0);
        }

        // Prototype watch invalidation 3: accessor getter on arbitrary new.target.prototype
        // (a bound constructor has no own non-configurable prototype property in ECMAScript).
        let getterNewTarget = Point.bind();
        Object.defineProperty(getterNewTarget, 'prototype', {
            configurable: true,
            get() {
                protoGetters++;
                return protoV2;
            }
        });
        let rGetAfter = reflectMake(Point, 4, 5, getterNewTarget)
            + reflectMake(Point, 6, 7, getterNewTarget);
        let rGetWarm = 0;
        let proxyProtoCtor = new Proxy(Vec, {
            get(target, key, receiver) {
                if (key === 'prototype') {
                    protoGetters++;
                    return protoV2;
                }
                return Reflect.get(target, key, receiver);
            }
        });
        rGetWarm += monoMake(proxyProtoCtor, 4, 5, 0);

        // Excluded construct targets: Proxy construct trap + non-constructor arrow.
        let proxyCtor = new Proxy(Vec, {
            construct(target, args, newTarget) {
                proxyConstructs++;
                return Reflect.construct(target, args, newTarget);
            }
        });
        let rProxy = monoMake(proxyCtor, 6, 7, 0);
        let arrow = (x) => x + 1;
        let rArrow = monoMake(arrow, 6, 7, 0);

        // Restore Point.prototype so rerun is deterministic on the same Script.
        Point.prototype = { tag: 100 };

        '' + total + '|' + rObj + '|' + rNum + '|' + rStr + '|' + rNull + '|' + rThrow
            + '|' + rReflect + '|' + rSub + '|' + rProtoV2 + '|' + rProtoPrim
            + '|' + rGetWarm + '|' + rGetAfter + '|' + rProxy + '|' + rArrow
            + '|' + constructed + '|' + protoGetters + '|' + proxyConstructs + '|' + finHits;
    ";

    let interp_script = compile_js(source);
    let expected = interp_script
        .execute_interpreted_value(8_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(8_000_000).expect("baseline ok");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.construct_ic_hits >= 150,
        "expected guarded construct IC hits: {stats:?}"
    );
    assert!(
        stats.call_ic_polymorphic_hits >= 50,
        "expected polymorphic construct IC hits: {stats:?}"
    );
    assert!(
        stats.construct_ic_invalidations >= 3,
        "expected prototype watch + excluded construct invalidations: {stats:?}"
    );
    assert!(
        stats.native_osr_entries >= 1,
        "expected OSR inside Box constructor: {stats:?}"
    );
    assert!(
        tier.all_call_site_feedback()
            .values()
            .any(|fb| fb.state == CallSiteState::Polymorphic && fb.polymorphic_hits >= 50),
        "expected Polymorphic construct feedback: {:?}",
        tier.all_call_site_feedback()
    );

    // Explicitly jettison compiled constructor `Vec` (function 1) and verify incoming construct sites unlink!
    let inv_before = tier.stats().construct_ic_invalidations;
    assert!(
        tier.invalidate_block(Some(1), JettisonReason::Explicit),
        "expected Vec (function 1) to be compiled"
    );
    assert!(
        tier.stats().construct_ic_invalidations > inv_before,
        "expected construct sites targeting Vec to unlink: {:?}",
        tier.stats()
    );
    assert_eq!(tier.recompile_block(Some(1)), Ok(true));
    let rerun = tier.execute_value(8_000_000).expect("rerun ok");
    assert_eq!(rerun, expected);

    // Exact instruction budget sweep across construct + prototype mutation + try/catch/finally.
    let budget_src = "
        function C(x) {
            this.v = x + 1;
            if (x === 3) throw 19;
            if (x === 4) return { v: 50 };
            return 7;
        }
        C.prototype.k = 10;
        function build(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                if (i === 25) C.prototype = { k: 20 };
                try {
                    let o = new C(i % 5);
                    s += o.v + (o.k === undefined ? 0 : o.k);
                } catch (e) {
                    s += e;
                }
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 14; r++) acc += build(30);
        acc;
    ";
    let probe = compile_js(budget_src);
    let mut low = 0usize;
    let mut high = 400_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 400_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(budget_src);
        let j_s = compile_js(budget_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "construct call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_varargs_spread_calls_and_constructs_no_replay_and_exact_budgets() {
    use jsc_rs::baseline::JettisonReason;

    let source = "
        'use strict';
        let evalLog = 0;
        let iterOpens = 0;
        let iterSteps = 0;
        let elemGetters = 0;
        let finHits = 0;

        function sumArgs(a, b, c, ...rest) {
            let s = (a | 0) + (b | 0) + (c | 0);
            for (let i = 0; i < rest.length; i++) s += rest[i];
            return s;
        }
        function methodSum(a, b, c) {
            return this.base + (a | 0) + (b | 0) + (c | 0);
        }
        function SpreadPoint(x, y, z) {
            this.total = (x | 0) + (y | 0) + (z | 0);
            if (x === -1) return { total: 999, tag: 0 };
            if (x === -2) throw 61;
        }
        SpreadPoint.prototype.tag = 50;

        function head(x) { evalLog++; return x + 1; }
        function tail(x) { evalLog += 10; return x + 2; }

        function spreadCall(fn, x, arr) {
            let out = 0;
            try {
                out = fn(head(x), ...arr, tail(x));
            } catch (e) {
                out = typeof e === 'number' ? e : 888;
            } finally {
                finHits++;
            }
            return out;
        }

        function spreadMethod(obj, arr) {
            return obj.m(...arr);
        }

        function applyCall(fn, recv, list) {
            return fn.apply(recv, list);
        }

        function spreadConstruct(C, arr) {
            let out = 0;
            try {
                let o = new C(...arr);
                out = o.total + o.tag;
            } catch (e) {
                out = typeof e === 'number' ? e : 777;
            } finally {
                finHits++;
            }
            return out;
        }

        function osrSpreadLoop(fn, arr, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s += fn(...arr);
            }
            return s;
        }

        let holder = { base: 100, m: methodSum };
        let dense = [2, 3, 4];
        let total = 0;

        for (let i = 0; i < 80; i++) {
            let ephemeral = [i % 5, (i + 1) % 5, (i + 2) % 5];
            total += spreadCall(sumArgs, i % 4, ephemeral);
            total += spreadMethod(holder, dense);
            total += applyCall(methodSum, holder, dense);
            total += spreadConstruct(SpreadPoint, ephemeral);
        }

        // OSR loop containing a guarded spread call.
        total += osrSpreadLoop(sumArgs, [1, 2, 3], 560);

        // Apply with null and undefined lists (empty args, fast path).
        let rNullApply = applyCall(sumArgs, null, null) + applyCall(sumArgs, undefined, undefined);

        // Apply with holey array, array-like object, and getter element (must fall back cleanly
        // with strictly single getter invocation).
        let holey = [10, , 30];
        let rHoley = applyCall(sumArgs, null, holey);
        let arrayLike = { length: 3, 0: 5, 1: 6, 2: 7 };
        let rArrayLike = applyCall(sumArgs, null, arrayLike);
        let getterArr = [1, 2];
        Object.defineProperty(getterArr, 1, {
            configurable: true,
            get() { elemGetters++; return 25; }
        });
        let rGetterApply = applyCall(sumArgs, null, getterArr);

        // Custom side-effecting iterable spread into both hitting and deopting/throwing callees:
        // iterator open/next + head/tail must NEVER replay on deopt or throw!
        let customIter = {
            [Symbol.iterator]() {
                iterOpens++;
                let k = 0;
                return {
                    next() {
                        iterSteps++;
                        if (k < 2) {
                            k++;
                            return { value: k * 10, done: false };
                        }
                        return { value: undefined, done: true };
                    }
                };
            }
        };
        let rCustomHit = spreadCall(sumArgs, 3, customIter);
        let proxyFn = new Proxy(sumArgs, {
            apply(target, thisArg, args) {
                return target.apply(thisArg, args) + 5;
            }
        });
        let rCustomProxy = spreadCall(proxyFn, 3, customIter);
        let rCustomThrow = spreadCall(123, 3, customIter);

        // Spread construct: object return, throw, and prototype watch invalidation.
        let rCtorObj = spreadConstruct(SpreadPoint, [-1, 2, 3]);
        let rCtorThrow = spreadConstruct(SpreadPoint, [-2, 2, 3]);
        SpreadPoint.prototype = { tag: 500 };
        let rCtorProto = spreadConstruct(SpreadPoint, [4, 5, 6]) + spreadConstruct(SpreadPoint, [1, 2, 3]);
        SpreadPoint.prototype = { tag: 50 };

        '' + total + '|' + rNullApply + '|' + rHoley + '|' + rArrayLike + '|' + rGetterApply
            + '|' + rCustomHit + '|' + rCustomProxy + '|' + rCustomThrow
            + '|' + rCtorObj + '|' + rCtorThrow + '|' + rCtorProto
            + '|' + evalLog + '|' + iterOpens + '|' + iterSteps + '|' + elemGetters + '|' + finHits;
    ";

    let interp_script = compile_js(source);
    let expected = interp_script
        .execute_interpreted_value(12_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(12_000_000).expect("baseline ok");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.varargs_call_hits >= 120,
        "expected guarded varargs call/construct hits: {stats:?}"
    );
    assert!(
        stats.construct_ic_hits >= 30,
        "expected guarded construct varargs hits: {stats:?}"
    );
    assert!(
        stats.construct_ic_invalidations >= 1,
        "expected construct varargs prototype invalidation: {stats:?}"
    );
    assert!(
        stats.varargs_call_misses >= 4,
        "expected varargs cold/slow-path misses: {stats:?}"
    );
    assert!(
        stats.native_osr_entries >= 1,
        "expected OSR inside spread loop: {stats:?}"
    );

    // Explicitly jettison `sumArgs` (function 0) and verify incoming varargs sites unlink + rerun.
    let inv_before = tier.stats().call_ic_invalidations;
    assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
    assert!(
        tier.stats().call_ic_invalidations > inv_before,
        "expected incoming varargs call sites targeting sumArgs to unlink: {:?}",
        tier.stats()
    );
    assert_eq!(tier.recompile_block(Some(0)), Ok(true));
    let rerun = tier.execute_value(12_000_000).expect("rerun ok");
    assert_eq!(rerun, expected);

    // Exact instruction budget sweep across spread calls + apply + construct varargs.
    let budget_src = "
        function add3(a, b, c) { return (a | 0) + (b | 0) + (c | 0); }
        function C(a, b) { this.s = a + b; }
        function run(arr, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s += add3(...arr);
                s += add3.apply(null, arr);
                s += (new C(...arr)).s;
            }
            return s;
        }
        let arr = [2, 3, 4];
        let total = 0;
        for (let r = 0; r < 14; r++) total += run(arr, 12);
        total;
    ";
    let probe = compile_js(budget_src);
    let mut low = 0usize;
    let mut high = 500_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 500_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(budget_src);
        let j_s = compile_js(budget_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "varargs call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_bound_calls_and_bound_constructs_chains_gc_limits_and_exact_budgets() {
    use jsc_rs::baseline::JettisonReason;

    let source = "
        'use strict';
        let proxyApplies = 0;
        let finHits = 0;

        function compute(a, b, c, d) {
            return this.bias + a * 1000 + b * 100 + c * 10 + d;
        }
        function BoundPoint(a, b, c) {
            this.sum = a * 100 + b * 10 + c;
            this.nt = new.target;
            if (c === -1) return { sum: 777, tag: 0 };
            if (c === -2) throw 53;
        }
        BoundPoint.prototype.tag = 40;

        function recOverflow(n) {
            return recBound(n + 1) + 1;
        }
        let recBound = recOverflow.bind(null);

        function callBound(fn, x, y) {
            let out = 0;
            try {
                out = fn(x, y);
            } catch (e) {
                out = typeof e === 'number' ? e : 900;
            } finally {
                finHits++;
            }
            return out;
        }

        function callBoundSpread(fn, arr) {
            return fn(...arr);
        }

        function newBound(C, x) {
            let out = 0;
            try {
                let o = new C(x);
                out = o.sum + o.tag;
            } catch (e) {
                out = typeof e === 'number' ? e : 950;
            } finally {
                finHits++;
            }
            return out;
        }

        function newBoundSpread(C, arr) {
            let o = new C(...arr);
            return o.sum + o.tag;
        }

        let rA = { bias: 7 };
        let rB = { bias: 999 };
        let bSingle = compute.bind(rA, 1, 2);
        let bChain = compute.bind(rA, 1).bind(rB, 2);
        let cSingle = BoundPoint.bind({ ignored: 1 }, 3, 4);
        let cChain = BoundPoint.bind({ ignored: 1 }, 3).bind({ ignored: 2 }, 4);

        let total = 0;
        for (let i = 0; i < 80; i++) {
            // Ephemeral bound functions with heap-allocated receivers exercise GC rooting.
            let ephem = compute.bind({ bias: i % 5 }, 1, 2);
            total += callBound(bSingle, i % 6, 3);
            total += callBound(bChain, i % 6, 4);
            total += callBound(ephem, 2, 5);
            total += callBoundSpread(bChain, [i % 5, 6]);
            total += newBound(cSingle, i % 5);
            total += newBound(cChain, i % 5);
            total += newBoundSpread(cChain, [i % 5]);
        }

        // Arbitrary new.target preserved across Reflect.construct(boundCtor, args, CustomNT).
        function CustomNT() {}
        CustomNT.prototype.tag = 600;
        let rcInst = Reflect.construct(cChain, [5], CustomNT);
        let rReflectBound = rcInst.sum + rcInst.tag + (rcInst.nt === CustomNT ? 1 : 0);

        // Object return, throw, and prototype watch invalidation through bound construct.
        let rCtorObj = newBound(cChain, -1);
        let rCtorThrow = newBound(cChain, -2);
        BoundPoint.prototype = { tag: 800 };
        let rProtoMut = newBound(cChain, 2) + newBound(cChain, 3);
        BoundPoint.prototype = { tag: 40 };

        // Excluded bound callees: bound Proxy, bound native builtin, non-constructible bound arrow.
        let pFn = new Proxy(compute, {
            apply(target, thisArg, args) {
                proxyApplies++;
                return target.apply(thisArg, args) + 1;
            }
        });
        let bProxy = pFn.bind(rA, 1, 2);
        let bNative = Math.max.bind(null, 50);
        let bArrow = ((a, b) => a + b).bind(null, 3);
        let rExcluded = callBound(bProxy, 4, 5) + callBound(bNative, 10, 70) + newBound(bArrow, 4);

        // Re-link after excluded callees so `compute` (fn 0) & `BoundPoint` (fn 1) remain linked.
        for (let i = 0; i < 6; i++) {
            total += callBound(bChain, i, 2);
            total += newBound(cChain, i);
        }

        // Recursive bound call StackOverflow caught cleanly.
        let rOv = 'none';
        try { recBound(0); } catch (e) { rOv = e.name; }

        '' + total + '|' + rReflectBound + '|' + rCtorObj + '|' + rCtorThrow + '|' + rProtoMut
            + '|' + rExcluded + '|' + rOv + '|' + proxyApplies + '|' + finHits;
    ";

    let interp_script = compile_js(source);
    let expected = interp_script
        .execute_interpreted_value(12_000_000)
        .expect("interpreter ok");

    let jit_script = compile_js(source);
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier.execute_value(12_000_000).expect("baseline ok");
    assert_eq!(actual, expected);

    let stats = tier.stats();
    assert!(
        stats.bound_call_hits >= 200,
        "expected guarded bound call & construct hits: {stats:?}"
    );
    assert!(
        stats.construct_ic_hits >= 80,
        "expected guarded bound construct hits: {stats:?}"
    );
    assert!(
        stats.varargs_call_hits >= 80,
        "expected guarded bound varargs hits: {stats:?}"
    );
    assert!(
        stats.bound_call_misses >= 4,
        "expected bound cold + excluded misses: {stats:?}"
    );
    assert!(
        stats.construct_ic_invalidations >= 1,
        "expected bound construct prototype invalidation: {stats:?}"
    );

    // Explicitly jettison unwrapped targets `compute` (fn 0) and `BoundPoint` (fn 1):
    // incoming bound call & bound construct sites must unlink and re-link cleanly on rerun!
    let inv_before = tier.stats().call_ic_invalidations;
    let ctor_inv_before = tier.stats().construct_ic_invalidations;
    assert!(tier.invalidate_block(Some(0), JettisonReason::Explicit));
    assert!(tier.invalidate_block(Some(1), JettisonReason::Explicit));
    assert!(
        tier.stats().call_ic_invalidations > inv_before,
        "expected incoming bound call sites targeting compute to unlink: {:?}",
        tier.stats()
    );
    assert!(
        tier.stats().construct_ic_invalidations > ctor_inv_before,
        "expected incoming bound construct sites targeting BoundPoint to unlink: {:?}",
        tier.stats()
    );
    assert_eq!(tier.recompile_block(Some(0)), Ok(true));
    assert_eq!(tier.recompile_block(Some(1)), Ok(true));
    let rerun = tier.execute_value(12_000_000).expect("rerun ok");
    assert_eq!(rerun, expected);

    // Exact instruction budget sweep across chained bound calls + bound constructs.
    let budget_src = "
        function f(a, b, c) { return this.k + a + b + c; }
        function C(a, b) { this.v = a + b; if (b === 3) throw 17; }
        let fb = f.bind({ k: 5 }, 1).bind({ k: 99 }, 2);
        let cb = C.bind(null, 10);
        function step(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                try {
                    s += fb(i % 4);
                    s += (new cb(i % 4)).v;
                } catch (e) {
                    s += e;
                }
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 14; r++) acc += step(12);
        acc;
    ";
    let probe = compile_js(budget_src);
    let mut low = 0usize;
    let mut high = 500_000usize;
    while low < high {
        let mid = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid).is_ok() {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 500_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(113) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(budget_src);
        let j_s = compile_js(budget_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "bound call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_guarded_native_call_chaining_deopt_stack_overflow_gc_and_budgets() {
    // 1. Target 32x128 (4096-call) hot monomorphic loop chains directly without VM round trips.
    let bench_src = "
        function g(a, b) { return (a + b) & 65535; }
        function f(x) {
            for (var i = 0; i < 128; i++) x = g(x, i);
            return x;
        }
        var warm = 0;
        for (var w = 0; w < 8; w++) warm = f(warm);
        var x = warm;
        for (var r = 0; r < 32; r++) x = f(x);
        x;
    ";
    let interp_bench = compile_js(bench_src)
        .execute_interpreted_value(5_000_000)
        .unwrap();
    let jit_bench_script = compile_js(bench_src);
    let mut bench_tier = BaselineTier::new(&jit_bench_script);
    let jit_bench = bench_tier.execute_value(5_000_000).unwrap();
    assert_eq!(jit_bench, interp_bench);
    let bstats = bench_tier.stats();
    assert!(
        bstats.inlined_call_hits >= 4000,
        "expected >=4000 inlined scalar leaf calls for 32x128 benchmark: {bstats:?}"
    );
    assert_eq!(
        bstats.native_call_handoffs, 0,
        "pure scalar leaf benchmark should avoid call handoffs completely: {bstats:?}"
    );
    assert_eq!(
        bstats.direct_call_chain_deopts, 0,
        "unexpected mid-chain deopt in pure scalar benchmark: {bstats:?}"
    );

    // Explicit invalidation of inlined leaf `g` (fn 0) must cascade and invalidate caller `f`
    // (fn 1); recompiling both restores inlining on rerun.
    assert!(bench_tier.invalidate_block(Some(0), jsc_rs::baseline::JettisonReason::Explicit));
    assert!(
        bench_tier.is_jettisoned(Some(1)),
        "invalidating inlined leaf g must also jettison caller f"
    );
    assert_eq!(bench_tier.recompile_block(Some(0)), Ok(true));
    assert_eq!(bench_tier.recompile_block(Some(1)), Ok(true));
    let inlined_before = bench_tier.stats().inlined_call_hits;
    let rerun = bench_tier.execute_value(5_000_000).unwrap();
    assert_eq!(rerun, interp_bench);
    assert!(
        bench_tier.stats().inlined_call_hits >= inlined_before + 4000,
        "expected scalar leaf inlining to resume after recompilation: {:?}",
        bench_tier.stats()
    );

    // 2. Recursive, mutually recursive, polymorphic 4-way closure chaining, mid-chain slow-exit
    //    deopt without side-effect replay, mid-chain throw with stack trace & try/catch/finally,
    //    mid-chain property handoff + GC rooting, and recursive StackOverflow catchability.
    let full_src = "
        function fib(n) {
            if (n <= 1) return n;
            return fib(n - 1) + fib(n - 2);
        }
        function isEven(n) {
            if (n === 0) return 1;
            return isOdd(n - 1);
        }
        function isOdd(n) {
            if (n === 0) return 0;
            return isEven(n - 1);
        }
        function p0(a, b) { return a + b + 1; }
        function p1(a, b) { return a + b + 2; }
        function p2(a, b) { return a + b + 3; }
        function p3(a, b) { return a + b + 4; }
        function polyLoop(a0, a1, a2, a3, n) {
            var acc = 0;
            for (var i = 0; i < n; i++) {
                var k = i & 3;
                var fn = k === 0 ? a0 : (k === 1 ? a1 : (k === 2 ? a2 : a3));
                acc = acc + fn(i, 5);
            }
            return acc;
        }
        let trace = '';
        function leafMixed(v, box, triggerThrow, doGc) {
            if (triggerThrow) {
                throw new TypeError('midchain:' + v);
            }
            if (doGc) {
                let tmp = { a: v, b: [1, 2, 3] };
                fullGC();
                return tmp.a + box.bias;
            }
            // Triggers string-addition slow exit when v is a string; stays pure Int32 otherwise.
            return v + 10;
        }
        function midMixed(v, box, triggerThrow, doGc) {
            let res = leafMixed(v, box, triggerThrow, doGc);
            return res + 1;
        }
        function outerMixed(v, box, triggerThrow, doGc) {
            let out = 0;
            try {
                out = midMixed(v, box, triggerThrow, doGc);
            } catch (e) {
                trace = trace + 'caught:' + e.name + ':' + e.message + ';';
                out = -7;
            } finally {
                trace = trace + 'fin;';
            }
            return out;
        }
        function blow(n) { return blow(n + 1) + 1; }

        let rFib = fib(14);
        let rPar = 0;
        for (let k = 0; k < 40; k++) rPar = rPar + isEven(20) + isOdd(21);
        let rPoly = polyLoop(p0, p1, p2, p3, 700);

        let box = { bias: 7 };
        let rWarm = 0;
        for (let j = 0; j < 60; j++) {
            rWarm = rWarm + midMixed(j, box, false, false);
        }
        // Trigger mid-chain slow-exit (string + int), mid-chain GC + property handoff,
        // and mid-chain throw caught in outer try/catch/finally.
        let rSlow = midMixed('hi', box, false, false);
        let rGc = midMixed(41, box, false, true);
        let rThrow = outerMixed(9, box, true, false);
        let rAfter = midMixed(12, box, false, false);

        let rOverflow = 0;
        try {
            blow(0);
        } catch (e) {
            if (e.name === 'RangeError') rOverflow = 1;
        }

        print('full', rFib, rPar, rPoly, rWarm, rSlow, rGc, rThrow, rAfter, rOverflow, trace);
        rFib + rPar + rPoly + rWarm + rGc + rThrow + rAfter + rOverflow;
    ";
    let mut interp_out = Vec::new();
    let interp_full = compile_js(full_src)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let jit_full_script = compile_js(full_src);
    let mut jit_out = Vec::new();
    let mut full_tier = BaselineTier::new(&jit_full_script);
    let jit_full = full_tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(jit_full, interp_full);
    assert_eq!(jit_out, interp_out);
    let fstats = full_tier.stats();
    assert!(
        fstats.direct_call_chain_entries >= 1000 && fstats.direct_call_chain_returns >= 1000,
        "expected chained recursive + polymorphic calls: {fstats:?}"
    );
    assert!(
        fstats.direct_call_chain_deopts >= 3,
        "expected mid-chain deopts for slow exit, GC/property, throw, and stack overflow: {fstats:?}"
    );
    assert!(
        fstats.call_ic_polymorphic_hits >= 100,
        "expected polymorphic closure chaining hits: {fstats:?}"
    );

    // 3. Exact instruction-by-instruction budget sweep across chained calls & mid-chain slow exit.
    let sweep_src = "
        function leaf(a, b) { return (a + b) & 65535; }
        function mid(x, y) { return leaf(x, y) + leaf(y, 1); }
        function run(n) {
            var s = 0;
            for (var i = 0; i < n; i++) s = s + mid(i, i + 1);
            return s;
        }
        run(55) + mid('s', 2).length;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "chained call budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn safe_scalar_leaf_inlining_dag_bailout_stack_limit_and_exact_budgets() {
    let source = "
        function clamp(x, lo, hi) {
            if (x < lo) return lo;
            if (x > hi) return hi;
            return x;
        }
        function mix(a, b) {
            let t = (a + b) ^ (a * 3);
            return (t & 65535) - (b >>> 1);
        }
        function neg(x) {
            return -x;
        }
        function mul(a, b) {
            return a * b;
        }
        function withMissing(a, b) {
            if (b === 1) return a + 10;
            return a;
        }
        function driver(n, extra, useString) {
            let acc = 1;
            for (let i = 0; i < n; i++) {
                acc = mix(acc, i);
                acc = clamp(acc, -500, 500);
            }
            let m = withMissing(acc);
            let n0 = neg(extra);
            let nz = mul(-3, extra);
            let s = useString ? mix('a', 1) : mix(acc, 2);
            return m + n0 + (Object.is(nz, -0) ? 1000 : nz) + (useString ? s.length : s);
        }
        function reachLeafAtDepth(d) {
            if (d === 0) return clamp(42, 0, 100);
            return reachLeafAtDepth(d - 1);
        }

        let total = 0;
        for (let k = 0; k < 12; k++) {
            total = total + driver(80, 5, false);
        }
        // Trigger negative-zero bailouts, overflow bailout, double bailout, and string bailout.
        let rNegZero = driver(5, 0, false);
        let rStr = driver(5, 2, true);
        let rOverflow = mix(1073741824, 1073741824);
        let rDouble = clamp(12.5, 0, 20);

        // Exact MAX_CALLS (256) boundary with an inlined leaf at the base of recursion:
        // depth 254 succeeds; depth 256 exceeds MAX_CALLS and must throw catchable RangeError.
        let depthOk = reachLeafAtDepth(250);
        let depthOverflow = 0;
        try {
            reachLeafAtDepth(260);
        } catch (e) {
            if (e.name === 'RangeError') depthOverflow = 1;
        }

        print('inline', total, rNegZero, rStr, rOverflow, rDouble, depthOk, depthOverflow);
        total + rNegZero + rStr + depthOk + depthOverflow;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    let driver_block = tier
        .compiled_block(Some(5))
        .expect("driver (fn 5) must compile");
    assert!(
        driver_block.inlined_callees().contains(&0) && driver_block.inlined_callees().contains(&1),
        "driver must inline clamp (0) and mix (1): {:?}",
        driver_block.inlined_callees()
    );
    let stats = tier.stats();
    assert!(
        stats.inlined_call_hits >= 1000,
        "expected >=1000 inlined scalar leaf calls: {stats:?}"
    );
    assert!(
        stats.native_call_handoffs >= 2,
        "expected side-exit fallback handoffs on -0 / string / missing-arg bailouts: {stats:?}"
    );

    // Exact instruction-by-instruction budget sweep across both straight-line and
    // forward-branching inlined leaves (verifying exact mid-callee BudgetExceeded PCs).
    let sweep_src = "
        function clamp(x, lo, hi) {
            if (x < lo) return lo;
            if (x > hi) return hi;
            return x;
        }
        function step(a, b) {
            return (a + b) & 255;
        }
        function run(n) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                acc = step(acc, i);
                acc = clamp(acc, 5, 200);
            }
            return acc;
        }
        let s = 0;
        for (let k = 0; k < 10; k++) s = s + run(60);
        s;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "inlined leaf budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_rope_affixes_index_of_includes_and_zero_copy_slicing_stay_native() {
    // 1. Native rope prefix/suffix (`startsWith`/`endsWith`) across leaf boundaries.
    let rope_affix_source = r#"
        function scanRopeAffix(r, pre, mid, suf, endPos, undef) {
            var hits = 0;
            if (r.startsWith(pre)) hits = hits + 1;
            if (r.startsWith(mid, 6)) hits = hits + 2;
            if (r.startsWith(mid, 14)) hits = hits + 4;
            if (r.startsWith("miss", 6)) hits = hits + 8;
            if (r.endsWith(suf)) hits = hits + 16;
            if (r.endsWith(suf, undef)) hits = hits + 32;
            if (r.endsWith(mid, endPos)) hits = hits + 64;
            if (r.endsWith(suf, null)) hits = hits + 128;
            if (r.endsWith("", null)) hits = hits + 256;
            return hits;
        }
        var partA = "012345\uD83D";
        var partB = "\uDE0089abcd";
        var rope = partA + partB;
        for (var d = 0; d < 12; d++) rope = rope + rope;
        rope = rope + "-TAIL!";
        var total = 0;
        for (var k = 0; k < 80; k++) {
            total = total + scanRopeAffix(rope, "012345\uD83D\uDE0089", "\uD83D\uDE0089ab", "abcd-TAIL!", 12, undefined);
        }
        total;
    "#;
    let expected_rope = compile_js(rope_affix_source)
        .execute_interpreted_value(2_500_000)
        .unwrap();
    let run_rope = execute_script_with_baseline(&compile_js(rope_affix_source), 2_500_000).unwrap();
    assert_eq!(run_rope.value, expected_rope);
    assert!(run_rope.stats.compiled_blocks >= 1, "{:?}", run_rope.stats);
    assert_eq!(
        run_rope.stats.native_call_handoffs, 0,
        "{:?}",
        run_rope.stats
    );
    assert_eq!(
        run_rope.stats.native_property_handoffs, 0,
        "{:?}",
        run_rope.stats
    );
    assert_eq!(run_rope.stats.slow_exits, 0, "{:?}", run_rope.stats);

    // 2. Direct `.indexOf(...)`, `.includes(...)`, `.substring(...)`, and `.substr(...)`.
    let hot_source = r#"
        function scanFind(hay, single, two, multi, uni, pos, undef) {
            var acc = 0;
            acc = acc + hay.indexOf(single);
            acc = acc + hay.indexOf(single, pos);
            acc = acc + hay.indexOf(two, pos);
            acc = acc + hay.indexOf(multi);
            acc = acc + hay.indexOf(multi, pos);
            acc = acc + hay.indexOf(uni, undef);
            acc = acc + hay.indexOf(uni, null);
            acc = acc + hay.indexOf("", 999);
            acc = acc + hay.indexOf("missing", 0);
            if (hay.includes(single)) acc = acc + 100;
            if (hay.includes(multi, pos)) acc = acc + 200;
            if (hay.includes(uni, -5)) acc = acc + 400;
            if (hay.includes("", 999)) acc = acc + 800;
            if (hay.includes("missing")) acc = acc + 1600;
            return acc;
        }
        function scanZeroCopySlice(flat, rope, i, undef) {
            var a = flat.substring(0, undef);
            var b = flat.substring(i, i);
            var c = flat.substring(i, i + 1);
            var d = flat.substring(i + 1, i);
            var e = flat.substr(0, undef);
            var f = flat.substr(2, null);
            var g = flat.substr(-1, 1);
            var r1 = rope.substring(0, rope.length);
            var r2 = rope.substring(i, i + 1);
            var r3 = rope.substr(-1, 1);
            return a.length + b.length + c.length + d.length + e.length + f.length + g.length
                + r1.length + r2.length + r3.length;
        }
        var hay = "alpha-beta-\u03B1\uD83D\uDE00-gamma-alpha";
        var rope = "0123\u03B1\uD83D\uDE00!";
        for (var r = 0; r < 12; r++) rope = rope + rope;
        var total = 0;
        for (var k = 0; k < 80; k++) {
            total = total + scanFind(hay, "-", "ga", "gamma", "\uD83D\uDE00", 6, undefined);
            total = total + scanZeroCopySlice(hay, rope, k & 7, undefined);
        }
        total;
    "#;
    let jit_script = compile_js(hot_source);
    let expected = compile_js(hot_source)
        .execute_interpreted_value(4_000_000)
        .unwrap();
    let run = execute_script_with_baseline(&jit_script, 4_000_000).unwrap();
    assert_eq!(run.value, expected);
    assert!(run.stats.compiled_blocks >= 2, "{:?}", run.stats);
    assert_eq!(run.stats.native_call_handoffs, 0, "{:?}", run.stats);
    assert_eq!(run.stats.native_property_handoffs, 0, "{:?}", run.stats);
    assert_eq!(run.stats.slow_exits, 0, "{:?}", run.stats);

    // 3. Polymorphic Array/TypedArray, RegExp, observable hooks, prototype mutations & detached aliases.
    let fallback_source = r##"
        function doIndexOf(x, a, b) { return x.indexOf(a, b); }
        function doIncludes(x, a, b) { return x.includes(a, b); }
        function doSub(x, a, b) { return x.substring(a, b); }
        function doSubstr(x, a, b) { return x.substr(a, b); }

        var warm = 0;
        for (var k = 0; k < 70; k++) {
            warm = warm + doIndexOf("abcdef", "cd", 0);
            if (doIncludes("abcdef", "de", 1)) warm = warm + 1;
            warm = warm + doSub("abcdef", 1, 2).length + doSubstr("abcdef", -1, 1).length;
        }
        var arrIdx = doIndexOf([10, 20, 30], 20, 0);
        var arrInc = doIncludes([10, NaN, 30], NaN, 0);
        var taInc = doIncludes(new Uint8Array([4, 5, 6]), 5, 0);
        var log = "";
        try { doIncludes("a/a/", /a/, 0); log = log + "no;"; } catch (e) { log = log + e.name + ";"; }
        var rxIdx = doIndexOf("x/a/y", /a/, 0);
        var obsNeedle = { toString() { var g = { k: [1, 2, 3] }; log = log + "N;"; return "cd"; } };
        obsNeedle[Symbol.match] = false;
        var obsPos = { valueOf() { var g = new String("tmp"); log = log + "P;"; return 1; } };
        var obsRes = doIndexOf("abcdef", obsNeedle, obsPos) + ":" + doIncludes("abcdef", obsNeedle, obsPos);

        var detachedIdx = String.prototype.indexOf;
        var detachedInc = String.prototype.includes;
        var detachedSub = String.prototype.substring;
        var origIdx = String.prototype.indexOf;
        var origInc = String.prototype.includes;
        var origSub = String.prototype.substring;
        String.prototype.indexOf = function () { return 999; };
        delete String.prototype.includes;
        Object.prototype.includes = function () { return "proto-inc"; };
        String.prototype.substring = function () { return "over-sub"; };

        var mutated = doIndexOf("abc", "b", 0) + ":" + doIncludes("abc", "b", 0) + ":" + doSub("abc", 0, 1);
        var detached = detachedIdx.call("abcdef", "de", 1)
            + ":" + detachedInc.call("abcdef", "ef", 2)
            + ":" + detachedSub.call("abcdef", 1, 4);

        delete Object.prototype.includes;
        String.prototype.indexOf = origIdx;
        Object.defineProperty(String.prototype, "includes", {
            value: origInc, writable: true, enumerable: false, configurable: true
        });
        String.prototype.substring = origSub;

        var multiSlice = doSub("abcdef", 1, 4) + ":" + doSubstr("abcdef", 2, 3);
        var restored = doIndexOf("abcdef", "cd", 0) + ":" + doIncludes("abcdef", "cd", 0);

        warm + "|" + arrIdx + ":" + arrInc + ":" + taInc + "|" + log + rxIdx + "|" + obsRes
            + "|" + mutated + "|" + detached + "|" + multiSlice + "|" + restored;
    "##;
    let expected_fb = compile_js(fallback_source)
        .execute_interpreted_value(3_000_000)
        .unwrap();
    let run_fb = execute_script_with_baseline(&compile_js(fallback_source), 3_000_000).unwrap();
    assert_eq!(run_fb.value, expected_fb);
    assert!(run_fb.stats.compiled_blocks >= 4, "{:?}", run_fb.stats);

    // 4. Exact instruction-budget sweep.
    let budget_source = r#"
        function probe(s, i) {
            var n = s.indexOf("cd", 1);
            if (s.includes("ef", 2)) n = n + 1;
            n = n + s.substring(i, i + 1).length + s.substr(-1, 1).length;
            return n;
        }
        var acc = 0;
        for (var k = 0; k < 65; k++) acc = acc + probe("abcdef", k & 3);
        acc;
    "#;
    let mut low = 0usize;
    let mut high = 350_000usize;
    let expected_b = compile_js(budget_source)
        .execute_interpreted_value(high)
        .unwrap();
    while high - low > 1 {
        let mid = (low + high) / 2;
        match compile_js(budget_source).execute_interpreted_value(mid) {
            Ok(_) => high = mid,
            Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
            Err(error) => panic!("{error:?}"),
        }
    }
    for budget in high.saturating_sub(35)..=high {
        let interp = compile_js(budget_source).execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&compile_js(budget_source), budget);
        match (interp, jit) {
            (
                Err(interpreter::Error::BudgetExceeded(a)),
                Err(interpreter::Error::BudgetExceeded(b)),
            ) => assert_eq!(a, b, "budget {budget}"),
            (Ok(a), Ok(run)) => {
                assert_eq!(run.value, a, "budget {budget}");
                assert_eq!(a, expected_b, "budget {budget}");
            }
            (e, a) => panic!("budget {budget}: interp={e:?}, baseline={a:?}"),
        }
    }
}

// Ported: profile-weighted promotion orders the strongest hot candidates first.
#[test]
fn profile_weight_orders_hot_candidates_hottest_first() {
    let source = "
        function cold(x) {
            let t = 0;
            for (let i = 0; i < x; i++) t = (t + i * 3) | 0;
            return t;
        }
        function hot(x) {
            let t = 0;
            for (let i = 0; i < x; i++) {
                t = (t + i * 5) | 0;
                t = (t + (i / 2 | 0)) | 0;
                t = (t - (i % 7)) | 0;
            }
            return t;
        }
        let c = 0;
        for (let k = 0; k < 40; k++) c = (c + cold(20)) | 0;
        let h = 0;
        for (let k = 0; k < 200; k++) h = (h + hot(20)) | 0;
        c + h;
    ";
    let script = compile_js(source);
    // Warm both functions in the interpreter so every candidate carries
    // arithmetic feedback, then promote them in one batch.
    script.execute_value(3_000_000).unwrap();
    let mut tier = BaselineTier::new(&script);
    tier.compile_hot_candidates();
    let stats = tier.stats();
    assert!(stats.compiled_blocks >= 2, "{stats:?}");
    assert!(
        stats
            .promotion_weights
            .windows(2)
            .all(|pair| pair[0] >= pair[1]),
        "promotion weights must be non-increasing: {stats:?}"
    );
    let hot_pos = stats
        .promotion_order
        .iter()
        .position(|id| *id == Some(1))
        .expect("hot function promoted");
    let cold_pos = stats
        .promotion_order
        .iter()
        .position(|id| *id == Some(0))
        .expect("cold function promoted");
    assert!(
        hot_pos < cold_pos,
        "more strongly profiled function must be promoted first: {stats:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_deferred_slicing_concat_and_rope_search_stress() {
    use jsc_rs::interpreter::{reset_string_fast_path_counters, string_fast_path_counters};

    // 1. Hot native loop combining multi-unit validated slicing (`Node::Slice`),
    //    deferred `op_add` / `s.concat`, and multi-leaf split-surrogate rope
    //    `indexOf` / `includes` (<= 2048 total iterations).
    let hot_source = r#"
        function runLoop(flat, rope, reps) {
            var acc = "";
            var score = 0;
            for (var i = 0; i < reps; i++) {
                var off = i & 3;
                var sl = flat.substring(off + 1, off + 13);
                var sr = flat.substr(off + 2, 10);
                var rsl = rope.substring(off + 2, off + 14);
                score = score + sl.length + sr.length + rsl.length + sl.charCodeAt(2);
                if (sl === sr) score = score + 1;
                if (flat.startsWith(sl, off + 1)) score = score + 2;
                if (rope.includes("\uD83D\uDE0089", 0)) score = score + 4;
                score = score + rope.indexOf("\uD83D\uDE0089", 2);
                score = score + rope.indexOf("Z", 0);
                acc = acc + sl;
                acc = acc.concat("", sr);
                var id = "" + sl;
                score = score + id.length;
            }
            return acc.length + score;
        }
        var flat = "A\u0141-alpha-\u03B1\uD83D\uDE00-beta-gamma-delta";
        var partA = "012345\uD83D";
        var partB = "\uDE0089abcd";
        var rope = partA + partB;
        for (var d = 0; d < 4; d++) rope = rope + rope;
        rope = rope + "-Z-end";
        var total = 0;
        for (var k = 0; k < 24; k++) {
            total = total + runLoop(flat, rope, 24);
        }
        total;
    "#;
    let jit_script = compile_js(hot_source);
    let expected = compile_js(hot_source)
        .execute_interpreted_value(4_000_000)
        .unwrap();
    reset_string_fast_path_counters();
    let run = execute_script_with_baseline(&jit_script, 4_000_000).unwrap();
    let counters = string_fast_path_counters();
    assert_eq!(run.value, expected);
    assert!(run.stats.compiled_blocks >= 1, "{:?}", run.stats);
    assert_eq!(run.stats.native_call_handoffs, 0, "{:?}", run.stats);
    assert_eq!(run.stats.slow_exits, 0, "{:?}", run.stats);
    assert!(
        run.stats.string_slice_handoffs > 0,
        "expected validated slice handoffs: {:?}",
        run.stats
    );
    assert!(
        run.stats.string_concat_handoffs > 0,
        "expected deferred concat handoffs: {:?}",
        run.stats
    );
    assert_eq!(
        run.stats.native_property_resumes, run.stats.native_property_handoffs,
        "every string handoff must resume natively: {:?}",
        run.stats
    );
    assert_eq!(run.stats.string_guarded_hit_rate(), 1.0, "{:?}", run.stats);
    assert!(
        counters.slice_deferred_hits > 0 && counters.concat_deferred_hits > 0,
        "expected deferred slice & concat counter hits: {counters:?}"
    );

    // 2. Aliases, changed prototype getters/overrides, exceptions (Symbol, RegExp,
    //    throwing hooks, catchable overflow RangeError), closures, repeated
    //    polymorphic calls, and GC pressure.
    let stress_source = r##"
        function addOp(a, b) { return a + b; }
        function catOp(a, b, c) { return a.concat(b, c); }
        function subOp(s, a, b) { return s.substring(a, b); }
        function findRope(r, n, p) { return r.indexOf(n, p) + (r.includes(n, p) ? 100 : 0); }

        // Warm all 4 helpers on primitive strings & multi-leaf rope.
        var rBase = ("ab\uD83D" + "\uDE00cd") + ("ef\u03B1" + "gh");
        var warm = 0;
        for (var i = 0; i < 65; i++) {
            warm = warm + addOp("xy", "zw").length;
            warm = warm + catOp("ab", "cd", "ef").length;
            warm = warm + subOp("abcdefgh", 1, 5).length;
            warm = warm + findRope(rBase, "\uD83D\uDE00cd", 0);
        }

        // Closures capturing zero-copy slices & deferred ropes across repeated calls + GC.
        function makeWindow(seed) {
            var buf = seed;
            return function step(piece, cut) {
                var garbage = { x: [1, 2, 3], s: "tmp" + cut };
                buf = addOp(buf, piece);
                var view = subOp(buf, cut, cut + 6);
                return view.length + ":" + view.charCodeAt(0) + ":" + garbage.x.length;
            };
        }
        var win = makeWindow("0123456789");
        var closureOut = "";
        for (var c = 0; c < 12; c++) {
            var stepRes = win("abcdef\u03B1\uD83D\uDE00", c * 2);
            if (c === 0 || c === 11) closureOut = closureOut + stepRes + ";";
        }

        // Polymorphic transitions on warmed `addOp`: num+num, str+num, obj+str, back to str+str.
        var obsLog = "";
        var obsObj = { valueOf() { var g = [1, 2]; obsLog = obsLog + "V;"; return "OBJ"; } };
        var poly = addOp(7, 8) + "|" + addOp("n=", 42) + "|" + addOp(obsObj, "!") + "|" + addOp("ok", "!");

        // Exceptions: Symbol TypeError on `+` and `.concat`, throwing hooks, catchable overflow RangeError.
        var errLog = "";
        try { addOp("a", Symbol("s")); errLog = errLog + "no;"; } catch (e) { errLog = errLog + e.name + ";"; }
        try { catOp("a", Symbol("s"), "b"); errLog = errLog + "no;"; } catch (e) { errLog = errLog + e.name + ";"; }
        var throwArg = { toString() { throw new TypeError("boom-arg"); } };
        try { catOp("a", throwArg, "b"); errLog = errLog + "no;"; } catch (e) { errLog = errLog + e.message + ";"; }
        try { subOp("abcd", { valueOf() { throw new RangeError("boom-sub"); } }, 2); } catch (e) { errLog = errLog + e.message + ";"; }

        // Catchable string length overflow (> 2^31 - 1) on warmed addOp and catOp.
        var huge = "x";
        for (var h = 0; h < 30; h++) huge = addOp(huge, huge);
        try { addOp(huge, huge); errLog = errLog + "no-add-ov;"; } catch (e) { errLog = errLog + "add:" + e.name + ";"; }
        try { catOp(huge, huge, ""); errLog = errLog + "no-cat-ov;"; } catch (e) { errLog = errLog + "cat:" + e.name + ";"; }

        // Detached call aliases & changed prototype getters / overrides + restore.
        var dSub = String.prototype.substring;
        var dCat = String.prototype.concat;
        var origSub = String.prototype.substring;
        var origCat = String.prototype.concat;
        var unboundErr = "";
        try { dSub(1, 2); } catch (e) { unboundErr = e.name; }

        // Throwing getter on wrapper + function override + delete/shadow on primitive.
        var w = new String("abcdef");
        Object.defineProperty(w, "substring", {
            configurable: true,
            get() { throw new TypeError("wrap-getter"); }
        });
        var getterErr = "";
        try { subOp(w, 1, 3); } catch (e) { getterErr = e.message; }

        String.prototype.substring = function () { return "mut-sub"; };
        delete String.prototype.concat;
        Object.prototype.concat = function () { return "proto-cat"; };
        var mutOut = subOp("abcdef", 1, 4) + "|" + catOp("a", "b", "c")
            + "|" + dSub.call("abcdef", 1, 4) + "|" + dCat.call("a", "b", "c");

        delete Object.prototype.concat;
        String.prototype.substring = origSub;
        Object.defineProperty(String.prototype, "concat", {
            value: origCat, writable: true, enumerable: false, configurable: true
        });
        var restored = subOp("abcdef", 1, 4) + "|" + catOp("a", "b", "c");

        warm + "|" + closureOut + "|" + poly + "|" + obsLog + "|" + errLog
            + "|" + unboundErr + ":" + getterErr + "|" + mutOut + "|" + restored;
    "##;
    let expected_s = compile_js(stress_source)
        .execute_interpreted_value(4_000_000)
        .unwrap();
    let run_s = execute_script_with_baseline(&compile_js(stress_source), 4_000_000).unwrap();
    assert_eq!(run_s.value, expected_s);
    assert!(run_s.stats.compiled_blocks >= 4, "{:?}", run_s.stats);

    // 3. Cancellation / exact instruction-budget parity sweep across deferred
    //    slicing, op_add, s.concat, and multi-leaf rope search.
    let budget_source = r#"
        function probe(flat, rope, i) {
            var s = flat.substring(i, i + 4);
            var joined = (s + "-").concat(rope.substring(1, 5));
            var pos = rope.indexOf("\uD83D\uDE00c", 0);
            return joined.length + pos;
        }
        var rope = ("01\uD83D" + "\uDE00cd") + "efgh";
        var acc = 0;
        for (var k = 0; k < 65; k++) acc = acc + probe("abcdefghij", rope, k & 3);
        acc;
    "#;
    let mut low = 0usize;
    let mut high = 400_000usize;
    let expected_b = compile_js(budget_source)
        .execute_interpreted_value(high)
        .unwrap();
    while high - low > 1 {
        let mid = (low + high) / 2;
        match compile_js(budget_source).execute_interpreted_value(mid) {
            Ok(_) => high = mid,
            Err(interpreter::Error::BudgetExceeded(_)) => low = mid,
            Err(error) => panic!("{error:?}"),
        }
    }
    for budget in high.saturating_sub(40)..=high {
        let interp = compile_js(budget_source).execute_interpreted_value(budget);
        let jit = execute_script_with_baseline(&compile_js(budget_source), budget);
        match (interp, jit) {
            (
                Err(interpreter::Error::BudgetExceeded(a)),
                Err(interpreter::Error::BudgetExceeded(b)),
            ) => assert_eq!(a, b, "budget {budget}"),
            (Ok(a), Ok(run)) => {
                assert_eq!(run.value, a, "budget {budget}");
                assert_eq!(a, expected_b, "budget {budget}");
            }
            (e, a) => panic!("budget {budget}: interp={e:?}, baseline={a:?}"),
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn inlined_mixed_numeric_double_boolean_branches_and_exact_budgets() {
    let source = "
        function mixDouble(a, b, flag) {
            if (!flag) return -a;
            let sum = a + b;
            let prod = sum * 0.5;
            let q = prod / b;
            if (q !== q) return -0;
            if (q > 1000) return q - 1.25;
            if (q <= 0) return q + 0.5;
            return q;
        }
        function incDecPromote(x, up) {
            let v = x;
            if (up === true) {
                v++;
            } else {
                v--;
            }
            return v;
        }
        function truthyBranch(v) {
            if (v) return 11;
            return 22;
        }
        function nullishEq(a, b) {
            if (a == null) return b === undefined ? 1 : 2;
            if (a === b) return 3;
            return a < b ? 4 : 5;
        }
        function modLeaf(a, b) {
            return a % b;
        }
        function hotDriver(n) {
            let acc = 0.0;
            for (let i = 1; i <= n; i++) {
                let d = i + 0.5;
                acc = acc + mixDouble(d, 2.0, (i & 1) === 0);
                acc = acc + incDecPromote(2147483647, true) - 2147483648;
                acc = acc + incDecPromote(-2147483648, false) + 2147483649;
                acc = acc + truthyBranch(i & 1 ? 0.0 : -0.0);
                acc = acc + truthyBranch(i & 1 ? 1.5 : 0 / 0);
                acc = acc + nullishEq(i & 3 ? i + 0.25 : null, i & 3 ? (i & 2 ? i + 0.25 : i + 0.5) : undefined);
                acc = acc + modLeaf(i + 7, 5);
            }
            return acc;
        }
        function edgeDriver(x, y, flag) {
            let r0 = mixDouble(0, 1, false);              // -0.0
            let r1 = mixDouble(0, 0, true);               // 0/0 -> NaN -> -0.0
            let r2 = mixDouble(1, 0, true);               // 1/0 -> Infinity
            let r3 = mixDouble(-1, 0, true);              // -1/0 -> -Infinity
            let r4 = mixDouble(x, y, flag);               // dynamic edge / non-number bailout
            let r5 = truthyBranch(NaN);                   // falsy -> 22
            let r6 = truthyBranch(Infinity);              // truthy -> 11
            let r7 = truthyBranch(-0.0);                  // falsy -> 22
            let r8 = nullishEq(NaN, NaN);                 // NaN !== NaN, !(NaN < NaN) -> 5
            let r9 = nullishEq(-0.0, 0.0);                // -0 === +0 -> 3
            let r10 = incDecPromote(1.5, true);           // 2.5
            let r11 = modLeaf(flag ? 6 : -6, 3);          // 0 when flag=true; -0.0 bailout when flag=false
            let mask = 0;
            if (1 / r0 === -Infinity) mask = mask + 1;
            if (1 / r1 === -Infinity) mask = mask + 2;
            if (r2 === Infinity) mask = mask + 4;
            if (r3 === -Infinity) mask = mask + 8;
            if (1 / r11 === -Infinity) mask = mask + 16;
            if (r4 === r4) {
                if (1 / r4 === -Infinity) mask = mask + 32;
                return mask * 1000 + r5 + r6 + r7 + r8 + r9 + r10 + r4;
            }
            return mask * 1000 + r5 + r6 + r7 + r8 + r9 + r10 + 999;
        }

        let hotSum = 0;
        for (let w = 0; w < 6; w++) hotSum = hotSum + hotDriver(120);
        // Warm edgeDriver into compiled Baseline with numeric args first, then test bailouts.
        let warmEdge = 0;
        for (let k = 0; k < 50; k++) warmEdge = edgeDriver(3.5, 2.0, true);

        let sideEffects = 0;
        let objArg = { valueOf() { sideEffects = sideEffects + 1; return 4.5; } };
        let bailObj = edgeDriver(objArg, 2.0, true);
        let bailStr = edgeDriver('hi', 2.0, true);
        let bailNaN = edgeDriver(NaN, 2.0, true);
        let bailNegZero = edgeDriver(0, -0, false);
        print('mixed_inline', hotSum, warmEdge, bailObj, bailStr, bailNaN, bailNegZero, sideEffects);
        hotSum + sideEffects;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // hotDriver (fn 5) must inline mixDouble (0), incDecPromote (1), truthyBranch (2),
    // nullishEq (3), and modLeaf (4) with zero call handoffs inside hotDriver!
    let hot_block = tier.compiled_block(Some(5)).unwrap_or_else(|| {
        panic!(
            "hotDriver compiled: refusal={:?}, stats={:?}",
            tier.refusal(Some(5)),
            tier.stats()
        )
    });
    for callee_idx in 0..=4 {
        assert!(
            hot_block.inlined_callees().contains(&callee_idx),
            "hotDriver must inline leaf {callee_idx}: {:?}",
            hot_block.inlined_callees()
        );
    }
    let hot_counters = tier.block_stats(Some(5)).expect("hotDriver counters");
    assert_eq!(
        hot_counters.call_handoffs, 0,
        "all mixed numeric/double/boolean leaf calls in hotDriver must stay inline: {hot_counters:?}"
    );
    assert!(
        hot_counters.inlined_call_hits >= 1800,
        "expected >=1800 mixed numeric/double/boolean inlined calls in hotDriver: {hot_counters:?}"
    );
    let edge_counters = tier.block_stats(Some(6)).expect("edgeDriver counters");
    assert!(
        edge_counters.inlined_call_hits >= 100 && edge_counters.call_handoffs >= 2,
        "edgeDriver must execute inlined leaves on numeric warm calls and hand off cleanly on non-numeric/signed-zero bailouts: {edge_counters:?}"
    );

    // Forced low-fuel exact budget sweep across mixed double + boolean + NaN + -0 inlined leaves.
    let sweep_src = "
        function calc(a, b, flag) {
            if (!flag) return -a;
            let q = (a + b) / (b + 0.5);
            if (q !== q) return -0;
            return q > 10 ? q - 1.5 : q + 0.25;
        }
        function run(n) {
            let s = 0.5;
            for (let i = 0; i < n; i++) {
                s = s + calc(i + 0.25, i & 3, (i & 1) === 0);
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 10; r++) acc = acc + run(65);
        acc;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=40).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (40..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "mixed numeric/double inline budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[test]
fn inlined_missing_extra_args_defaults_duplicate_params_and_aliasing() {
    let source = "
        function optAdd(a, b) {
            return b === undefined ? a * 2 + 1 : a + b;
        }
        function withDefaults(a, b = 10, c = a * 2 + b) {
            return a + b + c;
        }
        function dupParam(a, a) {
            return a === undefined ? -7 : a * 3 + 0.5;
        }
        function unaryScale(a) {
            return a * 1.5 + 2;
        }
        function zeroParam() {
            return 42.25;
        }
        function mutateParams(a, b) {
            a = a + b;
            b = a - b * 2;
            return a * 10 + b;
        }
        function shadowVar(a, b = 5) {
            var a = a + 1;
            return a + b;
        }
        function mappedArgs(a) {
            arguments[0] = 99;
            return a;
        }
        function restSum(a, ...rest) {
            return a + rest.length;
        }
        function tdzDefault(a = b, b = 1) {
            return a + b;
        }

        function hotArgShapes(n) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                let x = i + 0.5;
                acc = acc + optAdd(x);
                acc = acc + optAdd(x, 2.25);
                acc = acc + withDefaults(x);
                acc = acc + withDefaults(x, 2.5);
                acc = acc + withDefaults(x, undefined);
                acc = acc + withDefaults(x, 2.5, 1.25);
                acc = acc + dupParam(x);
                acc = acc + dupParam(x, i);
                acc = acc + dupParam(x, i, 999);
                acc = acc + unaryScale(x, i + 1, i + 2, -0);
                acc = acc + zeroParam();
                acc = acc + zeroParam(x, i, 77);
                let y = i + 1;
                y = mutateParams(y, y);
                acc = acc + y;
                acc = acc + shadowVar(i);
                acc = acc + shadowVar(i, 3.5);
            }
            return acc;
        }

        let extraSideEffects = 0;
        function bumpExtra(v) {
            extraSideEffects = extraSideEffects + 1;
            return v * 2;
        }
        function bailoutAliasDriver(x, y) {
            let r1 = unaryScale(x, bumpExtra(y), 99);
            let saved = x;
            let r2 = mutateParams(x, x);
            return (saved === x ? 1000 : 0) + (r1 === r1 ? r1 : -1) + (r2 === r2 ? r2 : -2);
        }

        let hotSum = 0;
        for (let w = 0; w < 6; w++) hotSum = hotSum + hotArgShapes(100);

        let warmDriver = 0;
        for (let k = 0; k < 40; k++) warmDriver = bailoutAliasDriver(k + 0.5, k);
        let beforeExtra = extraSideEffects;
        let valueOfCalls = 0;
        let obj = { valueOf() { valueOfCalls = valueOfCalls + 1; return 3.5; } };
        let objRes = bailoutAliasDriver(obj, 7);
        let strRes = bailoutAliasDriver('4', 8);
        let afterExtra = extraSideEffects;

        let refusedMapped = mappedArgs(5);
        let refusedRest = restSum(5, 1, 2, 3);
        let tdzCaught = 0;
        try {
            tdzDefault();
        } catch (e) {
            if (e instanceof ReferenceError) tdzCaught = 1;
        }
        print('arg_shapes', hotSum, warmDriver, beforeExtra, afterExtra, valueOfCalls, objRes, strRes, refusedMapped, refusedRest, tdzCaught);
        hotSum + objRes + strRes + refusedMapped + refusedRest + tdzCaught + valueOfCalls;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // hotArgShapes (fn 10) must inline optAdd(0)..shadowVar(6) with zero call handoffs.
    let hot_block = tier.compiled_block(Some(10)).unwrap_or_else(|| {
        panic!(
            "hotArgShapes compiled: refusal={:?}, stats={:?}",
            tier.refusal(Some(10)),
            tier.stats()
        )
    });
    for callee_idx in 0..=6 {
        assert!(
            hot_block.inlined_callees().contains(&callee_idx),
            "hotArgShapes must inline callee {callee_idx}: {:?}",
            hot_block.inlined_callees()
        );
    }
    let hot_counters = tier.block_stats(Some(10)).expect("hotArgShapes counters");
    assert_eq!(
        hot_counters.call_handoffs, 0,
        "all missing/extra/default/duplicate/aliased leaf calls in hotArgShapes must stay inline: {hot_counters:?}"
    );
    assert!(
        hot_counters.inlined_call_hits >= 2000,
        "expected >=2000 inlined shape-safe calls in hotArgShapes: {hot_counters:?}"
    );
    let bail_counters = tier
        .block_stats(Some(12))
        .expect("bailoutAliasDriver counters");
    assert!(
        bail_counters.inlined_call_hits >= 10
            && bail_counters.call_handoffs >= 10
            && bail_counters.jettisons == 0,
        "bailoutAliasDriver must inline warm calls and hand off cleanly on obj/str bailouts without replaying extra args: {bail_counters:?}"
    );

    // Exact forced low-fuel budget sweep across missing/extra/default/duplicate/aliased leaves.
    let sweep_src = "
        function defMix(a, b = 4, c = a + b) {
            a = a + 1;
            return a + b + c;
        }
        function dupMix(a, a) {
            return a === undefined ? 9 : a * 2;
        }
        function drive(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                let x = i;
                x = defMix(x);
                s = s + x + defMix(i, 2, 3, 99) + dupMix(i) + dupMix(i, i + 1);
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 8; r++) acc = acc + drive(60);
        acc;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=35).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (35..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "arg-shape inline budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[test]
fn two_level_inlining_straight_branching_depth_guards_and_exact_budgets() {
    let source = "
        function leafFast(a, b) {
            return ((a + b) & 65535) + 1;
        }
        function midStraight(x, y) {
            return leafFast(x, y) + leafFast(y, 3);
        }
        function doubleLeaf(a, b = 0.5) {
            let q = (a + b) * 0.5;
            if (q !== q) return -0;
            return q > 50 ? q - 2.5 : q + 1.25;
        }
        function midBranch(x, y, flag) {
            if (!flag) return doubleLeaf(x);
            return doubleLeaf(x, y) + doubleLeaf(y, 1.5);
        }
        function outerStraight(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s = midStraight(s, i);
            }
            return s;
        }
        function outerBranch(n) {
            let s = 0.25;
            for (let i = 0; i < n; i++) {
                s = s + midBranch(i + 0.5, i & 7, (i & 1) === 0);
            }
            return s;
        }
        // Depth-3 chain: d3Outer -> d3Mid1 -> d3Mid2 -> d3Leaf.
        function d3Leaf(x) { return x + 1; }
        function d3Mid2(x) { return d3Leaf(x) * 2; }
        function d3Mid1(x) { return d3Mid2(x) + 3; }
        function d3Outer(n) {
            let acc = 0;
            for (let i = 0; i < n; i++) acc = acc + d3Mid1(i);
            return acc;
        }
        // Exact MAX_CALLS=256 depth-2 cliff: reachDepth2(depth) recurses until depth === 0,
        // then calls midStraight -> leafFast (needing 2 additional call frames!).
        function reachDepth2(depth) {
            if (depth <= 0) return midStraight(1, 2);
            return reachDepth2(depth - 1) + 1;
        }

        let straightSum = 0;
        for (let w = 0; w < 6; w++) straightSum = straightSum + outerStraight(120);
        let branchSum = 0;
        for (let w = 0; w < 6; w++) branchSum = branchSum + outerBranch(120);
        let d3Sum = 0;
        for (let w = 0; w < 6; w++) d3Sum = d3Sum + d3Outer(100);

        // Warm reachDepth2 well below the cliff, then probe both safe (248) and overflow (255).
        let shallow = 0;
        for (let k = 0; k < 40; k++) shallow = reachDepth2(3);
        let safeDeep = reachDepth2(248);
        let overflowCaught = 0;
        try {
            reachDepth2(255);
        } catch (e) {
            if (e instanceof RangeError) overflowCaught = 1;
        }

        // Level-2 bailout inside the SECOND nested leaf call: must not overcount or replay.
        let valOfCalls = 0;
        let obj = { valueOf() { valOfCalls = valOfCalls + 1; return 2.5; } };
        function bailLevel2Driver(x, y) {
            return midBranch(x, y, true);
        }
        let warmBail = 0;
        for (let k = 0; k < 40; k++) warmBail = bailLevel2Driver(k + 0.25, 1.5);
        let bailRes = bailLevel2Driver(4.0, obj);

        print('two_level', straightSum, branchSum, d3Sum, shallow, safeDeep, overflowCaught, warmBail, bailRes, valOfCalls);
        straightSum + branchSum + d3Sum + safeDeep + overflowCaught + bailRes + valOfCalls;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // outerStraight (fn 4) must inline midStraight(1) -> leafFast(0) at depth 2 with 0 call handoffs.
    let straight_block = tier
        .compiled_block(Some(4))
        .expect("outerStraight compiled");
    assert_eq!(straight_block.max_inlined_depth(), 2);
    assert_eq!(straight_block.inlined_callees(), &[0, 1]);
    let straight_counters = tier.block_stats(Some(4)).expect("outerStraight counters");
    assert_eq!(straight_counters.call_handoffs, 0, "{straight_counters:?}");
    // Each midStraight call executes 3 inlined calls (1 mid + 2 leafFast).
    assert!(
        straight_counters.inlined_call_hits >= 750
            && straight_counters.inlined_call_hits.is_multiple_of(3),
        "expected multiple-of-3 two-level inlined hits: {straight_counters:?}"
    );

    // outerBranch (fn 5) must inline midBranch(3) -> doubleLeaf(2) at depth 2 with 0 call handoffs.
    let branch_block = tier.compiled_block(Some(5)).expect("outerBranch compiled");
    assert_eq!(branch_block.max_inlined_depth(), 2);
    assert_eq!(branch_block.inlined_callees(), &[2, 3]);
    let branch_counters = tier.block_stats(Some(5)).expect("outerBranch counters");
    assert_eq!(branch_counters.call_handoffs, 0, "{branch_counters:?}");
    assert!(
        branch_counters.inlined_call_hits >= 600,
        "expected >=600 branching two-level inlined hits: {branch_counters:?}"
    );

    // d3Outer (fn 9) must refuse depth-3 inlining of d3Mid1(8)->d3Mid2(7)->d3Leaf(6),
    // while d3Mid1(8) can inline d3Mid2(7)->d3Leaf(6) at depth 2!
    let d3_outer_block = tier.compiled_block(Some(9)).expect("d3Outer compiled");
    assert_eq!(
        d3_outer_block.max_inlined_depth(),
        0,
        "depth-3 chain must not inline into d3Outer: {:?}",
        d3_outer_block.inlined_callees()
    );
    let d3_mid1_block = tier.compiled_block(Some(8)).expect("d3Mid1 compiled");
    assert_eq!(d3_mid1_block.max_inlined_depth(), 2);
    assert_eq!(d3_mid1_block.inlined_callees(), &[6, 7]);

    // Exact forced low-fuel budget sweep across both straight-line and branching depth-2 inlining.
    let sweep_src = "
        function lf(a, b) {
            return b === undefined ? a * 2 : a + b;
        }
        function md(x, y, flag) {
            if (!flag) return lf(x);
            return lf(x, y) + lf(y, 1.5);
        }
        function run(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s = s + md(i, i & 3, (i & 1) === 0);
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 8; r++) acc = acc + run(60);
        acc;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 300_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 500 && min_budget < 300_000);
    let mut budgets: Vec<usize> = (0..=35).collect();
    let tail = min_budget.saturating_sub(140);
    budgets.extend(tail..=min_budget + 2);
    for b in (35..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "two-level inline budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[test]
fn two_level_inlining_cascade_invalidation_reentrancy_and_gc_stress() {
    // Part 1: Transitive cascade invalidation from uncompiled level-2 leaf -> outer!
    let cascade_src = "
        function leaf(a, b) { return (a + b) * 0.5; }
        function mid(x, y) { return leaf(x, y) + leaf(y, 2); }
        function outer(n) {
            let acc = 0;
            for (let i = 0; i < n; i++) acc = acc + mid(i, i + 1);
            return acc;
        }
        let total = 0;
        for (let w = 0; w < 6; w++) total = total + outer(100);
        total;
    ";
    let expected_cascade = compile_js(cascade_src)
        .execute_interpreted_value(2_000_000)
        .unwrap();
    let cascade_script = compile_js(cascade_src);
    let mut tier = BaselineTier::new(&cascade_script);
    let first_run = tier.execute_value(2_000_000).unwrap();
    assert_eq!(first_run, expected_cascade);

    // leaf (fn 0) was NEVER compiled standalone, yet outer (fn 2) transitively inlined it.
    let outer_before = tier.compiled_block(Some(2)).expect("outer compiled");
    assert_eq!(outer_before.max_inlined_depth(), 2);
    assert_eq!(outer_before.inlined_callees(), &[0, 1]);
    assert!(
        tier.invalidate_block(Some(0), jsc_rs::baseline::JettisonReason::Explicit),
        "invalidating level-2 leaf must cascade-jettison outer even if leaf was never compiled standalone"
    );
    assert!(
        tier.compiled_block(Some(2)).is_none(),
        "outer must be jettisoned after level-2 leaf invalidation"
    );
    assert_eq!(tier.block_stats(Some(2)).expect("outer stats").jettisons, 1);

    // Re-running re-warms and recompiles outer cleanly back to depth-2 inlining.
    let second_run = tier.execute_value(2_000_000).unwrap();
    assert_eq!(second_run, expected_cascade);
    let outer_after = tier.compiled_block(Some(2)).expect("outer recompiled");
    assert_eq!(outer_after.max_inlined_depth(), 2);
    assert_eq!(outer_after.inlined_callees(), &[0, 1]);
    assert!(
        tier.block_stats(Some(2))
            .expect("outer stats")
            .recompilations
            >= 1
    );

    // Part 2: Reentrancy (getter re-entering hot depth-2 inlined caller) + fullGC() + bailouts!
    let stress_src = "
        function leaf(a, b) {
            return (a + b) * 0.5 + 1;
        }
        function mid(x, y) {
            return leaf(x, y) + leaf(y, 0.25);
        }
        function hotOuter(n, seed) {
            let acc = seed;
            for (let i = 0; i < n; i++) {
                acc = acc + mid(i + 0.5, seed);
            }
            return acc;
        }
        let reenterCalls = 0;
        let bailoutCalls = 0;
        let holder = {
            depth: 0,
            get val() {
                reenterCalls = reenterCalls + 1;
                let trash = { a: reenterCalls, b: [1, 2, 3, reenterCalls] };
                if (reenterCalls % 5 === 0) fullGC();
                if (this.depth < 2) {
                    this.depth = this.depth + 1;
                    let inner = hotOuter(80, this.val + trash.a * 0.125);
                    this.depth = this.depth - 1;
                    return inner;
                }
                return hotOuter(80, 1.5);
            }
        };
        let bailObj = {
            valueOf() {
                bailoutCalls = bailoutCalls + 1;
                let g = { tag: bailoutCalls };
                if (bailoutCalls % 3 === 0) fullGC();
                return 2.5 + g.tag * 0.25;
            }
        };
        let total = 0;
        for (let k = 0; k < 12; k++) {
            total = total + hotOuter(100, k + 0.5);
            if (k % 3 === 0) {
                total = total + holder.val;
                fullGC();
            }
            if (k % 4 === 0) {
                total = total + hotOuter(5, bailObj);
            }
        }
        print('two_level_stress', total, reenterCalls, bailoutCalls);
        total + reenterCalls + bailoutCalls;
    ";

    let mut interp_out = Vec::new();
    let expected_stress = compile_js(stress_src)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let stress_script = compile_js(stress_src);
    let mut jit_out = Vec::new();
    let mut stress_tier = BaselineTier::new(&stress_script);
    let actual_stress = stress_tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual_stress, expected_stress);
    assert_eq!(jit_out, interp_out);
    let hot_outer_block = stress_tier
        .compiled_block(Some(2))
        .expect("hotOuter compiled across reentrancy and GC");
    assert_eq!(hot_outer_block.max_inlined_depth(), 2);
    assert_eq!(hot_outer_block.inlined_callees(), &[0, 1]);
    let hot_outer_stats = stress_tier.block_stats(Some(2)).expect("hotOuter stats");
    assert!(
        hot_outer_stats.inlined_call_hits >= 1500 && hot_outer_stats.call_handoffs >= 10,
        "hotOuter must inline numeric calls at depth 2 and hand off cleanly on bailObj across GC/reentrancy: {hot_outer_stats:?}"
    );
}

#[test]
fn inlined_checked_numeric_diamonds_and_direct_returns_exact_budgets() {
    let source = "
        function numDiamond(a, b, sel) {
            let t;
            if (sel) {
                t = (a + b) * 0.5;
            } else {
                t = (a - b) * 0.25 + 1.5;
            }
            return t + 1;
        }
        function clampDiamond(x, lo, hi) {
            let v = x < lo ? lo : (x > hi ? hi : x);
            return v * 2 - 1;
        }
        function nullishDiamond(a, b) {
            let v = a ?? b;
            return v * 2 + 0.5;
        }
        function idLeaf(a) { return a; }
        function secondLeaf(a, b) { return b; }
        function dupRet(a, a) { return a; }
        function constRet() { return 42.5; }
        function wrapDiamond(a, b, sel) {
            return numDiamond(a, b, sel);
        }

        function hotDiamonds(n) {
            let acc = 0;
            for (let i = 0; i < n; i++) {
                let f = (i & 1) === 0;
                acc = acc + numDiamond(i + 0.5, i & 7, f);
                acc = acc + wrapDiamond(i, 3, !f);
                acc = acc + clampDiamond(i - 40, -10, 25);
                acc = acc + nullishDiamond((i & 3) === 0 ? null : i, 7.5);
                acc = acc + idLeaf(i, 99, 100);
                let s1 = secondLeaf(i);
                acc = acc + (s1 === undefined ? 1 : 0);
                acc = acc + secondLeaf(i, i + 2, 77);
                let d1 = dupRet(i);
                acc = acc + (d1 === undefined ? 2 : d1);
                acc = acc + dupRet(i, i + 3, 88);
                acc = acc + constRet(i, 1, 2);
            }
            return acc;
        }

        // Direct-return leaves must handle non-scalar objects/strings with ZERO bailouts!
        function passthroughDriver(obj, s) {
            let a = idLeaf(obj, 1, 2);
            let b = secondLeaf(s, obj);
            let c = dupRet(s, obj, 3);
            let d = secondLeaf(obj);
            return (a === obj ? 1 : 0) + (b === obj ? 2 : 0) + (c === obj ? 4 : 0) + (d === undefined ? 8 : 0);
        }

        let priorCalls = 0;
        function priorSideEffect(v) {
            priorCalls = priorCalls + 1;
            return v + 1;
        }
        function diamondBailDriver(x, y, sel) {
            let p = priorSideEffect(10);
            let r = numDiamond(x, y, sel);
            return p + (r === r ? r : -99);
        }

        let hotSum = 0;
        for (let w = 0; w < 6; w++) hotSum = hotSum + hotDiamonds(100);

        let obj = { k: 1 };
        let passSum = 0;
        for (let k = 0; k < 50; k++) passSum = passSum + passthroughDriver(obj, 'ok');

        // Edge values through numDiamond / clampDiamond: Int32 overflow, -0.0, NaN, +/-Infinity.
        let ovf = numDiamond(2147483647, 1, true);
        let nz = clampDiamond(-0.0, -1, 1);
        let nanRes = clampDiamond(NaN, 0, 10);
        let infRes = numDiamond(Infinity, 1, true);

        // Bailout on arm 1 and arm 2 of diamond must NOT replay priorSideEffect!
        let warmBail = 0;
        for (let k = 0; k < 40; k++) warmBail = diamondBailDriver(k, 2, (k & 1) === 0);
        let beforePrior = priorCalls;
        let valOfHits = 0;
        let valObj = { valueOf() { valOfHits = valOfHits + 1; return 4.5; } };
        let bailArm1 = diamondBailDriver(valObj, 2, true);
        let bailArm2 = diamondBailDriver(valObj, 2, false);
        let bailStr = diamondBailDriver('5', 2, true);
        let afterPrior = priorCalls;

        print('diamonds', hotSum, passSum, ovf, nz, nanRes === nanRes, infRes === Infinity, bailArm1, bailArm2, bailStr, afterPrior - beforePrior, valOfHits);
        hotSum + passSum + ovf + bailArm1 + bailArm2 + bailStr + valOfHits;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // hotDiamonds (fn 8) must inline every leaf & depth-2 wrapDiamond with ZERO call handoffs.
    let hot_block = tier.compiled_block(Some(8)).expect("hotDiamonds compiled");
    assert_eq!(hot_block.max_inlined_depth(), 2);
    let hot_stats = tier.block_stats(Some(8)).expect("hotDiamonds stats");
    assert_eq!(hot_stats.call_handoffs, 0, "{hot_stats:?}");
    assert!(hot_stats.inlined_call_hits >= 1500, "{hot_stats:?}");

    // passthroughDriver (fn 9) must inline all 4 direct-return leaves with ZERO call handoffs
    // even though arguments are non-scalar objects and strings!
    let pass_stats = tier.block_stats(Some(9)).expect("passthroughDriver stats");
    assert_eq!(
        pass_stats.call_handoffs, 0,
        "direct-return leaves must not bail out on object/string passthrough: {pass_stats:?}"
    );
    assert!(pass_stats.inlined_call_hits >= 40, "{pass_stats:?}");

    // Exact forced low-fuel budget sweep across asymmetric diamond arms & direct-return leaves.
    let sweep_src = "
        function asymDiamond(a, b, sel) {
            let t;
            if (sel) {
                t = a + b;
            } else {
                let u = a - b;
                let v = u * 0.5;
                t = v + 3.25;
            }
            return t * 2;
        }
        function id(x) { return x; }
        function drive(n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                s = s + asymDiamond(id(i, 9), i & 3, (i & 1) === 0);
            }
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 8; r++) acc = acc + drive(50);
        acc;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 250_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 400 && min_budget < 250_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "diamond/direct-return budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[test]
fn guarded_monomorphic_two_call_composition_changing_targets_no_replay_and_budgets() {
    let source = "
        function stepA(a, b) {
            return (a + b) * 0.5 + 1;
        }
        function stepB(x, y) {
            return x > 20 ? x - y * 0.25 : x + y * 0.5;
        }
        function stepAlt(a, b) {
            return a - b + 7.5;
        }
        // Monomorphic two-call composition inside a hot loop: both f and g are parameters!
        function composeLoop(f, g, n) {
            let x = 1.5;
            for (let i = 0; i < n; i++) {
                x = f(g(x, i & 7), i & 3);
            }
            return x;
        }
        // Same-callee two-call composition: tests handle deduplication & exact `f === g`.
        function composeSame(f, g, n) {
            let eq = f === g ? 1 : 0;
            let x = 0.5;
            for (let i = 0; i < n; i++) {
                x = f(g(x, i & 3), 2);
            }
            return x + eq;
        }
        // Prior side effect before composed calls: guard failure on 2nd call must NOT replay!
        let priorHits = 0;
        function bumpPrior() {
            priorHits = priorHits + 1;
            return priorHits;
        }
        function composeWithPrior(f, g, x) {
            let p = bumpPrior();
            let t = g(x, 2);
            return p + f(t, 1);
        }
        // Dynamic self-recursion: must never be inlined and must keep exact stack limit.
        function dynRec(fn, n) {
            if (n <= 0) return 1;
            return fn(fn, n - 1) + 1;
        }

        // Warm composeLoop monomorphically (total iterations <= 1024).
        let monoSum = 0;
        for (let r = 0; r < 10; r++) monoSum = monoSum + composeLoop(stepB, stepA, 80);

        // Warm composeSame with identical JS object passed for both f and g.
        let sameSum = 0;
        for (let r = 0; r < 12; r++) sameSum = sameSum + composeSame(stepA, stepA, 60);

        // Warm composeWithPrior monomorphically, then fail 2nd guard via changed target, Proxy,
        // bound function, non-callable (TypeError), and valueOf object!
        let priorWarm = 0;
        for (let k = 0; k < 60; k++) priorWarm = priorWarm + composeWithPrior(stepB, stepA, k + 0.5);
        let beforeTargetChanges = priorHits;
        let chg1 = composeWithPrior(stepAlt, stepA, 4.5);
        let chg2 = composeWithPrior(stepB, stepAlt, 4.5);
        let proxyCalls = 0;
        let proxyF = new Proxy(stepB, {
            apply(target, thisArg, args) {
                proxyCalls = proxyCalls + 1;
                return target.apply(thisArg, args);
            }
        });
        let chgProxy = composeWithPrior(proxyF, stepA, 4.5);
        let boundF = stepB.bind(null, 10);
        let chgBound = composeWithPrior(boundF, stepA, 4.5);
        let typeErrCaught = 0;
        try {
            composeWithPrior(123, stepA, 4.5);
        } catch (e) {
            if (e instanceof TypeError) typeErrCaught = 1;
        }
        let valOfHits = 0;
        let obj = { valueOf() { valOfHits = valOfHits + 1; return 3.5; } };
        let chgValOf = composeWithPrior(stepB, stepA, obj);
        let afterTargetChanges = priorHits;

        // Repeated target alternation on composeLoop triggers clean deopt without thrashing.
        let polySum = 0;
        for (let k = 0; k < 12; k++) {
            polySum = polySum + composeLoop((k & 1) === 0 ? stepB : stepAlt, stepA, 10);
        }

        // Dynamic recursion: shallow + RangeError cliff.
        let recShallow = 0;
        for (let k = 0; k < 40; k++) recShallow = dynRec(dynRec, 4);
        let recOverflow = 0;
        try {
            dynRec(dynRec, 260);
        } catch (e) {
            if (e instanceof RangeError) recOverflow = 1;
        }

        print('mono_comp', monoSum, sameSum, priorWarm, chg1, chg2, chgProxy, proxyCalls, chgBound, typeErrCaught, chgValOf, valOfHits, afterTargetChanges - beforeTargetChanges, polySum, recShallow, recOverflow);
        monoSum + sameSum + chg1 + chg2 + chgProxy + chgBound + chgValOf + polySum + recShallow + recOverflow + typeErrCaught;
    ";

    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(8_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();

    let jit_script = compile_js(source);
    let mut jit_out = Vec::new();
    let mut tier = BaselineTier::new(&jit_script);
    let actual = tier
        .execute_value_with_output(8_000_000, |args| jit_out.push(args.to_vec()))
        .unwrap();

    assert_eq!(actual, expected);
    assert_eq!(jit_out, interp_out);

    // composeSame (fn 4) stayed monomorphic and must have 2 guarded dynamic inline sites!
    let same_block = tier.compiled_block(Some(4)).expect("composeSame compiled");
    assert_eq!(
        same_block.guarded_inline_site_count(),
        2,
        "composeSame must specialize both dynamic calls with identity guards"
    );
    let same_stats = tier.block_stats(Some(4)).expect("composeSame stats");
    assert!(
        same_stats.inlined_call_hits >= 400,
        "composeSame must execute guarded monomorphic inlined calls: {same_stats:?}"
    );

    // composeLoop (fn 3) executed guarded inlined calls during the monomorphic phase AND
    // cleanly jettisoned / de-specialized after repeated alternating targets in polySum!
    let loop_stats = tier.block_stats(Some(3)).expect("composeLoop stats");
    assert!(
        loop_stats.inlined_call_hits >= 600,
        "composeLoop must execute guarded monomorphic two-call composition inline: {loop_stats:?}"
    );
    assert!(
        loop_stats.jettisons >= 1 && loop_stats.call_ic_polymorphic_hits >= 50,
        "repeated target changes on composeLoop must trigger clean deopt jettison into polymorphic dispatch: {loop_stats:?}"
    );

    // dynRec (fn 7) must NEVER specialize recursive dynamic self-calls.
    let rec_block = tier.compiled_block(Some(7)).expect("dynRec compiled");
    assert_eq!(rec_block.guarded_inline_site_count(), 0);
    assert!(rec_block.inlined_callees().is_empty());

    // Exact forced low-fuel budget sweep across guarded monomorphic composition & target change.
    let sweep_src = "
        function a(x, y) { return (x + y) * 0.5; }
        function b(x) { return x + 1.25; }
        function alt(x) { return x - 0.5; }
        function comp(f, g, n) {
            let s = 0;
            for (let i = 0; i < n; i++) s = f(g(s, i & 3));
            return s;
        }
        let acc = 0;
        for (let r = 0; r < 6; r++) acc = acc + comp(b, a, 40);
        acc + comp(alt, a, 6);
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 250_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 400 && min_budget < 250_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "guarded monomorphic composition budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_second_identity_bimorphic_churn_and_observable_fallbacks() {
    let mono_source = "
        function addp(x) { return x + 0.5; }
        function subp(x) { return x - 0.25; }
        function apply(fn, x) { return fn(x); }
        let s = 0.5;
        for (let i = 0; i < 600; i++) {
            s = apply((i & 1) === 0 ? addp : subp, s);
        }
        for (let i = 0; i < 240; i++) {
            s = apply((i & 1) === 0 ? addp : subp, s);
        }
        print('bimorphic_mono', s);
        s;
    ";
    let mut mono_interp_out = Vec::new();
    let mono_expected = compile_js(mono_source)
        .execute_interpreted_with_output_result(2_000_000, |args| {
            mono_interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let mono_script = compile_js(mono_source);
    let mut mono_out = Vec::new();
    let mut mono_tier = BaselineTier::new(&mono_script);
    let mono_actual = mono_tier
        .execute_value_with_output(2_000_000, |args| mono_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(mono_actual, mono_expected);
    assert_eq!(mono_out, mono_interp_out);
    let apply_block = mono_tier.compiled_block(Some(2)).expect("apply compiled");
    assert_eq!(
        apply_block.guarded_inline_site_count(),
        1,
        "one dynamic call site expected"
    );
    assert_eq!(
        apply_block.guarded_callee_slot_count(),
        2,
        "both hot identities must be guarded at one site"
    );
    let mono_stats = mono_tier.block_stats(Some(2)).expect("apply stats");
    assert!(
        mono_stats.inlined_call_hits > 0,
        "guarded identities must actually inline: {mono_stats:?}"
    );

    let source = "
        function addp(x) { return x + 0.5; }
        function subp(x) { return x - 0.25; }
        function mulp(x) { return x * 1.5; }
        function defp(x, y = 1.25) { return x + y; }
        function apply(fn, x) { return fn(x); }
        let s = 0.5;
        for (let i = 0; i < 400; i++) {
            s = apply((i & 1) === 0 ? addp : subp, s);
        }
        for (let i = 0; i < 48; i++) {
            s = apply(mulp, s);
        }
        for (let i = 0; i < 96; i++) {
            s = apply((i & 1) === 0 ? defp : addp, s);
        }
        print('bimorphic_churn', s);
        s;
    ";
    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(2_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let script = compile_js(source);
    let mut out = Vec::new();
    let mut tier = BaselineTier::new(&script);
    let actual = tier
        .execute_value_with_output(2_000_000, |args| out.push(args.to_vec()))
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(out, interp_out);
    let stats = tier.block_stats(Some(4)).expect("apply stats");
    assert!(
        stats.call_handoffs > 0 || stats.jettisons > 0,
        "third-target churn must fall back or de-specialize: {stats:?}"
    );

    let edge = "
        function boom(x) { throw new Error('boom:' + x); }
        function boxed(x) { let t = { v: x }; return t.v + 0.5; }
        function makeAdd(k) { return function (x) { return x + k; }; }
        function dispatch(fn, x) { return fn(x); }
        let trace = '';
        let s = 1.5;
        for (let i = 0; i < 200; i++) s = dispatch((i & 1) === 0 ? boxed : makeAdd(2), s);
        for (let i = 0; i < 12; i++) {
            try { dispatch(boom, i); } catch (e) { trace = trace + e.message + ';'; }
        }
        fullGC();
        let viaDirect = dispatch(makeAdd(3), 4);
        let viaCall = dispatch.call(null, makeAdd(3), 4);
        let viaApply = dispatch.apply(null, [makeAdd(3), 4]);
        print('edge', s, trace, viaDirect, viaCall, viaApply);
        s + viaDirect + viaCall + viaApply + trace.length;
    ";
    let mut edge_interp = Vec::new();
    let edge_expected = compile_js(edge)
        .execute_value_with_output(3_000_000, |args| edge_interp.push(args.to_vec()))
        .unwrap();
    let edge_script = compile_js(edge);
    let mut edge_out = Vec::new();
    let mut edge_tier = BaselineTier::new(&edge_script);
    let edge_actual = edge_tier
        .execute_value_with_output(3_000_000, |args| edge_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(edge_actual, edge_expected);
    assert_eq!(edge_out, edge_interp);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_early_return_scalar_helpers_overflow_nan_signed_zero_and_budgets() {
    let source = "
        function emin(a, b) { if (a < b) return a; return b; }
        function emax(a, b) { if (a > b) return a; return b; }
        function esel(c, a, b) { if (c) return a; return b; }
        function escaled(a, t) { let half = 0.5; let two = 2; return a * half + t * two; }
        function drive(n) {
            let s = 0.5;
            for (let i = 0; i < n; i++) {
                s = emin(s + i * 0.25, 7.5);
                s = emax(s, -3.25);
                s = esel((i & 1) === 0, s, -0.0);
                s = escaled(s, i & 3);
            }
            return s;
        }
        let r = 0;
        for (let k = 0; k < 12; k++) r = r + drive(120);
        let ovf = emin(2147483647, 1) + emax(-2147483648, 0);
        let nan1 = esel(false, NaN, -0.0);
        let nan2 = emax(NaN, 1);
        let nz1 = Object.is(esel(false, 1, -0.0), -0.0);
        let nz2 = Object.is(emin(-0.0, 0), -0.0);
        let nz3 = Object.is(escaled(-0.0, 0), -0.0);
        let inf = emax(Infinity, 1) === Infinity;
        print('early', r, ovf, nan1 !== nan1, nan2 !== nan2, nz1, nz2, nz3, inf);
        r + ovf + (nan1 !== nan1 ? 1 : 0) + (nan2 !== nan2 ? 1 : 0)
            + (nz1 ? 1 : 0) + (nz2 ? 1 : 0) + (nz3 ? 1 : 0) + (inf ? 1 : 0);
    ";
    let mut interp_out = Vec::new();
    let expected = compile_js(source)
        .execute_interpreted_with_output_result(3_000_000, |args| {
            interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let script = compile_js(source);
    let mut out = Vec::new();
    let mut tier = BaselineTier::new(&script);
    let actual = tier
        .execute_value_with_output(3_000_000, |args| out.push(args.to_vec()))
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(out, interp_out);
    let stats = tier.block_stats(Some(4)).expect("drive stats");
    assert_eq!(stats.call_handoffs, 0, "{stats:?}");
    assert!(stats.inlined_call_hits > 0, "{stats:?}");

    // Prior observable work before a guarded call must run exactly once even when a guard
    // misses or the body bails out: no replay of the already-evaluated arguments/effects.
    let prior_source = "
        let prior = 0;
        function bump() { prior = prior + 1; return prior; }
        function addp(x) { return x + 0.5; }
        function subp(x) { return x - 0.25; }
        function mulp(x) { return x * 1.5; }
        function guarded(fn, x) { let p = bump(); return p + fn(x); }
        let s = 0.5;
        for (let i = 0; i < 400; i++) {
            s = guarded((i & 1) === 0 ? addp : subp, s);
        }
        let afterMono = prior;
        for (let i = 0; i < 48; i++) s = guarded(mulp, s);
        let caught = 0;
        try { guarded(123, s); } catch (e) { caught = e instanceof TypeError ? 1 : 0; }
        let total = prior;
        print('prior', s, afterMono, total, caught);
        s + afterMono + total + caught;
    ";
    let mut prior_interp_out = Vec::new();
    let prior_expected = compile_js(prior_source)
        .execute_interpreted_with_output_result(3_000_000, |args| {
            prior_interp_out.push(args.to_vec());
            Ok(())
        })
        .unwrap();
    let prior_script = compile_js(prior_source);
    let mut prior_out = Vec::new();
    let mut prior_tier = BaselineTier::new(&prior_script);
    let prior_actual = prior_tier
        .execute_value_with_output(3_000_000, |args| prior_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(prior_actual, prior_expected);
    assert_eq!(prior_out, prior_interp_out);

    // Exact forced low-fuel sweep over the early-return helpers and a prior side effect.
    let sweep_src = "
        let prior = 0;
        function bump() { prior = prior + 1; return prior; }
        function emin(a, b) { if (a < b) return a; return b; }
        function emax(a, b) { if (a > b) return a; return b; }
        function run(n) {
            let s = 0.5;
            for (let i = 0; i < n; i++) {
                let p = bump();
                s = emax(emin(s + i * 0.25, 7.5) + p * 0.125, -3.25);
            }
            return s;
        }
        let acc = 0;
        for (let k = 0; k < 8; k++) acc = acc + run(48);
        acc + prior;
    ";
    let probe = compile_js(sweep_src);
    let mut low = 0usize;
    let mut high = 250_000usize;
    while low < high {
        let mid_b = low + (high - low) / 2;
        if probe.execute_interpreted_value(mid_b).is_ok() {
            high = mid_b;
        } else {
            low = mid_b + 1;
        }
    }
    let min_budget = low;
    assert!(min_budget > 400 && min_budget < 250_000);
    let mut budgets: Vec<usize> = (0..=30).collect();
    let tail = min_budget.saturating_sub(120);
    budgets.extend(tail..=min_budget + 2);
    for b in (30..tail).step_by(97) {
        budgets.push(b);
    }
    for budget in budgets {
        let i_s = compile_js(sweep_src);
        let j_s = compile_js(sweep_src);
        assert_eq!(
            execute_script_with_baseline(&j_s, budget).map(|r| r.value),
            i_s.execute_interpreted_value(budget),
            "early-return budget mismatch at budget={budget} (min_budget={min_budget})"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_second_identity_mixed_arity_and_numeric_profiles() {
    // One dynamic site alternates a zero-parameter and a one-parameter callee: the extra
    // actual argument and each identity's own formal shape must stay exact.
    let arity = "
        function zero() { return 42.5; }
        function unary(x) { return x + 1; }
        function apply(fn, x) { return fn(x); }
        let s = 0.5;
        for (let i = 0; i < 600; i++) {
            s = apply((i & 1) === 0 ? zero : unary, s);
        }
        print('arity', s);
        s;
    ";
    let mut arity_interp = Vec::new();
    let arity_expected = compile_js(arity)
        .execute_value_with_output(2_000_000, |args| arity_interp.push(args.to_vec()))
        .unwrap();
    let arity_script = compile_js(arity);
    let mut arity_out = Vec::new();
    let mut arity_tier = BaselineTier::new(&arity_script);
    let arity_actual = arity_tier
        .execute_value_with_output(2_000_000, |args| arity_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(arity_actual, arity_expected);
    assert_eq!(arity_out, arity_interp);
    let arity_block = arity_tier.compiled_block(Some(2)).expect("apply compiled");
    assert_eq!(arity_block.guarded_inline_site_count(), 1);
    assert_eq!(arity_block.guarded_callee_slot_count(), 2);

    // The same site alternates two callees that both accept Int32 and Double: each guarded
    // numeric path must agree with the interpreter across overflow and fractional inputs.
    let numeric = "
        function addp(x) { return x + 1; }
        function mulp(x) { return x * 0.5; }
        function apply(fn, x) { return fn(x); }
        let s = 0;
        for (let i = 0; i < 600; i++) {
            s = apply((i & 1) === 0 ? addp : mulp, s);
        }
        let ovf = apply(addp, 2147483647);
        let frac = apply(mulp, 0.25);
        let nz = Object.is(apply(mulp, -0.5), -0.0);
        print('numeric_profiles', s, ovf, frac, nz);
        s + ovf + frac + (nz ? 1 : 0);
    ";
    let mut num_interp = Vec::new();
    let num_expected = compile_js(numeric)
        .execute_value_with_output(2_000_000, |args| num_interp.push(args.to_vec()))
        .unwrap();
    let num_script = compile_js(numeric);
    let mut num_out = Vec::new();
    let mut num_tier = BaselineTier::new(&num_script);
    let num_actual = num_tier
        .execute_value_with_output(2_000_000, |args| num_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(num_actual, num_expected);
    assert_eq!(num_out, num_interp);
    let num_block = num_tier.compiled_block(Some(2)).expect("apply compiled");
    assert_eq!(num_block.guarded_inline_site_count(), 1);
    assert_eq!(num_block.guarded_callee_slot_count(), 2);

    // An Int32-only bit-op callee and a Double-producing callee share a site: the incompatible
    // numeric profile must always fall back or de-specialize while preserving exact results.
    let mismatch = "
        function intp(x) { return (x | 0) + 1; }
        function dblp(x) { return x + 0.5; }
        function apply(fn, x) { return fn(x); }
        let s = 0;
        for (let i = 0; i < 400; i++) {
            s = apply((i & 1) === 0 ? intp : dblp, s);
        }
        print('numeric_mismatch', s);
        s;
    ";
    let mut mix_interp = Vec::new();
    let mix_expected = compile_js(mismatch)
        .execute_value_with_output(2_000_000, |args| mix_interp.push(args.to_vec()))
        .unwrap();
    let mix_script = compile_js(mismatch);
    let mut mix_out = Vec::new();
    let mut mix_tier = BaselineTier::new(&mix_script);
    let mix_actual = mix_tier
        .execute_value_with_output(2_000_000, |args| mix_out.push(args.to_vec()))
        .unwrap();
    assert_eq!(mix_actual, mix_expected);
    assert_eq!(mix_out, mix_interp);
    let mix_stats = mix_tier.block_stats(Some(2)).expect("apply stats");
    assert!(
        mix_stats.jettisons > 0 || mix_stats.call_handoffs > 0 || mix_stats.slow_exits > 0,
        "incompatible numeric profiles must fall back or de-specialize: {mix_stats:?}"
    );
}
