// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGGraph.h,DFGFixupPhase.cpp,
//     DFGPredictionPropagationPhase.cpp,DFGByteCodeParser.cpp,DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/bytecode/ArithProfile.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG subtraction speculation and result prediction for `op_sub`.
//!
//! `op_sub` shares its profile layout, node flags and result kinds with
//! `op_add`; the differences are the ones the pinned source makes explicit:
//!
//! - the parser emits `ArithSub`/`ValueSub` (`DFGByteCodeParser.cpp`
//!   `case op_sub`), and `makeSafe` merges the same result-behaviour flags;
//! - fixup runs the *same* `attemptToMakeIntegerAdd` integer decision on
//!   `ValueSub`/`ArithSub` (`DFGFixupPhase.cpp:240-267,554-562`), so Int32
//!   speculation, Int52 and the arith mode are shared with add — but
//!   `ValueSub` never becomes string concatenation or a heap BigInt *result*
//!   check the way `ValueAdd` does: subtraction on strings/booleans coerces
//!   to numbers via `ToNumber`, and BigInt operands throw unless both are
//!   BigInts (then `operationSubHeapBigInt`);
//! - prediction propagation (`DFGPredictionPropagationPhase.cpp` `ValueSub`
//!   case) still allows `SpecHeapBigInt`/`SpecBigInt` from operand predictions,
//!   but maps a non-numeric *result* observation to `SpecInt32Only |
//!   SpecBytecodeDouble`, never `SpecString`.

use super::predict::{
    AddOperandSpeculation, DfgError, OperandPredictions, ResultKind, SubResultPrediction,
    add_should_speculate_int52, add_speculation_mode, binary_arith_should_speculate_heap_bigint,
    lhs_obs_of, make_safe_flags, operand_predictions, pinned_profiles, rhs_obs_of,
};
use super::{ArithMode, NodeFlags, RareCaseProfilingSource, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ObservedType, OperandTypes};
use crate::bytecode::{Instruction, Value, Width, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode ID for `op_sub` (`Bytecodes.h`).
pub const OP_SUB: u8 = crate::baseline::OP_SUB;

/// One decoded `op_sub` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgSubSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Validated static operand types from the `operandTypes` operand.
    pub operand_types: OperandTypes,
    /// The prediction for this site.
    pub prediction: SubResultPrediction,
}

/// A lowered stream of `op_sub` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgSubPlan {
    pub sites: Vec<DfgSubSite>,
}

impl DfgSubPlan {
    /// Number of predicted `op_sub` sites.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sites.len()
    }

    /// Whether the plan is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }
}

/// Decode the shared binary-arith operand layout; `op_sub` has the same
/// five operands as `op_add`.
fn sub_operands(inst: Instruction<'_>) -> Result<(u32, OperandTypes), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(_dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(_lhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(_rhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Unsigned(profile_index) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let types_op = operands.next().ok_or_else(mismatch)?;
    let Value::OperandTypes { first, second } = types_op.value else {
        return Err(mismatch());
    };
    if operands.next().is_some() {
        return Err(mismatch());
    }
    if inst.width() == Width::Wide32 && (types_op.raw >> 16) != 0 {
        return Err(DfgError::InvalidOperandTypes {
            offset,
            raw: types_op.raw,
        });
    }
    let operand_types =
        OperandTypes::from_raw_pair(first, second).ok_or(DfgError::InvalidOperandTypes {
            offset,
            raw: types_op.raw,
        })?;
    Ok((profile_index, operand_types))
}

