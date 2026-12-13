// SPDX-License-Identifier: BSD-3-Clause
//! `reduce` and `reduceRight` of the numeric typed arrays in compiled scripts. They share the
//! loop of the other typed array callbacks: callbacks are ordinary bytecode, the length is read
//! once, no index is skipped, and an element that a shrinking resizable buffer has taken away
//! reads as `undefined`. A fold without an initial value (an explicit `undefined` counts as
//! one) starts from the first, or for `reduceRight` the last, element and is a TypeError on an
//! empty array before any callback runs. The callback is called with an undefined `this`.
//! Order, resizing, out-of-bounds views and receivers are compared with the pinned native
//! shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_reduce -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_reduce/corpus.js");
const GOLDEN: &str = include_str!("typed_reduce/corpus.golden");

const FOLDS: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
print(a.reduce(function (s, x) { return s + x }), a.reduce(function (s, x) { return s + x }, 10));
print(a.reduce(function (s, x) { return s + '' + x }), a.reduceRight(function (s, x) { return s + '' + x }));
print(a.reduce(function (s, x) { return s + '' + x }, ''), a.reduceRight(function (s, x) { return s + '' + x }, ''));
let seen = [];
a.reduce(function (s, x, i, o) { seen.push(s + ':' + x + ':' + i + ':' + (o === a)); return s + x });
a.reduceRight(function (s, x, i, o) { seen.push(s + ':' + x + ':' + i + ':' + (o === a)); return s + x }, 0);
print(seen.join(' '));
let calls = 0;
print(new Uint8Array([9]).reduce(function () { calls++; return 'cb' }), new Uint8Array([9]).reduceRight(function () { calls++; return 'cb' }), calls);
print(new Uint8Array([9]).reduce(function () { calls++; return 'cb' }, 1), calls);
print(a.reduce(function (s) { return s }, undefined), a.reduce(function (s) { return s }, null), a.reduceRight(function (s) { return s }, 0));
let first = [];
a.reduce(function (s) { first.push(String(s)); return s }, undefined);
a.reduce(function (s) { first.push(String(s)); return s });
print(first.join());
let thises = [];
a.reduce(function () { 'use strict'; thises.push(String(this)); return 0 }, 0, {k: 1});
a.reduceRight(function () { 'use strict'; thises.push(String(this)); return 0 }, 0, {k: 1});
print(thises.join());
print(new Float64Array([NaN, -0, 2]).reduce(function (s, x) { return s + ',' + (1 / x < 0 ? '-0' : x) }), new Float64Array([NaN, -0, 2]).reduceRight(function (s, x) { return s + ',' + x }, ''));
print(new Int32Array([2147483647, 1]).reduce((s, x) => s + x), new Uint32Array([4294967295, 1]).reduceRight((s, x) => s + x, 0));
print(typeof new Uint8Array(2).reduce(function () { return {} }, 0), typeof new Uint8Array(2).reduce(function () { return 'x' }));"#;

const FOLDS_OUT: [&str; 12] = [
    r#"10 20"#,
    r#"1234 4321"#,
    r#"1234 4321"#,
    r#"1:2:1:true 3:3:2:true 6:4:3:true 0:4:3:true 4:3:2:true 7:2:1:true 9:1:0:true"#,
    r#"9 9 0"#,
    r#"cb 1"#,
    r#"undefined null 0"#,
    r#"undefined,undefined,undefined,undefined,1,1,1"#,
    r#"undefined,undefined,undefined,undefined,undefined,undefined,undefined,undefined"#,
    r#"NaN,-0,2 ,2,0,NaN"#,
    r#"2147483648 4294967296"#,
    r#"object string"#,
];

