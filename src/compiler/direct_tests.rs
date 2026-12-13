// SPDX-License-Identifier: BSD-3-Clause
//! Typed host functions in a one-shot run: calls that satisfy the signature
//! run in place, and every other call keeps the exceptions, forwarding and
//! budget of an ordinary call.

use super::*;
use crate::dfg::SpeculatedType;
use crate::domjit::{Call, Effect, HeapRange, HostFunction, Receiver, Signature, spec};

const BUDGET: usize = 1_000_000;

fn int32() -> SpeculatedType {
    spec::of(SpeculatedType::INT32_ONLY)
}

fn number() -> SpeculatedType {
    spec::of(SpeculatedType::BYTECODE_NUMBER)
}

fn sum(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    let [a, b] = call.arguments else {
        return Err(RuntimeValue::text("arity"));
    };
    let (Some(a), Some(b)) = (
        a.as_scalar().and_then(|w| w.as_i32()),
        b.as_scalar().and_then(|w| w.as_i32()),
    ) else {
        return Err(RuntimeValue::text("types"));
    };
    Ok(RuntimeValue::Scalar(
        crate::values::ValueBits::from_number_purified(f64::from(a) + f64::from(b)),
    ))
}

/// The checked entry point: adds any two numbers.
fn checked_sum(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    let number = |v: &RuntimeValue| v.as_scalar().and_then(|w| w.as_number());
    match call.arguments {
        [a, b, ..] => match (number(a), number(b)) {
            (Some(a), Some(b)) => Ok(RuntimeValue::Scalar(
                crate::values::ValueBits::from_number_purified(a + b),
            )),
            _ => Err(RuntimeValue::text("not numbers")),
        },
        _ => Err(RuntimeValue::text("arity")),
    }
}

fn bump(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    let n = call.arguments[0]
        .as_scalar()
        .and_then(|w| w.as_i32())
        .unwrap_or(0);
    Ok(RuntimeValue::Scalar(crate::values::ValueBits::from_i32(
        n + 1,
    )))
}

fn explode(_: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    Err(RuntimeValue::text("boom"))
}

fn label(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    let n = call.arguments[0]
        .as_scalar()
        .and_then(|w| w.as_i32())
        .unwrap_or(0);
    Ok(RuntimeValue::text(&format!("n{n}")))
}

fn lies(_: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    Ok(RuntimeValue::text("not a number"))
}

fn scalar_sum(
    words: &[crate::values::ValueBits],
) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    let n = |word: &crate::values::ValueBits| {
        word.as_i32()
            .ok_or_else(|| RuntimeValue::text("scalar arity"))
    };
    let [a, b] = words else {
        return Err(RuntimeValue::text("scalar arity"));
    };
    Ok(crate::values::ValueBits::from_number_purified(
        f64::from(n(a)?) + f64::from(n(b)?),
    ))
}

fn scalar_fraction(
    _: &[crate::values::ValueBits],
) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    // Declared to return an int32: a fraction is outside the signature.
    Ok(crate::values::ValueBits::from_number_purified(0.5))
}

fn scalar_boom(
    _: &[crate::values::ValueBits],
) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    Err(RuntimeValue::text("scalar boom"))
}

fn pure() -> Effect {
    Effect::for_pure()
}

fn function(
    name: &str,
    args: &[SpeculatedType],
    result: SpeculatedType,
    effect: Effect,
    fast: crate::domjit::DirectFunction,
) -> HostFunction {
    HostFunction {
        name: name.to_owned(),
        length: u32::try_from(args.len()).unwrap(),
        signature: Signature::new(Receiver::Any, args, result, effect).unwrap(),
        fast,
        slow: None,
        scalar: None,
        revocation: None,
    }
}

fn host_functions() -> Vec<HostFunction> {
    let mut add = function("add", &[int32(), int32()], number(), pure(), sum);
    add.slow = Some(checked_sum);
    let mut sadd = function("sadd", &[int32(), int32()], number(), pure(), sum);
    sadd.scalar = Some(scalar_sum);
    sadd.slow = Some(checked_sum);
    let mut sfraction = function("sfraction", &[], int32(), pure(), lies);
    sfraction.scalar = Some(scalar_fraction);
    let mut sboom = function("sboom", &[], int32(), pure(), explode);
    sboom.scalar = Some(scalar_boom);
    // A string result is not scalar, so the scalar entry point is ignored.
    let mut slabel = function(
        "slabel",
        &[int32()],
        spec::of(SpeculatedType::STRING),
        pure(),
        label,
    );
    slabel.scalar = Some(scalar_fraction);
    vec![
        add,
        sadd,
        sfraction,
        sboom,
        slabel,
        function("strictAdd", &[int32(), int32()], number(), pure(), sum),
        function("explode", &[], int32(), pure(), explode),
        function(
            "label",
            &[int32()],
            spec::of(SpeculatedType::STRING),
            pure(),
            label,
        ),
        function("lies", &[], int32(), pure(), lies),
        function("opaque", &[], int32(), Effect::default(), sum),
        function(
            "record",
            &[int32()],
            int32(),
            Effect::for_write(HeapRange::new(0, 1).unwrap()),
            bump,
        ),
    ]
}

