// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for B3 immediate dominators, Dietz pre/post dominance
//! queries, dominance frontiers, Semi-NCA vs Lengauer-Tarjan vs naive
//! fixed-point oracle cross-checks, automatic invalidation, and bounds.

use jsc_rs::b3::{
    BlockId, Dominators, HandleId, Origin, Procedure, ValueError, naive_dominator_sets,
};

fn finish_return(proc: &mut Procedure, block: BlockId, val: i32) {
    let c = proc.add_const32(Origin::NONE, val);
    let r = proc.add_return(Origin::NONE, Some(c)).unwrap();
    proc.append_to_block(block, c).unwrap();
    proc.append_to_block(block, r).unwrap();
}

fn finish_jump(proc: &mut Procedure, block: BlockId, target: BlockId) {
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(block, j).unwrap();
    proc.set_jump(block, target).unwrap();
}

fn finish_branch(
    proc: &mut Procedure,
    block: BlockId,
    pred: i32,
    taken: BlockId,
    not_taken: BlockId,
) {
    let c = proc.add_const32(Origin::NONE, pred);
    let br = proc.add_branch(Origin::NONE, c).unwrap();
    proc.append_to_block(block, c).unwrap();
    proc.append_to_block(block, br).unwrap();
    proc.set_branch(block, taken, not_taken).unwrap();
}

/// Cross-check Semi-NCA, Lengauer-Tarjan, and the independent fixed-point
/// naive dominator oracle on a validated procedure.
fn assert_all_solvers_agree(proc: &Procedure) {
    let semi = Dominators::compute(proc).unwrap();
    let lt = Dominators::compute_with_lengauer_tarjan(proc).unwrap();
    assert_eq!(semi, lt, "Semi-NCA and Lengauer-Tarjan must match exactly");
    semi.self_check(proc).unwrap();
    lt.self_check(proc).unwrap();

    let oracle = naive_dominator_sets(proc).unwrap();
    for b in proc.blocks() {
        let mut dom_set = semi.dominators_of(b).unwrap();
        dom_set.sort();
        assert_eq!(dom_set, oracle[b.index() as usize], "dominators_of({b:?})");
    }
}

#[test]
fn empty_procedure_dominators_are_empty_and_bounded() {
    let mut proc = Procedure::new();
    let dom = proc.dominators().unwrap().clone();
    assert!(proc.has_cached_dominators());
    assert_eq!(dom.block_len(), 0);
    assert!(dom.dominator_tree_pre_order().is_empty());
    assert_eq!(
        dom.idom(BlockId::new(0)),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(BlockId::new(0))
        })
    );
    dom.self_check(&proc).unwrap();
}

#[test]
fn diamond_idoms_queries_and_dominance_frontiers() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    finish_branch(&mut proc, entry, 1, then_, else_);
    finish_jump(&mut proc, then_, merge);
    finish_jump(&mut proc, else_, merge);
    finish_return(&mut proc, merge, 42);

    assert_all_solvers_agree(&proc);
    let dom = proc.dominators().unwrap().clone();
    assert_eq!(dom.idom(entry), Ok(None));
    assert_eq!(dom.idom(then_), Ok(Some(entry)));
    assert_eq!(dom.idom(else_), Ok(Some(entry)));
    assert_eq!(dom.idom(merge), Ok(Some(entry)));
    assert_eq!(dom.idom_children(entry), Ok(&[then_, else_, merge][..]));

    assert_eq!(dom.dominates(entry, merge), Ok(true));
    assert_eq!(dom.strictly_dominates(entry, merge), Ok(true));
    assert_eq!(dom.dominates(entry, entry), Ok(true));
    assert_eq!(dom.strictly_dominates(entry, entry), Ok(false));
    assert_eq!(dom.dominates(then_, merge), Ok(false));
    assert_eq!(dom.dominates(else_, merge), Ok(false));

    assert_eq!(dom.dominators_of(merge), Ok(vec![merge, entry]));
    assert_eq!(dom.strict_dominators_of(merge), Ok(vec![entry]));
    assert_eq!(
        dom.blocks_dominated_by(entry),
        Ok(vec![entry, then_, else_, merge])
    );
    assert_eq!(
        dom.blocks_strictly_dominated_by(entry),
        Ok(vec![then_, else_, merge])
    );

    assert_eq!(dom.dominance_frontier_of(&proc, entry), Ok(vec![]));
    assert_eq!(dom.dominance_frontier_of(&proc, then_), Ok(vec![merge]));
    assert_eq!(dom.dominance_frontier_of(&proc, else_), Ok(vec![merge]));
    assert_eq!(dom.dominance_frontier_of(&proc, merge), Ok(vec![]));
    assert_eq!(
        dom.iterated_dominance_frontier_of(&proc, &[then_, else_]),
        Ok(vec![merge])
    );
}

