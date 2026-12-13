// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    compiler::{Script, compile},
    ftl::{
        self, Completion, NativeFunction,
        Rep::{Double as D, Int32 as I},
        Scalar,
    },
    interpreter::RuntimeValue,
    values::ValueBits,
};
use std::{sync::atomic::AtomicBool, time::Instant};

static ACTIVE: AtomicBool = AtomicBool::new(false);

fn script(text: &str) -> Script {
    compile(&text.encode_utf16().collect::<Vec<_>>()).unwrap()
}
fn int(n: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(n))
}
fn double(x: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap())
}
fn function(body: &str, types: &[ftl::Rep]) -> NativeFunction {
    let s = script(&format!("function f(a,b){{{body}}}"));
    ftl::compile_function(&s, 0, types, &ACTIVE).unwrap()
}

const INTEGER: &str = "var s=0;for(var i=0;i<a;i++)s=s+(b*3+7);return s";
const FLOAT: &str = "var s=0;for(var i=0;i<a;i++)s=s+(b*1.5+0.25);return s";
const NESTED: &str = "var s=0;var x=1;var y=2;var z=3;var j=0;
    for(var i=0;i<a;i++){for(j=0;j<a;j++){
        var t=x;x=y;y=z;z=t;
        s=s+(b*1.5+0.25)+x+y+z+i+j
    }}return s";

fn sample(label: &str, f: NativeFunction, args: [RuntimeValue; 2], expected: Scalar) {
    let run = || f.run(&args, 12000, &ACTIVE).unwrap();
    let reference = run();
    assert_eq!(reference.completion, Completion::Return(expected));
    assert!(reference.entries > 0);
    let mut times = [0; 11];
    for ns in &mut times {
        let t = Instant::now();
        let result = run();
        *ns = t.elapsed().as_nanos();
        assert_eq!(result, reference);
    }
    times.sort_unstable();
    println!(
        "{label} bytes={} insns={} words={} median_ns={} steps={} edges={}",
        f.code_size(),
        f.instruction_count(),
        f.scratch_slots(),
        times[5],
        reference.steps,
        reference.backedges
    );
}
#[test]
#[ignore = "bounded paired release sample"]
fn measure_integer() {
    sample(
        "integer",
        function(INTEGER, &[I, I]),
        [int(112), int(4)],
        Scalar::Int32(2128),
    );
}
#[test]
#[ignore = "bounded paired release sample"]
fn measure_float() {
    sample(
        "float",
        function(FLOAT, &[I, D]),
        [int(112), double(0.5)],
        Scalar::double(112.),
    );
}
#[test]
#[ignore = "bounded paired release sample"]
fn measure_nested() {
    sample(
        "nested",
        function(NESTED, &[I, D]),
        [int(9), double(0.5)],
        Scalar::double(1215.),
    );
}

#[test]
fn floating_preheader_and_pressure() {
    let f = function(FLOAT, &[I, D]);
    assert_eq!(f.hoisted_arithmetic(), 2);
    for n in [0, 1, 67] {
        for x in [-0., 0.5, f64::NAN, f64::INFINITY] {
            let run = f.run(&[int(n), double(x)], 5000, &ACTIVE).unwrap();
            let mut expected = 0.;
            for _ in 0..n {
                expected += x * 1.5 + 0.25;
            }
            assert_eq!(run.completion, Completion::Return(Scalar::double(expected)));
        }
    }
    let f = function(NESTED, &[I, D]);
    assert_eq!(f.hoisted_arithmetic(), 2);
    let run = f.run(&[int(9), double(0.5)], 6000, &ACTIVE).unwrap();
    assert_eq!(run.completion, Completion::Return(Scalar::double(1215.)));
    assert_eq!(run.backedges, 90);
}
#[test]
fn imported_double_is_the_invariant_not_the_original_formal() {
    let source = "function f(a,b){b=b+0.25;var x=0;for(var i=0;i<a;i++){x=x+(b*1.5+0.25)}return x}f(538,0.25)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(15000).unwrap().to_number(), 538.);
    assert_eq!(tier.stats().osr_entries, 1);
    assert_eq!(tier.compiled(0).unwrap().hoisted_arithmetic(), 2);
}

