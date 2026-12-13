// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.isWellFormed.call(x)` / `toWellFormed.call(x)` on generic
//! receivers: coercion, nullish checks, symbol and lone-surrogate handling,
//! with a bounded live comparison against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test string_prototype_call_vm -- --include-ignored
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

fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

fn truth(expected: bool) -> RuntimeValue {
    jsc_rs::values::ValueBits::from_bool(expected).into()
}

/// The completion's string, as comma-separated hex code units.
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

/// The completion of `source`, or the caught exception's name and message.
fn caught(source: &str) -> String {
    value(&format!(
        "try {{ {source}; \"ok\" }} catch (e) {{ e.name + \": \" + e.message }}"
    ))
    .as_utf16()
    .map(String::from_utf16_lossy)
    .unwrap()
}

#[test]
fn prototype_call_runs_on_generic_receivers() {
    // Primitive receivers coerce with ToString.
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("ab")"#),
        truth(true)
    );
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("")"#),
        truth(true)
    );
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call(5)"#),
        truth(true)
    );
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call(true)"#),
        truth(true)
    );
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("\ud800")"#),
        truth(false)
    );
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("\ud83d\ude00")"#),
        truth(true)
    );
    assert_eq!(
        units(r#"String.prototype.toWellFormed.call("a\ud800")"#),
        "0061,fffd"
    );
    assert_eq!(
        units(r#"String.prototype.toWellFormed.call("\ud800\ud800\udc00")"#),
        "fffd,d800,dc00"
    );
    assert_eq!(
        value(r#"String.prototype.toWellFormed.call(true)"#),
        text("true")
    );
    // Extra arguments are ignored.
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("\ud800", "extra", "args")"#),
        truth(false)
    );
}

#[test]
fn nullish_and_symbol_receivers_throw() {
    assert_eq!(
        caught("String.prototype.isWellFormed.call(null)"),
        "TypeError: Type error"
    );
    assert_eq!(
        caught("String.prototype.toWellFormed.call(undefined)"),
        "TypeError: Type error"
    );
    assert_eq!(
        caught("String.prototype.isWellFormed.call(Symbol())"),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught("String.prototype.toWellFormed.call(Symbol.iterator)"),
        "TypeError: Cannot convert a symbol to a string"
    );
}

#[test]
fn script_conversion_runs_through_vm_frames() {
    // ToString of an object receiver runs toString/valueOf/Symbol.toPrimitive
    // in ordinary VM frames, so their side effects and throws are observable.
    assert_eq!(
        value(
            r#"var o = {toString(){return "a\ud800b"}};
            String.prototype.isWellFormed.call(o)"#
        ),
        truth(false)
    );
    assert_eq!(
        units(
            r#"var o = {toString(){return "a\ud800b"}};
            String.prototype.toWellFormed.call(o)"#
        ),
        "0061,fffd,0062"
    );
    // Symbol.toPrimitive with the string hint wins (defined with
    // defineProperty so the property is data-like for the conversion read).
    assert_eq!(
        value(
            r#"var order = []; var o = {};
                Object.defineProperty(o, Symbol.toPrimitive,
                    {value: function(hint) { order.push("tp:" + hint); return "\ud800" }});
                String.prototype.isWellFormed.call(o) + "," + order.join(",")"#
        ),
        text("false,tp:string")
    );
    // Ordinary string-hint order: toString first, valueOf only if toString
    // did not return a primitive.
    assert_eq!(
        value(
            r#"var order = [];
                var o = {valueOf(){ order.push("vo"); return {x: 1} },
                         toString(){ order.push("ts"); return "ok" }};
                String.prototype.isWellFormed.call(o) + "," + order.join(",")"#
        ),
        text("true,ts")
    );
    // A throwing hook propagates the throw, not a swallowed default.
    assert_eq!(
        caught(
            r#"String.prototype.isWellFormed.call({toString(){ throw new RangeError("boom") }})"#
        ),
        "RangeError: boom"
    );
    // A hook returning a non-primitive is a TypeError, as ToPrimitive requires.
    assert_eq!(
        caught(r#"String.prototype.isWellFormed.call({toString(){ return {} }})"#),
        "TypeError: No default value"
    );
    // A toString hook throwing a primitive propagates the primitive itself.
    assert_eq!(
        value(
            r#"try { String.prototype.toWellFormed.call({toString(){ throw 42 }}) }
               catch (e) { String(e) }"#
        ),
        text("42")
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    // A concrete property on String.prototype replaces the borrowed lowering;
    // invoked through .call its receiver is the prototype, so the argument is
    // undefined, exactly as in the reference.
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.isWellFormed = function(x) { return "shadow:" + x };
                String.prototype.isWellFormed.call("ab")"#
        ),
        text("shadow:undefined")
    );
    // Without the shadow the same call form dispatches the intrinsic.
    assert_eq!(
        value(r#"String.prototype.isWellFormed.call("ab")"#),
        truth(true)
    );
    // A non-callable shadow makes the call a TypeError, not the intrinsic.
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.isWellFormed = 42;
                String.prototype.isWellFormed.call("ab")"#
        ),
        "TypeError: String.prototype.isWellFormed.call is not a function. (In 'String.prototype.isWellFormed.call(\"ab\")', 'String.prototype.isWellFormed.call' is undefined)"
    );
}

