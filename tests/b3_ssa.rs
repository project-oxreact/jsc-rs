// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 checked ProcedureId identity, SSA repair
// (fix_ssa), WorkBudget enforcement, and explicit unsupported-opcode rejection.

use jsc_rs::b3::{
    BlockId, EvalOutcome, EvalTermination, EvalValue, HandleId, LoweringPlan, Opcode, Origin,
    PipelineConfig, Procedure, Reg, Type, ValueError, ValueId, WorkBudget,
    eliminate_dead_code_with_budget, eval_procedure, fix_ssa, optimize_procedure,
    reduce_strength_with_budget, simplify_cfg_with_budget, validate_procedure,
};

fn build_single_block_return(val: i32) -> (Procedure, BlockId, ValueId) {
    let mut proc = Procedure::new();
    let root = proc.append_block();
    let c = proc.add_const32(Origin::NONE, val);
    let ret = proc.add_return(Origin::NONE, Some(c)).unwrap();
    proc.append_to_block(root, c).unwrap();
    proc.append_to_block(root, ret).unwrap();
    (proc, root, c)
}

#[test]
fn checked_procedure_id_rejects_same_index_foreign_handles_and_stale_analyses() {
    let (mut proc_a, root_a, val_a) = build_single_block_return(10);
    let (mut proc_b, root_b, val_b) = build_single_block_return(20);

    assert_ne!(proc_a.id(), proc_b.id());
    assert_eq!(root_a.index(), root_b.index());
    assert_eq!(val_a.index(), val_b.index());

    // Foreign BlockId with identical index 0 is rejected.
    assert!(!proc_a.is_block_live(root_b));
    assert!(matches!(
        proc_a.append_to_block(root_b, val_a),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(b)
        }) if b == root_b
    ));

    // Foreign ValueId with identical index 0 is rejected.
    assert!(proc_a.get_value(val_b).is_none());
    assert!(matches!(
        proc_a.add_add(Origin::NONE, val_a, val_b),
        Err(ValueError::OutOfRange {
            id: HandleId::Value(v)
        }) if v == val_b
    ));

    // Foreign VariableId with identical index 0 is rejected.
    let var_a = proc_a.add_variable(Type::Int32).unwrap();
    let var_b = proc_b.add_variable(Type::Int32).unwrap();
    assert_eq!(var_a.index(), var_b.index());
    assert!(!proc_a.is_variable_live(var_b));
    assert!(matches!(
        proc_a.add_get(Origin::NONE, var_b),
        Err(ValueError::OutOfRange {
            id: HandleId::Variable(v)
        }) if v == var_b
    ));

    // Cross-procedure analyses with identical cfg_epoch are rejected as stale.
    let dom_a = proc_a.dominators().unwrap().clone();
    let loops_a = proc_a.natural_loops().unwrap().clone();
    let plan_a = LoweringPlan::build(&mut proc_a).unwrap();

    assert!(dom_a.is_stale(&proc_b));
    assert!(matches!(
        dom_a.require_fresh(&proc_b),
        Err(ValueError::StaleAnalysis { .. })
    ));
    assert!(loops_a.is_stale(&proc_b));
    assert!(matches!(
        loops_a.require_fresh(&proc_b),
        Err(ValueError::StaleAnalysis { .. })
    ));
    assert!(plan_a.is_stale(&proc_b));
    assert!(matches!(
        plan_a.require_fresh(&proc_b),
        Err(ValueError::StaleAnalysis { .. })
    ));
}

