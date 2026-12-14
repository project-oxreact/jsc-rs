// SPDX-License-Identifier: BSD-3-Clause
//! Invalid regular expression literals are early SyntaxErrors with the
//! constructor's message, in a script, in eval and in Function; compared with
//! the output recorded from the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test port4_05_regexp_literal_errors -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("port4_05_regexp_literal_errors/script.js");
const EXPECTED: &str = include_str!("port4_05_regexp_literal_errors/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn literal_errors_match_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
fn an_invalid_literal_stops_the_script_before_it_runs() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", "print(\"ran\"); /\\p{Nope}/u;"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("SyntaxError"), "{stderr}");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
