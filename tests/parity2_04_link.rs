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

#[test]
fn reencode_contextual_jumps_and_computed_catch_writes() {
    let source = r"function f() {
        let log='', key={toString(){log+='K';return 'x'}}, obj={x:2};
        aw\u0061it: yield: while (true) {
            try {throw [3]} catch ([v]) {
                obj[key]+=(log+='R',v);
                obj[key]=(log+='S',obj.x+1);
                break await;
            }
        }
        return log+obj.x;
    } f()";
    let units: Vec<_> = source.encode_utf16().collect();
    let lazy = ReparsableScript::new(&units).unwrap();
    assert_eq!(lazy.execute_value(100000).unwrap().to_string(), "KRSK6");
    let eager = compile(&units).unwrap();
    let blocks = eager.layout();
    assert_eq!(blocks, lazy.linked_layout().unwrap());
    assert!(blocks.iter().any(|b| !b.handlers.is_empty()));
    for block in blocks {
        let mut bytes = Vec::new();
        for instruction in jsc_rs::bytecode::instructions(block.bytes) {
            let item = instruction.unwrap();
            let values: Vec<_> = item.operands().map(|operand| operand.value).collect();
            let encoded = jsc_rs::emitter::encode(item.opcode().id, &values, item.width()).unwrap();
            bytes.extend(encoded);
        }
        assert_eq!(bytes, block.bytes);
        jsc_rs::bytecode::validate_branches(&bytes, |pc| block.out_of_line.get(&pc).copied())
            .unwrap();
    }
}

#[test]
fn emitter_cache_validates_version_bounds_offsets_and_metadata() {
    use jsc_rs::bytecode::{GET_BY_ID, Value::*, Width};
    use jsc_rs::emitter::{Bytecode, Emitter, opcode_id};
    let mut emitter = Emitter::new();
    let done = emitter.new_label();
    emitter
        .branch(opcode_id("op_jmp").unwrap(), &[], done)
        .unwrap();
    for _ in 0..100 {
        emitter
            .emit(
                GET_BY_ID,
                &[Register(-6), Register(6), Unsigned(0), Unsigned(1)],
            )
            .unwrap();
    }
    emitter.bind(done).unwrap();
    emitter
        .emit_with_min_width(opcode_id("op_ret").unwrap(), &[Register(6)], Width::Wide32)
        .unwrap();
    let mut code = emitter.finish().unwrap();
    assert_eq!(code.out_of_line.len(), 1);
    let entry = code.cache_bytes().unwrap();
    let len = entry.len();
    let loaded = Bytecode::from_cache(&entry, len).unwrap();
    assert_eq!(loaded.bytes, code.bytes);
    assert_eq!(loaded.metadata_counts, code.metadata_counts);
    assert_eq!(loaded.out_of_line, code.out_of_line);
    assert_eq!(loaded.cache_bytes().unwrap(), entry);
    assert!(Bytecode::from_cache(&entry, len - 1).is_none());
    for i in 0..len {
        assert!(Bytecode::from_cache(&entry[..i], len).is_none());
        let mut bad = entry.clone();
        bad[i] ^= 1;
        assert!(Bytecode::from_cache(&bad, len).is_none());
    }
    code.metadata_counts[GET_BY_ID as usize] += 1;
    assert!(code.cache_bytes().is_none());
    code.metadata_counts[GET_BY_ID as usize] -= 1;
    code.out_of_line.insert(0, 1);
    assert!(code.cache_bytes().is_none());
    code.out_of_line.clear();
    assert!(code.cache_bytes().is_none());
}

#[test]
fn relink_is_atomic_and_requires_the_original_context() {
    fn build(n: i32, url: &str) -> jsc_rs::compiler::Script {
        let text = format!("let x={n};function f(y){{try{{return x+y}}catch(e){{throw e}}}}f(2)");
        let mut script = compile(&text.encode_utf16().collect::<Vec<_>>()).unwrap();
        script.set_source_url(url);
        script
    }
    let original = build(40, "script.js");
    let reference = build(40, "script.js");
    let id = original.tier_id();
    assert_eq!(original.execute_value(100_000).unwrap().to_string(), "42");
    let (mut bindings, bytes) = original.detach_bytecode().unwrap();
    let (_, changed) = build(41, "script.js").detach_bytecode().unwrap();
    let (_, renamed) = build(40, "other.js").detach_bytecode().unwrap();
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 0x80;
    for bad in [&changed, &renamed, &damaged] {
        assert_eq!(bad.len(), bytes.len());
        assert!(bindings.relink(bad, bytes.len()).is_none());
    }
    assert!(bindings.relink(&bytes, bytes.len() - 1).is_none());
    let script = bindings.relink(&bytes, bytes.len()).unwrap();
    assert_ne!(id, script.tier_id());
    assert_eq!(script.layout(), reference.layout());
    assert!(bindings.relink(&bytes, bytes.len()).is_none());
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "42");
    assert_eq!(script.detach_bytecode().unwrap().1, bytes);
}

#[test]
fn stale_schema_and_invalid_targets_fail_even_with_a_valid_checksum() {
    use jsc_rs::emitter::{Bytecode, Emitter, opcode_id};
    let mut builder = Emitter::new();
    let done = builder.new_label();
    builder
        .branch(opcode_id("op_jmp").unwrap(), &[], done)
        .unwrap();
    for _ in 0..200 {
        builder.emit(opcode_id("op_nop").unwrap(), &[]).unwrap();
    }
    builder.bind(done).unwrap();
    builder.emit(opcode_id("op_nop").unwrap(), &[]).unwrap();
    let original = builder.finish().unwrap().cache_bytes().unwrap();
    let end = original.len() - 8;
    let check = |mut entry: Vec<u8>| {
        let hash = entry[..end].iter().fold(0xcbf29ce484222325u64, |h, &byte| {
            (h ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        entry[end..].copy_from_slice(&hash.to_le_bytes());
        Bytecode::from_cache(&entry, entry.len()).is_some()
    };
    assert!(check(original.clone()));
    let mut old = original.clone();
    old[7] = 1;
    assert!(!check(old));
    let mut stale = original.clone();
    stale[8] ^= 1;
    assert!(!check(stale));
    for displacement in [0i32, 1, -1, i32::MAX] {
        let mut invalid = original.clone();
        invalid[end - 4..end].copy_from_slice(&displacement.to_le_bytes());
        assert!(!check(invalid));
    }
}

#[test]
fn graph_images_are_bound_to_relocated_source_labels() {
    let build = |id: &'static str| {
        let files = HashMap::from([(id, "export const result=42")]);
        modules::link(id, &files).unwrap().compile().unwrap()
    };
    let (mut tables, image) = build("alpha").detach_bytecode().unwrap();
    let (_, foreign) = build("bravo").detach_bytecode().unwrap();
    assert_eq!(image.len(), foreign.len());
    assert!(tables.relink(&foreign, foreign.len()).is_none());
    let loaded = tables.relink(&image, image.len()).unwrap();
    assert_eq!(loaded.layout()[0].source[0].id, "alpha");
    loaded.execute_value(100_000).unwrap();
}