const EMPTY: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let none = new Float32Array(0);
let n = 0;
attempt(function () { return none.reduce(function () { n++ }) });
attempt(function () { return none.reduceRight(function () { n++ }) });
attempt(function () { return none.reduce(function () { n++ }, undefined) });
attempt(function () { return none.reduceRight(function () { n++ }, 7) });
attempt(function () { return none.reduce(function () { n++ }, null) });
print(n);
attempt(function () { return none.reduce() });
attempt(function () { return none.reduceRight(1) });
attempt(function () { return none.reduce(1, 2) });
attempt(function () { return new Uint8Array(3).reduce() });
attempt(function () { return new Uint8Array(3).reduceRight({}) });
attempt(function () { return new Uint8Array(3).reduce('f', 0) });
attempt(function () { return [].reduce(function () {}) });
attempt(function () { return [].reduceRight(function () {}, 5) });
attempt(function () { return [1, 2, 3].reduceRight(function (s, x) { return s + x }) });"#;

const EMPTY_OUT: [&str; 15] = [
    r#"TypeError: TypedArray.prototype.reduce of empty array with no initial value"#,
    r#"TypeError: TypedArray.prototype.reduceRight of empty array with no initial value"#,
    r#"undefined"#,
    r#"7"#,
    r#"null"#,
    r#"0"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduceRight callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduceRight callback must be a function"#,
    r#"TypeError: TypedArray.prototype.reduce callback must be a function"#,
    r#"TypeError: reduce of empty array with no initial value"#,
    r#"5"#,
    r#"6"#,
];

const MUTATION: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
print(a.reduce(function (s, x, i, o) { o[i + 1] = 50; return s + ',' + x }, ''), a);
let b = new Uint8Array([1, 2, 3, 4]);
print(b.reduceRight(function (s, x, i, o) { o[i - 1] = 60; return s + ',' + x }, ''), b);
let c = new Uint8Array([1, 2, 3, 4]);
print(c.reduce(function (s, x, i, o) { o[0] = 9; o[3] = 8; return s + ',' + x }), c);
let d = new Uint8Array([1, 2, 3, 4]);
print(d.reduceRight(function (s, x, i, o) { o[0] = 9; o[3] = 8; return s + ',' + x }), d);
let e = new Uint8ClampedArray([1, 2]);
print(e.reduce(function (s, x, i, o) { o[1] = 999; return s + ',' + x }), e);
let f = new Uint8Array([1, 2, 3]);
let seed = f.reduce(function (s, x, i, o) { o[0] = 77; return s + x });
print(seed, f);
let g = new Uint8Array([1, 2, 3]);
print(g.reduceRight(function (s, x, i, o) { o[2] = 77; return s + x }), g);"#;

const MUTATION_OUT: [&str; 7] = [
    r#",1,50,50,50 1,50,50,50"#,
    r#",4,60,60,60 60,60,60,4"#,
    r#"1,2,3,8 9,2,3,8"#,
    r#"4,3,2,9 9,2,3,8"#,
    r#"1,2 1,255"#,
    r#"6 77,2,3"#,
    r#"6 1,2,77"#,
];

const REENTRANT: &str = r#"let a = new Uint8Array([1, 2, 3]);
print(a.reduce(function (s, x) { return s + a.reduceRight(function (t, y) { return t + y }, x) }, 0));
let depth = 0, deepest = 0;
function walk(arr) {
    return arr.reduce(function (s, x) {
        if (depth < 3) { depth++; deepest = Math.max(deepest, depth); walk(arr); depth-- }
        return s + x;
    }, 0);
}
print(walk(a), deepest, depth);
let log = [];
print(a.reduce(function (s, x, i) {
    log.push('outer' + i);
    a.reduceRight(function (t, y, j) { log.push('inner' + j); return t }, 0);
    return s + x;
}), log.join());
print(a.reduce(function (s, x) { return s + a.some(function (y) { return y > x }) + a.map(function (y) { return y }).length }, ''));
let thrown = [];
try {
    a.reduce(function (s, x, i) { thrown.push('o' + i); a.reduce(function (t, y, j) { thrown.push('i' + j); if (j === 1) throw new Error('inner'); return t }, 0); return s }, 0);
} catch (e) { thrown.push(e.message) } finally { thrown.push('finally') }
print(thrown.join());
let shared = new ArrayBuffer(4);
let u8 = new Uint8Array(shared), u16 = new Uint16Array(shared);
u8.set([1, 2, 3, 4]);
print(u8.reduce(function (s, x, i) { u16[1] = 0x0909; return s + ',' + x }, ''), u8);
let counter = 0;
function recur(arr) { counter++; return counter > 5 ? 0 : arr.reduce(function (s) { return s + recur(arr) + 1 }, 0) }
print(recur(new Uint8Array(2)), counter);
print([1, 2, 3].reduce(function (s, x) { return s + new Uint8Array([x, x]).reduce(function (t, y) { return t + y }) }, 0));"#;

