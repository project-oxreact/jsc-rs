// SPDX-License-Identifier: BSD-3-Clause
//! Proxies whose handler or target is itself a proxy, and trap functions that
//! are callable proxies, against the results and trap logs recorded from the
//! native shell. The script ends with cases whose invariants must still throw.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test port4_05_proxy_nested -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("port4_05_proxy_nested/script.js");
const EXPECTED: &str = include_str!("port4_05_proxy_nested/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn nested_proxies_behave_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
fn proxy_handler_depth_is_bounded() {
    let source = "var h = {}; for (var i = 0; i < 2000; i++) h = new Proxy({}, h); h.x";
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .unwrap();
    // An error exit, not a crash of the native stack.
    assert!(out.status.code().is_some_and(|code| code != 0), "{out:?}");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
