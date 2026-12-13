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

type Words<'a> = &'a [crate::values::ValueBits];

fn int_pair(words: Words<'_>) -> std::result::Result<(i32, i32), RuntimeValue> {
    match words {
        [a, b] => a
            .as_i32()
            .zip(b.as_i32())
            .ok_or_else(|| RuntimeValue::text("scalar types")),
        _ => Err(RuntimeValue::text("scalar arity")),
    }
}

fn number_word(n: i32) -> crate::values::ValueBits {
    crate::values::ValueBits::from_number_purified(f64::from(n))
}

fn scalar_mul(words: Words<'_>) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    int_pair(words).map(|(a, b)| number_word(a * b))
}

fn scalar_larger(words: Words<'_>) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    int_pair(words).map(|(a, b)| number_word(a.max(b)))
}

fn value_entry(
    call: &Call<'_>,
    scalar: fn(Words<'_>) -> std::result::Result<crate::values::ValueBits, RuntimeValue>,
) -> std::result::Result<RuntimeValue, RuntimeValue> {
    let words: Vec<_> = call
        .arguments
        .iter()
        .filter_map(|v| v.as_scalar())
        .collect();
    scalar(&words).map(RuntimeValue::Scalar)
}

fn mul(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    value_entry(call, scalar_mul)
}

fn larger(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    value_entry(call, scalar_larger)
}

thread_local! {
    // The switch of the revocable function, which the test's own script
    // flips through `srevoke` from inside the loop.
    static SWITCH: std::cell::RefCell<Option<crate::domjit::Revocation>> =
        const { std::cell::RefCell::new(None) };
}

fn scalar_revoke(_: Words<'_>) -> std::result::Result<crate::values::ValueBits, RuntimeValue> {
    SWITCH.with(|s| s.borrow().as_ref().map(crate::domjit::Revocation::revoke));
    Ok(crate::values::ValueBits::from_i32(0))
}

fn revoke_entry(call: &Call<'_>) -> std::result::Result<RuntimeValue, RuntimeValue> {
    value_entry(call, scalar_revoke)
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
    let mut smul = function("smul", &[int32(), int32()], number(), pure(), mul);
    smul.scalar = Some(scalar_mul);
    let mut slarger = function("slarger", &[int32(), int32()], number(), pure(), larger);
    slarger.scalar = Some(scalar_larger);
    // A function the script can withdraw, and the one that withdraws it.
    let switch = crate::domjit::Revocation::new();
    SWITCH.with(|s| *s.borrow_mut() = Some(switch.clone()));
    let mut srv = function("srv", &[int32(), int32()], number(), pure(), mul);
    srv.scalar = Some(scalar_mul);
    srv.revocation = Some(switch);
    let mut srevoke = function("srevoke", &[], int32(), Effect::default(), revoke_entry);
    srevoke.scalar = Some(scalar_revoke);
    vec![
        smul,
        slarger,
        srv,
        srevoke,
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

#[test]
fn the_work_of_a_generic_call_is_counted() {
    // Callee, receiver and two arguments are copied out of the frame, the
    // call leaves the instruction loop, and two tables are searched.
    let (_, stats) = answer("add(2, 3)");
    assert_eq!((stats.exits, stats.copies, stats.lookups), (1, 4, 2));
    assert_eq!(stats.inline, 0);
    let (_, stats) = answer("let s = 0; for (let i = 0; i < 100; i++) s = add(s, i); s");
    assert_eq!((stats.exits, stats.copies, stats.lookups), (100, 400, 200));
    // A refused call that the checked entry point answers reaches the same
    // descriptor, so it is counted as the work it was.
    let (_, stats) = answer("add(1.5, 2)");
    assert_eq!((stats.exits, stats.copies, stats.lookups), (1, 4, 2));
}

#[test]
fn a_scalar_call_settles_inside_the_instruction_loop_with_none_of_the_work() {
    let (value, stats) = answer("sadd(2, 3)");
    assert_eq!(value, "5");
    assert_eq!((stats.direct, stats.inline), (1, 1));
    assert_eq!((stats.exits, stats.copies, stats.lookups), (0, 0, 0));
    assert_eq!(stats.allocations, 0);
    let (value, stats) = answer("let s = 0; for (let i = 0; i < 100; i++) s = sadd(s, i); s");
    assert_eq!(value, "4950");
    assert_eq!((stats.direct, stats.inline, stats.exits), (100, 100, 0));
    // The same loop through the value entry point does all of it.
    let (value, stats) = answer("let s = 0; for (let i = 0; i < 100; i++) s = add(s, i); s");
    assert_eq!(value, "4950");
    assert_eq!(
        (stats.inline, stats.exits, stats.allocations),
        (0, 100, 100)
    );
}

#[test]
fn a_refused_scalar_call_is_left_to_the_general_path_untouched() {
    // A fraction, a string and a missing argument are each refused by the
    // guard before anything ran: nothing is counted as inline.
    let (value, stats) = answer("sadd(1.5, 2)");
    assert_eq!(value, "3.5");
    assert_eq!(
        (stats.inline, stats.direct, stats.argument_exits),
        (0, 0, 1)
    );
    assert_eq!((stats.exits, stats.allocations), (1, 1));
    let (value, stats) = answer("try { sadd(1) } catch (e) { e }");
    assert_eq!(value, "arity");
    assert_eq!((stats.inline, stats.arity_exits), (0, 1));
    // A callee that is not a typed function never searches for one.
    let (value, stats) = answer("function f(a, b) { return a + b } f(1, 2) + sadd(3, 4)");
    assert_eq!(value, "10");
    assert_eq!((stats.direct, stats.inline), (1, 1));
}

#[test]
fn a_throw_from_an_inline_scalar_call_unwinds_like_any_throw() {
    let (value, stats) = answer(
        "let log = []; \
         function inner() { try { return sboom() } finally { log.push('f') } } \
         try { inner() } catch (e) { log.push(e) } \
         log.join()",
    );
    assert_eq!(value, "f,scalar boom");
    assert_eq!((stats.direct, stats.thrown, stats.inline), (1, 1, 1));
    // With no handler the throw ends the script with the value.
    let error = run("sboom()").unwrap_err();
    assert!(
        matches!(&error, interpreter::Error::Thrown { value, .. } if *value == RuntimeValue::text("scalar boom")),
        "{error:?}"
    );
}

#[test]
fn a_result_outside_the_signature_is_reported_once_by_the_inline_path() {
    // The entry point has run, so the general path must not run it again.
    let (value, stats) = answer("try { sfraction(); 'no' } catch (e) { e instanceof TypeError }");
    assert_eq!(value, "true");
    assert_eq!((stats.result_exits, stats.direct), (1, 0));
    assert_eq!(stats.inline, 1);
}

#[test]
fn one_site_calling_several_scalar_functions_settles_every_call_inline() {
    // The callee changes on every iteration of one call site, among three
    // scalar functions and one that has no scalar entry point.
    let (value, stats) = answer(
        "const fs = [sadd, smul, slarger, add]; \
         const reference = [(a, b) => a + b, (a, b) => a * b, (a, b) => a > b ? a : b, (a, b) => a + b]; \
         let s = 0, t = 0, agree = true; \
         for (let i = 0; i < 400; i++) { \
           const k = i % 4; \
           s = fs[k](s % 7, i % 5); \
           t = reference[k](t % 7, i % 5); \
           if (s !== t) agree = false; \
         } \
         agree",
    );
    assert_eq!(value, "true");
    // Three of every four calls settle in the loop; the fourth leaves it.
    assert_eq!((stats.direct, stats.inline), (400, 300));
    assert_eq!((stats.exits, stats.allocations), (100, 100));
}

#[test]
fn a_withdrawn_scalar_function_stops_running_inline_at_once() {
    // The loop withdraws the function at the hundredth iteration. Every call
    // before it ran inline, and the first one after it throws like any call
    // of a withdrawn function, from the same site.
    let (value, stats) = answer(
        "let ran = 0, thrown = ''; \
         for (let i = 0; i < 200; i++) { \
           if (i === 100) srevoke(); \
           try { srv(i, 2); ran++ } catch (e) { thrown = e instanceof TypeError ? 'type' : 'other'; break } \
         } \
         ran + ':' + thrown",
    );
    assert_eq!(value, "100:type");
    // Inline: the hundred calls and the one that withdrew it.
    assert_eq!(stats.inline, 101);
    assert_eq!(stats.revoked_exits, 1);
}

#[test]
fn a_script_function_beside_a_typed_one_never_runs_inline() {
    // A new function under another name is an ordinary callee, and the typed
    // function still held by the old binding keeps settling inline.
    let (value, stats) = answer(
        "let log = []; \
         const old = sadd; \
         log.push(old(1, 2)); \
         globalThis.sadd2 = function (a, b) { return a * 100 + b }; \
         log.push(globalThis.sadd2(1, 2)); \
         log.push(old(3, 4)); \
         log.join()",
    );
    assert_eq!(value, "3,102,7");
    assert_eq!(stats.inline, 2);
}
