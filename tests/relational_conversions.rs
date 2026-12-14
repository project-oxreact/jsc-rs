// SPDX-License-Identifier: BSD-3-Clause
//! The relational operators `<`, `<=`, `>` and `>=`. When either operand is an
//! object, both convert by `ToPrimitive` with the number hint, the left one
//! first whichever operator it is, which tries `Symbol.toPrimitive`, then
//! `valueOf`, then `toString`, as each an ordinary call into script. Two
//! strings then compare by their code units and anything else by number or
//! BigInt, where a symbol throws and NaN makes every comparison false. The
//! operands are evaluated before either converts.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test relational_conversions -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! The compiler emits `op_less` and the other comparisons followed by a
//! branch; the fused compare and branch instructions, which this interpreter
//! also converts for, are run with real hooks by a unit test of the compiler.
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
        include_str!("relational_conversions/order.js"),
        include_str!("relational_conversions/order.txt"),
    ),
    (
        "values",
        include_str!("relational_conversions/values.js"),
        include_str!("relational_conversions/values.txt"),
    ),
    (
        "realms",
        include_str!("relational_conversions/realms.js"),
        include_str!("relational_conversions/realms.txt"),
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
fn a_value_converts_to_text_as_it_does_natively() {
    // The source of a class and of a native function, and the default string
    // of a proxy, convert to text as they do natively.
    assert_eq!(text("(class K {}) < 'x'"), "true");
    assert_eq!(text("Math.abs >= 'x'"), "false");
    assert_eq!(text("'x' > new Proxy({}, {})"), "true");
    // A revoked proxy and a throwing hook still throw.
    assert_eq!(
        text(
            "var p = Proxy.revocable({}, {}); p.revoke(); p = p.proxy; try { 'x' > p; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "TypeError: Proxy has already been revoked. No more operations are allowed to be performed on it"
    );
    assert_eq!(
        text(
            "var p = new Proxy({}, { get() { throw new EvalError('trap'); } }); try { 'x' > p; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "EvalError: trap"
    );
    // A proxy with hooks of its own converts through them.
    assert_eq!(
        text("var p = new Proxy({ valueOf() { return 5; } }, {}); (p > 4) + ',' + (p <= 4)"),
        "true,false"
    );
}

#[test]
fn a_date_orders_by_its_time_value_without_a_time_zone() {
    // The number hint of a Date is its time value, so no text is formatted.
    assert_eq!(text("new Date(5) < new Date(6)"), "true");
    assert_eq!(text("new Date(0) < 'x'"), "false");
}

#[test]
fn a_hook_runs_inside_the_budget() {
    let code = |source: &str, budget| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute(budget)
    };
    // A hook that never returns uses up the budget instead of hanging, and
    // so does a loop that converts again and again.
    for source in [
        "({ valueOf() { for (;;); } }) < 1",
        "var o = { valueOf() { return 1; } }; for (;;) { o >= 0; }",
        "var o = { valueOf() { return 1; } }; for (;;) { if (o <= 2) continue; }",
    ] {
        assert!(
            matches!(
                code(source, 5_000),
                Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
    // The same hook finishes with room to spare.
    assert!(code("var o = { valueOf() { return 1; } }; o < 2", 5_000).is_ok());
}

#[test]
fn a_comparison_of_parameters_keeps_its_graph() {
    // The conversion runs in a frame of the interpreter, so the function that
    // compares keeps one bare comparison and the dataflow graph sees nothing
    // it did not see before, and a number loop takes no new instruction.
    let source = "function f(a, b) { return a < b } f(1, 2)";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    script.execute(1_000).unwrap();
    let graph = jsc_rs::dfg::build_function_graph(&script, 0).unwrap();
    let kinds: Vec<_> = graph.nodes.iter().map(|node| node.kind).collect();
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, jsc_rs::dfg::NodeKind::Relational(_))),
        "{kinds:?}"
    );
    assert_eq!(
        text("function f(a, b) { return a < b } f({ valueOf() { return 3; } }, 4)"),
        "true"
    );
    assert_eq!(
        text(
            "var n = 0; for (var i = 0; i < 1000; i++) { if (i >= 990) n++; if (i > 10 && i <= 20) n++; } n"
        ),
        "20"
    );
}
