// SPDX-License-Identifier: BSD-3-Clause
//! Focused `testb3`-equivalent differential tests cross-checking B3 procedures
//! before and after `optimize_procedure` using the independent bounded SSA
//! evaluator (`eval_procedure`) across diamonds, loops, nested loops,
//! irreducible cycles, checked arithmetic traps, IEEE-754 float bit edges,
//! and patchpoint liveness traces.

use jsc_rs::b3::{
    BlockId, Effects, EvalTermination, EvalValue, Opcode, Origin, PatchpointMeta, PipelineConfig,
    Procedure, Reg, TrapKind, Type, eval_procedure, optimize_procedure,
};

fn finish_jump(proc: &mut Procedure, block: BlockId, target: BlockId) {
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(block, j).unwrap();
    proc.set_jump(block, target).unwrap();
}

/// Evaluate `builder()` before and after `optimize_procedure` at O1 and O2
/// for every input vector in `inputs`, asserting bit-exact semantic equality.
fn assert_opt_preserves_semantics(
    builder: impl Fn() -> Procedure,
    inputs: &[&[i64]],
    step_budget: usize,
) {
    let unopt = builder();
    assert_eq!(unopt.validate(), Ok(()));

    let mut opt_o1 = builder();
    optimize_procedure(&mut opt_o1, PipelineConfig::o1()).unwrap();
    let mut opt_o2 = builder();
    optimize_procedure(&mut opt_o2, PipelineConfig::o2()).unwrap();

    for &args in inputs {
        let r0 = eval_procedure(&unopt, args, step_budget).unwrap();
        let r1 = eval_procedure(&opt_o1, args, step_budget).unwrap();
        let r2 = eval_procedure(&opt_o2, args, step_budget).unwrap();
        assert!(
            r0.semantically_eq(&r1),
            "O1 mismatch for args={args:?}: unopt={r0:?}, o1={r1:?}"
        );
        assert!(
            r0.semantically_eq(&r2),
            "O2 mismatch for args={args:?}: unopt={r0:?}, o2={r2:?}"
        );
    }
}

#[test]
fn loop_sum_accumulator_matches_closed_form_before_and_after_opt() {
    // Computes sum_{i=0}^{n-1} i using Phi/Upsilon plus dead/reducible math.
    let build = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let header = proc.append_block();
        let body = proc.append_block();
        let exit = proc.append_block();

        let arg0 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let n = proc.add_trunc(Origin::NONE, arg0).unwrap();
        let phi_i = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_sum = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let zero = proc.add_const32(Origin::NONE, 0);
        let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
        let up_s0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_sum)).unwrap();
        for v in [arg0, n, zero, up_i0, up_s0] {
            proc.append_to_block(entry, v).unwrap();
        }
        finish_jump(&mut proc, entry, header);

        let cond = proc
            .add_compare(Opcode::LessThan, Origin::NONE, phi_i, n)
            .unwrap();
        let br = proc.add_branch(Origin::NONE, cond).unwrap();
        for v in [phi_i, phi_sum, cond, br] {
            proc.append_to_block(header, v).unwrap();
        }
        proc.set_branch(header, body, exit).unwrap();

        let one = proc.add_const32(Origin::NONE, 1);
        let dead = proc.add_mul(Origin::NONE, phi_i, zero).unwrap();
        let next_sum = proc.add_add(Origin::NONE, phi_sum, phi_i).unwrap();
        let next_sum_plus_dead = proc.add_add(Origin::NONE, next_sum, dead).unwrap();
        let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
        let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
        let up_s1 = proc
            .add_upsilon(Origin::NONE, next_sum_plus_dead, Some(phi_sum))
            .unwrap();
        for v in [
            one,
            dead,
            next_sum,
            next_sum_plus_dead,
            next_i,
            up_i1,
            up_s1,
        ] {
            proc.append_to_block(body, v).unwrap();
        }
        finish_jump(&mut proc, body, header);

        let ret = proc.add_return(Origin::NONE, Some(phi_sum)).unwrap();
        proc.append_to_block(exit, ret).unwrap();
        proc
    };

    assert_opt_preserves_semantics(build, &[&[-3], &[0], &[1], &[5], &[12]], 5_000);

    // Spot-check against closed form n*(n-1)/2.
    let mut opt = build();
    optimize_procedure(&mut opt, PipelineConfig::o2()).unwrap();
    for n in [0i64, 1, 5, 12] {
        let out = eval_procedure(&opt, &[n], 5_000).unwrap();
        let expected = ((n * (n - 1)) / 2) as i32;
        assert!(matches!(
            out.termination,
            EvalTermination::Returned(Some(EvalValue::I32(v))) if v == expected
        ));
    }
}

