// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGGraph.h,DFGFixupPhase.cpp,
//     DFGPredictionPropagationPhase.cpp,DFGByteCodeParser.cpp,DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/bytecode/{ArithProfile.h,SpeculatedType.h}
//   Source/JavaScriptCore/parser/ResultType.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Result prediction for `op_add` sites: the `DFGGraph`/`DFGFixupPhase`
//! decision, driven by real interpreter [`BinaryArithProfile`] feedback.

use super::arith_mode::ArithMode;
use super::node_flags::{NodeFlags, RareCaseProfilingSource};
use super::speculated_type::SpeculatedType;
use crate::baseline::{BinaryArithProfile, ObservedType, OperandTypes, ResultType};
use crate::bytecode::{Instruction, Value, Width, instructions};
use crate::compiler::Script;
use crate::values::{is_int52, try_convert_to_int52};
use std::fmt;

/// Pinned JS opcode ID for `op_add` (`Bytecodes.h`).
pub const OP_ADD: u8 = crate::baseline::OP_ADD;

/// `AddSpeculationMode` (`DFGGraph.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddOperandSpeculation {
    /// Don't speculate Int32.
    DontSpeculateInt32,
    /// Speculate Int32.
    SpeculateInt32,
    /// Speculate Int32, truncating a double constant operand.
    SpeculateInt32AndTruncateConstants,
}

/// The kind of result a predicted add node produces (`DFGFixupPhase.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResultKind {
    /// `ArithAdd` with Int32 result and `Arith::CheckOverflow` mode.
    Int32Checked,
    /// `ArithAdd` with Int52 result and `Arith::CheckOverflow` mode.
    Int52Checked,
    /// `ArithAdd` with double result.
    Double,
    /// String concatenation (`MakeRope`/`StrCat` path), result `SpecString`.
    String,
    /// Heap BigInt addition (`HeapBigIntUse`), calling `operationAddHeapBigInt`.
    HeapBigInt,
    /// Generic JS value result (`operationValueAdd`).
    Value,
    /// Boolean result (`LogicalNot`/compares), `SpecBoolean`.
    Boolean,
}

/// Full result prediction for one `op_add` node, combining the fixup
/// decision with the prediction-propagation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AddResultPrediction {
    /// The fixup decision (`attemptToMakeIntegerAdd` + `ValueAdd` cases).
    pub kind: ResultKind,
    /// `Arith::Mode` assigned during fixup (`node->arithMode()`).
    pub arith_mode: ArithMode,
    /// Result type of the node (`node->result()`).
    pub result: SpeculatedType,
    /// Result-behaviour flags merged by `makeSafe`.
    pub flags: NodeFlags,
    /// How the operands may be speculated (`addSpeculationMode`).
    pub operand_speculation: AddOperandSpeculation,
}

/// Result prediction for one `op_sub` node. Same shape as
/// [`AddResultPrediction`] — `ValueSub`/`ArithSub` share fixup's integer
/// decision — with `kind` never `String` (subtraction coerces, it does not
/// concatenate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubResultPrediction {
    /// The fixup decision (`attemptToMakeIntegerAdd` + `ValueSub` cases).
    pub kind: ResultKind,
    /// `Arith::Mode` assigned during fixup (`node->arithMode()`).
    pub arith_mode: ArithMode,
    /// Result type of the node (`node->result()`).
    pub result: SpeculatedType,
    /// Result-behaviour flags merged by `makeSafe`.
    pub flags: NodeFlags,
    /// How the operands may be speculated (`addSpeculationMode`).
    pub operand_speculation: AddOperandSpeculation,
}

impl SubResultPrediction {
    /// Whether the node speculates Int32 (`addShouldSpeculateInt32`).
    #[must_use]
    pub fn speculates_int32(&self) -> bool {
        matches!(
            self.operand_speculation,
            AddOperandSpeculation::SpeculateInt32
                | AddOperandSpeculation::SpeculateInt32AndTruncateConstants
        )
    }

    /// Whether the node's arith mode performs the hardware overflow check
    /// (`shouldCheckOverflow`).
    #[must_use]
    pub fn checks_overflow(&self) -> bool {
        super::arith_mode::should_check_overflow(self.arith_mode)
    }
}

