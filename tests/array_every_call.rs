// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.every` over arrays, strings, typed arrays and array-like
//! receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the conversion order: the receiver is boxed, `length`
//! is read and converted, the callback is checked for callability, and then the
//! shared indexed loop reads each present index and calls back with
//! `(element, index, receiver)`. Holes are skipped; inherited values,
//! accessors and proxies stay visible; `thisArg` is honored; and the first
//! falsy result stops the loop. Direct array iteration methods keep their
//! existing lowering. The ignored test compares a bounded generated corpus
//! with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_every_call -- --ignored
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
show("basic", () => Array.prototype.every.call({0:1,1:2,2:3,length:3}, x=>x>0));
show("fail", () => Array.prototype.every.call({0:1,1:0,2:3,length:3}, x=>x>0));
show("truthy", () => Array.prototype.every.call({0:1,1:"x",2:true,length:3}, x=>x));
show("falsy", () => Array.prototype.every.call({0:1,1:"",length:2}, x=>x));
show("holes", () => { let n=0; let r=Array.prototype.every.call({length:3}, x=>{n++;return false}); return [r,n]; });
show("inherited", () => { let p={1:5}; let o={__proto__:p,length:2,0:1}; return Array.prototype.every.call(o,x=>x>0); });
show("thisArg", () => Array.prototype.every.call({0:1,length:1},function(x,i,a){return this.v===7&&x===1&&i===0&&a[0]===1},{v:7}));
show("short", () => { let log=[]; let r=Array.prototype.every.call({0:1,1:2,2:3,length:3},(x,i)=>{log.push([x,i]);return x<2}); return [r,log]; });
show("lengthOrder", () => { let log=[]; let o={get length(){log.push("length");return {valueOf(){log.push("lv");return 2}}},get 0(){log.push("g0");return 1},get 1(){log.push("g1");return 2}}; let r=Array.prototype.every.call(o,()=>{log.push("cb");return true}); return [r,log]; });
show("skipLog", () => { let log=[]; let o={length:3,get 0(){log.push("g0");return 1},get 2(){log.push("g2");return 3}}; let r=Array.prototype.every.call(o,(x)=>{log.push("cb"+x);return true}); return [r,log]; });
show("empty", () => { let log=[]; let r=Array.prototype.every.call({length:0},()=>{log.push("cb");return false}); return [r,log]; });
show("lengthValues", () => [Array.prototype.every.call({0:1,length:"1"},x=>x===1),Array.prototype.every.call({0:1,length:-1},x=>x===1),Array.prototype.every.call({0:1,length:NaN},x=>x===1)]);
show("lengthThrows", () => { try{Array.prototype.every.call({get length(){throw new RangeError("l")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("getterThrows", () => { try{Array.prototype.every.call({length:2,get 1(){throw new RangeError("g")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("callbackThrows", () => { try{Array.prototype.every.call({0:1,length:1},()=>{throw new RangeError("c")})}catch(e){return e.name+":"+e.message} });
show("notCallable", () => { try{Array.prototype.every.call({length:1},5)}catch(e){return e.name+":"+e.message} });
show("notCallableOrder", () => { let log=[]; let o={get length(){log.push("length");return 1}}; try{Array.prototype.every.call(o,5)}catch(e){log.push(e.name)} return log; });
show("apply", () => [Array.prototype.every.apply({0:1,1:2,length:2},[x=>x>0]),Array.prototype.every.apply({0:1,length:1},[x=>x===1,{v:1}])]);
show("applyEmpty", () => { try{Array.prototype.every.apply({length:1},[])}catch(e){return e.name+":"+e.message} });
show("string", () => [Array.prototype.every.call("abc",x=>typeof x==="string"),Array.prototype.every.call("abc",x=>x==="a")]);
show("typed", () => [Array.prototype.every.call(new Int32Array([1,2,3]),x=>x>0),Array.prototype.every.call(new Int32Array([1,2,3]),x=>x<3)]);
show("proxy", () => { let log=[]; let t={0:1,1:2,length:2}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return Reflect.has(o,k)},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.every.call(p,x=>x>0); return [r,log]; });
show("mutateDuring", () => { let o={0:1,1:2,length:2}; let r=Array.prototype.every.call(o,(x,i)=>{o[1]=9;return x===1}); return [r,o[1]]; });
show("receiverArg", () => { let o={0:1,length:1}; return Array.prototype.every.call(o,function(x,i,a){return a===o}); });
show("direct", () => [[1,2,3].every(x=>x>0), [1,2,3].every(x=>x<3)]);
show("directHole", () => { let n=0; let r=[,1].every(x=>{n++;return true}); return [r,n]; });
show("directThis", () => [1].every(function(){return this.v===3},{v:3}));
show("directSome", () => [[1,2,3].some(x=>x===2), [1,2,3].some(x=>x===9)]);
show("directFind", () => [[1,2,3].find(x=>x>1), [1,2,3].find(x=>x>9)]);
show("directReduce", () => [[1,2,3].reduce((a,b)=>a+b), [1,2,3].reduce((a,b)=>a+b,10)]);
show("directMap", () => [1,2].map(x=>x*2));
show("directFilter", () => [1,2,3].filter(x=>x%2===1));
show("directForEach", () => { let s=0; [1,2,3].forEach(x=>{s+=x}); return s; });
show("override", () => { Array.prototype.every=function(cb){return "custom"}; let d=[1].every(()=>false); let c=Array.prototype.every.call({0:1,length:1},()=>false); delete Array.prototype.every; return [d,c]; });
show("shadowBinding", () => { function f(Array){return Array.prototype.every.call({0:1,length:1},()=>true);} return f({prototype:{every:function(cb){return "fake"}}}); });
"#;

const EXPECTED: &str = r#"basic:true
fail:false
truthy:true
falsy:false
holes:[true,0]
inherited:true
thisArg:true
short:[false,[[1,0],[2,1]]]
lengthOrder:[true,["length","lv","g0","cb","g1","cb"]]
skipLog:[true,["g0","cb1","g2","cb3"]]
empty:[true,[]]
lengthValues:[true,true,true]
lengthThrows:"RangeError:l"
getterThrows:"RangeError:g"
callbackThrows:"RangeError:c"
notCallable:"TypeError:Array.prototype.every callback must be a function"
notCallableOrder:["length","TypeError"]
apply:[true,true]
applyEmpty:"TypeError:Array.prototype.every callback must be a function"
string:[true,false]
typed:[true,false]
proxy:[true,["get:length","has:0","get:0","has:1","get:1"]]
mutateDuring:[false,9]
receiverArg:true
direct:[true,false]
directHole:[true,1]
directThis:true
directSome:[true,false]
directFind:[2,null]
directReduce:[6,16]
directMap:[2,4]
directFilter:[1,3]
directForEach:6
override:["custom","custom"]
shadowBinding:"fake"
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
fn every_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed every", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_every_call_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = [
    [1, 2, 3], [1, , 3], [], "abc",
    { 0: 1, 1: 2, length: 2 }, { length: 3, 1: 2 },
    { length: "2", 0: 1, 1: 2 }, { length: -1 },
    new Int32Array([1, 2, 3]),
];
const predicates = [
    function () { return true; },
    function (x) { return x === 1; },
    function (x) { return x === 2; },
    function (x) { return x > 1; },
    function (x) { return x; },
];
const thisArg = { marker: 7 };
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < predicates.length; j++) {
        show("r" + i + "p" + j, function () {
            let seen = [];
            let result = Array.prototype.every.call(receivers[i], function (x, k, a) {
                seen.push([x, k, a === receivers[i], this.marker]);
                return predicates[j](x);
            }, thisArg);
            return [result, seen];
        });
    }
}
show("length-order", function () {
    let log = [];
    let o = { get length() { log.push("length"); return { valueOf() { log.push("lv"); return 2; } }; },
               get 0() { log.push("g0"); return 1; },
               get 1() { log.push("g1"); return 2; } };
    return [Array.prototype.every.call(o, function (x) { log.push("cb" + x); return x === 1; }), log];
});
show("short-circuit", function () {
    let log = [];
    let result = Array.prototype.every.call({ 0: 1, 1: 2, 2: 3, length: 3 }, function (x) {
        log.push(x);
        return x === 1;
    });
    return [result, log];
});
show("proxy", function () {
    let log = [];
    let t = { 0: 1, 1: 2, length: 2 };
    let p = new Proxy(t, {
        has(o, k) { log.push("has:" + String(k)); return Reflect.has(o, k); },
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.every.call(p, function (x) { return x > 0; }), log];
});
show("not-callable", function () {
    let log = [];
    let o = { get length() { log.push("length"); return 0; } };
    try { Array.prototype.every.call(o, 5); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    let log = [];
    let result = Array.prototype.every.apply({ 0: 1, 1: 2, length: 2 }, [
        function (x) { log.push(x); return x > 0; },
        { marker: 7 },
    ]);
    return [result, log];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("every call corpus", &expected, &actual);
}
