// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Memory` in compiled scripts: construction, the `buffer` that shares its bytes with
//! the instances using the memory, growth that detaches the old buffer, and memories that
//! instances export or import. The live tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_memory_vm -- --include-ignored
//! ```

use jsc_rs::compiler::compile;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_memory_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_memory_vm/corpus.golden");

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("t('").expect("the corpus has tests");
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

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 150, "{} lines", expected.len());
}

#[test]
fn a_buffer_is_one_object_until_the_memory_grows() {
    let out = lines(&program(
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 3 });
         var a = m.buffer, b = m.buffer;
         print(a === b, a.byteLength, a.resizable, a.detached);
         print(m.grow(1), a === m.buffer, a.byteLength, a.detached, m.buffer.byteLength);
         var c = m.buffer; m.grow(0);
         print(c === m.buffer, c.byteLength, c.detached, m.buffer.byteLength);",
    ));
    assert_eq!(
        out,
        [
            "true 65536 false false",
            "1 false 0 true 131072",
            "false 0 true 131072"
        ]
    );
}

#[test]
fn views_share_the_bytes_and_go_empty_when_the_buffer_is_detached() {
    let out = lines(&program(
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 2 });
         var u8 = new Uint8Array(m.buffer), u32 = new Uint32Array(m.buffer), dv = new DataView(m.buffer);
         u8[0] = 1; u8[1] = 2; u8[2] = 3; u8[3] = 4;
         print(u32[0], dv.getUint32(0, true), u8.length);
         m.grow(1);
         print(u8.length, u8[0], u8.byteLength, u8.byteOffset, u32.length);
         var again = new Uint8Array(m.buffer);
         print(again.length, again[0], again[3]);",
    ));
    assert_eq!(
        out,
        ["67305985 67305985 65536", "0 undefined 0 0 0", "131072 1 4"]
    );
}

#[test]
fn the_instance_and_the_script_see_the_same_bytes() {
    let out = lines(&program(
        "var i = inst(MEMEXP), m = i.exports.mem, v = new Uint8Array(m.buffer);
         i.exports.store8(5, 77); print(v[5]);
         v[6] = 55; print(i.exports.load8(6));
         print(i.exports.grow(1), v.length, m.buffer.byteLength, i.exports.size());
         print(m.grow(1), i.exports.size());",
    ));
    assert_eq!(out, ["77", "55", "1 0 131072 2", "2 3"]);
}

#[test]
fn an_imported_memory_is_the_script_s_own_object() {
    let out = lines(&program(
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 3 });
         var a = inst(IMP1, { env: { mem: m } }), b = inst(IMP1, { env: { mem: m } });
         a.exports.store8(2, 9); print(b.exports.load8(2), new Uint8Array(m.buffer)[2]);
         var r = inst(REEXPORT, { env: { mem: m } });
         print(r.exports.out === m);",
    ));
    assert_eq!(out, ["9 9", "true"]);
}

#[test]
fn memory_is_returned_when_memories_die() {
    // Dropping a backing must return the charge for its growth too.
    let out = lines(&program(
        "var last; for (var n = 0; n < 400; n++) { last = new WebAssembly.Memory({ initial: 0 }); last.grow(1); }
         print(last.buffer.byteLength);",
    ));
    assert_eq!(out, ["65536"]);
}

/// What a program that passes one of the engine's bounds throws.
fn thrown(body: &str) -> String {
    let wrapped = format!("try {{ {body} }} catch (e) {{ print(e.name) }}");
    lines(&program(&wrapped)).join("\n")
}

#[test]
fn live_memories_are_bounded_by_the_realm_budget() {
    assert_eq!(
        thrown(
            "var held = []; for (var n = 0; n < 9; n++) held.push(new WebAssembly.Memory({ initial: 256 }));"
        ),
        "RangeError"
    );
    let out = lines(&program(
        "var held = []; for (var n = 0; n < 100; n++) {
           held.push(new WebAssembly.Memory({ initial: 1 }));
           held.push(new WebAssembly.Memory({ initial: 0, maximum: 256 }));
         }
         print(held.length, held[199].grow(1), held[199].buffer.byteLength);",
    ));
    assert_eq!(out, ["200 0 65536"]);
    let out = lines(&program(
        "var held = []; for (var n = 0; n < 20; n++) held.push(new WebAssembly.Memory({ initial: 1, maximum: 2 }));
         print(held.length);",
    ));
    assert_eq!(out, ["20"]);
}

#[test]
fn instances_over_an_imported_memory_reserve_nothing_for_it() {
    // All twenty instances must observe the same backing.
    let body = "var m = new WebAssembly.Memory({ initial: 1, maximum: 2 }), held = [];
         for (var n = 0; n < 20; n++) held.push(inst(IMP1, { env: { mem: m } }));
         held[19].exports.store8(1, 5); print(held.length, held[0].exports.load8(1));";
    assert_eq!(lines(&program(body)), ["20 5"]);
}

#[test]
fn growth_stops_at_the_bound() {
    // Natively the memory may grow to 65536 pages; here to the buffer bound of 256.
    assert_eq!(
        thrown("var m = new WebAssembly.Memory({ initial: 1 }); m.grow(300);"),
        "RangeError"
    );
    assert_eq!(
        thrown("var m = new WebAssembly.Memory({ initial: 300 });"),
        "RangeError"
    );
    let out = lines(&program(
        "var m = new WebAssembly.Memory({ initial: 1 }); print(m.grow(255), m.buffer.byteLength);",
    ));
    assert_eq!(out, ["1 16777216"]);
}

