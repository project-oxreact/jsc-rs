// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::bytecode::{Value, Width};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::dfg::{
    GraphBudget, IrOp, SkipReason, SsaBuildOutcome, build_function_ssa_graph,
    build_ssa_graph_or_skip, build_ssa_graph_with_budget, clobberize, validate_ssa_graph,
};
use jsc_rs::emitter::{Bytecode, encode, opcode_id};

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn raw_block(chunks: Vec<Vec<u8>>) -> Bytecode {
    Bytecode {
        bytes: chunks.concat(),
        out_of_line: Default::default(),
        metadata_counts: [0; jsc_rs::bytecode::METADATA_COUNT],
    }
}

#[test]
fn real_compiled_named_property_load_and_store_promote_to_get_by_id_and_put_by_id() {
    let prog = compile_script("function f(o, v) { o.x = o.y + v; return o.x; }");
    let graph = build_function_ssa_graph(&prog, 0).expect("build SSA graph for o.x / o.y");
    validate_ssa_graph(&graph).unwrap();

    let gets: Vec<(&str, _)> = graph
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            IrOp::GetById { property, .. } if n.alive => {
                Some((graph.property_name(*property).unwrap(), n.id))
            }
            _ => None,
        })
        .collect();
    let puts: Vec<(&str, _)> = graph
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            IrOp::PutById { property, .. } if n.alive => {
                Some((graph.property_name(*property).unwrap(), n.id))
            }
            _ => None,
        })
        .collect();

    assert!(gets.iter().any(|(name, _)| *name == "y"), "gets: {gets:?}");
    assert!(gets.iter().any(|(name, _)| *name == "x"), "gets: {gets:?}");
    assert!(puts.iter().any(|(name, _)| *name == "x"), "puts: {puts:?}");
    // Unspecialized GetById / PutById conservatively clobber World.
    for &(_, id) in &gets {
        assert!(clobberize(&graph, id).writes_world());
    }
    for &(_, id) in &puts {
        assert!(clobberize(&graph, id).writes_world());
    }
}

#[test]
fn real_compiled_indexed_array_loop_builds_validated_ssa_with_phis_and_by_val_nodes() {
    let prog = compile_script(
        "function sum(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i]; a[i] = s; i++; } return s; }",
    );
    let graph = build_function_ssa_graph(&prog, 0).expect("build SSA graph for array loop");
    validate_ssa_graph(&graph).unwrap();

    assert!(!graph.loops.is_empty(), "expected natural loop");
    let has_get_by_val = graph
        .nodes
        .iter()
        .any(|n| n.alive && matches!(n.op, IrOp::GetByVal { .. }));
    let has_put_by_val = graph
        .nodes
        .iter()
        .any(|n| n.alive && matches!(n.op, IrOp::PutByVal { .. }));
    let has_phi = graph
        .nodes
        .iter()
        .any(|n| n.alive && matches!(n.op, IrOp::Phi { .. }));
    assert!(has_get_by_val, "expected GetByVal in array loop");
    assert!(has_put_by_val, "expected PutByVal in array loop");
    assert!(has_phi, "expected loop header Phi nodes");

    // Canonical numeric index string `"0"` stays GetByVal (not GetById).
    let idx_prog = compile_script("function first(a) { return a['0'] + a[1]; }");
    let idx_graph = build_function_ssa_graph(&idx_prog, 0).unwrap();
    validate_ssa_graph(&idx_graph).unwrap();
    let by_val_count = idx_graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::GetByVal { .. }))
        .count();
    assert_eq!(by_val_count, 2);
}

