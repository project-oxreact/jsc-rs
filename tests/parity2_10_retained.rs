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
