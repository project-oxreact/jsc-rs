// SPDX-License-Identifier: BSD-3-Clause
//! `TypedArray.prototype.set`, `subarray`, `slice`, `fill` and `copyWithin` in compiled
//! scripts: aliasing and overlapping storage, offset and range validation, resizable buffers,
//! and the bounded storage `slice` reserves. The names `set`, `fill`, `copyWithin` and `slice`
//! also belong to `Map`, `Array` and strings, so those receivers are checked too. The live tests
//! compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_methods_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_methods_vm/corpus.js");
const GOLDEN: &str = include_str!("typed_methods_vm/corpus.golden");

const SOURCES: &str = r#"let a = new Uint8Array(8);
a.set([1, 2, 300, -1, 4.9, '7', null, true]);
print(a);
a.set({length: 2, 0: 9, 1: 8}, 6);
print(a);
a.set('55', 1);
print(a);
let f = new Float32Array(4);
f.set(new Float64Array([1.5, 1e40, -0, NaN]));
print(f, 1 / f[2]);
let c = new Uint8ClampedArray(4);
c.set(new Int16Array([-5, 300, 100, 1000]));
print(c);
let w = new Uint16Array(4);
w.set(new Int8Array([-1, 1]), 2);
print(w);
print(a.set([]), a.set([], 8), a.set(new Uint8Array(0), 8));"#;

const SOURCES_OUT: [&str; 7] = [
    r#"1,2,44,255,4,7,0,1"#,
    r#"1,2,44,255,4,7,9,8"#,
    r#"1,5,5,255,4,7,9,8"#,
    r#"1.5,Infinity,0,NaN -Infinity"#,
    r#"0,255,100,255"#,
    r#"0,0,65535,1"#,
    r#"undefined undefined undefined"#,
];

const ALIASING: &str = r#"let b = new ArrayBuffer(16);
let u = new Uint8Array(b), w = new Uint32Array(b);
for (let i = 0; i < 16; ++i) u[i] = i;
u.copyWithin(2, 0, 6);
print(u);
u.copyWithin(0, 4, 10);
print(u);
u.set(u.subarray(0, 8), 4);
print(u);
u.set(u.subarray(6, 14), 2);
print(u);
w.set(new Uint8Array(b, 0, 3), 1);
print(w);
let s = u.subarray(4, 8);
s.fill(0xaa);
s[0] = 1;
print(u, s.byteOffset, s.length, s.buffer === b);
let r = u.slice(4, 8);
r[1] = 0;
print(r, u[5], r.buffer === b, r.buffer.byteLength, r.byteOffset);
print(u.fill(3, -2) === u, u.copyWithin(0, 1) === u, u.subarray() === u, u.slice() === u);"#;

const ALIASING_OUT: [&str; 8] = [
    r#"0,1,0,1,2,3,4,5,8,9,10,11,12,13,14,15"#,
    r#"2,3,4,5,8,9,4,5,8,9,10,11,12,13,14,15"#,
    r#"2,3,4,5,2,3,4,5,8,9,4,5,12,13,14,15"#,
    r#"2,3,4,5,8,9,4,5,12,13,4,5,12,13,14,15"#,
    r#"84148994,2,3,4"#,
    r#"2,3,4,5,1,170,170,170,3,0,0,0,4,0,0,0 4 4 true"#,
    r#"1,0,170,170 170 false 4 0"#,
    r#"true true false false"#,
];

const RANGES: &str = r#"let a = new Uint8Array(4);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(function () { return a.set() });
attempt(function () { return a.set([1], -1) });
attempt(function () { return a.set([1], -0.5) });
attempt(function () { return a.set([1, 2], 3) });
attempt(function () { return a.set([1, 2, 3, 4, 5]) });
attempt(function () { return a.set(new Uint8Array(3), 2) });
attempt(function () { return a.set({length: 9}) });
attempt(function () { return a.set(null) });
attempt(function () { return a.set(undefined, 1) });
attempt(function () { return a.set(5) });
attempt(function () { return a.set([1], Infinity) });
attempt(function () { return a.set([1], '3') });
attempt(function () { return a.fill(1, 3, 100) });
attempt(function () { return a.fill(2, -2, -1) });
attempt(function () { return a.fill(9, 3, 1) });
attempt(function () { return a.copyWithin(1, 2, 100) });
attempt(function () { return a.copyWithin(-1, -100) });
attempt(function () { return a.slice(-100, 100) });
attempt(function () { return a.slice(3, 1).length });
attempt(function () { return a.subarray(-1) });
attempt(function () { return a.subarray(1, -1) });
attempt(function () { return a.subarray(NaN, Infinity).length });"#;

