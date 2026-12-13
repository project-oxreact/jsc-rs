// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_mod, makeSafe
//     ValueMod),DFGFixupPhase.cpp (ValueMod/ArithMod cases, fixupArithDiv's
//     modShouldSpeculateInt52 branch),DFGPredictionPropagationPhase.cpp
//     (ValueMod case),DFGGraph.h (modShouldSpeculateInt52)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG remainder (`%`) result prediction for `op_mod`.
//!
//! `op_mod` shares the binary arith profile machinery with add/sub/mul/div,
//! but `ValueMod` is the one case where fixup reaches for Int52:
//! `fixupArithDiv` has a `(ArithMod || ValueMod) && modShouldSpeculateInt52`
//! branch that speculates Int52 with `CheckOverflowAndNegativeZero` when no
//! Int52 overflow or negative zero was observed. `modShouldSpeculateInt52`
//! is deliberately more relaxed than add's Int52 rule (double mod is costly).
//! With insufficient feedback the prediction stays conservative.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, add_speculation_mode,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ObservedType, OperandTypes};

/// `Graph::modShouldSpeculateInt52` (`DFGGraph.h`): Int52 mod is allowed when
/// neither Int52 overflow nor negative zero was observed and both operands
/// are integer-typed. More relaxed than add's Int52 rule.
#[must_use]
pub fn mod_should_speculate_int52(
    flags: NodeFlags,
    preds: super::predict::OperandPredictions,
    profile: Option<BinaryArithProfile>,
) -> bool {
    // With no profile at all, speculate nothing: the conservative fallback.
    let Some(profile) = profile else {
        return false;
    };
    if flags.node_may_overflow_int52(RareCaseProfilingSource::AllRareCases) {
        return false;
    }
    if flags.may_have_double_result() {
        // NegativeZero exit site: mod can produce -0 (e.g. -7 % 2), and a
        // fraction/NaN result also shows up as a double — either way Int52
        // would be unsound without usage bits we don't have.
        return false;
    }
    let non_number = |t: ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    if non_number(profile.lhs_observed_type()) || non_number(profile.rhs_observed_type()) {
        return false;
    }
    preds.lhs.intersects(SpeculatedType::INT_ANY_FORMAT)
        && preds.rhs.intersects(SpeculatedType::INT_ANY_FORMAT)
}

/// Port of the `ValueMod`/`ArithMod` fixup + prediction propagation for one
/// remainder node.
#[must_use]
pub fn predict_mod(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    let operand_speculation = add_speculation_mode(flags, preds, operand_types);

    // Heap BigInt first (ValueMod fixup case shares ValueDiv's).
    let non_number = |t: ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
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

    // Int32 mod (binaryArithShouldSpeculateInt32): CheckOverflowAndNegativeZero.
    if operand_speculation != AddOperandSpeculation::DontSpeculateInt32
        && !flags.may_have_double_result()
        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
    {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Int52 mod — the mod-specific relaxation (fixupArithDiv's
    // modShouldSpeculateInt52 branch): CheckOverflowAndNegativeZero with an
    // Int52 result.
    if mod_should_speculate_int52(flags, preds, profile) {
        return AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation,
        };
    }

    // Both operands number-kind, no non-numeric/bigint and no double result:
    // stays a number. With a double result observed (fraction, NaN, -0, zero
    // divisor -> NaN/Infinity), widen to double.
    let number_kind = |t: ObservedType| !t.is_empty() && (t.saw_int32() || t.saw_number());
    if number_kind(lhs_obs_of(profile))
        && number_kind(rhs_obs_of(profile))
        && !flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
    {
        let result = if flags.may_have_double_result() {
            SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
        } else {
            SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs)
        };
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result,
            flags,
            operand_speculation,
        };
    }

    // Conservative fallback: generic value, number-or-bigint result.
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
        operand_speculation,
    }
}
