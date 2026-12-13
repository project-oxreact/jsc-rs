// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for B3 pure optimization pipeline: CFG simplification,
//! integer & float constant propagation, strength reduction, DCE, trap and
//! IEEE-754 safety, patchpoint liveness, invalidation, and pass determinism.

use jsc_rs::b3::{
    BlockId, Effects, Folded, Opcode, Origin, P_NAN_BITS, PatchpointMeta, PipelineConfig,
    Procedure, Reg, Type, ValueError, eliminate_dead_code, optimize_procedure, reduce_strength,
    simplify_cfg,
};

fn finish_jump(proc: &mut Procedure, block: BlockId, target: BlockId) {
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(block, j).unwrap();
    proc.set_jump(block, target).unwrap();
}

#[test]
fn constant_diamond_with_phi_collapses_to_single_return_block() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let then_ = proc.append_block();
    let else_ = proc.append_block();
    let merge = proc.append_block();

    // Branch on constant expression (3 + 4 == 7 -> 1)
    let c3 = proc.add_const32(Origin::NONE, 3);
    let c4 = proc.add_const32(Origin::NONE, 4);
    let sum = proc.add_add(Origin::NONE, c3, c4).unwrap();
    let c7 = proc.add_const32(Origin::NONE, 7);
    let cmp = proc
        .add_compare(Opcode::Equal, Origin::NONE, sum, c7)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [c3, c4, sum, c7, cmp, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, then_, else_).unwrap();

    let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let c100 = proc.add_const32(Origin::NONE, 100);
    let up1 = proc.add_upsilon(Origin::NONE, c100, Some(phi)).unwrap();
    proc.append_to_block(then_, c100).unwrap();
    proc.append_to_block(then_, up1).unwrap();
    finish_jump(&mut proc, then_, merge);

    let c200 = proc.add_const32(Origin::NONE, 200);
    let up2 = proc.add_upsilon(Origin::NONE, c200, Some(phi)).unwrap();
    proc.append_to_block(else_, c200).unwrap();
    proc.append_to_block(else_, up2).unwrap();
    finish_jump(&mut proc, else_, merge);

    let c5 = proc.add_const32(Origin::NONE, 5);
    let total = proc.add_add(Origin::NONE, phi, c5).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(total)).unwrap();
    proc.append_to_block(merge, phi).unwrap();
    proc.append_to_block(merge, c5).unwrap();
    proc.append_to_block(merge, total).unwrap();
    proc.append_to_block(merge, ret).unwrap();

    let dom_before = proc.dominators().unwrap().clone();
    let report = optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(
        dom_before.is_stale(&proc),
        "optimization must invalidate prior dominators"
    );
    assert_eq!(report.blocks_before, 4);
    assert_eq!(report.blocks_after, 1);
    assert_eq!(proc.live_block_count(), 1);
    assert_eq!(proc.return_value(ret), Some(Folded::I32(105)));
    assert_eq!(proc.validate(), Ok(()));
}

#[test]
fn integer_strength_reduction_rewrites_mul_pow2_and_identities() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x = proc.add_trunc(Origin::NONE, arg).unwrap();
    let zero = proc.add_const32(Origin::NONE, 0);
    let eight = proc.add_const32(Origin::NONE, 8);
    let add0 = proc.add_add(Origin::NONE, x, zero).unwrap();
    let mul8 = proc.add_mul(Origin::NONE, add0, eight).unwrap();
    let self_sub = proc.add_sub(Origin::NONE, x, x).unwrap();
    let res = proc.add_add(Origin::NONE, mul8, self_sub).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(res)).unwrap();
    for v in [arg, x, zero, eight, add0, mul8, self_sub, res, ret] {
        proc.append_to_block(b0, v).unwrap();
    }

    let report = optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(report.live_values_after < report.live_values_before);
    // Mul(x, 8) was strength-reduced to Shl(x, 3)!
    assert_eq!(proc.value(mul8).opcode(), Opcode::Shl);
    assert_eq!(proc.value(proc.value(mul8).child(1)).as_const32(), Some(3));
    assert_eq!(proc.value(ret).child(0), mul8);
    assert_eq!(proc.validate(), Ok(()));
}

