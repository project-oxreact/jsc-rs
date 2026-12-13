// SPDX-License-Identifier: BSD-3-Clause
//! `DataView` in compiled scripts: real views over shared buffers with offsets, bounds,
//! endianness, numeric accessors and resizable-buffer tracking, on the traced heap. The live
//! tests compare the real shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test dataview_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("dataview_vm/corpus.js");
const GOLDEN: &str = include_str!("dataview_vm/corpus.golden");

const BYTE_ORDER: &str = r#"let b = new ArrayBuffer(8);
let d = new DataView(b);
d.setUint32(0, 0x01020304);
d.setUint16(4, 0x0506, true);
d.setInt8(6, -2);
d.setUint8(7, 255);
print(new Uint8Array(b));
print(d.getUint32(0), d.getUint32(0, true), d.getUint16(0), d.getUint16(0, true), d.getInt16(4), d.getInt16(4, true));
print(d.getInt8(6), d.getUint8(6), d.getInt8(7), d.getUint8(7));
print(d.getUint32(4), d.getInt32(4), d.getInt32(4, true), d.getUint32(4, true));
d.setFloat64(0, 1.5);
print(new Uint8Array(b), d.getFloat64(0), d.getFloat64(0, true));
d.setFloat32(0, -2.5, true);
print(new Uint8Array(b), d.getFloat32(0, true), d.getFloat32(0));
d.setFloat16(6, 1.0009765625);
print(d.getFloat16(6), d.getUint16(6), d.getUint16(6, true));"#;

const SHARED: &str = r#"let b = new ArrayBuffer(16);
let d = new DataView(b, 4, 8), e = new DataView(b, 8);
let u = new Uint8Array(b), w = new Uint32Array(b);
d.setUint8(0, 200); e.setUint8(0, 7); w[3] = 0x01020304; u[11] = 9;
print(u, w);
print(d.getUint8(0), d.getUint8(4), e.getUint8(0), e.getUint8(3), d.getUint32(4, true), e.getUint32(0, true));
print(d.buffer === b, e.buffer === b, d.buffer === e.buffer, d.byteOffset, d.byteLength, e.byteOffset, e.byteLength);
print(ArrayBuffer.isView(d), ArrayBuffer.isView(b), typeof d, String(d), d + '', d == '[object DataView]');
print(new DataView(new Uint8Array(b, 4).buffer, 1, 2).byteOffset);"#;

const CONVERSIONS: &str = r#"let d = new DataView(new ArrayBuffer(16));
d.setInt8(0, 128); d.setInt8(1, -129); d.setInt8(2, 255.9); d.setInt8(3, '7');
print(d.getInt8(0), d.getInt8(1), d.getInt8(2), d.getInt8(3));
d.setUint8(0, -1); d.setUint8(1, 256.5); d.setUint8(2, NaN); d.setUint8(3, Infinity);
print(d.getUint8(0), d.getUint8(1), d.getUint8(2), d.getUint8(3));
d.setInt16(0, 65535); d.setUint16(2, -1); d.setInt32(4, 2147483648); d.setUint32(8, -1);
print(d.getInt16(0), d.getUint16(2), d.getInt32(4), d.getUint32(8));
d.setFloat32(0, 16777217); d.setFloat32(4, 1e40); d.setFloat64(8, 0.1);
print(d.getFloat32(0), d.getFloat32(4), d.getFloat64(8));
d.setFloat16(0, 65520); d.setFloat16(2, 0.1); d.setFloat16(4, 6e-8); d.setFloat16(6, -0);
print(d.getFloat16(0), d.getFloat16(2), d.getFloat16(4), 1 / d.getFloat16(6));
d.setUint8(0, null); d.setUint8(1, undefined); d.setUint8(2, true); d.setUint8(3, [5]); d.setUint8(4, ' 6 '); d.setUint8(5, 'x');
print(d.getUint8(0), d.getUint8(1), d.getUint8(2), d.getUint8(3), d.getUint8(4), d.getUint8(5));
print(d.setInt8(0, 1), d.setFloat64(0, 1, true));"#;

const OFFSETS: &str = r#"let d = new DataView(new ArrayBuffer(8));
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(function () { return d.getUint8() });
attempt(function () { return d.getUint8(1.9) });
attempt(function () { return d.getUint8('2') });
attempt(function () { return d.getUint8(-0.5) });
attempt(function () { return d.getUint8(NaN) });
attempt(function () { return d.getUint8(-1) });
attempt(function () { return d.getUint8(2 ** 53) });
attempt(function () { return d.getUint8(7) });
attempt(function () { return d.getUint8(8) });
attempt(function () { return d.getUint32(5) });
attempt(function () { return d.getUint32(4) });
attempt(function () { return d.setUint32(5, 1) });
attempt(function () { return d.setFloat64(1, 1) });
attempt(function () { return d.setFloat64(0, 1) });
attempt(function () { return d.setUint8(-1, 1) });
attempt(function () { return d.setUint8(2 ** 53, 1) });"#;