#[test]
fn memory_buffer_slices_and_shared_construction() {
    assert_eq!(
        lines(
            "var m=new WebAssembly.Memory({initial:1});print(m.buffer.slice(0,1).byteLength);var s=new WebAssembly.Memory({initial:1,maximum:2,shared:true});print(s.buffer instanceof SharedArrayBuffer)"
        ),
        ["1", "true"]
    );
}

/// Paths that were refused before, with what the pinned shell prints for them.
const FORMERLY_REFUSED: &[(&str, &str)] = &[(
    "new WebAssembly.Memory({ initial: 1n, address: 'i64' })",
    "",
)];

/// A memory's buffer is refused by `transfer` before the length is converted, and it stays one
/// after `grow` detached it.
const TRANSFER: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ": " + e.message) } }
var m = new WebAssembly.Memory({ initial: 1, maximum: 4 });
var b = m.buffer;
attempt(function () { return b.transfer() });
attempt(function () { return b.transferToFixedLength(8) });
attempt(function () { return b.transfer(Symbol()) });
attempt(function () { return b.transfer(-1) });
print(b.detached, b.byteLength, m.buffer === b);
var v = new Uint8Array(b); v[0] = 3;
print(v.length, v[0], new Uint8Array(m.buffer)[0]);
var m2 = new WebAssembly.Memory({ initial: 1, maximum: 4 });
var old = m2.buffer;
m2.grow(1);
print(old.detached, old.byteLength, m2.buffer.byteLength);
attempt(function () { return old.transfer() });
attempt(function () { return old.transfer(Symbol()) });
attempt(function () { return old.transferToFixedLength(1) });
attempt(function () { return m2.buffer.transfer(2) });
attempt(function () { return old.resize(1) });"#;
const TRANSFER_OUT: [&str; 12] = [
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"false 65536 true"#,
    r#"65536 3 3"#,
    r#"true 0 131072"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: Receiver cannot be detached because it is WebAssembly.Memory"#,
    r#"TypeError: ArrayBuffer is not resizable"#,
];

#[test]
fn a_memory_buffer_is_never_transferred() {
    assert_eq!(lines(TRANSFER), TRANSFER_OUT);
}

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

static PROGRAMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_memory_vm_{}_{number}.js",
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

/// The programs whose output the tests above spell out, so those expectations are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    let output = compare_with_native(TRANSFER);
    assert_eq!(output.lines().collect::<Vec<_>>(), TRANSFER_OUT);
    for body in [
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 3 });
         var a = m.buffer, b = m.buffer;
         print(a === b, a.byteLength, a.resizable, a.detached);
         print(m.grow(1), a === m.buffer, a.byteLength, a.detached, m.buffer.byteLength);
         var c = m.buffer; m.grow(0);
         print(c === m.buffer, c.byteLength, c.detached, m.buffer.byteLength);",
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 2 });
         var u8 = new Uint8Array(m.buffer), u32 = new Uint32Array(m.buffer), dv = new DataView(m.buffer);
         u8[0] = 1; u8[1] = 2; u8[2] = 3; u8[3] = 4;
         print(u32[0], dv.getUint32(0, true), u8.length);
         m.grow(1);
         print(u8.length, u8[0], u8.byteLength, u8.byteOffset, u32.length);
         var again = new Uint8Array(m.buffer);
         print(again.length, again[0], again[3]);",
        "var i = inst(MEMEXP), m = i.exports.mem, v = new Uint8Array(m.buffer);
         i.exports.store8(5, 77); print(v[5]);
         v[6] = 55; print(i.exports.load8(6));
         print(i.exports.grow(1), v.length, m.buffer.byteLength, i.exports.size());
         print(m.grow(1), i.exports.size());",
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 3 });
         var a = inst(IMP1, { env: { mem: m } }), b = inst(IMP1, { env: { mem: m } });
         a.exports.store8(2, 9); print(b.exports.load8(2), new Uint8Array(m.buffer)[2]);
         var r = inst(REEXPORT, { env: { mem: m } });
         print(r.exports.out === m);",
        "var last; for (var n = 0; n < 400; n++) { last = new WebAssembly.Memory({ initial: 1 }); }
         print(last.buffer.byteLength);",
        "var m = new WebAssembly.Memory({ initial: 1 }); print(m.grow(255), m.buffer.byteLength);",
        "var m = new WebAssembly.Memory({ initial: 1, maximum: 2 }), held = [];
         for (var n = 0; n < 20; n++) held.push(inst(IMP1, { env: { mem: m } }));
         held[19].exports.store8(1, 5); print(held.length, held[0].exports.load8(1));",
        "var held = []; for (var n = 0; n < 20; n++) held.push(new WebAssembly.Memory({ initial: 1, maximum: 2 }));
         print(held.length);",
    ] {
        compare_with_native(&program(body));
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

/// The bounds this engine adds stop programs that run natively.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_the_bounds_stop() {
    let (native, library) = live_binaries();
    let bounded = [
        "var held = []; for (var n = 0; n < 9; n++) held.push(new WebAssembly.Memory({ initial: 256 }));",
        "var m = new WebAssembly.Memory({ initial: 1 }); m.grow(300);",
        "var m = new WebAssembly.Memory({ initial: 300 });",
    ];
    for &body in bounded.iter() {
        // The native shell runs the program to its end, whatever it throws.
        let wrapped =
            format!("try {{ {body} }} catch (e) {{ print('threw', e.name) }}\nprint('done')");
        let file = program_file(&program(&wrapped));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.ends_with("done\n"), "{body}: {output}");
    }
}
