// SPDX-License-Identifier: BSD-3-Clause
//! A script calling an embedder's function stops at the call, and the
//! embedder answers while nothing of the interpreter is borrowed. Requests
//! made during the answer run on top of the waiting frames.

use super::*;
use crate::interpreter::{PersistentOutcome as Outcome, PersistentStep as Step};

const BUDGET: usize = 1_000_000;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn string(value: &RuntimeValue) -> String {
    match value {
        RuntimeValue::String(s) => String::from_utf16_lossy(s),
        RuntimeValue::Scalar(word) => word
            .as_number()
            .map_or_else(|| format!("{word:?}"), |n| format!("{n}")),
        other => format!("{other:?}"),
    }
}

/// What a script did: its string result or the string of what it threw.
fn text(outcome: Outcome) -> String {
    match outcome {
        Outcome::Value(value) => string(&value),
        Outcome::Thrown(value) => format!("threw {}", string(&value)),
    }
}

type Handler<'a> =
    &'a mut dyn FnMut(&mut Persistent, HostCall) -> std::result::Result<RuntimeValue, RuntimeValue>;

/// Answer host calls with `handler` until the request ends. The handler
/// receives the session, so it may start requests of its own.
fn drive(
    session: &mut Persistent,
    mut step: Step,
    handler: Handler<'_>,
) -> std::result::Result<Outcome, interpreter::Error> {
    loop {
        match step {
            Step::Done(outcome) => return Ok(outcome),
            Step::Host(call) => {
                let answer = handler(session, call);
                step = session.resume(answer)?;
            }
        }
    }
}

fn eval(
    session: &mut Persistent,
    source: &str,
    handler: Handler<'_>,
) -> std::result::Result<Outcome, interpreter::Error> {
    let step = session.begin(&units(source), BUDGET)?;
    drive(session, step, handler)
}

fn with_functions() -> Persistent {
    let session = Persistent::new().expect("session");
    for (id, name) in [(1u32, "host"), (2, "other"), (3, "maker")] {
        let function = session
            .embedded_function(id, &units(name), 1.0, id == 3)
            .unwrap();
        session.define_global(&units(name), &function).unwrap();
    }
    session
}

fn number(n: f64) -> RuntimeValue {
    RuntimeValue::Scalar(Word::from_number_purified(n))
}

