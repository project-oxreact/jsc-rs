// SPDX-License-Identifier: BSD-3-Clause
//! The methods `BigInt64Array` and `BigUint64Array` share with the numeric typed arrays:
//! `at`, `includes`, `indexOf`, `lastIndexOf`, `reverse`, `fill`, `set`, `copyWithin`,
//! `slice` and `subarray`. They keep the BigInt/Number distinction: a stored value goes
//! through `ToBigInt` and wraps to 64 bits, a Number is a TypeError, and a search finds only
//! a BigInt of the same value. They keep aliasing too, since the views work on the bytes of
//! their buffers, and they follow a resizable buffer. The callback methods, `sort`, `join`
//! and the others are still refused explicitly. All of it is compared with the pinned native
//! shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test typed_bigint_methods -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("typed_bigint_methods/corpus.js");
const GOLDEN: &str = include_str!("typed_bigint_methods/corpus.golden");

const SEARCH: &str = r#"// A BigInt array holds BigInts, so only a BigInt of the same value is found, whatever the
// type of the search value looks like.
var signed = new BigInt64Array([3n, -1n, 2n, 3n]);
var unsigned = new BigUint64Array([3n, 2n ** 64n - 1n, 0n, 3n]);
print(signed.includes(3n), signed.includes(3), signed.includes("3"), signed.includes());
print(signed.indexOf(3n), signed.lastIndexOf(3n), signed.indexOf(3), signed.lastIndexOf(3));
// The value is compared as written: -1n is not 2n ** 64n - 1n, even though they share bits.
print(signed.indexOf(-1n), signed.indexOf(2n ** 64n - 1n));
print(unsigned.indexOf(2n ** 64n - 1n), unsigned.indexOf(-1n));
// fromIndex counts from the end when it is negative and clamps at both ends.
print(signed.indexOf(3n, 1), signed.indexOf(3n, -1), signed.indexOf(3n, -100), signed.indexOf(3n, 100));
print(signed.lastIndexOf(3n, 2), signed.lastIndexOf(3n, -2), signed.lastIndexOf(3n, -100));
// lastIndexOf treats a missing fromIndex and an undefined one differently.
print(signed.lastIndexOf(3n), signed.lastIndexOf(3n, undefined));
// at counts from the end, and an index past either end is undefined.
print(signed.at(0), signed.at(-1), signed.at(-4), signed.at(4), signed.at(-5), signed.at(1.9));
print(typeof signed.at(0), typeof signed.indexOf(3n), typeof signed.includes(3n));
// An empty array answers before it converts its arguments.
var empty = new BigInt64Array(0);
print(empty.includes(0n, 1n), empty.indexOf(0n, Symbol()), empty.lastIndexOf(0n, 1n));
try { empty.at(1n) } catch (e) { print(e.name + ": " + e.message) }
try { signed.indexOf(3n, 1n) } catch (e) { print(e.name + ": " + e.message) }"#;
const SEARCH_OUT: [&str; 12] = [
    r#"true false false false"#,
    r#"0 3 -1 -1"#,
    r#"1 -1"#,
    r#"1 -1"#,
    r#"3 3 0 -1"#,
    r#"0 0 -1"#,
    r#"3 0"#,
    r#"3 3 3 undefined undefined -1"#,
    r#"bigint number boolean"#,
    r#"false -1 -1"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
];

const STORE: &str = r#"// Values go through ToBigInt and wrap to 64 bits; a Number is a TypeError.
var s = new BigInt64Array(3);
var u = new BigUint64Array(3);
s.fill(2n ** 63n);
u.fill(-1n);
print(s, u);
s.fill(" 0x10 ", 1, 2);
u.fill(true, 2);
print(s, u);
function attempt(f) {
    try { f(); print("ok") } catch (e) { print(e.name + ": " + e.message) }
}
attempt(function () { s.fill(1) });
attempt(function () { s.fill("1.5") });
attempt(function () { s.fill(undefined) });
attempt(function () { new BigInt64Array(0).fill(1) });
attempt(function () { new Uint8Array(1).fill(1n) });
// set converts item by item, so the items before a bad one are kept.
var t = new BigInt64Array(4);
attempt(function () { t.set([7n, 2n ** 64n + 5n, 3, 9n], 0) });
print(t);
attempt(function () { t.set([1n, 2n, 3n], 2) });
attempt(function () { t.set([1n], -1) });
attempt(function () { t.set() });
t.set({ length: 2, 0: 4n, 1: true }, 1);
print(t);
// A typed source must have the same content type, whatever its element type.
attempt(function () { t.set(new Uint8Array(1)) });
attempt(function () { new Uint8Array(1).set(t) });
t.set(new BigUint64Array([2n ** 64n - 1n, 2n ** 63n]), 2);
print(t);"#;
const STORE_OUT: [&str; 16] = [
    r#"-9223372036854775808,-9223372036854775808,-9223372036854775808 18446744073709551615,18446744073709551615,18446744073709551615"#,
    r#"-9223372036854775808,16,-9223372036854775808 18446744073709551615,18446744073709551615,1"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"SyntaxError: Failed to parse String to BigInt"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"TypeError: Invalid argument type in ToBigInt operation"#,
    r#"7,5,0,0"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"RangeError: Offset should not be negative"#,
    r#"TypeError: Expected at least one argument"#,
    r#"7,4,1,0"#,
    r#"TypeError: Content types of source and destination typed arrays are different"#,
    r#"RangeError: Range consisting of offset and length are out of bounds"#,
    r#"7,4,-1,-9223372036854775808"#,
];

