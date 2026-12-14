// SPDX-License-Identifier: BSD-3-Clause
//! The saved traces are from the pinned JSC shell in UTC. Repeat against
//! both executables when the reference is available.
use std::process::Command;

fn compare(source: &str, expected: &str) {
    let run = |exe: &std::ffi::OsStr| {
        let output = Command::new(exe)
            .args(["-e", source])
            .env("TZ", "UTC")
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    };
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        run(&shell);
    }
    run(env!("CARGO_BIN_EXE_jsc").as_ref());
}

#[test]
fn foreign_brands_survive_collection_and_reject_lookalikes() {
    compare(
        include_str!("../evidence/07/closure/realms.js"),
        include_str!("../evidence/07/closure/realms.golden"),
    );
}

#[test]
fn ordinary_date_guards_preserve_observable_conversions() {
    compare(
        include_str!("../evidence/07/closure/dates.js"),
        include_str!("../evidence/07/closure/dates.golden"),
    );
}

#[test]
fn dynamic_reads_and_method_checks_preserve_effects() {
    compare(
        include_str!("../evidence/07/closure/reads.js"),
        include_str!("../evidence/07/closure/reads.golden"),
    );
}

#[test]
fn runaway_getter_still_exhausts_the_default_shell_budget() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            "-e",
            r#"
            const fields = {year: 2567, month: 2, day: 29, calendar: "buddhist"};
            Object.defineProperty(fields, "monthCode", {
                get() { while (true) {} }
            });
            Temporal.PlainDate.from(fields);
        "#,
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("BudgetExceeded"),
        "{out:?}"
    );
}

/// A script passed on the command line has no file loader. Exercise that
/// compilation path as well as the file-based Test262 replay. Both cases
/// use only the standard sta/assert harness and the normal shell budget.
#[cfg(feature = "system-icu")]
#[test]
fn complete_temporal_aggregates_without_a_loader() {
    let Some(checkout) = std::env::var_os("WEBKIT_SOURCE") else {
        return;
    };
    let read = |path: &str| {
        let pin = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b";
        let output = Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(["show", &format!("{pin}:JSTests/test262/{path}")])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let sta = read("harness/sta.js");
    let assertions = read("harness/assert.js");
    for path in [
        "test/intl402/Temporal/ZonedDateTime/prototype/equals/canonical-not-equal.js",
        "test/intl402/DateTimeFormat/prototype/formatToParts/compare-to-temporal.js",
    ] {
        let body = read(path);
        for mode in ["", "\"use strict\";\n"] {
            compare(&format!("{mode}{sta}\n{assertions}\n{body}\n"), "");
        }
    }
}
