// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for B3 loop backedge discovery, natural loop bodies,
//! loop nesting, irreducible CFG handling, duplicate edges, unreachable blocks,
//! invalidation, checked errors, and independent reference comparisons.

use jsc_rs::b3::{
    BlockId, CfgEdge, Dominators, HandleId, NaturalLoops, Origin, Procedure, ValueError,
    naive_dominator_sets,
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

/// Independent brute-force natural-loop reference oracle:
/// - Computes reachable blocks & dominator sets via `naive_dominator_sets`.
/// - Finds all reachable edges `u -> h` where `h` dominates `u`.
/// - For each header `h`, computes its body as all reachable blocks that can
///   reach some footer `u` without passing through `h` (plus `h` itself),
///   using a fresh iterative BFS over reversed reachable edges.
/// - Independently tests reducibility via Tarjan's characterization:
///   removing all dominating backedges yields a DAG iff the reachable CFG
///   is reducible!
struct ReferenceLoop {
    header: BlockId,
    body: Vec<BlockId>,
    footers: Vec<BlockId>,
}

fn reference_natural_loops(proc: &Procedure) -> (Vec<ReferenceLoop>, bool) {
    let n = proc.block_len();
    let doms = naive_dominator_sets(proc).unwrap();
    let reachable_vec = proc.reachable_blocks();
    let mut is_reach = vec![false; n];
    for &b in &reachable_vec {
        is_reach[b.index() as usize] = true;
    }

    // Collect backedges per header.
    let mut headers: Vec<(BlockId, Vec<BlockId>)> = Vec::new();
    for &h in &reachable_vec {
        let mut footers = Vec::new();
        for &u in &reachable_vec {
            if proc.successors_of(u).is_some_and(|s| s.contains(&h))
                && doms[u.index() as usize].binary_search(&h).is_ok()
            {
                footers.push(u);
            }
        }
        if !footers.is_empty() {
            footers.sort();
            footers.dedup();
            headers.push((h, footers));
        }
    }

    let mut result = Vec::new();
    for (h, footers) in &headers {
        let mut in_body = vec![false; n];
        let mut queue = Vec::new();
        in_body[h.index() as usize] = true;
        for &f in footers {
            if !in_body[f.index() as usize] {
                in_body[f.index() as usize] = true;
                queue.push(f);
            }
        }
        while let Some(cur) = queue.pop() {
            for &p in &reachable_vec {
                if !in_body[p.index() as usize]
                    && proc.successors_of(p).is_some_and(|s| s.contains(&cur))
                {
                    in_body[p.index() as usize] = true;
                    queue.push(p);
                }
            }
        }
        let body: Vec<BlockId> = reachable_vec
            .iter()
            .copied()
            .filter(|b| in_body[b.index() as usize])
            .collect();
        result.push(ReferenceLoop {
            header: *h,
            body,
            footers: footers.clone(),
        });
    }

    // Independent reducibility check (Kahn's topological sort on the reachable
    // CFG with all dominating backedges removed): acyclic iff reducible!
    let mut in_degree = vec![0usize; n];
    let mut fwd_adj: Vec<Vec<BlockId>> = vec![Vec::new(); n];
    for &u in &reachable_vec {
        let mut succs = proc.successors_of(u).unwrap_or(&[]).to_vec();
        succs.sort();
        succs.dedup();
        for v in succs {
            if !is_reach[v.index() as usize] {
                continue;
            }
            let is_backedge = doms[u.index() as usize].binary_search(&v).is_ok();
            if !is_backedge {
                fwd_adj[u.index() as usize].push(v);
                in_degree[v.index() as usize] += 1;
            }
        }
    }
    let mut ready: Vec<BlockId> = reachable_vec
        .iter()
        .copied()
        .filter(|b| in_degree[b.index() as usize] == 0)
        .collect();
    let mut visited_count = 0usize;
    while let Some(u) = ready.pop() {
        visited_count += 1;
        for &v in &fwd_adj[u.index() as usize] {
            let deg = &mut in_degree[v.index() as usize];
            *deg -= 1;
            if *deg == 0 {
                ready.push(v);
            }
        }
    }
    let is_reducible = visited_count == reachable_vec.len();
    (result, is_reducible)
}

fn assert_matches_reference(proc: &mut Procedure) {
    let dom = proc.dominators().unwrap().clone();
    let loops = proc.natural_loops().unwrap().clone();
    loops.self_check(proc, &dom).unwrap();

    let (expected_loops, expected_reducible) = reference_natural_loops(proc);
    assert_eq!(
        loops.is_reducible(),
        expected_reducible,
        "reducibility mismatch"
    );
    assert_eq!(
        loops.num_loops(),
        expected_loops.len(),
        "loop count mismatch"
    );
    for (actual, expected) in loops.loops().iter().zip(&expected_loops) {
        assert_eq!(actual.header(), expected.header);
        assert_eq!(actual.body(), expected.body.as_slice());
        assert_eq!(actual.back_edges(), expected.footers.as_slice());
    }
}

#[test]
fn diamond_has_no_natural_loops_and_is_reducible() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    finish_branch(&mut proc, entry, 1, then_, else_);
    finish_jump(&mut proc, then_, merge);
    finish_jump(&mut proc, else_, merge);
    finish_return(&mut proc, merge, 0);

    assert_matches_reference(&mut proc);
    let loops = proc.natural_loops().unwrap();
    assert!(loops.is_empty());
    assert!(loops.is_reducible());
    assert!(loops.back_edges().is_empty());
    assert!(loops.irreducible_edges().is_empty());
    for b in [entry, then_, else_, merge] {
        assert_eq!(loops.loop_depth(b), Ok(0));
        assert_eq!(loops.header_of(b), Ok(None));
        assert_eq!(loops.innermost_loop_of(b), Ok(None));
        assert_eq!(loops.loops_of(b), Ok(Vec::new()));
    }
}

