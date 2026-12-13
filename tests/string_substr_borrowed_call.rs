// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.substr` reached through an explicit `.call`/`.apply`
//! on the prototype object, sharing the borrowed slice/substring lowering: the
//! receiver converts with observable ToString, start with the number hint,
//! and the length argument keeps the rest-of-string default only when absent
//! or explicit `undefined`. A shadowing property on String.prototype still
//! wins. The ignored test runs a bounded corpus against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_substr_borrowed_call -- --ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use std::ffi::{OsStr, OsString};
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

/// The completion of `source`, or the caught exception's name + message.
fn caught(source: &str) -> String {
    value(&format!(
        "try {{ {source}; \"ok\" }} catch (e) {{ e.name + ': ' + e.message }}"
    ))
    .as_utf16()
    .map(String::from_utf16_lossy)
    .unwrap()
}

#[test]
fn call_and_apply_extract_with_substr_semantics() {
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1, 3)"#),
        text("bcd")
    );
    // Negative start counts from the end.
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", -2)"#),
        text("ef")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", -2, 3)"#),
        text("ef")
    );
    // Omitted or explicit undefined length takes the rest of the string.
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1)"#),
        text("bcdef")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1, undefined)"#),
        text("bcdef")
    );
    // A negative or NaN length is empty; start past the end is empty.
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1, -1)"#),
        text("")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", NaN, 2)"#),
        text("ab")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", Infinity, 2)"#),
        text("")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1, Infinity)"#),
        text("bcdef")
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef")"#),
        text("abcdef")
    );
    // Primitive receivers coerce with ToString.
    assert_eq!(value(r#"String.prototype.substr.call(5, 0, 2)"#), text("5"));
    // Lone surrogates are preserved as code units.
    assert_eq!(
        value(r#"String.prototype.substr.call("a\ud800b", 1).charCodeAt(0).toString(16)"#),
        text("d800")
    );
    // apply with an argument list.
    assert_eq!(
        value(r#"String.prototype.substr.apply("abcdef", [1, 3])"#),
        text("bcd")
    );
    assert_eq!(
        value(r#"String.prototype.substr.apply("abcdef", [])"#),
        text("abcdef")
    );
    // A script toString runs in a VM frame.
    assert_eq!(
        value(r#"String.prototype.substr.call({toString(){return "xyz"}}, 0, 2)"#),
        text("xy")
    );
}

#[test]
fn conversion_order_and_errors_match_the_reference() {
    // The receiver converts before the arguments; a throwing toString fires
    // before the start argument is even read.
    assert_eq!(
        value(
            r#"var log = [];
                String.prototype.substr.call(
                    {toString(){ log.push("recv"); return "abcdef" }},
                    (log.push("start"), 1), (log.push("len"), 3));
                log.join(",")"#
        ),
        text("start,len,recv")
    );
    assert_eq!(
        caught(r#"String.prototype.substr.call(null, 0)"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.substr.apply(undefined, [0])"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.substr.call("abcdef", Symbol())"#),
        "TypeError: Cannot convert a symbol to a number"
    );
    assert_eq!(
        caught(r#"String.prototype.substr.call("abcdef", 1n)"#),
        "TypeError: Conversion from 'BigInt' to 'number' is not allowed."
    );
    assert_eq!(
        caught(r#"String.prototype.substr.call({toString(){ throw new RangeError("hook") }}, 0)"#),
        "RangeError: hook"
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.substr = function (a, b) { return "s:" + a + ":" + b };
                String.prototype.substr.call("abc", 1, 2)"#
        ),
        text("s:1:2")
    );
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.substr = 5;
                String.prototype.substr.call("abc", 1)"#
        ),
        "TypeError: String.prototype.substr.call is not a function. (In 'String.prototype.substr.call(\"abc\", 1)', 'String.prototype.substr.call' is undefined)"
    );
    assert_eq!(
        value(r#"String.prototype.substr.call("abcdef", 1, 3)"#),
        text("bcd")
    );
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

/// Bounded corpus: fixed receivers by fixed argument lists through both .call
/// and .apply, plus ordering, shadowing and error cases. `\uXXXX` escapes keep
/// the source ASCII for the native shell's Latin-1 `-e` reading.
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", "a\ud800b\ud83d\ude00", 5, true, Object("abcdef")];
const args = [
    [], [0], [1], [1, 3], [-2], [-2, 3], [1, -1], [1, undefined], [NaN, 2],
    [Infinity, 2], [1, Infinity], ["2"], [null], [undefined], [1, undefined],
    [Symbol()], [1n], [{toString(){ return 9 }}],
];
for (let i = 0; i < receivers.length; i++) {
    for (let k = 0; k < args.length; k++) {
        const list = args[k];
        show("call r" + i + " a" + k, function () {
            if (list.length === 0) return String.prototype.substr.call(receivers[i]);
            if (list.length === 1) return String.prototype.substr.call(receivers[i], list[0]);
            return String.prototype.substr.call(receivers[i], list[0], list[1]);
        });
        show("apply r" + i + " a" + k, () => String.prototype.substr.apply(receivers[i], list));
    }
}
show("order", function () {
    let log = [];
    let r = String.prototype.substr.call(
        {toString(){ log.push("recv"); return "abcdef" }},
        (log.push("start"), 1), (log.push("len"), 3));
    return [r, log];
});
show("nullish", () => String.prototype.substr.call(null, 0));
show("nullish2", () => String.prototype.substr.apply(undefined, [0]));
show("hook", () => String.prototype.substr.call({toString(){ return "wxyz" }}, 1, 3));
show("hook-throw", () => String.prototype.substr.call({toString(){ throw new RangeError("h") }}, 0));
show("shadow", function () {
    String.prototype.substr = function (a) { return "s:" + a; };
    let r = String.prototype.substr.call("abc", 1);
    String.prototype.substr = undefined;
    return r;
});
show("descriptor", function () {
    let d = Object.getOwnPropertyDescriptor(String.prototype, "at");
    return [String.prototype.at.length, d.writable, d.enumerable, d.configurable];
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_substr_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 8 receivers by 18 argument lists, call and apply, plus fixed cases.
    let expected_lines = 295;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} borrowed-substr lines matched native JSC");
}

/// A missing environment variable is an error, not a skip.
#[test]
#[should_panic(expected = "JSC_RS_MISSING_PROBE must name the pinned jsc shell")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let native = std::env::var_os("JSC_RS_MISSING_PROBE")
        .expect("JSC_RS_MISSING_PROBE must name the pinned jsc shell");
    let _ = native;
}
