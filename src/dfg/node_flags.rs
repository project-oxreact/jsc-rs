// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/DFGNodeFlags.h
//   Source/JavaScriptCore/dfg/DFGByteCodeParser.cpp (makeSafe)
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! `NodeFlags` (`dfg/DFGNodeFlags.h`): result-behaviour bits merged by
//! `ByteCodeParser::makeSafe` from the arithmetic profile, plus the bytecode
//! backward-propagation usage bits that gate Int32/Int52 speculation.

use crate::baseline::{ObservedResults, ObservedType};

/// Where a rare-case observation came from (`RareCaseProfilingSource`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RareCaseProfilingSource {
    /// Slow-case counting in the baseline JIT.
    BaselineRareCase,
    /// OSR exit profiles.
    DfgRareCase,
    /// Either of the above.
    AllRareCases,
}

/// `NodeFlags` subset relevant to arithmetic result prediction
/// (`DFGNodeFlags.h`). Behaviour bits come from the profile via `makeSafe`;
/// usage bits model backward propagation from the consuming bytecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NodeFlags(u32);

impl NodeFlags {
    /// `NodeMayHaveDoubleResult`.
    pub const MAY_HAVE_DOUBLE_RESULT: u32 = 0x0000_0020;
    /// `NodeMayOverflowInt52`.
    pub const MAY_OVERFLOW_INT52: u32 = 0x0000_0040;
    /// `NodeMayOverflowInt32InBaseline`.
    pub const MAY_OVERFLOW_INT32_IN_BASELINE: u32 = 0x0000_0080;
    /// `NodeMayOverflowInt32InDFG`.
    pub const MAY_OVERFLOW_INT32_IN_DFG: u32 = 0x0000_0100;
    /// `NodeMayNegZeroInBaseline`.
    pub const MAY_NEG_ZERO_IN_BASELINE: u32 = 0x0000_0200;
    /// `NodeMayNegZeroInDFG`.
    pub const MAY_NEG_ZERO_IN_DFG: u32 = 0x0000_0400;
    /// `NodeMayHaveHeapBigIntResult`.
    pub const MAY_HAVE_HEAP_BIGINT_RESULT: u32 = 0x0000_1000;
    /// `NodeMayHaveNonNumericResult`.
    pub const MAY_HAVE_NON_NUMERIC_RESULT: u32 = 0x0000_2000;

    /// `NodeBytecodeUsesAsNumber`.
    pub const BYTECODE_USES_AS_NUMBER: u32 = 0x0000_4000;
    /// `NodeBytecodeNeedsNegZero`.
    pub const BYTECODE_NEEDS_NEG_ZERO: u32 = 0x0000_8000;
    /// `NodeBytecodeNeedsNaNOrInfinity`.
    pub const BYTECODE_NEEDS_NAN_OR_INFINITY: u32 = 0x0001_0000;
    /// `NodeBytecodeUsesAsOther`.
    pub const BYTECODE_USES_AS_OTHER: u32 = 0x0002_0000;
    /// `NodeBytecodeUsesAsInt`.
    pub const BYTECODE_USES_AS_INT: u32 = 0x0004_0000;
    /// `NodeBytecodePrefersArrayIndex`.
    pub const BYTECODE_PREFERS_ARRAY_INDEX: u32 = 0x0008_0000;
    /// `NodeBytecodeUsesAsValue` (`UsesAsNumber | NeedsNegZero | NeedsNaNOrInfinity | UsesAsOther`).
    pub const BYTECODE_USES_AS_VALUE: u32 = Self::BYTECODE_USES_AS_NUMBER
        | Self::BYTECODE_NEEDS_NEG_ZERO
        | Self::BYTECODE_NEEDS_NAN_OR_INFINITY
        | Self::BYTECODE_USES_AS_OTHER;
    /// `NodeBytecodeUsesAsArrayIndex`.
    pub const BYTECODE_USES_AS_ARRAY_INDEX: u32 = Self::BYTECODE_USES_AS_NUMBER
        | Self::BYTECODE_NEEDS_NAN_OR_INFINITY
        | Self::BYTECODE_USES_AS_OTHER
        | Self::BYTECODE_USES_AS_INT
        | Self::BYTECODE_PREFERS_ARRAY_INDEX;

    const BEHAVIOR_MASK: u32 = Self::MAY_HAVE_DOUBLE_RESULT
        | Self::MAY_OVERFLOW_INT52
        | Self::MAY_OVERFLOW_INT32_IN_BASELINE
        | Self::MAY_OVERFLOW_INT32_IN_DFG
        | Self::MAY_NEG_ZERO_IN_BASELINE
        | Self::MAY_NEG_ZERO_IN_DFG
        | Self::MAY_HAVE_HEAP_BIGINT_RESULT
        | Self::MAY_HAVE_NON_NUMERIC_RESULT;
    const BACK_PROP_MASK: u32 = Self::BYTECODE_USES_AS_NUMBER
        | Self::BYTECODE_NEEDS_NEG_ZERO
        | Self::BYTECODE_NEEDS_NAN_OR_INFINITY
        | Self::BYTECODE_USES_AS_OTHER
        | Self::BYTECODE_USES_AS_INT
        | Self::BYTECODE_PREFERS_ARRAY_INDEX;

