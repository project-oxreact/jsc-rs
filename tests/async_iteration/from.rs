// SPDX-License-Identifier: BSD-3-Clause
use super::{check, native, pinned, run};

const SOURCES:&[(&str,&str)]=&[
    (
        "let f=Array.fromAsync,d=Object.getOwnPropertyDescriptor(Array,'fromAsync');
print(Object.getOwnPropertyNames(Array).join());print(f.name,f.length,d.writable,d.enumerable,d.configurable,Object.getPrototypeOf(f)===Function.prototype);
try{new f([])}catch(e){print(e.name)}
async function go(){
let src={get length(){print('length');return {valueOf(){print('size');return 3.8}}},get 0(){print('zero');return Promise.resolve(2)},get 2(){return 7}};
let values=await f(src,async function(v,i){gc();print('map',this.x,v,i);await 1;if(!i)src[1]=5;return v+i},{x:42});
print(values.join(),values.length);
print((await f('a😀')).join('/'),(await f(new Uint8Array([3,4]))).join());
print((await f([Promise.resolve(1),{then(ok){ok(2)}}])).join());
let a=await f({length:2});print(a.length,0 in a,1 in a)
}go().catch(e=>print('err',e.name,e.message));print('start')",
        "from,fromAsync,isArray,of,length,name,prototype\nfromAsync 1 true false true true\nTypeError\nlength\nsize\nzero\nstart\nmap 42 2 0\nmap 42 5 1\nmap 42 7 2\n2,6,9 3\na/😀 3,4\n1,2\n2 true true",
    ),
    (
        "let promise=Promise.resolve(19),asyncSource={
get [Symbol.iterator](){throw 'wrong protocol'},
get [Symbol.asyncIterator](){print('get');return function(){let n=0;return {get next(){print('next');return function(){gc();return {then(ok){ok({value:promise,done:n++})}}}}}}}};
async function go(){let v=await Array.fromAsync(asyncSource);print(v[0]===promise);
v=await Array.fromAsync(asyncSource,function(x,k){'use strict';print(x===promise,k,this===undefined);return x});print(v[0]);
let s={get [Symbol.asyncIterator](){print('async');return null},get [Symbol.iterator](){print('sync');return function*(){yield promise}}};
print((await Array.fromAsync(s))[0])}
go().catch(e=>print('err',e.name,e.message))",
        "get\nnext\ntrue\nget\nnext\ntrue 0 true\n19\nasync\nsync\n19",
    ),
    (
        "let log=[];function C(size){log.push('construct'+arguments.length);this.size=size}
Object.defineProperty(C.prototype,'0',{set(v){throw 'setter'}});
Object.defineProperty(C.prototype,'length',{set(n){log.push('length'+n)}});
let it={[Symbol.iterator](){log.push('open');let k=0;return {get next(){log.push('next');return ()=>({value:++k,done:k>2})}}}};
async function go(){let a=await Array.fromAsync.call(C,it,v=>v+2);
let d=Object.getOwnPropertyDescriptor(a,'0');print(a instanceof C,a[0],a[1],d.writable,d.enumerable,d.configurable,log.join());
log=[];let b=await Array.fromAsync.call(C,{length:1,0:8});print(b.size,b[0],log.join());
class D extends Array{}let c=await D.fromAsync([1,2]);print(c instanceof D,c.length,c.join())}
go().catch(e=>print('err',e))",
        "true 3 4 true true true open,next,construct0,length2\n1 8 construct1,length1\ntrue 2 1,2",
    ),
    (
        "let src={get [Symbol.asyncIterator](){throw 'read'}};
let f=Array.fromAsync;let p=f(src,null);print(p instanceof Promise);p.catch(e=>print(e.name));
async function go(){for(let x of [src,null,undefined,{[Symbol.asyncIterator]:42},{[Symbol.iterator]:false},{[Symbol.asyncIterator](){return 1}}]){
try{await f(x)}catch(e){print(e.name||e)}}}
go();print('sync')",
        "true\nsync\nTypeError\nread\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
    (
        "let g=createGlobalObject(),f=g.Array.fromAsync;
let p=f([Promise.resolve(1)]);print(p instanceof g.Promise,p instanceof Promise,f!==Array.fromAsync);
async function go(){let a=await p;print(a instanceof g.Array,a instanceof Array,a[0]);
let b=await Array.fromAsync.call(g.Array,[2]);print(b instanceof g.Array,b instanceof Array);
let c=await f.call(Array,{length:1,0:3});print(c instanceof Array,c instanceof g.Array);
try{await f(null)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
try{await f([1],()=>{throw new TypeError()})}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}}
go().catch(e=>print('error',e))",
        "true false true\ntrue false 1\ntrue false\ntrue false\ntrue false\nfalse true",
    ),
    (
        "for(let C of [Symbol,BigInt])Array.fromAsync.call(C,[]).catch(e=>print(e.name));
Array.fromAsync({[Symbol.iterator](){return 1}}).catch(e=>print(e.message))",
        "TypeError\nTypeError\nOnly objects can be wrapped by async-from-sync wrapper",
    ),
];