const REENTRANT_OUT: [&str; 8] = [
    r#"24"#,
    r#"6 3 0"#,
    r#"6 outer1,inner2,inner1,inner0,outer2,inner2,inner1,inner0"#,
    r#"true3true3false3"#,
    r#"o0,i0,i1,inner,finally"#,
    r#",1,2,9,9 1,2,9,9"#,
    r#"10 11"#,
    r#"12"#,
];

const INVALID: &str = r#"let rb = new ArrayBuffer(8, {maxByteLength: 32});
let t = new Uint8Array(rb), fixed = new Uint8Array(rb, 2, 4), off = new Uint8Array(rb, 6);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
function reset() { rb.resize(8); t.set([1, 2, 3, 4, 5, 6, 7, 8]) }
reset();
print(t.reduce(function (s, x, i) { if (i === 1) rb.resize(3); return s + ',' + x }, ''), t.length);
reset();
print(t.reduceRight(function (s, x, i) { if (i === 5) rb.resize(3); return s + ',' + x }, ''), t.length);
reset();
print(t.reduce(function (s, x, i) { if (i === 1) rb.resize(3); return s + ',' + x }), t.length);
reset();
print(t.reduceRight(function (s, x, i) { if (i === 5) rb.resize(3); return s + ',' + x }), t.length);
reset();
print(t.reduce(function (s, x, i) { if (i === 3) rb.resize(0); return s + ',' + x }, ''), t.length);
reset();
print(t.reduce(function (s, x, i) { if (i === 1) rb.resize(32); return s + ',' + x }, ''), t.length);
reset();
let steps = 0;
t.reduceRight(function (s, x, i) { steps++; if (i === 7) rb.resize(32); return s }, 0);
print(steps, t.length);
reset();
print(t.reduce(function (s, x, i) { if (i === 1) rb.resize(2); return s + ',' + x }, ''), fixed.length, off.length);
rb.resize(3);
attempt(function () { return fixed.reduce(function () { return 1 }, 0) });
attempt(function () { return fixed.reduceRight(function () { return 1 }) });
attempt(function () { return fixed.reduce(1) });
attempt(function () { return off.reduceRight() });
attempt(function () { return off.reduce(null, 0) });
rb.resize(8);
print(fixed.reduce(function (s, x) { return s + x }), off.reduceRight(function (s, x) { return s + x }), fixed.length);
let tracking = new Uint8Array(rb, 4);
rb.resize(2);
attempt(function () { return tracking.reduce(function () { return 1 }) });
attempt(function () { return tracking.reduceRight(function () { return 1 }, 0) });"#;

const INVALID_OUT: [&str; 16] = [
    r#",1,2,3,undefined,undefined,undefined,undefined,undefined 3"#,
    r#",8,7,6,undefined,undefined,3,2,1 3"#,
    r#"1,2,3,undefined,undefined,undefined,undefined,undefined 3"#,
    r#"8,7,6,undefined,undefined,3,2,1 3"#,
    r#",1,2,3,4,undefined,undefined,undefined,undefined 0"#,
    r#",1,2,3,4,5,6,7,8 32"#,
    r#"8 32"#,
    r#",1,2,undefined,undefined,undefined,undefined,undefined,undefined 0 0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0 0 4"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
];

