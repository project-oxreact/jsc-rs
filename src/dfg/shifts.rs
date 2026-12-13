// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_lshift/op_rshift/
//     op_urshift/op_unsigned, makeSafe ValueBit*Shift/UInt32ToNumber),
//     DFGFixupPhase.cpp (ValueBitLShift/RShift, ValueBitURShift,
//     UInt32ToNumber cases),DFGPredictionPropagationPhase.cpp
//     (ValueBit*LShift/RShift/URShift, UInt32ToNumber cases),
//     DFGBackwardsPropagationPhase.cpp (ValueBit*Shift, UInt32ToNumber cases)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG shift (`<<`, `>>`, `>>>`) and `op_unsigned` (`UInt32ToNumber`) support.
//!
//! - `op_lshift` (`<<`) and `op_rshift` (`>>`) carry a real `BinaryArithProfile`
//!   slot (`dst, lhs, rhs, profileIndex`). Clean number/boolean operands lower
//!   to `ArithBitLShift`/`ArithBitRShift` (`NodeResultInt32`, `Arith::Unchecked`);
//!   clean BigInt operands produce `ResultKind::HeapBigInt`; mixed or unprofiled
//!   operands stay `ResultKind::Value` with `SpecInt32Only` (plus
//!   `SpecHeapBigInt` if observed), never double or string.
//! - `op_urshift` (`>>>`) is an unprofiled `BinaryOp` (`dst, lhs, rhs`) and
//!   **never** accepts BigInt (`1n >>> 1n` throws `TypeError`). Per pinned
//!   `DFGPredictionPropagationPhase.cpp:1009` and `DFGByteCodeParser.cpp:1497`,
//!   its result prediction is always `SpecInt32Only` (never `HeapBigInt`, never
//!   `SpecBytecodeDouble`).
//! - `op_unsigned` (`dst, operand, profileIndex`) lowers to **`UInt32ToNumber`**
//!   (never `ValueBitURShift`), reinterpreting the 32-bit bits as an unsigned
//!   number: `Arith::CheckOverflow` (`SpecInt32Only`) when the consumer can
//!   truncate integers or Int32 speculation holds, and `Arith::DoOverflow`
//!   (`SpecInt52Any`) when Int32 overflow was observed and the consumer uses
//!   the result as a number (`(-1) >>> 0 === 4294967295`). Its unary profile
//!   slot is explicitly [`ProfileSupport::UnsupportedUnaryProfile`] on
//!   `BlockView`.

use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::predict::{
    AddOperandSpeculation, AddResultPrediction, DfgError, ProfileSupport, ResultKind,
    binary_arith_should_speculate_heap_bigint, lhs_obs_of, make_safe_flags,
    make_safe_uint32_to_number_flags, make_safe_urshift_flags, operand_predictions, rhs_obs_of,
};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, OperandTypes, ResultType, VirtualRegister};
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::{BlockView, Script};
use crate::emitter::Bytecode;

/// Pinned JS opcode IDs for shift and unsigned ops (`Bytecodes.h`).
pub const OP_URSHIFT: u8 = 160;
pub const OP_LSHIFT: u8 = 168;
pub const OP_RSHIFT: u8 = 169;
pub const OP_UNSIGNED: u8 = 194;

/// Default instruction-walk budget for shift/unsigned stream lowering.
pub const DEFAULT_SHIFT_INSTRUCTION_BUDGET: usize = 65_536;
/// Default matched-site budget for shift/unsigned stream lowering.
pub const DEFAULT_SHIFT_SITE_BUDGET: usize = 16_384;

const _: () = {
    assert!(crate::bytecode::OPCODES[OP_URSHIFT as usize].id == OP_URSHIFT);
    assert!(crate::bytecode::OPCODES[OP_URSHIFT as usize].operands.len() == 3);
    assert!(crate::bytecode::OPCODES[OP_LSHIFT as usize].id == OP_LSHIFT);
    assert!(crate::bytecode::OPCODES[OP_LSHIFT as usize].operands.len() == 4);
    assert!(crate::bytecode::OPCODES[OP_RSHIFT as usize].id == OP_RSHIFT);
    assert!(crate::bytecode::OPCODES[OP_RSHIFT as usize].operands.len() == 4);
    assert!(crate::bytecode::OPCODES[OP_UNSIGNED as usize].id == OP_UNSIGNED);
    assert!(
        crate::bytecode::OPCODES[OP_UNSIGNED as usize]
            .operands
            .len()
            == 3
    );
};

