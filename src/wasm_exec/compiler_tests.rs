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
