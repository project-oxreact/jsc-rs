// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for the first B3 basic blocks: stable block
//! ids, append-ordered iteration, explicit membership and duplicate
//! ownership checks, and the B3Validate terminal placement rules for
//! straight-line blocks. No branch lowering and no SSA verification here.
use jsc_rs::b3::{BlockId, HandleId, Origin, Procedure, ValueError, ValueId};

#[test]
fn append_block_assigns_stable_incrementing_ids() {
    let mut proc = Procedure::new();
    assert_eq!(proc.block_len(), 0);
    let b0 = proc.append_block();
    let b1 = proc.append_block();
    let b2 = proc.append_block();
    assert_eq!(b0.index(), 0);
    assert_eq!(b1.index(), 1);
    assert_eq!(b2.index(), 2);
    assert_eq!(proc.block_len(), 3);
    let ids: Vec<BlockId> = proc.blocks().collect();
    assert_eq!(
        ids,
        vec![b0, b1, b2],
        "iteration is in stable insertion order"
    );
    assert!(proc.block_values(b0).is_empty());
}

#[test]
fn append_to_block_keeps_append_order_and_takes_ownership() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 1);
    let add = proc.add_add(Origin::NONE, c, c).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(add)).unwrap();

    // Values start out as arena-only orphans (`Value::owner == nullptr`).
    assert_eq!(proc.owner_of(c), None);
    assert!(!proc.contains(block, c));

    proc.append_to_block(block, c).unwrap();
    proc.append_to_block(block, add).unwrap();
    proc.append_to_block(block, ret).unwrap();

    assert_eq!(proc.block_values(block), &[c, add, ret]);
    assert_eq!(proc.owner_of(c), Some(block));
    assert_eq!(proc.owner_of(add), Some(block));
    assert_eq!(proc.owner_of(ret), Some(block));
    assert!(proc.contains(block, c));
    assert!(proc.contains(block, add));
    assert!(proc.contains(block, ret));
}

#[test]
fn duplicate_ownership_is_rejected() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let b1 = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 7);
    proc.append_to_block(b0, c).unwrap();
    let err = proc.append_to_block(b1, c).unwrap_err();
    assert_eq!(err, ValueError::DuplicateOwner { value: c });
    // The failed append changed nothing: c is still owned by b0 only.
    assert_eq!(proc.owner_of(c), Some(b0));
    assert!(proc.contains(b0, c));
    assert!(!proc.contains(b1, c));
    assert!(proc.block_values(b1).is_empty());
    // Re-appending to the same block is idempotent (no duplicate entry).
    proc.append_to_block(b0, c).unwrap();
    assert_eq!(proc.block_values(b0), &[c]);
}

#[test]
fn out_of_range_block_id_is_rejected_without_panicking_or_mutating() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 3);
    // A block id past the end of the block list is not a member target:
    // the next id the procedure would hand out.
    let bogus = BlockId::new(proc.block_len() as u32);
    let err = proc.append_to_block(bogus, c).unwrap_err();
    assert_eq!(
        err,
        ValueError::OutOfRange {
            id: HandleId::Block(bogus)
        }
    );
    assert!(proc.block_values(block).is_empty());
    assert_eq!(
        proc.owner_of(c),
        None,
        "failed append must not take ownership"
    );
    assert_eq!(proc.validate_block(bogus).unwrap_err(), err);
    assert_eq!(proc.get_block_values(bogus), None);
    assert!(!proc.contains(bogus, c));
}

#[test]
fn out_of_range_value_id_from_a_larger_arena_is_rejected() {
    // Build a second, larger procedure and steal a ValueId from it: the
    // id is valid somewhere but not in `proc`, like a dangling Value*.
    let mut bigger = Procedure::new();
    let foreign = bigger.add_const32(Origin::NONE, 99);
    assert_eq!(foreign.index(), 0);

    let mut proc = Procedure::new();
    let block = proc.append_block();
    assert_eq!(proc.len(), 0, "proc's arena is still empty here");
    // An id guaranteed past proc's end, plus the foreign id from the
    // larger arena (index 0 is also out of range for the empty arena).
    let past_end = ValueId::new(proc.len() as u32 + 64);
    for bad in [foreign, past_end] {
        let err = proc.append_to_block(block, bad).unwrap_err();
        assert_eq!(
            err,
            ValueError::OutOfRange {
                id: HandleId::Value(bad)
            }
        );
    }
    assert!(
        proc.block_values(block).is_empty(),
        "no mutation on rejection"
    );
    assert_eq!(proc.owner_of(foreign), None);
    assert_eq!(proc.owner_of(past_end), None);
    assert!(!proc.contains(block, foreign));
    assert!(proc.get_value(foreign).is_none());
    assert!(proc.get_value(past_end).is_none());
}

