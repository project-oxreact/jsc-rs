// SPDX-License-Identifier: BSD-3-Clause
//! Bounded architectural model for the GPR instructions the encoder accepts.
//! It executes the selected instruction list, not encoded bytes, so the tests
//! can state the intended Air result without mapping executable memory. The
//! register file is 16 64-bit words, memory is a fixed window around zero, and
//! a step limit turns a broken branch into an error instead of a hang.
//!
//! Only the operations the encoder covers are modelled. A call is refused
//! because the callee is outside this procedure.

use super::{
    CmpsdPredicate, Condition, DivideKind, FpOperand, Gpr, GprInst, GprOperand, GprWidth, Label,
    LaneOp, LaneWidth, ShiftCount, ShiftKind, VecArithOp, VecCompareKind, VecLogicalOp, VecOperand,
    VecShiftCount, VecShiftKind, Xmm,
};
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
    /// A raw divide reached a zero divisor or the signed minimum by -1 case.
    DivideTrap,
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
            Self::DivideTrap => write!(f, "the raw divide trapped"),
            Self::Unsupported(what) => write!(f, "the model does not execute {what}"),
        }
    }
}

impl std::error::Error for ModelError {}

/// The architectural flags the model tracks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelFlags {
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
    pub fregs: [u64; 16],
    pub vregs: [u128; 16],
    pub memory: BTreeMap<i64, u64>,
    pub returned: bool,
    pub flags: ModelFlags,
    steps: usize,
}

fn inst_width(inst: GprInst) -> Option<GprWidth> {
    match inst {
        GprInst::Move { width, .. }
        | GprInst::Add { width, .. }
        | GprInst::Sub { width, .. }
        | GprInst::Mul { width, .. }
        | GprInst::And { width, .. }
        | GprInst::Or { width, .. }
        | GprInst::Xor { width, .. }
        | GprInst::Neg { width, .. }
        | GprInst::Not { width, .. }
        | GprInst::Shift { width, .. }
        | GprInst::Divide { width, .. }
        | GprInst::Cmp { width, .. }
        | GprInst::Test { width, .. }
        | GprInst::Load { width, .. }
        | GprInst::Store { width, .. }
        | GprInst::LoadIndexed { width, .. }
        | GprInst::StoreIndexed { width, .. } => Some(width),
        GprInst::LoadExtend { .. }
        | GprInst::VecMove { .. }
        | GprInst::VecStore { .. }
        | GprInst::VecLogical { .. }
        | GprInst::VecArith { .. }
        | GprInst::VecMoveIndexed { .. }
        | GprInst::VecStoreIndexed { .. }
        | GprInst::UnalignedMove { .. }
        | GprInst::UnalignedStore { .. }
        | GprInst::VecLaneArith { .. }
        | GprInst::VecShift { .. }
        | GprInst::VecShuffle { .. }
        | GprInst::VecCompare { .. }
        | GprInst::Cmpsd { .. }
        | GprInst::FpMove { .. }
        | GprInst::FpStore { .. }
        | GprInst::FpAdd { .. }
        | GprInst::FpSub { .. }
        | GprInst::FpMul { .. }
        | GprInst::FpDiv { .. }
        | GprInst::FpCompare { .. }
        | GprInst::Label(_)
        | GprInst::RawDivide { .. }
        | GprInst::SignExtendRax { .. }
        | GprInst::Push(_)
        | GprInst::Pop(_)
        | GprInst::FrameEnter { .. }
        | GprInst::FrameLeave
        | GprInst::Call(_)
        | GprInst::SlowExit(_)
        | GprInst::Branch { .. }
        | GprInst::Jump { .. }
        | GprInst::Ret => None,
    }
}

impl Machine {
    #[must_use]
    pub fn register(&self, register: Gpr) -> u64 {
        self.regs[register.code() as usize]
    }

    /// Write one GP register.
    pub fn set_gp(&mut self, register: Gpr, value: u64) {
        self.regs[register.code() as usize] = value;
    }

    fn set_register(&mut self, register: Gpr, value: u64) {
        self.set_gp(register, value);
    }

    #[must_use]
    pub fn xmm(&self, register: Xmm) -> u64 {
        self.fregs[register.code() as usize]
    }

    /// Write one XMM register's low 64-bit lane; the upper vector lane is
    /// preserved.
    pub fn set_xmm(&mut self, register: Xmm, value: u64) {
        let index = register.code() as usize;
        self.fregs[index] = value;
        self.vregs[index] = (self.vregs[index] & !u128::from(u64::MAX)) | u128::from(value);
    }

    /// Read the full 128-bit vector register.
    #[must_use]
    pub fn vector(&self, register: Xmm) -> u128 {
        self.vregs[register.code() as usize]
    }

