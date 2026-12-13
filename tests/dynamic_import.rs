// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    interpreter::{Error, RuntimeValue},
    modules::{self, Evaluation},
    parser::{self, ExprKind},
};
use std::collections::HashMap;

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

#[test]
fn imports_in_expression_positions() {
    let tree = parser::parse_module(&units(
        "import 'static'; import('a',); import.meta.key;
        export async function load(x){return (await import(x)).default}
        export const here=()=>import.meta;",
    ))
    .unwrap();
    assert_eq!(tree.requests, ["static"]);
    assert!(!tree.top_level_await);
    let expressions = &tree.program.expressions;
    assert_eq!(
        expressions
            .iter()
            .filter(|e| matches!(e.kind, ExprKind::ImportMeta))
            .count(),
        2
    );
    assert_eq!(
        expressions
            .iter()
            .filter(|e| matches!(e.kind, ExprKind::DynamicImport(_)))
            .count(),
        2
    );
    parser::parse(&units(
        "import('x').then(f); import((a,b)); new (import('q'))()",
    ))
    .unwrap();
    assert!(parser::parse(&units("function f(){return import.meta}")).is_err());
}

#[test]
fn invalid_import_expressions() {
    for source in [
        "import()",
        "import(,)",
        "import(...xs)",
        "new import('a')",
        "import?.('x')",
        "import('a') = 1",
        "import.meta++",
        "import.meta = 2",
        "import.other",
        "let x=import",
        "import.\\u006deta",
        "import('a',{},3)",
        "function f(){import x from 'x'}",
    ] {
        assert!(parser::parse_module(&units(source)).is_err(), "{source}");
        assert!(parser::parse(&units(source)).is_err(), "{source}");
    }
}

#[test]
fn import_options_and_phase_are_retained() {
    for (src, deferred, options) in [
        ("import('a',{with:{type:'json'}})", false, true),
        ("import.defer('a')", true, false),
        ("import.defer('a',opts,)", true, true),
    ] {
        let text = units(src);
        for tree in [
            parser::parse_module(&text).unwrap().program,
            parser::parse(&text).unwrap(),
        ] {
            assert_eq!(tree.import_options.len(), 1);
            let (&id, info) = tree.import_options.iter().next().unwrap();
            assert!(matches!(
                tree.expressions[id.0].kind,
                ExprKind::DynamicImport(_)
            ));
            assert_eq!((info.deferred, info.options.is_some()), (deferred, options));
        }
        if !deferred {
            jsc_rs::compiler::compile(&text).unwrap();
            continue;
        }
        assert!(matches!(
            jsc_rs::compiler::compile(&text),
            Err(jsc_rs::compiler::Error::Unsupported {
                feature: "deferred import phase",
                ..
            })
        ));
    }
}

type Files = &'static [(&'static str, &'static str)];

fn run(files: Files) -> (Evaluation, String) {
    let files: HashMap<_, _> = files.iter().copied().collect();
    let graph = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    let mut lines = Vec::new();
    let result = graph
        .execute_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    (result, lines.join("\n"))
}

const META: Files = &[
    (
        "main",
        "import {meta, get} from './lib';
        print(import.meta===import.meta,meta===get(),meta===import.meta);
        print(Object.getPrototypeOf(meta)===null,Object.isExtensible(meta),meta.url===meta.filename);
        const d=Object.getOwnPropertyDescriptor(meta,'url');
        print(d.enumerable,d.writable,d.configurable);
        meta.url='changed';gc();print(get().url);",
    ),
    (
        "lib",
        "export const meta=import.meta; export function get(){return import.meta}",
    ),
];

#[test]
fn metadata_belongs_to_the_defining_module() {
    let (state, log) = run(META);
    assert!(matches!(state, Evaluation::Fulfilled(_)));
    assert_eq!(
        log,
        "true true false\ntrue true true\ntrue true true\nchanged"
    );
    let files = HashMap::from([
        (
            "app/main",
            "import {get} from './dir/../lib';print(import.meta.url,get().filename)",
        ),
        ("app/lib", "export const get=()=>import.meta"),
    ]);
    let program = modules::link("app/main", &files)
        .unwrap()
        .compile()
        .unwrap();
    for _ in 0..2 {
        let mut lines = Vec::new();
        program
            .execute_value_with_output(10000, |args| {
                lines.extend(args.iter().map(ToString::to_string))
            })
            .unwrap();
        assert_eq!(lines, ["app/main", "app/lib"]);
    }
}

