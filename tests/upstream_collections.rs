// SPDX-License-Identifier: BSD-3-Clause
//! Original `JSTests/stress` Map and Set scripts that touch construction,
//! `get`, `set`, `has`, `add`, `delete`, `clear` and `size`, run unmodified in
//! both shells. The table records, for each script, whether this engine runs
//! it and, when it does not, the reason. A script that changes state, or that
//! fails for any other reason, fails the test, so the table cannot go stale.
//!
//! ```text
//! WEBKIT_SOURCE=/path/to/WebKit NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test upstream_collections -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How a script fares here.
enum Outcome {
    /// Exits successfully with no output, as it does natively.
    Passes,
    /// Fails with a message containing the text, for a reason that is not
    /// about maps or sets.
    Fails(&'static str),
}
use Outcome::{Fails, Passes};

const UPSTREAM: &[(&str, Outcome)] = &[
    ("map-clear-get.js", Passes),
    ("map-delete.js", Passes),
    ("map-size-dfg.js", Passes),
    ("map-with-nan.js", Passes),
    ("map-rehash-2.js", Passes),
    ("map-get-string-key-atom-compare.js", Passes),
    ("map-set-does-not-clobber-set-has.js", Passes),
    ("set-add-does-not-clobber-map-get.js", Passes),
    ("map-set-clobber-map-get.js", Passes),
    ("set-clear-has.js", Passes),
    ("set-prototype-union-empty-sets.js", Passes),
    ("set-prototype-difference-empty-sets.js", Passes),
    ("set-prototype-isSubsetOf-empty-sets.js", Passes),
    ("set-prototype-isSupersetOf-empty-sets.js", Passes),
    ("set-prototype-isDisjointFrom-empty-sets.js", Passes),
    // `Symbol` values.
    ("map-untyped-normalize.js", Passes),
    ("map-untyped-normalize-cse.js", Passes),
    // Building a map from a symbol is not supported.
    (
        "map-constructor.js",
        Fails("Unsupported { offset: 258, opcode: \"op_call\" }"),
    ),
    (
        "set-constructor.js",
        Fails("Unsupported { offset: 236, opcode: \"op_call\" }"),
    ),
    ("map-set-check-failure.js", Passes),
    ("set-add-check-failure.js", Passes),
    // `Math.random`.
    ("map-rehash.js", Passes),
    // The oversized string exceeds the host string budget before insertion.
    ("map-rehash-oom.js", Fails("StringLimit")),
    // A million calls, which exceeds the instruction budget.
    ("map-b3-licm-infinite-loop.js", Fails("BudgetExceeded")),
    // Destructuring the arrays returned by the test helpers.
    ("map-set-change-get.js", Passes),
    ("map-set-cse.js", Passes),
    ("set-add-cse.js", Passes),
    ("set-add-clobber-set-has.js", Passes),
    ("map-set-create-bucket.js", Passes),
    ("set-add-create-bucket.js", Passes),
    ("map-cse-correctness.js", Passes),
    (
        "map-set-does-not-clobber-weak-map-get.js",
        Fails("Unsupported constructor"),
    ),
    ("map-set-clone-large-table.js", Passes),
    // Subclasses.
    ("map-inherit-set.js", Fails("Unsupported class heritage")),
    ("set-inherit-add.js", Fails("Unsupported class heritage")),
];

struct Run {
    success: bool,
    output: String,
}

/// Runs a shell on the script from the script's own directory and kills it
/// after `seconds`.
fn run(shell: &Path, release: Option<&Path>, dir: &Path, file: &str, seconds: u64) -> Run {
    let mut command = Command::new(shell);
    if release.is_none() && file == "map-untyped-normalize-cse.js" {
        command.args(["--max-instructions", "100000000"]);
    }
    command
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
fn upstream_map_and_set_scripts_in_both_shells() {
    let source = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let dir = source.join("JSTests/stress");
    let native = PathBuf::from(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
    assert!(native.is_file(), "NATIVE_JSC is not a file");
    let release = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let ours = PathBuf::from(env!("CARGO_BIN_EXE_jsc"));

    for (file, outcome) in UPSTREAM {
        assert!(dir.join(file).is_file(), "missing {file}");
        let reference = run(&native, Some(&release), &dir, file, 60);
        assert!(
            reference.success && reference.output.is_empty(),
            "{file} natively: {}",
            reference.output
        );
        let result = run(&ours, None, &dir, file, 60);
        match outcome {
            Passes => assert!(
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
