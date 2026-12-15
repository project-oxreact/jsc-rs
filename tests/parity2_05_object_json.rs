// SPDX-License-Identifier: BSD-3-Clause
//! Object and JSON operations keep getter order, proxy trap order, exceptions,
//! key order and collection safety in the interpreter and compiled tiers.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_object_json -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_object_json/script.js");
const EXPECTED: &str = include_str!("parity2_05_object_json/native.txt");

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
