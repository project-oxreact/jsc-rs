// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp` `hasIndices`/`d` result arrays through the real runtime.
//!
//! The fixed script pins match indices, named `indices.groups`, unmatched
//! entries, UTF-16 offsets, global and sticky `lastIndex`, descriptors and
//! replacement substitution. The ignored tests compare a bounded generated
//! corpus and the pinned JavaScriptCore stress files with the native shell.
//! Adaptations only bound loops or remove features this engine does not
//! implement (`v` sets, `matchAll` and a `JSON.stringify` callback); every
//! replacement marker is asserted.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_has_indices -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function normalized(m) {
    return [m.index, m.input, Array.from({length:m.length}, (_,i) => m[i] === undefined ? null : m[i]),
            m.indices.map(x => x === undefined ? null : x),
            m.indices.groups === undefined ? null : m.indices.groups];
}
show("plain", () => normalized(/a/d.exec("ba")));
show("empty", () => normalized(/(a*)/d.exec("")));
show("optional", () => normalized(/(?<a>a)?(?<b>b)?/d.exec("a")));
show("astral", () => normalized(/(?<𐐀>😀)(?<x>x)?/d.exec("a😀")));
show("global", () => { let r = /a/dg; r.lastIndex = 1; return [normalized(r.exec("baa")), r.lastIndex, normalized(r.exec("baa")), r.lastIndex, r.exec("baa"), r.lastIndex]; });
show("sticky", () => { let r = /a/dy; r.lastIndex = 1; return [normalized(r.exec("ba")), r.lastIndex]; });
show("matchGlobal", () => { let r = /a/dg; return ["aba".match(r), r.lastIndex]; });
show("replace", () => "a1b2".replaceAll(/(?<d>\d)/dg, "[$<d>]"));
let m = /(?<a>x)(y)?/d.exec("x");
print("descriptors:" + JSON.stringify([
    Object.getOwnPropertyNames(m).sort(),
    Object.getOwnPropertyNames(m.indices).sort(),
    Object.getPrototypeOf(m.indices.groups),
    m.groups.b === undefined,
    m.indices.groups.a
]));
"#;

const EXPECTED: &str = r#"plain:[1,"ba",["a"],[[1,2]],null]
empty:[0,"",["",""],[[0,0],[0,0]],null]
optional:[0,"a",["a","a",null],[[0,1],[0,1],null],{"a":[0,1]}]
astral:[1,"a😀",["😀","😀",null],[[1,3],[1,3],null],{"𐐀":[1,3]}]
global:[[1,"baa",["a"],[[1,2]],null],2,[2,"baa",["a"],[[2,3]],null],3,null,0]
sticky:[[1,"ba",["a"],[[1,2]],null],2]
matchGlobal:[["a","a"],0]
replace:"a[1]b[2]"
descriptors:[["0","1","2","groups","index","indices","input","length"],["0","1","2","groups","length"],null,true,[0,1]]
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

fn webkit_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

fn assert_bounded(source: &str, pinned: &str, replacement: &str) -> String {
    assert!(source.contains(pinned), "pinned text missing: {pinned}");
    source.replacen(pinned, replacement, 1)
}

#[test]
fn has_indices_results_print_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed d results", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_has_indices_corpus_matches_native() {
    let script = r#"
