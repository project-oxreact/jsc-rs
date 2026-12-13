// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.compile` and `WebAssembly.instantiate`: the promises they return, what they
//! resolve and reject with, the snapshot of the bytes, the order of their tasks and of the
//! microtasks around them, the roots of what is pending, and the bounds this engine adds. The
//! live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_async_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules and helpers, then one case per line, run one after
/// the other, and what the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_async_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_async_vm/corpus.golden");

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

fn run(source: &str) -> Result<usize, Error> {
    let mut printed = 0;
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |_| printed += 1)
        .map(|_| printed)
}

/// The corpus up to its first case, which defines the modules, the helpers and the runner of the
/// cases (without running any).
fn prelude() -> &'static str {
    let end = CORPUS.find("\nc('").expect("the corpus has cases") + 1;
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
    assert!(expected.len() > 70, "{} lines", expected.len());
    // The cases are all in the recorded output, none cut short by an error that ends the run.
    assert_eq!(expected.len(), CORPUS.matches("\nc('").count());
}

/// What the promises do, spelled out beside the corpus: the native shell prints the same, which
/// the live test checks.
const SPELLED_OUT: &[(&str, &[&str])] = &[
    // Native compilations can finish in either order. Number the completions
    // when they arrive and check the microtask checkpoint after each task.
    (
        "var count = 0;
         function completed() {
             var n = ++count;
             print('compiled', n);
             Promise.resolve().then(function () { print('after', n) });
         }
         WebAssembly.compile(EMPTY).then(completed);
         WebAssembly.compile(EMPTY).then(completed);
         Promise.resolve().then(function () { print('microtask') });
         print('sync');",
        &["sync", "microtask", "compiled 1", "after 1", "compiled 2", "after 2"],
    ),
    // The bytes are copied when the call is made.
    (
        "var b = bytes(MATH); var p = WebAssembly.instantiate(b); b.fill(0);
         p.then(function (r) { print(r.instance.exports.add(20, 22)) });",
        &["42"],
    ),
    // A module that is given is linked in the call: its link error is a rejection that is
    // ready at once, while one for bytes comes from the task. Both have the engine's messages.
    (
        "WebAssembly.instantiate(IMPFUNC, {}).catch(function (e) { print('bytes', e.name, e.message) });
         WebAssembly.instantiate(new WebAssembly.Module(IMPFUNC), {}).catch(function (e) { print('module', e.name, e.message.split(' (evaluating')[0]) });
         Promise.resolve().then(function () { print('microtask') });",
        &[
            "module TypeError import env:cb must be an object",
            "microtask",
            "bytes TypeError import env:cb must be an object",
        ],
    ),
    // The start function and the data segments run in the task, not in the call.
    (
        "var mem = mem1(), g = new WebAssembly.Global({ value: 'i32', mutable: true }, 10);
         var m = new WebAssembly.Module(START);
         var p = WebAssembly.instantiate(m, { env: { mem: mem, g: g } });
         print('call', mm(mem, 0), mm(mem, 4), g.value);
         p.then(function (i) { print('task', mm(mem, 0), mm(mem, 4), g.value, i.exports.get()) });",
        &["call 0 0 10", "task 7 42 11 11"],
    ),
    // What rejects, and with what.
    (
        "WebAssembly.compile(bytes(2)).catch(function (e) { print(e.name, e.message) });
         WebAssembly.instantiate(STARTTRAP).catch(function (e) { print(e.name, e.message) });",
        &[
            "CompileError WebAssembly.Module doesn't parse at byte 0: expected a module of at least 8 bytes",
            "RuntimeError Unreachable code should not be executed",
        ],
    ),
    // A request that nothing refers to still runs, and its reactions with it.
    (
        "(function () { var secret = 21; WebAssembly.compile(EMPTY).then(function () { print(secret * 2) }) })(); frames(); churn();",
        &["42"],
    ),
];