const ALIAS: &str = r#"// Views over one buffer see each other's writes, whichever method makes them.
var buffer = new ArrayBuffer(32);
var big = new BigInt64Array(buffer);
var bytes = new Uint8Array(buffer);
var words = new BigUint64Array(buffer);
big.set([1n, 2n, 3n, 4n]);
big.reverse();
print(big, bytes[0], bytes[24]);
print(words);
big.copyWithin(1, 0, 3);
print(big);
var part = big.subarray(1, 3);
part.fill(-5n);
print(big, part.byteOffset, part.length, part.buffer === buffer);
part.reverse();
print(words[1] === 2n ** 64n - 5n, part.at(0), part.includes(-5n));
// slice copies: the original and the copy no longer share storage.
var copy = big.slice(1, 3);
copy[0] = 0n;
print(copy, big, copy.buffer === buffer, copy.byteOffset);
// A view of another type over the same bytes reads the same bits.
bytes.fill(0xff, 0, 8);
print(big[0], words[0], big.indexOf(-1n), words.indexOf(2n ** 64n - 1n), words.indexOf(-1n));
// set between overlapping views behaves as if the source was copied first.
big.set(big.subarray(0, 3), 1);
print(big);
big.set(big.subarray(1, 4), 0);
print(big);
print(big.reverse() === big, big.fill(0n) === big, big.copyWithin(0, 1) === big);"#;
const ALIAS_OUT: [&str; 10] = [
    r#"4,3,2,1 4 1"#,
    r#"4,3,2,1"#,
    r#"4,4,3,2"#,
    r#"4,-5,-5,2 8 2 true"#,
    r#"true -5 true"#,
    r#"0,-5 4,-5,-5,2 false 0"#,
    r#"-1 18446744073709551615 0 0 -1"#,
    r#"-1,-1,-5,-5"#,
    r#"-1,-5,-5,-5"#,
    r#"true true true"#,
];