const CONSTRUCTOR: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let b = new ArrayBuffer(8);
attempt(function () { return new DataView });
attempt(function () { return new DataView(1) });
attempt(function () { return new DataView(new Uint8Array(4)) });
attempt(function () { return DataView(b) });
attempt(function () { return new DataView(b, 9) });
attempt(function () { return new DataView(b, -1) });
attempt(function () { return new DataView(b, 2, -1) });
attempt(function () { return new DataView(b, 2, 7) });
attempt(function () { return new DataView(b, 9, -1) });
attempt(function () { return new DataView(b, 9, 100) });
attempt(function () { return new DataView(b, 8).byteLength });
attempt(function () { return new DataView(b, 8, 0).byteLength });
attempt(function () { return new DataView(b, 2, undefined).byteLength });
attempt(function () { return new DataView(b, 1.9, '3').byteLength });
attempt(function () { return new DataView(b, 0, 9) });
attempt(function () { return new DataView(b, 2 ** 53) });"#;

const RESIZABLE: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let r = new ArrayBuffer(8, {maxByteLength: 32});
let auto = new DataView(r), tail = new DataView(r, 4), fixed = new DataView(r, 2, 4);
print(auto.byteLength, tail.byteLength, fixed.byteLength);
r.resize(32);
print(auto.byteLength, tail.byteLength, fixed.byteLength);
auto.setUint8(31, 5);
print(tail.getUint8(27), fixed.byteOffset);
r.resize(5);
print(auto.byteLength, tail.byteLength, tail.byteOffset);
attempt(function () { return fixed.byteLength });
attempt(function () { return fixed.byteOffset });
attempt(function () { return fixed.getUint8(0) });
attempt(function () { return fixed.setUint8(0, 1) });
attempt(function () { return fixed.buffer === r });
r.resize(3);
attempt(function () { return tail.byteLength });
attempt(function () { return tail.getUint8(0) });
print(auto.byteLength, String(tail), ArrayBuffer.isView(tail));
r.resize(8);
print(fixed.byteLength, fixed.byteOffset, fixed.getUint8(0), tail.byteLength);"#;

const PROPERTIES: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let d = new DataView(new ArrayBuffer(4));
d.tag = 'x'; d[0] = 7; d.length = 3;
print(d.tag, d[0], d.length, d[1], 'tag' in d, 0 in d, 1 in d, 'length' in d);
print('byteLength' in d, 'byteOffset' in d, 'buffer' in d, 'getInt8' in d, 'setFloat64' in d, 'getBigInt64' in d, 'constructor' in d, 'foo' in d, 'BYTES_PER_ELEMENT' in d);
print(delete d.tag, 'tag' in d, delete d.byteLength, delete d[0], d.byteLength);
d.byteLength = 9; d.byteOffset = 9; d.buffer = 9;
print(d.byteLength, d.byteOffset, d.buffer.byteLength);
function setLength() { 'use strict'; d.byteLength = 1 }
function setOffset() { 'use strict'; d.byteOffset = 1 }
function setBuffer() { 'use strict'; d.buffer = 1 }
function setOther() { 'use strict'; d.other = 1; d[5] = 2; return d.other + d[5] }
attempt(setLength); attempt(setOffset); attempt(setBuffer); attempt(setOther);"#;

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

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 1000, "{} lines", expected.len());
}

#[test]
fn get_and_set_use_the_byte_order_asked_for() {
    assert_eq!(
        lines(BYTE_ORDER),
        [
            "1,2,3,4,6,5,254,255",
            "16909060 67305985 258 513 1541 1286",
            "-2 254 -1 255",
            "101056255 101056255 -129786 4294837510",
            "63,248,0,0,0,0,0,0 1.5 3.13984e-319",
            "0,0,32,192,0,0,0,0 -2.5 1.1748486324899266e-41",
            "1.0009765625 15361 316",
        ]
    );
}

