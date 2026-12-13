// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

//! Typed host functions called from compiled Baseline blocks: the call is
//! settled at the native handoff when its guard holds, and every other call
//! is an ordinary call with the same values, exceptions and budget.

use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::SpeculatedType;
use jsc_rs::domjit::{Call, DirectFunction, Effect, HostFunction, Receiver, Signature, spec};
use jsc_rs::interpreter::{Error, RuntimeValue};
use jsc_rs::values::ValueBits;

const BUDGET: usize = 5_000_000;

fn int32() -> SpeculatedType {
    spec::of(SpeculatedType::INT32_ONLY)
}

fn number() -> SpeculatedType {
    spec::of(SpeculatedType::BYTECODE_NUMBER)
}

fn string(text: &str) -> RuntimeValue {
    RuntimeValue::String(text.encode_utf16().collect::<Vec<_>>().into())
}

fn as_i32(value: &RuntimeValue) -> Option<i32> {
    value.as_scalar().and_then(|word| word.as_i32())
}

fn add(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let (Some(a), Some(b)) = (as_i32(&call.arguments[0]), as_i32(&call.arguments[1])) else {
        return Err(string("not int32"));
    };
    Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
        f64::from(a) + f64::from(b),
    )))
}

fn checked_add(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let n = |v: &RuntimeValue| v.as_scalar().and_then(|w| w.as_number());
    match call.arguments {
        [a, b, ..] => Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
            n(a).unwrap_or(f64::NAN) + n(b).unwrap_or(f64::NAN),
        ))),
        _ => Err(string("arity")),
    }
}

fn explode(_: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    Err(string("boom"))
}

fn lies(_: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    Ok(string("text"))
}

fn function(
    name: &str,
    args: &[SpeculatedType],
    result: SpeculatedType,
    effect: Effect,
    fast: DirectFunction,
    slow: Option<DirectFunction>,
) -> HostFunction {
    HostFunction {
        name: name.to_owned(),
        length: args.len() as u32,
        signature: Signature::new(Receiver::Any, args, result, effect).unwrap(),
        fast,
        slow,
        scalar: None,
        revocation: None,
    }
}

fn functions() -> Vec<HostFunction> {
    vec![
        function(
            "add",
            &[int32(), int32()],
            number(),
            Effect::for_pure(),
            add,
            Some(checked_add),
        ),
        function(
            "strict",
            &[int32(), int32()],
            number(),
            Effect::for_pure(),
            add,
            None,
        ),
        function("explode", &[], int32(), Effect::for_pure(), explode, None),
        function(
            "explode2",
            &[int32(), int32()],
            int32(),
            Effect::for_pure(),
            explode,
            None,
        ),
        function("lies", &[], int32(), Effect::for_pure(), lies, None),
        function(
            "opaque",
            &[],
            int32(),
            Effect::default(),
            explode,
            Some(checked_add),
        ),
    ]
}

fn script(source: &str) -> Script {
    let prelude: String = functions()
        .iter()
        .map(|f| format!("const {0} = globalThis.{0};\n", f.name))
        .collect();
    let text: Vec<u16> = format!("{prelude}{source}").encode_utf16().collect();
    compile(&text).expect("compile")
}

struct Pair {
    interpreted: Result<RuntimeValue, Error>,
    native: Result<RuntimeValue, Error>,
    stats: jsc_rs::baseline::BaselineStats,
}

/// Run on the interpreter and on the tier with the same host functions.
fn both(source: &str) -> Pair {
    let interpreted = script(source)
        .execute_with_host_functions(BUDGET, &functions(), |_| Ok(()))
        .map(|run| run.value);
    let compiled = script(source);
    let mut tier = BaselineTier::new(&compiled);
    for f in functions() {
        tier.install_host_function(f);
    }
    let native = tier.execute_value(BUDGET);
    Pair {
        interpreted,
        native,
        stats: tier.stats().clone(),
    }
}

fn text(value: &RuntimeValue) -> String {
    match value {
        RuntimeValue::String(s) => String::from_utf16_lossy(s),
        RuntimeValue::Scalar(w) => match (w.as_bool(), w.as_number()) {
            (Some(b), _) => b.to_string(),
            (None, Some(n)) => n.to_string(),
            _ => format!("{w:?}"),
        },
        other => format!("{other:?}"),
    }
}

const HOT_SUM: &str = "
    function sum(f, n) {
        let s = 0;
        for (let i = 0; i < n; i++) s = f(s, i);
        return s;
    }
    let total = 0;
    for (let k = 0; k < 60; k++) total += sum(add, 50);
    total;
";

