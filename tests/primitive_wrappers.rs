// SPDX-License-Identifier: BSD-3-Clause
//! `Number` and `Boolean` as real constructors, their prototypes, and the
//! wrapper objects of numbers and booleans, through the shell: `Object(1)`,
//! `new Number`, `new Boolean`, the prototype members and their receiver
//! errors, the identity of a wrapper, and the ordinary default conversions
//! that read the primitive out of one.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test primitive_wrappers -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! A conversion that would have to call script, because `valueOf`, `toString`
//! or `Symbol.toPrimitive` of a wrapper was replaced, stops with an explicit
//! unsupported error, and so do the forms that have no value here. The tests
//! below pin each of those.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "shape",
        include_str!("primitive_wrappers/shape.js"),
        include_str!("primitive_wrappers/shape.txt"),
    ),
    (
        "construct",
        include_str!("primitive_wrappers/construct.js"),
        include_str!("primitive_wrappers/construct.txt"),
    ),
    (
        "receivers",
        include_str!("primitive_wrappers/receivers.js"),
        include_str!("primitive_wrappers/receivers.txt"),
    ),
    (
        "conversions",
        include_str!("primitive_wrappers/conversions.js"),
        include_str!("primitive_wrappers/conversions.txt"),
    ),
    (
        "locale",
        include_str!("primitive_wrappers/locale.js"),
        include_str!("primitive_wrappers/locale.txt"),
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

#[test]
fn number_and_boolean_are_constructors_with_their_prototypes() {
    let source = "[typeof Number, typeof Boolean, Number.prototype.constructor === Number, \
        Boolean.prototype.constructor === Boolean, Object.getPrototypeOf(new Number(1)) === Number.prototype, \
        Object.getPrototypeOf(true) === Boolean.prototype, globalThis.Number === Number].join()";
    assert_eq!(text(source), "function,function,true,true,true,true,true");
}

#[test]
fn a_wrapper_is_a_new_object_that_holds_the_primitive() {
    assert_eq!(
        text("var w = Object(1); [typeof w, w === 1, w == 1, w.valueOf() === 1].join()"),
        "object,false,true,true"
    );
    assert_eq!(text("Object(1) === Object(1)"), "false");
    assert_eq!(text("var w = new Number(3); Object(w) === w"), "true");
    assert_eq!(text("new Boolean(false) ? 'yes' : 'no'"), "yes");
    assert_eq!(
        text("typeof Number('4') + typeof new Number('4')"),
        "numberobject"
    );
}

#[test]
fn the_held_primitive_is_not_a_property() {
    assert_eq!(
        text(
            "var w = new Number(5); w.a = 1; [Object.getOwnPropertyNames(w).join(), Reflect.ownKeys(w).length, Object.getOwnPropertySymbols(w).length].join('|')"
        ),
        "a|1|0"
    );
    assert_eq!(
        text("JSON.stringify(Object.getOwnPropertyDescriptors(new Boolean(true)))"),
        "{}"
    );
}

#[test]
fn a_wrapper_in_a_property_key_names_its_primitive() {
    assert_eq!(
        text(
            "var o = {}; o[new Number(3)] = 'a'; o[Object(true)] = 'b'; Object.keys(o).join() + o[3] + o.true + (new Number(3) in o)"
        ),
        "3,trueabtrue"
    );
}

#[test]
fn members_reject_what_is_not_their_primitive() {
    for (source, message) in [
        (
            "Number.prototype.toString.call({})",
            "thisNumberValue called on incompatible object",
        ),
        (
            "Number.prototype.valueOf.call('x')",
            "thisNumberValue called on incompatible string",
        ),
        (
            "Number.prototype.toFixed.call(true)",
            "thisNumberValue called on incompatible boolean",
        ),
        (
            "Number.prototype.valueOf.call(new Boolean(1))",
            "thisNumberValue called on incompatible object",
        ),
        ("Boolean.prototype.valueOf.call(1)", "Type error"),
        (
            "Boolean.prototype.toString.call(new Number(1))",
            "Type error",
        ),
    ] {
        let guarded =
            format!("try {{ {source}; 'no error' }} catch (e) {{ e.name + ': ' + e.message }}");
        let expected = if message == "Type error" {
            "TypeError: Type error".to_string()
        } else {
            format!("TypeError: {message}")
        };
        assert_eq!(text(&guarded), expected, "{source}");
    }
}

#[test]
fn number_formatting_range_errors_name_their_limits() {
    for (source, message) in [
        (
            "(1).toString(1)",
            "toString() radix argument must be between 2 and 36",
        ),
        (
            "(1).toFixed(101)",
            "toFixed() argument must be between 0 and 100",
        ),
        (
            "(1).toExponential(-1)",
            "toExponential() argument must be between 0 and 100",
        ),
        (
            "(1).toPrecision(0)",
            "toPrecision() argument must be between 1 and 100",
        ),
    ] {
        let guarded =
            format!("try {{ {source}; 'no error' }} catch (e) {{ e.name + ': ' + e.message }}");
        assert_eq!(text(&guarded), format!("RangeError: {message}"), "{source}");
    }
}

#[test]
fn sloppy_code_boxes_a_primitive_this_and_strict_code_does_not() {
    let source = "Number.prototype.kind = function () { return typeof this; }; \
        Number.prototype.strictKind = function () { 'use strict'; return typeof this; }; \
        Boolean.prototype.kind = function () { return typeof this; }; \
        [(1).kind(), (1).strictKind(), true.kind()].join()";
    assert_eq!(text(source), "object,number,object");
}

#[test]
fn strict_code_cannot_store_on_a_number_and_sloppy_code_is_ignored() {
    let strict =
        "'use strict'; var r; try { (1).x = 1; r = 'stored' } catch (e) { r = e.message } r";
    assert_eq!(text(strict), "Attempted to assign to readonly property.");
    assert_eq!(text("(1).x = 1; typeof (1).x"), "undefined");
}

#[test]
fn big_ints_and_wasm_globals_keep_their_conversions() {
    assert_eq!(text("1n == new Number(1)"), "true");
    assert_eq!(text("BigInt(new Number(5)) + 1n + ''"), "6");
    assert_eq!(text("new BigInt64Array([7n])[0] + ''"), "7");
    assert_eq!(
        text("try { new Number(1) + 1n } catch (e) { e.name }"),
        "TypeError"
    );
    assert_eq!(
        text(
            "var g = new WebAssembly.Global({value: 'i32'}, 7); [g + 1, Number(g), new Number(g).valueOf()].join()"
        ),
        "8,7,7"
    );
}

#[test]
fn a_replaced_primitive_hook_is_unsupported_not_ignored() {
    for source in [
        "var old = Number.prototype.valueOf; Number.prototype.valueOf = function () { return 42; }; new Number(1) + 1",
        "Number.prototype.toString = function () { return 'T'; }; String(new Number(1))",
        "var n = new Number(1); n.valueOf = function () { return 9; }; n + 1",
        "var n = new Number(1); Object.defineProperty(n, Symbol.toPrimitive, {value: function () { return 9; }}); n + 1",
        "Boolean.prototype.valueOf = function () { return true; }; new Boolean(false) + 1",
    ] {
        let error = eval(source).unwrap_err();
        assert!(
            error.contains("Unsupported") && error.contains("Symbol.toPrimitive"),
            "{source}\n{error}"
        );
    }
}

#[test]
fn a_constructor_called_through_reflect_uses_the_prototype_of_new_target() {
    assert_eq!(
        text(
            "function F() {} F.prototype = {marker: 1}; function G() {} G.prototype = null; \
             var n = Reflect.construct(Number, [5], F), s = Reflect.construct(String, ['ab'], F), \
             b = Reflect.construct(Boolean, [0], F), d = Reflect.construct(Number, [7], G); \
             [Object.getPrototypeOf(n) === F.prototype, n.marker, Object.getPrototypeOf(s) === F.prototype, s.length, s[1], \
             Object.getPrototypeOf(b) === F.prototype, Object.getPrototypeOf(d) === Number.prototype, \
             Number.prototype.valueOf.call(n), String.prototype.valueOf.call(s), Boolean.prototype.valueOf.call(b), \
             Number.prototype.valueOf.call(d)].join()"
        ),
        "true,1,true,2,b,true,true,5,ab,false,7"
    );
}

#[test]
fn a_proxy_new_target_is_refused_because_its_prototype_runs_a_trap() {
    let error = eval(
        "var p = new Proxy(function () {}, { get: function () { return {}; } }); Reflect.construct(Number, [1], p)",
    )
    .unwrap_err();
    assert!(error.contains("constructor prototype accessor"), "{error}");
}

#[test]
fn what_has_no_value_here_is_refused_by_name() {
    for source in [
        // Only the default locale has data here.
        "(1234.5).toLocaleString('de-DE')",
        "(0.5).toLocaleString(undefined, {style: 'percent'})",
        // Calling or constructing through the function object's own methods.
        "Number.call(null, '5')",
        // An element of a typed array would need the wrapper's conversion.
        "new Uint8Array([new Number(2)])[0]",
    ] {
        let error = eval(source).unwrap_err();
        assert!(error.contains("Unsupported"), "{source}\n{error}");
    }
}
