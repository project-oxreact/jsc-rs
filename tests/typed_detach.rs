// SPDX-License-Identifier: BSD-3-Clause
//! `ArrayBuffer.prototype.transfer` and `transferToFixedLength`, and the typed arrays and
//! `DataView`s over a buffer they detached. A transfer converts its length before it looks at
//! the receiver, moves the bytes into a new buffer (resizable with the same maximum, or fixed),
//! and detaches the old one for good: it reads as empty, `resize` and every constructor refuse
//! it, and a failed transfer detaches nothing. A view over a detached buffer reports a length
//! and offsets of 0, reads `undefined`, ignores writes, and throws a `TypeError` from every
//! method that validates it, such as `fill` and `copyWithin`, before an argument is converted.
//! Converting such a view to a string or a number throws as well. All of it is compared with
//! the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_detach -- --include-ignored
//! ```
//!
//! Not covered: a buffer of `WebAssembly.Memory`, which cannot be detached and is refused with
//! its own message but needs a module to make.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_detach/corpus.js");
const GOLDEN: &str = include_str!("typed_detach/corpus.golden");

const TRANSFER: &str = r#"// transfer moves the bytes to a new buffer and detaches the old one. A resizable buffer keeps
// its maximum, and transferToFixedLength drops it.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var source = new ArrayBuffer(4, { maxByteLength: 8 });
new Uint8Array(source).set([1, 2, 3, 4]);
var moved = source.transfer(6);
print(source.detached, source.byteLength, source.maxByteLength, source.resizable);
print(moved.detached, moved.byteLength, moved.maxByteLength, moved.resizable, new Uint8Array(moved));
var fixed = moved.transferToFixedLength(2);
print(moved.detached, fixed.byteLength, fixed.resizable, new Uint8Array(fixed));
// The length is converted before the receiver is checked, and a failure detaches nothing.
var kept = new ArrayBuffer(4, { maxByteLength: 8 });
attempt(function () { return kept.transfer(9).byteLength });
attempt(function () { return kept.transfer(-1).byteLength });
attempt(function () { return kept.transfer(Symbol()).byteLength });
attempt(function () { return kept.transfer(1n).byteLength });
print(kept.detached);
attempt(function () { return kept.transferToFixedLength(9).byteLength });
print(kept.detached);
attempt(function () { return source.transfer(Symbol()) });
attempt(function () { return source.transfer(1) });
attempt(function () { return source.transferToFixedLength() });
attempt(function () { return source.resize(1) });
attempt(function () { return new Uint8Array(source) });
attempt(function () { return new DataView(source) });
// A buffer can be moved again and again, and each hop frees the one before it.
var hop = new ArrayBuffer(1 << 20);
new Uint8Array(hop)[(1 << 20) - 1] = 7;
for (var i = 0; i < 40; ++i) hop = hop.transfer();
print(hop.byteLength, new Uint8Array(hop)[(1 << 20) - 1]);
// The new buffer is independent of the old views.
var buffer = new ArrayBuffer(4);
var old = new Uint8Array(buffer);
old.set([9, 8, 7, 6]);
var next = buffer.transfer();
var fresh = new Uint8Array(next);
fresh[0] = 1;
print(old.length, old[0], fresh.length, fresh[0], fresh[3], old.buffer === buffer, old.buffer === next);
old[1] = 5;
print(fresh[1], old[1]);"#;
const TRANSFER_OUT: [&str; 19] = [
    r#"true 0 0 true"#,
    r#"false 6 8 true 1,2,3,4,0,0"#,
    r#"true 2 false 1,2"#,
    r#"RangeError: ArrayBuffer transfer failed with new byte length 9"#,
    r#"RangeError: newLength cannot be negative"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"false"#,
    r#"9"#,
    r#"true"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Receiver is detached"#,
    r#"TypeError: Receiver is detached"#,
    r#"TypeError: Receiver is detached"#,
    r#"TypeError: Buffer is already detached"#,
    r#"TypeError: Buffer is already detached"#,
    r#"1048576 7"#,
    r#"0 undefined 4 1 6 true false"#,
    r#"8 undefined"#,
];

