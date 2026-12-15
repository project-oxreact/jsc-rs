// SPDX-License-Identifier: BSD-3-Clause
//! Functions of other instances in the tables of an instance: `set`, `get` and `grow` with a
//! function that another instance exports (or that only its table holds), the same object coming
//! back, `call_indirect` running it in its own instance, the signature trap, a callee that calls
//! the instance back, the bound on mutual recursion, the one fuel, and lifetime. The live tests
//! compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_table_foreign_vm -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_table_foreign_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_table_foreign_vm/corpus.golden");

fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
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

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("t('").expect("the corpus has tests");
    &CORPUS[..end]
}

fn program(body: &str) -> String {
    format!("{}\n{body}", prelude())
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 50, "{} lines", expected.len());
}

/// What a table holding functions of other instances is, spelled out beside the corpus: the
/// native shell prints the same, which the live test checks.
const SPELLED_OUT: &str = r#"var a = o(), q = p();
a.tab.set(1, q.triple);
print(a.tab.get(1) === q.triple, a.call1(1, 7));
try { a.tab.set(1, q.add); a.call1(1, 1) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }
try { a.tab.set(1, q.boom); a.call1(1, 1) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }
a.tab.set(1, q.triple); print(a.call1(1, 3));
var b = inst(B, { env: { back: a.double } }).exports;
a.tab.set(2, b.g);
print(a.call1(2, 5), a.count());
print(a.tab.grow(2, q.triple), a.size(), a.tab.get(5) === q.triple, a.call1(5, 4));
var c = inst(B, { env: { back: a.loop1 } }).exports;
a.tab.set(1, c.h);
try { a.loop1(1) } catch (e) { print(e.name, e.message.split(' (evaluating')[0]) }"#;
const SPELLED_OUT_PRINTED: &[&str] = &[
    "true 21",
    "RuntimeError call_indirect to a signature that does not match",
    "RuntimeError Unreachable code should not be executed",
    "9",
    "11 1",
    "4 6 true 12",
    "RangeError Maximum call stack size exceeded.",
];

#[test]
fn a_table_dispatches_to_functions_of_other_instances() {
    assert_eq!(lines(&program(SPELLED_OUT)), SPELLED_OUT_PRINTED);
}

/// The same program natively, so the expectations above are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_agrees_with_the_spelled_out_program() {
    let printed = compare_with_native(&program(SPELLED_OUT));
    assert_eq!(printed.lines().collect::<Vec<_>>(), SPELLED_OUT_PRINTED);
    compare_with_native(&program(CYCLES));
}

/// Owners, callers and providers that hold each other through tables, imports and properties of
/// their own, with tables reserving room, are garbage once the script lets go: a leak would fill
/// the room.
const CYCLES: &str = r#"for (var i = 0; i < 20; i++) {
  var T = new WebAssembly.Table({ element: 'externref', initial: 1000000 });
  var a = o();
  var b = inst(B, { env: { back: a.double } }).exports;
  a.tab.set(1, b.g);
  a.double.keep = { T: T, b: b };
  b.g.keep = { a: a };
}
print('cycles', a.call1(1, 2), a.count());"#;

#[test]
fn instances_that_hold_each_other_through_tables_are_collected() {
    assert_eq!(lines(&program(CYCLES)), ["cycles 5 1"]);
}

/// A callee that never ends is stopped by the one budget when a table dispatches to it, through
/// any number of instances, and the error is the engine's budget error, not a hang. (Natively it
/// never ends.)
#[test]
fn the_budget_bounds_a_foreign_callee() {
    for body in [
        "var a = o(), q = p(); a.tab.set(1, q.spin); a.call1(1, 1)",
        "var a = o(), q = p(), b = inst(B, { env: { back: q.spin } }).exports; a.tab.set(1, b.g); a.call1(1, 1)",
        "var a = o(), q = p(); a.tab.set(1, q.spin); for (var i = 0; i < 50; i++) { a.call1(1, 1) }",
    ] {
        let source = program(body);
        let result = compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(100_000_000);
        assert!(matches!(result, Err(Error::BudgetExceeded(_))), "{body}");
    }
}

/// How many tables of 8 MiB the realm lets a script hold, after `setup`, before it refuses the
/// next: the room the instances still alive have reserved is not available.
fn tables_that_fit(setup: &str) -> usize {
    let source = program(&format!(
        "{setup}; churn(); churn();
var held = [];
for (var i = 0; i < 40; i++) {{ held.push(new WebAssembly.Table({{ element: 'externref', initial: 1000000 }})); print(i + 1) }}"
    ));
    let source = source.replace("lim(1,100)", "lim(100,100)");
    let mut fitted = 0;
    let result = compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |_| fitted += 1);
    // The `RangeError` of the realm's table budget.
    assert!(matches!(result, Err(Error::Thrown { .. })), "{result:?}");
    fitted
}

/// A table keeps the instances whose functions it holds, with the room they reserved, though the
/// script holds nothing of them, and lets them go with the table's instance.
#[test]
fn a_table_keeps_the_room_of_the_instances_whose_functions_it_holds() {
    let none = tables_that_fit("");
    let kept = tables_that_fit("var a = o(); (function () { a.tab.set(1, p().triple) })()");
    let dropped = tables_that_fit("(function () { var a = o(); a.tab.set(1, p().triple) })()");
    assert!(kept < none, "{kept} {none}");
    assert_eq!(dropped, none);
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn live_binaries() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    (native, std::path::Path::new(&release).join("lib"))
}

fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
    extra: &[&str],
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).args(extra).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

static PROGRAMS_WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS_WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_table_foreign_vm_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file, &[]);
    let actual = run_program(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        &file,
        &["--max-instructions", "100000000"],
    );
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    expected
}

/// The recorded output is what the pinned shell prints today, so it cannot rot, and the real
/// shell prints the same.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native(CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}
