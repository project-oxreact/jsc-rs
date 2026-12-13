// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/parser/ResultType.h
//   Source/JavaScriptCore/bytecode/ArithProfile.h
//   Source/JavaScriptCore/jit/SnippetOperand.h
// See WEBKIT-LICENSES for complete original notices and terms.

use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

/// Static bytecode operand type estimate (`parser/ResultType.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResultType(u8);

impl ResultType {
    pub const TYPE_INT32: u8 = 1 << 0;
    pub const TYPE_MAYBE_NUMBER: u8 = 1 << 1;
    pub const TYPE_MAYBE_STRING: u8 = 1 << 2;
    pub const TYPE_MAYBE_BIGINT: u8 = 1 << 3;
    pub const TYPE_MAYBE_NULL: u8 = 1 << 4;
    pub const TYPE_MAYBE_BOOL: u8 = 1 << 5;
    pub const TYPE_MAYBE_OTHER: u8 = 1 << 6;

    pub const TYPE_BITS: u8 = Self::TYPE_MAYBE_NUMBER
        | Self::TYPE_MAYBE_STRING
        | Self::TYPE_MAYBE_BIGINT
        | Self::TYPE_MAYBE_NULL
        | Self::TYPE_MAYBE_BOOL
        | Self::TYPE_MAYBE_OTHER;

    pub const NUM_BITS_NEEDED: u32 = 7;

    /// Validate raw `ResultType` bits against the 7-bit JSC domain.
    ///
    /// Rejects bit 7, empty masks with no `TYPE_BITS`, and `TYPE_INT32` without
    /// `TYPE_MAYBE_NUMBER`.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        let valid_mask = (1u8 << Self::NUM_BITS_NEEDED) - 1;
        if bits & !valid_mask != 0 {
            return None;
        }
        if bits & Self::TYPE_BITS == 0 {
            return None;
        }
        if bits & Self::TYPE_INT32 != 0 && bits & Self::TYPE_MAYBE_NUMBER == 0 {
            return None;
        }
        Some(Self(bits))
    }

    #[must_use]
    pub const fn unknown() -> Self {
        Self(Self::TYPE_BITS)
    }

    #[must_use]
    pub const fn number() -> Self {
        Self(Self::TYPE_MAYBE_NUMBER)
    }

    #[must_use]
    pub const fn number_is_int32() -> Self {
        Self(Self::TYPE_INT32 | Self::TYPE_MAYBE_NUMBER)
    }

    #[must_use]
    pub const fn string() -> Self {
        Self(Self::TYPE_MAYBE_STRING)
    }

    #[must_use]
    pub const fn string_or_number() -> Self {
        Self(Self::TYPE_MAYBE_NUMBER | Self::TYPE_MAYBE_STRING)
    }

    #[must_use]
    pub const fn add_result() -> Self {
        Self(Self::TYPE_MAYBE_NUMBER | Self::TYPE_MAYBE_STRING | Self::TYPE_MAYBE_BIGINT)
    }

    #[must_use]
    pub const fn bigint() -> Self {
        Self(Self::TYPE_MAYBE_BIGINT)
    }

    #[must_use]
    pub const fn boolean() -> Self {
        Self(Self::TYPE_MAYBE_BOOL)
    }

    #[must_use]
    pub const fn null() -> Self {
        Self(Self::TYPE_MAYBE_NULL)
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_int32(self) -> bool {
        self.0 & Self::TYPE_INT32 != 0
    }

    #[must_use]
    pub const fn might_be_number(self) -> bool {
        self.0 & Self::TYPE_MAYBE_NUMBER != 0
    }

    #[must_use]
    pub const fn might_be_string(self) -> bool {
        self.0 & Self::TYPE_MAYBE_STRING != 0
    }

    #[must_use]
    pub const fn might_be_bigint(self) -> bool {
        self.0 & Self::TYPE_MAYBE_BIGINT != 0
    }

    #[must_use]
    pub const fn is_not_number(self) -> bool {
        !self.might_be_number()
    }

    #[must_use]
    pub const fn definitely_is_number(self) -> bool {
        (self.0 & Self::TYPE_BITS) == Self::TYPE_MAYBE_NUMBER
    }

    #[must_use]
    pub const fn definitely_is_string(self) -> bool {
        (self.0 & Self::TYPE_BITS) == Self::TYPE_MAYBE_STRING
    }

    #[must_use]
    pub const fn definitely_is_boolean(self) -> bool {
        (self.0 & Self::TYPE_BITS) == Self::TYPE_MAYBE_BOOL
    }

    #[must_use]
    pub const fn definitely_is_bigint(self) -> bool {
        (self.0 & Self::TYPE_BITS) == Self::TYPE_MAYBE_BIGINT
    }
}

