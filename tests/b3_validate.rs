// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for B3 SSA IR (`Phi`, `Upsilon`, `Patchpoint`,
//! `Effects`) and full `validate_procedure` checks: use dominance,
//! Phi/Upsilon dominance on all paths from entry, orphan/Void rejection,
//! effect boundaries, and `reset_reachability` dead-Phi Upsilon cleanup.

use jsc_rs::b3::{
    BlockId, Effects, HandleId, HeapRange, Opcode, Origin, PatchpointMeta, Procedure, Reg, Type,
    ValueError, ValueId, validate_procedure,
};

fn finish_jump(proc: &mut Procedure, block: BlockId, target: BlockId) {
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(block, j).unwrap();
    proc.set_jump(block, target).unwrap();
}

#[test]
fn valid_diamond_phi_upsilon_passes_full_validation() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br = proc.add_branch(Origin::NONE, arg).unwrap();
    proc.append_to_block(entry, arg).unwrap();
    proc.append_to_block(entry, br).unwrap();
    proc.set_branch(entry, then_, else_).unwrap();

    // Two-phase Upsilon/Phi creation (pinned UpsilonValue pattern).
    let c10 = proc.add_const32(Origin::NONE, 10);
    let up1 = proc.add_upsilon(Origin::NONE, c10, None).unwrap();
    proc.append_to_block(then_, c10).unwrap();
    proc.append_to_block(then_, up1).unwrap();
    finish_jump(&mut proc, then_, merge);

    let c20 = proc.add_const32(Origin::NONE, 20);
    let up2 = proc.add_upsilon(Origin::NONE, c20, None).unwrap();
    proc.append_to_block(else_, c20).unwrap();
    proc.append_to_block(else_, up2).unwrap();
    finish_jump(&mut proc, else_, merge);

    let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    proc.set_upsilon_phi(up1, phi).unwrap();
    proc.set_upsilon_phi(up2, phi).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(merge, phi).unwrap();
    proc.append_to_block(merge, ret).unwrap();

    assert_eq!(proc.validate(), Ok(()));
    assert_eq!(validate_procedure(&proc), Ok(()));
}

#[test]
fn valid_loop_accumulator_phi_passes_full_validation() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let zero = proc.add_const32(Origin::NONE, 0);
    let init_up = proc.add_upsilon(Origin::NONE, zero, Some(phi)).unwrap();
    proc.append_to_block(entry, zero).unwrap();
    proc.append_to_block(entry, init_up).unwrap();
    finish_jump(&mut proc, entry, header);

    let limit = proc.add_const32(Origin::NONE, 5);
    let cond = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi, limit)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(header, phi).unwrap();
    proc.append_to_block(header, limit).unwrap();
    proc.append_to_block(header, cond).unwrap();
    proc.append_to_block(header, br).unwrap();
    proc.set_branch(header, body, exit).unwrap();

    let one = proc.add_const32(Origin::NONE, 1);
    let next = proc.add_add(Origin::NONE, phi, one).unwrap();
    let back_up = proc.add_upsilon(Origin::NONE, next, Some(phi)).unwrap();
    proc.append_to_block(body, one).unwrap();
    proc.append_to_block(body, next).unwrap();
    proc.append_to_block(body, back_up).unwrap();
    finish_jump(&mut proc, body, header);

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    assert_eq!(proc.validate(), Ok(()));
}

#[test]
fn undominated_phi_missing_arm_upsilon_is_rejected() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    let cond = proc.add_const32(Origin::NONE, 1);
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(entry, cond).unwrap();
    proc.append_to_block(entry, br).unwrap();
    proc.set_branch(entry, then_, else_).unwrap();

    let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let c10 = proc.add_const32(Origin::NONE, 10);
    let up1 = proc.add_upsilon(Origin::NONE, c10, Some(phi)).unwrap();
    proc.append_to_block(then_, c10).unwrap();
    proc.append_to_block(then_, up1).unwrap();
    finish_jump(&mut proc, then_, merge);

    // else_ omits Upsilon for phi!
    finish_jump(&mut proc, else_, merge);

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(merge, phi).unwrap();
    proc.append_to_block(merge, ret).unwrap();

    let err = proc.validate().unwrap_err();
    assert!(matches!(
        err,
        ValueError::Validation {
            block: Some(b),
            value: Some(v),
            ..
        } if b == entry && v == phi
    ));
}

