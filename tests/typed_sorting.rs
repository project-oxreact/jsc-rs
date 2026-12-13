// SPDX-License-Identifier: BSD-3-Clause
//! The default `sort()` and `toSorted()` of the typed arrays, Number and BigInt, in compiled
//! scripts. The order is numeric: integer views by signed or unsigned value, float views with
//! `-0` before `+0` and every NaN last, and the BigInt views by their exact 64-bit value, never
//! through a double. A float view has its NaNs replaced by the canonical quiet NaN first, so a
//! payload written through another view does not survive. `sort` works in place and returns the
//! receiver. `toSorted` copies into a new view of the receiver's type over a buffer of its own,
//! which is never resizable, and reserves it against the realm like any other buffer. The
//! comparator is checked before the view is, so a comparator that is not a function or
//! `undefined` wins over a detached view, and a detached view or one a resize left out of bounds
//! is then a TypeError. All of it is compared with the pinned native shell. The live tests
//! need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test typed_sorting -- --include-ignored
//! ```
//!
//! Not covered here: a comparator that is a function, a method read as a value, and
//! `Object.prototype` replacements of these names. They are refused.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_sorting/corpus.js");
const GOLDEN: &str = include_str!("typed_sorting/corpus.golden");

const ORDER: &str = r#"// The default order is numeric, not the string order of Array.prototype.sort: -0 is before +0
// and NaN is after Infinity. Integer views order by signed or unsigned value.
function show(a) { print(a + '') }
show(new Int16Array([10, 9, 1, -100, 1000, -1, 0]).sort());
show(new Uint16Array([10, 9, 1, 65535, 1000, 256, 0]).sort());
show(new Int32Array([2147483647, -2147483648, 0, -1, 1]).sort());
show(new Uint32Array([4294967295, 2147483648, 2147483647, 0, 1]).sort());
show(new Uint8ClampedArray([300, -5, 128, 127, 1.5, 2.5]).sort());
show(new Float64Array([3, NaN, -0, 0, -Infinity, Infinity, -1.5, 1e-300, -1e300, NaN]).sort());
var z = new Float64Array([0, -0, 0, -0, -0, 0]).sort();
print(1 / z[0], 1 / z[1], 1 / z[2], 1 / z[3], 1 / z[4], 1 / z[5]);
var f = new Float32Array([0, -0, 1e-45, -1e-45, 3.4028234663852886e38, -3.4028234663852886e38]).sort();
show(f);
print(1 / f[2], 1 / f[3]);
var h = new Float16Array([65504, -65504, 6e-8, -6e-8, 0, -0, NaN, 1]).sort();
show(h);
print(1 / h[3], 1 / h[4]);
// BigInts are compared exactly: these differ only below the precision of a double.
var b = new BigInt64Array([2n ** 53n + 1n, 2n ** 53n, 2n ** 62n + 1n, 2n ** 62n, -(2n ** 62n) - 1n, -(2n ** 62n), 2n ** 63n - 1n, -(2n ** 63n)]).sort();
show(b);
var u = new BigUint64Array([2n ** 64n - 1n, 2n ** 64n - 2n, 2n ** 63n, 2n ** 63n - 1n, 2n ** 53n + 1n, 2n ** 53n, 0n]).sort();
show(u);
// A value stored from outside the range wraps first, and then is ordered as what it became.
show(new BigInt64Array([2n ** 63n, 2n ** 64n + 1n, -1n, 5n]).sort());
show(new BigUint64Array([-1n, -(2n ** 63n), 2n ** 64n, 5n]).sort());
// The same bytes sort differently as signed and unsigned.
var bytes = new Uint8Array([200, 100, 255, 0, 128, 127]);
var signed = new Int8Array(bytes.buffer);
signed.sort();
show(signed);
show(bytes);
bytes.sort();
show(signed);"#;
const ORDER_OUT: [&str; 18] = [
    r#"-100,-1,0,1,9,10,1000"#,
    r#"0,1,9,10,256,1000,65535"#,
    r#"-2147483648,-1,0,1,2147483647"#,
    r#"0,1,2147483647,2147483648,4294967295"#,
    r#"0,2,2,127,128,255"#,
    r#"-Infinity,-1e+300,-1.5,0,0,1e-300,3,Infinity,NaN,NaN"#,
    r#"-Infinity -Infinity -Infinity Infinity Infinity Infinity"#,
    r#"-3.4028234663852886e+38,-1.401298464324817e-45,0,0,1.401298464324817e-45,3.4028234663852886e+38"#,
    r#"-Infinity Infinity"#,
    r#"-65504,-5.960464477539063e-8,0,0,5.960464477539063e-8,1,65504,NaN"#,
    r#"Infinity 16777216"#,
    r#"-9223372036854775808,-4611686018427387905,-4611686018427387904,9007199254740992,9007199254740993,4611686018427387904,4611686018427387905,9223372036854775807"#,
    r#"0,9007199254740992,9007199254740993,9223372036854775807,9223372036854775808,18446744073709551614,18446744073709551615"#,
    r#"-9223372036854775808,-1,1,5"#,
    r#"0,5,9223372036854775808,18446744073709551615"#,
    r#"-128,-56,-1,0,100,127"#,
    r#"128,200,255,0,100,127"#,
    r#"0,100,127,-128,-56,-1"#,
];