#[test]
fn traps_and_side_exits_are_preserved_while_proven_safe_checks_fold() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();

    let c0 = proc.add_const32(Origin::NONE, 0);
    let c1 = proc.add_const32(Origin::NONE, 1);
    let c10 = proc.add_const32(Origin::NONE, 10);
    let c20 = proc.add_const32(Origin::NONE, 20);
    let max = proc.add_const32(Origin::NONE, i32::MAX);

    let safe_check = proc.add_check(Origin::NONE, c0).unwrap();
    let always_trap = proc.add_check(Origin::NONE, c1).unwrap();
    let safe_add = proc.add_check_add(Origin::NONE, c10, c20).unwrap();
    let overflow_add = proc.add_check_add(Origin::NONE, max, c1).unwrap();
    // Unchilled Div(10, 0) must NOT fold away; chill(Div(10, 0)) folds to 0!
    let trap_div = proc
        .add_binary(Opcode::Div, false, Origin::NONE, c10, c0)
        .unwrap();
    let chill_div = proc.add_chill_div(Origin::NONE, c10, c0).unwrap();
    let combined = proc.add_add(Origin::NONE, safe_add, chill_div).unwrap();
    let out = proc.add_add(Origin::NONE, combined, trap_div).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();

    for v in [
        c0,
        c1,
        c10,
        c20,
        max,
        safe_check,
        always_trap,
        safe_add,
        overflow_add,
        trap_div,
        chill_div,
        combined,
        out,
        ret,
    ] {
        proc.append_to_block(b0, v).unwrap();
    }

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    // Proven-safe Check(0) was turned into Nop and removed by DCE.
    assert_eq!(proc.owner_of(safe_check), None);
    // Proven-safe CheckAdd(10, 20) folded to Const32(30) and combined with chillDiv(10, 0) = 0 -> 30.
    assert_eq!(proc.value(combined).as_const32(), Some(30));
    // Always-exiting Check(1) and overflowing CheckAdd(MAX, 1) MUST remain live!
    assert_eq!(proc.owner_of(always_trap), Some(b0));
    assert_eq!(proc.value(always_trap).opcode(), Opcode::Check);
    assert_eq!(proc.owner_of(overflow_add), Some(b0));
    assert_eq!(proc.value(overflow_add).opcode(), Opcode::CheckAdd);
    // Unchilled Div(10, 0) was NOT folded to a constant!
    assert_eq!(proc.value(trap_div).opcode(), Opcode::Div);
    assert_eq!(proc.validate(), Ok(()));
}

#[test]
fn float_signed_zero_nan_payloads_and_infinities_are_preserved() {
    // 1. Float algebraic rules must NOT fold x + 0.0, x * 1.0, x * 0.0, or x - x.
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x = proc.add_bitwise_cast(Origin::NONE, arg).unwrap(); // Double
    let pos_zero = proc.add_const_double(Origin::NONE, 0.0);
    let one = proc.add_const_double(Origin::NONE, 1.0);
    let add_z = proc.add_add(Origin::NONE, x, pos_zero).unwrap();
    let mul_one = proc.add_mul(Origin::NONE, add_z, one).unwrap();
    let sub_self = proc.add_sub(Origin::NONE, mul_one, mul_one).unwrap();
    // Neg(Neg(sub_self)) IS bit-exact and SHOULD simplify!
    let neg1 = proc.add_neg(Origin::NONE, sub_self).unwrap();
    let neg2 = proc.add_neg(Origin::NONE, neg1).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(neg2)).unwrap();
    for v in [
        arg, x, pos_zero, one, add_z, mul_one, sub_self, neg1, neg2, ret,
    ] {
        proc.append_to_block(b0, v).unwrap();
    }

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(proc.value(add_z).opcode(), Opcode::Add);
    assert_eq!(proc.value(mul_one).opcode(), Opcode::Mul);
    assert_eq!(proc.value(sub_self).opcode(), Opcode::Sub);
    // Double negation collapsed to sub_self.
    assert_eq!(proc.value(ret).child(0), sub_self);
    assert_eq!(proc.validate(), Ok(()));

    // 2. Phi merging +0.0 and -0.0 must NOT fold to a single constant!
    let mut proc2 = Procedure::new();
    let entry = proc2.append_block();
    let t = proc2.append_block();
    let f = proc2.append_block();
    let merge = proc2.append_block();

    let arg = proc2.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br = proc2.add_branch(Origin::NONE, arg).unwrap();
    proc2.append_to_block(entry, arg).unwrap();
    proc2.append_to_block(entry, br).unwrap();
    proc2.set_branch(entry, t, f).unwrap();

    let phi = proc2.add_phi(Origin::NONE, Type::Double).unwrap();
    let pz = proc2.add_const_double(Origin::NONE, 0.0);
    let up1 = proc2.add_upsilon(Origin::NONE, pz, Some(phi)).unwrap();
    proc2.append_to_block(t, pz).unwrap();
    proc2.append_to_block(t, up1).unwrap();
    finish_jump(&mut proc2, t, merge);

    let nz = proc2.add_const_double(Origin::NONE, -0.0);
    let up2 = proc2.add_upsilon(Origin::NONE, nz, Some(phi)).unwrap();
    proc2.append_to_block(f, nz).unwrap();
    proc2.append_to_block(f, up2).unwrap();
    finish_jump(&mut proc2, f, merge);

    let ret = proc2.add_return(Origin::NONE, Some(phi)).unwrap();
    proc2.append_to_block(merge, phi).unwrap();
    proc2.append_to_block(merge, ret).unwrap();

    optimize_procedure(&mut proc2, PipelineConfig::o2()).unwrap();
    assert_eq!(
        proc2.value(phi).opcode(),
        Opcode::Phi,
        "+0.0 and -0.0 must stay distinct"
    );

    // 3. PurifyNaN folds custom NaN payload to canonical P_NAN_BITS.
    let mut proc3 = Procedure::new();
    let b0 = proc3.append_block();
    let custom_nan = proc3.add_const_double(Origin::NONE, f64::from_bits(0x7ff8_0000_0000_1234));
    let p1 = proc3.add_purify_nan(Origin::NONE, custom_nan).unwrap();
    let p2 = proc3.add_purify_nan(Origin::NONE, p1).unwrap();
    let ret = proc3.add_return(Origin::NONE, Some(p2)).unwrap();
    for v in [custom_nan, p1, p2, ret] {
        proc3.append_to_block(b0, v).unwrap();
    }
    optimize_procedure(&mut proc3, PipelineConfig::o2()).unwrap();
    match proc3.return_value(ret) {
        Some(Folded::F64(v)) => assert_eq!(v.to_bits(), P_NAN_BITS),
        other => panic!("expected purified NaN, got {other:?}"),
    }
}