#[test]
fn script_without_a_loader_returns_rejected_promises() {
    let source = "function fail(){throw 'argument'}
        try{import(fail())}catch(e){print(e)}
        const p=import({toString(){print('convert');throw 'coercion'}});
        print(p instanceof Promise); p.catch(print);
        import('missing').catch(e=>print(e.name));
        import(Symbol()).catch(e=>print(e.name));print('sync')";
    let mut lines = Vec::new();
    jsc_rs::compiler::compile(&units(source))
        .unwrap()
        .execute_value_with_output(10000, |args| lines.push(args[0].to_string()))
        .unwrap();
    assert_eq!(
        lines,
        [
            "argument",
            "convert",
            "true",
            "sync",
            "coercion",
            "TypeError",
            "TypeError"
        ]
    );
}

const CACHE: Files = &[
    (
        "main",
        "const a=import('./dep'), b=import('./dep');print(a===b);
        const first=await a; const second=await b;
        print(first===second,first.x); first.inc();gc();print((await import('./dep')).x);",
    ),
    (
        "dep",
        "print('dep');export let x=await 1;export function inc(){x++}",
    ),
];

#[test]
fn concurrent_requests_share_one_evaluation() {
    let (state, log) = run(CACHE);
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
    assert_eq!(log, "false\ndep\ntrue 1\n2");
}

const RELATIVE: Files = &[
    (
        "main",
        "import * as state from './state';import {load} from './pkg/load';
           const ns=await load('entry'); print(ns.ref===state,ns.n); state.inc();print(ns.n);
           print((await import('./pkg/../state'))===state);",
    ),
    (
        "state",
        "print('once');export let n=3; export function inc(){n++}",
    ),
    (
        "pkg/load",
        "import.meta.url='other';export function load(name){return import('./'+name)}",
    ),
    (
        "pkg/entry",
        "import * as ref from '../state';export {ref};export * from '../state'",
    ),
    ("unused", "this is not valid source"),
];

#[test]
fn relative_to_closure_and_shared_with_static_imports() {
    let (state, log) = run(RELATIVE);
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
    assert_eq!(log, "once\ntrue 3\n4\ntrue");
}

const ERRORS: Files = &[
    (
        "main",
        "for (const key of ['missing','invalid','broken','failed','failed']) {
             try{await import('./'+key)}catch(e){print(e.name)}
        } print('done')",
    ),
    ("invalid", "export const = 2"),
    (
        "broken",
        "import {missing} from './ok'; print('unreachable')",
    ),
    ("ok", "print('not evaluated'); export const x=1"),
    (
        "failed",
        "print('once');await 1;throw new RangeError('failed')",
    ),
];

#[test]
fn errors_reject_and_do_not_poison_the_entry() {
    let (state, log) = run(ERRORS);
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
    assert_eq!(
        log,
        "Error\nSyntaxError\nSyntaxError\nonce\nRangeError\nRangeError\ndone"
    );
}

const RETRY: Files = &[
    (
        "main",
        "for (const key of ['invalid','broken','failed']) {
            let first; try{await import('./'+key)}catch(e){first=e}
            gc();try{await import('./'+key)}catch(e){print(key,e===first)}
        }
        print((await import('./after')).value);",
    ),
    ("invalid", "export const = 2"),
    ("broken", "import {missing} from './after'"),
    ("failed", "import './throws';import './after'"),
    ("throws", "print('once');throw {cause:1}"),
    ("after", "print('later');export const value=7"),
];

const BAD_DEPENDENCY: Files = &[
    (
        "main",
        "for (const name of ['syntax','binding']) {
            let first;
            for(const key of ['left','right','']) {
                try { await import('./'+key+name) } catch(e) {
                    if(key==='left') first=e;
                    gc(); print(name,key,e===first)
                }
            }
        }",
    ),
    ("leftsyntax", "import './syntax'"),
    ("rightsyntax", "import './syntax'"),
    ("syntax", "export const = 1"),
    ("leftbinding", "import './binding'"),
    ("rightbinding", "import './binding'"),
    ("binding", "import {missing} from './ok'"),
    ("ok", "export const present = 1"),
];

