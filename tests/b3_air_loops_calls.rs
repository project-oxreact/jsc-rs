// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for eliminating unnecessary spills and moves at loops and
// ABI calls: constant rematerialization across SysV calls, coalescable split
// tuple Phi/Upsilon copies, opaque Patchpoint scratch reservation, and
// differential parity against the B3 evaluator.

use jsc_rs::air::{AllocateError, CCallee, CReturn, CValue, Role, Tmp};
use jsc_rs::b3::{
    AirAbiCallSpec, AirOp, AirSelectOptions, Effects, Opcode, Origin, PatchpointMeta,
    PipelineConfig, Procedure, Reg, Type, ValueError, WorkBudget, eval_air_selection,
    eval_procedure, optimize_procedure, select_b3_to_air, select_b3_to_air_with_abi_calls,
    select_b3_to_air_with_options,
};

#[test]
fn b3_to_air_sinks_fp_and_large_constants_across_abi_calls_to_eliminate_spills() {
    // Define FP constants and a non-imm32 Int64 constant in `entry` before a
    // SysV ABI call, then use them after the call. Because SysV clobbers all
    // XMM registers, keeping FP constants live across the call guarantees FP
    // spills; sinking/rematerializing them after the call eliminates all spills.
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let d1 = proc.add_const_double(Origin::NONE, 1.5);
    let d2 = proc.add_const_double(Origin::NONE, -2.25);
    let big = proc.add_const64(Origin::NONE, 1i64 << 42);

    let call = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![arg],
            PatchpointMeta::call(55),
        )
        .unwrap();
    let shifted = proc.add_add(Origin::NONE, call, big).unwrap();
    let as_d = proc.add_itod(Origin::NONE, shifted).unwrap();
    let prod = proc.add_mul(Origin::NONE, as_d, d1).unwrap();
    let sum = proc.add_add(Origin::NONE, prod, d2).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();

    for v in [arg, d1, d2, big, call, shifted, as_d, prod, sum, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let specs = [AirAbiCallSpec {
        patchpoint: call,
        callee: CCallee::tmp(Tmp::gp(12)),
        arguments: vec![CValue::Int64],
        result: CReturn::Value(CValue::Int64),
    }];

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &specs,
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air_with_abi_calls(&mut proc, WorkBudget::DEFAULT, &specs).unwrap();

    assert!(
        opt_sel.stats().sunk_constants >= 3,
        "expected d1, d2, and big to be rematerialized after the call: {:?}",
        opt_sel.stats()
    );

    let gp_palette = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12];
    let fp_palette = [0, 1, 2, 3, 4, 5, 6, 7];
    let base_alloc = base_sel.allocate_banks(&gp_palette, &fp_palette).unwrap();
    let opt_alloc = opt_sel.allocate_banks(&gp_palette, &fp_palette).unwrap();

    assert!(
        base_alloc.fp.coloring.spills.len() >= 2,
        "baseline keeps both FP constants live across the SysV call and spills them"
    );
    assert!(
        opt_alloc.fp.coloring.spills.is_empty(),
        "rematerialized FP constants eliminate all FP spills across the call: {:?}",
        opt_alloc.fp.coloring.spills
    );
    assert_eq!(opt_alloc.frame_size, 0);
    assert!(opt_alloc.frame_size < base_alloc.frame_size);

    for probe in [-7i64, 0, 1, 42] {
        let b3 = eval_procedure(&proc, &[probe], 300).unwrap();
        let base_air = eval_air_selection(&base_sel, &[probe], 300).unwrap();
        let opt_air = eval_air_selection(&opt_sel, &[probe], 300).unwrap();
        assert!(b3.semantically_eq(&base_air));
        assert!(b3.semantically_eq(&opt_air));
    }
}

