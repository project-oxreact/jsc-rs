// SPDX-License-Identifier: BSD-3-Clause
//! Agent 10 task 10-3 (Target 6): Multi-block B3 CFG -> ARM64 Air (`select_b3_cfg`)
//! allocation, lowering, linking, independent AArch64 decode, and architectural `Machine`
//! execution verified bit-exact against `b3::eval_procedure` with positive and negative controls.

use jsc_rs::air::aarch64::{
    LinkInput, Machine, SelectError, Stop, allocate_with_options, decode, link, lower, select_b3,
    select_b3_cfg,
};
use jsc_rs::b3::eval::{EvalTermination, EvalValue, eval_procedure};
use jsc_rs::b3::procedure::Procedure as B3Procedure;
use jsc_rs::b3::value::{BlockId, Opcode, Origin, Reg, Type, ValueId};

fn append_all(b3: &mut B3Procedure, block: BlockId, values: &[ValueId]) {
    for &id in values {
        b3.append_to_block(block, id).unwrap();
    }
}

#[test]
fn arm64_executes_multiblock_b3_diamond_with_phi_and_matches_b3_oracle() {
    // if (x0 != 0) { y = x1 + 100 } else { y = x1 * 3 } return y;
    let mut b3 = B3Procedure::new();
    let entry = b3.append_block();
    let then_bb = b3.append_block();
    let else_bb = b3.append_block();
    let merge = b3.append_block();

    let x0 = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x1 = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let cond = b3.add_trunc(Origin::NONE, x0).unwrap();
    let br = b3.add_branch(Origin::NONE, cond).unwrap();
    append_all(&mut b3, entry, &[x0, x1, cond, br]);
    b3.set_successors(entry, &[then_bb, else_bb]).unwrap();

    let phi = b3.add_phi(Origin::NONE, Type::Int64).unwrap();

    let c100 = b3.add_const64(Origin::NONE, 100);
    let t_val = b3.add_add(Origin::NONE, x1, c100).unwrap();
    let t_up = b3.add_upsilon(Origin::NONE, t_val, Some(phi)).unwrap();
    let t_jmp = b3.add_jump(Origin::NONE);
    append_all(&mut b3, then_bb, &[c100, t_val, t_up, t_jmp]);
    b3.set_successors(then_bb, &[merge]).unwrap();

    let c3 = b3.add_const64(Origin::NONE, 3);
    let e_val = b3.add_mul(Origin::NONE, x1, c3).unwrap();
    let e_up = b3.add_upsilon(Origin::NONE, e_val, Some(phi)).unwrap();
    let e_jmp = b3.add_jump(Origin::NONE);
    append_all(&mut b3, else_bb, &[c3, e_val, e_up, e_jmp]);
    b3.set_successors(else_bb, &[merge]).unwrap();

    let ret = b3.add_return(Origin::NONE, Some(phi)).unwrap();
    append_all(&mut b3, merge, &[phi, ret]);

    // Negative control: original straight-line `select_b3` still refuses multi-block CFGs.
    assert_eq!(select_b3(&b3), Err(SelectError::MultipleBlocks(4)));

    // Positive control: `select_b3_cfg` compiles all the way to linked AArch64 bytes & executes.
    let selected = select_b3_cfg(&b3).expect("select_b3_cfg diamond");
    let allocated = selected.allocate().expect("allocate diamond");
    let lowering = lower(&selected.procedure, &allocated).expect("lower diamond");
    let linked = link(LinkInput::from_lowering(&lowering)).expect("link diamond");
    assert!(!decode(&linked.bytes).expect("decode diamond").is_empty());

    for (a, b) in [(1i64, 7i64), (0, 7), (1, -40), (0, -40), (99, 12345)] {
        let eval = eval_procedure(&b3, &[a, b], 10_000).expect("b3 eval");
        let EvalTermination::Returned(Some(EvalValue::I64(expected))) = eval.termination else {
            panic!("unexpected eval result: {eval:?}");
        };
        let mut machine = Machine::new(0x1000);
        machine.gp[0] = a as u64;
        machine.gp[1] = b as u64;
        let stop = machine.run(&linked.bytes, 0, 500).expect("arm64 run");
        assert_eq!(stop, Stop::Ret);
        assert_eq!(machine.gp[0] as i64, expected, "a={a} b={b}");
    }
}

