// SPDX-License-Identifier: BSD-3-Clause

//! Custom result constructors for `Array.from` and `Array.of`.
//!
//! The receiver constructor is called once (no arguments for the iterable
//! path, the array-like length for the indexed path, and the argument count
//! for `Array.of`). Each result index is defined with CreateDataProperty
//! semantics: typed and BigInt-view destinations use the integer-indexed
//! exotic, proxies use their `defineProperty` trap with the native error for
//! a falsy result, and frozen or read-only results report their native errors
//! before the synthetic `length` write. The iterator closes when a mapped or
//! stored value throws.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function show(label, f) { print(label + ":" + JSON.stringify(attempt(f))); }
function makeC(log) { function C() { log.push(JSON.stringify(Array.prototype.slice.call(arguments))); } return C; }
var log;
show("iterableArgs", function () { log = []; Array.from.call(makeC(log), [1, 2]); return log; });
show("arrayLikeArgs", function () { log = []; Array.from.call(makeC(log), { length: 2, 0: 'a', 1: 'b' }); return log; });
show("ofArgs", function () { log = []; Array.of.call(makeC(log), 'a', 'b'); return log; });
show("typedFromIterable", function () { return Array.from.call(Int32Array, [1, 2]); });
show("typedFromArrayLike", function () { var r = Array.from.call(Int32Array, { length: 2, 0: 1, 1: 2 }); return [r instanceof Int32Array, r.length, r[0], r[1]]; });
show("typedOf", function () { var r = Array.of.call(Int32Array, 1, 2); return [r instanceof Int32Array, r.length, r[0], r[1]]; });
show("bigFromIterable", function () { return Array.from.call(BigInt64Array, [1n, 2n]); });
show("bigOf", function () { var r = Array.of.call(BigInt64Array, 1n, 2n); return [r instanceof BigInt64Array, r.length, String(r[0]), String(r[1])]; });
show("bigOfNumber", function () { return Array.of.call(BigInt64Array, 1, 2); });
show("typedReturnLong", function () { function C() { return new Int32Array(4); } return Array.from.call(C, [1, 2]); });
show("typedReturnZero", function () { function C() { return new Int32Array(0); } return Array.from.call(C, { length: 2, 0: 1, 1: 2 }); });
show("frozen", function () { function C() { return Object.freeze({}); } return Array.from.call(C, [1]); });
show("preventExtensions", function () { function C() { return Object.preventExtensions({}); } return Array.of.call(C, 1); });
show("protoSetter", function () { log = []; var o = Object.create({ set 0(v) { log.push("setter:" + v); } }); function C() { return o; } Array.of.call(C, 7); return [o[0], log]; });
show("protoGetter", function () { var o = Object.create({ get 0() { throw new Error("getter"); } }); function C() { return o; } var r = Array.of.call(C, 7); return [r[0], Object.getOwnPropertyDescriptor(r, "0").value]; });
show("ownReadonly", function () { var o = {}; Object.defineProperty(o, "0", { value: 1, writable: false, configurable: false }); function C() { return o; } return Array.of.call(C, 2); });
show("proxyConstruct", function () { log = []; var P = new Proxy(function () {}, { construct: function (t, args) { log.push("args:" + JSON.stringify(args)); return {}; } }); Array.from.call(P, [1, 2]); Array.of.call(P, 'a', 'b'); return log; });
show("proxyReturnTyped", function () { var P = new Proxy(function () {}, { construct: function () { return new Int32Array(0); } }); return Array.from.call(P, [1]); });
show("proxyDefineFalse", function () { var P = new Proxy(function () {}, { construct: function () { return new Proxy({}, { defineProperty: function () { return false; } }); } }); return Array.of.call(P, 1); });
show("proxyConstructPrimitive", function () { var P = new Proxy(function () {}, { construct: function () { return 1; } }); return Array.of.call(P, 1); });
show("boundFrom", function () { function C(n) { this.n = n; } var B = C.bind(null); var r = Array.from.call(B, { length: 2, 0: 'a', 1: 'b' }); return [r.n, r[0], r[1], r.length, r instanceof B]; });
show("boundOf", function () { function C(n) { this.n = n; } var B = C.bind(null); var r = Array.of.call(B, 'a', 'b'); return [r.n, r[0], r[1], r.length, r instanceof B]; });
show("ctorThrowsIterable", function () { log = []; var src = { get [Symbol.iterator]() { log.push("getIter"); return function () { log.push("callIter"); return [1].values(); }; } }; function C() { throw new Error("ctor"); } var e = attempt(function () { return Array.from.call(C, src); }); return [e, log]; });
show("lengthThrows", function () { log = []; var src = { get length() { log.push("length"); throw new Error("len"); } }; function C() { log.push("ctor"); } var e = attempt(function () { return Array.from.call(C, src); }); return [e, log]; });
show("typedStoreCloses", function () { log = []; var it = { [Symbol.iterator]: function () { return this; }, next: function () { log.push("next"); return { done: false, value: 1 }; }, return: function () { log.push("return"); return {}; } }; function C() { return new Int32Array(0); } var e = attempt(function () { return Array.from.call(C, it); }); return [e, log]; });
show("defineOrderIterable", function () { log = []; var inner = new Proxy({}, { defineProperty: function (t, k, d) { log.push("def:" + String(k)); return true; } }); var C = function () { log.push("ctor"); return inner; }; var n = 0; var it = { [Symbol.iterator]: function () { log.push("iter"); return this; }, next: function () { log.push("next"); return n++ ? { done: true } : { done: false, value: 1 }; } }; Array.from.call(C, it, function (v) { log.push("map"); return v; }); return log; });
show("defineOrderArrayLike", function () { log = []; var inner = new Proxy({}, { defineProperty: function (t, k, d) { log.push("def:" + String(k)); return true; } }); var C = function () { log.push("ctor"); return inner; }; var src = { get length() { log.push("len"); return 1; }, get 0() { log.push("get0"); return 1; } }; Array.from.call(C, src, function (v) { log.push("map"); return v; }); return log; });
show("defineOrderOf", function () { log = []; var inner = new Proxy({}, { defineProperty: function (t, k, d) { log.push("def:" + String(k)); return true; } }); var C = function () { log.push("ctor"); return inner; }; Array.of.call(C, 'a', 'b'); return log; });
show("mapThrowsCloses", function () { log = []; var n = 0; var it = { [Symbol.iterator]: function () { return this; }, next: function () { log.push("next"); return n++ ? { done: true } : { done: false, value: 1 }; }, return: function () { log.push("return"); return {}; } }; function C() { return new BigInt64Array(1); } var e = attempt(function () { return Array.from.call(C, it, function () { throw new Error("map"); }); }); return [e, log]; });
show("ctorNonObject", function () { function C() { return 5; } var r = Array.from.call(C, [1]); return [typeof r, r.length, r[0]]; });
"#;

