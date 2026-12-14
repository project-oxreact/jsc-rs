// SPDX-License-Identifier: BSD-3-Clause
//! A persistent session is one realm that keeps evaluating scripts. These
//! cover the observable global environment; the C API tests in the embedding
//! module cover handles and threads.

use super::*;
use crate::interpreter::PersistentOutcome as Outcome;

const BUDGET: usize = 1_000_000;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[derive(Debug, PartialEq)]
enum Result {
    Text(String),
    Thrown,
    Refused(&'static str),
}

fn run(session: &mut Persistent, text: &str) -> Result {
    match session.evaluate(&units(text), BUDGET) {
        Ok(Outcome::Value(RuntimeValue::String(s))) => Result::Text(String::from_utf16_lossy(&s)),
        Ok(Outcome::Value(other)) => panic!("{text}: expected a string, got {other:?}"),
        Ok(Outcome::Thrown(_)) => Result::Thrown,
        Err(interpreter::Error::BudgetExceeded(_)) => Result::Refused("budget"),
        Err(interpreter::Error::Unsupported { opcode, .. }) => Result::Refused(opcode),
        Err(error) => panic!("{text}: {error:?}"),
    }
}

fn text(session: &mut Persistent, source: &str) -> String {
    match run(session, source) {
        Result::Text(text) => text,
        other => panic!("{source}: {other:?}"),
    }
}

fn session() -> Persistent {
    Persistent::new().expect("session")
}

#[test]
fn bindings_and_global_writes_persist_across_evaluations() {
    let mut s = session();
    assert_eq!(text(&mut s, "var x = 5; String(x)"), "5");
    assert_eq!(text(&mut s, "String(x + 1)"), "6");
    assert_eq!(text(&mut s, "let y = 10; String(y)"), "10");
    assert_eq!(text(&mut s, "String(y * 2)"), "20");
    assert_eq!(text(&mut s, "const k = 'c'; k"), "c");
    assert_eq!(
        text(&mut s, "function f() { return String(x) + y } f()"),
        "510"
    );
    // A closure keeps the binding, not a copy, and later writes reach it.
    assert_eq!(text(&mut s, "y = 7; x = 9; f()"), "97");
    assert_eq!(text(&mut s, "String(globalThis.x)"), "9");
    // Lexical declarations are not properties of the global object.
    assert_eq!(
        text(&mut s, "typeof globalThis.y + typeof globalThis.k"),
        "undefinedundefined"
    );
    assert_eq!(text(&mut s, "globalThis.added = 3; String(added)"), "3");
    assert_eq!(text(&mut s, "class C { static n = 4 } String(C.n)"), "4");
    assert_eq!(text(&mut s, "String(C.n + added)"), "7");
}

#[test]
fn lexical_redeclaration_and_temporal_dead_zone_follow_the_script_rules() {
    let mut s = session();
    assert_eq!(text(&mut s, "let y = 1; String(y)"), "1");
    // A repeated lexical declaration throws before it initializes anything.
    assert_eq!(run(&mut s, "let y = 2"), Result::Thrown);
    // Pinned JSC lets a script of only literal var initializers through.
    assert_eq!(run(&mut s, "var y = 3; y"), Result::Thrown);
    assert_eq!(text(&mut s, "String(y)"), "1");
    // A var may be redeclared by a var, and a lexical may not follow it.
    assert_eq!(text(&mut s, "var v = 1; var v = 2; String(v)"), "2");
    assert_eq!(run(&mut s, "let v = 0"), Result::Thrown);
    assert_eq!(text(&mut s, "String(v)"), "2");
    // A const stays assignable-once and survives a failed write.
    assert_eq!(text(&mut s, "const k = 1; String(k)"), "1");
    assert_eq!(run(&mut s, "k = 2"), Result::Thrown);
    assert_eq!(text(&mut s, "String(k)"), "1");
    // A binding whose initializer threw stays in the temporal dead zone.
    assert_eq!(run(&mut s, "let t = t + 1"), Result::Thrown);
    assert_eq!(run(&mut s, "t"), Result::Thrown);
    assert_eq!(run(&mut s, "let t = 5"), Result::Thrown);
    assert_eq!(text(&mut s, "typeof t2"), "undefined");
}

#[test]
fn a_thrown_value_ends_one_request_and_leaves_the_realm() {
    let mut s = session();
    assert_eq!(text(&mut s, "var seen = 'a'; seen"), "a");
    assert_eq!(run(&mut s, "seen = 'b'; throw {x: 1}"), Result::Thrown);
    assert_eq!(text(&mut s, "seen"), "b");
    assert_eq!(run(&mut s, "missing"), Result::Thrown);
    assert_eq!(run(&mut s, "let broken = ;"), Result::Thrown);
    assert_eq!(
        text(
            &mut s,
            "function g() { throw 1 } try { g() } catch (e) { String(e) }"
        ),
        "1"
    );
    assert_eq!(text(&mut s, "seen"), "b");
}

#[test]
fn promise_jobs_drain_before_a_request_returns() {
    let mut s = session();
    assert_eq!(
        text(
            &mut s,
            "var order = ''; Promise.resolve().then(() => { order += 'j' }); order += 's'; order"
        ),
        "s"
    );
    assert_eq!(text(&mut s, "order"), "sj");
    // A job queued by a request that then throws still runs.
    assert_eq!(
        run(
            &mut s,
            "Promise.resolve().then(() => { order += 'k' }); throw 0"
        ),
        Result::Thrown
    );
    assert_eq!(text(&mut s, "order"), "sjk");
}

#[test]
fn a_spent_budget_fails_one_request_and_keeps_the_realm() {
    let mut s = session();
    assert_eq!(
        text(
            &mut s,
            "var kept = 'yes'; function spin() { while (true) {} } kept"
        ),
        "yes"
    );
    assert_eq!(run(&mut s, "spin()"), Result::Refused("budget"));
    assert_eq!(text(&mut s, "kept"), "yes");
    // Each request has its own allowance, not the remainder of the last.
    for _ in 0..4 {
        assert_eq!(run(&mut s, "spin()"), Result::Refused("budget"));
    }
    assert_eq!(text(&mut s, "String(1 + 1)"), "2");
    assert_eq!(text(&mut s, "let afterwards = 1; String(afterwards)"), "1");
}

#[test]
fn the_realm_has_ecmascript_globals_and_no_shell_globals() {
    let mut s = session();
    assert_eq!(
        text(
            &mut s,
            "[typeof print, typeof $, typeof $262, typeof load, typeof setTimeout, typeof quit, typeof gc, typeof createGlobalObject].join()"
        ),
        "undefined,undefined,undefined,undefined,undefined,undefined,undefined,undefined"
    );
    assert_eq!(
        text(
            &mut s,
            "[typeof JSON, typeof Math, typeof Promise, typeof Array, typeof encodeURI].join()"
        ),
        "object,object,function,function,function"
    );
    assert_eq!(
        text(&mut s, "(0, eval)('var viaEval = 4'); String(viaEval)"),
        "4"
    );
    assert_eq!(
        text(&mut s, "String(new Function('return viaEval + 1')())"),
        "5"
    );
}

#[test]
fn independent_sessions_do_not_share_bindings() {
    let mut a = session();
    let mut b = session();
    assert_eq!(text(&mut a, "var only = 'a'; let hidden = 1; only"), "a");
    assert_eq!(
        text(&mut b, "typeof only + typeof hidden"),
        "undefinedundefined"
    );
    assert_eq!(text(&mut b, "var only = 'b'; only"), "b");
    assert_eq!(text(&mut a, "only"), "a");
}

#[test]
fn many_requests_and_sources_are_bounded() {
    let mut s = session();
    for i in 0..2_000 {
        assert_eq!(
            text(&mut s, &format!("var n{i} = {i}; String(n{i})")),
            i.to_string()
        );
    }
    assert_eq!(text(&mut s, "String(n0 + n1999)"), "1999");
    let large = format!("'{}'.length + ''", "a".repeat(100_000));
    assert_eq!(text(&mut s, &large), "100000");
    let oversized = format!("'{}'", "a".repeat(interpreter::MAX_REQUEST_SOURCE));
    assert_eq!(
        run(&mut s, &oversized),
        Result::Refused("session source limit")
    );
    assert_eq!(text(&mut s, "String(n5)"), "5");
}

#[test]
fn function_declarations_are_limited_for_the_life_of_the_session() {
    let mut s = session();
    let mut made = 0;
    let refused = loop {
        match run(
            &mut s,
            &format!("function f{made}() {{ return {made} }} String(f{made}())"),
        ) {
            Result::Text(_) => made += 1,
            other => break other,
        }
        assert!(made < 20_000, "no limit reached");
    };
    assert_eq!(refused, Result::Refused("dynamic function limit"));
    assert!(made > 1_000, "{made}");
    // Earlier functions and plain evaluations keep working.
    assert_eq!(text(&mut s, "String(f0() + f1())"), "1");
}

#[test]
fn bridge_operators_reuse_bytecode_only_and_pay_the_original_budget() {
    let mut s = session();
    let source = units("(function(v,f){return v instanceof f})");
    let function = |step| match step {
        PersistentStep::Done(Outcome::Value(RuntimeValue::Object(f))) => f,
        other => panic!("missing function: {other:?}"),
    };
    let first = function(s.begin_operator(&source, BUDGET).unwrap());
    let cost = BUDGET - s.remaining_instructions();
    assert_eq!(s.operator_stats(), (1, 0));
    let second = function(s.begin_operator(&source, cost).unwrap());
    assert_eq!(s.remaining_instructions(), 0);
    assert_ne!(first.identity(), second.identity());
    assert_eq!(s.operator_stats(), (1, 1));
    for limit in [0, source.len(), cost - 1] {
        let mut cold = session();
        let err = cold.begin_operator(&source, limit).unwrap_err();
        assert!(matches!(err, interpreter::Error::BudgetExceeded(_)));
        let hot = s.begin_operator(&source, limit).unwrap_err();
        assert!(matches!(hot, interpreter::Error::BudgetExceeded(_)));
        assert_eq!(s.remaining_instructions(), cold.remaining_instructions());
    }
    let stats = s.operator_stats();
    function(s.begin(&source, BUDGET).unwrap());
    assert_eq!(s.operator_stats(), stats);
    s.collect(&[]).unwrap();
    function(s.begin_operator(&source, cost).unwrap());
    assert_eq!(s.operator_stats(), (1, stats.1 + 1));
}
