// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for the end-to-end optimized B3 -> Air -> register
// allocation -> spill rewrite -> callee-save -> frame layout -> self-move
// compaction pipeline, connecting allocated stackmaps, operand widths, and ABI
// calls with reproducible instruction/spill reduction evidence and malformed
// or oversize input rejection.

use jsc_rs::air::{
    AddressBase, CCallee, CReturn, CValue, CalleeError, LINUX_X64_CALLEE_SAVES, RewriteError,
    STACK_ALIGNMENT_BYTES, Tmp,
};
use jsc_rs::b3::{
    AirAbiCallSpec, AirCompileError, AirOp, AirScalarType, AirSelectOptions, CompiledAir,
    CompiledStackmapLocation, EvalTermination, HeapRange, LoweringPlan, MemoryMeta, Opcode, Origin,
    PatchpointMeta, PipelineConfig, Procedure, Reg, TrapKind, Type, ValueError, WorkBudget,
    compile_optimized_b3_to_air, eval_air_selection, eval_air_selection_with_memory,
    eval_procedure, eval_procedure_with_memory, optimize_procedure, select_b3_to_air,
    select_b3_to_air_with_abi_calls, select_b3_to_air_with_options, select_lowering_plan_to_air,
};

/// Standard Linux x86-64 allocatable GP palette (excludes rsp=4, rbp=5).
const X64_GP_PALETTE: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const X64_FP_PALETTE: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

