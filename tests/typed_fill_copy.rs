// SPDX-License-Identifier: BSD-3-Clause
//! `fill` and `copyWithin` of the typed arrays, of both Number and BigInt views. They validate
//! the view first and then convert their arguments in the order JavaScriptCore does (the value
//! of `fill`, then the start, then the end), so an error of an earlier argument wins, an empty
//! array still converts its value, and a view that no longer fits its resizable buffer throws
//! before anything is converted. `fill` stores the conversion of the value to the element type:
//! it wraps, rounds a float to its width and a clamped array to its range, and gives a BigInt
//! view a `TypeError` for a Number. `copyWithin` moves bytes as `memmove` does, so overlapping
//! ranges, NaN bits and `-0` survive, and views of any type over a buffer see the writes of the
//! others. All of it is compared with the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_fill_copy -- --include-ignored
//! ```
//!
//! Not covered: the sign and payload of a NaN that a script computes (`0 / 0`, `-NaN`). The
//! native shell keeps them when it stores them in a float array, and this engine's numbers
//! hold one NaN, so the bits of such a NaN read back differently through another view. A NaN
//! that is written as `NaN` reads back the same. Also not covered: a detached buffer, which
//! a script can only make with `transfer`.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_fill_copy/corpus.js");
const GOLDEN: &str = include_str!("typed_fill_copy/corpus.golden");

const ORDER: &str = r#"// fill and copyWithin check the view first, then convert their arguments in order. An error
// of an earlier argument wins, and an empty array still converts its value.
function show(value) { return value + "" }
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var bytes = new Uint8Array(3);
attempt(function () { return bytes.fill(1n, Symbol()) });
attempt(function () { return bytes.fill(1, Symbol(), 1n) });
attempt(function () { return bytes.fill(1, 0, 1n) });
attempt(function () { return bytes.fill(Symbol(), 1n) });
attempt(function () { return new Uint8Array(0).fill(1n) });
attempt(function () { return new Uint8Array(0).fill(1, 1n) });
var big = new BigInt64Array(3);
attempt(function () { return big.fill(1, Symbol()) });
attempt(function () { return big.fill("x", 1n) });
attempt(function () { return big.fill(1n, 1n) });
attempt(function () { return new BigInt64Array(0).fill(1) });
attempt(function () { return bytes.copyWithin(Symbol(), 1n) });
attempt(function () { return bytes.copyWithin(1n, Symbol()) });
attempt(function () { return bytes.copyWithin(0, 1, 1n) });
attempt(function () { return new BigInt64Array(0).copyWithin(0, 1n) });
// The view is validated before anything is converted.
var buffer = new ArrayBuffer(16, { maxByteLength: 32 });
var window = new BigUint64Array(buffer, 8, 1);
buffer.resize(8);
attempt(function () { return window.fill(1, Symbol()) });
attempt(function () { return window.fill(Symbol()) });
attempt(function () { return window.copyWithin(Symbol(), 1n) });
buffer.resize(16);
attempt(function () { return window.fill(7n) });
// A start or an end that is missing, undefined or null is not the same thing.
var six = new Int8Array(6);
print(show(six.fill(1, undefined, undefined)), show(six.fill(2, null, null)), show(six.fill(3, 4, null)), show(six.fill(4, 1, undefined)));
print(new Int8Array([1, 2, 3, 4]).copyWithin(1, undefined, undefined), new Int8Array([1, 2, 3, 4]).copyWithin(null, 2, null), new Int8Array([1, 2, 3, 4]).copyWithin(0, 2, undefined));
// What fill stores is the conversion of the value to the element type.
var wrap = new Int8Array(3);
print(show(wrap.fill(128)), show(wrap.fill(-129)), show(wrap.fill("0x10")), show(wrap.fill(" 7 ")), show(wrap.fill("abc")), show(wrap.fill(true)), show(wrap.fill(null)), show(wrap.fill(2 ** 32 + 5)));
print(new Uint8ClampedArray(6).fill(300, 0, 1).fill(-5, 1, 2).fill(0.5, 2, 3).fill(1.5, 3, 4).fill(2.5, 4, 5).fill(NaN, 5));
print(new Float32Array(1).fill(0.1)[0] === 0.1, new Float32Array(1).fill(0.1)[0] === Math.fround(0.1), Object.is(new Float32Array(1).fill(-0)[0], -0));
print(new Float16Array(2).fill(65520), new Float16Array(2).fill(65519), new Float16Array(1).fill(2 ** -25));
var unsigned = new BigUint64Array(2);
print(show(unsigned.fill(-1n)), show(unsigned.fill(2n ** 64n + 5n)), show(unsigned.fill("0x10")), show(unsigned.fill(true)), show(new BigInt64Array(2).fill(2n ** 63n)));"#;
const ORDER_OUT: [&str; 25] = [
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"7"#,
    r#"1,1,1,1,1,1 1,1,1,1,1,1 1,1,1,1,1,1 1,4,4,4,4,4"#,
    r#"1,1,2,3 1,2,3,4 3,4,3,4"#,
    r#"-128,-128,-128 127,127,127 16,16,16 7,7,7 0,0,0 1,1,1 0,0,0 5,5,5"#,
    r#"255,0,0,2,2,0"#,
    r#"false true true"#,
    r#"Infinity,Infinity 65504,65504 0"#,
    r#"18446744073709551615,18446744073709551615 5,5 16,16 1,1 -9223372036854775808,-9223372036854775808"#,
];

