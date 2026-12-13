// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::{env, path::PathBuf, process::Command};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = Vec::new();
    script(source)
        .execute_value_with_output(100_000, |args| {
            assert!(lines.len() < 20);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

const ACCESS: &[(&str, &str)] = &[
    (
        r"
        try { Proxy({}, {}) } catch(e) { print(e.name, e.message) }
        try { new Proxy(null, {}) } catch(e) { print(e.name, e.message) }
        try { new Proxy({}) } catch(e) { print(e.name, e.message) }
        let p = new Proxy({}, { get: false, set: 1 });
        try { p.x } catch(e) { print(e.message) }
        try { p.y = 1 } catch(e) { print(e.message) }
    ",
        "TypeError calling Proxy constructor without new is invalid\nTypeError A Proxy's 'target' should be an Object\nTypeError A Proxy's 'handler' should be an Object\n'get' property of a Proxy's handler should be callable\n'set' property of a Proxy's handler should be callable",
    ),
    (
        r"
        let t = Object.create({get x(){return this.y}, set x(v){this.y=v}, m(){return this}});
        let p = new Proxy(t, {get:null});
        p.x = 5;
        let other = {y:7};
        print(typeof p, t !== p, p.x, t.y, p.m() === p, p.z);
        print(Reflect.get(p,'x',other), Reflect.set(p,'x',4,other), other.y, t.y);
        print(Reflect.set(p,'y',3,other), other.y, t.y, Reflect.set(p,'z',2,'s'));
        Object.preventExtensions(t);
        print(Reflect.set(p,'z',3),Reflect.set(p,'y',6),p.y);
    ",
        "object true 5 5 true undefined\n7 true 4 5\ntrue 3 5 false\nfalse true 6",
    ),
    (
        r"
        let t = {}, s = Symbol('k'), o = {};
        let h = Object.create({
            get(a,k,r){print(this===h,a===t,k===s,r===p);return Reflect.get(a,k,r)},
            set(a,k,v,r){print(this===h,a===t,k===s,r===p);return Reflect.set(a,k,v,r)}
        });
        let p = new Proxy(t,h);
        p[s] = 3; p[s] += 2; print(t[s]);
        print(Reflect.set(p,s,7,o),o[s],Reflect.get(p,s,o));
        h.get = function(a,k,r){return typeof k + k};
        print(p[2]); h.get = undefined; print(p[s]);
    ",
        "true true true true\ntrue true true true\ntrue true true true\n5\ntrue true true false\ntrue true true false\ntrue 7 5\nstring2\n5",
    ),
    (
        r"
        function make(n){
            return new Proxy({get x(){return n}}, {get(t,k){return t[k]+n},set(t,k,v){n=v;return true}});
        }
        let p = make(6); gc(); print(p.x); p.x=4; gc(); print(p.x);
        let q = new Proxy({}, {get(){return p.x}, set(){throw p}});
        print(q.x); try { q.x=1 } catch(e) { print(e===p) }
        let f = new Proxy({}, {get(){throw 77}});
        try { Reflect.get(f,'x') } catch(e) { print(e) }
    ",
        "12\n8\n8\ntrue\n77",
    ),
    (
        r"
        let p=new Proxy({x:1},{set(){return 0}});
        print(p.x=2,p.x,Reflect.set(p,'x',3));
        function strict(){'use strict';p.x=4}
        try {strict()}catch(e){print(e.name,e.message)}
    ",
        "2 1 false\nTypeError Proxy object's 'set' trap returned falsy value for property 'x'",
    ),
    (
        r"
        let s=Symbol('key'),o={};
        let t=Object.freeze({a:NaN,b:-0,[s]:o});
        let p=new Proxy(t,{get(t,k){return k==='b'?0:t[k]},set(){return {}}});
        print(p.a,p[s]===o,Reflect.set(p,'a',NaN),Reflect.set(p,s,o));
        try {p.b}catch(e){print(e.name)}
        try {p[s]={}}catch(e){print(e.name)}
        try {Reflect.set(p,'b',0)}catch(e){print(e.name)}
        let q=new Proxy({x:1},{get(t,k){Object.freeze(t);return 2}});
        try {q.x}catch(e){print(e.name)}
        let r=new Proxy({x:1},{set(t,k,v){Object.freeze(t);v=1;return true}});
        try {r.x=2}catch(e){print(e.name)}
    ",
        "NaN true true true\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
    (
        r"
        let t=Object.freeze({get x(){return 1},set y(v){}});
        let p=new Proxy(t,{get(){return 2},set(){return true}});
        print(p.x,Reflect.set(p,'y',1));
        try {p.y}catch(e){print(e.name)}
        try {p.x=3}catch(e){print(e.name)}
    ",
        "2 true\nTypeError\nTypeError",
    ),
];

fn check(cases: &[(&str, &str)]) {
    for &(source, expected) in cases {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
fn property_access() {
    check(ACCESS);
}

#[test]
fn traps_share_the_instruction_budget() {
    let result = script("let p=new Proxy({}, {get(){return p.x}});p.x").execute_value(100);
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
}

#[test]
fn unimplemented_internal_methods_are_not_ordinary_operations() {
    for operation in [
        "new Proxy([], {})",
        "new Proxy(function(){}, {})",
        "new Proxy(p, {})",
        "new Proxy({}, {get get(){return null}}).x",
        "delete p.x",
        "'x' in p",
        "Object.keys(p)",
        "Reflect.ownKeys(p)",
        "Object.defineProperty(p,'x',{value:1})",
        "Object.getPrototypeOf(p)",
        "JSON.stringify({p})",
        "({...p})",
        "String(p)",
        "for(let k in p){}",
        "new Proxy({}, {defineProperty(){return true}}).x=2",
    ] {
        let source = format!("let p = new Proxy({{x:1}},{{}}); {operation}");
        let result = script(&source).execute_value(10_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{source}: {result:?}"
        );
    }
}

fn differential(cases: &[(&str, &str)]) {
    let native = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded native wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    for &(source, _) in cases {
        let run = Command::new(&native)
            .env("LD_LIBRARY_PATH", release.join("lib"))
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{source}\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(
            output(source),
            String::from_utf8(run.stdout).unwrap().trim_end(),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_property_access() {
    differential(ACCESS);
}

const REVOCATION: &[(&str, &str)] = &[
    (
        r"
        try {Proxy.revocable({})} catch(e){print(e.name)}
        let pair=Proxy.revocable({x:1},{}), p=pair.proxy, f=pair.revoke;
        print(Object.keys(pair).join(),typeof f, f.length, f.name==='', p.x);
        pair=null; gc(); print(f(1),f(),typeof p);
        try {p.x}catch(e){print(e.name,e.message)}
        try {Reflect.set(p,'x',2)}catch(e){print(e.name)}
        try {Array.isArray(p)}catch(e){print(e.name)}
    ",
        "TypeError\nproxy,revoke function 0 true 1\nundefined undefined object\nTypeError Proxy has already been revoked. No more operations are allowed to be performed on it\nTypeError\nTypeError",
    ),
    (
        r"
        let a=Proxy.revocable({x:3},{get(t,k){a.revoke();gc();return t[k]}});
        let b=Proxy.revocable({},{});print(a.proxy.x);
        try{a.proxy.x=2}catch(e){print(e.name)}
        b.proxy.x=9; print(b.proxy.x); b.revoke(); b.revoke();
        try{Reflect.get(b.proxy,'x')}catch(e){print(e.name)}
    ",
        "3\nTypeError\n9\nTypeError",
    ),
];

#[test]
fn revocation() {
    check(REVOCATION);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_revocation() {
    differential(REVOCATION);
}
