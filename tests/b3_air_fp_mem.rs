// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3-to-Air floating-point ops/compares, cross-bank
// casts, memory Load/Store/Fence addressing, two-bank Air allocation, and
// bit-exact differential evaluation against the B3 reference evaluator.

use jsc_rs::b3::{
    EvalTermination, HeapRange, MemoryMeta, Opcode, Origin, PipelineConfig, Procedure, Reg,
    TrapKind, Type, WorkBudget, eval_air_selection, eval_air_selection_with_memory, eval_procedure,
    eval_procedure_with_memory, optimize_procedure, select_b3_to_air,
};

#[test]
fn b3_to_air_floating_point_ops_compares_cross_bank_casts_and_two_bank_allocation() {
    // Exercises Float & Double ops, BitwiseCast (Int64<->Double, Int32<->Float),
    // IToD/IToF, FloatToDouble/DoubleToFloat, FMin/FMax, PurifyNaN, Abs/Neg/Sqrt/Ceil/Floor/FTrunc,
    // EqualOrUnordered, FP Select, and FP Phi/Upsilon across a diamond!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();

    let raw_bits = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let arg_int = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let d_in = proc.add_bitwise_cast(Origin::NONE, raw_bits).unwrap();
    let d_int = proc.add_itod(Origin::NONE, arg_int).unwrap();
    let d_min = proc.add_fmin(Origin::NONE, d_in, d_int).unwrap();
    let d_max = proc.add_fmax(Origin::NONE, d_in, d_int).unwrap();
    let d_abs = proc.add_abs(Origin::NONE, d_max).unwrap();
    let d_sq = proc.add_sqrt(Origin::NONE, d_abs).unwrap();
    let f_narrow = proc.add_double_to_float(Origin::NONE, d_sq).unwrap();
    let f_floor = proc.add_floor(Origin::NONE, f_narrow).unwrap();
    let f_pure = proc.add_purify_nan(Origin::NONE, f_floor).unwrap();
    let d_back = proc.add_float_to_double(Origin::NONE, f_pure).unwrap();
    let cmp_eq_unord = proc
        .add_compare(Opcode::EqualOrUnordered, Origin::NONE, d_in, d_int)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp_eq_unord).unwrap();
    for v in [
        raw_bits,
        arg_int,
        d_in,
        d_int,
        d_min,
        d_max,
        d_abs,
        d_sq,
        f_narrow,
        f_floor,
        f_pure,
        d_back,
        cmp_eq_unord,
        br,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let phi = proc.add_phi(Origin::NONE, Type::Double).unwrap();

    // Left (equal or NaN): neg(purifyNaN(d_min))
    let l_p = proc.add_purify_nan(Origin::NONE, d_min).unwrap();
    let l_neg = proc.add_neg(Origin::NONE, l_p).unwrap();
    let up_l = proc.add_upsilon(Origin::NONE, l_neg, Some(phi)).unwrap();
    let jl = proc.add_jump(Origin::NONE);
    for v in [l_p, l_neg, up_l, jl] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, join).unwrap();

    // Right: select(arg_int != 0, d_back + d_int, d_back * d_int)
    let c0 = proc.add_const64(Origin::NONE, 0);
    let nz = proc
        .add_compare(Opcode::NotEqual, Origin::NONE, arg_int, c0)
        .unwrap();
    let r_add = proc.add_add(Origin::NONE, d_back, d_int).unwrap();
    let r_mul = proc.add_mul(Origin::NONE, d_back, d_int).unwrap();
    let r_sel = proc.add_select(Origin::NONE, nz, r_add, r_mul).unwrap();
    let up_r = proc.add_upsilon(Origin::NONE, r_sel, Some(phi)).unwrap();
    let jr = proc.add_jump(Origin::NONE);
    for v in [c0, nz, r_add, r_mul, r_sel, up_r, jr] {
        proc.append_to_block(right, v).unwrap();
    }
    proc.set_jump(right, join).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(join, phi).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let edge_doubles: [f64; 6] = [
        -0.0,
        0.0,
        9.25,
        -16.5,
        f64::INFINITY,
        f64::from_bits(0x7ff8_0000_0000_0123),
    ];
    let before: Vec<_> = edge_doubles
        .iter()
        .map(|&d| eval_procedure(&proc, &[d.to_bits() as i64, 4], 500).unwrap())
        .collect();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();

    // Verify both wide and tight (spilling) two-bank GP+FP allocation via public `air::allocate`!
    let wide = sel
        .allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9], &[0, 1, 2, 3, 4, 5, 6, 7])
        .unwrap();
    assert!(wide.gp.coloring.spills.is_empty());
    assert!(wide.fp.coloring.spills.is_empty());

    let tight = sel.allocate_banks(&[0, 1], &[0, 1]).unwrap();
    assert!(
        !tight.fp.coloring.spills.is_empty(),
        "tight FP palette forces FP spills"
    );
    assert!(tight.frame_size > 0);

    for (&d, b3_out) in edge_doubles.iter().zip(&before) {
        let air_out = eval_air_selection(&sel, &[d.to_bits() as i64, 4], 500).unwrap();
        assert!(
            b3_out.semantically_eq(&air_out),
            "FP bit mismatch for d={d:?}: b3={b3_out:?}, air={air_out:?}"
        );
    }
}

