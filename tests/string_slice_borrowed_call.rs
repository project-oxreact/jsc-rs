// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.slice` reached through an explicit `.call`/`.apply` on the
//! prototype object: the receiver goes through the same first-class borrowed
//! path as `String.prototype.at`, with observable ToString, ToIntegerOrInfinity
//! on start and end, shadowing, and conversion errors. The ignored test runs a
//! bounded corpus against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_slice_borrowed_call -- --ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(1_000_000).unwrap()
}

fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

fn truth(expected: bool) -> RuntimeValue {
    jsc_rs::values::ValueBits::from_bool(expected).into()
}

/// The completion of `source`, or the caught exception's name + message.
fn caught(source: &str) -> String {
    value(&format!(
        "try {{ {source}; \"ok\" }} catch (e) {{ e.name + ': ' + e.message }}"
    ))
    .as_utf16()
    .map(String::from_utf16_lossy)
    .unwrap()
}

#[test]
fn call_and_apply_extract_from_generic_receivers() {
    assert_eq!(
        value(r#"String.prototype.slice.call("abcdef", 1, 3)"#),
        text("bc")
    );
    assert_eq!(
        value(r#"String.prototype.slice.call("abcdef", -2)"#),
        text("ef")
    );
    assert_eq!(
        value(r#"String.prototype.slice.call("abcdef", 2, 1)"#),
        text("")
    );
    assert_eq!(
        value(r#"String.prototype.slice.call("abcdef")"#),
        text("abcdef")
    );
    // Primitive receivers coerce with ToString.
    assert_eq!(value(r#"String.prototype.slice.call(5, 0, 2)"#), text("5"));
    assert_eq!(
        value(r#"String.prototype.slice.call(true, 0, 4)"#),
        text("true")
    );
    // Lone surrogates are preserved as code units.
    assert_eq!(
        value(r#"String.prototype.slice.call("a\ud800b", 1).charCodeAt(0).toString(16)"#),
        text("d800")
    );
    // apply with an argument list.
    assert_eq!(
        value(r#"String.prototype.slice.apply("abcdef", [1, 3])"#),
        text("bc")
    );
    assert_eq!(
        value(r#"String.prototype.slice.apply("abcdef", [-2])"#),
        text("ef")
    );
    assert_eq!(
        value(r#"String.prototype.slice.apply("abcdef", [])"#),
        text("abcdef")
    );
    // A script toString runs in a VM frame.
    assert_eq!(
        value(r#"String.prototype.slice.call({toString(){return "xyz"}}, 0, 2)"#),
        text("xy")
    );
}

#[test]
fn conversion_errors_match_the_reference() {
    assert_eq!(
        caught(r#"String.prototype.slice.call(null, 0)"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.slice.call(undefined, 0)"#),
        "TypeError: Type error"
    );
    assert_eq!(
        caught(r#"String.prototype.slice.call("abcdef", Symbol())"#),
        "TypeError: Cannot convert a symbol to a number"
    );
    assert_eq!(
        caught(r#"String.prototype.slice.call("abcdef", 1n)"#),
        "TypeError: Conversion from 'BigInt' to 'number' is not allowed."
    );
    // A hook that throws propagates.
    assert_eq!(
        caught(r#"String.prototype.slice.call({toString(){ throw new RangeError("hook") }}, 0)"#),
        "RangeError: hook"
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    // A concrete function on String.prototype is called, with the prototype as
    // its receiver (so the argument is undefined), exactly as in the reference.
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.slice = function (a, b) { return "shadow:" + this + ":" + a + ":" + b };
                String.prototype.slice.call("abc", 1, 2)"#
        ),
        text("shadow:abc:1:2")
    );
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.slice = 5;
                String.prototype.slice.call("abc", 1)"#
        ),
        "TypeError: String.prototype.slice.call is not a function. (In 'String.prototype.slice.call(\"abc\", 1)', 'String.prototype.slice.call' is undefined)"
    );
    // Without a shadow the borrowed intrinsic runs.
    assert_eq!(
        value(r#"String.prototype.slice.call("abcdef", 1, 3)"#),
        text("bc")
    );
}

#[test]
fn first_class_descriptors_ropes_wrappers_cross_realm_and_budgets() {
    // Real first-class descriptors for repeat, slice, substring, substr.
    assert_eq!(
        value(
            r#"[["repeat", 1], ["slice", 2], ["substring", 2], ["substr", 2]].map(function (entry) {
                var d = Object.getOwnPropertyDescriptor(String.prototype, entry[0]);
                return [
                    d.writable, d.enumerable, d.configurable,
                    typeof d.value, d.value.length === entry[1], d.value.name === entry[0],
                    Object.getPrototypeOf(d.value) === Function.prototype
                ].join(",");
            }).join("|")"#
        ),
        text(
            "true,false,true,function,true,true,true|true,false,true,function,true,true,true|true,false,true,function,true,true,true|true,false,true,function,true,true,true"
        )
    );
    for m in ["repeat", "slice", "substring", "substr"] {
        assert_eq!(
            caught(&format!("new String.prototype.{m}()")),
            format!(
                "TypeError: function is not a constructor (evaluating 'new String.prototype.{m}()')"
            )
        );
    }
    // Object whose valueOf returns undefined converts to NaN (0), not omitted end/length.
    assert_eq!(
        value(
            r#"var u = { valueOf() { return undefined; } };
               [
                   "abcdef".slice(2, u),
                   "abcdef".substring(2, u),
                   "abcdef".substr(2, u),
                   "abcdef".slice(2, undefined),
                   "abcdef".substring(2, undefined),
                   "abcdef".substr(2, undefined)
               ].join("|")"#
        ),
        text("|ab||cdef|cdef|cdef")
    );
    // Rope-aware slicing on large ropes without flattening, plus flat vs rope equivalence.
    assert_eq!(
        value(
            r#"var big = "abcd".repeat(500000);
               var head = big.slice(0, 6);
               var tail = big.slice(-6);
               var sub = big.substring(1999996, 2000000);
               var str = big.substr(-5, 4);
               var mid = big.slice(100000, 1900000);
               var flat = "a\ud83d\ude00bcdef";
               var rope = "a\ud83d".repeat(1) + "\ude00bcdef";
               [
                   head, tail, sub, str, mid.length, mid[0], mid[mid.length - 1],
                   flat.slice(1, 3) === rope.slice(1, 3),
                   flat.substring(4, 1) === rope.substring(4, 1),
                   flat.substr(-5, 3) === rope.substr(-5, 3)
               ].join("|")"#
        ),
        text("abcdab|cdabcd|abcd|dabc|1800000|a|d|true|true|true")
    );
    // Aliases, overridden wrappers, delete, cross-realm errors, GC and native stack frames.
    assert_eq!(
        value(
            r#"var g = createGlobalObject();
               var te = false, re = false, oom = false;
               try { g.String.prototype.repeat.call(null, 1); } catch (e) { te = e instanceof g.TypeError && !(e instanceof TypeError); }
               try { g.String.prototype.repeat.call("a", -1); } catch (e) { re = e instanceof g.RangeError && !(e instanceof RangeError); }
               try { g.String.prototype.repeat.call("ab", 1 << 30); } catch (e) { oom = e instanceof g.RangeError && !(e instanceof RangeError); }
               var w = new g.String("raw");
               w.toString = function () { gc(); return "abcdef"; };
               var r1 = String.prototype.slice.call(w, { valueOf() { gc(); return 1; } }, { valueOf() { gc(); return -1; } });
               var r2 = g.String.prototype.repeat.call(w, { valueOf() { gc(); return 2; } });
               var r3 = Reflect.apply(String.prototype.substring, "abcdef", [4, 1]);
               var r4 = String.prototype.substr.bind("abcdef", -3)(2);
               [te, re, oom, r1, r2, r3, r4, "abcdef".slice(...[1, 4])].join("|")"#
        ),
        text("true|true|true|bcde|abcdefabcdef|bcd|de|bcd")
    );
    for (m, call) in [
        ("repeat", r#""a".repeat(2)"#),
        ("slice", r#""abc".slice(1)"#),
        ("substring", r#""abc".substring(1)"#),
        ("substr", r#""abc".substr(1)"#),
    ] {
        assert_eq!(
            caught(&format!("delete String.prototype.{m}; {call}")),
            format!(
                "TypeError: {}.{} is not a function. (In '{call}', '{}.{}' is undefined)",
                if m == "repeat" { "\"a\"" } else { "\"abc\"" },
                m,
                if m == "repeat" { "\"a\"" } else { "\"abc\"" },
                m
            )
        );
    }
    for (m, call) in [
        (
            "repeat",
            r#""a".repeat({ valueOf() { throw new Error("b"); } })"#,
        ),
        (
            "slice",
            r#""a".slice({ valueOf() { throw new Error("b"); } })"#,
        ),
        (
            "substring",
            r#""a".substring({ valueOf() { throw new Error("b"); } })"#,
        ),
        (
            "substr",
            r#""a".substr({ valueOf() { throw new Error("b"); } })"#,
        ),
    ] {
        assert_eq!(
            value(&format!(
                "try {{ {call}; false }} catch (e) {{ e.stack.indexOf(\"{m}@[native code]\") >= 0 }}"
            )),
            truth(true),
            "{m} stack frame"
        );
    }
    assert!(matches!(
        script(r#""abcdef".slice({ valueOf() { for (var i = 0; i < 1000; i++) {} return 1; } })"#)
            .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

/// Bounded corpus: fixed receivers by fixed argument lists through both .call
/// and .apply, plus shadowing and error cases. Non-ASCII units are written as
/// `\uXXXX` because the native shell reads `-e` bytes as Latin-1.
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", "a\ud800b\ud83d\ude00", 5, true, Object("abcdef")];
const args = [
    [], [0], [1], [1, 3], [-2], [2, 1], [NaN], [Infinity], [-Infinity],
    ["2"], [null], [undefined], [1, undefined], [Symbol()], [1n],
    [{toString(){ return 9 }}],
];
for (let i = 0; i < receivers.length; i++) {
    for (let k = 0; k < args.length; k++) {
        const list = args[k];
        show("call r" + i + " a" + k, function () {
            if (list.length === 0) return String.prototype.slice.call(receivers[i]);
            if (list.length === 1) return String.prototype.slice.call(receivers[i], list[0]);
            return String.prototype.slice.call(receivers[i], list[0], list[1]);
        });
        show("apply r" + i + " a" + k, () => String.prototype.slice.apply(receivers[i], list));
    }
}
show("nullish", () => String.prototype.slice.call(null, 0));
show("nullish2", () => String.prototype.slice.apply(undefined, [0]));
show("hook", () => String.prototype.slice.call({toString(){ return "wxyz" }}, 1, 3));
show("hook-throw", () => String.prototype.slice.call({toString(){ throw new RangeError("h") }}, 0));
show("shadow", function () {
    String.prototype.slice = function (a) { return "s:" + a; };
    let r = String.prototype.slice.call("abc", 1);
    String.prototype.slice = undefined;
    return r;
});
show("descriptor", function () {
    let d = Object.getOwnPropertyDescriptor(String.prototype, "at");
    return [String.prototype.at.length, d.writable, d.enumerable, d.configurable];
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_slice_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 8 receivers by 15 argument lists, call and apply, plus 5 fixed cases.
    let expected_lines = 262;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} borrowed-slice lines matched native JSC");
}

/// A missing environment variable is an error, not a skip.
#[test]
#[should_panic(expected = "JSC_RS_MISSING_PROBE must name the pinned jsc shell")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let native = std::env::var_os("JSC_RS_MISSING_PROBE")
        .expect("JSC_RS_MISSING_PROBE must name the pinned jsc shell");
    let _ = native;
}
