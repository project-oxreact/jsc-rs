// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for upgraded effect-aware dead and redundant store
// elimination: mixed-width byte-interval overwrites, split-half overwrites,
// dominator-based inter-block redundant stores, fenced-store barrier soundness,
// signed-zero bit distinction, and allocated Air store count reductions.

use jsc_rs::b3::{
    AirOp, EvalTermination, HeapRange, MemoryMeta, Opcode, Origin, PatchpointMeta, PipelineConfig,
    Procedure, Reg, TrapKind, Type, WorkBudget, eval_air_selection_with_memory,
    eval_procedure_with_memory, optimize_procedure, select_b3_to_air,
};

const X64_GP: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const X64_FP: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

fn count_air_stores(ops: impl Iterator<Item = AirOp>) -> usize {
    ops.filter(|op| matches!(op, AirOp::Store { .. })).count()
}

#[test]
fn b3_dse_eliminates_mixed_width_split_half_and_inter_block_redundant_stores() {
    // 1. Entry writes Int32 at [0..4) and Float at [4..8), then Int64 at [0..8) (kills both!).
    // 2. Entry writes Int64 at [8..16), then Int32 at [8..12) and Int32 at [12..16) (split halves kill Int64!).
    // 3. Entry writes Int64(0) at [16..24), branches to `left`/`right`:
    //    - `left` redundantly stores Double(+0.0) (identical 64 zero bits!) at [16..24) -> eliminated!
    //    - `right` stores x at [16..24) -> kept!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let x64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let c32_a = proc.add_const32(Origin::NONE, 11);
    let cf_b = proc.add_const_float(Origin::NONE, 2.5);
    let c32_lo = proc.add_const32(Origin::NONE, 0x1111_2222);
    let c32_hi = proc.add_const32(Origin::NONE, 0x3333_4444);
    let zero64 = proc.add_const64(Origin::NONE, 0);

    // Dead narrow stores killed by wider Int64 store at [0..8)
    let dead_lo = proc
        .add_store(
            Origin::NONE,
            c32_a,
            base,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let dead_hi = proc
        .add_store(
            Origin::NONE,
            cf_b,
            base,
            MemoryMeta::store(Type::Float, 4, HeapRange::new(4, 8)),
        )
        .unwrap();
    let live_wide = proc
        .add_store(
            Origin::NONE,
            x64,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();

    // Dead wide Int64 store at [8..16) killed by two adjacent 4-byte stores!
    let dead_wide = proc
        .add_store(
            Origin::NONE,
            x64,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let live_half_lo = proc
        .add_store(
            Origin::NONE,
            c32_lo,
            base,
            MemoryMeta::store(Type::Int32, 8, HeapRange::new(8, 12)),
        )
        .unwrap();
    let live_half_hi = proc
        .add_store(
            Origin::NONE,
            c32_hi,
            base,
            MemoryMeta::store(Type::Int32, 12, HeapRange::new(12, 16)),
        )
        .unwrap();

    // Dominating zero store at [16..24)
    let init_zero = proc
        .add_store(
            Origin::NONE,
            zero64,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cond).unwrap();

    for v in [
        base,
        cond,
        x64,
        c32_a,
        cf_b,
        c32_lo,
        c32_hi,
        zero64,
        dead_lo,
        dead_hi,
        live_wide,
        dead_wide,
        live_half_lo,
        live_half_hi,
        init_zero,
        br,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    // Inter-block redundant store of +0.0 (same 64 bits as Int64(0)!)
    let d_pos_zero = proc.add_const_double(Origin::NONE, 0.0);
    let redundant_store = proc
        .add_store(
            Origin::NONE,
            d_pos_zero,
            base,
            MemoryMeta::store(Type::Double, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let jl = proc.add_jump(Origin::NONE);
    for v in [d_pos_zero, redundant_store, jl] {
        proc.append_to_block(left, v).unwrap();
    }
    proc.set_jump(left, exit).unwrap();

    let live_right = proc
        .add_store(
            Origin::NONE,
            x64,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let jr = proc.add_jump(Origin::NONE);
    proc.append_to_block(right, live_right).unwrap();
    proc.append_to_block(right, jr).unwrap();
    proc.set_jump(right, exit).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(x64)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mem = [0xffu8; 32];
    let probes = [[0i64, 1, 0x1234_5678_9abc_def0], [0, 0, -42]];
    let raw: Vec<_> = probes
        .iter()
        .map(|a| eval_procedure_with_memory(&proc, a, &mem, 500).unwrap())
        .collect();

    let pre_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let pre_compiled = pre_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let pre_stores = count_air_stores(
        pre_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );
    assert_eq!(pre_stores, 9);

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let post_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let post_compiled = post_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let post_stores = count_air_stores(
        post_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );

    // 4 dead stores eliminated by backward DSE (dead_lo, dead_hi, dead_wide,
    // and init_zero overwritten on both left and right branches), while the
    // left-branch store survives so the two phases never double-eliminate.
    assert_eq!(post_stores, 5);
    assert!(post_compiled.metrics.compacted_insts < pre_compiled.metrics.compacted_insts);

    for (args, expected) in probes.iter().zip(&raw) {
        let opt = eval_procedure_with_memory(&proc, args, &mem, 500).unwrap();
        let air = eval_air_selection_with_memory(&post_sel, args, &mem, 500).unwrap();
        assert!(expected.semantically_eq(&opt), "B3 mismatch for {args:?}");
        assert!(expected.semantically_eq(&air), "Air mismatch for {args:?}");
    }

    // Also verify inter-block redundant store elimination when the sibling arm
    // does NOT overwrite the slot (so entry's store stays live and left's
    // identical-bit Double(+0.0) store is eliminated across the branch).
    let mut red_proc = Procedure::new();
    let re = red_proc.append_block();
    let rl = red_proc.append_block();
    let rr = red_proc.append_block();
    let rx = red_proc.append_block();
    let rb = red_proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let rc = red_proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let rz = red_proc.add_const64(Origin::NONE, 0);
    let r_init = red_proc
        .add_store(
            Origin::NONE,
            rz,
            rb,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let rbr = red_proc.add_branch(Origin::NONE, rc).unwrap();
    for v in [rb, rc, rz, r_init, rbr] {
        red_proc.append_to_block(re, v).unwrap();
    }
    red_proc.set_branch(re, rl, rr).unwrap();
    let r_dpz = red_proc.add_const_double(Origin::NONE, 0.0);
    let r_dup = red_proc
        .add_store(
            Origin::NONE,
            r_dpz,
            rb,
            MemoryMeta::store(Type::Double, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let rjl = red_proc.add_jump(Origin::NONE);
    for v in [r_dpz, r_dup, rjl] {
        red_proc.append_to_block(rl, v).unwrap();
    }
    red_proc.set_jump(rl, rx).unwrap();
    let rjr = red_proc.add_jump(Origin::NONE);
    red_proc.append_to_block(rr, rjr).unwrap();
    red_proc.set_jump(rr, rx).unwrap();
    let rret = red_proc.add_return(Origin::NONE, Some(rz)).unwrap();
    red_proc.append_to_block(rx, rret).unwrap();

    let raw_red0 = eval_procedure_with_memory(&red_proc, &[0, 0], &mem, 200).unwrap();
    let raw_red1 = eval_procedure_with_memory(&red_proc, &[0, 1], &mem, 200).unwrap();
    optimize_procedure(&mut red_proc, PipelineConfig::o2()).unwrap();
    let red_sel = select_b3_to_air(&mut red_proc, WorkBudget::DEFAULT).unwrap();
    let red_compiled = red_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    assert_eq!(
        count_air_stores(
            red_compiled
                .blocks
                .iter()
                .flat_map(|b| b.ops.iter().copied())
        ),
        1,
        "inter-block redundant Double(+0.0) store eliminated cleanly"
    );
    assert!(
        raw_red0.semantically_eq(
            &eval_air_selection_with_memory(&red_sel, &[0, 0], &mem, 200).unwrap()
        )
    );
    assert!(
        raw_red1.semantically_eq(
            &eval_air_selection_with_memory(&red_sel, &[0, 1], &mem, 200).unwrap()
        )
    );
}

#[test]
fn b3_dse_preserves_stores_across_fenced_store_check_div_call_and_signed_zero() {
    // Negative cases:
    // 1. Store(1, p, 0) before fenced Store(2, p, 0) MUST NOT be killed across the fence!
    // 2. Store(1, p, 8) before CheckAdd overflow MUST survive for side-exit memory state!
    // 3. Store(1, p, 16) before trapping Div MUST survive for trap memory state!
    // 4. Store(+0.0, p, 24) -> Call -> Store(-0.0, p, 24): -0.0 is NOT redundant with +0.0!
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let a = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let b = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());

    let c1 = proc.add_const64(Origin::NONE, 1);
    let c2 = proc.add_const64(Origin::NONE, 2);
    let pz = proc.add_const_double(Origin::NONE, 0.0);
    let nz = proc.add_const_double(Origin::NONE, -0.0);

    // 1. Store before fenced Store
    let s1 = proc
        .add_store(
            Origin::NONE,
            c1,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let mut fenced_meta = MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8));
    fenced_meta.fence_range = HeapRange::TOP;
    let s2_fenced = proc.add_store(Origin::NONE, c2, base, fenced_meta).unwrap();

    // 2. Store before CheckAdd
    let s3 = proc
        .add_store(
            Origin::NONE,
            c1,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let chk = proc
        .add_checked(Opcode::CheckAdd, Origin::bytecode(55), a, b)
        .unwrap();
    let s4 = proc
        .add_store(
            Origin::NONE,
            chk,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();

    // 3. Store before trapping Div
    let s5 = proc
        .add_store(
            Origin::NONE,
            c1,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let quot = proc
        .add_binary(Opcode::Div, false, Origin::NONE, a, b)
        .unwrap();
    let s6 = proc
        .add_store(
            Origin::NONE,
            quot,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();

    // 4. Signed zero (+0.0 -> Load -> -0.0): -0.0 differs in sign bit so NOT redundant!
    let s_pz = proc
        .add_store(
            Origin::NONE,
            pz,
            base,
            MemoryMeta::store(Type::Double, 24, HeapRange::new(24, 32)),
        )
        .unwrap();
    let obs = proc
        .add_patchpoint(
            Origin::bytecode(66),
            Type::Void,
            vec![base],
            PatchpointMeta::call(3),
        )
        .unwrap();
    let s_nz = proc
        .add_store(
            Origin::NONE,
            nz,
            base,
            MemoryMeta::store(Type::Double, 24, HeapRange::new(24, 32)),
        )
        .unwrap();

    let ret = proc.add_return(Origin::NONE, Some(quot)).unwrap();

    for v in [
        base, a, b, c1, c2, pz, nz, s1, s2_fenced, s3, chk, s4, s5, quot, s6, s_pz, obs, s_nz, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let mem = [0u8; 32];
    let probes = [
        [0i64, 10, 2],    // normal
        [0, i64::MAX, 1], // CheckAdd overflow: s3 MUST be visible in final_memory!
        [0, 10, 0],       // Div by zero trap: s5 MUST be visible in final_memory!
    ];
    let raw: Vec<_> = probes
        .iter()
        .map(|args| eval_procedure_with_memory(&proc, args, &mem, 500).unwrap())
        .collect();
    assert!(matches!(
        raw[1].termination,
        EvalTermination::SideExit {
            kind: TrapKind::CheckAddOverflow,
            ..
        }
    ));
    assert!(matches!(
        raw[2].termination,
        EvalTermination::Trapped {
            kind: TrapKind::IntDivByZero,
            ..
        }
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let compiled = sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let stores = count_air_stores(compiled.blocks.iter().flat_map(|b| b.ops.iter().copied()));
    assert_eq!(stores, 8, "all 8 barrier-protected stores must survive DSE");
    assert_eq!(compiled.stackmaps.len(), 2);
    assert_eq!(compiled.stackmaps[0].origin, Origin::bytecode(55));
    assert_eq!(compiled.stackmaps[1].origin, Origin::bytecode(66));

    for (args, expected) in probes.iter().zip(&raw) {
        let opt = eval_procedure_with_memory(&proc, args, &mem, 500).unwrap();
        let air = eval_air_selection_with_memory(&sel, args, &mem, 500).unwrap();
        assert!(expected.semantically_eq(&opt), "B3 mismatch for {args:?}");
        assert!(expected.semantically_eq(&air), "Air mismatch for {args:?}");
    }
    // Verify -0.0 sign bit is actually written to memory [24..32)!
    let final_bits = u64::from_le_bytes(raw[0].final_memory[24..32].try_into().unwrap());
    assert_eq!(final_bits, (-0.0f64).to_bits());
}