impl AddResultPrediction {
    /// Whether the node speculates Int32 (`addShouldSpeculateInt32`).
    #[must_use]
    pub fn speculates_int32(&self) -> bool {
        matches!(
            self.operand_speculation,
            AddOperandSpeculation::SpeculateInt32
                | AddOperandSpeculation::SpeculateInt32AndTruncateConstants
        )
    }

    /// Whether the node's arith mode performs the hardware overflow check
    /// (`shouldCheckOverflow`).
    #[must_use]
    pub fn checks_overflow(&self) -> bool {
        super::arith_mode::should_check_overflow(self.arith_mode)
    }
}

/// One decoded `op_add` site together with its prediction.
#[derive(Debug, Clone, Copy)]
pub struct DfgAddSite {
    /// Start of the instruction, including any width prefix.
    pub offset: usize,
    /// Raw `profileIndex` operand.
    pub profile_index: u32,
    /// Validated static operand types from the `operandTypes` operand.
    pub operand_types: OperandTypes,
    /// The prediction for this site.
    pub prediction: AddResultPrediction,
}

/// A full lowered script: every `op_add` site in stream order.
#[derive(Debug, Clone)]
pub struct DfgAddPlan {
    pub sites: Vec<DfgAddSite>,
}

impl DfgAddPlan {
    /// Number of predicted `op_add` sites.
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

/// Explicit profile-feedback availability for a bytecode site.
///
/// This engine allocates `BinaryArithProfile` slots for profiled binary
/// opcodes (`op_add`/`op_sub`/`op_mul`/`op_div`/`op_bitand`/`op_bitor`/
/// `op_bitxor`/`op_lshift`/`op_rshift`), but does not yet allocate a separate
/// `UnaryArithProfile` table for profiled unary opcodes (`op_inc`/`op_dec`/
/// `op_negate`/`op_bitnot`/`op_unsigned`/`op_to_number`/`op_to_numeric`).
/// Making that boundary explicit ensures unary sites never alias an unrelated
/// binary profile slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileSupport {
    /// A real `BinaryArithProfile` slot exists at `index`.
    BinaryProfile { index: u32 },
    /// The bytecode carries a unary `profileIndex`, but the runtime block has
    /// no `UnaryArithProfile` table; lowering runs the conservative
    /// no-feedback path without aliasing binary slot `0`.
    UnsupportedUnaryProfile { profile_index: u32 },
    /// A synthetic unary profile was supplied directly by the caller (used by
    /// unit tests and future `UnaryArithProfile` wiring).
    SyntheticUnaryProfile { profile_index: u32 },
    /// The bytecode schema has no profile operand (e.g. `op_mod`, `op_pow`,
    /// `op_urshift`, `op_not`).
    Unprofiled,
}

/// Errors while lowering a script's add sites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DfgError {
    /// Instruction stream did not decode.
    Decode {
        offset: usize,
        error: crate::bytecode::DecodeError,
    },
    /// Operand layout changed unexpectedly or held an invalid register.
    SchemaMismatch {
        offset: usize,
        opcode: &'static crate::bytecode::Opcode,
    },
    /// `operandTypes` or `resultType` bits outside the validated `ResultType` domain.
    InvalidOperandTypes { offset: usize, raw: u32 },
    /// `profileIndex` names a slot outside the profile table.
    ProfileOutOfRange {
        offset: usize,
        profile_index: u32,
        len: usize,
    },
    /// Site or instruction count exceeded the configured lowering budget.
    BudgetExceeded { limit: usize },
}

impl fmt::Display for DfgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode { offset, error } => write!(f, "decode error at {offset}: {error:?}"),
            Self::SchemaMismatch { offset, opcode } => {
                write!(f, "op_add schema mismatch at {offset} ({})", opcode.name)
            }
            Self::InvalidOperandTypes { offset, raw } => {
                write!(f, "invalid operandTypes {raw:#x} at {offset}")
            }
            Self::ProfileOutOfRange {
                offset,
                profile_index,
                len,
            } => write!(
                f,
                "profileIndex {profile_index} out of range ({len} slots) at {offset}"
            ),
            Self::BudgetExceeded { limit } => {
                write!(f, "dfg lowering budget exceeded (limit {limit})")
            }
        }
    }
}