const OVERLAP: &str = r#"// copyWithin moves bytes as if through a temporary copy, whichever way the ranges overlap.
function show(value) { return value + "" }
var a = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
print(a.copyWithin(2, 0, 5));
print(a.copyWithin(0, 2, 7));
print(a.copyWithin(1, 0));
print(a.copyWithin(0, 1));
print(show(a.copyWithin(6, 0, 4)), show(a.copyWithin(-2, -8, -6)), show(a.copyWithin(3, 3)), show(a.copyWithin(0, 0, 0)));
print(show(a.copyWithin(5, 2, 1)), show(a.copyWithin(100, 0)), show(a.copyWithin(0, 100)), show(a.copyWithin(-100, 4, 6)));
// The count is the smaller of what the source has and what the target can take.
var b = new Int16Array([1, 2, 3, 4, 5, 6]);
print(show(b.copyWithin(4, 0)), show(b.copyWithin(0, 4)), show(b.copyWithin(3, 1, 5)), show(b.copyWithin(-1, 0, 100)));
print(show(b.copyWithin(1.9, 0.9, 2.9)), show(b.copyWithin("1", "3")), show(b.copyWithin(NaN, 4)), show(b.copyWithin(Infinity, 0)), show(b.copyWithin(0, -Infinity, Infinity)));
var big = new BigInt64Array([1n, 2n, 3n, 4n, 5n]);
print(show(big.copyWithin(1, 0, 3)), show(big.copyWithin(0, 2)), show(big.copyWithin(3, 0, 1)));
// The bytes move, so a NaN keeps its bits and -0 stays -0.
var buffer = new ArrayBuffer(24);
var f64 = new Float64Array(buffer);
var raw = new Uint32Array(buffer);
f64[0] = -0;
raw[2] = 0x12345678;
raw[3] = 0x7ff80001;
f64.copyWithin(2, 0, 2);
print(Object.is(f64[2], -0), raw[4].toString(16), raw[5].toString(16), Object.is(f64[1], f64[1]));
f64.copyWithin(0, 1, 3);
print(raw[0].toString(16), raw[1].toString(16), Object.is(f64[1], -0));
// fill and copyWithin return the array itself, also when they do nothing.
var same = new Int32Array(4);
print(same.fill(1) === same, same.fill(1, 4) === same, same.copyWithin(0, 0) === same, same.copyWithin(3, 0, 0) === same);"#;
const OVERLAP_OUT: [&str; 12] = [
    r#"1,2,1,2,3,4,5,8"#,
    r#"1,2,3,4,5,4,5,8"#,
    r#"1,1,2,3,4,5,4,5"#,
    r#"1,2,3,4,5,4,5,5"#,
    r#"1,2,3,4,5,4,1,2 1,2,3,4,5,4,1,2 1,2,3,4,5,4,1,2 1,2,3,4,5,4,1,2"#,
    r#"1,2,3,4,5,4,1,2 1,2,3,4,5,4,1,2 1,2,3,4,5,4,1,2 5,4,3,4,5,4,1,2"#,
    r#"1,2,3,4,1,2 1,2,3,4,1,2 1,2,3,2,3,4 1,2,3,2,3,1"#,
    r#"1,1,2,2,3,1 1,2,3,1,3,1 3,1,3,1,3,1 3,1,3,1,3,1 3,1,3,1,3,1"#,
    r#"1,1,2,3,5 2,3,5,3,5 2,3,5,2,5"#,
    r#"true 0 80000000 true"#,
    r#"12345678 7ff80001 true"#,
    r#"true true true true"#,
];

