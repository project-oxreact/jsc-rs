// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for effect-aware dead store elimination (DSE),
// barrier preservation, cross-block overwrite propagation, and loop-header SSA.

use jsc_rs::b3::{
    EvalOutcome, EvalTermination, HeapRange, MemoryMeta, Opcode, Origin, PatchpointMeta,
    PipelineConfig, Procedure, Reg, TrapKind, Type, ValueError, WorkBudget, eliminate_dead_stores,
    eliminate_dead_stores_with_budget, eval_procedure_with_memory, optimize_procedure,
    validate_procedure,
};

#[test]
fn dse_eliminates_overwritten_and_redundant_stores_in_single_block_and_across_diamond() {
    // 1. Entry stores *p = 1 (dead: overwritten in both arms!), then branches to
    //    left (*p = 10) and right (*p = 20), joining at exit which does redundant
    //    `v = load *p; store v -> *p` (also eliminated!).
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let exit = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let r0 = HeapRange::new(0, 4);
    let r1 = HeapRange::new(4, 8);

    let c1 = proc.add_const32(Origin::NONE, 1);
    let c2 = proc.add_const32(Origin::NONE, 2);
    let dead_intra = proc
        .add_store(Origin::NONE, c1, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    // Disjoint load on r1 does NOT observe r0!
    let disjoint_load = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 4, r1))
        .unwrap();
    let dead_cross = proc
        .add_store(Origin::NONE, c2, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [ptr, cond, c1, c2, dead_intra, disjoint_load, dead_cross, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let c10 = proc.add_const32(Origin::NONE, 10);
    let s_l = proc
        .add_store(
            Origin::NONE,
            c10,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r0),
        )
        .unwrap();
    let j_l = proc.add_jump(Origin::NONE);
    for v in [c10, s_l, j_l] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, exit).unwrap();

    let c20 = proc.add_const32(Origin::NONE, 20);
    let s_r = proc
        .add_store(
            Origin::NONE,
            c20,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r0),
        )
        .unwrap();
    let j_r = proc.add_jump(Origin::NONE);
    for v in [c20, s_r, j_r] {
        proc.append_to_block(right, v).unwrap();
    }
    proc.set_jump(right, exit).unwrap();

    let ld = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    let redundant_store = proc
        .add_store(Origin::NONE, ld, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let sum = proc.add_add(Origin::NONE, ld, disjoint_load).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(sum)).unwrap();
    for v in [ld, redundant_store, sum, ret] {
        proc.append_to_block(exit, v).unwrap();
    }

    let mut mem = [0u8; 8];
    mem[4..8].copy_from_slice(&5i32.to_le_bytes());
    let before_t = eval_procedure_with_memory(&proc, &[0, 1], &mem, 200).unwrap();
    let before_f = eval_procedure_with_memory(&proc, &[0, 0], &mem, 200).unwrap();

    assert!(eliminate_dead_stores(&mut proc).unwrap());
    assert_eq!(
        proc.owner_of(dead_intra),
        None,
        "overwritten intra-block store removed"
    );
    assert_eq!(
        proc.owner_of(dead_cross),
        None,
        "diamond-overwritten store removed"
    );
    assert_eq!(
        proc.owner_of(redundant_store),
        None,
        "redundant load->store removed"
    );
    assert_eq!(proc.owner_of(s_l), Some(left), "live left store kept");
    assert_eq!(proc.owner_of(s_r), Some(right), "live right store kept");

    validate_procedure(&proc).unwrap();
    let after_t = eval_procedure_with_memory(&proc, &[0, 1], &mem, 200).unwrap();
    let after_f = eval_procedure_with_memory(&proc, &[0, 0], &mem, 200).unwrap();
    assert!(before_t.semantically_eq(&after_t));
    assert!(before_f.semantically_eq(&after_f));
}

