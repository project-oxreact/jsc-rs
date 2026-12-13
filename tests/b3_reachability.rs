// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for B3 iterative reachability, pre/post/reverse-post
//! ordering over validated Jump/Branch edges, edge rewrites, disconnects,
//! `reset_reachability`, checked errors, and deep non-recursive chains.

use jsc_rs::b3::{BlockId, GraphOrder, HandleId, Origin, Procedure, ValueError};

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

#[test]
fn empty_procedure_traversals_are_empty_and_checked() {
    let mut proc = Procedure::new();
    assert_eq!(proc.validate_cfg(), Ok(()));
    assert_eq!(proc.validated_blocks_in_pre_order(), Ok(Vec::new()));
    assert_eq!(proc.validated_blocks_in_post_order(), Ok(Vec::new()));
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order(),
        Ok(Vec::new())
    );
    assert_eq!(proc.validated_reachable_blocks(), Ok(Vec::new()));
    assert_eq!(proc.unreachable_blocks(), Vec::new());
    assert!(proc.is_block_dead(BlockId::new(0)));
    assert_eq!(
        proc.is_block_reachable(BlockId::new(0)),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(BlockId::new(0))
        })
    );
    assert_eq!(proc.reset_reachability(), Vec::new());
}

#[test]
fn diamond_traversal_orders_match_pinned_graph_ordering() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    finish_branch(&mut proc, entry, 1, then_, else_);
    finish_jump(&mut proc, then_, merge);
    finish_jump(&mut proc, else_, merge);
    finish_return(&mut proc, merge, 42);

    assert_eq!(proc.validate_cfg(), Ok(()));
    // Pinned WTF::GraphOrdering pushes successors forward so LIFO pops
    // not_taken (else_) first:
    //   PreOrder:  entry -> else_ -> merge -> then_
    //   PostOrder: merge -> else_ -> then_ -> entry
    //   RPO:       entry -> then_ -> else_ -> merge (taken before not_taken!)
    assert_eq!(
        proc.validated_blocks_in_pre_order().unwrap(),
        vec![entry, else_, merge, then_]
    );
    assert_eq!(
        proc.validated_blocks_in_post_order().unwrap(),
        vec![merge, else_, then_, entry]
    );
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order().unwrap(),
        vec![entry, then_, else_, merge]
    );
    assert_eq!(
        proc.validated_reachable_blocks().unwrap(),
        vec![entry, then_, else_, merge]
    );
    assert!(proc.unreachable_blocks().is_empty());
    for b in [entry, then_, else_, merge] {
        assert_eq!(proc.is_block_reachable(b), Ok(true));
        assert!(!proc.is_block_dead(b));
    }
}

#[test]
fn cycles_and_self_loops_terminate_with_valid_rpo() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    finish_jump(&mut proc, entry, header);
    finish_branch(&mut proc, header, 1, body, exit);
    // Body loops back to itself or back to header.
    finish_branch(&mut proc, body, 0, body, header);
    finish_return(&mut proc, exit, 0);

    assert_eq!(proc.validate_cfg(), Ok(()));
    let rpo = proc.validated_blocks_in_reverse_post_order().unwrap();
    assert_eq!(rpo, vec![entry, header, body, exit]);
    assert_eq!(
        proc.validated_reachable_blocks().unwrap(),
        vec![entry, header, body, exit]
    );
}

#[test]
fn duplicate_branch_edges_are_deduplicated_in_traversal_and_predecessors() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let target = proc.append_block();
    let alt = proc.append_block();

    // Duplicate edge: both taken and not_taken go to target.
    finish_branch(&mut proc, entry, 1, target, target);
    finish_return(&mut proc, target, 7);
    finish_return(&mut proc, alt, 8);

    assert_eq!(proc.validate_cfg(), Ok(()));
    assert_eq!(proc.successors_of(entry), Some(&[target, target][..]));
    assert_eq!(proc.predecessors_of(target), Some(&[entry][..]));
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order().unwrap(),
        vec![entry, target]
    );
    assert_eq!(proc.unreachable_blocks(), vec![alt]);

    // replace_successor rewrites both duplicate slots and updates predecessors.
    let epoch_before = proc.cfg_epoch();
    assert_eq!(proc.replace_successor(entry, target, alt), Ok(true));
    assert!(proc.cfg_epoch() > epoch_before);
    assert_eq!(proc.successors_of(entry), Some(&[alt, alt][..]));
    assert_eq!(proc.predecessors_of(target), Some(&[][..]));
    assert_eq!(proc.predecessors_of(alt), Some(&[entry][..]));
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order().unwrap(),
        vec![entry, alt]
    );
    assert_eq!(proc.unreachable_blocks(), vec![target]);
}