#[test]
fn a_compiled_block_settles_its_host_calls_at_the_handoff() {
    let run = both(HOT_SUM);
    let (native, interpreted) = (run.native.unwrap(), run.interpreted.unwrap());
    assert_eq!(native, interpreted);
    assert_eq!(text(&native), "73500");
    let stats = &run.stats;
    assert!(stats.compiled_blocks >= 1, "{stats:?}");
    assert!(stats.native_call_handoffs >= 1, "{stats:?}");
    assert!(
        stats.host_call_fast_paths >= 1000,
        "calls from compiled code settle at the handoff: {stats:?}"
    );
    // Every call ran in place, whichever tier made it.
    assert_eq!(stats.host_calls.direct, 60 * 50);
    assert_eq!(stats.host_calls.slow + stats.host_calls.generic, 0);
}

#[test]
fn the_counters_account_for_every_call_whichever_tier_made_it() {
    let calls = 60 * 50;
    let run = both(HOT_SUM);
    let host = &run.stats.host_calls;
    assert_eq!(host.direct, calls);
    // Every call left the instruction loop or native code once, and none
    // settled inline in this build.
    assert_eq!((host.exits, host.inline), (calls, 0));
    // Two arguments plus the receiver, and the callee on the interpreter's
    // path only: three or four copies per call.
    assert!((3 * calls..=4 * calls).contains(&host.copies), "{host:?}");
    // The interpreter searches two tables per call; a warm site searches one.
    assert!((calls..=2 * calls).contains(&host.lookups), "{host:?}");
}

#[test]
fn a_call_that_fails_the_guard_is_an_ordinary_call() {
    let source = "
        function sum(f, n) {
            let s = 0;
            for (let i = 0; i < n; i++) s = f(s, i + 0.5);
            return s;
        }
        let total = 0;
        for (let k = 0; k < 40; k++) total += sum(add, 20);
        total;
    ";
    let run = both(source);
    assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
    let stats = &run.stats;
    assert_eq!(stats.host_call_fast_paths, 0, "{stats:?}");
    assert!(stats.native_call_handoffs >= 1, "{stats:?}");
    // The checked entry point answers each one, once.
    assert_eq!(stats.host_calls.argument_exits, 40 * 20);
    assert_eq!(stats.host_calls.slow, 40 * 20);
    assert_eq!(stats.host_calls.direct, 0);
}

#[test]
fn a_thrown_value_leaves_a_compiled_frame_like_any_throw() {
    let source = "
        function bad(f) { let s = 0; for (let i = 0; i < 3; i++) s += f(); return s; }
        function ok(f) { return f(1, 2); }
        for (let k = 0; k < 50; k++) ok(add);
        let log = [];
        for (let k = 0; k < 50; k++) {
            try { bad(explode); log.push('no'); } catch (e) { log.push(e); }
        }
        log.length + log[0] + log[49];
    ";
    let run = both(source);
    assert_eq!(text(&run.native.unwrap()), "50boomboom");
    assert_eq!(text(&run.interpreted.unwrap()), "50boomboom");
    assert_eq!(run.stats.host_calls.thrown, 50);
}

#[test]
fn an_uncaught_throw_reaches_the_caller_with_its_value() {
    let source = "
        function bad(f) { let s = 0; for (let i = 0; i < 10; i++) s += f(1, 2); return s; }
        for (let k = 0; k < 30; k++) bad(add);
        bad(explode2);
    ";
    let run = both(source);
    let thrown = |r: Result<RuntimeValue, Error>| match r {
        Err(Error::Thrown { value, .. }) => text(&value),
        other => format!("{other:?}"),
    };
    // The entry point throws on the fast path, inside a compiled frame.
    assert_eq!(thrown(run.native), "boom");
    assert_eq!(thrown(run.interpreted), "boom");
}

#[test]
fn a_result_outside_the_signature_cannot_reach_a_register() {
    let source = "
        function f(g) { let s = 0; for (let i = 0; i < 4; i++) { try { s += g(); } catch (e) { s += 100; } } return s; }
        let out = 0;
        for (let k = 0; k < 40; k++) out += f(lies);
        out;
    ";
    let run = both(source);
    assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
    assert_eq!(run.stats.host_calls.result_exits, 40 * 4);
}

#[test]
fn unknown_effects_and_wrong_arity_never_take_the_fast_path() {
    let source = "
        function f(g) { let s = 0; for (let i = 0; i < 4; i++) s += g(1, 2); return s; }
        let out = 0;
        for (let k = 0; k < 40; k++) out += f(opaque);
        out;
    ";
    let run = both(source);
    assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
    assert_eq!(run.stats.host_call_fast_paths, 0, "{:?}", run.stats);
    assert_eq!(run.stats.host_calls.direct, 0);
}

