// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    modules::{self, Error, Evaluation},
    parser,
};
use std::collections::HashMap;
#[path = "modules/fixture.rs"]
mod fixture;
type Files = &'static [(&'static str, &'static str)];
fn source_map(files: Files) -> HashMap<&'static str, &'static str> {
    files.iter().copied().collect()
}
fn run(files: Files) -> String {
    let graph = modules::link("main", &source_map(files)).unwrap();
    let script = graph.compile_async().unwrap();
    let mut output = String::new();
    for _ in 0..2 {
        let mut lines = vec![];
        let state = script
            .execute_with_output(150_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .unwrap();
        assert!(
            matches!(state, Evaluation::Fulfilled(_)),
            "{state:?} {lines:?}"
        );
        let text = lines.join("\n");
        if !output.is_empty() {
            assert_eq!(text, output)
        }
        output = text;
    }
    output
}
fn native(i: usize, files: Files) {
    let result = fixture::native(i, files);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        run(files),
        String::from_utf8(result.stdout).unwrap().trim_end()
    );
}
const STATIC: Files = &[
    (
        "main",
        r#"import item from './data' /* attributes */ with {t\u0079pe:"j\u0073on",};
 import * as ns from "./data" with {"type":"json"};
 import {forward, all} from "./dir/barrel";
 print(item===forward,all===ns,item===ns.default,Object.keys(ns).join(','));
 print(item.n, item.a[1],item.__proto__,Object.getPrototypeOf(item)===Object.prototype);
 item.n++;gc();print(ns.default.n,all.default.n)"#,
    ),
    (
        "dir/barrel",
        r#"export {default as forward} from "../data" with { type: 'json' };
 export * as all from "../data" with {type:"json"}"#,
    ),
    ("data", r#"{"n":0,"n":41,"a":[null,"😃"],"__proto__":7}"#),
];
const TYPES: Files = &[
    (
        "main",
        r#"import json from './a' with {type:'json'};
 import text from './a' with {type:'text'};
 import './a';
 import raw from './code' with {type:'text'};
 print(json,typeof json,typeof text,text,raw)"#,
    ),
    ("a", "42"),
    ("code", "throw 3"),
];
#[test]
fn static_types_and_reexports() {
    assert_eq!(run(STATIC), "true true true default\n41 😃 7 true\n42 42");
    assert_eq!(run(TYPES), "42 number string 42 throw 3");
    let script = modules::link("main", &source_map(STATIC))
        .unwrap()
        .compile()
        .unwrap();
    script.execute_value(50000).unwrap();
}
#[test]
fn syntax_link_and_type_failures() {
    for source in [
        r#"import "a" with {type:"json","t\u0079pe":"json"}"#,
        r#"import "a" with {kind:"json"}"#,
        r#"import "a" with {type:"JSON"}"#,
    ] {
        assert!(parser::parse_module(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
    for ty in ["css", "webassembly"] {
        let main = format!("import 'a' with {{type:'{ty}'}}");
        assert!(matches!(
            modules::link(
                "main",
                &HashMap::from([("main", main.as_str()), ("a", "42")])
            ),
            Err(Error::UnsupportedRequest { .. })
        ));
    }
    for bad in ["throw 3", "{a:42}", "[1,]", "true false", "// hi\n42"] {
        let files = HashMap::from([("main", "import 'a' with {type:'json'}"), ("a", bad)]);
        assert!(matches!(modules::link("main",&files),Err(Error::Json{module,..}) if module=="a"));
    }
    let files = HashMap::from([
        ("main", "import {x} from 'a' with {type:'json'}"),
        ("a", r#"{"x":42}"#),
    ]);
    assert!(matches!(modules::link("main",&files),Err(Error::MissingExport{name,..}) if name=="x"));
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_static_types() {
    native(1, STATIC);
    native(2, TYPES);
}

const OPTIONS: Files = &[
    (
        "main",
        r#"
 import * as data from './obj' with {type:"json"};
 import {load} from './dir/load';
 JSON.parse=()=>{throw 3};
 let key={toString(){print("convert");gc();return "./obj"}};
 let opts={get with(){print("with");return attrs}};
 let attrs=Object.create({extra:"ignored"});
 Object.defineProperty(attrs,"skip",{get(){throw 1}});
 attrs[Symbol()]=false;
 Object.defineProperty(attrs,"type",{enumerable:true,get(){print("type");return "json"}});
 let p=import(key,(key="wrong",print("argument"),opts));
 print("returned");gc();
 let ns=await p;
 print(ns===data,ns.default===data.default,ns.default.a);
 let result=await load();print(result===ns);
 let t=await import('./obj',{with:{type:'text'}});
 print(t===ns,typeof t.default);
 let other=await import('./new',{with:{type:'json'}});
 print(other.default.b);
 "#,
    ),
    ("obj", r#"{"a":42}"#),
    ("new", r#"{"b":55}"#),
    (
        "dir/load",
        "export function load(){return import('../obj',{with:{type:'json'}})}",
    ),
];
const ERRORS: Files = &[
    (
        "main",
        r#"
 function fail(){print('arg');throw 'arg-error'}
 try{import({toString(){print("bad")}},fail())}catch(e){print(e)}
 for(let options of [null,1,{with:null},{with:'json'},{with:{type:42}},{with:{bad:'a',get type(){print('type');return 'json'}}},{with:{type:'JSON'}},{with:{type:'css'}}]){
    try{await import('./a',options)}catch(e){print(e.name,e.message)}
 }
 let marker={};
 for(let opts of [{get with(){throw marker}},{with:{get type(){throw marker}}}]){
    let p=import('./a',opts);print(p instanceof Promise);
    try{await p}catch(e){print(e===marker)}
 }
 let p=import({toString(){throw marker}},{get with(){print("bad")}});
 try{await p}catch(e){print(e===marker)}
 let attrs={get bad(){print('bad key');return null},get type(){print('bad')}};
 try{await import('./a',{with:attrs})}catch(e){print(e.name)}
 let a=await import('./a',{with:undefined}); print(a.x);
 "#,
    ),
    ("a", "export let x=1"),
];
const PROXY: Files = &[
    (
        "main",
        r#"
 let obj = new Proxy({type:"json",extra:"a"},{
    ownKeys(t){print('keys');return ['extra','type']},
    getOwnPropertyDescriptor(t,k){print('desc',k);return {enumerable:true,configurable:true}},
    get(t,k){print('get',k);return t[k]}
 });
 try {await import('./a',{with:obj})}catch(e){print(e.name)}
 "#,
    ),
    ("a", "42"),
];
#[test]
fn dynamic_options() {
    assert_eq!(
        run(OPTIONS),
        "argument\nconvert\nwith\ntype\nreturned\ntrue true 42\ntrue\nfalse string\n55"
    );
    let log = run(ERRORS);
    assert!(
        log.starts_with("arg\narg-error\nTypeError dynamic import's options should be an object"),
        "{log}"
    );
    assert!(
        log.ends_with("true\ntrue\ntrue\ntrue\ntrue\nbad key\nTypeError\n1"),
        "{log}"
    );
    assert_eq!(
        run(PROXY),
        "keys\ndesc extra\ndesc type\nget extra\nget type\nTypeError"
    );
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_options() {
    native(3, OPTIONS);
    native(4, ERRORS);
    native(5, PROXY);
}
#[test]
fn no_loader_still_observes_options() {
    let s = "let marker={};import('missing',{get with(){print(1);throw marker}}).catch(e=>print(e===marker));import('missing',{with:{type:'json'}}).catch(e=>print(e.message));print(2)";
    let mut lines = vec![];
    jsc_rs::compiler::compile(&s.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(20000, |args| lines.push(args[0].to_string()))
        .unwrap();
    assert_eq!(
        lines,
        ["1", "2", "true", "No module loader for this script"]
    );
}
#[test]
fn type_specific_cache_and_failures() {
    assert_eq!(
        run(&[
            (
                "main",
                r#"let opts={with:{type:'json'}};
 let a=import('./bad',opts),b=import('./bad',opts);let err;
 try{await a}catch(e){print(e.name);err=e}gc();
 try{await b}catch(e){print(e===err)}
 print((await import('./bad')).x);
 let p=import('./a',opts),q=import('./a',opts);
 print(p===q,(await p)===(await q));
 try{await import('./a')}catch(e){print(e.name)}
 print((await import('./a',opts)).default.a);
 try{await import('./bad',{with:{type:"webassembly"}})}catch(e){print(e.name)}
 "#
            ),
            ("bad", "export let x=42"),
            ("a", r#"{"a":1}"#)
        ]),
        "SyntaxError\ntrue\n42\nfalse true\nSyntaxError\n1\nTypeError"
    );
}

#[test]
fn script_referrer_and_foreign_realm_authority() {
    let files = HashMap::from([("dir/data", r#"{"xs":[1,2]}"#)]);
    let text = r#"
    let g=createGlobalObject(), options=g.eval("({with:{type:'json'}})");
    let p=import('./data',options);
    p.then(ns=>{
        gc();
        print(ns.default.xs instanceof Array, ns.default.xs instanceof g.Array);
        let consume=g.eval("(o)=>o.xs[1]");
        print(consume(ns.default));
        ns.default.xs[1]=99;
        return import.defer('./data',options).then(other=>print(other.default===ns.default));
    });
    "#;
    let script = jsc_rs::compiler::compile_with_modules(
        &text.encode_utf16().collect::<Vec<_>>(),
        "dir/entry",
        &files,
    )
    .unwrap();
    for _ in 0..2 {
        let mut log = vec![];
        script
            .execute_value_with_output(80_000, |args| {
                log.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .unwrap();
        assert_eq!(log, ["true false", "2", "true"]);
    }
    // Injecting an options bag never grants a fresh shell realm the entry's loader.
    let src = r#"let g=runString("var p=import.defer('./data',{with:{type:'json'}})");
      g.p.catch(e=>print(e instanceof g.TypeError))"#;
    let script = jsc_rs::compiler::compile_with_modules(
        &src.encode_utf16().collect::<Vec<_>>(),
        "dir/entry",
        &files,
    )
    .unwrap();
    let mut log = vec![];
    script
        .execute_value_with_output(80_000, |args| log.push(args[0].to_string()))
        .unwrap();
    assert_eq!(log, ["true"]);
}

#[test]
fn json_allocation_shares_the_execution_budget() {
    let data = format!("{}[42]", " ".repeat(2048));
    let files = HashMap::from([
        (
            "main",
            "import data from './data' with {type:'json'}; export {data}",
        ),
        ("data", data.as_str()),
    ]);
    let graph = modules::link("main", &files).unwrap();
    let program = graph.compile().unwrap();
    for _ in 0..2 {
        assert!(matches!(
            program.execute_value(1000),
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
        ));
        program.execute_value(10000).unwrap();
    }
}
