// SPDX-License-Identifier: BSD-3-Clause
// Original Rust end-to-end tests driving B3 memory optimizations (address
// offset folding, mixed-width local/global load forwarding, dead/redundant
// store elimination, and post-dominator/trap-barrier-aware LICM with lazy
// guarded pre-headers) into the allocated Air pipeline, verifying pre/post
// instruction, spill, load, and store reductions, origin/safepoint
// preservation, incorrect-path prevention, and differential evaluation.

use jsc_rs::b3::{
    EvalTermination, EvalValue, HeapRange, MemoryMeta, Mutability, Opcode, Origin, PatchpointMeta,
    PipelineConfig, Procedure, Reg, TrapKind, Type, WorkBudget, eval_air_selection_with_memory,
    eval_procedure_with_memory, hoist_loop_invariant_values, optimize_procedure, select_b3_to_air,
    validate_procedure,
};

const X64_GP: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const X64_FP: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
// Tight GP palette to expose real register-pressure & spill reductions while
// keeping enough registers for spill-rewrite scratches on the unoptimized IR.
const TIGHT_GP: [u32; 8] = [0, 1, 2, 3, 6, 7, 8, 9];

#[test]
fn b3_mem_pipeline_optimizes_guarded_array_loop_with_allocated_air_and_spill_reductions() {
    // Guarded array loop:
    //   if (guard != 0) {
    //     for (i = 0; i < n; ++i) {
    //       // Invariant header loads at [0..8) and [8..16) (disjoint from writes!)
    //       // Repeated array element access at base + 16 + (i << 3)
    //       // Overwritten scratch store at [16..24) before live store at [16..24)
    //       // CheckAdd safepoint (Origin::bytecode(77))
    //     }
    //   }
    // Note: when guard == 0 and memory is empty (&[]), entry bypasses the loop
    // directly to exit. Lazy split pre-header insertion MUST keep hoisted loads
    // off the bypassed exit path!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let guard = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let three = proc.add_const32(Origin::NONE, 3);
    let off16 = proc.add_const64(Origin::NONE, 16);
    let off8 = proc.add_const64(Origin::NONE, 8);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_ret = proc.add_phi(Origin::NONE, Type::Int64).unwrap();

    let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_a0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_acc)).unwrap();
    let up_r0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_ret)).unwrap();
    let br_guard = proc.add_branch(Origin::NONE, guard).unwrap();

    for v in [
        base, guard, n, zero, one, three, off16, off8, up_i0, up_a0, up_r0, br_guard,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, header, exit).unwrap();

    // Header: loads two invariant header words [0..8) and [8..16) with non-zero
    // address arithmetic that folds into offsets; checks i < n.
    let hdr_r0 = HeapRange::new(0, 8);
    let hdr_r1 = HeapRange::new(8, 16);
    let elem_r = HeapRange::new(16, 64);

    let ptr_hdr1 = proc.add_add(Origin::NONE, base, off8).unwrap();
    let inv_scale = proc
        .add_load(Origin::NONE, base, MemoryMeta::load(Type::Int64, 0, hdr_r0))
        .unwrap();
    let inv_bias = proc
        .add_load(
            Origin::NONE,
            ptr_hdr1,
            MemoryMeta::load(Type::Int64, 0, hdr_r1),
        )
        .unwrap();
    let up_r_h = proc
        .add_upsilon(Origin::NONE, phi_acc, Some(phi_ret))
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
        .unwrap();
    let br_h = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [
        phi_i, phi_acc, ptr_hdr1, inv_scale, inv_bias, up_r_h, cmp, br_h,
    ] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    // Body:
    // - Redundant reload of inv_scale and inv_bias
    // - Array element access at base + 16 + (i << 3):
    //   Load elem -> compute new_val -> dead scratch store -> live store -> reload elem (forwarded!)
    // - CheckAdd safepoint (Origin::bytecode(77))
    let inv_scale_dup = proc
        .add_load(Origin::NONE, base, MemoryMeta::load(Type::Int64, 0, hdr_r0))
        .unwrap();
    let inv_bias_dup = proc
        .add_load(Origin::NONE, base, MemoryMeta::load(Type::Int64, 8, hdr_r1))
        .unwrap();
    let byte_off = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, phi_i, three)
        .unwrap();
    let arr_base = proc.add_add(Origin::NONE, base, off16).unwrap();
    let elem_ptr = proc.add_add(Origin::NONE, arr_base, byte_off).unwrap();
    let elem_val = proc
        .add_load(
            Origin::NONE,
            elem_ptr,
            MemoryMeta::load(Type::Int64, 0, elem_r),
        )
        .unwrap();
    let elem_val_dup = proc
        .add_load(
            Origin::NONE,
            elem_ptr,
            MemoryMeta::load(Type::Int64, 0, elem_r),
        )
        .unwrap();
    let prod = proc.add_mul(Origin::NONE, elem_val, inv_scale_dup).unwrap();
    let updated = proc.add_add(Origin::NONE, prod, inv_bias_dup).unwrap();
    // Dead store immediately overwritten by live store at same element address
    let dead_st = proc
        .add_store(
            Origin::NONE,
            elem_val_dup,
            elem_ptr,
            MemoryMeta::store(Type::Int64, 0, elem_r),
        )
        .unwrap();
    let live_st = proc
        .add_store(
            Origin::NONE,
            updated,
            elem_ptr,
            MemoryMeta::store(Type::Int64, 0, elem_r),
        )
        .unwrap();
    // Reload immediately after live_st -> forwarded directly from `updated`!
    let reloaded = proc
        .add_load(
            Origin::NONE,
            elem_ptr,
            MemoryMeta::load(Type::Int64, 0, elem_r),
        )
        .unwrap();
    let chk_acc = proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(77), phi_acc, reloaded)
        .unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_a1 = proc
        .add_upsilon(Origin::NONE, chk_acc, Some(phi_acc))
        .unwrap();
    let jb = proc.add_jump(Origin::NONE);

    for v in [
        inv_scale_dup,
        inv_bias_dup,
        byte_off,
        arr_base,
        elem_ptr,
        elem_val,
        elem_val_dup,
        prod,
        updated,
        dead_st,
        live_st,
        reloaded,
        chk_acc,
        next_i,
        up_i1,
        up_a1,
        jb,
    ] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi_ret)).unwrap();
    proc.append_to_block(exit, phi_ret).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mut mem = vec![0u8; 64];
    mem[0..8].copy_from_slice(&3i64.to_le_bytes()); // inv_scale = 3
    mem[8..16].copy_from_slice(&5i64.to_le_bytes()); // inv_bias = 5
    mem[16..24].copy_from_slice(&10i64.to_le_bytes());
    mem[24..32].copy_from_slice(&20i64.to_le_bytes());
    mem[32..40].copy_from_slice(&30i64.to_le_bytes());
    mem[40..48].copy_from_slice(&40i64.to_le_bytes());

    let mut ovf_mem = mem.clone();
    ovf_mem[16..24].copy_from_slice(&(i64::MAX / 3).to_le_bytes());
    ovf_mem[24..32].copy_from_slice(&(i64::MAX / 3).to_le_bytes());

    let raw_bypass = eval_procedure_with_memory(&proc, &[0, 0, 4], &[], 2_000).unwrap();
    assert!(matches!(
        raw_bypass.termination,
        EvalTermination::Returned(Some(EvalValue::I64(0)))
    ));
    let raw_run = eval_procedure_with_memory(&proc, &[0, 1, 4], &mem, 5_000).unwrap();
    // (10*3+5) + (20*3+5) + (30*3+5) + (40*3+5) = 35 + 65 + 95 + 125 = 320
    assert!(matches!(
        raw_run.termination,
        EvalTermination::Returned(Some(EvalValue::I64(320)))
    ));
    let raw_ovf = eval_procedure_with_memory(&proc, &[0, 1, 2], &ovf_mem, 5_000).unwrap();
    assert!(matches!(
        raw_ovf.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckAddOverflow,
            value,
            ..
        } if value == chk_acc
    ));

    // Pre-optimization allocated Air baseline (both full x64 and tight palette).
    let pre_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let pre_full = pre_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let pre_tight = pre_sel.compile_allocated(&TIGHT_GP, &X64_FP).unwrap();

    // Run full O2 optimization pipeline.
    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    validate_procedure(&proc).unwrap();

    // Both invariant header loads MUST be hoisted out of `header` into a
    // lazily split pre-header (NOT into `entry`, so guard==0 never loads them!).
    let scale_owner = proc.owner_of(inv_scale).expect("inv_scale live");
    let bias_owner = proc.owner_of(inv_bias).expect("inv_bias live");
    assert_ne!(scale_owner, header, "inv_scale hoisted out of loop header");
    assert_ne!(
        scale_owner, entry,
        "inv_scale must stay on guarded pre-header, not entry"
    );
    assert_eq!(scale_owner, bias_owner);

    let post_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let post_full = post_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let post_tight = post_sel.compile_allocated(&TIGHT_GP, &X64_FP).unwrap();

    // Verify strict pre -> post reductions in Air loads, stores, compacted insts, and spills!
    assert_eq!(pre_full.metrics.air_loads, 7);
    assert_eq!(post_full.metrics.air_loads, 3);
    assert_eq!(pre_full.metrics.air_stores, 2);
    assert_eq!(post_full.metrics.air_stores, 1);
    assert!(
        post_full.metrics.compacted_insts < pre_full.metrics.compacted_insts,
        "expected compacted_insts reduction: pre={} post={}",
        pre_full.metrics.compacted_insts,
        post_full.metrics.compacted_insts
    );
    assert!(
        post_tight.metrics.gp_spills < pre_tight.metrics.gp_spills
            && post_tight.metrics.spill_fill_transfers < pre_tight.metrics.spill_fill_transfers,
        "expected tight-palette spill reduction: pre=({}, {}) post=({}, {})",
        pre_tight.metrics.gp_spills,
        pre_tight.metrics.spill_fill_transfers,
        post_tight.metrics.gp_spills,
        post_tight.metrics.spill_fill_transfers
    );

    // Safepoint origin preserved across optimization & allocation.
    assert_eq!(post_full.stackmaps.len(), 1);
    assert_eq!(post_full.stackmaps[0].origin, Origin::bytecode(77));

    // Differential verification on bypass (empty memory!), normal run, and overflow side-exit.
    for (args, init_mem, expected, label) in [
        ([0i64, 0, 4], &[][..], &raw_bypass, "guard==0 empty memory"),
        ([0i64, 1, 4], &mem[..], &raw_run, "guard==1 array loop"),
        ([0i64, 1, 2], &ovf_mem[..], &raw_ovf, "CheckAdd overflow"),
    ] {
        let opt = eval_procedure_with_memory(&proc, &args, init_mem, 5_000).unwrap();
        let air = eval_air_selection_with_memory(&post_sel, &args, init_mem, 5_000).unwrap();
        assert!(expected.semantically_eq(&opt), "B3 mismatch for {label}");
        assert!(expected.semantically_eq(&air), "Air mismatch for {label}");
    }
}

