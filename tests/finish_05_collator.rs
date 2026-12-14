// SPDX-License-Identifier: BSD-3-Clause
//! `Intl.Collator` against output recorded from the native shell: resolved
//! options, sort orders, option read order, errors, branding, identity across
//! forced collection and a second realm. Locale data comes from the system ICU,
//! so a different ICU release may order some strings differently. Without
//! `system-icu` the constructor is not installed.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --features system-icu \
//!     --test finish_05_collator -- --include-ignored
//! ```

use std::process::Command;

fn run(shell: &std::ffi::OsStr, script: &str) -> String {
    let out = Command::new(shell).args(["-e", script]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[cfg(feature = "system-icu")]
const SCRIPT: &str = include_str!("finish_05_collator/script.js");
#[cfg(feature = "system-icu")]
const EXPECTED: &str = include_str!("finish_05_collator/native.txt");

#[cfg(feature = "system-icu")]
#[test]
fn collator_behaves_as_in_the_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref(), SCRIPT), EXPECTED);
}

#[cfg(feature = "system-icu")]
#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native, SCRIPT), EXPECTED);
}

#[cfg(not(feature = "system-icu"))]
#[test]
fn a_build_without_icu_has_no_collator() {
    let script = r#"print(typeof Intl.Collator, "Collator" in Intl, typeof Intl.NumberFormat)"#;
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref(), script),
        "undefined false function\n"
    );
}
