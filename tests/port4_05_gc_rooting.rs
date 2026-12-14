// SPDX-License-Identifier: BSD-3-Clause
//! Loops in which only the engine allocates, so a collection lands between an
//! allocation and the first reference to it unless that cell is rooted.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test port4_05_gc_rooting -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("port4_05_gc_rooting/script.js");
const EXPECTED: &str = include_str!("port4_05_gc_rooting/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn shell_output_matches_recorded_native() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
