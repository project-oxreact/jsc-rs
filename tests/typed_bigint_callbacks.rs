// SPDX-License-Identifier: BSD-3-Clause
//! `forEach`, `map` and `filter` of `BigInt64Array` and `BigUint64Array` in compiled scripts.
//! The callbacks run as ordinary bytecode, exactly as for the numeric views, and receive BigInt
//! elements and a Number index. `map` stores what its callback returns through `ToBigInt`,
//! wrapped to 64 bits, so a Number, a symbol, `undefined` and `null` are TypeErrors and a string
//! that is no BigInt a SyntaxError, and the first error ends the call without a result.
//! `filter` keeps the element each callback was handed, as its BigInt bits. The length is read
//! once, an element that a callback removed (a buffer that shrank or was detached) reads as
//! `undefined` and, in `filter`, as `0n`, and a view that no longer fits its buffer is refused
//! before the callback is looked at. All of it is compared with the pinned native shell. The
//! live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test typed_bigint_callbacks -- --include-ignored
//! ```
//!
//! Not covered: a callback result that is an object, which converts through its own methods
//! (user code), a species constructor, a callback that is a bound function, and `BigInt64Array`
//! used as a value. They are refused. A BigInt mixed with a Number in `*` reports the
//! conversion message of the engine instead of the multiplication one of the native shell.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_bigint_callbacks/corpus.js");
const GOLDEN: &str = include_str!("typed_bigint_callbacks/corpus.golden");

const ELEMENTS: &str = r#"// The callbacks see the BigInt elements, an index that is a Number and the view, and forEach,
// map and filter keep the two element types apart.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var signed = new BigInt64Array([0n, -1n, 2n ** 63n - 1n, -(2n ** 63n)]);
var unsigned = new BigUint64Array([0n, 1n, 2n ** 63n, 2n ** 64n - 1n]);
var seen = [];
signed.forEach(function (x, i, view) { seen.push(typeof x + ":" + x + ":" + typeof i + ":" + (view === signed)) });
print(seen.join(" "));
print(signed.forEach(function () { return 1n }));
var sums = 0n;
unsigned.forEach(function (x) { sums += x });
print(sums);
print(signed.map(function (x) { return x }), unsigned.map(function (x) { return x }));
print(signed.map(function (x) { return x + 1n }), unsigned.map(function (x) { return x + 1n }));
print(signed.filter(function (x) { return x < 0n }), unsigned.filter(function (x) { return x > 1n }));
// The result is a new view of the same type, with a buffer of its own.
var mapped = signed.map(function (x) { return x });
var kept = signed.filter(function () { return true });
print(mapped === signed, mapped.buffer === signed.buffer, kept.buffer === signed.buffer, mapped.length, kept.byteLength);
mapped[0] = 5n;
print(signed[0], mapped[0]);
var window = new BigInt64Array(new ArrayBuffer(48), 16, 3);
window.set([7n, 8n, 9n]);
var made = window.map(function (x) { return x * 2n });
print(made, made.byteOffset, made.buffer.byteLength, window.filter(function (x) { return x > 7n }).byteOffset);
// A strict callback gets the thisArg as it is.
var holder = { total: 0n };
signed.forEach(function (x) { "use strict"; this.total += x }, holder);
print(holder.total);
var kinds = [];
new BigInt64Array(2).forEach(function () { "use strict"; kinds.push(typeof this) }, 5n);
new BigInt64Array(2).forEach(function () { "use strict"; kinds.push(typeof this) });
new BigInt64Array(1).forEach(function () { "use strict"; kinds.push(typeof this) }, "text");
print(kinds.join());
// Only a callable callback is accepted, and nothing is called for an empty view.
attempt(function () { return signed.forEach({}) });
attempt(function () { return unsigned.map(1n) });
attempt(function () { return signed.filter() });
var calls = 0;
new BigInt64Array(0).forEach(function () { calls++ });
new BigUint64Array(0).map(function () { calls++; return 1n });
print(calls, new BigInt64Array(0).filter(function () { return true }).length);"#;
const ELEMENTS_OUT: [&str; 15] = [
    r#"bigint:0:number:true bigint:-1:number:true bigint:9223372036854775807:number:true bigint:-9223372036854775808:number:true"#,
    r#"undefined"#,
    r#"27670116110564327424"#,
    r#"0,-1,9223372036854775807,-9223372036854775808 0,1,9223372036854775808,18446744073709551615"#,
    r#"1,0,-9223372036854775808,-9223372036854775807 1,2,9223372036854775809,0"#,
    r#"-1,-9223372036854775808 9223372036854775808,18446744073709551615"#,
    r#"false false false 4 32"#,
    r#"0 5"#,
    r#"14,16,18 0 24 0"#,
    r#"-2"#,
    r#"bigint,bigint,undefined,undefined,string"#,
    r#"TypeError: TypedArray.prototype.forEach callback must be a function"#,
    r#"TypeError: TypedArray.prototype.map callback must be a function"#,
    r#"TypeError: TypedArray.prototype.filter callback must be a function"#,
    r#"0 0"#,
];