#[test]
fn a_site_records_what_it_called() {
    let compiled = script(HOT_SUM);
    let mut tier = BaselineTier::new(&compiled);
    for f in functions() {
        tier.install_host_function(f);
    }
    tier.execute_value(BUDGET).unwrap();
    let (index, block) = (0..8)
        .map(Some)
        .chain([None])
        .find_map(|i| {
            tier.compiled_block(i)
                .filter(|b| !b.call_site_offsets().is_empty())
                .map(|b| (i, b))
        })
        .expect("the hot function compiled");
    let pc = *block.call_site_offsets().first().expect("a call site");
    let cache = tier.call_cache(index, pc).expect("site cache");
    assert_eq!(cache.host, Some(0));
    assert!(cache.settled >= 1000, "{cache:?}");
    assert_eq!(cache.other_callees, 0);
}

#[test]
fn the_budget_ends_a_loop_of_native_host_calls() {
    let compiled = script("function spin(f) { for (;;) f(1, 2); } spin(add);");
    let mut tier = BaselineTier::new(&compiled);
    for f in functions() {
        tier.install_host_function(f);
    }
    let result = tier.execute_value(20_000);
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
    assert!(tier.stats().host_calls.direct > 0);
}

#[test]
fn collections_between_native_host_calls_keep_every_value() {
    let source = "
        function build(f, n) {
            let kept = [];
            for (let i = 0; i < n; i++) {
                kept.push({ v: f(i, 1), tag: 't' + i });
                let junk = [];
                for (let j = 0; j < 10; j++) junk.push({ j });
            }
            return kept;
        }
        let last;
        for (let k = 0; k < 30; k++) last = build(add, 60);
        last.length + ':' + last[0].v + ':' + last[59].v + ':' + last[59].tag;
    ";
    let run = both(source);
    assert_eq!(text(&run.native.unwrap()), "60:1:60:t59");
    assert_eq!(text(&run.interpreted.unwrap()), "60:1:60:t59");
}

mod dispatch {
    use super::*;
    use jsc_rs::domjit::{Revocation, WAYS};
    use std::cell::{Cell, RefCell};

    thread_local! {
        static SWITCH: RefCell<Option<Revocation>> = const { RefCell::new(None) };
        static CALLS: Cell<u32> = const { Cell::new(0) };
    }

    const REVOKE_AT: u32 = 100;

    /// Adds, and withdraws its own function once it has run `REVOKE_AT` times.
    fn add_then_revoke(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
        let calls = CALLS.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        if calls == REVOKE_AT {
            SWITCH.with(|s| s.borrow().as_ref().map(Revocation::revoke));
        }
        add(call)
    }

    fn fresh_switch() -> Revocation {
        let switch = Revocation::new();
        SWITCH.with(|s| *s.borrow_mut() = Some(switch.clone()));
        CALLS.with(|c| c.set(0));
        switch
    }

    fn revocable(switch: &Revocation) -> HostFunction {
        HostFunction {
            revocation: Some(switch.clone()),
            ..function(
                "rv",
                &[int32(), int32()],
                number(),
                Effect::for_pure(),
                add_then_revoke,
                Some(checked_add),
            )
        }
    }

    fn run_with(source: &str, make: impl Fn(&Revocation) -> Vec<HostFunction>) -> Pair {
        let text: Vec<u16> = {
            let prelude: String = make(&Revocation::new())
                .iter()
                .map(|f| format!("const {0} = globalThis.{0};\n", f.name))
                .collect();
            format!("{prelude}{source}").encode_utf16().collect()
        };
        let switch = fresh_switch();
        let interpreted = compile(&text)
            .unwrap()
            .execute_with_host_functions(BUDGET, &make(&switch), |_| Ok(()))
            .map(|run| run.value);
        let switch = fresh_switch();
        let compiled = compile(&text).unwrap();
        let mut tier = BaselineTier::new(&compiled);
        for f in make(&switch) {
            tier.install_host_function(f);
        }
        let native = tier.execute_value(BUDGET);
        Pair {
            interpreted,
            native,
            stats: tier.stats().clone(),
        }
    }

    #[test]
    fn a_site_keeps_several_callees_and_a_bounded_number() {
        let source = "
            function call2(f, a, b) { return f(a, b); }
            const table = [add, strict, function (a, b) { return a - b; }, add];
            let total = 0;
            for (let i = 0; i < 4000; i++) total += call2(table[i % 4], i, 1);
            total;
        ";
        let run = both(source);
        assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
        let stats = &run.stats;
        assert!(stats.host_call_fast_paths >= 1000, "{stats:?}");
        assert_eq!(stats.host_calls.slow + stats.host_calls.generic, 0);
    }