/// Which shift operator this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShiftOp {
    /// `<<` (signed, result Int32 or BigInt).
    LShift,
    /// `>>` (arithmetic/signed, result Int32 or BigInt).
    RShift,
    /// `>>>` (unsigned 32-bit shift, never accepts BigInt; followed by `op_unsigned`).
    URShift,
}

impl ShiftOp {
    /// Pinned opcode ID for this shift operator.
    #[must_use]
    pub const fn opcode_id(self) -> u8 {
        match self {
            Self::LShift => OP_LSHIFT,
            Self::RShift => OP_RSHIFT,
            Self::URShift => OP_URSHIFT,
        }
    }
}

/// One decoded `op_lshift`/`op_rshift`/`op_urshift` site with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgShiftSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Which shift operator.
    pub op: ShiftOp,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Left operand register (`m_lhs`).
    pub lhs: i32,
    /// Right operand register (`m_rhs`).
    pub rhs: i32,
    /// Raw `profileIndex` operand (`None` for unprofiled `op_urshift`).
    pub profile_index: Option<u32>,
    /// Explicit profile-feedback availability.
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of shift sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgShiftPlan {
    pub sites: Vec<DfgShiftSite>,
}

impl DfgShiftPlan {
    /// Number of predicted shift sites.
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

/// One decoded `op_unsigned` (`UInt32ToNumber`) site with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgUnsignedSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Destination register (`m_dst`).
    pub dst: i32,
    /// Operand register (`m_operand`).
    pub operand: i32,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Explicit profile-feedback availability.
    pub profile_support: ProfileSupport,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A lowered stream of `op_unsigned` sites in stream order.
#[derive(Debug, Clone)]
pub struct DfgUnsignedPlan {
    pub sites: Vec<DfgUnsignedSite>,
}

impl DfgUnsignedPlan {
    /// Number of predicted `op_unsigned` sites.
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

/// `DFGBackwardsPropagationPhase` (`case ValueBit*Shift: case ArithBit*Shift:`):
/// shifts truncate numeric inputs to Int32, setting `UsesAsInt` and clearing
/// `UsesAsNumber`, `NeedsNegZero`, `NeedsNaNOrInfinity`, `UsesAsOther`, and
/// `PrefersArrayIndex`.
#[must_use]
pub fn shift_backward_flags(consumer_flags: NodeFlags) -> NodeFlags {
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

/// `DFGBackwardsPropagationPhase` (`case UInt32ToNumber:`): forwards consumer
/// usage flags unchanged to the child operand.
#[must_use]
pub fn uint32_to_number_backward_flags(consumer_flags: NodeFlags) -> NodeFlags {
    consumer_flags.back_prop_flags()
}

/// Port of the `ValueBitLShift`/`ValueBitRShift`/`ValueBitURShift` fixup +
/// propagation for one shift node.
#[must_use]
pub fn predict_shift(
    op: ShiftOp,
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = if op == ShiftOp::URShift {
        make_safe_urshift_flags(profile)
    } else {
        make_safe_flags(profile)
    };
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

    // `>>>` (`ValueBitURShift`) NEVER accepts BigInt and ALWAYS predicts
    // `SpecInt32Only` (`DFGPredictionPropagationPhase.cpp:1009`).
    if op == ShiftOp::URShift {
        let lhs_numeric = is_clean_number_obs(lhs_obs)
            || (lhs_obs.is_empty()
                && (operand_types.first.definitely_is_number()
                    || operand_types.first.definitely_is_boolean()));
        let rhs_numeric = is_clean_number_obs(rhs_obs)
            || (rhs_obs.is_empty()
                && (operand_types.second.definitely_is_number()
                    || operand_types.second.definitely_is_boolean()));
        if lhs_numeric && rhs_numeric && !flags.may_have_non_numeric_result() {
            return AddResultPrediction {
                kind: ResultKind::Int32Checked,
                arith_mode: ArithMode::Unchecked,
                result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                flags,
                operand_speculation: AddOperandSpeculation::SpeculateInt32,
            };
        }
        return AddResultPrediction {
            kind: ResultKind::Value,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        };
    }

    // Heap BigInt shift operands (`<<` and `>>` only; never on mixed sites).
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

    // Both operands clean number/boolean: Int32 unchecked (shift count masked
    // to 5 bits; result always fits signed 32-bit int).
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

    // Conservative `ValueBitLShift`/`ValueBitRShift` catch-all: shifts NEVER
    // return a double and NEVER concatenate strings.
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

/// Port of `UInt32ToNumber` (`op_unsigned`) fixup (`DFGFixupPhase.cpp:387-396`)
/// and prediction propagation (`DFGPredictionPropagationPhase.cpp:202-208`).
///
/// - When the consumer can truncate integers (`!BYTECODE_USES_AS_NUMBER`) or
///   the node can speculate Int32 (no Int32 overflow observed): `Int32Checked`
///   with `ArithMode::CheckOverflow` and `SpecInt32Only`.
/// - When Int32 overflow was observed (e.g. `(-1) >>> 0 === 4294967295`) and
///   the consumer uses the result as a number (`BYTECODE_USES_AS_NUMBER`):
///   `Int52Checked` with `ArithMode::DoOverflow` and `SpecInt52Any`.
#[must_use]
pub fn predict_uint32_to_number(
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_uint32_to_number_flags(profile);
    flags.merge(usage.bits());

    if flags.bytecode_can_truncate_integer()
        || flags.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
    {
        AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation: AddOperandSpeculation::SpeculateInt32,
        }
    } else {
        AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
        }
    }
}

/// Whether `op` is the unsigned shift (whose result goes through
/// `op_unsigned`/`UInt32ToNumber`).
#[must_use]
pub const fn is_unsigned(op: ShiftOp) -> bool {
    matches!(op, ShiftOp::URShift)
}

/// Decode `op_lshift`/`op_rshift` (`dst, lhs, rhs, profileIndex`) or
/// `op_urshift` (`dst, lhs, rhs`).
fn shift_operands(
    inst: Instruction<'_>,
) -> Result<(ShiftOp, i32, i32, i32, Option<u32>), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let op = match opcode.id {
        OP_LSHIFT => ShiftOp::LShift,
        OP_RSHIFT => ShiftOp::RShift,
        OP_URSHIFT => ShiftOp::URShift,
        _ => return Err(mismatch()),
    };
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
    let profile_index = if op == ShiftOp::URShift {
        None
    } else {
        let Value::Unsigned(idx) = operands.next().ok_or_else(mismatch)?.value else {
            return Err(mismatch());
        };
        Some(idx)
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
    Ok((op, dst, lhs, rhs, profile_index))
}

/// Decode `op_unsigned`: `dst` (writable), `operand`, `profileIndex`.
fn unsigned_operands(inst: Instruction<'_>) -> Result<(i32, i32, u32), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    if opcode.id != OP_UNSIGNED {
        return Err(mismatch());
    }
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

/// Lower one decoded shift instruction (`op_lshift`, `op_rshift`, `op_urshift`).
pub fn lower_shift_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgShiftSite, DfgError> {
    let offset = inst.offset();
    let (op, dst, lhs, rhs, profile_index) = shift_operands(inst)?;
    let (profile, profile_support) = match profile_index {
        Some(idx) => {
            let p = profiles
                .get(idx as usize)
                .copied()
                .ok_or(DfgError::ProfileOutOfRange {
                    offset,
                    profile_index: idx,
                    len: profiles.len(),
                })?;
            (Some(p), ProfileSupport::BinaryProfile { index: idx })
        }
        None => (None, ProfileSupport::Unprofiled),
    };
    let prediction = predict_shift(
        op,
        OperandTypes::new(ResultType::unknown(), ResultType::unknown()),
        profile,
        NodeFlags::empty(),
    );
    Ok(DfgShiftSite {
        offset,
        op,
        dst,
        lhs,
        rhs,
        profile_index,
        profile_support,
        prediction,
    })
}

/// Lower every shift instruction in a bytecode stream under explicit budgets.
pub fn lower_stream_shifts_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgShiftPlan, DfgError> {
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
        if matches!(inst.opcode().id, OP_LSHIFT | OP_RSHIFT | OP_URSHIFT) {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_shift_instruction(inst, profiles)?);
        }
    }
    Ok(DfgShiftPlan { sites })
}

