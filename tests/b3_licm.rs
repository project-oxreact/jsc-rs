// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 loop pre-header insertion (ensure_loop_pre_headers)
// and safe loop-invariant code motion (hoist_loop_invariant_values).

use jsc_rs::b3::{
    EvalTermination, EvalValue, HeapRange, LoweringPlan, MemoryMeta, Mutability, Opcode, Origin,
    PipelineConfig, Procedure, Reg, TrapKind, Type, ValueError, WorkBudget,
    ensure_loop_pre_headers, eval_procedure, eval_procedure_with_memory,
    hoist_loop_invariant_values, hoist_loop_invariant_values_with_budget, optimize_procedure,
    validate_procedure,
};

#[test]
fn licm_hoists_cascading_pure_expressions_and_creates_pre_header_for_multi_entry_loop() {
    // Entry branches to p1 or p2, both jumping to loop `header` -> `body` -> `header`,
    // exiting to `exit`. Loop body computes cascading invariant `t1 = a * 3; t2 = t1 + b`.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let p1 = proc.append_block();
    let p2 = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let which = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let br0 = proc.add_branch(Origin::NONE, which).unwrap();
    for v in [which, a, b, n, zero, one, br0] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, p1, p2).unwrap();

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = proc.add_phi(Origin::NONE, Type::Int64).unwrap();

    let c10 = proc.add_const64(Origin::NONE, 10);
    let up_i_p1 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_a_p1 = proc.add_upsilon(Origin::NONE, c10, Some(phi_acc)).unwrap();
    let j_p1 = proc.add_jump(Origin::NONE);
    for v in [c10, up_i_p1, up_a_p1, j_p1] {
        proc.append_to_block(p1, v).unwrap();
    }
    proc.set_jump(p1, header).unwrap();

    let c20 = proc.add_const64(Origin::NONE, 20);
    let up_i_p2 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_a_p2 = proc.add_upsilon(Origin::NONE, c20, Some(phi_acc)).unwrap();
    let j_p2 = proc.add_jump(Origin::NONE);
    for v in [c20, up_i_p2, up_a_p2, j_p2] {
        proc.append_to_block(p2, v).unwrap();
    }
    proc.set_jump(p2, header).unwrap();

    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
        .unwrap();
    let br_h = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, phi_acc, cmp, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    // Cascading loop-invariant values inside body: const 3 -> a * 3 -> (a * 3) + b.
    let c3 = proc.add_const64(Origin::NONE, 3);
    let inv1 = proc.add_mul(Origin::NONE, a, c3).unwrap();
    let inv2 = proc.add_add(Origin::NONE, inv1, b).unwrap();
    let next_acc = proc.add_add(Origin::NONE, phi_acc, inv2).unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i_b = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_a_b = proc
        .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
        .unwrap();
    let j_b = proc.add_jump(Origin::NONE);
    for v in [c3, inv1, inv2, next_acc, next_i, up_i_b, up_a_b, j_b] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi_acc)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let before_1 = eval_procedure(&proc, &[1, 4, 5, 6], 2_000).unwrap();
    let before_0 = eval_procedure(&proc, &[0, 4, 5, 6], 2_000).unwrap();
    // 10 + 6 * (4*3 + 5) = 10 + 102 = 112; 20 + 102 = 122
    assert!(matches!(
        before_1.termination,
        EvalTermination::Returned(Some(EvalValue::I64(112)))
    ));
    assert!(matches!(
        before_0.termination,
        EvalTermination::Returned(Some(EvalValue::I64(122)))
    ));

    let blocks_before = proc.live_block_count();
    assert!(hoist_loop_invariant_values(&mut proc).unwrap());
    // Dedicated pre-header was inserted for the 2-entry loop.
    assert_eq!(proc.live_block_count(), blocks_before + 1);
    let pre_header = proc.owner_of(inv2).expect("hoisted inv2");
    assert_ne!(pre_header, body);
    assert_ne!(pre_header, header);
    assert_eq!(proc.owner_of(inv1), Some(pre_header));
    assert_eq!(proc.owner_of(c3), Some(pre_header));
    // Loop-variant values stay in `body`.
    assert_eq!(proc.owner_of(next_acc), Some(body));

    validate_procedure(&proc).unwrap();
    let after_1 = eval_procedure(&proc, &[1, 4, 5, 6], 2_000).unwrap();
    let after_0 = eval_procedure(&proc, &[0, 4, 5, 6], 2_000).unwrap();
    assert!(before_1.semantically_eq(&after_1));
    assert!(before_0.semantically_eq(&after_0));
}

