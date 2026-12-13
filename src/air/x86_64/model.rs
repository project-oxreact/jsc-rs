// SPDX-License-Identifier: BSD-3-Clause
//! Bounded architectural model for the GPR instructions the encoder accepts.
//! It executes the selected instruction list, not encoded bytes, so the tests
//! can state the intended Air result without mapping executable memory. The
//! register file is 16 64-bit words, memory is a fixed window around zero, and
//! a step limit turns a broken branch into an error instead of a hang.
//!
//! Only the operations the encoder covers are modelled. A call is refused
//! because the callee is outside this procedure.

use super::{Condition, Gpr, GprInst, GprOperand, GprWidth, Label};
use std::collections::BTreeMap;

/// Half-width of the model memory window in bytes.
pub const MODEL_MEMORY_WINDOW: i64 = 4096;

/// Maximum number of model instructions before the run is refused.
pub const MODEL_MAX_STEPS: usize = 10_000;

/// Why the model stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError {
    StepLimit,
    DuplicateLabel(u32),
    MissingLabel(u32),
    OutOfBounds(i64),
    Unsupported(&'static str),
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StepLimit => write!(f, "the model step limit was reached"),
            Self::DuplicateLabel(label) => write!(f, "label {label} is defined twice"),
            Self::MissingLabel(label) => write!(f, "label {label} is not defined"),
            Self::OutOfBounds(address) => {
                write!(f, "model memory address {address} is outside the window")
            }
            Self::Unsupported(what) => write!(f, "the model does not execute {what}"),
        }
    }
}

impl std::error::Error for ModelError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Flags {
    zero: bool,
    sign: bool,
    carry: bool,
    overflow: bool,
    parity: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Next,
    Jump(usize),
    Return,
}

/// A bounded machine state. `regs` follows the x86-64 register numbering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub regs: [u64; 16],
    pub memory: BTreeMap<i64, u64>,
    pub returned: bool,
    flags: Flags,
    steps: usize,
}

impl Machine {
    #[must_use]
    pub fn register(&self, register: Gpr) -> u64 {
        self.regs[register.code() as usize]
    }

    fn set_register(&mut self, register: Gpr, value: u64) {
        self.regs[register.code() as usize] = value;
    }

    fn value(&self, operand: GprOperand) -> u64 {
        match operand {
            GprOperand::Reg(register) => self.register(register),
            GprOperand::Imm(imm) => imm as u64,
        }
    }

    fn address(&self, base: Gpr, disp: i32) -> Result<i64, ModelError> {
        let address = (self.register(base) as i64).wrapping_add(i64::from(disp));
        if !(-MODEL_MEMORY_WINDOW..MODEL_MEMORY_WINDOW).contains(&address) {
            return Err(ModelError::OutOfBounds(address));
        }
        Ok(address)
    }

    fn load(&self, address: i64, width: GprWidth) -> u64 {
        match width {
            GprWidth::W32 => self.memory.get(&address).copied().unwrap_or(0) & 0xffff_ffff,
            GprWidth::W64 => self.memory.get(&address).copied().unwrap_or(0),
        }
    }

    fn store(&mut self, address: i64, width: GprWidth, value: u64) {
        let value = match width {
            GprWidth::W32 => value & 0xffff_ffff,
            GprWidth::W64 => value,
        };
        self.memory.insert(address, value);
    }

    fn set_logic_flags(&mut self, result: u64, width: GprWidth) {
        let (sign_bit, mask) = match width {
            GprWidth::W32 => (1u64 << 31, 0xffff_ffff),
            GprWidth::W64 => (1u64 << 63, u64::MAX),
        };
        let result = result & mask;
        self.flags = Flags {
            zero: result == 0,
            sign: result & sign_bit != 0,
            carry: false,
            overflow: false,
            parity: (result as u8).count_ones().is_multiple_of(2),
        };
    }

    fn add(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        match width {
            GprWidth::W32 => {
                let (result, carry) = (left as u32).overflowing_add(right as u32);
                let result = u64::from(result);
                let overflow = ((left as u32) as i32)
                    .checked_add((right as u32) as i32)
                    .is_none();
                self.set_logic_flags(result, width);
                self.flags.carry = carry;
                self.flags.overflow = overflow;
                result
            }
            GprWidth::W64 => {
                let (result, carry) = left.overflowing_add(right);
                let overflow = (left as i64).checked_add(right as i64).is_none();
                self.set_logic_flags(result, width);
                self.flags.carry = carry;
                self.flags.overflow = overflow;
                result
            }
        }
    }

