// SPDX-License-Identifier: BSD-3-Clause
//! DurationFormat output and observable conversions from JSCOnly 6468bf53e0a3.
use std::process::Command;

fn compare(script: &str, expected: &str) -> std::io::Result<()> {
    let run = |shell: &std::ffi::OsStr| -> std::io::Result<()> {
        let output = Command::new(shell)
            .env("TZ", "UTC")
            .env("LC_ALL", "C.UTF-8")
            .args(["-e", script])
            .output()?;
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?}: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{shell:?}"
        );
        Ok(())
    };
    if let Some(native) = std::env::var_os("NATIVE_JSC") {
        run(&native)?;
    }
    run(env!("CARGO_BIN_EXE_jsc").as_ref())
}

#[test]
fn duration_units_parts_and_clock() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/render.js"),
        include_str!("port3_06_duration/render.txt"),
    )
}

#[test]
fn duration_options_slots_and_abrupt_completion() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/effects.js"),
        include_str!("port3_06_duration/effects.txt"),
    )
}

#[test]
fn temporal_duration_intrinsic_and_brand_order() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/to_locale_string.js"),
        include_str!("port3_06_duration/to_locale_string.txt"),
    )
}

#[test]
fn duration_signs_and_locale_fallback() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/locale_data.js"),
        include_str!("port3_06_duration/locale_data.txt"),
    )
}

#[test]
fn duration_numbering_system_prefix_and_clock_separator() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/numbering.js"),
        include_str!("port3_06_duration/numbering.txt"),
    )
}

#[test]
fn duration_fractional_plurals_and_numbering_fallback() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/fractions.js"),
        include_str!("port3_06_duration/fractions.txt"),
    )
}

#[test]
fn duration_plural_precision_boundaries() -> std::io::Result<()> {
    compare(
        include_str!("port3_06_duration/precision.js"),
        include_str!("port3_06_duration/precision.txt"),
    )
}
