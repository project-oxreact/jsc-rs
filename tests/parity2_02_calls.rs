// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::application::{Context, Error, Primitive};

#[test]
fn retained_arity_paths_preserve_checkpoint_and_throw_order() {
    let mut log = Vec::new();
    let mut app = Context::new(&[("record", 1)], &[], |_, args| {
        log.push(args[0].as_scalar().unwrap().as_number().unwrap() as i32);
        Ok(Primitive::Undefined)
    })
    .unwrap();
    let source = "(function(a,b,c) { let n=arguments.length; record(n); Promise.resolve().then(()=>record(10+n)); if (n===2) throw b; return (a||0)+(b||0)+(c||0); })";
    let f = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 20_000)
        .unwrap();
    let args = [
        Primitive::Number(1.),
        Primitive::Number(2.),
        Primitive::Number(4.),
    ];
    for n in [0, 1, 2, 3, 1] {
        let result = app.call(&f, &args[..n], 20_000);
        if n == 2 {
            let Err(Error::Thrown(handle)) = result else {
                panic!("missing throw")
            };
            assert_eq!(handle.value().as_scalar().unwrap().as_number(), Some(2.));
        } else {
            assert_eq!(
                result.unwrap().value().as_scalar().unwrap().as_number(),
                Some(((1 << n) - 1) as f64)
            );
        }
        app.collect().unwrap();
    }
    drop(app);
    assert_eq!(log, [0, 10, 1, 11, 2, 12, 3, 13, 1, 11]);
}

#[test]
fn cloned_scalar_and_closure_handles_survive_collection() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let source = "(function(label, n, flag) { 'use strict'; if (this !== undefined || arguments.length !== 3 || !flag) throw 'receiver'; return function(x){ if(x===null) throw n; return x===undefined ? label : n+x } })";
    let make = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 20_000)
        .unwrap();
    let args = [
        Primitive::Text("a\0λ".into()),
        Primitive::Number(40.),
        Primitive::Boolean(true),
    ];
    let first = app.call(&make, &args, 20_000).unwrap();
    let callback = first.clone();
    drop(first);
    drop(make);
    drop(args);
    app.collect().unwrap();
    let value = app
        .call(&callback, &[Primitive::Number(2.)], 20_000)
        .unwrap();
    let copy = value.clone();
    drop(value);
    let Err(Error::Thrown(thrown)) = app.call(&callback, &[Primitive::Null], 20_000) else {
        panic!("expected captured number")
    };
    app.collect().unwrap();
    assert_eq!(copy.value().as_scalar().unwrap().as_number(), Some(42.));
    assert_eq!(thrown.value().as_scalar().unwrap().as_number(), Some(40.));
    assert_eq!(
        app.call(&callback, &[], 20_000)
            .unwrap()
            .value()
            .to_string(),
        "a\0λ"
    );
    let mut other = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    assert!(matches!(
        other.call(&copy, &[], 20_000),
        Err(Error::ForeignHandle)
    ));
    #[cfg(feature = "baseline-jit")]
    assert_eq!(app.scalar_tier_stats(), Default::default());
}

#[test]
fn retained_scalar_results_and_throws_are_isolated_from_later_calls() {
    let mut calls = 0;
    let mut app = Context::new(&[("next", 0)], &[], |_, _| {
        calls += 1;
        match calls {
            1 => Ok(Primitive::Number(-0.0)),
            2 => Err(Primitive::Number(42.)),
            3 => Ok(Primitive::Boolean(false)),
            4 => Ok(Primitive::Number(f64::NAN)),
            _ => Ok(Primitive::Number(calls as f64)),
        }
    })
    .unwrap();
    let callback = app
        .evaluate(&"(() => next())".encode_utf16().collect::<Vec<_>>(), 1000)
        .unwrap();
    let first = app.call(&callback, &[], 1000).unwrap();
    let saved = first.clone();
    drop(first);
    let Err(Error::Thrown(thrown)) = app.call(&callback, &[], 1000) else {
        panic!("missing host throw")
    };
    assert_eq!(
        app.call(&callback, &[], 1000).unwrap().value().to_string(),
        "false"
    );
    let nan = app.call(&callback, &[], 1000).unwrap();
    assert!(
        nan.value()
            .as_scalar()
            .unwrap()
            .as_number()
            .unwrap()
            .is_nan()
    );
    drop(nan);
    app.collect().unwrap();
    for expected in 5..=8 {
        let result = app.call(&callback, &[], 1000).unwrap();
        assert_eq!(
            result.value().as_scalar().unwrap().as_number(),
            Some(f64::from(expected))
        );
    }
    drop(app);
    assert_eq!(calls, 8);
    let zero = saved.value().as_scalar().unwrap().as_number().unwrap();
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(thrown.value().as_scalar().unwrap().as_number(), Some(42.));
}

