// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser::{self, ExprKind};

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
    let error = parser::parse_module(&units("import('a',{with:{type:'json'}})")).unwrap_err();
    assert!(error.message.contains("unsupported"));
}

use jsc_rs::modules::{self, Evaluation};
use std::collections::HashMap;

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

const META:Files=&[
    ("main","import {meta, get} from './lib';
        print(import.meta===import.meta,meta===get(),meta===import.meta);
        print(Object.getPrototypeOf(meta)===null,Object.isExtensible(meta),meta.url===meta.filename);
        const d=Object.getOwnPropertyDescriptor(meta,'url');
        print(d.enumerable,d.writable,d.configurable);
        meta.url='changed';gc();print(get().url);"),
    ("lib","export const meta=import.meta; export function get(){return import.meta}"),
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

#[test]
fn relative_to_closure_and_shared_with_static_imports() {
    let (state, log) = run(&[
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
    ]);
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
    assert_eq!(log, "once\ntrue 3\n4\ntrue");
}

#[test]
fn errors_reject_and_do_not_poison_the_entry() {
    let (state, log) = run(&[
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
    ]);
    assert!(matches!(state, Evaluation::Fulfilled(_)), "{state:?} {log}");
    assert_eq!(
        log,
        "TypeError\nSyntaxError\nSyntaxError\nonce\nRangeError\nRangeError\ndone"
    );
}