#[test]
fn b3_to_air_coalesces_split_tuple_phi_and_upsilon_across_loop() {
    let mut proc = Procedure::new();
    let pair_ty = proc.add_tuple(vec![Type::Int64, Type::Double]).unwrap();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let limit = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let init_i = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let init_pair = proc.add_bottom_tuple(Origin::NONE, pair_ty).unwrap();

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_pair = proc.add_phi(Origin::NONE, pair_ty).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, init_i, Some(phi_i)).unwrap();
    let up_p0 = proc
        .add_upsilon(Origin::NONE, init_pair, Some(phi_pair))
        .unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [limit, init_i, one, init_pair, up_i0, up_p0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, limit)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, phi_pair, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let cur_a = proc.add_extract(Origin::NONE, phi_pair, 0).unwrap();
    let next_pair = proc
        .add_patchpoint(
            Origin::NONE,
            pair_ty,
            vec![cur_a, phi_i],
            PatchpointMeta::call(33),
        )
        .unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_p1 = proc
        .add_upsilon(Origin::NONE, next_pair, Some(phi_pair))
        .unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [cur_a, next_pair, next_i, up_i1, up_p1, jb] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let final_a = proc.add_extract(Origin::NONE, phi_pair, 0).unwrap();
    let final_b = proc.add_extract(Origin::NONE, phi_pair, 1).unwrap();
    let a_as_d = proc.add_itod(Origin::NONE, final_a).unwrap();
    let combined = proc.add_add(Origin::NONE, a_as_d, final_b).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(combined)).unwrap();
    for v in [final_a, final_b, a_as_d, combined, ret] {
        proc.append_to_block(exit, v).unwrap();
    }

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();

    // Every TuplePhiRead and TupleUpsilon instruction must be marked coalescable_move.
    let mut tuple_copy_count = 0usize;
    for (bi, block) in sel.blocks().iter().enumerate() {
        for (ii, op) in block.ops.iter().enumerate() {
            if matches!(op, AirOp::TuplePhiRead { .. } | AirOp::TupleUpsilon { .. }) {
                assert!(
                    sel.code().blocks[bi].insts[ii].coalescable_move,
                    "tuple phi/upsilon component must be coalescable"
                );
                tuple_copy_count += 1;
            }
        }
    }
    assert_eq!(tuple_copy_count, 6);

    // Allocate on a small palette and verify tuple phi elements coalesce with their shadows!
    let alloc = sel.allocate_banks(&[0, 1, 2, 3, 6], &[0, 1]).unwrap();
    assert!(alloc.gp.coloring.spills.is_empty());
    assert!(alloc.fp.coloring.spills.is_empty());
    let mut coalesced_tuple_copies = 0usize;
    for block in sel.blocks() {
        for &op in &block.ops {
            if let AirOp::TuplePhiRead { shadow, dst, .. } = op {
                let bank = match dst.bank {
                    jsc_rs::air::Bank::Gp => &alloc.gp.coloring,
                    jsc_rs::air::Bank::Fp => &alloc.fp.coloring,
                };
                if bank.register(shadow) == bank.register(dst) {
                    coalesced_tuple_copies += 1;
                }
            }
        }
    }
    assert_eq!(
        coalesced_tuple_copies, 2,
        "both (Int64, Double) tuple phi components should coalesce with their shadows"
    );

    for n in [0i64, 1, 4] {
        let b3 = eval_procedure(&proc, &[n], 1_000).unwrap();
        let air = eval_air_selection(&sel, &[n], 1_000).unwrap();
        assert!(b3.semantically_eq(&air));
    }
}

