// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for end-to-end Stage 8 B3 pipeline differential
// verification (SSA repair + LICM + CSE + memory/effect modeling + lowering),
// deterministic malformed graph rejection, and pass work-budget exhaustion.

use jsc_rs::b3::{
    Effects, EvalOutcome, EvalTermination, HeapRange, LoweringPlan, MemoryMeta, Mutability, Opcode,
    Origin, PatchpointMeta, PipelineConfig, Procedure, Reg, TrapKind, Type, ValueError, WorkBudget,
    ensure_loop_pre_headers_with_budget, eval_procedure_with_memory,
    hoist_loop_invariant_values_with_budget, optimize_and_prepare_lowering, optimize_procedure,
    validate_procedure,
};

#[test]
fn end_to_end_stage8_pipeline_differential_with_variables_memory_cse_licm_checks_and_patchpoints() {
    // Full Stage 8 procedure combining:
    // - Mutable Variables (`Get`/`Set`) repaired by `fix_ssa`
    // - Loop-invariant pure expressions + disjoint-range Load hoisted by LICM
    // - Redundant pure expressions + store-to-load forwarding + aliased write clobbering by CSE
    // - Check side-exit, Patchpoint trace event, Fence event, and final memory state
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let even_arm = proc.append_block();
    let odd_arm = proc.append_block();
    let latch = proc.append_block();
    let exit = proc.append_block();

    let v_i = proc.add_variable(Type::Int32).unwrap();
    let v_acc = proc.add_variable(Type::Int32).unwrap();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let guard_flag = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let n = proc.add_trunc(Origin::NONE, n64).unwrap();
    let zero = proc.add_const32(Origin::NONE, 0);
    let one = proc.add_const32(Origin::NONE, 1);
    let two = proc.add_const32(Origin::NONE, 2);

    let r_const = HeapRange::new(0, 4);
    let r_scratch = HeapRange::new(4, 8);
    let r_accum = HeapRange::new(8, 12);

    // Side-exit guard before loop.
    let chk = proc.add_check(Origin::bytecode(1), guard_flag).unwrap();
    let s_i0 = proc.add_set(Origin::NONE, v_i, zero).unwrap();
    let s_a0 = proc.add_set(Origin::NONE, v_acc, zero).unwrap();
    let st_init = proc
        .add_store(
            Origin::NONE,
            zero,
            ptr,
            MemoryMeta::store(Type::Int32, 8, r_accum),
        )
        .unwrap();
    let j0 = proc.add_jump(Origin::NONE);
    for v in [
        ptr, n64, guard_flag, n, zero, one, two, chk, s_i0, s_a0, st_init, j0,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    // Header: loop-invariant disjoint load from [0,4) and immutable load, plus loop condition.
    let gi_h = proc.add_get(Origin::NONE, v_i).unwrap();
    let ld_const = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, r_const).with_mutability(Mutability::Immutable),
        )
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, gi_h, n)
        .unwrap();
    let is_odd = proc
        .add_binary(Opcode::BitAnd, false, Origin::NONE, gi_h, one)
        .unwrap();
    let br_h = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [gi_h, ld_const, cmp, is_odd, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    let body_dispatch = proc.append_block();
    proc.set_branch(header, body_dispatch, exit).unwrap();

    // Dispatch even vs odd arm.
    let br_parity = proc.add_branch(Origin::NONE, is_odd).unwrap();
    proc.append_to_block(body_dispatch, br_parity).unwrap();
    proc.set_branch(body_dispatch, odd_arm, even_arm).unwrap();

    // Even arm: redundant pure ops (for CSE) + store-to-load forwarding on r_scratch.
    let inv_expr1 = proc.add_mul(Origin::NONE, ld_const, two).unwrap();
    let inv_expr2 = proc.add_mul(Origin::NONE, two, ld_const).unwrap();
    let st_scr = proc
        .add_store(
            Origin::NONE,
            inv_expr1,
            ptr,
            MemoryMeta::store(Type::Int32, 4, r_scratch),
        )
        .unwrap();
    let ld_scr = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 4, r_scratch),
        )
        .unwrap();
    let ga_e = proc.add_get(Origin::NONE, v_acc).unwrap();
    let add_e1 = proc.add_add(Origin::NONE, ga_e, ld_scr).unwrap();
    let add_e2 = proc.add_add(Origin::NONE, add_e1, inv_expr2).unwrap();
    let set_ae = proc.add_set(Origin::NONE, v_acc, add_e2).unwrap();
    let j_e = proc.add_jump(Origin::NONE);
    for v in [
        inv_expr1, inv_expr2, st_scr, ld_scr, ga_e, add_e1, add_e2, set_ae, j_e,
    ] {
        proc.append_to_block(even_arm, v).unwrap();
    }
    proc.set_jump(even_arm, latch).unwrap();

    // Odd arm: updates aliased accumulator in memory [8,12), executes Fence + Patchpoint.
    let ld_acc = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 8, r_accum))
        .unwrap();
    let bumped_acc = proc.add_add(Origin::NONE, ld_acc, ld_const).unwrap();
    let st_acc = proc
        .add_store(
            Origin::NONE,
            bumped_acc,
            ptr,
            MemoryMeta::store(Type::Int32, 8, r_accum),
        )
        .unwrap();
    let fence = proc.add_fence(Origin::NONE, r_accum, r_accum).unwrap();
    let pp = proc
        .add_patchpoint(
            Origin::bytecode(2),
            Type::Void,
            vec![bumped_acc],
            PatchpointMeta::with_effects(42, Effects::for_call(), 1, 0),
        )
        .unwrap();
    let ga_o = proc.add_get(Origin::NONE, v_acc).unwrap();
    let ld_acc2 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 8, r_accum))
        .unwrap();
    let add_o = proc.add_add(Origin::NONE, ga_o, ld_acc2).unwrap();
    let set_ao = proc.add_set(Origin::NONE, v_acc, add_o).unwrap();
    let j_o = proc.add_jump(Origin::NONE);
    for v in [
        ld_acc, bumped_acc, st_acc, fence, pp, ga_o, ld_acc2, add_o, set_ao, j_o,
    ] {
        proc.append_to_block(odd_arm, v).unwrap();
    }
    proc.set_jump(odd_arm, latch).unwrap();

    // Latch: increment i and jump back to header.
    let gi_l = proc.add_get(Origin::NONE, v_i).unwrap();
    let next_i = proc.add_add(Origin::NONE, gi_l, one).unwrap();
    let set_il = proc.add_set(Origin::NONE, v_i, next_i).unwrap();
    let j_l = proc.add_jump(Origin::NONE);
    for v in [gi_l, next_i, set_il, j_l] {
        proc.append_to_block(latch, v).unwrap();
    }
    proc.set_jump(latch, header).unwrap();

    // Exit: return v_acc + mem[8..12].
    let final_v = proc.add_get(Origin::NONE, v_acc).unwrap();
    let final_m = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 8, r_accum))
        .unwrap();
    let total = proc.add_add(Origin::NONE, final_v, final_m).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(total)).unwrap();
    for v in [final_v, final_m, total, ret] {
        proc.append_to_block(exit, v).unwrap();
    }

    let mut init_mem = [0u8; 16];
    init_mem[0..4].copy_from_slice(&7i32.to_le_bytes());

    let test_cases = [
        ([0i64, 0, 0], &init_mem[..]),
        ([0, 1, 0], &init_mem[..]),
        ([0, 5, 0], &init_mem[..]),
        ([0, 6, 0], &init_mem[..]),
        // Side-exit case (guard_flag = 1)
        ([0, 5, 1], &init_mem[..]),
    ];

    let before_outcomes: Vec<EvalOutcome> = test_cases
        .iter()
        .map(|&(args, mem)| eval_procedure_with_memory(&proc, &args, mem, 10_000).unwrap())
        .collect();
    assert!(matches!(
        before_outcomes[4].termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));

    // Full optimization + checked lowering plan.
    let (report, plan) = optimize_and_prepare_lowering(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "fix_ssa" && p.changed)
    );
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "hoist_loop_invariant_values")
    );
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "eliminate_common_subexpressions")
    );
    assert!(!plan.is_stale(&proc));
    assert_eq!(proc.live_variable_count(), 0);

    for (&(args, mem), before) in test_cases.iter().zip(&before_outcomes) {
        let after = eval_procedure_with_memory(&proc, &args, mem, 10_000).unwrap();
        assert!(
            before.semantically_eq(&after),
            "semantic mismatch for args={args:?}: before={before:?}, after={after:?}"
        );
    }
}

