// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_to_number,
//     makeSafe ToNumber),DFGFixupPhase.cpp (ToNumber case,
//     fixupToNumberOrToNumericOrCallNumberConstructor),
//     DFGPredictionPropagationPhase.cpp (ToNumber case)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG `ToNumber` prediction for `op_to_number`.
//!
//! `op_to_number` lowers a `ToNumber` node (`NodeResultJS | NodeMustGenerate`)
//! — it is always effectful because the operand's `valueOf`/`toString` can
//! run user code. Result prediction per the pinned propagation: full
//! number-or-boolean operand → Int32/Int52/double per the unary arith rules,
//! otherwise a number-or-BigInt-ish JS value. This engine's profile slot for
//! op_to_number records the operand kind and observed result bits, reused
//! here like the UnaryArithProfile in the original.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, lhs_obs_of, make_safe_flags,
    operand_prediction_one,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ResultType};

/// Port of the `ToNumber` fixup + propagation for one op_to_number node.
#[must_use]
pub fn predict_to_number(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let operand_pred = operand_prediction_one(result_type, profile);
    let obs = lhs_obs_of(profile);
    let number_kind = obs.saw_int32() || obs.saw_number();
    let non_number = obs.saw_non_number() && !number_kind;

    // BigInt result observed: ToNumber on a BigInt throws, but when the
    // profile marks a heap BigInt result the operand was BigInt-ish — the
    // prediction is conservative value either way (the throw is a side
    // effect the graph keeps via MustGenerate).
    if flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Number-kind operand: fold toward Int32 when the profile saw only Int32
    // and no double result was observed; double when a double result was seen.
    if number_kind && !flags.may_have_non_numeric_result() {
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

    // Conservative fallback (non-number operand or no feedback): the result is
    // a number (ToNumber always yields a Number) or a thrown TypeError —
    // generic JS value.
    let _ = (non_number, operand_pred);
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result: SpeculatedType::from_bits(
            SpeculatedType::BYTECODE_NUMBER | SpeculatedType::HEAP_BIGINT,
        ),
        flags,
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }
}
