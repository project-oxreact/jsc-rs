// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{Cfg, Dominators, NONE, build_cfg, naive_dominator_sets};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn func_cfg(source: &str) -> Cfg {
    let program = script(source);
    build_cfg(&program.function_block(0).unwrap()).unwrap()
}

/// Build a small CFG directly from successor lists (entry = 0).
fn cfg_from(successors: &[Vec<usize>]) -> Cfg {
    let mut blocks = Vec::new();
    for (i, succ) in successors.iter().enumerate() {
        let mut preds = Vec::new();
        for (p, s) in successors.iter().enumerate() {
            if s.contains(&i) {
                preds.push(p);
            }
        }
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

/// Cross-check Semi-NCA idoms + pre/post dominance against the independent
/// iterative dominator-set oracle on a small graph.
fn check_against_oracle(cfg: &Cfg) {
    let dom = Dominators::new(cfg).unwrap();
    let oracle = naive_dominator_sets(cfg);
    for (to, dom_set) in oracle.iter().enumerate() {
        if !dom.is_reachable(to) {
            continue;
        }
        for from in 0..cfg.len() {
            if !dom.is_reachable(from) {
                continue;
            }
            let expected = dom_set.contains(&from);
            assert_eq!(
                dom.dominates(from, to),
                expected,
                "dominates({from},{to}) mismatch"
            );
            assert_eq!(
                dom.strictly_dominates(from, to),
                expected && from != to,
                "strictly_dominates({from},{to}) mismatch"
            );
        }
        // idom(to) must be in the oracle dominator set and dominate everything
        // the set claims except to itself.
        let idom = dom.idom(to);
        if to != cfg.entry() {
            assert_ne!(idom, NONE);
            assert!(
                dom_set.contains(&idom),
                "idom({to})={idom} not in oracle set"
            );
            assert!(dom.dominates(idom, to));
        } else {
            assert_eq!(idom, NONE, "root has no idom");
        }
    }
}

#[test]
fn diamond_idom_and_dominance() {
    // 0 -> {1, 2}, 1 -> 3, 2 -> 3 (classic diamond).
    let cfg = cfg_from(&[vec![1, 2], vec![3], vec![3], vec![]]);
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(dom.idom(0), NONE);
    assert_eq!(dom.idom(1), 0);
    assert_eq!(dom.idom(2), 0);
    assert_eq!(dom.idom(3), 0);
    assert!(dom.dominates(0, 3));
    assert!(!dom.dominates(1, 3));
    assert!(!dom.strictly_dominates(0, 0));
    assert!(dom.dominates(0, 0));
    assert_eq!(dom.strict_dominators_of(3), vec![0]);
}

#[test]
fn natural_loop_idom_chain() {
    // 0 -> 1; 1 -> {2, 4}; 2 -> 3; 3 -> 1 (back edge); 4 -> 5.
    let cfg = cfg_from(&[vec![1], vec![2, 4], vec![3], vec![1], vec![5], vec![]]);
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(dom.idom(1), 0);
    assert_eq!(dom.idom(2), 1);
    assert_eq!(dom.idom(3), 2);
    // The loop header 1 dominates the whole loop body.
    assert!(dom.dominates(1, 2));
    assert!(dom.dominates(1, 3));
    assert!(!dom.dominates(2, 1));
    assert_eq!(dom.strict_dominators_of(3), vec![2, 1, 0]);
}

#[test]
fn self_edge_is_handled() {
    // 0 -> {1}; 1 -> {1, 2}; 2 -> {} (block 1 has a self-edge).
    let cfg = cfg_from(&[vec![1], vec![1, 2], vec![]]);
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(dom.idom(1), 0);
    assert_eq!(dom.idom(2), 1);
    assert!(dom.dominates(1, 1));
    assert!(!dom.strictly_dominates(1, 1));
    assert!(dom.dominates(1, 2));
}

#[test]
fn unreachable_blocks_have_no_idom_and_no_dominance() {
    // 0 -> 1; 2 is unreachable (no predecessors); 1 -> {}.
    let mut cfg = cfg_from(&[vec![1], vec![], vec![]]);
    cfg.blocks[2].reachable = false;
    cfg.blocks[2].predecessors.clear();
    cfg.blocks[1].successors.retain(|&s| s != 2);
    let dom = Dominators::new(&cfg).unwrap();
    assert!(!dom.is_reachable(2));
    assert_eq!(dom.idom(2), NONE);
    assert!(!dom.dominates(0, 2));
    assert!(!dom.dominates(2, 0));
    assert!(!dom.dominates(2, 2)); // unreachable blocks are dominated by nothing
    assert!(dom.is_reachable(0));
    assert!(dom.is_reachable(1));
    assert_eq!(dom.idom(1), 0);
}

#[test]
fn real_bytecode_conditional_matches_oracle() {
    let cfg = func_cfg("function f(a){ if (a) return 1; return 2 } f(1)");
    check_against_oracle(&cfg);
}

#[test]
fn real_bytecode_loop_matches_oracle() {
    let cfg =
        func_cfg("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    // The loop header dominates the body and the back-edge source.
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
    assert!(dom.dominates(header, back));
    assert_eq!(dom.idom(header), 0);
}

#[test]
fn real_bytecode_unreachable_tail_has_no_idom() {
    let cfg = func_cfg("function f(){ return 1; return 2 } f()");
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    let dead = cfg
        .blocks
        .iter()
        .find(|b| !b.reachable)
        .expect("dead block")
        .index;
    assert_eq!(dom.idom(dead), NONE);
    assert!(!dom.is_reachable(dead));
}

#[test]
fn larger_chain_matches_oracle() {
    // 0 -> 1 -> 2 -> ... -> 9 -> 10, plus 5 -> 3 (a shortcut back-edge).
    let mut succ: Vec<Vec<usize>> = (0..11).map(|i| vec![i + 1]).collect();
    succ[10] = vec![];
    succ[5].push(3);
    let cfg = cfg_from(&succ);
    check_against_oracle(&cfg);
    let dom = Dominators::new(&cfg).unwrap();
    for i in 1..=10 {
        assert!(dom.dominates(i - 1, i), "{i}");
    }
    // The shortcut 5->3 does not make 5 dominate 3.
    assert!(!dom.dominates(5, 3));
    assert!(dom.dominates(2, 3));
}

#[test]
fn empty_cfg_is_an_explicit_error_not_a_panic() {
    let cfg = Cfg { blocks: vec![] };
    let err = Dominators::new(&cfg).unwrap_err();
    assert_eq!(err, jsc_rs::dfg::DominatorError::EmptyGraph);
}

#[test]
fn chain_just_below_the_semi_nca_bound_matches_oracle_sample() {
    // 20_000-node chain, one block below the Semi-NCA/Lengauer-Tarjan switch.
    let n = jsc_rs::dfg::MAX_NODES_FOR_SEMI_NCA;
    let mut succ: Vec<Vec<usize>> = (0..n)
        .map(|i| if i + 1 < n { vec![i + 1] } else { vec![] })
        .collect();
    succ[10].push(5); // a back edge to keep it non-trivial
    let cfg = cfg_from(&succ);
    let dom = Dominators::new(&cfg).unwrap();
    // On a chain, idom(i) == i-1 for i >= 1 (the back edge 10->5 does not
    // change that: 5..9 are still dominated by their predecessors).
    for i in 1..n {
        assert_eq!(dom.idom(i), i - 1, "idom({i})");
    }
    assert_eq!(dom.idom(0), NONE);
    assert!(dom.dominates(0, n - 1));
    assert!(!dom.dominates(n - 1, 0));
    // Linear idom child list: on a chain each block has exactly one child
    // (its successor), except the back-edge target 5, which also has 10.
    assert_eq!(dom.idom_children(0), &[1]);
    // The back edge 10->5 makes 5 the idom target of both 6 and 10? No:
    // idom(10)=9, and 10 is not an idom child of 5. kids(5) is just [6],
    // kids(9) is [10].
    assert_eq!(dom.idom_children(5), &[6]);
    assert_eq!(dom.idom_children(9), &[10]);
    let total: usize = (0..n).map(|b| dom.idom_children(b).len()).sum();
    assert_eq!(total, n - 1);
}

#[test]
fn graph_above_the_bound_uses_lengauer_tarjan_and_matches_semi_nca() {
    // Same small graph through both paths: build a >20k graph by padding an
    // unreachable tail onto a small reachable core, so both algorithms agree
    // on the reachable part.
    let core = 6usize;
    let pad = jsc_rs::dfg::MAX_NODES_FOR_SEMI_NCA + 1;
    let n = core + pad;
    let mut succ: Vec<Vec<usize>> = vec![vec![]; n];
    // core: 0 -> {1,2}, 1 -> 3, 2 -> 3, 3 -> {4}, 4 -> 5, plus 5 -> 1 loop; 5 -> 0? no: 4 -> {5}, 5 -> {1, 4}
    succ[0] = vec![1, 2];
    succ[1] = vec![3];
    succ[2] = vec![3];
    succ[3] = vec![4];
    succ[4] = vec![5];
    succ[5] = vec![1, 4];
    // unreachable pad blocks: no incoming edges from the core
    let cfg = cfg_from(&succ);
    let dom = Dominators::new(&cfg).unwrap(); // Lengauer-Tarjan path
    let reachable: Vec<usize> = (0..core).collect();
    assert!(reachable.iter().all(|&b| dom.is_reachable(b)));
    assert!((core..n).all(|b| !dom.is_reachable(b)));
    // Cross-check the reachable core against the oracle.
    let core_succ: Vec<Vec<usize>> = succ[..core].to_vec();
    let core_cfg = cfg_from(&core_succ);
    let oracle = naive_dominator_sets(&core_cfg);
    let core_dom = Dominators::new(&core_cfg).unwrap(); // Semi-NCA path
    for (to, dom_set) in oracle.iter().enumerate() {
        for from in 0..core {
            assert_eq!(
                dom.dominates(from, to),
                dom_set.contains(&from),
                "LT dominates({from},{to})"
            );
            assert_eq!(
                core_dom.dominates(from, to),
                dom_set.contains(&from),
                "SemiNCA dominates({from},{to})"
            );
            assert_eq!(dom.idom(to), core_dom.idom(to), "idom agreement at {to}");
        }
    }
    // Unreachable pad blocks: no idom, no dominance.
    for b in (core..n).step_by(997) {
        assert_eq!(dom.idom(b), NONE);
        assert!(!dom.dominates(0, b));
        assert!(!dom.dominates(b, 0));
    }
}

#[test]
fn idom_children_lists_are_linear_and_complete() {
    // 0 -> {1,2,3}; each of 1,2,3 -> 4. idom(1)=idom(2)=idom(3)=0, idom(4)=0,
    // so kids(0)={1,2,3,4}, kids(1..3)={}, kids(4)={}.
    let cfg = cfg_from(&[vec![1, 2, 3], vec![4], vec![4], vec![4], vec![]]);
    let dom = Dominators::new(&cfg).unwrap();
    let mut kids0 = dom.idom_children(0).to_vec();
    kids0.sort_unstable();
    assert_eq!(kids0, vec![1, 2, 3, 4]);
    assert_eq!(dom.idom(4), 0);
    assert!(dom.idom_children(4).is_empty());
    assert!(dom.idom_children(1).is_empty());
    // Total children across all blocks equals reachable block count - 1.
    let total: usize = (0..cfg.len()).map(|b| dom.idom_children(b).len()).sum();
    assert_eq!(total, cfg.len() - 1);
}
