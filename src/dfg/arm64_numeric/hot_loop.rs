// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Small numeric hot-loop plans used by the differential model.

use super::{Fpr, Gpr, Instruction, Machine, MachineError, RunOutcome};

/// A straight-line loop plan with one live floating result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotLoop {
    pub code: Vec<Instruction>,
    pub result: Fpr,
}

impl HotLoop {
    pub fn run(&self) -> Result<(RunOutcome, f64), MachineError> {
        let mut machine = Machine::new();
        let outcome = machine.run(&self.code)?;
        Ok((outcome, machine.f64(self.result)))
    }
}

/// A counted `acc += addend` loop with an Int32 induction variable.
pub fn double_accumulation_loop(addend_bits: u64, iterations: u32) -> HotLoop {
    let accumulator = Fpr(0);
    let addend = Fpr(2);
    let counter = Gpr(0);
    let limit = Gpr(1);
    let one = Gpr(2);
    HotLoop {
        code: vec![
            Instruction::FmovZero { dst: accumulator },
            Instruction::MovImm32 {
                dst: counter,
                value: 0,
            },
            Instruction::MovImm32 {
                dst: limit,
                value: iterations,
            },
            Instruction::MovImm32 { dst: one, value: 1 },
            Instruction::MovImm64 {
                dst: Gpr(3),
                value: addend_bits,
            },
            Instruction::FmovFromGpr {
                dst: addend,
                src: Gpr(3),
            },
            Instruction::Label(0),
            Instruction::Cmp32 {
                lhs: counter,
                rhs: limit,
            },
            Instruction::Bcond {
                condition: super::Condition::Ge,
                target: 1,
            },
            Instruction::Fadd {
                dst: accumulator,
                lhs: accumulator,
                rhs: addend,
            },
            Instruction::Add32 {
                dst: counter,
                lhs: counter,
                rhs: one,
            },
            Instruction::B { target: 0 },
            Instruction::Label(1),
        ],
        result: accumulator,
    }
}

/// Reference result of the same counted accumulation.
pub fn reference_double_accumulation(addend: f64, iterations: u32) -> f64 {
    let mut accumulator = 0.0;
    for _ in 0..iterations {
        accumulator += addend;
    }
    accumulator
}
