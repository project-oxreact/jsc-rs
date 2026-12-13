// SPDX-License-Identifier: BSD-3-Clause
//! `toReversed` and `with` of the typed arrays, Number and BigInt, in compiled scripts. Both copy
//! into a new view of the receiver's type over a buffer of its own that is never resizable.
//! `toReversed` validates the view and reverses the copy. `with` checks only that the view is
//! in bounds, converts the index and then the value (a Number for the numeric views, a BigInt
//! wrapped to 64 bits for the others), and only then requires the index to be a finite integer
//! inside the view, so a value that does not convert wins over an index that is out of range,
//! and an infinite index is "index should be integer" rather than "index is out of range". A
//! detached view or one a resize left out of bounds is refused before any argument is
//! converted. All of it is compared with the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test typed_copying -- --include-ignored
//! ```
//!
//! Not covered: an index or value that is an object, which converts through its own methods
//! (user code), the methods read as values, and `Object.prototype` replacements of these names.
//! They are refused.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_copying/corpus.js");
const GOLDEN: &str = include_str!("typed_copying/corpus.golden");

const REVERSED: &str = r#"// toReversed copies into a new view of the same type over a buffer of its own, which is
// never resizable, and leaves the receiver alone.
var a = new Int16Array([3, 1, 4, 1, 5]);
var r = a.toReversed();
print(r, a, r === a, r.buffer === a.buffer, r.length, r.byteLength, r.byteOffset, r.buffer.resizable);
r[0] = 9;
print(a[4], r[0], a.toReversed().toReversed());
print(new Uint8Array(0).toReversed().length, new BigInt64Array([1n, -2n, 3n]).toReversed(), new BigUint64Array([1n, 2n ** 64n - 1n]).toReversed());
print(new Float32Array([1.5, -0, 0.1]).toReversed(), Object.is(new Float64Array([1, -0]).toReversed()[0], -0));
// A view with an offset gives a result at offset 0 over exactly its length.
var whole = new Uint16Array(new ArrayBuffer(16));
whole.set([1, 2, 3, 4, 5, 6, 7, 8]);
var part = new Uint16Array(whole.buffer, 4, 3).toReversed();
print(part, part.byteOffset, part.buffer.byteLength, part.buffer === whole.buffer);
var tail = whole.subarray(5).toReversed();
print(tail, tail.byteOffset, tail.buffer.byteLength);
// A view that tracks a resizable buffer copies what it covers now.
var buffer = new ArrayBuffer(8, { maxByteLength: 16 });
var tracking = new Uint8Array(buffer);
tracking.set([1, 2, 3, 4, 5, 6, 7, 8]);
var first = tracking.toReversed();
print(first, first.buffer.resizable, first.buffer.maxByteLength);
buffer.resize(12);
print(tracking.toReversed());
buffer.resize(3);
print(tracking.toReversed(), first);
// Extra arguments are ignored, even ones that would not convert.
print(new Uint8Array([1, 2]).toReversed(1, Symbol(), 3n));"#;
const REVERSED_OUT: [&str; 10] = [
    r#"5,1,4,1,3 3,1,4,1,5 false false 5 10 0 false"#,
    r#"5 9 3,1,4,1,5"#,
    r#"0 3,-2,1 18446744073709551615,1"#,
    r#"0.10000000149011612,0,1.5 true"#,
    r#"5,4,3 0 6 false"#,
    r#"8,7,6 0 6"#,
    r#"8,7,6,5,4,3,2,1 false 8"#,
    r#"0,0,0,0,8,7,6,5,4,3,2,1"#,
    r#"3,2,1 8,7,6,5,4,3,2,1"#,
    r#"2,1"#,
];

