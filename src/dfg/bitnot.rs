// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_bitnot, makeSafe
//     ValueBitNot/ArithBitNot),DFGFixupPhase.cpp (ValueBitNot/ArithBitNot cases),
//     DFGPredictionPropagationPhase.cpp (ValueBitNot/ArithBitNot cases),
//     DFGBackwardsPropagationPhase.cpp (ValueBitNot/ArithBitNot cases),
//     DFGGraph.h (unaryArithShouldSpeculateHeapBigInt)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG bitwise-not (`~`) support for `op_bitnot`.
//!
//! `~x` is `-(ToInt32(x) + 1)` for numbers and booleans: the result is always
//! a 32-bit signed integer (`ArithBitNot`, `NodeResultInt32`,
//! `Arith::Unchecked`) — never `-0.0`, never a double, and never a string.
//! BigInt operands produce a heap BigInt result
//! (`unaryArithShouldSpeculateHeapBigInt`). With no feedback (or mixed
//! number/BigInt feedback) the prediction stays conservative `ResultKind::Value`
//! with only `SpecInt32Only` (and `SpecHeapBigInt` when observed).
//!
//! This engine's `BlockView` has no `UnaryArithProfile` table, so
//! compiled-block lowering marks `op_bitnot` explicitly as
//! [`ProfileSupport::UnsupportedUnaryProfile`] and never aliases binary slot `0`.

use super::node_flags::NodeFlags;
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, DfgError, ProfileSupport, ResultKind, lhs_obs_of,
    make_safe_unary_flags, operand_prediction_one, unary_arith_should_speculate_heap_bigint,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ResultType, VirtualRegister};
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode ID for `op_bitnot` (`Bytecodes.h`).
pub const OP_BITNOT: u8 = 193;

/// Default instruction-walk budget for `lower_stream_bitnots`.
pub const DEFAULT_BITNOT_INSTRUCTION_BUDGET: usize = 65_536;
/// Default matched-site budget for `lower_stream_bitnots`.
pub const DEFAULT_BITNOT_SITE_BUDGET: usize = 16_384;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_BITNOT as usize].id == OP_BITNOT);
    assert!(crate::bytecode::OPCODES[OP_BITNOT as usize].operands.len() == 3);
};

/// One decoded `op_bitnot` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgBitNotSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Operand register (`m_operand`).
    pub operand: i32,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Explicit profile-feedback availability for this site.
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of `op_bitnot` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgBitNotPlan {
    pub sites: Vec<DfgBitNotSite>,
}

impl DfgBitNotPlan {
    /// Number of predicted `op_bitnot` sites.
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

/// Decode `op_bitnot`: `dst: VirtualRegister` (writable), `operand: VirtualRegister`,
/// `profileIndex: Unsigned`, in narrow, wide16, and wide32 encodings.
fn bitnot_operands(inst: Instruction<'_>) -> Result<(i32, i32, u32), DfgError> {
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
    Ok((dst, operand, profile_index))
}

/// `DFGBackwardsPropagationPhase` (`case ValueBitNot: case ArithBitNot:`):
/// `~` truncates its numeric operand to Int32, so it sets `UsesAsInt` and
/// clears `UsesAsNumber`, `NeedsNegZero`, `NeedsNaNOrInfinity`, `UsesAsOther`,
/// and `PrefersArrayIndex`.
#[must_use]
pub fn bitnot_backward_flags(consumer_flags: NodeFlags) -> NodeFlags {
    let mut flags = consumer_flags.back_prop_flags();
    flags.merge(NodeFlags::BYTECODE_USES_AS_INT);
    flags.clear(
        NodeFlags::BYTECODE_USES_AS_NUMBER
            | NodeFlags::BYTECODE_NEEDS_NEG_ZERO
            | NodeFlags::BYTECODE_NEEDS_NAN_OR_INFINITY
            | NodeFlags::BYTECODE_USES_AS_OTHER
            | NodeFlags::BYTECODE_PREFERS_ARRAY_INDEX,
    );
    flags
}

/// Port of the `ValueBitNot`/`ArithBitNot` fixup + propagation for one bitnot node.
#[must_use]
pub fn predict_bitnot(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_unary_flags(profile);
    flags.merge(usage.bits());

    let operand_pred = operand_prediction_one(result_type, profile);
    let obs = lhs_obs_of(profile);
    let number_kind = obs.saw_int32() || obs.saw_number();
    let saw_non_number = obs.saw_non_number();
    let mixed = number_kind && saw_non_number;

    // Heap BigInt first (`unaryArithShouldSpeculateHeapBigInt`): never taken
    // on a mixed number+BigInt site.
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

    // Clean number or boolean operand: Int32, Unchecked (~x cannot overflow
    // Int32 and never produces -0.0 or double).
    let numeric_operand = !saw_non_number
        && (number_kind
            || result_type.definitely_is_number()
            || result_type.definitely_is_boolean());
    if numeric_operand && !flags.may_have_non_numeric_result() && !flags.may_have_bigint_result() {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::Unchecked,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        };
    }

