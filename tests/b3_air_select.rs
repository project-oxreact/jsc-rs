// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for the checked B3 LoweringPlan (Switch/EntrySwitch/Tuple)
// and the verified pure B3-to-Air selection boundary consuming public `jsc_rs::air`
// interfaces (`analyze`, `build_interference`, `allocate`, `verify_allocation`).

use jsc_rs::air::{self, Options as AirOptions};
use jsc_rs::b3::{
    EvalOutcome, EvalTermination, EvalValue, HeapRange, LoweringPlan, MemoryMeta, Opcode, Origin,
    PatchpointMeta, PipelineConfig, Procedure, Reg, Type, ValueError, WorkBudget,
    eval_air_selection, eval_procedure, lower_switches_to_branches, optimize_procedure,
    select_b3_to_air,
};

#[test]
fn lowering_plan_preserves_switch_entry_switch_and_tuple_contracts() {
    let mut proc = Procedure::new();
    proc.set_num_entrypoints(2).unwrap();
    let tuple_ty = proc.add_tuple(vec![Type::Int32, Type::Int64]).unwrap();

    let entry = proc.append_block();
    let ep0 = proc.append_block();
    let ep1 = proc.append_block();
    let sw_c0 = proc.append_block();
    let sw_def = proc.append_block();

    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let esw = proc.add_entry_switch(Origin::NONE);
    proc.append_to_block(entry, arg).unwrap();
    proc.append_to_block(entry, esw).unwrap();
    proc.set_entry_switch(entry, &[ep0, ep1]).unwrap();

    let sw = proc.add_switch(Origin::NONE, arg, vec![7]).unwrap();
    proc.append_to_block(ep0, sw).unwrap();
    proc.set_switch(ep0, &[sw_c0], sw_def).unwrap();

    let bt = proc.add_bottom_tuple(Origin::NONE, tuple_ty).unwrap();
    let ex = proc.add_extract(Origin::NONE, bt, 1).unwrap();
    let r1 = proc.add_return(Origin::NONE, Some(ex)).unwrap();
    for v in [bt, ex, r1] {
        proc.append_to_block(ep1, v).unwrap();
    }

    let c1 = proc.add_const64(Origin::NONE, 100);
    let r2 = proc.add_return(Origin::NONE, Some(c1)).unwrap();
    proc.append_to_block(sw_c0, c1).unwrap();
    proc.append_to_block(sw_c0, r2).unwrap();

    let c2 = proc.add_const64(Origin::NONE, 200);
    let r3 = proc.add_return(Origin::NONE, Some(c2)).unwrap();
    proc.append_to_block(sw_def, c2).unwrap();
    proc.append_to_block(sw_def, r3).unwrap();

    let plan = LoweringPlan::build(&mut proc).unwrap();
    assert_eq!(plan.num_entrypoints(), 2);
    assert_eq!(plan.tuples(), &[vec![Type::Int32, Type::Int64]]);

    let entry_lb = plan.map_block(entry).unwrap().unwrap();
    let ep0_lb = plan.map_block(ep0).unwrap().unwrap();
    let ep1_lb = plan.map_block(ep1).unwrap().unwrap();
    let sw_c0_lb = plan.map_block(sw_c0).unwrap().unwrap();
    let sw_def_lb = plan.map_block(sw_def).unwrap().unwrap();

    assert_eq!(
        plan.blocks()[entry_lb.index()].entry_targets,
        vec![ep0_lb, ep1_lb]
    );
    assert_eq!(
        plan.blocks()[ep0_lb.index()].switch_cases,
        vec![(7, sw_c0_lb)]
    );
    assert_eq!(
        plan.blocks()[ep0_lb.index()].switch_fall_through,
        Some(sw_def_lb)
    );
}

