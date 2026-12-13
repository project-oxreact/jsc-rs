// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::modules::{self, Evaluation};
use std::collections::HashMap;
#[path = "modules/fixture.rs"]
mod fixture;
type Files = &'static [(&'static str, &'static str)];
fn run(files: Files) -> String {
    let sources = files.iter().copied().collect::<HashMap<_, _>>();
    let graph = modules::link("main", &sources).unwrap();
    let mut lines = vec![];
    let state = graph
        .compile_async()
        .unwrap()
        .execute_with_output(150000, |args| {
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
    lines.join("\n")
}
const SIMPLE: Files = &[
    (
        "main",
        r#"import defer * as a from './lib';
 import defer * as b from './lib';
 print("before",a===b,a.then,a[Symbol.toStringTag]);
 gc();print(a.n);a.inc();gc();print(b.n);
 "#,
    ),
    (
        "lib",
        "import './sub';print('lib');export let n=41;export function inc(){++n}",
    ),
    ("sub", "print('sub')"),
];
const THROW: Files = &[
    (
        "main",
        r#"import defer * as ns from './bad';let reason;print("before");
 try{print(ns.x)}catch(e){reason=e;print(e.message)}
 gc();try{print(ns.unknown)}catch(e){print(e===reason)}"#,
    ),
    ("bad", "print('bad');throw new Error('marker');export var x"),
];
const TLA: Files = &[
    (
        "main",
        "import defer * as ns from './lib';print('before');print(ns.x)",
    ),
    (
        "lib",
        "import {value} from './dep';print('lib');export let x=value",
    ),
    (
        "dep",
        "print('start');export let value=await 42;print('done')",
    ),
];
const KEYS: Files = &[
    (
        "main",
        r#"import defer * as ns from './lib';print('before');print(Object.keys(ns).join(','));print(ns.x)"#,
    ),
    ("lib", "print('lib');export let x=42"),
];
const MIXED: Files = &[
    (
        "main",
        r#"import defer * as a from './lib'; import * as b from './lib';
 print('before',a===b,a===b);print(a.n);b.inc();print(a.n)"#,
    ),
    (
        "lib",
        "print('lib');export let n=41;export function inc(){++n}",
    ),
];
#[test]
fn deferred_reads() {
    for (files, expected) in [
        (
            SIMPLE,
            "before true undefined Deferred Module\nsub\nlib\n41\n42",
        ),
        (THROW, "before\nbad\nmarker\ntrue"),
        (TLA, "start\ndone\nbefore\nlib\n42"),
        (KEYS, "before\nlib\nx\n42"),
        (MIXED, "lib\nbefore false false\n41\n42"),
    ] {
        assert_eq!(run(files), expected)
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_deferred_reads() {
    for (id, files) in [SIMPLE, THROW, TLA, KEYS, MIXED].into_iter().enumerate() {
        let out = fixture::native(id, files);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            run(files),
            String::from_utf8(out.stdout).unwrap().trim_end()
        );
    }
}

const DYNAMIC: Files = &[
    (
        "main",
        r#"
 import defer * as staticNS from './lib';
 let p=import.defer('./lib'), q=import.defer('./lib');
 let ns=await p;print(ns===await q,ns===staticNS,p===q);
 print('before',ns[Symbol.toStringTag],ns.then);gc();print(ns.x);
 let usual=await import('./lib');usual.inc();print(usual===ns,ns.x);
 print(ns===await import.defer('./lib'));
 "#,
    ),
    (
        "lib",
        "print('lib');export let x=41;export function inc(){x++}",
    ),
];
const LAZY: Files = &[
    (
        "main",
        r#"let ns=await import.defer('./lib');print('before');gc();print(ns.x);let b=await import('./lib');print(b.x)"#,
    ),
    ("lib", "import {x} from './sync';print('lib');export {x}"),
    ("sync", "import {x} from './async';print('sync');export {x}"),
    (
        "async",
        "print('early');export const x=await 42;print('ready')",
    ),
];
const PHASE_ERR: Files = &[
    (
        "main",
        r#"
 try{await import.defer('./bad')}catch(e){print(e)}
 let ns=await import.defer('./lib');let marker;
 try{print(ns.missing)}catch(e){marker=e;print(e.name)}
 try{await import('./lib')}catch(e){print(e===marker)}
 try{await import.defer('./lib');print('unexpected')}catch(e){print('cached',e===marker)}
 "#,
    ),
    ("lib", "print('once');throw new Error('fail')"),
    ("bad", "await Promise.reject('tla')"),
];
const DEFER_JSON: Files = &[
    (
        "main",
        r#"
 let ns=await import.defer('./data',{get with(){print('with');return {type:'json'}}});
 print(ns[Symbol.toStringTag],ns.default.x);
 let normal=await import('./data',{with:{type:'json'}}); print(ns===normal,ns.default===normal.default);
 "#,
    ),
    ("data", r#"{"x":42}"#),
];
#[test]
fn dynamic_phase() {
    assert_eq!(
        run(DYNAMIC),
        "true true false\nbefore Deferred Module undefined\nlib\n41\nfalse 42\ntrue"
    );
    assert_eq!(run(LAZY), "early\nready\nbefore\nsync\nlib\n42\n42");
    assert_eq!(run(PHASE_ERR), "tla\nonce\nError\ntrue\ncached true");
    assert_eq!(run(DEFER_JSON), "with\nDeferred Module 42\nfalse true");
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_dynamic_phase() {
    for (id, files) in [DYNAMIC, LAZY, PHASE_ERR, DEFER_JSON]
        .into_iter()
        .enumerate()
    {
        let out = fixture::native(id + 10, files);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            run(files),
            String::from_utf8(out.stdout).unwrap().trim_end()
        );
    }
}

#[test]
fn suspended_deferred_dependencies_and_budget() {
    let sources = HashMap::from([
        ("main", "await import.defer('./lib'); print('bad')"),
        ("lib", "import './slow';print('bad')"),
        ("slow", "gc();await new Promise(()=>{})"),
    ]);
    let program = modules::link("main", &sources)
        .unwrap()
        .compile_async()
        .unwrap();
    assert!(matches!(
        program
            .execute_with_output(30_000, |_| panic!("ran pending body"))
            .unwrap(),
        Evaluation::Pending
    ));
    let sources = HashMap::from([
        ("main", "import defer * as ns from './lib';ns.x"),
        ("lib", "let x=0;for(let i=0;i<64;++i)x+=i;export {x}"),
    ]);
    let script = modules::link("main", &sources).unwrap().compile().unwrap();
    for _ in 0..2 {
        assert!(matches!(
            script.execute_value(200),
            Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
        ));
        script.execute_value(100_000).unwrap();
    }
    let never = HashMap::from([
        ("main", "import defer * as ns from './lib';void ns;"),
        ("lib", "throw 42"),
    ]);
    modules::link("main", &never)
        .unwrap()
        .compile()
        .unwrap()
        .execute_value(10000)
        .unwrap();
}

const REENTRY: Files = &[
    (
        "main",
        "import defer * as ns from './lib';print('before');print(ns.x)",
    ),
    (
        "lib",
        r#"import defer * as self from './lib';try{print(self.x)}catch(e){print(e.name,e.message)} export const x=42"#,
    ),
];
const REEXPORT: Files = &[
    (
        "main",
        "import {ns} from './barrel'; print('before');gc(); print('x' in ns,ns.x)",
    ),
    ("barrel", "import defer * as ns from './lib'; export {ns}"),
    ("lib", "print('lib');export let x=42"),
];
const ALIAS: Files = &[
    (
        "main",
        r#"import defer * as ns from './lib';let o={n:0};function key(){o.n++;return 'x'};print('before');print(ns[key()],o.n);print(Object.getOwnPropertyDescriptor(ns,'x').value)"#,
    ),
    ("lib", "print('lib');export let x=42"),
];
const READINESS: Files = &[
    (
        "main",
        r#"import defer * as ns from './lib';try{print(ns.x)}catch(e){print(e.name,e.message)}"#,
    ),
    ("lib", "import './main';print('lib');export let x=42"),
];
#[test]
fn synchronous_readiness() {
    let msg = "TypeError Unable to synchronously evaluate deferred module";
    assert_eq!(run(READINESS), msg);
    assert_eq!(run(REENTRY), format!("before\n{msg}\n42"));
    assert_eq!(run(REEXPORT), "before\nlib\ntrue 42");
    assert_eq!(run(ALIAS), "before\nlib\n42 1\n42");
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_synchronous_readiness() {
    for (id, files) in [READINESS, REENTRY, REEXPORT, ALIAS]
        .into_iter()
        .enumerate()
    {
        let out = fixture::native(id + 20, files);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            run(files),
            String::from_utf8(out.stdout).unwrap().trim_end()
        );
    }
}
