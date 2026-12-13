// SPDX-License-Identifier: BSD-3-Clause
//! `String(x)`, `new String(x)` and classes that extend `String`. The argument
//! converts as `ToPrimitive` with the string hint says: `Symbol.toPrimitive`
//! if it is set, else `toString` and then `valueOf`, each an ordinary call
//! into script in that order, and a returned object moves on to the next step.
//! A symbol that a hook returns throws, while `String(symbol)` describes the
//! symbol and `new String(symbol)` throws. An array converts through its join
//! with the hooks of its elements. `new.target` picks the prototype of the
//! wrapper, whether the constructor is reached with `new`, with `super(...)`
//! in a derived class, by default or with spread, or through
//! `Reflect.construct`.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_conversions -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! What the fixtures leave out stops with an explicit unsupported error, and
//! the tests below pin each of those.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "hooks",
        include_str!("string_conversions/hooks.js"),
        include_str!("string_conversions/hooks.txt"),
    ),
    (
        "constructors",
        include_str!("string_conversions/constructors.js"),
        include_str!("string_conversions/constructors.txt"),
    ),
    (
        "reflect",
        include_str!("string_conversions/reflect.js"),
        include_str!("string_conversions/reflect.txt"),
    ),
    (
        "subclasses",
        include_str!("string_conversions/subclasses.js"),
        include_str!("string_conversions/subclasses.txt"),
    ),
];

/// The program for each `show(...)` line of `script`, led by its preamble.
fn cases(script: &str) -> Vec<String> {
    let preamble: Vec<&str> = script
        .lines()
        .filter(|line| !line.starts_with("show("))
        .collect();
    script
        .lines()
        .filter(|line| line.starts_with("show("))
        .map(|line| format!("{}\n{line}\n", preamble.join("\n")))
        .collect()
}

fn run_cases(script: &str, run: fn(&str) -> String) -> String {
    cases(script).iter().map(|case| run(case)).collect()
}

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
        assert_eq!(run_cases(script, run_ours), *expected, "{name}");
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
        let native = run_cases(script, run_native);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_cases(script, run_ours), native, "{name}");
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

fn refused(source: &str, what: &str) {
    let error = eval(source).expect_err(source);
    assert!(
        error.contains("Unsupported") && error.contains(what),
        "{source}\n{error}"
    );
}

#[test]
fn script_functions_keep_source_text() {
    assert_eq!(
        text("String(function () { return 1; })"),
        "function () { return 1; }"
    );
    assert_eq!(
        text("[function () {}].map(String).join()"),
        "function () {}"
    );
    assert_eq!(text("new String(class K {}).valueOf()"), "class K {}");
}

#[test]
fn a_proxy_is_converted_through_its_traps() {
    assert_eq!(text("String(new Proxy({}, {}))"), "[object Object]");
    assert_eq!(text("String(new Proxy([1, [2]], {}))"), "1,2");
    assert_eq!(
        text(
            "var log = []; String(new Proxy({}, { get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r) } })); log.join()"
        ),
        "Symbol(Symbol.toPrimitive),toString,Symbol(Symbol.toStringTag)"
    );
    assert_eq!(text("new String(new Proxy([1], {})).length"), "1");
}

#[test]
fn a_call_the_compiler_cannot_see_still_runs_the_hooks() {
    // `map` calls String with the element as its argument.
    assert_eq!(
        text("[{ toString() { return 'x'; } }].map(String).join()"),
        "x"
    );
    assert_eq!(
        text("var a = [1]; a.join = function () { return 'j'; }; [a].map(String).join()"),
        "j"
    );
    assert_eq!(
        text("[1, 'a', null, [2, 3], {}].map(String).join('|')"),
        "1|a|null|2,3|[object Object]"
    );
}

#[test]
fn a_string_wrapper_has_a_limit() {
    refused("new String('y'.repeat(16385))", "string wrapper");
    refused(
        "new String({ toString() { return 'z'.repeat(30000); } })",
        "string wrapper",
    );
    assert_eq!(
        text("String({ toString() { return 'z'.repeat(30000); } }).length"),
        "30000"
    );
}

#[test]
fn a_date_string_uses_the_local_zone() {
    #[cfg(feature = "system-icu")]
    assert_eq!(text("let d=new Date(0);String(d)===d.toString()"), "true");
    #[cfg(not(feature = "system-icu"))]
    refused("String(new Date(0))", "op_call");
}

#[test]
fn a_boxed_symbol_is_not_the_primitive_symbol() {
    // The primitive symbol describes itself. A boxed one reaches the hook that
    // returns the symbol, which ToString refuses, and new String refuses both.
    assert_eq!(
        text(
            "var r = [String(Symbol('d'))]; \
             for (var f of [() => String(Object(Symbol('w'))), () => new String(Symbol('d')), () => new String(Object(Symbol('w')))]) { \
               try { f(); } catch (e) { r.push(e.name); } } \
             r.join()"
        ),
        "Symbol(d),TypeError,TypeError,TypeError"
    );
}
