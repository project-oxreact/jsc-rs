// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.includes` over arrays, strings, typed arrays and
//! array-like receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the conversion order: a nullish receiver throws, then
//! `length` is read and converted, a zero length returns false before
//! `fromIndex` is converted, and each index is read and compared by
//! SameValueZero. Holes, inherited indexed values, accessors and proxies stay
//! visible. Direct string and typed array methods keep their existing paths.
//! Ignored tests compare a bounded generated corpus and bounded forms of the
//! pinned includes tests with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_SOURCE=/path/to/WebKit \
//!   WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_includes_call -- --ignored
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
function attempt(f){try{return f()}catch(e){return e.name+":"+e.message}}
show("basic", () => Array.prototype.includes.call({0:"a",1:"b",length:2},"b"));
show("missing", () => Array.prototype.includes.call({0:"a",1:"b",length:2},"z"));
show("holes", () => [Array.prototype.includes.call({length:2},undefined), Array.prototype.includes.call({0:"a",length:2},"a")]);
show("inherited", () => { let p={1:"p"}; let o={__proto__:p,length:2,0:"a"}; return [Array.prototype.includes.call(o,"p"),Array.prototype.includes.call(o,"a")]; });
show("nan", () => Array.prototype.includes.call({0:NaN,1:1,length:2},NaN));
show("negzero", () => Array.prototype.includes.call({0:-0,length:1},0));
show("svzobj", () => { let a={}; return [Array.prototype.includes.call({0:a,length:1},a),Array.prototype.includes.call({0:a,length:1},{})]; });
show("order", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return {valueOf(){log.push("length-valueOf");return 2}}}}); Object.defineProperty(o,"0",{get(){log.push("get0");return "a"}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "b"}}); let from={valueOf(){log.push("from");return 0}}; let r=Array.prototype.includes.call(o,"b",from); return [r,log]; });
show("shortcircuit", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return 2}}); Object.defineProperty(o,"0",{get(){log.push("get0");return "x"}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "x"}}); let r=Array.prototype.includes.call(o,"x",{valueOf(){log.push("from");return 0}}); return [r,log]; });
show("empty-skips-from", () => { let log=[]; let o={length:0}; let r=Array.prototype.includes.call(o,1,{valueOf(){log.push("from");return 0}}); return [r,log]; });
show("from-values", () => { let o={0:"a",1:"b",2:"c",length:3}; return [Array.prototype.includes.call(o,"a",-3),Array.prototype.includes.call(o,"a",-2),Array.prototype.includes.call(o,"c",-1),Array.prototype.includes.call(o,"a",Infinity),Array.prototype.includes.call(o,"a",-Infinity),Array.prototype.includes.call(o,"b",1.9),Array.prototype.includes.call(o,"a","1"),Array.prototype.includes.call(o,"a",NaN),Array.prototype.includes.call(o,"a",-0)]; });
show("length-values", () => [Array.prototype.includes.call({0:"a",length:"1"},"a"),Array.prototype.includes.call({0:"a",length:-1},"a"),Array.prototype.includes.call({0:"a",length:NaN},"a"),Array.prototype.includes.call({0:"a",length:Infinity},"a")]);
show("getter-throws", () => attempt(()=>Array.prototype.includes.call({length:2,get 1(){throw new RangeError("g")}},"x")));
show("length-throws", () => attempt(()=>Array.prototype.includes.call({get length(){throw new RangeError("l")}},"x")));
show("from-throws", () => attempt(()=>Array.prototype.includes.call({length:1},1,{valueOf(){throw new RangeError("f")}})));
show("symbol-from", () => attempt(()=>Array.prototype.includes.call({length:1},1,Symbol())));
show("bigint-from", () => attempt(()=>Array.prototype.includes.call({length:1},1,1n)));
show("proxy", () => { let log=[]; let t={0:"a",1:"b",length:2}; let p=new Proxy(t,{get(o,k,r){log.push(String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.includes.call(p,"b",1); return [r,log]; });
show("string", () => [Array.prototype.includes.call("abc","b"),Array.prototype.includes.call("abc","z")]);
show("typed", () => [Array.prototype.includes.call(new Int32Array([1,2,3]),2),Array.prototype.includes.call(new Int32Array([1,2,3]),9)]);
show("apply", () => [Array.prototype.includes.apply({0:"a",1:"b",length:2},["b",0]),Array.prototype.includes.apply({0:"a",1:"b",length:2},["a",1]),Array.prototype.includes.apply({length:1},[]),Array.prototype.includes.apply({0:"x",length:1},null)]);
show("direct-string", () => ["abc".includes("b",1),"abc".includes("a",1)]);
show("direct-typed", () => [new Int32Array([1,2,3]).includes(2),new Int32Array([1,2,3]).includes(9)]);
show("direct-hole-proto", () => { let a=[,"b"]; Object.setPrototypeOf(a,{__proto__:Array.prototype,0:"fromProto"}); return a.includes("fromProto"); });
show("direct-shrink", () => { let a=["x","x","x"]; return a.includes("x",{valueOf(){a.length=0;return 0}}); });
show("direct-from", () => { let log=[]; let a=[1]; let r=a.includes(1,{valueOf(){log.push("f");return 0}}); return [r,log]; });
show("direct-empty", () => { let log=[]; let a=[]; let r=a.includes(1,{valueOf(){log.push("f");return 0}}); return [r,log]; });
show("shadow-binding", () => { function f(Array){return Array.prototype.includes.call({0:"x",length:1},"x",0);} return f({prototype:{includes:function(x){return "fake:"+x}}}); });
show("override", () => { Array.prototype.includes=function(x,f){return "custom:"+x+":"+f}; let d=[1,2].includes(1,0); let c=Array.prototype.includes.call({0:"a",length:1},"a",0); delete Array.prototype.includes; return [d,c]; });
"#;

const EXPECTED: &str = r#"basic:true
missing:false
holes:[true,true]
inherited:[true,true]
nan:true
negzero:true
svzobj:[true,false]
order:[true,["length","length-valueOf","from","get0","get1"]]
shortcircuit:[true,["length","from","get0"]]
empty-skips-from:[false,[]]
from-values:[true,false,true,false,true,true,false,true,true]
length-values:[true,false,false,true]
getter-throws:"RangeError:g"
length-throws:"RangeError:l"
from-throws:"RangeError:f"
symbol-from:"TypeError:Cannot convert a symbol to a number"
bigint-from:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
proxy:[true,["length","1"]]
string:[true,false]
typed:[true,false]
apply:[true,false,true,false]
direct-string:[true,false]
direct-typed:[true,false]
direct-hole-proto:true
direct-shrink:false
direct-from:[true,["f"]]
direct-empty:[false,[]]
shadow-binding:"fake:x"
override:["custom:1:0","custom:a:0"]
"#;

const RESIZE_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('borrowed-shrink-zero', function () { var b = new ArrayBuffer(4,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(0);return 10;}}; return [Array.prototype.includes.call(a,undefined,f),a.length].join(','); });
show('borrowed-shrink-oob', function () { var b = new ArrayBuffer(4,{maxByteLength:20}); var a = new Int8Array(b,1); var f = {valueOf:function(){b.resize(0);return 10;}}; return [Array.prototype.includes.call(a,undefined,f),a.length].join(','); });
show('borrowed-shrink-value', function () { var b = new ArrayBuffer(2,{maxByteLength:20}); var a = new Int8Array(b); a[0]=21;a[1]=31; b.resize(1); return [Array.prototype.includes.call(a,21),Array.prototype.includes.call(a,31)].join(','); });
show('borrowed-shrink-undefined', function () { var b = new ArrayBuffer(8,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(0);return 0;}}; return Array.prototype.includes.call(a,undefined,f); });
show('borrowed-grow-undefined', function () { var b = new ArrayBuffer(8,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(16);return 0;}}; return Array.prototype.includes.call(a,undefined,f); });
show('borrowed-detach-undefined', function () { var b = new ArrayBuffer(8); var a = new Int8Array(b); var f = {valueOf:function(){b.transfer();return 0;}}; return Array.prototype.includes.call(a,undefined,f); });
show('borrowed-detach-value', function () { var b = new ArrayBuffer(8); var a = new Int8Array(b); a[0]=1; var f = {valueOf:function(){b.transfer();return 0;}}; return Array.prototype.includes.call(a,1,f); });
show('borrowed-nan', function () { var a = new Float32Array([NaN,-0,1.5]); return [Array.prototype.includes.call(a,NaN),Array.prototype.includes.call(a,0),Array.prototype.includes.call(a,1.5)].join(','); });
show('borrowed-bigint', function () { var a = new BigInt64Array([1n,2n]); return [Array.prototype.includes.call(a,2n),Array.prototype.includes.call(a,2)].join(','); });
show('direct-shrink-zero', function () { var b = new ArrayBuffer(4,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(0);return 10;}}; return [a.includes(undefined,f),a.length].join(','); });
show('direct-shrink-oob', function () { var b = new ArrayBuffer(4,{maxByteLength:20}); var a = new Int8Array(b,1); var f = {valueOf:function(){b.resize(0);return 10;}}; return [a.includes(undefined,f),a.length].join(','); });
show('direct-shrink-undefined', function () { var b = new ArrayBuffer(8,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(0);return 0;}}; return a.includes(undefined,f); });
show('direct-grow-undefined', function () { var b = new ArrayBuffer(8,{maxByteLength:20}); var a = new Int8Array(b); var f = {valueOf:function(){b.resize(16);return 0;}}; return a.includes(undefined,f); });
show('direct-object-from', function () { var a = new Int32Array([1,2,3]); return a.includes(2,{valueOf:function(){return 1;}}); });
show('direct-null-proto', function () { var a = new Int32Array([1,2,3]); return a.includes(2,Object.create(null)); });
show('direct-detached', function () { var b = new ArrayBuffer(8); var a = new Int32Array(b); b.transfer(); return a.includes(1,{valueOf:function(){return 0;}}); });
show('generic-hole-svz', function () { var o = {0:NaN,2:-0,length:3}; return [Array.prototype.includes.call(o,NaN),Array.prototype.includes.call(o,0),Array.prototype.includes.call(o,undefined)].join(','); });
"#;

