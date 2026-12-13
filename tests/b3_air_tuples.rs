// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 tuple splitting and opaque patchpoint selection:
// BottomTuple/Extract, tuple Phi/Upsilon, deterministic patchpoint results,
// patchpoint stackmaps, and Air allocation over split temporaries.

use jsc_rs::b3::{
    AirOp, Opcode, Origin, PatchpointMeta, Procedure, Reg, Type, WorkBudget, eval_air_selection,
    eval_procedure, select_b3_to_air,
};

#[test]
fn b3_to_air_splits_bottom_tuple_and_extract() {
    let mut proc = Procedure::new();
    let ty = proc.add_tuple(vec![Type::Int64, Type::Double]).unwrap();
    let entry = proc.append_block();
    let bottom = proc.add_bottom_tuple(Origin::NONE, ty).unwrap();
    let elem_i = proc.add_extract(Origin::NONE, bottom, 0).unwrap();
    let elem_d = proc.add_extract(Origin::NONE, bottom, 1).unwrap();
    let five = proc.add_const64(Origin::NONE, 5);
    let sum = proc.add_add(Origin::NONE, elem_i, five).unwrap();
    let wide = proc.add_itod(Origin::NONE, sum).unwrap();
    let combined = proc.add_add(Origin::NONE, wide, elem_d).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(combined)).unwrap();
    for v in [bottom, elem_i, elem_d, five, sum, wide, combined, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[], 200).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let air = eval_air_selection(&sel, &[], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    let tmps = sel.tuple_tmps_of(bottom).unwrap();
    assert_eq!(tmps.len(), 2);
    assert_eq!(
        sel.tuple_value(sel.tuple_group_of(bottom).unwrap())
            .unwrap()
            .tys,
        [
            jsc_rs::b3::AirScalarType::Int64,
            jsc_rs::b3::AirScalarType::Double
        ]
    );
    assert!(sel.tmp_of(elem_i).is_some());
    assert!(sel.tmp_of(elem_d).is_some());
    let extract_sources: Vec<_> = sel
        .blocks()
        .iter()
        .flat_map(|block| &block.ops)
        .filter_map(|op| match op {
            AirOp::Extract { src, .. } => Some(*src),
            _ => None,
        })
        .collect();
    assert_eq!(extract_sources, tmps);
    assert!(sel.blocks().iter().any(|block| {
        block
            .ops
            .iter()
            .any(|op| matches!(op, AirOp::BottomTuple { .. }))
    }));
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9], &[0, 1, 2, 3])
        .unwrap();
}

#[test]
fn b3_to_air_splits_tuple_phi_and_upsilon() {
    let mut proc = Procedure::new();
    let ty = proc.add_tuple(vec![Type::Int64, Type::Int64]).unwrap();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();

    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    proc.append_to_block(entry, cond).unwrap();
    proc.append_to_block(entry, br).unwrap();
    proc.set_branch(entry, left, right).unwrap();

    let phi = proc.add_phi(Origin::NONE, ty).unwrap();
    let l_bottom = proc.add_bottom_tuple(Origin::NONE, ty).unwrap();
    let l_up = proc.add_upsilon(Origin::NONE, l_bottom, Some(phi)).unwrap();
    let l_jump = proc.add_jump(Origin::NONE);
    for v in [l_bottom, l_up, l_jump] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, join).unwrap();

    let seven = proc.add_const64(Origin::NONE, 7);
    let r_tuple = proc.add_bottom_tuple(Origin::NONE, ty).unwrap();
    let r_up = proc.add_upsilon(Origin::NONE, r_tuple, Some(phi)).unwrap();
    let r_jump = proc.add_jump(Origin::NONE);
    for v in [seven, r_tuple, r_up, r_jump] {
        proc.append_to_block(right, v).unwrap();
    }
    proc.set_jump(right, join).unwrap();

    let join_elem = proc.add_extract(Origin::NONE, phi, 0).unwrap();
    let join_ret = proc.add_return(Origin::NONE, Some(join_elem)).unwrap();
    for v in [phi, join_elem, join_ret] {
        proc.append_to_block(join, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[1], 200).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let air = eval_air_selection(&sel, &[1], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    assert_eq!(sel.tuple_tmps_of(phi).unwrap().len(), 2);
    assert!(sel.phi_shadow_tmp_of(phi).is_none());
    assert!(sel.blocks().iter().any(|block| {
        block
            .ops
            .iter()
            .any(|op| matches!(op, AirOp::TuplePhiRead { .. }))
    }));
    assert!(sel.blocks().iter().any(|block| {
        block
            .ops
            .iter()
            .any(|op| matches!(op, AirOp::TupleUpsilon { .. }))
    }));
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9], &[]).unwrap();
}

