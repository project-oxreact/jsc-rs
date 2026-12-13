// SPDX-License-Identifier: BSD-3-Clause
//! `every`, `some`, `find`, `findIndex`, `findLast`, `findLastIndex`, `reduce` and `reduceRight`
//! of `BigInt64Array` and `BigUint64Array` in compiled scripts. The callbacks run as ordinary
//! bytecode, as for the numeric views, and receive BigInt elements and a Number index. A
//! search stops at the first element that decides it and answers what the numeric views answer
//! when none does; a fold passes the accumulator first, starts from the first (or last) element
//! when no initial value was passed, which is an error on an empty view, and keeps an initial
//! value that is `undefined`. The accumulator is whatever the callback returns, so a BigInt
//! sum is exact beyond 64 bits and a Number mixed into it is the BigInt TypeError. The length is
//! read once, and an element that a callback removed (a shrunk or transferred buffer) reads as
//! `undefined`; a view that is detached or no longer fits is refused before the callback is
//! looked at. All of it is compared with the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test typed_bigint_folds -- --include-ignored
//! ```
//!
//! Not covered: the methods read as values, a callback that is a bound function or a
//! constructor, and a sloppy callback that boxes a string `thisArg`. They are refused. A
//! BigInt mixed with a Number in `*` reports the conversion message of the engine instead of
//! the multiplication one of the native shell.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_bigint_folds/corpus.js");
const GOLDEN: &str = include_str!("typed_bigint_folds/corpus.golden");

const SEARCHES: &str = r#"// The searches pass a BigInt element, a Number index and the view, stop at the first element
// that decides the answer, and give what the Number views give when nothing does.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var signed = new BigInt64Array([0n, 5n, -7n, 2n ** 63n - 1n, 5n]);
var unsigned = new BigUint64Array([0n, 5n, 2n ** 63n, 2n ** 64n - 1n, 5n]);
var seen = [];
signed.some(function (x, i, view) { seen.push(typeof x + ":" + x + ":" + typeof i + ":" + (view === signed)); return false });
print(seen.join(" "));
print(signed.every(function (x) { return typeof x == "bigint" }), signed.every(function (x) { return x != -7n }), signed.some(function (x) { return x == -7n }), signed.some(function (x) { return x == 6n }));
print(signed.find(function (x) { return x > 5n }), signed.find(function (x) { return x > 2n ** 63n }), unsigned.find(function (x) { return x > 2n ** 63n }));
print(signed.findIndex(function (x) { return x == 5n }), signed.findLastIndex(function (x) { return x == 5n }), signed.findIndex(function (x) { return x == 6n }), signed.findLastIndex(function (x) { return x == 6n }));
print(signed.findLast(function (x) { return x == 5n }), unsigned.findLast(function (x) { return x < 5n }), signed.findLast(function () { return false }));
var order = [];
signed.find(function (x, i) { order.push(i); return i == 2 });
signed.findLast(function (x, i) { order.push(i); return i == 2 });
signed.every(function (x, i) { order.push(i); return i < 1 });
signed.some(function (x, i) { order.push(i); return i == 3 });
print(order.join());
print(typeof signed.find(function (x) { return x == 5n }), signed.find(function (x) { return x == 5n }) === signed[1], typeof signed.find(function () { return false }));
// Truth is all the callback is asked for.
print(signed.findIndex(function () { return 0n }), signed.findIndex(function () { return 1n }), signed.findIndex(function () { return "" }), signed.findIndex(function () { return Symbol() }), signed.some(function () { return {} }));
var me = { hits: 0 };
signed.every(function () { "use strict"; this.hits++; return true }, me);
print(me.hits);
var kinds = [];
signed.find(function () { "use strict"; kinds.push(typeof this); return false }, 1n);
new BigInt64Array(1).find(function () { "use strict"; kinds.push(typeof this); return false });
print(kinds.join());
// Empty views and non-callable callbacks.
var calls = 0;
var none = new BigUint64Array(0);
print(none.every(function () { calls++ }), none.some(function () { calls++ }), none.find(function () { calls++ }), none.findIndex(function () { calls++ }), none.findLast(function () { calls++ }), none.findLastIndex(function () { calls++ }), calls);
attempt(function () { return signed.every() });
attempt(function () { return unsigned.some(1n) });
attempt(function () { return signed.find({}) });
attempt(function () { return none.findIndex(null) });
attempt(function () { return signed.findLast("f") });
attempt(function () { return none.findLastIndex(Symbol()) });
attempt(function () { return signed.every(function (x) { if (x == -7n) throw new RangeError("at " + x); return true }) });"#;
const SEARCHES_OUT: [&str; 18] = [
    r#"bigint:0:number:true bigint:5:number:true bigint:-7:number:true bigint:9223372036854775807:number:true bigint:5:number:true"#,
    r#"true false true false"#,
    r#"9223372036854775807 undefined 18446744073709551615"#,
    r#"1 4 -1 -1"#,
    r#"5 0 undefined"#,
    r#"0,1,2,4,3,2,0,1,0,1,2,3"#,
    r#"bigint true undefined"#,
    r#"-1 0 -1 0 true"#,
    r#"5"#,
    r#"bigint,bigint,bigint,bigint,bigint,undefined"#,
    r#"true false undefined -1 undefined -1 0"#,
    r#"TypeError: TypedArray.prototype.every callback must be a function"#,
    r#"TypeError: TypedArray.prototype.some callback must be a function"#,
    r#"TypeError: TypedArray.prototype.find callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLast callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLastIndex callback must be a function"#,
    r#"RangeError: at -7"#,
];

