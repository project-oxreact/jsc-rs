// SPDX-License-Identifier: BSD-3-Clause
//! Interval allocation: spill-slot reuse, rematerialization, call splits,
//! safepoints and real-bytecode loop comparison.

use std::collections::BTreeMap;

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::bytecode_loop::lower_bytecode_loop;
use jsc_rs::dfg::arm64_numeric::exit::{Block, Op, Position, Program, Terminator, ValueLocator};
use jsc_rs::dfg::arm64_numeric::interval::{LoweredIntervalPlan, allocate};
use jsc_rs::dfg::arm64_numeric::loop_plan::LoopPlan;
use jsc_rs::dfg::arm64_numeric::{BailoutKind, Gpr, RunOutcome};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn combine_tree(
    mut current: Vec<u32>,
    ops: &mut Vec<Op>,
    kinds: &mut BTreeMap<u32, NumericKind>,
    next: &mut u32,
) -> u32 {
    while current.len() > 1 {
        let mut round = Vec::new();
        for pair in current.chunks(2) {
            if pair.len() == 2 {
                let dst = *next;
                *next += 1;
                kinds.insert(dst, NumericKind::Int32);
                ops.push(Op::Add32 {
                    dst,
                    lhs: pair[0],
                    rhs: pair[1],
                });
                round.push(dst);
            } else {
                round.push(pair[0]);
            }
        }
        current = round;
    }
    current[0]
}

fn constant_pressure_program() -> (Program, u32) {
    let mut value_kinds = BTreeMap::new();
    let mut ops = Vec::new();
    let mut next = 0;
    let mut current = Vec::new();
    for value in 0..30 {
        let dst = next;
        next += 1;
        value_kinds.insert(dst, NumericKind::Int32);
        ops.push(Op::Const32 {
            dst,
            value: value + 1,
        });
        current.push(dst);
    }
    let result = combine_tree(current, &mut ops, &mut value_kinds, &mut next);
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: ops,
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![result],
    };
    (program, result)
}

fn spill_reuse_program() -> (Program, u32, Vec<u32>) {
    let mut value_kinds = BTreeMap::new();
    let mut ops0 = Vec::new();
    let mut ops1 = Vec::new();
    let mut inputs = Vec::new();
    let mut next = 0;
    let mut current = Vec::new();
    for _ in 0..30 {
        let dst = next;
        next += 1;
        value_kinds.insert(dst, NumericKind::Int32);
        ops0.push(Op::Input32 { dst });
        inputs.push(dst);
        current.push(dst);
    }
    let first = combine_tree(current, &mut ops0, &mut value_kinds, &mut next);
    let mut current = Vec::new();
    for _ in 0..30 {
        let leaf = next;
        next += 1;
        value_kinds.insert(leaf, NumericKind::Int32);
        ops1.push(Op::Input32 { dst: leaf });
        inputs.push(leaf);
        current.push(leaf);
    }
    let second = combine_tree(current, &mut ops1, &mut value_kinds, &mut next);
    let result = next;
    value_kinds.insert(result, NumericKind::Int32);
    ops1.push(Op::Add32 {
        dst: result,
        lhs: first,
        rhs: second,
    });
    let program = Program {
        entry: 0,
        blocks: vec![
            Block {
                id: 0,
                bytecode_offset: 0,
                phis: Vec::new(),
                instructions: ops0,
                exits: Vec::new(),
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 1,
                bytecode_offset: 10,
                phis: Vec::new(),
                instructions: ops1,
                exits: Vec::new(),
                terminator: Terminator::Return,
            },
        ],
        value_kinds,
        result_values: vec![result],
    };
    (program, result, inputs)
}

#[test]
fn interval_allocator_reuses_spill_slots_across_phases() {
    let (program, _result, _inputs) = spill_reuse_program();
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    assert!(allocation.spilled > 0);
    assert!(allocation.spill_slots_reused > 0);
    assert!(allocation.frame.len() <= 12);
    let plan = LoweredIntervalPlan::compile(program).unwrap();
    assert_eq!(plan.spill_slot_count(), allocation.frame.len());
    assert!(plan.instruction_count() > 0);
}

