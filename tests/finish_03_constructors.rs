// SPDX-License-Identifier: BSD-3-Clause
//! JSObjectMakeFunction and the constructor API, compared with pinned native
//! JSC through one C client built against each library.

use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_constructors() {
    let native = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    // Cargo builds the cdylib next to this test, under deps or one level up.
    let deps = std::env::current_exe().unwrap();
    let deps = deps.parent().unwrap();
    let rust = [Some(deps), deps.parent()]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("libjsc_rs.so").is_file())
        .expect("build the cdylib first");
    let run = |directory: &Path, library: &str| {
        let binary = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("constructors-{library}"));
        let compiled = Command::new("timeout")
            .args(["30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(native.join("JavaScriptCore/Headers"))
            .arg("tests/finish_03/constructors.c")
            .arg("-L")
            .arg(directory)
            .arg(format!("-l{library}"))
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap();
        assert!(compiled.success(), "C compilation failed: {compiled}");
        let output = Command::new("timeout")
            .arg("60s")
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
    };
    let reference = run(&native.join("lib"), "JavaScriptCore");
    let actual = run(rust, "jsc_rs");
    assert_eq!(reference.lines().count(), 173);
    for (index, (actual, reference)) in actual.lines().zip(reference.lines()).enumerate() {
        assert_eq!(actual, reference, "line {index}");
    }
    assert_eq!(actual, reference);
}