    // Conservative `ValueBitNot` catch-all (`DFGPredictionPropagationPhase.cpp:244-248`):
    // `~` NEVER produces a double and NEVER concatenates strings.
    let result = if flags.may_have_bigint_result() {
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY | SpeculatedType::HEAP_BIGINT)
    } else {
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
    };
    AddResultPrediction {
        kind: ResultKind::Value,
        arith_mode: ArithMode::NotSet,
        result,
        flags,
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }
}

/// Lower one decoded `op_bitnot` instruction into a predicted site.
pub fn lower_bitnot_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgBitNotSite, DfgError> {
    let offset = inst.offset();
    if inst.opcode().id != OP_BITNOT {
        return Err(DfgError::SchemaMismatch {
            offset,
            opcode: inst.opcode(),
        });
    }
    let (dst, operand, profile_index) = bitnot_operands(inst)?;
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
    let prediction = predict_bitnot(ResultType::unknown(), profile, NodeFlags::empty());
    Ok(DfgBitNotSite {
        offset,
        dst,
        operand,
        profile_index,
        profile_support,
        prediction,
    })
}

/// Lower every `op_bitnot` in a bytecode stream under explicit instruction and
/// site budgets.
pub fn lower_stream_bitnots_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgBitNotPlan, DfgError> {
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
        if inst.opcode().id == OP_BITNOT {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_bitnot_instruction(inst, profiles)?);
        }
    }
    Ok(DfgBitNotPlan { sites })
}

/// Lower every `op_bitnot` in a bytecode stream using default budgets.
pub fn lower_stream_bitnots(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgBitNotPlan, DfgError> {
    lower_stream_bitnots_with_budget(
        stream,
        profiles,
        DEFAULT_BITNOT_INSTRUCTION_BUDGET,
        DEFAULT_BITNOT_SITE_BUDGET,
    )
}

/// Lower every `op_bitnot` in a compiled block's stream.
///
/// Unary profile feedback is explicitly unsupported on `BlockView` so
/// `op_bitnot` never aliases a binary op's `BinaryArithProfile` slot `0`.
pub fn lower_block_bitnots(block: &BlockView<'_>) -> Result<DfgBitNotPlan, DfgError> {
    lower_stream_bitnots(&block.bytecode().bytes, &[])
}

/// Lower every `op_bitnot` in a compiled [`Script`]'s entry stream.
pub fn lower_script_bitnots(script: &Script) -> Result<DfgBitNotPlan, DfgError> {
    lower_block_bitnots(&script.entry_block())
}

/// Lower every `op_bitnot` in a function's own bytecode stream.
pub fn lower_function_bitnots(
    code: &Bytecode,
    _profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgBitNotPlan, DfgError> {
    lower_stream_bitnots(&code.bytes, &[])
}