/// Lower every shift instruction in a bytecode stream using default budgets.
pub fn lower_stream_shifts(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgShiftPlan, DfgError> {
    lower_stream_shifts_with_budget(
        stream,
        profiles,
        DEFAULT_SHIFT_INSTRUCTION_BUDGET,
        DEFAULT_SHIFT_SITE_BUDGET,
    )
}

/// Lower every shift instruction in a compiled block's stream.
pub fn lower_block_shifts(block: &BlockView<'_>) -> Result<DfgShiftPlan, DfgError> {
    lower_stream_shifts(
        &block.bytecode().bytes,
        &super::predict::pinned_profiles(block.arithmetic_profiles()),
    )
}

/// Lower every shift instruction in a compiled [`Script`]'s entry stream.
pub fn lower_script_shifts(script: &Script) -> Result<DfgShiftPlan, DfgError> {
    lower_block_shifts(&script.entry_block())
}

/// Lower every shift instruction in a function's own bytecode stream.
pub fn lower_function_shifts(
    code: &Bytecode,
    profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgShiftPlan, DfgError> {
    lower_stream_shifts(&code.bytes, &super::predict::pinned_profiles(profiles))
}

/// Lower one decoded `op_unsigned` instruction into a `UInt32ToNumber` site.
pub fn lower_unsigned_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgUnsignedSite, DfgError> {
    let offset = inst.offset();
    let (dst, operand, profile_index) = unsigned_operands(inst)?;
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
    let prediction = predict_uint32_to_number(profile, NodeFlags::empty());
    Ok(DfgUnsignedSite {
        offset,
        dst,
        operand,
        profile_index,
        profile_support,
        prediction,
    })
}

/// Lower every `op_unsigned` instruction in a bytecode stream under explicit budgets.
pub fn lower_stream_unsigneds_with_budget(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
    max_instructions: usize,
    max_sites: usize,
) -> Result<DfgUnsignedPlan, DfgError> {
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
        if inst.opcode().id == OP_UNSIGNED {
            if sites.len() >= max_sites {
                return Err(DfgError::BudgetExceeded { limit: max_sites });
            }
            sites.push(lower_unsigned_instruction(inst, profiles)?);
        }
    }
    Ok(DfgUnsignedPlan { sites })
}

/// Lower every `op_unsigned` in a bytecode stream using default budgets.
pub fn lower_stream_unsigneds(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgUnsignedPlan, DfgError> {
    lower_stream_unsigneds_with_budget(
        stream,
        profiles,
        DEFAULT_SHIFT_INSTRUCTION_BUDGET,
        DEFAULT_SHIFT_SITE_BUDGET,
    )
}

/// Lower every `op_unsigned` in a compiled block's stream.
///
/// Unary profile feedback is explicitly unsupported on `BlockView` so
/// `op_unsigned` never aliases a binary op's `BinaryArithProfile` slot `0`.
pub fn lower_block_unsigneds(block: &BlockView<'_>) -> Result<DfgUnsignedPlan, DfgError> {
    lower_stream_unsigneds(&block.bytecode().bytes, &[])
}

/// Lower every `op_unsigned` in a compiled [`Script`]'s entry stream.
pub fn lower_script_unsigneds(script: &Script) -> Result<DfgUnsignedPlan, DfgError> {
    lower_block_unsigneds(&script.entry_block())
}

/// Lower every `op_unsigned` in a function's own bytecode stream.
pub fn lower_function_unsigneds(
    code: &Bytecode,
    _profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgUnsignedPlan, DfgError> {
    lower_stream_unsigneds(&code.bytes, &[])
}
