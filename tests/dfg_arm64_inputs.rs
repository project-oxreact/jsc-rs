// SPDX-License-Identifier: BSD-3-Clause
//! Input placement audit: late inputs with reused homes, multiple returns and
//! panic-free materialization on validated programs.

use std::collections::BTreeMap;

use jsc_rs::dfg::arm64_numeric::Instruction;
use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, NumericKind};
use jsc_rs::dfg::arm64_numeric::encode::{DecodedWord, decode};
use jsc_rs::dfg::arm64_numeric::exit::{Block, Op, Program, Terminator};
use jsc_rs::dfg::arm64_numeric::interval::{IntervalError, LoweredIntervalPlan};

fn block(id: u32, offset: u32, instructions: Vec<Op>, terminator: Terminator) -> Block {
    Block {
        id,
        bytecode_offset: offset,
        phis: Vec::new(),
        instructions,
        exits: Vec::new(),
        terminator,
    }
}

fn kinds(values: u32, kind: NumericKind) -> BTreeMap<u32, NumericKind> {
    (0..values).map(|value| (value, kind)).collect()
}

/// Blocks 0 and 1 each take an input. Block 0 writes the register that also
/// homes the late input, so pre-seeding it at entry would lose the value.
fn clobbered_late_input_program() -> Program {
    Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                0,
                vec![
                    Op::Input32 { dst: 0 },
                    Op::Const32 { dst: 1, value: 5 },
                    Op::Add32 {
                        dst: 2,
                        lhs: 0,
                        rhs: 1,
                    },
                ],
                Terminator::Jump(1),
            ),
            block(
                1,
                10,
                vec![
                    Op::Input32 { dst: 3 },
                    Op::Add32 {
                        dst: 4,
                        lhs: 2,
                        rhs: 3,
                    },
                ],
                Terminator::Return,
            ),
        ],
        value_kinds: kinds(5, NumericKind::Int32),
        result_values: vec![4],
    }
}

#[test]
fn late_input_with_a_reused_home_is_materialized() {
    let plan = LoweredIntervalPlan::compile(clobbered_late_input_program()).unwrap();
    assert!(
        plan.code
            .iter()
            .any(|instruction| matches!(instruction, Instruction::LoadFrame32 { .. }))
    );
    let mut inputs = BTreeMap::new();
    inputs.insert(0, ExitValue::Int32(1));
    inputs.insert(3, ExitValue::Int32(100));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.values.get(&4), Some(&ExitValue::Int32(106)));
}

#[test]
fn late_input_with_a_free_home_still_runs() {
    let program = Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                0,
                vec![
                    Op::Input32 { dst: 0 },
                    Op::Add32 {
                        dst: 2,
                        lhs: 0,
                        rhs: 0,
                    },
                ],
                Terminator::Jump(1),
            ),
            block(
                1,
                10,
                vec![
                    Op::Input32 { dst: 3 },
                    Op::Add32 {
                        dst: 4,
                        lhs: 2,
                        rhs: 3,
                    },
                ],
                Terminator::Return,
            ),
        ],
        value_kinds: kinds(5, NumericKind::Int32),
        result_values: vec![4],
    };
    let plan = LoweredIntervalPlan::compile(program).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(0, ExitValue::Int32(4));
    inputs.insert(3, ExitValue::Int32(100));
    let run = plan.run_with_inputs(&inputs).unwrap();
    assert_eq!(run.values.get(&4), Some(&ExitValue::Int32(108)));
}

#[test]
fn multiple_return_blocks_are_refused() {
    let program = Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                0,
                vec![Op::Const32 { dst: 0, value: 1 }],
                Terminator::Return,
            ),
            block(
                1,
                5,
                vec![Op::Const32 { dst: 1, value: 2 }],
                Terminator::Return,
            ),
        ],
        value_kinds: kinds(2, NumericKind::Int32),
        result_values: vec![0],
    };
    assert!(matches!(
        LoweredIntervalPlan::compile(program),
        Err(IntervalError::MultipleReturns(2))
    ));
}

#[test]
fn return_before_a_later_block_terminates_cleanly() {
    let program = Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                0,
                vec![Op::Const32 { dst: 0, value: 7 }],
                Terminator::Return,
            ),
            // Unreachable after the return, but still validated and lowered.
            block(
                1,
                5,
                vec![Op::Const32 { dst: 1, value: 99 }],
                Terminator::Jump(0),
            ),
        ],
        value_kinds: kinds(2, NumericKind::Int32),
        result_values: vec![0],
    };
    let plan = LoweredIntervalPlan::compile(program).unwrap();
    let run = plan.run_with_inputs(&BTreeMap::new()).unwrap();
    assert_eq!(run.values.get(&0), Some(&ExitValue::Int32(7)));
    assert_ne!(run.values.get(&0), Some(&ExitValue::Int32(99)));
}

#[test]
fn a_missing_input_is_reported_without_panicking() {
    let plan = LoweredIntervalPlan::compile(clobbered_late_input_program()).unwrap();
    let error = plan.run_with_inputs(&BTreeMap::new()).unwrap_err();
    assert!(matches!(error, IntervalError::MissingInput(0)));
}

#[test]
fn input_materialization_uses_decodable_frame_loads() {
    let plan = LoweredIntervalPlan::compile(clobbered_late_input_program()).unwrap();
    let frame = plan.allocation.frame.len();
    assert!(
        plan.input_slots
            .values()
            .all(|slot| *slot as usize >= frame)
    );
    let encoded = plan.encode().unwrap();
    let decoded = decode(&encoded.words).unwrap();
    let loads = decoded
        .iter()
        .filter(|word| matches!(word, DecodedWord::Frame { load: true, .. }))
        .count();
    assert!(loads >= plan.input_slots.len());
}
