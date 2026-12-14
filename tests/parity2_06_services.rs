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

#[test]
fn warm_constructors_repeat_getters_and_isolate_results() {
    pair(
        include_str!("parity2_06_services/cache.js"),
        include_str!("parity2_06_services/cache.txt"),
    );
}

#[cfg(feature = "system-icu")]
#[test]
fn live_services_cross_types_and_realm_identity() {
    pair(
        include_str!("parity2_06_services/live.js"),
        include_str!("parity2_06_services/live.txt"),
    );
}

#[test]
fn numbering_systems_compound_patterns_and_currency_coverage() {
    pair(
        include_str!("parity2_06_services/portable.js"),
        include_str!("parity2_06_services/portable.txt"),
    );
}