/// The compiler resolves a bare name only if the script declares it, so a
/// script takes its host functions from the global object first.
fn prelude() -> String {
    host_functions()
        .iter()
        .map(|f| format!("const {0} = globalThis.{0};", f.name))
        .collect::<Vec<_>>()
        .join(" ")
}

fn run(source: &str) -> std::result::Result<HostRun, interpreter::Error> {
    let source = format!("{} {source}", prelude());
    let text: Vec<u16> = source.encode_utf16().collect();
    let script = compile(&text).unwrap();
    script.execute_with_host_functions(BUDGET, &host_functions(), |_| Ok(()))
}

fn answer(source: &str) -> (String, crate::domjit::DirectStats) {
    let run = run(source).unwrap();
    let text = match &run.value {
        RuntimeValue::String(s) => String::from_utf16_lossy(s),
        RuntimeValue::Scalar(w) => match (w.as_bool(), w.as_number()) {
            (Some(b), _) => format!("{b}"),
            (None, Some(n)) => format!("{n}"),
            _ => format!("{w:?}"),
        },
        other => format!("{other:?}"),
    };
    (text, run.stats)
}

#[test]
fn a_call_that_satisfies_the_signature_runs_in_place() {
    let (value, stats) = answer("add(2, 3)");
    assert_eq!(value, "5");
    assert_eq!((stats.direct, stats.slow, stats.generic), (1, 0, 0));
    let (value, stats) = answer("let s = 0; for (let i = 0; i < 100; i++) s = add(s, i); s");
    assert_eq!(value, "4950");
    assert_eq!(stats.direct, 100);
}

#[test]
fn a_function_has_the_properties_of_a_host_function() {
    let (value, _) =
        answer("typeof add + ' ' + add.name + ' ' + add.length + ' ' + typeof add.call");
    assert_eq!(value, "function add 2 function");
    let (value, _) = answer(
        "let d = Object.getOwnPropertyDescriptor(globalThis, 'add'); [d.writable, d.enumerable, d.configurable].join()",
    );
    assert_eq!(value, "true,false,true");
    let (value, _) = answer("Object.keys(globalThis).includes('add') ? 'listed' : 'hidden'");
    assert_eq!(value, "hidden");
}

#[test]
fn a_failed_guard_takes_the_checked_entry_or_throws() {
    // The checked entry point adds any numbers.
    let (value, stats) = answer("add(1.5, 2)");
    assert_eq!(value, "3.5");
    assert_eq!((stats.direct, stats.slow, stats.argument_exits), (0, 1, 1));
    let (value, stats) = answer("try { add(1) } catch (e) { e }");
    assert_eq!(value, "arity", "the checked entry point sees one argument");
    assert_eq!(stats.arity_exits, 1);
    // No checked entry point: a TypeError, catchable like any other.
    let (value, stats) = answer("try { strictAdd('1', 2) } catch (e) { e instanceof TypeError }");
    assert_eq!(value, "true");
    assert_eq!((stats.argument_exits, stats.slow), (1, 1));
}

#[test]
fn a_thrown_value_is_raised_at_the_call_site() {
    let (value, stats) = answer("try { explode(); 'no' } catch (e) { 'caught ' + e }");
    assert_eq!(value, "caught boom");
    assert_eq!((stats.direct, stats.thrown), (1, 1));
    // Through finally, and after earlier work in the same frame.
    let (value, _) = answer(
        "let log = []; try { try { explode() } finally { log.push('f') } } catch (e) { log.push(e) } log.join()",
    );
    assert_eq!(value, "f,boom");
    let result = run("explode()");
    let Err(interpreter::Error::Thrown { value, .. }) = result else {
        panic!("expected an uncaught throw: {result:?}");
    };
    assert_eq!(value, RuntimeValue::text("boom"));
}

#[test]
fn a_result_outside_the_signature_is_an_error_in_the_script() {
    let (value, stats) =
        answer("try { lies() } catch (e) { e.name + ': ' + (e.message.length > 0) }");
    assert_eq!(value, "TypeError: true");
    assert_eq!(stats.result_exits, 1);
}

#[test]
fn unknown_effects_never_run_in_place() {
    let (value, stats) = answer("try { opaque() } catch (e) { e instanceof TypeError }");
    assert_eq!(value, "true");
    assert_eq!((stats.direct, stats.slow, stats.generic), (0, 1, 0));
    // A function that writes a known range may.
    let (value, stats) = answer("record(2) + record(3)");
    assert_eq!(value, "7");
    assert_eq!(stats.direct, 2);
}

