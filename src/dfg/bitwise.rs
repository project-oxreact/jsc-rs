// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_bitand/op_bitor/
//     op_bitxor, makeSafe ValueBit*),DFGFixupPhase.cpp (ValueBitAnd case),
//     DFGPredictionPropagationPhase.cpp (ValueBitAnd/Or/Xor case),
//     DFGGraph.h (binaryArithShouldSpeculateHeapBigInt)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG bitwise-and/or/xor prediction for `op_bitand`/`op_bitor`/`op_bitxor`.
//!
//! Per the pinned fixup: heap BigInt operands first
//! (`binaryArithShouldSpeculateHeapBigInt`); otherwise, when both operands
//! are full number-or-boolean the result is always `SpecInt32Only` (bit ops
//! truncate via ToInt32, and `ArithBitAnd/Or/Xor` fixup sets
//! `NodeResultInt32` with `Arith::Unchecked` — no overflow, but negative
//! zero is impossible since the result is a 32-bit int). Non-number
//! operands make the result a generic value (or heap BigInt). With no
//! feedback the prediction stays conservative.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes};

/// Which bitwise operator this is (`ValueBitAnd`/`ValueBitOr`/`ValueBitXor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BitOp {
    And,
    Or,
    Xor,
}

/// Port of the `ValueBitAnd/Or/Xor` fixup + propagation for one bitwise
/// node. Result is Int32-unchecked for number operands, heap BigInt for BigInt
/// operands, else conservative generic value.
#[must_use]
pub fn predict_bitwise(
    op: BitOp,
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let _ = op; // the operator identity does not change the result kind
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);

    // Heap BigInt first (fixup case ValueBitAnd's first branch).
    let non_number =
        |t: crate::baseline::ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    if flags.may_have_bigint_result()
        && (binary_arith_should_speculate_heap_bigint(preds)
            || (non_number(lhs_obs_of(profile))
                && non_number(rhs_obs_of(profile))
                && preds.lhs.intersects(SpeculatedType::HEAP_BIGINT)
                && preds.rhs.intersects(SpeculatedType::HEAP_BIGINT)))
    {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Both operands number-kind: bit ops produce Int32 (ToInt32 truncation),
    // arith mode Unchecked (a 32-bit bitwise result cannot overflow).
    let number_kind =
        |t: crate::baseline::ObservedType| !t.is_empty() && (t.saw_int32() || t.saw_number());
    if number_kind(lhs_obs_of(profile))
        && number_kind(rhs_obs_of(profile))
        && !flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
    {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::Unchecked,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        };
    }

    // Conservative fallback: generic value; bitwise never produces string
    // concatenation, and never -0.
    let result = if flags.may_have_bigint_result() {
        SpeculatedType::from_bits(
            SpeculatedType::INT32_ONLY
                | SpeculatedType::BYTECODE_DOUBLE
                | SpeculatedType::HEAP_BIGINT,
        )
    } else {
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE)
    };
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }
}

/// `Node::canSpeculateInt32` for bit ops is trivially true (result is always
/// Int32); kept for parity with the other predictions. Used by the graph to
/// report whether the node speculates Int32.
#[must_use]
pub fn bitwise_speculates_int32(flags: NodeFlags) -> bool {
    !flags.may_have_bigint_result()
        && !flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
}
