// SPDX-License-Identifier: BSD-3-Clause
//! `at`, `includes`, `indexOf`, `lastIndexOf` and `reverse` of the numeric typed arrays, next
//! to the BigInt views that have them already. `includes` is SameValueZero and the other two
//! searches are strict equality, so only `includes` finds a NaN and every search finds a zero
//! of either sign. A search value is not converted: a Number is found only when it is exactly
//! the value of an element, which a string, a boolean, a BigInt or `1.5` in an integer array
//! never is. A negative index counts from the end, an index is clamped, an empty array answers
//! before it converts its arguments, and the methods follow offset views and resizable
//! buffers, where a view that no longer fits throws. `reverse` moves bytes, so a NaN keeps its
//! bits and `-0` stays `-0`. All of it is compared with the pinned native shell. The live tests
//! need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_numeric_search -- --include-ignored
//! ```

use jsc_rs::compiler::{Script, compile};
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_numeric_search/corpus.js");
const GOLDEN: &str = include_str!("typed_numeric_search/corpus.golden");

const EQUALITY: &str = r#"// includes is SameValueZero and indexOf and lastIndexOf are strict equality, so only includes
// finds a NaN. Both treat -0 and 0 as equal.
var f64 = new Float64Array([NaN, -0, 0, 1.5]);
print(f64.includes(NaN), f64.indexOf(NaN), f64.lastIndexOf(NaN));
print(f64.includes(0), f64.indexOf(-0), f64.lastIndexOf(-0), f64.indexOf(0, 2));
var ints = new Int8Array([0, 0, 0]);
print(ints.includes(NaN), ints.includes(-0), ints.indexOf(-0), ints.lastIndexOf(0));
// A search compares values without converting them: a Number is found only if it is exactly
// the value of an element, whatever the element type can hold.
var small = new Int8Array([-128, 127, 1]);
print(small.indexOf(1), small.indexOf(1.5), small.indexOf(129), small.indexOf(-129), small.indexOf(255));
print(small.indexOf("1"), small.indexOf(true), small.indexOf(null), small.indexOf(undefined), small.indexOf(1n));
var clamped = new Uint8ClampedArray([300, -5, 1.5, 2.5]);
print(clamped.indexOf(255), clamped.indexOf(0), clamped.indexOf(2), clamped.indexOf(1.5));
var wide = new Uint32Array([4294967295, -1]);
print(wide.indexOf(4294967295), wide.indexOf(-1), wide.lastIndexOf(4294967295), wide.indexOf(Infinity));
// A float32 keeps only what a float32 holds, so 0.1 is not in it, but its rounding is.
var f32 = new Float32Array([0.1, 16777217, 1e40]);
print(f32.includes(0.1), f32.includes(Math.fround(0.1)), f32.includes(16777216), f32.includes(16777217));
print(f32.indexOf(Infinity), f32.includes(1e40), f32.at(0) === 0.1);
var f16 = new Float16Array([65519, 65520, 2 ** -24, 2 ** -25]);
print(f16.indexOf(65504), f16.indexOf(65519), f16.indexOf(Infinity), f16.indexOf(2 ** -24), f16.indexOf(0));
// BigInt views and numeric views do not find each other's values.
var big = new BigInt64Array([1n]);
var num = new Uint8Array([1]);
print(big.includes(1), big.includes(1n), num.includes(1n), num.includes(1));
// The search value is optional; an omitted one is undefined, which is never an element.
print(f64.includes(), f64.indexOf(), new Uint8Array(2).includes(undefined));"#;
const EQUALITY_OUT: [&str; 12] = [
    r#"true -1 -1"#,
    r#"true 1 2 2"#,
    r#"false true 0 2"#,
    r#"2 -1 -1 -1 -1"#,
    r#"-1 -1 -1 -1 -1"#,
    r#"0 1 2 -1"#,
    r#"0 -1 1 -1"#,
    r#"false true true false"#,
    r#"2 false false"#,
    r#"0 -1 1 2 3"#,
    r#"false true false true"#,
    r#"false -1 false"#,
];