impl std::error::Error for DfgError {}

/// Decode the `op_add` operands into (dst, lhs, rhs, profileIndex, operandTypes).
fn add_operands(inst: Instruction<'_>) -> Result<(i32, i32, i32, u32, OperandTypes), DfgError> {
    let offset = inst.offset();
    let opcode = inst.opcode();
    let mismatch = || DfgError::SchemaMismatch { offset, opcode };
    let mut operands = inst.operands();
    let Value::Register(raw_dst) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(raw_lhs) = operands.next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    let Value::Register(raw_rhs) = operands.next().ok_or_else(mismatch)?.value else {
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
    Ok((raw_dst, raw_lhs, raw_rhs, profile_index, operand_types))
}

/// `NodeFlags` for an add node from its profile, mirroring
/// `ByteCodeParser::makeSafe` for `ArithAdd`/`ValueAdd`.
#[must_use]
pub fn make_safe_flags(profile: Option<BinaryArithProfile>) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if let Some(profile) = profile {
        flags.merge_observed_results(profile.observed_results());
    }
    flags
}

/// `NodeFlags` for a unary arithmetic/bitwise node (`ValueNegate`/`ArithNegate`/
/// `ValueBitNot`/`ArithBitNot`/`Inc`/`Dec`/`ToNumber`/`ToNumeric`) from its
/// profile, mirroring `ByteCodeParser::makeSafe`'s `UnaryArithProfile` arm.
#[must_use]
pub fn make_safe_unary_flags(profile: Option<BinaryArithProfile>) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if let Some(profile) = profile {
        flags.merge_unary_observed(profile.lhs_observed_type(), profile.observed_results());
    }
    flags
}

/// `NodeFlags` for `ValueBitURShift`/`ArithBitURShift`, mirroring
/// `ByteCodeParser::makeSafe`: `>>>` never accepts BigInt.
#[must_use]
pub fn make_safe_urshift_flags(profile: Option<BinaryArithProfile>) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if let Some(profile) = profile {
        flags.merge_urshift_observed(profile.observed_results());
    }
    flags
}

/// `NodeFlags` for `UInt32ToNumber` (`op_unsigned`), mirroring
/// `ByteCodeParser::makeSafe`: only Int32 overflow is merged.
#[must_use]
pub fn make_safe_uint32_to_number_flags(profile: Option<BinaryArithProfile>) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if let Some(profile) = profile {
        flags.merge_uint32_to_number_observed(profile.observed_results());
    }
    flags
}

/// Operand predictions derived from the static `operandTypes` and the
/// profile's observed operand kinds. Each side is Int32, double, string,
/// BigInt or other, in the spirit of the `Spec*` checks the propagation
/// phase runs on children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OperandPredictions {
    pub lhs: SpeculatedType,
    pub rhs: SpeculatedType,
}

/// Compute per-operand predictions from static types and observed kinds.
///
/// Static `ResultType` domains that definitely are one kind collapse to a
/// single `Spec*`; anything that may be a number keeps both Int32 and double
/// bits, matching `shouldSpeculateInt32OrBooleanForArithmetic` style checks.
#[must_use]
pub fn operand_predictions(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
) -> OperandPredictions {
    let (lhs_obs, rhs_obs) = match profile {
        Some(p) => (p.lhs_observed_type(), p.rhs_observed_type()),
        None => (ObservedType::EMPTY, ObservedType::EMPTY),
    };
    OperandPredictions {
        lhs: operand_prediction(operand_types.first, lhs_obs),
        rhs: operand_prediction(operand_types.second, rhs_obs),
    }
}

pub(super) fn operand_prediction_one(
    result_type: ResultType,
    profile: Option<BinaryArithProfile>,
) -> SpeculatedType {
    let observed = profile.map_or(ObservedType::EMPTY, |p| p.lhs_observed_type());
    operand_prediction(result_type, observed)
}

