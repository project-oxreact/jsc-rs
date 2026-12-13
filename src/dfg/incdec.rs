// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_inc/op_dec,
//     makeSafe Inc/Dec case),DFGFixupPhase.cpp (Inc/Dec case),DFGPredictionPropagationPhase.cpp
//     (Inc/Dec cases),DFGBackwardsPropagationPhase.cpp (Inc/Dec case),
//     DFGAbstractInterpreterInlines.h (Inc/Dec case),DFGGraph.h
//     (unaryArithShouldSpeculateInt32/unaryArithShouldSpeculateInt52/
//     unaryArithShouldSpeculateHeapBigInt,isWithinPowerOfTwo),
//     DFGNodeType.h (Inc/Dec node kinds),DFGNode.h (shouldSpeculateInt32OrBoolean,
//     canSpeculateInt32)}
//   Source/JavaScriptCore/bytecode/{ArithProfile.h (UnaryArithProfile),
//     BytecodeUseDef.cpp (USES/DEFS for OpInc/OpDec)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG increment/decrement support for `op_inc`/`op_dec`.
//!
//! `op_inc`/`op_dec` are plain unary ops (`srcDst, profileIndex` in this
//! engine's schema, a plain two-arg op in the pinned `BytecodeList.rb`), but
//! unlike `op_negate` they read *and* write `srcDst`
//! (`BytecodeUseDef.cpp` `USES(OpInc, srcDst)` / `DEFS(OpInc, srcDst)`), so
//! the graph node both reads the operand and defines the same register — the
//! parser's `set(bytecode.m_srcDst, makeSafe(addToGraph(Inc, op)))`.
//!
//! The pinned source makes these decisions for `Inc`/`Dec`:
//!
//! - `makeSafe` reads the unary arith profile and merges
//!   `NodeMayHaveDoubleResult` (saw number or double), `NodeMayNegZeroInBaseline`
//!   (neg-zero double), `NodeMayOverflowInt32InBaseline` (Int32 overflow),
//!   `NodeMayHaveNonNumericResult`, `NodeMayHaveHeapBigIntResult`;
//! - backward propagation masks `NodeBytecodeNeedsNegZero`/`NodeBytecodeUsesAsOther`,
//!   sets `NodeBytecodeUsesAsNumber` unless the operand is within 2^32
//!   (`isWithinPowerOfTwo<32>`, so `x++` in a power-of-two range is not forced
//!   to number) or nested overflowing additions are allowed, and always sets
//!   `NodeBytecodeNeedsNaNOrInfinity`;
//! - fixup rewrites the node: heap BigInt first
//!   (`unaryArithShouldSpeculateHeapBigInt` -> `ValueAdd`/`ValueSub` with a
//!   constant BigInt one), then untyped, then `ArithAdd`/`ArithSub` with
//!   `Arith::CheckOverflow` and an Int32 result when the operand speculates
//!   Int32-or-boolean and the node can speculate Int32, else Int52 with
//!   `CheckOverflow`, else a double with `Arith::Unchecked` — so the checked
//!   overflow behavior is `CheckOverflow` for Int32/Int52, `Unchecked` for
//!   double;
//! - prediction propagation for `Inc`/`Dec`: full number-or-boolean
//!   expecting defined -> `SpecInt32Only` (Int32), `SpecInt52Any` (Int52) or
//!   the double type; else heap BigInt / `SpecBigInt`; else the catch-all
//!   `SpecInt32Only`, plus `SpecBytecodeDouble`/`SpecBigInt` when the
//!   corresponding result bits were observed.
//!
//! This engine's emitter writes a fixed `profileIndex` of `0` for `op_inc`/
//! `op_dec` and keeps no `UnaryArithProfile` table (`BlockView` only stores
//! `BinaryArithProfile` slots for binary ops). Lowering from a compiled block
//! or graph therefore marks unary profiles explicitly as
//! [`ProfileSupport::UnsupportedUnaryProfile`] and runs the conservative
//! no-feedback path without ever aliasing an unrelated binary profile slot.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, DfgError, ProfileSupport, ResultKind, lhs_obs_of,
    make_safe_unary_flags, operand_prediction_one, unary_arith_should_speculate_heap_bigint,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, ResultType, VirtualRegister};
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Default instruction-walk budget for `lower_stream_incdecs`.
pub const DEFAULT_INCDEC_INSTRUCTION_BUDGET: usize = 65_536;
/// Default matched-site budget for `lower_stream_incdecs`.
pub const DEFAULT_INCDEC_SITE_BUDGET: usize = 16_384;

