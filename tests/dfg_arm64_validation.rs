// SPDX-License-Identifier: BSD-3-Clause
//! Typed refusals for edited or malformed numeric graphs: reserved registers,
//! frame slots, segment kinds, rematerialization and multiple returns.

use std::collections::BTreeMap;

use jsc_rs::dfg::arm64_numeric::adapter::{Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::exit::{Block, Op, Program, PureOp, Remat, Terminator};
use jsc_rs::dfg::arm64_numeric::interval::{
    IntervalError, LoweredIntervalPlan, validate_allocation,
};
use jsc_rs::dfg::arm64_numeric::loop_plan::{LoopError, LoopPlan};
use jsc_rs::dfg::arm64_numeric::{Fpr, Gpr};

fn block(id: u32, instructions: Vec<Op>, terminator: Terminator) -> Block {
    Block {
        id,
        bytecode_offset: id * 10,
        phis: Vec::new(),
        instructions,
        exits: Vec::new(),
        terminator,
    }
}

fn kinds(values: u32) -> BTreeMap<u32, NumericKind> {
    (0..values)
        .map(|value| (value, NumericKind::Int32))
        .collect()
}

fn sample_program() -> Program {
    Program {
        entry: 0,
        blocks: vec![block(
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
            Terminator::Return,
        )],
        value_kinds: kinds(3),
        result_values: vec![2],
    }
}

#[test]
fn reserved_register_allocations_are_refused() {
    let plan = LoweredIntervalPlan::compile(sample_program()).unwrap();
    let mut allocation = plan.allocation.clone();
    allocation.segments.get_mut(&2).unwrap()[0].location = Location::Gpr(Gpr(30));
    let error = validate_allocation(&plan.program, &allocation).unwrap_err();
    assert!(matches!(
        error,
        IntervalError::ReservedRegister {
            value: 2,
            register: 30
        }
    ));

    allocation.segments.get_mut(&2).unwrap()[0].location = Location::Fpr(Fpr(29));
    let error = validate_allocation(&plan.program, &allocation).unwrap_err();
    assert!(matches!(
        error,
        IntervalError::ReservedRegister { register: 29, .. }
    ));
}

#[test]
fn frame_slot_and_kind_mismatches_are_refused() {
    let plan = LoweredIntervalPlan::compile(sample_program()).unwrap();
    let frame = plan.allocation.frame.len();
    let mut allocation = plan.allocation.clone();
    allocation.segments.get_mut(&2).unwrap()[0].location = Location::Frame(frame as u32);
    assert!(matches!(
        validate_allocation(&plan.program, &allocation),
        Err(IntervalError::FrameSlotOutOfRange { value: 2, .. })
    ));

    let mut allocation = plan.allocation.clone();
    allocation.segments.get_mut(&2).unwrap()[0].kind = NumericKind::Double;
    assert!(matches!(
        validate_allocation(&plan.program, &allocation),
        Err(IntervalError::KindMismatch { value: 2, .. })
    ));
}

#[test]
fn unsafe_rematerialization_is_refused() {
    let plan = LoweredIntervalPlan::compile(sample_program()).unwrap();
    let mut allocation = plan.allocation.clone();
    allocation.remat.insert(
        1,
        Remat::Pure32 {
            op: PureOp::Add,
            lhs: i32::MAX as u32,
            rhs: 1,
        },
    );
    assert_eq!(
        validate_allocation(&plan.program, &allocation),
        Err(IntervalError::RematUnavailable(1))
    );
}

#[test]
fn interval_plan_refuses_multiple_returns() {
    let program = Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                vec![Op::Const32 { dst: 0, value: 1 }],
                Terminator::Return,
            ),
            block(
                1,
                vec![Op::Const32 { dst: 1, value: 2 }],
                Terminator::Return,
            ),
        ],
        value_kinds: kinds(2),
        result_values: vec![0],
    };
    assert!(matches!(
        LoweredIntervalPlan::compile(program),
        Err(IntervalError::MultipleReturns(2))
    ));
}

#[test]
fn loop_plan_refuses_multiple_returns() {
    let program = Program {
        entry: 0,
        blocks: vec![
            block(
                0,
                vec![Op::Const32 { dst: 0, value: 1 }],
                Terminator::Return,
            ),
            block(
                1,
                vec![Op::Const32 { dst: 1, value: 2 }],
                Terminator::Return,
            ),
        ],
        value_kinds: kinds(2),
        result_values: vec![0],
    };
    assert!(matches!(
        LoopPlan::compile(program),
        Err(LoopError::MultipleReturns(2))
    ));
}

#[test]
fn wrong_value_kind_graph_edit_is_refused() {
    let mut program = sample_program();
    program.value_kinds.insert(2, NumericKind::Double);
    assert!(LoweredIntervalPlan::compile(program).is_err());
}
