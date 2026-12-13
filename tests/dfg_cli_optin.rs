// SPDX-License-Identifier: BSD-3-Clause

//! Verify the existing `--dfg-tier` opt-in path without changing the shared
//! CLI, dispatch, or scheduler policy. The native mixed backend stays a
//! library-level opt-in (`DfgTier::with_backend`); the shell never selects it
//! by default.

#![cfg(feature = "dfg-tier")]

use std::process::Command;

const SOURCE: &str = "let r = 0; for (let i = 0; i < 20; i++) r = r + i; print(r);";

fn run(args: &[&str]) -> (bool, String, String) {
    let exe = env!("CARGO_BIN_EXE_jsc");
    let out = Command::new(exe)
        .args(args)
        .output()
        .expect("built jsc shell must run");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn shell_defaults_off_and_dfg_tier_opt_in_still_works() {
    // Default: the DFG tier is never selected and no tier stats are emitted.
    let (ok, stdout, stderr) = run(&["-e", SOURCE]);
    assert!(ok, "default shell failed: {stderr}");
    assert_eq!(stdout.trim(), "190");
    assert!(
        !stderr.contains("dfg-tier:"),
        "DFG tier must stay off by default: {stderr}"
    );

    // Explicit opt-in: the existing CLI path accepts the flag and reports its
    // own counters on stderr while producing identical output.
    let (ok, stdout, stderr) = run(&["--dfg-tier", "--dfg-tier-stats", "-e", SOURCE]);
    assert!(ok, "opt-in shell failed: {stderr}");
    assert_eq!(stdout.trim(), "190");
    assert!(
        stderr.contains("dfg-tier:"),
        "opt-in must report DFG tier stats: {stderr}"
    );
    // The shared CLI still uses the reference backend, so no native counters
    // are reported: native transfer remains an explicit library opt-in.
    assert!(
        !stderr.contains("native_entries"),
        "default CLI must not enable the native mixed backend: {stderr}"
    );
}