const RECEIVERS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
attempt(function () { return new DataView(new ArrayBuffer(2)).reduce(function () {}) });
attempt(function () { return new DataView(new ArrayBuffer(2)).reduceRight() });
attempt(function () { return new ArrayBuffer(2).reduce(function () {}, 0) });
attempt(function () { return ({}).reduceRight(function () {}) });
attempt(function () { return 'abc'.reduce(function () {}) });
attempt(function () { return [1, 2, 3].reduce(function (s, x) { return s + x }) });
attempt(function () { return [1, 2, 3].reduceRight(function (s, x) { return s + x }, '') });
attempt(function () { return [, 5, ,].reduce(function (s, x) { return s + x }) });
let a = new Uint8Array([4, 5]);
a.constructor = 5;
print(a.reduce(function (s, x) { return s + x }), a.reduceRight(function (s, x) { return s + x }, 1));
let b = new Uint8Array([4, 5]);
b.reduce = function () { return 'own reduce' };
b.reduceRight = 7;
print(b.reduce(function () {}));
attempt(function () { return b.reduceRight(function () {}) });"#;

const RECEIVERS_OUT: [&str; 11] = [
    r#"TypeError: new DataView(new ArrayBuffer(2)).reduce is not a function. (In 'new DataView(new ArrayBuffer(2)).reduce(function () {})', 'new DataView(new ArrayBuffer(2)).reduce' is undefined)"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).reduceRight is not a function. (In 'new DataView(new ArrayBuffer(2)).reduceRight()', 'new DataView(new ArrayBuffer(2)).reduceRight' is undefined)"#,
    r#"TypeError: new ArrayBuffer(2).reduce is not a function. (In 'new ArrayBuffer(2).reduce(function () {}, 0)', 'new ArrayBuffer(2).reduce' is undefined)"#,
    r#"TypeError: ({}).reduceRight is not a function. (In '({}).reduceRight(function () {})', '({}).reduceRight' is undefined)"#,
    r#"TypeError: 'abc'.reduce is not a function. (In ''abc'.reduce(function () {})', ''abc'.reduce' is undefined)"#,
    r#"6"#,
    r#"321"#,
    r#"5"#,
    r#"9 10"#,
    r#"own reduce"#,
    r#"TypeError: b.reduceRight is not a function. (In 'b.reduceRight(function () {})', 'b.reduceRight' is 7)"#,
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
    assert!(expected.len() > 1000, "{} lines", expected.len());
}

#[test]
fn folds_pass_the_accumulator_and_start_where_the_native_shell_does() {
    assert_eq!(lines(FOLDS), FOLDS_OUT);
}

/// An explicit initial value, even `undefined`, is used; a missing one is the first (or last)
/// element, and an empty array without one is refused before any callback runs. The callback is
/// checked before the length.
#[test]
fn empty_arrays_and_missing_initial_values_are_checked_in_native_order() {
    assert_eq!(lines(EMPTY), EMPTY_OUT);
}

#[test]
fn live_mutations_are_seen_as_the_native_shell_sees_them() {
    assert_eq!(lines(MUTATION), MUTATION_OUT);
}

#[test]
fn callbacks_may_call_the_methods_again() {
    assert_eq!(lines(REENTRANT), REENTRANT_OUT);
}

/// The length is read once and what a shrinking buffer has taken away reads as `undefined`. A
// A buffer that was transferred detaches its views, and the folds refuse them before the callback
// is looked at.
const DETACHED: &str = r#"var b = new ArrayBuffer(8); var a = new Uint8Array(b); b.transfer();
try { a.reduce(function () {}, 0) } catch (e) { print(e.name, e.message) }
var c = new ArrayBuffer(8); var d = new Uint8Array(c); c.transferToFixedLength();
try { d.reduceRight(function () {}) } catch (e) { print(e.name, e.message) }
try { d.reduce(1) } catch (e) { print(e.name, e.message) }"#;
const DETACHED_OUT: [&str; 3] = [
    r#"TypeError Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
];

#[test]
fn detached_views_are_refused_before_the_callback_is_looked_at() {
    assert_eq!(lines(DETACHED), DETACHED_OUT);
}

