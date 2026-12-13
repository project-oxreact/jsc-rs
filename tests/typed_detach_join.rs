// SPDX-License-Identifier: BSD-3-Clause
//! The string forms of typed arrays whose buffer is detached or out of bounds: `toString`,
//! `join` and `toLocaleString`, the global `String`, `print` and the implicit conversions
//! (`+`, template literals, the URI functions), subclass and own hooks, resizable and
//! length-tracking views, and the order in which a separator conversion and a detach happen.
//! Every expected output is what the pinned native shell printed. The live tests compare the real
//! shell with it, check that each refusal is a program the native shell runs, and run the pinned
//! stress programs that join typed arrays.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_SOURCE=<WebKit checkout> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_detach_join -- --include-ignored
//! ```

use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The programs both shells run, one independent statement per line after the shared prelude,
/// and what the pinned native shell printed for them.
const CORPUS: &str = include_str!("typed_detach_join/corpus.js");
const GOLDEN: &str = include_str!("typed_detach_join/corpus.golden");

/// The shared definitions of the programs this engine refuses, and the programs themselves, one
/// per line. Each prints something natively.
const REFUSED_PRELUDE: &str = include_str!("typed_detach_join/refused.js");
const REFUSED: &str = include_str!("typed_detach_join/refused.cases");

/// Whole programs and what the native shell printed for each.
const CASES: [(&str, &str); 3] = [
    (
        include_str!("typed_detach_join/case1.js"),
        include_str!("typed_detach_join/case1.golden"),
    ),
    (
        include_str!("typed_detach_join/case2.js"),
        include_str!("typed_detach_join/case2.golden"),
    ),
    (
        include_str!("typed_detach_join/case3.js"),
        include_str!("typed_detach_join/case3.golden"),
    ),
];

/// The pinned stress programs that join typed arrays or read them after a detach. This engine runs
/// them to the end and prints what the native shell prints.
const PINNED: [&str; 5] = [
    "typedarray-join.js",
    "typedarray-join-integers.js",
    "typedarray-join-floats-and-shared.js",
    "array-join-dfg-untyped-separator.js",
    "typed-array-put-by-val-oob-detach.js",
];

fn output(source: &str, budget: usize) -> String {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(budget, |args| {
            assert!(lines.len() < 1024);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| {
            if let Error::Thrown {
                value: RuntimeValue::Object(o),
                offset,
            } = &e
            {
                let get = |key: &str| {
                    o.get(&key.encode_utf16().collect::<Vec<_>>())
                        .unwrap()
                        .to_string()
                };
                panic!("{lines:?} {offset} {} {}", get("name"), get("message"));
            }
            panic!("{lines:?} {e:?}")
        });
    lines.join("\n")
}

fn required(name: &str) -> std::ffi::OsString {
    std::env::var_os(name).unwrap_or_else(|| panic!("set {name} to run the native comparison"))
}

fn native(args: &[&Path]) -> String {
    let native = Command::new("timeout")
        .arg("120s")
        .arg(required("NATIVE_JSC"))
        .args(args)
        .env(
            "LD_LIBRARY_PATH",
            Path::new(&required("WEBKIT_RELEASE")).join("lib"),
        )
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    String::from_utf8(native.stdout).unwrap()
}

fn temporary(name: &str, source: &str) -> PathBuf {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_typed_detach_join_{}_{name}.js",
        std::process::id()
    ));
    std::fs::write(&file, source).expect("write the program");
    file
}

fn refused_programs() -> Vec<String> {
    REFUSED
        .lines()
        .filter(|line| !line.is_empty())
        .map(|case| format!("{REFUSED_PRELUDE}{case}\n"))
        .collect()
}

