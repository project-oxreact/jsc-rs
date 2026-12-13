// SPDX-License-Identifier: BSD-3-Clause
//! Spill allocation, spill-aware parallel copies and checked frame slots.

use std::collections::BTreeMap;

use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::encode::{decode, decode_word, encode};
use jsc_rs::dfg::arm64_numeric::exit::{
    Block, Move, Op, Program, Terminator, lower_parallel_moves,
};
use jsc_rs::dfg::arm64_numeric::loop_plan::LoopPlan;
use jsc_rs::dfg::arm64_numeric::{Fpr, Gpr, Machine, RunOutcome, apple_assembly};

fn pressure_program() -> (Program, u32) {
    let mut value_kinds = BTreeMap::new();
    let mut ops = Vec::new();
    for value in 0..30 {
        value_kinds.insert(value, NumericKind::Int32);
        ops.push(Op::Const32 {
            dst: value,
            value: value + 1,
        });
    }
    let mut current: Vec<u32> = (0..30).collect();
    let mut next = 30;
    while current.len() > 1 {
        let mut round = Vec::new();
        for pair in current.chunks(2) {
            if pair.len() == 2 {
                value_kinds.insert(next, NumericKind::Int32);
                ops.push(Op::Add32 {
                    dst: next,
                    lhs: pair[0],
                    rhs: pair[1],
                });
                round.push(next);
                next += 1;
            } else {
                round.push(pair[0]);
            }
        }
        current = round;
    }
    let result = current[0];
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

#[test]
fn allocation_spills_under_register_pressure_and_runs() {
    let (program, result) = pressure_program();
    let plan = LoopPlan::compile(program).unwrap();
    assert!(plan.allocation.frame.len() >= 4);
    for (value, location) in &plan.allocation.locations {
        if let Location::Frame(slot) = location {
            assert_eq!(plan.allocation.frame.kind(*slot), Some(NumericKind::Int32));
            let _ = value;
        }
    }
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.values.get(&result), Some(&ExitValue::Int32(465)));
    let encoded = plan.encode().unwrap();
    assert!(encoded.words.iter().any(|word| {
        matches!(
            decode_word(*word),
            Ok(jsc_rs::dfg::arm64_numeric::encode::DecodedWord::Frame { .. })
        )
    }));
    let decoded = decode(&encoded.words).unwrap();
    assert_eq!(decoded.len(), encoded.words.len());
}

fn fpr_pressure_program() -> (Program, u32) {
    let mut value_kinds = BTreeMap::new();
    let mut ops = Vec::new();
    for value in 0..32 {
        value_kinds.insert(value, NumericKind::Double);
        ops.push(Op::ConstDouble {
            dst: value,
            value: 0.5,
        });
    }
    let mut current: Vec<u32> = (0..32).collect();
    let mut next = 32;
    while current.len() > 1 {
        let mut round = Vec::new();
        for pair in current.chunks(2) {
            if pair.len() == 2 {
                value_kinds.insert(next, NumericKind::Double);
                ops.push(Op::Fadd {
                    dst: next,
                    lhs: pair[0],
                    rhs: pair[1],
                });
                round.push(next);
                next += 1;
            } else {
                round.push(pair[0]);
            }
        }
        current = round;
    }
    let result = current[0];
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

#[test]
fn fpr_allocation_spills_under_register_pressure_and_runs() {
    let (program, result) = fpr_pressure_program();
    let plan = LoopPlan::compile(program).unwrap();
    assert!(plan.allocation.frame.len() >= 4);
    for location in plan.allocation.locations.values() {
        if let Location::Frame(slot) = location {
            assert_eq!(plan.allocation.frame.kind(*slot), Some(NumericKind::Double));
        }
    }
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.values.get(&result), Some(&ExitValue::Double(16.0)));
}

#[test]
fn spill_aware_parallel_copy_swaps_register_and_frame() {
    let moves = [
        Move {
            dst: Location::Frame(0),
            src: Location::Gpr(Gpr(0)),
            kind: NumericKind::Int32,
        },
        Move {
            dst: Location::Gpr(Gpr(0)),
            src: Location::Frame(0),
            kind: NumericKind::Int32,
        },
    ];
    let code = lower_parallel_moves(&moves).unwrap();
    assert_eq!(
        apple_assembly(&code),
        vec!["ldr w26, [x28, #0]", "str w0, [x28, #0]", "mov w0, w26",]
    );
    let encoded = encode(&code).unwrap();
    assert_eq!(encoded.words, vec![0xb940_039a, 0xb900_0380, 0x2a1a_03e0]);
    let mut machine = Machine::new();
    machine.ensure_frame(1);
    machine.set_u64(Gpr(0), 3);
    machine.set_frame_u64(0, 7);
    machine.run(&code).unwrap();
    assert_eq!(machine.u64(Gpr(0)), 7);
    assert_eq!(machine.frame_u64(0), 3);
}