#[test]
fn arm64_executes_multiblock_b3_counted_loop_with_backedge_phis_and_spills() {
    // sum(n, step, b1, b2): acc = 0; i = 0;
    // while (i < n) { acc += i * step; i += 1; } return acc + b1 + b2;
    let mut b3 = B3Procedure::new();
    let entry = b3.append_block();
    let header = b3.append_block();
    let body = b3.append_block();
    let exit = b3.append_block();

    let n = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let step = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let bias1 = b3.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let bias2 = b3.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());
    let bias_sum = b3.add_add(Origin::NONE, bias1, bias2).unwrap();
    let bias_diff = b3.add_sub(Origin::NONE, bias1, bias2).unwrap();
    let bias_xor = b3.add_mul(Origin::NONE, bias1, bias2).unwrap();
    let zero = b3.add_const64(Origin::NONE, 0);
    let phi_i = b3.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = b3.add_phi(Origin::NONE, Type::Int64).unwrap();

    let init_i = b3.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let init_acc = b3.add_upsilon(Origin::NONE, zero, Some(phi_acc)).unwrap();
    let j_entry = b3.add_jump(Origin::NONE);
    append_all(
        &mut b3,
        entry,
        &[
            n, step, bias1, bias2, bias_sum, bias_diff, bias_xor, zero, init_i, init_acc, j_entry,
        ],
    );
    b3.set_successors(entry, &[header]).unwrap();

    let cmp = b3
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, n)
        .unwrap();
    let br = b3.add_branch(Origin::NONE, cmp).unwrap();
    append_all(&mut b3, header, &[phi_i, phi_acc, cmp, br]);
    b3.set_successors(header, &[body, exit]).unwrap();

    let prod = b3.add_mul(Origin::NONE, phi_i, step).unwrap();
    let next_acc = b3.add_add(Origin::NONE, phi_acc, prod).unwrap();
    let one = b3.add_const64(Origin::NONE, 1);
    let next_i = b3.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i = b3.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_acc = b3
        .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
        .unwrap();
    let j_back = b3.add_jump(Origin::NONE);
    append_all(
        &mut b3,
        body,
        &[prod, next_acc, one, next_i, up_i, up_acc, j_back],
    );
    b3.set_successors(body, &[header]).unwrap();

    let total1 = b3.add_add(Origin::NONE, phi_acc, bias_sum).unwrap();
    let total2 = b3.add_add(Origin::NONE, total1, bias_diff).unwrap();
    let total = b3.add_add(Origin::NONE, total2, bias_xor).unwrap();
    let ret = b3.add_return(Origin::NONE, Some(total)).unwrap();
    append_all(&mut b3, exit, &[total1, total2, total, ret]);

    let selected = select_b3_cfg(&b3).expect("select_b3_cfg loop");

    // Verify under BOTH the default ARM64 palette and a constrained spilling palette
    // (proving multi-block loop execution + stack spill/reload round-trip bit-exact).
    let mut spilled_verified = false;
    let palettes: [Vec<u32>; 2] = [
        selected.allocate_options().gp.palette,
        // Drop to a tight palette that still provides a free scratch register in every
        // block where a spilled temporary is mentioned.
        (4..12)
            .map(|len| (4u32..4 + len).collect::<Vec<u32>>())
            .find(|pal| {
                let mut opts = selected.allocate_options();
                opts.gp.palette = pal.clone();
                allocate_with_options(&selected.procedure, opts)
                    .is_ok_and(|a| !a.allocation.gp.coloring.spills.is_empty())
            })
            .unwrap_or_else(|| vec![4, 5, 6, 7, 8, 9]),
    ];

    for (idx, pal) in palettes.into_iter().enumerate() {
        let mut opts = selected.allocate_options();
        opts.gp.palette = pal;
        let allocated = allocate_with_options(&selected.procedure, opts).expect("allocate loop");
        if idx == 1 {
            spilled_verified = !allocated.allocation.gp.coloring.spills.is_empty();
        }
        let lowering = lower(&selected.procedure, &allocated).expect("lower loop");
        let linked = link(LinkInput::from_lowering(&lowering)).expect("link loop");

        for (limit, mult, b1, b2) in [
            (0i64, 5i64, 11i64, 29i64),
            (1, 5, 11, 29),
            (10, 3, -7, 42),
            (25, -2, 100, -33),
        ] {
            let eval = eval_procedure(&b3, &[limit, mult, b1, b2], 20_000).expect("b3 eval loop");
            let EvalTermination::Returned(Some(EvalValue::I64(expected))) = eval.termination else {
                panic!("unexpected eval result: {eval:?}");
            };
            let mut machine = Machine::new(0x2000);
            machine.gp[0] = limit as u64;
            machine.gp[1] = mult as u64;
            machine.gp[2] = b1 as u64;
            machine.gp[3] = b2 as u64;
            let stop = machine
                .run(&linked.bytes, 0, 20_000)
                .expect("arm64 loop run");
            assert_eq!(stop, Stop::Ret);
            assert_eq!(
                machine.gp[0] as i64, expected,
                "idx={idx} limit={limit} mult={mult}"
            );
        }
    }
    assert!(
        spilled_verified,
        "expected tight palette pass to exercise ARM64 frame spills"
    );
}