const RESIZE_EXPECTED: &[&str] = &[
    "borrowed-shrink-zero:false,0",
    "borrowed-shrink-oob:false,0",
    "borrowed-shrink-value:true,false",
    "borrowed-shrink-undefined:true",
    "borrowed-grow-undefined:false",
    "borrowed-detach-undefined:true",
    "borrowed-detach-value:false",
    "borrowed-nan:true,true,true",
    "borrowed-bigint:true,false",
    "direct-shrink-zero:false,0",
    "direct-shrink-oob:false,0",
    "direct-shrink-undefined:true",
    "direct-grow-undefined:false",
    "direct-object-from:true",
    "direct-null-proto:TypeError|No default value",
    "direct-detached:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "generic-hole-svz:true,true,true",
];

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
fn includes_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed includes", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn borrowed_includes_covers_resizable_typed_arrays_and_effectful_from_index() {
    let output = run_script(rust_shell(), None, RESIZE_SCRIPT);
    assert_success("resizable includes", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), RESIZE_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn resizable_typed_includes_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), RESIZE_SCRIPT);
    let actual = run_script(rust_shell(), None, RESIZE_SCRIPT);
    assert_same_output("resizable typed includes", &expected, &actual);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_includes_call_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const shared = {};
const receivers = [
    [1, 2, 3], [1, , 3, undefined, null], [], "abc",
    { 0: "a", 1: "b", length: 2 }, { length: 3, 1: "x" },
    { length: "2", 0: "a", 1: "b" }, { length: -1 },
    new Int32Array([1, 2, 3]), shared,
];
const searches = [1, undefined, "a", NaN, shared, -0];
const froms = [undefined, 0, 1, -1, -10, 10, NaN, Infinity, -Infinity, 1.9];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < searches.length; j++) {
        for (let k = 0; k < froms.length; k++) {
            show("r" + i + "s" + j + "f" + k, function () {
                return Array.prototype.includes.call(receivers[i], searches[j], froms[k]);
            });
        }
    }
}
const holes = { length: 4 };
Object.defineProperty(holes, "1", { get() { return "one"; } });
Object.defineProperty(holes, "3", { get() { throw new RangeError("three"); } });
show("hole-one", function () { return Array.prototype.includes.call(holes, "one", 0); });
show("hole-gap", function () { return Array.prototype.includes.call(holes, undefined, 0); });
show("hole-throw", function () {
    try { Array.prototype.includes.call(holes, "x", 0); }
    catch (e) { return [e.name, e.message]; }
    return "no-throw";
});
show("order", function () {
    let log = [];
    let o = {};
    Object.defineProperty(o, "length", { get() { log.push("length"); return { valueOf() { log.push("length-valueOf"); return 2; } }; } });
    Object.defineProperty(o, "0", { get() { log.push("get0"); return "a"; } });
    Object.defineProperty(o, "1", { get() { log.push("get1"); return "b"; } });
    let from = { valueOf() { log.push("from"); return 1; } };
    return [Array.prototype.includes.call(o, "b", from), log];
});
show("apply", function () {
    return Array.prototype.includes.apply({ 0: "a", 1: "b", length: 2 }, ["b", 1]);
});
show("typed", function () {
    return Array.prototype.includes.call(new BigInt64Array([1n, 2n]), 2n);
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("includes call corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_includes_programs_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    // Each pinned program loops `testLoopCount` times. Replace it with a
    // small fixed count so the differential run stays bounded.
    let programs = [
        (
            "array-includes-string-search.js",
            "testLoopCount / 1000",
            "1",
        ),
        (
            "array-includes-undefined-hole-before-fromindex.js",
            "testLoopCount",
            "50",
        ),
        (
            "array-indexof-includes-result-boundaries.js",
            "testLoopCount",
            "20",
        ),
        (
            "array-prototype-includes-hole-contiguous.js",
            "testLoopCount",
            "20",
        ),
    ];
    let (native, lib) = native_shell();
    for (name, from, to) in programs {
        let path = root.join(name);
        let source = fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read pinned includes test {}: {error}", path.display())
        });
        assert!(
            source.contains(from),
            "pinned {name} no longer contains {from}"
        );
        let script = format!("{}\nprint(\"ok\");\n", source.replace(from, to));
        let expected = run_script(&native, Some(&lib), &script);
        let actual = run_script(rust_shell(), None, &script);
        assert_same_output(name, &expected, &actual);
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_typed_includes_resize_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/typedarray-resize-includes.js");
    let script = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read pinned includes test {}: {error}", path.display()));
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &script);
    let actual = run_script(rust_shell(), None, &script);
    assert_same_output("typedarray-resize-includes.js", &expected, &actual);
}

#[test]
fn data_only_searches_stay_bounded_and_observe_later_hooks() {
    let text = r#"
        let a = new Array(1024);
        for(let i=0;i<a.length;i++) a[i]=i;
        function search() {
            if(a.includes(-1) || a.indexOf(-1)!==-1 || a.lastIndexOf(-1)!==-1)
                throw 1;
        }
        for(let i=0;i<12;i++) search();
        let reads=0;
        Object.defineProperty(a, 0, {get(){reads++;return -1}});
        if(!a.includes(-1) || a.indexOf(-1)!==0 || a.lastIndexOf(-1,0)!==0 || reads!==3)
            throw 2;
        let b=[1,2,3];
        let start={valueOf(){b[0]=4;return 0}};
        if(!b.includes(4,start)) throw 3;
    "#;
    let source: Vec<_> = text.encode_utf16().collect();
    jsc_rs::compiler::compile(&source)
        .unwrap()
        .execute_value(100_000)
        .unwrap();
}