const ALIAS: &str = r#"// Views of any type over one buffer see each other's bytes, so a fill or a copy through one
// is a write of those bytes through all of them.
function show(value) { return value + "" }
var buffer = new ArrayBuffer(16);
var bytes = new Uint8Array(buffer);
var words = new Uint32Array(buffer);
var wide = new Float64Array(buffer);
var tail = new Int16Array(buffer, 8, 4);
words.fill(0x01020304, 1, 3);
print(show(bytes));
bytes.fill(0xff, 0, 4);
print(show(words), wide[0] === wide[0]);
tail.fill(-2, 1, 3);
print(show(bytes));
bytes.copyWithin(0, 8, 12);
print(show(words));
wide.fill(1);
print(bytes[6], bytes[7], bytes[14], bytes[15], words[1].toString(16));
words.copyWithin(2, 0, 2);
print(wide[1] === 1, wide[0] === 1);
// Windows share their parent's bytes.
var parent = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
var middle = parent.subarray(2, 6);
middle.copyWithin(0, 2);
print(show(parent));
middle.fill(9, 1, 3);
print(show(parent));
parent.subarray(1).subarray(1).copyWithin(1, 0, 2);
print(show(parent));
// A copy made by slice is not a window.
var copy = parent.slice(2);
copy.fill(0);
print(show(parent), show(copy));
// BigInt views of both signs see the same bits.
var signed = new BigInt64Array(buffer, 0, 2);
var unsigned = new BigUint64Array(buffer, 0, 2);
signed.fill(-1n, 1);
print(unsigned[1], signed[1], unsigned[0] === signed[0]);
unsigned.fill(2n ** 63n, 0, 1);
print(signed[0], bytes[7]);
signed.copyWithin(1, 0, 1);
print(unsigned[1], bytes[15]);"#;
const ALIAS_OUT: [&str; 13] = [
    r#"0,0,0,0,4,3,2,1,4,3,2,1,0,0,0,0"#,
    r#"4294967295,16909060,16909060,0 true"#,
    r#"255,255,255,255,4,3,2,1,4,3,254,255,254,255,0,0"#,
    r#"4294836996,16909060,4294836996,65534"#,
    r#"240 63 240 63 3ff00000"#,
    r#"true true"#,
    r#"1,2,5,6,5,6,7,8"#,
    r#"1,2,5,9,9,6,7,8"#,
    r#"1,2,5,5,9,6,7,8"#,
    r#"1,2,5,5,9,6,7,8 0,0,0,0,0,0"#,
    r#"18446744073709551615 -1 true"#,
    r#"-9223372036854775808 128"#,
    r#"9223372036854775808 128"#,
];

const CHANGED: &str = r#"// A view over a resizable buffer follows it. fill and copyWithin act on what is left, and a
// view that no longer fits throws, until the buffer is large enough again.
function show(value) { return value + "" }
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var buffer = new ArrayBuffer(8, { maxByteLength: 16 });
var tracking = new Uint8Array(buffer);
var fixed = new Uint8Array(buffer, 2, 4);
var part = tracking.subarray(5);
tracking.set([1, 2, 3, 4, 5, 6, 7, 8]);
buffer.resize(5);
print(tracking.length, part.length, show(tracking.fill(9, 3)), show(tracking.copyWithin(0, 3)));
attempt(function () { return fixed.length });
attempt(function () { return fixed.fill(1) });
attempt(function () { return fixed.fill(1, 0, 0) });
attempt(function () { return fixed.copyWithin(0, 1) });
attempt(function () { return fixed.copyWithin(0, 0, 0) });
attempt(function () { return part.fill(1) });
buffer.resize(12);
print(tracking.length, part.length, fixed.length, show(tracking));
print(show(fixed.fill(7, 1)), show(tracking), show(part.fill(5)), show(tracking));
print(show(tracking.copyWithin(8, 0)), show(tracking.copyWithin(0, 10)), show(tracking.copyWithin(11, 0)), show(tracking));
buffer.resize(0);
print(tracking.length, show(tracking.fill(1)), show(tracking.copyWithin(0, 0)));
attempt(function () { return fixed.fill(1) });
attempt(function () { return part.copyWithin(0, 0) });
buffer.resize(16);
print(show(tracking.fill(3, 14)), part.length, show(fixed.fill(2, 3)));
// The same with 8-byte elements, of either kind.
var wide = new ArrayBuffer(24, { maxByteLength: 40 });
var doubles = new Float64Array(wide);
var longs = new BigInt64Array(wide, 8, 2);
doubles.fill(1.5);
wide.resize(12);
print(doubles.length, show(doubles.fill(2.5, 1)));
attempt(function () { return longs.fill(1n) });
attempt(function () { return longs.copyWithin(0, 1) });
wide.resize(40);
print(doubles.length, longs.length, show(doubles.fill(0.5, 3)), show(longs.fill(1n, 1)), doubles[2], doubles[3]);"#;
const CHANGED_OUT: [&str; 18] = [
    r#"5 0 1,2,3,9,9 9,9,3,9,9"#,
    r#"0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#""#,
    r#"12 7 4 9,9,3,9,9,0,0,0,0,0,0,0"#,
    r#"3,7,7,7 9,9,3,7,7,7,0,0,0,0,0,0 5,5,5,5,5,5,5 9,9,3,7,7,5,5,5,5,5,5,5"#,
    r#"9,9,3,7,7,5,5,5,9,9,3,7 3,7,3,7,7,5,5,5,9,9,3,7 3,7,3,7,7,5,5,5,9,9,3,3 3,7,3,7,7,5,5,5,9,9,3,3"#,
    r#"0  "#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0,0,0,0,0,0,0,0,0,0,0,0,0,0,3,3 11 0,0,0,2"#,
    r#"1 1.5"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"5 2 1.5,0,0,0.5,0.5 0,1 5e-324 0.5"#,
];