    fn sub(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        match width {
            GprWidth::W32 => {
                let (result, borrow) = (left as u32).overflowing_sub(right as u32);
                let result = u64::from(result);
                let overflow = ((left as u32) as i32)
                    .checked_sub((right as u32) as i32)
                    .is_none();
                self.set_logic_flags(result, width);
                self.flags.carry = borrow;
                self.flags.overflow = overflow;
                result
            }
            GprWidth::W64 => {
                let (result, borrow) = left.overflowing_sub(right);
                let overflow = (left as i64).checked_sub(right as i64).is_none();
                self.set_logic_flags(result, width);
                self.flags.carry = borrow;
                self.flags.overflow = overflow;
                result
            }
        }
    }

    fn test(&mut self, left: u64, right: u64, width: GprWidth) {
        match width {
            GprWidth::W32 => {
                let result = u64::from((left as u32) & (right as u32));
                self.set_logic_flags(result, width);
            }
            GprWidth::W64 => {
                let result = left & right;
                self.set_logic_flags(result, width);
            }
        }
    }

    fn condition(&self, condition: Condition) -> bool {
        let flags = self.flags;
        match condition {
            Condition::Overflow => flags.overflow,
            Condition::Below => flags.carry,
            Condition::AboveOrEqual => !flags.carry,
            Condition::Equal => flags.zero,
            Condition::NotEqual => !flags.zero,
            Condition::BelowOrEqual => flags.carry || flags.zero,
            Condition::Above => !flags.carry && !flags.zero,
            Condition::Signed => flags.sign,
            Condition::NotSigned => !flags.sign,
            Condition::Parity => flags.parity,
            Condition::NotParity => !flags.parity,
            Condition::Less => flags.sign != flags.overflow,
            Condition::GreaterOrEqual => flags.sign == flags.overflow,
            Condition::LessOrEqual => flags.zero || flags.sign != flags.overflow,
            Condition::Greater => !flags.zero && flags.sign == flags.overflow,
        }
    }

    fn push(&mut self, register: Gpr) -> Result<(), ModelError> {
        let value = self.register(register);
        let rsp = self.register(Gpr::Rsp).wrapping_sub(8);
        self.set_register(Gpr::Rsp, rsp);
        let address = self.address(Gpr::Rsp, 0)?;
        self.store(address, GprWidth::W64, value);
        Ok(())
    }

    fn pop(&mut self, register: Gpr) -> Result<(), ModelError> {
        let address = self.address(Gpr::Rsp, 0)?;
        let value = self.load(address, GprWidth::W64);
        self.set_register(register, value);
        let rsp = self.register(Gpr::Rsp).wrapping_add(8);
        self.set_register(Gpr::Rsp, rsp);
        Ok(())
    }

