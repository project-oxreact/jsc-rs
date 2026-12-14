// SPDX-License-Identifier: BSD-3-Clause

//! Bounded regression coverage for long plain and repeated capturing chains.
//!
//! The shell tests build deep nested capturing groups without recursion in the
//! parser, AST or matcher. The ignored live tests run pinned WebKit stress
//! files through both the Rust shell and the bounded native wrapper.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, value) { print(label + ":" + value); }
const depth = 1000;
const open = "(".repeat(depth);
const close = ")".repeat(depth);

let empty = new RegExp(open + close).exec("");
show("empty", empty.length + ":" + (empty[1] === "") + ":" + (empty[depth] === ""));

let body = new RegExp(open + "a" + close + "\\1").exec("aa");
show("body", body[0] + ":" + body.length + ":" + body[1] + ":" + body[depth]);

let quantified = new RegExp(open + "a" + close + "+").exec("aa");
show("quantified", quantified[0] + ":" + quantified[1] + ":" + quantified[depth]);
"#;

const EXPECTED: &[&str] = &[
    "empty:1001:true:true",
    "body:aa:1001:a:a",
    "quantified:aa:a:a",
];

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run deep capture shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run deep capture file")
}

const REPEATED_SCRIPT: &str = r#"
function pattern(depth) { let p = "a"; for (let i = 0; i < depth; i++) p = "(" + p + ")*"; return p; }
function cap(value) { return value === undefined ? "u" : JSON.stringify(value); }
function show(depth, input) {
    try {
        let matched = new RegExp(pattern(depth)).exec(input);
        if (!matched) { print(depth + ":" + JSON.stringify(input) + ":null"); return; }
        print(depth + ":" + JSON.stringify(input) + ":" + JSON.stringify(matched[0]) + ":" + matched.length + ":" + cap(matched[1]) + ":" + cap(matched[depth]));
    } catch (error) {
        print(depth + ":" + JSON.stringify(input) + ":throw:" + error.name + ":" + error.message);
    }
}
show(5, "");
show(5, "a");
show(5, "aa");
show(200, "a");
show(513, "a");
show(514, "a");
show(1000, "");
"#;

const REPEATED_EXPECTED: &[&str] = &[
    r#"5:"":"":6:u:u"#,
    r#"5:"a":"a":6:"a":"a""#,
    r#"5:"aa":"aa":6:"aa":"a""#,
    r#"200:"a":"a":201:"a":"a""#,
    r#"513:"a":"a":514:"a":"a""#,
    r#"514:"a":throw:SyntaxError:Unsupported regular expression feature: nested repeat depth"#,
    r#"1000:"":throw:SyntaxError:Unsupported regular expression feature: nested repeat depth"#,
];

const BOUNDED_REPEATS: &str = r#"
function pattern(depth, quantifiers) {
    let p = "a";
    for (let i = 0; i < depth; i++) p = "(" + p + ")" + quantifiers[i % quantifiers.length];
    return p;
}
function cap(value) { return value === undefined ? "u" : JSON.stringify(value); }
function show(depth, quantifiers, input) {
    let matched = new RegExp(pattern(depth, quantifiers)).exec(input);
    if (!matched) { print(depth + ":" + quantifiers + ":" + JSON.stringify(input) + ":null"); return; }
    let caps = [];
    for (let i = 1; i <= depth; i++) caps.push(cap(matched[i]));
    print(depth + ":" + quantifiers + ":" + JSON.stringify(input) + ":" + JSON.stringify(matched[0]) + ":" + caps.join(","));
}
const quantifiers = ["*", "+", "?", "{0,2}", "{1,3}", "{2,3}", "*?", "+?", "{1,2}?"];
const inputs = ["", "a", "aa", "b", "ab"];
for (const q of quantifiers) for (const depth of [1, 2, 3, 4]) for (const input of inputs) show(depth, q, input);
"#;

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn deep_plain_captures_work_in_the_shell() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust deep captures", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn deep_repeated_captures_work_in_the_shell() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, REPEATED_SCRIPT);
    assert_success("rust repeated deep captures", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), REPEATED_EXPECTED);
}

/// The deepest chain the matcher accepts, on inputs where iterations past the
/// last consumed unit cannot progress, plus small lazy, bounded, backward and
/// case-insensitive chains that take the same shortcut.
const STALLED_ITERATIONS: &str = r#"
function pattern(depth, q) { let p = "a"; for (let i = 0; i < depth; i++) p = "(" + p + ")" + q; return p; }
function show(source, flags, input) {
    let matched = new RegExp(source, flags).exec(input);
    if (!matched) { print(source.length + ":" + flags + ":" + input + ":null"); return; }
    let caps = [];
    for (let i = 1; i < matched.length; i += 64) caps.push(String(matched[i]));
    print(source.length + ":" + flags + ":" + input + ":" + matched.index + ":" + matched[0] + ":" + caps.join() + ":" + matched[matched.length - 1]);
}
for (const input of ["", "a", "aa", "aaaa", "b", "ab", "aab", "ba"]) {
    show(pattern(513, "*"), "", input);
    show(pattern(200, "+"), "", input);
    for (const q of ["*", "+?", "{0,3}", "{2,}"]) {
        show(pattern(3, q), "i", input.toUpperCase());
        show("(?<=" + pattern(3, q) + ")$", "", input);
        show("^" + pattern(3, q) + "$", "", input);
    }
}
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn stalled_nested_iterations_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), STALLED_ITERATIONS);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, STALLED_ITERATIONS);
    assert_success("native stalled iterations", &expected);
    assert_success("rust stalled iterations", &actual);
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bounded_nested_repeat_cases_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), BOUNDED_REPEATS);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, BOUNDED_REPEATS);
    assert_success("native bounded repeats", &expected);
    assert_success("rust bounded repeats", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_paren_context_stack_exhaustion_script_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for file in [
        "regexp-paren-context-stack-exhaustion.js",
        "yarr-jit-fixedcount-paren-context-free-on-skip.js",
    ] {
        let path = root.join("JSTests/stress").join(file);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(file, &expected);
        assert_success(file, &actual);
        assert_eq!(actual.stdout, expected.stdout, "{file}");
        assert_eq!(actual.stderr, expected.stderr, "{file}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_incorrect_exception_assertion_script_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let path = root.join(
        "JSTests/stress/incorrect-exception-assertion-in-operationRegExpExecNonGlobalOrSticky.js",
    );
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success("native pinned deep capture", &expected);
    assert_success("rust pinned deep capture", &actual);
    assert_eq!(actual.stdout, expected.stdout);
    assert_eq!(actual.stderr, expected.stderr);
}
