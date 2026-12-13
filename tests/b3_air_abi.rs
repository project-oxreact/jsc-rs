// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for selecting B3 patchpoints as scalar SysV ABI calls,
// including argument placement, split pair results, fixed-register
// precoloring, call-aware liveness, and two-bank allocation.

use jsc_rs::air::{CCallee, CReturn, CValue, Tmp};
use jsc_rs::b3::{
    AirAbiCallSpec, Opcode, Origin, PatchpointMeta, Procedure, Reg, Type, ValueError, WorkBudget,
    eval_air_selection, eval_procedure, select_b3_to_air_with_abi_calls,
};

#[test]
fn b3_to_air_selects_scalar_abi_call_with_register_allocation() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let lhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let rhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let patch = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![lhs, rhs],
            PatchpointMeta::call(77),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(patch)).unwrap();
    for v in [lhs, rhs, patch, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[3, 4], 200).unwrap();
    let sel = select_b3_to_air_with_abi_calls(
        &mut proc,
        WorkBudget::DEFAULT,
        &[AirAbiCallSpec {
            patchpoint: patch,
            callee: CCallee::tmp(Tmp::gp(12)),
            arguments: vec![CValue::Int64, CValue::Int64],
            result: CReturn::Value(CValue::Int64),
        }],
    )
    .unwrap();
    let air = eval_air_selection(&sel, &[3, 4], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    assert_eq!(sel.abi_calls().len(), 1);
    assert_eq!(sel.abi_calls()[0].b3_value, patch);
    assert_eq!(sel.patchpoints().len(), 1);
    assert!(sel.stackmap(sel.patchpoints()[0].stackmap).is_some());
    // The callee and the scalar call defs/clobbers are fixed registers.
    assert!(sel.precolored_gprs().contains_key(&Tmp::gp(12)));
    assert!(sel.precolored_gprs().contains_key(&Tmp::gp(0)));
    assert!(sel.precolored_gprs().contains_key(&Tmp::gp(1)));
    assert!(sel.precolored_fprs().contains_key(&Tmp::fp(0)));
    let call_inst = sel
        .code()
        .blocks
        .iter()
        .flat_map(|block| &block.insts)
        .find(|inst| inst.late_clobbers.contains(&Tmp::gp(10)))
        .expect("selected code contains the ABI call patch");
    assert!(!call_inst.coalescable_move);
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 12, 13], &[0, 1, 2, 3])
        .unwrap();
}

#[test]
fn b3_to_air_selects_pair_abi_call_results() {
    let mut proc = Procedure::new();
    let ty = proc.add_tuple(vec![Type::Int64, Type::Int64]).unwrap();
    let entry = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let patch = proc
        .add_patchpoint(Origin::NONE, ty, vec![arg], PatchpointMeta::call(12))
        .unwrap();
    let first = proc.add_extract(Origin::NONE, patch, 0).unwrap();
    let second = proc.add_extract(Origin::NONE, patch, 1).unwrap();
    let sum = proc.add_add(Origin::NONE, first, second).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [arg, patch, first, second, sum, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[9], 200).unwrap();
    let sel = select_b3_to_air_with_abi_calls(
        &mut proc,
        WorkBudget::DEFAULT,
        &[AirAbiCallSpec {
            patchpoint: patch,
            callee: CCallee::tmp(Tmp::gp(12)),
            arguments: vec![CValue::Int64],
            result: CReturn::Pair(CValue::Int64, CValue::Int64),
        }],
    )
    .unwrap();
    let air = eval_air_selection(&sel, &[9], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    let group = sel.tuple_group_of(patch).unwrap();
    assert_eq!(sel.tuple_value(group).unwrap().tmps.len(), 2);
    assert_eq!(sel.abi_calls().len(), 1);
    assert!(sel.patchpoints()[0].result_is_tuple);
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9, 12], &[0, 1, 2])
        .unwrap();
}

#[test]
fn b3_to_air_rejects_bad_abi_call_specs() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let patch = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![arg],
            PatchpointMeta::call(1),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(patch)).unwrap();
    for v in [arg, patch, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    // Wrong argument C type.
    assert!(matches!(
        select_b3_to_air_with_abi_calls(
            &mut proc,
            WorkBudget::DEFAULT,
            &[AirAbiCallSpec {
                patchpoint: patch,
                callee: CCallee::tmp(Tmp::gp(12)),
                arguments: vec![CValue::Double],
                result: CReturn::Value(CValue::Int64),
            }],
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Patchpoint,
            ..
        })
    ));

    // Wrong argument count.
    assert!(matches!(
        select_b3_to_air_with_abi_calls(
            &mut proc,
            WorkBudget::DEFAULT,
            &[AirAbiCallSpec {
                patchpoint: patch,
                callee: CCallee::tmp(Tmp::gp(12)),
                arguments: vec![],
                result: CReturn::Value(CValue::Int64),
            }],
        ),
        Err(ValueError::BadChildCount {
            opcode: Opcode::Patchpoint,
            ..
        })
    ));

    // Wrong result type.
    assert!(matches!(
        select_b3_to_air_with_abi_calls(
            &mut proc,
            WorkBudget::DEFAULT,
            &[AirAbiCallSpec {
                patchpoint: patch,
                callee: CCallee::tmp(Tmp::gp(12)),
                arguments: vec![CValue::Int64],
                result: CReturn::Value(CValue::Double),
            }],
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Patchpoint,
            ..
        })
    ));

    // Duplicate specifications for one patchpoint.
    assert!(matches!(
        select_b3_to_air_with_abi_calls(
            &mut proc,
            WorkBudget::DEFAULT,
            &[
                AirAbiCallSpec {
                    patchpoint: patch,
                    callee: CCallee::tmp(Tmp::gp(12)),
                    arguments: vec![CValue::Int64],
                    result: CReturn::Value(CValue::Int64),
                },
                AirAbiCallSpec {
                    patchpoint: patch,
                    callee: CCallee::tmp(Tmp::gp(13)),
                    arguments: vec![CValue::Int64],
                    result: CReturn::Value(CValue::Int64),
                },
            ],
        ),
        Err(ValueError::Validation { .. })
    ));
}
