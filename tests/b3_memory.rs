// SPDX-License-Identifier: BSD-3-Clause
// Original Rust tests for B3 Load/Store/Fence memory operations, HeapRange
// alias effects, Mutability, DCE preservation, lowering, and bounded memory evaluation.

use jsc_rs::b3::{
    EvalTermination, EvalValue, HeapRange, LoweringPlan, MAX_EVAL_MEMORY_BYTES, MemoryMeta,
    Mutability, Opcode, Origin, PipelineConfig, Procedure, Reg, TrapKind, Type, ValueError,
    eliminate_dead_code, eval_procedure_with_memory, optimize_procedure, validate_procedure,
};

#[test]
fn memory_op_effects_alias_interference_and_mutability() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let val = proc.add_const32(Origin::NONE, 42);

    let r_a = HeapRange::new(10, 20);
    let r_b = HeapRange::new(20, 30);
    let r_overlap = HeapRange::new(15, 25);

    let load_a = proc
        .add_load(Origin::NONE, ptr, MemoryMeta::load(Type::Int32, 0, r_a))
        .unwrap();
    let load_imm = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 4, r_a).with_mutability(Mutability::Immutable),
        )
        .unwrap();
    let load_fenced = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, r_a).with_fence_range(HeapRange::TOP),
        )
        .unwrap();
    let load_trap = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, r_a).with_traps(true),
        )
        .unwrap();
    let store_b = proc
        .add_store(
            Origin::NONE,
            val,
            ptr,
            MemoryMeta::store(Type::Int32, 8, r_b),
        )
        .unwrap();
    let store_ov = proc
        .add_store(
            Origin::NONE,
            val,
            ptr,
            MemoryMeta::store(Type::Int32, 0, r_overlap),
        )
        .unwrap();
    let fence1 = proc.add_fence(Origin::NONE, r_a, r_a).unwrap();
    let fence2 = proc.add_fence(Origin::NONE, r_b, r_b).unwrap();
    let ret = proc.add_return(Origin::NONE, Some(load_a)).unwrap();

    for v in [
        ptr,
        val,
        load_a,
        load_imm,
        load_fenced,
        load_trap,
        store_b,
        store_ov,
        fence1,
        fence2,
        ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }
    validate_procedure(&proc).unwrap();

    let ea = proc.value(load_a).effects();
    let e_imm = proc.value(load_imm).effects();
    let e_fenced = proc.value(load_fenced).effects();
    let e_trap = proc.value(load_trap).effects();
    let es_b = proc.value(store_b).effects();
    let es_ov = proc.value(store_ov).effects();
    let ef1 = proc.value(fence1).effects();
    let ef2 = proc.value(fence2).effects();

    assert!(!ea.must_execute());
    assert!(ea.control_dependent);
    assert_eq!(ea.reads_mutability, Mutability::Mutable);
    assert_eq!(e_imm.reads_mutability, Mutability::Immutable);

    assert!(e_fenced.must_execute());
    assert!(e_fenced.fence);
    assert_eq!(e_fenced.writes, HeapRange::TOP);

    assert!(e_trap.must_execute());
    assert!(e_trap.exits_sideways);
    assert_eq!(e_trap.reads, HeapRange::TOP);

    // Disjoint heap ranges do not interfere; overlapping ranges do.
    assert!(!ea.interferes(es_b));
    assert!(ea.interferes(es_ov));

    // Fences always interfere with each other even on disjoint heap ranges.
    assert!(ef1.must_execute());
    assert!(ef1.interferes(ef2));
}

#[test]
fn memory_eval_roundtrips_all_scalar_types_including_signed_zero_and_nan_bits() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let i32_v = proc.add_const32(Origin::NONE, -0x1234_5678);
    let i64_v = proc.add_const64(Origin::NONE, 0x0123_4567_89ab_cdef);
    let neg_zero_f32 = proc.add_const_float(Origin::NONE, -0.0f32);
    let custom_nan_f64 = proc.add_const_double(Origin::NONE, f64::from_bits(0x7ff8_0000_0000_0abc));

    let s1 = proc
        .add_store(
            Origin::NONE,
            i32_v,
            base,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let s2 = proc
        .add_store(
            Origin::NONE,
            i64_v,
            base,
            MemoryMeta::store(Type::Int64, 8, HeapRange::new(8, 16)),
        )
        .unwrap();
    let s3 = proc
        .add_store(
            Origin::NONE,
            neg_zero_f32,
            base,
            MemoryMeta::store(Type::Float, 16, HeapRange::new(16, 20)),
        )
        .unwrap();
    let s4 = proc
        .add_store(
            Origin::NONE,
            custom_nan_f64,
            base,
            MemoryMeta::store(Type::Double, 24, HeapRange::new(24, 32)),
        )
        .unwrap();
    let fence = proc
        .add_fence(Origin::NONE, HeapRange::TOP, HeapRange::TOP)
        .unwrap();

    // Load back the Double NaN using a negative offset from base + 32.
    let c32 = proc.add_const64(Origin::NONE, 32);
    let base_plus = proc.add_add(Origin::NONE, base, c32).unwrap();
    let l_nan = proc
        .add_load(
            Origin::NONE,
            base_plus,
            MemoryMeta::load(Type::Double, -8, HeapRange::new(24, 32)),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(l_nan)).unwrap();

    for v in [
        base,
        i32_v,
        i64_v,
        neg_zero_f32,
        custom_nan_f64,
        s1,
        s2,
        s3,
        s4,
        fence,
        c32,
        base_plus,
        l_nan,
        ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }

    let init_mem = vec![0u8; 32];
    let before = eval_procedure_with_memory(&proc, &[0], &init_mem, 500).unwrap();
    match before.termination {
        EvalTermination::Returned(Some(EvalValue::F64(d))) => {
            assert_eq!(d.to_bits(), 0x7ff8_0000_0000_0abc);
        }
        other => panic!("unexpected termination: {other:?}"),
    }
    assert_eq!(before.fences, vec![(HeapRange::TOP, HeapRange::TOP)]);
    assert_eq!(
        i32::from_le_bytes(before.final_memory[0..4].try_into().unwrap()),
        -0x1234_5678
    );
    assert_eq!(
        i64::from_le_bytes(before.final_memory[8..16].try_into().unwrap()),
        0x0123_4567_89ab_cdef
    );
    assert_eq!(
        f32::from_le_bytes(before.final_memory[16..20].try_into().unwrap()).to_bits(),
        (-0.0f32).to_bits()
    );

    optimize_procedure(&mut proc, PipelineConfig::o2()).unwrap();
    LoweringPlan::build(&mut proc).unwrap();

    let after = eval_procedure_with_memory(&proc, &[0], &init_mem, 500).unwrap();
    assert!(before.semantically_eq(&after));
}