impl Default for ResultType {
    fn default() -> Self {
        Self::unknown()
    }
}

/// Pair of validated static operand types decoded from `op_add`'s `operandTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct OperandTypes {
    pub first: ResultType,
    pub second: ResultType,
}

impl OperandTypes {
    #[must_use]
    pub const fn new(first: ResultType, second: ResultType) -> Self {
        Self { first, second }
    }

    #[must_use]
    pub const fn from_raw_pair(first: u8, second: u8) -> Option<Self> {
        let (Some(first), Some(second)) =
            (ResultType::from_bits(first), ResultType::from_bits(second))
        else {
            return None;
        };
        Some(Self { first, second })
    }
}

/// Operand type profile bits recorded by `BinaryArithProfile` (`bytecode/ArithProfile.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ObservedType(u8);

impl ObservedType {
    pub const EMPTY: Self = Self(0x0);
    pub const INT32: Self = Self(0x1);
    /// Non-Int32 number (IEEE double, including `-0.0`, fractions, NaN, Infinity).
    pub const NUMBER: Self = Self(0x2);
    pub const NON_NUMBER: Self = Self(0x4);

    pub const NUM_BITS_NEEDED: u32 = 3;
    const MASK: u8 = (1 << Self::NUM_BITS_NEEDED) - 1;

    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::MASK != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn saw_int32(self) -> bool {
        self.0 & Self::INT32.0 != 0
    }

    #[must_use]
    pub const fn is_only_int32(self) -> bool {
        self.0 == Self::INT32.0
    }

    #[must_use]
    pub const fn saw_number(self) -> bool {
        self.0 & Self::NUMBER.0 != 0
    }

    #[must_use]
    pub const fn is_only_number(self) -> bool {
        self.0 == Self::NUMBER.0
    }

    #[must_use]
    pub const fn saw_non_number(self) -> bool {
        self.0 & Self::NON_NUMBER.0 != 0
    }

    #[must_use]
    pub const fn is_only_non_number(self) -> bool {
        self.0 == Self::NON_NUMBER.0
    }

    #[must_use]
    pub const fn with_int32(self) -> Self {
        Self(self.0 | Self::INT32.0)
    }

    #[must_use]
    pub const fn with_number(self) -> Self {
        Self(self.0 | Self::NUMBER.0)
    }

    #[must_use]
    pub const fn with_non_number(self) -> Self {
        Self(self.0 | Self::NON_NUMBER.0)
    }

    #[must_use]
    pub const fn without_non_number(self) -> Self {
        Self(self.0 & !Self::NON_NUMBER.0)
    }
}

/// Output observation bits recorded by `ArithProfile` (`bytecode/ArithProfile.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ObservedResults(u8);

impl ObservedResults {
    pub const NON_NEG_ZERO_DOUBLE: u8 = 1 << 0;
    pub const NEG_ZERO_DOUBLE: u8 = 1 << 1;
    pub const NON_NUMERIC: u8 = 1 << 2;
    pub const INT32_OVERFLOW: u8 = 1 << 3;
    pub const INT52_OVERFLOW: u8 = 1 << 4;
    pub const HEAP_BIGINT: u8 = 1 << 5;

    pub const NUM_BITS_NEEDED: u32 = 6;
    const MASK: u8 = (1 << Self::NUM_BITS_NEEDED) - 1;

    /// `ObservedResults::int52OverflowPoint` (`2^51`).
    pub const INT52_OVERFLOW_POINT: i64 = 1i64 << (crate::values::NUMBER_OF_INT52_BITS - 1);

    /// Exact port of `ObservedResults::isInt52Overflow` (`ArithProfile.h:83-89`).
    #[must_use]
    pub const fn is_int52_overflow(value: f64) -> bool {
        let overflow_point = Self::INT52_OVERFLOW_POINT as f64;
        let bits = value.to_bits();
        bits != (-overflow_point).to_bits() && (bits << 1) >= (overflow_point.to_bits() << 1)
    }

    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::MASK != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn did_observe_non_int32(self) -> bool {
        self.0
            & (Self::NON_NEG_ZERO_DOUBLE
                | Self::NEG_ZERO_DOUBLE
                | Self::NON_NUMERIC
                | Self::HEAP_BIGINT)
            != 0
    }

    #[must_use]
    pub const fn did_observe_double(self) -> bool {
        self.0 & (Self::NON_NEG_ZERO_DOUBLE | Self::NEG_ZERO_DOUBLE) != 0
    }

    #[must_use]
    pub const fn did_observe_non_neg_zero_double(self) -> bool {
        self.0 & Self::NON_NEG_ZERO_DOUBLE != 0
    }

