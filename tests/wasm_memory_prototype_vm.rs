// SPDX-License-Identifier: BSD-3-Clause
//! The members of `WebAssembly.Memory.prototype` as function objects and an accessor: `grow`, the
//! `buffer` getter, `toFixedLengthBuffer` and `toResizableBuffer` with the engine's descriptors,
//! names and lengths; the receiver check every member makes first; calls through `call`, `apply`
//! and `Reflect`; memories of another realm; and subclasses, own properties and prototypes that
//! replace members. The recorded outputs are what the pinned native shell printed; the live tests
//! compare the real shells.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_memory_prototype_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The corpus: the helpers, then one independent test per line.
const CORPUS: &str = include_str!("wasm_memory_prototype_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_memory_prototype_vm/corpus.golden");
/// The prototype as a script reads it, in realms nothing has touched.
const DESCRIPTORS: &str = include_str!("wasm_memory_prototype_vm/descriptors.js");
const DESCRIPTORS_GOLDEN: &str = include_str!("wasm_memory_prototype_vm/descriptors.golden");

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
    assert!(GOLDEN.lines().count() > 100);
}

#[test]
fn the_prototype_reads_as_it_does_natively() {
    assert_prints(DESCRIPTORS, DESCRIPTORS_GOLDEN, "descriptors");
}

/// Programs and what the native shell printed for them.
const PROGRAMS: &[(&str, &[&str])] = &[
    // A member read once and called many times answers like the call on the memory.
    (
        "var g = WebAssembly.Memory.prototype.grow, m = new WebAssembly.Memory({ initial: 1, maximum: 40 }), n = 0;\nfor (var i = 0; i < 30; i++) n += g.call(m, 1);\nprint(n, m.buffer.byteLength / 65536, g === m.grow);",
        &["465 31 true"],
    ),
    // Memories made and dropped one after another keep the reserve of the realm.
    (
        "var last;\nfor (var i = 0; i < 300; i++) { var x = new WebAssembly.Memory({ initial: 1, maximum: 2 }); x.grow(1); last = x.buffer.byteLength }\nprint(last);",
        &["131072"],
    ),
    // A subclass keeps what the engine's methods do for it.
    (
        "class Counted extends WebAssembly.Memory {\n  constructor(d) { super(d); this.calls = 0 }\n  grow(n) { this.calls++; return super.grow(n) }\n}\nvar c = new Counted({ initial: 1, maximum: 5 });\nc.grow(1); c.grow(1); WebAssembly.Memory.prototype.grow.call(c, 1);\nprint(c.calls, c.buffer.byteLength / 65536, c instanceof WebAssembly.Memory);",
        &["2 4 true"],
    ),
];

#[test]
fn programs_print_what_the_native_shell_printed() {
    for &(body, expected) in PROGRAMS {
        assert_eq!(lines(&program(body)), expected, "{body}");
    }
}

/// Programs that run natively and require what this engine does not model: a resizable buffer
/// of a memory, an argument whose conversion would run the script's own method, and a spread
/// into `call` (which no built-in function takes here).
const REFUSED: &[&str] = &[
    r#"t('toResizable', function(){ return M.toResizableBuffer.call(m) });"#,
    r#"t('arg order ok', function(){ var l = []; var x = new WebAssembly.Memory({initial:1,maximum:5}); M.grow.call(x, {valueOf(){ l.push('v'); return 1 }}); return l });"#,
    r#"t('spread call', function(){ return M.grow.call(m, ...[1]) });"#,
];

#[test]
fn unsupported_paths_fail_explicitly() {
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
        "jsc_rs_wasm_memory_prototype_vm_{}_{number}.js",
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
    for (source, golden) in [(CORPUS, GOLDEN), (DESCRIPTORS, DESCRIPTORS_GOLDEN)] {
        let expected = compare_with_native(source);
        assert_eq!(expected, golden, "the recorded output is stale");
    }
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
