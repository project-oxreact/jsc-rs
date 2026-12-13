// SPDX-License-Identifier: BSD-3-Clause
//! `BigInt64Array` and `BigUint64Array` in compiled scripts: construction from a length, a list,
//! another typed array or a buffer, indexed reads and writes, and the conversions between the
//! BigInts of the script and the 64-bit elements. Values wrap to 64 bits as `ToBigInt64` and
//! `ToBigUint64` do, a Number is refused as a BigInt element (and a BigInt as a Number element)
//! with a TypeError, the views alias their buffers, and a shrinking resizable buffer leaves
//! the elements it has taken away reading as `undefined`. The views have no methods yet: every
//! method call is refused explicitly. All of it is compared with the pinned native shell. The
//! live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_bigint -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_bigint/corpus.js");
const GOLDEN: &str = include_str!("typed_bigint/corpus.golden");

const CONSTRUCT: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let s = new BigInt64Array([1n, -2n, 3n]), u = new BigUint64Array([1n, -2n, 3n]);
print(s.length, s.byteLength, s.byteOffset, s.BYTES_PER_ELEMENT, s + '', u + '');
print(new BigInt64Array().length, new BigInt64Array(3) + '', new BigUint64Array('2').length, new BigInt64Array(2.9).length);
print(new BigInt64Array({length: 2, 0: 7n, 1: true}) + '', new BigUint64Array([0n, 1n, 2n]) + '');
attempt(function () { return new BigInt64Array([1]) });
attempt(function () { return new BigInt64Array([undefined]) });
attempt(function () { return new BigInt64Array([null]) });
attempt(function () { return new BigInt64Array([Symbol()]) });
attempt(function () { return new BigInt64Array(['1.5']) });
attempt(function () { return new BigInt64Array(['0x10', ' 7 ', '', '-5']) + '' });
attempt(function () { return new BigInt64Array(-1) });
attempt(function () { return BigInt64Array(1) });
attempt(function () { return new BigInt64Array(new Uint8Array(2)) });
attempt(function () { return new Uint8Array(new BigUint64Array(2)) });
attempt(function () { return new BigUint64Array(new BigInt64Array([-1n, 2n ** 63n])) + '' });
attempt(function () { return new BigInt64Array(new BigUint64Array([2n ** 64n - 1n, 2n ** 63n])) + '' });
let b = new ArrayBuffer(24);
print(new BigInt64Array(b).length, new BigInt64Array(b, 8).length, new BigInt64Array(b, 8, 1).length, new BigInt64Array(b, 24).length);
attempt(function () { return new BigInt64Array(new ArrayBuffer(12)) });
attempt(function () { return new BigInt64Array(b, 4) });
attempt(function () { return new BigInt64Array(b, 32) });
attempt(function () { return new BigInt64Array(b, 8, 3) });
attempt(function () { return new BigInt64Array(new ArrayBuffer(8), 0, 2) });
let copy = new BigInt64Array(s);
s[0] = 9n;
print(copy[0], s[0], copy.buffer === s.buffer);"#;

const CONSTRUCT_OUT: [&str; 22] = [
    r#"3 24 0 8 1,-2,3 1,18446744073709551614,3"#,
    r#"0 0,0,0 2 2"#,
    r#"7,1 0,1,2"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"16,7,0,-5"#,
    r#"RangeError: length cannot be negative"#,
    r#"TypeError: calling BigInt64Array constructor without new is invalid"#,
    r#"TypeError: Content types of source and new typed array are different"#,
    r#"TypeError: Content types of source and new typed array are different"#,
    r#"18446744073709551615,9223372036854775808"#,
    r#"-1,-9223372036854775808"#,
    r#"3 2 1 0"#,
    r#"RangeError: ArrayBuffer length minus the byteOffset is not a multiple of the element size"#,
    r#"RangeError: byteOffset modulo TypedArray.BYTES_PER_ELEMENT must be 0"#,
    r#"RangeError: Length out of range of buffer"#,
    r#"RangeError: Length out of range of buffer"#,
    r#"RangeError: Length out of range of buffer"#,
    r#"1 9 false"#,
];

