// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for the first B3 basic blocks: stable block
//! ids, append-ordered iteration, explicit membership and duplicate
//! ownership checks, and the B3Validate terminal placement rules for
//! straight-line blocks. No branch lowering and no SSA verification here.
use jsc_rs::b3::{BlockId, Origin, Procedure, ValueError};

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
fn membership_against_an_unknown_block_is_an_error() {
    let mut proc = Procedure::new();
    let block = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 3);
    // A block id past the end of the block list is not a member target:
    // the next id the procedure would hand out.
    let bogus = BlockId::new(proc.block_len() as u32);
    let err = proc.append_to_block(bogus, c).unwrap_err();
    assert_eq!(
        err,
        ValueError::NotInBlock {
            value: c,
            block: bogus
        }
    );
    assert!(proc.block_values(block).is_empty());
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
