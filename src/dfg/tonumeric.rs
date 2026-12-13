// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_to_numeric,
//     makeSafe ToNumeric),DFGFixupPhase.cpp (ToNumeric case,
//     fixupToNumberOrToNumericOrCallNumberConstructor),
//     DFGPredictionPropagationPhase.cpp (ToNumeric case)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG `ToNumeric` prediction for `op_to_numeric`.
//!
//! `op_to_numeric` lowers a `ToNumeric` node (`NodeResultJS |
//! NodeMustGenerate`) — always effectful (the operand's valueOf/toString can
//! run user code, and a Symbol operand throws). Result prediction per the
//! pinned propagation: full number-or-boolean operand → Int32/Int52/double
//! per the unary arith rules; BigInt operand → heap BigInt (ToNumeric can
//! return a BigInt when fed one); otherwise number-or-BigInt JS value.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, lhs_obs_of, make_safe_flags,
    operand_prediction_one,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ResultType};

/// Port of the `ToNumeric` propagation for one op_to_numeric node.
#[must_use]
pub fn predict_to_numeric(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let operand_pred = operand_prediction_one(result_type, profile);
    let obs = lhs_obs_of(profile);
    let number_kind = obs.saw_int32() || obs.saw_number();
    let non_number = obs.saw_non_number();
    // Mixed feedback (number AND non-number seen on the operand) is not a
    // clean number operand: the pinned isFullNumberOrBoolean... check fails
    // and the propagation falls to the catch-all branch, so stay generic.
    let mixed = number_kind && non_number;
    // unaryArithShouldSpeculateHeapBigInt: operand speculates heap BigInt, or
    // the heap-BigInt result was observed and the operand is not mixed.
    let bigint_operand =
        (non_number && !number_kind && operand_pred.intersects(SpeculatedType::HEAP_BIGINT))
            || (flags.may_have_bigint_result() && !mixed);

    // BigInt operand -> heap BigInt result (ToNumeric returns the BigInt).
    if bigint_operand {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Number-kind operand (not mixed, no non-numeric result): Int32 when only
    // Int32 seen and no double result; double when a double result was
    // observed (fraction/NaN). Mixed or non-number operands fall through.
    if number_kind && !mixed && !flags.may_have_non_numeric_result() {
        if flags.may_have_double_result() {
            return AddResultPrediction {
                kind: ResultKind::Double,
                arith_mode: ArithMode::DoOverflow,
                result: SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE),
                flags,
                operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
            };
        }
        if obs.is_only_int32() && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases) {
            return AddResultPrediction {
                kind: ResultKind::Int32Checked,
                arith_mode: ArithMode::CheckOverflow,
                result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                flags,
                operand_speculation: AddOperandSpeculation::SpeculateInt32,
            };
        }
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Conservative fallback: mixed/non-number operand, or no feedback.
    // ToNumeric yields a number or a BigInt and may throw on a Symbol —
    // generic value; per the pinned catch-all this is Int32|double, plus
    // SpecBigInt whenever a BigInt result was observed (the catch-all does not
    // distinguish mixed operands for the SpecBigInt bit).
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
