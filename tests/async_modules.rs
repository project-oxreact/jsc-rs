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