fn operand_prediction(result_type: ResultType, observed: ObservedType) -> SpeculatedType {
    // Definitive static kinds collapse to a single Spec* bit set.
    if result_type.definitely_is_string() {
        return SpeculatedType::from_bits(SpeculatedType::STRING);
    }
    if result_type.definitely_is_bigint() {
        return SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT);
    }
    if result_type.definitely_is_boolean() {
        return SpeculatedType::from_bits(SpeculatedType::BOOLEAN);
    }
    if result_type.definitely_is_number() {
        return number_operand_prediction(observed);
    }
    // Mixed static type (`add_result` = number|string|bigint): with no
    // observations at all, keep the full unknown domain.
    if observed.is_empty() {
        return SpeculatedType::from_bits(
            SpeculatedType::BYTECODE_NUMBER
                | SpeculatedType::STRING
                | SpeculatedType::SYMBOL
                | SpeculatedType::MISC
                | SpeculatedType::HEAP_BIGINT,
        );
    }
    // Number-kind observations dominate: the profile's operand kinds are
    // what the DFG consumes, so Int32-only or double-only narrow the prediction.
    if observed.saw_int32() || observed.saw_number() {
        return number_operand_prediction(observed);
    }
    // Pure non-number observations: both string and BigInt stay in the
    // prediction set (the `add_result` static type allows both); the
    // result-behaviour flags pick the string vs BigInt branch below.
    SpeculatedType::from_bits(SpeculatedType::STRING | SpeculatedType::HEAP_BIGINT)
}

/// The profile narrows a number-capable operand: only Int32 ever seen ->
/// `SpecInt32Only`; a non-Int32 double seen -> `SpecBytecodeDouble`; otherwise
/// the whole bytecode number domain.
pub(super) fn number_operand_prediction(observed: ObservedType) -> SpeculatedType {
    if observed.saw_int32() && !observed.saw_number() {
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
    } else if observed.saw_number() && !observed.saw_int32() {
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
    } else {
        SpeculatedType::from_bits(SpeculatedType::BYTECODE_NUMBER)
    }
}

/// `Graph::addSpeculationMode` (`DFGGraph.h`) restricted to what the add
/// prediction needs. `op_add` parses to `ValueAdd` unless both operands are
/// statically numbers, so the operand check is the `ExpectingDefined` variant
/// for `ValueAdd` and the `ForArithmetic` variant for `ArithAdd`; both then
/// require `canSpeculateInt32(source)` on the node.
#[must_use]
pub fn add_speculation_mode(
    flags: NodeFlags,
    preds: OperandPredictions,
    operand_types: OperandTypes,
) -> AddOperandSpeculation {
    let source = RareCaseProfilingSource::AllRareCases;
    let both_number =
        operand_types.first.definitely_is_number() && operand_types.second.definitely_is_number();
    let may_have_double = flags.may_have_double_result();
    let (lhs_ok, rhs_ok) = if both_number {
        (
            preds.lhs.is_int32_or_boolean_for_arithmetic(),
            preds.rhs.is_int32_or_boolean_for_arithmetic(),
        )
    } else {
        (
            preds
                .lhs
                .is_int32_or_boolean_expecting_defined(may_have_double),
            preds
                .rhs
                .is_int32_or_boolean_expecting_defined(may_have_double),
        )
    };
    if lhs_ok && rhs_ok && flags.can_speculate_int32(source) {
        AddOperandSpeculation::SpeculateInt32
    } else {
        AddOperandSpeculation::DontSpeculateInt32
    }
}

/// `Graph::addShouldSpeculateInt52` (`DFGGraph.h`): Int52 add is allowed when
/// one side already speculates Int52, the add is used as a number, operands
/// are integers, and Int52 overflow has not been observed.
#[must_use]
pub fn add_should_speculate_int52(
    flags: NodeFlags,
    preds: OperandPredictions,
    profile: Option<BinaryArithProfile>,
) -> bool {
    if flags.node_may_overflow_int52(RareCaseProfilingSource::AllRareCases) {
        return false;
    }
    let uses_as_numbers = flags.bytecode_uses_as_number();
    let lhs_int52 = preds.lhs.contains(SpeculatedType::INT52_ANY);
    let rhs_int52 = preds.rhs.contains(SpeculatedType::INT52_ANY);
    if !lhs_int52 && !rhs_int52 {
        return false;
    }
    if !uses_as_numbers {
        return false;
    }
    let lhs_int = preds.lhs.contains(SpeculatedType::INT_ANY_FORMAT);
    let rhs_int = preds.rhs.contains(SpeculatedType::INT_ANY_FORMAT);
    let _ = profile;
    lhs_int && rhs_int
}

