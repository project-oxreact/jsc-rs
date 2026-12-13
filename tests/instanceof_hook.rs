// SPDX-License-Identifier: BSD-3-Clause

//! The `Symbol.hasInstance` hook through the `instanceof` operator.
//!
//! A plain unbound function and an ordinary object reach the shared instance
//! frame when they define the hook, so the hook getter runs once, the call
//! receives the right `this` and argument, and its result is converted to a
//! boolean. A missing or nullish hook keeps the ordinary prototype walk, a
//! non-callable hook keeps the native error, and the explicit
//! `Function.prototype[Symbol.hasInstance]` call stays ordinary.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function show(label, f) { print(label + ":" + JSON.stringify(attempt(f))); }
function C() {}
show("proxyInChain", function () {
  class Base {}
  const proto = new Proxy(Object.create(Base.prototype), {});
  const child = Object.create(proto);
  return [child instanceof C, child instanceof Base];
});
show("proxyTrap", function () {
  let hits = 0;
  const proxy = new Proxy({}, {getPrototypeOf(){ ++hits; return C.prototype; }});
  const child = Object.create(proxy);
  function Stop() {}
  Stop.prototype = proxy;
  return [child instanceof Stop, hits, child instanceof C, hits, proxy instanceof C, hits];
});
show("proxyThrow", function () {
  const proxy = new Proxy({}, {getPrototypeOf(){ throw Error("trap"); }});
  return Object.create(proxy) instanceof C;
});
var x = new C();
show("before", function () { return x instanceof C; });
Object.defineProperty(C, Symbol.hasInstance, { value: function (v) { print("hook", this === C, v === x); return false; }, configurable: true, writable: true });
show("afterFalse", function () { return x instanceof C; });
show("primitive", function () { return 1 instanceof C; });
Object.defineProperty(C, Symbol.hasInstance, { value: function () { return "truthy"; }, configurable: true, writable: true });
show("truthy", function () { return x instanceof C; });
Object.defineProperty(C, Symbol.hasInstance, { value: function () { return 0; }, configurable: true, writable: true });
show("falsy", function () { return x instanceof C; });
var O = { [Symbol.hasInstance]: function (v) { print("objHook", this === O, v); return v === null || typeof v === "object"; } };
show("objObject", function () { return x instanceof O; });
show("objPrim", function () { return 1 instanceof O; });
show("objNull", function () { return null instanceof O; });
var log = [];
function G() {}
Object.defineProperty(G, Symbol.hasInstance, { get: function () { log.push("get-hook"); return function () { log.push("call-hook"); return true; }; } });
show("getterOrder", function () { var r = x instanceof G; return [r, log]; });
var log2 = [];
function H() {}
H.prototype = {};
var h = Object.create(H.prototype);
Object.defineProperty(H, Symbol.hasInstance, { get: function () { log2.push("get"); return undefined; } });
show("getterUndefined", function () { return [h instanceof H, log2]; });
var B = function () {};
Object.defineProperty(B, Symbol.hasInstance, { value: 5 });
show("badHook", function () { return 1 instanceof B; });
var N = { [Symbol.hasInstance]: null };
show("nullHookNonCallable", function () { return 1 instanceof N; });
show("nonCallable", function () { return 1 instanceof {}; });
show("explicitOrdinary", function () { return Function.prototype[Symbol.hasInstance].call({}, {}); });
function F() {}
var b = F.bind(null);
Object.defineProperty(F, Symbol.hasInstance, { value: function (v) { return v === 1; } });
show("bound", function () { return [1 instanceof b, 2 instanceof b, Function.prototype[Symbol.hasInstance].call(b, 1)]; });
Object.defineProperty(b, Symbol.hasInstance, { value: function () { return true; } });
show("boundOverride", function () { return [2 instanceof b, Function.prototype[Symbol.hasInstance].call(b, 2)]; });
function D() {}
var d = new D();
show("default", function () { return [d instanceof D, {} instanceof D, Object.create(D.prototype) instanceof D]; });
var Q = function () {};
Object.defineProperty(Q, Symbol.hasInstance, { get: function () { print("bad-get"); return 3; } });
show("getterBad", function () { return ({}) instanceof Q; });
"#;

const EXPECTED: &str = r#"proxyInChain:[false,true]
proxyTrap:[true,0,true,1,true,2]
proxyThrow:"Error:trap"
before:true
hook true true
afterFalse:false
hook true false
primitive:false
truthy:true
falsy:false
objHook true [object Object]
objObject:true
objHook true 1
objPrim:false
objHook true null
objNull:true
getterOrder:[true,["get-hook","call-hook"]]
getterUndefined:[true,["get"]]
badHook:"TypeError:B[Symbol.hasInstance] is not a function, undefined, or null. (evaluating '1 instanceof B')"
nullHookNonCallable:"TypeError:N is not a function. (evaluating '1 instanceof N')"
nonCallable:"TypeError:{} is not a function. (evaluating '1 instanceof {}')"
explicitOrdinary:false
bound:[true,false,true]
boundOverride:[true,false]
default:[true,false,true]
bad-get
getterBad:"TypeError:Q[Symbol.hasInstance] is not a function, undefined, or null. (evaluating '({}) instanceof Q')"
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
        .expect("run instanceof shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run instanceof file")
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

fn pinned_file(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
fn instanceof_hook_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed instanceof hook", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn instanceof_hook_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native instanceof hook", &expected);
    assert_success("rust instanceof hook", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_has_instance_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "instanceof-custom-hasinstancesymbol.js",
        "symbol-hasInstance.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
