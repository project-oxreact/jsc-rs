// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for fused Branch/Check/Select condition lowering:
// Compare fusion (integer + floating-point EqualOrUnordered + swapped immediates),
// BitAnd/BitTest fusion, Equal/NotEqual-zero folding, constant/degenerate folding,
// multi-use and loop-invariant fusion boundaries, and differential verification.

use jsc_rs::b3::{
    AirCondition, AirOp, AirOperand, AirSelectOptions, EvalTermination, Opcode, Origin,
    PipelineConfig, Procedure, Reg, TrapKind, Type, WorkBudget, eval_air_selection, eval_procedure,
    optimize_procedure, select_b3_to_air, select_b3_to_air_with_options,
};

#[test]
fn b3_to_air_fuses_branch_compare_bittest_and_select_conditions() {
    // Entry: Branch((arg0 & 0x10) == 0) -> zero_branch / nonzero_branch
    // zero_branch: Check(arg1 < 0), then Select(10 < arg0, 100, arg1), Return
    // nonzero_branch: Branch(EqualOrUnordered(bitcast(arg0), itod(arg1))) -> fp_eq / fp_ne
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let zero_branch = proc.append_block();
    let nonzero_branch = proc.append_block();
    let fp_eq = proc.append_block();
    let fp_ne = proc.append_block();

    let arg0 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let arg1 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let mask = proc.add_const64(Origin::NONE, 0x10);
    let zero = proc.add_const64(Origin::NONE, 0);
    let masked = proc
        .add_binary(Opcode::BitAnd, false, Origin::NONE, arg0, mask)
        .unwrap();
    let is_clear = proc
        .add_compare(Opcode::Equal, Origin::NONE, masked, zero)
        .unwrap();
    let br0 = proc.add_branch(Origin::NONE, is_clear).unwrap();
    for v in [arg0, arg1, mask, zero, masked, is_clear, br0] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, zero_branch, nonzero_branch).unwrap();

    // zero_branch: fused Check(arg1 < 0) + fused Select(10 < arg0, 100, arg1)
    let neg_cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, arg1, zero)
        .unwrap();
    let chk = proc.add_check(Origin::NONE, neg_cmp).unwrap();
    let c10 = proc.add_const64(Origin::NONE, 10);
    let c100 = proc.add_const64(Origin::NONE, 100);
    let sel_cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, c10, arg0)
        .unwrap();
    let chosen = proc.add_select(Origin::NONE, sel_cmp, c100, arg1).unwrap();
    let ret_z = proc.add_return(Origin::NONE, Some(chosen)).unwrap();
    for v in [neg_cmp, chk, c10, c100, sel_cmp, chosen, ret_z] {
        proc.append_to_block(zero_branch, v).unwrap();
    }

    // nonzero_branch: fused floating-point Branch(EqualOrUnordered)
    let d0 = proc.add_bitwise_cast(Origin::NONE, arg0).unwrap();
    let d1 = proc.add_itod(Origin::NONE, arg1).unwrap();
    let fp_cmp = proc
        .add_compare(Opcode::EqualOrUnordered, Origin::NONE, d0, d1)
        .unwrap();
    let br_fp = proc.add_branch(Origin::NONE, fp_cmp).unwrap();
    for v in [d0, d1, fp_cmp, br_fp] {
        proc.append_to_block(nonzero_branch, v).unwrap();
    }
    proc.set_branch(nonzero_branch, fp_eq, fp_ne).unwrap();

    let c1 = proc.add_const64(Origin::NONE, 1);
    let r_eq = proc.add_return(Origin::NONE, Some(c1)).unwrap();
    proc.append_to_block(fp_eq, c1).unwrap();
    proc.append_to_block(fp_eq, r_eq).unwrap();

    let c2 = proc.add_const64(Origin::NONE, 2);
    let r_ne = proc.add_return(Origin::NONE, Some(c2)).unwrap();
    proc.append_to_block(fp_ne, c2).unwrap();
    proc.append_to_block(fp_ne, r_ne).unwrap();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();

    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &[],
        AirSelectOptions::baseline(),
    )
    .unwrap();
    let opt_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();

    // Zero standalone Compare or BitAnd instructions should remain in opt_sel!
    let standalone_compares = opt_sel
        .blocks()
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, AirOp::Compare { .. }))
        .count();
    assert_eq!(standalone_compares, 0);
    assert!(opt_sel.stats().fused_branches >= 2);
    assert_eq!(opt_sel.stats().fused_checks, 1);
    assert_eq!(opt_sel.stats().fused_selects, 1);
    assert!(opt_sel.stats().air_insts < base_sel.stats().air_insts);
    assert!(opt_sel.stats().gp_tmps < base_sel.stats().gp_tmps);

    // Check specific fused shapes (simplify_cfg inverted Equal(BitAnd, 0) into
    // Branch(BitAnd) with swapped targets, which Air fuses into BitTest).
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Branch {
                condition: AirCondition::BitTest {
                    rhs: AirOperand::Imm64(0x10),
                    invert: false,
                    ..
                },
                ..
            }
        )
    }));
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Check {
                condition: AirCondition::Compare {
                    op: Opcode::LessThan,
                    rhs: AirOperand::Imm64(0),
                    ..
                },
                ..
            }
        )
    }));
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Select {
                condition: AirCondition::Compare {
                    op: Opcode::GreaterThan,
                    rhs: AirOperand::Imm64(10),
                    ..
                },
                if_true: AirOperand::Imm64(100),
                ..
            }
        )
    }));
    assert!(opt_sel.blocks().iter().flat_map(|b| &b.ops).any(|op| {
        matches!(
            op,
            AirOp::Branch {
                condition: AirCondition::Compare {
                    op: Opcode::EqualOrUnordered,
                    ..
                },
                ..
            }
        )
    }));

    // Verify two-bank allocation and stackmap resolution.
    let alloc = opt_sel
        .allocate_banks(&[0, 1, 2, 3, 6, 7], &[0, 1, 2, 3])
        .unwrap();
    let sm = opt_sel.stackmap_with_allocation(&alloc, 0).unwrap();
    assert!(!sm.entries.is_empty());

    // Differential verification over normal, side-exit, bitmask, and NaN cases.
    let nan_with_bit4 = (f64::NAN.to_bits() | 0x10) as i64;
    let probes = [
        (0i64, 5i64),
        (0, -1),
        (20, 7),
        (20, -3),
        (0x10, 0),
        (nan_with_bit4, 3),
        ((3.0f64.to_bits() | 0x10) as i64, 3),
    ];
    for (a, b) in probes {
        let b3 = eval_procedure(&proc, &[a, b], 300).unwrap();
        let base_air = eval_air_selection(&base_sel, &[a, b], 300).unwrap();
        let opt_air = eval_air_selection(&opt_sel, &[a, b], 300).unwrap();
        assert!(b3.semantically_eq(&base_air), "base mismatch ({a}, {b})");
        assert!(b3.semantically_eq(&opt_air), "opt mismatch ({a}, {b})");
    }
}

