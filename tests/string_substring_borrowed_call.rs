// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.substring` reached through an explicit `.call`/`.apply`
//! on the prototype object, following the borrowed slice path: the receiver
//! goes through observable ToString, start and end through the number hint,
//! and a shadowing property on String.prototype still wins. The ignored test
//! runs a bounded corpus against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_substring_borrowed_call -- --ignored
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
fn call_and_apply_extract_with_substring_semantics() {
    // substring swaps a reversed range and clamps negatives to zero.
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", 1, 3)"#),
        text("bc")
    );
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", 5, 1)"#),
        text("bcde")
    );
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", -2)"#),
        text("abcdef")
    );
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", NaN, 2)"#),
        text("ab")
    );
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", Infinity, 1)"#),
        text("bcdef")
    );
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef")"#),
        text("abcdef")
    );
    // Primitive receivers coerce with ToString.
    assert_eq!(
        value(r#"String.prototype.substring.call(5, 0, 2)"#),
        text("5")
    );
    // Lone surrogates are preserved as code units.
    assert_eq!(
        value(r#"String.prototype.substring.call("a\ud800b", 1).charCodeAt(0).toString(16)"#),
        text("d800")
    );
    // apply with an argument list.
    assert_eq!(
        value(r#"String.prototype.substring.apply("abcdef", [1, 3])"#),
        text("bc")
    );
    assert_eq!(
        value(r#"String.prototype.substring.apply("abcdef", [])"#),
        text("abcdef")
    );
    // A script toString runs in a VM frame.
    assert_eq!(
        value(r#"String.prototype.substring.call({toString(){return "xyz"}}, 0, 2)"#),
        text("xy")
    );
}

#[test]
fn conversion_errors_match_the_reference() {
    assert_eq!(
        caught(r#"String.prototype.substring.call(null, 0)"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.substring.apply(undefined, [0])"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.substring.call("abcdef", Symbol())"#),
        "TypeError: Cannot convert a symbol to a number"
    );
    assert_eq!(
        caught(r#"String.prototype.substring.call("abcdef", 1n)"#),
        "TypeError: Conversion from 'BigInt' to 'number' is not allowed."
    );
    assert_eq!(
        caught(
            r#"String.prototype.substring.call({toString(){ throw new RangeError("hook") }}, 0)"#
        ),
        "RangeError: hook"
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.substring = function (a, b) { return "s:" + a + ":" + b };
                String.prototype.substring.call("abc", 1, 2)"#
        ),
        text("s:1:2")
    );
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.substring = 5;
                String.prototype.substring.call("abc", 1)"#
        ),
        "TypeError: String.prototype.substring.call is not a function. (In 'String.prototype.substring.call(\"abc\", 1)', 'String.prototype.substring.call' is undefined)"
    );
    // Without a shadow the borrowed intrinsic runs.
    assert_eq!(
        value(r#"String.prototype.substring.call("abcdef", 1, 3)"#),
        text("bc")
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
/// and .apply, plus shadowing and error cases. `\uXXXX` escapes keep the
/// source ASCII for the native shell's Latin-1 `-e` reading.
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", "a\ud800b\ud83d\ude00", 5, true, Object("abcdef")];
const args = [
    [], [0], [1], [1, 3], [-2], [5, 1], [NaN], [NaN, 2], [Infinity, 1], [-Infinity],
    ["2"], [null], [undefined], [1, undefined], [Symbol()], [1n],
    [{toString(){ return 9 }}],
];
for (let i = 0; i < receivers.length; i++) {
    for (let k = 0; k < args.length; k++) {
        const list = args[k];
        show("call r" + i + " a" + k, function () {
            if (list.length === 0) return String.prototype.substring.call(receivers[i]);
            if (list.length === 1) return String.prototype.substring.call(receivers[i], list[0]);
            return String.prototype.substring.call(receivers[i], list[0], list[1]);
        });
        show("apply r" + i + " a" + k, () => String.prototype.substring.apply(receivers[i], list));
    }
}
show("nullish", () => String.prototype.substring.call(null, 0));
show("nullish2", () => String.prototype.substring.apply(undefined, [0]));
show("hook", () => String.prototype.substring.call({toString(){ return "wxyz" }}, 1, 3));
show("hook-throw", () => String.prototype.substring.call({toString(){ throw new RangeError("h") }}, 0));
show("shadow", function () {
    String.prototype.substring = function (a) { return "s:" + a; };
    let r = String.prototype.substring.call("abc", 1);
    String.prototype.substring = undefined;
    return r;
});
show("descriptor", function () {
    let d = Object.getOwnPropertyDescriptor(String.prototype, "at");
    return [String.prototype.at.length, d.writable, d.enumerable, d.configurable];
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_substring_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 8 receivers by 16 argument lists, call and apply, plus fixed cases.
    let expected_lines = 278;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} borrowed-substring lines matched native JSC");
}

/// A missing environment variable is an error, not a skip.
#[test]
#[should_panic(expected = "JSC_RS_MISSING_PROBE must name the pinned jsc shell")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let native = std::env::var_os("JSC_RS_MISSING_PROBE")
        .expect("JSC_RS_MISSING_PROBE must name the pinned jsc shell");
    let _ = native;
}
