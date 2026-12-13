// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 checked side exits: Check predicates, checked
// arithmetic overflow, Air evaluator parity, and the live-value stackmaps the
// selector records at each exit.

use jsc_rs::b3::{
    AirCondition, AirOp, AirScalarType, AirSelectOptions, AirStackmapLocation, EvalTermination,
    Opcode, Origin, Procedure, Reg, TrapKind, WorkBudget, eval_air_selection, eval_procedure,
    select_b3_to_air, select_b3_to_air_with_options,
};

fn checked_procedure(opcode: Opcode) -> Procedure {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let lhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let rhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let value = proc.add_checked(opcode, Origin::NONE, lhs, rhs).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(value)).unwrap();
    for v in [lhs, rhs, value, ret] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc
}

type CheckedCase = (&'static str, Opcode, [i64; 2], [i64; 2], TrapKind);

#[test]
fn b3_to_air_checked_arithmetic_matches_b3_and_exits_on_overflow() {
    let cases: [CheckedCase; 3] = [
        (
            "add",
            Opcode::CheckAdd,
            [7, 5],
            [i64::MAX, 1],
            TrapKind::CheckAddOverflow,
        ),
        (
            "sub",
            Opcode::CheckSub,
            [7, 5],
            [i64::MIN, 1],
            TrapKind::CheckSubOverflow,
        ),
        (
            "mul",
            Opcode::CheckMul,
            [7, 5],
            [i64::MAX, 2],
            TrapKind::CheckMulOverflow,
        ),
    ];

    for (name, opcode, ok_args, overflow_args, expected) in cases {
        let mut proc = checked_procedure(opcode);
        let b3_ok = eval_procedure(&proc, &ok_args, 200).unwrap();
        let b3_overflow = eval_procedure(&proc, &overflow_args, 200).unwrap();
        assert!(
            matches!(
                b3_overflow.termination,
                EvalTermination::SideExit {
                    kind,
                    ..
                } if kind == expected
            ),
            "{name}: reference did not exit on overflow"
        );

        let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
        let air_ok = eval_air_selection(&sel, &ok_args, 200).unwrap();
        let air_overflow = eval_air_selection(&sel, &overflow_args, 200).unwrap();
        assert!(
            b3_ok.semantically_eq(&air_ok),
            "{name}: non-overflow result differed"
        );
        assert!(
            b3_overflow.semantically_eq(&air_overflow),
            "{name}: overflow exit differed"
        );

        let stackmaps = sel.stackmaps();
        assert_eq!(stackmaps.len(), 1, "{name}: one checked exit stackmap");
        assert!(!stackmaps[0].entries.is_empty(), "{name}: empty stackmap");
        for entry in &stackmaps[0].entries {
            assert_eq!(
                sel.tmp_of(entry.b3_value),
                Some(entry.tmp),
                "{name}: stackmap entry does not name the selected temporary"
            );
            assert_eq!(entry.ty, AirScalarType::Int64);
        }
        let allocation = sel
            .allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 10, 11], &[])
            .unwrap();
        let placed = sel.stackmap_with_allocation(&allocation, 0).unwrap();
        assert_eq!(placed.entries.len(), stackmaps[0].entries.len());
        assert!(
            placed
                .entries
                .iter()
                .all(|entry| { !matches!(entry.location, AirStackmapLocation::Unassigned) })
        );
    }
}

#[test]
fn b3_to_air_bare_check_exits_when_predicate_is_true() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let zero = proc.add_const64(Origin::NONE, 0);
    let predicate = proc
        .add_compare(Opcode::Equal, Origin::NONE, arg, zero)
        .unwrap();
    let check = proc.add_check(Origin::NONE, predicate).unwrap();
    let seven = proc.add_const64(Origin::NONE, 7);
    let ret = proc.add_return(Origin::NONE, Some(seven)).unwrap();
    for v in [arg, zero, predicate, check, seven, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3_exit = eval_procedure(&proc, &[0], 200).unwrap();
    assert!(matches!(
        b3_exit.termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));
    let b3_ok = eval_procedure(&proc, &[9], 200).unwrap();

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let air_exit = eval_air_selection(&sel, &[0], 200).unwrap();
    let air_ok = eval_air_selection(&sel, &[9], 200).unwrap();
    assert!(b3_exit.semantically_eq(&air_exit));
    assert!(b3_ok.semantically_eq(&air_ok));

    assert_eq!(sel.stackmaps().len(), 1);
    let stackmap = &sel.stackmaps()[0];
    assert_eq!(stackmap.block, entry);
    let op_index = stackmap.inst_index as usize;
    assert!(matches!(
        sel.blocks()[stackmap.air_block as usize].ops[op_index],
        AirOp::Check { stackmap: index, .. } if sel.stackmap(index) == Some(stackmap)
    ));
    assert!(
        stackmap.entries.iter().any(|entry| entry.b3_value == arg),
        "fused check preserves the live tested argument in its stackmap"
    );
    assert!(matches!(
        sel.blocks()[stackmap.air_block as usize].ops[op_index],
        AirOp::Check {
            condition: AirCondition::NonZero { invert: true, .. },
            ..
        }
    ));
    for entry in &stackmap.entries {
        assert_eq!(sel.tmp_of(entry.b3_value), Some(entry.tmp));
        assert!(matches!(
            entry.ty,
            AirScalarType::Int32 | AirScalarType::Int64
        ));
    }
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 10, 11], &[])
        .unwrap();

    // Baseline (unfused) selection materializes the Int32 predicate and tracks it in the stackmap.
    let base_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &[],
        AirSelectOptions::baseline(),
    )
    .unwrap();
    assert!(sel.stats().air_insts < base_sel.stats().air_insts);
    let base_sm = &base_sel.stackmaps()[0];
    assert!(
        base_sm
            .entries
            .iter()
            .any(|entry| entry.b3_value == predicate && entry.ty == AirScalarType::Int32),
        "unfused comparison predicate is tracked as a live Int32 at the check"
    );
    base_sel
        .allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 10, 11], &[])
        .unwrap();
}
