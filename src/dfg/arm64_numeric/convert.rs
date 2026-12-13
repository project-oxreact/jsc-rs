// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ARM64 integer/double conversions and the exact truncation bailout plan.

use super::{
    BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Recovery, to_int32_javascript,
};

pub fn int32_to_double(dst: Fpr, src: Gpr) -> Vec<Instruction> {
    vec![Instruction::Scvtf32 { dst, src }]
}

pub fn uint32_to_double(dst: Fpr, src: Gpr) -> Vec<Instruction> {
    vec![Instruction::Ucvtf32 { dst, src }]
}

pub fn int64_to_double(dst: Fpr, src: Gpr) -> Vec<Instruction> {
    vec![Instruction::Scvtf64 { dst, src }]
}

pub fn uint64_to_double(dst: Fpr, src: Gpr) -> Vec<Instruction> {
    vec![Instruction::Ucvtf64 { dst, src }]
}

/// Exact `branchTruncateDoubleToInt32` plan.
///
/// NaN is rejected explicitly, then `fcvtzs x` truncates, the low 32 bits are
/// zero-extended to the result and compared with their sign extension. A
/// mismatch is the exact out-of-Int32-range bailout.
pub fn double_to_int32_checked(
    dst: Gpr,
    src: Fpr,
    temp: Gpr,
    sign_extended: Gpr,
) -> Vec<Instruction> {
    vec![
        Instruction::Fcmp { lhs: src, rhs: src },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Nan,
            condition: Condition::Vs,
            recovery: Recovery::None,
        }),
        Instruction::Fcvtzs64 { dst: temp, src },
        Instruction::Mov32 { dst, src: temp },
        Instruction::Sxtw {
            dst: sign_extended,
            src: dst,
        },
        Instruction::Cmp64 {
            lhs: temp,
            rhs: sign_extended,
        },
        Instruction::BailoutIf(BailoutPlan {
            kind: BailoutKind::Truncation,
            condition: Condition::Ne,
            recovery: Recovery::None,
        }),
    ]
}

/// ARM64 `fjcvtzs`: JavaScript `ToInt32` semantics with no bailout.
pub fn double_to_int32_javascript(dst: Gpr, src: Fpr) -> Vec<Instruction> {
    vec![Instruction::Fjcvtzs { dst, src }]
}

pub fn double_to_uint32(dst: Gpr, src: Fpr) -> Vec<Instruction> {
    vec![Instruction::Fcvtzu32 { dst, src }]
}

pub fn double_to_int64(dst: Gpr, src: Fpr) -> Vec<Instruction> {
    vec![Instruction::Fcvtzs64 { dst, src }]
}

pub fn double_to_uint64(dst: Gpr, src: Fpr) -> Vec<Instruction> {
    vec![Instruction::Fcvtzu64 { dst, src }]
}

/// Exact reference predicate for the checked conversion.
pub fn reference_double_to_int32_checked(value: f64) -> Option<i32> {
    if value.is_nan() {
        return None;
    }
    let truncated = value.trunc();
    if truncated < f64::from(i32::MIN) || truncated > f64::from(i32::MAX) {
        None
    } else {
        Some(truncated as i32)
    }
}

/// Reference for the `fjcvtzs` JavaScript conversion.
pub fn reference_double_to_int32_javascript(value: f64) -> i32 {
    to_int32_javascript(value)
}
