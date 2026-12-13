// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Checked Int52 arithmetic and the Int52 range conversion plan.

use super::{BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Recovery};

/// Checked 64-bit arithmetic used for Int52 nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Int52Op {
    Add,
    Sub,
}

pub fn int52_sequence(
    op: Int52Op,
    dst: Gpr,
    lhs: Gpr,
    rhs: Gpr,
    check_overflow: bool,
) -> Vec<Instruction> {
    let arithmetic = match op {
        Int52Op::Add => Instruction::Add64 { dst, lhs, rhs },
        Int52Op::Sub => Instruction::Sub64 { dst, lhs, rhs },
    };
    let mut sequence = vec![arithmetic];
    if check_overflow {
        sequence.push(Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Int52Overflow,
            condition: Condition::Vs,
            recovery: Recovery::None,
        }));
    }
    sequence
}

/// Exact Int52 range check followed by `fcvtzs x`.
///
/// The caller loads the inclusive `[minimum, maximum]` bounds into `min` and
/// `max`; the pinned Int52 representation is 52 signed bits.
pub fn double_to_int52_checked(dst: Gpr, src: Fpr, min: Fpr, max: Fpr) -> Vec<Instruction> {
    vec![
        Instruction::Fcmp { lhs: src, rhs: src },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Nan,
            condition: Condition::Vs,
            recovery: Recovery::None,
        }),
        Instruction::Fcmp { lhs: src, rhs: max },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Int52Overflow,
            condition: Condition::Gt,
            recovery: Recovery::None,
        }),
        Instruction::Fcmp { lhs: src, rhs: min },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Int52Overflow,
            condition: Condition::Lt,
            recovery: Recovery::None,
        }),
        Instruction::Fcvtzs64 { dst, src },
    ]
}

pub fn reference_add(lhs: i64, rhs: i64) -> (i64, bool) {
    let (value, overflow) = lhs.overflowing_add(rhs);
    (value, overflow)
}

pub fn reference_sub(lhs: i64, rhs: i64) -> (i64, bool) {
    let (value, overflow) = lhs.overflowing_sub(rhs);
    (value, overflow)
}

/// Int52 range is `[-2^52, 2^52 - 1]`; values outside it bail out.
pub fn reference_double_to_int52_checked(value: f64) -> Option<i64> {
    const LIMIT: f64 = 4_503_599_627_370_496.0;
    if value.is_nan() {
        return None;
    }
    let truncated = value.trunc();
    if truncated < -LIMIT || truncated > LIMIT - 1.0 {
        None
    } else {
        Some(truncated as i64)
    }
}
