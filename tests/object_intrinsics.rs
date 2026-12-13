// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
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
    ),];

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
