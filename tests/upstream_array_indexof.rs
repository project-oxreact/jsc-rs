// SPDX-License-Identifier: BSD-3-Clause
use std::path::PathBuf;
use std::process::Command;

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn nested_noinline_array_indexof() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/array-indexof.js");
    assert!(path.is_file(), "missing {}", path.display());
    // Run the original assertions and testLoopCount in both shells.
    let run = |bin: &std::ffi::OsStr| {
        let output = Command::new("timeout")
            .arg("30s")
            .arg(bin)
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{bin:?}: {output:?}"
        );
        output.stdout
    };
    let expected = run(&std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), expected);
}
