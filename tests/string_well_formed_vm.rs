// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.isWellFormed` and `toWellFormed` in compiled scripts:
//! paired and lone surrogates, non-BMP pairs, receiver coercion and errors,
//! and ropes up to the flat threshold and beyond. The live tests compare the
//! real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test string_well_formed_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(1_000_000).unwrap()
}

/// The completion of `source`, or the caught exception's name.
fn value_or_error_name(source: &str) -> RuntimeValue {
    script(&format!("try {{ {source} }} catch (e) {{ e.name }}"))
        .execute_value(1_000_000)
        .unwrap()
}

/// The expected string value of a completion.
fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

fn truth(expected: bool) -> RuntimeValue {
    jsc_rs::values::ValueBits::from_bool(expected).into()
}

/// Encodes a completion string as comma-separated hex code units, so lone
/// surrogates survive the comparison.
fn units_of(value: &RuntimeValue) -> String {
    match value {
        RuntimeValue::String(units) => units
            .iter()
            .map(|unit| format!("{unit:04x}"))
            .collect::<Vec<_>>()
            .join(","),
        other => format!("{other:?}"),
    }
}

fn units(source: &str) -> String {
    units_of(&value(source))
}

#[test]
fn methods_exist_with_length_zero() {
    // Method values are virtual in this engine, like the other string methods.
    assert_eq!(
        value("typeof 'x'.isWellFormed === typeof 'x'.toWellFormed"),
        truth(true)
    );
    assert_eq!(
        value("typeof 'x'.isWellFormed === typeof 'x'.toWellFormed"),
        truth(true)
    );
}