#[test]
fn b3_to_air_end_to_end_preserves_precise_side_exits_widths_and_compacted_indices() {
    // Mixed Int32 (4-byte ZDef), Int64 (8-byte Def), and Double (8-byte FP)
    // live state across two distinct bytecode-origin checked exits!
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let a0 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let a1 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let a2 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let a3 = proc.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());

    let i32_a = proc.add_trunc(Origin::NONE, a0).unwrap();
    let i32_b = proc.add_trunc(Origin::NONE, a1).unwrap();
    let d0 = proc.add_itod(Origin::NONE, a2).unwrap();
    let d1 = proc.add_itod(Origin::NONE, a3).unwrap();

    // Checked exit 0 (origin 101): CheckAdd on Int32 (4-byte ZDef!)
    let chk_sum32 = proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(101), i32_a, i32_b)
        .unwrap();
    // Checked exit 1 (origin 202): Check(a2 < 0) while chk_sum32 (Int32), a3 (Int64), d0/d1 (Double) are live!
    let z64 = proc.add_const64(Origin::NONE, 0);
    let neg_cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, a2, z64)
        .unwrap();
    let guard = proc.add_check(Origin::bytecode(202), neg_cmp).unwrap();

    let wide = proc.add_sext32(Origin::NONE, chk_sum32).unwrap();
    let sum64 = proc.add_add(Origin::NONE, wide, a3).unwrap();
    let sum_d = proc.add_itod(Origin::NONE, sum64).unwrap();
    let total_d = proc.add_add(Origin::NONE, sum_d, d0).unwrap();
    let final_d = proc.add_add(Origin::NONE, total_d, d1).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_d)).unwrap();

    for v in [
        a0, a1, a2, a3, i32_a, i32_b, d0, d1, chk_sum32, z64, neg_cmp, guard, wide, sum64, sum_d,
        total_d, final_d, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let probes = [
        [10i64, 20, 3, 4],
        [i64::from(i32::MAX), 1, 3, 4],
        [10, 20, -1, 4],
    ];
    let raw_outcomes: Vec<_> = probes
        .iter()
        .map(|args| eval_procedure(&proc, args, 300).unwrap())
        .collect();

    // 1. Wide palette: zero spills, coalesced ArgumentReg self-moves eliminated!
    let wide = compile_optimized_b3_to_air(
        &mut proc,
        PipelineConfig::o2(),
        WorkBudget::DEFAULT,
        AirSelectOptions::optimized(),
        &X64_GP_PALETTE,
        &X64_FP_PALETTE,
    )
    .unwrap();
    assert_eq!(wide.metrics.gp_spills, 0);
    assert_eq!(wide.metrics.fp_spills, 0);
    assert!(wide.metrics.eliminated_self_moves >= 1);
    assert!(wide.metrics.compacted_insts < wide.metrics.selected_insts);
    assert_eq!(wide.stackmaps.len(), 2);
    assert_eq!(wide.stackmaps[0].origin, Origin::bytecode(101));
    assert_eq!(wide.stackmaps[1].origin, Origin::bytecode(202));

    // Verify remapped compacted_inst_index points directly at the checked exit!
    for sm in &wide.stackmaps {
        let op = wide.blocks[sm.air_block as usize].ops[sm.compacted_inst_index as usize];
        assert!(matches!(
            op,
            AirOp::Check { .. } | AirOp::CheckedBinary { .. }
        ));
        for entry in &sm.entries {
            assert!(matches!(
                entry.location,
                CompiledStackmapLocation::Register { width_bytes, .. }
                if width_bytes == entry.ty.bytes()
            ));
        }
    }

    // 2. Tight GP palette forcing spilled live state (including Int32 ZDef)
    // across the second checked exit, resolved via layout_frame to ExtendedFramePointer!
    // Add one extra live Int64 value across the guard in a dedicated spill-check procedure.
    let mut spill_proc = Procedure::new();
    let sb = spill_proc.append_block();
    let sa0 = spill_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let sa1 = spill_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let sa2 = spill_proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let sa3 = spill_proc.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());
    let s32 = spill_proc.add_trunc(Origin::NONE, sa0).unwrap();
    let s_chk = spill_proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(303), s32, s32)
        .unwrap();
    let s_sum = spill_proc.add_add(Origin::NONE, sa1, sa2).unwrap();
    let s_diff = spill_proc.add_sub(Origin::NONE, sa2, sa3).unwrap();
    let s_z = spill_proc.add_const64(Origin::NONE, 0);
    let s_cmp = spill_proc
        .add_compare(Opcode::LessThan, Origin::NONE, sa3, s_z)
        .unwrap();
    let s_guard = spill_proc.add_check(Origin::bytecode(404), s_cmp).unwrap();
    let s_wide = spill_proc.add_sext32(Origin::NONE, s_chk).unwrap();
    let s_t1 = spill_proc.add_add(Origin::NONE, s_wide, s_sum).unwrap();
    let s_t2 = spill_proc.add_add(Origin::NONE, s_t1, s_diff).unwrap();
    let s_t3 = spill_proc.add_add(Origin::NONE, s_t2, sa0).unwrap();
    let s_t4 = spill_proc.add_add(Origin::NONE, s_t3, sa1).unwrap();
    let s_ret = spill_proc.add_return(Origin::NONE, Some(s_t4)).unwrap();
    for v in [
        sa0, sa1, sa2, sa3, s32, s_chk, s_sum, s_diff, s_z, s_cmp, s_guard, s_wide, s_t1, s_t2,
        s_t3, s_t4, s_ret,
    ] {
        spill_proc.append_to_block(sb, v).unwrap();
    }
    let spill_sel = select_b3_to_air(&mut spill_proc, WorkBudget::DEFAULT).unwrap();
    let tight = spill_sel.compile_allocated(&[0, 1, 2, 3, 6], &[]).unwrap();
    assert!(tight.metrics.gp_spills > 0);
    assert!(tight.metrics.frame_size > 0);
    assert_eq!(tight.frame.frame_size % STACK_ALIGNMENT_BYTES, 0);

    let guard_sm = &tight.stackmaps[1];
    assert_eq!(guard_sm.origin, Origin::bytecode(404));
    assert!(
        guard_sm
            .entries
            .iter()
            .any(|e| matches!(e.location, CompiledStackmapLocation::Spill { .. })),
        "tight palette spills at least one live value across the guard"
    );
    for entry in &guard_sm.entries {
        match entry.location {
            CompiledStackmapLocation::Register { width_bytes, .. } => {
                assert_eq!(width_bytes, entry.ty.bytes());
            }
            CompiledStackmapLocation::Spill { address, byte_size } => {
                assert_eq!(address.base, AddressBase::ExtendedFramePointer);
                assert_eq!(byte_size, entry.ty.bytes());
                assert!(address.offset_from_fp < 0);
            }
        }
    }

    // Differential evaluation across normal, Int32 CheckAdd overflow, and CheckFailed paths.
    for (args, raw) in probes.iter().zip(&raw_outcomes) {
        let air = eval_air_selection(&wide.selection, args, 300).unwrap();
        assert!(raw.semantically_eq(&air), "mismatch for args={args:?}");
    }
    let overflow =
        eval_air_selection(&wide.selection, &[i64::from(i32::MAX), 1, 3, 4], 300).unwrap();
    assert!(matches!(
        overflow.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckAddOverflow,
            ..
        }
    ));
    let failed = eval_air_selection(&wide.selection, &[10, 20, -1, 4], 300).unwrap();
    assert!(matches!(
        failed.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));
}

