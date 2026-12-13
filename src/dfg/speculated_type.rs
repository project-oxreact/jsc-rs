// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/bytecode/SpeculatedType.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! `SpeculatedType` (`bytecode/SpeculatedType.h`), restricted to the subsets
//! that `DFGPredictionPropagationPhase` can assign to an add node.

/// Speculated type of a DFG node edge (`SpeculatedType`, `u64` bit set).
///
/// Only the bits the add prediction needs are modeled; the full 64-bit domain
/// of the original is preserved in `bits`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SpeculatedType(u64);

impl SpeculatedType {
    /// `SpecNone`.
    pub const NONE: u64 = 0;
    /// `SpecFinalObject`.
    pub const FINAL_OBJECT: u64 = 1 << 0;
    /// `SpecArray`.
    pub const ARRAY: u64 = 1 << 1;
    /// `SpecFunction`.
    pub const FUNCTION: u64 = 1 << 2;
    /// `SpecObjectOther`.
    pub const OBJECT_OTHER: u64 = 1 << 31;
    /// `SpecObject` (bits 0..=31 cover all JSObject subtypes in `SpeculatedType.h`).
    pub const OBJECT: u64 = 0xFFFF_FFFF;
    /// `SpecStringIdent | SpecStringVar` (`SpecString`).
    pub const STRING: u64 = (1 << 32) | (1 << 33) | (1 << 34);
    /// `SpecSymbol`.
    pub const SYMBOL: u64 = 1 << 35;
    /// `SpecBoolInt32 | SpecNonBoolInt32` (`SpecInt32Only`).
    pub const INT32_ONLY: u64 = (1 << 37) | (1 << 38);
    /// `SpecInt32AsInt52 | SpecNonInt32AsInt52` (`SpecInt52Any`).
    pub const INT52_ANY: u64 = (1 << 39) | (1 << 40);
    /// `SpecAnyIntAsDouble`.
    pub const ANY_INT_AS_DOUBLE: u64 = 1 << 41;
    /// `SpecNonIntAsDouble`.
    pub const NON_INT_AS_DOUBLE: u64 = 1 << 42;
    /// `SpecDoublePureNaN`.
    pub const DOUBLE_PURE_NAN: u64 = 1 << 43;
    /// `SpecDoubleImpureNaN`.
    pub const DOUBLE_IMPURE_NAN: u64 = 1 << 44;
    /// `SpecDoubleReal | SpecDoublePureNaN` (`SpecBytecodeDouble`).
    pub const BYTECODE_DOUBLE: u64 =
        Self::ANY_INT_AS_DOUBLE | Self::NON_INT_AS_DOUBLE | Self::DOUBLE_PURE_NAN;
    /// `SpecInt32Only | SpecBytecodeDouble` (`SpecBytecodeNumber`).
    pub const BYTECODE_NUMBER: u64 = Self::INT32_ONLY | Self::BYTECODE_DOUBLE;
    /// `SpecInt52Any | SpecInt32Only | SpecAnyIntAsDouble` (`SpecIntAnyFormat`).
    pub const INT_ANY_FORMAT: u64 = Self::INT52_ANY | Self::INT32_ONLY | Self::ANY_INT_AS_DOUBLE;
    /// `SpecIntAnyFormat | SpecFullDouble` (`SpecFullNumber`).
    pub const FULL_NUMBER: u64 =
        Self::INT_ANY_FORMAT | Self::BYTECODE_DOUBLE | Self::DOUBLE_IMPURE_NAN;
    /// `SpecBoolean`.
    pub const BOOLEAN: u64 = 1 << 45;
    /// `SpecOther` (null or undefined).
    pub const OTHER: u64 = 1 << 46;
    /// `SpecBoolean | SpecOther` (`SpecMisc`).
    pub const MISC: u64 = Self::BOOLEAN | Self::OTHER;
    /// `SpecHeapBigInt` (`SpecBigInt`).
    pub const HEAP_BIGINT: u64 = 1 << 48;
    /// `SpecCell` (`SpecObject | SpecString | SpecSymbol | SpecHeapBigInt`).
    pub const CELL: u64 = Self::OBJECT | Self::STRING | Self::SYMBOL | Self::HEAP_BIGINT;
    /// `SpecBytecodeTop` (all bytecode-observable JS value types).
    pub const BYTECODE_TOP: u64 = Self::CELL | Self::BYTECODE_NUMBER | Self::MISC;

