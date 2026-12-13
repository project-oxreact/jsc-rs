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