#[test]
fn b3_to_air_connects_stack_spilled_abi_call_args_callee_saves_and_frame_layout() {
    // SysV ABI call with 8 Int64 arguments (args 6 & 7 spill to outgoing callArg
    // stack slots; args 4 & 5 fold as immediates!) plus 1 Double argument and a
    // (Int64, Int64) pair return, with live cross-call values using callee saves.
    let mut proc = Procedure::new();
    let pair_ty = proc.add_tuple(vec![Type::Int64, Type::Int64]).unwrap();
    let entry = proc.append_block();

    let g0 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let g1 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let g2 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let g3 = proc.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());
    let c4 = proc.add_const64(Origin::NONE, 40);
    let c5 = proc.add_const64(Origin::NONE, 50);
    let c6 = proc.add_const64(Origin::NONE, 60);
    let c7 = proc.add_const64(Origin::NONE, 70);
    let d0 = proc.add_itod(Origin::NONE, g0).unwrap();

    let call = proc
        .add_patchpoint(
            Origin::bytecode(777),
            pair_ty,
            vec![g0, g1, g2, g3, c4, c5, c6, c7, d0],
            PatchpointMeta::call(88),
        )
        .unwrap();
    let lo = proc.add_extract(Origin::NONE, call, 0).unwrap();
    let hi = proc.add_extract(Origin::NONE, call, 1).unwrap();
    let combined = proc.add_add(Origin::NONE, lo, hi).unwrap();
    let with_saved = proc.add_add(Origin::NONE, combined, g1).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(with_saved)).unwrap();

    for v in [
        g0, g1, g2, g3, c4, c5, c6, c7, d0, call, lo, hi, combined, with_saved, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let specs = [AirAbiCallSpec {
        patchpoint: call,
        callee: CCallee::tmp(Tmp::gp(12)),
        arguments: vec![
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Int64,
            CValue::Double,
        ],
        result: CReturn::Pair(CValue::Int64, CValue::Int64),
    }];

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &specs,
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air_with_abi_calls(&mut proc, WorkBudget::DEFAULT, &specs).unwrap();

    let base_compiled = base_sel
        .compile_allocated(&X64_GP_PALETTE, &X64_FP_PALETTE)
        .unwrap();
    let opt_compiled = opt_sel
        .compile_allocated(&X64_GP_PALETTE, &X64_FP_PALETTE)
        .unwrap();

    assert!(opt_compiled.metrics.compacted_insts < base_compiled.metrics.compacted_insts);
    assert!(opt_compiled.metrics.gp_tmps < base_compiled.metrics.gp_tmps);
    assert_eq!(opt_compiled.abi_calls.len(), 1);
    let compiled_call = &opt_compiled.abi_calls[0];
    assert_eq!(
        compiled_call.call_arg_addresses.len(),
        2,
        "7th and 8th GP arguments must resolve to outgoing stack addresses"
    );
    assert!(opt_compiled.frame.call_arg_area >= 16);
    assert_eq!(opt_compiled.frame.frame_size % STACK_ALIGNMENT_BYTES, 0);
    // Callee register r12 and cross-call live g1 trigger Linux x86-64 callee-save planning.
    assert!(
        opt_compiled
            .callee_saves
            .saves
            .iter()
            .any(|s| { LINUX_X64_CALLEE_SAVES.contains(&s.register) })
    );
    // Stackmap at the call records the exact bytecode origin and compacted index.
    let call_sm = &opt_compiled.stackmaps[compiled_call.stackmap as usize];
    assert_eq!(call_sm.origin, Origin::bytecode(777));
    assert_eq!(
        call_sm.compacted_inst_index,
        compiled_call.compacted_inst_index
    );
    assert!(matches!(
        opt_compiled.blocks[compiled_call.air_block as usize].ops
            [compiled_call.compacted_inst_index as usize],
        AirOp::CCall { call: 0 }
    ));

    for args in [[1i64, 2, 3, 4], [-5, 10, 0, 99]] {
        let b3 = eval_procedure(&proc, &args, 500).unwrap();
        let base_air = eval_air_selection(&base_sel, &args, 500).unwrap();
        let opt_air = eval_air_selection(&opt_sel, &args, 500).unwrap();
        assert!(b3.semantically_eq(&base_air));
        assert!(b3.semantically_eq(&opt_air));
    }
}

