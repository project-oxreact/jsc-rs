// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for dominator-based pure and alias-aware memory CSE,
// store-to-load forwarding, join/loop write invalidation, and effect preservation.

use jsc_rs::b3::{
    EvalTermination, EvalValue, HeapRange, LoweringPlan, MemoryMeta, Mutability, Opcode, Origin,
    PatchpointMeta, PipelineConfig, Procedure, Reg, Type, ValueError, WorkBudget,
    eliminate_common_subexpressions, eliminate_common_subexpressions_with_budget,
    eliminate_dead_code, eval_procedure, eval_procedure_with_memory, optimize_procedure,
    validate_procedure,
};

#[test]
fn pure_dominator_cse_deduplicates_across_dominator_tree_and_preserves_siblings() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();

    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let sum_dom = proc.add_add(Origin::NONE, a, b).unwrap();
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [a, b, cond, sum_dom, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    // Left computes commutative `b + a` (dominated by `a + b`) and sibling-only `a * b`.
    let sum_l = proc.add_add(Origin::NONE, b, a).unwrap();
    let mul_l = proc.add_mul(Origin::NONE, a, b).unwrap();
    let res_l = proc.add_add(Origin::NONE, sum_l, mul_l).unwrap();
    let phi = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let up_l = proc.add_upsilon(Origin::NONE, res_l, Some(phi)).unwrap();
    let j_l = proc.add_jump(Origin::NONE);
    for v in [sum_l, mul_l, res_l, up_l, j_l] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, join).unwrap();

    // Right also computes `b + a` and `a * b`; `a * b` MUST NOT reuse `mul_l` (sibling!).
    let sum_r = proc.add_add(Origin::NONE, b, a).unwrap();
    let mul_r = proc.add_mul(Origin::NONE, a, b).unwrap();
    let res_r = proc.add_sub(Origin::NONE, sum_r, mul_r).unwrap();
    let up_r = proc.add_upsilon(Origin::NONE, res_r, Some(phi)).unwrap();
    let j_r = proc.add_jump(Origin::NONE);
    for v in [sum_r, mul_r, res_r, up_r, j_r] {
        proc.append_to_block(right, v).unwrap();
    }
    proc.set_jump(right, join).unwrap();

    // Join recomputes `a + b` again -> dominated by `sum_dom`.
    let sum_j = proc.add_add(Origin::NONE, a, b).unwrap();
    let final_sum = proc.add_add(Origin::NONE, phi, sum_j).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_sum)).unwrap();
    for v in [phi, sum_j, final_sum, ret] {
        proc.append_to_block(join, v).unwrap();
    }

    let before_t = eval_procedure(&proc, &[7, 5, 1], 200).unwrap();
    let before_f = eval_procedure(&proc, &[7, 5, 0], 200).unwrap();

    assert!(eliminate_common_subexpressions(&mut proc).unwrap());
    assert_eq!(proc.value(sum_l).opcode(), Opcode::Identity);
    assert_eq!(proc.value(sum_r).opcode(), Opcode::Identity);
    assert_eq!(proc.value(sum_j).opcode(), Opcode::Identity);
    // Sibling Mul nodes must remain distinct.
    assert_eq!(proc.value(mul_l).opcode(), Opcode::Mul);
    assert_eq!(proc.value(mul_r).opcode(), Opcode::Mul);

    validate_procedure(&proc).unwrap();
    let after_t = eval_procedure(&proc, &[7, 5, 1], 200).unwrap();
    let after_f = eval_procedure(&proc, &[7, 5, 0], 200).unwrap();
    assert!(before_t.semantically_eq(&after_t));
    assert!(before_f.semantically_eq(&after_f));
}