#[test]
fn spill_aware_parallel_copy_swaps_fpr_and_frame() {
    let moves = [
        Move {
            dst: Location::Frame(0),
            src: Location::Fpr(Fpr(0)),
            kind: NumericKind::Double,
        },
        Move {
            dst: Location::Fpr(Fpr(0)),
            src: Location::Frame(0),
            kind: NumericKind::Double,
        },
    ];
    let code = lower_parallel_moves(&moves).unwrap();
    assert_eq!(
        apple_assembly(&code),
        vec!["ldr d28, [x28, #0]", "str d0, [x28, #0]", "fmov d0, d28",]
    );
    let encoded = encode(&code).unwrap();
    assert_eq!(encoded.words, vec![0xfd40_039c, 0xfd00_0380, 0x1e60_4380]);
    let mut machine = Machine::new();
    machine.ensure_frame(1);
    machine.set_f64(Fpr(0), 1.5);
    machine.set_frame_f64(0, 2.5);
    machine.run(&code).unwrap();
    assert_eq!(machine.f64(Fpr(0)), 2.5);
    assert_eq!(machine.frame_f64(0), 1.5);
}

#[test]
fn call_spills_live_values_and_exit_recovers_them() {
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
                Op::Const32 {
                    dst: 0,
                    value: i32::MAX as u32,
                },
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
    let plan = LoopPlan::compile(program).unwrap();
    assert!(matches!(
        plan.allocation.location(0),
        Some(Location::Frame(_))
    ));
    eprintln!(
        "locations={:?} frame={:?} code={:?}",
        plan.allocation.locations,
        plan.allocation.frame,
        plan.apple_assembly()
    );
    let run = plan.run().unwrap();
    assert_eq!(
        run.outcome,
        jsc_rs::dfg::arm64_numeric::RunOutcome::Bailed(
            jsc_rs::dfg::arm64_numeric::BailoutKind::Overflow
        )
    );
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&0), Some(&ExitValue::Int32(i32::MAX)));
    assert_eq!(state.values.get(&1), Some(&ExitValue::Int32(i32::MAX)));
    assert!(!state.values.contains_key(&2));

    let encoded = plan.encode().unwrap();
    assert!(encoded.call_stubs.contains_key(&0));
    assert!(encoded.words.iter().any(|word| {
        matches!(
            decode_word(*word),
            Ok(jsc_rs::dfg::arm64_numeric::encode::DecodedWord::Bl { .. })
        )
    }));
}

#[test]
fn checked_multiply_negative_zero_bails_and_recovers_operands() {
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
                Op::Const32 {
                    dst: 0,
                    value: (-1_i32) as u32,
                },
                Op::Const32 { dst: 1, value: 2 },
                Op::CheckedMul32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                    check_negative_zero: true,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2],
    };
    let plan = LoopPlan::compile(program).unwrap();
    let run = plan.run().unwrap();
    assert_eq!(
        run.outcome,
        jsc_rs::dfg::arm64_numeric::RunOutcome::Bailed(
            jsc_rs::dfg::arm64_numeric::BailoutKind::NegativeZero
        )
    );
    let state = run.state.expect("rebuilt state");
    assert_eq!(state.values.get(&0), Some(&ExitValue::Int32(-1)));
    assert_eq!(state.values.get(&1), Some(&ExitValue::Int32(2)));
    assert!(!state.values.contains_key(&2));

    let positive = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Const32 { dst: 0, value: 2 },
                Op::Const32 { dst: 1, value: 3 },
                Op::CheckedMul32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                    check_negative_zero: true,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
        value_kinds: {
            let mut kinds = BTreeMap::new();
            for value in 0..3 {
                kinds.insert(value, NumericKind::Int32);
            }
            kinds
        },
        result_values: vec![2],
    };
    let run = LoopPlan::compile(positive).unwrap().run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.values.get(&2), Some(&ExitValue::Int32(6)));
}

#[test]
fn call_encoding_uses_a_bounded_bl_stub() {
    let code = [jsc_rs::dfg::arm64_numeric::Instruction::Call { builtin: 0 }];
    let encoded = encode(&code).unwrap();
    assert_eq!(encoded.words, vec![0x9400_0001, 0xd65f_03c0]);
    assert_eq!(encoded.call_stubs.get(&0), Some(&1));
    assert_eq!(decode_word(0x9400_0001).unwrap().word(), 0x9400_0001);
}

#[test]
fn frame_layout_rejects_out_of_range_slots() {
    let moves = [Move {
        dst: Location::Gpr(Gpr(0)),
        src: Location::Frame(0xffff),
        kind: NumericKind::Int32,
    }];
    let code = lower_parallel_moves(&moves).unwrap();
    assert!(matches!(
        encode(&code),
        Err(jsc_rs::dfg::arm64_numeric::encode::EncodeError::FrameOutOfRange { .. })
    ));
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn spill_allocation_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let (program, _) = pressure_program();
    const ROUNDS: usize = 500;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(LoopPlan::compile(program.clone()).unwrap());
    }
    eprintln!(
        "arm64 spill compile ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