#[test]
fn whole_programs_print_what_the_native_shell_printed() {
    for (source, expected) in CASES {
        assert_eq!(output(source, 4_000_000), expected.trim_end(), "{source}");
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = output(CORPUS, 4_000_000_000);
    let want = GOLDEN.trim_end();
    assert_eq!(out.lines().count(), want.lines().count());
    for (index, (got, want)) in out.lines().zip(want.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(want.lines().count() > 150);
}

/// The corpus has to reach every route to the string form, not only agree with itself.
#[test]
fn the_corpus_covers_the_string_routes() {
    for needle in [
        "toString()",
        ".join(",
        "toLocaleString",
        "String(",
        "print(",
        "encodeURIComponent",
        "extends Uint8Array",
        "maxByteLength",
        "resize(",
        "transfer()",
        "Array.prototype.join.call",
        "Symbol.toPrimitive",
        "BigInt64Array",
        "Uint8ClampedArray",
        "SharedArrayBuffer",
    ] {
        assert!(CORPUS.contains(needle), "{needle}");
    }
}

/// A typed array printed from a function object, as `[x].forEach(print)` does, converts in
/// the same way as a direct call, so a detached view is an exception the script can catch.
#[test]
fn a_detached_view_passed_to_print_is_catchable() {
    let source = "var b = new ArrayBuffer(4), a = new Uint8Array(b); b.transfer();
        var p = print; var r = [];
        try { p(a) } catch (e) { r.push(e.name) }
        try { print(a) } catch (e) { r.push(e.name) }
        try { [a].forEach(print) } catch (e) { r.push(e.name) }
        print(r.join())";
    let out = output(source, 1_000_000);
    assert!(out.ends_with("TypeError,TypeError,TypeError"), "{out}");
}

/// `toLocaleString` of a view converts its elements, so the budget bounds it.
#[test]
fn locale_strings_share_the_budget() {
    let source = "var a = new Uint8Array(4096); for (var i = 0; i < 4096; ++i) a.toLocaleString();";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(5_000),
        Err(Error::BudgetExceeded(_))
    ));
    let script = compile(
        &"new Uint8Array(8).toLocaleString()"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    script.execute_value(1_000_000).unwrap();
}

/// What this engine cannot yet do is refused, never answered. The shell binary is the one that
/// prints through a function object, so the programs run in it.
#[test]
fn unsupported_paths_fail_explicitly() {
    let programs = refused_programs();
    assert_eq!(
        programs.len(),
        REFUSED.lines().filter(|l| !l.is_empty()).count()
    );
    assert!(CORPUS.contains("toString deleted"));
    assert_eq!(programs.len(), 13);
    for source in &programs {
        let case = source.lines().last().unwrap_or_default();
        let file = temporary("refusal", source);
        let run = Command::new("timeout")
            .arg("120s")
            .arg(env!("CARGO_BIN_EXE_jsc"))
            .args(["--max-instructions", "100000000"])
            .arg(&file)
            .output()
            .expect("run the shell");
        std::fs::remove_file(&file).unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(!run.status.success(), "{case}");
        assert!(
            stderr.starts_with("Execution error: Unsupported")
                || stderr.starts_with("Unsupported "),
            "{stderr}\n{case}"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_whole_programs() {
    for (index, (source, _)) in CASES.iter().enumerate() {
        let file = temporary(&format!("case{index}"), source);
        let printed = native(&[&file]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(output(source, 4_000_000), printed.trim_end(), "{source}");
    }
}

/// The recorded output is what the pinned shell prints today, so it cannot rot.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_corpus() {
    let file = temporary("corpus", CORPUS);
    let printed = native(&[&file]);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(printed, GOLDEN, "the recorded output is stale");
    for (index, (source, expected)) in CASES.iter().enumerate() {
        let file = temporary(&format!("golden{index}"), source);
        let printed = native(&[&file]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(&printed, expected, "case {index} is stale");
    }
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_runs_what_this_engine_refuses() {
    for source in refused_programs() {
        let file = temporary("refused", &source);
        let printed = native(&[&file]);
        std::fs::remove_file(&file).unwrap();
        assert!(!printed.is_empty(), "{source}");
    }
}

/// The pinned programs, unmodified, print what the native shell prints.
#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn pinned_join_programs_match_the_native_shell() {
    let directory = PathBuf::from(required("WEBKIT_SOURCE")).join("JSTests/stress");
    for name in PINNED {
        let path = directory.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let expected = native(&[&path]);
        let ours = Command::new("timeout")
            .arg("300s")
            .arg(env!("CARGO_BIN_EXE_jsc"))
            .args(["--max-instructions", "4000000000"])
            .arg(&path)
            .output()
            .expect("run the shell");
        assert!(
            ours.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&ours.stderr)
        );
        assert!(ours.stderr.is_empty(), "{name}");
        assert_eq!(String::from_utf8(ours.stdout).unwrap(), expected, "{name}");
    }
}