#[test]
fn memory_cse_reuses_disjoint_loads_forwards_stores_and_clobbers_overlaps() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let new_val = proc.add_const32(Origin::NONE, 777);
    let other_val = proc.add_const32(Origin::NONE, 999);

    let r0 = HeapRange::new(0, 4);
    let r1 = HeapRange::new(4, 8);
    let r_both = HeapRange::new(0, 8);

    // Load r0, store to disjoint r1, load r0 again -> second load CSE'd!
    let l1 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let s_disjoint = proc
        .add_store(
            Origin::NONE,
            other_val,
            ptr,
            MemoryMeta::store(Type::Int32, 4, r1),
        )
        .unwrap();
    let l2 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();

    // Store-to-load forwarding: store `new_val` to r0, load r0 -> forwarded to `new_val`!
    let s_r0 = proc
        .add_store(
            Origin::NONE,
            new_val,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r0),
        )
        .unwrap();
    let l3 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();

    // Overlapping write via r_both invalidates r0, so l4 MUST NOT be eliminated!
    let s_ov = proc
        .add_store(
            Origin::NONE,
            other_val,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r_both),
        )
        .unwrap();
    let l4 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();

    let sum1 = proc.add_add(Origin::NONE, l1, l2).unwrap();
    let sum2 = proc.add_add(Origin::NONE, sum1, l3).unwrap();
    let sum3 = proc.add_add(Origin::NONE, sum2, l4).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum3)).unwrap();

    for v in [
        ptr, new_val, other_val, l1, s_disjoint, l2, s_r0, l3, s_ov, l4, sum1, sum2, sum3, ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }

    let mut init_mem = vec![0u8; 8];
    init_mem[0..4].copy_from_slice(&10i32.to_le_bytes());

    let before = eval_procedure_with_memory(&proc, &[0], &init_mem, 200).unwrap();
    // l1=10, l2=10, l3=777, l4=999 -> total 1796
    assert!(matches!(
        before.termination,
        EvalTermination::Returned(Some(EvalValue::I32(1796)))
    ));

    assert!(eliminate_common_subexpressions(&mut proc).unwrap());
    assert_eq!(proc.value(l2).opcode(), Opcode::Identity);
    assert_eq!(proc.value(l3).opcode(), Opcode::Identity);
    // l4 reads right after s_ov (same key (ptr, 0, Int32)) -> forwarded to `other_val` (999)!
    assert_eq!(proc.value(l4).opcode(), Opcode::Identity);

    eliminate_dead_code(&mut proc).unwrap();
    validate_procedure(&proc).unwrap();

    let after = eval_procedure_with_memory(&proc, &[0], &init_mem, 200).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn fence_and_patchpoint_clobber_mutable_loads_while_immutable_loads_survive() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let r0 = HeapRange::new(0, 4);
    let r_imm = HeapRange::new(4, 8);

    let l_mut1 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let l_imm1 = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 4, r_imm).with_mutability(Mutability::Immutable),
        )
        .unwrap();
    let fence = proc
        .add_fence(Origin::NONE, HeapRange::TOP, HeapRange::TOP)
        .unwrap();
    let l_mut2 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let pp = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Void,
            vec![l_mut2],
            PatchpointMeta::call(1),
        )
        .unwrap();
    let l_mut3 = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let l_imm2 = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 4, r_imm).with_mutability(Mutability::Immutable),
        )
        .unwrap();

    let a = proc.add_add(Origin::NONE, l_mut1, l_mut3).unwrap();
    let b = proc.add_add(Origin::NONE, l_imm1, l_imm2).unwrap();
    let total = proc.add_add(Origin::NONE, a, b).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(total)).unwrap();

    for v in [
        ptr, l_mut1, l_imm1, fence, l_mut2, pp, l_mut3, l_imm2, a, b, total, ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }

    let mut init_mem = vec![0u8; 8];
    init_mem[0..4].copy_from_slice(&5i32.to_le_bytes());
    init_mem[4..8].copy_from_slice(&11i32.to_le_bytes());
    let before = eval_procedure_with_memory(&proc, &[0], &init_mem, 200).unwrap();

    assert!(eliminate_common_subexpressions(&mut proc).unwrap());
    // Mutable loads across Fence and call Patchpoint MUST stay live.
    assert_eq!(proc.value(l_mut2).opcode(), Opcode::Load);
    assert_eq!(proc.value(l_mut3).opcode(), Opcode::Load);
    // Immutable load survives Fence and Patchpoint!
    assert_eq!(proc.value(l_imm2).opcode(), Opcode::Identity);

    let after = eval_procedure_with_memory(&proc, &[0], &init_mem, 200).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn diamond_join_and_loop_header_writes_invalidate_dominating_loads() {
    // 1. Diamond: entry loads *p, left arm writes *p = 99, right arm leaves *p alone,
    // join loads *p. CSE must NOT forward entry's load into join!
    let mut diamond = Procedure::new();
    let entry = diamond.append_block();
    let left = diamond.append_block();
    let right = diamond.append_block();
    let join = diamond.append_block();

    let ptr = diamond.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = diamond.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let r0 = HeapRange::new(0, 4);
    let l_entry = diamond
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let br = diamond.add_branch(Origin::NONE, cond).unwrap();
    for v in [ptr, cond, l_entry, br] {
        diamond.append_to_block(entry, v).unwrap();
    }
    diamond.set_branch(entry, left, right).unwrap();

    let c99 = diamond.add_const32(Origin::NONE, 99);
    let s_left = diamond
        .add_store(
            Origin::NONE,
            c99,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r0),
        )
        .unwrap();
    let j_l = diamond.add_jump(Origin::NONE);
    for v in [c99, s_left, j_l] {
        diamond.append_to_block(left, v).unwrap();
    }
    diamond.set_jump(left, join).unwrap();

    let j_r = diamond.add_jump(Origin::NONE);
    diamond.append_to_block(right, j_r).unwrap();
    diamond.set_jump(right, join).unwrap();

    let l_join = diamond
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let sum = diamond.add_add(Origin::NONE, l_entry, l_join).unwrap();
    let ret = diamond.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [l_join, sum, ret] {
        diamond.append_to_block(join, v).unwrap();
    }

    let mut mem = vec![0u8; 8];
    mem[0..4].copy_from_slice(&10i32.to_le_bytes());
    let d_before_t = eval_procedure_with_memory(&diamond, &[0, 1], &mem, 200).unwrap();
    let d_before_f = eval_procedure_with_memory(&diamond, &[0, 0], &mem, 200).unwrap();
    assert!(matches!(
        d_before_t.termination,
        EvalTermination::Returned(Some(EvalValue::I32(109)))
    ));
    assert!(matches!(
        d_before_f.termination,
        EvalTermination::Returned(Some(EvalValue::I32(20)))
    ));

    optimize_procedure(&mut diamond, PipelineConfig::o2()).unwrap();
    let d_after_t = eval_procedure_with_memory(&diamond, &[0, 1], &mem, 200).unwrap();
    let d_after_f = eval_procedure_with_memory(&diamond, &[0, 0], &mem, 200).unwrap();
    assert!(d_before_t.semantically_eq(&d_after_t));
    assert!(d_before_f.semantically_eq(&d_after_f));

    // 2. Loop: entry stores *p = 0; header loads *p and loops while *p < n;
    // body increments *p and jumps back to header. CSE must NOT forward 0 into header!
    let mut lp = Procedure::new();
    let e = lp.append_block();
    let h = lp.append_block();
    let b = lp.append_block();
    let x = lp.append_block();

    let p = lp.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n64 = lp.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = lp.add_trunc(Origin::NONE, n64).unwrap();
    let z = lp.add_const32(Origin::NONE, 0);
    let one = lp.add_const32(Origin::NONE, 1);
    let s_init = lp
        .add_store(Origin::NONE, z, p, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let je = lp.add_jump(Origin::NONE);
    for v in [p, n64, n, z, one, s_init, je] {
        lp.append_to_block(e, v).unwrap();
    }
    lp.set_jump(e, h).unwrap();

    let cur = lp
        .add_load(Origin::NONE, p, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let cmp = lp
        .add_binary(Opcode::LessThan, false, Origin::NONE, cur, n)
        .unwrap();
    let br_h = lp.add_branch(Origin::NONE, cmp).unwrap();
    for v in [cur, cmp, br_h] {
        lp.append_to_block(h, v).unwrap();
    }
    lp.set_branch(h, b, x).unwrap();

    let next = lp.add_add(Origin::NONE, cur, one).unwrap();
    let s_next = lp
        .add_store(Origin::NONE, next, p, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let jb = lp.add_jump(Origin::NONE);
    for v in [next, s_next, jb] {
        lp.append_to_block(b, v).unwrap();
    }
    lp.set_jump(b, h).unwrap();

    let ret_x = lp.add_return(Origin::NONE, Some(cur)).unwrap();
    lp.append_to_block(x, ret_x).unwrap();

    let l_before = eval_procedure_with_memory(&lp, &[0, 6], &[0u8; 8], 2_000).unwrap();
    assert!(matches!(
        l_before.termination,
        EvalTermination::Returned(Some(EvalValue::I32(6)))
    ));

    optimize_procedure(&mut lp, PipelineConfig::o2()).unwrap();
    LoweringPlan::build(&mut lp).unwrap();
    let l_after = eval_procedure_with_memory(&lp, &[0, 6], &[0u8; 8], 2_000).unwrap();
    assert!(l_before.semantically_eq(&l_after));
}

#[test]
fn cse_preserves_checks_patchpoints_opaque_trapping_loads_and_respects_budget() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let x = proc.add_trunc(Origin::NONE, ptr).unwrap();
    let c1 = proc.add_const32(Origin::NONE, 1);

    let chk1 = proc.add_check_add(Origin::bytecode(10), x, c1).unwrap();
    let chk2 = proc.add_check_add(Origin::bytecode(11), x, c1).unwrap();
    let opq1 = proc.add_opaque(Origin::NONE, x).unwrap();
    let opq2 = proc.add_opaque(Origin::NONE, x).unwrap();
    let pp1 = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int32,
            vec![chk1],
            PatchpointMeta::call(5),
        )
        .unwrap();
    let pp2 = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int32,
            vec![chk2],
            PatchpointMeta::call(5),
        )
        .unwrap();
    let tl1 = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)).with_traps(true),
        )
        .unwrap();
    let tl2 = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)).with_traps(true),
        )
        .unwrap();
    let s1 = proc.add_add(Origin::NONE, opq1, opq2).unwrap();
    let s2 = proc.add_add(Origin::NONE, pp1, pp2).unwrap();
    let s3 = proc.add_add(Origin::NONE, tl1, tl2).unwrap();
    let s4 = proc.add_add(Origin::NONE, s1, s2).unwrap();
    let total = proc.add_add(Origin::NONE, s4, s3).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(total)).unwrap();

    for v in [
        ptr, x, c1, chk1, chk2, opq1, opq2, pp1, pp2, tl1, tl2, s1, s2, s3, s4, total, ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }

    // Tiny budget triggers explicit BudgetExceeded error.
    assert!(matches!(
        eliminate_common_subexpressions_with_budget(&mut proc, WorkBudget::new(2)),
        Err(ValueError::BudgetExceeded {
            pass: "eliminate_common_subexpressions",
            ..
        })
    ));

    let before = eval_procedure_with_memory(&proc, &[0], &[3, 0, 0, 0], 500).unwrap();
    assert!(!eliminate_common_subexpressions(&mut proc).unwrap());
    assert_eq!(proc.value(chk1).opcode(), Opcode::CheckAdd);
    assert_eq!(proc.value(chk2).opcode(), Opcode::CheckAdd);
    assert_eq!(proc.value(opq1).opcode(), Opcode::Opaque);
    assert_eq!(proc.value(opq2).opcode(), Opcode::Opaque);
    assert_eq!(proc.value(pp1).opcode(), Opcode::Patchpoint);
    assert_eq!(proc.value(pp2).opcode(), Opcode::Patchpoint);
    assert_eq!(proc.value(tl1).opcode(), Opcode::Load);
    assert_eq!(proc.value(tl2).opcode(), Opcode::Load);

    let after = eval_procedure_with_memory(&proc, &[0], &[3, 0, 0, 0], 500).unwrap();
    assert!(before.semantically_eq(&after));
}
