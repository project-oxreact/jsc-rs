// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.normalize` in compiled scripts: the four forms, the
//! default, invalid forms, unpaired surrogates and non-BMP input, plus, behind
//! `system-icu`, live differential runs against the pinned native shell. Without
//! the feature, normalize is an explicit unsupported call and everything else
//! still works.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_SOURCE=<WebKit> WEBKIT_RELEASE=<release dir> \
//!     cargo test --features system-icu --test string_normalize_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
#[cfg(not(feature = "system-icu"))]
use jsc_rs::interpreter::Error;
#[cfg(feature = "system-icu")]
use std::ffi::OsStr;
#[cfg(feature = "system-icu")]
use std::path::{Path, PathBuf};
#[cfg(feature = "system-icu")]
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(50_000).unwrap()
}

/// The expected string value of a completion.
fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

/// The lines `print` produced, with the arguments joined by spaces.
#[cfg(feature = "system-icu")]
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

#[test]
fn normalize_method_reads_behave_like_the_other_string_methods() {
    // Method values are virtual in this engine: a property read of any string
    // method is undefined, and the call site dispatches instead.
    assert_eq!(
        value("typeof 'x'.normalize === typeof 'x'.toUpperCase"),
        jsc_rs::values::ValueBits::TRUE.into()
    );
}

#[cfg(not(feature = "system-icu"))]
mod without_icu {
    use super::*;

    /// No ICU, no normalization: a valid form is the explicit unsupported
    /// call, and the rest of the string surface keeps working. The form
    /// argument is still validated first, exactly as in the reference, so an
    /// invalid form is a RangeError even without ICU.
    #[test]
    fn normalize_is_unsupported() {
        for source in [
            "'abc'.normalize()",
            "'abc'.normalize('NFC')",
            "'abc'.normalize('NFD')",
            "'abc'.normalize('NFKC')",
            "'abc'.normalize('NFKD')",
        ] {
            let result = script(source).execute_value_with_output(10_000, |_| {});
            assert!(
                matches!(result, Err(Error::Unsupported { .. })),
                "{source}: {result:?}"
            );
        }
        for source in [
            "'abc'.normalize('BOGUS')",
            "'abc'.normalize('')",
            "'abc'.normalize(null)",
        ] {
            let result = script(source).execute_value(10_000);
            assert!(
                matches!(&result, Err(Error::Thrown { value, .. }) if value.as_utf16().is_none()),
                "{source}: {result:?}"
            );
            assert_eq!(
                value(&format!(
                    "try {{ {source} }} catch (e) {{ e.name + ': ' + e.message }}"
                )),
                text("RangeError: argument does not match any normalization form"),
                "{source}"
            );
        }
        // The form argument is converted to a string first: a symbol throws
        // the conversion TypeError.
        assert_eq!(
            value("try { 'abc'.normalize(Symbol()) } catch (e) { e.name + ': ' + e.message }"),
            text("TypeError: Cannot convert a symbol to a string")
        );
        assert_eq!(
            value("'abc'.toUpperCase() + 'abc'.trim() + 'ab'.repeat(2)"),
            text("ABCabcabab")
        );
    }
}

#[cfg(feature = "system-icu")]
mod with_icu {
    use super::*;

    #[test]
    fn forms_default_and_invalid_forms() {
        let out = lines(
            r#"
            function t(s, f) { try { return s.normalize(f) } catch (e) { return e.name + ': ' + e.message } }
            print(t('é', undefined), t('é', 'NFC'), t('Å', 'NFC'), t('Å', 'NFD'), t('ﬁ', 'NFKC'), t('ﬁ', 'NFKD'));
            print(t('x', ''), t('x', 'nfc'), t('x', 'NFC '), t('x', ' NFC'), t('x', null), t('x', 1), t('x', true), t('\uFB01', 'NFKD'));
            print(t('x', Symbol()));
            print(t('abc'), 'abc'.normalize() === 'abc', 'abc'.normalize('NFC') === 'abc');
            "#,
        );
        let range = "RangeError: argument does not match any normalization form";
        assert_eq!(
            out,
            [
                "é é Å Å fi fi",
                [range, range, range, range, range, range, range, "fi"]
                    .join(" ")
                    .as_str(),
                "TypeError: Cannot convert a symbol to a string",
                "abc true true",
            ]
        );
    }

