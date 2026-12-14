// SPDX-License-Identifier: BSD-3-Clause
//! Serialize UTF-16 units and effects in the guest so host-side UTF-8
//! replacement cannot hide changes to surrogates, spacing or bidi controls.
use std::{ffi::OsStr, process::Command};

const PROBE: &str = include_str!("parity2_06_evidence/constructors.js");

fn capture(shell: &OsStr, call: &str, rows: usize) -> Vec<u8> {
    let output = Command::new(shell)
        .env("TZ", "UTC")
        .env("LC_ALL", "C.UTF-8")
        .args(["-e", &format!("{PROBE}\n{call}")])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{shell:?} {call}: {output:?}"
    );
    assert_eq!(
        output.stdout.iter().filter(|&&b| b == b'\n').count(),
        rows,
        "{call}"
    );
    output.stdout
}

fn compare(call: &str, rows: usize) {
    let rust = capture(env!("CARGO_BIN_EXE_jsc").as_ref(), call, rows);
    if let Some(native) = std::env::var_os("NATIVE_JSC") {
        let reference = capture(&native, call, rows);
        assert_eq!(
            String::from_utf8(rust).unwrap(),
            String::from_utf8(reference).unwrap(),
            "{call}"
        );
    }
}

#[test]
fn cold_warm_abrupt_changed_and_restored_options() {
    for service in [
        "Locale",
        "NumberFormat",
        "DateTimeFormat",
        "ListFormat",
        "DisplayNames",
        "DurationFormat",
        "RelativeTimeFormat",
        "PluralRules",
        #[cfg(feature = "system-icu")]
        "Collator",
        #[cfg(feature = "system-icu")]
        "Segmenter",
    ] {
        compare(&format!("constructorTrace('{service}','en-US');"), 7);
    }
}

#[test]
fn intrinsic_callers_observe_options_and_exceptions() {
    compare("callerTrace('en-US');", 35);
}

#[test]
fn code_units_distinguish_similar_outputs() {
    let raw = capture(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        r#"print(JSON.stringify(record(["\ud800","\ud801","\u00a0","\u202f","𞥒","\u200f","\u061c"])));"#,
        1,
    );
    assert_eq!(
        String::from_utf8(raw).unwrap(),
        "[{\"u16\":[55296]},{\"u16\":[55297]},{\"u16\":[160]},{\"u16\":[8239]},{\"u16\":[55354,56658]},{\"u16\":[8207]},{\"u16\":[1564]}]\n"
    );
}
