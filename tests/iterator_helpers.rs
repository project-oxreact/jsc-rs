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
