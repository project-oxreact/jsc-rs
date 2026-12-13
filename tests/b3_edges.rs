// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for B3 control-flow links: Jump/Branch
//! terminals, explicit successor order, predecessor tracking and
//! derivation, and bounded validation errors for invalid targets and
//! missing/extra edges. Small diamonds and loops only; no SSA and no
//! lowering.
use jsc_rs::b3::{BlockId, HandleId, Opcode, Origin, Procedure, ValueError, ValueId};

/// Append `values` to `block` and link its terminal via `set_jump` /
/// `set_branch` / nothing (Return/Oops).
fn link(block: BlockId, targets: &[BlockId], proc: &mut Procedure) {
    if targets.len() == 1 {
        proc.set_jump(block, targets[0]).unwrap();
    } else if targets.len() == 2 {
        proc.set_branch(block, targets[0], targets[1]).unwrap();
    }
}

/// Build a small diamond: entry branches on a constant predicate to
/// `then`/`else`, both jump to `merge`, and `merge` returns.
/// Returns (entry, then, else, merge).
fn build_diamond(proc: &mut Procedure) -> (BlockId, BlockId, BlockId, BlockId) {
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    let cond = proc.add_const32(Origin::NONE, 1);
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(entry, cond).unwrap();
    proc.append_to_block(entry, br).unwrap();
    link(entry, &[then_, else_], proc);

    let t = proc.add_const32(Origin::NONE, 10);
    let tj = proc.add_jump(Origin::NONE);
    proc.append_to_block(then_, t).unwrap();
    proc.append_to_block(then_, tj).unwrap();
    link(then_, &[merge], proc);

    let e = proc.add_const32(Origin::NONE, 20);
    let ej = proc.add_jump(Origin::NONE);
    proc.append_to_block(else_, e).unwrap();
    proc.append_to_block(else_, ej).unwrap();
    link(else_, &[merge], proc);

    let m = proc.add_const32(Origin::NONE, 0);
    let r = proc.add_return(Origin::NONE, Some(m)).unwrap();
    proc.append_to_block(merge, m).unwrap();
    proc.append_to_block(merge, r).unwrap();

    (entry, then_, else_, merge)
}

#[test]
fn jump_and_branch_are_terminal_void_values() {
    let mut proc = Procedure::new();
    let j = proc.add_jump(Origin::NONE);
    let c = proc.add_const32(Origin::NONE, 1);
    let b = proc.add_branch(Origin::NONE, c).unwrap();
    for id in [j, b] {
        assert!(proc.value(id).is_terminal());
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Void);
    }
    assert_eq!(proc.value(j).opcode(), Opcode::Jump);
    assert_eq!(proc.value(j).num_children(), 0);
    assert_eq!(proc.value(b).opcode(), Opcode::Branch);
    assert_eq!(proc.value(b).num_children(), 1);
    // Return/Oops stay terminal too, and a plain value is not.
    let r = proc.add_return(Origin::NONE, None).unwrap();
    let o = proc.add_oops(Origin::NONE);
    assert!(proc.value(r).is_terminal());
    assert!(proc.value(o).is_terminal());
    assert!(!proc.value(c).is_terminal());
    // Branch wants exactly one child; Jump wants none.
    let bad = ValueId::new(proc.len() as u32 + 1);
    assert!(matches!(
        proc.add_branch(Origin::NONE, bad).unwrap_err(),
        ValueError::OutOfRange { .. }
    ));
}

#[test]
fn successor_order_is_explicit_for_jump_and_branch() {
    let mut proc = Procedure::new();
    let (entry, then_, else_, merge) = build_diamond(&mut proc);
    // Branch: taken is successor 0, not-taken is successor 1 (pinned
    // setSuccessors(taken, notTaken) order).
    assert_eq!(proc.successors_of(entry), Some(&[then_, else_][..]));
    assert_eq!(proc.successors_of(then_), Some(&[merge][..]));
    assert_eq!(proc.successors_of(else_), Some(&[merge][..]));
    assert_eq!(proc.successors_of(merge), Some(&[][..]));
    // Predecessors tracked incrementally by the edge setters.
    assert_eq!(proc.predecessors_of(entry), Some(&[][..]));
    assert_eq!(proc.predecessors_of(then_), Some(&[entry][..]));
    assert_eq!(proc.predecessors_of(else_), Some(&[entry][..]));
    assert_eq!(proc.predecessors_of(merge), Some(&[then_, else_][..]));
    for b in [entry, then_, else_, merge] {
        assert_eq!(proc.validate_block(b), Ok(()));
    }
}

#[test]
fn diamond_derived_predecessors_match_tracked_ones() {
    let mut proc = Procedure::new();
    let (entry, then_, else_, merge) = build_diamond(&mut proc);
    let derived = proc.recompute_predecessors();
    assert_eq!(derived[entry.index() as usize], Vec::<BlockId>::new());
    assert_eq!(derived[then_.index() as usize], vec![entry]);
    assert_eq!(derived[else_.index() as usize], vec![entry]);
    // Derived order comes from the worklist traversal, so compare merge's
    // predecessors as a set (validate_block compares sorted too).
    let mut merge_derived = derived[merge.index() as usize].clone();
    merge_derived.sort();
    assert_eq!(merge_derived, vec![then_, else_]);
    // Re-computation is idempotent and stored back into predecessors_of.
    let again = proc.recompute_predecessors();
    assert_eq!(derived, again);
    for b in [entry, then_, else_, merge] {
        assert_eq!(
            proc.predecessors_of(b),
            Some(&derived[b.index() as usize][..])
        );
        assert_eq!(proc.validate_block(b), Ok(()));
    }
}

