// SPDX-License-Identifier: BSD-3-Clause
use super::{
    builder::{Code, F32, F64, I32, I64, Module},
    *,
};

#[test]
fn prepared_b3_runs_ssa_with_parallel_outputs() {
    let mut m = Module::new();
    m.export_func(
        "mixed",
        &[I32, I64, F32, F64],
        &[I32, I64, F32, F64],
        &[(1, I32)],
        Code::new()
            .get(0)
            .i32(9)
            .op(0x6a)
            .tee(4)
            .get(4)
            .op(0x6c)
            .get(1)
            .i64(66)
            .op(0x86)
            .get(2)
            .f32(2.0)
            .op(0x94)
            .get(3)
            .op(0x9f),
    );
    let bytes = m.build();
    let mut p = Instance::prepare(&bytes, Imports::new(), Limits::default()).unwrap();
    assert_eq!(p.b3_report().interpreted_functions, 1);
    assert_eq!(p.enable_b3().compiled_functions, 1);
    let mut i = p.finish(&bytes, 1).unwrap();
    assert_eq!(
        i.call(
            "mixed",
            &[
                Value::I32(-12),
                Value::I64(-5),
                Value::F32(3.5),
                Value::F64(9.0)
            ]
        )
        .unwrap(),
        [
            Value::I32(9),
            Value::I64(-20),
            Value::F32(7.0),
            Value::F64(3.0)
        ]
    );
    assert_eq!(i.b3_report().ir_entries, 1);
    assert_eq!(i.fuel_left(), 0);
}

#[test]
fn dropped_traps_still_execute_and_fallback_is_whole_function() {
    let mut m = Module::new();
    m.export_func(
        "trap",
        &[I32],
        &[],
        &[],
        Code::new().i32(1).get(0).op(0x6d).op(0x1a),
    );
    m.export_func(
        "wide",
        &[],
        &[I32],
        &[(65, I32)],
        Code::new().i32(6).tee(64),
    );
    m.export_func("oops", &[], &[], &[], Code::new().op(0));
    let mut i = Instance::new(&m.build()).unwrap();
    let r = i.enable_b3();
    assert_eq!((r.compiled_functions, r.interpreted_functions), (2, 1));
    assert_eq!(i.call("wide", &[]).unwrap(), [Value::I32(6)]);
    assert_eq!(i.b3_report().ir_entries, 0);
    assert!(matches!(
        i.call("trap", &[Value::I32(0)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    ));
    assert!(matches!(
        i.call("oops", &[]),
        Err(CallError::Trap(Trap::Unreachable))
    ));
    assert_eq!(i.b3_report().ir_entries, 2);
}

#[test]
fn loops_and_join_edges_spend_only_taken_backedges() {
    let mut m = Module::new();
    let body = Code::new()
        .get(1)
        .get(0)
        .op(0x6a)
        .set(1)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_if(0);
    m.export_func(
        "sum",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .get(0)
            .if_(
                &[I32],
                Code::new().loop_(&[0x40], body).get(1),
                Some(Code::new().i32(-3)),
            )
            .i32(1)
            .op(0x6a),
    );
    let bytes = m.build();
    for fuel in 0..=5 {
        for n in [0, 1, 4] {
            let limits = Limits {
                fuel,
                ..Limits::default()
            };
            let mut left = Instance::with_limits(&bytes, limits).unwrap();
            let mut right = Instance::with_limits(&bytes, limits).unwrap();
            assert!(right.enable_b3().blocks >= 4);
            let args = [Value::I32(n)];
            assert_eq!(left.call("sum", &args), right.call("sum", &args));
            assert_eq!(left.fuel_left(), right.fuel_left());
            if n == 4 && fuel >= 4 {
                assert!(right.b3_report().ir_entries >= 6);
            }
        }
    }
}

#[test]
fn taken_edge_discards_middle_values_and_keeps_label_result() {
    let mut m = Module::new();
    m.export_func(
        "edge",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .i32(5)
            .block(&[I32], Code::new().i32(40).i32(2).get(0).br_if(0).op(0x6a))
            .op(0x6a),
    );
    let mut i = Instance::new(&m.build()).unwrap();
    assert_eq!(i.enable_b3().compiled_functions, 1);
    for (n, result) in [(0, 47), (1, 7)] {
        assert_eq!(
            i.call("edge", &[Value::I32(n)]).unwrap(),
            [Value::I32(result)]
        );
    }
}

#[test]
fn compiled_start_memory_grow_and_checked_accesses() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("bytes", 2, 0);
    let ty = m.ty(&[], &[]);
    let init = m.func(ty, &[], Code::new().i32(0).i32(255).mem(0x3a, 0, 1));
    m.start(init);
    m.export_func(
        "read",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).mem(0x2c, 0, 1),
    );
    m.export_func(
        "extend",
        &[],
        &[I32, I32],
        &[],
        Code::new().i32(1).memory_grow().memory_size(),
    );
    m.export_func(
        "write",
        &[I32],
        &[],
        &[],
        Code::new().get(0).i32(37).mem(0x36, 0, 0),
    );
    let bytes = m.build();
    let mut p = Instance::prepare(&bytes, Imports::new(), Limits::default()).unwrap();
    assert_eq!(p.enable_b3().compiled_functions, 4);
    let mut i = p.finish(&bytes, 1).unwrap();
    assert_eq!(i.b3_report().ir_entries, 2);
    assert_eq!(i.call("read", &[Value::I32(0)]).unwrap(), [Value::I32(-1)]);
    for address in [65535, -1] {
        assert_eq!(
            i.call("read", &[Value::I32(address)]),
            Err(CallError::Trap(Trap::OutOfBoundsMemory))
        );
        assert_eq!(
            i.call("write", &[Value::I32(address)]),
            Err(CallError::Trap(Trap::OutOfBoundsMemory))
        );
    }
    assert_eq!(i.memory("bytes").unwrap()[65535], 0);
    assert_eq!(
        i.call("extend", &[]).unwrap(),
        [Value::I32(1), Value::I32(2)]
    );
    i.call("write", &[Value::I32(65536)]).unwrap();
    assert_eq!(
        i.call("read", &[Value::I32(65535)]).unwrap(),
        [Value::I32(37)]
    );
    assert_eq!(
        i.call("extend", &[]).unwrap(),
        [Value::I32(-1), Value::I32(2)]
    );
}

#[test]
fn memory_is_never_replayed_after_a_later_trap() {
    let mut m = Module::new();
    m.memory(1, None);
    m.export("bytes", 2, 0);
    m.export_func(
        "once",
        &[],
        &[],
        &[],
        Code::new()
            .i32(0)
            .i32(0)
            .mem(0x28, 0, 0)
            .i32(1)
            .op(0x6a)
            .mem(0x36, 0, 0)
            .i32(1)
            .i32(0)
            .op(0x6d)
            .op(0x1a),
    );
    let mut i = Instance::new(&m.build()).unwrap();
    assert_eq!(i.enable_b3().blocks, 3);
    assert_eq!(
        i.call("once", &[]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    assert_eq!(i.memory("bytes").unwrap()[0], 1);
}

#[test]
fn safepoints_keep_reference_slots_and_resume_only_once() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let t = m.ty(&[I32], &[I32, I64]);
    let f = m.import_func("env", "f", t);
    m.table(1, None);
    m.elements(0, 0, &[f]);
    let inner = m.func(t, &[], Code::new().get(0).i32(0).call_indirect(t, 0));
    let outer = m.export_func(
        "go",
        &[EXTERNREF, I32],
        &[EXTERNREF, I32, I64],
        &[],
        Code::new().get(0).get(1).call(inner),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32, ValueType::I64], 2),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(i.enable_b3().safepoints, 2);
    let args = [Value::ExternRef(Some(42)), Value::I32(81)];
    let suspend = || {
        let Turn::Import(call) = i.begin(outer, &args, 3).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.args, [Value::I32(81)]);
        assert_eq!(call.possible_handles().collect::<Vec<_>>(), [42, 42]);
        assert_eq!(i.fuel_left(), 0);
        call
    };
    let call = suspend();
    drop(suspend());
    let Turn::Returned(values) = i
        .resume(*call, &[Value::I32(7), Value::I64(11)], 100)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(values, [args[0], Value::I32(7), Value::I64(11)]);
    assert_eq!(i.fuel_left(), 0);
    assert_eq!(i.b3_report().ir_entries, 6);
    assert!(matches!(
        i.begin(outer, &args, 2),
        Err(CallError::Trap(Trap::OutOfFuel))
    ));
}