/// `Graph::binaryArithShouldSpeculateHeapBigInt` (`DFGGraph.h`): one side
/// definitely heap BigInt and the other is heap BigInt or other.
#[must_use]
pub fn binary_arith_should_speculate_heap_bigint(preds: OperandPredictions) -> bool {
    let is_heap_bigint_or_other = |t: SpeculatedType| {
        !t.is_none() && t.bits() & !(SpeculatedType::HEAP_BIGINT | SpeculatedType::OTHER) == 0
    };
    (preds.lhs.is_heap_bigint() && is_heap_bigint_or_other(preds.rhs))
        || (preds.rhs.is_heap_bigint() && is_heap_bigint_or_other(preds.lhs))
}

/// `Graph::unaryArithShouldSpeculateHeapBigInt` (`DFGGraph.h`): operand
/// prediction (ignoring `SpecOther`) is `SpecHeapBigInt`.
#[must_use]
pub fn unary_arith_should_speculate_heap_bigint(pred: SpeculatedType) -> bool {
    let stripped = SpeculatedType::from_bits(pred.bits() & !SpeculatedType::OTHER);
    stripped.is_heap_bigint()
}

/// Observed operand kinds of the profile side, defaulting to empty.
pub(super) fn lhs_obs_of(profile: Option<BinaryArithProfile>) -> ObservedType {
    profile.map_or(ObservedType::EMPTY, |p| p.lhs_observed_type())
}

pub(super) fn rhs_obs_of(profile: Option<BinaryArithProfile>) -> ObservedType {
    profile.map_or(ObservedType::EMPTY, |p| p.rhs_observed_type())
}

/// Whether an operand was observed as a number kind (Int32 or double) — the
/// condition for the number/double result branch of `ValueAdd` propagation.
fn operand_number_kind(t: ObservedType) -> bool {
    !t.is_empty() && (t.saw_int32() || t.saw_number())
}

/// Whether both operands were only ever observed as non-numbers — the
/// condition under which a `NonNumeric` result means string concatenation
/// (as opposed to a string appearance on just one side of a mixed site).
pub(super) fn operands_all_non_number(
    preds: OperandPredictions,
    profile: Option<BinaryArithProfile>,
) -> bool {
    let (lhs, rhs) = match profile {
        Some(p) => (p.lhs_observed_type(), p.rhs_observed_type()),
        None => (ObservedType::EMPTY, ObservedType::EMPTY),
    };
    let non_number = |t: ObservedType| t.saw_non_number() && !t.saw_int32() && !t.saw_number();
    let _ = preds;
    non_number(lhs) && non_number(rhs)
}

/// Whether both operands were only ever observed as non-numbers AND the
/// result was a heap BigInt — the BigInt-add branch of `ValueAdd` fixup.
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