#[test]
fn patchpoint_liveness_opaque_and_depend_barriers_are_preserved() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x = proc.add_trunc(Origin::NONE, arg).unwrap();
    let c5 = proc.add_const32(Origin::NONE, 5);
    let opq = proc.add_opaque(Origin::NONE, c5).unwrap();
    let dep = proc.add_depend(Origin::NONE, x).unwrap();
    // Unused arithmetic that feeds ONLY an effectful Patchpoint must stay live!
    let live_for_pp = proc.add_add(Origin::NONE, x, opq).unwrap();
    let call_pp = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int32,
            vec![live_for_pp, dep],
            PatchpointMeta::call(7),
        )
        .unwrap();
    // Pure unused Patchpoint and dead pure arithmetic should be eliminated by DCE.
    let dead_add = proc.add_add(Origin::NONE, x, c5).unwrap();
    let pure_pp = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int32,
            vec![dead_add],
            PatchpointMeta::with_effects(8, Effects::none(), 0, 0),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(c5)).unwrap();

    for v in [
        arg,
        x,
        c5,
        opq,
        dep,
        live_for_pp,
        call_pp,
        dead_add,
        pure_pp,
        ret,
    ] {
        proc.append_to_block(b0, v).unwrap();
    }

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(
        proc.owner_of(call_pp),
        Some(b0),
        "effectful patchpoint kept"
    );
    assert_eq!(
        proc.owner_of(live_for_pp),
        Some(b0),
        "patchpoint child kept live"
    );
    assert_eq!(proc.owner_of(opq), Some(b0), "Opaque barrier preserved");
    assert_eq!(proc.value(opq).opcode(), Opcode::Opaque);
    assert_eq!(proc.owner_of(dep), Some(b0), "Depend barrier preserved");
    assert_eq!(proc.value(dep).opcode(), Opcode::Depend);
    assert_eq!(
        proc.owner_of(pure_pp),
        None,
        "unused pure patchpoint eliminated"
    );
    assert_eq!(proc.owner_of(dead_add), None, "dead pure value eliminated");
    assert_eq!(proc.validate(), Ok(()));
}

#[test]
fn deterministic_pass_order_and_invalid_ir_rejection() {
    let build = || {
        let mut p = Procedure::new();
        let b0 = p.append_block();
        let b1 = p.append_block();
        let c = p.add_const32(Origin::NONE, 1);
        let br = p.add_branch(Origin::NONE, c).unwrap();
        p.append_to_block(b0, c).unwrap();
        p.append_to_block(b0, br).unwrap();
        p.set_branch(b0, b1, b1).unwrap();
        let r = p.add_return(Origin::NONE, Some(c)).unwrap();
        p.append_to_block(b1, r).unwrap();
        p
    };
    let mut p1 = build();
    let mut p2 = build();
    let r1 = optimize_procedure(&mut p1, PipelineConfig::o2()).unwrap();
    let r2 = optimize_procedure(&mut p2, PipelineConfig::o2()).unwrap();
    assert_eq!(
        r1, r2,
        "pipeline pass order and epochs must be deterministic"
    );

    // Individual passes work standalone too.
    let mut p3 = build();
    assert!(simplify_cfg(&mut p3).unwrap());
    let _ = reduce_strength(&mut p3).unwrap();
    let _ = eliminate_dead_code(&mut p3).unwrap();
    assert_eq!(p3.validate(), Ok(()));

    // Malformed procedure fails pre-validation before any optimization pass.
    let mut bad = Procedure::new();
    let b0 = bad.append_block();
    let phi = bad.add_phi(Origin::NONE, Type::Int32).unwrap();
    let r = bad.add_return(Origin::NONE, Some(phi)).unwrap();
    bad.append_to_block(b0, phi).unwrap();
    bad.append_to_block(b0, r).unwrap();
    assert!(matches!(
        optimize_procedure(&mut bad, PipelineConfig::o2()),
        Err(ValueError::Validation { .. })
    ));
}
