// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{ReparsableScript, compile},
    modules,
};
use std::collections::HashMap;

#[test]
fn lazy_catch_layout_and_branches() {
    let source = "function f(n){let x; outer:while(n--){try{throw [42]}catch([v,g=()=>v]){x=g;break outer}}gc();return x()}f(1)";
    let units: Vec<_> = source.encode_utf16().collect();
    let lazy = ReparsableScript::new(&units).unwrap();
    assert_eq!(lazy.execute_value(100000).unwrap().to_string(), "42");
    let eager = compile(&units).unwrap();
    let blocks = eager.layout();
    assert_eq!(blocks, lazy.linked_layout().unwrap());
    let block = &blocks[1];
    let sites = block.linked_sites().unwrap();
    assert!(!block.dead_temporaries.is_empty());
    assert!(sites.iter().any(|s| s.branch_target.is_some()));
    for target in sites.iter().filter_map(|s| s.branch_target) {
        assert!(sites.iter().any(|s| s.pc.start == target));
    }
    for (end, slots) in block.dead_temporaries {
        assert!(*end == block.bytes.len() || sites.iter().any(|s| s.pc.start == *end));
        assert!(slots.end <= block.locals);
    }
}

#[test]
fn relocated_module_origin_is_relative_to_its_own_source() {
    let src = "export function f(){try{throw [1]}catch([v]){return v+2}}";
    let files = HashMap::from([
        ("main", "import {f} from './lib';export let result=f()"),
        ("lib", src),
    ]);
    let script = modules::link("main", &files).unwrap().compile().unwrap();
    let blocks = script.layout();
    let sites = blocks[1].linked_sites().unwrap();
    assert!(sites.iter().all(|s| s.source_id == Some("lib")));
    let add = sites.iter().find(|s| s.opcode.name == "op_add").unwrap();
    // The parser anchors ordinary binary operations at the expression start.
    assert_eq!(add.position, src.find("v+2"));
    assert!(
        sites
            .iter()
            .filter_map(|s| s.position)
            .all(|pos| pos <= src.len())
    );
}