#[test]
fn licm_hoists_disjoint_and_immutable_loads_but_blocks_aliased_loads() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_sum = proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let z32 = proc.add_const32(Origin::NONE, 0);
    let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_s0 = proc.add_upsilon(Origin::NONE, z32, Some(phi_sum)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [ptr, n, zero, one, z32, up_i0, up_s0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    // Header loads 3 fields:
    // - l_disjoint from range [0, 4) (disjoint from body's store to [8, 12)) -> HOISTED!
    // - l_aliased from range [8, 12) (overlaps body's store to [8, 12)) -> MUST NOT HOIST!
    // - l_immutable from range [8, 12) with Immutable -> HOISTED!
    let r_disjoint = HeapRange::new(0, 4);
    let r_aliased = HeapRange::new(8, 12);
    let l_disjoint = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, r_disjoint),
        )
        .unwrap();
    let l_aliased = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 8, r_aliased),
        )
        .unwrap();
    let l_immutable = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 4, r_aliased).with_mutability(Mutability::Immutable),
        )
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, phi_sum, l_disjoint, l_aliased, l_immutable, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    // Body updates [8, 12) and accumulates all three loads.
    let c1_32 = proc.add_const32(Origin::NONE, 1);
    let bumped = proc.add_add(Origin::NONE, l_aliased, c1_32).unwrap();
    let st = proc
        .add_store(
            Origin::NONE,
            bumped,
            ptr,
            MemoryMeta::store(Type::Int32, 8, r_aliased),
        )
        .unwrap();
    let s1 = proc.add_add(Origin::NONE, phi_sum, l_disjoint).unwrap();
    let s2 = proc.add_add(Origin::NONE, s1, l_aliased).unwrap();
    let s3 = proc.add_add(Origin::NONE, s2, l_immutable).unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_s1 = proc.add_upsilon(Origin::NONE, s3, Some(phi_sum)).unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [c1_32, bumped, st, s1, s2, s3, next_i, up_i1, up_s1, jb] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi_sum)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mut mem = vec![0u8; 16];
    mem[0..4].copy_from_slice(&10i32.to_le_bytes());
    mem[4..8].copy_from_slice(&100i32.to_le_bytes());
    mem[8..12].copy_from_slice(&1i32.to_le_bytes());

    let before = eval_procedure_with_memory(&proc, &[0, 4], &mem, 2_000).unwrap();

    assert!(hoist_loop_invariant_values(&mut proc).unwrap());
    assert_eq!(
        proc.owner_of(l_disjoint),
        Some(entry),
        "disjoint load hoisted"
    );
    assert_eq!(
        proc.owner_of(l_immutable),
        Some(entry),
        "immutable load hoisted"
    );
    assert_eq!(
        proc.owner_of(l_aliased),
        Some(header),
        "aliased load must NOT hoist"
    );

    validate_procedure(&proc).unwrap();
    let after = eval_procedure_with_memory(&proc, &[0, 4], &mem, 2_000).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn licm_respects_control_dependence_guards_and_trap_barriers() {
    // Case 1: Div inside a conditional branch inside a loop must NOT hoist
    // (otherwise divisor == 0 would trap even when branch isn't taken).
    let mut div_proc = Procedure::new();
    let entry = div_proc.append_block();
    let header = div_proc.append_block();
    let do_div = div_proc.append_block();
    let skip_div = div_proc.append_block();
    let exit = div_proc.append_block();

    let d64 = div_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let d = div_proc.add_trunc(Origin::NONE, d64).unwrap();
    let c10 = div_proc.add_const32(Origin::NONE, 10);
    let z = div_proc.add_const32(Origin::NONE, 0);
    let one = div_proc.add_const32(Origin::NONE, 1);
    let phi_i = div_proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let phi_acc = div_proc.add_phi(Origin::NONE, Type::Int32).unwrap();
    let up_i0 = div_proc.add_upsilon(Origin::NONE, z, Some(phi_i)).unwrap();
    let up_a0 = div_proc
        .add_upsilon(Origin::NONE, z, Some(phi_acc))
        .unwrap();
    let je = div_proc.add_jump(Origin::NONE);
    for v in [d64, d, c10, z, one, up_i0, up_a0, je] {
        div_proc.append_to_block(entry, v).unwrap();
    }
    div_proc.set_jump(entry, header).unwrap();

    let br_h = div_proc.add_branch(Origin::NONE, d).unwrap();
    for v in [phi_i, phi_acc, br_h] {
        div_proc.append_to_block(header, v).unwrap();
    }
    div_proc.set_branch(header, do_div, skip_div).unwrap();

    let q = div_proc
        .add_binary(Opcode::Div, false, Origin::NONE, c10, d)
        .unwrap();
    let na = div_proc.add_add(Origin::NONE, phi_acc, q).unwrap();
    let ni = div_proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = div_proc.add_upsilon(Origin::NONE, ni, Some(phi_i)).unwrap();
    let up_a1 = div_proc
        .add_upsilon(Origin::NONE, na, Some(phi_acc))
        .unwrap();
    let cmp_more = div_proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, ni, c10)
        .unwrap();
    let br_more = div_proc.add_branch(Origin::NONE, cmp_more).unwrap();
    for v in [q, na, ni, up_i1, up_a1, cmp_more, br_more] {
        div_proc.append_to_block(do_div, v).unwrap();
    }
    div_proc.set_branch(do_div, header, exit).unwrap();

    let j_skip = div_proc.add_jump(Origin::NONE);
    div_proc.append_to_block(skip_div, j_skip).unwrap();
    div_proc.set_jump(skip_div, exit).unwrap();

    let ret = div_proc.add_return(Origin::NONE, Some(phi_acc)).unwrap();
    div_proc.append_to_block(exit, ret).unwrap();

    // With d == 0, the loop takes skip_div and returns 0 without trapping!
    let before_zero = eval_procedure(&div_proc, &[0], 1_000).unwrap();
    assert!(matches!(
        before_zero.termination,
        EvalTermination::Returned(Some(EvalValue::I32(0)))
    ));
    optimize_procedure(&mut div_proc, PipelineConfig::o2()).unwrap();
    assert_eq!(
        div_proc.owner_of(q),
        Some(do_div),
        "control-dependent Div in conditional block must NOT hoist"
    );
    let after_zero = eval_procedure(&div_proc, &[0], 1_000).unwrap();
    assert!(before_zero.semantically_eq(&after_zero));

    // Case 2: Load in header AFTER a Check barrier must NOT hoist ahead of the Check!
    let mut chk_proc = Procedure::new();
    let e = chk_proc.append_block();
    let h = chk_proc.append_block();
    let ex = chk_proc.append_block();

    let ptr = chk_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let fail = chk_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let je2 = chk_proc.add_jump(Origin::NONE);
    for v in [ptr, fail, je2] {
        chk_proc.append_to_block(e, v).unwrap();
    }
    chk_proc.set_jump(e, h).unwrap();

    let chk = chk_proc.add_check(Origin::bytecode(1), fail).unwrap();
    let ld = chk_proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let br2 = chk_proc.add_branch(Origin::NONE, ld).unwrap();
    for v in [chk, ld, br2] {
        chk_proc.append_to_block(h, v).unwrap();
    }
    chk_proc.set_branch(h, h, ex).unwrap();

    let ret2 = chk_proc.add_return(Origin::NONE, Some(ld)).unwrap();
    chk_proc.append_to_block(ex, ret2).unwrap();

    // With empty memory and fail=1, Check side-exits BEFORE Load would OOB-trap!
    let before_chk = eval_procedure_with_memory(&chk_proc, &[0, 1], &[], 100).unwrap();
    assert!(matches!(
        before_chk.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));
    optimize_procedure(&mut chk_proc, PipelineConfig::o2()).unwrap();
    assert_eq!(
        chk_proc.owner_of(ld),
        Some(h),
        "Load after Check trap barrier must NOT hoist"
    );
    let after_chk = eval_procedure_with_memory(&chk_proc, &[0, 1], &[], 100).unwrap();
    assert!(before_chk.semantically_eq(&after_chk));
}

#[test]
fn licm_handles_root_header_loop_and_work_budgets_cleanly() {
    // Root block 0 is itself a loop header (self-loop with no outside predecessor).
    let mut proc = Procedure::new();
    let root = proc.append_block();
    let exit = proc.append_block();

    let x = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let c1 = proc.add_const64(Origin::NONE, 1);
    let sum = proc.add_add(Origin::NONE, x, c1).unwrap();
    let br = proc.add_branch(Origin::NONE, x).unwrap();
    for v in [x, c1, sum, br] {
        proc.append_to_block(root, v).unwrap();
    }
    proc.set_branch(root, root, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    // Tiny budget triggers explicit BudgetExceeded error.
    assert!(matches!(
        hoist_loop_invariant_values_with_budget(&mut proc, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded { .. })
    ));

    assert!(!ensure_loop_pre_headers(&mut proc).unwrap());
    assert!(!hoist_loop_invariant_values(&mut proc).unwrap());
    LoweringPlan::build(&mut proc).unwrap();
}