#[test]
fn conditional_invariant_zero_and_cancel() {
    let f = function(
        "var x=b;for(var i=0;i<a;i++){if(i>1)x=b*0.0}return x",
        &[I, D],
    );
    assert_eq!(f.hoisted_arithmetic(), 1);
    for n in [0, 1, 3] {
        let result = f.run(&[int(n), double(-1.5)], 500, &ACTIVE).unwrap();
        assert_eq!(
            result.completion,
            Completion::Return(Scalar::double(if n == 3 { -0. } else { -1.5 }))
        );
    }
    let f = function(FLOAT, &[I, D]);
    let args = [int(80), double(1.25)];
    let mut polls = 0;
    let stopped = f
        .run_batched(&args, 5000, || {
            polls += 1;
            polls == 2
        })
        .unwrap();
    assert_eq!(stopped.completion, Completion::Cancelled);
    assert_eq!(stopped.backedges, ftl::POLL_INTERVAL);
    let fast = f.run(&args, 5000, &ACTIVE).unwrap();
    let slow = f.run_with_poll(&args, 5000, || false).unwrap();
    assert_eq!((fast.completion, fast.steps), (slow.completion, slow.steps));
    for fuel in [0, 1, 12, stopped.steps - 1, stopped.steps, fast.steps - 1] {
        let x = f.run_with_poll(&args, fuel, || false).unwrap();
        let y = f.run(&args, fuel, &ACTIVE).unwrap();
        assert_eq!((x.completion, x.steps), (y.completion, y.steps));
    }
}

#[test]
fn deferred_overflow_and_negative_zero_use_original_sites() {
    let f = function(
        "var x=0;for(var i=0;i<a;i++){x=x+1;if(i>2)x=x+(b*3+7)}return x",
        &[I, I],
    );
    assert_eq!(f.hoisted_arithmetic(), 2);
    for (n, b) in [
        (0, i32::MAX),
        (3, i32::MAX),
        (4, i32::MAX),
        (5, 715827882),
        (5, 12),
    ] {
        let run = f.run(&[int(n), int(b)], 1000, &ACTIVE).unwrap();
        let oracle = f.lowered().capture_b3(&[n, b], 3000).unwrap();
        match (run.completion, oracle) {
            (Completion::Exit(s), ftl::Execution::Exit(other)) => {
                assert!(n >= 4);
                assert_eq!(s, other);
            }
            (Completion::Return(x), ftl::Execution::Return(y)) => assert_eq!(x, y),
            pair => panic!("{pair:?}"),
        }
    }
    let f = function(
        "var x=0;for(var i=0;i<a;i++){if(i>0)x=b*0}return x",
        &[I, I],
    );
    assert_eq!(f.hoisted_arithmetic(), 1);
    for n in [0, 1, 2] {
        let r = f.run(&[int(n), int(-2)], 256, &ACTIVE).unwrap();
        if n < 2 {
            assert_eq!(r.completion, Completion::Return(Scalar::Int32(0)));
        } else {
            let Completion::Exit(s) = r.completion else {
                panic!()
            };
            assert_eq!(s.site().reason, ftl::Reason::NegativeZero);
            assert_eq!(
                ftl::Execution::Exit(s),
                f.lowered().capture_b3(&[n, -2], 500).unwrap()
            );
        }
    }
}

#[test]
fn deferred_exit_after_osr_does_not_replay_prefix_or_iterations() {
    let s = script(
        "function f(a,b){
        print(17);
        var x=0; for(var i=0;i<a;i++){x++;if(i>510)x=x+(b*2)}
        return x
    } print(f(513,2147483647))",
    );
    let mut tier = ftl::FtlTier::new(&s);
    let mut out = Vec::new();
    tier.execute_with_output(18000, |args| out.push(args[0].to_number()))
        .unwrap();
    assert_eq!(out, [17., 8589935101.]);
    let st = tier.stats();
    assert_eq!((st.loop_entries, st.exits, st.errors), (1, 1, 0), "{st:?}");
    let (_, site) = st.last_exit.unwrap();
    let bytes = &s.function_block(0).unwrap().bytecode().bytes;
    assert_eq!(
        jsc_rs::bytecode::decode_at(bytes, site.origin.offset)
            .unwrap()
            .opcode()
            .name,
        "op_mul"
    );
}

#[test]
fn exact_vm_budget_around_invariant_retry() {
    use jsc_rs::interpreter::Error;
    let text = "function f(n,x){var s=0;for(var i=0;i<n;i++){s++;if(i>1)s=s+(x*2)}return s}f(3,2147483647)";
    let s = script(text);
    let plain = script(text);
    for _ in 0..36 {
        s.execute_value(256).unwrap();
    }
    let mut tier = ftl::FtlTier::new(&s);
    for fuel in 1..=100 {
        match (plain.execute_value(fuel), tier.execute_value(fuel)) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (Err(Error::BudgetExceeded(a)), Err(Error::BudgetExceeded(b))) => {
                assert_eq!(a, b, "fuel {fuel}")
            }
            pair => panic!("fuel {fuel}: {pair:?}"),
        }
    }
    let st = tier.stats();
    assert!(
        st.budget_exits > 10 && st.exits > 0 && st.widened == 1,
        "{st:?}"
    );
}