const CONVERSIONS: &str = r#"// map stores what the callback returns through ToBigInt, wrapped to 64 bits. A Number, a symbol,
// undefined and null are TypeErrors, a string that is no BigInt a SyntaxError, and the first
// error ends the call and gives no result.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
function returning(value) { return function () { return value } }
var signed = new BigInt64Array(2);
var unsigned = new BigUint64Array(2);
print(signed.map(returning(2n ** 63n)), unsigned.map(returning(2n ** 63n)));
print(signed.map(returning(2n ** 64n + 5n)), unsigned.map(returning(2n ** 64n + 5n)));
print(signed.map(returning(-1n)), unsigned.map(returning(-1n)));
print(signed.map(returning(-(2n ** 63n) - 1n)), unsigned.map(returning(1n << 100n)));
print(signed.map(returning("0x10")), unsigned.map(returning(" 7 ")), signed.map(returning("-3")), signed.map(returning("")));
print(signed.map(returning(true)), signed.map(returning(false)));
attempt(function () { return signed.map(returning(1)) });
attempt(function () { return unsigned.map(returning(0)) });
attempt(function () { return signed.map(returning(1.5)) });
attempt(function () { return signed.map(returning(NaN)) });
attempt(function () { return signed.map(returning(null)) });
attempt(function () { return signed.map(returning(undefined)) });
attempt(function () { return signed.map(returning(Symbol())) });
attempt(function () { return signed.map(returning("abc")) });
attempt(function () { return signed.map(returning("1.5")) });
attempt(function () { return signed.map(returning("1e3")) });
attempt(function () { return signed.map(function (x) { return Number(x) }) });
// The values already stored are lost with the result, and the callback is not called again.
var calls = 0;
attempt(function () {
    return new BigInt64Array([1n, 2n, 3n]).map(function (x, i) { calls++; return i == 1 ? "x" : x });
});
print(calls);
var source = new BigUint64Array([1n, 2n, 3n]);
attempt(function () { return source.map(function (x, i) { if (i == 2) throw new RangeError("stop at " + x); return x }) });
print(source);
attempt(function () { return source.filter(function (x, i) { if (i == 1) throw new TypeError("no " + x); return true }) });
attempt(function () { return source.forEach(function (x) { throw new Error("first " + x) }) });
// What the callback returns to filter and forEach is only tested for truth.
print(signed.filter(function () { return 0n }).length, signed.filter(function () { return 1n }).length, signed.filter(function () { return "" }).length, signed.filter(function () { return {} }).length);
print(signed.forEach(function () { return 1 }), signed.forEach(function () { return Symbol() }));"#;
const CONVERSIONS_OUT: [&str; 25] = [
    r#"-9223372036854775808,-9223372036854775808 9223372036854775808,9223372036854775808"#,
    r#"5,5 5,5"#,
    r#"-1,-1 18446744073709551615,18446744073709551615"#,
    r#"9223372036854775807,9223372036854775807 0,0"#,
    r#"16,16 7,7 -3,-3 0,0"#,
    r#"1,1 0,0"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"2"#,
    r#"RangeError: stop at 3"#,
    r#"1,2,3"#,
    r#"TypeError: no 2"#,
    r#"Error: first 1"#,
    r#"0 2 0 2"#,
    r#"undefined undefined"#,
];