const RANGES_OUT: [&str; 22] = [
    r#"TypeError: Expected at least one argument"#,
    r#"RangeError: Offset should not be negative"#,
    r#"undefined"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"TypeError: null is not an object (evaluating 'a.set(null)')"#,
    r#"TypeError: undefined is not an object (evaluating 'a.set(undefined, 1)')"#,
    r#"undefined"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"undefined"#,
    r#"1,0,0,1"#,
    r#"1,0,2,1"#,
    r#"1,0,2,1"#,
    r#"1,2,1,1"#,
    r#"1,2,1,1"#,
    r#"1,2,1,1"#,
    r#"0"#,
    r#"1"#,
    r#"2,1"#,
    r#"4"#,
];

const RESIZING: &str = r#"let b = new ArrayBuffer(8, {maxByteLength: 32});
let t = new Uint8Array(b), fixed = new Uint8Array(b, 2, 4), off = new Uint8Array(b, 6);
let tail = t.subarray(2), part = t.subarray(2, 4);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
t.fill(1);
b.resize(16);
t.fill(2, 8);
print(t, t.length, tail.length, part.length, off.length);
print(t.slice(6, 12), t.subarray(12).length);
b.resize(5);
print(t.length, fixed.length, off.length, tail.length, part.length);
attempt(function () { return fixed.fill(1) });
attempt(function () { return fixed.slice() });
attempt(function () { return fixed.copyWithin(0, 1) });
attempt(function () { return fixed.set([1]) });
attempt(function () { return t.set(fixed) });
attempt(function () { return fixed.subarray(0).length });
attempt(function () { return off.subarray(0).length });
attempt(function () { return off.subarray(1).length });
b.resize(20);
print(fixed.length, off.length, t.slice(18).length, t.fill(5, 19));"#;

const RESIZING_OUT: [&str; 12] = [
    r#"1,1,1,1,1,1,1,1,2,2,2,2,2,2,2,2 16 14 2 10"#,
    r#"1,1,2,2,2,2 4"#,
    r#"5 0 0 3 2"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"RangeError: Length out of range of buffer"#,
    r#"RangeError: Length out of range of buffer"#,
    r#"4 14 2 1,1,1,1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,5"#,
];

const DISPATCH: &str = r#"let m = new Map(), t = new Uint8Array(4);
print(m.set(t, 1) === m, m.get(t), m.set(t, 2).size, m.get(t));
print(t.set([1]), t.fill(2) + '', [1, 2, 3].fill(0, 1).join('-'), new Uint8Array([1, 2, 3, 4]).copyWithin(0, 2) + '', [1, 2, 3, 4].copyWithin(0, 2).join('-'));
print('hello'.slice(1, 3), [1, 2, 3].slice(1).join('-'), t.slice(1).length, new Uint8Array(70000).slice(1).length);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(function () { return [1, 2].subarray(1) });
attempt(function () { return 'abc'.subarray(0) });
attempt(function () { return new DataView(new ArrayBuffer(2)).set(1) });
attempt(function () { return new ArrayBuffer(4).subarray(1) });
attempt(function () { return ({}).set(1) });"#;

const DISPATCH_OUT: [&str; 8] = [
    r#"true 1 1 2"#,
    r#"undefined 2,2,2,2 1-0-0 3,4,3,4 3-4-3-4"#,
    r#"el 2-3 3 69999"#,
    r#"TypeError: [1, 2].subarray is not a function. (In '[1, 2].subarray(1)', '[1, 2].subarray' is undefined)"#,
    r#"TypeError: 'abc'.subarray is not a function. (In ''abc'.subarray(0)', ''abc'.subarray' is undefined)"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).set is not a function. (In 'new DataView(new ArrayBuffer(2)).set(1)', 'new DataView(new ArrayBuffer(2)).set' is undefined)"#,
    r#"TypeError: new ArrayBuffer(4).subarray is not a function. (In 'new ArrayBuffer(4).subarray(1)', 'new ArrayBuffer(4).subarray' is undefined)"#,
    r#"TypeError: ({}).set is not a function. (In '({}).set(1)', '({}).set' is undefined)"#,
];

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

/// Whether this engine refuses `source` outright, as opposed to running it.
fn refused(source: &str) -> bool {
    match compile(&source.encode_utf16().collect::<Vec<_>>()) {
        Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
        Err(other) => panic!("{source}: {other:?}"),
        Ok(script) => matches!(
            script.execute_value(10_000_000),
            Err(Error::Unsupported { .. })
        ),
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 4000, "{} lines", expected.len());
}

#[test]
fn set_copies_from_arrays_array_likes_strings_and_typed_arrays() {
    assert_eq!(lines(SOURCES), SOURCES_OUT);
}

/// Views over one buffer see each other's writes, so an overlapping copy must behave as if the
/// source had been read first.
#[test]
fn overlapping_and_shared_storage_behaves_like_a_snapshot() {
    assert_eq!(lines(ALIASING), ALIASING_OUT);
}

#[test]
fn offsets_and_ranges_are_validated_in_native_order() {
    assert_eq!(lines(RANGES), RANGES_OUT);
}

#[test]
fn methods_follow_a_resizable_buffer() {
    assert_eq!(lines(RESIZING), RESIZING_OUT);
}

