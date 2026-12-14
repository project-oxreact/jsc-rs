// SPDX-License-Identifier: BSD-3-Clause
//! `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` and
//! `__lookupSetter__` where a proxy is the receiver or on its chain, against the
//! native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test port4_05_legacy_accessors -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("port4_05_legacy_accessors/script.js");
const EXPECTED: &str = include_str!("port4_05_legacy_accessors/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn legacy_accessor_methods_on_proxies_match_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
