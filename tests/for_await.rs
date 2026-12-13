// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::{self, compile};
use jsc_rs::parser::{self, StmtKind};
use std::{env, path::PathBuf, process::Command};

const SYNTAX: &[(&str, bool)] = &[
    ("async function f(){for await (const x of xs) break}", true),
    ("async x=>{for await (let [a,b] of await x)continue}", true),
    ("(async function(){for\nawait (var {x} of (a,b)) {}})", true),
    ("class C{async f(){for await(this.x of xs){}}}", true),
    ("({async f(){for await(async of xs){}}})", true),
    ("async function* f(){for await(x of xs)yield x}", true),
    (
        "async function f(){for await (var x of y) for await(const z of x){}}",
        true,
    ),
    ("for await (x of xs);", false),
    ("function f(){for await(x of xs){}}", false),
    ("function* g(){for await(x of xs){}}", false),
    (
        "async function f(){function g(){for await(x of xs){}}}",
        false,
    ),
    (
        "async function f(){let g=()=>{for await(x of xs){}}}",
        false,
    ),
    (
        "async function f(){class C{static{for await(x of xs){}}}}",
        false,
    ),
    ("async function f(){for await (x in xs);}", false),
    ("async function f(){for await (var x in xs);}", false),
    ("async function f(){for await (;;);}", false),
    ("async function f(){for await (let x=1 of xs);}", false),
    ("async function f(){for await (var x,y of xs);}", false),
    ("async function f(){for await (let x of a,b);}", false),
    ("async function f(){for await (let of xs);}", false),
    ("async function f(){for await (const await of xs);}", false),
    ("async function f(){for (async of xs);}", false),
    ("async function f(){for await (x+1 of xs);}", false),
];

fn valid(source: &str) -> bool {
    parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok()
}

#[test]
fn async_loop_grammar() {
    for &(source, expected) in SYNTAX {
        assert_eq!(valid(source), expected, "{source}");
    }
    let p = parser::parse(&SYNTAX[0].0.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        p.stmt(p.functions[0].body[0]).kind,
        StmtKind::ForAwaitOf { .. }
    ));
}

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

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_grammar() {
    let mut checks = String::new();
    let mut expected = vec![];
    for &(source, _) in SYNTAX {
        checks.push_str(&format!(
            "try{{new Function({source:?});print(true)}}catch(e){{print(false)}}\n"
        ));
        expected.push(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>())
                .is_ok()
                .to_string(),
        );
    }
    assert_eq!(native(&checks), expected.join("\n"));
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

