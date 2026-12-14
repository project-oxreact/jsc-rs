// SPDX-License-Identifier: BSD-3-Clause

//! `Object.prototype.__lookupGetter__` over own and inherited accessors,
//! data-property shadows, primitive receivers and typed array descriptors.
//!
//! The method is a real function value with the standard name, length and
//! attributes. A call converts its receiver first, then ToPropertyKey with
//! observable hooks, and walks the prototype chain: the first property found
//! decides the answer, so an accessor yields its getter and a data property
//! yields `undefined`. Typed array views inherit the `length`, `byteLength`
//! and `byteOffset` getters from `%TypedArray%.prototype`.
//!
//! The ignored test compares the pinned `typedarray-bad-getter.js` stress
//! test with the native shell:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_SOURCE=/path/to/WebKit \
//!   WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test object_lookup_getter -- --ignored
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
show("length", () => Object.prototype.__lookupGetter__.length);
show("name", () => Object.prototype.__lookupGetter__.name);
show("descriptor", () => { let d = Object.getOwnPropertyDescriptor(Object.prototype, "__lookupGetter__"); return [d.writable, d.enumerable, d.configurable, typeof d.value]; });
show("proto-getter-name", () => Object.__lookupGetter__("__proto__").name);
show("data", () => Object.__lookupGetter__("length"));
show("missing", () => ({}).__lookupGetter__("nope"));
show("own-accessor", () => { let o = {}, get = function () {}; Object.defineProperty(o, "x", {get: get}); return o.__lookupGetter__("x") === get; });
show("own-setter-only", () => { let o = {}; Object.defineProperty(o, "x", {set(v) {}}); return o.__lookupGetter__("x"); });
show("inherited", () => { let p = {}, get = function () {}; Object.defineProperty(p, "x", {get: get}); let o = Object.create(p); return o.__lookupGetter__("x") === get; });
show("inherited-data", () => { let p = {x: 1}; let o = Object.create(p); return o.__lookupGetter__("x"); });
show("shadow-data", () => { let p = {}, get = function () {}; Object.defineProperty(p, "x", {get: get}); let o = Object.create(p); Object.defineProperty(o, "x", {value: 1}); return o.__lookupGetter__("x"); });
show("key-object", () => { let log = [], get = function () {}; let k = {toString() { log.push("toString"); return "x"; }}; let o = {}; Object.defineProperty(o, "x", {get: get}); let found = o.__lookupGetter__(k); return [found === get, log]; });
show("key-symbol", () => { let s = Symbol("s"), get = function () {}; let o = {}; Object.defineProperty(o, s, {get: get}); return o.__lookupGetter__(s) === get; });
show("key-throws", () => attempt(() => ({}).__lookupGetter__({toString() { throw new RangeError("key"); }})));
show("nullish", () => [attempt(() => Object.prototype.__lookupGetter__.call(null, "x")), attempt(() => Object.prototype.__lookupGetter__.call(undefined, "x"))]);
show("order-null-key", () => { let log = []; let k = {toString() { log.push("key"); return "x"; }}; let r = attempt(() => Object.prototype.__lookupGetter__.call(null, k)); return [r, log]; });
show("primitive-number", () => (42).__lookupGetter__("x"));
show("primitive-string-index", () => "ab".__lookupGetter__("0"));
show("primitive-string-length", () => "ab".__lookupGetter__("length"));
show("typed-length", () => { let g = Int32Array.prototype.__lookupGetter__("length"); return [typeof g, g.name, g.length, g === Int32Array.prototype.__lookupGetter__("length")]; });
show("typed-byteLength", () => Int32Array.prototype.__lookupGetter__("byteLength").name);
show("typed-byteOffset", () => Int32Array.prototype.__lookupGetter__("byteOffset").name);
show("typed-instance", () => { let a = new Int32Array(3); let g = Int32Array.prototype.__lookupGetter__("length"); return [typeof g, g.name, g.call(a)]; });
show("typed-bad-receiver", () => { let g = Int32Array.prototype.__lookupGetter__("length"); return attempt(() => g.call({})); });
show("typed-brand", () => { let g = Int32Array.prototype.__lookupGetter__("length"); return [attempt(() => g.call(null)), attempt(() => g.call(1)), attempt(() => g.call("x")), attempt(() => g.call(new ArrayBuffer(8)))]; });
show("typed-identity", () => { let p = Object.getPrototypeOf(Int32Array.prototype); let d = Object.getOwnPropertyDescriptor(p, "length"); let g = Int32Array.prototype.__lookupGetter__("length"); return [d.get === g, Object.getOwnPropertyDescriptor(Int32Array.prototype, "length"), g === Uint8Array.prototype.__lookupGetter__("length")]; });
show("typed-view-access", () => { let a = new Int32Array(4); let g = a.__lookupGetter__("length"); return [g.name, g.length, g.call(a), g.apply(a)]; });
show("typed-index", () => Int32Array.prototype.__lookupGetter__("0"));
show("typed-bytes", () => Int32Array.prototype.__lookupGetter__("BYTES_PER_ELEMENT"));
show("typed-descriptor", () => { let p = Object.getPrototypeOf(Int32Array.prototype); let d = Object.getOwnPropertyDescriptor(p, "length"); return [d.get.name, d.enumerable, d.configurable]; });
"#;

