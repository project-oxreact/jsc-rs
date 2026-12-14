// SPDX-License-Identifier: BSD-3-Clause
//! One-argument `String.fromCharCode`: coercion, overrides and realms, against the
//! output recorded from the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test port3_05_from_char_code -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("port3_05_from_char_code/script.js");
const EXPECTED: &str = include_str!("port3_05_from_char_code/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn from_char_code_behaves_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
