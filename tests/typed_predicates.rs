// SPDX-License-Identifier: BSD-3-Clause
//! `every`, `some`, `find`, `findIndex`, `findLast` and `findLastIndex` of the numeric typed
//! arrays in compiled scripts. They share the loop of `forEach`, `map` and `filter`: callbacks
//! are ordinary bytecode, the length is read once, no index is skipped, and an element that a
//! shrinking resizable buffer has taken away reads as `undefined`. A search ends at the first
//! callback that decides it. Early exit, mutation, reentrancy, invalid views and receivers are
//! compared with the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_predicates -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_predicates/corpus.js");
const GOLDEN: &str = include_str!("typed_predicates/corpus.golden");

const SEARCHES: &str = r#"let a = new Uint8Array([5, 6, 7, 8, 9]);
print(a.every(function (x) { return x > 4 }), a.every(function (x) { return x > 6 }));
print(a.some(function (x) { return x > 8 }), a.some(function (x) { return x > 9 }));
print(a.find(function (x) { return x > 6 }), a.find(function (x) { return x > 90 }));
print(a.findIndex(function (x) { return x > 6 }), a.findIndex(function (x) { return x > 90 }));
print(a.findLast(function (x) { return x < 9 }), a.findLast(function (x) { return x > 90 }));
print(a.findLastIndex(function (x) { return x < 9 }), a.findLastIndex(function (x) { return x > 90 }));
let empty = new Float32Array(0);
print(empty.every(function () { return false }), empty.some(function () { return true }), empty.find(function () { return true }), empty.findIndex(function () { return true }), empty.findLast(function () { return true }), empty.findLastIndex(function () { return true }));
let order = [];
a.find(function (x, i, o) { order.push(i + ':' + x + ':' + (o === a)); return x === 7 });
a.findLast(function (x, i, o) { order.push(i + ':' + x + ':' + (o === a)); return x === 7 });
print(order.join());
let n = 0;
a.every(function () { n++; return n < 3 });
a.some(function () { n++; return n === 5 });
a.findIndex(function () { n++; return true });
a.findLastIndex(function () { n++; return true });
print(n);
let results = [];
a.some(function () { results.push(typeof this + this.k); return false }, {k: 1});
a.find(function () { 'use strict'; results.push(String(this)); return false });
a.findLast(function () { 'use strict'; results.push(String(this)); return true }, null);
print(results.join());
print(new Float64Array([NaN, 0, -0]).findIndex(function (x) { return x !== x }), new Float64Array([NaN, 0, -0]).find(function (x) { return 1 / x < 0 }), new Float64Array([NaN, 0, -0]).findLast(function (x) { return x === 0 }));
print(new Uint8Array([1, 2, 3]).some(x => x === 2), new Uint8Array([1, 2, 3]).findLastIndex(x => x < 3));"#;

const SEARCHES_OUT: [&str; 12] = [
    r#"true false"#,
    r#"true false"#,
    r#"7 undefined"#,
    r#"2 -1"#,
    r#"8 undefined"#,
    r#"3 -1"#,
    r#"true false undefined -1 undefined -1"#,
    r#"0:5:true,1:6:true,2:7:true,4:9:true,3:8:true,2:7:true"#,
    r#"7"#,
    r#"object1,object1,object1,object1,object1,undefined,undefined,undefined,undefined,undefined,null"#,
    r#"0 0 0"#,
    r#"true 1"#,
];

const MUTATION: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
print(a.find(function (x, i, o) { o[i] = 99; return i === 1 }), a);
let b = new Uint8Array([1, 2, 3, 4]);
print(b.findLast(function (x, i, o) { o[0] = 50; o[i] = x + 10; return i === 2 }), b);
let c = new Uint8Array([1, 2, 3, 4]);
print(c.findIndex(function (x, i, o) { o[(i + 1) % 4] = 70; return x > 60 }), c);
let d = new Uint8Array([1, 2, 3, 4]);
let seen = [];
d.every(function (x, i, o) { seen.push(x); o[3] = 0; return true });
print(seen.join(), d);
let e = new Uint8Array([1, 2, 3, 4]);
let backward = [];
e.findLast(function (x, i, o) { backward.push(x); o[0] = 40; return false });
e.some(function (x, i, o) { backward.push(x); o[3] = 41; return false });
print(backward.join(), e);
let f = new Uint8Array([10, 20, 30]);
print(f.some(function (x, i, o) { o[i] = 0; return x === 30 }), f);
let g = new Float32Array([1.5, 2.5]);
print(g.find(function (x) { return x > 2 }), g.findLastIndex(function (x) { return x > 1 }));"#;

