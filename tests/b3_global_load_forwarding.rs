// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for global multi-predecessor (diamond, one-sided diamond,
// mixed-width diamond, and reducible-loop) load forwarding via verified Phi
// synthesis, strict incorrect-path prevention, and allocated Air load/spill
// reductions.

use jsc_rs::b3::{
    AirOp, HeapRange, MemoryMeta, Opcode, Origin, PatchpointMeta, PipelineConfig, Procedure, Reg,
    Type, WorkBudget, eval_air_selection_with_memory, eval_procedure_with_memory,
    optimize_procedure, select_b3_to_air,
};

const X64_GP: [u32; 14] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const X64_FP: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

fn count_air_loads_stores(ops: impl Iterator<Item = AirOp>) -> (usize, usize) {
    let mut loads = 0usize;
    let mut stores = 0usize;
    for op in ops {
        match op {
            AirOp::Load { .. } => loads += 1,
            AirOp::Store { .. } => stores += 1,
            _ => {}
        }
    }
    (loads, stores)
}

#[test]
fn b3_global_diamond_and_mixed_width_load_forwarding_synthesizes_verified_phi() {
    // Diamond:
    //   entry: branch(cond) -> left / right
    //   left:  Store(Int64(x), base, 0)
    //   right: Store(Int32(y), base, 0)
    //   join:  v = Load(Int32, base, 0); Return(v)
    // Global forwarding inserts Trunc(x) in `left`, Phi in `join`, Upsilons in
    // `left` & `right`, and eliminates the Load in `join` completely!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let left = proc.append_block();
    let right = proc.append_block();
    let join = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let x64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let y64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(3).unwrap());
    let y32 = proc.add_trunc(Origin::NONE, y64).unwrap();
    let br = proc.add_branch(Origin::NONE, cond).unwrap();
    for v in [base, cond, x64, y64, y32, br] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_branch(entry, left, right).unwrap();

    let st_l = proc
        .add_store(
            Origin::bytecode(10),
            x64,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let jl = proc.add_jump(Origin::NONE);
    proc.append_to_block(left, st_l).unwrap();
    proc.append_to_block(left, jl).unwrap();
    proc.set_jump(left, join).unwrap();

    let st_r = proc
        .add_store(
            Origin::bytecode(20),
            y32,
            base,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let jr = proc.add_jump(Origin::NONE);
    proc.append_to_block(right, st_r).unwrap();
    proc.append_to_block(right, jr).unwrap();
    proc.set_jump(right, join).unwrap();

    let load_join = proc
        .add_load(
            Origin::bytecode(30),
            base,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(load_join)).unwrap();
    proc.append_to_block(join, load_join).unwrap();
    proc.append_to_block(join, ret).unwrap();

    let mem = [0u8; 32];
    let probes = [
        [0i64, 1, 0x1122_3344_5566_7788u64 as i64, 99],
        [0, 0, 0x1122_3344_5566_7788u64 as i64, -77],
        [8, 1, -1, 42],
    ];
    let raw: Vec<_> = probes
        .iter()
        .map(|a| eval_procedure_with_memory(&proc, a, &mem, 300).unwrap())
        .collect();

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let compiled = sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (loads, stores) =
        count_air_loads_stores(compiled.blocks.iter().flat_map(|b| b.ops.iter().copied()));
    assert_eq!(loads, 0, "join Load eliminated via synthesized Phi");
    assert_eq!(stores, 2, "both arm Stores preserved for final memory");

    for (args, expected) in probes.iter().zip(&raw) {
        let opt = eval_procedure_with_memory(&proc, args, &mem, 300).unwrap();
        let air = eval_air_selection_with_memory(&sel, args, &mem, 300).unwrap();
        assert!(expected.semantically_eq(&opt));
        assert!(expected.semantically_eq(&air));
    }
}

#[test]
fn b3_global_loop_carried_load_forwarding_promotes_memory_accumulator_to_phi() {
    // Reducible loop maintaining an accumulator in memory slot [base + 0]:
    //   entry:  Store(0, base, 0); Jump(header)
    //   header: cur = Load(base, 0); Branch(i < n) -> body / exit
    //   body:   next = cur + i; Store(next, base, 0); i += 1; Jump(header)
    //   exit:   Return(cur)
    // Global load forwarding promotes `cur = Load(base, 0)` to a register Phi!
    let mut proc = Procedure::new();
    let entry = proc.append_block();
    let header = proc.append_block();
    let body = proc.append_block();
    let exit = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let n = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let z64 = proc.add_const64(Origin::NONE, 0);
    let one64 = proc.add_const64(Origin::NONE, 1);

    let phi_i = proc.add_phi(Origin::NONE, Type::Int64).unwrap();
    let st_init = proc
        .add_store(
            Origin::NONE,
            z64,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let up_i0 = proc.add_upsilon(Origin::NONE, z64, Some(phi_i)).unwrap();
    let je = proc.add_jump(Origin::NONE);
    for v in [base, n, z64, one64, st_init, up_i0, je] {
        proc.append_to_block(entry, v).unwrap();
    }
    proc.set_jump(entry, header).unwrap();

    let cur = proc
        .add_load(
            Origin::bytecode(50),
            base,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let cmp = proc
        .add_compare(Opcode::LessThan, Origin::NONE, phi_i, n)
        .unwrap();
    let br = proc.add_branch(Origin::NONE, cmp).unwrap();
    for v in [phi_i, cur, cmp, br] {
        proc.append_to_block(header, v).unwrap();
    }
    proc.set_branch(header, body, exit).unwrap();

    let next = proc.add_add(Origin::NONE, cur, phi_i).unwrap();
    let st_next = proc
        .add_store(
            Origin::NONE,
            next,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let next_i = proc.add_add(Origin::NONE, phi_i, one64).unwrap();
    let up_i1 = proc.add_upsilon(Origin::NONE, next_i, Some(phi_i)).unwrap();
    let jb = proc.add_jump(Origin::NONE);
    for v in [next, st_next, next_i, up_i1, jb] {
        proc.append_to_block(body, v).unwrap();
    }
    proc.set_jump(body, header).unwrap();

    let ret = proc.add_return(Origin::NONE, Some(cur)).unwrap();
    proc.append_to_block(exit, ret).unwrap();

    let mem = [0u8; 32];
    let probes = [[0i64, 0], [0, 1], [0, 6], [8, 10]];
    let raw: Vec<_> = probes
        .iter()
        .map(|a| eval_procedure_with_memory(&proc, a, &mem, 2_000).unwrap())
        .collect();

    let pre_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let pre_compiled = pre_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (pre_loads, _) = count_air_loads_stores(
        pre_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );
    assert_eq!(pre_loads, 1);

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let post_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let post_compiled = post_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (post_loads, _) = count_air_loads_stores(
        post_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );

    assert_eq!(post_loads, 0, "loop-carried Load promoted to register Phi");
    assert_eq!(post_compiled.metrics.gp_spills, 0);

    for (args, expected) in probes.iter().zip(&raw) {
        let opt = eval_procedure_with_memory(&proc, args, &mem, 2_000).unwrap();
        let air = eval_air_selection_with_memory(&post_sel, args, &mem, 2_000).unwrap();
        assert!(expected.semantically_eq(&opt));
        assert!(expected.semantically_eq(&air));
    }
}

#[test]
fn b3_global_load_forwarding_prevents_incorrect_paths_on_missing_or_clobbered_arms() {
    // Negative case 1: diamond where `left` stores but `right` never loads/stores (live at entry).
    // Negative case 2: diamond where `left` stores and `right` executes an aliasing call Patchpoint.
    // Neither join Load may be forwarded!
    for with_call_on_right in [false, true] {
        let mut proc = Procedure::new();
        let entry = proc.append_block();
        let left = proc.append_block();
        let right = proc.append_block();
        let join = proc.append_block();

        let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
        let cond = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
        let v1 = proc.add_const64(Origin::NONE, 111);
        let br = proc.add_branch(Origin::NONE, cond).unwrap();
        if with_call_on_right {
            let st_entry = proc
                .add_store(
                    Origin::NONE,
                    v1,
                    base,
                    MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
                )
                .unwrap();
            for v in [base, cond, v1, st_entry, br] {
                proc.append_to_block(entry, v).unwrap();
            }
        } else {
            for v in [base, cond, v1, br] {
                proc.append_to_block(entry, v).unwrap();
            }
        }
        proc.set_branch(entry, left, right).unwrap();

        let v2 = proc.add_const64(Origin::NONE, 222);
        let st_l = proc
            .add_store(
                Origin::NONE,
                v2,
                base,
                MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
            )
            .unwrap();
        let jl = proc.add_jump(Origin::NONE);
        for v in [v2, st_l, jl] {
            proc.append_to_block(left, v).unwrap();
        }
        proc.set_jump(left, join).unwrap();

        if with_call_on_right {
            let call = proc
                .add_patchpoint(
                    Origin::bytecode(77),
                    Type::Void,
                    vec![base],
                    PatchpointMeta::call(12),
                )
                .unwrap();
            proc.append_to_block(right, call).unwrap();
        }
        let jr = proc.add_jump(Origin::NONE);
        proc.append_to_block(right, jr).unwrap();
        proc.set_jump(right, join).unwrap();

        let load_join = proc
            .add_load(
                Origin::NONE,
                base,
                MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
            )
            .unwrap();
        let ret = proc.add_return(Origin::NONE, Some(load_join)).unwrap();
        proc.append_to_block(join, load_join).unwrap();
        proc.append_to_block(join, ret).unwrap();

        let mut mem = [0u8; 16];
        mem[0..8].copy_from_slice(&999i64.to_le_bytes());
        let raw0 = eval_procedure_with_memory(&proc, &[0, 0], &mem, 300).unwrap();
        let raw1 = eval_procedure_with_memory(&proc, &[0, 1], &mem, 300).unwrap();

        optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
        let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
        let compiled = sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
        let (loads, _) =
            count_air_loads_stores(compiled.blocks.iter().flat_map(|b| b.ops.iter().copied()));
        assert_eq!(
            loads, 1,
            "join Load must NOT be forwarded when with_call_on_right={with_call_on_right}"
        );

        let air0 = eval_air_selection_with_memory(&sel, &[0, 0], &mem, 300).unwrap();
        let air1 = eval_air_selection_with_memory(&sel, &[0, 1], &mem, 300).unwrap();
        assert!(raw0.semantically_eq(&air0));
        assert!(raw1.semantically_eq(&air1));
    }
}
