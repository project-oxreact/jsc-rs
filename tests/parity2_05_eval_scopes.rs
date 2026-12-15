// SPDX-License-Identifier: BSD-3-Clause
//! Sloppy direct eval declares into the function whose source holds it, so
//! only those functions get a variable object. Chains of jumps in the
//! emitted bytecode are threaded; control flow must not change.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_eval_scopes -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_eval_scopes/script.js");
const EXPECTED: &str = include_str!("parity2_05_eval_scopes/native.txt");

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

/// A function without eval of its own costs the same beside a script that
/// uses eval: no variable object and no lookup through one.
#[test]
fn eval_elsewhere_does_not_charge_every_call() {
    let cost = |prelude: &str| {
        let script = format!(
            "{prelude} var g = 1; function f() {{ g }} for (var i = 0; i < 20000; ++i) f(); print(i)"
        );
        let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args(["--max-instructions", "600000", "-e", &script])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(cost(""), "20000\n");
    assert_eq!(cost("eval('');"), "20000\n");
}