const CYCLE: Files = &[
    (
        "main",
        "const a=await import('./a'); const b=await import('./b');print(a.x,b.read(),a.other===b)",
    ),
    (
        "a",
        "import * as other from './b';export {other}; export function inc(n){return n+1} export let x=await inc(other.v);",
    ),
    (
        "b",
        "import {x,inc} from './a';try{print(x)}catch(e){print(e.name)} export const v=await inc(1);export function read(){return x}",
    ),
];
const OVERLAP: Files = &[
    (
        "main",
        "const a=import('./a');const b=import('./b');const both=await Promise.all([a,b]);print(both[0].ns===both[1].ns,both[0].ns.n)",
    ),
    ("a", "export * as ns from './shared'"),
    ("b", "import * as ns from './shared';export {ns}"),
    ("shared", "print('shared');gc();export const n=await 7;"),
];
const RELEASE: Files = &[
    (
        "main",
        "const a=import('./left'), b=import('./right'), c=import('./go');
         gc(); const left=await a; const right=await b; await c;
         print(left.ns===right.ns,left.ns.value);",
    ),
    (
        "gate",
        "export let release;export const wait=new Promise(r=>release=r)",
    ),
    ("left", "export * as ns from './waiting'"),
    ("right", "import * as ns from './waiting';export {ns}"),
    (
        "waiting",
        "import {wait} from './gate'; export const value=await wait;gc();print('resumed')",
    ),
    ("go", "import {release} from './gate';gc();release(42)"),
];
const REJECT: Files = &[
    (
        "main",
        "const a=import('./a'), b=import('./b');let first;
         try{await a}catch(e){first=e} gc();
         try{await b}catch(e){print(e===first,e.reason)}",
    ),
    ("a", "import './bad';print('unreachable')"),
    ("b", "import './bad';print('unreachable')"),
    ("bad", "print('once');await 1;throw {reason:'bad'}"),
];
const PENDING: Files = &[
    (
        "main",
        "const p=import('./back');print('waiting');await p;print('unreachable')",
    ),
    ("back", "import './main';print('unreachable')"),
];
const ORDER: Files = &[
    (
        "main",
        "let p=import({toString(){print('convert');return './dep'}});print('sync');Promise.resolve().then(()=>print('tick'));print((await p).x);",
    ),
    ("dep", "print('dep');export const x=42"),
];
const NESTED: Files = &[
    (
        "main",
        "const a=await import('./dir/a');gc();const b=await a.load();print(a.x,b.value);",
    ),
    (
        "dir/a",
        "const key='./b';export const x=(await import(key)).value;export const load=()=>import(key);",
    ),
    ("dir/b", "print('once');export const value=await 22"),
];
const COERCION: Files = &[
    (
        "main",
        "const key={ [Symbol.toPrimitive](hint){print(hint);return './dep'} };
         print((await import(key)).n);
         const other={toString(){print('first');return {}},valueOf(){print('next');return './dep'}};
         print((await import(other)).n);
         print((await import(['./dep'])).n);
         try{await import({ get toString(){throw 19} })}catch(e){print(e)}
         try{await import(Symbol())}catch(e){print(e.name)}",
    ),
    ("dep", "export const n=3"),
];
const EVAL: Files = &[
    (
        "main",
        "import {load} from './app/loader'; print((await load()).n)",
    ),
    (
        "app/loader",
        r#"export function load(){return eval("import('./dep')")}"#,
    ),
    ("app/dep", "export const n=11"),
];
const THEN: Files = &[
    (
        "main",
        "print(await import('./thenable'));print(await import('./thenable'))",
    ),
    (
        "thenable",
        "print('loaded');export function then(resolve){resolve(19)}",
    ),
];

