// SPDX-License-Identifier: BSD-3-Clause

//! Live comparisons for pinned WebKit inline-modifier stress cases.
//!
//! The upstream files are read from `WEBKIT_SOURCE`, so no checkout path is
//! committed. The main modifier file writes two implicit globals in its
//! harness; the test supplies those declarations without changing any case.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_source(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run modifier shell")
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
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn modifiers_pinned_stress_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();

    let path = root.join("JSTests/stress/regexp-modifiers.js");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let script = format!("var firstEntry, groupStr;\n{text}");
    let expected = run_source(&native, Some(&lib), &script);
    let actual = run_source(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &script);
    assert_success("native regexp-modifiers.js", &expected);
    assert_success("rust regexp-modifiers.js", &actual);
    assert_eq!(
        String::from_utf8(actual.stdout).unwrap(),
        String::from_utf8(expected.stdout).unwrap(),
        "regexp-modifiers.js"
    );

    let path = root.join("JSTests/stress/regexp-modifiers-16bit-backreference.js");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let expected = run_source(&native, Some(&lib), &text);
    let actual = run_source(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &text);
    assert_success("native regexp-modifiers-16bit-backreference.js", &expected);
    assert_success("rust regexp-modifiers-16bit-backreference.js", &actual);
    assert_eq!(
        String::from_utf8(actual.stdout).unwrap(),
        String::from_utf8(expected.stdout).unwrap(),
        "regexp-modifiers-16bit-backreference.js"
    );
}
