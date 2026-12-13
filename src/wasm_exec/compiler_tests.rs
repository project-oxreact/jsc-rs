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
        &[(17, I32)],
        Code::new().i32(6).tee(16),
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
    assert_eq!(i.b3_report().native_entries, 6);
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
    assert_eq!(report.native_entries, 11);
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
            // Keep an unsupported reachable arm after the store. The
            // untaken null assertion still disqualifies the entire body.
            .i32(0)
            .if_(&[0x40], Code::new().ref_null().op(0xd4).op(0x1a), None)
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
            assert_eq!(report.native_entries + report.ir_entries, 5);
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            assert_eq!(report.native_entries, 5);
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
        &[(17, I32)],
        Code::new().i32(4).tee(16),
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
