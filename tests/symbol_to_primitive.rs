// SPDX-License-Identifier: BSD-3-Clause

//! `Symbol.prototype[Symbol.toPrimitive]`: the method value, its descriptor and
//! metadata, extraction and `.call`, receiver checks, boxed symbol identity,
//! and ordinary conversion of symbol wrappers when the hook is missing or
//! null/undefined. The supported half of the pinned
//! `symbol-object-ordinary-toprimitive.js` stress runs unmodified apart from a
//! bounded loop; numeric conversion also runs replacement hooks. The tail's
//! script `valueOf`/`toString` overrides still reach comparison, arithmetic
//! and string-method conversions that cannot call script yet, so it is not
//! run here.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const key = Symbol.toPrimitive;
const method = Symbol.prototype[key];
const original = Object.getOwnPropertyDescriptor(Symbol.prototype, key);
function restore() {
    Object.defineProperty(Symbol.prototype, key, original);
}
function withHook(value, fn) {
    Object.defineProperty(Symbol.prototype, key, { value });
    try { return fn(); } finally { restore(); }
}
function withoutHook(fn) {
    delete Symbol.prototype[key];
    try { return fn(); } finally { restore(); }
}
function withProtoValue(fn) {
    const old = Object.getOwnPropertyDescriptor(Symbol.prototype, "valueOf");
    Object.defineProperty(Symbol.prototype, "valueOf", {
        value: function () { return 9; }, configurable: true
    });
    try { return fn(); } finally { Object.defineProperty(Symbol.prototype, "valueOf", old); }
}
function withProtoGetter(fn) {
    const old = Object.getOwnPropertyDescriptor(Symbol.prototype, "valueOf");
    let gets = 0, calls = 0;
    Object.defineProperty(Symbol.prototype, "valueOf", {
        get() { ++gets; return function () { ++calls; return 123; }; },
        configurable: true
    });
    try { return [fn(), gets, calls]; } finally { Object.defineProperty(Symbol.prototype, "valueOf", old); }
}
function withProtoString(fn) {
    const old = Object.getOwnPropertyDescriptor(Symbol.prototype, "toString");
    Object.defineProperty(Symbol.prototype, "toString", {
        value: function () { return "foo"; }, configurable: true
    });
    try { return fn(); } finally { Object.defineProperty(Symbol.prototype, "toString", old); }
}
show("typeof", () => typeof method);
show("descriptor", () => {
    let d = Object.getOwnPropertyDescriptor(Symbol.prototype, key);
    return [typeof d.value, d.writable, d.enumerable, d.configurable];
});
show("metadata", () => [
    method.name,
    method.length,
    Object.getPrototypeOf(method) === Function.prototype,
    Object.getOwnPropertyNames(method).join(",")
]);
show("nameDescriptor", () => Object.getOwnPropertyDescriptor(method, "name"));
show("lengthDescriptor", () => Object.getOwnPropertyDescriptor(method, "length"));
show("extraction", () => {
    let f = Symbol.prototype[Symbol.toPrimitive];
    let s = Symbol("x");
    return [typeof f, f.call(Object(s)) === s, f.call(s) === s];
});
show("boxedIdentity", () => {
    let s = Symbol("x");
    return [method.call(Object(s)) === s, Object(s) == s, method.call(Object(s), "string") === s];
});
show("symbolKeyIdentity", () => {
    let s = Symbol("x");
    let o = {};
    o[Object(s)] = 1;
    return [o[s], Object.keys(o).length];
});
show("receiverObject", () => method.call({}));
show("receiverNull", () => method.call(null));
show("receiverUndefined", () => method.call());
show("receiverNumber", () => method.call(1));
show("receiverString", () => method.call("x"));
show("receiverBoolean", () => method.call(false));
show("receiverPrototype", () => method.call(Symbol.prototype));
show("nullHook", () => withHook(null, () => {
    let w = Object(Symbol("x"));
    let threw = "";
    try { +w; } catch (e) { threw = e.name + ": " + e.message; }
    return [w == "Symbol(x)", `${w}`, threw, ({ "Symbol(x)": 1 })[w]];
}));
show("undefinedHook", () => withHook(undefined, () => {
    let w = Object(Symbol("x"));
    let threw = "";
    try { w <= ""; } catch (e) { threw = e.name + ": " + e.message; }
    return [Object(Symbol.iterator) != Symbol.iterator, threw, ({ "Symbol(x)": 2 })[w]];
}));
show("missingHook", () => withoutHook(() => {
    let w = Object(Symbol("x"));
    let numberThrew = "";
    let plusThrew = "";
    try { +w; } catch (e) { numberThrew = e.name + ": " + e.message; }
    try { "" + w; } catch (e) { plusThrew = e.name + ": " + e.message; }
    return [
        w == "Symbol(x)",
        `${w}`,
        String(w),
        numberThrew,
        plusThrew,
        ({ "Symbol(x)": 3 })[w]
    ];
}));
show("builtinConcat", () => {
    try { return "".concat(Object(Symbol("x"))); }
    catch (e) { return e.name + ": " + e.message; }
});
show("missingHookConcat", () => withoutHook(() => "".concat(Object(Symbol("x")))));
show("invalidHook", () => withHook(42, () => {
    try { +Object(Symbol()); } catch (e) { return e.name + ": " + e.message; }
    return "no error";
}));
show("customProtoValueOfOnly", () => {
    let w = Object(Symbol("x"));
    Object.setPrototypeOf(w, Object.create({ valueOf() { return 5; } }));
    return String(w);
});
show("customProtoStringTag", () => {
    let w = Object(Symbol("x"));
    Object.setPrototypeOf(w, Object.create({ valueOf() { return 5; }, [Symbol.toStringTag]: "T" }));
    return String(w);
});
show("customProtoKey", () => {
    let w = Object(Symbol("x"));
    Object.setPrototypeOf(w, Object.create({ valueOf() { return 5; } }));
    return { "[object Object]": 7 }[w];
});
show("nullPrototype", () => {
    let w = Object(Symbol("x"));
    Object.setPrototypeOf(w, null);
    try { return String(w); } catch (e) { return e.name + ": " + e.message; }
});
show("inheritedValueOf", () => withoutHook(() => withProtoValue(() => {
    let w = Object(Symbol("x"));
    return [+w, Number(w), w.valueOf()];
})));
show("inheritedValueOfGetter", () => withoutHook(() => withProtoGetter(() => {
    let w = Object(Symbol("x"));
    return [+w, Number(w)];
})));
show("inheritedToString", () => withoutHook(() => withProtoString(() => {
    let w = Object(Symbol("x"));
    return [String(w), w.toString()];
})));
show("wrapperOwnDescriptors", () => {
    let w = Object(Symbol("x"));
    return [
        w.hasOwnProperty("valueOf"),
        w.hasOwnProperty("toString"),
        w.hasOwnProperty("description"),
        Object.getOwnPropertyDescriptor(w, "valueOf") === undefined
    ];
});
show("wrapperInheritedDescriptor", () => {
    let d = Object.getOwnPropertyDescriptor(Symbol.prototype, "valueOf");
    return [
        typeof d.value, d.writable, d.enumerable, d.configurable,
        Object.getOwnPropertyDescriptor(Object(Symbol("x")), "valueOf") === undefined
    ];
});
show("restored", () => {
    let s = Symbol("x");
    return [method.call(Object(s)) === s, Object(s) == s];
});
"#;

