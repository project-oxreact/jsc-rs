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
const FROM: &[(&str, &str)] = &[
    (
        "let x=[2].values();delete Iterator.prototype.map;try{x.map(v=>v)}catch(e){print(e instanceof TypeError)}x.map=()=>4;print(x.map());x.join=()=>3;print(x.join())",
        "true\n4\n3",
    ),
    (
        "let p=Iterator.prototype;let d=Object.getOwnPropertyDescriptor(p,'constructor');let a=new Proxy({},{getOwnPropertyDescriptor(t,k){print('get',k)},defineProperty(t,k,v){print('define',k,v.value,v.enumerable);return true}});d.set.call(a,7);let w=Iterator.from({next(){return {done:true}}});print(Object.prototype.toString.call(w));",
        "get constructor\ndefine constructor 7 true\n[object Iterator]",
    ),
    (
        "let p=Iterator.prototype; print(p[Symbol.iterator].name,p[Symbol.iterator].length);let a=[1].values();for(let k of ['constructor',Symbol.toStringTag]){let d=Object.getOwnPropertyDescriptor(p,k);print(d.get.length,d.set.length,d.get.call({})===p[k]);try{d.set.call(p,2)}catch(e){print(e instanceof TypeError)}d.set.call(a,42);print(a[k],Object.getOwnPropertyDescriptor(a,k).enumerable)}",
        "[Symbol.iterator] 0\n0 1 true\ntrue\n42 true\n0 1 true\ntrue\n42 true",
    ),
    (
        "let d=Object.getOwnPropertyDescriptor(Iterator.prototype,'constructor');for(let x of [1,Object.preventExtensions({}),{set constructor(v){throw v}}])try{d.set.call(x,4)}catch(e){print(e===4||e instanceof TypeError)};let o=Object.create(Iterator.prototype);o.constructor=5;print(o.constructor,o instanceof Iterator);",
        "true\ntrue\ntrue\n5 true",
    ),
    (
        "let I=Iterator;let p=I.prototype;let f=I.from;let x=new Proxy({get next(){print('next');return ()=>({done:true})}},{getPrototypeOf(){print('proto');return p}});Iterator=1;print(f(x)===x,p.constructor===I,Iterator);",
        "next\nproto\ntrue true 1",
    ),
    (
        "let mapped;for(let i=0;i<2;i++)mapped=new Array(20).fill(0).values().map((_,c)=>c).toArray();print(mapped.length,mapped.every((x,i)=>x===i))",
        "20 true",
    ),
    (
        "print(typeof Iterator,Iterator.length,Iterator.from.name,Iterator.from.length,Iterator.prototype.constructor===Iterator);try{new Iterator()}catch(e){print(e instanceof TypeError)} class I extends Iterator{} let i=new I(); print(i instanceof Iterator,i[Symbol.iterator]()===i,Iterator.from(i)===i);",
        "function 0 from 1 true\ntrue\ntrue true true",
    ),
    (
        "let from=Iterator.from; for(let x of [[2].values(),new Set([4]).values(),new Map().entries(),(function*(){yield 1})()])print(from(x)===x,x instanceof Iterator); print([...from('🐈ab')].join(':'))",
        "true true\ntrue true\ntrue true\ntrue true\n🐈:a:b",
    ),
    (
        "let log='';let obj={get [Symbol.iterator](){log+='i';return function(){log+='I';return this}},get next(){log+='n';return function(){print(this===obj,arguments.length);return 42}}, get return(){log+='r';return function(){print(this===obj,arguments.length);return 5}}};let w=Iterator.from(obj);print(log,w instanceof Iterator,w!==obj);delete obj.next;print(w.next(1),w.return(2),log);delete obj.return;print(w.return().done);",
        "iIn true true\ntrue 0\ntrue 0\n42 5 iInr\ntrue",
    ),
    (
        "for(let x of [null,0,true,{[Symbol.iterator](){return 5}},{[Symbol.iterator]:1}])try{Iterator.from(x)}catch(e){print(e instanceof TypeError)} let w=Iterator.from({});try{w.next.call({})}catch(e){print(e instanceof TypeError)}",
        "true\ntrue\ntrue\ntrue\ntrue\ntrue",
    ),
];
#[test]
fn iterator_and_wrappers() {
    check(FROM, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_wrappers() {
    check(FROM, true)
}
const TERMINAL: &[(&str, &str)] = &[
    (
        "for(let k of ['forEach','toArray','every'])try{Iterator.prototype[k].call({},()=>true)}catch(e){print(e.message)}",
        "Type error\nType error\nundefined is not a function",
    ),
    (
        "let s=new Set([1,2,3,4,5]);let it=s.values();it.next();it.forEach(v=>{gc();print(v,it.next().value)});print(it.next().done);let a=[1,2];Object.defineProperty(a,0,{get(){gc();return 8}});print(a.entries().toArray().join(':'))",
        "2 3\n4 5\ntrue\n0,8:1,2",
    ),
    (
        "print([2,3].values().reduce((a,b,i)=>a+b+i), [].values().reduce(()=>1,undefined));try{[].values().reduce(()=>1)}catch(e){print(e instanceof TypeError)} print([2,3].values().reduce((a,b,i)=>a+b+i,4));",
        "6 undefined\ntrue\n10",
    ),
    (
        "let m=new Map([[2,'a'],[3,'b']]);print(m.entries().toArray().join(':'));let s=new Set([4,5]);print(s.values().forEach(function(v,i){'use strict';print(v,i,this===undefined,arguments.length)})); print([...s].values().find(x=>x>4),m.keys().some(x=>x>2),m.keys().every(x=>x>2));",
        "2,a:3,b\n4 0 true 2\n5 1 true 2\nundefined\n5 true false",
    ),
    (
        "let it={i:0,get next(){print('next');return function(){return {value:this.i++,done:this.i>3}}},get return(){print('return');throw 8}};for(let k of ['some','every','find','forEach','reduce']){it.i=0;try{Iterator.prototype[k].call(it,()=>{throw 4})}catch(e){print(e)}}try{Iterator.prototype.some.call(it,null)}catch(e){print(e instanceof TypeError)}",
        "next\nreturn\n4\nnext\nreturn\n4\nnext\nreturn\n4\nnext\nreturn\n4\nnext\nreturn\n4\nreturn\ntrue",
    ),
    (
        "function* g(){try{yield 2;yield 4}finally{print('closed')}}print(g().some(v=>v===2),g().every(v=>v<1),g().find(v=>v===2)); print(g().toArray().join(','))",
        "closed\nclosed\nclosed\ntrue false 2\nclosed\n2,4",
    ),
    (
        "let it={get next(){print('get');return function(){return {get done(){throw 5}}}},return(){print('closed')}};try{Iterator.prototype.find.call(it,()=>true)}catch(e){print(e)};try{Iterator.prototype.every.call({next(){return {value:1}},return(){return 0}},()=>false)}catch(e){print(e instanceof TypeError)}",
        "get\n5\ntrue",
    ),
];
#[test]
fn terminal_consumers() {
    check(TERMINAL, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_terminal() {
    check(TERMINAL, true)
}
const LAZY: &[(&str, &str)] = &[
    (
        "let a=[1,2,3,4].values().map((x,i)=>x+i).filter((x,i)=>i%2===0).drop(1).take(1);print(a instanceof Iterator,a[Symbol.iterator]()===a,Object.prototype.toString.call(a));print(a.next(99).value,a.next().done,a.return(8).value);print(Iterator.from('a🐈').map(x=>x+x).toArray().join(':'))",
        "true true [object Iterator Helper]\n5 true undefined\naa:🐈🐈",
    ),
    (
        "let it={i:0,get next(){print('next');return function(){let i=this.i++;return {done:i===3,get value(){print('value',i);return i}}}},return(){print('return',arguments.length);return {}}};let h=Iterator.prototype.drop.call(it,{valueOf(){print('limit');return 1.9}}).take(1);delete it.next;print(h.next().value);print(h.next().done,h.next().done);",
        "limit\nnext\nvalue 1\n1\nreturn 0\ntrue true",
    ),
    (
        "for(let k of ['take','drop'])for(let v of [NaN,-1,9007199254740992,{valueOf(){throw 5}}]){let it={get next(){throw 7},get return(){print('close');throw 6}};try{Iterator.prototype[k].call(it,v)}catch(e){print(e===5||e instanceof RangeError)}}",
        "close\ntrue\nclose\ntrue\nclose\ntrue\nclose\ntrue\nclose\ntrue\nclose\ntrue\nclose\ntrue\nclose\ntrue",
    ),
    (
        "function make(){let h;let i={next(){return {value:8}},return(){try{print('reenter',h.next().done)}catch(e){print(e.message)}return {}}};h=Iterator.prototype.map.call(i,x=>{gc();try{h.return()}catch(e){print(e.message)}return x});return h}let a=make();print(a.return().done);let b=make();fullGC();print(b.next().value);print(b.return().done,b.next().done)",
        "reenter true\ntrue\nGenerator is executing\n8\nGenerator is executing\ntrue true",
    ),
    (
        "let it={next(){return {value:2}},return(){print('close');throw 9}};let h=Iterator.prototype.filter.call(it,x=>{throw 6});try{h.next()}catch(e){print(e,h.next().done)}let t=Iterator.prototype.take.call(it,0);try{t.next()}catch(e){print(e,t.next().done)};let a=[1].values().map(x=>x);for(let k of ['next','return'])try{a[k].call({})}catch(e){print(e instanceof TypeError)}",
        "close\n6 true\nclose\n9 true\ntrue\ntrue",
    ),
    (
        "function* g(){try{yield 2;yield 4}finally{print('close')}}let h=g().map(x=>x+1);for(let a of h){print(a);break}print(h.next().done);print(new Set([2,3]).values().take(Infinity).drop(-0.5).toArray().join())",
        "3\nclose\ntrue\n2,3",
    ),
];
#[test]
fn lazy_helpers() {
    check(LAZY, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_lazy() {
    check(LAZY, true)
}
const FLAT: &[(&str, &str)] = &[
    (
        "let h=[2,3,4].values().flatMap((x,i)=>i===1?[]:[x,i]);print(h.next().value);fullGC();print(h.toArray().join(','),h.next().done);print(Array.from(new Map([[1,2],[3,4]]).entries().flatMap(x=>x)).join(':'))",
        "2\n0,4,2 true\n1:2:3:4",
    ),
    (
        "function* g(n){try{yield n;yield n+1}finally{print('close',n)}}let h=g(1).flatMap((v,i)=>g(v+5));print(h.next().value);gc();print(h.return(7).value,h.next().done)",
        "6\nclose 6\nclose 1\nundefined true",
    ),
    (
        "function make(n){return {next(){return {value:n}},get return(){gc();print('get',n);return function(){print(n,arguments.length);throw n}}}}let h=Iterator.prototype.flatMap.call(make(1),()=>make(2));print(h.next().value);try{h.return()}catch(e){print('threw',e,h.next().done)}",
        "2\nget 2\n2 0\nget 1\n1 0\nthrew 2 true",
    ),
    (
        "let a={next(){return {value:1}},return(){print('outer');throw 8}};for(let f of [()=>({next(){return {get value(){throw 2}}},return(){print('inner')}}),()=>({get next(){throw 3}}),()=>({get [Symbol.iterator](){throw 4}}),()=>'abc']){let h=Iterator.prototype.flatMap.call(a,f);try{h.next()}catch(e){print(e instanceof TypeError?5:e,h.next().done)}}",
        "outer\n2 true\nouter\n3 true\nouter\n4 true\nouter\n5 true",
    ),
    (
        "function make(){let h=[1].values().flatMap(function(x,i){let j=0;return {get next(){print('next');return function(){gc();try{h.next()}catch(e){print(e.message)}return {done:j===2,value:x+i+j++}}}}});return h}let h=make();print(h.next().value);fullGC();print(h.next().value,h.next().done)",
        "next\nGenerator is executing\n1\nGenerator is executing\nGenerator is executing\n2 true",
    ),
];
#[test]
fn flattening() {
    check(FLAT, false)
}
#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn live_flattening() {
    check(FLAT, true)
}

const LIMITS: &[&str] = &[
    "let a=new Array(12).fill(1);a.values().map(x=>{print(x);return x}).filter(()=>false).next();17",
    "let a=new Array(12).fill(1);a.values().flatMap(x=>{print(x);return []}).next();17",
    "let it=new Array(12).fill(1).values();it.forEach(x=>{print(x);for(let j=0;j<4;j++)x+=j});17",
];
#[test]
fn shared_budget() {
    for source in LIMITS {
        let code = script(source);
        let mut seen = 0;
        let result = code.execute_value_with_output(600, |_| seen += 1);
        assert!(
            matches!(result, Err(jsc_rs::interpreter::Error::BudgetExceeded(_))),
            "{source} {result:?}"
        );
        assert!((1..12).contains(&seen), "{source} {seen}");
        let mut count = 0;
        assert_eq!(
            code.execute_value_with_output(30000, |_| count += 1)
                .unwrap()
                .to_number(),
            17.
        );
        assert_eq!(count, 12);
    }
}
#[cfg(feature = "baseline-jit")]
#[test]
fn opt_in_baseline_preserves_suspensions_and_limits() {
    use jsc_rs::baseline::execute_script_with_baseline_and_output;
    for &(source, expected) in FROM.iter().chain(TERMINAL).chain(LAZY).chain(FLAT) {
        let mut lines = Vec::new();
        execute_script_with_baseline_and_output(&script(source), 200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
    for source in LIMITS {
        let mut observed = 0;
        let result =
            execute_script_with_baseline_and_output(&script(source), 600, |_| observed += 1);
        assert!(matches!(
            result,
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
        ));
        assert!((1..12).contains(&observed), "{observed}");
    }
}
#[test]
fn proposal_methods_advance_the_iterator_instead_of_using_array_methods() {
    // Array.prototype.join over an iterator would yield "" and leave it unread.
    for (source, expected) in [
        (
            "var i=[1,2].values(); print(i.join(), i.next().done)",
            "1,2 true",
        ),
        (
            "var i=[1,2].values(); print(i.includes(1), i.next().done)",
            "true false",
        ),
        (
            "print(typeof Iterator.zipKeyed, typeof Iterator.concat)",
            "function function",
        ),
    ] {
        let mut lines = Vec::new();
        script(source)
            .execute_value_with_output(20_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
        assert_eq!(lines.join("\n"), expected, "{source}");
    }
}