#[test]
fn cycles_self_loop_and_backedge_to_root_match_oracle() {
    // Loop whose header IS block 0 (root) with a self-looping body block.
    let mut proc = Procedure::new();
    let head = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    finish_branch(&mut proc, head, 1, body, exit);
    finish_branch(&mut proc, body, 0, body, head);
    finish_return(&mut proc, exit, 0);

    assert_all_solvers_agree(&proc);
    let dom = proc.dominators().unwrap().clone();
    assert_eq!(dom.idom(head), Ok(None));
    assert_eq!(dom.idom(body), Ok(Some(head)));
    assert_eq!(dom.idom(exit), Ok(Some(head)));
    assert_eq!(dom.dominates(head, body), Ok(true));
    assert_eq!(dom.dominates(body, head), Ok(false));
    // Self-loop: body is in its own dominance frontier, plus head!
    assert_eq!(dom.dominance_frontier_of(&proc, body), Ok(vec![head, body]));
    assert_eq!(dom.dominance_frontier_of(&proc, head), Ok(vec![head]));
}

#[test]
fn irreducible_two_entry_cycle_matches_oracle() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let a = proc.append_block();
    let b = proc.append_block();
    let exit = proc.append_block();

    finish_branch(&mut proc, entry, 1, a, b);
    finish_branch(&mut proc, a, 1, b, exit);
    finish_branch(&mut proc, b, 1, a, exit);
    finish_return(&mut proc, exit, 0);

    assert_all_solvers_agree(&proc);
    let dom = proc.dominators().unwrap().clone();
    assert_eq!(dom.idom(a), Ok(Some(entry)));
    assert_eq!(dom.idom(b), Ok(Some(entry)));
    assert_eq!(dom.idom(exit), Ok(Some(entry)));
    assert_eq!(dom.dominates(a, b), Ok(false));
    assert_eq!(dom.dominates(b, a), Ok(false));
    assert_eq!(dom.dominance_frontier_of(&proc, a), Ok(vec![b, exit]));
    assert_eq!(dom.dominance_frontier_of(&proc, b), Ok(vec![a, exit]));
    assert_eq!(
        dom.iterated_dominance_frontier_of(&proc, &[a]),
        Ok(vec![a, b, exit])
    );
}

#[test]
fn duplicate_edges_and_unreachable_blocks_match_oracle() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let mid = proc.append_block();
    let exit = proc.append_block();
    let dead1 = proc.append_block();
    let dead2 = proc.append_block();

    // Duplicate edge entry -> [mid, mid], plus dead cycle dead1 <-> dead2 -> mid.
    finish_branch(&mut proc, entry, 1, mid, mid);
    finish_jump(&mut proc, mid, exit);
    finish_return(&mut proc, exit, 1);
    finish_jump(&mut proc, dead1, dead2);
    finish_branch(&mut proc, dead2, 1, dead1, mid);

    assert_all_solvers_agree(&proc);
    let dom = proc.dominators().unwrap().clone();
    assert_eq!(dom.is_reachable(entry), Ok(true));
    assert_eq!(dom.is_reachable(mid), Ok(true));
    assert_eq!(dom.is_reachable(exit), Ok(true));
    assert_eq!(dom.is_reachable(dead1), Ok(false));
    assert_eq!(dom.is_reachable(dead2), Ok(false));
    // Dead predecessor dead2 -> mid must not break idom(mid) == entry.
    assert_eq!(dom.idom(mid), Ok(Some(entry)));
    assert_eq!(dom.idom(exit), Ok(Some(mid)));
    assert_eq!(dom.idom(dead1), Ok(None));
    assert_eq!(dom.dominates(dead1, dead1), Ok(false));
    assert_eq!(dom.dominates(entry, dead1), Ok(false));
    assert_eq!(dom.dominators_of(dead1), Ok(vec![]));
}

#[test]
fn stale_dominators_invalidate_on_edge_rewrites_and_disconnects() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    finish_branch(&mut proc, entry, 1, then_, else_);
    finish_jump(&mut proc, then_, merge);
    finish_jump(&mut proc, else_, merge);
    finish_return(&mut proc, merge, 0);

    let before = proc.dominators().unwrap().clone();
    assert!(proc.has_cached_dominators());
    assert!(!before.is_stale(&proc));
    assert_eq!(before.idom(merge), Ok(Some(entry)));

    // Rewrite entry to branch to [then_, then_] (disconnecting else_).
    assert_eq!(proc.replace_successor(entry, else_, then_), Ok(true));
    assert!(
        !proc.has_cached_dominators(),
        "edge rewrite must invalidate cache"
    );
    assert!(before.is_stale(&proc));
    assert!(matches!(
        before.require_fresh(&proc),
        Err(ValueError::StaleAnalysis { .. })
    ));
    assert!(matches!(
        before.dominance_frontier_of(&proc, then_),
        Err(ValueError::StaleAnalysis { .. })
    ));

    // Fresh dominators reflect that then_ now immediately dominates merge!
    let after = proc.dominators().unwrap().clone();
    assert!(proc.has_cached_dominators());
    assert_eq!(after.idom(merge), Ok(Some(then_)));
    assert_eq!(after.is_reachable(else_), Ok(false));
    assert_all_solvers_agree(&proc);

    // reset_reachability removes else_ and invalidates cache again.
    let removed = proc.reset_reachability();
    assert_eq!(removed, vec![else_]);
    assert!(!proc.has_cached_dominators());
    assert!(after.is_stale(&proc));

    let final_dom = proc.dominators().unwrap().clone();
    assert_eq!(final_dom.idom(merge), Ok(Some(then_)));
    assert_eq!(
        final_dom.idom(else_),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(else_)
        })
    );
    assert_all_solvers_agree(&proc);

    // Explicit invalidate_cfg clears cache and marks snapshot stale.
    proc.invalidate_cfg();
    assert!(!proc.has_cached_dominators());
    assert!(final_dom.is_stale(&proc));
}

