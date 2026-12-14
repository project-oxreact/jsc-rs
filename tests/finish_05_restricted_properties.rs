// SPDX-License-Identifier: BSD-3-Clause
//! `caller`, `arguments` and `%ThrowTypeError%` against output recorded from
//! the native shell. The ignored test compares with the native shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc cargo test --test finish_05_restricted_properties -- --ignored
//! ```

use std::process::Command;

const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "caller",
        include_str!("finish_05_restricted_properties/caller.js"),
        include_str!("finish_05_restricted_properties/caller.txt"),
    ),
    (
        "accessors",
        include_str!("finish_05_restricted_properties/accessors.js"),
        include_str!("finish_05_restricted_properties/accessors.txt"),
    ),
    (
        "receivers",
        include_str!("finish_05_restricted_properties/receivers.js"),
        include_str!("finish_05_restricted_properties/receivers.txt"),
    ),
    (
        "realms",
        include_str!("finish_05_restricted_properties/realms.js"),
        include_str!("finish_05_restricted_properties/realms.txt"),
    ),
];

fn run(shell: &std::ffi::OsStr, script: &str) -> String {
    let out = Command::new(shell).args(["-e", script]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(
            run(env!("CARGO_BIN_EXE_jsc").as_ref(), script),
            *expected,
            "{name}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn scripts_match_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    for (name, script, expected) in SCRIPTS {
        assert_eq!(
            run(&native, script),
            *expected,
            "{name}: stored output is stale"
        );
    }
}

/// Sloppy arguments reads still require live arguments materialization.
#[test]
fn a_sloppy_arguments_read_is_refused_by_name() {
    for source in [
        "function f(){}; f.arguments",
        "(function f(){ return f.arguments })()",
        "Function('return 1').arguments",
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args(["-e", source])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr).into_owned()
            + &String::from_utf8_lossy(&out.stdout);
        assert!(!out.status.success(), "{source}\n{text}");
        assert!(
            text.contains("Unsupported") && text.contains("function property"),
            "{source}\n{text}"
        );
    }
}
