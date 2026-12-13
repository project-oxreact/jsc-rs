// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, compile},
    parser,
};
use std::process::Command;

const START: &[(&str, &str)] = &[
    (
        "print(f.name,f.length,typeof f,Object.hasOwn(f,'prototype'));
         let p=f(3);print(p instanceof Promise,p===f(2));p.then(print);
         async function f(x,y=4){print('start',x);return x+y}
         try{new f()}catch(e){print(e.name)} print('end')",
        "f 1 function false\nstart 3\nstart 2\ntrue false\nTypeError\nend\n7",
    ),
    (
        "function bad(){throw 'default'}
         async function f(x=bad()){if(x)throw 'body';return 8}
         f().catch(print);f(1).catch(print);f(0).then(print);print('sync')",
        "sync\ndefault\nbody\n8",
    ),
    (
        "let a=async x=>x+1; const b=async (n=2)=>n*3;
         let f=async function named(){return {then(r){r(9)}}};
         print(a.name,a.length,b.name,b.length,f.name);
         a(1).then(print);b().then(print);f().then(print); Promise.resolve(4).then(a).then(print)",
        "a 1 b 0 named\n2\n6\n9\n5",
    ),
    (
        "let o={v:2,async run(n){return this.v+n}, make(){return async x=>this.v+x}};
         class B {f(){return this.x}}
         class C extends B {x=6; async #g(){return super.f()} run(){return this.#g()}
             static async f(){return this===C}}
         o.run(2).then(print);o.make()(3).then(print);new C().run().then(print);C.f().then(print)",
        "4\n5\n6\ntrue",
    ),
    (
        "async function f(a){try{throw a}catch(e){return e+1}finally{print('cleanup')}}
         async function g(){try{return 3}finally{throw 8}}
         f(1).then(print);g().catch(print);print('done')",
        "cleanup\ndone\n2\n8",
    ),
];

