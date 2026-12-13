// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{Cfg, Dominators, PhiPlan, build_cfg, plan_phis, plan_phis_live_in};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn cfg_from(successors: &[Vec<usize>]) -> Cfg {
    let mut blocks = Vec::new();
    for (i, succ) in successors.iter().enumerate() {
        let preds: Vec<usize> = (0..successors.len())
            .filter(|&p| successors[p].contains(&i))
            .collect();
        blocks.push(jsc_rs::dfg::CfgBlock {
            index: i,
            bytes: i..i + 1,
            instruction_offsets: vec![i],
            terminator: "",
            successors: succ.clone(),
            predecessors: preds,
            reachable: true,
            live_in: Default::default(),
            live_out: Default::default(),
        });
    }
    Cfg { blocks }
}

/// Plan phis for `def_blocks` with `live` = set of blocks where the variable
/// is live at head (everything live everywhere if `all_live`).
fn plan_for(
    succ: &[Vec<usize>],
    def_blocks: &[Vec<usize>],
    live: &dyn Fn(usize, u32) -> bool,
) -> (Cfg, PhiPlan) {
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    let plan = plan_phis(&cfg, &dom, def_blocks, live);
    (cfg, plan)
}

#[test]
fn diamond_places_one_phi_per_variable_at_join() {
    // 0 -> {1,2}; 1 -> 3; 2 -> 3; 3 -> {}. defs of var 0 in blocks 1 and 2.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let always_live = |_: usize, _: u32| true;
    let (_, plan) = plan_for(succ, &[vec![1, 2]], &always_live);
    assert_eq!(plan.total_phis(), 1);
    assert_eq!(plan.phis_for(0)[0].block, 3);
    assert_eq!(plan.phis_for(0)[0].variable, 0);
}

#[test]
fn multiple_variables_plan_independently() {
    // Same diamond; var 0 def in 1, var 1 def in 2 -> both get a phi at 3.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let always_live = |_: usize, _: u32| true;
    let (_, plan) = plan_for(succ, &[vec![1], vec![2]], &always_live);
    assert_eq!(plan.total_phis(), 2);
    assert_eq!(
        plan.phis_for(0),
        &[jsc_rs::dfg::PhiPlacement {
            variable: 0,
            block: 3
        }]
    );
    assert_eq!(
        plan.phis_for(1),
        &[jsc_rs::dfg::PhiPlacement {
            variable: 1,
            block: 3
        }]
    );
}

#[test]
fn live_in_pruning_skips_dead_phis() {
    // Diamond; var 0 defined in 1 and 2, but NOT live at head of 3 -> no phi.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let never_live = |_: usize, _: u32| false;
    let (_, plan) = plan_for(succ, &[vec![1, 2]], &never_live);
    assert_eq!(plan.total_phis(), 0);
    // Live only at block 3 -> phi placed; live nowhere -> pruned.
    let live_at_3 = |b: usize, _: u32| b == 3;
    let (_, plan2) = plan_for(succ, &[vec![1, 2]], &live_at_3);
    assert_eq!(plan2.total_phis(), 1);
    assert_eq!(plan2.phis_for(0)[0].block, 3);
}

#[test]
fn loop_header_gets_phi_via_self_frontier_closure() {
    // 0 -> 1; 1 -> {2, 4}; 2 -> 3; 3 -> 1 (back); 4 -> {}.
    // var 0 def in 2 (inside loop): IDF = {1} (header self-frontier).
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 4], vec![3], vec![1], vec![]];
    let always_live = |_: usize, _: u32| true;
    let (_, plan) = plan_for(succ, &[vec![2]], &always_live);
    assert_eq!(plan.total_phis(), 1);
    assert_eq!(plan.phis_for(0)[0].block, 1);
    // def in the footer 3: IDF also {1}.
    let (_, plan2) = plan_for(succ, &[vec![3]], &always_live);
    assert_eq!(plan2.phis_for(0)[0].block, 1);
}

