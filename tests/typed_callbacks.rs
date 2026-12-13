// SPDX-License-Identifier: BSD-3-Clause
//! `forEach`, `map` and `filter` of the numeric typed arrays in compiled scripts: the callbacks
//! run as ordinary bytecode like the array methods' do, and the loop follows the typed array
//! rules (one length snapshot, no skipped indices, elements that have gone read as `undefined`,
//! results converted to the element type). Conversions, receiver checks, live mutation, resizing
//! and errors are compared with the pinned native shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_callbacks -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_callbacks/corpus.js");
const GOLDEN: &str = include_str!("typed_callbacks/corpus.golden");

const CONVERSIONS: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
print(a.map(function (x) { return x * 100 }));
print(a.map(function () { return '12' }), a.map(function () { return 'x' }), a.map(function () { return -1 }));
print(a.map(function () { return 1.9 }), a.map(function () { return null }), a.map(function () { return [7] }));
print(new Uint8ClampedArray([1, 2, 3]).map(function (x) { return x * 200 - 100 }));
print(new Float32Array([1, 2]).map(function (x) { return x / 3 }));
print(new Int16Array([1, 2]).map(function (x) { return x * 40000 }));
print(new Uint32Array([1, 2]).map(function (x) { return -x }));
print(new Float16Array([1.1, 2.2]).map(function (x) { return x * 3 }));
let r = a.map(function (x) { return x });
print(r === a, r.buffer === a.buffer, r.length, r.byteLength, r.byteOffset);
let o = new Uint16Array(new ArrayBuffer(16), 4, 3).map(function () { return 1 });
print(o.buffer.byteLength, o.byteOffset, o.length);
let t = a.subarray(1, 3).map(function (x) { return x * 2 });
print(t, t.byteOffset, t.buffer === a.buffer, a);
let zero = new Float64Array([-0]);
print(1 / zero.map(function (x) { return x })[0], 1 / zero.filter(function () { return true })[0]);"#;

const CONVERSIONS_OUT: [&str; 12] = [
    r#"100,200,44,144"#,
    r#"12,12,12,12 0,0,0,0 255,255,255,255"#,
    r#"1,1,1,1 0,0,0,0 7,7,7,7"#,
    r#"100,255,255"#,
    r#"0.3333333432674408,0.6666666865348816"#,
    r#"-25536,14464"#,
    r#"4294967295,4294967294"#,
    r#"3.298828125,6.59765625"#,
    r#"false false 4 4 0"#,
    r#"6 0 3"#,
    r#"4,6 0 false 1,2,3,4"#,
    r#"-Infinity -Infinity"#,
];

const FILTERING: &str = r#"let a = new Uint8Array([1, 2, 3, 4]);
let r = a.filter(function (x) { return x % 2 });
print(r, r.length, r.byteLength, r.byteOffset, r.buffer === a.buffer);
print(a.filter(function () { return false }).buffer.byteLength, a.filter(function () { return 'yes' }).length);
print(a.filter(function (x, i, o) { o[i] = 9; return true }), a);
let b = new Uint8Array([1, 2, 3, 4]);
print(b.filter(function (x, i, o) { o[(i + 1) % 4] = 50; return i < 3 }), b);
let bytes = new Uint8Array(16);
bytes.set([1, 0, 0xc0, 0x7f, 2, 0, 0x80, 0x7f, 0, 0, 0, 0x80, 1, 0, 0, 0]);
let f = new Float32Array(bytes.buffer, 0, 4);
print(new Uint8Array(f.filter(function () { return true }).buffer));
print(new Uint8Array(f.map(function (x) { return x }).buffer));
let n = new Uint8Array(new ArrayBuffer(32), 4, 6).filter(function (x, i) { return i > 3 });
print(n.length, n.byteOffset, n.buffer.byteLength);"#;

const FILTERING_OUT: [&str; 7] = [
    r#"1,3 2 2 0 false"#,
    r#"0 4"#,
    r#"1,2,3,4 9,9,9,9"#,
    r#"1,50,50 50,50,50,50"#,
    r#"1,0,192,127,2,0,128,127,0,0,0,128,1,0,0,0"#,
    r#"0,0,192,127,0,0,192,127,0,0,0,128,1,0,0,0"#,
    r#"2 0 2"#,
];

const EACH: &str = r#"let a = new Uint8Array([5, 6, 7]);
let seen = [];
print(a.forEach(function (x, i, o) { seen.push(x + ':' + i + ':' + (o === a)) }));
print(seen.join());
let other = [];
a.forEach(function () { other.push(this.k) }, {k: 9});
print(other.join());
let strict = [];
a.forEach(function () { 'use strict'; strict.push(String(this)) });
a.forEach(function () { 'use strict'; strict.push(String(this)) }, null);
print(strict.join());
let live = [];
let b = new Uint8Array([1, 2, 3, 4]);
b.forEach(function (x, i, o) { o[3] = 99; live.push(x) });
print(live.join(), b);
let n = 0;
new Uint8Array(0).forEach(function () { n++ });
a.forEach(function () { n++ }, 1, 2, 3);
print(n);
let nested = [];
a.forEach(function (x, i) { a.forEach(function (y, j) { if (i < 2 && j < 2) nested.push(x * y) }) });
print(nested.join());
print(a.map(function (x) { return a.filter(function (y) { return y < x }).length }));
let thrown = 0;
try { a.forEach(function (x, i) { thrown++; if (i === 1) throw new Error('stop at ' + x) }) } catch (e) { print(e.message, thrown) }"#;