const ASYNC_PROTOCOL: &[(&str, &str)] = &[
    (
        "let n=0;let it={get next(){print('get next');return function(){
         print('next',this===it,arguments.length);n++;return Promise.resolve({done:n>2,value:n})}},
         return(){print('unexpected')}};
         let o={get [Symbol.asyncIterator](){print('async');return function(){print(this===o);return it}},
         get [Symbol.iterator](){throw 3}};
         async function f(){for await (let x of o)print('item',x);return 'done'}f().then(print);print('sync')",
        "async\ntrue\nget next\nnext true 0\nsync\nitem 1\nnext true 0\nitem 2\nnext true 0\ndone",
    ),
    (
        "let p=Promise.resolve(6),n=0;
         let o={[Symbol.asyncIterator](){return this},async next(){await 0;return ++n===1?{value:p}:{done:true,get value(){throw 3}}}};
         let f=async xs=>{for await(const x of xs)print(x===p,await x);return 7};f(o).then(print);print('go')",
        "go\ntrue 6\n7",
    ),
    (
        "let i=0,it={[Symbol.asyncIterator](){return this},next(){
         let n=++i;return {then(resolve){print('then',n);resolve({get done(){print('check',n);return n>1},get value(){return 8}})}}}};
         async function f(){for await (var x of it)print(x);print(x)}f();print('start')",
        "start\nthen 1\ncheck 1\n8\nthen 2\ncheck 2\n8",
    ),
    (
        "let n=0;let it={[Symbol.asyncIterator](){return this},next(){return {value:++n,done:n>3}},
         get return(){print('get return');return async function(){print('close',this===it,arguments.length);await 0;print('closed');return {}}}};
         async function f(){try{for await(let x of it){if(x===1)continue;print(x);break}print('after')}finally{print('finally')}}
         f();print('outer')",
        "outer\n2\nget return\nclose true 0\nclosed\nafter\nfinally",
    ),
    (
        "let it={[Symbol.asyncIterator](){return this},next(){return {value:3}},
         return(){return {then(ok){print('return');ok({get done(){throw 8}})}}}};
         async function f(){try{for await(let x of it)return x+1}finally{print('finally')}}f().then(print)",
        "return\nfinally\n4",
    ),
    (
        "async function run(mode){let it={[Symbol.asyncIterator](){return this},next(){return {}},
         async return(){print('close',mode);await 0;throw 8}};
         try{for await(let x of it){if(mode===1)throw 4;if(mode===2)return 6;break}}
         catch(e){print('error',e)}finally{print('finally',mode)}}
         async function all(){await run(1);await run(2);await run(3)}all()",
        "close 1\nerror 4\nfinally 1\nclose 2\nerror 8\nfinally 2\nclose 3\nerror 8\nfinally 3",
    ),
    (
        "let it={[Symbol.asyncIterator](){return this},next(){return Promise.reject('bad')},return(){print('unexpected')}};
         async function f(){try{for await(let x of it)break}catch(e){print(e)}finally{print('after')}}f();print('now')",
        "now\nbad\nafter",
    ),
    (
        "async function f(v){try{for await(let x of v)break}catch(e){print(e.name)}}
         let k=Symbol.asyncIterator;
         f({[k]:3});f({[k](){return 4}});f({[k](){return {next:1}}});print('sync');
         f({[k](){return this},next(){return 5}});f({[k](){return this},next(){return {}},return(){return 3}})",
        "TypeError\nTypeError\nTypeError\nsync\nTypeError\nTypeError",
    ),
    (
        "let n=0;let xs={[Symbol.asyncIterator](){return this},next(){return {done:n>1,value:{v:++n}}}};
         async function f(){let a=[];for await(const {v} of xs){await 0;a.push(()=>v)}return a[0]()+a[1]()}f().then(print)",
        "3",
    ),
    (
        "let xs={[Symbol.asyncIterator](){return this},next(){return {value:null}},return(){print('closed');return {}}};
         async function f(){try{for await(let {x} of xs)break}catch(e){print(e.name)}}f()",
        "closed\nTypeError",
    ),
];