#[test]
fn unreachable_def_blocks_are_filtered() {
    // 0 -> 1; 1 -> {}; unreachable block 5 with def, plus block 5 -> 1 edge
    // making it a predecessor of 1 (1 has preds {0, 5}).
    let succ: &[Vec<usize>] = &[vec![1], vec![], vec![], vec![], vec![], vec![1]];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert!(!dom.is_reachable(5));
    let always_live = |_: usize, _: u32| true;
    let plan = plan_phis(&cfg, &dom, &[vec![5, 1]], &always_live);
    // Def in unreachable 5 is filtered; def in reachable 1 -> DF(1) is
    // empty (1 has preds {0,5}, idom(1)=0, runner 0 == idom stops, runner 5
    // unreachable walks to root adding 1 to df(5) only) -> no phi at all
    // from def 1 either. Total 0 phis; nothing placed at unreachable 5.
    assert_eq!(plan.total_phis(), 0);
    assert!(
        plan.placements
            .iter()
            .all(|v| v.iter().all(|p| p.block != 5))
    );
}

#[test]
fn real_bytecode_if_plans_phi_at_join_and_prunes_by_live_in() {
    // if (a) x=1 else x=2; return x — x (a local) defined in both arms.
    let program = script("function f(a){ let x=0; if (a) x=1; else x=2; return x } f(1)");
    let cfg = build_cfg(&program.function_block(0).unwrap()).unwrap();
    let dom = Dominators::new(&cfg).unwrap();
    // Find the join: a block with >= 2 preds that is not the entry.
    let join = cfg
        .blocks
        .iter()
        .find(|b| b.index != 0 && b.predecessors.len() >= 2)
        .map(|b| b.index);
    // Variable 0 (first local), defs on both arms — approximate def blocks as
    // the two predecessors of the join.
    if let Some(join) = join {
        let def_blocks = vec![cfg.blocks[join].predecessors.clone()];
        let plan = plan_phis_live_in(&cfg, &dom, &def_blocks);
        // With live-in pruning from the real liveness analysis: either the
        // phi is placed at the join (variable live there) or pruned.
        let placed_at_join = plan.phis_for(0).iter().any(|p| p.block == join);
        let live_at_join = cfg.blocks[join].live_in.contains(&0);
        assert_eq!(placed_at_join, live_at_join);
    }
}

#[test]
fn duplicate_def_blocks_place_phi_once() {
    // Diamond; var 0 def listed twice in block 1 (duplicate defs).
    // computePhis seeds the worklist with both; visited-epoch ensures the
    // phi at 3 is planned once.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let always_live = |_: usize, _: u32| true;
    let (_, plan) = plan_for(succ, &[vec![1, 1, 2, 2]], &always_live);
    assert_eq!(plan.total_phis(), 1);
    assert_eq!(plan.phis_for(0).len(), 1);
}

#[test]
fn real_bytecode_diamond_phi_at_the_actual_join() {
    // if (a) x=1; else x=2; return x — local holding x has defs in both arms;
    // the phi lands at the real join block (the block after the branch with
    // >= 2 preds whose live_in contains that local).
    use jsc_rs::dfg::plan_block_phis;
    let program = script("function f(a){ let x=0; if (a) x=1; else x=2; return x } f(1)");
    let fb = program.function_block(0).unwrap();
    let (cfg, _dom, plan) = plan_block_phis(&fb).unwrap();
    // Exactly one local gets a phi, at exactly one block.
    let with_phis: Vec<(u32, Vec<usize>)> = plan
        .placements
        .iter()
        .enumerate()
        .filter(|(_, ps)| !ps.is_empty())
        .map(|(v, ps)| (v as u32, ps.iter().map(|p| p.block).collect()))
        .collect();
    assert_eq!(with_phis.len(), 1, "{with_phis:?}");
    let (var, blocks) = &with_phis[0];
    assert_eq!(blocks.len(), 1);
    let join = blocks[0];
    // The phi block must be a real join (>= 2 predecessors) whose live_in
    // contains the variable (pruned otherwise).
    assert!(cfg.blocks[join].predecessors.len() >= 2);
    assert!(cfg.blocks[join].live_in.contains(var));
}

