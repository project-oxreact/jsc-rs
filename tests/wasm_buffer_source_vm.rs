// SPDX-License-Identifier: BSD-3-Clause
//! The `BufferSource` arguments of `WebAssembly.validate`, `compile`, `instantiate` and of the
//! `WebAssembly.Module` constructor: buffers that were detached, views that were detached or that a
//! shrinking buffer left out of bounds, views that follow a resizable buffer, and views of every
//! element type; the `TypeError` of a call that answers at once against the rejection of a promise;
//! the order in which the bytes, the imports and the options are checked and read; and calls
//! through aliases, `call`, `apply` and `Reflect`, and of another realm. The recorded outputs are
//! what the pinned native shell printed; the live tests compare the real shells.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_buffer_source_vm -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use std::process::Command;

/// The corpus: the modules and helpers, then one independent test per line.
const CORPUS: &str = include_str!("wasm_buffer_source_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_buffer_source_vm/corpus.golden");

fn prelude() -> &'static str {
    let end = CORPUS
        .find("// ---- tests ----")
        .expect("the corpus has tests");
    &CORPUS[..end]
}

fn program(body: &str) -> String {
    format!("{}\n{body}", prelude())
}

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

fn assert_prints(source: &str, golden: &str, what: &str) {
    let printed = lines(source).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = golden.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "{what}: output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len(), "{what}: line count");
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    assert_prints(CORPUS, GOLDEN, "corpus");
    assert!(GOLDEN.lines().count() > 160);
}

/// Programs and what the native shell printed for them.
const PROGRAMS: &[(&str, &[&str])] = &[
    // A detached buffer throws from the calls that answer at once and rejects the promises of the others.
    (
        "var u = new Uint8Array(EMPTY); u.buffer.transfer();\nvar kinds = [];\ntry { WebAssembly.validate(u) } catch (e) { kinds.push('validate ' + e.name) }\ntry { new WebAssembly.Module(u) } catch (e) { kinds.push('module ' + e.name) }\nvar c = WebAssembly.compile(u), i = WebAssembly.instantiate(u);\nkinds.push(c instanceof Promise, i instanceof Promise);\nc.catch(function (e) { print('compile', e.name) }); i.catch(function (e) { print('instantiate', e.name) });\nprint(kinds.join());",
        &[
            "validate TypeError,module TypeError,true,true",
            "compile TypeError",
            "instantiate TypeError",
        ],
    ),
    // The bytes are copied when the call is made, so a buffer that shrinks after it changes nothing.
    (
        "var b = new ArrayBuffer(SEVEN.length, { maxByteLength: 64 }); new Uint8Array(b).set(SEVEN);\nvar view = new Uint8Array(b), dv = new DataView(b, 0, SEVEN.length);\nvar c = WebAssembly.compile(view), i = WebAssembly.instantiate(dv);\nb.resize(2);\nvar after = [];\ntry { WebAssembly.validate(view) } catch (e) { after.push('view ok? no: ' + e.name) }\nPromise.all([c, i]).then(function (r) { print(r[0] instanceof WebAssembly.Module, r[1].instance.exports.seven(), after.join()) });",
        &["true 7 "],
    ),
    // Failures with large buffers give their memory back, hooks and rejections included.
    (
        "var n = 0;\nfor (var k = 0; k < 120; k++) {\n  var big = new ArrayBuffer(4194304); big.transfer();\n  try { WebAssembly.validate(big) } catch (e) { n++ }\n  try { new WebAssembly.Module(big) } catch (e) { n++ }\n  WebAssembly.compile(big).catch(function () { n++ });\n  WebAssembly.instantiate(big).catch(function () { n++ });\n  if (k % 40 == 0) gc();\n}\ngc();\nvar live = new ArrayBuffer(16777216);\nPromise.resolve().then(function () { return Promise.resolve() }).then(function () { print(n, live.byteLength) });",
        &["480 16777216"],
    ),
    // A function of another realm throws and rejects with that realm's TypeError.
    (
        "var o = createGlobalObject(), v = o.WebAssembly.validate, c = o.WebAssembly.compile, u = new Uint8Array(EMPTY); u.buffer.transfer();\nvar r = [];\ntry { v(u) } catch (e) { r.push(e instanceof o.TypeError, e instanceof TypeError) }\nc.call(null, u).catch(function (e) { print(r.join(), e instanceof o.TypeError, e instanceof TypeError) });",
        &["true,false true false"],
    ),
];