#[test]
fn promises_resolve_and_reject_as_the_native_shell_does() {
    for &(body, printed) in SPELLED_OUT {
        assert_eq!(lines(&program(body)), printed, "{body}");
    }
}

/// The same programs natively, so the expectations above are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_agrees_with_the_spelled_out_programs() {
    for &(body, printed) in SPELLED_OUT {
        let native = compare_with_native(&program(body));
        assert_eq!(native.lines().collect::<Vec<_>>(), printed, "{body}");
    }
}

/// A start function that never ends is stopped by the one budget, whichever way the module comes:
/// the engine's budget error, not a hang. (Natively it never ends.)
#[test]
fn the_budget_bounds_a_start_function() {
    for body in [
        "WebAssembly.instantiate(SPIN).then(function () { print('never') })",
        "WebAssembly.instantiate(new WebAssembly.Module(SPIN)).then(function () { print('never') })",
        "for (var i = 0; i < 50; i++) { WebAssembly.instantiate(SPIN).catch(function () { print('never') }) }",
    ] {
        assert!(
            matches!(run(&program(body)), Err(Error::BudgetExceeded(_))),
            "{body}"
        );
    }
}

/// The requests that wait are bounded in number and in the bytes they hold, and what a request
/// held goes back when it runs.
#[test]
fn pending_requests_are_bounded_and_give_their_room_back() {
    let many = |count: usize| {
        program(&format!(
            "var ps = []; for (var i = 0; i < {count}; i++) ps.push(WebAssembly.compile(EMPTY));
             Promise.all(ps).then(function (r) {{ print(r.length) }});"
        ))
    };
    assert_eq!(run(&many(4096)).unwrap(), 1);
    assert!(matches!(run(&many(4097)), Err(Error::Unsupported { .. })));
    // Again after they ran, as the count is of those waiting.
    let twice = program(
        "function more() { var ps = []; for (var i = 0; i < 4000; i++) ps.push(WebAssembly.compile(EMPTY)); return Promise.all(ps) }
         more().then(more).then(function (r) { print(r.length) });",
    );
    assert_eq!(lines(&twice), ["4000"]);

    // A megabyte each: the copies of those that wait count against the buffer budget, of which
    // buffers that the script holds have taken all but a few megabytes.
    let big = |count: usize| {
        program(&format!(
            "var held = []; for (var i = 0; i < 7; i++) held.push(new ArrayBuffer(1 << 24));
             for (var i = 0; i < 10; i++) held.push(new ArrayBuffer(1 << 20));
             var b = new Uint8Array(1 << 20); b.set(EMPTY); var ps = [];
             for (var i = 0; i < {count}; i++) ps.push(WebAssembly.compile(b).catch(function (e) {{ return e.name }}));
             Promise.all(ps).then(function (r) {{ print(r.length, r[0]) }});"
        ))
    };
    assert_eq!(lines(&big(3)), ["3 CompileError"]);
    assert!(matches!(run(&big(30)), Err(Error::Unsupported { .. })));
    let one_at_a_time = program(
        "var held = []; for (var i = 0; i < 7; i++) held.push(new ArrayBuffer(1 << 24));
         for (var i = 0; i < 10; i++) held.push(new ArrayBuffer(1 << 20));
         var b = new Uint8Array(1 << 20); b.set(EMPTY); var n = 0;
         function next() { if (n++ == 40) { print('done', n); return } WebAssembly.compile(b).catch(next2) }
         function next2() { next() }
         next();",
    );
    assert_eq!(lines(&one_at_a_time), ["done 41"]);
    // More than a module may be is refused, as `new WebAssembly.Module` refuses it.
    let over =
        program("var b = new Uint8Array((1 << 20) + 1); b.set(EMPTY); WebAssembly.compile(b)");
    assert!(matches!(run(&over), Err(Error::Unsupported { .. })));
}