#[test]
fn real_bytecode_loop_header_phi_location() {
    use jsc_rs::dfg::plan_block_phis;
    let program =
        script("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    let fb = program.function_block(0).unwrap();
    let (cfg, _dom, plan) = plan_block_phis(&fb).unwrap();
    // The loop header is the block with a back-edge predecessor.
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.predecessors.iter().any(|&p| p > b.index))
        .unwrap()
        .index;
    // Some local defined in the loop body must have a phi exactly at the
    // header (loop-carried variable), and its live_in at the header is set.
    let header_phis: Vec<u32> = plan
        .placements
        .iter()
        .enumerate()
        .filter(|(_, ps)| ps.iter().any(|p| p.block == header))
        .map(|(v, _)| v as u32)
        .collect();
    assert!(!header_phis.is_empty(), "no phi at loop header {header}");
    for v in &header_phis {
        assert!(cfg.blocks[header].live_in.contains(v));
    }
}

#[test]
fn diamond_phi_inputs_are_block_defs_from_both_arms() {
    use jsc_rs::dfg::phi_inputs;
    // 0 -> {1,2}; 1 -> 3; 2 -> 3; 3 -> {}. var 0 defined in blocks 1 and 2.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    let always_live = |_: usize, _: u32| true;
    let plan = plan_phis(&cfg, &dom, &[vec![1, 2]], &always_live);
    let inputs = phi_inputs(&cfg, &dom, &[vec![1, 2]], &plan);
    assert_eq!(inputs.len(), 1);
    let phi = &inputs[0];
    assert_eq!(phi.placement.block, 3);
    assert_eq!(phi.placement.variable, 0);
    // Two incoming edges, in predecessor order {1, 2}, each a block def.
    assert_eq!(phi.inputs.len(), 2);
    assert_eq!(phi.inputs[0].from_block, 1);
    assert_eq!(phi.inputs[0].source, jsc_rs::dfg::DefSource::Block(1));
    assert_eq!(phi.inputs[1].from_block, 2);
    assert_eq!(phi.inputs[1].source, jsc_rs::dfg::DefSource::Block(2));
}

#[test]
fn loop_phi_inputs_are_argument_and_back_block() {
    use jsc_rs::dfg::{DefSource, phi_inputs};
    // 0 -> 1; 1 -> {2, 4}; 2 -> 3; 3 -> 1 (back); 4 -> {}. var 0 def in 2.
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 4], vec![3], vec![1], vec![]];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    let always_live = |_: usize, _: u32| true;
    let def_blocks: &[Vec<usize>] = &[vec![2]];
    let plan = plan_phis(&cfg, &dom, def_blocks, &always_live);
    let inputs = phi_inputs(&cfg, &dom, def_blocks, &plan);
    assert_eq!(inputs.len(), 1);
    let phi = &inputs[0];
    assert_eq!(phi.placement.block, 1, "phi at loop header");
    // Header 1 has predecessors {0 (preheader), 3 (back edge)}.
    assert_eq!(phi.inputs.len(), 2);
    let sources: Vec<(usize, DefSource)> = phi
        .inputs
        .iter()
        .map(|i| (i.from_block, i.source))
        .collect();
    // Preheader 0: no def of var 0 in 0, idom chain 0 -> NONE => Argument.
    // Footer 3: no def in 3 either, walk idom 3->2 which defines var 0 => Block(2).
    assert!(sources.contains(&(0, DefSource::Argument)));
    assert!(sources.contains(&(3, DefSource::Block(2))));
}

