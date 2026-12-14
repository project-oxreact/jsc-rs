// SPDX-License-Identifier: BSD-3-Clause
//! Guarded own-data and element access: a warmed site must still observe
//! deletion, redefinition, prototype changes, proxies, exotic receivers that
//! share a shape, holes and read-only elements.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_guarded_access -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_guarded_access/script.js");
const EXPECTED: &str = include_str!("parity2_05_guarded_access/native.txt");

fn run(shell: &std::ffi::OsStr, flags: &[&str]) -> String {
    let out = Command::new(shell)
        .args(flags)
        .args(["-e", SCRIPT])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn shell_output_matches_recorded_native() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref(), &[]), EXPECTED);
}

/// The compiled tiers use the same guarded primitives.
#[test]
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn compiled_tiers_match_recorded_native() {
    for flag in ["--baseline-jit", "--auto-jit"] {
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref(), &[flag]),
            EXPECTED,
            "{flag}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native, &[]), EXPECTED);
}