const MUTATION_OUT: [&str; 7] = [
    r#"2 99,99,3,4"#,
    r#"3 50,2,13,14"#,
    r#"1 1,70,70,4"#,
    r#"1,2,3,0 1,2,3,0"#,
    r#"4,3,2,40,40,2,3,41 40,2,3,41"#,
    r#"true 0,0,0"#,
    r#"2.5 1"#,
];

const REENTRANT: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
let out = [];
print(a.some(function (x, i) { out.push(a.every(function (y) { return y >= x })); return i === 2 }), out.join());
let depth = 0, deepest = 0;
function walk(arr) {
    return arr.find(function (x) {
        if (depth < 3) { depth++; deepest = Math.max(deepest, depth); walk(arr); depth-- }
        return false;
    });
}
print(walk(a), deepest, depth);
let log = [];
print(a.findIndex(function (x, i) {
    log.push('outer' + i);
    a.findLastIndex(function (y, j) { log.push('inner' + j); return j === 2 });
    return i === 1;
}), log.join());
let s = a.subarray(1, 3);
print(a.every(function (x, i) { return s.some(function (y) { return y === x }) || i === 0 || i === 3 }));
print(a.some(function (x) { return a.filter(function (y) { return y === x }).length !== 1 }), a.find(function (x) { return a.map(function (y) { return y * 2 })[0] === 2 && x === 3 }));
let thrown = [];
try {
    a.find(function (x, i) { thrown.push('o' + i); a.some(function (y, j) { thrown.push('i' + j); if (j === 1) throw new Error('inner'); return false }); return false });
} catch (e) { thrown.push(e.message) } finally { thrown.push('finally') }
print(thrown.join());
let shared = new ArrayBuffer(4);
let u8 = new Uint8Array(shared), u16 = new Uint16Array(shared);
u8.set([1, 2, 3, 4]);
print(u8.some(function (x, i) { u16[0] = 0x0909; return i === 1 && x === 9 }), u8);
print(u16.findLast(function (x, i) { u8[0] = 0; u8[1] = 0; return false }), u16);
let counter = 0;
function recur(arr) { counter++; return counter > 5 ? true : arr.every(function () { return recur(arr) }) }
print(recur(new Uint8Array(2)), counter);"#;

const REENTRANT_OUT: [&str; 9] = [
    r#"true true,false,false"#,
    r#"undefined 3 0"#,
    r#"1 outer0,inner3,inner2,outer1,inner3,inner2"#,
    r#"true"#,
    r#"false 3"#,
    r#"o0,i0,i1,inner,finally"#,
    r#"true 9,9,3,4"#,
    r#"undefined 0,1027"#,
    r#"true 11"#,
];

const INVALID: &str = r#"let rb = new ArrayBuffer(8, {maxByteLength: 32});
let t = new Uint8Array(rb), fixed = new Uint8Array(rb, 2, 4), off = new Uint8Array(rb, 6);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
function reset() { rb.resize(8); t.set([1, 2, 3, 4, 5, 6, 7, 8]) }
reset();
let seen = [];
t.find(function (x, i) { if (i === 1) rb.resize(3); seen.push(x); return false });
print(seen.join(), t.length);
reset();
print(t.findIndex(function (x, i) { if (i === 1) rb.resize(3); return x === undefined }));
reset();
print(t.find(function (x, i) { if (i === 1) rb.resize(3); return i === 4 }), t.length);
reset();
let back = [];
t.findLast(function (x, i) { if (i === 5) rb.resize(3); back.push(x); return false });
print(back.join());
reset();
print(t.findLastIndex(function (x, i) { if (i === 6) rb.resize(2); return x === undefined }));
reset();
print(t.every(function (x, i) { if (i === 1) rb.resize(3); return x !== undefined }), t.some(function (x, i) { if (i === 1) rb.resize(16); return x === 9 }), t.length);
reset();
let steps = 0;
t.some(function (x, i) { steps++; if (i === 0) rb.resize(32); return false });
print(steps, t.length);
rb.resize(3);
attempt(function () { return fixed.every(function () { return true }) });
attempt(function () { return fixed.some(function () { return true }) });
attempt(function () { return fixed.find(function () { return true }) });
attempt(function () { return fixed.findIndex(function () { return true }) });
attempt(function () { return fixed.findLast(function () { return true }) });
attempt(function () { return fixed.findLastIndex(function () { return true }) });
attempt(function () { return fixed.every(1) });
attempt(function () { return off.some() });
attempt(function () { return off.find(null) });
rb.resize(8);
print(fixed.every(function (x) { return x > 0 }), off.length, fixed.findIndex(function (x) { return x === 5 }));
let tracking = new Uint8Array(rb, 4);
rb.resize(2);
attempt(function () { return tracking.findLast(function () { return true }) });
attempt(function () { return tracking.findLastIndex(5) });"#;

