// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.indexOf` over arrays, strings, typed arrays and
//! array-like receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the conversion order: a nullish receiver throws, then
//! `length` is read and converted, a zero length returns -1 before `fromIndex`
//! is converted, and each index is checked with `HasProperty` before an
//! ordinary get. Holes are skipped; inherited indexed values, accessors and
//! proxies stay visible. Values compare with strict equality, so `NaN` never
//! matches. Direct string methods keep their existing path; a typed array
//! whose object `fromIndex` needs script conversion uses the generic loop.
//! Ignored tests compare a bounded generated corpus and bounded forms of the
//! pinned indexOf tests with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_SOURCE=/path/to/WebKit \
//!   WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_index_of_call -- --ignored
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
show("basic", () => Array.prototype.indexOf.call({0:"a",1:"b",length:2},"b"));
show("missing", () => Array.prototype.indexOf.call({0:"a",1:"b",length:2},"z"));
show("holes", () => [Array.prototype.indexOf.call({length:2},undefined), Array.prototype.indexOf.call({0:undefined,length:1},undefined)]);
show("inherited", () => { let p={1:"p"}; let o={__proto__:p,length:2,0:"a"}; return [Array.prototype.indexOf.call(o,"p"),Array.prototype.indexOf.call(o,"a"),Array.prototype.indexOf.call(o,undefined)]; });
show("nan", () => Array.prototype.indexOf.call({0:NaN,1:1,length:2},NaN));
show("negzero", () => [Array.prototype.indexOf.call({0:0,length:1},-0),Array.prototype.indexOf.call({0:-0,length:1},0)]);
show("objects", () => { let a={},b={}; return [Array.prototype.indexOf.call({0:a,length:1},a),Array.prototype.indexOf.call({0:a,length:1},b)]; });
show("strings", () => { let s="ab"; return [Array.prototype.indexOf.call({0:s,length:1},"ab"),Array.prototype.indexOf.call({0:s,length:1},"a")]; });
show("order", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return {valueOf(){log.push("length-valueOf");return 2}}}}); Object.defineProperty(o,"0",{get(){log.push("get0");return "a"}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "b"}}); let from={valueOf(){log.push("from");return 0}}; let r=Array.prototype.indexOf.call(o,"b",from); return [r,log]; });
show("skip-hole-log", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return 2}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "b"}}); let from={valueOf(){log.push("from");return 0}}; let r=Array.prototype.indexOf.call(o,"b",from); return [r,log]; });
show("empty-skips-from", () => { let log=[]; let o={length:0}; let r=Array.prototype.indexOf.call(o,1,{valueOf(){log.push("from");return 0}}); return [r,log]; });
show("from-values", () => { let o={0:"a",1:"b",2:"a",length:3}; return [Array.prototype.indexOf.call(o,"a",-2),Array.prototype.indexOf.call(o,"a",-3),Array.prototype.indexOf.call(o,"a",-4),Array.prototype.indexOf.call(o,"a",-Infinity),Array.prototype.indexOf.call(o,"a",Infinity),Array.prototype.indexOf.call(o,"a",NaN),Array.prototype.indexOf.call(o,"b",1.9),Array.prototype.indexOf.call(o,"a","1"),Array.prototype.indexOf.call(o,"a",-0)]; });
show("length-values", () => [Array.prototype.indexOf.call({0:"a",length:"1"},"a"),Array.prototype.indexOf.call({0:"a",length:-1},"a"),Array.prototype.indexOf.call({0:"a",length:NaN},"a"),Array.prototype.indexOf.call({0:"a",length:Infinity},"a")]);
show("length-side", () => { let log=[]; let o={get length(){log.push("length");return 2},0:"a",1:"b"}; let r=Array.prototype.indexOf.call(o,"b",{valueOf(){log.push("from");o[1]="c";return 0}}); return [r,log,o[1]]; });
show("getter-side", () => { let o={length:2,0:"a",get 1(){o.length=0;return "b"}}; return Array.prototype.indexOf.call(o,"b",0); });
show("getter-throws", () => attempt(()=>Array.prototype.indexOf.call({length:2,get 1(){throw new RangeError("g")}},"x")));
show("length-throws", () => attempt(()=>Array.prototype.indexOf.call({get length(){throw new RangeError("l")}},"x")));
show("from-throws", () => attempt(()=>Array.prototype.indexOf.call({length:1},1,{valueOf(){throw new RangeError("f")}})));
show("symbol-from", () => attempt(()=>Array.prototype.indexOf.call({length:1},1,Symbol())));
show("bigint-from", () => attempt(()=>Array.prototype.indexOf.call({length:1},1,1n)));
show("symbol-length", () => attempt(()=>Array.prototype.indexOf.call({length:Symbol()},1)));
show("proxy", () => { let log=[]; let t={0:"a",1:"b",length:2}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return Reflect.has(o,k)},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.indexOf.call(p,"b",1); return [r,log]; });
show("string", () => [Array.prototype.indexOf.call("abc","b"),Array.prototype.indexOf.call("abc","z")]);
show("typed", () => [Array.prototype.indexOf.call(new Int32Array([1,2,3]),2),Array.prototype.indexOf.call(new Int32Array([1,2,3]),9)]);
show("apply", () => [Array.prototype.indexOf.apply({0:"a",1:"b",length:2},["b",0]),Array.prototype.indexOf.apply({0:"a",1:"b",length:2},["a",1]),Array.prototype.indexOf.apply({length:1},[]),Array.prototype.indexOf.apply({0:"x",length:1},null)]);
show("direct-string", () => ["abc".indexOf("b",1),"abc".indexOf("a",1)]);
show("direct-typed", () => [new Int32Array([1,2,3]).indexOf(2),new Int32Array([1,2,3]).indexOf(9)]);
show("direct-hole-proto", () => { let a=[,"b"]; Object.setPrototypeOf(a,{__proto__:Array.prototype,0:"fromProto"}); return a.indexOf("fromProto"); });
show("direct-hole", () => [ [1,,3].indexOf(undefined), [1,,3].indexOf(3,1) ]);
show("direct-shrink", () => { let a=["x","x","x"]; return a.indexOf("x",{valueOf(){a.length=0;return 0}}); });
show("direct-from", () => { let log=[]; let a=[1]; let r=a.indexOf(1,{valueOf(){log.push("f");return 0}}); return [r,log]; });
show("direct-empty", () => { let log=[]; let a=[]; let r=a.indexOf(1,{valueOf(){log.push("f");return 0}}); return [r,log]; });
show("shadow-binding", () => { function f(Array){return Array.prototype.indexOf.call({0:"x",length:1},"x",0);} return f({prototype:{indexOf:function(x){return "fake:"+x}}}); });
show("primitive-receivers", () => [Array.prototype.indexOf.call(42,0), Array.prototype.indexOf.call(true,0), Array.prototype.indexOf.call(Symbol("s"),0), Array.prototype.indexOf.call(10n,0)]);
show("nullproto", () => Array.prototype.indexOf.call(Object.create(null),0));
show("proxy-has-false", () => { let log=[]; let t={0:"a",length:1}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return false},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.indexOf.call(p,"a",0); return [r,log]; });
show("from-mutate-delete", () => { let o={0:"a",1:"b",length:2}; return Array.prototype.indexOf.call(o,"b",{valueOf(){delete o[1];return 0}}); });
show("override", () => { Array.prototype.indexOf=function(x,f){return "custom:"+x+":"+f}; let d=[1,2].indexOf(1,0); let c=Array.prototype.indexOf.call({0:"a",length:1},"a",0); delete Array.prototype.indexOf; return [d,c]; });
"#;