const LIVE: &str = r#"// The length is read once. An element that a callback has removed (a buffer that shrank or was
// detached) reads as undefined, filter keeps the value it handed out, and what map stores is
// converted whatever became of the source.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
function fresh() {
    var buffer = new ArrayBuffer(32, { maxByteLength: 64 });
    var view = new BigInt64Array(buffer);
    view.set([1n, 2n, 3n, 4n]);
    return { buffer: buffer, view: view };
}
var o = fresh();
var seen = [];
o.view.forEach(function (x, i) { seen.push(x); if (i == 0) o.buffer.resize(16) });
print(seen.join(), o.view.length);
o = fresh();
seen = [];
o.view.forEach(function (x, i) { seen.push(x); if (i == 1) o.buffer.resize(64) });
print(seen.join(), o.view.length);
o = fresh();
print(o.view.map(function (x, i) { if (i == 0) o.buffer.resize(8); return 9n }), o.view.length);
o = fresh();
print(o.view.filter(function (x, i) { if (i == 0) o.buffer.resize(0); return true }));
o = fresh();
print(o.view.filter(function (x, i) { if (i == 0) o.buffer.resize(0); return x }));
// A view that no longer fits is refused before the callback is looked at.
o = fresh();
var window = new BigUint64Array(o.buffer, 16, 2);
o.buffer.resize(16);
attempt(function () { return window.forEach(1) });
attempt(function () { return window.map(function () { return 1n }) });
o.buffer.resize(32);
print(window.map(function (x) { return x }));
// A detached buffer takes the elements with it.
var buffer = new ArrayBuffer(32);
var view = new BigUint64Array(buffer);
view.set([5n, 6n, 7n, 8n]);
seen = [];
print(view.map(function (x, i) { if (i == 1) buffer.transfer(); seen.push(x); return 9n }), seen.join(), view.length);
buffer = new ArrayBuffer(32);
view = new BigInt64Array(buffer);
view.set([5n, 6n, 7n, 8n]);
print(view.filter(function (x, i) { if (i == 0) buffer.transfer(); return true }));
buffer = new ArrayBuffer(32);
view = new BigInt64Array(buffer);
attempt(function () { return view.map(function (x, i) { if (i == 1) buffer.transfer(); return i == 2 ? 1 : 9n }) });
buffer = new ArrayBuffer(8);
view = new BigInt64Array(buffer);
buffer.transfer();
var calls = 0;
attempt(function () { return view.forEach(function () { calls++ }) });
attempt(function () { return view.filter(1) });
print(calls);
// Writes through another view are seen by the callbacks that follow.
buffer = new ArrayBuffer(32);
view = new BigUint64Array(buffer);
var bytes = new Uint8Array(buffer);
view.set([1n, 2n, 3n, 4n]);
seen = [];
view.forEach(function (x, i) { seen.push(x); bytes[(i + 1) * 8] = 9 });
print(seen.join());
var copy = view.map(function (x) { return x });
new Uint8Array(copy.buffer)[0] = 77;
print(view[0], copy[0]);"#;
const LIVE_OUT: [&str; 16] = [
    r#"1,2,, 2"#,
    r#"1,2,3,4 8"#,
    r#"9,9,9,9 1"#,
    r#"1,0,0,0"#,
    r#"1"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0,0"#,
    r#"9,9,9,9 5,6,, 0"#,
    r#"5,0,0,0"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"1,9,9,9"#,
    r#"1 77"#,
];

const LARGE: &str = r#"var big = new BigInt64Array(1 << 12);
var total = 0;
big.forEach(function (x, i) { total += i });
var tripled = big.map(function (x, i) { return BigInt(i) * 3n });
var evens = tripled.filter(function (x) { return x % 2n == 0n });
print(total, tripled[4095], tripled.length, evens.length, evens[1], evens[evens.length - 1]);
var wide = new BigUint64Array(1 << 12).fill(7n);
var sum = 0n;
wide.forEach(function (x) { sum += x });
print(sum, wide.map(function (x, i) { return i % 2 ? x : 0n }).filter(function (x) { return x }).length);"#;
const LARGE_OUT: [&str; 2] = [r#"8386560 12285 4096 2048 6 12282"#, r#"28672 2048"#];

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
    assert!(expected.len() > 850, "{} lines", expected.len());
}

#[test]
fn callbacks_see_bigint_elements_and_results_keep_their_type() {
    assert_eq!(lines(ELEMENTS), ELEMENTS_OUT);
}