const INVALID_OUT: [&str; 19] = [
    r#"1,2,3,,,,, 3"#,
    r#"3"#,
    r#"undefined 3"#,
    r#"8,7,6,,,3,2,1"#,
    r#"5"#,
    r#"false false 16"#,
    r#"8 32"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"false 2 -1"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
];

const RECEIVERS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let a = new Uint8Array([1, 2, 3]);
attempt(function () { return a.every() });
attempt(function () { return a.every('nope') });
attempt(function () { return a.every({}) });
attempt(function () { return a.some() });
attempt(function () { return a.some('nope') });
attempt(function () { return a.some({}) });
attempt(function () { return a.find() });
attempt(function () { return a.find('nope') });
attempt(function () { return a.find({}) });
attempt(function () { return a.findIndex() });
attempt(function () { return a.findIndex('nope') });
attempt(function () { return a.findIndex({}) });
attempt(function () { return a.findLast() });
attempt(function () { return a.findLast('nope') });
attempt(function () { return a.findLast({}) });
attempt(function () { return a.findLastIndex() });
attempt(function () { return a.findLastIndex('nope') });
attempt(function () { return a.findLastIndex({}) });
attempt(function () { return new DataView(new ArrayBuffer(2)).every(function () {}) });
attempt(function () { return new DataView(new ArrayBuffer(2)).find() });
attempt(function () { return new ArrayBuffer(2).findIndex(function () {}) });
attempt(function () { return ({}).some(function () {}) });
attempt(function () { return 'abc'.findLast(function () {}) });
attempt(function () { return [1, 2, 3].find(function (x) { return x > 1 }) });
attempt(function () { return [1, 2, 3].findLastIndex(function (x) { return x > 1 }) });
attempt(function () { return [1, , 3].every(function (x) { return x !== undefined }) });
a.constructor = 5;
print(a.every(function (x) { return x > 0 }), a.some(function (x) { return x > 2 }), a.find(function (x) { return x > 1 }), a.findIndex(function (x) { return x > 1 }), a.findLast(function (x) { return x > 1 }), a.findLastIndex(function (x) { return x > 1 }));
let b = new Uint8Array([4, 5]);
b.every = function () { return 'own every' };
b.find = 7;
print(b.every(function () {}), b.some(function (x) { return x === 5 }));
attempt(function () { return b.find(function () {}) });"#;

const RECEIVERS_OUT: [&str; 29] = [
    r#"TypeError: TypedArray.prototype.every callback must be a function"#,
    r#"TypeError: TypedArray.prototype.every callback must be a function"#,
    r#"TypeError: TypedArray.prototype.every callback must be a function"#,
    r#"TypeError: TypedArray.prototype.some callback must be a function"#,
    r#"TypeError: TypedArray.prototype.some callback must be a function"#,
    r#"TypeError: TypedArray.prototype.some callback must be a function"#,
    r#"TypeError: TypedArray.prototype.find callback must be a function"#,
    r#"TypeError: TypedArray.prototype.find callback must be a function"#,
    r#"TypeError: TypedArray.prototype.find callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLast callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLast callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLast callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLastIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLastIndex callback must be a function"#,
    r#"TypeError: TypedArray.prototype.findLastIndex callback must be a function"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).every is not a function. (In 'new DataView(new ArrayBuffer(2)).every(function () {})', 'new DataView(new ArrayBuffer(2)).every' is undefined)"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).find is not a function. (In 'new DataView(new ArrayBuffer(2)).find()', 'new DataView(new ArrayBuffer(2)).find' is undefined)"#,
    r#"TypeError: new ArrayBuffer(2).findIndex is not a function. (In 'new ArrayBuffer(2).findIndex(function () {})', 'new ArrayBuffer(2).findIndex' is undefined)"#,
    r#"TypeError: ({}).some is not a function. (In '({}).some(function () {})', '({}).some' is undefined)"#,
    r#"TypeError: 'abc'.findLast is not a function. (In ''abc'.findLast(function () {})', ''abc'.findLast' is undefined)"#,
    r#"2"#,
    r#"2"#,
    r#"true"#,
    r#"true true 2 1 3 2"#,
    r#"own every true"#,
    r#"TypeError: b.find is not a function. (In 'b.find(function () {})', 'b.find' is 7)"#,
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
    assert!(expected.len() > 1500, "{} lines", expected.len());
}