/// Pinned JS opcode ID for `op_inc` (`Bytecodes.h`).
pub const OP_INC: u8 = 183;
/// Pinned JS opcode ID for `op_dec` (`Bytecodes.h`).
pub const OP_DEC: u8 = 184;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_INC as usize].id == OP_INC);
    assert!(crate::bytecode::OPCODES[OP_INC as usize].operands.len() == 2);
    assert!(crate::bytecode::OPCODES[OP_DEC as usize].id == OP_DEC);
    assert!(crate::bytecode::OPCODES[OP_DEC as usize].operands.len() == 2);
};

/// Whether the bytecode is `op_inc` or `op_dec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IncDec {
    /// `op_inc` -> `Inc` (x + 1).
    Inc,
    /// `op_dec` -> `Dec` (x - 1).
    Dec,
}

impl IncDec {
    /// The pinned opcode ID for this op.
    #[must_use]
    pub const fn opcode_id(self) -> u8 {
        match self {
            Self::Inc => OP_INC,
            Self::Dec => OP_DEC,
        }
    }
}

/// One decoded `op_inc`/`op_dec` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgIncDecSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// The op (inc or dec).
    pub op: IncDec,
    /// The read-and-written register (`m_srcDst`).
    pub src_dst: i32,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Explicit profile-feedback availability for this site.
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of `op_inc`/`op_dec` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgIncDecPlan {
    pub sites: Vec<DfgIncDecSite>,
}

impl DfgIncDecPlan {
    /// Number of predicted sites.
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

/// Decode the shared `op_inc`/`op_dec` operand layout: exactly two operands,
/// a writable register `srcDst` (not a call-frame header slot or constant-pool
/// register) and an unsigned `profileIndex`, in narrow, wide16, and wide32
/// encodings.
fn incdec_operands(inst: Instruction<'_>) -> Result<(i32, u32), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(src_dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Unsigned(profile_index) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    if operands.next().is_some() {
        return Err(mismatch());
    }
    match VirtualRegister::from_offset(src_dst) {
        Some(VirtualRegister::Local(_) | VirtualRegister::Argument(_)) => {}
        Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
    }
    Ok((src_dst, profile_index))
}

/// `DFGBackwardsPropagationPhase` (`case Inc: case Dec:`): compute the usage
/// flags propagated from an `Inc`/`Dec` node to its child operand.
#[must_use]
pub fn inc_dec_backward_flags(
    consumer_flags: NodeFlags,
    child_within_power_of_two_32: bool,
    allow_nested_overflowing_additions: bool,
) -> NodeFlags {
    let mut flags = consumer_flags.back_prop_flags();
    flags.clear(NodeFlags::BYTECODE_NEEDS_NEG_ZERO | NodeFlags::BYTECODE_USES_AS_OTHER);
    if !child_within_power_of_two_32 || !allow_nested_overflowing_additions {
        flags.merge(NodeFlags::BYTECODE_USES_AS_NUMBER);
    }
    flags.merge(NodeFlags::BYTECODE_NEEDS_NAN_OR_INFINITY);
    flags
}

/// `Graph::unaryArithShouldSpeculateInt32` (`DFGGraph.h`): the operand
/// speculates Int32-or-boolean for arithmetic and the node can speculate Int32.
#[must_use]
pub fn unary_should_speculate_int32(flags: NodeFlags, operand_for_arithmetic: bool) -> bool {
    operand_for_arithmetic && flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
}

