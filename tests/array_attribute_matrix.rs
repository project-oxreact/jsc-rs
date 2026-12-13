// SPDX-License-Identifier: BSD-3-Clause
//! The array mutators on a receiver whose elements or length have been changed away from the
//! defaults, compared with the pinned native shell.
//!
//! Each of `reverse`, `fill`, `copyWithin`, `sort`, `push`, `pop`, `shift`, `unshift` and
//! `splice` is called on a five-element array after one of eleven changes: a read-only or a
//! non-configurable element at the start, the middle or the end, a frozen, a sealed and a
//! non-extensible array, a length that cannot be written, and an accessor in the middle. The
//! host steps that handle a plain array in one go must give the answer of the generic algorithm
//! for every one of these, including what was changed before a failure and the message of the
//! error, so a host step that only checked that the elements were data would show up here.
//!
//! The recorded output is what the pinned native shell prints. The live test needs it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test array_attribute_matrix -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use std::process::Command;

/// One helper line, then one independent program per line.
const CORPUS: &str = include_str!("array_attribute_matrix/corpus.js");
const GOLDEN: &str = include_str!("array_attribute_matrix/corpus.golden");

fn run_here(source: &str) -> Vec<String> {
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut out = Vec::new();
    script
        .execute_value_with_output(20_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

#[test]
fn every_change_gives_what_the_native_shell_printed() {
    let out = run_here(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    // 9 mutators in 15 forms, each after 11 changes: a thin corpus would pass for nothing.
    assert!(expected.len() >= 160, "{} lines", expected.len());
    assert!(
        expected.iter().any(|line| line.starts_with("TypeError")),
        "no refusal in the corpus"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn the_recorded_output_is_the_native_output() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must be set");
    let release = std::env::var_os("WEBKIT_RELEASE").expect("WEBKIT_RELEASE must be set");
    let file =
        std::env::temp_dir().join(format!("jsc_rs_attribute_matrix_{}.js", std::process::id()));
    std::fs::write(&file, CORPUS).expect("write the corpus");
    let output = Command::new("timeout")
        .arg("120s")
        .arg(&native)
        .arg(&file)
        .env(
            "LD_LIBRARY_PATH",
            std::path::Path::new(&release).join("lib"),
        )
        .output()
        .expect("run the native shell");
    std::fs::remove_file(&file).expect("remove the corpus");
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), GOLDEN);
}
