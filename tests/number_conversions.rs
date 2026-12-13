// SPDX-License-Identifier: BSD-3-Clause
//! `Number(x)` and unary `+` on objects. The argument converts as
//! `ToPrimitive` with the number hint says: `Symbol.toPrimitive` if it is
//! set, else `valueOf` and then `toString`, each an ordinary call into script
//! in that order, and a returned object moves on to the next step. A BigInt
//! converts for `Number()` and throws for `+`, a symbol throws for both, an
//! array converts through its join with the hooks of its elements, and the
//! hooks of a wrapper, a subclass instance and the super constructor
//! argument of a subclass of `Number` run the same way.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test number_conversions -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.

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
        include_str!("number_conversions/hooks.js"),
        include_str!("number_conversions/hooks.txt"),
    ),
    (
        "arrays",
        include_str!("number_conversions/arrays.js"),
        include_str!("number_conversions/arrays.txt"),
    ),
    (
        "subclasses",
        include_str!("number_conversions/subclasses.js"),
        include_str!("number_conversions/subclasses.txt"),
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

#[test]
fn nested_array_elements_use_the_string_hint() {
    assert_eq!(text("+[[{ toString() { return '9'; } }]]"), "9");
    assert_eq!(
        text("Number([[{ valueOf() { throw 'unexpected'; }, toString() { return '9'; } }]])"),
        "9"
    );
}

#[test]
fn the_hooks_of_an_element_of_the_array_itself_run() {
    assert_eq!(
        text(
            "var log = []; var r = +[{ toString() { log.push('t'); return '5'; } }]; r + log.join()"
        ),
        "5t"
    );
}

#[test]
fn a_hook_that_converts_itself_overflows_the_stack_as_it_does_natively() {
    assert_eq!(
        text(
            "var o = { valueOf() { return +this; } }; var r; try { +o; } catch (e) { r = e.name; } r"
        ),
        "RangeError"
    );
}

#[test]
fn a_symbol_or_bigint_result_follows_the_operator() {
    assert_eq!(
        text(
            "var r = []; \
             var big = { valueOf() { return 7n; } }, sym = { valueOf() { return Symbol(); } }; \
             r.push(Number(big)); \
             for (var f of [() => +big, () => +sym, () => Number(sym)]) { try { f(); } catch (e) { r.push(e.name); } } \
             r.join()"
        ),
        "7,TypeError,TypeError,TypeError"
    );
}
