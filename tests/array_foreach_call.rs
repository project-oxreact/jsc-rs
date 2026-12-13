// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.forEach` over arrays, strings, typed arrays and
//! array-like receivers, including its explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the conversion order: the receiver is boxed, `length`
//! is read and converted, the callback is checked for callability, and then the
//! shared indexed loop reads each present index and calls back with
//! `(element, index, receiver)`. Holes are skipped; inherited values,
//! accessors and proxies stay visible; `thisArg` is honored; and the callback
//! result is ignored. Direct array, typed view and collection iteration keep
//! their existing lowering. The ignored test compares a bounded generated
//! corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_foreach_call -- --ignored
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
show("basic", () => { let log=[]; let r=Array.prototype.forEach.call({0:1,1:2,2:3,length:3},(x,i,a)=>log.push([x,i,a])); return [r,log]; });
show("holes", () => { let log=[]; Array.prototype.forEach.call({length:3,1:2},x=>log.push(x)); return log; });
show("inherited", () => { let p={1:5}; let o={__proto__:p,length:2,0:1}; let log=[]; Array.prototype.forEach.call(o,x=>log.push(x)); return log; });
show("thisArg", () => { let log=[]; Array.prototype.forEach.call({0:1,length:1},function(x,i,a){log.push([x,i,a.length,this.v])},{v:7}); return log; });
show("order", () => { let log=[]; let o={get length(){log.push("length");return {valueOf(){log.push("lv");return 2}}},get 0(){log.push("g0");return 1},get 1(){log.push("g1");return 2}}; Array.prototype.forEach.call(o,x=>log.push("cb"+x)); return log; });
show("skipLog", () => { let log=[]; let o={length:3,get 0(){log.push("g0");return 1},get 2(){log.push("g2");return 3}}; Array.prototype.forEach.call(o,x=>log.push("cb"+x)); return log; });
show("empty", () => { let log=[]; Array.prototype.forEach.call({length:0},()=>log.push("cb")); return log; });
show("lengthValues", () => { let log=[]; [Array.prototype.forEach.call({0:1,length:"1"},x=>log.push(x)),Array.prototype.forEach.call({0:1,length:-1},x=>log.push(x)),Array.prototype.forEach.call({0:1,length:NaN},x=>log.push(x))]; return log; });
show("lengthThrows", () => { try{Array.prototype.forEach.call({get length(){throw new RangeError("l")}},()=>{})}catch(e){return e.name+":"+e.message} });
show("getterThrows", () => { try{Array.prototype.forEach.call({length:2,get 1(){throw new RangeError("g")}},()=>{})}catch(e){return e.name+":"+e.message} });
show("callbackThrows", () => { try{Array.prototype.forEach.call({0:1,length:1},()=>{throw new RangeError("c")})}catch(e){return e.name+":"+e.message} });
show("notCallable", () => { try{Array.prototype.forEach.call({length:1},5)}catch(e){return e.name+":"+e.message} });
show("notCallableOrder", () => { let log=[]; let o={get length(){log.push("length");return 1}}; try{Array.prototype.forEach.call(o,5)}catch(e){log.push(e.name)} return log; });
show("apply", () => { let log=[]; let r=Array.prototype.forEach.apply({0:1,1:2,length:2},[x=>log.push(x)]); return [r,log]; });
show("applyThis", () => { let log=[]; Array.prototype.forEach.apply({0:1,length:1},[function(){log.push(this.v)},{v:3}]); return log; });
show("applyEmpty", () => { try{Array.prototype.forEach.apply({length:1},[])}catch(e){return e.name+":"+e.message} });
show("string", () => { let log=[]; Array.prototype.forEach.call("abc",x=>log.push(x)); return log; });
show("typed", () => { let log=[]; Array.prototype.forEach.call(new Int32Array([1,2,3]),x=>log.push(x)); return log; });
show("proxy", () => { let log=[]; let t={0:1,1:2,length:2}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return Reflect.has(o,k)},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); Array.prototype.forEach.call(p,x=>log.push("cb"+x)); return log; });
show("mutateValue", () => { let o={0:1,1:2,length:2}; let log=[]; Array.prototype.forEach.call(o,(x,i)=>{log.push(x);o[1]=9}); return log; });
show("mutateLength", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; Array.prototype.forEach.call(o,(x,i)=>{log.push(x);o.length=1}); return log; });
show("addIndex", () => { let o={0:1,length:1}; let log=[]; Array.prototype.forEach.call(o,(x,i)=>{log.push(x);o[1]=2;o.length=2}); return log; });
show("receiverArg", () => { let o={0:1,length:1}; let seen; Array.prototype.forEach.call(o,function(x,i,a){seen=(a===o)}); return seen; });
show("returnIgnored", () => { let log=[]; let r=Array.prototype.forEach.call({0:1,1:2,length:2},x=>{log.push(x);return x===1}); return [r,log]; });
show("direct", () => { let log=[]; [1,2,3].forEach(x=>log.push(x)); return log; });
show("directHole", () => { let log=[]; let n=0; [,1].forEach(x=>{n++;log.push(x)}); return [log,n]; });
show("directThis", () => { let log=[]; [1].forEach(function(){log.push(this.v)},{v:3}); return log; });
show("directSome", () => [[1,2,3].some(x=>x===2), [1,2,3].some(x=>x===9)]);
show("directEvery", () => [[1,2,3].every(x=>x>0), [1,2,3].every(x=>x<3)]);
show("directMap", () => [1,2].map(x=>x*2));
show("directFilter", () => [1,2,3].filter(x=>x%2===1));
show("directReduce", () => [[1,2,3].reduce((a,b)=>a+b), [1,2,3].reduce((a,b)=>a+b,10)]);
show("directTyped", () => { let log=[]; new Int32Array([1,2]).forEach(x=>log.push(x)); return log; });
show("directSet", () => { let log=[]; new Set([1,2]).forEach(x=>log.push(x)); return log; });
show("directMapCollection", () => { let log=[]; new Map([[1,"a"]]).forEach((v,k)=>log.push([v,k])); return log; });
show("override", () => { Array.prototype.forEach=function(cb){return "custom"}; let d=[1].forEach(()=>{}); let c=Array.prototype.forEach.call({0:1,length:1},()=>{}); delete Array.prototype.forEach; return [d,c]; });
show("shadowBinding", () => { function f(Array){return Array.prototype.forEach.call({0:1,length:1},()=>{});} return f({prototype:{forEach:function(cb){return "fake"}}}); });
"#;