#[test]
fn b3_to_air_reserves_patchpoint_scratch_registers_and_rejects_oversize_scratches() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let pp = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![arg],
            PatchpointMeta::with_effects(7, Effects::for_call(), 2, 1),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(pp)).unwrap();
    for v in [arg, pp, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    assert_eq!(sel.patchpoints()[0].gp_scratches.len(), 2);
    assert_eq!(sel.patchpoints()[0].fp_scratches.len(), 1);
    let pp_inst = sel
        .code()
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|inst| inst.mentions.iter().any(|m| m.role == Role::Scratch))
        .expect("patchpoint inst reserves Role::Scratch mentions");
    let scratch_count = pp_inst
        .mentions
        .iter()
        .filter(|m| m.role == Role::Scratch)
        .count();
    assert_eq!(scratch_count, 3);

    // Adequate palette succeeds.
    sel.allocate_banks(&[0, 1, 2, 3], &[0]).unwrap();
    // Empty FP palette cannot satisfy the 1 FP scratch -> ScratchSpilled!
    assert!(matches!(
        sel.allocate_banks(&[0, 1, 2, 3], &[]),
        Err(AllocateError::ScratchSpilled { .. })
    ));

    // Oversize scratch count (> 8) is explicitly rejected.
    let mut bad = Procedure::new();
    let b0 = bad.append_block();
    let a0 = bad.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let big_pp = bad
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![a0],
            PatchpointMeta::with_effects(8, Effects::for_call(), 9, 0),
        )
        .unwrap();
    let r0 = bad.add_return(Origin::NONE, Some(big_pp)).unwrap();
    for v in [a0, big_pp, r0] {
        bad.append_to_block(b0, v).unwrap();
    }
    assert!(matches!(
        select_b3_to_air(&mut bad, WorkBudget::DEFAULT),
        Err(ValueError::BudgetExceeded {
            pass: "select_b3_to_air_patchpoint_scratches",
            ..
        })
    ));
}

#[test]
fn b3_to_air_loop_with_abi_call_eliminates_cross_call_constant_spills() {
    // Optimized loop calling an ABI helper on each iteration and combining
    // with an FP constant and a large 64-bit constant defined before the loop.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let limit = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let one = proc.add_const64(Origin::NONE, 1);
    let d_zero = proc.add_const_double(Origin::NONE, 0.0);
    let d_scale = proc.add_const_double(Origin::NONE, 0.5);
    let salt = proc.add_const64(Origin::NONE, 1i64 << 40);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_acc = proc.add_phi(Origin::NONE, Type::Double).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, zero, Some(phi_i)).unwrap();
    let up_a0 = proc
        .add_upsilon(Origin::NONE, d_zero, Some(phi_acc))
        .unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [limit, zero, one, d_zero, d_scale, salt, up_i0, up_a0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, limit)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, phi_acc, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let call = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![phi_i, one],
            PatchpointMeta::call(91),
        )
        .unwrap();
    let mixed = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, call, salt)
        .unwrap();
    let mixed_d = proc.add_itod(Origin::NONE, mixed).unwrap();
    let scaled = proc.add_mul(Origin::NONE, mixed_d, d_scale).unwrap();
    let next_acc = proc.add_add(Origin::NONE, phi_acc, scaled).unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_a1 = proc
        .add_upsilon(Origin::NONE, next_acc, Some(phi_acc))
        .unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [
        call, mixed, mixed_d, scaled, next_acc, next_i, up_i1, up_a1, jb,
    ] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi_acc)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();

    let specs = [AirAbiCallSpec {
        patchpoint: call,
        callee: CCallee::tmp(Tmp::gp(12)),
        arguments: vec![CValue::Int64, CValue::Int64],
        result: CReturn::Value(CValue::Int64),
    }];

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &specs,
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air_with_abi_calls(&mut proc, WorkBudget::DEFAULT, &specs).unwrap();

    let gp_palette = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13];
    let fp_palette = [0, 1, 2, 3, 4, 5];
    let base_alloc = base_sel.allocate_banks(&gp_palette, &fp_palette).unwrap();
    let opt_alloc = opt_sel.allocate_banks(&gp_palette, &fp_palette).unwrap();

    let base_total_spills =
        base_alloc.gp.coloring.spills.len() + base_alloc.fp.coloring.spills.len();
    let opt_total_spills = opt_alloc.gp.coloring.spills.len() + opt_alloc.fp.coloring.spills.len();
    assert!(
        opt_total_spills < base_total_spills,
        "expected strictly fewer total spills across loop+call: opt={opt_total_spills}, base={base_total_spills}"
    );
    assert!(opt_sel.stats().air_insts < base_sel.stats().air_insts);

    for n in [0i64, 1, 3, 5] {
        let b3 = eval_procedure(&proc, &[n], 2_000).unwrap();
        let base_air = eval_air_selection(&base_sel, &[n], 2_000).unwrap();
        let opt_air = eval_air_selection(&opt_sel, &[n], 2_000).unwrap();
        assert!(b3.semantically_eq(&base_air));
        assert!(b3.semantically_eq(&opt_air));
    }
}