const FOLDS: &str = r#"// A fold passes the accumulator first, no this, and starts from the first (reduce) or last
// (reduceRight) element when there is no initial value. An initial value that was passed,
// even undefined, is the accumulator.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var signed = new BigInt64Array([1n, -2n, 3n, 2n ** 62n]);
var unsigned = new BigUint64Array([1n, 2n, 2n ** 63n, 2n ** 64n - 1n]);
var seen = [];
signed.reduce(function (acc, x, i, view) { seen.push(typeof acc + ":" + acc + ":" + x + ":" + typeof i + ":" + (view === signed) + ":" + arguments.length + ":" + typeof this); return x }, 0n);
print(seen.join(" "));
seen = [];
signed.reduce(function (acc, x, i) { seen.push(acc + ":" + x + ":" + i); return x });
unsigned.reduceRight(function (acc, x, i) { seen.push(acc + ":" + x + ":" + i); return x });
print(seen.join(" "));
print(signed.reduce(function (s, x) { return s + x }, 0n), signed.reduceRight(function (s, x) { return s + "," + x }, ""));
print(unsigned.reduce(function (s, x) { return s + x }), unsigned.reduce(function (s, x) { return s * 2n + x }, 1n), unsigned.reduce(function (s, x) { return s > x ? s : x }));
print(unsigned.reduce(function (s, x) { return s + x }, 0n) > 2n ** 64n, unsigned.reduceRight(function (s, x) { return s - x }, 0n));
print(signed.reduce(function (s, x) { return [s, x] }, 0n).join("|"), signed.reduceRight(function (s, x, i) { s[i] = x; return s }, {})[2]);
print(signed.reduce(function (s) { return s }, undefined), signed.reduce(function () { return null }, undefined), unsigned.reduceRight(function (s, x) { return x }));
var calls = 0;
print(new BigInt64Array([9n]).reduce(function () { calls++; return 0n }), new BigInt64Array([9n]).reduceRight(function () { calls++; return 0n }), new BigInt64Array([9n]).reduce(function () { calls++; return 0n }, 1n), calls);
// Empty views need an initial value, which is returned untouched.
var empty = new BigInt64Array(0);
attempt(function () { return empty.reduce(function () { return 1n }) });
attempt(function () { return empty.reduceRight(function () { return 1n }) });
print(empty.reduce(function () { return 1n }, 7n), empty.reduceRight(function () { return 1n }, undefined), empty.reduce(function () { return 1n }, "kept"));
// Mixing a Number into the arithmetic is the BigInt error, and so is a bad callback.
attempt(function () { return signed.reduce(function (s, x) { return s + x }, 0) });
attempt(function () { return signed.reduce(function (s, x) { return s - x }, 0) });
print(signed.reduce(function (s, x) { return s + Number(x) }, 0), signed.reduce(function (s, x) { return s + x }, ""));
attempt(function () { return signed.reduce(1n) });
attempt(function () { return signed.reduceRight({}, 0n) });
attempt(function () { return empty.reduce(Symbol()) });
attempt(function () { return signed.reduce() });
attempt(function () { return unsigned.reduce(function (s, x, i) { if (i == 2) throw new TypeError("at " + x); return s }, 0n) });
// Nested folds and writes through the callback.
print(signed.reduce(function (s, x) { return s + signed.reduce(function (t, y) { return t + y * x }, 0n) }, 0n));
var copy = new BigUint64Array([1n, 2n, 3n, 4n]);
seen = [];
copy.reduce(function (acc, x, i) { seen.push(x); copy[(i + 1) % 4] = x * 10n; return acc }, 0n);
print(seen.join(), copy);"#;
const FOLDS_OUT: [&str; 21] = [
    r#"bigint:0:1:number:true:4:object bigint:1:-2:number:true:4:object bigint:-2:3:number:true:4:object bigint:3:4611686018427387904:number:true:4:object"#,
    r#"1:-2:1 -2:3:2 3:4611686018427387904:3 18446744073709551615:9223372036854775808:2 9223372036854775808:2:1 2:1:0"#,
    r#"4611686018427387906 ,4611686018427387904,3,-2,1"#,
    r#"27670116110564327426 36893488147419103263 18446744073709551615"#,
    r#"true -27670116110564327426"#,
    r#"0,1,-2,3|4611686018427387904 3"#,
    r#"undefined null 1"#,
    r#"9 9 0 1"#,
    r#"TypeError: TypedArray.prototype.reduce of empty array with no initial value"#,
    r#"TypeError: TypedArray.prototype.reduceRight of empty array with no initial value"#,
    r#"7 undefined kept"#,
    r#"TypeError: Invalid mix of BigInt and other type in addition."#,
    r#"TypeError: Invalid mix of BigInt and other type in subtraction."#,
    r#"4611686018427388000 1-234611686018427387904"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduceRight callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: at 9223372036854775808"#,
    r#"21267647932558653984907657038195064836"#,
    r#"1,10,100,1000 10000,10,100,1000"#,
];

