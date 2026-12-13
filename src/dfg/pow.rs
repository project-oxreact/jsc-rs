// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_pow),
//     DFGFixupPhase.cpp (ValuePow/ArithPow cases, fixupArithPow),
//     DFGPredictionPropagationPhase.cpp (ValuePow/ArithPow cases),
//     DFGAbstractInterpreterInlines.h (ValuePow/ArithPow cases),
//     DFGConstantFoldingPhase.cpp (ValuePow case),
//     DFGSpeculativeJIT.cpp (compileValuePow/compileArithPow),
//     DFGGraph.h (binaryArithShouldSpeculateHeapBigInt),
//     DFGNodeType.h (ValuePow/ArithPow node kinds)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG exponentiation support for `op_pow`.
//!
//! `op_pow` parses to `ArithPow` when both operands have a number-or-any-int
//! result and `ValuePow` otherwise (`DFGByteCodeParser.cpp` `case op_pow`,
//! which reads `m_lhs` first and `m_rhs` second — base first, exponent
//! second, the `lhs ** rhs` order). The distinction the pinned source makes
//! for pow:
//!
//! - fixup never runs an integer decision on `ValuePow`: heap-BigInt first
//!   (`binaryArithShouldSpeculateHeapBigInt`), then untyped
//!   (`shouldSpeculateUntypedForArithmetic`), and only otherwise it becomes
//!   `ArithPow` with a *double* result (`fixupArithPow` fixes the exponent as
//!   Int32-or-boolean when it can, both sides double otherwise) — pow has
//!   no Int32/Int52 checked result kind at all;
//! - prediction propagation for `ValuePow` allows
//!   `SpecHeapBigInt`/`SpecBigInt` from operand predictions, then
//!   `SpecBytecodeDouble` when both operands are full-number-or-boolean
//!   expecting defined, else `SpecBytecodeDouble | SpecBigInt`; `ArithPow`
//!   is always `SpecBytecodeDouble`;
//! - the abstract interpreter folds a `ValuePow` with two number constants
//!   through `operationMathPow`, and an `ArithPow` with a zero exponent folds
//!   to the constant `1` (`DFGAbstractInterpreterInlines.h` `ArithPow` case);
//!   a `ValuePow` in `HeapBigIntUse` with a constant non-negative BigInt
//!   exponent can drop `NodeMustGenerate`
//!   (`DFGConstantFoldingPhase.cpp` `ValuePow` case).
//!
//! This engine's bytecode schema gives `op_pow` three operands
//! (`dst, lhs, rhs`) and no `profileIndex`/`operandTypes` (like `op_mod`), so
//! the site prediction runs on the conservative no-feedback path with
//! unknown operand types — exactly the pinned `ValuePow` catch-all. The graph
//! still decodes the real operand order (`lhs ** rhs`, base first) and checks
//! the narrow/wide instruction schema.

use super::node_flags::NodeFlags;
use super::predict::{AddResultPrediction, DfgError, ResultKind};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{OperandTypes, ResultType};
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode ID for `op_pow` (`Bytecodes.h`).
pub const OP_POW: u8 = 159;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_POW as usize].id == OP_POW);
    assert!(crate::bytecode::OPCODES[OP_POW as usize].operands.len() == 3);
};

/// One decoded `op_pow` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgPowSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Base register (`m_lhs`), the first source operand.
    pub lhs: i32,
    /// Exponent register (`m_rhs`), the second source operand.
    pub rhs: i32,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of `op_pow` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgPowPlan {
    pub sites: Vec<DfgPowSite>,
}

impl DfgPowPlan {
    /// Number of predicted `op_pow` sites.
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

/// Decode the `op_pow` operand layout. Unlike the profiled arith ops,
/// `op_pow` has exactly three register operands (`dst, lhs, rhs`) and no
/// `profileIndex`/`operandTypes` (the schema entry is
/// `opcode!(159, op_pow, 1, dst, lhs, rhs)`), so any trailing operand byte is
/// a schema mismatch — including in `Width::Wide32`, where the decoded
/// registers are 32-bit but the operand count is unchanged.
fn pow_operands(inst: Instruction<'_>) -> Result<(i32, i32, i32), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    if operands.next().is_some() {
        return Err(mismatch());
    }
    Ok((dst, lhs, rhs))
}