const EXPECTED: &str = r#"basic:1
missing:-1
holes:[-1,0]
inherited:[1,0,-1]
nan:-1
negzero:[0,0]
objects:[0,-1]
strings:[0,-1]
order:[1,["length","length-valueOf","from","get0","get1"]]
skip-hole-log:[1,["length","from","get1"]]
empty-skips-from:[-1,[]]
from-values:[2,0,0,0,-1,0,1,2,0]
length-values:[0,-1,-1,0]
length-side:[-1,["length","from"],"c"]
getter-side:1
getter-throws:"RangeError:g"
length-throws:"RangeError:l"
from-throws:"RangeError:f"
symbol-from:"TypeError:Cannot convert a symbol to a number"
bigint-from:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
symbol-length:"TypeError:Cannot convert a symbol to a number"
proxy:[1,["get:length","has:1","get:1"]]
string:[1,-1]
typed:[1,-1]
apply:[1,-1,-1,-1]
direct-string:[1,-1]
direct-typed:[1,-1]
direct-hole-proto:0
direct-hole:[-1,2]
direct-shrink:-1
direct-from:[0,["f"]]
direct-empty:[-1,[]]
shadow-binding:"fake:x"
primitive-receivers:[-1,-1,-1,-1]
nullproto:-1
proxy-has-false:[-1,["get:length","has:0"]]
from-mutate-delete:-1
override:["custom:1:0","custom:a:0"]
"#;

