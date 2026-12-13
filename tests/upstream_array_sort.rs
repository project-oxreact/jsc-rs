// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit stress programs that sort an array, in the default order or with a
//! comparator, compared with the native shell on output and status. The programs stay in the WebKit checkout; they are
//! neither copied nor adapted.
//!
//! Most of the programs named for sorting use features this engine does not have yet
//! (`$vm`, `noInline`, classes, calls through function values, huge loops). The second test
//! therefore runs every stress program named for sorting that calls the methods and requires that this engine either prints what the native shell prints, refuses
//! the program explicitly, or throws what the native shell throws, never that it answers
//! differently.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test upstream_array_sort -- --include-ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

/// Stress programs under `JSTests/stress` that this engine runs to the end.
const PROGRAMS: [&str; 22] = [
    "array-default-sort-radix-edge-cases.js",
    "array-sort-bad-comparator.js",
    "array-sort-default-comparator-stability.js",
    "array-sort-inline-ai-cell-butterfly-validation.js",
    "array-sort-inline-closure-comparator.js",
    "array-sort-inline-comparator-speculation-exit.js",
    "array-sort-inline-constant-comparator.js",
    "array-sort-inline-contiguous-undefined.js",
    "array-sort-inline-contiguous.js",
    "array-sort-inline-holey.js",
    "array-sort-inline-len2.js",
    "array-sort-inline-osr-exit-in-comparator-with-spread.js",
    "array-sort-inline-polymorphic-comparator.js",
    "array-sort-inline-small.js",
    "array-sort-nested-comparator-call-ignore-result.js",
    "array-sort-nested-comparator-tail-call.js",
    "async-generator-driver-cached-result-concurrent-drivers.js",
    "early-return-from-builtin2.js",
    "microtask-call-caching.js",
    "sort-array-with-undecided.js",
    "sort-galloping-merge-optimizations.js",
    "sorting-boolean-result-comparator.js",
];

/// Large enough for the programs above, small enough that a program this engine runs slowly
/// stops with a budget error instead of running for minutes.
const BUDGET: &str = "100000000";

/// Testing every default order and alternating script comparators both
/// execute more than 100 million instructions with observable conversion.
const LARGE_BUDGET: &str = "400000000";
const LARGE_PROGRAMS: [&str; 2] = [
    "array-default-sort-radix-edge-cases.js",
    "array-sort-inline-polymorphic-comparator.js",
];

/// What this engine prints when it declines a program instead of running it, stops it at the
/// instruction budget, or reaches the call depth it allows, which is lower than the native
/// shell's.
const REFUSALS: [&str; 6] = [
    "Execution error: Unsupported",
    "Execution error: BudgetExceeded",
    "Execution error: StackOverflow",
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

/// Whether `text` calls `sort` or `toSorted`.
fn calls_sort(text: &str) -> bool {
    text.contains(".sort(") || text.contains(".toSorted(")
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

fn budget(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|name| name.to_str());
    if LARGE_PROGRAMS.iter().any(|large| Some(*large) == name) {
        LARGE_BUDGET
    } else {
        BUDGET
    }
}

fn ours(path: &Path) -> Run {
    let output = Command::new("timeout")
        .arg("300s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .args(["--max-instructions", budget(path)])
        .arg(path)
        .output()
        .expect("run the shell");
    Run {
        success: output.status.success(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Native jsc appends the exception and stack to stdout; this shell writes the
/// exception to stderr. Compare the script output and the complete exception
/// line before the native stack.
fn assert_matching_exception(path: &Path, expected: &Run, actual: &Run) {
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
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn upstream_array_sort_programs_match_the_native_shell() {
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
fn array_sort_inline_mixed_sizes_matches_native_reference_error() {
    let path = stress_directory().join("array-sort-inline-mixed-sizes.js");
    assert!(path.is_file(), "missing {}", path.display());
    let expected = native(&path);
    let actual = ours(&path);
    assert!(!expected.success, "{}: native succeeded", path.display());
    assert!(!actual.success, "{}: {}", path.display(), actual.stderr);
    assert_matching_exception(&path, &expected, &actual);
    assert!(
        actual
            .stderr
            .contains("ReferenceError: Can't find variable: $vm"),
        "{}: {}",
        path.display(),
        actual.stderr
    );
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
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if !name.contains("sort") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if calls_sort(&text) {
            names.push(path);
        }
    }
    names.sort();
    assert!(names.len() >= 15, "only {} programs found", names.len());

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
            assert_matching_exception(path, &expected, &actual);
            threw += 1;
        }
    }
    // The programs above that are named for sorting are among the candidates.
    let named = PROGRAMS.iter().filter(|name| name.contains("sort")).count();
    assert!(matched >= named, "{matched} matched, {named} expected");
    assert_eq!(matched + refused + threw, names.len());
}