#[test]
fn validate_block_accepts_a_well_formed_straight_line_block() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 40);
    let two = proc.add_const32(Origin::NONE, 2);
    let add = proc.add_add(Origin::NONE, c, two).unwrap();
    let r = proc.add_return(Origin::NONE, Some(add)).unwrap();
    for v in [c, two, add, r] {
        proc.append_to_block(block, v).unwrap();
    }
    assert_eq!(proc.validate_block(block), Ok(()));
}

#[test]
fn validate_block_rejects_empty_block() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let err = proc.validate_block(block).unwrap_err();
    assert!(matches!(
        err,
        ValueError::BadTerminalPlacement { block: b, .. } if b == block
    ));
}

#[test]
fn validate_block_rejects_non_terminal_last_value() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 1);
    let add = proc.add_add(Origin::NONE, c, c).unwrap();
    proc.append_to_block(block, c).unwrap();
    proc.append_to_block(block, add).unwrap();
    let err = proc.validate_block(block).unwrap_err();
    assert!(matches!(
        err,
        ValueError::BadTerminalPlacement { block: b, .. } if b == block
    ));
}

#[test]
fn validate_block_rejects_terminal_before_the_last_value() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 1);
    let r = proc.add_return(Origin::NONE, Some(c)).unwrap();
    let oops = proc.add_oops(Origin::NONE);
    proc.append_to_block(block, c).unwrap();
    proc.append_to_block(block, r).unwrap();
    proc.append_to_block(block, oops).unwrap();
    let err = proc.validate_block(block).unwrap_err();
    assert!(matches!(
        err,
        ValueError::BadTerminalPlacement { block: b, .. } if b == block
    ));
}

#[test]
fn validate_block_accepts_oops_as_the_terminal() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let nop = proc.add_nop(Origin::NONE);
    let oops = proc.add_oops(Origin::NONE);
    proc.append_to_block(block, nop).unwrap();
    proc.append_to_block(block, oops).unwrap();
    assert_eq!(proc.validate_block(block), Ok(()));
}

#[test]
fn blocks_are_independent_and_ordered_across_the_procedure() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let b1 = proc.append_block();
    let c0 = proc.add_const32(Origin::NONE, 10);
    let r0 = proc.add_return(Origin::NONE, Some(c0)).unwrap();
    let c1 = proc.add_const32(Origin::NONE, 20);
    let r1 = proc.add_return(Origin::NONE, Some(c1)).unwrap();
    proc.append_to_block(b0, c0).unwrap();
    proc.append_to_block(b0, r0).unwrap();
    proc.append_to_block(b1, c1).unwrap();
    proc.append_to_block(b1, r1).unwrap();

    assert_eq!(proc.block_values(b0), &[c0, r0]);
    assert_eq!(proc.block_values(b1), &[c1, r1]);
    assert_eq!(proc.validate_block(b0), Ok(()));
    assert_eq!(proc.validate_block(b1), Ok(()));
    assert!(!proc.contains(b0, c1));
    assert!(!proc.contains(b1, c0));
    assert_eq!(proc.blocks().collect::<Vec<_>>(), vec![b0, b1]);
}

#[test]
fn out_of_range_child_is_rejected_without_mutation() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 1);
    let before = proc.len();
    // A child id past the end of this arena (bounds-only check; a
    // same-index id from another arena cannot be distinguished).
    let bad = ValueId::new(before as u32 + 8);
    assert_eq!(
        proc.add_add(Origin::NONE, c, bad).unwrap_err(),
        ValueError::OutOfRange {
            id: HandleId::Value(bad)
        }
    );
    assert_eq!(
        proc.add_identity(Origin::NONE, bad).unwrap_err(),
        ValueError::OutOfRange {
            id: HandleId::Value(bad)
        }
    );
    assert_eq!(
        proc.add_return(Origin::NONE, Some(bad)).unwrap_err(),
        ValueError::OutOfRange {
            id: HandleId::Value(bad)
        }
    );
    assert_eq!(proc.len(), before, "rejected add must not grow the arena");
    // The valid sibling was never consumed by a failed call either.
    let add = proc.add_add(Origin::NONE, c, c).unwrap();
    assert_eq!(proc.len(), before + 1);
    assert_eq!(proc.value(add).num_children(), 2);
}

#[test]
fn out_of_range_child_from_a_larger_arena_is_rejected() {
    let mut bigger = Procedure::new();
    let _ = bigger.add_const32(Origin::NONE, 5);
    let _ = bigger.add_const32(Origin::NONE, 6);
    let _ = bigger.add_const32(Origin::NONE, 7);
    // Same index space, different arena: index 2 is valid in `bigger` but
    // out of bounds for the empty `proc` (bounds-only, cannot tell them
    // apart — C++ would just see a dangling Value*).
    let foreign = ValueId::new(2);
    let mut proc = Procedure::new();
    assert_eq!(
        proc.add_add(Origin::NONE, foreign, foreign).unwrap_err(),
        ValueError::OutOfRange {
            id: HandleId::Value(foreign)
        }
    );
    assert_eq!(proc.len(), 0, "no mutation on rejection");
    assert!(proc.get_value(foreign).is_none());
}
