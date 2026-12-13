// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let x={v:4};let e=new AggregateError([x,1],'many',{cause:x});
         print(typeof AggregateError,AggregateError.length,globalThis.AggregateError===AggregateError);
         print(e instanceof Error,e instanceof AggregateError,e.name,e.message,e.cause===x);
         let d=Object.getOwnPropertyDescriptor(e,'errors');
         print(e.errors[0]===x,e.errors[1],d.enumerable,d.writable,d.configurable);
         print(Object.getPrototypeOf(AggregateError)===Error,AggregateError('ab').errors.join(','))",
        "function 2 true\ntrue true AggregateError many true\ntrue 1 false true true\ntrue a,b",
    ),
    (
        "let list={get [Symbol.iterator](){print('method');return function(){let i=0;return {
         get next(){print('next');return function(){return {get done(){print('done');return i===2},get value(){gc();return ++i}}}}}}}};
         let e=AggregateError(list,'x',{get cause(){print('cause');return 7}});
         print(e.cause,e.errors.join(','));try{new AggregateError({})}catch(e){print(e.name)}",
        "cause\nmethod\nnext\ndone\ndone\ndone\n7 1,2\nTypeError",
    ),
    (
        "let a=[0,2];Object.defineProperty(a,'0',{get(){a.push(3);return 1}});
         print(new AggregateError(a).errors.join(','));
         try{new AggregateError({[Symbol.iterator](){return {next(){throw 5}}}})}catch(e){print(e)}",
        "1,2,3\n5",
    ),
    (
        "let c=Promise.withResolvers();
         print(Promise.withResolvers.length,Object.keys(c).join(','),c.promise instanceof Promise,c.resolve.length);
         c.promise.then(print,print);let resolve=c.resolve;gc();
         resolve({then(r){r(7)}});c.reject(4);resolve(8);print('sync')",
        "0 resolve,reject,promise true 1\nsync\n7",
    ),
    (
        "let p=Promise.resolve(5);
         print(Promise.try.length,Promise.try(()=>p)===p);
         Promise.try(function(a,b){'use strict';print(this===undefined);return a+b},3,4).then(print);
         Promise.try(()=>{throw 2}).catch(print);
         Promise.try(1).catch(e=>print(e.name,e.message));
         Promise.try(async ()=>await 8).then(print);print('sync')",
        "1 true\ntrue\nsync\n7\n2\nTypeError 1 is not a function\n8",
    ),
    (
        "let f=Promise.withResolvers;let t=Promise.try;
         try{f()}catch(e){print(e.message)}
         try{t(()=>1)}catch(e){print(e.message)}
         let c=Promise.withResolvers();c.reject(1);c.resolve(2);c.promise.catch(print)",
        "argument is not a constructor\n|this| is not an object\n1",
    ),
    (
        "function start(x){let f=eval('v => x+v');Promise.resolve(4).then(f).then(print)}
         start(6);gc();print('ready')",
        "ready\n10",
    ),
    (
        "let p=new Proxy({value:4},{get(t,k,r){return t[k]+3}});
         Promise.resolve(1).then(v=>p.value+v).then(print);print('first')",
        "first\n8",
    ),
    (
        "let p=Reflect.construct(Promise,[r=>r(12)]);print(p instanceof Promise);p.then(print);
         Promise.resolve('bad').then(TypeError).then(e=>print(e.name,e.message));
         Promise.resolve('a').then(RegExp).then(re=>print(re.test('ab')))",
        "true\n12\nTypeError bad\ntrue",
    ),
    (
        "let f=Promise.resolve;try{f(1)}catch(e){print(e.name,e.message)}
         Promise.resolve().then(()=>{print('a');drainMicrotasks();print('b')});
         Promise.resolve('c').then(print);print('s')",
        "TypeError |this| is not an object\ns\na\nc\nb",
    ),
    (
        "Promise.resolve({v:7}).finally(()=>({then(r){gc();r()}})).then(x=>print(x.v));
         Promise.reject(3).finally(()=>({get then(){throw 9}})).catch(print);
         Promise.resolve(2).then(function(x){'use strict';print(x,this===undefined)})",
        "2 true\n9\n7",
    ),
    (
        "print(typeof Promise,Promise===globalThis.Promise,typeof Promise.prototype.then);
         let p=new Promise((resolve,reject)=>{print('executor',typeof resolve,resolve.length);resolve(3);reject(4);throw 5});
         print(p instanceof Promise,Promise.resolve(p)===p,Object.keys(p).length);
         let q=p.then(x=>{print('first',x);return x+1});
         print(q!==p); q.then(print); p.then(x=>print('second',x));print('end')",
        "function true function\nexecutor function 1\ntrue true 0\ntrue\nend\nfirst 3\nsecond 3\n4",
    ),
    (
        "let settle;let p=new Promise(r=>{settle=r});
         p.then(x=>{print(1,x);Promise.resolve().then(()=>print(5))}).then(()=>print(6));
         p.then(x=>print(2,x));settle('ok');settle('late');
         Promise.resolve(3).then(print); p.then(()=>print(4));print(0)",
        "0\n1 ok\n2 ok\n3\n4\n5\n6",
    ),
    (
        "let t={get then(){print('get');return function(a,b){print('then',this===t);a({then(r){r(12)}});b(3);throw 6}}};
         Promise.resolve(t).then(print,print);
         Promise.resolve({get then(){throw 'getter'}}).catch(print);
         Promise.resolve({then(){throw 'call'}}).catch(print);
         print('sync')",
        "get\nsync\nthen true\ngetter\ncall\n12",
    ),
    (
        "Promise.reject(7).then(3).catch(x=>{print('catch',x);throw x+1}).then(null,print);
         new Promise(()=>{throw 'executor'}).catch(x=>print(x));
         Promise.resolve(10).then(x=>Promise.resolve(x+2)).then(print);
         Promise.resolve(4).then(x=>{throw new Error('boom')}).catch(e=>print(e.name,e.message))",
        "executor\ncatch 7\nError boom\n8\n12",
    ),
    (
        "let resolve; let p=new Promise(r=>{resolve=r});
         p.catch(e=>print(e.name,e.message));resolve(p);
         let q=Promise.resolve(1).then(()=>q);q.catch(e=>print(e.name,e.message));
         for(let f of [()=>Promise(()=>{}),()=>new Promise(2),()=>Promise.prototype.then.call({})])
           try{f()}catch(e){print(e.name,e.message)}",
        "TypeError Cannot call a constructor Promise without |new|\nTypeError Promise constructor takes a function argument\nTypeError |this| is not a Promise\nTypeError Cannot resolve a promise with itself\nTypeError Cannot resolve a promise with itself",
    ),
    (
        "Promise.resolve(1).finally(()=>{print('cleanup');return 100}).then(print);
         Promise.reject('x').finally(()=>Promise.resolve(2)).catch(print);
         Promise.resolve(1).finally(()=>{throw 'failed'}).catch(print)",
        "cleanup\n1\nfailed\nx",
    ),
    (
        "function schedule(n){let p=Promise.resolve({n});p.then(o=>{gc();print(o.n+n)})}
         schedule(20);fullGC();print('before');drainMicrotasks();print('after');
         let r;function keep(){return new Promise(resolve=>{r=resolve})}
         keep().then(x=>print(x.v));fullGC();r({v:42});gc()",
        "before\n40\nafter\n42",
    ),
    (
        "let a,b;let p=new Promise((r,j)=>{a=r;b=j});
         p.then(print,print);a({then(r){print('inner');r(5)}});b(9);a(10);
         Promise.resolve().then(()=>print('tick'))",
        "inner\ntick\n5",
    ),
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
fn script_promises() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}")
    }
}

#[test]
fn unsupported_promise_operations_are_explicit() {
    for source in [
        "Promise.all([])",
        "let Base=Promise;class P extends Base{}",
        "Reflect.construct(Promise, [r=>r(1)], function F(){})",
        "let p=Promise.resolve(1); p.constructor={}; p.then(print)",
    ] {
        assert!(
            matches!(
                script(source).execute_value(1000),
                Err(Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
}

#[test]
fn jobs_share_the_script_budget() {
    let code = script("function step(n){if(n<50)Promise.resolve(n+1).then(step)} step(0); 17");
    assert!(matches!(code.execute(200), Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(17));
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_promises() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let reference = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            reference.status.success() && reference.stderr.is_empty(),
            "{source}\n{reference:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(reference.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
