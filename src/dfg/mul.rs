// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_mul, makeSafe
//     ValueMul),DFGFixupPhase.cpp (ValueMul/ArithMul cases, fixupArithMul),
//     DFGPredictionPropagationPhase.cpp (ValueMul/ArithMul case),
//     DFGGraph.h (mulShouldSpeculateInt32, binaryArithShouldSpeculateInt52)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG multiply prediction for `op_mul`.
//!
//! `op_mul` shares the binary arith profile layout with add/sub, but its
//! fixup is stricter: `ValueMul` speculates heap BigInt first, then Int32
//! only when `mulShouldSpeculateInt32` holds — i.e. `canSpeculateInt32` AND
//! either no Int32 overflow was observed or the product is exact
//! (`mulProductIsExact`, a |mask| < 2^22 bound the original applies to bit
//! operations); `ArithMul` then uses `Arith::CheckOverflowAndNegativeZero`
//! (fixupArithMul). With no feedback the prediction stays conservative:
//! generic value, no Int32 speculation.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, add_speculation_mode,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes};

/// `Graph::mulShouldSpeculateInt32` (`DFGGraph.h`): Int32 multiply is allowed
/// when the binary arith Int32 speculation holds and either no Int32 overflow
/// was observed or the product is exact. Without constant operands the exact
/// case cannot be proven, so this reduces to "no Int32 overflow observed".
#[must_use]
pub fn mul_should_speculate_int32(
    flags: NodeFlags,
    operand_speculation: AddOperandSpeculation,
) -> bool {
    if operand_speculation == AddOperandSpeculation::DontSpeculateInt32 {
        return false;
    }
    !flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
}

/// Port of the `ValueMul`/`ArithMul` fixup + prediction propagation for
/// one multiply node. Same shape as `predict_add`, with mul's stricter
/// Int32 rule and `CheckOverflowAndNegativeZero` arith mode when Int32.
#[must_use]
pub fn predict_mul(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    let operand_speculation = add_speculation_mode(flags, preds, operand_types);

    // Heap BigInt first (`binaryArithShouldSpeculateHeapBigInt` in the
    // ValueMul fixup case).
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
            operand_speculation,
        };
    }

    // Int32 with the mul-specific rule: CheckOverflowAndNegativeZero mode
    // (fixupArithMul / the ValueMul fixupNode path). Like add/sub, a site
    // that observed Int32 overflow AND a double result cannot be proven
    // safe for Int32 without backward-propagated usage bits, so the
    // prediction widens to double.
    if flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
        && flags.may_have_double_result()
    {
        return double_prediction(preds, flags, operand_speculation);
    }
    if mul_should_speculate_int32(flags, operand_speculation) {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Both operands number-kind and no non-number/bigint result: double.
    if number_kind(lhs_obs_of(profile))
        && number_kind(rhs_obs_of(profile))
        && !flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
    {
        return double_prediction(preds, flags, operand_speculation);
    }

    // Conservative fallback (no feedback or mixed): generic value.
    let result = if flags.may_have_non_int_result()
        || preds.lhs.intersects(SpeculatedType::BYTECODE_DOUBLE)
        || preds.rhs.intersects(SpeculatedType::BYTECODE_DOUBLE)
    {
        SpeculatedType::from_bits(
            SpeculatedType::INT32_ONLY
                | SpeculatedType::BYTECODE_DOUBLE
                | SpeculatedType::STRING
                | SpeculatedType::HEAP_BIGINT,
        )
    } else {
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_NUMBER)
    };
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation,
    }
}

fn double_prediction(
    preds: super::predict::OperandPredictions,
    flags: NodeFlags,
    operand_speculation: AddOperandSpeculation,
) -> AddResultPrediction {
    let result = if !flags.may_have_non_numeric_result() && !flags.may_have_bigint_result() {
        SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs)
    } else {
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
    };
    AddResultPrediction {
        kind: ResultKind::Double,
        arith_mode: ArithMode::DoOverflow,
        result,
        flags,
        operand_speculation,
    }
}

fn number_kind(t: crate::baseline::ObservedType) -> bool {
    !t.is_empty() && (t.saw_int32() || t.saw_number())
}