const COPY: &str = r#"// sort works in place and returns the receiver. toSorted leaves the receiver alone and makes a
// view of the same type over a fixed-length buffer of its own, however the receiver is laid out.
function show(label, a) { print(label, a + '') }
var a = new Int16Array([5, -3, 9, 0, -3]);
var same = a.sort();
print(same === a, a.length, a.buffer === same.buffer);
show('a', a);
var b = new Int16Array([5, -3, 9, 0, -3]);
var r = b.toSorted();
print(r === b, r.buffer === b.buffer, r.length, r.byteLength, r.byteOffset, r.buffer.byteLength, r.buffer.resizable);
show('b', b);
show('r', r);
r[0] = 100;
show('b', b);
show('again', b.toSorted().toSorted());
// A view with an offset into a larger buffer sorts only its own elements.
var buffer = new ArrayBuffer(16);
var all = new Uint16Array(buffer);
all.set([9, 8, 7, 6, 5, 4, 3, 2]);
var middle = new Uint16Array(buffer, 4, 4);
middle.sort();
show('all', all);
var copy = middle.toSorted();
print(copy.byteOffset, copy.buffer.byteLength, copy.buffer === buffer);
show('copy', copy);
all.subarray(1, 5).sort();
show('all', all);
// Views of one buffer see each other's sort.
var wide = new Uint32Array(buffer);
var narrow = new Uint8Array(buffer);
wide.sort();
show('wide', wide);
show('narrow', narrow);
narrow.sort();
show('wide', wide);
// An empty and a one element view.
var none = new Float64Array(0);
print(none.sort() === none, none.toSorted().length, new BigInt64Array(1).sort()[0], new BigInt64Array(1).toSorted()[0]);
// The sorted copy has none of the receiver's own properties.
var tagged = new Uint8Array([3, 1, 2]);
tagged.tag = 'x';
print(tagged.toSorted().tag, tagged.tag);
// Own methods replace the built-ins.
var own = new Uint8Array([2, 1]);
own.sort = function () { return 'own sort' };
print(own.sort(), own.toSorted() + '');"#;
const COPY_OUT: [&str; 17] = [
    r#"true 5 true"#,
    r#"a -3,-3,0,5,9"#,
    r#"false false 5 10 0 10 false"#,
    r#"b 5,-3,9,0,-3"#,
    r#"r -3,-3,0,5,9"#,
    r#"b 5,-3,9,0,-3"#,
    r#"again -3,-3,0,5,9"#,
    r#"all 9,8,4,5,6,7,3,2"#,
    r#"0 8 false"#,
    r#"copy 4,5,6,7"#,
    r#"all 9,4,5,6,8,7,3,2"#,
    r#"wide 131075,262153,393221,458760"#,
    r#"narrow 3,0,2,0,9,0,4,0,5,0,6,0,8,0,7,0"#,
    r#"wide 0,0,84148994,151521030"#,
    r#"true 0 0 0"#,
    r#"undefined x"#,
    r#"own sort 1,2"#,
];

