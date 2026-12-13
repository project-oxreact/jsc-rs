// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for constant switch folding, case pruning, single-case
// branch conversion, EntrySwitch folding, Extract(BottomTuple) folding,
// Extract CSE, and iterative balanced-BST Switch-to-Branch lowering.

use jsc_rs::b3::{
    EvalOutcome, EvalTermination, EvalValue, Opcode, Origin, PatchpointMeta, PipelineConfig,
    Procedure, Reg, Type, ValueError, WorkBudget, eliminate_common_subexpressions, eval_procedure,
    eval_procedure_at_entrypoint, lower_switches_to_branches,
    lower_switches_to_branches_with_budget, optimize_procedure, simplify_cfg, validate_procedure,
};

#[test]
fn constant_switch_folds_directly_to_jump_and_collapses_cfg() {
    let build = |const_disc: i32| {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let c1 = proc.append_block();
        let c2 = proc.append_block();
        let def = proc.append_block();
        let join = proc.append_block();

        let disc = proc.add_const32(Origin::NONE, const_disc);
        let sw = proc.add_switch(Origin::NONE, disc, vec![10, 20]).unwrap();
        proc.append_to_block(entry, disc).unwrap();
        proc.append_to_block(entry, sw).unwrap();
        proc.set_switch(entry, &[c1, c2], def).unwrap();

        let phi = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
        for (blk, v) in [(c1, 111), (c2, 222), (def, 333)] {
            let k = proc.add_const32(Origin::NONE, v);
            let up = proc.add_upsilon(Origin::NONE, k, Some(phi)).unwrap();
            let j = proc.add_jump(Origin::NONE);
            for n in [k, up, j] {
                proc.append_to_block(blk, n).unwrap();
            }
            proc.set_jump(blk, join).unwrap();
        }
        let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
        proc.append_to_block(join, phi).unwrap();
        proc.append_to_block(join, ret).unwrap();
        proc
    };

    for (disc, expected) in [(10, 111), (20, 222), (99, 333)] {
        let mut proc = build(disc);
        let before = eval_procedure(&proc, &[], 100).unwrap();
        assert!(matches!(
            before.termination,
            EvalTermination::Returned(Some(EvalValue::I32(v))) if v == expected
        ));

        optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
        assert_eq!(
            proc.live_block_count(),
            1,
            "constant switch collapses to 1 block"
        );
        let after = eval_procedure(&proc, &[], 100).unwrap();
        assert!(before.semantically_eq(&after));
    }
}

#[test]
fn switch_case_pruning_and_single_case_branch_lowering_preserve_semantics() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let hit = proc.append_block();
    let def = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let key = proc.add_trunc(Origin::NONE, arg).unwrap();
    // Cases: 1 -> def (redundant with fall-through), (1i64 << 40) -> hit (impossible for Int32!),
    // 5 -> hit (the only reachable distinct case!).
    let sw = proc
        .add_switch(Origin::NONE, key, vec![1, 1i64 << 40, 5])
        .unwrap();
    for v in [arg, key, sw] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_switch(entry, &[def, hit, hit], def).unwrap();

    let c1 = proc.add_const32(Origin::NONE, 42);
    let r1 = proc.add_return(Origin::NONE, Some(c1)).unwrap();
    proc.append_to_block(hit, c1).unwrap();
    proc.append_to_block(hit, r1).unwrap();

    let c2 = proc.add_const32(Origin::NONE, -1);
    let r2 = proc.add_return(Origin::NONE, Some(c2)).unwrap();
    proc.append_to_block(def, c2).unwrap();
    proc.append_to_block(def, r2).unwrap();

    let inputs = [0i64, 1, 5, 1i64 << 40];
    let before: Vec<EvalOutcome> = inputs
        .iter()
        .map(|&k| eval_procedure(&proc, &[k], 100).unwrap())
        .collect();

    assert!(simplify_cfg(&mut proc).unwrap());
    // Single remaining case folded Switch into Equal + Branch!
    let last_op = proc
        .value(*proc.get_block_values(entry).unwrap().last().unwrap())
        .opcode();
    assert_eq!(last_op, Opcode::Branch);
    validate_procedure(&proc).unwrap();

    for (&k, exp) in inputs.iter().zip(&before) {
        let after = eval_procedure(&proc, &[k], 100).unwrap();
        assert!(exp.semantically_eq(&after), "mismatch for input={k}");
    }
}