#[test]
fn sources() {
    check(SOURCES, false);
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_sources() {
    check(SOURCES, true);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC, WEBKIT_SOURCE and WEBKIT_RELEASE"]
fn pinned_array_from_async() {
    for suffix in ["basic", "map", "map-this", "map-promise", "construct-order"] {
        let source = pinned(&format!("array-from-async-{suffix}"));
        // Replace the shell-specific $vm.abort harness with an explicit
        // fulfillment check, so a pending job also fails the comparison.
        let (body, harness) = source.rsplit_once("test().catch(").unwrap();
        assert!(harness.contains("$vm.abort"));
        let mut body = body.to_string();
        if suffix == "construct-order" {
            assert!(body.contains("i < 1e4") && body.contains("i < 100"));
            body = body.replace("i < 1e4", "i < 8").replace("i < 100", "i < 4");
        }
        body.push_str("\nlet outcome='pending';test().then(()=>outcome='ok',e=>outcome=String(e));drainMicrotasks();print(outcome)");
        assert_eq!(native(&body), "ok", "native {suffix}");
        assert_eq!(run(&body), "ok", "{suffix}");
    }
}

const COMPLETION: &[(&str, &str)] = &[
    (
        "Promise.resolve([1,2]).then(Array.fromAsync).then(a=>print(a.join()))",
        "1,2",
    ),
    (
        "let reads=0;function C(){return new Proxy({}, {get(t,k,r){print(k,++reads);gc();return function(done){print(this===out);done(91)}}})}
let out;function D(){return out=new C()}
Array.fromAsync.call(D,[]).then(v=>print(v,reads));print('sync')",
        "sync\nthen 1\ntrue\n91 1",
    ),
    (
        "let n=0,closes=0,src={[Symbol.asyncIterator](){return this},
next(){return {done:n++>0,value:1}},get return(){print('get');return function(){print('close',this===src,arguments.length,++closes);return Promise.reject(42)}}};
async function run(){
function C(){return Object.freeze({})}
try{await Array.fromAsync.call(C,src)}catch(e){print(e.name,closes)}
n=0;try{await Array.fromAsync(src,()=>Promise.reject('mapping'))}catch(e){print(e,closes)}
}
run()",
        "get\nclose true 0 1\nTypeError 1\nget\nclose true 0 2\nmapping 2",
    ),
    (
        "async function go(){
let it={[Symbol.iterator](){return this},next(){return {value:Promise.reject('original')}},return(){print('close');throw 'cleanup'}};
try{await Array.fromAsync(it)}catch(e){print(e)}
for(let next of [()=>Promise.reject(1),()=>({get done(){throw 2}}),()=>({get value(){throw 3}})])
try{await Array.fromAsync({[Symbol.asyncIterator](){return this},next,get return(){print('bad')}})}catch(e){print(e)}
let src={get 0(){throw 4},length:1,get return(){print('bad')}};try{await Array.fromAsync(src)}catch(e){print(e)}
}
go()",
        "close\noriginal\n1\n2\n3\n4",
    ),
    (
        "function C(){return new Proxy({}, {defineProperty(t,k,d){gc();print('define',k,d.value,d.enumerable,d.writable,d.configurable);Object.defineProperty(t,k,d);return true},set(t,k,v){print('set',k,v);t[k]=v;return true}})}
Array.fromAsync.call(C,[11]).then(v=>print(v[0]),e=>print(e.name,e.message))",
        "define 0 11 true true true\nset length 1\n11",
    ),
    (
        "function C(){return new Proxy({}, {defineProperty(){throw 3}})}
async function* it(){try{yield 1;yield 2}finally{gc();await 1;print('closed')}}
async function run(){try{await Array.fromAsync.call(C,it())}catch(e){print(e)}
try{await Array.fromAsync.call(Uint8Array,it())}catch(e){print(e.name)}
let storage;
function D(n){return storage=new Uint8Array(n)}
try{await Array.fromAsync.call(D,{length:1,0:{valueOf(){print('convert');return 258}}})}catch(e){print(e.name,storage[0])}}
run()",
        "closed\n3\nclosed\nTypeError\nconvert\nTypeError 2",
    ),
    (
        "let resolve,gate=new Promise(ok=>resolve=ok),n=0;
let src={[Symbol.asyncIterator](){return this},next(){return {value:1,done:n++>0}},
return(){print('close');return gate}};
Array.fromAsync(src,()=>{throw 5}).catch(e=>print('caught',e));
drainMicrotasks();gc();print('release');resolve({});drainMicrotasks();
function C(){return {then(resolve){gc();print('adopt',this[0],this.length);resolve(77)}}}
Array.fromAsync.call(C,[4]).then(v=>print(v))",
        "close\nrelease\ncaught 5\nadopt 4 1\n77",
    ),
    (
        "let g=createGlobalObject(),release,gate=new Promise(r=>release=r),out;
class Dest extends g.Array {constructor(){super();out=this}}
let p=g.Array.fromAsync.call(Dest,[{x:3}, {x:5}],async (v,i)=>{gc();if(i===1)await gate;return v});
drainMicrotasks();gc();print(p instanceof g.Promise,out.length,out[0].x);
release();p.then(a=>print(a===out,a instanceof Dest,a instanceof g.Array,a.length,a[1].x))",
        "true 1 3\ntrue true true 2 5",
    ),
];

#[test]
fn abrupt_completion_and_adoption() {
    check(COMPLETION, false);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_abrupt_completion_and_adoption() {
    check(COMPLETION, true);
}

#[test]
fn suspended_collection_shares_limits() {
    use jsc_rs::interpreter::Error;
    let source = "Array.fromAsync({length:32},async (_,i)=>{await 0;print(i);return i});42";
    let code = super::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let run = |budget| {
        let mut calls = 0;
        let result = code.execute_value_with_output(budget, |_| calls += 1);
        (calls, result)
    };
    let (count, err) = run(600);
    assert!((1..32).contains(&count), "{count}");
    let Err(Error::BudgetExceeded(at)) = err else {
        panic!("{err:?}")
    };
    let (again, err) = run(600);
    assert_eq!(count, again);
    assert!(matches!(err,Err(Error::BudgetExceeded(offset)) if offset==at));
    let (count, result) = run(30_000);
    assert_eq!((count, result.unwrap().to_number()), (32, 42.0));
    let oversized = super::compile(
        &"Array.fromAsync({length:1048577})"
            .encode_utf16()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(matches!(
        oversized.execute_value(500),
        Err(Error::StringLimit)
    ));
}
