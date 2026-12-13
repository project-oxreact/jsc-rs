// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_bitnot, makeSafe
//     ValueBitNot),DFGFixupPhase.cpp (ValueBitNot case),DFGPredictionPropagationPhase.cpp
//     (ValueBitNot case),DFGGraph.h (unaryArithShouldSpeculateHeapBigInt)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG bitwise-not (`~`) prediction for `op_bitnot`.
//!
//! `~x` is `-(x+1)` after ToInt32: the result is always Int32, never -0, never
//! a double for number operands (`ArithBitNot`, `NodeResultInt32`,
//! `Arith::Unchecked`). BigInt operands produce a heap BigInt result
//! (`unaryArithShouldSpeculateHeapBigInt`). With no feedback the prediction
//! is the conservative generic value.

use super::node_flags::NodeFlags;
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, lhs_obs_of, make_safe_flags,
    operand_prediction_one,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ResultType};

/// Port of the `ValueBitNot` fixup + propagation for one bitnot node.
#[must_use]
pub fn predict_bitnot(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let _ = operand_prediction_one(result_type, profile);
    let obs = lhs_obs_of(profile);
    let number_kind = obs.saw_int32() || obs.saw_number();

    // Heap BigInt first (unaryArithShouldSpeculateHeapBigInt): a heap
    // BigInt result observed means the operand was a BigInt (~1n).
    if flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Number operand: Int32, Unchecked (~x = -x-1 cannot overflow Int32).
    if number_kind && !flags.may_have_non_numeric_result() && !flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::Unchecked,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        };
    }

    // Conservative fallback: generic value; ~ never concatenates strings.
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
