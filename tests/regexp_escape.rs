// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.escape` through the real constructor and shell.
//!
//! The fixed script pins the WebKit result for initial alphanumerics,
//! whitespace, syntax and punctuation, astral code points, lone surrogates,
//! non-string arguments, aliases, descriptors and replacement of the property.
//! The ignored tests run the shell over a bounded generated corpus and the
//! pinned WebKit stress files. Set `NATIVE_JSC` to the pinned shell (normally
//! the bounded wrapper), `WEBKIT_RELEASE` to the release directory and
//! `WEBKIT_SOURCE` to the WebKit checkout:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_escape -- --ignored
//! ```
//!
//! `regexp-escape-oom.js` is a `memoryHog` case that asks for a 2^30 code-unit
//! string. It is not run: this engine bounds host string construction before
//! that allocation and has no promise of the same out-of-memory exception.
//! The supplementary stress file also exercises the Unicode Sets `v` flag, which
//! this engine does not implement. Its test removes only that flag from the
//! pinned loop, asserts that the pinned text was found, and runs every other
//! check unchanged.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function message(f) {
    try { f(); print("no throw"); }
    catch (e) { print(e.name + ": " + e.message); }
}
for (const value of [undefined, null, true, 42, [], {}]) {
    message(function () { RegExp.escape(value); });
}
message(function () { RegExp.escape(Symbol("x")); });
print(RegExp.escape("test"));
print(RegExp.escape("1234"));
print(RegExp.escape("✅unicode✅"));
print(RegExp.escape(""));
print(RegExp.escape("\t"));
print(RegExp.escape("\n"));
print(RegExp.escape("\v"));
print(RegExp.escape("\f"));
print(RegExp.escape("\r"));
print(RegExp.escape("^$\\.*+?()[]{}|/"));
print(RegExp.escape(",-=<>#&!%:;@~'`\""));
print(RegExp.escape(" \uFEFF\u2000\u3000"));
function units(s) {
    let result = [];
    for (let i = 0; i < s.length; i++) {
        let text = s.charCodeAt(i).toString(16);
        while (text.length < 4) text = "0" + text;
        result.push(text);
    }
    return result.join(",");
}
print(units(RegExp.escape("\uD7FF_\uD800_\uD801_\uDFFE_\uDFFF_\uE000")));
print(units(RegExp.escape("\u{2002A}")));
print(units(RegExp.escape("\u{1F600}")));
print(units(RegExp.escape("\uD800x")));
print(units(RegExp.escape("\uD83D\uDE00")));
print(RegExp.escape.length, RegExp.escape.name);
let desc = Object.getOwnPropertyDescriptor(RegExp, "escape");
print(desc.writable, desc.enumerable, desc.configurable, typeof desc.value);
let len = Object.getOwnPropertyDescriptor(RegExp.escape, "length");
print(len.value, len.writable, len.enumerable, len.configurable);
let name = Object.getOwnPropertyDescriptor(RegExp.escape, "name");
print(name.value, name.writable, name.enumerable, name.configurable);
print(RegExp.hasOwnProperty("escape"));
print(RegExp.escape === RegExp["escape"]);
let alias = RegExp.escape;
print(alias("a"));
let key = "es" + "cape";
print(RegExp[key]("a"));
print(RegExp.escape.call(null, "a"));
print(RegExp.escape.apply(null, ["a"]));
try { new RegExp.escape("a"); } catch (e) { print(e.name + ": " + e.message); }
RegExp.escape = function (x) { return "custom:" + x; };
print(RegExp.escape("a"));
RegExp.escape = 1;
try { RegExp.escape("a"); } catch (e) { print(e.name + ": " + e.message); }
delete RegExp.escape;
try { RegExp.escape("a"); } catch (e) { print(e.name + ": " + e.message); }
print(typeof RegExp.escape);
"#;

const EXPECTED: &str = r#"TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
TypeError: RegExp.escape requires a string
\x74est
\x31234
✅unicode✅

