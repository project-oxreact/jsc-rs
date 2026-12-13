// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.findLast` and `findLastIndex` over arrays, strings, typed
//! arrays and array-like receivers, including `.call`/`.apply`.
//!
//! The fixed script pins descending traversal: the receiver is boxed, `length`
//! is read and converted, the callback is checked for callability, and the
//! shared indexed loop starts at `length - 1` and walks down. Holes are read as
//! `undefined`; inherited values, accessors and proxies stay visible; `thisArg`
//! and `(element, index, receiver)` are passed; live element/length mutations
//! affect later reads; and the first truthy result stops the walk. Abrupt
//! callback or accessor completion propagates. Direct array, typed view and
//! collection iteration keep their existing lowering. The ignored test
//! compares a bounded generated corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_find_last_call -- --ignored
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
show("findLast", () => Array.prototype.findLast.call({0:1,1:2,2:1,length:3},x=>x===1));
show("findLastMissing", () => Array.prototype.findLast.call({0:1,length:2},x=>x===9));
show("findLastHole", () => { let log=[]; let r=Array.prototype.findLast.call({length:2},x=>{log.push(x);return true}); return [r,log]; });
show("findLastHoleLater", () => { let log=[]; let r=Array.prototype.findLast.call({2:1,length:3},x=>{log.push(x);return x===undefined}); return [r,log]; });
show("findLastIndex", () => Array.prototype.findLastIndex.call({0:1,1:2,2:1,length:3},x=>x===1));
show("findLastIndexMissing", () => Array.prototype.findLastIndex.call({0:1,length:2},x=>x===9));
show("findLastIndexHole", () => { let log=[]; let r=Array.prototype.findLastIndex.call({length:2},x=>{log.push(x);return true}); return [r,log]; });
show("findLastIndexLaterHole", () => { let log=[]; let r=Array.prototype.findLastIndex.call({2:1,length:3},x=>{log.push(x);return x===undefined}); return [r,log]; });
show("descendingOrder", () => { let log=[]; let r=Array.prototype.findLastIndex.call({0:1,1:2,2:3,3:4,length:4},(x,i)=>{log.push([x,i]);return false}); return [r,log]; });
show("inherited", () => { let p={1:5}; let o={__proto__:p,length:2,0:1}; let log=[]; let r=Array.prototype.findLast.call(o,x=>{log.push(x);return x===5}); return [r,log]; });
show("thisArg", () => [Array.prototype.findLast.call({0:1,length:1},function(x,i,a){return this.v===7&&x===1&&i===0&&a[0]===1},{v:7}),Array.prototype.findLastIndex.call({0:1,length:1},function(x){return this.v===7},{v:7})]);
show("order", () => { let log=[]; let o={get length(){log.push("length");return {valueOf(){log.push("lv");return 2}}},get 0(){log.push("g0");return 1},get 1(){log.push("g1");return 2}}; let r=Array.prototype.findLastIndex.call(o,x=>{log.push("cb"+x);return x===0}); return [r,log]; });
show("shortCircuit", () => { let log=[]; let r=Array.prototype.findLast.call({0:1,1:2,2:3,length:3},(x,i)=>{log.push([x,i]);return x===3}); return [r,log]; });
show("empty", () => [Array.prototype.findLast.call({length:0},()=>true),Array.prototype.findLastIndex.call({length:0},()=>true)]);
show("lengthValues", () => [Array.prototype.findLast.call({0:1,length:"1"},x=>x===1),Array.prototype.findLastIndex.call({0:1,length:-1},x=>x===1),Array.prototype.findLastIndex.call({0:1,length:NaN},x=>x===1)]);
show("lengthThrows", () => { try{Array.prototype.findLast.call({get length(){throw new RangeError("l")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("getterThrows", () => { try{Array.prototype.findLast.call({length:2,get 1(){throw new RangeError("g")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("callbackThrows", () => { try{Array.prototype.findLastIndex.call({0:1,length:1},()=>{throw new RangeError("c")})}catch(e){return e.name+":"+e.message} });
show("notCallable", () => [(()=>{try{Array.prototype.findLast.call({length:1},5)}catch(e){return e.name+":"+e.message}})(),(()=>{try{Array.prototype.findLastIndex.call({length:1},5)}catch(e){return e.name+":"+e.message}})()]);
show("notCallableOrder", () => { let log=[]; let o={get length(){log.push("length");return 1}}; try{Array.prototype.findLast.call(o,5)}catch(e){log.push(e.name)} return log; });
show("apply", () => [Array.prototype.findLast.apply({0:1,1:2,length:2},[x=>x===2]),Array.prototype.findLastIndex.apply({0:1,1:2,length:2},[x=>x===2])]);
show("applyThis", () => Array.prototype.findLast.apply({0:1,length:1},[function(){return this.v===3},{v:3}]));
show("applyEmpty", () => { try{Array.prototype.findLast.apply({length:1},[])}catch(e){return e.name+":"+e.message} });
show("string", () => [Array.prototype.findLast.call("abc",x=>x==="b"),Array.prototype.findLastIndex.call("abc",x=>x==="b")]);
show("typed", () => [Array.prototype.findLast.call(new Int32Array([1,2,3]),x=>x===2),Array.prototype.findLastIndex.call(new Int32Array([1,2,3]),x=>x===2)]);
show("proxy", () => { let log=[]; let t={0:1,1:2,length:2}; let p=new Proxy(t,{get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.findLastIndex.call(p,x=>x===1); return [r,log]; });
show("mutateValue", () => { let o={0:1,1:2,2:1,length:3}; let log=[]; let r=Array.prototype.findLast.call(o,(x,i)=>{log.push(x);o[0]=9;return x===9}); return [r,log]; });
show("mutateLower", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.findLastIndex.call(o,(x,i)=>{log.push(x);o[0]=9;return i===2}); return [r,log]; });
show("mutateLength", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.findLastIndex.call(o,(x,i)=>{log.push(x);o.length=1;return x===1}); return [r,log]; });
show("addLower", () => { let o={2:3,length:3}; let log=[]; let r=Array.prototype.findLastIndex.call(o,(x,i)=>{log.push(x);o[1]=9;return x===9}); return [r,log]; });
show("receiverArg", () => { let o={0:1,length:1}; let seen; Array.prototype.findLast.call(o,function(x,i,a){seen=(a===o)}); return seen; });
show("direct", () => [[1,2,3].findLast(x=>x>1),[1,2,3].findLastIndex(x=>x>1)]);
show("directHole", () => { let log=[]; let r=[,1].findLastIndex(x=>{log.push(x);return true}); return [r,log]; });
show("directThis", () => [[1].findLast(function(){return this.v===3},{v:3}),[1].findLastIndex(function(){return this.v===3},{v:3})]);
show("directFind", () => [[1,2,3].find(x=>x>1),[1,2,3].findIndex(x=>x>1)]);
show("directSome", () => [[1,2,3].some(x=>x===2), [1,2,3].some(x=>x===9)]);
show("directEvery", () => [[1,2,3].every(x=>x>0), [1,2,3].every(x=>x<3)]);
show("directForEach", () => { let s=0; [1,2,3].forEach(x=>{s+=x}); return s; });
show("directTyped", () => [new Int32Array([1,2,3]).findLast(x=>x===2),new Int32Array([1,2,3]).findLastIndex(x=>x===2)]);
show("override", () => { Array.prototype.findLast=function(cb){return "customFindLast"}; Array.prototype.findLastIndex=function(cb){return "customLastIndex"}; let d=[1].findLast(()=>false); let di=[1].findLastIndex(()=>false); let c=Array.prototype.findLast.call({0:1,length:1},()=>false); let ci=Array.prototype.findLastIndex.call({0:1,length:1},()=>false); delete Array.prototype.findLast; delete Array.prototype.findLastIndex; return [d,di,c,ci]; });
show("shadowBinding", () => { function f(Array){return [Array.prototype.findLast.call({0:1,length:1},()=>true),Array.prototype.findLastIndex.call({0:1,length:1},()=>true)];} return f({prototype:{findLast:function(){return "fakeFindLast"},findLastIndex:function(){return "fakeLastIndex"}}}); });
"#;

const EXPECTED: &str = r#"findLast:1
findLastMissing:undefined
findLastHole:[null,[null]]
findLastHoleLater:[null,[1,null]]
findLastIndex:2
findLastIndexMissing:-1
findLastIndexHole:[1,[null]]
findLastIndexLaterHole:[1,[1,null]]
descendingOrder:[-1,[[4,3],[3,2],[2,1],[1,0]]]
inherited:[5,[5]]
thisArg:[1,0]
order:[-1,["length","lv","g1","cb2","g0","cb1"]]
shortCircuit:[3,[[3,2]]]
empty:[null,-1]
lengthValues:[1,-1,-1]
lengthThrows:"RangeError:l"
getterThrows:"RangeError:g"
callbackThrows:"RangeError:c"
notCallable:["TypeError:Array.prototype.findLast callback must be a function","TypeError:Array.prototype.findLastIndex callback must be a function"]
notCallableOrder:["length","TypeError"]
apply:[2,1]
applyThis:1
applyEmpty:"TypeError:Array.prototype.findLast callback must be a function"
string:["b",1]
typed:[2,1]
proxy:[0,["get:length","get:1","get:0"]]
mutateValue:[9,[1,2,9]]
mutateLower:[2,[3]]
mutateLength:[0,[3,2,1]]
addLower:[1,[3,9]]
receiverArg:true
direct:[3,2]
directHole:[1,[1]]
directThis:[1,0]
directFind:[2,1]
directSome:[true,false]
directEvery:[true,false]
directForEach:6
directTyped:[2,1]
override:["customFindLast","customLastIndex","customFindLast","customLastIndex"]
shadowBinding:["fakeFindLast","fakeLastIndex"]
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
fn find_last_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed findLast", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_find_last_call_corpus_matches_native() {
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
    function (x, k, a, log, self) { log.push([x, k, a === self, this.marker]); return false; },
    function (x, k, a, log) { log.push(x); return x === 2; },
    function (x, k, a, log) { log.push(x); a[0] = 9; return x === 9; },
    function (x, k, a, log) { log.push(x); a.length = 1; return x === 1; },
    function (x, k, a, log) { if (k === 1) throw new RangeError("stop"); log.push(x); return false; },
];
const thisArg = { marker: 7 };
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < callbacks.length; j++) {
        show("last-r" + i + "c" + j, function () {
            let log = [];
            try {
                let result = Array.prototype.findLast.call(
                    receivers[i],
                    function (x, k, a) { return callbacks[j](x, k, a, log, receivers[i]); },
                    thisArg,
                );
                return [result, log];
            } catch (e) {
                return [e.name, e.message, log];
            }
        });
        show("lastIndex-r" + i + "c" + j, function () {
            let log = [];
            try {
                let result = Array.prototype.findLastIndex.call(
                    receivers[i],
                    function (x, k, a) { return callbacks[j](x, k, a, log, receivers[i]); },
                    thisArg,
                );
                return [result, log];
            } catch (e) {
                return [e.name, e.message, log];
            }
        });
    }
}
show("descending", function () {
    let log = [];
    let result = Array.prototype.findLastIndex.call({ 0: 1, 1: 2, 2: 3, length: 3 }, function (x, k) {
        log.push([x, k]);
        return false;
    });
    return [result, log];
});
show("length-order", function () {
    let log = [];
    let o = { get length() { log.push("length"); return { valueOf() { log.push("lv"); return 2; } }; },
               get 0() { log.push("g0"); return 1; },
               get 1() { log.push("g1"); return 2; } };
    return [Array.prototype.findLastIndex.call(o, function (x) { log.push("cb" + x); return x === 0; }), log];
});
show("proxy", function () {
    let log = [];
    let t = { 0: 1, 1: 2, length: 2 };
    let p = new Proxy(t, {
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.findLastIndex.call(p, function (x) { return x === 1; }), log];
});
show("not-callable", function () {
    let log = [];
    let o = { get length() { log.push("length"); return 0; } };
    try { Array.prototype.findLast.call(o, 5); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    let log = [];
    let result = Array.prototype.findLastIndex.apply({ 0: 1, 1: 2, length: 2 }, [
        function (x) { log.push(x); return x === 2; },
        { marker: 7 },
    ]);
    return [result, log];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("findLast call corpus", &expected, &actual);
}
