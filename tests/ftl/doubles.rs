// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use Rep::Double as D;

fn double(x: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap())
}
fn verify(f: &NativeFunction, args: [RuntimeValue; 2]) -> ftl::NativeRun {
    let ir = f.lowered();
    let scalars = args.each_ref().map(|v| {
        let bits = v.as_scalar().unwrap();
        bits.as_i32()
            .map(Scalar::Int32)
            .or_else(|| bits.as_double().map(Scalar::double))
            .or_else(|| bits.as_bool().map(Scalar::Boolean))
            .unwrap()
    });
    let high = ir
        .eval_dfg_scalars(&scalars, &mut ftl::Budget::new(20000, &ACTIVE))
        .unwrap();
    let low = ir
        .enter(&args, &mut ftl::Budget::new(40000, &ACTIVE))
        .unwrap();
    let run = f.run(&args, 20000, &ACTIVE).unwrap();
    assert!(run.entries > 0);
    match (&run.completion, low, high) {
        (Completion::Return(x), Execution::Return(y), Outcome::Return(z)) => {
            assert_eq!(*x, y);
            assert_eq!(*x, z);
        }
        (Completion::Exit(x), Execution::Exit(y), Outcome::Exit { frame, reason, .. }) => {
            assert_eq!(*x, y);
            assert_eq!(x.frame(), frame);
            assert_eq!(x.site().reason, reason);
        }
        other => panic!("{other:?}"),
    }
    run
}

#[test]
fn boxed_double_abi_and_recovery() {
    let id = function("let t=a;return t", &[D, I]);
    let exit = function("let t=a;let c=b+1;return t", &[D, I]);
    for x in [
        -0.,
        0.,
        -2.25,
        f64::from_bits(1),
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        let value = Scalar::double(x);
        let r = verify(&id, [double(x), int(1)]);
        assert_eq!(r.completion, Completion::Return(value));
        assert_eq!(value.boxed(), ValueBits::from_number_purified(x));
        let Completion::Exit(s) = verify(&exit, [double(x), int(i32::MAX)]).completion else {
            panic!()
        };
        assert_eq!(s.argument(0), Some(value));
        assert!(s.frame().locals.contains(&Some(value)));
    }
    for arg in [
        boolean(false),
        int(1),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
    ] {
        let r = id.run(&[arg, int(0)], 10, &ACTIVE).unwrap();
        assert_eq!((r.steps, r.completion), (0, Completion::Guard(0)));
    }
    assert_eq!(
        verify(&function("return 1.5", &[I, I]), [int(0), int(0)]).completion,
        Completion::Return(Scalar::double(1.5))
    );
}

#[test]
fn double_truthiness() {
    let branch = function("if(a)return b;return 0", &[D, I]);
    let not = function("return !a", &[D, I]);
    for x in [
        0.,
        -0.,
        f64::NAN,
        0.5,
        -3.,
        f64::INFINITY,
        f64::from_bits(1),
    ] {
        let truth = x != 0. && !x.is_nan();
        assert_eq!(
            verify(&branch, [double(x), int(1)]).completion,
            Completion::Return(Scalar::Int32(i32::from(truth)))
        );
        assert_eq!(
            verify(&not, [double(x), int(1)]).completion,
            Completion::Return(Scalar::Boolean(!truth))
        );
    }
}

#[test]
fn arithmetic_and_ordered_comparisons() {
    for op in [
        "+", "-", "*", "/", "%", "===", "!==", "==", "!=", "<", ">", "<=", ">=",
    ] {
        let f = function(&format!("return a{op}b"), &[D, D]);
        for (x, y) in [
            (0., -0.),
            (0., 0.),
            (4., -0.),
            (-1.25, 2.75),
            (2.75, -1.25),
            (f64::MAX, 2.),
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, 0.),
            (f64::NAN, 0.),
            (0., f64::NAN),
            (f64::NAN, f64::NAN),
        ] {
            let r = verify(&f, [double(x), double(y)]);
            assert!(matches!(r.completion, Completion::Return(_)));
        }
        for sig in [[D, I], [I, D]] {
            let f = function(&format!("return a{op}b"), &sig);
            assert!(
                f.lowered()
                    .procedure()
                    .values()
                    .iter()
                    .any(|v| v.opcode() == jsc_rs::b3::Opcode::IToD)
            );
            for (x, y) in [(0., i32::MIN), (-0., 0), (-1.25, i32::MAX), (f64::NAN, -1)] {
                let args = if sig[0] == D {
                    [double(x), int(y)]
                } else {
                    [int(y), double(x)]
                };
                verify(&f, args);
            }
        }
    }
    let f = function("return -a", &[D, I]);
    for x in [0., -0., 1.25, f64::INFINITY, f64::NAN] {
        assert_eq!(
            verify(&f, [double(x), int(1)]).completion,
            Completion::Return(Scalar::double(-x))
        );
    }
}