const EACH_OUT: [&str; 9] = [
    r#"undefined"#,
    r#"5:0:true,6:1:true,7:2:true"#,
    r#"9,9,9"#,
    r#"undefined,undefined,undefined,null,null,null"#,
    r#"1,2,3,99 1,2,3,99"#,
    r#"3"#,
    r#"25,30,30,36"#,
    r#"0,1,2"#,
    r#"stop at 6 2"#,
];

const RESIZING: &str = r#"let rb = new ArrayBuffer(8, {maxByteLength: 32});
let t = new Uint8Array(rb), fixed = new Uint8Array(rb, 2, 4), off = new Uint8Array(rb, 6);
function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
function reset() { rb.resize(8); t.set([1, 2, 3, 4, 5, 6, 7, 8]) }
reset();
let seen = [];
t.forEach(function (x, i) { if (i === 1) rb.resize(3); seen.push(x) });
print(seen.join(), t.length);
reset();
print(t.filter(function (x, i) { if (i === 1) rb.resize(3); return true }));
reset();
print(t.map(function (x, i) { if (i === 1) rb.resize(3); return x }));
reset();
print(t.map(function (x, i) { if (i === 1) rb.resize(16); return x }));
reset();
let steps = 0;
t.forEach(function (x, i) { steps++; if (i === 0) rb.resize(32) });
print(steps, t.length);
reset();
let f = new Float32Array(rb, 0, 2);
print(f.filter(function (x, i) { if (i === 0) rb.resize(2); return true }));
rb.resize(3);
attempt(function () { return fixed.forEach(function () {}) });
attempt(function () { return fixed.map(function () {}) });
attempt(function () { return fixed.filter(function () {}) });
attempt(function () { return fixed.forEach(1) });
attempt(function () { return off.map() });
rb.resize(8);
print(fixed.length, off.length, fixed.map(function (x, i) { return i }));"#;

const RESIZING_OUT: [&str; 12] = [
    r#"1,2,3,,,,, 3"#,
    r#"1,2,3,0,0,0,0,0"#,
    r#"1,2,3,0,0,0,0,0"#,
    r#"1,2,3,4,5,6,7,8"#,
    r#"8 32"#,
    r#"1.539989614439558e-36,NaN"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"4 2 0,1,2,3"#,
];

const RECEIVERS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let a = new Uint8Array([1, 2]);
attempt(function () { return a.map() });
attempt(function () { return a.filter(undefined) });
attempt(function () { return a.forEach(null) });
attempt(function () { return a.map({}) });
attempt(function () { return a.forEach('callback') });
attempt(function () { return a.filter(5, 6) });
attempt(function () { return new DataView(new ArrayBuffer(2)).forEach(function () {}) });
attempt(function () { return new DataView(new ArrayBuffer(2)).map() });
attempt(function () { return new ArrayBuffer(2).filter(function () {}) });
attempt(function () { return ({}).map(function () {}) });
attempt(function () { return 'abc'.forEach(function () {}) });
attempt(function () { return [1, 2, 3].map(function (x) { return x * 2 }) + '' });
attempt(function () { return [1, 2, 3].filter(function (x) { return x > 1 }) + '' });
attempt(function () { return [1, , 3].map(function (x) { return x }).length });
let m = new Map([[1, 2]]), s = new Set([5]);
m.forEach(function (v, k) { print(k, v) });
s.forEach(function (v) { print(v) });
a.map = function () { return 'own map' };
a.forEach = function () { return 'own forEach' };
print(a.map(function () {}), a.forEach(function () {}));
print(a.filter(function (x) { return x > 1 }));
let b = new Uint8Array(2);
b.filter = 5;
attempt(function () { return b.filter(function () {}) });"#;