#[test]
fn interval_allocator_rematerializes_constants_under_pressure() {
    let (program, result) = constant_pressure_program();
    let liveness = program.liveness().unwrap();
    let interval = allocate(&program, &liveness).unwrap();
    let greedy = program.allocate(&liveness).unwrap();
    assert!(interval.rematerialized > 0);
    assert!(interval.frame.len() <= greedy.frame.len());
    let plan = LoweredIntervalPlan::compile(program).unwrap();
    let run = plan.run_with_inputs(&BTreeMap::new()).unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.values.get(&result), Some(&ExitValue::Int32(465)));
    assert_eq!(plan.spill_slot_count(), interval.frame.len());
}

#[test]
fn interval_allocator_splits_live_values_at_calls() {
    let mut value_kinds = BTreeMap::new();
    for value in 0..3 {
        value_kinds.insert(value, NumericKind::Int32);
    }
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Input32 { dst: 0 },
                Op::Call {
                    dst: Some(1),
                    args: vec![0],
                    builtin: 0,
                },
                Op::CheckedAdd32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2],
    };
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    assert!(allocation.call_splits > 0);
    assert!(matches!(
        allocation.location_at(0, Position { block: 0, index: 1 }),
        Some(Location::Gpr(_))
    ));
    let post = allocation.location_at(0, Position { block: 0, index: 2 });
    let Some(Location::Gpr(register)) = post else {
        panic!("expected a callee-saved register, got {post:?}");
    };
    assert!(register.0 >= 19);
    assert!(allocation.callee_saved_gprs.contains(&register.0));
    let safepoint = allocation
        .safepoint(Position { block: 0, index: 2 })
        .expect("post-call safepoint");
    assert_eq!(safepoint.locations.get(&0), post.as_ref());

    let plan = LoweredIntervalPlan::compile(program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(0, ExitValue::Int32(i32::MAX));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Overflow));
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&0), Some(&ExitValue::Int32(i32::MAX)));
    assert_eq!(state.values.get(&1), Some(&ExitValue::Int32(i32::MAX)));
}

#[test]
fn interval_allocator_runs_a_real_bytecode_loop() {
    let program = script("function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; return s } f(10)");
    let block = program.function_block(0).unwrap();
    let lowered = lower_bytecode_loop(&block).unwrap();
    let n = lowered.argument_values[&0];
    let interval = LoweredIntervalPlan::compile(lowered.program.clone()).unwrap();
    let _result = interval.program.result_values[0];
    let mut inputs = BTreeMap::new();
    inputs.insert(n, ExitValue::Int32(10));
    let run = interval.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    let result = interval.program.result_values[0];
    assert_eq!(run.values.get(&result), Some(&ExitValue::Int32(45)));

    let greedy = LoopPlan::compile(lowered.program).unwrap();
    assert!(interval.spill_slot_count() <= greedy.allocation.frame.len());
    assert!(interval.instruction_count() <= greedy.code.len() + 8);
}

