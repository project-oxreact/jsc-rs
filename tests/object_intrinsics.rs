// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "try{Reflect.apply(Object.keys,null,[null])}catch(e){print(e.message)}
         let g=createGlobalObject();g.eval('try{Reflect.apply(Object.keys, null, [null])}catch(e){print(e.message)}');
         try{Reflect.apply(Object.keys,undefined,[null])}catch(e){print(e.message)}",
        "null is not an object (evaluating 'Reflect.apply(Object.keys,null,[null])')\nnull is not an object (evaluating 'Reflect.apply(Object.keys, null, [null])')\nnull is not an object (evaluating 'Reflect.apply(Object.keys,undefined,[null])')",
    ),
    (
        "let g=createGlobalObject(),keys=g.Object.keys,own=g.Reflect.ownKeys;
         Promise.resolve({foo:1}).then(keys).then(v=>print(v.join(),v instanceof g.Array));
         Promise.resolve({b:1}).then(own).then(v=>print(v.join(),v instanceof g.Array));
         Promise.resolve(null).then(keys).catch(e=>print(e instanceof g.TypeError));
         delete g.Object.keys;delete g.Reflect.ownKeys;gc();print([{},{}].map(keys)[0] instanceof g.Array)",
        "true\nfoo true\nb true\ntrue",
    ),
    (
        "let t={};Object.defineProperty(t,'k',{value:2});let bad=new Proxy(t,{get:Object});
         try{bad.k}catch(e){print(e.name)}
         let p=new Proxy({get x(){gc();throw 'getter'}},Reflect);try{Reflect.get(p,'x')}catch(e){print(e)}
         let n=new Proxy(function(){},{get(t,k){print(k);return 1}});
         let q=new Proxy(Object,{get construct(){gc();return undefined}});print(Reflect.construct(q,[t],n)!==t)",
        "TypeError\ngetter\nprototype\ntrue",
    ),
    (
        "let t={a:3,get b(){return this.a+1}},p=new Proxy(t,Reflect);
         print(p.b,Reflect.get(p,'b',{a:7}),Object.keys(p).join(),Reflect.has(p,'a'));
         print(Reflect.set(p,'a',6),t.a,p.b);gc();print(Reflect.deleteProperty(p,'a'),'a' in p);
         let q=new Proxy({x:4},{get get(){print('lookup');return Reflect.get}});
         print(q.x);let k=new Proxy(Object.keys,{get apply(){print('apply');return undefined}});print(k({v:1}).join())",
        "4 8 a,b true\ntrue 6 7\ntrue false\nlookup\n4\napply\nv",
    ),
    (
        "let arg={z:7};let P=new Proxy(Object,{get(t,k,r){print(k);return Reflect.get(t,k,r)}});
         print(P(arg)===arg);let x=new P(arg);print(x!==arg,x.z,x instanceof Object);
         let A=new Proxy(Object,Reflect);print(A(arg)===arg,new A(arg)===arg,Reflect.construct(A,[arg],Object)===arg);
         let get=new Proxy(Reflect.get,{apply(t,r,args){print('apply');gc();return Reflect.apply(t,r,args)}});print(get(arg,'z'));
         let g=createGlobalObject();let keys=new Proxy(g.Object.keys,{});print(keys(arg) instanceof g.Array)",
        "true\nprototype\ntrue undefined true\ntrue false true\napply\n7\ntrue",
    ),
    (
        "let g=createGlobalObject(),x={};
         Object.defineProperty(x,'a',{get:g.Object,set:Object.freeze});
         let v={n:7};x.a=v;print(Object.isFrozen(v),x.a instanceof g.Object,x.a===x.a);
         let d=Object.getOwnPropertyDescriptor(x,'a');print(d.get===g.Object,d.set===Object.freeze);
         Object.defineProperty(x,'b',{get:g.Reflect.ownKeys});try{x.b}catch(e){print(e instanceof g.TypeError,e.name)}
         let p=new Proxy({},{ownKeys:Object.keys});print(Object.keys(p).length)",
        "true true false\ntrue true\ntrue TypeError\n0",
    ),
    (
        "let list={get length(){print('length');return {valueOf(){print('convert');return 2}}},get 0(){print(0);gc();return {x:9}},get 1(){print(1);return 'x'}};
         print(Reflect.get.apply(null,list));let get=Reflect.get;
         try{get.apply(null,{length:2,get 0(){throw 'first'},get 1(){throw 'second'}})}catch(e){print(e)}
         print((0,Object.keys)({p:1}).join(),Reflect.apply(Object.is,null,[0,-0]));
         let d=new Proxy({value:6},{has(t,k){print('has',k);return k in t},get(t,k){print('get',k);return t[k]}});
         let o={};print(Reflect.defineProperty(o,'a',d),o.a)",
        "length\nconvert\n0\n1\n9\nfirst\np false\nhas enumerable\nhas configurable\nhas value\nget value\nhas writable\nhas get\nhas set\ntrue 6",
    ),
    (
        "let R=Reflect,g=createGlobalObject(),G=g.Reflect;print(R===globalThis.Reflect,R!==G,Object.getPrototypeOf(R)===Object.prototype,Object.getPrototypeOf(G)===g.Object.prototype);
         let a=[],ok=true;for(let k of R.ownKeys(R)){let d=Object.getOwnPropertyDescriptor(R,k);
         if(typeof k==='symbol'){print(k===Symbol.toStringTag,d.value,d.writable,d.enumerable,d.configurable);continue}
         let f=R[k];a.push(f.name+f.length);ok=ok&&f instanceof Function&&f===d.value&&d.writable&&!d.enumerable&&d.configurable&&G[k]!==f&&G[k] instanceof g.Function}
         print(ok,a.join(),Object.keys(R).length,Object.prototype.toString.call(R));
         let desc=Object.getOwnPropertyDescriptor(globalThis,'Reflect');print(desc.value===R,desc.writable,desc.enumerable,desc.configurable)",
        "true true true true\ntrue Reflect false false true\ntrue apply3,construct2,defineProperty3,deleteProperty2,get2,getOwnPropertyDescriptor2,getPrototypeOf1,has2,isExtensible1,ownKeys1,preventExtensions1,set3,setPrototypeOf2 0 [object Reflect]\ntrue true false true",
    ),
    (
        "let R=Reflect,{get,set,has,deleteProperty:del,getOwnPropertyDescriptor:desc,defineProperty:def}=R;
         let k={[Symbol.toPrimitive](h){print(h);return 'x'}},t={get x(){'use strict';return this},set x(v){'use strict';print(this===undefined,v)}},r={};
         print(get(t,k)===t,get.call(0,t,k,undefined)===undefined,get.apply(null,[t,k,r])===r);
         print(set(t,'x',3),set(t,'x',4,undefined));
         for(let f of [get,set,has,del,desc,def])try{f(null,k)}catch(e){print(e.name)}
         print(def(r,k,{value:2,configurable:true}),desc(r,k).value,has(r,k),del(r,k),has(r,'x'))",
        "string\nstring\nstring\ntrue true true\nfalse 3\ntrue 4\ntrue true\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError\nstring\nstring\nstring\nstring\ntrue 2 true true false",
    ),
    (
        "let R=Reflect,construct=R.construct,apply=R.apply;
         function C(a,b){this.value=a+b;this.nt=new.target}function N(){}
         let list={get length(){print('length');return {valueOf(){print('number');return 2}}},get 0(){print(0);gc();return 3},get 1(){print(1);return 4}};
         let c=construct.call(null,C,list,N);print(c.value,c.nt===N,c instanceof N,c instanceof C);
         print(apply.apply(null,[function(a,b){return this.n+a+b},{n:2},list]));
         try{construct(C,list,undefined)}catch(e){print(e.name)}try{apply(0,null,list)}catch(e){print(e.name)}
         let x=construct(C,[2,6]);print(x.nt===C,x.value);
         let g=createGlobalObject();print(g.Reflect.ownKeys({}) instanceof g.Array,g.Reflect.getOwnPropertyDescriptor({x:2},'x') instanceof g.Object);
         try{g.Reflect.get(3,'x')}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}",
        "length\nnumber\n0\n1\n7 true true false\nlength\nnumber\n0\n1\n9\nTypeError\nTypeError\ntrue 8\ntrue true\ntrue false",
    ),
    (
        "let R=Reflect,old=R.get;print(Reflect.get((Reflect.get=()=>5,{x:4}),'x'),Reflect.get(null));
         Reflect={get:()=>7};print(globalThis.Reflect===Reflect,Reflect.get({}));delete globalThis.Reflect;print(typeof Reflect);
         globalThis.Reflect=R;R.get=old;
         let p=new Proxy({a:1},{get(t,k,r){print('get',k,r===p);return t[k]},set(t,k,v,r){print('set',r===p);t[k]=v;return true}});
         print((0,Reflect.get)(p,'a'),Reflect['set'](...[p,'a',3]),R.get(p,'a'));try{new R.get()}catch(e){print(e.name)}",
        "4 5\ntrue 7\nundefined\nget a true\nset true\nget a true\n1 true 3\nTypeError",
    ),
    (
        "let O=Object;print(O.getOwnPropertyNames(O).join());
         let names=[],ok=true;for(let k of O.getOwnPropertyNames(O)){
         let f=O[k];if(typeof f==='function'){let d=O.getOwnPropertyDescriptor(O,k);
         names.push(f.name+f.length);ok=ok&&f===O[k]&&f instanceof Function&&d.writable&&!d.enumerable&&d.configurable}}
         print(ok,names.join());print(O.keys(O).length);
         let g=createGlobalObject();print(O.keys!==g.Object.keys,g.Object.keys instanceof g.Function,g.Object.keys({}) instanceof g.Array)",
        "getPrototypeOf,setPrototypeOf,getOwnPropertyDescriptor,getOwnPropertyDescriptors,getOwnPropertyNames,getOwnPropertySymbols,keys,defineProperty,defineProperties,create,seal,freeze,preventExtensions,isSealed,isFrozen,isExtensible,is,assign,values,entries,fromEntries,hasOwn,groupBy,length,name,prototype\ntrue getPrototypeOf1,setPrototypeOf2,getOwnPropertyDescriptor2,getOwnPropertyDescriptors1,getOwnPropertyNames1,getOwnPropertySymbols1,keys1,defineProperty3,defineProperties2,create2,seal1,freeze1,preventExtensions1,isSealed1,isFrozen1,isExtensible1,is2,assign2,values1,entries1,fromEntries1,hasOwn2,groupBy2\n0\ntrue true true",
    ),
    (
        "let O=Object,keys=O.keys,v=O.values,e=O.entries,f=O.fromEntries,g=O.groupBy,o={x:3};
         print(keys(o).join(),v.call(null,o).join(),e.apply(undefined,[o])[0].join(),f([['a',4]]).a,g([3,5],x=>0)[0].join());
         class A extends O{}print(A.keys===keys,A.entries(o)[0][1],A.create(null) instanceof A);
         print(Object.keys((Object.keys=()=>[9],o))[0],Object.keys(o)[0]);
         Object={keys:()=>[6]};print(Object.keys(o)[0],keys(o)[0]);Object=O;delete Object.keys;
         try{Object.keys(o)}catch(x){print(x.name)}try{new keys(o)}catch(x){print(x.name)}",
        "x 3 x,3 4 3,5\ntrue 3 false\nx 9\n6 x\nTypeError\nTypeError",
    ),
    (
        "let {defineProperty:def,getOwnPropertyDescriptor:desc,hasOwn:has,defineProperties:defs,assign}=Object;
         let o={},k={[Symbol.toPrimitive](hint){print(hint);return 'n'}};
         def(o,k,{get value(){print('value');return 3},enumerable:true});print(desc(o,k).value,has(o,k));
         try{def(null,k,{})}catch(e){print(e.name)}try{desc(null,k)}catch(e){print(e.name)}
         let log='',t={set x(v){log+=v}},s={get x(){log+='g';gc();return 2}};
         print(assign.apply(null,[t,null,s,{x:4},{a:5}])===t,log,t.a);
         try{defs(o,{a:{value:2},get b(){throw 'fail'}})}catch(e){print(e,has(o,'a'))}",
        "string\nvalue\nstring\nstring\n3 true\nTypeError\nTypeError\ntrue g24 5\nfail false",
    ),
    (
        "let O=Object,g=createGlobalObject(),G=g.Object;
         let getters=G.getOwnPropertyDescriptors,m=G.fromEntries([['a',1]]),r=getters(m);
         print(r instanceof G,r.a instanceof G,m instanceof G,m instanceof O,G.values(m) instanceof g.Array);
         let group=G.groupBy([1,2],x=>0);print(O.getPrototypeOf(group)===null,group[0] instanceof g.Array);
         try{G.keys(null)}catch(e){print(e instanceof g.TypeError,e instanceof TypeError)}
         let p=new Proxy({a:1},{ownKeys(){print('keys');return ['a']},getOwnPropertyDescriptor(t,k){print('desc',k);return O.getOwnPropertyDescriptor(t,k)},get(t,k){print('get',k);return t[k]}});
         let values=O.values;print(values(p)[0])",
        "true true true false true\ntrue true\ntrue false\nkeys\ndesc a\nget a\n1",
    ),
    (
        "let O=Object,a={x:1};print(O===globalThis.Object,O===a.constructor,O===O.prototype.constructor,O.name,O.length,O instanceof Function);
         print(O(a)===a,new O(a)===a,O.call(null,a)===a,new Object(...[a])===a);
         print(O(3) instanceof Number,new O('x') instanceof String,O(false) instanceof Boolean,O(null) instanceof O);
         let d=O.getOwnPropertyDescriptor(O,'prototype');print(d.writable,d.enumerable,d.configurable,O.getPrototypeOf(O.prototype)===null)",
        "true true true Object 1 true\ntrue true true true\ntrue true true true\nfalse false false true",
    ),
    (
        "class Base extends Object{n=2;constructor(x){super(x);this.target=new.target} get(){return this.n}}
         class D extends Base{}let arg={x:1};let d=new D(arg);gc();
         print(d!==arg,d.x,d.target===D,d.get(),d instanceof D,d instanceof Base,d instanceof Object);
         class A extends Object{}let a=new A(3);print(a instanceof A,a instanceof Number,Object.getPrototypeOf(a)===A.prototype);
         print(Object.getPrototypeOf(Base)===Object,Object.getPrototypeOf(Base.prototype)===Object.prototype)",
        "true undefined true 2 true true true\ntrue false true\ntrue true",
    ),
    (
        "let O=Object,v={},p={x:7};function F(){}F.prototype=p;
         let N=new Proxy(F,{get(t,k){print(k);gc();return t[k]}});
         let a=Reflect.construct(O,{get length(){print('length');return 1},get 0(){print('index');return v}},N);
         print(a!==v,a.x,O.getPrototypeOf(a)===p,a instanceof F,Reflect.construct(O,[v],O)===v);
         try{Reflect.construct(Object,[],new Proxy(F,{get(){throw 'proto'}}))}catch(e){print(e)}
         function C(){this.t=new.target}let c=Reflect.construct(C,[],Object);print(c.t===Object,c instanceof C,c instanceof O)",
        "length\nindex\nprototype\ntrue 7 true true true\nproto\ntrue false true",
    ),
    (
        "let g=createGlobalObject(),O=g.Object,v={};let x=new O(),y=O(1);
         print(O!==Object,O===x.constructor,x instanceof O,x instanceof Object,y instanceof g.Number,y instanceof Number);
         let F=g.eval('(function F(){})');F.prototype=3;
         let d=Reflect.construct(Object,[v],F);print(d!==v,d instanceof O,d instanceof Object);
         let e=Reflect.construct(O,[v],Object);print(e!==v,e instanceof Object,e instanceof O);
         class D extends O{}let a=new D(v);print(a!==v,a instanceof O,a instanceof Object,a instanceof D)",
        "true true true false true false\ntrue true false\ntrue true false\ntrue true false true",
    ),
    (
        "let O=Object;Object=class C{constructor(x){this.x=x}};print(Object===globalThis.Object,new Object(3).x,new O() instanceof O);
         Object=O;let x={};let v=new Object((Object=function(){},x));print(v===x,Object!==O);globalThis.Object=O;
         function f(Object){return new Object(2)}print(f(O) instanceof Number)",
        "true 3 true\ntrue true\ntrue",
    ),
    (
        r#"let p=Object.prototype, f=p.valueOf, d=Object.getOwnPropertyDescriptor(p,'valueOf');
print(f.name,f.length,d.value===f,d.writable,d.enumerable,d.configurable,'prototype' in f);
try { new f() } catch(e) { print(e.name) }
for (let x of [null,undefined]) {
    try { f.call(x) } catch(e) { print(e.name,e.message) }
}
try { f() } catch(e) { print(e.name,e.message) }
let obj=new Object();
print(obj.valueOf()===obj,obj.valueOf().toString(),p.valueOf()===p);
for (let x of [Object.create(null),[],function(){},new Number(3),new Date(0),/x/,new Uint8Array(2),f]) {
    if (f.call(x,42)!==x) throw 'identity';
}
let r=Proxy.revocable({},{get(){throw 1},getPrototypeOf(){throw 2}});
print(f.call(r.proxy)===r.proxy);
r.revoke();
print(f.call(r.proxy)===r.proxy);
Object.defineProperty(obj,'self',{get:f});
print(obj.self===obj,[1].map(f,obj)[0]===obj,new Proxy(f,{}).call(obj)===obj);"#,
        "valueOf 0 true true false true false\nTypeError\nTypeError null is not an object (evaluating 'f.call(x)')\nTypeError undefined is not an object (evaluating 'f.call(x)')\nTypeError undefined is not an object (evaluating 'f()')\ntrue [object Object] true\ntrue\ntrue\ntrue true true",
    ),
    (
        r#"const f=Object.prototype.valueOf, g=createGlobalObject(), other=g.Object.prototype.valueOf;
let obj=new g.Object();
print(f!==other,Object.getPrototypeOf(other)===g.Function.prototype,f.call(obj)===obj,obj.valueOf()===obj);
function check(x,local,foreign) {
    const a=f.call(x), b=other.call(x);
    if (typeof a!=='object' || a===f.call(x) || !Object.is(a.valueOf(),x) ||
        Object.getPrototypeOf(a)!==local || Object.getPrototypeOf(b)!==foreign ||
        !Object.is(b.valueOf(),x) || f.call(b)!==b) throw 'incorrect wrapper';
    print(typeof x,typeof a);
}
check(true,Boolean.prototype,g.Boolean.prototype);
check(-0,Number.prototype,g.Number.prototype);
check("abc",String.prototype,g.String.prototype);
check(42n,BigInt.prototype,g.BigInt.prototype);
check(Symbol("s"),Symbol.prototype,g.Symbol.prototype);
try { other.call(null) } catch(e) { print(e instanceof g.TypeError,e instanceof TypeError) }
let s=Reflect.apply(f,"abc",[]);
print(s[1],s.length,f.bind(42)().valueOf());
let proto=g.Number.prototype;
g.Number=null;
delete g.Object.prototype.valueOf;
gc();
print(Object.getPrototypeOf(other.call(42))===proto);"#,
        "true true true true\nboolean object\nnumber object\nstring object\nbigint object\nsymbol object\ntrue false\nb 3 42\ntrue",
    ),
    (
        r#"let p=Object.prototype, f=p.valueOf, a=new Uint8Array([3]);
print(+{},String({}),[]+1,+a,isNaN({}),new Uint8Array([{}])[0]);
let n=0;
Object.defineProperty(p,'valueOf',{configurable:true,get(){
    ++n;
    return function(){return this.x};
}});
let o={x:7};
a.x=5;
print(String(o),n);
print(+o,o+2,o.valueOf(),+a,n);
delete p.valueOf;
print(typeof o.valueOf,+o);
try { o.valueOf() } catch(e) { print(e.name) }
p.valueOf=f;
print(o.valueOf()===o,+o);
delete Number.prototype.valueOf;
print(typeof (1).valueOf(),(1).valueOf() instanceof Number);
let w=Object(Symbol('k'));
delete Symbol.prototype[Symbol.toPrimitive];
delete Symbol.prototype.valueOf;
print(w.valueOf()===w,String(w),w+1);"#,
        "NaN [object Object] 1 3 true 0\n[object Object] 0\n7 9 7 5 4\nundefined NaN\nTypeError\ntrue NaN\nobject true\ntrue Symbol(k) Symbol(k)1",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn object_intrinsics() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn value_of_charges_for_string_indices_but_preserves_object_identity() {
    use jsc_rs::interpreter::Error;
    let boxed = script(
        "let s='a'.repeat(1024); try { Object.prototype.valueOf.call(s).length } catch(e) { 0 }",
    );
    assert!(matches!(
        boxed.execute_value(512),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(boxed.execute_value(5_000).unwrap().to_string(), "1024");
    let object = script("let o={length:1e9}; Object.prototype.valueOf.call(o)===o");
    assert_eq!(object.execute_value(512).unwrap().to_string(), "true");
}

#[test]
fn builtin_frames_share_limits() {
    use jsc_rs::interpreter::Error;
    let recursive = script(
        "let get=Reflect.get,o={get a(){return get(o,'a')}};try{get(o,'a')}catch(e){e.name}",
    );
    assert!(matches!(
        recursive.execute_value(180),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        recursive.execute_value(200_000).unwrap().to_string(),
        "RangeError"
    );
    for source in [
        "let f=Reflect.apply;f(Object.keys,null,{0:{},length:32})",
        "let assign=Object.assign;assign.apply(null,{0:{},length:32})",
        "let K=Reflect.construct;K(Object,{length:32})",
    ] {
        let code = script(source);
        assert!(
            matches!(code.execute_value(180), Err(Error::BudgetExceeded(_))),
            "{source}"
        );
        code.execute_value(10_000).unwrap();
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_object_intrinsics() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let result = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{source}\n{result:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