#[test]
fn deterministic_malformed_graph_corpus_is_rejected_without_panics() {
    // 1. Empty block fails CFG validation.
    let mut empty = Procedure::new();
    let _b0 = empty.append_block();
    assert!(matches!(
        validate_procedure(&empty),
        Err(ValueError::BadTerminalPlacement { .. })
    ));

    // 2. Terminal placed before last value fails CFG validation.
    let mut mid_term = Procedure::new();
    let b0 = mid_term.append_block();
    let j = mid_term.add_jump(Origin::NONE);
    let c = mid_term.add_const32(Origin::NONE, 1);
    mid_term.append_to_block(b0, j).unwrap();
    mid_term.append_to_block(b0, c).unwrap();
    assert!(matches!(
        validate_procedure(&mid_term),
        Err(ValueError::BadTerminalPlacement { .. })
    ));

    // 3. Branch with wrong successor arity (only 1 edge).
    let mut bad_arity = Procedure::new();
    let b0 = bad_arity.append_block();
    let b1 = bad_arity.append_block();
    let c = bad_arity.add_const32(Origin::NONE, 1);
    let br = bad_arity.add_branch(Origin::NONE, c).unwrap();
    bad_arity.append_to_block(b0, c).unwrap();
    bad_arity.append_to_block(b0, br).unwrap();
    bad_arity.set_jump(b0, b1).unwrap();
    let r = bad_arity.add_return(Origin::NONE, None).unwrap();
    bad_arity.append_to_block(b1, r).unwrap();
    assert!(matches!(
        validate_procedure(&bad_arity),
        Err(ValueError::BadEdge { .. })
    ));

    // 4. Patchpoint declaring exits_sideways with empty reads violates effect boundary.
    let mut bad_eff = Procedure::new();
    let b0 = bad_eff.append_block();
    let mut eff = Effects::none();
    eff.exits_sideways = true;
    eff.reads = HeapRange::EMPTY;
    let pp = bad_eff
        .add_patchpoint(
            Origin::NONE,
            Type::Void,
            vec![],
            PatchpointMeta::with_effects(1, eff, 0, 0),
        )
        .unwrap();
    let r = bad_eff.add_return(Origin::NONE, None).unwrap();
    bad_eff.append_to_block(b0, pp).unwrap();
    bad_eff.append_to_block(b0, r).unwrap();
    assert!(matches!(
        validate_procedure(&bad_eff),
        Err(ValueError::Validation { .. })
    ));

    // 5. SSA use before def inside same block fails validation.
    let mut use_before_def = Procedure::new();
    let b0 = use_before_def.append_block();
    let c1 = use_before_def.add_const32(Origin::NONE, 1);
    let add = use_before_def.add_add(Origin::NONE, c1, c1).unwrap();
    let ret = use_before_def.add_return(Origin::NONE, Some(add)).unwrap();
    // Append `add` BEFORE its child `c1`!
    use_before_def.append_to_block(b0, add).unwrap();
    use_before_def.append_to_block(b0, c1).unwrap();
    use_before_def.append_to_block(b0, ret).unwrap();
    assert!(matches!(
        validate_procedure(&use_before_def),
        Err(ValueError::Validation { .. })
    ));
}

