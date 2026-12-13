// SPDX-License-Identifier: BSD-3-Clause
//! The `WebAssembly` namespace as a per-realm object, and the functions on it as function objects:
//! descriptors, names, lengths, key order and tags, constructors read as values and used with
//! `instanceof`, `Reflect.construct` and `class ... extends`, the prototypes of the constructors,
//! `Module.imports`, `exports` and `customSections` called by name, extracted, with `call`,
//! `apply` and spread, and the realm that exceptions, promises and results belong to. The
//! recorded outputs are what the pinned native shell printed; the live tests compare the real
//! shells.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_namespace_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The corpus: the helpers, then one independent test per line.
const CORPUS: &str = include_str!("wasm_namespace_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_namespace_vm/corpus.golden");
/// The cases whose promises settle later, run together.
const ASYNC: &str = include_str!("wasm_namespace_vm/async.js");
const ASYNC_GOLDEN: &str = include_str!("wasm_namespace_vm/async.golden");
/// The namespace and its functions as a script reads them, as one program.
const DESCRIPTORS: &str = include_str!("wasm_namespace_vm/descriptors.js");
const DESCRIPTORS_GOLDEN: &str = include_str!("wasm_namespace_vm/descriptors.golden");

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

fn refused(source: &str) -> bool {
    match compile(&source.encode_utf16().collect::<Vec<_>>()) {
        Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
        Err(other) => panic!("{source}: {other:?}"),
        Ok(script) => matches!(
            script.execute_value(100_000_000),
            Err(Error::Unsupported { .. })
        ),
    }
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
    assert!(GOLDEN.lines().count() > 80);
}

#[test]
fn promises_settle_in_the_realm_of_the_function_called() {
    assert_prints(ASYNC, ASYNC_GOLDEN, "async");
    // The cross-realm results are the point of the cases.
    assert!(ASYNC_GOLDEN.contains("x1 true false true"));
    assert!(ASYNC_GOLDEN.contains("x4 true false true"));
}

#[test]
fn the_namespace_reads_as_it_does_natively() {
    assert_prints(DESCRIPTORS, DESCRIPTORS_GOLDEN, "descriptors");
}

/// Programs and what the native shell printed for them.
const PROGRAMS: &[(&str, &[&str])] = &[
    #[cfg(feature = "system-icu")]
    (
        r#"t('cs date', function(){ var m = new WebAssembly.Module(B); return WebAssembly.Module.customSections(m, new Date(0)).length });"#,
        &["cs date => 0"],
    ),
    (
        r#"t('Reflect.construct nt', function(){ var y = Reflect.construct(WebAssembly.Module, [B], Object); return Object.getPrototypeOf(y)===Object.prototype });"#,
        &["Reflect.construct nt => true"],
    ),
    // Realms each have a namespace of their own, up to the limit of the shell.
    (
        "var kept = [];\nfor (var i = 0; i < 20; i++) { var o = createGlobalObject(); kept.push(o.WebAssembly.Module.imports(new o.WebAssembly.Module(B)).length) }\nprint(kept.length, kept[19]);",
        &["20 0"],
    ),
    // A function read once and called many times answers like the call by name.
    (
        "var f = WebAssembly.Module.imports, m = new WebAssembly.Module(B), n = 0;\nfor (var i = 0; i < 500; i++) n += f(m).length + WebAssembly.Module.exports(m).length;\nprint(n, f === WebAssembly.Module.imports);",
        &["0 true"],
    ),
    // Constructors are functions: subclassing, Reflect.construct and instanceof follow them.
    (
        "class X extends WebAssembly.Memory { }\nvar x = new X({ initial: 1 });\nprint(x instanceof X, x instanceof WebAssembly.Memory, x.buffer.byteLength, Object.getPrototypeOf(x) === X.prototype);\nvar y = Reflect.construct(WebAssembly.Global, [{ value: 'i32' }, 3]);\nprint(y instanceof WebAssembly.Global, y.value);",
        &["true true 65536 true", "true 3"],
    ),
];

#[test]
fn programs_print_what_the_native_shell_printed() {
    for &(body, expected) in PROGRAMS {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

/// Programs that run natively and require what this engine does not model: the members of the
/// prototypes and of the namespace that it has no value for, enumeration of the namespace, a
/// replaced function a direct path would have to call, `bind`, and assignment to the global.
const REFUSED: &[&str] = &[
    r#"t('overwrite', function(){ var W = WebAssembly; WebAssembly = 5; var r = typeof WebAssembly; WebAssembly = W; return r });"#,
    r#"t('Object.keys', function(){ return Object.keys(WebAssembly).join() });"#,
    #[cfg(not(feature = "system-icu"))]
    r#"t('cs date', function(){ var m = new WebAssembly.Module(B); return WebAssembly.Module.customSections(m, new Date(0)).length });"#,
    r#"t('Instance.prototype.exports', function(){ return WebAssembly.Instance.prototype.exports });"#,
    r#"t('Global.prototype.value', function(){ return WebAssembly.Global.prototype.value });"#,
    r#"t('Namespace Tag', function(){ return typeof WebAssembly.Tag });"#,
    r#"t('Namespace Exception', function(){ return typeof WebAssembly.Exception });"#,
    r#"t('f assign', function(){ var f = WebAssembly.Module.imports; WebAssembly.Module.imports = function(){ return 'x' }; var r = WebAssembly.Module.imports(); WebAssembly.Module.imports = f; return r });"#,
    r#"t('f assign direct', function(){ var f = WebAssembly.Module.imports; WebAssembly.Module.imports = function(){ return 'x' }; var m = new WebAssembly.Module(B); var r = WebAssembly.Module.imports(m); WebAssembly.Module.imports = f; return r });"#,
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
}

// ---------------------------------------------------------------------------------------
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
        "jsc_rs_wasm_namespace_vm_{}_{number}.js",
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

fn compare_with_native_corpus(source: &str, golden: &str) {
    let expected = compare_with_native(source);
    assert_eq!(expected, golden, "the recorded output is stale");
}

/// The recorded outputs are what the pinned shell prints today, so they cannot rot, and the real
/// shell prints the same as this engine.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    compare_with_native_corpus(CORPUS, GOLDEN);
    compare_with_native_corpus(ASYNC, ASYNC_GOLDEN);
    compare_with_native_corpus(DESCRIPTORS, DESCRIPTORS_GOLDEN);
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

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for &body in REFUSED {
        // The native shell runs the program to its end, whatever it throws.
        let wrapped =
            format!("try {{ {body} }} catch (e) {{ print('threw', e.name) }}\nprint('done')");
        let file = program_file(&program(&wrapped));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.ends_with("done\n"), "{body}: {output}");
    }
}
