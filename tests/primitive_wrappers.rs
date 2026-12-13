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
fn a_proxy_new_target_runs_its_prototype_trap() {
    assert_eq!(
        text(
            r#"
            let log = [];
            let proto = { marker: 9 };
            let p = new Proxy(function () {}, {
                get(t, k, r) {
                    log.push(String(k));
                    return k === "prototype" ? proto : Reflect.get(t, k, r);
                }
            });
            let n = Reflect.construct(Number, [{ valueOf() { log.push("val"); return 4; } }], p);
            let b = Reflect.construct(Boolean, [false], p);
            [
                log.join(","),
                Object.getPrototypeOf(n) === proto,
                n.marker,
                Number.prototype.valueOf.call(n),
                Object.getPrototypeOf(b) === proto,
                Boolean.prototype.valueOf.call(b),
            ].join("|")
            "#
        ),
        "val,prototype,prototype|true|9|4|true|false"
    );
}

#[test]
fn call_number_through_its_function_prototype() {
    assert_eq!(eval("Number.call(null, '5')").unwrap().to_string(), "5");
}

#[test]
fn what_has_no_value_here_is_refused_by_name() {
    for source in [
        // Only the default locale has data here.
        "(1234.5).toLocaleString('de-DE')",
        "(0.5).toLocaleString(undefined, {style: 'percent'})",
    ] {
        let error = eval(source).unwrap_err();
        assert!(error.contains("Unsupported"), "{source}\n{error}");
    }
}

#[test]
fn numeric_builtins_work_as_proxy_targets_traps_and_accessors() {
    assert_eq!(
        text(
            r#"
            let pNum = new Proxy(Number, {});
            let pBig = new Proxy(BigInt, {});
            let pParseInt = new Proxy(parseInt, {});
            let pParseFloat = new Proxy(parseFloat, {});
            let pIsNaN = new Proxy(isNaN, {});
            let pIsFinite = new Proxy(isFinite, {});
            let pNumIsNaN = new Proxy(Number.isNaN, {});
            let pNumIsFinite = new Proxy(Number.isFinite, {});
            let pNumIsInt = new Proxy(Number.isInteger, {});
            let pNumIsSafe = new Proxy(Number.isSafeInteger, {});
            let pAsIntN = new Proxy(BigInt.asIntN, {});
            let pAsUintN = new Proxy(BigInt.asUintN, {});
            let pNumVal = new Proxy(Number.prototype.valueOf, {});
            let pNumStr = new Proxy(Number.prototype.toString, {});
            let pBigVal = new Proxy(BigInt.prototype.valueOf, {});
            let pBigStr = new Proxy(BigInt.prototype.toString, {});

            let nObj = new pNum("42");
            let bigCtorErr;
            try { new pBig(1); bigCtorErr = "no error"; } catch (e) { bigCtorErr = e.name; }
            let parseIntCtorErr;
            try { new pParseInt("1"); parseIntCtorErr = "no error"; } catch (e) { parseIntCtorErr = e.name; }
            let bigErr;
            try { pBig(1.5); bigErr = "no error"; } catch (e) { bigErr = e.name; }
            let recvErr;
            try { pNumVal.call({}); recvErr = "no error"; } catch (e) { recvErr = e.name; }

            let acc = {};
            Object.defineProperty(acc, "n", { get: Number });
            Object.defineProperty(acc, "numVal", { get: Number.prototype.valueOf });
            Object.defineProperty(acc, "bigVal", { get: BigInt.prototype.valueOf });
            Object.defineProperty(acc, "pi", { get: parseInt });
            Object.defineProperty(acc, "pf", { get: parseFloat });
            Object.defineProperty(acc, "in", { get: isNaN });
            Object.defineProperty(acc, "if", { get: isFinite });
            Object.defineProperty(acc, "set", { set: Number });
            acc.set = "7";

            let numAccErr;
            try { acc.numVal; numAccErr = "no error"; } catch (e) { numAccErr = e.name; }
            let bigAccErr;
            try { acc.bigVal; bigAccErr = "no error"; } catch (e) { bigAccErr = e.name; }

            let trapProxy = new Proxy({ a: 1 }, { get: Number });
            let trapParseInt = new Proxy({ "16": 9 }, { has: Number.isFinite });

            [
                pNum("42"),
                typeof nObj,
                nObj instanceof Number,
                nObj.valueOf(),
                pBig("123"),
                bigCtorErr,
                parseIntCtorErr,
                bigErr,
                recvErr,
                pParseInt("0x10"),
                pParseFloat("3.25"),
                pIsNaN("abc"),
                pIsFinite("42"),
                pNumIsNaN("abc"),
                pNumIsFinite(42),
                pNumIsInt(4.0),
                pNumIsSafe(9007199254740991),
                pAsIntN(8, 255n),
                pAsUintN(8, -1n),
                pNumVal.call(new Number(9)),
                pNumStr.call(255, 16),
                pBigVal.call(Object(7n)),
                pBigStr.call(255n, 16),
                acc.n,
                Number.isNaN(acc.pi),
                Number.isNaN(acc.pf),
                acc.in,
                acc.if,
                numAccErr,
                bigAccErr,
                Number.isNaN(trapProxy.a),
                ("16" in trapParseInt),
            ].join("|")
            "#
        ),
        "42|object|true|42|123|TypeError|TypeError|RangeError|TypeError|16|3.25|true|true|false|true|true|true|-1|255|9|ff|7|ff|0|true|true|true|false|TypeError|TypeError|true|false"
    );
}

#[test]
fn numeric_spread_construct_and_locale_extra_args() {
    assert_eq!(
        text(
            r#"
            let errs = [];
            for (let fn of [
                () => new parseInt("1"),
                () => new parseFloat("1"),
                () => new isNaN(1),
                () => new isFinite(1),
                () => new Number.isNaN(1),
                () => new Number.parseInt("1"),
                () => new Math.abs(1),
            ]) {
                try { fn(); errs.push("ok"); } catch (e) { errs.push(e.name); }
            }
            let nObj = new Number(...[{ valueOf() { return 42; } }]);
            let nEmpty = new Number(...[]);
            [
                errs.join(","),
                typeof nObj,
                nObj.valueOf(),
                nEmpty.valueOf(),
                Number.isNaN(...[NaN]),
                Number.isFinite(...[42]),
                Number.isInteger(...[4]),
                Number.isSafeInteger(...[42]),
                Number.parseInt(...[{ toString() { return "ff"; } }, { valueOf() { return 16; } }]),
                Number.parseFloat(...[{ toString() { return "3.25"; } }]),
                Math.hypot(...[3, 4]),
                (1234).toLocaleString(undefined, undefined, 1),
            ].join("|")
            "#
        ),
        "TypeError,TypeError,TypeError,TypeError,TypeError,TypeError,TypeError|object|42|0|true|true|true|true|255|3.25|5|1,234"
    );
}