#[test]
fn tail_transfer_replaces_frame_and_ordinary_recursion_stays_bounded() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let target = m.func(ty, &[], Code::new().get(0).i32(1).op(0x6a));
    m.export_func(
        "tail",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).raw(&[0x12, target as u8]),
    );
    m.export_func(
        "normal",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).call(target),
    );
    m.export_func("recur", &[I32], &[I32], &[], Code::new().get(0).call(3));
    let mut i = Instance::with_limits(
        &m.build(),
        Limits {
            max_call_depth: 1,
            fuel: 2,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(i.enable_b3().compiled_functions, 4);
    assert_eq!(i.call("tail", &[Value::I32(8)]).unwrap(), [Value::I32(9)]);
    assert_eq!(i.fuel_left(), 0);
    for name in ["normal", "recur"] {
        assert_eq!(
            i.call(name, &[Value::I32(8)]),
            Err(CallError::Trap(Trap::StackOverflow))
        );
        assert_eq!(i.fuel_left(), 1);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_words_backedges_and_mixed_traps_have_distinct_counters() {
    let mut m = Module::new();
    m.export_func(
        "mul",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).op(0x6c).i32(5).op(0x6b),
    );
    m.export_func(
        "loop",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .loop_(&[0x40], Code::new().get(0).i32(1).op(0x6b).tee(0).br_if(0))
            .get(0),
    );
    m.export_func(
        "div",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(6).get(0).op(0x6d),
    );
    let bytes = m.build();
    let mut prepared = Instance::prepare(&bytes, Imports::new(), Limits::default()).unwrap();
    let report = prepared.enable_native_b3();
    assert!(report.native_bytes > 0);
    assert_eq!(report.native_blocks, 4);
    let mut i = prepared.finish(&bytes, 4).unwrap();
    assert_eq!(
        i.call("mul", &[Value::I32(i32::MAX), Value::I32(2)])
            .unwrap(),
        [Value::I32(-7)]
    );
    assert_eq!(i.call("loop", &[Value::I32(4)]).unwrap(), [Value::I32(0)]);
    assert_eq!(i.fuel_left(), 0);
    assert_eq!(i.b3_report().native_entries, 3);
    assert_eq!(i.b3_report().batched_backedges, 3);
    assert_eq!(i.b3_report().ir_entries, 0);
    assert_eq!(
        i.call("loop", &[Value::I32(5)]),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert_eq!(
        i.call("div", &[Value::I32(0)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    let report = i.b3_report();
    assert_eq!(report.ir_entries, 0);
    assert_eq!(report.native_entries, 5);
    assert_eq!(report.batched_backedges, 6);
    assert_eq!(report.native_branches, 8);
    assert_eq!(report.native_traps, 1);
    assert!(report.register_reuses > 0);
}

#[test]
fn conversion_exits_preserve_signed_zero_saturation_and_traps() {
    let mut m = Module::new();
    m.export_func("convert", &[F64], &[I32], &[], Code::new().get(0).op(0xaa));
    m.export_func(
        "sat",
        &[F64],
        &[I64],
        &[],
        Code::new().get(0).raw(&[0xfc, 7]),
    );
    m.export_func(
        "copy",
        &[F64, F64],
        &[I64],
        &[],
        Code::new().get(0).op(0x9e).get(1).op(0xa6).op(0xbd),
    );
    m.export_func("unsigned", &[I64], &[F32], &[], Code::new().get(0).op(0xb5));
    let bytes = m.build();
    let mut reference = Instance::new(&bytes).unwrap();
    let mut i = Instance::new(&bytes).unwrap();
    assert_eq!(i.enable_b3().compiled_functions, 4);
    for x in [f64::NAN, f64::INFINITY, -0.0, 0.5, 2147483648.0, -9.75] {
        for name in ["convert", "sat"] {
            let args = [Value::F64(x)];
            assert_eq!(i.call(name, &args), reference.call(name, &args));
        }
    }
    assert_eq!(
        i.call("copy", &[Value::F64(0.5), Value::F64(-1.0)])
            .unwrap(),
        [Value::I64(i64::MIN)]
    );
    assert_eq!(
        i.call("unsigned", &[Value::I64(-1)]).unwrap(),
        [Value::F32(u64::MAX as f32)]
    );
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_reference_calls_recover_after_suspension_and_drop_tail_frames() {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let f = m.import_func("env", "f", sig);
    m.table(1, None);
    m.elements(0, 0, &[f]);
    let entry = m.func(
        sig,
        &[],
        Code::new()
            .i32(6)
            .get(0)
            .ref_func(f)
            .raw(&[0x14, 0])
            .op(0x6a),
    );
    let tail = m.func(sig, &[], Code::new().get(0).ref_func(f).raw(&[0x15, 0]));
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 1),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    let report = i.enable_native_b3();
    assert_eq!(report.native_blocks, 3);
    for (index, depth, expected) in [(entry, 1, 10), (tail, 0, 4)] {
        let Turn::Import(call) = i.begin(index, &[Value::I32(9)], 2).unwrap() else {
            panic!()
        };
        assert_eq!(call.depth(), depth);
        assert_eq!(call.request.args, [Value::I32(9)]);
        let Turn::Returned(results) = i.resume(*call, &[Value::I32(4)], 10).unwrap() else {
            panic!()
        };
        assert_eq!(results, [Value::I32(expected)]);
        assert_eq!(i.fuel_left(), 0);
    }
    assert_eq!(i.b3_report().native_entries, 3);
    assert_eq!(i.b3_report().ir_entries, 0);
}

/// Holds one operand more than a block passes on while ending the block.
fn too_tall(global: u32) -> Code {
    let mut code = Code::new();
    for _ in 0..65 {
        code = code.i32(0);
    }
    code = code.global_get(global);
    for _ in 0..66 {
        code = code.op(0x1a);
    }
    code
}

#[test]
fn unsupported_suffix_declines_before_any_store_and_mixed_calls_resume() {
    let mut m = Module::new();
    m.memory(1, None);
    m.export("bytes", 2, 0);
    let g = m.global(I32, false, Code::new().i32(4));
    let ty = m.ty(&[], &[I32]);
    let callee = m.func(
        ty,
        &[],
        Code::new()
            .i32(0)
            .i32(0)
            .mem(0x28, 0, 0)
            .i32(1)
            .op(0x6a)
            .mem(0x36, 0, 0)
            // An untaken arm the tier cannot lower still disqualifies the
            // whole body: it carries 65 operands across a block boundary.
            .i32(0)
            .if_(&[0x40], too_tall(g), None)
            .global_get(g),
    );
    m.export_func(
        "mixed",
        &[],
        &[I32],
        &[],
        Code::new().i32(3).call(callee).op(0x6a),
    );
    let mut i = Instance::new(&m.build()).unwrap();
    let report = i.enable_b3();
    assert_eq!(
        (report.compiled_functions, report.interpreted_functions),
        (1, 1)
    );
    assert_eq!(i.memory("bytes").unwrap()[0], 0);
    assert_eq!(i.call("mixed", &[]).unwrap(), [Value::I32(7)]);
    assert_eq!(i.b3_report().ir_entries, 2);
    assert_eq!(i.memory("bytes").unwrap()[0], 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_signed_unsigned_and_float_operations_match_the_interpreter() {
    let mut m = Module::new();
    m.export_func(
        "cmp",
        &[I32, I32],
        &[I32, I32, I32, I32],
        &[],
        Code::new()
            .get(0)
            .get(1)
            .op(0x48)
            .get(0)
            .get(1)
            .op(0x49)
            .get(0)
            .get(1)
            .op(0x75)
            .get(0)
            .get(1)
            .op(0x76),
    );
    m.export_func(
        "cmp64",
        &[I64, I64],
        &[I32, I32],
        &[],
        Code::new().get(0).get(1).op(0x55).get(0).get(1).op(0x56),
    );
    m.export_func(
        "float",
        &[F64, F64],
        &[F64],
        &[],
        Code::new()
            .get(0)
            .get(1)
            .op(0xa3)
            .f64(2.0)
            .op(0xa2)
            .f64(1.0)
            .op(0xa1),
    );
    let bytes = m.build();
    let mut reference = Instance::new(&bytes).unwrap();
    let mut i = Instance::new(&bytes).unwrap();
    assert_eq!(i.enable_native_b3().native_blocks, 3);
    for (name, args) in [
        ("cmp", [Value::I32(-16), Value::I32(34)]),
        ("cmp64", [Value::I64(i64::MIN), Value::I64(0)]),
        ("float", [Value::F64(7.0), Value::F64(2.0)]),
        ("float", [Value::F64(-7.0), Value::F64(0.0)]),
    ] {
        assert_eq!(i.call(name, &args), reference.call(name, &args));
    }
    assert_eq!(i.b3_report().native_entries, 4);
    assert_eq!(i.b3_report().ir_entries, 0);
}

#[test]
fn compilation_budget_includes_expanded_nodes_and_survives_reinstallation() {
    let mut m = Module::new();
    for name in ["one", "two"] {
        m.export_func(name, &[I32, I32, I32], &[I32], &[], Code::new().get(0));
    }
    let mut i = Instance::new(&m.build()).unwrap();
    // Each body has only two instructions but imports three typed slots.
    for _ in 0..2 {
        let report = crate::wasm_compiler::install_bounded(
            &mut i.funcs,
            &i.linked.signatures,
            &i.linked.type_ids,
            9,
        );
        assert_eq!(report.compiled_functions, 1);
        assert_eq!(report.nodes, 7);
    }
    for name in ["one", "two"] {
        assert_eq!(i.call(name, &[Value::I32(9); 3]).unwrap(), [Value::I32(9)]);
    }
    assert_eq!(i.b3_report().ir_entries, 1);
    assert_eq!(i.enable_b3().compiled_functions, 2);
    assert_eq!(i.b3_report().ir_entries, 1);
}

fn count_module() -> Vec<u8> {
    let mut m = Module::new();
    m.export_func(
        "count",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .i32(10)
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .op(0x6a)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1)
            .op(0x6a),
    );
    m.build()
}

#[test]
fn hot_backedge_enters_with_a_live_prefix_and_charges_once() {
    let bytes = count_module();
    for fuel in [1, 2, 3, 5, 6] {
        let mut cold = Instance::new(&bytes).unwrap();
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(3);
        cold.set_fuel(fuel);
        hot.set_fuel(fuel);
        let args = [Value::I32(6)];
        assert_eq!(hot.call("count", &args), cold.call("count", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let p = hot.b3_profile(0).unwrap();
        assert_eq!((p.entries, p.backedges), (1, fuel - 1));
        assert_eq!(p.osr_entries, u64::from(fuel >= 3));
        assert_eq!(p.traps, u64::from(fuel < 6));
        assert_eq!(p.heat, 0);
        assert_eq!(cold.b3_profile(0), None);
        if fuel == 6 {
            let report = hot.b3_report();
            assert_eq!(
                report.native_entries + report.batched_backedges + report.ir_entries,
                5
            );
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            assert_eq!((report.native_entries, report.batched_backedges), (2, 3));
        }
    }
}

#[test]
fn stale_suspension_recovers_after_reentrant_recompilation() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let imported = m.import_func("env", "f", ty);
    let entry = m.func(ty, &[], Code::new().i32(7).get(0).call(imported).op(0x6a));
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 3),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let suspend = || {
        let Turn::Import(call) = i.begin(entry, &[Value::I32(10)], 2).unwrap() else {
            panic!()
        };
        *call
    };
    let old = suspend();
    i.invalidate_b3();
    assert_eq!(i.b3_report().compiled_functions, 0);
    let fresh = suspend();
    for (call, n) in [(old, 1), (fresh, 2)] {
        let Turn::Returned(v) = i.resume(call, &[Value::I32(n)], 50).unwrap() else {
            panic!()
        };
        assert_eq!(v, [Value::I32(n + 7)]);
        assert_eq!(i.fuel_left(), 0);
    }
    let p = i.b3_profile(entry).unwrap();
    assert_eq!((p.attempts, p.invalidations, p.stale_resumes), (2, 1, 1));
    let r = i.b3_report();
    assert_eq!(r.native_entries + r.ir_entries, 2);
}

#[test]
fn unsupported_hot_body_stays_cold_after_one_failed_compilation() {
    let mut m = Module::new();
    m.export_func(
        "wide",
        &[],
        &[I32],
        &[(65, I32)],
        Code::new().i32(4).tee(64),
    );
    let mut i = Instance::new(&m.build()).unwrap();
    i.enable_hot_b3(1);
    for _ in 0..4 {
        assert_eq!(i.call("wide", &[]).unwrap(), [Value::I32(4)]);
    }
    let p = i.b3_profile(0).unwrap();
    assert_eq!((p.entries, p.attempts, p.rejections), (4, 1, 1));
    assert_eq!(i.b3_report().compiled_functions, 0);
}

#[test]
fn switch_edges_keep_results_and_do_not_spend_fuel_on_synthetic_tests() {
    let mut m = Module::new();
    let switch = Code::new().i32(40).get(0).br_table(&[0, 1, 0], 2);
    let inner = Code::new().block(&[I32], switch).i32(1).op(0x6a);
    let outer = Code::new().block(&[I32], inner).i32(2).op(0x6a);
    m.export_func(
        "pick",
        &[I32],
        &[I32],
        &[],
        Code::new().block(&[I32], outer),
    );
    m.export_func(
        "default",
        &[],
        &[I32],
        &[],
        Code::new().i32(8).i32(-1).br_table(&[], 0),
    );
    let bytes = m.build();
    let mut i = Instance::new(&bytes).unwrap();
    i.enable_hot_b3(1);
    i.set_fuel(1);
    for (selector, expected) in [(0, 43), (1, 42), (2, 43), (3, 40), (-1, 40)] {
        assert_eq!(
            i.call("pick", &[Value::I32(selector)]).unwrap(),
            [Value::I32(expected)]
        );
        assert_eq!(i.fuel_left(), 0);
    }
    assert_eq!(i.call("default", &[]).unwrap(), [Value::I32(8)]);
    assert_eq!(i.b3_report().compiled_functions, 2);
    assert_eq!(i.b3_profile(0).unwrap().backedges, 0);
}

#[test]
fn switch_backedge_promotes_once_and_only_taken_loop_edges_tick() {
    let mut m = Module::new();
    let branch = Code::new()
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_table(&[1, 0], 0);
    m.export_func(
        "spin",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .block(&[0x40], Code::new().loop_(&[0x40], branch))
            .get(0),
    );
    let bytes = m.build();
    for fuel in [2, 3, 4] {
        let mut cold = Instance::new(&bytes).unwrap();
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(2);
        cold.set_fuel(fuel);
        hot.set_fuel(fuel);
        let args = [Value::I32(4)];
        assert_eq!(cold.call("spin", &args), hot.call("spin", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let p = hot.b3_profile(0).unwrap();
        assert_eq!((p.osr_entries, p.backedges), (1, fuel - 1));
    }
}

#[test]
fn hot_globals_and_tables_read_the_current_bindings() {
    let mut m = Module::new();
    m.import_global("env", "g", I32, true);
    let sig = m.ty(&[I32], &[I32]);
    let a = m.func(sig, &[], Code::new().get(0).global_get(0).op(0x6a));
    let b = m.func(sig, &[], Code::new().get(0).global_get(0).op(0x6b));
    m.table(1, Some(2));
    m.export("t", 1, 0);
    m.elements(0, 0, &[a]);
    let run = m.export_func(
        "run",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).i32(0).call_indirect(sig, 0),
    );
    m.export_func(
        "set",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .get(0)
            .global_set(0)
            .i32(0)
            .table_get(0)
            .i32(1)
            .table_grow(0),
    );
    m.export_func(
        "copy",
        &[],
        &[I32],
        &[],
        Code::new()
            .i32(0)
            .i32(1)
            .table_get(0)
            .table_set(0)
            .table_size(0),
    );
    let global = Global::new(Value::I32(5), true);
    let mut imports = Imports::new();
    imports.global("env", "g", &global);
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let table = i.exported_table("t").unwrap();
    assert_eq!(i.call("run", &[Value::I32(10)]).unwrap(), [Value::I32(15)]);
    assert_eq!(i.call("set", &[Value::I32(4)]).unwrap(), [Value::I32(1)]);
    assert_eq!(global.get(), Value::I32(4));
    table.set(0, Value::FuncRef(Some(b))).unwrap();
    assert_eq!(i.call("run", &[Value::I32(10)]).unwrap(), [Value::I32(6)]);
    global.set(Value::I32(2)).unwrap();
    table.set(0, Value::FuncRef(None)).unwrap();
    assert_eq!(
        i.call("run", &[Value::I32(10)]),
        Err(CallError::Trap(Trap::BadSignature))
    );
    assert_eq!(i.call("copy", &[]).unwrap(), [Value::I32(2)]);
    assert_eq!(i.call("run", &[Value::I32(10)]).unwrap(), [Value::I32(12)]);
    assert_eq!(i.b3_report().compiled_functions, 5);
    assert_eq!(i.b3_profile(run).unwrap().traps, 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_select_and_division_guard_operands_before_the_machine_divide() {
    let mut m = Module::new();
    m.export_func(
        "choose",
        &[I32, I32, I32],
        &[I32, I32],
        &[],
        Code::new()
            .get(0)
            .get(1)
            .get(2)
            .op(0x1b)
            .get(0)
            .get(1)
            .op(0x6d),
    );
    let bytes = m.build();
    let mut reference = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for (a, b, c) in [
        (i32::MIN, -1, 1),
        (-8, 0, 0),
        (13, -2, 1),
        (9, 3, 0),
        (i32::MIN, 1, -1),
    ] {
        let args = [Value::I32(a), Value::I32(b), Value::I32(c)];
        assert_eq!(hot.call("choose", &args), reference.call("choose", &args));
        assert_eq!(hot.fuel_left(), reference.fuel_left());
    }
    let report = hot.b3_report();
    assert_eq!(
        (
            report.native_entries,
            report.native_traps,
            report.ir_entries
        ),
        (5, 2, 0)
    );
    assert_eq!(hot.b3_profile(0).unwrap().traps, 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_memory_uses_checked_unaligned_windows_and_reguards_growth() {
    let mut m = Module::new();
    m.import_memory_limits("env", "m", 1, Some(2));
    m.export_func(
        "put",
        &[I32, I64],
        &[],
        &[],
        Code::new().get(0).get(1).mem(0x37, 0, 1),
    );
    m.export_func(
        "get",
        &[I32],
        &[I64],
        &[],
        Code::new().get(0).mem(0x29, 0, 1),
    );
    let memory = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &memory);
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let bits = 0x123456789abcdefi64;
    for addr in [0, 65527] {
        i.call("put", &[Value::I32(addr), Value::I64(bits)])
            .unwrap();
        assert_eq!(
            i.call("get", &[Value::I32(addr)]).unwrap(),
            [Value::I64(bits)]
        );
    }
    assert_eq!(i.b3_report().native_memory_entries, 4);
    for addr in [-1, 65528] {
        assert_eq!(
            i.call("put", &[Value::I32(addr), Value::I64(0)]),
            Err(CallError::Trap(Trap::OutOfBoundsMemory))
        );
        assert_eq!(
            i.call("get", &[Value::I32(addr)]),
            Err(CallError::Trap(Trap::OutOfBoundsMemory))
        );
    }
    assert_eq!(memory.read(65528, 8).unwrap(), bits.to_le_bytes());
    assert_eq!(memory.grow(1), Some(1));
    for _ in 0..2 {
        i.call("put", &[Value::I32(65536), Value::I64(-7)]).unwrap();
        assert_eq!(
            i.call("get", &[Value::I32(65536)]).unwrap(),
            [Value::I64(-7)]
        );
    }
    let r = i.b3_report();
    assert_eq!((r.native_memory_entries, r.relocation_exits), (6, 2));
    assert_eq!(memory.grow(0), Some(2));
    assert_eq!(i.call("get", &[Value::I32(0)]).unwrap(), [Value::I64(bits)]);
    assert_eq!(i.b3_report().relocation_exits, 3);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn suspended_native_load_rechecks_memory_after_a_host_turn() {
    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    let f = m.import_func("env", "f", ty);
    m.import_memory_limits("env", "m", 1, Some(2));
    let entry = m.export_func(
        "read",
        &[I32],
        &[I64],
        &[],
        Code::new().get(0).call(f).mem(0x29, 0, 0),
    );
    let memory = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &memory);
    imports.function("env", "f", HostFunction::suspending(&[], &[], 0));
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    for addr in [0, 65536, 65537] {
        let Turn::Import(call) = i.begin(entry, &[Value::I32(addr)], 2).unwrap() else {
            panic!()
        };
        if addr == 65536 {
            assert_eq!(memory.grow(1), Some(1));
        }
        assert!(memory.write(addr as usize, &i64::from(addr).to_le_bytes()));
        let Turn::Returned(v) = i.resume(*call, &[], 2).unwrap() else {
            panic!()
        };
        assert_eq!(v, [Value::I64(i64::from(addr))]);
        assert_eq!(i.fuel_left(), 0);
    }
    let r = i.b3_report();
    assert_eq!((r.native_memory_entries, r.relocation_exits), (2, 1));
}

#[test]
fn hot_trap_profile_recovers_the_exact_instruction_and_admission_failure() {
    let mut m = Module::new();
    m.export_func(
        "two",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().i32(18).get(0).op(0x6d).get(1).op(0x6d),
    );
    let mut i = Instance::new(&m.build()).unwrap();
    i.enable_hot_b3(1);
    i.set_fuel(2);
    for (a, b, pc) in [(0, 3, 2), (3, 0, 4)] {
        assert_eq!(
            i.call("two", &[Value::I32(a), Value::I32(b)]),
            Err(CallError::Trap(Trap::DivisionByZero))
        );
        let profile = i.b3_profile(0).unwrap();
        let point = profile.last_trap.unwrap();
        assert_eq!(
            (point.pc, point.fuel, point.trap),
            (Some(pc), 1, Trap::DivisionByZero)
        );
    }
    i.set_fuel(0);
    assert_eq!(
        i.call("two", &[Value::I32(1); 2]),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert_eq!(i.b3_profile(0).unwrap().last_trap.unwrap().pc, None);
    i.set_fuel(1);
    assert_eq!(
        i.call("two", &[Value::I32(3), Value::I32(2)]).unwrap(),
        [Value::I32(3)]
    );
    assert_eq!(i.b3_profile(0).unwrap().attempts, 1);
}

#[test]
fn osr_profile_survives_a_cancelled_host_turn_with_live_roots() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let void = m.ty(&[], &[]);
    let host = m.import_func("env", "f", void);
    let entry = m.export_func(
        "call",
        &[EXTERNREF, I32],
        &[EXTERNREF],
        &[],
        Code::new()
            .get(0)
            .ref_null_extern()
            .set(0)
            .loop_(&[0x40], Code::new().get(1).i32(1).op(0x6b).tee(1).br_if(0))
            .call(host),
    );
    let mut imports = Imports::new();
    imports.function("env", "f", HostFunction::suspending(&[], &[], 3));
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(3);
    let args = [Value::ExternRef(Some(12)), Value::I32(5)];
    let suspend = || {
        let Turn::Import(call) = i.begin(entry, &args, 6).unwrap() else {
            panic!()
        };
        assert_eq!(call.possible_handles().collect::<Vec<_>>(), [12]);
        assert_eq!(i.fuel_left(), 0);
        *call
    };
    let first = suspend();
    drop(suspend());
    let Turn::Returned(values) = i.resume(first, &[], 80).unwrap() else {
        panic!()
    };
    assert_eq!(values, [args[0]]);
    let p = i.b3_profile(entry).unwrap();
    let entry = p.last_osr.unwrap();
    assert_eq!((entry.pc, entry.slots, entry.fuel), (3, 3, 3));
    assert_eq!(
        (
            p.entries,
            p.backedges,
            p.host_exits,
            p.vm_exits,
            p.osr_entries
        ),
        (2, 8, 2, 2, 1)
    );
    if entry.native {
        assert_eq!(p.native_backedges, 6);
    } else {
        assert_eq!(p.native_backedges, 0);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn repeated_call_module() -> Vec<u8> {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let step = m.func(sig, &[], Code::new().get(0).i32(3).op(0x6a));
    m.export_func(
        "count",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .call(step)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1),
    );
    m.build()
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "bounded release timing, exclude compilation and module setup"]
fn bounded_native_dispatch_timing() {
    use std::hint::black_box;
    use std::time::Instant;
    for (name, bytes, expected, fuel) in [
        ("sum", count_module(), 2090, 64),
        ("calls", repeated_call_module(), 192, 128),
    ] {
        let mut i = Instance::new(&bytes).unwrap();
        i.enable_hot_b3(2);
        i.set_fuel(fuel);
        let run = |i: &mut Instance| {
            let value = i.call("count", &[Value::I32(black_box(64))]).unwrap();
            assert_eq!(value, [Value::I32(expected)]);
            assert_eq!(i.fuel_left(), 0);
        };
        for _ in 0..3 {
            run(&mut i);
        }
        let before = i.b3_report();
        let mut samples = [0u128; 7];
        for ns in &mut samples {
            let start = Instant::now();
            for _ in 0..32 {
                run(&mut i);
            }
            *ns = start.elapsed().as_nanos() / 32;
        }
        samples.sort_unstable();
        let after = i.b3_report();
        let invocations = 7 * 32;
        let repeats = after.batched_backedges - before.batched_backedges;
        let direct = after.direct_calls - before.direct_calls;
        let calls = name == "calls";
        assert_eq!(
            after.native_entries - before.native_entries,
            invocations * if calls { 2 } else { 3 }
        );
        assert_eq!(after.ir_entries, before.ir_entries);
        assert_eq!(repeats, invocations * 63);
        assert_eq!(direct, if calls { invocations * 64 } else { 0 });
        eprintln!(
            "{name}: median={} ns/export min={} max={} native={} ir={} batched={repeats} inlined={direct}",
            samples[3],
            samples[0],
            samples[6],
            after.native_entries - before.native_entries,
            after.ir_entries - before.ir_entries
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_backedges_batch_and_yield_across_the_exact_fuel_boundary() {
    let bytes = count_module();
    for fuel in [1, 63, 64, 65, 66, 67] {
        let mut cold = Instance::new(&bytes).unwrap();
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(1);
        cold.set_fuel(fuel);
        hot.set_fuel(fuel);
        let args = [Value::I32(66)];
        assert_eq!(hot.call("count", &args), cold.call("count", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let stats = hot.b3_report();
        let profile = hot.b3_profile(0).unwrap();
        let visits = fuel.min(66);
        assert_eq!(stats.native_branches, visits);
        assert_eq!(profile.backedges, visits - 1);
        assert_eq!(profile.native_backedges, visits - 1);
        assert_eq!(stats.batched_backedges, visits - visits.div_ceil(64));
        assert_eq!(
            stats.native_entries,
            1 + visits.div_ceil(64) + u64::from(fuel >= 66)
        );
        assert_eq!(stats.ir_entries, 0);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_local_calls_keep_frame_costs_across_native_repeats() {
    let bytes = repeated_call_module();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    let args = [Value::I32(64)];
    assert_eq!(hot.call("count", &args).unwrap(), [Value::I32(192)]);
    let before = hot.b3_report();
    assert_eq!(before.direct_sites, 1);
    assert!(before.direct_calls > 0);
    let mut cold = Instance::new(&bytes).unwrap();
    for fuel in [0, 1, 2, 3, 4, 5, 125, 126, 127, 128, 129] {
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        let report = hot.b3_report();
        let caller = hot.b3_profile(1).unwrap();
        let callee = hot.b3_profile(0).unwrap();
        assert_eq!(hot.call("count", &args), cold.call("count", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let after = hot.b3_report();
        let calls = (fuel / 2).min(64);
        assert_eq!(after.direct_calls - report.direct_calls, calls);
        assert_eq!(hot.b3_profile(0).unwrap().entries - callee.entries, calls);
        assert_eq!(
            hot.b3_profile(1).unwrap().backedges - caller.backedges,
            (fuel.saturating_sub(1) / 2).min(63)
        );
        if fuel == 128 {
            assert_eq!(after.native_entries - report.native_entries, 2);
        }
    }
    hot.invalidate_b3();
    assert_eq!(hot.b3_report().direct_sites, 0);
    assert_eq!(hot.call("count", &args).unwrap(), [Value::I32(192)]);
    assert_eq!(hot.b3_report().direct_sites, 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_warm_direct_site_checks_the_current_stack_and_depth() {
    let bytes = repeated_call_module();
    let mut hot = Instance::with_limits(
        &bytes,
        Limits {
            max_stack_slots: 7,
            max_call_depth: 2,
            ..Limits::default()
        },
    )
    .unwrap();
    hot.enable_hot_b3(1);
    let args = [Value::I32(4)];
    assert_eq!(hot.call("count", &args).unwrap(), [Value::I32(12)]);
    let before = hot.b3_report();
    assert_eq!(before.direct_sites, 1);
    for occupied in [(1, 0), (0, 3)] {
        assert!(matches!(
            hot.begin_bounded(1, &args, 8, occupied),
            Err(CallError::Trap(Trap::StackOverflow))
        ));
        assert_eq!(hot.fuel_left(), 7);
    }
    let after = hot.b3_report();
    assert_eq!(after.direct_calls, before.direct_calls);
    assert!(after.direct_misses > 0);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_subword_memory_preserves_adjacent_bytes_signedness_and_last_page_access() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("bytes", 2, 0);
    for op in 0x28..=0x35 {
        let result = match op {
            0x28 | 0x2c..=0x2f => I32,
            0x2a => F32,
            0x2b => F64,
            _ => I64,
        };
        m.export_func(
            &format!("load{op}"),
            &[I32],
            &[result],
            &[],
            Code::new().get(0).mem(op, 0, 1),
        );
    }
    for (op, ty) in [
        (0x36, I32),
        (0x38, F32),
        (0x3a, I32),
        (0x3b, I32),
        (0x3c, I64),
        (0x3d, I64),
        (0x3e, I64),
    ] {
        m.export_func(
            &format!("store{op}"),
            &[I32, ty],
            &[],
            &[],
            Code::new().get(0).get(1).mem(op, 0, 1),
        );
    }
    m.data(0, &[9, 0x81, 0x80, 0x21, 0xfe, 0x0a, 0x82, 0x80, 0x3f, 9]);
    let bytes = m.build();
    let mut reference = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for op in 0x28..=0x35 {
        let name = format!("load{op}");
        for addr in [0, 65534, -1] {
            let args = [Value::I32(addr)];
            assert_eq!(
                hot.call(&name, &args),
                reference.call(&name, &args),
                "{name}"
            );
        }
    }
    assert_eq!(hot.b3_report().native_narrow_entries, 12);
    for (op, v) in [
        (0x36, Value::I32(12345)),
        (0x38, Value::F32(-0.0)),
        (0x3a, Value::I32(-1)),
        (0x3b, Value::I32(-3)),
        (0x3c, Value::I64(2)),
        (0x3d, Value::I64(42)),
        (0x3e, Value::I64(-9)),
    ] {
        let name = format!("store{op}");
        for addr in [0, 65534, -1] {
            let args = [Value::I32(addr), v];
            assert_eq!(
                hot.call(&name, &args),
                reference.call(&name, &args),
                "{name}"
            );
            for range in [0..10, 65532..65536] {
                assert_eq!(
                    hot.memory("bytes").unwrap()[range.clone()],
                    reference.memory("bytes").unwrap()[range]
                );
            }
        }
    }
    assert_eq!(hot.b3_report().native_narrow_entries, 19);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn mixed_native_arithmetic_preserves_rounding_wraps_and_signed_zeros() {
    let mut m = Module::new();
    m.export_func(
        "bits",
        &[I32, I64, F32, F64],
        &[I32, I32, I64, I64, I32, I64, I32, I64],
        &[],
        Code::new()
            .get(0)
            .op(0xb2)
            .op(0xbc)
            .get(1)
            .op(0xb4)
            .op(0xbc)
            .get(0)
            .op(0xb7)
            .op(0xbd)
            .get(1)
            .op(0xb9)
            .op(0xbd)
            .get(3)
            .op(0xb6)
            .op(0xbc)
            .get(2)
            .op(0xbb)
            .op(0xbd)
            .get(2)
            .op(0x8b)
            .op(0x8c)
            .op(0xbc)
            .get(3)
            .op(0x99)
            .op(0x9a)
            .op(0xbd),
    );
    m.export_func(
        "math",
        &[I64, F32, F32],
        &[I64, I32],
        &[],
        Code::new()
            .get(0)
            .i64(5)
            .op(0x7e)
            .i64(-8)
            .op(0x83)
            .get(1)
            .get(2)
            .op(0x92)
            .f32(1.5)
            .op(0x93)
            .f32(3.0)
            .op(0x94)
            .get(2)
            .op(0x95)
            .op(0xbc),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for (x, y, a, b) in [
        (i32::MAX, i64::MIN, -0.0, -0.0),
        (
            -19,
            (1i64 << 60) + (1i64 << 36) + 1,
            1.25,
            1.0 + 2f64.powi(-24),
        ),
        (17, i64::MAX, f32::INFINITY, f64::NEG_INFINITY),
        (
            0,
            -13,
            f32::from_bits(0xffc0_0042),
            f64::from_bits(0xfff8_0000_0000_0042),
        ),
    ] {
        let args = [Value::I32(x), Value::I64(y), Value::F32(a), Value::F64(b)];
        assert_eq!(hot.call("bits", &args), cold.call("bits", &args));
    }
    for (a, b) in [(1.125, 2.5), (-3.0, 0.0), (0.0, -0.0)] {
        let args = [Value::I64(i64::MAX), Value::F32(a), Value::F32(b)];
        assert_eq!(hot.call("math", &args), cold.call("math", &args));
    }
    let r = hot.b3_report();
    assert_eq!((r.native_entries, r.ir_entries), (7, 0));
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_direct_mixed_loop_preserves_callee_charge_and_f32_precision() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[F32]);
    let term = m.func(ty, &[], Code::new().get(0).op(0xb2).f32(0.25).op(0x94));
    m.export_func(
        "sum",
        &[I32],
        &[F64],
        &[(1, F32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .call(term)
                    .op(0x92)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1)
            .op(0xbb),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    for fuel in [32, 29, 30, 31] {
        let args = [Value::I32(16)];
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        assert_eq!(hot.call("sum", &args), cold.call("sum", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
    }
    let r = hot.b3_report();
    assert_eq!(r.ir_entries, 0);
    assert!(r.direct_calls > 48);
    assert!(r.native_entries < 20);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_code_retires_while_its_outer_caller_is_suspended() {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let host = m.import_func("env", "f", sig);
    let step = m.func(sig, &[], Code::new().get(0).i32(1).op(0x6a));
    let inner = m.func(sig, &[], Code::new().get(0).call(step).i32(3).op(0x6c));
    let entry = m.func(
        sig,
        &[],
        Code::new().get(0).call(inner).call(host).i32(7).op(0x6a),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 8),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let suspend = || {
        let Turn::Import(call) = i.begin(entry, &[Value::I32(10)], 4).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.args, [Value::I32(33)]);
        assert_eq!(i.fuel_left(), 0);
        *call
    };
    drop(suspend());
    let old = suspend();
    assert_eq!(i.b3_report().direct_calls, 1);
    i.invalidate_b3();
    assert_eq!(i.b3_report().native_bytes, 0);
    drop(suspend());
    let fresh = suspend();
    assert_eq!(i.b3_report().direct_calls, 1);
    for (call, n) in [(old, 1), (fresh, 2)] {
        let Turn::Returned(values) = i.resume(call, &[Value::I32(n)], 9).unwrap() else {
            panic!()
        };
        assert_eq!(values, [Value::I32(n + 7)]);
        assert_eq!(i.fuel_left(), 0);
    }
    let p = i.b3_profile(entry).unwrap();
    assert_eq!((p.stale_resumes, p.vm_exits), (1, 4));
}

// Control flow fixtures deliberately share neither mutable state nor a
// wall-clock stopping condition with the code they measure.
fn control_module() -> Vec<u8> {
    let mut m = Module::new();
    let pass = m.ty(&[I32], &[I32]);
    let alternate = Code::new()
        .get(0)
        .i32(1)
        .op(0x71)
        .if_(&[I32], Code::new().i32(1), Some(Code::new().i32(3)))
        .op(0x6a)
        .get(0)
        .i32(3)
        .op(0x46)
        .br_if(1)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_if(0);
    m.export_func(
        "branch",
        &[I32],
        &[I32],
        &[],
        Code::new().block(&[I32], Code::new().i32(0).loop_(&[pass as u8], alternate)),
    );
    let inner = Code::new()
        .get(2)
        .get(0)
        .get(1)
        .op(0x6a)
        .op(0x6a)
        .set(2)
        .get(1)
        .i32(1)
        .op(0x6b)
        .tee(1)
        .br_if(0);
    let outer = Code::new()
        .i32(6)
        .set(1)
        .loop_(&[0x40], inner)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_if(0);
    m.export_func(
        "nested",
        &[I32],
        &[I32],
        &[(2, I32)],
        Code::new().loop_(&[0x40], outer).get(2),
    );
    let select = Code::new()
        .get(1)
        .get(0)
        .i32(3)
        .op(0x71)
        .br_table(&[0, 1], 2);
    let middle = Code::new().block(&[I32], select).i32(1).op(0x6a);
    let top = Code::new().block(&[I32], middle).i32(2).op(0x6a);
    m.export_func(
        "switch",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .block(&[I32], top)
                    .i32(1)
                    .op(0x6a)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1),
    );
    m.build()
}

const CONTROL_CASES: [(&str, i32, i32, u64); 3] = [
    ("branch", 32, 60, 30),
    ("nested", 8, 384, 48),
    ("switch", 32, 72, 32),
];

#[test]
fn control_results_and_backedge_costs_match_the_interpreter() {
    let bytes = control_module();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(3);
    for (name, n, result, exact) in CONTROL_CASES {
        for fuel in [exact, 1, 2, 3, 6, 7, exact - 1, exact + 1] {
            let args = [Value::I32(n)];
            cold.set_fuel(fuel);
            hot.set_fuel(fuel);
            let expected = cold.call(name, &args);
            if fuel >= exact {
                assert_eq!(expected, Ok(vec![Value::I32(result)]), "{name}");
            } else {
                assert_eq!(expected, Err(CallError::Trap(Trap::OutOfFuel)));
            }
            assert_eq!(hot.call(name, &args), expected);
            assert_eq!(hot.fuel_left(), cold.fuel_left());
        }
    }
    assert_eq!(hot.b3_report().compiled_functions, 3);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "fixed release sample of branch, nested and switch loops"]
fn bounded_control_timing() {
    use std::{hint::black_box, time::Instant};
    let mut i = Instance::new(&control_module()).unwrap();
    i.enable_hot_b3(3);
    for (index, (name, n, result, fuel)) in CONTROL_CASES.into_iter().enumerate() {
        i.set_fuel(fuel);
        let run = |i: &mut Instance| {
            let output = i.call(name, &[Value::I32(black_box(n))]).unwrap();
            assert_eq!(output, [Value::I32(result)]);
            assert_eq!(i.fuel_left(), 0);
        };
        for _ in 0..3 {
            run(&mut i);
        }
        let before = i.b3_report();
        let profile = index as u32;
        let edges = i.b3_profile(profile).unwrap().native_backedges;
        let mut samples = [0u128; 7];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..32 {
                run(&mut i);
            }
            *sample = start.elapsed().as_nanos() / 32;
        }
        samples.sort_unstable();
        let after = i.b3_report();
        let native_edges = i.b3_profile(profile).unwrap().native_backedges - edges;
        assert_eq!(native_edges, 224 * (fuel - 1));
        assert_eq!(before.ir_entries, after.ir_entries);
        eprintln!(
            "{name} median={} ns/export min={} max={} entries={} edges={native_edges} ir={}",
            samples[3],
            samples[0],
            samples[6],
            after.native_entries - before.native_entries,
            after.ir_entries - before.ir_entries
        );
    }
}

#[test]
fn typed_loop_swaps_parameters_and_duplicates_surviving_values() {
    let mut m = Module::new();
    let pair = m.ty(&[I32, I32], &[I32, I32]);
    let rotate = Code::new()
        .set(1)
        .set(2)
        .get(1)
        .get(2)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_if(0);
    m.export_func(
        "swap",
        &[I32],
        &[I32, I32, I32],
        &[(2, I32)],
        Code::new()
            .i32(11)
            .i32(22)
            .loop_(&[pair as u8], rotate)
            .get(1),
    );
    let bytes = m.build();
    let mut i = Instance::new(&bytes).unwrap();
    i.enable_hot_b3(1);
    for (n, expected) in [(1, [22, 11, 22]), (2, [11, 22, 11]), (9, [22, 11, 22])] {
        i.set_fuel(n as u64);
        assert_eq!(
            i.call("swap", &[Value::I32(n)]).unwrap(),
            expected.map(Value::I32)
        );
        assert_eq!(i.fuel_left(), 0);
    }
    assert_eq!(i.b3_report().compiled_functions, 1);
}

#[test]
fn typed_switch_edges_preserve_reference_and_float_results_at_different_heights() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let pair = m.ty(&[], &[EXTERNREF, F64]);
    let inner = Code::new().get(1).get(2).get(0).br_table(&[0, 1], 1);
    let outer = Code::new()
        .i32(99)
        .block(&[pair as u8], inner)
        .set(2)
        .set(1)
        .op(0x1a)
        .get(1)
        .get(2)
        .op(0x9a);
    m.export_func(
        "join",
        &[I32, EXTERNREF, F64],
        &[EXTERNREF, F64],
        &[],
        Code::new().block(&[pair as u8], outer),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for n in [-1, 0, 1, 2] {
        let args = [Value::I32(n), Value::ExternRef(Some(42)), Value::F64(7.25)];
        let results = hot.call("join", &args).unwrap();
        assert_eq!(results, cold.call("join", &args).unwrap());
        assert_eq!(
            results,
            [args[1], Value::F64(if n == 0 { -7.25 } else { 7.25 })]
        );
    }
    assert_eq!(hot.b3_report().compiled_functions, 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_regions_link_whole_loops_and_yield_at_pending_edges() {
    let bytes = control_module();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for (name, n, result, exact) in CONTROL_CASES {
        hot.set_fuel(exact);
        assert_eq!(
            hot.call(name, &[Value::I32(n)]),
            Ok(vec![Value::I32(result)])
        );
        assert_eq!(hot.fuel_left(), 0);
    }
    let r = hot.b3_report();
    assert_eq!(
        (r.regions, r.region_entries, r.native_entries, r.ir_entries),
        (3, 3, 3, 0),
        "{r:?}"
    );
    assert_eq!(r.batched_backedges, 29 + 47 + 31);
    for fuel in [63, 64, 65, 71, 72] {
        let mut cold = Instance::new(&bytes).unwrap();
        cold.enable_hot_b3(100);
        cold.set_fuel(fuel);
        hot.set_fuel(fuel);
        let before = hot.b3_report();
        let args = [Value::I32(12)];
        assert_eq!(hot.call("nested", &args), cold.call("nested", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        assert_eq!(
            hot.b3_report().region_entries - before.region_entries,
            1 + u64::from(fuel > 64)
        );
        if fuel < 72 {
            assert_eq!(
                hot.b3_profile(1).unwrap().last_trap,
                cold.b3_profile(1).unwrap().last_trap
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_regions_charge_edges_before_trapping_division() {
    let mut m = Module::new();
    let body = Code::new()
        .i32(12)
        .get(0)
        .i32(2)
        .op(0x6b)
        .op(0x6d)
        .op(0x1a)
        .get(0)
        .i32(1)
        .op(0x71)
        .if_(&[0x40], Code::new().i32(1).op(0x1a), None)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .br_if(0);
    m.export_func("run", &[I32], &[], &[], Code::new().loop_(&[0x40], body));
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    for fuel in [10, 3, 4, 5] {
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        let args = [Value::I32(6)];
        let expected = cold.call("run", &args);
        assert_eq!(
            expected,
            Err(CallError::Trap(if fuel < 5 {
                Trap::OutOfFuel
            } else {
                Trap::DivisionByZero
            }))
        );
        assert_eq!(hot.call("run", &args), expected);
        let h = hot.b3_profile(0).unwrap();
        let c = cold.b3_profile(0).unwrap();
        assert_eq!(
            (h.last_trap, h.native_backedges),
            (c.last_trap, c.backedges)
        );
        assert_eq!(hot.fuel_left(), cold.fuel_left());
    }
    let r = hot.b3_report();
    assert_eq!((r.region_entries, r.native_traps), (4, 2));
}

#[test]
fn typed_loop_handoff_keeps_roots_and_resume_slots_across_invalidation() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let pass = m.ty(&[I32], &[I32]);
    let host = m.import_func("env", "f", pass);
    let body = Code::new()
        .get(1)
        .i32(1)
        .op(0x71)
        .if_(&[I32], Code::new().i32(1), Some(Code::new().i32(3)))
        .op(0x6a)
        .get(1)
        .i32(1)
        .op(0x6b)
        .tee(1)
        .br_if(0);
    let entry = m.export_func(
        "run",
        &[EXTERNREF, I32],
        &[EXTERNREF, F64, I32],
        &[],
        Code::new()
            .get(0)
            .ref_null_extern()
            .set(0)
            .f64(-3.5)
            .i32(0)
            .loop_(&[pass as u8], body)
            .call(host)
            .i32(2)
            .op(0x6a),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 4),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(3);
    let suspend = |handle| {
        let args = [Value::ExternRef(Some(handle)), Value::I32(10)];
        let Turn::Import(call) = i.begin(entry, &args, 11).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.args, [Value::I32(20)]);
        assert_eq!(call.possible_handles().collect::<Vec<_>>(), [handle]);
        assert_eq!(i.fuel_left(), 0);
        *call
    };
    let old = suspend(7);
    drop(suspend(8));
    let before = i.b3_report();
    assert_eq!(i.b3_profile(entry).unwrap().osr_entries, 1);
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        assert_eq!(
            (
                before.regions,
                before.region_entries,
                before.region_handoffs
            ),
            (1, 2, 2)
        );
    }
    i.invalidate_b3();
    assert_eq!(i.b3_report().native_bytes, 0);
    let fresh = suspend(9);
    for (turn, handle, n) in [(fresh, 9, 6), (old, 7, 4)] {
        assert_eq!(turn.possible_handles().collect::<Vec<_>>(), [handle]);
        let Turn::Returned(out) = i.resume(turn, &[Value::I32(n)], 10).unwrap() else {
            panic!()
        };
        assert_eq!(
            out,
            [
                Value::ExternRef(Some(handle)),
                Value::F64(-3.5),
                Value::I32(n + 2)
            ]
        );
        assert_eq!(i.fuel_left(), 0);
    }
    let p = i.b3_profile(entry).unwrap();
    assert_eq!((p.stale_resumes, p.vm_exits, p.backedges), (1, 3, 27));
}

#[test]
fn typed_join_reaches_trapping_arithmetic_once() {
    let mut m = Module::new();
    let choice = Code::new().i64(42).get(0).br_table(&[0, 1], 1);
    let inner = Code::new().block(&[I64], choice).i64(6).op(0x7c);
    m.export_func(
        "run",
        &[I32, I64],
        &[I64],
        &[],
        Code::new().block(&[I64], inner).get(1).op(0x7f),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for (n, d) in [(0, 6), (1, 0), (-1, 6), (0, 0)] {
        let args = [Value::I32(n), Value::I64(d)];
        let result = cold.call("run", &args);
        assert_eq!(hot.call("run", &args), result);
        if d == 0 {
            assert_eq!(result, Err(CallError::Trap(Trap::DivisionByZero)));
        } else {
            assert_eq!(result, Ok(vec![Value::I64(if n == 0 { 8 } else { 7 })]));
        }
        assert_eq!(
            hot.b3_profile(0).unwrap().last_trap,
            cold.b3_profile(0).unwrap().last_trap
        );
        assert_eq!(hot.fuel_left(), cold.fuel_left());
    }
    let r = hot.b3_report();
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        // The division has machine code too, so nothing is handed to the
        // portable evaluator; its trap origin is compared above.
        assert_eq!((r.region_handoffs, r.ir_entries), (0, 0));
    } else {
        assert!(r.ir_entries >= 4);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn alternate_direct_shapes_guard_local_space_and_resume_at_a_common_join() {
    let mut m = Module::new();
    let pass = m.ty(&[I32], &[I32]);
    let pair = m.ty(&[I32, I32], &[I32, I32]);
    let one = m.func(
        pass,
        &[(2, I32)],
        Code::new().get(1).get(0).op(0x6a).tee(2).get(2).op(0x6a),
    );
    let two = m.func(pair, &[], Code::new().get(1).get(0));
    let a = Code::new().get(0).call(one);
    let b = Code::new().get(0).i32(11).call(two).op(0x6b);
    let entry = m.export_func(
        "choose",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .get(0)
            .i32(1)
            .op(0x71)
            .if_(&[I32], a, Some(b))
            .i32(1)
            .op(0x6a),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::with_limits(
        &bytes,
        Limits {
            max_stack_slots: 6,
            max_call_depth: 2,
            ..Default::default()
        },
    )
    .unwrap();
    hot.enable_hot_b3(1);
    for n in [3, 4, 1, 2, 5, 6] {
        let args = [Value::I32(n)];
        for fuel in [2, 1, 3] {
            hot.set_fuel(fuel);
            cold.set_fuel(fuel);
            let result = cold.call("choose", &args);
            if fuel >= 2 {
                assert_eq!(
                    result,
                    Ok(vec![Value::I32(if n % 2 == 1 {
                        2 * n + 1
                    } else {
                        12 - n
                    })])
                );
            }
            assert_eq!(hot.call("choose", &args), result);
            assert_eq!(hot.fuel_left(), cold.fuel_left());
        }
    }
    let stats = hot.b3_report();
    assert_eq!(
        (stats.direct_sites, stats.direct_calls),
        (2, 10),
        "{stats:?}"
    );
    assert_eq!(hot.b3_profile(one).unwrap().entries, 6);
    assert_eq!(hot.b3_profile(two).unwrap().entries, 6);
    // Only the unary callee needs six slots. Missing room for its locals
    // must win over a simultaneous shortage of call fuel.
    for fuel in [1, 2] {
        assert!(matches!(
            hot.begin_bounded(entry, &[Value::I32(3)], fuel, (0, 1)),
            Err(CallError::Trap(Trap::StackOverflow))
        ));
        assert_eq!(hot.fuel_left(), fuel - 1);
    }
    assert_eq!(hot.b3_report().direct_misses, 1);
    assert_eq!(hot.b3_report().direct_calls, 10);
    let Turn::Returned(values) = hot
        .begin_bounded(entry, &[Value::I32(4)], 2, (0, 1))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(values, [Value::I32(8)]);
    assert_eq!(hot.b3_report().direct_calls, 11);
    hot.invalidate_b3();
    assert_eq!(hot.b3_report().direct_sites, 0);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn adjacent_direct_sites_recheck_fuel_before_a_different_signature() {
    let mut m = Module::new();
    let one = m.ty(&[I32], &[I32]);
    let two = m.ty(&[I32, I32], &[I32]);
    let scale = m.func(
        one,
        &[(1, I32)],
        Code::new().get(0).i32(3).op(0x6c).set(1).get(1),
    );
    let combine = m.func(two, &[], Code::new().get(0).get(1).op(0x6b));
    m.export_func(
        "run",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(20).get(0).call(scale).call(combine),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    let args = [Value::I32(5)];
    assert_eq!(hot.call("run", &args).unwrap(), [Value::I32(5)]);
    for fuel in [3, 0, 1, 2, 3, 4] {
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        let before = hot.b3_report();
        assert_eq!(hot.call("run", &args), cold.call("run", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let report = hot.b3_report();
        assert_eq!(report.direct_sites, 2);
        assert_eq!(
            report.direct_calls - before.direct_calls,
            fuel.saturating_sub(1).min(2)
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn linked_entries_share_the_existing_native_block_budget() {
    let mut i = Instance::new(&control_module()).unwrap();
    let report = i.enable_b3();
    assert!(report.blocks > 3);
    for _ in 0..2 {
        crate::wasm_compiler::emit_bounded(&mut i.funcs, report.blocks - 1, &i.state.memory);
        let r = i.b3_report();
        assert_eq!(r.native_blocks, report.blocks - 1);
        assert_eq!(r.regions, 2);
    }
    for (name, n, y, fuel) in CONTROL_CASES {
        i.set_fuel(fuel);
        assert_eq!(i.call(name, &[Value::I32(n)]).unwrap(), [Value::I32(y)]);
        assert_eq!(i.fuel_left(), 0);
    }
    let r = i.b3_report();
    assert_eq!(r.region_entries, 2);
    assert!(r.ir_entries > 0);
}

#[test]
fn switch_backedge_swaps_typed_arguments_and_charges_only_taken_branches() {
    let mut m = Module::new();
    let pair = m.ty(&[I32, I32], &[I32, I32]);
    let result = m.ty(&[], &[I32, I32]);
    // The first label exits, the second and the default go back via a
    // synthetic comparison block. They must charge at the real switch PC.
    let body = Code::new()
        .set(1)
        .set(2)
        .get(1)
        .get(2)
        .get(0)
        .i32(1)
        .op(0x6b)
        .tee(0)
        .i32(3)
        .op(0x71)
        .br_table(&[1, 0], 0);
    m.export_func(
        "swap",
        &[I32],
        &[I32, I32],
        &[(2, I32)],
        Code::new().block(
            &[result as u8],
            Code::new().i32(11).i32(22).loop_(&[pair as u8], body),
        ),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    for n in 1..=4 {
        for fuel in 1..=n as u64 {
            hot.set_fuel(fuel);
            cold.set_fuel(fuel);
            let args = [Value::I32(n)];
            let expected = cold.call("swap", &args);
            assert_eq!(hot.call("swap", &args), expected);
            assert_eq!(hot.fuel_left(), 0);
            if fuel == n as u64 {
                let pair = if n % 2 == 1 { [22, 11] } else { [11, 22] };
                assert_eq!(expected.unwrap(), pair.map(Value::I32));
            } else {
                assert_eq!(expected, Err(CallError::Trap(Trap::OutOfFuel)));
                assert_eq!(
                    hot.b3_profile(0).unwrap().last_trap,
                    cold.b3_profile(0).unwrap().last_trap
                );
            }
        }
    }
    assert_eq!(hot.b3_profile(0).unwrap().backedges, 10);
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!(
            (r.region_entries, r.batched_backedges, r.ir_entries),
            (10, 10, 0)
        );
    }
}

fn kernel_module() -> Vec<u8> {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    m.data(4, &[0x81, 0x12, 0xff, 0, 7, 0, 0, 0]);
    let sig = m.ty(&[I32], &[I32]);
    let fetch = m.func(sig, &[], Code::new().get(0).mem(0x2d, 0, 1));
    let count = || Code::new().get(1).i32(1).op(0x6b).tee(1).br_if(0);
    for (name, step) in [
        (
            "read",
            Code::new()
                .get(2)
                .get(0)
                .mem(0x2c, 0, 0)
                .op(0x6a)
                .get(0)
                .mem(0x2f, 0, 1)
                .op(0x6a)
                .set(2),
        ),
        (
            "alias",
            Code::new()
                .get(0)
                .get(1)
                .mem(0x3b, 0, 0)
                .get(2)
                .get(0)
                .mem(0x2d, 0, 0)
                .op(0x6a)
                .set(2),
        ),
        (
            "mix",
            Code::new()
                .get(2)
                .get(1)
                .op(0xc0)
                .op(0x6a)
                .i32(5)
                .op(0x77)
                .set(2),
        ),
        (
            "call",
            Code::new().get(2).get(0).call(fetch).op(0x6a).set(2),
        ),
    ] {
        m.export_func(
            name,
            &[I32, I32],
            &[I32],
            &[(1, I32)],
            Code::new().loop_(&[0x40], step.then(count())).get(2),
        );
    }
    m.build()
}

const KERNELS: [(&str, i32, u64); 4] = [
    ("read", 4, 32),
    ("alias", 16, 32),
    ("mix", 0, 32),
    ("call", 4, 64),
];

#[test]
fn checked_kernel_results_and_charges_match_the_interpreter() {
    let bytes = kernel_module();
    for (name, base, exact) in KERNELS {
        let mut cold = Instance::new(&bytes).unwrap();
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(2);
        for fuel in [exact, 1, 2, 3, exact - 1, exact + 1] {
            hot.set_fuel(fuel);
            cold.set_fuel(fuel);
            let args = [Value::I32(base), Value::I32(32)];
            let result = cold.call(name, &args);
            if fuel < exact {
                assert_eq!(result, Err(CallError::Trap(Trap::OutOfFuel)));
            } else {
                assert!(result.is_ok());
            }
            assert_eq!(hot.call(name, &args), result);
            assert_eq!(hot.fuel_left(), cold.fuel_left());
            assert_eq!(
                hot.memory("mem").unwrap()[..24],
                cold.memory("mem").unwrap()[..24]
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "fixed sample of warmed memory and numeric loops"]
fn bounded_kernel_timing() {
    use std::{hint::black_box, time::Instant};
    let bytes = kernel_module();
    for (name, base, fuel) in KERNELS {
        let mut i = Instance::new(&bytes).unwrap();
        i.enable_hot_b3(2);
        i.set_fuel(fuel);
        let mut cold = Instance::new(&bytes).unwrap();
        let args = [Value::I32(base), Value::I32(32)];
        let expected = cold.call(name, &args).unwrap();
        let run = |i: &mut Instance| {
            assert_eq!(i.call(name, black_box(&args)).unwrap(), expected);
            assert_eq!(i.fuel_left(), 0);
        };
        for _ in 0..3 {
            run(&mut i);
        }
        let before = i.b3_report();
        let mut samples = [0u128; 7];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..32 {
                run(&mut i);
            }
            *sample = start.elapsed().as_nanos() / 32;
        }
        samples.sort_unstable();
        let r = i.b3_report();
        eprintln!(
            "{name} {expected:?} median={} ns/export entries={} regions={} memory={} direct={} ir={}",
            samples[3],
            r.native_entries - before.native_entries,
            r.region_entries - before.region_entries,
            r.native_memory_entries - before.native_memory_entries,
            r.direct_calls - before.direct_calls,
            r.ir_entries - before.ir_entries
        );
    }
}

#[test]
fn native_integer_kernel_widths_match_portable_results_and_fault_sites() {
    let mut m = Module::new();
    for op in [
        0x6e, 0x70, 0x77, 0x78, 0x86, 0x87, 0x88, 0x89, 0x8a, 0xac, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4,
    ] {
        let ty = if (0x86..=0x8a).contains(&op) || op >= 0xc2 {
            I64
        } else {
            I32
        };
        let out = if op == 0xac { I64 } else { ty };
        let body = if op >= 0xac {
            Code::new().get(0)
        } else {
            Code::new().get(0).get(1)
        };
        m.export_func(&format!("f{op}"), &[ty, ty], &[out], &[], body.op(op));
    }
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for (idx, op) in [
        0x6e, 0x70, 0x77, 0x78, 0x86, 0x87, 0x88, 0x89, 0x8a, 0xac, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4,
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("f{op}");
        for n in [0, 1, 31, 32, 63, 65, -1] {
            let x = -0x1234567876547f01i64;
            let args = if (0x86..=0x8a).contains(&op) || op >= 0xc2 {
                [Value::I64(x), Value::I64(n)]
            } else {
                [Value::I32(x as i32), Value::I32(n as i32)]
            };
            assert_eq!(
                hot.call(&name, &args),
                cold.call(&name, &args),
                "{name} {n}"
            );
            assert_eq!(
                hot.b3_profile(idx as u32).unwrap().last_trap,
                cold.b3_profile(idx as u32).unwrap().last_trap
            );
        }
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!(
            (r.native_entries, r.ir_entries, r.native_traps),
            (105, 0, 2)
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn linked_memory_uses_one_guard_for_all_aliasing_iterations() {
    let mut hot = Instance::new(&kernel_module()).unwrap();
    hot.enable_hot_b3(1);
    for (name, base, result) in [("read", 4, 2085472), ("alias", 65534, 528)] {
        hot.set_fuel(32);
        let before = hot.b3_report();
        assert_eq!(
            hot.call(name, &[Value::I32(base), Value::I32(32)]).unwrap(),
            [Value::I32(result)]
        );
        let r = hot.b3_report();
        assert_eq!(r.window_checks - before.window_checks, 1, "{r:?}");
        assert_eq!(r.window_accesses - before.window_accesses, 64);
        assert_eq!(r.native_entries - before.native_entries, 1);
        assert_eq!((r.ir_entries, r.window_misses, hot.fuel_left()), (0, 0, 0));
    }
    assert_eq!(hot.memory("mem").unwrap()[65534..], [1, 0]);
}

#[test]
fn folded_address_wraps_before_the_nonwrapping_memarg_and_precise_fault() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("mem", 2, 0);
    let address = || Code::new().get(0).i32(1).op(0x6a);
    for (name, offset) in [("near", 2), ("far", u32::MAX)] {
        m.export_func(
            name,
            &[I32],
            &[I32],
            &[],
            address()
                .i32(123)
                .mem(0x3a, 0, 0)
                .then(address())
                .mem(0x2d, 0, offset),
        );
    }
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    hot.enable_hot_b3(1);
    for (name, idx, n) in [
        ("near", 0, -1),
        ("near", 0, 65534),
        ("near", 0, -2),
        ("far", 1, 0),
    ] {
        let args = [Value::I32(n)];
        let result = cold.call(name, &args);
        assert_eq!(hot.call(name, &args), result);
        if n != -1 {
            assert_eq!(result, Err(CallError::Trap(Trap::OutOfBoundsMemory)));
        }
        assert_eq!(
            hot.b3_profile(idx).unwrap().last_trap,
            cold.b3_profile(idx).unwrap().last_trap
        );
        assert_eq!(
            hot.memory("mem").unwrap()[..3],
            cold.memory("mem").unwrap()[..3]
        );
        assert_eq!(
            hot.memory("mem").unwrap()[65535],
            cold.memory("mem").unwrap()[65535]
        );
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!(r.window_accesses, 2);
        assert!(r.window_misses >= 2);
    }
}

#[test]
fn linked_stores_commit_before_traps_and_never_span_import_turns() {
    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    let f = m.import_func("env", "f", ty);
    m.import_memory_limits("env", "m", 1, Some(2));
    let start = Code::new().get(0).get(1).mem(0x3a, 0, 0);
    let end = Code::new()
        .get(0)
        .mem(0x2d, 0, 0)
        .get(0)
        .mem(0x2c, 0, 0)
        .op(0x6a);
    let entry = m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[],
        start.clone().call(f).then(end.clone()),
    );
    let fault = m.export_func(
        "fail",
        &[I32, I32],
        &[I32],
        &[],
        start.i32(5).get(1).op(0x6d).op(0x1a).then(end),
    );
    let mem = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &mem);
    imports.function("env", "f", HostFunction::suspending(&[], &[], 0));
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let pause = |n| {
        let Turn::Import(call) = i.begin(entry, &[Value::I32(7), Value::I32(n)], 2).unwrap() else {
            panic!()
        };
        assert_eq!(mem.read(7, 1).unwrap(), [n as u8]);
        *call
    };
    let outer = pause(6);
    assert_eq!(mem.grow(0), Some(1));
    let inner = pause(130);
    let finish = |call, n| {
        let Turn::Returned(values) = i.resume(call, &[], 10).unwrap() else {
            panic!()
        };
        assert_eq!(values, [Value::I32(n)]);
        assert_eq!(i.fuel_left(), 0);
    };
    finish(inner, 4);
    assert_eq!(mem.grow(1), Some(1));
    drop(pause(42));
    assert!(mem.write(7, &[201]));
    finish(outer, 146);
    assert_eq!(
        i.call("fail", &[Value::I32(7), Value::I32(0)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    assert_eq!(mem.read(7, 1).unwrap(), [0]);
    assert_eq!(i.b3_profile(fault).unwrap().last_trap.unwrap().pc, Some(5));
    assert_eq!(
        i.call("fail", &[Value::I32(131071), Value::I32(5)])
            .unwrap(),
        [Value::I32(10)]
    );
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = i.b3_report();
        assert_eq!(
            (r.window_accesses, r.native_traps, r.relocation_exits),
            (11, 1, 2)
        );
    }
}

#[test]
fn mutable_base_and_mixed_width_aliases_observe_current_bytes() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    m.export_func(
        "wide",
        &[I32, I64],
        &[I64, I64, I32],
        &[],
        Code::new()
            .get(0)
            .get(1)
            .mem(0x37, 0, 1)
            .get(0)
            .i32(-5)
            .mem(0x3b, 0, 3)
            .get(0)
            .mem(0x32, 0, 3)
            .get(0)
            .mem(0x35, 0, 2)
            .get(0)
            .mem(0x2c, 0, 4),
    );
    m.export_func(
        "move",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .get(0)
            .i32(9)
            .mem(0x3a, 0, 0)
            .get(0)
            .i32(1)
            .op(0x6a)
            .tee(0)
            .mem(0x2d, 0, 0),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    for addr in [0, 65527, 65528, -1] {
        let args = [Value::I32(addr), Value::I64(0x0102030405060708)];
        assert_eq!(hot.call("wide", &args), cold.call("wide", &args));
        assert_eq!(hot.call("move", &args[..1]), cold.call("move", &args[..1]));
        for range in [0..11, 65525..65536] {
            assert_eq!(
                hot.memory("mem").unwrap()[range.clone()],
                cold.memory("mem").unwrap()[range]
            );
        }
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!((r.window_accesses, r.regions), (10, 1));
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_direct_reads_batch_only_after_admission_and_preserve_the_callee_fault() {
    let bytes = kernel_module();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let args = [Value::I32(4), Value::I32(32)];
    assert_eq!(hot.call("call", &args).unwrap(), [Value::I32(576)]);
    for fuel in [0, 1, 2, 3, 4, 63, 64, 65] {
        let before = hot.b3_report();
        let entries = hot.b3_profile(0).unwrap().entries;
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        assert_eq!(hot.call("call", &args), cold.call("call", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        let r = hot.b3_report();
        assert_eq!(r.direct_calls - before.direct_calls, fuel / 2, "{r:?}");
        assert_eq!(hot.b3_profile(0).unwrap().entries - entries, fuel / 2);
        assert_eq!(
            r.native_memory_entries - before.native_memory_entries,
            u64::from(fuel >= 2)
        );
    }
    for (fuel, err) in [
        (1, Trap::OutOfFuel),
        (2, Trap::OutOfBoundsMemory),
        (3, Trap::OutOfBoundsMemory),
    ] {
        hot.set_fuel(fuel);
        let before = hot.b3_report();
        assert_eq!(
            hot.call("call", &[Value::I32(-1), Value::I32(1)]),
            Err(CallError::Trap(err))
        );
        assert_eq!(hot.b3_report().direct_calls, before.direct_calls);
        assert_eq!(hot.fuel_left(), fuel.saturating_sub(2));
        if fuel >= 2 {
            let fault = hot.b3_profile(0).unwrap().last_trap.unwrap();
            assert_eq!((fault.trap, fault.pc), (err, Some(1)));
        }
    }
    assert!(hot.b3_report().direct_misses >= 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_store_respects_frame_guards_growth_and_the_last_byte() {
    let mut m = Module::new();
    let ty = m.ty(&[I32, I32], &[]);
    m.import_memory_limits("env", "m", 1, Some(2));
    let put = m.func(ty, &[], Code::new().get(0).get(1).mem(0x3a, 0, 1));
    let entry = m.export_func(
        "put",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).call(put).get(0).mem(0x2d, 0, 1),
    );
    let memory = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &memory);
    let mut hot = Instance::with_imports(&m.build(), imports).unwrap();
    hot.enable_hot_b3(1);
    let args = |x, y| [Value::I32(x), Value::I32(y)];
    for n in 0..3 {
        assert_eq!(
            hot.call("put", &args(65534, n + 256)).unwrap(),
            [Value::I32(n)]
        );
    }
    assert_eq!(hot.b3_report().direct_calls, 2);
    hot.set_fuel(1);
    assert_eq!(
        hot.call("put", &args(65534, 99)),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert_eq!(memory.read(65535, 1).unwrap(), [2]);
    hot.set_fuel(2);
    for addr in [-1, 65535] {
        assert_eq!(
            hot.call("put", &args(addr, 99)),
            Err(CallError::Trap(Trap::OutOfBoundsMemory))
        );
        assert_eq!(hot.b3_profile(put).unwrap().last_trap.unwrap().pc, Some(2));
        assert_eq!(hot.fuel_left(), 0);
    }
    assert_eq!(memory.read(0, 1).unwrap(), [0]);
    assert_eq!(hot.b3_report().direct_calls, 2);
    assert_eq!(memory.grow(1), Some(1));
    for n in [31, 32] {
        assert_eq!(hot.call("put", &args(65535, n)).unwrap(), [Value::I32(n)]);
        assert_eq!(memory.read(65536, 1).unwrap(), [n as u8]);
    }
    let r = hot.b3_report();
    assert_eq!((r.direct_calls, r.direct_misses), (3, 3));
    assert_eq!(hot.b3_profile(entry).unwrap().entries, 8);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_read_reloads_after_grow_and_never_speculates_a_trapping_prefix() {
    let mut m = Module::new();
    m.import_memory_limits("env", "m", 1, Some(2));
    let ty = m.ty(&[I32], &[I32]);
    let get = m.func(ty, &[], Code::new().get(0).mem(0x2c, 0, 0));
    m.export_func("read", &[I32], &[I32], &[], Code::new().get(0).call(get));
    m.export_func(
        "trap",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(1).i32(0).op(0x6d).op(0x1a).get(0).call(get),
    );
    let memory = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &memory);
    let mut hot = Instance::with_imports(&m.build(), imports).unwrap();
    hot.enable_hot_b3(1);
    for n in [1, 255, 128] {
        assert!(memory.write(65535, &[n]));
        assert_eq!(
            hot.call("read", &[Value::I32(65535)]).unwrap(),
            [Value::I32(n as i8 as i32)]
        );
    }
    let before = hot.b3_report();
    assert_eq!(before.direct_calls, 2);
    assert_eq!(
        hot.call("trap", &[Value::I32(-1)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    assert_eq!(
        hot.b3_report().native_memory_entries,
        before.native_memory_entries
    );
    assert_eq!(memory.grow(0), Some(1));
    assert!(memory.write(65535, &[89]));
    for _ in 0..2 {
        assert_eq!(
            hot.call("read", &[Value::I32(65535)]).unwrap(),
            [Value::I32(89)]
        );
    }
    let r = hot.b3_report();
    assert_eq!((r.direct_calls, r.direct_misses), (3, 1));
}

#[test]
fn related_i32_bases_guard_wrap_without_reordering_or_speculating_accesses() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("mem", 2, 0);
    let plus_one = Code::new().get(0).i32(1).op(0x6a);
    m.export_func(
        "write",
        &[I32],
        &[I32],
        &[],
        plus_one
            .clone()
            .i32(91)
            .mem(0x3a, 0, 0)
            .get(0)
            .mem(0x2d, 0, 1),
    );
    m.export_func(
        "skip",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).if_(
            &[I32],
            plus_one.mem(0x2d, 0, 0),
            Some(Code::new().get(0).mem(0x2d, 0, 0)),
        ),
    );
    let bytes = m.build();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    hot.enable_hot_b3(1);
    for n in [3, 65534, -1] {
        let args = [Value::I32(n)];
        let result = cold.call("write", &args);
        assert_eq!(hot.call("write", &args), result);
        if n >= 0 {
            assert_eq!(result.unwrap(), [Value::I32(91)]);
        } else {
            assert_eq!(result, Err(CallError::Trap(Trap::OutOfBoundsMemory)));
            assert_eq!(
                hot.b3_profile(0).unwrap().last_trap,
                cold.b3_profile(0).unwrap().last_trap
            );
            assert_eq!(hot.memory("mem").unwrap()[0], 91);
        }
    }
    for (n, take) in [(-1, 1), (65535, 0), (65535, 1)] {
        let args = [Value::I32(n), Value::I32(take)];
        assert_eq!(hot.call("skip", &args), cold.call("skip", &args));
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!((r.window_accesses, r.native_branches), (4, 3));
        assert!(r.window_misses >= 5);
    }
}

#[test]
fn wasm_grow_in_a_linked_function_ends_the_prior_memory_proof() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    m.export_func(
        "grow",
        &[I32, I32],
        &[I32, I32],
        &[],
        Code::new()
            .get(0)
            .i32(55)
            .mem(0x3a, 0, 0)
            .get(1)
            .memory_grow()
            .get(0)
            .mem(0x2d, 0, 0)
            .get(0)
            .mem(0x2d, 0, 1)
            .op(0x6a),
    );
    let bytes = m.build();
    let mut i = Instance::new(&bytes).unwrap();
    let mut cold = Instance::new(&bytes).unwrap();
    i.enable_hot_b3(1);
    for (base, delta) in [(20, 0), (65535, 1), (131071, 1)] {
        let args = [Value::I32(base), Value::I32(delta)];
        assert_eq!(i.call("grow", &args), cold.call("grow", &args));
        assert_eq!(i.memory("mem").unwrap()[base as usize], 55);
        assert_eq!(i.fuel_left(), cold.fuel_left());
    }
    assert_eq!(i.memory("mem").unwrap().len(), 131072);
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = i.b3_report();
        assert_eq!(r.relocation_exits, 2);
        assert!(r.window_misses > 0);
    }
}

#[test]
fn native_remainders_and_high_word_divisors_preserve_store_and_trap_order() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("mem", 2, 0);
    for (name, ty, op) in [
        ("rem", I32, 0x6f),
        ("div64", I64, 0x80),
        ("rem64", I64, 0x82),
    ] {
        m.export_func(
            name,
            &[ty, ty],
            &[ty],
            &[],
            Code::new()
                .i32(0)
                .i32(33)
                .mem(0x3a, 0, 0)
                .get(0)
                .get(1)
                .op(op)
                .i32(0)
                .i32(44)
                .mem(0x3a, 0, 0),
        );
    }
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    for (idx, name) in ["rem", "div64", "rem64"].into_iter().enumerate() {
        for (x, y) in [
            (i32::MIN as i64, -1),
            (-1, 1i64 << 32),
            (i64::MIN, -9),
            (-15, 4),
            (12, 0),
        ] {
            let args = if idx == 0 {
                [Value::I32(x as i32), Value::I32(y as i32)]
            } else {
                [Value::I64(x), Value::I64(y)]
            };
            let result = cold.call(name, &args);
            assert_eq!(hot.call(name, &args), result);
            assert_eq!(
                hot.memory("mem").unwrap()[0],
                if result.is_err() { 33 } else { 44 }
            );
            assert_eq!(
                hot.b3_profile(idx as u32).unwrap().last_trap,
                cold.b3_profile(idx as u32).unwrap().last_trap
            );
        }
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!(
            (
                r.region_entries,
                r.native_traps,
                r.window_accesses,
                r.ir_entries
            ),
            (15, 4, 26, 0)
        );
    }
}

fn indirect_kernel() -> Vec<u8> {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let step = m.func(sig, &[], Code::new().get(0).i32(3).op(0x6a));
    let choose = m.func(
        sig,
        &[(1, I32)],
        Code::new()
            .get(0)
            .i32(1)
            .op(0x71)
            .if_(&[I32], Code::new().i32(3), Some(Code::new().i32(1)))
            .tee(1)
            .get(0)
            .op(0x6a),
    );
    let nullary = m.ty(&[], &[I32]);
    let wrong = m.func(nullary, &[], Code::new().i32(7));
    m.table(4, Some(6));
    m.export("t", 1, 0);
    m.elements(0, 0, &[step, choose, wrong]);
    for (name, selector) in [
        ("constant", Code::new().i32(0)),
        ("local", Code::new().get(1)),
        ("alternate", Code::new().get(0).i32(1).op(0x71)),
    ] {
        m.export_func(
            name,
            &[I32, I32],
            &[I32],
            &[(1, I32)],
            Code::new()
                .loop_(
                    &[0x40],
                    Code::new()
                        .get(2)
                        .then(selector)
                        .call_indirect(sig, 0)
                        .set(2)
                        .get(0)
                        .i32(1)
                        .op(0x6b)
                        .tee(0)
                        .br_if(0),
                )
                .get(2),
        );
    }
    m.build()
}

#[test]
fn indirect_loops_preserve_every_short_admission_and_taken_edge() {
    let bytes = indirect_kernel();
    let mut cold = Instance::new(&bytes).unwrap();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(2);
    for (name, selector, sum) in [("constant", 0, 96), ("local", 1, 64), ("alternate", 0, 96)] {
        let args = [Value::I32(32), Value::I32(selector)];
        for fuel in [64, 0, 1, 2, 3, 4, 5, 62, 63, 65] {
            hot.set_fuel(fuel);
            cold.set_fuel(fuel);
            let result = cold.call(name, &args);
            if fuel < 64 {
                assert_eq!(result, Err(CallError::Trap(Trap::OutOfFuel)));
            } else {
                assert_eq!(result, Ok(vec![Value::I32(sum)]));
            }
            assert_eq!(hot.call(name, &args), result);
            assert_eq!(hot.fuel_left(), cold.fuel_left());
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "bounded release comparison of native table transitions"]
fn bounded_indirect_timing() {
    use std::{hint::black_box, time::Instant};
    for (name, selector, sum) in [("constant", 0, 96), ("local", 1, 64), ("alternate", 0, 96)] {
        let mut i = Instance::new(&indirect_kernel()).unwrap();
        i.enable_hot_b3(2);
        i.set_fuel(64);
        let run = |i: &mut Instance| {
            assert_eq!(
                i.call(name, black_box(&[Value::I32(32), Value::I32(selector)]))
                    .unwrap(),
                [Value::I32(sum)]
            );
            assert_eq!(i.fuel_left(), 0);
        };
        for _ in 0..3 {
            run(&mut i);
        }
        let before = i.b3_report();
        let mut samples = [0u128; 7];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..32 {
                run(&mut i);
            }
            *sample = start.elapsed().as_nanos() / 32;
        }
        samples.sort_unstable();
        let r = i.b3_report();
        eprintln!(
            "{name} median={} ns/export native={} regions={} ir={} guards={} misses={} linked={} bridge_entries={} bridge_calls={}",
            samples[3],
            r.native_entries - before.native_entries,
            r.region_entries - before.region_entries,
            r.ir_entries - before.ir_entries,
            r.indirect_guards - before.indirect_guards,
            r.indirect_misses - before.indirect_misses,
            r.indirect_calls - before.indirect_calls,
            r.indirect_bridge_entries - before.indirect_bridge_entries,
            r.indirect_bridge_calls - before.indirect_bridge_calls
        );
    }
}

#[test]
fn table_epochs_follow_successful_publication_across_wasm_and_host_aliases() {
    let mut m = Module::new();
    let sig = m.ty(&[], &[I32]);
    let f = m.func(sig, &[], Code::new().i32(9));
    m.table(3, Some(4));
    m.export("t", 1, 0);
    m.elements(0, 0, &[f]);
    m.passive_elements(&[f]);
    for (name, body) in [
        ("set", Code::new().i32(1).i32(0).table_get(0).table_set(0)),
        (
            "fill",
            Code::new().i32(0).i32(0).table_get(0).i32(2).table_fill(0),
        ),
        ("copy", Code::new().i32(1).i32(0).i32(2).table_copy(0, 0)),
        ("init", Code::new().i32(2).i32(0).i32(1).table_init(1, 0)),
        (
            "grow",
            Code::new()
                .i32(1)
                .table_get(0)
                .i32(1)
                .table_grow(0)
                .op(0x1a),
        ),
        ("empty", Code::new().i32(3).i32(0).i32(0).table_copy(0, 0)),
        ("bad", Code::new().i32(3).i32(0).i32(2).table_copy(0, 0)),
    ] {
        m.export_func(name, &[], &[], &[], body);
    }
    let mut i = Instance::new(&m.build()).unwrap();
    i.enable_hot_b3(1);
    let t = i.exported_table("t").unwrap();
    let version = || t.lock().unwrap().version;
    assert_eq!(version(), 1);
    for name in ["set", "fill", "copy", "init", "grow"] {
        let before = version();
        i.call(name, &[]).unwrap();
        assert_eq!(version(), before + 1, "{name}");
    }
    let before = version();
    i.call("empty", &[]).unwrap();
    i.call("grow", &[]).unwrap();
    assert_eq!(
        i.call("bad", &[]),
        Err(CallError::Trap(Trap::OutOfBoundsTable))
    );
    assert!(t.set(4, Value::FuncRef(None)).is_err());
    assert_eq!(version(), before);
    let alias = t.clone();
    alias.set(3, Value::FuncRef(None)).unwrap();
    alias.set(3, Value::FuncRef(Some(f))).unwrap();
    assert_eq!(version(), before + 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guarded_table_calls_invalidate_on_alias_writes_growth_and_bad_targets() {
    let bytes = indirect_kernel();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let t = hot.exported_table("t").unwrap();
    let call = |hot: &mut Instance, slot| hot.call("local", &[Value::I32(1), Value::I32(slot)]);
    hot.set_fuel(2);
    for _ in 0..4 {
        assert_eq!(call(&mut hot, 0).unwrap(), [Value::I32(3)]);
    }
    let before = hot.b3_report();
    assert_eq!(
        (
            before.indirect_guards,
            before.indirect_calls,
            before.indirect_misses
        ),
        (4, 2, 2)
    );
    t.set(0, Value::FuncRef(None)).unwrap();
    t.set(0, Value::FuncRef(Some(0))).unwrap();
    call(&mut hot, 0).unwrap();
    assert_eq!(hot.b3_report().indirect_calls, before.indirect_calls);
    call(&mut hot, 0).unwrap();
    assert_eq!(hot.b3_report().indirect_calls, before.indirect_calls + 1);
    t.grow(1, Value::FuncRef(Some(0))).unwrap();
    call(&mut hot, 0).unwrap();
    let r = hot.b3_report();
    assert_eq!((r.indirect_invalidations, r.indirect_calls), (2, 3));
    for fuel in [1, 2] {
        hot.set_fuel(fuel);
        for (slot, trap) in [
            (2, Trap::BadSignature),
            (3, Trap::BadSignature),
            (-1, Trap::OutOfBoundsCallIndirect),
            (5, Trap::OutOfBoundsCallIndirect),
        ] {
            assert_eq!(call(&mut hot, slot), Err(CallError::Trap(trap)));
            assert_eq!(hot.fuel_left(), fuel - 1);
        }
    }
    t.set(0, Value::FuncRef(Some(2))).unwrap();
    assert_eq!(call(&mut hot, 0), Err(CallError::Trap(Trap::BadSignature)));
    assert_eq!(hot.b3_report().indirect_calls, 3);
    hot.invalidate_b3();
    assert_eq!(hot.b3_report().indirect_sites, 0);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn warm_table_call_never_skips_stack_depth_or_selector_checks() {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let f = m.func(sig, &[(2, I32)], Code::new().get(0).get(1).op(0x6a));
    m.table(2, Some(2));
    m.elements(0, 0, &[f]);
    let entry = m.export_func(
        "run",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(3).get(0).call_indirect(sig, 0),
    );
    let bytes = m.build();
    let mut hot = Instance::with_limits(
        &bytes,
        Limits {
            max_stack_slots: 6,
            max_call_depth: 2,
            ..Default::default()
        },
    )
    .unwrap();
    hot.enable_hot_b3(1);
    for _ in 0..4 {
        assert_eq!(hot.call("run", &[Value::I32(0)]).unwrap(), [Value::I32(3)]);
    }
    let before = hot.b3_report();
    assert_eq!(before.indirect_calls, 2);
    for occupied in [(1, 0), (0, 1)] {
        for (selector, trap) in [
            (0, Trap::StackOverflow),
            (1, Trap::BadSignature),
            (2, Trap::OutOfBoundsCallIndirect),
        ] {
            for fuel in [1, 2] {
                assert!(
                    matches!(hot.begin_bounded(entry,&[Value::I32(selector)],fuel,occupied),Err(CallError::Trap(t)) if t==trap)
                );
                assert_eq!(hot.fuel_left(), fuel - 1);
            }
        }
    }
    assert_eq!(hot.b3_report().indirect_calls, before.indirect_calls);
}

#[test]
fn linked_table_callees_move_mixed_locals_and_results_above_a_live_reference() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let sig = m.ty(&[I32, I64, F64], &[I64, F64]);
    let pair = m.ty(&[], &[I64, F64]);
    let yes = Code::new()
        .get(1)
        .i64(2)
        .op(0x7e)
        .tee(3)
        .get(2)
        .op(0x9a)
        .tee(4);
    let no = Code::new().get(3).get(1).op(0x7d).get(4).get(2).op(0xa0);
    let target = m.func(
        sig,
        &[(1, I64), (1, F64)],
        Code::new().get(0).if_(&[pair as u8], yes, Some(no)),
    );
    m.table(1, Some(1));
    m.elements(0, 0, &[target]);
    m.export_func(
        "mixed",
        &[EXTERNREF, I32, I64, F64, I32],
        &[EXTERNREF, I64, F64],
        &[],
        Code::new()
            .get(0)
            .ref_null_extern()
            .set(0)
            .get(1)
            .get(2)
            .get(3)
            .get(4)
            .call_indirect(sig, 0),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    let mut cold = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    for n in 0..8 {
        let args = [
            Value::ExternRef(Some(21)),
            Value::I32(n % 2),
            Value::I64(3),
            Value::F64(2.5),
            Value::I32(0),
        ];
        let result = hot.call("mixed", &args).unwrap();
        assert_eq!(result, cold.call("mixed", &args).unwrap());
        assert_eq!(
            result,
            [
                args[0],
                Value::I64(if n % 2 == 1 { 6 } else { -3 }),
                Value::F64(if n % 2 == 1 { -2.5 } else { 2.5 })
            ]
        );
    }
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        let r = hot.b3_report();
        assert_eq!(r.indirect_bridge_calls, 6);
        assert_eq!(
            (
                r.indirect_guards,
                r.indirect_regions,
                r.indirect_calls,
                r.ir_entries
            ),
            (8, 6, 6, 0),
            "{r:?}"
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn polymorphic_table_cache_links_the_observed_callees_only() {
    let mut i = Instance::new(&indirect_kernel()).unwrap();
    i.enable_hot_b3(1);
    i.set_fuel(64);
    let args = [Value::I32(32), Value::I32(0)];
    let initial = i.call("alternate", &args).unwrap();
    let before = i.b3_report();
    assert_eq!(i.call("alternate", &args).unwrap(), initial);
    let after = i.b3_report();
    assert_eq!(after.indirect_guards - before.indirect_guards, 32);
    assert_eq!(after.indirect_calls - before.indirect_calls, 32);
    assert_eq!(after.indirect_regions - before.indirect_regions, 16);
    assert_eq!(after.indirect_misses, before.indirect_misses);
    assert_eq!(i.fuel_left(), 0);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_table_bridge_pays_each_repeat_and_yields_with_the_original_frame() {
    let bytes = indirect_kernel();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(10000);
    for (name, caller, index) in [("constant", 3, 0), ("local", 4, 1)] {
        let args = [Value::I32(66), Value::I32(index)];
        hot.set_fuel(132);
        hot.call(name, &args).unwrap();
        for fuel in [1, 2, 3, 4, 5, 125, 126, 127, 128, 129, 130, 131, 132, 133] {
            let before = hot.b3_report();
            let edges = hot.b3_profile(caller).unwrap().backedges;
            let visits = hot.b3_profile(index as u32).unwrap().entries;
            cold.set_fuel(fuel);
            hot.set_fuel(fuel);
            let expected = cold.call(name, &args);
            assert_eq!(hot.call(name, &args), expected, "{name} {fuel}");
            assert_eq!(hot.fuel_left(), cold.fuel_left());
            let after = hot.b3_report();
            let count = (fuel / 2).min(66);
            assert_eq!(
                after.indirect_bridge_calls - before.indirect_bridge_calls,
                count
            );
            assert_eq!(
                after.indirect_bridge_entries - before.indirect_bridge_entries,
                count.div_ceil(64)
            );
            assert_eq!(
                hot.b3_profile(index as u32).unwrap().entries - visits,
                count
            );
            assert_eq!(
                hot.b3_profile(caller).unwrap().backedges - edges,
                ((fuel - 1) / 2).min(65)
            );
            assert_eq!(after.ir_entries, before.ir_entries);
            if fuel < 132 && fuel % 2 == 0 {
                assert_eq!(
                    hot.b3_profile(caller).unwrap().last_trap,
                    cold.b3_profile(caller).unwrap().last_trap
                );
            }
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn table_guards_recover_after_import_turns_growth_and_retired_frames() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let host = m.import_func("env", "f", ty);
    m.import_memory_limits("env", "m", 1, Some(2));
    let a = m.func(ty, &[], Code::new().get(0).i32(3).op(0x6a));
    let b = m.func(ty, &[], Code::new().get(0).i32(1).op(0x6b));
    m.table(1, Some(2));
    m.elements(0, 0, &[a]);
    m.export("t", 1, 0);
    let entry = m.export_func(
        "run",
        &[EXTERNREF, I32],
        &[EXTERNREF, I32],
        &[],
        Code::new().get(0).get(1).i32(0).call_indirect(ty, 0),
    );
    let memory = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "m", &memory);
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 12),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let table = i.exported_table("t").unwrap();
    let args = [Value::ExternRef(Some(123)), Value::I32(10)];
    let run = |n| {
        let Turn::Returned(out) = i.begin(entry, &args, 2).unwrap() else {
            panic!()
        };
        assert_eq!(out, [args[0], Value::I32(n)]);
        assert_eq!(i.fuel_left(), 0);
    };
    for _ in 0..4 {
        run(13);
    }
    let first = i.b3_report();
    assert_eq!(first.indirect_bridge_entries, 2);
    for (delta, old) in [(0, 1), (1, 1)] {
        let before = i.b3_report();
        assert_eq!(memory.grow(delta), Some(old));
        run(13);
        assert_eq!(
            i.b3_report().indirect_bridge_entries,
            before.indirect_bridge_entries
        );
        assert_eq!(
            i.b3_report().indirect_invalidations,
            before.indirect_invalidations + 1
        );
        run(13);
        assert_eq!(
            i.b3_report().indirect_bridge_entries,
            before.indirect_bridge_entries + 1
        );
    }
    let suspend = || {
        let Turn::Import(call) = i.begin(entry, &args, 2).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.args, [args[1]]);
        assert!(call.possible_handles().any(|h| h == 123));
        assert_eq!(i.fuel_left(), 0);
        *call
    };
    table.set(0, Value::FuncRef(Some(host))).unwrap();
    let pending = suspend();
    drop(suspend());
    table.set(0, Value::FuncRef(Some(b))).unwrap();
    for _ in 0..4 {
        run(9);
    }
    assert_eq!(i.b3_report().indirect_bridge_entries, 6);
    i.invalidate_b3();
    assert_eq!(i.b3_report().native_bytes, 0);
    for _ in 0..4 {
        run(9);
    }
    let Turn::Returned(values) = i.resume(pending, &[Value::I32(44)], 9).unwrap() else {
        panic!()
    };
    assert_eq!(values, [args[0], Value::I32(44)]);
    assert_eq!(i.b3_profile(entry).unwrap().stale_resumes, 1);
    assert_eq!(i.fuel_left(), 0);
}

#[test]
fn trapping_argument_and_callee_keep_separate_fault_origins_on_a_warm_table() {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let ok = m.func(sig, &[], Code::new().get(0).i32(2).op(0x6a));
    let bad = m.func(sig, &[], Code::new().get(0).i32(0).op(0x6d));
    m.table(1, Some(1));
    m.elements(0, 0, &[ok]);
    m.export("t", 1, 0);
    let caller = m.export_func(
        "run",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .i32(8)
            .get(0)
            .op(0x6d)
            .i32(0)
            .call_indirect(sig, 0),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100);
    hot.enable_hot_b3(1);
    for _ in 0..5 {
        for i in [&mut hot, &mut cold] {
            assert_eq!(i.call("run", &[Value::I32(2)]).unwrap(), [Value::I32(6)]);
        }
    }
    let before = hot.b3_report();
    if cfg!(all(
        feature = "baseline-jit",
        target_os = "linux",
        target_arch = "x86_64"
    )) {
        assert_eq!(before.indirect_calls, 3);
        assert_eq!(before.indirect_bridge_entries, 0);
    }
    for (target, arg, fuel, fault) in [
        (None, 0, 1, Trap::DivisionByZero),
        (None, 2, 1, Trap::BadSignature),
        (Some(bad), 2, 1, Trap::OutOfFuel),
        (Some(bad), 2, 2, Trap::DivisionByZero),
        (Some(bad), 2, 3, Trap::DivisionByZero),
        (Some(bad), 2, 4, Trap::DivisionByZero),
    ] {
        for i in [&mut hot, &mut cold] {
            i.exported_table("t")
                .unwrap()
                .set(0, Value::FuncRef(target))
                .unwrap();
            i.set_fuel(fuel);
            assert_eq!(
                i.call("run", &[Value::I32(arg)]),
                Err(CallError::Trap(fault))
            );
        }
        if arg == 0 {
            assert_eq!(hot.b3_report().indirect_guards, before.indirect_guards);
        }
        assert_eq!(cold.fuel_left(), hot.fuel_left());
        for idx in [caller, bad] {
            assert_eq!(
                hot.b3_profile(idx).unwrap().last_trap,
                cold.b3_profile(idx).unwrap().last_trap
            );
        }
    }
    assert_eq!(hot.b3_report().indirect_calls, before.indirect_calls);
}

// Loop argument zero is the number of calls. The other two arguments are
// an invariant byte address or numerator, and a live table selector.
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn effect_kernel() -> Vec<u8> {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    m.data(4, &[17, 19]);
    let sig = m.ty(&[I32, I32], &[I32]);
    let mut targets = Vec::new();
    for body in [
        Code::new().get(0).get(1).op(0x6d),
        Code::new().get(0).mem(0x2d, 0, 1).get(1).op(0x6a),
        Code::new().get(0).get(1).mem(0x3a, 0, 1).get(1),
        Code::new().get(0).get(1).op(0x6a),
        Code::new().get(0).get(1).op(0x6b),
        Code::new().get(0).get(1).op(0x6c),
        Code::new().get(0).get(1).op(0x73),
    ] {
        targets.push(m.func(sig, &[], body));
    }
    m.table(8, Some(10));
    m.export("t", 1, 0);
    m.elements(0, 0, &targets);
    m.export_func(
        "run",
        &[I32, I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(3)
                    .get(1)
                    .get(0)
                    .get(2)
                    .call_indirect(sig, 0)
                    .op(0x6a)
                    .set(3)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(3),
    );
    m.build()
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "bounded Linux thread CPU and emitted entry comparison"]
fn bounded_effect_cpu() {
    fn cpu() -> u64 {
        // Flush the current scheduling interval before sampling thread CPU.
        std::thread::yield_now();
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
    let bytes = effect_kernel();
    let mut oracle = Instance::new(&bytes).unwrap();
    let args = |index: i32| [Value::I32(32), Value::I32(4), Value::I32(index)];
    let expected: Vec<_> = (0..7)
        .map(|i| oracle.call("run", &args(i)).unwrap())
        .collect();
    for (label, index) in [("div", 0), ("read", 1), ("write", 2), ("four", 3)] {
        let make = || {
            let mut inst = Instance::new(&bytes).unwrap();
            inst.enable_hot_b3(1);
            inst.set_fuel(64);
            inst
        };
        let run = |instance: &mut Instance, j: usize| {
            let slot = if index == 3 { 3 + j % 4 } else { index };
            assert_eq!(
                instance.call("run", &args(slot as i32)).unwrap(),
                expected[slot]
            );
            assert_eq!(instance.fuel_left(), 0);
        };
        for warm in [false, true] {
            let mut times = [0; 5];
            let mut entries = 0;
            let mut bridges = 0;
            let mut misses = 0;
            let n = if warm { 256 } else { 8 };
            for time in &mut times {
                let mut batch: Vec<_> = (0..8).map(|_| make()).collect();
                if warm {
                    for instance in &mut batch {
                        for j in 0..8 {
                            run(instance, j);
                        }
                    }
                }
                let sum = |xs: &[Instance]| {
                    xs.iter()
                        .map(|i| i.b3_report())
                        .fold((0, 0, 0), |(n, b, m), r| {
                            (
                                n + r.native_entries,
                                b + r.indirect_bridge_calls,
                                m + r.indirect_misses,
                            )
                        })
                };
                let before = sum(&batch);
                let start = cpu();
                for j in 0..n {
                    run(&mut batch[j % 8], if warm { j / 8 } else { j });
                }
                *time = (cpu() - start) / n as u64;
                let after = sum(&batch);
                entries += after.0 - before.0;
                bridges += after.1 - before.1;
                misses += after.2 - before.2;
            }
            times.sort_unstable();
            eprintln!(
                "{label} warm={warm} cpu_ns={} exports={} native={entries} linked={bridges} misses={misses}",
                times[2],
                n * 5
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn table_cache_keeps_four_live_targets_across_other_slot_writes() {
    let mut i = Instance::new(&effect_kernel()).unwrap();
    i.enable_hot_b3(1);
    i.set_fuel(2);
    let table = i.exported_table("t").unwrap();
    let run = |i: &mut Instance, slot| {
        let value = i
            .call("run", &[Value::I32(1), Value::I32(4), Value::I32(slot)])
            .unwrap();
        assert_eq!(
            value,
            [Value::I32(if slot == 7 {
                5
            } else {
                [5, 3, 4, 5][slot as usize - 3]
            })]
        );
    };
    for _ in 0..3 {
        for slot in 3..7 {
            run(&mut i, slot);
        }
    }
    let before = i.b3_report();
    for slot in 3..7 {
        table.set(7, Value::FuncRef(Some(3))).unwrap();
        run(&mut i, slot);
    }
    let stable = i.b3_report();
    assert_eq!(stable.indirect_misses, before.indirect_misses);
    assert_eq!(stable.indirect_invalidations, before.indirect_invalidations);
    assert_eq!(
        stable.indirect_bridge_entries,
        before.indirect_bridge_entries + 4
    );
    table.set(4, Value::FuncRef(None)).unwrap();
    table.set(4, Value::FuncRef(Some(4))).unwrap();
    for slot in 3..7 {
        run(&mut i, slot);
    }
    assert_eq!(i.b3_report().indirect_misses, stable.indirect_misses + 1);
    assert_eq!(
        i.b3_report().indirect_invalidations,
        stable.indirect_invalidations + 1
    );
    run(&mut i, 7);
    run(&mut i, 7);
    assert_eq!(i.b3_report().indirect_evictions, 1);
    run(&mut i, 6);
    assert_eq!(i.b3_report().indirect_misses, stable.indirect_misses + 2);
    run(&mut i, 3);
    assert_eq!(i.b3_report().indirect_evictions, 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn fused_callee_division_traps_keep_the_original_frame_and_iteration() {
    let mut m = Module::new();
    let ty = m.ty(&[I32, I32], &[I32]);
    let f = m.func(ty, &[], Code::new().get(0).get(1).i32(2).op(0x6b).op(0x6d));
    let g = m.func(
        ty,
        &[],
        Code::new().get(1).i32(2).op(0x46).if_(
            &[I32],
            Code::new().get(0).i32(0).op(0x6e),
            Some(Code::new().get(0)),
        ),
    );
    m.table(2, None);
    m.elements(0, 0, &[f, g]);
    let entry = m.export_func(
        "run",
        &[I32, I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .get(2)
                    .call_indirect(ty, 0)
                    .set(3)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(3),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::new(&bytes).unwrap();
    slow.enable_hot_b3(100000);
    for target in [f, g] {
        for _ in 0..4 {
            for i in [&mut hot, &mut slow] {
                i.set_fuel(2);
                i.call(
                    "run",
                    &[Value::I32(1), Value::I32(8), Value::I32(target as i32)],
                )
                .unwrap();
            }
        }
        for (n, x, limit) in [
            (1, i32::MIN, 2),
            (4, 100, 5),
            (4, 100, 6),
            (4, 100, 7),
            (67, 8, 131),
            (67, 8, 132),
            (67, 8, 150),
        ] {
            let args = [Value::I32(n), Value::I32(x), Value::I32(target as i32)];
            let before = hot.b3_report();
            hot.set_fuel(limit);
            slow.set_fuel(limit);
            let expected = slow.call("run", &args);
            assert_eq!(hot.call("run", &args), expected);
            assert_eq!(hot.fuel_left(), slow.fuel_left());
            for idx in [entry, target] {
                let a = hot.b3_profile(idx).unwrap();
                let b = slow.b3_profile(idx).unwrap();
                assert_eq!(
                    (a.last_trap, a.entries, a.backedges),
                    (b.last_trap, b.entries, b.backedges)
                );
            }
            let after = hot.b3_report();
            let calls = (limit / 2).min((n - 1).max(1) as u64);
            assert_eq!(
                after.indirect_bridge_calls - before.indirect_bridge_calls,
                calls
            );
            assert_eq!(
                after.indirect_bridge_entries - before.indirect_bridge_entries,
                calls.div_ceil(64)
            );
            assert_eq!(
                after.native_traps - before.native_traps,
                u64::from(matches!(
                    expected,
                    Err(CallError::Trap(
                        Trap::DivisionByZero | Trap::IntegerOverflow
                    ))
                ))
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn fused_table_windows_share_fuel_and_reload_after_growth() {
    let bytes = effect_kernel();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::new(&bytes).unwrap();
    slow.enable_hot_b3(100000);
    for idx in [1, 2] {
        let args = |address| [Value::I32(32), Value::I32(address), Value::I32(idx)];
        for i in [&mut hot, &mut slow] {
            i.set_fuel(64);
            i.call("run", &args(4)).unwrap();
        }
        for (base, fuel) in [
            (4, 64),
            (65534, 2),
            (65534, 3),
            (65534, 4),
            (4, 63),
            (65535, 1),
            (65535, 2),
            (-1, 64),
        ] {
            hot.set_fuel(fuel);
            slow.set_fuel(fuel);
            let before = hot.b3_report();
            let expected = slow.call("run", &args(base));
            assert_eq!(hot.call("run", &args(base)), expected);
            assert_eq!(hot.fuel_left(), slow.fuel_left());
            assert_eq!(
                hot.b3_profile(idx as u32).unwrap().last_trap,
                slow.b3_profile(idx as u32).unwrap().last_trap
            );
            assert_eq!(&*hot.memory("mem").unwrap(), &*slow.memory("mem").unwrap());
            let after = hot.b3_report();
            if base == 65535 || base < 0 {
                assert_eq!(
                    after.window_misses - before.window_misses,
                    u64::from(fuel > 1)
                );
                assert_eq!(after.indirect_bridge_calls, before.indirect_bridge_calls);
            } else {
                assert_eq!(
                    after.indirect_bridge_calls - before.indirect_bridge_calls,
                    fuel / 2
                );
                assert_eq!(after.window_accesses - before.window_accesses, fuel / 2);
                assert_eq!(after.window_checks - before.window_checks, 1);
            }
        }
    }
    for delta in [0, 1] {
        for i in [&mut hot, &mut slow] {
            i.exported_memory("mem").unwrap().grow(delta).unwrap();
            i.set_fuel(64);
        }
        let args = [
            Value::I32(32),
            Value::I32(if delta == 0 { 4 } else { 65535 }),
            Value::I32(2),
        ];
        let before = hot.b3_report();
        assert_eq!(hot.call("run", &args), slow.call("run", &args));
        assert_eq!(
            hot.b3_report().indirect_bridge_calls - before.indirect_bridge_calls,
            31
        );
        assert_eq!(
            hot.b3_report().relocation_exits,
            // The cold admission and the fused window each refresh their backing.
            before.relocation_exits + 2
        );
        assert_eq!(&*hot.memory("mem").unwrap(), &*slow.memory("mem").unwrap());
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn fused_table_window_publishes_preceding_writes_exactly_once_on_fault() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    let sig = m.ty(&[I32, I32], &[I32]);
    let inc = m.func(
        sig,
        &[],
        Code::new()
            .get(0)
            .get(0)
            .mem(0x2d, 0, 0)
            .i32(1)
            .op(0x6a)
            .mem(0x3a, 0, 0)
            .get(0)
            .mem(0x2d, 0, 1)
            .get(1)
            .i32(2)
            .op(0x6b)
            .op(0x6d),
    );
    m.table(1, None);
    m.elements(0, 0, &[inc]);
    m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .i32(0)
                    .call_indirect(sig, 0)
                    .set(2)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(2),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::new(&bytes).unwrap();
    slow.enable_hot_b3(100000);
    for i in [&mut hot, &mut slow] {
        for _ in 0..4 {
            i.call("run", &[Value::I32(1), Value::I32(4)]).unwrap();
        }
    }
    for (base, fuel, writes, trap) in [
        (0, 5, 2, Trap::OutOfFuel),
        (0, 6, 3, Trap::DivisionByZero),
        (65535, 8, 1, Trap::OutOfBoundsMemory),
    ] {
        let args = [Value::I32(4), Value::I32(base)];
        let before = hot.b3_report();
        let old = hot.memory("mem").unwrap()[base as usize];
        for i in [&mut hot, &mut slow] {
            i.set_fuel(fuel);
            assert_eq!(i.call("run", &args), Err(CallError::Trap(trap)));
            assert_eq!(i.memory("mem").unwrap()[base as usize], old + writes);
        }
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        assert_eq!(
            hot.b3_profile(inc).unwrap().last_trap,
            slow.b3_profile(inc).unwrap().last_trap
        );
        let after = hot.b3_report();
        if base == 0 {
            assert_eq!(
                after.indirect_bridge_entries - before.indirect_bridge_entries,
                1
            );
            assert_eq!(
                after.window_accesses - before.window_accesses,
                3 * u64::from(writes)
            );
        } else {
            assert_eq!(
                after.indirect_bridge_entries,
                before.indirect_bridge_entries
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_table_handoffs_check_ownership_before_resuming_or_reusing_ordinals() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let f = m.import_func("env", "f", sig);
    let g = m.import_func("env", "g", sig);
    m.table(3, Some(5));
    m.elements(0, 0, &[f, g]);
    m.export("t", 1, 0);
    let entry = m.export_func(
        "run",
        &[EXTERNREF, I32],
        &[EXTERNREF, I32],
        &[],
        Code::new()
            .get(0)
            .i32(6)
            .get(1)
            .call_indirect(sig, 0)
            .i32(1)
            .op(0x6a),
    );
    let host = |n| HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], n);
    let mut imports = Imports::new();
    imports.function("env", "f", host(91));
    imports.function("env", "g", host(92).with_origin((1, 92)));
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let table = i.exported_table("t").unwrap();
    let foreign = i.add_function(host(93).with_origin((2, 93))).unwrap();
    table.set(2, Value::FuncRef(Some(foreign))).unwrap();
    let args = |slot| [Value::ExternRef(Some(83)), Value::I32(slot)];
    let enter = |slot, expected| {
        let Turn::Import(call) = i.begin(entry, &args(slot), 2).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.slot, expected);
        assert_eq!(call.request.args, [Value::I32(6)]);
        assert!(call.possible_handles().any(|n| n == 83));
        assert_eq!(i.fuel_left(), 0);
        *call
    };
    let finish = |call| {
        let Turn::Returned(out) = i.resume(call, &[Value::I32(7)], 50).unwrap() else {
            panic!()
        };
        assert_eq!(out, [args(0)[0], Value::I32(8)]);
        assert_eq!(i.fuel_left(), 0);
    };
    for _ in 0..3 {
        finish(enter(0, 91));
        finish(enter(1, g));
        finish(enter(2, foreign));
    }
    let report = i.b3_report();
    assert_eq!(
        (report.indirect_vm_resolutions, report.indirect_vm_hits),
        (3, 6)
    );
    assert!(report.native_entries >= 9);
    let outer = enter(2, foreign);
    table.set(0, Value::FuncRef(Some(g))).unwrap();
    drop(enter(0, g));
    finish(enter(2, foreign));
    i.release_functions();
    assert!(matches!(
        i.begin(entry, &args(2), 2),
        Err(CallError::Trap(Trap::Inconsistent))
    ));
    assert_eq!(
        i.add_function(HostFunction::suspending(&[], &[ValueType::I32], 7)),
        Some(foreign)
    );
    assert!(matches!(
        i.begin(entry, &args(2), 2),
        Err(CallError::Trap(Trap::BadSignature))
    ));
    i.release_functions();
    assert_eq!(i.add_function(host(17).with_origin((3, 17))), Some(foreign));
    finish(enter(2, foreign));
    finish(outer);
    assert_eq!(i.b3_report().indirect_vm_resolutions, 5);
    assert!(matches!(
        i.begin(entry, &args(2), 1),
        Err(CallError::Trap(Trap::OutOfFuel))
    ));
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn nested_native_admissions_match_real_wrappers_at_every_short_exit() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("mem", 2, 0);
    let sig = m.ty(&[I32, I32], &[I32]);
    let store = m.func(sig, &[], Code::new().get(0).get(1).mem(0x3a, 0, 0).get(1));
    let wrapper = m.func(sig, &[], Code::new().get(0).get(1).call(store));
    m.table(1, None);
    m.elements(0, 0, &[wrapper]);
    let run = m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .i32(0)
                    .call_indirect(sig, 0)
                    .set(2)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(2),
    );
    let bytes = m.build();
    let limits = Limits {
        max_call_depth: 3,
        max_stack_slots: 12,
        ..Default::default()
    };
    let mut hot = Instance::with_limits(&bytes, limits).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::with_limits(&bytes, limits).unwrap();
    slow.enable_hot_b3(100000);
    let args = |n, address| [Value::I32(n), Value::I32(address)];
    for i in [&mut hot, &mut slow] {
        i.set_fuel(30);
        i.call("run", &args(10, 0)).unwrap();
    }
    for fuel in (1..=12).chain(189..=202) {
        let before = hot.b3_report();
        let input = args(67, 1);
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("run", &input), slow.call("run", &input));
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        assert_eq!(
            hot.memory("mem").unwrap()[1],
            slow.memory("mem").unwrap()[1]
        );
        for function in [run, wrapper, store] {
            let a = hot.b3_profile(function).unwrap();
            let b = slow.b3_profile(function).unwrap();
            assert_eq!(
                (a.entries, a.backedges, a.last_trap),
                (b.entries, b.backedges, b.last_trap),
                "fuel={fuel} function={function}"
            );
        }
        let after = hot.b3_report();
        assert_eq!(
            after.indirect_bridge_calls - before.indirect_bridge_calls,
            (fuel / 3).min(67)
        );
        assert_eq!(
            after.indirect_bridge_entries - before.indirect_bridge_entries,
            (fuel / 3).min(67).div_ceil(64)
        );
    }
    for occupied in [(1, 0), (0, 5), (0, 0)] {
        for fuel in [1, 2, 3, 4] {
            let input = args(1, -1);
            let a = hot.begin_bounded(run, &input, fuel, occupied).err();
            let b = slow.begin_bounded(run, &input, fuel, occupied).err();
            assert_eq!(a, b);
            if fuel >= 3 {
                assert_eq!(
                    a,
                    Some(CallError::Trap(if occupied == (0, 0) {
                        Trap::OutOfBoundsMemory
                    } else {
                        Trap::StackOverflow
                    }))
                );
            }
            assert_eq!(hot.fuel_left(), slow.fuel_left());
            for function in [run, wrapper, store] {
                assert_eq!(
                    hot.b3_profile(function).unwrap().last_trap,
                    slow.b3_profile(function).unwrap().last_trap
                );
            }
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn fused_indexed_array_updates_recheck_each_address_before_publication() {
    let mut m = Module::new();
    m.memory(1, Some(1));
    m.export("mem", 2, 0);
    let sig = m.ty(&[I32, I32], &[I32]);
    let put = m.func(
        sig,
        &[],
        Code::new()
            .get(0)
            .get(1)
            .mem(0x3a, 0, 1)
            .get(0)
            .mem(0x2c, 0, 1),
    );
    m.table(1, None);
    m.elements(0, 0, &[put]);
    m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(2)
                    .get(1)
                    .i32(2)
                    .op(0x6a)
                    .get(0)
                    .i32(0)
                    .call_indirect(sig, 0)
                    .op(0x6a)
                    .set(2)
                    .get(1)
                    .i32(1)
                    .op(0x6a)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(2),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100000);
    for i in [&mut hot, &mut cold] {
        i.call("run", &[Value::I32(4), Value::I32(42)]).unwrap();
    }
    for (addr, n, fuel, completed) in [
        (-2, 4, 8, 4),
        (-3, 4, 8, 0),
        (20, 130, 260, 130),
        (65530, 6, 12, 3),
        (500, 9, 7, 3),
    ] {
        let args = [Value::I32(n), Value::I32(addr)];
        let before = hot.b3_report();
        hot.set_fuel(fuel);
        cold.set_fuel(fuel);
        assert_eq!(hot.call("run", &args), cold.call("run", &args));
        assert_eq!(&*hot.memory("mem").unwrap(), &*cold.memory("mem").unwrap());
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        assert_eq!(
            hot.b3_profile(put).unwrap().last_trap,
            cold.b3_profile(put).unwrap().last_trap
        );
        let after = hot.b3_report();
        assert_eq!(
            after.indirect_bridge_entries - before.indirect_bridge_entries,
            completed
        );
        assert_eq!(
            after.window_accesses - before.window_accesses,
            completed * 2
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn profile_kernel() -> Vec<u8> {
    let mut m = Module::new();
    let a = m.ty(&[I32], &[I32]);
    let b = m.ty(&[I32, I32], &[I32]);
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    m.data(3, &[7, 13]);
    let g = m.global(I32, true, Code::new().i32(4));
    let add = m.func(a, &[], Code::new().get(0).i32(3).op(0x6a));
    let sub = m.func(a, &[], Code::new().get(0).i32(1).op(0x6b));
    let choose = m.func(
        a,
        &[],
        Code::new()
            .get(0)
            .i32(1)
            .op(0x71)
            .if_(&[I32], Code::new().i32(5), Some(Code::new().i32(7)))
            .get(0)
            .op(0x6a),
    );
    let mul = m.func(a, &[], Code::new().get(0).i32(3).op(0x6c));
    let read = m.func(b, &[], Code::new().get(0).mem(0x2d, 0, 0).get(1).op(0x6a));
    let store = m.func(b, &[], Code::new().get(0).get(1).mem(0x3a, 0, 0).get(1));
    let div = m.func(a, &[], Code::new().i32(120).get(0).op(0x6d));
    let global = m.func(a, &[], Code::new().get(0).global_get(g).op(0x6a));
    let graph = m.func(a, &[], Code::new().get(0).call(choose).call(add));
    let forward = m.func(a, &[], Code::new().get(0).call(choose));
    m.table(12, Some(14));
    m.export("t", 1, 0);
    m.elements(0, 0, &[add, sub, choose, mul, read, store, div, global]);
    for (name, expr) in [
        (
            "two",
            Code::new()
                .get(2)
                .get(0)
                .i32(1)
                .op(0x71)
                .call_indirect(a, 0),
        ),
        (
            "three",
            Code::new()
                .get(2)
                .get(0)
                .i32(3)
                .op(0x71)
                .tee(3)
                .i32(0)
                .get(3)
                .i32(3)
                .op(0x47)
                .op(0x1b)
                .call_indirect(a, 0),
        ),
        (
            "four",
            Code::new()
                .get(2)
                .get(0)
                .i32(3)
                .op(0x71)
                .call_indirect(a, 0),
        ),
        (
            "bytes",
            Code::new()
                .get(1)
                .get(0)
                .get(0)
                .i32(1)
                .op(0x71)
                .i32(4)
                .op(0x6a)
                .call_indirect(b, 0),
        ),
        (
            "globals",
            Code::new()
                .get(2)
                .get(0)
                .i32(1)
                .op(0x71)
                .i32(7)
                .op(0x6c)
                .call_indirect(a, 0),
        ),
        ("branch", Code::new().get(2).call(choose)),
        ("forward", Code::new().get(2).call(forward)),
        ("graph", Code::new().get(2).call(graph)),
    ] {
        m.export_func(
            name,
            &[I32, I32],
            &[I32],
            &[(2, I32)],
            Code::new()
                .loop_(&[0x40], expr.set(2).get(0).i32(1).op(0x6b).tee(0).br_if(0))
                .get(2),
        );
    }
    m.build()
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "bounded native profile and thread CPU comparison"]
fn bounded_profile_cpu() {
    fn cpu() -> u64 {
        std::thread::yield_now();
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
    let bytes = profile_kernel();
    for name in [
        "two", "three", "four", "bytes", "globals", "branch", "forward", "graph",
    ] {
        let args = [Value::I32(48), Value::I32(3)];
        let mut oracle = Instance::new(&bytes).unwrap();
        let expected = oracle.call(name, &args).unwrap();
        for jit in [false, true] {
            let mut i = Instance::new(&bytes).unwrap();
            if jit {
                i.enable_hot_b3(2);
            }
            let run = |i: &mut Instance| {
                assert_eq!(i.call(name, &args).unwrap(), expected);
            };
            for _ in 0..5 {
                run(&mut i);
            }
            let before = i.b3_report();
            let mut samples = [0; 5];
            for sample in &mut samples {
                let start = cpu();
                for _ in 0..128 {
                    run(&mut i);
                }
                *sample = (cpu() - start) / 128;
            }
            samples.sort_unstable();
            let r = i.b3_report();
            eprintln!(
                "{name} jit={jit} cpu_ns={} native={} ir={} guards={} misses={} profiled={} graph={} checks={}",
                samples[2],
                r.native_entries - before.native_entries,
                r.ir_entries - before.ir_entries,
                r.indirect_guards - before.indirect_guards,
                r.indirect_misses - before.indirect_misses,
                r.profile_calls - before.profile_calls,
                r.graph_calls - before.graph_calls,
                r.profile_checks - before.profile_checks
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profile_selected_loops_fuse_rotating_targets_and_recover_cold_calls() {
    let bytes = profile_kernel();
    for (name, count) in [("two", 2), ("three", 3), ("four", 4)] {
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(1);
        let mut cold = Instance::new(&bytes).unwrap();
        cold.enable_hot_b3(100000);
        let args = [Value::I32(66), Value::I32(3)];
        for i in [&mut hot, &mut cold] {
            i.call(name, &args).unwrap();
        }
        let warmed = hot.b3_report();
        assert_eq!(warmed.profile_versions, 1, "{name} {warmed:?}");
        for fuel in [
            1, 2, 3, 4, 5, 64, 125, 126, 127, 128, 129, 130, 131, 132, 133,
        ] {
            let before = hot.b3_report();
            hot.set_fuel(fuel);
            cold.set_fuel(fuel);
            assert_eq!(hot.call(name, &args), cold.call(name, &args));
            assert_eq!(hot.fuel_left(), cold.fuel_left());
            let after = hot.b3_report();
            let calls = (fuel / 2).min(66);
            assert_eq!(after.profile_calls - before.profile_calls, calls);
            assert_eq!(
                after.profile_entries - before.profile_entries,
                calls.div_ceil(64)
            );
            assert_eq!(
                after.profile_checks - before.profile_checks,
                calls.div_ceil(64) * count
            );
            for index in 0..count {
                assert_eq!(
                    hot.b3_profile(index as u32).unwrap().entries,
                    cold.b3_profile(index as u32).unwrap().entries
                );
            }
        }
        let table = hot.exported_table("t").unwrap();
        let before = hot.b3_report();
        table.set(10, Value::FuncRef(None)).unwrap();
        hot.call(name, &args).unwrap();
        assert_eq!(hot.b3_report().profile_calls, before.profile_calls + 66);
        table.set(0, Value::FuncRef(Some(4))).unwrap();
        assert_eq!(
            hot.call(name, &args),
            Err(CallError::Trap(Trap::BadSignature))
        );
        assert_eq!(hot.b3_report().profile_retired, 1);
        table.set(0, Value::FuncRef(Some(0))).unwrap();
        for _ in 0..3 {
            hot.call(name, &args).unwrap();
        }
        assert!(hot.b3_report().profile_versions >= 2);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profiled_table_window_hands_off_after_publishing_the_exact_prefix() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("mem", 2, 0);
    let sig = m.ty(&[I32, I32], &[I32]);
    let read = m.func(sig, &[], Code::new().get(0).mem(0x2d, 0, 0));
    let write = m.func(sig, &[], Code::new().get(0).get(1).mem(0x3a, 0, 0).get(1));
    let div = m.func(sig, &[], Code::new().get(1).get(0).op(0x6d));
    m.table(4, Some(6));
    m.export("t", 1, 0);
    m.elements(0, 0, &[read, write, read, div]);
    let entry = m.export_func(
        "run",
        &[I32, I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .get(0)
                    .get(2)
                    .op(0x71)
                    .call_indirect(sig, 0)
                    .set(3)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(3),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    cold.enable_hot_b3(100000);
    let run = |i: &mut Instance, n, addr, mask, fuel| {
        i.set_fuel(fuel);
        i.call("run", &[Value::I32(n), Value::I32(addr), Value::I32(mask)])
    };
    for i in [&mut hot, &mut cold] {
        run(i, 48, 0, 1, 96).unwrap();
    }
    let r = hot.b3_report();
    run(&mut hot, 48, 0, 1, 96).unwrap();
    run(&mut cold, 48, 0, 1, 96).unwrap();
    assert_eq!(hot.b3_report().profile_calls - r.profile_calls, 48);
    assert_eq!(hot.b3_report().window_checks - r.window_checks, 1);
    for (n, addr, mask, fuel) in [
        (5, 0, 3, 10),
        (6, 0, 1, 9),
        (2, -1, 1, 4),
        (5, 0, 3, 6),
        (5, 0, 3, 5),
        (5, 0, 3, 10),
    ] {
        assert_eq!(
            run(&mut hot, n, addr, mask, fuel),
            run(&mut cold, n, addr, mask, fuel)
        );
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        for idx in [read, write, div, entry] {
            let a = hot.b3_profile(idx).unwrap();
            let b = cold.b3_profile(idx).unwrap();
            assert_eq!(
                (a.last_trap, a.backedges, a.entries),
                (b.last_trap, b.backedges, b.entries)
            );
        }
        assert_eq!(
            hot.memory("mem").unwrap()[0],
            cold.memory("mem").unwrap()[0]
        );
    }
    assert!(hot.b3_report().profile_exits >= 1);
    for i in [&mut hot, &mut cold] {
        i.exported_memory("mem").unwrap().grow(1).unwrap();
    }
    assert_eq!(
        run(&mut hot, 48, 65536, 1, 96),
        run(&mut cold, 48, 65536, 1, 96)
    );
    assert_eq!(hot.memory("mem").unwrap()[65536], 1);
    assert!(hot.b3_report().profile_retired >= 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_direct_graphs_pay_all_partial_admissions_and_join_results() {
    let bytes = profile_kernel();
    for (name, cost) in [("branch", 1), ("forward", 2), ("graph", 3)] {
        let mut hot = Instance::new(&bytes).unwrap();
        hot.enable_hot_b3(1);
        let mut slow = Instance::new(&bytes).unwrap();
        slow.enable_hot_b3(100000);
        let args = [Value::I32(66), Value::I32(3)];
        for i in [&mut hot, &mut slow] {
            i.call(name, &args).unwrap();
        }
        assert!(hot.b3_report().graph_entries > 0, "{name}");
        let end = 66 * (cost + 1);
        for fuel in (1..=16).chain(end - 12..=end + 1) {
            let before = hot.b3_report();
            hot.set_fuel(fuel);
            slow.set_fuel(fuel);
            assert_eq!(hot.call(name, &args), slow.call(name, &args));
            assert_eq!(hot.fuel_left(), slow.fuel_left());
            let after = hot.b3_report();
            let iterations = (fuel / (cost + 1)).min(66);
            assert_eq!(
                after.graph_entries - before.graph_entries,
                iterations.div_ceil(64),
                "{name} {fuel}"
            );
            assert_eq!(after.graph_calls - before.graph_calls, iterations * cost);
            for idx in 0..18 {
                let a = hot.b3_profile(idx).unwrap();
                let b = slow.b3_profile(idx).unwrap();
                assert_eq!(
                    (a.last_trap, a.entries, a.backedges),
                    (b.last_trap, b.entries, b.backedges),
                    "{name} {idx} {fuel}"
                );
            }
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profiled_globals_are_published_before_suspension_and_reloaded_after_reentry() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let callback = m.import_func("env", "cb", ty);
    m.import_global("env", "g", I32, true);
    let read = m.func(ty, &[], Code::new().global_get(0));
    let inc = m.func(
        ty,
        &[],
        Code::new()
            .global_get(0)
            .i32(1)
            .op(0x6a)
            .global_set(0)
            .global_get(0),
    );
    m.table(4, Some(5));
    m.export("t", 1, 0);
    m.elements(0, 0, &[read, inc, read, callback]);
    let run = m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(0)
                    .get(0)
                    .get(1)
                    .op(0x71)
                    .call_indirect(ty, 0)
                    .set(2)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(2),
    );
    let g = Global::new(Value::I32(0), true);
    let mut imports = Imports::new();
    imports.global("env", "g", &g);
    imports.function(
        "env",
        "cb",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 82),
    );
    let mut i = Instance::with_imports(&m.build(), imports).unwrap();
    i.enable_hot_b3(1);
    let args = |n, k| [Value::I32(n), Value::I32(k)];
    let invoke = |n, fuel| {
        let Turn::Returned(out) = i.begin(run, &args(n, 1), fuel).unwrap() else {
            panic!()
        };
        out
    };
    assert_eq!(invoke(48, 96), [Value::I32(24)]);
    let before = i.b3_report();
    g.set(Value::I32(100)).unwrap();
    assert_eq!(invoke(48, 96), [Value::I32(124)]);
    assert_eq!(i.b3_report().profile_calls - before.profile_calls, 48);
    let Turn::Import(call) = i.begin(run, &args(5, 3), 10).unwrap() else {
        panic!()
    };
    assert_eq!(call.request.slot, 82);
    assert_eq!(call.request.args, [Value::I32(3)]);
    assert_eq!(i.fuel_left(), 4);
    assert_eq!(g.get(), Value::I32(125));
    assert_eq!(i.b3_report().profile_exits, before.profile_exits + 1);
    g.set(Value::I32(20)).unwrap();
    assert_eq!(invoke(4, 8), [Value::I32(22)]);
    i.exported_table("t")
        .unwrap()
        .set(1, Value::FuncRef(Some(read)))
        .unwrap();
    let Turn::Returned(out) = i.resume(*call, &[Value::I32(33)], 4).unwrap() else {
        panic!()
    };
    assert_eq!(out, [Value::I32(22)]);
    assert_eq!(g.get(), Value::I32(22));
    assert_eq!(i.fuel_left(), 0);
    assert!(i.b3_report().profile_retired > before.profile_retired);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profiled_direct_graphs_charge_until_the_failing_body_and_commit_global_writes() {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let g = m.global(I32, true, Code::new().i32(0));
    let step = m.func(
        sig,
        &[],
        Code::new()
            .global_get(g)
            .i32(1)
            .op(0x6a)
            .global_set(g)
            .get(0),
    );
    let quotient = m.func(
        sig,
        &[],
        Code::new().i32(120).get(0).i32(2).op(0x6b).op(0x6d),
    );
    let graph = m.func(
        sig,
        &[],
        Code::new().get(0).call(step).call(quotient).call(step),
    );
    let run = m.export_func(
        "run",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(0)
                    .call(graph)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1),
    );
    m.export_func("value", &[], &[I32], &[], Code::new().global_get(g));
    let bytes = m.build();
    let limits = Limits {
        max_call_depth: 3,
        max_stack_slots: 12,
        ..Default::default()
    };
    let mut hot = Instance::with_limits(&bytes, limits).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::with_limits(&bytes, limits).unwrap();
    cold.enable_hot_b3(100000);
    for i in [&mut hot, &mut cold] {
        for _ in 0..10 {
            i.call("run", &[Value::I32(1)]).unwrap();
        }
    }
    let before = hot.b3_report();
    for fuel in (1..=20).chain(320..=332) {
        let args = [Value::I32(if fuel <= 20 { 4 } else { 67 })];
        for i in [&mut hot, &mut cold] {
            i.set_fuel(fuel);
        }
        assert_eq!(hot.call("run", &args), cold.call("run", &args));
        assert_eq!(hot.fuel_left(), cold.fuel_left());
        for f in [run, graph, step, quotient] {
            let a = hot.b3_profile(f).unwrap();
            let b = cold.b3_profile(f).unwrap();
            assert_eq!(
                (a.entries, a.last_trap, a.backedges),
                (b.entries, b.last_trap, b.backedges),
                "fuel={fuel} f={f}"
            );
        }
        assert_eq!(hot.call("value", &[]), cold.call("value", &[]));
    }
    let r = hot.b3_report();
    assert!(r.graph_entries > before.graph_entries);
    assert!(r.native_traps > before.native_traps);
    // A fault in the middle call reaches the first edge of the last
    // iteration but never forwards its missing quotient to the final step.
    hot.set_fuel(20);
    assert_eq!(
        hot.call("run", &[Value::I32(4)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    let final_report = hot.b3_report();
    assert_eq!(final_report.graph_calls - r.graph_calls, 11);
    assert_eq!(final_report.forwarded_results - r.forwarded_results, 5);
    assert_eq!(final_report.register_results - r.register_results, 5);
    assert_eq!(hot.fuel_left(), 6);
    for occupied in [(0, 1), (1, 0)] {
        let hot_error = hot.begin_bounded(run, &[Value::I32(4)], 20, occupied).err();
        let cold_error = cold
            .begin_bounded(run, &[Value::I32(4)], 20, occupied)
            .err();
        assert_eq!(hot_error, cold_error);
        assert_eq!(hot.fuel_left(), cold.fuel_left());
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profiled_table_shapes_separate_four_types_and_bound_recompilation() {
    let mut m = Module::new();
    m.table(8, Some(10));
    m.export("t", 1, 0);
    let mut targets = Vec::new();
    let cases = [
        ("i", I32, 0x6a, 0x6b),
        ("l", I64, 0x7c, 0x7d),
        ("f", F32, 0x92, 0x93),
        ("d", F64, 0xa0, 0xa1),
    ];
    for (name, ty, plus, minus) in cases {
        let sig = m.ty(&[ty], &[ty]);
        let offset = targets.len() as i32;
        for (op, k) in [(plus, 3), (minus, 1)] {
            let code = Code::new().get(0);
            let body = match ty {
                I32 => code.i32(k),
                I64 => code.i64(i64::from(k)),
                F32 => code.f32(k as f32),
                _ => code.f64(f64::from(k)),
            };
            targets.push(m.func(sig, &[], body.op(op)));
        }
        m.export_func(
            name,
            &[I32],
            &[ty],
            &[(1, ty)],
            Code::new()
                .loop_(
                    &[0x40],
                    Code::new()
                        .get(1)
                        .get(0)
                        .i32(1)
                        .op(0x71)
                        .i32(offset)
                        .op(0x6a)
                        .call_indirect(sig, 0)
                        .set(1)
                        .get(0)
                        .i32(1)
                        .op(0x6b)
                        .tee(0)
                        .br_if(0),
                )
                .get(1),
        );
    }
    m.elements(0, 0, &targets);
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut cold = Instance::new(&bytes).unwrap();
    let args = [Value::I32(48)];
    for (name, ..) in cases {
        for _ in 0..2 {
            assert_eq!(hot.call(name, &args), cold.call(name, &args));
        }
    }
    assert_eq!(hot.b3_report().profile_versions, 4);
    let table = hot.exported_table("t").unwrap();
    let before = hot.b3_report();
    table.set(0, Value::FuncRef(Some(targets[2]))).unwrap();
    assert_eq!(
        hot.call("i", &args),
        Err(CallError::Trap(Trap::BadSignature))
    );
    for name in ["l", "f", "d"] {
        assert_eq!(hot.call(name, &args), cold.call(name, &args));
    }
    let next = hot.b3_report();
    assert_eq!(next.profile_retired - before.profile_retired, 1);
    assert_eq!(next.profile_calls - before.profile_calls, 144);
    for _ in 0..10 {
        table.set(0, Value::FuncRef(Some(targets[0]))).unwrap();
        assert_eq!(hot.call("i", &args), Ok(vec![Value::I32(48)]));
    }
    let after = hot.b3_report();
    assert_eq!(after.profile_versions, 9);
    assert_eq!(after.profile_retired, 6);
    assert_eq!(after.profile_versions - after.profile_retired, 3);
    hot.invalidate_b3();
    assert_eq!(hot.b3_report().native_bytes, 0);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn counted_cases() -> Vec<u8> {
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let a = m.global(I32, true, Code::new().i32(0));
    let b = m.global(I32, true, Code::new().i32(0));
    m.memory(1, Some(3));
    m.export("mem", 2, 0);
    m.export("x", 3, a);
    m.export("y", 3, b);
    let plus = m.func(sig, &[], Code::new().get(0).i32(3).op(0x6a));
    let mul = m.func(sig, &[], Code::new().get(0).i32(3).op(0x6c));
    let minus = m.func(sig, &[], Code::new().get(0).i32(1).op(0x6b));
    let diamond = m.func(
        sig,
        &[],
        Code::new()
            .get(0)
            .get(0)
            .i32(1)
            .op(0x71)
            .if_(
                &[I32],
                Code::new().get(0).call(plus),
                Some(Code::new().get(0).call(minus)),
            )
            .op(0x6a),
    );
    let chain = m.func(
        sig,
        &[],
        Code::new()
            .get(0)
            .call(plus)
            .call(mul)
            .call(minus)
            .call(plus),
    );
    let update = || {
        Code::new()
            .global_get(a)
            .get(0)
            .op(0x6a)
            .global_set(a)
            .global_get(b)
            .global_get(a)
            .op(0x73)
            .global_set(b)
    };
    let mixed = update()
        .get(1)
        .global_get(a)
        .mem(0x3a, 0, 0)
        .get(1)
        .global_get(b)
        .mem(0x3b, 0, 1)
        .get(1)
        .get(0)
        .mem(0x36, 0, 3)
        .get(1)
        .mem(0x2f, 0, 0)
        .get(1)
        .mem(0x28, 0, 2)
        .op(0x73)
        .get(1)
        .mem(0x2c, 0, 1)
        .op(0x6a)
        .set(2);
    for (name, body) in [
        ("cells", update().global_get(b).set(2)),
        ("mixed", mixed),
        ("diamond", Code::new().get(0).call(diamond).set(2)),
        ("chain", Code::new().get(2).call(chain).set(2)),
    ] {
        let prefix = if matches!(name, "cells" | "mixed") {
            Code::new().i32(0).global_set(a).i32(0).global_set(b)
        } else {
            Code::new()
        };
        m.export_func(
            name,
            &[I32, I32],
            &[I32],
            &[(1, I32)],
            prefix
                .loop_(&[0x40], body.get(0).i32(1).op(0x6b).tee(0).br_if(0))
                .get(2),
        );
    }
    m.build()
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "bounded counted region benchmark"]
fn bounded_counted_cpu() {
    fn cpu() -> u64 {
        std::thread::yield_now();
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
    let bytes = counted_cases();
    for name in ["cells", "mixed", "diamond", "chain"] {
        let args = [Value::I32(48), Value::I32(33)];
        let expected = Instance::new(&bytes).unwrap().call(name, &args).unwrap();
        for native in [false, true] {
            let mut i = Instance::new(&bytes).unwrap();
            if native {
                i.enable_hot_b3(2);
            }
            let run = |i: &mut Instance| assert_eq!(i.call(name, &args).unwrap(), expected);
            for _ in 0..5 {
                run(&mut i);
            }
            let before = i.b3_report();
            interp::WORK.set((0, 0));
            let mut times = [0; 5];
            for t in &mut times {
                let start = cpu();
                for _ in 0..128 {
                    run(&mut i);
                }
                *t = (cpu() - start) / 128;
            }
            let (visits, slides) = interp::WORK.get();
            times.sort_unstable();
            let r = i.b3_report();
            eprintln!(
                "{name} native={native} cpu_ns={} entries={} ir={} dispatch={} slide={} graph={} forwarded={} copied={} registers={}",
                times[2],
                (r.native_entries - before.native_entries) / 640,
                (r.ir_entries - before.ir_entries) / 640,
                visits / 640,
                slides / 640,
                (r.graph_calls - before.graph_calls) / 640,
                (r.forwarded_results - before.forwarded_results) / 640,
                (r.copied_results - before.copied_results) / 640,
                (r.register_results - before.register_results) / 640
            );
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn counted_regions_bind_two_live_cells_and_decline_import_aliases() {
    let mut m = Module::new();
    m.import_global("env", "x", I32, true);
    m.import_global("env", "y", I32, true);
    m.export_func(
        "run",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .global_get(0)
                    .i32(1)
                    .op(0x6a)
                    .global_set(0)
                    .global_get(1)
                    .global_get(0)
                    .op(0x6a)
                    .global_set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .global_get(1),
    );
    let bytes = m.build();
    for alias in [false, true] {
        let make = || {
            let x = Global::new(Value::I32(1), true);
            let y = if alias {
                x.clone()
            } else {
                Global::new(Value::I32(3), true)
            };
            let mut imports = Imports::new();
            imports.global("env", "x", &x);
            imports.global("env", "y", &y);
            (Instance::with_imports(&bytes, imports).unwrap(), x, y)
        };
        let (mut i, x, y) = make();
        let (mut slow, a, b) = make();
        i.enable_hot_b3(1);
        slow.enable_hot_b3(100000);
        for fuel in [1, 2, 3, 45, 63, 64, 65, 66, 67] {
            x.set(Value::I32(7)).unwrap();
            a.set(Value::I32(7)).unwrap();
            i.set_fuel(fuel);
            slow.set_fuel(fuel);
            let args = [Value::I32(66)];
            assert_eq!(i.call("run", &args), slow.call("run", &args));
            assert_eq!(i.fuel_left(), slow.fuel_left());
            assert_eq!((x.get(), y.get()), (a.get(), b.get()));
            assert_eq!(
                i.b3_profile(0).unwrap().last_trap,
                slow.b3_profile(0).unwrap().last_trap
            );
        }
        let r = i.b3_report();
        if alias {
            assert!(r.cell_exits > 0);
            assert_eq!(r.cell_entries, 0);
        } else {
            assert!(r.cell_entries > 0 && r.cell_entries < 20);
            assert_eq!(r.cell_exits, 0);
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn counted_mixed_windows_publish_completed_writes_and_resume_after_grow() {
    let bytes = counted_cases();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::new(&bytes).unwrap();
    slow.enable_hot_b3(100000);
    let entry = hot.function_index("mixed").unwrap();
    let mut compare = |hot: &mut Instance, addr, fuel| {
        let args = [Value::I32(66), Value::I32(addr)];
        let r = hot.b3_report();
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        let expected = slow.call("mixed", &args);
        assert_eq!(hot.call("mixed", &args), expected);
        assert_eq!(slow.fuel_left(), hot.fuel_left());
        for name in ["x", "y"] {
            assert_eq!(hot.global(name), slow.global(name));
        }
        assert_eq!(
            hot.b3_profile(entry).unwrap().last_trap,
            slow.b3_profile(entry).unwrap().last_trap
        );
        assert_eq!(&*hot.memory("mem").unwrap(), &*slow.memory("mem").unwrap());
        let after = hot.b3_report();
        if addr == 65529 {
            assert_eq!(after.window_accesses - r.window_accesses, 6 * fuel.min(66));
            assert_eq!(
                after.window_checks - r.window_checks,
                fuel.min(66).div_ceil(64)
            );
            assert_eq!(
                after.native_entries - r.native_entries,
                fuel.min(66).div_ceil(64)
            );
        } else {
            assert_eq!(expected, Err(CallError::Trap(Trap::OutOfBoundsMemory)));
            assert!(after.window_misses > r.window_misses);
        }
    };
    for fuel in [1, 2, 3, 63, 64, 65, 66, 67] {
        compare(&mut hot, 65529, fuel);
    }
    for addr in [65530, 65534, 65535, 65536, -1] {
        compare(&mut hot, addr, 66);
    }
    for delta in [0, 1] {
        let r = hot.b3_report();
        let addr = if delta == 0 { 65529 } else { 65534 };
        for i in [&mut hot, &mut slow] {
            i.exported_memory("mem").unwrap().grow(delta).unwrap();
            i.set_fuel(66);
        }
        let args = [Value::I32(66), Value::I32(addr)];
        assert_eq!(hot.call("mixed", &args), slow.call("mixed", &args));
        assert_eq!(&*hot.memory("mem").unwrap(), &*slow.memory("mem").unwrap());
        let after = hot.b3_report();
        assert_eq!(after.relocation_exits - r.relocation_exits, 1);
        assert_eq!(after.window_accesses - r.window_accesses, 396);
    }
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn counted_mixed_offsets_wrap_before_the_memarg_and_keep_numeric_trap_pcs() {
    let mut m = Module::new();
    m.memory(1, Some(2));
    m.export("m", 2, 0);
    let x = m.global(I32, true, Code::new().i32(0));
    let y = m.global(I64, true, Code::new().i64(0));
    m.export("x", 3, x);
    m.export("y", 3, y);
    let addr = || Code::new().get(0).i32(2).op(0x6a);
    let entry = m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .global_get(x)
                    .i32(1)
                    .op(0x6a)
                    .global_set(x)
                    .then(addr())
                    .i64(-129)
                    .mem(0x37, 0, 1)
                    .then(addr())
                    .get(1)
                    .mem(0x3b, 0, 3)
                    .then(addr())
                    .mem(0x34, 0, 1)
                    .global_set(y)
                    .then(addr())
                    .mem(0x2c, 0, 2)
                    .get(1)
                    .i32(2)
                    .op(0x6b)
                    .op(0x6d)
                    .op(0x1a)
                    .get(1)
                    .i32(1)
                    .op(0x6b)
                    .tee(1)
                    .br_if(0),
            )
            .global_get(x),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::new(&bytes).unwrap();
    slow.enable_hot_b3(100000);
    for (base, n, fuel) in [
        (-2, 1, 1),
        (-3, 1, 1),
        (65525, 5, 3),
        (65525, 5, 5),
        (65526, 5, 5),
        (-1, 67, 67),
    ] {
        let args = [Value::I32(base), Value::I32(n)];
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("run", &args), slow.call("run", &args));
        for name in ["x", "y"] {
            assert_eq!(hot.global(name), slow.global(name));
        }
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        assert_eq!(&*hot.memory("m").unwrap(), &*slow.memory("m").unwrap());
        assert_eq!(
            hot.b3_profile(entry).unwrap().last_trap,
            slow.b3_profile(entry).unwrap().last_trap
        );
    }
    let r = hot.b3_report();
    assert!(r.window_accesses > 200 && r.native_traps >= 2 && r.window_misses >= 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn counted_diamond_preserves_live_operands_and_both_frame_limits() {
    let bytes = counted_cases();
    let limits = Limits {
        max_call_depth: 3,
        max_stack_slots: 12,
        ..Default::default()
    };
    let mut hot = Instance::with_limits(&bytes, limits).unwrap();
    hot.enable_hot_b3(1);
    let mut slow = Instance::with_limits(&bytes, limits).unwrap();
    slow.enable_hot_b3(100000);
    let run = hot.function_index("diamond").unwrap();
    let args = [Value::I32(66), Value::I32(1)];
    for i in [&mut hot, &mut slow] {
        assert_eq!(i.call("diamond", &args).unwrap(), [Value::I32(5)]);
    }
    for fuel in (1..=11).chain(188..=200) {
        let before = hot.b3_report();
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("diamond", &args), slow.call("diamond", &args));
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        let after = hot.b3_report();
        assert_eq!(
            after.diamond_entries - before.diamond_entries,
            (fuel / 3).min(66).div_ceil(64),
            "{fuel} {after:?}"
        );
        assert_eq!(
            after.graph_calls - before.graph_calls,
            (fuel / 3).min(66) * 2
        );
        for f in [0, 2, 3, run] {
            let a = hot.b3_profile(f).unwrap();
            let b = slow.b3_profile(f).unwrap();
            assert_eq!(
                (a.last_trap, a.backedges, a.entries),
                (b.last_trap, b.backedges, b.entries),
                "{f} {fuel}"
            );
        }
    }
    for occupied in [(1, 0), (0, 5)] {
        for fuel in 1..=4 {
            let a = hot.begin_bounded(run, &args, fuel, occupied).err();
            let b = slow.begin_bounded(run, &args, fuel, occupied).err();
            assert_eq!(a, b);
            assert_eq!(hot.fuel_left(), slow.fuel_left());
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn cold_diamond_releases_storage_and_never_replays_effects_on_cancel_or_reentry() {
    use super::builder::EXTERNREF;
    let mut m = Module::new();
    let sig = m.ty(&[I32], &[I32]);
    let callback = m.import_func("env", "cb", sig);
    m.import_global("env", "x", I32, true);
    m.import_global("env", "y", I32, true);
    m.import_memory_limits("env", "mem", 1, Some(2));
    let inc = m.func(
        sig,
        &[],
        Code::new()
            .global_get(0)
            .i32(1)
            .op(0x6a)
            .global_set(0)
            .global_get(1)
            .get(0)
            .op(0x6a)
            .global_set(1)
            .i32(0)
            .global_get(0)
            .mem(0x3b, 0, 1)
            .get(0),
    );
    let branch = m.func(
        sig,
        &[],
        Code::new()
            .get(0)
            .get(0)
            .i32(1)
            .op(0x47)
            .if_(
                &[I32],
                Code::new().get(0).call(inc),
                Some(Code::new().get(0).call(callback)),
            )
            .op(0x6a),
    );
    let run = m.export_func(
        "run",
        &[I32, EXTERNREF],
        &[EXTERNREF, I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(0)
                    .call(branch)
                    .set(2)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1)
            .get(2),
    );
    let x = Global::new(Value::I32(0), true);
    let y = Global::new(Value::I32(0), true);
    let mem = Memory::new(1, Some(2)).unwrap();
    let mut imports = Imports::new();
    imports.global("env", "x", &x);
    imports.global("env", "y", &y);
    imports.memory("env", "mem", &mem);
    imports.function(
        "env",
        "cb",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 17),
    );
    let mut hot = Instance::with_imports(&m.build(), imports).unwrap();
    hot.enable_hot_b3(1);
    let enter = |handle| {
        let Turn::Import(call) = hot
            .begin(run, &[Value::I32(12), Value::ExternRef(Some(handle))], 36)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(call.request.slot, 17);
        assert_eq!(call.request.args, [Value::I32(1)]);
        assert!(call.possible_handles().any(|n| n == handle));
        assert_eq!(hot.fuel_left(), 0);
        *call
    };
    drop(enter(11));
    assert_eq!(x.get(), Value::I32(11));
    let before = hot.b3_report();
    let outer = enter(22);
    let after = hot.b3_report();
    assert_eq!(
        after.diamond_exits - before.diamond_exits,
        1,
        "before={before:?} after={after:?}"
    );
    assert_eq!(after.graph_calls - before.graph_calls, 22);
    assert_eq!(after.diamond_entries - before.diamond_entries, 1);
    assert_eq!(x.get(), Value::I32(22));
    assert_eq!(y.get(), Value::I32(154));
    assert_eq!(mem.read(1, 2).unwrap(), [22, 0]);
    assert_eq!(mem.grow(1), Some(1));
    x.set(Value::I32(256)).unwrap();
    drop(enter(33));
    assert_eq!(x.get(), Value::I32(267));
    assert_eq!(mem.read(1, 2).unwrap(), [11, 1]);
    assert_eq!(y.get(), Value::I32(231));
    hot.invalidate_b3();
    let Turn::Returned(out) = hot.resume(outer, &[Value::I32(41)], 100).unwrap() else {
        panic!()
    };
    assert_eq!(out, [Value::ExternRef(Some(22)), Value::I32(42)]);
    assert_eq!(hot.fuel_left(), 0);
    assert_eq!(x.get(), Value::I32(267));
    assert_eq!(hot.b3_profile(run).unwrap().stale_resumes, 1);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn cold_diamond_grow_after_hot_stores_keeps_the_pending_call_budget() {
    let mut m = Module::new();
    m.memory(1, Some(3));
    m.export("m", 2, 0);
    let ty = m.ty(&[I32], &[I32]);
    let hot_arm = m.func(ty, &[], Code::new().i32(0).get(0).mem(0x3a, 0, 0).get(0));
    let grow = m.func(ty, &[], Code::new().i32(1).memory_grow());
    let wrapper = m.func(
        ty,
        &[],
        Code::new().get(0).i32(1).op(0x47).if_(
            &[I32],
            Code::new().get(0).call(hot_arm),
            Some(Code::new().get(0).call(grow)),
        ),
    );
    m.export_func(
        "run",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(0)
                    .call(wrapper)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    let mut slow = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    slow.enable_hot_b3(100000);
    for (n, fuel) in [(1, 3), (16, 48), (16, 46), (16, 47), (16, 48)] {
        let args = [Value::I32(n)];
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("run", &args), slow.call("run", &args));
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        assert_eq!(&*hot.memory("m").unwrap(), &*slow.memory("m").unwrap());
        for f in [hot_arm, grow, wrapper] {
            assert_eq!(
                hot.b3_profile(f).unwrap().last_trap,
                slow.b3_profile(f).unwrap().last_trap
            );
        }
    }
    assert!(hot.b3_report().diamond_exits >= 2);
    assert_eq!(hot.memory("m").unwrap()[0], 2);
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn forwarding_avoids_only_proven_copies_across_hot_calls() {
    let bytes = counted_cases();
    let args = [Value::I32(48), Value::I32(33)];
    let mut i = Instance::new(&bytes).unwrap();
    i.enable_hot_b3(1);
    let expected = i.call("chain", &args).unwrap();
    let old = i.b3_report();
    interp::WORK.set((0, 0));
    assert_eq!(i.call("chain", &args).unwrap(), expected);
    let r = i.b3_report();
    assert_eq!(r.forwarded_results - old.forwarded_results, 144);
    assert_eq!(r.register_results - old.register_results, 144);
    assert_eq!(r.copied_results - old.copied_results, 0);
    assert_eq!(r.native_entries - old.native_entries, 2);
    assert_eq!(interp::WORK.get(), (2, 1));
    let mut slow = Instance::new(&bytes).unwrap();
    interp::WORK.set((0, 0));
    assert_eq!(slow.call("chain", &args).unwrap(), expected);
    // Each iteration dispatches 7 instructions in the loop body, 6 in
    // chain and 3 in each of its four callees. The four arithmetic
    // immediates and the loop decrement each take one dispatch. The
    // original result-copy count (5 per iteration plus return) is intact.
    let iterations = 48;
    assert_eq!(
        interp::WORK.get(),
        ((7 + 6 + 4 * 3) * iterations + 2, 5 * iterations + 1)
    );
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn forwarding_keeps_swapped_results_live_until_their_last_read() {
    let mut m = Module::new();
    let pair = m.ty(&[I32, I32], &[I32, I32]);
    let sig = m.ty(&[I32, I32], &[I32]);
    // The second word lives below the next input instruction. It needs a
    // separate copy because the first input overwrites its SSA slot.
    let swap = m.func(pair, &[], Code::new().get(1).get(0));
    let div = m.func(sig, &[], Code::new().get(0).get(1).op(0x6d));
    let wrapper = m.func(sig, &[], Code::new().get(0).get(1).call(swap).call(div));
    m.export_func(
        "run",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .get(0)
                    .call(wrapper)
                    .set(2)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(2),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    let mut slow = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    slow.enable_hot_b3(100000);
    for (fuel, d) in [
        (192, 3),
        (192, 1),
        (1, 0),
        (2, 0),
        (3, 0),
        (4, 0),
        (9, 7),
        (191, 3),
        (192, 0),
        (192, 1),
    ] {
        let before = hot.b3_report();
        let args = [Value::I32(48), Value::I32(d)];
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("run", &args), slow.call("run", &args));
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        assert_eq!(
            hot.b3_profile(div).unwrap().last_trap,
            slow.b3_profile(div).unwrap().last_trap
        );
        if fuel == 192 && d <= 1 {
            let r = hot.b3_report();
            let count = if d == 1 { 48 } else { 1 };
            assert_eq!(r.forwarded_results - before.forwarded_results, count);
            assert_eq!(r.register_results - before.register_results, 0);
            assert_eq!(r.copied_results - before.copied_results, count);
        }
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn prepared_diamonds_wait_for_both_targets_at_embedding_heat() {
    let bytes = counted_cases();
    let module = wasm_module::parse(&bytes).unwrap();
    let prepared = Instance::prepare_vm(
        &bytes,
        Imports::new(),
        Limits::default(),
        Signatures::new(&module),
        Default::default(),
    )
    .unwrap();
    let mut hot = prepared.finish(&bytes, 144).unwrap();
    #[cfg(not(feature = "wasm-b3"))]
    hot.enable_hot_b3(8);
    let args = [Value::I32(48), Value::I32(33)];
    assert_eq!(hot.call("diamond", &args).unwrap(), [Value::I32(5)]);
    let before = hot.b3_report();
    assert!(before.diamond_entries > 0);
    hot.set_fuel(144);
    assert_eq!(hot.call("diamond", &args).unwrap(), [Value::I32(5)]);
    let r = hot.b3_report();
    assert_eq!(hot.fuel_left(), 0);
    assert_eq!(r.diamond_entries - before.diamond_entries, 1);
    assert_eq!(r.diamond_exits - before.diamond_exits, 0);
    assert_eq!(r.graph_calls - before.graph_calls, 96);
    assert_eq!(r.native_entries - before.native_entries, 2);
    for target in [0, 2] {
        assert_eq!(hot.b3_profile(target).unwrap().entries, 48);
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn register_returns_survive_local_initialization_and_fall_back_for_earlier_values() {
    let mut m = Module::new();
    let f = m.ty(&[F64], &[F64]);
    let add = m.func(f, &[], Code::new().get(0).f64(1.25).op(0xa0));
    let zero = m.func(f, &[(1, F64)], Code::new().get(0).get(1).op(0xa0));
    // The zero local is the final SSA node, so the returned parameter
    // must come from its earlier scratch slot.
    let keep = m.func(f, &[(1, F64)], Code::new().get(0));
    let wrapper = m.func(
        f,
        &[],
        Code::new().get(0).call(add).call(zero).call(keep).call(add),
    );
    m.export_func(
        "run",
        &[I32, F64],
        &[F64],
        &[],
        Code::new()
            .loop_(
                &[0x40],
                Code::new()
                    .get(1)
                    .call(wrapper)
                    .set(1)
                    .get(0)
                    .i32(1)
                    .op(0x6b)
                    .tee(0)
                    .br_if(0),
            )
            .get(1),
    );
    let bytes = m.build();
    let mut hot = Instance::new(&bytes).unwrap();
    let mut slow = Instance::new(&bytes).unwrap();
    hot.enable_hot_b3(1);
    let args = [Value::I32(48), Value::F64(-7.5)];
    for fuel in [288, 5, 6, 287, 288] {
        let before = hot.b3_report();
        hot.set_fuel(fuel);
        slow.set_fuel(fuel);
        assert_eq!(hot.call("run", &args), slow.call("run", &args));
        assert_eq!(hot.fuel_left(), slow.fuel_left());
        if before.graph_entries != 0 {
            let r = hot.b3_report();
            assert_eq!(
                r.forwarded_results - before.forwarded_results,
                3 * (fuel / 6)
            );
            assert_eq!(r.register_results - before.register_results, 2 * (fuel / 6));
            assert_eq!(r.copied_results - before.copied_results, 0);
        }
    }
    assert!(hot.b3_report().graph_entries > 0);
}

#[test]
fn arithmetic_immediates_match_unfused_operations_including_traps() {
    for op in 0x6a..=0x78 {
        for rhs in [0, -1, 1, 33, i32::MIN] {
            let mut m = Module::new();
            m.export_func(
                "constant",
                &[I32],
                &[I32],
                &[],
                Code::new().get(0).i32(rhs).op(op),
            );
            m.export_func(
                "variable",
                &[I32, I32],
                &[I32],
                &[],
                Code::new().get(0).get(1).op(op),
            );
            let bytes = m.build();
            let mut instance = Instance::new(&bytes).unwrap();
            for lhs in [i32::MIN, -1, 0, 1, i32::MAX] {
                let lhs = Value::I32(lhs);
                let actual = instance.call("constant", &[lhs]);
                let expected = instance.call("variable", &[lhs, Value::I32(rhs)]);
                assert_eq!(actual, expected, "opcode {op:#x}, {lhs:?}, {rhs}");
            }
        }
    }
}
