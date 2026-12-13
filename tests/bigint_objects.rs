// SPDX-License-Identifier: BSD-3-Clause
//! `BigInt` objects through the shell: `Object(1n)`, `BigInt.prototype`'s
//! `valueOf`, `toString` with a radix and `toLocaleString`, the receiver
//! errors, boxing of a sloppy function's `this`, unboxing by the ordinary
//! default conversions, the refusal of JSON, the names, lengths and
//! descriptors of `BigInt` and its prototype, and the refusal of
//! `new BigInt`.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test bigint_objects -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! What the fixtures leave out stops with an explicit unsupported error, and
//! the tests below pin each of those: a conversion that would have to call
//! script because `valueOf`, `toString` or `Symbol.toPrimitive` of a wrapper
//! was replaced, a `toJSON` that a BigInt can reach, an ordinary object as the
//! radix, a wrapper as the element of a typed array, a class that extends
//! `BigInt`, and the Object.prototype members that a BigInt reaches only after
//! its own were deleted.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "shape",
        include_str!("bigint_objects/shape.js"),
        include_str!("bigint_objects/shape.txt"),
    ),
    (
        "conversions",
        include_str!("bigint_objects/conversions.js"),
        include_str!("bigint_objects/conversions.txt"),
    ),
    (
        "calls",
        include_str!("bigint_objects/calls.js"),
        include_str!("bigint_objects/calls.txt"),
    ),
];

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_ours(script), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