#[test]
fn taken_edge_proves_only_bounded_steps() {
    for (body, count) in [
        (INTEGER, 1),
        ("var i=b;while(i>a)i--;return i", 1),
        ("var i=b;while(a>i)i=i+1;return i", 1),
        ("var i=b;while(i<90)i=i+3;return i", 1),
        ("var i=b;while(i<=a)i++;return i", 0),
        ("var i=b;while(i<a)i=i+2;return i", 0),
        ("var i=b;while(i<a)i=i-1;return i", 0),
        ("var i=b;while(i<a){i=i+3;i++}return i", 0),
    ] {
        let f = function(body, &[I, I]);
        assert_eq!(f.proved_updates(), count, "{body}");
    }
    let f = function("var i=b;while(i<=a)i++;return i", &[I, I]);
    let r = f
        .run(&[int(i32::MAX), int(i32::MAX)], 128, &ACTIVE)
        .unwrap();
    assert!(matches!(r.completion, Completion::Exit(_)));
}

#[test]
fn osr_cannot_bypass_induction_bounds() {
    let s = script("function f(a,b){var i=b;while(i<a)i++;return i}");
    let f = ftl::compile_function(&s, 0, &[I, I], &ACTIVE).unwrap();
    assert_eq!(f.proved_updates(), 1);
    let ir = f.lowered();
    let bytes = &s.function_block(0).unwrap().bytecode().bytes;
    let point = ir
        .procedure()
        .blocks()
        .filter_map(|b| ir.block_entry(b))
        .find(|p| {
            jsc_rs::bytecode::decode_at(bytes, p.origin.offset)
                .unwrap()
                .opcode()
                .name
                == "op_loop_hint"
        })
        .unwrap();
    let locals = vec![int(i32::MAX); point.locals.len()];
    let result = f.run_osr(
        point.origin.offset,
        &locals,
        &[int(4), int(1)],
        300,
        &ACTIVE,
    );
    assert!(
        matches!(result, Err(ftl::NativeError::OsrLocal(_))),
        "{result:?}"
    );
}

#[test]
fn changing_ranges_retire_before_any_effect() {
    for (condition, step, warm, edge, expected) in [
        ("i<a", "i+3", "12,0", "2147483647,2147483646", 2147483649.),
        (
            "i>a",
            "i-3",
            "0,12",
            "-2147483648,-2147483647",
            -2147483650.,
        ),
        ("i<=a", "i+1", "12,9", "2147483647,2147483647", 2147483648.),
    ] {
        let source = format!(
            "function f(a,b){{var i=b;while({condition})i={step};return i}}
            for(var k=0;k<40;k++)f({warm});
            print(f({edge}));print(f({warm}));f({edge})"
        );
        let s = script(&source);
        let mut tier = ftl::FtlTier::new(&s);
        let mut out = Vec::new();
        let answer = tier
            .execute_with_output(40000, |a| out.push(a[0].to_number()))
            .unwrap();
        assert_eq!(out[0], expected);
        assert_eq!(answer.to_number(), expected);
        let st = tier.stats();
        assert_eq!(
            (st.range_versions, st.range_retries, st.retired, st.compiled),
            (1, 1, 1, 2),
            "{st:?}"
        );
        assert_eq!(st.exits, 2, "{st:?}");
        assert!(!tier.compiled(0).unwrap().has_range_guard());
    }
}
#[test]
fn ranged_image_guards_machine_entry_and_osr() {
    let s = script("function f(a,b){var i=b;while(i<a)i=i+3;return i} f(1600,0)");
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(tier.execute_value(12000).unwrap().to_number(), 1602.);
    assert_eq!(tier.stats().osr_entries, 1);
    let f = tier.compiled(0).unwrap();
    assert!(f.has_range_guard());
    let bad = f
        .run(&[int(i32::MAX), int(i32::MAX - 1)], 300, &ACTIVE)
        .unwrap();
    assert_eq!(
        (bad.entries, bad.completion, bad.steps),
        (1, Completion::Guard(0), 0)
    );
    let bytes = &s.function_block(0).unwrap().bytecode().bytes;
    let point = f
        .lowered()
        .procedure()
        .blocks()
        .filter_map(|b| f.lowered().block_entry(b))
        .find(|p| {
            jsc_rs::bytecode::decode_at(bytes, p.origin.offset)
                .unwrap()
                .opcode()
                .name
                == "op_loop_hint"
        })
        .unwrap();
    let mut locals = vec![int(0); point.locals.len()];
    let bound = point.locals.iter().position(Option::is_some).unwrap();
    locals[bound] = int(i32::MAX);
    let osr = f.run_osr(
        point.origin.offset,
        &locals,
        &[int(12), int(0)],
        300,
        &ACTIVE,
    );
    assert!(
        matches!(osr,Err(ftl::NativeError::OsrLocal(i)) if i==bound),
        "{osr:?}"
    );
}

