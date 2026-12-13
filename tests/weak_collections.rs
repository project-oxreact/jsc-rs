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
