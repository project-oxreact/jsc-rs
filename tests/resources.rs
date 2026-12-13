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
    for &(source, _) in CASES {
        compare(source);
    }
}

fn compare(source: &str) {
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
    assert!(
        !result.stdout.windows(5).any(|s| s == b"FAIL:"),
        "{result:?}"
    );
    assert_eq!(
        output(source),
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

fn stress(names: &[&str], run: impl Fn(&str)) {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for name in names {
        eprintln!("{name}");
        let source = std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
        // Keep the pinned failure print and reject it explicitly above.
        // The shell-only $vm.abort hook isn't available to the compiler.
        run(&source
            .replace("testLoopCount", "2")
            .replace("$vm.abort()", "throw e"));
    }
}

const SYNC: &[&str] = &[
    "for-using-initializer-dispose-on-false-condition",
    "using-declaration-basic",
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
    stress(SYNC, compare);
}

#[test]
#[ignore = "requires WEBKIT_SOURCE and bounded NATIVE_JSC"]
fn native_await_using_stress() {
    stress(
        &[
            "await-using-declaration-basic",
            "await-using-declaration-error",
            "await-using-declaration-for-of",
            "await-using-declaration-generator",
            "await-using-declaration-mixed",
            "await-using-declaration-syntax-errors",
            "for-await-using-erm",
            "for-using-initializer-continue-dispose-once",
        ],
        compare,
    );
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
