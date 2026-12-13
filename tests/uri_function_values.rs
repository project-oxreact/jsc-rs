// SPDX-License-Identifier: BSD-3-Clause
//! `encodeURI`, `decodeURI`, `encodeURIComponent`, `decodeURIComponent`, `escape` and `unescape`
//! as first-class global function values: extraction, `call`, `apply`, `bind`, arity and
//! descriptors, construction refusal, replacement and shadowing, conversion of object arguments
//! through their own hooks in real VM frames, malformed input, and the exceptions and stack
//! traces that come out. The scripts are compiled without a loader, as an embedding does.
//! Every expected output is what the pinned native shell printed. The live tests compare the real
//! shell with it and check that each refusal is a program the native shell runs.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test uri_function_values -- --include-ignored
//! ```

use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The programs and what the pinned native shell printed for them. Each file has its own
/// concerns: how the functions are read as values, how their arguments convert, the errors,
/// the global bindings, plain calls, and the hooks that run inside the functions.
const CORPORA: [(&str, &str, &str); 6] = [
    (
        "values",
        include_str!("uri_function_values/values.js"),
        include_str!("uri_function_values/values.golden"),
    ),
    (
        "conversions",
        include_str!("uri_function_values/conversions.js"),
        include_str!("uri_function_values/conversions.golden"),
    ),
    (
        "errors",
        include_str!("uri_function_values/errors.js"),
        include_str!("uri_function_values/errors.golden"),
    ),
    (
        "bindings",
        include_str!("uri_function_values/bindings.js"),
        include_str!("uri_function_values/bindings.golden"),
    ),
    (
        "calls",
        include_str!("uri_function_values/calls.js"),
        include_str!("uri_function_values/calls.golden"),
    ),
    (
        "hooks",
        include_str!("uri_function_values/hooks.js"),
        include_str!("uri_function_values/hooks.golden"),
    ),
];

/// Short whole programs and what the native shell printed for each.
const CASES: [(&str, &str); 3] = [
    (
        include_str!("uri_function_values/case1.js"),
        include_str!("uri_function_values/case1.golden"),
    ),
    (
        include_str!("uri_function_values/case2.js"),
        include_str!("uri_function_values/case2.golden"),
    ),
    (
        include_str!("uri_function_values/case3.js"),
        include_str!("uri_function_values/case3.golden"),
    ),
];

/// Programs this engine refuses, one per line. Each prints something natively.
const REFUSED: &str = include_str!("uri_function_values/refused.cases");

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

fn native(file: &Path) -> String {
    let native = Command::new("timeout")
        .arg("120s")
        .arg(required("NATIVE_JSC"))
        .arg(file)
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
        "jsc_rs_uri_function_values_{}_{name}.js",
        std::process::id()
    ));
    std::fs::write(&file, source).expect("write the program");
    file
}

fn refused() -> impl Iterator<Item = &'static str> {
    REFUSED.lines().filter(|line| !line.is_empty())
}

#[test]
fn the_corpora_print_what_the_native_shell_printed() {
    for (name, source, golden) in CORPORA {
        let out = output(source, 4_000_000_000);
        let want = golden.trim_end();
        assert_eq!(out.lines().count(), want.lines().count(), "{name}");
        for (index, (got, want)) in out.lines().zip(want.lines()).enumerate() {
            assert_eq!(got, want, "{name}, output line {}", index + 1);
        }
        assert!(want.lines().count() > 25, "{name}");
    }
}

#[test]
fn whole_programs_print_what_the_native_shell_printed() {
    for (source, expected) in CASES {
        assert_eq!(output(source, 4_000_000), expected.trim_end(), "{source}");
    }
}

