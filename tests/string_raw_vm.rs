// SPDX-License-Identifier: BSD-3-Clause
//! `String.raw` in compiled scripts: array-like raw segments, substitutions,
//! coercion, length, errors, lone surrogates and limits, with a bounded live
//! differential run against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test string_raw_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(1_000_000).unwrap()
}

/// The expected string value of a completion.
fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

/// The completion's string, encoded as comma-separated hex code units so lone
/// surrogates survive the comparison.
fn units(source: &str) -> String {
    match value(source) {
        RuntimeValue::String(units) => units
            .iter()
            .map(|unit| format!("{unit:04x}"))
            .collect::<Vec<_>>()
            .join(","),
        other => format!("{other:?}"),
    }
}

/// The completion of `source`, or the caught exception's name.
fn value_or_error_name(source: &str) -> RuntimeValue {
    script(&format!("try {{ {source} }} catch (e) {{ e.name }}"))
        .execute_value(1_000_000)
        .unwrap()
}

#[test]
fn segments_and_substitutions_interleave() {
    assert_eq!(
        value(r#"String.raw({raw: ["a","b","c"]}, 1, 2)"#),
        text("a1b2c")
    );
    assert_eq!(value(r#"String.raw({raw: []})"#), text(""));
    assert_eq!(value(r#"String.raw({raw: ["x"]}, "y")"#), text("x"));
    assert_eq!(value(r#"String.raw({raw: ["x","y"]}, "z")"#), text("xzy"));
    // Fewer substitutions than segments: the tail segments still append.
    assert_eq!(
        value(r#"String.raw({raw: ["a","b","c"]}, 1)"#),
        text("a1bc")
    );
    // More substitutions than segments: the extras are ignored.
    assert_eq!(value(r#"String.raw({raw: ["a"]}, 1, 2, 3)"#), text("a"));
    assert_eq!(
        value(r#"String.raw({raw: ["a","b","c"]}, 1)"#),
        text("a1bc")
    );
    // Extra arguments beyond length are not read at all.
    assert_eq!(
        value(r#"String.raw({raw: ["p","q","r"], length: 2}, "Z")"#),
        text("pZqr")
    );
    assert_eq!(
        value(r#"String.raw({raw: ["p","q"], length: 5}, "Z","Y","W","V")"#),
        text("pZq")
    );
    // ToLength of the raw length: fractions truncate, negatives clamp to 0.
    assert_eq!(
        value(r#"String.raw({raw: ["a","b"], length: 2.5}, 9)"#),
        text("a9b")
    );
    assert_eq!(value(r#"String.raw({raw: ["a"], length: -1})"#), text("a"));
    assert_eq!(
        value(r#"String.raw({raw: ["a","b"], length: 0})"#),
        text("ab")
    );
    // A string `raw` reads its index characters and its own length.
    assert_eq!(value(r#"String.raw({raw: "abc"})"#), text("abc"));
}

#[test]
fn coercion_and_errors() {
    for (source, expected) in [
        ("String.raw(null)", "TypeError"),
        ("String.raw(undefined)", "TypeError"),
        ("String.raw()", "TypeError"),
        ("String.raw({})", "TypeError"),
        ("String.raw({raw: null})", "TypeError"),
        ("String.raw({raw: undefined})", "TypeError"),
        // A symbol template is not converted: it fails the `raw` lookup.
        ("String.raw(Symbol())", "TypeError"),
        // A symbol substitution only throws when the loop reaches it.
        ("String.raw({raw: [Symbol(\"s\"), \"b\"]})", "TypeError"),
    ] {
        assert_eq!(value_or_error_name(source), text(expected), "{source}");
    }
    // Unused substitutions are never converted, even symbols.
    assert_eq!(
        value(r#"String.raw({raw: ["a"]}, 1, 2, Symbol())"#),
        text("a")
    );
    assert_eq!(
        value(r#"String.raw({raw: ["a","b"]}, "x", Symbol())"#),
        text("axb")
    );
    // The exact template error message takes the raw-null path for a symbol.
    assert_eq!(
        script("try { String.raw(Symbol()) } catch (e) { e.message }")
            .execute_value(10_000)
            .unwrap(),
        text("String.raw requires template.raw not be null or undefined")
    );
    // The exact reference messages.
    assert_eq!(
        script("try { String.raw(null) } catch (e) { e.message }")
            .execute_value(10_000)
            .unwrap(),
        text("String.raw requires template not be null or undefined")
    );
    assert_eq!(
        script("try { String.raw({}) } catch (e) { e.message }")
            .execute_value(10_000)
            .unwrap(),
        text("String.raw requires template.raw not be null or undefined")
    );
    // Segments and substitutions convert with ToString.
    assert_eq!(value(r#"String.raw({raw: [1, 2, 3]})"#), text("123"));
    assert_eq!(
        value(r#"String.raw({raw: [null, undefined, true, 5]}, 0)"#),
        text("null0undefinedtrue5")
    );
}

#[test]
fn inherited_keys_and_holes() {
    // `raw` and the indexed segments are ordinary property reads: inherited
    // keys resolve through the prototype chain.
    assert_eq!(
        value(r#"var p = {raw: ["a","b"]}; var t = Object.create(p); String.raw(t, "Z")"#),
        text("aZb")
    );
    // An array with holes stringifies the missing segments as "undefined".
    assert_eq!(
        value(r#"var a = ["x","y"]; a.length = 4; String.raw({raw: a, length: 4}, "S","T","U")"#),
        text("xSyTundefinedUundefined")
    );
    // length wider than the segments reads holes; narrower truncates.
    assert_eq!(
        value(r#"String.raw({raw: ["a","b","c"], length: 2}, "Z")"#),
        text("aZbc")
    );
    // length coerces with ToNumber, including a numeric string.
    assert_eq!(
        value(r#"String.raw({raw: ["a","b"], length: "3"}, "Z","Y","W")"#),
        text("aZb")
    );
}

#[test]
fn segment_and_substitution_order_is_observed() {
    // Argument evaluation happens before the call, so the substitutions' side
    // effects precede every read String.raw does: sub0, sub1, then length,
    // segment 0, segment 1.
    let source = r#"
        var order = [];
        var raw = { raw: ["a","b"] };
        Object.defineProperty(raw, "length", { get() { order.push("len"); return 2 } });
        var r = String.raw(raw, (order.push("sub0"), "Z"), (order.push("sub1"), "Y"));
        r + "|" + order.join(",")
    "#;
    assert_eq!(value(source), text("aZb|sub0,sub1"));
    // A symbol in a reached substitution throws after the segment before it
    // was read and appended.
    let source = r#"
        var order = [];
        var raw = { raw: ["a","b"], length: 2 };
        try { String.raw(raw, (order.push("sub0"), Symbol())) }
        catch (e) { order.push(e.name) }
        order.join(",")
    "#;
    assert_eq!(value(source), text("sub0,TypeError"));
}

#[test]
fn lone_surrogates_pass_through() {
    // Segments and substitutions keep lone surrogates; only the concatenation
    // is raw.
    assert_eq!(
        units(r#"String.raw({raw: ["\ud800","x"]}, "\udc00")"#),
        "d800,dc00,0078"
    );
    assert_eq!(
        units(r#"String.raw({raw: ["\ud800","\udc00"]})"#),
        "d800,dc00"
    );
    assert_eq!(
        units(r#"String.raw({raw: ["a","b"]}, "\ud800", "\udc00x")"#),
        "0061,d800,0062"
    );
    // A hole in an array segment stringifies as "undefined", as in the
    // reference's raw->get(index) fallback.
    assert_eq!(
        value(r#"var a = ["x"]; a.length = 3; String.raw({raw: a, length: 3}, "S")"#),
        text("xSundefinedundefined")
    );
    assert_eq!(
        value(r#"var a = []; a[1] = "y"; String.raw({raw: a, length: 2})"#),
        text("undefinedy")
    );
}

#[test]
fn result_is_bounded_by_the_host_limit() {
    // 2^24 code units is the host string limit; one more segmented unit over
    // it is refused rather than truncated.
    let ok = r#"var h = {raw: []}; for (var j = 0; j < 24; j++) h.raw.push("x");
        String.raw(h).length"#;
    assert_eq!(value(ok), jsc_rs::values::ValueBits::from_i32(24).into());
    // One more code unit over the host limit is refused, not truncated.
    let over = r#"var one = "x".repeat((1 << 24) - 1);
        String.raw({raw: ["a", "b"], length: 2}, one)"#;
    assert!(matches!(
        script(over).execute_value(10_000_000),
        Err(jsc_rs::interpreter::Error::StringLimit)
    ));
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str) -> std::ffi::OsString {
    std::env::var_os(name).unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn run_shell(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg("30s").arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run the shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The corpus: fixed raw shapes and seeded random templates, each reported as
/// hex code units and as length. The native shell reads `-e` bytes as Latin-1,
/// so every non-ASCII unit is a `\uXXXX` escape.
const CORPUS: &str = r#"
function units(s) {
    let r = '';
    for (let i = 0; i < s.length; i++) {
        if (i) r += ',';
        r += s.charCodeAt(i).toString(16);
    }
    return r || '-';
}
function r(template, subs) {
    try {
        if (subs.length === 0) return units(String.raw(template));
        if (subs.length === 1) return units(String.raw(template, subs[0]));
        if (subs.length === 2) return units(String.raw(template, subs[0], subs[1]));
        if (subs.length === 3) return units(String.raw(template, subs[0], subs[1], subs[2]));
        return units(String.raw(template, subs[0], subs[1], subs[2], subs[3], subs[4]));
    }
    catch (e) { return e.name + ': ' + e.message }
}
let pool = [
    {raw: []},
    {raw: ['a']},
    {raw: ['a','b','c']},
    {raw: ['a','b']},
    {raw: ['\ud800','x']},
    {raw: ['x'], length: 3},
    {raw: ['a','b'], length: 1},
    {raw: ['a','b'], length: 5},
    {raw: 'abc'},
    {raw: [1, 2.5, null, true]},
    {raw: ['\ud800\udc00', '\udc00\ud800']},
    {raw: ['p','q','r'], length: 2},
    {raw: ['a','b'], length: 2.5},
];
let subs = [[], [1], ['\ud800'], [1, '\udc00x'], ['Z','Y','W','V'], [null, undefined, true, 0]];
for (let i = 0; i < pool.length; ++i)
    for (let j = 0; j < subs.length; ++j)
        print('fixed', i, j, r(pool[i], subs[j]));
// Errors.
print('err', r(null, []), r(undefined, []), r({}, []), r({raw: null}, []), r({raw: 5}, []), r('x', []), r(Symbol('t'), []));
print('err2', r({raw: ['a','b']}, [Symbol()]), r({raw: ['a','b','c']}, [1, Symbol()]), r({raw: [Symbol('s'), 'b']}, []));
// Unused substitutions are never converted.
print('unused', r({raw: ['a']}, [1, 2, Symbol()]), r({raw: ['a','b']}, ['x', Symbol()]));
// Inherited raw and holes.
print('inh', String.raw(Object.create({raw: ['a','b']}), 'Z'));
let holes = ['x','y']; holes.length = 4;
print('holes', units(String.raw({raw: holes, length: 4}, 'S','T','U')));
// Seeded random templates: bounded segment count and substitutions.
let seed = 777001;
function rnd() { seed = (Math.imul(seed, 1664525) + 1013904223) | 0; return (seed >>> 0) / 4294967296; }
let pieces = ['a', 'bc', '\ud800', '\udc00', '\ud83d\ude00', '', 'Z', '9'];
for (let i = 0; i < 300; ++i) {
    let n = 1 + Math.floor(rnd() * 5);
    let raw = [];
    for (let j = 0; j < n; ++j) raw.push(pieces[Math.floor(rnd() * pieces.length)]);
    let t = {raw: raw};
    if (rnd() < 0.3) t.length = Math.floor(rnd() * (n + 3));
    let sc = Math.floor(rnd() * 5);
    let ss = [];
    for (let j = 0; j < sc; ++j) ss.push(pieces[Math.floor(rnd() * pieces.length)]);
    print('rand', i, r(t, ss), raw.length);
}
// A large but bounded raw array.
let big = {raw: []}; for (let j = 0; j < 1000; ++j) big.raw.push('k');
print('big', String.raw(big).length, units(String.raw(big).slice(0, 3)));
"#;

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_string_raw_corpus() {
    let native = required("NATIVE_JSC");
    let release = required("WEBKIT_RELEASE");
    let lib = PathBuf::from(&release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    // 13 fixed shapes by 6 substitution lists, 4 error/holes lines, 300 seeded, 1 big.
    let expected_lines = 384;
    let expected = run_shell(&native, Some(&lib), CORPUS);
    let actual = run_shell(env!("CARGO_BIN_EXE_jsc").as_ref(), None, CORPUS);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    assert_eq!(expected.lines().count(), expected_lines, "native lines");
    assert_eq!(actual.lines().count(), expected_lines, "jsc-rs lines");
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} String.raw output lines matched native JSC");
}

/// A missing environment variable is an error, not a skip: the helper panics.
#[test]
#[should_panic(expected = "set JSC_RS_MISSING_PROBE to run the live comparison")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let _ = required("JSC_RS_MISSING_PROBE");
}
