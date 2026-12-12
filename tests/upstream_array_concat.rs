// SPDX-License-Identifier: BSD-3-Clause

//! Run the pinned array-concat stress test under an address-space cap.
//!
//! The upstream file is read from `WEBKIT_SOURCE`, so no checkout path is
//! committed. The test runs the Rust shell with
//! `ulimit -c 0` and a 768 MiB virtual-memory limit.

use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "120s";
const ADDRESS_SPACE_KB: &str = "786432";

#[test]
#[ignore = "needs WEBKIT_SOURCE pointing at the pinned WebKit checkout"]
fn array_concat_sparse_threshold_under_768_mib() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let upstream = root.join("JSTests/stress/array-concat-intrinsic-sparse-threshold.js");
    let result = run(&upstream);
    assert!(
        result.status.success(),
        "Rust shell failed under {TIMEOUT} and ulimit -v {ADDRESS_SPACE_KB} KiB: {}\n{}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
}

fn run(path: &std::path::Path) -> Output {
    Command::new("timeout")
        .args([
            TIMEOUT,
            "sh",
            "-c",
            "ulimit -c 0; ulimit -v \"$1\"; exec \"$2\" --max-instructions 60000000 \"$3\"",
            "sh",
            ADDRESS_SPACE_KB,
            env!("CARGO_BIN_EXE_jsc"),
        ])
        .arg(path)
        .output()
        .expect("run Rust shell under timeout and memory cap")
}
