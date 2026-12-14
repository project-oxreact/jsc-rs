// SPDX-License-Identifier: BSD-3-Clause
//! Build one C client against pinned native JSC and against this library.

use std::path::{Path, PathBuf};
use std::process::Command;

fn native() -> PathBuf {
    PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"))
}

/// Cargo builds the cdylib next to the test, under deps or one level up.
fn rust_library() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let deps = test.parent().unwrap();
    [Some(deps), deps.parent()]
        .into_iter()
        .flatten()
        .find(|directory| directory.join("libjsc_rs.so").is_file())
        .expect("build the cdylib first")
        .to_owned()
}

fn run(client: &str, directory: &Path, library: &str) -> String {
    let stem = Path::new(client).file_stem().unwrap().to_string_lossy();
    let binary = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{stem}-{library}"));
    let include = native().join("JavaScriptCore");
    let compiled = Command::new("timeout")
        .args(["60s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror"])
        .args(["-Wno-unused-parameter", "-I"])
        .arg(include.join("Headers"))
        .arg("-I")
        .arg(include.join("PrivateHeaders"))
        .arg(client)
        .arg("-L")
        .arg(directory)
        .arg(format!("-l{library}"))
        .arg("-o")
        .arg(&binary)
        .status()
        .unwrap();
    assert!(compiled.success(), "C compilation failed: {compiled}");
    let output = Command::new("timeout")
        .arg("120s")
        .arg(&binary)
        .env("LD_LIBRARY_PATH", directory)
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{library}: {} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The client must print the same lines, at least `minimum` of them, against
/// both libraries.
pub fn compare(client: &str, minimum: usize) {
    let reference = run(client, &native().join("lib"), "JavaScriptCore");
    let actual = run(client, &rust_library(), "jsc_rs");
    assert!(reference.lines().count() >= minimum, "{reference}");
    for (index, (actual, reference)) in actual.lines().zip(reference.lines()).enumerate() {
        assert_eq!(actual, reference, "line {index}");
    }
    assert_eq!(actual, reference);
}
