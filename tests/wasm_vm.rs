// SPDX-License-Identifier: BSD-3-Clause
//! The synchronous `WebAssembly` interface in compiled scripts: `WebAssembly.validate`,
//! `new WebAssembly.Module`, `new WebAssembly.Instance` and calls of exported numeric functions,
//! over the Rust executor, with real object identities, resource bounds and the native shell's
//! exceptions. The live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_vm/corpus.golden");

/// The part of the corpus that defines the modules, as the other programs start with it.
fn modules() -> &'static str {
    let end = CORPUS
        .find("function t(")
        .expect("the corpus defines t after the modules");
    &CORPUS[..end]
}

/// A program over the corpus modules, with `t` and `inst` as in the corpus.
fn program(body: &str) -> String {
    let start = CORPUS.find("function t(").expect("t");
    let end = CORPUS.find("var math = ").expect("the shared instances");
    format!("{}{}\n{body}", modules(), &CORPUS[start..end])
}

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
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

fn run(source: &str) -> Result<(), Error> {
    script(source)
        .execute_value_with_output(100_000_000, |_| {})
        .map(drop)
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    // A printed function spans several lines.
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 250, "{} lines", expected.len());
}

#[test]
fn exported_functions_compute_with_numbers() {
    let out = lines(&program(
        "var i = inst(MATH);
         print(i.exports.add(2, 3), i.exports.f64(1.5), i.exports.f32(0.1), i.exports.div(7, 2));
         var f = i.exports.add, g = i.exports.alias;
         print(f(40, 2), g(1, 1), f === g, i.exports.add === i.exports.add, typeof f, f.name, f.length);
         print(i.exports.nothing(), String(i.exports.pair()), i.exports.count(1000));",
    ));
    assert_eq!(
        out,
        [
            "5 1.5 0.10000000149011612 3",
            "42 2 true true function 0 2",
            "undefined 1,2 1000"
        ]
    );
}

#[test]
fn a_module_is_a_copy_of_its_bytes() {
    let out = lines(&program(
        "var bytes = new Uint8Array(MATH); var m = new WebAssembly.Module(bytes);
         bytes[0] = 9; bytes[8] = 1;
         var i = new WebAssembly.Instance(m);
         print(i.exports.add(1, 2), WebAssembly.validate(bytes), WebAssembly.validate(MATH));",
    ));
    assert_eq!(out, ["3 false true"]);
}

#[test]
fn instances_keep_what_they_export_alive() {
    let out = lines(&program(
        "function make() { var i = new WebAssembly.Instance(new WebAssembly.Module(MATH)); return i.exports.add }
         var f = make(), h = make();
         for (var n = 0; n < 200; n++) { var j = new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX)); }
         print(f(1, 2), h(3, 4), f === h);",
    ));
    assert_eq!(out, ["3 7 false"]);
}

#[test]
fn memory_is_returned_when_instances_die() {
    // Each instance may grow to 16 MiB, so only a few could be live at once, but far more than
    // that can be made one after another.
    let out = lines(&program(
        "var last; for (var n = 0; n < 400; n++) { last = new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX)); }
         print(last.exports.size());",
    ));
    assert_eq!(out, ["1"]);
}

#[test]
fn live_instances_are_bounded_by_the_realm_budget() {
    let result = run(&program(
        "var held = []; for (var n = 0; n < 20; n++) held.push(new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX)));",
    ));
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
}

#[test]
fn memory_growth_stops_at_the_bound() {
    // Natively the memory may grow to 65536 pages; here to the buffer bound of 256.
    let out = lines(&program(
        "var m = inst(MEMNOMAX); var r = [m.exports.grow(100), m.exports.grow(155), m.exports.grow(1), m.exports.size()];
         print(String(r));",
    ));
    assert_eq!(out, ["1,101,-1,256"]);
}

#[test]
fn runaway_loops_end_the_script() {
    let result = run(&program("var m = inst(MATH); m.exports.count(2000000000);"));
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
}

#[test]
fn the_work_of_all_calls_shares_one_budget() {
    // 20 calls of 10 million iterations are 200 million, past the 100 million of the realm.
    let result = run(&program(
        "var m = inst(MATH); for (var n = 0; n < 20; n++) m.exports.count(10000000);",
    ));
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
}