/// Port of the `Inc`/`Dec` fixup (`DFGFixupPhase.cpp`) and prediction
/// propagation (`DFGPredictionPropagationPhase.cpp`) for one site.
///
/// The fixup order after the heap-BigInt and untyped branches is: Int32 with
/// `Arith::CheckOverflow` when the operand speculates Int32-or-boolean and the
/// node can speculate Int32; else Int52 with `CheckOverflow`; else double with
/// `Arith::Unchecked`. The propagation catch-all (`SpecInt32Only`, plus
/// double/BigInt when observed) is the conservative no-feedback prediction.
#[must_use]
pub fn predict_inc_dec(
    op: IncDec,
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

    // Heap BigInt first (unaryArithShouldSpeculateHeapBigInt in the Inc/Dec
    // fixup case): never take this on a mixed number+BigInt site.
    if !mixed
        && (unary_arith_should_speculate_heap_bigint(operand_pred)
            || (flags.may_have_bigint_result()
                && !number_kind
                && !result_type.definitely_is_number()))
    {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Int32 fast path (Inc/Dec -> ArithAdd/ArithSub with CheckOverflow):
    // operand speculates Int32-or-boolean for arithmetic and the node can
    // speculate Int32. INT32_MAX + 1 / INT32_MIN - 1 overflow check exits into
    // the double path rather than wrapping.
    let operand_for_arithmetic = operand_pred.is_int32_or_boolean_for_arithmetic();
    let _ = op;
    if number_kind
        && !saw_non_number
        && !flags.may_have_double_result()
        && unary_should_speculate_int32(flags, operand_for_arithmetic)
    {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        };
    }

    // Int52 (unaryArithShouldSpeculateInt52): operand speculates Int52 and no
    // Int52 overflow was observed. Same CheckOverflow mode.
    if !mixed
        && operand_pred.intersects(SpeculatedType::INT52_ANY)
        && flags.can_speculate_int52(RareCaseProfilingSource::AllRareCases)
    {
        return AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Double (fixup's trailing ArithAdd/ArithSub with Arith::Unchecked and
    // NodeResultDouble): clean number operand that could not take Int32/Int52
    // (fraction, -0, NaN, or Int32 overflow).
    if number_kind
        && !saw_non_number
        && operand_pred.is_full_number_or_boolean_expecting_defined()
        && !flags.may_have_bigint_result()
    {
        let result = if flags.may_have_double_result() {
            SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
        } else {
            SpeculatedType::speculated_double_type_for_predictions(operand_pred, operand_pred)
        };
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::Unchecked,
            result,
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Conservative Inc/Dec catch-all (DFGPredictionPropagationPhase.cpp:375-380):
    // SpecInt32Only, plus SpecBytecodeDouble / SpecBigInt when the profile
    // observed those results. Never SpecString: ++/-- coerce through
    // ToNumeric, they never concatenate.
    let mut result = SpeculatedType::from_bits(SpeculatedType::INT32_ONLY);
    if flags.may_have_double_result() {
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

/// Lower one decoded `op_inc`/`op_dec` instruction into a predicted site.
///
/// When `profiles` is empty (as for compiled blocks in this engine, which have
/// no `UnaryArithProfile` table), the site explicitly records
/// [`ProfileSupport::UnsupportedUnaryProfile`] and runs the conservative
/// no-feedback path. When a non-empty synthetic unary profile table is passed,
/// `profileIndex` is bounds-checked and recorded as
/// [`ProfileSupport::SyntheticUnaryProfile`].
pub fn lower_incdec_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgIncDecSite, DfgError> {
    let offset = inst.offset();
    let op = match inst.opcode().id {
        OP_INC => IncDec::Inc,
        OP_DEC => IncDec::Dec,
        _ => {
            return Err(DfgError::SchemaMismatch {
                offset,
                opcode: inst.opcode(),
            });
        }
    };
    let (src_dst, profile_index) = incdec_operands(inst)?;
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
    let prediction = predict_inc_dec(op, ResultType::unknown(), profile, NodeFlags::empty());
    Ok(DfgIncDecSite {
        offset,
        op,
        src_dst,
        profile_index,
        profile_support,
        prediction,
    })
}

/// Lower every `op_inc`/`op_dec` in a bytecode stream under explicit
/// instruction and site budgets.
pub fn lower_stream_incdecs_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgIncDecPlan, DfgError> {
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
        if matches!(inst.opcode().id, OP_INC | OP_DEC) {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_incdec_instruction(inst, profiles)?);
        }
    }
    Ok(DfgIncDecPlan { sites })
}

/// Lower every `op_inc`/`op_dec` in a bytecode stream using the default
/// lowering budgets.
pub fn lower_stream_incdecs(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgIncDecPlan, DfgError> {
    lower_stream_incdecs_with_budget(
        stream,
        profiles,
        DEFAULT_INCDEC_INSTRUCTION_BUDGET,
        DEFAULT_INCDEC_SITE_BUDGET,
    )
}

/// Lower every `op_inc`/`op_dec` in a compiled block's stream.
///
/// `BlockView::arithmetic_profiles` stores only `BinaryArithProfile` slots for
/// binary ops; passing `&[]` keeps unary profile support explicitly unsupported
/// so `op_inc`/`op_dec` never alias an unrelated binary op's slot `0`.
pub fn lower_block_incdecs(block: &BlockView<'_>) -> Result<DfgIncDecPlan, DfgError> {
    lower_stream_incdecs(&block.bytecode().bytes, &[])
}

/// Lower every `op_inc`/`op_dec` in a compiled [`Script`]'s entry stream.
pub fn lower_script_incdecs(script: &Script) -> Result<DfgIncDecPlan, DfgError> {
    lower_block_incdecs(&script.entry_block())
}

/// Lower every `op_inc`/`op_dec` in a function's own bytecode stream.
///
/// `profiles` holds the function's `BinaryArithProfile` table; unary ops have
/// no slots there, so lowering uses the explicit unsupported-unary-profile
/// path without aliasing binary slot `0`.
pub fn lower_function_incdecs(
    code: &Bytecode,
    _profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgIncDecPlan, DfgError> {
    lower_stream_incdecs(&code.bytes, &[])
}