const WRAPPING: &str = r#"let s = new BigInt64Array(1), u = new BigUint64Array(1);
let probes = [0n, 1n, -1n, 2n ** 63n - 1n, 2n ** 63n, 2n ** 63n + 1n, -(2n ** 63n), -(2n ** 63n) - 1n, 2n ** 64n - 1n, 2n ** 64n, 2n ** 64n + 1n, -(2n ** 64n), 2n ** 65n + 7n, -(2n ** 200n) - 3n, 2n ** 128n - 1n];
for (let i = 0; i < probes.length; i++) {
    s[0] = probes[i]; u[0] = probes[i];
    print(probes[i], s[0], u[0], typeof s[0], BigInt.asIntN(64, probes[i]) === s[0], BigInt.asUintN(64, probes[i]) === u[0]);
}
let t = new BigInt64Array(2);
t[0] = 2n ** 63n - 1n; t[0] += 1n; t[1] = -(2n ** 63n); t[1] -= 1n;
print(t[0], t[1], t + '');
let v = new BigUint64Array(2);
v[0] = 0n; v[0] -= 1n; v[1] = 2n ** 64n - 1n; v[1] += 1n;
print(v[0], v[1], v + '');
let c = new BigInt64Array([7n]);
c[0]++; c[0] += 3n; c[0] *= 2n; c[0] <<= 2n; c[0]--;
print(c[0]);
c[0] = c[0] * 2n ** 62n; print(c[0]);
print(new BigInt64Array(['12', ' 7 ', '0x10', '0b101', '0o17', '+5', '', true, false]) + '');"#;

const WRAPPING_OUT: [&str; 20] = [
    r#"0 0 0 bigint true true"#,
    r#"1 1 1 bigint true true"#,
    r#"-1 -1 18446744073709551615 bigint true true"#,
    r#"9223372036854775807 9223372036854775807 9223372036854775807 bigint true true"#,
    r#"9223372036854775808 -9223372036854775808 9223372036854775808 bigint true true"#,
    r#"9223372036854775809 -9223372036854775807 9223372036854775809 bigint true true"#,
    r#"-9223372036854775808 -9223372036854775808 9223372036854775808 bigint true true"#,
    r#"-9223372036854775809 9223372036854775807 9223372036854775807 bigint true true"#,
    r#"18446744073709551615 -1 18446744073709551615 bigint true true"#,
    r#"18446744073709551616 0 0 bigint true true"#,
    r#"18446744073709551617 1 1 bigint true true"#,
    r#"-18446744073709551616 0 0 bigint true true"#,
    r#"36893488147419103239 7 7 bigint true true"#,
    r#"-1606938044258990275541962092341162602522202993782792835301379 -3 18446744073709551613 bigint true true"#,
    r#"340282366920938463463374607431768211455 -1 18446744073709551615 bigint true true"#,
    r#"-9223372036854775808 9223372036854775807 -9223372036854775808,9223372036854775807"#,
    r#"18446744073709551615 0 18446744073709551615,0"#,
    r#"87"#,
    r#"-4611686018427387904"#,
    r#"12,7,16,5,15,5,0,1,0"#,
];

const ACCESS: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let a = new BigInt64Array([1n, 2n, 3n]);
print(a[0], a[2], a[3], a[-1], a[1.5], a['1'], a['01'], a[-0], a[NaN], typeof a[0], typeof a[3]);
print(0 in a, 2 in a, 3 in a, -1 in a, '1' in a, 1.5 in a, delete a[7], a + '');
let r = (a[1] = 5n);
print(typeof r, r, a + '');
r = (a[7] = 1n);
print(r, a[7], a.length);
r = (a[1] = '9'); print(typeof r, a[1]);
r = (a[1] = true); print(typeof r, a[1]);
a[-1] = 4n; a[1.5] = 4n; a.x = 4n;
print(a[-1], a[1.5], a.x, a + '');
attempt(function () { a[0] = 1 });
attempt(function () { a[0] = 1.5 });
attempt(function () { a[0] = NaN });
attempt(function () { a[9] = 1 });
attempt(function () { a[-1] = 1 });
attempt(function () { a[0] = undefined });
attempt(function () { a[0] = null });
attempt(function () { a[0] = Symbol() });
attempt(function () { a[0] = 'x' });
attempt(function () { a[0] += 1 });
print(a + '');
let n = new Uint8Array(2);
attempt(function () { n[0] = 1n });
attempt(function () { n[9] = 1n });
attempt(function () { new Float64Array([1n]) });
print(n + '');
print(Object.is(a[0], a[0]), Object.is(a[0], 1n), Object.is(0n, a[0]), a[0] === 1n, a[0] == 1);
print(a.hasOwnProperty('0'), a.hasOwnProperty(2), a.hasOwnProperty(3), a.hasOwnProperty('length'), a.propertyIsEnumerable(1), a.propertyIsEnumerable(3));
let seen = [];
for (let x of a) seen.push(typeof x + ':' + x);
print(seen.join(), [...a].length, Array.from(a).join());
let [p, q] = a; print(typeof p, p, q);
let o = {}; o[a[0]] = 'k'; print(o[1], 'abc'[a[2]], [5, 6, 7][a[2]]);"#;