#[test]
fn b3_to_air_reproducible_compilation_evidence_reduces_insts_moves_and_spills() {
    // Reproducible real optimized workload combining:
    // - Scaled indexed Load/Store loop (`base + i * 8`, `base + i * 8 + 64`)
    // - Fused loop backedge comparison (`i < n`)
    // - Checked overflow guard (`CheckAdd`) with live Int64/Double state
    // - BitTest branch inside the loop body
    // Compares baseline vs optimized end-to-end through `compile_allocated`.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let even_blk = proc.append_block();
    let odd_blk = proc.append_block();
    let latch = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let z64 = proc.add_const64(Origin::NONE, 0);
    let one64 = proc.add_const64(Origin::NONE, 1);
    let c3 = proc.add_const32(Origin::NONE, 3);
    let dz = proc.add_const_double(Origin::NONE, 0.0);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_sum = proc.add_phi(Origin::NONE, Type::Double).unwrap();
    let phi_step = proc.add_phi(Origin::NONE, Type::Double).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, z64, Some(phi_i)).unwrap();
    let up_s0 = proc.add_upsilon(Origin::NONE, dz, Some(phi_sum)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [base, n, z64, one64, c3, dz, up_i0, up_s0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let loop_cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, n)
        .unwrap();
    let br_h = proc.add_branch(Origin::NONE, loop_cmp).unwrap();
    for v in [phi_i, phi_sum, loop_cmp, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let off = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, phi_i, c3)
        .unwrap();
    let ptr = proc.add_add(Origin::NONE, base, off).unwrap();
    let elem = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Double, 0, HeapRange::new(0, 64)),
        )
        .unwrap();
    let bit = proc
        .add_binary(Opcode::BitAnd, false, Origin::NONE, phi_i, one64)
        .unwrap();
    let br_odd = proc.add_branch(Origin::NONE, bit).unwrap();
    for v in [off, ptr, elem, bit, br_odd] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_branch(body, odd_blk, even_blk).unwrap();

    // odd_blk: phi_sum - elem
    let sub_d = proc.add_sub(Origin::NONE, phi_sum, elem).unwrap();
    let up_odd = proc
        .add_upsilon(Origin::NONE, sub_d, Some(phi_step))
        .unwrap();
    let j_odd = proc.add_jump(Origin::NONE);
    for v in [sub_d, up_odd, j_odd] {
        proc.append_to_block(odd_blk, v).unwrap();
    }
    proc.set_jump(odd_blk, latch).unwrap();

    // even_blk: phi_sum + elem
    let add_d = proc.add_add(Origin::NONE, phi_sum, elem).unwrap();
    let up_even = proc
        .add_upsilon(Origin::NONE, add_d, Some(phi_step))
        .unwrap();
    let j_even = proc.add_jump(Origin::NONE);
    for v in [add_d, up_even, j_even] {
        proc.append_to_block(even_blk, v).unwrap();
    }
    proc.set_jump(even_blk, latch).unwrap();

    // latch: store running total, checked increment `i + 1`, backedge to header.
    let st = proc
        .add_store(
            Origin::NONE,
            phi_step,
            ptr,
            MemoryMeta::store(Type::Double, 64, HeapRange::new(64, 128)),
        )
        .unwrap();
    let next_i = proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(42), phi_i, one64)
        .unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_s1 = proc
        .add_upsilon(Origin::NONE, phi_step, Some(phi_sum))
        .unwrap();
    let j_latch = proc.add_jump(Origin::NONE);
    for v in [phi_step, st, next_i, up_i1, up_s1, j_latch] {
        proc.append_to_block(latch, v).unwrap();
    }
    proc.set_jump(latch, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi_sum)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &[],
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();

    // On 5 GP regs `[0, 1, 2, 3, 6]`, baseline spills GP temporaries (and
    // exhausts scratch regs during spill rewrite), while optimized selection
    // compiles cleanly through the entire pipeline with ZERO spills and ZERO frame!
    let base_5gp_alloc = base_sel
        .allocate_banks(&[0, 1, 2, 3, 6], &[0, 1, 2])
        .unwrap();
    assert!(!base_5gp_alloc.gp.coloring.spills.is_empty());
    assert!(!base_5gp_alloc.gp.spills.fixups.is_empty());
    assert!(base_5gp_alloc.frame_size > 0);
    assert!(matches!(
        base_sel.compile_allocated(&[0, 1, 2, 3, 6], &[0, 1, 2]),
        Err(AirCompileError::Rewrite(RewriteError::NeedScratch { .. }))
    ));
    let opt_5gp = opt_sel
        .compile_allocated(&[0, 1, 2, 3, 6], &[0, 1, 2])
        .unwrap();
    assert_eq!(opt_5gp.metrics.gp_spills, 0);
    assert_eq!(opt_5gp.metrics.fp_spills, 0);
    assert_eq!(opt_5gp.metrics.spill_fill_transfers, 0);

    // On 7 GP regs `[0, 1, 2, 3, 6, 7, 8]` + 3 FP regs, both complete the full
    // allocation + spill-rewrite + callee-save + frame pipeline so we can
    // compare exact end-to-end metrics (insts, compacted insts, tmps, callee saves, frame).
    let tight_gp = [0, 1, 2, 6, 7, 8, 3];
    let tight_fp = [0, 1, 2];
    let base_compiled = base_sel.compile_allocated(&tight_gp, &tight_fp).unwrap();
    let opt_compiled = opt_sel.compile_allocated(&tight_gp, &tight_fp).unwrap();

    assert!(
        opt_compiled.metrics.selected_insts < base_compiled.metrics.selected_insts,
        "selected inst reduction: opt={:?} vs base={:?}",
        opt_compiled.metrics,
        base_compiled.metrics
    );
    assert!(
        opt_compiled.metrics.compacted_insts < base_compiled.metrics.compacted_insts,
        "compacted inst reduction: opt={:?} vs base={:?}",
        opt_compiled.metrics,
        base_compiled.metrics
    );
    assert!(
        opt_compiled.metrics.gp_tmps < base_compiled.metrics.gp_tmps,
        "GP tmp reduction: opt={:?} vs base={:?}",
        opt_compiled.metrics,
        base_compiled.metrics
    );
    assert!(
        opt_compiled.metrics.callee_saved_regs < base_compiled.metrics.callee_saved_regs,
        "callee-save reduction: opt={:?} vs base={:?}",
        opt_compiled.metrics,
        base_compiled.metrics
    );
    assert!(
        opt_compiled.metrics.frame_size < base_compiled.metrics.frame_size,
        "frame size reduction: opt={:?} vs base={:?}",
        opt_compiled.metrics,
        base_compiled.metrics
    );
    assert_eq!(opt_compiled.metrics.gp_spills, 0);
    assert_eq!(opt_compiled.metrics.fp_spills, 0);
    assert_eq!(opt_compiled.metrics.frame_size, 0);
    assert!(opt_compiled.metrics.eliminated_self_moves > 0);

    let mut mem = [0u8; 128];
    for (i, val) in [10.0f64, 3.5, 2.25, -1.5, 4.0].iter().enumerate() {
        mem[i * 8..(i + 1) * 8].copy_from_slice(&val.to_le_bytes());
    }
    for count in [0i64, 1, 2, 5, 9] {
        let b3 = eval_procedure_with_memory(&proc, &[0, count], &mem, 2_000).unwrap();
        let base_air = eval_air_selection_with_memory(&base_sel, &[0, count], &mem, 2_000).unwrap();
        let opt_air = eval_air_selection_with_memory(&opt_sel, &[0, count], &mem, 2_000).unwrap();
        assert!(b3.semantically_eq(&base_air));
        assert!(b3.semantically_eq(&opt_air));
    }
}

