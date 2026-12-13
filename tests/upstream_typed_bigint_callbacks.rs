// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit stress programs that mention a BigInt typed array and call one of its
//! callback methods (`forEach`, `map`, `filter`, the searches and the folds), compared with the
//! native shell on output and status. The programs stay in the WebKit checkout; they are neither
//! copied nor adapted.
//!
//! Few of them are about these methods: they use `.map` and its relatives on plain arrays, and
//! features this engine does not have yet (`Atomics`, constructor values, spread, `$vm`). The
//! test therefore runs every stress program that mentions both and requires that this engine
//! either prints what the native shell prints or refuses the program explicitly, never that it
//! answers differently.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test upstream_typed_bigint_callbacks -- --include-ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

/// Large enough for the programs above, small enough that a program this engine runs slowly
/// stops with a budget error instead of running for minutes.
const BUDGET: &str = "100000000";

const ELEMENTS: [&str; 2] = ["BigInt64Array", "BigUint64Array"];

const METHODS: [&str; 11] = [
    ".map(",
    ".filter(",
    ".forEach(",
    ".every(",
    ".some(",
    ".find(",
    ".findIndex(",
    ".findLast(",
    ".findLastIndex(",
    ".reduce(",
    ".reduceRight(",
];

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
fn upstream_programs_on_bigint_views_match_or_are_refused_explicitly() {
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
    assert!(names.len() >= 4, "only {} programs found", names.len());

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