const ERRORS: &str = r#"// The comparator is checked before the view is: a comparator that is neither a function nor
// undefined wins over a detached view, and the message names the method.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var a = new Uint8Array([3, 1, 2]);
var values = [null, 0, 1.5, NaN, '', 'f', true, false, Symbol(), 1n, {}, [], new Uint8Array(1), new Date(0), /x/];
for (var i = 0; i < values.length; ++i) {
    attempt(function () { return a.sort(values[i]) });
    attempt(function () { return a.toSorted(values[i]) });
}
print(a);
var big = new BigInt64Array([3n, 1n, 2n]);
attempt(function () { return big.sort(null) });
attempt(function () { return big.toSorted(1n) });
// A detached view.
var buffer = new ArrayBuffer(8);
var view = new Uint8Array(buffer);
var other = new BigUint64Array(new ArrayBuffer(8));
buffer.transfer();
attempt(function () { return view.sort() });
attempt(function () { return view.toSorted() });
attempt(function () { return view.sort(undefined) });
attempt(function () { return view.sort(null) });
attempt(function () { return view.toSorted({}) });
attempt(function () { return view.sort(undefined, Symbol()) });
print(view.length, view.byteLength, view.byteOffset);
// A view that has not been detached still sorts, and extra arguments are ignored.
print(new Uint8Array([2, 1]).sort(undefined, Symbol(), null) + '');
print(new Uint8Array([2, 1]).toSorted(undefined, 5n) + '');"#;
const ERRORS_OUT: [&str; 42] = [
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"3,1,2"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"TypeError: TypedArray.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0 0 0"#,
    r#"1,2"#,
    r#"1,2"#,
];

const LIVE: &str = r#"// A resize that leaves a view out of bounds makes both methods throw, and one that grows it
// back makes them work again. A view that follows its buffer sorts what it covers now.
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
var buffer = new ArrayBuffer(16, { maxByteLength: 32 });
var tracking = new Uint16Array(buffer);
var fixed = new Uint16Array(buffer, 4, 4);
var offset = new Uint16Array(buffer, 8);
var bigger = new BigUint64Array(buffer, 8, 1);
tracking.set([8, 7, 6, 5, 4, 3, 2, 1]);
attempt(function () { return fixed.sort() });
attempt(function () { return tracking });
buffer.resize(10);
attempt(function () { return tracking.length });
attempt(function () { return tracking.sort() });
attempt(function () { return tracking.toSorted() });
attempt(function () { return fixed.sort() });
attempt(function () { return fixed.toSorted() });
attempt(function () { return fixed.sort(Symbol()) });
attempt(function () { return offset.sort() });
attempt(function () { return offset.toSorted().length });
attempt(function () { return bigger.sort() });
attempt(function () { return bigger.toSorted() });
buffer.resize(6);
attempt(function () { return offset.sort() });
attempt(function () { return offset.toSorted() });
attempt(function () { return offset.length });
buffer.resize(16);
tracking.set([9, 8, 7, 6, 5, 4, 3, 2]);
attempt(function () { return fixed.sort() + '' });
attempt(function () { return tracking + '' });
attempt(function () { return bigger.sort() + '' });
buffer.resize(24);
attempt(function () { return tracking.length });
var grown = tracking.toSorted();
attempt(function () { return grown.length + ' ' + grown.buffer.resizable });
attempt(function () { return tracking.sort() + '' });
buffer.resize(0);
attempt(function () { return tracking.sort() + '' });
attempt(function () { return tracking.toSorted().length });
attempt(function () { return fixed.sort() });
// A copy does not follow the receiver's buffer.
var small = new ArrayBuffer(4, { maxByteLength: 8 });
var follow = new Uint8Array(small);
follow.set([4, 3, 2, 1]);
var copy = follow.toSorted();
small.resize(8);
follow[0] = 9;
attempt(function () { return copy + ' ' + follow + ' ' + copy.length });
small.transfer();
attempt(function () { return copy + '' });
attempt(function () { return follow.sort() });"#;
const LIVE_OUT: [&str; 27] = [
    r#"3,4,5,6"#,
    r#"8,7,3,4,5,6,2,1"#,
    r#"5"#,
    r#"3,4,5,7,8"#,
    r#"3,4,5,7,8"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: TypedArray.prototype.sort requires the comparator argument to be a function or undefined"#,
    r#"8"#,
    r#"1"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"0"#,
    r#"4,5,6,7"#,
    r#"9,8,4,5,6,7,3,2"#,
    r#"562962838781958"#,
    r#"12"#,
    r#"12 false"#,
    r#"0,0,0,0,2,3,4,5,6,7,8,9"#,
    r#""#,
    r#"0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"1,2,3,4 9,3,2,1,0,0,0,0 4"#,
    r#"1,2,3,4"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
];

