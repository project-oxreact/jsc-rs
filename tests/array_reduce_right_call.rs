// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.reduceRight` over arrays, strings, typed arrays and
//! array-like receivers, including `.call`/`.apply`.
//!
//! The fixed script pins reverse traversal: the receiver is boxed, `length` is
//! read and converted, the callback is checked for callability, and the shared
//! indexed loop starts at `length - 1` and walks down. A missing initial value
//! takes the last present element as the accumulator; an explicit `undefined`
//! is a real accumulator. Holes are skipped, inherited values and accessors
//! stay visible, live element/length mutations affect later reads, and abrupt
//! completion propagates. Direct array, typed view and collection iteration
//! keep their existing lowering. The ignored test compares a bounded generated
//! corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test array_reduce_right_call -- --ignored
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
show("basic", () => Array.prototype.reduceRight.call({0:"a",1:"b",2:"c",length:3},(a,b)=>a+b));
show("init", () => Array.prototype.reduceRight.call({0:"a",1:"b",length:2},(a,b)=>a+b,"z"));
show("initUndefined", () => Array.prototype.reduceRight.call({0:1,1:2,length:2},(a,b,i)=>a===undefined?["u",b,i]:[a,b,i],undefined));
show("initNull", () => Array.prototype.reduceRight.call({0:1,length:1},(a,b)=>a===null?b:a,null));
show("holes", () => Array.prototype.reduceRight.call({0:1,2:3,length:4},(a,b)=>a+b));
show("leadHole", () => Array.prototype.reduceRight.call({0:5,1:1,length:3},(a,b)=>a+b));
show("onlyHoles", () => { try{Array.prototype.reduceRight.call({length:3},(a,b)=>a+b)}catch(e){return e.name+":"+e.message} });
show("emptyNoInit", () => { try{Array.prototype.reduceRight.call({length:0},(a,b)=>a+b)}catch(e){return e.name+":"+e.message} });
show("emptyInit", () => Array.prototype.reduceRight.call({length:0},(a,b)=>a+b,7));
show("inherited", () => { let p={1:5}; let o={__proto__:p,length:2,0:1}; let log=[]; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b,i]);return a+b}); return [r,log]; });
show("getterOrder", () => { let log=[]; let o={get length(){log.push("length");return {valueOf(){log.push("lv");return 2}}},get 0(){log.push("g0");return 1},get 1(){log.push("g1");return 2}}; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push("cb"+i+":"+a+","+b);return a+b}); return [r,log]; });
show("holesLog", () => { let log=[]; let o={length:4,0:1,2:3}; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b,i]);return a+b}); return [r,log]; });
show("callbackArgs", () => { let o={0:1,1:2,length:2}; let seen=[]; let r=Array.prototype.reduceRight.call(o,function(a,b,i,arr){seen.push([a,b,i,arr===o,this===undefined]);return a+b}); return [r,seen]; });
show("applyMissing", () => Array.prototype.reduceRight.apply({0:1,1:2,length:2},[(a,b)=>a+b]));
show("applyInit", () => Array.prototype.reduceRight.apply({0:1,1:2,length:2},[(a,b)=>a+b,10]));
show("applyUndef", () => Array.prototype.reduceRight.apply({0:1,length:1},[(a,b)=>a===undefined?["u",b]:[a,b],undefined]));
show("applyEmpty", () => { try{Array.prototype.reduceRight.apply({length:1},[])}catch(e){return e.name+":"+e.message} });
show("lengthValues", () => [Array.prototype.reduceRight.call({0:1,length:"1"},(a,b)=>a+b),Array.prototype.reduceRight.call({0:1,length:-1},(a,b)=>a+b,5),Array.prototype.reduceRight.call({0:1,length:NaN},(a,b)=>a+b,5)]);
show("lengthThrows", () => { try{Array.prototype.reduceRight.call({get length(){throw new RangeError("l")}},(a,b)=>a)}catch(e){return e.name+":"+e.message} });
show("getterThrows", () => { try{Array.prototype.reduceRight.call({length:2,1:1,get 0(){throw new RangeError("g")}},(a,b)=>a)}catch(e){return e.name+":"+e.message} });
show("callbackThrows", () => { try{Array.prototype.reduceRight.call({0:1,1:2,length:2},(a,b)=>{throw new RangeError("c")})}catch(e){return e.name+":"+e.message} });
show("notCallable", () => { try{Array.prototype.reduceRight.call({length:1},5)}catch(e){return e.name+":"+e.message} });
show("notCallableOrder", () => { let log=[]; let o={get length(){log.push("length");return 1}}; try{Array.prototype.reduceRight.call(o,5)}catch(e){log.push(e.name)} return log; });
show("string", () => Array.prototype.reduceRight.call("abc",(a,b)=>a+b));
show("typed", () => Array.prototype.reduceRight.call(new Int32Array([1,2,3]),(a,b)=>a-b));
show("proxy", () => { let log=[]; let t={0:1,1:2,length:2}; let p=new Proxy(t,{has(o,k){log.push("has:"+String(k));return Reflect.has(o,k)},get(o,k,r){log.push("get:"+String(k));return Reflect.get(o,k,r)}}); let r=Array.prototype.reduceRight.call(p,(a,b)=>a+b); return [r,log]; });
show("mutateValue", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b]);o[0]=9;return a+b}); return [r,log]; });
show("mutateLength", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b]);o.length=1;return a+b}); return [r,log]; });
show("addLower", () => { let o={2:3,length:3}; let log=[]; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b]);o[1]=4;return a+b}); return [r,log]; });
show("deleteLower", () => { let o={0:1,1:2,2:3,length:3}; let log=[]; let r=Array.prototype.reduceRight.call(o,(a,b,i)=>{log.push([a,b]);delete o[0];return a+b}); return [r,log]; });
show("direct", () => [1,2,3].reduceRight((a,b)=>a-b));
show("directHole", () => { let log=[]; let r=[1,,3].reduceRight((a,b,i)=>{log.push([a,b,i]);return a+b}); return [r,log]; });
show("directTyped", () => new Int32Array([1,2,3]).reduceRight((a,b)=>a-b));
show("directReduce", () => [1,2,3].reduce((a,b)=>a-b));
show("directMap", () => [1,2].map(x=>x*2));
show("directFilter", () => [1,2,3].filter(x=>x%2===1));
show("override", () => { Array.prototype.reduceRight=function(cb){return "custom"}; let d=[1].reduceRight(()=>0); let c=Array.prototype.reduceRight.call({0:1,length:1},()=>0); delete Array.prototype.reduceRight; return [d,c]; });
show("shadowBinding", () => { function f(Array){return Array.prototype.reduceRight.call({0:1,length:1},()=>0);} return f({prototype:{reduceRight:function(){return "fake"}}}); });
"#;