#[test]
fn fix_ssa_local_fast_path_forwards_and_removes_dead_sets() {
    let mut proc = Procedure::new();
    let root = proc.append_block();
    let var = proc.add_variable(Type::Int64).unwrap();
    let dead_var = proc.add_variable(Type::Int64).unwrap();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let c5 = proc.add_const64(Origin::NONE, 5);
    let c9 = proc.add_const64(Origin::NONE, 9);
    let s1 = proc.add_set(Origin::NONE, var, arg).unwrap();
    let g1 = proc.add_get(Origin::NONE, var).unwrap();
    let sum = proc.add_add(Origin::NONE, g1, c5).unwrap();
    let s2 = proc.add_set(Origin::NONE, var, sum).unwrap();
    let dead_set = proc.add_set(Origin::NONE, dead_var, c9).unwrap();
    let g2 = proc.add_get(Origin::NONE, var).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(g2)).unwrap();

    for v in [arg, c5, c9, s1, g1, sum, s2, dead_set, g2, ret] {
        proc.append_to_block(root, v).unwrap();
    }

    let before = eval_procedure(&proc, &[37], 100).unwrap();
    assert!(matches!(
        before.termination,
        EvalTermination::Returned(Some(EvalValue::I64(42)))
    ));

    assert!(fix_ssa(&mut proc, WorkBudget::DEFAULT).unwrap());
    assert_eq!(proc.live_variable_count(), 0);
    // Fast local path must not create Phis.
    for &vid in proc.get_block_values(root).unwrap() {
        assert!(!matches!(
            proc.value(vid).opcode(),
            Opcode::Phi | Opcode::Upsilon | Opcode::Get | Opcode::Set
        ));
    }

    let after = eval_procedure(&proc, &[37], 100).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn fix_ssa_diamond_join_inserts_phi_and_upsilons_matching_eval() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();

    let var = proc.add_variable(Type::Int32).unwrap();

    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(entry, cond).unwrap();
    proc.append_to_block(entry, br).unwrap();
    proc.set_branch(entry, left, right).unwrap();

    let c100 = proc.add_const32(Origin::NONE, 100);
    let set_l = proc.add_set(Origin::NONE, var, c100).unwrap();
    let j_l = proc.add_jump(Origin::NONE);
    proc.append_to_block(left, c100).unwrap();
    proc.append_to_block(left, set_l).unwrap();
    proc.append_to_block(left, j_l).unwrap();
    proc.set_jump(left, join).unwrap();

    let c200 = proc.add_const32(Origin::NONE, 200);
    let set_r = proc.add_set(Origin::NONE, var, c200).unwrap();
    let j_r = proc.add_jump(Origin::NONE);
    proc.append_to_block(right, c200).unwrap();
    proc.append_to_block(right, set_r).unwrap();
    proc.append_to_block(right, j_r).unwrap();
    proc.set_jump(right, join).unwrap();

    let g = proc.add_get(Origin::NONE, var).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(g)).unwrap();
    proc.append_to_block(join, g).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let before_t = eval_procedure(&proc, &[1], 100).unwrap();
    let before_f = eval_procedure(&proc, &[0], 100).unwrap();
    assert!(matches!(
        before_t.termination,
        EvalTermination::Returned(Some(EvalValue::I32(100)))
    ));
    assert!(matches!(
        before_f.termination,
        EvalTermination::Returned(Some(EvalValue::I32(200)))
    ));

    assert!(fix_ssa(&mut proc, WorkBudget::DEFAULT).unwrap());
    assert_eq!(proc.live_variable_count(), 0);
    assert!(
        proc.get_block_values(join)
            .unwrap()
            .iter()
            .any(|&v| proc.value(v).opcode() == Opcode::Phi)
    );

    let after_t = eval_procedure(&proc, &[1], 100).unwrap();
    let after_f = eval_procedure(&proc, &[0], 100).unwrap();
    assert!(before_t.semantically_eq(&after_t));
    assert!(before_f.semantically_eq(&after_f));
}

#[test]
fn fix_ssa_loop_accumulator_with_critical_edge_and_full_opt_pipeline() {
    // Computes sum(1..=n) using mutable Variables `i` and `sum` across a loop
    // whose header branches directly to body and exit.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let var_i = proc.add_variable(Type::Int64).unwrap();
    let var_sum = proc.add_variable(Type::Int64).unwrap();

    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let set_i0 = proc.add_set(Origin::NONE, var_i, n).unwrap();
    let set_s0 = proc.add_set(Origin::NONE, var_sum, zero).unwrap();
    let j0 = proc.add_jump(Origin::NONE);
    for v in [n, zero, set_i0, set_s0, j0] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let gi_h = proc.add_get(Origin::NONE, var_i).unwrap();
    let cmp = proc
        .add_binary(Opcode::GreaterThan, false, Origin::NONE, gi_h, zero)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [gi_h, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let gi_b = proc.add_get(Origin::NONE, var_i).unwrap();
    let gs_b = proc.add_get(Origin::NONE, var_sum).unwrap();
    let next_s = proc.add_add(Origin::NONE, gs_b, gi_b).unwrap();
    let one = proc.add_const64(Origin::NONE, 1);
    let next_i = proc.add_sub(Origin::NONE, gi_b, one).unwrap();
    let set_s1 = proc.add_set(Origin::NONE, var_sum, next_s).unwrap();
    let set_i1 = proc.add_set(Origin::NONE, var_i, next_i).unwrap();
    let j_back = proc.add_jump(Origin::NONE);
    for v in [gi_b, gs_b, next_s, one, next_i, set_s1, set_i1, j_back] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let gs_e = proc.add_get(Origin::NONE, var_sum).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(gs_e)).unwrap();
    proc.append_to_block(exit, gs_e).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    // LoweringPlan must explicitly refuse unlowered Get/Set before fix_ssa.
    assert!(matches!(
        LoweringPlan::build(&mut proc),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::Set | Opcode::Get,
            ..
        })
    ));

    let inputs = [0i64, 1, 5, 10];
    let before: Vec<EvalOutcome> = inputs
        .iter()
        .map(|&k| eval_procedure(&proc, &[k], 2_000).unwrap())
        .collect();
    assert!(matches!(
        before[0].termination,
        EvalTermination::Returned(Some(EvalValue::I64(0)))
    ));
    assert!(matches!(
        before[1].termination,
        EvalTermination::Returned(Some(EvalValue::I64(1)))
    ));
    assert!(matches!(
        before[2].termination,
        EvalTermination::Returned(Some(EvalValue::I64(15)))
    ));
    assert!(matches!(
        before[3].termination,
        EvalTermination::Returned(Some(EvalValue::I64(55)))
    ));

    // Optimize via full O2 pipeline (runs fix_ssa automatically, then CFG/strength/DCE).
    let report = optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "fix_ssa" && p.changed)
    );
    assert_eq!(proc.live_variable_count(), 0);

    // LoweringPlan now succeeds cleanly.
    let plan = LoweringPlan::build(&mut proc).unwrap();
    assert!(!plan.is_stale(&proc));

    for (&k, expected) in inputs.iter().zip(&before) {
        let after = eval_procedure(&proc, &[k], 2_000).unwrap();
        assert!(expected.semantically_eq(&after), "mismatch for n={k}");
    }
}

