// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_negate, makeSafe
//     ValueNegate/UnaryArithProfile),DFGFixupPhase.cpp (ValueNegate/ArithNegate
//     cases),DFGPredictionPropagationPhase.cpp (ValueNegate/ArithNegate case),
//     DFGGraph.h (unaryArithShouldSpeculateInt52)}
//   Source/JavaScriptCore/bytecode/ArithProfile.h (UnaryArithProfile)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG unary negation prediction for `op_negate`.
//!
//! `op_negate` parses to `ArithNegate`/`ValueNegate` with a UnaryArithProfile
//! (`DFGByteCodeParser.cpp` makeSafe reads `unaryArithProfileForBytecodeIndex`).
//! The fixup order (ValueNegate case): Int32 (`canSpeculateInt32`) with
//! `Arith::CheckOverflowAndNegativeZero` — negating INT32_MIN overflows and
//! negating +0 gives -0, so both checks matter — then Int52
//! (`unaryArithShouldSpeculateInt52`), then double. This engine's emitter
//! gives op_negate a binary-profile slot with `resultType` rather than a
//! UnaryArithProfile, so the port reads the same BinaryArithProfile and treats
//! its observed results as the unary observations. No feedback -> conservative
//! generic value.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind, lhs_obs_of, make_safe_flags,
    operand_prediction_one,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes, ResultType};

/// `Graph::unaryArithShouldSpeculateInt52` (`DFGGraph.h`): the operand
/// speculates Int52, the node can speculate Int52, and no Int52 overflow was
/// observed.
#[must_use]
pub fn unary_should_speculate_int52(flags: NodeFlags, operand_ok: bool) -> bool {
    operand_ok
        && flags.can_speculate_int52(RareCaseProfilingSource::AllRareCases)
        && !flags.node_may_overflow_int52(RareCaseProfilingSource::AllRareCases)
}

/// Port of the `ValueNegate`/`ArithNegate` fixup + propagation for one
/// negate node. `observed_results` carries the UnaryArithProfile's observed
/// results in this engine's layout (stored in the binary profile slot's result
/// bits); `None` means no feedback.
#[must_use]
pub fn predict_negate(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let operand_types = OperandTypes::new(result_type, ResultType::unknown());
    let operand_pred = operand_prediction_one(operand_types.first, profile);
    let number_kind = lhs_obs_of(profile).saw_int32() || lhs_obs_of(profile).saw_number();
    let saw_non_number = profile.is_some_and(|p| p.lhs_observed_type().saw_non_number());

    // Heap BigInt first: -1n is a heap BigInt result (ValueNegate can produce
    // one when the operand is a BigInt).
    if flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Int32: CheckOverflowAndNegativeZero (INT32_MIN overflow, -0 from +0).
    let operand_speculation = if number_kind
        && !saw_non_number
        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
        && !flags.may_have_double_result()
    {
        AddOperandSpeculation::SpeculateInt32
    } else {
        AddOperandSpeculation::DontSpeculateInt32
    };
    if operand_speculation != AddOperandSpeculation::DontSpeculateInt32 {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Int52 (unaryArithShouldSpeculateInt52).
    if unary_should_speculate_int52(flags, operand_pred.intersects(SpeculatedType::INT52_ANY)) {
        return AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation,
        };
    }

    // Double when the operand is a non-cell/non-bigint number and a double
    // result was observed (-0, fraction, NaN, overflow of INT32_MIN).
    if number_kind && flags.may_have_double_result() && !flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE),
            flags,
            operand_speculation,
        };
    }

    // Conservative fallback (no feedback / mixed): generic value.
    let result = if flags.may_have_non_int_result() {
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