/// Port of the `ValueAdd`/`ArithAdd` fixup (`DFGFixupPhase.cpp`) and
/// prediction propagation (`DFGPredictionPropagationPhase.cpp`) result
/// prediction for one add node.
///
/// `profile` is the site's real interpreter feedback when the site has one;
/// `None` models a site with no feedback at all, where the original breaks
/// out of `makeSafe` and the propagation leaves the prediction to the
/// generic path.
#[must_use]
pub fn predict_add(
    operand_types: OperandTypes,
    profile: Option<BinaryArithProfile>,
    usage: NodeFlags,
) -> AddResultPrediction {
    let mut flags = make_safe_flags(profile);
    // The caller supplies the backward-propagation usage bits (e.g. the
    // result feeds `print`, which observes doubles, NaN and -0).
    flags.merge(usage.bits());

    let preds = operand_predictions(operand_types, profile);
    // `sourceFor(pass)` is `DFGRareCase` on the primary pass unless a child
    // saw booleans; with only baseline profile data available the port
    // treats both rare-case sources as available (`AllRareCases`), which is
    // the conservative union of the two masks.
    let mut operand_speculation = add_speculation_mode(flags, preds, operand_types);
    // `nodeCanSpeculateInt32` returns `!bytecodeUsesAsNumber` when Int32
    // overflow was observed. The port has no backward-propagated usage bits
    // from the consuming bytecode, but a site whose profile observed Int32
    // overflow and a double result can never be proven safe for Int32 —
    // mirror that by refusing Int32 whenever overflow was seen at all.
    if flags.node_may_overflow_int32(RareCaseProfilingSource::AllRareCases)
        && flags.may_have_double_result()
    {
        operand_speculation = AddOperandSpeculation::DontSpeculateInt32;
    }

    // attemptToMakeIntegerAdd (ValueAdd/ArithAdd case): Int32 first. This
    // requires both operands to allow Int32-or-boolean arithmetic and the
    // node to be allowed to speculate Int32 — i.e. no Int32 overflow was
    // observed (or the result is not used as a number) and no negative zero
    // that the consumer needs.
    if operand_speculation != AddOperandSpeculation::DontSpeculateInt32 {
        return AddResultPrediction {
            kind: ResultKind::Int32Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            flags,
            operand_speculation,
        };
    }

    // Int52 add second.
    if add_should_speculate_int52(flags, preds, profile) {
        return AddResultPrediction {
            kind: ResultKind::Int52Checked,
            arith_mode: ArithMode::CheckOverflow,
            result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
            flags,
            operand_speculation,
        };
    }

    // Prediction propagation (`ValueAdd` case, `DFGPredictionPropagationPhase`):
    // the result-behaviour flags merged from the profile pick the branch —
    // non-numeric result -> SpecString, heap BigInt result -> SpecHeapBigInt,
    // otherwise both operands number-typed -> double, else the catch-all.
    if flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
        && !flags.may_have_double_result()
        && operands_all_non_number(preds, profile)
    {
        return AddResultPrediction {
            kind: ResultKind::String,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::STRING),
            flags,
            operand_speculation,
        };
    }
    if flags.may_have_bigint_result()
        && (binary_arith_should_speculate_heap_bigint(preds)
            || (operands_all_bigint(preds, profile)))
    {
        return AddResultPrediction {
            kind: ResultKind::HeapBigInt,
            arith_mode: ArithMode::NotSet,
            result: SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            flags,
            operand_speculation,
        };
    }
    // Both operands number-kind (Int32 or double observed, no non-number):
    // the propagation predicts a number result — double, because Int32 was
    // already ruled out above. A mixed site (double AND non-numeric observed)
    // is not number-only, so it stays on the generic path.
    if operand_number_kind(lhs_obs_of(profile))
        && operand_number_kind(rhs_obs_of(profile))
        && !flags.may_have_non_numeric_result()
        && !flags.may_have_bigint_result()
        && !lhs_obs_of(profile).saw_non_number()
        && !rhs_obs_of(profile).saw_non_number()
    {
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs),
            flags,
            operand_speculation,
        };
    }
    // A mixed site (some operand ever seen as a non-number) is not a pure
    // number speculation, so the full-number branch does not apply; fall
    // through to the generic value path.
    let any_non_number = profile.is_some_and(|p| {
        p.lhs_observed_type().saw_non_number() || p.rhs_observed_type().saw_non_number()
    });
    if !any_non_number
        && preds.lhs.is_full_number_or_boolean()
        && preds.rhs.is_full_number_or_boolean()
    {
        return AddResultPrediction {
            kind: ResultKind::Double,
            arith_mode: ArithMode::DoOverflow,
            result: SpeculatedType::speculated_double_type_for_predictions(preds.lhs, preds.rhs),
            flags,
            operand_speculation,
        };
    }

    // Generic path: ValueAdd stays a JS value (`operationValueAdd`).
    let result = if flags.may_have_non_int_result()
        || preds.lhs.intersects(SpeculatedType::BYTECODE_DOUBLE)
        || preds.rhs.intersects(SpeculatedType::BYTECODE_DOUBLE)
    {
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

/// Lower one decoded `op_add` instruction into a predicted site.
pub fn lower_add_instruction(
    inst: Instruction<'_>,
    profiles: &[BinaryArithProfile],
) -> Result<DfgAddSite, DfgError> {
    let offset = inst.offset();
    if inst.opcode().id != OP_ADD {
        return Err(DfgError::SchemaMismatch {
            offset,
            opcode: inst.opcode(),
        });
    }
    let (_dst, _lhs, _rhs, profile_index, operand_types) = add_operands(inst)?;
    let _ = (_dst, _lhs, _rhs);
    let profile =
        profiles
            .get(profile_index as usize)
            .copied()
            .ok_or(DfgError::ProfileOutOfRange {
                offset,
                profile_index,
                len: profiles.len(),
            })?;
    // With no feedback at all the site still has a slot (bits == 0); the
    // original reads it and finds no observations, so pass it through as
    // `Some(empty)` rather than `None` — `None` is reserved for a caller
    // that has no profile table.
    let prediction = predict_add(operand_types, Some(profile), NodeFlags::empty());
    Ok(DfgAddSite {
        offset,
        profile_index,
        operand_types,
        prediction,
    })
}

/// Lower every `op_add` in a bytecode stream (`lower_stream_adds` analogue).
pub fn lower_stream_adds(
    stream: &[u8],
    profiles: &[BinaryArithProfile],
) -> Result<DfgAddPlan, DfgError> {
    let mut sites = Vec::new();
    for item in instructions(stream) {
        let inst = item.map_err(|error| DfgError::Decode {
            offset: sites.len(),
            error,
        })?;
        if inst.opcode().id == OP_ADD {
            sites.push(lower_add_instruction(inst, profiles)?);
        }
    }
    Ok(DfgAddPlan { sites })
}

/// Consume a compiled [`Script`]'s real interpreter profile table and lower
/// every `op_add` in its entry stream, mirroring how the DFG reads
/// `binaryArithProfileForBytecodeIndex` from the profiled block.
pub fn lower_script_adds(script: &Script) -> Result<DfgAddPlan, DfgError> {
    lower_stream_adds(
        &script.bytecode().bytes,
        &pinned_profiles(script.arithmetic_profiles()),
    )
}

/// Lower every `op_add` in a function's own bytecode stream using that
/// function's real profile table (the analogue of lowering an inlined
/// `CodeBlock`'s `binaryArithProfileForBytecodeIndex` slots).
pub fn lower_function_adds(
    code: &crate::emitter::Bytecode,
    profiles: &[crate::interpreter::BinaryArithProfile],
) -> Result<DfgAddPlan, DfgError> {
    lower_stream_adds(&code.bytes, &pinned_profiles(profiles))
}

/// Freeze the interpreter's live profile slots into the pinned validated
/// layout, exactly as `lower_script_adds` in the baseline port does.
#[must_use]
pub fn pinned_profiles(
    sites: &[crate::interpreter::BinaryArithProfile],
) -> Vec<BinaryArithProfile> {
    sites
        .iter()
        .map(|site| {
            BinaryArithProfile::from_bits(site.bits())
                .expect("interpreter uses the pinned BinaryArithProfile layout")
        })
        .collect()
}

/// `ObservedResults::isInt52Overflow`-based classification of an observed
/// double result, for tests and callers that need the profile semantics.
#[must_use]
pub fn int52_overflow_of(value: f64) -> bool {
    crate::baseline::ObservedResults::is_int52_overflow(value)
}

/// Whether a double converts exactly to Int52 (`isInt52`), used by the Int52
/// speculation guard.
#[must_use]
pub fn double_is_int52(value: f64) -> bool {
    is_int52(value)
}

/// Exact Int52 conversion (`tryConvertToInt52`).
#[must_use]
pub fn double_to_int52(value: f64) -> Option<i64> {
    try_convert_to_int52(value)
}
