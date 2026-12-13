// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ARM64 double comparisons and their ordered/unordered conditions.

use super::{Condition, Fpr, Gpr, Instruction};

/// The comparison kinds used by DFG numeric compare nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleCompare {
    EqualOrdered,
    NotEqualOrdered,
    LessOrdered,
    LessEqOrdered,
    GreaterOrdered,
    GreaterEqOrdered,
    EqualOrUnordered,
    NotEqualOrUnordered,
    LessOrUnordered,
    LessEqOrUnordered,
    GreaterOrUnordered,
    GreaterEqOrUnordered,
}

/// Emits `floatingPointCompare` from `MacroAssemblerARM64.h`.
///
/// `NotEqualAndOrdered` and `EqualOrUnordered` are the two conditions that
/// cannot be a single `cset`; the pinned assembler materializes a default and
/// branches over it on unordered.
pub fn compare_sequence(kind: DoubleCompare, dst: Gpr, lhs: Fpr, rhs: Fpr) -> Vec<Instruction> {
    match kind {
        DoubleCompare::NotEqualOrdered => vec![
            Instruction::MovImm32 { dst, value: 0 },
            Instruction::Fcmp { lhs, rhs },
            Instruction::Bcond {
                condition: Condition::Vs,
                target: 1,
            },
            Instruction::Cset {
                dst,
                condition: Condition::Ne,
            },
            Instruction::Label(1),
        ],
        DoubleCompare::EqualOrUnordered => vec![
            Instruction::MovImm32 { dst, value: 1 },
            Instruction::Fcmp { lhs, rhs },
            Instruction::Bcond {
                condition: Condition::Vs,
                target: 1,
            },
            Instruction::Cset {
                dst,
                condition: Condition::Eq,
            },
            Instruction::Label(1),
        ],
        _ => vec![
            Instruction::Fcmp { lhs, rhs },
            Instruction::Cset {
                dst,
                condition: condition_for(kind),
            },
        ],
    }
}

fn condition_for(kind: DoubleCompare) -> Condition {
    match kind {
        DoubleCompare::EqualOrdered => Condition::Eq,
        DoubleCompare::LessOrdered => Condition::Lo,
        DoubleCompare::LessEqOrdered => Condition::Ls,
        DoubleCompare::GreaterOrdered => Condition::Gt,
        DoubleCompare::GreaterEqOrdered => Condition::Ge,
        DoubleCompare::NotEqualOrUnordered => Condition::Ne,
        DoubleCompare::LessOrUnordered => Condition::Lt,
        DoubleCompare::LessEqOrUnordered => Condition::Le,
        DoubleCompare::GreaterOrUnordered => Condition::Hi,
        DoubleCompare::GreaterEqOrUnordered => Condition::Hs,
        DoubleCompare::NotEqualOrdered | DoubleCompare::EqualOrUnordered => {
            unreachable!("materialized separately")
        }
    }
}

/// Branch form used by hot-loop compare/branch sequences.
///
/// `target` is the taken label and `scratch` is a distinct label used by the
/// two conditions that need an ordered fallback.
pub fn branch_compare(
    kind: DoubleCompare,
    lhs: Fpr,
    rhs: Fpr,
    target: u32,
    scratch: u32,
) -> Vec<Instruction> {
    match kind {
        DoubleCompare::NotEqualOrdered => vec![
            Instruction::Fcmp { lhs, rhs },
            Instruction::Bcond {
                condition: Condition::Vs,
                target: scratch,
            },
            Instruction::Bcond {
                condition: Condition::Ne,
                target,
            },
            Instruction::Label(scratch),
        ],
        DoubleCompare::EqualOrUnordered => vec![
            Instruction::Fcmp { lhs, rhs },
            Instruction::Bcond {
                condition: Condition::Vs,
                target,
            },
            Instruction::Bcond {
                condition: Condition::Eq,
                target,
            },
        ],
        _ => vec![
            Instruction::Fcmp { lhs, rhs },
            Instruction::Bcond {
                condition: condition_for(kind),
                target,
            },
        ],
    }
}

/// Portable reference comparison with the same NaN semantics.
pub fn reference_compare(kind: DoubleCompare, lhs: f64, rhs: f64) -> bool {
    let unordered = lhs.is_nan() || rhs.is_nan();
    match kind {
        DoubleCompare::EqualOrdered => !unordered && lhs == rhs,
        DoubleCompare::NotEqualOrdered => !unordered && lhs != rhs,
        DoubleCompare::LessOrdered => !unordered && lhs < rhs,
        DoubleCompare::LessEqOrdered => !unordered && lhs <= rhs,
        DoubleCompare::GreaterOrdered => !unordered && lhs > rhs,
        DoubleCompare::GreaterEqOrdered => !unordered && lhs >= rhs,
        DoubleCompare::EqualOrUnordered => unordered || lhs == rhs,
        DoubleCompare::NotEqualOrUnordered => unordered || lhs != rhs,
        DoubleCompare::LessOrUnordered => unordered || lhs < rhs,
        DoubleCompare::LessEqOrUnordered => unordered || lhs <= rhs,
        DoubleCompare::GreaterOrUnordered => unordered || lhs > rhs,
        DoubleCompare::GreaterEqOrUnordered => unordered || lhs >= rhs,
    }
}