#[test]
fn b3_to_air_rejects_malformed_stale_oversize_and_invalid_palette_inputs() {
    // 1. Stale LoweringPlan after CFG mutation is explicitly rejected.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let ret = proc.add_return(Origin::NONE, Some(a)).unwrap();
    proc.append_to_block(entry, a).unwrap();
    proc.append_to_block(entry, ret).unwrap();

    let plan = LoweringPlan::build(&mut proc).unwrap();
    let _extra = proc.append_block(); // bumps cfg_epoch!
    assert!(matches!(
        select_lowering_plan_to_air(&proc, &plan, WorkBudget::DEFAULT),
        Err(ValueError::StaleAnalysis { .. })
    ));

    // 2. Exhausted WorkBudget rejected deterministically.
    let mut proc2 = Procedure::new();
    let b0 = proc2.append_block();
    let x = proc2.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let c1 = proc2.add_const64(Origin::NONE, 1);
    let s1 = proc2.add_add(Origin::NONE, x, c1).unwrap();
    let s2 = proc2.add_add(Origin::NONE, s1, c1).unwrap();
    let r2 = proc2.add_return(Origin::NONE, Some(s2)).unwrap();
    for v in [x, c1, s1, s2, r2] {
        proc2.append_to_block(b0, v).unwrap();
    }
    assert!(matches!(
        select_b3_to_air(&mut proc2, WorkBudget::new(2)),
        Err(ValueError::BudgetExceeded { .. })
    ));

    // 3. Reserved stack register (rsp=4) in GP palette rejected cleanly by compile_allocated.
    let sel2 = select_b3_to_air(&mut proc2, WorkBudget::DEFAULT).unwrap();
    assert!(matches!(
        sel2.compile_allocated(&[4, 0, 1], &[]),
        Err(AirCompileError::CalleeSave(CalleeError::Stack {
            register: 4
        }))
    ));

    // 4. Palette with zero spare scratch registers for a spilled 3-operand op rejected cleanly.
    let mut pressure = Procedure::new();
    let bp = pressure.append_block();
    let r0 = pressure.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let r1 = pressure.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let r2 = pressure.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let sum1 = pressure.add_add(Origin::NONE, r0, r1).unwrap();
    let sum2 = pressure.add_add(Origin::NONE, sum1, r2).unwrap();
    let sum3 = pressure.add_add(Origin::NONE, sum2, r0).unwrap();
    let rp = pressure.add_return(Origin::NONE, Some(sum3)).unwrap();
    for v in [r0, r1, r2, sum1, sum2, sum3, rp] {
        pressure.append_to_block(bp, v).unwrap();
    }
    let sel_p = select_b3_to_air(&mut pressure, WorkBudget::DEFAULT).unwrap();
    assert!(matches!(
        sel_p.compile_allocated(&[0], &[]),
        Err(AirCompileError::Rewrite(RewriteError::NeedScratch { .. }))
            | Err(AirCompileError::Allocate(_))
    ));

    // 5. Oversize block exceeding Air MAX_INSTS rejected explicitly without OOM/panic.
    let mut huge = Procedure::new();
    let bh = huge.append_block();
    let mut cur = huge.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    huge.append_to_block(bh, cur).unwrap();
    let step = huge.add_const64(Origin::NONE, 1);
    huge.append_to_block(bh, step).unwrap();
    for _ in 0..(jsc_rs::air::MAX_INSTS + 2) {
        let next = huge.add_add(Origin::NONE, cur, step).unwrap();
        huge.append_to_block(bh, next).unwrap();
        cur = next;
    }
    let rh = huge.add_return(Origin::NONE, Some(cur)).unwrap();
    huge.append_to_block(bh, rh).unwrap();
    assert!(matches!(
        select_b3_to_air(&mut huge, WorkBudget::new(100_000)),
        Err(ValueError::BudgetExceeded {
            pass: "select_b3_to_air_insts",
            ..
        })
    ));
}