const EXPECTED: &str = r#"iterableArgs:["[]"]
arrayLikeArgs:["[2]"]
ofArgs:["[2]"]
typedFromIterable:"TypeError:Attempting to store out-of-bounds property on a typed array at index: 0"
typedFromArrayLike:"TypeError:Attempted to assign to readonly property."
typedOf:"TypeError:Attempted to assign to readonly property."
bigFromIterable:"TypeError:Attempting to store out-of-bounds property on a typed array at index: 0"
bigOf:"TypeError:Attempted to assign to readonly property."
bigOfNumber:"TypeError:Invalid argument type in ToBigInt operation"
typedReturnLong:"TypeError:Attempted to assign to readonly property."
typedReturnZero:"TypeError:Attempting to store out-of-bounds property on a typed array at index: 0"
frozen:"TypeError:Attempting to define property on object that is not extensible."
preventExtensions:"TypeError:Attempting to define property on object that is not extensible."
protoSetter:[7,[]]
protoGetter:[7,7]
ownReadonly:"TypeError:Attempting to change configurable attribute of unconfigurable property."
proxyConstruct:["args:[]","args:[2]"]
proxyReturnTyped:"TypeError:Attempting to store out-of-bounds property on a typed array at index: 0"
proxyDefineFalse:"TypeError:Proxy's 'defineProperty' trap returned falsy value for property '0'"
proxyConstructPrimitive:"TypeError:Result from Proxy handler's 'construct' method should be an object"
boundFrom:[2,"a","b",2,true]
boundOf:[2,"a","b",2,true]
ctorThrowsIterable:["Error:ctor",["getIter"]]
lengthThrows:["Error:len",["length"]]
typedStoreCloses:["TypeError:Attempting to store out-of-bounds property on a typed array at index: 0",["next","return"]]
defineOrderIterable:["ctor","iter","next","map","def:0","next","def:length"]
defineOrderArrayLike:["len","ctor","get0","map","def:0","def:length"]
defineOrderOf:["ctor","def:0","def:1","def:length"]
mapThrowsCloses:["Error:map",["next","return"]]
ctorNonObject:["object",1,1]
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
        .expect("run Array.from/of shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run Array.from/of file")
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
fn from_of_constructors_print_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed Array.from/of constructors", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn from_of_constructors_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Array.from/of constructors", &expected);
    assert_success("rust Array.from/of constructors", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_array_from_of_files_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-from-put-by-val-direct.js",
        "array-of-non-array-constructor.js",
        "array-from-with-accessors.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
