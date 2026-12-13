// SPDX-License-Identifier: BSD-3-Clause

//! `Object.prototype.__defineGetter__` and `__defineSetter__` on ordinary
//! object receivers.
//!
//! The functions are real VM values with native names and length. Their call
//! order is receiver ToObject, callable check, then observable ToPropertyKey,
//! followed by an accessor definition with enumerable and configurable true.
//! Non-callable halves throw before the key object can run conversion hooks,
//! and definition refusals keep the native TypeError messages.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test object_define_accessor -- --ignored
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
show("typeofG", () => typeof Object.prototype.__defineGetter__);
show("lengthG", () => Object.prototype.__defineGetter__.length);
show("nameG", () => Object.prototype.__defineGetter__.name);
show("descriptorG", () => { let d=Object.getOwnPropertyDescriptor(Object.prototype,"__defineGetter__"); return [d.writable,d.enumerable,d.configurable,d.value.name,d.value.length]; });
show("typeofS", () => typeof Object.prototype.__defineSetter__);
show("lengthS", () => Object.prototype.__defineSetter__.length);
show("nameS", () => Object.prototype.__defineSetter__.name);
show("descriptorS", () => { let d=Object.getOwnPropertyDescriptor(Object.prototype,"__defineSetter__"); return [d.writable,d.enumerable,d.configurable,d.value.name,d.value.length]; });
show("get", () => { let o={}; o.__defineGetter__("x", function(){return 7}); return [o.x, Object.getOwnPropertyDescriptor(o,"x").enumerable, Object.getOwnPropertyDescriptor(o,"x").configurable]; });
show("set", () => { let o={}; o.__defineSetter__("x", function(v){this.y=v}); o.x=9; return o.y; });
show("pair", () => { let o={}; let g=function(){return "g"}, s=function(v){this.y=v}; o.__defineGetter__("x",g); o.__defineSetter__("x",s); let d=Object.getOwnPropertyDescriptor(o,"x"); return [o.x, d.get===g, d.set===s]; });
show("noncallable-get", () => attempt(() => ({}).__defineGetter__("x", 1)));
show("noncallable-set", () => attempt(() => ({}).__defineSetter__("x", 1)));
show("noncallable-symbol", () => attempt(() => ({}).__defineGetter__(Symbol("k"), null)));
show("key-object", () => { let log=[]; let o={}; let k={toString(){log.push("toString"); return "x"}}; o.__defineGetter__(k, function(){return 1}); return [o.x, log]; });
show("key-valueOf", () => { let log=[]; let o={}; let k={valueOf(){log.push("valueOf"); return "x"}}; o.__defineGetter__(k, function(){return 1}); return [o.x, log]; });
show("key-throws", () => attempt(() => ({}).__defineGetter__({toString(){throw new RangeError("key")}}, function(){})));
show("order-noncallable-key", () => { let log=[]; let k={toString(){log.push("key");return "x"}}; let r=attempt(() => ({}).__defineGetter__(k, 1)); return [r, log]; });
show("order-null-key", () => { let log=[]; let k={toString(){log.push("key");return "x"}}; let r=attempt(() => Object.prototype.__defineGetter__.call(null, k, function(){})); return [r, log]; });
show("nullish", () => [attempt(() => Object.prototype.__defineGetter__.call(null, "x", function(){})), attempt(() => Object.prototype.__defineGetter__.call(undefined, "x", function(){}))]);
show("setter-nullish", () => attempt(() => Object.prototype.__defineSetter__.call(null, "x", function(){})));
show("symbol-key", () => { let s=Symbol("s"), o={}; o.__defineGetter__(s, function(){return 3}); return o[s]; });
show("redefine-data", () => { let o={x:1}; o.__defineGetter__("x", function(){return 2}); return [o.x, typeof o.x]; });
show("redefine-nonconfig", () => { let o={}; Object.defineProperty(o,"x",{value:1,writable:true,configurable:false}); return attempt(() => o.__defineGetter__("x", function(){})); });
show("nonconfig-setter", () => { let o={}; Object.defineProperty(o,"x",{value:1,configurable:false}); return attempt(() => o.__defineSetter__("x", function(){})); });
show("nonextensible", () => { let o=Object.preventExtensions({}); return attempt(() => o.__defineGetter__("x", function(){})); });
show("getter-this", () => { let o={}; o.__defineGetter__("x", function(){return this.y}); o.y=4; return o.x; });
show("setter-this", () => { let o={}; o.__defineSetter__("x", function(v){this.y=v*2}); o.x=4; return o.y; });
show("inherited", () => { let p={}; p.__defineGetter__("x", function(){return 8}); let o=Object.create(p); return o.x; });
"#;

const EXPECTED: &str = r#"typeofG:"function"
lengthG:2
nameG:"__defineGetter__"
descriptorG:[true,false,true,"__defineGetter__",2]
typeofS:"function"
lengthS:2
nameS:"__defineSetter__"
descriptorS:[true,false,true,"__defineSetter__",2]
get:[7,true,true]
set:9
pair:["g",true,true]
noncallable-get:"TypeError:invalid getter usage"
noncallable-set:"TypeError:invalid setter usage"
noncallable-symbol:"TypeError:invalid getter usage"
key-object:[1,["toString"]]
key-valueOf:[null,[]]
key-throws:"RangeError:key"
order-noncallable-key:["TypeError:invalid getter usage",[]]
order-null-key:["TypeError:null is not an object (evaluating 'Object.prototype.__defineGetter__.call(null, k, function(){})')",[]]
nullish:["TypeError:null is not an object (evaluating 'Object.prototype.__defineGetter__.call(null, \"x\", function(){})')","TypeError:undefined is not an object (evaluating 'Object.prototype.__defineGetter__.call(undefined, \"x\", function(){})')"]
setter-nullish:"TypeError:null is not an object (evaluating 'Object.prototype.__defineSetter__.call(null, \"x\", function(){})')"
symbol-key:3
redefine-data:[2,"number"]
redefine-nonconfig:"TypeError:Attempting to change configurable attribute of unconfigurable property."
nonconfig-setter:"TypeError:Attempting to change configurable attribute of unconfigurable property."
nonextensible:"TypeError:Attempting to define property on object that is not extensible."
getter-this:4
setter-this:8
inherited:8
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
fn define_accessor_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed defineAccessor", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn define_accessor_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("defineAccessor", &expected, &actual);
}
