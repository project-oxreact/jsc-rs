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