#[test]
fn literals_copied_into_live_locals_are_not_proofs() {
    for body in [
        "var step=2;var i=b;while(i<100)i+=step;return i",
        "var end=100;var i=b;while(i<end)i+=2;return i",
    ] {
        let f = function(body, &[I, I]);
        assert_eq!(f.proved_updates(), 0, "{body}");
    }
}

#[test]
fn fused_predicates_and_parallel_cycles() {
    let f = function(
        "var x=1;var y=2;var z=3;for(var i=0;i<a;i++){var t=x;x=y;y=z;z=t;if(i<b)x+=1}return 100*x+10*y+z",
        &[I, D],
    );
    for n in [0, 1, 2, 3, 64, 65] {
        for b in [0.5, 2.5, f64::NAN] {
            let (mut x, mut y, mut z) = (1, 2, 3);
            for i in 0..n {
                (x, y, z) = (y, z, x);
                if f64::from(i) < b {
                    x += 1;
                }
            }
            let result = f.run(&[int(n), double(b)], 6000, &ACTIVE).unwrap();
            assert_eq!(
                result.completion,
                Completion::Return(Scalar::Int32(100 * x + 10 * y + z)),
                "{n} {b}"
            );
        }
    }
    let f = function(
        "var s=0;for(var i=0;i<a;i++){var test=i<b;if(test)s++;if(!test)s--}return s",
        &[I, I],
    );
    assert_eq!(
        f.run(&[int(67), int(3)], 6000, &ACTIVE).unwrap().completion,
        Completion::Return(Scalar::Int32(-61))
    );
}

#[test]
#[ignore = "bounded NATIVE_JSC and RUST_SHELL required"]
fn bounded_loop_comparison() {
    use std::process::Command;
    // Each process executes fewer than 1600 loop iterations including
    // both levels of the pressure case.
    let text = format!(
        "
        function count(a,b){{var i=b;while(i<a)i=i+3;return i}}
        print(count(1510,0));print(count(2147483647,2147483646));print(count(7,1));
        function delayed(a,b){{var s=0;for(var i=0;i<a;i++){{s++;if(i>508)s=s+(b*2)}}return s}}
        print(delayed(512,2147483647));print(delayed(0,2147483647));
        function nested(a,b){{{NESTED}}}
        print(nested(22,0.5));print(nested(2,NaN));
        function zero(a,b){{var z=b;for(var i=0;i<a;i++)z=b*0;return z}}
        for(var k=0;k<38;k++)zero(0,-2.5);print(1/zero(3,-2.5))"
    );
    let jsc = Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", &text])
        .output()
        .unwrap();
    assert!(jsc.status.success(), "{:?}", jsc.status);
    for flags in [&[][..], &["--ftl-jit", "--ftl-jit-stats"][..]] {
        let result = Command::new(std::env::var_os("RUST_SHELL").unwrap())
            .arg(env!("CARGO_BIN_EXE_jsc"))
            .args(flags)
            .args(["-e", &text])
            .output()
            .unwrap();
        let stats = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{stats}");
        assert_eq!(result.stdout, jsc.stdout, "{stats}");
        if !flags.is_empty() {
            assert!(stats.contains("errors=0"), "{stats}");
            assert!(stats.contains("osr=3 "), "{stats}");
            assert!(stats.contains("slow_exits=2 "), "{stats}");
        }
    }
}

#[test]
fn signed_zero_proof_requires_a_positive_literal() {
    for expr in ["b*3", "3*b", "b*0", "b*a"] {
        let body = format!("var r=0;for(var i=0;i<a;i++)r={expr};return r");
        let f = function(&body, &[I, I]);
        let sites = f.lowered().exits();
        assert_eq!(
            sites.iter().any(|s| s.reason == ftl::Reason::NegativeZero),
            matches!(expr, "b*0" | "b*a")
        );
        assert!(sites.iter().any(|s| s.reason == ftl::Reason::Overflow));
        for b in [i32::MIN, -1, 0, 1, i32::MAX] {
            let native = f.run(&[int(2), int(b)], 512, &ACTIVE).unwrap();
            let model = f.lowered().capture_b3(&[2, b], 1000).unwrap();
            match (native.completion, model) {
                (Completion::Return(x), ftl::Execution::Return(y)) => assert_eq!(x, y),
                (Completion::Exit(x), ftl::Execution::Exit(y)) => assert_eq!(x, y),
                pair => panic!("{expr}: {pair:?}"),
            }
        }
    }
}