#[test]
fn arm64_executes_multiblock_b3_double_loop_and_matches_b3_oracle() {
    // Accumulate bitcast(x1) n times: acc = 0.0; i = 0; while (i < x0) { acc += delta; i += 1; }
    let mut b3 = B3Procedure::new();
    let entry = b3.append_block();
    let header = b3.append_block();
    let body = b3.append_block();
    let exit = b3.append_block();

    let n = b3.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let delta_bits = b3.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let delta = b3.add_bitwise_cast(Origin::NONE, delta_bits).unwrap();
    let zero_i = b3.add_const64(Origin::NONE, 0);
    let zero_d = b3.add_const_double(Origin::NONE, 0.0);
    let phi_i = b3.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_sum = b3.add_phi(Origin::NONE, Type::Double).unwrap();

    let u_i = b3.add_upsilon(Origin::NONE, zero_i, Some(phi_i)).unwrap();
    let u_sum = b3.add_upsilon(Origin::NONE, zero_d, Some(phi_sum)).unwrap();
    let j0 = b3.add_jump(Origin::NONE);
    append_all(
        &mut b3,
        entry,
        &[n, delta_bits, delta, zero_i, zero_d, u_i, u_sum, j0],
    );
    b3.set_successors(entry, &[header]).unwrap();

    let cmp = b3
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, n)
        .unwrap();
    let br = b3.add_branch(Origin::NONE, cmp).unwrap();
    append_all(&mut b3, header, &[phi_i, phi_sum, cmp, br]);
    b3.set_successors(header, &[body, exit]).unwrap();

    let next_sum = b3.add_add(Origin::NONE, phi_sum, delta).unwrap();
    let one = b3.add_const64(Origin::NONE, 1);
    let next_i = b3.add_add(Origin::NONE, phi_i, one).unwrap();
    let back_i = b3.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let back_sum = b3
        .add_upsilon(Origin::NONE, next_sum, Some(phi_sum))
        .unwrap();
    let j1 = b3.add_jump(Origin::NONE);
    append_all(
        &mut b3,
        body,
        &[next_sum, one, next_i, back_i, back_sum, j1],
    );
    b3.set_successors(body, &[header]).unwrap();

    let ret = b3.add_return(Origin::NONE, Some(phi_sum)).unwrap();
    append_all(&mut b3, exit, &[ret]);

    let selected = select_b3_cfg(&b3).expect("select_b3_cfg double loop");
    let allocated = selected.allocate().expect("allocate double loop");
    let lowering = lower(&selected.procedure, &allocated).expect("lower double loop");
    let linked = link(LinkInput::from_lowering(&lowering)).expect("link double loop");

    let step = 1.25_f64;
    let eval = eval_procedure(&b3, &[12, step.to_bits() as i64], 20_000).expect("b3 eval fp");
    let EvalTermination::Returned(Some(EvalValue::F64(expected))) = eval.termination else {
        panic!("unexpected eval result: {eval:?}");
    };
    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 12;
    machine.gp[1] = step.to_bits();
    let stop = machine.run(&linked.bytes, 0, 5_000).expect("arm64 fp loop");
    assert_eq!(stop, Stop::Ret);
    assert_eq!(f64::from_bits(machine.fp[0]).to_bits(), expected.to_bits());
    assert_eq!(f64::from_bits(machine.fp[0]), 15.0);
}

#[test]
fn arm64_negative_controls_reject_missing_return_and_enforce_step_budget() {
    // 1. Missing return in CFG is refused cleanly.
    let mut no_ret = B3Procedure::new();
    let b0 = no_ret.append_block();
    let jmp = no_ret.add_jump(Origin::NONE);
    append_all(&mut no_ret, b0, &[jmp]);
    no_ret.set_successors(b0, &[b0]).unwrap();
    assert_eq!(select_b3_cfg(&no_ret), Err(SelectError::MissingReturn));

    // 2. Infinite loop with reachable return hits `RunError::Budget` instead of hanging.
    let mut spin = B3Procedure::new();
    let entry = spin.append_block();
    let loop_bb = spin.append_block();
    let exit_bb = spin.append_block();
    let flag = spin.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = spin.add_trunc(Origin::NONE, flag).unwrap();
    let j0 = spin.add_jump(Origin::NONE);
    append_all(&mut spin, entry, &[flag, cond, j0]);
    spin.set_successors(entry, &[loop_bb]).unwrap();
    let br = spin.add_branch(Origin::NONE, cond).unwrap();
    append_all(&mut spin, loop_bb, &[br]);
    spin.set_successors(loop_bb, &[loop_bb, exit_bb]).unwrap();
    let zero = spin.add_const64(Origin::NONE, 0);
    let ret = spin.add_return(Origin::NONE, Some(zero)).unwrap();
    append_all(&mut spin, exit_bb, &[zero, ret]);

    let selected = select_b3_cfg(&spin).expect("select spin");
    let allocated = selected.allocate().expect("allocate spin");
    let lowering = lower(&selected.procedure, &allocated).expect("lower spin");
    let linked = link(LinkInput::from_lowering(&lowering)).expect("link spin");

    let mut machine = Machine::new(0x1000);
    machine.gp[0] = 1; // stay in loop forever
    let stop = machine
        .run(&linked.bytes, 0, 100)
        .expect("bounded budget stop");
    assert_eq!(stop, Stop::Budget);
}