    /// Empty flags: no observations, no usage constraints.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Raw `NodeFlags` bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Rebuild flags from raw bits, keeping only the known mask.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & (Self::BEHAVIOR_MASK | Self::BACK_PROP_MASK))
    }

    /// `mergeFlags`: union the given bits in.
    pub fn merge(&mut self, bits: u32) {
        self.0 |= bits & (Self::BEHAVIOR_MASK | Self::BACK_PROP_MASK);
    }

    /// `clearFlags`: clear the given bits.
    pub fn clear(&mut self, bits: u32) {
        self.0 &= !bits;
    }

    /// Back-propagation usage bits only (`flags & NodeBytecodeBackPropMask`).
    #[must_use]
    pub const fn back_prop_flags(self) -> Self {
        Self(self.0 & Self::BACK_PROP_MASK)
    }

    const fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    /// `Node::mayHaveDoubleResult`.
    #[must_use]
    pub const fn may_have_double_result(self) -> bool {
        self.has(Self::MAY_HAVE_DOUBLE_RESULT)
    }

    /// `Node::mayHaveNonNumericResult`.
    #[must_use]
    pub const fn may_have_non_numeric_result(self) -> bool {
        self.has(Self::MAY_HAVE_NON_NUMERIC_RESULT)
    }

    /// `Node::mayHaveBigIntResult` (`mayHaveHeapBigIntResult`).
    #[must_use]
    pub const fn may_have_bigint_result(self) -> bool {
        self.has(Self::MAY_HAVE_HEAP_BIGINT_RESULT)
    }

    /// `Node::mayHaveNonIntResult`.
    #[must_use]
    pub const fn may_have_non_int_result(self) -> bool {
        self.0
            & (Self::MAY_HAVE_DOUBLE_RESULT
                | Self::MAY_HAVE_NON_NUMERIC_RESULT
                | Self::MAY_HAVE_HEAP_BIGINT_RESULT)
            != 0
    }

    /// `Node::arithNodeFlags()` — the behaviour and back-prop bits.
    #[must_use]
    pub const fn arith_node_flags(self) -> u32 {
        self.0 & (Self::BEHAVIOR_MASK | Self::BACK_PROP_MASK)
    }

    /// `bytecodeUsesAsNumber(flags)`.
    #[must_use]
    pub const fn bytecode_uses_as_number(self) -> bool {
        self.has(Self::BYTECODE_USES_AS_NUMBER)
    }

    /// `bytecodeCanTruncateInteger(flags)`.
    #[must_use]
    pub const fn bytecode_can_truncate_integer(self) -> bool {
        !self.bytecode_uses_as_number()
    }

    /// `bytecodeCanIgnoreNegativeZero(flags)`.
    #[must_use]
    pub const fn bytecode_can_ignore_negative_zero(self) -> bool {
        !self.has(Self::BYTECODE_NEEDS_NEG_ZERO)
    }

    /// `bytecodeCanIgnoreNaNAndInfinity(flags)`.
    #[must_use]
    pub const fn bytecode_can_ignore_nan_and_infinity(self) -> bool {
        !self.has(Self::BYTECODE_NEEDS_NAN_OR_INFINITY)
    }

    /// Merge the result-behaviour bits of one `op_add` from its observed
    /// results, mirroring `ByteCodeParser::makeSafe` for `ArithAdd`/`ValueAdd`
    /// (`DFGByteCodeParser.cpp`).
    pub fn merge_observed_results(&mut self, observed: ObservedResults) {
        if observed.did_observe_double() {
            self.merge(Self::MAY_HAVE_DOUBLE_RESULT);
        }
        if observed.did_observe_non_numeric() {
            self.merge(Self::MAY_HAVE_NON_NUMERIC_RESULT);
        }
        if observed.did_observe_int32_overflow() {
            self.merge(Self::MAY_OVERFLOW_INT32_IN_BASELINE);
        }
        if observed.did_observe_heap_bigint() {
            self.merge(Self::MAY_HAVE_HEAP_BIGINT_RESULT);
        }
    }

    /// Merge the result-behaviour bits of one unary arithmetic/bitwise op
    /// (`ValueNegate`/`ArithNegate`/`ValueBitNot`/`ArithBitNot`/`Inc`/`Dec`/
    /// `ToNumber`/`ToNumeric`), mirroring `ByteCodeParser::makeSafe`'s
    /// `UnaryArithProfile` arm (`DFGByteCodeParser.cpp:1534-1556`).
    pub fn merge_unary_observed(&mut self, arg: ObservedType, observed: ObservedResults) {
        if arg.saw_number() || observed.did_observe_double() {
            self.merge(Self::MAY_HAVE_DOUBLE_RESULT);
        }
        if observed.did_observe_neg_zero_double() {
            self.merge(Self::MAY_NEG_ZERO_IN_BASELINE);
        }
        if observed.did_observe_int32_overflow() {
            self.merge(Self::MAY_OVERFLOW_INT32_IN_BASELINE);
        }
        if observed.did_observe_int52_overflow() {
            self.merge(Self::MAY_OVERFLOW_INT52);
        }
        if observed.did_observe_non_numeric() {
            self.merge(Self::MAY_HAVE_NON_NUMERIC_RESULT);
        }
        if observed.did_observe_heap_bigint() {
            self.merge(Self::MAY_HAVE_HEAP_BIGINT_RESULT);
        }
    }

    /// Merge the result-behaviour bits of `ValueBitURShift`/`ArithBitURShift`,
    /// mirroring `ByteCodeParser::makeSafe` (`DFGByteCodeParser.cpp:1497-1514`):
    /// `>>>` never accepts BigInt, so only double and non-numeric bits merge.
    pub fn merge_urshift_observed(&mut self, observed: ObservedResults) {
        if observed.did_observe_double() {
            self.merge(Self::MAY_HAVE_DOUBLE_RESULT);
        }
        if observed.did_observe_non_numeric() {
            self.merge(Self::MAY_HAVE_NON_NUMERIC_RESULT);
        }
    }

    /// Merge the result-behaviour bits of `UInt32ToNumber` (`op_unsigned`),
    /// mirroring `ByteCodeParser::makeSafe` (`DFGByteCodeParser.cpp:1558-1565`):
    /// only Int32 overflow is relevant.
    pub fn merge_uint32_to_number_observed(&mut self, observed: ObservedResults) {
        if observed.did_observe_int32_overflow() {
            self.merge(Self::MAY_OVERFLOW_INT32_IN_BASELINE);
        }
    }

    /// `nodeMayOverflowInt32(flags, source)` (`DFGNodeFlags.h`).
    #[must_use]
    pub const fn node_may_overflow_int32(self, source: RareCaseProfilingSource) -> bool {
        let mask = match source {
            RareCaseProfilingSource::BaselineRareCase => Self::MAY_OVERFLOW_INT32_IN_BASELINE,
            RareCaseProfilingSource::DfgRareCase => Self::MAY_OVERFLOW_INT32_IN_DFG,
            RareCaseProfilingSource::AllRareCases => {
                Self::MAY_OVERFLOW_INT32_IN_BASELINE | Self::MAY_OVERFLOW_INT32_IN_DFG
            }
        };
        (self.0 & mask) != 0
    }

    /// `nodeMayNegZero(flags, source)` (`DFGNodeFlags.h`).
    #[must_use]
    pub const fn node_may_neg_zero(self, source: RareCaseProfilingSource) -> bool {
        let mask = match source {
            RareCaseProfilingSource::BaselineRareCase => Self::MAY_NEG_ZERO_IN_BASELINE,
            RareCaseProfilingSource::DfgRareCase => Self::MAY_NEG_ZERO_IN_DFG,
            RareCaseProfilingSource::AllRareCases => {
                Self::MAY_NEG_ZERO_IN_BASELINE | Self::MAY_NEG_ZERO_IN_DFG
            }
        };
        self.0 & mask != 0
    }

    /// `nodeMayOverflowInt52(flags, source)` (`DFGNodeFlags.h`).
    #[must_use]
    pub const fn node_may_overflow_int52(self, _source: RareCaseProfilingSource) -> bool {
        self.has(Self::MAY_OVERFLOW_INT52)
    }

    /// `nodeCanSpeculateInt32(flags, source)` (`DFGNodeFlags.h`).
    #[must_use]
    pub const fn can_speculate_int32(self, source: RareCaseProfilingSource) -> bool {
        if self.node_may_overflow_int32(source) {
            return !self.bytecode_uses_as_number();
        }
        if self.node_may_neg_zero(source) {
            return self.bytecode_can_ignore_negative_zero();
        }
        true
    }

    /// `nodeCanSpeculateInt52(flags, source)` (`DFGNodeFlags.h`).
    #[must_use]
    pub const fn can_speculate_int52(self, source: RareCaseProfilingSource) -> bool {
        if self.node_may_overflow_int52(source) {
            return false;
        }
        if self.node_may_neg_zero(source) {
            return self.bytecode_can_ignore_negative_zero();
        }
        true
    }

    /// `nodeCanSpeculateInt32` without a source: `AllRareCases`.
    #[must_use]
    pub const fn can_speculate_int32_any(self) -> bool {
        self.can_speculate_int32(RareCaseProfilingSource::AllRareCases)
    }
}
