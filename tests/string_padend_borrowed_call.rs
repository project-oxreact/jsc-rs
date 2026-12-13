// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.padEnd` reached through an explicit `.call`/`.apply`
//! on the prototype object, at parity with the borrowed padStart path:
//! observable ToString of the receiver, ToNumber of maxLength, ToString of
//! the fill (space default only when absent or explicit `undefined`), the
//! pad-specific nullish message, the two limit tiers, and shadowing. The
//! ignored test runs a bounded corpus against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_padend_borrowed_call -- --ignored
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
fn call_and_apply_pad_end_with_default_and_explicit_fills() {
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6)"#),
        text("abc   ")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, "*")"#),
        text("abc***")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, "ab")"#),
        text("abcaba")
    );
    // Fill repeats as UTF-16 code units and truncates mid-pair.
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 7, "\ud83d\ude00")"#)
            .as_utf16()
            .unwrap()
            .iter()
            .map(|u| format!("{u:04x}"))
            .collect::<Vec<_>>()
            .join(","),
        "0061,0062,0063,d83d,de00,d83d,de00"
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 2)"#),
        text("abc")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", NaN)"#),
        text("abc")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", -1)"#),
        text("abc")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, "")"#),
        text("abc")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, null)"#),
        text("abcnul")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, undefined)"#),
        text("abc   ")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call(5, 3, "0")"#),
        text("500")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("a\ud800", 3, "x")"#)
            .as_utf16()
            .unwrap()
            .iter()
            .map(|u| format!("{u:04x}"))
            .collect::<Vec<_>>()
            .join(","),
        "0061,d800,0078"
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.apply("abc", [6, "ab"])"#),
        text("abcaba")
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.apply("abc", [])"#),
        text("abc")
    );
    // Intact String wrapper converts to its held string without hooks.
    assert_eq!(
        value(r#"String.prototype.padEnd.call(Object("ab"), 5, "-")"#),
        text("ab---")
    );
}

#[test]
fn limits_and_errors_match_the_reference() {
    // 2^24+1..2^31-1 is the engine StringLimit; past 2^31-1, incl. Infinity, the
    // catchable RangeError is preserved.
    assert!(matches!(
        script(r#"String.prototype.padEnd.call("abc", 16777217)"#).execute_value(10_000),
        Err(jsc_rs::interpreter::Error::StringLimit)
    ));
    assert_eq!(
        caught(r#"String.prototype.padEnd.call("abc", 2147483648)"#),
        "RangeError: Out of memory"
    );
    assert_eq!(
        caught(r#"String.prototype.padEnd.call("abc", Infinity)"#),
        "RangeError: Out of memory"
    );
    // Empty fill short-circuits before the limit, even at Infinity.
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", Infinity, "")"#),
        text("abc")
    );
    assert_eq!(
        caught(r#"String.prototype.padEnd.call(null, 1)"#),
        "TypeError: String.prototype.padEnd requires that |this| not be null or undefined"
    );
    assert_eq!(
        caught(r#"String.prototype.padEnd.apply(undefined, [1])"#),
        "TypeError: String.prototype.padEnd requires that |this| not be null or undefined"
    );
    assert_eq!(
        caught(r#"String.prototype.padEnd.call("abc", 1n)"#),
        "TypeError: Conversion from 'BigInt' to 'number' is not allowed."
    );
    assert_eq!(
        caught(r#"String.prototype.padEnd.call("abc", 9, Symbol())"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    // A symbol fill does not throw when no padding happens.
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 1, Symbol())"#),
        text("abc")
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.padEnd = function (a, b) { return "s:" + a + ":" + b };
                String.prototype.padEnd.call("abc", 5, "*")"#
        ),
        text("s:5:*")
    );
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.padEnd = 5;
                String.prototype.padEnd.call("abc", 5)"#
        ),
        "TypeError: String.prototype.padEnd.call is not a function. (In 'String.prototype.padEnd.call(\"abc\", 5)', 'String.prototype.padEnd.call' is undefined)"
    );
    assert_eq!(
        value(r#"String.prototype.padEnd.call("abc", 6, "*")"#),
        text("abc***")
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
/// and .apply, plus ordering, shadowing and error cases.
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", "a\ud800b\ud83d\ude00", 5, true, Object("abc")];
const args = [
    [], [0], [1], [3], [6], [6, "*"], [6, "ab"], [9, "\ud83d\ude00"], [2, ""],
    [6, ""], [6, null], [6, undefined], [NaN], [-1], [Infinity], [Infinity, ""], [3.5, Symbol()], [NaN, Symbol()],
    ["4"], [1n, "x"], [6, Symbol()], [6, {toString(){ return "w" }}],
];
for (let i = 0; i < receivers.length; i++) {
    for (let k = 0; k < args.length; k++) {
        const list = args[k];
        show("call r" + i + " a" + k, function () {
            if (list.length === 0) return String.prototype.padEnd.call(receivers[i]);
            if (list.length === 1) return String.prototype.padEnd.call(receivers[i], list[0]);
            return String.prototype.padEnd.call(receivers[i], list[0], list[1]);
        });
        show("apply r" + i + " a" + k, () => String.prototype.padEnd.apply(receivers[i], list));
    }
}
show("order", function () {
    let log = [];
    let r = String.prototype.padEnd.call(
        {toString(){ log.push("recv"); return "ab" }},
        (log.push("len"), 5), (log.push("fill"), "-"));
    return [r, log];
});
show("nullish", () => String.prototype.padEnd.call(null, 1));
show("nullish2", () => String.prototype.padEnd.apply(undefined, [1]));
show("hook-throw", () => String.prototype.padEnd.call({toString(){ throw new RangeError("h") }}, 3));
show("shadow", function () {
    String.prototype.padEnd = function (a) { return "s:" + a; };
    let r = String.prototype.padEnd.call("abc", 5);
    String.prototype.padEnd = undefined;
    return r;
});
show("wrapper", () => String.prototype.padEnd.call(Object("ab"), 5, "-"));
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_padend_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 8 receivers by 22 argument lists, call and apply, plus 6 fixed cases.
    let expected_lines = 8 * 22 * 2 + 6;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} borrowed-padEnd lines matched native JSC");
}

/// A missing environment variable is an error, not a skip.
#[test]
#[should_panic(expected = "JSC_RS_MISSING_PROBE must name the pinned jsc shell")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let native = std::env::var_os("JSC_RS_MISSING_PROBE")
        .expect("JSC_RS_MISSING_PROBE must name the pinned jsc shell");
    let _ = native;
}