/// Receivers other than typed arrays keep their own methods, or are told the method is not a
/// function.
#[test]
fn shared_method_names_still_reach_maps_arrays_and_strings() {
    assert_eq!(lines(DISPATCH), DISPATCH_OUT);
}

/// A copy made by `slice` reserves its bytes and gives them back with the buffer; a `subarray`
/// reserves nothing.
#[test]
fn slice_reserves_storage_and_subarray_shares_it() {
    // Far more than the realm may hold at once, one copy alive at a time.
    let out = lines(
        r"let total = 0;
          for (let i = 0; i < 60; ++i) { let s = new Uint8Array(1 << 24).slice(); total += s.length }
          print(total);",
    );
    assert_eq!(out, ["1006632960"]);
    // The source and seven copies fill the realm's 128 MiB.
    let out = lines(
        r"let a = new Uint8Array(1 << 24), kept = [];
          for (let i = 0; i < 7; ++i) kept.push(a.slice());
          print(kept.length, kept[6].length, kept[6].buffer === a.buffer);",
    );
    assert_eq!(out, ["7 16777216 false"]);
    let result = script(
        r"let a = new Uint8Array(1 << 24), kept = [];
          for (let i = 0; i < 8; ++i) kept.push(a.slice());
          kept.length",
    )
    .execute_value(10_000_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
    // Many views over one buffer cost only their objects.
    let out = lines(
        r"let a = new Uint8Array(1 << 24), last;
          for (let i = 0; i < 5000; ++i) last = a.subarray(i, i + 8);
          print(last.byteOffset, last.length, last.buffer === a.buffer);",
    );
    assert_eq!(out, ["4999 8 true"]);
}

const SHADOWS: [&str; 6] = [
    "let a = new Uint8Array(4); a.set = 1; try { a.set([1]) } catch (e) { print(e) }",
    "let a = new Uint8Array(4); a.fill = function () { return 5 }; print(a.fill(1))",
    "let a = new Uint8Array(4); a.subarray = function () { return 5 }; print(a.subarray(1))",
    "let a = new Uint8Array(4); a.slice = function () { return 5 }; print(a.slice())",
    "let a = new Uint8Array(4); a.copyWithin = function () { return 5 }; print(a.copyWithin(1))",
    "let o = {subarray: function () { return 7 }}; print(o.subarray(0))",
];

#[test]
fn typed_methods_respect_overrides() {
    let expected = [
        "TypeError: a.set is not a function. (In 'a.set([1])', 'a.set' is 1)",
        "5",
        "5",
        "5",
        "5",
        "7",
    ];
    for (program, answer) in SHADOWS.into_iter().zip(expected) {
        assert_eq!(lines(program), [answer]);
    }
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 11] = [
    "print(typeof new Uint8Array(2).subarray)",
    "print(typeof new Uint8Array(2).set)",
    "print(typeof new Uint8Array(2).fill)",
    "print(new Uint8Array([1, 2]).at({valueOf: function () { return 1 }}))",
    "print(new Uint8Array(4).fill({valueOf: function () { return 7 }}) + '')",
    "print(new Uint8Array(4).fill(1, {valueOf: function () { return 1 }}) + '')",
    "new Uint8Array(4).set([{valueOf: function () { return 7 }}]); print('set')",
    "new Uint8Array(4).set([1], {valueOf: function () { return 1 }}); print('set')",
    "print(new Uint8Array(4).slice({valueOf: function () { return 1 }}).length)",
    "print(new Uint8Array(4).subarray(0, {valueOf: function () { return 1 }}).length)",
    "print(new Uint8Array(4).copyWithin({valueOf: function () { return 1 }}) + '')",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        assert!(refused(source), "{source}");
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
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).arg(file);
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
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_typed_methods_vm_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file);
    let actual = run_program(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &file);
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
    for program in SHADOWS {
        compare_with_native(program);
    }
    for (program, expected) in [
        (SOURCES, &SOURCES_OUT[..]),
        (ALIASING, &ALIASING_OUT[..]),
        (RANGES, &RANGES_OUT[..]),
        (RESIZING, &RESIZING_OUT[..]),
        (DISPATCH, &DISPATCH_OUT[..]),
    ] {
        let output = compare_with_native(program);
        assert_eq!(output.lines().collect::<Vec<_>>(), expected, "{program}");
    }
}

/// The storage limits are this engine's own; natively the program the limit stops just runs.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_the_programs_the_limits_stop() {
    let (native, library) = live_binaries();
    let file = program_file(
        r"let a = new Uint8Array(1 << 24), kept = [];
          for (let i = 0; i < 8; ++i) kept.push(a.slice());
          print(kept.length);",
    );
    let output = run_program(&native, Some(&library), &file);
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(output, "8\n");
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for source in REFUSED {
        let file = program_file(source);
        let output = run_program(&native, Some(&library), &file);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{source}");
    }
}
