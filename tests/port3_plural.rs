// SPDX-License-Identifier: BSD-3-Clause
use std::process::Command;

#[test]
fn plural_rules_match_the_pinned_shell() {
    let mut shells = vec![std::ffi::OsString::from(env!("CARGO_BIN_EXE_jsc"))];
    shells.extend(std::env::var_os("NATIVE_JSC"));
    for shell in shells {
        let run = Command::new(shell)
            .arg("tests/port3_plural/rules.js")
            .output()
            .unwrap();
        assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
        assert_eq!(
            String::from_utf8(run.stdout).unwrap(),
            include_str!("port3_plural/native.txt")
        );
    }
}