const ACCESS_OUT: [&str; 27] = [
    r#"1 3 undefined undefined undefined 2 undefined 1 undefined bigint undefined"#,
    r#"true true false false true false true 1,2,3"#,
    r#"bigint 5 1,5,3"#,
    r#"1 undefined 3"#,
    r#"string 9"#,
    r#"boolean 1"#,
    r#"undefined undefined 4 1,1,3"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"TypeError: Invalid mix of BigInt and other type in addition."#,
    r#"1,1,3"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"0,0"#,
    r#"true true false true true"#,
    r#"true true false false true false"#,
    r#"bigint:1,bigint:1,bigint:3 3 1,1,3"#,
    r#"bigint 1 1"#,
    r#"k undefined undefined"#,
];

const ALIAS: &str = r#"let b = new ArrayBuffer(24);
let s = new BigInt64Array(b), u = new BigUint64Array(b), bytes = new Uint8Array(b), w = new Uint32Array(b), f = new Float64Array(b), d = new DataView(b);
s[0] = 0x0102030405060708n; s[1] = -2n; s[2] = -1n;
print(bytes.slice(0, 16) + '', u[1], u[2]);
print(w[0].toString(16), w[1].toString(16));
w[0] = 1; w[1] = 0x80000000;
print(s[0], u[0]);
f[0] = 1; print(s[0].toString(16), u[0] === s[0]);
s[0] = 0x4000000000000000n; print(f[0]);
bytes.set([255, 255, 255, 255, 255, 255, 255, 127]); print(s[0], u[0]);
print(d.getUint8(0), d.getUint32(4, true), d.getUint32(4, false));
d.setUint8(7, 128); print(s[0], u[0]);
let part = new BigInt64Array(b, 8, 2), whole = new BigInt64Array(b);
part[0] = 11n; part[1] = 22n; print(whole + '', part.byteOffset, part.length);
whole[1] = 5n; whole[2] = 6n; print(part + '');
print(part.buffer === whole.buffer, part === whole, s.buffer === b);
let rb = new ArrayBuffer(16, {maxByteLength: 64});
let track = new BigInt64Array(rb), fixed = new BigInt64Array(rb, 0, 2), tail = new BigInt64Array(rb, 8);
for (let i = 0; i < track.length; i++) track[i] = BigInt(i + 1);
print(track.length, fixed.length, tail.length);
rb.resize(8);
print(track.length, fixed.length, tail.length, track + '', fixed[0], fixed[1], tail[0]);
fixed[0] = 3n; track[1] = 4n;
print(track + '', fixed.length, fixed[0]);
try { fixed[0] = 1 } catch (e) { print(e.name + ': ' + e.message) }
rb.resize(40);
print(track.length, fixed.length, tail.length, track + '');
rb.resize(0);
print(track.length, fixed.length, tail.length, track[0], fixed[0]);"#;

const ALIAS_OUT: [&str; 17] = [
    r#"8,7,6,5,4,3,2,1,254,255,255,255,255,255,255,255 18446744073709551614 18446744073709551615"#,
    r#"5060708 1020304"#,
    r#"-9223372036854775807 9223372036854775809"#,
    r#"3ff0000000000000 true"#,
    r#"2"#,
    r#"9223372036854775807 9223372036854775807"#,
    r#"255 2147483647 4294967167"#,
    r#"-9151314442816847873 9295429630892703743"#,
    r#"-9151314442816847873,11,22 8 2"#,
    r#"5,6"#,
    r#"true false true"#,
    r#"2 2 1"#,
    r#"1 0 0 1 undefined undefined undefined"#,
    r#"1 0 undefined"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"5 2 4 1,0,0,0,0"#,
    r#"0 0 0 undefined undefined"#,
];