#[test]
fn views_share_one_buffer_with_typed_arrays_and_each_other() {
    assert_eq!(
        lines(SHARED),
        [
            "0,0,0,0,200,0,0,0,7,0,0,9,4,3,2,1 0,200,150994951,16909060",
            "200 7 7 9 150994951 150994951",
            "true true true 4 8 8 8",
            "true false object [object DataView] [object DataView] true",
            "1",
        ]
    );
}

#[test]
fn values_convert_as_the_accessor_type_requires() {
    assert_eq!(
        lines(CONVERSIONS),
        [
            "-128 127 -1 7",
            "255 0 0 0",
            "-1 65535 -2147483648 4294967295",
            "16777216 Infinity 0.1",
            "Infinity 0.0999755859375 5.960464477539063e-8 -Infinity",
            "0 0 1 5 6 0",
            "undefined undefined",
        ]
    );
}

#[test]
fn offsets_are_converted_and_bounds_checked() {
    assert_eq!(
        lines(OFFSETS),
        [
            "0",
            "0",
            "0",
            "0",
            "0",
            "RangeError: byteOffset cannot be negative",
            "RangeError: byteOffset larger than (2 ** 53) - 1",
            "0",
            "RangeError: Out of bounds access",
            "RangeError: Out of bounds access",
            "0",
            "RangeError: Out of bounds access",
            "RangeError: Out of bounds access",
            "undefined",
            "RangeError: byteOffset cannot be negative",
            "RangeError: byteOffset larger than (2 ** 53) - 1",
        ]
    );
}

#[test]
fn the_constructor_checks_its_arguments_in_native_order() {
    assert_eq!(
        lines(CONSTRUCTOR),
        [
            "TypeError: DataView constructor requires at least one argument.",
            "TypeError: Expected ArrayBuffer for the first argument.",
            "TypeError: Expected ArrayBuffer for the first argument.",
            "TypeError: calling DataView constructor without new is invalid",
            "RangeError: byteOffset exceeds source ArrayBuffer byteLength",
            "RangeError: byteOffset cannot be negative",
            "RangeError: byteLength cannot be negative",
            "RangeError: Length out of range of buffer",
            "RangeError: byteOffset exceeds source ArrayBuffer byteLength",
            "RangeError: byteOffset exceeds source ArrayBuffer byteLength",
            "0",
            "0",
            "6",
            "3",
            "RangeError: Length out of range of buffer",
            "RangeError: byteOffset larger than (2 ** 53) - 1",
        ]
    );
}

#[test]
fn views_follow_a_resizable_buffer() {
    assert_eq!(
        lines(RESIZABLE),
        [
            "8 4 4",
            "32 28 4",
            "5 2",
            "5 1 4",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "true",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "3 [object DataView] true",
            "4 2 0 4",
        ]
    );
}

#[test]
fn properties_follow_the_dataview_prototype() {
    assert_eq!(
        lines(PROPERTIES),
        [
            "x 7 3 undefined true true false true",
            "true true true true true true true false false",
            "true false true true 4",
            "4 0 4",
            "TypeError: Attempted to assign to readonly property.",
            "TypeError: Attempted to assign to readonly property.",
            "TypeError: Attempted to assign to readonly property.",
            "3",
        ]
    );
}

/// Views over live buffers keep them reachable, and a dropped view or buffer gives its
/// storage back, so churning through far more than the budget works with views in the loop.
const BUDGET: &str = r"let keep = new ArrayBuffer(1 << 24); let k = new DataView(keep, 8); k.setUint8(0, 42);
for (let i = 0; i < 300; ++i) { let b = new ArrayBuffer(1 << 20); let d = new DataView(b, i); d.setUint8(0, i); }
let held = [];
for (let i = 0; i < 6; ++i) held.push(new DataView(new ArrayBuffer(1 << 24)));
held[5].setInt16(2, -3);
print(k.getUint8(0), new DataView(keep).getUint8(8), held.length, held[5].byteLength, held[5].getInt16(2));";

#[test]
fn views_keep_their_buffer_and_return_its_budget() {
    assert_eq!(lines(BUDGET), ["42 42 6 16777216 -3"]);
}

/// A view reserves nothing of its own, so the limits stay the buffers' limits.
#[test]
fn the_storage_limits_are_unchanged() {
    for source in [
        "new DataView(new ArrayBuffer((1 << 24) + 1))",
        "new DataView(new ArrayBuffer(8, {maxByteLength: 1 << 30}))",
        "let kept = []; for (let i = 0; i < 9; ++i) kept.push(new DataView(new ArrayBuffer(1 << 24))); kept.length",
    ] {
        let result = script(source).execute_value(1_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{source}: {result:?}"
        );
    }
    // Many views over one buffer cost only their objects.
    let out = lines(
        r"let b = new ArrayBuffer(1 << 24); let last;
          for (let i = 0; i < 5000; ++i) last = new DataView(b, i, 8);
          print(last.byteOffset, last.byteLength, last.buffer === b);",
    );
    assert_eq!(out, ["4999 8 true"]);
}