#[test]
fn multi_backedge_loop_and_header_at_root_merge_cleanly() {
    // Root block 0 is itself a loop header with two distinct footers plus
    // a duplicate branch backedge from one footer.
    let mut proc = Procedure::new();
    let head = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let exit = proc.append_block();

    finish_branch(&mut proc, head, 1, left, exit);
    finish_branch(&mut proc, left, 0, head, right);
    // Duplicate backedge: both arms of right jump back to head!
    finish_branch(&mut proc, right, 1, head, head);
    finish_return(&mut proc, exit, 0);

    assert_matches_reference(&mut proc);
    let loops = proc.natural_loops().unwrap();
    assert_eq!(loops.num_loops(), 1);
    assert!(loops.is_reducible());
    let l0 = loops.get_loop(0).unwrap();
    assert_eq!(l0.header(), head);
    assert_eq!(l0.body(), &[head, left, right]);
    assert_eq!(l0.back_edges(), &[left, right]);
    assert!(l0.is_outermost());
    assert!(l0.is_innermost());
    assert_eq!(
        loops.back_edges(),
        vec![CfgEdge::new(left, head), CfgEdge::new(right, head)]
    );
    assert_eq!(loops.header_of(head), Ok(Some(l0)));
    assert_eq!(loops.header_of(left), Ok(None));
    assert_eq!(loops.loop_depth(right), Ok(1));
    assert_eq!(loops.loop_depth(exit), Ok(0));
}

#[test]
fn nested_and_sibling_loops_build_exact_nesting_hierarchy() {
    // entry -> outer_h -> inner1_h (self-loop) -> inner2_h -> inner2_b -> inner2_h
    // inner2_h -> outer_latch -> outer_h | exit
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let outer_h = proc.append_block();
    let inner1_h = proc.append_block();
    let inner2_h = proc.append_block();
    let inner2_b = proc.append_block();
    let outer_latch = proc.append_block();
    let exit = proc.append_block();

    finish_jump(&mut proc, entry, outer_h);
    finish_jump(&mut proc, outer_h, inner1_h);
    finish_branch(&mut proc, inner1_h, 1, inner1_h, inner2_h);
    finish_branch(&mut proc, inner2_h, 1, inner2_b, outer_latch);
    finish_jump(&mut proc, inner2_b, inner2_h);
    finish_branch(&mut proc, outer_latch, 1, outer_h, exit);
    finish_return(&mut proc, exit, 0);

    assert_matches_reference(&mut proc);
    let loops = proc.natural_loops().unwrap();
    assert!(loops.is_reducible());
    assert_eq!(loops.num_loops(), 3);

    let outer = loops.header_of(outer_h).unwrap().unwrap();
    let inner1 = loops.header_of(inner1_h).unwrap().unwrap();
    let inner2 = loops.header_of(inner2_h).unwrap().unwrap();

    assert!(outer.is_outermost());
    assert!(!outer.is_innermost());
    assert_eq!(
        outer.inner_loop_indices(),
        &[inner1.index(), inner2.index()]
    );
    assert_eq!(
        outer.body(),
        &[outer_h, inner1_h, inner2_h, inner2_b, outer_latch]
    );

    assert_eq!(inner1.outer_loop_index(), Some(outer.index()));
    assert!(inner1.is_innermost());
    assert_eq!(inner1.body(), &[inner1_h]);

    assert_eq!(inner2.outer_loop_index(), Some(outer.index()));
    assert!(inner2.is_innermost());
    assert_eq!(inner2.body(), &[inner2_h, inner2_b]);

    assert_eq!(loops.loop_depth(entry), Ok(0));
    assert_eq!(loops.loop_depth(outer_h), Ok(1));
    assert_eq!(loops.loop_depth(inner1_h), Ok(2));
    assert_eq!(loops.loop_depth(inner2_b), Ok(2));
    assert_eq!(loops.loop_depth(outer_latch), Ok(1));
    assert_eq!(loops.loop_depth(exit), Ok(0));

    assert_eq!(loops.loops_of(inner2_b).unwrap(), vec![inner2, outer]);
    assert_eq!(loops.belongs_to(inner2_b, outer.index()), Ok(true));
    assert_eq!(loops.belongs_to(inner2_b, inner1.index()), Ok(false));
    assert_eq!(loops.belongs_to(inner2_b, inner2.index()), Ok(true));
    assert_eq!(loops.belongs_to(inner2_b, 99), Ok(false));
}

