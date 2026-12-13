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
        "function strict(){'use strict';return this}function sloppy(){return this}let f=strict.bind(2);print(f()===2,strict.bind(null)()===null,strict.bind()()===undefined,sloppy.bind(3)() instanceof Number,sloppy.bind(null)()===globalThis);let o={x:4,m(){return (()=>this.x).bind({x:7})}};print(o.m()())",
        "true true true true true\n4",
    ),
    (
        "function f(a,b,c){print(a,b,c)}let saved=f;function read(){return f}f=f.bind(null,1);f=f.bind(null,2);print(saved!==f,read()===f);f(3)",
        "true true\n1 2 3",
    ),
    (
        "function bar(a,i){'use strict';if(i)throw a;return a}boundBar=bar.bind(null,42);function foo(a,i){'use strict';return boundBar(i)+a}boundFoo=foo.bind(null,1);try{boundFoo(1)}catch(e){print(e)}print(boundFoo(0),globalThis.boundBar===boundBar)",
        "42\n43 true",
    ),
    (
        "function f(x,y){return x+y}let b=f.bind(null,2),a=[0];Object.defineProperty(a,'0',{get(){gc();return 5}});print(b.apply(null,a));let h=new Array(1);Object.setPrototypeOf(h,{get 0(){return 7}});print(b.apply(null,h))",
        "7\n9",
    ),
    (
        "function f(a,b,c){print(this.x,a,b,c)}let b=f.bind({x:1},2);let list={get length(){print('length');return 2},get 0(){gc();this[1]=4;return 3},1:7};b.apply(null,list);let apply=Function.prototype.apply.bind(b);apply(null,new Proxy(list,{get(t,k){print(k);return t[k]}}));try{apply(null,{length:2,get 0(){throw 6},get 1(){throw 9}})}catch(e){print(e)}",
        "length\n1 2 3 4\nlength\nlength\n0\n1\n1 2 3 4\n6",
    ),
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
        "let A=Uint8Array.bind(null,2);let a=new A();print(a.length,a instanceof A);let B=ArrayBuffer.bind(null,4);print(new B().byteLength);let C=Number.bind(null,8);function F(){}let x=Reflect.construct(C,[],F);print(x instanceof F,Number.prototype.valueOf.call(x))",
        "2 true\n4\ntrue 8",
    ),
    (
        "function F(){}let b=F.bind(null);let p=new Proxy(b,{get(t,k){print(k===Symbol.hasInstance?'hook':k);return t[k]}});try{print(new F() instanceof p)}catch(e){print(e instanceof TypeError)}b.prototype=F.prototype;print(new F() instanceof p);print(new F() instanceof b);",
        "hook\nprototype\ntrue\nhook\nprototype\ntrue\ntrue",
    ),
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
        "function f(){}let b=f.bind(null);Object.defineProperty(f,Symbol.hasInstance,{value:{}});try{Function.prototype[Symbol.hasInstance].call(b,1)}catch(e){print(String(e))}",
        "TypeError: function [Symbol.hasInstance] is not a function, undefined, or null",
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
        "function f(x){return x}let b=f.bind(null,4);Object.setPrototypeOf(b,null);print(b(),b.caller,b.arguments,typeof b.call);try{b.call()}catch(e){print(e instanceof TypeError)}let c=Function.prototype.bind.call(b,null);print(c(),Object.getPrototypeOf(c)===null,c.name)",
        "4 undefined undefined undefined\ntrue\n4 true bound bound f",
    ),
    (
        "function foo(a,b){}let p=new Proxy(foo,{});let x=p.bind(null,1);print(x.name,x.length);delete foo.length;Reflect.deleteProperty(foo,'name');let y=foo.bind(null);print(y.name==='bound ',y.length,x.name,x.length);",
        "bound foo 1\ntrue 0 bound foo 1",
    ),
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
const NATIVE: &[(&str, &str)] = &[
    (
        "function f(x,y){return x+y}let apply=Function.prototype.apply.bind(f);let a=[1,2];Object.defineProperty(a,0,{get(){a[1]=7;return 3}});print(apply(null,a));",
        "10",
    ),
    (
        "let a=new BigInt64Array(2);a['-0']=1n;a['01']=2n;a[Symbol()]=3n;let keys=Object.keys.bind(null,a);print(keys().join(),typeof keys()[0],Object.keys(new Uint8Array(2)).join())",
        "0,1,01 string 0,1",
    ),
    (
        "let x=3;function f(){let x=4;let eval=globalThis.eval.bind(null);return eval('x')}print(f());Promise.resolve('x+2').then(globalThis.eval.bind(null)).then(print)",
        "3\n5",
    ),
    (
        "let x=7;let c=Function.prototype.call.bind(eval);print(c(null,'x'));let a=Function.prototype.apply.bind(eval);print(a(null,['x+1']))",
        "7\n8",
    ),
    (
        "function f(a,b){return this.n+a+b}let call=f.call.bind(f);let apply=Function.prototype.apply.bind(f);print(call({n:1},2,3),apply({n:4},[5,6]),call.name,apply.length);print(Function.prototype.call.bind(Math.max)(null,3,6))",
        "6 15 bound call 2\n6",
    ),
    (
        "let s=new Set();let add=Set.prototype.add.bind(s);[2,3].forEach(add);print(s.size,add.name,add.length);let m=new Map();let set=m.set.bind(m,1);set(3);print(m.get(1));let max=Math.max.bind(0,6);print(max(4),max(9));",
        "2 bound add 1\n3\n6 9",
    ),
    (
        "let other=createGlobalObject();other.x=42;let f=other.eval('(function(a){return this.x+a})');let h=Function.prototype.bind.call(f,null,1);fullGC();print(h(),Object.getPrototypeOf(h)===other.Function.prototype);let g=other.eval('(function F(x){this.x=x})').bind(null,7);let o=new g();print(o.x,o instanceof g,o instanceof other.Object)",
        "43 true\n7 true true",
    ),
    (
        "let base={x:4};let f=Function('n','return this.x+n').bind(base);print(f(2));let h=eval('(function(k){return this.x+k})').bind(base,7);gc();print(h());let k=eval.bind(null,'1+2');print(k());",
        "6\n11\n3",
    ),
    (
        "let f=function(x){return x};for(let i=0;i<40;i++)f=f.bind(i);print(f(42),f.length,f.name.length);",
        "42 1 241",
    ),
];
#[test]
fn native_targets() {
    check(NATIVE, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_native_targets() {
    check(NATIVE, true)
}

#[test]
fn shares_limits() {
    assert!(matches!(
        script("function F(){}Reflect.construct(ArrayBuffer.bind(null,4),[],F)")
            .execute_value(2000),
        Err(jsc_rs::interpreter::Error::Unsupported {
            opcode: "Reflect.construct native constructor",
            ..
        })
    ));
    assert!(matches!(
        script("Object.keys.bind(null,new Uint8Array(128))()").execute_value(200),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    let s = "let count=0;let f=function(x){print(x);return x};for(let i=0;i<24;i++)f=f.bind(null);for(let j=0;j<20;j++)count+=f(j);count";
    let code = script(s);
    let mut steps = 0;
    let v = code
        .execute_value_with_output(100000, |_| steps += 1)
        .unwrap();
    assert_eq!(v.to_number(), 190.);
    assert_eq!(steps, 20);
    assert!(matches!(
        code.execute_value_with_output(1000, |_| {}),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    assert_eq!(
        output(
            "function recur(n){return n?f(n-1):1}let f=recur.bind(null);try{f(320)}catch(e){print(e instanceof RangeError)}"
        ),
        "true"
    );
}
#[cfg(feature = "baseline-jit")]
#[test]
fn baseline_calls() {
    for &(source, expected) in CALLS.iter().chain(CONSTRUCT).chain(INDIRECT).chain(NATIVE) {
        let mut lines = Vec::new();
        jsc_rs::baseline::execute_script_with_baseline_and_output(
            &script(source),
            200000,
            |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            },
        )
        .unwrap_or_else(|e| panic!("{source} {e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}