#[test]
fn int_double_and_boolean_variants_do_not_coerce() {
    let (value, stats) = hot(
        "function f(x){return x+0.5}for(var i=0;i<40;i++)f(i);f(0.5);f(true);let calls=0;let o={valueOf(){calls++;return 2.5}};f(o)+calls",
    );
    assert_eq!(value, int(4));
    assert_eq!((stats.compiled, stats.refused, stats.guards), (2, 1, 1));
}

#[test]
fn numeric_joins_and_parallel_loop_transfers() {
    for body in ["let x=a;if(a){x=b}return x", "let x=b;if(a){x=a}return x"] {
        let f = function(body, &[I, D]);
        for i in [0, -2] {
            for d in [-0., f64::NAN, 2.75, f64::INFINITY] {
                verify(&f, [int(i), double(d)]);
            }
        }
    }
    let f = function(
        "let x=0;let y=b;let t=0;let i=0;while(i<a){t=x;x=y;y=t;i++}return x",
        &[I, D],
    );
    for n in [0, 1, 2, 65] {
        for d in [-0., f64::NAN, -3.5] {
            let r = verify(&f, [int(n), double(d)]);
            assert_eq!(
                r.completion,
                Completion::Return(Scalar::double(if n % 2 == 0 { 0. } else { d }))
            );
        }
    }
    let f = function(
        "let x=0;let y=0;let i=0;while(i<a){y=x+1;x=y+b;i++}return y",
        &[I, D],
    );
    let r = verify(&f, [int(65), double(0.25)]);
    assert_eq!(r.completion, Completion::Return(Scalar::double(81.)));
}

#[test]
fn osr_imports_integer_and_fractional_locals_into_widened_loop() {
    for step in [0.25, 0.5, -1.125] {
        let src = format!(
            "function sum(n,b){{var x=0;for(var i=0;i<n;i++)x=x+b;return x}}sum(580,{step})"
        );
        let s = script(&src);
        let mut tier = ftl::FtlTier::new(&s);
        let expected = script(&src).execute_value(16000).unwrap();
        let value = tier.execute_value(16000).unwrap();
        assert_eq!(value, expected);
        assert_eq!(
            (tier.stats().osr_entries, tier.stats().native_returns),
            (1, 1),
            "{:?}, {:?}",
            tier.stats(),
            tier.refusal(0)
        );
    }
}

#[test]
fn exit_after_widening_restores_boxed_loop_state() {
    let body = "var x=0;var y=0;for(var i=0;i<a;i++){x=x+b;y=y+4200000}return x+y";
    let f = function(body, &[I, D]);
    let r = verify(&f, [int(521), double(0.25)]);
    let Completion::Exit(snapshot) = r.completion else {
        panic!()
    };
    assert_eq!(snapshot.argument(1), Some(Scalar::double(0.25)));
    assert!(
        snapshot
            .frame()
            .locals
            .contains(&Some(Scalar::double(128.)))
    );
    let src = format!("function f(a,b){{{body}}} f(521,0.25)");
    let s = script(&src);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(16000).unwrap(),
        script(&src).execute_value(16000).unwrap()
    );
    assert_eq!((tier.stats().osr_entries, tier.stats().exits), (1, 1));
}

#[test]
fn checked_narrowing_retries_before_mutation() {
    for body in ["return a|b", "return a<<b", "return ~a", "return a>>>b"] {
        let f = function(body, &[D, I]);
        for x in [
            -0.,
            0.,
            -3.,
            3.5,
            2147483647.,
            -2147483648.,
            2147483648.,
            -2147483649.,
            f64::NAN,
            f64::INFINITY,
            f64::from_bits(1),
        ] {
            let run = verify(&f, [double(x), int(1)]);
            if jsc_rs::values::try_convert_to_strict_int32(x).is_some() {
                assert!(
                    matches!(run.completion, Completion::Return(_)),
                    "{body} {x}: {run:?}"
                );
            } else {
                let Completion::Exit(s) = run.completion else {
                    panic!("{body} {x}: {run:?}")
                };
                assert_eq!(s.argument(0), Some(Scalar::double(x)));
                assert_eq!(s.site().reason, ftl::Reason::Inexact);
            }
        }
    }
    let f = function("return (a+b)&(a-b)", &[D, D]);
    verify(&f, [double(1.5), double(0.5)]);
    verify(&f, [double(1.25), double(0.75)]);
}

