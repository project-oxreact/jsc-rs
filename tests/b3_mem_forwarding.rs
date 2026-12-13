// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 memory address offset folding, canonical address
// matching, mixed-width (Int64/Double -> Int32/Float low & high half) and
// cross-bank (Int64 <-> Double, Int32 <-> Float) load/store forwarding, strict
// alias/fence/call/trap negative cases, and allocated Air load reductions.

use jsc_rs::b3::{
    AirOp, AirSelectOptions, EvalTermination, HeapRange, MemoryMeta, Mutability, Opcode, Origin,
    PatchpointMeta, PipelineConfig, Procedure, Reg, TrapKind, Type, WorkBudget,
    eval_air_selection_with_memory, eval_procedure_with_memory, optimize_procedure,
    select_b3_to_air, select_b3_to_air_with_options,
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
fn b3_mixed_width_cross_bank_and_canonical_address_forwarding_into_allocated_air() {
    // Store an Int64 at `base + 8` via `Add(base, 8)`, then read:
    // - Int32 low half at `base + 8` (via offset=8 directly)
    // - Int32 high half at `Add(base, 12)` (offset=0)
    // - Double bit-reinterpretation at `base + 8`
    // Store a Double at `base + 16`, then read Int64 and high Float at `base + 20`.
    // Every single load should be forwarded away cleanly!
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let val64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let raw_d = proc.add_argument_reg(Origin::NONE, Reg::gpr(2).unwrap());
    let dval = proc.add_bitwise_cast(Origin::NONE, raw_d).unwrap();

    let c8 = proc.add_const64(Origin::NONE, 8);
    let c12 = proc.add_const64(Origin::NONE, 12);
    let c16 = proc.add_const64(Origin::NONE, 16);
    let p8 = proc.add_add(Origin::NONE, base, c8).unwrap();
    let p12 = proc.add_add(Origin::NONE, base, c12).unwrap();
    let p16 = proc.add_add(Origin::NONE, base, c16).unwrap();

    let st64 = proc
        .add_store(
            Origin::bytecode(10),
            val64,
            p8,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(8, 16)),
        )
        .unwrap();
    let st_d = proc
        .add_store(
            Origin::bytecode(11),
            dval,
            p16,
            MemoryMeta::store(Type::Double, 0, HeapRange::new(16, 24)),
        )
        .unwrap();

    // Mixed-width & cross-bank loads from disjoint/overlapping canonical addresses.
    let lo32 = proc
        .add_load(
            Origin::bytecode(20),
            base,
            MemoryMeta::load(Type::Int32, 8, HeapRange::new(8, 12)),
        )
        .unwrap();
    let hi32 = proc
        .add_load(
            Origin::bytecode(21),
            p12,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(12, 16)),
        )
        .unwrap();
    let as_d = proc
        .add_load(
            Origin::bytecode(22),
            base,
            MemoryMeta::load(Type::Double, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let d_bits = proc
        .add_load(
            Origin::bytecode(23),
            base,
            MemoryMeta::load(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let d_hi_f = proc
        .add_load(
            Origin::bytecode(24),
            p16,
            MemoryMeta::load(Type::Float, 4, HeapRange::new(20, 24)),
        )
        .unwrap();

    // Combine all forwarded values so none are dead-eliminated before CSE.
    let lo64 = proc.add_zext32(Origin::NONE, lo32).unwrap();
    let hi64 = proc.add_zext32(Origin::NONE, hi32).unwrap();
    let d_as_i = proc.add_bitwise_cast(Origin::NONE, as_d).unwrap();
    let f_as_i32 = proc.add_bitwise_cast(Origin::NONE, d_hi_f).unwrap();
    let f_as_i64 = proc.add_zext32(Origin::NONE, f_as_i32).unwrap();

    let s1 = proc.add_add(Origin::NONE, lo64, hi64).unwrap();
    let s2 = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, s1, d_as_i)
        .unwrap();
    let s3 = proc.add_add(Origin::NONE, s2, d_bits).unwrap();
    let s4 = proc
        .add_binary(Opcode::BitXor, false, Origin::NONE, s3, f_as_i64)
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(s4)).unwrap();

    for v in [
        base, val64, raw_d, dval, c8, c12, c16, p8, p12, p16, st64, st_d, lo32, hi32, as_d, d_bits,
        d_hi_f, lo64, hi64, d_as_i, f_as_i32, f_as_i64, s1, s2, s3, s4, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let mem = [0u8; 64];
    let probes = [
        [
            0i64,
            0x1122_3344_5566_7788u64 as i64,
            (-0.0f64).to_bits() as i64,
        ],
        [
            0,
            -1,
            0x7ff8_0000_1234_5678u64 as i64, // custom quiet NaN payload
        ],
        [
            16,
            0xdead_beef_cafe_babeu64 as i64,
            3.25f64.to_bits() as i64,
        ],
    ];
    let raw_outcomes: Vec<_> = probes
        .iter()
        .map(|args| eval_procedure_with_memory(&proc, args, &mem, 500).unwrap())
        .collect();

    // Compile BEFORE B3 optimization for pre/post Air comparison.
    let pre_sel = select_b3_to_air_with_options(
        &mut proc,
        WorkBudget::DEFAULT,
        &[],
        AirSelectOptions::optimized(),
    )
    .unwrap();
    let pre_compiled = pre_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (pre_loads, pre_stores) = count_air_loads_stores(
        pre_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );
    assert_eq!(pre_loads, 5);
    assert_eq!(pre_stores, 2);

    // Run full B3 O2 optimization, then select & allocate Air.
    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let post_sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let post_compiled = post_sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (post_loads, post_stores) = count_air_loads_stores(
        post_compiled
            .blocks
            .iter()
            .flat_map(|b| b.ops.iter().copied()),
    );

    assert_eq!(
        post_loads, 0,
        "all 5 mixed-width/cross-bank loads forwarded"
    );
    assert_eq!(post_stores, 2, "live stores preserved");
    assert!(post_compiled.metrics.compacted_insts < pre_compiled.metrics.compacted_insts);

    // Bit-exact differential parity (including -0.0 and custom NaN payloads!).
    for (args, raw) in probes.iter().zip(&raw_outcomes) {
        let opt_b3 = eval_procedure_with_memory(&proc, args, &mem, 500).unwrap();
        let opt_air = eval_air_selection_with_memory(&post_sel, args, &mem, 500).unwrap();
        assert!(raw.semantically_eq(&opt_b3), "B3 opt mismatch for {args:?}");
        assert!(raw.semantically_eq(&opt_air), "Air mismatch for {args:?}");
    }
}

#[test]
fn b3_memory_forwarding_respects_partial_overwrite_fence_call_and_trap_barriers() {
    // Negative cases:
    // 1. Store(Int64, p, 0) followed by Store(Int32, p, 4) -> Load(Int64, p, 0) MUST NOT forward!
    // 2. Store(Int64, p, 8) followed by Fence -> Load(Int64, p, 8) MUST NOT forward!
    // 3. Store(Int64, p, 16) followed by effectful Patchpoint(call) -> Load(Int64, p, 16) MUST NOT forward!
    // 4. Trapping Load(Int64, p, 24, traps=true) after Store(Int64, p, 24) MUST preserve trap!
    let mut proc = Procedure::new();
    let entry = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let v64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let patch32 = proc.add_const32(Origin::NONE, 0x1234_5678);

    // Case 1: partial high-half overwrite invalidates 8-byte entry
    let s_full = proc
        .add_store(
            Origin::NONE,
            v64,
            base,
            MemoryMeta::store(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();
    let s_hi = proc
        .add_store(
            Origin::NONE,
            patch32,
            base,
            MemoryMeta::store(Type::Int32, 4, HeapRange::new(4, 8)),
        )
        .unwrap();
    let l_full = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 0, HeapRange::new(0, 8)),
        )
        .unwrap();

    // Case 2: Fence barrier blocks mutable forwarding
    let s_f = proc
        .add_store(
            Origin::NONE,
            v64,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let fence = proc
        .add_fence(Origin::NONE, HeapRange::TOP, HeapRange::TOP)
        .unwrap();
    let l_f = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();

    // Case 3: Call Patchpoint writes HeapRange::TOP, blocking mutable load forwarding
    let s_c = proc
        .add_store(
            Origin::NONE,
            v64,
            base,
            MemoryMeta::store(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();
    let call = proc
        .add_patchpoint(
            Origin::bytecode(99),
            Type::Int64,
            vec![base],
            PatchpointMeta::call(5),
        )
        .unwrap();
    let l_c = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 16, HeapRange::new(16, 24)),
        )
        .unwrap();

    // Case 4: Trapping load is never elided even when dominated by a store/load
    let mut trap_meta = MemoryMeta::load(Type::Int64, 24, HeapRange::new(24, 32));
    trap_meta.traps = true;
    trap_meta.mutability = Mutability::Immutable;
    let l_trap = proc
        .add_load(Origin::bytecode(100), base, trap_meta)
        .unwrap();

    let a1 = proc.add_add(Origin::NONE, l_full, l_f).unwrap();
    let a2 = proc.add_add(Origin::NONE, a1, l_c).unwrap();
    let a3 = proc.add_add(Origin::NONE, a2, call).unwrap();
    let a4 = proc.add_add(Origin::NONE, a3, l_trap).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(a4)).unwrap();

    for v in [
        base, v64, patch32, s_full, s_hi, l_full, s_f, fence, l_f, s_c, call, l_c, l_trap, a1, a2,
        a3, a4, ret,
    ] {
        proc.append_to_block(entry, v).unwrap();
    }

    let mem = [0u8; 64];
    let raw_ok = eval_procedure_with_memory(&proc, &[0, 0x0000_0000_0000_00ff], &mem, 500).unwrap();
    let raw_trap = eval_procedure_with_memory(&proc, &[48, 7], &mem, 500).unwrap();
    assert!(matches!(
        raw_trap.termination,
        EvalTermination::Trapped {
            kind: TrapKind::MemoryOutOfBounds { .. },
            ..
        }
    ));

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    let sel = select_b3_to_air(&mut proc, WorkBudget::DEFAULT).unwrap();
    let compiled = sel.compile_allocated(&X64_GP, &X64_FP).unwrap();
    let (loads, _) =
        count_air_loads_stores(compiled.blocks.iter().flat_map(|b| b.ops.iter().copied()));
    assert_eq!(
        loads, 4,
        "all 4 barrier-protected loads must survive optimization"
    );

    // Patchpoint safepoint origin preserved.
    assert_eq!(compiled.stackmaps.len(), 1);
    assert_eq!(compiled.stackmaps[0].origin, Origin::bytecode(99));

    let opt_ok = eval_procedure_with_memory(&proc, &[0, 0x0000_0000_0000_00ff], &mem, 500).unwrap();
    let air_ok =
        eval_air_selection_with_memory(&sel, &[0, 0x0000_0000_0000_00ff], &mem, 500).unwrap();
    assert!(raw_ok.semantically_eq(&opt_ok));
    assert!(raw_ok.semantically_eq(&air_ok));

    let opt_trap = eval_procedure_with_memory(&proc, &[48, 7], &mem, 500).unwrap();
    let air_trap = eval_air_selection_with_memory(&sel, &[48, 7], &mem, 500).unwrap();
    assert!(raw_trap.semantically_eq(&opt_trap));
    assert!(raw_trap.semantically_eq(&air_trap));
}