#[test]
fn b3_to_air_folds_constant_checks_degenerate_branches_and_respects_multi_use_compares() {
    // Unoptimized procedure with:
    // - Check(Const32(0)) -> elided
    // - Multi-use Compare used by BOTH Select and Branch -> NOT duplicated!
    // - Select(cond, x, x) -> folded to Move
    // - Branch(cond, exit, exit) -> folded to Jump
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let exit = proc.append_block();

    let x = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let y = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let z32 = proc.add_const32(Origin::NONE, 0);
    let nop_chk = proc.add_check(Origin::NONE, z32).unwrap();
    let shared_cmp = proc
        .add_compare(Opcode::GreaterThan, Origin::NONE, x, y)
        .unwrap();
    let sel_same = proc.add_select(Origin::NONE, shared_cmp, x, x).unwrap();
    let sel_diff = proc.add_select(Origin::NONE, shared_cmp, x, y).unwrap();
    let br = proc.add_branch(Origin::NONE, shared_cmp).unwrap();
    for v in [x, y, z32, nop_chk, shared_cmp, sel_same, sel_diff, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let phi = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let up_l = proc.add_upsilon(Origin::NONE, sel_diff, Some(phi)).unwrap();
    let br_deg = proc.add_branch(Origin::NONE, shared_cmp).unwrap();
    for v in [up_l, br_deg] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_branch(left, exit, exit).unwrap();

    let up_r = proc.add_upsilon(Origin::NONE, sel_same, Some(phi)).unwrap();
    let jr = proc.add_jump(Origin::NONE);
    proc.append_to_block(right, up_r).unwrap();
    proc.append_to_block(right, jr).unwrap();
    proc.set_jump(right, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(phi)).unwrap();
    proc.append_to_block(exit, phi).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    // Check(0) was completely elided -> zero stackmaps.
    assert!(sel.stackmaps().is_empty());
    // Multi-use `shared_cmp` is materialized once (not duplicated across Select + Branch).
    let compare_count = sel
        .blocks()
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, AirOp::Compare { .. }))
        .count();
    assert_eq!(compare_count, 1);
    // Degenerate Branch(exit, exit) became Jump.
    assert!(matches!(
        sel.blocks()[sel.air_block_of(left).unwrap() as usize]
            .ops
            .last(),
        Some(AirOp::Jump { .. })
    ));

    sel.allocate_gp(&[0, 1, 2, 3, 6, 7]).unwrap();

    for (a, b) in [(-5i64, 3i64), (3, 3), (9, 2)] {
        let b3 = eval_procedure(&proc, &[a, b], 200).unwrap();
        let air = eval_air_selection(&sel, &[a, b], 200).unwrap();
        assert!(b3.semantically_eq(&air));
    }

    // Also verify Check(Const32(1)) folds to CheckAlwaysExit with live stackmap.
    let mut proc2 = Procedure::new();
    let b0 = proc2.append_block();
    let a0 = proc2.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let one32 = proc2.add_const32(Origin::NONE, 1);
    let always = proc2.add_check(Origin::NONE, one32).unwrap();
    let r0 = proc2.add_return(Origin::NONE, Some(a0)).unwrap();
    for v in [a0, one32, always, r0] {
        proc2.append_to_block(b0, v).unwrap();
    }
    let sel2 = select_b3_to_air(&mut proc2, WorkBudget::DEFAULT).unwrap();
    assert!(
        sel2.blocks()[0]
            .ops
            .iter()
            .any(|op| matches!(op, AirOp::CheckAlwaysExit { .. }))
    );
    assert_eq!(sel2.stackmaps().len(), 1);
    assert!(sel2.stackmaps()[0].entries.iter().any(|e| e.b3_value == a0));
    let b3_exit = eval_procedure(&proc2, &[42], 100).unwrap();
    let air_exit = eval_air_selection(&sel2, &[42], 100).unwrap();
    assert!(matches!(
        air_exit.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));
    assert!(b3_exit.semantically_eq(&air_exit));
}
