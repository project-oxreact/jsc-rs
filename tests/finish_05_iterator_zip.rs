// SPDX-License-Identifier: BSD-3-Clause
//! `Iterator.zip`: modes, padding, the order of property reads and closes,
//! errors, re-entry, a second realm and forced collection, against output
//! recorded from the native shell. The ignored test compares it live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test finish_05_iterator_zip -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("finish_05_iterator_zip/zip.js");
const EXPECTED: &str = include_str!("finish_05_iterator_zip/zip.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn zip_behaves_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