#[test]
fn interval_rematerializes_only_safe_pure_expressions() {
    let mut value_kinds = BTreeMap::new();
    for value in 0..10 {
        value_kinds.insert(value, NumericKind::Int32);
    }
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Const32 { dst: 0, value: 2 },
                Op::Const32 { dst: 1, value: 3 },
                Op::Add32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
                Op::Const32 {
                    dst: 3,
                    value: i32::MAX as u32,
                },
                Op::Const32 { dst: 4, value: 1 },
                Op::Add32 {
                    dst: 5,
                    lhs: 3,
                    rhs: 4,
                },
                Op::Const32 {
                    dst: 6,
                    value: (-1_i32) as u32,
                },
                Op::Neg32 {
                    dst: 7,
                    src: 6,
                    check_negative_zero: false,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2, 7],
    };
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    assert_eq!(
        allocation.remat.get(&2).and_then(|value| value.evaluate()),
        Some(ExitValue::Int32(5))
    );
    assert_eq!(
        allocation.remat.get(&7).and_then(|value| value.evaluate()),
        Some(ExitValue::Int32(1))
    );
    assert!(!allocation.remat.contains_key(&5));

    let mut value_kinds = BTreeMap::new();
    value_kinds.insert(0, NumericKind::Double);
    value_kinds.insert(1, NumericKind::Double);
    value_kinds.insert(2, NumericKind::Double);
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::ConstDouble { dst: 0, value: 1.5 },
                Op::ConstDouble { dst: 1, value: 2.5 },
                Op::Fadd {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2],
    };
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    assert_eq!(
        allocation.remat.get(&2).and_then(|value| value.evaluate()),
        Some(ExitValue::Double(4.0))
    );
}

#[test]
fn interval_callee_saves_feed_the_call_frame() {
    use jsc_rs::dfg::arm64_numeric::call_frame::{ArgKind, CallFramePlan, CalleeSaved, FrameOp};

    let mut value_kinds = BTreeMap::new();
    for value in 0..3 {
        value_kinds.insert(value, NumericKind::Int32);
    }
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Input32 { dst: 0 },
                Op::Call {
                    dst: Some(1),
                    args: vec![0],
                    builtin: 0,
                },
                Op::CheckedAdd32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2],
    };
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    let saved: Vec<CalleeSaved> = allocation
        .callee_saved_gprs
        .iter()
        .map(|register| CalleeSaved::Gpr(Gpr(*register)))
        .collect();
    let frame = CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), saved, 0).unwrap();
    frame.validate().unwrap();
    assert!(!frame.callee_saved.is_empty());
    assert!(
        frame
            .prologue
            .iter()
            .any(|op| matches!(op, FrameOp::StrGpr { .. }))
    );
}

#[test]
fn interval_coalesces_cross_block_values() {
    let mut value_kinds = BTreeMap::new();
    for value in 0..3 {
        value_kinds.insert(value, NumericKind::Int32);
    }
    let program = Program {
        entry: 0,
        blocks: vec![
            Block {
                id: 0,
                bytecode_offset: 0,
                phis: Vec::new(),
                instructions: vec![Op::Const32 { dst: 0, value: 7 }],
                exits: Vec::new(),
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 1,
                bytecode_offset: 10,
                phis: Vec::new(),
                instructions: vec![
                    Op::Const32 { dst: 1, value: 3 },
                    Op::Add32 {
                        dst: 2,
                        lhs: 0,
                        rhs: 1,
                    },
                ],
                exits: Vec::new(),
                terminator: Terminator::Return,
            },
        ],
        value_kinds,
        result_values: vec![2],
    };
    let liveness = program.liveness().unwrap();
    let allocation = allocate(&program, &liveness).unwrap();
    assert!(allocation.coalesced_edges <= 4);
    let plan = LoweredIntervalPlan::compile(program).unwrap();
    let run = plan.run_with_inputs(&BTreeMap::new()).unwrap();
    assert_eq!(run.values.get(&2), Some(&ExitValue::Int32(10)));
}

#[test]
fn interval_allocator_refuses_effects_outside_the_numeric_model() {
    let program = script("function f(o){ return o.x } f({x:1})");
    let block = program.function_block(0).unwrap();
    assert!(lower_bytecode_loop(&block).is_err());
    let program = script("function f(){ return 'a' + 'b' } f()");
    let block = program.function_block(0).unwrap();
    assert!(lower_bytecode_loop(&block).is_err());
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn interval_allocation_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let (program, _, _) = spill_reuse_program();
    let liveness = program.liveness().unwrap();
    const ROUNDS: usize = 1_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(allocate(&program, &liveness).unwrap());
    }
    eprintln!(
        "arm64 interval allocation ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
