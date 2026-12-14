// SPDX-License-Identifier: BSD-3-Clause
//! Cross-realm `Iterator` construction (`GetPrototypeFromConstructor`),
//! cross-realm helper/error ownership across `zip`, `zipKeyed`, `concat`,
//! `chunks`, `windows`, `includes`, and `join`, and abrupt-close ordering
//! positive/negative controls against output recorded from the pinned native
//! JSC shell. Compare live with:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test parity2_05_iterator_realms_and_abrupt -- --ignored
//! ```

use std::process::Command;

const SCRIPT: &str = include_str!("parity2_05_iterator_realms_and_abrupt/script.js");
const EXPECTED: &str = include_str!("parity2_05_iterator_realms_and_abrupt/native.txt");

fn run(shell: &std::ffi::OsStr) -> String {
    let out = Command::new(shell).args(["-e", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn iterator_realms_and_abrupt_close_match_native_shell() {
    assert_eq!(run(env!("CARGO_BIN_EXE_jsc").as_ref()), EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    assert_eq!(run(&native), EXPECTED);
}
