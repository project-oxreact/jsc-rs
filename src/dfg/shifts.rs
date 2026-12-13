// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_lshift/op_rshift/
//     op_urshift/op_unsigned, makeSafe ValueBit*Shift/UInt32ToNumber),
//     DFGFixupPhase.cpp (ValueBitLShift/RShift, ValueBitURShift,
//     UInt32ToNumber cases),DFGPredictionPropagationPhase.cpp
//     (ValueBit*LShift/RShift/URShift cases)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG shift (`<<`, `>>`, `>>>`) prediction for the straight-line graph.
//!
//! All three shifts truncate both operands with ToInt32 and mask the count to
//! `count & 31` (`ValueBitLShift` etc. fixup to `ArithBit*Shift` with
//! `NodeResultInt32`, `Arith::Unchecked`): the result is always a 32-bit int,
//! never -0, never a double. `>>>` additionally appends `op_unsigned`
//! (`UInt32ToNumber`) which reinterprets the bits as unsigned —
//! `CheckOverflow` when the result can be truncated, `DoOverflow`/Int52
//! otherwise. BigInt shift operands produce a heap BigInt result
//! (`>>>` rejects BigInt at runtime). No feedback -> conservative generic
//! value.

use super::node_flags::NodeFlags;
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, ResultKind,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes};

/// Which shift operator this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShiftOp {
    /// `<<` (signed, result Int32).
    LShift,
    /// `>>` (arithmetic/signed, result Int32).
    RShift,
    /// `>>>` (unsigned; followed by op_unsigned in the bytecode).
    URShift,
}

/// Port of the `ValueBitLShift`/`ValueBitRShift`/`ValueBitURShift` fixup +
/// propagation for one shift node.
#[must_use]
pub fn predict_shift(
    _op: ShiftOp,
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);

    // Heap BigInt shift operands (>>> rejects BigInt at runtime; << and >>
    // produce a BigInt result).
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

    // Both operands number-kind: Int32 unchecked (count masking makes the
    // result always a 32-bit int; >>>'s op_unsigned widens unsigned).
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

    // Conservative fallback: generic value; shifts never concatenate strings.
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

/// Whether `op` is the unsigned shift (whose result goes through
/// `op_unsigned`/`UInt32ToNumber`).
#[must_use]
pub const fn is_unsigned(op: ShiftOp) -> bool {
    matches!(op, ShiftOp::URShift)
}