#[test]
fn programs_print_what_the_native_shell_printed() {
    for &(body, expected) in PROGRAMS {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

/// Paths that were refused before, with what the pinned shell prints for them.
const FORMERLY_REFUSED: &[(&str, &str)] = &[
    (
        "t('v opts getters valid', ()=>{ log = []; var r = WebAssembly.validate(EMPTY, opts('v')); return [r, log.join()] });",
        "v opts getters valid => [true,\"v:i,v:b\"]",
    ),
    (
        "t('v opts getter throws', ()=>WebAssembly.validate(EMPTY, { get builtins(){ throw new RangeError('b') } }));",
        "v opts getter throws !! RangeError: b",
    ),
    (
        "t('v opts getter detaches', ()=>{ var u = new Uint8Array(EMPTY); return WebAssembly.validate(u, { get builtins(){ u.buffer.transfer(); return undefined } }) });",
        "v opts getter detaches => true",
    ),
    (
        "t('v opts proxy', ()=>{ log = []; var p = new Proxy({}, { get(t, k){ log.push(String(k)); return undefined } }); var r = WebAssembly.validate(EMPTY, p); return [r, log.join()] });",
        "v opts proxy => [true,\"importedStringConstants,builtins\"]",
    ),
    (
        "t('m opts getters valid', ()=>{ log = []; new WebAssembly.Module(EMPTY, opts('m')); return log });",
        "m opts getters valid => [\"m:i\",\"m:b\"]",
    ),
    (
        "t('m opts getters invalid', ()=>{ log = []; try { new WebAssembly.Module(BAD, opts('m')) } catch (e) { log.push(e.name) } return log });",
        "m opts getters invalid => [\"m:i\",\"m:b\",\"CompileError\"]",
    ),
    (
        "t('m opts getter throws', ()=>new WebAssembly.Module(EMPTY, { get builtins(){ throw new RangeError('b') } }));",
        "m opts getter throws !! RangeError: b",
    ),
    (
        "t('m opts getter throws invalid', ()=>new WebAssembly.Module(BAD, { get builtins(){ throw new RangeError('b') } }));",
        "m opts getter throws invalid !! RangeError: b",
    ),
    (
        "t('m opts getter detaches', ()=>{ var u = new Uint8Array(EMPTY); return new WebAssembly.Module(u, { get builtins(){ u.buffer.transfer(); return undefined } }) instanceof WebAssembly.Module });",
        "m opts getter detaches => true",
    ),
    (
        "P('c opts getters', ()=>{ log = []; return WebAssembly.compile(EMPTY, opts('c')).then(function(v){ print('c log', log.join()); return v }) });",
        "c log c:i,c:b\nc opts getters ok Module",
    ),
    (
        "P('c opts getters invalid', ()=>{ log = []; return WebAssembly.compile(BAD, opts('c')).then(null, function(e){ print('c log2', log.join()); throw e }) });",
        "c log2 c:i,c:b\nc opts getters invalid rej CompileError: WebAssembly.Module doesn't parse at byte 0: unexpected version number 2 expected 1",
    ),
    (
        "P('c opts getter throws', ()=>WebAssembly.compile(EMPTY, { get builtins(){ throw new RangeError('b') } }));",
        "c opts getter throws rej RangeError: b",
    ),
    (
        "P('c opts getter detaches', ()=>{ var u = new Uint8Array(EMPTY); return WebAssembly.compile(u, { get builtins(){ u.buffer.transfer(); return undefined } }) });",
        "c opts getter detaches ok Module",
    ),
    (
        "P('i opts getters bytes', ()=>{ log = []; return WebAssembly.instantiate(SEVEN, undefined, opts('i')).then(function(v){ print('i log', log.join()); return v }) });",
        "i log i:i,i:b\ni opts getters bytes ok pair",
    ),
    (
        "P('i opts getters src detached', ()=>{ log = []; return WebAssembly.instantiate(detached(SEVEN), undefined, opts('i')).then(null, function(e){ print('i log3', log.join()); throw e }) });",
        "i log3 i:i,i:b\ni opts getters src detached rej TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    ),
    (
        "P('i opts getters src invalid', ()=>{ log = []; return WebAssembly.instantiate(BAD, undefined, opts('i')).then(null, function(e){ print('i log4', log.join()); throw e }) });",
        "i log4 i:i,i:b\ni opts getters src invalid rej CompileError: WebAssembly.Module doesn't parse at byte 0: unexpected version number 2 expected 1",
    ),
    (
        "P('i opts getter throws', ()=>WebAssembly.instantiate(SEVEN, undefined, { get builtins(){ throw new RangeError('b') } }));",
        "i opts getter throws rej RangeError: b",
    ),
    (
        "P('i opts getter throws src detached', ()=>WebAssembly.instantiate(detached(SEVEN), undefined, { get builtins(){ throw new RangeError('b') } }));",
        "i opts getter throws src detached rej RangeError: b",
    ),
    (
        "P('i opts getter detaches', ()=>{ var u = new Uint8Array(SEVEN); return WebAssembly.instantiate(u, undefined, { get builtins(){ u.buffer.transfer(); return undefined } }) });",
        "i opts getter detaches rej TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    ),
];

#[test]
fn formerly_refused_paths_print_what_the_native_shell_printed() {
    for &(body, expected) in FORMERLY_REFUSED {
        assert_eq!(lines(&program(body)).join("\n"), expected, "{body}");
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
        "jsc_rs_wasm_buffer_source_vm_{}_{number}.js",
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

/// The recorded outputs are what the pinned shell prints today, so they cannot rot, and the real
/// shell prints the same as this engine.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native(CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}

/// The programs whose output the tests above spell out, so those expectations are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for &(body, expected) in PROGRAMS {
        let printed = compare_with_native(&program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_the_formerly_refused_paths_the_same() {
    let (native, library) = live_binaries();
    for &(body, expected) in FORMERLY_REFUSED {
        let file = program_file(&program(body));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert_eq!(output.trim_end_matches('\n'), expected, "{body}");
    }
}