/// The corpora have to reach every way of using the functions, not only agree with themselves.
#[test]
fn the_corpora_cover_the_ways_of_calling_them() {
    let all: String = CORPORA.iter().map(|(_, source, _)| *source).collect();
    for needle in [
        "typeof",
        ".call(",
        ".apply(",
        ".bind(",
        "Reflect.apply",
        "Reflect.construct",
        "new f",
        "...",
        "Symbol.toPrimitive",
        "valueOf",
        "toString()",
        "createGlobalObject",
        "Object.defineProperty",
        "globalThis",
        "with(",
        "eval(",
        "%E0%A4%A",
        "\\ud800",
        "e.stack",
        "map(escape)",
    ] {
        assert!(all.contains(needle), "{needle}");
    }
    for name in [
        "encodeURI",
        "encodeURIComponent",
        "decodeURI",
        "decodeURIComponent",
        "escape",
        "unescape",
    ] {
        assert!(all.contains(name), "{name}");
    }
}

/// A conversion hook that runs in the function is a script like any other, so it spends the
/// budget, and a hook that never returns stops.
#[test]
fn conversion_hooks_share_the_budget() {
    let source =
        "var o = { toString() { return 'a b' } }; for (var i = 0; i < 1e6; ++i) encodeURI(o);";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(10_000),
        Err(Error::BudgetExceeded(_))
    ));
    let source = "var o = { toString() { return 'a b' } }; var n = 0; for (var i = 0; i < 100; ++i) n += escape(o).length; n";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    script.execute_value(1_000_000).unwrap();
}

/// Functions read by their name before any call are the same objects the global holds.
#[test]
fn a_bare_name_without_a_loader_is_the_global_function() {
    let source = "var all = [encodeURI, encodeURIComponent, decodeURI, decodeURIComponent, escape, unescape];
        var same = all.every(function (f) { return f === globalThis[f.name] });
        all.length + ',' + same + ',' + (escape === escape) + ',' + (encodeURI !== encodeURIComponent)";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert_eq!(
        script.execute_value(1_000_000).unwrap().to_string(),
        "6,true,true,true"
    );
}

/// What this engine cannot yet do is refused, never answered.
#[test]
fn unsupported_paths_fail_explicitly() {
    assert!(refused().count() >= 2);
    for source in refused() {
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
        assert!(!run.status.success(), "{source}");
        assert!(
            stderr.starts_with("Execution error: Unsupported")
                || stderr.starts_with("Unsupported "),
            "{stderr}\n{source}"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_whole_programs() {
    for (index, (source, _)) in CASES.iter().enumerate() {
        let file = temporary(&format!("case{index}"), source);
        let printed = native(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(output(source, 4_000_000), printed.trim_end(), "{source}");
    }
}

/// The recorded output is what the pinned shell prints today, so it cannot rot.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_corpora() {
    for (name, source, golden) in CORPORA {
        let file = temporary(name, source);
        let printed = native(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(printed, golden, "{name} is stale");
    }
    for (index, (source, golden)) in CASES.iter().enumerate() {
        let file = temporary(&format!("golden{index}"), source);
        let printed = native(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(&printed, golden, "case {index} is stale");
    }
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_runs_what_this_engine_refuses() {
    for source in refused() {
        let file = temporary("refused", source);
        let printed = native(&file);
        std::fs::remove_file(&file).unwrap();
        assert!(!printed.is_empty(), "{source}");
    }
}

/// The pinned stress programs that exercise these functions. This engine runs them to the end
/// and prints what the native shell prints.
const PINNED: [&str; 7] = [
    "decode-uri-icu-count-trail-bytes.js",
    "encode-decode-ascii.js",
    "encode-decode-unicode.js",
    "encode-decode-uri-component-surrogates.js",
    "encode-decode-uri-surrogates.js",
    "encode-decode-zero.js",
    "unescape.js",
];

/// The pinned programs, unmodified, print what the native shell prints.
#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn pinned_uri_programs_match_the_native_shell() {
    let directory = PathBuf::from(required("WEBKIT_SOURCE")).join("JSTests/stress");
    for name in PINNED {
        let path = directory.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let expected = native(&path);
        let ours = Command::new("timeout")
            .arg("300s")
            .arg(env!("CARGO_BIN_EXE_jsc"))
            .args(["--max-instructions", "1000000000"])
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
