// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit stress programs that call `map`, `filter` or `forEach` on a numeric typed
//! array, compared with the native shell on output and status. The programs stay in the WebKit
//! checkout; they are neither copied nor adapted.
//!
//! These are shell comparisons. Some stress files need extra harness options,
//! such as enabling `$vm`. Matching uncaught exceptions are counted separately
//! from successful runs and explicit refusals.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test upstream_typed_callbacks -- --include-ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

/// Stress programs under `JSTests/stress` that this engine runs to the end.
const PROGRAMS: [&str; 1] = ["put-by-val-known-int32.js"];

/// Large enough for the programs above, small enough that a program this engine runs slowly
/// stops with a budget error instead of running for minutes.
const BUDGET: &str = "100000000";

const ELEMENTS: [&str; 10] = [
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
];

const METHODS: [&str; 3] = [".map(", ".filter(", ".forEach("];

/// What this engine prints when it declines a program instead of running it, or stops it at
/// the instruction budget.
const REFUSALS: [&str; 5] = [
    "Execution error: Unsupported",
    "Execution error: BudgetExceeded",
    "Invalid or unsupported",
    "Unsupported ",
    "SyntaxError at",
];

#[derive(Debug)]
struct Run {
    success: bool,
    stdout: Vec<u8>,
    stderr: String,
}

fn required(name: &str) -> std::ffi::OsString {
    std::env::var_os(name).unwrap_or_else(|| panic!("set {name} to run the upstream comparison"))
}

fn stress_directory() -> PathBuf {
    PathBuf::from(required("WEBKIT_SOURCE")).join("JSTests/stress")
}

fn native(path: &Path) -> Run {
    let shell = required("NATIVE_JSC");
    let library = Path::new(&required("WEBKIT_RELEASE")).join("lib");
    let output = Command::new("timeout")
        .arg("300s")
        .arg(shell)
        .arg(path)
        .env("LD_LIBRARY_PATH", library)
        .output()
        .expect("run the native shell");
    Run {
        success: output.status.success(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn ours(path: &Path) -> Run {
    let output = Command::new("timeout")
        .arg("300s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .args(["--max-instructions", BUDGET])
        .arg(path)
        .output()
        .expect("run the shell");
    Run {
        success: output.status.success(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn upstream_typed_callback_programs_match_the_native_shell() {
    let directory = stress_directory();
    for name in PROGRAMS {
        let path = directory.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let expected = native(&path);
        assert!(
            expected.success && expected.stderr.is_empty(),
            "{name}: {}",
            expected.stderr
        );
        let actual = ours(&path);
        assert!(actual.success, "{name}: {}", actual.stderr);
        assert!(actual.stderr.is_empty(), "{name}: {}", actual.stderr);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn other_upstream_programs_match_or_are_refused_explicitly() {
    let directory = stress_directory();
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&directory).expect("read the stress directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|extension| extension != "js") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if ELEMENTS.iter().any(|name| text.contains(name))
            && METHODS.iter().any(|name| text.contains(name))
        {
            names.push(path);
        }
    }
    names.sort();
    assert!(names.len() >= 40, "only {} programs found", names.len());

    let (mut matched, mut refused, mut threw) = (0, 0, 0);
    for path in &names {
        let expected = native(path);
        let actual = ours(path);
        if actual.success {
            assert!(
                actual.stderr.is_empty(),
                "{}: {}",
                path.display(),
                actual.stderr
            );
            assert!(expected.success, "{}: native failed", path.display());
            assert_eq!(actual.stdout, expected.stdout, "{}", path.display());
            matched += 1;
        } else if REFUSALS.iter().any(|text| actual.stderr.starts_with(text)) {
            refused += 1;
        } else {
            // The program threw: the native shell must have thrown the same way.
            assert!(!expected.success, "{}: {}", path.display(), actual.stderr);
            // Native jsc appends the exception and stack to stdout. The
            // Rust shell writes the exception to stderr. Compare all script
            // output and the complete exception line before the native stack.
            let diagnostic = expected
                .stdout
                .strip_prefix(actual.stdout.as_slice())
                .unwrap_or_else(|| panic!("different script output: {}", path.display()));
            let headline = diagnostic.split(|&b| b == b'\n').next().unwrap();
            assert!(
                headline.starts_with(b"Exception: "),
                "{}: {expected:?}",
                path.display()
            );
            assert_eq!(
                actual
                    .stderr
                    .strip_suffix('\n')
                    .unwrap_or(&actual.stderr)
                    .as_bytes(),
                headline,
                "{}",
                path.display()
            );
            assert!(
                expected.stderr.is_empty(),
                "{}: {}",
                path.display(),
                expected.stderr
            );
            threw += 1;
        }
    }
    assert!(matched >= PROGRAMS.len(), "{matched} matched");
    assert_eq!(matched + refused + threw, names.len());
}
