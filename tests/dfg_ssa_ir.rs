// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    BlockId, Edge, GraphBudget, IrBuildError, IrOp, NodeId, NodeOrigin, SkipReason,
    SsaBuildOutcome, ValidationError, build_function_ssa_graph, build_script_ssa_graph,
    build_ssa_graph_or_skip, build_ssa_graph_with_budget, validate_ssa_graph,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn ssa_graph_builds_and_validates_diamond_with_phi_and_upsilons() {
    let program = script(
        "function f(a, b) { let x = 0; if (a < b) { x = a + 1; } else { x = b - 1; } return x; } f(1, 2); f(3, 1);",
    );
    program.execute_value(1_000).unwrap();
    let graph = build_function_ssa_graph(&program, 0).unwrap();
    validate_ssa_graph(&graph).unwrap();

    // Expect at least 4 blocks (entry, then, else, join).
    assert!(
        graph.blocks.len() >= 4,
        "diamond should have >= 4 blocks, got {}",
        graph.blocks.len()
    );
    // Entry block ends in a Branch.
    let entry_term = *graph.block(BlockId(0)).nodes.last().unwrap();
    assert!(matches!(graph.node(entry_term).op, IrOp::Branch { .. }));

    // Join block has a Phi for `x` with 2 Upsilons from distinct predecessors.
    let phis: Vec<NodeId> = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::Phi { .. }))
        .map(|n| n.id)
        .collect();
    assert!(!phis.is_empty(), "diamond join must place at least one Phi");
    let join_phi = phis[0];
    let upsilons = graph.upsilons_for(join_phi);
    assert_eq!(upsilons.len(), 2, "join Phi must receive two Upsilons");
    assert_ne!(upsilons[0].0, upsilons[1].0);
    // Entry block dominates the join block.
    let join_block = graph.node(join_phi).block;
    assert!(graph.dominators.dominates(0, join_block.index()));
    assert_eq!(graph.block(join_block).idom, Some(BlockId(0)));
}

#[test]
fn ssa_graph_builds_and_validates_loop_with_metadata_and_backedge_upsilons() {
    let program = script(
        "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } sum(5);",
    );
    program.execute_value(5_000).unwrap();
    let graph = build_function_ssa_graph(&program, 0).unwrap();
    validate_ssa_graph(&graph).unwrap();

    // Natural loop metadata discovered and attached to blocks.
    assert!(
        !graph.loops.is_empty(),
        "while loop must produce a natural loop"
    );
    let headers: Vec<BlockId> = graph
        .blocks
        .iter()
        .filter(|b| b.is_loop_header)
        .map(|b| b.id)
        .collect();
    assert_eq!(headers.len(), 1, "single while loop has one loop header");
    let header = headers[0];
    assert_eq!(graph.block(header).loop_depth, 1);
    assert_eq!(graph.block(header).loop_header, Some(header));

    // Loop header has Phis for loop-carried variables (s and i) fed from both
    // preheader and backedge!
    let header_phis: Vec<NodeId> = graph
        .block(header)
        .nodes
        .iter()
        .copied()
        .filter(|&id| matches!(graph.node(id).op, IrOp::Phi { .. }))
        .collect();
    assert!(
        header_phis.len() >= 2,
        "loop header should carry Phis for s and i, got {}",
        header_phis.len()
    );
    for &phi in &header_phis {
        let ups = graph.upsilons_for(phi);
        assert!(
            ups.len() >= 2,
            "loop Phi must have entry + backedge Upsilon"
        );
        // At least one Upsilon comes from inside the loop (backedge) and does
        // NOT merely feed the Phi back to itself without modification.
        let has_loop_update = ups
            .iter()
            .any(|(from, _, edge)| graph.block(*from).loop_depth >= 1 && edge.node != phi);
        assert!(
            has_loop_update,
            "loop Phi {phi:?} should receive updated value on backedge: {ups:?}"
        );
    }

    // `i++` records explicit UnsupportedUnaryProfile in skipped_sites without failing.
    assert!(graph.skipped_sites.iter().any(|s| {
        s.opcode == "op_inc" && matches!(s.reason, SkipReason::UnsupportedUnaryProfile { .. })
    }));
}

#[test]
fn ssa_graph_tracks_nested_loop_depths_and_mutated_parameter_joins() {
    let nested = script(
        "function f(n) { let s = 0; let i = 0; let j = 0; while (i < n) { j = 0; while (j < n) { s = s + 1; j++; } i++; } return s; } f(3);",
    );
    nested.execute_value(10_000).unwrap();
    let graph = build_function_ssa_graph(&nested, 0).unwrap();
    validate_ssa_graph(&graph).unwrap();
    assert!(graph.loops.len() >= 2);
    let max_depth = graph.blocks.iter().map(|b| b.loop_depth).max().unwrap_or(0);
    assert_eq!(max_depth, 2, "nested loops must reach loop_depth == 2");

    // Mutated parameter across a branch gets a proper Phi join.
    let param_mut = script("function g(a) { if (a > 0) { a = a + 1; } return a; } g(2); g(-1);");
    param_mut.execute_value(1_000).unwrap();
    let pgraph = build_function_ssa_graph(&param_mut, 0).unwrap();
    validate_ssa_graph(&pgraph).unwrap();
    assert!(
        pgraph
            .nodes
            .iter()
            .any(|n| n.alive && matches!(n.op, IrOp::Phi { .. }))
    );
}

