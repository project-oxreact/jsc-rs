// SPDX-License-Identifier: BSD-3-Clause
//! Reflective operations on a deferred module namespace evaluate the module
//! where the pinned shell does, and an uninitialized export throws instead of
//! failing inside the engine. `operations.txt` holds one expression over `ns`
//! per line; each runs against a module of its own that prints when evaluated.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_deferred_namespace -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

const OPERATIONS: &str = include_str!("parity2_05_deferred_namespace/operations.txt");
const EXPECTED: &str = include_str!("parity2_05_deferred_namespace/native.txt");
const UNINITIALIZED: &str = include_str!("parity2_05_deferred_namespace/uninitialized.mjs");
const UNINITIALIZED_EXPECTED: &str =
    include_str!("parity2_05_deferred_namespace/uninitialized.txt");

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("parity2-05-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn output(command: &mut Command) -> String {
    let out = command.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Runs every operation, with `run` choosing the shell and its arguments.
fn operations(dir: &Path, run: impl Fn(&Path) -> Command) -> String {
    let mut all = String::new();
    for (index, operation) in OPERATIONS.lines().enumerate() {
        std::fs::write(
            dir.join("lib.mjs"),
            format!("print(\"  eval {index}\"); export let x = {index}\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("main.mjs"),
            format!(
                "import defer * as ns from \"./lib.mjs\";\n\
                 try {{ const r = {operation}; print({index}, String(r)) }}\n\
                 catch (e) {{ print({index}, e.constructor.name) }}\n"
            ),
        )
        .unwrap();
        all.push_str(&output(run(dir).current_dir(dir)));
    }
    all
}

fn shell(_: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
    command.args([
        "--module-source",
        "lib.mjs=lib.mjs",
        "--module-file=main.mjs",
    ]);
    command
}

#[test]
fn deferred_operations_match_recorded_native() {
    let dir = workspace("deferred");
    assert_eq!(operations(&dir, shell), EXPECTED);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn uninitialized_exports_throw_like_recorded_native() {
    let dir = workspace("uninitialized");
    std::fs::write(dir.join("tdz.mjs"), UNINITIALIZED).unwrap();
    let ours = output(
        Command::new(env!("CARGO_BIN_EXE_jsc"))
            .arg("--module-file=tdz.mjs")
            .current_dir(&dir),
    );
    assert_eq!(ours, UNINITIALIZED_EXPECTED);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    let dir = workspace("native");
    let run = |_: &Path| {
        let mut command = Command::new(&native);
        command.args(["--useImportDefer=1", "-m", "main.mjs"]);
        command
    };
    assert_eq!(operations(&dir, run), EXPECTED);
    std::fs::write(dir.join("tdz.mjs"), UNINITIALIZED).unwrap();
    let ours = output(
        Command::new(&native)
            .args(["-m", "tdz.mjs"])
            .current_dir(&dir),
    );
    assert_eq!(ours, UNINITIALIZED_EXPECTED);
    std::fs::remove_dir_all(dir).unwrap();
}