const VIEWS: &str = r#"// A view over a detached buffer reads as empty and refuses every method that validates it.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var b1 = new ArrayBuffer(8);
var bytes = new Uint8Array(b1);
var b2 = new ArrayBuffer(32);
var window = new Float64Array(b2, 8, 2);
var b3 = new ArrayBuffer(16);
var big = new BigInt64Array(b3);
b1.transfer();
b2.transfer();
b3.transfer();
print(bytes.length, bytes.byteLength, bytes.byteOffset, bytes[0], bytes[-1], 0 in bytes, bytes.buffer.detached);
bytes[0] = 5;
bytes[100] = 5;
print(bytes[0], bytes[100], bytes.hasOwnProperty(0), bytes.propertyIsEnumerable(0));
print(window.length, window.byteLength, window.byteOffset);
print(big.length, big.byteLength, big[0]);
attempt(function () { return bytes.fill(1) });
attempt(function () { return big.fill(1n) });
attempt(function () { return bytes.copyWithin(0, 1) });
attempt(function () { return big.copyWithin(0, 1) });
attempt(function () { return bytes.at(0) });
attempt(function () { return bytes.includes(0) });
attempt(function () { return bytes.indexOf(0) });
attempt(function () { return bytes.lastIndexOf(0) });
attempt(function () { return bytes.reverse() });
attempt(function () { return bytes.slice() });
attempt(function () { return bytes.subarray(0) });
attempt(function () { return bytes.set([1]) });
attempt(function () { return bytes.toString() });
attempt(function () { return "" + window });
attempt(function () { return [...big].length });
attempt(function () { return new Uint8Array(bytes) });
attempt(function () { return new BigInt64Array(bytes) });
attempt(function () { return new Float64Array(window).length });
attempt(function () { return new Uint8Array(1).set(bytes) });
attempt(function () { return Array.from(bytes) });
// The view is checked before any argument is converted, so the detach error wins.
attempt(function () { return bytes.fill(Symbol()) });
attempt(function () { return bytes.fill(1, Symbol()) });
attempt(function () { return big.fill(1, Symbol()) });
attempt(function () { return bytes.copyWithin(Symbol(), 1n) });
attempt(function () { return bytes.copyWithin(0, 1, Symbol()) });
attempt(function () { return bytes.at(Symbol()) });
attempt(function () { return bytes.indexOf(1, Symbol()) });
attempt(function () { return bytes.subarray(Symbol()) });
// A detached view cannot be a value to convert.
attempt(function () { return +bytes });
attempt(function () { return Math.abs(bytes) });
attempt(function () { return new Uint8Array(1).fill(bytes) });
attempt(function () { return "x".concat(bytes) });
attempt(function () { return [1, bytes].join() });
// An array only holds it, a comparison does not convert it.
print([bytes].length, [bytes].indexOf(bytes), [1].includes(bytes), bytes === bytes, bytes == null, typeof bytes);
// A DataView over the buffer is detached with it.
var buffer = new ArrayBuffer(16);
var data = new DataView(buffer, 2, 8);
buffer.transfer();
attempt(function () { return data.byteLength });
attempt(function () { return data.byteOffset });
attempt(function () { return data.getUint8(0) });
attempt(function () { return data.setUint8(0, 1) });
attempt(function () { return data.getFloat64(Symbol()) });"#;
const VIEWS_OUT: [&str; 43] = [
    r#"0 0 0 undefined undefined false true"#,
    r#"undefined undefined false false"#,
    r#"0 0 0"#,
    r#"0 0 undefined"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"1 0 false true false object"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
];

const GROW: &str = r#"// The views that follow a resizable buffer are detached with it, and a view of the buffer it was
// moved to starts fresh.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var buffer = new ArrayBuffer(8, { maxByteLength: 16 });
var tracking = new Int16Array(buffer);
var window = new Uint8Array(buffer, 2, 4);
var tail = new Uint8Array(buffer, 6);
var moved = buffer.transfer(4);
print(tracking.length, window.length, tail.length, tail.byteOffset);
var after = new Int16Array(moved);
print(after.length, moved.maxByteLength);
moved.resize(16);
print(after.length, after.fill(3).length, new Uint8Array(moved, 0, 8) + "");
attempt(function () { return tracking.fill(1) });
attempt(function () { return window.copyWithin(0, 1) });
attempt(function () { return tail.reverse() });
var fixed = moved.transferToFixedLength();
print(after.length, moved.detached, fixed.byteLength, fixed.resizable, new Uint8Array(fixed, 0, 4) + "");
attempt(function () { return after.fill(1) });"#;
const GROW_OUT: [&str; 8] = [
    r#"0 0 0 0"#,
    r#"2 16"#,
    r#"8 8 3,0,3,0,3,0,3,0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0 true 16 false 3,0,3,0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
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
    assert!(expected.len() > 2500, "{} lines", expected.len());
}

#[test]
fn a_transfer_moves_the_bytes_and_detaches_the_old_buffer() {
    assert_eq!(lines(TRANSFER), TRANSFER_OUT);
}

#[test]
fn views_over_a_detached_buffer_read_as_empty_and_refuse_their_methods() {
    assert_eq!(lines(VIEWS), VIEWS_OUT);
}

#[test]
fn a_growing_buffer_is_detached_with_the_views_that_follow_it() {
    assert_eq!(lines(GROW), GROW_OUT);
}

const DETACHED_KEY: &str = "var b = new ArrayBuffer(8); var a = new Uint8Array(b); b.transfer(); try { print(a in {}) } catch (e) { print(e.name) }";

#[test]
fn detached_key() {
    assert_eq!(lines(DETACHED_KEY), ["TypeError"]);
}

const DETACHED_ELEMENT: &str = r"
let view = new Uint8Array([5]);
print(new BigInt64Array([view])[0]);
view.buffer.transfer();
for (let C of [Uint8Array, BigInt64Array]) {
    try { new C([view]) } catch (e) { print(e.name + ': ' + e.message) }
}
view.valueOf = () => 7n;
print(new BigInt64Array([view])[0]);";
const DETACHED_ELEMENT_OUT: [&str; 4] = [
    "5",
    "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "7",
];

#[test]
fn detached_element_validates_during_conversion() {
    assert_eq!(lines(DETACHED_ELEMENT), DETACHED_ELEMENT_OUT);
}

const REFUSED: [&str; 2] = [
    // The methods are no values, so they cannot be read or applied to another receiver.
    "var f = new ArrayBuffer(8).transfer; print(typeof f)",
    "print(ArrayBuffer.prototype.transfer.call(new ArrayBuffer(8)).byteLength)",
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
        "jsc_rs_typed_detach_{}_{number}.js",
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
    assert_eq!(compare_with_native(DETACHED_KEY), "TypeError\n");
    for (program, expected) in [
        (DETACHED_ELEMENT, &DETACHED_ELEMENT_OUT[..]),
        (TRANSFER, &TRANSFER_OUT[..]),
        (VIEWS, &VIEWS_OUT[..]),
        (GROW, &GROW_OUT[..]),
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
