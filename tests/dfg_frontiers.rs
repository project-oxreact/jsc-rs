// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{Cfg, DominanceFrontiers, Dominators, build_cfg};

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

fn frontiers_of(successors: &[Vec<usize>]) -> (Cfg, DominanceFrontiers) {
    let cfg = cfg_from(successors);
    let dom = Dominators::new(&cfg).unwrap();
    let df = DominanceFrontiers::new(&cfg, &dom);
    (cfg, df)
}

#[test]
fn diamond_frontier_is_the_join_block() {
    // 0 -> {1, 2}; 1 -> 3; 2 -> 3; 3 -> {}.
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let (_, df) = frontiers_of(succ);
    // idom(3) = 0. Runners: predecessors of 3 are 1 and 2; walking idom(1)=0
    // stops at idom(3)=0 immediately, so only... walk: runner=1 != idom(3)=0
    // -> frontier[1] += 3, runner = idom(1) = 0 == idom(3) stop. Same for 2.
    assert_eq!(df.frontier_of(1), &[3]);
    assert_eq!(df.frontier_of(2), &[3]);
    assert!(df.frontier_of(0).is_empty());
    assert!(df.frontier_of(3).is_empty());
    assert!(df.has_frontier(1));
    assert!(!df.has_frontier(0));
}

#[test]
fn nested_loop_frontiers_include_header_and_exit_join() {
    // 0 -> 1; 1 -> {2, 5}; 2 -> 3; 3 -> 4; 4 -> {1, 5}? Keep classic:
    // header 1, body 2->3->4, back edge 4->1, exit 1->5, 5->{}. Join at 1 has
    // preds {0, 4}; idom(1) = 0, so frontier[4] gets 1 (runner 4 walks to idom 0).
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 5], vec![3], vec![4], vec![1], vec![]];
    let (_, df) = frontiers_of(succ);
    // Block 1 has 2 preds (0 and 4): runners 0 and 4 walk to idom(1)=0.
    // runner=0 == idom(1) -> nothing. runner=4: frontier[4] += 1, then
    // idom(4)=3, frontier[3] += 1, idom(3)=2, frontier[2] += 1, idom(2)=1,
    // frontier[1] += 1, idom(1)=0 == idom(1) stop.
    assert_eq!(df.frontier_of(4), &[1]);
    assert_eq!(df.frontier_of(3), &[1]);
    assert_eq!(df.frontier_of(2), &[1]);
    assert_eq!(df.frontier_of(1), &[1]);
    assert!(df.frontier_of(0).is_empty());
    // Block 5 has 1 pred -> no frontier contribution from it.
    assert!(df.frontier_of(5).is_empty());
}

#[test]
fn unreachable_blocks_have_empty_frontiers() {
    // 0 -> 1; 1 -> {}; 2 is unreachable (no preds), 3 -> 2.
    let mut succ: Vec<Vec<usize>> = vec![vec![1], vec![], vec![], vec![2]];
    // mark 2,3 unreachable by construction: no path from 0
    let cfg = cfg_from(&succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert!(!dom.is_reachable(2));
    assert!(!dom.is_reachable(3));
    let df = DominanceFrontiers::new(&cfg, &dom);
    assert!(df.frontier_of(2).is_empty());
    assert!(df.frontier_of(3).is_empty());
    assert!(df.frontier_of(0).is_empty());
    assert!(df.frontier_of(1).is_empty());
    // Fix succ local to keep clippy happy about the unused mut.
    succ.clear();
    let _ = succ;
}

#[test]
fn real_bytecode_if_join_frontier() {
    // if (a) return 1; return 2  — the graph has joins at the branch and after.
    let program = script("function f(a){ if (a) return 1; return 2 } f(1)");
    let cfg = build_cfg(&program.function_block(0).unwrap()).unwrap();
    let dom = Dominators::new(&cfg).unwrap();
    let df = DominanceFrontiers::new(&cfg, &dom);
    // Every block with >= 2 predecessors contributes to some frontier; find
    // the blocks with 2+ preds and check at least one frontier is non-empty.
    let multi_pred: Vec<usize> = (0..cfg.len())
        .filter(|&b| cfg.blocks[b].predecessors.len() >= 2)
        .collect();
    assert!(!multi_pred.is_empty());
    let any_frontier = (0..cfg.len()).any(|b| df.has_frontier(b));
    assert!(any_frontier);
    // A block with a single predecessor contributes nothing by itself.
    for &b in &multi_pred {
        // the join block itself may appear in its own predecessors' chains
        let _ = b;
    }
}

#[test]
fn real_bytecode_loop_frontier_is_header() {
    let program =
        script("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    let cfg = build_cfg(&program.function_block(0).unwrap()).unwrap();
    let dom = Dominators::new(&cfg).unwrap();
    let df = DominanceFrontiers::new(&cfg, &dom);
    // Find the loop header (predecessor with higher index) and check the
    // header is in the frontier of the back-edge block (and its body chain).
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.predecessors.iter().any(|&p| p > b.index))
        .unwrap()
        .index;
    let back = cfg.blocks[header]
        .predecessors
        .iter()
        .copied()
        .find(|&p| p > header)
        .unwrap();
    assert!(df.frontier_of(back).contains(&header));
    assert!(df.frontier_of(header).contains(&header));
}
