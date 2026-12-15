//! `keys`, `values` and `entries` are shared with the Map and Set iterators.
//! Calling one that a receiver does not have must throw as in pinned JSC.

use std::process::Command;

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/parity2_05_missing_iterator_methods/script.js"
);
const EXPECTED: &str = include_str!("parity2_05_missing_iterator_methods/native.txt");

fn output(command: &mut Command) -> String {
    let run = command.arg(SCRIPT).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8(run.stdout).unwrap()
}

#[test]
fn matches_recorded_native() {
    assert_eq!(
        output(&mut Command::new(env!("CARGO_BIN_EXE_jsc"))),
        EXPECTED
    );
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn compiled_tiers_match_recorded_native() {
    for flag in ["--baseline-jit", "--auto-jit"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
        command.arg(flag);
        assert_eq!(output(&mut command), EXPECTED, "{flag}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    assert_eq!(output(&mut Command::new(native)), EXPECTED);
}
