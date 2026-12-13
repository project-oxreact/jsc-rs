// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{self, compile};
use std::{env, path::PathBuf, process::Command};

fn native(source: &str) -> String {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(native)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

fn check(cases: &[(&str, &str)], live: bool) {
    for &(source, expected) in cases {
        if live {
            assert_eq!(native(source), expected, "{source}");
        }
        assert_eq!(output(source), expected, "{source}");
    }
}
const CALLS: &[(&str, &str)] = &[
    (
        "print([3,1,2].sort(function(x,y){return x-y}.bind(null)).join());let f=function(x){return x}.bind(null); print(new BigInt64Array([1n]).map(f)+'');let g=function(x){return x>1n}.bind(null);print(new BigInt64Array([1n,2n]).findIndex(g))",
        "1,2,3\n1\n1",
    ),
    (
        "function f(a,b,c){'use strict';print(this.x,a,b,c,arguments.length)}let g=f.bind({x:7},1);let h=g.bind({x:9},2);print(typeof h,g.name,g.length,h.name,h.length,h instanceof Function);h(3);h.call(null,4);h.apply({},[5]);Reflect.apply(h,{},[6])",
        "function bound f 2 bound bound f 1 true\n7 1 2 3 3\n7 1 2 4 3\n7 1 2 5 3\n7 1 2 6 3",
    ),
    (
        "let b=Function.prototype.bind;function f(a,b=2,c){}let h=b.call(f,4);print(b.name,b.length,h.name,h.length,Object.getOwnPropertyNames(h).join());for(let k of ['length','name']){let d=Object.getOwnPropertyDescriptor(h,k);print(d.writable,d.enumerable,d.configurable)}print(h.prototype===undefined);try{b.call(2)}catch(e){print(e instanceof TypeError)}",
        "bind 1 bound f 1 length,name\nfalse false true\nfalse false true\ntrue\ntrue",
    ),
    (
        "function make(){let a={x:4};let f=function(b,c){gc();return this.x+b.x+c+a.x};let g=f.bind(a,a);a.self=g;return g}let h=make();fullGC();print(h(5));let obj={f(a){return this.x+a}};let m=obj.f.bind({x:3});print(m(2));print([2,3].map(function(n,v){return n+v}.bind(null,4)).join())",
        "17\n5\n6,7",
    ),
    (
        "let f=(a,b)=>a+b;let g=f.bind(null,1);print(g.name,g.length,g(2));let b=Function.prototype.bind;let h=b.apply(f,[null,3]);print(h(4));for(let k of ['caller','arguments'])try{print(g[k])}catch(e){print(e instanceof TypeError)}",
        "bound f 1 3\n7\ntrue\ntrue",
    ),
    (
        "function f(){}Object.defineProperty(f,'length',{get(){print('length');return 3.9}});Object.defineProperty(f,'name',{get(){print('name');gc();return 'custom'}});let b=f.bind(null,1);print(b.length,b.name);let g=()=>1;Object.defineProperty(g,'length',{value:Infinity});Object.defineProperty(g,'name',{value:3});let h=g.bind(null,1);print(h.length,h.name==='bound ')",
        "length\nname\n2 bound custom\nInfinity true",
    ),
];
#[test]
fn calls() {
    check(CALLS, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_calls() {
    check(CALLS, true)
}
const CONSTRUCT: &[(&str, &str)] = &[
    (
        "function F(a,b){this.n=a+b;this.t=new.target}let o={};let B=F.bind(o,3).bind(null);let x=new B(5);print(x.n,x.t===F,o.n,x instanceof B,x instanceof F);function G(){}let y=Reflect.construct(B,[7],G);print(y.n,y.t===G,y instanceof G,y instanceof B);let z=Reflect.construct(F,[1,2],B);print(z.t===B,Object.getPrototypeOf(z)===Object.prototype)",
        "8 true undefined true true\n10 true true false\ntrue true",
    ),
    (
        "class A{constructor(x){this.x=x;this.t=new.target}}let B=A.bind({},9);print(new B().x);try{B()}catch(e){print(e instanceof TypeError)};let f=(()=>{}).bind({});try{new f()}catch(e){print(e instanceof TypeError)}try{Reflect.construct(f,[])}catch(e){print(e instanceof TypeError)}",
        "9\ntrue\ntrue\ntrue",
    ),
    (
        "let proto={};let f=()=>{};Object.defineProperty(f,'prototype',{get(){print('proto');return proto}});let b=f.bind(null).bind(null);print(1 instanceof b,Function.prototype[Symbol.hasInstance].call(b,1));print(Object.create(proto) instanceof b,{} instanceof b);Object.defineProperty(f,Symbol.hasInstance,{value(v){return this===f&&v===1}});print(1 instanceof b,2 instanceof b);Object.defineProperty(b,Symbol.hasInstance,{value(){return true}});print(2 instanceof b,Function.prototype[Symbol.hasInstance].call(b,2))",
        "false false\nproto\nproto\ntrue false\ntrue false\ntrue false",
    ),
    (
        "function f(){}let g=f.bind(null);let h=g.bind(null);Object.defineProperty(g,Symbol.hasInstance,{get(){print('lookup')}});print({} instanceof h);let B=Array.bind(null,1);print(new B(2).join());let M=Map.bind(null,[[1,2]]);print(new M().get(1))",
        "lookup\nfalse\n1,2\n2",
    ),
];
#[test]
fn construction() {
    check(CONSTRUCT, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_construction() {
    check(CONSTRUCT, true)
}
const INDIRECT: &[(&str, &str)] = &[
    (
        "let k=Symbol('key');let a={[k](x){return x}};let b=a[k].bind(null);print(b.name,b.length,b(6))",
        "bound  1 6",
    ),
    (
        "function F(){}Object.defineProperty(F,'length',{value:4});Object.defineProperty(F,'name',{value:'x'});let p=new Proxy(F,{getOwnPropertyDescriptor(t,k){print('own',k);return Reflect.getOwnPropertyDescriptor(t,k)},get(t,k){print('get',k);return t[k]},getPrototypeOf(t){print('proto');return Object.getPrototypeOf(t)}});let b=p.bind(null,1);print(b.name,b.length)",
        "get bind\nown length\nget length\nget name\nproto\nbound x 3",
    ),
    (
        "let a=Proxy.revocable(function(){return 1},{});let b=a.proxy.bind(null);a.revoke();try{b()}catch(e){print(e instanceof TypeError)}",
        "true",
    ),
    (
        "let o={};function get(a){gc();return this.x+a}function set(a,b){print(this.x,a,b,arguments.length)}let g=get.bind({x:3},2),s=set.bind({x:7},9);Object.defineProperty(o,'x',{get:g,set:s});print(o.x,Object.getOwnPropertyDescriptor(o,'x').get===g);o.x=4;print(Reflect.set(o,'x',5));",
        "5 true\n7 9 4 2\n7 9 5 2\ntrue",
    ),
    (
        "let o={m(a,b){return this.x+a+b}};let b=o.m.bind({x:4},3);print(b.name,b.length,b(2));try{new b()}catch(e){print(e instanceof TypeError)};function* g(a,b){yield this.x+a+b}let h=g.bind({x:4},3);print(h(2).next().value,h.name,h.length);",
        "bound m 1 9\ntrue\n9 bound g 1",
    ),
    (
        "function f(a,b){return this.x+a+b}let b=f.bind({x:7},3);let p=new Proxy(b,{});print(p(2));let q=new Proxy(b,{apply(t,r,a){return t(a[0])+1}});print(q(4));let t=new Proxy(f,{apply(t,r,a){print(r.x,a.join());return 3}});print(t.bind({x:5},2)(9))",
        "12\n15\n5 2,9\n3",
    ),
    (
        "function F(a,b){this.v=a+b;this.t=new.target}let B=F.bind(null,1);let p=new Proxy(B,{});let x=new p(4);print(x.v,x.t===p);let t=new Proxy(F,{construct(t,args,n){print(args.join(),n===t,n===q);return {}}});let q=t.bind(null,3);new q(5)",
        "5 true\n3,5 false false",
    ),
    (
        "async function f(a,b){await 0;return this.x+a+b}let h=f.bind({x:2},3);h(4).then(print);function k(a,x){gc();print(this.n,a,x);return x+1}Promise.resolve(6).then(k.bind({n:9},5)).then(print);print('sync')",
        "sync\n9 5 6\n9\n7",
    ),
    (
        "function f(x){throw x}Promise.resolve(1).then(f.bind(null,4)).catch(print);let a=Iterator.from([1,2]).map(function(a,x){return a+x}.bind(null,4));print(a.toArray().join())",
        "5,6\n4",
    ),
];
#[test]
fn indirect_calls() {
    check(INDIRECT, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_indirect() {
    check(INDIRECT, true)
}
