// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit stress programs that use `BigInt64Array` or `BigUint64Array`, compared with
//! the native shell on output and status. The programs stay in the WebKit checkout; they are
//! neither copied nor adapted.
//!
//! Most of them need features this engine does not have yet: the other methods of the BigInt
//! views (`sort`, `with`, the callbacks), `Atomics`, detaching, function values, `$vm`, or syntax.
//! The second test therefore runs every stress program that names the BigInt views and requires
//! that this engine either prints what the native shell prints or refuses the program
//! explicitly, never that it answers differently.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test upstream_typed_bigint -- --include-ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

/// Stress programs under `JSTests/stress` that this engine runs to the end.
const PROGRAMS: [&str; 14] = [
    "array-prototype-copyWithin-rab-BigInt64.js",
    "bigint-array-byte-offset.js",
    "bigint-array-set.js",
    "bigint-typed-array-byte-offset.js",
    "bigint-typed-array-constructor-undefined.js",
    "bigint-typed-array-fill.js",
    "bigint-typed-array-lastIndexOf-exception-check.js",
    "bigint-typed-array-search-compares-exact-values.js",
    "bigint64array-bytelength.js",
    "bigint64array-get-by-val.js",
    "date-set-time-purify-nan.js",
    "marked-buffer-fill-should-be-gc-aware.js",
    "typedarray-constructor-jit-compliant-toindex-firstarg-biguint64.js",
    "typedarray-constructor-jit-compliant-toindex-firstarg-bitint64.js",
];

/// Large enough for the programs above, small enough that a program this engine runs slowly
/// stops with a budget error instead of running for minutes.
const BUDGET: &str = "100000000";

/// The element types this test is about.
const ELEMENTS: [&str; 2] = ["BigInt64Array", "BigUint64Array"];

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
fn upstream_typed_bigint_programs_match_the_native_shell() {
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
        if ELEMENTS.iter().any(|name| text.contains(name)) {
            names.push(path);
        }
    }
    names.sort();
    assert!(names.len() >= 70, "only {} programs found", names.len());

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
            // JSC prints an uncaught exception and its stack on stdout.
            // Our shell reports the exception on stderr without the stack.
            // Compare all preceding output and the complete exception line.
            let diagnostic = actual
                .stderr
                .strip_prefix("Exception: ")
                .expect("uncaught exception");
            let native = expected
                .stdout
                .strip_prefix(actual.stdout.as_slice())
                .expect("same output before throw");
            let mut lines = native.split(|&byte| byte == b'\n');
            let message = format!("Exception: {}", diagnostic.trim_end());
            assert_eq!(lines.next(), Some(message.as_bytes()), "{}", path.display());
            assert!(
                lines.all(|line| line.is_empty() || line.contains(&b'@')),
                "{}",
                path.display()
            );
            threw += 1;
        }
    }
    assert!(matched >= PROGRAMS.len(), "{matched} matched");
    assert_eq!(matched + refused + threw, names.len());
}