    /// `SpecNone`: nothing known.
    #[must_use]
    pub const fn none() -> Self {
        Self(Self::NONE)
    }

    /// Raw `SpeculatedType` bits.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Rebuild a type from raw bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// Whether no bits are set (`!prediction` in the original's `if (left && right)`).
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.0 == Self::NONE
    }

    /// Whether any of `bits` are set.
    #[must_use]
    pub const fn intersects(self, bits: u64) -> bool {
        self.0 & bits != 0
    }

    /// Whether `bits` are all set (`prediction & mask == mask`).
    #[must_use]
    pub const fn contains(self, bits: u64) -> bool {
        self.0 & bits == bits
    }

    /// Union of two predictions (`mergePrediction` accumulates by union).
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `isFullNumberOrBooleanSpeculation(type)`.
    #[must_use]
    pub const fn is_full_number_or_boolean(self) -> bool {
        self.0 != 0 && self.0 & !(Self::FULL_NUMBER | Self::BOOLEAN) == 0
    }

    /// `isFullNumberOrBooleanSpeculationExpectingDefined(type)`.
    #[must_use]
    pub const fn is_full_number_or_boolean_expecting_defined(self) -> bool {
        self.is_full_number_or_boolean() && self.0 & Self::OTHER == 0
    }

    /// `isInt32OrBooleanSpeculation(type)`.
    #[must_use]
    pub const fn is_int32_or_boolean(self) -> bool {
        !self.is_none() && self.0 & !(Self::BOOLEAN | Self::INT32_ONLY) == 0
    }

    /// `isInt32OrBooleanSpeculationForArithmetic(type)`: no full-double,
    /// non-Int52 or BigInt bits (`DFGNode.h`).
    #[must_use]
    pub const fn is_int32_or_boolean_for_arithmetic(self) -> bool {
        self.0 & (Self::BYTECODE_DOUBLE | Self::DOUBLE_IMPURE_NAN | (1 << 40) | Self::HEAP_BIGINT)
            == 0
    }

    /// `isStringSpeculation(type)` — non-empty and only `SpecString` bits.
    #[must_use]
    pub const fn is_string(self) -> bool {
        self.0 != 0 && self.0 & !Self::STRING == 0
    }

    /// `isInt32OrBooleanSpeculationExpectingDefined(type, mayHaveDoubleResult)`
    /// (`DFGNode.h`).
    #[must_use]
    pub const fn is_int32_or_boolean_expecting_defined(self, may_have_double_result: bool) -> bool {
        let q = self.0 & !Self::OTHER;
        if q != 0 && q & !(Self::BOOLEAN | Self::INT32_ONLY) == 0 {
            return true;
        }
        if !may_have_double_result {
            let r = self.0 & !(Self::DOUBLE_PURE_NAN | Self::DOUBLE_IMPURE_NAN) & !Self::OTHER;
            if r != 0 && r & !(Self::BOOLEAN | Self::INT32_ONLY) == 0 {
                return true;
            }
        }
        false
    }

    /// `isBigIntSpeculation(type)` (`isHeapBigIntSpeculation`).
    #[must_use]
    pub const fn is_bigint(self) -> bool {
        self.0 == Self::HEAP_BIGINT
    }

    /// `isHeapBigIntSpeculation(type)`.
    #[must_use]
    pub const fn is_heap_bigint(self) -> bool {
        self.is_bigint()
    }

    /// `speculatedDoubleTypeForPredictions(left, right)` for the add cases:
    /// both sides bytecode doubles yields `SpecBytecodeDouble` (the impure-NaN
    /// bit is not part of bytecode doubles).
    #[must_use]
    pub const fn speculated_double_type_for_predictions(left: Self, right: Self) -> Self {
        let _ = (left, right);
        Self(Self::BYTECODE_DOUBLE)
    }
}