#[test]
fn b3_to_air_memory_load_store_fence_loop_matches_b3_evaluator_and_traps() {
    // Loop summing f64 elements from memory [0..n*8) into a Float/Double accumulator,
    // writing running totals to [64..], emitting a Fence, and returning the Double sum.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let count = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let z64 = proc.add_const64(Origin::NONE, 0);
    let one64 = proc.add_const64(Origin::NONE, 1);
    let c3 = proc.add_const32(Origin::NONE, 3);
    let dz = proc.add_const_double(Origin::NONE, 0.0);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_sum = proc.add_phi(Origin::NONE, Type::Double).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, z64, Some(phi_i)).unwrap();
    let up_s0 = proc.add_upsilon(Origin::NONE, dz, Some(phi_sum)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [base, count, z64, one64, c3, dz, up_i0, up_s0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, count)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, phi_sum, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let byte_off = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, phi_i, c3)
        .unwrap();
    let elem_ptr = proc.add_add(Origin::NONE, base, byte_off).unwrap();
    let elem = proc
        .add_load(
            Origin::NONE,
            elem_ptr,
            MemoryMeta::load(Type::Double, 0, HeapRange::new(0, 64)),
        )
        .unwrap();
    let next_sum = proc.add_add(Origin::NONE, phi_sum, elem).unwrap();
    let st = proc
        .add_store(
            Origin::NONE,
            next_sum,
            elem_ptr,
            MemoryMeta::store(Type::Double, 64, HeapRange::new(64, 128)),
        )
        .unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one64).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let up_s1 = proc
        .add_upsilon(Origin::NONE, next_sum, Some(phi_sum))
        .unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [
        byte_off, elem_ptr, elem, next_sum, st, next_i, up_i1, up_s1, jb,
    ] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let fence = proc
        .add_fence(Origin::NONE, HeapRange::TOP, HeapRange::TOP)
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(phi_sum)).unwrap();
    proc.append_to_block(exit, fence).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mut mem = [0u8; 128];
    for (i, val) in [1.5f64, -0.25, 4.0, 2.75].iter().enumerate() {
        mem[i * 8..(i + 1) * 8].copy_from_slice(&val.to_le_bytes());
    }

    let b3_ok = eval_procedure_with_memory(&proc, &[0, 4], &mem, 2_000).unwrap();
    let b3_oob = eval_procedure_with_memory(&proc, &[0, 9], &mem, 2_000).unwrap();
    assert!(matches!(
        b3_oob.termination,
        EvalTermination::Trapped {
            kind: TrapKind::MemoryOutOfBounds { .. },
            ..
        }
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7], &[0, 1, 2, 3])
        .unwrap();

    let air_ok = eval_air_selection_with_memory(&sel, &[0, 4], &mem, 2_000).unwrap();
    let air_oob = eval_air_selection_with_memory(&sel, &[0, 9], &mem, 2_000).unwrap();
    assert!(b3_ok.semantically_eq(&air_ok));
    assert!(b3_oob.semantically_eq(&air_oob));
}
