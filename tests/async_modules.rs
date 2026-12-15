// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    interpreter::{Error, RuntimeValue},
    modules::{self, AsyncGraph, Evaluation},
};
use std::collections::HashMap;

type Files = &'static [(&'static str, &'static str)];

fn compile(files: Files) -> AsyncGraph {
    let files: HashMap<_, _> = files.iter().copied().collect();
    modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap()
}

fn run(files: Files) -> (Evaluation, String) {
    let mut lines = Vec::new();
    let state = compile(files)
        .execute_with_output(100_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    (state, lines.join("\n"))
}

fn export(state: Evaluation, name: &str) -> String {
    let Evaluation::Fulfilled(RuntimeValue::Object(ns)) = state else {
        panic!("unexpected state {state:?}")
    };
    ns.get(&name.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .to_string()
}

const BRANCHES: Files = &[
    (
        "main",
        "import * as ns from './mid'; import './right'; print('main',ns.x);ns.bump();export {x as answer} from './mid'",
    ),
    ("mid", "export * from './left';print('mid')"),
    (
        "left",
        "print('left'); export let x=await Promise.resolve(40);gc();x++;print('resume',x);export function bump(){x++}",
    ),
    (
        "right",
        "print('right');Promise.resolve().then(()=>print('job'))",
    ),
];

#[test]
fn independent_branches_and_transitive_waits() {
    let (state, log) = run(BRANCHES);
    assert_eq!(log, "left\nright\nresume 41\njob\nmid\nmain 41");
    assert_eq!(export(state, "answer"), "42");
}

const PENDING: Files = &[
    (
        "main",
        "import './slow';import './free';print('unreachable')",
    ),
    (
        "slow",
        "print('start');await new Promise(()=>{});print('unreachable')",
    ),
    ("free", "print('free');await 0;print('done')"),
];

#[test]
fn pending_dependency_does_not_block_independent_jobs() {
    let (state, log) = run(PENDING);
    assert_eq!(log, "start\nfree\ndone");
    assert!(matches!(state, Evaluation::Pending));
}

#[test]
fn rejection_stops_waiters_and_preserves_the_reason() {
    let (state, log) = run(&[
        (
            "main",
            "import './mid';import './free';print('unreachable')",
        ),
        ("mid", "export * from './bad';print('unreachable')"),
        (
            "bad",
            "try {await Promise.reject({code:7})} finally {print('cleanup')}",
        ),
        ("free", "await 1;gc();print('free')"),
    ]);
    assert_eq!(log, "cleanup\nfree");
    let Evaluation::Rejected(RuntimeValue::Object(reason)) = state else {
        panic!("{state:?}")
    };
    assert_eq!(
        reason
            .get(&"code".encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .to_string(),
        "7"
    );
}

#[test]
fn synchronous_graph_uses_a_fresh_realm_each_time() {
    let graph = compile(&[(
        "main",
        "export let x=1; x++; export function then(){throw 'must not assimilate'}",
    )]);
    for _ in 0..2 {
        assert_eq!(export(graph.execute(5000).unwrap(), "x"), "2");
    }
    let (state, log) = run(&[
        ("main", "import './bad';import './later'"),
        ("bad", "throw 'early'"),
        ("later", "print('unreachable')"),
    ]);
    assert_eq!(log, "");
    assert!(matches!(state,Evaluation::Rejected(reason) if reason.to_string()=="early"));
}

#[test]
fn checkpoint_budget_is_shared() {
    let graph = compile(&[("main", "export let n=0;for(let i=0;i<24;i++){n+=await 1}")]);
    assert!(matches!(graph.execute(280), Err(Error::BudgetExceeded(_))));
    assert_eq!(export(graph.execute(10000).unwrap(), "n"), "24");
}

const CYCLE: Files = &[
    (
        "main",
        "import {a} from './a'; import {read} from './b'; print('main',a,read());export default read()",
    ),
    (
        "a",
        "import {b} from './b'; export function twice(n){return n*2} print('a',b);
        export let a=await twice(b);gc();print('end',a)",
    ),
    (
        "b",
        "import * as ns from './a'; try{print(ns.a)}catch(e){print(e.name)}
        export const b=await ns.twice(2);export function read(){return ns.a}print('b',b)",
    ),
];

const RELEASE:Files=&[
    ("main","import * as ns from './receiver';import './sender';print('main',ns.text);export {text} from './receiver'"),
    ("receiver","import {p} from './gate';print('waiting'); const local={suffix:'!'};const fn=()=>local.suffix;
          export let text=(await p)+fn(); gc();eval(\"text += '?'\" );print('received',text)"),
    ("sender","import {release} from './gate';gc();print('sending');release('ok');await 0;print('sent')"),
    ("gate","export let release;export const p=new Promise(resolve=>release=resolve);"),
];

const SHARED: Files = &[
    (
        "main",
        "import './left';import './right';import './base';print('end')",
    ),
    (
        "left",
        "import './mid';print('left');await 0;print('left done')",
    ),
    (
        "mid",
        "import './base';print('mid');Promise.resolve().then(()=>print('tick'))",
    ),
    ("right", "import './base';print('right')"),
    (
        "base",
        "print('base');if(false)await 0;Promise.resolve().then(()=>print('base tick'))",
    ),
];

const REJECT: Files = &[
    ("main", "import './a';import './b';print('unreachable')"),
    ("a", "await Promise.reject('boom')"),
    ("b", "print('other');await 1;print('other done')"),
];

#[test]
fn cycle_hoisting_tdz_and_completion() {
    let (state, log) = run(CYCLE);
    assert_eq!(log, "ReferenceError\nb 4\na 4\nend 8\nmain 8 8");
    assert_eq!(export(state, "default"), "8");
}

#[test]
fn sibling_resolver_and_lexical_captures_survive_gc() {
    let (state, log) = run(RELEASE);
    assert_eq!(log, "waiting\nsending\nreceived ok!?\nsent\nmain ok!?");
    assert_eq!(export(state, "text"), "ok!?");
}

#[test]
fn shared_dependency_batches_ready_ancestors_in_dfs_order() {
    let (state, log) = run(SHARED);
    assert_eq!(
        log,
        "base\nbase tick\nmid\nleft\nright\ntick\nleft done\nend"
    );
    assert!(matches!(state, Evaluation::Fulfilled(_)));
}

const SUBCLASS: Files = &[
    (
        "main",
        "import { answer } from './dep';print('main',answer);export {answer}",
    ),
    (
        "dep",
        "class P extends Promise{static get [Symbol.species](){print('species');return Promise}}
             let x=P.resolve(20);async function* values(){yield x}
             let result=values().next();print('intrinsic',result instanceof P);
             let v=await result;gc();export let answer=v.value+await P.resolve(22)",
    ),
];

#[test]
fn subclass_await_keeps_module_and_generator_promises_intrinsic() {
    let (state, log) = run(SUBCLASS);
    assert_eq!(export(state, "answer"), "42");
    assert_eq!(log, "intrinsic false\nspecies\nspecies\nmain 42");
}

#[path = "modules/fixture.rs"]
mod fixture;

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_async_module_graphs() {
    for (id, files) in [
        BRANCHES,
        CYCLE,
        RELEASE,
        SHARED,
        PENDING,
        REJECT,
        RECOVERY,
        EARLY,
        FAILED_CYCLE,
        ASYNC_LOOP,
        ASYNC_COLLECTION,
        SUBCLASS,
    ]
    .into_iter()
    .enumerate()
    {
        let native = fixture::native(id, files);
        let (state, log) = run(files);
        let actual = String::from_utf8(native.stdout).unwrap();
        let stderr = String::from_utf8(native.stderr).unwrap();
        match state {
            Evaluation::Fulfilled(_) | Evaluation::Pending => {
                assert!(native.status.success(), "fixture {id}: {actual} {stderr}");
                assert_eq!(actual.trim_end(), log, "fixture {id}");
            }
            Evaluation::Rejected(reason) => {
                assert_eq!(
                    native.status.code(),
                    Some(3),
                    "fixture {id}: {actual} {stderr}"
                );
                assert_eq!(
                    actual.trim_end(),
                    format!("{log}\nException: {reason}"),
                    "fixture {id}: {stderr}"
                );
            }
        }
    }
}

const FAILED_CYCLE: Files = &[
    ("main", "import './bad';import './waiting';print('entry')"),
    ("bad", "import './main';await Promise.reject('cycle')"),
    (
        "waiting",
        "import './main';import './slow';print('waiting')",
    ),
    ("slow", "await 1;await 2;print('slow')"),
];

const RECOVERY: Files = &[
    ("main","import {a, read} from './a'; print(a,read(),this===undefined,typeof arguments);"),
    ("a","export let a;try {await {then(resolve,reject){reject(5)}}}catch(e){a=await (e+1)}finally{gc()}
        export function read(){return a} print('recovered',a)"),
];

const EARLY: Files = &[
    (
        "main",
        "import './thrower';import './sibling';print('entry')",
    ),
    ("thrower", "throw 'early'; await 0"),
    ("sibling", "print('sibling')"),
];

#[test]
fn cycle_rejection_prevents_late_wakeups() {
    let (state, log) = run(FAILED_CYCLE);
    assert_eq!(log, "slow");
    assert!(matches!(state, Evaluation::Rejected(reason) if reason.to_string()=="cycle"));
}

#[test]
fn early_throw_in_async_body_and_local_recovery() {
    let (state, log) = run(EARLY);
    assert_eq!(log, "sibling");
    assert!(matches!(state, Evaluation::Rejected(reason) if reason.to_string()=="early"));
    let (state, log) = run(RECOVERY);
    assert_eq!(log, "recovered 6\n6 6 true undefined");
    assert!(matches!(state, Evaluation::Fulfilled(_)));
}

#[test]
fn repeated_budget_exhaustion_is_deterministic() {
    let graph = compile(&[("main", "for(let i=0;i<16;i++){gc(); print(i);await i}")]);
    let check = || {
        let mut steps = Vec::new();
        let result = graph.execute_with_output(175, |args| steps.push(args[0].to_string()));
        let Err(Error::BudgetExceeded(pc)) = result else {
            panic!("{result:?}")
        };
        assert!(!steps.is_empty() && steps.len() < 16, "{steps:?} {pc}");
        (steps, pc)
    };
    assert_eq!(check(), check());
}

#[test]
fn a_nested_shell_checkpoint_drains_as_the_shell_does() {
    // The pinned shell prints a, b, c for this module.
    let graph = compile(&[(
        "main",
        "Promise.resolve().then(()=>print('a')); drainMicrotasks(); print('b'); await 1; print('c')",
    )]);
    let mut lines = Vec::new();
    let result = graph.execute_with_output(5000, |args| lines.push(args[0].to_string()));
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(lines, ["a", "b", "c"]);
}

const ASYNC_LOOP: Files = &[
    (
        "main",
        "import {total} from './sum';print('ready',total);export {total}",
    ),
    (
        "sum",
        "import {stream} from './source';
        export let total=0;
        for await (const value of stream()) {
            total+=value;
            if (total===5) break;
        }
        print('sum',total)",
    ),
    (
        "source",
        "export async function* stream() {
        try {
            for await (const n of [Promise.resolve(1),2,3]) {
                gc();
                yield await Promise.resolve(n+1);
            }
        } finally { await 0;print('closed') }
    }",
    ),
];

#[test]
fn async_loop_waits_for_generator_cleanup_before_importers_run() {
    let (state, log) = run(ASYNC_LOOP);
    assert_eq!(log, "closed\nsum 5\nready 5");
    assert_eq!(export(state, "total"), "5");
}

const ASYNC_COLLECTION: Files = &[
    (
        "main",
        "import {values,closed} from './collect';
        export const answer=values.join(':');print(answer,closed)",
    ),
    (
        "collect",
        "import {stream,read} from './source';
        try {await Array.fromAsync(stream(), async x=>{if(x===2)throw 7;return x})}
        catch(e){print('caught',e,read())}
        export const values=await Array.fromAsync(stream(),async (x,i)=>{await 0;gc();return x+i});
        export const closed=read()",
    ),
    (
        "source",
        "let n=0;export function read(){return n}
        export async function* stream(){try{yield 1;yield 2;yield 3}
            finally{await 0;gc();print('close',++n)}}",
    ),
];

#[test]
fn async_collection_settles_before_importer() {
    let (state, log) = run(ASYNC_COLLECTION);
    assert_eq!(log, "close 1\ncaught 7 1\nclose 2\n1:3:5 2");
    assert_eq!(export(state, "answer"), "1:3:5");
}

#[test]
fn async_collection_preserves_pending_and_rejected_module_states() {
    let (state, log) = run(&[(
        "main",
        "await Array.fromAsync([1],()=>new Promise(()=>{}));print('unexpected')",
    )]);
    assert!(matches!(state, Evaluation::Pending));
    assert!(log.is_empty());
    let (state, log) = run(&[(
        "main",
        "await Array.fromAsync([Promise.reject(51)]);print('unexpected')",
    )]);
    let Evaluation::Rejected(e) = state else {
        panic!("{state:?}")
    };
    assert_eq!(e.to_number(), 51.);
    assert!(log.is_empty());
}
