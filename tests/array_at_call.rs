// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.at` over arrays, strings, typed arrays and array-like
//! receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the order of the receiver, length, index and element
//! reads: a length getter runs before the index conversion, negative indexes
//! resolve against the captured length, holes read as `undefined` or an
//! inherited value, and the element getter runs last. Typed arrays keep their
//! own method for direct calls and the generic algorithm for `Array.prototype`.
//! Ignored tests compare a bounded generated corpus and the pinned
//! `JSTests/stress/at-method.js` array-like core with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test array_at_call -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("basic", () => Array.prototype.at.call({0:"a",1:"b",length:2},0));
show("negative", () => Array.prototype.at.call({0:"a",1:"b",length:2},-1));
show("beyond", () => [Array.prototype.at.call({0:"a",length:2},2), Array.prototype.at.call({0:"a",length:2},-3)]);
show("missing-index", () => Array.prototype.at.call({0:"a",length:1}));
show("holes", () => Array.prototype.at.call({length:2},0));
show("inherited", () => { let p={1:"p"}; let o={__proto__:p,length:2,0:"a"}; return [Array.prototype.at.call(o,0), Array.prototype.at.call(o,1)]; });
show("nullish", () => [attempt(()=>Array.prototype.at.call(null,0)), attempt(()=>Array.prototype.at.call(undefined,0))]);
show("coercion-order", () => {
    let log=[];
    let o={};
    Object.defineProperty(o,"length",{get(){log.push("length");return {valueOf(){log.push("length-valueOf");return 3}}}});
    Object.defineProperty(o,"2",{get(){log.push("get2");return "two"}});
    let idx={valueOf(){log.push("index-valueOf");return -1}};
    let value=Array.prototype.at.call(o,idx);
    return [value,log];
});
show("index-toString", () => { let log=[]; let idx={toString(){log.push("toString");return "1"}}; let v=Array.prototype.at.call({0:"a",1:"b",length:2},idx); return [v,log]; });
show("length-throws", () => attempt(()=>Array.prototype.at.call({get length(){throw new RangeError("length")}},0)));
show("index-throws", () => attempt(()=>Array.prototype.at.call({length:1}, {valueOf(){throw new RangeError("index")}})));
show("getter-throws", () => attempt(()=>Array.prototype.at.call({length:1,get 0(){throw new RangeError("element")}},0)));
show("index-conversions", () => [Array.prototype.at.call({0:"a",length:1}, NaN), Array.prototype.at.call({0:"a",length:1}, Infinity), Array.prototype.at.call({0:"a",length:1}, -Infinity), Array.prototype.at.call({0:"a",1:"b",length:2}, -1.9), Array.prototype.at.call({0:"a",1:"b",length:2}, "1"), Array.prototype.at.call({0:"a",length:1}, -0)]);
show("symbol-index", () => attempt(()=>Array.prototype.at.call({length:1}, Symbol())));
show("bigint-index", () => attempt(()=>Array.prototype.at.call({length:1}, 1n)));
show("symbol-length", () => attempt(()=>Array.prototype.at.call({length:Symbol()},0)));
show("bigint-length", () => attempt(()=>Array.prototype.at.call({length:1n},0)));
show("length-mutation", () => { let o={0:"a",1:"b",length:2}; let idx={valueOf(){o.length=1;return -1}}; return Array.prototype.at.call(o,idx); });
show("length-object", () => { let o={0:"a",1:"b",length:{valueOf(){return 2}}}; return Array.prototype.at.call(o,-1); });
show("string", () => [Array.prototype.at.call("abc",-1), Array.prototype.at.call("abc",3)]);
show("primitives", () => [Array.prototype.at.call(42,0), Array.prototype.at.call(true,0), Array.prototype.at.call(Symbol("s"),0)]);
show("typed", () => [Array.prototype.at.call(new Int32Array([7,8,9]),-2), Array.prototype.at.call(new BigInt64Array([7n,8n]),-1).toString()]);
show("proxy", () => { let log=[]; let p=new Proxy({0:"a",length:1},{get(t,k,r){log.push(String(k));return Reflect.get(t,k,r)}}); let v=Array.prototype.at.call(p,0); return [v,log]; });
show("apply", () => Array.prototype.at.apply({0:"a",1:"b",length:2},[-1]));
show("apply-extra", () => Array.prototype.at.apply({0:"a",1:"b",length:2},[0,"ignored"]));
show("apply-nullish", () => Array.prototype.at.apply({0:"a",length:1},null));
show("at-length", () => Array.prototype.at.length);
show("at-name", () => Array.prototype.at.name);
show("at-descriptor", () => { let d = Object.getOwnPropertyDescriptor(Array.prototype, "at"); return [d.writable, d.enumerable, d.configurable, typeof d.value, d.value.length, d.value.name]; });
show("detached", () => [Array.prototype.at.call({0:"a",1:"b",length:2},-1), Array.prototype.at.call("abc",-1), Array.prototype.at.apply({0:"a",length:1},[0])]);
show("detached-order", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return {valueOf(){log.push("length-valueOf");return 2}}}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "one"}}); let index={valueOf(){log.push("index");return -1}}; return [Array.prototype.at.call(o,index),log]; });
show("shadow-undefined", () => { let old=Array.prototype.at; Array.prototype.at=undefined; try { return attempt(()=>[1,2].at(1)); } finally { Array.prototype.at=old; } });
show("shadow-binding", () => { function f(Array){ return Array.prototype.at.call({0:"x",length:1},0); } return f({prototype:{at:function(i){return "fake:"+i}}}); });
show("large", () => Array.prototype.at.call({length:4294967297,4294967296:"x"},-1));
show("array-direct", () => [[1,2,3].at(-1),[1,,3].at(1),"abc".at(-1)]);
show("typed-direct", () => new Int32Array([4,5,6]).at(-2));
show("override", () => { Array.prototype.at=function(i){return "custom:"+i}; let r=[1,2,3].at(1); let c=Array.prototype.at.call({0:"a",length:1},0); delete Array.prototype.at; return [r,c]; });
"#;