function text(cp) { return cp <= 0xffff ? String.fromCharCode(cp) : String.fromCodePoint(cp); }
function normalized(m) {
    if (m === null) return null;
    return [m.index, m[0], m.length,
            Array.from({length:m.length}, (_,i) => m[i] === undefined ? null : m[i]),
            m.indices.map(x => x === undefined ? null : x),
            m.indices.groups === undefined ? null : m.indices.groups,
            m.groups === undefined ? null : m.groups];
}
function run(pattern, flags, input) {
    let r = new RegExp(pattern, flags);
    r.lastIndex = 0;
    let out = [];
    for (let step = 0; step < 4; step++) {
        let m = r.exec(input);
        out.push([normalized(m), r.lastIndex]);
        if (m === null || (!flags.includes("g") && !flags.includes("y"))) break;
    }
    return out;
}
const patterns = [
    "(a)?(b)?", "(?<x>a)?(?<y>b)?", "(a*)", "(?:)", "(😀)?", "((a)|(z))",
    "(?<x>a)|(?<x>b)", "(?<=(a+)(b+))c", "(?<n>a+)\\k<n>", "(a)(?:b|bc)+", "(a)?(b*)?",
];
const inputs = ["", "a", "b", "ab", "c", "😀", "a😀", "aac", "xaabbc", "aa", "x"];
const flags = ["d", "dg", "dy", "di", "du", "dgu", "dgiu", "dsu"];
for (const pattern of patterns)
    for (const flag of flags)
        for (const input of inputs)
            print(JSON.stringify([pattern, flag, input, run(pattern, flag, input)]));
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("hasIndices corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_duplicate_named_capture_indices_matches_native() {
    let path = webkit_stress("regexp-duplicate-named-captures-indices.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(rust_shell(), None, &path);
    assert_same_output(
        "regexp-duplicate-named-captures-indices.js",
        &expected,
        &actual,
    );
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_match_array_index_of_with_indices_matches_native() {
    let path = webkit_stress("regexp-matches-array-index-of-with-indices.js");
    let source = fs::read_to_string(&path).expect("read pinned match-array stress");
    let source = assert_bounded(&source, "i < 1e5", "i < 100");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output(
        "regexp-matches-array-index-of-with-indices.js",
        &expected,
        &actual,
    );
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_end_anchored_indices_match_native() {
    let path = webkit_stress("regexp-end-anchored-fixed-size.js");
    let source = fs::read_to_string(&path).expect("read pinned end-anchored stress");
    let source = assert_bounded(&source, "i < testLoopCount", "i < 64");
    let source = assert_bounded(
        &source,
        "    shouldBe([...\"foo.ts\".matchAll(/ts$/g)].map(m => m.index), [4], \"matchAll\");\n",
        "",
    );
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("regexp-end-anchored-fixed-size.js", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_terminal_parentheses_indices_match_native() {
    let path = webkit_stress("yarr-terminal-parentheses-captures.js");
    let source = fs::read_to_string(&path).expect("read pinned terminal-parentheses stress");
    assert!(
        source.contains("i < testLoopCount"),
        "pinned stress no longer contains a testLoopCount loop"
    );
    let source = source.replace("i < testLoopCount", "i < 100");
    assert!(
        source.contains("\", \"v\", \""),
        "pinned stress no longer contains v-flag cases"
    );
    let source = source
        .lines()
        .filter(|line| !line.contains("\", \"v\", \""))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        source.contains("testMatchAll("),
        "pinned stress no longer contains matchAll cases"
    );
    let source = source
        .lines()
        .filter(|line| !line.starts_with("testMatchAll("))
        .collect::<Vec<_>>()
        .join("\n");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("yarr-terminal-parentheses-captures.js", &expected, &actual);
}

const PINNED_SHOULD_BE: &str = r#"function shouldBe(actual, expected) {
    actual = JSON.stringify(actual, (key, value) => value === undefined ? "<undefined>" : value);
    expected = JSON.stringify(expected, (key, value) => value === undefined ? "<undefined>" : value);
    if (actual !== expected)
        throw new Error("bad value: " + actual + " expected: " + expected);
}
"#;

const ADAPTED_SHOULD_BE: &str = r#"function encode(value) {
    if (value === undefined)
        return "<undefined>";
    if (Array.isArray(value)) {
        let out = [];
        for (let i = 0; i < value.length; i++)
            out.push(encode(value[i]));
        return "[" + out.join(",") + "]";
    }
    return JSON.stringify(value);
}
function shouldBe(actual, expected) {
    let a = encode(actual);
    let e = encode(expected);
    if (a !== e)
        throw new Error("bad value: " + a + " expected: " + e);
}
"#;

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_lookbehind_capture_indices_match_native() {
    let path = webkit_stress("regexp-lookbehind-jit-captures.js");
    let source = fs::read_to_string(&path).expect("read pinned lookbehind stress");
    let source = assert_bounded(&source, PINNED_SHOULD_BE, ADAPTED_SHOULD_BE);
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("regexp-lookbehind-jit-captures.js", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_lookbehind_unicode_indices_match_native() {
    let path = webkit_stress("regexp-lookbehind-jit-unicode.js");
    let source = fs::read_to_string(&path).expect("read pinned lookbehind stress");
    let source = assert_bounded(&source, PINNED_SHOULD_BE, ADAPTED_SHOULD_BE);
    assert!(
        source.contains("x/v,"),
        "pinned stress no longer contains v-flag cases"
    );
    let before = source.lines().count();
    let source = source
        .lines()
        .filter(|line| !line.contains("x/v,") && !line.contains("x/v)"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        before - source.lines().count(),
        15,
        "unexpected v-flag case count"
    );
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("regexp-lookbehind-jit-unicode.js", &expected, &actual);
}
