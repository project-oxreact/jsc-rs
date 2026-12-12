// SPDX-License-Identifier: BSD-3-Clause
//! Symbols through the shell: `Symbol(description)`, identity and equality,
//! the `Symbol.for` registry, coercion errors, symbol-keyed properties and
//! the `Object` and `Reflect` functions that list them.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test symbols -- --ignored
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
        include_str!("symbols/basics.js"),
        include_str!("symbols/basics.txt"),
    ),
    (
        "semantics",
        include_str!("symbols/semantics.js"),
        include_str!("symbols/semantics.txt"),
    ),
    (
        "pressure",
        include_str!("symbols/pressure.js"),
        include_str!("symbols/pressure.txt"),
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
fn a_conversion_error_unwinds_to_the_nearest_handler() {
    let source = r#"
        var s = Symbol('s'), log = [];
        function inner() { return s + 1 }
        function middle() { try { return inner() } catch (e) { log.push('middle'); throw e } }
        try { middle() } catch (e) { log.push(e.name + ': ' + e.message) }
        // A comparison in a branch, a loop condition and a template literal.
        try { if (s < 1) log.push('no') } catch (e) { log.push('branch ' + e.message) }
        try { for (var i = 0; i < s; i++) {} } catch (e) { log.push('loop ' + e.message) }
        try { log.push(`${s}`) } catch (e) { log.push('template ' + e.message) }
        log.join('|')
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "middle|TypeError: Cannot convert a symbol to a number|branch Cannot convert a symbol to a number|\
         loop Cannot convert a symbol to a number|template Cannot convert a symbol to a string"
    );
}

#[test]
fn a_symbol_keeps_its_identity_through_every_place_that_can_hold_it() {
    let source = r#"
        var s = Symbol('held');
        function holder() { return function () { return s } }
        var holders = [s, {v: s}, new Map([[s, s]]), new Set([s])];
        var closure = holder();
        var o = {}; o[s] = s;
        var same = holders[0] === s && holders[1].v === s && holders[2].get(s) === s
          && holders[3].has(s) && closure() === s && o[s] === s
          && Object.getOwnPropertySymbols(o)[0] === s;
        same + ':' + (Symbol('held') === s) + ':' + holders[2].has(Symbol('held'))
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "true:false:false");
}

#[test]
fn symbols_are_not_values_of_other_types() {
    let source = r#"
        var s = Symbol('t');
        [typeof s, typeof {}, s == 's', s == 'Symbol(t)', s === s, s == null, !s, !!s, Object.is(s, s)].join()
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "symbol,object,false,false,true,false,false,true,true"
    );
}

#[test]
fn a_description_longer_than_the_string_limit_is_refused() {
    // Native builds it; here it would have to be flattened past the host
    // limit, which is refused rather than attempted.
    let source = "var big = 'y'.repeat(1 << 28); Symbol(big)";
    let error = eval(source).unwrap_err();
    assert!(error.contains("StringLimit"), "{error}");
}

#[test]
fn spread_preserves_symbol_identity_and_computed_keys() {
    let source = "let k = Symbol('k'); let obj = {[k](){return 7}}; let copy = [...new Set([k])]; obj[copy[0]]()";
    assert_eq!(eval(source).unwrap().to_string(), "7");
}

#[test]
fn unsupported_forms_are_rejected_not_faked() {
    for source in [
        // Well-known symbols need the protocols behind them.
        "Symbol.iterator",
        "Symbol.toPrimitive",
        "({[Symbol.iterator]: 1})",
        // `Symbol` and its prototype are not values.
        "var S = Symbol",
        "Symbol.prototype",
        "typeof Symbol.keyFor.name",
        // A wrapper object around a symbol, and user conversions of a description.
        "Object(Symbol('a'))",
        "Symbol({toString: 1})",
        // Methods of the prototype read as values.
        "Symbol.prototype.toString.call(Symbol('a'))",
        // Symbol-keyed accessors.
        "var s = Symbol(); ({get [s]() { return 1 }})",
    ] {
        assert!(eval(source).is_err(), "{source}");
    }
}