#[test]
fn compiled_air_exposes_spill_lookup_live_gp_masks_and_return_type_for_backends() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();

    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let cmp = proc
        .add_binary(Opcode::LessThan, false, Origin::NONE, a, b)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [a, b, cmp, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let diff = proc.add_sub(Origin::NONE, b, a).unwrap();
    let r_left = proc.add_return(Origin::NONE, Some(diff)).unwrap();
    proc.append_to_block(left, diff).unwrap();
    proc.append_to_block(left, r_left).unwrap();

    let sum = proc.add_add(Origin::NONE, a, b).unwrap();
    let r_right = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    proc.append_to_block(right, sum).unwrap();
    proc.append_to_block(right, r_right).unwrap();

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let compiled = sel.compile_allocated(&X64_GP_PALETTE, &[]).unwrap();

    compiled.require_fresh(&proc).unwrap();
    assert!(!compiled.uses_fp_bank());
    assert_eq!(compiled.gp_palette, X64_GP_PALETTE);
    assert_eq!(
        compiled.return_scalar_type().unwrap(),
        Some(AirScalarType::Int64)
    );

    let bases = compiled.block_flat_bases();
    let masks = compiled.live_gp_reg_masks();
    assert_eq!(bases.len(), compiled.blocks.len());
    assert_eq!(masks.len(), compiled.blocks.len());

    for block in &compiled.blocks {
        for &sel_idx in &block.selected_indices {
            let spill = compiled
                .inst_spill(block.air_index, sel_idx)
                .expect("every compacted op maps to a valid InstSpill");
            let mask = masks[block.air_index as usize][sel_idx as usize];
            for op in &spill.operands {
                assert_ne!(
                    mask & (1u16 << op.register),
                    0,
                    "referenced operand register must be marked live in mask"
                );
                assert!(
                    CompiledAir::operand_use_reg(spill, op.tmp).is_some()
                        || CompiledAir::operand_def_reg(spill, op.tmp).is_some()
                );
            }
        }
    }
}