const WITH: &str = r#"// with converts the index, then the value, and only then checks that the index is an integer
// inside the view, so an error in the value wins over an index that is out of range.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var a = new Uint8Array([3, 1, 4, 1, 5]);
var copy = a.with(1, 9);
print(copy, a, copy === a, copy.buffer === a.buffer, copy.length, copy.buffer.resizable);
print(a.with(-1, 7), a.with(-5, 7), a.with("2", "8"), a.with(1.9, 6), a.with(-1.5, 6), a.with(NaN, 2), a.with(undefined, 2), a.with(null, 3), a.with(true, 4), a.with(-0, 5), a.with(-0.5, 5));
print(a.with(), a.with(1), a.with(0, 300), a.with(0, -1), a.with(0, 1.9), a.with(0, "0x10"), a.with(0, null), a.with(0, undefined), a.with(0, true));
attempt(function () { return a.with(5, 1) });
attempt(function () { return a.with(-6, 1) });
attempt(function () { return a.with(Infinity, 1) });
attempt(function () { return a.with(-Infinity, 1) });
attempt(function () { return a.with(2 ** 53, 1) });
attempt(function () { return new Uint8Array(0).with(0, 1) });
attempt(function () { return a.with(Symbol(), 1) });
attempt(function () { return a.with(1n, 1) });
attempt(function () { return a.with(0, Symbol()) });
attempt(function () { return a.with(0, 1n) });
// Order: index conversion, value conversion, index check.
attempt(function () { return a.with(Symbol(), Symbol()) });
attempt(function () { return a.with(1n, Symbol()) });
attempt(function () { return a.with(100, Symbol()) });
attempt(function () { return a.with(100, 1n) });
attempt(function () { return a.with(Infinity, 1n) });
attempt(function () { return a.with(Infinity, 1) });
attempt(function () { return new Uint8Array(0).with(Symbol(), 1) });
attempt(function () { return new Uint8Array(0).with(0, Symbol()) });
// What the element type stores.
print(new Uint8ClampedArray(3).with(0, 300), new Uint8ClampedArray(3).with(0, 2.5), new Int8Array(3).with(0, 200), new Float32Array(2).with(0, 0.1)[0] === Math.fround(0.1), new Float16Array(2).with(0, 65520), new Uint32Array(2).with(1, -1));
// BigInt views take BigInts, wrapped to 64 bits, and nothing else.
var big = new BigInt64Array([1n, 2n, 3n]);
var wide = new BigUint64Array([1n, 2n, 3n]);
print(big.with(0, 2n ** 63n), wide.with(0, -1n), big.with(-1, "5"), wide.with(1, " 0x10 "), big.with(1, true), big.with(1, 2n ** 64n + 7n));
attempt(function () { return big.with(0, 1) });
attempt(function () { return wide.with(0, 1.5) });
attempt(function () { return big.with(0, undefined) });
attempt(function () { return big.with(0, null) });
attempt(function () { return big.with(0) });
attempt(function () { return wide.with(0, "abc") });
attempt(function () { return wide.with(0, "1.5") });
attempt(function () { return big.with(3, 1n) });
attempt(function () { return big.with(3, 1) });
attempt(function () { return big.with(Infinity, 1n) });
attempt(function () { return big.with(0, Symbol()) });"#;
const WITH_OUT: [&str; 34] = [
    r#"3,9,4,1,5 3,1,4,1,5 false false 5 false"#,
    r#"3,1,4,1,7 7,1,4,1,5 3,1,8,1,5 3,6,4,1,5 3,1,4,1,6 2,1,4,1,5 2,1,4,1,5 3,1,4,1,5 3,4,4,1,5 5,1,4,1,5 5,1,4,1,5"#,
    r#"0,1,4,1,5 3,0,4,1,5 44,1,4,1,5 255,1,4,1,5 1,1,4,1,5 16,1,4,1,5 0,1,4,1,5 0,1,4,1,5 1,1,4,1,5"#,
    r#"RangeError: index is out of range"#,
    r#"RangeError: index is out of range"#,
    r#"RangeError: index should be integer"#,
    r#"RangeError: index should be integer"#,
    r#"RangeError: index is out of range"#,
    r#"RangeError: index is out of range"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"RangeError: index should be integer"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"255,0,0 2,0,0 -56,0,0 true Infinity,0 0,4294967295"#,
    r#"-9223372036854775808,2,3 18446744073709551615,2,3 1,2,5 1,16,3 1,1,3 1,7,3"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"RangeError: index is out of range"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"RangeError: index should be integer"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
];

const LIVE: &str = r#"// Both methods refuse a view over a detached buffer, or one that a resize left out of bounds,
// before any argument is converted. A copy is a plain view over a buffer of its own, and what
// the receiver's buffer later does does not reach it.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var buffer = new ArrayBuffer(16);
var view = new Uint8Array(buffer);
var big = new BigInt64Array(new ArrayBuffer(16));
view.set([1, 2, 3, 4]);
var kept = view.toReversed();
var moved = buffer.transfer();
attempt(function () { return view.toReversed() });
attempt(function () { return view.with(0, 1) });
attempt(function () { return view.with(Symbol(), Symbol()) });
attempt(function () { return view.toReversed(Symbol()) });
print(kept.slice(12), new Uint8Array(moved).toReversed().slice(12), view.length);
var resizable = new ArrayBuffer(16, { maxByteLength: 32 });
var window = new Uint16Array(resizable, 8, 4);
var more = new BigUint64Array(resizable, 8, 1);
resizable.resize(8);
attempt(function () { return window.toReversed() });
attempt(function () { return window.with(0, 1) });
attempt(function () { return window.with(Symbol(), Symbol()) });
attempt(function () { return more.toReversed() });
attempt(function () { return more.with(9, 1) });
resizable.resize(12);
attempt(function () { return window.toReversed() });
resizable.resize(16);
window.set([1, 2, 3, 4]);
print(window.toReversed(), window.with(3, 9), window.with(-1, 8), more.toReversed(), more.with(0, 5n));
resizable.resize(24);
print(window.toReversed(), more.with(0, 5n), window.length);
// The result does not follow the buffer of the receiver.
var grow = new ArrayBuffer(4, { maxByteLength: 8 });
var tracking = new Uint8Array(grow);
tracking.set([1, 2, 3, 4]);
var copy = tracking.toReversed();
var edited = tracking.with(0, 9);
grow.resize(8);
tracking[0] = 5;
print(copy, edited, tracking.length, copy.length, edited.length);"#;
const LIVE_OUT: [&str; 14] = [
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"4,3,2,1 4,3,2,1 0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"4,3,2,1 1,2,3,9 1,2,3,8 1125912791875585 5"#,
    r#"4,3,2,1 5 4"#,
    r#"4,3,2,1 9,2,3,4 8 4 4"#,
];

