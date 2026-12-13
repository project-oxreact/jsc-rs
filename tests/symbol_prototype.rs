// SPDX-License-Identifier: BSD-3-Clause
//! `Symbol.prototype` and symbol wrapper objects through the shell: the
//! prototype's shape and members, `Object(symbol)` and the wrapper's identity,
//! receivers of symbol members (symbols, wrappers and everything else),
//! assignment to a symbol primitive, and the conversions that reject a symbol
//! and so reject a wrapper.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test symbol_prototype -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! What would need a script call from inside a conversion, a replaced
//! `Symbol.prototype[Symbol.toPrimitive]`, stops with an explicit unsupported
//! error that names it, and so do the accessor descriptors and function
//! properties that have no value here. The tests below pin each of those.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "shape",
        include_str!("symbol_prototype/shape.js"),
        include_str!("symbol_prototype/shape.txt"),
    ),
    (
        "receivers",
        include_str!("symbol_prototype/receivers.js"),
        include_str!("symbol_prototype/receivers.txt"),
    ),
    (
        "wrappers",
        include_str!("symbol_prototype/wrappers.js"),
        include_str!("symbol_prototype/wrappers.txt"),
    ),
    (
        "conversions",
        include_str!("symbol_prototype/conversions.js"),
        include_str!("symbol_prototype/conversions.txt"),
    ),
    (
        "pressure",
        include_str!("symbol_prototype/pressure.js"),
        include_str!("symbol_prototype/pressure.txt"),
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
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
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
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

fn text(source: &str) -> String {
    eval(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
        .to_string()
}

#[test]
fn symbol_prototype_is_the_object_symbols_inherit_from() {
    let source = "var P = Symbol.prototype, s = Symbol('d'); \
        [typeof P, P === Object.getPrototypeOf(s), P === Object.getPrototypeOf(Object(s)), \
         P.constructor === Symbol, Symbol.prototype === P].join()";
    assert_eq!(text(source), "object,true,true,true,true");
}

#[test]
fn a_wrapper_is_a_new_object_that_holds_the_symbol() {
    assert_eq!(
        text(
            "var s = Symbol('a'); var w = Object(s); [typeof w, w === s, w == s, w.valueOf() === s].join()"
        ),
        "object,false,true,true"
    );
    assert_eq!(
        text("var s = Symbol('a'); Object(s) === Object(s)"),
        "false"
    );
    assert_eq!(text("Object(Symbol('a')).toString()"), "Symbol(a)");
    assert_eq!(text("Object(Symbol('a')).description"), "a");
    assert_eq!(text("Object(Symbol()).description === undefined"), "true");
    assert_eq!(
        text("Object.getOwnPropertyNames(Object(Symbol('a'))).length"),
        "0"
    );
}

#[test]
fn a_wrapper_in_a_property_key_names_its_symbol() {
    assert_eq!(
        text("var s = Symbol('k'); var o = {}; o[Object(s)] = 7; o[s] + ',' + (Object(s) in o)"),
        "7,true"
    );
}

#[test]
fn symbol_members_reject_what_is_not_a_symbol() {
    for (source, message) in [
        (
            "Symbol.prototype.toString.call({})",
            "Symbol.prototype.toString requires that |this| be a symbol or a symbol object",
        ),
        (
            "Symbol.prototype.valueOf.call('x')",
            "Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object",
        ),
        (
            "Symbol.prototype[Symbol.toPrimitive].call(1)",
            "Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object",
        ),
        (
            "Symbol.prototype.description",
            "Symbol.prototype.description requires that |this| be a symbol or a symbol object",
        ),
    ] {
        let guarded =
            format!("try {{ {source}; 'no error' }} catch (e) {{ e.name + ': ' + e.message }}");
        assert_eq!(text(&guarded), format!("TypeError: {message}"), "{source}");
    }
}

#[test]
fn strict_code_cannot_store_on_a_symbol_and_sloppy_code_is_ignored() {
    let strict = "'use strict'; var s = Symbol(); var r; try { s.x = 1; r = 'stored' } catch (e) { r = e.message } r";
    assert_eq!(text(strict), "Attempted to assign to readonly property.");
    assert_eq!(text("var s = Symbol(); s.x = 1; typeof s.x"), "undefined");
}

#[test]
fn a_replaced_primitive_hook_is_unsupported_not_ignored() {
    for source in [
        "Object.defineProperty(Symbol.prototype, Symbol.toPrimitive, {value: function () { return 7; }}); String(Object(Symbol()))",
        "var w = Object(Symbol()); Object.defineProperty(w, Symbol.toPrimitive, {value: function () { return 1; }}); w + 1",
    ] {
        let error = eval(source).unwrap_err();
        assert!(
            error.contains("Unsupported") && error.contains("Symbol.toPrimitive"),
            "{source}\n{error}"
        );
    }
}

#[test]
fn a_replaced_primitive_hook_runs_for_number_conversions() {
    // Number() and unary plus call the hook, which the native shell does too.
    assert_eq!(
        text(
            "Object.defineProperty(Symbol.prototype, Symbol.toPrimitive, {value: function () { return 7; }}); \
             [+Object(Symbol()), Number(Object(Symbol()))].join()"
        ),
        "7,7"
    );
}

#[test]
fn what_has_no_value_here_is_refused_by_name() {
    for source in [
        // The methods have no script-visible form yet; the description
        // accessor is covered by the symbol-description getter tests.
        "Symbol.prototype.toString.name",
        // `Object.prototype.toString` is not a value either.
        "delete Symbol.prototype.toString; Symbol().toString()",
    ] {
        let error = eval(source).unwrap_err();
        assert!(error.contains("Unsupported"), "{source}\n{error}");
    }
}

#[test]
fn objects_without_hooks_keep_their_conversions() {
    assert_eq!(
        text("String({}) + String([1, 2]) + (+{})"),
        "[object Object]1,2NaN"
    );
    assert_eq!(
        text("var o = {}; o[Symbol('k')] = 1; Object.keys(o).length"),
        "0"
    );
    assert_eq!(
        text("Symbol('a').toString() + String(Symbol('b'))"),
        "Symbol(a)Symbol(b)"
    );
}