#[test]
fn unreachable_blocks_and_dead_cycles_are_detected_and_reset() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let live = proc.append_block();
    let dead_a = proc.append_block();
    let dead_b = proc.append_block();

    finish_jump(&mut proc, entry, live);
    finish_return(&mut proc, live, 1);
    // Dead 2-cycle that also has an edge into `live`.
    finish_jump(&mut proc, dead_a, dead_b);
    finish_branch(&mut proc, dead_b, 1, dead_a, live);

    // Valid before reset_reachability (predecessors match edges from all blocks).
    assert_eq!(proc.validate_cfg(), Ok(()));
    // Exact reachability identifies dead_a and dead_b as unreachable even
    // though both currently have non-empty predecessor lists.
    assert_eq!(proc.is_block_reachable(entry), Ok(true));
    assert_eq!(proc.is_block_reachable(live), Ok(true));
    assert_eq!(proc.is_block_reachable(dead_a), Ok(false));
    assert_eq!(proc.is_block_reachable(dead_b), Ok(false));
    assert_eq!(proc.reachable_blocks(), vec![entry, live]);
    assert_eq!(proc.unreachable_blocks(), vec![dead_a, dead_b]);
    assert!(
        !proc.is_block_dead(dead_a),
        "dead cycle still has stored pred before recompute"
    );

    // reset_reachability removes both dead blocks, cleans live's predecessors,
    // keeps live BlockIds stable, and preserves CFG validity.
    let epoch_before = proc.cfg_epoch();
    let removed = proc.reset_reachability();
    assert_eq!(removed, vec![dead_a, dead_b]);
    assert!(proc.cfg_epoch() > epoch_before);
    assert_eq!(proc.block_len(), 4, "stable slot indices preserved");
    assert_eq!(proc.live_block_count(), 2);
    assert_eq!(proc.blocks().collect::<Vec<_>>(), vec![entry, live]);
    assert_eq!(proc.predecessors_of(live), Some(&[entry][..]));
    assert!(!proc.is_block_live(dead_a));
    assert!(!proc.is_block_live(dead_b));
    assert_eq!(proc.successors_of(dead_a), None);
    assert_eq!(proc.predecessors_of(dead_b), None);
    assert_eq!(proc.validate_cfg(), Ok(()));

    // Removed handles are rejected without panicking or mutating state.
    assert_eq!(
        proc.is_block_reachable(dead_a),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(dead_a)
        })
    );
    assert!(matches!(
        proc.set_jump(entry, dead_a),
        Err(ValueError::BadEdge { block, .. }) if block == entry
    ));
    assert_eq!(proc.successors_of(entry), Some(&[live][..]));
}

#[test]
fn edge_rewrite_and_terminal_replacement_disconnect_branch_arm() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    finish_branch(&mut proc, entry, 1, then_, else_);
    finish_jump(&mut proc, then_, merge);
    finish_jump(&mut proc, else_, merge);
    finish_return(&mut proc, merge, 99);
    assert_eq!(proc.validate_cfg(), Ok(()));

    // Fold Branch(1, then_, else_) -> Jump(then_), disconnecting else_.
    let j = proc.add_jump(Origin::NONE);
    let old_br = proc.replace_last_in_block(entry, j).unwrap();
    assert_eq!(proc.owner_of(old_br), None);
    assert_eq!(proc.owner_of(j), Some(entry));
    proc.set_jump(entry, then_).unwrap();
    assert_eq!(proc.validate_cfg(), Ok(()));

    assert_eq!(proc.reachable_blocks(), vec![entry, then_, merge]);
    assert_eq!(proc.unreachable_blocks(), vec![else_]);
    assert_eq!(proc.reset_reachability(), vec![else_]);
    assert_eq!(proc.predecessors_of(merge), Some(&[then_][..]));
    assert_eq!(proc.validate_cfg(), Ok(()));
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order().unwrap(),
        vec![entry, then_, merge]
    );
}

#[test]
fn validated_traversals_reject_invalid_terminals_and_edges() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let target = proc.append_block();
    // Jump without linked successor fails validated traversal.
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(entry, j).unwrap();
    finish_return(&mut proc, target, 0);

    assert!(matches!(
        proc.validated_blocks_in_reverse_post_order(),
        Err(ValueError::BadEdge { block, .. }) if block == entry
    ));

    // Link properly, then disconnect with clear_successors -> fails again.
    proc.set_jump(entry, target).unwrap();
    assert_eq!(
        proc.validated_blocks_in_reverse_post_order().unwrap(),
        vec![entry, target]
    );
    proc.clear_successors(entry).unwrap();
    assert!(matches!(
        proc.validated_reachable_blocks(),
        Err(ValueError::BadEdge { block, .. }) if block == entry
    ));

    // Out-of-range root in blocks_in_order_from_roots fails without mutating visited.
    let bogus = BlockId::new(99);
    let mut visited = vec![false; proc.block_len()];
    assert_eq!(
        proc.blocks_in_order_from_roots(&[bogus], GraphOrder::PreOrder, &mut visited),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(bogus)
        })
    );
    assert_eq!(visited, vec![false, false]);
}

#[test]
fn deep_linear_chain_is_iterative_and_matches_reference_rpo() {
    const N: usize = 4_000;
    let mut proc = Procedure::new();
    let mut ids = Vec::with_capacity(N);
    for _ in 0..N {
        ids.push(proc.append_block());
    }
    for i in 0..(N - 1) {
        finish_jump(&mut proc, ids[i], ids[i + 1]);
    }
    finish_return(&mut proc, ids[N - 1], 0);

    assert_eq!(proc.validate_cfg(), Ok(()));
    let pre = proc.validated_blocks_in_pre_order().unwrap();
    let post = proc.validated_blocks_in_post_order().unwrap();
    let rpo = proc.validated_blocks_in_reverse_post_order().unwrap();
    assert_eq!(pre, ids);
    assert_eq!(rpo, ids);
    let mut expected_post = ids.clone();
    expected_post.reverse();
    assert_eq!(post, expected_post);
}