#[test]
fn b3_to_air_selects_patchpoints_and_records_stackmaps() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let lhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let rhs = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let patch = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![lhs, rhs],
            PatchpointMeta::call(42),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(patch)).unwrap();
    for v in [lhs, rhs, patch, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[3, 4], 200).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let air = eval_air_selection(&sel, &[3, 4], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    let patchpoints = sel.patchpoints();
    assert_eq!(patchpoints.len(), 1);
    assert_eq!(patchpoints[0].tag, 42);
    assert!(patchpoints[0].must_execute);
    assert_eq!(patchpoints[0].args.len(), 2);
    assert!(patchpoints[0].result.is_some());
    assert!(!patchpoints[0].result_is_tuple);
    let stackmap = sel.stackmap(patchpoints[0].stackmap).unwrap();
    assert!(!stackmap.entries.is_empty());
    for entry in &stackmap.entries {
        assert_eq!(sel.tmp_of(entry.b3_value), Some(entry.tmp));
    }
    assert!(sel.blocks().iter().any(|block| {
        block
            .ops
            .iter()
            .any(|op| matches!(op, AirOp::Patchpoint { .. }))
    }));
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9], &[]).unwrap();
}

#[test]
fn b3_to_air_splits_tuple_patchpoint_results() {
    let mut proc = Procedure::new();
    let ty = proc
        .add_tuple(vec![Type::Int32, Type::Int64, Type::Double])
        .unwrap();
    let entry = proc.append_block();
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let patch = proc
        .add_patchpoint(
            Origin::NONE,
            ty,
            vec![arg],
            PatchpointMeta::with_effects(9, jsc_rs::b3::Effects::for_call(), 1, 0),
        )
        .unwrap();
    let first = proc.add_extract(Origin::NONE, patch, 0).unwrap();
    let second = proc.add_extract(Origin::NONE, patch, 1).unwrap();
    let wide = proc.add_sext32(Origin::NONE, first).unwrap();
    let sum = proc.add_add(Origin::NONE, wide, second).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [arg, patch, first, second, wide, sum, ret] {
        proc.append_to_block(entry, v).unwrap();
    }

    let b3 = eval_procedure(&proc, &[11], 200).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let air = eval_air_selection(&sel, &[11], 200).unwrap();
    assert!(b3.semantically_eq(&air));

    let patchpoints = sel.patchpoints();
    assert_eq!(patchpoints.len(), 1);
    assert_eq!(patchpoints[0].result, sel.tuple_group_of(patch));
    let group = sel.tuple_group_of(patch).unwrap();
    assert_eq!(sel.tuple_value(group).unwrap().tmps.len(), 3);
    assert_eq!(patchpoints[0].num_gp_scratch_registers, 1);
    assert!(sel.stackmap(patchpoints[0].stackmap).is_some());
    sel.allocate_banks(&[0, 1, 2, 3, 6, 7, 8, 9], &[0, 1, 2, 3])
        .unwrap();
}

#[test]
fn b3_to_air_rejects_unlowered_tuple_patchpoint_arguments() {
    let mut proc = Procedure::new();
    let ty = proc.add_tuple(vec![Type::Int32, Type::Int32]).unwrap();
    let entry = proc.append_block();
    let bottom = proc.add_bottom_tuple(Origin::NONE, ty).unwrap();
    let patch = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Int64,
            vec![bottom],
            PatchpointMeta::call(1),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(patch)).unwrap();
    for v in [bottom, patch, ret] {
        proc.append_to_block(entry, v).unwrap();
    }
    assert!(matches!(
        select_b3_to_air(&mut proc, WorkBudget::DEFAULT),
        Err(jsc_rs::b3::ValueError::UnsupportedOpcode {
            opcode: Opcode::Patchpoint,
            ..
        })
    ));
}
