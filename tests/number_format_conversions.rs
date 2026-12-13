// SPDX-License-Identifier: BSD-3-Clause
//! `Number.prototype.toFixed`, `toExponential`, `toPrecision` and `toString`.
//! The digits, precision or radix converts by `ToIntegerOrInfinity`, which runs
//! the hooks of an object as ordinary calls into script, once, after the
//! receiver was checked to be a number and before the range of the value is
//! tested or a non-finite receiver returns its text. The methods are values
//! like any other: they can be replaced on `Number.prototype`, called through
//! `call`, `apply` and `bind`, passed as callbacks, and each realm has its own.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test number_format_conversions -- --ignored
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
        include_str!("number_format_conversions/order.js"),
        include_str!("number_format_conversions/order.txt"),
    ),
    (
        "functions",
        include_str!("number_format_conversions/functions.js"),
        include_str!("number_format_conversions/functions.txt"),
    ),
    (
        "values",
        include_str!("number_format_conversions/values.js"),
        include_str!("number_format_conversions/values.txt"),
    ),
    (
        "realms",
        include_str!("number_format_conversions/realms.js"),
        include_str!("number_format_conversions/realms.txt"),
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
fn a_hook_runs_inside_the_budget() {
    let code = |source: &str, budget| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(budget)
    };
    // A hook that never returns uses up the budget instead of hanging, for
    // each method, for a call by name, through `call`, `apply` and `bind`, and
    // for a loop of calls.
    for source in [
        "(1.5).toFixed({ valueOf() { for (;;); } })",
        "(1.5).toExponential({ valueOf() { for (;;); } })",
        "(1.5).toPrecision({ valueOf() { for (;;); } })",
        "(255).toString({ valueOf() { for (;;); } })",
        "Number.prototype.toFixed.call(1.5, { valueOf() { for (;;); } })",
        "Number.prototype.toPrecision.apply(1.5, [{ toString() { for (;;); } }])",
        "Number.prototype.toExponential.bind(1.5, { valueOf() { for (;;); } })()",
        "NaN.toPrecision({ valueOf() { for (;;); } })",
        "var o = { valueOf() { return 1; } }; for (;;) { (1.5).toFixed(o); (2.5).toPrecision(o); }",
        "var f = Number.prototype.toString, o = { valueOf() { return 2; } }; for (;;) { f.call(5, o); }",
        // The hook calls the method again, without end.
        "var o = { valueOf() { return (1.5).toFixed(o).length; } }; (2.5).toFixed(o)",
    ] {
        assert!(
            matches!(
                code(source, 5_000),
                Err(jsc_rs::interpreter::Error::BudgetExceeded(_)
                    | jsc_rs::interpreter::Error::StackOverflow)
            ),
            "{source}"
        );
    }
    // The same hooks finish with room to spare.
    assert!(
        code(
            "(1.5).toFixed({ valueOf() { return 1; } }); (1.5).toPrecision({ valueOf() { return 2; } })",
            200_000
        )
        .is_ok()
    );
}

#[test]
fn a_hook_may_collect_garbage_while_the_receiver_is_held() {
    assert_eq!(
        text(
            "var d = { valueOf() { for (var i = 0; i < 200; i++) { [i, { i }, 't' + i]; } return 2; } };
             var r = { valueOf() { for (var i = 0; i < 200; i++) { [i, { i }, 'u' + i]; } return 16; } };
             var n = new Number(255.5);
             [n.toFixed(d), n.toPrecision(d), (255).toExponential(d), (255).toString(r)].join()"
        ),
        "255.50,2.6e+2,2.55e+2,ff"
    );
}

#[test]
fn a_fractional_general_radix_formats_exactly() {
    // Radices that are not powers of two repeat or round to the shortest
    // prefix that parses back to the same binary64.
    assert_eq!(
        text("(1.5).toString(3)"),
        "1.111111111111111111111111111111111"
    );
    assert_eq!(
        text("(2.5).toString({ valueOf() { return 3; } })"),
        "2.111111111111111111111111111111112"
    );
    assert_eq!(
        text("Number.prototype.toString.call(0.1, 7)"),
        "0.04620462046204620463"
    );
    assert_eq!(text("(0.5).toString(19)"), "0.999999999999a");
    assert_eq!(text("(-123.456).toString(36)"), "-3f.gez4w97ry");
    assert_eq!(
        text("(Number.MIN_VALUE).toString(3)"),
        format!("0.{}2", "0".repeat(677))
    );
}

#[test]
fn a_fractional_power_of_two_radix_formats_exactly() {
    assert_eq!(text("(0.5).toString(2)"), "0.1");
    assert_eq!(text("(0.1).toString(16)"), "0.1999999999999a");
    assert_eq!(text("(-255.5).toString(4)"), "-3333.2");
    assert_eq!(
        text("(Number.MIN_VALUE).toString(32)"),
        format!("0.{}2", "0".repeat(214))
    );
}

#[test]
fn decimal_fast_paths_are_visible_in_scripts() {
    // Ordinary script conversions exercise the checked decimal fast paths
    // through the real interpreter while keeping the exact results.
    assert_eq!(text("String(1234567)"), "1234567");
    assert_eq!(text("(1234567).toFixed(2)"), "1234567.00");
    assert_eq!(text("(0.1).toFixed(2)"), "0.10");
    assert_eq!(text("(1.005).toFixed(2)"), "1.00");
    assert_eq!(text("(123.456).toPrecision(4)"), "123.5");
    assert_eq!(text("(1.5).toExponential(2)"), "1.50e+0");
    assert_eq!(text("(0.5).toExponential()"), "5e-1");
    assert_eq!(text("(1e21).toString()"), "1e+21");
    assert_eq!(text("(5e-324).toString()"), "5e-324");
    assert_eq!(
        text("[1.5, 0.1, 1e20, -2.25].map(String).join('|')"),
        "1.5|0.1|100000000000000000000|-2.25"
    );
}

#[test]
fn a_large_integer_radix_formats_exactly() {
    assert_eq!(
        text("(2 ** 128).toString(16)"),
        format!("1{}", "0".repeat(32))
    );
    assert_eq!(
        text("(-(2 ** 128)).toString(36)"),
        "-f5lxx1zz5pnorynqglhzmsp34"
    );
}

#[test]
fn a_missing_function_is_reported_after_the_arguments() {
    // A deleted method or a non-number receiver is an ordinary missing
    // function: its arguments are evaluated and never converted.
    assert_eq!(
        text(
            "var log = [], d = Object.getOwnPropertyDescriptor(Number.prototype, 'toFixed');
             delete Number.prototype.toFixed;
             var o = { valueOf() { log.push('hook'); return 1; } }, r;
             try { (1.5).toFixed((log.push('arg'), o)); } catch (e) { r = e.name; }
             try { 'x'.toPrecision(o); } catch (e) { r += e.name; }
             Object.defineProperty(Number.prototype, 'toFixed', d);
             r + log"
        ),
        "TypeErrorTypeErrorarg"
    );
}