#[test]
fn warm_calls_charge_the_full_budget_across_the_inline_argument_boundary() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let source = "(function f(a,b,c){return 1})";
    let callback = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 1000)
        .unwrap();
    let args = [
        Primitive::Null,
        Primitive::Boolean(true),
        Primitive::Number(3.),
        Primitive::Undefined,
    ];
    for count in [0, 1, 2, 3, 4, 3, 0] {
        let budget = 10 + 2 * count;
        let args = &args[..count];
        assert!(matches!(
            app.call(&callback, args, budget - 1),
            Err(Error::Engine(jsc_rs::interpreter::Error::BudgetExceeded(_)))
        ));
        let result = app.call(&callback, args, budget).unwrap();
        assert_eq!(app.remaining_instructions(), 0);
        assert_eq!(result.value().as_scalar().unwrap().as_number(), Some(1.));
    }
}

#[test]
fn recursive_throws_charge_host_dispatch_and_unwind_once() {
    let seen = std::cell::Cell::new(None);
    let mut app = Context::new(&[("fail", 1)], &[], |_, args| {
        let value = args[0].as_scalar().unwrap().as_number().unwrap();
        assert_eq!(seen.replace(Some(value)), None, "replayed host effect");
        Err(Primitive::Number(value + 40.))
    })
    .unwrap();
    let source = r#"(function run(a, b, c) {
        "use strict";
        const n = arguments.length;
        function descend(k) {
            if (!k) return fail(n + (a || 0) + (b || 0) + (c || 0));
            try { return descend(k - 1); }
            catch (e) { throw e + 1; }
        }
        try { return descend(2); }
        catch (e) { if (n % 2) throw e; return e; }
    })"#;
    let run = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 5000)
        .unwrap();
    let args = [
        Primitive::Number(1.),
        Primitive::Number(2.),
        Primitive::Number(3.),
    ];
    // Interpreter thresholds for the first observable effect and completion.
    let boundaries = [(53, 61, 0.), (55, 63, 2.), (57, 65, 5.), (59, 67, 9.)];
    let mut saved = Vec::new();
    for (n, (dispatch, done, input)) in boundaries.into_iter().enumerate() {
        for budget in [dispatch - 1, dispatch, done - 1, done, done + 1] {
            let result = app.call(&run, &args[..n], budget);
            assert_eq!(seen.take(), (budget >= dispatch).then_some(input));
            assert_eq!(app.remaining_instructions(), budget.saturating_sub(done));
            if budget < done {
                assert!(matches!(
                    result,
                    Err(Error::Engine(jsc_rs::interpreter::Error::BudgetExceeded(_)))
                ));
            } else {
                let handle = match result {
                    Ok(value) if n % 2 == 0 => value,
                    Err(Error::Thrown(value)) if n % 2 == 1 => value,
                    other => panic!("arity {n}, budget {budget}: {other:?}"),
                };
                assert_eq!(
                    handle.value().as_scalar().unwrap().as_number(),
                    Some(input + 42.)
                );
                if budget == done {
                    saved.push(handle);
                }
            }
            app.collect().unwrap();
        }
    }
    for (handle, expected) in saved.iter().zip([42., 44., 47., 51.]) {
        assert_eq!(
            handle.value().as_scalar().unwrap().as_number(),
            Some(expected)
        );
    }
}