const MIXED: &str = r#"function attempt(f) { try { print(f()) } catch (e) { print(e.name + ': ' + e.message) } }
let a = new BigInt64Array([7n, 2n]);
print(a[0] + a[1], a[0] * a[1], a[0] - a[1], a[0] / a[1], a[0] % a[1], a[0] ** a[1], a[0] > a[1], -a[0], typeof (a[0] + 1n));
attempt(function () { return a[0] + 1 });
attempt(function () { return a[0] - 2 });
attempt(function () { return +a[0] });
attempt(function () { return Math.max(a[0], 1) });
print(a[0] < 8, a[0] == '7', a[0] === 7n, a[0] ? 't' : 'f', !a[1], 0n || a[0]);
print(BigInt.asIntN(8, a[0] * 100n), BigInt.asUintN(64, a[1] - 3n), Number(a[0]), parseInt(a[1]));
let m = new Map(); m.set(a[0], 'seven'); print(m.get(7n), m.get(7), m.size);
print(a.toString(), String(a), '' + a, `${a}`, a == '7,2');
print([...a.entries()].join('|'), [...a.keys()].join(), [...a.values()].join());
print(a.valueOf() === a);"#;

const MIXED_OUT: [&str; 11] = [
    r#"9 14 5 3 1 49 true -7 bigint"#,
    r#"TypeError: Invalid mix of BigInt and other type in addition."#,
    r#"TypeError: Invalid mix of BigInt and other type in subtraction."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"true true true t false 7"#,
    r#"-68 18446744073709551615 7 2"#,
    r#"seven undefined 1"#,
    r#"7,2 7,2 7,2 7,2 true"#,
    r#"0,7|1,2 0,1 7,2"#,
    r#"true"#,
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
    assert!(expected.len() > 600, "{} lines", expected.len());
}

#[test]
fn constructors_check_their_arguments_in_native_order() {
    assert_eq!(lines(CONSTRUCT), CONSTRUCT_OUT);
}

/// Every value wraps to 64 bits, signed or unsigned, whatever its size.
#[test]
fn values_wrap_to_sixty_four_bits() {
    assert_eq!(lines(WRAPPING), WRAPPING_OUT);
}

/// A Number is refused as a BigInt element, even for an index that does not exist, a BigInt is
/// refused as a Number element, and the refusal leaves the array as it was.
#[test]
fn indexed_access_converts_and_rejects_like_the_native_shell() {
    assert_eq!(lines(ACCESS), ACCESS_OUT);
}

#[test]
fn views_alias_their_buffers_and_follow_resizing() {
    assert_eq!(lines(ALIAS), ALIAS_OUT);
}

#[test]
fn elements_are_ordinary_bigints() {
    assert_eq!(lines(MIXED), MIXED_OUT);
}

