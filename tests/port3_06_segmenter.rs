// SPDX-License-Identifier: BSD-3-Clause
//! Golden outputs from WebKit 6468bf53e0a3, system ICU 78.3 / Unicode 17.
#![cfg(feature = "system-icu")]

use std::process::Command;

fn paired(script: &str, expected: &str) -> Result<(), std::io::Error> {
    let run = |shell: &std::ffi::OsStr| -> Result<(), std::io::Error> {
        let output = Command::new(shell)
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .args(["-e", script])
            .output()?;
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?}: {output:?}"
        );
        assert_eq!(output.stdout, expected.as_bytes(), "{shell:?}");
        Ok(())
    };
    if let Some(native) = std::env::var_os("NATIVE_JSC") {
        run(&native)?;
    }
    run(env!("CARGO_BIN_EXE_jsc").as_ref())
}

#[test]
fn utf16_boundaries_and_independent_cursors() -> Result<(), std::io::Error> {
    paired(
        include_str!("port3_06_segmenter/boundaries.js"),
        include_str!("port3_06_segmenter/boundaries.txt"),
    )
}

#[test]
fn realm_brand_and_conversion_order() -> Result<(), std::io::Error> {
    paired(
        include_str!("port3_06_segmenter/observable.js"),
        include_str!("port3_06_segmenter/observable.txt"),
    )
}

#[test]
fn cursor_lifetime_and_sparse_survivors() -> Result<(), std::io::Error> {
    paired(
        include_str!("port3_06_segmenter/lifetime.js"),
        include_str!("port3_06_segmenter/lifetime.txt"),
    )
}