#[test]
fn uniform_entry_switch_folds_to_jump_and_bottom_tuple_extract_folds_to_zero() {
    let mut proc = Procedure::new();
    proc.set_num_entrypoints(2).unwrap();
    let t_ty = proc.add_tuple(vec![Type::Int32, Type::Int64]).unwrap();

    let entry = proc.append_block();
    let target = proc.append_block();
    let esw = proc.add_entry_switch(Origin::NONE);
    proc.append_to_block(entry, esw).unwrap();
    proc.set_entry_switch(entry, &[target, target]).unwrap();

    let bt = proc.add_bottom_tuple(Origin::NONE, t_ty).unwrap();
    let e0 = proc.add_extract(Origin::NONE, bt, 0).unwrap();
    let e1 = proc.add_extract(Origin::NONE, bt, 1).unwrap();
    let e0_64 = proc.add_sext32(Origin::NONE, e0).unwrap();
    let sum = proc.add_add(Origin::NONE, e0_64, e1).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [bt, e0, e1, e0_64, sum, ret] {
        proc.append_to_block(target, v).unwrap();
    }

    let b0 = eval_procedure_at_entrypoint(&proc, 0, &[], &[], 100).unwrap();
    let b1 = eval_procedure_at_entrypoint(&proc, 1, &[], &[], 100).unwrap();
    assert!(matches!(
        b0.termination,
        EvalTermination::Returned(Some(EvalValue::I64(0)))
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(proc.live_block_count(), 1);
    let a0 = eval_procedure_at_entrypoint(&proc, 0, &[], &[], 100).unwrap();
    let a1 = eval_procedure_at_entrypoint(&proc, 1, &[], &[], 100).unwrap();
    assert!(b0.semantically_eq(&a0));
    assert!(b1.semantically_eq(&a1));

    // Also test Extract CSE on a tuple returned by Patchpoint.
    let mut p_cse = Procedure::new();
    let tt = p_cse.add_tuple(vec![Type::Int32, Type::Int32]).unwrap();
    let r = p_cse.append_block();
    let arg = p_cse.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let pp = p_cse
        .add_patchpoint(Origin::NONE, tt, vec![arg], PatchpointMeta::call(3))
        .unwrap();
    let ex1 = p_cse.add_extract(Origin::NONE, pp, 0).unwrap();
    let ex2 = p_cse.add_extract(Origin::NONE, pp, 0).unwrap();
    let add = p_cse.add_add(Origin::NONE, ex1, ex2).unwrap();
    let ret2 = p_cse.add_return(Origin::NONE, Some(add)).unwrap();
    for v in [arg, pp, ex1, ex2, add, ret2] {
        p_cse.append_to_block(r, v).unwrap();
    }
    let before = eval_procedure(&p_cse, &[12], 100).unwrap();
    assert!(eliminate_common_subexpressions(&mut p_cse).unwrap());
    assert_eq!(p_cse.value(ex2).opcode(), Opcode::Identity);
    let after = eval_procedure(&p_cse, &[12], 100).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn iterative_lower_switches_to_branches_builds_balanced_bst_and_preserves_phi_upsilons() {
    // 7 unsorted cases including negative and extreme values, with an Upsilon
    // placed in the switch block itself feeding a Phi in the join block!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let join = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let phi = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let c_def = proc.add_const64(Origin::NONE, -1);
    // Upsilon in entry sets default value before Switch; matched arms override it.
    let up_def = proc.add_upsilon(Origin::NONE, c_def, Some(phi)).unwrap();

    let case_vals = vec![50i64, -100, 0, 7, -1, 1000, 2];
    let mut targets = Vec::new();
    for (i, &cv) in case_vals.iter().enumerate() {
        let blk = proc.append_block();
        let val = proc.add_const64(Origin::NONE, (i as i64 + 1) * 100 + cv);
        let up = proc.add_upsilon(Origin::NONE, val, Some(phi)).unwrap();
        let j = proc.add_jump(Origin::NONE);
        for v in [val, up, j] {
            proc.append_to_block(blk, v).unwrap();
        }
        proc.set_jump(blk, join).unwrap();
        targets.push(blk);
    }

    let sw = proc
        .add_switch(Origin::NONE, arg, case_vals.clone())
        .unwrap();
    for v in [arg, c_def, up_def, sw] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_switch(entry, &targets, join).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(join, phi).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let probes = [-1000i64, -100, -2, -1, 0, 1, 2, 7, 8, 50, 999, 1000, 1001];
    let before: Vec<EvalOutcome> = probes
        .iter()
        .map(|&k| eval_procedure(&proc, &[k], 500).unwrap())
        .collect();

    // Budget enforcement check.
    assert!(matches!(
        lower_switches_to_branches_with_budget(&mut proc, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "lower_switches_to_branches",
            ..
        })
    ));

    // Lower all switches to balanced binary-search branches.
    assert!(lower_switches_to_branches(&mut proc).unwrap());
    for b in proc.blocks() {
        for &vid in proc.get_block_values(b).unwrap() {
            assert_ne!(proc.value(vid).opcode(), Opcode::Switch);
        }
    }
    validate_procedure(&proc).unwrap();

    for (&k, exp) in probes.iter().zip(&before) {
        let after = eval_procedure(&proc, &[k], 500).unwrap();
        assert!(exp.semantically_eq(&after), "BST mismatch for key={k}");
    }
}
