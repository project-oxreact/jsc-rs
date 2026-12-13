// SPDX-License-Identifier: BSD-3-Clause
//! `sort(comparator)` and `toSorted(comparator)` of the typed arrays, Number and BigInt, with a
//! comparator that is a function. The compiler lowers the call to a loop of ordinary bytecode,
//! so the comparator shares the call stack, the exception handlers and the instruction budget
//! of the script, and the sort itself (`jsc_rs::typed_sort`) asks that loop for each
//! comparison, in the order of the pinned engine's stable sort: a binary insertion sort for a
//! short input and Powersort for a long one. A comparator with side effects, or one that is
//! not a consistent order, therefore sees and gets what the pinned shell gives.
//!
//! The sort works on a snapshot and writes it back at the end: a comparator that throws
//! leaves the view as it was, a write the comparator makes is overwritten, a detach means
//! nothing is written, and a resize means as much as still fits is. Only a result below zero
//! puts the first element first, a boolean result is special-cased the other way round, and
//! the rest is converted to a Number. The snapshot and the working set are reserved against
//! the realm like a buffer of twice the size. All of it is compared with the pinned native
//! shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test typed_comparators -- --include-ignored
//! ```
//!
//! Not covered here: a comparator whose result is an object with its own `valueOf`, which
//! converts through user code, a method read as a value, and `Object.prototype` replacements of
//! these names. They are refused.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_comparators/corpus.js");
const GOLDEN: &str = include_str!("typed_comparators/corpus.golden");

