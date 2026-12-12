// SPDX-License-Identifier: BSD-3-Clause
//! Hand-written programs, each with the calls to make on it.
//!
//! The unit tests check the results of the interesting ones against values
//! computed by hand; the differential test runs every one of them on this
//! executor and on the native engine and compares everything observable.

use super::Value;
use super::builder::{Code, F32, F64, I32, I64, Module, VOID, op, type_block};

/// A call to make: an export and its arguments.
#[derive(Clone, Debug)]
pub(super) struct Call {
    pub name: &'static str,
    pub args: Vec<Value>,
}

/// A module and the calls to make on one instance of it, in order.
pub(super) struct Program {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub calls: Vec<Call>,
}

fn call(name: &'static str, args: &[Value]) -> Call {
    Call {
        name,
        args: args.to_vec(),
    }
}

fn i(value: i32) -> Value {
    Value::I32(value)
}

fn calls_i32(name: &'static str, inputs: &[i32]) -> Vec<Call> {
    inputs.iter().map(|&v| call(name, &[i(v)])).collect()
}

pub(super) fn factorial() -> Program {
    let mut m = Module::new();
    let me = m.next_index();
    m.export_func(
        "fac",
        &[I64],
        &[I64],
        &[],
        Code::new().get(0).op(op::I64_EQZ).if_(
            &[I64],
            Code::new().i64(1),
            Some(
                Code::new()
                    .get(0)
                    .get(0)
                    .i64(1)
                    .op(op::I64_SUB)
                    .call(me)
                    .op(op::I64_MUL),
            ),
        ),
    );
    let calls = [0i64, 1, 10, 20, 25]
        .iter()
        .map(|&n| call("fac", &[Value::I64(n)]))
        .collect();
    Program {
        name: "factorial",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn loops() -> Program {
    let mut m = Module::new();
    // sum(n) = n + (n - 1) + ... + 1
    m.export_func(
        "sum",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(0)
                        .op(op::I32_EQZ)
                        .br_if(1)
                        .get(1)
                        .get(0)
                        .op(op::I32_ADD)
                        .set(1)
                        .get(0)
                        .i32(1)
                        .op(op::I32_SUB)
                        .set(0)
                        .br(0),
                ),
            )
            .get(1),
    );
    // fib(n), iteratively, with locals a = 1, b = 2 and a temporary at 3.
    m.export_func(
        "fib",
        &[I32],
        &[I32],
        &[(3, I32)],
        Code::new()
            .i32(1)
            .set(2)
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(0)
                        .op(op::I32_EQZ)
                        .br_if(1)
                        .get(1)
                        .get(2)
                        .op(op::I32_ADD)
                        .set(3)
                        .get(2)
                        .set(1)
                        .get(3)
                        .set(2)
                        .get(0)
                        .i32(1)
                        .op(op::I32_SUB)
                        .set(0)
                        .br(0),
                ),
            )
            .get(1),
    );
    m.export_func(
        "gcd",
        &[I32, I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(1)
                        .op(op::I32_EQZ)
                        .br_if(1)
                        .get(0)
                        .get(1)
                        .op(op::I32_REM_U)
                        .set(2)
                        .get(1)
                        .set(0)
                        .get(2)
                        .set(1)
                        .br(0),
                ),
            )
            .get(0),
    );
    // nested(n, m) counts the iterations of two nested loops: n * m.
    // Locals: 2 = i, 3 = j, 4 = count.
    m.export_func(
        "nested",
        &[I32, I32],
        &[I32],
        &[(3, I32)],
        Code::new()
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(2)
                        .get(0)
                        .op(op::I32_EQ)
                        .br_if(1)
                        .i32(0)
                        .set(3)
                        .block(
                            VOID,
                            Code::new().loop_(
                                VOID,
                                Code::new()
                                    .get(3)
                                    .get(1)
                                    .op(op::I32_EQ)
                                    .br_if(1)
                                    .get(4)
                                    .i32(1)
                                    .op(op::I32_ADD)
                                    .set(4)
                                    .get(3)
                                    .i32(1)
                                    .op(op::I32_ADD)
                                    .set(3)
                                    .br(0),
                            ),
                        )
                        .get(2)
                        .i32(1)
                        .op(op::I32_ADD)
                        .set(2)
                        .br(0),
                ),
            )
            .get(4),
    );
    let mut calls = calls_i32("sum", &[0, 1, 10, 100]);
    calls.extend(calls_i32("fib", &[0, 1, 2, 10, 46, 47]));
    calls.extend([
        call("gcd", &[i(48), i(18)]),
        call("gcd", &[i(17), i(5)]),
        call("gcd", &[i(0), i(5)]),
        call("gcd", &[i(7), i(0)]),
        call("nested", &[i(3), i(4)]),
        call("nested", &[i(0), i(4)]),
        call("nested", &[i(5), i(0)]),
    ]);
    Program {
        name: "loops",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn switch_and_select() -> Program {
    let mut m = Module::new();
    // br_table: 0 -> 100, 1 -> 200, anything else -> 300.
    m.export_func(
        "switch",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .block(
                VOID,
                Code::new()
                    .block(
                        VOID,
                        Code::new()
                            .block(VOID, Code::new().get(0).br_table(&[0, 1], 2))
                            .i32(100)
                            .op(op::RETURN),
                    )
                    .i32(200)
                    .op(op::RETURN),
            )
            .i32(300),
    );
    m.export_func(
        "select",
        &[I32, I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).get(2).op(op::SELECT),
    );
    m.export_func(
        "drop",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(5).op(op::DROP).get(0),
    );
    let mut calls = calls_i32("switch", &[0, 1, 2, 3, -1, 100]);
    calls.extend([
        call("select", &[i(10), i(20), i(1)]),
        call("select", &[i(10), i(20), i(0)]),
        call("select", &[i(10), i(20), i(-7)]),
        call("drop", &[i(9)]),
    ]);
    Program {
        name: "switch_and_select",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn multi_value() -> Program {
    let mut m = Module::new();
    m.export_func(
        "swap",
        &[I32, I32],
        &[I32, I32],
        &[],
        Code::new().get(1).get(0),
    );
    let two_to_one = m.ty(&[I32, I32], &[I32]);
    m.export_func(
        "sub_in_block",
        &[I32, I32],
        &[I32],
        &[],
        Code::new()
            .get(0)
            .get(1)
            .block(&type_block(two_to_one), Code::new().op(op::I32_SUB)),
    );
    // A loop with parameters (acc, n): acc += n while n - 1 != 0.
    m.export_func(
        "triangle",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new().i32(0).get(0).loop_(
            &type_block(two_to_one),
            Code::new()
                .tee(1)
                .op(op::I32_ADD)
                .get(1)
                .i32(1)
                .op(op::I32_SUB)
                .tee(1)
                .get(1)
                .br_if(0)
                .op(op::DROP),
        ),
    );
    // Results of a block are carried out with junk below them.
    m.export_func(
        "carry",
        &[],
        &[I32],
        &[],
        Code::new().block(&[I32], Code::new().i32(7).i32(8).i32(9).br(0)),
    );
    m.export_func(
        "carry_over",
        &[],
        &[I32],
        &[],
        Code::new()
            .i32(1)
            .block(&[I32], Code::new().i32(2).i32(3).i32(4).br(0))
            .op(op::I32_ADD),
    );
    m.export_func(
        "carry_if",
        &[I32],
        &[I32],
        &[],
        Code::new().block(
            &[I32],
            Code::new()
                .i32(10)
                .i32(20)
                .get(0)
                .br_if(0)
                .op(op::DROP)
                .op(op::DROP)
                .i32(99),
        ),
    );
    m.export_func(
        "early_return",
        &[],
        &[I32],
        &[],
        Code::new()
            .i32(1)
            .i32(2)
            .block(VOID, Code::new().i32(3).i32(4).op(op::RETURN))
            .op(op::DROP)
            .op(op::DROP)
            .i32(9),
    );
    // An `if` with a parameter, with and without `else`.
    let one_to_one = m.ty(&[I32], &[I32]);
    m.export_func(
        "if_param",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).get(0).if_(
            &type_block(one_to_one),
            Code::new().i32(1).op(op::I32_ADD),
            Some(Code::new().i32(2).op(op::I32_MUL)),
        ),
    );
    m.export_func(
        "if_no_else",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).if_(
            &type_block(one_to_one),
            Code::new().i32(1).op(op::I32_ADD),
            None,
        ),
    );
    let mut calls = vec![
        call("swap", &[i(1), i(2)]),
        call("sub_in_block", &[i(10), i(3)]),
        call("carry", &[]),
        call("carry_over", &[]),
        call("carry_if", &[i(0)]),
        call("carry_if", &[i(1)]),
        call("early_return", &[]),
    ];
    calls.extend(calls_i32("triangle", &[1, 4, 100]));
    calls.extend(calls_i32("if_param", &[0, 5, -3]));
    calls.extend([
        call("if_no_else", &[i(5), i(0)]),
        call("if_no_else", &[i(5), i(1)]),
    ]);
    Program {
        name: "multi_value",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn unreachable_code() -> Program {
    let mut m = Module::new();
    // Dead code is not typed: these additions have nothing to add.
    m.export_func(
        "dead_add",
        &[],
        &[I32],
        &[],
        Code::new().block(
            &[I32],
            Code::new()
                .i32(1)
                .br(0)
                .op(op::I32_ADD)
                .op(op::I32_ADD)
                .i32(5),
        ),
    );
    m.export_func(
        "dead_if",
        &[],
        &[I32],
        &[],
        Code::new().block(
            &[I32],
            Code::new()
                .i32(1)
                .br(0)
                .i32(2)
                .if_(
                    &[I32],
                    Code::new().op(op::NOP),
                    Some(Code::new().op(op::NOP)),
                )
                .op(op::DROP),
        ),
    );
    m.export_func(
        "dead_after_return",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .get(0)
            .op(op::RETURN)
            .op(op::I32_ADD)
            .block(VOID, Code::new().op(op::UNREACHABLE).br(1)),
    );
    // An `if` whose then-arm ends dead and whose else-arm is live.
    m.export_func(
        "dead_then",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).if_(
            &[I32],
            Code::new().i32(11).op(op::RETURN),
            Some(Code::new().i32(22)),
        ),
    );
    m.export_func("trap", &[], &[I32], &[], Code::new().op(op::UNREACHABLE));
    let calls = vec![
        call("dead_add", &[]),
        call("dead_if", &[]),
        call("dead_after_return", &[i(3)]),
        call("dead_then", &[i(0)]),
        call("dead_then", &[i(1)]),
        call("trap", &[]),
        call("dead_add", &[]),
    ];
    Program {
        name: "unreachable_code",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn call_indirect() -> Program {
    let mut m = Module::new();
    let unary = m.ty(&[I32], &[I32]);
    let nullary = m.ty(&[], &[I32]);
    let f0 = m.func(unary, &[], Code::new().get(0).i32(1).op(op::I32_ADD));
    let f1 = m.func(unary, &[], Code::new().get(0).i32(2).op(op::I32_MUL));
    let f2 = m.func(unary, &[], Code::new().i32(0).get(0).op(op::I32_SUB));
    let f3 = m.func(nullary, &[], Code::new().i32(77));
    m.table(5, Some(8));
    m.elements(0, 0, &[f0, f1, f2, f3]);
    m.export_func(
        "dispatch",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).get(0).call_indirect(unary, 0),
    );
    let calls = [
        (0, 10),
        (1, 10),
        (2, 10),
        (3, 10),
        (4, 10),
        (5, 10),
        (-1, 10),
    ]
    .iter()
    .map(|&(index, value)| call("dispatch", &[i(index), i(value)]))
    .collect();
    Program {
        name: "call_indirect",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn globals() -> Program {
    let mut m = Module::new();
    let counter = m.global(I32, true, Code::new().i32(5));
    let big = m.global(I64, false, Code::new().i64(1 << 40));
    let ratio = m.global(F64, true, Code::new().f64(1.5));
    let quarter = m.global(F32, true, Code::new().f32(0.25));
    m.export("counter", 3, counter);
    m.export("big", 3, big);
    m.export("ratio", 3, ratio);
    m.export("quarter", 3, quarter);
    m.export_func(
        "inc",
        &[],
        &[I32],
        &[],
        Code::new()
            .global_get(counter)
            .i32(1)
            .op(op::I32_ADD)
            .global_set(counter)
            .global_get(counter),
    );
    m.export_func(
        "scale",
        &[F64],
        &[F64],
        &[],
        Code::new()
            .global_get(ratio)
            .get(0)
            .op(op::F64_MUL)
            .global_set(ratio)
            .global_get(ratio),
    );
    m.export_func(
        "set_quarter",
        &[F32],
        &[F32],
        &[],
        Code::new().get(0).global_set(quarter).global_get(quarter),
    );
    m.export_func("read_big", &[], &[I64], &[], Code::new().global_get(big));
    let calls = vec![
        call("inc", &[]),
        call("inc", &[]),
        call("inc", &[]),
        call("scale", &[Value::F64(2.0)]),
        call("scale", &[Value::F64(2.0)]),
        call("set_quarter", &[Value::F32(-0.5)]),
        call("read_big", &[]),
    ];
    Program {
        name: "globals",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn memory_access() -> Program {
    let mut m = Module::new();
    m.memory(1, Some(3));
    m.export("mem", 2, 0);
    m.data(16, b"hello");
    m.data(100, &[0xff, 0x80, 1, 2, 3, 4, 5, 6]);
    let loads: [(&'static str, u8, u8); 14] = [
        ("load8u", op::I32_LOAD8_U, I32),
        ("load8s", op::I32_LOAD8_S, I32),
        ("load16u", op::I32_LOAD16_U, I32),
        ("load16s", op::I32_LOAD16_S, I32),
        ("load32", op::I32_LOAD, I32),
        ("load64", op::I64_LOAD, I64),
        ("i64load8s", op::I64_LOAD8_S, I64),
        ("i64load16u", op::I64_LOAD16_U, I64),
        ("i64load32s", op::I64_LOAD32_S, I64),
        ("i64load32u", op::I64_LOAD32_U, I64),
        ("loadf32", op::F32_LOAD, F32),
        ("loadf64", op::F64_LOAD, F64),
        ("load32_off", op::I32_LOAD, I32),
        ("load8u_off", op::I32_LOAD8_U, I32),
    ];
    for (name, opcode, result) in loads {
        let offset = match name {
            "load32_off" => 4,
            "load8u_off" => 65535,
            _ => 0,
        };
        m.export_func(
            name,
            &[I32],
            &[result],
            &[],
            Code::new().get(0).mem(opcode, 0, offset),
        );
    }
    m.export_func(
        "store32",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I32_STORE, 2, 0),
    );
    m.export_func(
        "store16",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I32_STORE16, 1, 0),
    );
    m.export_func(
        "store8",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I32_STORE8, 0, 0),
    );
    m.export_func(
        "store64",
        &[I32, I64],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I64_STORE, 3, 0),
    );
    m.export_func(
        "store64_32",
        &[I32, I64],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I64_STORE32, 2, 0),
    );
    m.export_func(
        "storef64",
        &[I32, F64],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::F64_STORE, 3, 0),
    );
    m.export_func("size", &[], &[I32], &[], Code::new().memory_size());
    m.export_func(
        "grow",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).memory_grow(),
    );
    let mut calls = Vec::new();
    for name in ["load8u", "load8s", "load16u", "load32", "load64"] {
        calls.push(call(name, &[i(16)]));
    }
    for address in [100, 101, 102] {
        for name in [
            "load8s",
            "load16s",
            "load32",
            "i64load8s",
            "i64load16u",
            "i64load32s",
            "i64load32u",
        ] {
            calls.push(call(name, &[i(address)]));
        }
    }
    calls.extend([
        call("store32", &[i(0), i(-1)]),
        call("load8u", &[i(0)]),
        call("load8s", &[i(3)]),
        call("store16", &[i(1), i(0x1234_5678)]),
        call("load32", &[i(0)]),
        call("store8", &[i(2), i(0x1ff)]),
        call("load32", &[i(0)]),
        call("store64", &[i(8), Value::I64(0x0102_0304_0506_0708)]),
        call("load64", &[i(8)]),
        call("load32", &[i(12)]),
        call("store64_32", &[i(40), Value::I64(-2)]),
        call("load64", &[i(40)]),
        call("storef64", &[i(48), Value::F64(-0.0)]),
        call("loadf64", &[i(48)]),
        call("loadf32", &[i(52)]),
        call("load32", &[i(65532)]),
        call("load32", &[i(65533)]),
        call("load8u", &[i(65535)]),
        call("load8u", &[i(65536)]),
        call("load8u", &[i(-1)]),
        call("load32_off", &[i(65528)]),
        call("load32_off", &[i(65529)]),
        call("load8u_off", &[i(0)]),
        call("load8u_off", &[i(1)]),
        call("store32", &[i(65533), i(1)]),
        call("store32", &[i(65532), i(0x0a0b0c0d)]),
        call("load32", &[i(65532)]),
        call("size", &[]),
        call("grow", &[i(1)]),
        call("size", &[]),
        call("load32", &[i(65536)]),
        call("grow", &[i(5)]),
        call("grow", &[i(1)]),
        call("grow", &[i(1)]),
        call("grow", &[i(0)]),
        call("size", &[]),
        call("store8", &[i(196607), i(7)]),
        call("store8", &[i(196608), i(7)]),
    ]);
    Program {
        name: "memory_access",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn bulk_memory() -> Program {
    let mut m = Module::new();
    m.memory(1, None);
    m.export("mem", 2, 0);
    m.data(1000, &[1, 2, 3]);
    m.passive(&[10, 20, 30, 40, 50]);
    let three = [I32, I32, I32];
    m.export_func(
        "fill",
        &three,
        &[],
        &[],
        Code::new().get(0).get(1).get(2).memory_fill(),
    );
    m.export_func(
        "copy",
        &three,
        &[],
        &[],
        Code::new().get(0).get(1).get(2).memory_copy(),
    );
    m.export_func(
        "init",
        &three,
        &[],
        &[],
        Code::new().get(0).get(1).get(2).memory_init(1),
    );
    m.export_func(
        "init_active",
        &three,
        &[],
        &[],
        Code::new().get(0).get(1).get(2).memory_init(0),
    );
    m.export_func("drop", &[], &[], &[], Code::new().data_drop(1));
    m.export_func(
        "load8",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).mem(op::I32_LOAD8_U, 0, 0),
    );
    let mut calls = vec![call("fill", &[i(100), i(0x1ff), i(4)])];
    for address in 99..=104 {
        calls.push(call("load8", &[i(address)]));
    }
    calls.extend([
        call("copy", &[i(102), i(100), i(4)]),
        call("load8", &[i(100)]),
        call("load8", &[i(105)]),
        call("load8", &[i(106)]),
        call("copy", &[i(100), i(102), i(4)]),
        call("init", &[i(200), i(1), i(3)]),
        call("load8", &[i(200)]),
        call("load8", &[i(202)]),
        call("init", &[i(200), i(3), i(3)]),
        call("init", &[i(65535), i(0), i(1)]),
        call("init", &[i(65535), i(0), i(2)]),
        call("init", &[i(65536), i(0), i(0)]),
        call("init", &[i(65537), i(0), i(0)]),
        call("init", &[i(0), i(5), i(0)]),
        call("init", &[i(0), i(6), i(0)]),
        call("init_active", &[i(0), i(0), i(1)]),
        call("init_active", &[i(0), i(0), i(0)]),
        call("fill", &[i(65536), i(1), i(0)]),
        call("fill", &[i(65536), i(1), i(1)]),
        call("fill", &[i(65535), i(1), i(1)]),
        call("copy", &[i(0), i(65536), i(0)]),
        call("copy", &[i(0), i(65535), i(2)]),
        call("copy", &[i(65535), i(0), i(2)]),
        call("drop", &[]),
        call("init", &[i(0), i(0), i(1)]),
        call("init", &[i(0), i(0), i(0)]),
        call("load8", &[i(1000)]),
        call("load8", &[i(1002)]),
    ]);
    Program {
        name: "bulk_memory",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn arithmetic_traps() -> Program {
    let mut m = Module::new();
    let binary = [
        ("i32_div_s", op::I32_DIV_S),
        ("i32_div_u", op::I32_DIV_U),
        ("i32_rem_s", op::I32_REM_S),
        ("i32_rem_u", op::I32_REM_U),
    ];
    for (name, opcode) in binary {
        m.export_func(
            name,
            &[I32, I32],
            &[I32],
            &[],
            Code::new().get(0).get(1).op(opcode),
        );
    }
    let binary64 = [
        ("i64_div_s", op::I64_DIV_S),
        ("i64_div_u", op::I64_DIV_U),
        ("i64_rem_s", op::I64_REM_S),
        ("i64_rem_u", op::I64_REM_U),
    ];
    for (name, opcode) in binary64 {
        m.export_func(
            name,
            &[I64, I64],
            &[I64],
            &[],
            Code::new().get(0).get(1).op(opcode),
        );
    }
    m.export_func(
        "trunc_f32_s",
        &[F32],
        &[I32],
        &[],
        Code::new().get(0).op(0xa8),
    );
    m.export_func(
        "trunc_f64_u",
        &[F64],
        &[I64],
        &[],
        Code::new().get(0).op(0xb1),
    );
    m.export_func(
        "sat_f64_s",
        &[F64],
        &[I32],
        &[],
        Code::new().get(0).trunc_sat(2),
    );
    let mut calls = Vec::new();
    for (name, _) in binary {
        for (a, b) in [
            (7, 2),
            (-7, 2),
            (7, -2),
            (1, 0),
            (i32::MIN, -1),
            (i32::MIN, 1),
        ] {
            calls.push(call(name, &[i(a), i(b)]));
        }
    }
    for (name, _) in binary64 {
        for (a, b) in [(7i64, 2i64), (-7, 2), (1, 0), (i64::MIN, -1), (i64::MIN, 1)] {
            calls.push(call(name, &[Value::I64(a), Value::I64(b)]));
        }
    }
    for x in [
        0.0f32,
        -0.9,
        2147483520.0,
        2147483648.0,
        -2147483648.0,
        f32::NAN,
        f32::INFINITY,
    ] {
        calls.push(call("trunc_f32_s", &[Value::F32(x)]));
    }
    for x in [
        -0.99f64,
        -1.0,
        18446744073709549568.0,
        18446744073709551616.0,
        f64::NAN,
    ] {
        calls.push(call("trunc_f64_u", &[Value::F64(x)]));
    }
    for x in [1e20f64, -1e20, f64::NAN, 3.99, -3.99] {
        calls.push(call("sat_f64_s", &[Value::F64(x)]));
    }
    Program {
        name: "arithmetic_traps",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn start_function() -> Program {
    let mut m = Module::new();
    m.memory(1, None);
    let flag = m.global(I32, true, Code::new().i32(0));
    m.export("flag", 3, flag);
    m.export("mem", 2, 0);
    let ty = m.ty(&[], &[]);
    let init = m.func(
        ty,
        &[],
        Code::new()
            .i32(42)
            .global_set(flag)
            .i32(8)
            .i32(0x1234)
            .mem(op::I32_STORE, 2, 0),
    );
    m.start(init);
    m.export_func("get", &[], &[I32], &[], Code::new().global_get(flag));
    m.export_func(
        "peek",
        &[],
        &[I32],
        &[],
        Code::new().i32(8).mem(op::I32_LOAD, 2, 0),
    );
    Program {
        name: "start_function",
        bytes: m.build(),
        calls: vec![call("get", &[]), call("peek", &[])],
    }
}

pub(super) fn recursion() -> Program {
    let mut m = Module::new();
    let depth = m.next_index();
    m.export_func(
        "depth",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).op(op::I32_EQZ).if_(
            &[I32],
            Code::new().i32(0),
            Some(
                Code::new()
                    .i32(1)
                    .get(0)
                    .i32(1)
                    .op(op::I32_SUB)
                    .call(depth)
                    .op(op::I32_ADD),
            ),
        ),
    );
    let even = m.next_index();
    let odd = even + 1;
    m.export_func(
        "is_even",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).op(op::I32_EQZ).if_(
            &[I32],
            Code::new().i32(1),
            Some(Code::new().get(0).i32(1).op(op::I32_SUB).call(odd)),
        ),
    );
    m.export_func(
        "is_odd",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).op(op::I32_EQZ).if_(
            &[I32],
            Code::new().i32(0),
            Some(Code::new().get(0).i32(1).op(op::I32_SUB).call(even)),
        ),
    );
    let forever = m.next_index();
    m.export_func("forever", &[], &[I32], &[], Code::new().call(forever));
    let mut calls = calls_i32("depth", &[0, 1, 100, 1000]);
    calls.extend(calls_i32("is_even", &[0, 7, 10, 501]));
    calls.extend(calls_i32("is_odd", &[0, 7, 10, 501]));
    calls.push(call("forever", &[]));
    calls.push(call("depth", &[i(10)]));
    Program {
        name: "recursion",
        bytes: m.build(),
        calls,
    }
}

pub(super) fn locals_and_floats() -> Program {
    let mut m = Module::new();
    // Locals start at zero: a (i64), b (f32), c (f64), d (i32).
    m.export_func(
        "zeroed",
        &[I32],
        &[F64],
        &[(1, I64), (1, F32), (1, F64), (1, I32)],
        Code::new()
            .get(1)
            .op(op::F64_CONVERT_I64_S)
            .get(2)
            .op(op::F64_PROMOTE_F32)
            .op(op::F64_ADD)
            .get(3)
            .op(op::F64_ADD)
            .get(0)
            .set(4)
            .get(4)
            .op(op::F64_CONVERT_I32_S)
            .op(op::F64_ADD),
    );
    m.export_func(
        "hypot",
        &[F64, F64],
        &[F64],
        &[],
        Code::new()
            .get(0)
            .get(0)
            .op(op::F64_MUL)
            .get(1)
            .get(1)
            .op(op::F64_MUL)
            .op(op::F64_ADD)
            .op(op::F64_SQRT),
    );
    m.export_func(
        "tee",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new()
            .get(0)
            .tee(1)
            .get(1)
            .op(op::I32_ADD)
            .get(1)
            .op(op::I32_MUL),
    );
    let calls = vec![
        call("zeroed", &[i(5)]),
        call("zeroed", &[i(-1)]),
        call("hypot", &[Value::F64(3.0), Value::F64(4.0)]),
        call("hypot", &[Value::F64(f64::INFINITY), Value::F64(f64::NAN)]),
        call("hypot", &[Value::F64(1e200), Value::F64(1e200)]),
        call("tee", &[i(7)]),
    ];
    Program {
        name: "locals_and_floats",
        bytes: m.build(),
        calls,
    }
}

/// Every program.
pub(super) fn all() -> Vec<Program> {
    vec![
        factorial(),
        loops(),
        switch_and_select(),
        multi_value(),
        unreachable_code(),
        call_indirect(),
        globals(),
        memory_access(),
        bulk_memory(),
        arithmetic_traps(),
        start_function(),
        recursion(),
        locals_and_floats(),
    ]
}