#[test]
fn mapped_values_convert_through_tobigint() {
    assert_eq!(lines(CONVERSIONS), CONVERSIONS_OUT);
}

/// The length is read once. Elements a shrinking buffer or a transfer has taken away read as
/// `undefined`, and `filter` keeps the value it handed out.
#[test]
fn the_loops_follow_a_resizable_or_detached_buffer() {
    assert_eq!(lines(LIVE), LIVE_OUT);
}

#[test]
fn large_views_are_walked_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
}

/// The callbacks are bytecode, so a BigInt loop spends the script's instruction budget.
#[test]
fn the_loops_consume_the_instruction_budget() {
    for (kind, body) in [
        ("BigInt64Array", "forEach(function () {})"),
        ("BigUint64Array", "map(function () { return 1n })"),
        ("BigInt64Array", "filter(function () { return true })"),
    ] {
        let source = format!("new {kind}(1 << 20).{body}");
        let result = script(&source).execute_value(1_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// `map` and `filter` reserve their result like any other buffer. A result that is dropped, here
/// by a callback that throws, gives its reservation back, so churning through far more than the
/// limit works; a result that does not fit is refused before any callback runs.
#[test]
fn results_reserve_storage_and_give_it_back() {
    let out = lines(
        r#"var big = new BigInt64Array(1 << 21);
           for (var i = 0; i < 20; ++i) {
               try { big.map(function () { throw 0 }) } catch (e) {}
               try { big.filter(function () { throw 0 }) } catch (e) {}
           }
           print("churn ok");"#,
    );
    assert_eq!(out, ["churn ok"]);
    let full = "var keep = []; for (var i = 0; i < 8; ++i) keep.push(new BigUint64Array(1 << 21));";
    for body in [
        "keep[0].map(function () { return 1n })",
        "keep[0].filter(function () { return true })",
    ] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // `forEach` makes no result, so a full realm does not matter to it.
    let out = lines(&format!(
        "{full} try {{ keep[0].forEach(function () {{ throw 0 }}) }} catch (e) {{ print('forEach', e) }}"
    ));
    assert_eq!(out, ["forEach 0"]);
}

const BIGINT_CALLBACK: &str = "print(new BigInt64Array([1n, 2n]).map(BigInt) + '')";

#[test]
fn bigint_is_callable_as_a_typed_array_callback() {
    assert_eq!(lines(BIGINT_CALLBACK), ["1,2"]);
}

const BOXED_THIS: &str = "new BigInt64Array(1).forEach(function () { print(typeof this, this instanceof String, this.valueOf()) }, 'text')";

#[test]
fn sloppy_callbacks_receive_a_string_object() {
    assert_eq!(lines(BOXED_THIS), ["object true text"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 11] = [
    // A result that is an object converts through its own methods, which are user code.
    "print(new BigInt64Array(2).map(function () { return { valueOf: function () { return 3n } } }) + '')",
    "print(new BigInt64Array(2).map(function () { return [5n] }) + '')",
    "print(new BigUint64Array(2).map(function () { return { toString: function () { return '4' } } }) + '')",
    // The species constructor would be user code.
    "var a = new BigInt64Array(3); a.constructor = 5; try { a.map(function () { return 1n }) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(3); a.constructor = undefined; print(a.filter(function () { return true }).length)",
    // The methods are no values, and a method of Object.prototype is not on the chain natively.
    "print(typeof new BigInt64Array(2).map)",
    "print(typeof new BigUint64Array(2).forEach)",
    "print(typeof new BigUint64Array(2).filter)",
    "Object.prototype.map = function () { return 'polluted' }; print(new BigInt64Array(3).map(function () { return 7n }) + '')",
    // A callback that is a bound function, or a constructor used as a value.
    "var f = function (x) { return x }.bind(null); print(new BigInt64Array([1n]).map(f) + '')",
    "print(BigInt64Array.prototype.forEach.call(new BigInt64Array(1), function () {}))",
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
        "jsc_rs_typed_bigint_callbacks_{}_{number}.js",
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
        (ELEMENTS, &ELEMENTS_OUT[..]),
        (CONVERSIONS, &CONVERSIONS_OUT[..]),
        (LIVE, &LIVE_OUT[..]),
        (BIGINT_CALLBACK, &["1,2"][..]),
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