    #[test]
    fn unpaired_surrogates_and_non_bmp_pass_through() {
        // Unit-level results, compared exactly so lone surrogates are visible.
        let check = |source: &str| -> String {
            match script(source).execute_value(50_000).unwrap() {
                RuntimeValue::String(units) => units
                    .iter()
                    .map(|unit| format!("{unit:04x}"))
                    .collect::<Vec<_>>()
                    .join(","),
                other => format!("{other:?}"),
            }
        };
        for form in ["undefined", "'NFC'", "'NFD'", "'NFKC'", "'NFKD'"] {
            assert_eq!(
                check(&format!(r##"'\ud800'.normalize({form})"##)),
                "d800",
                "{form}"
            );
            assert_eq!(
                check(&format!(r##"'\udc00'.normalize({form})"##)),
                "dc00",
                "{form}"
            );
            assert_eq!(
                check(&format!(r##"'a\ud800b\udc00c'.normalize({form})"##)),
                "0061,d800,0062,dc00,0063",
                "{form}"
            );
            // Non-BMP: U+1F600 stays one pair in every form; U+10400
            // (DESERET CAPITAL) has no compatibility mapping.
            assert_eq!(
                check(&format!(r##"'\ud83d\ude00'.normalize({form})"##)),
                "d83d,de00",
                "{form}"
            );
            assert_eq!(
                check(&format!(r##"'\ud801\udc00'.normalize({form})"##)),
                "d801,dc00",
                "{form}"
            );
            // U+2F800 (CJK COMPATIBILITY IDEOGRAPH, written as a `\u{...}`
            // escape so the source stays ASCII) normalizes to U+4E3D in every
            // form, as the pinned native shell reports.
            assert_eq!(
                check(&format!(r#""\u{{2F800}}".normalize({form})"#)),
                "4e3d",
                "{form}"
            );
        }
    }

    #[test]
    fn receiver_coercion_matches_the_reference() {
        // null and undefined receivers throw a TypeError, as in the reference.
        for receiver in ["null", "undefined"] {
            assert_eq!(
                value(&format!(
                    "try {{ String.prototype.normalize.call({receiver}) }} catch (e) {{ e.name }}"
                )),
                text("TypeError"),
                "{receiver}"
            );
        }
    }

    #[test]
    fn form_argument_converts_to_string() {
        // The form argument goes through ToString before it is compared:
        // a number or boolean stringifies to an invalid form, and only the
        // four exact names are accepted.
        for (argument, expected) in [
            ("1", "RangeError"),
            ("true", "RangeError"),
            ("'NFC'", "ok"),
            ("'nfkc'", "RangeError"),
        ] {
            let source =
                format!(r"try {{ 'abc'.normalize({argument}); 'ok' }} catch (e) {{ e.name }}");
            assert_eq!(value(&source), text(expected), "{argument}");
        }
    }

    #[test]
    fn normalization_composes_with_other_string_methods() {
        assert_eq!(
            value(r#"'Å'.normalize('NFD').normalize('NFC') === 'Å'"#),
            jsc_rs::values::ValueBits::TRUE.into()
        );
        assert_eq!(value(r#"'ﬁ'.normalize('NFKC').toUpperCase()"#), text("FI"));
        assert_eq!(
            value(r#"'é'.normalize().length + 'Å'.normalize('NFD').length"#),
            jsc_rs::values::ValueBits::from_number_purified(3.0).into()
        );
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

#[cfg(feature = "system-icu")]
fn required(name: &str) -> std::ffi::OsString {
    std::env::var_os(name).unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

#[cfg(feature = "system-icu")]
fn run(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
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

#[cfg(feature = "system-icu")]
fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The native shell reads `-e` bytes as Latin-1, so every non-ASCII input is
/// written as `\uXXXX` escapes.
#[cfg(feature = "system-icu")]
fn corpus() -> String {
    r#"
function units(s) {
    let result = '';
    for (let i = 0; i < s.length; i++) {
        if (i) result += ',';
        result += s.charCodeAt(i).toString(16);
    }
    return result || '-';
}
function t(s, f) {
    try { return units(s.normalize(f)) }
    catch (e) { return e.name + ': ' + e.message }
}
let seed = 987654321;
function rnd() { seed = (Math.imul(seed, 1664525) + 1013904223) | 0; return (seed >>> 0) / 4294967296; }
// Pool: canonical/decomposed pairs, compatibility characters, singletons,
// non-BMP letters, unpaired surrogates, Latin-1 and ASCII.
let pool = ['\u00C5', 'A\u030A', '\u212B', '\uFB01', '\uFB2C', '\u0390', '\u1F82',
            '\uFDFA', '\u00E9', 'e\u0301', '\u1F600', '\u10400', '\u{2F800}', '\u00A0',
            '\u2126', '\u0130', '\u0345', '\uFB05', 'a', 'Z', '\u007F', '\u0080',
            '\ud800', '\udc00', '\ud83d\ude00', '\ud800\ud800', '\udc00\ud800', ''];
let forms = [undefined, 'NFC', 'NFD', 'NFKC', 'NFKD', '', 'nfc', 'NFC ', null, 1, true];
for (let i = 0; i < pool.length; ++i) {
    for (let f = 0; f < forms.length; ++f) print('fixed', i, f, t(pool[i], forms[f]));
}
for (let i = 0; i < 300; ++i) {
    let n = 1 + Math.floor(rnd() * 6);
    let s = '';
    for (let j = 0; j < n; ++j) s += pool[Math.floor(rnd() * pool.length)];
    print('rand', i, t(s, forms[Math.floor(rnd() * 5)]), units(s));
}
"#
    .to_owned()
}

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires NATIVE_JSC, WEBKIT_RELEASE, a timeout and the system ICU"]
fn native_normalize_corpus() {
    let native = required("NATIVE_JSC");
    let release = required("WEBKIT_RELEASE");
    let lib = PathBuf::from(&release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let source = corpus();
    // 28 pool entries by 11 form arguments, then 300 seeded random strings.
    let expected_lines = 28 * 11 + 300;

    let expected = run(&native, Some(&lib), &source);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    assert_eq!(expected.lines().count(), expected_lines, "native lines");
    assert_eq!(actual.lines().count(), expected_lines, "jsc-rs lines");
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!(
        "{} normalize output lines matched native JSC",
        expected_lines
    );
}

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC, WEBKIT_RELEASE and the system ICU"]
fn native_stress_string_normalize_body() {
    // The normalizeTest calls of JSTests/stress/string-normalize.js, without
    // the file's harness preamble (hasOwnProperty and property descriptors are
    // not part of this engine's surface). Each call checks the default and all
    // four forms against the file's own expectations, in both shells.
    let source_root = PathBuf::from(required("WEBKIT_SOURCE"));
    let native = required("NATIVE_JSC");
    let release = required("WEBKIT_RELEASE");
    let lib = PathBuf::from(&release).join("lib");

    let stress = source_root.join("JSTests/stress/string-normalize.js");
    let text = std::fs::read_to_string(&stress)
        .unwrap_or_else(|error| panic!("read {}: {error}", stress.display()));
    let start = text.find("function normalizeTest").expect("normalizeTest");
    let body = &text[start..];
    let source = format!(
        "let checks = 0;\n\
         function shouldBe(actual, expected) {{ ++checks; if (actual !== expected) \
             throw new Error('bad value at ' + checks); }}\n\
         {body}\n\
         print('checks', checks);\n"
    );
    let expected = run(&native, Some(&lib), &source);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    let expected_text = String::from_utf8(expected.stdout).unwrap();
    let actual_text = String::from_utf8(actual.stdout).unwrap();
    assert_eq!(actual_text, expected_text);
    eprintln!("{actual_text} matched native JSC on the string-normalize.js body");
}

/// A missing environment variable is an error, not a skip: the helper panics.
#[cfg(feature = "system-icu")]
#[test]
#[should_panic(expected = "set JSC_RS_MISSING_PROBE to run the live comparison")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let _ = required("JSC_RS_MISSING_PROBE");
}
