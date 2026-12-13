// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "function r(n){return {[Symbol.dispose](){print(n)}}}let i=0;outer:for(using a=r('a');i<3;i++){for(using b of [r('b')]){using c=r('c');switch(i){case 0:continue outer;default:break outer}}}print(i)",
        "c\nb\nc\nb\na\n1",
    ),
    (
        "{using a={get [Symbol.dispose](){print('get',this===a);return function(){print(this===a)}}},b=null,c=undefined;gc();print('body')}",
        "get true\nbody\ntrue",
    ),
    (
        "function r(i){return {[Symbol.dispose](){print(i)}}} function f(){using a=r(1);try{using b=r(2),c=r(3);return 7}finally{print('finally')}}print(f())",
        "3\n2\nfinally\n1\n7",
    ),
    (
        "function r(i){return {[Symbol.dispose](){throw i}}} try{using a=r(1),b=r(2);throw 3}catch(e){let d=Object.getOwnPropertyDescriptor(e,'error');print(e instanceof SuppressedError,e.error,e.suppressed.error,e.suppressed.suppressed,d.writable,d.enumerable,d.configurable,Object.hasOwn(e,'message'))}",
        "true 1 2 3 true false true false",
    ),
    (
        "function r(i){return {i,[Symbol.dispose](){print('D',i)}}}function* gen(){try{yield r(1);yield r(2)}finally{print('closed')}}for(using a of gen()){print(a.i);if(a.i===1)continue;break}for(using b=r(3);false;){}let k=0;for(using c=r(4);k<2;k++){continue}print(k)",
        "1\nD 1\n2\nD 2\nclosed\nD 3\nD 4\n2",
    ),
    (
        "function* gen(){using x={[Symbol.dispose](){print('done')}};yield 1}let it=gen();print(it.next().value);gc();print(it.return(2).value);try{print(x);using x=null}catch(e){print(e.name)}try{using x=null;x=1}catch(e){print(e.name)}",
        "1\ndone\n2\nReferenceError\nTypeError",
    ),
    (
        "for (let r of [1,{}, {[Symbol.dispose]:1}])try{using x=r}catch(e){print(String(e))}try{using a={[Symbol.dispose](){print(1)}},b={get [Symbol.dispose](){throw 2}}}catch(e){print(e)}",
        "TypeError: Disposable value must be an object, null, or undefined\nTypeError: @@dispose must not be undefined or null\nTypeError: @@dispose must be callable\n1\n2",
    ),
    (
        "let g=createGlobalObject();try{g.eval('try{using x={[Symbol.dispose](){throw 1}};throw 2}finally{}')}catch(e){print(e instanceof g.SuppressedError,e.error,e.suppressed)}",
        "true 1 2",
    ),
    (
        "let o={[Symbol.dispose](){print('ok')}};{using v=new Proxy(o,{get(t,k){print(k===Symbol.dispose);return t[k]}});o[Symbol.dispose]=null}",
        "true\nok",
    ),
    (
        "for(let s of ['using x=null','{using x;}','{using x=null,x=null}','{using let=null}','{using {x}=null}','for(using x in {}){}','switch(1){case 1:using x=null}','if(true)using x=null','for(using x;false;){}'])try{eval(s)}catch(e){print(e.name)}",
        "SyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError\nSyntaxError",
    ),
    (
        "async function f(){await using x={get [Symbol.asyncDispose](){print('async');return null},get [Symbol.dispose](){print('sync');return function(){print(this===x);return {then(){print('bad')}}}}};return 3}f().then(x=>print(x));print('tick')",
        "async\nsync\ntrue\ntick\n3",
    ),
    (
        "async function f(){using a={[Symbol.dispose](){print('sync')}};await using b=null,c=undefined;print('body')}f().then(()=>print('done'));Promise.resolve().then(()=>print('job'));print('tick')",
        "body\ntick\nsync\njob\ndone",
    ),
    (
        "async function f(){await using a={[Symbol.asyncDispose](){print('A');return Promise.reject('a')}},b={[Symbol.dispose](){print('B');throw 'b'}};throw 'c'}f().catch(e=>print(e instanceof SuppressedError,e.error,e.suppressed.error,e.suppressed.suppressed));print('tick')",
        "B\ntick\nA\ntrue a b c",
    ),
    (
        "async function* f(){try{await using a={async [Symbol.asyncDispose](){await 1;gc();print('dispose')}};yield 1}finally{print('finally')}}let g=f();g.next().then(x=>print(x.value));g.return(9).then(x=>print(x.value,x.done));gc()",
        "1\ndispose\nfinally\n9 true",
    ),
    (
        "async function f(){for(let v of [{},{[Symbol.asyncDispose]:1},{[Symbol.dispose]:1}])try{await using x=v}catch(e){print(e.message)}}f()",
        "@@asyncDispose and @@dispose must not be undefined or null\n@@asyncDispose must be callable\n@@dispose must be callable",
    ),
    (
        "async function f(){for await(await using x of [1,2].map(n=>({n,async [Symbol.asyncDispose](){await 0;print('d',n)}}))){print(x.n);if(x.n===1)continue;break}}f().then(()=>print('done'))",
        "1\nd 1\n2\nd 2\ndone",
    ),
    (
        "async function f(){await using a=null,b={[Symbol.asyncDispose](){throw 'bad'}},c=null}f().catch(x=>print('error',x));Promise.resolve().then(()=>print('job'))",
        "job\nerror bad",
    ),
    (
        "for(let src of [\"{using await=null}\",\"{using yield=null}\",\"{using of=null}\",\"for(using of of [null]){}\",\"async function f(){for(await using of of []){}}\",\"for(using of = null;false;){}\",\"function f(){using arguments=null}\",\"{using let=null}\",\"async function f(){await using await=null}\",\"{using x=null;var x}\",\"{using [x]=null}\",\"function f(){using x=null;eval('var x=3')}f()\",\"{using x=x}\",\"{using x={get [Symbol.dispose](){return x.f}, f(){}}}\",\"switch(1){case 1: class C{static{using x=null}}}\",\"class C { static {using x = null} }\",\"async function f(){await using x=null}\",\"{using x=null;using z=null;eval('x=0')}\"])try{eval(src);print('ok')}catch(e){print(e.name)}",
        "ok\nok\nok\nReferenceError\nok\nok\nok\nSyntaxError\nSyntaxError\nSyntaxError\nReferenceError\nSyntaxError\nReferenceError\nok\nok\nok\nok\nTypeError",
    ),
    (
        "let log=[];function* g(){try{yield {get [Symbol.dispose](){throw 'bad'}}}finally{log.push('close')}}try{for(using x of g()){log.push('wrong')}}catch(e){log.push(e)}print(log.join())",
        "close,bad",
    ),
    (
        "async function f(){await using a={[Symbol.asyncDispose](){print(1);return {then(y,n){print('then');n('a')}}}},b={[Symbol.dispose](){print(2);throw 'b'}};throw 'c'}f().catch(e=>print(e.error,e.suppressed.error,e.suppressed.suppressed));Promise.resolve().then(()=>print('job'));print(3)",
        "2\n3\n1\njob\nthen\na b c",
    ),
    (
        "let SuppressedError=0;try{using v={[Symbol.dispose](){throw undefined}};throw null}catch(e){print(e.name,e.error,e.suppressed,e.message,Object.keys(e).length)};let g=createGlobalObject();let t=g.eval('({[Symbol.dispose](){throw 1}})');try{using x=t;throw 2}catch(e){print(e instanceof g.SuppressedError,e.error,e.suppressed)}",
        "SuppressedError undefined null  0\nfalse 1 2",
    ),
    (
        "let n=0;class X{static{using x={[Symbol.dispose](){n++}};print(n)}}print(n);try{using x={get [Symbol.dispose](){print(y);return ()=>{}}};using y=null}catch(e){print(e.name)};try{using x=null;x=123}catch(e){print(e.name,e.message)}",
        "0\n1\nReferenceError\nTypeError Attempted to assign to readonly property.",
    ),
    (
        "async function* gen(){await using a={async [Symbol.asyncDispose](){gc();throw 'd'}};yield 1}let it=gen();it.next().then(x=>print(x.value));it.throw('t').catch(e=>print(e.name,e.error,e.suppressed))",
        "1\nSuppressedError d t",
    ),
    (
        "function f(){try{using x={[Symbol.dispose](){throw 2}};return 1}finally{print('f')}}try{f()}catch(e){print(e)}let q=0;outer:{using x={[Symbol.dispose](){print('bye')}};break outer;using y=null}print(q)",
        "f\n2\nbye\n0",
    ),
    (
        "async function f(){for(await using of of [{n:3,[Symbol.dispose](){print('d',this.n)}}])print(of.n)}f().then(()=>print('ok'))",
        "3\nd 3\nok",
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
fn resources() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_resources() {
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
fn disposal_shares_budget() {
    let code = script("{using x={[Symbol.dispose](){let i=0;while(i<100)i++}};}");
    assert!(matches!(
        code.execute_value_with_output(100, |_| {}),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}

fn stress(names: &[&str]) {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for name in names {
        eprintln!("{name}");
        let source = std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
        // Run identical bounded inputs in both shells. Retain the pinned
        // failure print and require empty output even without $vm.abort.
        let mut source = source
            .replace("testLoopCount", "2")
            .replace("$vm.abort()", "throw e");
        let bounds: &[(&str, &str)] = match *name {
            "async-disposable-stack-dispose-async-many-sync-throws" => &[("30000", "16")],
            "nested-using-blocks" => &[
                ("5, 8, 9, 16, 17, 20, 32, 64, 128", "5, 9"),
                ("depth <= 20", "depth <= 4"),
                ("8, 9, 16, 20", "4, 8"),
            ],
            _ => &[],
        };
        for (original, bounded) in bounds {
            assert!(source.contains(original), "stale bound in {name}");
            source = source.replace(original, bounded);
        }
        compare(&source, "");
    }
}

const SYNC: &[&str] = &[
    "for-using-initializer-dispose-on-false-condition",
    "using-declaration-basic",
    "using-declaration-return-last-statement-dfg",
    "suppressed-error-basic",
    "nested-using-blocks",
    "using-declaration-error-suppression",
    "using-declaration-error",
    "using-declaration-eval",
    "using-declaration-for-disambiguation",
    "using-declaration-for-loop",
    "using-declaration-for-of-continue",
    "using-declaration-for-of",
    "using-declaration-generator",
    "using-declaration-identifier",
    "using-declaration-nested-scopes",
    "using-declaration-return",
    "using-declaration-switch",
    "using-declaration-syntax-errors",
    "using-declaration-tdz",
    "using-declaration-async",
];

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_using_stress() {
    stress(SYNC);
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_await_using_stress() {
    stress(&[
        "await-using-declaration-basic",
        "await-using-declaration-error",
        "await-using-declaration-for-of",
        "await-using-declaration-generator",
        "await-using-declaration-mixed",
        "await-using-declaration-syntax-errors",
        "for-await-using-erm",
        "for-using-initializer-continue-dispose-once",
    ]);
}

const MODULE: &[(&str, &str)] = &[
    (
        "main",
        "import {v} from './dep';using x={[Symbol.dispose](){print('end')}};print('main',v)",
    ),
    (
        "dep",
        "export let v=1;await using x={async [Symbol.asyncDispose](){await 0;gc();v++;print('closed')}};print('dep')",
    ),
];

#[test]
fn module_waits_for_disposal() {
    use jsc_rs::modules::{self, Evaluation};
    let files: std::collections::HashMap<_, _> = MODULE.iter().copied().collect();
    let graph = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    let mut log = Vec::new();
    let state = graph
        .execute_with_output(100_000, |args| {
            log.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?}");
    assert_eq!(log, ["dep", "closed", "main 2", "end"]);
}

#[path = "modules/fixture.rs"]
mod fixture;
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_resource_module() {
    let result = fixture::native(0, MODULE);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "dep\nclosed\nmain 2\nend\n"
    );
    module_waits_for_disposal();
}

const STACKS: &[(&str, &str)] = &[
    (
        "for(let C of [DisposableStack,AsyncDisposableStack]){let p=C.prototype;print(C.name,C.length,Reflect.ownKeys(p).map(String).join(),Object.prototype.toString.call(new C()));let g=Object.getOwnPropertyDescriptor(p,\"disposed\");print(g.get.name,g.get.length,g.configurable,g.enumerable);try{C()}catch(e){print(e.message)}try{g.get.call({})}catch(e){print(e.message)}try{new C().use(3)}catch(e){print(e.message)}let s=new C();s.move();try{s.use(1)}catch(e){print(e.name,e.message)}}",
        "DisposableStack 0 adopt,defer,dispose,disposed,use,move,constructor,Symbol(Symbol.dispose),Symbol(Symbol.toStringTag) [object DisposableStack]\nget disposed 0 true false\ncalling DisposableStack constructor without new is invalid\nDisposableStack.prototype.disposed getter requires that |this| be a DisposableStack object\nDisposable value must be an object\nReferenceError DisposableStack.prototype.use requires that |this| be a pending DisposableStack object\nAsyncDisposableStack 0 adopt,defer,disposeAsync,disposed,move,use,constructor,Symbol(Symbol.asyncDispose),Symbol(Symbol.toStringTag) [object AsyncDisposableStack]\nget disposed 0 true false\ncalling AsyncDisposableStack constructor without new is invalid\nAsyncDisposableStack.prototype.disposed getter requires that |this| be a DisposableStack object\nDisposable value must be an object\nReferenceError AsyncDisposableStack.prototype.use requires that |this| be a pending AsyncDisposableStack object",
    ),
    (
        "class D extends DisposableStack{}let s=new D();let o={[Symbol.dispose](){print('use',this===o)}};print(s instanceof D,s.disposed,s.use(o)===o,s.adopt(12,function(x){'use strict';print('adopt',this===undefined,x)}));s.defer(function(){'use strict';print('defer',this===undefined,s.disposed)});let t=s.move();gc();print(s.disposed,t instanceof D,t instanceof DisposableStack,t.dispose===t[Symbol.dispose]);s.dispose();t.dispose();t.dispose();print(t.disposed)",
        "true false true 12\ntrue false true true\ndefer true true\nadopt true 12\nuse true\ntrue",
    ),
    (
        "let s=new DisposableStack;s.defer(()=>{throw 1});s.defer(()=>{throw 2});s.defer(()=>{s.dispose();throw 3});try{s.dispose()}catch(e){print(e instanceof SuppressedError,e.error,e.suppressed.error,e.suppressed.suppressed,s.disposed)}",
        "true 1 2 3 true",
    ),
    (
        "let s=new AsyncDisposableStack;print(s.disposeAsync===s[Symbol.asyncDispose]);s.adopt(3,async x=>{await 0;print('a',x);throw 1});s.defer(()=>{print('d');throw 2});s.use({[Symbol.dispose](){print('sync');return {then(){print('bad')}}}});let p=s.disposeAsync();print(p instanceof Promise,s.disposed);gc();p.catch(e=>print(e instanceof SuppressedError,e.error,e.suppressed))",
        "true\nsync\ntrue true\nd\na 3\ntrue 1 2",
    ),
    (
        "let g=createGlobalObject();let s=new g.DisposableStack;print(s instanceof g.DisposableStack,s instanceof DisposableStack);let t=DisposableStack.prototype.move.call(s);print(t instanceof DisposableStack,s.disposed);try{g.DisposableStack.prototype.use.call({},1)}catch(e){print(e instanceof g.TypeError)}let p=AsyncDisposableStack.prototype.disposeAsync.call(s);p.catch(e=>print(e.name))",
        "true false\ntrue true\ntrue\nTypeError",
    ),
    (
        "let s=new DisposableStack,t;s.use({get [Symbol.dispose](){t=s.move();gc();return ()=>print('moved')}});t.dispose();print(s.disposed,t.disposed)",
        "moved\ntrue true",
    ),
    (
        "async function f(){await using s=new AsyncDisposableStack;s.defer(async()=>{await 1;gc();print('last')});s.use(null);s.defer(()=>print('first'))}f().then(()=>print('done'));print('tick')",
        "first\ntick\nlast\ndone",
    ),
    (
        "let P=new Proxy(DisposableStack,{get(t,k){print(k);return Reflect.get(t,k)}});let s=new P();print(s.disposed);try{DisposableStack.prototype.dispose.call(new Proxy(s,{}))}catch(e){print(e.name)}try{Reflect.construct(DisposableStack,[],new Proxy(function(){},{get(){throw 'no'}}))}catch(e){print(e)}",
        "prototype\nfalse\nTypeError\nno",
    ),
    (
        "let g=createGlobalObject();let s=new g.AsyncDisposableStack;s.defer(async()=>{throw 1});s.defer(()=>{throw 2});let p=s.disposeAsync();print(p instanceof g.Promise,p instanceof Promise);p.catch(e=>print(e instanceof g.SuppressedError,e.error,e.suppressed))",
        "true false\ntrue 1 2",
    ),
    (
        "for(let C of [DisposableStack,AsyncDisposableStack]){let s=new C(),p=C.prototype;print(p.use.length,p.defer.length,p.adopt.length,p.move.length);try{s.defer(1)}catch(e){print(e.name)}let f=s.adopt;try{f.call({},1,()=>{})}catch(e){print(e.name)}let d=Object.getOwnPropertyDescriptor(p,'use');print(d.writable,d.enumerable,d.configurable,Object.keys(s).length)}",
        "1 1 2 0\nTypeError\nTypeError\ntrue false true 0\n1 1 2 0\nTypeError\nTypeError\ntrue false true 0",
    ),
    (
        "let s=new DisposableStack;let f=DisposableStack;globalThis.DisposableStack=0;s.defer(()=>print('ok'));let t=s.move();print(t instanceof f,DisposableStack);t.dispose()",
        "true 0\nok",
    ),
];

#[test]
fn stacks() {
    for &(source, expected) in STACKS {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_stacks() {
    for &(source, expected) in STACKS {
        compare(source, expected);
    }
    stress(&[
        "disposable-stack-constructor",
        "disposable-stack-prototype-basic",
        "async-disposable-stack-constructor",
        "async-disposable-stack-adopt-awaits-result",
        "async-disposable-stack-dispose-async-many-sync-throws",
        "async-disposable-stack-prototype-methods",
        "async-disposable-stack-use-null-await",
    ]);
}

#[test]
fn stack_disposal_shares_the_job_budget() {
    let code = script(
        "let s=new AsyncDisposableStack;s.defer(async()=>{await 0;for(let i=0;i<100;i++){}});s.disposeAsync();print('queued')",
    );
    let mut queued = false;
    let result = code.execute_value_with_output(400, |_| queued = true);
    assert!(queued);
    assert!(matches!(
        result,
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    ));
}