const EXPECTED: &str = r#"basic:[null,[[1,0,{"0":1,"1":2,"2":3,"length":3}],[2,1,{"0":1,"1":2,"2":3,"length":3}],[3,2,{"0":1,"1":2,"2":3,"length":3}]]]
holes:[2]
inherited:[1,5]
thisArg:[[1,0,1,7]]
order:["length","lv","g0","cb1","g1","cb2"]
skipLog:["g0","cb1","g2","cb3"]
empty:[]
lengthValues:[1]
lengthThrows:"RangeError:l"
getterThrows:"RangeError:g"
callbackThrows:"RangeError:c"
notCallable:"TypeError:Array.prototype.forEach callback must be a function"
notCallableOrder:["length","TypeError"]
apply:[null,[1,2]]
applyThis:[3]
applyEmpty:"TypeError:Array.prototype.forEach callback must be a function"
string:["a","b","c"]
typed:[1,2,3]
proxy:["get:length","has:0","get:0","cb1","has:1","get:1","cb2"]
mutateValue:[1,9]
mutateLength:[1,2,3]
addIndex:[1]
receiverArg:true
returnIgnored:[null,[1,2]]
direct:[1,2,3]
directHole:[[1],1]
directThis:[3]
directSome:[true,false]
directEvery:[true,false]
directMap:[2,4]
directFilter:[1,3]
directReduce:[6,16]
directTyped:[1,2]
directSet:[1,2]
directMapCollection:[["a",1]]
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
fn for_each_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed forEach", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_for_each_call_corpus_matches_native() {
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
const callbacks = [
    function (x, k, a, log, self) { log.push([x, k, a === self, this.marker]); },
    function (x, k, a, log) { log.push(x); a[1] = 9; },
    function (x, k, a, log) { log.push(x); a.length = 1; },
    function (x, k, a, log) { if (k === 1) throw new RangeError("stop"); log.push(x); },
];
const thisArg = { marker: 7 };
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < callbacks.length; j++) {
        show("r" + i + "c" + j, function () {
            let log = [];
            try {
                let result = Array.prototype.forEach.call(
                    receivers[i],
                    function (x, k, a) { callbacks[j](x, k, a, log, receivers[i]); },
                    thisArg,
                );
                return [result, log];
            } catch (e) {
                return [e.name, e.message, log];
            }
        });
    }
}
show("length-order", function () {
    let log = [];
    let o = { get length() { log.push("length"); return { valueOf() { log.push("lv"); return 2; } }; },
               get 0() { log.push("g0"); return 1; },
               get 1() { log.push("g1"); return 2; } };
    Array.prototype.forEach.call(o, function (x) { log.push("cb" + x); });
    return log;
});
show("proxy", function () {
    let log = [];
    let t = { 0: 1, 1: 2, length: 2 };
    let p = new Proxy(t, {
        has(o, k) { log.push("has:" + String(k)); return Reflect.has(o, k); },
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    Array.prototype.forEach.call(p, function (x) { log.push("cb" + x); });
    return log;
});
show("not-callable", function () {
    let log = [];
    let o = { get length() { log.push("length"); return 0; } };
    try { Array.prototype.forEach.call(o, 5); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    let log = [];
    let result = Array.prototype.forEach.apply({ 0: 1, 1: 2, length: 2 }, [
        function (x) { log.push(x); },
        { marker: 7 },
    ]);
    return [result, log];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("forEach call corpus", &expected, &actual);
}
