// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ARM64 double arithmetic and numeric intrinsic sequences.

use super::{Fpr, Instruction, arm64_fmax, arm64_fmin};

/// Double arithmetic operations lowered by the DFG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// Numeric intrinsics with a direct ARM64 floating-point lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleIntrinsic {
    Abs,
    Negate,
    Sqrt,
    Min,
    Max,
    RoundNearest,
    RoundUp,
    RoundDown,
    RoundTowardZero,
}

/// Emits the pinned `addDouble`/`subDouble`/`mulDouble`/`divDouble` shape.
pub fn double_sequence(op: DoubleOp, dst: Fpr, lhs: Fpr, rhs: Fpr) -> Vec<Instruction> {
    vec![match op {
        DoubleOp::Add => Instruction::Fadd { dst, lhs, rhs },
        DoubleOp::Sub => Instruction::Fsub { dst, lhs, rhs },
        DoubleOp::Mul => Instruction::Fmul { dst, lhs, rhs },
        DoubleOp::Div => Instruction::Fdiv { dst, lhs, rhs },
    }]
}

/// Emits the pinned `absDouble`, `negateDouble`, `sqrtDouble`, `doubleMin`,
/// `doubleMax` and `frint*` shapes.
pub fn intrinsic_sequence(
    intrinsic: DoubleIntrinsic,
    dst: Fpr,
    lhs: Fpr,
    rhs: Fpr,
) -> Vec<Instruction> {
    match intrinsic {
        DoubleIntrinsic::Abs => vec![Instruction::Fabs { dst, src: lhs }],
        DoubleIntrinsic::Negate => vec![Instruction::Fneg { dst, src: lhs }],
        DoubleIntrinsic::Sqrt => vec![Instruction::Fsqrt { dst, src: lhs }],
        DoubleIntrinsic::Min => vec![Instruction::Fmin { dst, lhs, rhs }],
        DoubleIntrinsic::Max => vec![Instruction::Fmax { dst, lhs, rhs }],
        DoubleIntrinsic::RoundNearest => vec![Instruction::Frintn { dst, src: lhs }],
        DoubleIntrinsic::RoundUp => vec![Instruction::Frintp { dst, src: lhs }],
        DoubleIntrinsic::RoundDown => vec![Instruction::Frintm { dst, src: lhs }],
        DoubleIntrinsic::RoundTowardZero => vec![Instruction::Frintz { dst, src: lhs }],
    }
}

/// Portable reference for one double arithmetic operation.
pub fn reference_double(op: DoubleOp, lhs: f64, rhs: f64) -> f64 {
    match op {
        DoubleOp::Add => lhs + rhs,
        DoubleOp::Sub => lhs - rhs,
        DoubleOp::Mul => lhs * rhs,
        DoubleOp::Div => lhs / rhs,
    }
}

/// Portable reference for one numeric intrinsic.
pub fn reference_intrinsic(intrinsic: DoubleIntrinsic, lhs: f64, rhs: f64) -> f64 {
    match intrinsic {
        DoubleIntrinsic::Abs => lhs.abs(),
        DoubleIntrinsic::Negate => -lhs,
        DoubleIntrinsic::Sqrt => lhs.sqrt(),
        DoubleIntrinsic::Min => arm64_fmin(lhs, rhs),
        DoubleIntrinsic::Max => arm64_fmax(lhs, rhs),
        DoubleIntrinsic::RoundNearest => lhs.round_ties_even(),
        DoubleIntrinsic::RoundUp => lhs.ceil(),
        DoubleIntrinsic::RoundDown => lhs.floor(),
        DoubleIntrinsic::RoundTowardZero => lhs.trunc(),
    }
}