const AWAIT: &[(&str, &str)] = &[
    (
        "let o={v:4};
         Object.defineProperty(o,'x',{get:async function(){return this.v+await 2},
             set:async function(x){this.v=await x;print('set',this.v)}});
         o.x.then(print);o.x=8;print('sync',o.v,Reflect.set(o,'x',9));",
        "sync 4 true\nset 8\nset 9\n6",
    ),
    (
        "async function build(x){class C { [await x](){return x} }
         return new C().key()}
         build('key').then(print);",
        "key",
    ),
    (
        "let p=Promise.resolve(3);
         Object.defineProperty(p,'constructor',{get(){print('get');gc();throw 5}});
         async function f(){try{await p}catch(e){print('caught',e)}print('body')}
         f().then(print);print('sync');
         try{Promise.resolve(p)}catch(e){print('resolve',e)}
         try{p.then(print)}catch(e){print('then',e)}
         new Promise(r=>r(p)).catch(e=>print('adopt',e))",
        "get\ncaught 5\nbody\nsync\nget\nresolve 5\nget\nthen 5\nundefined\nget\nadopt 5",
    ),
    (
        "let p=Promise.resolve(9);
         Object.defineProperty(p,'constructor',{get(){print('lookup');return Promise}});
         async function f(){return await p}
         f().then(print);print('same',Promise.resolve(p)===p);p.then(print)",
        "lookup\nlookup\nsame true\nlookup\n9\n9",
    ),
    (
        "function outer(x){async function delayed(){await 0;return x}return delayed()}
         function make(x){return (async()=>{await 0;return x+1})()}
         outer(10).then(print);make(20).then(print);gc()",
        "10\n21",
    ),
    // Surplus arguments count towards the register budget. Retire enough
    // words to force a frame trace with both a queued and a pending await.
    (
        "let release;
         function churn(x){return ()=>x}
         async function work(x,p){let local={x:x};let y=await p;gc();return local.x+y}
         work(1,2).then(print);
         work(4,new Promise(r=>release=r)).then(print);
         let args=new Array(1200);
         for(let i=0;i<56;i++)churn.apply(null,args);
         fullGC();release(5);print('start')",
        "start\n3\n9",
    ),
    (
        r#"
        let global=7;
        async function show(a) {
            let global=3;
            let f=eval("var n=1; (v)=>++n+v+global");
            let g=Function("x","return x+global");
            let p=new Proxy({v:a},eval("({get(t,k){ return t[k]+n }})"));
            print("begin",p.v);
            try {
                let x=await Promise.resolve(p.v);
                gc();
                print(x,f(x),g(x),eval("n"),(0,eval)("global"));
                await Promise.reject(eval("global"));
            } catch(e) {
                print("caught",e);
            } finally {
                print("cleanup",await 9);
            }
            return f(0);
        }
        show(4).then(print); print("end");
        "#,
        "begin 5\nend\n5 10 12 2 7\ncaught 3\ncleanup 9\n6",
    ),
    (
        "async function f(x){print('begin',x);let y=x+await 2;print('first',y);return await Promise.resolve(y*3)}
         let p=f(4);p.then(print);Promise.resolve('other').then(print);print('sync',Promise.resolve(p)===p)",
        "begin 4\nsync true\nfirst 6\nother\n18",
    ),
    (
        "let gate;let p=new Promise(resolve=>gate=resolve);
         async function f(n){print('start',n);let x=await p;print(n,x);await 0;return n+x}
         f(1).then(print);p.then(x=>print('peer',x));f(2).then(print);
         print('release');gate(10);drainMicrotasks();print('done')",
        "start 1\nstart 2\nrelease\n1 10\npeer 10\n2 10\n11\n12\ndone",
    ),
    (
        "let t={v:4,get then(){print('get');return function(resolve,reject){print('call');resolve(this.v);reject(1);throw 5}}};
         async function f(){print('value',await t);try{await {get then(){throw 7}}}catch(e){print('reason',e)}}
         f().then(print);print('end');Promise.resolve('peer').then(print)",
        "get\nend\ncall\npeer\nvalue 4\nreason 7\nundefined",
    ),
    (
        "async function f(n){try{await 0;return await Promise.reject(n)}catch(e){print('caught',e);return await (e*2)}
         finally{print('closing',await n);if(n===2)throw await 7}}
         f(1).then(print);f(2).catch(print)",
        "caught 1\ncaught 2\nclosing 1\nclosing 2\n2\n7",
    ),
    (
        "async function f(n){try{throw await n}finally{await 9;if(n===1)return await 5;if(n===3)await Promise.reject(4)}}
         f(1).then(print);f(2).catch(print);f(3).catch(print)",
        "2\n5\n4",
    ),
    (
        "let p=Promise.resolve(4);p.then=()=>print('wrong');
         async function f(){try{return await p}finally{await 0;print('closed')}}
         (async x=>x+await f())(5).then(print);print('sync')",
        "sync\nclosed\n9",
    ),
    (
        "let n=1;async function f(){let a=n+await 2; let b=await (await 3)+a;return b}
         let p=f();n=20;p.then(print)",
        "6",
    ),
    (
        "class A {get(){return this.v}}class B extends A {v=6;async #f(y){let a=async()=>super.get()+arguments[0];await 0;return await a()+this.v}run(){return this.#f(1)}}
         new B().run().then(print)",
        "13",
    ),
    (
        "Promise.resolve(2).then(async n=>{print('job');await 3;return n+2}).then(print);
         let o={v:1,async add(n){return this.v+await n}};o.add(5).then(print);print('start')",
        "start\njob\n6\n4",
    ),
    (
        "async function f(){let a=0;for(let i=0;i<4;i++){try{if(i===1)continue;if(i===3)break;a+=await i}finally{a+=await 10}}return a}f().then(print)",
        "42",
    ),
    (
        "let go;async function make(n){let obj={x:n};let read=()=>obj.x;await new Promise(resolve=>go=resolve);
         gc();obj.x++;await Promise.resolve();return read}
         make(7).then(read=>print(read()));fullGC();go();gc()",
        "8",
    ),
    (
        "async function f(n){if(n===0)return 1;await 0;return n*await f(n-1)}
         f(6).then(print)",
        "720",
    ),
    (
        "async function f(){return await Promise.reject(new TypeError('bad'))}
         async function g(){try{await f()}catch(e){await 1;print(e.name,e.message);throw e}}
         g().catch(e=>print(e instanceof TypeError))",
        "TypeError bad\ntrue",
    ),
    (
        "async function f(){print('pre');await 0;print('post');return 9}
         new Promise(async resolve=>{resolve(await f())}).then(print);
         Promise.resolve().then(()=>{print('before');drainMicrotasks();print('after')});print('sync')",
        "pre\nsync\npost\nbefore\n9\nafter",
    ),
];

