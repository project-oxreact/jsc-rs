// SPDX-License-Identifier: BSD-3-Clause
//! `[[HasProperty]]` through a proxy on the prototype chain: forwarding, traps,
//! invariants, revocation and `with`, against output recorded from the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_proxy_has -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_proxy_has/script.js");
const EXPECTED: &str = include_str!("parity2_05_proxy_has/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn has_through_proxies_behaves_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
