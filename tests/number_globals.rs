// SPDX-License-Identifier: BSD-3-Clause
//! `parseInt`, `parseFloat`, `isNaN` and `isFinite`, and the same functions as
//! `Number.parseInt` and `Number.parseFloat`, which are the very same objects.
//! The text argument converts by `ToString` and the radix by `ToNumber`, in
//! that order and once each, running the hooks of an object as ordinary calls
//! into script; `isNaN` and `isFinite` convert their argument by `ToNumber`,
//! and `Number.isNaN` and `Number.isFinite` convert nothing. The functions are
//! values like any other: they can be replaced on the global object or on
//! `Number`, called through `call`, `apply` and `bind`, passed as callbacks or
//! spread, and each realm has its own.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test number_globals -- --ignored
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
        "order",
        include_str!("number_globals/order.js"),
        include_str!("number_globals/order.txt"),
    ),
    (
        "functions",
        include_str!("number_globals/functions.js"),
        include_str!("number_globals/functions.txt"),
    ),
    (
        "values",
        include_str!("number_globals/values.js"),
        include_str!("number_globals/values.txt"),
    ),
    (
        "realms",
        include_str!("number_globals/realms.js"),
        include_str!("number_globals/realms.txt"),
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

const MODULE_EXPECTED: &str = include_str!("number_globals/module.txt");

fn module_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/number_globals/module.js")
}

#[test]
fn a_module_sees_the_same_functions() {
    // A module is strict and has no `this`, and still reads the global
    // functions, converts with their hooks and lets `Number` be replaced.
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg("-m")
        .arg(module_path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), MODULE_EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn a_module_matches_native_jsc() {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    let out = Command::new(native_jsc())
        .arg("-m")
        .arg(module_path())
        .env("LD_LIBRARY_PATH", release)
        .output()
        .expect("native jsc starts");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), MODULE_EXPECTED);
}

#[test]
fn a_hook_runs_inside_the_budget() {
    let code = |source: &str, budget| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute(budget)
    };
    // A hook that never returns uses up the budget instead of hanging, for
    // the text, the radix and the number alike, and so does a loop of calls.
    for source in [
        "parseInt({ toString() { for (;;); } })",
        "parseInt('1', { valueOf() { for (;;); } })",
        "parseFloat({ toString() { for (;;); } })",
        "isNaN({ valueOf() { for (;;); } })",
        "isFinite({ valueOf() { for (;;); } })",
        "Number.parseInt({ toString() { for (;;); } })",
        "var o = { toString() { return '1'; } }; for (;;) { parseInt(o); parseFloat(o); }",
        "var f = isNaN, o = { valueOf() { return 1; } }; for (;;) { f(o); }",
    ] {
        assert!(
            matches!(
                code(source, 5_000),
                Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
    // The same hooks finish with room to spare.
    assert!(
        code(
            "parseInt({ toString() { return '7'; } }, { valueOf() { return 8; } })",
            5_000
        )
        .is_ok()
    );
}

#[test]
fn long_texts_convert_in_bounded_time() {
    // A hundred thousand digits overflow to infinity, as they do natively,
    // without a loop per digit in the script.
    assert_eq!(
        text(
            "String(parseInt('9'.repeat(100000))) + ',' + parseFloat('1'.repeat(100000)) + ',' + parseInt('z'.repeat(50000), 36)"
        ),
        "Infinity,Infinity,Infinity"
    );
    assert_eq!(
        text(
            "parseInt({ toString() { return '7'.repeat(200000); } }) + ',' + parseFloat('0.5' + 'x'.repeat(200000))"
        ),
        "Infinity,0.5"
    );
}

#[test]
fn a_call_with_a_constant_keeps_its_bytecode() {
    // A literal has no hooks, so the call to the host function converts
    // nothing in script: no object test, no conversion call.
    let script = compile(
        &"parseInt('12', 10); parseFloat('1.5'); isNaN(3); isFinite(4)"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let names: Vec<_> = jsc_rs::bytecode::instructions(&script.bytecode().bytes)
        .map(|op| op.unwrap().opcode().name)
        .collect();
    assert!(!names.contains(&"op_is_object"), "{names:?}");
    assert_eq!(
        names.iter().filter(|name| name.contains("call")).count(),
        4,
        "{names:?}"
    );
    // A parameter may be an object, so its call tests for one first.
    let script = compile(
        &"function f(a) { return parseInt(a) } f('1')"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let names: Vec<_> =
        jsc_rs::bytecode::instructions(&script.function_block(0).unwrap().bytecode().bytes)
            .map(|op| op.unwrap().opcode().name)
            .collect();
    assert!(names.contains(&"op_is_object"), "{names:?}");
}

#[test]
fn a_hook_may_collect_garbage_while_the_arguments_are_held() {
    assert_eq!(
        text(
            "var s = { toString() { for (var i = 0; i < 200; i++) { [i, { i }, 't' + i]; } return 'ff'; } };
             var r = { valueOf() { for (var i = 0; i < 200; i++) { [i, { i }, 'u' + i]; } return 16; } };
             parseInt(s, r) + ',' + parseFloat(s) + ',' + isNaN(r) + ',' + isFinite(s)"
        ),
        "255,NaN,false,false"
    );
}