#[test]
fn ssa_graph_reports_unsupported_opcodes_and_budgets_explicitly() {
    // Function with a property delete (`delete o.x` -> op_del_by_val) is
    // outside the supported DFG subset and must be reported explicitly.
    let program = script("function f(o) { return delete o.x; }");
    let block = program.function_block(0).unwrap();
    match build_ssa_graph_or_skip(&block, GraphBudget::default()) {
        SsaBuildOutcome::Skipped {
            skipped_site,
            error,
        } => {
            assert_eq!(skipped_site.reason, SkipReason::UnsupportedOpcode);
            assert!(matches!(
                error,
                IrBuildError::UnsupportedOpcode { .. } | IrBuildError::Cfg(_)
            ));
        }
        SsaBuildOutcome::Built(_) => panic!("property delete should not silently build"),
    }

    // `for (let i = ...)` allocates a per-iteration lexical environment, which
    // is explicitly reported as an unsupported opcode skip.
    let for_let = script(
        "function g(n) { let s = 0; for (let i = 0; i < n; i++) s += (() => i)(); return s; }",
    );
    let fblk = for_let.function_block(0).unwrap();
    match build_ssa_graph_or_skip(&fblk, GraphBudget::default()) {
        SsaBuildOutcome::Skipped { skipped_site, .. } => {
            assert_eq!(skipped_site.reason, SkipReason::UnsupportedOpcode);
            assert_eq!(skipped_site.opcode, "op_create_lexical_environment");
        }
        SsaBuildOutcome::Built(_) => panic!("for-let lexical env should be explicitly skipped"),
    }

    // Tight block and node budgets fail cleanly with BudgetExceeded.
    let diamond = script("let x = 0; if (1 < 2) { x = 3; } else { x = 4; } x");
    let entry = diamond.entry_block();
    let err = build_ssa_graph_with_budget(
        &entry,
        GraphBudget {
            max_blocks: 1,
            max_nodes: 1000,
            max_phase_iterations: 16,
        },
    )
    .unwrap_err();
    assert_eq!(err, IrBuildError::BudgetExceeded { limit: 1 });

    let err = build_ssa_graph_with_budget(
        &entry,
        GraphBudget {
            max_blocks: 64,
            max_nodes: 2,
            max_phase_iterations: 16,
        },
    )
    .unwrap_err();
    assert_eq!(err, IrBuildError::BudgetExceeded { limit: 2 });

    // Script-level entry block builds cleanly for a branchy script.
    let sgraph = build_script_ssa_graph(&diamond).unwrap();
    validate_ssa_graph(&sgraph).unwrap();
}

#[test]
fn validator_catches_structural_dominance_and_phi_upsilon_violations() {
    let program = script(
        "function f(a, b) { let x = 0; if (a < b) { x = a + 1; } else { x = b - 1; } return x; } f(1, 2);",
    );
    program.execute_value(1_000).unwrap();
    let base = build_function_ssa_graph(&program, 0).unwrap();
    validate_ssa_graph(&base).unwrap();

    // 1. Asymmetric CFG edge.
    let mut g = base.clone();
    g.blocks[0].successors.pop();
    assert!(matches!(
        validate_ssa_graph(&g),
        Err(ValidationError::AsymmetricEdge { .. })
    ));

    // 2. Missing Upsilon for a reachable predecessor.
    let mut g = base.clone();
    let upsilon_id = g
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Upsilon { .. }))
        .unwrap()
        .id;
    let ublk = g.node(upsilon_id).block;
    g.blocks[ublk.index()].nodes.retain(|&id| id != upsilon_id);
    g.node_mut(upsilon_id).alive = false;
    assert!(matches!(
        validate_ssa_graph(&g),
        Err(ValidationError::MissingUpsilonForPredecessor { .. })
    ));

    // 3. Dead node referenced by an alive Return edge.
    let mut g = base.clone();
    let ret_id = g
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Return(_)))
        .unwrap()
        .id;
    let IrOp::Return(edge) = g.node(ret_id).op else {
        unreachable!()
    };
    let target = edge.node;
    let tblk = g.node(target).block;
    g.blocks[tblk.index()].nodes.retain(|&id| id != target);
    g.node_mut(target).alive = false;
    assert!(matches!(
        validate_ssa_graph(&g),
        Err(ValidationError::DeadEdgeTarget { .. } | ValidationError::OrphanUpsilon { .. })
    ));

    // 4. Dominance violation: insert a node in one branch arm that reads a node
    //    defined in the sibling arm!
    let mut g = base.clone();
    let add_node = g
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ValueAdd(_, _)))
        .unwrap()
        .id;
    let sub_node = g
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ValueSub(_, _)))
        .unwrap()
        .id;
    let add_blk = g.node(add_node).block;
    let sub_blk = g.node(sub_node).block;
    assert_ne!(add_blk, sub_blk);
    // Make ValueSub read ValueAdd from the non-dominating sibling block!
    g.node_mut(sub_node).op = IrOp::ValueSub(Edge::untyped(add_node), Edge::untyped(add_node));
    assert!(matches!(
        validate_ssa_graph(&g),
        Err(ValidationError::DominanceViolation { .. })
    ));

    // 5. Phi placed after a non-Phi node.
    let mut g = base.clone();
    let phi_id = g
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Phi { .. }))
        .unwrap()
        .id;
    let pblk = g.node(phi_id).block;
    let dummy = g
        .alloc_node(pblk, IrOp::LoopHint, NodeOrigin::new(0), None)
        .unwrap();
    g.blocks[pblk.index()].nodes.insert(0, dummy);
    assert!(matches!(
        validate_ssa_graph(&g),
        Err(ValidationError::PhiNotAtHead { .. })
    ));
}
