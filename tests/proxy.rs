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
        const b = new ArrayBuffer(8);
        const view = new DataView(b);
        b.tag = 'header';
        const p = new Proxy(b, {});
        const q = new Proxy(view, {});
        print(p.tag, p instanceof ArrayBuffer, q instanceof DataView, ArrayBuffer.isView(q));
        try { print(p.byteLength); } catch (e) { print(e.name); }
        try { print(q.getUint8(0)); } catch (e) { print(e.name); }
        ",
        "header true true false\nTypeError\nTypeError",
    ),
    (
        "let p = new Proxy({x:1},{}); print(JSON.stringify({p}))",
        r#"{"p":{"x":1}}"#,
    ),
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
    let result = script("Object.assign({}, new Proxy({x:1}, {ownKeys(){return new Map()}}))")
        .execute_value(10_000);
    assert!(
        matches!(result, Err(Error::Unsupported { .. })),
        "{result:?}"
    );
}

#[test]
fn nested_proxies_remain_callable() {
    let result = script(
        "let f=function(){return 7}; let p=new Proxy(f,{}); let q=new Proxy(p,{}); \
         typeof q + ':' + q()",
    )
    .execute_value(10_000)
    .unwrap();
    assert_eq!(result.to_string(), "function:7");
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

const OBJECT_ASSIGN: &[(&str, &str)] = &[
    (
        r"
        let log = [], r = Proxy.revocable({get a(){ log.push('get'); return 1 }}, {});
        r.revoke();
        try { Object.assign({}, r.proxy); print('no') }
        catch (e) { print(e.name, e.message, log.length) }
    ",
        "TypeError Proxy has already been revoked. No more operations are allowed to be performed on it 0",
    ),
    (
        r"
        let log = [], r = Proxy.revocable({}, {});
        r.revoke();
        try { Object.assign(r.proxy, {get a(){ log.push('get'); return 1 }}); print('no') }
        catch (e) { print(e.name, e.message, log.join('+')) }
    ",
        "TypeError Proxy has already been revoked. No more operations are allowed to be performed on it get",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.assign({}, src);
        print(out.a, out.b, log.join(','));
    ",
        "1 2 keys,desc:b,get:b,desc:a,get:a",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return k==='a' ? {value:1,enumerable:true,configurable:true} : undefined },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.assign({}, src);
        print(out.a, out.b, log.join(','));
    ",
        "1 undefined keys,desc:a,get:a,desc:b",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:key===k?2:t[key],enumerable:true,configurable:true} },
            get(t,key){ log.push('get:'+String(key)); return key===k?2:t[key] }
        });
        let out = Object.assign({}, src);
        print(out.a, out[k], log.join(','));
    ",
        "1 2 keys,desc:Symbol(k),get:Symbol(k),desc:a,get:a",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {ownKeys(){ log.push('keys'); pair.revoke(); return ['a'] }});
        try { Object.assign({}, pair.proxy); print('no') }
        catch (e) { print(e.name, e.message, log.join('+')) }
    ",
        "TypeError Proxy has already been revoked. No more operations are allowed to be performed on it keys",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {getOwnPropertyDescriptor(){ log.push('desc'); pair.revoke(); return {value:1,enumerable:true,configurable:true} }});
        try { Object.assign({}, pair.proxy); print('no') }
        catch (e) { print(e.name, e.message, log.join('+')) }
    ",
        "TypeError Proxy has already been revoked. No more operations are allowed to be performed on it desc",
    ),
    (
        r"
        let log = [];
        let p = new Proxy({}, {set(t,k,v){ log.push('set:'+k+'='+v); t[k]=v; return true }});
        let out = Object.assign(p, {a:1, b:2});
        print(out===p, log.join(','), p.a, p.b);
    ",
        "true set:a=1,set:b=2 1 2",
    ),
    (
        r"
        let p = new Proxy({}, {set(){ return false }});
        try { Object.assign(p, {a:1}); print('no') }
        catch (e) { print(e.name, e.message) }
    ",
        "TypeError Proxy object's 'set' trap returned falsy value for property 'a'",
    ),
    (
        r"
        let log = [];
        let p = new Proxy({}, {set(t,k,v){ log.push(k); if(k==='b') throw new RangeError('set'); t[k]=v; return true }});
        try { Object.assign(p, {a:1, b:2, c:3}); print('no') }
        catch (e) { print(e.name, e.message, log.join(','), p.a, p.c===undefined) }
    ",
        "RangeError set a,b 1 true",
    ),
    (
        r"
        let log = [], r = Proxy.revocable({a:1, b:2}, {});
        let p = new Proxy({}, {set(t,k,v){ log.push('set:'+k); t[k]=v; r.revoke(); return true }});
        try { Object.assign(p, r.proxy); print('no') }
        catch (e) { print(e.name, e.message, log.join(','), p.a) }
    ",
        "TypeError Proxy has already been revoked. No more operations are allowed to be performed on it set:a 1",
    ),
    (
        r"
        let p = new Proxy({}, {});
        let out = Object.assign(p, {a:1});
        print(out===p, p.a);
    ",
        "true 1",
    ),
    (
        r"
        let log = [], target = {set x(v){ log.push(v); this.y = v }};
        let p = new Proxy(target, {});
        let out = Object.assign(p, {x:1});
        print(out===p, log.join(','), target.y, p.y);
    ",
        "true 1 1 1",
    ),
];

#[test]
fn object_assign_proxies() {
    check(OBJECT_ASSIGN);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_assign_proxies() {
    differential(OBJECT_ASSIGN);
}

const OBJECT_VALUES: &[(&str, &str)] = &[
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.values(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "2,1|keys,desc:b,get:b,desc:a,get:a",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.entries(src);
        print([JSON.stringify(out), log.join(',')].join('|'));
    ",
        "[[\"b\",2],[\"a\",1]]|keys,desc:b,get:b,desc:a,get:a",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:key===k?2:t[key],enumerable:true,configurable:true} },
            get(t,key){ log.push('get:'+String(key)); return key===k?2:t[key] }
        });
        let out = Object.values(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "1|keys,desc:a,get:a",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:key===k?2:t[key],enumerable:true,configurable:true} },
            get(t,key){ log.push('get:'+String(key)); return key===k?2:t[key] }
        });
        let out = Object.entries(src);
        print([JSON.stringify(out), log.join(',')].join('|'));
    ",
        "[[\"a\",1]]|keys,desc:a,get:a",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return k==='a' ? {value:1,enumerable:true,configurable:true} : undefined },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.values(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "1|keys,desc:a,get:a,desc:b",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:k==='a',configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.entries(src);
        print([JSON.stringify(out), log.join(',')].join('|'));
    ",
        "[[\"a\",1]]|keys,desc:a,get:a,desc:b",
    ),
    (
        r"
        let log = [], pair = Proxy.revocable({x:1, y:2}, {
            ownKeys(){ log.push('keys'); return ['x','y'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); if(k==='x') pair.revoke(); return t[k] }
        });
        try { Object.values(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message, log.join(',')].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|keys,desc:x,get:x",
    ),
    (
        r"
        let pair = Proxy.revocable({x:1}, {});
        pair.revoke();
        try { Object.entries(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it",
    ),
    (
        r"
        try { Object.values(null); print('no') }
        catch (e) { print([e.name, e.message].join('|')) }
    ",
        "TypeError|Object.values requires that input parameter not be null or undefined",
    ),
    (
        r"
        try { Object.entries(undefined); print('no') }
        catch (e) { print([e.name, e.message].join('|')) }
    ",
        "TypeError|Object.entries requires that input parameter not be null or undefined",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {ownKeys(){ log.push('keys'); pair.revoke(); return ['a'] }});
        try { Object.values(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message, log.join('+')].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|keys",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {getOwnPropertyDescriptor(){ log.push('desc'); pair.revoke(); return {value:1,enumerable:true,configurable:true} }});
        try { Object.entries(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message, log.join('+')].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|desc",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({[k]:1}, {
            ownKeys(){ log.push('keys'); return [k] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {value:1,enumerable:true,configurable:true} },
            get(){ log.push('get'); return 1 }
        });
        let out = Object.values(src);
        print([out.length, log.join(',')].join('|'));
    ",
        "0|keys",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({[k]:1}, {
            ownKeys(){ log.push('keys'); return [k] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {value:1,enumerable:true,configurable:true} },
            get(){ log.push('get'); return 1 }
        });
        let out = Object.entries(src);
        print([out.length, log.join(',')].join('|'));
    ",
        "0|keys",
    ),
    (
        r"
        let src = new Proxy({a:1}, {});
        let out = Object.values(src);
        print(out.join(','));
    ",
        "1",
    ),
    (
        r"
        let src = new Proxy({a:1}, {});
        let out = Object.entries(src);
        print(JSON.stringify(out));
    ",
        "[[\"a\",1]]",
    ),
    (
        r"
        let log = [], t = {a:1, b:2};
        let src = new Proxy(t, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); if(k==='a') t.c=3; return t[k] }
        });
        let out = Object.values(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "1,2|keys,desc:a,get:a,desc:b,get:b",
    ),
    (
        r"
        let log = [], t = {a:1, b:2};
        let src = new Proxy(t, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); if(k==='a') delete t.b; return t[k] }
        });
        let out = Object.entries(src);
        print([JSON.stringify(out), log.join(',')].join('|'));
    ",
        "[[\"a\",1],[\"b\",null]]|keys,desc:a,get:a,desc:b,get:b",
    ),
];

