// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let k={};let w=new WeakRef(k);k=null;gc();print(!!w.deref());releaseWeakRefs();gc();print(!!w.deref())",
        "true\nfalse",
    ),
    (
        "function make(payload){let host={};let worker=()=>host;void arguments[0];return [worker,new WeakRef(payload)]}let a=make({});$.clearKeptObjects();$.gc();print(a[1].deref(),typeof a[0]())",
        "undefined object",
    ),
    (
        "function make(x){return [()=>arguments[0],new WeakRef(x)]}let a=make({});releaseWeakRefs();gc();print(a[1].deref()===a[0]())",
        "true",
    ),
    (
        "let W=WeakRef,p=W.prototype,k={},r=new W(k);print(W.name,W.length,p.constructor===W,p.deref.name,p.deref.length,p.deref.call(r)===k,Object.prototype.toString.call(r));for(let pair of [[globalThis,'WeakRef'],[W,'prototype'],[p,'constructor'],[p,'deref'],[p,Symbol.toStringTag]]){let d=Object.getOwnPropertyDescriptor(pair[0],pair[1]);print(d.writable,d.enumerable,d.configurable)}",
        "WeakRef 1 true deref 0 true [object WeakRef]\ntrue false true\nfalse false false\ntrue false true\ntrue false true\nfalse false true",
    ),
    (
        "for(let k of [Symbol(),Symbol.iterator,()=>1,new Proxy({},{})]) { let w=new WeakRef(k);print(w.deref()===k) }for(let k of [Symbol.for('x'),0,null,undefined])try{new WeakRef(k)}catch(e){print(e instanceof TypeError)}try{WeakRef({})}catch(e){print(e.message)}for(let o of [1,{},new Proxy(new WeakRef({}),{})])try{WeakRef.prototype.deref.call(o)}catch(e){print(e.message)}",
        "true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ncalling WeakRef constructor without new is invalid\nCalled WeakRef function on non-object\nCalled WeakRef function on a non-WeakRef object\nCalled WeakRef function on a non-WeakRef object",
    ),
    (
        "class Child extends WeakRef{} let k={},w=new Child(k);print(w instanceof Child,w instanceof WeakRef,w.deref()===k);let g=createGlobalObject();let f=new g.WeakRef(k);print(f instanceof g.WeakRef,f instanceof WeakRef,w.deref.call(f)===k);let C=new Proxy(function(){},{get(t,p){print(p);throw 9}});for(let x of [1,k])try{Reflect.construct(WeakRef,[x],C)}catch(e){print(e===9||e instanceof TypeError)}",
        "true true true\ntrue false true\ntrue\nprototype\ntrue",
    ),
    (
        "function make(){return new WeakRef({n:1})}let w=make();function alive(){return !!w.deref()}gc();print(alive());print(releaseWeakRefs.name,releaseWeakRefs.length,releaseWeakRefs());gc();print(!!w.deref());",
        "true\nreleaseWeakRefs 0 undefined\nfalse",
    ),
    (
        "function make(){return new WeakRef({n:1})}let w=make();Promise.resolve().then(()=>{gc();print('p1',!!w.deref())}).then(()=>{gc();print('p2',!!w.deref())});drainMicrotasks();gc();print('after',!!w.deref())",
        "p1 true\np2 true\nafter false",
    ),
    (
        "function make(){return new WeakRef({})}function touch(r){return !!r.deref()}let w=make();$.clearKeptObjects();print(touch(w));$.gc();print(touch(w));$.clearKeptObjects();$.gc();print(touch(w))",
        "true\ntrue\nfalse",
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
fn weak_refs() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_weak_refs() {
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
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_SOURCE"]
fn native_arguments_retention() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let source = std::fs::read_to_string(
        root.join("JSTests/stress/arguments-not-captured-by-other-binding.js"),
    )
    .unwrap();
    assert!(source.contains("i < 200"));
    // Both engines collect explicitly. Bound the unrelated allocation churn.
    compare(&source.replace("i < 200", "i < 4"), "");
}
