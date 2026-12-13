// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3-to-Air constant immediate folding, scaled
// addressing mode folding, reverse-order redundant operation removal, ABI
// immediate argument passing, and measurable instruction/spill reductions.

use jsc_rs::air::{CCallee, CReturn, CValue, Tmp};
use jsc_rs::b3::{
    AirAbiCallSpec, AirAddress, AirCondition, AirOp, AirOperand, AirSelectOptions, EvalTermination,
    HeapRange, MemoryMeta, Opcode, Origin, PatchpointMeta, PipelineConfig, Procedure, Reg,
    TrapKind, Type, WorkBudget, eval_air_selection_with_memory, eval_procedure_with_memory,
    optimize_procedure, select_b3_to_air, select_b3_to_air_with_options,
};

#[test]
fn b3_to_air_folds_indexed_memory_loop_and_reduces_insts_tmps_and_spills() {
    // Optimized loop reading f64[i] at `base + (i << 3)` and storing running
    // sums at `base + (i << 3) + 64`, incrementing `i` by 1.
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
    let nop = proc.add_nop(Origin::NONE);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let phi_sum = proc.add_phi(Origin::NONE, Type::Double).unwrap();
    let id_z = proc.add_identity(Origin::NONE, z64).unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, id_z, Some(phi_i)).unwrap();
    let up_s0 = proc.add_upsilon(Origin::NONE, dz, Some(phi_sum)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [base, count, z64, one64, c3, dz, nop, id_z, up_i0, up_s0, je] {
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

    let base_stats = base_sel.stats();
    let opt_stats = opt_sel.stats();

    assert!(
        opt_stats.air_insts < base_stats.air_insts,
        "expected folded selection to emit fewer instructions: opt={opt_stats:?}, base={base_stats:?}"
    );
    assert!(
        opt_stats.gp_tmps < base_stats.gp_tmps,
        "expected folded selection to allocate fewer GP tmps: opt={opt_stats:?}, base={base_stats:?}"
    );
    assert!(opt_stats.folded_addresses >= 2);
    assert!(opt_stats.folded_immediates >= 2);
    assert!(opt_stats.skipped_folded_ops >= 4);

    // Both Load and Store must have folded into scale-8 indexed addressing modes.
    let indexed_ops: Vec<AirAddress> = opt_sel
        .blocks()
        .iter()
        .flat_map(|b| &b.ops)
        .filter_map(|op| match *op {
            AirOp::Load { addr, .. } | AirOp::Store { addr, .. } if addr.is_indexed() => Some(addr),
            _ => None,
        })
        .collect();
    assert_eq!(indexed_ops.len(), 2);
    assert!(matches!(
        indexed_ops[0],
        AirAddress::Index {
            scale: 8,
            offset: 0,
            ..
        }
    ));
    assert!(matches!(
        indexed_ops[1],
        AirAddress::Index {
            scale: 8,
            offset: 64,
            ..
        }
    ));

    // Under a 4-register GP palette, baseline spills loop constants/temps while
    // folded selection eliminates all GP spills in the loop!
    let base_alloc = base_sel.allocate_banks(&[0, 1, 2, 3], &[0, 1, 2]).unwrap();
    let opt_alloc = opt_sel.allocate_banks(&[0, 1, 2, 3], &[0, 1, 2]).unwrap();
    assert!(
        opt_alloc.gp.coloring.spills.len() < base_alloc.gp.coloring.spills.len(),
        "expected strictly fewer GP spills: opt={}, base={}",
        opt_alloc.gp.coloring.spills.len(),
        base_alloc.gp.coloring.spills.len()
    );
    assert!(opt_alloc.gp.coloring.spills.is_empty());

    // Bit-exact differential parity against B3 evaluator and baseline Air selection.
    let mut mem = [0u8; 128];
    for (i, val) in [1.25f64, -0.5, 3.0, 2.5].iter().enumerate() {
        mem[i * 8..(i + 1) * 8].copy_from_slice(&val.to_le_bytes());
    }
    for n in [0i64, 1, 4, 9] {
        let b3_out = eval_procedure_with_memory(&proc, &[0, n], &mem, 2_000).unwrap();
        let base_out = eval_air_selection_with_memory(&base_sel, &[0, n], &mem, 2_000).unwrap();
        let opt_out = eval_air_selection_with_memory(&opt_sel, &[0, n], &mem, 2_000).unwrap();
        assert!(b3_out.semantically_eq(&base_out));
        assert!(b3_out.semantically_eq(&opt_out));
    }
}

#[test]
fn b3_to_air_folds_immediates_in_arith_compare_checked_store_and_abi_calls() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let x = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());

    // Commutative Add/Mul/BitXor with constant on LHS, swapped Compare(10 < x),
    // CheckAdd(1, x), shift immediate, constant Store, and ABI call with immediate arg.
    let c5 = proc.add_const64(Origin::NONE, 5);
    let c10 = proc.add_const64(Origin::NONE, 10);
    let c1 = proc.add_const64(Origin::NONE, 1);
    let c2 = proc.add_const32(Origin::NONE, 2);
    let c77 = proc.add_const64(Origin::NONE, 77);
    let c_store = proc.add_const64(Origin::NONE, 0x1234);
    let big_const = proc.add_const64(Origin::NONE, 1i64 << 40);

    let id_x = proc.add_identity(Origin::NONE, x).unwrap();
    let add_lhs_const = proc.add_add(Origin::NONE, c5, id_x).unwrap();
    let sh = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, add_lhs_const, c2)
        .unwrap();
    let chk = proc
        .add_checked(Opcode::CheckAdd, Origin::NONE, c1, sh)
        .unwrap();
    let cmp_lhs_const = proc
        .add_compare(Opcode::LessThan, Origin::NONE, c10, chk)
        .unwrap();
    let sel_val = proc
        .add_select(Origin::NONE, cmp_lhs_const, c77, chk)
        .unwrap();
    let add_big = proc.add_add(Origin::NONE, sel_val, big_const).unwrap();
    let st = proc
        .add_store(
            Origin::NONE,
            c_store,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::TOP),
        )
        .unwrap();
    let call = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![add_big, c77],
            PatchpointMeta::call(19),
        )
        .unwrap();
    let nop = proc.add_nop(Origin::NONE);
    let dead_const = proc.add_const64(Origin::NONE, 999);
    let ret = proc.add_return(Origin::NONE, Some(call)).unwrap();

    for v in [
        x,
        base,
        c5,
        c10,
        c1,
        c2,
        c77,
        c_store,
        big_const,
        id_x,
        add_lhs_const,
        sh,
        chk,
        cmp_lhs_const,
        sel_val,
        add_big,
        st,
        call,
        nop,
        dead_const,
        ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let spec = [AirAbiCallSpec {
        patchpoint: call,
        callee: CCallee::tmp(Tmp::gp(12)),
        arguments: vec![CValue::Int64, CValue::Int64],
        result: CReturn::Value(CValue::Int64),
    }];

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &spec,
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &spec,
        AirSelectOptions::optimized(),
    )
    .unwrap();

    // Only `big_const` (does not fit signed imm32!) should emit MoveImm64.
    let imm64_moves: Vec<i64> = opt_sel
        .blocks()
        .iter()
        .flat_map(|b| &b.ops)
        .filter_map(|op| match *op {
            AirOp::MoveImm64 { value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(imm64_moves, vec![1i64 << 40]);

    // Compare(LessThan, 10, chk) swapped and fused into Select's AirCondition::Compare!
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Select {
                condition: AirCondition::Compare {
                    op: Opcode::GreaterThan,
                    rhs: AirOperand::Imm64(10),
                    ..
                },
                ..
            }
        )
    }));
    // CheckAdd(1, sh) commuted to CheckAdd(sh, Imm64(1)).
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::CheckedBinary {
                op: Opcode::CheckAdd,
                rhs: AirOperand::Imm64(1),
                ..
            }
        )
    }));
    // ABI call second argument folded as Imm64(77).
    assert_eq!(opt_sel.patchpoints()[0].args[1], AirOperand::Imm64(77));
    assert_eq!(opt_sel.stats().removed_nops, 1);
    assert_eq!(opt_sel.stats().propagated_identities, 1);
    assert!(opt_sel.stats().air_insts < base_sel.stats().air_insts);

    // Verify allocation across both GP and FP banks.
    opt_sel
        .allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 12, 13], &[0, 1, 2])
        .unwrap();

    // Differential check including normal, negative, and overflow paths.
    let mem = [0u8; 32];
    for probe in [-20i64, 0, 5, 100, i64::MAX / 4] {
        let b3 = eval_procedure_with_memory(&proc, &[probe, 0], &mem, 500).unwrap();
        let base_air = eval_air_selection_with_memory(&base_sel, &[probe, 0], &mem, 500).unwrap();
        let opt_air = eval_air_selection_with_memory(&opt_sel, &[probe, 0], &mem, 500).unwrap();
        assert!(
            b3.semantically_eq(&base_air),
            "baseline mismatch at {probe}"
        );
        assert!(b3.semantically_eq(&opt_air), "opt mismatch at {probe}");
    }
}

#[test]
fn b3_to_air_address_folding_handles_overflowing_displacements_safely() {
    // Displacement `i32::MAX + 8` does NOT fit in i32 and must NOT panic or mis-fold.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let huge_off = proc.add_const64(Origin::NONE, i64::from(i32::MAX));
    let ptr = proc.add_add(Origin::NONE, base, huge_off).unwrap();
    let load = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int64, 16, HeapRange::TOP),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(load)).unwrap();
    for v in [base, huge_off, ptr, load, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    // Base displacement overflow prevented constant-offset folding; Load stays at offset 16.
    assert!(sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Load {
                addr: AirAddress::Index {
                    scale: 1,
                    offset: 16,
                    ..
                } | AirAddress::Base { offset: 16, .. },
                ..
            }
        )
    }));

    let mem = [0u8; 32];
    let b3 = eval_procedure_with_memory(&proc, &[0], &mem, 200).unwrap();
    let air = eval_air_selection_with_memory(&sel, &[0], &mem, 200).unwrap();
    assert!(matches!(
        b3.termination,
        EvalTermination::Trapped {
            kind: TrapKind::MemoryOutOfBounds { .. },
            ..
        }
    ));
    assert!(b3.semantically_eq(&air));
}