#[test]
fn memory_eval_traps_on_out_of_bounds_and_bounds_buffer_size() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let base = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let l = proc
        .add_load(
            Origin::NONE,
            base,
            MemoryMeta::load(Type::Int64, 4, HeapRange::TOP).with_traps(true),
        )
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(l)).unwrap();
    for v in [base, l, ret] {
        proc.append_to_block(root, v).unwrap();
    }

    // Buffer has 8 bytes; offset 4 + size 8 = 12 -> OOB trap.
    let oob = eval_procedure_with_memory(&proc, &[0], &[0u8; 8], 100).unwrap();
    assert!(matches!(
        oob.termination,
        EvalTermination::Trapped {
            kind: TrapKind::MemoryOutOfBounds {
                address: 4,
                size: 8
            },
            ..
        }
    ));

    // Negative effective address traps cleanly.
    let neg = eval_procedure_with_memory(&proc, &[-16], &[0u8; 16], 100).unwrap();
    assert!(matches!(
        neg.termination,
        EvalTermination::Trapped {
            kind: TrapKind::MemoryOutOfBounds {
                address: -12,
                size: 8
            },
            ..
        }
    ));

    // Oversized memory buffer rejected explicitly.
    let huge = vec![0u8; MAX_EVAL_MEMORY_BYTES + 1];
    assert!(matches!(
        eval_procedure_with_memory(&proc, &[0], &huge, 100),
        Err(ValueError::BudgetExceeded {
            pass: "eval_memory",
            ..
        })
    ));
}

#[test]
fn dce_removes_dead_non_trapping_load_but_preserves_trapping_fenced_and_store() {
    let mut proc = Procedure::new();
    let root = proc.append_block();

    let ptr = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let c1 = proc.add_const32(Origin::NONE, 1);

    let dead_load = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let trapping_load = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)).with_traps(true),
        )
        .unwrap();
    let fenced_load = proc
        .add_load(
            Origin::NONE,
            ptr,
            MemoryMeta::load(Type::Int32, 0, HeapRange::new(0, 4)).with_fence_range(HeapRange::TOP),
        )
        .unwrap();
    let store = proc
        .add_store(
            Origin::NONE,
            c1,
            ptr,
            MemoryMeta::store(Type::Int32, 0, HeapRange::new(0, 4)),
        )
        .unwrap();
    let fence = proc
        .add_fence(Origin::NONE, HeapRange::TOP, HeapRange::TOP)
        .unwrap();
    let ret = proc.add_return(Origin::NONE, Some(c1)).unwrap();

    for v in [
        ptr,
        c1,
        dead_load,
        trapping_load,
        fenced_load,
        store,
        fence,
        ret,
    ] {
        proc.append_to_block(root, v).unwrap();
    }

    assert!(eliminate_dead_code(&mut proc).unwrap());
    let live = proc.get_block_values(root).unwrap();
    assert!(!live.contains(&dead_load));
    assert!(live.contains(&trapping_load));
    assert!(live.contains(&fenced_load));
    assert!(live.contains(&store));
    assert!(live.contains(&fence));
}

#[test]
fn malformed_memory_ops_rejected_deterministically() {
    let mut proc = Procedure::new();
    let p32 = proc.add_const32(Origin::NONE, 0);
    let p64 = proc.add_const64(Origin::NONE, 0);

    // Non-Int64 pointer rejected for Load and Store.
    assert!(matches!(
        proc.add_load(
            Origin::NONE,
            p32,
            MemoryMeta::load(Type::Int32, 0, HeapRange::TOP)
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Load,
            ..
        })
    ));
    assert!(matches!(
        proc.add_store(
            Origin::NONE,
            p32,
            p32,
            MemoryMeta::store(Type::Int32, 0, HeapRange::TOP)
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Store,
            ..
        })
    ));

    // Void access type rejected.
    assert!(matches!(
        proc.add_load(
            Origin::NONE,
            p64,
            MemoryMeta::load(Type::Void, 0, HeapRange::TOP)
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Load,
            ..
        })
    ));

    // Store value type mismatch rejected.
    assert!(matches!(
        proc.add_store(
            Origin::NONE,
            p64,
            p64,
            MemoryMeta::store(Type::Int32, 0, HeapRange::TOP)
        ),
        Err(ValueError::BadType {
            opcode: Opcode::Store,
            ..
        })
    ));
}