const RECEIVERS_OUT: [&str; 19] = [
    r#"TypeError: TypedArray.prototype.map callback must be a function"#,
    r#"TypeError: TypedArray.prototype.filter callback must be a function"#,
    r#"TypeError: TypedArray.prototype.forEach callback must be a function"#,
    r#"TypeError: TypedArray.prototype.map callback must be a function"#,
    r#"TypeError: TypedArray.prototype.forEach callback must be a function"#,
    r#"TypeError: TypedArray.prototype.filter callback must be a function"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).forEach is not a function. (In 'new DataView(new ArrayBuffer(2)).forEach(function () {})', 'new DataView(new ArrayBuffer(2)).forEach' is undefined)"#,
    r#"TypeError: new DataView(new ArrayBuffer(2)).map is not a function. (In 'new DataView(new ArrayBuffer(2)).map()', 'new DataView(new ArrayBuffer(2)).map' is undefined)"#,
    r#"TypeError: new ArrayBuffer(2).filter is not a function. (In 'new ArrayBuffer(2).filter(function () {})', 'new ArrayBuffer(2).filter' is undefined)"#,
    r#"TypeError: ({}).map is not a function. (In '({}).map(function () {})', '({}).map' is undefined)"#,
    r#"TypeError: 'abc'.forEach is not a function. (In ''abc'.forEach(function () {})', ''abc'.forEach' is undefined)"#,
    r#"2,4,6"#,
    r#"2,3"#,
    r#"3"#,
    r#"1 2"#,
    r#"5"#,
    r#"own map own forEach"#,
    r#"2"#,
    r#"TypeError: b.filter is not a function. (In 'b.filter(function () {})', 'b.filter' is 5)"#,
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
fn mapped_values_convert_to_the_element_type() {
    assert_eq!(lines(CONVERSIONS), CONVERSIONS_OUT);
}

/// `filter` keeps the element each callback was given, whatever the callback does to the source,
/// and copies its bits.
#[test]
fn filter_keeps_the_elements_it_was_handed() {
    assert_eq!(lines(FILTERING), FILTERING_OUT);
}

#[test]
fn for_each_passes_element_index_and_receiver() {
    assert_eq!(lines(EACH), EACH_OUT);
}

/// The length is read once. Elements a shrinking buffer has taken away read as `undefined`,
/// and a growing buffer adds none.
#[test]
fn the_loops_follow_a_resizable_buffer() {
    assert_eq!(lines(RESIZING), RESIZING_OUT);
}

#[test]
fn receivers_and_callbacks_are_checked_in_native_order() {
    assert_eq!(lines(RECEIVERS), RECEIVERS_OUT);
}

/// The callbacks are bytecode, so a typed array loop spends the script's instruction budget.
#[test]
fn the_loops_consume_the_instruction_budget() {
    for body in [
        "forEach(function () {})",
        "map(function () { return 1 })",
        "filter(function () { return true })",
    ] {
        let source = format!("new Uint8Array(1 << 20).{body}");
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
        r#"var big = new Uint8Array(1 << 24);
           for (var i = 0; i < 60; ++i) {
               try { big.map(function () { throw 0 }) } catch (e) {}
               try { big.filter(function () { throw 0 }) } catch (e) {}
           }
           print("churn ok");"#,
    );
    assert_eq!(out, ["churn ok"]);
    let full = "var keep = []; for (var i = 0; i < 8; ++i) keep.push(new Uint8Array(1 << 24));";
    for body in [
        "keep[0].map(function () { return 1 })",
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

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 17] = [
    "print(typeof new Uint8Array(2).map)",
    "print(typeof new Uint8Array(2).forEach)",
    // The species constructor would be user code.
    "let a = new Uint8Array(3); a.constructor = 5; try { a.map(function () { return 1 }) } catch (e) { print(e.name) }",
    "let a = new Uint8Array(3); a.constructor = undefined; print(a.filter(function () { return true }).length)",
    // A method of Object.prototype is not on the typed array's own prototype chain natively.
    "Object.prototype.map = function () { return 'polluted' }; print(new Uint8Array(3).map(function () { return 7 }) + '')",
    "Object.prototype.forEach = function () { print('polluted') }; new Uint8Array(2).forEach(function () { print('real') })",
    "Object.prototype.filter = function () { return 'polluted' }; print(new Uint8Array([1, 2]).filter(function (x) { return x > 1 }) + '')",
    // The other iteration methods are not implemented for typed arrays.
    "print(new Uint8Array([3, 1, 2]).every(function (x) { return x > 0 }))",
    "print(new Uint8Array([3, 1, 2]).some(function (x) { return x > 2 }))",
    "print(new Uint8Array([3, 1, 2]).find(function (x) { return x < 3 }))",
    "print(new Uint8Array([3, 1, 2]).findIndex(function (x) { return x < 3 }))",
    "print(new Uint8Array([3, 1, 2]).reduce(function (s, x) { return s + x }, 0))",
    // Converting the result of a callback that is an object needs its valueOf.
    "print(new Uint8Array(2).map(function () { return {valueOf: function () { return 3 }} }) + '')",
    // A sloppy function boxes a primitive thisArg.
    "new Uint8Array(1).forEach(function () { print(typeof this) }, 5)",
    "try { new Uint8Array(2).flatMap(function () {}) } catch (e) { print(e.name) }",
    "try { new Map().map(function () {}) } catch (e) { print(e.name) }",
    "try { new Set().filter(function () {}) } catch (e) { print(e.name) }",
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
        "jsc_rs_typed_callbacks_{}_{number}.js",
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
        (CONVERSIONS, &CONVERSIONS_OUT[..]),
        (FILTERING, &FILTERING_OUT[..]),
        (EACH, &EACH_OUT[..]),
        (RESIZING, &RESIZING_OUT[..]),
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