/// A valid module of `(1 << 20) + 100` bytes: the header and one custom section.
const BIG: &str = "var n = (1 << 20) + 100, big = new Uint8Array(n), len = n - 12;
    fill(big, 0); big[8] = 0; big[9] = (len & 127) | 128; big[10] = ((len >> 7) & 127) | 128;
    big[11] = len >> 14; big[12] = 1; big[13] = 97;";

#[test]
fn oversized_modules_are_refused_not_truncated() {
    // Validating needs no storage, so it answers as the native shell does.
    assert_eq!(
        lines(&program(&format!(
            "{BIG} print(WebAssembly.validate(big));"
        ))),
        ["true"]
    );
    let result = run(&program(&format!("{BIG} new WebAssembly.Module(big);")));
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
    // Update the declared custom section length as well as the view length.
    let at_limit = BIG.replace("(1 << 20) + 100", "(1 << 20)");
    assert_eq!(
        lines(&program(&format!(
            "{at_limit} print(String(new WebAssembly.Module(big)));"
        ))),
        ["[object WebAssembly.Module]"]
    );
}

const EXPORTED_CALLS: &[(&str, &str)] = &[
    (
        "var f=inst(MATH).exports.add; try { new f(1,2) } catch(e) { print(e.name) }",
        "TypeError",
    ),
    (
        "try { var i = inst(INT64); print(i.exports.id('x')) } catch(e) { print(e.name) }",
        "SyntaxError",
    ),
    ("var i = inst(INT64); print(i.exports.id(true))", "1"),
    (
        "try { var i = inst(INT64); print(i.exports.id({})) } catch(e) { print(e.name) }",
        "SyntaxError",
    ),
    ("print(typeof WebAssembly)", "object"),
    (
        "try { print(inst(MATH).exports.nope(1)) } catch(e) { print(e.name) }",
        "TypeError",
    ),
    (
        "try { var i = inst(MATH); print(i.exports.nope(1)) } catch(e) { print(e.name) }",
        "TypeError",
    ),
    (
        "try { var i = inst(MATH); var f = i.exports.nope; print(f(1)) } catch(e) { print(e.name) }",
        "TypeError",
    ),
    (
        "var o = { f: inst(MATH).exports.add }; print(o.f(1, 2))",
        "3",
    ),
    ("var a = [inst(MATH).exports.add]; print(a[0](1, 2))", "3"),
    (
        "print([1, 2, 3].map(inst(MATH).exports.f64).join())",
        "1,2,3",
    ),
    ("print(inst(MATH).exports.add.call(null, 1, 2))", "3"),
    (
        "var i = inst(MATH); var e = i.exports; print(e.add(1, 2))",
        "3",
    ),
    (
        "var f = inst(MATH).exports.add; print(f instanceof Function, f.name, f.length)",
        "true 0 2",
    ),
    (
        "try { var i = inst(IMPFUNC, { env: { cb: inst(MATH).exports.nothing } }); print(typeof i) } catch(e) { print(e.name, e.message.split(' (evaluating')[0]) }",
        "LinkError imported function env:cb signature doesn't match the provided WebAssembly function's signature",
    ),
    (
        "var m = inst(MEMORY).exports; var i = inst(IMPFUNC, { env: { cb: m.size } }); print(i.exports.call(), i.exports.call.length, i.exports.call.name, typeof i.exports.call)",
        "1 0 1 function",
    ),
    (
        "var m = inst(MEMORY).exports; var a = inst(IMPFUNC, { env: { cb: m.size } }), b = inst(IMPFUNC, { env: { cb: m.size } }); m.grow(1); print(a.exports.call() + b.exports.call(), a.exports.call === b.exports.call)",
        "4 false",
    ),
    (
        "var f = inst(INT64).exports.id; print(f(0xffffffffffffffffn), typeof f(4n), f(-9223372036854775808n))",
        "-1 bigint -9223372036854775808",
    ),
    (
        "WebAssembly.instantiate(EMPTY).then(function () { print(1) })",
        "1",
    ),
    (
        "WebAssembly.compile(MATH).then(function (m) { print(typeof m, WebAssembly.Module.exports(m).length) })",
        "object 12",
    ),
    (
        "WebAssembly.instantiate(MATH).then(function (r) { print(r.instance.exports.add(1, 2)) })",
        "3",
    ),
];

