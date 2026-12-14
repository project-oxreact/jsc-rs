// SPDX-License-Identifier: BSD-3-Clause
//! `Intl.DisplayNames` output, exceptions included, against snapshots recorded
//! from the pinned C++ JSC (WebKit 6468bf53) under TZ=UTC and LANG=C.UTF-8.
//! When `NATIVE_JSC` names that shell, it is checked against the same snapshot.
//! Record a snapshot again with:
//!   TZ=UTC LANG=C.UTF-8 $NATIVE_JSC NAME.js > NAME.expected

use std::path::Path;
use std::process::Command;

fn check(shell: &Path, script: &str, expected: &str) -> std::io::Result<()> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/port3_display_names")
        .join(script);
    let output = Command::new(shell)
        .arg(&script)
        .env("TZ", "UTC")
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let name = shell.display();
    assert!(
        output.status.success(),
        "{name}: {}\n{stderr}",
        output.status
    );
    assert_eq!(stderr, "", "{name} wrote to stderr");
    for (index, (actual, wanted)) in stdout.lines().zip(expected.lines()).enumerate() {
        assert_eq!(actual, wanted, "{name}: line {} differs", index + 1);
    }
    assert_eq!(stdout, expected, "{name}: output length differs");
    Ok(())
}

fn paired(script: &str, expected: &str) -> std::io::Result<()> {
    check(Path::new(env!("CARGO_BIN_EXE_jsc")), script, expected)?;
    match std::env::var_os("NATIVE_JSC") {
        Some(native) => check(Path::new(&native), script, expected),
        None => Ok(()),
    }
}

#[test]
fn display_names_match_the_pinned_snapshot() -> std::io::Result<()> {
    paired(
        "fixture.js",
        include_str!("port3_display_names/fixture.expected"),
    )
}

#[test]
fn compound_identifiers_match_the_pinned_snapshot() -> std::io::Result<()> {
    paired(
        "compound.js",
        include_str!("port3_display_names/compound.expected"),
    )
}

#[test]
fn codes_and_getter_order_match_the_pinned_snapshot() -> std::io::Result<()> {
    paired(
        "codes.js",
        include_str!("port3_display_names/codes.expected"),
    )
}
