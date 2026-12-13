// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Checked Int32 arithmetic and intrinsic sequences with exact bailouts.

use super::{BailoutKind, BailoutPlan, Condition, Gpr, Instruction, Recovery};

/// Checked Int32 arithmetic kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Int32Op {
    Add,
    Sub,
    Mul,
}

pub fn int32_sequence(
    op: Int32Op,
    dst: Gpr,
    lhs: Gpr,
    rhs: Gpr,
    check_overflow: bool,
    recovery: Recovery,
) -> Vec<Instruction> {
    let arithmetic = match op {
        Int32Op::Add => Instruction::Add32 { dst, lhs, rhs },
        Int32Op::Sub => Instruction::Sub32 { dst, lhs, rhs },
        Int32Op::Mul => Instruction::Mul32 { dst, lhs, rhs },
    };
    let mut sequence = vec![arithmetic];
    if check_overflow {
        sequence.push(Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Overflow,
            condition: Condition::Vs,
            recovery,
        }));
    }
    sequence
}

pub fn int32_negate(
    dst: Gpr,
    src: Gpr,
    check_overflow: bool,
    check_negative_zero: bool,
) -> Vec<Instruction> {
    let mut sequence = vec![Instruction::Neg32 { dst, src }];
    if check_overflow {
        sequence.push(Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Overflow,
            condition: Condition::Vs,
            recovery: Recovery::None,
        }));
    }
    if check_negative_zero {
        sequence.push(Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::NegativeZero,
            condition: Condition::Eq,
            recovery: Recovery::None,
        }));
    }
    sequence
}

/// `compileArithAbs`'s Int32 branch: `(x ^ (x >> 31)) - (x >> 31)` using the
/// same add/xor form as the pinned source.
pub fn int32_abs(dst: Gpr, src: Gpr, scratch: Gpr, check_overflow: bool) -> Vec<Instruction> {
    let mut sequence = vec![
        Instruction::Mov32 { dst, src },
        Instruction::Asr32 {
            dst: scratch,
            src: dst,
            shift: 31,
        },
        Instruction::Add32 {
            dst,
            lhs: dst,
            rhs: scratch,
        },
        Instruction::Eor32 {
            dst,
            lhs: dst,
            rhs: scratch,
        },
    ];
    if check_overflow {
        sequence.push(Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Overflow,
            condition: Condition::Mi,
            recovery: Recovery::None,
        }));
    }
    sequence
}

/// Reference checked Int32 addition.
pub fn reference_add(lhs: i32, rhs: i32) -> (i32, bool) {
    let wide = i64::from(lhs) + i64::from(rhs);
    (
        lhs.wrapping_add(rhs),
        !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&wide),
    )
}

pub fn reference_sub(lhs: i32, rhs: i32) -> (i32, bool) {
    let wide = i64::from(lhs) - i64::from(rhs);
    (
        lhs.wrapping_sub(rhs),
        !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&wide),
    )
}

pub fn reference_mul(lhs: i32, rhs: i32) -> (i32, bool) {
    let wide = i64::from(lhs) * i64::from(rhs);
    (
        lhs.wrapping_mul(rhs),
        !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&wide),
    )
}

pub fn reference_negate(value: i32) -> (i32, bool, bool) {
    (value.wrapping_neg(), value == i32::MIN, value == 0)
}

pub fn reference_abs(value: i32) -> (i32, bool) {
    (value.wrapping_abs(), value == i32::MIN)
}