/// What an instantiation reserved is given back when it dies, whether it was made from bytes or
/// from a module, and whether the promise for it was kept: hundreds of 16 MiB reservations fit.
#[test]
fn instances_made_by_promises_are_collected() {
    for source in ["MEMNOMAX", "new WebAssembly.Module(MEMNOMAX)"] {
        let body = format!("loopInstantiate({source}, 300).then(function (n) {{ print(n) }})");
        assert_eq!(lines(&program(&body)), ["300"], "{source}");
    }
    // 300 requests wait at once and nothing holds their promises: each instance is garbage as
    // soon as its task has run, so the memory they reserve does not add up.
    let dropped = program(
        "function go() { for (var i = 0; i < 300; i++) WebAssembly.instantiate(MEMNOMAX) }
         go(); WebAssembly.compile(EMPTY).then(function () { print('done') });",
    );
    assert_eq!(lines(&dropped), ["done"]);
    let paced = program(
        "var n = 0; function go() { if (n++ == 200) { print('done'); return } WebAssembly.instantiate(MEMNOMAX); Promise.resolve().then(wait) }
         function wait() { WebAssembly.compile(EMPTY).then(go) }
         go();",
    );
    assert_eq!(lines(&paced), ["done"]);
}

/// Programs that run natively and require what this engine does not have.
const REFUSED: &[&str] = &[
    // A getter of the script's runs where there is no activation for it.
    "WebAssembly.instantiate(IMPFUNC, { get env() { return { cb: 1 } } }).catch(function (e) { print(e.name) })",
    "WebAssembly.instantiate(new WebAssembly.Module(IMPFUNC), { get env() { return {} } }).catch(function (e) { print(e.name) })",
    // A function of the script cannot be linked.
    "WebAssembly.instantiate(IMPFUNC, { env: { cb: function () { return 7 } } }).then(function (r) { print(r.instance.exports.call()) })",
    "WebAssembly.instantiate(new WebAssembly.Module(IMPFUNC), { env: { cb: function () { return 7 } } }).then(function (i) { print(i.exports.call()) })",
    // Compile options that name builtins or string constants.
    "WebAssembly.compile(EMPTY, { builtins: ['js-string'] }).then(function () { print(1) })",
    "WebAssembly.instantiate(EMPTY, undefined, { importedStringConstants: 's' }).then(function () { print(1) })",
    // Functions are called by name only.
    "print(typeof WebAssembly.compile)",
    "print(typeof WebAssembly.instantiate)",
    "var c = WebAssembly.compile; c(EMPTY).then(function () { print(1) })",
    "WebAssembly.compile.call(null, EMPTY).then(function () { print(1) })",
    "[EMPTY].map(WebAssembly.compile)[0].catch(function (e) { print(e.name) })",
    // A module of a kind the executor does not model is refused as `new WebAssembly.Module` refuses it.
    "WebAssembly.compile(bytes([0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 22, 1, 20, 0, 253, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11])).then(function () { print(1) })",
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
        "jsc_rs_wasm_async_vm_{}_{number}.js",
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

/// The bounds this engine adds are not the native ones: the programs they stop run natively.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_the_bounds_stop() {
    let (native, library) = live_binaries();
    for body in [
        "var ps = []; for (var i = 0; i < 4097; i++) ps.push(WebAssembly.compile(EMPTY)); Promise.all(ps).then(function (r) { print(r.length) })",
        "var b = new Uint8Array(1 << 20); b.set(EMPTY); var ps = []; for (var i = 0; i < 300; i++) ps.push(WebAssembly.compile(b).catch(function (e) { return e.name })); Promise.all(ps).then(function (r) { print(r.length, r[0]) })",
        "var b = new Uint8Array((1 << 20) + 1); b.set(EMPTY); WebAssembly.compile(b).catch(function (e) { print(e.name) })",
        "function go() { for (var i = 0; i < 300; i++) WebAssembly.instantiate(MEMNOMAX) } go(); WebAssembly.compile(EMPTY).then(function () { print('done') })",
    ] {
        let file = program_file(&program(body));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{body}");
    }
}