    /// Write the full 128-bit vector register; the low lane is visible to the
    /// scalar-double operations.
    pub fn set_vector(&mut self, register: Xmm, value: u128) {
        let index = register.code() as usize;
        self.vregs[index] = value;
        self.fregs[index] = value as u64;
    }

    fn load_vector(&self, address: i64) -> Result<u128, ModelError> {
        let high = address
            .checked_add(8)
            .ok_or(ModelError::OutOfBounds(address))?;
        if !(-MODEL_MEMORY_WINDOW..MODEL_MEMORY_WINDOW).contains(&high) {
            return Err(ModelError::OutOfBounds(high));
        }
        let low = self.memory.get(&address).copied().unwrap_or(0);
        let high = self.memory.get(&high).copied().unwrap_or(0);
        Ok(u128::from(low) | (u128::from(high) << 64))
    }

    fn store_vector(&mut self, address: i64, value: u128) -> Result<(), ModelError> {
        let high = address
            .checked_add(8)
            .ok_or(ModelError::OutOfBounds(address))?;
        if !(-MODEL_MEMORY_WINDOW..MODEL_MEMORY_WINDOW).contains(&high) {
            return Err(ModelError::OutOfBounds(high));
        }
        self.memory.insert(address, value as u64);
        self.memory.insert(high, (value >> 64) as u64);
        Ok(())
    }

    fn lane_arith(&self, left: u128, right: u128, width: LaneWidth, op: LaneOp) -> u128 {
        let (bytes, bits) = match width {
            LaneWidth::L8 => (1u32, 8u32),
            LaneWidth::L16 => (2, 16),
            LaneWidth::L32 => (4, 32),
            LaneWidth::L64 => (8, 64),
        };
        let lane_mask = if bits == 64 {
            u64::MAX as u128
        } else {
            (1u128 << bits) - 1
        };
        let mut result = 0u128;
        for lane in 0..(16 / bytes) {
            let shift = lane * bits;
            let a = (left >> shift) & lane_mask;
            let b = (right >> shift) & lane_mask;
            let value = match op {
                LaneOp::Add => a.wrapping_add(b),
                LaneOp::Sub => a.wrapping_sub(b),
            } & lane_mask;
            result |= value << shift;
        }
        result
    }

    fn lane_shift(&self, value: u128, width: LaneWidth, kind: VecShiftKind, count: u32) -> u128 {
        let (bytes, bits) = match width {
            LaneWidth::L8 => (1u32, 8u32),
            LaneWidth::L16 => (2, 16),
            LaneWidth::L32 => (4, 32),
            LaneWidth::L64 => (8, 64),
        };
        let lane_mask = if bits == 64 {
            u64::MAX as u128
        } else {
            (1u128 << bits) - 1
        };
        let count = if bits == 64 {
            count & 63
        } else {
            count & (bits - 1)
        };
        let mut result = 0u128;
        for lane in 0..(16 / bytes) {
            let shift = lane * bits;
            let lane_value = (value >> shift) & lane_mask;
            let value = if count == 0 {
                lane_value
            } else {
                match kind {
                    VecShiftKind::Left => (lane_value << count) & lane_mask,
                    VecShiftKind::RightLogical => lane_value >> count,
                    VecShiftKind::RightArithmetic => {
                        let signed = if bits == 64 {
                            (lane_value as u64 as i64) as i128
                        } else {
                            let sign = 1u128 << (bits - 1);
                            if lane_value & sign != 0 {
                                (lane_value as i128) - (1i128 << bits)
                            } else {
                                lane_value as i128
                            }
                        };
                        (signed >> count) as u128 & lane_mask
                    }
                }
            };
            result |= value << shift;
        }
        result
    }

    fn shuffle_dwords(&self, value: u128, selector: u8) -> u128 {
        let mut result = 0u128;
        for lane in 0..4u32 {
            let source = u32::from((selector >> (2 * lane)) & 3);
            let dword = (value >> (source * 32)) & 0xffff_ffff;
            result |= dword << (lane * 32);
        }
        result
    }

    fn lane_compare(
        &self,
        left: u128,
        right: u128,
        width: LaneWidth,
        kind: VecCompareKind,
    ) -> u128 {
        let (bytes, bits) = match width {
            LaneWidth::L8 => (1u32, 8u32),
            LaneWidth::L16 => (2, 16),
            LaneWidth::L32 => (4, 32),
            LaneWidth::L64 => (8, 64),
        };
        let lane_mask = if bits == 64 {
            u64::MAX as u128
        } else {
            (1u128 << bits) - 1
        };
        let mut result = 0u128;
        for lane in 0..(16 / bytes) {
            let shift = lane * bits;
            let a = (left >> shift) & lane_mask;
            let b = (right >> shift) & lane_mask;
            let signed = |value: u128| -> i128 {
                if bits == 64 {
                    value as u64 as i64 as i128
                } else if value & (1u128 << (bits - 1)) != 0 {
                    value as i128 - (1i128 << bits)
                } else {
                    value as i128
                }
            };
            let matches = match kind {
                VecCompareKind::Eq => a == b,
                VecCompareKind::Gt => signed(a) > signed(b),
            };
            if matches {
                result |= lane_mask << shift;
            }
        }
        result
    }