#[test]
fn cycles_nested_requests_and_shared_static_dependencies() {
    for (input, expected) in [
        (
            RETRY,
            "invalid true\nbroken true\nonce\nfailed true\nlater\n7",
        ),
        (
            BAD_DEPENDENCY,
            "syntax left true\nsyntax right true\nsyntax  true\nbinding left true\nbinding right false\nbinding  false",
        ),
        (ORDER, "convert\nsync\ntick\ndep\n42"),
        (COERCION, "string\n3\nfirst\nnext\n3\n3\n19\nTypeError"),
        (EVAL, "11"),
        (CYCLE, "ReferenceError\n3 3 true"),
        (OVERLAP, "shared\ntrue 7"),
        (RELEASE, "resumed\ntrue 42"),
        (REJECT, "once\ntrue bad"),
        (NESTED, "once\n22 22"),
        (THEN, "loaded\n19\n19"),
    ] {
        let (state, log) = run(input);
        assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
        assert_eq!(log, expected);
    }
    let (state, log) = run(PENDING);
    assert!(matches!(state, Evaluation::Pending));
    assert_eq!(log, "waiting");
}

#[test]
fn synchronous_entry_drains_imports_with_a_fresh_cache_per_execution() {
    let mut files = HashMap::from([
        (
            "main",
            "export let answer=0;
            import('./dep').then(ns=>{answer+=ns.x;gc()});
            import('./dep').then(ns=>answer+=ns.x);gc()",
        ),
        ("dep", "print('init');export const x=await 21"),
    ]);
    let graph = modules::link("main", &files).unwrap();
    files.clear();
    assert!(!graph.is_async());
    assert_eq!(graph.evaluation_order().collect::<Vec<_>>(), ["main"]);
    let script = graph.compile().unwrap();
    for _ in 0..2 {
        let mut lines = Vec::new();
        let RuntimeValue::Object(ns) = script
            .execute_value_with_output(10_000, |args| lines.push(args[0].to_string()))
            .unwrap()
        else {
            panic!("expected namespace");
        };
        assert_eq!(lines, ["init"]);
        assert_eq!(ns.get(&units("answer")).unwrap().to_string(), "42");
    }
}

#[test]
fn dynamic_sources_and_jobs_share_the_execution_budget() {
    let dep = format!("{}export const x=1", " ".repeat(2048));
    let files = HashMap::from([("main", "await import('./dep')"), ("dep", dep.as_str())]);
    let program = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(
            program.execute(500),
            Err(Error::BudgetExceeded(0))
        ));
        assert!(matches!(
            program.execute(10_000),
            Ok(Evaluation::Fulfilled(_))
        ));
    }

    // The static source has already been parsed and compiled when the
    // import requests a new re-exporter of its bindings.
    let files = HashMap::from([
        (
            "main",
            "import {x} from './dep';export const y=(await import('./alias')).x+x",
        ),
        ("alias", "export * from './dep'"),
        ("dep", dep.as_str()),
    ]);
    let program = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    assert!(matches!(
        program.execute(2000),
        Ok(Evaluation::Fulfilled(_))
    ));
}

#[test]
fn resolution_stays_inside_the_virtual_map() {
    let (state, log) = run(&[
        (
            "main",
            "for(const key of ['../escape','./','https://host.invalid/test','absent']) {
            try{await import(key)}catch(e){print(e.name)}
        }
        print((await import('bare')).id)",
        ),
        ("bare", "export const id=import.meta.url"),
    ]);
    assert!(matches!(state, Evaluation::Fulfilled(_)));
    assert_eq!(log, "TypeError\nTypeError\nError\nError\nbare");
}

#[path = "modules/fixture.rs"]
mod fixture;

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_dynamic_modules() {
    let mut diffs = Vec::new();
    for (id, (label, files)) in [
        ("meta", META),
        ("coercion", COERCION),
        ("eval", EVAL),
        ("cache", CACHE),
        ("relative", RELATIVE),
        ("cycle", CYCLE),
        ("overlap", OVERLAP),
        ("release", RELEASE),
        ("reject", REJECT),
        ("nested", NESTED),
        ("then", THEN),
        ("pending", PENDING),
        ("order", ORDER),
        ("retry", RETRY),
        ("errors", ERRORS),
        ("bad_dependency", BAD_DEPENDENCY),
    ]
    .into_iter()
    .enumerate()
    {
        let native = fixture::native(id, files);
        assert!(native.status.success(), "{label}: {native:?}");
        let text = String::from_utf8(native.stdout).unwrap();
        let (state, log) = run(files);
        assert!(
            !matches!(state, Evaluation::Rejected(_)),
            "{label}: {state:?}"
        );
        if text.trim_end() != log {
            diffs.push((label, text, log));
        }
    }
    assert!(diffs.is_empty(), "native vs rust {diffs:?}");
}
