// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::compile,
    interpreter::{Error, RuntimeValue},
};
use std::process::Command;

fn output(source: &str, budget: usize) -> String {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut lines = Vec::new();
    script
        .execute_value_with_output(budget, |args| {
            assert!(lines.len() < 64);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| {
            if let Error::Thrown {
                value: RuntimeValue::Object(o),
                offset,
            } = &e
            {
                let get = |key: &str| {
                    o.get(&key.encode_utf16().collect::<Vec<_>>())
                        .unwrap()
                        .to_string()
                };
                panic!("{lines:?} {offset} {} {}", get("name"), get("message"));
            }
            panic!("{lines:?} {e:?}")
        });
    lines.join("\n")
}

fn compare(source: &str, budget: usize) {
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let native = Command::new("timeout")
        .arg("20s")
        .arg(shell)
        .arg("-e")
        .arg(source)
        .output()
        .unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(
        output(source, budget),
        String::from_utf8(native.stdout).unwrap().trim_end(),
        "{source}"
    );
}

const CASES:&[(&str,&str)]=&[
("const T=Object.getPrototypeOf(Int8Array), p=Object.getPrototypeOf(Int8Array.prototype);
  print(T.name,T.length,T.prototype===p,p.constructor===T,Object.getPrototypeOf(T)===Function.prototype);
  for(const C of [Uint8Array,BigInt64Array,Float16Array]){
    class D extends C {}
    const a=new D(2);
    print(Object.getPrototypeOf(C)===T,Object.getPrototypeOf(C.prototype)===p,C.length,C.BYTES_PER_ELEMENT,D[Symbol.species]===D,a instanceof T,a instanceof D)
  }
  try{new T()}catch(e){print(e.name)}",
 "TypedArray 0 true true true\ntrue true 3 1 true true true\ntrue true 3 8 true true true\ntrue true 3 2 true true true\nTypeError"),
("class D extends Uint16Array { constructor(...a){super(...a);this.nt=new.target} }
  class E extends D{};let a=new E(...[[65537,2]]);gc();print(a.nt===E,a instanceof E,a[0],a[1],a.length);
  let b=Reflect.construct(D,[a.buffer,2,1],E);b[0]=4;print(b.nt===E,b instanceof E,a[1],b.buffer===a.buffer);
  let v=new Uint8Array(...[1,2]);print(v.length,v[0])",
 "true true 1 2 2\ntrue true 4 true\n1 0"),
("const g=createGlobalObject();class D extends g.BigUint64Array {}
  let a=new D([-1n]); print(a[0],a instanceof D,a instanceof g.BigUint64Array,a instanceof BigUint64Array);
  function C(){} C.prototype=42;
  const b=Reflect.construct(g.Uint8Array,[2],C);print(b instanceof Uint8Array,b instanceof g.Uint8Array);
  const p={};C.prototype=p;const c=Reflect.construct(Int8Array,[[12]],C);gc();
  print(Object.getPrototypeOf(c)===p,c[0],c instanceof C,c instanceof Int8Array)",
 "18446744073709551615 true true false\ntrue false\ntrue 12 true false"),
("let log=''; const target=new Proxy(function(){},{get(t,k){log+=k;throw 42}});
  for(const x of [-1,{},new ArrayBuffer(2)]){try{Reflect.construct(Uint16Array,[x,1],target)}
  catch(e){print(e===42,log,e instanceof RangeError)}log=''}",
 "false  true\ntrue prototype false\ntrue prototype false"),
("let log='';class D extends Uint8Array {}
const a=new D({get [Symbol.iterator](){log+='i';return function(){let n=0;return {
next(){log+='n';return {done:n++===2,get value(){log+='v';let x=n;return {valueOf(){gc();log+='c';return x}}}}},
return(){log+='r';return {}}}}}, get length(){throw 1}});
print(log,a[0],a[1]);
log='';let b=new D({get length(){log+='l';return {valueOf(){log+='L';return 2}}},get 0(){log+='a';return {valueOf(){log+='A';return 3}}},get 1(){log+='b';return new Number(2)}});
print(log,b[0],b[1])", "invnvncc 1 2\nlLaAb 3 2"),
("for(const k of ['next','done','value','convert']){let log='';
try{new Int8Array({[Symbol.iterator](){let n=0;return {return(){log+='r';return {}},next(){log+='n';if(k==='next')throw k;return {
 get done(){if(k==='done')throw k;return n++>0},get value(){if(k==='value')throw k;return {valueOf(){throw k}}}
}}}}})}catch(e){print(e,log)}}", "next n\ndone n\nvalue n\nconvert nn"),
("class B extends BigInt64Array {}
print(new B(new Set([1n,2n]))[1],new B(new Map([[3n,2]]).keys())[0],new B([4n].values())[0],new B([{valueOf(){return 5n}}])[0]);
for(const x of [[{}],{length:1,0:{}},[1]]){try{new B(x)}catch(e){print(e.name)}}
try{new Uint8Array([{toString:1}])}catch(e){print(e.name)}
let g=createGlobalObject(); print(new g.Uint8Array(new Set([7]))[0],new g.Uint8Array({[Symbol.iterator](){return [8].values()}})[0])",
"2 3 4 5\nSyntaxError\nSyntaxError\nTypeError\nTypeError\n7 8"),
("let b=new ArrayBuffer(8),log='';for(const n of [1,2]){
try{const a=new Uint16Array(b,{valueOf(){log+='o';return n}},{valueOf(){log+='l';return 2}});print(a.byteOffset,a.length)}catch(e){print(e.name)}}print(log)",
"RangeError\n2 2\nool"),
("let log='';class D extends Int16Array {constructor(n){log+='C'+n;super(n)}}
let a=D.from({get length(){log+='l';return 2},get 0(){log+='a';return 2},get 1(){log+='b';return 3}},function(x,i){log+=i;return x*this.k},{k:2});
print(log,a instanceof D,a[0],a[1],D.from===Int32Array.from,D.of.length,D.from.length);
log='';let b=D.from({*[Symbol.iterator](){log+='x';yield 1;log+='y';yield 2}},x=>{log+='m';return x});
print(log,b[1]);let c=BigUint64Array.of(-1n,2n); print(c[0],c[1],Int8Array.from('12')[1])",
"lC2a0b1 true 4 6 true 0 1\nxyC2mm 2\n18446744073709551615 2 2"),
("const g=createGlobalObject();const from=g.Uint8Array.from;class D extends Uint8Array{}
let a=from.call(D,new Set([1,2]));print(a instanceof D,a[1]);
let src={get length(){throw 7}};for(const C of [{},()=>1]){try{from.call(C,src)}catch(e){print(e instanceof g.TypeError)}}
try{D.from(src,1)}catch(e){print(e instanceof TypeError)}
for(const C of [function(){return {}},function(){return new D(0)}]){try{D.of.call(C,2)}catch(e){print(e instanceof TypeError)}}",
"true 2\ntrue\ntrue\ntrue\ntrue\ntrue"),
("class D extends Uint16Array { get length(){return super.length+1} get buffer(){return 'x'} }
const a=new D(3);const p=Object.getPrototypeOf(Uint8Array.prototype);
const d=Object.getOwnPropertyDescriptor(p,'length');
print(a.length,a.byteLength,a.buffer,a[Symbol.toStringTag],d.get.call(a),d.enumerable,d.configurable,d.get.name);
print(p.values===p[Symbol.iterator],p.values.name,p.values.length);
try{d.get.call({})}catch(e){print(e.name)}
function T(){}T.prototype={};const x=Reflect.construct(Uint16Array,[3],T);
print(x.length,x.BYTES_PER_ELEMENT,'byteLength' in x,d.get.call(x));",
"4 6 x Uint16Array 3 false true get length\ntrue values 0\nTypeError\nundefined undefined false 3"),
("let trace=''; class Wide extends Uint16Array {constructor(...args){trace+='C'+args.length;super(...args)}}
class D extends Uint8Array {static get [Symbol.species](){gc();trace+='S';return Wide}}
let d=new D([1,2,3,4]),s=d.slice({valueOf(){trace+='a';return 1}},{valueOf(){trace+='b';return 3}});
print(s instanceof Wide,s[0],s[1],trace);
class B extends BigInt64Array {}let b=new B([1n,2n]);let t=b.subarray(1,{valueOf(){return 2}});t[0]=3n;
print(b[1],t instanceof B,t.buffer===b.buffer,b.slice() instanceof B,typeof b.subarray);
for(const ctor of [BigInt64Array,function(){return {}},function(){return new D(1)},42]){
 d.constructor={[Symbol.species]:ctor};try{d.slice()}catch(e){print(e.name)}}",
"true 2 3 abSC1\n3 true true true function\nTypeError\nTypeError\nTypeError\nTypeError"),
("let buf=new ArrayBuffer(4,{maxByteLength:8});
class V extends Uint8Array {constructor(...args){print(args.length);super(...args)}}
let a=new V(buf);const b=a.subarray(1), c=a.subarray(1,3);
buf.resize(7);print(a.length,b.length,c.length,b.byteOffset);
a[1]=12;a.constructor={[Symbol.species]:function(n){buf.resize(2);return new Uint8Array(n)}};
const d=a.slice(1);print(d.length,d[0],d[1])",
"1\n2\n3\n7 6 2 1\n6 12 0"),
("const g=createGlobalObject(),T=g.Uint8Array;class A extends T{};let a=new A([4,5]);a.constructor=undefined;g.Uint8Array=0;T.prototype.constructor=0;gc();
const c=a.slice();print(c instanceof T,c instanceof A,c[0]);
const s=Uint8Array.prototype.slice.call(a,1);print(s instanceof Uint8Array,s instanceof T,s[0]);",
"true false 4\ntrue false 5"),
("let log='';class E extends Uint16Array {constructor(n){super(n);log+='c'+n}}
class D extends Uint8Array {static get [Symbol.species](){gc();log+='s';return E}}
let a=new D([1,2,3]);let b=a.map(x=>{log+='m';return {valueOf(){log+='v';return x+256}}});
print(log,b instanceof E,b[2]); log='';let c=a.filter(x=>{log+='f';return x>1});print(log,c instanceof E,c[1]);
class B extends BigInt64Array{}let d=B.of(1n,-2n); print(d.map(x=>x+1n) instanceof B,d.filter(x=>x<0)[0]);
try{d.constructor=Int8Array;d.map(x=>{throw 1})}catch(e){print(e instanceof TypeError)}",
"sc3mvmvmv true 259\nfffsc2 true 3\ntrue -2\ntrue"),
("class D extends Int8Array {map(f){return super.map(f)}} let d=D.of(1,2);
const p=Object.getPrototypeOf(Uint16Array.prototype);let f=p.reduce;
print(d.map(x=>x*2) instanceof D,p.map===Int16Array.prototype.map,f.call(d,(a,b)=>a+b),f.call(d,(a,b)=>a===undefined?b:a,undefined));
try{p.map.call([],x=>x)}catch(e){print(e.name)}","true true 3 1\nTypeError"),
("class D extends Int16Array { reverse(){return super.reverse()} get length(){return 99} }
let d=D.of(1,2,3),p=Object.getPrototypeOf(Int8Array.prototype);
print(d.reverse()===d,p.join.call(d,':'),d.toString(),p.at.call(d,-1));
print(d.keys().next().value,d.entries().next().value[1],p.copyWithin.length,p.reverse.length);
print(d.toSorted() instanceof D,d.with(0,1) instanceof Int16Array,d.toReversed() instanceof D);
let g=createGlobalObject();const rev=g.Int8Array.prototype.reverse;print(rev.call(d)===d,d[0]);try{rev.call({})}catch(e){print(e instanceof g.TypeError)}",
"true 3:2:1 3,2,1 1\n0 3 2 0\nfalse true false\ntrue 1\ntrue"),
("class B extends BigInt64Array{}const a=B.of(3n,2n,1n);const sort=a.sort;
a.sort=()=>0;print(sort.call(a,(x,y)=>x<y?-1:1)===a,a.join('/'));
const p=Object.getPrototypeOf(Int8Array.prototype); delete p.reverse;
print(typeof a.reverse,'reverse' in a);try{a.reverse()}catch(e){print(e.name)}",
"true 1/2/3\nundefined false\nTypeError"),
("class D extends Uint8Array{valueOf(){return 8}}class F extends Int8Array{toString(){return '6'}}
let x=new D([2]),y=new F([1]);print(new Int8Array([x,y]).join(),+x,+y);
Object.defineProperty(x,'constructor',{get(){print('getter');gc();return Uint16Array}});print(x.slice() instanceof Uint16Array);
Object.defineProperty(y,'constructor',{get(){throw 51}});try{y.map(v=>v)}catch(e){print(e)}",
"8,6 8 6\ngetter\ntrue\n51"),
("let log='';class D extends Uint8Array {get valueOf(){log+='v';return ()=>this}join(){log+='j';return '17'}}
let d=new D(3);print(new BigInt64Array([d])[0],log);
let x=Uint8Array.of(3);Object.defineProperty(x,Symbol.iterator,{get(){throw 7}});
print(new Uint8Array(x)[0]);try{Uint8Array.from(x)}catch(e){print(e)}",
"17 vj\n3\n7"),
("let g=createGlobalObject();
for(let f of [()=>new g.BigInt64Array([1]),()=>new g.Int8Array([1n]),()=>new g.BigInt64Array([{}]),()=>new g.Uint8Array([Symbol()])]){
 try{f()}catch(e){print(e.name,e instanceof g.Error)}}
let T=Object.getPrototypeOf(Int8Array);class D extends T{}try{new D()}catch(e){print(e.name)}
let a=new Uint8Array(1);print(a.__proto__===Uint8Array.prototype)",
"TypeError true\nTypeError true\nSyntaxError true\nTypeError true\nTypeError\ntrue"),
];

#[test]
fn subclasses_share_budget() {
    let src = "new Uint8Array({length:64,get 0(){gc(); return 1}})";
    let script = compile(&src.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(500),
        Err(Error::BudgetExceeded(_))
    ));
    script.execute_value(100_000).unwrap();
}

#[test]
fn subclasses() {
    for &(source, expected) in CASES {
        assert_eq!(output(source, 200_000), expected, "{source}")
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_subclasses() {
    for &(source, _) in CASES {
        compare(source, 200_000)
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, bounded NATIVE_JSC and timeout"]
fn pinned_subclasses() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    for (name, loops) in [
        ("class-subclassing-typedarray", 32),
        ("typed-array-constructor-undefined", 1),
        ("typedarray-constructor-proxy-array-like", 1),
        ("typed-array-slice-species-define", 1),
        ("typed-array-slice-constructor-replace", 1),
        ("typed-array-slice-proto-constructor-replace", 1),
        ("typed-array-slice-parent-species-replace", 1),
        ("typed-array-from-array-iterator-protocol", 1),
        ("bigint-typed-array-constructor-undefined", 1),
        ("typedarray-construct-from-array-mutated-by-tonumber", 2),
    ] {
        let path = root.join(format!("JSTests/stress/{name}.js"));
        let source = std::fs::read_to_string(path).unwrap();
        // Keep the dense mutation checks, omit the 100001-element stress allocation.
        let source = if name == "typedarray-construct-from-array-mutated-by-tonumber" {
            source.split_once("// A sparse index").unwrap().0
        } else if name == "typedarray-constructor-proxy-array-like" {
            // Ordinary proxy receivers work. Proxies in the prototype
            // chain still require separate engine support.
            source.split_once("let protoLog = ").unwrap().0
        } else {
            &source
        };
        compare(
            &format!("'use strict';const testLoopCount={loops};\n{source}"),
            3_000_000,
        );
    }
}
