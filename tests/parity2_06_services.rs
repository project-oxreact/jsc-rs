// SPDX-License-Identifier: BSD-3-Clause
use std::process::Command;

fn pair(script: &str, expected: &str) {
    let run = |exe: &std::ffi::OsStr| {
        let out = Command::new(exe)
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .args(["-e", script])
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{exe:?}: {out:?}"
        );
        assert_eq!(String::from_utf8(out.stdout).unwrap(), expected, "{exe:?}");
    };
    if let Some(native) = std::env::var_os("NATIVE_JSC") {
        run(&native)
    }
    run(env!("CARGO_BIN_EXE_jsc").as_ref());
}

#[test]
fn numeric_legacy_brand_and_multi_digit_borrow() {
    pair(
        include_str!("parity2_06_services/numeric.js"),
        include_str!("parity2_06_services/numeric.txt"),
    );
}