const EXPECTED: &[&str] = &[
    r#"typeof:"function""#,
    r#"descriptor:["function",false,false,true]"#,
    r#"metadata:["[Symbol.toPrimitive]",1,true,"length,name"]"#,
    r#"nameDescriptor:{"value":"[Symbol.toPrimitive]","writable":false,"enumerable":false,"configurable":true}"#,
    r#"lengthDescriptor:{"value":1,"writable":false,"enumerable":false,"configurable":true}"#,
    r#"extraction:["function",true,true]"#,
    r#"boxedIdentity:[true,true,true]"#,
    r#"symbolKeyIdentity:[1,0]"#,
    r#"receiverObject:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverNull:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverUndefined:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverNumber:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverString:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverBoolean:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"receiverPrototype:TypeError:"Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object""#,
    r#"nullHook:[false,"Symbol(x)","TypeError: Cannot convert a symbol to a number",1]"#,
    r#"undefinedHook:[false,"TypeError: Cannot convert a symbol to a number",2]"#,
    r#"missingHook:[false,"Symbol(x)","Symbol(x)","TypeError: Cannot convert a symbol to a number","TypeError: Cannot convert a symbol to a string",3]"#,
    r#"builtinConcat:"TypeError: Cannot convert a symbol to a string""#,
    r#"missingHookConcat:"Symbol(x)""#,
    r#"invalidHook:"TypeError: Symbol.toPrimitive is not a function, undefined, or null""#,
    r#"customProtoValueOfOnly:"[object Object]""#,
    r#"customProtoStringTag:"[object T]""#,
    r#"customProtoKey:7"#,
    r#"nullPrototype:"TypeError: No default value""#,
    r#"inheritedValueOf:[9,9,9]"#,
    r#"inheritedValueOfGetter:[[123,123],2,2]"#,
    r#"inheritedToString:["foo","foo"]"#,
    r#"wrapperOwnDescriptors:[false,false,false,true]"#,
    r#"wrapperInheritedDescriptor:["function",true,false,true,true]"#,
    r#"restored:[true,true]"#,
];

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Symbol toPrimitive shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

fn webkit_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
fn to_primitive_matches_the_expected_transcript() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("rust Symbol toPrimitive", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn to_primitive_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(rust_shell(), None, SCRIPT);
    assert_success("native Symbol toPrimitive", &expected);
    assert_success("rust Symbol toPrimitive", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_ordinary_to_primitive_supported_half_matches_native() {
    let path = webkit_stress("symbol-object-ordinary-toprimitive.js");
    let source = fs::read_to_string(&path).expect("read symbol toPrimitive stress");
    let marker = "delete Symbol.prototype[Symbol.toPrimitive];";
    let head = source
        .split_once(marker)
        .map(|(head, _)| head)
        .expect("pinned stress tail marker is missing");
    let bounded = head.replace("testLoopCount", "3");
    assert_ne!(head, bounded, "pinned stress loop marker is missing");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &bounded);
    let actual = run_script(rust_shell(), None, &bounded);
    assert_success(
        "native symbol-object-ordinary-toprimitive.js head",
        &expected,
    );
    assert_success("rust symbol-object-ordinary-toprimitive.js head", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn numeric_conversion_uses_value_of_after_deleting_the_symbol_hook() {
    let output = run_script(
        rust_shell(),
        None,
        r#"delete Symbol.prototype[Symbol.toPrimitive];
           Object.defineProperty(Symbol.prototype, "valueOf", { value: function () { return 7; } });
           print(+Object(Symbol()))"#,
    );
    assert_success("symbol valueOf fallback", &output);
    assert_eq!(output.stdout, b"7\n");
}