const EXPECTED: &str = r#"basic:"cba"
init:"zba"
initUndefined:[["u",2,1],1,0]
initNull:1
holes:4
leadHole:6
onlyHoles:"TypeError:reduceRight of empty array with no initial value"
emptyNoInit:"TypeError:reduceRight of empty array with no initial value"
emptyInit:7
inherited:[6,[[5,1,0]]]
getterOrder:[3,["length","lv","g1","g0","cb0:2,1"]]
holesLog:[4,[[3,1,0]]]
callbackArgs:[3,[[2,1,0,true,false]]]
applyMissing:3
applyInit:13
applyUndef:["u",1]
applyEmpty:"TypeError:Array.prototype.reduceRight callback must be a function"
lengthValues:[1,5,5]
lengthThrows:"RangeError:l"
getterThrows:"RangeError:g"
callbackThrows:"RangeError:c"
notCallable:"TypeError:Array.prototype.reduceRight callback must be a function"
notCallableOrder:["length","TypeError"]
string:"cba"
typed:0
proxy:[3,["get:length","has:1","get:1","has:0","get:0"]]
mutateValue:[14,[[3,2],[5,9]]]
mutateLength:[6,[[3,2],[5,1]]]
addLower:[3,[]]
deleteLower:[5,[[3,2]]]
direct:0
directHole:[4,[[3,1,0]]]
directTyped:0
directReduce:-4
directMap:[2,4]
directFilter:[1,3]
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
fn reduce_right_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed reduceRight", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_reduce_right_call_corpus_matches_native() {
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
const reducers = [
    function (a, b, i, arr, log) { log.push([a, b, i, arr.length]); return a + b; },
    function (a, b, i, arr, log) { log.push([a, b]); arr[1] = 9; return a === 9 ? b : a + b; },
    function (a, b, i, arr, log) { log.push(a); arr.length = 1; return a + b; },
    function (a, b) { throw new RangeError("stop"); },
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < reducers.length; j++) {
        for (let mode = 0; mode < 3; mode++) {
            show("r" + i + "f" + j + "m" + mode, function () {
                let log = [];
                let callback = function (a, b, k, arr) { return reducers[j](a, b, k, arr, log); };
                try {
                    let result;
                    if (mode === 0)
                        result = Array.prototype.reduceRight.call(receivers[i], callback);
                    else if (mode === 1)
                        result = Array.prototype.reduceRight.call(receivers[i], callback, undefined);
                    else
                        result = Array.prototype.reduceRight.call(receivers[i], callback, 10);
                    return [result, log];
                } catch (e) {
                    return [e.name, e.message, log];
                }
            });
        }
    }
}
show("length-order", function () {
    let log = [];
    let o = { get length() { log.push("length"); return { valueOf() { log.push("lv"); return 2; } }; },
               get 0() { log.push("g0"); return 1; },
               get 1() { log.push("g1"); return 2; } };
    return [Array.prototype.reduceRight.call(o, function (a, b) { log.push("cb" + a + "," + b); return a + b; }), log];
});
show("proxy", function () {
    let log = [];
    let t = { 0: 1, 1: 2, length: 2 };
    let p = new Proxy(t, {
        has(o, k) { log.push("has:" + String(k)); return Reflect.has(o, k); },
        get(o, k, r) { log.push("get:" + String(k)); return Reflect.get(o, k, r); },
    });
    return [Array.prototype.reduceRight.call(p, function (a, b) { return a + b; }), log];
});
show("not-callable", function () {
    let log = [];
    let o = { get length() { log.push("length"); return 0; } };
    try { Array.prototype.reduceRight.call(o, 5); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    let log = [];
    let result = Array.prototype.reduceRight.apply({ 0: 1, 1: 2, length: 2 }, [
        function (a, b) { log.push(a); return a + b; },
        10,
    ]);
    return [result, log];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("reduceRight call corpus", &expected, &actual);
}
