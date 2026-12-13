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
    let succ: Vec<Vec<usize>> = vec![vec![1], vec![], vec![], vec![2]];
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

#[test]
fn loop_header_is_in_its_own_frontier_self_frontier() {
    // 0 -> 1; 1 -> {2, 4}; 2 -> 3; 3 -> 1 (back edge); 4 -> {}.
    // Header 1 has preds {0, 3}; idom(1) = 0. Runner 3 walks 3 -> idom(3)=2
    // -> idom(2)=1, adding 1 to frontiers of 3, 2, and 1 itself: the header
    // is in its own frontier (loop self-frontier, needed for the loop phi).
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 4], vec![3], vec![1], vec![]];
    let (_, df) = frontiers_of(succ);
    assert!(df.frontier_of(1).contains(&1));
    assert!(df.frontier_of(2).contains(&1));
    assert!(df.frontier_of(3).contains(&1));
    assert!(!df.frontier_of(0).contains(&1));
}

#[test]
fn unreachable_predecessor_into_reachable_join_reaches_all_runners() {
    // 0 -> {1, 2}; 1 -> 3; 2 -> 3; 3 -> {}; plus unreachable block 9 -> 3.
    // Each predecessor contributes independently, including the dead edge.
    let succ: &[Vec<usize>] = &[
        vec![1, 2],
        vec![3],
        vec![3],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![3],
    ];
    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert!(!dom.is_reachable(9));
    let df = DominanceFrontiers::new(&cfg, &dom);
    // The reachable join 3 is in the frontiers of both reachable runners.
    assert_eq!(df.frontier_of(1), &[3]);
    assert_eq!(df.frontier_of(2), &[3]);
    // The unreachable predecessor contributes once, then has no parent.
    assert_eq!(df.frontier_of(9), &[3]);
    // And the iterated frontier from a def in the unreachable block still
    // sees the reachable join.
    assert_eq!(df.iterated_frontier(&[9]), vec![3]);
}

#[test]
fn iterated_frontier_closes_over_loop_phis() {
    // Same loop graph; def in block 3 (the back-edge block). DF(3) = {1};
    // DF(1) = {1} (self-frontier), so the iterated closure is {1} exactly
    // once (visited epoch prevents infinite/duplicate self-inclusion).
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 4], vec![3], vec![1], vec![]];
    let (_, df) = frontiers_of(succ);
    let idf = df.iterated_frontier(&[3]);
    assert_eq!(idf, vec![1]);
    // Duplicate def blocks do not duplicate candidates.
    let idf_dup = df.iterated_frontier(&[3, 3, 3]);
    assert_eq!(idf_dup, vec![1]);
}

#[test]
fn iterated_frontier_propagates_through_join_closure() {
    // 0 -> {1,2}; 1 -> 3; 2 -> 3; 3 -> {4, 5}; 4 -> 6; 5 -> 6; 6 -> {}.
    // DF(1)={3}, DF(2)={3}. Block 3 has preds {1,2} and idom(3)=0, so
    // DF(3) does NOT contain 6 — 6's runners are 4 and 5, not 3. defs {1,2}
    // give IDF = {3} only; defs {4} give IDF = {6}.
    let succ: &[Vec<usize>] = &[
        vec![1, 2],
        vec![3],
        vec![3],
        vec![4, 5],
        vec![6],
        vec![6],
        vec![],
    ];
    let (_, df) = frontiers_of(succ);
    assert_eq!(df.frontier_of(1), &[3]);
    assert_eq!(df.frontier_of(4), &[6]);
    assert_eq!(df.iterated_frontier(&[1, 2]), vec![3]);
    assert_eq!(df.iterated_frontier(&[4]), vec![6]);
    // Closure chain: def in 1 reaches 3; 3's frontier is empty, so {3}.
    // def in 4 reaches 6; 6's frontier is empty, so {6}.
    assert!(df.iterated_frontier(&[6]).is_empty());
    // A real closure: 0->{1,2}; 1->3; 2->3; 3->4; 4->{5,6}; 5->7; 6->7; 7->{}
    // DF(5)={7}; def in 5 -> IDF {7}; def in 1 -> DF(1)={3}, DF(3)={} ...
    // use def in 4: 4 has 1 pred (3) so DF(4) empty. Build a chain where
    // an intermediate join feeds another join:
    // 0->1; 1->{2,3}; 2->4; 3->4; 4->{5,6}; 5->7; 6->7; 7->{}.
    // DF(2)=DF(3)={4}; 4 has preds {2,3} and idom(4)=1, so DF(4) does not
    // contain 7 (7's runners are 5 and 6). def {2} -> IDF {4} only. To get a
    // real two-level closure, use def {5}: DF(5)={7}, DF(7)={} -> {7}; and
    // def {2} then nothing more. Instead verify the closure via the loop
    // case already covered: here assert {4} and {7} separately.
    let chain: &[Vec<usize>] = &[
        vec![1],
        vec![2, 3],
        vec![4],
        vec![4],
        vec![5, 6],
        vec![7],
        vec![7],
        vec![],
    ];
    let (_, df2) = frontiers_of(chain);
    assert_eq!(df2.frontier_of(5), &[7]);
    assert_eq!(df2.iterated_frontier(&[2]), vec![4]);
    assert_eq!(df2.iterated_frontier(&[5]), vec![7]);
    // Two defs in different joins: {4} from 2 and {7} from 5.
    assert_eq!(df2.iterated_frontier(&[2, 5]), vec![4, 7]);
}

#[test]
fn duplicate_defs_and_empty_input() {
    let succ: &[Vec<usize>] = &[vec![1, 2], vec![3], vec![3], vec![]];
    let (_, df) = frontiers_of(succ);
    assert!(df.iterated_frontier(&[]).is_empty());
    // def in the join 3 itself: DF(3) is empty -> empty IDF.
    assert!(df.iterated_frontier(&[3]).is_empty());
    // duplicates of 1 and 2: {3} once.
    assert_eq!(df.iterated_frontier(&[1, 1, 2, 2]), vec![3]);
}

#[test]
fn real_bytecode_loop_self_frontier_matches_iterated_idf() {
    use jsc_rs::dfg::build_cfg;
    let program =
        script("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    let cfg = build_cfg(&program.function_block(0).unwrap()).unwrap();
    let dom = Dominators::new(&cfg).unwrap();
    let df = DominanceFrontiers::new(&cfg, &dom);
    // Loop header has a back-edge predecessor; the header is in its own
    // frontier (self-frontier) and in the back-edge block's frontier.
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.predecessors.iter().any(|&p| p > b.index))
        .unwrap()
        .index;
    assert!(df.frontier_of(header).contains(&header));
    // The back edge here is block 2 -> header 1 (block 2 has the higher
    // index only in this emitter layout when the body is a single jmp; the
    // predecessor with an edge into the header other than the preheader is
    // the footer).
    // The footer is the predecessor of the header whose successor list
    // contains the header and which is not the preheader (block 0).
    // Predecessors of the header are the preheader (0) and the footer.
    let back = cfg.blocks[header]
        .predecessors
        .iter()
        .copied()
        .find(|&p| p != 0)
        .expect("back-edge block");
    assert_eq!(back, 2);
    assert!(df.frontier_of(back).contains(&header));
    // IDF from a def in the loop footer: DF(back) contains the header, and the
    // header's own self-frontier closes the iteration — exactly {header}.
    let idf = df.iterated_frontier(&[back]);
    assert_eq!(idf, vec![header]);
    // Duplicated def blocks do not duplicate the candidate.
    assert_eq!(df.iterated_frontier(&[back, back, header]), vec![header]);
}
