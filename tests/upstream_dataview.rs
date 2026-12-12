// SPDX-License-Identifier: BSD-3-Clause
//! The pinned WebKit `DataView` stress programs that this engine can run, compared with the
//! native shell on output and status. The programs stay in the WebKit checkout; they are
//! neither copied nor adapted. The other `DataView` stress programs use features this engine
//! does not have yet (BigInt, `globalThis`, error constructors as values, calls through
//! function values, some operators and constructors); it reports each of them as unsupported
//! at compile or run time instead of answering wrongly.
//!
//! ```text
//! WEBKIT_SOURCE=<WebKit checkout> NATIVE_JSC=<path to jsc> \
//!     cargo test --test upstream_dataview -- --include-ignored
//! ```

use std::path::PathBuf;
use std::process::Command;

/// Stress programs under `JSTests/stress`.
const PROGRAMS: [&str; 8] = [
    "dataview-construct.js",
    "dataview-prototype-accessors.js",
    "data-view-byte-length-oob-exit.js",
    "data-view-float-16.js",
    "data-view-set-intrinsic-undefined-result-2.js",
    "dataview-get-cse.js",
    "dataview-jit-get.js",
    "dataview-jit-set.js",
];

/// The loops in the largest programs need more than the shell's default budget.
const BUDGET: &str = "1000000000";

fn run(shell: &std::ffi::OsStr, budget: Option<&str>, path: &std::path::Path) -> (bool, Vec<u8>) {
    let mut command = Command::new("timeout");
    command.arg("300s").arg(shell);
    if let Some(budget) = budget {
        command.args(["--max-instructions", budget]);
    }
    let output = command.arg(path).output().expect("run the shell");
    assert!(
        output.stderr.is_empty(),
        "{shell:?} on {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), output.stdout)
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn upstream_dataview_programs_match_the_native_shell() {
    let source = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let release = std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE");
    for name in PROGRAMS {
        let path = source.join("JSTests/stress").join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let library = std::path::Path::new(&release).join("lib");
        let mut native_run = Command::new("timeout");
        let output = native_run
            .arg("300s")
            .arg(&native)
            .arg(&path)
            .env("LD_LIBRARY_PATH", library)
            .output()
            .expect("run the native shell");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let (ok, stdout) = run(env!("CARGO_BIN_EXE_jsc").as_ref(), Some(BUDGET), &path);
        assert!(ok, "{name} failed");
        assert_eq!(stdout, output.stdout, "{name}");
    }
}
