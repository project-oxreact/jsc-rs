// SPDX-License-Identifier: BSD-3-Clause
//! `Map` and `Set` iterators through the shell: `keys`, `values`, `entries`,
//! `next`, `for-of`, array destructuring, `Array.from` and the constructors.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test collection_iterators -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` is unset or wrong, and kills a shell that
//! outlives its timeout.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "basics",
        include_str!("collection_iterators/basics.js"),
        include_str!("collection_iterators/basics.txt"),
    ),
    (
        "semantics",
        include_str!("collection_iterators/semantics.js"),
        include_str!("collection_iterators/semantics.txt"),
    ),
    (
        "pressure",
        include_str!("collection_iterators/pressure.js"),
        include_str!("collection_iterators/pressure.txt"),
    ),
];

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_ours(script), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let mut command = Command::new(native_jsc());
    command
        .args(["-e", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    let mut child = command.spawn().expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    eval_with(source, 50_000_000)
}

fn eval_with(source: &str, budget: usize) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script.execute_value(budget).map_err(|e| format!("{e:?}"))
}

#[test]
fn exceptions_from_a_loop_unwind_to_the_nearest_handler() {
    let source = r#"
        function inner(x){ return x.next() }
        function middle(x){ var r = inner(x); print('unreachable'); return r }
        var caught = 'none';
        try { middle(new Set()) } catch (e) { caught = e.name + ': ' + e.message }
        var inLoop = 'none';
        try { for (var v of new Set([1, 2])) { if (v === 2) { null.x } } } catch (e) { inLoop = e.name }
        caught + '|' + inLoop
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "TypeError: x.next is not a function. (In 'x.next()', 'x.next' is undefined)|TypeError"
    );
}

#[test]
fn a_loop_that_keeps_adding_stops_at_the_instruction_budget() {
    // Native would run until memory ran out; here the budget ends it.
    let source = "var s = new Set([0]); for (var x of s) { s.add(x + 1) }";
    let error = eval_with(source, 200_000).unwrap_err();
    assert!(error.contains("BudgetExceeded"), "{error}");
}

#[test]
fn the_entries_a_loop_added_are_visited_before_it_ends() {
    let source = r#"
        var m = new Map([[0, 0]]); var n = 0;
        for (var [k] of m) { n++; if (k < 300) m.set(k + 1, 0); }
        n + ':' + m.size
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "301:301");
}

#[test]
fn extracted_methods_retain_their_brand_and_accept_live_receivers() {
    let script = r#"
        var m = new Map([['first', 1], ['second', 2]]);
        var keys = Map.prototype.keys;
        var cursor = keys.call(m);
        var next = cursor.next;
        var first = next.apply(cursor, []).value;
        var same = Set.prototype.keys === Set.prototype.values;
        first + ':' + next.call(cursor).value + ':' + next.call(cursor).done + ':' + same
    "#;
    assert_eq!(eval(script).unwrap().to_string(), "first:second:true:true");
}

#[test]
fn shadowed_names_are_not_the_builtins() {
    let result = eval("var Map = {keys: 1}; typeof Map.keys").unwrap();
    assert_eq!(result.to_string(), "number");
}

#[test]
fn helpers_drain_the_remainder_of_a_set_iterator() {
    let result = eval("let it = new Set([1, 3, 2]).values(); it.next(); it.toArray().join() + ':' + it.next().done").unwrap();
    assert_eq!(result.to_string(), "3,2:true");
}

#[test]
fn helpers_consume_collection_iterators() {
    let source = "new Set([1,2]).values().map((v,i)=>v+i).toArray().join()";
    assert_eq!(eval(source).unwrap().to_string(), "1,3");
}

#[test]
fn overridden_iterators_and_non_callable_callbacks() {
    for source in [
        "let it=new Set([1]).values();it.next=()=>({done:true});[...it].length",
        "let s=new Set([1]);s[Symbol.iterator]=()=>[][Symbol.iterator]();[...s].length",
    ] {
        assert_eq!(eval(source).unwrap().to_number(), 0., "{source}");
    }
    for source in [
        "new Set([1]).values().map(1)",
        // A map function needs a function value.
        "Array.from(new Set([1]), 1)",
        "new Map().forEach(1)",
    ] {
        assert!(eval(source).is_err(), "{source}");
    }
}