#[test]
fn exported_functions_work_with_member_calls_callbacks_and_bigints() {
    for &(body, output) in EXPORTED_CALLS {
        assert_eq!(lines(&program(body)), [output], "{body}");
    }
}

/// Programs that run natively and require an unsupported interface here.
const REFUSED: &[&str] = &[
    "function cb() { return 7 } var i = inst(IMPFUNC, { env: { cb: cb } }); print(i.exports.call())",
    "var i = inst(MATH); print(i.exports.add({ valueOf: function () { return 3 } }, 1))",
    "var i = inst(MATH); print(i.exports.f64({ toString: function () { return '3' } }))",
    "print(WebAssembly.validate(EMPTY, { builtins: ['js-string'] }))",
    "print(String(new WebAssembly.Module(EMPTY, { importedStringConstants: 's' })))",
    "print(typeof WebAssembly.Memory)",
    "print(typeof WebAssembly.compile)",
    "print(typeof WebAssembly.Module.exports)",
    "print(Object.keys(WebAssembly))",
    "var i = inst(MEMEXPORT); print(typeof i.exports.mem.grow)",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &source in REFUSED {
        let source = program(source);
        // Either the compiler or the run refuses it, never a wrong answer.
        let refused = match compile(&source.encode_utf16().collect::<Vec<_>>()) {
            Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
            Err(other) => panic!("{source}: {other:?}"),
            Ok(script) => matches!(
                script.execute_value(100_000_000),
                Err(Error::Unsupported { .. })
            ),
        };
        assert!(refused, "{source}");
    }
    for source in [
        "new WebAssembly.Module(...[new Uint8Array(8)])",
        "WebAssembly.validate",
        "WebAssembly.compile",
        "var f = WebAssembly.instantiate",
        "var f = WebAssembly",
    ] {
        match compile(&source.encode_utf16().collect::<Vec<_>>()) {
            Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => {}
            Err(other) => panic!("{source}: {other:?}"),
            Ok(_) => panic!("{source} compiled"),
        }
    }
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

/// Run a program and return its output. The native shell needs its own libraries.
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

static PROGRAMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Write `program` to a file of its own.
fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file =
        std::env::temp_dir().join(format!("jsc_rs_wasm_vm_{}_{number}.js", std::process::id()));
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

/// The programs whose output the other tests spell out, so those expectations are the native
/// ones.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for &(body, _) in EXPORTED_CALLS {
        compare_with_native(&program(body));
    }

    for body in [
        "var i = inst(MATH);
         print(i.exports.add(2, 3), i.exports.f64(1.5), i.exports.f32(0.1), i.exports.div(7, 2));
         var f = i.exports.add, g = i.exports.alias;
         print(f(40, 2), g(1, 1), f === g, i.exports.add === i.exports.add, typeof f, f.name, f.length);
         print(i.exports.nothing(), String(i.exports.pair()), i.exports.count(1000));",
        "function make() { var i = new WebAssembly.Instance(new WebAssembly.Module(MATH)); return i.exports.add }
         var f = make(), h = make();
         for (var n = 0; n < 200; n++) { var j = new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX)); }
         print(f(1, 2), h(3, 4), f === h);",
        "var last; for (var n = 0; n < 400; n++) { last = new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX)); }
         print(last.exports.size());",
    ] {
        assert!(!compare_with_native(&program(body)).is_empty(), "{body}");
    }
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for &source in REFUSED {
        let file = program_file(&program(source));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{source}");
    }
}

/// The bounds this engine adds are not the native ones: the program they stop runs natively.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_the_bounds_stop() {
    let (native, library) = live_binaries();
    for body in [
        "var m = inst(MATH); print(m.exports.count(300000000));",
        "var m = inst(MEMNOMAX); print(m.exports.grow(300), m.exports.size());",
        "var held = []; for (var n = 0; n < 20; n++) held.push(new WebAssembly.Instance(new WebAssembly.Module(MEMNOMAX))); print(held.length);",
    ] {
        let file = program_file(&program(body));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{body}");
    }
}