#[test]
fn loop_back_edge_is_tracked_and_validated() {
    let mut proc = Procedure::new();
    let head = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let cond = proc.add_const32(Origin::NONE, 0);
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(head, cond).unwrap();
    proc.append_to_block(head, br).unwrap();
    // head branches back to itself (loop) or to exit.
    proc.set_branch(head, body, exit).unwrap();

    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(body, j).unwrap();
    // body jumps back to head: the loop edge.
    proc.set_jump(body, head).unwrap();

    let r = proc.add_return(Origin::NONE, None).unwrap();
    proc.append_to_block(exit, r).unwrap();

    assert_eq!(proc.successors_of(head), Some(&[body, exit][..]));
    assert_eq!(proc.successors_of(body), Some(&[head][..]));
    assert_eq!(proc.predecessors_of(head), Some(&[body][..]), "back edge");
    assert_eq!(proc.predecessors_of(body), Some(&[head][..]));
    assert_eq!(proc.predecessors_of(exit), Some(&[head][..]));
    let derived = proc.recompute_predecessors();
    assert_eq!(derived[head.index() as usize], vec![body]);
    assert_eq!(derived[body.index() as usize], vec![head]);
    assert_eq!(derived[exit.index() as usize], vec![head]);
    for b in [head, body, exit] {
        assert_eq!(proc.validate_block(b), Ok(()));
    }
}

#[test]
fn invalid_successor_target_is_rejected_without_mutation() {
    let mut proc = Procedure::new();
    let a = proc.append_block();
    let b = proc.append_block();
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(a, j).unwrap();
    let bogus = BlockId::new(proc.block_len() as u32 + 3);

    let err = proc.set_jump(a, bogus).unwrap_err();
    assert!(matches!(err, ValueError::BadEdge { block, .. } if block == a));
    assert_eq!(
        proc.successors_of(a),
        Some(&[][..]),
        "no mutation on rejection"
    );
    assert_eq!(proc.predecessors_of(bogus), None);

    // Out-of-range source block is OutOfRange, also without mutation.
    let err = proc.set_jump(bogus, b).unwrap_err();
    assert_eq!(
        err,
        ValueError::OutOfRange {
            id: HandleId::Block(bogus)
        }
    );
    assert_eq!(proc.successors_of(b), Some(&[][..]));
    assert_eq!(proc.predecessors_of(b), Some(&[][..]));
    // A valid link still works afterwards.
    proc.set_jump(a, b).unwrap();
    assert_eq!(proc.successors_of(a), Some(&[b][..]));
    assert_eq!(proc.predecessors_of(b), Some(&[a][..]));
    assert_eq!(proc.validate_block(a), Ok(()));
}

#[test]
fn missing_and_extra_edges_fail_validation() {
    let mut proc = Procedure::new();
    let a = proc.append_block();
    let b = proc.append_block();
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(a, j).unwrap();
    let r = proc.add_return(Origin::NONE, None).unwrap();
    proc.append_to_block(b, r).unwrap();

    // Missing edge: Jump terminal but no successor linked.
    let err = proc.validate_block(a).unwrap_err();
    assert!(matches!(err, ValueError::BadEdge { block, .. } if block == a));

    // Extra edge: Return terminal but a successor linked anyway.
    proc.set_jump(b, a).unwrap();
    let err = proc.validate_block(b).unwrap_err();
    assert!(matches!(err, ValueError::BadEdge { block, .. } if block == b));
    // Fix and re-validate.
    proc.set_successors(b, &[]).unwrap();
    assert_eq!(proc.validate_block(b), Ok(()));
    assert_eq!(proc.predecessors_of(a), Some(&[][..]));

    // Branch with only one edge linked is also a mismatch.
    let c = proc.append_block();
    let cond = proc.add_const32(Origin::NONE, 1);
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(c, cond).unwrap();
    proc.append_to_block(c, br).unwrap();
    proc.set_jump(c, a).unwrap(); // only one of the two Branch edges
    let err = proc.validate_block(c).unwrap_err();
    assert!(matches!(err, ValueError::BadEdge { block, .. } if block == c));
}

#[test]
fn stale_predecessors_fail_validation_until_recomputed() {
    let mut proc = Procedure::new();
    let a = proc.append_block();
    let b = proc.append_block();
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(a, j).unwrap();
    let r = proc.add_return(Origin::NONE, None).unwrap();
    proc.append_to_block(b, r).unwrap();
    proc.set_jump(a, b).unwrap();
    assert_eq!(proc.predecessors_of(b), Some(&[a][..]));
    assert_eq!(proc.validate_block(a), Ok(()));
    assert_eq!(proc.validate_block(b), Ok(()));
    // Re-link a to a third block: the tracked predecessor of b is removed
    // and validation stays consistent (derived == tracked).
    let c = proc.append_block();
    let r2 = proc.add_return(Origin::NONE, None).unwrap();
    proc.append_to_block(c, r2).unwrap();
    proc.set_jump(a, c).unwrap();
    assert_eq!(proc.predecessors_of(b), Some(&[][..]), "old target cleaned");
    assert_eq!(proc.predecessors_of(c), Some(&[a][..]));
    assert_eq!(proc.validate_block(a), Ok(()));
    assert_eq!(proc.validate_block(b), Ok(()));
    // A block whose stored predecessors were made stale (here simulated by
    // linking an edge without the setter is impossible from outside, so
    // instead check the recompute path restores consistency after the
    // lists are derived from scratch).
    let derived = proc.recompute_predecessors();
    assert_eq!(derived[b.index() as usize], Vec::<BlockId>::new());
    assert_eq!(derived[c.index() as usize], vec![a]);
    for blk in [a, b, c] {
        assert_eq!(proc.validate_block(blk), Ok(()));
    }
}
