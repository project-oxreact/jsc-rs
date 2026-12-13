// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_bitand/op_bitor/
//     op_bitxor, makeSafe ValueBit*),DFGFixupPhase.cpp (ValueBitAnd/Or/Xor
//     cases),DFGPredictionPropagationPhase.cpp (ValueBitAnd/Or/Xor cases),
//     DFGBackwardsPropagationPhase.cpp (ValueBitAnd/Or/Xor cases),
//     DFGGraph.h (binaryArithShouldSpeculateHeapBigInt)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG bitwise-and/or/xor support for `op_bitand`/`op_bitor`/`op_bitxor`.
//!
//! Per pinned WebKit (`DFGFixupPhase.cpp`, `DFGPredictionPropagationPhase.cpp`):
//! - Heap BigInt operands first (`binaryArithShouldSpeculateHeapBigInt`, only
//!   when neither side is mixed with numbers);
//! - Clean number/boolean operands on both sides lower to `ArithBitAnd`/`Or`/
//!   `Xor` with `NodeResultInt32` and `Arith::Unchecked` (ToInt32 truncation
//!   cannot overflow Int32 and never produces `-0.0`, double, or string);
//! - Mixed or unprofiled operands stay conservative `ResultKind::Value` with
//!   `SpecInt32Only` (plus `SpecHeapBigInt` when observed), never
//!   `SpecBytecodeDouble` and never `SpecString`.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, DfgError, ProfileSupport, ResultKind,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags, operand_predictions,
    rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes, VirtualRegister};
use crate::bytecode::{Instruction, Value, Width, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode IDs for binary bitwise ops (`Bytecodes.h`).
pub const OP_BITAND: u8 = 165;
pub const OP_BITOR: u8 = 166;
pub const OP_BITXOR: u8 = 167;

/// Default instruction-walk budget for `lower_stream_bitwises`.
pub const DEFAULT_BITWISE_INSTRUCTION_BUDGET: usize = 65_536;
/// Default matched-site budget for `lower_stream_bitwises`.
pub const DEFAULT_BITWISE_SITE_BUDGET: usize = 16_384;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_BITAND as usize].id == OP_BITAND);
    assert!(crate::bytecode::OPCODES[OP_BITAND as usize].operands.len() == 5);
    assert!(crate::bytecode::OPCODES[OP_BITOR as usize].id == OP_BITOR);
    assert!(crate::bytecode::OPCODES[OP_BITOR as usize].operands.len() == 5);
    assert!(crate::bytecode::OPCODES[OP_BITXOR as usize].id == OP_BITXOR);
    assert!(crate::bytecode::OPCODES[OP_BITXOR as usize].operands.len() == 5);
};

/// Which bitwise operator this is (`ValueBitAnd`/`ValueBitOr`/`ValueBitXor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BitOp {
    And,
    Or,
    Xor,
}

impl BitOp {
    /// Pinned opcode ID for this bitwise operator.
    #[must_use]
    pub const fn opcode_id(self) -> u8 {
        match self {
            Self::And => OP_BITAND,
            Self::Or => OP_BITOR,
            Self::Xor => OP_BITXOR,
        }
    }
}

/// One decoded `op_bitand`/`op_bitor`/`op_bitxor` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgBitwiseSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Which bitwise operator.
    pub op: BitOp,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Left operand register (`m_lhs`).
    pub lhs: i32,
    /// Right operand register (`m_rhs`).
    pub rhs: i32,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Validated static `operandTypes` operand.
    pub operand_types: OperandTypes,
    /// Explicit profile-feedback availability (always `BinaryProfile`).
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of binary bitwise sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgBitwisePlan {
    pub sites: Vec<DfgBitwiseSite>,
}