#[test]
fn for_await_async_protocol() {
    check(ASYNC_PROTOCOL, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_async_protocol() {
    check(ASYNC_PROTOCOL, true)
}

const SYNC_FALLBACK: &[(&str, &str)] = &[
    (
        "async function f(){let a=[];for await(const x of [1,Promise.resolve(2),{then(ok){ok(3)}}])a.push(x);return a.join(',')}
         f().then(print);print('sync')",
        "sync\n1,2,3",
    ),
    (
        "async function f(xs){let out=[];for await(let x of xs)out.push(x);print(out.join(','))}
         async function all(){await f('a😀b');await f(new Uint8Array([1,3]));await f(new Set([4,5]));
         await f((function(){return arguments})(6,Promise.resolve(7)))}all().catch(e=>print(e.name))",
        "a,😀,b\n1,3\n4,5\n6,7",
    ),
    (
        "function* g(){try{yield Promise.resolve(2);yield 3;yield 4}finally{print('closed')}}
         let f=async()=>{for await(const x of g()){if(x===2)continue;return x}};f().then(print)",
        "closed\n3",
    ),
    (
        "let n=0;let it={get next(){print('lookup');return function(){
         let i=++n;print('step',arguments.length,this===it);return {get done(){print('d',i);return i>1},
         get value(){print('v',i);return {then(ok){print('unwrap');ok(i)}}}}}}};
         let o={get [Symbol.asyncIterator](){print('async');return null},get [Symbol.iterator](){print('sync');return function(){print(this===o);return it}}};
         async function f(){for await (var x of o)print('item',x);print('end')}f()",
        "async\nsync\ntrue\nlookup\nstep 0 true\nd 1\nv 1\nunwrap\nitem 1\nstep 0 true\nd 2\nv 2\nunwrap\nend",
    ),
    (
        "let it={[Symbol.iterator](){return this},next(){return {value:1}},return(){print('ret',arguments.length,this===it);return {get done(){print('d');return false},value:{then(ok){print('unwrap');ok(2)}}}}};
         async function f(){try{for await (let x of it){print(x);break}}finally{print('finally')}}f()",
        "1\nret 0 true\nd\nunwrap\nfinally",
    ),
    (
        "function* g(){try{yield Promise.reject(7)}finally{print('cleanup');throw 4}}
         async function run(){try{for await(const x of g())break}catch(e){print('caught',e)}}run();print('sync')",
        "sync\ncleanup\ncaught 7",
    ),
    (
        "let it={[Symbol.iterator](){return this},next(){return {done:true,value:Promise.reject(7)}},return(){print('unexpected')}};
         async function run(){try{for await(let x of it)break}catch(e){print(e)}}run()",
        "7",
    ),
    (
        "async function f(mode){let it={[Symbol.iterator](){return this},next(){return {value:3}},
         return(){print('return');return {value:Promise.reject(9)}}};
         try{for await(const x of it){if(mode)throw 4;break}}catch(e){print('caught',e)}}
         async function all(){await f(false);await f(true)}all()",
        "return\ncaught 9\nreturn\ncaught 4",
    ),
    (
        "async function f(o){try{for await(const x of o)break}catch(e){print(e.name,e.message)}}
         let k=Symbol.iterator;
         f({});f({[k]:1});f({[k](){return 3}});f({[k](){return {next:2}}});f({[k](){return this},next(){return 4}});print('sync')",
        "TypeError iterable should have an iterator symbol\nTypeError iterable should have an iterator symbol\nTypeError iterator method should return an object\nsync\nTypeError Iterator method is not callable.\nTypeError Iterator result interface is not an object.",
    ),
    (
        "async function f(o){try{for await(let x of o)break}catch(e){print(e)}}
         let k=Symbol.iterator;let it={[k](){return this},return(){print('unexpected')}};
         it.next=()=>{throw 1};f(it);it.next=()=>({get done(){throw 2}});f(it);it.next=()=>({get value(){throw 3}});f(it);print('sync')",
        "sync\n1\n2\n3",
    ),
    (
        "async function ticks(){for(let i=1;i<=4;i++){await 0;print('tick',i)}}ticks();
         async function f(o,n){for await(let x of o){print(n,x);break}print(n,'done')}
         f([Promise.resolve(1)],'array');
         f({[Symbol.iterator](){return this},next(){return {value:3}},return(){print('s.ret');return {value:4}}},'sync');print('start')",
        "start\ntick 1\ntick 2\narray 1\nsync 3\ns.ret\ntick 3\narray done\ntick 4\nsync done",
    ),
    (
        "async function f(){let out=[];for await (const [k,v] of new Map([['x',1],['y',2]])){out.push(k+v)}print(out.join(','))}
         f()",
        "x1,y2",
    ),
    (
        "async function f(){try{for await(const x of null)break}catch(e){print(e.name)}}
         f()",
        "TypeError",
    ),
];

#[test]
fn for_await_sync_fallback() {
    check(SYNC_FALLBACK, false)
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_sync_fallback() {
    check(SYNC_FALLBACK, true)
}
