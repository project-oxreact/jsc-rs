// SPDX-License-Identifier: BSD-3-Clause
//! The same public C client exercises the pinned library and this profile's
//! cdylib. It needs a WebKit kit, but never builds a nested Cargo target.
use std::path::{Path, PathBuf};
use std::process::Command;

fn build(webkit: &Path, lib: &Path, name: &str, client: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{client}-{name}"));
    let status = Command::new("timeout")
        .args([
            "30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pthread", "-I",
        ])
        .arg(webkit.join("JavaScriptCore/Headers"))
        .arg(format!("tests/parity2_02/{client}.c"))
        .arg("-L")
        .arg(lib)
        .arg(format!("-l{name}"))
        .arg("-o")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "compiling {name} failed: {status}");
    path
}

fn run(path: &Path, lib: &Path, stress: bool, profile: bool) -> (String, String) {
    let mut command = Command::new("timeout");
    command
        .arg("60s")
        .arg(path)
        .env("LD_LIBRARY_PATH", lib)
        .env_remove("JSCRS_HOST_STATS");
    if profile {
        command.env("JSCRS_HOST_STATS", "1");
    }
    if stress {
        command.arg("3000");
    }
    let output = command.output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let stats = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success() && (profile || stats.is_empty()),
        "{path:?} exited {}\n{text}\n{stats}",
        output.status
    );
    (text, stats)
}

#[test]
#[ignore = "requires WEBKIT_RELEASE public headers and library, cc, pthreads and timeout"]
fn pinned_retained_calls_reenter_in_order_and_reuse_operator_code() {
    let webkit = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").unwrap());
    let native = webkit.join("lib");
    let exe = std::env::current_exe().unwrap();
    let rust = exe.parent().unwrap();
    assert!(
        rust.join("libjsc_rs.so").is_file(),
        "missing sibling cdylib"
    );
    let reference = build(&webkit, &native, "JavaScriptCore", "retained");
    let candidate = build(&webkit, rust, "jsc_rs", "retained");
    for (stress, expected, fields) in [
        (
            false,
            "order 1j2j30xj4j0 caller=1 nested=1\n",
            [
                "calls=6",
                "direct=5",
                "fallback=1",
                "yields=1",
                "resumes=1",
                "throws=2",
            ],
        ),
        (
            true,
            "construct=3000 instanceof=6000 stringify=3000\n",
            [
                // Each construction is two calls: the operator which gathers
                // the arguments, and Reflect.construct, whose errors name no
                // source text, as the reference's C call has none.
                "calls=15000",
                "direct=3000",
                "fallback=12000",
                "operator_entries=3",
                "operator_hits=11997",
                "throws=0",
            ],
        ),
    ] {
        assert_eq!(run(&reference, &native, stress, false).0, expected);
        assert_eq!(run(&candidate, rust, stress, false).0, expected);
        let (actual, stats) = run(&candidate, rust, stress, true);
        assert_eq!(actual, expected);
        for field in fields.into_iter().chain(["failures=0"]) {
            assert!(
                stats.split_whitespace().any(|v| v == field),
                "{field} missing in {stats}"
            );
        }
    }
}

#[test]
#[ignore = "requires WEBKIT_RELEASE public headers and library, cc, pthreads and timeout"]
fn retained_callbacks_preserve_throws_and_effects_under_contention() {
    let webkit = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").unwrap());
    let native = webkit.join("lib");
    let exe = std::env::current_exe().unwrap();
    let rust = exe.parent().unwrap();
    for (lib, library) in [(native.as_path(), "JavaScriptCore"), (rust, "jsc_rs")] {
        let binary = build(&webkit, lib, library, "retained_threads");
        assert_eq!(run(&binary, lib, false, false).0, "callbacks=2800\n");
    }
}