#[test]
fn irreducible_two_entry_cycle_and_nested_irreducible_cycle() {
    // Case 1: bare irreducible 2-entry cycle -> 0 natural loops, irreducible.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let a = proc.append_block();
    let b = proc.append_block();
    let exit = proc.append_block();

    finish_branch(&mut proc, entry, 1, a, b);
    finish_branch(&mut proc, a, 1, b, exit);
    finish_branch(&mut proc, b, 1, a, exit);
    finish_return(&mut proc, exit, 0);

    assert_matches_reference(&mut proc);
    let loops = proc.natural_loops().unwrap();
    assert!(loops.is_empty());
    assert!(!loops.is_reducible());
    assert!(loops.has_irreducible_control_flow());
    assert_eq!(loops.irreducible_edges(), &[CfgEdge::new(b, a)]);

    // Case 2: irreducible cycle nested INSIDE a natural loop!
    let mut proc2 = Procedure::new();
    let e2 = proc2.append_block();
    let h2 = proc2.append_block();
    let x2 = proc2.append_block();
    let y2 = proc2.append_block();
    let exit2 = proc2.append_block();

    finish_jump(&mut proc2, e2, h2);
    finish_branch(&mut proc2, h2, 1, x2, y2);
    finish_branch(&mut proc2, x2, 1, y2, h2);
    finish_branch(&mut proc2, y2, 1, x2, exit2);
    finish_return(&mut proc2, exit2, 0);

    assert_matches_reference(&mut proc2);
    let loops2 = proc2.natural_loops().unwrap();
    assert_eq!(loops2.num_loops(), 1);
    assert_eq!(loops2.get_loop(0).unwrap().header(), h2);
    assert_eq!(loops2.get_loop(0).unwrap().body(), &[h2, x2, y2]);
    assert!(!loops2.is_reducible());
    assert_eq!(loops2.irreducible_edges(), &[CfgEdge::new(y2, x2)]);
}

#[test]
fn unreachable_cycles_and_dead_edges_into_loops_do_not_corrupt_analysis() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();
    let dead_self = proc.append_block();
    let dead_q = proc.append_block();
    let dead_j = proc.append_block();

    finish_jump(&mut proc, entry, header);
    finish_branch(&mut proc, header, 1, body, exit);
    finish_jump(&mut proc, body, header);
    finish_return(&mut proc, exit, 0);

    // Dead self-loop + dead irreducible cycle with an edge into live `body`.
    finish_branch(&mut proc, dead_self, 1, dead_self, body);
    finish_jump(&mut proc, dead_q, dead_j);
    finish_branch(&mut proc, dead_j, 1, dead_q, body);

    assert_matches_reference(&mut proc);
    let loops = proc.natural_loops().unwrap();
    assert!(
        loops.is_reducible(),
        "dead irreducible cycle must not taint live CFG"
    );
    assert_eq!(loops.num_loops(), 1);
    let l0 = loops.get_loop(0).unwrap();
    assert_eq!(l0.header(), header);
    assert_eq!(
        l0.body(),
        &[header, body],
        "dead predecessors excluded from loop body"
    );
    assert_eq!(loops.loop_depth(dead_self), Ok(0));
    assert_eq!(loops.loop_depth(dead_q), Ok(0));
}