    fn cmpsd_mask(&self, left: f64, right: f64, predicate: CmpsdPredicate) -> u64 {
        let truth = match predicate {
            CmpsdPredicate::Eq => left == right,
            CmpsdPredicate::Lt => left < right,
            CmpsdPredicate::Le => left <= right,
            CmpsdPredicate::Unordered => left.is_nan() || right.is_nan(),
            CmpsdPredicate::NotEqual => !(left == right),
            CmpsdPredicate::NotLess => left.is_nan() || right.is_nan() || left >= right,
            CmpsdPredicate::NotLessEqual => left.is_nan() || right.is_nan() || left > right,
            CmpsdPredicate::Ordered => !(left.is_nan() || right.is_nan()),
        };
        if truth { u64::MAX } else { 0 }
    }

    fn fp_compare_flags(&mut self, left: f64, right: f64) {
        if left.is_nan() || right.is_nan() {
            self.flags = ModelFlags {
                zero: true,
                sign: false,
                carry: true,
                overflow: false,
                parity: true,
            };
        } else {
            self.flags = ModelFlags {
                zero: left == right,
                sign: false,
                carry: left < right,
                overflow: false,
                parity: false,
            };
        }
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
        let value = self.memory.get(&address).copied().unwrap_or(0);
        match width {
            GprWidth::W8 => value & 0xff,
            GprWidth::W16 => value & 0xffff,
            GprWidth::W32 => value & 0xffff_ffff,
            GprWidth::W64 => value,
        }
    }

    fn store(&mut self, address: i64, width: GprWidth, value: u64) {
        let value = match width {
            GprWidth::W8 => value & 0xff,
            GprWidth::W16 => value & 0xffff,
            GprWidth::W32 => value & 0xffff_ffff,
            GprWidth::W64 => value,
        };
        self.memory.insert(address, value);
    }

    fn indexed_address(
        &self,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    ) -> Result<i64, ModelError> {
        if !matches!(scale, 1 | 2 | 4 | 8) || index == Gpr::Rsp {
            return Err(ModelError::Unsupported("SIB index or scale"));
        }
        let address = (self.register(base) as i64)
            .wrapping_add((self.register(index) as i64).wrapping_mul(i64::from(scale)))
            .wrapping_add(i64::from(disp));
        if !(-MODEL_MEMORY_WINDOW..MODEL_MEMORY_WINDOW).contains(&address) {
            return Err(ModelError::OutOfBounds(address));
        }
        Ok(address)
    }

    fn set_logic_flags(&mut self, result: u64, width: GprWidth) {
        let (sign_bit, mask) = match width {
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
            GprWidth::W32 => (1u64 << 31, 0xffff_ffff),
            GprWidth::W64 => (1u64 << 63, u64::MAX),
        };
        let result = result & mask;
        self.flags = ModelFlags {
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
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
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
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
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
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        }
    }