    #[must_use]
    pub const fn did_observe_neg_zero_double(self) -> bool {
        self.0 & Self::NEG_ZERO_DOUBLE != 0
    }

    #[must_use]
    pub const fn did_observe_non_numeric(self) -> bool {
        self.0 & Self::NON_NUMERIC != 0
    }

    #[must_use]
    pub const fn did_observe_heap_bigint(self) -> bool {
        self.0 & Self::HEAP_BIGINT != 0
    }

    #[must_use]
    pub const fn did_observe_int32_overflow(self) -> bool {
        self.0 & Self::INT32_OVERFLOW != 0
    }

    #[must_use]
    pub const fn did_observe_int52_overflow(self) -> bool {
        self.0 & Self::INT52_OVERFLOW != 0
    }
}

/// 16-bit arithmetic profile for binary opcodes (`bytecode/ArithProfile.h`).
///
/// Layout:
/// - bits 0..=5: [`ObservedResults`]
/// - bits 6..=8: RHS [`ObservedType`]
/// - bits 9..=11: LHS [`ObservedType`]
/// - bit 12: `specialFastPathBit`
/// - bits 13..=15: unused (zero)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BinaryArithProfile(u16);

impl BinaryArithProfile {
    const RHS_SHIFT: u32 = ObservedResults::NUM_BITS_NEEDED;
    const LHS_SHIFT: u32 = Self::RHS_SHIFT + ObservedType::NUM_BITS_NEEDED;
    const OBSERVED_TYPE_MASK: u16 = (1 << ObservedType::NUM_BITS_NEEDED) - 1;
    const CLEAR_RHS_MASK: u16 = !(Self::OBSERVED_TYPE_MASK << Self::RHS_SHIFT);
    const CLEAR_LHS_MASK: u16 = !(Self::OBSERVED_TYPE_MASK << Self::LHS_SHIFT);
    pub const SPECIAL_FAST_PATH_BIT: u16 = 1 << (Self::LHS_SHIFT + ObservedType::NUM_BITS_NEEDED);
    const VALID_MASK: u16 = (Self::SPECIAL_FAST_PATH_BIT << 1) - 1;

    #[must_use]
    pub const fn new() -> Self {
        Self(0)
    }

