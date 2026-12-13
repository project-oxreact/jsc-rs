// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let M=WeakMap,S=WeakSet,k={},x={},m=new M([[k,1],[k,2],[x,undefined]]),s=new S([k,k,x]);print(M===WeakMap,m instanceof M,m instanceof Map,s instanceof S,s instanceof Set);print(m.get(k),m.has(x),m.get(x),s.has(k));print(m.set(k,3)===m,s.add(k)===s,m.get(k),m.delete(k),m.delete(k),s.delete(k),s.delete(k))",
        "true true false true false\n2 true undefined true\ntrue true 3 true false true false",
    ),
    (
        "let m=new WeakMap,s=new WeakSet;for(let k of [Symbol(),Symbol.for('k'),Symbol.iterator,Symbol.dispose,Object(Symbol.for('k')),null,1,1n]){try{m.set(k,12)}catch(e){print(e.message)}try{s.add(k)}catch(e){print(e.message)}print(m.get(k),m.has(k),s.has(k),m.delete(k),s.delete(k))}",
        "12 true true true true\nWeakMap keys must be objects or non-registered symbols\nWeakSet values must be objects or non-registered symbols\nundefined false false false false\n12 true true true true\n12 true true true true\n12 true true true true\nWeakMap keys must be objects or non-registered symbols\nWeakSet values must be objects or non-registered symbols\nundefined false false false false\nWeakMap keys must be objects or non-registered symbols\nWeakSet values must be objects or non-registered symbols\nundefined false false false false\nWeakMap keys must be objects or non-registered symbols\nWeakSet values must be objects or non-registered symbols\nundefined false false false false",
    ),
    (
        "class W extends WeakMap{get set(){print(\"adder\");return 2}}class X extends WeakSet{get add(){print(\"add\");return undefined}}for(let C of [W,X])try{new C([])}catch(e){print(e.message)}",
        "adder\n'set' property of a WeakMap should be callable.\nadd\n'add' property of a WeakSet should be callable.",
    ),
    (
        "let k={},m=new WeakMap,s=new WeakSet,put=m.set,get=m.get,add=s.add;put.call(m,k,42);add.apply(s,[k]);print(get.apply(m,[k]),WeakSet.prototype.has.call(s,k));for(let x of [null,{},s,new Proxy(m,{})])try{get.call(x,k)}catch(e){print(e.message)}try{WeakSet()}catch(e){print(e.message)}try{WeakMap()}catch(e){print(e.message)}",
        "42 true\nCalled WeakMap function on non-object\nCalled WeakMap function on a non-WeakMap object\nCalled WeakMap function on a non-WeakMap object\nCalled WeakMap function on a non-WeakMap object\ncalling WeakSet constructor without new is invalid\ncalling WeakMap constructor without new is invalid",
    ),
    (
        "let k={},v={},log=[];class W extends WeakMap{get set(){log.push('get');return function(a,b){log.push(this instanceof W,a===k,b===v);return superSet.call(this,a,b)}}}let superSet=WeakMap.prototype.set;let source={get [Symbol.iterator](){log.push('iter');return function*(){yield {get 0(){log.push('k');return k},get 1(){log.push('v');return v}};yield [k,v]}}};let m=new W(source);print(log.join(),m.get(k)===v);new W(null);print(log.length)",
        "get,iter,k,v,true,true,true,true,true,true true\n10",
    ),
    (
        "function* entries(x){try{yield x}finally{print('close')}}for(let item of [1,[3,4],{get 0(){throw 6}}])try{new WeakMap(entries(item))}catch(e){print(String(e))}class S extends WeakSet{add(){throw 'adder'}}try{new S(entries({}))}catch(e){print(e)}",
        "close\nTypeError: WeakMap requires that an entry be an Object.\nclose\nTypeError: WeakMap keys must be objects or non-registered symbols\nclose\n6\nclose\nadder",
    ),
    (
        "let g=createGlobalObject();let k={},x=new g.WeakMap([[k,3]]);print(x instanceof WeakMap,x instanceof g.WeakMap,WeakMap.prototype.get.call(x,k));try{g.WeakSet.prototype.add.call(x,k)}catch(e){print(e instanceof g.TypeError)}let w=Reflect.construct(WeakSet,[[k]],g.WeakSet);print(w instanceof g.WeakSet,w.has(k));let C=WeakSet;globalThis.WeakSet=0;print(new C([k]).has(k),WeakSet)",
        "false true 3\ntrue\ntrue true\ntrue 0",
    ),
    (
        "let m=new WeakMap;function make(k){let v={n:41};m.set(k,()=>++v.n)}let k={},s=Symbol('s');make(k);make(s);gc();print(m.get(k)(),m.get(s)());let x=new Proxy({},{get(){throw 2}});print(m.set(x,'x').get(x))",
        "42 42\nx",
    ),
    (
        "let k={};class S extends WeakSet{constructor(items){super(items);print(this.has(k),new.target===S)}}let s=new S([k]);let F=function(){};F.prototype=0;let g=createGlobalObject();let m=Reflect.construct(g.WeakMap,[],F);print(m instanceof WeakMap,m instanceof g.WeakMap);let P=new Proxy(F,{get(t,key){print(key);throw 4}});try{Reflect.construct(WeakMap,[],P)}catch(e){print(e)}",
        "true true\ntrue false\nprototype\n4",
    ),
    (
        "let a=new Map([[1,2]]),b=new Set([1]),k={};for(let f of [()=>Map.prototype.get.call(new WeakMap,k),()=>Set.prototype.add.call(new WeakSet,k),()=>WeakMap.prototype.get.call(a,k),()=>WeakSet.prototype.add.call(b,k)])try{f()}catch(e){print(e.name)}print(a.get(1),b.has(1))",
        "TypeError\nTypeError\nTypeError\nTypeError\n2 true",
    ),
    (
        "let m=new WeakMap;for(let f of [()=>m.getOrInsertComputed(1,1),()=>m.getOrInsertComputed({},1),()=>new WeakMap([2]),()=>new WeakMap(4),()=>new WeakSet(true)])try{f()}catch(e){print(e.message)}let k={};print(m.getOrInsertComputed(k,function(a){'use strict';print(this===undefined,k===a);m.set(a,1);return 2}),m.get(k))",
        "WeakMap keys must be objects or non-registered symbols\nWeakMap.prototype.getOrInsertComputed requires the callback argument to be callable.\nWeakMap requires that an entry be an Object.\nType error\nType error\ntrue true\n2 2",
    ),
    (
        "let k=Symbol('key'),m=new WeakMap([[k,undefined]]);print(m.getOrInsert(k,3),m.getOrInsertComputed(k,()=>4),m.has(k));try{m.getOrInsertComputed(k,1)}catch(e){print(e.name)}m.delete(k);try{m.getOrInsertComputed(k,x=>{m.set(x,7);throw 'no'})}catch(e){print(e,m.get(k))}print(m.getOrInsert(k,4));try{m.getOrInsert(Symbol.for('x'),1)}catch(e){print(e.message)}",
        "undefined undefined true\nTypeError\nno 7\n7\nWeakMap keys must be objects or non-registered symbols",
    ),
    (
        "let g=createGlobalObject(),f=g.WeakMap.prototype.getOrInsertComputed,k={},m=new WeakMap;for(let name of ['has','get','set'])Object.defineProperty(m,name,{get(){throw 'bad'}});let v=f.call(m,k,x=>{gc();return {a:42}});gc();print(v===f.call(m,k,()=>0),v.a);try{f.call(m,k,0)}catch(e){print(e instanceof g.TypeError)}let count=0;try{f.call({},k,()=>count++)}catch(e){print(e instanceof g.TypeError,count)}",
        "true 42\ntrue\ntrue 0",
    ),
    (
        "let m=new WeakMap,k={},v=m.getOrInsertComputed(k,x=>{print(m.getOrInsertComputed(x,()=>1));for(let j=0;j<8;j++)m.set({},j);m.delete(x);fullGC();return 3});print(v,m.get(k));let p=new Proxy(k,{get(){throw 3}});print(m.getOrInsertComputed(p,x=>x===p),m.get(k))",
        "1\n3 3\ntrue 3",
    ),
    (
        "for(let C of [WeakMap,WeakSet]){let p=C.prototype;print(C.name,C.length,Reflect.ownKeys(p).map(String).join(),Object.prototype.toString.call(new C),C[Symbol.species]);let a=Object.getOwnPropertyDescriptor(C,'prototype'),b=Object.getOwnPropertyDescriptor(p,'constructor');print(a.writable,a.configurable,a.enumerable,b.writable,b.configurable,b.enumerable,b.value===C);for(let n of Object.getOwnPropertyNames(p)){if(n==='constructor')continue;let d=Object.getOwnPropertyDescriptor(p,n);print(d.value.name,d.value.length,d.enumerable,d.writable,d.configurable)}print(Reflect.ownKeys(new C()).length,p.size,p[Symbol.iterator])}",
        "WeakMap 0 delete,get,has,set,getOrInsert,getOrInsertComputed,constructor,Symbol(Symbol.toStringTag) [object WeakMap] undefined\nfalse false false true true false true\ndelete 1 false true true\nget 1 false true true\nhas 1 false true true\nset 2 false true true\ngetOrInsert 2 false true true\ngetOrInsertComputed 2 false true true\n0 undefined undefined\nWeakSet 0 delete,has,add,constructor,Symbol(Symbol.toStringTag) [object WeakSet] undefined\nfalse false false true true false true\ndelete 1 false true true\nhas 1 false true true\nadd 1 false true true\n0 undefined undefined",
    ),
    (
        "let k={},m=new WeakMap;let z=m.getOrInsertComputed(k,()=>undefined);print(z,m.has(k),m.getOrInsert(k,5));let s=Symbol();let a=m.getOrInsert(s,12n);print(a===12n,m.getOrInsert(s,13n)===a)",
        "undefined true undefined\ntrue true",
    ),
    (
        "let k={},s=Symbol(),p=new Proxy(WeakMap,{get(t,n){print(n);return t[n]}});let entry=new Proxy([k,s],{get(t,n){print(n);return t[n]}});let m=new p([entry]);print(m instanceof WeakMap,m.get(k)===s);let r=Proxy.revocable({},{});m.set(r.proxy,2);r.revoke();gc();print(m.get(r.proxy));try{new Proxy(m,{}).get(k)}catch(e){print(e.name)}",
        "prototype\n0\n1\ntrue true\n2\nTypeError",
    ),
    (
        "let k={},i=0,src={[Symbol.iterator](){return this},next(){return {done:i++>0,value:{get 0(){print('key');return k},get 1(){throw 'value'}}}},return(){print('close');throw 'close error'}};try{new WeakMap(src)}catch(e){print(e)}src.next=()=>{throw 'step'};try{new WeakSet(src)}catch(e){print(e)}",
        "key\nclose\nvalue\nstep",
    ),
    (
        "let k={},s=Symbol(),a=[k],add=WeakSet.prototype.add;class S extends WeakSet{add(x){print('add',x===k);S.prototype.add=null;if(x===k)a.push(s);fullGC();return add.call(this,x)}}let b=new S(a);print(b.has(k),b.has(s));try{new S([])}catch(e){print(e.name)}print(new S(undefined) instanceof S)",
        "add true\nadd false\ntrue true\nTypeError\ntrue",
    ),
    // Keep the symbol itself alive across the native GC. The pinned shell
    // can lose weak entries if only a property name survives. The Rust
    // frame and heap tests cover that stronger property edge separately.
    (
        "let o={},m=new WeakMap;function fill(){let k=Symbol('local');o[k]=1;let x={};m.set(k,x);m.set(x,function*(){yield 4})}fill();let key=Reflect.ownKeys(o)[0];gc();let x=m.get(key);let it=m.get(x)();print(it.next().value);let r=Symbol.for('s');print(m.has(r),new WeakSet([Symbol.iterator]).has(Symbol.iterator))",
        "4\nfalse true",
    ),
    (
        "let g=createGlobalObject(),E=g.WeakMap,orig=WeakMap;let F=new Proxy(E,{});let k={},w=new F([[k,9]]);print(w.get(k),w instanceof E,w instanceof orig);Object.defineProperty(globalThis,'WeakMap',{get(){print('get');return E}});print(new WeakMap instanceof E);delete globalThis.WeakMap;print(typeof WeakMap);function shadow(WeakSet){return new WeakSet().n}print(shadow(class{constructor(){this.n=8}}))",
        "9 true false\nget\ntrue\nundefined\n8",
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
fn weak_collections() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_weak_collections() {
    for &(source, expected) in CASES {
        compare(source, expected);
    }
}

fn compare(source: &str, expected: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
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
    assert_eq!(output(source), expected, "{source}");
    assert_eq!(
        expected,
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

#[test]
fn iterator_and_adder_share_the_instruction_budget() {
    let code = script(
        "class C extends WeakSet{add(k){return super.add(k)}}function* items(){for(let i=0;i<12;i++)yield {i}}new C(items())",
    );
    assert!(matches!(
        code.execute_value_with_output(220, |_| {}),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
    code.execute_value_with_output(100_000, |_| {}).unwrap();
}

fn stress(name: &str) -> String {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    eprintln!("{name}");
    std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_weak_stress() {
    for name in [
        "weakmap-getOrInsert",
        "weakmap-getOrInsertComputed",
        "weakmap-cse-set-break",
        "weakmap-cse",
        "weakmap-set-cse",
        "weakset-add-cse",
        "weakset-cse-add-break",
        "weakset-cse",
        "weak-map-various-one-site",
        "weak-map-various",
        "weak-set-various-one-site",
        "weak-set-various",
        "weakmap-set-change-get",
        "weakset-add-change-get",
        "weak-map-weak-set-lazy-buffer",
        "new-weak-map-weak-set-dfg",
        "map-set-does-not-clobber-weak-map-get",
        "basic-weakmap",
        "weakmap-gc",
        "weak-map-constructor",
        "weak-map-constructor-symbol",
        "weak-map-constructor-adder",
        "weak-map-constructor-adder-error-cross-realm",
        "weak-map-symbol",
        "weak-map-registered-symbol",
        "basic-weakset",
        "weakset-gc",
        "weak-set-constructor",
        "weak-set-constructor-symbol",
        "weak-set-constructor-adder",
        "weak-set-constructor-adder-error-cross-realm",
        "weak-set-symbol",
        "weak-set-registered-symbol",
    ] {
        // Keep the inputs small in both shells. The shell exposes
        // createGlobalObject directly. JSON is not a first-class global
        // here, so use another namespace object for that one identity key.
        let source = stress(name)
            .replace("1e4", "2")
            .replace("1e5", "2")
            .replace("round < 100", "round < 2")
            .replace("makeFilledMap(256)", "makeFilledMap(12)")
            .replace("testLoopCount", "2")
            .replace("$vm.createGlobalObject()", "createGlobalObject()")
            .replace("var obj5 = JSON;", "var obj5 = Reflect;");
        compare(&source, "");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_weak_subclass_prototype() {
    // Run the pinned throwing bound-newTarget check for the two weak
    // constructors in isolation from unrelated native constructors.
    let source = stress("create-subclass-structure-may-throw-exception-when-getting-prototype");
    let (prefix, rest) = source.split_once("[\n    Array,").unwrap();
    let (_, rest) = rest.split_once("].forEach").unwrap();
    let (body, _) = rest.split_once("\nshouldThrow(() =>").unwrap();
    compare(&format!("{prefix}[WeakMap,WeakSet].forEach{body}"), "");
}

#[test]
fn computed_callback_uses_the_callers_budget() {
    let code = script(
        "let m=new WeakMap;m.getOrInsertComputed({},key=>{print('entered');for(let i=0;i<48;i++)m.set(key,i);return 1})",
    );
    let mut entered = false;
    let result = code.execute_value_with_output(250, |_| entered = true);
    assert!(entered);
    assert!(matches!(
        result,
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}