#[test]
fn await_resumes() {
    for &(source, expected) in AWAIT {
        assert_eq!(output(source), expected, "{source}")
    }
}

const ABRUPT: &str = "async function run(){await 1;print('resumed')}
    run();Promise.resolve(2).then(print);print('sync');throw 42";

#[test]
fn uncaught_script_throw_still_drains_jobs() {
    let mut lines = Vec::new();
    let result =
        script(ABRUPT).execute_value_with_output(2000, |args| lines.push(args[0].to_string()));
    assert!(
        matches!(result,Err(jsc_rs::interpreter::Error::Thrown{value,..}) if value.to_number()==42.)
    );
    assert_eq!(lines, ["sync", "resumed", "2"]);
}

#[test]
fn suspended_frames_share_the_script_budget() {
    use jsc_rs::interpreter::Error;
    let code = script(
        "async function f(){try{for(let i=0;i<25;i++)await i}catch(e){print('caught')}} f(); 31",
    );
    assert!(matches!(code.execute(200), Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(31));
}

const SYNTAX: &[(&str, bool)] = &[
    ("async function await(){}", true),
    ("let f=async function await(){}", false),
    ("async function f(){function g(await){return await}}", true),
    ("async function f(){let g=(await)=>1}", false),
    ("async function f(){let g=()=>await}", true),
    ("async function f(){function await(){}}", false),
    ("async function f(a,a){}", true),
    ("async function f(a=await x){}", false),
    ("async function f(){class C {x=await}}", true),
    ("async function f(){class A{static {await 1}}}", false),
    ("async function f(){class A{[await 1](){}}}", true),
    ("async function f(){return await 1 ** 2}", false),
    ("async function f(){return await -1}", true),
    ("async await=>1", false),
    ("async function f(){return async()=>await 3}", true),
    ("async function f(){return {await}}", false),
    ("async function f(){return {await:1}}", true),
    ("async function f(){return (x=await 1)=>0}", false),
    ("async function f(){return await (x=>x)(1)}", true),
    ("async\nx=>x", true),
    ("async\nfunction f(){await 1}", false),
    ("await 0", false),
    ("class C{async constructor(){}}", false),
];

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

#[test]
fn async_calls() {
    for &(source, expected) in START {
        assert_eq!(output(source), expected, "{source}")
    }
}

#[test]
fn async_syntax() {
    for &(source, valid) in SYNTAX {
        assert_eq!(
            parser::parse(&source.encode_utf16().collect::<Vec<_>>()).is_ok(),
            valid,
            "{source}"
        );
    }
    for source in [
        "async function* g(){for await(let x of xs){}}",
        "async function f(){for await(let x of xs){}}",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(compiler::Error::Parse(_))
            ),
            "{source}"
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_async() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let abrupt = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .args(["-e", ABRUPT])
        .output()
        .unwrap();
    assert_eq!(abrupt.status.code(), Some(3), "{abrupt:?}");
    assert!(abrupt.stderr.is_empty(), "{abrupt:?}");
    assert_eq!(
        String::from_utf8(abrupt.stdout).unwrap(),
        "sync\nException: 42\nresumed\n2\n"
    );
    let reference = |source: &str| {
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
        String::from_utf8(result.stdout).unwrap()
    };
    for &(source, valid) in SYNTAX {
        let probe =
            format!("try{{checkScriptSyntax({source:?});print(true)}}catch(e){{print(false)}}");
        assert_eq!(reference(&probe), format!("{valid}\n"), "{source}");
    }
    for &(source, _) in START.iter().chain(AWAIT) {
        assert_eq!(
            output(source),
            reference(source).trim_end_matches('\n'),
            "{source}"
        )
    }
}