#[test]
fn nested_loops_multiply_by_repeated_addition_preserves_semantics() {
    // Computes a * b (for a >= 0, b >= 0) with a 2-deep nested natural loop.
    let build = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let outer_h = proc.append_block();
        let inner_h = proc.append_block();
        let inner_b = proc.append_block();
        let outer_latch = proc.append_block();
        let exit = proc.append_block();

        let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let a = proc.add_trunc(Origin::NONE, a64).unwrap();
        let b = proc.add_trunc(Origin::NONE, b64).unwrap();
        let zero = proc.add_const32(Origin::NONE, 0);
        let one = proc.add_const32(Origin::NONE, 1);

        let phi_i = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_acc = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_j = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_inner_acc = proc.add_phi(Origin::NONE, Type::Int32).unwrap();

        let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
        let up_acc0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_acc)).unwrap();
        for v in [a64, b64, a, b, zero, one, up_i0, up_acc0] {
            proc.append_to_block(entry, v).unwrap();
        }
        finish_jump(&mut proc, entry, outer_h);

        let cond_i = proc
            .add_compare(Opcode::LessThan, Origin::NONE, phi_i, a)
            .unwrap();
        let up_j0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_j)).unwrap();
        let up_ia0 = proc
            .add_upsilon(Origin::NONE, phi_acc, Some(phi_inner_acc))
            .unwrap();
        let br_outer = proc.add_branch(Origin::NONE, cond_i).unwrap();
        for v in [phi_i, phi_acc, cond_i, up_j0, up_ia0, br_outer] {
            proc.append_to_block(outer_h, v).unwrap();
        }
        proc.set_branch(outer_h, inner_h, exit).unwrap();

        let cond_j = proc
            .add_compare(Opcode::LessThan, Origin::NONE, phi_j, b)
            .unwrap();
        let br_inner = proc.add_branch(Origin::NONE, cond_j).unwrap();
        for v in [phi_j, phi_inner_acc, cond_j, br_inner] {
            proc.append_to_block(inner_h, v).unwrap();
        }
        proc.set_branch(inner_h, inner_b, outer_latch).unwrap();

        let next_j = proc.add_add(Origin::NONE, phi_j, one).unwrap();
        let next_ia = proc.add_add(Origin::NONE, phi_inner_acc, one).unwrap();
        let up_j1 = proc.add_upsilon(Origin::NONE, next_j, Some(phi_j)).unwrap();
        let up_ia1 = proc
            .add_upsilon(Origin::NONE, next_ia, Some(phi_inner_acc))
            .unwrap();
        for v in [next_j, next_ia, up_j1, up_ia1] {
            proc.append_to_block(inner_b, v).unwrap();
        }
        finish_jump(&mut proc, inner_b, inner_h);

        let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
        let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
        let up_acc1 = proc
            .add_upsilon(Origin::NONE, phi_inner_acc, Some(phi_acc))
            .unwrap();
        for v in [next_i, up_i1, up_acc1] {
            proc.append_to_block(outer_latch, v).unwrap();
        }
        finish_jump(&mut proc, outer_latch, outer_h);

        let ret = proc.add_return(Origin::NONE, Some(phi_acc)).unwrap();
        proc.append_to_block(exit, ret).unwrap();
        proc
    };

    assert_opt_preserves_semantics(build, &[&[0, 5], &[4, 0], &[3, 7], &[6, 8]], 10_000);
    let mut opt = build();
    optimize_procedure(&mut opt, PipelineConfig::o2()).unwrap();
    let loops = opt.natural_loops().unwrap();
    assert_eq!(loops.num_loops(), 2);
    assert!(loops.is_reducible());
    let out = eval_procedure(&opt, &[6, 8], 10_000).unwrap();
    assert!(matches!(
        out.termination,
        EvalTermination::Returned(Some(EvalValue::I32(48)))
    ));
}