#[test]
fn a_call_returns_the_answer_and_keeps_argument_and_receiver_identity() {
    let mut s = with_functions();
    let mut seen = Vec::new();
    let outcome = eval(
        &mut s,
        "var o = {}; var a = [1]; globalThis.r = host.call(o, a, 'x', 3); \
         String(r === a) + String(typeof host) + host.name + host.length",
        &mut |_, call| {
            assert_eq!(call.id, 1);
            assert!(!call.construct);
            seen.push((call.receiver.clone(), call.args.clone()));
            // The same object comes back as the answer.
            Ok(call.args[0].clone())
        },
    )
    .unwrap();
    assert_eq!(text(outcome), "truefunctionhost1");
    let (receiver, args) = &seen[0];
    assert!(matches!(receiver, RuntimeValue::Object(_)));
    assert_eq!(args.len(), 3);
    assert_eq!(string(&args[1]), "x");
    // The receiver and the first argument are the script's own objects.
    let outcome = eval(
        &mut s,
        "String(Object.getPrototypeOf(o) === Object.prototype)",
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    assert_eq!(text(outcome), "true");
}

#[test]
fn a_thrown_answer_is_the_scripts_exception_at_the_call() {
    let mut s = with_functions();
    let outcome = eval(
        &mut s,
        "var log = ''; try { host(1); log += 'no'; } catch (e) { log += 'caught ' + e; } \
         try { host(2); } finally { log += '/finally'; } log",
        &mut |_, call| {
            Err(RuntimeValue::text(&format!(
                "boom{}",
                string(&call.args[0])
            )))
        },
    )
    .unwrap();
    // The second throw is uncaught, so the request ends with it.
    assert_eq!(text(outcome), "threw boom2");
    let outcome = eval(&mut s, "log", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "caught boom1/finally");
}

#[test]
fn callbacks_from_builtins_jobs_and_accessors_reach_the_embedder() {
    let mut s = with_functions();
    let mut calls = Vec::new();
    let outcome = eval(
        &mut s,
        "var out = []; \
         out.push([1, 2].map(host).join()); \
         out.push(String(Reflect.apply(host, 'r', [7]))); \
         out.push(String(host.call('c', 8))); \
         out.push(String(host.apply('a', [9]))); \
         out.push(String(host.bind(null, 10)(11))); \
         var o = {}; Object.defineProperty(o, 'g', { get: host }); \
         Object.defineProperty(o, 's', { set: other }); \
         out.push(String(o.g)); o.s = 12; \
         Promise.resolve(13).then(host).then(v => out.push('then' + v)); \
         out.join()",
        &mut |_, call| {
            calls.push((
                call.id,
                string(&call.args.first().cloned().unwrap_or(Word::UNDEFINED.into())),
            ));
            Ok(number(calls.len() as f64))
        },
    )
    .unwrap();
    assert_eq!(text(outcome), "1,2,3,4,5,6,7");
    // The microtask checkpoint ran after the script returned.
    let outcome = eval(&mut s, "out.join()", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "1,2,3,4,5,6,7,then9");
    let ids: Vec<_> = calls.iter().map(|c| c.0).collect();
    // map x2, apply, call, apply, bind, getter, setter, then-callback.
    assert_eq!(ids, [1, 1, 1, 1, 1, 1, 1, 2, 1]);
}

#[test]
fn a_request_made_during_a_call_runs_on_top_of_the_waiting_frames() {
    let mut s = with_functions();
    let mut depth = 0;
    let outcome = eval(
        &mut s,
        "var trail = 'a'; function f() { trail += 'f'; return host(1) } \
         var v = f(); trail += 'b' + v; trail",
        &mut |session, call| {
            depth += 1;
            assert!(session.is_suspended());
            // The waiting frames and their locals stay visible and intact.
            let step = session
                .begin(&units("trail += 'n'; var inner = 'i'; trail"), BUDGET)
                .unwrap();
            let Step::Done(Outcome::Value(value)) = step else {
                panic!("nested request did not finish")
            };
            assert_eq!(string(&value), "afn");
            assert_eq!(string(&call.args[0]), "1");
            Ok(RuntimeValue::text("answer"))
        },
    )
    .unwrap();
    assert_eq!(depth, 1);
    assert_eq!(text(outcome), "afnbanswer");
    assert!(!s.is_suspended());
    let outcome = eval(&mut s, "inner", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "i");
}

#[test]
fn a_nested_request_can_wait_on_a_call_and_throw() {
    let mut s = with_functions();
    let mut calls = 0;
    let outcome = eval(
        &mut s,
        "var seen = ''; try { host('outer') } catch (e) { seen = 'outer caught ' + e } seen",
        &mut |session, call| {
            calls += 1;
            if string(&call.args[0]) == "outer" {
                // A nested request that calls again and ends with a throw.
                let step = session
                    .begin(&units("other('inner'); throw 'nested failure'"), BUDGET)
                    .unwrap();
                let outcome = drive(session, step, &mut |_, call| {
                    calls += 1;
                    assert_eq!(call.id, 2);
                    Ok(call.args[0].clone())
                })
                .unwrap();
                Err(RuntimeValue::text(&text(outcome)))
            } else {
                unreachable!()
            }
        },
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(text(outcome), "outer caught threw nested failure");
}

#[test]
fn a_function_value_is_called_as_a_request() {
    let mut s = with_functions();
    eval(
        &mut s,
        "var counter = 0; function bump(a, b) { counter += 1; return this.tag + a + b } \
         var thing = { tag: 't', bump }; function boom() { counter += 1; throw 'bang' }",
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    let function = eval(&mut s, "bump", &mut |_, _| unreachable!()).unwrap();
    let thing = eval(&mut s, "thing", &mut |_, _| unreachable!()).unwrap();
    let (Outcome::Value(function), Outcome::Value(thing)) = (function, thing) else {
        panic!()
    };
    let step = s
        .call(function.clone(), thing, &[number(1.0), number(2.0)], BUDGET)
        .unwrap();
    let outcome = drive(&mut s, step, &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "t12");
    // A throw is the request's result and leaves the session usable.
    let Outcome::Value(boom) = eval(&mut s, "boom", &mut |_, _| unreachable!()).unwrap() else {
        panic!()
    };
    let step = s
        .call(boom, RuntimeValue::Scalar(Word::NULL), &[], BUDGET)
        .unwrap();
    let outcome = drive(&mut s, step, &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "threw bang");
    let outcome = eval(&mut s, "String(counter)", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "2");
}

#[test]
fn an_engine_error_in_a_nested_request_ends_the_outer_one_too() {
    let mut s = with_functions();
    let result = eval(
        &mut s,
        "var survivor = 'kept'; host(1); survivor = 'unreachable'",
        &mut |session, _| {
            // The shared budget runs out inside the nested request.
            let step = session.begin(&units("for (;;) {}"), BUDGET);
            let error = step.unwrap_err();
            assert!(matches!(error, interpreter::Error::BudgetExceeded(_)));
            Ok(RuntimeValue::text("ignored"))
        },
    );
    assert!(matches!(result, Err(interpreter::Error::BudgetExceeded(_))));
    assert!(!s.is_suspended());
    // The realm survives with the bindings made so far, and runs again.
    let outcome = eval(&mut s, "survivor", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text(outcome), "kept");
}

#[test]
fn waiting_calls_are_bounded() {
    let mut s = with_functions();
    let mut deepest = 0;
    fn nest(session: &mut Persistent, deepest: &mut usize, level: usize) -> String {
        *deepest = (*deepest).max(level);
        match session.begin(&units("host(1)"), BUDGET) {
            Ok(Step::Host(_)) => {
                let inner = nest(session, deepest, level + 1);
                // Answer the call that this level left waiting.
                match session.resume(Ok(RuntimeValue::text(&inner))) {
                    Ok(Step::Done(outcome)) => text(outcome),
                    other => format!("{other:?}"),
                }
            }
            Err(interpreter::Error::StackOverflow) => "limit".to_string(),
            other => format!("{other:?}"),
        }
    }
    let text = nest(&mut s, &mut deepest, 0);
    assert!(text.contains("limit"), "{text}");
    assert!((60..=70).contains(&deepest), "deepest {deepest}");
    // Unwound completely, so the session still evaluates.
    let outcome = eval(&mut s, "'ok'", &mut |_, _| unreachable!()).unwrap();
    assert_eq!(text_of(outcome), "ok");
}

fn text_of(outcome: Outcome) -> String {
    text(outcome)
}

#[test]
fn constructing_requires_the_constructor_flag() {
    let mut s = with_functions();
    let outcome = eval(
        &mut s,
        "var r = ''; try { new host(); } catch (e) { r = e.constructor.name } r",
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    assert_eq!(text(outcome), "TypeError");
    let mut seen = None;
    let outcome = eval(&mut s, "new maker(4); 'done'", &mut |_, call| {
        seen = Some((call.id, call.construct));
        Ok(RuntimeValue::text("ignored"))
    })
    .unwrap();
    assert_eq!(text(outcome), "done");
    assert_eq!(seen, Some((3, true)));
}

// Typed host functions in a persistent session: a call that satisfies the
// signature never stops the loop, and any other reaches the embedder with
// the same identity, answers and exceptions as an untyped function.
mod typed {
    use super::*;
    use crate::dfg::SpeculatedType;
    use crate::domjit::{
        Call, ClassId, Effect, HeapRange, HostFunction, Receiver, Signature, spec,
    };

    fn int32() -> crate::dfg::SpeculatedType {
        spec::of(SpeculatedType::INT32_ONLY)
    }

    fn twice(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
        let n = call.arguments[0]
            .as_scalar()
            .and_then(|w| w.as_i32())
            .ok_or_else(|| RuntimeValue::text("not an int"))?;
        Ok(RuntimeValue::Scalar(Word::from_i32(n.wrapping_mul(2))))
    }

    fn fail(_: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
        Err(RuntimeValue::text("typed boom"))
    }

    fn own_marker(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
        // A method of a class: the receiver is a tagged object.
        assert!(matches!(call.receiver, RuntimeValue::Object(_)));
        Ok(RuntimeValue::Scalar(Word::from_i32(42)))
    }

    fn host(
        name: &str,
        receiver: Receiver,
        args: &[SpeculatedType],
        fast: crate::domjit::DirectFunction,
    ) -> HostFunction {
        HostFunction {
            name: name.to_owned(),
            length: args.len() as u32,
            signature: Signature::new(
                receiver,
                args,
                int32(),
                Effect::for_read(HeapRange::new(0, 4).unwrap()),
            )
            .unwrap(),
            fast,
            slow: None,
            scalar: None,
            revocation: None,
        }
    }

    fn session() -> Persistent {
        let s = Persistent::new().expect("session");
        for (id, f) in [
            (10u32, host("twice", Receiver::Any, &[int32()], twice)),
            (11, host("fail", Receiver::Any, &[], fail)),
            (
                12,
                host("marker", Receiver::Class(ClassId(5)), &[], own_marker),
            ),
        ] {
            let function = s.typed_function(id, &f, true).unwrap();
            s.define_global(&units(&f.name), &function).unwrap();
        }
        s
    }

    #[test]
    fn a_satisfied_signature_never_stops_the_loop() {
        let mut s = session();
        let outcome = eval(
            &mut s,
            "let total = 0; for (let i = 0; i < 50; i++) total += twice(i); total",
            &mut |_, _| unreachable!("a typed call stopped the loop"),
        )
        .unwrap();
        assert_eq!(text(outcome), "2450");
        assert_eq!(s.direct_stats().direct, 50);
    }

    #[test]
    fn a_failed_guard_reaches_the_embedder_with_the_same_values() {
        let mut s = session();
        let mut seen = None;
        let outcome = eval(
            &mut s,
            "var o = { k: 1 }; String(twice.call(o, 'x') === o)",
            &mut |_, call| {
                assert_eq!(call.id, 10);
                seen = Some((call.receiver.clone(), call.args.clone()));
                Ok(call.receiver.clone())
            },
        )
        .unwrap();
        assert_eq!(text(outcome), "true");
        let (receiver, args) = seen.unwrap();
        assert!(matches!(receiver, RuntimeValue::Object(_)));
        assert_eq!(string(&args[0]), "x");
        let stats = s.direct_stats();
        assert_eq!(
            (stats.direct, stats.argument_exits, stats.generic),
            (0, 1, 1)
        );
    }

    #[test]
    fn a_thrown_value_unwinds_through_the_script_frames() {
        let mut s = session();
        let outcome = eval(
            &mut s,
            "function f() { try { fail() } finally { globalThis.ran = 1 } } \
             try { f(); 'no' } catch (e) { e + String(ran) }",
            &mut |_, _| unreachable!(),
        )
        .unwrap();
        assert_eq!(text(outcome), "typed boom1");
        assert_eq!(s.direct_stats().thrown, 1);
        // The session still works.
        let outcome = eval(&mut s, "twice(4)", &mut |_, _| unreachable!()).unwrap();
        assert_eq!(text(outcome), "8");
    }

    #[test]
    fn a_class_receiver_guard_checks_the_tag() {
        let mut s = session();
        let make = |s: &mut Persistent| {
            let outcome = eval(
                s,
                "globalThis.tagged = {}; tagged",
                &mut |_, _| unreachable!(),
            )
            .unwrap();
            let Outcome::Value(value) = outcome else {
                panic!("expected a value");
            };
            value
        };
        let tagged = make(&mut s);
        s.set_host_class(&tagged, ClassId(5)).unwrap();
        let outcome = eval(
            &mut s,
            "globalThis.other = {}; globalThis.m = marker; String(m.call(tagged))",
            &mut |_, _| unreachable!(),
        )
        .unwrap();
        assert_eq!(text(outcome), "42");
        assert_eq!(s.direct_stats().direct, 1);
        // An untagged object, a primitive and a missing receiver all leave.
        let mut exits = 0;
        let outcome = eval(
            &mut s,
            "[m.call(other), m.call(1), m()].join()",
            &mut |_, call| {
                exits += 1;
                assert_eq!(call.id, 12);
                Ok(RuntimeValue::Scalar(Word::from_i32(-1)))
            },
        )
        .unwrap();
        assert_eq!(text(outcome), "-1,-1,-1");
        assert_eq!(exits, 3);
        assert_eq!(s.direct_stats().receiver_exits, 3);
    }

    #[test]
    fn a_reentrant_embedder_call_runs_next_to_direct_calls() {
        let mut s = session();
        let outcome = eval(
            &mut s,
            "twice(1) + twice.call(null, 'x') + twice(2)",
            &mut |session, call| {
                assert!(session.is_suspended());
                // The embedder evaluates script that itself calls typed functions.
                let step = session
                    .begin(&units("twice(20) + twice(1)"), BUDGET)
                    .unwrap();
                let Step::Done(Outcome::Value(inner)) = step else {
                    panic!("a nested typed request waited for the embedder");
                };
                assert_eq!(call.id, 10);
                Ok(inner)
            },
        )
        .unwrap();
        // 2 + 42 + 4: the answer to the stopped call is the nested result.
        assert_eq!(text(outcome), "48");
    }
}

#[test]
#[cfg(feature = "baseline-jit")]
fn a_forwarded_host_can_reenter_collect_and_throw_without_replay() {
    let mut s = with_functions();
    let Outcome::Value(f) = eval(
        &mut s,
        "(function(v){return host(v)})",
        &mut |_, _| unreachable!(),
    )
    .unwrap() else {
        panic!()
    };
    for n in 0..12 {
        let input = number(n as f64);
        let step = s
            .call(
                f.clone(),
                Word::UNDEFINED.into(),
                std::slice::from_ref(&input),
                BUDGET,
            )
            .unwrap();
        let mut count = 0;
        let outcome = drive(&mut s, step, &mut |s, call| {
            count += 1;
            assert_eq!(call.id, 1);
            assert_eq!(call.args, [input.clone()]);
            if n >= 5 {
                if n % 2 == 0 {
                    s.collect(std::slice::from_ref(&f)).unwrap();
                }
                let answer = eval(s, "other(7)+1", &mut |_, inner| {
                    assert_eq!(inner.id, 2);
                    Ok(inner.args[0].clone())
                })
                .unwrap();
                assert_eq!(text(answer), "8");
            }
            if n % 3 == 0 {
                Err(input.clone())
            } else {
                Ok(input.clone())
            }
        })
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            text(outcome),
            if n % 3 == 0 {
                format!("threw {n}")
            } else {
                n.to_string()
            }
        );
    }
    assert!(s.inner.scalar_tier_stats().host_forwards >= 6);
}