const NAN: &str = r#"// Sorting a float view first replaces each NaN with the canonical quiet NaN, so a payload or
// sign written through another view does not survive, even in a view of one element. Other
// bits, including the sign of zero, are kept.
function words(u) { var out = []; for (var i = 0; i < u.length; ++i) out.push(u[i].toString(16)); return out.join() }
var f64 = new Float64Array(3);
var w64 = new BigUint64Array(f64.buffer);
w64[0] = 0xfff8000000000001n; w64[1] = 0x7ff0000000000001n; w64[2] = 0x3ff0000000000000n;
print(words(w64));
f64.sort();
print(words(w64));
var one = new Float64Array(1), oneBits = new BigUint64Array(one.buffer);
oneBits[0] = 0xffffffffffffffffn;
one.sort();
print(words(oneBits));
var f32 = new Float32Array(4);
var w32 = new Uint32Array(f32.buffer);
w32.set([0xffc00001, 0x7f800001, 0x80000000, 0x00000000]);
print(words(w32));
var copy = f32.toSorted();
print(words(w32));
print(words(new Uint32Array(copy.buffer)));
f32.sort();
print(words(w32));
var f16 = new Float16Array(3);
var w16 = new Uint16Array(f16.buffer);
w16.set([0xfe01, 0x7c01, 0x3c00]);
f16.sort();
print(words(w16));
// An integer view over the same memory is not touched by the NaN rule.
var raw = new Uint32Array([0xffffffff, 0x7fffffff, 1]);
raw.sort();
print(words(raw));
// A long view that is already in order still has its NaNs replaced, and a NaN is last.
var long = new Float32Array(600);
for (var i = 0; i < long.length; ++i) long[i] = i;
new Uint32Array(long.buffer)[599] = 0xffc12345;
long.sort();
print((new Uint32Array(long.buffer)[599]).toString(16), long[598], long[0]);"#;
const NAN_OUT: [&str; 10] = [
    r#"fff8000000000001,7ff0000000000001,3ff0000000000000"#,
    r#"3ff0000000000000,7ff8000000000000,7ff8000000000000"#,
    r#"7ff8000000000000"#,
    r#"ffc00001,7f800001,80000000,0"#,
    r#"ffc00001,7f800001,80000000,0"#,
    r#"80000000,0,7fc00000,7fc00000"#,
    r#"80000000,0,7fc00000,7fc00000"#,
    r#"3c00,7e00,7e00"#,
    r#"1,7fffffff,ffffffff"#,
    r#"7fc00000 598 0"#,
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
    assert!(expected.len() > 1800, "{} lines", expected.len());
}

#[test]
fn the_default_order_is_numeric_and_exact() {
    assert_eq!(lines(ORDER), ORDER_OUT);
}

#[test]
fn sort_is_in_place_and_to_sorted_copies() {
    assert_eq!(lines(COPY), COPY_OUT);
}

#[test]
fn the_comparator_is_checked_before_the_view() {
    assert_eq!(lines(ERRORS), ERRORS_OUT);
}

#[test]
fn views_a_resize_left_out_of_bounds_are_refused() {
    assert_eq!(lines(LIVE), LIVE_OUT);
}