#[test]
fn checked_arithmetic_and_division_traps_match_before_and_after_opt() {
    let build = || {
        let mut proc = Procedure::new();
        let b0 = proc.append_block();

        let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let a = proc.add_trunc(Origin::NONE, a64).unwrap();
        let b = proc.add_trunc(Origin::NONE, b64).unwrap();
        let sum = proc.add_check_add(Origin::NONE, a, b).unwrap();
        let cdiv = proc.add_chill_div(Origin::NONE, sum, b).unwrap();
        let udiv = proc
            .add_binary(Opcode::Div, false, Origin::NONE, a, b)
            .unwrap();
        let out = proc.add_add(Origin::NONE, cdiv, udiv).unwrap();
        let ret = proc.add_return(Origin::NONE, Some(out)).unwrap();
        for v in [a64, b64, a, b, sum, cdiv, udiv, out, ret] {
            proc.append_to_block(b0, v).unwrap();
        }
        proc
    };

    let inputs: &[&[i64]] = &[
        &[10, 2],
        &[i64::from(i32::MAX), 1],  // CheckAdd overflow!
        &[i64::from(i32::MIN), -1], // CheckAdd underflow before Div!
        &[10, 0],                   // unchilled Div by zero!
        &[-20, 4],
    ];
    assert_opt_preserves_semantics(build, inputs, 500);

    let mut opt = build();
    optimize_procedure(&mut opt, PipelineConfig::o2()).unwrap();
    assert!(matches!(
        eval_procedure(&opt, &[i64::from(i32::MAX), 1], 500)
            .unwrap()
            .termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckAddOverflow,
            ..
        }
    ));
    assert!(matches!(
        eval_procedure(&opt, &[10, 0], 500).unwrap().termination,
        EvalTermination::Trapped {
            kind: TrapKind::IntDivByZero,
            ..
        }
    ));

    // Separate procedure isolating unchilled Div(MIN, -1) overflow trap vs chillDiv.
    let build_div = || {
        let mut proc = Procedure::new();
        let b0 = proc.append_block();
        let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let a = proc.add_trunc(Origin::NONE, a64).unwrap();
        let b = proc.add_trunc(Origin::NONE, b64).unwrap();
        let d = proc
            .add_binary(Opcode::Div, false, Origin::NONE, a, b)
            .unwrap();
        let ret = proc.add_return(Origin::NONE, Some(d)).unwrap();
        for v in [a64, b64, a, b, d, ret] {
            proc.append_to_block(b0, v).unwrap();
        }
        proc
    };
    assert_opt_preserves_semantics(
        build_div,
        &[&[i64::from(i32::MIN), -1], &[10, 0], &[42, -6]],
        500,
    );
    let mut opt_div = build_div();
    optimize_procedure(&mut opt_div, PipelineConfig::o2()).unwrap();
    assert!(matches!(
        eval_procedure(&opt_div, &[i64::from(i32::MIN), -1], 500)
            .unwrap()
            .termination,
        EvalTermination::Trapped {
            kind: TrapKind::IntDivOverflow,
            ..
        }
    ));
}

#[test]
fn ieee_float_edge_matrix_is_bit_exact_before_and_after_opt() {
    // Takes raw f64 bit pattern in arg0 and selector in arg1, runs float ops
    // including +0.0/-0.0 Phi merge, FMin, FMax, Neg(Neg), PurifyNaN.
    let build = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let arm_pos = proc.append_block();
        let arm_neg = proc.append_block();
        let merge = proc.append_block();

        let arg_bits = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let sel = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let x = proc.add_bitwise_cast(Origin::NONE, arg_bits).unwrap();
        let br = proc.add_branch(Origin::NONE, sel).unwrap();
        for v in [arg_bits, sel, x, br] {
            proc.append_to_block(entry, v).unwrap();
        }
        proc.set_branch(entry, arm_pos, arm_neg).unwrap();

        let phi_z = proc.add_phi(Origin::NONE, Type::Double).unwrap();
        let pz = proc.add_const_double(Origin::NONE, 0.0);
        let up1 = proc.add_upsilon(Origin::NONE, pz, Some(phi_z)).unwrap();
        proc.append_to_block(arm_pos, pz).unwrap();
        proc.append_to_block(arm_pos, up1).unwrap();
        finish_jump(&mut proc, arm_pos, merge);

        let nz = proc.add_const_double(Origin::NONE, -0.0);
        let up2 = proc.add_upsilon(Origin::NONE, nz, Some(phi_z)).unwrap();
        proc.append_to_block(arm_neg, nz).unwrap();
        proc.append_to_block(arm_neg, up2).unwrap();
        finish_jump(&mut proc, arm_neg, merge);

        let sum = proc.add_add(Origin::NONE, x, phi_z).unwrap();
        let mn = proc.add_fmin(Origin::NONE, sum, phi_z).unwrap();
        let neg1 = proc.add_neg(Origin::NONE, mn).unwrap();
        let neg2 = proc.add_neg(Origin::NONE, neg1).unwrap();
        let purified = proc.add_purify_nan(Origin::NONE, neg2).unwrap();
        let ret = proc.add_return(Origin::NONE, Some(purified)).unwrap();
        for v in [phi_z, sum, mn, neg1, neg2, purified, ret] {
            proc.append_to_block(merge, v).unwrap();
        }
        proc
    };

    let edge_doubles: [f64; 7] = [
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(0x7ff8_0000_0000_0042),
        -1.5,
        2.25,
    ];
    let mut cases: Vec<[i64; 2]> = Vec::new();
    for &d in &edge_doubles {
        cases.push([d.to_bits() as i64, 1]);
        cases.push([d.to_bits() as i64, 0]);
    }
    let refs: Vec<&[i64]> = cases.iter().map(|c| c.as_slice()).collect();
    assert_opt_preserves_semantics(build, &refs, 500);
}