const SHADOWS: [&str; 5] = [
    "let DataView = 1; try { new DataView(new ArrayBuffer(1)) } catch(e) { print(e.name) }",
    "try { for (let k of new DataView(new ArrayBuffer(8))) {} } catch (e) { print(e) }",
    "let d = new DataView(new ArrayBuffer(4)); d.getInt8 = 1; try { d.getInt8(0) } catch (e) { print(e) }",
    "let o = {setUint16: 1}; try { o.setUint16(0, 1) } catch (e) { print(e) }",
    "let o = {getFloat32: function () { return 5 }}; print(o.getFloat32(0))",
];

#[test]
fn shadowed_accessors_use_the_property_value() {
    let expected = [
        "TypeError",
        "TypeError: {} is not iterable",
        "TypeError: d.getInt8 is not a function. (In 'd.getInt8(0)', 'd.getInt8' is 1)",
        "TypeError: o.setUint16 is not a function. (In 'o.setUint16(0, 1)', 'o.setUint16' is 1)",
        "5",
    ];
    for (program, answer) in SHADOWS.into_iter().zip(expected) {
        assert_eq!(lines(program), [answer]);
    }
}

const EXTRACTED: &str = r#"
let d=new DataView(new ArrayBuffer(8));
let get=DataView.prototype.getBigInt64,put=d.setBigUint64;
print(get===d.getBigInt64,get.name,get.length,put.length);
put.call(d,0,0xffffffffffffffffn,true); fullGC();
print(get.call(d,0,true),d.getBigUint64(0));
d.getInt16=42;
print(DataView.prototype.getInt16.call(d,0));
try{get.call({})}catch(e){print(e.name)}
"#;
const METHOD_VALUES: [&str; 5] = [
    "print(typeof new DataView(new ArrayBuffer(8)).getInt8)",
    "print(typeof new DataView(new ArrayBuffer(8)).setFloat64)",
    "print(typeof new DataView(new ArrayBuffer(8)).getBigInt64)",
    "print(new DataView(new ArrayBuffer(8)).getBigInt64(0))",
    "try { new DataView(new ArrayBuffer(8)).setBigInt64(0, 1) } catch (e) { print(e) }",
];
#[test]
fn first_class_view_methods() {
    for (program, expected) in METHOD_VALUES.into_iter().zip([
        "function",
        "function",
        "function",
        "0",
        "TypeError: Invalid argument type in ToBigInt operation",
    ]) {
        assert_eq!(lines(program), [expected]);
    }
    assert_eq!(
        lines(EXTRACTED),
        [
            "true getBigInt64 1 2",
            "-1 18446744073709551615",
            "-1",
            "TypeError"
        ]
    );
}
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_method_values() {
    for program in METHOD_VALUES.into_iter().chain([EXTRACTED]) {
        compare_with_native(program);
    }
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 4] = [
    "print(typeof new DataView(new ArrayBuffer(8)).hasOwnProperty)",
    "print(new DataView(new ArrayBuffer(8)).setInt8(0, {valueOf: 1}))",
    "print(new DataView(new ArrayBuffer(8)).getInt8({valueOf: 1}))",
    // The value converts before the bounds are checked, so the out-of-range offset comes second.
    "try { new DataView(new ArrayBuffer(8)).setInt8(99, {valueOf: 1}) } catch (e) { print(e) }",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        // Either the compiler or the run refuses it, never a wrong answer.
        let refused = match compile(&source.encode_utf16().collect::<Vec<_>>()) {
            Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
            Err(other) => panic!("{source}: {other:?}"),
            Ok(script) => matches!(
                script.execute_value(100_000),
                Err(Error::Unsupported { .. })
            ),
        };
        assert!(refused, "{source}");
    }
    assert_eq!(
        lines("print(new DataView(new SharedArrayBuffer(8)).byteLength)"),
        ["8"]
    );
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
        "jsc_rs_dataview_vm_{}_{number}.js",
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
    for program in [
        BYTE_ORDER,
        SHARED,
        CONVERSIONS,
        OFFSETS,
        CONSTRUCTOR,
        RESIZABLE,
        PROPERTIES,
        BUDGET,
    ] {
        assert!(!compare_with_native(program).is_empty(), "{program}");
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