#[test]
fn phi_before_upsilon_in_entry_block_is_rejected_while_upsilon_before_phi_passes() {
    // Failure: Phi appears before its Upsilon in block 0.
    let mut bad = Procedure::new();
    let b0 = bad.append_block();
    let phi = bad.add_phi(Origin::NONE, Type::Int32).unwrap();
    let c = bad.add_const32(Origin::NONE, 1);
    let up = bad.add_upsilon(Origin::NONE, c, Some(phi)).unwrap();
    let ret = bad.add_return(Origin::NONE, Some(phi)).unwrap();
    bad.append_to_block(b0, phi).unwrap();
    bad.append_to_block(b0, c).unwrap();
    bad.append_to_block(b0, up).unwrap();
    bad.append_to_block(b0, ret).unwrap();
    assert!(matches!(bad.validate(), Err(ValueError::Validation { .. })));

    // Valid: Upsilon precedes Phi in the same block.
    let mut ok = Procedure::new();
    let b0 = ok.append_block();
    let phi = ok.add_phi(Origin::NONE, Type::Int32).unwrap();
    let c = ok.add_const32(Origin::NONE, 1);
    let up = ok.add_upsilon(Origin::NONE, c, Some(phi)).unwrap();
    let ret = ok.add_return(Origin::NONE, Some(phi)).unwrap();
    ok.append_to_block(b0, c).unwrap();
    ok.append_to_block(b0, up).unwrap();
    ok.append_to_block(b0, phi).unwrap();
    ok.append_to_block(b0, ret).unwrap();
    assert_eq!(ok.validate(), Ok(()));
}

#[test]
fn unbound_upsilon_and_dead_phi_upsilon_cleanup_behave_like_pinned_b3() {
    // Unbound Upsilon (phi = None) fails validation.
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 5);
    let up = proc.add_upsilon(Origin::NONE, c, None).unwrap();
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    proc.append_to_block(b0, c).unwrap();
    proc.append_to_block(b0, up).unwrap();
    proc.append_to_block(b0, ret).unwrap();
    assert!(matches!(
        proc.validate(),
        Err(ValueError::Validation { value: Some(v), .. }) if v == up
    ));

    // Dead block containing a Phi: reset_reachability converts live Upsilons
    // targeting that dead Phi into Nop so the procedure stays valid!
    let mut proc2 = Procedure::new();
    let entry = proc2.append_block();
    let dead = proc2.append_block();
    let phi = proc2.add_phi(Origin::NONE, Type::Int32).unwrap();
    let c = proc2.add_const32(Origin::NONE, 7);
    let up = proc2.add_upsilon(Origin::NONE, c, Some(phi)).unwrap();
    let ret0 = proc2.add_return(Origin::NONE, Some(c)).unwrap();
    proc2.append_to_block(entry, c).unwrap();
    proc2.append_to_block(entry, up).unwrap();
    proc2.append_to_block(entry, ret0).unwrap();

    let ret1 = proc2.add_return(Origin::NONE, Some(phi)).unwrap();
    proc2.append_to_block(dead, phi).unwrap();
    proc2.append_to_block(dead, ret1).unwrap();

    assert_eq!(proc2.reset_reachability(), vec![dead]);
    assert_eq!(proc2.value(up).opcode(), Opcode::Nop);
    assert_eq!(proc2.validate(), Ok(()));
}

