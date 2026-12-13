// SPDX-License-Identifier: BSD-3-Clause
//! Every method of `Array.prototype`, called the ways a script can call it, compared with the
//! pinned native shell.
//!
//! Each of the 35 methods is called on an array after the method was shadowed on the array,
//! deleted from `Array.prototype`, set to `undefined`, replaced, turned into an accessor, called
//! on a proxy that logs every trap, borrowed with `call`, `apply`, `bind` and `Reflect.apply`,
//! called on an array-like, on `null`, with an optional call, a grouped call, a comma call, a
//! computed name, a spread, on a subclass and on an arguments object. The methods are functions
//! of the realm that the call finds by an ordinary lookup, so every one of these must give what
//! the pinned engine gives, including the order of the traps and the message of the error.
//!
//! Not covered, because the methods belong to other parts of the engine: the methods of strings
//! (`'abc'.slice`), and `Object.prototype.toLocaleString`, which is not a function of this
//! engine yet.
//!
//! The recorded output is what the pinned native shell prints. The live test needs it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test array_shadow_matrix -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use std::process::Command;

/// One helper line, then one independent program per line.
const CORPUS: &str = include_str!("array_shadow_matrix/corpus.js");
const GOLDEN: &str = include_str!("array_shadow_matrix/corpus.golden");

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
fn every_call_gives_what_the_native_shell_printed() {
    let out = run_here(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    // 35 methods in 24 forms: a thin corpus would pass for nothing.
    assert!(expected.len() >= 800, "{} lines", expected.len());
    assert!(
        expected
            .iter()
            .any(|line| line.contains("is not a function")),
        "no missing method in the corpus"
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
