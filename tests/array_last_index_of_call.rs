// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.lastIndexOf` over arrays, strings, typed arrays and
//! array-like receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the descending conversion and visit order: a nullish
//! receiver throws, then `length` is read and converted, a zero length returns
//! -1 before `fromIndex` is converted, a missing `fromIndex` starts at the last
//! index while an explicit `undefined` converts to zero, and each index is
//! checked with `HasProperty` before an ordinary get. Holes are skipped;
//! inherited indexed values, accessors and proxies stay visible. Values compare
//! with strict equality, so `NaN` never matches. Direct string and typed array
//! methods keep their existing paths. Ignored tests compare a bounded generated
//! corpus and bounded forms of the pinned lastIndexOf tests with the native
//! shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_SOURCE=/path/to/WebKit \
//!   WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_last_index_of_call -- --ignored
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
show("basic", () => Array.prototype.lastIndexOf.call({0:"a",1:"b",2:"a",length:3},"a"));
show("missing", () => Array.prototype.lastIndexOf.call({0:"a",1:"b",length:2},"z"));
show("holes", () => [Array.prototype.lastIndexOf.call({length:2},undefined), Array.prototype.lastIndexOf.call({0:undefined,length:1},undefined)]);
show("inherited", () => { let p={1:"p"}; let o={__proto__:p,length:2,0:"a"}; return [Array.prototype.lastIndexOf.call(o,"p"),Array.prototype.lastIndexOf.call(o,"a"),Array.prototype.lastIndexOf.call(o,undefined)]; });
show("nan", () => Array.prototype.lastIndexOf.call({0:NaN,1:1,length:2},NaN));
show("negzero", () => [Array.prototype.lastIndexOf.call({0:0,length:1},-0),Array.prototype.lastIndexOf.call({0:-0,length:1},0)]);
show("objects", () => { let a={},b={}; return [Array.prototype.lastIndexOf.call({0:a,1:b,length:2},a),Array.prototype.lastIndexOf.call({0:a,length:1},b)]; });
show("strings", () => { let s="ab"; return [Array.prototype.lastIndexOf.call({0:s,length:1},"ab"),Array.prototype.lastIndexOf.call({0:s,length:1},"a")]; });
show("order", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return {valueOf(){log.push("length-valueOf");return 3}}}}); Object.defineProperty(o,"0",{get(){log.push("get0");return "a"}}); Object.defineProperty(o,"1",{get(){log.push("get1");return "b"}}); Object.defineProperty(o,"2",{get(){log.push("get2");return "c"}}); let from={valueOf(){log.push("from");return 2}}; let r=Array.prototype.lastIndexOf.call(o,"a",from); return [r,log]; });
show("skip-hole-log", () => { let log=[]; let o={}; Object.defineProperty(o,"length",{get(){log.push("length");return 3}}); Object.defineProperty(o,"0",{get(){log.push("get0");return "a"}}); Object.defineProperty(o,"2",{get(){log.push("get2");return "c"}}); let from={valueOf(){log.push("from");return 2}}; let r=Array.prototype.lastIndexOf.call(o,"a",from); return [r,log]; });
show("empty-skips-from", () => { let log=[]; let o={length:0}; let r=Array.prototype.lastIndexOf.call(o,1,{valueOf(){log.push("from");return 0}}); return [r,log]; });
show("from-values", () => { let o={0:"a",1:"b",2:"a",3:"b",length:4}; return [Array.prototype.lastIndexOf.call(o,"a",-2),Array.prototype.lastIndexOf.call(o,"a",-4),Array.prototype.lastIndexOf.call(o,"a",-5),Array.prototype.lastIndexOf.call(o,"a",-Infinity),Array.prototype.lastIndexOf.call(o,"b",Infinity),Array.prototype.lastIndexOf.call(o,"a",NaN),Array.prototype.lastIndexOf.call(o,"b",1.9),Array.prototype.lastIndexOf.call(o,"a","1"),Array.prototype.lastIndexOf.call(o,"a",-0)]; });
show("from-presence", () => { let o={0:"a",1:"b",length:2}; return [Array.prototype.lastIndexOf.call(o,"a"),Array.prototype.lastIndexOf.call(o,"a",undefined),Array.prototype.lastIndexOf.call(o,"a",null),Array.prototype.lastIndexOf.call(o,"b",undefined),Array.prototype.lastIndexOf.call(o,"b",null)]; });
show("length-values", () => [Array.prototype.lastIndexOf.call({0:"a",length:"1"},"a"),Array.prototype.lastIndexOf.call({0:"a",length:-1},"a"),Array.prototype.lastIndexOf.call({0:"a",length:NaN},"a")]);
show("length-side", () => { let log=[]; let o={get length(){log.push("length");return 2},0:"a",1:"b"}; let r=Array.prototype.lastIndexOf.call(o,"a",{valueOf(){log.push("from");o[0]="c";return 1}}); return [r,log,o[0]]; });
show("getter-side", () => { let o={length:2,0:"a",get 1(){o.length=0;return "b"}}; return Array.prototype.lastIndexOf.call(o,"b",1); });
show("getter-throws", () => attempt(()=>Array.prototype.lastIndexOf.call({length:2,get 1(){throw new RangeError("g")}},"x")));
show("length-throws", () => attempt(()=>Array.prototype.lastIndexOf.call({get length(){throw new RangeError("l")}},"x")));
show("from-throws", () => attempt(()=>Array.prototype.lastIndexOf.call({length:1},1,{valueOf(){throw new RangeError("f")}})));
show("symbol-from", () => attempt(()=>Array.prototype.lastIndexOf.call({length:1},1,Symbol())));
show("bigint-from", () => attempt(()=>Array.prototype.lastIndexOf.call({length:1},1,1n)));
show("symbol-length", () => attempt(()=>Array.prototype.lastIndexOf.call({length:Symbol()},1)));
show("proxy", () => { let log=[]; let t={0:"a",1:"b",2:"c",length:3}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return Reflect.has(o,k)},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.lastIndexOf.call(p,"a",2); return [r,log]; });
show("string", () => [Array.prototype.lastIndexOf.call("abc","b"),Array.prototype.lastIndexOf.call("abc","c",1)]);
show("typed", () => [Array.prototype.lastIndexOf.call(new Int32Array([1,2,1]),1),Array.prototype.lastIndexOf.call(new Int32Array([1,2,1]),1,1)]);
show("apply", () => [Array.prototype.lastIndexOf.apply({0:"a",1:"b",2:"a",length:3},["a"]),Array.prototype.lastIndexOf.apply({0:"a",1:"b",2:"a",length:3},["a",undefined]),Array.prototype.lastIndexOf.apply({0:"a",1:"b",2:"a",length:3},["a",1]),Array.prototype.lastIndexOf.apply({length:1},[])]);
show("direct-string", () => ["abc".lastIndexOf("b"),"abc".lastIndexOf("a",1)]);
show("direct-typed", () => [new Int32Array([1,2,1]).lastIndexOf(1),new Int32Array([1,2,1]).lastIndexOf(1,1)]);
show("direct-hole-proto", () => { let a=[,"b"]; Object.setPrototypeOf(a,{__proto__:Array.prototype,0:"fromProto"}); return a.lastIndexOf("fromProto"); });
show("direct-hole", () => [ [1,,3].lastIndexOf(undefined), [1,,3].lastIndexOf(1,1) ]);
show("direct-shrink", () => { let a=["x","x","x"]; return a.lastIndexOf("x",{valueOf(){a.length=0;return 2}}); });
show("direct-from", () => { let log=[]; let a=[1,2,1]; let r=a.lastIndexOf(1,{valueOf(){log.push("f");return 2}}); return [r,log]; });
show("direct-empty", () => { let log=[]; let a=[]; let r=a.lastIndexOf(1,{valueOf(){log.push("f");return 0}}); return [r,log]; });
show("shadow-binding", () => { function f(Array){return Array.prototype.lastIndexOf.call({0:"x",length:1},"x",0);} return f({prototype:{lastIndexOf:function(x){return "fake:"+x}}}); });
show("primitive-receivers", () => [Array.prototype.lastIndexOf.call(42,0), Array.prototype.lastIndexOf.call(true,0), Array.prototype.lastIndexOf.call(Symbol("s"),0), Array.prototype.lastIndexOf.call(10n,0)]);
show("nullproto", () => Array.prototype.lastIndexOf.call(Object.create(null),0));
show("proxy-has-false", () => { let log=[]; let t={0:"a",length:1}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return false},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.lastIndexOf.call(p,"a",0); return [r,log]; });
show("from-mutate-delete", () => { let o={0:"a",1:"b",length:2}; return Array.prototype.lastIndexOf.call(o,"a",{valueOf(){delete o[0];return 1}}); });
show("huge-quick", () => Array.prototype.lastIndexOf.call({length:4294967296,4294967295:"x"},"x"));
show("override", () => { Array.prototype.lastIndexOf=function(x,f){return "custom:"+x+":"+f}; let d=[1,2].lastIndexOf(1,0); let c=Array.prototype.lastIndexOf.call({0:"a",length:1},"a",0); delete Array.prototype.lastIndexOf; return [d,c]; });
"#;