const EXPECTED: &str = r#"basic:"a"
negative:"b"
beyond:[null,null]
missing-index:"a"
holes:undefined
inherited:["a","p"]
nullish:["TypeError:Array.prototype.at requires that |this| not be null or undefined","TypeError:Array.prototype.at requires that |this| not be null or undefined"]
coercion-order:["two",["length","length-valueOf","index-valueOf","get2"]]
index-toString:["b",["toString"]]
length-throws:"RangeError:length"
index-throws:"RangeError:index"
getter-throws:"RangeError:element"
index-conversions:["a",null,null,"b","b","a"]
symbol-index:"TypeError:Cannot convert a symbol to a number"
bigint-index:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
symbol-length:"TypeError:Cannot convert a symbol to a number"
bigint-length:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
length-mutation:"b"
length-object:"b"
string:["c",null]
primitives:[null,null,null]
typed:[8,"8"]
proxy:["a",["length","0"]]
apply:"b"
apply-extra:"a"
apply-nullish:"a"
at-length:1
at-name:"at"
at-descriptor:[true,false,true,"function",1,"at"]
detached:["b","c","a"]
detached-order:["one",["length","length-valueOf","index","get1"]]
shadow-undefined:"TypeError:[1,2].at is not a function. (In '[1,2].at(1)', '[1,2].at' is undefined)"
shadow-binding:"fake:0"
large:"x"
array-direct:[3,null,"c"]
typed-direct:5
override:["custom:1","custom:0"]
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

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

#[test]
fn at_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed at", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_at_call_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = [
    [1,2,3], [1,,3,undefined,null], [], "abc", 42, true,
    {0:"a",1:"b",length:2}, {length:3,1:"x"}, {length:0},
    {length:"2",0:"a",1:"b"}, {length:-1},
    {length:4294967297,4294967296:"x"}, new Int32Array([4,5,6]),
];
const indices = [-3,-2,-1,0,1,2,3,NaN,Infinity,-Infinity,-1.9,"1",null,undefined];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < indices.length; j++) {
        show("r" + i + "i" + j, function () {
            return Array.prototype.at.call(receivers[i], indices[j]);
        });
    }
}
show("coercion-order", function () {
    let log = [];
    let o = {};
    Object.defineProperty(o, "length", { get() { log.push("length"); return { valueOf() { log.push("length-valueOf"); return 2; } }; } });
    Object.defineProperty(o, "1", { get() { log.push("get1"); return "one"; } });
    let index = { valueOf() { log.push("index"); return -1; } };
    return [Array.prototype.at.call(o, index), log];
});
show("length-mutation", function () {
    let o = { 0: "a", 1: "b", length: 2 };
    let index = { valueOf() { o.length = 1; return -1; } };
    return Array.prototype.at.call(o, index);
});
show("getter-throw", function () {
    let o = { length: 2 };
    Object.defineProperty(o, "1", { get() { throw new RangeError("element"); } });
    try { Array.prototype.at.call(o, 1); } catch (e) { return [e.name, e.message]; }
    return "no-throw";
});
show("apply", function () { return Array.prototype.at.apply("abc", [-1]); });
show("typed", function () { return Array.prototype.at.call(new BigInt64Array([1n, 2n]), -1).toString(); });
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("at call corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_at_method_array_like_core_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/at-method.js");
    let source = fs::read_to_string(&path).expect("read pinned at-method test");
    let start = source
        .find("const array = [42, 'b', true];")
        .expect("pinned at-method test no longer contains the array core");
    let end = source
        .find("shouldBe(Array.prototype.at.call(weirdArrayLike, 1), undefined);")
        .expect("pinned at-method test no longer contains the array-like core");
    let end = end + "shouldBe(Array.prototype.at.call(weirdArrayLike, 1), undefined);".len();
    // The typed prototype and String.prototype halves read virtual function
    // objects this engine does not expose as values. Only the array core is
    // extracted here; the fixed script covers `.call` on typed arrays and
    // strings through the generic algorithm.
    let helpers = r#"
function shouldBe(actual, expected) {
    if (actual !== expected)
        throw new Error(`expected ${expected} but got ${actual}`);
}
function shouldThrowTypeError(func) {
    let error;
    try { func(); } catch (e) { error = e; }
    if (!(error instanceof TypeError))
        throw new Error('Expected TypeError!');
}
"#;
    let script = format!("{helpers}{}\nprint(\"ok\");\n", &source[start..end]);
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &script);
    let actual = run_script(rust_shell(), None, &script);
    assert_same_output("at-method.js array core", &expected, &actual);
}
