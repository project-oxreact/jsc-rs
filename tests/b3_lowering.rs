// SPDX-License-Identifier: BSD-3-Clause
//! Deterministic tests for the checked B3-to-Air lowering interface:
//! bijective stable block/value mappings, RPO layout, Phi/Upsilon shadow slot
//! contracts, Patchpoint liveness/scratch contracts, irreducibility reporting,
//! staleness checks, and invalid-IR rejection.

use jsc_rs::b3::{
    BlockId, Effects, HandleId, LowerBlockId, LoweringPlan, Opcode, Origin, PatchpointMeta,
    PipelineConfig, Procedure, Reg, Type, ValueError, ValueId, optimize_and_prepare_lowering,
};

fn finish_jump(proc: &mut Procedure, block: BlockId, target: BlockId) {
    let j = proc.add_jump(Origin::NONE);
    proc.append_to_block(block, j).unwrap();
    proc.set_jump(block, target).unwrap();
}

#[test]
fn optimize_and_prepare_lowering_freezes_loop_phi_slots_and_patchpoints() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();
    let dead_block = proc.append_block();

    let arg0 = proc.add_argument_reg(Origin::bytecode(1), Reg::gpr(0).unwrap());
    let n = proc.add_trunc(Origin::bytecode(2), arg0).unwrap();
    let zero = proc.add_const32(Origin::bytecode(3), 0);
    let one = proc.add_const32(Origin::bytecode(4), 1);
    let phi_i = proc.add_phi(Origin::bytecode(10), Type::Int32).unwrap();
    let up_init = proc
        .add_upsilon(Origin::bytecode(5), zero, Some(phi_i))
        .unwrap();
    let dead_val = proc.add_add(Origin::bytecode(6), n, zero).unwrap();
    for v in [arg0, n, zero, one, dead_val, up_init] {
        proc.append_to_block(entry, v).unwrap();
    }
    finish_jump(&mut proc, entry, header);

    let cond = proc
        .add_compare(Opcode::LessThan, Origin::bytecode(11), phi_i, n)
        .unwrap();
    let br = proc.add_branch(Origin::bytecode(12), cond).unwrap();
    for v in [phi_i, cond, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let pp_meta = PatchpointMeta::with_effects(77, Effects::for_call(), 2, 1);
    let pp = proc
        .add_patchpoint(Origin::bytecode(20), Type::Void, vec![phi_i, n], pp_meta)
        .unwrap();
    let next_i = proc.add_add(Origin::bytecode(21), phi_i, one).unwrap();
    let up_back = proc
        .add_upsilon(Origin::bytecode(22), next_i, Some(phi_i))
        .unwrap();
    for v in [pp, next_i, up_back] {
        proc.append_to_block(body, v).unwrap();
    }
    finish_jump(&mut proc, body, header);

    let ret = proc.add_return(Origin::bytecode(30), Some(phi_i)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    // Unreachable dead block pruned during pipeline.
    let dc = proc.add_const32(Origin::NONE, 99);
    let dr = proc.add_return(Origin::NONE, Some(dc)).unwrap();
    proc.append_to_block(dead_block, dc).unwrap();
    proc.append_to_block(dead_block, dr).unwrap();

    let (report, plan) = optimize_and_prepare_lowering(&mut proc, PipelineConfig::o2()).unwrap();
    assert_eq!(report.blocks_before, 5);
    assert_eq!(report.blocks_after, 4);
    assert!(plan.is_reducible());
    assert!(!plan.is_stale(&proc));
    assert_eq!(plan.require_fresh(&proc), Ok(()));
    assert_eq!(plan.blocks().len(), 4);

    // Bijective block mapping in RPO order: entry(0), header(1), body(2), exit(3).
    for (idx, &b) in [entry, header, body, exit].iter().enumerate() {
        let lb = plan.map_block(b).unwrap().expect("reachable block mapped");
        assert_eq!(lb, LowerBlockId(idx as u32));
        assert_eq!(plan.b3_block_for(lb), Some(b));
    }
    assert_eq!(
        plan.map_block(dead_block),
        Ok(None),
        "removed block unmapped"
    );
    assert_eq!(
        plan.map_value(dead_val),
        Ok(None),
        "DCE-removed value unmapped"
    );

    // Loop metadata and dominators preserved on LowerBlock.
    let l_header = &plan.blocks()[1];
    let l_body = &plan.blocks()[2];
    let l_exit = &plan.blocks()[3];
    assert_eq!(l_header.idom, Some(LowerBlockId(0)));
    assert!(l_header.is_loop_header);
    assert_eq!(l_header.loop_depth, 1);
    assert_eq!(l_body.loop_depth, 1);
    assert_eq!(l_exit.loop_depth, 0);

    // Phi and both Upsilons share the exact same PhiSlotId.
    assert_eq!(plan.phi_slots().len(), 1);
    let phi_lv = plan.map_value(phi_i).unwrap().unwrap();
    let up_init_lv = plan.map_value(up_init).unwrap().unwrap();
    let up_back_lv = plan.map_value(up_back).unwrap().unwrap();
    let slot = plan.op(phi_lv).unwrap().phi_slot.unwrap();
    assert_eq!(plan.op(up_init_lv).unwrap().phi_slot, Some(slot));
    assert_eq!(plan.op(up_back_lv).unwrap().phi_slot, Some(slot));
    assert_eq!(plan.phi_slots()[0], (slot, phi_lv, Type::Int32));

    // Patchpoint contract carries tag, effects, live_children, and scratch counts.
    let pp_lv = plan.map_value(pp).unwrap().unwrap();
    let pp_op = plan.op(pp_lv).unwrap();
    assert_eq!(pp_op.origin, Origin::bytecode(20));
    let contract = pp_op.patchpoint.as_ref().expect("patchpoint contract");
    assert_eq!(contract.tag, 77);
    assert_eq!(contract.effects, Effects::for_call());
    assert_eq!(contract.num_gp_scratch_registers, 2);
    assert_eq!(contract.num_fp_scratch_registers, 1);
    let n_lv = plan.map_value(n).unwrap().unwrap();
    assert_eq!(contract.live_children, vec![phi_lv, n_lv]);

    // Out-of-range lookups return OutOfRange.
    let bogus_b = BlockId::new(99);
    let bogus_v = ValueId::new(999);
    assert_eq!(
        plan.map_block(bogus_b),
        Err(ValueError::OutOfRange {
            id: HandleId::Block(bogus_b)
        })
    );
    assert_eq!(
        plan.map_value(bogus_v),
        Err(ValueError::OutOfRange {
            id: HandleId::Value(bogus_v)
        })
    );

    // Mutating the procedure invalidates the frozen lowering plan.
    proc.invalidate_cfg();
    assert!(plan.is_stale(&proc));
    assert!(matches!(
        plan.require_fresh(&proc),
        Err(ValueError::StaleAnalysis { .. })
    ));
}

#[test]
fn lowering_plan_preserves_irreducible_flag_and_rejects_invalid_ir() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let a = proc.append_block();
    let b = proc.append_block();
    let exit = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let br0 = proc.add_branch(Origin::NONE, arg).unwrap();
    proc.append_to_block(entry, arg).unwrap();
    proc.append_to_block(entry, br0).unwrap();
    proc.set_branch(entry, a, b).unwrap();

    let bra = proc.add_branch(Origin::NONE, arg).unwrap();
    proc.append_to_block(a, bra).unwrap();
    proc.set_branch(a, b, exit).unwrap();

    let brb = proc.add_branch(Origin::NONE, arg).unwrap();
    proc.append_to_block(b, brb).unwrap();
    proc.set_branch(b, a, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(arg)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let plan = LoweringPlan::build(&mut proc).unwrap();
    assert!(!plan.is_reducible());
    assert_eq!(plan.blocks().len(), 4);

    // Invalid procedure is rejected before building a lowering plan.
    let mut bad = Procedure::new();
    let b0 = bad.append_block();
    let phi = bad.add_phi(Origin::NONE, Type::Int32).unwrap();
    let r = bad.add_return(Origin::NONE, Some(phi)).unwrap();
    bad.append_to_block(b0, phi).unwrap();
    bad.append_to_block(b0, r).unwrap();
    assert!(matches!(
        LoweringPlan::build(&mut bad),
        Err(ValueError::Validation { .. })
    ));
}