#[test]
fn ssa_use_dominance_and_orphan_child_violations_are_rejected() {
    // 1. Same-block use before definition.
    let mut same = Procedure::new();
    let b0 = same.append_block();
    let c = same.add_const32(Origin::NONE, 1);
    let add = same.add_add(Origin::NONE, c, c).unwrap();
    let ret = same.add_return(Origin::NONE, Some(add)).unwrap();
    same.append_to_block(b0, add).unwrap();
    same.append_to_block(b0, c).unwrap();
    same.append_to_block(b0, ret).unwrap();
    assert!(matches!(
        same.validate(),
        Err(ValueError::Validation { value: Some(v), .. }) if v == add
    ));

    // 2. Cross-block non-dominating use (merge uses value defined in then_).
    let mut cross = Procedure::new();
    let entry = cross.append_block();
    let then_ = cross.append_block();
    let else_ = cross.append_block();
    let merge = cross.append_block();

    let cond = cross.add_const32(Origin::NONE, 1);
    let br = cross.add_branch(Origin::NONE, cond).unwrap();
    cross.append_to_block(entry, cond).unwrap();
    cross.append_to_block(entry, br).unwrap();
    cross.set_branch(entry, then_, else_).unwrap();

    let in_then = cross.add_const32(Origin::NONE, 42);
    cross.append_to_block(then_, in_then).unwrap();
    finish_jump(&mut cross, then_, merge);
    finish_jump(&mut cross, else_, merge);

    let ret = cross.add_return(Origin::NONE, Some(in_then)).unwrap();
    cross.append_to_block(merge, ret).unwrap();
    assert!(matches!(
        cross.validate(),
        Err(ValueError::Validation { block: Some(b), value: Some(v), .. })
            if b == merge && v == ret
    ));

    // 3. Orphan child (allocated in arena but never appended to any block).
    let mut orphan = Procedure::new();
    let b0 = orphan.append_block();
    let c = orphan.add_const32(Origin::NONE, 3);
    let ret = orphan.add_return(Origin::NONE, Some(c)).unwrap();
    orphan.append_to_block(b0, ret).unwrap();
    assert!(matches!(
        orphan.validate(),
        Err(ValueError::Validation { value: Some(v), .. }) if v == ret
    ));
}

#[test]
fn patchpoint_effect_boundaries_and_type_checks() {
    // Default call-like patchpoint is valid and must_execute.
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let c = proc.add_const32(Origin::NONE, 9);
    let pp = proc
        .add_patchpoint(Origin::NONE, Type::Int32, vec![c], PatchpointMeta::call(1))
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(pp)).unwrap();
    proc.append_to_block(b0, c).unwrap();
    proc.append_to_block(b0, pp).unwrap();
    proc.append_to_block(b0, ret).unwrap();
    assert!(proc.value(pp).must_execute());
    assert!(proc.value(pp).exits_sideways());
    assert_eq!(proc.validate(), Ok(()));

    // Patchpoint exiting sideways with empty reads violates B3Validate effect boundary!
    let mut bad_eff = Effects::none();
    bad_eff.exits_sideways = true;
    bad_eff.reads = HeapRange::EMPTY;
    let mut proc2 = Procedure::new();
    let b0 = proc2.append_block();
    let bad_pp = proc2
        .add_patchpoint(
            Origin::NONE,
            Type::Void,
            vec![],
            PatchpointMeta::with_effects(2, bad_eff, 0, 0),
        )
        .unwrap();
    let ret = proc2.add_return(Origin::NONE, None).unwrap();
    proc2.append_to_block(b0, bad_pp).unwrap();
    proc2.append_to_block(b0, ret).unwrap();
    assert!(matches!(
        proc2.validate(),
        Err(ValueError::Validation { value: Some(v), .. }) if v == bad_pp
    ));

    // Branch rejects non-Int predicate; add_bitwise_cast rejects out-of-range id.
    let mut proc3 = Procedure::new();
    let d = proc3.add_const_double(Origin::NONE, 1.5);
    assert!(matches!(
        proc3.add_branch(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::Branch,
            ..
        })
    ));
    let bogus = ValueId::new(99);
    assert_eq!(
        proc3.add_bitwise_cast(Origin::NONE, bogus),
        Err(ValueError::OutOfRange {
            id: HandleId::Value(bogus)
        })
    );

    // Effect interference rules.
    let call = Effects::for_call();
    let check = Effects::for_check();
    let pure = Effects::none();
    assert!(call.interferes(check));
    assert!(!pure.interferes(check));
    assert!(!pure.interferes(pure));
}
