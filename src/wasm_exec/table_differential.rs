// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests of `funcref` values, tables and the table instructions
//! against the native `jsc` shell.
//!
//! These use the harness of [`differential`](super::differential): the same
//! script, the same observations (which include every exported table, as its
//! length and the function index of each entry) and the same rule that they
//! are `#[ignore]`d and fail, never skip, without `NATIVE_JSC`.
//!
//! A function reference is observed through the engine as the exported
//! function object, whose `name` is its function index. A reference is only
//! passed in as an argument when the module exports that function.
//!
//! Tables stay far below [`Limits::max_table_entries`], which the engine
//! does not have.

use super::builder::{Code, I32, Module};
use super::differential::{Case, Random, compare};
use super::table_tests::{
    add_constants, bulk_module, dispatch_module, globals_module, grow_module, init_module,
    values_module,
};
use super::*;

fn func(index: u32) -> Value {
    Value::FuncRef(Some(index))
}

const NULL: Value = Value::FuncRef(None);

fn case(name: impl Into<String>, bytes: Vec<u8>, calls: Vec<(&str, Vec<Value>)>) -> Case {
    Case {
        name: name.into(),
        bytes,
        calls: calls
            .into_iter()
            .map(|(name, args)| (name.to_string(), args))
            .collect(),
    }
}

fn ints(values: &[i32]) -> Vec<Value> {
    values.iter().map(|&v| Value::I32(v)).collect()
}

/// Indices and counts that sit on and around the bounds of the small tables.
const EDGES: [i32; 8] = [0, 1, 2, 3, 5, 6, 7, -1];

