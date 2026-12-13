// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_negate, makeSafe
//     ValueNegate/ArithNegate/UnaryArithProfile),DFGFixupPhase.cpp
//     (ValueNegate/ArithNegate cases),DFGPredictionPropagationPhase.cpp
//     (ValueNegate/ArithNegate case),DFGBackwardsPropagationPhase.cpp
//     (ArithNegate case),DFGGraph.h (unaryArithShouldSpeculateInt52,
//     unaryArithShouldSpeculateHeapBigInt)}
//   Source/JavaScriptCore/bytecode/ArithProfile.h (UnaryArithProfile)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG unary negation support for `op_negate`.
//!
//! `op_negate` (`dst, operand, profileIndex, resultType`) parses to
//! `ArithNegate` when its operand has a number result and `ValueNegate`
//! otherwise (`DFGByteCodeParser.cpp`). In `makeSafe`, unary profiles merge
//! `NodeMayHaveDoubleResult` (when the arg saw a double or a double result was
//! observed), `NodeMayNegZeroInBaseline`, `NodeMayOverflowInt32InBaseline`,
//! `NodeMayOverflowInt52`, `NodeMayHaveNonNumericResult`, and
//! `NodeMayHaveHeapBigIntResult`.
//!
//! Fixup order (`DFGFixupPhase.cpp`):
//! - Int32 (`shouldSpeculateInt32OrBoolean && canSpeculateInt32`) with
//!   `Arith::CheckOverflowAndNegativeZero` — negating `INT32_MIN` overflows
//!   and negating `+0` yields `-0.0` (when the consumer ignores negative zero,
//!   `-0` does not block Int32 speculation);
//! - Int52 (`unaryArithShouldSpeculateInt52`) with
//!   `Arith::CheckOverflowAndNegativeZero`;
//! - Double (`ArithNegate` with `DoubleRepUse` and `Arith::NotSet` — double
//!   negation flips the sign bit and never overflows);
//! - Untyped `ValueNegate` (including `HeapBigInt` for `-1n`).
//!
//! This engine's `BlockView` has no `UnaryArithProfile` table (only
//! `BinaryArithProfile` slots for binary ops), so compiled-block lowering
//! explicitly marks `op_negate` with
//! [`ProfileSupport::UnsupportedUnaryProfile`] and runs the conservative
//! no-feedback path without ever aliasing binary slot `0`.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, DfgError, ProfileSupport, ResultKind, lhs_obs_of,
    make_safe_unary_flags, operand_prediction_one, unary_arith_should_speculate_heap_bigint,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes, ResultType, VirtualRegister};
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode ID for `op_negate` (`Bytecodes.h`).
pub const OP_NEGATE: u8 = 185;

/// Default instruction-walk budget for `lower_stream_negates`.
pub const DEFAULT_NEGATE_INSTRUCTION_BUDGET: usize = 65_536;
/// Default matched-site budget for `lower_stream_negates`.
pub const DEFAULT_NEGATE_SITE_BUDGET: usize = 16_384;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_NEGATE as usize].id == OP_NEGATE);
    assert!(crate::bytecode::OPCODES[OP_NEGATE as usize].operands.len() == 4);
};

/// One decoded `op_negate` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgNegateSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Operand register (`m_operand`).
    pub operand: i32,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Validated static `resultType` operand.
    pub result_type: ResultType,
    /// Explicit profile-feedback availability for this site.
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of `op_negate` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgNegatePlan {
    pub sites: Vec<DfgNegateSite>,
}