#[test]
fn b3_licm_hoists_post_dominating_in_loop_diamond_and_trapping_load_while_blocking_incorrect_paths()
{
    // Sub-test A: In-loop diamond `header -> (arm_a | arm_b) -> latch -> (header | exit)`.
    // - `arm_a` writes disjoint range [16..24) and has a non-post-dominating load from [8..16).
    // - `latch` post-dominates `header` in the loop and has an invariant load from [0..8).
    // Expected: `latch`'s load HOISTS to `entry`, while `arm_a`'s load STAYS in `arm_a`!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let arm_a = proc.append_block();
    let arm_b = proc.append_block();
    let latch = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let flag = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_arm = proc.add_phi(Origin::NONE, Type::Int64).unwrap();

    let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_a0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_acc)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [base, flag, n, zero, one, up_i0, up_a0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let br_h = proc.add_branch(Origin::NONE, flag).unwrap();
    for v in [phi_i, phi_acc, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, arm_a, arm_b).unwrap();

    let ld_arm_a = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let st_disjoint = proc
        .add_store(
            Origin::NONE,
            phi_i,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let up_arm_a = proc
        .add_upsilon(Origin::NONE, ld_arm_a, Some(phi_arm))
        .unwrap();
    let ja = proc.add_jump(Origin::NONE);
    for v in [ld_arm_a, st_disjoint, up_arm_a, ja] {
        proc.append_to_block(arm_a, v).unwrap();
    }
    proc.set_jump(arm_a, latch).unwrap();

    let up_arm_b = proc.add_upsilon(Origin::NONE, one, Some(phi_arm)).unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [up_arm_b, jb] {
        proc.append_to_block(arm_b, v).unwrap();
    }
    proc.set_jump(arm_b, latch).unwrap();

    let ld_latch = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let step = proc.add_add(Origin::NONE, phi_arm, ld_latch).unwrap();
    let next_acc = proc.add_add(Origin::NONE, phi_acc, step).unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_a1 = proc
        .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, next_i, n)
        .unwrap();
    let br_l = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [
        phi_arm, ld_latch, step, next_acc, next_i, up_i1, up_a1, cmp, br_l,
    ] {
        proc.append_to_block(latch, v).unwrap();
    }
    proc.set_branch(latch, header, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(next_acc)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mut mem = vec![0u8; 24];
    mem[0..8].copy_from_slice(&10i64.to_le_bytes());
    mem[8..16].copy_from_slice(&7i64.to_le_bytes());
    // When flag == 0, arm_a is never entered so an 8-byte buffer suffices!
    let small_mem = mem[0..8].to_vec();

    let raw_b = eval_procedure_with_memory(&proc, &[0, 0, 3], &small_mem, 2_000).unwrap();
    let raw_a = eval_procedure_with_memory(&proc, &[0, 1, 3], &mem, 2_000).unwrap();

    assert!(hoist_loop_invariant_values(&mut proc).unwrap());
    validate_procedure(&proc).unwrap();
    assert_eq!(
        proc.owner_of(ld_latch),
        Some(entry),
        "post-dominating latch load MUST hoist to entry"
    );
    assert_eq!(
        proc.owner_of(ld_arm_a),
        Some(arm_a),
        "non-post-dominating arm_a load MUST NOT hoist"
    );

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    assert!(raw_b.semantically_eq(
        &eval_air_selection_with_memory(&sel, &[0, 0, 3], &small_mem, 2_000).unwrap()
    ));
    assert!(
        raw_a.semantically_eq(
            &eval_air_selection_with_memory(&sel, &[0, 1, 3], &mem, 2_000).unwrap()
        )
    );

    // Sub-test B: Trapping Immutable load in header hoists across body store,
    // while a trapping load in latch after an arm Check trap barrier MUST NOT hoist.
    let mut trap_proc = Procedure::new();
    let te = trap_proc.append_block();
    let th = trap_proc.append_block();
    let tb = trap_proc.append_block();
    let tl = trap_proc.append_block();
    let tx = trap_proc.append_block();

    let tbase = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let tfail = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let tn = trap_proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let tz = trap_proc.add_const64(Origin::NONE, 0);
    let t1 = trap_proc.add_const64(Origin::NONE, 1);
    let tphi_i = trap_proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let tup_i0 = trap_proc
        .add_upsilon(Origin::NONE, tz, Some(tphi_i))
        .unwrap();
    let tje = trap_proc.add_jump(Origin::NONE);
    for v in [tbase, tfail, tn, tz, t1, tup_i0, tje] {
        trap_proc.append_to_block(te, v).unwrap();
    }
    trap_proc.set_jump(te, th).unwrap();

    // Unblocked trapping Immutable load at start of header -> HOISTS!
    let mut trap_imm = MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8))
        .with_mutability(Mutability::Immutable);
    trap_imm.traps = true;
    let ld_trap_ok = trap_proc.add_load(Origin::NONE, tbase, trap_imm).unwrap();
    let tjh = trap_proc.add_jump(Origin::NONE);
    for v in [tphi_i, ld_trap_ok, tjh] {
        trap_proc.append_to_block(th, v).unwrap();
    }
    trap_proc.set_jump(th, tb).unwrap();

    // Body has Check trap barrier + store
    let tchk = trap_proc.add_check(Origin::bytecode(88), tfail).unwrap();
    let tst = trap_proc
        .add_store(
            Origin::NONE,
            tphi_i,
            tbase,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let tjb = trap_proc.add_jump(Origin::NONE);
    for v in [tchk, tst, tjb] {
        trap_proc.append_to_block(tb, v).unwrap();
    }
    trap_proc.set_jump(tb, tl).unwrap();

    // Latch has trapping Immutable load AFTER tb's Check -> MUST NOT hoist!
    let mut trap_blocked = MemoryMeta::load(Type::Int64, 8, HeapRange::new(8, 16))
        .with_mutability(Mutability::Immutable);
    trap_blocked.traps = true;
    let ld_trap_blocked = trap_proc
        .add_load(Origin::NONE, tbase, trap_blocked)
        .unwrap();
    let tsum = trap_proc
        .add_add(Origin::NONE, ld_trap_ok, ld_trap_blocked)
        .unwrap();
    let tnext = trap_proc.add_add(Origin::NONE, tphi_i, t1).unwrap();
    let tup_i1 = trap_proc
        .add_upsilon(Origin::NONE, tnext, Some(tphi_i))
        .unwrap();
    let tcmp = trap_proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, tnext, tn)
        .unwrap();
    let tbr = trap_proc.add_branch(Origin::NONE, tcmp).unwrap();
    for v in [ld_trap_blocked, tsum, tnext, tup_i1, tcmp, tbr] {
        trap_proc.append_to_block(tl, v).unwrap();
    }
    trap_proc.set_branch(tl, th, tx).unwrap();

    let tret = trap_proc.add_return(Origin::NONE, Some(tsum)).unwrap();
    trap_proc.append_to_block(tx, tret).unwrap();

    // With 8-byte memory and tfail=1: ld_trap_ok at [0..8) succeeds, then Check
    // side-exits BEFORE ld_trap_blocked at [8..16) would OOB-trap!
    let raw_tfail = eval_procedure_with_memory(&trap_proc, &[0, 1, 2], &small_mem, 1_000).unwrap();
    assert!(matches!(
        raw_tfail.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            value,
            ..
        } if value == tchk
    ));
    let raw_tok = eval_procedure_with_memory(&trap_proc, &[0, 0, 2], &mem, 1_000).unwrap();

    assert!(hoist_loop_invariant_values(&mut trap_proc).unwrap());
    validate_procedure(&trap_proc).unwrap();
    assert_eq!(
        trap_proc.owner_of(ld_trap_ok),
        Some(te),
        "unblocked trapping Immutable load in header MUST hoist"
    );
    assert_eq!(
        trap_proc.owner_of(ld_trap_blocked),
        Some(tl),
        "trapping load after Check barrier in predecessor block MUST NOT hoist"
    );

    let tsel = select_b3_to_air(&mut trap_proc, WorkBudget::DEFAULT).unwrap();
    assert!(raw_tfail.semantically_eq(
        &eval_air_selection_with_memory(&tsel, &[0, 1, 2], &small_mem, 1_000).unwrap()
    ));
    assert!(
        raw_tok.semantically_eq(
            &eval_air_selection_with_memory(&tsel, &[0, 0, 2], &mem, 1_000).unwrap()
        )
    );

    // Sub-test C: `while (i < n)` body incorrect-path prevention.
    // When n == 0 and memory is empty, invariant load inside `body` MUST NOT hoist.
    let mut while_proc = Procedure::new();
    let we = while_proc.append_block();
    let wh = while_proc.append_block();
    let wb = while_proc.append_block();
    let wx = while_proc.append_block();

    let wbase = while_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let wn = while_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let wz = while_proc.add_const64(Origin::NONE, 0);
    let w1 = while_proc.add_const64(Origin::NONE, 1);
    let wphi_i = while_proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let wphi_a = while_proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let wup_i0 = while_proc
        .add_upsilon(Origin::NONE, wz, Some(wphi_i))
        .unwrap();
    let wup_a0 = while_proc
        .add_upsilon(Origin::NONE, wz, Some(wphi_a))
        .unwrap();
    let wje = while_proc.add_jump(Origin::NONE);
    for v in [wbase, wn, wz, w1, wup_i0, wup_a0, wje] {
        while_proc.append_to_block(we, v).unwrap();
    }
    while_proc.set_jump(we, wh).unwrap();

    let wcmp = while_proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, wphi_i, wn)
        .unwrap();
    let wbr = while_proc.add_branch(Origin::NONE, wcmp).unwrap();
    for v in [wphi_i, wphi_a, wcmp, wbr] {
        while_proc.append_to_block(wh, v).unwrap();
    }
    while_proc.set_branch(wh, wb, wx).unwrap();

    let wld = while_proc
        .add_load(
            Origin::NONE,
            wbase,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let wna = while_proc.add_add(Origin::NONE, wphi_a, wld).unwrap();
    let wni = while_proc.add_add(Origin::NONE, wphi_i, w1).unwrap();
    let wup_i1 = while_proc
        .add_upsilon(Origin::NONE, wni, Some(wphi_i))
        .unwrap();
    let wup_a1 = while_proc
        .add_upsilon(Origin::NONE, wna, Some(wphi_a))
        .unwrap();
    let wjb = while_proc.add_jump(Origin::NONE);
    for v in [wld, wna, wni, wup_i1, wup_a1, wjb] {
        while_proc.append_to_block(wb, v).unwrap();
    }
    while_proc.set_jump(wb, wh).unwrap();

    let wret = while_proc.add_return(Origin::NONE, Some(wphi_a)).unwrap();
    while_proc.append_to_block(wx, wret).unwrap();

    let raw_w0 = eval_procedure_with_memory(&while_proc, &[0, 0], &[], 500).unwrap();
    assert!(matches!(
        raw_w0.termination,
        EvalTermination::Returned(Some(EvalValue::I64(0)))
    ));
    optimize_procedure(&mut while_proc, PipelineConfig::o2()).unwrap();
    assert_eq!(
        while_proc.owner_of(wld),
        Some(wb),
        "load in while-body (does not post-dominate header) MUST NOT hoist"
    );
    let wsel = select_b3_to_air(&mut while_proc, WorkBudget::DEFAULT).unwrap();
    assert!(
        raw_w0.semantically_eq(&eval_air_selection_with_memory(&wsel, &[0, 0], &[], 500).unwrap())
    );
}