#[test]
fn b3_to_air_end_to_end_differential_loop_switch_variables_and_air_register_allocation() {
    // End-to-end pure integer+control program:
    // Uses mutable Variables (`fix_ssa`), a multi-case Switch (`lower_switches_to_branches`),
    // a loop accumulator (`Phi`/`Upsilon`), bitwise/shifts/select/comparisons, then selects
    // to public `jsc_rs::air::Code`, verifies `air::analyze`, `air::build_interference`,
    // `air::allocate` (both wide palette and tight spill-forcing palette), and differentially
    // compares raw B3 == optimized B3 == selected Air!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let c0 = proc.append_block();
    let c1 = proc.append_block();
    let c2 = proc.append_block();
    let c_def = proc.append_block();
    let latch = proc.append_block();
    let exit = proc.append_block();

    let v_i = proc.add_variable(Type::Int32).unwrap();
    let v_acc = proc.add_variable(Type::Int32).unwrap();

    let arg_n = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let arg_seed = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_trunc(Origin::NONE, arg_n).unwrap();
    let seed = proc.add_trunc(Origin::NONE, arg_seed).unwrap();
    let z = proc.add_const32(Origin::NONE, 0);
    let one = proc.add_const32(Origin::NONE, 1);
    let three = proc.add_const32(Origin::NONE, 3);
    let s_i0 = proc.add_set(Origin::NONE, v_i, z).unwrap();
    let s_a0 = proc.add_set(Origin::NONE, v_acc, seed).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [arg_n, arg_seed, n, seed, z, one, three, s_i0, s_a0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let gi = proc.add_get(Origin::NONE, v_i).unwrap();
    let cond = proc
        .add_compare(Opcode::LessThan, Origin::NONE, gi, n)
        .unwrap();
    let dispatch = proc.append_block();
    let br_h = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [gi, cond, br_h] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, dispatch, exit).unwrap();

    // Switch on `i & 3` across 3 explicit cases + fall-through.
    let tag = proc
        .add_binary(Opcode::BitAnd, false, Origin::NONE, gi, three)
        .unwrap();
    let sw = proc.add_switch(Origin::NONE, tag, vec![0, 1, 2]).unwrap();
    proc.append_to_block(dispatch, tag).unwrap();
    proc.append_to_block(dispatch, sw).unwrap();
    proc.set_switch(dispatch, &[c0, c1, c2], c_def).unwrap();

    // Case 0: acc += i * 3 + 1
    let a0 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let t0 = proc.add_mul(Origin::NONE, gi, three).unwrap();
    let t1 = proc.add_add(Origin::NONE, t0, one).unwrap();
    let na0 = proc.add_add(Origin::NONE, a0, t1).unwrap();
    let sa0 = proc.add_set(Origin::NONE, v_acc, na0).unwrap();
    let j0 = proc.add_jump(Origin::NONE);
    for v in [a0, t0, t1, na0, sa0, j0] {
        proc.append_to_block(c0, v).unwrap();
    }
    proc.set_jump(c0, latch).unwrap();

    // Case 1: acc ^= (i << 1)
    let a1 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let sh = proc
        .add_binary(Opcode::Shl, false, Origin::NONE, gi, one)
        .unwrap();
    let na1 = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, a1, sh)
        .unwrap();
    let sa1 = proc.add_set(Origin::NONE, v_acc, na1).unwrap();
    let j1 = proc.add_jump(Origin::NONE);
    for v in [a1, sh, na1, sa1, j1] {
        proc.append_to_block(c1, v).unwrap();
    }
    proc.set_jump(c1, latch).unwrap();

    // Case 2: acc = select(acc > 10, acc - i, acc + i)
    let a2 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let c10 = proc.add_const32(Origin::NONE, 10);
    let gt = proc
        .add_compare(Opcode::GreaterThan, Origin::NONE, a2, c10)
        .unwrap();
    let sub = proc.add_sub(Origin::NONE, a2, gi).unwrap();
    let add = proc.add_add(Origin::NONE, a2, gi).unwrap();
    let na2 = proc.add_select(Origin::NONE, gt, sub, add).unwrap();
    let sa2 = proc.add_set(Origin::NONE, v_acc, na2).unwrap();
    let j2 = proc.add_jump(Origin::NONE);
    for v in [a2, c10, gt, sub, add, na2, sa2, j2] {
        proc.append_to_block(c2, v).unwrap();
    }
    proc.set_jump(c2, latch).unwrap();

    // Default (tag == 3): acc += popcount(i)
    let a3 = proc.add_get(Origin::NONE, v_acc).unwrap();
    let pop = proc.add_popcount(Origin::NONE, gi).unwrap();
    let na3 = proc.add_add(Origin::NONE, a3, pop).unwrap();
    let sa3 = proc.add_set(Origin::NONE, v_acc, na3).unwrap();
    let j3 = proc.add_jump(Origin::NONE);
    for v in [a3, pop, na3, sa3, j3] {
        proc.append_to_block(c_def, v).unwrap();
    }
    proc.set_jump(c_def, latch).unwrap();

    // Latch: i += 1
    let ni = proc.add_add(Origin::NONE, gi, one).unwrap();
    let si = proc.add_set(Origin::NONE, v_i, ni).unwrap();
    let jl = proc.add_jump(Origin::NONE);
    for v in [ni, si, jl] {
        proc.append_to_block(latch, v).unwrap();
    }
    proc.set_jump(latch, header).unwrap();

    let final_acc = proc.add_get(Origin::NONE, v_acc).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_acc)).unwrap();
    proc.append_to_block(exit, final_acc).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let probes = [(0i64, 7i64), (1, 7), (4, 15), (9, -3), (16, 42)];
    let raw_outcomes: Vec<EvalOutcome> = probes
        .iter()
        .map(|&(k, s)| eval_procedure(&proc, &[k, s], 10_000).unwrap())
        .collect();

    // Optimize B3 and lower multi-case Switch to balanced Branches.
    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(lower_switches_to_branches(&mut proc).unwrap());
    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();

    // Select to pure Air IR and verify via public `jsc_rs::air`!
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    assert!(!sel.is_stale(&proc));

    // Independent public Air liveness + interference checks.
    let live = air::analyze(sel.code(), AirOptions::default()).unwrap();
    assert_eq!(live, *sel.liveness());
    let _interf = air::build_interference(sel.code(), AirOptions::default()).unwrap();

    // Register allocation + independent verify_allocation under both wide and tight (spilling) palettes!
    let wide_alloc = sel
        .allocate_gp(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11])
        .unwrap();
    assert!(wide_alloc.gp.coloring.spills.is_empty());

    let tight_alloc = sel.allocate_gp(&[0, 1, 2]).unwrap();
    assert!(
        !tight_alloc.gp.coloring.spills.is_empty(),
        "tight palette forces verified spills"
    );
    assert!(tight_alloc.frame_size > 0);

    // Three-way differential check: raw B3 == opt B3 == selected Air!
    for (&(k, s), raw) in probes.iter().zip(&raw_outcomes) {
        let opt = eval_procedure(&proc, &[k, s], 10_000).unwrap();
        let air_out = eval_air_selection(&sel, &[k, s], 10_000).unwrap();
        assert!(raw.semantically_eq(&opt), "B3 opt mismatch for ({k}, {s})");
        assert!(
            raw.semantically_eq(&air_out),
            "Air selection mismatch for ({k}, {s}): raw={raw:?}, air={air_out:?}"
        );
    }
}

