// SPDX-License-Identifier: BSD-3-Clause
//! Retained scalar admission, exact budget exits and a live slow path.
#![cfg(feature = "baseline-jit")]
use jsc_rs::application::{Context, Error, Primitive};
use jsc_rs::interpreter;

const LOOP: &str = "(function f(x){let s=0;for(let i=0;i<500;i++)s=(s+x+i)|0;return s})";
#[test]
fn retained_loop_uses_one_entry_and_matches_interpreter_budgets() {
    let mut reference = Vec::new();
    for enabled in [false, true] {
        let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
        app.set_scalar_tier(enabled);
        let f = app
            .evaluate(&LOOP.encode_utf16().collect::<Vec<_>>(), 100_000)
            .unwrap();
        let mut outputs = Vec::new();
        for (i, budget) in [20000, 20000, 20000, 20000, 100, 450, 20000, 7000, 20000]
            .into_iter()
            .enumerate()
        {
            if i == 4 {
                app.collect().unwrap();
            }
            let outcome = match app.call(&f, &[Primitive::Number(i as f64)], budget) {
                Ok(h) => Ok(h.value().as_scalar().unwrap().as_number().unwrap()),
                Err(Error::Engine(interpreter::Error::BudgetExceeded(pc))) => Err(pc),
                other => panic!("{other:?}"),
            };
            outputs.push((outcome, app.remaining_instructions()));
        }
        if enabled {
            assert_eq!(outputs, reference);
            let stats = app.scalar_tier_stats();
            assert_eq!(stats.compiled, 1, "{stats:?}");
            assert!(
                stats.returns >= 3 && stats.budget_exits >= 2 && stats.mapped_bytes > 0,
                "{stats:?}"
            );
            app.set_scalar_tier(false);
            assert_eq!(app.scalar_tier_stats(), Default::default());
        } else {
            reference = outputs
        }
    }
}

#[test]
fn effects_and_exceptions_stay_on_the_interpreter_path() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    app.set_scalar_tier(true);
    let src = "let count=0; (function(x){count++; if(x===4)throw count; return count})";
    let f = app
        .evaluate(&src.encode_utf16().collect::<Vec<_>>(), 100_000)
        .unwrap();
    for i in 0..10 {
        let answer = app.call(&f, &[Primitive::Number(i as f64)], 10000);
        let value = if i == 4 {
            let Err(Error::Thrown(h)) = answer else {
                panic!("expected an exception")
            };
            h
        } else {
            answer.unwrap()
        };
        assert_eq!(
            value.value().as_scalar().unwrap().as_number(),
            Some((i + 1) as f64)
        );
    }
    assert!(app.scalar_tier_stats().declined > 0);
    assert_eq!(app.scalar_tier_stats().returns, 0);
}

#[test]
fn fresh_literals_reduce_only_for_proven_own_data_and_exact_integers() {
    for source in [
        "(function(x){let o={q:x};for(let i=0;i<17;i++)o.q+=i;return o.q})",
        "(function(x){let o={q:x};for(let i=1;i<=5;i++)o.q+=i;return o.q})",
        "(function(x){let o={q:x};for(let i=1;6>i;i++)o.q+=i;return o.q})",
        "(function(x){let o={q:x};for(let i=1;5>=i;i++)o.q+=i;return o.q})",
        "(function(x){let a=[3,x],s=0;for(let i=0;i<24;i++)s+=a[i&1];return s})",
    ] {
        let mut expected = Vec::new();
        for tier in [false, true] {
            let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
            app.set_scalar_tier(tier);
            let f = app
                .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 10000)
                .unwrap();
            let mut exact = 10000;
            let mut observed = Vec::new();
            for i in 0..15 {
                let budget = match i {
                    6 => exact - 1,
                    7 => exact,
                    8 => exact + 1,
                    _ => 10000,
                };
                let input = match i {
                    9 => -32768.,
                    10 => 32767.,
                    11 => 32768.,
                    12 => 0.5,
                    13 => -0.,
                    14 => f64::NAN,
                    _ => i as f64,
                };
                let result = match app.call(&f, &[Primitive::Number(input)], budget) {
                    Ok(h) => Ok(h
                        .value()
                        .as_scalar()
                        .unwrap()
                        .as_number()
                        .unwrap()
                        .to_bits()),
                    Err(Error::Engine(interpreter::Error::BudgetExceeded(pc))) => Err(pc),
                    other => panic!("{other:?}"),
                };
                if i == 0 {
                    exact = budget - app.remaining_instructions()
                }
                observed.push((result, app.remaining_instructions()));
            }
            if tier {
                assert_eq!(observed, expected, "{source}");
                let stats = app.scalar_tier_stats();
                assert!(stats.reductions >= 4, "{stats:?}");
                assert!(stats.compile_time > std::time::Duration::ZERO);
            } else {
                expected = observed
            }
        }
    }
}

#[test]
fn host_tail_guards_rebinding_and_charges_once_even_on_throw() {
    let mut expected = Vec::new();
    for tier in [false, true] {
        let calls = std::cell::Cell::new(0);
        let mut app = Context::new(&[("notify", 1)], &[], |_, args| {
            calls.set(calls.get() + 1);
            let x = args[0].as_scalar().unwrap().as_number().unwrap();
            if x < 0. {
                Err(Primitive::Number(x))
            } else {
                Ok(Primitive::Number(x + 3.))
            }
        })
        .unwrap();
        app.set_scalar_tier(tier);
        let f = app
            .evaluate(
                &"(function(v){return notify(v)})"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                10000,
            )
            .unwrap();
        let mut observed = Vec::new();
        for (i, budget) in [100, 100, 100, 100, 100, 100, 100, 11, 12, 13, 14, 15, 100]
            .into_iter()
            .enumerate()
        {
            let x = if i == 6 { -1. } else { i as f64 };
            let response = match app.call(&f, &[Primitive::Number(x)], budget) {
                Ok(h) => format!("ok {}", h.value()),
                Err(Error::Thrown(h)) => format!("throw {}", h.value()),
                Err(Error::Engine(interpreter::Error::BudgetExceeded(pc))) => {
                    format!("budget {pc}")
                }
                other => panic!("{other:?}"),
            };
            observed.push((response, calls.get(), app.remaining_instructions()));
            app.collect().unwrap();
        }
        if tier {
            assert_eq!(expected, observed);
            assert!(app.scalar_tier_stats().host_forwards >= 4);
        } else {
            expected = observed
        }
        let before = calls.get();
        for (source, want) in [
            ("notify=function(v){return v*7}", 14.),
            (
                "let reads=0;Object.defineProperty(globalThis,'notify',{get(){++reads;return v=>v+reads}})",
                3.,
            ),
        ] {
            app.evaluate(&source.encode_utf16().collect::<Vec<_>>(), 10000)
                .unwrap();
            let result = app.call(&f, &[Primitive::Number(2.)], 10000).unwrap();
            assert_eq!(result.value().as_scalar().unwrap().as_number(), Some(want));
            assert_eq!(calls.get(), before);
        }
    }
}