\t
\n
\v
\f
\r
\^\$\\\.\*\+\?\(\)\[\]\{\}\|\/
\x2c\x2d\x3d\x3c\x3e\x23\x26\x21\x25\x3a\x3b\x40\x7e\x27\x60\x22
\x20\ufeff\u2000\u3000
d7ff,005f,005c,0075,0064,0038,0030,0030,005f,005c,0075,0064,0038,0030,0031,005f,005c,0075,0064,0066,0066,0065,005f,005c,0075,0064,0066,0066,0066,005f,e000
d840,dc2a
d83d,de00
005c,0075,0064,0038,0030,0030,0078
d83d,de00
1 escape
true false true function
1 false false true
escape false false true
true
true
\x61
\x61
\x61
\x61
TypeError: function is not a constructor (evaluating 'new RegExp.escape("a")')
custom:a
TypeError: RegExp.escape is not a function. (In 'RegExp.escape("a")', 'RegExp.escape' is 1)
TypeError: RegExp.escape is not a function. (In 'RegExp.escape("a")', 'RegExp.escape' is undefined)
undefined
"#;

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

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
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

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

#[test]
fn escapes_print_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

fn generated_corpus() -> String {
    String::from(
        r#"
function units(s) {
    let result = [];
    for (let i = 0; i < s.length; i++) {
        let text = s.charCodeAt(i).toString(16);
        while (text.length < 4) text = "0" + text;
        result.push(text);
    }
    return result.join(",");
}
function check(label, value) {
    print(label + ":" + units(RegExp.escape(value)));
}
function checkError(label, value) {
    try { RegExp.escape(value); print(label + ":no throw"); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
for (let unit = 0; unit <= 0x2ff; unit++)
    check("b" + unit, String.fromCharCode(unit));
for (let unit = 0xd800; unit <= 0xdfff; unit++)
    check("s" + unit, String.fromCharCode(unit));
const specials = [
    0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20, 0x85, 0xa0, 0x1680, 0x180e,
    0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006,
    0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f, 0x205f,
    0x3000, 0xfeff,
];
for (const unit of specials)
    check("w" + unit, String.fromCharCode(unit));
const lows = [0x09, 0x20, 0x2a, 0x2c, 0x2f, 0x5c, 0xd800, 0xdc00, 0xfeff, 0x2000];
for (let plane = 1; plane <= 16; plane++) {
    for (const low of lows) {
        const codePoint = (plane << 16) | low;
        check("p" + codePoint, String.fromCodePoint(codePoint));
    }
}
const starts = ["a", "1", "_", "✅", "\ud800", "\u0020", "\u{1F600}"];
const tails = ["bc", "\u2000x", "^*", "\u{1F600}", "\udfff", "", "\uFEFF"];
for (let i = 0; i < starts.length; i++)
    for (let j = 0; j < tails.length; j++)
        check("m" + i + "-" + j, starts[i] + tails[j]);
let seed = 0x12345678;
for (let i = 0; i < 512; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    check("r" + i, String.fromCharCode(seed & 0xffff));
}
for (let i = 0; i < 256; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    check("q" + i, String.fromCodePoint(0x10000 + (seed % 0x100000)));
}
for (const value of [undefined, null, true, 42, [], {}, Symbol("x")])
    checkError("e" + String(value), value);
"#,
    )
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_corpus_matches_native() {
    let (native, lib) = native_shell();
    let script = generated_corpus();
    let expected = run_script(&native, Some(&lib), &script);
    let actual = run_script(rust_shell(), None, &script);
    assert_same_output("generated corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_escape_stress_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    let path = root.join("JSTests/stress/regexp-escape.js");
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(rust_shell(), None, &path);
    assert_same_output("regexp-escape.js", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_escape_supplementary_without_unicode_sets_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let path = root.join("JSTests/stress/regexp-escape-supplementary.js");
    let source = fs::read_to_string(&path).expect("read pinned supplementary stress");
    let pinned = r#"for (const flags of ["", "u", "v"])"#;
    let applicable = r#"for (const flags of ["", "u"])"#;
    assert!(
        source.contains(pinned),
        "pinned supplementary stress no longer contains {pinned}"
    );
    let adapted = source.replacen(pinned, applicable, 1);
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &adapted);
    let actual = run_script(rust_shell(), None, &adapted);
    assert_same_output(
        "regexp-escape-supplementary.js without Unicode Sets",
        &expected,
        &actual,
    );
}