impl DfgBitwisePlan {
    /// Number of predicted bitwise sites.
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

/// Decode `op_bitand`/`op_bitor`/`op_bitxor`: `dst` (writable), `lhs`, `rhs`,
/// `profileIndex`, `operandTypes` (strictly validated across narrow, Wide16,
/// and Wide32).
fn bitwise_operands(inst: Instruction<'_>) -> Result<(i32, i32, i32, u32, OperandTypes), DfgError> {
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
    match VirtualRegister::from_offset(dst) {
        Some(VirtualRegister::Local(_) | VirtualRegister::Argument(_)) => {}
        Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
    }
    if VirtualRegister::from_offset(lhs).is_none() || VirtualRegister::from_offset(rhs).is_none() {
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
    Ok((dst, lhs, rhs, profile_index, operand_types))
}

/// `DFGBackwardsPropagationPhase` (`case ValueBitAnd/Or/Xor: case ArithBitAnd/Or/Xor:`):
/// bitwise operations truncate numeric operands via ToInt32, setting
/// `UsesAsInt` and clearing `UsesAsNumber`, `NeedsNegZero`,
/// `NeedsNaNOrInfinity`, `UsesAsOther`, and `PrefersArrayIndex`.
#[must_use]
pub fn bitwise_backward_flags(consumer_flags: NodeFlags) -> NodeFlags {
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

/// Port of the `ValueBitAnd/Or/Xor` fixup + propagation for one bitwise
/// node. Result is Int32-unchecked for clean number/boolean operands, heap
/// BigInt for BigInt operands, else conservative generic value (`SpecInt32Only`,
/// plus `SpecHeapBigInt` when observed — never double or string).
#[must_use]
pub fn predict_bitwise(
    op: BitOp,
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let _ = op;
    let mut flags = make_safe_flags(profile);
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    let lhs_obs = lhs_obs_of(profile);
    let rhs_obs = rhs_obs_of(profile);
    let is_clean_number_obs = |t: crate::baseline::ObservedType| {
        !t.is_empty() && (t.saw_int32() || t.saw_number()) && !t.saw_non_number()
    };
    let is_pure_non_number =
        |t: crate::baseline::ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    let any_number_obs =
        lhs_obs.saw_int32() || lhs_obs.saw_number() || rhs_obs.saw_int32() || rhs_obs.saw_number();

    // Heap BigInt first (`DFGFixupPhase.cpp:274-279`): never speculate BigInt
    // when either operand also saw numbers.
    if !any_number_obs
        && flags.may_have_bigint_result()
        && (binary_arith_should_speculate_heap_bigint(preds)
            || (is_pure_non_number(lhs_obs)
                && is_pure_non_number(rhs_obs)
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

    // Both operands clean number/boolean (no non-number observed on either side):
    // bit ops produce Int32 with Arith::Unchecked.
    let lhs_numeric = is_clean_number_obs(lhs_obs)
        || (lhs_obs.is_empty()
            && (operand_types.first.definitely_is_number()
                || operand_types.first.definitely_is_boolean()));
    let rhs_numeric = is_clean_number_obs(rhs_obs)
        || (rhs_obs.is_empty()
            && (operand_types.second.definitely_is_number()
                || operand_types.second.definitely_is_boolean()));
    if lhs_numeric
        && rhs_numeric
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

    // Conservative `ValueBit*` catch-all (`DFGPredictionPropagationPhase.cpp:223-228`):
    // bitwise ops NEVER produce a double and NEVER concatenate strings.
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

/// `Node::canSpeculateInt32` for bit ops is true when no BigInt result or
/// Int32 overflow flag is set.
#[must_use]
pub fn bitwise_speculates_int32(flags: NodeFlags) -> bool {
    !flags.may_have_bigint_result()
        && !flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
}

/// Lower one decoded `op_bitand`/`op_bitor`/`op_bitxor` instruction into a
/// predicted site.
pub fn lower_bitwise_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgBitwiseSite, DfgError> {
    let offset = inst.offset();
    let op = match inst.opcode().id {
        OP_BITAND => BitOp::And,
        OP_BITOR => BitOp::Or,
        OP_BITXOR => BitOp::Xor,
        _ => {
            return Err(DfgError::SchemaMismatch {
                offset,
                opcode: inst.opcode(),
            });
        }
    };
    let (dst, lhs, rhs, profile_index, operand_types) = bitwise_operands(inst)?;
    let profile =
        profiles
            .get(profile_index as usize)
            .copied()
            .ok_or(DfgError::ProfileOutOfRange {
                offset,
                profile_index,
                len: profiles.len(),
            })?;
    let prediction = predict_bitwise(op, operand_types, Some(profile), NodeFlags::empty());
    Ok(DfgBitwiseSite {
        offset,
        op,
        dst,
        lhs,
        rhs,
        profile_index,
        operand_types,
        profile_support: ProfileSupport::BinaryProfile {
            index: profile_index,
        },
        prediction,
    })
}

/// Lower every `op_bitand`/`op_bitor`/`op_bitxor` in a bytecode stream under
/// explicit instruction and site budgets.
pub fn lower_stream_bitwises_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgBitwisePlan, DfgError> {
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
        if matches!(inst.opcode().id, OP_BITAND | OP_BITOR | OP_BITXOR) {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_bitwise_instruction(inst, profiles)?);
        }
    }
    Ok(DfgBitwisePlan { sites })
}

/// Lower every `op_bitand`/`op_bitor`/`op_bitxor` in a bytecode stream using
/// default budgets.
pub fn lower_stream_bitwises(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgBitwisePlan, DfgError> {
    lower_stream_bitwises_with_budget(
        stream,
        profiles,
        DEFAULT_BITWISE_INSTRUCTION_BUDGET,
        DEFAULT_BITWISE_SITE_BUDGET,
    )
}

/// Lower every `op_bitand`/`op_bitor`/`op_bitxor` in a compiled block's stream.
pub fn lower_block_bitwises(block: &BlockView<'_>) -> Result<DfgBitwisePlan, DfgError> {
    lower_stream_bitwises(
        &block.bytecode().bytes,
        &super::predict::pinned_profiles(block.arithmetic_profiles()),
    )
}

/// Lower every `op_bitand`/`op_bitor`/`op_bitxor` in a compiled [`Script`]'s
/// entry stream.
pub fn lower_script_bitwises(script: &Script) -> Result<DfgBitwisePlan, DfgError> {
    lower_block_bitwises(&script.entry_block())
}

/// Lower every `op_bitand`/`op_bitor`/`op_bitxor` in a function's own bytecode
/// stream.
pub fn lower_function_bitwises(
    code: &Bytecode,
    profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgBitwisePlan, DfgError> {
    lower_stream_bitwises(&code.bytes, &super::predict::pinned_profiles(profiles))
}
