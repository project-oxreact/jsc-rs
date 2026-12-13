// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    bytecode,
    compiler::{Script, compile},
    modules,
};
use std::collections::HashMap;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn verify(script: &Script) {
    for block in script.layout() {
        bytecode::validate_branches(block.bytes, |pc| block.out_of_line.get(&pc).copied()).unwrap();
        let mut pcs: Vec<_> = bytecode::instructions(block.bytes)
            .map(|i| i.unwrap().offset())
            .collect();
        pcs.push(block.bytes.len());
        let check = |pc| assert!(pcs.binary_search(&pc).is_ok(), "{pc}");
        for handler in block.handlers {
            check(handler.protected.start);
            check(handler.protected.end);
            check(handler.target);
        }
        for &pc in &block.eval_sites {
            check(pc);
        }
        for expr in block.ranges {
            let pc = expr.bytecode.start as usize;
            check(pc);
            check(expr.bytecode.end as usize);
            let origin = block.source.iter().rev().find(|s| s.pc <= pc).unwrap();
            assert!(origin.units.start <= expr.source.start as usize);
            assert!(expr.source.end as usize <= origin.units.end);
            assert!((origin.units.start..=origin.units.end).contains(&(expr.divot as usize)));
        }
    }
}

#[test]
fn repeat_compilation_keeps_handlers_scopes_and_ranges() {
    let source = units(
        r#"let x=3; function f(a){'use strict';try{let n=a+x;return ()=>eval('n')}catch(e){throw e}}
    let read=f(39);gc();read()"#,
    );
    let a = compile(&source).unwrap();
    let b = compile(&source).unwrap();
    verify(&a);
    assert_eq!(a.execute_value(100_000).unwrap().to_string(), "42");
    let layout = a.layout();
    assert_eq!(layout, b.layout());
    assert!(!layout[0].strict && layout[1].strict);
    assert!(!layout[1].handlers.is_empty() && !layout[1].captured.is_empty());
    assert!(!layout[2].eval_sites.is_empty());
    let call = layout[2]
        .ranges
        .iter()
        .find(|e| &source[e.source.start as usize..e.source.end as usize] == units("eval('n')"))
        .unwrap();
    assert!(call.bytecode.start < call.bytecode.end);
}

#[test]
fn repeated_graph_compilation_and_relink() {
    let files = HashMap::from([
        ("main", "import {f} from './lib';export let x=f()"),
        (
            "lib",
            "let n=0;export function f(){try{return ++n}catch(e){throw e}}",
        ),
    ]);
    let graph = modules::link("main", &files).unwrap();
    let a = graph.compile().unwrap();
    verify(&a);
    let b = graph.compile().unwrap();
    assert_eq!(a.layout(), b.layout());
    a.execute_value(100_000).unwrap();
    let cold = modules::link("main", &files).unwrap().compile().unwrap();
    assert_eq!(a.layout(), cold.layout());
    let layout = a.layout();
    assert!(layout.iter().all(|b| b.strict));
    assert_eq!(layout[1].source[0].id, "lib");
    assert!(layout[1].function.as_ref().unwrap().start >= layout[1].source[0].units.start);
}

#[test]
fn repeat_async_graph_compilation_keeps_await_body_origins() {
    let files = HashMap::from([
        (
            "main",
            "import {f} from './dep';export const answer=await f()",
        ),
        (
            "dep",
            "let x=await 41; export async function f(){try{await 0;return x+1}catch(e){throw e}}",
        ),
    ]);
    let graph = modules::link("main", &files).unwrap();
    assert!(graph.compile().is_err());
    let a = graph.compile_async().unwrap();
    let b = graph.compile_async().unwrap();
    let layout = a.layout();
    assert_eq!(layout, b.layout());
    assert!(
        layout
            .iter()
            .any(|block| !block.handlers.is_empty() && block.source[0].id == "dep")
    );
    assert!(matches!(
        a.execute(100_000).unwrap(),
        modules::Evaluation::Fulfilled(_)
    ));
    let cold = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    assert_eq!(a.layout(), cold.layout());
}