#[test]
fn phi_to_phi_input_when_predecessor_has_phi() {
    use jsc_rs::dfg::{DefSource, phi_inputs};
    // Inner loop header 3 with back edge 5->3: 0->1; 1->{2,7}; 2->3;
    // 3->{4,5}; 4->5; 5->3; 7->{}. A def in block 2 plans a phi at header 3,
    // and the back-edge predecessor 5 resolves it via the idom walk
    // 5->4->3 to DefSource::Phi(3) — a phi-to-phi input.
    let succ: &[Vec<usize>] = &[
        vec![1],
        vec![2, 7],
        vec![3],
        vec![4, 5],
        vec![5],
        vec![3],
        vec![],
        vec![],
    ];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    let always_live = |_: usize, _: u32| true;
    // Def in 4 (inside the inner loop): DF(4)={5}, DF(5)={3} — the phi
    // lands at header 3.
    let def_blocks: &[Vec<usize>] = &[vec![4]];
    let plan = plan_phis(&cfg, &dom, def_blocks, &always_live);
    let inputs = phi_inputs(&cfg, &dom, def_blocks, &plan);
    let phi3 = inputs
        .iter()
        .find(|p| p.placement.block == 3)
        .expect("phi at inner header 3");
    assert_eq!(phi3.inputs.len(), 2);
    let back = phi3.inputs.iter().find(|i| i.from_block == 5).unwrap();
    // With def in 4, phis land at 5 and 3; the back-edge predecessor 5 carries
    // its own phi -> Phi(5), a genuine phi-to-phi input.
    assert!(
        matches!(back.source, DefSource::Phi(_)),
        "{:?}",
        phi3.inputs
    );
    // The preheader edge 2->3 resolves via the idom walk 2->1->0 to Argument.
    let pre = phi3.inputs.iter().find(|i| i.from_block == 2).unwrap();
    assert_eq!(pre.source, DefSource::Argument);
}

#[test]
fn unreachable_predecessor_edge_is_marked_not_dropped() {
    use jsc_rs::dfg::{DefSource, phi_inputs};
    // 0 -> {1, 2}; 1 -> 3; 2 -> 3; 3 -> {}; unreachable 7 -> 3.
    let succ: &[Vec<usize>] = &[
        vec![1, 2],
        vec![3],
        vec![3],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![3],
    ];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert!(!dom.is_reachable(7));
    let always_live = |_: usize, _: u32| true;
    let def_blocks: &[Vec<usize>] = &[vec![1, 2]];
    let plan = plan_phis(&cfg, &dom, def_blocks, &always_live);
    let inputs = phi_inputs(&cfg, &dom, def_blocks, &plan);
    let phi = &inputs[0];
    assert_eq!(phi.placement.block, 3);
    // 3 has predecessors {1, 2, 7}: all three edges present, 7 marked Argument.
    assert_eq!(phi.inputs.len(), 3);
    let from7 = phi.inputs.iter().find(|i| i.from_block == 7).unwrap();
    assert_eq!(from7.source, DefSource::Argument);
}

#[test]
fn real_bytecode_diamond_and_loop_phi_inputs() {
    use jsc_rs::dfg::plan_block_phi_inputs;
    // Diamond: if/else assigning x.
    let program = script("function f(a){ let x=0; if (a) x=1; else x=2; return x } f(1)");
    let fb = program.function_block(0).unwrap();
    let (cfg, _dom, _plan, inputs) = plan_block_phi_inputs(&fb).unwrap();
    assert!(!inputs.is_empty());
    for phi in &inputs {
        // Every phi block is a real join with one input per predecessor.
        assert!(cfg.blocks[phi.placement.block].predecessors.len() >= 2);
        assert_eq!(
            phi.inputs.len(),
            cfg.blocks[phi.placement.block].predecessors.len()
        );
    }
    // Loop: while with accumulator.
    let program =
        script("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    let fb = program.function_block(0).unwrap();
    let (cfg, _dom, _plan, inputs) = plan_block_phi_inputs(&fb).unwrap();
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.predecessors.iter().any(|&p| p > b.index))
        .unwrap()
        .index;
    let header_phis: Vec<_> = inputs
        .iter()
        .filter(|p| p.placement.block == header)
        .collect();
    assert!(!header_phis.is_empty(), "loop header phis at {header}");
    for phi in header_phis {
        // One input is the preheader edge (Argument or Block from preheader),
        // the other is the back edge (Phi or Block from the body).
        assert_eq!(phi.inputs.len(), 2);
        let has_back = phi.inputs.iter().any(|i| i.from_block > header);
        assert!(has_back);
    }
}