#[test]
fn float_views_canonicalize_their_nans() {
    assert_eq!(lines(NAN), NAN_OUT);
}

/// Sorting is host work, but a script that sorts or copies over and over must still stop at
/// its instruction budget.
#[test]
fn a_loop_of_sorts_consumes_the_instruction_budget() {
    for body in ["a.sort()", "a.toSorted()"] {
        let source = format!("var a = new Uint8Array(16); for (;;) {body}");
        let result = script(&source).execute_value(10_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// `sort` works in place and reserves nothing. `toSorted` reserves a buffer like any other, and
/// gives it back when the copy is dropped, so churning through far more than the limit works
/// while a copy that does not fit is refused, not answered.
#[test]
fn sorted_copies_reserve_storage_and_give_it_back() {
    let out = lines(
        r#"var big = new Uint8Array(1 << 23);
           for (var i = 0; i < 20; ++i) {
               big.toSorted();
               if (i % 4 == 0) big.sort();
           }
           print("churn ok");"#,
    );
    assert_eq!(out, ["churn ok"]);
    // 7 buffers of 16 MiB, one of 15 MiB and one of 1 MiB fill the realm.
    let full = "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
                keep.push(new Uint8Array(15 << 20)); var last = new Uint8Array(1 << 20);";
    let out = lines(&format!(
        "{full} last[0] = 5; print(last.sort() === last, last[1 << 19], last[(1 << 20) - 1]);"
    ));
    assert_eq!(out, ["true 0 5"]);
    let result = script(&format!("{full} last.toSorted()")).execute_value(10_000_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
    // A comparator that is not a function is reported before the copy is made.
    let out = lines(&format!(
        "{full} try {{ last.toSorted(null) }} catch (e) {{ print(e.name) }}"
    ));
    assert_eq!(out, ["TypeError"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 11] = [
    // A comparator that is a function calls user code from inside the sort.
    "print(new Uint8Array([3, 1, 2]).sort(function (x, y) { return y - x }) + '')",
    "print(new Uint8Array([3, 1, 2]).toSorted(function (x, y) { return y - x }) + '')",
    "print(new Int8Array([3, 1, 2]).sort((x, y) => x - y) + '')",
    "print(new BigInt64Array([3n, 1n, 2n]).sort(function (x, y) { return x < y ? -1 : 1 }) + '')",
    "print(new Uint8Array(2).sort(Math.max) + '')",
    // The methods are no values, and a replacement on Object.prototype is not on the chain.
    "print(typeof new Uint8Array(2).sort)",
    "print(typeof new Uint8Array(2).toSorted)",
    "Object.prototype.sort = function () { return 'polluted' }; print(new Uint8Array([2, 1]).sort() + '')",
    "Object.prototype.toSorted = function () { return 'polluted' }; print(new Uint8Array([2, 1]).toSorted() + '')",
    "print(Uint8Array.prototype.sort.call(new Uint8Array([2, 1])) + '')",
    "print(Uint8Array.prototype.toSorted.call(new Uint8Array([2, 1])) + '')",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        assert!(refused(source), "{source}");
    }
}

/// A function that is a comparator is called by the sort, and a detached view is reported
/// first, as it is natively, even though the comparator would be refused.
#[test]
fn a_function_comparator_on_a_detached_view_is_still_the_type_error() {
    let out = lines(
        "var b = new ArrayBuffer(4); var v = new Uint8Array(b); b.transfer();
         try { v.sort(function () { return 0 }) } catch (e) { print(e.name + ': ' + e.message) }
         try { v.toSorted(function () { return 0 }) } catch (e) { print(e.name + ': ' + e.message) }",
    );
    assert_eq!(
        out,
        [
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
            "TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds",
        ]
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
        "jsc_rs_typed_sorting_{}_{number}.js",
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
        (COPY, &COPY_OUT[..]),
        (ERRORS, &ERRORS_OUT[..]),
        (LIVE, &LIVE_OUT[..]),
        (NAN, &NAN_OUT[..]),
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
