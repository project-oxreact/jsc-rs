// SPDX-License-Identifier: BSD-3-Clause

//! Bounded regression coverage for long plain capturing chains.
//!
//! The shell test builds 1000 nested capturing groups without recursion in the
//! parser, AST or matcher. The ignored live test runs the pinned WebKit stress
//! file through both the Rust shell and the bounded native wrapper.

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
