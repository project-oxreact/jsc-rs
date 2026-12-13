// SPDX-License-Identifier: BSD-3-Clause
//! Fallible ARM64 model entry points: structural refusals happen before any
//! instruction runs, and the step budget is a typed result.

use jsc_rs::dfg::arm64_numeric::{
    BailoutKind, BailoutPlan, Condition, Gpr, Instruction, Machine, MachineError, RunOutcome,
};

#[test]
fn malformed_labels_are_rejected_before_execution() {
    let mut machine = Machine::new();
    machine.set_u64(Gpr(0), 99);
    let code = vec![
        Instruction::MovImm32 {
            dst: Gpr(0),
            value: 7,
        },
        Instruction::B { target: 4 },
    ];
    assert_eq!(machine.run(&code), Err(MachineError::MissingLabel(4)));
    assert_eq!(machine.u64(Gpr(0)), 99, "no instruction may run");

    let duplicate = vec![
        Instruction::Label(1),
        Instruction::MovImm32 {
            dst: Gpr(0),
            value: 7,
        },
        Instruction::Label(1),
    ];
    assert_eq!(
        machine.run(&duplicate),
        Err(MachineError::DuplicateLabel(1))
    );
    assert_eq!(machine.u64(Gpr(0)), 99);
}

#[test]
fn invalid_registers_and_frame_slots_are_refused() {
    let mut machine = Machine::new();
    machine.set_u64(Gpr(0), 5);
    let bad_register = vec![Instruction::Mov32 {
        dst: Gpr(32),
        src: Gpr(0),
    }];
    assert_eq!(
        machine.run(&bad_register),
        Err(MachineError::InvalidRegister(32))
    );
    assert_eq!(machine.u64(Gpr(0)), 5);

    let frame = vec![Instruction::LoadFrame32 {
        dst: Gpr(0),
        slot: 4,
    }];
    machine.frame_limit = Some(4);
    assert_eq!(
        machine.run(&frame),
        Err(MachineError::FrameSlotOutOfRange { slot: 4, limit: 4 })
    );
    assert_eq!(machine.u64(Gpr(0)), 5);
}

#[test]
fn start_must_be_inside_the_code() {
    let mut machine = Machine::new();
    assert_eq!(
        machine.run_from(&[Instruction::Label(0)], 2),
        Err(MachineError::StartOutOfRange { start: 2, len: 1 })
    );
    assert_eq!(
        machine.run_from(&[Instruction::Label(0)], 1),
        Ok(RunOutcome::Completed)
    );
}

#[test]
fn step_budget_is_typed_and_does_not_panic() {
    let mut machine = Machine::new();
    let spin = vec![Instruction::Label(0), Instruction::B { target: 0 }];
    assert_eq!(
        machine.try_run_from(&spin, 0, 3),
        Err(MachineError::StepLimit { steps: 4 })
    );
}

#[test]
fn bailouts_are_returned_as_outcomes() {
    let mut machine = Machine::new();
    let code = vec![
        Instruction::MovImm32 {
            dst: Gpr(0),
            value: 0,
        },
        Instruction::Cmp32 {
            lhs: Gpr(0),
            rhs: Gpr(0),
        },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::BadType,
            condition: Condition::Eq,
            recovery: jsc_rs::dfg::arm64_numeric::Recovery::None,
        }),
    ];
    assert_eq!(
        machine.run(&code),
        Ok(RunOutcome::Bailed(BailoutKind::BadType))
    );
    assert_eq!(machine.bailout_pc, Some(2));
}