#[test]
fn guarded_conversion_after_osr_restores_current_double() {
    let source = "function f(n,delta){var s=0;for(var i=0;i<n;i++){s=s+delta;if(i>=505)s=s|0}return s}f(530,0.25)";
    let s = script(source);
    let mut tier = ftl::FtlTier::new(&s);
    assert_eq!(
        tier.execute_value(18000).unwrap(),
        script(source).execute_value(18000).unwrap()
    );
    assert_eq!(
        (tier.stats().osr_entries, tier.stats().exits),
        (1, 1),
        "{:?}",
        tier.refusal(0)
    );
    assert_eq!(
        tier.stats().last_exit.unwrap().1.reason,
        ftl::Reason::Inexact
    );
}

#[test]
fn retry_charges_exactly_one_bitwise_operation() {
    use jsc_rs::interpreter::Error;
    let src = "function f(x){var y=x+0.25;return (y|0)+y}f(3.5)";
    let s = script(src);
    let reference = script(src);
    for _ in 0..36 {
        s.execute_value(100).unwrap();
    }
    let mut tier = ftl::FtlTier::new(&s);
    for fuel in 1..=40 {
        match (
            tier.execute_value(fuel),
            reference.execute_interpreted_value(fuel),
        ) {
            (Ok(x), Ok(y)) => assert_eq!(x, y),
            (Err(Error::BudgetExceeded(x)), Err(Error::BudgetExceeded(y))) => {
                assert_eq!(x, y, "fuel {fuel}")
            }
            other => panic!("fuel {fuel}: {other:?}"),
        }
    }
    assert!(tier.stats().budget_exits > 0 && tier.stats().exits > 0);
}

#[test]
fn remainder_keeps_sign_and_scales_extreme_exponents() {
    let f = function("return a%b", &[D, D]);
    for (x, y) in [
        (-4.5, 1.5),
        (-0., -3.75),
        (-9.5, 2.25),
        (7.75, -1.125),
        (1., 0.1),
        (1., f64::INFINITY),
        (f64::MAX, f64::from_bits(1)),
        (f64::from_bits(19), f64::from_bits(3)),
        (f64::MIN_POSITIVE, f64::from_bits(17)),
        (f64::MAX, 0.75),
        (f64::NEG_INFINITY, -0.),
        (f64::NAN, 1.),
        (5., f64::NAN),
    ] {
        let run = verify(&f, [double(x), double(y)]);
        assert_eq!(
            run.completion,
            Completion::Return(Scalar::double(x % y)),
            "{x} % {y}"
        );
        assert_eq!((run.entries, run.backedges), (1, 0));
    }
}

#[test]
fn reject_mixed_boolean_joins_and_preserve_recovered_bits() {
    use ftl::{Input, Plan, Recipe, Recovered};
    for src in [
        "function f(x,y){return x+y}",
        "function f(x,y){let z=x;if(y)z=y;return z}",
        "function f(x,y){return x**y}",
    ] {
        let s = script(src);
        assert!(
            ftl::compile_function(&s, 0, &[D, B], &ACTIVE).is_err(),
            "{src}"
        );
    }
    let f = function("let t=-a;let n=b+1;return t", &[D, I]);
    for x in [0., f64::from_bits(0x7ff8_0000_0000_0123), f64::INFINITY] {
        let Completion::Exit(exit) = verify(&f, [double(x), int(i32::MAX)]).completion else {
            panic!()
        };
        let index = exit
            .saved()
            .iter()
            .position(|slot| slot.is_some_and(|(_, v)| v == Scalar::double(-x)))
            .unwrap();
        let plan = Plan {
            roots: vec![
                Recipe::Scalar(Input::Argument(0)),
                Recipe::Scalar(Input::Local(index)),
            ],
            ..Plan::default()
        };
        let recovered = exit.materialize(&plan).unwrap();
        assert_eq!(
            recovered.roots,
            [
                Recovered::Scalar(Scalar::double(x)),
                Recovered::Scalar(Scalar::double(-x))
            ]
        );
    }
}