    fn and(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        let result = match width {
            GprWidth::W32 => u64::from((left as u32) & (right as u32)),
            GprWidth::W64 => left & right,
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        self.set_logic_flags(result, width);
        result
    }

    fn or(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        let result = match width {
            GprWidth::W32 => u64::from((left as u32) | (right as u32)),
            GprWidth::W64 => left | right,
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        self.set_logic_flags(result, width);
        result
    }

    fn xor(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        let result = match width {
            GprWidth::W32 => u64::from((left as u32) ^ (right as u32)),
            GprWidth::W64 => left ^ right,
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        self.set_logic_flags(result, width);
        result
    }

    fn mul(&mut self, left: u64, right: u64, width: GprWidth) -> u64 {
        let (result, overflow) = match width {
            GprWidth::W32 => {
                let product = i64::from(left as u32 as i32) * i64::from(right as u32 as i32);
                let result = u64::from(product as u32);
                (result, product != i64::from(result as u32 as i32))
            }
            GprWidth::W64 => {
                let product = i128::from(left as i64) * i128::from(right as i64);
                let result = product as u64;
                (result, product != i128::from(result as i64))
            }
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        self.set_logic_flags(result, width);
        // x86 defines CF and OF as the signed overflow indication; the other
        // arithmetic flags are architecturally undefined. The model sets them
        // from the result so the decoder comparison stays deterministic.
        self.flags.carry = overflow;
        self.flags.overflow = overflow;
        result
    }

    fn negate(&mut self, value: u64, width: GprWidth) -> u64 {
        let (result, carry, overflow) = match width {
            GprWidth::W32 => {
                let operand = value as u32;
                (
                    u64::from(operand.wrapping_neg()),
                    operand != 0,
                    operand == 1 << 31,
                )
            }
            GprWidth::W64 => (value.wrapping_neg(), value != 0, value == 1 << 63),
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        self.set_logic_flags(result, width);
        self.flags.carry = carry;
        self.flags.overflow = overflow;
        result
    }

    fn shift(&mut self, value: u64, count: u32, kind: ShiftKind, width: GprWidth) -> u64 {
        let bits = match width {
            GprWidth::W32 => 32u32,
            GprWidth::W64 => 64u32,
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        let mask = match width {
            GprWidth::W32 => u64::from(u32::MAX),
            GprWidth::W64 => u64::MAX,
            GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
        };
        let count = count % bits;
        if count == 0 {
            return value & mask;
        }
        let value = value & mask;
        let sign = (value >> (bits - 1)) & 1 != 0;
        let result = match kind {
            ShiftKind::Left => (value << count) & mask,
            ShiftKind::RightLogical => value >> count,
            ShiftKind::RightArithmetic if sign => (value >> count) | (mask << (bits - count)),
            ShiftKind::RightArithmetic => value >> count,
        } & mask;
        self.set_logic_flags(result, width);
        self.flags.carry = match kind {
            ShiftKind::Left => (value >> (bits - count)) & 1 != 0,
            _ => (value >> (count - 1)) & 1 != 0,
        };
        self.flags.overflow = count == 1
            && match kind {
                ShiftKind::Left => ((result >> (bits - 1)) & 1 != 0) != sign,
                ShiftKind::RightLogical => sign,
                ShiftKind::RightArithmetic => false,
            };
        result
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
        if let Some(width) = inst_width(inst) {
            let memory = matches!(
                inst,
                GprInst::Load { .. }
                    | GprInst::Store { .. }
                    | GprInst::LoadIndexed { .. }
                    | GprInst::StoreIndexed { .. }
            );
            if !memory && !matches!(width, GprWidth::W32 | GprWidth::W64) {
                return Err(ModelError::Unsupported("8- and 16-bit arithmetic"));
            }
        }
        match inst {
            GprInst::Label(_) => {}
            GprInst::Move { width, dst, src } => {
                let value = match width {
                    GprWidth::W32 => self.value(src) & 0xffff_ffff,
                    GprWidth::W64 => self.value(src),
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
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
            GprInst::Mul { width, dst, src } => {
                let result = self.mul(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::And { width, dst, src } => {
                let result = self.and(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::Or { width, dst, src } => {
                let result = self.or(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::Xor { width, dst, src } => {
                let result = self.xor(self.register(dst), self.value(src), width);
                self.set_register(dst, result);
            }
            GprInst::Neg { width, dst } => {
                let result = self.negate(self.register(dst), width);
                self.set_register(dst, result);
            }
            GprInst::Not { width, dst } => {
                let result = match width {
                    GprWidth::W32 => u64::from(!(self.register(dst) as u32)),
                    GprWidth::W64 => !self.register(dst),
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                // x86 NOT leaves every arithmetic flag unchanged.
                self.set_register(dst, result);
            }
            GprInst::Shift {
                width,
                kind,
                count,
                dst,
            } => {
                let count = match count {
                    ShiftCount::Imm(count) => u32::from(count),
                    ShiftCount::Cl => self.register(Gpr::Rcx) as u32,
                };
                let result = self.shift(self.register(dst), count, kind, width);
                self.set_register(dst, result);
            }
            GprInst::Divide {
                width,
                kind,
                divisor,
                slow,
                ..
            } => {
                let divisor_value = self.register(divisor);
                let dividend = self.register(Gpr::Rax);
                let mask = match width {
                    GprWidth::W32 => u64::from(u32::MAX),
                    GprWidth::W64 => u64::MAX,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                let minimum = match width {
                    GprWidth::W32 => 1u64 << 31,
                    GprWidth::W64 => 1u64 << 63,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                let negative_one = match width {
                    GprWidth::W32 => u64::from(u32::MAX),
                    GprWidth::W64 => u64::MAX,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                let trap = (divisor_value & mask) == 0
                    || (kind == DivideKind::Signed
                        && (dividend & mask) == minimum
                        && (divisor_value & mask) == negative_one);
                if trap {
                    return self.label(slow, labels).map(Flow::Jump);
                }
                let (quotient, remainder) = match (width, kind) {
                    (GprWidth::W32, DivideKind::Signed) => {
                        let dividend = dividend as u32 as i32;
                        let divisor = divisor_value as u32 as i32;
                        (
                            u64::from(dividend.wrapping_div(divisor) as u32),
                            u64::from(dividend.wrapping_rem(divisor) as u32),
                        )
                    }
                    (GprWidth::W32, DivideKind::Unsigned) => (
                        u64::from((dividend as u32) / (divisor_value as u32)),
                        u64::from((dividend as u32) % (divisor_value as u32)),
                    ),
                    (GprWidth::W64, DivideKind::Signed) => (
                        (dividend as i64).wrapping_div(divisor_value as i64) as u64,
                        (dividend as i64).wrapping_rem(divisor_value as i64) as u64,
                    ),
                    (GprWidth::W64, DivideKind::Unsigned) => {
                        (dividend / divisor_value, dividend % divisor_value)
                    }
                    (GprWidth::W8 | GprWidth::W16, _) => {
                        unreachable!("checked before the step")
                    }
                };
                // x86 leaves the arithmetic flags undefined after a divide.
                self.set_register(Gpr::Rax, quotient);
                self.set_register(Gpr::Rdx, remainder);
            }
            GprInst::VecMove { dst, src, .. } => {
                let value = match src {
                    VecOperand::Reg(src) => self.vregs[src.code() as usize],
                    VecOperand::Memory { base, disp } => {
                        let address = self.address(base, disp)?;
                        self.load_vector(address)?
                    }
                };
                self.set_vector(dst, value);
            }
            GprInst::VecStore {
                src, base, disp, ..
            } => {
                let address = self.address(base, disp)?;
                let value = self.vregs[src.code() as usize];
                self.store_vector(address, value)?;
            }
            GprInst::VecLogical { op, dst, src } => {
                let left = self.vregs[dst.code() as usize];
                let right = self.vregs[src.code() as usize];
                let value = match op {
                    VecLogicalOp::Xor => left ^ right,
                    VecLogicalOp::And => left & right,
                    VecLogicalOp::Or => left | right,
                };
                self.set_vector(dst, value);
            }
            GprInst::VecMoveIndexed {
                dst,
                base,
                index,
                scale,
                disp,
            } => {
                let address = self.indexed_address(base, index, scale, disp)?;
                let value = self.load_vector(address)?;
                self.set_vector(dst, value);
            }
            GprInst::VecStoreIndexed {
                src,
                base,
                index,
                scale,
                disp,
            } => {
                let address = self.indexed_address(base, index, scale, disp)?;
                let value = self.vregs[src.code() as usize];
                self.store_vector(address, value)?;
            }
            GprInst::UnalignedMove { dst, src } => {
                let value = match src {
                    VecOperand::Reg(src) => self.vregs[src.code() as usize],
                    VecOperand::Memory { base, disp } => {
                        let address = self.address(base, disp)?;
                        self.load_vector(address)?
                    }
                };
                self.set_vector(dst, value);
            }
            GprInst::UnalignedStore { src, base, disp } => {
                let address = self.address(base, disp)?;
                let value = self.vregs[src.code() as usize];
                self.store_vector(address, value)?;
            }
            GprInst::VecLaneArith {
                op,
                width,
                dst,
                src,
            } => {
                let left = self.vregs[dst.code() as usize];
                let right = self.vregs[src.code() as usize];
                let value = self.lane_arith(left, right, width, op);
                self.set_vector(dst, value);
            }
            GprInst::VecShift {
                width,
                kind,
                count,
                dst,
            } => {
                let count = match count {
                    VecShiftCount::Imm(count) => u32::from(count),
                    VecShiftCount::Xmm(src) => self.vregs[src.code() as usize] as u64 as u32,
                };
                let value = self.lane_shift(self.vregs[dst.code() as usize], width, kind, count);
                self.set_vector(dst, value);
            }
            GprInst::VecShuffle { selector, dst, src } => {
                let value = self.shuffle_dwords(self.vregs[src.code() as usize], selector);
                self.set_vector(dst, value);
            }
            GprInst::VecCompare {
                width,
                kind,
                dst,
                src,
            } => {
                let left = self.vregs[dst.code() as usize];
                let right = self.vregs[src.code() as usize];
                let value = self.lane_compare(left, right, width, kind);
                self.set_vector(dst, value);
            }
            GprInst::Cmpsd {
                predicate,
                dst,
                src,
            } => {
                let right = match src {
                    FpOperand::Reg(src) => f64::from_bits(self.xmm(src)),
                    FpOperand::Memory { base, disp } => {
                        let address = self.address(base, disp)?;
                        f64::from_bits(self.load(address, GprWidth::W64))
                    }
                };
                let left = f64::from_bits(self.xmm(dst));
                let mask = self.cmpsd_mask(left, right, predicate);
                self.set_xmm(dst, mask);
            }
            GprInst::VecArith { op, dst, src } => {
                let left = self.vregs[dst.code() as usize];
                let right = self.vregs[src.code() as usize];
                let (left_low, left_high) = (left as u64, (left >> 64) as u64);
                let (right_low, right_high) = (right as u64, (right >> 64) as u64);
                let (low, high) = match op {
                    VecArithOp::AddQ => (
                        left_low.wrapping_add(right_low),
                        left_high.wrapping_add(right_high),
                    ),
                    VecArithOp::SubQ => (
                        left_low.wrapping_sub(right_low),
                        left_high.wrapping_sub(right_high),
                    ),
                };
                self.set_vector(dst, u128::from(low) | (u128::from(high) << 64));
            }
            GprInst::FpMove { dst, src } => {
                let value = match src {
                    FpOperand::Reg(src) => self.xmm(src),
                    FpOperand::Memory { base, disp } => {
                        let address = self.address(base, disp)?;
                        self.load(address, GprWidth::W64)
                    }
                };
                self.set_xmm(dst, value);
            }
            GprInst::FpStore { src, base, disp } => {
                let address = self.address(base, disp)?;
                let value = self.xmm(src);
                self.store(address, GprWidth::W64, value);
            }
            GprInst::FpAdd { dst, src } => {
                let result = f64::from_bits(self.xmm(dst)) + f64::from_bits(self.xmm(src));
                self.set_xmm(dst, result.to_bits());
            }
            GprInst::FpSub { dst, src } => {
                let result = f64::from_bits(self.xmm(dst)) - f64::from_bits(self.xmm(src));
                self.set_xmm(dst, result.to_bits());
            }
            GprInst::FpMul { dst, src } => {
                let result = f64::from_bits(self.xmm(dst)) * f64::from_bits(self.xmm(src));
                self.set_xmm(dst, result.to_bits());
            }
            GprInst::FpDiv { dst, src } => {
                let result = f64::from_bits(self.xmm(dst)) / f64::from_bits(self.xmm(src));
                self.set_xmm(dst, result.to_bits());
            }
            GprInst::FpCompare { left, right } => {
                let right = match right {
                    FpOperand::Reg(right) => f64::from_bits(self.xmm(right)),
                    FpOperand::Memory { base, disp } => {
                        let address = self.address(base, disp)?;
                        f64::from_bits(self.load(address, GprWidth::W64))
                    }
                };
                let left = f64::from_bits(self.xmm(left));
                self.fp_compare_flags(left, right);
            }
            GprInst::RawDivide {
                width,
                signed,
                divisor,
            } => {
                let divisor_value = self.register(divisor);
                let dividend = self.register(Gpr::Rax);
                let mask = match width {
                    GprWidth::W32 => u64::from(u32::MAX),
                    GprWidth::W64 => u64::MAX,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                let minimum = match width {
                    GprWidth::W32 => 1u64 << 31,
                    GprWidth::W64 => 1u64 << 63,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                let negative_one = match width {
                    GprWidth::W32 => u64::from(u32::MAX),
                    GprWidth::W64 => u64::MAX,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                if (divisor_value & mask) == 0
                    || (signed
                        && (dividend & mask) == minimum
                        && (divisor_value & mask) == negative_one)
                {
                    return Err(ModelError::DivideTrap);
                }
                let (quotient, remainder) = match (width, signed) {
                    (GprWidth::W32, true) => {
                        let dividend = dividend as u32 as i32;
                        let divisor = divisor_value as u32 as i32;
                        (
                            u64::from(dividend.wrapping_div(divisor) as u32),
                            u64::from(dividend.wrapping_rem(divisor) as u32),
                        )
                    }
                    (GprWidth::W32, false) => (
                        u64::from((dividend as u32) / (divisor_value as u32)),
                        u64::from((dividend as u32) % (divisor_value as u32)),
                    ),
                    (GprWidth::W64, true) => (
                        (dividend as i64).wrapping_div(divisor_value as i64) as u64,
                        (dividend as i64).wrapping_rem(divisor_value as i64) as u64,
                    ),
                    (GprWidth::W64, false) => (dividend / divisor_value, dividend % divisor_value),
                    (GprWidth::W8 | GprWidth::W16, _) => {
                        unreachable!("checked before the step")
                    }
                };
                self.set_register(Gpr::Rax, quotient);
                self.set_register(Gpr::Rdx, remainder);
            }
            GprInst::SignExtendRax { width } => {
                let value = self.register(Gpr::Rax);
                let extended = match width {
                    GprWidth::W32 => u64::from((value as u32 as i32 >> 31) as u32),
                    GprWidth::W64 => ((value as i64) >> 63) as u64,
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked before the step"),
                };
                self.set_register(Gpr::Rdx, extended);
            }
            GprInst::Push(register) => self.push(register)?,
            GprInst::Pop(register) => self.pop(register)?,
            GprInst::Cmp { width, left, right } => {
                let left = self.register(left);
                self.sub(left, self.value(right), width);
            }
            GprInst::Test { width, left, right } => {
                let left = self.register(left);
                self.test(left, self.register(right), width);
            }
            GprInst::LoadExtend {
                from,
                to,
                sign,
                dst,
                base,
                disp,
            } => {
                let address = self.address(base, disp)?;
                let value = self.memory.get(&address).copied().unwrap_or(0);
                let value = match from {
                    GprWidth::W8 => value & 0xff,
                    GprWidth::W16 => value & 0xffff,
                    GprWidth::W32 => value & 0xffff_ffff,
                    GprWidth::W64 => value,
                };
                let value = if sign {
                    match from {
                        GprWidth::W8 => value as u8 as i8 as i64 as u64,
                        GprWidth::W16 => value as u16 as i16 as i64 as u64,
                        GprWidth::W32 => value as u32 as i32 as i64 as u64,
                        GprWidth::W64 => value,
                    }
                } else {
                    value
                };
                let value = match to {
                    GprWidth::W32 => value & 0xffff_ffff,
                    GprWidth::W64 => value,
                    GprWidth::W8 | GprWidth::W16 => {
                        return Err(ModelError::Unsupported("this extension destination"));
                    }
                };
                self.set_register(dst, value);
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
            GprInst::LoadIndexed {
                width,
                dst,
                base,
                index,
                scale,
                disp,
            } => {
                let address = self.indexed_address(base, index, scale, disp)?;
                let value = self.load(address, width);
                self.set_register(dst, value);
            }
            GprInst::StoreIndexed {
                width,
                src,
                base,
                index,
                scale,
                disp,
            } => {
                let address = self.indexed_address(base, index, scale, disp)?;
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
    fn model_integer_ops_follow_checked_semantics() {
        let program = [
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(-2),
            },
            GprInst::Shift {
                width: GprWidth::W64,
                kind: ShiftKind::RightArithmetic,
                count: ShiftCount::Imm(1),
                dst: Gpr::Rax,
            },
            GprInst::Not {
                width: GprWidth::W64,
                dst: Gpr::Rax,
            },
            GprInst::Neg {
                width: GprWidth::W32,
                dst: Gpr::Rdx,
            },
            GprInst::And {
                width: GprWidth::W32,
                dst: Gpr::Rdx,
                src: GprOperand::Imm(0xf0),
            },
            GprInst::Or {
                width: GprWidth::W32,
                dst: Gpr::Rdx,
                src: GprOperand::Imm(0x0f),
            },
            GprInst::Xor {
                width: GprWidth::W32,
                dst: Gpr::Rdx,
                src: GprOperand::Imm(0xff),
            },
            GprInst::Mul {
                width: GprWidth::W64,
                dst: Gpr::Rdx,
                src: GprOperand::Imm(3),
            },
            GprInst::Ret,
        ];
        let mut machine = Machine::default();
        machine.execute(&program).unwrap();
        // (-2 >> 1) == -1, then NOT == 0.
        assert_eq!(machine.register(Gpr::Rax), 0);
        // 0 -> neg 0 -> and f0 -> or 0f -> xor ff -> mul 3 == 0x2d0.
        assert_eq!(machine.register(Gpr::Rdx), 0x2d0);

        let mut carry = Machine::default();
        carry.regs[Gpr::Rax.code() as usize] = 1 << 63;
        carry.regs[Gpr::Rdx.code() as usize] = 1 << 32;
        carry
            .execute(&[
                GprInst::Shift {
                    width: GprWidth::W64,
                    kind: ShiftKind::Left,
                    count: ShiftCount::Imm(1),
                    dst: Gpr::Rax,
                },
                GprInst::Mul {
                    width: GprWidth::W64,
                    dst: Gpr::Rdx,
                    src: GprOperand::Reg(Gpr::Rdx),
                },
            ])
            .unwrap();
        assert_eq!(carry.register(Gpr::Rax), 0);
        assert!(carry.flags.carry);
        assert!(carry.flags.overflow);
        assert_eq!(carry.register(Gpr::Rdx), 0);

        let mut minimum = Machine::default();
        minimum.regs[Gpr::Rax.code() as usize] = 1 << 63;
        minimum
            .execute(&[GprInst::Neg {
                width: GprWidth::W64,
                dst: Gpr::Rax,
            }])
            .unwrap();
        assert_eq!(minimum.register(Gpr::Rax), 1 << 63);
        assert!(minimum.flags.overflow);
        assert!(minimum.flags.carry);

        let mut not_keeps_flags = Machine::default();
        not_keeps_flags
            .execute(&[
                GprInst::Xor {
                    width: GprWidth::W32,
                    dst: Gpr::Rax,
                    src: GprOperand::Reg(Gpr::Rax),
                },
                GprInst::Not {
                    width: GprWidth::W64,
                    dst: Gpr::Rax,
                },
            ])
            .unwrap();
        assert!(not_keeps_flags.flags.zero);
        assert_eq!(not_keeps_flags.register(Gpr::Rax), u64::MAX);
    }

    #[test]
    fn model_divide_traps_to_the_slow_label() {
        let trapped = [
            GprInst::Divide {
                width: GprWidth::W64,
                kind: DivideKind::Signed,
                divisor: Gpr::Rcx,
                scratch: None,
                slow: Label(1),
            },
            GprInst::Ret,
            GprInst::Label(Label(1)),
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(222),
            },
            GprInst::Ret,
        ];
        let mut zero = Machine::default();
        zero.execute(&trapped).unwrap();
        assert_eq!(zero.register(Gpr::Rax), 222);

        let mut minimum = Machine::default();
        minimum.regs[Gpr::Rax.code() as usize] = 1 << 63;
        minimum.regs[Gpr::Rcx.code() as usize] = u64::MAX;
        minimum.execute(&trapped).unwrap();
        assert_eq!(minimum.register(Gpr::Rax), 222);

        let mut normal = Machine::default();
        normal.regs[Gpr::Rax.code() as usize] = 100;
        normal.regs[Gpr::Rcx.code() as usize] = 7;
        normal
            .execute(&[
                GprInst::Divide {
                    width: GprWidth::W64,
                    kind: DivideKind::Unsigned,
                    divisor: Gpr::Rcx,
                    scratch: None,
                    slow: Label(1),
                },
                GprInst::Ret,
            ])
            .unwrap();
        assert_eq!(normal.register(Gpr::Rax), 14);
        assert_eq!(normal.register(Gpr::Rdx), 2);
    }

    #[test]
    fn model_floating_arithmetic_and_unordered_compare() {
        let program = [
            GprInst::FpAdd {
                dst: Xmm::Xmm0,
                src: Xmm::Xmm1,
            },
            GprInst::FpSub {
                dst: Xmm::Xmm0,
                src: Xmm::Xmm2,
            },
            GprInst::FpMul {
                dst: Xmm::Xmm0,
                src: Xmm::Xmm3,
            },
            GprInst::FpDiv {
                dst: Xmm::Xmm0,
                src: Xmm::Xmm4,
            },
            GprInst::FpCompare {
                left: Xmm::Xmm0,
                right: FpOperand::Reg(Xmm::Xmm5),
            },
            GprInst::Branch {
                condition: Condition::Above,
                target: Label(0),
            },
            GprInst::Ret,
            GprInst::Label(Label(0)),
            GprInst::Move {
                width: GprWidth::W64,
                dst: Gpr::Rax,
                src: GprOperand::Imm(1),
            },
            GprInst::Ret,
        ];
        let mut machine = Machine::default();
        machine.fregs[Xmm::Xmm0.code() as usize] = 1.5f64.to_bits();
        machine.fregs[Xmm::Xmm1.code() as usize] = 2.0f64.to_bits();
        machine.fregs[Xmm::Xmm2.code() as usize] = 0.5f64.to_bits();
        machine.fregs[Xmm::Xmm3.code() as usize] = 4.0f64.to_bits();
        machine.fregs[Xmm::Xmm4.code() as usize] = 2.0f64.to_bits();
        machine.fregs[Xmm::Xmm5.code() as usize] = 5.0f64.to_bits();
        machine.execute(&program).unwrap();
        assert_eq!(f64::from_bits(machine.xmm(Xmm::Xmm0)), 6.0);
        assert_eq!(machine.register(Gpr::Rax), 1);

        let mut unordered = Machine::default();
        unordered.fregs[Xmm::Xmm0.code() as usize] = f64::NAN.to_bits();
        unordered.fregs[Xmm::Xmm5.code() as usize] = 1.0f64.to_bits();
        unordered
            .execute(&[
                GprInst::FpCompare {
                    left: Xmm::Xmm0,
                    right: FpOperand::Reg(Xmm::Xmm5),
                },
                GprInst::Branch {
                    condition: Condition::Parity,
                    target: Label(0),
                },
                GprInst::Ret,
                GprInst::Label(Label(0)),
                GprInst::Ret,
            ])
            .unwrap();
        assert!(unordered.flags.parity);
        assert!(unordered.flags.zero);
        assert!(unordered.flags.carry);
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