    fn step(&mut self, inst: GprInst, labels: &BTreeMap<u32, usize>) -> Result<Flow, ModelError> {
        self.steps += 1;
        if self.steps > MODEL_MAX_STEPS {
            return Err(ModelError::StepLimit);
        }
        match inst {
            GprInst::Label(_) => {}
            GprInst::Move { width, dst, src } => {
                let value = match width {
                    GprWidth::W32 => self.value(src) & 0xffff_ffff,
                    GprWidth::W64 => self.value(src),
                };
                self.set_register(dst, value);
            }
            GprInst::Add { width, dst, src } => {
                let result = self.add(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::Sub { width, dst, src } => {
                let result = self.sub(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::Cmp { width, left, right } => {
                let left = self.register(left);
                self.sub(left, self.value(right), width);
            }
            GprInst::Test { width, left, right } => {
                let left = self.register(left);
                self.test(left, self.register(right), width);
            }
            GprInst::Load {
                width,
                dst,
                base,
                disp,
            } => {
                let address = self.address(base, disp)?;
                let value = self.load(address, width);
                self.set_register(dst, value);
            }
            GprInst::Store {
                width,
                src,
                base,
                disp,
            } => {
                let address = self.address(base, disp)?;
                let value = self.register(src);
                self.store(address, width, value);
            }
            GprInst::FrameEnter { frame_size } => {
                self.push(Gpr::Rbp)?;
                self.set_register(Gpr::Rbp, self.register(Gpr::Rsp));
                let rsp = self.register(Gpr::Rsp).wrapping_sub(u64::from(frame_size));
                self.set_register(Gpr::Rsp, rsp);
            }
            GprInst::FrameLeave => {
                self.set_register(Gpr::Rsp, self.register(Gpr::Rbp));
                self.pop(Gpr::Rbp)?;
            }
            GprInst::Branch { condition, target } => {
                if self.condition(condition) {
                    return self.label(target, labels).map(Flow::Jump);
                }
            }
            GprInst::Jump { target } => return self.label(target, labels).map(Flow::Jump),
            GprInst::Call(_) => return Err(ModelError::Unsupported("a call")),
            GprInst::SlowExit(_) => return Err(ModelError::Unsupported("a slow exit")),
            GprInst::Ret => {
                self.returned = true;
                return Ok(Flow::Return);
            }
        }
        Ok(Flow::Next)
    }

    fn label(&self, label: Label, labels: &BTreeMap<u32, usize>) -> Result<usize, ModelError> {
        labels
            .get(&label.0)
            .copied()
            .ok_or(ModelError::MissingLabel(label.0))
    }

    /// Execute `program` from the current state until a return or the step
    /// limit.
    #[must_use = "model errors are returned, not logged"]
    pub fn execute(&mut self, program: &[GprInst]) -> Result<(), ModelError> {
        let mut labels = BTreeMap::new();
        for (index, inst) in program.iter().enumerate() {
            if let GprInst::Label(label) = inst
                && labels.insert(label.0, index).is_some()
            {
                return Err(ModelError::DuplicateLabel(label.0));
            }
        }
        let mut cursor = 0usize;
        while let Some(inst) = program.get(cursor).copied() {
            match self.step(inst, &labels)? {
                Flow::Next => cursor += 1,
                Flow::Jump(target) => cursor = target,
                Flow::Return => return Ok(()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::air::x86_64::CallTarget;

    #[test]
    fn model_runs_a_bounded_counted_loop() {
        let program = [
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(0),
            },
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rcx,
                src: GprOperand::Imm(1),
            },
            GprInst::Label(Label(0)),
            GprInst::Add {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Reg(Gpr::Rcx),
            },
            GprInst::Add {
                width: GprWidth::W64,
                dst: Gpr::Rcx,
                src: GprOperand::Imm(1),
            },
            GprInst::Cmp {
                width: GprWidth::W64,
                left: Gpr::Rcx,
                right: GprOperand::Imm(5),
            },
            GprInst::Branch {
                condition: Condition::NotEqual,
                target: Label(0),
            },
            GprInst::Ret,
        ];
        let mut machine = Machine::default();
        machine.execute(&program).unwrap();
        assert!(machine.returned);
        assert_eq!(machine.register(Gpr::Rax), 10);
        assert_eq!(machine.register(Gpr::Rcx), 5);
    }

    #[test]
    fn model_reports_a_broken_branch_instead_of_hanging() {
        let program = [GprInst::Label(Label(0)), GprInst::Jump { target: Label(0) }];
        let mut machine = Machine::default();
        assert_eq!(machine.execute(&program), Err(ModelError::StepLimit));
        assert_eq!(
            Machine::default().execute(&[GprInst::Jump { target: Label(9) }]),
            Err(ModelError::MissingLabel(9))
        );
        assert_eq!(
            Machine::default().execute(&[GprInst::Label(Label(1)), GprInst::Label(Label(1)),]),
            Err(ModelError::DuplicateLabel(1))
        );
        assert_eq!(
            Machine::default().execute(&[GprInst::Call(CallTarget::Reg(Gpr::Rax))]),
            Err(ModelError::Unsupported("a call"))
        );
    }

    #[test]
    fn model_memory_window_is_bounded() {
        let program = [
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(MODEL_MEMORY_WINDOW + 8),
            },
            GprInst::Load {
                width: GprWidth::W64,
                dst: Gpr::Rbx,
                base: Gpr::Rax,
                disp: 0,
            },
        ];
        assert_eq!(
            Machine::default().execute(&program),
            Err(ModelError::OutOfBounds(MODEL_MEMORY_WINDOW + 8))
        );
    }
}