/// The storage limits bound the work of one call: the largest buffers of 16 MiB are walked a few
/// times.
const LARGE: &str = r#"var big = new Uint8Array(1 << 24);
big.fill(7);
big.fill(1, 1 << 23);
big.copyWithin(0, 1 << 23);
print(big[0], big[(1 << 23) - 1], big[1 << 23], big[(1 << 24) - 1]);
big.copyWithin(1, 0);
print(big[0], big[1], big[(1 << 24) - 1]);
var doubles = new Float64Array(1 << 21);
doubles.fill(-0.5);
doubles.fill(NaN, 1 << 20);
doubles.copyWithin(0, 1 << 20, (1 << 20) + 4);
print(doubles[0], doubles[3], doubles[4], doubles[(1 << 21) - 1], Object.is(doubles[3], NaN));
var longs = new BigInt64Array(1 << 21);
longs.fill(-3n, 1 << 20);
longs.copyWithin(0, 1 << 20, (1 << 20) + 2);
print(longs[0], longs[1], longs[2], longs[(1 << 21) - 1]);"#;
const LARGE_OUT: [&str; 4] = [
    r#"1 1 1 1"#,
    r#"1 1 1"#,
    r#"NaN NaN -0.5 NaN true"#,
    r#"-3 -3 0 -3"#,
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(4_000_000_000, |args| {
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

/// Every element type, the error order of every argument, what each type stores for a grid of
/// values, ranges, overlapping copies, aliasing views and resizable buffers, as the native
/// shell answered them.
#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 1500, "{} lines", expected.len());
}

#[test]
fn arguments_convert_in_the_native_order() {
    assert_eq!(lines(ORDER), ORDER_OUT);
}

#[test]
fn overlapping_copies_move_bytes_like_memmove() {
    assert_eq!(lines(OVERLAP), OVERLAP_OUT);
}

#[test]
fn fills_and_copies_are_writes_through_every_view() {
    assert_eq!(lines(ALIAS), ALIAS_OUT);
}

#[test]
fn a_changed_buffer_changes_what_a_call_can_reach() {
    assert_eq!(lines(CHANGED), CHANGED_OUT);
}

#[test]
fn the_largest_buffers_are_filled_and_copied_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 9] = [
    // An object converts through its own methods, which are user code, as the value or as an
    // index.
    "print(new Uint8Array(2).fill({ valueOf() { return 7 } }) + '')",
    "print(new Float64Array(2).fill({ toString() { return '7' } }) + '')",
    "print(new Uint8Array(4).fill(1, { valueOf() { return 1 } }) + '')",
    "print(new Uint8Array(4).fill(1, 0, { valueOf() { return 1 } }) + '')",
    "print(new Uint8Array([1, 2, 3, 4]).copyWithin({ valueOf() { return 1 } }, 2) + '')",
    "print(new Uint8Array([1, 2, 3, 4]).copyWithin(0, 1, { valueOf() { return 3 } }) + '')",
    "print(new BigInt64Array(2).fill({ valueOf() { return 7n } }) + '')",
    // The methods are no values, so they cannot be called later or through the prototype.
    "var f = new Uint8Array(2).copyWithin; print(typeof f)",
    "print(Uint8Array.prototype.fill.call(new Uint8Array(2), 1) + '')",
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
        "jsc_rs_typed_fill_copy_{}_{number}.js",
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
        (ORDER, &ORDER_OUT[..]),
        (OVERLAP, &OVERLAP_OUT[..]),
        (ALIAS, &ALIAS_OUT[..]),
        (CHANGED, &CHANGED_OUT[..]),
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