const OFFSETS: &str = r#"// fromIndex counts from the end when negative, clamps at both ends, and is converted only
// for an array that has elements.
var a = new Uint8Array([1, 2, 1, 2, 1]);
print(a.indexOf(1, 1), a.indexOf(1, -1), a.indexOf(1, -100), a.indexOf(1, 100), a.indexOf(1, -0));
print(a.includes(1, 5), a.includes(1, 4), a.includes(2, -2), a.includes(2, -1), a.includes(2, NaN));
print(a.lastIndexOf(1, 3), a.lastIndexOf(1, -2), a.lastIndexOf(1, -5), a.lastIndexOf(1, -6), a.lastIndexOf(1, 100));
// A missing fromIndex means the end; an undefined one means 0.
print(a.lastIndexOf(1), a.lastIndexOf(1, undefined), a.lastIndexOf(2, undefined));
print(a.indexOf(2, "1"), a.indexOf(2, "x"), a.indexOf(2, null), a.indexOf(2, true), a.indexOf(2, 1.9), a.indexOf(1, -1.9));
print(a.indexOf(1, Infinity), a.indexOf(1, -Infinity), a.lastIndexOf(1, -Infinity), a.lastIndexOf(1, Infinity));
// at counts from the end too, and past either end it is undefined.
print(a.at(0), a.at(-1), a.at(-5), a.at(5), a.at(-6), a.at(1.9), a.at(-1.5), a.at(NaN), a.at());
print(a.at("2"), a.at(true), a.at(null), a.at(Infinity), a.at(-Infinity), a.at(2 ** 53));
// An empty array answers before it converts its arguments, and at converts its argument.
var empty = new Float64Array(0);
print(empty.includes(0, 1n), empty.indexOf(0, Symbol()), empty.lastIndexOf(0, 1n), empty.at(0), empty.reverse() === empty);
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
attempt(function () { return empty.at(1n) });
attempt(function () { return a.indexOf(1, 1n) });
attempt(function () { return a.lastIndexOf(1, Symbol()) });
attempt(function () { return a.at(Symbol()) });
// A view at an offset sees only its own elements, whatever the buffer holds.
var buffer = new ArrayBuffer(16);
new Uint8Array(buffer).set([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
var shorts = new Uint16Array(buffer, 4, 3);
print(shorts.length, shorts.at(0), shorts.at(-1), shorts.indexOf(0x0302), shorts.indexOf(0x0605), shorts.includes(0x0e0d));
var tail = new Uint8Array(buffer).subarray(10).subarray(2);
print(tail.length, tail.indexOf(13), tail.indexOf(10), tail.lastIndexOf(16), tail.indexOf(13, -3), tail.at(-1));"#;
const OFFSETS_OUT: [&str; 15] = [
    r#"2 4 0 -1 0"#,
    r#"false true true false true"#,
    r#"2 2 0 -1 4"#,
    r#"4 0 -1"#,
    r#"1 1 1 1 1 4"#,
    r#"-1 0 -1 4"#,
    r#"1 1 1 undefined undefined 2 1 1 1"#,
    r#"1 2 1 undefined undefined undefined"#,
    r#"false -1 -1 undefined true"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"3 1541 2569 -1 0 false"#,
    r#"4 0 -1 3 -1 16"#,
];

const REVERSE: &str = r#"// reverse is in place, returns the array, and moves the bytes, so a NaN keeps its bits and
// -0 stays -0.
var bytes = new ArrayBuffer(16);
var f64 = new Float64Array(bytes);
var raw = new Uint8Array(bytes);
f64[0] = -0;
raw[8] = 1;
raw[15] = 0x7f;
raw[14] = 0xf8;
print(f64.reverse() === f64, Object.is(f64[1], -0), Object.is(f64[0], NaN), raw[0], raw[7], raw[6], raw[8]);
f64.reverse();
print(raw[8], raw[14], raw[15], Object.is(f64[0], -0));
var halves = new Uint32Array(2);
var singles = new Float32Array(halves.buffer);
halves[0] = 0x7fc00001;
halves[1] = 0x7fa00002;
singles.reverse();
print(halves[0].toString(16), halves[1].toString(16));
print(new Uint8Array(0).reverse().length, new Uint8Array([1]).reverse(), new Uint8Array([1, 2]).reverse());
print(new Int16Array([1, 2, 3]).reverse(), new Uint8ClampedArray([300, 2, 1]).reverse(), new Float16Array([0.5, 1.5]).reverse());
// It acts on the window of a view and on the buffer it shares.
var all = new Uint8Array([1, 2, 3, 4, 5, 6]);
all.subarray(1, 5).reverse();
print(all);
var pairs = new Uint16Array(all.buffer, 2, 2);
pairs.reverse();
print(all, pairs);
// at hands back the stored value, so -0 and NaN are exactly what was stored.
var zeros = new Float32Array([-0, 0, NaN]);
print(Object.is(zeros.at(0), -0), Object.is(zeros.at(1), 0), Object.is(zeros.at(-1), NaN), Object.is(zeros.at(0), 0));
print(zeros.indexOf(zeros.at(0)), zeros.lastIndexOf(zeros.at(0)), zeros.includes(zeros.at(-1)), zeros.indexOf(zeros.at(-1)));
print(typeof new Uint8Array(1).at(0), typeof new Uint8Array(1).at(1), typeof new Float64Array(1).at(0));"#;
const REVERSE_OUT: [&str; 10] = [
    r#"true true true 1 127 248 0"#,
    r#"1 248 127 true"#,
    r#"7fa00002 7fc00001"#,
    r#"0 1 2,1"#,
    r#"3,2,1 1,2,255 1.5,0.5"#,
    r#"1,5,4,3,2,6"#,
    r#"1,5,2,6,4,3 1538,772"#,
    r#"true true true false"#,
    r#"0 1 true -1"#,
    r#"number undefined number"#,
];

const RANGE: &str = r#"// A view over a resizable buffer follows it. A length-tracking view searches what is left, a
// view of fixed length throws once it no longer fits, and a shrunk window can grow back.
var buffer = new ArrayBuffer(8, { maxByteLength: 16 });
var tracking = new Uint8Array(buffer);
var fixed = new Uint8Array(buffer, 2, 4);
var tail = tracking.subarray(4);
tracking.set([1, 2, 3, 4, 5, 6, 7, 8]);
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
buffer.resize(5);
print(tracking.length, tracking.at(-1), tracking.indexOf(5), tracking.includes(6), tracking.lastIndexOf(1));
print(tail.length, tail.at(0), tail.indexOf(5), tail.includes(5), tail.at(1));
attempt(function () { return fixed.length });
attempt(function () { return fixed.at(0) });
attempt(function () { return fixed.includes(1) });
attempt(function () { return fixed.indexOf(1) });
attempt(function () { return fixed.lastIndexOf(1) });
attempt(function () { return fixed.reverse() });
buffer.resize(12);
print(tracking.length, tracking.at(-1), tracking.indexOf(0), tracking.lastIndexOf(0), tracking.includes(8));
print(fixed.length, fixed.at(0), fixed.indexOf(5), fixed.indexOf(6), fixed.reverse() === fixed);
print(tracking);
buffer.resize(0);
print(tracking.length, tracking.at(0), tracking.indexOf(0), tracking.includes(0), tracking.lastIndexOf(0));
attempt(function () { return tail.at(0) });
attempt(function () { return tail.reverse() });
buffer.resize(16);
print(tracking.length, tail.length, tail.at(0), tail.indexOf(0), tracking.reverse() === tracking);
// Floats see the same, with elements of 8 bytes.
var wide = new ArrayBuffer(24, { maxByteLength: 40 });
var doubles = new Float64Array(wide);
doubles.set([1.5, NaN, -0]);
wide.resize(12);
print(doubles.length, doubles.at(-1), doubles.includes(NaN), doubles.indexOf(1.5), doubles.lastIndexOf(-0));
wide.resize(40);
print(doubles.length, doubles.at(-1), doubles.indexOf(0), doubles.includes(NaN), doubles.reverse() === doubles);
print(Object.is(doubles.at(-1), 1.5), Object.is(doubles.at(2), NaN), Object.is(doubles.at(3), 0));"#;
const RANGE_OUT: [&str; 18] = [
    r#"5 5 4 false 0"#,
    r#"1 5 0 true undefined"#,
    r#"0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"12 0 5 11 false"#,
    r#"4 3 2 -1 true"#,
    r#"1,2,0,5,4,3,0,0,0,0,0,0"#,
    r#"0 undefined -1 false -1"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"16 12 0 0 true"#,
    r#"1 1.5 false 0 -1"#,
    r#"5 0 1 false true"#,
    r#"true false true"#,
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000_000, |args| {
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

/// Every element type, a grid of search values and of `fromIndex`, `at`, `reverse`, offset
/// views and resizable buffers, as the native shell answered them.
#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 900, "{} lines", expected.len());
}

#[test]
fn searches_tell_strict_equality_from_same_value_zero() {
    assert_eq!(lines(EQUALITY), EQUALITY_OUT);
}

#[test]
fn offsets_clamp_count_from_the_end_and_convert_late() {
    assert_eq!(lines(OFFSETS), OFFSETS_OUT);
}

#[test]
fn reverse_moves_bytes_and_at_returns_what_was_stored() {
    assert_eq!(lines(REVERSE), REVERSE_OUT);
}

#[test]
fn the_methods_follow_resizable_buffers() {
    assert_eq!(lines(RANGE), RANGE_OUT);
}

/// The storage limits bound the scan of an array: the largest of 16 MiB is walked once.
const LARGE: &str = r"var big = new Uint8Array(1 << 24);
big[0] = 1;
big[big.length - 1] = 2;
print(big.indexOf(2), big.lastIndexOf(1), big.includes(3), big.at(-1));
big.reverse();
print(big[0], big[big.length - 1], big.indexOf(1), big.at(0));
var doubles = new Float64Array(1 << 21);
doubles[doubles.length - 1] = NaN;
print(doubles.includes(NaN), doubles.indexOf(NaN), doubles.lastIndexOf(0), doubles.reverse() === doubles, Object.is(doubles.at(0), NaN));";
const LARGE_OUT: [&str; 3] = [
    "16777215 0 false 2",
    "2 1 16777215 2",
    "true -1 2097150 true true",
];

#[test]
fn the_largest_arrays_are_searched_and_reversed_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
}

const INHERITED: [(&str, &str); 6] = [
    (
        "print(new Uint8Array([1, 2]).indexOf(2, { toString() { return '1' } }))",
        "1",
    ),
    (
        "print(new Uint8Array([1, 2]).at({ valueOf() { return 1 } }))",
        "2",
    ),
    (
        "print(new Int16Array([1, 2]).lastIndexOf(1, { valueOf() { return 1 } }))",
        "0",
    ),
    ("var f = new Uint8Array(2).at; print(typeof f)", "function"),
    (
        "print(Uint8Array.prototype.indexOf.call(new Uint8Array([1, 2]), 2))",
        "1",
    ),
    (
        "print(Object.getPrototypeOf(new Uint8Array(1)).reverse === undefined)",
        "false",
    ),
];

#[test]
fn inherited_typed_methods() {
    for (source, expected) in INHERITED {
        assert_eq!(lines(source).join("\n"), expected, "{source}");
    }
}

const OBJECT_OFFSETS: &str = r#"function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('at-valueof', function () { var a = new Uint8Array([10, 20, 30]); return a.at({ valueOf: function () { return 1; } }); });
show('at-tostring', function () { var a = new Uint8Array([10, 20, 30]); return a.at({ toString: function () { return '-1'; } }); });
show('at-symbol', function () { var a = new Uint8Array([10, 20, 30]); return a.at({ [Symbol.toPrimitive]: function (h) { return h === 'number' ? 2 : 0; } }); });
show('at-shrink', function () { var b = new ArrayBuffer(4, {maxByteLength: 8}); var a = new Uint8Array(b); a[0] = 1; a[1] = 2; var f = { valueOf: function () { b.resize(0); return 1; } }; return [a.at(f), a.length].join(','); });
show('at-detach', function () { var b = new ArrayBuffer(4); var a = new Uint8Array(b); a[0] = 1; var f = { valueOf: function () { b.transfer(); return 1; } }; return a.at(f); });
show('at-throw', function () { var a = new Uint8Array([1, 2]); return a.at({ valueOf: function () { throw new RangeError('a'); } }); });
show('last-valueof', function () { var a = new Uint16Array([1, 2, 1]); return a.lastIndexOf(1, { valueOf: function () { return 1; } }); });
show('last-tostring', function () { var a = new Uint16Array([1, 2, 1]); return a.lastIndexOf(1, { toString: function () { return '2'; } }); });
show('last-symbol', function () { var a = new Uint16Array([1, 2, 1]); return a.lastIndexOf(1, { [Symbol.toPrimitive]: function (h) { return h === 'number' ? 0 : 2; } }); });
show('last-shrink-zero', function () { var b = new ArrayBuffer(6, {maxByteLength: 12}); var a = new Uint16Array(b); a[0] = 1; a[1] = 2; a[2] = 3; var f = { valueOf: function () { b.resize(0); return 2; } }; return [a.lastIndexOf(3, f), a.length].join(','); });
show('last-shrink-value', function () { var b = new ArrayBuffer(6, {maxByteLength: 12}); var a = new Uint16Array(b); a[0] = 1; a[1] = 2; a[2] = 3; var f = { valueOf: function () { b.resize(4); return 2; } }; return [a.lastIndexOf(2, f), a.lastIndexOf(3, f)].join(','); });
show('last-detach', function () { var b = new ArrayBuffer(6); var a = new Uint16Array(b); a[0] = 1; a[1] = 2; var f = { valueOf: function () { b.transfer(); return 1; } }; return a.lastIndexOf(2, f); });
show('last-throw', function () { var a = new Uint16Array([1, 2]); return a.lastIndexOf(1, { valueOf: function () { throw new RangeError('l'); } }); });
show('last-empty', function () { var log = []; var a = new Uint16Array(0); var r = a.lastIndexOf(1, { valueOf: function () { log.push('v'); return 1; } }); return [r, log.join(',')].join('|'); });
show('at-empty', function () { var log = []; var a = new Uint16Array(0); var r = a.at({ valueOf: function () { log.push('v'); return 1; } }); return [r, log.join(',')].join('|'); });
show('detached-before-at', function () { var b = new ArrayBuffer(4); var a = new Uint8Array(b); b.transfer(); return a.at({ valueOf: function () { return 0; } }); });
show('detached-before-last', function () { var b = new ArrayBuffer(4); var a = new Uint8Array(b); b.transfer(); return a.lastIndexOf(1, { valueOf: function () { return 0; } }); });
show('indexof-object', function () { var a = new Uint8Array([1, 2, 3]); return a.indexOf(2, { valueOf: function () { return 1; } }); });
show('includes-object', function () { var a = new Uint8Array([1, 2, 3]); return a.includes(3, { valueOf: function () { return 2; } }); });"#;

const OBJECT_OFFSETS_OUT: [&str; 19] = [
    "at-valueof:20",
    "at-tostring:30",
    "at-symbol:30",
    "at-shrink:,0",
    "at-detach:undefined",
    "at-throw:RangeError|a",
    "last-valueof:0",
    "last-tostring:2",
    "last-symbol:0",
    "last-shrink-zero:-1,0",
    "last-shrink-value:1,-1",
    "last-detach:-1",
    "last-throw:RangeError|l",
    "last-empty:-1|",
    "at-empty:|v",
    "detached-before-at:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "detached-before-last:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "indexof-object:1",
    "includes-object:true",
];

#[test]
fn object_offsets_convert_and_observe_detachment() {
    assert_eq!(lines(OBJECT_OFFSETS), OBJECT_OFFSETS_OUT);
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
        "jsc_rs_typed_numeric_search_{}_{number}.js",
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
    for (source, expected) in INHERITED {
        assert_eq!(compare_with_native(source).trim_end(), expected, "{source}");
    }
    for (program, expected) in [
        (EQUALITY, &EQUALITY_OUT[..]),
        (OFFSETS, &OFFSETS_OUT[..]),
        (REVERSE, &REVERSE_OUT[..]),
        (RANGE, &RANGE_OUT[..]),
        (LARGE, &LARGE_OUT[..]),
        (OBJECT_OFFSETS, &OBJECT_OFFSETS_OUT[..]),
    ] {
        let output = compare_with_native(program);
        assert_eq!(output.lines().collect::<Vec<_>>(), expected, "{program}");
    }
}
