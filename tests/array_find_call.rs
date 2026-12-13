// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.find` and `findIndex` over arrays, strings, typed arrays
//! and array-like receivers, including their explicit `.call`/`.apply` forms.
//!
//! The fixed script pins the conversion order: the receiver is boxed, `length`
//! is read and converted, the callback is checked for callability, and then the
//! shared indexed loop reads every index and calls back with
//! `(element, index, receiver)`. Unlike the predicate methods, `find` and
//! `findIndex` read holes as `undefined`; inherited values, accessors and
//! proxies stay visible, `thisArg` is honored, and the first truthy result
//! stops the loop. Direct array, typed view and collection iteration keep
//! their existing lowering. The ignored test compares a bounded generated
//! corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_find_call -- --ignored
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
show("find", () => Array.prototype.find.call({0:1,1:2,2:3,length:3}, x=>x===2));
show("findMissing", () => Array.prototype.find.call({0:1,length:2}, x=>x===9));
show("findHole", () => { let log=[]; let r=Array.prototype.find.call({length:2},x=>{log.push(x);return true}); return [r,log]; });
show("findHoleLater", () => { let log=[]; let r=Array.prototype.find.call({0:1,length:3},x=>{log.push(x);return x===undefined}); return [r,log]; });
show("findIndex", () => Array.prototype.findIndex.call({0:1,1:2,2:3,length:3}, x=>x===2));
show("findIndexMissing", () => Array.prototype.findIndex.call({0:1,length:2}, x=>x===9));
show("findIndexHole", () => { let log=[]; let r=Array.prototype.findIndex.call({length:2},x=>{log.push(x);return true}); return [r,log]; });
show("findIndexLaterHole", () => { let log=[]; let r=Array.prototype.findIndex.call({0:1,length:3},x=>{log.push(x);return x===undefined}); return [r,log]; });
show("inherited", () => { let p={1:5}; let o={__proto__:p,length:2,0:1}; let log=[]; let r=Array.prototype.find.call(o,x=>{log.push(x);return x===5}); return [r,log]; });
show("thisArg", () => [Array.prototype.find.call({0:1,length:1},function(x,i,a){return this.v===7&&x===1&&i===0&&a[0]===1},{v:7}),Array.prototype.findIndex.call({0:1,length:1},function(x){return this.v===7},{v:7})]);
show("order", () => { let log=[]; let o={get length(){log.push("length");return {valueOf(){log.push("lv");return 2}}},get 0(){log.push("g0");return 1},get 1(){log.push("g1");return 2}}; let r=Array.prototype.findIndex.call(o,x=>{log.push("cb"+x);return x===0}); return [r,log]; });
show("shortCircuit", () => { let log=[]; let r=Array.prototype.find.call({0:1,1:2,2:3,length:3},(x,i)=>{log.push([x,i]);return x===1}); return [r,log]; });
show("empty", () => [Array.prototype.find.call({length:0},()=>true),Array.prototype.findIndex.call({length:0},()=>true)]);
show("lengthValues", () => [Array.prototype.find.call({0:1,length:"1"},x=>x===1),Array.prototype.findIndex.call({0:1,length:-1},x=>x===1),Array.prototype.findIndex.call({0:1,length:NaN},x=>x===1)]);
show("lengthThrows", () => { try{Array.prototype.find.call({get length(){throw new RangeError("l")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("getterThrows", () => { try{Array.prototype.find.call({length:2,get 1(){throw new RangeError("g")}},()=>true)}catch(e){return e.name+":"+e.message} });
show("callbackThrows", () => { try{Array.prototype.findIndex.call({0:1,length:1},()=>{throw new RangeError("c")})}catch(e){return e.name+":"+e.message} });
show("notCallable", () => [(()=>{try{Array.prototype.find.call({length:1},5)}catch(e){return e.name+":"+e.message}})(),(()=>{try{Array.prototype.findIndex.call({length:1},5)}catch(e){return e.name+":"+e.message}})()]);
show("notCallableOrder", () => { let log=[]; let o={get length(){log.push("length");return 1}}; try{Array.prototype.find.call(o,5)}catch(e){log.push(e.name)} return log; });
show("apply", () => [Array.prototype.find.apply({0:1,1:2,length:2},[x=>x===2]),Array.prototype.findIndex.apply({0:1,1:2,length:2},[x=>x===2])]);
show("applyThis", () => Array.prototype.find.apply({0:1,length:1},[function(){return this.v===3},{v:3}]));
show("applyEmpty", () => { try{Array.prototype.find.apply({length:1},[])}catch(e){return e.name+":"+e.message} });
show("string", () => [Array.prototype.find.call("abc",x=>x==="b"),Array.prototype.findIndex.call("abc",x=>x==="b")]);
show("typed", () => [Array.prototype.find.call(new Int32Array([1,2,3]),x=>x===2),Array.prototype.findIndex.call(new Int32Array([1,2,3]),x=>x===2)]);
show("proxy", () => { let log=[]; let t={0:1,1:2,length:2}; let p=new Proxy(t,{get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.findIndex.call(p,x=>x===2); return [r,log]; });
show("mutateValue", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.find.call(o,(x,i)=>{log.push(x);o[1]=9;return x===9}); return [r,log]; });
show("mutateLength", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.findIndex.call(o,(x,i)=>{log.push(x);o.length=1;return x===2}); return [r,log]; });
show("addIndex", () => { let o={0:1,length:1}; let log=[]; let r=Array.prototype.findIndex.call(o,(x,i)=>{log.push(x);o[1]=2;o.length=2;return x===2}); return [r,log]; });
show("receiverArg", () => { let o={0:1,length:1}; let seen; Array.prototype.find.call(o,function(x,i,a){seen=(a===o)}); return seen; });
show("direct", () => [[1,2,3].find(x=>x>1),[1,2,3].findIndex(x=>x>1)]);
show("directHole", () => { let log=[]; let r=[,1].findIndex(x=>{log.push(x);return true}); return [r,log]; });
show("directThis", () => [[1].find(function(){return this.v===3},{v:3}),[1].findIndex(function(){return this.v===3},{v:3})]);
show("directSome", () => [[1,2,3].some(x=>x===2), [1,2,3].some(x=>x===9)]);
show("directEvery", () => [[1,2,3].every(x=>x>0), [1,2,3].every(x=>x<3)]);
show("directForEach", () => { let s=0; [1,2,3].forEach(x=>{s+=x}); return s; });
show("directTyped", () => [new Int32Array([1,2,3]).find(x=>x===2),new Int32Array([1,2,3]).findIndex(x=>x===2)]);
show("override", () => { Array.prototype.find=function(cb){return "customFind"}; Array.prototype.findIndex=function(cb){return "customIndex"}; let d=[1].find(()=>false); let di=[1].findIndex(()=>false); let c=Array.prototype.find.call({0:1,length:1},()=>false); let ci=Array.prototype.findIndex.call({0:1,length:1},()=>false); delete Array.prototype.find; delete Array.prototype.findIndex; return [d,di,c,ci]; });
show("shadowBinding", () => { function f(Array){return [Array.prototype.find.call({0:1,length:1},()=>true),Array.prototype.findIndex.call({0:1,length:1},()=>true)];} return f({prototype:{find:function(){return "fakeFind"},findIndex:function(){return "fakeIndex"}}}); });
"#;

const EXPECTED: &str = r#"find:2
findMissing:undefined
findHole:[null,[null]]
findHoleLater:[null,[1,null]]
findIndex:1
findIndexMissing:-1
findIndexHole:[0,[null]]
findIndexLaterHole:[1,[1,null]]
inherited:[5,[1,5]]
thisArg:[1,0]
order:[-1,["length","lv","g0","cb1","g1","cb2"]]
shortCircuit:[1,[[1,0]]]
empty:[null,-1]
lengthValues:[1,-1,-1]
lengthThrows:"RangeError:l"
getterThrows:undefined
callbackThrows:"RangeError:c"
notCallable:["TypeError:Array.prototype.find callback must be a function","TypeError:Array.prototype.findIndex callback must be a function"]
notCallableOrder:["length","TypeError"]
apply:[2,1]
applyThis:1
applyEmpty:"TypeError:Array.prototype.find callback must be a function"
string:["b",1]
typed:[2,1]
proxy:[1,["get:length","get:0","get:1"]]
mutateValue:[9,[1,9]]
mutateLength:[1,[1,2]]
addIndex:[-1,[1]]
receiverArg:true
direct:[2,1]
directHole:[0,[null]]
directThis:[1,0]
directSome:[true,false]
directEvery:[true,false]
directForEach:6
directTyped:[2,1]
override:["customFind","customIndex","customFind","customIndex"]
shadowBinding:["fakeFind","fakeIndex"]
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
fn find_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed find", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_find_call_corpus_matches_native() {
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
    function (x, k, a, log) { log.push(x); a[1] = 9; return x === 9; },
    function (x, k, a, log) { log.push(x); a.length = 1; return x === 2; },
];
const thisArg = { marker: 7 };
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < callbacks.length; j++) {
        show("find-r" + i + "c" + j, function () {
            let log = [];
            let result = Array.prototype.find.call(
                receivers[i],
                function (x, k, a) { return callbacks[j](x, k, a, log, receivers[i]); },
                thisArg,
            );
            return [result, log];
        });
        show("index-r" + i + "c" + j, function () {
            let log = [];
            let result = Array.prototype.findIndex.call(
                receivers[i],
                function (x, k, a) { return callbacks[j](x, k, a, log, receivers[i]); },
                thisArg,
            );
            return [result, log];
        });
    }
}
show("length-order", function () {
    let log = [];
    let o = { get length() { log.push("length"); return { valueOf() { log.push("lv"); return 2; } }; },
               get 0() { log.push("g0"); return 1; },
               get 1() { log.push("g1"); return 2; } };
    return [Array.prototype.findIndex.call(o, function (x) { log.push("cb" + x); return x === 0; }), log];
});
show("hole-order", function () {
    let log = [];
    let result = Array.prototype.findIndex.call({ length: 3, 1: "one" }, function (x, k) {
        log.push([x, k]);
        return x === undefined;
    });
    return [result, log];
});
show("proxy", function () {
    let log = [];
    let t = { 0: 1, 1: 2, length: 2 };
    let p = new Proxy(t, {
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.findIndex.call(p, function (x) { return x === 2; }), log];
});
show("not-callable", function () {
    let log = [];
    let o = { get length() { log.push("length"); return 0; } };
    try { Array.prototype.find.call(o, 5); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    let log = [];
    let result = Array.prototype.findIndex.apply({ 0: 1, 1: 2, length: 2 }, [
        function (x) { log.push(x); return x === 2; },
        { marker: 7 },
    ]);
    return [result, log];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("find call corpus", &expected, &actual);
}
