// SPDX-License-Identifier: BSD-3-Clause
//! Buffer storage churn with small buffers and short loops: dead buffers and views, transfers, copies, sorts and foreign-realm objects. The loops at the realm limits are in typed_storage_limits, which never runs the native shell.
//!
//! The scripts print what the native shell printed for them. The ignored test compares them
//! with the native shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test typed_storage_pressure -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and kills a shell
//! that outlives its timeout.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "gc1",
        include_str!("typed_storage_pressure/gc1.js"),
        include_str!("typed_storage_pressure/gc1.txt"),
    ),
    (
        "gc2",
        include_str!("typed_storage_pressure/gc2.js"),
        include_str!("typed_storage_pressure/gc2.txt"),
    ),
    (
        "gc3",
        include_str!("typed_storage_pressure/gc3.js"),
        include_str!("typed_storage_pressure/gc3.txt"),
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
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_cases(script, run_ours), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_cases(script, run_native);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_cases(script, run_ours), native, "{name}");
    }
}

/// The live comparison runs the native shell, so no script of it may ask for more than a few
/// kilobytes at once or loop more than a few dozen times.
#[test]
fn live_comparison_scripts_stay_small() {
    for (name, script, _) in SCRIPTS {
        for shift in script.split("<<").skip(1) {
            let digits: String = shift
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let bits: u32 = digits.parse().unwrap_or(0);
            assert!(bits <= 10, "{name}: 1 << {bits}");
        }
        for bound in script.split("i < ").skip(1) {
            let digits: String = bound.chars().take_while(char::is_ascii_digit).collect();
            let count: u32 = digits.parse().unwrap_or(0);
            assert!(count <= 32, "{name}: loop of {count}");
        }
    }
}
