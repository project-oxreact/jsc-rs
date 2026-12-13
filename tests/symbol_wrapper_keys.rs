// SPDX-License-Identifier: BSD-3-Clause

//! Boxed symbol keys and arguments through the ordinary conversion hooks.
//!
//! When `Symbol.prototype[Symbol.toPrimitive]` is missing, null or undefined,
//! `ToPropertyKey` and `ToString` consult the wrapper's `toString` and
//! `valueOf`. A script getter or function runs once, its exception propagates,
//! and a nullish base rejects computed access before either hook runs. The same
//! conversion is shared by computed reads, calls, deletes and
//! `String.prototype.concat`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const TP = Symbol.toPrimitive;
function save(name) { return Object.getOwnPropertyDescriptor(Symbol.prototype, name); }
function restore(name, d) { if (d) Object.defineProperty(Symbol.prototype, name, d); else delete Symbol.prototype[name]; }
function withoutHook(f) { const d = save(TP); delete Symbol.prototype[TP]; try { return f(); } finally { restore(TP, d); } }
function withMethod(name, desc, f) { const d = save(name); Object.defineProperty(Symbol.prototype, name, desc); try { return f(); } finally { restore(name, d); } }
function withScriptString(text, f) { return withoutHook(function () { return withMethod("toString", { value: function () { return text; }, configurable: true }, f); }); }
function withStringThrows(message, f) { return withoutHook(function () { return withMethod("toString", { value: function () { throw new Error(message); }, configurable: true }, f); }); }
function withStringUndefined(f) { return withoutHook(function () { return withMethod("toString", { value: undefined, configurable: true }, f); }); }
function withToStringGetter(f) {
    const d = save("toString");
    let gets = 0, calls = 0;
    Object.defineProperty(Symbol.prototype, "toString", { get() { ++gets; return function () { ++calls; return "g"; }; }, configurable: true });
    try { return [f(), gets, calls]; } finally { restore("toString", d); }
}
show("getIntrinsicSymbolKey", function () { const s = Symbol("x"), o = {}; o[s] = 1; return o[Object(s)]; });
show("getNullHook", function () { return withMethod(TP, { value: null, configurable: true }, function () { return ({ "Symbol()": 2 })[Object(Symbol())]; }); });
show("getUndefinedHook", function () { return withMethod(TP, { value: undefined, configurable: true }, function () { return ({ "Symbol()": 3 })[Object(Symbol())]; }); });
show("getScriptToString", function () { return withScriptString("foo", function () { return ({ foo: 4 })[Object(Symbol())]; }); });
show("getScriptToStringGetter", function () { return withoutHook(function () { return withToStringGetter(function () { return ({ g: 8 })[Object(Symbol())]; }); }); });
show("callScriptToString", function () { return withScriptString("m", function () { return ({ m() { return 5; } })[Object(Symbol())](); }); });
show("concatScriptToString", function () { return withScriptString("foo", function () { return "".concat(Object(Symbol())); }); });
show("concatScriptToStringGetter", function () { return withoutHook(function () { return withToStringGetter(function () { return "".concat(Object(Symbol())); }); }); });
show("keyScriptToStringThrows", function () { return withStringThrows("key", function () { return ({})[Object(Symbol())]; }); });
show("concatScriptToStringThrows", function () { return withStringThrows("str", function () { return "".concat(Object(Symbol())); }); });
show("undefinedToStringNumber", function () { return withStringUndefined(function () { return +Object(Symbol()); }); });
show("undefinedToStringString", function () { return withStringUndefined(function () { return String(Object(Symbol())); }); });
show("undefinedToStringConcat", function () { return withStringUndefined(function () { return "".concat(Object(Symbol())); }); });
show("nullishBaseKeyOrder", function () { const log = []; const k = { toString() { log.push("hook"); return "x"; } }; let e; try { null[k]; } catch (x) { e = x.name + ":" + x.message; } return [e, log]; });
show("nullishCallKeyOrder", function () { const log = []; const k = { toString() { log.push("hook"); return "x"; } }; let e; try { null[k](); } catch (x) { e = x.name + ":" + x.message; } return [e, log]; });
show("deleteScriptKey", function () { return withScriptString("d", function () { const o = { d: 1 }; return [delete o[Object(Symbol())], o.d]; }); });
show("concatArray", function () { return [1].concat([2]).length + [1].concat(new String("a")).length; });
show("concatPlainObject", function () { return "".concat({}) + "|" + "".concat({ [Symbol.toStringTag]: "T" }); });
show("keyTagGetter", function () { return ({ "[object T]": 10 })[{ get [Symbol.toStringTag]() { return "T"; } }]; });
"#;

const EXPECTED: &str = r#"getIntrinsicSymbolKey:1
getNullHook:2
getUndefinedHook:3
getScriptToString:4
getScriptToStringGetter:[8,1,1]
callScriptToString:5
concatScriptToString:"foo"
concatScriptToStringGetter:["g",1,1]
keyScriptToStringThrows:Error:"key"
concatScriptToStringThrows:Error:"str"
undefinedToStringNumber:TypeError:"Cannot convert a symbol to a number"
undefinedToStringString:TypeError:"Cannot convert a symbol to a string"
undefinedToStringConcat:TypeError:"Cannot convert a symbol to a string"
nullishBaseKeyOrder:["TypeError:null is not an object (evaluating 'null[k]')",[]]
nullishCallKeyOrder:["TypeError:null is not an object (evaluating 'null[k]')",[]]
deleteScriptKey:[true,null]
concatArray:4
concatPlainObject:"[object Object]|[object T]"
keyTagGetter:10
"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run symbol wrapper shell")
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

#[test]
fn symbol_wrapper_keys_print_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed symbol wrapper keys", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn symbol_wrapper_key_hooks_use_the_instruction_budget() {
    for source in [
        r#"
            delete Symbol.prototype[Symbol.toPrimitive];
            Object.defineProperty(Symbol.prototype, "toString", { value: function () { for (;;) {} }, configurable: true });
            String(Object(Symbol()));
        "#,
        r#"
            delete Symbol.prototype[Symbol.toPrimitive];
            Object.defineProperty(Symbol.prototype, "toString", { value: function () { for (;;) {} }, configurable: true });
            ({})[Object(Symbol())];
        "#,
        r#"
            delete Symbol.prototype[Symbol.toPrimitive];
            Object.defineProperty(Symbol.prototype, "toString", { value: function () { for (;;) {} }, configurable: true });
            "".concat(Object(Symbol()));
        "#,
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(code.execute_value(2_000), Err(Error::BudgetExceeded(_))),
            "{source}"
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn symbol_wrapper_keys_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native symbol wrapper keys", &expected);
    assert_success("rust symbol wrapper keys", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