#[test]
fn forwarded_calls_use_the_same_path_with_the_same_values() {
    let (value, stats) = answer(
        "[add.call(null, 1, 2), add.apply(null, [3, 4]), Reflect.apply(add, undefined, [5, 6]), add.bind(null, 7)(8)].join()",
    );
    assert_eq!(value, "3,7,11,15");
    assert_eq!(stats.direct, 4);
    let (value, stats) = answer("[[1, 2], [3, 4]].map(p => add(p[0], p[1])).join()");
    assert_eq!(value, "3,7");
    assert_eq!(stats.direct, 2);
    // `map` passes three arguments, which the signature does not have.
    let (value, stats) = answer("[1, 2].map(add).join()");
    assert_eq!(value, "1,3");
    assert_eq!((stats.direct, stats.arity_exits), (0, 2));
}

#[test]
fn a_host_function_is_not_a_constructor() {
    let (value, stats) = answer("try { new add(1, 2) } catch (e) { e.name }");
    assert_eq!(value, "TypeError");
    assert_eq!(stats.direct, 0);
}

#[test]
fn string_results_survive_collections_between_calls() {
    let (value, stats) = answer(
        "let kept = []; for (let i = 0; i < 400; i++) { kept.push(label(i)); let junk = []; for (let j = 0; j < 30; j++) junk.push({ j, s: 'x' + j }); } kept[0] + kept[399] + kept.length",
    );
    assert_eq!(value, "n0n399400");
    assert_eq!(stats.direct, 400);
}

#[test]
fn a_direct_call_costs_budget_like_any_call() {
    let text: Vec<u16> = format!("{} for (;;) add(1, 2)", prelude())
        .encode_utf16()
        .collect();
    let script = compile(&text).unwrap();
    let result = script.execute_with_host_functions(10_000, &host_functions(), |_| Ok(()));
    assert!(
        matches!(result, Err(interpreter::Error::BudgetExceeded(_))),
        "{result:?}"
    );
}

#[test]
fn a_script_cannot_reach_the_entry_point_around_its_guard() {
    // Replacing the global keeps the original function reachable only through
    // the reference the script took, which is still guarded.
    let (value, stats) = answer("let f = add; globalThis.add = 0; f(1, 2) + f(1.5, 1.5)");
    assert_eq!(value, "6");
    assert_eq!((stats.direct, stats.slow), (1, 1));
}

#[test]
fn a_scalar_entry_point_answers_exactly_as_the_value_entry_point_does() {
    let (value, stats) = answer("sadd(2, 3)");
    assert_eq!(value, "5");
    assert_eq!((stats.direct, stats.slow, stats.generic), (1, 0, 0));
    let (scalar, _) = answer("let s = 0; for (let i = 0; i < 200; i++) s = sadd(s, i); s");
    let (general, _) = answer("let s = 0; for (let i = 0; i < 200; i++) s = add(s, i); s");
    assert_eq!(scalar, general);
    assert_eq!(scalar, "19900");
}

#[test]
fn a_scalar_call_that_fails_the_guard_takes_the_checked_entry_point() {
    // A string is no scalar, a fraction is no int32 and a missing argument is
    // an arity failure: each leaves for the checked entry point.
    let (value, stats) = answer("sadd(1.5, 2)");
    assert_eq!(value, "3.5");
    assert_eq!((stats.direct, stats.argument_exits, stats.slow), (0, 1, 1));
    let (value, stats) = answer("sadd(1, 2) + sadd(7, 8)");
    assert_eq!(value, "18");
    assert_eq!(stats.direct, 2);
    let (value, stats) = answer("try { sadd(1) } catch (e) { e }");
    assert_eq!(value, "arity");
    assert_eq!(stats.arity_exits, 1);
    let (value, stats) = answer("try { sadd('1', 2) } catch (e) { e }");
    assert_eq!(value, "not numbers");
    assert_eq!((stats.argument_exits, stats.slow), (1, 1));
}

#[test]
fn a_scalar_result_outside_the_signature_cannot_reach_a_register() {
    let (value, stats) = answer("try { sfraction(); 'no' } catch (e) { e instanceof TypeError }");
    assert_eq!(value, "true");
    assert_eq!((stats.result_exits, stats.direct), (1, 0));
}

#[test]
fn a_scalar_function_throws_its_value_at_the_call_site() {
    let (value, stats) = answer("try { sboom(); 'no' } catch (e) { 'caught ' + e }");
    assert_eq!(value, "caught scalar boom");
    assert_eq!((stats.direct, stats.thrown), (1, 1));
}

#[test]
fn a_signature_with_a_string_result_ignores_the_scalar_entry_point() {
    let (value, stats) = answer("slabel(4)");
    assert_eq!(value, "n4");
    assert_eq!(stats.direct, 1);
}
