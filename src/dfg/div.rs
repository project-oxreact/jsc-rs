// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_div, makeDivSafe),
//     DFGFixupPhase.cpp (ValueDiv/ArithDiv cases, fixupArithDiv,
//     fixupArithDivInt32),DFGPredictionPropagationPhase.cpp (ValueDiv case)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG division result prediction for `op_div`.
//!
//! Division is the one binary arith op whose Int32 fast path *always* needs
//! both an overflow and a negative-zero check: `fixupArithDivInt32` sets
//! `Arith::CheckOverflowAndNegativeZero` on x86/ARM64 (the only division
//! overflow is INT32_MIN / -1, and 0/x or -0 results can be -0), and
//! `makeDivSafe` merges `NodeMayOverflowInt32InBaseline |
//! NodeMayNegZeroInBaseline` when the special fast case was taken. With no
//! feedback, or when overflow/negative-zero were observed, the prediction
//! falls back to a plain double (`fixupArithDiv`'s trailing
//! `fixDoubleOrBooleanEdge` + `NodeResultDouble`).

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, add_speculation_mode,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes};

/// Whether the Int32 division fast path applies
/// (`binaryArithShouldSpeculateInt32` + no overflow/neg-zero blockers).
/// Unlike add/sub/mul, division's Int32 mode is always
/// `CheckOverflowAndNegativeZero`, never bare `CheckOverflow`.
#[must_use]
pub fn div_should_speculate_int32(
    flags: NodeFlags,
    operand_speculation: AddOperandSpeculation,
) -> bool {
    if operand_speculation == AddOperandSpeculation::DontSpeculateInt32 {
        return false;
    }
    // `nodeCanSpeculateInt32` with AllRareCases covers both the baseline
    // overflow bit and the neg-zero bit: with either observed and the result
    // used as a number, Int32 is not sound. For division the port mirrors the
    // add/sub/mul guard — a site that observed a double result (fraction,
    // NaN, -0, overflow) widens to double, since no backward-propagated
    // usage bits are available to prove the result unobserved.
    if flags.may_have_double_result() {
        return false;
    }
    flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
}

/// Port of the `ValueDiv`/`ArithDiv` fixup + prediction propagation for one
/// division node, including `makeDivSafe`'s result-flag merging.
#[must_use]
pub fn predict_div(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    // `makeDivSafe`: the special arith fast case (non-integer result) merges
    // Int32-overflow-in-baseline and neg-zero-in-baseline. The interpreter
    // profile records non-integer results as double observations, which
    // makeSafe already merged; mirror the explicit baseline flag too.
    if profile
        .is_some_and(|p| p.took_special_fast_path() || p.observed_results().did_observe_double())
    {
        flags.merge(NodeFlags::MAY_NEG_ZERO_IN_BASELINE);
    }
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    let operand_speculation = add_speculation_mode(flags, preds, operand_types);

    // Heap BigInt first (ValueDiv fixup case).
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

    // Int32 division fast path: always CheckOverflowAndNegativeZero.
    if div_should_speculate_int32(flags, operand_speculation) {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Both operands number-kind, no non-numeric/bigint result: double.
    let number_kind =
        |t: crate::baseline::ObservedType| !t.is_empty() && (t.saw_int32() || t.saw_number());
    if number_kind(lhs_obs_of(profile))
        && number_kind(rhs_obs_of(profile))
        && !flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
    {
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs),
            flags,
            operand_speculation,
        };
    }

    // Conservative fallback: generic value, Int32|double number result.
    let result = if flags.may_have_non_int_result() {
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
        operand_speculation,
    }
}
