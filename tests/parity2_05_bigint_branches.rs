//! BigInt comparisons as values and as branch conditions, against pinned JSC.
//! A condition compiles to a negated fused branch, a different path from a value.

use std::process::Command;

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/parity2_05_bigint_branches/script.js"
);
const EXPECTED: &str = include_str!("parity2_05_bigint_branches/native.txt");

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
fn every_tier_matches_recorded_native() {
    for flag in [None, Some("--baseline-jit"), Some("--auto-jit")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
        command.args(flag);
        assert_eq!(output(&mut command), EXPECTED, "{flag:?}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    assert_eq!(output(&mut Command::new(native)), EXPECTED);
}
