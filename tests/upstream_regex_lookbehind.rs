// SPDX-License-Identifier: BSD-3-Clause

//! Live comparisons for pinned WebKit lookbehind stress cases.
//!
//! The upstream files are read from `WEBKIT_SOURCE`, so no checkout path is
//! committed. A small loop count keeps the live cases bounded.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";
const TEST_LOOP_COUNT: &str = "3";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let script = format!("var testLoopCount = {TEST_LOOP_COUNT};\n{text}");
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", &script])
        .output()
        .expect("run lookbehind shell")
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
fn lookbehind_pinned_stress_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();

    for name in [
        "regexp-many-nested-alternatives.js",
        "regexp-lookahead-with-bol-inside-lookbehind-is-not-dropped.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(
            String::from_utf8(actual.stdout).unwrap(),
            String::from_utf8(expected.stdout).unwrap(),
            "{name}"
        );
    }
}