const LIVE: &str = r#"// The length is read once, the seed is read before the first callback, and what a callback
// removes (a shrunk or transferred buffer) reads as undefined. A view that is detached or no
// longer fits is refused before the callback is looked at.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
function fresh() {
    var buffer = new ArrayBuffer(32, { maxByteLength: 64 });
    var view = new BigUint64Array(buffer);
    view.set([1n, 2n, 3n, 4n]);
    return { buffer: buffer, view: view };
}
var o = fresh();
var seen = [];
print(o.view.find(function (x, i) { seen.push(String(x)); if (i == 0) o.buffer.resize(16); return x === undefined }), seen.join());
o = fresh();
seen = [];
print(o.view.findLastIndex(function (x, i) { seen.push(String(x)); if (i == 3) o.buffer.resize(16); return x === undefined }), seen.join());
o = fresh();
print(o.view.every(function (x, i) { if (i == 0) o.buffer.resize(8); return x !== undefined }), o.view.length);
o = fresh();
print(o.view.some(function (x, i) { if (i == 0) o.buffer.resize(8); return x === undefined }));
o = fresh();
seen = [];
print(o.view.reduce(function (acc, x, i) { seen.push(String(acc) + "/" + String(x)); if (i == 1) o.buffer.resize(16); return x }), seen.join());
o = fresh();
seen = [];
print(o.view.reduceRight(function (acc, x, i) { seen.push(String(acc) + "/" + String(x)); if (i == 2) o.buffer.resize(16); return x }, 0n), seen.join());
o = fresh();
seen = [];
print(o.view.reduce(function (acc, x, i) { seen.push(String(acc) + "/" + String(x)); o.buffer.resize(8); return acc }, "start"), seen.join());
o = fresh();
print(o.view.reduce(function (acc, x, i) { if (i == 1) o.buffer.resize(64); return acc + 1 }, 0), o.view.length);
// A transferred buffer takes every element.
var buffer = new ArrayBuffer(32);
var view = new BigInt64Array(buffer);
view.set([5n, 6n, 7n, 8n]);
seen = [];
print(view.findLast(function (x, i) { seen.push(String(x)); if (i == 3) buffer.transfer(); return x === undefined }), seen.join(), view.length);
buffer = new ArrayBuffer(32);
view = new BigInt64Array(buffer);
view.set([5n, 6n, 7n, 8n]);
print(view.reduce(function (acc, x, i) { if (i == 1) buffer.transfer(); return String(acc) + String(x) }, "z"));
// Refused before the callback is looked at.
buffer = new ArrayBuffer(32);
view = new BigUint64Array(buffer);
buffer.transfer();
var calls = 0;
attempt(function () { return view.every(function () { calls++ }) });
attempt(function () { return view.find(1) });
attempt(function () { return view.findLastIndex(Symbol()) });
attempt(function () { return view.reduce(function () { calls++ }, 0n) });
attempt(function () { return view.reduceRight(1, 2n) });
print(calls);
var resizable = new ArrayBuffer(32, { maxByteLength: 64 });
var window = new BigInt64Array(resizable, 16, 2);
resizable.resize(16);
attempt(function () { return window.some(function () { calls++ }) });
attempt(function () { return window.reduce(1, 0n) });
print(calls);
resizable.resize(32);
print(window.reduce(function (s, x) { return s + x }, 3n));"#;
const LIVE_OUT: [&str; 20] = [
    r#"undefined 1,2,undefined"#,
    r#"2 4,undefined"#,
    r#"false 1"#,
    r#"true"#,
    r#"undefined 1/2,2/undefined,undefined/undefined"#,
    r#"1 0/4,4/3,3/2,2/1"#,
    r#"start start/1,start/undefined,start/undefined,start/undefined"#,
    r#"4 8"#,
    r#"undefined 8,undefined 0"#,
    r#"z56undefinedundefined"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"3"#,
];