const EXPECTED: &str = r#"length:1
name:"__lookupGetter__"
descriptor:[true,false,true,"function"]
proto-getter-name:"get __proto__"
data:undefined
missing:undefined
own-accessor:true
own-setter-only:undefined
inherited:true
inherited-data:undefined
shadow-data:undefined
key-object:[true,["toString"]]
key-symbol:true
key-throws:"RangeError:key"
nullish:["TypeError:null is not an object (evaluating 'Object.prototype.__lookupGetter__.call(null, \"x\")')","TypeError:undefined is not an object (evaluating 'Object.prototype.__lookupGetter__.call(undefined, \"x\")')"]
order-null-key:["TypeError:null is not an object (evaluating 'Object.prototype.__lookupGetter__.call(null, k)')",[]]
primitive-number:undefined
primitive-string-index:undefined
primitive-string-length:undefined
typed-length:["function","get length",0,true]
typed-byteLength:"get byteLength"
typed-byteOffset:"get byteOffset"
typed-instance:["function","get length",3]
typed-bad-receiver:"TypeError:Receiver should be a typed array view"
typed-brand:["TypeError:Receiver should be a typed array view but was not an object","TypeError:Receiver should be a typed array view but was not an object","TypeError:Receiver should be a typed array view but was not an object","TypeError:Receiver should be a typed array view"]
typed-identity:[true,null,true]
typed-view-access:["get length",0,4,4]
typed-index:undefined
typed-bytes:undefined
typed-descriptor:["get length",false,true]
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

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run JavaScript shell")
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
fn lookup_getter_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed lookupGetter", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_typedarray_bad_getter_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/typedarray-bad-getter.js");
    assert!(path.is_file(), "pinned typedarray-bad-getter.js is missing");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_same_output("typedarray-bad-getter.js", &expected, &actual);
}

#[test]
fn extracted_proto_accessors_preserve_the_receiver() {
    let script = r#"
let d = Object.getOwnPropertyDescriptor(Object.prototype, "__proto__");
let o = {}, p = {n: 9};
print(typeof d.get, typeof d.set, d.get === Object.__lookupGetter__("__proto__"));
print(d.get.call(1) === Number.prototype, d.set.call(o, p), d.get.call(o) === p, o.n);
print(d.set.call(o, 1), d.get.call(o) === p, d.set.call(1, p));
print(d.set.call(o, null), d.get.call(o));
for (let v of [null,undefined]) {
    try { d.get.call(v); } catch (e) { print(e instanceof TypeError); }
    try { d.set.call(v, 5); } catch (e) { print(e instanceof TypeError); }
}
try { d.set.call(o,o); } catch (e) { print(e instanceof TypeError); }
"#;
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("extracted __proto__ accessors", &output);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "function function true\ntrue undefined true 9\nundefined true undefined\nundefined null\ntrue\ntrue\ntrue\ntrue\ntrue\n"
    );
}