#[test]
#[ignore = "needs NATIVE_JSC"]
fn reference_values_match_the_native_engine() {
    let cases = vec![
        case(
            "values",
            values_module(),
            vec![
                ("ref1", vec![]),
                ("null", vec![]),
                ("is_null", vec![NULL]),
                ("is_null", vec![func(0)]),
                ("id", vec![func(2)]),
                ("id", vec![NULL]),
                ("local", vec![]),
                ("pick", ints(&[1])),
                ("pick", ints(&[0])),
                ("block", ints(&[1])),
                ("block", ints(&[0])),
                ("typed_block", vec![func(1)]),
                ("typed_block", vec![NULL]),
            ],
        ),
        case(
            "globals",
            globals_module(),
            vec![
                ("get_fixed", vec![]),
                ("get", vec![]),
                ("set", vec![func(2)]),
                ("get", vec![]),
                ("set", vec![NULL]),
                ("get", vec![]),
                ("set", vec![func(1)]),
            ],
        ),
    ];
    let calls = compare("reference values", &cases);
    assert!(calls >= 20);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn table_get_set_and_call_indirect_match_the_native_engine() {
    let bytes = dispatch_module();
    let mut cases = Vec::new();
    cases.push(case(
        "dispatch walk",
        bytes.clone(),
        vec![
            ("fetch", ints(&[1])),
            ("install0", ints(&[1])),
            ("fetch", ints(&[1])),
            ("dispatch", ints(&[1, 5])),
            ("install1", ints(&[1])),
            ("dispatch", ints(&[1, 5])),
            ("clear", ints(&[1])),
            ("dispatch", ints(&[1, 5])),
            ("install0", ints(&[3])),
            ("install1", ints(&[0])),
            ("dispatch", ints(&[3, 9])),
            ("dispatch", ints(&[0, 9])),
            ("dispatch", ints(&[4, 9])),
            ("dispatch", ints(&[-1, 9])),
        ],
    ));
    for index in [0, 3, 4, 5, 100, -1, i32::MIN, i32::MAX] {
        for name in ["fetch", "install0", "install1", "clear"] {
            cases.push(case(
                format!("{name} {index}"),
                bytes.clone(),
                vec![(name, ints(&[index])), ("fetch", ints(&[index]))],
            ));
        }
        cases.push(case(
            format!("dispatch {index}"),
            bytes.clone(),
            vec![("dispatch", ints(&[index, 4]))],
        ));
    }
    let calls = compare("table get/set", &cases);
    assert!(calls >= 70);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn table_size_and_grow_match_the_native_engine() {
    let mut cases = Vec::new();
    for (initial, maximum) in [(2, Some(6)), (0, Some(0)), (3, Some(3)), (1, None)] {
        cases.push(case(
            format!("grow {initial} {maximum:?} walk"),
            grow_module(initial, maximum),
            vec![
                ("size", vec![]),
                ("grow", ints(&[2])),
                ("size", vec![]),
                ("grow", ints(&[0])),
                ("grow_null", ints(&[2])),
                ("grow", ints(&[1])),
                ("grow", ints(&[100])),
                ("grow", ints(&[-1])),
                ("grow", ints(&[i32::MIN])),
                ("grow", ints(&[i32::MAX])),
                ("size", vec![]),
            ],
        ));
        for delta in EDGES {
            cases.push(case(
                format!("grow {initial} {maximum:?} by {delta}"),
                grow_module(initial, maximum),
                vec![("grow", ints(&[delta])), ("size", vec![])],
            ));
        }
    }
    let calls = compare("table grow", &cases);
    assert!(calls >= 80);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn table_fill_and_copy_match_the_native_engine() {
    let bytes = bulk_module();
    let mut cases = Vec::new();
    for a in EDGES {
        for b in EDGES {
            cases.push(case(
                format!("fill {a} {b}"),
                bytes.clone(),
                vec![("fill", ints(&[a, b]))],
            ));
            cases.push(case(
                format!("wipe {a} {b}"),
                bytes.clone(),
                vec![("fill", ints(&[0, 2])), ("wipe", ints(&[a, b]))],
            ));
        }
    }
    for a in EDGES {
        for b in EDGES {
            for c in EDGES {
                for name in ["copy", "copy_in", "copy_out"] {
                    cases.push(case(
                        format!("{name} {a} {b} {c}"),
                        bytes.clone(),
                        vec![(name, ints(&[a, b, c]))],
                    ));
                }
            }
        }
    }
    let calls = compare("table fill and copy", &cases);
    assert!(calls >= 1500);
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn table_init_and_elem_drop_match_the_native_engine() {
    let bytes = init_module();
    let mut cases = Vec::new();
    for a in EDGES {
        for b in EDGES {
            for c in EDGES {
                for name in [
                    "init",
                    "init_active",
                    "init_declarative",
                    "init_expressions",
                ] {
                    cases.push(case(
                        format!("{name} {a} {b} {c}"),
                        bytes.clone(),
                        vec![(name, ints(&[a, b, c]))],
                    ));
                }
            }
        }
    }
    for drop in ["drop", "drop_active", "drop_declarative"] {
        for (a, b, c) in [(0, 0, 0), (0, 0, 1), (1, 0, 3), (5, 3, 0), (0, 4, 0)] {
            for name in [
                "init",
                "init_active",
                "init_declarative",
                "init_expressions",
            ] {
                cases.push(case(
                    format!("{drop} then {name} {a} {b} {c}"),
                    bytes.clone(),
                    vec![(drop, vec![]), (drop, vec![]), (name, ints(&[a, b, c]))],
                ));
            }
        }
    }
    let calls = compare("table init and elem.drop", &cases);
    assert!(calls >= 2000);
}

/// A module with tables, segments of every kind and one function `run` that
/// executes a random sequence of table instructions, summing what the
/// instructions that return numbers or references return into a global.
fn random_module(random: &mut Random) -> Vec<u8> {
    let mut m = Module::new();
    add_constants(&mut m);
    let sizes = [random.below(5) as u32, 1 + random.below(5) as u32];
    for (index, &size) in sizes.iter().enumerate() {
        let maximum = [None, Some(size + random.below(4) as u32)][random.below(2)];
        m.table(size, maximum);
        m.export(&format!("t{index}"), 1, index as u32);
    }
    // Element segment 0 is declarative and declares every function.
    m.declarative_elements(&[0, 1, 2]);
    m.passive_elements(&[2, 1, 0]);
    m.passive_expressions(&[Code::new().ref_func(1), Code::new().ref_null()]);
    let segments = if sizes[0] >= 2 { 4 } else { 3 };
    if sizes[0] >= 2 {
        m.active_expressions(
            Code::new().i32(0),
            &[Code::new().ref_func(2), Code::new().ref_null()],
        );
    }
    let total = m.global(I32, true, Code::new().i32(0));
    m.export("total", 3, total);
    let value = |random: &mut Random| match random.below(4) {
        0 => Code::new().ref_null(),
        n => Code::new().ref_func(n as u32 - 1),
    };
    let number = |random: &mut Random| Code::new().i32([0, 1, 2, 3, 4, 7, -1][random.below(7)]);
    let mut body = Code::new();
    for _ in 0..(3 + random.below(8)) {
        let table = random.below(2) as u32;
        let accumulate = Code::new().global_get(total).op(0x6a).global_set(total);
        body = match random.below(9) {
            0 => body
                .then(number(random))
                .then(value(random))
                .table_set(table),
            1 => body
                .then(number(random))
                .table_get(table)
                .ref_is_null()
                .then(accumulate),
            2 => body.table_size(table).then(accumulate),
            3 => body
                .then(value(random))
                .then(number(random))
                .table_grow(table)
                .then(accumulate),
            4 => body
                .then(number(random))
                .then(value(random))
                .then(number(random))
                .table_fill(table),
            5 => body
                .then(number(random))
                .then(number(random))
                .then(number(random))
                .table_copy(table, random.below(2) as u32),
            6 | 7 => body
                .then(number(random))
                .then(number(random))
                .then(number(random))
                .table_init(1 + random.below(segments - 1) as u32, table),
            _ => body.elem_drop(random.below(segments) as u32),
        };
    }
    m.export_func("run", &[], &[I32], &[], body.global_get(total));
    m.build()
}

#[test]
#[ignore = "needs NATIVE_JSC"]
fn random_table_scripts_match_the_native_engine() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let cases: Vec<Case> = (0..1500)
        .map(|index| {
            case(
                format!("random table script {index}"),
                random_module(&mut random),
                vec![("run", vec![]), ("run", vec![])],
            )
        })
        .collect();
    let calls = compare("random table scripts", &cases);
    assert!(calls >= 3000);
}