const RESIZE: &str = r#"// A view over a resizable buffer follows it. A view that no longer fits throws, and one that
// tracks the length only sees the elements that are left.
var buffer = new ArrayBuffer(24, { maxByteLength: 40 });
var tracking = new BigInt64Array(buffer);
var fixed = new BigInt64Array(buffer, 8, 2);
tracking.set([1n, 2n, 3n]);
function attempt(f) {
    try { print(f()) } catch (e) { print(e.name + ": " + e.message) }
}
buffer.resize(16);
print(tracking.length, tracking.at(1), tracking.at(2), tracking.includes(3n), tracking.indexOf(2n));
print(tracking.slice(), tracking.subarray(1));
attempt(function () { return fixed.length });
attempt(function () { return fixed.at(0) });
attempt(function () { return fixed.includes(2n) });
attempt(function () { return fixed.reverse() });
attempt(function () { return fixed.fill(1n) });
attempt(function () { return fixed.copyWithin(0, 1) });
attempt(function () { return fixed.slice() });
attempt(function () { return fixed.set([1n]) });
attempt(function () { return tracking.set(fixed) });
buffer.resize(40);
print(tracking.length, tracking.at(4), tracking.lastIndexOf(0n), tracking.includes(0n));
print(fixed.length, fixed.at(1), fixed.reverse());
print(tracking);"#;
const RESIZE_OUT: [&str; 14] = [
    r#"2 2 undefined false 1"#,
    r#"1,2 2"#,
    r#"0"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"TypeError: Underlying ArrayBuffer has been detached from the view or out-of-bounds"#,
    r#"5 0 4 true"#,
    r#"2 0 0,2"#,
    r#"1,0,2,0,0"#,
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(1_000_000_000, |args| {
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
    assert!(expected.len() > 900, "{} lines", expected.len());
}

/// Only a BigInt of the value is equal to an element, `fromIndex` clamps like the numeric
/// views do, and an empty array answers before it converts its arguments.
#[test]
fn searches_compare_bigints_and_nothing_else() {
    assert_eq!(lines(SEARCH), SEARCH_OUT);
}

/// Stored values wrap, a Number is a TypeError whichever method stores it, and `set` keeps
/// the items it stored before a bad one.
#[test]
fn stores_convert_and_reject_like_the_native_shell() {
    assert_eq!(lines(STORE), STORE_OUT);
}

#[test]
fn methods_alias_their_buffers() {
    assert_eq!(lines(ALIAS), ALIAS_OUT);
}

#[test]
fn methods_follow_resizable_buffers() {
    assert_eq!(lines(RESIZE), RESIZE_OUT);
}

/// A method of the BigInt views that is still refused, never answered with Numbers. The ones
/// of this change are not here.
const METHODS: [&str; 22] = [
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
    "join()",
    "join('-')",
    "toReversed()",
    "toSorted()",
    "with(0, 9n)",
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
fn the_other_methods_of_a_bigint_view_are_refused_explicitly() {
    for program in method_programs() {
        assert!(refused(&program), "{program}");
    }
}

/// The numeric views do not have `at`, `includes`, `indexOf`, `lastIndexOf` and `reverse` in
/// this engine yet, and the BigInt views having them must not change that.
fn numeric_programs() -> Vec<String> {
    let mut programs = Vec::new();
    for constructor in ["Uint8Array", "Int32Array", "Float64Array"] {
        for call in [
            "at(0)",
            "includes(1)",
            "indexOf(1)",
            "lastIndexOf(1)",
            "reverse()",
        ] {
            programs.push(format!(
                "var a = new {constructor}([3, 1, 2]); try {{ print(a.{call}) }} catch (e) {{ print(e) }}"
            ));
        }
    }
    programs
}

#[test]
fn the_numeric_views_still_refuse_what_only_the_bigint_views_have() {
    for program in numeric_programs() {
        assert!(refused(&program), "{program}");
    }
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 12] = [
    // An object converts through its own methods, which are user code, whether it is the
    // value to store, an item to store or an index.
    "var a = new BigInt64Array(2); try { print(a.fill({})) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(2); print(a.fill([1n]) + '')",
    "var a = new BigUint64Array(2); print(a.fill([]) + '')",
    "var a = new BigInt64Array(5); try { a.set([{}]) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(5); try { a.set({ length: 1, 0: {} }) } catch (e) { print(e.name) }",
    "var a = new BigInt64Array(5); print(a.at({ valueOf() { return 1 } }))",
    "var a = new BigInt64Array(5); print(a.indexOf(0n, { valueOf() { return 1 } }))",
    "var a = new BigInt64Array(5); print(a.fill(1n, { valueOf() { return 1 } }) + '')",
    // The items of a string are strings, which a BigInt view converts as strings.
    "var a = new BigInt64Array(5); a.set('12'); print(a + '')",
    // The method is no value, so it cannot be called later or through the prototype.
    "var a = new BigInt64Array(5); var f = a.at; print(typeof f)",
    "var a = new BigInt64Array(5); print(BigInt64Array.prototype.at.call(a, 0))",
    "var a = new BigInt64Array(5); print(a.includes(Object(0n)))",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        assert!(refused(source), "{source}");
    }
}

/// The scan of a large array is bounded by its length, which the storage limits bound: 2 Mi
/// elements, which the loops here walk once each.
const LARGE: &str = r"var big = new BigInt64Array(1 << 21);
big[0] = 1n;
big[big.length - 1] = 2n;
print(big.indexOf(2n), big.lastIndexOf(1n), big.includes(3n));
big.reverse();
print(big[0], big[big.length - 1], big.slice(-1) + '', big.at(-1));";
const LARGE_OUT: [&str; 2] = ["2097151 0 false", "2 1 1 1"];

#[test]
fn the_largest_array_is_searched_and_reversed_within_budget() {
    assert_eq!(lines(LARGE), LARGE_OUT);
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
        "jsc_rs_typed_bigint_methods_{}_{number}.js",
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
        (SEARCH, &SEARCH_OUT[..]),
        (STORE, &STORE_OUT[..]),
        (ALIAS, &ALIAS_OUT[..]),
        (RESIZE, &RESIZE_OUT[..]),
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
    let programs: Vec<String> = REFUSED
        .iter()
        .map(|source| (*source).to_owned())
        .chain(method_programs())
        .chain(numeric_programs())
        .collect();
    for source in &programs {
        let file = program_file(source);
        let output = run_program(&native, Some(&library), &file);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{source}");
    }
}