#[test]
fn pipeline_and_licm_enforce_explicit_work_budgets() {
    let build_loop = || {
        let mut p = Procedure::new();
        let e = p.append_block();
        let h = p.append_block();
        let ex = p.append_block();
        let x = p.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let c1 = p.add_const64(Origin::NONE, 1);
        let je = p.add_jump(Origin::NONE);
        for v in [x, c1, je] {
            p.append_to_block(e, v).unwrap();
        }
        p.set_jump(e, h).unwrap();
        let inv = p.add_add(Origin::NONE, x, c1).unwrap();
        let br = p.add_branch(Origin::NONE, x).unwrap();
        for v in [inv, br] {
            p.append_to_block(h, v).unwrap();
        }
        p.set_branch(h, h, ex).unwrap();
        let ret = p.add_return(Origin::NONE, Some(inv)).unwrap();
        p.append_to_block(ex, ret).unwrap();
        p
    };

    let mut p1 = build_loop();
    assert!(matches!(
        ensure_loop_pre_headers_with_budget(&mut p1, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "ensure_loop_pre_headers",
            ..
        })
    ));

    let mut p2 = build_loop();
    assert!(matches!(
        hoist_loop_invariant_values_with_budget(&mut p2, WorkBudget::new(2)),
        Err(ValueError::BudgetExceeded { .. })
    ));

    let mut p3 = build_loop();
    let cfg = PipelineConfig::o2().with_work_budget(WorkBudget::new(2));
    assert!(matches!(
        optimize_procedure(&mut p3, cfg),
        Err(ValueError::BudgetExceeded { .. })
    ));

    // Normal budget succeeds and produces a valid lowering plan.
    let mut p4 = build_loop();
    optimize_procedure(&mut p4, PipelineConfig::o2()).unwrap();
    LoweringPlan::build(&mut p4).unwrap();
}
