// SPDX-License-Identifier: BSD-3-Clause
//! Original `JSTests/stress` Map and Set iterator scripts, run unmodified in
//! both shells. The table records, for each script, whether this engine runs
//! it and, when it does not, the reason. A script that changes state, or that
//! fails for any other reason, fails the test, so the table cannot go stale.
//!
//! ```text
//! WEBKIT_SOURCE=/path/to/WebKit NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test upstream_collection_iterators -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How a script fares here.
enum Outcome {
    /// Exits successfully with no output, as it does natively.
    Passes,
    /// The same, with a raised instruction budget, because the script makes
    /// about a million iterator steps and the default budget is ten million
    /// instructions.
    PassesWithBudget(&'static str),
    /// Fails with a message containing the text, for a reason that is not
    /// about map or set iterators.
    Fails(&'static str),
}
use Outcome::{Fails, Passes, PassesWithBudget};

const UPSTREAM: &[(&str, Outcome)] = &[
    (
        "map-iterator-fast-mid-iteration.js",
        PassesWithBudget("20000000"),
    ),
    ("map-iterator-materialize.js", Passes),
    ("map-iterator-materialize-one-path.js", Passes),
    ("map-iterator-sinking.js", Passes),
    ("map-set-iterators-next.js", Passes),
    (
        "map-set-iterator-next-entries-double-fixup-exit-ok.js",
        Passes,
    ),
    (
        "set-iterator-fast-keys-values-entries.js",
        PassesWithBudget("20000000"),
    ),
    (
        "set-iterator-fast-mid-iteration.js",
        PassesWithBudget("20000000"),
    ),
    ("set-iterator-materialize.js", Passes),
    ("set-iterator-materialize-one-path.js", Passes),
    ("set-iterator-sinking.js", Passes),
    ("map-iteration-oas.js", PassesWithBudget("4000000000")),
    (
        "map-iterator-fast-keys-values-entries.js",
        PassesWithBudget("4000000000"),
    ),
    // `Symbol.iterator`.
    (
        "array-from-set-iterator-fast-path.js",
        Fails("Unsupported class heritage from a native constructor"),
    ),
    (
        "map-iterator-fully-packed-table.js",
        PassesWithBudget("4000000000"),
    ),
    ("map-iterator-result-should-have-expected-shape.js", Passes),
    (
        "map-iterators-next-2.js",
        Fails("Invalid or unsupported binding element"),
    ),
    (
        "set-iterators-next-2.js",
        Fails("Invalid or unsupported binding element"),
    ),
    ("map-set-iterator-speculated-types.js", Passes),
    ("modify-set-during-iteration.js", Passes),
    ("set-iterator-result-should-have-expected-shape.js", Passes),
    (
        "map-set-iterator-next-intrinsic.js",
        PassesWithBudget("4000000000"),
    ),
    ("map-iterator-creation-fail.js", Passes),
    ("map-iterator-check-before-fail.js", Passes),
    // Array iterators (`[].entries()`).
    ("map-iterators-next.js", Passes),
    ("set-iterators-next.js", Passes),
    ("modify-map-during-iteration.js", Passes),
    // Five 64-element traversals per warmup iteration plus OSRExit probes.
    (
        "map-set-iterator-next-deferred-commit.js",
        PassesWithBudget("4000000000"),
    ),
    // A custom set-like object with a user-defined membership test.
    ("set-iteration-reference.js", Fails("opcode: \"op_call\"")),
    // Array.from.call with a custom constructor.
    (
        "array-from-set-length.js",
        Fails("TypeError: undefined is not an object (evaluating 'Array.from.call')"),
    ),
    // Generator syntax now parses. Both Array.from files subclass
    // native collection constructors, which are still unsupported.
    (
        "array-from-map-iterator.js",
        Fails("Unsupported class heritage from a native constructor"),
    ),
    (
        "array-from-set.js",
        Fails("Unsupported class heritage from a native constructor"),
    ),
    (
        "for-of-map-without-storage-in-generator.js",
        PassesWithBudget("30000000"),
    ),
    // Destructuring assignment, as opposed to declaration.
    (
        "destructuring-map-or-set-without-storage.js",
        Fails("invalid assignment or update target"),
    ),
    (
        "map-iteration.js",
        Fails("invalid assignment or update target"),
    ),
    ("map-clone.js", Passes),
];

struct Run {
    success: bool,
    output: String,
}

/// Runs a shell on the script from the script's own directory and kills it
/// after `seconds`.
fn run(
    shell: &Path,
    release: Option<&Path>,
    dir: &Path,
    (file, args): (&str, &[&str]),
    seconds: u64,
) -> Run {
    let mut command = Command::new(shell);
    command
        .args(args)
        .arg(file)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = release {
        command.env("LD_LIBRARY_PATH", release.join("lib"));
    }
    let mut child = command.spawn().expect("the shell starts");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{} timed out on {file}", shell.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    Run {
        success: out.status.success(),
        output: String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr),
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_map_and_set_iterator_scripts_in_both_shells() {
    let source = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let dir = source.join("JSTests/stress");
    let native = PathBuf::from(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
    assert!(native.is_file(), "NATIVE_JSC is not a file");
    let release = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let ours = PathBuf::from(env!("CARGO_BIN_EXE_jsc"));

    for (file, outcome) in UPSTREAM {
        assert!(dir.join(file).is_file(), "missing {file}");
        let reference = run(&native, Some(&release), &dir, (file, &[]), 60);
        assert!(
            reference.success && reference.output.is_empty(),
            "{file} natively: {}",
            reference.output
        );
        let args: &[&str] = match outcome {
            PassesWithBudget(limit) => &["--max-instructions", limit],
            _ => &[],
        };
        let result = run(&ours, None, &dir, (file, args), 180);
        match outcome {
            Passes | PassesWithBudget(_) => assert!(
                result.success && result.output.is_empty(),
                "{file}: {}",
                result.output
            ),
            Fails(reason) => assert!(
                !result.success && result.output.contains(reason),
                "{file} should fail with {reason:?}: {}",
                result.output
            ),
        }
    }
}
