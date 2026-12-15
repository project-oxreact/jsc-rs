// SPDX-License-Identifier: BSD-3-Clause
//! Accepted, rejected, trapping and round-trip cases of each opcode family,
//! against the pinned native shell's output, in every tier mode. The counters
//! of `--wasm-tier-report` show which families ran compiled code.

use std::path::Path;
use std::process::{Command, Output};

const MATRIX: &str = include_str!("parity2_09_matrix/matrix.js");
const GOLDEN: &str = include_str!("parity2_09_matrix/matrix.golden");

/// The text above the first marker, and each family's name and program.
fn families() -> (&'static str, Vec<(&'static str, &'static str)>) {
    let mut chunks = MATRIX.split("\n// ---- ");
    let prelude = chunks.next().expect("a prelude");
    let families = chunks
        .map(|chunk| chunk.split_once(" ----\n").expect("a name line"))
        .collect();
    (prelude, families)
}

fn run(shell: &Path, arguments: &[&str], name: &str, program: &str) -> Output {
    let (prelude, _) = families();
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_matrix_{}_{}_{}.js",
        std::process::id(),
        arguments.join("_").replace('=', "_"),
        name.replace(' ', "_"),
    ));
    std::fs::write(&file, format!("{prelude}\n{program}")).expect("write the program");
    let output = Command::new(shell)
        .args(arguments)
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    output
}

/// What every family prints, one after another.
fn printed(shell: &Path, arguments: &[&str]) -> String {
    let mut printed = String::new();
    for (name, program) in families().1 {
        let output = run(shell, arguments, name, program);
        assert!(output.status.success(), "{name}: {output:?}");
        printed += &String::from_utf8_lossy(&output.stdout);
    }
    printed
}

fn matches_golden(arguments: &[&str]) {
    let printed = printed(env!("CARGO_BIN_EXE_jsc").as_ref(), arguments);
    for (ours, theirs) in printed.lines().zip(GOLDEN.lines()) {
        assert_eq!(ours, theirs, "{arguments:?}");
    }
    assert_eq!(printed.lines().count(), GOLDEN.lines().count());
}

#[test]
fn the_default_tiers_print_what_native_printed() {
    matches_golden(&[]);
}

#[test]
fn compiling_everything_prints_what_native_printed() {
    matches_golden(&["--wasm-tier-all"]);
}

#[test]
fn the_interpreter_prints_what_native_printed() {
    matches_golden(&["--useBBQJIT=false", "--useOMGJIT=false"]);
}

/// A switched-off feature changes the output, so the comparison can fail.
#[test]
fn a_switched_off_feature_does_not_match() {
    let (_, families) = families();
    let (name, program) = families
        .iter()
        .find(|(name, _)| *name == "SIMD")
        .expect("the SIMD family");
    let output = run(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--useWasmSIMD=false"],
        name,
        program,
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(!GOLDEN.contains(&*printed), "{printed}");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_matrix() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    assert_eq!(printed(native.as_ref(), &[]), GOLDEN);
}

/// The sum of `native-runs` over the rows of one family.
#[cfg(all(
    feature = "wasm-b3",
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "macos")
))]
fn native_runs(arguments: &[&str], name: &str, program: &str) -> u64 {
    let arguments = [arguments, &["--wasm-tier-report"]].concat();
    let output = run(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &arguments,
        name,
        program,
    );
    assert!(output.status.success(), "{name}: {output:?}");
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(report.contains("wasm-tier "), "{name}: {report}");
    report
        .split_whitespace()
        .filter_map(|word| word.strip_prefix("native-runs="))
        .map(|count| count.parse::<u64>().expect("a count"))
        .sum()
}

/// Compiled code runs in every family when everything is compiled, and in none
/// with the compiled tiers off.
#[cfg(all(
    feature = "wasm-b3",
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "macos")
))]
#[test]
fn every_family_runs_compiled_code() {
    for (name, program) in families().1 {
        assert_ne!(
            native_runs(&["--wasm-tier-all"], name, program),
            0,
            "{name}"
        );
        assert_eq!(
            native_runs(&["--useBBQJIT=false", "--useOMGJIT=false"], name, program),
            0,
            "{name}"
        );
    }
}
