// SPDX-License-Identifier: BSD-3-Clause
//! `Iterator.concat`, `Iterator.zipKeyed` and the `chunks`, `includes` and
//! `join` methods: results, errors, the order of observable steps, closing,
//! a second realm and forced collection, against output recorded from the
//! native shell. The ignored test compares it live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_iterator_proposals -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_iterator_proposals/script.js");
const EXPECTED: &str = include_str!("parity2_05_iterator_proposals/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn proposals_behave_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
