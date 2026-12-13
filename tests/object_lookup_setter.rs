// SPDX-License-Identifier: BSD-3-Clause

//! `Object.prototype.__lookupSetter__` over own and inherited accessor pairs,
//! data-property shadows and primitive receivers.
//!
//! The implementation shares the lookup walk with `__lookupGetter__`: the
//! receiver is converted before ToPropertyKey with observable hooks, and the
//! first property in the prototype chain decides the answer. An accessor
//! yields its setter, while a data property yields `undefined`. The legacy
//! `__proto__` accessor reports the native names and lengths through
//! `Object.getOwnPropertyDescriptor`.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test object_lookup_setter -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("length", () => Object.prototype.__lookupSetter__.length);
show("name", () => Object.prototype.__lookupSetter__.name);
show("descriptor", () => { let d = Object.getOwnPropertyDescriptor(Object.prototype, "__lookupSetter__"); return [d.writable, d.enumerable, d.configurable, d.value.name, d.value.length]; });
show("proto-setter", () => { let s = Object.__lookupSetter__("__proto__"); return [s.name, s.length]; });
show("proto-getter", () => { let g = Object.__lookupGetter__("__proto__"); return [g.name, g.length]; });
show("proto-descriptor", () => { let d = Object.getOwnPropertyDescriptor(Object.prototype, "__proto__"); return [d.get.name, d.get.length, d.set.name, d.set.length, d.enumerable, d.configurable]; });
show("data", () => Object.__lookupSetter__("length"));
show("missing", () => ({}).__lookupSetter__("nope"));
show("own-pair", () => { let o = {}, get = function () {}, set = function (v) {}; Object.defineProperty(o, "x", {get: get, set: set}); return [o.__lookupGetter__("x") === get, o.__lookupSetter__("x") === set]; });
show("own-getter-only", () => { let o = {}, get = function () {}; Object.defineProperty(o, "x", {get: get}); return o.__lookupSetter__("x"); });
show("own-setter-only", () => { let o = {}, set = function (v) {}; Object.defineProperty(o, "x", {set: set}); return [o.__lookupGetter__("x"), o.__lookupSetter__("x") === set]; });
show("inherited-pair", () => { let p = {}, get = function () {}, set = function (v) {}; Object.defineProperty(p, "x", {get: get, set: set}); let o = Object.create(p); return [o.__lookupGetter__("x") === get, o.__lookupSetter__("x") === set]; });
show("inherited-data", () => { let p = {x: 1}; let o = Object.create(p); return o.__lookupSetter__("x"); });
show("shadow-data", () => { let p = {}, get = function () {}, set = function (v) {}; Object.defineProperty(p, "x", {get: get, set: set}); let o = Object.create(p); Object.defineProperty(o, "x", {value: 1}); return [o.__lookupGetter__("x"), o.__lookupSetter__("x")]; });
show("shadow-pair", () => { let p = {}, get1 = function () {}, set1 = function (v) {}; Object.defineProperty(p, "x", {get: get1, set: set1}); let o = Object.create(p); let get2 = function () {}, set2 = function (v) {}; Object.defineProperty(o, "x", {get: get2, set: set2}); return [o.__lookupGetter__("x") === get2, o.__lookupSetter__("x") === set2]; });
show("shadow-getter-only", () => { let p = {}, set1 = function (v) {}; Object.defineProperty(p, "x", {set: set1}); let o = Object.create(p); let get2 = function () {}; Object.defineProperty(o, "x", {get: get2}); return [o.__lookupGetter__("x") === get2, o.__lookupSetter__("x")]; });
show("key-object", () => { let log = [], set = function (v) {}; let k = {toString() { log.push("toString"); return "x"; }}; let o = {}; Object.defineProperty(o, "x", {set: set}); let found = o.__lookupSetter__(k); return [found === set, log]; });
show("key-symbol", () => { let s = Symbol("s"), set = function (v) {}; let o = {}; Object.defineProperty(o, s, {set: set}); return o.__lookupSetter__(s) === set; });
show("key-throws", () => attempt(() => ({}).__lookupSetter__({toString() { throw new RangeError("key"); }})));
show("nullish", () => [attempt(() => Object.prototype.__lookupSetter__.call(null, "x")), attempt(() => Object.prototype.__lookupSetter__.call(undefined, "x"))]);
show("order-null-key", () => { let log = []; let k = {toString() { log.push("key"); return "x"; }}; let r = attempt(() => Object.prototype.__lookupSetter__.call(null, k)); return [r, log]; });
show("primitive-number", () => (42).__lookupSetter__("x"));
show("primitive-string-index", () => "ab".__lookupSetter__("0"));
show("typed-setter", () => Int32Array.prototype.__lookupSetter__("length"));
"#;

const EXPECTED: &str = r#"length:1
name:"__lookupSetter__"
descriptor:[true,false,true,"__lookupSetter__",1]
proto-setter:["set __proto__",0]
proto-getter:["get __proto__",0]
proto-descriptor:["get __proto__",0,"set __proto__",0,false,true]
data:undefined
missing:undefined
own-pair:[true,true]
own-getter-only:undefined
own-setter-only:[null,true]
inherited-pair:[true,true]
inherited-data:undefined
shadow-data:[null,null]
shadow-pair:[true,true]
shadow-getter-only:[true,null]
key-object:[true,["toString"]]
key-symbol:true
key-throws:"RangeError:key"
nullish:["TypeError:null is not an object (evaluating 'Object.prototype.__lookupSetter__.call(null, \"x\")')","TypeError:undefined is not an object (evaluating 'Object.prototype.__lookupSetter__.call(undefined, \"x\")')"]
order-null-key:["TypeError:null is not an object (evaluating 'Object.prototype.__lookupSetter__.call(null, k)')",[]]
primitive-number:undefined
primitive-string-index:undefined
typed-setter:undefined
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

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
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
fn lookup_setter_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed lookupSetter", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn lookup_setter_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("lookupSetter", &expected, &actual);
}