#[test]
fn dse_preserves_stores_before_reads_checks_fences_patchpoints_divs_and_partial_overwrites() {
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let exit = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let flag = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let denom64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let denom = proc.add_trunc(Origin::NONE, denom64).unwrap();
    let r0 = HeapRange::new(0, 4);

    let c1 = proc.add_const32(Origin::NONE, 1);
    let c2 = proc.add_const32(Origin::NONE, 2);
    let c3 = proc.add_const32(Origin::NONE, 3);
    let c4 = proc.add_const32(Origin::NONE, 4);
    let c5 = proc.add_const32(Origin::NONE, 5);
    let c6 = proc.add_const32(Origin::NONE, 6);

    // 1. Observed by overlapping Load.
    let s_obs_load = proc
        .add_store(Origin::NONE, c1, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let obs_load = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r0))
        .unwrap();
    // 2. Observed by Check side-exit.
    let s_obs_chk = proc
        .add_store(Origin::NONE, c2, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let chk = proc.add_check(Origin::bytecode(1), flag).unwrap();
    // 3. Observed by Fence.
    let s_obs_fence = proc
        .add_store(Origin::NONE, c3, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let fence = proc.add_fence(Origin::NONE, r0, r0).unwrap();
    // 4. Observed by call Patchpoint.
    let s_obs_pp = proc
        .add_store(Origin::NONE, c4, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let pp = proc
        .add_patchpoint(
            Origin::NONE,
            Type::Void,
            vec![obs_load],
            PatchpointMeta::call(1),
        )
        .unwrap();
    // 5. Observed by potentially trapping integer Div.
    let s_obs_div = proc
        .add_store(Origin::NONE, c5, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let div = proc
        .add_binary(Opcode::Div, false, Origin::NONE, c6, denom)
        .unwrap();
    // 6. Partially overwritten: only left arm overwrites, right arm does not!
    let s_partial = proc
        .add_store(Origin::NONE, c6, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let br = proc.add_branch(Origin::NONE, div).unwrap();

    for v in [
        ptr,
        flag,
        denom64,
        denom,
        c1,
        c2,
        c3,
        c4,
        c5,
        c6,
        s_obs_load,
        obs_load,
        s_obs_chk,
        chk,
        s_obs_fence,
        fence,
        s_obs_pp,
        pp,
        s_obs_div,
        div,
        s_partial,
        br,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let s_left = proc
        .add_store(Origin::NONE, c1, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let j_l = proc.add_jump(Origin::NONE);
    proc.append_to_block(left, s_left).unwrap();
    proc.append_to_block(left, j_l).unwrap();
    proc.set_jump(left, exit).unwrap();

    let j_r = proc.add_jump(Origin::NONE);
    proc.append_to_block(right, j_r).unwrap();
    proc.set_jump(right, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(obs_load)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    // Budget enforcement check.
    assert!(matches!(
        eliminate_dead_stores_with_budget(&mut proc, WorkBudget::new(1)),
        Err(ValueError::BudgetExceeded {
            pass: "eliminate_dead_stores",
            ..
        })
    ));

    let probes = [
        [0i64, 0, 2], // normal path (div=3 -> left)
        [0, 0, 10],   // normal path (div=0 -> right, sees s_partial=6!)
        [0, 1, 2],    // Check fails (sees s_obs_chk=2 in final_memory!)
        [0, 0, 0],    // Div traps by zero (sees s_obs_div=5 in final_memory!)
    ];
    let before: Vec<EvalOutcome> = probes
        .iter()
        .map(|a| eval_procedure_with_memory(&proc, a, &[0u8; 4], 500).unwrap())
        .collect();
    assert!(matches!(
        before[2].termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckFailed,
            ..
        }
    ));
    assert_eq!(
        i32::from_le_bytes(before[2].final_memory[..4].try_into().unwrap()),
        2
    );
    assert!(matches!(
        before[3].termination,
        EvalTermination::Trapped {
            kind: TrapKind::IntDivByZero,
            ..
        }
    ));
    assert_eq!(
        i32::from_le_bytes(before[3].final_memory[..4].try_into().unwrap()),
        5
    );

    // NONE of these 6 stores may be eliminated!
    assert!(!eliminate_dead_stores(&mut proc).unwrap());
    for s in [
        s_obs_load,
        s_obs_chk,
        s_obs_fence,
        s_obs_pp,
        s_obs_div,
        s_partial,
    ] {
        assert_eq!(proc.owner_of(s), Some(entry));
    }

    for (a, exp) in probes.iter().zip(&before) {
        let after = eval_procedure_with_memory(&proc, a, &[0u8; 4], 500).unwrap();
        assert!(exp.semantically_eq(&after));
    }
}

#[test]
fn loop_header_ssa_repair_with_nested_loops_and_dead_stores_preserves_memory_and_result() {
    // Nested loops using mutable Variables `outer` and `inner` plus a dead store
    // inside the inner loop body followed by an overwriting store.
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let outer_hdr = proc.append_block();
    let inner_hdr = proc.append_block();
    let inner_body = proc.append_block();
    let outer_latch = proc.append_block();
    let exit = proc.append_block();

    let v_outer = proc.add_variable(Type::Int32).unwrap();
    let v_inner = proc.add_variable(Type::Int32).unwrap();
    let v_sum = proc.add_variable(Type::Int32).unwrap();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let n = proc.add_trunc(Origin::NONE, n64).unwrap();
    let z = proc.add_const32(Origin::NONE, 0);
    let one = proc.add_const32(Origin::NONE, 1);
    let r0 = HeapRange::new(0, 4);

    let s_o0 = proc.add_set(Origin::NONE, v_outer, z).unwrap();
    let s_s0 = proc.add_set(Origin::NONE, v_sum, z).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [ptr, n64, n, z, one, s_o0, s_s0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, outer_hdr).unwrap();

    // outer_hdr: if outer < n -> inner_hdr else exit
    let go = proc.add_get(Origin::NONE, v_outer).unwrap();
    let cmp_o = proc
        .add_compare(Opcode::LessThan, Origin::NONE, go, n)
        .unwrap();
    let s_i0 = proc.add_set(Origin::NONE, v_inner, z).unwrap();
    let br_o = proc.add_branch(Origin::NONE, cmp_o).unwrap();
    for v in [go, cmp_o, s_i0, br_o] {
        proc.append_to_block(outer_hdr, v).unwrap();
    }
    proc.set_branch(outer_hdr, inner_hdr, exit).unwrap();

    // inner_hdr: if inner < n -> inner_body else outer_latch
    let gi = proc.add_get(Origin::NONE, v_inner).unwrap();
    let cmp_i = proc
        .add_compare(Opcode::LessThan, Origin::NONE, gi, n)
        .unwrap();
    let br_i = proc.add_branch(Origin::NONE, cmp_i).unwrap();
    for v in [gi, cmp_i, br_i] {
        proc.append_to_block(inner_hdr, v).unwrap();
    }
    proc.set_branch(inner_hdr, inner_body, outer_latch).unwrap();

    // inner_body: dead store followed by live overwriting store to mem[0..4]
    let gs = proc.add_get(Origin::NONE, v_sum).unwrap();
    let ns = proc.add_add(Origin::NONE, gs, one).unwrap();
    let dead_st = proc
        .add_store(Origin::NONE, gs, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let live_st = proc
        .add_store(Origin::NONE, ns, ptr, MemoryMeta::store(Type::Int32, 0, r0))
        .unwrap();
    let set_s = proc.add_set(Origin::NONE, v_sum, ns).unwrap();
    let gi2 = proc.add_get(Origin::NONE, v_inner).unwrap();
    let ni = proc.add_add(Origin::NONE, gi2, one).unwrap();
    let set_i = proc.add_set(Origin::NONE, v_inner, ni).unwrap();
    let j_ib = proc.add_jump(Origin::NONE);
    for v in [gs, ns, dead_st, live_st, set_s, gi2, ni, set_i, j_ib] {
        proc.append_to_block(inner_body, v).unwrap();
    }
    proc.set_jump(inner_body, inner_hdr).unwrap();

    // outer_latch: outer += 1
    let go2 = proc.add_get(Origin::NONE, v_outer).unwrap();
    let no = proc.add_add(Origin::NONE, go2, one).unwrap();
    let set_o = proc.add_set(Origin::NONE, v_outer, no).unwrap();
    let j_ol = proc.add_jump(Origin::NONE);
    for v in [go2, no, set_o, j_ol] {
        proc.append_to_block(outer_latch, v).unwrap();
    }
    proc.set_jump(outer_latch, outer_hdr).unwrap();

    let final_s = proc.add_get(Origin::NONE, v_sum).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(final_s)).unwrap();
    proc.append_to_block(exit, final_s).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let inputs = [0i64, 1, 3, 5];
    let before: Vec<EvalOutcome> = inputs
        .iter()
        .map(|&k| eval_procedure_with_memory(&proc, &[0, k], &[0u8; 4], 10_000).unwrap())
        .collect();

    let report = optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "fix_ssa" && p.changed)
    );
    assert!(
        report
            .passes
            .iter()
            .any(|p| p.name == "eliminate_dead_stores" && p.changed)
    );
    assert_eq!(
        proc.owner_of(dead_st),
        None,
        "dead inner-loop store removed"
    );
    assert_eq!(proc.live_variable_count(), 0);
    validate_procedure(&proc).unwrap();

    for (&k, exp) in inputs.iter().zip(&before) {
        let after = eval_procedure_with_memory(&proc, &[0, k], &[0u8; 4], 10_000).unwrap();
        assert!(exp.semantically_eq(&after), "mismatch for n={k}");
    }
}