#[test]
fn searches_answer_and_stop_where_the_native_shell_does() {
    assert_eq!(lines(SEARCHES), SEARCHES_OUT);
}

/// A search returns the element its callback was given, and `findLast` walks backward.
#[test]
fn live_mutations_are_seen_as_the_native_shell_sees_them() {
    assert_eq!(lines(MUTATION), MUTATION_OUT);
}

#[test]
fn callbacks_may_call_the_methods_again() {
    assert_eq!(lines(REENTRANT), REENTRANT_OUT);
}

/// The length is read once. Elements a shrinking buffer has taken away read as `undefined`, a
/// view that is out of bounds is refused before the callback is looked at, and the callback is
/// checked next.
#[test]
fn resizing_and_invalid_views_follow_the_native_order() {
    assert_eq!(lines(INVALID), INVALID_OUT);
}

#[test]
fn receivers_callbacks_and_own_properties_are_checked_like_the_native_shell() {
    assert_eq!(lines(RECEIVERS), RECEIVERS_OUT);
}

/// The callbacks are bytecode, so a search that never decides spends the instruction budget.
#[test]
fn the_searches_consume_the_instruction_budget() {
    for body in [
        "every(function () { return true })",
        "some(function () { return false })",
        "find(function () { return false })",
        "findIndex(function () { return false })",
        "findLast(function () { return false })",
        "findLastIndex(function () { return false })",
    ] {
        let source = format!("new Uint8Array(1 << 20).{body}");
        let result = script(&source).execute_value(1_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The searches make no result, so they reserve nothing: a realm that is full still runs them,
/// and running them many times leaves the storage budget as it was.
#[test]
fn the_searches_reserve_no_storage() {
    let out = lines(
        r#"var big = new Uint8Array(1 << 24);
           for (var i = 0; i < 200; ++i) {
               big.every(function () { return false });
               big.some(function () { return true });
               big.find(function () { return true });
               big.findIndex(function () { return true });
               big.findLast(function () { return true });
               big.findLastIndex(function () { return true });
           }
           var keep = [];
           for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24));
           print(keep.length, big.some(function () { return true }));"#,
    );
    assert_eq!(out, ["7 true"]);
    // The limit is the one the typed arrays always had: one more buffer does not fit.
    let result = script(
        r"var keep = [];
          for (var i = 0; i < 9; ++i) keep.push(new Uint8Array(1 << 24));
          keep[0].some(function () { return true })",
    )
    .execute_value(10_000_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 12] = [
    "print(typeof new Uint8Array(2).every)",
    "print(typeof new Uint8Array(2).findLastIndex)",
    // `map` and `filter` still create their result through the species constructor.
    "let a = new Uint8Array(3); a.constructor = 5; try { a.map(function () { return 1 }) } catch (e) { print(e.name) }",
    "let a = new Uint8Array(3); a.constructor = undefined; print(a.filter(function () { return true }).length)",
    // A method of Object.prototype is not on the typed array's own prototype chain natively.
    "Object.prototype.every = function () { return 'polluted' }; print(new Uint8Array(3).every(function () { return true }))",
    "Object.prototype.find = function () { return 'polluted' }; print(new Uint8Array([1, 2]).find(function (x) { return x > 1 }))",
    "Object.prototype.findLast = function () { return 'polluted' }; print(new Uint8Array([1, 2]).findLast(function (x) { return x > 1 }))",
    // `reduce`, `reduceRight` and `flatMap` are still not implemented for typed arrays.
    "print(new Uint8Array([3, 1, 2]).reduce(function (s, x) { return s + x }, 0))",
    "print(new Uint8Array([3, 1, 2]).reduceRight(function (s, x) { return s + x }, 0))",
    "try { new Uint8Array(2).flatMap(function () {}) } catch (e) { print(e.name) }",
    // A sloppy function boxes a primitive thisArg.
    "new Uint8Array(1).find(function () { print(typeof this); return true }, 5)",
    "new Uint8Array(1).some(function () { print(typeof this); return true }, 'text')",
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
        "jsc_rs_typed_predicates_{}_{number}.js",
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
        (MUTATION, &MUTATION_OUT[..]),
        (REENTRANT, &REENTRANT_OUT[..]),
        (INVALID, &INVALID_OUT[..]),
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