/// The BigInt arrays hold 8 bytes per element in the same storage as every typed array: a
/// buffer of 16 MiB is the largest, and one more element is refused, not truncated.
#[test]
fn the_storage_limits_are_the_ones_of_the_other_typed_arrays() {
    let out = lines(
        r"var big = new BigInt64Array(1 << 21);
          big[big.length - 1] = 5n;
          print(big.length, big.byteLength, big[big.length - 1], big[0]);",
    );
    assert_eq!(out, ["2097152 16777216 5 0"]);
    // The realm holds 128 MiB: the ninth buffer of 16 MiB does not fit.
    let result = script(
        r"var keep = [];
          for (var i = 0; i < 9; ++i) keep.push(new BigUint64Array(1 << 21));",
    )
    .execute_value(10_000_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
}

/// A typed array method of any name is refused for a BigInt view, never answered with Numbers.
/// `entries`, `keys`, `values`, `toString` and `valueOf` are not here because they run.
const METHODS: [&str; 38] = [
    "copyWithin(0, 1)",
    "sort()",
    "sort(function (x, y) { return x < y ? -1 : 1 })",
    "every(function (x) { return x > 0n })",
    "some(function (x) { return x > 2n })",
    "filter(function (x) { return x > 1n })",
    "map(function (x) { return x * 2n })",
    "forEach(function (x) { print(x) })",
    "find(function (x) { return x > 1n })",
    "findIndex(function (x) { return x > 1n })",
    "findLast(function (x) { return x > 1n })",
    "findLastIndex(function (x) { return x > 1n })",
    "reduce(function (s, x) { return s + x })",
    "reduceRight(function (s, x) { return s + x }, 0n)",
    "includes(1n)",
    "indexOf(2n)",
    "lastIndexOf(2n)",
    "join()",
    "join('-')",
    "reverse()",
    "toReversed()",
    "toSorted()",
    "with(0, 9n)",
    "at(0)",
    "at(-1)",
    "fill(7n)",
    "fill(7n, 1)",
    "set([1n, 2n])",
    "set([1n], 1)",
    "set(new BigInt64Array(1))",
    "slice()",
    "slice(1)",
    "subarray(1)",
    "subarray(0, 2)",
    "toLocaleString()",
    "toHex()",
    "toBase64()",
    "setFromHex('00')",
];

/// The programs behind [`METHODS`], over both element types.
fn method_programs() -> Vec<String> {
    let mut programs = Vec::new();
    for constructor in ["BigInt64Array", "BigUint64Array"] {
        for call in METHODS {
            programs.push(format!(
                "var a = new {constructor}([3n, 1n, 2n]); try {{ print(a.{call}) }} catch (e) {{ print(e) }}"
            ));
        }
    }
    programs
}

#[test]
fn every_method_of_a_bigint_view_is_refused_explicitly() {
    for program in method_programs() {
        assert!(refused(&program), "{program}");
    }
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 16] = [
    // A value that is an object converts through its own methods, which are user code.
    "try { print(new BigInt64Array([{}])) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(1); try { a[0] = { valueOf() { return 1n } }; print(a[0]) } catch (e) { print(e.name) }",
    "var a = new BigUint64Array(1); try { a[0] = Object(3n); print(a[0]) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(1); a[0] = new BigInt64Array([5n]); print(a[0])",
    "var a = new BigInt64Array(1); a[0] = [7n]; print(a[0])",
    "var u = new Uint8Array(1); try { u[0] = { valueOf() { return 1n } }; print(u[0]) } catch (e) { print(e.name) }",
    "try { print(new BigInt64Array({ length: 1, 0: {} })) } catch (e) { print(e.name) }",
    // A collection or an iterator is read through its iterator, not its length.
    "print(new BigInt64Array(new Set([1n, 2n])) + '')",
    "print(new BigUint64Array(new Map([[1n, 2n]]).keys()) + '')",
    "print(new BigInt64Array([1n, 2n].values()) + '')",
    "print(new Uint8Array(new Set([1, 2])) + '')",
    // The storage limits are those of the other typed arrays.
    "print(new BigInt64Array((1 << 21) + 1).length)",
    "print(new BigInt64Array(new ArrayBuffer((1 << 24) + 8)).length)",
    // A method taken off the view as a value cannot be called later.
    "print(typeof new BigInt64Array(1).fill)",
    // The views of the other content type refuse as before, and the constructor is no value.
    "print(BigInt64Array.BYTES_PER_ELEMENT)",
    "var a = new BigInt64Array(2); try { a.set(new Uint8Array(1)) } catch (e) { print(e.name) }",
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
        "jsc_rs_typed_bigint_{}_{number}.js",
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
        (CONSTRUCT, &CONSTRUCT_OUT[..]),
        (WRAPPING, &WRAPPING_OUT[..]),
        (ACCESS, &ACCESS_OUT[..]),
        (ALIAS, &ALIAS_OUT[..]),
        (MIXED, &MIXED_OUT[..]),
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
    let programs: Vec<String> = REFUSED
        .iter()
        .map(|source| (*source).to_owned())
        .chain(method_programs())
        .collect();
    for source in &programs {
        let file = program_file(source);
        let output = run_program(&native, Some(&library), &file);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{source}");
    }
}
