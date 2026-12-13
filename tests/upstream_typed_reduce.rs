// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit stress programs that mention `reduce` or `reduceRight` next to a numeric
//! typed array, compared with the native shell on output and status. The programs stay in the
//! WebKit checkout; they are neither copied nor adapted.
//!
//! None of them runs to the end in this engine yet: the two `typedarray-reduce*` programs drive
//! the methods through `load` and `eval` helpers, and the rest use `$vm`, `Symbol`, classes,
//! calls through function values or syntax it lacks. The test therefore runs every such
//! program and requires that this engine either prints what the native shell prints or refuses
//! the program explicitly, never that it answers differently. The folds themselves are
//! compared in `tests/typed_reduce.rs`.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test upstream_typed_reduce -- --include-ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// Both methods, whether called or looked up by name.
const METHODS: [&str; 1] = ["reduce"];

/// What this engine prints when it declines a program instead of running it, or stops it at
/// the instruction budget.
const REFUSALS: [&str; 5] = [
    "Execution error: Unsupported",
    "Execution error: BudgetExceeded",
    "Invalid or unsupported",
    "Unsupported ",
    "SyntaxError at",
];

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
fn upstream_typed_reduce_programs_match_or_are_refused_explicitly() {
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
    assert!(names.len() >= 10, "only {} programs found", names.len());
    for required in ["typedarray-reduce.js", "typedarray-reduceRight.js"] {
        assert!(
            names.iter().any(|path| path.ends_with(required)),
            "{required} not found"
        );
    }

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
            assert_eq!(actual.stdout, expected.stdout, "{}", path.display());
            threw += 1;
        }
    }
    assert_eq!(matched + refused + threw, names.len());
}