#[test]
fn compiled_air_summarizes_mixed_bank_liveness_stackmaps_and_bounded_heap_accesses() {
    // Mixed GP + FP procedure with fixed-offset Int64/Double loads & stores and a CheckAdd.
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let delta = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let ld_i = proc
        .add_load(
            Origin::bytecode(11),
            base,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let ld_d = proc
        .add_load(
            Origin::bytecode(12),
            base,
            MemoryMeta::load(Type::Double, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let d_const = proc.add_const_double(Origin::NONE, 1.5);
    let d_sum = proc.add_add(Origin::NONE, ld_d, d_const).unwrap();
    let st_d = proc
        .add_store(
            Origin::bytecode(13),
            d_sum,
            base,
            MemoryMeta::store(Type::Double, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let chk = proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(14), ld_i, delta)
        .unwrap();
    let st_i = proc
        .add_store(
            Origin::bytecode(15),
            chk,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(chk)).unwrap();

    for v in [
        base, delta, ld_i, ld_d, d_const, d_sum, st_d, chk, st_i, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let compiled = sel
        .compile_allocated(&X64_GP_PALETTE, &X64_FP_PALETTE)
        .unwrap();

    assert!(compiled.uses_fp_bank());
    let fp_masks = compiled.live_fp_reg_masks();
    let colored = compiled.per_inst_colored_liveness();
    assert_eq!(fp_masks.len(), 1);
    assert_eq!(colored.len(), 1);
    assert!(
        fp_masks[0].iter().any(|&m| m != 0),
        "mixed-bank procedure must report non-zero FP register liveness"
    );
    assert!(
        colored[0].iter().any(|c| c.fp_def_colored != 0),
        "colored liveness must track FP defs"
    );

    // Verify stackmap_for_op and b3_value_of resolve the CheckAdd safepoint.
    let sm = &compiled.stackmaps[0];
    assert_eq!(
        compiled.stackmap_for_op(sm.air_block, sm.compacted_inst_index),
        Some(sm)
    );
    assert_eq!(
        compiled.b3_value_of(sm.air_block, sm.compacted_inst_index),
        Some(chk)
    );

    // Heap summary confirms fixed-offset alignment and bounds [0, 16).
    let summary = compiled.analyze_heap_accesses();
    assert_eq!(summary.loads, 2);
    assert_eq!(summary.stores, 2);
    assert_eq!(summary.fences, 0);
    assert_eq!(summary.min_offset, Some(0));
    assert_eq!(summary.max_end_offset, Some(16));
    assert!(summary.is_valid_bounded_fixed_offset(16));
    assert!(!summary.is_valid_bounded_fixed_offset(12));

    // Mixed-width overlapping access at offset 0 (Int64) + offset 4 (Int32) flagged!
    let mut mixed = Procedure::new();
    let mb = mixed.append_block();
    let mbase = mixed.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let m64 = mixed
        .add_load(
            Origin::NONE,
            mbase,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let m32 = mixed
        .add_load(
            Origin::NONE,
            mbase,
            MemoryMeta::load(Type::Int32, 4, HeapRange::new(4, 8)),
        )
        .unwrap();
    let m32_z = mixed.add_zext32(Origin::NONE, m32).unwrap();
    let msum = mixed.add_add(Origin::NONE, m64, m32_z).unwrap();
    let mret = mixed.add_return(Origin::NONE, Some(msum)).unwrap();
    for v in [mbase, m64, m32, m32_z, msum, mret] {
        mixed.append_to_block(mb, v).unwrap();
    }
    let msel = select_b3_to_air(&mut mixed, WorkBudget::DEFAULT).unwrap();
    let mcomp = msel.compile_allocated(&X64_GP_PALETTE, &[]).unwrap();
    let msum_heap = mcomp.analyze_heap_accesses();
    assert!(msum_heap.has_mixed_width_overlap);
    assert!(!msum_heap.is_valid_bounded_fixed_offset(64));
}