const RESIZE_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('borrowed-generic', function () { var o={0:'a',1:'b',length:2}; return [Array.prototype.indexOf.call(o,'b'),Array.prototype.indexOf.call(o,'z')].join(','); });
show('borrowed-sparse', function () { var a=[1,,3,,5]; return [Array.prototype.indexOf.call(a,undefined),Array.prototype.indexOf.call(a,3),Array.prototype.indexOf.call(a,5,3)].join(','); });
show('borrowed-length-captured', function () { var o={0:'a',1:'b',length:2}; return Array.prototype.indexOf.call(o,'b',{valueOf:function(){o.length=0;return 0;}}); });
show('borrowed-from-adds', function () { var o={0:'a',length:1}; return Array.prototype.indexOf.call(o,'b',{valueOf:function(){o[1]='b';o.length=2;return 0;}}); });
show('borrowed-shrink', function () { var b=new ArrayBuffer(24,{maxByteLength:32}); var a=new BigInt64Array(b); a[0]=1n;a[1]=2n;a[2]=3n; var f={valueOf:function(){b.resize(8);return 0;}}; return [Array.prototype.indexOf.call(a,2n,f),Array.prototype.indexOf.call(a,1n,f),Array.prototype.indexOf.call(a,undefined,f)].join(','); });
show('borrowed-shrink-zero', function () { var b=new ArrayBuffer(4,{maxByteLength:20}); var a=new Int8Array(b); var f={valueOf:function(){b.resize(0);return 10;}}; return [Array.prototype.indexOf.call(a,undefined,f),a.length].join(','); });
show('borrowed-shrink-oob', function () { var b=new ArrayBuffer(4,{maxByteLength:20}); var a=new Int8Array(b,1); var f={valueOf:function(){b.resize(0);return 10;}}; return [Array.prototype.indexOf.call(a,undefined,f),a.length].join(','); });
show('borrowed-grow', function () { var b=new ArrayBuffer(8,{maxByteLength:32}); var a=new Int8Array(b); a[0]=1; var f={valueOf:function(){b.resize(16);return 0;}}; return [Array.prototype.indexOf.call(a,1,f),Array.prototype.indexOf.call(a,undefined,f)].join(','); });
show('borrowed-detach-undefined', function () { var b=new ArrayBuffer(8); var a=new Int8Array(b); var f={valueOf:function(){b.transfer();return 0;}}; return Array.prototype.indexOf.call(a,undefined,f); });
show('borrowed-detach-value', function () { var b=new ArrayBuffer(8); var a=new Int8Array(b); a[0]=1; var f={valueOf:function(){b.transfer();return 0;}}; return Array.prototype.indexOf.call(a,1,f); });
show('borrowed-nan', function () { var a=new Float32Array([NaN,-0,1.5]); return [Array.prototype.indexOf.call(a,NaN),Array.prototype.indexOf.call(a,0),Array.prototype.indexOf.call(a,1.5)].join(','); });
show('borrowed-bigint', function () { var a=new BigInt64Array([1n,2n]); return [Array.prototype.indexOf.call(a,2n),Array.prototype.indexOf.call(a,2)].join(','); });
show('direct-object-from', function () { var a=new Int32Array([1,2,3]); return [a.indexOf(3,{valueOf:function(){return -1;}}),a.indexOf(2,{toString:function(){return '1';}})].join(','); });
show('direct-object-from-bigint', function () { var a=new BigInt64Array([1n,2n,3n]); return a.indexOf(2n,{valueOf:function(){return 1;}}); });
show('direct-shrink', function () { var b=new ArrayBuffer(24,{maxByteLength:32}); var a=new BigInt64Array(b); a[0]=1n;a[1]=2n;a[2]=3n; var f={valueOf:function(){b.resize(8);return 0;}}; return [a.indexOf(2n,f),a.indexOf(1n,f),a.indexOf(undefined,f)].join(','); });
show('direct-shrink-zero', function () { var b=new ArrayBuffer(4,{maxByteLength:20}); var a=new Int8Array(b); var f={valueOf:function(){b.resize(0);return 10;}}; return [a.indexOf(undefined,f),a.length].join(','); });
show('direct-shrink-oob', function () { var b=new ArrayBuffer(4,{maxByteLength:20}); var a=new Int8Array(b,1); var f={valueOf:function(){b.resize(0);return 10;}}; return [a.indexOf(undefined,f),a.length].join(','); });
show('direct-grow', function () { var b=new ArrayBuffer(8,{maxByteLength:32}); var a=new Int8Array(b); a[0]=1; var f={valueOf:function(){b.resize(16);return 0;}}; return [a.indexOf(1,f),a.indexOf(undefined,f)].join(','); });
show('direct-detach', function () { var b=new ArrayBuffer(8); var a=new Int8Array(b); a[0]=1; var f={valueOf:function(){b.transfer();return 0;}}; return a.indexOf(1,f); });
show('direct-detached-start', function () { var b=new ArrayBuffer(8); var a=new Int8Array(b); b.transfer(); return a.indexOf(1,{valueOf:function(){return 0;}}); });
show('direct-nan', function () { var a=new Float32Array([NaN,-0,1.5]); return [a.indexOf(NaN),a.indexOf(0),a.indexOf(1.5)].join(','); });
show('generic-hole-throw', function () { var o={length:3}; Object.defineProperty(o,'1',{get:function(){throw new RangeError('g');}}); return Array.prototype.indexOf.call(o,'x',0); });
"#;

