// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 Switch, EntrySwitch, Type::Tuple, BottomTuple,
// Extract, validation, evaluator semantics, and Variable SSA repair.

use jsc_rs::b3::{
    EvalOutcome, EvalTermination, EvalValue, MAX_ENTRYPOINTS, Opcode, Origin, PatchpointMeta,
    PipelineConfig, Procedure, Reg, Type, ValueError, WorkBudget, eval_procedure,
    eval_procedure_at_entrypoint, fix_ssa, optimize_procedure, validate_procedure,
};

#[test]
fn switch_control_edges_phi_merge_and_eval_matrix() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let case_neg = proc.append_block();
    let case_zero = proc.append_block();
    let case_seven = proc.append_block();
    let default_blk = proc.append_block();
    let join = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let key = proc.add_trunc(Origin::NONE, arg).unwrap();
    let sw = proc.add_switch(Origin::NONE, key, vec![-5, 0, 7]).unwrap();
    for v in [arg, key, sw] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_switch(entry, &[case_neg, case_zero, case_seven], default_blk)
        .unwrap();

    assert_eq!(
        proc.switch_cases_of(entry),
        Some(vec![(-5, case_neg), (0, case_zero), (7, case_seven)])
    );
    assert_eq!(proc.switch_fall_through(entry), Some(default_blk));

    let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    for (blk, val) in [
        (case_neg, 100),
        (case_zero, 200),
        (case_seven, 300),
        (default_blk, 999),
    ] {
        let c = proc.add_const32(Origin::NONE, val);
        let up = proc.add_upsilon(Origin::NONE, c, Some(phi)).unwrap();
        let j = proc.add_jump(Origin::NONE);
        for v in [c, up, j] {
            proc.append_to_block(blk, v).unwrap();
        }
        proc.set_jump(blk, join).unwrap();
    }

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(join, phi).unwrap();
    proc.append_to_block(join, ret).unwrap();

    validate_procedure(&proc).unwrap();
    assert!(proc.value(sw).effects().terminal);

    for (input, expected) in [(-5, 100), (0, 200), (7, 300), (1, 999), (-99, 999)] {
        let out = eval_procedure(&proc, &[input], 200).unwrap();
        assert!(
            matches!(
                out.termination,
                EvalTermination::Returned(Some(EvalValue::I32(v))) if v == expected
            ),
            "input={input} got {:?}",
            out.termination
        );
    }
}

#[test]
fn entry_switch_dispatches_multiple_entrypoints_and_repairs_ssa() {
    let mut proc = Procedure::new();
    proc.set_num_entrypoints(3).unwrap();
    let entry = proc.append_block();
    let ep0 = proc.append_block();
    let ep1 = proc.append_block();
    let ep2 = proc.append_block();
    let join = proc.append_block();

    let var = proc.add_variable(Type::Int64).unwrap();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let esw = proc.add_entry_switch(Origin::NONE);
    proc.append_to_block(entry, arg).unwrap();
    proc.append_to_block(entry, esw).unwrap();
    proc.set_entry_switch(entry, &[ep0, ep1, ep2]).unwrap();

    for (blk, addend) in [(ep0, 10i64), (ep1, 20), (ep2, 30)] {
        let c = proc.add_const64(Origin::NONE, addend);
        let s = proc.add_add(Origin::NONE, arg, c).unwrap();
        let set = proc.add_set(Origin::NONE, var, s).unwrap();
        let j = proc.add_jump(Origin::NONE);
        for v in [c, s, set, j] {
            proc.append_to_block(blk, v).unwrap();
        }
        proc.set_jump(blk, join).unwrap();
    }

    let g = proc.add_get(Origin::NONE, var).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(g)).unwrap();
    proc.append_to_block(join, g).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let before: Vec<EvalOutcome> = (0..3)
        .map(|ep| eval_procedure_at_entrypoint(&proc, ep, &[5], &[], 200).unwrap())
        .collect();
    assert!(matches!(
        before[0].termination,
        EvalTermination::Returned(Some(EvalValue::I64(15)))
    ));
    assert!(matches!(
        before[1].termination,
        EvalTermination::Returned(Some(EvalValue::I64(25)))
    ));
    assert!(matches!(
        before[2].termination,
        EvalTermination::Returned(Some(EvalValue::I64(35)))
    ));

    // Out-of-range entrypoint rejected explicitly.
    assert!(matches!(
        eval_procedure_at_entrypoint(&proc, 3, &[5], &[], 200),
        Err(ValueError::BadEdge { .. })
    ));

    assert!(fix_ssa(&mut proc, WorkBudget::DEFAULT).unwrap());
    assert_eq!(proc.live_variable_count(), 0);
    validate_procedure(&proc).unwrap();

    for (ep, expected) in before.iter().enumerate() {
        let after = eval_procedure_at_entrypoint(&proc, ep, &[5], &[], 200).unwrap();
        assert!(expected.semantically_eq(&after));
    }
}