const LARGE: &str = r#"var a = new Uint16Array(1 << 12);
for (var i = 0; i < a.length; ++i) a[i] = i;
var r = a.toReversed();
var w = a.with(4095, 7);
print(r[0], r[4095], r.length, w[4095], w[0], a[4095]);
var f = new BigUint64Array(1 << 11).fill(3n);
print(f.toReversed().with(0, 5n)[0], f.with(2047, 6n)[2047], f[2047]);"#;
const LARGE_OUT: [&str; 2] = [r#"4095 0 4096 7 0 4095"#, r#"5 6 3"#];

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
    assert!(expected.len() > 3000, "{} lines", expected.len());
}

#[test]
fn to_reversed_copies_into_a_buffer_of_its_own() {
    assert_eq!(lines(REVERSED), REVERSED_OUT);
}

#[test]
fn with_converts_the_index_then_the_value_then_checks_the_range() {
    assert_eq!(lines(WITH), WITH_OUT);
}

#[test]
fn detached_and_out_of_bounds_views_are_refused_first() {
    assert_eq!(lines(LIVE), LIVE_OUT);
}

#[test]
fn large_views_are_copied_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
}

/// The copy loops are host steps, but reversing and copying a big view must still stop at the
/// instruction budget of the script that asks for it over and over.
#[test]
fn a_loop_of_copies_consumes_the_instruction_budget() {
    for body in ["a.toReversed()", "a.with(0, 1)"] {
        let source = format!("var a = new Uint8Array(16); for (;;) {body}");
        let result = script(&source).execute_value(10_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// Each copy reserves its buffer like any other. A copy that is dropped gives its reservation
/// back, so churning through far more than the limit works; a copy that does not fit is
/// refused before anything is converted past the index and the value.
#[test]
fn copies_reserve_storage_and_give_it_back() {
    let out = lines(
        r#"var big = new Uint8Array(1 << 22);
           for (var i = 0; i < 48; ++i) {
               big.with(i, 1);
               if (i % 8 == 0) big.toReversed();
           }
           print("churn ok");"#,
    );
    assert_eq!(out, ["churn ok"]);
    let full = "var keep = []; for (var i = 0; i < 8; ++i) keep.push(new Uint8Array(1 << 24));";
    for body in ["keep[0].toReversed()", "keep[0].with(0, 1)"] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // An index or a value that does not convert is reported before the copy is made.
    let out = lines(&format!(
        "{full} try {{ keep[0].with(Symbol(), 1) }} catch (e) {{ print(e.name) }}
         try {{ keep[0].with(0, 1n) }} catch (e) {{ print(e.name) }}
         try {{ keep[0].with(1 << 30, 1) }} catch (e) {{ print(e.name) }}"
    ));
    assert_eq!(out, ["TypeError", "TypeError", "RangeError"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 10] = [
    // An index or a value that is an object converts through its own methods.
    "print(new Uint8Array(3).with({ valueOf() { return 1 } }, 5) + '')",
    "print(new Uint8Array(3).with(1, { valueOf() { return 5 } }) + '')",
    "print(new BigInt64Array(3).with(1, { valueOf() { return 5n } }) + '')",
    "print(new BigInt64Array(3).with(1, []) + '')",
    // The methods are no values, and a replacement on Object.prototype is not on the chain.
    "print(typeof new Uint8Array(2).with)",
    "print(typeof new Uint8Array(2).toReversed)",
    "Object.prototype.toReversed = function () { return 'polluted' }; print(new Uint8Array([1, 2]).toReversed() + '')",
    "Object.prototype.with = function () { return 'polluted' }; print(new Uint8Array([1, 2]).with(0, 5) + '')",
    "print(Uint8Array.prototype.toReversed.call(new Uint8Array([1, 2])) + '')",
    "print(new Uint8Array([1, 2, 3]).toReversed().constructor === undefined)",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        assert!(refused(source), "{source}");
    }
}

/// A function the script gave the view itself is the callee, and the copy is not made.
#[test]
fn an_own_method_replaces_the_builtin() {
    let out = lines(
        "var a = new Uint8Array([1, 2]); a.with = function () { return 'own' }; print(a.with(0, 5));
         var b = new Uint8Array([1, 2]); b.constructor = 5; print(b.toReversed() + '', b.with(0, 9) + '');",
    );
    assert_eq!(out, ["own", "2,1 9,2"]);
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
        "jsc_rs_typed_copying_{}_{number}.js",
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
    for (program, expected) in [
        (REVERSED, &REVERSED_OUT[..]),
        (WITH, &WITH_OUT[..]),
        (LIVE, &LIVE_OUT[..]),
        (LARGE, &LARGE_OUT[..]),
    ] {
        let output = compare_with_native(program);
        assert_eq!(output.lines().collect::<Vec<_>>(), expected, "{program}");
    }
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
