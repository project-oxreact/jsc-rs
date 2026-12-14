// SPDX-License-Identifier: BSD-3-Clause
//! The string forms of typed arrays whose buffer is detached or out of bounds: `toString`,
//! `join` and `toLocaleString`, the global `String`, `print` and the implicit conversions
//! (`+`, template literals, the URI functions), subclass and own hooks, resizable and
//! length-tracking views, and the order in which a separator conversion and a detach happen.
//! `print` converts a typed array whose string form is a hook, own or inherited, of a subclass or
//! of an array that holds one, in frames of the script: the hooks run in argument order on the
//! caller's budget, whether `print` is called directly, through an alias, `call`, `apply`,
//! `forEach` or a promise reaction, and a symbol or detached view among the arguments throws
//! before a later hook runs.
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

/// The programs that print through hooks, run by the shell binary since the embedding prints a
/// symbol where the shell throws, and what the native shell printed for them.
const HOOKS: &str = include_str!("typed_detach_join/case4.js");
const HOOKS_GOLDEN: &str = include_str!("typed_detach_join/case4.golden");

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

/// The shell binary, run on `source` with the instruction limit of the other programs.
fn shell(name: &str, source: &str) -> std::process::Output {
    let file = temporary(name, source);
    let run = Command::new("timeout")
        .arg("120s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .args(["--max-instructions", "100000000"])
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).unwrap();
    run
}

/// Hooks of typed arrays that `print` runs, with the errors, ordering and aliases around them,
/// print what the native shell printed.
#[test]
fn print_hooks_print_what_the_native_shell_printed() {
    let run = shell("hooks", HOOKS);
    assert!(run.status.success(), "{run:?}");
    assert!(run.stderr.is_empty(), "{run:?}");
    let out = String::from_utf8(run.stdout).unwrap();
    assert_eq!(out.lines().count(), HOOKS_GOLDEN.lines().count());
    for (index, (got, want)) in out.lines().zip(HOOKS_GOLDEN.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(HOOKS_GOLDEN.lines().count() > 100);
}

/// A hook that `print` runs is script, so it runs on the budget of the caller, directly and
/// through an alias.
#[test]
fn print_hooks_share_the_budget() {
    for call in ["print(a)", "var p = print; p(a)", "[a].forEach(print)"] {
        let source =
            format!("var a = new Uint8Array(2); a.join = function () {{ for (;;); }}; {call}");
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(script.execute_value(20_000), Err(Error::BudgetExceeded(_))),
            "{call}"
        );
    }
}

/// A view without a hook is formatted by the host in the call, and costs the script nothing
/// more than the call itself: 31 instructions is what this program took before frames converted
/// hooks, and it still fits in them.
#[test]
fn a_plain_view_prints_without_a_frame() {
    let source = "var a = new Uint8Array(3); print(a, 1, 'x')";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut lines = Vec::new();
    script
        .execute_value_with_output(31, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    assert_eq!(lines, ["0,0,0 1 x"]);
}

/// The hooks of an embedded script run in the same way, and print what they return.
#[test]
fn the_embedding_prints_what_the_hooks_return() {
    let source = "class A extends Uint8Array { toString() { return 'T'; } }
        var a = new A(1), b = new Uint8Array(1); b.join = () => 'J', p = print;
        print(a, b, [a, b]); p(a); [b].forEach(p);";
    assert_eq!(output(source, 1_000_000), "T J T,J\nT\nJ 0 J");
}

/// More arguments than a frame converts, one of them a hook, are refused and not printed raw.
#[test]
fn too_many_arguments_with_a_hook_are_refused() {
    let source = "var a = new Uint8Array(1); a.join = () => 'J'; var p = print;
        p.apply(null, Array(32).fill('x').concat([a]))";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value_with_output(1_000_000, |_| ()),
        Err(Error::Unsupported {
            opcode: "print conversion",
            ..
        })
    ));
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
fn locale_compare_checks_the_icu_feature_and_detachment() {
    let programs = refused_programs();
    assert_eq!(
        programs.len(),
        REFUSED.lines().filter(|l| !l.is_empty()).count()
    );
    assert!(CORPUS.contains("toString deleted"));
    assert!(CORPUS.contains("toString non-callable"));
    assert_eq!(programs.len(), 1);
    assert!(CORPUS.contains("Object.defineProperty key"));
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
        if cfg!(feature = "system-icu") && case.contains("Intl-free localeCompare") {
            assert!(
                run.status.success() && stderr.is_empty(),
                "{case}: {stderr}"
            );
            assert_eq!(run.stdout, b"Intl-free localeCompare !! TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds\n");
            continue;
        }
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

/// The recorded output of the hook programs is what the pinned shell prints today.
#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_RELEASE and timeout"]
fn native_print_hooks() {
    let file = temporary("hooks_native", HOOKS);
    let printed = native(&[&file]);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(printed, HOOKS_GOLDEN, "the recorded output is stale");
    let run = shell("hooks_ours", HOOKS);
    assert_eq!(String::from_utf8(run.stdout).unwrap(), printed);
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