#[test]
fn real_compiled_function_and_method_calls_wire_callee_receiver_and_arguments() {
    let direct = compile_script("function call2(fn, a, b) { return fn(a, b); }");
    let dgraph = build_function_ssa_graph(&direct, 0).expect("build SSA graph for direct call");
    validate_ssa_graph(&dgraph).unwrap();
    let dcalls: Vec<_> = dgraph
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            IrOp::Call { args, .. } if n.alive => Some((n.id, args.len())),
            _ => None,
        })
        .collect();
    assert_eq!(dcalls.len(), 1, "expected 1 Call node for fn(a, b)");
    assert_eq!(dcalls[0].1, 2, "fn(a, b) has 2 explicit arguments");
    assert!(clobberize(&dgraph, dcalls[0].0).writes_world());

    let prog = compile_script("function run(fn, o, a, b) { let r = fn(a, b); return o.m(r); }");
    let graph = build_function_ssa_graph(&prog, 0).expect("build SSA graph for method call");
    validate_ssa_graph(&graph).unwrap();

    let calls: Vec<_> = graph
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            IrOp::Call { args, .. } if n.alive => Some((n.id, args.len())),
            _ => None,
        })
        .collect();
    assert!(calls.len() >= 2, "expected >= 2 Call nodes: {calls:?}");
    assert!(calls.iter().any(|&(_, argc)| argc == 2));
    assert!(calls.iter().any(|&(_, argc)| argc == 1));
    for &(cid, _) in &calls {
        assert!(clobberize(&graph, cid).writes_world());
    }
}

#[test]
fn raw_op_get_by_id_put_by_id_and_get_length_parse_across_widths() {
    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        let enter = encode(opcode_id("op_enter").unwrap(), &[], Width::Narrow).unwrap();
        let get_id = encode(
            opcode_id("op_get_by_id").unwrap(),
            &[
                Value::Register(-1),
                Value::Register(6),
                Value::Unsigned(3),
                Value::Unsigned(0),
                Value::Unsigned(0),
            ],
            width,
        )
        .unwrap();
        let put_id = encode(
            opcode_id("op_put_by_id").unwrap(),
            &[
                Value::Register(6),
                Value::Unsigned(3),
                Value::Register(-1),
                Value::PutByIdFlags {
                    direct: false,
                    strict: true,
                },
                Value::Unsigned(0),
            ],
            width,
        )
        .unwrap();
        let get_len = encode(
            opcode_id("op_get_length").unwrap(),
            &[
                Value::Register(-2),
                Value::Register(6),
                Value::Unsigned(0),
                Value::Unsigned(0),
            ],
            width,
        )
        .unwrap();
        let ret = encode(
            opcode_id("op_ret").unwrap(),
            &[Value::Register(-2)],
            Width::Narrow,
        )
        .unwrap();

        let code = raw_block(vec![enter, get_id, put_id, get_len, ret]);
        let view = BlockView::new(&code, &[], 2, 1, &[]);
        let graph = build_ssa_graph_with_budget(&view, GraphBudget::default())
            .expect("raw property opcodes build");
        validate_ssa_graph(&graph).unwrap();

        assert!(
            graph
                .nodes
                .iter()
                .any(|n| n.alive && matches!(n.op, IrOp::GetById { .. }))
        );
        assert!(graph.nodes.iter().any(|n| n.alive
            && matches!(
                n.op,
                IrOp::PutById {
                    strict: true,
                    direct: false,
                    ..
                }
            )));
        assert!(
            graph
                .nodes
                .iter()
                .any(|n| n.alive && matches!(n.op, IrOp::GetArrayLength { .. }))
        );
    }
}

#[test]
fn unsupported_opcodes_like_spread_varargs_and_delete_still_skip_explicitly() {
    let prog = compile_script("function f(fn, arr) { return fn(...arr); }");
    let block = prog.function_block(0).unwrap();
    match build_ssa_graph_or_skip(&block, GraphBudget::default()) {
        SsaBuildOutcome::Skipped { skipped_site, .. } => {
            assert_eq!(skipped_site.reason, SkipReason::UnsupportedOpcode);
        }
        SsaBuildOutcome::Built(_) => panic!("spread varargs call should be explicitly skipped"),
    }
}
