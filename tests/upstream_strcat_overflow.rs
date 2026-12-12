// SPDX-License-Identifier: BSD-3-Clause

//! Run the pinned upstream strcat overflow test with the Rust shell only.
//!
//! The upstream file is read from `WEBKIT_SOURCE`, so no checkout path is
//! committed. Execute the file unchanged, including shell controls, under
//! an external timeout and address-space cap.

use std::path::{Path, PathBuf};
use std::process::Command;

const TIMEOUT: &str = "20s";
const ADDRESS_SPACE_KB: &str = "524288";

#[test]
#[ignore = "needs WEBKIT_SOURCE pointing at the pinned WebKit checkout"]
fn upstream_strcat_string_overflow_is_catchable() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let upstream = source_root.join("JSTests/stress/exception-in-strcat-string-overflow.js");
    let result = run_shell(&upstream);
    assert!(
        result.status.success(),
        "Rust shell failed under {TIMEOUT} and ulimit -v {ADDRESS_SPACE_KB} KiB: {}\n{}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
}

fn run_shell(path: &Path) -> std::process::Output {
    let shell = env!("CARGO_BIN_EXE_jsc");
    Command::new("timeout")
        .args([
            TIMEOUT,
            "sh",
            "-c",
            "ulimit -v \"$1\"; exec \"$2\" \"$3\"",
            "sh",
            ADDRESS_SPACE_KB,
            shell,
        ])
        .arg(path)
        .output()
        .expect("run Rust shell under timeout and memory cap")
}