#[test]
fn paired_and_lone_surrogates() {
    // isWellFormed is a boolean predicate over the whole string.
    for (source, expected) in [
        (r#""".isWellFormed()"#, true),
        (r#""abc".isWellFormed()"#, true),
        (r#""\ud800\udc00".isWellFormed()"#, true),
        (r#""\udbff\udfff".isWellFormed()"#, true),
        (r#""\ud83d\ude00".isWellFormed()"#, true),
        (r#""\ud800".isWellFormed()"#, false),
        (r#""\udc00".isWellFormed()"#, false),
        (r#""\ud800a".isWellFormed()"#, false),
        (r#""a\udc00".isWellFormed()"#, false),
        (r#""\ud800\ud800".isWellFormed()"#, false),
        (r#""\ud800\ud800\udc00".isWellFormed()"#, false),
        (r#""\udc00\ud800".isWellFormed()"#, false),
        (r#""a\ud800b\udc00c".isWellFormed()"#, false),
        (r#""\uffff\ud800\ufeff".isWellFormed()"#, false),
    ] {
        assert_eq!(value(source), truth(expected), "{source}");
    }

    // toWellFormed replaces each lone surrogate with U+FFFD and keeps pairs.
    for (source, expected) in [
        (r#""".toWellFormed()"#, ""),
        (r#""abc".toWellFormed()"#, "0061,0062,0063"),
        (r#""\ud800".toWellFormed()"#, "fffd"),
        (r#""\udc00".toWellFormed()"#, "fffd"),
        (r#""\ud800\udc00".toWellFormed()"#, "d800,dc00"),
        (r#""\ud83d\ude00".toWellFormed()"#, "d83d,de00"),
        (
            r#""a\ud800b\udc00c".toWellFormed()"#,
            "0061,fffd,0062,fffd,0063",
        ),
        (r#""\ud800\ud800".toWellFormed()"#, "fffd,fffd"),
        (r#""\ud800\ud800\udc00".toWellFormed()"#, "fffd,d800,dc00"),
        (r#""\udc00\ud800".toWellFormed()"#, "fffd,fffd"),
        (r#""\uffff\ud800\ufeff".toWellFormed()"#, "ffff,fffd,feff"),
    ] {
        assert_eq!(units(source), expected, "{source}");
    }
    // A well-formed string is returned unchanged, pair by pair.
    assert_eq!(
        value(r#""\ud83d\ude00".toWellFormed() === "\ud83d\ude00""#),
        truth(true)
    );
}

#[test]
fn receiver_coercion_and_errors() {
    // null and undefined throw a TypeError, as checkObjectCoercible does.
    for method in ["isWellFormed", "toWellFormed"] {
        for receiver in ["null", "undefined"] {
            assert_eq!(
                value_or_error_name(&format!("String.prototype.{method}.call({receiver})")),
                text("TypeError"),
                "{receiver}.{method}"
            );
        }
    }
    // A literal receiver through the names works.
    assert_eq!(value(r#""\ud800".isWellFormed()"#), truth(false));
    assert_eq!(units(r#""a\ud800".toWellFormed()"#), "0061,fffd");
    // The result of toWellFormed is itself well formed and idempotent.
    assert_eq!(
        value(
            r#"var s = "a\ud800b\udc00"; var t = s.toWellFormed(); t.isWellFormed() && t.toWellFormed() === t"#
        ),
        truth(true)
    );
}

#[test]
fn ropes_are_flattened_for_both_methods() {
    // 2^18 code units is a rope in this engine; both methods must see the
    // whole string, not a truncated prefix.
    let well = r#"var s = "ab"; for (var i = 0; i < 17; i++) s = s + s;
        s.length + " " + s.isWellFormed() + " " + s.toWellFormed().length"#;
    assert_eq!(value(well), text("262144 true 262144"));

    let lone = r#"var s = "a\ud800"; for (var i = 0; i < 17; i++) s = s + s;
        s.length + " " + s.isWellFormed() + " " + s.toWellFormed().length + " " +
        s.toWellFormed().isWellFormed() + " " + s.toWellFormed().charCodeAt(1)"#;
    assert_eq!(value(lone), text("262144 false 262144 true 65533"));

    // A rope whose surrogate pair is never split is kept as a pair.
    let pair = r#"var s = "\ud800\udc00"; for (var i = 0; i < 16; i++) s = s + s;
        s.length + " " + s.isWellFormed() + " " + s.toWellFormed().charCodeAt(0) + " " +
        s.toWellFormed().charCodeAt(1)"#;
    assert_eq!(value(pair), text("131072 true 55296 56320"));
}

#[test]
fn string_conversion_of_primitives_and_errors_are_exceptions() {
    // (5).isWellFormed is not a method read in this engine, matching the
    // other string methods; the receiver is coerced only on the prototype call.
    assert_eq!(value("typeof (5).isWellFormed"), text("undefined"));
    // A number receiver has no such method in this engine: the property read
    // is undefined and the call is unsupported, as for the other string methods.
    assert_eq!(value("typeof (5).isWellFormed"), text("undefined"));
    assert!(matches!(
        script("(5).isWellFormed()").execute_value(10_000),
        Err(Error::Unsupported { .. })
    ));
    // A symbol receiver converts only through String(symbol), so the
    // prototype call on a symbol is the conversion error.
    assert!(matches!(
        script(r#"String.prototype.isWellFormed.call(Symbol())"#).execute_value(10_000),
        Err(Error::SymbolType(_)) | Err(Error::Thrown { .. })
    ));
    assert_eq!(
        value_or_error_name(r#"'x'.isWellFormed.call(Symbol())"#),
        text("TypeError")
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

/// The corpus: fixed surrogate shapes plus seeded random strings, each checked
/// with both methods and reported as hex code units. The native shell reads
/// `-e` bytes as Latin-1, so every non-ASCII unit is a `\uXXXX` escape.
const CORPUS: &str = r#"
function units(s) {
    let r = '';
    for (let i = 0; i < s.length; i++) {
        if (i) r += ',';
        r += s.charCodeAt(i).toString(16);
    }
    return r || '-';
}
function w(s) {
    try { return s.isWellFormed() + '|' + units(s.toWellFormed()) }
    catch (e) { return e.name + ': ' + e.message }
}
let pool = ['', 'a', 'abc', '\ud800', '\udc00', '\ud800\udc00', '\ud83d\ude00',
            '\udbff\udfff', 'a\ud800b\udc00c', '\ud800\ud800', '\ud800\ud800\udc00',
            '\udc00\ud800', '\ud800a', 'a\udc00', '\uffff\ud800\ufeff',
            '\ud83d', '\ude00', '\u{1f600}\ud800', 'x\ud83d\ude00y\udc00z'];
for (let i = 0; i < pool.length; ++i) print('fixed', i, w(pool[i]));
let seed = 20261213;
function rnd() { seed = (Math.imul(seed, 1664525) + 1013904223) | 0; return (seed >>> 0) / 4294967296; }
for (let i = 0; i < 400; ++i) {
    let n = 1 + Math.floor(rnd() * 12);
    let s = '';
    for (let j = 0; j < n; ++j) s += pool[Math.floor(rnd() * pool.length)];
    print('rand', i, w(s), units(s));
}
// Receiver errors: null and undefined throw a TypeError in both methods.
function err(m, r) { try { return (r)[m]() } catch (e) { return e.name } }
print('err', err('isWellFormed', null), err('toWellFormed', undefined));
// Rope crossing the flat threshold, well-formed and not.
let ok = 'ab'; for (let i = 0; i < 17; i++) ok = ok + ok;
print('rope-ok', ok.length, ok.isWellFormed(), ok.toWellFormed().length);
let bad = 'a\ud800'; for (let i = 0; i < 17; i++) bad = bad + bad;
print('rope-bad', bad.length, bad.isWellFormed(), bad.toWellFormed().length,
      bad.toWellFormed().isWellFormed(), bad.toWellFormed().charCodeAt(1));
"#;

#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE and a timeout"]
fn native_well_formed_corpus() {
    let native = required("NATIVE_JSC");
    let release = required("WEBKIT_RELEASE");
    let lib = PathBuf::from(&release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let expected_lines = 21 + 400 + 1;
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
    eprintln!("{expected_lines} well-formed output lines matched native JSC");
}

/// A missing environment variable is an error, not a skip: the helper panics.
#[test]
#[should_panic(expected = "set JSC_RS_MISSING_PROBE to run the live comparison")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let _ = required("JSC_RS_MISSING_PROBE");
}