    #[must_use]
    pub const fn from_bits(bits: u16) -> Option<Self> {
        if bits & !Self::VALID_MASK != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    #[must_use]
    pub const fn with_observed_types(lhs: ObservedType, rhs: ObservedType) -> Self {
        Self(((lhs.bits() as u16) << Self::LHS_SHIFT) | ((rhs.bits() as u16) << Self::RHS_SHIFT))
    }

    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[must_use]
    pub const fn observed_results(self) -> ObservedResults {
        ObservedResults((self.0 & ((1 << ObservedResults::NUM_BITS_NEEDED) - 1)) as u8)
    }

    #[must_use]
    pub const fn lhs_observed_type(self) -> ObservedType {
        ObservedType(((self.0 >> Self::LHS_SHIFT) & Self::OBSERVED_TYPE_MASK) as u8)
    }

    #[must_use]
    pub const fn rhs_observed_type(self) -> ObservedType {
        ObservedType(((self.0 >> Self::RHS_SHIFT) & Self::OBSERVED_TYPE_MASK) as u8)
    }

    #[must_use]
    pub const fn is_observed_type_empty(self) -> bool {
        self.lhs_observed_type().is_empty() && self.rhs_observed_type().is_empty()
    }

    #[must_use]
    pub const fn took_special_fast_path(self) -> bool {
        self.0 & Self::SPECIAL_FAST_PATH_BIT != 0
    }

    pub fn set_lhs_observed_type(&mut self, ty: ObservedType) {
        self.0 = (self.0 & Self::CLEAR_LHS_MASK) | ((ty.bits() as u16) << Self::LHS_SHIFT);
    }

    pub fn set_rhs_observed_type(&mut self, ty: ObservedType) {
        self.0 = (self.0 & Self::CLEAR_RHS_MASK) | ((ty.bits() as u16) << Self::RHS_SHIFT);
    }

    pub fn lhs_saw_int32(&mut self) {
        self.set_lhs_observed_type(self.lhs_observed_type().with_int32());
    }

    pub fn lhs_saw_number(&mut self) {
        self.set_lhs_observed_type(self.lhs_observed_type().with_number());
    }

    pub fn lhs_saw_non_number(&mut self) {
        self.set_lhs_observed_type(self.lhs_observed_type().with_non_number());
    }

    pub fn rhs_saw_int32(&mut self) {
        self.set_rhs_observed_type(self.rhs_observed_type().with_int32());
    }

    pub fn rhs_saw_number(&mut self) {
        self.set_rhs_observed_type(self.rhs_observed_type().with_number());
    }

    pub fn rhs_saw_non_number(&mut self) {
        self.set_rhs_observed_type(self.rhs_observed_type().with_non_number());
    }

    /// Record LHS and RHS operand types as in `BinaryArithProfile::observeLHSAndRHS`.
    pub fn observe_lhs_and_rhs(&mut self, lhs: &RuntimeValue, rhs: &RuntimeValue) {
        observe_operand_bits(lhs, self, true);
        observe_operand_bits(rhs, self, false);
    }

    /// Scalar convenience mirror of [`Self::observe_lhs_and_rhs`].
    pub fn observe_lhs_and_rhs_bits(&mut self, lhs: ValueBits, rhs: ValueBits) {
        observe_scalar_operand(lhs, self, true);
        observe_scalar_operand(rhs, self, false);
    }

    /// Record the slow-path result as in `ArithProfile::observeResult`.
    pub fn observe_result(&mut self, result: &RuntimeValue) {
        match result {
            RuntimeValue::Scalar(word) => self.observe_result_bits(*word),
            RuntimeValue::BigInt(_) => self.0 |= u16::from(ObservedResults::HEAP_BIGINT),
            RuntimeValue::String(_)
            | RuntimeValue::Rope(_)
            | RuntimeValue::Object(_)
            | RuntimeValue::Symbol(_)
            | RuntimeValue::RegExp { .. } => {
                self.0 |= u16::from(ObservedResults::NON_NUMERIC);
            }
        }
    }

    /// Record a scalar slow-path result as in `ArithProfile::observeResult`.
    pub fn observe_result_bits(&mut self, word: ValueBits) {
        if word.is_int32() {
            return;
        }
        if let Some(number) = word.as_number() {
            self.0 |= u16::from(
                ObservedResults::INT32_OVERFLOW
                    | ObservedResults::NON_NEG_ZERO_DOUBLE
                    | ObservedResults::NEG_ZERO_DOUBLE,
            );
            if ObservedResults::is_int52_overflow(number) {
                self.0 |= u16::from(ObservedResults::INT52_OVERFLOW);
            }
            return;
        }
        self.0 |= u16::from(ObservedResults::NON_NUMERIC);
    }
}

fn observe_scalar_operand(word: ValueBits, profile: &mut BinaryArithProfile, is_lhs: bool) {
    if word.is_number() {
        if word.is_int32() {
            if is_lhs {
                profile.lhs_saw_int32();
            } else {
                profile.rhs_saw_int32();
            }
        } else if is_lhs {
            profile.lhs_saw_number();
        } else {
            profile.rhs_saw_number();
        }
    } else if is_lhs {
        profile.lhs_saw_non_number();
    } else {
        profile.rhs_saw_non_number();
    }
}

fn observe_operand_bits(value: &RuntimeValue, profile: &mut BinaryArithProfile, is_lhs: bool) {
    match value {
        RuntimeValue::Scalar(word) => observe_scalar_operand(*word, profile, is_lhs),
        _ => {
            if is_lhs {
                profile.lhs_saw_non_number();
            } else {
                profile.rhs_saw_non_number();
            }
        }
    }
}

/// Operand descriptor passed to `JITAddGenerator` (`jit/SnippetOperand.h`).
///
/// For `op_add`, `JIT::emitMathICFast` only specializes constant Int32 values
/// (`isOperandConstantInt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SnippetOperand {
    result_type: ResultType,
    const_int32: Option<i32>,
}

impl SnippetOperand {
    #[must_use]
    pub const fn new(result_type: ResultType) -> Self {
        Self {
            result_type,
            const_int32: None,
        }
    }

    pub fn set_const_int32(&mut self, value: i32) {
        self.const_int32 = Some(value);
    }

    #[must_use]
    pub const fn result_type(self) -> ResultType {
        self.result_type
    }

    #[must_use]
    pub const fn might_be_number(self) -> bool {
        self.result_type.might_be_number()
    }

    #[must_use]
    pub const fn definitely_is_number(self) -> bool {
        self.result_type.definitely_is_number()
    }

    #[must_use]
    pub const fn is_const_int32(self) -> bool {
        self.const_int32.is_some()
    }

    #[must_use]
    pub const fn as_const_int32(self) -> Option<i32> {
        self.const_int32
    }

    /// `SnippetOperand::isPositiveConstInt32`: `JITAddGenerator` only skips
    /// loading a constant operand on the fast path when it is strictly positive.
    #[must_use]
    pub const fn is_positive_const_int32(self) -> bool {
        matches!(self.const_int32, Some(v) if v > 0)
    }
}