#[test]
fn tuples_bottom_tuple_extract_and_tuple_variables_across_branch_and_loop() {
    let mut proc = Procedure::new();
    let tuple_ty = proc
        .add_tuple(vec![Type::Int32, Type::Int64, Type::Double])
        .unwrap();
    assert!(proc.is_valid_tuple(tuple_ty));
    assert_eq!(
        proc.tuple_for_type(tuple_ty),
        Some(&[Type::Int32, Type::Int64, Type::Double][..])
    );

    let entry = proc.append_block();
    let arm_pp = proc.append_block();
    let arm_bottom = proc.append_block();
    let join = proc.append_block();

    let v_tup = proc.add_variable(tuple_ty).unwrap();
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let seed = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [cond, seed, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, arm_pp, arm_bottom).unwrap();

    // arm_pp: produces tuple from Patchpoint and stores it in v_tup.
    let pp = proc
        .add_patchpoint(Origin::NONE, tuple_ty, vec![seed], PatchpointMeta::call(9))
        .unwrap();
    let set_pp = proc.add_set(Origin::NONE, v_tup, pp).unwrap();
    let j1 = proc.add_jump(Origin::NONE);
    for v in [pp, set_pp, j1] {
        proc.append_to_block(arm_pp, v).unwrap();
    }
    proc.set_jump(arm_pp, join).unwrap();

    // arm_bottom: leaves v_tup unset -> fix_ssa must materialize BottomTuple!
    let j2 = proc.add_jump(Origin::NONE);
    proc.append_to_block(arm_bottom, j2).unwrap();
    proc.set_jump(arm_bottom, join).unwrap();

    // join: reads v_tup, extracts element 0 (Int32) and element 1 (Int64), combines.
    let gt = proc.add_get(Origin::NONE, v_tup).unwrap();
    let e0 = proc.add_extract(Origin::NONE, gt, 0).unwrap();
    let e1 = proc.add_extract(Origin::NONE, gt, 1).unwrap();
    let e0_64 = proc.add_sext32(Origin::NONE, e0).unwrap();
    let sum = proc.add_add(Origin::NONE, e0_64, e1).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [gt, e0, e1, e0_64, sum, ret] {
        proc.append_to_block(join, v).unwrap();
    }

    let before_pp = eval_procedure(&proc, &[1, 42], 200).unwrap();
    let before_bot = eval_procedure(&proc, &[0, 42], 200).unwrap();
    assert!(matches!(
        before_bot.termination,
        EvalTermination::Returned(Some(EvalValue::I64(0)))
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(proc.live_variable_count(), 0);
    validate_procedure(&proc).unwrap();

    let after_pp = eval_procedure(&proc, &[1, 42], 200).unwrap();
    let after_bot = eval_procedure(&proc, &[0, 42], 200).unwrap();
    assert!(before_pp.semantically_eq(&after_pp));
    assert!(before_bot.semantically_eq(&after_bot));
}

#[test]
fn switch_inside_loop_with_variable_repairs_ssa_through_loop_header() {
    // State-machine loop: `state` variable switches 0 -> 1 -> 2 -> exit,
    // accumulating into `acc` variable through the loop header.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let s0 = proc.append_block();
    let s1 = proc.append_block();
    let exit = proc.append_block();

    let v_state = proc.add_variable(Type::Int32).unwrap();
    let v_acc = proc.add_variable(Type::Int32).unwrap();

    let z = proc.add_const32(Origin::NONE, 0);
    let one = proc.add_const32(Origin::NONE, 1);
    let two = proc.add_const32(Origin::NONE, 2);
    let ten = proc.add_const32(Origin::NONE, 10);
    let hundred = proc.add_const32(Origin::NONE, 100);
    let start_state = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let start_i32 = proc.add_trunc(Origin::NONE, start_state).unwrap();

    let set_st0 = proc.add_set(Origin::NONE, v_state, start_i32).unwrap();
    let set_ac0 = proc.add_set(Origin::NONE, v_acc, z).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [
        z,
        one,
        two,
        ten,
        hundred,
        start_state,
        start_i32,
        set_st0,
        set_ac0,
        je,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let st = proc.add_get(Origin::NONE, v_state).unwrap();
    let sw = proc.add_switch(Origin::NONE, st, vec![0, 1]).unwrap();
    proc.append_to_block(header, st).unwrap();
    proc.append_to_block(header, sw).unwrap();
    proc.set_switch(header, &[s0, s1], exit).unwrap();

    // Case 0: acc += 10, state = 1, goto header
    let a0 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let na0 = proc.add_add(Origin::NONE, a0, ten).unwrap();
    let sa0 = proc.add_set(Origin::NONE, v_acc, na0).unwrap();
    let ss0 = proc.add_set(Origin::NONE, v_state, one).unwrap();
    let j0 = proc.add_jump(Origin::NONE);
    for v in [a0, na0, sa0, ss0, j0] {
        proc.append_to_block(s0, v).unwrap();
    }
    proc.set_jump(s0, header).unwrap();

    // Case 1: acc += 100, state = 2, goto header
    let a1 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let na1 = proc.add_add(Origin::NONE, a1, hundred).unwrap();
    let sa1 = proc.add_set(Origin::NONE, v_acc, na1).unwrap();
    let ss1 = proc.add_set(Origin::NONE, v_state, two).unwrap();
    let j1 = proc.add_jump(Origin::NONE);
    for v in [a1, na1, sa1, ss1, j1] {
        proc.append_to_block(s1, v).unwrap();
    }
    proc.set_jump(s1, header).unwrap();

    let final_acc = proc.add_get(Origin::NONE, v_acc).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_acc)).unwrap();
    proc.append_to_block(exit, final_acc).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let inputs = [0i64, 1, 2, 99];
    let before: Vec<EvalOutcome> = inputs
        .iter()
        .map(|&k| eval_procedure(&proc, &[k], 500).unwrap())
        .collect();
    assert!(matches!(
        before[0].termination,
        EvalTermination::Returned(Some(EvalValue::I32(110)))
    ));
    assert!(matches!(
        before[1].termination,
        EvalTermination::Returned(Some(EvalValue::I32(100)))
    ));
    assert!(matches!(
        before[2].termination,
        EvalTermination::Returned(Some(EvalValue::I32(0)))
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(proc.live_variable_count(), 0);
    validate_procedure(&proc).unwrap();

    for (&k, exp) in inputs.iter().zip(&before) {
        let after = eval_procedure(&proc, &[k], 500).unwrap();
        assert!(exp.semantically_eq(&after), "mismatch for start={k}");
    }
}

#[test]
fn malformed_switch_entry_switch_and_tuples_rejected_deterministically() {
    let mut proc = Procedure::new();
    let f = proc.add_const_double(Origin::NONE, 1.0);
    let i = proc.add_const32(Origin::NONE, 1);

    // Duplicate switch case values rejected.
    assert!(matches!(
        proc.add_switch(Origin::NONE, i, vec![1, 2, 1]),
        Err(ValueError::BadType {
            opcode: Opcode::Switch,
            ..
        })
    ));
    // Non-Int switch discriminant rejected.
    assert!(matches!(
        proc.add_switch(Origin::NONE, f, vec![1]),
        Err(ValueError::BadType {
            opcode: Opcode::Switch,
            ..
        })
    ));

    // Invalid EntrySwitch entrypoint counts rejected.
    assert!(matches!(
        proc.set_num_entrypoints(0),
        Err(ValueError::BadEdge { .. })
    ));
    assert!(matches!(
        proc.set_num_entrypoints(MAX_ENTRYPOINTS + 1),
        Err(ValueError::BadEdge { .. })
    ));

    // Empty tuple, Void element, and nested tuple rejected.
    assert!(matches!(
        proc.add_tuple(vec![]),
        Err(ValueError::BadType { .. })
    ));
    assert!(matches!(
        proc.add_tuple(vec![Type::Int32, Type::Void]),
        Err(ValueError::BadType { .. })
    ));
    let t = proc.add_tuple(vec![Type::Int32, Type::Int64]).unwrap();
    assert!(matches!(
        proc.add_tuple(vec![t]),
        Err(ValueError::BadType { .. })
    ));

    // Arithmetic on Tuple rejected.
    let bt = proc.add_bottom_tuple(Origin::NONE, t).unwrap();
    assert!(matches!(
        proc.add_add(Origin::NONE, bt, bt),
        Err(ValueError::BadType {
            opcode: Opcode::Add,
            ..
        })
    ));
    // Extract out of bounds or on scalar rejected.
    assert!(matches!(
        proc.add_extract(Origin::NONE, bt, 2),
        Err(ValueError::BadType {
            opcode: Opcode::Extract,
            ..
        })
    ));
    assert!(matches!(
        proc.add_extract(Origin::NONE, i, 0),
        Err(ValueError::BadType {
            opcode: Opcode::Extract,
            ..
        })
    ));
    // Unregistered tuple index rejected.
    assert!(matches!(
        proc.add_bottom_tuple(Origin::NONE, Type::Tuple(99)),
        Err(ValueError::BadType {
            opcode: Opcode::BottomTuple,
            ..
        })
    ));
}