const CALLS: &str = r#"// The comparator is called with two elements, a Number or a BigInt, and an undefined `this`,
// in the order of the pinned engine's stable sort: a binary insertion sort for a short input,
// runs and merges for a long one. A comparator with side effects sees those calls.
var log = [];
var a = new Uint8Array([5, 3, 9, 1, 7, 2]);
var r = a.sort(function (x, y) { log.push(x + ':' + y); return x - y });
print(a, r === a, log.length);
print(log.join(' '));
log = [];
var b = new Int16Array([4, 2, 8, 6, 1, 3, 7, 5, 9, 0]);
b.sort(function (x, y) { log.push(x + ':' + y); return x - y });
print(b, log.length);
print(log.join(' '));
// Input that is already ordered, or reversed, is recognised as a run.
log = [];
var run = new Int32Array([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
run.sort(function (x, y) { log.push(x + ':' + y); return x - y });
print(log.join(' '));
log = [];
var down = new Int32Array([12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
down.sort(function (x, y) { log.push(x + ':' + y); return x - y });
print(down, log.join(' '));
// BigInts are handed over as BigInts, floats as Numbers, and -0 and NaN keep their identity.
var types = [];
new BigInt64Array([2n, 1n]).sort(function (x, y) { types.push(typeof x, typeof y); return 0 });
new Float64Array([2, 1]).sort(function (x, y) { types.push(typeof x, typeof y); return 0 });
print(types.join());
var seen = [];
new Float64Array([NaN, -0, 0, 1]).sort(function (x, y) { seen.push(1 / x + '/' + 1 / y + '/' + (x !== x)); return 0 });
print(seen.join(' '));
// `this` is undefined, and nothing else is passed.
var strict = [];
new Uint8Array([2, 1]).sort(function (x, y) { 'use strict'; strict.push(this === undefined, arguments.length); return 0 });
print(strict.join());
var sloppy = [];
new Uint8Array([2, 1]).sort(function (x, y) { sloppy.push(typeof this, arguments.length); return 0 });
print(sloppy.join());
// Fewer than two elements never call it.
var calls = 0;
var empty = new Uint8Array(0);
var one = new BigUint64Array(1);
print(empty.sort(function () { ++calls }) === empty, one.sort(function () { ++calls }) === one, calls);
print(empty.toSorted(function () { ++calls }).length, one.toSorted(function () { ++calls }).length, calls);"#;
const CALLS_OUT: [&str; 12] = [
    r#"1,2,3,5,7,9 true 9"#,
    r#"3:5 9:5 1:5 1:3 7:5 7:9 2:5 2:3 2:1"#,
    r#"0,1,2,3,4,5,6,7,8,9 23"#,
    r#"2:4 8:2 8:4 6:4 6:8 1:6 1:4 1:2 3:4 3:2 7:4 7:8 7:6 5:4 5:7 5:6 9:5 9:7 9:8 0:5 0:3 0:2 0:1"#,
    r#"2:1 3:2 4:3 5:4 6:5 7:6 8:7 9:8 10:9 11:10 12:11"#,
    r#"1,2,3,4,5,6,7,8,9,10,11,12 11:12 10:11 9:10 8:9 7:8 6:7 5:6 4:5 3:4 2:3 1:2"#,
    r#"bigint,bigint,number,number"#,
    r#"-Infinity/NaN/false Infinity/-Infinity/false 1/-Infinity/false 1/Infinity/false"#,
    r#"true,2"#,
    r#"object,2"#,
    r#"true true 0"#,
    r#"0 1 0"#,
];

const RESULTS: &str = r#"// Only a result below zero puts the first element first. A boolean is special-cased the other
// way round (false puts it first), the other results are converted to Numbers, and NaN and
// everything not below zero keep the order.
function show(label, result) {
    var a = new Uint8Array([3, 1, 2, 5, 4]);
    try {
        a.sort(function () { return result });
        print(label, a);
    } catch (e) {
        print(label, e.name + ': ' + e.message, a);
    }
}
show('true', true);
show('false', false);
show('undefined', undefined);
show('null', null);
show('NaN', NaN);
show('-0', -0);
show('zero', 0);
show('one', 1);
show('minus one', -1);
show('half', 0.5);
show('minus half', -0.5);
show('Infinity', Infinity);
show('-Infinity', -Infinity);
show('"-1"', '-1');
show('"1"', '1');
show('"abc"', 'abc');
show('empty string', '');
show('[]', []);
show('[-1]', [-1]);
show('Symbol', Symbol());
show('1n', 1n);
show('-1n', -1n);
// The result is converted in the middle of the sort; what was done before it is dropped.
var big = new BigInt64Array([3n, 1n, 2n]);
var n = 0;
try { big.sort(function (x, y) { return ++n == 2 ? Symbol() : x < y ? -1 : 1 }) } catch (e) { print(e.name, n, big) }
// A comparison that is a boolean sorts descending or ascending depending on what it answers.
print(new Uint8Array([3, 1, 2]).sort(function (x, y) { return x < y }));
print(new Uint8Array([3, 1, 2]).sort(function (x, y) { return x > y }));
print(new Uint8Array([3, 1, 2]).toSorted(function (x, y) { return y < x }));"#;
const RESULTS_OUT: [&str; 26] = [
    r#"true 3,1,2,5,4"#,
    r#"false 4,5,2,1,3"#,
    r#"undefined 3,1,2,5,4"#,
    r#"null 3,1,2,5,4"#,
    r#"NaN 3,1,2,5,4"#,
    r#"-0 3,1,2,5,4"#,
    r#"zero 3,1,2,5,4"#,
    r#"one 3,1,2,5,4"#,
    r#"minus one 4,5,2,1,3"#,
    r#"half 3,1,2,5,4"#,
    r#"minus half 4,5,2,1,3"#,
    r#"Infinity 3,1,2,5,4"#,
    r#"-Infinity 4,5,2,1,3"#,
    r#""-1" 4,5,2,1,3"#,
    r#""1" 3,1,2,5,4"#,
    r#""abc" 3,1,2,5,4"#,
    r#"empty string 3,1,2,5,4"#,
    r#"[] 3,1,2,5,4"#,
    r#"[-1] 4,5,2,1,3"#,
    r#"Symbol TypeError: Cannot convert a symbol to a number 3,1,2,5,4"#,
    r#"1n TypeError: Conversion from 'BigInt' to 'number' is not allowed. 3,1,2,5,4"#,
    r#"-1n TypeError: Conversion from 'BigInt' to 'number' is not allowed. 3,1,2,5,4"#,
    r#"TypeError 2 3,1,2"#,
    r#"3,2,1"#,
    r#"1,2,3"#,
    r#"1,2,3"#,
];

const CONSISTENCY: &str = r#"// A comparator that is not a consistent order still gets what the pinned engine gives, because
// the same comparisons are asked in the same order. Stable means that elements the comparator
// calls equal keep their order.
function hash(view) {
    var bytes = new Uint8Array(view.buffer, view.byteOffset, view.byteLength), h = 7;
    for (var i = 0; i < bytes.length; ++i) h = (h * 31 + bytes[i]) % 1000003;
    return h;
}
var seed = 12345;
function next() { seed = (seed * 1103515245 + 12345) % 2147483648; return seed }
function fill(view) { for (var i = 0; i < view.length; ++i) view[i] = next() % 61; return view }
var a = new Uint8Array(40);
for (var i = 0; i < a.length; ++i) a[i] = i * 7 % 40;
a.sort(function (x, y) { return (x >> 2) - (y >> 2) });
print(a);
var always = [-1, 1, 0];
for (var k = 0; k < always.length; ++k) {
    var v = fill(new Uint8Array(40));
    var calls = 0;
    v.sort(function () { ++calls; return always[k] });
    print('constant', always[k], hash(v), calls);
}
var v = fill(new Uint8Array(40));
var c = 0;
v.sort(function () { return ++c % 2 ? -1 : 1 });
print('alternating', hash(v), c);
v = fill(new Uint8Array(130));
c = 0;
v.sort(function () { return ++c % 3 == 0 ? -1 : 1 });
print('every third', hash(v), c);
v = fill(new Uint8Array(130));
c = 0;
v.sort(function () { return next() % 3 - 1 });
print('random', hash(v), c);
var f = new Float64Array(70);
for (var i = 0; i < f.length; ++i) f[i] = (next() % 61) / 4;
var descending = f.toSorted(function (x, y) { return y - x });
print(descending[0], descending[69], hash(descending));"#;
const CONSISTENCY_OUT: [&str; 8] = [
    r#"0,2,1,3,7,4,6,5,9,11,8,10,14,13,15,12,16,18,17,19,21,23,20,22,25,27,24,26,28,30,29,31,35,32,34,33,37,39,36,38"#,
    r#"constant -1 118732 39"#,
    r#"constant 1 104665 39"#,
    r#"constant 0 513376 39"#,
    r#"alternating 321137 156"#,
    r#"every third 347954 685"#,
    r#"random 968945 0"#,
    r#"14.75 0 58832"#,
];

const EFFECTS: &str = r#"// The sort works on a snapshot taken before the first comparison, and writes it back at the
// end. A comparator that throws leaves the view alone, one that writes to the view has the write
// overwritten, and one that detaches or resizes the buffer changes how much is written back.
function show(label, f) {
    try { print(label, f()) } catch (e) { print(label, e.name + ': ' + e.message) }
}
var a = new Uint8Array([5, 3, 4, 1, 2, 9, 8, 7, 6, 0]);
var n = 0;
show('throws', function () { return a.sort(function (x, y) { if (n++ == 3) throw new RangeError('stop ' + n); return x - y }) });
print(a, n);
var r = 'unset';
show('copy throws', function () { r = a.toSorted(function () { throw new TypeError('copy') }) });
print(r);
// Writes while sorting are not seen by the sort, and lost.
var w = new Uint8Array([5, 3, 4, 1, 2, 9, 8, 7]);
var seen = [];
w.sort(function (x, y) { seen.push(w + ''); w[0] = 99; return x - y });
print(w, seen[0], seen[seen.length - 1]);
var c = new Uint8Array([5, 3, 4, 1]);
var sorted = c.toSorted(function (x, y) { c[0] = 99; return x - y });
print(c, sorted);
// The sort of another view, even of the same one, is independent.
var m = new Int8Array([5, 3, 4, 1, 2]);
var depth = 0;
m.sort(function (x, y) { if (depth++ == 0) m.sort(function (p, q) { return q - p }); return x - y });
print(m, depth);
var inner = 'unset';
var o = new Int8Array([5, 3, 4]);
var outer = o.toSorted(function (x, y) { if (inner === 'unset') inner = o.toSorted(function (p, q) { return q - p }); return x - y });
print(outer, inner, o);
// A detach: the sort carries on with what it has, and writes nothing back.
var buffer = new ArrayBuffer(8);
var d = new Uint8Array(buffer);
d.set([8, 7, 6, 5, 4, 3, 2, 1]);
var count = 0;
var back = d.sort(function (x, y) { if (count++ == 2) buffer.transfer(); return x - y });
print(back === d, d.length, buffer.detached, count);
var copyBuffer = new ArrayBuffer(8);
var e = new Uint8Array(copyBuffer);
e.set([8, 7, 6, 5, 4, 3, 2, 1]);
var kept = e.toSorted(function (x, y) { if (!copyBuffer.detached) copyBuffer.transfer(); return x - y });
print(kept, e.length);
// A shrink writes back what fits, a growth only what was sorted, and a view that no longer
// fits its buffer is left alone.
var shrink = new ArrayBuffer(8, { maxByteLength: 16 });
var s = new Uint8Array(shrink);
s.set([8, 7, 6, 5, 4, 3, 2, 1]);
var k = 0;
s.sort(function (x, y) { if (k++ == 2) shrink.resize(3); return x - y });
print(s, s.length, new Uint8Array(shrink));
var grow = new ArrayBuffer(8, { maxByteLength: 16 });
var g = new Uint8Array(grow);
g.set([8, 7, 6, 5, 4, 3, 2, 1]);
k = 0;
g.sort(function (x, y) { if (k++ == 2) grow.resize(12); return x - y });
print(g, g.length);
var fixed = new ArrayBuffer(8, { maxByteLength: 16 });
var f = new Uint8Array(fixed, 0, 8);
f.set([8, 7, 6, 5, 4, 3, 2, 1]);
k = 0;
var same = f.sort(function (x, y) { if (k++ == 2) fixed.resize(4); return x - y });
print(same === f, f.length, f.byteLength, new Uint8Array(fixed));
fixed.resize(8);
print(f);
var offset = new ArrayBuffer(8, { maxByteLength: 16 });
var t = new Uint8Array(offset, 2);
t.set([6, 5, 4, 3, 2, 1]);
k = 0;
t.sort(function (x, y) { if (k++ == 2) offset.resize(5); return x - y });
print(t, new Uint8Array(offset));"#;
const EFFECTS_OUT: [&str; 15] = [
    r#"throws RangeError: stop 4"#,
    r#"5,3,4,1,2,9,8,7,6,0 4"#,
    r#"copy throws TypeError: copy"#,
    r#"unset"#,
    r#"1,2,3,4,5,7,8,9 5,3,4,1,2,9,8,7 99,3,4,1,2,9,8,7"#,
    r#"99,3,4,1 1,3,4,5"#,
    r#"1,2,3,4,5 8"#,
    r#"3,4,5 5,4,3 5,3,4"#,
    r#"true 0 true 7"#,
    r#"1,2,3,4,5,6,7,8 0"#,
    r#"1,2,3 3 1,2,3"#,
    r#"1,2,3,4,5,6,7,8,0,0,0,0 12"#,
    r#"true 0 0 8,7,6,5"#,
    r#"8,7,6,5,0,0,0,0"#,
    r#"1,2,3 0,0,1,2,3"#,
];

const REFUSALS: &str = r#"// A view that is detached, or out of bounds, is refused before the comparator is called, and a
// comparator that is not a function is refused before the view is looked at.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ': ' + e.message) }
}
var calls = 0;
function compare(x, y) { ++calls; return x - y }
var buffer = new ArrayBuffer(8);
var detached = new Uint8Array(buffer);
buffer.transfer();
attempt(function () { detached.sort(compare); return 'sorted' });
attempt(function () { detached.toSorted(compare); return 'sorted' });
attempt(function () { return detached.sort(1) });
attempt(function () { return detached.toSorted(null) });
var resizable = new ArrayBuffer(8, { maxByteLength: 16 });
var out = new BigUint64Array(resizable, 0, 1);
resizable.resize(4);
attempt(function () { out.sort(compare); return 'sorted' });
attempt(function () { out.toSorted(compare); return 'sorted' });
print(calls);
var ok = new Uint8Array([3, 1, 2]);
attempt(function () { return ok.sort(compare, 1, 2) + '' });
attempt(function () { return ok.toSorted(compare, Symbol()) + '' });
print(calls > 0);
// An own method replaces the built-in, and so does an own property that is not a function.
var own = new Uint8Array([2, 1]);
own.sort = function () { return 'own sort' };
print(own.sort(compare));
var tagged = new Uint8Array([3, 1, 2]);
tagged.tag = 'x';
print(tagged.toSorted(compare).tag, tagged.tag);"#;
const REFUSALS_OUT: [&str; 12] = [
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"1,2,3"#,
    r#"1,2,3"#,
    r#"true"#,
    r#"own sort"#,
    r#"undefined x"#,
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
    assert!(expected.len() > 2500, "{} lines", expected.len());
}

#[test]
fn the_comparator_sees_the_calls_of_the_stable_sort() {
    assert_eq!(lines(CALLS), CALLS_OUT);
}

#[test]
fn only_a_result_below_zero_puts_the_first_element_first() {
    assert_eq!(lines(RESULTS), RESULTS_OUT);
}

#[test]
fn an_inconsistent_comparator_gets_what_the_pinned_engine_gives() {
    assert_eq!(lines(CONSISTENCY), CONSISTENCY_OUT);
}

#[test]
fn a_comparator_that_throws_or_changes_the_buffer_is_handled_as_natively() {
    assert_eq!(lines(EFFECTS), EFFECTS_OUT);
}

#[test]
fn bad_views_and_bad_comparators_are_refused_before_a_call() {
    assert_eq!(lines(REFUSALS), REFUSALS_OUT);
}

/// The comparator is script code, so an endless one is stopped by the instruction budget like
/// any other loop, and so is a long sort.
#[test]
fn comparators_consume_the_instruction_budget() {
    for body in [
        "a.sort(function () { for (;;) {} })",
        "a.toSorted(function () { for (;;) {} })",
        "a.sort(function (x, y) { return x - y })",
    ] {
        let source = format!(
            "var a = new Uint8Array(4096); for (var i = 0; i < 4096; ++i) a[i] = i; {body}"
        );
        let result = script(&source).execute_value(20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The sort reserves twice the size of the view, and gives it back when its object is
/// collected. A sort that is abandoned by a comparator that throws therefore costs nothing
/// in the end, and a sort that does not fit is refused, not answered.
#[test]
fn a_sort_reserves_storage_and_gives_it_back() {
    let out = lines(
        r#"var big = new Uint8Array(1 << 20);
           var thrown = 0;
           for (var i = 0; i < 200; ++i) {
               try { big.sort(function () { throw 1 }) } catch (e) { ++thrown }
               try { big.toSorted(function () { throw 1 }) } catch (e) { ++thrown }
           }
           print(thrown);"#,
    );
    assert_eq!(out, ["400"]);
    // 7 buffers of 16 MiB and one 2.5 KiB short of 16 MiB leave 2.5 KiB, of which a view of
    // 1 KiB takes one, and the sort of it needs two.
    let full = "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
                var last = new Uint8Array((1 << 24) - 2560); var v = new Uint8Array(1024); \
                v[0] = 9; v[1] = 4;";
    for body in [
        "v.sort(function (x, y) { return x - y })",
        "v.toSorted(function (x, y) { return x - y })",
    ] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // The same realm, once the last buffer is garbage: a sort fits, and gives its
    // reservation back so that the next one fits too.
    let out = lines(
        "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
         function waste() { var last = new Uint8Array((1 << 24) - 2560); return last.length } \
         waste(); var w = new Uint8Array(1024); w[0] = 9; w[1] = 4; \
         for (var round = 0; round < 3; ++round) { w.sort(function (x, y) { return x - y }); \
         w[0] = 9; w[1] = 4 } \
         print(w.sort(function (x, y) { return x - y })[1023], \
         w.toSorted(function (x, y) { return x - y })[1023])",
    );
    assert_eq!(out, ["9 9"]);
}

const MATH_CALLBACK: &str = "print(new Uint8Array(2).sort(Math.max) + '')";

#[test]
fn math_callback() {
    assert_eq!(lines(MATH_CALLBACK), ["0,0"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 7] = [
    // A result that is an object converts through its own methods.
    "print(new Uint8Array([3, 1, 2]).sort(function (x, y) { return { valueOf() { return x - y } } }) + '')",
    // The methods are no values, and a replacement on Object.prototype is not on the chain.
    "print(typeof new Uint8Array(2).sort)",
    "print(typeof new Uint8Array(2).toSorted)",
    "Object.prototype.sort = function () { return 'polluted' }; print(new Uint8Array([2, 1]).sort(function () { return 0 }) + '')",
    "Object.prototype.toSorted = function () { return 'polluted' }; print(new Uint8Array([2, 1]).toSorted(function () { return 0 }) + '')",
    "print(Uint8Array.prototype.sort.call(new Uint8Array([2, 1]), function () { return 0 }) + '')",
    "print(Uint8Array.prototype.toSorted.call(new Uint8Array([2, 1]), function () { return 0 }) + '')",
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
        "jsc_rs_typed_comparators_{}_{number}.js",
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
    assert_eq!(compare_with_native(MATH_CALLBACK), "0,0\n");
    for (program, expected) in [
        (CALLS, &CALLS_OUT[..]),
        (RESULTS, &RESULTS_OUT[..]),
        (CONSISTENCY, &CONSISTENCY_OUT[..]),
        (EFFECTS, &EFFECTS_OUT[..]),
        (REFUSALS, &REFUSALS_OUT[..]),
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