impl DfgNegatePlan {
    /// Number of predicted `op_negate` sites.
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

/// Decode `op_negate`: `dst: VirtualRegister` (writable), `operand: VirtualRegister`,
/// `profileIndex: Unsigned`, `resultType: ResultType` (7-bit domain, no upper garbage
/// bits in Wide16/Wide32).
fn negate_operands(inst: Instruction<'_>) -> Result<(i32, i32, u32, ResultType), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Unsigned(profile_index) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let rt_op = operands.next().ok_or_else(mismatch)?;
    let Value::Unsigned(_) = rt_op.value else {
        return Err(mismatch());
    };
    if operands.next().is_some() {
        return Err(mismatch());
    }
    match VirtualRegister::from_offset(dst) {
        Some(VirtualRegister::Local(_) | VirtualRegister::Argument(_)) => {}
        Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
    }
    if VirtualRegister::from_offset(operand).is_none() {
        return Err(mismatch());
    }
    if (rt_op.raw >> 8) != 0 {
        return Err(DfgError::InvalidOperandTypes {
            offset,
            raw: rt_op.raw,
        });
    }
    let result_type =
        ResultType::from_bits(rt_op.raw as u8).ok_or(DfgError::InvalidOperandTypes {
            offset,
            raw: rt_op.raw,
        })?;
    Ok((dst, operand, profile_index, result_type))
}

/// `DFGBackwardsPropagationPhase` (`case ArithNegate:`): negation clears
/// `NodeBytecodeUsesAsOther` and forwards all other consumer usage bits
/// (including `NodeBytecodeNeedsNegZero` and `NodeBytecodeUsesAsNumber`).
#[must_use]
pub fn negate_backward_flags(consumer_flags: NodeFlags) -> NodeFlags {
    let mut flags = consumer_flags.back_prop_flags();
    flags.clear(NodeFlags::BYTECODE_USES_AS_OTHER);
    flags
}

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
/// negate node. `profile` carries unary observations in the shared
/// `BinaryArithProfile` layout (LHS = operand, result bits = observed results);
/// `None` means no feedback.
#[must_use]
pub fn predict_negate(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_unary_flags(profile);
    flags.merge(usage.bits());

    let operand_types = OperandTypes::new(result_type, ResultType::unknown());
    let operand_pred = operand_prediction_one(operand_types.first, profile);
    let obs = lhs_obs_of(profile);
    let number_kind = obs.saw_int32() || obs.saw_number();
    let saw_non_number = obs.saw_non_number();
    let mixed = number_kind && saw_non_number;

    // Heap BigInt first (when not mixed with numbers): -1n produces a heap BigInt.
    if !mixed
        && (unary_arith_should_speculate_heap_bigint(operand_pred)
            || (flags.may_have_bigint_result() && !result_type.definitely_is_number()))
    {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Int32: CheckOverflowAndNegativeZero (INT32_MIN overflow, -0 from +0).
    // When the only double observation was -0.0 and the consumer explicitly
    // truncates to int32 (ignoring negative zero), Int32 speculation remains
    // sound with CheckOverflow.
    let ignorable_neg_zero_only = flags.node_may_neg_zero(RareCaseProfilingSource::AllRareCases)
        && !flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
        && !obs.saw_number()
        && !profile.is_some_and(|p| p.observed_results().did_observe_non_neg_zero_double())
        && flags.bytecode_can_ignore_negative_zero()
        && (usage.bits() & NodeFlags::BYTECODE_USES_AS_INT != 0);
    let int32_operand = (number_kind && !saw_non_number)
        || (profile.is_none()
            && (result_type.definitely_is_boolean()
                || (result_type.definitely_is_number() && result_type.is_int32())));
    let int32_allowed = int32_operand
        && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
        && (!flags.may_have_double_result() || ignorable_neg_zero_only);
    if int32_allowed {
        let arith_mode = if ignorable_neg_zero_only {
            ArithMode::CheckOverflow
        } else {
            ArithMode::CheckOverflowAndNegativeZero
        };
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        };
    }

    // Int52 (`unaryArithShouldSpeculateInt52`): CheckOverflowAndNegativeZero.
    if !mixed
        && unary_should_speculate_int52(flags, operand_pred.intersects(SpeculatedType::INT52_ANY))
    {
        return AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflowAndNegativeZero,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Double (`ArithNegate` with `DoubleRepUse`): clean number/boolean operand
    // that could not take Int32/Int52 (-0, fraction, NaN, INT32_MIN overflow).
    // Double negation never overflows, so arith_mode is NotSet.
    if !mixed
        && !saw_non_number
        && !flags.may_have_bigint_result()
        && (number_kind || result_type.definitely_is_number())
    {
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Conservative `ValueNegate` catch-all (`DFGPredictionPropagationPhase.cpp:443-449`):
    // unary negation coerces through ToNumeric and NEVER yields a string.
    let mut result = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
    if flags.may_have_double_result() || profile.is_none() {
        result = result.union(SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE));
    }
    if flags.may_have_bigint_result() {
        result = result.union(SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT));
    }
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }
}