#[test]
fn patchpoint_effect_trace_and_irreducible_loop_preserve_semantics() {
    // Irreducible 2-entry loop emitting Patchpoint events on each visit!
    //   entry -> Branch(arg0, a, b)
    //   a: count = phi_a - 1; Patchpoint(tag=1, count); if count > 0 -> b else exit
    //   b: count = phi_b - 1; Patchpoint(tag=2, count); if count > 0 -> a else exit
    let build = || {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let a = proc.append_block();
        let b = proc.append_block();
        let exit = proc.append_block();

        let dir = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let n64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let n = proc.add_trunc(Origin::NONE, n64).unwrap();
        let zero = proc.add_const32(Origin::NONE, 0);
        let one = proc.add_const32(Origin::NONE, 1);

        let phi_a = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_b = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        let phi_res = proc.add_phi(Origin::NONE, Type::Int32).unwrap();

        let up_a0 = proc.add_upsilon(Origin::NONE, n, Some(phi_a)).unwrap();
        let up_b0 = proc.add_upsilon(Origin::NONE, n, Some(phi_b)).unwrap();
        let br0 = proc.add_branch(Origin::NONE, dir).unwrap();
        for v in [dir, n64, n, zero, one, up_a0, up_b0, br0] {
            proc.append_to_block(entry, v).unwrap();
        }
        proc.set_branch(entry, a, b).unwrap();

        // Block a
        let a_next = proc.add_sub(Origin::NONE, phi_a, one).unwrap();
        let pp_a = proc
            .add_patchpoint(
                Origin::NONE,
                Type::Int32,
                vec![a_next],
                PatchpointMeta::call(1),
            )
            .unwrap();
        let a_pure_dead = proc
            .add_patchpoint(
                Origin::NONE,
                Type::Int32,
                vec![a_next],
                PatchpointMeta::with_effects(99, Effects::none(), 0, 0),
            )
            .unwrap();
        let a_gt = proc
            .add_compare(Opcode::GreaterThan, Origin::NONE, a_next, zero)
            .unwrap();
        let up_b1 = proc.add_upsilon(Origin::NONE, a_next, Some(phi_b)).unwrap();
        let up_ra = proc.add_upsilon(Origin::NONE, pp_a, Some(phi_res)).unwrap();
        let br_a = proc.add_branch(Origin::NONE, a_gt).unwrap();
        for v in [phi_a, a_next, pp_a, a_pure_dead, a_gt, up_b1, up_ra, br_a] {
            proc.append_to_block(a, v).unwrap();
        }
        proc.set_branch(a, b, exit).unwrap();

        // Block b
        let b_next = proc.add_sub(Origin::NONE, phi_b, one).unwrap();
        let pp_b = proc
            .add_patchpoint(
                Origin::NONE,
                Type::Int32,
                vec![b_next],
                PatchpointMeta::call(2),
            )
            .unwrap();
        let b_gt = proc
            .add_compare(Opcode::GreaterThan, Origin::NONE, b_next, zero)
            .unwrap();
        let up_a1 = proc.add_upsilon(Origin::NONE, b_next, Some(phi_a)).unwrap();
        let up_rb = proc.add_upsilon(Origin::NONE, pp_b, Some(phi_res)).unwrap();
        let br_b = proc.add_branch(Origin::NONE, b_gt).unwrap();
        for v in [phi_b, b_next, pp_b, b_gt, up_a1, up_rb, br_b] {
            proc.append_to_block(b, v).unwrap();
        }
        proc.set_branch(b, a, exit).unwrap();

        // Exit
        let ret = proc.add_return(Origin::NONE, Some(phi_res)).unwrap();
        proc.append_to_block(exit, phi_res).unwrap();
        proc.append_to_block(exit, ret).unwrap();
        proc
    };

    assert_opt_preserves_semantics(build, &[&[1, 4], &[0, 4], &[1, 1], &[0, 0]], 2_000);
    let mut opt = build();
    optimize_procedure(&mut opt, PipelineConfig::o2()).unwrap();
    assert!(opt.natural_loops().unwrap().has_irreducible_control_flow());
    let outcome = eval_procedure(&opt, &[1, 4], 2_000).unwrap();
    let tags: Vec<u32> = outcome.patchpoints.iter().map(|e| e.tag).collect();
    assert_eq!(tags, vec![1, 2, 1, 2]);
}

#[test]
fn infinite_loop_respects_explicit_step_budget() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    finish_jump(&mut proc, b0, b0);
    let out = eval_procedure(&proc, &[], 50).unwrap();
    assert!(matches!(
        out.termination,
        EvalTermination::StepBudgetExceeded { steps: 50 }
    ));
}
