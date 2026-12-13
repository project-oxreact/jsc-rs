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
        "async function* g(){}",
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
    for &(source, _) in START {
        assert_eq!(
            output(source),
            reference(source).trim_end_matches('\n'),
            "{source}"
        )
    }
}
