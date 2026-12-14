// SPDX-License-Identifier: BSD-3-Clause
//! `a + b`, `a += b` and the substitutions of an untagged template literal.
//! Both operands of an addition are evaluated first, and then the left one and
//! the right one convert in that order, as `ToPrimitive` with the default hint
//! says: `Symbol.toPrimitive` if it is set, else `valueOf` and then `toString`,
//! each an ordinary call into script, where a returned object moves on to the
//! next step and no result throws. A Date reads the default hint as the string
//! hint. Then a string on either side concatenates, a symbol throws, a BigInt
//! mixed with a number throws, and anything else adds. A template substitution
//! converts with the string hint, and throws for a symbol, whether it was the
//! value or what a hook returned.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test addition_conversions -- --ignored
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
        "plus",
        include_str!("addition_conversions/plus.js"),
        include_str!("addition_conversions/plus.txt"),
    ),
    (
        "compound",
        include_str!("addition_conversions/compound.js"),
        include_str!("addition_conversions/compound.txt"),
    ),
    (
        "frames",
        include_str!("addition_conversions/frames.js"),
        include_str!("addition_conversions/frames.txt"),
    ),
    (
        "template",
        include_str!("addition_conversions/template.js"),
        include_str!("addition_conversions/template.txt"),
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

#[cfg(not(feature = "system-icu"))]
fn refused(source: &str, what: &str) {
    let error = eval(source).expect_err(source);
    assert!(
        error.contains("Unsupported") && error.contains(what),
        "{source}\n{error}"
    );
}

#[test]
fn a_value_converts_to_text_as_it_does_natively() {
    assert_eq!(
        text("Math.abs + 1"),
        "function abs() {\n    [native code]\n}1"
    );
    assert_eq!(
        text("(function () {}).bind(null) + ''"),
        "function () {\n    [native code]\n}"
    );
    assert_eq!(text("new Proxy({}, {}) + 1"), "[object Object]1");
    assert_eq!(text("`${new Proxy({}, {})}`"), "[object Object]");
    // A revoked proxy and a throwing hook still throw.
    assert_eq!(
        text(
            "var p = Proxy.revocable({}, {}); p.revoke(); p = p.proxy; try { p + 1; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "TypeError: Proxy has already been revoked. No more operations are allowed to be performed on it"
    );
    assert_eq!(
        text(
            "var p = new Proxy({}, { get() { throw new EvalError('trap'); } }); try { p + 1; 'no throw' } catch (e) { e.constructor.name + ': ' + e.message }"
        ),
        "EvalError: trap"
    );
    // One that answers every conversion step has no default left to read.
    assert_eq!(
        text(
            "var p = new Proxy({}, { get(t, k) { return k === 'valueOf' ? () => 5 : undefined; } }); p + 1"
        ),
        "6"
    );
}

#[test]
fn the_other_operators_observe_the_hooks_too() {
    // Every unary and binary operator converts through the hooks of an
    // object, in a frame of its own.
    assert_eq!(
        text(
            "var o = {}; o[Symbol.toPrimitive] = function () { return 3; }; [-o, +o, o * 2, o | 4, ~o, o < 4].join()"
        ),
        "-3,3,6,7,-4,true"
    );
}

#[test]
fn a_tagged_template_preserves_the_substitution() {
    assert_eq!(text("function tag(s, v) { return v; } tag`a${1}b`"), "1");
}

#[cfg(not(feature = "system-icu"))]
#[test]
fn a_date_needs_a_time_zone_this_build_does_not_have() {
    refused("new Date(0) + 1", "op_call");
    refused("`${new Date(0)}`", "op_call");
    // A hook that answers first leaves the Date alone.
    assert_eq!(
        text(
            "var d = new Date(0); Object.defineProperty(d, Symbol.toPrimitive, { value: () => 'own' }); d + '!'"
        ),
        "own!"
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn a_date_adds_as_its_string() {
    // Date.prototype[Symbol.toPrimitive] reads the default hint as the string
    // hint, so a valueOf the script gave the Date does not run.
    let relations = "var d = new Date(0), s = String(d); d.valueOf = function () { return 7; }; \
        [d + 1 === s + '1', 1 + d === '1' + s, `${d}` === s, (d += 'x') === s + 'x'].join()";
    assert_eq!(text(relations), "true,true,true,true");
}

#[test]
fn an_addition_of_parameters_keeps_a_bare_op_add() {
    // The conversion runs in a frame of the interpreter, so the function that
    // adds holds nothing the dataflow graph cannot read.
    let source = "function f(a, b) { return a + b } f(1, 2)";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    script.execute(1_000).unwrap();
    let graph = jsc_rs::dfg::build_function_graph(&script, 0).unwrap();
    let adds = graph
        .nodes
        .iter()
        .filter(|node| node.kind == jsc_rs::dfg::NodeKind::ValueAdd)
        .count();
    assert_eq!(adds, 1);
    // The same function still converts an object it is given.
    assert_eq!(
        text("function f(a, b) { return a + b } f({ valueOf() { return 4; } }, 1)"),
        "5"
    );
}