/// seed is read before the first callback, so a resize in a later callback cannot change it. A
/// view that is out of bounds is refused before the callback is looked at.
#[test]
fn resizing_and_invalid_views_follow_the_native_order() {
    assert_eq!(lines(INVALID), INVALID_OUT);
}

#[test]
fn receivers_callbacks_and_own_properties_are_checked_like_the_native_shell() {
    assert_eq!(lines(RECEIVERS), RECEIVERS_OUT);
}

/// The callbacks are bytecode, so a fold that never ends spends the instruction budget, with or
/// without an initial value and in both directions.
#[test]
fn the_folds_consume_the_instruction_budget() {
    for body in [
        "reduce(function (s) { return s }, 0)",
        "reduce(function (s) { return s })",
        "reduceRight(function (s) { return s }, 0)",
        "reduceRight(function (s) { return s })",
    ] {
        let source = format!("new Uint8Array(1 << 20).{body}");
        let result = script(&source).execute_value(1_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The folds make no result array, so they reserve nothing: with the realm filled to its limit
/// they still run, and one more allocation is what fails.
#[test]
fn the_folds_reserve_no_storage() {
    let full = r"var small = new Uint8Array([1, 2, 3, 4]);
          var keep = [];
          for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24));
          keep.push(new Uint8Array((1 << 24) - 4));";
    let out = lines(&format!(
        r"{full}
          var total = 0;
          for (var i = 0; i < 500; ++i) {{
              total += small.reduce(function (s, x) {{ return s + x }}, 0);
              total += small.reduceRight(function (s, x) {{ return s + x }});
          }}
          print(keep.length, total);"
    ));
    assert_eq!(out, ["8 10000"]);
    let result = script(&format!(
        r"{full}
          small.reduce(function (s, x) {{ return s + x }});
          new Uint8Array(1)"
    ))
    .execute_value(10_000_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
}

#[test]
fn inherited_typed_methods() {
    for (source, expected) in [
        (
            "print(new Uint8Array([1, 2, 3]).reduce(...[function (s, x) { return s + x }, 10]))",
            "16",
        ),
        ("print(typeof new Uint8Array(2).reduce)", "function"),
        ("print(typeof new Uint8Array(2).reduceRight)", "function"),
        (
            "Object.prototype.reduce = function () { return 'polluted' }; print(new Uint8Array(3).reduce(function () { return 1 }, 0))",
            "1",
        ),
        (
            "Object.prototype.reduceRight = function () { return 'polluted' }; print(new Uint8Array(3).reduceRight(function () { return 1 }, 0))",
            "1",
        ),
        (
            "let a = new Uint8Array(3); a.constructor = 5; try { a.map(function () { return 1 }) } catch (e) { print(e.name) }",
            "TypeError",
        ),
        (
            "var f = new Uint8Array([1, 2, 3]).reduce; print(typeof f)",
            "function",
        ),
        (
            "print(new Uint8Array([1, 2, 3]).reduce.call(new Uint8Array([4, 5]), function (s, x) { return s + x }))",
            "9",
        ),
        (
            "try { new Uint8Array(2).flatMap(function () {}) } catch (e) { print(e.name) }",
            "TypeError",
        ),
    ] {
        assert_eq!(lines(source).join("\n"), expected, "{source}");
    }
}

/// Nothing is refused any more: a typed array has no `flatMap`, which is a `TypeError` as
/// natively, and is one of the programs above.
const REFUSED: [&str; 0] = [];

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
        "jsc_rs_typed_reduce_{}_{number}.js",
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
        (FOLDS, &FOLDS_OUT[..]),
        (EMPTY, &EMPTY_OUT[..]),
        (MUTATION, &MUTATION_OUT[..]),
        (REENTRANT, &REENTRANT_OUT[..]),
        (INVALID, &INVALID_OUT[..]),
        (DETACHED, &DETACHED_OUT[..]),
        (RECEIVERS, &RECEIVERS_OUT[..]),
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