/// Port of the `ValuePow`/`ArithPow` prediction for one exponentiation node.
///
/// `op_pow` carries no arith profile in this engine's schema, so the port
/// runs the pinned no-feedback `ValuePow` path: with unknown operand types
/// neither the heap-BigInt nor the untyped fixup branch can be proven, so
/// fixup would lower the node to `ArithPow` (`NodeResultDouble`); the
/// prediction propagation's `ValuePow` catch-all (`SpecBytecodeDouble |
/// SpecBigInt`) is the conservative result type, since a mixed BigInt/number
/// site throws and a BigInt**BigInt site returns a BigInt. When both operand
/// predictions are full number-or-boolean (the `ArithPow` case,
/// `NodeResultDouble`), the result is a plain `SpecBytecodeDouble`.
#[must_use]
pub fn predict_pow(
    operand_types: OperandTypes,
    profile: Option<crate::baseline::BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = super::predict::make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = super::predict::operand_predictions(operand_types, profile);
    let operand_speculation = super::predict::add_speculation_mode(flags, preds, operand_types);

    // Heap BigInt exponentiation (`binaryArithShouldSpeculateHeapBigInt` in
    // the ValuePow fixup and propagation cases): either operand definitely
    // heap BigInt with the other heap-BigInt-or-other, or both operands only
    // ever observed as non-numbers with a heap-BigInt result —
    // `operationPowHeapBigInt`.
    let non_number =
        |t: crate::baseline::ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    if flags.may_have_bigint_result()
        && (super::predict::binary_arith_should_speculate_heap_bigint(preds)
            || (non_number(super::predict::lhs_obs_of(profile))
                && non_number(super::predict::rhs_obs_of(profile))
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

    // Both operands full number-or-boolean expecting defined
    // (`isFullNumberOrBooleanSpeculationExpectingDefined` in the ValuePow
    // propagation case): the result is a bytecode double — this is the
    // `ArithPow` (`NodeResultDouble`) prediction.
    if preds.lhs.is_full_number_or_boolean_expecting_defined()
        && preds.rhs.is_full_number_or_boolean_expecting_defined()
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

    // Conservative `ValuePow` catch-all (`operationValuePow`): the result is
    // a bytecode double or a BigInt — never a string, since exponentiation
    // coerces through ToNumeric instead of concatenating.
    let result = if flags.may_have_bigint_result() {
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::HEAP_BIGINT)
    } else {
        SpeculatedType::from_bits(
            SpeculatedType::INT32_ONLY
                | SpeculatedType::BYTECODE_DOUBLE
                | SpeculatedType::HEAP_BIGINT,
        )
    };
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation,
    }
}

/// Lower one decoded `op_pow` instruction into a predicted site.
pub fn lower_pow_instruction(
    inst: Instruction<'_>,
    profiles: &[crate::baseline::BinaryArithProfile],
) -> Result<DfgPowSite, DfgError> {
    let offset = inst.offset();
    if inst.opcode().id != OP_POW {
        return Err(DfgError::SchemaMismatch {
            offset,
            opcode: inst.opcode(),
        });
    }
    let (dst, lhs, rhs) = pow_operands(inst)?;
    // `op_pow` has no profileIndex operand in this schema; the prediction is
    // the conservative no-feedback path (an empty profile slot, had one been
    // attached, decodes to the same observations). `profiles` is accepted so
    // the lowering signature matches the other arith ops and a future schema
    // with a profile slot plugs in unchanged.
    let _ = profiles;
    let operand_types = OperandTypes::new(ResultType::unknown(), ResultType::unknown());
    let prediction = predict_pow(operand_types, None, NodeFlags::empty());
    Ok(DfgPowSite {
        offset,
        dst,
        lhs,
        rhs,
        prediction,
    })
}

/// Lower every `op_pow` in a bytecode stream.
pub fn lower_stream_pows(
    stream: &[u8],
    profiles: &[crate::baseline::BinaryArithProfile],
) -> Result<DfgPowPlan, DfgError> {
    let mut sites = Vec::new();
    for item in instructions(stream) {
        let inst = item.map_err(|error| DfgError::Decode {
            offset: sites.len(),
            error,
        })?;
        if inst.opcode().id == OP_POW {
            sites.push(lower_pow_instruction(inst, profiles)?);
        }
    }
    Ok(DfgPowPlan { sites })
}

/// Lower every `op_pow` in a compiled block's stream.
pub fn lower_block_pows(block: &BlockView<'_>) -> Result<DfgPowPlan, DfgError> {
    lower_stream_pows(
        &block.bytecode().bytes,
        &super::predict::pinned_profiles(block.arithmetic_profiles()),
    )
}

/// Lower every `op_pow` in a compiled [`Script`]'s entry stream.
pub fn lower_script_pows(script: &Script) -> Result<DfgPowPlan, DfgError> {
    lower_block_pows(&script.entry_block())
}

/// Lower every `op_pow` in a function's own bytecode stream.
pub fn lower_function_pows(
    code: &Bytecode,
    profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgPowPlan, DfgError> {
    lower_stream_pows(&code.bytes, &super::predict::pinned_profiles(profiles))
}
