// SPDX-License-Identifier: BSD-3-Clause
//! The bitwise and shift operators `&`, `|`, `^`, `<<`, `>>` and `>>>`, their
//! compound assignments and the unary `~`. When an operand is an object, the
//! left one converts by `ToPrimitive` with the number hint, which tries
//! `Symbol.toPrimitive`, then `valueOf`, then `toString`, as each an ordinary
//! call into script, and becomes a BigInt or a 32-bit integer, which throws for
//! a symbol. Only then does the right operand do the same, as the pinned
//! engine orders it. A BigInt mixed with anything but a BigInt is a TypeError
//! after both have converted, and so is `>>>` of a BigInt. The operands are
//! evaluated before either converts.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test bitwise_conversions -- --ignored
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
        include_str!("bitwise_conversions/order.js"),
        include_str!("bitwise_conversions/order.txt"),
    ),
    (
        "values",
        include_str!("bitwise_conversions/values.js"),
        include_str!("bitwise_conversions/values.txt"),
    ),
    (
        "realms",
        include_str!("bitwise_conversions/realms.js"),
        include_str!("bitwise_conversions/realms.txt"),
    ),
    (
        "proxies",
        include_str!("bitwise_conversions/proxies.js"),
        include_str!("bitwise_conversions/proxies.txt"),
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
fn a_proxy_without_hooks_converts_as_an_object() {
    // A proxy, a class and a native function give zero as they do natively.
    assert_eq!(text("(class K {}) | 1"), "1");
    assert_eq!(text("~Math.abs"), "-1");
    assert_eq!(text("2 & new Proxy({}, {})"), "0");
    assert_eq!(text("~new Proxy({}, {})"), "-1");
    // A revoked proxy and a throwing hook still throw.
    assert_eq!(
        text(
            "var p = Proxy.revocable({}, {}); p.revoke(); p = p.proxy; try { ~p; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "TypeError: Proxy has already been revoked. No more operations are allowed to be performed on it"
    );
    assert_eq!(
        text(
            "var p = new Proxy({}, { get() { throw new EvalError('trap'); } }); try { ~p; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "EvalError: trap"
    );
    // A proxy with hooks of its own converts through them.
    assert_eq!(
        text(
            "var p = new Proxy({ valueOf() { return 6; } }, {}); (p & 3) + ',' + (p << 2) + ',' + ~p"
        ),
        "2,24,-7"
    );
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
        "({ valueOf() { for (;;); } }) | 1",
        "~{ valueOf() { for (;;); } }",
        "var o = { valueOf() { return 1; } }; for (;;) { o & 2; }",
        "var o = { valueOf() { return 1; } }; for (;;) { ~o; o >>> 1; }",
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
    assert!(code("var o = { valueOf() { return 1; } }; o << 2; ~o", 5_000).is_ok());
}

#[test]
fn a_hook_may_collect_garbage_while_the_operands_are_held() {
    // Both converted primitives live in the frame while the right hook runs.
    assert_eq!(
        text(
            "var l = { valueOf() { return 2n ** 100n + 5n; } };
             var r = { valueOf() { for (var i = 0; i < 200; i++) { [i, { i }, 's' + i]; } return 3n; } };
             String(l & r) + ',' + String(l >> r)"
        ),
        "1,158456325028528675187087900672"
    );
}

#[test]
fn bitwise_operations_of_parameters_keep_their_graph() {
    // The conversion runs in a frame of the interpreter, so the function that
    // computes keeps one bare operation per operator and the dataflow graph
    // sees nothing it did not see before, and a number loop takes no new
    // instruction.
    use jsc_rs::dfg::NodeKind;
    let source = "function f(a, b) { return ~((a & b) << (a >>> 1)) } f(1, 2)";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    script.execute(1_000).unwrap();
    let graph = jsc_rs::dfg::build_function_graph(&script, 0).unwrap();
    let kinds: Vec<_> = graph.nodes.iter().map(|node| node.kind).collect();
    for wanted in [
        |kind: &NodeKind| matches!(kind, NodeKind::ValueBitwise(_)),
        |kind: &NodeKind| matches!(kind, NodeKind::ValueShift(_)),
        |kind: &NodeKind| matches!(kind, NodeKind::ValueBitNot),
    ] {
        assert!(kinds.iter().any(wanted), "{kinds:?}");
    }
    assert_eq!(
        text("function f(a, b) { return ~((a & b) << 1) } f({ valueOf() { return 7; } }, 4)"),
        "-9"
    );
    assert_eq!(
        text(
            "var n = 0; for (var i = 1; i < 1000; i++) { n += (i & 255) ^ (i >> 3) | (i << 2 & 1023) + (i >>> 1) + ~i; } n"
        ),
        "313015"
    );
}