const RESIZE_EXPECTED: &[&str] = &[
    "borrowed-generic:1,-1",
    "borrowed-sparse:-1,2,4",
    "borrowed-length-captured:1",
    "borrowed-from-adds:-1",
    "borrowed-shrink:-1,0,-1",
    "borrowed-shrink-zero:-1,0",
    "borrowed-shrink-oob:-1,0",
    "borrowed-grow:0,-1",
    "borrowed-detach-undefined:-1",
    "borrowed-detach-value:-1",
    "borrowed-nan:-1,1,2",
    "borrowed-bigint:1,-1",
    "direct-object-from:2,1",
    "direct-object-from-bigint:1",
    "direct-shrink:-1,0,-1",
    "direct-shrink-zero:-1,0",
    "direct-shrink-oob:-1,0",
    "direct-grow:0,-1",
    "direct-detach:-1",
    "direct-detached-start:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "direct-nan:-1,1,2",
    "generic-hole-throw:RangeError|g",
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
fn index_of_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed indexOf", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn borrowed_index_of_covers_sparse_and_resizable_receivers() {
    let output = run_script(rust_shell(), None, RESIZE_SCRIPT);
    assert_success("resizable indexOf", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), RESIZE_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn resizable_typed_index_of_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), RESIZE_SCRIPT);
    let actual = run_script(rust_shell(), None, RESIZE_SCRIPT);
    assert_same_output("resizable typed indexOf", &expected, &actual);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_index_of_call_corpus_matches_native() {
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
const froms = [undefined, 0, 1, -1, -10, 10, NaN, Infinity, 1.9];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < searches.length; j++) {
        for (let k = 0; k < froms.length; k++) {
            show("r" + i + "s" + j + "f" + k, function () {
                return Array.prototype.indexOf.call(receivers[i], searches[j], froms[k]);
            });
        }
    }
}
const holes = { length: 4 };
Object.defineProperty(holes, "1", { get() { return "one"; } });
Object.defineProperty(holes, "3", { get() { throw new RangeError("three"); } });
show("hole-one", function () { return Array.prototype.indexOf.call(holes, "one", 0); });
show("hole-gap", function () { return Array.prototype.indexOf.call(holes, undefined, 0); });
show("hole-throw", function () {
    try { Array.prototype.indexOf.call(holes, "x", 0); }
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
    return [Array.prototype.indexOf.call(o, "b", from), log];
});
show("proxy", function () {
    let log = [];
    let t = { 0: "a", 1: "b", length: 2 };
    let p = new Proxy(t, {
        has(o, k) { log.push("has:" + String(k)); return Reflect.has(o, k); },
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.indexOf.call(p, "b", 1), log];
});
show("apply", function () {
    return Array.prototype.indexOf.apply({ 0: "a", 1: "b", length: 2 }, ["b", 1]);
});
show("typed", function () {
    return Array.prototype.indexOf.call(new BigInt64Array([1n, 2n]), 2n);
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("indexOf call corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_index_of_programs_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    // Pinned programs that loop `testLoopCount` times get a small fixed count
    // so the differential run stays bounded.
    let programs: &[(&str, Option<(&str, &str)>)] = &[
        ("array-indexof-hole.js", Some(("testLoopCount", "20"))),
        (
            "array-indexof-hole-with-prototype.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-indexof-negative-index.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-indexof-non-int32-start-index.js",
            Some(("testLoopCount", "20")),
        ),
        ("array-indexof-string.js", Some(("testLoopCount", "20"))),
        ("array-indexof-symbol.js", Some(("testLoopCount", "20"))),
        ("array-indexof-object.js", Some(("testLoopCount", "20"))),
        ("array-indexof-index.js", Some(("testLoopCount", "20"))),
        ("array-indexof-negative-zero.js", None),
        ("array-indexof-infinity.js", None),
        ("array-indexof-hole-nan.js", None),
        (
            "array-indexof-array-prototype-change.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-indexof-object-prototype-change.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-indexof-fast-path-effects.js",
            Some(("testLoopCount", "20")),
        ),
        ("array-indexof.js", Some(("testLoopCount", "20"))),
        (
            "array-indexof-have-a-bad-time-getter.js",
            Some(("testLoopCount", "20")),
        ),
        ("typedarray-indexOf-out-of-range-double.js", None),
    ];
    let (native, lib) = native_shell();
    for (name, replacement) in programs {
        let path = root.join(name);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read pinned indexOf test {}: {error}", path.display()));
        let source = match replacement {
            Some((from, to)) => {
                assert!(
                    source.contains(from),
                    "pinned {name} no longer contains {from}"
                );
                source.replace(from, to)
            }
            None => {
                assert!(
                    !source.contains("testLoopCount"),
                    "pinned {name} now loops and needs a bounded replacement"
                );
                source
            }
        };
        let script = format!("{source}\nprint(\"ok\");\n");
        let expected = run_script(&native, Some(&lib), &script);
        let actual = run_script(rust_shell(), None, &script);
        assert_same_output(name, &expected, &actual);
    }
}