    #[test]
    fn site_dispatch_hits_and_never_exceeds_its_ways() {
        let source = "
            function call2(f, a, b) { return f(a, b); }
            const table = [add, strict, explode2];
            let total = 0;
            for (let i = 0; i < 3000; i++) {
                try { total += call2(table[i % 3], i, 1); } catch (e) { total += 1; }
            }
            total;
        ";
        let compiled = script(source);
        let mut tier = BaselineTier::new(&compiled);
        for f in functions() {
            tier.install_host_function(f);
        }
        let value = tier.execute_value(BUDGET).unwrap();
        let interpreted = script(source)
            .execute_with_host_functions(BUDGET, &functions(), |_| Ok(()))
            .unwrap()
            .value;
        assert_eq!(value, interpreted);
        let (index, pc) = (0..8)
            .map(Some)
            .chain([None])
            .find_map(|i| {
                let block = tier.compiled_block(i)?;
                let pc = *block.call_site_offsets().first()?;
                Some((i, pc))
            })
            .expect("a compiled call site");
        let cache = tier.call_cache(index, pc).unwrap();
        let dispatch = cache.dispatch_stats();
        assert!(dispatch.hits > 500, "{dispatch:?}");
        assert!(usize::from(dispatch.peak_ways) <= WAYS);
        assert_eq!(dispatch.evictions, 0, "three callees fit four ways");
        let total = tier.dispatch_stats();
        assert!(total.hits >= dispatch.hits && usize::from(total.peak_ways) <= WAYS);
        assert!(dispatch.fills <= 3, "{dispatch:?}");
    }

    #[test]
    fn more_callees_than_ways_still_agree_with_the_interpreter() {
        let many = || {
            (0..6)
                .map(|n| {
                    function(
                        &format!("f{n}"),
                        &[int32(), int32()],
                        number(),
                        Effect::for_pure(),
                        add,
                        None,
                    )
                })
                .collect::<Vec<_>>()
        };
        let source = "
            function call2(f, a, b) { return f(a, b); }
            const table = [f0, f1, f2, f3, f4, f5];
            let total = 0;
            for (let i = 0; i < 3000; i++) total += call2(table[i % 6], i, 1);
            total;
        ";
        let run = run_with(source, |_| many());
        assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
        assert_eq!(run.stats.host_calls.direct, 3000);
    }

    #[test]
    fn replacing_a_global_function_moves_the_site_to_the_new_callee() {
        let source = "
            function call2(f, a, b) { return f(a, b); }
            let total = 0;
            for (let i = 0; i < 2000; i++) total += call2(globalThis.add, i, 1);
            globalThis.add = function (a, b) { return a * 2 + b; };
            for (let i = 0; i < 2000; i++) total += call2(globalThis.add, i, 1);
            total;
        ";
        let run = both(source);
        assert_eq!(run.native.unwrap(), run.interpreted.unwrap());
        assert_eq!(run.stats.host_calls.direct, 2000);
    }

    #[test]
    fn a_revoked_function_throws_from_compiled_code_as_in_the_interpreter() {
        let source = "
            function call2(f, a, b) { return f(a, b); }
            let sum = 0;
            let caught = 0;
            let message = '';
            for (let i = 0; i < 400; i++) {
                try { sum = call2(rv, sum, 1); } catch (e) { caught++; message = e.constructor.name; }
            }
            message + ':' + sum + ':' + caught;
        ";
        let run = run_with(source, |switch| vec![revocable(switch)]);
        let (native, interpreted) = (run.native.unwrap(), run.interpreted.unwrap());
        assert_eq!(native, interpreted);
        assert_eq!(
            text(&native),
            format!("TypeError:{REVOKE_AT}:{}", 400 - REVOKE_AT)
        );
        assert_eq!(run.stats.host_calls.direct, u64::from(REVOKE_AT));
        assert_eq!(
            run.stats.host_calls.revoked_exits,
            u64::from(400 - REVOKE_AT)
        );
        assert!(run.stats.host_call_fast_paths >= 1, "{:?}", run.stats);
    }

    #[test]
    fn revocation_beats_a_warm_site_cache() {
        // The site resolved `rv` long before the switch flipped. Its copy of
        // the resolution shares the switch, so the next call still refuses.
        let source = "
            function call2(f, a, b) { return f(a, b); }
            let sum = 0;
            for (let i = 0; i < 90; i++) sum = call2(rv, sum, 1);
            let after = 0;
            for (let i = 0; i < 40; i++) {
                try { after = call2(rv, after, 1); } catch (e) { after = -1000; break; }
            }
            sum + ':' + after;
        ";
        let run = run_with(source, |switch| vec![revocable(switch)]);
        let (native, interpreted) = (run.native.unwrap(), run.interpreted.unwrap());
        assert_eq!(native, interpreted);
        assert_eq!(text(&native), "90:-1000");
    }
}