#[test]
fn invalidation_stale_dominators_and_checked_handle_errors() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    finish_jump(&mut proc, entry, header);
    finish_branch(&mut proc, header, 1, body, exit);
    finish_jump(&mut proc, body, header);
    finish_return(&mut proc, exit, 0);

    let old_dom = proc.dominators().unwrap().clone();
    let old_loops = proc.natural_loops().unwrap().clone();
    assert!(proc.has_cached_dominators());
    assert!(proc.has_cached_natural_loops());
    assert_eq!(old_loops.num_loops(), 1);

    // Rewrite body's jump from header -> exit, breaking the loop!
    assert_eq!(proc.replace_successor(body, header, exit), Ok(true));
    assert!(!proc.has_cached_dominators());
    assert!(!proc.has_cached_natural_loops());
    assert!(old_loops.is_stale(&proc));
    assert!(matches!(
        old_loops.require_fresh(&proc),
        Err(ValueError::StaleAnalysis { .. })
    ));
    // Passing stale Dominators to NaturalLoops::compute is rejected!
    assert!(matches!(
        NaturalLoops::compute(&proc, &old_dom),
        Err(ValueError::StaleAnalysis { .. })
    ));

    // Recomputed natural loops now see 0 loops.
    let new_loops = proc.natural_loops().unwrap().clone();
    assert_eq!(new_loops.num_loops(), 0);
    assert!(new_loops.is_reducible());
    assert_matches_reference(&mut proc);

    // Out-of-range handles return OutOfRange.
    let bogus = BlockId::new(42);
    for res in [
        new_loops.header_of(bogus).map(|_| ()),
        new_loops.innermost_loop_of(bogus).map(|_| ()),
        new_loops.belongs_to(bogus, 0).map(|_| ()),
        new_loops.loop_depth(bogus).map(|_| ()),
        new_loops.loops_of(bogus).map(|_| ()),
    ] {
        assert_eq!(
            res,
            Err(ValueError::OutOfRange {
                id: HandleId::Block(bogus)
            })
        );
    }

    // Disconnect body via rewrite + reset_reachability -> removed handle rejected.
    assert_eq!(proc.replace_successor(header, body, exit), Ok(true));
    assert_eq!(proc.reset_reachability(), vec![body]);
    assert!(!proc.has_cached_natural_loops());
    let after_reset = proc.natural_loops().unwrap();
    assert_eq!(
        after_reset.loop_depth(body),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(body)
        })
    );
}

#[test]
fn deterministic_small_graph_corpus_matches_reference_oracle() {
    let mut seed: u64 = 0x5EED_B310_0900_0007;
    let mut next_u32 = || -> u32 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };

    let mut saw_nested = false;
    let mut saw_irreducible = false;
    for _ in 0..60 {
        let mut proc = Procedure::new();
        let n = 7usize;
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
        assert_matches_reference(&mut proc);
        let loops = proc.natural_loops().unwrap();
        if loops.loops().iter().any(|l| !l.is_outermost()) {
            saw_nested = true;
        }
        if loops.has_irreducible_control_flow() {
            saw_irreducible = true;
        }
    }
    assert!(saw_nested, "corpus should exercise nested natural loops");
    assert!(saw_irreducible, "corpus should exercise irreducible CFGs");
}

#[test]
fn deep_loop_chain_is_iterative_without_stack_overflow() {
    const N: usize = 4_000;
    let mut proc = Procedure::new();
    let ids: Vec<BlockId> = (0..N).map(|_| proc.append_block()).collect();
    let exit = proc.append_block();

    for i in 0..(N - 1) {
        finish_jump(&mut proc, ids[i], ids[i + 1]);
    }
    finish_branch(&mut proc, ids[N - 1], 1, ids[1], exit);
    finish_return(&mut proc, exit, 0);

    let dom = Dominators::compute(&proc).unwrap();
    let loops = NaturalLoops::compute(&proc, &dom).unwrap();
    loops.self_check(&proc, &dom).unwrap();
    assert!(loops.is_reducible());
    assert_eq!(loops.num_loops(), 1);
    let l0 = loops.get_loop(0).unwrap();
    assert_eq!(l0.header(), ids[1]);
    assert_eq!(l0.size(), N - 1);
    assert_eq!(loops.loop_depth(ids[0]), Ok(0));
    assert_eq!(loops.loop_depth(ids[1]), Ok(1));
    assert_eq!(loops.loop_depth(ids[N - 1]), Ok(1));
    assert_eq!(loops.loop_depth(exit), Ok(0));
}
