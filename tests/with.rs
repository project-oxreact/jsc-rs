// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    compiler::{Script, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let a=[1,2],values='blocked';with(a)print(values,__proto__===Array.prototype,constructor===Array);
        let proto={x:true};let o={x:1,[Symbol.unscopables]:Object.create(proto)},x=2;
        with(o)print(x);proto.x=false;with(o)print(x);with({})print(constructor===Object)",
        "blocked true true\n2\n1\ntrue",
    ),
    (
        "let t={x:5,get [Symbol.unscopables](){delete this.x;return {}}};with(t){try{print(x)}catch(e){print(e.name)}}",
        "ReferenceError",
    ),
    (
        "let r=createGlobalObject(),o=r.eval('({x:3,inc(){return ++this.x}})');with(o){let g=eval('()=>inc()');gc();print(g(),inc())}",
        "4 5",
    ),
    (
        "let o={x:3};with(o){let g=()=>{ 'use strict';x=(delete o.x, 5) };try{g()}catch(e){print(e.name)}}",
        "ReferenceError",
    ),
    (
        "let o={x:2};with(o){({a:x}={a:8});for(x of [1,4]){} print(x)}print(o.x)",
        "4\n4",
    ),
    (
        "let log='',a={get [Symbol.unscopables](){log+='U';return {get x(){log+='B';return 1}}},get x(){log+='X'}};let x=5;with(a)print(x);print(log)",
        "5\nUB",
    ),
    (
        "let x=3,read;with({x:4}){read=eval('()=>eval(\\\'x\\\')')}gc();print(read(),x)",
        "4 3",
    ),
    (
        "let x=9,o={x:3};function* f(){with(o){yield x;yield ++x}}let g=f();print(g.next().value);gc();print(g.next().value,x)",
        "3\n4 9",
    ),
    (
        "let x=1,o={x:3};with(o){x++;{let x=9;print(x)}print(x)}print(x,o.x,eval('2;with({}){}'),eval('with({x:8}){x}'))",
        "9\n4\n1 4 undefined 8",
    ),
    (
        "let x=1;with({x:2})with({x:3,[Symbol.unscopables]:{x:1}}){print(x);x++}print(x)",
        "2\n1",
    ),
    (
        "let a={x:5,get y(){return this.x},set y(v){this.x=v},f(v){return this.x+v}},o=Object.create(a);with(o){y=7;print(y,f(2),f?.(3),f(...[4]))}print(o.x,a.x)",
        "7 9 10 11\n7 5",
    ),
    (
        "let x=1,o={x:8};with(o){print(delete x,x,typeof absent,delete absent,delete o)}print(x,'x' in o)",
        "true 1 undefined true false\n1 false",
    ),
    (
        "let run;with({x:4}){run=()=>++x}gc();print(run(),run())",
        "5 6",
    ),
    (
        "let fun=[];for(let i=0;i<3;++i){with({x:i})fun.push(()=>++x)}gc();print(fun[0](),fun[1](),fun[0](),fun[2]())",
        "1 2 2 3",
    ),
    (
        "function f(){let n=4;with({n:6}){let g=eval('var z=n;()=>++n');print(g(),n,z,Function('return typeof n')())}print(n,z)}f()",
        "7 7 6 undefined\n4 6",
    ),
    (
        "function f(){let o={y:5};with(o){eval('function y(){return y}');print(y)}print(y(),o.y)}f()",
        "5\n5 5",
    ),
    (
        "let o={x:2,eval(v){return this.x+v}};with(o){print(eval(3),eval(...[4]))}with({x:9,eval}){print(eval('x'))}",
        "5 6\n9",
    ),
    (
        "let x=2;try{with({get x(){throw 33}}){x}}catch(e){print(e,x)}finally{print(x)}try{with(null){}}catch(e){print(e.name)}with('abc')print(length)",
        "33 2\n2\nTypeError\n3",
    ),
    (
        "let x=7,o={x:3,[Symbol.unscopables]:{get x(){throw 4}}};try{with(o){x}}catch(e){print(e,x)}",
        "4 7",
    ),
    (
        "let log='',p=new Proxy({x:1},{has(t,k){log+='H'+k;return k in t},get(t,k){log+='G'+(typeof k==='symbol'?'U':k);return t[k]},set(t,k,v){log+='S'+k;return true},deleteProperty(t,k){log+='D'+k;return true}});function rhs(){log+='R';return 3}with(p){var x=rhs();x=rhs();x+=rhs();typeof x;delete x}print(log)",
        "HxGUHrhsRHxSxHxGUHrhsRHxSxHxGUGxHrhsRHxSxHxGUGxHxGUDx",
    ),
    (
        "let x=3;function test(){'use strict';return this===undefined}with({}){print(test())}with({x:5}){print((()=>x)(),(0,eval)('x'))}",
        "true\n5 3",
    ),
    (
        "let o={x:4};with(o) {var x=5;var y=6;print(x,y)}print(o.x,x,y)",
        "5 6\n5 undefined 6",
    ),
    (
        "let o={x:3};function f(){with(o){try{return ()=>x}finally{x=7}}}print(f()(),typeof x)",
        "7 undefined",
    ),
    (
        "let o={x:4};async function f(){with(o){x+=await Promise.resolve(3);return ()=>x}}f().then(g=>print(g()));gc();drainMicrotasks();print(o.x)",
        "7\n7",
    ),
];
fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str, budget: usize) -> String {
    let mut lines = Vec::new();
    script(source)
        .execute_value_with_output(budget, |args| {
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

#[test]
fn execution_limits_and_static_path() {
    let ordinary = script("var a=2; function f(x){return x+1} f(a)");
    assert!(
        !jsc_rs::bytecode::instructions(&ordinary.bytecode().bytes).any(|op| op
            .unwrap()
            .opcode()
            .name
            == "op_in_by_val")
    );
    assert_eq!(ordinary.execute_value(50).unwrap().to_number(), 3.);
    let local = script("function read(){return this.x} var n=1; Number.isInteger(n)");
    assert!(
        !jsc_rs::bytecode::instructions(&local.bytecode().bytes).any(|op| op
            .unwrap()
            .opcode()
            .name
            == "op_in_by_val")
    );
    assert_eq!(local.execute(50).unwrap().as_bool(), Some(true));
    for source in [
        "with({get x(){let i=400;while(i-->0){}return 1}})x",
        "async function f(){with({x:1}){await x;for(let i=0;i<40;i++)x++}}f()",
        "with(new Proxy({},{has(){let i=300;while(i-->0){}return false}})) typeof x",
    ] {
        let code = script(source);
        assert!(
            matches!(code.execute_value(300), Err(Error::BudgetExceeded(_))),
            "{source}"
        );
        code.execute_value(50_000).unwrap();
    }
}

#[test]
fn object_environments() {
    for &(source, expected) in CASES {
        assert_eq!(output(source, 100_000), expected, "{source}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_object_environments() {
    for &(source, _) in CASES {
        compare(source);
    }
}

#[test]
#[ignore = "requires WEBKIT_SOURCE, NATIVE_JSC and timeout"]
fn pinned_with_stress() {
    let stress =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
            .join("JSTests/stress");
    for file in [
        "proxy-with-statement.js",
        "global-environment-does-not-trap-unscopables.js",
        "values-unscopables.js",
        "global-lexical-variable-with-statement.js",
        "lexical-let-and-with-statement.js",
        "const-and-with-statement.js",
        "eval-func-decl-in-eval-within-with-scope.js",
    ] {
        let source = std::fs::read_to_string(stress.join(file)).unwrap();
        compare(&format!("const testLoopCount=3;\n{source}"));
    }
}
fn compare(source: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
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
        output(source, 800_000),
        String::from_utf8(reference.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}