/// Port of the `ValueSub`/`ArithSub` fixup (`DFGFixupPhase.cpp`) and
/// prediction propagation (`DFGPredictionPropagationPhase.cpp`) for one
/// subtraction node.
///
/// Subtraction shares add's integer speculation (`attemptToMakeIntegerAdd` is
/// called verbatim for `ValueSub`/`ArithSub`) and its heap-BigInt operand
/// check, but it never concatenates strings: a `NonNumeric` result means the
/// operands were coerced through `ToNumber` (string minus number, boolean
/// minus number, null minus null, …), so the prediction is a number, not a
/// string.
#[must_use]
pub fn predict_sub(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> SubResultPrediction {
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    let mut operand_speculation = add_speculation_mode(flags, preds, operand_types);
    // Same conservative guard as add: with Int32 overflow and a double result
    // observed, the site cannot be proven safe for Int32 without
    // backward-propagated usage bits.
    if flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
        && flags.may_have_double_result()
    {
        operand_speculation = AddOperandSpeculation::DontSpeculateInt32;
    }

    // attemptToMakeIntegerAdd (shared with add): Int32 first.
    if operand_speculation != AddOperandSpeculation::DontSpeculateInt32 {
        return SubResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Int52 second (shared `addShouldSpeculateInt52`).
    if add_should_speculate_int52(flags, preds, profile) {
        return SubResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation,
        };
    }

    // Heap BigInt subtraction: both operands BigInt (`operationSubHeapBigInt`).
    if flags.may_have_bigint_result()
        && (binary_arith_should_speculate_heap_bigint(preds) || operands_all_bigint(preds, profile))
    {
        return SubResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation,
        };
    }

    // Both operands number-kind (Int32 or double observed, no non-number seen
    // on the result side): the propagation predicts a number result —
    // double, because Int32 was ruled out above. Subtraction of two
    // non-number operands coerces to NaN (a number), so unlike add this
    // branch also covers the all-non-number case.
    if operand_number_kind(lhs_obs_of(profile))
        && operand_number_kind(rhs_obs_of(profile))
        && !flags.may_have_bigint_result()
    {
        return SubResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs),
            flags,
            operand_speculation,
        };
    }
    // `ValueSub` propagation catch-all (`DFGPredictionPropagationPhase.cpp`
    // ValueSub case): when the operands are not a clean number pair, the
    // result is `SpecInt32Only | SpecBytecodeDouble` — or, if a double result
    // was observed, a plain double — never `SpecString`, because
    // subtraction coerces through ToNumber instead of concatenating.
    if flags.may_have_non_numeric_result() || flags.may_have_double_result() {
        let result = if flags.may_have_double_result() {
            SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
        } else {
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE)
        };
        return SubResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result,
            flags,
            operand_speculation,
        };
    }
    if !profile.is_some_and(|p| {
        p.lhs_observed_type().saw_non_number() || p.rhs_observed_type().saw_non_number()
    }) && preds.lhs.is_full_number_or_boolean()
        && preds.rhs.is_full_number_or_boolean()
    {
        return SubResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs),
            flags,
            operand_speculation,
        };
    }

    // Generic path: `ValueSub` with untyped operands (`operationValueSub`).
    // The result is always a number or a thrown TypeError for mixed
    // BigInt/number, so the prediction is number-or-BigInt, never string.
    let result = if flags.may_have_bigint_result() {
        SpeculatedType::from_bits(
            SpeculatedType::INT32_ONLY
                | SpeculatedType::BYTECODE_DOUBLE
                | SpeculatedType::HEAP_BIGINT,
        )
    } else {
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY | SpeculatedType::BYTECODE_DOUBLE)
    };
    SubResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation,
    }
}

fn operand_number_kind(t: ObservedType) -> bool {
    !t.is_empty() && (t.saw_int32() || t.saw_number())
}

fn operands_all_bigint(preds: OperandPredictions, profile: Option<BinaryArithProfile>) -> bool {
    let (lhs, rhs) = match profile {
        Some(p) => (p.lhs_observed_type(), p.rhs_observed_type()),
        None => (ObservedType::EMPTY, ObservedType::EMPTY),
    };
    let non_number = |t: ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    non_number(lhs)
        && non_number(rhs)
        && preds.lhs.intersects(SpeculatedType::HEAP_BIGINT)
        && preds.rhs.intersects(SpeculatedType::HEAP_BIGINT)
}

/// Lower one decoded `op_sub` instruction into a predicted site.
pub fn lower_sub_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgSubSite, DfgError> {
    let offset = inst.offset();
    if inst.opcode().id != OP_SUB {
        return Err(DfgError::SchemaMismatch {
            offset,
            opcode: inst.opcode(),
        });
    }
    let (profile_index, operand_types) = sub_operands(inst)?;
    let profile =
        profiles
            .get(profile_index as usize)
            .copied()
            .ok_or(DfgError::ProfileOutOfRange {
                offset,
                profile_index,
                len: profiles.len(),
            })?;
    let prediction = predict_sub(operand_types, Some(profile), NodeFlags::empty());
    Ok(DfgSubSite {
        offset,
        profile_index,
        operand_types,
        prediction,
    })
}

/// Lower every `op_sub` in a bytecode stream.
pub fn lower_stream_subs(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgSubPlan, DfgError> {
    let mut sites = Vec::new();
    for item in instructions(stream) {
        let inst = item.map_err(|error| DfgError::Decode {
            offset: sites.len(),
            error,
        })?;
        if inst.opcode().id == OP_SUB {
            sites.push(lower_sub_instruction(inst, profiles)?);
        }
    }
    Ok(DfgSubPlan { sites })
}

/// Lower every `op_sub` in a compiled block's stream using its real profile
/// table (`binaryArithProfileForBytecodeIndex` analogue).
pub fn lower_block_subs(block: &BlockView<'_>) -> Result<DfgSubPlan, DfgError> {
    lower_stream_subs(
        &block.bytecode().bytes,
        &pinned_profiles(block.arithmetic_profiles()),
    )
}

/// Lower every `op_sub` in a compiled [`Script`]'s entry stream.
pub fn lower_script_subs(script: &Script) -> Result<DfgSubPlan, DfgError> {
    lower_block_subs(&script.entry_block())
}

/// Lower every `op_sub` in a function's own bytecode stream.
pub fn lower_function_subs(
    code: &Bytecode,
    profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgSubPlan, DfgError> {
    lower_stream_subs(&code.bytes, &pinned_profiles(profiles))
}