#[test]
fn b3_mem_pipeline_combines_mixed_width_diamonds_loop_forwarding_and_dse_end_to_end() {
    // Full pipeline combining:
    // - Address offset folding (`Add(base, 8)`)
    // - Mixed-width diamond forwarding (`Int64` on left, `Double` on right -> `Phi` at join)
    // - Dead store before overwrite + redundant store across branch
    // - Call Patchpoint safepoint (Origin::bytecode(99)) preserving memory state
    // - Loop-carried memory accumulator promoted to Phi in a reducible loop
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();
    let loop_hdr = proc.append_block();
    let loop_body = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let c_zero = proc.add_const64(Origin::NONE, 0);
    let c_one = proc.add_const64(Origin::NONE, 1);
    let c_off8 = proc.add_const64(Origin::NONE, 8);
    let c_dead32 = proc.add_const32(Origin::NONE, 0x1234_5678);
    let c_bits_a = proc.add_const64(Origin::NONE, 0x0000_0005_0000_0003u64 as i64);
    let c_dbl_b = proc.add_const_double(Origin::NONE, f64::from_bits(0x0000_0007_0000_0004u64));

    // Dead 4-byte store killed by both arms' 8-byte stores to [0..8)
    let dead_init = proc
        .add_store(
            Origin::NONE,
            c_dead32,
            base,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    // Initialize accumulator slot [8..16) via Add(base, 8)
    let ptr8 = proc.add_add(Origin::NONE, base, c_off8).unwrap();
    let init_acc = proc
        .add_store(
            Origin::NONE,
            c_zero,
            ptr8,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(8, 16)),
        )
        .unwrap();
    let br0 = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [
        base, cond, n, c_zero, c_one, c_off8, c_dead32, c_bits_a, c_dbl_b, dead_init, ptr8,
        init_acc, br0,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    // Left arm stores Int64 at [0..8) and redundantly stores 0 at [8..16)
    let st_l = proc
        .add_store(
            Origin::NONE,
            c_bits_a,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let red_st_l = proc
        .add_store(
            Origin::NONE,
            c_zero,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let jl = proc.add_jump(Origin::NONE);
    for v in [st_l, red_st_l, jl] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, join).unwrap();

    // Right arm stores Double at [0..8)
    let st_r = proc
        .add_store(
            Origin::NONE,
            c_dbl_b,
            base,
            MemoryMeta::store(Type::Double, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let jr = proc.add_jump(Origin::NONE);
    for v in [st_r, jr] {
        proc.append_to_block(right, v).unwrap();
    }
    proc.set_jump(right, join).unwrap();

    // Join reads low and high Int32 halves of [0..8) (global diamond forwarding!)
    // then calls a Patchpoint (Origin::bytecode(99)), then enters loop.
    let lo = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let hi = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int32, 4, HeapRange::new(4, 8)),
        )
        .unwrap();
    let step32 = proc.add_add(Origin::NONE, lo, hi).unwrap();
    let step64 = proc.add_sext32(Origin::NONE, step32).unwrap();
    let call = proc
        .add_patchpoint(
            Origin::bytecode(99),
            Type::Void,
            vec![base, step64],
            PatchpointMeta::call(11),
        )
        .unwrap();
    // Re-initialize accumulator [8..16) to step64 before loop so loop header
    // has a known incoming value after the call barrier!
    let seed_acc = proc
        .add_store(
            Origin::NONE,
            step64,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, c_zero, Some(phi_i)).unwrap();
    let jj = proc.add_jump(Origin::NONE);
    for v in [lo, hi, step32, step64, call, seed_acc, up_i0, jj] {
        proc.append_to_block(join, v).unwrap();
    }
    proc.set_jump(join, loop_hdr).unwrap();

    // Reducible loop carrying accumulator through memory [8..16) -> global
    // loop forwarding promotes `acc_ld` to a register Phi!
    let acc_ld = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, phi_i, n)
        .unwrap();
    let br_l = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, acc_ld, cmp, br_l] {
        proc.append_to_block(loop_hdr, v).unwrap();
    }
    proc.set_branch(loop_hdr, loop_body, exit).unwrap();

    let acc_next = proc.add_add(Origin::NONE, acc_ld, step64).unwrap();
    let st_acc = proc
        .add_store(
            Origin::NONE,
            acc_next,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, c_one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let jlb = proc.add_jump(Origin::NONE);
    for v in [acc_next, st_acc, next_i, up_i1, jlb] {
        proc.append_to_block(loop_body, v).unwrap();
    }
    proc.set_jump(loop_body, loop_hdr).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(acc_ld)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mem = [0u8; 24];
    let probes = [[0i64, 1, 4], [0, 0, 5], [0, 1, 0]];
    let raw: Vec<_> = probes
        .iter()
        .map(|args| eval_procedure_with_memory(&proc, args, &mem, 5_000).unwrap())
        .collect();
    // cond=1: step=3+5=8, n=4 => 8*(1+4) = 40
    assert!(matches!(
        raw[0].termination,
        EvalTermination::Returned(Some(EvalValue::I64(40)))
    ));
    // cond=0: step=4+7=11, n=5 => 11*(1+5) = 66
    assert!(matches!(
        raw[1].termination,
        EvalTermination::Returned(Some(EvalValue::I64(66)))
    ));

    let pre_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let pre_compiled = pre_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    validate_procedure(&proc).unwrap();

    let post_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let post_compiled = post_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();

    // All 3 memory loads (lo, hi, acc_ld) are forwarded away (3 -> 0 loads!),
    // and 2 dead/redundant stores (dead_init, red_st_l) are eliminated (7 -> 5 stores!).
    assert_eq!(pre_compiled.metrics.air_loads, 3);
    assert_eq!(post_compiled.metrics.air_loads, 0);
    assert_eq!(pre_compiled.metrics.air_stores, 7);
    assert_eq!(post_compiled.metrics.air_stores, 5);
    assert!(
        post_compiled.metrics.air_loads + post_compiled.metrics.air_stores
            < pre_compiled.metrics.air_loads + pre_compiled.metrics.air_stores
    );
    assert_eq!(post_compiled.stackmaps.len(), 1);
    assert_eq!(post_compiled.stackmaps[0].origin, Origin::bytecode(99));

    for (args, expected) in probes.iter().zip(&raw) {
        let opt = eval_procedure_with_memory(&proc, args, &mem, 5_000).unwrap();
        let air = eval_air_selection_with_memory(&post_sel, args, &mem, 5_000).unwrap();
        assert!(expected.semantically_eq(&opt), "B3 mismatch for {args:?}");
        assert!(expected.semantically_eq(&air), "Air mismatch for {args:?}");
    }
}

#[test]
fn trapping_load_after_a_nested_cycle_stays_in_the_latch() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let spin = proc.append_block();
    let latch = proc.append_block();
    let exit = proc.append_block();
    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let again = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let jump = proc.add_jump(Origin::NONE);
    for v in [base, again, jump] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();
    let jump = proc.add_jump(Origin::NONE);
    proc.append_to_block(header, jump).unwrap();
    proc.set_jump(header, spin).unwrap();
    // A nonzero argument keeps execution in the inner loop. Even though
    // the only way out goes through latch, its load might never execute.
    let branch = proc.add_branch(Origin::NONE, again).unwrap();
    proc.append_to_block(spin, branch).unwrap();
    proc.set_branch(spin, spin, latch).unwrap();
    let mut meta = MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8));
    meta.traps = true;
    let load = proc.add_load(Origin::NONE, base, meta).unwrap();
    let branch = proc.add_branch(Origin::NONE, load).unwrap();
    proc.append_to_block(latch, load).unwrap();
    proc.append_to_block(latch, branch).unwrap();
    proc.set_branch(latch, header, exit).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(load)).unwrap();
    proc.append_to_block(exit, ret).unwrap();
    validate_procedure(&proc).unwrap();
    hoist_loop_invariant_values(&mut proc).unwrap();
    validate_procedure(&proc).unwrap();
    assert_eq!(proc.owner_of(load), Some(latch));
}