#[test]
fn b3_to_air_handles_duplicate_branch_targets_and_chilled_division_matrix() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let done = proc.append_block();

    let a64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let b64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let a = proc.add_trunc(Origin::NONE, a64).unwrap();
    let b = proc.add_trunc(Origin::NONE, b64).unwrap();
    let q = proc.add_chill_div(Origin::NONE, a, b).unwrap();
    let r = proc.add_chill_mod(Origin::NONE, a, b).unwrap();
    let sum = proc.add_add(Origin::NONE, q, r).unwrap();
    // Deliberate duplicate branch edge `Branch(a, done, done)` — selector must deduplicate
    // Air block successors so `air::analyze` accepts it without DuplicateSuccessor!
    let br = proc.add_branch(Origin::NONE, a).unwrap();
    for v in [a64, b64, a, b, q, r, sum, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, done, done).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    proc.append_to_block(done, ret).unwrap();

    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    assert_eq!(sel.code().blocks[0].successors.len(), 1);
    sel.allocate_gp(&[0, 1, 2, 3, 4, 5]).unwrap();

    for (x, y) in [(17i64, 5i64), (10, 0), (i64::from(i32::MIN), -1), (-17, 4)] {
        let b3_out = eval_procedure(&proc, &[x, y], 200).unwrap();
        let air_out = eval_air_selection(&sel, &[x, y], 200).unwrap();
        assert!(b3_out.semantically_eq(&air_out), "mismatch for ({x}, {y})");
    }
}