const EXPECTED: &str = r#"basic:2
missing:-1
holes:[-1,0]
inherited:[1,0,-1]
nan:-1
negzero:[0,0]
objects:[0,-1]
strings:[0,-1]
order:[0,["length","length-valueOf","from","get2","get1","get0"]]
skip-hole-log:[0,["length","from","get2","get0"]]
empty-skips-from:[-1,[]]
from-values:[2,0,-1,-1,3,0,1,0,0]
from-presence:[0,0,0,-1,-1]
length-values:[0,-1,-1]
length-side:[-1,["length","from"],"c"]
getter-side:1
getter-throws:"RangeError:g"
length-throws:"RangeError:l"
from-throws:"RangeError:f"
symbol-from:"TypeError:Cannot convert a symbol to a number"
bigint-from:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
symbol-length:"TypeError:Cannot convert a symbol to a number"
proxy:[0,["get:length","has:2","get:2","has:1","get:1","has:0","get:0"]]
string:[1,-1]
typed:[2,0]
apply:[2,0,0,-1]
direct-string:[1,0]
direct-typed:[2,0]
direct-hole-proto:0
direct-hole:[-1,0]
direct-shrink:-1
direct-from:[2,["f"]]
direct-empty:[-1,[]]
shadow-binding:"fake:x"
primitive-receivers:[-1,-1,-1,-1]
nullproto:-1
proxy-has-false:[-1,["get:length","has:0"]]
from-mutate-delete:-1
huge-quick:4294967295
override:["custom:1:0","custom:a:0"]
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
fn last_index_of_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed lastIndexOf", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn long_descending_search_is_bounded() {
    // One more element than the visit bound, with no match, must stop with an
    // explicit limit instead of walking an enormous sparse length.
    let output = run_script(
        rust_shell(),
        None,
        "Array.prototype.lastIndexOf.call({length:1048577}, \"x\")",
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_last_index_of_call_corpus_matches_native() {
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
    new Int32Array([1, 2, 1]), shared,
];
const searches = [1, undefined, "a", NaN, shared, -0];
const froms = [undefined, 0, 1, -1, -10, 10, NaN, Infinity, -Infinity, 1.9];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < searches.length; j++) {
        show("missing" + i + "s" + j, function () {
            return Array.prototype.lastIndexOf.call(receivers[i], searches[j]);
        });
        for (let k = 0; k < froms.length; k++) {
            show("r" + i + "s" + j + "f" + k, function () {
                return Array.prototype.lastIndexOf.call(receivers[i], searches[j], froms[k]);
            });
        }
    }
}
const holes = { length: 4 };
Object.defineProperty(holes, "1", { get() { return "one"; } });
Object.defineProperty(holes, "3", { get() { throw new RangeError("three"); } });
show("hole-one", function () { return Array.prototype.lastIndexOf.call(holes, "one", 3); });
show("hole-gap", function () { return Array.prototype.lastIndexOf.call(holes, undefined, 3); });
show("hole-throw", function () {
    try { Array.prototype.lastIndexOf.call(holes, "x", 3); }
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
    return [Array.prototype.lastIndexOf.call(o, "a", from), log];
});
show("presence", function () {
    let o = { 0: "a", 1: "b", length: 2 };
    return [
        Array.prototype.lastIndexOf.call(o, "a"),
        Array.prototype.lastIndexOf.call(o, "a", undefined),
        Array.prototype.lastIndexOf.apply(o, ["a"]),
        Array.prototype.lastIndexOf.apply(o, ["a", undefined]),
    ];
});
show("proxy", function () {
    let log = [];
    let t = { 0: "a", 1: "b", length: 2 };
    let p = new Proxy(t, {
        has(o, k) { log.push("has:" + String(k)); return Reflect.has(o, k); },
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.lastIndexOf.call(p, "a", 1), log];
});
show("apply", function () {
    return Array.prototype.lastIndexOf.apply({ 0: "a", 1: "b", length: 2 }, ["a", 1]);
});
show("typed", function () {
    return Array.prototype.lastIndexOf.call(new BigInt64Array([1n, 1n]), 1n);
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("lastIndexOf call corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_last_index_of_programs_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress");
    // Pinned programs that loop `testLoopCount` times get a small fixed count
    // so the differential run stays bounded.
    let programs: &[(&str, Option<(&str, &str)>)] = &[
        ("array-lastindexof-hole-nan.js", None),
        ("array-lastindexof-infinity.js", None),
        ("array-lastindexof-negative-zero.js", None),
        (
            "array-lastindexof-fast-path-effects.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-int32use.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-stringuse.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-objectuse.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-symboluse.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-doublerepuse.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-untypeduse-contiguous.js",
            Some(("testLoopCount", "20")),
        ),
        (
            "array-prototype-lastIndexOf-untypeduse-int32.js",
            Some(("testLoopCount", "20")),
        ),
        ("typed-array-lastIndexOf-exception-check.js", None),
    ];
    let (native, lib) = native_shell();
    for (name, replacement) in programs {
        let path = root.join(name);
        let source = fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read pinned lastIndexOf test {}: {error}", path.display())
        });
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