#[test]
fn fix_ssa_irreducible_two_entry_loop_preserves_semantics() {
    // Irreducible CFG: entry branches to `a` or `b`; `a` and `b` ping-pong
    // decrementing `count` and accumulating into `acc` until `count <= 0`.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let a = proc.append_block();
    let b = proc.append_block();
    let exit = proc.append_block();

    let v_count = proc.add_variable(Type::Int64).unwrap();
    let v_acc = proc.add_variable(Type::Int64).unwrap();

    let which = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let start_n = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let ten = proc.add_const64(Origin::NONE, 10);
    let s_c0 = proc.add_set(Origin::NONE, v_count, start_n).unwrap();
    let s_a0 = proc.add_set(Origin::NONE, v_acc, zero).unwrap();
    let br0 = proc.add_branch(Origin::NONE, which).unwrap();
    for v in [which, start_n, zero, one, ten, s_c0, s_a0, br0] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, a, b).unwrap();

    // Block a: acc += 1; count -= 1; if count > 0 goto b else exit
    let ga_a = proc.add_get(Origin::NONE, v_acc).unwrap();
    let gc_a = proc.add_get(Origin::NONE, v_count).unwrap();
    let na_a = proc.add_add(Origin::NONE, ga_a, one).unwrap();
    let nc_a = proc.add_sub(Origin::NONE, gc_a, one).unwrap();
    let sa_a = proc.add_set(Origin::NONE, v_acc, na_a).unwrap();
    let sc_a = proc.add_set(Origin::NONE, v_count, nc_a).unwrap();
    let cmp_a = proc
        .add_binary(Opcode::GreaterThan, false, Origin::NONE, nc_a, zero)
        .unwrap();
    let br_a = proc.add_branch(Origin::NONE, cmp_a).unwrap();
    for v in [ga_a, gc_a, na_a, nc_a, sa_a, sc_a, cmp_a, br_a] {
        proc.append_to_block(a, v).unwrap();
    }
    proc.set_branch(a, b, exit).unwrap();

    // Block b: acc += 10; count -= 1; if count > 0 goto a else exit
    let ga_b = proc.add_get(Origin::NONE, v_acc).unwrap();
    let gc_b = proc.add_get(Origin::NONE, v_count).unwrap();
    let na_b = proc.add_add(Origin::NONE, ga_b, ten).unwrap();
    let nc_b = proc.add_sub(Origin::NONE, gc_b, one).unwrap();
    let sa_b = proc.add_set(Origin::NONE, v_acc, na_b).unwrap();
    let sc_b = proc.add_set(Origin::NONE, v_count, nc_b).unwrap();
    let cmp_b = proc
        .add_binary(Opcode::GreaterThan, false, Origin::NONE, nc_b, zero)
        .unwrap();
    let br_b = proc.add_branch(Origin::NONE, cmp_b).unwrap();
    for v in [ga_b, gc_b, na_b, nc_b, sa_b, sc_b, cmp_b, br_b] {
        proc.append_to_block(b, v).unwrap();
    }
    proc.set_branch(b, a, exit).unwrap();

    let final_acc = proc.add_get(Origin::NONE, v_acc).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_acc)).unwrap();
    proc.append_to_block(exit, final_acc).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let cases = [(1i64, 1i64), (1, 4), (0, 1), (0, 5)];
    let before: Vec<EvalOutcome> = cases
        .iter()
        .map(|&(w, n)| eval_procedure(&proc, &[w, n], 2_000).unwrap())
        .collect();

    assert!(fix_ssa(&mut proc, WorkBudget::DEFAULT).unwrap());
    assert_eq!(proc.live_variable_count(), 0);
    validate_procedure(&proc).unwrap();

    for (&(w, n), expected) in cases.iter().zip(&before) {
        let after = eval_procedure(&proc, &[w, n], 2_000).unwrap();
        assert!(expected.semantically_eq(&after), "mismatch for ({w}, {n})");
    }
}