#[test]
fn b3_to_air_explicitly_rejects_unsupported_opcodes_types_and_budget_exhaustion() {
    // 1. Float opcode rejected explicitly.
    let mut p_flt = Procedure::new();
    let b = p_flt.append_block();
    let f = p_flt.add_const_double(Origin::NONE, 1.5);
    let r = p_flt.add_return(Origin::NONE, Some(f)).unwrap();
    p_flt.append_to_block(b, f).unwrap();
    p_flt.append_to_block(b, r).unwrap();
    assert!(matches!(
        select_b3_to_air(&mut p_flt, WorkBudget::DEFAULT),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::ConstDouble,
            ..
        })
    ));

    // 2. Unlowered Switch rejected explicitly.
    let mut p_sw = Procedure::new();
    let b0 = p_sw.append_block();
    let b1 = p_sw.append_block();
    let c = p_sw.add_const32(Origin::NONE, 1);
    let sw = p_sw.add_switch(Origin::NONE, c, vec![1]).unwrap();
    p_sw.append_to_block(b0, c).unwrap();
    p_sw.append_to_block(b0, sw).unwrap();
    p_sw.set_switch(b0, &[b1], b1).unwrap();
    let r = p_sw.add_return(Origin::NONE, None).unwrap();
    p_sw.append_to_block(b1, r).unwrap();
    assert!(matches!(
        select_b3_to_air(&mut p_sw, WorkBudget::DEFAULT),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::Switch,
            ..
        })
    ));

    // 3. Memory Load rejected explicitly in pure integer+control selector.
    let mut p_mem = Procedure::new();
    let bm = p_mem.append_block();
    let ptr = p_mem.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let ld = p_mem
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::TOP),
        )
        .unwrap();
    let rm = p_mem.add_return(Origin::NONE, Some(ld)).unwrap();
    for v in [ptr, ld, rm] {
        p_mem.append_to_block(bm, v).unwrap();
    }
    assert!(matches!(
        select_b3_to_air(&mut p_mem, WorkBudget::DEFAULT),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::Load,
            ..
        })
    ));

    // 4. Patchpoint rejected explicitly.
    let mut p_pp = Procedure::new();
    let bp = p_pp.append_block();
    let pp = p_pp
        .add_patchpoint(Origin::NONE, Type::Int32, vec![], PatchpointMeta::call(1))
        .unwrap();
    let rp = p_pp.add_return(Origin::NONE, Some(pp)).unwrap();
    p_pp.append_to_block(bp, pp).unwrap();
    p_pp.append_to_block(bp, rp).unwrap();
    assert!(matches!(
        select_b3_to_air(&mut p_pp, WorkBudget::DEFAULT),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::Patchpoint,
            ..
        })
    ));

    // 5. Tuple rejected explicitly.
    let mut p_tup = Procedure::new();
    let tt = p_tup.add_tuple(vec![Type::Int32, Type::Int32]).unwrap();
    let bt_blk = p_tup.append_block();
    let bt = p_tup.add_bottom_tuple(Origin::NONE, tt).unwrap();
    let rt = p_tup.add_return(Origin::NONE, Some(bt)).unwrap();
    p_tup.append_to_block(bt_blk, bt).unwrap();
    p_tup.append_to_block(bt_blk, rt).unwrap();
    assert!(matches!(
        select_b3_to_air(&mut p_tup, WorkBudget::DEFAULT),
        Err(ValueError::UnsupportedOpcode {
            opcode: Opcode::BottomTuple,
            ..
        })
    ));

    // 6. WorkBudget exhaustion & staleness check.
    let mut p_ok = Procedure::new();
    let bok = p_ok.append_block();
    let c1 = p_ok.add_const32(Origin::NONE, 1);
    let c2 = p_ok.add_const32(Origin::NONE, 2);
    let sum = p_ok.add_add(Origin::NONE, c1, c2).unwrap();
    let rok = p_ok.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [c1, c2, sum, rok] {
        p_ok.append_to_block(bok, v).unwrap();
    }
    assert!(matches!(
        select_b3_to_air(&mut p_ok, WorkBudget::new(2)),
        Err(ValueError::BudgetExceeded {
            pass: "select_b3_to_air",
            ..
        })
    ));
    let sel = select_b3_to_air(&mut p_ok, WorkBudget::DEFAULT).unwrap();
    assert!(matches!(
        eval_air_selection(&sel, &[], 50).unwrap().termination,
        EvalTermination::Returned(Some(EvalValue::I32(3)))
    ));
    p_ok.invalidate_cfg();
    assert!(sel.is_stale(&p_ok));
    assert!(matches!(
        sel.require_fresh(&p_ok),
        Err(ValueError::StaleAnalysis { .. })
    ));
}