/// Lower one decoded `op_negate` instruction into a predicted site.
///
/// When `profiles` is empty, the site explicitly records
/// [`ProfileSupport::UnsupportedUnaryProfile`] and runs the conservative
/// no-feedback path. When a non-empty synthetic unary profile table is
/// supplied, `profileIndex` is bounds-checked and recorded as
/// [`ProfileSupport::SyntheticUnaryProfile`].
pub fn lower_negate_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgNegateSite, DfgError> {
    let offset = inst.offset();
    if inst.opcode().id != OP_NEGATE {
        return Err(DfgError::SchemaMismatch {
            offset,
            opcode: inst.opcode(),
        });
    }
    let (dst, operand, profile_index, result_type) = negate_operands(inst)?;
    let (profile, profile_support) =
        if profiles.is_empty() {
            (
                None,
                ProfileSupport::UnsupportedUnaryProfile { profile_index },
            )
        } else {
            let p = profiles.get(profile_index as usize).copied().ok_or(
                DfgError::ProfileOutOfRange {
                    offset,
                    profile_index,
                    len: profiles.len(),
                },
            )?;
            (
                Some(p),
                ProfileSupport::SyntheticUnaryProfile { profile_index },
            )
        };
    let prediction = predict_negate(result_type, profile, NodeFlags::empty());
    Ok(DfgNegateSite {
        offset,
        dst,
        operand,
        profile_index,
        result_type,
        profile_support,
        prediction,
    })
}

/// Lower every `op_negate` in a bytecode stream under explicit instruction and
/// site budgets.
pub fn lower_stream_negates_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgNegatePlan, DfgError> {
    let mut sites = Vec::new();
    for (seen, item) in instructions(stream).enumerate() {
        if seen >= max_instructions {
            return Err(DfgError::BudgetExceeded {
                limit: max_instructions,
            });
        }
        let inst = item.map_err(|error| DfgError::Decode {
            offset: sites.len(),
            error,
        })?;
        if inst.opcode().id == OP_NEGATE {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_negate_instruction(inst, profiles)?);
        }
    }
    Ok(DfgNegatePlan { sites })
}

/// Lower every `op_negate` in a bytecode stream using default budgets.
pub fn lower_stream_negates(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgNegatePlan, DfgError> {
    lower_stream_negates_with_budget(
        stream,
        profiles,
        DEFAULT_NEGATE_INSTRUCTION_BUDGET,
        DEFAULT_NEGATE_SITE_BUDGET,
    )
}

/// Lower every `op_negate` in a compiled block's stream.
///
/// Unary profile feedback is explicitly unsupported on `BlockView` so
/// `op_negate` never aliases a binary op's `BinaryArithProfile` slot `0`.
pub fn lower_block_negates(block: &BlockView<'_>) -> Result<DfgNegatePlan, DfgError> {
    lower_stream_negates(&block.bytecode().bytes, &[])
}

/// Lower every `op_negate` in a compiled [`Script`]'s entry stream.
pub fn lower_script_negates(script: &Script) -> Result<DfgNegatePlan, DfgError> {
    lower_block_negates(&script.entry_block())
}

/// Lower every `op_negate` in a function's own bytecode stream.
pub fn lower_function_negates(
    code: &Bytecode,
    _profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgNegatePlan, DfgError> {
    lower_stream_negates(&code.bytes, &[])
}