fn text(source: &str) -> String {
    eval(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
        .to_string()
}

fn refused(source: &str, opcode: &str) {
    let error = eval(source).expect_err(source);
    assert!(
        error.contains("Unsupported") && error.contains(opcode),
        "{source}\n{error}"
    );
}

#[test]
fn a_wrapper_is_a_new_object_that_unboxes_to_its_bigint() {
    assert_eq!(
        text(
            "var a = Object(10n), b = Object(10n); \
             [typeof a, a === b, a == b, a == 10n, a === 10n, Object(a) === a, a.valueOf() === 10n, \
             Object.getPrototypeOf(a) === BigInt.prototype, Object.getOwnPropertyNames(a).length].join()"
        ),
        "object,false,false,true,false,true,true,true,0"
    );
}

#[test]
fn the_prototype_members_have_the_native_shape() {
    assert_eq!(
        text(
            "var s = Object.getOwnPropertyNames(BigInt.prototype).join(); \
             var t = Object.getOwnPropertySymbols(BigInt.prototype).length; \
             var d = Object.getOwnPropertyDescriptor(BigInt.prototype, 'toString'); \
             [s, t, BigInt.prototype.toString.length, BigInt.prototype.valueOf.name, d.writable, d.enumerable, d.configurable].join('|')"
        ),
        "toString,toLocaleString,valueOf,constructor|1|0|valueOf|true|false|true"
    );
}

#[test]
fn the_receiver_is_checked_before_the_radix() {
    assert_eq!(
        text(
            "var r = []; for (var f of [BigInt.prototype.valueOf, BigInt.prototype.toString, BigInt.prototype.toLocaleString]) { \
             for (var v of [undefined, null, 1, 'x', true, {}, Object(1)]) { \
             try { f.call(v, 99); } catch (e) { r.push(e.name + ': ' + e.message); } } } \
             r.length + ' ' + r[0] + ' ' + r.every(function (m) { return m === r[0]; })"
        ),
        "21 TypeError: 'this' value must be a BigInt or BigIntObject true"
    );
}

#[test]
fn a_radix_outside_two_to_thirty_six_is_a_range_error() {
    assert_eq!(
        text(
            "var r = []; for (var radix of [0, 1, 37, Infinity, NaN, -2]) { \
             try { (1n).toString(radix); } catch (e) { r.push(e.name + ': ' + e.message); } } \
             r.length + ' ' + r[0]"
        ),
        "6 RangeError: toString() radix argument must be between 2 and 36"
    );
}

#[test]
fn a_bigint_or_its_wrapper_has_no_json_form() {
    assert_eq!(
        text(
            "var r = []; for (var v of [1n, Object(1n), {a: 1n}, [Object(2n)], {a: {b: Object(3n)}}]) { \
             try { JSON.stringify(v); } catch (e) { r.push(e.name + ': ' + e.message); } } \
             r.length + ' ' + r[0] + ' ' + r.every(function (m) { return m === r[0]; })"
        ),
        "5 TypeError: JSON.stringify cannot serialize BigInt. true"
    );
}

#[test]
fn a_function_receives_the_bigint_boxed_unless_it_is_strict() {
    assert_eq!(
        text(
            "function sloppy() { return typeof this; } function strict() { 'use strict'; return typeof this; } \
             [sloppy.call(1n), strict.call(1n), sloppy.call(Object(1n)), strict.call(Object(1n))].join()"
        ),
        "object,bigint,object,object"
    );
}

#[test]
fn bigint_is_called_not_constructed() {
    assert_eq!(
        text(
            "var r = []; var B = BigInt; \
             try { new BigInt(1); } catch (e) { r.push(e.name + ': ' + e.message); } \
             try { new B(1); } catch (e) { r.push(e.name + ': ' + e.message); } \
             try { new (BigInt)(); } catch (e) { r.push(e.name + ': ' + e.message); } \
             r.push(B(3) + B('4') + B(true) + B(Object(5n))); r.join('|')"
        ),
        "TypeError: function is not a constructor (evaluating 'new BigInt(1)')|\
         TypeError: function is not a constructor (evaluating 'new B(1)')|\
         TypeError: function is not a constructor (evaluating 'new (BigInt)()')|13"
    );
    refused("class X extends BigInt {} new X(1)", "class heritage");
}

#[test]
fn a_replaced_hook_is_unsupported_not_ignored() {
    refused(
        "var o = Object(1n); o.valueOf = function () { return 9n; }; o + 1n",
        "Symbol.toPrimitive",
    );
    refused(
        "var old = BigInt.prototype.toString; BigInt.prototype.toString = function () { return 'T'; }; String(Object(1n))",
        "Symbol.toPrimitive",
    );
    refused(
        "var o = Object(1n); o[Symbol.toPrimitive] = function () { return 5n; }; o + 1n",
        "Symbol.toPrimitive",
    );
    refused(
        "var o = Object(1n); Object.setPrototypeOf(o, null); o + 1n",
        "Symbol.toPrimitive",
    );
}

#[test]
fn what_needs_script_inside_a_conversion_is_refused_by_name() {
    // A `toJSON` that a BigInt reaches would run before JSON refuses it.
    refused(
        "BigInt.prototype.toJSON = function () { return 'J'; }; JSON.stringify(1n)",
        "toJSON",
    );
    refused(
        "BigInt.prototype.toJSON = function () { return 'J'; }; JSON.stringify({a: Object(2n)})",
        "toJSON",
    );
    // An ordinary object as the radix would need its script `valueOf`.
    refused(
        "(255n).toString({valueOf: function () { return 16; }})",
        "op_call",
    );
    // The elements of a typed array are converted by the typed array.
    refused("new BigInt64Array([Object(5n)])[0]", "op_get_by_val");
    // Object.prototype's toString and valueOf are reached only without BigInt's.
    refused(
        "delete BigInt.prototype.toString; (1n).toString()",
        "op_call",
    );
}

#[test]
fn a_wrapper_is_never_strictly_equal_to_an_element_of_a_bigint_view() {
    assert_eq!(
        text(
            "var a = new BigInt64Array([0n, 1n]); \
             [a.includes(Object(0n)), a.indexOf(Object(1n)), a.lastIndexOf(Object(1n)), a.includes(1n), a.indexOf(1n)].join()"
        ),
        "false,-1,-1,true,1"
    );
}

#[test]
fn a_radix_may_be_a_wrapper() {
    assert_eq!(
        text(
            "(255n).toString(Object(16)) + Object(255n).toString(new Number(2)) + (255n).toString(new String('8'))"
        ),
        "ff11111111377"
    );
}

#[test]
fn a_wrapper_increments_and_compounds_as_its_bigint() {
    assert_eq!(
        text(
            "var o = Object(7n); o++; ++o; var p = Object(7n); p -= 1n; var q = Object(2n); q **= 3n; \
             [typeof o, o, typeof p, p, q].join()"
        ),
        "bigint,9,bigint,6,8"
    );
}

#[test]
fn strict_code_cannot_store_on_a_bigint() {
    assert_eq!(
        text(
            "(function () { 'use strict'; try { var b = 1n; b.x = 2; } catch (e) { return e.name + ': ' + e.message; } })()"
        ),
        "TypeError: Attempted to assign to readonly property."
    );
    assert_eq!(text("var b = 1n; b.x = 2; typeof b.x"), "undefined");
}