#[test]
fn fix_ssa_uninitialized_variable_materializes_zero_bottom() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let set_arm = proc.append_block();
    let skip_arm = proc.append_block();
    let join = proc.append_block();

    let var = proc.add_variable(Type::Int32).unwrap();
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(entry, cond).unwrap();
    proc.append_to_block(entry, br).unwrap();
    proc.set_branch(entry, set_arm, skip_arm).unwrap();

    let c77 = proc.add_const32(Origin::NONE, 77);
    let s = proc.add_set(Origin::NONE, var, c77).unwrap();
    let j1 = proc.add_jump(Origin::NONE);
    proc.append_to_block(set_arm, c77).unwrap();
    proc.append_to_block(set_arm, s).unwrap();
    proc.append_to_block(set_arm, j1).unwrap();
    proc.set_jump(set_arm, join).unwrap();

    let j2 = proc.add_jump(Origin::NONE);
    proc.append_to_block(skip_arm, j2).unwrap();
    proc.set_jump(skip_arm, join).unwrap();

    let g = proc.add_get(Origin::NONE, var).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(g)).unwrap();
    proc.append_to_block(join, g).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let before_t = eval_procedure(&proc, &[1], 100).unwrap();
    let before_f = eval_procedure(&proc, &[0], 100).unwrap();
    assert!(matches!(
        before_t.termination,
        EvalTermination::Returned(Some(EvalValue::I32(77)))
    ));
    assert!(matches!(
        before_f.termination,
        EvalTermination::Returned(Some(EvalValue::I32(0)))
    ));

    // O0 still repairs SSA so lowering always sees valid SSA IR.
    let report = optimize_procedure(&mut proc, PipelineConfig::o0()).unwrap();
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "fix_ssa" && p.changed)
    );
    LoweringPlan::build(&mut proc).unwrap();

    let after_t = eval_procedure(&proc, &[1], 100).unwrap();
    let after_f = eval_procedure(&proc, &[0], 100).unwrap();
    assert!(before_t.semantically_eq(&after_t));
    assert!(before_f.semantically_eq(&after_f));
}

fn build_small_var_proc() -> (Procedure, jsc_rs::b3::VariableId) {
    let mut proc = Procedure::new();
    let root = proc.append_block();
    let v32 = proc.add_variable(Type::Int32).unwrap();
    let c32 = proc.add_const32(Origin::NONE, 7);
    let s = proc.add_set(Origin::NONE, v32, c32).unwrap();
    let g = proc.add_get(Origin::NONE, v32).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(g)).unwrap();
    for v in [c32, s, g, ret] {
        proc.append_to_block(root, v).unwrap();
    }
    (proc, v32)
}

#[test]
fn work_budgets_and_malformed_variable_graphs_fail_deterministically() {
    let mut proc = Procedure::new();
    assert!(matches!(
        proc.add_variable(Type::Void),
        Err(ValueError::BadType { .. })
    ));

    let v32 = proc.add_variable(Type::Int32).unwrap();
    let c64 = proc.add_const64(Origin::NONE, 1);
    assert!(matches!(
        proc.add_set(Origin::NONE, v32, c64),
        Err(ValueError::BadType {
            opcode: Opcode::Set,
            ..
        })
    ));

    // Tiny budget triggers explicit BudgetExceeded error across passes.
    let (mut p_ssa, _) = build_small_var_proc();
    assert!(matches!(
        fix_ssa(&mut p_ssa, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "fix_ssa",
            ..
        })
    ));

    let (mut p_cfg, _) = build_small_var_proc();
    assert!(matches!(
        simplify_cfg_with_budget(&mut p_cfg, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "simplify_cfg",
            ..
        })
    ));

    let (mut p_rs, _) = build_small_var_proc();
    assert!(matches!(
        reduce_strength_with_budget(&mut p_rs, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "reduce_strength",
            ..
        })
    ));

    let (mut p_dce, _) = build_small_var_proc();
    assert!(matches!(
        eliminate_dead_code_with_budget(&mut p_dce, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "eliminate_dead_code",
            ..
        })
    ));

    // Deleting a variable still referenced by Get/Set fails validate_procedure.
    let (mut p_del, v_del) = build_small_var_proc();
    p_del.delete_variable(v_del).unwrap();
    assert!(matches!(
        validate_procedure(&p_del),
        Err(ValueError::OutOfRange {
            id: HandleId::Variable(v)
        }) if v == v_del
    ));
}