#[test]
fn dominators_reject_invalid_cfg_and_out_of_range_handles() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let target = proc.append_block();
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(entry, j).unwrap();
    finish_return(&mut proc, target, 0);

    // Unlinked Jump fails validation before computing dominators.
    assert!(matches!(
        proc.dominators(),
        Err(ValueError::BadEdge { block, .. }) if block == entry
    ));
    assert!(!proc.has_cached_dominators());

    proc.set_jump(entry, target).unwrap();
    let dom = proc.dominators().unwrap().clone();
    let bogus = BlockId::new(10);
    for res in [
        dom.idom(bogus).map(|_| ()),
        dom.is_reachable(bogus).map(|_| ()),
        dom.dominates(entry, bogus).map(|_| ()),
        dom.dominates(bogus, entry).map(|_| ()),
        dom.strictly_dominates(bogus, bogus).map(|_| ()),
        dom.dominators_of(bogus).map(|_| ()),
        dom.blocks_dominated_by(bogus).map(|_| ()),
        dom.dominance_frontier_of(&proc, bogus).map(|_| ()),
        dom.iterated_dominance_frontier_of(&proc, &[bogus])
            .map(|_| ()),
    ] {
        assert_eq!(
            res,
            Err(ValueError::OutOfRange {
                id: HandleId::Block(bogus)
            })
        );
    }
}

#[test]
fn deterministic_small_graph_corpus_matches_lt_and_naive_oracle() {
    // Deterministically generate 40 small valid CFGs (6 blocks each, mixing
    // jumps, branches, backedges, duplicate edges, diamonds, irreducibility,
    // and unreachable blocks) and cross-check Semi-NCA == LT == Naive.
    let mut seed: u64 = 0x5EED_B3D0_0000_0001;
    let mut next_u32 = || -> u32 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };

    for _case in 0..40 {
        let mut proc = Procedure::new();
        let n = 6usize;
        let ids: Vec<BlockId> = (0..n).map(|_| proc.append_block()).collect();
        for (i, &b) in ids.iter().enumerate() {
            let kind = if i == n - 1 { 0 } else { next_u32() % 5 };
            match kind {
                0 => finish_return(&mut proc, b, i as i32),
                1 => {
                    let t = ids[(next_u32() as usize) % n];
                    finish_jump(&mut proc, b, t);
                }
                _ => {
                    let t0 = ids[(next_u32() as usize) % n];
                    let t1 = ids[(next_u32() as usize) % n];
                    finish_branch(&mut proc, b, i as i32, t0, t1);
                }
            }
        }
        assert_all_solvers_agree(&proc);
    }
}

#[test]
fn deep_chain_with_backedge_is_iterative_for_semi_nca_and_lengauer_tarjan() {
    const N: usize = 4_000;
    let mut proc = Procedure::new();
    let ids: Vec<BlockId> = (0..N).map(|_| proc.append_block()).collect();
    for i in 0..(N - 1) {
        finish_jump(&mut proc, ids[i], ids[i + 1]);
    }
    // Last block branches back to block 1 or itself (no recursion in compress/eval).
    let exit = proc.append_block();
    finish_branch(&mut proc, ids[N - 1], 1, ids[1], exit);
    finish_return(&mut proc, exit, 0);

    let semi = Dominators::compute(&proc).unwrap();
    let lt = Dominators::compute_with_lengauer_tarjan(&proc).unwrap();
    assert_eq!(semi, lt);
    assert_eq!(semi.idom(ids[0]), Ok(None));
    assert_eq!(semi.idom(ids[1]), Ok(Some(ids[0])));
    assert_eq!(semi.idom(ids[N - 1]), Ok(Some(ids[N - 2])));
    assert_eq!(semi.idom(exit), Ok(Some(ids[N - 1])));
    assert_eq!(semi.dominates(ids[1], exit), Ok(true));
    assert_eq!(semi.dominates(exit, ids[1]), Ok(false));
}