#[test]
fn object_values_entries_proxies() {
    check(OBJECT_VALUES);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_values_entries_proxies() {
    differential(OBJECT_VALUES);
}

const OBJECT_KEYS: &[(&str, &str)] = &[
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:true,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.keys(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "b,a|keys,desc:b,desc:a",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:false,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.getOwnPropertyNames(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "b,a|keys",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:1,enumerable:true,configurable:true} },
            get(){ log.push('get'); return 1 }
        });
        let out = Object.keys(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "a|keys,desc:a",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:1,enumerable:true,configurable:true} },
            get(){ log.push('get'); return 1 }
        });
        let out = Object.getOwnPropertyNames(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "a|keys",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:k==='a',configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.keys(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "a|keys,desc:a,desc:b",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],enumerable:false,configurable:true} },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.getOwnPropertyNames(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "a,b|keys",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return k==='a' ? {value:1,enumerable:true,configurable:true} : undefined },
            get(t,k){ log.push('get:'+k); return t[k] }
        });
        let out = Object.keys(src);
        print([out.join(','), log.join(',')].join('|'));
    ",
        "a|keys,desc:a,desc:b",
    ),
    (
        r"
        let pair = Proxy.revocable({a:1}, {});
        pair.revoke();
        try { Object.keys(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it",
    ),
    (
        r"
        let pair = Proxy.revocable({a:1}, {});
        pair.revoke();
        try { Object.getOwnPropertyNames(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {ownKeys(){ log.push('keys'); pair.revoke(); return ['a'] }});
        try { Object.keys(pair.proxy); print('no') }
        catch (e) { print([e.name, e.message, log.join('+')].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|keys",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {ownKeys(){ log.push('keys'); pair.revoke(); return ['a'] }});
        try { print('names', Object.getOwnPropertyNames(pair.proxy).join(',')) }
        catch (e) { print([e.name, e.message, log.join('+')].join('|')) }
    ",
        "names a",
    ),
    (
        r"
        let log = [];
        let pair = Proxy.revocable({a:1}, {getOwnPropertyDescriptor(){ log.push('desc'); pair.revoke(); return {value:1,enumerable:true,configurable:true} }});
        try { print('keys', Object.keys(pair.proxy).join(',')) }
        catch (e) { print([e.name, e.message, log.join('+')].join('|')) }
    ",
        "keys a",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({}, {
            ownKeys(){ log.push('keys'); return [k] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {value:1,enumerable:true,configurable:true} }
        });
        let out = Object.keys(src);
        print([out.length, log.join(',')].join('|'));
    ",
        "0|keys",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({}, {
            ownKeys(){ log.push('keys'); return [k] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {value:1,enumerable:true,configurable:true} }
        });
        let out = Object.getOwnPropertyNames(src);
        print([out.length, log.join(',')].join('|'));
    ",
        "0|keys",
    ),
    (
        r"
        let src = new Proxy({a:1}, {});
        print(Object.keys(src).join(',') + '|' + Object.getOwnPropertyNames(src).join(','));
    ",
        "a|a",
    ),
];

#[test]
fn object_keys_and_names_proxies() {
    check(OBJECT_KEYS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_keys_and_names_proxies() {
    differential(OBJECT_KEYS);
}

const OBJECT_DESCRIPTORS: &[(&str, &str)] = &[
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:t[k],writable:true,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([Object.getOwnPropertyNames(d).join(','), d.a.value, d.b.value, log.join(',')].join('|'));
    ",
        "b,a|1|2|keys,desc:b,desc:a",
    ),
    (
        r"
        let k = Symbol('k'), log = [];
        let src = new Proxy({a:1}, {
            ownKeys(){ log.push('keys'); return [k,'a'] },
            getOwnPropertyDescriptor(t,key){ log.push('desc:'+String(key)); return {value:key===k?2:t[key],writable:true,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src), syms = Object.getOwnPropertySymbols(d);
        print([Object.getOwnPropertyNames(d).join(','), syms.length, syms[0]===k, d[k].value, log.join(',')].join('|'));
    ",
        "a|1|true|2|keys,desc:Symbol(k),desc:a",
    ),
    (
        r"
        let src = new Proxy({}, {
            ownKeys(){ return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ return {value:k,writable:false,enumerable:k==='a',configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([d.a.value,d.a.writable,d.a.enumerable,d.a.configurable,
            d.b.value,d.b.writable,d.b.enumerable,d.b.configurable].join('|'));
    ",
        "a|false|true|true|b|false|false|true",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2}, {
            ownKeys(){ log.push('keys'); return ['a','b'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return k==='a' ? {value:1,writable:true,enumerable:true,configurable:true} : undefined }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([Object.getOwnPropertyNames(d).join(','), d.a.value, log.join(',')].join('|'));
    ",
        "a|1|keys,desc:a,desc:b",
    ),
    (
        r"
        let get = function(){ return 7 }, set = function(){}, log = [];
        let src = new Proxy({}, {
            ownKeys(){ log.push('keys'); return ['a'] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {get:get,set:set,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([d.a.get===get,d.a.set===set,d.a.enumerable,d.a.configurable,log.join(',')].join('|'));
    ",
        "true|true|true|true|keys,desc",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({}, {
            ownKeys(){ log.push('keys'); return ['3','1','b','a'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); return {value:k,writable:true,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([Object.getOwnPropertyNames(d).join(','), log.join(',')].join('|'));
    ",
        "1,3,b,a|keys,desc:3,desc:1,desc:b,desc:a",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({a:1, b:2, c:3}, {
            ownKeys(){ log.push('keys'); return ['a','b','c'] },
            getOwnPropertyDescriptor(t,k){ log.push('desc:'+k); if(k==='b') throw new RangeError('desc'); return {value:t[k],writable:true,enumerable:true,configurable:true} }
        });
        try { Object.getOwnPropertyDescriptors(src); print('no') }
        catch (e) { print([e.name,e.message,log.join(',')].join('|')) }
    ",
        "RangeError|desc|keys,desc:a,desc:b",
    ),
    (
        r"
        let log = [];
        let src = new Proxy({}, {ownKeys(){ log.push('keys'); throw new SyntaxError('keys') }});
        try { Object.getOwnPropertyDescriptors(src); print('no') }
        catch (e) { print([e.name,e.message,log.join(',')].join('|')) }
    ",
        "SyntaxError|keys|keys",
    ),
    (
        r"
        let p = Proxy.revocable({a:1}, {});
        p.revoke();
        try { Object.getOwnPropertyDescriptors(p.proxy); print('no') }
        catch (e) { print([e.name,e.message].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it",
    ),
    (
        r"
        let log = [];
        let p = Proxy.revocable({a:1}, {ownKeys(){ log.push('keys'); p.revoke(); return ['a'] }});
        try { Object.getOwnPropertyDescriptors(p.proxy); print('no') }
        catch (e) { print([e.name,e.message,log.join(',')].join('|')) }
    ",
        "TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|keys",
    ),
    (
        r"
        let log = [];
        let p = Proxy.revocable({a:1}, {getOwnPropertyDescriptor(){ log.push('desc'); p.revoke(); return {value:1,writable:true,enumerable:true,configurable:true} }});
        let d = Object.getOwnPropertyDescriptors(p.proxy);
        print([d.a.value,log.join(',')].join('|'));
    ",
        "1|desc",
    ),
    (
        r"
        let a = Symbol('a'), b = Symbol('b');
        let src = new Proxy({}, {
            ownKeys(){ return [b,'x',a] },
            getOwnPropertyDescriptor(t,k){ return {value:String(k),writable:true,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src), syms = Object.getOwnPropertySymbols(d);
        print([Object.getOwnPropertyNames(d).join(','),syms.length,syms[0]===b,syms[1]===a,d[a].value,d[b].value].join('|'));
    ",
        "x|2|true|true|Symbol(a)|Symbol(b)",
    ),
    (
        r"
        let d = Object.getOwnPropertyDescriptors(new Proxy({a:1}, {}));
        print([Object.getPrototypeOf(d)===Object.prototype,
            Object.getOwnPropertyDescriptor(d,'a').writable,
            Object.getOwnPropertyDescriptor(d,'a').enumerable,
            Object.getOwnPropertyDescriptor(d,'a').configurable].join('|'));
    ",
        "true|true|true|true",
    ),
    (
        r"
        let t = {};
        Object.defineProperty(t, 'a', {value:1, configurable:false});
        let p = new Proxy(t, {getOwnPropertyDescriptor(){ return undefined }});
        try { Object.getOwnPropertyDescriptors(p); print('no') }
        catch (e) { print([e.name,e.message].join('|')) }
    ",
        "TypeError|When the result of 'getOwnPropertyDescriptor' is undefined the target must be configurable",
    ),
    (
        r"
        let src = new Proxy({}, {
            ownKeys(){ return ['__proto__','a'] },
            getOwnPropertyDescriptor(t,k){ return {value:k,writable:true,enumerable:true,configurable:true} }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        let own = Object.getOwnPropertyDescriptor(d, '__proto__');
        print([Object.getOwnPropertyNames(d).join(','), own ? own.value : 'none',
            Object.getPrototypeOf(d)===Object.prototype, d.a.value].join('|'));
    ",
        "__proto__,a|[object Object]|true|a",
    ),
    (
        r"
        let log = [], get = function(){ log.push('get'); return 1 };
        let src = new Proxy({}, {
            ownKeys(){ log.push('keys'); return ['a'] },
            getOwnPropertyDescriptor(){ log.push('desc'); return {get:get,set:undefined,enumerable:true,configurable:true} },
            get(){ log.push('proxy-get'); return 1 }
        });
        let d = Object.getOwnPropertyDescriptors(src);
        print([d.a.get===get,log.join(',')].join('|'));
    ",
        "true|keys,desc",
    ),
];

#[test]
fn object_get_own_property_descriptors_proxies() {
    check(OBJECT_DESCRIPTORS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_get_own_property_descriptors_proxies() {
    differential(OBJECT_DESCRIPTORS);
}

const OBJECT_HAS_OWN: &[(&str, &str)] = &[(
    r#"
    function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
    show('plain-custom', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.hasOwn({a: 1}, key), log.join(',')].join('|'); });
    show('plain-valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [Object.hasOwn({7: 1}, key), log.join(',')].join('|'); });
    show('live-trap', function () { var log = [], p = new Proxy({a: 1}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return {value: t[k], writable: true, enumerable: true, configurable: true}; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.hasOwn(p, key), log.join(',')].join('|'); });
    show('live-symbol', function () { var log = [], k = Symbol('k'), p = new Proxy({[k]: 1}, {getOwnPropertyDescriptor: function (t, key) { log.push('desc:' + String(key)); return {value: 1, writable: true, enumerable: true, configurable: true}; }}); var key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('hook:' + hint); return k; }; return [Object.hasOwn(p, key), log.join(',')].join('|'); });
    show('missing', function () { var log = [], p = new Proxy({}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return undefined; }}); var key = {toString: function () { log.push('key'); return 'x'; }}; return [Object.hasOwn(p, key), log.join(',')].join('|'); });
    show('revoked', function () { var p = Proxy.revocable({a: 1}, {}); p.revoke(); var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.hasOwn(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('null-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.hasOwn(null, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('undefined-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.hasOwn(undefined, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('key-throws', function () { var log = [], key = {toString: function () { log.push('toString'); throw new RangeError('key'); }}; var p = new Proxy({}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); try { Object.hasOwn(p, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('hook-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); var key = {toString: function () { log.push('key'); p.revoke(); return 'a'; }}; try { Object.hasOwn(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('trap-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); p.revoke(); return true; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; try { return [Object.hasOwn(p.proxy, key), log.join(',')].join('|'); } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
    show('symbol-result', function () { var k = Symbol('k'), key = {}; key[Symbol.toPrimitive] = function () { return k; }; var p = new Proxy({[k]: 1}, {}); return Object.hasOwn(p, key); });
    show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { Object.hasOwn({}, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
    show('no-default', function () { try { Object.hasOwn({}, Object.create(null)); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
    show('shadowed', function () { try { Object.hasOwn({'[object Object]': 1}, {toString: 1}); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
    show('shadowed-valueof', function () { var o = {}; o['[object Object]'] = 1; return Object.hasOwn(o, {valueOf: 1}); });
    show('extra', function () { var log = []; function second() { log.push('second'); return 'ignored'; } return [Object.hasOwn({a: 1}, 'a', second()), log.join(',')].join('|'); });
    "#,
    "plain-custom:true|key\n\
     plain-valueof:true|toString,valueOf\n\
     live-trap:true|key,desc:a\n\
     live-symbol:true|hook:string,desc:Symbol(k)\n\
     missing:false|key,desc:x\n\
     revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
     null-target:TypeError|null is not an object (evaluating 'Object.hasOwn(null, key)')|\n\
     undefined-target:TypeError|undefined is not an object (evaluating 'Object.hasOwn(undefined, key)')|\n\
     key-throws:RangeError|key|toString\n\
     hook-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
     trap-revokes:TypeError|result of 'getOwnPropertyDescriptor' call should either be an Object or undefined|key,desc\n\
     symbol-result:true\n\
     object-result:TypeError|Symbol.toPrimitive returned an object\n\
     no-default:TypeError|No default value\n\
     shadowed:TypeError|No default value\n\
     shadowed-valueof:true\n\
     extra:true|second",
)];

#[test]
fn object_has_own_proxies() {
    check(OBJECT_HAS_OWN);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_has_own_proxies() {
    differential(OBJECT_HAS_OWN);
}

const OBJECT_PROPERTY_IS_ENUMERABLE: &[(&str, &str)] = &[
    (
        r#"
        function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
        show('plain-custom', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.prototype.propertyIsEnumerable.call({a: 1}, key), log.join(',')].join('|'); });
        show('plain-valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [Object.prototype.propertyIsEnumerable.call({7: 1}, key), log.join(',')].join('|'); });
        show('live-trap', function () { var log = [], p = new Proxy({a: 1}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return {value: t[k], writable: true, enumerable: true, configurable: true}; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.prototype.propertyIsEnumerable.call(p, key), log.join(',')].join('|'); });
        show('live-symbol', function () { var log = [], k = Symbol('k'), p = new Proxy({[k]: 1}, {getOwnPropertyDescriptor: function (t, key) { log.push('desc:' + String(key)); return {value: 1, writable: true, enumerable: true, configurable: true}; }}); var key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('hook:' + hint); return k; }; return [Object.prototype.propertyIsEnumerable.call(p, key), log.join(',')].join('|'); });
        show('missing', function () { var log = [], p = new Proxy({}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return undefined; }}); var key = {toString: function () { log.push('key'); return 'x'; }}; return [Object.prototype.propertyIsEnumerable.call(p, key), log.join(',')].join('|'); });
        show('nonenum', function () { var o = {}; Object.defineProperty(o, 'x', {value: 1, enumerable: false}); return Object.prototype.propertyIsEnumerable.call(o, 'x'); });
        show('array', function () { var a = [1, 2]; return [Object.prototype.propertyIsEnumerable.call(a, 0), Object.prototype.propertyIsEnumerable.call(a, 'length')].join('|'); });
        show('string', function () { return [Object.prototype.propertyIsEnumerable.call('ab', 0), Object.prototype.propertyIsEnumerable.call('ab', 'length')].join('|'); });
        show('revoked', function () { var p = Proxy.revocable({a: 1}, {}); p.revoke(); var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.propertyIsEnumerable.call(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('null-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.propertyIsEnumerable.call(null, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('undefined-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.propertyIsEnumerable.call(undefined, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('key-throws', function () { var log = [], key = {toString: function () { log.push('toString'); throw new RangeError('key'); }}; var p = new Proxy({}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); try { Object.prototype.propertyIsEnumerable.call(p, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('hook-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); var key = {toString: function () { log.push('key'); p.revoke(); return 'a'; }}; try { Object.prototype.propertyIsEnumerable.call(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('trap-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); p.revoke(); return true; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; try { return [Object.prototype.propertyIsEnumerable.call(p.proxy, key), log.join(',')].join('|'); } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('symbol-result', function () { var k = Symbol('k'), key = {}; key[Symbol.toPrimitive] = function () { return k; }; var p = new Proxy({[k]: 1}, {}); return Object.prototype.propertyIsEnumerable.call(p, key); });
        show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { Object.prototype.propertyIsEnumerable.call({}, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('no-default', function () { try { Object.prototype.propertyIsEnumerable.call({}, Object.create(null)); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('shadowed-valueof', function () { var o = {}; o['[object Object]'] = 1; return Object.prototype.propertyIsEnumerable.call(o, {valueOf: 1}); });
        "#,
        "plain-custom:true|key\n\
         plain-valueof:true|toString,valueOf\n\
         live-trap:true|key,desc:a\n\
         live-symbol:true|hook:string,desc:Symbol(k)\n\
         missing:false|key,desc:x\n\
         nonenum:false\n\
         array:true|false\n\
         string:true|false\n\
         revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
         null-target:TypeError|null is not an object (evaluating 'Object.prototype.propertyIsEnumerable.call(null, key)')|key\n\
         undefined-target:TypeError|undefined is not an object (evaluating 'Object.prototype.propertyIsEnumerable.call(undefined, key)')|key\n\
         key-throws:RangeError|key|toString\n\
         hook-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
         trap-revokes:TypeError|result of 'getOwnPropertyDescriptor' call should either be an Object or undefined|key,desc\n\
         symbol-result:true\n\
         object-result:TypeError|Symbol.toPrimitive returned an object\n\
         no-default:TypeError|No default value\n\
         shadowed-valueof:true",
    ),
    (
        r#"
        var old = Object.prototype.propertyIsEnumerable, log = [];
        Object.prototype.propertyIsEnumerable = function (k) { log.push('shadow:' + k); return 'x'; };
        try {
            print([Object.prototype.propertyIsEnumerable.call({a: 1}, 'a'), log.join(',')].join('|'));
            Object.prototype.propertyIsEnumerable = 1;
            try { Object.prototype.propertyIsEnumerable.call({a: 1}, 'a'); print('no') }
            catch (e) { print(e.name + '|' + e.message) }
        } finally { Object.prototype.propertyIsEnumerable = old; }
        "#,
        "x|shadow:a\nTypeError|Object.prototype.propertyIsEnumerable.call is not a function. (In 'Object.prototype.propertyIsEnumerable.call({a: 1}, 'a')', 'Object.prototype.propertyIsEnumerable.call' is undefined)",
    ),
];

#[test]
fn object_prototype_property_is_enumerable_proxies() {
    check(OBJECT_PROPERTY_IS_ENUMERABLE);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_prototype_property_is_enumerable_proxies() {
    differential(OBJECT_PROPERTY_IS_ENUMERABLE);
}

const OBJECT_HAS_OWN_PROPERTY: &[(&str, &str)] = &[
    (
        r#"
        function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
        show('plain-custom', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.prototype.hasOwnProperty.call({a: 1}, key), log.join(',')].join('|'); });
        show('plain-valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [Object.prototype.hasOwnProperty.call({7: 1}, key), log.join(',')].join('|'); });
        show('live-trap', function () { var log = [], p = new Proxy({a: 1}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return {value: t[k], writable: true, enumerable: true, configurable: true}; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; return [Object.prototype.hasOwnProperty.call(p, key), log.join(',')].join('|'); });
        show('live-symbol', function () { var log = [], k = Symbol('k'), p = new Proxy({[k]: 1}, {getOwnPropertyDescriptor: function (t, key) { log.push('desc:' + String(key)); return {value: 1, writable: true, enumerable: true, configurable: true}; }}); var key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('hook:' + hint); return k; }; return [Object.prototype.hasOwnProperty.call(p, key), log.join(',')].join('|'); });
        show('missing', function () { var log = [], p = new Proxy({}, {getOwnPropertyDescriptor: function (t, k) { log.push('desc:' + String(k)); return undefined; }}); var key = {toString: function () { log.push('key'); return 'x'; }}; return [Object.prototype.hasOwnProperty.call(p, key), log.join(',')].join('|'); });
        show('nonenum', function () { var o = {}; Object.defineProperty(o, 'x', {value: 1, enumerable: false}); return Object.prototype.hasOwnProperty.call(o, 'x'); });
        show('array', function () { var a = [1, 2]; return [Object.prototype.hasOwnProperty.call(a, 0), Object.prototype.hasOwnProperty.call(a, 'length')].join('|'); });
        show('string', function () { return [Object.prototype.hasOwnProperty.call('ab', 0), Object.prototype.hasOwnProperty.call('ab', 'length')].join('|'); });
        show('revoked', function () { var p = Proxy.revocable({a: 1}, {}); p.revoke(); var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.hasOwnProperty.call(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('null-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.hasOwnProperty.call(null, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('undefined-target', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Object.prototype.hasOwnProperty.call(undefined, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('null-throw', function () { var log = [], key = {toString: function () { log.push('key'); throw new RangeError('key'); }}; try { Object.prototype.hasOwnProperty.call(null, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('key-throws', function () { var log = [], key = {toString: function () { log.push('toString'); throw new RangeError('key'); }}; var p = new Proxy({}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); try { Object.prototype.hasOwnProperty.call(p, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('hook-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); return true; }}); var key = {toString: function () { log.push('key'); p.revoke(); return 'a'; }}; try { Object.prototype.hasOwnProperty.call(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('trap-revokes', function () { var log = [], p = Proxy.revocable({a: 1}, {getOwnPropertyDescriptor: function () { log.push('desc'); p.revoke(); return true; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; try { return [Object.prototype.hasOwnProperty.call(p.proxy, key), log.join(',')].join('|'); } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('symbol-result', function () { var k = Symbol('k'), key = {}; key[Symbol.toPrimitive] = function () { return k; }; var p = new Proxy({[k]: 1}, {}); return Object.prototype.hasOwnProperty.call(p, key); });
        show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { Object.prototype.hasOwnProperty.call({}, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('no-default', function () { try { Object.prototype.hasOwnProperty.call({}, Object.create(null)); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('shadowed-valueof', function () { var o = {}; o['[object Object]'] = 1; return Object.prototype.hasOwnProperty.call(o, {valueOf: 1}); });
        "#,
        "plain-custom:true|key\n\
         plain-valueof:true|toString,valueOf\n\
         live-trap:true|key,desc:a\n\
         live-symbol:true|hook:string,desc:Symbol(k)\n\
         missing:false|key,desc:x\n\
         nonenum:true\n\
         array:true|true\n\
         string:true|true\n\
         revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
         null-target:TypeError|null is not an object (evaluating 'Object.prototype.hasOwnProperty.call(null, key)')|key\n\
         undefined-target:TypeError|undefined is not an object (evaluating 'Object.prototype.hasOwnProperty.call(undefined, key)')|key\n\
         null-throw:RangeError|key|key\n\
         key-throws:RangeError|key|toString\n\
         hook-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it|key\n\
         trap-revokes:TypeError|result of 'getOwnPropertyDescriptor' call should either be an Object or undefined|key,desc\n\
         symbol-result:true\n\
         object-result:TypeError|Symbol.toPrimitive returned an object\n\
         no-default:TypeError|No default value\n\
         shadowed-valueof:true",
    ),
    (
        r#"
        var old = Object.prototype.hasOwnProperty, log = [];
        Object.prototype.hasOwnProperty = function (k) { log.push('shadow:' + k); return 'x'; };
        try {
            print([Object.prototype.hasOwnProperty.call({a: 1}, 'a'), log.join(',')].join('|'));
            Object.prototype.hasOwnProperty = 1;
            try { Object.prototype.hasOwnProperty.call({a: 1}, 'a'); print('no') }
            catch (e) { print(e.name + '|' + e.message) }
        } finally { Object.prototype.hasOwnProperty = old; }
        "#,
        "x|shadow:a\nTypeError|Object.prototype.hasOwnProperty.call is not a function. (In 'Object.prototype.hasOwnProperty.call({a: 1}, 'a')', 'Object.prototype.hasOwnProperty.call' is undefined)",
    ),
];

#[test]
fn object_prototype_has_own_property_call_proxies() {
    check(OBJECT_HAS_OWN_PROPERTY);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_prototype_has_own_property_call_proxies() {
    differential(OBJECT_HAS_OWN_PROPERTY);
}

const OBJECT_IS_PROTOTYPE_OF: &[(&str, &str)] = &[
    (
        r#"
        function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
        show('basic', function () { return [Object.prototype.isPrototypeOf.call(Object.prototype, {}), Object.prototype.isPrototypeOf.call({}, {})].join('|'); });
        show('primitive-receiver', function () { return [Object.prototype.isPrototypeOf.call(1, {}), Object.prototype.isPrototypeOf.call('x', {})].join('|'); });
        show('primitive-argument', function () { return [Object.prototype.isPrototypeOf.call(Object.prototype, 1), Object.prototype.isPrototypeOf.call(Object.prototype, 'x')].join('|'); });
        show('null-argument', function () { return Object.prototype.isPrototypeOf.call(Object.prototype, null); });
        show('undefined-argument', function () { return Object.prototype.isPrototypeOf.call(Object.prototype, undefined); });
        show('null-receiver', function () { var log = [], value = {get x(){log.push('get');return 1}}; try { Object.prototype.isPrototypeOf.call(null, value); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
        show('undefined-receiver', function () { try { Object.prototype.isPrototypeOf.call(undefined, {}); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('proxy-trap', function () { var log = [], target = {a: 1}; var p = new Proxy(target, {getPrototypeOf: function (t) { log.push('proto'); return Object.getPrototypeOf(t); }}); return [Object.prototype.isPrototypeOf.call(Object.prototype, p), log.join(',')].join('|'); });
        show('proxy-false', function () { var log = [], p = new Proxy({}, {getPrototypeOf: function () { log.push('proto'); return null; }}); return [Object.prototype.isPrototypeOf.call(Object.prototype, p), log.join(',')].join('|'); });
        show('proxy-throws', function () { var p = new Proxy({}, {getPrototypeOf: function () { throw new RangeError('proto'); }}); try { Object.prototype.isPrototypeOf.call(Object.prototype, p); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('proxy-revoked', function () { var pair = Proxy.revocable({}, {}); pair.revoke(); try { Object.prototype.isPrototypeOf.call(Object.prototype, pair.proxy); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
        show('proxy-deep', function () { var log = [], proto = {p: 1}; var p = new Proxy(Object.create(proto), {getPrototypeOf: function (t) { log.push('proto'); return Object.getPrototypeOf(t); }}); return [Object.prototype.isPrototypeOf.call(proto, p), log.join(',')].join('|'); });
        show('proxy-null', function () { var p = new Proxy({}, {getPrototypeOf: function () { return null; }}); return Object.prototype.isPrototypeOf.call(Object.prototype, p); });
        show('long', function () { var head = {}, p = head; for (var i = 0; i < 1000; i++) { p = Object.create(p); } return [Object.prototype.isPrototypeOf.call(head, p), Object.prototype.isPrototypeOf.call(Object.prototype, p)].join('|'); });
        "#,
        "basic:true|false\n\
         primitive-receiver:false|false\n\
         primitive-argument:false|false\n\
         null-argument:false\n\
         undefined-argument:false\n\
         null-receiver:TypeError|null is not an object (evaluating 'Object.prototype.isPrototypeOf.call(null, value)')|\n\
         undefined-receiver:TypeError|undefined is not an object (evaluating 'Object.prototype.isPrototypeOf.call(undefined, {})')\n\
         proxy-trap:true|proto\n\
         proxy-false:false|proto\n\
         proxy-throws:RangeError|proto\n\
         proxy-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it\n\
         proxy-deep:true|proto\n\
         proxy-null:false\n\
         long:true|true",
    ),
    (
        r#"
        var old = Object.prototype.isPrototypeOf, log = [];
        Object.prototype.isPrototypeOf = function (v) { log.push('shadow'); return 'x'; };
        try {
            print([Object.prototype.isPrototypeOf.call(Object.prototype, {}), log.join(',')].join('|'));
            Object.prototype.isPrototypeOf = 1;
            try { Object.prototype.isPrototypeOf.call(Object.prototype, {}); print('no') }
            catch (e) { print(e.name + '|' + e.message) }
        } finally { delete Object.prototype.isPrototypeOf; Object.prototype.isPrototypeOf = old; }
        "#,
        "x|shadow\nTypeError|Object.prototype.isPrototypeOf.call is not a function. (In 'Object.prototype.isPrototypeOf.call(Object.prototype, {})', 'Object.prototype.isPrototypeOf.call' is undefined)",
    ),
];

#[test]
fn object_prototype_is_prototype_of_call() {
    check(OBJECT_IS_PROTOTYPE_OF);
}

#[test]
fn is_prototype_of_call_stops_a_cycle() {
    let source = "var p = new Proxy({}, {getPrototypeOf: function () { return p; }}); \
        Object.prototype.isPrototypeOf.call(Object.prototype, p)";
    let result = script(source).execute_value(20_000_000);
    assert!(
        matches!(
            result,
            Err(Error::Unsupported {
                opcode: "prototype chain limit",
                ..
            })
        ),
        "{result:?}"
    );
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_object_prototype_is_prototype_of_call() {
    differential(OBJECT_IS_PROTOTYPE_OF);
}

const QUERIES: &[(&str, &str)] = &[
    (
        r#"
        let s=Symbol(),t=Object.create({x:2}); t[s]=4;
        let p=new Proxy(t,{});
        print('x' in p,Reflect.has(p,s),delete p[s],s in p,Reflect.deleteProperty(p,'x'),p.x);
        let h={has(o,k){print(o===t,this===h,k===s);return k===s},
               deleteProperty(o,k){print(o===t,this===h,k);return 0}};
        p=new Proxy(t,h);
        print(Reflect.has(p,s),'x' in p,delete p.x,Reflect.deleteProperty(p,2));
        function strict(){'use strict';delete p.x}
        try{strict()}catch(e){print(e.name)}
"#,
        "true true true false true 2\ntrue true true\ntrue true false\ntrue true x\ntrue true 2\ntrue false false false\ntrue true x\nTypeError",
    ),
    (
        r#"
        let t=Object.preventExtensions({x:1,y:2});
        let h={has(){return false},deleteProperty(){return true}};
        let p=new Proxy(t,h);
        try{print('x' in p)}catch(e){print(e.name)}
        try{Reflect.deleteProperty(p,'x')}catch(e){print(e.name)}
        h.deleteProperty=function(o,k){return delete o[k]};
        print(delete p.x,'x' in p);
        h.has=function(){throw 7};try{Reflect.has(p,'y')}catch(e){print(e)}
        let q=new Proxy(Object.freeze({a:1}),{has(){return 0},deleteProperty(){return 1}});
        try{Reflect.has(q,'a')}catch(e){print(e.name)}
        try{delete q.a}catch(e){print(e.name)}
"#,
        "TypeError\nTypeError\ntrue false\n7\nTypeError\nTypeError",
    ),
    (
        r#"
        let s=Symbol(), t={a:1,b:2,[s]:3};
        Object.defineProperty(t,'hidden',{value:4});
        let h={ownKeys(o){return {length:5,0:s,1:'hidden',2:'b',3:'extra',4:'a'}}};
        let p=new Proxy(t,h);
        let keys=Reflect.ownKeys(p);
        print(keys.length,keys[0]===s, Object.keys(p).join(),Object.getOwnPropertyNames(p).join());
        print(Object.getOwnPropertySymbols(p)[0]===s);
        h.ownKeys=null;
        print(Object.keys(p).join(), Reflect.ownKeys(p)[3]===s);
"#,
        "5 true b,a hidden,b,extra,a\ntrue\na,b true",
    ),
    (
        r#"
        function check(t,list){try {print(Reflect.ownKeys(new Proxy(t,{ownKeys(){return list}})).length)}catch(e){print(e.name)}}
        let s=Symbol('s');
        check({},['a','a']); check({},[s,s]); check({},[s,Symbol('s')]);check({},[3]);check({},null);
        check(Object.freeze({x:1}),[]);check(Object.preventExtensions({x:1}),['x','y']);
        check(Object.preventExtensions({x:1}),[]);
        let p=new Proxy({x:1},{ownKeys(o){delete o.x; Object.preventExtensions(o);return []}});
        print(Reflect.ownKeys(p).length);
"#,
        "TypeError\nTypeError\n2\nTypeError\nTypeError\nTypeError\nTypeError\nTypeError\n0",
    ),
];

#[test]
fn queries() {
    check(QUERIES);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_queries() {
    differential(QUERIES);
}

const PROTOTYPE_TRAPS: &[(&str, &str)] = &[
    (
        r#"
        let t={},p=new Proxy(t,{}),o={x:7};
        print(Reflect.setPrototypeOf(p,o),Object.getPrototypeOf(p)===o,p.x);
        print(Object.setPrototypeOf(p,null)===p,Reflect.getPrototypeOf(p)===null);
        print(Object.isExtensible(p),Object.preventExtensions(p)===p,Reflect.isExtensible(p));
        print(Reflect.setPrototypeOf(p,o),Reflect.preventExtensions(p));
        try{Object.setPrototypeOf(p,1)}catch(e){print(e.name)}
"#,
        "true true 7\ntrue true\ntrue true false\nfalse true\nTypeError",
    ),
    (
        r#"
        let proto={}, t=Object.create(proto);
        let h={getPrototypeOf(o){print(this===h,o===t);return null},setPrototypeOf(o,v){return v===proto},
               isExtensible(o){return Reflect.isExtensible(o)},preventExtensions(o){Object.preventExtensions(o);return 1}};
        let p=new Proxy(t,h);
        print(Reflect.getPrototypeOf(p)===null,Reflect.setPrototypeOf(p,null));
        try{Object.setPrototypeOf(p,null)}catch(e){print(e.name)}
        print(Reflect.isExtensible(p),Object.preventExtensions(p)===p,Object.isExtensible(p));
        try{Object.getPrototypeOf(p)}catch(e){print(e.name)}
        print(Object.setPrototypeOf(p,proto)===p);
        h.setPrototypeOf=function(){return true};
        try{Reflect.setPrototypeOf(p,null)}catch(e){print(e.name)}
"#,
        "true true\ntrue false\nTypeError\ntrue true false\ntrue true\nTypeError\ntrue\nTypeError",
    ),
    (
        r#"
        let h={getPrototypeOf(){return 2},preventExtensions(){return true},isExtensible(){return 0}};
        let p=new Proxy({},h);
        try{Object.getPrototypeOf(p)}catch(e){print(e.name)}
        try{Object.isExtensible(p)}catch(e){print(e.name)}
        try{Reflect.preventExtensions(p)}catch(e){print(e.name)}
        h.preventExtensions=function(){return false};
        print(Reflect.preventExtensions(p));
        try{Object.preventExtensions(p)}catch(e){print(e.name,e.message)}
        h.getPrototypeOf=function(){throw 8};try{Object.getPrototypeOf(p)}catch(e){print(e)}
"#,
        "TypeError\nTypeError\nTypeError\nfalse\nTypeError Unable to prevent extension in Object.preventExtensions\n8",
    ),
];

#[test]
fn prototype_traps() {
    check(PROTOTYPE_TRAPS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_prototype_traps() {
    differential(PROTOTYPE_TRAPS);
}

const DESCRIPTORS: &[(&str, &str)] = &[
    (
        r"
        let t={}, n=0, h={get defineProperty(){print('lookup',n);return function(o,k,d){
            gc();print(k,d.value,n);return Reflect.defineProperty(o,k,d)
        }}};
        let p=new Proxy(t,h), d={get value(){return ++n},configurable:true};
        print(Object.defineProperty(p,'x',d)===p,t.x,n);
        delete h.defineProperty;
        print(Reflect.defineProperty(p,'x',d),t.x,n);
        ",
        "lookup 1\nx 1 1\ntrue 1 1\ntrue 2 2",
    ),
    (
        r#"
        let s=Symbol(), t={}, h={}, p=new Proxy(t,h);
        print(Object.defineProperty(p,s,{value:1,configurable:true})===p,Object.hasOwn(p,s));
        print(Reflect.getOwnPropertyDescriptor(p,s).value,Reflect.defineProperty(p,s,{value:3}),t[s]);
        h.getOwnPropertyDescriptor=function(o,k){
            print(o===t,this===h,k===s);return {configurable:true,value:8}
        };
        let d=Object.getOwnPropertyDescriptor(p,s);
        print(d.value,d.configurable,d.enumerable,d.writable,Object.hasOwn(p,'other'));
        h.defineProperty=function(o,k,d){
            print(o===t,k===s,this===h,Object.keys(d).join());return Reflect.defineProperty(o,k,d)
        };
        print(Reflect.defineProperty(p,s,{value:6,writable:1}),t[s]);
"#,
        "true true\n1 true 3\ntrue true true\ntrue true false\n8 true false false true\ntrue true true value,writable\ntrue 6",
    ),
    (
        r#"
        let t={};Object.defineProperty(t,'x',{value:1,writable:true});
        let h={getOwnPropertyDescriptor(){return {value:1}},defineProperty(){return true}};
        let p=new Proxy(t,h);
        try{Object.hasOwn(p,'x')}catch(e){print(e.name)}
        try{Reflect.defineProperty(p,'x',{writable:false})}catch(e){print(e.name)}
        try{Reflect.defineProperty(p,'y',{configurable:false})}catch(e){print(e.name)}
        Object.preventExtensions(t);
        try{Reflect.defineProperty(p,'y',{value:1})}catch(e){print(e.name)}
        h.getOwnPropertyDescriptor=function(){};
        try{Reflect.getOwnPropertyDescriptor(p,'x')}catch(e){print(e.name)}
        print(Object.hasOwn(p,'y'));
"#,
        "TypeError\nTypeError\nTypeError\nTypeError\nTypeError\nfalse",
    ),
    (
        r#"
        let t=Object.freeze({x:-0, y:NaN});
        let p=new Proxy(t,{defineProperty(o,k,d){d.value=-0;gc();return true},
            getOwnPropertyDescriptor(o,k){return {value:o[k],enumerable:true}}});
        print(Reflect.defineProperty(p,'y',{value:NaN}),Object.is(Reflect.getOwnPropertyDescriptor(p,'x').value,-0));
        try{Object.defineProperty(p,'x',{value:0})}catch(e){print(e.name)}
        let f=function(){return 4};
        let q=new Proxy({},{getOwnPropertyDescriptor(){return {configurable:true,get:f}},defineProperty(){return false}});
        let d=Object.getOwnPropertyDescriptor(q,'x');
        print(d.get===f,d.set,d.enumerable,Reflect.defineProperty(q,'x',{}));
        try{Object.defineProperty(q,'x',{})}catch(e){print(e.name)}
"#,
        "true true\nTypeError\ntrue undefined false false\nTypeError",
    ),
    (
        r#"
        let p=new Proxy({x:2},{getOwnPropertyDescriptor(t,k){return 1},defineProperty(){throw 8}});
        try {Reflect.getOwnPropertyDescriptor(p,'x')}catch(e){print(e.name)}
        try {Reflect.defineProperty(p,'x',{value:2})}catch(e){print(e)}
        try {Reflect.defineProperty(p,'x',{value:2,get:1})}catch(e){print(e.name)}
"#,
        "TypeError\n8\nTypeError",
    ),
];

#[test]
fn descriptors() {
    check(DESCRIPTORS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_descriptors() {
    differential(DESCRIPTORS);
}

const CALLS: &[(&str, &str)] = &[
    (
        r"
        function F(a){this.x=a;return this}
        let p=new Proxy(F,{});let r={};
        print(p.call(r,2)===r,r.x,p.apply(r,[4])===r,r.x);
        let x=new p(7);print(x instanceof p,x instanceof F,new Proxy(x,{}) instanceof p);
    ",
        "true 2 true 4\ntrue true true",
    ),
    (
        r#"
        function add(a,b){'use strict';return this.x+a+b}
        let obj={x:3}, saved;
        let h={apply(t,r,args){
            print(t===add,this===h,r===obj,Array.isArray(args),args.length);
            saved=args;args[0]++;return Reflect.apply(t,r,args)
        }};
        let p=new Proxy(add,h);obj.f=p;let list=[4,5];
        print(typeof p,obj.f(1,2),Reflect.apply(p,obj,list),list[0],saved===list);
        h.apply=null;gc();print(obj.f(1,2),Reflect.apply(p,obj,{length:2,0:1,1:2}));
"#,
        "true true true true 2\ntrue true true true 2\nfunction 7 13 4 false\n6 6",
    ),
    (
        r#"
        function C(x){this.x=x;this.n=new.target}
        function D(){}
        let h={construct(t,args,n){print(this===h,t===C,n===p,args.length);return Reflect.construct(t,args,n)}};
        let p=new Proxy(C,h);
        let a=new p(4),b=Reflect.construct(p,[7],D);
        print(a.x,a.n===p,a instanceof C,b.x,b.n===D,b instanceof D);
        h.construct=null;let c=new p(5);
        print(c.x,c.n===p,Object.getPrototypeOf(c)===C.prototype);
"#,
        "true true true 1\ntrue true false 1\n4 true true 7 true true\n5 true true",
    ),
    (
        r#"
        let proto={};
        function C(x){try{this.x=x;this.n=new.target}catch(e){print('wrong catch')}}
        let p=new Proxy(C,{get(t,k,r){print(k,r===p);gc();return proto}});
        let a=new p(9);
        print(a.x,a.n===p,Object.getPrototypeOf(a)===proto);
        let q=new Proxy(C,{get(){throw 11}});
        try{new q(1)}catch(e){print(e)}
        let r=new Proxy(C,{construct(){return 3}});
        try{new r()}catch(e){print(e.name)}
"#,
        "prototype true\n9 true true\n11\nTypeError",
    ),
    (
        r#"
        let h={apply(t,r,a){print(r===undefined,a.length);throw 8}};
        let q=Proxy.revocable(function(a){return a},h),p=q.proxy;
        try{p(3)}catch(e){print(e)}
        q.revoke(); print(typeof p);
        try{p()}catch(e){print(e.name)}
        try{new p()}catch(e){print(e.name)}
        let f=new Proxy(()=>1,{construct(){print('wrong');return {}}});
        try{new f()}catch(e){print(e.name)}
        let bad=new Proxy({},{apply(){print('wrong')}});
        try{Reflect.apply(bad,null,[])}catch(e){print(e.name)}
"#,
        "true 1\n8\nfunction\nTypeError\nTypeError\nTypeError\nTypeError",
    ),
];

#[test]
fn calls() {
    check(CALLS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_calls() {
    differential(CALLS);
}

const ENUMERATION: &[(&str, &str)] = &[
    (
        r#"
        let s=Symbol(),log='',t={x:1,y:2,[s]:3};
        let h={ownKeys(){log+='k';return ['y',s,'x','extra']},
            getOwnPropertyDescriptor(o,k){log+='d';return {enumerable:k!=='x',configurable:true}},
            get(o,k,r){log+='g';return o[k]}};
        let p=new Proxy(t,h);
        print(Object.keys(p).join(),log);log='';
        print(Object.values(p).join(),log);log='';
        let copy={...p};print(copy.y,copy[s],copy.x,log);log='';
        print(Object.entries(p).length,log);
"#,
        "y,extra kddd\n2, kdgddg\n2 3 undefined kdgdgddg\n2 kdgddg",
    ),
    (
        r#"
        let h={getOwnPropertyDescriptor(t,k){
            if(k==='x')return {value:1,configurable:true,enumerable:false};
            if(k==='y')throw 6;
        }};
        let p=new Proxy({x:1,y:2},h);
        print(p.hasOwnProperty('x'),p.propertyIsEnumerable('x'));
        try{Object.keys(p)}catch(e){print(e)}
        let pair=Proxy.revocable({x:1},{ownKeys(){pair.revoke();return ['x']}});
        try{Object.values(pair.proxy)}catch(e){print(e.name)}
"#,
        "true false\n6\nTypeError",
    ),
];

#[test]
fn enumeration() {
    check(ENUMERATION);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_enumeration() {
    differential(ENUMERATION);
}

const RECEIVER_TRAPS: &[(&str, &str)] = &[
    (
        r#"
        let t={x:1},log='',s=Symbol();
        let p=new Proxy(t,{
            set(o,k,v,r){log+='s';return Reflect.set(o,k,v,r)},
            getOwnPropertyDescriptor(o,k){log+='d';gc();return Reflect.getOwnPropertyDescriptor(o,k)},
            defineProperty(o,k,d){log+='f';print(Object.keys(d).join());return Reflect.defineProperty(o,k,d)}
        });
        print(p.x=4,t.x,log);log='';
        print(Reflect.set(p,s,8),t[s],log);
"#,
        "value\n4 4 sdf\nvalue,writable,enumerable,configurable\ntrue 8 sdf",
    ),
    (
        r#"
        let t={},h={getOwnPropertyDescriptor(o,k){return {value:1,configurable:true}},
                    defineProperty(){throw 7}};
        let p=new Proxy(t,h);
        print(Reflect.set(p,'x',3),p.x=3);
        function strict(){'use strict';p.x=2}
        try{strict()}catch(e){print(e.name)}
        h.getOwnPropertyDescriptor=function(){};
        try{p.x=1}catch(e){print(e)}
        h.defineProperty=function(){return false};
        print(Reflect.set(p,'x',1));
        try{strict()}catch(e){print(e.name)}
"#,
        "false 3\nTypeError\n7\nfalse\nTypeError",
    ),
    (
        r#"
        let t={x:1},h={defineProperty(o,k,d){return Reflect.defineProperty(o,k,d)}};
        let p=new Proxy(t,h),base={x:7,set y(v){print(this===p,v)}};
        print(Reflect.set(base,'x',4,p),p.x,base.x);
        h.getOwnPropertyDescriptor=function(){throw 'no'};
        print(Reflect.set(base,'y',9,p));
        let q=Proxy.revocable({},{getOwnPropertyDescriptor(){q.revoke()}});
        try{q.proxy.a=3}catch(e){print(e.name)}
"#,
        "true 4 7\ntrue 9\ntrue\nTypeError",
    ),
];

#[test]
fn receiver_traps() {
    check(RECEIVER_TRAPS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_receiver_traps() {
    differential(RECEIVER_TRAPS);
}

const TRAP_LOOKUP: &[(&str, &str)] = &[
    (
        r#"
        let n=0;
        let h=Object.create({get get(){
            let i=++n;print(this===h,arguments.length);
            return function(t,k,r){gc();print(this===h,r===p);return t[k]+i}
        }});
        let p=new Proxy({x:5},h);
        print(p.x,Reflect.get(p,'x'));
        let pair=Proxy.revocable({x:9},{get get(){pair.revoke();return function(t,k){return t[k]}}});
        print(pair.proxy.x);try{pair.proxy.x}catch(e){print(e.name)}
"#,
        "true 0\ntrue true\ntrue 0\ntrue true\n6 7\n9\nTypeError",
    ),
    (
        r#"
        let t={get x(){return this.y},set x(v){this.y=v}};
        let p=new Proxy(t,{get get(){return null},get set(){},
            get has(){return 4},get deleteProperty(){throw 6},get ownKeys(){return undefined}});
        print(Reflect.set(p,'x',3),p.x,Object.keys(p).join());
        try{'x' in p}catch(e){print(e.name)}
        try{delete p.y}catch(e){print(e)}
"#,
        "true 3 x,y\nTypeError\n6",
    ),
    (
        r#"
        function F(x){if(new.target){this.x=x;this.n=new.target}else{return x+2}}
        let p=new Proxy(F,{get construct(){return null},get apply(){return undefined}});
        let o = new p(4);
        print(o.x,o.n===p,p(3));
        let q=new Proxy(F,{get construct(){return function(t,a,n){return {x:a[0]}}}});
        print(new q(7).x);
"#,
        "4 true 5\n7",
    ),
];

#[test]
fn trap_lookup() {
    check(TRAP_LOOKUP);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_trap_lookup() {
    differential(TRAP_LOOKUP);
}

const CONSTRUCTOR_VALUES: &[(&str, &str)] = &[
    (
        r#"
        let C=Proxy, revoke=C.revocable;
        print(typeof C,C===globalThis.Proxy,C.name,C.length,C.prototype);
        print(typeof revoke,revoke.name,revoke.length,Object.keys(C).length);
        let p=Reflect.construct(C,[{x:2},{}]);let q=revoke(p.x===2?{x:3}:{},{});
        gc();print(p.x,q.proxy.x,new C({x:4},{}).x);
        try{new revoke({},{})}catch(e){print(e.name)}
"#,
        "function true Proxy 2 undefined\nfunction revocable 2 0\n2 3 4\nTypeError",
    ),
    (
        r#"
        let C=Proxy;
        function local(Proxy){return new Proxy().x}
        print(local(function(){this.x=2}));
        let save=Proxy.revocable;
        Proxy.revocable=function(){return 5};
        print(Proxy.revocable(),C.revocable());
        C.revocable=save;
        print(Proxy.revocable({a:2},{}).proxy.a);
"#,
        "2\n5 5\n2",
    ),
];

#[test]
fn constructor_values() {
    check(CONSTRUCTOR_VALUES);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_constructor_values() {
    differential(CONSTRUCTOR_VALUES);
}

const ARRAY_TARGETS: &[(&str, &str)] = &[
    (
        r#"
        let a=[1,,3],p=new Proxy(a,{});
        print(Array.isArray(p),p.length,p[2],1 in p,Reflect.ownKeys(p).join());
        p[4]=7;print(a.length,p[4],delete p[0],Object.keys(p).join());
        p.length=2; print(a.length,p[2],p[4],Reflect.deleteProperty(p,'length'));
        try{p.length=-1}catch(e){print(e.name)}
"#,
        "true 3 3 false 0,2,length\n5 7 true 2,4\n2 undefined undefined false\nRangeError",
    ),
    (
        r#"
        let a=[1,2],log='';
        function h(){}
        h.set=function(t,k,v,r){log+='s'+k;return Reflect.set(t,k,v,r)};
        h.defineProperty=function(t,k,d){log+='f'+k;return Reflect.defineProperty(t,k,d)};
        let p=new Proxy(a,h);p[2]=4;print(log,p.length);
        h.ownKeys=function(){return ['2']};
        try{Object.keys(p)}catch(e){print(e.name)}
        let q=Proxy.revocable(a,{get(){throw 4}});
        print(Array.isArray(q.proxy));q.revoke();try{Array.isArray(q.proxy)}catch(e){print(e.name)}
"#,
        "s2f2 3\nTypeError\ntrue\nTypeError",
    ),
];

#[test]
fn array_targets() {
    check(ARRAY_TARGETS);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_array_targets() {
    differential(ARRAY_TARGETS);
}

const INTEGRITY: &[(&str, &str)] = &[
    (
        r#"
        let t={x:1,get y(){return 2}},log='';
        let h={preventExtensions(o){log+='p';return Reflect.preventExtensions(o)},
            isExtensible(o){log+='e';return Reflect.isExtensible(o)},
            ownKeys(o){log+='k';return Reflect.ownKeys(o)},
            getOwnPropertyDescriptor(o,k){log+='g';return Reflect.getOwnPropertyDescriptor(o,k)},
            defineProperty(o,k,d){log+='d';print(Object.keys(d).join());return Reflect.defineProperty(o,k,d)}
        };
        let p=new Proxy(t,h);
        print(Object.isSealed(p),log);log='';
        print(Object.freeze(p)===p,log);log='';
        print(Object.isFrozen(p),log,Reflect.set(p,'x',3),p.x);
"#,
        "false e\nwritable,configurable\nconfigurable\ntrue pkgdgd\ntrue ekgg false 1",
    ),
    (
        r#"
        let s=Symbol(),t={x:1,[s]:2};
        let p=new Proxy(t,{});
        print(Object.seal(p)===p,Object.isSealed(p),Object.isFrozen(p));
        let d=Object.getOwnPropertyDescriptors(p);
        print(d.x.value,d[s].value,d.x.configurable,d[s].writable);
        let q=new Proxy({x:1},{defineProperty(){return true}});
        try{Object.freeze(q)}catch(e){print(e.name)}
        let bad=new Proxy({x:1},{ownKeys(){throw 6}});
        try{Object.seal(bad)}catch(e){print(e)}
"#,
        "true true false\n1 2 false true\nTypeError\n6",
    ),
];

#[test]
fn integrity() {
    check(INTEGRITY);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_integrity() {
    differential(INTEGRITY);
}
