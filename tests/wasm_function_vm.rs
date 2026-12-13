// SPDX-License-Identifier: BSD-3-Clause
//! Exported WebAssembly functions as JavaScript `Function` objects: their prototype chain,
//! `instanceof Function`, own `length` and `name` descriptors, the absence of a `prototype` (they
//! are not constructors), and the same object however it is reached, by its export or out of a
//! table, across collections. The live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_function_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_function_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_function_vm/corpus.golden");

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
    assert!(expected.len() > 70, "{} lines", expected.len());
}

/// What an exported function is, spelled out beside the recorded corpus.
#[test]
fn an_exported_function_is_a_function_object() {
    let out = lines(&program(
        "var f = E().inc; print(f instanceof Object, f instanceof Function, typeof f, f.__proto__ === Function.prototype, f.constructor === Function);
print(f.name, f.length, f.hasOwnProperty('name'), f.hasOwnProperty('length'), f.hasOwnProperty('prototype'), 'prototype' in f);
print(JSON.stringify(Object.getOwnPropertyNames(f)), JSON.stringify(Object.getOwnPropertyDescriptor(f, 'name')), JSON.stringify(Object.getOwnPropertyDescriptor(f, 'length')));",
    ));
    assert_eq!(
        out,
        [
            "true true function true true",
            "1 1 true true false false",
            r#"["length","name"] {"value":"1","writable":false,"enumerable":false,"configurable":true} {"value":1,"writable":false,"enumerable":false,"configurable":true}"#,
        ]
    );
}

const FUNCTION_SOURCE: &str = r#"
var e = E(), f = e.tab.get(2), t = createGlobalObject().Function.prototype.toString;
delete f.name;
gc();
print(e.seven.toString());
print(t.call(f));
print(Function.prototype.toString.call(e.inc));
"#;

#[test]
fn exported_and_table_functions_show_the_original_index() {
    assert_eq!(
        lines(&program(FUNCTION_SOURCE)),
        [
            "function 0() {\n    [native code]\n}",
            "function 4() {\n    [native code]\n}",
            "function 1() {\n    [native code]\n}"
        ]
    );
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_function_source() {
    compare_with_native(&program(FUNCTION_SOURCE));
}

/// A function that is not an export, got out of a table, is the same kind of object, and a function
/// is one object however it is reached, before and after collections.
#[test]
fn functions_out_of_tables_are_the_same_function_objects() {
    let out = lines(&program(
        "var e = E(), f = e.tab.get(2), g = e.tab.get(0);
print(f instanceof Function, f.name, f.length, f.__proto__ === Function.prototype, g === e.seven, g instanceof Function);
churn();
print(e.tab.get(2) === f, e.tab.get(0) === g, f(), g.name, f.name);
var h = FT(1, g).get(0); print(h === g, h instanceof Function, h.name);",
    ));
    assert_eq!(
        out,
        ["true 4 0 true true true", "true true 5 0 4", "true true 0"]
    );
}

/// Function objects with properties of their own that hold their instance, their table and each
/// other are garbage once the script lets go, with the room their tables reserved, which a leak
/// would fill.
const CYCLES: &str = r#"var IMPT2 = mod(TY, sec(2, vec([impTable('env', 't', EXT, 2)])), funcs([0]), exports([exp('size', 0, 0)]), code([body([0xfc, 0x10, 0])]));
for (var i = 0; i < 20; i++) {
  var T = new WebAssembly.Table({ element: 'externref', initial: 1000000 });
  var I = inst(IMPT2, { env: { t: T } });
  var f = I.exports.size;
  f.keep = { I: I, T: T, f: f };
}
print('instance and function cycles');
for (var i = 0; i < 20; i++) {
  var H = new WebAssembly.Table({ element: 'funcref', initial: 1000000 });
  var g = E().tab.get(2);
  H.set(0, g);
  g.keep = { H: H, g: g, E: E() };
}
print('function and table cycles', g.name, g.keep.H.get(0) === g);"#;

#[test]
fn cycles_through_function_objects_are_collected() {
    assert_eq!(
        lines(&program(CYCLES)),
        [
            "instance and function cycles",
            "function and table cycles 4 true"
        ]
    );
}

/// The embedder's view of a function a script returns: the same own `name` and `length`, no
/// `prototype`, and the object is the one the instance keeps, with a table or without.
#[test]
fn an_embedder_reads_an_exported_function_like_any_function() {
    use jsc_rs::interpreter::RuntimeValue;
    let key = |name: &str| name.encode_utf16().collect::<Vec<u16>>();
    let run = |body: &str| {
        compile(&program(body).encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(100_000_000)
            .unwrap()
    };
    for body in ["E().inc", "E().tab.get(1)"] {
        let RuntimeValue::Object(function) = run(body) else {
            panic!("{body} is not an object");
        };
        assert_eq!(
            function.get(&key("length")).unwrap().to_string(),
            "1",
            "{body}"
        );
        assert_eq!(
            function.get(&key("name")).unwrap().to_string(),
            "1",
            "{body}"
        );
        assert_eq!(
            function.get(&key("prototype")).unwrap().to_string(),
            "undefined",
            "{body}"
        );
    }
    let RuntimeValue::Object(function) = run("E().tab.get(2)") else {
        panic!("not an object");
    };
    assert_eq!(function.get(&key("name")).unwrap().to_string(), "4");
    assert_eq!(function.get(&key("length")).unwrap().to_string(), "0");
}

/// The same program in the native shell, so the expectations above are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_agrees_with_the_spelled_out_programs() {
    compare_with_native(&program(CYCLES));
    for body in [
        "print(E().seven.toString())",
        "var f = E().inc; print(f instanceof Object, f instanceof Function, typeof f, f.__proto__ === Function.prototype, f.constructor === Function);
print(f.name, f.length, f.hasOwnProperty('name'), f.hasOwnProperty('length'), f.hasOwnProperty('prototype'), 'prototype' in f);
print(JSON.stringify(Object.getOwnPropertyNames(f)), JSON.stringify(Object.getOwnPropertyDescriptor(f, 'name')), JSON.stringify(Object.getOwnPropertyDescriptor(f, 'length')));",
        "var e = E(), f = e.tab.get(2), g = e.tab.get(0);
print(f instanceof Function, f.name, f.length, f.__proto__ === Function.prototype, g === e.seven, g instanceof Function);
churn();
print(e.tab.get(2) === f, e.tab.get(0) === g, f(), g.name, f.name);
var h = FT(1, g).get(0); print(h === g, h instanceof Function, h.name);",
    ] {
        compare_with_native(&program(body));
    }
}

/// Programs that run natively and need what this engine does not model of `Function.prototype` and
/// `Object`: the refusal is explicit, never a wrong answer.
const REFUSED: &[&str] = &[
    "var f=E().seven; print(f.caller)",
    "var f=E().seven; print(f.arguments)",
    "var e=E(); print(e.seven.valueOf()===e.seven)",
];

/// The text of an exported function, which the engine gives its index.
#[test]
fn an_exported_function_converts_to_the_text_the_engine_gives_it() {
    assert_eq!(
        lines(&program("print(E().seven.toString())")),
        ["function 0() {\n    [native code]\n}"]
    );
}

#[test]
fn what_the_prototype_does_not_model_is_refused() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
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
        "jsc_rs_wasm_function_vm_{}_{number}.js",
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