#[test]
fn rejection_notifications_keep_distinct_promises_and_captured_reasons_alive() {
    use jsc_rs::jobs::RejectionOperation::{Handle, Reject};
    use jsc_rs::modules::RejectionKind::{Tracker, Unhandled};

    let mut app = Context::with_checkpoints(&[], &[], |_, _| unreachable!()).unwrap();
    app.set_rejection_tracking(true).unwrap();
    let source = r#"(function reject(x, handled) {
        const p = Promise.reject(() => ++x);
        if (handled) p.catch(() => {});
        return p;
    })"#;
    let reject = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 5000)
        .unwrap();
    let promises = [(10., true), (20., false)].map(|(x, handled)| {
        let args = [Primitive::Number(x), Primitive::Boolean(handled)];
        let promise = app.call(&reject, &args, 5000).unwrap();
        assert_eq!(app.checkpoint(1, 5000).unwrap(), usize::from(handled));
        promise
    });
    let events = app.take_rejection_events();
    assert_eq!(
        events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Tracker(Reject), Tracker(Handle), Tracker(Reject), Unhandled]
    );
    assert_ne!(promises[0].value(), promises[1].value());
    let (pairs, _) = events.as_chunks::<2>();
    for ([first, second], promise) in pairs.iter().zip(promises) {
        assert_eq!(first.promise.value(), promise.value());
        assert_eq!(second.promise.value(), promise.value());
        assert_eq!(first.reason.value(), second.reason.value());
    }
    // Keep only one reason from each pair across collection.
    let reasons = [events[1].reason.clone(), events[2].reason.clone()];
    drop(events);
    drop(reject);
    app.collect().unwrap();
    for (reason, expected) in reasons.iter().zip([11., 21.]) {
        let value = app.call(reason, &[], 5000).unwrap();
        assert_eq!(
            value.value().as_scalar().unwrap().as_number(),
            Some(expected)
        );
        app.collect().unwrap();
    }
}

#[test]
fn host_exception_rejects_a_reaction_but_escapes_a_queued_callback() {
    use jsc_rs::jobs::RejectionOperation::Reject;
    use jsc_rs::modules::RejectionKind::{Tracker, Unhandled};

    let mut effects = Vec::new();
    let mut app = Context::with_checkpoints(&[("fail", 1)], &[], |_, args| {
        let n = args[0].as_scalar().unwrap().as_number().unwrap();
        effects.push(n);
        Err(Primitive::Number(n + 1.))
    })
    .unwrap();
    app.set_rejection_tracking(true).unwrap();
    let source = r#"(() => {
        const p = Promise.resolve(40).then(fail);
        queueMicrotask(() => fail(50));
        queueMicrotask(() => {});
        return p;
    })"#;
    let run = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 5000)
        .unwrap();
    let promise = app.call(&run, &[], 5000).unwrap();
    assert_eq!(app.checkpoint(1, 5000).unwrap(), 1);
    let rejected = app.take_rejection_events();
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].kind, Tracker(Reject));
    assert_eq!(rejected[0].promise.value(), promise.value());
    let Err(Error::Thrown(thrown)) = app.checkpoint(2, 5000) else {
        panic!("expected queued exception")
    };
    assert_eq!(app.pending_microtasks(), 1);
    assert!(app.take_rejection_events().is_empty());
    app.collect().unwrap();
    assert_eq!(app.checkpoint(1, 5000).unwrap(), 1);
    let reports = app.take_rejection_events();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].kind, Unhandled);
    assert_eq!(reports[0].promise.value(), promise.value());
    assert_eq!(reports[0].reason.value(), rejected[0].reason.value());
    app.collect().unwrap();
    drop(app);
    assert_eq!(effects, [40., 50.]);
    assert_eq!(thrown.value().as_scalar().unwrap().as_number(), Some(51.));
    assert_eq!(
        reports[0].reason.value().as_scalar().unwrap().as_number(),
        Some(41.)
    );
}