const LARGE: &str = r#"var wide = new BigUint64Array(1 << 12).fill(3n);
var n = 0;
print(wide.every(function () { n++; return true }), n, wide.some(function (x, i) { return i == 4095 }), wide.findIndex(function (x, i) { return i == 4000 }), wide.findLastIndex(function (x, i) { return i == 10 }));
print(wide.reduce(function (s, x) { return s + x }), wide.reduceRight(function (s, x, i) { return s + BigInt(i) }, 0n), wide.reduce(function (s) { return s + 1 }, 0));"#;
const LARGE_OUT: [&str; 2] = [r#"true 4096 true 4000 10"#, r#"12288 8386560 4096"#];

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
    assert!(expected.len() > 2500, "{} lines", expected.len());
}

#[test]
fn searches_stop_at_the_first_element_that_decides_them() {
    assert_eq!(lines(SEARCHES), SEARCHES_OUT);
}

#[test]
fn folds_seed_from_an_end_and_keep_exact_bigint_sums() {
    assert_eq!(lines(FOLDS), FOLDS_OUT);
}

/// The length is read once, the seed before the first callback, and what a callback removed
/// reads as `undefined`.
#[test]
fn the_loops_follow_a_resizable_or_detached_buffer() {
    assert_eq!(lines(LIVE), LIVE_OUT);
}

#[test]
fn large_views_are_walked_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
}

/// The callbacks are bytecode, so a BigInt search or fold spends the script's instruction
/// budget.
#[test]
fn the_loops_consume_the_instruction_budget() {
    for (kind, body) in [
        ("BigInt64Array", "every(function () { return true })"),
        (
            "BigUint64Array",
            "findLastIndex(function () { return false })",
        ),
        ("BigInt64Array", "reduce(function (s) { return s }, 0n)"),
        (
            "BigUint64Array",
            "reduceRight(function (s) { return s }, 0n)",
        ),
    ] {
        let source = format!("new {kind}(1 << 20).{body}");
        let result = script(&source).execute_value(1_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The searches and folds make no result, so a realm that is full of buffers does not matter.
/// Each call here ends at its first element, which keeps the test cheap.
#[test]
fn a_full_realm_does_not_stop_a_search_or_a_fold() {
    let full = "var keep = []; for (var i = 0; i < 8; ++i) keep.push(new BigUint64Array(1 << 21));";
    let out = lines(&format!(
        "{full} print(keep[0].every(function () {{ return false }}), keep[0].find(function () {{ return true }}), keep[0].findLastIndex(function () {{ return true }}));
         try {{ keep[0].reduce(function () {{ throw 0 }}, 0n) }} catch (e) {{ print('reduce', e) }}
         try {{ keep[0].reduceRight(function () {{ throw 1 }}) }} catch (e) {{ print('reduceRight', e) }}"
    ));
    assert_eq!(out, ["false 0 2097151", "reduce 0", "reduceRight 1"]);
}

const BIGINT_CALLBACK: &str = "print(new BigInt64Array([1n, 2n]).findLast(BigInt))";

#[test]
fn bigint_is_callable_as_a_typed_array_callback() {
    assert_eq!(lines(BIGINT_CALLBACK), ["2"]);
}

const BOXED_THIS: &str = "new BigInt64Array(1).every(function () { print(typeof this, this instanceof String, this.valueOf()); return true }, 'text')";

#[test]
fn sloppy_callbacks_receive_a_string_object() {
    assert_eq!(lines(BOXED_THIS), ["object true text"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 7] = [
    // The methods are no values, and a method of Object.prototype is not on the chain natively.
    "print(typeof new BigInt64Array(2).every)",
    "print(typeof new BigUint64Array(2).reduceRight)",
    "print(typeof new BigUint64Array(2).findLast)",
    "Object.prototype.find = function () { return 'polluted' }; print(new BigInt64Array(3).find(function () { return true }))",
    "Object.prototype.reduce = function () { return 'polluted' }; print(new BigInt64Array(3).reduce(function (s) { return s }, 1n))",
    // A callback that is a bound function, or a constructor used as a value.
    "var f = function (x) { return x > 1n }.bind(null); print(new BigInt64Array([1n, 2n]).findIndex(f))",
    "print(BigUint64Array.prototype.some.call(new BigUint64Array(2), function () { return true }))",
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
        "jsc_rs_typed_bigint_folds_{}_{number}.js",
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
        (SEARCHES, &SEARCHES_OUT[..]),
        (FOLDS, &FOLDS_OUT[..]),
        (LIVE, &LIVE_OUT[..]),
        (BIGINT_CALLBACK, &["2"][..]),
        (BOXED_THIS, &["object true text"][..]),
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