#[test]
fn bare_prototype_reads_stay_virtual() {
    // The member value itself remains undefined, like every other string
    // method in this engine; only the explicit .call form dispatches.
    assert_eq!(
        value("typeof String.prototype.isWellFormed"),
        text("undefined")
    );
    assert_eq!(
        value("typeof String.prototype.toWellFormed"),
        text("undefined")
    );
    assert_eq!(
        value("String.prototype.isWellFormed === String.prototype.isWellFormed"),
        truth(true)
    );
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

/// Bounded corpus: fixed receivers through both `.call` forms, reported as hex
/// units or booleans, plus seeded random strings. `-e` bytes are Latin-1 in the
/// native shell, so non-ASCII units are written as `\uXXXX`.
const CORPUS: &str = r#"
function units(s) {
    let r = '';
    for (let i = 0; i < s.length; i++) { if (i) r += ','; r += s.charCodeAt(i).toString(16); }
    return r || '-';
}
function w(m, x) {
    try {
        if (m === 'isWellFormed') {
            let r = String.prototype.isWellFormed.call(x);
            return String(r);
        }
        return units(String.prototype.toWellFormed.call(x));
    }
    catch (e) { return e.name + ': ' + e.message }
}
let pool = ['', 'a', 'ab', '\ud800', '\udc00', '\ud800\udc00', '\ud83d\ude00',
            'a\ud800b\udc00c', '\ud800\ud800', '\ud800\ud800\udc00', '\udc00\ud800',
            '\udbff\udfff', '\uffff\ud800\ufeff', 5, 5.5, true, false, null, undefined, Symbol('s'),
            {toString(){ return 'a\ud800b' }},
            {toString(){ return 'ok' }},
            {valueOf(){ return 7 }, toString(){ return 'v' }}];
for (let i = 0; i < pool.length; ++i)
    print('fixed', i, w('isWellFormed', pool[i]), w('toWellFormed', pool[i]));
let seed = 31415926;
function rnd() { seed = (Math.imul(seed, 1664525) + 1013904223) | 0; return (seed >>> 0) / 4294967296; }
let pieces = ['a', 'bc', '\ud800', '\udc00', '\ud83d\ude00', '', 'Z'];
for (let i = 0; i < 200; ++i) {
    let n = 1 + Math.floor(rnd() * 8);
    let s = '';
    for (let j = 0; j < n; ++j) s += pieces[Math.floor(rnd() * pieces.length)];
    print('rand', i, w('isWellFormed', s), w('toWellFormed', s));
}
"#;

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_prototype_call_corpus() {
    let native = required("NATIVE_JSC");
    let release = required("WEBKIT_RELEASE");
    let lib = PathBuf::from(&release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    // 23 fixed receivers, 200 seeded random strings.
    let expected_lines = 23 + 200;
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
    eprintln!("{expected_lines} prototype-call output lines matched native JSC");
}

/// A missing environment variable is an error, not a skip: the helper panics.
#[test]
#[should_panic(expected = "set JSC_RS_MISSING_PROBE to run the live comparison")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let _ = required("JSC_RS_MISSING_PROBE");
}
