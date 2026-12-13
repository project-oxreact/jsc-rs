// SPDX-License-Identifier: BSD-3-Clause
//! Buffer storage at the realm limits: dead buffers and views, transfers, copies and sorts of
//! up to 16 MiB must hand their reserved bytes back, so loops that allocate far more than the
//! live limit in total still run. These are deterministic regression tests of this engine only.
//! The stored outputs were taken from the native shell once; the live comparison with it uses
//! the small loops of `typed_storage_pressure`, never these.

use std::process::Command;

/// Each script with the output the native shell gave for it when these were recorded. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "gc1",
        include_str!("typed_storage_limits/gc1.js"),
        include_str!("typed_storage_limits/gc1.txt"),
    ),
    (
        "gc2",
        include_str!("typed_storage_limits/gc2.js"),
        include_str!("typed_storage_limits/gc2.txt"),
    ),
    (
        "gc3",
        include_str!("typed_storage_limits/gc3.js"),
        include_str!("typed_storage_limits/gc3.txt"),
    ),
];

/// The program for each `show(...)` line of `script`, led by its preamble.
fn cases(script: &str) -> Vec<String> {
    let preamble: Vec<&str> = script
        .lines()
        .filter(|line| !line.starts_with("show("))
        .collect();
    script
        .lines()
        .filter(|line| line.starts_with("show("))
        .map(|line| format!("{}\n{line}\n", preamble.join("\n")))
        .collect()
}

fn run_cases(script: &str, run: fn(&str) -> String) -> String {
    cases(script).iter().map(|case| run(case)).collect()
}

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_the_recorded_output() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_cases(script, run_ours), *expected, "{name}");
    }
}
